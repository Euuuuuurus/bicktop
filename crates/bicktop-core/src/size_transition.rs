use std::collections::{HashMap, HashSet};

use crate::anim::Easing;
use crate::tile_board::{GridRect, Tile, TileSize};
use crate::tile_style::{
    LARGE_ICON_DIP, MEDIUM_ICON_DIP, SIZE_TRANSITION_FLIP_LIMIT, SIZE_TRANSITION_NEW_FADE_START,
    SIZE_TRANSITION_NEW_SLIDE_DIP, SIZE_TRANSITION_OLD_FADE_END, SMALL_ICON_DIP, WIDE_ICON_DIP,
};

/// One interruptible tile-size transition sampled by stable tile id.
#[derive(Clone, Debug, PartialEq)]
pub struct SizeTransitionState {
    from_rects: HashMap<String, GridRect>,
    to_rects: HashMap<String, GridRect>,
    from_tiles: HashMap<String, Tile>,
    from_icon_dips: HashMap<String, f32>,
    to_icon_dips: HashMap<String, f32>,
    affected_ids: HashSet<String>,
    elapsed_ms: u32,
    duration_ms: u32,
    other_duration_ms: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SizeTransitionVisual {
    pub rect: GridRect,
    pub progress: f32,
    pub old_content_alpha: f32,
    pub new_content_alpha: f32,
    pub new_content_offset_dip: f32,
    pub from_icon_dip: f32,
    pub to_icon_dip: f32,
}

impl SizeTransitionState {
    /// Build a transition. Zero duration (reduced motion / speed zero) or more
    /// than 60 tiles deliberately returns `None` so the caller jumps directly.
    #[must_use]
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        from_rects: HashMap<String, GridRect>,
        to_rects: HashMap<String, GridRect>,
        from_tiles: &[Tile],
        to_tiles: &[Tile],
        affected_ids: impl IntoIterator<Item = String>,
        transition_ms: u32,
        other_transition_ms: u32,
    ) -> Option<Self> {
        let affected_ids: HashSet<String> = affected_ids.into_iter().collect();
        let affected_count = from_rects.len().max(to_rects.len());
        if transition_ms == 0 || affected_count > SIZE_TRANSITION_FLIP_LIMIT {
            return None;
        }
        let from_icon_dips = from_tiles
            .iter()
            .map(|tile| (tile.id.clone(), icon_dip_for_size(tile.size)))
            .collect();
        let to_icon_dips = to_tiles
            .iter()
            .map(|tile| (tile.id.clone(), icon_dip_for_size(tile.size)))
            .collect();
        let from_tiles = from_tiles
            .iter()
            .map(|tile| (tile.id.clone(), tile.clone()))
            .collect();
        Some(Self {
            from_rects,
            to_rects,
            from_tiles,
            from_icon_dips,
            to_icon_dips,
            affected_ids,
            elapsed_ms: 0,
            duration_ms: transition_ms,
            other_duration_ms: other_transition_ms.max(1),
        })
    }

    #[must_use]
    pub fn elapsed_ms(&self) -> u32 {
        self.elapsed_ms
    }

    #[must_use]
    pub fn duration_ms(&self) -> u32 {
        self.duration_ms
    }

    #[must_use]
    pub fn affected_ids(&self) -> &HashSet<String> {
        &self.affected_ids
    }

    #[must_use]
    pub fn from_tile(&self, tile_id: &str) -> Option<&Tile> {
        self.from_tiles.get(tile_id)
    }

    #[must_use]
    pub fn is_finished(&self) -> bool {
        self.elapsed_ms >= self.duration_ms
    }

    pub fn advance(&mut self, delta_ms: u32) -> bool {
        if self.is_finished() || delta_ms == 0 {
            return false;
        }
        let next = self
            .elapsed_ms
            .saturating_add(delta_ms)
            .min(self.duration_ms);
        let changed = next != self.elapsed_ms;
        self.elapsed_ms = next;
        changed
    }

    fn tile_duration_ms(&self, tile_id: &str) -> u32 {
        if self.affected_ids.contains(tile_id) {
            self.duration_ms
        } else {
            self.other_duration_ms
        }
    }

    #[must_use]
    pub fn raw_progress_for(&self, tile_id: &str) -> f32 {
        (self.elapsed_ms as f32 / self.tile_duration_ms(tile_id).max(1) as f32).clamp(0.0, 1.0)
    }

    #[must_use]
    pub fn progress_for(&self, tile_id: &str) -> f32 {
        Easing::Standard.apply_clamped(self.raw_progress_for(tile_id))
    }

    /// Current interpolated rectangles, suitable as the start of an interrupt.
    #[must_use]
    pub fn current_rects(&self) -> HashMap<String, GridRect> {
        let mut result = HashMap::with_capacity(self.from_rects.len().max(self.to_rects.len()));
        for (id, to) in &self.to_rects {
            let from = self.from_rects.get(id).copied().unwrap_or(*to);
            result.insert(
                id.clone(),
                interpolate_rect(from, *to, self.progress_for(id)),
            );
        }
        result
    }

