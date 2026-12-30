//! Floating always-on-top drag-and-drop & browse import dialog ("导入...").
//!
//! Positioned near the right side of the work area so it never blocks desktop
//! icons when dragging shortcuts/files into Bicktop.

use std::cell::RefCell;
use std::ffi::c_void;
use std::path::PathBuf;

use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_COLOR_F};
use windows::Win32::Graphics::Direct2D::D2D1_ROUNDED_RECT;
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, PAINTSTRUCT};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::Shell::{DragAcceptFiles, DragFinish, DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA, GetWindowLongPtrW, IDC_ARROW,
    IsWindow, LoadCursorW, RegisterClassW, SPI_GETWORKAREA, SW_SHOWNORMAL, SendMessageW,
    SetForegroundWindow, SetWindowLongPtrW, ShowWindow, SystemParametersInfoW, WM_CLOSE,
    WM_COPYDATA, WM_DESTROY, WM_DROPFILES, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_NCDESTROY,
    WM_PAINT, WNDCLASSW, WS_CAPTION, WS_EX_ACCEPTFILES, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    WS_SYSMENU,
};
use windows::core::{PCWSTR, w};

use crate::gfx::ComGuard;
use crate::gfx::d2d::RenderSurface;
use crate::gfx::text::{HAlign, TextRenderer, TextStyle, VAlign, WEIGHT_NORMAL, WEIGHT_SEMI_BOLD};

use super::tile_color_dialog::blit_bgra;

const CLASS_NAME: PCWSTR = w!("Bicktop.ImportDialog");
const WIDTH_DIP: f32 = 420.0;
const HEIGHT_DIP: f32 = 290.0;

const DROP_ZONE: (f32, f32, f32, f32) = (20.0, 20.0, 380.0, 148.0);
const BTN_FILES: (f32, f32, f32, f32) = (20.0, 186.0, 130.0, 36.0);
const BTN_FOLDER: (f32, f32, f32, f32) = (160.0, 186.0, 130.0, 36.0);
const BTN_DONE: (f32, f32, f32, f32) = (300.0, 186.0, 100.0, 36.0);

struct State {
    hwnd: HWND,
    parent: HWND,
    scale: f32,
    imported_count: usize,
    last_label: String,
    surface: Option<RenderSurface>,
    text: Option<TextRenderer>,
    _com: ComGuard,
}

thread_local! {
    static ACTIVE_HWND: RefCell<isize> = const { RefCell::new(0) };
}

pub fn close_all() {
    let raw = ACTIVE_HWND.with(|s| *s.borrow());
    if raw != 0 {
        let hwnd = HWND(raw as *mut c_void);
        if unsafe { IsWindow(Some(hwnd)) }.as_bool() {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
    }
}

pub fn open(parent: HWND) -> Result<(), String> {
    let existing = ACTIVE_HWND.with(|s| *s.borrow());
    if existing != 0 {
        let hwnd = HWND(existing as *mut c_void);
        if unsafe { IsWindow(Some(hwnd)) }.as_bool() {
            unsafe {
                let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
                let _ = SetForegroundWindow(hwnd);
            }
            return Ok(());
        }
        ACTIVE_HWND.with(|s| *s.borrow_mut() = 0);
    }

    let instance = unsafe { GetModuleHandleW(None) }.map_err(|e| e.to_string())?;
    let hinst = HINSTANCE(instance.0);
    let cursor = unsafe { LoadCursorW(None, IDC_ARROW) }.unwrap_or_default();
    let wc = WNDCLASSW {
        lpfnWndProc: Some(wnd_proc),
        hInstance: hinst,
        hCursor: cursor,
        lpszClassName: CLASS_NAME,
        ..WNDCLASSW::default()
    };
    unsafe { RegisterClassW(&wc) };

    let dpi = unsafe { GetDpiForWindow(parent) }.max(96);
    let scale = dpi as f32 / 96.0;
    let mut outer = RECT {
        left: 0,
        top: 0,
        right: (WIDTH_DIP * scale).round() as i32,
        bottom: (HEIGHT_DIP * scale).round() as i32,
    };
    let style = WS_POPUP | WS_CAPTION | WS_SYSMENU;
    let ex_style = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_ACCEPTFILES;
    let _ = unsafe { AdjustWindowRectExForDpi(&mut outer, style, false, ex_style, dpi) };
    let (w, h) = (outer.right - outer.left, outer.bottom - outer.top);

    let mut work = RECT::default();
    let _ = unsafe {
        SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some((&mut work as *mut RECT).cast()),
            Default::default(),
        )
    };
    let x = (work.right - w - (36.0 * scale).round() as i32).max(work.left + 20);
    let y = (work.bottom - h - (36.0 * scale).round() as i32).max(work.top + 20);

    let raw_ptr = Box::into_raw(Box::new(State {
        hwnd: HWND::default(),
        parent,
        scale,
        imported_count: 0,
        last_label: String::new(),
        surface: None,
        text: None,
        _com: ComGuard::new(),
    }));
    let hwnd = unsafe {
        CreateWindowExW(
            ex_style,
            CLASS_NAME,
            w!("导入磁贴到 Bicktop"),
            style,
            x,
            y,
            w,
            h,
            None,
            None,
            Some(hinst),
            Some(raw_ptr.cast()),
        )
    };
    let hwnd = match hwnd {
        Ok(hwnd) => hwnd,
        Err(error) => {
            unsafe { drop(Box::from_raw(raw_ptr)) };
            return Err(format!("创建导入窗口失败：{error}"));
        }
    };
    unsafe {
        (*raw_ptr).hwnd = hwnd;
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, raw_ptr as isize);
        DragAcceptFiles(hwnd, true);
        let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
        let _ = SetForegroundWindow(hwnd);
    }
    ACTIVE_HWND.with(|s| *s.borrow_mut() = hwnd.0 as isize);
    Ok(())
}

