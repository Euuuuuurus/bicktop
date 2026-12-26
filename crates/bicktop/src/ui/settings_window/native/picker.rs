use std::time::{Duration, Instant};

use bicktop_core::{RgbColor, Settings, push_recent_custom_color};
use windows::Win32::Foundation::{HWND, LRESULT, WPARAM};

use super::super::color_picker::{
    WM_APP_PICKER_CANCEL, WM_APP_PICKER_COMMIT, WM_APP_PICKER_PREVIEW,
    close_all as close_color_picker, open as open_color_picker, unpack_color_param,
};
use super::super::layout::ColorPickerTarget;
use super::SettingsWindowState;

#[derive(Clone, Copy)]
pub(super) struct ColorPickerSession {
    pub(super) target: ColorPickerTarget,
    pub(super) original: RgbColor,
    pub(super) original_follow_system_theme: bool,
}

fn apply_color_picker_result(
    settings: &mut Settings,
    target: ColorPickerTarget,
    original: RgbColor,
    original_follow_system_theme: bool,
    commit: Option<RgbColor>,
) {
    match commit {
        Some(color) => {
            match target {
                ColorPickerTarget::Theme => {
                    settings.follow_system_theme = false;
                    settings.theme_color = color;
                }
                ColorPickerTarget::Tint => {
                    if settings.background_effect == bicktop_core::BackgroundEffect::Liquid {
                        settings.glass_tint_color = color;
                    } else {
                        settings.tint_color = color;
                    }
                }
                ColorPickerTarget::BackgroundSolid => settings.background_solid_color = color,
                ColorPickerTarget::TaskbarStart => {
                    settings.taskbar_start_color_mode = bicktop_core::TaskbarStartColorMode::Custom;
                    settings.taskbar_start_custom_color = color;
                }
            }
            push_recent_custom_color(&mut settings.recent_custom_colors, color);
        }
        None => match target {
            ColorPickerTarget::Theme => {
                settings.theme_color = original;
                settings.follow_system_theme = original_follow_system_theme;
            }
            ColorPickerTarget::Tint => {
                if settings.background_effect == bicktop_core::BackgroundEffect::Liquid {
                    settings.glass_tint_color = original;
                } else {
                    settings.tint_color = original;
                }
            }
            ColorPickerTarget::BackgroundSolid => settings.background_solid_color = original,
            ColorPickerTarget::TaskbarStart => settings.taskbar_start_custom_color = original,
        },
    }
}

impl SettingsWindowState {
    pub(super) fn open_custom_color_picker(&mut self, target: ColorPickerTarget) {
        let original = match target {
            ColorPickerTarget::Theme => self.settings.theme_color,
            ColorPickerTarget::Tint => {
                if self.settings.background_effect == bicktop_core::BackgroundEffect::Liquid {
                    self.settings.glass_tint_color
                } else {
                    self.settings.tint_color
                }
            }
            ColorPickerTarget::BackgroundSolid => self.settings.background_solid_color,
            ColorPickerTarget::TaskbarStart => self.settings.taskbar_start_custom_color,
        };
        self.color_picker = Some(ColorPickerSession {
            target,
            original,
            original_follow_system_theme: self.settings.follow_system_theme,
        });
        match open_color_picker(
            self.hwnd,
            original,
            self.settings.recent_custom_colors.clone(),
        ) {
            Ok(()) => {
                // SAFETY: Both HWNDs are live on this UI thread.
                let _ = unsafe {
                    windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow(self.hwnd, false)
                };
            }
            Err(error) => {
                self.color_picker = None;
                self.set_title(&format!("Bicktop 设置 · 无法打开取色器：{error}"));
            }
        }
    }

