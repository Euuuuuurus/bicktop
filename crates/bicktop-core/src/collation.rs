//! Windows character-group lookup used by search initials and list grouping.

use windows::Globalization::Collation::CharacterGroupings;
use windows::core::HSTRING;

/// Unicode CJK ranges covering names grouped by the Chinese pinyin initial.
fn is_han(character: char) -> bool {
    matches!(
        u32::from(character),
        0x3400..=0x4DBF
            | 0x4E00..=0x9FFF
            | 0xF900..=0xFAFF
            | 0x20000..=0x2A6DF
            | 0x2A700..=0x2EBEF
            | 0x30000..=0x323AF
    )
}

fn normalize_lookup(raw: &str, character: char) -> String {
    let raw = raw.trim();
    let candidate = raw.strip_prefix("拼音").unwrap_or(raw);
    if let Some(letter) = candidate.chars().find(|value| value.is_ascii_alphabetic()) {
        return letter.to_ascii_uppercase().to_string();
    }
    if raw == "#" || raw == "＃" {
        return "#".to_owned();
    }
    if character.is_ascii_alphabetic() {
        return character.to_ascii_uppercase().to_string();
    }
    "#".to_owned()
}

fn lookup(groupings: &CharacterGroupings, character: char) -> String {
    let value = HSTRING::from(character.to_string());
    match groupings.Lookup(&value) {
        Ok(result) => normalize_lookup(&result.to_string_lossy(), character),
        Err(_) => {
            if character.is_ascii_alphabetic() {
                character.to_ascii_uppercase().to_string()
            } else {
                "#".to_owned()
            }
        }
    }
}

/// Return the Win10 list group for one character (`A`–`Z` or `#`).
#[must_use]
pub fn list_group_for_char(character: char) -> String {
    if character.is_whitespace() {
        return "#".to_owned();
    }
    match CharacterGroupings::new() {
        Ok(groupings) => lookup(&groupings, character),
        Err(_) => {
            if character.is_ascii_alphabetic() {
                character.to_ascii_uppercase().to_string()
            } else {
                "#".to_owned()
            }
        }
    }
}

/// Return the first non-whitespace character's Win10 list group.
#[must_use]
pub fn list_group_for_text(text: &str) -> String {
    let Some(character) = text.chars().find(|value| !value.is_whitespace()) else {
        return "#".to_owned();
    };
    let Ok(groupings) = CharacterGroupings::new() else {
        return if character.is_ascii_alphabetic() {
            character.to_ascii_uppercase().to_string()
        } else {
            "#".to_owned()
        };
    };
    lookup(&groupings, character)
}

/// Build a lower-case acronym for search: each CJK character contributes one
/// pinyin initial, while Latin/digit words contribute their first character.
#[must_use]
pub fn search_initials(text: &str) -> String {
    let Ok(groupings) = CharacterGroupings::new() else {
        return text
            .chars()
            .filter(|value| value.is_ascii_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect();
    };

    let mut initials = String::new();
    let mut inside_latin_word = false;
    for character in text.chars() {
        if character.is_whitespace() || !character.is_alphanumeric() {
            inside_latin_word = false;
            continue;
        }
        if is_han(character) {
            initials.push_str(&lookup(&groupings, character).to_lowercase());
            inside_latin_word = false;
        } else if !inside_latin_word {
            initials.push_str(&lookup(&groupings, character).to_lowercase());
            inside_latin_word = true;
        }
    }
    initials
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_collation_groups_chinese_by_pinyin_and_digits_as_hash() {
        assert_eq!(list_group_for_char('微'), "W");
        assert_eq!(list_group_for_char('信'), "X");
        assert_eq!(list_group_for_char('7'), "#");
        assert_eq!(list_group_for_char('#'), "#");
        assert_eq!(list_group_for_text("微信"), "W");
        assert_eq!(list_group_for_text("7-Zip"), "#");
    }

    #[test]
    fn search_initials_cover_chinese_and_latin_words() {
        assert_eq!(search_initials("微信"), "wx");
        assert_eq!(search_initials("Visual Studio Code"), "vsc");
        assert_eq!(search_initials("7-Zip"), "#z");
    }
}
