use crate::tile_board::{GridRect, TileSize};

pub const MENU_WIDTH_DIP: f32 = 236.0;
pub const SUBMENU_WIDTH_DIP: f32 = 176.0;
pub const MENU_ROW_HEIGHT_DIP: f32 = 32.0;
pub const MENU_SEPARATOR_HEIGHT_DIP: f32 = 9.0;
pub const MENU_VERTICAL_PADDING_DIP: f32 = 6.0;
pub const MENU_HORIZONTAL_PADDING_DIP: f32 = 12.0;
pub const MENU_CHECK_COLUMN_DIP: f32 = 22.0;
pub const MENU_CORNER_RADIUS_DIP: f32 = 4.0;
/// Parent and child surfaces overlap by four DIPs so the pointer never crosses
/// a dead gap that would dismiss the child menu.
pub const SUBMENU_OVERLAP_DIP: f32 = 4.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MenuCommand {
    Open,
    RunAsAdministrator,
    OpenLocation,
    CopyPath,
    Resize(TileSize),
    SetColor(Option<u8>),
    OpenTileColorPicker,
    OpenTileIconAdjust,
    ChooseCustomIcon,
    ResetTileAppearance,
    Unpin,
    Rename,
    Properties,
    AddFileTile,
    AddFolderTile,
    OpenImportDialog,
    PinListAppToTiles,
    CreateTileFolder,
    CreateGroup,
    CompactTiles,
    ToggleImportMode,
    ToggleViewMode,
    OpenBackdropSettings,
    ResyncDesktop,
    ToggleMode,
    Exit,
    ToggleGroupCollapsed,
    RenameGroup,
    ResizeGroup(TileSize),
    CompactGroup,
    UnpinGroup,
    ToggleTileFolder,
    DissolveTileFolder,
    RemoveFromTileFolder,
    ToggleLive,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuEntry {
    Action {
        command: MenuCommand,
        label: String,
        enabled: bool,
        checked: bool,
    },
    Submenu {
        label: String,
        enabled: bool,
        children: Vec<MenuEntry>,
    },
    Separator,
}

impl MenuEntry {
    #[must_use]
    pub fn action(
        command: MenuCommand,
        label: impl Into<String>,
        enabled: bool,
        checked: bool,
    ) -> Self {
        Self::Action {
            command,
            label: label.into(),
            enabled,
            checked,
        }
    }

    #[must_use]
    pub fn submenu(label: impl Into<String>, enabled: bool, children: Vec<MenuEntry>) -> Self {
        Self::Submenu {
            label: label.into(),
            enabled,
            children,
        }
    }

    #[must_use]
    pub fn selectable(&self) -> bool {
        match self {
            Self::Action { enabled, .. } | Self::Submenu { enabled, .. } => *enabled,
            Self::Separator => false,
        }
    }
}

/// Safe triangle used by Win32-style cascading menus. While the pointer stays
/// inside the triangle from the activation point to the submenu's near edge,
/// the child menu remains open and the parent selection does not switch.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MenuSafeTriangle {
    pub apex: (f32, f32),
    pub edge_top: (f32, f32),
    pub edge_bottom: (f32, f32),
}

