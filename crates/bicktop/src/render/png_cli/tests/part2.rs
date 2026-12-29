use super::*;

pub(super) fn is_uniform(readback: &offscreen::PngReadback) -> bool {
    readback.pixels.get(..4).is_none_or(|first| {
        readback
            .pixels
            .as_chunks::<4>()
            .0
            .iter()
            .all(|pixel| pixel == first)
    })
}

#[test]
fn p3_scroll_scenario_covers_expansion_and_idle_fade() {
    let at_start = sample_model(PngScenario::TilesScroll, 0.0, 1280, 720);
    assert_eq!(at_start.scroll, 0.0);
    assert_eq!(at_start.canvas_scrollbar_opacity, 1.0);
    assert!(!at_start.canvas_scrollbar_expanded);

    let at_half = sample_model(PngScenario::TilesScroll, 0.5, 1280, 720);
    let half_max = at_half
        .canvas_scrollbar
        .expect("overflowing scrollbar geometry")
        .max_scroll_dip();
    assert!(half_max > 0.0);
    assert!((at_half.scroll - half_max * 0.5).abs() < 0.01);
    assert_eq!(at_half.canvas_scrollbar_opacity, 1.0);
    assert!(at_half.canvas_scrollbar_expanded);

    let fading = sample_model(PngScenario::TilesScroll, 0.75, 1280, 720);
    assert!(fading.canvas_scrollbar_opacity > 0.0);
    assert!(fading.canvas_scrollbar_opacity < 1.0);
    assert!(fading.canvas_scrollbar_expanded);

    let hidden = sample_model(PngScenario::TilesScroll, 1.0, 1280, 720);
    assert!(hidden.canvas_scrollbar_opacity <= 0.001);
    assert!((hidden.scroll - half_max).abs() < 0.01);

    let frames: Vec<Frame> = [0.0, 0.5, 0.75, 1.0]
        .into_iter()
        .map(|progress| render_scenario_frame(PngScenario::TilesScroll, progress))
        .collect();
    for pair in frames.windows(2) {
        assert!(frame_difference(&pair[0], &pair[1]) > 100);
    }

    let half_frame = Frame::render_model(&at_half).expect("expanded scrollbar frame");
    let mut collapsed = sample_model(PngScenario::TilesScroll, 0.5, 1280, 720);
    collapsed.canvas_scrollbar_expanded = false;
    let collapsed_frame = Frame::render_model(&collapsed).expect("collapsed scrollbar frame");
    assert!(frame_difference(&half_frame, &collapsed_frame) > 20);

    let fading_frame = Frame::render_model(&fading).expect("fading scrollbar frame");
    let mut opaque = sample_model(PngScenario::TilesScroll, 0.75, 1280, 720);
    opaque.canvas_scrollbar_opacity = 1.0;
    let opaque_frame = Frame::render_model(&opaque).expect("opaque scrollbar frame");
    assert!(frame_difference(&fading_frame, &opaque_frame) > 10);

    let full_hd_models: Vec<RenderModel<'_>> = [0.0, 0.5, 1.0]
        .into_iter()
        .map(|progress| synthetic_render_model(PngScenario::TilesScroll, progress, 1920, 1080, 1.0))
        .collect();
    assert!(
        full_hd_models[1]
            .canvas_scrollbar
            .expect("full-HD overflowing scrollbar geometry")
            .max_scroll_dip()
            > 0.0
    );
    let full_hd_frames: Vec<Frame> = full_hd_models
        .iter()
        .map(|model| Frame::render_model(model).expect("full-HD scroll frame"))
        .collect();
    for pair in full_hd_frames.windows(2) {
        assert!(frame_difference(&pair[0], &pair[1]) > 100);
    }
}

