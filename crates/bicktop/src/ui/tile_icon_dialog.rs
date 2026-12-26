//! Per-tile icon scale and offset adjustment dialog ("个性化 → 调整图标大小与位置...").
//!
//! Styled to match Bicktop Settings: uses `SETTINGS_CONTENT_RGB`, the live resolved
//! theme accent color, cached Direct2D/DirectWrite resources, hover/pressed feedback,
//! inline numeric editing on every slider value badge, and disabled wheel nudging.

use std::cell::RefCell;
use std::ffi::c_void;

use bicktop_core::SETTINGS_CONTENT_RGB;
use bicktop_core::tile_board::{
    TILE_ICON_OFFSET_PCT_LIMIT, TILE_ICON_SCALE_PCT_MAX, TILE_ICON_SCALE_PCT_MIN,
};
use windows::Foundation::Numerics::Vector2;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_COLOR_F};
use windows::Win32::Graphics::Direct2D::{D2D1_ELLIPSE, D2D1_ROUNDED_RECT};
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA, GetWindowLongPtrW,
    GetWindowRect, IDC_ARROW, IsWindow, LoadCursorW, PostMessageW, RegisterClassW, SW_SHOWNORMAL,
    SetForegroundWindow, SetWindowLongPtrW, ShowWindow, WM_APP, WM_CAPTURECHANGED, WM_CHAR,
    WM_CLOSE, WM_DESTROY, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_MOUSEWHEEL, WM_NCDESTROY, WM_PAINT, WNDCLASSW, WS_CAPTION, WS_EX_DLGMODALFRAME,
    WS_EX_TOOLWINDOW, WS_POPUP, WS_SYSMENU,
};
use windows::core::{PCWSTR, w};

use crate::gfx::ComGuard;
use crate::gfx::d2d::RenderSurface;
use crate::gfx::text::{HAlign, TextRenderer, TextStyle, VAlign, WEIGHT_NORMAL, WEIGHT_SEMI_BOLD};

use super::tile_color_dialog::blit_bgra;

pub const WM_APP_TILE_ICON_PREVIEW: u32 = WM_APP + 34;
pub const WM_APP_TILE_ICON_COMMIT: u32 = WM_APP + 35;
pub const WM_APP_TILE_ICON_CANCEL: u32 = WM_APP + 36;

const WM_MOUSELEAVE_ID: u32 = 0x02A3;
const CLASS_NAME: PCWSTR = w!("Bicktop.TileIconDialog");
const WIDTH_DIP: f32 = 420.0;
const HEIGHT_DIP: f32 = 286.0;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TileIconAdjust {
    pub scale_pct: u16,
    pub offset_x_pct: i8,
    pub offset_y_pct: i8,
}

impl TileIconAdjust {
    pub fn pack(self) -> usize {
        let ox = u8::from_ne_bytes(self.offset_x_pct.to_ne_bytes());
        let oy = u8::from_ne_bytes(self.offset_y_pct.to_ne_bytes());
        (usize::from(self.scale_pct) << 16) | (usize::from(ox) << 8) | usize::from(oy)
    }

