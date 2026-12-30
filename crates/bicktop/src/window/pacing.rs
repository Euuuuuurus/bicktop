use std::cell::Cell;
use std::sync::OnceLock;
use std::time::Instant;

use bicktop_core::AnimationRefreshMode;
use windows::Win32::Foundation::{HANDLE, HWND};
use windows::core::PCWSTR;

use crate::app::{AnimationKind, App};
use crate::presenter::Presenter;

use super::{MAX_TIMER_INTERVAL_MS, MIN_TIMER_INTERVAL_MS, SPARSE_RESCHEDULE_SLACK};

/// Returns the DXGI frame-latency waitable object when hardware VSync pacing
/// should drive the message loop. Always returns `None` when idle, hidden, or
/// tracing frames so hidden popups never block on a non-signaling swap chain.
pub(super) fn waitable_vsync_handle(app: &App) -> Option<HANDLE> {
    if !app.needs_continuous_frames() || crate::render::frame_trace_enabled() {
        return None;
    }
    if !app.bottom_mode
        && app.run_mode == bicktop_core::RunMode::Start
        && !crate::start_mode::is_visible()
    {
        return None;
    }
    if app.bottom_mode {
        app.desktop.frame_latency_waitable_object()
    } else {
        app.window_presenter
            .as_ref()
            .and_then(Presenter::frame_latency_waitable_object)
    }
}