#[test]
fn p3_resize_transition_interpolates_rects_and_has_three_distinct_frames() {
    let start_model = sample_model(PngScenario::TilesResize, 0.0, 1280, 720);
    let mid_model = sample_model(PngScenario::TilesResize, 0.5, 1280, 720);
    let end_model = sample_model(PngScenario::TilesResize, 1.0, 1280, 720);
    let tile = mid_model.tile_board.tiles.first().expect("resize tile");
    let fallback = bicktop_core::GridRect {
        x: 0.0,
        y: 0.0,
        width: 48.0,
        height: 48.0,
    };
    let start = start_model
        .size_transition
        .as_deref()
        .expect("start transition")
        .visual_for(&tile.id, fallback);
    let middle = mid_model
        .size_transition
        .as_deref()
        .expect("middle transition")
        .visual_for(&tile.id, fallback);
    let end = end_model
        .size_transition
        .as_deref()
        .expect("end transition")
        .visual_for(&tile.id, fallback);
    assert!(start.rect.width < middle.rect.width && middle.rect.width < end.rect.width);
    assert!(start.rect.height < middle.rect.height && middle.rect.height < end.rect.height);
    assert_eq!(start.old_content_alpha, 1.0);
    assert_eq!(start.new_content_alpha, 0.0);
    assert_eq!(end.old_content_alpha, 0.0);
    assert_eq!(end.new_content_alpha, 1.0);
    assert!(middle.new_content_alpha > 0.0 && middle.new_content_alpha < 1.0);

    let start_frame = Frame::render_model(&start_model).expect("resize start frame");
    let mid_frame = Frame::render_model(&mid_model).expect("resize middle frame");
    let end_frame = Frame::render_model(&end_model).expect("resize end frame");
    assert!(frame_difference(&start_frame, &mid_frame) > 500);
    assert!(frame_difference(&mid_frame, &end_frame) > 500);
    assert!(frame_difference(&start_frame, &end_frame) > 500);
}

#[test]
fn p3_resize_interruption_starts_from_current_interpolated_rects() {
    let mid_model = sample_model(PngScenario::TilesResize, 0.5, 1280, 720);
    let transition = mid_model
        .size_transition
        .as_deref()
        .expect("synthetic transition");
    let current = transition.current_rects();
    let mut new_board = mid_model.tile_board.as_ref().clone();
    for tile in &mut new_board.tiles {
        tile.size = TileSize::Small;
    }
    let layout = pack_grouped(
        &new_board,
        mid_model.geometry.grid.columns,
        mid_model.geometry.grid.canvas_width_dip,
    );
    let target = grouped_rects_by_tile_id(&new_board, &layout);
    let affected = current.keys().cloned().collect::<Vec<_>>();
    let mut continued = SizeTransitionState::new(
        current.clone(),
        target,
        new_board.tiles.as_slice(),
        new_board.tiles.as_slice(),
        affected,
        bicktop_core::tile_style::SIZE_TRANSITION_MS,
        bicktop_core::tile_style::SIZE_TRANSITION_OTHER_TILE_MS,
    )
    .expect("continued transition");
    assert_eq!(continued.current_rects(), current);
    continued.advance(bicktop_core::tile_style::SIZE_TRANSITION_MS / 2);
    assert_ne!(continued.current_rects(), current);
}

#[test]
fn p3_new_group_scenario_animates_rename_entry_and_drop_emphasis() {
    let models = [0.0_f32, 0.5, 1.0].map(|progress| {
        synthetic_render_model(PngScenario::TilesNewGroup, progress, 1920, 1080, 1.0)
    });
    for model in &models {
        let drag = model
            .active_tile_drag
            .as_ref()
            .expect("new-group drag state");
        assert_eq!(drag.source_index, 1);
        let target = drag.target.as_ref().expect("new-group target");
        assert!(target.is_new_group());
        assert!(target.group_id.is_empty());
        assert_eq!(target.target_index, Some(model.tile_board.groups.len()));
        assert_eq!(model.rename_group, Some("group-1"));
        assert_eq!(model.rename_text, Some(""));
    }

    let start = models[0]
        .active_tile_drag
        .as_ref()
        .expect("start drag")
        .pointer_viewport_dip;
    let middle = models[1]
        .active_tile_drag
        .as_ref()
        .expect("middle drag")
        .pointer_viewport_dip;
    let end = models[2]
        .active_tile_drag
        .as_ref()
        .expect("end drag")
        .pointer_viewport_dip;
    assert!((start.0 - 154.0).abs() < 0.01 && (start.1 - 86.0).abs() < 0.01);
    assert!((end.0 - 396.0).abs() < 0.01 && (end.1 - 196.0).abs() < 0.01);
    assert!(middle.0 > start.0 && middle.0 < end.0);
    assert!(middle.1 > start.1 && middle.1 < end.1);

    let drag = models[1].active_tile_drag.as_ref().expect("middle drag");
    let display_board = board_for_drag_target(
        models[1].tile_board.as_ref(),
        drag.source_index,
        &drag.source_tile_id,
        drag.target.as_ref(),
        models[1].geometry.grid.columns,
        models[1].geometry.grid.tile_gap_dip,
        true,
    );
    assert_eq!(
        display_board.groups.len(),
        models[1].tile_board.groups.len() + 1
    );
    assert!(
        display_board
            .groups
            .iter()
            .any(|group| group.id == "group-1")
    );
    assert!(
        display_board
            .tiles
            .iter()
            .any(|tile| { tile.id == drag.source_tile_id && tile.group == "group-1" })
    );

    let frames = models
        .iter()
        .map(|model| Frame::render_model(model).expect("new-group frame"))
        .collect::<Vec<_>>();
    for frame in &frames {
        assert!(unique_color_count(frame) >= 64);
    }
    assert!(frame_difference(&frames[0], &frames[1]) > 200);
    assert!(frame_difference(&frames[1], &frames[2]) > 200);
    assert!(frame_difference(&frames[0], &frames[2]) > 500);

    let mut without_drag = synthetic_render_model(PngScenario::TilesNewGroup, 0.5, 1920, 1080, 1.0);
    without_drag.active_tile_drag = None;
    let without_drag = Frame::render_model(&without_drag).expect("new-group without drag");
    assert!(frame_difference(&frames[1], &without_drag) > 500);

    let mut without_rename =
        synthetic_render_model(PngScenario::TilesNewGroup, 0.5, 1920, 1080, 1.0);
    without_rename.rename_group = None;
    without_rename.rename_text = None;
    let without_rename =
        Frame::render_model(&without_rename).expect("new-group without rename overlay");
    assert!(frame_difference(&frames[1], &without_rename) > 20);
}

