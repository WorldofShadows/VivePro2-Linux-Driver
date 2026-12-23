use std::{
	env::var_os,
	ffi::{c_void, CStr, OsString},
	os::raw::c_char,
	process::Command,
	rc::Rc,
	sync::{
		atomic::{AtomicBool, Ordering},
		Arc, OnceLock,
	},
	thread,
	time::{Duration, Instant},
};

use crate::{
	driver::{hmd_audio::HmdAudioKeys, hmd_input::HmdInput},
	driver_host::{hook_tracked_device_added, real_tracked_device_added},
	setting,
	settings::{set_properties, Property, PropertyValue, Setting, PROPERTIES},
	Error, Result,
};
use cppvtbl::{impl_vtables, HasVtable, VtableRef, WithVtables};
use lens_distortion::{Eye, LensClient, LensLibrary, StubClient};
use openvr::{ETrackedDeviceProperty,HmdMatrix34_t,HmdVector2_t,IVRProperties,IVRServerDriverHost,IVRServerDriverHost_Version,PropertyContainerHandle_t,};
use crate::driver_context::get_interface;
use tracing::{error, info, instrument, warn};
use vive_hid::{Mode, SteamDevice, ViveDevice};
use super::hidden_mesh::{
	triangulate_visibility,
	EyeVisibilityMeshes,
	};
use super::distortion_mesh::{
	build_smart_distortion_mesh,
	compare_smart_distortion_mesh,
	SmartDistortionMesh,
	};

use crate::openvr::{
	DistortionCoordinates_t, DriverPose_t, ETrackedDeviceClass, EVREye, EVRInitError,
	ITrackedDeviceServerDriver, ITrackedDeviceServerDriverVtable, IVRDisplayComponent,
	IVRDisplayComponentVtable, IVRDisplayComponent_Version, IVRServerDriverHostVtable,
};


const HMD_RESOLUTION: Setting<i32> = setting!("vivepro2", "resolution");
const BRIGHTNESS: Setting<i32> = setting!("vivepro2", "brightness");
const NOISE_CANCEL: Setting<bool> = setting!("vivepro2", "noiseCancel");
const SMART_DISTORTION: Setting<bool> = setting!("vivepro2", "smartDistortion");
const PROJECTION_NEGATE_Y: Setting<bool> = setting!("vivepro2", "projectionNegateY");
const STATUS_TIMEOUT: Duration = Duration::from_secs(2);
const HEAD_TO_EYE_DEPTH_METERS: f32 = 0.015;
type HiddenAreaMeshes = [EyeVisibilityMeshes; 2];

fn map_eye(eye: EVREye) -> Eye {
	match eye {
		EVREye::Eye_Left => Eye::Left,
		EVREye::Eye_Right => Eye::Right,
	}
}

fn set_hmd_properties(container: PropertyContainerHandle_t, mode: Mode) {
	set_properties(
		container,
		vec![
			Property::new(
				ETrackedDeviceProperty::Prop_DisplayFrequency_Float,
				PropertyValue::Float(mode.frame_rate),
			),
			Property::new(
				ETrackedDeviceProperty::Prop_DisplaySupportsMultipleFramerates_Bool,
				PropertyValue::Bool(true),
			),
			Property::new(
				ETrackedDeviceProperty::Prop_SecondsFromVsyncToPhotons_Float,
				PropertyValue::Float((1.0 / mode.frame_rate) + mode.extra_photon_vsync),
			),
			// Property::new(
			// 	ETrackedDeviceProperty::Prop_MinimumIpdStepMeters_Float,
			// 	PropertyValue::Float(0.0005),
			// ),
			// Property::new(
			// 	ETrackedDeviceProperty::Prop_UserIpdMeters_Float,
			// 	// TODO
			// 	PropertyValue::Float(0.0005),
			// ),
			Property::new(
				ETrackedDeviceProperty::Prop_ContainsProximitySensor_Bool,
				PropertyValue::Bool(true),
			),

			Property::new(
				ETrackedDeviceProperty::Prop_UserHeadToEyeDepthMeters_Float,
				PropertyValue::Float(HEAD_TO_EYE_DEPTH_METERS),
			),

			Property::new(
				ETrackedDeviceProperty::Prop_DisplayAvailableFrameRates_Float_Array,
				PropertyValue::FloatArray(if mode.frame_rate == 90.0 {
					vec![90.0, 120.0]
				} else {
					vec![120.0, 90.0]
				}),
			),
			Property::new(
				ETrackedDeviceProperty::Prop_DisplaySupportsRuntimeFramerateChange_Bool,
				PropertyValue::Bool(true),
			),
		],
	);
}


