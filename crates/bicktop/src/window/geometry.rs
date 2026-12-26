use super::*;

pub(super) fn initial_window_bounds(bottom_mode: bool) -> (i32, i32, i32, i32) {
    let screen_width = primary_screen_width();
    let screen_height = primary_screen_height();
    if bottom_mode {
        return (0, 0, screen_width, screen_height);
    }

    // SAFETY: Reading the system DPI has no pointer preconditions.
    let dpi = unsafe { GetDpiForSystem() };
    let scale = if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 };
    let width = ((1500.0 * scale).round() as i32)
        .min(screen_width - 80)
        .max(MIN_WINDOW_WIDTH);
    let height = ((900.0 * scale).round() as i32)
        .min(screen_height - 80)
        .max(MIN_WINDOW_HEIGHT);
    (
        (screen_width - width) / 2,
        (screen_height - height) / 2,
        width,
        height,
    )
}

pub(super) fn primary_screen_width() -> i32 {
    // SAFETY: Querying a fixed system metric has no pointer preconditions.
    unsafe { GetSystemMetrics(windows::Win32::UI::WindowsAndMessaging::SM_CXSCREEN) }.max(1)
}

pub(super) fn primary_screen_height() -> i32 {
    // SAFETY: Querying a fixed system metric has no pointer preconditions.
    unsafe { GetSystemMetrics(windows::Win32::UI::WindowsAndMessaging::SM_CYSCREEN) }.max(1)
}