fn hit(r: (f32, f32, f32, f32), x: f32, y: f32) -> bool {
    x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3
}

fn send_paths_to_parent(state: &mut State, paths: &[PathBuf]) {
    if state.parent.0.is_null() {
        return;
    }
    for path in paths {
        let text = path.to_string_lossy();
        let bytes = text.as_bytes();
        let cds = COPYDATASTRUCT {
            dwData: crate::singleton::COPYDATA_ADD_TILE,
            cbData: bytes.len() as u32,
            lpData: bytes.as_ptr().cast_mut().cast(),
        };
        unsafe {
            let _ = SendMessageW(
                state.parent,
                WM_COPYDATA,
                Some(WPARAM(state.hwnd.0 as usize)),
                Some(LPARAM((&cds as *const COPYDATASTRUCT) as isize)),
            );
        }
        state.imported_count += 1;
        state.last_label = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&text)
            .to_owned();
    }
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if msg == WM_ERASEBKGND {
        return LRESULT(1);
    }
    let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut State;
    if msg == WM_NCDESTROY {
        if !ptr.is_null() {
            unsafe {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                drop(Box::from_raw(ptr));
            }
        }
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    if ptr.is_null() {
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    let state = unsafe { &mut *ptr };
    match msg {
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = unsafe { BeginPaint(hwnd, &mut ps) };
            let _ = paint(state);
            let _ = unsafe { EndPaint(hwnd, &ps) };
            LRESULT(0)
        }
        WM_DROPFILES => {
            let hdrop = HDROP(wparam.0 as *mut c_void);
            let count = unsafe { DragQueryFileW(hdrop, u32::MAX, None) };
            let mut paths = Vec::with_capacity(count as usize);
            for i in 0..count {
                let len = unsafe { DragQueryFileW(hdrop, i, None) } as usize;
                if len == 0 {
                    continue;
                }
                let mut buf = vec![0_u16; len + 1];
                let copied = unsafe { DragQueryFileW(hdrop, i, Some(&mut buf)) } as usize;
                if copied > 0 {
                    paths.push(PathBuf::from(String::from_utf16_lossy(&buf[..copied])));
                }
            }
            unsafe { DragFinish(hdrop) };
            if !paths.is_empty() {
                send_paths_to_parent(state, &paths);
                unsafe {
                    let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(hwnd), None, false);
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let x = (lparam.0 & 0xFFFF) as i16 as f32 / state.scale;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / state.scale;
            if hit(BTN_FILES, x, y) {
                let paths = crate::app::tile_customize::pick_paths(hwnd, false, false, true);
                if !paths.is_empty() {
                    send_paths_to_parent(state, &paths);
                    unsafe {
                        let _ =
                            windows::Win32::Graphics::Gdi::InvalidateRect(Some(hwnd), None, false);
                    }
                }
            } else if hit(BTN_FOLDER, x, y) {
                let paths = crate::app::tile_customize::pick_paths(hwnd, true, false, true);
                if !paths.is_empty() {
                    send_paths_to_parent(state, &paths);
                    unsafe {
                        let _ =
                            windows::Win32::Graphics::Gdi::InvalidateRect(Some(hwnd), None, false);
                    }
                }
            } else if hit(BTN_DONE, x, y) {
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if wparam.0 as u16 == 0x1B {
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            LRESULT(0)
        }
        WM_DESTROY => {
            ACTIVE_HWND.with(|s| {
                if *s.borrow() == hwnd.0 as isize {
                    *s.borrow_mut() = 0;
                }
            });
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: f32::from(r) / 255.0,
        g: f32::from(g) / 255.0,
        b: f32::from(b) / 255.0,
        a,
    }
}

fn paint(state: &mut State) -> Result<(), String> {
    let w = (WIDTH_DIP * state.scale).round() as u32;
    let h = (HEIGHT_DIP * state.scale).round() as u32;
    if state.surface.is_none() {
        state.surface = Some(RenderSurface::new(w, h)?);
    }
    if state.text.is_none() {
        state.text = Some(TextRenderer::new()?);
    }
    let surface = state.surface.as_ref().expect("surface ready");
    let text = state.text.as_ref().expect("text ready");
    let target = surface.target();
    let s = state.scale;
    let rect_of = |r: (f32, f32, f32, f32)| D2D_RECT_F {
        left: r.0 * s,
        top: r.1 * s,
        right: (r.0 + r.2) * s,
        bottom: (r.1 + r.3) * s,
    };
    let brush = unsafe { target.CreateSolidColorBrush(&rgba(255, 255, 255, 1.0), None) }
        .map_err(|e| e.to_string())?;
    surface.begin_draw();
    unsafe {
        target.Clear(Some(&rgba(24, 26, 31, 1.0)));
        let zone = D2D1_ROUNDED_RECT {
            rect: rect_of(DROP_ZONE),
            radiusX: 8.0 * s,
            radiusY: 8.0 * s,
        };
        brush.SetColor(&rgba(40, 44, 54, 0.90));
        target.FillRoundedRectangle(&zone, &brush);
        brush.SetColor(&rgba(86, 160, 240, 0.72));
        target.DrawRoundedRectangle(&zone, &brush, (1.5 * s).max(1.0), None);
    }
    let draw_text = |val: &str,
                     r: (f32, f32, f32, f32),
                     size: f32,
                     weight: u16,
                     col: D2D1_COLOR_F,
                     halign: HAlign| {
        let style = TextStyle::ui(size * s, weight, col)
            .align(halign)
            .valign(VAlign::Center);
        let _ = text.draw(
            target,
            &brush,
            val,
            &style,
            r.0 * s,
            r.1 * s,
            r.2 * s,
            r.3 * s,
        );
    };
    draw_text(
        "将文件、快捷方式或文件夹拖入此处",
        (28.0, 56.0, 364.0, 30.0),
        15.0,
        WEIGHT_SEMI_BOLD,
        rgba(242, 246, 252, 0.96),
        HAlign::Center,
    );
    let sub = if state.imported_count == 0 {
        "窗口置顶于右下角，不遮挡桌面图标"
    } else {
        "可继续拖入或点击下方按钮批量选择"
    };
    draw_text(
        sub,
        (28.0, 92.0, 364.0, 24.0),
        12.5,
        WEIGHT_NORMAL,
        rgba(176, 186, 204, 0.85),
        HAlign::Center,
    );
    let buttons = [
        (BTN_FILES, "浏览文件...", rgba(46, 52, 64, 1.0)),
        (BTN_FOLDER, "浏览文件夹...", rgba(46, 52, 64, 1.0)),
        (BTN_DONE, "完成", rgba(0, 120, 212, 1.0)),
    ];
    for (r, label, fill) in buttons {
        let rr = D2D1_ROUNDED_RECT {
            rect: rect_of(r),
            radiusX: 5.0 * s,
            radiusY: 5.0 * s,
        };
        unsafe {
            brush.SetColor(&fill);
            target.FillRoundedRectangle(&rr, &brush);
            brush.SetColor(&rgba(255, 255, 255, 0.14));
            target.DrawRoundedRectangle(&rr, &brush, 1.0, None);
        }
        draw_text(
            label,
            r,
            12.5,
            WEIGHT_NORMAL,
            rgba(250, 252, 255, 0.96),
            HAlign::Center,
        );
    }
    let status = if state.imported_count == 0 {
        "已导入 0 项".to_owned()
    } else {
        format!(
            "已导入 {} 项 · 最近：{}",
            state.imported_count, state.last_label
        )
    };
    draw_text(
        &status,
        (20.0, 238.0, 380.0, 26.0),
        12.5,
        WEIGHT_NORMAL,
        rgba(154, 198, 248, 0.92),
        HAlign::Left,
    );
    let pixels = surface.finish()?;
    blit_bgra(state.hwnd, w, h, &pixels);
    Ok(())
}
