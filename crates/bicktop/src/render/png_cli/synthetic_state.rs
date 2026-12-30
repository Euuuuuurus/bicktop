use super::*;

pub(super) fn synthetic_scenario_tile_state(
    scenario: PngScenario,
    progress: f32,
    canvas_width_dip: f32,
) -> (
    TileBoard,
    Option<ActiveTileDrag>,
    Option<TileDragSettle>,
    Option<ActiveGroupDrag>,
) {
    let tile_preview = scenario.tile_preview();
    let mut board = match scenario {
        PngScenario::Main
        | PngScenario::MainLiquidScenic
        | PngScenario::DesktopMode
        | PngScenario::StartFullscreen
        | PngScenario::StartPartial
        | PngScenario::StartAnimation => synthetic_tile_board(TilePreview::Mixed),
        PngScenario::Motion => synthetic_tile_board(TilePreview::Small),
        PngScenario::List
        | PngScenario::SearchOpen
        | PngScenario::SearchEmpty
        | PngScenario::Power
        | PngScenario::ViewTransition
        | PngScenario::RailHover => synthetic_tile_board(TilePreview::Mixed),
        PngScenario::TilesDrag | PngScenario::TilesSettle => {
            synthetic_tile_board(TilePreview::Medium)
        }
        PngScenario::TilesReveal => synthetic_tile_board(TilePreview::Small),
        PngScenario::TilesScroll => synthetic_scroll_tile_board(),
        PngScenario::TilesHover | PngScenario::TilesPress => {
            synthetic_tile_board(TilePreview::Medium)
        }
        PngScenario::TilesLive => synthetic_live_tile_board(),
        PngScenario::TilesFolderLarge => synthetic_tile_board(TilePreview::Large),
        PngScenario::TilesFolderWide => synthetic_folder_wide_tile_board(),
        PngScenario::TilesNewGroup => synthetic_tile_board(TilePreview::Medium),
        PngScenario::TilesGroupDrag => synthetic_group_drag_board(),
        PngScenario::TilesResize => synthetic_resize_tile_board(),
        PngScenario::Win10Reference => synthetic_win10_reference_board(),
        _ => tile_preview.map(synthetic_tile_board).unwrap_or_default(),
    };
    let active_tile_drag = (scenario == PngScenario::TilesDrag)
        .then(|| synthetic_active_tile_drag(&board, progress))
        .flatten()
        .or_else(|| {
            (scenario == PngScenario::TilesNewGroup)
                .then(|| synthetic_new_group_tile_drag(&board, progress))
                .flatten()
        });
    let active_group_drag = (scenario == PngScenario::TilesGroupDrag)
        .then(|| synthetic_active_group_drag(&board, progress, canvas_width_dip))
        .flatten();
    let tile_drag_settle = if scenario == PngScenario::TilesSettle {
        synthetic_tile_drag_settle(&mut board, progress)
    } else {
        None
    };
    (board, active_tile_drag, tile_drag_settle, active_group_drag)
}

pub(super) fn synthetic_active_tile_drag(
    board: &TileBoard,
    progress: f32,
) -> Option<ActiveTileDrag> {
    if board.tiles.len() < 3 {
        return None;
    }
    let source_index = 1;
    let source = board.tiles.get(source_index)?;
    let previous_index = (source_index + 9).min(board.tiles.len() - 1);
    if previous_index == source_index {
        return None;
    }
    let target = DragTarget {
        group_id: source.group.clone(),
        target_index: Some(0),
        after: false,
        merge_into_folder: false,
        grid_slot: None,
    };
    let previous_target = DragTarget {
        group_id: source.group.clone(),
        target_index: Some(previous_index),
        after: true,
        merge_into_folder: false,
        grid_slot: None,
    };
    let duration = bicktop_core::tile_ui::DRAG_REORDER_MS;
    let elapsed = (progress.clamp(0.0, 1.0) * duration as f32).round() as u32;
    let side = source.size.side_dip();
    Some(ActiveTileDrag {
        source_index,
        source_tile_id: source.id.clone(),
        pointer_viewport_dip: (220.0, 170.0),
        grab_offset_dip: (108.0, 92.0),
        size_dip: (side, side),
        target: Some(target),
        previous_target: Some(previous_target),
        reorder_elapsed_ms: elapsed,
        reorder_duration_ms: duration,
        autoscroll_speed_dip_per_second: 0.0,
        ctrl_merge: false,
    })
}

