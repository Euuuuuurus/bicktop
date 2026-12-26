use std::mem::size_of;
use std::sync::OnceLock;

use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BeginPaint, CreateSolidBrush, DIB_RGB_COLORS,
    DeleteObject, EndPaint, FillRect, InvalidateRect, PAINTSTRUCT, RGBQUAD, SRCCOPY, StretchDIBits,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, VK_BACK, VK_ESCAPE, VK_RETURN, VK_TAB,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CREATESTRUCTW, CS_HREDRAW, CS_VREDRAW, DefWindowProcW, DestroyWindow, GWLP_USERDATA,
    GetClientRect, HTCLIENT, RegisterClassExW, SetCursor, SetWindowLongPtrW, WM_CAPTURECHANGED,
    WM_CHAR, WM_CLOSE, WM_CREATE, WM_DESTROY, WM_ERASEBKGND, WM_GETMINMAXINFO, WM_KEYDOWN,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCDESTROY, WM_PAINT, WM_SETCURSOR, WNDCLASSEXW,
};
use windows::core::{BOOL, Error, PCWSTR};

use crate::app::class_cursors;
use crate::render::Frame;

use super::render::render_color_picker;
use super::{
    ColorPickerState, ControlHit, DragPart, InputField, PICKER_CLASS, PICKER_HEIGHT_DIP,
    PICKER_HWND, PICKER_WIDTH_DIP,
};

static CLASS_REGISTERED: OnceLock<Result<(), String>> = OnceLock::new();

pub(super) fn ensure_class_registered() -> Result<(), String> {
    CLASS_REGISTERED
        .get_or_init(|| {
            let (arrow, _, _) = class_cursors();
            let module = unsafe { GetModuleHandleW(None) }.map_err(|error| error.to_string())?;
            let class = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                style: CS_HREDRAW | CS_VREDRAW,
                lpfnWndProc: Some(color_picker_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: HINSTANCE(module.0),
                hIcon: Default::default(),
                hCursor: arrow,
                hbrBackground: Default::default(),
                lpszMenuName: PCWSTR::null(),
                lpszClassName: PICKER_CLASS,
                hIconSm: Default::default(),
            };
            // SAFETY: Descriptor fields are static and live for the call.
            let atom = unsafe { RegisterClassExW(&class) };
            if atom == 0 {
                let error = Error::from_thread();
                if error.code().is_ok() {
                    return Err(error.to_string());
                }
            }
            Ok(())
        })
        .clone()
}

fn unpack_xy(lparam: LPARAM) -> (i32, i32) {
    (
        (lparam.0 & 0xffff) as u16 as i16 as i32,
        ((lparam.0 >> 16) & 0xffff) as u16 as i16 as i32,
    )
}

fn paint_picker(hwnd: HWND) {
    let Some(raw) = ColorPickerState::pointer(hwnd) else {
        return;
    };
    // SAFETY: raw remains valid for this WM_PAINT.
    let state = unsafe { &*raw };
    let mut client = RECT::default();
    // SAFETY: client is a valid output pointer.
    if unsafe { GetClientRect(hwnd, &mut client) }.is_err() {
        return;
    }
    let width = (client.right - client.left).max(1) as u32;
    let height = (client.bottom - client.top).max(1) as u32;
    let mut paint = PAINTSTRUCT::default();
    // SAFETY: paint is a valid output and hwnd is live.
    let hdc = unsafe { BeginPaint(hwnd, &mut paint) };
    if !hdc.0.is_null() {
        if let Ok(frame) = render_color_picker(state, (width, height), state.scale()) {
            blit_frame(hdc, &frame);
        } else {
            // SAFETY: Safe solid fallback if Direct2D fails.
            unsafe {
                let brush = CreateSolidBrush(COLORREF(0x0020_2020));
                if !brush.0.is_null() {
                    FillRect(hdc, &client, brush);
                    let _ = DeleteObject(brush.into());
                }
            }
        }
        // SAFETY: Matches BeginPaint.
        unsafe {
            let _ = EndPaint(hwnd, &paint);
        }
    }
}