#[test]
fn p3_group_drag_scenario_reorders_groups_and_draws_drag_feedback() {
    let board = synthetic_group_drag_board();
    let group_ids = board
        .groups
        .iter()
        .map(|group| group.id.as_str())
        .collect::<Vec<_>>();
    assert_eq!(group_ids, ["desktop", "work", "play"]);

    let models = [0.0_f32, 0.5, 1.0].map(|progress| {
        synthetic_render_model(PngScenario::TilesGroupDrag, progress, 1920, 1080, 1.0)
    });
    let drags = models
        .iter()
        .map(|model| model.active_group_drag.as_ref().expect("group drag state"))
        .collect::<Vec<_>>();
    assert!(drags.iter().all(|drag| drag.source_group_id == "work"));
    let start_pointer = drags[0].pointer_viewport_dip;
    let middle_pointer = drags[1].pointer_viewport_dip;
    let end_pointer = drags[2].pointer_viewport_dip;
    assert_ne!(start_pointer, end_pointer);
    assert_ne!(start_pointer, middle_pointer);
    assert_ne!(middle_pointer, end_pointer);

    let start_target = drags[0].target.as_ref().expect("start group target");
    let end_target = drags[2].target.as_ref().expect("end group target");
    assert_ne!(start_target, end_target);
    assert_eq!(end_target.group_id, "play");
    assert!(end_target.after);

    let mut reordered = board.clone();
    assert!(apply_group_drag_target(&mut reordered, "work", end_target));
    assert_eq!(
        reordered
            .groups
            .iter()
            .map(|group| group.id.as_str())
            .collect::<Vec<_>>(),
        ["desktop", "play", "work"]
    );
    let canvas_width = models[1].geometry.grid.canvas_width_dip;
    let source_layout = pack_grouped(&board, DEFAULT_GROUP_UNITS, canvas_width);
    let target_layout = pack_grouped(&reordered, DEFAULT_GROUP_UNITS, canvas_width);
    assert_ne!(source_layout.groups, target_layout.groups);

    let frames = models
        .iter()
        .map(|model| Frame::render_model(model).expect("group-drag frame"))
        .collect::<Vec<_>>();
    for frame in &frames {
        assert!(unique_color_count(frame) >= 64);
    }
    assert!(frame_difference(&frames[0], &frames[1]) > 200);
    assert!(frame_difference(&frames[1], &frames[2]) > 200);
    assert!(frame_difference(&frames[0], &frames[2]) > 500);

    let mut without_target =
        synthetic_render_model(PngScenario::TilesGroupDrag, 0.5, 1920, 1080, 1.0);
    without_target
        .active_group_drag
        .as_mut()
        .expect("group drag")
        .target = None;
    let without_target = Frame::render_model(&without_target).expect("group drag without target");
    assert!(frame_difference(&frames[1], &without_target) > 100);

    let mut without_drag =
        synthetic_render_model(PngScenario::TilesGroupDrag, 0.5, 1920, 1080, 1.0);
    without_drag.active_group_drag = None;
    let without_drag = Frame::render_model(&without_drag).expect("group drag without feedback");
    assert!(frame_difference(&frames[1], &without_drag) > 500);
    assert!(frame_difference(&without_target, &without_drag) > 20);
}

