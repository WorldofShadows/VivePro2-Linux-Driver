use std::sync::Mutex;
use std::time::Instant;

use cppvtbl::{impl_vtables, HasVtable, VtableRef, WithVtables};
use frame_synthesis::d3d11::{create_d3d11_device, SharedTextureCache};
use tracing::{info, warn};
use windows::core::Interface;
use windows::Win32::Graphics::Direct3D11::ID3D11DeviceContext;
use windows::Win32::Graphics::Dxgi::IDXGIKeyedMutex;

use crate::openvr::{
	DriverDirectMode_FrameTiming, DriverDirectMode_SubmitLayerPerEye_t,
	DriverDirectMode_SwapTextureSetDesc_t, DriverDirectMode_SwapTextureSet_t,
	DriverDirectMode_Throttling_t, IVRDriverDirectModeComponent,
	IVRDriverDirectModeComponentVtable, SharedTextureHandle_t,
};

const WINDOW_PRESENTS: u32 = 300;

#[derive(Default)]
struct WindowStats {
	presents: u32,
	layers_since_present: u32,
	layer_sum: u64,
	frames_over_two_layers: u32,
	pred_sum_ms: f64,
	pred_min_ms: f32,
	pred_max_ms: f32,
	pred_samples: u32,
	present_cpu_sum_ms: f64,
	present_cpu_max_ms: f64,
	throttle_frames: u32,
	throttle_max_frames: u32,
	add_predict_max: u32,
}

struct ProtoState {
	window: WindowStats,
	swap_sets_created: u32,
	last_timing: Option<(u32, u32, u32, u32)>,
	timing_calls: u32,
	create_calls: u32,
	submit_calls: u32,
	present_calls: u32,
	post_present_calls: u32,
}

struct SceneState {
	_context: ID3D11DeviceContext,
	cache: SharedTextureCache,
	sync_checked_handle: SharedTextureHandle_t,
	open_failures: u32,
}

#[impl_vtables(IVRDriverDirectModeComponent)]
pub struct DirectMode009Prototype {
	real: &'static VtableRef<IVRDriverDirectModeComponentVtable>,
	state: Mutex<ProtoState>,
	scene: Option<Mutex<SceneState>>,
}

impl DirectMode009Prototype {
	pub fn wrap(real: *mut std::ffi::c_void) -> *mut std::ffi::c_void {
		if real.is_null() {
			return real;
		}
		let scene = match create_d3d11_device() {
			Ok((device, context)) => Some(Mutex::new(SceneState {
				_context: context,
				cache: SharedTextureCache::new(device),
				sync_checked_handle: 0,
				open_failures: 0,
			})),
			Err(err) => {
				warn!("dm009 prototype D3D11 device init failed: {err}");
				None
			}
		};
		let component = Box::leak(Box::new(WithVtables::new(Self {
			real: unsafe { VtableRef::from_raw(real.cast()) },
			state: Mutex::new(ProtoState {
				window: WindowStats {
					pred_min_ms: f32::INFINITY,
					pred_max_ms: f32::NEG_INFINITY,
					..WindowStats::default()
				},
				swap_sets_created: 0,
				last_timing: None,
				timing_calls: 0,
				create_calls: 0,
				submit_calls: 0,
				present_calls: 0,
				post_present_calls: 0,
			}),
			scene,
		})));
		info!("dm009 prototype component created for underlying 009 {real:p}");
		VtableRef::into_raw_mut(HasVtable::<IVRDriverDirectModeComponentVtable>::get_mut(
			component,
		)) as *mut std::ffi::c_void
	}

	fn check_sync_texture(&self, handle: SharedTextureHandle_t) {
		if handle == 0 {
			return;
		}
		let Some(scene) = &self.scene else {
			return;
		};
		let mut scene = scene.lock().expect("dm009 scene lock");
		if scene.sync_checked_handle == handle {
			return;
		}
		scene.sync_checked_handle = handle;
		match scene.cache.open(handle) {
			Ok(texture) => {
				let has_keyed_mutex = texture.texture.cast::<IDXGIKeyedMutex>().is_ok();
				info!(
					"dm009 syncTexture handle={handle:#x} opened ok, desc={}x{}, keyed_mutex={has_keyed_mutex}",
					texture.desc.Width, texture.desc.Height
				);
			}
			Err(err) => {
				scene.open_failures += 1;
				warn!("dm009 syncTexture handle={handle:#x} open failed: {err}");
			}
		}
	}

