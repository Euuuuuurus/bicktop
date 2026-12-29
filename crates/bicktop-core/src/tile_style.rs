//! Shared visual, layout, typography, color, and animation constants for tiles.
//!
//! Keeping these values in one platform-independent module makes the Win10
//! reference geometry directly testable and prevents renderer, hit-testing,
//! persistence, and animation code from drifting apart.

use serde::{Deserialize, Serialize};

/// Fundamental Win10 tile grid unit in DIPs.
pub const GRID_UNIT_DIP: f32 = 48.0;
/// Gap between adjacent grid units in DIPs.
pub const GRID_GAP_DIP: f32 = 4.0;
/// Distance from one grid unit's start to the next.
pub const GRID_STRIDE_DIP: f32 = GRID_UNIT_DIP + GRID_GAP_DIP;
/// Width of one small tile: 1 unit.
pub const SMALL_TILE_DIP: f32 = 48.0;
/// Width/height of one medium tile: 2 units + gap.
pub const MEDIUM_TILE_DIP: f32 = 2.0 * GRID_UNIT_DIP + GRID_GAP_DIP;
/// Width of a wide tile: 4 units + 3 gaps.
pub const WIDE_TILE_WIDTH_DIP: f32 = 4.0 * GRID_UNIT_DIP + 3.0 * GRID_GAP_DIP;
/// Height of a wide tile: 2 units + gap.
pub const WIDE_TILE_HEIGHT_DIP: f32 = 2.0 * GRID_UNIT_DIP + GRID_GAP_DIP;
/// Width/height of a large tile: 4 units + 3 gaps.
pub const LARGE_TILE_DIP: f32 = 4.0 * GRID_UNIT_DIP + 3.0 * GRID_GAP_DIP;

/// Default number of grid units in one group (three medium tiles).
pub const DEFAULT_GROUP_UNITS: u16 = 6;
/// Number of grid units available when the wider group option is selected.
pub const WIDE_GROUP_UNITS: u16 = 8;
/// Minimum and maximum group width in grid units.
pub const GROUP_UNITS_MIN: u16 = 4;
pub const GROUP_UNITS_MAX: u16 = 12;
/// Legacy supported group widths in grid units.
pub const GROUP_UNIT_OPTIONS: [u16; 2] = [DEFAULT_GROUP_UNITS, WIDE_GROUP_UNITS];
/// Custom tile span limits in grid units.
pub const CUSTOM_TILE_MAX_COLS: u8 = 12;
pub const CUSTOM_TILE_MAX_ROWS: u8 = 6;
/// Configurable tile and group spacing limits in DIPs.
pub const DEFAULT_TILE_GAP_DIP: f32 = GRID_GAP_DIP;
pub const TILE_GAP_MIN_DIP: f32 = 0.0;
pub const TILE_GAP_MAX_DIP: f32 = 16.0;
pub const DEFAULT_GROUP_GAP_DIP: f32 = GROUP_COLUMN_GAP_DIP;
pub const GROUP_GAP_MIN_DIP: f32 = 12.0;
pub const GROUP_GAP_MAX_DIP: f32 = 64.0;
/// Tile opacity limits.
pub const DEFAULT_TILE_OPACITY: f32 = 1.0;
pub const TILE_OPACITY_MIN: f32 = 0.20;
pub const TILE_OPACITY_MAX: f32 = 1.00;
/// Hover Reveal intensity limits.
pub const DEFAULT_HOVER_REVEAL_INTENSITY: f32 = 1.0;
pub const HOVER_REVEAL_INTENSITY_MIN: f32 = 0.0;
pub const HOVER_REVEAL_INTENSITY_MAX: f32 = 1.0;
/// Default group width: six units = 308 DIP.
pub const DEFAULT_GROUP_WIDTH_DIP: f32 = 308.0;
/// Width of an eight-unit group: 412 DIP.
pub const WIDE_GROUP_WIDTH_DIP: f32 = 412.0;
/// Horizontal gap between waterfall group columns.
pub const GROUP_COLUMN_GAP_DIP: f32 = 36.0;
/// Height reserved for a group's title and controls.
pub const GROUP_HEADER_HEIGHT_DIP: f32 = 32.0;
/// Vertical gap between a group header and its first tile row.
pub const GROUP_CONTENT_GAP_DIP: f32 = 4.0;
/// Vertical gap between stacked groups in the same waterfall column.
pub const GROUP_BOTTOM_GAP_DIP: f32 = 20.0;
/// Minimum left-pane width that fits one 308 DIP group with 36 DIP margins.
pub const LEFT_PANE_MIN_WIDTH_DIP: f32 = 380.0;
/// Width of the Win10-style navigation rail inside the left pane.
pub const NAV_RAIL_WIDTH_DIP: f32 = 48.0;
/// Minimum complete left-shell width: one tile group plus the navigation rail.
pub const LEFT_PANE_SHELL_MIN_WIDTH_DIP: f32 = LEFT_PANE_MIN_WIDTH_DIP + NAV_RAIL_WIDTH_DIP;
/// Square hit target for a navigation-rail button.
pub const NAV_BUTTON_SIZE_DIP: f32 = 48.0;
/// Default side padding inside the left tile canvas.
pub const TILE_CANVAS_SIDE_PADDING_DIP: f32 = 36.0;
/// Vertical breathing room above the tile grid canvas.
pub const TILE_CANVAS_TOP_PADDING_DIP: f32 = 12.0;
/// Vertical breathing room below the tile grid canvas.
pub const TILE_CANVAS_BOTTOM_PADDING_DIP: f32 = 12.0;
/// Fixed width of a navigation flyout opened from the rail.
pub const NAV_FLYOUT_WIDTH_DIP: f32 = 244.0;
/// Inner padding of a navigation flyout.
pub const NAV_FLYOUT_PADDING_DIP: f32 = 12.0;
/// Height of an interactive row inside a navigation flyout.
pub const NAV_FLYOUT_ROW_HEIGHT_DIP: f32 = 34.0;
/// Vertical gap between navigation flyout rows.
pub const NAV_FLYOUT_ROW_GAP_DIP: f32 = 6.0;
/// Corner radius of navigation flyout surfaces.
pub const NAV_FLYOUT_RADIUS_DIP: f32 = 8.0;
/// Height of the quiet right-shell tab bar.
pub const RIGHT_TAB_BAR_HEIGHT_DIP: f32 = 36.0;
/// Height of the quiet right-shell status bar.
pub const RIGHT_STATUS_BAR_HEIGHT_DIP: f32 = 22.0;

