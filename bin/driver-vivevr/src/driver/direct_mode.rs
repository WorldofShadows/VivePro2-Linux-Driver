use std::ffi::c_void;
use std::sync::Mutex;

#[cfg(windows)]
use std::collections::HashSet;

use cppvtbl::{impl_vtables, HasVtable, VtableRef, WithVtables};
#[cfg(windows)]
use frame_synthesis::d3d11::{create_d3d11_device, SharedTextureCache};
use frame_synthesis::{FrameTiming, PresentationAccounting, PresentedFrame};
use tracing::trace;
#[cfg(windows)]
use tracing::warn;
#[cfg(windows)]
use windows::Win32::Graphics::Direct3D11::ID3D11DeviceContext;

use crate::openvr::{
	DriverDirectMode_FrameTiming, DriverDirectMode_SubmitLayerPerEye_t,
	DriverDirectMode_SwapTextureSetDesc_t, DriverDirectMode_SwapTextureSet_t,
	DriverDirectMode_Throttling_t, IVRDriverDirectModeComponent,
	IVRDriverDirectModeComponentVtable, SharedTextureHandle_t,
};

const MAX_TRACKED_LAYERS: usize = 32;

type SubmittedLayer = [DriverDirectMode_SubmitLayerPerEye_t; 2];

struct PresentedLayers {
	frame: Option<PresentedFrame>,
	layers: Vec<SubmittedLayer>,
	overflow: bool,
}

#[derive(Default)]
struct LayerHistory {
	queued: Vec<SubmittedLayer>,
	presented: Option<PresentedLayers>,
	overflow: bool,
}

#[cfg(windows)]
struct SceneResources {
	_context: ID3D11DeviceContext,
	cache: SharedTextureCache,
	open_failures: HashSet<SharedTextureHandle_t>,
}

#[impl_vtables(IVRDriverDirectModeComponent)]
pub struct DirectModeAdapter {
	real: &'static VtableRef<IVRDriverDirectModeComponentVtable>,
	accounting: Mutex<PresentationAccounting>,
	history: Mutex<LayerHistory>,
	#[cfg(windows)]
	scene: Option<Mutex<SceneResources>>,
}

impl DirectModeAdapter {
	pub fn wrap(real: *mut c_void) -> *mut c_void {
		if real.is_null() {
			return real;
		}
		#[cfg(windows)]
		let scene = match create_d3d11_device() {
			Ok((device, context)) => Some(Mutex::new(SceneResources {
				_context: context,
				cache: SharedTextureCache::new(device),
				open_failures: HashSet::new(),
			})),
			Err(error) => {
				warn!("DirectMode shared-texture device initialization failed: {error}");
				None
			}
		};
		let adapter = Box::leak(Box::new(WithVtables::new(Self {
			real: unsafe { VtableRef::from_raw(real.cast()) },
			accounting: Default::default(),
			history: Default::default(),
			#[cfg(windows)]
			scene,
		})));
		VtableRef::into_raw_mut(HasVtable::<IVRDriverDirectModeComponentVtable>::get_mut(
			adapter,
		)) as *mut c_void
	}

	fn reset_history(&self) {
		let mut history = self.history.lock().expect("DirectMode history lock");
		history.queued.clear();
		history.presented = None;
		history.overflow = false;
		self.accounting
			.lock()
			.expect("DirectMode accounting lock")
			.reset_history();
	}

	#[cfg(windows)]
	fn cache_layer(&self, layer: &SubmittedLayer) {
		let Some(scene) = &self.scene else {
			return;
		};
		let mut scene = scene.lock().expect("DirectMode scene lock");
		for eye in layer {
			for handle in [eye.hTexture, eye.hDepthTexture]
				.into_iter()
				.filter(|handle| *handle != 0)
			{
				match scene.cache.open_srv(handle) {
					Ok(_) => {
						scene.open_failures.remove(&handle);
					}
					Err(error) => {
						if scene.open_failures.insert(handle) {
							warn!("failed to open DirectMode layer texture {handle:#x}: {error}");
						}
					}
				}
			}
		}
	}

	#[cfg(windows)]
	fn cache_sync_texture(&self, handle: SharedTextureHandle_t) {
		if handle == 0 {
			return;
		}
		let Some(scene) = &self.scene else {
			return;
		};
		let mut scene = scene.lock().expect("DirectMode scene lock");
		match scene.cache.open(handle) {
			Ok(_) => {
				scene.open_failures.remove(&handle);
			}
			Err(error) => {
				if scene.open_failures.insert(handle) {
					warn!("failed to open DirectMode sync texture {handle:#x}: {error}");
				}
			}
		}
	}
}