fn build_hidden_area_meshes(
	lens: &dyn LensClient,
) -> HiddenAreaMeshes {
	[Eye::Left, Eye::Right].map(|eye| {
		match lens.hidden_mesh_boundary(eye) {
			Ok(mut boundary) if !boundary.is_empty() => {

				// Experimental visibility mesh expansion.
				for point in boundary.iter_mut() {
					let dx = point[0] - 0.5;
					let dy = point[1] - 0.5;

					let max_component = dx.abs().max(dy.abs());

					if max_component > 0.0 {
						let scale = VISIBILITY_MESH_EXPANSION
						.min(0.5 / max_component);

						point[0] = 0.5 + dx * scale;
						point[1] = 0.5 + dy * scale;
					}
				}

				// Generate all three visibility mesh types.
				let meshes = triangulate_visibility(&boundary);

				info!(
					"[VISIBILITY] eye={:?}, expansion={:.3}, \
					boundary={}, hidden_triangles={}, \
					visible_triangles={}, line_vertices={}",
					eye,
					VISIBILITY_MESH_EXPANSION,
					boundary.len(),
					  meshes.hidden.len() / 3,
					  meshes.visible.len() / 3,
					  meshes.line_loop.len(),
				);

				meshes
			}

			Ok(_) => EyeVisibilityMeshes::default(),

								Err(err) => {
									warn!(
										"Failed to generate visibility meshes: {err}"
									);

									EyeVisibilityMeshes::default()
								}
		}
	})
}

		//Compiletime switches to enable/disable all three HTC-Meshtypes
		// Keep this on, unless you want to experiment with the different meshtypes
		const ENABLE_HIDDEN_MESH: bool = true;
		const ENABLE_VISIBLE_MESH: bool = true;
		const ENABLE_LINE_LOOP: bool = true;
		// Float to increase the visible mesh area. CAUTION: Anything greater than 1.0 can and will make pixels outside the normal visible area be displayed and may distract you and decrease performance
		const VISIBILITY_MESH_EXPANSION: f32 = 1.0;




		fn set_hidden_area_meshes(
			container: PropertyContainerHandle_t,
			meshes: &HiddenAreaMeshes,
		) {
			use ETrackedDeviceProperty::*;

			let hidden_properties = [
				Prop_DisplayHiddenArea_Binary_Start,
				Prop_DisplayHiddenArea_Standard_Right,
			];

			let visible_properties = [
				Prop_DisplayHiddenArea_Inverse_Left,
				Prop_DisplayHiddenArea_Inverse_Right,
			];

			let line_properties = [
				Prop_DisplayHiddenArea_LineLoop_Left,
				Prop_DisplayHiddenArea_LineLoop_Right,
			];

			let mut props = Vec::with_capacity(6);

			for (eye, mesh) in meshes.iter().enumerate() {
				let entries = [
					(
						ENABLE_HIDDEN_MESH,
						hidden_properties[eye],
						"hidden",
						&mesh.hidden,
					),
					(
						ENABLE_VISIBLE_MESH,
						visible_properties[eye],
						"visible",
						&mesh.visible,
					),
					(
						ENABLE_LINE_LOOP,
						line_properties[eye],
						"line_loop",
						&mesh.line_loop,
					),
				];

				for (enabled, property, kind, vertices) in entries {
					if !enabled || vertices.is_empty() {
						continue;
					}

					info!(
						"[VISIBILITY] Registering: \
						eye={}, type={}, property={}, \
						vertices={}, bytes={}",
						eye,
						kind,
						property as u32,
						vertices.len(),
												vertices.len() * 8,
					);

					props.push(Property::new(
						property,
						PropertyValue::HiddenAreaMesh(
							vertices.clone(),
						),
					));
				}
			}

			if !props.is_empty() {
				set_properties(container, props);
			}
		}
