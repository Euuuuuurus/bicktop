//! Unified tile color picker dialog opened from the tile "个性化 → 设置颜色..." menu.
//!
//! Includes:
//! - Automatic color reset button ("自动")
//! - 8 preset tile colors (`TILE_COLOR_PRESETS`)
//! - 8 custom saved color slots backed by `settings.recent_custom_colors`
//! - Interactive 2D SV square + Hue bar + Hex display + Save-to-slot button

use std::cell::RefCell;
use std::ffi::c_void;

use bicktop_core::{
    HsvColor, RgbColor, TILE_COLOR_PRESETS, hsv_to_rgb, parse_hex_color, push_recent_custom_color,
    rgb_to_hsv,
};
use windows::Foundation::Numerics::Vector2;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_COLOR_F};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ELLIPSE, D2D1_ROUNDED_RECT, ID2D1RenderTarget, ID2D1SolidColorBrush,
};
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA, GetWindowLongPtrW,
    GetWindowRect, IDC_ARROW, IsWindow, LoadCursorW, PostMessageW, RegisterClassW, SW_SHOWNORMAL,
    SetForegroundWindow, SetWindowLongPtrW, ShowWindow, WM_APP, WM_CAPTURECHANGED, WM_CHAR,
    WM_CLOSE, WM_DESTROY, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE,
    WM_NCDESTROY, WM_PAINT, WNDCLASSW, WS_CAPTION, WS_EX_DLGMODALFRAME, WS_EX_TOOLWINDOW, WS_POPUP,
    WS_SYSMENU,
};
use windows::core::{PCWSTR, w};

use crate::gfx::ComGuard;
use crate::gfx::d2d::RenderSurface;
use crate::gfx::text::{TextRenderer, TextStyle, WEIGHT_NORMAL, WEIGHT_SEMI_BOLD};

pub const WM_APP_TILE_COLOR_PREVIEW: u32 = WM_APP + 30;
pub const WM_APP_TILE_COLOR_COMMIT: u32 = WM_APP + 31;
pub const WM_APP_TILE_COLOR_CANCEL: u32 = WM_APP + 32;
pub const WM_APP_TILE_COLOR_SAVE_SLOT: u32 = WM_APP + 33;

const CLASS_NAME: PCWSTR = w!("Bicktop.TileColorDialog");
const WIDTH_DIP: f32 = 440.0;
const HEIGHT_DIP: f32 = 470.0;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TileColorChoice {
    Auto,
    Preset(u8),
    Custom(RgbColor),
}

impl TileColorChoice {
    pub fn pack(self) -> usize {
        match self {
            Self::Auto => 0x0100_0000,
            Self::Preset(idx) => 0x0200_0000 | usize::from(idx),
            Self::Custom(c) => {
                0x0300_0000 | (usize::from(c.r) << 16) | (usize::from(c.g) << 8) | usize::from(c.b)
            }
        }
    }

    pub fn unpack(value: usize) -> Self {
        match value & 0xFF00_0000 {
            0x0100_0000 => Self::Auto,
            0x0200_0000 => Self::Preset((value & 0xFF) as u8),
            _ => Self::Custom(RgbColor::new(
                ((value >> 16) & 0xFF) as u8,
                ((value >> 8) & 0xFF) as u8,
                (value & 0xFF) as u8,
            )),
        }
    }
}

#[derive(Clone, Copy)]
struct RectF {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}