/// Navigation rail and shell semantic colors.
pub const NAV_RAIL_RGB: [u8; 3] = [28, 28, 30];
pub const NAV_SELECTED_RGB: [u8; 3] = [0, 120, 212];
pub const NAV_HOVER_RGB: [u8; 3] = [255, 255, 255];
pub const NAV_FLYOUT_RGB: [u8; 3] = [32, 32, 34];
pub const NAV_OUTLINE_RGB: [u8; 3] = [78, 78, 82];
pub const NAV_ICON_RGB: [u8; 3] = [255, 255, 255];
pub const NAV_MUTED_RGB: [u8; 3] = [190, 190, 194];
pub const RIGHT_TAB_BAR_RGB: [u8; 3] = [18, 24, 33];
pub const RIGHT_STATUS_BAR_RGB: [u8; 3] = [14, 19, 27];

/// Default and allowed corner radii. Win10 tiles are square by default.
pub const DEFAULT_TILE_CORNER_RADIUS_DIP: f32 = 0.0;
pub const TILE_CORNER_RADIUS_MIN_DIP: f32 = 0.0;
pub const TILE_CORNER_RADIUS_MAX_DIP: f32 = 48.0;
/// Default and allowed user-visible tile scaling.
pub const DEFAULT_TILE_SCALE: f32 = 1.0;
pub const TILE_SCALE_MIN: f32 = 0.50;
pub const TILE_SCALE_MAX: f32 = 2.0;

