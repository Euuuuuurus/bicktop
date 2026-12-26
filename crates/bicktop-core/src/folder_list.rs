use crate::tile_board::GridRect;
use crate::tile_style::{
    FOLDER_LIST_BOTTOM_PADDING_DIP as SHARED_FOLDER_LIST_BOTTOM_PADDING_DIP,
    FOLDER_LIST_DETAIL_WIDTH_DIP as SHARED_FOLDER_LIST_DETAIL_WIDTH_DIP,
    FOLDER_LIST_HEADER_HEIGHT_DIP as SHARED_FOLDER_LIST_HEADER_HEIGHT_DIP,
    FOLDER_LIST_ICON_INSET_DIP as SHARED_FOLDER_LIST_ICON_INSET_DIP,
    FOLDER_LIST_ITEM_ICON_DIP as SHARED_FOLDER_LIST_ITEM_ICON_DIP,
    FOLDER_LIST_NAME_INSET_DIP as SHARED_FOLDER_LIST_NAME_INSET_DIP,
    FOLDER_LIST_ROW_HEIGHT_DIP as SHARED_FOLDER_LIST_ROW_HEIGHT_DIP,
    FOLDER_LIST_SIDE_PADDING_DIP as SHARED_FOLDER_LIST_SIDE_PADDING_DIP,
};
use crate::tile_ui::WHEEL_STEP_DIP;

pub const FOLDER_LIST_HEADER_DIP: f32 = SHARED_FOLDER_LIST_HEADER_HEIGHT_DIP;
pub const FOLDER_LIST_ROW_DIP: f32 = SHARED_FOLDER_LIST_ROW_HEIGHT_DIP;
pub const FOLDER_LIST_SIDE_PADDING_DIP: f32 = SHARED_FOLDER_LIST_SIDE_PADDING_DIP;
pub const FOLDER_LIST_BOTTOM_PADDING_DIP: f32 = SHARED_FOLDER_LIST_BOTTOM_PADDING_DIP;
pub const FOLDER_LIST_ICON_INSET_DIP: f32 = SHARED_FOLDER_LIST_ICON_INSET_DIP;
pub const FOLDER_LIST_ICON_DIP: f32 = SHARED_FOLDER_LIST_ITEM_ICON_DIP;
pub const FOLDER_LIST_NAME_INSET_DIP: f32 = SHARED_FOLDER_LIST_NAME_INSET_DIP;
pub const FOLDER_LIST_DETAIL_WIDTH_DIP: f32 = SHARED_FOLDER_LIST_DETAIL_WIDTH_DIP;
pub const FOLDER_LIST_SCROLLBAR_WIDTH_DIP: f32 = 3.0;
pub const FOLDER_LIST_SCROLLBAR_HIT_WIDTH_DIP: f32 = 14.0;
pub const FOLDER_LIST_SCROLLBAR_INSET_DIP: f32 = 4.0;
pub const FOLDER_LIST_SCROLLBAR_MIN_THUMB_DIP: f32 = 24.0;

/// Shared local-DIP geometry for a large folder tile's scrollable list.
/// Rendering and input consume the same row and scrollbar rectangles.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FolderListLayout {
    pub width: f32,
    pub height: f32,
    pub row_count: usize,
    pub content_top: f32,
    pub content_bottom: f32,
    pub track: GridRect,
}

impl FolderListLayout {
    #[must_use]
    pub fn new(width: f32, height: f32, row_count: usize) -> Self {
        let width = width.max(1.0);
        let height = height.max(1.0);
        let content_top = FOLDER_LIST_HEADER_DIP.min(height);
        let content_bottom = (height - FOLDER_LIST_BOTTOM_PADDING_DIP).max(content_top);
        let track_top = (content_top + 4.0).min(content_bottom);
        let track_bottom = (content_bottom - 2.0).max(track_top);
        let track_right = width - FOLDER_LIST_SIDE_PADDING_DIP;
        let track_left = (track_right - FOLDER_LIST_SCROLLBAR_WIDTH_DIP).max(0.0);
        Self {
            width,
            height,
            row_count,
            content_top,
            content_bottom,
            track: GridRect {
                x: track_left,
                y: track_top,
                width: (track_right - track_left).max(0.0),
                height: (track_bottom - track_top).max(0.0),
            },
        }
    }

    #[must_use]
    pub fn visible_row_capacity(&self) -> usize {
        (((self.content_bottom - self.content_top) / FOLDER_LIST_ROW_DIP).floor() as usize).max(1)
    }

