use std::collections::HashMap;
use std::ffi::c_void;

use windows::core::Interface;
use windows::Win32::Foundation::{HANDLE, HMODULE};
use windows::Win32::Graphics::Direct3D::{D3D_DRIVER_TYPE_HARDWARE, D3D_FEATURE_LEVEL_11_0};
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::IDXGIKeyedMutex;

use super::{null_interface, Error};

pub const SWAP_TEXTURE_FLAG_SHARED_NT_HANDLE: u32 = 1;

#[derive(Clone)]
pub struct SharedTexture {
	pub texture: ID3D11Texture2D,
	pub srv: Option<ID3D11ShaderResourceView>,
	pub desc: D3D11_TEXTURE2D_DESC,
}

impl SharedTexture {
	pub fn acquire_sync(&self, timeout_ms: u32) -> Result<KeyedMutexGuard, Error> {
		let mutex: IDXGIKeyedMutex = self.texture.cast()?;
		let hr = unsafe {
			(windows::core::Interface::vtable(&mutex).AcquireSync)(
				windows::core::Interface::as_raw(&mutex),
				0,
				timeout_ms,
			)
		};
		// DXGI WAIT_TIMEOUT (0x102) is success-severity; only S_OK acquires the mutex.
		if hr.0 != 0 {
			return Err(windows::core::Error::from_hresult(hr).into());
		}
		Ok(KeyedMutexGuard {
			mutex,
			released: false,
		})
	}
}

pub struct KeyedMutexGuard {
	mutex: IDXGIKeyedMutex,
	released: bool,
}

impl KeyedMutexGuard {
	pub fn release(mut self) -> Result<(), Error> {
		unsafe { self.mutex.ReleaseSync(0)? };
		self.released = true;
		Ok(())
	}
}

impl Drop for KeyedMutexGuard {
	fn drop(&mut self) {
		if !self.released {
			let _ = unsafe { self.mutex.ReleaseSync(0) };
		}
	}
}

struct CacheEntry {
	set_id: u64,
	nt_handle: bool,
	texture: Option<SharedTexture>,
}

struct SwapSet {
	pid: Option<u32>,
	handles: [u64; 3],
}

pub struct SharedTextureCache {
	device: ID3D11Device,
	entries: HashMap<u64, CacheEntry>,
	sets: HashMap<u64, SwapSet>,
}

impl SharedTextureCache {
	pub fn new(device: ID3D11Device) -> Self {
		Self {
			device,
			entries: HashMap::new(),
			sets: HashMap::new(),
		}
	}

	pub fn register_set(&mut self, pid: u32, handles: [u64; 3], texture_flags: u32) {
		let Some(set_id) = handles.into_iter().find(|handle| *handle != 0) else {
			return;
		};
		for handle in handles {
			if self.entries.contains_key(&handle) {
				self.remove_set(handle);
			}
		}
		let nt_handle = texture_flags & SWAP_TEXTURE_FLAG_SHARED_NT_HANDLE != 0;
		for handle in handles.into_iter().filter(|handle| *handle != 0) {
			self.entries.insert(
				handle,
				CacheEntry {
					set_id,
					nt_handle,
					texture: None,
				},
			);
		}
		self.sets.insert(
			set_id,
			SwapSet {
				pid: Some(pid),
				handles,
			},
		);
	}