	fn sync_open_failures(&self) -> u32 {
		self.scene
			.as_ref()
			.map(|s| s.lock().expect("dm009 scene lock").open_failures)
			.unwrap_or(0)
	}

	fn flush_window_if_due(&self, state: &mut ProtoState) {
		if state.window.presents < WINDOW_PRESENTS {
			return;
		}
		let w = &state.window;
		let presents = w.presents as f64;
		let avg_layers = w.layer_sum as f64 / presents;
		let avg_pred = if w.pred_samples > 0 {
			w.pred_sum_ms / w.pred_samples as f64
		} else {
			0.0
		};
		let pred_min = if w.pred_samples > 0 {
			w.pred_min_ms
		} else {
			0.0
		};
		let pred_max = if w.pred_samples > 0 {
			w.pred_max_ms
		} else {
			0.0
		};
		let avg_present_ms = w.present_cpu_sum_ms / presents;
		let over_two = w.frames_over_two_layers;
		let present_max = w.present_cpu_max_ms;
		let throttle_frames = w.throttle_frames;
		let throttle_max = w.throttle_max_frames;
		let add_predict_max = w.add_predict_max;
		let last_timing = state.last_timing;
		let swap_sets_created = state.swap_sets_created;
		let open_failures = self.sync_open_failures();
		info!(
			"dm009 window {WINDOW_PRESENTS} presents: layers/frame avg {avg_layers:.2} (>2 layers in {over_two} frames), pose_pred_ms avg {avg_pred:.2} [{pred_min:.2}..{pred_max:.2}], real.Present cpu ms avg {avg_present_ms:.3} max {present_max:.3}, throttle frames {throttle_frames} (max frames {throttle_max}), add_predict max {add_predict_max}, last frame_timing {last_timing:?}, swap_sets_created {swap_sets_created}, sync_open_failures {open_failures}"
		);
		state.window = WindowStats {
			pred_min_ms: f32::INFINITY,
			pred_max_ms: f32::NEG_INFINITY,
			..WindowStats::default()
		};
	}
}

impl IVRDriverDirectModeComponent for DirectMode009Prototype {
	fn CreateSwapTextureSet(
		&self,
		unPid: u32,
		pSwapTextureSetDesc: *const DriverDirectMode_SwapTextureSetDesc_t,
		pOutSwapTextureSet: *mut DriverDirectMode_SwapTextureSet_t,
	) {
		self.real
			.CreateSwapTextureSet(unPid, pSwapTextureSetDesc, pOutSwapTextureSet);
		let mut state = self.state.lock().expect("dm009 state lock");
		state.create_calls += 1;
		state.swap_sets_created += 1;
		let call_no = state.create_calls;
		if call_no <= 8 {
			if let (Some(desc), Some(out_set)) = (unsafe { pSwapTextureSetDesc.as_ref() }, unsafe {
				pOutSwapTextureSet.as_ref()
			}) {
				info!(
					"dm009 CreateSwapTextureSet #{call_no} pid={unPid} {}x{} fmt={} samples={} -> handles {:?} flags {:#x}",
					desc.nWidth,
					desc.nHeight,
					desc.nFormat,
					desc.nSampleCount,
					out_set.rSharedTextureHandles,
					out_set.unTextureFlags
				);
			}
		}
	}

	fn DestroySwapTextureSet(&self, sharedTextureHandle: SharedTextureHandle_t) {
		info!("dm009 DestroySwapTextureSet handle={sharedTextureHandle:#x}");
		self.real.DestroySwapTextureSet(sharedTextureHandle);
	}

	fn DestroyAllSwapTextureSets(&self, unPid: u32) {
		info!("dm009 DestroyAllSwapTextureSets pid={unPid}");
		self.real.DestroyAllSwapTextureSets(unPid);
	}

	fn GetNextSwapTextureSetIndex(
		&self,
		sharedTextureHandles: *mut SharedTextureHandle_t,
		pIndices: *mut [u32; 2],
	) {
		self.real
			.GetNextSwapTextureSetIndex(sharedTextureHandles, pIndices);
	}

