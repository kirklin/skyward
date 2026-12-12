//! The editor page: a text file's lines, the cursor among them and what is
//! selected, every change kept to undo and redo, what a search finds, and
//! how far down the rows the lines wrap to the view stands. The lines wrap
//! at the card's width beside their numbers, each character taking the
//! columns a terminal gives it, and the file is written back with the line
//! endings it had and every byte it held that is not text.

use crate::line::Line;
use unicode_width::UnicodeWidthChar;

mod view;

pub use view::*;

/// The most of a file the editor takes.
pub const MAX_BYTES: u64 = 16 << 20;

/// The columns from one tab stop to the next.
const TAB: usize = 4;

/// The characters that stand for the bytes 0x80 to 0xff of a file where
/// they are not UTF-8, counted from this one: a private range no text is
/// written in.
const STRAY: u32 = 0xef00;

/// A place in the text: a line, and how many characters into it.
pub type Pos = (usize, usize);

/// A key of the editor's two rows above the keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditKey {
    Undo,
    Redo,
    /// Open the bar that finds and replaces.
    Find,
    /// To the start of the file, and to its end.
    Top,
    Bottom,
    PageUp,
    PageDown,
    /// Put the keyboard away, for the text to take its room.
    HideKeys,
    Tab,
    /// To the start of the line, and to its end.
    Home,
    End,
    Left,
    Up,
    Down,
    Right,
    /// Take away the character after the cursor.
    Delete,
}

/// The keys of the two rows, in the order each row shows them.
pub const KEYS: [[EditKey; 8]; 2] = [
    [EditKey::Undo, EditKey::Redo, EditKey::Find, EditKey::Top, EditKey::PageUp, EditKey::PageDown, EditKey::Bottom, EditKey::HideKeys],
    [EditKey::Tab, EditKey::Home, EditKey::Left, EditKey::Up, EditKey::Down, EditKey::Right, EditKey::End, EditKey::Delete],
];

/// What a control of the editor page that is not a key does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditAct {
    Cut,
    Copy,
    Paste,
    SelectAll,
    /// Open the list of what else can be done, under the bar's round
    /// button.
    Menu,
    /// Open the bar that finds and replaces, and the one that goes to a
    /// line by its number.
    Find,
    Goto,
    /// Go to the line whose number the bar holds.
    Go,
    /// Go to the match before, and to the one after.
    Prev,
    Next,
    /// Replace the match selected, and every match.
    Replace,
    ReplaceAll,
    /// Close the bar open above the keyboard.
    CloseBar,
    /// Type into this field of the bar that finds and replaces.
    Into(Field),
}

/// A field of the bar that finds and replaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Query,
    With,
}

/// The bar open above the keyboard in place of the editor's keys.
#[derive(Clone, Debug, PartialEq)]
pub enum Bar {
    /// Finding `query` and replacing it with `with`, the keyboard typing
    /// into `field`; `hits` are the matches, each a line and the
    /// characters of it from one place to another.
    Find { query: Line, with: Line, field: Field, hits: Vec<(usize, usize, usize)> },
    /// Going to the line whose number is typed.
    Goto { line: Line },
}

/// The cursor and the other end of what is selected.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Mark {
    cursor: Pos,
    anchor: Option<Pos>,
}

/// What kind of typing a change was: one of the same kind next to it joins
/// it, to be undone together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Typed,
    Erased,
    Deleted,
    Other,
}