#[test]
fn synthetic_mixed_board_contains_all_sizes_and_backfills_holes() {
    let board = synthetic_tile_board(TilePreview::Mixed);
    assert!(board.tiles.iter().any(|tile| tile.size == TileSize::Small));
    assert!(board.tiles.iter().any(|tile| tile.size == TileSize::Medium));
    assert!(board.tiles.iter().any(|tile| tile.size == TileSize::Large));

    let placements = pack(&board.tiles, 6);
    assert_eq!(placements.len(), board.tiles.len());
    assert_eq!(placements, pack(&board.tiles, 6));
    assert!(
        placements.iter().any(|placement| {
            board.tiles[placement.tile_index].size == TileSize::Medium
                && placement.row == 0
                && placement.column == 4
        }),
        "a medium tile must backfill the two-column hole beside the large tiles"
    );
    assert!(board.tiles.iter().any(|tile| tile.size == TileSize::Wide));
}

#[test]
fn tile_motion_keyframes_change_pixels_and_stay_non_uniform() {
    let samples: Vec<Vec<u8>> = [0.0_f32, 0.5, 1.0]
        .into_iter()
        .map(|progress| {
            Frame::render_model(&sample_model(PngScenario::TilesMixed, progress, 1280, 720))
                .expect("render tile motion")
                .pixels()
                .to_vec()
        })
        .collect();
    assert_ne!(samples[0], samples[1]);
    assert_ne!(samples[1], samples[2]);
    assert_ne!(samples[0], samples[2]);
    for pixels in samples {
        let first = &pixels[..4];
        assert!(pixels.as_chunks::<4>().0.iter().any(|pixel| pixel != first));
    }
}

#[test]
fn drag_and_settle_keyframes_animate_rich_non_uniform_tiles() {
    let geometry = compute_geometry(
        (1280, 720),
        1.0,
        DEFAULT_GROUP_UNITS,
        DEFAULT_TILE_SCALE,
        (720, 720),
    );
    let left = geometry.grid.grid_left.floor().max(0.0) as usize;
    let right = (geometry.grid.grid_left + geometry.grid.grid_width)
        .ceil()
        .min(1280.0) as usize;
    let top = geometry.grid.grid_top.floor().max(0.0) as usize;
    let bottom = geometry.grid.grid_bottom.ceil().min(720.0) as usize;

    for scenario in [PngScenario::TilesDrag, PngScenario::TilesSettle] {
        let frames: Vec<Frame> = [0.0_f32, 0.5, 1.0]
            .into_iter()
            .map(|progress| {
                Frame::render_model(&sample_model(scenario, progress, 1280, 720))
                    .expect("render drag animation frame")
            })
            .collect();
        for (left_frame, right_frame) in [(0, 1), (1, 2), (0, 2)] {
            let changed = frame_difference(&frames[left_frame], &frames[right_frame]);
            assert!(
                changed > 500,
                "{scenario:?} frames {left_frame}/{right_frame} moved too little: {changed} pixels"
            );
        }
        for frame in &frames {
            let mut colors = HashSet::new();
            for y in top..bottom {
                for x in left..right {
                    let offset = (y * 1280 + x) * 4;
                    colors.insert([
                        frame.pixels()[offset],
                        frame.pixels()[offset + 1],
                        frame.pixels()[offset + 2],
                    ]);
                }
            }
            assert!(
                colors.len() > 128,
                "{scenario:?} tile viewport should stay visually rich, colors={}",
                colors.len()
            );
        }
    }

    let mut drag_model = sample_model(PngScenario::TilesDrag, 0.5, 1280, 720);
    let dragged = Frame::render_model(&drag_model).expect("dragged frame");
    drag_model.active_tile_drag = None;
    let plain = Frame::render_model(&drag_model).expect("plain frame");
    assert!(
        frame_difference(&dragged, &plain) > 500,
        "floating tile, shadow, insertion indicator, and displaced neighbors must render"
    );

    let mut settle_model = sample_model(PngScenario::TilesSettle, 0.5, 1280, 720);
    let settling = Frame::render_model(&settle_model).expect("settling frame");
    settle_model.tile_drag_settle = None;
    let settled_without_animation = Frame::render_model(&settle_model).expect("plain frame");
    assert!(
        frame_difference(&settling, &settled_without_animation) > 100,
        "the lifted settling tile must be rendered from its stored origin"
    );
}