/// Queries the active display refresh rate for `hwnd`'s monitor (defaults to 60 Hz).
pub(super) fn current_display_refresh_hz(hwnd: HWND) -> u32 {
    use windows::Win32::Graphics::Gdi::{
        DEVMODEW, ENUM_CURRENT_SETTINGS, EnumDisplaySettingsW, GetMonitorInfoW,
        MONITOR_DEFAULTTONEAREST, MONITORINFOEXW, MonitorFromWindow,
    };
    let mut device_name: Option<PCWSTR> = None;
    let mut mon_info = MONITORINFOEXW::default();
    mon_info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    if !hwnd.0.is_null() {
        // SAFETY: Valid HWND and initialized MONITORINFOEXW.
        let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
        if !monitor.0.is_null()
            && unsafe { GetMonitorInfoW(monitor, (&mut mon_info as *mut MONITORINFOEXW).cast()) }
                .as_bool()
        {
            device_name = Some(PCWSTR(mon_info.szDevice.as_ptr()));
        }
    }
    let mut mode = DEVMODEW {
        dmSize: std::mem::size_of::<DEVMODEW>() as u16,
        ..DEVMODEW::default()
    };
    // SAFETY: `mode.dmSize` is set and `device_name` stays valid during the call.
    let ok = unsafe {
        EnumDisplaySettingsW(
            device_name.unwrap_or(PCWSTR::null()),
            ENUM_CURRENT_SETTINGS,
            &mut mode,
        )
    }
    .as_bool();
    if ok && mode.dmDisplayFrequency >= 24 {
        mode.dmDisplayFrequency
    } else {
        60
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum GpuTier {
    Discrete,
    Integrated,
    Software,
}

impl GpuTier {
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::Discrete => "独立显卡",
            Self::Integrated => "集成显卡",
            Self::Software => "软件渲染",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct AdaptedPacing {
    pub monitor_hz: u32,
    pub target_fps: u32,
    pub fallback_timer_ms: u32,
    pub liquid_live_poll_ms: u32,
    pub liquid_motion_capture_ms: u64,
    pub liquid_scroll_capture_ms: u64,
    pub liquid_fast_spectral: bool,
    pub gpu_tier: GpuTier,
    pub on_battery: bool,
    pub battery_saver: bool,
}

pub(crate) fn detect_gpu_tier() -> GpuTier {
    static TIER: OnceLock<GpuTier> = OnceLock::new();
    *TIER.get_or_init(|| {
        use windows::Win32::Graphics::Dxgi::{
            CreateDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1,
        };
        let Ok(factory) = (unsafe { CreateDXGIFactory1::<IDXGIFactory1>() }) else {
            return GpuTier::Integrated;
        };
        let Ok(adapter) = (unsafe { factory.EnumAdapters1(0) }) else {
            return GpuTier::Integrated;
        };
        let Ok(desc) = (unsafe { adapter.GetDesc1() }) else {
            return GpuTier::Integrated;
        };
        if (desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32) != 0 {
            GpuTier::Software
        } else if desc.DedicatedVideoMemory >= 1024 * 1024 * 1024 {
            GpuTier::Discrete
        } else {
            GpuTier::Integrated
        }
    })
}

pub(crate) fn query_power_state() -> (bool, bool) {
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    let mut status = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut status) }.is_err() {
        return (false, false);
    }
    let on_battery = status.ACLineStatus == 0;
    let battery_saver = (status.SystemStatusFlag & 1) != 0;
    (on_battery, battery_saver)
}

pub(crate) fn resolve_adaptation(
    monitor_hz: u32,
    gpu_tier: GpuTier,
    on_battery: bool,
    battery_saver: bool,
    mode: AnimationRefreshMode,
) -> AdaptedPacing {
    let monitor_hz = monitor_hz.clamp(30, 500);
    let target_fps = match mode {
        AnimationRefreshMode::Native => monitor_hz,
        AnimationRefreshMode::Hz120 => monitor_hz.min(120),
        AnimationRefreshMode::Hz60 => monitor_hz.min(60),
        AnimationRefreshMode::Auto => {
            if battery_saver || gpu_tier == GpuTier::Software {
                monitor_hz.min(60)
            } else if on_battery && gpu_tier == GpuTier::Integrated {
                monitor_hz.min(90)
            } else {
                monitor_hz
            }
        }
    };
    let fallback_timer_ms = ((1000.0 / target_fps.max(30) as f32).floor() as u32).clamp(4, 33);
    let liquid_live_poll_ms = if gpu_tier == GpuTier::Software || battery_saver {
        66
    } else if gpu_tier == GpuTier::Integrated || on_battery {
        40
    } else {
        ((1000.0 / target_fps.max(30) as f32).ceil() as u32).max(24)
    };
    let liquid_motion_capture_ms = if gpu_tier == GpuTier::Discrete && !on_battery && !battery_saver
    {
        120
    } else {
        250
    };
    let liquid_scroll_capture_ms = 250;
    let liquid_fast_spectral = gpu_tier != GpuTier::Discrete || battery_saver;
    AdaptedPacing {
        monitor_hz,
        target_fps,
        fallback_timer_ms,
        liquid_live_poll_ms,
        liquid_motion_capture_ms,
        liquid_scroll_capture_ms,
        liquid_fast_spectral,
        gpu_tier,
        on_battery,
        battery_saver,
    }
}

pub(crate) fn current_adaptation(hwnd: HWND, mode: AnimationRefreshMode) -> AdaptedPacing {
    let monitor_hz = current_display_refresh_hz(hwnd);
    let gpu_tier = detect_gpu_tier();
    let (on_battery, battery_saver) = query_power_state();
    resolve_adaptation(monitor_hz, gpu_tier, on_battery, battery_saver, mode)
}

pub(crate) fn adaptation_summary_text(hwnd: HWND, mode: AnimationRefreshMode) -> String {
    let a = current_adaptation(hwnd, mode);
    let power = if a.battery_saver {
        "省电模式"
    } else if a.on_battery {
        "电池供电"
    } else {
        "插电"
    };
    format!(
        "当前适配：{} Hz · {} · {} · 目标 {} FPS",
        a.monitor_hz,
        a.gpu_tier.label(),
        power,
        a.target_fps,
    )
}

thread_local! {
    static HIGH_RES_TIMER_ACTIVE: Cell<bool> = const { Cell::new(false) };
}

pub(super) fn set_high_res_timer(active: bool) {
    if HIGH_RES_TIMER_ACTIVE.get() == active {
        return;
    }
    // SAFETY: timeBeginPeriod/timeEndPeriod are paired strictly via HIGH_RES_TIMER_ACTIVE.
    unsafe {
        if active {
            let _ = windows::Win32::Media::timeBeginPeriod(1);
        } else {
            let _ = windows::Win32::Media::timeEndPeriod(1);
        }
    }
    HIGH_RES_TIMER_ACTIVE.set(active);
}

pub(super) fn e2e_observe_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os("BICKTOP_E2E_OBSERVE").is_some())
}

pub(super) fn clamp_timer_interval_ms(delay_ms: u32) -> u32 {
    delay_ms.clamp(MIN_TIMER_INTERVAL_MS, MAX_TIMER_INTERVAL_MS)
}

pub(super) fn should_reschedule_sparse(current: Option<Instant>, candidate: Instant) -> bool {
    current.is_none_or(|current| {
        let difference = if current >= candidate {
            current.duration_since(candidate)
        } else {
            candidate.duration_since(current)
        };
        difference > SPARSE_RESCHEDULE_SLACK
    })
}

