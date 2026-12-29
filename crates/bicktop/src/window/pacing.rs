use std::cell::Cell;
use std::time::Instant;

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
