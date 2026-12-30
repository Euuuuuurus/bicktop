use std::fs;
use std::path::{Path, PathBuf};

use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FOS_ALLOWMULTISELECT, FOS_FILEMUSTEXIST, FOS_PATHMUSTEXIST, FOS_PICKFOLDERS, FileOpenDialog,
    IFileOpenDialog, SIGDN_FILESYSPATH,
};
use windows::core::w;

use super::*;

impl App {
    pub(super) fn create_empty_group(&mut self) -> bool {
        self.push_undo_snapshot();
        let mut index = self.tile_board.groups.len() + 1;
        let mut id = format!("group-{index}");
        while self.tile_board.groups.iter().any(|group| group.id == id) {
            index += 1;
            id = format!("group-{index}");
        }
        self.tile_board.groups.push(bicktop_core::TileGroup {
            id: id.clone(),
            title: format!("新建分组 {index}"),
            collapsed: false,
        });
        self.tiles_pending = true;
        let _ = self.begin_rename_group_by_id(&id);
        true
    }

    pub(super) fn resize_group_tiles(&mut self, group_id: &str, size: TileSize) -> bool {
        let size = size.normalized();
        let indices: Vec<usize> = self
            .tile_board
            .tiles
            .iter()
            .enumerate()
            .filter_map(|(i, tile)| (tile.group == group_id && tile.size != size).then_some(i))
            .collect();
        if indices.is_empty() {
            return false;
        }
        self.push_undo_snapshot();
        for index in indices {
            if let Some(tile) = self.tile_board.tiles.get_mut(index) {
                tile.size = size;
            }
        }
        self.tiles_pending = true;
        self.reset_canvas_motion_state(false, false);
        self.status_text = format!("已将本组磁贴调整为 {}", size.display_label());
        self.status_is_error = false;
        true
    }

    pub(super) fn unpin_group(&mut self, group_id: &str) -> bool {
        let has_tiles = self
            .tile_board
            .tiles
            .iter()
            .any(|tile| tile.group == group_id);
        let is_removable_group = group_id != bicktop_core::DESKTOP_GROUP_ID
            && self
                .tile_board
                .groups
                .iter()
                .any(|group| group.id == group_id);
        if !has_tiles && !is_removable_group {
            return false;
        }
        self.push_undo_snapshot();
        let group_title = self
            .tile_board
            .groups
            .iter()
            .find(|group| group.id == group_id)
            .map(|group| group.title.clone())
            .filter(|title| !title.is_empty())
            .unwrap_or_else(|| "分组".to_owned());
        self.tile_board.tiles.retain(|tile| tile.group != group_id);
        if group_id != bicktop_core::DESKTOP_GROUP_ID {
            self.tile_board.groups.retain(|group| group.id != group_id);
        }
        self.selection.retain_valid(self.tile_board.tiles.len());
        self.clear_rename();
        self.reset_canvas_motion_state(false, false);
        self.tiles_pending = true;
        self.status_text = format!("已取消固定“{group_title}”（Ctrl+Z 撤销）");
        self.status_is_error = false;
        true
    }

    pub(super) fn reset_selected_tile_appearance(&mut self, primary: Option<usize>) -> bool {
        let mut indices = self.selection.selected_indices();
        if indices.is_empty()
            && let Some(index) = primary
        {
            indices.push(index);
        }
        if indices.is_empty() {
            return false;
        }
        self.push_undo_snapshot();
        for index in indices {
            if let Some(tile) = self.tile_board.tiles.get_mut(index) {
                tile.color_override = None;
                tile.custom_color = None;
                tile.custom_icon_path = None;
                tile.title_override = None;
                tile.icon_scale_pct = None;
                tile.icon_offset_x_pct = 0;
                tile.icon_offset_y_pct = 0;
            }
        }
        self.tiles_pending = true;
        self.sync_visible_icons();
        self.status_text = "已恢复默认外观（Ctrl+Z 撤销）".to_owned();
        self.status_is_error = false;
        true
    }

    pub(super) fn choose_custom_icon_for_tile(&mut self, primary: Option<usize>) -> bool {
        let Some(index) = primary.or_else(|| self.selected_primary()) else {
            return false;
        };
        let Some(picked) = pick_paths(self.hwnd, false, true, false).into_iter().next() else {
            return false;
        };
        let Some(tile_id) = self.tile_board.tiles.get(index).map(|t| t.id.clone()) else {
            return false;
        };
        match copy_custom_icon(&picked, &tile_id) {
            Ok(dest) => {
                self.push_undo_snapshot();
                if let Some(tile) = self.tile_board.tiles.get_mut(index) {
                    tile.custom_icon_path = Some(dest.to_string_lossy().into_owned());
                }
                self.tiles_pending = true;
                self.sync_visible_icons();
                self.status_text = "已更换自定义图标（Ctrl+Z 撤销）".to_owned();
                self.status_is_error = false;
                true
            }
            Err(error) => {
                self.status_text = format!("更换图标失败：{error}");
                self.status_is_error = true;
                false
            }
        }
    }

