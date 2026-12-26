//! Win10-style left rail geometry shared by painting, hit-testing and tests.

use bicktop_core::{NAV_RAIL_WIDTH_DIP, RailItem, rail_item_rect};
use windows::Win32::Foundation::RECT;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RailLayout {
    pub bounds: RECT,
    buttons: [RECT; 5],
}

impl RailLayout {
    #[must_use]
    pub fn compute(width: i32, height: i32, scale: f32) -> Self {
        let scale = scale.max(0.75);
        let width = width.max(1);
        let height = height.max(1);
        let rail_width = ((NAV_RAIL_WIDTH_DIP * scale).round().max(1.0) as i32).min(width);
        let bounds = RECT {
            left: 0,
            top: 0,
            right: rail_width,
            bottom: height,
        };
        let mut buttons = [RECT::default(); 5];
        for (slot, item) in buttons.iter_mut().zip(RailItem::ALL) {
            let rect = rail_item_rect(item, height as f32 / scale);
            let left = (rect.x_dip * scale).round() as i32;
            let top = (rect.y_dip * scale).round() as i32;
            let right = ((rect.x_dip + rect.width_dip) * scale).round() as i32;
            let bottom = ((rect.y_dip + rect.height_dip) * scale).round() as i32;
            *slot = RECT {
                left: left.clamp(0, width),
                top: top.clamp(0, height),
                right: right.clamp(left.clamp(0, width), rail_width),
                bottom: bottom.clamp(top.clamp(0, height), height),
            };
        }
        Self { bounds, buttons }
    }

    #[must_use]
    pub fn item_rect(&self, item: RailItem) -> RECT {
        self.buttons[item_index(item)]
    }

    #[must_use]
    pub fn item_at(&self, x: i32, y: i32) -> Option<RailItem> {
        RailItem::ALL
            .into_iter()
            .find(|item| point_in_rect(self.item_rect(*item), x, y))
    }

    #[must_use]
    pub const fn contains(&self, x: i32, y: i32) -> bool {
        point_in_rect(self.bounds, x, y)
    }
}

#[must_use]
pub fn accent_bar(bounds: RECT, scale: f32) -> RECT {
    let bar_width = (2.0 * scale).round().max(1.0) as i32;
    let vertical_inset = (7.0 * scale).round() as i32;
    RECT {
        left: bounds.left,
        top: bounds.top.saturating_add(vertical_inset),
        right: bounds.left.saturating_add(bar_width),
        bottom: bounds.bottom.saturating_sub(vertical_inset),
    }
}

const fn item_index(item: RailItem) -> usize {
    match item {
        RailItem::Tiles => 0,
        RailItem::List => 1,
        RailItem::Search => 2,
        RailItem::Settings => 3,
        RailItem::Power => 4,
    }
}

const fn point_in_rect(rect: RECT, x: i32, y: i32) -> bool {
    x >= rect.left && x < rect.right && y >= rect.top && y < rect.bottom
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rail_has_exact_five_buttons_in_win10_order() {
        let layout = RailLayout::compute(1280, 800, 1.0);
        assert_eq!(layout.bounds.right, 48);
        assert_eq!(layout.item_at(24, 24), Some(RailItem::Tiles));
        assert_eq!(layout.item_at(24, 72), Some(RailItem::List));
        assert_eq!(layout.item_at(24, 656), Some(RailItem::Search));
        assert_eq!(layout.item_at(24, 704), Some(RailItem::Settings));
        assert_eq!(layout.item_at(24, 752), Some(RailItem::Power));
        for item in RailItem::ALL {
            let rect = layout.item_rect(item);
            assert_eq!(rect.right - rect.left, 48);
            assert_eq!(rect.bottom - rect.top, 48);
        }
    }
}