/// Icon dimensions mandated by the reference spec.
pub const SMALL_ICON_DIP: f32 = 32.0;
pub const MEDIUM_ICON_DIP: f32 = 40.0;
pub const WIDE_ICON_DIP: f32 = 40.0;
pub const LARGE_ICON_DIP: f32 = 80.0;
pub const FOLDER_MEDIUM_ITEM_ICON_DIP: f32 = 24.0;
pub const FOLDER_LIST_ITEM_ICON_DIP: f32 = 16.0;
pub const FOLDER_LIST_ICON_INSET_DIP: f32 = 4.0;
pub const FOLDER_LIST_ROW_HEIGHT_DIP: f32 = 22.0;
pub const FOLDER_LIST_HEADER_HEIGHT_DIP: f32 = 58.0;
pub const FOLDER_LIST_SIDE_PADDING_DIP: f32 = 14.0;
pub const FOLDER_LIST_BOTTOM_PADDING_DIP: f32 = 8.0;
pub const FOLDER_LIST_NAME_INSET_DIP: f32 = 23.0;
pub const FOLDER_LIST_DETAIL_WIDTH_DIP: f32 = 54.0;

/// Typography for tile names and group headings.
pub const TILE_NAME_FONT_DIP: f32 = 12.0;
pub const TILE_NAME_INSET_DIP: f32 = 8.0;
pub const GROUP_HEADER_FONT_DIP: f32 = 14.0;
pub const GROUP_HEADER_TEXT_OPACITY: f32 = 0.70;
pub const TILE_TEXT_CONTRAST_MIN: f32 = 4.5;

/// Default tile color behavior.
#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum TileColorMode {
    #[default]
    IconDerived,
    Accent,
    ThemeGray,
}

impl TileColorMode {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::IconDerived => "图标取色",
            Self::Accent => "强调色",
            Self::ThemeGray => "主题灰",
        }
    }
}

/// Default ThemeGray overlay opacity for white on a dark background.
pub const THEME_GRAY_OVERLAY_ALPHA: f32 = 0.12;

/// Persisted eight-color palette exposed by the tile context menu.
pub const TILE_COLOR_PRESETS: [[u8; 3]; 8] = [
    [21, 72, 111],
    [22, 93, 82],
    [68, 55, 117],
    [96, 50, 102],
    [113, 64, 36],
    [42, 86, 50],
    [105, 42, 70],
    [41, 64, 88],
];
/// Number of selectable preset colors.
pub const COLOR_PRESET_COUNT: u8 = TILE_COLOR_PRESETS.len() as u8;

/// Timing and easing constants for all tile motion.
pub const SIZE_TRANSITION_MS: u32 = 240;
pub const SIZE_TRANSITION_OTHER_TILE_MS: u32 = 220;
pub const SIZE_TRANSITION_FLIP_LIMIT: usize = 60;
pub const SIZE_TRANSITION_OLD_FADE_END: f32 = 0.40;
pub const SIZE_TRANSITION_NEW_FADE_START: f32 = 0.30;
pub const SIZE_TRANSITION_NEW_SLIDE_DIP: f32 = 8.0;
pub const CONTENT_SWAP_MS: u32 = 300;
pub const FOLDER_OPEN_MS: u32 = 260;
pub const REVEAL_STAGGER_MS: u32 = 18;
pub const REVEAL_MAX_DELAY_MS: u32 = 450;
pub const REVEAL_ITEM_MS: u32 = 280;
pub const REVEAL_DISTANCE_DIP: f32 = 16.0;
pub const HOVER_REVEAL_MS: u32 = 120;
pub const HOVER_REVEAL_BORDER_DIP: f32 = 2.0;
pub const HOVER_REVEAL_RADIUS_DIP: f32 = 100.0;
pub const HOVER_REVEAL_PEAK_ALPHA: f32 = 0.35;
pub const HOVER_INTERNAL_BRIGHTNESS: f32 = 0.04;
pub const PRESS_ENTER_MS: u32 = 100;
pub const PRESS_REBOUND_MS: u32 = 160;
pub const TILE_PRESS_SCALE: f32 = 0.97;
pub const TILE_PRESS_OVERSHOOT: f32 = 0.015;
pub const PRESS_MAX_TILT_DEGREES: f32 = 4.0;
pub const LIVE_TILE_TRANSITION_MS: u32 = 380;
pub const LIVE_TILE_DWELL_MS: u32 = 6_000;
pub const LIVE_TILE_MAX_CONCURRENT: usize = 3;
pub const DRAG_START_DISTANCE_DIP: f32 = 5.0;
pub const DRAG_LONG_PRESS_MS: u32 = 300;
pub const DRAG_REORDER_MS: u32 = 180;
pub const DRAG_SETTLE_MS: u32 = 160;
pub const DRAG_AUTOSCROLL_EDGE_DIP: f32 = 40.0;
pub const FOLDER_VISIBLE_UNSUBSCRIBE_MS: u32 = 5_000;
pub const FOLDER_CHANGE_DEBOUNCE_MS: u32 = 250;
pub const SMOOTH_SCROLL_TIME_CONSTANT_MS: f32 = 90.0;
pub const SCROLLBAR_IDLE_FADE_MS: u32 = 2_000;
pub const SCROLLBAR_FADE_DURATION_MS: u32 = 280;
pub const SCROLLBAR_HOVER_WIDTH_DIP: f32 = 8.0;
pub const WHEEL_STEP_DIP: f32 = 96.0;
pub const LIVE_TILE_PLACEHOLDER_PERIOD_MS: u32 = 800;
pub const FOLDER_PREVIEW_LIMIT: usize = 500;
pub const FOLDER_ITEM_LIMIT: usize = 5_000;
pub const SETTINGS_SAVE_DEBOUNCE_MS: u32 = 300;