    #[must_use]
    pub fn content_height(&self) -> f32 {
        self.row_count as f32 * FOLDER_LIST_ROW_DIP
    }

    #[must_use]
    pub fn max_scroll(&self) -> f32 {
        (self.content_height() - (self.content_bottom - self.content_top)).max(0.0)
    }

    #[must_use]
    pub fn clamp_scroll(&self, scroll_dip: f32) -> f32 {
        if scroll_dip.is_finite() {
            scroll_dip.clamp(0.0, self.max_scroll())
        } else {
            0.0
        }
    }

    #[must_use]
    pub fn row_rect(&self, row: usize, scroll_dip: f32) -> Option<GridRect> {
        if row >= self.row_count {
            return None;
        }
        let scroll = self.clamp_scroll(scroll_dip);
        Some(GridRect {
            x: FOLDER_LIST_SIDE_PADDING_DIP,
            y: self.content_top + row as f32 * FOLDER_LIST_ROW_DIP - scroll,
            width: (self.width - FOLDER_LIST_SIDE_PADDING_DIP * 2.0).max(0.0),
            height: FOLDER_LIST_ROW_DIP,
        })
    }

    #[must_use]
    pub fn name_rect(&self, row: usize, scroll_dip: f32) -> Option<GridRect> {
        let row = self.row_rect(row, scroll_dip)?;
        let left = row.x + FOLDER_LIST_NAME_INSET_DIP;
        let right = (row.x + row.width - FOLDER_LIST_DETAIL_WIDTH_DIP).max(left);
        Some(GridRect {
            x: left,
            y: row.y,
            width: right - left,
            height: row.height,
        })
    }

    #[must_use]
    pub fn icon_rect(&self, row: usize, scroll_dip: f32) -> Option<GridRect> {
        let row = self.row_rect(row, scroll_dip)?;
        Some(GridRect {
            x: row.x,
            y: row.y + FOLDER_LIST_ICON_INSET_DIP,
            width: FOLDER_LIST_ICON_DIP,
            height: FOLDER_LIST_ICON_DIP,
        })
    }

    #[must_use]
    pub fn visible_rows(&self, scroll_dip: f32) -> std::ops::Range<usize> {
        if self.row_count == 0 || self.content_bottom <= self.content_top {
            return 0..0;
        }
        let scroll = self.clamp_scroll(scroll_dip);
        let first = (scroll / FOLDER_LIST_ROW_DIP).floor() as usize;
        let capacity = self.visible_row_capacity();
        let end = (first + capacity + 1).min(self.row_count);
        first.min(self.row_count)..end
    }

    #[must_use]
    pub fn row_at(&self, x: f32, y: f32, scroll_dip: f32) -> Option<usize> {
        if x < 0.0 || x >= self.width || y < self.content_top || y >= self.content_bottom {
            return None;
        }
        let local_y = y - self.content_top + self.clamp_scroll(scroll_dip);
        let row = (local_y / FOLDER_LIST_ROW_DIP).floor() as usize;
        (row < self.row_count).then_some(row)
    }

    #[must_use]
    pub fn scrollbar_hit(&self, x: f32, y: f32) -> bool {
        x >= self.track.x - (FOLDER_LIST_SCROLLBAR_HIT_WIDTH_DIP - self.track.width)
            && x <= self.track.x + self.track.width + FOLDER_LIST_SCROLLBAR_INSET_DIP
            && y >= self.track.y
            && y <= self.track.y + self.track.height
    }

    #[must_use]
    pub fn thumb_rect(&self, scroll_dip: f32) -> Option<GridRect> {
        if self.row_count == 0 || self.track.height <= 0.0 {
            return None;
        }
        let content_height = self.content_height().max(FOLDER_LIST_ROW_DIP);
        let visible = (self.content_bottom - self.content_top).max(FOLDER_LIST_ROW_DIP);
        let fraction = (visible / content_height).clamp(0.0, 1.0);
        let height = (self.track.height * fraction)
            .max(FOLDER_LIST_SCROLLBAR_MIN_THUMB_DIP.min(self.track.height));
        let travel = (self.track.height - height).max(0.0);
        let maximum = self.max_scroll().max(0.001);
        let offset = travel * (self.clamp_scroll(scroll_dip) / maximum).clamp(0.0, 1.0);
        Some(GridRect {
            x: self.track.x,
            y: self.track.y + offset,
            width: self.track.width,
            height,
        })
    }