impl RectF {
    const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    fn contains(self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
    fn d2d(self, scale: f32) -> D2D_RECT_F {
        D2D_RECT_F {
            left: (self.x * scale).round(),
            top: (self.y * scale).round(),
            right: ((self.x + self.w) * scale).round(),
            bottom: ((self.y + self.h) * scale).round(),
        }
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum DragMode {
    None,
    Sv,
    Hue,
}

struct State {
    hwnd: HWND,
    parent: HWND,
    scale: f32,
    choice: TileColorChoice,
    hsv: HsvColor,
    hex_buf: String,
    hex_focused: bool,
    slots: Vec<RgbColor>,
    drag: DragMode,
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

pub fn open(
    parent: HWND,
    initial: TileColorChoice,
    initial_rgb: RgbColor,
    slots: Vec<RgbColor>,
) -> Result<(), String> {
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

    let boxed = Box::new(State {
        hwnd: HWND::default(),
        parent,
        scale,
        choice: initial,
        hsv: rgb_to_hsv(initial_rgb),
        hex_buf: format!(
            "#{:02X}{:02X}{:02X}",
            initial_rgb.r, initial_rgb.g, initial_rgb.b
        ),
        hex_focused: false,
        slots,
        drag: DragMode::None,
    });
    let raw_ptr = Box::into_raw(boxed);
    let hwnd = unsafe {
        CreateWindowExW(
            ex_style,
            CLASS_NAME,
            w!("设置磁贴颜色"),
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
            return Err(format!("创建颜色对话框失败：{error}"));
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

fn auto_btn() -> RectF {
    RectF::new(20.0, 38.0, 96.0, 30.0)
}
fn preset_rect(i: usize) -> RectF {
    RectF::new(128.0 + (i as f32) * 36.5, 38.0, 30.0, 30.0)
}
fn slot_rect(i: usize) -> RectF {
    RectF::new(20.0 + (i as f32) * 36.5, 104.0, 30.0, 30.0)
}
fn save_slot_btn() -> RectF {
    RectF::new(320.0, 104.0, 100.0, 30.0)
}
fn sv_rect() -> RectF {
    RectF::new(20.0, 168.0, 272.0, 184.0)
}
fn hue_rect() -> RectF {
    RectF::new(306.0, 168.0, 24.0, 184.0)
}
fn preview_rect() -> RectF {
    RectF::new(344.0, 168.0, 76.0, 62.0)
}
fn hex_rect() -> RectF {
    RectF::new(20.0, 366.0, 140.0, 32.0)
}
fn cancel_btn() -> RectF {
    RectF::new(236.0, 418.0, 88.0, 34.0)
}
fn apply_btn() -> RectF {
    RectF::new(332.0, 418.0, 88.0, 34.0)
}

fn current_rgb(state: &State) -> RgbColor {
    match state.choice {
        TileColorChoice::Auto => hsv_to_rgb(state.hsv),
        TileColorChoice::Preset(idx) => {
            let p = TILE_COLOR_PRESETS[usize::from(idx).min(TILE_COLOR_PRESETS.len() - 1)];
            RgbColor::new(p[0], p[1], p[2])
        }
        TileColorChoice::Custom(c) => c,
    }
}

fn post_parent(state: &State, msg: u32, wparam: usize) {
    if !state.parent.0.is_null() {
        unsafe {
            let _ = PostMessageW(Some(state.parent), msg, WPARAM(wparam), LPARAM(0));
        }
    }
}

fn set_custom_hsv(state: &mut State, hsv: HsvColor) {
    state.hsv = hsv;
    let rgb = hsv_to_rgb(hsv);
    state.choice = TileColorChoice::Custom(rgb);
    state.hex_buf = format!("#{:02X}{:02X}{:02X}", rgb.r, rgb.g, rgb.b);
    post_parent(state, WM_APP_TILE_COLOR_PREVIEW, state.choice.pack());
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
            let _ = paint_dialog(state);
            let _ = unsafe { EndPaint(hwnd, &ps) };
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let x = (lparam.0 & 0xFFFF) as i16 as f32 / state.scale;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / state.scale;
            state.hex_focused = hex_rect().contains(x, y);
            if auto_btn().contains(x, y) {
                state.choice = TileColorChoice::Auto;
                post_parent(state, WM_APP_TILE_COLOR_PREVIEW, state.choice.pack());
            } else if let Some(idx) =
                (0..TILE_COLOR_PRESETS.len()).find(|&i| preset_rect(i).contains(x, y))
            {
                let p = TILE_COLOR_PRESETS[idx];
                let rgb = RgbColor::new(p[0], p[1], p[2]);
                state.choice = TileColorChoice::Preset(idx as u8);
                state.hsv = rgb_to_hsv(rgb);
                state.hex_buf = format!("#{:02X}{:02X}{:02X}", rgb.r, rgb.g, rgb.b);
                post_parent(state, WM_APP_TILE_COLOR_PREVIEW, state.choice.pack());
            } else if let Some(idx) = (0..8).find(|&i| slot_rect(i).contains(x, y)) {
                if let Some(&rgb) = state.slots.get(idx) {
                    state.hsv = rgb_to_hsv(rgb);
                    state.choice = TileColorChoice::Custom(rgb);
                    state.hex_buf = format!("#{:02X}{:02X}{:02X}", rgb.r, rgb.g, rgb.b);
                    post_parent(state, WM_APP_TILE_COLOR_PREVIEW, state.choice.pack());
                }
            } else if save_slot_btn().contains(x, y) {
                let rgb = current_rgb(state);
                push_recent_custom_color(&mut state.slots, rgb);
                post_parent(
                    state,
                    WM_APP_TILE_COLOR_SAVE_SLOT,
                    TileColorChoice::Custom(rgb).pack(),
                );
            } else if sv_rect().contains(x, y) {
                state.drag = DragMode::Sv;
                update_sv(state, x, y);
                let _ = unsafe { SetCapture(hwnd) };
            } else if hue_rect().contains(x, y) {
                state.drag = DragMode::Hue;
                update_hue(state, y);
                let _ = unsafe { SetCapture(hwnd) };
            } else if cancel_btn().contains(x, y) {
                post_parent(state, WM_APP_TILE_COLOR_CANCEL, 0);
                let _ = unsafe { DestroyWindow(hwnd) };
                return LRESULT(0);
            } else if apply_btn().contains(x, y) {
                post_parent(state, WM_APP_TILE_COLOR_COMMIT, state.choice.pack());
                let _ = unsafe { DestroyWindow(hwnd) };
                return LRESULT(0);
            }
            let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            LRESULT(0)
        }
        WM_MOUSEMOVE if state.drag != DragMode::None => {
            let x = (lparam.0 & 0xFFFF) as i16 as f32 / state.scale;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / state.scale;
            if state.drag == DragMode::Sv {
                update_sv(state, x, y);
            } else {
                update_hue(state, y);
            }
            let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if state.drag != DragMode::None {
                state.drag = DragMode::None;
                let _ = unsafe { ReleaseCapture() };
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED => {
            state.drag = DragMode::None;
            LRESULT(0)
        }
        WM_CHAR if state.hex_focused => {
            let ch = char::from_u32(wparam.0 as u32).unwrap_or('\0');
            if ch == '\x08' {
                state.hex_buf.pop();
            } else if (ch.is_ascii_hexdigit() || ch == '#') && state.hex_buf.len() < 7 {
                state.hex_buf.push(ch.to_ascii_uppercase());
            }
            if let Ok(rgb) = parse_hex_color(&state.hex_buf) {
                state.hsv = rgb_to_hsv(rgb);
                state.choice = TileColorChoice::Custom(rgb);
                post_parent(state, WM_APP_TILE_COLOR_PREVIEW, state.choice.pack());
            }
            let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            LRESULT(0)
        }
        WM_KEYDOWN => {
            let key = wparam.0 as u16;
            if key == 0x1B {
                post_parent(state, WM_APP_TILE_COLOR_CANCEL, 0);
                let _ = unsafe { DestroyWindow(hwnd) };
                return LRESULT(0);
            } else if key == 0x0D {
                post_parent(state, WM_APP_TILE_COLOR_COMMIT, state.choice.pack());
                let _ = unsafe { DestroyWindow(hwnd) };
                return LRESULT(0);
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            post_parent(state, WM_APP_TILE_COLOR_CANCEL, 0);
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

fn update_sv(state: &mut State, x: f32, y: f32) {
    let r = sv_rect();
    let s = ((x - r.x) / r.w).clamp(0.0, 1.0);
    let v = (1.0 - (y - r.y) / r.h).clamp(0.0, 1.0);
    set_custom_hsv(
        state,
        HsvColor {
            h: state.hsv.h,
            s,
            v,
        },
    );
}

fn update_hue(state: &mut State, y: f32) {
    let r = hue_rect();
    let h = (((y - r.y) / r.h).clamp(0.0, 1.0)) * 360.0;
    set_custom_hsv(
        state,
        HsvColor {
            h: h.clamp(0.0, 359.99),
            s: state.hsv.s,
            v: state.hsv.v,
        },
    );
}

fn rgba(r: u8, g: u8, b: u8, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: f32::from(r) / 255.0,
        g: f32::from(g) / 255.0,
        b: f32::from(b) / 255.0,
        a: a.clamp(0.0, 1.0),
    }
}

fn paint_dialog(state: &State) -> Result<(), String> {
    let scale = state.scale;
    let width = (WIDTH_DIP * scale).round().max(1.0) as u32;
    let height = (HEIGHT_DIP * scale).round().max(1.0) as u32;
    let _com = ComGuard::new();
    let surface = RenderSurface::new(width, height)?;
    let text = TextRenderer::new()?;
    surface.begin_draw();
    let target = surface.target();
    let brush = unsafe { target.CreateSolidColorBrush(&rgba(255, 255, 255, 1.0), None) }
        .map_err(|e| e.to_string())?;
    let bg = rgba(26, 28, 32, 1.0);
    unsafe { target.Clear(Some(&bg)) };

    let draw_round = |r: RectF, rad: f32, fill: D2D1_COLOR_F, stroke: Option<D2D1_COLOR_F>| unsafe {
        let rr = D2D1_ROUNDED_RECT {
            rect: r.d2d(scale),
            radiusX: rad * scale,
            radiusY: rad * scale,
        };
        brush.SetColor(&fill);
        target.FillRoundedRectangle(&rr, &brush);
        if let Some(c) = stroke {
            brush.SetColor(&c);
            target.DrawRoundedRectangle(&rr, &brush, (1.2 * scale).max(1.0), None);
        }
    };
    let draw_text = |value: &str, r: RectF, size: f32, weight: u16, col: D2D1_COLOR_F| {
        let style = TextStyle::ui(size * scale, weight, col);
        let _ = text.draw(
            target,
            &brush,
            value,
            &style,
            r.x * scale,
            r.y * scale,
            r.w * scale,
            r.h * scale,
        );
    };

    draw_text(
        "预设颜色",
        RectF::new(20.0, 14.0, 200.0, 20.0),
        13.0,
        WEIGHT_SEMI_BOLD,
        rgba(255, 255, 255, 0.9),
    );
    let is_auto = state.choice == TileColorChoice::Auto;
    draw_round(
        auto_btn(),
        4.0,
        rgba(46, 50, 58, 1.0),
        Some(if is_auto {
            rgba(0, 120, 212, 1.0)
        } else {
            rgba(255, 255, 255, 0.18)
        }),
    );
    draw_text(
        "自动",
        RectF::new(54.0, 44.0, 50.0, 20.0),
        12.5,
        WEIGHT_NORMAL,
        rgba(255, 255, 255, 0.92),
    );

    for (i, p) in TILE_COLOR_PRESETS.iter().enumerate() {
        let selected = state.choice == TileColorChoice::Preset(i as u8);
        draw_round(
            preset_rect(i),
            4.0,
            rgba(p[0], p[1], p[2], 1.0),
            Some(if selected {
                rgba(255, 255, 255, 1.0)
            } else {
                rgba(255, 255, 255, 0.22)
            }),
        );
    }

    draw_text(
        "自定义保存颜色槽位",
        RectF::new(20.0, 80.0, 260.0, 20.0),
        13.0,
        WEIGHT_SEMI_BOLD,
        rgba(255, 255, 255, 0.9),
    );
    for i in 0..8 {
        if let Some(c) = state.slots.get(i) {
            let selected = state.choice == TileColorChoice::Custom(*c);
            draw_round(
                slot_rect(i),
                4.0,
                rgba(c.r, c.g, c.b, 1.0),
                Some(if selected {
                    rgba(255, 255, 255, 1.0)
                } else {
                    rgba(255, 255, 255, 0.22)
                }),
            );
        } else {
            draw_round(
                slot_rect(i),
                4.0,
                rgba(38, 41, 48, 0.7),
                Some(rgba(255, 255, 255, 0.14)),
            );
            draw_text(
                "+",
                RectF::new(slot_rect(i).x + 10.0, slot_rect(i).y + 5.0, 14.0, 20.0),
                13.0,
                WEIGHT_NORMAL,
                rgba(255, 255, 255, 0.3),
            );
        }
    }
    draw_round(
        save_slot_btn(),
        4.0,
        rgba(0, 120, 212, 0.28),
        Some(rgba(0, 120, 212, 0.9)),
    );
    draw_text(
        "保存到槽位",
        RectF::new(335.0, 110.0, 76.0, 20.0),
        12.0,
        WEIGHT_NORMAL,
        rgba(255, 255, 255, 0.95),
    );

    draw_text(
        "调色盘",
        RectF::new(20.0, 144.0, 200.0, 20.0),
        13.0,
        WEIGHT_SEMI_BOLD,
        rgba(255, 255, 255, 0.9),
    );
    paint_sv_and_hue(target, &brush, state, scale);

    let preview = current_rgb(state);
    draw_round(
        preview_rect(),
        6.0,
        rgba(preview.r, preview.g, preview.b, 1.0),
        Some(rgba(255, 255, 255, 0.35)),
    );
    draw_text(
        "当前预览",
        RectF::new(344.0, 238.0, 76.0, 20.0),
        12.0,
        WEIGHT_NORMAL,
        rgba(255, 255, 255, 0.72),
    );

    draw_round(
        hex_rect(),
        4.0,
        rgba(38, 42, 49, 1.0),
        Some(if state.hex_focused {
            rgba(0, 120, 212, 1.0)
        } else {
            rgba(255, 255, 255, 0.22)
        }),
    );
    let hex_disp = if state.hex_focused {
        format!("{}|", state.hex_buf)
    } else {
        state.hex_buf.clone()
    };
    draw_text(
        &hex_disp,
        RectF::new(30.0, 373.0, 120.0, 20.0),
        13.0,
        WEIGHT_NORMAL,
        rgba(255, 255, 255, 0.95),
    );
    draw_text(
        "点击输入 #RRGGBB 色值",
        RectF::new(172.0, 373.0, 220.0, 20.0),
        12.0,
        WEIGHT_NORMAL,
        rgba(255, 255, 255, 0.55),
    );

    draw_round(
        cancel_btn(),
        4.0,
        rgba(52, 56, 64, 1.0),
        Some(rgba(255, 255, 255, 0.16)),
    );
    draw_text(
        "取消",
        RectF::new(266.0, 425.0, 40.0, 20.0),
        13.0,
        WEIGHT_NORMAL,
        rgba(255, 255, 255, 0.92),
    );
    draw_round(apply_btn(), 4.0, rgba(0, 120, 212, 1.0), None);
    draw_text(
        "应用",
        RectF::new(362.0, 425.0, 40.0, 20.0),
        13.0,
        WEIGHT_SEMI_BOLD,
        rgba(255, 255, 255, 1.0),
    );

    let pixels = surface.finish()?;
    blit_bgra(state.hwnd, width, height, &pixels);
    Ok(())
}

fn paint_sv_and_hue(
    target: &ID2D1RenderTarget,
    brush: &ID2D1SolidColorBrush,
    state: &State,
    scale: f32,
) {
    let sv = sv_rect();
    let cols = 34usize;
    let rows = 24usize;
    for ry in 0..rows {
        let v = 1.0 - (ry as f32 + 0.5) / rows as f32;
        for cx in 0..cols {
            let s = (cx as f32 + 0.5) / cols as f32;
            let c = hsv_to_rgb(HsvColor {
                h: state.hsv.h,
                s,
                v,
            });
            let cell = RectF::new(
                sv.x + (cx as f32) * sv.w / cols as f32,
                sv.y + (ry as f32) * sv.h / rows as f32,
                sv.w / cols as f32 + 0.6,
                sv.h / rows as f32 + 0.6,
            );
            unsafe {
                brush.SetColor(&rgba(c.r, c.g, c.b, 1.0));
                target.FillRectangle(&cell.d2d(scale), brush);
            }
        }
    }
    let sx = sv.x + state.hsv.s * sv.w;
    let sy = sv.y + (1.0 - state.hsv.v) * sv.h;
    unsafe {
        brush.SetColor(&rgba(255, 255, 255, 1.0));
        target.DrawEllipse(
            &D2D1_ELLIPSE {
                point: Vector2::new(sx * scale, sy * scale),
                radiusX: 6.0 * scale,
                radiusY: 6.0 * scale,
            },
            brush,
            (2.0 * scale).max(1.5),
            None,
        );
    }

    let hue = hue_rect();
    let steps = 46usize;
    for i in 0..steps {
        let h = (i as f32 + 0.5) * 360.0 / steps as f32;
        let c = hsv_to_rgb(HsvColor { h, s: 1.0, v: 1.0 });
        let bar = RectF::new(
            hue.x,
            hue.y + (i as f32) * hue.h / steps as f32,
            hue.w,
            hue.h / steps as f32 + 0.6,
        );
        unsafe {
            brush.SetColor(&rgba(c.r, c.g, c.b, 1.0));
            target.FillRectangle(&bar.d2d(scale), brush);
        }
    }
    let hy = hue.y + (state.hsv.h / 360.0) * hue.h;
    let marker = RectF::new(hue.x - 2.0, hy - 2.5, hue.w + 4.0, 5.0);
    unsafe {
        brush.SetColor(&rgba(255, 255, 255, 1.0));
        target.DrawRectangle(&marker.d2d(scale), brush, (1.5 * scale).max(1.0), None);
    }
}

pub(crate) fn blit_bgra(hwnd: HWND, width: u32, height: u32, pixels: &[u8]) {
    use windows::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, GetDC, ReleaseDC, SRCCOPY,
        StretchDIBits,
    };
    let dc = unsafe { GetDC(Some(hwnd)) };
    if dc.is_invalid() {
        return;
    }
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width as i32,
            biHeight: -(height as i32),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..BITMAPINFOHEADER::default()
        },
        ..BITMAPINFO::default()
    };
    unsafe {
        let _ = StretchDIBits(
            dc,
            0,
            0,
            width as i32,
            height as i32,
            0,
            0,
            width as i32,
            height as i32,
            Some(pixels.as_ptr().cast()),
            &info,
            DIB_RGB_COLORS,
            SRCCOPY,
        );
        let _ = ReleaseDC(Some(hwnd), dc);
    }
}
