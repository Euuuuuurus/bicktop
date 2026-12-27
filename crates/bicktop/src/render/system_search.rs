//! Win10-styled, Bicktop-themed two-pane system search renderer.

use super::*;
use crate::ui::system_search_layout::{
    FRect, SysSearchLayout, SysSearchRowKind, compute_system_search_layout,
};
use bicktop_core::{
    SysSearchAction, SysSearchCategory, SysSearchItem, SysSearchKind, available_actions,
    format_file_size, format_relative_time_zh,
};

fn d2d_rect(r: FRect) -> D2D_RECT_F {
    rect(r.left, r.top, r.right, r.bottom)
}

impl<'a> Painter<'a> {
    pub(super) fn draw_system_search_panel(
        &self,
        model: &RenderModel<'_>,
        bounds: D2D_RECT_F,
    ) -> Result<(), String> {
        let radius = self.px(NAV_FLYOUT_RADIUS_DIP);
        self.draw_menu_shadow(bounds, radius, self.scale);
        self.draw_panel_material_surface(model, bounds, radius)?;

        let results = model.sys_search_results.as_ref();
        let selected_item = results.item_at(model.sys_search_selected);
        let is_pinned = selected_item.is_some_and(|it| {
            model
                .tile_board
                .tiles
                .iter()
                .any(|t| t.target.eq_ignore_ascii_case(&it.target))
        });
        let win_bounds = windows::Win32::Foundation::RECT {
            left: bounds.left.round() as i32,
            top: bounds.top.round() as i32,
            right: bounds.right.round() as i32,
            bottom: bounds.bottom.round() as i32,
        };
        let layout =
            compute_system_search_layout(win_bounds, self.scale, results, selected_item, is_pinned);

        self.draw_sys_search_input(model, &layout)?;
        self.draw_sys_search_categories(model, &layout)?;
        self.draw_sys_search_list(model, &layout)?;
        if let (Some(preview), Some(item)) = (layout.preview_pane, selected_item) {
            self.draw_sys_search_preview(model, &layout, preview, item, is_pinned)?;
        }
        if model.sys_search_menu_open
            && let Some(item) = selected_item
        {
            let actions = available_actions(item, is_pinned);
            if !actions.is_empty() {
                self.draw_sys_search_action_menu(model, &layout, &actions)?;
            }
        }
        Ok(())
    }

    fn draw_sys_search_input(
        &self,
        model: &RenderModel<'_>,
        layout: &SysSearchLayout,
    ) -> Result<(), String> {
        let b = d2d_rect(layout.input);
        let effect = if model.settings.run_mode == bicktop_core::RunMode::Desktop {
            bicktop_core::BackgroundEffect::Custom
        } else {
            model.settings.background_effect
        };
        let (rad, fill) = match effect {
            bicktop_core::BackgroundEffect::Liquid => {
                (self.px(8.0), fade(color(255, 255, 255), 0.14))
            }
            bicktop_core::BackgroundEffect::Acrylic => (
                self.px(model.settings.panel_radius_dip.min(6.0)),
                fade(color(16, 18, 24), 0.58),
            ),
            bicktop_core::BackgroundEffect::Custom => {
                let rgb = model.settings.background_solid_color.channels();
                (self.px(3.0), fade(color(rgb[0], rgb[1], rgb[2]), 0.90))
            }
        };
        self.round_rect(b, rad, fill, fade(self.accent, 0.85), self.px(1.5).max(1.0));

        // Magnifying glass icon
        let ix = b.left + self.px(18.0);
        let iy = (b.top + b.bottom) * 0.5 - self.px(1.0);
        self.ellipse_outline(
            ix,
            iy,
            self.px(5.0),
            self.px(5.0),
            self.accent,
            self.px(1.6).max(1.0),
        );
        self.line(
            ix + self.px(3.6),
            iy + self.px(3.6),
            ix + self.px(8.0),
            iy + self.px(8.0),
            self.accent,
            self.px(1.7).max(1.0),
        );

        let right_pad = if layout.clear_query_btn.is_some() {
            38.0
        } else {
            12.0
        };
        let tb = rect(
            b.left + self.px(36.0),
            b.top,
            b.right - self.px(right_pad),
            b.bottom,
        );
        if model.search_query.is_empty() && model.ime_composition.is_empty() {
            self.text_left("搜索应用、设置、文档、照片和 Web", BODY, NAV_MUTED, tb)?;
        } else {
            let text = format!("{}{}|", model.search_query, model.ime_composition);
            self.text_left(&text, BODY, TEXT_PRIMARY, tb)?;
            if !model.ime_composition.is_empty() {
                let uy = tb.bottom - self.px(6.0);
                let uw = (text.chars().count() as f32 * 11.0).min(tb.right - tb.left);
                self.line(
                    tb.left,
                    uy,
                    tb.left + self.px(uw),
                    uy,
                    self.accent,
                    self.px(1.5).max(1.0),
                );
            }
        }
        if let Some(clr) = layout.clear_query_btn {
            let cr = d2d_rect(clr);
            let cx = (cr.left + cr.right) * 0.5;
            let cy = (cr.top + cr.bottom) * 0.5;
            let d = self.px(4.5);
            let col = if model.sys_search_hover_clear_query {
                TEXT_PRIMARY
            } else {
                NAV_MUTED
            };
            self.line(cx - d, cy - d, cx + d, cy + d, col, self.px(1.4).max(1.0));
            self.line(cx + d, cy - d, cx - d, cy + d, col, self.px(1.4).max(1.0));
        }
        Ok(())
    }

