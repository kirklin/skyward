//! One line of text as a field holds it while it is typed: the text, where
//! its cursor stands, and how far a field too narrow for it has scrolled.

use std::ops::Deref;

/// A line of text being typed. Its cursor and its scroll count characters.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Line {
    text: String,
    /// How many characters stand before the cursor.
    caret: usize,
    /// The first character a field too narrow for the text shows, as it
    /// stood when the cursor was last put by a finger; a field showing the
    /// line moves on from it by `window`.
    first: usize,
}

impl Line {
    /// Characters before the cursor.
    pub fn caret(&self) -> usize {
        self.caret
    }

    /// The first character shown when the cursor was last put by a finger.
    pub fn first(&self) -> usize {
        self.first
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// How many characters the line holds.
    pub fn count(&self) -> usize {
        self.text.chars().count()
    }

    /// Where character `k` starts in the text, in bytes.
    fn byte(&self, k: usize) -> usize {
        self.text.char_indices().nth(k).map_or(self.text.len(), |(at, _)| at)
    }

    /// The characters from `from` up to `to`.
    pub fn span(&self, from: usize, to: usize) -> &str {
        &self.text[self.byte(from)..self.byte(to)]
    }

    /// Type `ch` where the cursor stands, which then stands after it.
    pub fn insert(&mut self, ch: char) {
        let at = self.byte(self.caret);
        self.text.insert(at, ch);
        self.caret += 1;
    }

    /// Take away the character before the cursor; at the line's start
    /// there is none. Tells whether one was taken.
    pub fn backspace(&mut self) -> bool {
        if self.caret == 0 {
            return false;
        }
        let at = self.byte(self.caret - 1);
        self.text.remove(at);
        self.caret -= 1;
        self.first = self.first.min(self.caret);
        true
    }

    /// Put the cursor before character `caret`, in a field showing the
    /// line from character `first` on.
    pub fn place(&mut self, caret: usize, first: usize) {
        self.caret = caret.min(self.count());
        self.first = first.min(self.caret);
    }

    pub fn clear(&mut self) {
        *self = Line::default();
    }

    /// The text, leaving the line empty.
    pub fn take(&mut self) -> String {
        std::mem::take(self).text
    }

    /// The line as a field that hides what is typed shows it: a dot for
    /// each character, the cursor and the scroll where they are.
    pub fn masked(&self) -> Line {
        Line { text: "•".repeat(self.count()), caret: self.caret, first: self.first }
    }
}

/// A line holding `text`, the cursor after it.
impl From<String> for Line {
    fn from(text: String) -> Line {
        let caret = text.chars().count();
        Line { text, caret, first: 0 }
    }
}

impl From<&str> for Line {
    fn from(text: &str) -> Line {
        Line::from(text.to_string())
    }
}

impl Deref for Line {
    type Target = str;

    fn deref(&self) -> &str {
        &self.text
    }
}

impl PartialEq<str> for Line {
    fn eq(&self, other: &str) -> bool {
        self.text == other
    }
}

impl PartialEq<&str> for Line {
    fn eq(&self, other: &&str) -> bool {
        self.text == *other
    }
}

impl PartialEq<String> for Line {
    fn eq(&self, other: &String) -> bool {
        self.text == *other
    }
}

impl std::fmt::Display for Line {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str(&self.text)
    }
}

/// The characters a field shows of a line of `count` characters, from the
/// first to one past the last, when the cursor stands before character
/// `caret` and the field last showed the line from character `first` on;
/// `fits` tells whether the characters from one place to another fit the
/// field. The cursor is always among them; the field moves no further from
/// `first` than that takes, and leaves no room empty after the line's end
/// while characters before the first one shown could fill it.
pub fn window(count: usize, caret: usize, first: usize, fits: impl Fn(usize, usize) -> bool) -> (usize, usize) {
    // The earliest character each stretch can start at and still fit.
    let earliest = |to: usize| (0..=to).find(|&from| fits(from, to)).unwrap_or(to);
    let least = earliest(caret);
    let from = first.min(earliest(count)).min(caret).max(least);
    let to = (from..=count).rev().find(|&to| fits(from, to)).unwrap_or(from);
    (from, to.max(caret))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_goes_where_the_cursor_stands_and_backspace_takes_what_is_before_it() {
        let mut line = Line::from("boot.img");
        assert_eq!((line.as_str(), line.caret()), ("boot.img", 8), "the cursor starts after the text");
        line.place(4, 0);
        line.insert('_');
        line.insert('a');
        assert_eq!((line.as_str(), line.caret()), ("boot_a.img", 6));
        assert!(line.backspace());
        assert_eq!((line.as_str(), line.caret()), ("boot_.img", 5));
        line.place(0, 0);
        assert!(!line.backspace(), "nothing stands before the line's start");
        assert_eq!(line, "boot_.img");
    }

    #[test]
    fn the_cursor_counts_characters_of_any_width() {
        let mut line = Line::from("备份é");
        line.place(1, 0);
        line.insert('新');
        assert_eq!((line.as_str(), line.caret()), ("备新份é", 2));
        line.place(4, 0);
        assert!(line.backspace());
        assert_eq!(line, "备新份");
        assert_eq!(line.masked(), Line { text: "•••".into(), caret: 3, first: 0 });
    }

    #[test]
    fn a_cursor_put_past_the_end_stands_at_the_end_and_a_taken_line_is_empty() {
        let mut line = Line::from("ab");
        line.place(9, 5);
        assert_eq!((line.caret(), line.first()), (2, 2));
        assert_eq!(line.take(), "ab");
        assert_eq!((line.as_str(), line.caret(), line.first()), ("", 0, 0));
    }

    /// A field that holds ten characters of any kind.
    fn ten(from: usize, to: usize) -> bool {
        to - from <= 10
    }

    #[test]
    fn a_line_that_fits_shows_whole() {
        assert_eq!(window(6, 6, 0, ten), (0, 6));
        assert_eq!(window(6, 2, 0, ten), (0, 6));
        assert_eq!(window(0, 0, 0, ten), (0, 0));
    }

    #[test]
    fn a_long_line_typed_at_its_end_shows_its_end() {
        assert_eq!(window(25, 25, 0, ten), (15, 25));
        assert_eq!(window(26, 26, 15, ten), (16, 26));
    }

    #[test]
    fn a_cursor_put_inside_what_shows_moves_nothing() {
        assert_eq!(window(25, 18, 15, ten), (15, 25));
        assert_eq!(window(25, 15, 15, ten), (15, 25));
        assert_eq!(window(25, 12, 8, ten), (8, 18));
    }

    #[test]
    fn a_cursor_before_what_shows_brings_the_field_back_to_it() {
        assert_eq!(window(25, 3, 8, ten), (3, 13));
        assert_eq!(window(25, 0, 15, ten), (0, 10));
    }

    #[test]
    fn a_line_cut_short_fills_the_field_from_before() {
        // Fifteen of twenty-five characters are gone: what is left shows
        // whole rather than from where the longer line stood.
        assert_eq!(window(10, 10, 15, ten), (0, 10));
        assert_eq!(window(14, 14, 15, ten), (4, 14));
    }
}
