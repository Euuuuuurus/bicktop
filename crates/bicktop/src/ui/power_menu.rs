//! Pure geometry for the Win10-style power flyout.

use bicktop_core::{NAV_POWER_ROW_DIP, NAV_POWER_WIDTH_DIP, PowerCommand};
use windows::Win32::Foundation::RECT;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PowerMenuGeometry {
    pub panel: RECT,
    pub button: RECT,
    pub row_height: i32,
}

impl PowerMenuGeometry {
    #[must_use]
    pub fn new(panel_left: i32, window_right: i32, button: RECT, scale: f32) -> Self {
        let scale = scale.max(0.75);
        let row_height = (NAV_POWER_ROW_DIP * scale).round().max(1.0) as i32;
        let width = (NAV_POWER_WIDTH_DIP * scale).round().max(1.0) as i32;
        let panel_left = panel_left.max(0);
        let panel_right = panel_left
            .saturating_add(width)
            .min(window_right.max(panel_left))
            .max(panel_left);
        let height = row_height.saturating_mul(PowerCommand::ALL.len() as i32);
        let panel_bottom = button.top.max(0);
        let panel_top = panel_bottom.saturating_sub(height).max(0);
        Self {
            panel: RECT {
                left: panel_left,
                top: panel_top,
                right: panel_right,
                bottom: panel_bottom,
            },
            button,
            row_height,
        }
    }

    #[must_use]
    pub fn row(&self, index: usize) -> Option<RECT> {
        if index >= PowerCommand::ALL.len() {
            return None;
        }
        let top = self
            .panel
            .top
            .saturating_add(self.row_height.saturating_mul(index as i32));
        Some(RECT {
            left: self.panel.left,
            top,
            right: self.panel.right,
            bottom: top.saturating_add(self.row_height).min(self.panel.bottom),
        })
    }

    #[must_use]
    pub fn row_at(&self, x: i32, y: i32) -> Option<usize> {
        (0..PowerCommand::ALL.len()).find(|index| {
            self.row(*index)
                .is_some_and(|rect| point_in_rect(rect, x, y))
        })
    }

    #[must_use]
    pub const fn is_above_button(&self) -> bool {
        self.panel.bottom <= self.button.top
    }
}

const fn point_in_rect(rect: RECT, x: i32, y: i32) -> bool {
    x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn power_menu_is_above_the_button_and_has_three_rows() {
        let button = RECT {
            left: 0,
            top: 752,
            right: 48,
            bottom: 800,
        };
        let menu = PowerMenuGeometry::new(48, 1280, button, 1.0);
        assert!(menu.is_above_button());
        assert_eq!(menu.panel.bottom, 752);
        assert_eq!(menu.panel.right - menu.panel.left, 244);
        assert_eq!(menu.row_at(80, 640), Some(0));
        assert_eq!(menu.row_at(80, 680), Some(1));
        assert_eq!(menu.row_at(80, 720), Some(2));
        assert_eq!(menu.row_at(80, 760), None);
    }
}