#[impl_vtables(IVRDisplayComponent)]
struct HmdDisplay {
	lens: Rc<dyn LensClient>,
	mode: Mode,
	smart_mesh: Option<SmartDistortionMesh>,
	smart_distortion_enabled: bool,
}

impl IVRDisplayComponent for HmdDisplay {
	#[instrument(skip(self))]
	fn GetWindowBounds(&self, pnX: *mut i32, pnY: *mut i32, pnWidth: *mut u32, pnHeight: *mut u32) {
		let Mode { width, height, .. } = self.mode;
		unsafe {
			*pnX = 0;
			*pnY = 0;
			*pnWidth = width;
			*pnHeight = height;
		}
	}

	fn IsDisplayOnDesktop(&self) -> bool {
		false
	}

	fn IsDisplayRealDisplay(&self) -> bool {
		true
	}

	fn GetRecommendedRenderTargetSize(&self, pnWidth: *mut u32, pnHeight: *mut u32) {
		let Mode { width, height, .. } = self.mode;

		let scale = match self.lens.get_enlarge_ratio() {
			Ok(v) if v.is_finite() && v > 0.0 => v,
			Ok(v) => {
				tracing::warn!("Invalid LDC enlarge ratio: {}", v);
				1.0
			}
			Err(err) => {
				tracing::warn!("Failed to get LDC enlarge ratio: {}", err);
				1.0
			}
		};

		let render_width = (((width / 2) as f32 * scale) as u32) & !1;
		let render_height = ((height as f32 * scale) as u32) & !1;

		tracing::info!(
			"GetRecommendedRenderTargetSize: {}x{}, enlarge_ratio={}, native={}x{}",
			render_width,
			render_height,
			scale,
			width / 2,
			height,
		);

		unsafe {
			*pnWidth = render_width;
			*pnHeight = render_height;
		}
	}


	#[instrument(skip(self))]
	fn GetEyeOutputViewport(
		&self,
		eEye: EVREye,
		pnX: *mut u32,
		pnY: *mut u32,
		pnWidth: *mut u32,
		pnHeight: *mut u32,
	) {
		// let err: Result<()> = try {
		let Mode { width, height, .. } = self.mode;
		unsafe {
			*pnX = if eEye == EVREye::Eye_Left {
				0
			} else {
				width / 2
			};
			*pnY = 0;
			*pnWidth = width / 2;
			*pnHeight = height;
		}
	}

#[instrument(skip(self))]
fn GetProjectionRaw(
	&self,
	eEye: EVREye,
	pfLeft: *mut f32,
	pfRight: *mut f32,
	pfTop: *mut f32,
	pfBottom: *mut f32,
) {
	let negate_y = PROJECTION_NEGATE_Y.get();

	let project =
	|lens: &dyn LensClient, experimental: bool|
	-> Result<()> {
		let result = lens.project(map_eye(eEye))?;

		let inverse;

		unsafe {
			*pfLeft = result.left;
			*pfRight = result.right;

			inverse = lens.matrix_needs_inversion()?;

			if inverse {
				if experimental {
					// Experimental: negate Y instead
					// of swapping top and bottom.
					*pfTop = -result.top;
					*pfBottom = -result.bottom;
				} else {
					// Original CertainLach behaviour.
					*pfTop = result.bottom;
					*pfBottom = result.top;
				}
			} else {
				*pfTop = result.top;
				*pfBottom = result.bottom;
			}

			info!(
				"[LDC-DIAG] {:?} SteamVR LRTB: \
				[{:.9}, {:.9}, {:.9}, {:.9}], \
				matrix_needs_inversion={}, \
				projectionNegateY={}",
				eEye,
				*pfLeft,
				*pfRight,
				*pfTop,
				*pfBottom,
				inverse,
				experimental,
			);
		}

		Ok(())
	};

	if let Err(err) = project(&*self.lens, negate_y) {
		error!("failed: {}", err);
		warn!("[LDC-DIAG] Using StubClient projection");

		project(&StubClient, false)
		.expect("stub projection never fails");
	}
}
	#[instrument(skip(self))]
	fn ComputeDistortion(
		&self,
		eEye: EVREye,
		fU: f32,
		fV: f32,
	) -> DistortionCoordinates_t {
		let distort = |lens: &dyn LensClient|
		-> Result<DistortionCoordinates_t>
		{
			let inverse = lens.matrix_needs_inversion()?;

			let eye = map_eye(eEye);
			let uv = [
				fU,
				if inverse { 1.0 - fV } else { fV },
			];

			// Experimental HTC Smart Mesh path.
			let result = if self.smart_distortion_enabled {
				match self.smart_mesh.as_ref()
				.and_then(|mesh| mesh.interpolate(eye, uv))
				{
					Some(result) => {
						static LOG_ONCE: std::sync::Once =
						std::sync::Once::new();

						LOG_ONCE.call_once(|| {
							info!(
								"HTC Smart Distortion: first successful \
								interpolation requested by SteamVR: \
								eye={:?}, uv={:?}",
								eye,
								uv
							);
						});

						result
					}

					// Outside the triangulated hull:
					// fall back to the original LDC.
					None => lens.distort(eye, uv)?,
				}
			} else {
				// Original working distortion path.
				lens.distort(eye, uv)?
			};
			if fU == 0.5 && fV == 0.5 {
				info!(
					"[LDC-SAMPLE] eye={:?}, input={:?}, \
					red={:?}, green={:?}, blue={:?}",
					eEye,
					uv,
					result.red,
					result.green,
					result.blue,
				);
			}

			Ok(DistortionCoordinates_t {
				rfRed: result.red,
				rfGreen: result.green,
				rfBlue: result.blue,
			})

		};

		match distort(&*self.lens) {
			Ok(v) => v,

			Err(err) => {
				error!("failed: {}", err);

				// Emergency fallback must bypass Smart Mesh.
				DistortionCoordinates_t {
					rfRed: [fU, 1.0 - fV],
					rfGreen: [fU, 1.0 - fV],
					rfBlue: [fU, 1.0 - fV],
				}
			}
		}
	}