	pub fn open(&mut self, handle: u64) -> Result<SharedTexture, Error> {
		if handle == 0 {
			return Err(Error::InvalidSharedHandle);
		}
		if let Some(texture) = self
			.entries
			.get(&handle)
			.and_then(|entry| entry.texture.as_ref())
		{
			return Ok(texture.clone());
		}
		let nt_handle = self
			.entries
			.get(&handle)
			.map_or(false, |entry| entry.nt_handle);
		let texture = match open_shared_texture(&self.device, handle, nt_handle) {
			Ok(texture) => texture,
			Err(first_err) if !nt_handle => {
				open_shared_texture(&self.device, handle, true).map_err(|_| first_err)?
			}
			Err(err) => return Err(err),
		};
		if !self.entries.contains_key(&handle) {
			self.entries.insert(
				handle,
				CacheEntry {
					set_id: handle,
					nt_handle,
					texture: None,
				},
			);
			self.sets.insert(
				handle,
				SwapSet {
					pid: None,
					handles: [handle, 0, 0],
				},
			);
		}
		self.entries
			.get_mut(&handle)
			.expect("entry inserted")
			.texture = Some(texture.clone());
		Ok(texture)
	}

	pub fn open_srv(&mut self, handle: u64) -> Result<SharedTexture, Error> {
		let mut shared = self.open(handle)?;
		if shared.srv.is_some() {
			return Ok(shared);
		}
		let mut srv = None;
		unsafe {
			self.device
				.CreateShaderResourceView(&shared.texture, None, Some(&mut srv))?;
		}
		shared.srv = Some(srv.ok_or_else(null_interface)?);
		self.entries
			.get_mut(&handle)
			.expect("open inserts an entry")
			.texture = Some(shared.clone());
		Ok(shared)
	}

	pub fn remove_set(&mut self, handle: u64) -> bool {
		let Some(set_id) = self.entries.get(&handle).map(|entry| entry.set_id) else {
			return false;
		};
		let Some(set) = self.sets.remove(&set_id) else {
			return false;
		};
		for handle in set.handles.into_iter().filter(|handle| *handle != 0) {
			self.entries.remove(&handle);
		}
		true
	}

	pub fn remove_pid(&mut self, pid: u32) -> usize {
		let set_ids: Vec<u64> = self
			.sets
			.iter()
			.filter(|(_, set)| set.pid == Some(pid))
			.map(|(set_id, _)| *set_id)
			.collect();
		let count = set_ids.len();
		for set_id in set_ids {
			self.remove_set(set_id);
		}
		count
	}

	pub fn clear(&mut self) {
		self.entries.clear();
		self.sets.clear();
	}

	pub fn len(&self) -> usize {
		self.entries.len()
	}

	pub fn set_count(&self) -> usize {
		self.sets.len()
	}

	pub fn contains(&self, handle: u64) -> bool {
		self.entries.contains_key(&handle)
	}
}

pub fn create_d3d11_device() -> Result<(ID3D11Device, ID3D11DeviceContext), Error> {
	let mut device = None;
	let mut context = None;
	unsafe {
		D3D11CreateDevice(
			None,
			D3D_DRIVER_TYPE_HARDWARE,
			HMODULE::default(),
			D3D11_CREATE_DEVICE_FLAG(0),
			Some(&[D3D_FEATURE_LEVEL_11_0]),
			D3D11_SDK_VERSION,
			Some(&mut device),
			None,
			Some(&mut context),
		)?;
	}
	Ok((
		device.ok_or_else(null_interface)?,
		context.ok_or_else(null_interface)?,
	))
}

fn open_shared_texture(
	device: &ID3D11Device,
	handle: u64,
	nt_handle: bool,
) -> Result<SharedTexture, Error> {
	let handle = HANDLE(handle as usize as *mut c_void);
	let texture = if nt_handle {
		let device1: ID3D11Device1 = device.cast()?;
		unsafe { device1.OpenSharedResource1::<ID3D11Texture2D>(handle)? }
	} else {
		let mut texture = None;
		unsafe { device.OpenSharedResource(handle, &mut texture)? };
		texture.ok_or_else(null_interface)?
	};
	let mut desc = D3D11_TEXTURE2D_DESC::default();
	unsafe { texture.GetDesc(&mut desc) };
	Ok(SharedTexture {
		texture,
		srv: None,
		desc,
	})
}