    /// Tiles outside `affected_ids` only FLIP their rectangle and keep content
    /// at full opacity. Affected tiles fade old content over 0–40% and slide
    /// new content in from +8 DIP over 30–100%.
    #[must_use]
    pub fn visual_for(&self, tile_id: &str, fallback_to: GridRect) -> SizeTransitionVisual {
        let to = self.to_rects.get(tile_id).copied().unwrap_or(fallback_to);
        let from = self.from_rects.get(tile_id).copied().unwrap_or(to);
        let raw = self.raw_progress_for(tile_id);
        let progress = Easing::Standard.apply_clamped(raw);
        let rect = interpolate_rect(from, to, progress);
        let (old_content_alpha, new_content_alpha, new_content_offset_dip) =
            if self.affected_ids.contains(tile_id) {
                let old = (1.0 - raw / SIZE_TRANSITION_OLD_FADE_END).clamp(0.0, 1.0);
                let new = ((raw - SIZE_TRANSITION_NEW_FADE_START)
                    / (1.0 - SIZE_TRANSITION_NEW_FADE_START))
                    .clamp(0.0, 1.0);
                (old, new, SIZE_TRANSITION_NEW_SLIDE_DIP * (1.0 - new))
            } else {
                (0.0, 1.0, 0.0)
            };
        let from_icon = self
            .from_icon_dips
            .get(tile_id)
            .copied()
            .unwrap_or(MEDIUM_ICON_DIP);
        let to_icon = self.to_icon_dips.get(tile_id).copied().unwrap_or(from_icon);
        SizeTransitionVisual {
            rect,
            progress,
            old_content_alpha,
            new_content_alpha,
            new_content_offset_dip,
            from_icon_dip: from_icon,
            to_icon_dip: to_icon,
        }
    }
}

fn interpolate_rect(from: GridRect, to: GridRect, progress: f32) -> GridRect {
    GridRect {
        x: from.x + (to.x - from.x) * progress,
        y: from.y + (to.y - from.y) * progress,
        width: from.width + (to.width - from.width) * progress,
        height: from.height + (to.height - from.height) * progress,
    }
}