	fn ComputeInverseDistortion(
		&self,
		_idk1: *mut HmdVector2_t,
		_eEye: EVREye,
		_fU: f32,
		_fV: f32,
	) -> i32 {
		// Not entirely sure what should this function do, but original impl has only `xor eax eax; retn` inside,
		// so fine by me. Not delegating to real display, to prevent it from somehow breaking in the future.
		0
	}
}

#[impl_vtables(ITrackedDeviceServerDriver)]
pub struct HmdDriver {
	real: &'static VtableRef<ITrackedDeviceServerDriverVtable>,
	display: *mut c_void,
	mode: Mode,
	status_updater_stop: Arc<AtomicBool>,
	hidden_area_meshes: HiddenAreaMeshes,
}
fn update_eye_to_head(
	device_index: u32,
	ipd_meters: f32,
) -> Result<()> {
	let host: &VtableRef<IVRServerDriverHostVtable> =
	get_interface(IVRServerDriverHost_Version)?;

	//Experimental calculation based on measurements, that htc adds 0,4mm to the IPD
	// const HTC_IPD_OFFSET_M: f32 = 0.0004;
	// let half_ipd = (ipd_meters + HTC_IPD_OFFSET_M) * 0.5;
	//Experimental calculation 2 with rounding to the next full mm
	// let half_ipd = (ipd_meters * 1000.0).round() / 2000.0;
	//original calculation based on pure dynamic ipd
	let half_ipd = ipd_meters * 0.5;
	let depth = HEAD_TO_EYE_DEPTH_METERS;

	let left = HmdMatrix34_t {
		m: [
			[1.0, 0.0, 0.0],
			[-half_ipd, 0.0, 1.0],
			[0.0, 0.0, 0.0],
			[0.0, 1.0, depth],
		],
	};

	let right = HmdMatrix34_t {
		m: [
			[1.0, 0.0, 0.0],
			[half_ipd, 0.0, 1.0],
			[0.0, 0.0, 0.0],
			[0.0, 1.0, depth],
		],
	};

	host.SetDisplayEyeToHead(
		device_index,
		&left,
		&right,
	);

	info!(
		"[IPD-SYNC] Eye-to-Head submitted: \
		device={}, IPD={:.3}mm, \
		left_x={:.9}m, right_x={:.9}m, \
		depth={:.9}m",
		device_index,
		ipd_meters * 1000.0,
		-half_ipd,
		half_ipd,
		depth,
	);

	Ok(())
}



