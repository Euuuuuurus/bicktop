use std::path::PathBuf;

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, WPARAM};
use windows::Win32::Graphics::Gdi::HFONT;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize,
};
use windows::Win32::UI::Shell::{
    FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BM_GETCHECK, BM_SETCHECK, CreateWindowExW, GetWindowTextLengthW, GetWindowTextW, HMENU,
    MESSAGEBOX_STYLE, MessageBoxW, SendMessageW, SetWindowTextW, WINDOW_EX_STYLE, WINDOW_STYLE,
    WM_SETFONT, WS_CHILD, WS_VISIBLE,
};
use windows::core::PCWSTR;

use crate::install::wide_null;

const BST_CHECKED: usize = 1;
const BST_UNCHECKED: usize = 0;

#[allow(clippy::too_many_arguments)]
pub fn make_control(
    parent: HWND,
    instance: HINSTANCE,
    class: PCWSTR,
    text: &str,
    style: WINDOW_STYLE,
    ex_style: WINDOW_EX_STYLE,
    rect: (i32, i32, i32, i32),
    id: usize,
    use_font: HFONT,
    scale: &impl Fn(i32) -> i32,
) -> HWND {
    let text_w = wide_null(text);
    let hwnd = unsafe {
        CreateWindowExW(
            ex_style,
            class,
            PCWSTR(text_w.as_ptr()),
            WS_CHILD | WS_VISIBLE | style,
            scale(rect.0),
            scale(rect.1),
            scale(rect.2),
            scale(rect.3),
            Some(parent),
            Some(HMENU(id as *mut _)),
            Some(instance),
            None,
        )
    }
    .unwrap_or_default();
    unsafe {
        SendMessageW(
            hwnd,
            WM_SETFONT,
            Some(WPARAM(use_font.0 as usize)),
            Some(LPARAM(1)),
        );
    }
    hwnd
}

pub fn is_checked(hwnd: HWND) -> bool {
    unsafe {
        SendMessageW(hwnd, BM_GETCHECK, Some(WPARAM(0)), Some(LPARAM(0))).0 == BST_CHECKED as isize
    }
}

pub fn set_checked(hwnd: HWND, checked: bool) {
    let val = if checked { BST_CHECKED } else { BST_UNCHECKED };
    unsafe {
        SendMessageW(hwnd, BM_SETCHECK, Some(WPARAM(val)), Some(LPARAM(0)));
    }
}

pub fn get_text(hwnd: HWND) -> String {
    let len = unsafe { GetWindowTextLengthW(hwnd) };
    if len <= 0 {
        return String::new();
    }
    let mut buf = vec![0_u16; len as usize + 1];
    let copied = unsafe { GetWindowTextW(hwnd, &mut buf) };
    String::from_utf16_lossy(&buf[..copied.max(0) as usize])
}

pub fn set_text(hwnd: HWND, value: &str) {
    let wide = wide_null(value);
    unsafe {
        let _ = SetWindowTextW(hwnd, PCWSTR(wide.as_ptr()));
    }
}

pub fn show_message(title: &str, body: &str, flags: MESSAGEBOX_STYLE) -> i32 {
    let title_w = wide_null(title);
    let body_w = wide_null(body);
    unsafe {
        MessageBoxW(
            None,
            PCWSTR(body_w.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            flags,
        )
        .0
    }
}

pub fn pick_folder(owner: HWND, title: &str) -> Option<PathBuf> {
    let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    let need_uninit = hr.is_ok();
    let result = (|| {
        let dialog: IFileOpenDialog =
            unsafe { CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER) }.ok()?;
        let mut options = unsafe { dialog.GetOptions() }.ok()?;
        options |= FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM;
        unsafe { dialog.SetOptions(options) }.ok()?;
        let title_w = wide_null(title);
        unsafe { dialog.SetTitle(PCWSTR(title_w.as_ptr())) }.ok()?;
        unsafe { dialog.Show(Some(owner)) }.ok()?;
        let item = unsafe { dialog.GetResult() }.ok()?;
        let path_ptr = unsafe { item.GetDisplayName(SIGDN_FILESYSPATH) }.ok()?;
        let text = unsafe { path_ptr.to_string() }.ok();
        unsafe { CoTaskMemFree(Some(path_ptr.0.cast())) };
        text.map(PathBuf::from)
    })();
    if need_uninit {
        unsafe { CoUninitialize() };
    }
    result
}