    fn draw_sys_search_categories(
        &self,
        model: &RenderModel<'_>,
        layout: &SysSearchLayout,
    ) -> Result<(), String> {
        let active: SysSearchCategory = model.sys_search_results.category;
        for &(cat, cr) in &layout.categories {
            let selected = cat == active;
            let hovered = model.sys_search_hover_category == Some(cat);
            let r = d2d_rect(cr);
            let fill = if selected {
                self.accent
            } else if hovered {
                fade(TEXT_PRIMARY, 0.14)
            } else {
                fade(TEXT_PRIMARY, 0.06)
            };
            let outline = if selected {
                fade(self.accent, 0.0)
            } else {
                fade(TEXT_PRIMARY, 0.12)
            };
            self.round_rect(r, self.px(4.0), fill, outline, self.px(1.0).max(1.0));
            let text_col = if selected {
                color(255, 255, 255)
            } else {
                TEXT_PRIMARY
            };
            self.text_center(cat.label(), SMALL_BOLD, text_col, r)?;
        }
        Ok(())
    }

    fn draw_sys_search_list(
        &self,
        model: &RenderModel<'_>,
        layout: &SysSearchLayout,
    ) -> Result<(), String> {
        let vp = d2d_rect(layout.list_viewport);
        let now_ms = crate::app::unix_time_ms();
        unsafe {
            self.target
                .PushAxisAlignedClip(&vp, D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }
        let mut res = Ok(());
        for (row_idx, row) in layout.rows.iter().enumerate() {
            let rb = layout.row_bounds_px(row, model.sys_search_scroll_dip);
            if rb.bottom <= vp.top || rb.top >= vp.bottom {
                continue;
            }
            let r = d2d_rect(rb);
            match &row.kind {
                SysSearchRowKind::Header(label) => {
                    res = self.text_left(
                        label,
                        SMALL_BOLD,
                        TEXT_PRIMARY,
                        rect(
                            r.left + self.px(4.0),
                            r.top,
                            r.right - self.px(60.0),
                            r.bottom,
                        ),
                    );
                }
                SysSearchRowKind::Empty(msg) => {
                    res = self.text_center(msg, BODY, NAV_MUTED, r);
                }
                SysSearchRowKind::BestMatch
                | SysSearchRowKind::Entry
                | SysSearchRowKind::Recent { .. } => {
                    let Some(item) = &row.item else {
                        continue;
                    };
                    let selected = model.sys_search_selected == row.flat_index;
                    let hovered = model.sys_search_hovered_row == Some(row_idx);
                    if selected || hovered {
                        let fill = if selected {
                            fade(TEXT_PRIMARY, 0.14)
                        } else {
                            fade(TEXT_PRIMARY, 0.07)
                        };
                        self.round_rect(r, self.px(4.0), fill, fade(TEXT_PRIMARY, 0.0), 0.0);
                    }
                    if selected {
                        self.fill_rect(
                            rect(
                                r.left + self.px(1.0),
                                r.top + self.px(10.0),
                                r.left + self.px(3.5),
                                r.bottom - self.px(10.0),
                            ),
                            self.accent,
                        );
                    }
                    let icon_dip = if matches!(row.kind, SysSearchRowKind::BestMatch) {
                        32.0
                    } else {
                        24.0
                    };
                    let side = self.px(icon_dip);
                    let icon_rect = rect(
                        r.left + self.px(12.0),
                        (r.top + r.bottom - side) * 0.5,
                        r.left + self.px(12.0) + side,
                        (r.top + r.bottom + side) * 0.5,
                    );
                    self.draw_sys_item_icon(model, item, icon_rect, icon_dip);

                    let right_reserve = if matches!(row.kind, SysSearchRowKind::Recent { .. }) {
                        if hovered { 34.0 } else { 78.0 }
                    } else {
                        10.0
                    };
                    let text_left = icon_rect.right + self.px(10.0);
                    let text_right = (r.right - self.px(right_reserve)).max(text_left + 10.0);
                    let mid = (r.top + r.bottom) * 0.5;
                    let title_style = if matches!(row.kind, SysSearchRowKind::BestMatch) {
                        BODY_BOLD
                    } else {
                        BODY
                    };
                    res = self
                        .text_left(
                            &item.title,
                            title_style,
                            TEXT_PRIMARY,
                            rect(
                                text_left,
                                r.top + self.px(4.0),
                                text_right,
                                mid + self.px(2.0),
                            ),
                        )
                        .and_then(|()| {
                            self.text_left(
                                &item.subtitle,
                                SMALL,
                                NAV_MUTED,
                                rect(
                                    text_left,
                                    mid - self.px(1.0),
                                    text_right,
                                    r.bottom - self.px(4.0),
                                ),
                            )
                        });
                    if let SysSearchRowKind::Recent { timestamp_ms } = row.kind {
                        if hovered {
                            let del = d2d_rect(layout.recent_delete_btn_px(rb));
                            let cx = (del.left + del.right) * 0.5;
                            let cy = (del.top + del.bottom) * 0.5;
                            let d = self.px(4.0);
                            self.line(
                                cx - d,
                                cy - d,
                                cx + d,
                                cy + d,
                                NAV_MUTED,
                                self.px(1.3).max(1.0),
                            );
                            self.line(
                                cx + d,
                                cy - d,
                                cx - d,
                                cy + d,
                                NAV_MUTED,
                                self.px(1.3).max(1.0),
                            );
                        } else {
                            let rel = format_relative_time_zh(timestamp_ms, now_ms);
                            let _ = self.text_right(
                                &rel,
                                SMALL,
                                NAV_MUTED,
                                rect(text_right, r.top, r.right - self.px(8.0), r.bottom),
                            );
                        }
                    }
                }
            }
            if res.is_err() {
                break;
            }
        }
        unsafe {
            self.target.PopAxisAlignedClip();
        }
        res?;
        if let Some(clr) = layout.clear_history_btn {
            let col = if model.sys_search_hover_clear_history {
                TEXT_PRIMARY
            } else {
                self.accent
            };
            self.text_right("清空", SMALL, col, d2d_rect(clr))?;
        }
        // Scrollbar
        let max_scroll = layout.max_scroll_dip();
        if max_scroll > 0.5 {
            let tr = rect(
                vp.right - self.px(3.0),
                vp.top + self.px(4.0),
                vp.right,
                vp.bottom - self.px(4.0),
            );
            let th = (tr.bottom - tr.top).max(1.0);
            let vh_dip = vp.bottom - vp.top;
            let ratio =
                (vh_dip / (layout.content_height_dip * self.scale).max(1.0)).clamp(0.08, 1.0);
            let thumb_h = (th * ratio).max(self.px(24.0)).min(th);
            let prog = (model.sys_search_scroll_dip / max_scroll).clamp(0.0, 1.0);
            let ty = tr.top + (th - thumb_h) * prog;
            self.round_rect(
                rect(tr.left, ty, tr.right, ty + thumb_h),
                self.px(1.5),
                fade(TEXT_PRIMARY, 0.35),
                fade(TEXT_PRIMARY, 0.0),
                0.0,
            );
        }
        Ok(())
    }

    fn draw_sys_search_preview(
        &self,
        model: &RenderModel<'_>,
        layout: &SysSearchLayout,
        preview: FRect,
        item: &SysSearchItem,
        is_pinned: bool,
    ) -> Result<(), String> {
        let p = d2d_rect(preview);
        self.round_rect(
            p,
            self.px(6.0),
            fade(TEXT_PRIMARY, 0.05),
            fade(TEXT_PRIMARY, 0.10),
            self.px(1.0).max(1.0),
        );
        let pad = self.px(16.0);
        let text_r = p.right - pad;
        self.text_left(
            &item.title,
            QUIET_HEADING,
            TEXT_PRIMARY,
            rect(
                p.left + pad,
                p.top + self.px(14.0),
                text_r,
                p.top + self.px(40.0),
            ),
        )?;
        self.text_left(
            item.kind.type_label(),
            SMALL,
            NAV_MUTED,
            rect(
                p.left + pad,
                p.top + self.px(40.0),
                text_r,
                p.top + self.px(58.0),
            ),
        )?;

        // Icon hero card
        let hero = rect(
            p.left + pad,
            p.top + self.px(70.0),
            text_r,
            p.top + self.px(174.0),
        );
        self.round_rect(
            hero,
            self.px(6.0),
            fade(TEXT_PRIMARY, 0.06),
            fade(TEXT_PRIMARY, 0.08),
            self.px(1.0).max(1.0),
        );
        let side = self.px(64.0);
        let cx = (hero.left + hero.right) * 0.5;
        let cy = (hero.top + hero.bottom) * 0.5;
        self.draw_sys_item_icon(
            model,
            item,
            rect(
                cx - side * 0.5,
                cy - side * 0.5,
                cx + side * 0.5,
                cy + side * 0.5,
            ),
            64.0,
        );

        // Action buttons
        if let Some(ob) = layout.open_btn {
            let r = d2d_rect(ob);
            let fill = if model.sys_search_hover_open {
                fade(self.accent, 0.88)
            } else {
                self.accent
            };
            self.round_rect(r, self.px(4.0), fill, fade(self.accent, 0.0), 0.0);
            let label = if item.kind == SysSearchKind::Calculator {
                "复制结果"
            } else {
                "打开"
            };
            self.text_center(label, BODY_BOLD, color(255, 255, 255), r)?;
        }
        if let Some(opb) = layout.options_btn {
            let r = d2d_rect(opb);
            let fill = if model.sys_search_hover_options || model.sys_search_menu_open {
                fade(TEXT_PRIMARY, 0.16)
            } else {
                fade(TEXT_PRIMARY, 0.09)
            };
            self.round_rect(
                r,
                self.px(4.0),
                fill,
                fade(TEXT_PRIMARY, 0.16),
                self.px(1.0).max(1.0),
            );
            self.text_center("选项 ▾", BODY, TEXT_PRIMARY, r)?;
        }

        // Metadata details
        let mut dy = p.top + self.px(238.0);
        if let Some(loc) = &item.file_location {
            self.text_left(
                "位置",
                SMALL_BOLD,
                NAV_MUTED,
                rect(p.left + pad, dy, text_r, dy + self.px(18.0)),
            )?;
            dy += self.px(18.0);
            self.text_left(
                loc,
                SMALL,
                TEXT_PRIMARY,
                rect(p.left + pad, dy, text_r, dy + self.px(34.0)),
            )?;
            dy += self.px(36.0);
        }
        if let Some(bytes) = item.size_bytes {
            self.text_left(
                &format!("大小：{}", format_file_size(bytes)),
                SMALL,
                NAV_MUTED,
                rect(p.left + pad, dy, text_r, dy + self.px(20.0)),
            )?;
            dy += self.px(20.0);
        }
        if item.modified_ms > 0 {
            let rel = format_relative_time_zh(item.modified_ms, crate::app::unix_time_ms());
            self.text_left(
                &format!("修改时间：{rel}"),
                SMALL,
                NAV_MUTED,
                rect(p.left + pad, dy, text_r, dy + self.px(20.0)),
            )?;
            dy += self.px(20.0);
        }
        if is_pinned {
            self.text_left(
                "已固定到 Bicktop 开始屏幕",
                SMALL,
                self.accent,
                rect(p.left + pad, dy + self.px(6.0), text_r, dy + self.px(26.0)),
            )?;
        }
        Ok(())
    }

    fn draw_sys_search_action_menu(
        &self,
        model: &RenderModel<'_>,
        layout: &SysSearchLayout,
        actions: &[SysSearchAction],
    ) -> Result<(), String> {
        let (menu_rect, rows) = layout.action_menu_bounds(actions, model.sys_search_menu_anchor);
        let mr = d2d_rect(menu_rect);
        self.draw_menu_shadow(mr, self.px(6.0), self.scale);
        self.round_rect(
            mr,
            self.px(6.0),
            color(32, 34, 40),
            fade(TEXT_PRIMARY, 0.16),
            self.px(1.0).max(1.0),
        );
        for (idx, (action, rr)) in rows.into_iter().enumerate() {
            let r = d2d_rect(rr);
            if model.sys_search_menu_hovered == Some(idx) {
                self.round_rect(
                    r,
                    self.px(4.0),
                    fade(TEXT_PRIMARY, 0.12),
                    fade(TEXT_PRIMARY, 0.0),
                    0.0,
                );
            }
            let glyph = match action {
                SysSearchAction::Open => "↗",
                SysSearchAction::RunAsAdmin => "⛨",
                SysSearchAction::OpenFileLocation => "📁",
                SysSearchAction::PinToStart | SysSearchAction::UnpinFromStart => "📌",
                SysSearchAction::PinToTaskbar => "▤",
                SysSearchAction::AppSettings => "⚙",
                SysSearchAction::RateAndReview => "☆",
                SysSearchAction::Share => "⤴",
                SysSearchAction::CopyPath => "⧉",
                SysSearchAction::Uninstall => "🗑",
            };
            self.text_center(
                glyph,
                SMALL,
                NAV_MUTED,
                rect(
                    r.left + self.px(4.0),
                    r.top,
                    r.left + self.px(28.0),
                    r.bottom,
                ),
            )?;
            self.text_left(
                action.label(),
                BODY,
                TEXT_PRIMARY,
                rect(
                    r.left + self.px(32.0),
                    r.top,
                    r.right - self.px(8.0),
                    r.bottom,
                ),
            )?;
        }
        Ok(())
    }

    fn draw_sys_item_icon(
        &self,
        model: &RenderModel<'_>,
        item: &SysSearchItem,
        bounds: D2D_RECT_F,
        display_dip: f32,
    ) {
        let icon_kind = match item.kind {
            SysSearchKind::DesktopApp | SysSearchKind::UwpApp => TileSourceKind::Application,
            SysSearchKind::Folder => TileSourceKind::Folder,
            _ => TileSourceKind::File,
        };
        if matches!(
            item.kind,
            SysSearchKind::DesktopApp
                | SysSearchKind::UwpApp
                | SysSearchKind::Document
                | SysSearchKind::Folder
                | SysSearchKind::Photo
        ) && let Some(img) = visible_icon(
            model.icons,
            &item.target,
            icon_kind,
            display_dip,
            self.scale,
        ) {
            let _ = self.draw_icon_bitmap(img, bounds);
            return;
        }
        // Clean themed glyph fallback for Web, Store, Settings, Calculator, or pending icons.
        let (glyph, tint) = match item.kind {
            SysSearchKind::WebSearch => ("⌕", self.accent),
            SysSearchKind::StoreSearch => ("⊞", color(40, 150, 240)),
            SysSearchKind::SystemSetting | SysSearchKind::BicktopSetting => ("⚙", NAV_MUTED),
            SysSearchKind::Calculator => ("=", self.accent),
            SysSearchKind::Folder => ("📁", color(238, 190, 82)),
            SysSearchKind::Photo => ("🖼", color(110, 190, 255)),
            _ => ("▣", self.accent),
        };
        self.round_rect(
            bounds,
            self.px(5.0),
            fade(tint, 0.16),
            fade(tint, 0.25),
            self.px(1.0).max(1.0),
        );
        let _ = self.text_center(glyph, QUIET_HEADING, tint, bounds);
    }
}
