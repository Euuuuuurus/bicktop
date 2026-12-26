//! Pure shell navigation, rail geometry, search-input, and power policy.

use crate::tile_board::TileSourceKind;
use crate::tile_style::{NAV_BUTTON_SIZE_DIP, NAV_RAIL_WIDTH_DIP};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ViewMode {
    #[default]
    Tiles,
    List,
}

impl ViewMode {
    pub const ALL: [Self; 2] = [Self::Tiles, Self::List];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Tiles => "磁贴视图",
            Self::List => "列表视图",
        }
    }

    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::Tiles => "tiles",
            Self::List => "list",
        }
    }
}

/// The exactly five rail actions in visual top-to-bottom order.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RailItem {
    Tiles,
    List,
    Search,
    Settings,
    Power,
}

impl RailItem {
    pub const ALL: [Self; 5] = [
        Self::Tiles,
        Self::List,
        Self::Search,
        Self::Settings,
        Self::Power,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Tiles => "磁贴视图",
            Self::List => "列表视图",
            Self::Search => "搜索",
            Self::Settings => "设置",
            Self::Power => "电源",
        }
    }

    #[must_use]
    pub const fn is_top(self) -> bool {
        matches!(self, Self::Tiles | Self::List)
    }

    #[must_use]
    pub const fn view_mode(self) -> Option<ViewMode> {
        match self {
            Self::Tiles => Some(ViewMode::Tiles),
            Self::List => Some(ViewMode::List),
            Self::Search | Self::Settings | Self::Power => None,
        }
    }
}

/// Rectangle in window DIPs relative to the main window's top-left corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RailRect {
    pub x_dip: f32,
    pub y_dip: f32,
    pub width_dip: f32,
    pub height_dip: f32,
}

/// Shared rail geometry used by rendering and hit testing.
#[must_use]
pub fn rail_item_rect(item: RailItem, window_height_dip: f32) -> RailRect {
    let height = window_height_dip.max(0.0);
    let index_in_group = match item {
        RailItem::Tiles => 0.0,
        RailItem::List => 1.0,
        RailItem::Power => 0.0,
        RailItem::Settings => 1.0,
        RailItem::Search => 2.0,
    };
    let y_dip = if item.is_top() {
        index_in_group * NAV_BUTTON_SIZE_DIP
    } else {
        (height - (index_in_group + 1.0) * NAV_BUTTON_SIZE_DIP).max(0.0)
    };
    RailRect {
        x_dip: 0.0,
        y_dip,
        width_dip: NAV_RAIL_WIDTH_DIP,
        height_dip: NAV_BUTTON_SIZE_DIP,
    }
}

/// The one-level shell opens folder targets in Windows Explorer and lets the
/// shell resolve applications/files through their normal default verb.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TileDefaultAction {
    OpenInExplorer,
    OpenWithShell,
}

#[must_use]
pub const fn default_action_for_kind(kind: TileSourceKind) -> TileDefaultAction {
    match kind {
        TileSourceKind::Folder | TileSourceKind::TileFolder => TileDefaultAction::OpenInExplorer,
        TileSourceKind::Application | TileSourceKind::File => TileDefaultAction::OpenWithShell,
    }
}

/// UTF-16 search input state. The pending high surrogate is independent from
/// rename state so focus changes cannot corrupt either field.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SearchInputState {
    query: String,
    pending_high_surrogate: Option<u16>,
}

impl SearchInputState {
    #[must_use]
    pub fn query(&self) -> &str {
        &self.query
    }

    #[must_use]
    pub const fn pending_high_surrogate(&self) -> Option<u16> {
        self.pending_high_surrogate
    }

    pub fn clear(&mut self) -> bool {
        let changed = !self.query.is_empty() || self.pending_high_surrogate.is_some();
        self.query.clear();
        self.pending_high_surrogate = None;
        changed
    }

    /// Accepts one `WM_CHAR` UTF-16 code unit.
    pub fn push_utf16(&mut self, unit: u16) -> bool {
        if (0xD800..=0xDBFF).contains(&unit) {
            self.pending_high_surrogate = Some(unit);
            return false;
        }
        if (0xDC00..=0xDFFF).contains(&unit) {
            let Some(high) = self.pending_high_surrogate.take() else {
                return false;
            };
            let scalar = 0x1_0000 + ((u32::from(high) - 0xD800) << 10) + (u32::from(unit) - 0xDC00);
            if let Some(character) = char::from_u32(scalar) {
                self.query.push(character);
                return true;
            }
            return false;
        }
        self.pending_high_surrogate = None;
        if let Some(character) = char::from_u32(u32::from(unit)) {
            self.query.push(character);
            true
        } else {
            false
        }
    }

    /// Handles Backspace, including an unpaired UTF-16 high surrogate.
    pub fn backspace(&mut self) -> bool {
        if self.pending_high_surrogate.take().is_some() {
            return true;
        }
        self.query.pop().is_some()
    }

