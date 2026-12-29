//! The editor page: a text file's lines, the cursor among them and what is
//! selected, every change kept to undo and redo, what a search finds, and
//! how far through the rows the view stands. The lines wrap at the card's
//! width beside their numbers, or run on past it as they are, each
//! character taking the columns a terminal gives it, and the file is
//! written back in the encoding and with the line endings it had, and every
//! byte it held that is not text.

use crate::line::Line;
use unicode_width::UnicodeWidthChar;

mod encoding;
mod lines;
mod search;
mod syntax;
mod view;

pub use encoding::{Encoding, Format};
pub use search::{Hit, Rules};
pub use syntax::{written_in, Tint, Written};
pub use view::*;

/// The most of a file the editor takes.
pub const MAX_BYTES: u64 = 16 << 20;

/// The columns from one tab stop to the next.
const TAB: usize = 4;

/// How many columns past the end of the widest line the view goes, where
/// lines do not wrap, and how near its edges the cursor comes before the
/// view moves along.
const PAST_END: usize = 4;

/// A place in the text: a line, and how many characters into it.
pub type Pos = (usize, usize);

/// A key of the editor's rows above the keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditKey {
    /// Take the last change back, and make it again: round buttons of the
    /// bar, which type again and again while held as the keys do.
    Undo,
    Redo,
    /// While it is on, the keys that move the cursor select what they move
    /// it over.
    Select,
    Cut,
    Copy,
    Paste,
    /// To the start of the file, and to its end.
    Top,
    Bottom,
    PageUp,
    PageDown,
    /// Put the keyboard away, for the text to take its room.
    HideKeys,
    /// In to the next stop: by a tab, or by spaces where the file's lines
    /// are indented by them.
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
    /// Put in a character the keyboard keeps on another layer.
    Put(char),
    /// Take away the lines the selection or the cursor is on, put a copy of
    /// them under them, and move them past the line above or below.
    DeleteLine,
    Duplicate,
    RaiseLine,
    LowerLine,
    /// Make those lines comments, or comments among them code again.
    Comment,
    /// Move those lines out by a stop, and in.
    Outdent,
    Indent,
    /// Select those lines whole.
    PickLine,
    /// Open the bar that goes to a line by its number.
    Goto,
    /// To the bracket that goes with the one at the cursor, or that the
    /// cursor stands within; and select what is between the two.
    Bracket,
    Within,
    SelectAll,
}

/// The keys above the keyboard, a page of two rows at a time, in the order
/// a swipe along them brings the pages: those that move the cursor and
/// change what is there, the marks scripts and settings are written with,
/// what is done with whole lines, and going further.
pub const PAGES: [[&[EditKey]; 2]; 4] = {
    use EditKey::*;
    [
        [&[Select, SelectAll, Cut, Copy, Paste, HideKeys], &[Tab, Home, Left, Up, Down, Right, End, Delete]],
        [
            &[Put('/'), Put('$'), Put('"'), Put('\''), Put('='), Put('<'), Put('>'), Put('('), Put(')'), Put('|')],
            &[Put('{'), Put('}'), Put('['), Put(']'), Put('#'), Put(':'), Put(';'), Put('&'), Put('*'), Put('\\')],
        ],
        [&[DeleteLine, Duplicate, RaiseLine, LowerLine], &[Comment, Outdent, Indent, PickLine]],
        [&[Top, PageUp, PageDown, Bottom], &[Goto, Bracket, Within]],
    ]
};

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
    /// Turn one of what the bar goes by in finding on or off.
    Rule(Rule),
    /// Wrap the lines at the card's width, or let them run on.
    Wrap,
    /// Set the type larger, and smaller.
    Larger,
    Smaller,
    /// Open the page that tells of the file's text: its encoding, its line
    /// endings, and how much there is of it.
    Details,
    /// Type into this field of the bar that finds and replaces.
    Into(Field),
}

/// A field of the bar that finds and replaces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    Query,
    With,
}

/// What the bar that finds goes by, each turned on and off on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    /// Capitals and small letters are told apart.
    Case,
    /// Only whole words are found.
    Word,
    /// What is looked for is a regular expression.
    Regex,
    /// Only what was selected as this was turned on is looked through.
    Within,
}

/// The bar open above the keyboard in place of the editor's keys.
#[derive(Clone, Debug, PartialEq)]
pub enum Bar {
    /// Finding `query` as `rules` have it and replacing it with `with`, the
    /// keyboard typing into `field`; `hits` are the matches, none for a
    /// regular expression that is not one, which `wrong` tells.
    /// `fresh` is that the bar came with what it looks for, and the first
    /// letter typed takes its place.
    Find { query: Line, with: Line, field: Field, rules: Rules, hits: Vec<Hit>, wrong: bool, fresh: bool },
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
    /// The encoding and the line endings the file is written with, and
    /// those it was read or last saved with.
    format: Format,
    kept: Format,
    /// The file held bytes its encoding makes nothing of, which characters
    /// of a private range stand for.
    stray: bool,
    /// What the file's lines are indented by.
    indent: Indent,
    /// What the text is written in, and where in it each line starts.
    paint: syntax::Paint,
    /// The lines wrap at the card's width.
    wrap: bool,
    /// How many rows each line wraps to.
    rows: Vec<usize>,
    /// How many columns each line takes, kept while the lines do not wrap.
    widths: Vec<usize>,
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
    /// The keys that move the cursor select what they move it over.
    extending: bool,
    /// What a finger that held the text took, a word or whole lines, which
    /// it adds to as it slides on.
    taken: Option<Taken>,
    /// The first row in view, the part of it scrolled out of view, how many
    /// columns of the text are scrolled out of view to the left, and how
    /// many rows the view shows.
    top: usize,
    part: f32,
    left: f32,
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
    /// What the bar last looked for and how, for the next time it opens.
    looked: Option<(Line, Line, Rules)>,
    /// The keyboard is up, with the editor's keys above it.
    pub keys: bool,
    /// Which page of the editor's keys shows.
    pub page: usize,
    /// The cursor was put down by a finger, and its handle hangs under it
    /// for the finger to move it by.
    pub grip: bool,
    /// What can be done with the selection, or at the cursor, is offered
    /// beside it.
    pub bubble: bool,
    /// The list of what else can be done is open under the bar's button.
    pub menu: bool,
    /// The bar open in place of the editor's keys.
    pub bar: Option<Bar>,
}

/// What a finger that held the text took: from one place to another, and
/// whether those are whole lines.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Taken {
    from: Pos,
    to: Pos,
    lines: bool,
}

/// What a file's lines are indented by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Indent {
    Tab,
    /// This many spaces.
    Spaces(usize),
}

impl Indent {
    /// What most of `lines` that are indented are indented by; a tab where
    /// none is.
    fn of(lines: &[String]) -> Indent {
        let (mut tabs, mut spaces, mut steps) = (0, 0, [0usize; 9]);
        let mut before = 0;
        for line in lines.iter().take(5000).filter(|line| !line.trim().is_empty()) {
            if line.starts_with('\t') {
                tabs += 1;
                before = 0;
                continue;
            }
            let deep = line.bytes().take_while(|&b| b == b' ').count();
            // A line of a block comment is a space further in than its
            // first.
            if deep >= 2 {
                spaces += 1;
            }
            if let Some(step) = deep.checked_sub(before).filter(|step| (2..=8).contains(step)) {
                steps[step] += 1;
            }
            before = deep;
        }
        if tabs >= spaces {
            return Indent::Tab;
        }
        let step = (2..=8).rev().max_by_key(|&step| steps[step]).filter(|&step| steps[step] > 0);
        Indent::Spaces(step.unwrap_or(TAB))
    }