    /// Convert a pointer Y on the scrollbar track into the corresponding list
    /// scroll offset, keeping the grabbed thumb at the same relative position.
    #[must_use]
    pub fn scroll_from_thumb_y(&self, pointer_y: f32, grab_offset: f32) -> f32 {
        let Some(thumb) = self.thumb_rect(0.0) else {
            return 0.0;
        };
        let travel = (self.track.height - thumb.height).max(0.0);
        if travel <= 0.0 {
            return 0.0;
        }
        let top = (pointer_y - grab_offset).clamp(self.track.y, self.track.y + travel);
        let ratio = (top - self.track.y) / travel;
        self.clamp_scroll(ratio * self.max_scroll())
    }

    /// One wheel notch over a list scrolls in 96-DIP increments, matching the
    /// rest of the tile canvas while staying inside the list until its edge.
    #[must_use]
    pub fn apply_wheel(&self, scroll_dip: f32, wheel_delta: i32) -> (f32, i32) {
        if wheel_delta == 0 || self.row_count == 0 {
            return (self.clamp_scroll(scroll_dip), wheel_delta);
        }
        let before = self.clamp_scroll(scroll_dip);
        let requested = before - wheel_delta as f32 / 120.0 * WHEEL_STEP_DIP;
        let after = self.clamp_scroll(requested);
        let blocked = (after - before).abs() < 0.001 && (after - requested).abs() > 0.001;
        let residual = if blocked { wheel_delta } else { 0 };
        (after, residual)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_tile_geometry_matches_shared_rows() {
        let layout = FolderListLayout::new(204.0, 204.0, 20);
        assert_eq!(layout.visible_row_capacity(), 6);
        assert_eq!(layout.content_top, 58.0);
        assert_eq!(layout.content_bottom, 196.0);
        assert_eq!(layout.max_scroll(), 440.0 - 138.0);
        let row = layout.row_rect(3, 0.0).expect("row");
        assert_eq!(row.x, 14.0);
        assert_eq!(row.y, 58.0 + 66.0);
        assert_eq!(row.height, 22.0);
        let icon = layout.icon_rect(3, 0.0).expect("icon");
        assert_eq!(icon.x, 14.0);
        assert_eq!(icon.y, row.y + 4.0);
        let name = layout.name_rect(3, 0.0).expect("name");
        assert_eq!(name.x, 37.0);
    }

    #[test]
    fn hit_testing_accounts_for_list_scroll() {
        let layout = FolderListLayout::new(204.0, 204.0, 20);
        assert_eq!(layout.row_at(40.0, 70.0, 0.0), Some(0));
        assert_eq!(layout.row_at(40.0, 70.0, 48.0), Some(2));
        assert_eq!(layout.row_at(40.0, 40.0, 48.0), None);
        assert_eq!(layout.row_at(204.0, 70.0, 48.0), None);
        assert_eq!(layout.visible_rows(0.0), 0..7);
        assert_eq!(layout.visible_rows(240.0), 10..17);
    }

    #[test]
    fn wheel_scroll_stays_in_list_and_returns_edge_delta() {
        let layout = FolderListLayout::new(204.0, 204.0, 20);
        let (after, residual) = layout.apply_wheel(0.0, 120);
        assert_eq!(after, 0.0);
        assert_eq!(residual, 120);
        let (after, residual) = layout.apply_wheel(0.0, -120);
        assert_eq!(after, 96.0);
        assert_eq!(residual, 0);
        let (after, residual) = layout.apply_wheel(layout.max_scroll(), -120);
        assert_eq!(after, layout.max_scroll());
        assert_eq!(residual, -120);
    }

    #[test]
    fn scrollbar_thumb_moves_proportionally_and_can_map_pointer() {
        let layout = FolderListLayout::new(204.0, 204.0, 500);
        let top = layout.thumb_rect(0.0).expect("thumb");
        let bottom = layout.thumb_rect(layout.max_scroll()).expect("thumb");
        assert_eq!(top.height, 24.0);
        assert_eq!(layout.track.x, 187.0);
        assert_eq!(layout.track.y, 62.0);
        assert_eq!(layout.track.height, 132.0);
        assert!(bottom.y > top.y);
        assert!((bottom.y + bottom.height - layout.track.y - layout.track.height).abs() < 0.01);
        assert!(layout.scrollbar_hit(layout.track.x + 1.0, layout.track.y + 10.0));
        assert_eq!(layout.scroll_from_thumb_y(top.y, 2.0), 0.0);
        let end = layout.scroll_from_thumb_y(bottom.y, 0.0);
        assert!((end - layout.max_scroll()).abs() < 0.01);
    }
}