impl IVRDriverDirectModeComponent for DirectModeAdapter {
	fn CreateSwapTextureSet(
		&self,
		unPid: u32,
		pSwapTextureSetDesc: *const DriverDirectMode_SwapTextureSetDesc_t,
		pOutSwapTextureSet: *mut DriverDirectMode_SwapTextureSet_t,
	) {
		self.real
			.CreateSwapTextureSet(unPid, pSwapTextureSetDesc, pOutSwapTextureSet);
		#[cfg(windows)]
		if !pOutSwapTextureSet.is_null() {
			if let Some(scene) = &self.scene {
				let output = unsafe { &*pOutSwapTextureSet };
				scene
					.lock()
					.expect("DirectMode scene lock")
					.cache
					.register_set(unPid, output.rSharedTextureHandles, output.unTextureFlags);
			}
		}
	}

	fn DestroySwapTextureSet(&self, sharedTextureHandle: SharedTextureHandle_t) {
		#[cfg(windows)]
		if let Some(scene) = &self.scene {
			scene
				.lock()
				.expect("DirectMode scene lock")
				.cache
				.remove_set(sharedTextureHandle);
		}
		self.reset_history();
		self.real.DestroySwapTextureSet(sharedTextureHandle);
	}

	fn DestroyAllSwapTextureSets(&self, unPid: u32) {
		#[cfg(windows)]
		if let Some(scene) = &self.scene {
			scene
				.lock()
				.expect("DirectMode scene lock")
				.cache
				.remove_pid(unPid);
		}
		self.reset_history();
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

	fn SubmitLayer(&self, perEye: *const SubmittedLayer) {
		self.accounting
			.lock()
			.expect("DirectMode accounting lock")
			.submit_layer();
		if !perEye.is_null() {
			let layer = unsafe { *perEye };
			#[cfg(windows)]
			self.cache_layer(&layer);
			let mut history = self.history.lock().expect("DirectMode history lock");
			if history.queued.len() < MAX_TRACKED_LAYERS {
				history.queued.push(layer);
			} else {
				history.overflow = true;
			}
		}
		self.real.SubmitLayer(perEye);
	}

	fn Present(&self, syncTexture: SharedTextureHandle_t) {
		#[cfg(windows)]
		self.cache_sync_texture(syncTexture);
		let frame = self
			.accounting
			.lock()
			.expect("DirectMode accounting lock")
			.present(syncTexture);
		let mut history = self.history.lock().expect("DirectMode history lock");
		let layers = std::mem::take(&mut history.queued);
		let overflow = std::mem::take(&mut history.overflow);
		history.presented = if layers.is_empty() {
			None
		} else {
			Some(PresentedLayers {
				frame,
				layers,
				overflow,
			})
		};
		self.real.Present(syncTexture);
	}

	fn PostPresent(&self, pThrottling: *const DriverDirectMode_Throttling_t) {
		if !pThrottling.is_null() {
			let throttling = unsafe { &*pThrottling };
			self.accounting
				.lock()
				.expect("DirectMode accounting lock")
				.post_present(
					throttling.nFramesToThrottle,
					throttling.nAdditionalFramesToPredict,
				);
		}
		self.real.PostPresent(pThrottling);
	}

	fn GetFrameTiming(&self, pFrameTiming: *mut DriverDirectMode_FrameTiming) {
		if pFrameTiming.is_null() {
			return;
		}
		let motion_flags = unsafe { (*pFrameTiming).m_nReprojectionFlags };
		self.accounting
			.lock()
			.expect("DirectMode accounting lock")
			.set_motion_flags(motion_flags);
		self.real.GetFrameTiming(pFrameTiming);
		if unsafe { (*pFrameTiming).m_nSize as usize }
			>= std::mem::size_of::<DriverDirectMode_FrameTiming>()
		{
			let timing = unsafe { &*pFrameTiming };
			let observed = self
				.accounting
				.lock()
				.expect("DirectMode accounting lock")
				.observe_timing(FrameTiming {
					presents: timing.m_nNumFramePresents,
					mispresented: timing.m_nNumMisPresented,
					dropped: timing.m_nNumDroppedFrames,
				});
			let history = self.history.lock().expect("DirectMode history lock");
			trace!(
				?observed,
				frame = ?history.presented.as_ref().and_then(|frame| frame.frame),
				layers = history.presented.as_ref().map_or(0, |frame| frame.layers.len()),
				history_overflow = history
					.presented
					.as_ref()
					.is_some_and(|frame| frame.overflow),
				?motion_flags,
				"DirectMode frame timing"
			);
		}
	}
}