fn icon_dip_for_size(size: TileSize) -> f32 {
    match size {
        TileSize::Small => SMALL_ICON_DIP,
        TileSize::Medium => MEDIUM_ICON_DIP,
        TileSize::Wide => WIDE_ICON_DIP,
        TileSize::Large => LARGE_ICON_DIP,
        TileSize::Custom { cols, rows } => {
            let min_span = cols.min(rows);
            if min_span <= 1 {
                SMALL_ICON_DIP
            } else if min_span >= 4 {
                LARGE_ICON_DIP
            } else {
                MEDIUM_ICON_DIP
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f32, y: f32, width: f32, height: f32) -> GridRect {
        GridRect {
            x,
            y,
            width,
            height,
        }
    }

    fn tile(id: &str, size: TileSize) -> Tile {
        let mut tile = Tile::new(crate::TileSourceKind::Application, id, size, "desktop");
        tile.id = id.to_owned();
        tile
    }

    fn build(
        from: HashMap<String, GridRect>,
        to: HashMap<String, GridRect>,
        from_tiles: &[Tile],
        to_tiles: &[Tile],
        affected: &[&str],
    ) -> Option<SizeTransitionState> {
        SizeTransitionState::new(
            from,
            to,
            from_tiles,
            to_tiles,
            affected.iter().map(|id| (*id).to_owned()),
            240,
            220,
        )
    }

    #[test]
    fn transition_rejects_zero_duration_and_more_than_sixty_tiles() {
        let rects: HashMap<String, GridRect> =
            [("a".to_owned(), rect(0.0, 0.0, 100.0, 100.0))].into();
        let tiles = vec![tile("a", TileSize::Medium)];
        assert!(
            SizeTransitionState::new(
                rects.clone(),
                rects.clone(),
                &tiles,
                &tiles,
                ["a".to_owned()],
                0,
                0
            )
            .is_none()
        );
        let rects: HashMap<String, GridRect> = (0..61)
            .map(|index| (format!("t{index}"), rect(index as f32, 0.0, 48.0, 48.0)))
            .collect();
        let tiles: Vec<Tile> = (0..61)
            .map(|index| tile(&format!("t{index}"), TileSize::Small))
            .collect();
        assert!(
            SizeTransitionState::new(rects.clone(), rects, &tiles, &tiles, [], 240, 220).is_none()
        );
    }

    #[test]
    fn affected_and_other_tiles_use_distinct_durations() {
        let from = [
            ("a".to_owned(), rect(0.0, 0.0, 48.0, 48.0)),
            ("b".to_owned(), rect(60.0, 0.0, 48.0, 48.0)),
        ]
        .into();
        let to = [
            ("a".to_owned(), rect(0.0, 0.0, 100.0, 100.0)),
            ("b".to_owned(), rect(120.0, 0.0, 48.0, 48.0)),
        ]
        .into();
        let from_tiles = vec![tile("a", TileSize::Small), tile("b", TileSize::Small)];
        let to_tiles = vec![tile("a", TileSize::Medium), tile("b", TileSize::Small)];
        let mut state = build(from, to, &from_tiles, &to_tiles, &["a"]).unwrap();
        assert_eq!(state.progress_for("a"), 0.0);
        assert_eq!(state.progress_for("b"), 0.0);
        state.advance(110);
        assert!(state.progress_for("a") < state.progress_for("b"));
        assert!(state.raw_progress_for("a") < 0.5);
        assert!(state.raw_progress_for("b") >= 0.5);
    }

    #[test]
    fn content_fade_windows_match_spec() {
        let from = [("a".to_owned(), rect(0.0, 0.0, 48.0, 48.0))].into();
        let to = [("a".to_owned(), rect(0.0, 0.0, 100.0, 100.0))].into();
        let from_tiles = vec![tile("a", TileSize::Small)];
        let to_tiles = vec![tile("a", TileSize::Medium)];
        let mut state = build(from, to, &from_tiles, &to_tiles, &["a"]).unwrap();
        let start = state.visual_for("a", rect(0.0, 0.0, 100.0, 100.0));
        assert_eq!(start.old_content_alpha, 1.0);
        assert_eq!(start.new_content_alpha, 0.0);
        assert!((start.new_content_offset_dip - 8.0).abs() < 0.001);
        assert_eq!(start.from_icon_dip, SMALL_ICON_DIP);
        assert_eq!(start.to_icon_dip, MEDIUM_ICON_DIP);

        state.advance(72);
        let thirty = state.visual_for("a", rect(0.0, 0.0, 100.0, 100.0));
        assert!(thirty.old_content_alpha > 0.2);
        assert!(thirty.new_content_alpha <= 0.001);
        state.advance(24);
        let forty = state.visual_for("a", rect(0.0, 0.0, 100.0, 100.0));
        assert!(forty.old_content_alpha <= 0.001);
        assert!((forty.new_content_alpha - (0.1 / 0.7)).abs() < 0.01);
        state.advance(60);
        let sixty = state.visual_for("a", rect(0.0, 0.0, 100.0, 100.0));
        assert_eq!(sixty.old_content_alpha, 0.0);
        assert!((sixty.new_content_alpha - 0.5).abs() < 0.01);
        assert!((sixty.new_content_offset_dip - 4.0).abs() < 0.05);
    }

    #[test]
    fn interruption_uses_current_interpolated_rectangles_without_jump() {
        let from = [("a".to_owned(), rect(0.0, 0.0, 48.0, 48.0))].into();
        let to = [("a".to_owned(), rect(0.0, 0.0, 100.0, 100.0))].into();
        let from_tiles = vec![tile("a", TileSize::Small)];
        let to_tiles = vec![tile("a", TileSize::Medium)];
        let mut first = build(from, to, &from_tiles, &to_tiles, &["a"]).unwrap();
        first.advance(120);
        let midpoint = first.current_rects()["a"];
        assert!(midpoint.width > 48.0 && midpoint.width < 100.0);
        let next_to = [("a".to_owned(), rect(200.0, 40.0, 204.0, 204.0))].into();
        let second = SizeTransitionState::new(
            first.current_rects(),
            next_to,
            &to_tiles,
            &[tile("a", TileSize::Large)],
            ["a".to_owned()],
            240,
            220,
        )
        .unwrap();
        assert_eq!(second.current_rects()["a"], midpoint);
        let mut probe = second.clone();
        probe.advance(120);
        let later = probe.current_rects()["a"];
        assert!(later.x > midpoint.x);
        assert!(later.width > midpoint.width);
    }

    #[test]
    fn non_affected_tile_keeps_full_content_during_flip() {
        let from = [("b".to_owned(), rect(0.0, 0.0, 48.0, 48.0))].into();
        let to = [("b".to_owned(), rect(40.0, 0.0, 48.0, 48.0))].into();
        let tiles = vec![tile("b", TileSize::Small)];
        let mut state = build(from, to, &tiles, &tiles, &[]).unwrap();
        state.advance(110);
        let visual = state.visual_for("b", rect(40.0, 0.0, 48.0, 48.0));
        assert_eq!(visual.old_content_alpha, 0.0);
        assert_eq!(visual.new_content_alpha, 1.0);
        assert!(visual.rect.x > 0.0 && visual.rect.x < 40.0);
    }
}
