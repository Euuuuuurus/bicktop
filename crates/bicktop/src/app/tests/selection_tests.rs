use super::*;

fn tile_center_px(app: &App, tile_index: usize) -> (i32, i32) {
    let geometry = app.geometry();
    let layout = geometry.grid.grouped_layout(&app.tile_board);
    let placement = layout
        .placements
        .iter()
        .find(|p| p.tile_index == tile_index)
        .expect("tile placement");
    let x = (geometry.grid.grid_left
        + (placement.rect.x + placement.rect.width * 0.5) * geometry.grid.scale)
        .round() as i32;
    let y = (geometry.grid.grid_top
        + (placement.rect.y + placement.rect.height * 0.5 - app.scroll_dip) * geometry.grid.scale)
        .round() as i32;
    (x, y)
}

#[test]
fn empty_canvas_left_drag_starts_marquee_without_shift() {
    let mut app = test_app_with_board(TileBoard {
        tiles: small_tiles(6),
        ..TileBoard::default()
    });
    let geometry = app.geometry();
    let layout = geometry.grid.grouped_layout(&app.tile_board);
    assert!(layout.placements.len() >= 2);
    let ordered = bicktop_core::visual_tile_order(&layout);
    let first = layout
        .placements
        .iter()
        .find(|p| p.tile_index == ordered[0])
        .expect("first tile");
    let second = layout
        .placements
        .iter()
        .find(|p| p.tile_index == ordered[1])
        .expect("second tile");

    // Start in empty canvas space below/right of the tiles and drag back across them without Shift.
    let start_x = (geometry.grid.viewport_right.round() as i32 - 32).max(
        (geometry.grid.grid_left + (second.rect.x + second.rect.width + 60.0) * geometry.grid.scale)
            .round() as i32,
    );
    let start_y = (geometry.grid.grid_top
        + (second.rect.y + second.rect.height + 60.0) * geometry.grid.scale)
        .round() as i32;
    let end_x =
        (geometry.grid.grid_left + (first.rect.x + 8.0) * geometry.grid.scale).round() as i32;
    let end_y =
        (geometry.grid.grid_top + (first.rect.y + 8.0) * geometry.grid.scale).round() as i32;

    assert!(app.tile_at(start_x, start_y).is_none());
    assert!(app.on_lbutton_down(start_x, start_y, false, false));
    assert!(app.pending_marquee.is_some());
    assert!(app.active_marquee.is_none());

    assert!(app.on_pointer_move(end_x, end_y));
    assert!(app.active_marquee.is_some());
    assert!(app.selection.is_selected(ordered[0]));
    assert!(app.selection.is_selected(ordered[1]));

    assert!(app.on_lbutton_up(end_x, end_y));
    assert!(app.active_marquee.is_none());
    assert!(app.pending_marquee.is_none());
    assert!(app.selection.is_selected(ordered[0]));

    // Plain click (no drag) on empty space without Shift clears selection.
    assert!(app.on_lbutton_down(start_x, start_y, false, false));
    assert!(app.selection.is_empty());
    assert!(app.on_lbutton_up(start_x, start_y));
    assert!(app.selection.is_empty());
}

#[test]
fn middle_click_selects_without_launching_and_supports_ctrl_shift() {
    let mut app = test_app_with_board(TileBoard {
        tiles: small_tiles(6),
        ..TileBoard::default()
    });
    app.run_mode = RunMode::Start;
    app.settings.run_mode = RunMode::Start;

    let layout = app.geometry().grid.grouped_layout(&app.tile_board);
    let ordered = bicktop_core::visual_tile_order(&layout);
    assert_eq!(ordered.len(), 6);

    // Plain middle-click selects only the clicked tile without launching or hiding Start.
    let (x0, y0) = tile_center_px(&app, ordered[0]);
    assert!(app.on_mbutton_down(x0, y0, false, false));
    assert_eq!(app.selection.selected_indices(), vec![ordered[0]]);
    assert!(app.last_shell_launch.is_none());
    assert!(!app.start_hide_requested);
    assert!(app.start_hide_delay_elapsed_ms.is_none());

    // Ctrl + middle-click toggles free multi-select.
    let (x4, y4) = tile_center_px(&app, ordered[4]);
    assert!(app.on_mbutton_down(x4, y4, true, false));
    assert!(app.selection.is_selected(ordered[0]));
    assert!(app.selection.is_selected(ordered[4]));
    assert_eq!(app.selection.selected_indices().len(), 2);
    assert!(app.last_shell_launch.is_none());

    // Toggling the same tile again removes it.
    assert!(app.on_mbutton_down(x4, y4, true, false));
    assert!(app.selection.is_selected(ordered[0]));
    assert!(!app.selection.is_selected(ordered[4]));

    // Shift + middle-click selects continuous range in left-to-right, top-to-bottom visual order.
    let (x3, y3) = tile_center_px(&app, ordered[3]);
    assert!(app.on_mbutton_down(x0, y0, false, false));
    assert!(app.on_mbutton_down(x3, y3, false, true));
    let selected = app.selection.selected_indices();
    assert_eq!(selected.len(), 4);
    for &idx in &ordered[0..=3] {
        assert!(app.selection.is_selected(idx));
    }
    assert!(!app.selection.is_selected(ordered[4]));
    assert!(app.last_shell_launch.is_none());

    // Middle-click on empty canvas space clears selection.
    let geometry = app.geometry();
    let empty_x = geometry.grid.viewport_right.round() as i32 - 24;
    let empty_y = geometry.grid.grid_bottom.round() as i32 - 24;
    assert!(app.tile_at(empty_x, empty_y).is_none());
    assert!(app.on_mbutton_down(empty_x, empty_y, false, false));
    assert!(app.selection.is_empty());
}
