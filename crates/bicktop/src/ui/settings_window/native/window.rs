use std::mem::size_of;

use bicktop_core::{SETTINGS_WINDOW_DEFAULT_HEIGHT_DIP, SETTINGS_WINDOW_DEFAULT_WIDTH_DIP};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Dwm::{DWMWINDOWATTRIBUTE, DwmSetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint,
};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForSystem, GetDpiForWindow};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_PATHMUSTEXIST, FileOpenDialog, IFileOpenDialog,
    SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    SWP_NOACTIVATE, SWP_NOZORDER, SetWindowPos, WS_EX_APPWINDOW, WS_OVERLAPPEDWINDOW,
};
use windows::core::{BOOL, w};

pub(super) fn choose_background_image_file(
    owner: HWND,
) -> Result<Option<std::path::PathBuf>, String> {
    // SAFETY: COM is initialized by the settings window's OLE apartment.
    let dialog: IFileOpenDialog = unsafe {
        CoCreateInstance(
            &FileOpenDialog,
            None::<&windows::core::IUnknown>,
            CLSCTX_INPROC_SERVER,
        )
    }
    .map_err(|error| error.to_string())?;
    let filters = [COMDLG_FILTERSPEC {
        pszName: w!("图片"),
        pszSpec: w!("*.jpg;*.jpeg;*.png;*.bmp;*.webp"),
    }];
    // SAFETY: Filter strings and the live dialog satisfy the interface contract.
    unsafe {
        dialog
            .SetFileTypes(&filters)
            .and_then(|()| dialog.SetFileTypeIndex(1))
            .and_then(|()| {
                let options = dialog.GetOptions()?;
                dialog.SetOptions(
                    options | FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST | FOS_PATHMUSTEXIST,
                )
            })
            .map_err(|error| error.to_string())?;
    }
    match unsafe { dialog.Show(Some(owner)) } {
        Ok(()) => {}
        Err(error) if error.code().0 == 0x8007_04C7_u32 as i32 => return Ok(None),
        Err(error) => return Err(error.to_string()),
    }
    let item = unsafe { dialog.GetResult() }.map_err(|error| error.to_string())?;
    let raw =
        unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }.map_err(|error| error.to_string())?;
    let path = unsafe { raw.to_string() }.map_err(|error| error.to_string());
    // SAFETY: GetDisplayName allocated this string with CoTaskMemAlloc.
    unsafe { CoTaskMemFree(Some(raw.0.cast())) };
    Ok(Some(std::path::PathBuf::from(path?)))
}

pub(super) fn lerp_limits(minimum: f32, maximum: f32, fraction: f32) -> f32 {
    minimum + (maximum - minimum) * fraction
}

pub(super) fn center_on_work_area(hwnd: HWND) {
    // SAFETY: hwnd is live on this UI thread.
    let dpi = unsafe { GetDpiForWindow(hwnd) };
    let dpi = if dpi == 0 {
        unsafe { GetDpiForSystem() }
    } else {
        dpi
    }
    .max(96);
    let scale = dpi as f32 / 96.0;
    let mut outer = RECT {
        left: 0,
        top: 0,
        right: (SETTINGS_WINDOW_DEFAULT_WIDTH_DIP as f32 * scale).round() as i32,
        bottom: (SETTINGS_WINDOW_DEFAULT_HEIGHT_DIP as f32 * scale).round() as i32,
    };
    // SAFETY: outer is a valid in/out RECT and the style matches the created window.
    let _ = unsafe {
        AdjustWindowRectExForDpi(&mut outer, WS_OVERLAPPEDWINDOW, false, WS_EX_APPWINDOW, dpi)
    };
    let outer_width = outer.right - outer.left;
    let outer_height = outer.bottom - outer.top;
    // SAFETY: MonitorFromPoint accepts a point by value and returns a borrowed monitor handle.
    let monitor = unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) };
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: info is a valid output structure initialized with its size.
    let has_work_area = unsafe { GetMonitorInfoW(monitor, &mut info).as_bool() };
    let (x, y) = if has_work_area {
        let work = info.rcWork;
        (
            work.left + ((work.right - work.left - outer_width) / 2).max(0),
            work.top + ((work.bottom - work.top - outer_height) / 2).max(0),
        )
    } else {
        (0, 0)
    };
    // SAFETY: hwnd is live and the rectangle was computed from the primary work area.
    let _ = unsafe {
        SetWindowPos(
            hwnd,
            None,
            x,
            y,
            outer_width,
            outer_height,
            SWP_NOZORDER | SWP_NOACTIVATE,
        )
    };
}

pub(super) fn apply_dark_title_bar(hwnd: HWND) {
    let enabled = BOOL(1);
    // SAFETY: enabled is a valid BOOL buffer for the duration of the call.
    let mut result = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWINDOWATTRIBUTE(20),
            (&enabled as *const BOOL).cast(),
            size_of::<BOOL>() as u32,
        )
    };
    if result.is_err() {
        // SAFETY: Same valid BOOL buffer; attribute 19 is the pre-20H1 fallback.
        result = unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWINDOWATTRIBUTE(19),
                (&enabled as *const BOOL).cast(),
                size_of::<BOOL>() as u32,
            )
        };
    }
    let _ = result;
}