fn blit_frame(hdc: windows::Win32::Graphics::Gdi::HDC, frame: &Frame) {
    let width = frame.width() as i32;
    let height = frame.height() as i32;
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        },
        bmiColors: [RGBQUAD::default()],
    };
    // SAFETY: Frame pixel memory is alive and describes a top-down 32-bit DIB.
    unsafe {
        StretchDIBits(
            hdc,
            0,
            0,
            width,
            height,
            0,
            0,
            width,
            height,
            Some(frame.pixels().as_ptr().cast()),
            &info,
            DIB_RGB_COLORS,
            SRCCOPY,
        );
    }
}

pub(super) unsafe extern "system" fn color_picker_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_CREATE {
        // SAFETY: WM_CREATE carries a valid CREATESTRUCTW pointer.
        let create = unsafe { &*(lparam.0 as *const CREATESTRUCTW) };
        let raw = create.lpCreateParams as *mut ColorPickerState;
        if !raw.is_null() {
            // SAFETY: raw is owned until WM_NCDESTROY.
            unsafe {
                (*raw).hwnd = hwnd;
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, raw as isize);
            }
            PICKER_HWND.set(hwnd.0 as isize);
            let _ = BOOL(1);
        }
        return LRESULT(0);
    }
    match message {
        WM_ERASEBKGND => LRESULT(1),
        WM_PAINT => {
            paint_picker(hwnd);
            LRESULT(0)
        }
        WM_GETMINMAXINFO => {
            if lparam.0 != 0 {
                // SAFETY: WM_GETMINMAXINFO carries a valid MINMAXINFO pointer.
                let info = unsafe {
                    &mut *(lparam.0 as *mut windows::Win32::UI::WindowsAndMessaging::MINMAXINFO)
                };
                let scale = (unsafe { GetDpiForWindow(hwnd) }.max(96) as f32) / 96.0;
                let width = (PICKER_WIDTH_DIP as f32 * scale).round() as i32;
                let height = (PICKER_HEIGHT_DIP as f32 * scale).round() as i32;
                info.ptMinTrackSize.x = width;
                info.ptMinTrackSize.y = height;
                info.ptMaxTrackSize.x = width;
                info.ptMaxTrackSize.y = height;
                return LRESULT(0);
            }
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        }
        WM_LBUTTONDOWN => {
            let (px, py) = unpack_xy(lparam);
            if let Some(raw) = ColorPickerState::pointer(hwnd) {
                // SAFETY: raw is valid while this window is alive.
                let state = unsafe { &mut *raw };
                let scale = state.scale();
                let x = px as f32 / scale;
                let y = py as f32 / scale;
                let hit = state.hit_test(x, y);
                state.focus = match hit {
                    ControlHit::Hex => Some(InputField::Hex),
                    ControlHit::Red => Some(InputField::Red),
                    ControlHit::Green => Some(InputField::Green),
                    ControlHit::Blue => Some(InputField::Blue),
                    _ => state.focus,
                };
                match hit {
                    ControlHit::Sv | ControlHit::Hue => {
                        state.drag = Some(if hit == ControlHit::Sv {
                            DragPart::Sv
                        } else {
                            DragPart::Hue
                        });
                        state.update_from_rect(hit, x, y);
                        // SAFETY: hwnd is live and receives the drag.
                        let _ = unsafe { SetCapture(hwnd) };
                    }
                    ControlHit::Recent(index) => {
                        if let Some(color) = state.recent.get(index).copied() {
                            state.apply_rgb(color, true);
                        }
                    }
                    ControlHit::Cancel => {
                        state.cancel();
                        // SAFETY: hwnd is live on this UI thread.
                        let _ = unsafe { DestroyWindow(hwnd) };
                    }
                    ControlHit::Ok => {
                        if state.commit() {
                            // SAFETY: hwnd is live on this UI thread.
                            let _ = unsafe { DestroyWindow(hwnd) };
                        } else {
                            // SAFETY: hwnd is live.
                            let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                        }
                    }
                    _ => {}
                }
                // SAFETY: hwnd is live.
                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            let (px, py) = unpack_xy(lparam);
            if let Some(raw) = ColorPickerState::pointer(hwnd) {
                // SAFETY: raw is valid while this window is alive.
                let state = unsafe { &mut *raw };
                let scale = state.scale();
                let x = px as f32 / scale;
                let y = py as f32 / scale;
                if let Some(drag) = state.drag {
                    state.update_from_rect(
                        if drag == DragPart::Sv {
                            ControlHit::Sv
                        } else {
                            ControlHit::Hue
                        },
                        x,
                        y,
                    );
                    // SAFETY: hwnd is live.
                    let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                } else {
                    let hovered = state.hit_test(x, y);
                    if hovered != state.hovered {
                        state.hovered = hovered;
                        // SAFETY: hwnd is live.
                        let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                    }
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if let Some(raw) = ColorPickerState::pointer(hwnd) {
                // SAFETY: raw is valid while this window is alive.
                unsafe { (*raw).drag = None };
            }
            // SAFETY: Safe to release capture on the owning thread.
            let _ = unsafe { ReleaseCapture() };
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            if let Some(raw) = ColorPickerState::pointer(hwnd) {
                // SAFETY: raw is valid while this window is alive.
                unsafe { (*raw).drag = None };
            }
            LRESULT(0)
        }
        WM_CHAR => {
            if let Some(raw) = ColorPickerState::pointer(hwnd) {
                // SAFETY: raw is valid while this window is alive.
                let state = unsafe { &mut *raw };
                if let Some(character) = char::from_u32(wparam.0 as u32)
                    && !character.is_control()
                {
                    state.append_input(character);
                    // SAFETY: hwnd is live.
                    let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                }
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if let Some(raw) = ColorPickerState::pointer(hwnd) {
                // SAFETY: raw is valid while this window is alive.
                let state = unsafe { &mut *raw };
                match wparam.0 as u16 {
                    value if value == VK_ESCAPE.0 => {
                        state.cancel();
                        // SAFETY: hwnd is live.
                        let _ = unsafe { DestroyWindow(hwnd) };
                    }
                    value if value == VK_RETURN.0 => {
                        if state.commit() {
                            // SAFETY: hwnd is live.
                            let _ = unsafe { DestroyWindow(hwnd) };
                        } else {
                            // SAFETY: hwnd is live.
                            let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                        }
                    }
                    value if value == VK_BACK.0 => {
                        state.backspace_input();
                        // SAFETY: hwnd is live.
                        let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                    }
                    value if value == VK_TAB.0 => {
                        state.cycle_focus();
                        // SAFETY: hwnd is live.
                        let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                    }
                    _ => {}
                }
            }
            LRESULT(0)
        }
        WM_SETCURSOR => {
            if (lparam.0 & 0xffff) as u32 == HTCLIENT {
                let (arrow, hand, _) = class_cursors();
                let mut cursor = arrow;
                if let Some(raw) = ColorPickerState::pointer(hwnd) {
                    // SAFETY: raw is valid while this window is alive.
                    let state = unsafe { &*raw };
                    if state.drag.is_some()
                        || matches!(
                            state.hovered,
                            ControlHit::Sv
                                | ControlHit::Hue
                                | ControlHit::Recent(_)
                                | ControlHit::Cancel
                                | ControlHit::Ok
                        )
                    {
                        cursor = hand;
                    }
                }
                // SAFETY: Standard cursors remain valid for the process lifetime.
                let _ = unsafe { SetCursor(Some(cursor)) };
                return LRESULT(1);
            }
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        }
        WM_CLOSE => {
            if let Some(raw) = ColorPickerState::pointer(hwnd) {
                // SAFETY: raw is valid while this window is alive.
                let state = unsafe { &*raw };
                state.cancel();
            }
            // SAFETY: hwnd is live on this UI thread.
            let _ = unsafe { DestroyWindow(hwnd) };
            LRESULT(0)
        }
        WM_DESTROY => {
            PICKER_HWND.set(0);
            LRESULT(0)
        }
        WM_NCDESTROY => {
            PICKER_HWND.set(0);
            // SAFETY: Recover the Box exactly once and clear the slot.
            let raw = unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) } as *mut ColorPickerState;
            if !raw.is_null() {
                // SAFETY: Raw pointer originated from Box::into_raw in open().
                unsafe { drop(Box::from_raw(raw)) };
            }
            unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}