fn run_status_updater(
	container: PropertyContainerHandle_t,
	device_index: u32,
	mut input: HmdInput,
	stop: &AtomicBool,
) -> Result<()> {
	let vive = ViveDevice::open_first()?;
	vive.set_status_polling(true)?;
	let mut audio_keys = HmdAudioKeys::default();
	let mut last_ipd = 0;
	let mut last_status = Instant::now();
	while !stop.load(Ordering::Relaxed) {
		match vive.read_status(500)? {
			Some(status) => {
				last_status = Instant::now();
				if let Err(e) = input.update(&status) {
					warn!("hmd input update failed: {e}")
				}
				audio_keys.update(status);
				if status.ipd != 0 && status.ipd != last_ipd {
					last_ipd = status.ipd;

					let ipd_meters = status.ipd_meters();

					info!("ipd changed: {}m", ipd_meters);

					// Update the reported physical IPD.
					set_properties(
						container,
					vec![Property::new(
						ETrackedDeviceProperty::Prop_UserIpdMeters_Float,
						PropertyValue::Float(ipd_meters),
					)],
					);
					// Keep the actual stereoscopic eye geometry in sync.
					if let Err(err) = update_eye_to_head(
						device_index,
						ipd_meters,
					) {
						warn!("[IPD-SYNC] Eye-to-Head update failed: {err}");
					}
				}


			}
			None if last_status.elapsed() > STATUS_TIMEOUT => {
				warn!("no hmd status reports, re-enabling polling");
				vive.set_status_polling(true)?;
				last_status = Instant::now();
			}
			None => {}
		}
	}
	Ok(())
}

impl ITrackedDeviceServerDriver for HmdDriver {
	fn Activate(&self, unObjectId: u32) -> EVRInitError {
		let res = self.real.Activate(unObjectId);
		if res != EVRInitError::VRInitError_None {
			return res;
		}
		info!("hmd activated as device {unObjectId}");
		let container = PROPERTIES.TrackedDeviceToPropertyContainer(unObjectId);
		set_hmd_properties(container, self.mode);
		// New custom Hidden Area Mesh.
		set_hidden_area_meshes(container, &self.hidden_area_meshes);

		self.status_updater_stop.store(false, Ordering::Relaxed);
		let stop = self.status_updater_stop.clone();
		if let Err(err) = thread::Builder::new()
			.name("vive-status".to_owned())
			.spawn(move || {
				if let Err(err) = HmdInput::new(container)
					.and_then(|input| {	run_status_updater(container, unObjectId, input, &stop,)})

				{
					error!("status updater failed: {err}");
				}
			}) {
			error!("failed to spawn status updater: {err}");
		}

		EVRInitError::VRInitError_None
	}

	fn Deactivate(&self) {
		self.status_updater_stop.store(true, Ordering::Relaxed);
		self.real.Deactivate()
	}

	fn EnterStandby(&self) {
		self.real.EnterStandby()
	}

	fn GetComponent(&self, pchComponentNameAndVersion: *const c_char) -> *mut c_void {
		let name = unsafe { CStr::from_ptr(pchComponentNameAndVersion) };
		info!("getting {name:?} hmd component");
		let real = self.real.GetComponent(pchComponentNameAndVersion);
		if name == unsafe { CStr::from_ptr(IVRDisplayComponent_Version) } {
			info!("replacing hmd display");
			self.display
		} else {
			real
		}
	}

	fn DebugRequest(
		&self,
		pchRequest: *const c_char,
		pchResponseBuffer: *mut c_char,
		unResponseBufferSize: u32,
	) {
		self.real
			.DebugRequest(pchRequest, pchResponseBuffer, unResponseBufferSize)
	}

	fn GetPose(&self) -> DriverPose_t {
		self.real.GetPose()
	}
}

struct PreparedHmd {
	display: *mut c_void,
	mode: Mode,
	hidden_area_meshes: HiddenAreaMeshes,
}
unsafe impl Send for PreparedHmd {}
unsafe impl Sync for PreparedHmd {}

static PREPARED_HMD: OnceLock<PreparedHmd> = OnceLock::new();

