//! Root-tile search. Only records already present in `TileBoard::tiles` are searched.

use std::cmp::Ordering;

use crate::collation::search_initials;
use crate::tile_board::{TileBoard, TileSourceKind};
use crate::tiles::natural_name_cmp;

pub const SEARCH_RECENT_LIMIT: usize = 6;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SearchBucket {
    Applications,
    Folders,
    Files,
}

impl SearchBucket {
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Applications => "应用",
            Self::Folders => "文件夹",
            Self::Files => "文件",
        }
    }

    #[must_use]
    pub const fn for_kind(kind: TileSourceKind) -> Self {
        match kind {
            TileSourceKind::Application => Self::Applications,
            TileSourceKind::Folder | TileSourceKind::TileFolder => Self::Folders,
            TileSourceKind::File => Self::Files,
        }
    }

    const fn order(self) -> u8 {
        match self {
            Self::Applications => 0,
            Self::Folders => 1,
            Self::Files => 2,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SearchEntry {
    pub tile_index: usize,
    pub title: String,
    pub kind: TileSourceKind,
    pub bucket: SearchBucket,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SearchGroup {
    pub bucket: SearchBucket,
    pub label: &'static str,
    pub entries: Vec<SearchEntry>,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct SearchResults {
    pub query: String,
    pub calc_result: Option<String>,
    pub best_match: Option<SearchEntry>,
    pub groups: Vec<SearchGroup>,
    pub recent: Vec<SearchEntry>,
}

impl SearchResults {
    #[must_use]
    pub fn has_query(&self) -> bool {
        !self.query.trim().is_empty()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        if self.has_query() {
            self.calc_result.is_none() && self.best_match.is_none() && self.groups.is_empty()
        } else {
            self.recent.is_empty()
        }
    }

    /// All keyboard-navigable rows in visual order: best match first, then
    /// application/folder/file groups, or recent items for an empty query.
    #[must_use]
    pub fn entries(&self) -> Vec<&SearchEntry> {
        if !self.has_query() {
            return self.recent.iter().collect();
        }
        let mut entries = Vec::new();
        let best_index = self.best_match.as_ref().map(|entry| entry.tile_index);
        if let Some(best) = &self.best_match {
            entries.push(best);
        }
        for group in &self.groups {
            entries.extend(
                group
                    .entries
                    .iter()
                    .filter(|entry| Some(entry.tile_index) != best_index),
            );
        }
        entries
    }

    #[must_use]
    pub fn result_count(&self) -> usize {
        self.entries().len()
    }

    #[must_use]
    pub fn selected_entry(&self, index: Option<usize>) -> Option<&SearchEntry> {
        index.and_then(|index| self.entries().into_iter().nth(index))
    }
}

fn entry(index: usize, board: &TileBoard) -> SearchEntry {
    let tile = &board.tiles[index];
    SearchEntry {
        tile_index: index,
        title: tile.display_title(),
        kind: tile.kind,
        bucket: SearchBucket::for_kind(tile.kind),
    }
}

fn score(board: &TileBoard, index: usize, query: &str) -> Option<u8> {
    let tile = &board.tiles[index];
    let title = tile.display_title().to_lowercase();
    let initials = search_initials(&tile.display_title());
    let query = query.to_lowercase();
    if title == query {
        Some(0)
    } else if initials == query {
        Some(1)
    } else if title.starts_with(&query) {
        Some(2)
    } else if initials.starts_with(&query) {
        Some(3)
    } else if title.contains(&query) {
        Some(4)
    } else if initials.contains(&query) {
        Some(5)
    } else {
        None
    }
}

/// Search root tiles by case-insensitive title substring and acronym initials.
#[must_use]
pub fn search_tiles(board: &TileBoard, query: &str) -> SearchResults {
    let trimmed = query.trim();
    if trimmed.is_empty() {
        return SearchResults {
            query: query.to_owned(),
            recent: recent_tiles(board),
            ..SearchResults::default()
        };
    }

    let (normalized_query, query_compact) = (
        trimmed.to_owned(),
        trimmed
            .chars()
            .filter(|value| !value.is_whitespace())
            .collect::<String>(),
    );
    let mut matches = Vec::new();
    for index in 0..board.tiles.len() {
        if let Some(score) = score(board, index, &query_compact) {
            let title = board.tiles[index].display_title();
            matches.push((score, index, title));
        }
    }
    matches.sort_by(
        |(left_score, left_index, left_title), (right_score, right_index, right_title)| {
            left_score
                .cmp(right_score)
                .then_with(|| natural_name_cmp(left_title, right_title))
                .then_with(|| left_index.cmp(right_index))
        },
    );

    let entries = matches
        .iter()
        .map(|(_, index, _)| entry(*index, board))
        .collect::<Vec<_>>();
    let best_match = entries.first().cloned();
    let mut groups = Vec::new();
    for bucket in [
        SearchBucket::Applications,
        SearchBucket::Folders,
        SearchBucket::Files,
    ] {
        let mut bucket_entries = entries
            .iter()
            .filter(|entry| entry.bucket == bucket)
            .cloned()
            .collect::<Vec<_>>();
        bucket_entries.sort_by(|left, right| {
            natural_name_cmp(&left.title, &right.title)
                .then_with(|| left.tile_index.cmp(&right.tile_index))
        });
        if !bucket_entries.is_empty() {
            groups.push(SearchGroup {
                bucket,
                label: bucket.label(),
                entries: bucket_entries,
            });
        }
    }
    groups.sort_by_key(|group| group.bucket.order());

    SearchResults {
        query: normalized_query,
        calc_result: evaluate_expression(trimmed),
        best_match,
        groups,
        recent: Vec::new(),
    }
}

/// Safe pure-Rust arithmetic evaluator for `+ - * / % ^ ( )`.
/// Requires at least one operator so plain numbers do not hijack tile search.
#[must_use]
pub fn evaluate_expression(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    let normalized = trimmed
        .replace('×', "*")
        .replace('÷', "/")
        .replace('−', "-");
    let bytes = normalized.as_bytes();
    let mut parser = ExprParser {
        bytes,
        pos: 0,
        saw_op: false,
    };
    let value = parser.parse_expr()?;
    parser.skip_ws();
    if parser.pos != bytes.len() || !parser.saw_op || !value.is_finite() {
        return None;
    }
    Some(format_calc_value(value))
}

fn format_calc_value(value: f64) -> String {
    let clean = if value.abs() < 1e-12 { 0.0 } else { value };
    if clean.fract().abs() < 1e-10 && clean.abs() < 1e15 {
        return format!("{}", clean.round() as i64);
    }
    let text = format!("{clean:.10}");
    let trimmed = text.trim_end_matches('0').trim_end_matches('.');
    if trimmed == "-0" {
        "0".to_owned()
    } else {
        trimmed.to_owned()
    }
}

struct ExprParser<'a> {
    bytes: &'a [u8],
    pos: usize,
    saw_op: bool,
}

impl ExprParser<'_> {
    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len() && self.bytes[self.pos].is_ascii_whitespace() {
            self.pos += 1;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.skip_ws();
        self.bytes.get(self.pos).copied()
    }

    fn parse_expr(&mut self) -> Option<f64> {
        let mut lhs = self.parse_term()?;
        while let Some(op @ (b'+' | b'-')) = self.peek() {
            self.pos += 1;
            self.saw_op = true;
            let rhs = self.parse_term()?;
            lhs = if op == b'+' { lhs + rhs } else { lhs - rhs };
        }
        Some(lhs)
    }

    fn parse_term(&mut self) -> Option<f64> {
        let mut lhs = self.parse_power()?;
        while let Some(op @ (b'*' | b'/' | b'%')) = self.peek() {
            self.pos += 1;
            self.saw_op = true;
            let rhs = self.parse_power()?;
            lhs = match op {
                b'*' => lhs * rhs,
                b'/' => {
                    if rhs == 0.0 {
                        return None;
                    }
                    lhs / rhs
                }
                _ => {
                    if rhs == 0.0 {
                        return None;
                    }
                    lhs % rhs
                }
            };
        }
        Some(lhs)
    }

    fn parse_power(&mut self) -> Option<f64> {
        let base = self.parse_unary()?;
        if self.peek() == Some(b'^') {
            self.pos += 1;
            self.saw_op = true;
            let exp = self.parse_power()?;
            let result = base.powf(exp);
            return result.is_finite().then_some(result);
        }
        Some(base)
    }

    fn parse_unary(&mut self) -> Option<f64> {
        match self.peek()? {
            b'+' => {
                self.pos += 1;
                self.saw_op = true;
                self.parse_unary()
            }
            b'-' => {
                self.pos += 1;
                self.saw_op = true;
                Some(-self.parse_unary()?)
            }
            _ => self.parse_primary(),
        }
    }

    fn parse_primary(&mut self) -> Option<f64> {
        if self.peek()? == b'(' {
            self.pos += 1;
            let val = self.parse_expr()?;
            if self.peek()? != b')' {
                return None;
            }
            self.pos += 1;
            return Some(val);
        }
        self.skip_ws();
        let start = self.pos;
        let mut has_digit = false;
        let mut has_dot = false;
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            if b.is_ascii_digit() {
                has_digit = true;
                self.pos += 1;
            } else if b == b'.' && !has_dot {
                has_dot = true;
                self.pos += 1;
            } else {
                break;
            }
        }
        if !has_digit {
            return None;
        }
        let slice = std::str::from_utf8(&self.bytes[start..self.pos]).ok()?;
        slice.parse::<f64>().ok()
    }
}

/// Return at most six root tiles ordered by their local last-opened timestamp.
#[must_use]
pub fn recent_tiles(board: &TileBoard) -> Vec<SearchEntry> {
    let mut opened = board
        .tiles
        .iter()
        .enumerate()
        .filter_map(|(index, tile)| tile.last_opened_unix_ms.map(|time| (time, index)))
        .collect::<Vec<_>>();
    opened.sort_by(|(left_time, left_index), (right_time, right_index)| {
        right_time
            .cmp(left_time)
            .then_with(|| {
                natural_name_cmp(
                    &board.tiles[*left_index].display_title(),
                    &board.tiles[*right_index].display_title(),
                )
            })
            .then_with(|| left_index.cmp(right_index))
    });
    opened
        .into_iter()
        .take(SEARCH_RECENT_LIMIT)
        .map(|(_, index)| entry(index, board))
        .collect()
}

#[must_use]
pub fn compare_recent_times(left: Option<u64>, right: Option<u64>) -> Ordering {
    match (left, right) {
        (Some(left), Some(right)) => right.cmp(&left),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tile_board::{Tile, TileSize};

    fn board() -> TileBoard {
        let mut board = TileBoard::default();
        let mut push = |kind, target: &str, title: &str, opened: Option<u64>| {
            let mut tile = Tile::new(kind, target, TileSize::Medium, "desktop");
            tile.title_override = Some(title.to_owned());
            tile.last_opened_unix_ms = opened;
            board.tiles.push(tile);
        };
        push(
            TileSourceKind::Application,
            r"C:\Apps\wechat.exe",
            "微信",
            Some(50),
        );
        push(
            TileSourceKind::Folder,
            r"C:\Projects",
            "项目资料",
            Some(100),
        );
        push(
            TileSourceKind::File,
            r"C:\Docs\Readme.txt",
            "Read Me",
            Some(75),
        );
        push(TileSourceKind::File, r"C:\Docs\Report.pdf", "Report", None);
        board
    }

    #[test]
    fn case_insensitive_title_substring_matches() {
        let results = search_tiles(&board(), "rep");
        assert!(
            results
                .entries()
                .iter()
                .any(|entry| entry.title == "Report")
        );
        let results = search_tiles(&board(), "READ");
        assert!(
            results
                .entries()
                .iter()
                .any(|entry| entry.title == "Read Me")
        );
    }

    #[test]
    fn chinese_pinyin_initials_find_wechat() {
        let results = search_tiles(&board(), "wx");
        assert_eq!(
            results
                .best_match
                .as_ref()
                .map(|entry| entry.title.as_str()),
            Some("微信")
        );
    }

    #[test]
    fn keyboard_entries_do_not_repeat_the_best_match() {
        let results = search_tiles(&board(), "wx");
        let entries = results.entries();
        assert_eq!(
            entries.iter().filter(|entry| entry.title == "微信").count(),
            1
        );
        assert_eq!(results.result_count(), entries.len());
    }

    #[test]
    fn results_are_grouped_application_folder_file_with_a_best_match() {
        let results = search_tiles(&board(), "r");
        assert!(results.best_match.is_some());
        let labels = results
            .groups
            .iter()
            .map(|group| group.label)
            .collect::<Vec<_>>();
        let positions = labels
            .iter()
            .enumerate()
            .map(|(index, label)| (label, index))
            .collect::<std::collections::HashMap<_, _>>();
        if let (Some(app), Some(folder), Some(file)) = (
            positions.get(&"应用"),
            positions.get(&"文件夹"),
            positions.get(&"文件"),
        ) {
            assert!(app < folder && folder < file);
        }
        assert!(
            labels
                .iter()
                .all(|label| ["应用", "文件夹", "文件"].contains(label))
        );
    }

    #[test]
    fn empty_query_returns_six_most_recent_at_most() {
        let mut board = board();
        for index in 0..8 {
            let mut tile = Tile::new(
                TileSourceKind::File,
                format!(r"C:\extra\{index}.txt"),
                TileSize::Medium,
                "desktop",
            );
            tile.last_opened_unix_ms = Some(index as u64 + 1);
            board.tiles.push(tile);
        }
        let results = search_tiles(&board, "   ");
        assert_eq!(results.recent.len(), SEARCH_RECENT_LIMIT);
        assert_eq!(results.recent[0].title, "项目资料");
        assert!(
            results
                .recent
                .iter()
                .all(|entry| entry.tile_index < board.tiles.len())
        );
    }

    #[test]
    fn no_match_is_reported_without_fabricating_results() {
        let results = search_tiles(&board(), "definitely-not-present");
        assert!(results.is_empty());
        assert!(results.best_match.is_none());
        assert!(results.groups.is_empty());
    }

    #[test]
    fn evaluate_expression_supports_arithmetic_precedence_and_rejects_plain_text() {
        assert_eq!(evaluate_expression("1 + 2 * 3"), Some("7".to_owned()));
        assert_eq!(evaluate_expression("(1 + 2) * 3"), Some("9".to_owned()));
        assert_eq!(evaluate_expression("2^10"), Some("1024".to_owned()));
        assert_eq!(evaluate_expression("10 % 3"), Some("1".to_owned()));
        assert_eq!(evaluate_expression("7 / 2"), Some("3.5".to_owned()));
        assert_eq!(evaluate_expression("-5 + 12"), Some("7".to_owned()));
        assert_eq!(evaluate_expression("2024"), None);
        assert_eq!(evaluate_expression("10 / 0"), None);
        assert_eq!(evaluate_expression("chrome"), None);
        let res = search_tiles(&board(), "12 * 12");
        assert_eq!(res.calc_result.as_deref(), Some("144"));
        assert!(!res.is_empty());
    }
}
