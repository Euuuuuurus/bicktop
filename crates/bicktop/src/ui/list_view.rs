//! Shared Win10 list-view geometry and hit-testing.
//!
//! The toolbar, scrollable content viewport, sort popup, alphabet index, and
//! keyboard navigation all consume this module so painting and input cannot
//! drift apart.

use bicktop_core::tile_style::{
    NAV_LIST_LETTER_INDEX_CELL_DIP, NAV_LIST_LETTER_INDEX_GAP_DIP,
    NAV_LIST_LETTER_INDEX_MARGIN_DIP, NAV_LIST_SORT_BOX_HEIGHT_DIP, NAV_LIST_SORT_BOX_WIDTH_DIP,
    NAV_LIST_SORT_ORDER_WIDTH_DIP, NAV_LIST_TOOLBAR_DIP, NAV_LIST_TOOLBAR_PADDING_DIP,
};
use bicktop_core::{
    LIST_SORT_MODES, LetterIndexItem, ListSortMode, ListViewLayout, ListViewModel,
    SpatialDirection, layout_list_view,
};

pub const LIST_SORT_LABEL_WIDTH_DIP: f32 = 64.0;
pub const LIST_SORT_GAP_DIP: f32 = 6.0;
pub const LIST_SORT_MENU_ROW_DIP: f32 = 36.0;
pub const LIST_SORT_MENU_PADDING_DIP: f32 = 4.0;
pub const LIST_LETTER_INDEX_COLUMNS: usize = 6;
pub const LIST_LETTER_INDEX_PADDING_DIP: f32 = 10.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PixelBounds {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl PixelBounds {
    #[must_use]
    pub fn width(self) -> f32 {
        (self.right - self.left).max(0.0)
    }

    #[must_use]
    pub fn height(self) -> f32 {
        (self.bottom - self.top).max(0.0)
    }

    #[must_use]
    pub fn contains(self, x: f32, y: f32) -> bool {
        x >= self.left && x < self.right && y >= self.top && y < self.bottom
    }
}

#[derive(Clone, Debug)]
pub struct ListViewGeometry {
    pub scale: f32,
    pub bounds: PixelBounds,
    pub toolbar: PixelBounds,
    pub content: PixelBounds,
    pub sort_label: PixelBounds,
    pub sort_box: PixelBounds,
    pub sort_order: PixelBounds,
    pub layout: ListViewLayout,
    pub viewport_height_dip: f32,
    pub max_scroll_dip: f32,
}

impl ListViewGeometry {
    #[must_use]
    pub fn new(bounds: PixelBounds, scale: f32, model: &ListViewModel) -> Self {
        let scale = if scale.is_finite() {
            scale.max(0.1)
        } else {
            1.0
        };
        let toolbar_height = (NAV_LIST_TOOLBAR_DIP * scale).min(bounds.height()).max(0.0);
        let toolbar = PixelBounds {
            left: bounds.left,
            top: bounds.top,
            right: bounds.right,
            bottom: bounds.top + toolbar_height,
        };
        let content = PixelBounds {
            left: bounds.left,
            top: toolbar.bottom,
            right: bounds.right,
            bottom: bounds.bottom,
        };
        let padding = NAV_LIST_TOOLBAR_PADDING_DIP * scale;
        let label_width = LIST_SORT_LABEL_WIDTH_DIP * scale;
        let label = PixelBounds {
            left: toolbar.left + padding,
            top: toolbar.top,
            right: (toolbar.left + padding + label_width).min(toolbar.right),
            bottom: toolbar.bottom,
        };
        let box_height = (NAV_LIST_SORT_BOX_HEIGHT_DIP * scale)
            .min(toolbar.height())
            .max(0.0);
        let center_y = (toolbar.top + toolbar.bottom) * 0.5;
        let max_content_right = (toolbar.right - padding).max(label.right);
        let box_left = (label.right + 4.0 * scale).min(max_content_right);
        let box_right = (box_left + NAV_LIST_SORT_BOX_WIDTH_DIP * scale).min(max_content_right);
        let sort_box = PixelBounds {
            left: box_left,
            top: center_y - box_height * 0.5,
            right: box_right.max(box_left),
            bottom: center_y + box_height * 0.5,
        };
        let order_width = (NAV_LIST_SORT_ORDER_WIDTH_DIP * scale)
            .min((max_content_right - sort_box.right).max(0.0));
        let order_left = (sort_box.right + LIST_SORT_GAP_DIP * scale)
            .min((max_content_right - order_width).max(sort_box.right));
        let sort_order = PixelBounds {
            left: order_left,
            top: sort_box.top,
            right: order_left + order_width,
            bottom: sort_box.bottom,
        };
        let viewport_width_dip = content.width() / scale;
        let viewport_height_dip = content.height() / scale;
        let layout = layout_list_view(model, viewport_width_dip);
        let max_scroll_dip = (layout.content_height_dip - viewport_height_dip).max(0.0);
        Self {
            scale,
            bounds,
            toolbar,
            content,
            sort_label: label,
            sort_box,
            sort_order,
            layout,
            viewport_height_dip,
            max_scroll_dip,
        }
    }

    #[must_use]
    pub fn entry_at(&self, x: i32, y: i32, scroll_dip: f32) -> Option<usize> {
        let (x, y) = (x as f32, y as f32);
        if !self.content.contains(x, y) {
            return None;
        }
        let x_dip = (x - self.content.left) / self.scale;
        let y_dip = (y - self.content.top) / self.scale;
        self.layout
            .entry_at(x_dip, y_dip, clean_scroll(scroll_dip, self.max_scroll_dip))
    }

    #[must_use]
    pub fn header_at(&self, x: i32, y: i32, scroll_dip: f32) -> Option<usize> {
        let (x, y) = (x as f32, y as f32);
        if !self.content.contains(x, y) {
            return None;
        }
        let x_dip = (x - self.content.left) / self.scale;
        let y_dip = (y - self.content.top) / self.scale;
        self.layout
            .header_at(x_dip, y_dip, clean_scroll(scroll_dip, self.max_scroll_dip))
    }

    #[must_use]
    #[cfg(test)]
    pub fn entry_rect(&self, tile_index: usize, scroll_dip: f32) -> Option<bicktop_core::GridRect> {
        let scroll = clean_scroll(scroll_dip, self.max_scroll_dip);
        self.layout
            .groups
            .iter()
            .flat_map(|group| group.entries.iter())
            .find(|entry| entry.tile_index == tile_index)
            .map(|entry| bicktop_core::GridRect {
                x: self.content.left + entry.rect.x * self.scale,
                y: self.content.top + (entry.rect.y - scroll) * self.scale,
                width: entry.rect.width * self.scale,
                height: entry.rect.height * self.scale,
            })
    }

    #[must_use]
    pub fn group_scroll_target(&self, group_index: usize) -> Option<f32> {
        let group = self
            .layout
            .groups
            .iter()
            .find(|group| group.group_index == group_index)?;
        Some(group.header.y.clamp(0.0, self.max_scroll_dip))
    }

    #[must_use]
    pub fn sort_menu(&self) -> SortMenuGeometry {
        let row_height = LIST_SORT_MENU_ROW_DIP * self.scale;
        let padding = LIST_SORT_MENU_PADDING_DIP * self.scale;
        let height = row_height * LIST_SORT_MODES.len() as f32 + padding * 2.0;
        let width = self.sort_box.width().max(1.0);
        let gap = 3.0 * self.scale;
        let below = self.sort_box.bottom + gap;
        let above = self.sort_box.top - gap - height;
        let top = if below + height <= self.bounds.bottom - padding {
            below
        } else {
            above.clamp(
                self.bounds.top + padding,
                (self.bounds.bottom - height - padding).max(self.bounds.top + padding),
            )
        };
        let left = self.sort_box.left.clamp(
            self.bounds.left,
            (self.bounds.right - width).max(self.bounds.left),
        );
        let panel = PixelBounds {
            left,
            top,
            right: left + width,
            bottom: top + height,
        };
        let rows = LIST_SORT_MODES
            .into_iter()
            .enumerate()
            .map(|(index, mode)| SortMenuRow {
                mode,
                bounds: PixelBounds {
                    left: panel.left + padding * 0.5,
                    top: panel.top + padding + index as f32 * row_height,
                    right: panel.right - padding * 0.5,
                    bottom: panel.top + padding + (index + 1) as f32 * row_height,
                },
            })
            .collect();
        SortMenuGeometry { panel, rows }
    }

    #[must_use]
    pub fn letter_index(&self, model: &ListViewModel) -> Option<LetterIndexGeometry> {
        if model.sort_mode != ListSortMode::NameInitial {
            return None;
        }
        let items = model.letter_index();
        let rows = items.len().div_ceil(LIST_LETTER_INDEX_COLUMNS);
        let cell = NAV_LIST_LETTER_INDEX_CELL_DIP * self.scale;
        let gap = NAV_LIST_LETTER_INDEX_GAP_DIP * self.scale;
        let margin = NAV_LIST_LETTER_INDEX_MARGIN_DIP * self.scale;
        let padding = LIST_LETTER_INDEX_PADDING_DIP * self.scale;
        let width = LIST_LETTER_INDEX_COLUMNS as f32 * cell
            + (LIST_LETTER_INDEX_COLUMNS.saturating_sub(1)) as f32 * gap
            + padding * 2.0;
        let height = rows as f32 * cell + rows.saturating_sub(1) as f32 * gap + padding * 2.0;
        let right = (self.content.right - margin).max(self.content.left + width + margin);
        let left = right - width;
        let top = self.content.top + margin;
        let bottom = (top + height).min(self.content.bottom - margin);
        let panel = PixelBounds {
            left,
            top,
            right,
            bottom,
        };
        let cells = items
            .into_iter()
            .enumerate()
            .map(|(index, item)| {
                let column = index % LIST_LETTER_INDEX_COLUMNS;
                let row = index / LIST_LETTER_INDEX_COLUMNS;
                let cell_left = panel.left + padding + column as f32 * (cell + gap);
                let cell_top = panel.top + padding + row as f32 * (cell + gap);
                LetterIndexCell {
                    item,
                    bounds: PixelBounds {
                        left: cell_left,
                        top: cell_top,
                        right: cell_left + cell,
                        bottom: cell_top + cell,
                    },
                }
            })
            .collect();
        Some(LetterIndexGeometry { panel, cells })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SortMenuRow {
    pub mode: ListSortMode,
    pub bounds: PixelBounds,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SortMenuGeometry {
    pub panel: PixelBounds,
    pub rows: Vec<SortMenuRow>,
}

impl SortMenuGeometry {
    #[must_use]
    pub fn mode_at(&self, x: i32, y: i32) -> Option<ListSortMode> {
        let (x, y) = (x as f32, y as f32);
        self.rows
            .iter()
            .find(|row| row.bounds.contains(x, y))
            .map(|row| row.mode)
    }

    #[must_use]
    pub fn contains(&self, x: i32, y: i32) -> bool {
        self.panel.contains(x as f32, y as f32)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct LetterIndexCell {
    pub item: LetterIndexItem,
    pub bounds: PixelBounds,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LetterIndexGeometry {
    pub panel: PixelBounds,
    pub cells: Vec<LetterIndexCell>,
}

impl LetterIndexGeometry {
    #[must_use]
    pub fn hit(&self, x: i32, y: i32) -> Option<&LetterIndexCell> {
        let (x, y) = (x as f32, y as f32);
        self.cells.iter().find(|cell| cell.bounds.contains(x, y))
    }

    #[must_use]
    pub fn contains(&self, x: i32, y: i32) -> bool {
        self.panel.contains(x as f32, y as f32)
    }
}

#[must_use]
pub fn clean_scroll(scroll_dip: f32, max_scroll_dip: f32) -> f32 {
    if scroll_dip.is_finite() {
        scroll_dip.clamp(0.0, max_scroll_dip.max(0.0))
    } else {
        0.0
    }
}

#[must_use]
pub fn navigation_target(
    layout: &ListViewLayout,
    current: Option<usize>,
    direction: SpatialDirection,
) -> Option<usize> {
    let entries = layout
        .groups
        .iter()
        .flat_map(|group| group.entries.iter())
        .map(|entry| (entry.tile_index, entry.rect))
        .collect::<Vec<_>>();
    let first = entries.first()?;
    let Some(current_index) = current else {
        return Some(first.0);
    };
    let Some((_, current_rect)) = entries
        .iter()
        .find(|(tile_index, _)| *tile_index == current_index)
    else {
        return Some(first.0);
    };
    let current_cx = current_rect.x + current_rect.width * 0.5;
    let current_cy = current_rect.y + current_rect.height * 0.5;
    let mut candidates = entries
        .iter()
        .filter(|(tile_index, _)| *tile_index != current_index)
        .filter_map(|(tile_index, rect)| {
            let cx = rect.x + rect.width * 0.5;
            let cy = rect.y + rect.height * 0.5;
            let dx = cx - current_cx;
            let dy = cy - current_cy;
            let same_column = (rect.x - current_rect.x).abs() < 0.5;
            let qualifies = match direction {
                SpatialDirection::Left => dx < -0.5,
                SpatialDirection::Right => dx > 0.5,
                SpatialDirection::Up => dy < -0.5,
                SpatialDirection::Down => dy > 0.5,
            };
            qualifies.then_some((*tile_index, dx, dy, same_column))
        })
        .collect::<Vec<_>>();
    if candidates.is_empty() {
        return None;
    }
    candidates.sort_by(|left, right| {
        let score = |candidate: &(usize, f32, f32, bool)| match direction {
            SpatialDirection::Up | SpatialDirection::Down => {
                let primary = if candidate.3 { 0 } else { 1 };
                (
                    primary,
                    (candidate.2.abs() * 100.0) as i32,
                    (candidate.1.abs() * 10.0) as i32,
                )
            }
            SpatialDirection::Left | SpatialDirection::Right => (
                0,
                (candidate.2.abs() * 100.0) as i32,
                (candidate.1.abs() * 10.0) as i32,
            ),
        };
        score(left)
            .cmp(&score(right))
            .then_with(|| left.0.cmp(&right.0))
    });
    candidates.first().map(|candidate| candidate.0)
}

#[must_use]
pub fn edge_target(layout: &ListViewLayout, end: bool) -> Option<usize> {
    layout
        .groups
        .iter()
        .flat_map(|group| group.entries.iter())
        .min_by(|left, right| {
            let left_key = (left.rect.y as i32, left.rect.x as i32, left.tile_index);
            let right_key = (right.rect.y as i32, right.rect.x as i32, right.tile_index);
            if end {
                right_key.cmp(&left_key)
            } else {
                left_key.cmp(&right_key)
            }
        })
        .map(|entry| entry.tile_index)
}

#[must_use]
pub fn visible_tile_indices(
    layout: &ListViewLayout,
    viewport_height_dip: f32,
    scroll_dip: f32,
    margin_dip: f32,
) -> Vec<usize> {
    let top = scroll_dip - margin_dip;
    let bottom = scroll_dip + viewport_height_dip + margin_dip;
    let mut indices = layout
        .groups
        .iter()
        .flat_map(|group| group.entries.iter())
        .filter(|entry| entry.rect.y + entry.rect.height >= top && entry.rect.y <= bottom)
        .map(|entry| entry.tile_index)
        .collect::<Vec<_>>();
    indices.sort_unstable();
    indices.dedup();
    indices
}

#[cfg(test)]
mod tests {
    use super::*;
    use bicktop_core::{Tile, TileBoard, TileSize, TileSourceKind, build_list_view_with_times};

    fn board() -> TileBoard {
        let mut board = TileBoard::default();
        for index in 0..8 {
            let mut tile = Tile::new(
                TileSourceKind::Application,
                format!(r"C:\apps\app{index}.exe"),
                TileSize::Medium,
                "desktop",
            );
            tile.title_override = Some(format!("App {index:02}"));
            board.tiles.push(tile);
        }
        board
    }

    #[test]
    fn content_starts_below_the_toolbar_and_uses_the_same_hit_rect() {
        let model = build_list_view_with_times(
            &board(),
            ListSortMode::NameInitial,
            false,
            1_800_000_000_000,
            &[],
        );
        let bounds = PixelBounds {
            left: 48.0,
            top: 0.0,
            right: 848.0,
            bottom: 720.0,
        };
        let geometry = ListViewGeometry::new(bounds, 1.0, &model);
        assert_eq!(geometry.toolbar.top, 0.0);
        assert_eq!(geometry.content.top, 48.0);
        let first = geometry.layout.groups[0].entries[0].tile_index;
        let rect = geometry.entry_rect(first, 0.0).unwrap();
        assert_eq!(
            geometry.entry_at(rect.x as i32 + 8, rect.y as i32 + 8, 0.0),
            Some(first)
        );
        assert_eq!(geometry.entry_at(100, 24, 0.0), None);
    }

    #[test]
    fn sort_menu_clamps_inside_the_window_and_hits_each_mode() {
        let model = build_list_view_with_times(
            &board(),
            ListSortMode::NameInitial,
            false,
            1_800_000_000_000,
            &[],
        );
        let geometry = ListViewGeometry::new(
            PixelBounds {
                left: 48.0,
                top: 0.0,
                right: 848.0,
                bottom: 720.0,
            },
            1.0,
            &model,
        );
        let menu = geometry.sort_menu();
        assert!(menu.panel.left >= geometry.bounds.left);
        assert!(menu.panel.bottom <= geometry.bounds.bottom);
        for row in &menu.rows {
            assert_eq!(
                menu.mode_at(
                    ((row.bounds.left + row.bounds.right) * 0.5) as i32,
                    ((row.bounds.top + row.bounds.bottom) * 0.5) as i32,
                ),
                Some(row.mode)
            );
        }
    }
}
