//! First-run configuration wizard and interactive gesture tutorial.
//!
//! Launches automatically when `settings.onboarding_completed == false`, and
//! can be reopened anytime from Settings or the tray menu.

use std::cell::RefCell;
use std::ffi::c_void;
use std::time::Instant;

use bicktop_core::{BackgroundEffect, RunMode, Settings, SettingsStore};
use windows::Foundation::Numerics::Vector2;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{D2D_RECT_F, D2D1_COLOR_F};
use windows::Win32::Graphics::Direct2D::{D2D1_ELLIPSE, D2D1_ROUNDED_RECT};
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{AdjustWindowRectExForDpi, GetDpiForWindow};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA, GetWindowLongPtrW,
    GetWindowRect, IDC_ARROW, IsWindow, KillTimer, LoadCursorW, PostMessageW, RegisterClassW,
    SW_SHOWNORMAL, SetForegroundWindow, SetTimer, SetWindowLongPtrW, ShowWindow, WM_CLOSE,
    WM_DESTROY, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN, WM_NCDESTROY, WM_PAINT, WM_TIMER,
    WNDCLASSW, WS_CAPTION, WS_EX_DLGMODALFRAME, WS_EX_TOOLWINDOW, WS_POPUP, WS_SYSMENU,
};
use windows::core::{PCWSTR, w};

use crate::gfx::ComGuard;
use crate::gfx::d2d::RenderSurface;
use crate::gfx::text::{HAlign, TextRenderer, TextStyle, VAlign, WEIGHT_NORMAL, WEIGHT_SEMI_BOLD};

use super::onboarding_demos::draw_step3_cards;
use super::tile_color_dialog::blit_bgra;

const CLASS_NAME: PCWSTR = w!("Bicktop.OnboardingWizard");
const WIDTH_DIP: f32 = 620.0;
const HEIGHT_DIP: f32 = 580.0;
const TIMER_DEMO_ANIM: usize = 1;
const DEMO_FRAME_MS: u32 = 33;

const FOOTER_Y: f32 = 522.0;
const SKIP_BTN: (f32, f32, f32, f32) = (28.0, FOOTER_Y, 76.0, 34.0);
const BACK_BTN: (f32, f32, f32, f32) = (372.0, FOOTER_Y, 92.0, 34.0);
const NEXT_BTN: (f32, f32, f32, f32) = (474.0, FOOTER_Y, 118.0, 34.0);