    pub fn unpack(val: usize) -> Self {
        let scale_pct =
            ((val >> 16) as u16).clamp(TILE_ICON_SCALE_PCT_MIN, TILE_ICON_SCALE_PCT_MAX);
        let ox = i8::from_ne_bytes([((val >> 8) & 0xFF) as u8])
            .clamp(-TILE_ICON_OFFSET_PCT_LIMIT, TILE_ICON_OFFSET_PCT_LIMIT);
        let oy = i8::from_ne_bytes([(val & 0xFF) as u8])
            .clamp(-TILE_ICON_OFFSET_PCT_LIMIT, TILE_ICON_OFFSET_PCT_LIMIT);
        Self {
            scale_pct,
            offset_x_pct: ox,
            offset_y_pct: oy,
        }
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum SliderKind {
    Scale,
    OffsetX,
    OffsetY,
}

impl SliderKind {
    const ALL: [Self; 3] = [Self::Scale, Self::OffsetX, Self::OffsetY];

    const fn row(self) -> usize {
        match self {
            Self::Scale => 0,
            Self::OffsetX => 1,
            Self::OffsetY => 2,
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Scale => "图标缩放",
            Self::OffsetX => "水平偏移 X",
            Self::OffsetY => "垂直偏移 Y",
        }
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum HoverTarget {
    None,
    Slider(SliderKind),
    Value(SliderKind),
    Reset,
    Cancel,
    Ok,
}

struct State {
    hwnd: HWND,
    parent: HWND,
    scale: f32,
    accent_rgb: [u8; 3],
    value: TileIconAdjust,
    drag: Option<SliderKind>,
    editing: Option<(SliderKind, String)>,
    hover: HoverTarget,
    pressed: HoverTarget,
    tracking_leave: bool,
    surface: Option<RenderSurface>,
    text: Option<TextRenderer>,
    // Dropped last so Direct2D/DirectWrite resources release before COM uninit.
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

pub fn open(parent: HWND, initial: TileIconAdjust, accent_rgb: [u8; 3]) -> Result<(), String> {
    close_all();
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
    let ex_style = WS_EX_TOOLWINDOW | WS_EX_DLGMODALFRAME;
    let _ = unsafe { AdjustWindowRectExForDpi(&mut outer, style, false, ex_style, dpi) };
    let (w, h) = (outer.right - outer.left, outer.bottom - outer.top);
    let mut pr = RECT::default();
    let _ = unsafe { GetWindowRect(parent, &mut pr) };
    let x = pr.left + ((pr.right - pr.left) - w) / 2;
    let y = pr.top + ((pr.bottom - pr.top) - h) / 2;

    let raw_ptr = Box::into_raw(Box::new(State {
        hwnd: HWND::default(),
        parent,
        scale,
        accent_rgb,
        value: initial,
        drag: None,
        editing: None,
        hover: HoverTarget::None,
        pressed: HoverTarget::None,
        tracking_leave: false,
        surface: None,
        text: None,
        _com: ComGuard::new(),
    }));
    let hwnd = unsafe {
        CreateWindowExW(
            ex_style,
            CLASS_NAME,
            w!("调整图标大小与位置"),
            style,
            x.max(20),
            y.max(20),
            w,
            h,
            Some(parent),
            None,
            Some(hinst),
            Some(raw_ptr.cast()),
        )
    };
    let hwnd = match hwnd {
        Ok(hwnd) => hwnd,
        Err(error) => {
            unsafe { drop(Box::from_raw(raw_ptr)) };
            return Err(format!("创建图标调节对话框失败：{error}"));
        }
    };
    unsafe {
        (*raw_ptr).hwnd = hwnd;
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, raw_ptr as isize);
        let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
        let _ = SetForegroundWindow(hwnd);
    }
    ACTIVE_HWND.with(|s| *s.borrow_mut() = hwnd.0 as isize);
    Ok(())
}

fn card_rect() -> (f32, f32, f32, f32) {
    (20.0, 20.0, WIDTH_DIP - 40.0, 186.0)
}
fn track_rect(row: usize) -> (f32, f32, f32, f32) {
    (122.0, 42.0 + row as f32 * 52.0, 188.0, 32.0)
}
fn value_rect(row: usize) -> (f32, f32, f32, f32) {
    (320.0, 44.0 + row as f32 * 52.0, 64.0, 28.0)
}
fn reset_btn() -> (f32, f32, f32, f32) {
    (20.0, 226.0, 96.0, 36.0)
}
fn cancel_btn() -> (f32, f32, f32, f32) {
    (220.0, 226.0, 86.0, 36.0)
}
fn ok_btn() -> (f32, f32, f32, f32) {
    (314.0, 226.0, 86.0, 36.0)
}
fn hit(r: (f32, f32, f32, f32), x: f32, y: f32) -> bool {
    x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3
}

fn hit_test(x: f32, y: f32) -> HoverTarget {
    for kind in SliderKind::ALL {
        let row = kind.row();
        if hit(value_rect(row), x, y) {
            return HoverTarget::Value(kind);
        }
        if hit(track_rect(row), x, y) {
            return HoverTarget::Slider(kind);
        }
    }
    if hit(reset_btn(), x, y) {
        return HoverTarget::Reset;
    }
    if hit(cancel_btn(), x, y) {
        return HoverTarget::Cancel;
    }
    if hit(ok_btn(), x, y) {
        return HoverTarget::Ok;
    }
    HoverTarget::None
}

fn emit(state: &State, msg: u32, wparam: usize) {
    if !state.parent.0.is_null() {
        unsafe {
            let _ = PostMessageW(Some(state.parent), msg, WPARAM(wparam), LPARAM(0));
        }
    }
}

fn format_raw_number(value: TileIconAdjust, kind: SliderKind) -> String {
    match kind {
        SliderKind::Scale => format!("{}", value.scale_pct),
        SliderKind::OffsetX => format!("{}", value.offset_x_pct),
        SliderKind::OffsetY => format!("{}", value.offset_y_pct),
    }
}

fn format_value_label(value: TileIconAdjust, kind: SliderKind) -> String {
    match kind {
        SliderKind::Scale => format!("{}%", value.scale_pct),
        SliderKind::OffsetX => format!("{:+}%", value.offset_x_pct),
        SliderKind::OffsetY => format!("{:+}%", value.offset_y_pct),
    }
}

fn commit_edit(state: &mut State) {
    let Some((kind, raw)) = state.editing.take() else {
        return;
    };
    let cleaned = raw.trim().trim_end_matches('%');
    let Ok(parsed) = cleaned.parse::<i32>() else {
        return;
    };
    match kind {
        SliderKind::Scale => {
            state.value.scale_pct = parsed.clamp(
                i32::from(TILE_ICON_SCALE_PCT_MIN),
                i32::from(TILE_ICON_SCALE_PCT_MAX),
            ) as u16;
        }
        SliderKind::OffsetX => {
            let lim = i32::from(TILE_ICON_OFFSET_PCT_LIMIT);
            state.value.offset_x_pct = parsed.clamp(-lim, lim) as i8;
        }
        SliderKind::OffsetY => {
            let lim = i32::from(TILE_ICON_OFFSET_PCT_LIMIT);
            state.value.offset_y_pct = parsed.clamp(-lim, lim) as i8;
        }
    }
    emit(state, WM_APP_TILE_ICON_PREVIEW, state.value.pack());
}

fn update_slider(state: &mut State, kind: SliderKind, x: f32) {
    let (tx, _, tw, _) = track_rect(kind.row());
    let frac = ((x - tx) / tw).clamp(0.0, 1.0);
    match kind {
        SliderKind::Scale => {
            let lo = f32::from(TILE_ICON_SCALE_PCT_MIN);
            let hi = f32::from(TILE_ICON_SCALE_PCT_MAX);
            state.value.scale_pct = (lo + (hi - lo) * frac).round() as u16;
        }
        SliderKind::OffsetX => {
            let lim = f32::from(TILE_ICON_OFFSET_PCT_LIMIT);
            state.value.offset_x_pct = (-lim + 2.0 * lim * frac).round() as i8;
        }
        SliderKind::OffsetY => {
            let lim = f32::from(TILE_ICON_OFFSET_PCT_LIMIT);
            state.value.offset_y_pct = (-lim + 2.0 * lim * frac).round() as i8;
        }
    }
    emit(state, WM_APP_TILE_ICON_PREVIEW, state.value.pack());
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
        WM_MOUSEWHEEL => LRESULT(0),
        WM_MOUSEMOVE => {
            if !state.tracking_leave {
                let mut tme = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                let _ = unsafe { TrackMouseEvent(&mut tme) };
                state.tracking_leave = true;
            }
            let x = (lparam.0 & 0xFFFF) as i16 as f32 / state.scale;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / state.scale;
            if let Some(kind) = state.drag {
                update_slider(state, kind, x);
                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                return LRESULT(0);
            }
            let next = hit_test(x, y);
            if next != state.hover {
                state.hover = next;
                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            }
            LRESULT(0)
        }
        WM_MOUSELEAVE_ID => {
            state.tracking_leave = false;
            if state.hover != HoverTarget::None || state.pressed != HoverTarget::None {
                state.hover = HoverTarget::None;
                state.pressed = HoverTarget::None;
                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let x = (lparam.0 & 0xFFFF) as i16 as f32 / state.scale;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / state.scale;
            let target = hit_test(x, y);
            if let HoverTarget::Value(kind) = target {
                if state.editing.as_ref().is_none_or(|(k, _)| *k != kind) {
                    commit_edit(state);
                    let initial = format_raw_number(state.value, kind);
                    state.editing = Some((kind, initial));
                }
                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                return LRESULT(0);
            }
            commit_edit(state);
            state.pressed = target;
            match target {
                HoverTarget::Slider(kind) => {
                    state.drag = Some(kind);
                    update_slider(state, kind, x);
                    let _ = unsafe { SetCapture(hwnd) };
                }
                HoverTarget::Reset => {
                    state.value = TileIconAdjust {
                        scale_pct: 100,
                        offset_x_pct: 0,
                        offset_y_pct: 0,
                    };
                    emit(state, WM_APP_TILE_ICON_PREVIEW, state.value.pack());
                }
                HoverTarget::Cancel => {
                    emit(state, WM_APP_TILE_ICON_CANCEL, 0);
                    let _ = unsafe { DestroyWindow(hwnd) };
                    return LRESULT(0);
                }
                HoverTarget::Ok => {
                    emit(state, WM_APP_TILE_ICON_COMMIT, state.value.pack());
                    let _ = unsafe { DestroyWindow(hwnd) };
                    return LRESULT(0);
                }
                _ => {}
            }
            let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            state.pressed = HoverTarget::None;
            if state.drag.take().is_some() {
                let _ = unsafe { ReleaseCapture() };
            }
            let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            state.drag = None;
            state.pressed = HoverTarget::None;
            LRESULT(0)
        }
        WM_CHAR => {
            if let Some((_, ref mut buf)) = state.editing {
                let ch = wparam.0 as u16;
                if ch == 0x08 {
                    buf.pop();
                } else if let Some(c) = char::from_u32(u32::from(ch))
                    && (c.is_ascii_digit() || c == '-' || c == '+')
                    && buf.len() < 6
                {
                    buf.push(c);
                }
                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let vk = wparam.0 as u16;
            if vk == 0x1B {
                if state.editing.take().is_some() {
                    let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                } else {
                    emit(state, WM_APP_TILE_ICON_CANCEL, 0);
                    let _ = unsafe { DestroyWindow(hwnd) };
                }
            } else if vk == 0x0D {
                if state.editing.is_some() {
                    commit_edit(state);
                    let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                } else {
                    emit(state, WM_APP_TILE_ICON_COMMIT, state.value.pack());
                    let _ = unsafe { DestroyWindow(hwnd) };
                }
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            emit(state, WM_APP_TILE_ICON_CANCEL, 0);
            let _ = unsafe { DestroyWindow(hwnd) };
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
        a: a.clamp(0.0, 1.0),
    }
}

fn paint(state: &mut State) -> Result<(), String> {
    let s = state.scale;
    let width = (WIDTH_DIP * s).round().max(1.0) as u32;
    let height = (HEIGHT_DIP * s).round().max(1.0) as u32;
    if state.surface.is_none() {
        state.surface = Some(RenderSurface::new(width, height)?);
    }
    if state.text.is_none() {
        state.text = Some(TextRenderer::new()?);
    }
    let surface = state.surface.as_ref().expect("surface initialized");
    let text = state.text.as_ref().expect("text initialized");
    let ac = state.accent_rgb;
    let accent = rgba(ac[0], ac[1], ac[2], 1.0);

    surface.begin_draw();
    let target = surface.target();
    let brush = unsafe { target.CreateSolidColorBrush(&rgba(255, 255, 255, 1.0), None) }
        .map_err(|e| e.to_string())?;
    let bg = rgba(
        SETTINGS_CONTENT_RGB[0],
        SETTINGS_CONTENT_RGB[1],
        SETTINGS_CONTENT_RGB[2],
        1.0,
    );
    unsafe { target.Clear(Some(&bg)) };

    let draw_round = |r: (f32, f32, f32, f32),
                      rad: f32,
                      fill: D2D1_COLOR_F,
                      stroke: Option<D2D1_COLOR_F>| unsafe {
        let rr = D2D1_ROUNDED_RECT {
            rect: D2D_RECT_F {
                left: r.0 * s,
                top: r.1 * s,
                right: (r.0 + r.2) * s,
                bottom: (r.1 + r.3) * s,
            },
            radiusX: rad * s,
            radiusY: rad * s,
        };
        brush.SetColor(&fill);
        target.FillRoundedRectangle(&rr, &brush);
        if let Some(c) = stroke {
            brush.SetColor(&c);
            target.DrawRoundedRectangle(&rr, &brush, (1.0 * s).max(1.0), None);
        }
    };
    let draw_text = |val: &str,
                     r: (f32, f32, f32, f32),
                     size: f32,
                     weight: u16,
                     col: D2D1_COLOR_F,
                     align: HAlign| {
        let style = TextStyle::ui(size * s, weight, col)
            .align(align)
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

    // Card frame matching Settings aesthetic
    draw_round(
        card_rect(),
        6.0,
        rgba(255, 255, 255, 0.035),
        Some(rgba(255, 255, 255, 0.10)),
    );

    let fractions = [
        (f32::from(state.value.scale_pct) - f32::from(TILE_ICON_SCALE_PCT_MIN))
            / f32::from(TILE_ICON_SCALE_PCT_MAX - TILE_ICON_SCALE_PCT_MIN),
        (f32::from(state.value.offset_x_pct) + f32::from(TILE_ICON_OFFSET_PCT_LIMIT))
            / (2.0 * f32::from(TILE_ICON_OFFSET_PCT_LIMIT)),
        (f32::from(state.value.offset_y_pct) + f32::from(TILE_ICON_OFFSET_PCT_LIMIT))
            / (2.0 * f32::from(TILE_ICON_OFFSET_PCT_LIMIT)),
    ];

    for kind in SliderKind::ALL {
        let i = kind.row();
        let (tx, ty, tw, th) = track_rect(i);
        let vr = value_rect(i);
        let frac = fractions[i].clamp(0.0, 1.0);
        let active = state.drag == Some(kind) || state.hover == HoverTarget::Slider(kind);

        draw_text(
            kind.label(),
            (36.0, ty, 80.0, th),
            13.0,
            WEIGHT_NORMAL,
            rgba(255, 255, 255, 0.90),
            HAlign::Left,
        );
        let bar_y = ty + th * 0.5 - 2.0;
        draw_round(
            (tx, bar_y, tw, 4.0),
            2.0,
            rgba(255, 255, 255, if active { 0.28 } else { 0.18 }),
            None,
        );
        let fill_w = (tw * frac).max(2.0);
        draw_round((tx, bar_y, fill_w, 4.0), 2.0, accent, None);

        let kx = tx + tw * frac;
        let ky = ty + th * 0.5;
        unsafe {
            brush.SetColor(&accent);
            target.FillEllipse(
                &D2D1_ELLIPSE {
                    point: Vector2::new(kx * s, ky * s),
                    radiusX: (if active { 9.5 } else { 8.5 }) * s,
                    radiusY: (if active { 9.5 } else { 8.5 }) * s,
                },
                &brush,
            );
            brush.SetColor(&rgba(255, 255, 255, 0.98));
            target.FillEllipse(
                &D2D1_ELLIPSE {
                    point: Vector2::new(kx * s, ky * s),
                    radiusX: (if active { 4.2 } else { 3.6 }) * s,
                    radiusY: (if active { 4.2 } else { 3.6 }) * s,
                },
                &brush,
            );
        }

        // Direct numeric input badge
        let is_editing = state.editing.as_ref().is_some_and(|(k, _)| *k == kind);
        let val_hover = state.hover == HoverTarget::Value(kind);
        draw_round(
            vr,
            4.0,
            if is_editing {
                rgba(255, 255, 255, 0.11)
            } else if val_hover {
                rgba(255, 255, 255, 0.08)
            } else {
                rgba(255, 255, 255, 0.04)
            },
            Some(if is_editing {
                accent
            } else if val_hover {
                rgba(255, 255, 255, 0.24)
            } else {
                rgba(255, 255, 255, 0.12)
            }),
        );
        let val_text = if let Some((k, ref buf)) = state.editing
            && k == kind
        {
            format!("{buf}|")
        } else {
            format_value_label(state.value, kind)
        };
        draw_text(
            &val_text,
            vr,
            12.0,
            WEIGHT_NORMAL,
            rgba(255, 255, 255, if is_editing { 0.98 } else { 0.85 }),
            HAlign::Center,
        );
    }

    // Subtle hint under sliders
    draw_text(
        "点击右侧数值可直接输入；滑块不支持滚轮误触",
        (36.0, 182.0, WIDTH_DIP - 72.0, 18.0),
        11.0,
        WEIGHT_NORMAL,
        rgba(255, 255, 255, 0.45),
        HAlign::Left,
    );

    // Footer buttons with hover/pressed states
    let secondary_btn = |r: (f32, f32, f32, f32), label: &str, t: HoverTarget| {
        let hov = state.hover == t;
        let prs = state.pressed == t;
        draw_round(
            r,
            3.0,
            rgba(
                255,
                255,
                255,
                if prs {
                    0.06
                } else if hov {
                    0.12
                } else {
                    0.07
                },
            ),
            Some(rgba(255, 255, 255, 0.16)),
        );
        draw_text(
            label,
            r,
            12.5,
            WEIGHT_NORMAL,
            rgba(255, 255, 255, 0.92),
            HAlign::Center,
        );
    };
    secondary_btn(reset_btn(), "重置默认", HoverTarget::Reset);
    secondary_btn(cancel_btn(), "取消", HoverTarget::Cancel);

    let ok_hov = state.hover == HoverTarget::Ok;
    let ok_prs = state.pressed == HoverTarget::Ok;
    draw_round(
        ok_btn(),
        3.0,
        rgba(
            ac[0],
            ac[1],
            ac[2],
            if ok_prs {
                0.76
            } else if ok_hov {
                0.92
            } else {
                0.86
            },
        ),
        None,
    );
    draw_text(
        "确定",
        ok_btn(),
        12.5,
        WEIGHT_SEMI_BOLD,
        rgba(255, 255, 255, 1.0),
        HAlign::Center,
    );

    let pixels = surface.finish()?;
    blit_bgra(state.hwnd, width, height, &pixels);
    Ok(())
}
