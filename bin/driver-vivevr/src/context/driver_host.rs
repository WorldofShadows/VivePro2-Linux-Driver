#[cfg(windows)]
use std::ffi::c_void;
use std::{io, os::raw::c_char, ptr::addr_of, sync::OnceLock};

use cppvtbl::VtableRef;

use crate::{
	driver_context::get_interface,
	openvr::{
		ETrackedDeviceClass, ITrackedDeviceServerDriverVtable, IVRServerDriverHostVtable,
		IVRServerDriverHost_Version,
	},
	Error, Result,
};

pub type TrackedDeviceAdded = unsafe extern "C" fn(
	&VtableRef<IVRServerDriverHostVtable>,
	*const c_char,
	ETrackedDeviceClass,
	*const VtableRef<ITrackedDeviceServerDriverVtable>,
) -> bool;

static REAL_TRACKED_DEVICE_ADDED: OnceLock<TrackedDeviceAdded> = OnceLock::new();

pub fn real_tracked_device_added() -> TrackedDeviceAdded {
	*REAL_TRACKED_DEVICE_ADDED
		.get()
		.expect("hook is called only after installation")
}

pub fn hook_tracked_device_added(hook: TrackedDeviceAdded) -> Result<()> {
	let host: &VtableRef<IVRServerDriverHostVtable> = get_interface(IVRServerDriverHost_Version)?;
	let vtable = unsafe {
		*(host as *const VtableRef<IVRServerDriverHostVtable>
			as *const *const IVRServerDriverHostVtable)
	};
	let slot = unsafe { addr_of!((*vtable).TrackedDeviceAdded) } as *mut TrackedDeviceAdded;
	let real = unsafe { slot.read() };
	if real as usize == hook as usize {
		return Ok(());
	}
	REAL_TRACKED_DEVICE_ADDED
		.set(real)
		.map_err(|_| Error::Internal("driver host is already hooked"))?;
	unsafe { write_protected(slot, hook) }
}

#[cfg(not(windows))]
unsafe fn write_protected<T>(slot: *mut T, value: T) -> Result<()> {
	let _protection = unsafe {
		region::protect_with_handle(
			slot.cast::<u8>(),
			std::mem::size_of::<T>(),
			region::Protection::READ_WRITE_EXECUTE,
		)
	}
	.map_err(io::Error::from)?;
	unsafe { slot.write(value) };
	Ok(())
}

#[cfg(windows)]
unsafe fn write_protected<T>(slot: *mut T, value: T) -> Result<()> {
	#[link(name = "kernel32")]
	unsafe extern "system" {
		fn VirtualProtect(
			address: *mut c_void,
			size: usize,
			new_protect: u32,
			old_protect: *mut u32,
		) -> i32;
	}
	const PAGE_EXECUTE_READWRITE: u32 = 0x40;

	let mut old_protect = 0;
	if unsafe {
		VirtualProtect(
			slot.cast(),
			std::mem::size_of::<T>(),
			PAGE_EXECUTE_READWRITE,
			&mut old_protect,
		)
	} == 0
	{
		return Err(io::Error::last_os_error().into());
	}
	unsafe { slot.write(value) };
	let mut ignored = 0;
	if unsafe {
		VirtualProtect(
			slot.cast(),
			std::mem::size_of::<T>(),
			old_protect,
			&mut ignored,
		)
	} == 0
	{
		return Err(io::Error::last_os_error().into());
	}
	Ok(())
}