struct State {
    hwnd: HWND,
    parent: HWND,
    scale: f32,
    step: u8,
    store: SettingsStore,
    settings: Settings,
    anim_start: Instant,
    timer_active: bool,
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

pub fn open(parent: HWND, settings: Settings, store: SettingsStore) -> Result<(), String> {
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
    let mut x = pr.left + ((pr.right - pr.left) - w) / 2;
    let mut y = pr.top + ((pr.bottom - pr.top) - h) / 2;
    if pr.right - pr.left < 100 {
        x = 240;
        y = 110;
    }

    let raw_ptr = Box::into_raw(Box::new(State {
        hwnd: HWND::default(),
        parent,
        scale,
        step: 0,
        store,
        settings,
        anim_start: Instant::now(),
        timer_active: false,
        surface: None,
        text: None,
        _com: ComGuard::new(),
    }));
    let hwnd = unsafe {
        CreateWindowExW(
            ex_style,
            CLASS_NAME,
            w!("欢迎使用 Bicktop — 初次配置与教程"),
            style,
            x.max(40),
            y.max(40),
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
            return Err(format!("创建引导窗口失败：{error}"));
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

fn hit(r: (f32, f32, f32, f32), x: f32, y: f32) -> bool {
    x >= r.0 && x < r.0 + r.2 && y >= r.1 && y < r.1 + r.3
}

fn sync_demo_timer(state: &mut State) {
    let want = state.step == 2;
    if want && !state.timer_active {
        state.anim_start = Instant::now();
        // SAFETY: state.hwnd is live while the wizard window exists.
        if unsafe { SetTimer(Some(state.hwnd), TIMER_DEMO_ANIM, DEMO_FRAME_MS, None) } != 0 {
            state.timer_active = true;
        }
    } else if !want && state.timer_active {
        // SAFETY: Matches the timer created above on this same HWND.
        let _ = unsafe { KillTimer(Some(state.hwnd), TIMER_DEMO_ANIM) };
        state.timer_active = false;
    }
}

fn finish(state: &mut State) {
    if state.timer_active {
        let _ = unsafe { KillTimer(Some(state.hwnd), TIMER_DEMO_ANIM) };
        state.timer_active = false;
    }
    state.settings.onboarding_completed = true;
    state.settings.sanitize();
    let _ = state.store.save(&state.settings);
    if !state.parent.0.is_null() {
        unsafe {
            let _ = PostMessageW(
                Some(state.parent),
                crate::window::WM_APP_SETTINGS_CHANGED,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }
    unsafe {
        let _ = DestroyWindow(state.hwnd);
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
        WM_TIMER if wparam.0 == TIMER_DEMO_ANIM => {
            let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            let x = (lparam.0 & 0xFFFF) as i16 as f32 / state.scale;
            let y = ((lparam.0 >> 16) & 0xFFFF) as i16 as f32 / state.scale;
            if hit(SKIP_BTN, x, y) {
                finish(state);
                return LRESULT(0);
            }
            if state.step > 0 && hit(BACK_BTN, x, y) {
                state.step -= 1;
                sync_demo_timer(state);
            } else if hit(NEXT_BTN, x, y) {
                if state.step < 2 {
                    state.step += 1;
                    sync_demo_timer(state);
                } else {
                    finish(state);
                    return LRESULT(0);
                }
            } else {
                match state.step {
                    0 => {
                        if hit((28.0, 128.0, 272.0, 250.0), x, y) {
                            state.settings.run_mode = RunMode::Start;
                            if state.settings.background_effect == BackgroundEffect::Custom {
                                state
                                    .settings
                                    .select_background_effect(BackgroundEffect::Acrylic);
                            }
                        } else if hit((320.0, 128.0, 272.0, 250.0), x, y) {
                            state.settings.run_mode = RunMode::Desktop;
                            state
                                .settings
                                .select_background_effect(BackgroundEffect::Custom);
                        }
                    }
                    1 => {
                        if state.settings.run_mode == RunMode::Start {
                            for (i, eff) in BackgroundEffect::ALL.into_iter().enumerate() {
                                if hit((28.0 + i as f32 * 194.0, 134.0, 176.0, 78.0), x, y) {
                                    state.settings.select_background_effect(eff);
                                }
                            }
                        }
                        if hit((28.0, 248.0, 564.0, 62.0), x, y) {
                            state.settings.taskbar_start_button_enabled =
                                !state.settings.taskbar_start_button_enabled;
                        }
                        if hit((28.0, 322.0, 564.0, 62.0), x, y) {
                            state.settings.context_menu_enabled =
                                !state.settings.context_menu_enabled;
                        }
                    }
                    _ => {}
                }
            }
            let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if wparam.0 as u16 == 0x1B {
                finish(state);
            } else if wparam.0 as u16 == 0x0D {
                if state.step < 2 {
                    state.step += 1;
                    sync_demo_timer(state);
                    let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
                } else {
                    finish(state);
                }
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            finish(state);
            LRESULT(0)
        }
        WM_DESTROY => {
            if state.timer_active {
                let _ = unsafe { KillTimer(Some(hwnd), TIMER_DEMO_ANIM) };
                state.timer_active = false;
            }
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

fn accent_rgba(rgb: [u8; 3], a: f32) -> D2D1_COLOR_F {
    rgba(rgb[0], rgb[1], rgb[2], a)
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
    let text = state.text.as_ref().expect("text renderer initialized");
    let accent_rgb = crate::render::resolved_accent_rgb(&state.settings);
    let accent = accent_rgba(accent_rgb, 1.0);

    surface.begin_draw();
    let target = surface.target();
    let brush = unsafe { target.CreateSolidColorBrush(&rgba(255, 255, 255, 1.0), None) }
        .map_err(|e| e.to_string())?;
    let bg = rgba(22, 25, 30, 1.0);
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
            target.DrawRoundedRectangle(&rr, &brush, (1.4 * s).max(1.0), None);
        }
    };
    let draw_text =
        |val: &str, r: (f32, f32, f32, f32), size: f32, weight: u16, col: D2D1_COLOR_F| {
            let style = TextStyle::ui(size * s, weight, col)
                .wrap()
                .valign(VAlign::Top);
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
    let draw_btn_label =
        |val: &str, r: (f32, f32, f32, f32), size: f32, weight: u16, col: D2D1_COLOR_F| {
            let style = TextStyle::ui(size * s, weight, col)
                .align(HAlign::Center)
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

    // Header + step dots
    let titles = [
        ("1 / 3  选择运行模式", "之后随时可在 Bicktop 设置中切换"),
        (
            "2 / 3  材质与系统集成",
            "按需开启背景材质与任务栏 / 右键菜单集成",
        ),
        (
            "3 / 3  效率手势教程",
            "掌握这三个常用手势，整理与选择磁贴更高效",
        ),
    ];
    let (heading, subtitle) = titles[usize::from(state.step)];
    draw_text(
        heading,
        (28.0, 26.0, 460.0, 32.0),
        21.0,
        WEIGHT_SEMI_BOLD,
        rgba(255, 255, 255, 0.96),
    );
    draw_text(
        subtitle,
        (28.0, 62.0, 480.0, 24.0),
        13.0,
        WEIGHT_NORMAL,
        rgba(255, 255, 255, 0.65),
    );
    for i in 0..3_u8 {
        let cx = 540.0 + i as f32 * 18.0;
        let col = if i == state.step {
            accent
        } else {
            rgba(255, 255, 255, 0.25)
        };
        unsafe {
            brush.SetColor(&col);
            target.FillEllipse(
                &D2D1_ELLIPSE {
                    point: Vector2::new(cx * s, 42.0 * s),
                    radiusX: 4.5 * s,
                    radiusY: 4.5 * s,
                },
                &brush,
            );
        }
    }

    match state.step {
        0 => {
            let start_sel = state.settings.run_mode == RunMode::Start;
            draw_round(
                (28.0, 128.0, 272.0, 250.0),
                8.0,
                if start_sel {
                    accent_rgba(accent_rgb, 0.16)
                } else {
                    rgba(35, 39, 46, 1.0)
                },
                Some(if start_sel {
                    accent
                } else {
                    rgba(255, 255, 255, 0.14)
                }),
            );
            draw_text(
                "开始菜单模式（推荐）",
                (48.0, 152.0, 232.0, 28.0),
                16.0,
                WEIGHT_SEMI_BOLD,
                rgba(255, 255, 255, 0.96),
            );
            draw_text(
                "• 单按 Win 键或开始按钮弹出\n• 单击磁贴直接打开\n• 中键单击仅选中不打开\n• 支持实时亚克力 / 液态玻璃\n• 失焦或按 Esc 自动收起",
                (48.0, 196.0, 232.0, 150.0),
                13.0,
                WEIGHT_NORMAL,
                rgba(255, 255, 255, 0.78),
            );

            let desk_sel = state.settings.run_mode == RunMode::Desktop;
            draw_round(
                (320.0, 128.0, 272.0, 250.0),
                8.0,
                if desk_sel {
                    accent_rgba(accent_rgb, 0.16)
                } else {
                    rgba(35, 39, 46, 1.0)
                },
                Some(if desk_sel {
                    accent
                } else {
                    rgba(255, 255, 255, 0.14)
                }),
            );
            draw_text(
                "桌面接管模式",
                (340.0, 152.0, 232.0, 28.0),
                16.0,
                WEIGHT_SEMI_BOLD,
                rgba(255, 255, 255, 0.96),
            );
            draw_text(
                "• 常驻系统桌面底层\n• 双击磁贴打开\n• 空白处左键拖动框选\n• 使用自定义壁纸或纯色背景\n• 不遮挡任何普通窗口",
                (340.0, 196.0, 232.0, 150.0),
                13.0,
                WEIGHT_NORMAL,
                rgba(255, 255, 255, 0.78),
            );
        }
        1 => {
            draw_text(
                "默认背景材质",
                (28.0, 104.0, 220.0, 22.0),
                13.5,
                WEIGHT_SEMI_BOLD,
                rgba(255, 255, 255, 0.9),
            );
            let is_desktop = state.settings.run_mode == RunMode::Desktop;
            for (i, eff) in BackgroundEffect::ALL.into_iter().enumerate() {
                let r = (28.0 + i as f32 * 194.0, 134.0, 176.0, 78.0);
                let active = state.settings.background_effect == eff;
                let dimmed = is_desktop && eff != BackgroundEffect::Custom;
                draw_round(
                    r,
                    6.0,
                    if active {
                        accent_rgba(accent_rgb, 0.18)
                    } else {
                        rgba(35, 39, 46, 1.0)
                    },
                    Some(if active {
                        accent
                    } else {
                        rgba(255, 255, 255, 0.14)
                    }),
                );
                draw_btn_label(
                    eff.label(),
                    r,
                    14.0,
                    WEIGHT_SEMI_BOLD,
                    rgba(255, 255, 255, if dimmed { 0.35 } else { 0.95 }),
                );
            }
            let toggles = [
                (
                    (28.0, 248.0, 564.0, 62.0),
                    "托管任务栏开始按钮（Win10 风格）",
                    "覆盖左下角开始按钮，单击呼出 Bicktop，右键保留系统 Win+X 菜单",
                    state.settings.taskbar_start_button_enabled,
                ),
                (
                    (28.0, 322.0, 564.0, 62.0),
                    "资源管理器右键菜单「添加至 Bicktop」",
                    "在文件与文件夹的右键菜单中快速固定到 Bicktop",
                    state.settings.context_menu_enabled,
                ),
            ];
            for (r, title, desc, on) in toggles {
                draw_round(
                    r,
                    6.0,
                    rgba(35, 39, 46, 1.0),
                    Some(if on {
                        accent
                    } else {
                        rgba(255, 255, 255, 0.12)
                    }),
                );
                draw_text(
                    title,
                    (r.0 + 16.0, r.1 + 11.0, 460.0, 22.0),
                    13.5,
                    WEIGHT_SEMI_BOLD,
                    rgba(255, 255, 255, 0.94),
                );
                draw_text(
                    desc,
                    (r.0 + 16.0, r.1 + 35.0, 460.0, 20.0),
                    11.5,
                    WEIGHT_NORMAL,
                    rgba(255, 255, 255, 0.62),
                );
                let pill = (r.0 + r.2 - 58.0, r.1 + 21.0, 42.0, 20.0);
                draw_round(
                    pill,
                    10.0,
                    if on { accent } else { rgba(255, 255, 255, 0.2) },
                    None,
                );
                let kx = if on { pill.0 + 32.0 } else { pill.0 + 10.0 };
                unsafe {
                    brush.SetColor(&rgba(255, 255, 255, 1.0));
                    target.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: Vector2::new(kx * s, (pill.1 + 10.0) * s),
                            radiusX: 7.0 * s,
                            radiusY: 7.0 * s,
                        },
                        &brush,
                    );
                }
            }
        }
        _ => {
            let elapsed = state.anim_start.elapsed().as_secs_f32();
            draw_step3_cards(target, &brush, text, s, accent_rgb, elapsed);
        }
    }

    // Footer
    draw_round(
        SKIP_BTN,
        4.0,
        rgba(38, 42, 49, 1.0),
        Some(rgba(255, 255, 255, 0.14)),
    );
    draw_btn_label(
        "跳过",
        SKIP_BTN,
        13.0,
        WEIGHT_NORMAL,
        rgba(255, 255, 255, 0.82),
    );
    if state.step > 0 {
        draw_round(
            BACK_BTN,
            4.0,
            rgba(46, 50, 58, 1.0),
            Some(rgba(255, 255, 255, 0.16)),
        );
        draw_btn_label(
            "上一步",
            BACK_BTN,
            13.0,
            WEIGHT_NORMAL,
            rgba(255, 255, 255, 0.92),
        );
    }
    draw_round(NEXT_BTN, 4.0, accent, None);
    let next_label = if state.step < 2 {
        "下一步"
    } else {
        "开始使用"
    };
    draw_btn_label(
        next_label,
        NEXT_BTN,
        13.0,
        WEIGHT_SEMI_BOLD,
        rgba(255, 255, 255, 1.0),
    );

    let pixels = surface.finish()?;
    blit_bgra(state.hwnd, width, height, &pixels);
    Ok(())
}