	fn SubmitLayer(&self, perEye: *const [DriverDirectMode_SubmitLayerPerEye_t; 2]) {
		{
			let mut state = self.state.lock().expect("dm009 state lock");
			state.submit_calls += 1;
			let call_no = state.submit_calls;
			state.window.layers_since_present += 1;
			if !perEye.is_null() {
				let layers = unsafe { &*perEye };
				for eye in layers {
					let pred_ms = eye.flHmdPosePredictionTimeInSecondsFromNow * 1000.0;
					state.window.pred_sum_ms += pred_ms as f64;
					state.window.pred_min_ms = state.window.pred_min_ms.min(pred_ms);
					state.window.pred_max_ms = state.window.pred_max_ms.max(pred_ms);
					state.window.pred_samples += 1;
				}
				if call_no <= 4 {
					let l = &layers[0];
					let r = &layers[1];
					info!(
						"dm009 SubmitLayer #{call_no}: L tex={:#x} depth={:#x} bounds=({:.3},{:.3})-({:.3},{:.3}) pred_s={:.5}; R tex={:#x} pred_s={:.5}; mHmdPose row0={:?}",
						l.hTexture,
						l.hDepthTexture,
						l.bounds.uMin,
						l.bounds.vMin,
						l.bounds.uMax,
						l.bounds.vMax,
						l.flHmdPosePredictionTimeInSecondsFromNow,
						r.hTexture,
						r.flHmdPosePredictionTimeInSecondsFromNow,
						l.mHmdPose.m[0]
					);
				}
			}
		}
		self.real.SubmitLayer(perEye);
	}

	fn Present(&self, syncTexture: SharedTextureHandle_t) {
		self.check_sync_texture(syncTexture);
		let start = Instant::now();
		self.real.Present(syncTexture);
		let elapsed_ms = start.elapsed().as_secs_f64() * 1000.0;

		let mut state = self.state.lock().expect("dm009 state lock");
		state.present_calls += 1;
		let call_no = state.present_calls;
		let w = &mut state.window;
		let layers_this_frame = w.layers_since_present;
		w.layers_since_present = 0;
		w.layer_sum += layers_this_frame as u64;
		if layers_this_frame > 2 {
			w.frames_over_two_layers += 1;
		}
		w.presents += 1;
		w.present_cpu_sum_ms += elapsed_ms;
		if elapsed_ms > w.present_cpu_max_ms {
			w.present_cpu_max_ms = elapsed_ms;
		}
		if call_no <= 4 {
			info!(
				"dm009 Present #{call_no} sync={syncTexture:#x}: layers_this_frame={layers_this_frame}, real.Present took {elapsed_ms:.3} ms"
			);
		}
		self.flush_window_if_due(&mut state);
	}

	fn PostPresent(&self, pThrottling: *const DriverDirectMode_Throttling_t) {
		{
			let mut state = self.state.lock().expect("dm009 state lock");
			state.post_present_calls += 1;
			if !pThrottling.is_null() {
				let t = unsafe { &*pThrottling };
				if t.nFramesToThrottle > 0 {
					state.window.throttle_frames += 1;
				}
				state.window.throttle_max_frames =
					state.window.throttle_max_frames.max(t.nFramesToThrottle);
				state.window.add_predict_max = state
					.window
					.add_predict_max
					.max(t.nAdditionalFramesToPredict);
				if state.post_present_calls <= 4 {
					info!(
						"dm009 PostPresent #{} throttle_frames={} additional_predict={}",
						state.post_present_calls, t.nFramesToThrottle, t.nAdditionalFramesToPredict
					);
				}
			}
		}
		self.real.PostPresent(pThrottling);
	}

	fn GetFrameTiming(&self, pFrameTiming: *mut DriverDirectMode_FrameTiming) {
		let in_flags = if pFrameTiming.is_null() {
			0
		} else {
			unsafe { (*pFrameTiming).m_nReprojectionFlags }
		};
		self.real.GetFrameTiming(pFrameTiming);

		let mut state = self.state.lock().expect("dm009 state lock");
		state.timing_calls += 1;
		let call_no = state.timing_calls;
		if !pFrameTiming.is_null() {
			let t = unsafe { &*pFrameTiming };
			if t.m_nSize as usize >= std::mem::size_of::<DriverDirectMode_FrameTiming>() {
				state.last_timing = Some((
					t.m_nNumFramePresents,
					t.m_nNumMisPresented,
					t.m_nNumDroppedFrames,
					t.m_nReprojectionFlags,
				));
				if call_no <= 5 {
					info!(
						"dm009 GetFrameTiming #{call_no}: size={} in_flags={in_flags:#x} out_flags={:#x} presents={} mispresented={} dropped={}",
						t.m_nSize,
						t.m_nReprojectionFlags,
						t.m_nNumFramePresents,
						t.m_nNumMisPresented,
						t.m_nNumDroppedFrames
					);
				}
			}
		}
	}
}