/// Standard transition duration in seconds for animation helpers.
pub const STANDARD_TRANSITION_SECONDS: f32 = SIZE_TRANSITION_MS as f32 / 1_000.0;

// P3.5 Win10 shell geometry, material, and motion tokens.
pub const NAV_TOP_BUTTON_GAP_DIP: f32 = 0.0;
pub const NAV_BOTTOM_INSET_DIP: f32 = 0.0;
pub const NAV_ACCENT_BAR_WIDTH_DIP: f32 = 2.0;
pub const NAV_HOVER_OVERLAY_ALPHA: f32 = 0.10;
pub const NAV_PRESS_OVERLAY_ALPHA: f32 = 0.06;
pub const NAV_MATERIAL_ALPHA: f32 = 0.90;
pub const NAV_MATERIAL_RGB: [u8; 3] = NAV_RAIL_RGB;
pub const NAV_FLYOUT_ALPHA: f32 = 0.94;
pub const NAV_RAIL_HOVER_MS: u32 = 83;
pub const NAV_RAIL_PRESS_MS: u32 = 83;
pub const NAV_VIEW_TRANSITION_MS: u32 = NAV_VIEW_ENTER_MS;
pub const NAV_VIEW_ENTER_MS: u32 = 300;
pub const NAV_VIEW_EXIT_MS: u32 = 150;
pub const NAV_VIEW_OFFSET_DIP: f32 = 150.0;
pub const NAV_PANEL_ENTER_MS: u32 = 300;
pub const NAV_PANEL_EXIT_MS: u32 = 150;
pub const NAV_PANEL_OFFSET_DIP: f32 = 150.0;
pub const NAV_PANEL_LAYOUT_MS: u32 = 167;
pub const NAV_POWER_ENTER_MS: u32 = 167;
pub const NAV_POWER_OFFSET_DIP: f32 = 24.0;
pub const NAV_SEARCH_WIDTH_DIP: f32 = 400.0;
pub const NAV_SEARCH_INPUT_HEIGHT_DIP: f32 = 40.0;
pub const NAV_SEARCH_BEST_MATCH_HEIGHT_DIP: f32 = 56.0;
pub const NAV_SEARCH_BEST_MATCH_ICON_DIP: f32 = 32.0;
pub const NAV_SEARCH_RESULT_ROW_DIP: f32 = 40.0;
pub const NAV_SEARCH_RESULT_ICON_DIP: f32 = 24.0;
pub const NAV_POWER_WIDTH_DIP: f32 = 244.0;
pub const NAV_POWER_ROW_DIP: f32 = 40.0;
pub const NAV_LIST_COLUMN_WIDTH_DIP: f32 = 280.0;
pub const NAV_LIST_GROUP_HEADER_DIP: f32 = 32.0;
pub const NAV_LIST_ROW_DIP: f32 = 40.0;
pub const NAV_LIST_ICON_DIP: f32 = 24.0;
pub const NAV_LIST_FONT_DIP: f32 = 13.0;
pub const NAV_LIST_TOOLBAR_DIP: f32 = 48.0;
pub const NAV_LIST_TOOLBAR_PADDING_DIP: f32 = 12.0;
pub const NAV_LIST_SORT_BOX_WIDTH_DIP: f32 = 224.0;
pub const NAV_LIST_SORT_BOX_HEIGHT_DIP: f32 = 32.0;
pub const NAV_LIST_SORT_ORDER_WIDTH_DIP: f32 = 40.0;
pub const NAV_LIST_LETTER_INDEX_CELL_DIP: f32 = 32.0;
pub const NAV_LIST_LETTER_INDEX_GAP_DIP: f32 = 4.0;
pub const NAV_LIST_LETTER_INDEX_MARGIN_DIP: f32 = 12.0;
pub const NAV_FOCUS_RING_DIP: f32 = 2.0;
pub const NAV_PRESSED_RGB: [u8; 3] = [255, 255, 255];
pub const NAV_FOCUS_RGB: [u8; 3] = [255, 255, 255];
pub const NAV_LIST_SURFACE_RGB: [u8; 3] = [28, 28, 30];
pub const NAV_SECTION_RGB: [u8; 3] = [40, 40, 43];