impl MenuSafeTriangle {
    #[must_use]
    pub fn contains(self, point: (f32, f32)) -> bool {
        let cross = |a: (f32, f32), b: (f32, f32), p: (f32, f32)| {
            (b.0 - a.0) * (p.1 - a.1) - (b.1 - a.1) * (p.0 - a.0)
        };
        let ab = cross(self.apex, self.edge_top, point);
        let bc = cross(self.edge_top, self.edge_bottom, point);
        let ca = cross(self.edge_bottom, self.apex, point);
        let epsilon = 0.01;
        (ab >= -epsilon && bc >= -epsilon && ca >= -epsilon)
            || (ab <= epsilon && bc <= epsilon && ca <= epsilon)
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct SubmenuGeometry {
    pub parent_index: usize,
    pub rect: GridRect,
    pub rows: Vec<Option<GridRect>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MenuGeometry {
    pub root: GridRect,
    pub root_rows: Vec<Option<GridRect>>,
    pub submenu: Option<SubmenuGeometry>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ActiveLevel {
    Root,
    Submenu,
}

/// Non-blocking context-menu state. Win32 commands mutate the model; geometry
/// and keyboard traversal are pure so Direct2D rendering and hit-testing stay
/// identical.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContextMenuModel {
    entries: Vec<MenuEntry>,
    active_root: Option<usize>,
    open_submenu: Option<usize>,
    active_submenu: Option<usize>,
    level: ActiveLevel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuActivation {
    Action(MenuCommand),
    SubmenuOpened,
    Unavailable,
}

impl ContextMenuModel {
    #[must_use]
    pub fn new(entries: Vec<MenuEntry>) -> Self {
        let active_root = first_selectable(&entries);
        Self {
            entries,
            active_root,
            open_submenu: None,
            active_submenu: None,
            level: ActiveLevel::Root,
        }
    }

    #[must_use]
    pub fn entries(&self) -> &[MenuEntry] {
        &self.entries
    }

    #[must_use]
    pub fn active_root(&self) -> Option<usize> {
        self.active_root
    }

    #[must_use]
    pub fn open_submenu(&self) -> Option<usize> {
        self.open_submenu
    }

    #[must_use]
    pub fn active_submenu(&self) -> Option<usize> {
        self.active_submenu
    }

    #[must_use]
    pub fn submenu_children(&self, index: usize) -> Option<&[MenuEntry]> {
        match self.entries.get(index) {
            Some(MenuEntry::Submenu { children, .. }) => Some(children),
            _ => None,
        }
    }

    pub fn move_up(&mut self) -> bool {
        self.move_vertical(-1)
    }

    pub fn move_down(&mut self) -> bool {
        self.move_vertical(1)
    }

    fn move_vertical(&mut self, delta: isize) -> bool {
        match self.level {
            ActiveLevel::Root => {
                let next = next_selectable(&self.entries, self.active_root.unwrap_or(0), delta);
                let changed = next != self.active_root || self.open_submenu.is_some();
                self.active_root = next;
                self.open_submenu = None;
                self.active_submenu = None;
                self.level = ActiveLevel::Root;
                changed
            }
            ActiveLevel::Submenu => {
                let Some(parent) = self.open_submenu else {
                    return false;
                };
                let Some(children) = self.submenu_children(parent) else {
                    return false;
                };
                let next = next_selectable(children, self.active_submenu.unwrap_or(0), delta);
                let changed = next != self.active_submenu;
                self.active_submenu = next;
                changed
            }
        }
    }

    pub fn open_active_submenu(&mut self) -> bool {
        let Some(root) = self.active_root else {
            return false;
        };
        let Some(MenuEntry::Submenu {
            enabled: true,
            children,
            ..
        }) = self.entries.get(root)
        else {
            return false;
        };
        self.open_submenu = Some(root);
        self.active_submenu = first_selectable(children);
        self.level = ActiveLevel::Submenu;
        true
    }

    pub fn close_submenu(&mut self) -> bool {
        if self.open_submenu.take().is_some() {
            self.active_submenu = None;
            self.level = ActiveLevel::Root;
            true
        } else {
            false
        }
    }

    pub fn activate(&mut self) -> MenuActivation {
        match self.level {
            ActiveLevel::Root => {
                let Some(index) = self.active_root else {
                    return MenuActivation::Unavailable;
                };
                match self.entries.get(index) {
                    Some(MenuEntry::Action {
                        command,
                        enabled: true,
                        ..
                    }) => MenuActivation::Action(*command),
                    Some(MenuEntry::Submenu { enabled: true, .. }) => {
                        self.open_active_submenu();
                        MenuActivation::SubmenuOpened
                    }
                    _ => MenuActivation::Unavailable,
                }
            }
            ActiveLevel::Submenu => {
                let Some(parent) = self.open_submenu else {
                    return MenuActivation::Unavailable;
                };
                let Some(index) = self.active_submenu else {
                    return MenuActivation::Unavailable;
                };
                let Some(children) = self.submenu_children(parent) else {
                    return MenuActivation::Unavailable;
                };
                match children.get(index) {
                    Some(MenuEntry::Action {
                        command,
                        enabled: true,
                        ..
                    }) => MenuActivation::Action(*command),
                    _ => MenuActivation::Unavailable,
                }
            }
        }
    }

    pub fn hover_root(&mut self, index: Option<usize>) -> bool {
        let index = index.filter(|candidate| {
            self.entries
                .get(*candidate)
                .is_some_and(MenuEntry::selectable)
        });
        let mut changed = index != self.active_root || self.level != ActiveLevel::Root;
        self.active_root = index;
        self.open_submenu = None;
        self.active_submenu = None;
        self.level = ActiveLevel::Root;
        if let Some(index) = index
            && matches!(self.entries.get(index), Some(MenuEntry::Submenu { .. }))
        {
            changed |= self.open_active_submenu();
        }
        changed
    }

    pub fn hover_submenu(&mut self, index: Option<usize>) -> bool {
        let Some(parent) = self.open_submenu else {
            return false;
        };
        let children = self.submenu_children(parent).unwrap_or(&[]);
        let index =
            index.filter(|candidate| children.get(*candidate).is_some_and(MenuEntry::selectable));
        let changed = index != self.active_submenu || self.level != ActiveLevel::Submenu;
        if index.is_some() {
            self.active_submenu = index;
            self.level = ActiveLevel::Submenu;
        }
        changed
    }

    #[must_use]
    pub fn geometry(
        &self,
        anchor_x: f32,
        anchor_y: f32,
        viewport_width: f32,
        viewport_height: f32,
    ) -> MenuGeometry {
        let (root, root_rows) = layout_surface(
            &self.entries,
            MENU_WIDTH_DIP,
            anchor_x,
            anchor_y,
            viewport_width,
            viewport_height,
        );
        let submenu = self.open_submenu.and_then(|parent| {
            let children = self.submenu_children(parent)?;
            let row = root_rows.get(parent).copied().flatten()?;
            let (rect, rows) =
                layout_submenu(children, root, row.y, viewport_width, viewport_height);
            Some(SubmenuGeometry {
                parent_index: parent,
                rect,
                rows,
            })
        });
        MenuGeometry {
            root,
            root_rows,
            submenu,
        }
    }
}

#[must_use]
pub fn submenu_safe_triangle(
    geometry: &MenuGeometry,
    apex: (f32, f32),
) -> Option<MenuSafeTriangle> {
    let submenu = geometry.submenu.as_ref()?;
    let opens_right = submenu.rect.x >= geometry.root.x;
    let edge_x = if opens_right {
        submenu.rect.x
    } else {
        submenu.rect.x + submenu.rect.width
    };
    Some(MenuSafeTriangle {
        apex,
        edge_top: (edge_x, submenu.rect.y),
        edge_bottom: (edge_x, submenu.rect.y + submenu.rect.height),
    })
}
fn next_selectable(entries: &[MenuEntry], current: usize, delta: isize) -> Option<usize> {
    if entries.is_empty() {
        return None;
    }
    let len = entries.len();
    let mut index = current as isize;
    for _ in 0..len {
        index = (index + delta).rem_euclid(len as isize);
        if entries[index as usize].selectable() {
            return Some(index as usize);
        }
    }
    None
}

fn first_selectable(entries: &[MenuEntry]) -> Option<usize> {
    entries.iter().position(MenuEntry::selectable)
}

fn surface_height(entries: &[MenuEntry]) -> f32 {
    MENU_VERTICAL_PADDING_DIP * 2.0
        + entries
            .iter()
            .map(|entry| match entry {
                MenuEntry::Separator => MENU_SEPARATOR_HEIGHT_DIP,
                _ => MENU_ROW_HEIGHT_DIP,
            })
            .sum::<f32>()
}

fn rows_for(entries: &[MenuEntry], left: f32, top: f32, width: f32) -> Vec<Option<GridRect>> {
    let mut y = top + MENU_VERTICAL_PADDING_DIP;
    entries
        .iter()
        .map(|entry| match entry {
            MenuEntry::Separator => {
                y += MENU_SEPARATOR_HEIGHT_DIP;
                None
            }
            _ => {
                let rect = GridRect {
                    x: left + 4.0,
                    y,
                    width: width - 8.0,
                    height: MENU_ROW_HEIGHT_DIP,
                };
                y += MENU_ROW_HEIGHT_DIP;
                Some(rect)
            }
        })
        .collect()
}

fn layout_surface(
    entries: &[MenuEntry],
    width: f32,
    anchor_x: f32,
    anchor_y: f32,
    viewport_width: f32,
    viewport_height: f32,
) -> (GridRect, Vec<Option<GridRect>>) {
    let height = surface_height(entries);
    let max_x = (viewport_width - width).max(0.0);
    let max_y = (viewport_height - height).max(0.0);
    let x = anchor_x.clamp(0.0, max_x);
    let mut y = anchor_y;
    if y + height > viewport_height {
        y = anchor_y - height;
    }
    y = y.clamp(0.0, max_y);
    let rect = GridRect {
        x,
        y,
        width,
        height,
    };
    let rows = rows_for(entries, x, y, width);
    (rect, rows)
}

fn layout_submenu(
    children: &[MenuEntry],
    root: GridRect,
    parent_row_y: f32,
    viewport_width: f32,
    viewport_height: f32,
) -> (GridRect, Vec<Option<GridRect>>) {
    let right_x = root.x + root.width - SUBMENU_OVERLAP_DIP;
    let anchor_x = if right_x + SUBMENU_WIDTH_DIP <= viewport_width {
        right_x
    } else {
        root.x - SUBMENU_WIDTH_DIP + SUBMENU_OVERLAP_DIP
    };
    layout_surface(
        children,
        SUBMENU_WIDTH_DIP,
        anchor_x,
        parent_row_y - MENU_VERTICAL_PADDING_DIP,
        viewport_width,
        viewport_height,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn menu() -> ContextMenuModel {
        ContextMenuModel::new(vec![
            MenuEntry::action(MenuCommand::Open, "Open", true, false),
            MenuEntry::Separator,
            MenuEntry::submenu(
                "Resize",
                true,
                vec![
                    MenuEntry::action(MenuCommand::Resize(TileSize::Small), "Small", true, true),
                    MenuEntry::action(MenuCommand::Resize(TileSize::Large), "Large", true, false),
                ],
            ),
            MenuEntry::action(MenuCommand::Unpin, "Unpin", false, false),
            MenuEntry::action(MenuCommand::Properties, "Properties", true, false),
        ])
    }

    #[test]
    fn initial_focus_skips_separators_and_disabled_items() {
        let mut model = menu();
        assert_eq!(model.active_root(), Some(0));
        assert_eq!(model.activate(), MenuActivation::Action(MenuCommand::Open));
        model.move_down();
        assert_eq!(model.active_root(), Some(2));
        model.move_down();
        assert_eq!(model.active_root(), Some(4));
        model.move_down();
        assert_eq!(model.active_root(), Some(0));
    }

    #[test]
    fn submenu_opens_navigates_and_executes() {
        let mut model = menu();
        model.move_down();
        assert_eq!(model.activate(), MenuActivation::SubmenuOpened);
        assert_eq!(model.open_submenu(), Some(2));
        assert_eq!(model.active_submenu(), Some(0));
        model.move_down();
        assert_eq!(model.active_submenu(), Some(1));
        assert_eq!(
            model.activate(),
            MenuActivation::Action(MenuCommand::Resize(TileSize::Large))
        );
        assert!(model.close_submenu());
        assert!(!model.close_submenu());
    }

    #[test]
    fn hover_opens_submenu_and_geometry_flips_at_viewport_edge() {
        let mut model = menu();
        assert!(model.hover_root(Some(2)));
        assert_eq!(model.open_submenu(), Some(2));
        let geometry = model.geometry(360.0, 320.0, 420.0, 360.0);
        assert!(geometry.root.x + geometry.root.width <= 420.0);
        assert!(geometry.root.y >= 0.0);
        let submenu = geometry.submenu.expect("submenu geometry");
        assert!(
            ((submenu.rect.x + submenu.rect.width) - (geometry.root.x + SUBMENU_OVERLAP_DIP)).abs()
                < 0.01
        );
        assert!(submenu.rect.x + submenu.rect.width <= 420.0);
        assert_eq!(submenu.rows.iter().filter(|row| row.is_some()).count(), 2);
    }

    #[test]
    fn disabled_action_cannot_activate() {
        let mut model = menu();
        model.hover_root(Some(3));
        assert!(model.active_root().is_none());
        assert_eq!(model.activate(), MenuActivation::Unavailable);
    }
    #[test]
    fn safe_triangle_covers_diagonal_path_and_rejects_outer_points() {
        let mut model = menu();
        assert!(model.hover_root(Some(2)));
        let geometry = model.geometry(100.0, 100.0, 800.0, 600.0);
        let triangle = submenu_safe_triangle(&geometry, (220.0, 181.0)).expect("safe triangle");
        assert!(triangle.contains((220.0, 181.0)));
        let submenu = geometry.submenu.expect("submenu");
        let edge_mid = (submenu.rect.x, submenu.rect.y + submenu.rect.height * 0.5);
        assert!(triangle.contains(edge_mid));
        assert!(!triangle.contains((100.0, 400.0)));
    }
}