pub(super) fn synthetic_new_group_tile_drag(
    board: &TileBoard,
    progress: f32,
) -> Option<ActiveTileDrag> {
    let source_index = 1;
    let source = board.tiles.get(source_index)?;
    let previous_target = DragTarget {
        group_id: source.group.clone(),
        target_index: Some(5.min(board.tiles.len().saturating_sub(1))),
        after: true,
        merge_into_folder: false,
        grid_slot: None,
    };
    let duration = bicktop_core::tile_ui::DRAG_REORDER_MS;
    let elapsed = (progress.clamp(0.0, 1.0) * duration as f32).round() as u32;
    let eased = Easing::Standard.apply_clamped(progress);
    let side = source.size.side_dip();
    let start = (154.0, 86.0);
    let end = (396.0, 196.0);
    Some(ActiveTileDrag {
        source_index,
        source_tile_id: source.id.clone(),
        pointer_viewport_dip: (
            start.0 + (end.0 - start.0) * eased,
            start.1 + (end.1 - start.1) * eased,
        ),
        grab_offset_dip: (side * 0.5, side * 0.5),
        size_dip: (side, side),
        target: Some(DragTarget::new_group(board.groups.len())),
        previous_target: Some(previous_target),
        reorder_elapsed_ms: elapsed,
        reorder_duration_ms: duration,
        autoscroll_speed_dip_per_second: 0.0,
        ctrl_merge: false,
    })
}

pub(super) fn synthetic_group_drag_board() -> TileBoard {
    let mut board = synthetic_tile_board(TilePreview::Medium);
    board.groups.extend([
        TileGroup {
            id: "work".to_owned(),
            title: "工作".to_owned(),
            collapsed: false,
        },
        TileGroup {
            id: "play".to_owned(),
            title: "娱乐".to_owned(),
            collapsed: false,
        },
    ]);
    for (index, tile) in board.tiles.iter_mut().enumerate() {
        tile.group = match index {
            0..=1 => DESKTOP_GROUP_ID.to_owned(),
            2..=4 => "work".to_owned(),
            _ => "play".to_owned(),
        };
    }
    board
}

pub(super) fn synthetic_active_group_drag(
    board: &TileBoard,
    progress: f32,
    canvas_width_dip: f32,
) -> Option<ActiveGroupDrag> {
    let layout = pack_grouped(board, DEFAULT_GROUP_UNITS, canvas_width_dip);
    let source = layout
        .groups
        .iter()
        .find(|group| group.group_id == "work")?;
    let target = layout
        .groups
        .iter()
        .find(|group| group.group_id == "play")?;
    let eased = Easing::Standard.apply_clamped(progress.clamp(0.0, 1.0));
    let start = (
        source.header_rect.x + source.header_rect.width * 0.5,
        source.header_rect.y + source.header_rect.height * 0.5,
    );
    let end = (
        target.header_rect.x + target.header_rect.width * 0.5,
        target.content_bottom - 10.0,
    );
    let pointer = (
        start.0 + (end.0 - start.0) * eased,
        start.1 + (end.1 - start.1) * eased,
    );
    let target = resolve_group_drag_target(&layout, "work", pointer.0, pointer.1, 0.0);
    Some(ActiveGroupDrag {
        source_group_id: "work".to_owned(),
        pointer_viewport_dip: pointer,
        target,
    })
}

