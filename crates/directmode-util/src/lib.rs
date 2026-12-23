mod presentation;
#[cfg(windows)]
mod shared;

pub use presentation::{AccountingSnapshot, FrameTiming, PresentationAccounting, PresentedFrame};

#[cfg(windows)]
pub use shared::{create_d3d11_device, KeyedMutexGuard, SharedTexture, SharedTextureCache};

#[cfg(windows)]
use std::fmt;
#[cfg(windows)]
use windows::core::Error as WindowsError;
#[cfg(windows)]
use windows::Win32::Foundation::E_POINTER;

#[cfg(windows)]
#[derive(Debug)]
pub enum Error {
	InvalidSharedHandle,
	Windows(WindowsError),
}

#[cfg(windows)]
impl fmt::Display for Error {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		match self {
			Self::InvalidSharedHandle => f.write_str("shared texture handle is null"),
			Self::Windows(error) => error.fmt(f),
		}
	}
}

#[cfg(windows)]
impl std::error::Error for Error {}

#[cfg(windows)]
impl From<WindowsError> for Error {
	fn from(error: WindowsError) -> Self {
		Self::Windows(error)
	}
}

#[cfg(windows)]
pub(crate) fn null_interface() -> Error {
	WindowsError::from_hresult(E_POINTER).into()
}