fn wrap_hmd(
	serial: *const c_char,
	real: *const VtableRef<ITrackedDeviceServerDriverVtable>,
) -> Result<*const VtableRef<ITrackedDeviceServerDriverVtable>> {
	let prepared = PREPARED_HMD
		.get()
		.ok_or(Error::Internal("hmd is not prepared"))?;
	let serial = unsafe { CStr::from_ptr(serial) }.to_string_lossy();
	SteamDevice::open(&serial)?;
	info!("wrapping hmd {serial}");
	let hmd = Box::leak(Box::new(WithVtables::new(HmdDriver {
		real: unsafe { VtableRef::from_raw(real) },
		display: prepared.display,
		mode: prepared.mode,
		status_updater_stop: Default::default(),
		hidden_area_meshes: prepared.hidden_area_meshes.clone(),
	})));
	Ok(HasVtable::<ITrackedDeviceServerDriverVtable>::get(hmd))
}

unsafe extern "C" fn tracked_device_added(
	host: &VtableRef<IVRServerDriverHostVtable>,
	pchDeviceSerialNumber: *const c_char,
	eDeviceClass: ETrackedDeviceClass,
	pDriver: *const VtableRef<ITrackedDeviceServerDriverVtable>,
) -> bool {
	let driver = if eDeviceClass == ETrackedDeviceClass::TrackedDeviceClass_HMD {
		wrap_hmd(pchDeviceSerialNumber, pDriver).unwrap_or_else(|err| {
			warn!("not wrapping hmd: {err}");
			pDriver
		})
	} else {
		pDriver
	};
	real_tracked_device_added()(host, pchDeviceSerialNumber, eDeviceClass, driver)
}