pub(super) fn synthetic_tile_drag_settle(
    board: &mut TileBoard,
    progress: f32,
) -> Option<TileDragSettle> {
    if board.tiles.len() < 3 {
        return None;
    }
    let source_index = 1;
    let source_tile_id = board.tiles.get(source_index)?.id.clone();
    let group_id = board.tiles.get(source_index)?.group.clone();
    let target = DragTarget {
        group_id,
        target_index: Some(0),
        after: false,
        merge_into_folder: false,
        grid_slot: None,
    };
    if !apply_drag_target(board, source_index, &target) {
        return None;
    }
    let duration = bicktop_core::tile_ui::DRAG_SETTLE_MS;
    let elapsed = (progress.clamp(0.0, 1.0) * duration as f32).round() as u32;
    Some(TileDragSettle {
        tile_id: source_tile_id,
        from_origin_absolute_dip: (144.0, 232.0),
        elapsed_ms: elapsed,
        duration_ms: duration,
    })
}
pub(super) fn synthetic_tile_board(preview: TilePreview) -> TileBoard {
    let count = match preview {
        TilePreview::Small => 64,
        TilePreview::Medium => 12,
        TilePreview::Wide => 8,
        TilePreview::Large => 8,
        TilePreview::Mixed => 48,
    };
    TileBoard {
        tiles: (0..count)
            .map(|index| {
                let (kind, title, extension) = preview_tile_identity(index);
                let target = format!(
                    r"C:\Bicktop\Demo\Tiles\{:02}-{}{}",
                    index + 1,
                    title.replace(' ', "-"),
                    extension
                );
                let size = match preview {
                    TilePreview::Small => TileSize::Small,
                    TilePreview::Medium => TileSize::Medium,
                    TilePreview::Wide => TileSize::Wide,
                    TilePreview::Large => TileSize::Large,
                    TilePreview::Mixed if index < 4 => TileSize::Large,
                    TilePreview::Mixed if index < 6 => TileSize::Medium,
                    TilePreview::Mixed if index == 6 => TileSize::Wide,
                    TilePreview::Mixed if index < 12 => TileSize::Medium,
                    TilePreview::Mixed => TileSize::Small,
                };
                let mut tile = Tile::new(kind, target, size, DESKTOP_GROUP_ID);
                tile.title_override = Some(title.to_owned());
                tile
            })
            .collect(),
        ..TileBoard::default()
    }
}

pub(super) fn synthetic_resize_tile_board() -> TileBoard {
    let mut board = synthetic_tile_board(TilePreview::Medium);
    if let Some(tile) = board.tiles.get_mut(0) {
        tile.size = TileSize::Large;
    }
    board
}

pub(super) fn synthetic_folder_wide_tile_board() -> TileBoard {
    let mut board = synthetic_tile_board(TilePreview::Wide);
    if let Some(tile) = board.tiles.first_mut() {
        tile.live_enabled = true;
        tile.title_override = Some("Architecture".to_owned());
    }
    board
}

pub(super) fn synthetic_resize_transition(
    grid: &GridGeometry,
    to_board: &TileBoard,
    progress: f32,
) -> Option<SizeTransitionState> {
    if to_board.tiles.len() < 2 {
        return None;
    }
    let mut from_board = to_board.clone();
    from_board.tiles[0].size = TileSize::Small;
    from_board.tiles[1].size = TileSize::Wide;
    let from_layout = pack_grouped(&from_board, grid.columns, grid.canvas_width_dip);
    let to_layout = pack_grouped(to_board, grid.columns, grid.canvas_width_dip);
    let affected = to_board.tiles[..2]
        .iter()
        .map(|tile| tile.id.clone())
        .collect::<Vec<_>>();
    let mut transition = SizeTransitionState::new(
        grouped_rects_by_tile_id(&from_board, &from_layout),
        grouped_rects_by_tile_id(to_board, &to_layout),
        &from_board.tiles,
        &to_board.tiles,
        affected,
        bicktop_core::tile_style::SIZE_TRANSITION_MS,
        bicktop_core::tile_style::SIZE_TRANSITION_OTHER_TILE_MS,
    )?;
    let elapsed = (progress.clamp(0.0, 1.0) * bicktop_core::tile_style::SIZE_TRANSITION_MS as f32)
        .round() as u32;
    transition.advance(elapsed);
    Some(transition)
}

