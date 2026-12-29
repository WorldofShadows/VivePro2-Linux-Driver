use std::{
	ffi::{c_void, CStr},
	os::raw::c_char,
	rc::Rc,
	sync::{
		atomic::{AtomicBool, Ordering},
		Arc, Mutex, OnceLock,
	},
	thread,
	time::{Duration, Instant},
};

use crate::{
	driver::{
		direct_mode::DirectModeAdapter,
		hidden_mesh::{triangulate_visibility, visibility_boundary},
		hmd_audio::{HmdAudioKeys, HmdAudioSettings},
		hmd_input::HmdInput,
	},
	driver_context::get_interface,
	driver_host::{hook_tracked_device_added, real_tracked_device_added},
	setting,
	settings::{set_properties, Property, PropertyValue, Setting, PROPERTIES},
	Error, Result,
};
#[cfg(not(windows))]
use std::{env::var_os, ffi::OsString, process::Command};

use cppvtbl::{impl_vtables, HasVtable, VtableRef, WithVtables};
use lens_distortion::{Eye, HtcLens, LeftRightTopBottom, LensClient, LensLibrary, StubClient};
use openvr::{
	k_unBoolPropertyTag, k_unFloatPropertyTag, ETrackedDeviceProperty, ETrackedPropertyError,
	HmdVector2_t, IVRProperties, PropertyContainerHandle_t, PropertyRead_t,
};
use tracing::{error, info, warn};
use vive_hid::{Mode, SteamDevice, ViveDevice, MAX_BRIGHTNESS, MIN_BRIGHTNESS};

use crate::openvr::{
	DistortionCoordinates_t, DriverPose_t, ETrackedDeviceClass, EVREye, EVRInitError,
	ITrackedDeviceServerDriver, ITrackedDeviceServerDriverVtable, IVRDisplayComponent,
	IVRDisplayComponentVtable, IVRDisplayComponent_Version, IVRDriverDirectModeComponent_Version,
	IVRServerDriverHost, IVRServerDriverHostVtable, IVRServerDriverHost_Version,
};

const HMD_RESOLUTION: Setting<i32> = setting!("vivepro2", "resolution");
const NOISE_CANCEL: Setting<bool> = setting!("vivepro2", "noiseCancel");
const CALIBRATED_RENDER_TARGET: Setting<bool> = setting!("vivepro2", "calibratedRenderTarget");
const VISIBILITY_MESHES: Setting<bool> = setting!("vivepro2", "visibilityMeshes");
const VISIBILITY_MESH_FROM_DISTORTION: Setting<bool> =
	setting!("vivepro2", "visibilityMeshFromDistortion");
const VOLUME: Setting<i32> = setting!("vivepro2", "volume");
const MIC_MUTED: Setting<bool> = setting!("vivepro2", "micMuted");
const VOLUME_LIMIT: Setting<bool> = setting!("vivepro2", "volumeLimit");
const VOLUME_LIMIT_PERCENT: Setting<i32> = setting!("vivepro2", "volumeLimitPercent");
const SOUND_BOOST: Setting<bool> = setting!("vivepro2", "soundBoost");
const LENS_BACKEND: Setting<String> = setting!("vivepro2", "lensBackend");
const DIRECT_MODE_BACKEND: Setting<String> = setting!("vivepro2", "directModeBackend");
const VSYNC_TO_PHOTONS: Setting<f32> = setting!("vivepro2", "vsyncToPhotons");
const PHOTONS_TO_VBLANK: Setting<f32> = setting!("vivepro2", "photonsToVblank");
// SteamVR's built-in HMD brightness slider writes this global setting; the
// driver mirrors it onto the panel's setbrightness command in real time.
const ANALOG_GAIN: Setting<f32> = setting!("steamvr", "analogGain");

const STATUS_TIMEOUT: Duration = Duration::from_secs(2);
const IPD_HYSTERESIS_MM: f32 = 0.5;
const IPD_RAW_PER_MM: f32 = 100.0;
// Status reports arrive at ~19 Hz (~53 ms median spacing); 20 unchanged polls settle a turn after ~1 s.
const IPD_SETTLE_POLLS: u8 = 20;

fn map_eye(eye: EVREye) -> Eye {
	match eye {
		EVREye::Eye_Left => Eye::Left,
		EVREye::Eye_Right => Eye::Right,
	}
}

fn normalized_gain(gain: f32) -> f32 {
	if gain.is_finite() {
		gain.clamp(0.0, 1.0)
	} else {
		1.0
	}
}

/// HTC maps its 0–100% manual brightness setting to raw panel values 80–130.
fn brightness_from_gain(gain: f32) -> u8 {
	let range = (MAX_BRIGHTNESS - MIN_BRIGHTNESS) as f32;
	(MIN_BRIGHTNESS as f32 + normalized_gain(gain) * range).round() as u8
}

fn log_hmd_timing_properties(container: PropertyContainerHandle_t, stage: &str) {
	let mut f2001 = 0.0f32;
	let mut f2002 = 0.0f32;
	let mut f2042 = 0.0f32;
	let mut b2043 = false;
	let mut entries = [
		PropertyRead_t {
			prop: ETrackedDeviceProperty::Prop_SecondsFromVsyncToPhotons_Float,
			pvBuffer: (&mut f2001 as *mut f32).cast(),
			unBufferSize: std::mem::size_of::<f32>() as u32,
			unTag: k_unFloatPropertyTag,
			unRequiredBufferSize: 0,
			eError: ETrackedPropertyError::TrackedProp_Success,
		},
		PropertyRead_t {
			prop: ETrackedDeviceProperty::Prop_DisplayFrequency_Float,
			pvBuffer: (&mut f2002 as *mut f32).cast(),
			unBufferSize: std::mem::size_of::<f32>() as u32,
			unTag: k_unFloatPropertyTag,
			unRequiredBufferSize: 0,
			eError: ETrackedPropertyError::TrackedProp_Success,
		},
		PropertyRead_t {
			prop: ETrackedDeviceProperty::Prop_SecondsFromPhotonsToVblank_Float,
			pvBuffer: (&mut f2042 as *mut f32).cast(),
			unBufferSize: std::mem::size_of::<f32>() as u32,
			unTag: k_unFloatPropertyTag,
			unRequiredBufferSize: 0,
			eError: ETrackedPropertyError::TrackedProp_Success,
		},
		PropertyRead_t {
			prop: ETrackedDeviceProperty::Prop_DriverDirectModeSendsVsyncEvents_Bool,
			pvBuffer: (&mut b2043 as *mut bool).cast(),
			unBufferSize: std::mem::size_of::<bool>() as u32,
			unTag: k_unBoolPropertyTag,
			unRequiredBufferSize: 0,
			eError: ETrackedPropertyError::TrackedProp_Success,
		},
	];
	let batch_err =
		PROPERTIES.ReadPropertyBatch(container, entries.as_mut_ptr(), entries.len() as u32);
	if batch_err != ETrackedPropertyError::TrackedProp_Success {
		warn!("timing-props {stage}: ReadPropertyBatch failed: {batch_err:?}");
		return;
	}
	let fmt_prop = |i: usize, val: &str| -> String {
		if entries[i].eError == ETrackedPropertyError::TrackedProp_Success {
			format!("{}={}", prop_short_id(entries[i].prop), val)
		} else {
			format!(
				"{}=err({:?})",
				prop_short_id(entries[i].prop),
				entries[i].eError
			)
		}
	};
	info!(
		"timing-props {stage} container {container}: {}, {}, {}, {}",
		fmt_prop(0, &format!("{f2001:.6}")),
		fmt_prop(1, &format!("{f2002:.3}")),
		fmt_prop(2, &format!("{f2042:.6}")),
		fmt_prop(3, &format!("{b2043}")),
	);
}

