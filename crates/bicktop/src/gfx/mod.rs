//! Direct2D, DirectWrite, and WIC infrastructure for Bicktop's single-threaded UI.

pub mod background_source;
pub mod d2d;
pub mod icons;
pub(crate) mod liquid_glass;
mod liquid_glass_d3d11;
pub mod offscreen;
pub mod text;
pub mod wallpaper;

use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::Ole::{OleInitialize, OleUninitialize};

/// Owns one COM apartment reference on the UI/main thread.
pub struct ComGuard {
    should_uninitialize: bool,
}

impl ComGuard {
    #[must_use]
    pub fn new() -> Self {
        // SAFETY: Initialization is balanced by Drop only when this call
        // acquired a new apartment reference.
        let should_uninitialize = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
        Self {
            should_uninitialize,
        }
    }
}

impl Default for ComGuard {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.should_uninitialize {
            // SAFETY: Matches the successful CoInitializeEx in ComGuard::new.
            unsafe {
                CoUninitialize();
            }
        }
    }
}

/// Owns one OLE apartment reference on the UI/main thread.
///
/// `RegisterDragDrop` requires OLE rather than plain COM initialization.
pub struct OleGuard {
    should_uninitialize: bool,
}

impl OleGuard {
    #[must_use]
    pub fn new() -> Self {
        // SAFETY: OLE has no pointer preconditions here and initializes the
        // calling UI thread as a single-threaded apartment. Every successful
        // call, including S_FALSE, is balanced by OleUninitialize in Drop.
        let should_uninitialize = unsafe { OleInitialize(None) }.is_ok();
        Self {
            should_uninitialize,
        }
    }
}

impl Default for OleGuard {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for OleGuard {
    fn drop(&mut self) {
        if self.should_uninitialize {
            // SAFETY: Matches the successful OleInitialize in OleGuard::new.
            unsafe {
                OleUninitialize();
            }
        }
    }
}