pub(super) fn synthetic_win10_reference_board() -> TileBoard {
    let definitions = [
        (TileSourceKind::Folder, "Projects", TileSize::Medium),
        (TileSourceKind::Folder, "Photos", TileSize::Medium),
        (TileSourceKind::Application, "Mail", TileSize::Medium),
        (TileSourceKind::Folder, "Documents", TileSize::Wide),
        (TileSourceKind::Application, "Design", TileSize::Large),
        (TileSourceKind::File, "Notes", TileSize::Small),
        (TileSourceKind::File, "Calendar", TileSize::Small),
        (TileSourceKind::Application, "Canvas", TileSize::Small),
        (TileSourceKind::Application, "Music", TileSize::Small),
    ];
    let tiles = definitions
        .into_iter()
        .enumerate()
        .map(|(index, (kind, title, size))| {
            let target = format!(r"C:\Bicktop\Demo\Win10Reference\{index:02}-{title}");
            let mut tile = Tile::new(kind, target, size, DESKTOP_GROUP_ID);
            tile.title_override = Some(title.to_owned());
            tile
        })
        .collect();
    TileBoard {
        groups: vec![TileGroup {
            id: DESKTOP_GROUP_ID.to_owned(),
            title: String::new(),
            collapsed: false,
        }],
        tiles,
        ..TileBoard::default()
    }
}

pub(super) fn synthetic_live_tile_board() -> TileBoard {
    let mut tiles = Vec::new();
    let definitions = [
        ("Projects", TileSize::Medium, true),
        ("Design Assets", TileSize::Medium, true),
        ("Screenshots", TileSize::Medium, true),
        ("Documents", TileSize::Wide, true),
        ("Archive", TileSize::Large, true),
        ("Utilities", TileSize::Small, true),
        ("Paused Folder", TileSize::Medium, false),
    ];
    for (index, (title, size, live_enabled)) in definitions.into_iter().enumerate() {
        let target = format!(r"C:\Bicktop\Demo\Live\{index:02}-{title}");
        let mut tile = Tile::new(TileSourceKind::Folder, target, size, DESKTOP_GROUP_ID);
        tile.title_override = Some(title.to_owned());
        tile.live_enabled = live_enabled;
        tiles.push(tile);
    }
    TileBoard {
        tiles,
        ..TileBoard::default()
    }
}

pub(super) fn synthetic_scroll_tile_board() -> TileBoard {
    const TILE_COUNT: usize = 144;

    let mut board = synthetic_tile_board(TilePreview::Small);
    let seed_len = board.tiles.len();
    for index in seed_len..TILE_COUNT {
        let mut tile = board.tiles[index % seed_len].clone();
        let (_, title, extension) = preview_tile_identity(index);
        tile.id = format!("scroll-demo-{index:03}");
        tile.target = format!(
            r"C:\Bicktop\Demo\Scroll\{:03}-{}{}",
            index + 1,
            title.replace(' ', "-"),
            extension
        );
        tile.title_override = Some(format!("{} {:02}", title, index + 1));
        board.tiles.push(tile);
    }
    board
}

pub(super) fn preview_tile_identity(index: usize) -> (TileSourceKind, &'static str, &'static str) {
    const IDENTITIES: [(TileSourceKind, &str, &str); 10] = [
        (TileSourceKind::Folder, "Projects", ""),
        (TileSourceKind::Folder, "Design Assets", ""),
        (TileSourceKind::Folder, "Screenshots", ""),
        (TileSourceKind::Application, "Bicktop Canvas", ".exe"),
        (TileSourceKind::Application, "Visual Studio Code", ".exe"),
        (TileSourceKind::File, "Release Plan", ".pdf"),
        (TileSourceKind::File, "Architecture", ".md"),
        (TileSourceKind::File, "Cover Final", ".png"),
        (TileSourceKind::Application, "PowerShell 7", ".exe"),
        (TileSourceKind::File, "Demo Recording", ".mp4"),
    ];
    IDENTITIES[index % IDENTITIES.len()]
}
