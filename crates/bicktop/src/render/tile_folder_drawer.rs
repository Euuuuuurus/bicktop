use super::*;
use bicktop_core::ExpandedTileFolderBand;

impl<'a> Painter<'a> {
    /// Renders the Win10-style expanded tile folder drawer beneath its folder
    /// tile with an upward notch, harmonized material surface, header title,
    /// collapse chevron, and interactive child tiles.
    pub(super) fn draw_expanded_tile_folder_drawer(
        &self,
        model: &RenderModel<'_>,
        grid: GridGeometry,
        drawer: &ExpandedTileFolderBand,
    ) -> Result<(), String> {
        let Some(folder) = model.tile_board.tiles.get(drawer.folder_tile_index) else {
            return Ok(());
        };
        let bounds = grid_rect_to_window(grid, drawer.drawer_rect, model.scroll);
        if bounds.bottom <= grid.grid_top || bounds.top >= grid.grid_bottom {
            return Ok(());
        }
        let radius = self.px(6.0);
        // Upward pointer notch connecting the drawer to its parent folder tile.
        let notch_x = grid.grid_left + drawer.notch_center_x * grid.scale;
        let notch_size = self.px(7.0);
        let notch_rect = rect(
            notch_x - notch_size,
            bounds.top - notch_size * 0.5,
            notch_x + notch_size,
            bounds.top + notch_size * 0.5,
        );
        self.fill_rect(notch_rect, fade(self.accent, 0.45));

        self.draw_panel_material_surface(model, bounds, radius)?;

        // SAFETY: Clip children neatly inside the animating drawer height.
        unsafe {
            self.target
                .PushAxisAlignedClip(&bounds, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }
        let header = grid_rect_to_window(grid, drawer.header_rect, model.scroll);
        let collapse = grid_rect_to_window(grid, drawer.collapse_rect, model.scroll);
        let result = (|| -> Result<(), String> {
            self.text_left(
                &drawer.title,
                TextSpec::ui(13.0, WEIGHT_SEMI_BOLD),
                TEXT_PRIMARY,
                rect(
                    header.left + self.px(10.0),
                    header.top,
                    (collapse.left - self.px(4.0)).max(header.left + self.px(20.0)),
                    header.bottom,
                ),
            )?;
            // Upward collapse chevron (▲)
            let cx = (collapse.left + collapse.right) * 0.5;
            let cy = (collapse.top + collapse.bottom) * 0.5;
            let half = self.px(4.5);
            self.line(
                cx - half,
                cy + half * 0.4,
                cx,
                cy - half * 0.4,
                TEXT_PRIMARY,
                self.px(1.5),
            );
            self.line(
                cx,
                cy - half * 0.4,
                cx + half,
                cy + half * 0.4,
                TEXT_PRIMARY,
                self.px(1.5),
            );

            if folder.folder_children.is_empty() {
                self.text_center(
                    "将磁贴拖入此处以添加",
                    SMALL,
                    TEXT_MUTED,
                    rect(bounds.left, header.bottom, bounds.right, bounds.bottom),
                )?;
            } else {
                for placement in &drawer.child_placements {
                    let Some(child) = folder.folder_children.get(placement.tile_index) else {
                        continue;
                    };
                    let child_bounds = grid_rect_to_window(grid, placement.rect, model.scroll);
                    let visual =
                        self.canvas_tile_visual(model, child, usize::MAX, child_bounds, false);
                    self.draw_canvas_tile(child, placement.tile_index, visual, 1.0)?;
                }
            }
            Ok(())
        })();
        unsafe {
            self.target.PopAxisAlignedClip();
        }
        result
    }

    /// Renders a subtle banner at the top of the canvas when Import Mode is active.
    pub(super) fn draw_import_mode_banner(&self, grid: GridGeometry) -> Result<(), String> {
        let banner_h = self.px(28.0);
        let center_x = (grid.viewport_left + grid.viewport_right) * 0.5;
        let width = self
            .px(390.0)
            .min((grid.viewport_right - grid.viewport_left - 24.0).max(160.0));
        let bounds = rect(
            center_x - width * 0.5,
            grid.grid_top + self.px(4.0),
            center_x + width * 0.5,
            grid.grid_top + self.px(4.0) + banner_h,
        );
        self.round_rect(
            bounds,
            banner_h * 0.5,
            fade(self.accent, 0.28),
            fade(self.accent, 0.85),
            self.px(1.0).max(1.0),
        );
        self.text_center(
            "固定模式已开启 · 可拖入多个文件 · 按 Win 键退出",
            SMALL_BOLD,
            TEXT_PRIMARY,
            bounds,
        )
    }
}