#[test]
fn synthetic_drag_state_resolves_previous_and_current_layouts() {
    let (board, active, _, _) = synthetic_scenario_tile_state(PngScenario::TilesDrag, 0.5, 832.0);
    let drag = active.expect("active drag state");
    assert_eq!(drag.reorder_elapsed_ms, 90);
    assert_eq!(drag.reorder_duration_ms, 180);
    let previous = board_for_drag_target(
        &board,
        drag.source_index,
        &drag.source_tile_id,
        drag.previous_target.as_ref(),
        DEFAULT_GROUP_UNITS,
        bicktop_core::DEFAULT_TILE_GAP_DIP,
        true,
    );
    let current = board_for_drag_target(
        &board,
        drag.source_index,
        &drag.source_tile_id,
        drag.target.as_ref(),
        DEFAULT_GROUP_UNITS,
        bicktop_core::DEFAULT_TILE_GAP_DIP,
        true,
    );
    assert_ne!(previous.tiles, current.tiles);
    assert_ne!(previous.tiles, board.tiles);
    assert_ne!(current.tiles, board.tiles);

    let (settled, active, settle, _) =
        synthetic_scenario_tile_state(PngScenario::TilesSettle, 0.5, 832.0);
    assert!(active.is_none());
    let settle = settle.expect("settle state");
    assert!(
        settled
            .tiles
            .first()
            .is_some_and(|tile| tile.id == settle.tile_id)
    );
    assert_eq!(settle.elapsed_ms, 80);
    assert_eq!(settle.duration_ms, 160);
}
#[test]
fn main_png_round_trips_through_wic_and_is_not_uniform() {
    let path = temp_png("p1-main-test");
    let frame =
        Frame::render_model(&sample_model(PngScenario::Main, 1.0, 1280, 720)).expect("render main");
    offscreen::write_png(&frame, &path).expect("write png");
    let decoded = offscreen::read_png(&path).expect("read png");
    let _ = std::fs::remove_file(&path);
    assert_eq!((decoded.width, decoded.height), (1280, 720));
    assert!(!decoded.is_empty());
    assert!(
        !is_uniform(&decoded),
        "rendered frame must contain UI pixels"
    );
}

#[test]
fn motion_keyframes_change_pixels_and_stay_non_uniform() {
    let samples: Vec<Vec<u8>> = [0.0_f32, 0.5, 1.0]
        .into_iter()
        .map(|progress| {
            Frame::render_model(&sample_model(PngScenario::Motion, progress, 1280, 720))
                .expect("render motion")
                .pixels()
                .to_vec()
        })
        .collect();
    assert_ne!(samples[0], samples[1]);
    assert_ne!(samples[1], samples[2]);
    assert_ne!(samples[0], samples[2]);
    for pixels in samples {
        let first = &pixels[..4];
        assert!(pixels.as_chunks::<4>().0.iter().any(|pixel| pixel != first));
    }
}

#[test]
fn context_menu_draws_checked_rows_and_open_submenu_over_the_canvas() {
    use bicktop_core::{ContextMenuModel, MenuCommand};

    let mut model = sample_model(PngScenario::TilesMixed, 1.0, 1280, 720);
    let baseline = Frame::render_model(&model)
        .expect("base frame")
        .pixels()
        .to_vec();
    let mut menu_model = ContextMenuModel::new(vec![
        MenuEntry::submenu(
            "调整大小",
            true,
            vec![
                MenuEntry::action(MenuCommand::Resize(TileSize::Small), "小", true, false),
                MenuEntry::action(MenuCommand::Resize(TileSize::Medium), "中", true, true),
                MenuEntry::action(MenuCommand::Resize(TileSize::Large), "大", true, false),
            ],
        ),
        MenuEntry::Separator,
        MenuEntry::action(MenuCommand::Properties, "属性", true, false),
    ]);
    assert!(menu_model.open_active_submenu());
    let menu = ContextMenuState {
        model: menu_model,
        anchor_dip: (320.0, 150.0),
        target: crate::app::ContextMenuTarget::Canvas,
        pending_hover: None,
        safe_triangle: None,
        last_pointer_dip: None,
        submenu_leave_started_at: None,
        age_ms: 0,
    };
    model.context_menu = Some(&menu);
    let frame = Frame::render_model(&model).expect("menu frame");
    let changed = baseline
        .as_chunks::<4>()
        .0
        .iter()
        .zip(frame.pixels().as_chunks::<4>().0)
        .filter(|(left, right)| left != right)
        .count();
    assert!(
        changed > 2_000,
        "popup should visibly cover the canvas, changed={changed}"
    );
    let first = &frame.pixels()[..4];
    assert!(
        frame
            .pixels()
            .as_chunks::<4>()
            .0
            .iter()
            .any(|pixel| pixel != first)
    );
}
