use std::{
	ffi::{c_char, c_void, CStr},
	path::PathBuf,
	ptr::null_mut,
	sync::Arc,
};

use lens_distortion::{Eye, HtcLens, LensClient};
use libloading::Library;
use tracing::{error, info, warn};
use vive_hid::Mode;

use crate::{setting, settings::Setting};

const LVR009_LENS: Setting<bool> = setting!("vivepro2", "liquidvr009Lens");
const LUT_SIZE: u32 = 128;

type Lvr009CreateFn = unsafe extern "C" fn(
	*const f32,
	*const f32,
	u32,
	i32,
	u32,
	u32,
	extern "C" fn(i32, *const c_char),
) -> *mut c_void;

extern "C" fn lvr009_log_cb(level: i32, msg: *const c_char) {
	if msg.is_null() {
		return;
	}
	let text = unsafe { CStr::from_ptr(msg) }.to_string_lossy();
	if level >= 2 {
		warn!("{text}");
	} else {
		info!("{text}");
	}
}

#[link(name = "kernel32")]
unsafe extern "system" {
	fn GetModuleHandleExW(flags: u32, module_name: *const u16, out_module: *mut *mut c_void)
		-> i32;
	fn GetModuleFileNameW(module: *mut c_void, filename: *mut u16, size: u32) -> u32;
}

fn sibling_dll_path(name: &str) -> Result<PathBuf, String> {
	unsafe {
		let mut module = null_mut();
		let addr = lvr009_log_cb as *const () as *const u16;
		if GetModuleHandleExW(0x4 | 0x2, addr, &mut module) == 0 || module.is_null() {
			return Err("GetModuleHandleExW(FROM_ADDRESS) failed".to_string());
		}
		let mut buf = vec![0u16; 1024];
		let len = GetModuleFileNameW(module, buf.as_mut_ptr(), buf.len() as u32);
		if len == 0 {
			return Err("GetModuleFileNameW failed".to_string());
		}
		buf.truncate(len as usize);
		let path = PathBuf::from(String::from_utf16_lossy(&buf));
		let dir = path
			.parent()
			.ok_or_else(|| "driver DLL path has no parent directory".to_string())?;
		Ok(dir.join(name))
	}
}

fn identity_lut(size: u32) -> Vec<f32> {
	let mut out = Vec::with_capacity((size * size * 6) as usize);
	for gy in 0..size {
		for gx in 0..size {
			let u = gx as f32 / (size - 1) as f32;
			let v_topdown = gy as f32 / (size - 1) as f32;
			for _ in 0..3 {
				out.push(u);
				out.push(v_topdown);
			}
		}
	}
	out
}

fn build_lut(lens: Option<&HtcLens>, eye: Eye, inverse: bool) -> Vec<f32> {
	let Some(lens) = lens else {
		return identity_lut(LUT_SIZE);
	};
	let mut out = Vec::with_capacity((LUT_SIZE * LUT_SIZE * 6) as usize);
	for gy in 0..LUT_SIZE {
		for gx in 0..LUT_SIZE {
			let u_out = gx as f32 / (LUT_SIZE - 1) as f32;
			let v_topdown = gy as f32 / (LUT_SIZE - 1) as f32;
			let f_v = 1.0 - v_topdown;
			let input_v = if inverse { 1.0 - f_v } else { f_v };
			match lens.distort(eye, [u_out, input_v]) {
				Ok(res) => {
					out.push(res.red[0]);
					out.push(1.0 - res.red[1]);
					out.push(res.green[0]);
					out.push(1.0 - res.green[1]);
					out.push(res.blue[0]);
					out.push(1.0 - res.blue[1]);
				}
				Err(err) => {
					warn!("lvr009 lens distort failed, using identity LUT: {err}");
					return identity_lut(LUT_SIZE);
				}
			}
		}
	}
	out
}

pub fn create_ptr(lens: Option<Arc<HtcLens>>, lens_inverse: bool, mode: Mode) -> *mut c_void {
	let dll_path = match sibling_dll_path("lvr009.dll") {
		Ok(p) => p,
		Err(err) => {
			error!("lvr009 cannot locate lvr009.dll next to driver: {err}");
			return null_mut();
		}
	};
	let lens_enabled = LVR009_LENS.get() && lens.is_some();
	let lut_l = build_lut(lens.as_deref(), Eye::Left, lens_inverse);
	let lut_r = build_lut(lens.as_deref(), Eye::Right, lens_inverse);

	unsafe {
		let lib = match Library::new(&dll_path) {
			Ok(lib) => lib,
			Err(err) => {
				error!("lvr009 failed to load {}: {err}", dll_path.display());
				return null_mut();
			}
		};
		let create: Lvr009CreateFn = match lib.get::<Lvr009CreateFn>(b"lvr009_create") {
			Ok(sym) => *sym,
			Err(err) => {
				error!("lvr009 missing export lvr009_create: {err}");
				return null_mut();
			}
		};
		let comp = create(
			lut_l.as_ptr(),
			lut_r.as_ptr(),
			LUT_SIZE,
			lens_enabled as i32,
			mode.width,
			mode.height,
			lvr009_log_cb,
		);
		std::mem::forget(lib);
		info!(
			"lvr009 loaded C++ lvr009.dll from {} component={comp:p} lens_pass={lens_enabled}",
			dll_path.display()
		);
		comp
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn identity_lut_is_unit_square_and_row_major() {
		let lut = identity_lut(4);
		assert_eq!(lut.len(), 4 * 4 * 6);
		assert_eq!(&lut[0..6], &[0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
		assert_eq!(&lut[lut.len() - 6..], &[1.0, 1.0, 1.0, 1.0, 1.0, 1.0]);
	}
}