    pub(super) fn add_tile_from_picker(&mut self, pick_folder: bool) -> bool {
        let paths = pick_paths(self.hwnd, pick_folder, false, true);
        if paths.is_empty() {
            return false;
        }
        self.push_undo_snapshot();
        self.import_dropped_paths(paths)
    }

    pub(super) fn open_tile_color_dialog(&mut self, primary: Option<usize>) {
        let mut indices = self.selection.selected_indices();
        if indices.is_empty()
            && let Some(index) = primary
        {
            indices.push(index);
        }
        if indices.is_empty() {
            return;
        }
        let backups: Vec<(String, Option<u8>, Option<bicktop_core::RgbColor>)> = indices
            .iter()
            .filter_map(|&i| {
                let t = self.tile_board.tiles.get(i)?;
                Some((t.id.clone(), t.color_override, t.custom_color))
            })
            .collect();
        let first_tile = indices.first().and_then(|&i| self.tile_board.tiles.get(i));
        let initial_choice = match first_tile {
            Some(t) if t.custom_color.is_some() => {
                crate::ui::tile_color_dialog::TileColorChoice::Custom(t.custom_color.unwrap())
            }
            Some(t) if t.color_override.is_some() => {
                crate::ui::tile_color_dialog::TileColorChoice::Preset(t.color_override.unwrap())
            }
            _ => crate::ui::tile_color_dialog::TileColorChoice::Auto,
        };
        let initial_rgb = match initial_choice {
            crate::ui::tile_color_dialog::TileColorChoice::Custom(c) => c,
            crate::ui::tile_color_dialog::TileColorChoice::Preset(idx) => {
                let p = TILE_COLOR_PRESETS[usize::from(idx).min(TILE_COLOR_PRESETS.len() - 1)];
                bicktop_core::RgbColor::new(p[0], p[1], p[2])
            }
            crate::ui::tile_color_dialog::TileColorChoice::Auto => self.settings.theme_color,
        };
        self.tile_color_session = Some(backups);
        let slots = self.settings.recent_custom_colors.clone();
        if let Err(error) =
            crate::ui::tile_color_dialog::open(self.hwnd, initial_choice, initial_rgb, slots)
        {
            self.tile_color_session = None;
            self.status_text = error;
            self.status_is_error = true;
        }
    }

    pub fn apply_tile_color_session(
        &mut self,
        choice: Option<crate::ui::tile_color_dialog::TileColorChoice>,
        commit: bool,
    ) {
        let Some(backups) = (if commit {
            self.tile_color_session.take()
        } else {
            self.tile_color_session.clone()
        }) else {
            return;
        };
        match choice {
            Some(selected) => {
                if commit {
                    self.push_undo_snapshot();
                }
                for (id, _, _) in &backups {
                    if let Some(tile) = self.tile_board.tiles.iter_mut().find(|t| t.id == *id) {
                        match selected {
                            crate::ui::tile_color_dialog::TileColorChoice::Auto => {
                                tile.color_override = None;
                                tile.custom_color = None;
                            }
                            crate::ui::tile_color_dialog::TileColorChoice::Preset(idx) => {
                                tile.color_override = Some(idx);
                                tile.custom_color = None;
                            }
                            crate::ui::tile_color_dialog::TileColorChoice::Custom(rgb) => {
                                tile.color_override = None;
                                tile.custom_color = Some(rgb);
                            }
                        }
                    }
                }
                if commit {
                    self.tiles_pending = true;
                    self.status_text = "已更新磁贴颜色（Ctrl+Z 撤销）".to_owned();
                    self.status_is_error = false;
                }
            }
            None => {
                // Cancel: restore original colors.
                let backups = self.tile_color_session.take().unwrap_or(backups);
                for (id, ovr, custom) in backups {
                    if let Some(tile) = self.tile_board.tiles.iter_mut().find(|t| t.id == id) {
                        tile.color_override = ovr;
                        tile.custom_color = custom;
                    }
                }
            }
        }
    }

    pub fn save_custom_tile_color_slot(&mut self, color: bicktop_core::RgbColor) {
        bicktop_core::push_recent_custom_color(&mut self.settings.recent_custom_colors, color);
        self.settings_pending = true;
        self.persist_settings();
    }

    pub(super) fn open_tile_icon_dialog(&mut self, primary: Option<usize>) {
        let mut indices = self.selection.selected_indices();
        if indices.is_empty()
            && let Some(index) = primary
        {
            indices.push(index);
        }
        if indices.is_empty() {
            return;
        }
        let backups: Vec<(String, Option<u16>, i8, i8)> = indices
            .iter()
            .filter_map(|&i| {
                let t = self.tile_board.tiles.get(i)?;
                Some((
                    t.id.clone(),
                    t.icon_scale_pct,
                    t.icon_offset_x_pct,
                    t.icon_offset_y_pct,
                ))
            })
            .collect();
        let first = indices.first().and_then(|&i| self.tile_board.tiles.get(i));
        let initial = crate::ui::tile_icon_dialog::TileIconAdjust {
            scale_pct: first.and_then(|t| t.icon_scale_pct).unwrap_or(100),
            offset_x_pct: first.map_or(0, |t| t.icon_offset_x_pct),
            offset_y_pct: first.map_or(0, |t| t.icon_offset_y_pct),
        };
        self.tile_icon_session = Some(backups);
        let accent_rgb = crate::render::resolved_accent_rgb(&self.settings);
        if let Err(error) = crate::ui::tile_icon_dialog::open(self.hwnd, initial, accent_rgb) {
            self.tile_icon_session = None;
            self.status_text = error;
            self.status_is_error = true;
        }
    }