pub(super) fn update_diagnostic_title(hwnd: HWND, app: &App) {
    if !e2e_observe_enabled() {
        return;
    }
    let visible = usize::from(
        app.run_mode == bicktop_core::RunMode::Start && crate::start_mode::is_visible(),
    );
    let hook = usize::from(
        app.run_mode == bicktop_core::RunMode::Start && crate::start_mode::hook_installed(),
    );
    let animation = match app.animation_kind {
        AnimationKind::None => "none",
        AnimationKind::Startup => "startup",
        AnimationKind::Navigation => "navigation",
        AnimationKind::StartOpen => "start-open",
        AnimationKind::StartClose => "start-close",
    };
    let selected = app
        .selected_primary()
        .map_or(-1, |index| i32::try_from(index).unwrap_or(i32::MAX));
    let geometry = app.geometry();
    let (tile_x, tile_y) = geometry
        .grid
        .grouped_layout(&app.tile_board)
        .placements
        .first()
        .map_or((-1, -1), |placement| {
            (
                (geometry.grid.grid_left
                    + (placement.rect.x + placement.rect.width * 0.5) * geometry.grid.scale)
                    .round() as i32,
                (geometry.grid.grid_top
                    + (placement.rect.y + placement.rect.height * 0.5) * geometry.grid.scale)
                    .round() as i32,
            )
        });
    let observed_status = format!(" | status={}", app.status_text.replace(['\r', '\n'], " "));
    let presenter = app
        .window_presenter
        .as_ref()
        .map_or("pending", |presenter| presenter.strategy().label());
    let title = format!(
        "Bicktop | mode={} | start_visible={} | winhook={} | presenter={} | animation={} | elapsed={} | duration={} | selected={} | tile_x={} | tile_y={} | status_empty={} | search={}{}",
        app.run_mode.slug(),
        visible,
        hook,
        presenter,
        animation,
        app.animation_elapsed_ms,
        app.animation_duration_ms,
        selected,
        tile_x,
        tile_y,
        usize::from(app.status_text.is_empty()),
        app.search_input.query(),
        observed_status,
    );
    let wide: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
    // SAFETY: wide is a live NUL-terminated UTF-16 string and hwnd is live.
    let _ = unsafe {
        windows::Win32::UI::WindowsAndMessaging::SetWindowTextW(hwnd, PCWSTR(wide.as_ptr()))
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_adaptation_across_monitors_gpus_and_power() {
        let d_300_ac = resolve_adaptation(
            300,
            GpuTier::Discrete,
            false,
            false,
            AnimationRefreshMode::Auto,
        );
        assert_eq!(d_300_ac.target_fps, 300);
        assert!(!d_300_ac.liquid_fast_spectral);
        assert_eq!(d_300_ac.liquid_motion_capture_ms, 120);
        assert_eq!(d_300_ac.liquid_live_poll_ms, 24);
        assert_eq!(d_300_ac.fallback_timer_ms, 4);

        let igpu_bat = resolve_adaptation(
            144,
            GpuTier::Integrated,
            true,
            false,
            AnimationRefreshMode::Auto,
        );
        assert_eq!(igpu_bat.target_fps, 90);
        assert!(igpu_bat.liquid_fast_spectral);
        assert_eq!(igpu_bat.liquid_motion_capture_ms, 250);
        assert_eq!(igpu_bat.liquid_live_poll_ms, 40);

        let sw = resolve_adaptation(
            120,
            GpuTier::Software,
            false,
            false,
            AnimationRefreshMode::Auto,
        );
        assert_eq!(sw.target_fps, 60);
        assert_eq!(sw.liquid_live_poll_ms, 66);
        assert!(sw.liquid_fast_spectral);

        let saver = resolve_adaptation(
            300,
            GpuTier::Discrete,
            true,
            true,
            AnimationRefreshMode::Auto,
        );
        assert_eq!(saver.target_fps, 60);
        assert_eq!(saver.liquid_live_poll_ms, 66);
        assert!(saver.liquid_fast_spectral);

        assert_eq!(
            resolve_adaptation(
                60,
                GpuTier::Discrete,
                false,
                false,
                AnimationRefreshMode::Hz120
            )
            .target_fps,
            60
        );
        assert_eq!(
            resolve_adaptation(
                300,
                GpuTier::Discrete,
                false,
                false,
                AnimationRefreshMode::Hz120
            )
            .target_fps,
            120
        );
        assert_eq!(
            resolve_adaptation(
                144,
                GpuTier::Discrete,
                false,
                false,
                AnimationRefreshMode::Hz60
            )
            .target_fps,
            60
        );
        assert_eq!(
            resolve_adaptation(
                300,
                GpuTier::Software,
                true,
                true,
                AnimationRefreshMode::Native
            )
            .target_fps,
            300
        );
    }
}