    /// How many columns it takes.
    pub fn columns(self) -> usize {
        match self {
            Indent::Tab => TAB,
            Indent::Spaces(n) => n,
        }
    }

    /// The characters of it.
    fn text(self) -> String {
        match self {
            Indent::Tab => "\t".to_string(),
            Indent::Spaces(n) => " ".repeat(n),
        }
    }
}

/// A row in view: its line, which character and byte of the line its text
/// starts at, which column of the row that is, and the text itself, only as
/// much as the view shows of it across.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Row<'a> {
    pub line: usize,
    pub start: usize,
    pub byte: usize,
    pub col: usize,
    pub text: &'a str,
    /// The row is the first of its line, and the last.
    pub first: bool,
    pub last: bool,
}

/// How many columns `ch` takes from column `x` of a row: a tab to the next
/// stop, a control character two, shown as `^` and a letter, a byte that
/// is not text four, shown as its two hex digits in angle brackets, a
/// character a terminal draws wide two, any other one.
pub fn advance(ch: char, x: usize) -> usize {
    match ch {
        '\t' => TAB - x % TAB,
        c if c.is_control() => 2,
        c if encoding::stray(c).is_some() => 4,
        c => c.width().unwrap_or(1).max(1),
    }
}

/// What a character that is not drawn as itself shows as: `^M` for a
/// carriage return, `^[` for escape, `^?` for delete, and `<ff>` for the
/// byte 0xff where it is not text.
fn notation(ch: char) -> Option<String> {
    if let Some(byte) = encoding::stray(ch) {
        return Some(format!("<{byte:02x}>"));
    }
    ch.is_control().then(|| {
        let letter = char::from_u32((ch as u32 & 0x7f) ^ 0x40).expect("seven bits make a character");
        format!("^{letter}")
    })
}

/// Whether every character of `line` is a printing one of ASCII, each a
/// byte and a column: most lines are, and are measured at a glance.
fn plain(line: &str) -> bool {
    line.bytes().fold(true, |all, b| all & (0x20..0x7f).contains(&b))
}

/// How many columns `line` takes unwrapped.
fn columns(line: &str) -> usize {
    if plain(line) { line.len() } else { line.chars().fold(0, |x, ch| x + advance(ch, x)) }
}

/// How many rows `line` wraps to at `cols`.
fn rows_of(line: &str, cols: usize) -> usize {
    if plain(line) { line.len().div_ceil(cols).max(1) } else { breaks(line, cols).len() }
}