fn prop_short_id(prop: ETrackedDeviceProperty) -> u32 {
	prop as u32
}

fn set_hmd_properties(container: PropertyContainerHandle_t, mode: Mode) {
	info!("setting display EDID D222:AA04");
	// Vive Pro 2 4896x2448 (modes 4 @90 and 5 @120) needs DSC to fit the panel
	// link. Exact params recovered from HTC ViveVRCompositor logs at BOTH refresh
	// rates - identical: "Set DSC parameter: version = 17, sliceCount = 8,
	// outputBpp = 128" (outputBpp 128 = 8.0 bpp x16, matching the EDID VESA DSC
	// block). vrcompositor reads props 2110/2111/2112 at mode-set and enables DSC
	// only when version!=0. sliceCount=8 is specific to 4896 width, so all other
	// modes get DSC off.
	let dsc_on = mode.width == 4896 && mode.height == 2448;
	let (dsc_version, dsc_slices, dsc_bppx16) = if dsc_on {
		(17i32, 8i32, 128i32)
	} else {
		(0i32, 0i32, 0i32)
	};
	let vsync_override = VSYNC_TO_PHOTONS.get();
	let vsync_to_photons = if vsync_override >= 0.0 {
		vsync_override
	} else {
		(1.0 / mode.frame_rate) + mode.extra_photon_vsync
	};
	let p2v_override = PHOTONS_TO_VBLANK.get();
	let p2v_value = if p2v_override >= 0.0 {
		Some(p2v_override)
	} else if p2v_override < -1.5 {
		None
	} else {
		Some(mode.scanout_time_s)
	};
	let p2v_label = p2v_value
		.map(|v| format!("{v:.6}"))
		.unwrap_or_else(|| "inherited (not written)".to_string());
	info!(
		"timing-props values applied: 2001={vsync_to_photons:.6} (vsyncToPhotons setting={vsync_override:.6}), 2042={p2v_label} (photonsToVblank setting={p2v_override:.6})"
	);
	let mut props = vec![
		Property::new(
			ETrackedDeviceProperty::Prop_DisplayFrequency_Float,
			PropertyValue::Float(mode.frame_rate),
		),
		Property::new(
			ETrackedDeviceProperty::Prop_DisplaySupportsMultipleFramerates_Bool,
			PropertyValue::Bool(false),
		),
		Property::new(
			ETrackedDeviceProperty::Prop_SecondsFromVsyncToPhotons_Float,
			PropertyValue::Float(vsync_to_photons),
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
		// Only advertise the current mode's refresh rate. 90/120 is chosen by
		// the resolution mode (vivepro2.resolution), not by a runtime selector,
		// so a 90/120 dropdown would be a control that does nothing.
		Property::new(
			ETrackedDeviceProperty::Prop_DisplayAvailableFrameRates_Float_Array,
			PropertyValue::FloatArray(vec![mode.frame_rate]),
		),
		Property::new(
			ETrackedDeviceProperty::Prop_DisplaySupportsRuntimeFramerateChange_Bool,
			PropertyValue::Bool(false),
		),
		Property::new(
			ETrackedDeviceProperty::Prop_EdidVendorID_Int32,
			PropertyValue::Int32(0xD222),
		),
		Property::new(
			ETrackedDeviceProperty::Prop_EdidProductID_Int32,
			PropertyValue::Int32(0xAA04),
		),
		// DSC config (props 2110/2111/2112) that vrcompositor reads at mode-set.
		Property::new(
			ETrackedDeviceProperty::Prop_DSCVersion_Int32,
			PropertyValue::Int32(dsc_version),
		),
		Property::new(
			ETrackedDeviceProperty::Prop_DSCSliceCount_Int32,
			PropertyValue::Int32(dsc_slices),
		),
		Property::new(
			ETrackedDeviceProperty::Prop_DSCBPPx16_Int32,
			PropertyValue::Int32(dsc_bppx16),
		),
		// SteamVR's built-in HMD brightness slider (analog gain) - how the Index
		// and other HMDs expose brightness. The driver mirrors the slider value
		// (steamvr.analogGain) onto the panel's setbrightness command live.
		Property::new(
			ETrackedDeviceProperty::Prop_DisplaySupportsAnalogGain_Bool,
			PropertyValue::Bool(true),
		),
		Property::new(
			ETrackedDeviceProperty::Prop_DisplayMinAnalogGain_Float,
			PropertyValue::Float(0.0),
		),
		Property::new(
			ETrackedDeviceProperty::Prop_DisplayMaxAnalogGain_Float,
			PropertyValue::Float(1.0),
		),
	];
	if let Some(v) = p2v_value {
		props.push(Property::new(
			ETrackedDeviceProperty::Prop_SecondsFromPhotonsToVblank_Float,
			PropertyValue::Float(v),
		));
	}
	if DIRECT_MODE_BACKEND
		.get()
		.eq_ignore_ascii_case("liquidvr009")
	{
		props.push(Property::new(
			ETrackedDeviceProperty::Prop_HasDriverDirectModeComponent_Bool,
			PropertyValue::Bool(true),
		));
	}
	set_properties(container, props);
}

#[impl_vtables(IVRDisplayComponent)]
struct HmdDisplay {
	lens: Rc<dyn LensClient>,
	mode: Mode,
	render_target: (u32, u32),
	projections: [LeftRightTopBottom; 2],
	inverse: bool,
}

#[cfg(windows)]
type ComputeDistortionCpp = unsafe extern "C" fn(
	&VtableRef<IVRDisplayComponentVtable>,
	*mut DistortionCoordinates_t,
	EVREye,
	f32,
	f32,
) -> *mut DistortionCoordinates_t;

#[cfg(windows)]
unsafe extern "C" fn compute_distortion_cpp(
	this: &VtableRef<IVRDisplayComponentVtable>,
	pResult: *mut DistortionCoordinates_t,
	eEye: EVREye,
	fU: f32,
	fV: f32,
) -> *mut DistortionCoordinates_t {
	let top = unsafe { &*(this as *const _ as *const WithVtables<HmdDisplay>) };
	let result = IVRDisplayComponent::ComputeDistortion(&**top, eEye, fU, fV);
	unsafe { pResult.write(result) };
	pResult
}

fn make_hmd_display(
	lens: Rc<dyn LensClient>,
	mode: Mode,
	render_target: (u32, u32),
) -> WithVtables<HmdDisplay> {
	let projections = [Eye::Left, Eye::Right].map(|eye| {
		lens.project(eye).unwrap_or_else(|err| {
			error!("failed to query lens projection: {err}");
			StubClient
				.project(eye)
				.expect("stub projection never fails")
		})
	});
	let inverse = projections[0].top > projections[0].bottom;
	WithVtables::new(HmdDisplay {
		lens,
		mode,
		render_target,
		projections,
		inverse,
	})
}

#[cfg(not(windows))]
fn create_display(
	lens: Rc<dyn LensClient>,
	mode: Mode,
	render_target: (u32, u32),
) -> *mut c_void {
	let display = Box::leak(Box::new(make_hmd_display(lens, mode, render_target)));
	VtableRef::into_raw_mut(HasVtable::<IVRDisplayComponentVtable>::get_mut(display)) as *mut c_void
}

#[cfg(windows)]
fn create_display(
	lens: Rc<dyn LensClient>,
	mode: Mode,
	render_target: (u32, u32),
) -> *mut c_void {
	let display = Box::leak(Box::new(make_hmd_display(lens, mode, render_target)));
	let generated = &IVRDisplayComponentVtableForHmdDisplay;
	let table = Box::leak(Box::new(IVRDisplayComponentVtable {
		GetWindowBounds: generated.GetWindowBounds,
		IsDisplayOnDesktop: generated.IsDisplayOnDesktop,
		IsDisplayRealDisplay: generated.IsDisplayRealDisplay,
		GetRecommendedRenderTargetSize: generated.GetRecommendedRenderTargetSize,
		GetEyeOutputViewport: generated.GetEyeOutputViewport,
		GetProjectionRaw: generated.GetProjectionRaw,
		ComputeDistortion: unsafe {
			std::mem::transmute::<ComputeDistortionCpp, _>(compute_distortion_cpp)
		},
		ComputeInverseDistortion: generated.ComputeInverseDistortion,
	}));
	unsafe { (*display.vtables_mut()).0 = VtableRef::new(table) };
	VtableRef::into_raw_mut(HasVtable::<IVRDisplayComponentVtable>::get_mut(display)) as *mut c_void
}

fn set_window_bounds(
	mode: Mode,
	pnX: *mut i32,
	pnY: *mut i32,
	pnWidth: *mut u32,
	pnHeight: *mut u32,
) {
	let Mode { width, height, .. } = mode;
	unsafe {
		*pnX = 0;
		*pnY = 0;
		*pnWidth = width;
		*pnHeight = height;
	}
}

/// Scale the native per-eye target and round each dimension to the nearest
/// even pixel count. The panel mode and eye output viewports are not scaled.
fn scaled_render_target(native: (u32, u32), ratio: f64) -> Option<(u32, u32)> {
	if !ratio.is_finite() || ratio < 1.0 {
		return None;
	}
	let scale = |size: u32| {
		let pixels = (f64::from(size) * ratio / 2.0).round() * 2.0;
		if pixels.is_finite() && pixels >= f64::from(size) && pixels <= f64::from(u32::MAX) {
			Some(pixels as u32)
		} else {
			None
		}
	};
	Some((scale(native.0)?, scale(native.1)?))
}

fn recommended_render_target(mode: Mode, calibration: Option<&HtcLens>) -> (u32, u32) {
	let native = (mode.width / 2, mode.height);
	if CALIBRATED_RENDER_TARGET.get() {
		if let Some(ratio) = calibration.and_then(|lens| lens.enlarge_ratio().ok()) {
			if let Some((width, height)) = scaled_render_target(native, ratio) {
				info!("Recommended render target: {width}x{height}, enlarge_ratio={ratio:.7}");
				return (width, height);
			}
		}
		warn!("calibrated render target unavailable; using native per-eye size");
	}
	info!(
		"Recommended render target: {}x{} (native per-eye size)",
		native.0, native.1
	);
	native
}

#[cfg(test)]
mod render_target_tests {
	use super::scaled_render_target;

	#[test]
	fn scales_and_aligns_per_eye_dimensions() {
		assert_eq!(scaled_render_target((2448, 2448), 1.0), Some((2448, 2448)));
		assert_eq!(
			scaled_render_target((2448, 2448), 1.7893),
			Some((4380, 4380))
		);
		assert_eq!(scaled_render_target((1840, 1836), 1.5), Some((2760, 2754)));
	}

	#[test]
	fn rejects_invalid_or_overflowing_ratios() {
		for ratio in [0.0, -1.0, 0.9, f64::NAN, f64::INFINITY, f64::MAX] {
			assert_eq!(scaled_render_target((2448, 2448), ratio), None);
		}
	}
}

fn set_eye_output_viewport(
	mode: Mode,
	eEye: EVREye,
	pnX: *mut u32,
	pnY: *mut u32,
	pnWidth: *mut u32,
	pnHeight: *mut u32,
) {
	let Mode { width, height, .. } = mode;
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

impl IVRDisplayComponent for HmdDisplay {
	fn GetWindowBounds(&self, pnX: *mut i32, pnY: *mut i32, pnWidth: *mut u32, pnHeight: *mut u32) {
		set_window_bounds(self.mode, pnX, pnY, pnWidth, pnHeight);
	}

	fn IsDisplayOnDesktop(&self) -> bool {
		false
	}

	fn IsDisplayRealDisplay(&self) -> bool {
		true
	}

	fn GetRecommendedRenderTargetSize(&self, pnWidth: *mut u32, pnHeight: *mut u32) {
		unsafe {
			*pnWidth = self.render_target.0;
			*pnHeight = self.render_target.1;
		}
	}

	fn GetEyeOutputViewport(
		&self,
		eEye: EVREye,
		pnX: *mut u32,
		pnY: *mut u32,
		pnWidth: *mut u32,
		pnHeight: *mut u32,
	) {
		set_eye_output_viewport(self.mode, eEye, pnX, pnY, pnWidth, pnHeight);
	}

	fn GetProjectionRaw(
		&self,
		eEye: EVREye,
		pfLeft: *mut f32,
		pfRight: *mut f32,
		pfTop: *mut f32,
		pfBottom: *mut f32,
	) {
		let result = self.projections[map_eye(eEye) as usize];
		unsafe {
			*pfLeft = result.left;
			*pfRight = result.right;
			if self.inverse {
				*pfTop = result.bottom;
				*pfBottom = result.top;
			} else {
				*pfTop = result.top;
				*pfBottom = result.bottom;
			}
		}
	}

	fn ComputeDistortion(&self, eEye: EVREye, fU: f32, fV: f32) -> DistortionCoordinates_t {
		let distort = |lens: &dyn LensClient| -> Result<DistortionCoordinates_t> {
			let result = lens.distort(
				map_eye(eEye),
				[fU, if self.inverse { 1.0 - fV } else { fV }],
			)?;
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
				distort(&StubClient).expect("stub distortion never fails")
			}
		}
	}
	fn ComputeInverseDistortion(
		&self,
		pResult: *mut HmdVector2_t,
		eEye: EVREye,
		unChannel: u32,
		fU: f32,
		fV: f32,
	) -> i32 {
		use std::sync::atomic::{AtomicUsize, Ordering};

		static CALLS: [AtomicUsize; 3] = [
			AtomicUsize::new(0),
			AtomicUsize::new(0),
			AtomicUsize::new(0),
		];

		if pResult.is_null()
			|| unChannel > 2
			|| !fU.is_finite()
			|| !fV.is_finite()
			{
				return 0;
			}

			const EPSILON: f32 = 0.00001;
		const H: f32 = 0.001;
		const MAX_ITERATIONS: usize = 32;

		let eye = map_eye(eEye);
		let target = [fU, fV];

		let sample = |uv: [f32; 2]| -> Option<[f32; 2]> {
			let result = self.lens.distort(
				eye,
				[
					uv[0],
					if self.inverse {
						1.0 - uv[1]
					} else {
						uv[1]
					},
				],
			).ok()?;

			let value = match unChannel {
				0 => result.red,
				1 => result.blue,
				2 => result.green,
				_ => return None,
			};

			if value.iter().all(|v| v.is_finite()) {
				Some(value)
			} else {
				None
			}
		};
		const EDGE_EPSILON: f32 = 0.0002;

		let converged = |uv: [f32; 2], error: f32| -> bool {
			let at_edge = uv.iter().any(|&v| {
				v <= 0.000001 || v >= 0.999999
			});

			error <= EPSILON * EPSILON
			|| (at_edge && error <= EDGE_EPSILON * EDGE_EPSILON)
		};

		let solve = |start: [f32; 2]| -> Option<[f32; 2]> {
			let mut uv = start;

			for _ in 0..MAX_ITERATIONS {
				let value = sample(uv)?;

				let ex = target[0] - value[0];
				let ey = target[1] - value[1];

				let error = ex * ex + ey * ey;

				if converged(uv, error) {
					return Some(uv);
				}

				// Numerical Jacobian.
				let u0 = (uv[0] - H).max(0.0);
				let u1 = (uv[0] + H).min(1.0);
				let v0 = (uv[1] - H).max(0.0);
				let v1 = (uv[1] + H).min(1.0);

				let a = sample([u0, uv[1]])?;
				let b = sample([u1, uv[1]])?;
				let c = sample([uv[0], v0])?;
				let d = sample([uv[0], v1])?;

				let j00 = (b[0] - a[0]) / (u1 - u0);
				let j10 = (b[1] - a[1]) / (u1 - u0);
				let j01 = (d[0] - c[0]) / (v1 - v0);
				let j11 = (d[1] - c[1]) / (v1 - v0);

				let det = j00 * j11 - j01 * j10;

				if !det.is_finite() || det.abs() < 1e-8 {
					return None;
				}

				let du = (ex * j11 - ey * j01) / det;
				let dv = (ey * j00 - ex * j10) / det;

				let mut accepted = false;

				// Damped Newton step.
				for damping in [1.0_f32, 0.5, 0.25, 0.125, 0.0625] {
					let candidate = [
						(uv[0] + du * damping).clamp(0.0, 1.0),
						(uv[1] + dv * damping).clamp(0.0, 1.0),
					];

					if let Some(test) = sample(candidate) {
						let dx = target[0] - test[0];
						let dy = target[1] - test[1];

						if dx * dx + dy * dy < error {
							uv = candidate;
							accepted = true;
							break;
						}
					}
				}

				if !accepted {
					return None;
				}
			}

			let value = sample(uv)?;
			let dx = target[0] - value[0];
			let dy = target[1] - value[1];

			if converged(uv, dx * dx + dy * dy) {
				Some(uv)
			} else {
				None
			}
		};

		let seed = [
			fU.clamp(0.0, 1.0),
			if self.inverse {
				1.0 - fV.clamp(0.0, 1.0)
			} else {
				fV.clamp(0.0, 1.0)
			},
		];

		const SEED_SCALE: f32 = 0.85;

		let inner_seed = [
			0.5 + (seed[0] - 0.5) * SEED_SCALE,
			0.5 + (seed[1] - 0.5) * SEED_SCALE,
		];

		let result = solve(inner_seed)
		.or_else(|| solve(seed))
		.or_else(|| solve([0.5, 0.5]));




		let call = CALLS[unChannel as usize]
		.fetch_add(1, Ordering::Relaxed);

		if call < 512 || result.is_none() {
			info!(
				"[INVERSE-DIAG] call={}, eye={:?}, channel={}, \
				target={:?}, result={:?}",
				call,
				eEye,
				unChannel,
				target,
				result,
			);
		}

		match result {
			Some(uv) => {
				unsafe {
					*pResult = HmdVector2_t { v: uv };
				}
				1
			}
			None => 0,
		}
	}
	// fn ComputeInverseDistortion(
	// 	&self,
	// 	_pResult: *mut HmdVector2_t,
	// 	_eEye: EVREye,
	// 	_unChannel: u32,
	// 	_fU: f32,
	// 	_fV: f32,
	// ) -> i32 {
	// 	0
	// }
}

fn build_visibility_properties(lens: &dyn LensClient) -> Vec<Property> {
	if !VISIBILITY_MESHES.get() {
		info!("visibility meshes disabled via vivepro2.visibilityMeshes");
		return Vec::new();
	}

	let from_distortion = VISIBILITY_MESH_FROM_DISTORTION.get();
	let inverse = from_distortion
		&& lens.project(Eye::Left).map(|p| p.top > p.bottom).unwrap_or(false);
	info!(
		"visibility mesh boundary: {}",
		if from_distortion { "distortion-derived (experimental)" } else { "legacy intrinsics" }
	);
	const ENABLE_HIDDEN_MESH: bool = true;
	const ENABLE_VISIBLE_MESH: bool = true;
	const ENABLE_LINE_LOOP: bool = true;
	let standard_props = [
		ETrackedDeviceProperty::Prop_DisplayHiddenArea_Binary_Start,
		ETrackedDeviceProperty::Prop_DisplayHiddenArea_Standard_Right,
	];
	let inverse_props = [
		ETrackedDeviceProperty::Prop_DisplayHiddenArea_Inverse_Left,
		ETrackedDeviceProperty::Prop_DisplayHiddenArea_Inverse_Right,
	];
	let line_loop_props = [
		ETrackedDeviceProperty::Prop_DisplayHiddenArea_LineLoop_Left,
		ETrackedDeviceProperty::Prop_DisplayHiddenArea_LineLoop_Right,
	];

	let mut props = Vec::with_capacity(6);
	for (index, eye) in [Eye::Left, Eye::Right].into_iter().enumerate() {
		let boundary = if from_distortion {
			visibility_boundary(lens, eye, inverse)
		} else {
			match lens.hidden_mesh_boundary(eye) {
				Ok(mut boundary) => {
					// Preserve the previously tested expansion=1.0 path, including
					// its f32 recentering, without exposing another tuning control.
					for point in &mut boundary {
						let dx = point[0] - 0.5;
						let dy = point[1] - 0.5;
						let max_component = dx.abs().max(dy.abs());
						if max_component > 0.0 {
							let scale = 1.0_f32.min(0.5 / max_component);
							point[0] = 0.5 + dx * scale;
							point[1] = 0.5 + dy * scale;
						}
					}
					boundary
				}
				Err(err) => {
					warn!("failed to query legacy visibility boundary for {eye:?}: {err}");
					continue;
				}
			}
		};
		if boundary.is_empty() {
			warn!("failed to build visibility boundary for {eye:?}");
			continue;
		}

		 let meshes = triangulate_visibility(&boundary);
		info!(
			"visibility mesh eye={eye:?}: boundary={}, hidden_tris={}, visible_tris={}, line_vertices={}",
			boundary.len(),
			meshes.hidden.len() / 3,
			meshes.visible.len() / 3,
			meshes.line_loop.len()
		);

		let entries = [
			(ENABLE_HIDDEN_MESH, standard_props[index], meshes.hidden),
			(ENABLE_VISIBLE_MESH, inverse_props[index], meshes.visible),
			(ENABLE_LINE_LOOP, line_loop_props[index], meshes.line_loop),
		];

		for (enabled, property, vertices) in entries {
			if enabled && !vertices.is_empty() {
				info!(
					"Registering visibility mesh: eye={eye:?}, \
					property={}, vertices={}",
					property as u32,
					vertices.len(),
				);

				props.push(Property::new(
					property,
					PropertyValue::HiddenAreaMesh(vertices),
				));
			}
		}
	}

	props
}

#[cfg(test)]
mod ipd_filter_tests {
	use super::{ipd_hysteresis_lsbs, IpdFilter, IpdFilterAction, IPD_HYSTERESIS_MM, IPD_SETTLE_POLLS};

	#[test]
	fn initial_and_zero_handling() {
		let mut f = IpdFilter::new(ipd_hysteresis_lsbs(IPD_HYSTERESIS_MM));
		assert_eq!(f.update(0), IpdFilterAction::Ignore);
		assert_eq!(f.update(6620), IpdFilterAction::Report);
		assert_eq!(f.update(6620), IpdFilterAction::Ignore);
		assert!(!f.turning);
	}

	#[test]
	fn observed_01mm_wobble_is_suppressed() {
		let mut f = IpdFilter::new(50);
		assert_eq!(f.update(6620), IpdFilterAction::Report);
		assert_eq!(f.update(6630), IpdFilterAction::Suppressed);
		assert_eq!(f.update(6630), IpdFilterAction::Ignore);
		assert_eq!(f.update(6620), IpdFilterAction::Suppressed);
		assert_eq!(f.update(6660), IpdFilterAction::Suppressed);
		assert_eq!(f.update(6650), IpdFilterAction::Suppressed);
		assert!(!f.turning);
		assert_eq!(f.last_reported, 6620);
	}

	#[test]
	fn turning_reports_every_change_then_settles_back_to_hysteresis() {
		let mut f = IpdFilter::new(50);
		assert_eq!(f.update(6620), IpdFilterAction::Report);
		assert_eq!(f.update(6660), IpdFilterAction::Suppressed);
		assert_eq!(f.update(6670), IpdFilterAction::Report);
		assert!(f.turning);

		assert_eq!(f.update(6675), IpdFilterAction::Report);
		assert_eq!(f.update(6680), IpdFilterAction::Report);
		assert_eq!(f.update(6670), IpdFilterAction::Report);
		assert_eq!(f.update(6660), IpdFilterAction::Report);

		for _ in 0..(IPD_SETTLE_POLLS - 1) {
			assert_eq!(f.update(6660), IpdFilterAction::Ignore);
			assert!(f.turning);
		}
		assert_eq!(f.update(6650), IpdFilterAction::Report);
		assert!(f.turning);

		for _ in 0..IPD_SETTLE_POLLS {
			assert_eq!(f.update(6650), IpdFilterAction::Ignore);
		}
		assert!(!f.turning);
		assert_eq!(f.last_reported, 6650);

		assert_eq!(f.update(6660), IpdFilterAction::Suppressed);
		assert_eq!(f.update(6690), IpdFilterAction::Suppressed);
		assert_eq!(f.update(6700), IpdFilterAction::Report);
		assert!(f.turning);
	}

	#[test]
	fn reset_reinitializes_on_reconnect() {
		let mut f = IpdFilter::new(50);
		assert_eq!(f.update(6620), IpdFilterAction::Report);
		assert_eq!(f.update(6670), IpdFilterAction::Report);
		assert!(f.turning);
		f.reset();
		assert!(!f.turning);
		assert_eq!(f.update(6625), IpdFilterAction::Report);
	}

	#[test]
	fn hysteresis_lsb_conversion_defaults_invalid_values() {
		assert_eq!(ipd_hysteresis_lsbs(0.5), 50);
		assert_eq!(ipd_hysteresis_lsbs(0.0), 50);
		assert_eq!(ipd_hysteresis_lsbs(f32::NAN), 50);
		assert_eq!(ipd_hysteresis_lsbs(0.25), 25);
	}
}

#[impl_vtables(ITrackedDeviceServerDriver)]
pub struct HmdDriver {
	real: &'static VtableRef<ITrackedDeviceServerDriverVtable>,
	display: *mut c_void,
	direct_mode: OnceLock<usize>,
	#[cfg(windows)]
	direct_mode_009: OnceLock<usize>,
	#[cfg(windows)]
	liquidvr_009: OnceLock<usize>,
	lens_model: Option<Arc<HtcLens>>,
	lens_inverse: bool,
	mode: Mode,
	render_target: (u32, u32),
	status_updater_stop: Arc<AtomicBool>,
	status_updater_thread: Mutex<Option<thread::JoinHandle<()>>>,
	visibility_properties: Vec<Property>,
}

fn ipd_hysteresis_lsbs(mm: f32) -> u16 {
	let mm = if mm.is_finite() && mm > 0.0 {
		mm
	} else {
		IPD_HYSTERESIS_MM
	};
	(mm * IPD_RAW_PER_MM).round().clamp(1.0, 2000.0) as u16
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum IpdFilterAction {
	Ignore,
	Report,
	Suppressed,
}

struct IpdFilter {
	last_reported: u16,
	last_sampled: u16,
	threshold_lsbs: u16,
	turning: bool,
	quiet_polls: u8,
}

impl IpdFilter {
	fn new(threshold_lsbs: u16) -> Self {
		Self {
			last_reported: 0,
			last_sampled: 0,
			threshold_lsbs: threshold_lsbs.max(1),
			turning: false,
			quiet_polls: 0,
		}
	}

	fn reset(&mut self) {
		self.last_reported = 0;
		self.last_sampled = 0;
		self.turning = false;
		self.quiet_polls = 0;
	}

	fn update(&mut self, ipd: u16) -> IpdFilterAction {
		if ipd == 0 {
			return IpdFilterAction::Ignore;
		}
		let sample_changed = ipd != self.last_sampled;
		self.last_sampled = ipd;
		if self.last_reported == 0 {
			self.last_reported = ipd;
			self.turning = false;
			self.quiet_polls = 0;
			return IpdFilterAction::Report;
		}
		if !self.turning {
			if ipd.abs_diff(self.last_reported) >= self.threshold_lsbs {
				self.turning = true;
				self.quiet_polls = 0;
				self.last_reported = ipd;
				return IpdFilterAction::Report;
			}
			return if sample_changed {
				IpdFilterAction::Suppressed
			} else {
				IpdFilterAction::Ignore
			};
		}
		if sample_changed {
			self.quiet_polls = 0;
			self.last_reported = ipd;
			return IpdFilterAction::Report;
		}
		self.quiet_polls = self.quiet_polls.saturating_add(1);
		if self.quiet_polls >= IPD_SETTLE_POLLS {
			self.turning = false;
			self.quiet_polls = 0;
			self.last_reported = ipd;
		}
		IpdFilterAction::Ignore
	}
}

fn run_status_updater(
	container: PropertyContainerHandle_t,
	mut input: HmdInput,
	mode: Mode,
	render_target: (u32, u32),
	device_index: u32,
	stop: &AtomicBool,
) -> Result<()> {
	let mut vive = ViveDevice::open_first()?;
	vive.set_status_polling(true)?;
	// let (overlay, overlay_ipd) = mpsc::channel();
	// if let Err(err) = thread::Builder::new()
	// 	.name("vive-ipd-overlay".to_owned())
	// 	.spawn(move || run_ipd_overlay(overlay_ipd))
	// {
	// 	warn!("failed to spawn ipd overlay: {err}");
	// }
	let mut audio_keys = HmdAudioKeys::default();
	let mut ipd_filter = IpdFilter::new(ipd_hysteresis_lsbs(IPD_HYSTERESIS_MM));
	info!(
		"IPD hysteresis: {:.2} mm ({} raw LSBs, settle after {} unchanged polls)",
		IPD_HYSTERESIS_MM,
		ipd_filter.threshold_lsbs,
		IPD_SETTLE_POLLS
	);
	let mut last_status = Instant::now();
	// Real-time brightness: follow SteamVR's analog-gain slider (analogGain),
	// which the Video-settings brightness slider writes.
	let mut last_brightness = brightness_from_gain(ANALOG_GAIN.get());
	let mut last_nc = NOISE_CANCEL.get();
	let mut last_sound_boost = SOUND_BOOST.get();
	while !stop.load(Ordering::Relaxed) {
		let brightness = brightness_from_gain(ANALOG_GAIN.get());
		if brightness != last_brightness {
			last_brightness = brightness;
			if let Err(e) = vive.set_brightness(brightness) {
				warn!("brightness update failed: {e}");
			}
		}
		// Real-time microphone noise cancellation: follow the vivepro2.noiseCancel
		// toggle in the Vive Pro 2 settings section; applies without a restart.
		let nc = NOISE_CANCEL.get();
		if nc != last_nc {
			last_nc = nc;
			if let Err(e) = vive.toggle_noise_canceling(nc) {
				warn!("noise-cancel update failed: {e}");
			}
		}
		let sound_boost = SOUND_BOOST.get();
		if sound_boost != last_sound_boost {
			last_sound_boost = sound_boost;
			if let Err(e) = vive.set_sound_boost(sound_boost) {
				warn!("sound-boost update failed: {e}");
			}
		}
		match vive.read_status(500) {
			Ok(Some(status)) => {
				last_status = Instant::now();
				if let Err(e) = input.update(&status) {
					warn!("hmd input update failed: {e}")
				}
				let audio_update = audio_keys.update(
					status,
					HmdAudioSettings {
						volume: VOLUME.get().clamp(0, 100) as u8,
						mic_muted: MIC_MUTED.get(),
						volume_limit: VOLUME_LIMIT.get(),
						volume_limit_percent: VOLUME_LIMIT_PERCENT.get().clamp(0, 100) as u8,
					},
				);
				if let Some(volume) = audio_update.volume {
					VOLUME.set(volume as i32);
				}
				if let Some(muted) = audio_update.mic_muted {
					MIC_MUTED.set(muted);
				}
				match ipd_filter.update(status.ipd) {
					IpdFilterAction::Report => {
						info!("ipd reported: {:.6}m", status.ipd_meters());
						set_properties(
							container,
							vec![Property::new(
								ETrackedDeviceProperty::Prop_UserIpdMeters_Float,
								PropertyValue::Float(status.ipd_meters()),
							)],
						);
					}
					IpdFilterAction::Suppressed | IpdFilterAction::Ignore => {}
				}
			}
			Ok(None) if last_status.elapsed() > STATUS_TIMEOUT => {
				warn!("no hmd status reports, re-enabling polling");
				if let Err(e) = vive.set_status_polling(true) {
					warn!("status polling re-enable failed: {e}");
				}
				last_status = Instant::now();
			}
			Ok(None) => {}
			Err(err) => {
				// Cable yank / linkbox power loss. Previously this error unwound
				// the whole thread (finding 1): status polling, IPD, HMD buttons
				// and the brightness mirror died for the rest of the session, and
				// nothing reprogrammed the video bridge (finding 2: `set_mode`
				// only ever ran in `prepare_hmd` at Init), so a power-cycled
				// bridge stayed dark until SteamVR restarted. Watch for
				// re-enumeration instead and replay the bridge bring-up.
				warn!("hmd hid error ({err}); watching for reconnect");
				if !wait_for_reconnect(&mut vive, mode, stop) {
					return Ok(());
				}
				// Re-supply the DSC/display table that Activate sets at boot. The
				// compositor consumes props 2110/2111/2112 (DSC) only at mode-set,
				// and the reconnect path never re-ran this, so after a yank the
				// GPU-side DSC engine was never re-armed -> DSC-only black. Same
				// values, idempotent.
				set_hmd_properties(container, mode);
				// Bridge is back and reporting; nudge the compositor to re-modeset.
				nudge_compositor_remodeset(device_index, render_target);
				ipd_filter.reset();
				last_status = Instant::now();
				last_brightness = brightness_from_gain(ANALOG_GAIN.get());
				last_nc = NOISE_CANCEL.get();
			}
		}
	}
	Ok(())
}

/// Blocks until the HMD re-enumerates on the bus (or `stop` is requested),
/// then replays the bridge bring-up that `prepare_hmd` performs at Init:
/// codec registers + panel-ready, the display mode (which ends in a
/// `chipreset` that can drop the HID interface again - hence the second
/// reopen), status polling, noise-cancel and brightness. Returns false only
/// when `stop` was requested while watching.
fn wait_for_reconnect(vive: &mut ViveDevice, mode: Mode, stop: &AtomicBool) -> bool {
	while !stop.load(Ordering::Relaxed) {
		thread::sleep(Duration::from_millis(500));
		if let Ok(fresh) = ViveDevice::open_first() {
			*vive = fresh;
			break;
		}
	}
	if stop.load(Ordering::Relaxed) {
		return false;
	}
	info!("hmd reappeared; reprogramming bridge for mode {}", mode.id);
	for attempt in 1..=2 {
		// The HID interface can appear before the bridge's MCU has finished
		// booting; writes that land mid-boot are accepted but never take
		// effect. Settle before touching the bridge.
		thread::sleep(Duration::from_millis(2000));
		if let Err(e) = vive.prepare_display() {
			warn!("reconnect: prepare_display failed: {e}");
		}
		if let Err(e) = vive.set_mode(mode.id) {
			warn!("reconnect: set_mode failed: {e}");
		}
		// The `chipreset` inside set_mode settles the bridge and may
		// re-enumerate the HID interface; give it time and pick up the fresh
		// handle if so.
		thread::sleep(Duration::from_millis(1500));
		if let Ok(fresh) = ViveDevice::open_first() {
			*vive = fresh;
		}
		if let Err(e) = vive.set_status_polling(true) {
			warn!("reconnect: status polling enable failed: {e}");
		}
		// Verify the bridge is actually alive this time: a status report
		// proves the MCU is up and the HID path is live, not just accepted.
		let mut alive = false;
		for _ in 0..8 {
			match vive.read_status(250) {
				Ok(Some(_)) => {
					alive = true;
					break;
				}
				Ok(None) => {}
				Err(_) => break,
			}
		}
		if alive {
			info!("bridge reprogrammed and reporting status (attempt {attempt})");
			if let Err(e) = vive.toggle_noise_canceling(NOISE_CANCEL.get()) {
				warn!("reconnect: noise-cancel re-apply failed: {e}");
			}
			if let Err(e) = vive.set_sound_boost(SOUND_BOOST.get()) {
				warn!("reconnect: sound-boost re-apply failed: {e}");
			}
			if let Err(e) = vive.set_brightness(brightness_from_gain(ANALOG_GAIN.get())) {
				warn!("reconnect: brightness re-apply failed: {e}");
			}
			return true;
		}
		warn!("bridge not reporting after reprogram (attempt {attempt}); retrying");
	}
	warn!("resuming status loop without bridge verification");
	if let Err(e) = vive.toggle_noise_canceling(NOISE_CANCEL.get()) {
		warn!("reconnect: noise-cancel re-apply failed: {e}");
	}
	if let Err(e) = vive.set_sound_boost(SOUND_BOOST.get()) {
		warn!("reconnect: sound-boost re-apply failed: {e}");
	}
	if let Err(e) = vive.set_brightness(brightness_from_gain(ANALOG_GAIN.get())) {
		warn!("reconnect: brightness re-apply failed: {e}");
	}
	true
}

/// Empirical re-modeset trigger (see `agents/reconnect-black-screen.md`).
///
/// After a yank the compositor's NvAPI direct-mode display goes stale and never
/// re-runs `Creating nvapi display`, so the HMD stays black even though the bridge
/// has been reprogrammed and the DP sink re-locked. `SetRecommendedRenderTargetSize`
/// is the only push-based driver -> compositor lever that touches the display path;
/// re-asserting the current per-eye render-target size may make the compositor
/// re-evaluate and re-create its display. Empirically a no-op (confirmed
/// 2026-12-20): the compositor ignores it and never re-runs `Creating nvapi
/// display`. Kept as a hook in case a push-based re-modeset lever is found.
fn nudge_compositor_remodeset(device_index: u32, render_target: (u32, u32)) {
	let host = match get_interface::<IVRServerDriverHostVtable>(IVRServerDriverHost_Version) {
		Ok(host) => host,
		Err(err) => {
			warn!("remodeset nudge: driver host unavailable: {err}");
			return;
		}
	};
	// Per-eye render-target size, matching IVRDisplayComponent::GetRecommendedRenderTargetSize.
	let (width, height) = render_target;
	info!(
		"remodeset nudge: SetRecommendedRenderTargetSize(device {device_index}, {width}x{height})"
	);
	host.SetRecommendedRenderTargetSize(device_index, width, height);
}

impl ITrackedDeviceServerDriver for HmdDriver {
	fn Activate(&self, unObjectId: u32) -> EVRInitError {
		let res = self.real.Activate(unObjectId);
		if res != EVRInitError::VRInitError_None {
			return res;
		}
		info!("hmd activated as device {unObjectId}");
		let container = PROPERTIES.TrackedDeviceToPropertyContainer(unObjectId);
		log_hmd_timing_properties(container, "before set_hmd_properties");
		set_hmd_properties(container, self.mode);
		log_hmd_timing_properties(container, "after set_hmd_properties");
		if !self.visibility_properties.is_empty() {
			set_properties(container, self.visibility_properties.clone());
		}
		if let Err(err) = ViveDevice::open_first().and_then(|vive| vive.set_panel_ready()) {
			warn!("failed to enable hmd panel: {err}");
		}

		self.status_updater_stop.store(false, Ordering::Relaxed);
		let stop = self.status_updater_stop.clone();
		let mode = self.mode;
		let render_target = self.render_target;
		let device_index = unObjectId;
		match thread::Builder::new()
			.name("vive-status".to_owned())
			.spawn(move || {
				if let Err(err) = HmdInput::new(container).and_then(|input| {
					run_status_updater(container, input, mode, render_target, device_index, &stop)
				}) {
					error!("status updater failed: {err}");
				}
			}) {
			Ok(handle) => {
				*self
					.status_updater_thread
					.lock()
					.expect("status updater lock") = Some(handle);
			}
			Err(err) => error!("failed to spawn status updater: {err}"),
		}

		EVRInitError::VRInitError_None
	}

	fn Deactivate(&self) {
		self.status_updater_stop.store(true, Ordering::Relaxed);
		if let Some(handle) = self
			.status_updater_thread
			.lock()
			.expect("status updater lock")
			.take()
		{
			if handle.join().is_err() {
				warn!("status updater thread panicked");
			}
		}
		if let Err(err) = ViveDevice::open_first().and_then(|vive| vive.set_panel_standby()) {
			warn!("failed to put hmd panel in standby: {err}");
		}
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
		} else if name == unsafe { CStr::from_ptr(IVRDriverDirectModeComponent_Version) } {
			let backend = DIRECT_MODE_BACKEND.get();
			info!(
				"DirectMode component request: underlying null={} (vivepro2.directModeBackend={backend})",
				real.is_null()
			);
			#[cfg(windows)]
			if backend.eq_ignore_ascii_case("liquidvr009") {
				return *self.liquidvr_009.get_or_init(|| {
					crate::driver::self_009_liquidvr::create_ptr(
						self.lens_model.clone(),
						self.lens_inverse,
						self.mode,
					) as usize
				}) as *mut c_void;
			}
			if real.is_null() {
				return real;
			}
			#[cfg(windows)]
			if backend.eq_ignore_ascii_case("prototype") {
				return *self.direct_mode_009.get_or_init(|| {
					crate::driver::direct_mode_009::DirectMode009Prototype::wrap(real) as usize
				}) as *mut c_void;
			}
			*self
				.direct_mode
				.get_or_init(|| DirectModeAdapter::wrap(real) as usize) as *mut c_void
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
	visibility_properties: Vec<Property>,
	mode: Mode,
	render_target: (u32, u32),
	lens_model: Option<Arc<HtcLens>>,
	lens_inverse: bool,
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
		direct_mode: OnceLock::new(),
		#[cfg(windows)]
		direct_mode_009: OnceLock::new(),
		#[cfg(windows)]
		liquidvr_009: OnceLock::new(),
		lens_model: prepared.lens_model.clone(),
		lens_inverse: prepared.lens_inverse,
		mode: prepared.mode,
		render_target: prepared.render_target,
		status_updater_stop: Default::default(),
		status_updater_thread: Default::default(),
		visibility_properties: prepared.visibility_properties.clone(),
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
	vive.prepare_display()?;

	let mode = {
		let res = HMD_RESOLUTION.get();
		let modes = vive.query_modes();
		let mode = *modes.iter().find(|m| m.id == res as u8).unwrap_or(
			modes
				.first()
				.expect("device has at least one mode if opened"),
		);
		HMD_RESOLUTION.set(mode.id as i32);

		info!(
			"setting display mode {}: {}x{} at {} Hz",
			mode.id, mode.width, mode.height, mode.frame_rate
		);
		vive.set_mode(mode.id)?;
		mode
	};
	{
		let nc = NOISE_CANCEL.get();
		NOISE_CANCEL.set(nc);

		vive.toggle_noise_canceling(nc)?;
		vive.set_sound_boost(SOUND_BOOST.get())?;
	}
	{
		// Brightness is driven at runtime by SteamVR's analog-gain slider
		// (steamvr.analogGain); apply the current value here and let the
		// status-thread watcher keep it in sync.
		let configured_gain = ANALOG_GAIN.get();
		let gain = normalized_gain(configured_gain);
		if configured_gain != gain {
			info!("normalizing steamvr.analogGain from {configured_gain} to {gain}");
			ANALOG_GAIN.set(gain);
		}
		let brightness = brightness_from_gain(gain);
		info!("display brightness: gain {gain:.3} -> {brightness}");
		vive.set_brightness(brightness)?;
	}

	let vive_config = vive.read_config()?;

	let lens_json = vive_config.inhouse_lens_correction.clone();
	let mut builtin_lens: Option<Rc<dyn LensClient>> = None;
	if LENS_BACKEND.get().eq_ignore_ascii_case("dll") {
		info!("using LibLensDistortion.dll lens model (vivepro2.lensBackend=dll)");
	} else {
		match HtcLens::from_inhouse_json(lens_json.clone()) {
			Ok(model) => {
				info!("using built-in pure-Rust HTC lens model (vivepro2.lensBackend=htc)");
				builtin_lens = Some(Rc::new(model));
			}
			Err(err) => {
				warn!("built-in HTC lens model failed to load ({err}); falling back to LibLensDistortion.dll");
			}
		}
	}
	let mut lens_available = true;
	let lens = builtin_lens.unwrap_or_else(|| {
		LensLibrary::new()
			.and_then(|e| {
				e.set_config(lens_json.clone())?;
				Ok(e)
			})
			.map(|v| Rc::new(v) as Rc<dyn LensClient>)
			.unwrap_or_else(|e| {
				fatal(format!("Lens distortion library is failed to load, HMD image most probaly will be distorted and unusable.\nError: {e}"));
				lens_available = false;
				Rc::new(StubClient)
			})
	});

	let mesh_build_start = Instant::now();
	let visibility_properties = build_visibility_properties(lens.as_ref());
	info!(
		"visibility mesh build finished in {:?} ({} properties)",
		mesh_build_start.elapsed(),
		visibility_properties.len()
	);
	let lens_model = HtcLens::from_inhouse_json(lens_json.clone())
		.ok()
		.map(Arc::new);
	let lens_inverse = lens
		.project(Eye::Left)
		.map(|p| p.top > p.bottom)
		.unwrap_or(false);
	// Both backends use the same factory calibration. Do not query undocumented
	// DLL exports or apply calibrated scaling to the identity fallback.
	let calibration = if lens_available {
		lens_model.as_deref()
	} else {
		None
	};
	let render_target = recommended_render_target(mode, calibration);
	let display = create_display(lens, mode, render_target);
	PREPARED_HMD
		.set(PreparedHmd {
			display,
			visibility_properties,
			mode,
			render_target,
			lens_model,
			lens_inverse,
		})
		.map_err(|_| Error::Internal("hmd is already prepared"))?;

	hook_tracked_device_added(tracked_device_added)
}

#[cfg(not(windows))]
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

#[cfg(windows)]
fn fatal(s: String) {
	#[link(name = "user32")]
	unsafe extern "system" {
		fn MessageBoxW(
			window: *mut c_void,
			text: *const u16,
			caption: *const u16,
			kind: u32,
		) -> i32;
	}
	const MB_ICONERROR: u32 = 0x10;

	let text = s.encode_utf16().chain(Some(0)).collect::<Vec<_>>();
	let caption = "Vive Pro 2 driver\0".encode_utf16().collect::<Vec<_>>();
	unsafe {
		MessageBoxW(
			std::ptr::null_mut(),
			text.as_ptr(),
			caption.as_ptr(),
			MB_ICONERROR,
		)
	};
}