pub const SETTINGS_WINDOW_DEFAULT_WIDTH_DIP: i32 = 920;
pub const SETTINGS_WINDOW_DEFAULT_HEIGHT_DIP: i32 = 640;
pub const SETTINGS_WINDOW_MIN_WIDTH_DIP: i32 = 640;
pub const SETTINGS_WINDOW_MIN_HEIGHT_DIP: i32 = 480;
pub const SETTINGS_NAV_WIDTH_DIP: f32 = 240.0;
pub const SETTINGS_PAGE_TITLE_FONT_DIP: f32 = 28.0;
pub const SETTINGS_SWITCH_WIDTH_DIP: f32 = 44.0;
pub const SETTINGS_SWITCH_HEIGHT_DIP: f32 = 20.0;
pub const SETTINGS_COLOR_SWATCH_DIP: f32 = 48.0;
pub const SETTINGS_SURFACE_RGB: [u8; 3] = [32, 32, 34];
pub const SETTINGS_NAV_RGB: [u8; 3] = [24, 24, 26];
pub const SETTINGS_CONTENT_RGB: [u8; 3] = [32, 32, 34];

/// Win10-style accent swatches used by the appearance settings page.
pub const SETTINGS_THEME_COLOR_PRESETS: [[u8; 3]; 24] = [
    [0, 120, 212],
    [0, 99, 177],
    [0, 153, 188],
    [0, 178, 148],
    [16, 137, 62],
    [73, 130, 5],
    [135, 100, 184],
    [136, 23, 152],
    [177, 0, 133],
    [197, 15, 31],
    [202, 80, 16],
    [202, 96, 0],
    [143, 99, 0],
    [91, 95, 199],
    [0, 90, 158],
    [0, 132, 186],
    [1, 108, 147],
    [0, 143, 111],
    [54, 117, 49],
    [123, 111, 29],
    [128, 57, 139],
    [156, 49, 91],
    [164, 38, 41],
    [95, 70, 35],
];

/// Neutral-to-accent presets for the wallpaper tint layer. Arbitrary
/// `#RRGGBB` values remain supported through `settings.json` hot reload.
/// Neutral and accent choices for the solid background page.
pub const SETTINGS_BACKGROUND_COLOR_PRESETS: [[u8; 3]; 16] = [
    [0, 0, 0],
    [27, 31, 40],
    [48, 48, 48],
    [80, 80, 80],
    [112, 112, 112],
    [144, 144, 144],
    [192, 192, 192],
    [255, 255, 255],
    [0, 120, 212],
    [0, 153, 188],
    [0, 178, 148],
    [104, 33, 122],
    [197, 15, 31],
    [202, 80, 16],
    [255, 185, 0],
    [16, 137, 62],
];
pub const SETTINGS_TINT_COLOR_PRESETS: [[u8; 3]; 24] = [
    [11, 15, 20],
    [20, 24, 30],
    [32, 36, 44],
    [48, 52, 60],
    [72, 76, 84],
    [96, 100, 110],
    [0, 120, 212],
    [0, 99, 177],
    [0, 153, 188],
    [0, 178, 148],
    [16, 137, 62],
    [73, 130, 5],
    [135, 100, 184],
    [136, 23, 152],
    [177, 0, 133],
    [197, 15, 31],
    [202, 80, 16],
    [202, 96, 0],
    [91, 95, 199],
    [0, 90, 158],
    [1, 108, 147],
    [54, 117, 49],
    [123, 111, 29],
    [95, 70, 35],
];