#[cfg(test)]
mod tests {
	use windows::Win32::Foundation::CloseHandle;
	use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_R8G8B8A8_UNORM, DXGI_SAMPLE_DESC};
	use windows::Win32::Graphics::Dxgi::{
		IDXGIResource, IDXGIResource1, DXGI_SHARED_RESOURCE_READ, DXGI_SHARED_RESOURCE_WRITE,
	};

	use super::*;

	#[test]
	#[ignore = "requires native Windows DXGI shared-resource handles"]
	fn cache_opens_legacy_and_nt_textures() {
		let (device, _context) = create_d3d11_device().expect("D3D11 device");
		for nt_handle in [false, true] {
			let mut texture = None;
			let shared_flags = if nt_handle {
				D3D11_RESOURCE_MISC_SHARED_NTHANDLE.0 as u32
					| D3D11_RESOURCE_MISC_SHARED_KEYEDMUTEX.0 as u32
			} else {
				D3D11_RESOURCE_MISC_SHARED.0 as u32
			};
			unsafe {
				println!("creating shared texture with NT handle={nt_handle}");
				device
					.CreateTexture2D(
						&D3D11_TEXTURE2D_DESC {
							Width: 4,
							Height: 2,
							MipLevels: 1,
							ArraySize: 1,
							Format: DXGI_FORMAT_R8G8B8A8_UNORM,
							SampleDesc: DXGI_SAMPLE_DESC {
								Count: 1,
								Quality: 0,
							},
							Usage: D3D11_USAGE_DEFAULT,
							BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32
								| D3D11_BIND_RENDER_TARGET.0 as u32,
							MiscFlags: shared_flags,
							..Default::default()
						},
						None,
						Some(&mut texture),
					)
					.expect("shared texture");
			}
			let texture = texture.expect("texture");
			let handle = unsafe {
				if nt_handle {
					let resource: IDXGIResource1 = texture.cast().expect("DXGI resource 1");
					resource.CreateSharedHandle(
						None,
						DXGI_SHARED_RESOURCE_READ.0 | DXGI_SHARED_RESOURCE_WRITE.0,
						windows::core::PCWSTR::null(),
					)
				} else {
					let resource: IDXGIResource = texture.cast().expect("DXGI resource");
					resource.GetSharedHandle()
				}
			}
			.expect("shared handle");
			let raw_handle = handle.0 as usize as u64;
			let mut cache = SharedTextureCache::new(device.clone());
			cache.register_set(
				77,
				[raw_handle, raw_handle + 1, raw_handle + 2],
				if nt_handle {
					SWAP_TEXTURE_FLAG_SHARED_NT_HANDLE
				} else {
					0
				},
			);
			let first = cache.open(raw_handle).expect("open shared texture");
			assert_eq!(first.desc.Width, 4);
			assert_eq!(first.desc.Height, 2);
			let second = cache.open(raw_handle).expect("cached shared texture");
			assert_eq!(first.texture.as_raw(), second.texture.as_raw());
			assert_eq!(cache.len(), 3);
			assert_eq!(cache.set_count(), 1);
			assert!(cache.remove_set(raw_handle + 1));
			assert_eq!(cache.len(), 0);
			assert_eq!(cache.set_count(), 0);
			if nt_handle {
				unsafe { CloseHandle(handle).expect("close NT handle") };
			}
		}
	}

	#[test]
	fn cache_evicts_process_sets() {
		let (device, _context) = create_d3d11_device().expect("D3D11 device");
		let mut cache = SharedTextureCache::new(device);
		cache.register_set(10, [100, 101, 102], 0);
		cache.register_set(20, [200, 201, 202], 0);
		assert_eq!(cache.remove_pid(10), 1);
		assert!(!cache.contains(100));
		assert!(!cache.contains(102));
		assert!(cache.contains(200));
		assert_eq!(cache.set_count(), 1);
		cache.clear();
		assert_eq!(cache.len(), 0);
	}
}