    pub fn set_query(&mut self, query: impl Into<String>) -> bool {
        let query = query.into();
        self.pending_high_surrogate = None;
        if self.query == query {
            return false;
        }
        self.query = query;
        true
    }
}

/// Moves a selected search result with wrapping Win10-style Up/Down behavior.
#[must_use]
pub fn move_search_selection(
    selected: Option<usize>,
    result_count: usize,
    move_down: bool,
) -> Option<usize> {
    if result_count == 0 {
        return None;
    }
    let current = selected.filter(|index| *index < result_count);
    Some(if move_down {
        current.map_or(0, |index| (index + 1) % result_count)
    } else {
        current.map_or(result_count - 1, |index| {
            if index == 0 {
                result_count - 1
            } else {
                index - 1
            }
        })
    })
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PowerCommand {
    Sleep,
    Shutdown,
    Restart,
}

impl PowerCommand {
    pub const ALL: [Self; 3] = [Self::Sleep, Self::Shutdown, Self::Restart];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Sleep => "睡眠",
            Self::Shutdown => "关机",
            Self::Restart => "重启",
        }
    }

    #[must_use]
    pub const fn action_name(self) -> &'static str {
        match self {
            Self::Sleep => "sleep",
            Self::Shutdown => "shutdown",
            Self::Restart => "restart",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PowerDispatch {
    Execute(PowerCommand),
    SuppressedForTests(PowerCommand),
}

/// Separates command selection from Win32 execution so tests can verify the
/// mapping without ever suspending, shutting down, or rebooting the machine.
#[must_use]
pub fn select_power_command(command: PowerCommand, execute_enabled: bool) -> PowerDispatch {
    if execute_enabled {
        PowerDispatch::Execute(command)
    } else {
        PowerDispatch::SuppressedForTests(command)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rail_has_exactly_five_items_in_required_order() {
        assert_eq!(
            RailItem::ALL.map(RailItem::label),
            ["磁贴视图", "列表视图", "搜索", "设置", "电源"]
        );
        assert!(RailItem::Tiles.is_top());
        assert!(RailItem::List.is_top());
        assert!(!RailItem::Search.is_top());
        assert_eq!(RailItem::Tiles.view_mode(), Some(ViewMode::Tiles));
        assert_eq!(RailItem::List.view_mode(), Some(ViewMode::List));
    }

    #[test]
    fn rail_bottom_items_sit_at_the_bottom_in_visual_order() {
        let height = 720.0;
        let search = rail_item_rect(RailItem::Search, height);
        let settings = rail_item_rect(RailItem::Settings, height);
        let power = rail_item_rect(RailItem::Power, height);
        assert_eq!(search.y_dip, height - 144.0);
        assert_eq!(settings.y_dip, height - 96.0);
        assert_eq!(power.y_dip, height - 48.0);
        assert!(search.y_dip < settings.y_dip && settings.y_dip < power.y_dip);
        assert_eq!(search.width_dip, 48.0);
        assert_eq!(search.height_dip, 48.0);
    }

    #[test]
    fn power_selection_is_pure_and_never_executes_in_tests() {
        assert_eq!(
            select_power_command(PowerCommand::Sleep, false),
            PowerDispatch::SuppressedForTests(PowerCommand::Sleep)
        );
        assert_eq!(
            select_power_command(PowerCommand::Restart, true),
            PowerDispatch::Execute(PowerCommand::Restart)
        );
        assert_eq!(
            PowerCommand::ALL.map(PowerCommand::label),
            ["睡眠", "关机", "重启"]
        );
    }

    #[test]
    fn default_actions_open_only_folders_in_explorer() {
        assert_eq!(
            default_action_for_kind(TileSourceKind::Folder),
            TileDefaultAction::OpenInExplorer
        );
        assert_eq!(
            default_action_for_kind(TileSourceKind::Application),
            TileDefaultAction::OpenWithShell
        );
        assert_eq!(
            default_action_for_kind(TileSourceKind::File),
            TileDefaultAction::OpenWithShell
        );
    }

    #[test]
    fn search_input_handles_surrogate_pairs_and_backspace() {
        let mut input = SearchInputState::default();
        assert!(!input.push_utf16(0xD83D));
        assert!(input.push_utf16(0xDE00));
        assert_eq!(input.query(), "😀");
        assert!(input.backspace());
        assert_eq!(input.query(), "");
        assert!(!input.push_utf16(0xD83D));
        assert!(input.backspace());
        assert_eq!(input.pending_high_surrogate(), None);
        assert!(input.set_query("文件"));
        assert_eq!(input.query(), "文件");
    }

    #[test]
    fn search_selection_wraps_and_handles_empty_results() {
        assert_eq!(move_search_selection(None, 0, true), None);
        assert_eq!(move_search_selection(None, 3, true), Some(0));
        assert_eq!(move_search_selection(Some(2), 3, true), Some(0));
        assert_eq!(move_search_selection(Some(0), 3, false), Some(2));
        assert_eq!(move_search_selection(Some(9), 3, false), Some(2));
    }
}