    fn apply_color_picker_color_for(&mut self, target: ColorPickerTarget, color: RgbColor) {
        match target {
            ColorPickerTarget::Theme => {
                self.settings.follow_system_theme = false;
                self.settings.theme_color = color;
            }
            ColorPickerTarget::Tint => {
                if self.settings.background_effect == bicktop_core::BackgroundEffect::Liquid {
                    self.settings.glass_tint_color = color;
                } else {
                    self.settings.tint_color = color;
                }
            }
            ColorPickerTarget::BackgroundSolid => self.settings.background_solid_color = color,
            ColorPickerTarget::TaskbarStart => {
                self.settings.taskbar_start_color_mode =
                    bicktop_core::TaskbarStartColorMode::Custom;
                self.settings.taskbar_start_custom_color = color;
            }
        }
    }

    fn preview_color_picker_color(&mut self, color: RgbColor) {
        let Some(session) = self.color_picker else {
            return;
        };
        self.apply_color_picker_color_for(session.target, color);
    }

    fn close_color_picker_session(&mut self, commit: Option<RgbColor>) {
        let Some(session) = self.color_picker.take() else {
            return;
        };
        apply_color_picker_result(
            &mut self.settings,
            session.target,
            session.original,
            session.original_follow_system_theme,
            commit,
        );
        // SAFETY: self.hwnd is live and this UI thread disabled it for the picker.
        unsafe {
            let _ = windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow(self.hwnd, true);
            let _ = windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow(self.hwnd);
        }
        self.update_title();
        self.save_and_notify();
    }
}

pub(super) fn handle_message(hwnd: HWND, message: u32, wparam: WPARAM) -> Option<LRESULT> {
    if !matches!(
        message,
        WM_APP_PICKER_PREVIEW | WM_APP_PICKER_COMMIT | WM_APP_PICKER_CANCEL
    ) {
        return None;
    }
    let raw = SettingsWindowState::pointer(hwnd)?;
    // SAFETY: raw is valid while this window is alive.
    let state = unsafe { &mut *raw };
    match message {
        WM_APP_PICKER_PREVIEW => {
            state.preview_color_picker_color(unpack_color_param(wparam.0));
            let now = Instant::now();
            if state
                .last_slider_emit
                .is_none_or(|last| now.duration_since(last) >= Duration::from_millis(16))
            {
                state.last_slider_emit = Some(now);
                state.save_and_notify();
            }
        }
        WM_APP_PICKER_COMMIT => {
            state.last_slider_emit = None;
            state.close_color_picker_session(Some(unpack_color_param(wparam.0)));
        }
        _ => {
            state.last_slider_emit = None;
            state.close_color_picker_session(None);
        }
    }
    // SAFETY: hwnd is live on this UI thread.
    let _ = unsafe { windows::Win32::Graphics::Gdi::InvalidateRect(Some(hwnd), None, false) };
    Some(LRESULT(0))
}

pub(super) fn close_all() {
    close_color_picker();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancel_restores_original_color_and_system_follow_state() {
        let original = RgbColor::new(0x11, 0x22, 0x33);
        let mut settings = Settings {
            follow_system_theme: false,
            theme_color: RgbColor::new(0x44, 0x55, 0x66),
            ..Settings::default()
        };
        apply_color_picker_result(
            &mut settings,
            ColorPickerTarget::Theme,
            original,
            true,
            None,
        );
        assert_eq!(settings.theme_color, original);
        assert!(settings.follow_system_theme);
    }

    #[test]
    fn commit_applies_color_and_records_one_recent_entry() {
        let original = RgbColor::new(0x11, 0x22, 0x33);
        let committed = RgbColor::new(0xaa, 0xbb, 0xcc);
        let mut settings = Settings::default();
        settings.recent_custom_colors.clear();
        apply_color_picker_result(
            &mut settings,
            ColorPickerTarget::Theme,
            original,
            false,
            Some(committed),
        );
        assert_eq!(settings.theme_color, committed);
        assert!(!settings.follow_system_theme);
        assert_eq!(
            settings.recent_custom_colors.first().copied(),
            Some(committed)
        );
    }
}