/// A change to the text, kept to undo and redo: from `at`, `removed` gave
/// way to `inserted`, line breaks written as `\n` in both.
#[derive(Clone, Debug, PartialEq)]
struct Change {
    at: Pos,
    removed: String,
    inserted: String,
    kind: Kind,
    before: Mark,
    after: Mark,
    /// The text's revision before the change and after it.
    rev: (u64, u64),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Editor {
    /// Where the file is.
    pub path: String,
    lines: Vec<String>,
    /// The file's lines all ended in CR LF.
    crlf: bool,
    /// The file held bytes that are not UTF-8, which the characters from
    /// [`STRAY`] stand for.
    stray: bool,
    /// How many rows each line wraps to.
    rows: Vec<usize>,
    /// The columns the card holds, those of them the line numbers take,
    /// and those left to the text.
    width: usize,
    gutter: usize,
    cols: usize,
    /// The cursor: its line, and how many characters into it.
    line: usize,
    at: usize,
    /// The cursor stands at the end of the row before, where its place is
    /// also the start of the next: past the end of a row the line wraps
    /// after.
    tail: bool,
    /// The column moving up and down keeps to, from where the cursor was
    /// last put along a row.
    goal: Option<usize>,
    /// The other end of what is selected, from the cursor.
    anchor: Option<Pos>,
    /// The first row in view, and how many the view shows.
    top: usize,
    view: usize,
    undo: Vec<Change>,
    redo: Vec<Change>,
    /// The revision the text stands at, the one it was read or last saved
    /// at, and the next a change takes.
    rev: u64,
    saved: u64,
    next: u64,
    /// The next change may join the last, typed right after it.
    join: bool,
    /// The keyboard is up, with the editor's keys above it.
    pub keys: bool,
    /// What can be done with the selection, or at the cursor, is offered
    /// beside it.
    pub bubble: bool,
    /// The list of what else can be done is open under the bar's button.
    pub menu: bool,
    /// The bar open in place of the editor's keys.
    pub bar: Option<Bar>,
}

/// The byte a character stands for, where the file held it outside text.
fn stray(ch: char) -> Option<u8> {
    let n = ch as u32;
    (STRAY + 0x80..=STRAY + 0xff).contains(&n).then(|| (n - STRAY) as u8)
}

/// How many columns `ch` takes from column `x` of a row: a tab to the next
/// stop, a control character two, shown as `^` and a letter, a byte that
/// is not text four, shown as its two hex digits in angle brackets, a
/// character a terminal draws wide two, any other one.
pub fn advance(ch: char, x: usize) -> usize {
    match ch {
        '\t' => TAB - x % TAB,
        c if c.is_control() => 2,
        c if stray(c).is_some() => 4,
        c => c.width().unwrap_or(1).max(1),
    }
}

/// What a character that is not drawn as itself shows as: `^M` for a
/// carriage return, `^[` for escape, `^?` for delete, and `<ff>` for the
/// byte 0xff where it is not text.
fn notation(ch: char) -> Option<String> {
    if let Some(byte) = stray(ch) {
        return Some(format!("<{byte:02x}>"));
    }
    ch.is_control().then(|| {
        let letter = char::from_u32((ch as u32 & 0x7f) ^ 0x40).expect("seven bits make a character");
        format!("^{letter}")
    })
}

/// Where each row of `line` starts, by character, wrapped at `cols`: a
/// character goes to the next row where it would reach past the last
/// column.
fn breaks(line: &str, cols: usize) -> Vec<usize> {
    let mut out = vec![0];
    let mut x = 0;
    for (n, ch) in line.chars().enumerate() {
        if x > 0 && x + advance(ch, x) > cols {
            out.push(n);
            x = 0;
        }
        x += advance(ch, x);
    }
    out
}

/// The byte where character `at` of `line` starts, or its end.
fn byte(line: &str, at: usize) -> usize {
    line.char_indices().nth(at).map_or(line.len(), |(i, _)| i)
}

/// How many columns the numbers of `lines` lines take, the gap after them
/// counted in.
fn gutter(lines: usize) -> usize {
    lines.to_string().len().max(2) + 1
}

/// Where text put in at `at` ends.
fn end_of(at: Pos, text: &str) -> Pos {
    match text.rsplit_once('\n') {
        Some((before, last)) => (at.0 + before.matches('\n').count() + 1, last.chars().count()),
        None => (at.0, at.1 + text.chars().count()),
    }
}

/// Whether a word goes on through `ch`.
fn in_word(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

/// The text `bytes` hold, and whether some of them are not UTF-8, each of
/// which a character from [`STRAY`] stands for. None for what is no text
/// file: it holds a zero byte, or holds those characters as well as bytes
/// they would stand for.
fn decode(bytes: &[u8]) -> Option<(String, bool)> {
    if bytes.contains(&0) {
        return None;
    }
    let mut text = String::with_capacity(bytes.len());
    let mut strays = false;
    for chunk in bytes.utf8_chunks() {
        text.push_str(chunk.valid());
        for &b in chunk.invalid() {
            strays = true;
            text.push(char::from_u32(STRAY + b as u32).expect("the private range holds characters"));
        }
    }
    let genuine = strays && bytes.utf8_chunks().any(|chunk| chunk.valid().chars().any(|ch| stray(ch).is_some()));
    (!genuine).then_some((text, strays))
}

impl Editor {
    /// The file at `path` holding `bytes`, wrapped for a card `width`
    /// columns wide and seen `view` rows at a time, the cursor at its
    /// start; none if what it holds is not text.
    pub fn open(path: String, bytes: &[u8], width: usize, view: usize) -> Option<Editor> {
        let (text, strays) = decode(bytes)?;
        Some(Editor { stray: strays, ..Editor::new(path, &text, width, view) })
    }

    /// The file at `path` holding `text`.
    pub fn new(path: String, text: &str, width: usize, view: usize) -> Editor {
        let crlf = text.contains("\r\n") && text.matches('\n').count() == text.matches("\r\n").count();
        let lines: Vec<String> = text.split(if crlf { "\r\n" } else { "\n" }).map(str::to_string).collect();
        let mut ed = Editor {
            path,
            lines,
            crlf,
            stray: false,
            rows: Vec::new(),
            width,
            gutter: 0,
            cols: 0,
            line: 0,
            at: 0,
            tail: false,
            goal: None,
            anchor: None,
            top: 0,
            view,
            undo: Vec::new(),
            redo: Vec::new(),
            rev: 0,
            saved: 0,
            next: 1,
            join: false,
            keys: false,
            bubble: false,
            menu: false,
            bar: None,
        };
        ed.rewrap();
        ed
    }

    /// Wrap every line again, at the width the line numbers leave.
    fn rewrap(&mut self) {
        self.gutter = gutter(self.lines.len());
        self.cols = self.width.saturating_sub(self.gutter).max(1);
        self.rows = self.lines.iter().map(|l| breaks(l, self.cols).len()).collect();
    }

    /// The card is `width` columns wide and shows `view` rows: wrap to it.
    /// A cursor that was in view stays in view; a view scrolled away from
    /// it stays where it was read.
    pub fn resize(&mut self, width: usize, view: usize) {
        let (row, _) = self.cursor();
        let seen = (self.top..self.top + self.view).contains(&row);
        if width != self.width {
            self.width = width;
            self.rewrap();
        }
        self.view = view;
        self.scroll(0);
        if seen {
            self.follow();
        }
    }

    /// The card shows `view` rows, as wide as it was.
    pub fn set_view(&mut self, view: usize) {
        self.resize(self.width, view);
    }

    /// The text as it stands, the bytes that are not text as the
    /// characters that stand for them.
    pub fn text(&self) -> String {
        self.lines.join(if self.crlf { "\r\n" } else { "\n" })
    }

    /// The file as it is to be written.
    pub fn bytes(&self) -> Vec<u8> {
        let text = self.text();
        if !self.stray {
            return text.into_bytes();
        }
        let mut out = Vec::with_capacity(text.len());
        let mut buf = [0u8; 4];
        for ch in text.chars() {
            match stray(ch) {
                Some(b) => out.push(b),
                None => out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes()),
            }
        }
        out
    }

    /// Whether the file held bytes that are not UTF-8.
    pub fn strays(&self) -> bool {
        self.stray
    }

    /// Changed since it was read or last saved.
    pub fn changed(&self) -> bool {
        self.rev != self.saved
    }

    /// The file was written as it stands.
    pub fn saved(&mut self) {
        self.saved = self.rev;
        self.join = false;
    }

    /// Whether a change waits to be undone, and one to be done again.
    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    /// How many lines the text has.
    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    /// The columns the line numbers take, and those the text wraps at.
    pub fn gutter(&self) -> usize {
        self.gutter
    }

    pub fn cols(&self) -> usize {
        self.cols
    }

    /// The first row in view, how many the view shows, and how many the
    /// text wraps to.
    pub fn top(&self) -> usize {
        self.top
    }

    pub fn view(&self) -> usize {
        self.view
    }

    pub fn total(&self) -> usize {
        self.rows.iter().sum()
    }

    /// Where the cursor is: its line and how many characters into it.
    pub fn at(&self) -> Pos {
        (self.line, self.at)
    }

    fn len(&self, line: usize) -> usize {
        self.lines[line].chars().count()
    }

    /// The end of the text.
    fn last(&self) -> Pos {
        let line = self.lines.len() - 1;
        (line, self.len(line))
    }

    /// The row of the first row of `line`.
    fn first_row(&self, line: usize) -> usize {
        self.rows[..line].iter().sum()
    }

    /// The line holding `row`, and which of its rows that is; past the last
    /// row, the last line's last row.
    fn line_of(&self, row: usize) -> (usize, usize) {
        let mut first = 0;
        for (line, &n) in self.rows.iter().enumerate() {
            if row < first + n {
                return (line, row - first);
            }
            first += n;
        }
        let last = self.lines.len() - 1;
        (last, self.rows[last] - 1)
    }

    /// The row and column of `pos`; `tail` puts a place where a line wraps
    /// at the end of the row before.
    fn spot(&self, pos: Pos, tail: bool) -> (usize, usize) {
        let text = &self.lines[pos.0];
        let b = breaks(text, self.cols);
        let mut r = b.partition_point(|&s| s <= pos.1) - 1;
        if tail && r > 0 && b[r] == pos.1 {
            r -= 1;
        }
        let mut x = 0;
        for ch in text.chars().skip(b[r]).take(pos.1 - b[r]) {
            x += advance(ch, x);
        }
        (self.first_row(pos.0) + r, x)
    }

    /// The cursor's row and column.
    pub fn cursor(&self) -> (usize, usize) {
        self.spot((self.line, self.at), self.tail)
    }

    /// The rows in view: each one's line, where in the line it starts by
    /// character, and its text.
    pub fn visible(&self) -> Vec<(usize, usize, &str)> {
        let end = self.top + self.view;
        let mut out = Vec::new();
        let mut row = 0;
        for (line, text) in self.lines.iter().enumerate() {
            if row >= end {
                break;
            }
            if row + self.rows[line] > self.top {
                let b = breaks(text, self.cols);
                for (r, &start) in b.iter().enumerate() {
                    if (self.top..end).contains(&(row + r)) {
                        let stop = b.get(r + 1).map_or(text.len(), |&s| byte(text, s));
                        out.push((line, start, &text[byte(text, start)..stop]));
                    }
                }
            }
            row += self.rows[line];
        }
        out
    }

    /// What is selected, from its start to its end; none while nothing is.
    pub fn selection(&self) -> Option<(Pos, Pos)> {
        let (cursor, anchor) = ((self.line, self.at), self.anchor?);
        (cursor != anchor).then(|| (cursor.min(anchor), cursor.max(anchor)))
    }

    /// The text selected.
    pub fn selected(&self) -> Option<String> {
        self.selection().map(|(from, to)| self.slice(from, to))
    }

    /// Whether all of the text is selected.
    pub fn all_selected(&self) -> bool {
        self.selection() == Some(((0, 0), self.last())) || self.last() == (0, 0)
    }

    /// The rows and columns the selection starts and ends at.
    pub fn selection_spots(&self) -> Option<((usize, usize), (usize, usize))> {
        let (from, to) = self.selection()?;
        Some((self.spot(from, false), self.spot(to, true)))
    }

    /// The text from `from` to `to`, its line breaks as `\n`.
    fn slice(&self, from: Pos, to: Pos) -> String {
        if from.0 == to.0 {
            let text = &self.lines[from.0];
            return text[byte(text, from.1)..byte(text, to.1)].to_string();
        }
        let first = &self.lines[from.0];
        let mut out = first[byte(first, from.1)..].to_string();
        for line in &self.lines[from.0 + 1..to.0] {
            out.push('\n');
            out.push_str(line);
        }
        let last = &self.lines[to.0];
        out.push('\n');
        out.push_str(&last[..byte(last, to.1)]);
        out
    }

    /// Put `text` in place of what stands from `from` to `to`; returns
    /// where it ends.
    fn splice(&mut self, from: Pos, to: Pos, text: &str) -> Pos {
        let head = &self.lines[from.0];
        let head = head[..byte(head, from.1)].to_string();
        let tail = &self.lines[to.0];
        let tail = tail[byte(tail, to.1)..].to_string();
        let mut put: Vec<String> = text.split('\n').map(str::to_string).collect();
        let end = end_of(from, text);
        put[0].insert_str(0, &head);
        put.last_mut().expect("a split gives a piece at least").push_str(&tail);
        let rows: Vec<usize> = put.iter().map(|l| breaks(l, self.cols).len()).collect();
        self.lines.splice(from.0..=to.0, put);
        self.rows.splice(from.0..=to.0, rows);
        if gutter(self.lines.len()) != self.gutter {
            self.rewrap();
        }
        end
    }

    fn mark(&self) -> Mark {
        Mark { cursor: (self.line, self.at), anchor: self.anchor }
    }

    fn set_mark(&mut self, mark: Mark) {
        (self.line, self.at) = mark.cursor;
        self.anchor = mark.anchor;
        self.tail = false;
        self.goal = None;
    }

    /// Put `text` in place of what stands from `from` to `to`, the cursor
    /// after it, and keep the change to undo.
    fn edit(&mut self, from: Pos, to: Pos, text: &str, kind: Kind) {
        let removed = self.slice(from, to);
        if removed.is_empty() && text.is_empty() {
            return;
        }
        let before = self.mark();
        let end = self.splice(from, to, text);
        self.set_mark(Mark { cursor: end, anchor: None });
        let after = self.mark();
        let rev = self.next;
        self.next += 1;
        let joins = |last: &Change| {
            last.kind == kind
                && match kind {
                    // A word typed after a gap is undone apart from what
                    // was typed before the gap.
                    Kind::Typed => {
                        let new_word = last.inserted.ends_with(char::is_whitespace) && !text.starts_with(char::is_whitespace);
                        removed.is_empty() && end_of(last.at, &last.inserted) == from && !new_word
                    }
                    Kind::Erased => last.inserted.is_empty() && last.at == to,
                    Kind::Deleted => last.inserted.is_empty() && last.at == from,
                    Kind::Other => false,
                }
        };
        match self.undo.last_mut().filter(|last| self.join && joins(last)) {
            Some(last) => {
                match kind {
                    Kind::Typed => last.inserted.push_str(text),
                    Kind::Erased => {
                        last.removed.insert_str(0, &removed);
                        last.at = from;
                    }
                    Kind::Deleted => last.removed.push_str(&removed),
                    Kind::Other => unreachable!("only typing joins"),
                }
                last.after = after;
                last.rev.1 = rev;
            }
            None => self.undo.push(Change { at: from, removed, inserted: text.to_string(), kind, before, after, rev: (self.rev, rev) }),
        }
        self.rev = rev;
        self.redo.clear();
        self.join = true;
        self.bubble = false;
        self.follow();
    }

    /// Take back the last change; whether there was one.
    pub fn undo(&mut self) -> bool {
        let Some(change) = self.undo.pop() else { return false };
        self.splice(change.at, end_of(change.at, &change.inserted), &change.removed);
        self.set_mark(change.before);
        self.rev = change.rev.0;
        self.redo.push(change);
        self.settled();
        true
    }

    /// Make the change last taken back again; whether there was one.
    pub fn redo(&mut self) -> bool {
        let Some(change) = self.redo.pop() else { return false };
        self.splice(change.at, end_of(change.at, &change.removed), &change.inserted);
        self.set_mark(change.after);
        self.rev = change.rev.1;
        self.undo.push(change);
        self.settled();
        true
    }

    /// The cursor was put somewhere: what is typed next is a change of its
    /// own, and the view shows where the cursor is.
    fn settled(&mut self) {
        self.join = false;
        self.bubble = false;
        self.follow();
    }

    /// Where typing goes: in place of the selection, or at the cursor.
    fn target(&self) -> (Pos, Pos) {
        self.selection().unwrap_or(((self.line, self.at), (self.line, self.at)))
    }

    /// Type `ch` at the cursor, in place of what is selected.
    pub fn insert(&mut self, ch: char) {
        let (from, to) = self.target();
        let mut buf = [0u8; 4];
        self.edit(from, to, ch.encode_utf8(&mut buf), Kind::Typed);
    }

    /// Break the line at the cursor; the new line starts as far in as the
    /// line broken does.
    pub fn newline(&mut self) {
        let (from, to) = self.target();
        let indent: String = self.lines[from.0].chars().take(from.1).take_while(|&ch| ch == ' ' || ch == '\t').collect();
        self.edit(from, to, &format!("\n{indent}"), Kind::Other);
    }

    /// Take away what is selected, or the character before the cursor; at
    /// the start of a line, join it to the line before.
    pub fn backspace(&mut self) {
        if let Some((from, to)) = self.selection() {
            return self.edit(from, to, "", Kind::Other);
        }
        let cursor = (self.line, self.at);
        if self.at > 0 {
            self.edit((self.line, self.at - 1), cursor, "", Kind::Erased);
        } else if self.line > 0 {
            self.edit((self.line - 1, self.len(self.line - 1)), cursor, "", Kind::Erased);
        }
    }

    /// Take away what is selected, or the character after the cursor; at
    /// the end of a line, join the next line to it.
    pub fn delete(&mut self) {
        if let Some((from, to)) = self.selection() {
            return self.edit(from, to, "", Kind::Other);
        }
        let cursor = (self.line, self.at);
        if self.at < self.len(self.line) {
            self.edit(cursor, (self.line, self.at + 1), "", Kind::Deleted);
        } else if self.line + 1 < self.lines.len() {
            self.edit(cursor, (self.line + 1, 0), "", Kind::Deleted);
        }
    }

    /// Take what is selected out of the text, and give it.
    pub fn cut(&mut self) -> Option<String> {
        let (from, to) = self.selection()?;
        let text = self.slice(from, to);
        self.edit(from, to, "", Kind::Other);
        Some(text)
    }

    /// Put `text` in at the cursor, in place of what is selected.
    pub fn paste(&mut self, text: &str) {
        let (from, to) = self.target();
        self.edit(from, to, &text.replace("\r\n", "\n"), Kind::Other);
    }

    /// Put the cursor at column `x` of `row`, between the characters
    /// nearest it.
    pub fn place(&mut self, row: usize, x: f32) {
        self.go(row, x);
        self.anchor = None;
        self.goal = None;
        self.join = false;
        self.bubble = false;
    }

    fn go(&mut self, row: usize, x: f32) {
        let (line, r) = self.line_of(row);
        let text = &self.lines[line];
        let b = breaks(text, self.cols);
        let end = b.get(r + 1).copied().unwrap_or_else(|| text.chars().count());
        let mut at = b[r];
        let mut reach = 0;
        for ch in text.chars().skip(at).take(end - at) {
            let w = advance(ch, reach);
            if x < reach as f32 + w as f32 / 2.0 {
                break;
            }
            reach += w;
            at += 1;
        }
        self.tail = at == end && r + 1 < b.len();
        (self.line, self.at) = (line, at);
    }

    /// The character under column `x` of `row`, if one is.
    fn char_at(&self, row: usize, x: f32) -> Option<Pos> {
        let (line, r) = self.line_of(row);
        if row >= self.total() || x < 0.0 {
            return None;
        }
        let text = &self.lines[line];
        let b = breaks(text, self.cols);
        let end = b.get(r + 1).copied().unwrap_or_else(|| text.chars().count());
        let mut reach = 0;
        for (n, ch) in text.chars().enumerate().skip(b[r]).take(end - b[r]) {
            reach += advance(ch, reach);
            if x < reach as f32 {
                return Some((line, n));
            }
        }
        None
    }

    /// Select the word under column `x` of `row`, or the one character
    /// there that is of no word; where nothing is, put the cursor there.
    /// What can be done with either is offered beside it.
    pub fn select_word(&mut self, row: usize, x: f32) {
        let word = self.char_at(row, x).and_then(|(line, n)| {
            let chars: Vec<char> = self.lines[line].chars().collect();
            if chars[n].is_whitespace() {
                return None;
            }
            if !in_word(chars[n]) {
                return Some(((line, n), (line, n + 1)));
            }
            let from = chars[..n].iter().rposition(|&ch| !in_word(ch)).map_or(0, |k| k + 1);
            let to = chars[n..].iter().position(|&ch| !in_word(ch)).map_or(chars.len(), |k| n + k);
            Some(((line, from), (line, to)))
        });
        match word {
            Some((from, to)) => {
                self.set_mark(Mark { cursor: to, anchor: Some(from) });
                self.join = false;
            }
            None => self.place(row, x),
        }
        self.bubble = true;
    }

    /// Select all of the text; the view stays where it is.
    pub fn select_all(&mut self) {
        self.set_mark(Mark { cursor: self.last(), anchor: Some((0, 0)) });
        self.join = false;
        self.bubble = true;
    }

    /// Take hold of an end of the selection to move it: its `end`, or its
    /// start. The other end stays where it is.
    pub fn grab(&mut self, end: bool) {
        let Some((from, to)) = self.selection() else { return };
        let (cursor, anchor) = if end { (to, from) } else { (from, to) };
        self.set_mark(Mark { cursor, anchor: Some(anchor) });
        self.bubble = false;
    }

    /// Move the end of the selection held to column `x` of `row`; it does
    /// not go onto the other end.
    pub fn extend_to(&mut self, row: usize, x: f32) {
        let was = ((self.line, self.at), self.tail);
        self.go(row, x);
        if Some((self.line, self.at)) == self.anchor {
            ((self.line, self.at), self.tail) = was;
        }
        self.goal = None;
    }

    /// Let go of the selection: the cursor stays at the end it is at.
    fn drop_selection(&mut self) -> Option<(Pos, Pos)> {
        let selection = self.selection();
        self.anchor = None;
        selection
    }

    /// Move the cursor a character back, to the end of the line before at
    /// the start of its own; from a selection, to its start.
    pub fn left(&mut self) {
        if let Some((from, _)) = self.drop_selection() {
            (self.line, self.at) = from;
        } else if self.at > 0 {
            self.at -= 1;
        } else if self.line > 0 {
            self.line -= 1;
            self.at = self.len(self.line);
        }
        self.tail = false;
        self.goal = None;
        self.settled();
    }

    /// Move the cursor a character on, to the start of the next line at the
    /// end of its own; from a selection, to its end.
    pub fn right(&mut self) {
        if let Some((_, to)) = self.drop_selection() {
            (self.line, self.at) = to;
        } else if self.at < self.len(self.line) {
            self.at += 1;
        } else if self.line + 1 < self.lines.len() {
            self.line += 1;
            self.at = 0;
        }
        self.tail = false;
        self.goal = None;
        self.settled();
    }

    /// Move the cursor `rows` rows up, keeping to its column; from the
    /// first row, to the start.
    fn rise(&mut self, rows: usize) {
        self.drop_selection();
        let (row, x) = self.cursor();
        let goal = *self.goal.get_or_insert(x);
        if row == 0 {
            (self.line, self.at, self.tail) = (0, 0, false);
        } else {
            self.go(row.saturating_sub(rows), goal as f32);
        }
        self.settled();
    }

    /// Move the cursor `rows` rows down, keeping to its column; from the
    /// last row, to the end.
    fn sink(&mut self, rows: usize) {
        self.drop_selection();
        let (row, x) = self.cursor();
        let goal = *self.goal.get_or_insert(x);
        let total = self.total();
        if row + 1 >= total {
            ((self.line, self.at), self.tail) = (self.last(), false);
        } else {
            self.go((row + rows).min(total - 1), goal as f32);
        }
        self.settled();
    }

    pub fn up(&mut self) {
        self.rise(1);
    }

    pub fn down(&mut self) {
        self.sink(1);
    }

    /// Move the cursor up by a view less a row, and the view with it.
    pub fn page_up(&mut self) {
        let step = self.view.saturating_sub(1).max(1);
        self.top = self.top.saturating_sub(step);
        self.rise(step);
    }

    /// Move the cursor down by a view less a row, and the view with it.
    pub fn page_down(&mut self) {
        let step = self.view.saturating_sub(1).max(1);
        self.scroll(step as isize);
        self.sink(step);
    }

    /// Move the cursor to where the line's text starts, after what it is
    /// indented by; from there, to the line's very start.
    pub fn home(&mut self) {
        self.drop_selection();
        let indent = self.lines[self.line].chars().take_while(|ch| ch.is_whitespace()).count();
        self.at = if self.at == indent { 0 } else { indent };
        self.tail = false;
        self.goal = None;
        self.settled();
    }

    /// Move the cursor to the end of its line.
    pub fn end(&mut self) {
        self.drop_selection();
        self.at = self.len(self.line);
        self.tail = false;
        self.goal = None;
        self.settled();
    }

    /// Move the cursor to the start of the text.
    pub fn to_top(&mut self) {
        self.set_mark(Mark { cursor: (0, 0), anchor: None });
        self.settled();
    }

    /// Move the cursor to the end of the text.
    pub fn to_bottom(&mut self) {
        self.set_mark(Mark { cursor: self.last(), anchor: None });
        self.settled();
    }

    /// Scroll the view so the cursor's row is in it.
    fn follow(&mut self) {
        let (row, _) = self.cursor();
        if row < self.top {
            self.top = row;
        } else if row >= self.top + self.view {
            self.top = row + 1 - self.view;
        }
    }

    /// Bring the cursor's row into view a third of the way down it, for
    /// what is around it to show; a row in view stays where it is.
    fn reveal(&mut self) {
        let (row, _) = self.cursor();
        if row < self.top || row >= self.top + self.view {
            self.scroll_to(row.saturating_sub(self.view / 3));
        }
    }

    /// Scroll the view `rows` rows down the text, or up for fewer than
    /// none, no further than the last row at the bottom of the view.
    pub fn scroll(&mut self, rows: isize) {
        self.scroll_to(self.top.saturating_add_signed(rows));
    }

    /// Scroll the view to have `row` first, no further than the last row
    /// at the bottom of the view.
    pub fn scroll_to(&mut self, row: usize) {
        self.top = row.min(self.total().saturating_sub(self.view));
    }

    /// Open the bar that finds and replaces, looking for what is selected
    /// within a line.
    pub fn open_find(&mut self) {
        let query = Line::from(self.selected().filter(|text| !text.contains('\n')).unwrap_or_default());
        let hits = self.search(&query);
        self.bar = Some(Bar::Find { query, with: Line::default(), field: Field::Query, hits });
        self.bubble = false;
        self.keys = true;
    }

    /// Open the bar that goes to a line by its number.
    pub fn open_goto(&mut self) {
        self.bar = Some(Bar::Goto { line: Line::default() });
        self.bubble = false;
        self.keys = true;
    }

    /// The field of the bar the keyboard types into.
    pub fn bar_field(&mut self) -> Option<&mut Line> {
        match &mut self.bar {
            Some(Bar::Find { query, field: Field::Query, .. }) => Some(query),
            Some(Bar::Find { with, .. }) => Some(with),
            Some(Bar::Goto { line }) => Some(line),
            None => None,
        }
    }

    /// Where `query` stands in the text: capitals and small letters alike,
    /// unless it holds a capital itself.
    fn search(&self, query: &str) -> Vec<(usize, usize, usize)> {
        if query.is_empty() {
            return Vec::new();
        }
        let exact = query.chars().any(char::is_uppercase);
        let needle = if exact { query.to_string() } else { query.to_ascii_lowercase() };
        let n = needle.chars().count();
        let mut out = Vec::new();
        for (line, text) in self.lines.iter().enumerate() {
            let lowered;
            let hay = if exact {
                text.as_str()
            } else {
                lowered = text.to_ascii_lowercase();
                lowered.as_str()
            };
            let (mut chars, mut seen) = (0, 0);
            for (b, _) in hay.match_indices(&needle) {
                chars += hay[seen..b].chars().count();
                seen = b;
                out.push((line, chars, chars + n));
            }
        }
        out
    }

    /// The matches of what the bar looks for.
    pub fn hits(&self) -> &[(usize, usize, usize)] {
        match &self.bar {
            Some(Bar::Find { hits, .. }) => hits,
            _ => &[],
        }
    }

    /// Which of the matches is selected, if one is.
    pub fn hit_selected(&self) -> Option<usize> {
        let (from, to) = self.selection()?;
        self.hits().iter().position(|&(line, a, b)| ((line, a), (line, b)) == (from, to))
    }

    /// Look for what the bar looks for again, after it or the text
    /// changed, and select the first match from `from` on, or the first of
    /// all; with none, nothing is selected.
    fn look(&mut self, from: Pos) {
        let Some(Bar::Find { query, .. }) = &self.bar else { return };
        let found = self.search(query);
        let pick = found.iter().find(|&&(line, a, _)| (line, a) >= from).or(found.first()).copied();
        match pick {
            Some((line, a, b)) => {
                self.set_mark(Mark { cursor: (line, b), anchor: Some((line, a)) });
                self.reveal();
            }
            None => self.anchor = None,
        }
        if let Some(Bar::Find { hits, .. }) = &mut self.bar {
            *hits = found;
        }
        self.join = false;
    }

    /// Select the match after what is selected, or before it, going round
    /// from the last to the first; whether there is a match.
    pub fn find(&mut self, forward: bool) -> bool {
        let (from, to) = self.target();
        let hits = self.hits();
        let pick = if forward {
            hits.iter().find(|&&(line, a, _)| (line, a) >= to).or(hits.first())
        } else {
            hits.iter().rev().find(|&&(line, a, _)| (line, a) < from).or(hits.last())
        };
        let Some(&(line, a, b)) = pick else { return false };
        self.set_mark(Mark { cursor: (line, b), anchor: Some((line, a)) });
        self.join = false;
        self.reveal();
        true
    }

    /// Put what the bar replaces with in place of the match selected and
    /// go on to the next; with no match selected, select the next.
    /// Whether there was a match.
    pub fn replace(&mut self) -> bool {
        let Some(Bar::Find { with, .. }) = &self.bar else { return false };
        let with = with.clone();
        let Some(k) = self.hit_selected() else { return self.find(true) };
        let (line, a, b) = self.hits()[k];
        self.edit((line, a), (line, b), &with, Kind::Other);
        self.look((self.line, self.at));
        true
    }

    /// Put what the bar replaces with in place of every match, as one
    /// change; how many there were.
    pub fn replace_all(&mut self) -> usize {
        let Some(Bar::Find { with, hits, .. }) = &self.bar else { return 0 };
        let (Some(&(first, a, _)), Some(&(last, _, b))) = (hits.first(), hits.last()) else { return 0 };
        let (from, to) = ((first, a), (last, b));
        let mut text = String::new();
        let mut done = from;
        for &(line, a, b) in hits {
            text.push_str(&self.slice(done, (line, a)));
            text.push_str(with);
            done = (line, b);
        }
        let n = hits.len();
        self.edit(from, to, &text, Kind::Other);
        self.look((self.line, self.at));
        self.anchor = None;
        n
    }

    /// A key of the keyboard typed into the bar: `ch` goes where the
    /// cursor of its field stands, and none takes the character before the
    /// cursor away. What is looked for is looked for again from where the
    /// selection starts; the bar that goes to a line takes digits alone.
    pub fn bar_typed(&mut self, ch: Option<char>) {
        let from = self.target().0;
        let searched = match &mut self.bar {
            Some(Bar::Find { query, with, field, .. }) => {
                let text = if *field == Field::Query { query } else { with };
                match ch {
                    Some(ch) => text.insert(ch),
                    None => {
                        text.backspace();
                    }
                }
                *field == Field::Query
            }
            Some(Bar::Goto { line }) => {
                match ch {
                    Some(ch) if ch.is_ascii_digit() && line.len() < 9 => line.insert(ch),
                    Some(_) => {}
                    None => {
                        line.backspace();
                    }
                }
                false
            }
            None => false,
        };
        if searched {
            self.look(from);
        }
    }

    /// Go to the line the bar holds the number of, counted from one, the
    /// last line for a number past it; whether a number was typed.
    pub fn goto(&mut self) -> bool {
        let Some(Bar::Goto { line }) = &self.bar else { return false };
        let Ok(n) = line.parse::<usize>() else { return false };
        let line = n.clamp(1, self.lines.len()) - 1;
        self.set_mark(Mark { cursor: (line, 0), anchor: None });
        self.join = false;
        self.reveal();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(ed: &mut Editor, text: &str) {
        for ch in text.chars() {
            if ch == '\n' {
                ed.newline();
            } else {
                ed.insert(ch);
            }
        }
    }

    /// The text of each row in view.
    fn shown(ed: &Editor) -> Vec<&str> {
        ed.visible().into_iter().map(|(_, _, text)| text).collect()
    }

    /// An editor whose text wraps at `cols`, beside the two columns of its
    /// line numbers and the gap after them.
    fn wrapped(text: &str, cols: usize, view: usize) -> Editor {
        Editor::new("/a".into(), text, cols + 3, view)
    }

    #[test]
    fn lines_wrap_at_the_width_by_the_columns_each_character_takes() {
        let ed = wrapped("abcdefghij\nabcd\n中文字符\n\tx\n", 4, 20);
        assert_eq!(shown(&ed), ["abcd", "efgh", "ij", "abcd", "中文", "字符", "\t", "x", ""]);
        let starts: Vec<(usize, usize)> = ed.visible().into_iter().map(|(line, start, _)| (line, start)).collect();
        assert_eq!(starts[..4], [(0, 0), (0, 4), (0, 8), (1, 0)], "each row knows its line and where in it it starts");
        assert_eq!(advance('中', 0), 2);
        assert_eq!(advance('\r', 0), 2, "shown as ^M");
        assert_eq!((advance('\t', 0), advance('\t', 1), advance('\t', 3)), (4, 3, 1), "a tab reaches the next stop");
        assert_eq!(notation('\r').as_deref(), Some("^M"));
        assert_eq!(notation('\x7f').as_deref(), Some("^?"));
        assert_eq!(notation('a'), None);
    }

    #[test]
    fn the_line_numbers_take_the_columns_their_digits_need() {
        let mut ed = Editor::new("/a".into(), "a\nb", 20, 10);
        assert_eq!((ed.gutter(), ed.cols()), (3, 17), "two digits at least, and a gap");
        let hundred = "x\n".repeat(99);
        ed.paste(&hundred);
        assert_eq!(ed.line_count(), 101);
        assert_eq!((ed.gutter(), ed.cols()), (4, 16), "a third digit takes a column from the text");
        ed.undo();
        assert_eq!((ed.gutter(), ed.cols()), (3, 17));
        let mut long = Editor::new("/a".into(), &"abcdefghijklmnopq\n".repeat(98), 20, 10);
        assert_eq!(long.total(), 99, "each line fills its row");
        long.to_bottom();
        long.newline();
        assert_eq!(long.total(), 98 * 2 + 2, "and the lines wrap again at the narrower width");
    }

    #[test]
    fn the_text_comes_back_with_the_line_endings_it_had() {
        for text in ["a\nb\n", "a\r\nb\r\n", "a\r\nb\nc", "", "no ending"] {
            assert_eq!(Editor::new("/a".into(), text, 40, 10).text(), text);
        }
        let mut ed = Editor::new("/a".into(), "a\r\nb\r\n", 40, 10);
        ed.down();
        typed(&mut ed, "x\ny");
        assert_eq!(ed.text(), "a\r\nx\r\nyb\r\n", "lines typed end as the file's do");
        let mixed = Editor::new("/a".into(), "a\r\nb\n", 40, 10);
        assert_eq!(shown(&mixed), ["a\r", "b", ""], "a file of mixed endings shows its carriage returns");
    }

    #[test]
    fn bytes_that_are_not_text_show_as_hex_and_are_written_back_as_they_were() {
        let bytes = b"name=caf\xe9\nzh=\xd6\xd0\xce\xc4\nok=\xe4\xb8\xad\n";
        let mut ed = Editor::open("/a".into(), bytes, 40, 10).expect("it opens");
        assert!(ed.strays());
        assert_eq!(ed.bytes(), bytes);
        let first = ed.visible()[0].2;
        assert_eq!(first.chars().count(), 9, "one character for the byte");
        assert_eq!(notation(first.chars().last().unwrap()).as_deref(), Some("<e9>"));
        assert_eq!(advance(first.chars().last().unwrap(), 0), 4);
        ed.end();
        ed.backspace();
        typed(&mut ed, "e");
        assert_eq!(ed.bytes(), b"name=cafe\nzh=\xd6\xd0\xce\xc4\nok=\xe4\xb8\xad\n", "the bytes left alone stay as they were");
        let plain = Editor::open("/a".into(), "ok=中\n".as_bytes(), 40, 10).expect("it opens");
        assert!(!plain.strays());
        assert_eq!(plain.bytes(), "ok=中\n".as_bytes());
        assert_eq!(Editor::open("/a".into(), b"\x7fELF\x02\x01\x01\0", 40, 10), None, "a zero byte is of no text");
        assert_eq!(Editor::open("/a".into(), b"\xff\xfea\0b\0", 40, 10), None);
        let stands = char::from_u32(STRAY + 0xff).expect("the private range holds characters").to_string();
        let both = [b"\xff ".as_slice(), stands.as_bytes()].concat();
        assert_eq!(Editor::open("/a".into(), &both, 40, 10), None, "a byte and the character that would stand for it");
        let genuine = Editor::open("/a".into(), stands.as_bytes(), 40, 10).expect("it opens");
        assert_eq!(genuine.bytes(), stands.as_bytes(), "the character alone is written as itself");
    }

    #[test]
    fn typing_inserts_breaks_and_joins_lines_at_the_cursor() {
        let mut ed = Editor::new("/a".into(), "echo hi\n", 40, 10);
        assert!(!ed.changed());
        typed(&mut ed, "#!/bin/sh\n");
        assert_eq!(ed.text(), "#!/bin/sh\necho hi\n");
        assert!(ed.changed());
        ed.backspace();
        assert_eq!(ed.text(), "#!/bin/shecho hi\n", "at the start of a line, it joins the line before");
        assert_eq!(ed.cursor(), (0, 9));
        ed.backspace();
        ed.insert('中');
        assert_eq!(ed.text(), "#!/bin/s中echo hi\n");
        assert_eq!(ed.cursor(), (0, 10), "a wide character takes two columns");
        ed.delete();
        assert_eq!(ed.text(), "#!/bin/s中cho hi\n", "the character after the cursor");
        ed.end();
        ed.delete();
        assert_eq!(ed.text(), "#!/bin/s中cho hi", "at the end of a line, the next joins it");
        ed.delete();
        assert_eq!(ed.text(), "#!/bin/s中cho hi", "nothing is after the end");
        ed.saved();
        assert!(!ed.changed());
        let mut start = Editor::new("/a".into(), "x", 40, 10);
        start.backspace();
        assert_eq!((start.text().as_str(), start.changed()), ("x", false), "nothing is before the start");
    }

    #[test]
    fn a_new_line_starts_as_far_in_as_the_line_it_was_broken_from() {
        let mut ed = Editor::new("/a".into(), "for f in *; do\n", 40, 10);
        ed.end();
        typed(&mut ed, "\n\techo $f\nrm $f");
        assert_eq!(ed.text(), "for f in *; do\n\techo $f\n\trm $f\n");
        ed.backspace();
        ed.backspace();
        ed.backspace();
        ed.backspace();
        ed.backspace();
        ed.backspace();
        typed(&mut ed, "\ndone");
        assert_eq!(ed.text(), "for f in *; do\n\techo $f\n\ndone\n", "the indent erased, the next line has none");
        let mut spaces = Editor::new("/a".into(), "    a b", 40, 10);
        spaces.place(0, 2.0);
        spaces.newline();
        assert_eq!(spaces.text(), "  \n    a b", "only the indent before the cursor is taken");
        assert_eq!(spaces.cursor(), (1, 2));
    }

    #[test]
    fn changes_are_undone_and_redone_a_run_of_typing_at_a_time() {
        let mut ed = Editor::new("/a".into(), "", 40, 10);
        assert!(!ed.can_undo() && !ed.undo());
        typed(&mut ed, "echo hello");
        assert!(ed.undo());
        assert_eq!(ed.text(), "echo ", "a word is taken back apart from the one before");
        assert!(ed.undo());
        assert_eq!(ed.text(), "");
        assert!(!ed.changed(), "all taken back, it is as it was read");
        assert!(ed.redo() && ed.redo());
        assert_eq!(ed.text(), "echo hello");
        assert_eq!(ed.cursor(), (0, 10), "the cursor goes where the change left it");
        assert!(!ed.redo());
        ed.backspace();
        ed.backspace();
        ed.backspace();
        ed.undo();
        assert_eq!(ed.text(), "echo hello", "what was erased in a row comes back together");
        ed.left();
        ed.left();
        ed.delete();
        ed.delete();
        ed.undo();
        assert_eq!((ed.text().as_str(), ed.cursor()), ("echo hello", (0, 8)));
        typed(&mut ed, "x");
        assert!(!ed.can_redo(), "a new change leaves nothing to do again");
        ed.left();
        ed.right();
        typed(&mut ed, "y");
        ed.undo();
        assert_eq!(ed.text(), "echo helxlo", "typing after the cursor moved is a change of its own");
        ed.saved();
        ed.undo();
        assert!(ed.changed(), "taken back past where it was saved, it differs from the file");
        ed.redo();
        assert!(!ed.changed());
        typed(&mut ed, "z");
        ed.undo();
        assert_eq!(ed.text(), "echo helxlo", "typing after saving is a change of its own");
    }

    #[test]
    fn the_cursor_moves_along_and_across_lines_and_keeps_its_column_going_up_and_down() {
        let mut ed = Editor::new("/a".into(), "long line\nab\nanother line", 40, 10);
        for _ in 0..7 {
            ed.right();
        }
        assert_eq!(ed.cursor(), (0, 7));
        ed.down();
        assert_eq!(ed.cursor(), (1, 2), "a short line takes the cursor to its end");
        ed.down();
        assert_eq!(ed.cursor(), (2, 7), "the column it had comes back");
        ed.down();
        assert_eq!(ed.cursor(), (2, 12), "from the last row, the end");
        ed.up();
        ed.up();
        assert_eq!(ed.cursor(), (0, 7));
        ed.up();
        assert_eq!(ed.cursor(), (0, 0), "from the first row, the start");
        ed.left();
        assert_eq!(ed.cursor(), (0, 0));
        ed.place(1, 0.0);
        ed.left();
        assert_eq!(ed.cursor(), (0, 9), "back from a line's start, the end of the line before");
        ed.right();
        assert_eq!(ed.cursor(), (1, 0));
    }

    #[test]
    fn the_keys_go_to_the_ends_of_the_line_and_of_the_text_and_a_page_at_a_time() {
        let text: String = (0..50).map(|n| format!("  line {n}\n")).collect();
        let mut ed = Editor::new("/a".into(), &text, 40, 10);
        ed.end();
        assert_eq!(ed.cursor(), (0, 8));
        ed.home();
        assert_eq!(ed.cursor(), (0, 2), "where the line's text starts");
        ed.home();
        assert_eq!(ed.cursor(), (0, 0), "then its very start");
        ed.home();
        assert_eq!(ed.cursor(), (0, 2));
        ed.page_down();
        assert_eq!((ed.cursor(), ed.top()), ((9, 2), 9), "a view less a row, the view with it");
        ed.page_down();
        ed.page_up();
        assert_eq!((ed.cursor(), ed.top()), ((9, 2), 9));
        ed.to_bottom();
        assert_eq!((ed.cursor(), ed.top()), ((50, 0), 41));
        ed.page_down();
        assert_eq!(ed.cursor(), (50, 0));
        ed.to_top();
        assert_eq!((ed.cursor(), ed.top()), ((0, 0), 0));
        ed.page_up();
        assert_eq!(ed.cursor(), (0, 0));
    }

    #[test]
    fn a_tap_puts_the_cursor_between_the_nearest_characters() {
        let mut ed = wrapped("abcdefghij\n中文", 4, 10);
        ed.place(0, 1.3);
        assert_eq!(ed.cursor(), (0, 1));
        ed.place(0, 1.7);
        assert_eq!(ed.cursor(), (0, 2), "the nearer side of the character tapped");
        ed.place(1, 9.0);
        assert_eq!(ed.cursor(), (1, 4), "past a row the line wraps after, the end of that row");
        ed.insert('x');
        assert_eq!(ed.text(), "abcdefghxij\n中文", "what is typed there goes after the row's last character");
        ed.place(2, 9.0);
        assert_eq!(ed.cursor(), (2, 3), "past the line's last row, its end");
        ed.place(3, 0.9);
        assert_eq!(ed.cursor(), (3, 0), "the nearer side of a wide character");
        ed.place(3, 1.1);
        assert_eq!(ed.cursor(), (3, 2));
        ed.place(30, 0.0);
        assert_eq!(ed.cursor(), (3, 0), "below the text, the last row");
        ed.right();
        ed.down();
        assert_eq!(ed.cursor(), (3, 4), "down from the last row goes to the end");
    }

    #[test]
    fn moving_down_keeps_to_the_column_across_wrapped_rows() {
        let mut ed = wrapped("abcdefgh\nab", 4, 10);
        ed.place(0, 3.0);
        ed.down();
        assert_eq!(ed.cursor(), (1, 3), "the next row of the same line");
        ed.down();
        assert_eq!(ed.cursor(), (2, 2), "a short line, its end");
        ed.up();
        assert_eq!(ed.cursor(), (1, 3));
        ed.place(0, 9.0);
        assert_eq!(ed.cursor(), (0, 4), "a wrapped row's end");
        ed.down();
        assert_eq!(ed.cursor(), (1, 4), "and the next row's");
    }

    #[test]
    fn the_view_follows_the_cursor_and_scrolls_no_further_than_the_text() {
        let text: String = (0..30).map(|n| format!("line {n}\n")).collect();
        let mut ed = Editor::new("/a".into(), &text, 40, 10);
        for _ in 0..12 {
            ed.down();
        }
        assert_eq!(ed.top(), 3, "the cursor's row at the bottom of the view");
        ed.scroll(100);
        assert_eq!(ed.top(), 21, "the last row at the bottom");
        ed.scroll(-100);
        assert_eq!(ed.top(), 0);
        ed.scroll(15);
        ed.insert('x');
        assert_eq!(ed.top(), 12, "typing brings the cursor back into view");
        assert_eq!(shown(&ed)[0], "xline 12");
        ed.scroll_to(4);
        assert_eq!(ed.top(), 4);
        ed.resize(40, 4);
        assert_eq!(ed.top(), 9, "a view made shorter keeps the cursor in it");
        let mut short = Editor::new("/a".into(), "a\nb", 40, 10);
        short.scroll(4);
        assert_eq!(short.top(), 0, "text shorter than the view stays at its top");
    }

    #[test]
    fn a_word_is_selected_where_it_is_held_and_typing_takes_its_place() {
        let mut ed = Editor::new("/a".into(), "setprop ro.debuggable 1\n\nlast", 40, 10);
        ed.select_word(0, 12.4);
        assert_eq!(ed.selected().as_deref(), Some("debuggable"));
        assert!(ed.bubble);
        assert_eq!(ed.selection_spots(), Some(((0, 11), (0, 21))));
        ed.select_word(0, 10.5);
        assert_eq!(ed.selected().as_deref(), Some("."), "a character of no word, alone");
        ed.select_word(0, 7.5);
        assert_eq!((ed.selected(), ed.cursor(), ed.bubble), (None, (0, 8), true), "on a gap, the cursor goes there");
        ed.select_word(1, 5.0);
        assert_eq!((ed.selected(), ed.cursor()), (None, (1, 0)));
        ed.select_word(0, 2.0);
        typed(&mut ed, "x");
        assert_eq!(ed.text(), "x ro.debuggable 1\n\nlast");
        assert!(!ed.bubble);
        ed.undo();
        assert_eq!(ed.selected().as_deref(), Some("setprop"), "taken back, it is selected again");
        ed.backspace();
        assert_eq!(ed.text(), " ro.debuggable 1\n\nlast");
        ed.select_all();
        assert!(ed.all_selected());
        assert_eq!(ed.cut().as_deref(), Some(" ro.debuggable 1\n\nlast"));
        assert_eq!((ed.text().as_str(), ed.cut()), ("", None));
        ed.paste("a\r\nb");
        assert_eq!((ed.text().as_str(), ed.cursor()), ("a\nb", (1, 1)), "what is put in takes the file's line endings");
    }

    #[test]
    fn the_arrows_leave_a_selection_at_the_end_they_point_to() {
        let mut ed = Editor::new("/a".into(), "one two three", 40, 10);
        ed.select_word(0, 5.0);
        ed.left();
        assert_eq!((ed.selected(), ed.cursor()), (None, (0, 4)));
        ed.select_word(0, 5.0);
        ed.right();
        assert_eq!((ed.selected(), ed.cursor()), (None, (0, 7)));
        ed.select_word(0, 5.0);
        ed.end();
        assert_eq!((ed.selected(), ed.cursor()), (None, (0, 13)));
    }

    #[test]
    fn an_end_of_the_selection_held_moves_and_stays_off_the_other_end() {
        let mut ed = Editor::new("/a".into(), "one two three\nfour", 40, 10);
        ed.select_word(0, 5.0);
        ed.grab(true);
        ed.extend_to(1, 2.0);
        assert_eq!(ed.selected().as_deref(), Some("two three\nfo"));
        ed.extend_to(0, 4.0);
        assert_eq!(ed.selected().as_deref(), Some("two three\nfo"), "not onto the start");
        ed.extend_to(0, 1.0);
        assert_eq!(ed.selected().as_deref(), Some("ne "), "past the start, the selection turns over");
        ed.select_word(0, 5.0);
        ed.grab(false);
        ed.extend_to(0, 0.0);
        assert_eq!(ed.selected().as_deref(), Some("one two"));
        assert_eq!(ed.cursor(), (0, 0), "the end held is where the cursor is");
    }

    #[test]
    fn the_end_of_a_selection_at_a_wrap_shows_on_the_row_before() {
        let mut ed = wrapped("abcdefgh", 4, 10);
        ed.select_word(0, 1.0);
        assert_eq!(ed.selection_spots(), Some(((0, 0), (1, 4))));
        ed.place(0, 0.0);
        ed.select_all();
        ed.grab(true);
        ed.extend_to(0, 9.0);
        assert_eq!(ed.selection_spots(), Some(((0, 0), (0, 4))), "the end, and not the start of the next row");
    }

    #[test]
    fn finding_selects_each_match_in_turn_and_goes_round() {
        let text = "ro.adb.secure=1\nro.debuggable=0\npersist.sys.usb.config=ADB\nro.ADB.x=1\n";
        let mut ed = Editor::new("/a".into(), text, 40, 10);
        ed.down();
        ed.open_find();
        assert!(ed.keys, "the keyboard comes up to type what to find");
        for ch in "adb".chars() {
            ed.bar_typed(Some(ch));
        }
        assert_eq!(ed.hits(), [(0, 3, 6), (2, 23, 26), (3, 3, 6)], "capitals and small letters alike");
        assert_eq!((ed.hit_selected(), ed.selected().as_deref()), (Some(1), Some("ADB")), "the first from where the cursor was");
        assert!(ed.find(true));
        assert_eq!(ed.hit_selected(), Some(2));
        assert!(ed.find(true));
        assert_eq!(ed.hit_selected(), Some(0), "after the last, the first");
        assert!(ed.find(false));
        assert_eq!(ed.hit_selected(), Some(2), "and before the first, the last");
        ed.bar_typed(None);
        assert_eq!((ed.hits().len(), ed.hit_selected()), (3, Some(2)), "the match selected stays as what is looked for changes");
        ed.bar_typed(None);
        ed.bar_typed(None);
        assert_eq!((ed.hits().len(), ed.selected()), (0, None), "nothing looked for finds nothing");
        ed.bar_typed(Some('A'));
        ed.bar_typed(Some('D'));
        assert_eq!(ed.hits(), [(2, 23, 25), (3, 3, 5)], "a capital typed is looked for as a capital");
        ed.bar_typed(Some('z'));
        assert_eq!((ed.hits().len(), ed.selected(), ed.find(true)), (0, None, false));
        let mut wide = Editor::new("/a".into(), "名称=中文 名称\n", 40, 10);
        wide.open_find();
        wide.bar_typed(Some('称'));
        assert_eq!(wide.hits(), [(0, 1, 2), (0, 7, 8)], "counted in characters");
        let mut picked = Editor::new("/a".into(), "one two\ntwo", 40, 10);
        picked.select_word(0, 5.0);
        picked.open_find();
        assert_eq!((picked.hits().len(), picked.hit_selected()), (2, Some(0)), "what was selected is looked for");
    }

    #[test]
    fn a_match_far_off_comes_into_view_with_what_is_around_it() {
        let text: String = (0..100).map(|n| format!("line {n}\n")).collect();
        let mut ed = Editor::new("/a".into(), &text, 40, 12);
        ed.open_find();
        for ch in "line 60".chars() {
            ed.bar_typed(Some(ch));
        }
        assert_eq!((ed.hit_selected(), ed.top()), (Some(0), 56), "a third of the way down the view");
        ed.bar = None;
        ed.open_goto();
        for ch in "9x1".chars() {
            ed.bar_typed(Some(ch));
        }
        assert!(ed.goto());
        assert_eq!((ed.at(), ed.top()), ((90, 0), 86), "the line of that number, digits alone typed");
        ed.bar_typed(Some('7'));
        ed.goto();
        assert_eq!(ed.at(), (100, 0), "past the last line, the last");
        ed.bar = Some(Bar::Goto { line: Line::default() });
        assert!(!ed.goto(), "no number, nowhere to go");
    }

    #[test]
    fn replacing_takes_one_match_at_a_time_or_all_at_once() {
        let mut ed = Editor::new("/a".into(), "a=1\nb=1\nc=1\n", 40, 10);
        ed.open_find();
        ed.bar_typed(Some('1'));
        let Some(Bar::Find { with, .. }) = &mut ed.bar else { unreachable!() };
        *with = "10".into();
        assert!(ed.replace());
        assert_eq!(ed.text(), "a=10\nb=1\nc=1\n");
        assert_eq!((ed.hits().len(), ed.hit_selected()), (3, Some(1)), "the next is selected, what was put in found again");
        assert_eq!(ed.replace_all(), 3);
        assert_eq!(ed.text(), "a=100\nb=10\nc=10\n");
        ed.undo();
        assert_eq!(ed.text(), "a=10\nb=1\nc=1\n", "all of them come back at once");
        ed.undo();
        assert_eq!(ed.text(), "a=1\nb=1\nc=1\n");
        ed.to_top();
        assert_eq!(ed.hit_selected(), None);
        assert!(ed.replace());
        assert_eq!((ed.text().as_str(), ed.hit_selected()), ("a=1\nb=1\nc=1\n", Some(0)), "with none selected, the next is");
        ed.bar_typed(Some('z'));
        assert_eq!((ed.replace(), ed.replace_all()), (false, 0));
    }
}