    pub fn apply_tile_icon_session(
        &mut self,
        value: Option<crate::ui::tile_icon_dialog::TileIconAdjust>,
        commit: bool,
    ) {
        let Some(backups) = (if commit {
            self.tile_icon_session.take()
        } else {
            self.tile_icon_session.clone()
        }) else {
            return;
        };
        match value {
            Some(adj) => {
                if commit {
                    self.push_undo_snapshot();
                }
                for (id, _, _, _) in &backups {
                    if let Some(tile) = self.tile_board.tiles.iter_mut().find(|t| t.id == *id) {
                        tile.icon_scale_pct = (adj.scale_pct != 100).then_some(adj.scale_pct);
                        tile.icon_offset_x_pct = adj.offset_x_pct;
                        tile.icon_offset_y_pct = adj.offset_y_pct;
                    }
                }
                self.sync_visible_icons();
                if commit {
                    self.tiles_pending = true;
                    self.status_text = "已调整图标大小与位置（Ctrl+Z 撤销）".to_owned();
                    self.status_is_error = false;
                }
            }
            None => {
                let backups = self.tile_icon_session.take().unwrap_or(backups);
                for (id, scale, ox, oy) in backups {
                    if let Some(tile) = self.tile_board.tiles.iter_mut().find(|t| t.id == id) {
                        tile.icon_scale_pct = scale;
                        tile.icon_offset_x_pct = ox;
                        tile.icon_offset_y_pct = oy;
                    }
                }
                self.sync_visible_icons();
            }
        }
    }
}

fn copy_custom_icon(source: &Path, tile_id: &str) -> Result<PathBuf, String> {
    let base = crate::app::settings_path()
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| PathBuf::from("."));
    let dir = base.join("icons");
    fs::create_dir_all(&dir).map_err(|e| format!("创建图标目录失败：{e}"))?;
    let ext = source
        .extension()
        .and_then(|e| e.to_str())
        .filter(|e| !e.is_empty())
        .unwrap_or("png");
    let dest = dir.join(format!("{tile_id}.{ext}"));
    fs::copy(source, &dest).map_err(|e| format!("复制图标文件失败：{e}"))?;
    Ok(dest)
}

pub(crate) fn pick_paths(
    owner: HWND,
    folder: bool,
    image_filter: bool,
    multi_select: bool,
) -> Vec<PathBuf> {
    if cfg!(test) {
        return Vec::new();
    }
    // SAFETY: Standard Win32 IFileOpenDialog invocation on UI thread.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let Ok(dialog) =
            CoCreateInstance::<_, IFileOpenDialog>(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)
        else {
            return Vec::new();
        };
        let Ok(mut options) = dialog.GetOptions() else {
            return Vec::new();
        };
        options |= FOS_PATHMUSTEXIST | FOS_FILEMUSTEXIST;
        if folder {
            options |= FOS_PICKFOLDERS;
        }
        if multi_select {
            options |= FOS_ALLOWMULTISELECT;
        }
        if dialog.SetOptions(options).is_err() {
            return Vec::new();
        }
        if image_filter && !folder {
            let filters = [COMDLG_FILTERSPEC {
                pszName: w!("图标与图像 (*.png;*.ico;*.exe;*.jpg;*.bmp)"),
                pszSpec: w!("*.png;*.ico;*.exe;*.jpg;*.jpeg;*.bmp"),
            }];
            let _ = dialog.SetFileTypes(&filters);
        }
        if dialog.Show(Some(owner)).is_err() {
            return Vec::new();
        }
        let mut out = Vec::new();
        if let Ok(results) = dialog.GetResults() {
            let count = results.GetCount().unwrap_or(0);
            for i in 0..count {
                if let Ok(item) = results.GetItemAt(i)
                    && let Ok(pwstr) = item.GetDisplayName(SIGDN_FILESYSPATH)
                {
                    if let Ok(text) = pwstr.to_string() {
                        out.push(PathBuf::from(text));
                    }
                    CoTaskMemFree(Some(pwstr.0.cast()));
                }
            }
        } else if let Ok(item) = dialog.GetResult()
            && let Ok(pwstr) = item.GetDisplayName(SIGDN_FILESYSPATH)
        {
            if let Ok(text) = pwstr.to_string() {
                out.push(PathBuf::from(text));
            }
            CoTaskMemFree(Some(pwstr.0.cast()));
        }
        out
    }
}