/// Where each row of `line` starts, by character, wrapped at `cols`: a
/// character goes to the next row where it would reach past the last
/// column.
fn breaks(line: &str, cols: usize) -> Vec<usize> {
    if plain(line) {
        return (0..line.len().max(1)).step_by(cols).collect();
    }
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
    if line.is_ascii() {
        return at.min(line.len());
    }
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

/// How many words `line` has: runs of letters and digits, but for writing
/// that leaves no gaps between its words, each character of it.
fn words(line: &str) -> usize {
    let (mut n, mut inside) = (0, false);
    for ch in line.chars() {
        let alone = ch.is_alphanumeric() && ch.width() == Some(2);
        if alone || (in_word(ch) && !inside) {
            n += 1;
        }
        inside = in_word(ch) && !alone;
    }
    n
}

/// Where `pos` stands once what was from `from` to `to` gave way to text
/// that ends at `end`: a place within it at that end.
fn shifted(pos: Pos, from: Pos, to: Pos, end: Pos) -> Pos {
    if pos <= from {
        pos
    } else if pos < to {
        end
    } else if pos.0 == to.0 {
        (end.0, end.1 + pos.1 - to.1)
    } else {
        (pos.0 + end.0 - to.0, pos.1)
    }
}

impl Editor {
    /// The file at `path` holding `bytes`, wrapped for a card `width`
    /// columns wide and seen `view` rows at a time, the cursor at its
    /// start; none if what it holds is not text.
    pub fn open(path: String, bytes: &[u8], width: usize, view: usize) -> Option<Editor> {
        let (encoding, text) = encoding::read(bytes)?;
        Some(Editor::reading(path, encoding, &text, width, view))
    }

    /// The file at `path`, its bytes read as `encoding` being `text`.
    fn reading(path: String, encoding: Encoding, text: &encoding::Read, width: usize, view: usize) -> Editor {
        let mut ed = Editor::new(path, &text.text, width, view);
        (ed.stray, ed.format.encoding) = (text.strays, encoding);
        ed.kept = ed.format;
        ed
    }

    /// The file at `path` holding `text`.
    pub fn new(path: String, text: &str, width: usize, view: usize) -> Editor {
        let crlf = text.contains("\r\n") && text.matches('\n').count() == text.matches("\r\n").count();
        let lines: Vec<String> = text.split(if crlf { "\r\n" } else { "\n" }).map(str::to_string).collect();
        let format = Format { encoding: Encoding::Utf8, crlf };
        let mut ed = Editor {
            indent: Indent::of(&lines),
            paint: syntax::Paint::of(&path, &lines),
            path,
            lines,
            format,
            kept: format,
            stray: false,
            wrap: true,
            rows: Vec::new(),
            widths: Vec::new(),
            width,
            gutter: 0,
            cols: 0,
            line: 0,
            at: 0,
            tail: false,
            goal: None,
            anchor: None,
            extending: false,
            taken: None,
            top: 0,
            part: 0.0,
            left: 0.0,
            view,
            undo: Vec::new(),
            redo: Vec::new(),
            rev: 0,
            saved: 0,
            next: 1,
            join: false,
            looked: None,
            keys: false,
            page: 0,
            grip: false,
            bubble: false,
            menu: false,
            bar: None,
        };
        ed.rewrap();
        ed
    }

    /// Wrap every line again, at the width the line numbers leave, or
    /// measure it where lines do not wrap.
    fn rewrap(&mut self) {
        self.gutter = gutter(self.lines.len());
        self.cols = self.width.saturating_sub(self.gutter).max(1);
        if self.wrap {
            self.rows = self.lines.iter().map(|l| rows_of(l, self.cols)).collect();
            self.widths = Vec::new();
        } else {
            self.rows = vec![1; self.lines.len()];
            self.widths = self.lines.iter().map(|l| columns(l)).collect();
        }
    }

    /// Wrap the lines anew as `change` has it, with the text at the top of
    /// the view staying there.
    fn anew(&mut self, change: impl FnOnce(&mut Editor)) {
        let (line, r) = self.line_of(self.top);
        let at = self.breaks_of(line)[r];
        change(self);
        self.rewrap();
        let r = self.breaks_of(line).partition_point(|&s| s <= at) - 1;
        self.top = self.first_row(line) + r;
        self.scroll(0);
        self.scroll_across(0.0);
    }

    /// The card is `width` columns wide and shows `view` rows: wrap to it.
    /// A cursor that was in view stays in view; a view scrolled away from
    /// it stays where it was read.
    pub fn resize(&mut self, width: usize, view: usize) {
        let (row, _) = self.cursor();
        let seen = (self.top..self.top + self.view).contains(&row);
        if width != self.width {
            self.anew(|ed| ed.width = width);
        }
        if view != self.view {
            self.view = view;
            self.scroll(0);
        }
        if seen {
            self.follow();
        }
    }

    /// Whether the lines wrap at the card's width.
    pub fn wraps(&self) -> bool {
        self.wrap
    }

    /// Wrap the lines at the card's width, or let them run on past it; the
    /// text at the top of the view stays there.
    pub fn set_wrap(&mut self, wrap: bool) {
        if wrap == self.wrap {
            return;
        }
        self.left = 0.0;
        self.anew(|ed| ed.wrap = wrap);
        self.tail = false;
        self.goal = None;
    }

    /// Where each row of `line` starts, by character.
    fn breaks_of(&self, line: usize) -> Vec<usize> {
        if self.wrap { breaks(&self.lines[line], self.cols) } else { vec![0] }
    }

    /// The card shows `view` rows, as wide as it was.
    pub fn set_view(&mut self, view: usize) {
        self.resize(self.width, view);
    }

    /// The text as it stands, the bytes that are not text as the
    /// characters that stand for them.
    pub fn text(&self) -> String {
        self.lines.join(if self.format.crlf { "\r\n" } else { "\n" })
    }

    /// The file as it is to be written; or the first character of it, by
    /// its place, that its encoding has nothing for.
    pub fn bytes(&self) -> Result<Vec<u8>, (Pos, char)> {
        self.format.encoding.write(&self.text(), self.stray).map_err(|ch| {
            let has = |line: &String| line.chars().position(|c| c == ch);
            let at = self.lines.iter().enumerate().find_map(|(n, line)| has(line).map(|at| (n, at)));
            (at.unwrap_or_default(), ch)
        })
    }

    /// Whether the file held bytes its encoding makes nothing of.
    pub fn strays(&self) -> bool {
        self.stray
    }

    /// The encoding and the line endings the file is written with.
    pub fn format(&self) -> Format {
        self.format
    }

    /// Write the file with those of `format` from now on.
    pub fn set_format(&mut self, format: Format) {
        self.format = format;
    }

    /// Read what the file holds as `encoding` instead, the view and the
    /// cursor staying on the lines they are on; false, and the text stays,
    /// if it has been changed since or that encoding makes no text of it.
    pub fn read_as(&mut self, encoding: Encoding) -> bool {
        if self.changed() {
            return false;
        }
        let Some(text) = self.bytes().ok().and_then(|bytes| encoding.read(&bytes)) else { return false };
        let mut ed = Editor::reading(self.path.clone(), encoding, &text, self.width, self.view);
        ed.set_wrap(self.wrap);
        ed.line = self.line.min(ed.lines.len() - 1);
        ed.scroll_to(self.top);
        (ed.looked, ed.keys, ed.page) = (self.looked.take(), self.keys, self.page);
        *self = ed;
        true
    }

    /// Changed since it was read or last saved.
    pub fn changed(&self) -> bool {
        self.rev != self.saved || self.format != self.kept
    }

    /// The file was written as it stands.
    pub fn saved(&mut self) {
        self.saved = self.rev;
        self.kept = self.format;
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

    /// How many rows are above the view, the part of one counted in.
    pub fn above(&self) -> f64 {
        self.top as f64 + f64::from(self.part)
    }

    /// The part of the first row in view that is scrolled out of it.
    pub fn part(&self) -> f32 {
        self.part
    }

    /// How many columns of the text are scrolled out of view to the left,
    /// none while the lines wrap.
    pub fn left_out(&self) -> f32 {
        self.left
    }

    /// How many of the text's columns the widest line takes, where lines do
    /// not wrap.
    fn widest(&self) -> usize {
        self.widths.iter().copied().max().unwrap_or(0)
    }

    /// What the file's lines are indented by.
    pub fn indent(&self) -> Indent {
        self.indent
    }

    /// Indent lines by `indent` from now on; those already indented stay.
    pub fn set_indent(&mut self, indent: Indent) {
        self.indent = indent;
    }

    /// How many characters the text has, its line breaks counted in, and
    /// how many words.
    pub fn count(&self) -> (usize, usize) {
        let chars: usize = self.lines.iter().map(|line| line.chars().count()).sum();
        (chars + self.lines.len() - 1, self.lines.iter().map(|line| words(line)).sum())
    }

    /// How many characters are selected, line breaks counted in.
    pub fn selected_count(&self) -> Option<usize> {
        let (from, to) = self.selection()?;
        if from.0 == to.0 {
            return Some(to.1 - from.1);
        }
        let between: usize = self.lines[from.0 + 1..to.0].iter().map(|line| line.chars().count() + 1).sum();
        Some(self.len(from.0) - from.1 + 1 + between + to.1)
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
        let b = self.breaks_of(pos.0);
        let mut r = b.partition_point(|&s| s <= pos.1) - 1;
        if tail && r > 0 && b[r] == pos.1 {
            r -= 1;
        }
        if plain(text) {
            return (self.first_row(pos.0) + r, pos.1 - b[r]);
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

    /// The rows in view, with `over` more before them and `under` after,
    /// where there are as many: each one's place from the first in view,
    /// and the row.
    pub fn visible(&self, over: usize, under: usize) -> Vec<(isize, Row<'_>)> {
        let (from, end) = (self.top.saturating_sub(over), (self.top + self.view + under).min(self.total()));
        let mut out = Vec::new();
        if from >= end {
            return out;
        }
        let (mut line, mut r) = self.line_of(from);
        let mut row = from;
        while row < end {
            let b = self.breaks_of(line);
            while r < b.len() && row < end {
                let shown = self.row(line, b[r], b.get(r + 1).copied(), r + 1 == b.len());
                out.push((row as isize - self.top as isize, shown));
                (r, row) = (r + 1, row + 1);
            }
            (line, r) = (line + 1, 0);
        }
        out
    }

    /// The row of `line` from character `start` to `stop`, or to the line's
    /// end, only as much of it across as the view shows.
    fn row(&self, line: usize, start: usize, stop: Option<usize>, last: bool) -> Row<'_> {
        let text = &self.lines[line];
        let from = byte(text, start);
        let whole = &text[from..stop.map_or(text.len(), |stop| byte(text, stop))];
        let row = Row { line, start, byte: from, col: 0, text: whole, first: start == 0, last };
        if self.wrap {
            return row;
        }
        // The characters that reach into the columns in view, and one more
        // on the right for the part of a column.
        let (a, z) = (self.left as usize, self.left as usize + self.cols + 2);
        if plain(whole) {
            let (a, z) = (a.min(whole.len()), z.min(whole.len()));
            return Row { start: a, byte: a, col: a, text: &whole[a..z], ..row };
        }
        let (mut x, mut begins, mut ends) = (0, None, whole.len());
        for (n, (b, ch)) in whole.char_indices().enumerate() {
            let next = x + advance(ch, x);
            if x >= z {
                ends = b;
                break;
            }
            if next > a && begins.is_none() {
                begins = Some((n, b, x));
            }
            x = next;
        }
        let (n, b, col) = begins.unwrap_or((whole.chars().count(), whole.len(), x));
        Row { start: n, byte: b, col, text: &whole[b..ends.max(b)], ..row }
    }

    /// Get what `visible` shows ready to be told what it is: the text is
    /// read on from where it was last read to.
    pub fn read_on(&mut self) {
        let (last, _) = self.line_of(self.top + self.view + 4);
        self.paint.read_to(&self.lines, last + 1);
    }

    /// What each stretch of `line` is, by the byte it ends at.
    pub fn tints(&self, line: usize) -> Vec<(usize, Tint)> {
        self.paint.tints(&self.lines, line)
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
        self.paint.spliced(from.0, to.0, put.len());
        // What a finger took is told by places in the text as it was.
        self.taken = None;
        if self.wrap {
            let rows: Vec<usize> = put.iter().map(|l| rows_of(l, self.cols)).collect();
            self.rows.splice(from.0..=to.0, rows);
        } else {
            let widths: Vec<usize> = put.iter().map(|l| columns(l)).collect();
            self.widths.splice(from.0..=to.0, widths);
            self.rows.splice(from.0..=to.0, std::iter::repeat_n(1, put.len()));
        }
        self.lines.splice(from.0..=to.0, put);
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
        self.edit_to(from, to, text, kind, None);
    }

    /// Put `text` in place of what stands from `from` to `to`, the cursor
    /// and the selection as `mark` has them after, else the cursor after
    /// the text, and keep the change to undo.
    fn edit_to(&mut self, from: Pos, to: Pos, text: &str, kind: Kind, mark: Option<Mark>) {
        let removed = self.slice(from, to);
        if removed.is_empty() && text.is_empty() {
            return;
        }
        let before = self.mark();
        let end = self.splice(from, to, text);
        self.set_mark(mark.unwrap_or(Mark { cursor: end, anchor: None }));
        let after = self.mark();
        self.shift_within(from, to, end);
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
        self.extending = false;
        self.bubble = false;
        self.grip = false;
        self.follow();
    }

    /// Have `now` stand at `at` again, where `was` does: with the bar that
    /// finds open, what it looks through goes with it, and its matches are
    /// those of the text as it then is.
    fn put_back(&mut self, at: Pos, was: &str, now: &str) {
        let to = end_of(at, was);
        let end = self.splice(at, to, now);
        self.shift_within(at, to, end);
        self.look_through();
    }

    /// What the bar looks through grows and shrinks with what is put in it:
    /// text that ends at `end` in place of what stood from `from` to `to`.
    fn shift_within(&mut self, from: Pos, to: Pos, end: Pos) {
        if let Some(Bar::Find { rules: Rules { within: Some((a, b)), .. }, .. }) = &mut self.bar {
            (*a, *b) = (shifted(*a, from, to, end), shifted(*b, from, to, end));
        }
    }

    /// Take back the last change; whether there was one.
    pub fn undo(&mut self) -> bool {
        let Some(change) = self.undo.pop() else { return false };
        self.put_back(change.at, &change.inserted, &change.removed);
        self.set_mark(change.before);
        self.rev = change.rev.0;
        self.redo.push(change);
        self.settled();
        true
    }

    /// Make the change last taken back again; whether there was one.
    pub fn redo(&mut self) -> bool {
        let Some(change) = self.redo.pop() else { return false };
        self.put_back(change.at, &change.removed, &change.inserted);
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
        self.grip = false;
        self.follow();
    }

    /// Where typing goes: in place of the selection, or at the cursor.
    fn target(&self) -> (Pos, Pos) {
        self.selection().unwrap_or(((self.line, self.at), (self.line, self.at)))
    }

    /// Type `ch` at the cursor, in place of what is selected. A bracket
    /// that closes, typed first on its line, stands as far in as the line
    /// that opens does.
    pub fn insert(&mut self, ch: char) {
        let (from, to) = self.target();
        let mut buf = [0u8; 4];
        let text = ch.encode_utf8(&mut buf);
        let head = &self.lines[from.0][..byte(&self.lines[from.0], from.1)];
        if matches!(ch, '}' | ')' | ']') && from == to && from.1 > 0 && head.chars().all(|ch| ch == ' ' || ch == '\t') {
            let shallower = self.stop_before(from);
            return self.edit((from.0, shallower), to, text, Kind::Other);
        }
        self.edit(from, to, text, Kind::Typed);
    }

    /// Move in to the next stop at the cursor, by a tab or by the spaces
    /// the file's lines are indented by; lines selected move in whole.
    pub fn tab(&mut self) {
        let (from, to) = self.target();
        if from.0 != to.0 {
            return self.indent_lines();
        }
        match self.indent {
            Indent::Tab => self.edit(from, to, "\t", Kind::Typed),
            Indent::Spaces(n) => {
                let head = &self.lines[from.0][..byte(&self.lines[from.0], from.1)];
                self.edit(from, to, &" ".repeat(n - columns(head) % n), Kind::Typed);
            }
        }
    }

    /// Break the line at the cursor; the new line starts as far in as the
    /// line broken does, and a stop further where that opens a block. A
    /// block opened and closed around the cursor has its end on a line of
    /// its own.
    pub fn newline(&mut self) {
        let (from, to) = self.target();
        let text = &self.lines[from.0];
        let (head, rest) = (&text[..byte(text, from.1)], &self.lines[to.0][byte(&self.lines[to.0], to.1)..]);
        let indent: String = head.chars().take_while(|&ch| ch == ' ' || ch == '\t').collect();
        let opens = head.trim_end().chars().next_back().filter(|ch| matches!(ch, '{' | '(' | '['));
        let Some(opens) = opens else { return self.edit(from, to, &format!("\n{indent}"), Kind::Other) };
        let deeper = format!("\n{indent}{}", self.indent.text());
        if rest.starts_with(lines::closing(opens)) {
            let at = (from.0 + 1, deeper.chars().count() - 1);
            return self.edit_to(from, to, &format!("{deeper}\n{indent}"), Kind::Other, Some(Mark { cursor: at, anchor: None }));
        }
        self.edit(from, to, &deeper, Kind::Other);
    }

    /// Take away what is selected, or the character before the cursor, or
    /// among the spaces a line is indented by, those back to the stop
    /// before; at the start of a line, join it to the line before.
    pub fn backspace(&mut self) {
        if let Some((from, to)) = self.selection() {
            return self.edit(from, to, "", Kind::Other);
        }
        let cursor = (self.line, self.at);
        if self.at > 0 {
            let head = &self.lines[self.line][..byte(&self.lines[self.line], self.at)];
            let from = if head.bytes().all(|b| b == b' ') { self.stop_before(cursor) } else { self.at - 1 };
            self.edit((self.line, from), cursor, "", Kind::Erased);
        } else if self.line > 0 {
            self.edit((self.line - 1, self.len(self.line - 1)), cursor, "", Kind::Erased);
        }
    }

    /// The character of the line `at` is on where the stop before it is,
    /// among what the line is indented by.
    fn stop_before(&self, at: Pos) -> usize {
        let head = &self.lines[at.0][..byte(&self.lines[at.0], at.1)];
        match self.indent {
            _ if head.ends_with('\t') => at.1 - 1,
            Indent::Tab => at.1 - 1,
            Indent::Spaces(n) => {
                let spaces = head.bytes().rev().take_while(|&b| b == b' ').count();
                at.1 - ((at.1 - 1) % n + 1).min(spaces)
            }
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
        self.extending = false;
        self.taken = None;
        self.goal = None;
        self.join = false;
        self.bubble = false;
    }

    fn go(&mut self, row: usize, x: f32) {
        let (line, r) = self.line_of(row);
        let text = &self.lines[line];
        let b = self.breaks_of(line);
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
        let b = self.breaks_of(line);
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
    /// What can be done with either is offered beside it. Whether there was
    /// anything to select.
    pub fn select_word(&mut self, row: usize, x: f32) -> bool {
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
        self.extending = false;
        self.grip = word.is_none();
        self.taken = word.map(|(from, to)| Taken { from, to, lines: false });
        match word {
            Some((from, to)) => {
                self.set_mark(Mark { cursor: to, anchor: Some(from) });
                self.join = false;
            }
            None => self.place(row, x),
        }
        self.bubble = true;
        word.is_some()
    }

    /// Select the line that `row` is of, whole; `on` adds it, and the lines
    /// between, to lines already selected so. What can be done with it is
    /// offered beside it.
    pub fn select_line(&mut self, row: usize, on: bool) {
        let (line, _) = self.line_of(row);
        // Lines a change left selected are added to as they stand now.
        let whole = |&(from, to): &(Pos, Pos)| from.1 == 0 && to.1 == self.len(to.0);
        let still = self.selection().filter(whole).map(|(from, to)| Taken { from, to, lines: true });
        let taken = self.taken.filter(|taken| taken.lines).or(still).filter(|_| on && self.selection().is_some());
        let taken = taken.unwrap_or(Taken { from: (line, 0), to: (line, self.len(line)), lines: true });
        self.taken = Some(taken);
        self.extending = false;
        self.grip = false;
        self.take_to((line, 0));
        self.join = false;
        self.bubble = true;
    }

    /// The finger that took a word or a line slid on to column `x` of
    /// `row`: what is between is selected with it, by whole lines where it
    /// took one.
    pub fn spread_to(&mut self, row: usize, x: f32) {
        if self.taken.is_none() {
            return;
        }
        self.go(row, x);
        let to = (self.line, self.at);
        let tail = self.tail;
        self.take_to(to);
        self.tail = tail && (self.line, self.at) == to;
    }

    /// Select what a finger took and what is between it and `to`.
    fn take_to(&mut self, to: Pos) {
        let Some(taken) = self.taken else { return };
        let (from, end) = if taken.lines { ((to.0, 0), (to.0, self.len(to.0))) } else { (to, to) };
        let mark = if from < taken.from { Mark { cursor: from, anchor: Some(taken.to) } } else { Mark { cursor: end.max(taken.to), anchor: Some(taken.from) } };
        self.set_mark(mark);
        self.bubble = false;
    }

    /// The finger that slid on lifted: what can be done with what it
    /// selected is offered.
    pub fn let_go(&mut self) {
        self.bubble = true;
    }

    /// Move the cursor held by its handle to column `x` of `row`.
    pub fn slide_to(&mut self, row: usize, x: f32) {
        self.place(row, x);
        self.grip = true;
    }

    /// A finger tapped the text at column `x` of `row` while the keys that
    /// move the cursor select: what is up to there is selected, too.
    pub fn reach(&mut self, row: usize, x: f32) {
        self.drop_selection();
        self.go(row, x);
        self.goal = None;
        self.join = false;
        self.bubble = self.selection().is_some();
    }

    /// Whether the keys that move the cursor select what they move it over.
    pub fn extending(&self) -> bool {
        self.extending
    }

    /// Have the keys that move the cursor select what they move it over,
    /// from where it is or on from what is selected, or no more; then what
    /// can be done with what they selected is offered.
    pub fn set_extending(&mut self, on: bool) {
        self.extending = on;
        self.grip = false;
        self.bubble = !on && self.selection().is_some();
    }

    /// Select all of the text; the view stays where it is.
    pub fn select_all(&mut self) {
        self.extending = false;
        self.grip = false;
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

    /// Let go of the selection, for the cursor to move from the end it is
    /// at; while the keys that move it select, hold on to it, or start one
    /// at the cursor.
    fn drop_selection(&mut self) -> Option<(Pos, Pos)> {
        if self.extending {
            self.anchor.get_or_insert((self.line, self.at));
            return None;
        }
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
        self.scroll(-(step as isize));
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
        self.go_to((0, 0));
    }

    /// Move the cursor to the end of the text.
    pub fn to_bottom(&mut self) {
        self.go_to(self.last());
    }

    /// Move the cursor to `pos`, and the view to it.
    fn go_to(&mut self, pos: Pos) {
        self.drop_selection();
        self.set_mark(Mark { cursor: pos, anchor: self.anchor });
        self.settled();
    }

    /// Scroll the view so the cursor's row is in it, and where lines do not
    /// wrap, its column.
    fn follow(&mut self) {
        let (row, x) = self.cursor();
        if row < self.top || (row == self.top && self.part > 0.0) {
            (self.top, self.part) = (row, 0.0);
        } else if row >= self.top + self.view {
            (self.top, self.part) = (row + 1 - self.view, 0.0);
        }
        self.follow_across(x);
    }

    /// Scroll the view across so column `x` is in it.
    fn follow_across(&mut self, x: usize) {
        if self.wrap {
            return;
        }
        let (x, near, room) = (x as f32, PAST_END as f32, self.cols as f32);
        if x < self.left + 1.0 {
            self.left = (x - near).max(0.0);
        } else if x > self.left + room - 1.0 {
            self.left = x + near - room;
        }
    }

    /// Bring the cursor's row into view a third of the way down it, for
    /// what is around it to show; a row in view stays where it is. Where
    /// lines do not wrap, the start of what is selected comes into view
    /// too, where the view takes both.
    fn reveal(&mut self) {
        let (row, x) = self.cursor();
        if row < self.top || row >= self.top + self.view {
            self.scroll_to(row.saturating_sub(self.view / 3));
        }
        if let Some((from, _)) = self.selection_spots() {
            self.follow_across(from.1);
        }
        self.follow_across(x);
    }

    /// Scroll the view `rows` rows down the text, or up for fewer than
    /// none, no further than the last row at the bottom of the view.
    pub fn scroll(&mut self, rows: isize) {
        self.stand_at(self.above() + rows as f64);
    }

    /// Scroll the view `rows` rows down the text, a part of one counted in,
    /// or up for fewer than none; whether it moved.
    pub fn scroll_by(&mut self, rows: f32) -> bool {
        let was = self.above();
        self.stand_at(was + f64::from(rows));
        self.above() != was
    }

    /// Scroll the view to have `row` first, no further than the last row
    /// at the bottom of the view.
    pub fn scroll_to(&mut self, row: usize) {
        self.stand_at(row as f64);
    }

    /// Scroll the view to have `above` rows above it, no further than the
    /// last row at the bottom of the view.
    pub fn stand_at(&mut self, above: f64) {
        let above = above.clamp(0.0, self.total().saturating_sub(self.view) as f64);
        self.top = above.floor() as usize;
        self.part = (above - above.floor()) as f32;
    }

    /// Scroll the view `cols` columns to the right where lines do not wrap,
    /// or to the left for fewer than none, no further than the end of the
    /// widest line; whether it moved.
    pub fn scroll_across(&mut self, cols: f32) -> bool {
        let was = self.left;
        let last = if self.wrap { 0 } else { (self.widest() + PAST_END).saturating_sub(self.cols) };
        self.left = (was + cols).clamp(0.0, last as f32);
        self.left != was
    }

    /// Where the cursor and the view are, to come back to them when the
    /// file is next opened.
    pub fn stands(&self) -> (Pos, usize) {
        ((self.line, self.at), self.top)
    }

    /// Put the cursor and the view back where [`Editor::stands`] had them,
    /// as near as the text now allows.
    pub fn come_back(&mut self, ((line, at), top): (Pos, usize)) {
        self.line = line.min(self.lines.len() - 1);
        self.at = at.min(self.len(self.line));
        self.scroll_to(top);
    }

    /// Open the bar that goes to a line by its number.
    pub fn open_goto(&mut self) {
        self.bar = Some(Bar::Goto { line: Line::default() });
        self.bubble = false;
        self.keys = true;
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
        ed.visible(0, 0).into_iter().map(|(_, row)| row.text).collect()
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
        let starts: Vec<(usize, usize)> = ed.visible(0, 0).into_iter().map(|(_, row)| (row.line, row.start)).collect();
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
        assert_eq!(ed.bytes().expect("each byte is written as it was"), bytes);
        let first = ed.visible(0, 0)[0].1.text;
        assert_eq!(first.chars().count(), 9, "one character for the byte");
        assert_eq!(notation(first.chars().last().unwrap()).as_deref(), Some("<e9>"));
        assert_eq!(advance(first.chars().last().unwrap(), 0), 4);
        ed.end();
        ed.backspace();
        typed(&mut ed, "e");
        assert_eq!(ed.bytes().expect("the rest is ASCII"), b"name=cafe\nzh=\xd6\xd0\xce\xc4\nok=\xe4\xb8\xad\n", "the bytes left alone stay as they were");
        let plain = Editor::open("/a".into(), "ok=中\n".as_bytes(), 40, 10).expect("it opens");
        assert!(!plain.strays());
        assert_eq!(plain.bytes().expect("UTF-8 has every character"), "ok=中\n".as_bytes());
        assert_eq!(Editor::open("/a".into(), b"\x7fELF\x02\x01\x01\0", 40, 10), None, "a zero byte is of no text");
        let stands = char::from_u32(encoding::STRAY + 0xff).expect("the private range holds characters").to_string();
        let both = [b"\xff ".as_slice(), stands.as_bytes()].concat();
        assert_eq!(Editor::open("/a".into(), &both, 40, 10), None, "a byte and the character that would stand for it");
        let genuine = Editor::open("/a".into(), stands.as_bytes(), 40, 10).expect("it opens");
        assert_eq!(genuine.bytes().expect("UTF-8 has every character"), stands.as_bytes(), "the character alone is written as itself");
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
        assert_eq!(ed.hits(), [((0, 3), (0, 6)), ((2, 23), (2, 26)), ((3, 3), (3, 6))], "capitals and small letters alike");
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
        assert_eq!(ed.hits().len(), 3, "a capital typed finds small letters, too");
        ed.turn_rule(Rule::Case);
        assert_eq!(ed.hits(), [((2, 23), (2, 25)), ((3, 3), (3, 5))], "until capitals are told apart");
        ed.bar_typed(Some('z'));
        assert_eq!((ed.hits().len(), ed.selected(), ed.find(true)), (0, None, false));
        let mut wide = Editor::new("/a".into(), "名称=中文 名称\n", 40, 10);
        wide.open_find();
        wide.bar_typed(Some('称'));
        assert_eq!(wide.hits(), [((0, 1), (0, 2)), ((0, 7), (0, 8))], "counted in characters");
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

    /// Every change made can be taken back, one after the other.
    fn undone(ed: &mut Editor) -> String {
        while ed.undo() {}
        ed.text()
    }

    #[test]
    fn a_line_is_deleted_copied_and_moved_without_selecting_it() {
        let mut ed = Editor::new("/a".into(), "one\ntwo\nthree\nfour", 40, 10);
        ed.place(1, 2.0);
        ed.duplicate();
        assert_eq!((ed.text().as_str(), ed.at()), ("one\ntwo\ntwo\nthree\nfour", (2, 2)), "the copy is under it, with the cursor");
        assert!(ed.raise_lines());
        assert!(ed.raise_lines());
        assert!(!ed.raise_lines(), "nothing is over the first line");
        assert_eq!(ed.at(), (0, 2));
        ed.delete_lines();
        assert_eq!((ed.text().as_str(), ed.at().0), ("one\ntwo\nthree\nfour", 0));
        assert!(ed.lower_lines());
        assert_eq!(ed.text(), "two\none\nthree\nfour");
        assert_eq!(undone(&mut ed), "one\ntwo\nthree\nfour");
        // Lines selected in part go whole, and stay selected.
        ed.select_word(1, 1.0);
        ed.grab(true);
        ed.extend_to(2, 3.0);
        assert!(ed.lower_lines());
        assert_eq!((ed.text().as_str(), ed.selected().as_deref()), ("one\nfour\ntwo\nthree", Some("two\nthr")));
        assert!(!ed.lower_lines(), "nothing is under the last line");
        ed.delete_lines();
        assert_eq!((ed.text().as_str(), ed.selection()), ("one\nfour", None));
        ed.delete_lines();
        ed.delete_lines();
        assert_eq!((ed.text().as_str(), ed.at()), ("", (0, 0)), "the last line goes too");
        assert_eq!(undone(&mut ed), "one\ntwo\nthree\nfour");
    }

    #[test]
    fn lines_go_in_and_out_by_what_the_file_is_indented_by() {
        let mut ed = Editor::new("/a.json".into(), "{\n  \"a\": {\n    \"b\": 1\n  }\n}\n", 40, 10);
        assert_eq!(ed.indent(), Indent::Spaces(2));
        ed.place(2, 6.0);
        ed.indent_lines();
        assert_eq!((ed.text().lines().nth(2), ed.at()), (Some("      \"b\": 1"), (2, 8)), "the cursor stays on its character");
        ed.outdent_lines();
        ed.outdent_lines();
        ed.outdent_lines();
        ed.outdent_lines();
        assert_eq!((ed.text().lines().nth(2), ed.at()), (Some("\"b\": 1"), (2, 2)), "no further out than the edge");
        assert_eq!(undone(&mut ed), "{\n  \"a\": {\n    \"b\": 1\n  }\n}\n");
        ed.select_all();
        ed.indent_lines();
        assert_eq!(ed.text(), "  {\n    \"a\": {\n      \"b\": 1\n    }\n  }\n", "an empty line stays empty");
        ed.undo();
        ed.set_indent(Indent::Tab);
        ed.place(0, 0.0);
        ed.tab();
        assert!(ed.text().starts_with("\t{"));
    }

    #[test]
    fn a_line_is_made_a_comment_and_code_again_as_its_language_writes_them() {
        for (name, code, comment) in [
            ("/init.rc", "  start adbd", "  # start adbd"),
            ("/a.sh", "reboot", "# reboot"),
            ("/a.java", "\tint x;", "\t// int x;"),
            ("/a.xml", "  <a/>", "  <!-- <a/> -->"),
            ("/a.sql", "drop table a;", "-- drop table a;"),
        ] {
            let mut ed = Editor::new(name.into(), code, 40, 10);
            ed.end();
            ed.comment_lines();
            assert_eq!(ed.text(), comment, "{name}");
            ed.comment_lines();
            assert_eq!(ed.text(), code, "{name}");
        }
        let mut ed = Editor::new("/a.sh".into(), "a\n\n  # b\n", 40, 10);
        ed.select_all();
        ed.comment_lines();
        assert_eq!(ed.text(), "# a\n\n#   # b\n", "lines not all comments become so together");
        ed.comment_lines();
        assert_eq!(ed.text(), "a\n\n  # b\n");
    }

    #[test]
    fn a_bracket_leads_to_the_one_it_goes_with() {
        let mut ed = Editor::new("/a.c".into(), "f(a[1], \"(\") {\n  g();\n}\n", 40, 10);
        ed.place(0, 1.0);
        assert_eq!(ed.brackets(), Some(((0, 1), (0, 11))), "the one in the text in quotes is none");
        assert!(ed.to_bracket());
        assert_eq!(ed.at(), (0, 11));
        assert!(ed.to_bracket());
        assert_eq!(ed.at(), (0, 1), "and back");
        ed.place(1, 2.0);
        assert_eq!(ed.brackets(), None, "none is at the cursor");
        assert!(ed.select_within());
        assert_eq!(ed.selected().as_deref(), Some("\n  g();\n"));
        ed.place(0, 0.0);
        assert!(!ed.select_within(), "nothing is around it");
        let mut open = Editor::new("/a".into(), "(a", 40, 10);
        assert!(!open.to_bracket(), "its other half is missing");
    }

    #[test]
    fn a_new_line_after_an_open_bracket_goes_further_in() {
        let mut ed = Editor::new("/a.json".into(), "{\n  \"a\": 1\n}", 40, 10);
        ed.end();
        ed.newline();
        assert_eq!((ed.text().as_str(), ed.at()), ("{\n  \n  \"a\": 1\n}", (1, 2)));
        let mut pair = Editor::new("/a.c".into(), "    f() {}", 40, 10);
        pair.place(0, 9.0);
        pair.newline();
        assert_eq!((pair.text().lines().last(), pair.at().0), (Some("    }"), 1), "a pair opens round the line typed");
        let mut close = Editor::new("/a.c".into(), "\tx {\n\t\ty;\n\t\t", 40, 10);
        close.to_bottom();
        close.end();
        close.insert('}');
        assert_eq!(close.text(), "\tx {\n\t\ty;\n\t}", "the bracket that closes goes back out");
    }

    #[test]
    fn the_keys_that_move_the_cursor_select_while_they_are_told_to() {
        let mut ed = Editor::new("/a".into(), "one two\nthree four", 40, 10);
        ed.place(0, 4.0);
        ed.set_extending(true);
        ed.right();
        ed.right();
        assert_eq!((ed.selected().as_deref(), ed.selected_count()), (Some("tw"), Some(2)));
        ed.down();
        ed.end();
        assert_eq!((ed.selected().as_deref(), ed.selected_count()), (Some("two\nthree four"), Some(14)));
        ed.home();
        ed.left();
        ed.home();
        assert_eq!(ed.selected().as_deref(), Some("one "), "past where it started, it turns over");
        ed.reach(1, 5.0);
        assert_eq!(ed.selected().as_deref(), Some("two\nthree"), "a tap reaches as far");
        ed.set_extending(false);
        assert!(ed.bubble && !ed.extending());
        ed.right();
        assert_eq!((ed.selected(), ed.at()), (None, (1, 5)));
        ed.set_extending(true);
        ed.right();
        ed.insert('x');
        assert_eq!((ed.text().as_str(), ed.extending()), ("one two\nthreexfour", false), "typing takes its place, and ends it");
    }

    #[test]
    fn a_finger_that_took_a_word_or_a_line_takes_what_it_slides_over() {
        let mut ed = Editor::new("/a".into(), "one two three\nfour\nfive\nsix", 40, 10);
        assert!(ed.select_word(0, 5.0));
        ed.spread_to(0, 9.0);
        assert_eq!(ed.selected().as_deref(), Some("two t"));
        ed.spread_to(0, 5.0);
        assert_eq!(ed.selected().as_deref(), Some("two"), "back on the word, the word");
        ed.spread_to(0, 1.0);
        assert_eq!(ed.selected().as_deref(), Some("ne two"), "the word stays taken the other way, too");
        assert!(!ed.bubble);
        ed.let_go();
        assert!(ed.bubble);
        ed.select_line(1, false);
        assert_eq!(ed.selected().as_deref(), Some("four"));
        ed.select_line(3, true);
        assert_eq!(ed.selected().as_deref(), Some("four\nfive\nsix"), "the lines between");
        ed.select_line(0, true);
        assert_eq!(ed.selected().as_deref(), Some("one two three\nfour"), "from the line first taken");
        ed.select_line(2, false);
        assert_eq!(ed.selected().as_deref(), Some("five"));
    }

    #[test]
    fn a_line_too_long_runs_on_where_lines_do_not_wrap() {
        let long = format!("{}\nb\n\t中x", "0123456789".repeat(10));
        let mut ed = wrapped(&long, 20, 10);
        assert_eq!(ed.total(), 7);
        ed.scroll(1);
        ed.set_wrap(false);
        assert_eq!((ed.total(), ed.top()), (3, 0), "a row for each line");
        assert!((20..=22).contains(&ed.visible(0, 0)[0].1.text.len()), "little more than what is in view");
        assert!(!ed.scroll_across(-5.0), "nothing is before the start");
        assert!(ed.scroll_across(12.5));
        let row = ed.visible(0, 0)[0].1;
        assert_eq!((row.start, row.col, &row.text[..3]), (12, 12, "234"));
        assert_eq!(ed.visible(0, 0)[2].1.text, "", "the short lines are out of view");
        ed.place(0, 33.0);
        assert_eq!((ed.at(), ed.cursor()), ((0, 33), (0, 33)));
        ed.end();
        assert_eq!(ed.at(), (0, 100));
        assert!(ed.left_out() > 80.0, "the view goes with the cursor");
        assert!(!ed.scroll_across(1000.0) || !ed.scroll_across(1000.0), "no further than a little past the end");
        ed.home();
        assert_eq!(ed.left_out(), 0.0);
        ed.place(2, 4.9);
        assert_eq!(ed.at(), (2, 1), "a tab reaches the fourth column, the wide character the sixth");
        ed.set_wrap(true);
        assert_eq!((ed.total(), ed.left_out()), (7, 0.0));
    }

    #[test]
    fn the_view_scrolls_by_parts_of_a_row_and_shows_the_rows_it_cuts() {
        let text: String = (0..30).map(|n| format!("line {n}\n")).collect();
        let mut ed = Editor::new("/a".into(), &text, 40, 10);
        assert!(ed.scroll_by(2.25));
        assert_eq!((ed.top(), ed.part(), ed.above()), (2, 0.25, 2.25));
        let rows: Vec<(isize, usize)> = ed.visible(1, 1).into_iter().map(|(i, row)| (i, row.line)).collect();
        assert_eq!((rows[0], rows[rows.len() - 1], rows.len()), ((-1, 1), (10, 12), 12));
        assert!(ed.scroll_by(100.0));
        assert_eq!((ed.above(), ed.scroll_by(1.0)), (21.0, false), "the end is where it stops");
        ed.stand_at(3.5);
        ed.place(3, 0.0);
        ed.down();
        assert_eq!((ed.top(), ed.part()), (3, 0.5), "a cursor whole in view leaves it so");
        ed.up();
        assert_eq!((ed.top(), ed.part()), (3, 0.0), "a row cut in part comes whole into view with the cursor");
        ed.scroll_to(12);
        ed.place(14, 2.0);
        let stood = ed.stands();
        let mut again = Editor::new("/a".into(), &text, 40, 10);
        again.come_back(stood);
        assert_eq!((again.at(), again.top()), ((14, 2), 12));
        let mut less = Editor::new("/a".into(), "a\nb", 40, 10);
        less.come_back(stood);
        assert_eq!((less.at(), less.top()), ((1, 1), 0), "as near as a file made shorter has");
    }

    #[test]
    fn finding_goes_by_whole_words_patterns_and_what_is_selected() {
        let text = "ro.adb=1\nadbd=2\nro.sys.adb=30\nx=4\n";
        let mut ed = Editor::new("/a".into(), text, 40, 10);
        ed.open_find();
        for ch in "adb".chars() {
            ed.bar_typed(Some(ch));
        }
        assert_eq!(ed.hits().len(), 3);
        ed.turn_rule(Rule::Word);
        assert_eq!(ed.hits(), [((0, 3), (0, 6)), ((2, 7), (2, 10))], "not in the middle of a word");
        ed.turn_rule(Rule::Word);
        ed.turn_rule(Rule::Regex);
        for _ in 0..3 {
            ed.bar_typed(None);
        }
        for ch in r"^(\S+)=(\d+".chars() {
            ed.bar_typed(Some(ch));
        }
        assert!(matches!(&ed.bar, Some(Bar::Find { wrong: true, hits, .. }) if hits.is_empty()), "a pattern not yet whole");
        ed.bar_typed(Some(')'));
        assert_eq!(ed.hits().len(), 4);
        ed.type_into(Field::With);
        for ch in "$2=$1".chars() {
            ed.bar_typed(Some(ch));
        }
        assert_eq!(ed.replace_all(), 4);
        assert_eq!(ed.text(), "1=ro.adb\n2=adbd\n30=ro.sys.adb\n4=x\n", "what the pattern took goes where it is named");
        ed.undo();
        assert_eq!(ed.text(), text);
        ed.close_bar();
        ed.select_line(1, false);
        ed.select_line(2, true);
        ed.open_find();
        assert!(ed.can_look_within());
        assert_eq!(ed.hits().len(), 2, "only the lines selected, looking for what was looked for last");
        ed.turn_rule(Rule::Within);
        assert_eq!(ed.hits().len(), 4);
        ed.bar_typed(Some('x'));
        assert!(matches!(&ed.bar, Some(Bar::Find { query, .. }) if query.as_str() == "x"), "the first letter takes the place of what it came with");
    }

    #[test]
    fn a_file_is_read_and_saved_in_the_encoding_chosen() {
        let bytes = b"\xc4\xe3\xba\xc3\xca\xc0\xbd\xe7\r\n";
        let mut ed = Editor::open("/a.txt".into(), bytes, 40, 10).expect("it opens");
        assert_eq!((ed.format(), ed.text().as_str()), (Format { encoding: Encoding::Gb18030, crlf: true }, "你好世界\r\n"));
        assert_eq!(ed.bytes().expect("it has them all"), bytes);
        assert!(!ed.changed());
        assert!(ed.read_as(Encoding::Utf8), "the same bytes, read as another");
        assert!(ed.strays());
        assert_eq!(ed.bytes().expect("they are kept"), bytes);
        assert!(ed.read_as(Encoding::Gb18030));
        ed.set_format(Format { encoding: Encoding::Utf8, crlf: false });
        assert!(ed.changed(), "saved as another, the file changes");
        assert!(!ed.read_as(Encoding::Big5), "a file with changes is not read again");
        assert_eq!(ed.bytes().expect("UTF-8 has every character"), "你好世界\n".as_bytes());
        ed.saved();
        assert!(!ed.changed());
        ed.set_format(Format { encoding: Encoding::Windows1252, crlf: false });
        assert_eq!(ed.bytes(), Err(((0, 0), '你')), "the first character it has nothing for");
    }

    #[test]
    fn the_text_is_counted_by_lines_words_and_characters() {
        assert_eq!(Editor::new("/a".into(), "", 40, 10).count(), (0, 0));
        assert_eq!(Editor::new("/a".into(), "one two\n三个字 x\n", 40, 10).count(), (14, 6), "each Chinese character is a word");
    }

    #[test]
    fn lines_selected_and_changed_are_added_to_as_they_stand() {
        let mut ed = Editor::new("/a.sh".into(), "\tone\n\ttwo\nthree\nfour\n", 40, 10);
        ed.select_line(1, false);
        ed.outdent_lines();
        assert_eq!(ed.selected().as_deref(), Some("two"));
        ed.select_line(0, true);
        assert_eq!(ed.selected().as_deref(), Some("\tone\ntwo"));
        ed.select_line(1, false);
        ed.lower_lines();
        ed.select_line(3, true);
        assert_eq!((ed.text().as_str(), ed.selected().as_deref()), ("\tone\nthree\ntwo\nfour\n", Some("two\nfour")));
        // A finger still down as the text changes under it takes no more.
        ed.insert('x');
        ed.spread_to(0, 2.0);
        assert_eq!((ed.selection(), ed.at()), (None, (2, 1)));
    }

    /// A hundred files, each worked on by sixty things picked blindly: the
    /// rows, the colors and what is found are after each as if the text had
    /// just been opened, and all of it is taken back and done again.
    #[test]
    fn whatever_is_done_the_view_is_of_the_text_and_all_of_it_can_be_undone() {
        let starts = [
            ("a.java", "class A {\n\t/* one\n\t two */ int n = 0;\n\n    if (n) { f(\"a b\"); }\n}\n"),
            ("a.sh", "#!/bin/sh\ncat <<EOF\n中文 $A\nEOF\necho 'one\ntwo' # end"),
            ("a.xml", "<a b=\"c\">\n<!-- x\n y --> 文字 &amp;\n</a>\n"),
            ("a.txt", ""),
        ];
        let mut seed = 11u32;
        let mut pick = |n: usize| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (seed >> 16) as usize % n
        };
        for run in 0..100 {
            let (path, start) = starts[run % starts.len()];
            let mut ed = Editor::new(path.into(), start, 12 + pick(9), 5);
            ed.set_wrap(pick(3) > 0);
            let mut done = Vec::new();
            for _ in 0..60 {
                let (row, x) = (pick(ed.total() + 1), pick(24) as f32 / 1.5);
                let step = pick(34);
                done.push(step);
                match step {
                    0..3 => ['a', '中', '"', '{', '*', '/', '\t', '#'].iter().cycle().skip(pick(8)).take(3).for_each(|&ch| ed.insert(ch)),
                    3 => ed.newline(),
                    4 => ed.backspace(),
                    5 => ed.delete(),
                    6 => _ = ed.cut(),
                    7 => ed.paste("one\n/* 二\n*/ }\n"),
                    8 => ed.paste("é"),
                    9..13 => ed.place(row, x),
                    13 => _ = ed.select_word(row, x),
                    14 => ed.select_line(row, pick(2) > 0),
                    15 => ed.spread_to(row, x),
                    16 => ed.extend_to(row, x),
                    17 => ed.reach(row, x),
                    18 => ed.set_extending(pick(2) > 0),
                    19 => ed.delete_lines(),
                    20 => ed.duplicate(),
                    21 => _ = ed.raise_lines(),
                    22 => _ = ed.lower_lines(),
                    23 => ed.indent_lines(),
                    24 => ed.outdent_lines(),
                    25 => ed.comment_lines(),
                    26 => _ = ed.undo(),
                    27 => _ = ed.redo(),
                    28 => _ = ed.select_within(),
                    29 => [Editor::left, Editor::right, Editor::up, Editor::down, Editor::home, Editor::end][pick(6)](&mut ed),
                    30 => ed.resize(10 + pick(12), 3 + pick(5)),
                    31 => ed.set_wrap(pick(2) > 0),
                    32 => {
                        ed.open_find();
                        ['a', '中'].iter().take(1 + pick(2)).for_each(|&ch| ed.bar_typed(Some(ch)));
                        ed.type_into(Field::With);
                        ed.bar_typed(Some('b'));
                        if pick(2) > 0 {
                            ed.replace();
                        } else {
                            ed.replace_all();
                        }
                        ed.close_bar();
                    }
                    _ => ed.stand_at(row as f64 + 0.4),
                }
                let text = ed.text();
                let told = |what: &str| format!("{what} of {path} after {done:?}: {text:?}");
                let mut fresh = Editor::new(path.into(), &text, ed.width, ed.view());
                fresh.set_wrap(ed.wraps());
                ed.read_on();
                fresh.paint.read_to(&fresh.lines, usize::MAX);
                assert_eq!(ed.total(), fresh.total(), "{}", told("rows"));
                let (last, _) = ed.line_of((ed.top() + ed.view()).min(ed.total() - 1));
                assert!(last < ed.paint.known() || ed.paint.known() == 1, "{}", told("what is read"));
                for line in 0..ed.paint.known().min(ed.line_count()) {
                    assert_eq!(ed.tints(line), fresh.tints(line), "{}", told(&format!("the colors of line {line}")));
                }
                let (line, at) = ed.at();
                assert!(line < ed.line_count() && at <= ed.lines[line].chars().count(), "{}", told("the cursor"));
                assert!(ed.selection().is_none_or(|(from, to)| from < to), "{}", told("the selection"));
                assert!(ed.above() >= 0.0 && ed.top() < ed.total(), "{}", told("the view"));
                ed.visible(1, 1);
            }
            while ed.redo() {}
            let end = ed.text();
            while ed.undo() {}
            assert_eq!(ed.text(), start, "all undone, after {done:?}");
            while ed.redo() {}
            assert_eq!(ed.text(), end, "all done again, after {done:?}");
        }
    }
}