pub fn prepare_hmd() -> Result<()> {
	let vive = ViveDevice::open_first()?;

	let mode = {
		let res = HMD_RESOLUTION.get();
		let modes = vive.query_modes();
		let mode = *modes.iter().find(|m| m.id == res as u8).unwrap_or(
			modes
				.first()
				.expect("device has at least one mode if opened"),
		);
		HMD_RESOLUTION.set(mode.id as i32);

		vive.set_mode(mode.id)?;
		mode
	};
	{
		let nc = NOISE_CANCEL.get();
		NOISE_CANCEL.set(nc);

		vive.toggle_noise_canceling(nc)?;
	}
	{
		let mut brightness = BRIGHTNESS.get();
		if brightness == 0 {
			brightness = 130;
		}
		BRIGHTNESS.set(brightness);

		vive.set_brightness(brightness as u8)?;
	}

	info!(
		"[LDC-DIAG] Display mode: id={}, panel={}x{}, per-eye={}x{}, refresh={}Hz",
			mode.id,
			mode.width,
			mode.height,
			mode.width / 2,
			mode.height,
			mode.frame_rate,
	);

	let vive_config = vive.read_config()?;

	let lens = LensLibrary::new()
		.and_then(|e| {
			e.set_config(vive_config.inhouse_lens_correction.clone())?;
			Ok(e)
		})
		.map(|v| Rc::new(v) as Rc<dyn LensClient>)
		.unwrap_or_else(|e| {
			fatal(format!("Lens distortion library is failed to load, HMD image most probaly will be distorted and unusable.\nError: {e}"));
			Rc::new(StubClient)
		});
		let smart_distortion_enabled = SMART_DISTORTION.get();
		let mut smart_mesh: Option<SmartDistortionMesh> = None;

		info!(
			"HTC Smart Distortion requested: {}",
		smart_distortion_enabled
		);

		match lens.smart_mesh_points() {
			Ok(meshes) => {
				match build_smart_distortion_mesh(lens.as_ref(), &meshes) {
					Ok(mesh) => {
						info!(
							"HTC Smart Distortion Mesh built: \
							vertices={}, indices={}, triangles={}",
							mesh.vertices.len(),
							mesh.indices.len(),
							mesh.indices.len() / 3,
						);

						info!(
							"HTC Smart Distortion Mesh: \
							vertices per eye={:?}, triangles per eye={:?}",
							mesh.eye_vertex_counts,
							mesh.eye_triangle_counts,
						);

						info!(
							"HTC Smart Distortion Mesh: \
							vertex buffer={} bytes, index buffer={} bytes",
							mesh.vertices.len() * 36,
							mesh.indices.len() * 2,
						);

						if let Some(vertex) = mesh.vertices.first() {
							info!(
								"HTC Smart Distortion Mesh: first vertex={:?}",
							vertex
							);
						}

						if let Some(vertex) =
							mesh.vertices.get(mesh.eye_vertex_counts[0])
							{
								info!(
									"HTC Smart Distortion Mesh: \
									first right vertex={:?}",
									vertex
								);
							}
							let started = Instant::now();

						match compare_smart_distortion_mesh(
							lens.as_ref(),
															&mesh,
						) {
							Ok(()) => {
								info!(
									"HTC Mesh Compare completed in {:?}",
									started.elapsed()
								);
							}

							Err(err) => {
								warn!("HTC Mesh Compare failed: {err}");
							}

						}
						smart_mesh = Some(mesh);
					}

							Err(err) => {
								warn!(
									"Failed to build HTC Smart Distortion Mesh: {err}"
								);

					}

				}
				for (eye, points) in meshes.iter().enumerate() {
					info!(
						"HTC Smart Mesh: eye={}, points={}",
						eye,
						points.len()
					);

					if points.is_empty() {
						continue;
					}
					// Export original HTC Smart Mesh for offline analysis.
					let mut csv = String::from("u,v\n");

					for p in points {
						use std::fmt::Write as _;
						let _ = writeln!(&mut csv, "{:.9},{:.9}", p[0], p[1]);
					}

					let filename = format!("/tmp/vp2_smart_mesh_eye{}.csv", eye);

					match std::fs::write(&filename, csv) {
						Ok(()) => info!("HTC Smart Mesh exported to {}", filename),
						Err(err) => warn!("Smart Mesh export failed: {}", err),
					}

					let mut min = [f32::INFINITY; 2];
					let mut max = [f32::NEG_INFINITY; 2];

					for p in points {
						for axis in 0..2 {
							min[axis] = min[axis].min(p[axis]);
							max[axis] = max[axis].max(p[axis]);
						}
					}

					info!(
						"HTC Smart Mesh: eye={}, min={:?}, max={:?}",
		   eye, min, max
					);

					info!(
						"HTC Smart Mesh: eye={}, first_points={:?}",
		   eye,
		   &points[..points.len().min(8)]
					);

					let mut unique = points.clone();

					unique.sort_by(|a, b| {
						a[0].total_cmp(&b[0])
						.then_with(|| a[1].total_cmp(&b[1]))
					});

					unique.dedup();

					info!(
						"HTC Smart Mesh: eye={}, unique={}, duplicates={}",
		   eye,
		   unique.len(),
						  points.len() - unique.len()
					);
				}
			}

			Err(err) => {
				warn!("Failed to read HTC Smart Mesh: {err}");
			}
		}

	let hidden_area_meshes =
		build_hidden_area_meshes(lens.as_ref());

		info!(
			"HTC Smart Distortion active: {}",
		smart_distortion_enabled && smart_mesh.is_some()
		);

		let display = Box::leak(Box::new(WithVtables::new(HmdDisplay {
			lens,
			mode,
			smart_mesh,
			smart_distortion_enabled,
		})));

	let display = VtableRef::into_raw_mut(HasVtable::<IVRDisplayComponentVtable>::get_mut(display))
		as *mut c_void;
	PREPARED_HMD
		.set(PreparedHmd {display, mode,hidden_area_meshes,	})
		.map_err(|_| Error::Internal("hmd is already prepared"))?;

	hook_tracked_device_added(tracked_device_added)
}

	fn fatal(s: String) {
		let zenity = var_os("STEAM_ZENITY").unwrap_or_else(|| OsString::from("zenity"));
		let mut cmd = Command::new(zenity);
		cmd.arg("--no-wrap").arg("--error").arg("--text").arg(&s);
		match cmd.spawn().and_then(|p| p.wait_with_output()) {
			Ok(v) => {
				info!(
					"zenity finished: {}\n{:?}\n{:?}",
					v.status, v.stdout, v.stderr
				)
			}
			Err(e) => {
				warn!("fatal error {s} remains unnoticed: {e}")
			}
		}
	}
