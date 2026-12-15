//! Switching off, for a measurement, what the recovery does to go faster:
//! the words in `/tmp/skyward-off`, which lives in memory and is gone at
//! the next start. Without the file everything is on.

use std::fs;

/// Where the words are read from.
const FILE: &str = "/tmp/skyward-off";

/// Whether `what` is switched off for now.
pub fn switched_off(what: &str) -> bool {
    fs::read_to_string(FILE).is_ok_and(|words| listed(&words, what))
}

/// Where what is tried for a measurement is read from: `key=value` words.
const TRY: &str = "/tmp/skyward-try";

/// The value `key` is tried with, or whether it is named at all (`""`).
pub fn tried(key: &str) -> Option<String> {
    fs::read_to_string(TRY).ok().and_then(|words| value(&words, key))
}

/// What `words` give `key`: the text after `key=`, or `""` for `key` alone.
fn value(words: &str, key: &str) -> Option<String> {
    words.split(|c: char| c.is_whitespace() || c == ',').find_map(|w| match w.split_once('=') {
        Some((k, v)) if k == key => Some(v.to_string()),
        None if w == key => Some(String::new()),
        _ => None,
    })
}

/// Whether `words`, split at white space and commas, names `what`.
fn listed(words: &str, what: &str) -> bool {
    words.split(|c: char| c.is_whitespace() || c == ',').any(|w| w == what)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_are_matched_whole_whatever_separates_them() {
        assert!(listed("ufs readahead\n", "readahead"));
        assert!(listed("pump,ufs", "ufs"));
        assert!(!listed("ufsx readaheads", "ufs"));
        assert!(!listed("", "pump"));
    }

    #[test]
    fn tried_values_are_found_by_their_key() {
        assert_eq!(value("ahead=32 batch\n", "ahead").as_deref(), Some("32"));
        assert_eq!(value("ahead=32 batch\n", "batch").as_deref(), Some(""));
        assert_eq!(value("aheads=3", "ahead"), None);
    }
}
