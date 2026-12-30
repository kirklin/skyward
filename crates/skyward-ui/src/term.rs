//! The terminal page: what a shell has written, kept as a screen of cells
//! by a terminal emulator and as the rows gone off its top, what of it is
//! selected, and the bytes each key sends the shell.

use crate::select;
use crate::widgets::Cap;
use std::num::NonZeroU16;
use unicode_width::UnicodeWidthChar;
use vt100::Color;

mod view;

pub use view::*;

/// Lines kept above the screen to scroll back to.
const SCROLLBACK: usize = 5000;

/// The type sizes the terminal takes, in dp, and the one it starts with.
/// At the smallest a phone's width holds eighty columns.
pub const TEXT_DP: std::ops::RangeInclusive<u8> = 7..=20;
pub const TEXT_START_DP: u8 = 12;

/// What stands in the last column of a row where a wide character, with no
/// room there, went to the next: vt100 counts a row that ends in a blank as
/// a line's end, and with this in it as one that wrapped, which it is. It
/// is no character of the text; no program writes it, as the last code
/// point kept for private use.
const GAP: char = '\u{10fffd}';

/// A key of the terminal's own two rows, between its screen and the
/// keyboard: those a phone's keyboard lacks or keeps a layer away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TermKey {
    Esc,
    Tab,
    /// Held for the next key typed.
    Ctrl,
    Alt,
    Char(char),
    /// Put the keyboard away for the screen to take its room, or bring it
    /// back.
    Keyboard,
    Home,
    End,
    PageUp,
    PageDown,
    Left,
    Up,
    Down,
    Right,
}

/// The terminal's own keys, in the order each row shows them.
pub const TERM_KEYS: [[TermKey; 8]; 2] = [
    [TermKey::Esc, TermKey::Char('/'), TermKey::Char('-'), TermKey::Char('|'), TermKey::Home, TermKey::Up, TermKey::End, TermKey::PageUp],
    [TermKey::Tab, TermKey::Ctrl, TermKey::Alt, TermKey::Keyboard, TermKey::Left, TermKey::Down, TermKey::Right, TermKey::PageDown],
];

/// What is done with the terminal beside typing into it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TermAct {
    /// Take what is selected, to put in here or in the editor.
    Copy,
    /// Type what was copied.
    Paste,
    SelectAll,
    /// Open the list under the round button.
    Menu,
    /// Set the type a size larger, or smaller.
    Larger,
    Smaller,
    /// Let go of all the shell wrote but the line it is on.
    Clear,
    /// End the shell with whatever it runs, and start another.
    Restart,
    /// Back from what was written before to the live screen.
    Bottom,
}

/// A place in what the shell wrote: a row, counted from the first it ever
/// wrote, and the edge before a column of it.
pub type Place = (usize, u16);

/// What the programs on the terminal ask of it beside what they write.
#[derive(Default)]
struct Asked {
    /// The answers to what they ask it, to be sent to them.
    answers: Vec<u8>,
    bell: bool,
    /// How many rows are gone for good, off the far end of those kept.
    dropped: usize,
}

impl vt100::Callbacks for Asked {
    fn audible_bell(&mut self, _: &mut vt100::Screen) {
        self.bell = true;
    }

    fn visual_bell(&mut self, _: &mut vt100::Screen) {
        self.bell = true;
    }

    fn on_scroll(&mut self, _: vt100::capture::RowContents<'_>, alternate_screen: bool) {
        // A full-screen program's own screen keeps no rows.
        if !alternate_screen {
            self.dropped += 1;
        }
    }

    /// A program asks what the terminal is, whether it is well, how large
    /// it is, or where the cursor stands, and waits for the answer.
    fn unhandled_csi(&mut self, screen: &mut vt100::Screen, i1: Option<u8>, _: Option<u8>, params: &[&[u16]], c: char) {
        let first = params.first().and_then(|p| p.first()).copied().unwrap_or(0);
        let (rows, cols) = screen.size();
        let answer = match (i1, c, first) {
            (None, 'n', 5) => "\x1b[0n".to_string(),
            (None, 'n', 6) => {
                let (row, col) = screen.cursor_position();
                format!("\x1b[{};{}R", row + 1, (col + 1).min(cols.get()))
            }
            (None, 'c', 0) => "\x1b[?1;2c".to_string(),
            (Some(b'>'), 'c', 0) => "\x1b[>0;0;0c".to_string(),
            (None, 't', 18) => format!("\x1b[8;{rows};{cols}t"),
            _ => return,
        };
        self.answers.extend_from_slice(answer.as_bytes());
    }
}

/// What comes of what the shell wrote, beside its screen.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Told {
    /// To be sent to the shell.
    pub answers: Vec<u8>,
    pub bell: bool,
}

/// A shell's screen as it has written it, and whether the shell still runs.
pub struct Term {
    parser: vt100::Parser<Asked>,
    /// Once the shell has ended, its screen stays up until Enter starts
    /// another.
    pub running: bool,
    /// Ctrl and Alt are held for the next key typed.
    pub ctrl: bool,
    pub alt: bool,
    /// The keyboard is up.
    pub keys: bool,
    /// The list under the round button is open.
    pub menu: bool,
    /// What can be done with the selection is offered beside it.
    pub bubble: bool,
    /// The end of the selection that moves, and the one that stays.
    mark: Option<(Place, Place)>,
    /// All there was has been selected.
    pub whole: bool,
    /// Where the screen was held with nothing there to select.
    spot: Option<Place>,
    /// The rows and columns the shell was last told its screen holds.
    pub told: (u16, u16),
    /// The start of a character whose end has not come yet, where whether
    /// it is wide decides what goes in the row's last column.
    cut: Vec<u8>,
}

/// Have the screen of `parser` take `bytes`, a [`GAP`] put in ahead of each
/// wide character the last column has no room for. Returned are the bytes
/// of a character cut short that this could not be told of.
fn take<'a>(parser: &mut vt100::Parser<Asked>, bytes: &'a [u8]) -> &'a [u8] {
    let mut from = 0;
    let mut at = 0;
    // A wide character takes three bytes or four.
    while let Some(i) = bytes[at..].iter().position(|&b| b >= 0xe1).map(|i| at + i) {
        let long = if bytes[i] < 0xf0 { 3 } else { 4 };
        parser.process(&bytes[from..i]);
        from = i;
        if one_column_left(parser.screen()) {
            let Some(whole) = bytes.get(i..i + long) else {
                if std::str::from_utf8(&bytes[i..]).is_err_and(|e| e.valid_up_to() == 0 && e.error_len().is_none()) {
                    return &bytes[i..];
                }
                break;
            };
            let wide = std::str::from_utf8(whole).ok().and_then(|s| s.chars().next()).and_then(char::width).is_some_and(|w| w > 1);
            if wide {
                parser.process(GAP.encode_utf8(&mut [0; 4]).as_bytes());
            }
        }
        at = (i + long).min(bytes.len());
    }
    parser.process(&bytes[from..]);
    &[]
}

/// Whether the next character goes in the last column of its row, with
/// nothing there yet.
fn one_column_left(screen: &vt100::Screen) -> bool {
    let ((row, col), (_, cols)) = (screen.cursor_position(), screen.size());
    cols.get() > 1 && col == cols.get() - 1 && screen.cell(row, col).is_some_and(|cell| !cell.has_contents() && !cell.is_wide_continuation())
}

/// Whether a cell holds no more than the room a wide character did not fit
/// in.
fn is_gap(cell: &vt100::Cell) -> bool {
    cell.contents().starts_with(GAP)
}

fn size(rows: u16, cols: u16) -> (NonZeroU16, NonZeroU16) {
    (NonZeroU16::new(rows).expect("a screen has rows"), NonZeroU16::new(cols).expect("a screen has columns"))
}

fn parser(rows: u16, cols: u16) -> vt100::Parser<Asked> {
    let (rows, cols) = size(rows, cols);
    vt100::Parser::new_with_callbacks(rows, cols, SCROLLBACK, Asked::default())
}

impl Term {
    /// A blank screen of `rows` by `cols` for a shell that has just started.
    pub fn new(rows: u16, cols: u16) -> Term {
        Term {
            parser: parser(rows, cols),
            running: true,
            ctrl: false,
            alt: false,
            keys: true,
            menu: false,
            bubble: false,
            mark: None,
            whole: false,
            spot: None,
            told: (rows, cols),
            cut: Vec::new(),
        }
    }

    /// The rows and columns of the screen.
    pub fn size(&self) -> (u16, u16) {
        let (rows, cols) = self.screen().size();
        (rows.get(), cols.get())
    }

    pub fn screen(&self) -> &vt100::Screen {
        self.parser.screen()
    }

    /// A program has the whole screen to itself, and keeps no rows gone off
    /// its top: `vi`, or a pager.
    pub fn full_screen(&self) -> bool {
        self.screen().alternate_screen()
    }

    /// The first row of the live screen.
    fn live(&self) -> usize {
        if self.full_screen() { 0 } else { self.parser.callbacks().dropped + self.screen().scrollback_len() }
    }

    /// The oldest row kept.
    fn oldest(&self) -> usize {
        self.live() - self.screen().scrollback_len()
    }

    /// The first row in view.
    pub fn top(&self) -> usize {
        self.live() - self.screen().scrollback()
    }

    /// How far through what is kept the view stands.
    pub fn view(&self) -> select::View {
        let (rows, _) = self.screen().size();
        let (kept, rows) = (self.screen().scrollback_len(), usize::from(rows.get()));
        select::View { total: kept + rows, shown: rows, above: (kept - self.screen().scrollback()) as f64 }
    }

    /// Whether what the shell wrote before is in view, not the live screen.
    pub fn scrolled(&self) -> bool {
        self.screen().scrollback() > 0
    }

    /// Take what the shell wrote. The live screen follows it; a view
    /// scrolled back stays on the rows it shows, and what is selected stays
    /// selected while its rows are kept.
    pub fn feed(&mut self, bytes: &[u8]) -> Told {
        let (full, live) = (self.full_screen(), self.live());
        if self.cut.is_empty() {
            self.cut = take(&mut self.parser, bytes).to_vec();
        } else {
            let mut whole = std::mem::take(&mut self.cut);
            whole.extend_from_slice(bytes);
            self.cut = take(&mut self.parser, &whole).to_vec();
        }
        // A program that took the screen, gave it back or started it afresh
        // left none of the rows there were.
        if self.full_screen() != full || self.live() < live {
            self.unselect();
        }
        self.whole = false;
        let oldest = self.oldest();
        if let Some((a, b)) = self.mark {
            let kept = |place: Place| if place.0 < oldest { (oldest, 0) } else { place };
            let (a, b) = (kept(a), kept(b));
            if a == b {
                self.unselect();
            } else {
                self.mark = Some((a, b));
            }
        }
        let asked = self.parser.callbacks_mut();
        Told { answers: std::mem::take(&mut asked.answers), bell: std::mem::take(&mut asked.bell) }
    }

    /// Scroll back through what went off the top by `rows`, or forward
    /// with a negative count; the view stays between the oldest line kept
    /// and the live screen.
    pub fn scroll(&mut self, rows: isize) {
        let screen = self.parser.screen_mut();
        let at = screen.scrollback().saturating_add_signed(rows);
        screen.set_scrollback(at);
        self.bubble = false;
    }

    /// Scroll to where `above` of the rows kept are above the view.
    pub fn scroll_to(&mut self, above: usize) {
        let screen = self.parser.screen_mut();
        screen.set_scrollback(screen.scrollback_len().saturating_sub(above));
        self.bubble = false;
    }

    /// Back to the live screen.
    pub fn to_bottom(&mut self) {
        self.parser.screen_mut().set_scrollback(0);
    }

    /// Let go of every row but the line the cursor is on, which goes to the
    /// top of the screen: the program on the terminal, which counts from
    /// where the cursor is, carries on there.
    pub fn clear(&mut self) {
        self.unselect();
        self.to_bottom();
        let (row, _) = self.screen().cursor_position();
        // The line may have started on rows above.
        let first = (0..row).rev().take_while(|&above| self.screen().row_wrapped(above)).last().unwrap_or(row);
        if first > 0 {
            self.parser.process(format!("\x1b[{first}S\x1b[{first}A").as_bytes());
        }
        self.parser.process(b"\x1b[3J");
    }

    /// Fit the screen to `rows` by `cols`. Lines wrap afresh at a new
    /// width, none of them cut short, but for those of a full-screen
    /// program, which draws itself again. A view scrolled back stays about
    /// where it was.
    pub fn resize(&mut self, rows: u16, cols: u16) {
        let new = size(rows, cols);
        let old = self.screen().size();
        if new == old {
            return;
        }
        if old.1 != new.1 {
            self.unselect();
            let view = self.view();
            if self.full_screen() {
                self.parser.set_size(new.0, new.1);
            } else {
                self.parser = self.wrapped_at(rows, cols);
            }
            if (view.total - view.shown) as f64 > view.above {
                let along = (view.above / (view.total - view.shown) as f64) as f32;
                let kept = self.screen().scrollback_len();
                self.scroll_to((along * kept as f32).round() as usize);
            }
            return;
        }
        let (scrolled, top) = (self.scrolled(), self.top());
        self.parser.set_size(new.0, new.1);
        if scrolled {
            let back = self.live().saturating_sub(top);
            self.parser.screen_mut().set_scrollback(back);
        }
    }

    /// The live screen and all kept above it written again on a screen of
    /// `rows` by `cols`, the cursor on the character it was on.
    fn wrapped_at(&mut self, rows: u16, cols: u16) -> vt100::Parser<Asked> {
        self.to_bottom();
        let (before, after) = self.written();
        let mut new = parser(rows, cols);
        let gone = |new: &vt100::Parser<Asked>| new.callbacks().dropped + new.screen().scrollback_len();
        take(&mut new, before.as_bytes());
        new.process(b"\x1b7");
        let live = gone(&new);
        take(&mut new, after.as_bytes());
        // The cursor's row went up as far as the rows after it pushed it.
        let up = gone(&new) - live;
        new.process(b"\x1b8");
        if up > 0 {
            new.process(format!("\x1b[{up}A").as_bytes());
        }
        let screen = self.screen();
        new.process(screen.attributes_formatted().as_bytes());
        new.process(screen.input_mode_formatted().as_bytes());
        if screen.hide_cursor() {
            new.process(b"\x1b[?25l");
        }
        new
    }

    /// All that is kept as a program would write it, a line that wrapped
    /// written as one: what comes before the cursor, and what comes after.
    fn written(&mut self) -> (String, String) {
        let kept = self.screen().scrollback_len();
        let (rows, cols) = self.screen().size();
        let (rows, cols) = (usize::from(rows.get()), cols.get());
        let (cursor_row, cursor_col) = self.screen().cursor_position();
        let cursor_row = kept + usize::from(cursor_row);
        let mut out = String::new();
        let mut before = None;
        let mut style = Style::default();
        // Rows with nothing on them under the last line written are not
        // lines of what was written.
        let mut blank = 0;
        for row in 0..kept + rows {
            let place = self.show(row, kept);
            let screen = self.parser.screen();
            let cells: Vec<Option<&vt100::Cell>> = (0..cols).map(|col| screen.cell(place, col)).collect();
            let wrapped = screen.row_wrapped(place);
            let drawn = |cell: &Option<&vt100::Cell>| cell.is_some_and(|cell| cell.has_contents() || cell.is_wide_continuation() || Style::of(cell) != Style::default());
            let end = cells.iter().rposition(drawn).map_or(0, |last| last + 1);
            if end == 0 && row != cursor_row {
                blank += 1;
                continue;
            }
            out.extend(std::iter::repeat_n("\r\n", std::mem::take(&mut blank)));
            for (col, cell) in cells.iter().enumerate().take(end) {
                if row == cursor_row && col == usize::from(cursor_col) {
                    before = Some(std::mem::take(&mut out));
                }
                let Some(cell) = cell.filter(|cell| !cell.is_wide_continuation() && !is_gap(cell)) else { continue };
                let to = Style::of(cell);
                if to != style {
                    to.write(&mut out);
                    style = to;
                }
                out.push_str(if cell.has_contents() { cell.contents() } else { " " });
            }
            if row == cursor_row && usize::from(cursor_col) >= end {
                let past = usize::from(cursor_col) - end;
                if past > 0 {
                    out.push_str(&format!("\x1b[{past}C"));
                }
                before = Some(std::mem::take(&mut out));
            }
            // A blank row's break is written with the next row that is not.
            if !wrapped {
                blank += 1;
            }
        }
        self.to_bottom();
        (before.expect("the cursor is on the live screen"), out)
    }

    /// Bring row `row` of all kept, the oldest first and `kept` of them
    /// above the live screen, into view, and tell where in the view it is.
    fn show(&mut self, row: usize, kept: usize) -> u16 {
        self.parser.screen_mut().set_scrollback(kept.saturating_sub(row));
        u16::try_from(row.saturating_sub(kept)).expect("a row of the screen")
    }

    /// The bytes a character sends with what is held: Ctrl turns it into
    /// its control code, and Alt puts Esc before it.
    fn sent(ch: char, ctrl: bool, alt: bool) -> Vec<u8> {
        let mut out = if alt { vec![0x1b] } else { Vec::new() };
        match control(ch).filter(|_| ctrl) {
            Some(code) => out.push(code),
            None => out.extend_from_slice(ch.encode_utf8(&mut [0; 4]).as_bytes()),
        }
        out
    }

    /// What a key of the keyboard sends; `shifted` makes a letter a
    /// capital.
    pub fn typed(&mut self, cap: Cap, shifted: bool) -> Vec<u8> {
        if matches!(cap, Cap::Shift | Cap::Show(_)) {
            return Vec::new();
        }
        self.unselect();
        self.to_bottom();
        let (ctrl, alt) = (std::mem::take(&mut self.ctrl), std::mem::take(&mut self.alt));
        match cap {
            Cap::Char(ch) => Term::sent(if shifted { ch.to_ascii_uppercase() } else { ch }, ctrl, alt),
            Cap::Space => Term::sent(' ', ctrl, alt),
            // What a terminal's backspace sends, which the line discipline
            // and the shell both take as erasing.
            Cap::Backspace => Term::sent('\x7f', false, alt),
            Cap::Enter => Term::sent('\r', false, alt),
            Cap::Shift | Cap::Show(_) => unreachable!("handled above"),
        }
    }

    /// What a key of the terminal's own rows sends. The arrows, Home and
    /// End send what the program reading them has asked for: cursor keys,
    /// or the keys of an application. Page up and down go to a program that
    /// has the screen to itself; at the shell they turn back through what
    /// it wrote.
    pub fn key(&mut self, key: TermKey) -> Vec<u8> {
        match key {
            TermKey::Ctrl => {
                self.ctrl.toggle();
                return Vec::new();
            }
            TermKey::Alt => {
                self.alt.toggle();
                return Vec::new();
            }
            TermKey::Keyboard => {
                self.keys.toggle();
                self.bubble = false;
                return Vec::new();
            }
            TermKey::PageUp | TermKey::PageDown if !self.full_screen() => {
                let page = self.view().shown as isize - 1;
                self.scroll(if key == TermKey::PageUp { page } else { -page });
                return Vec::new();
            }
            _ => {}
        }
        self.unselect();
        self.to_bottom();
        let (ctrl, alt) = (std::mem::take(&mut self.ctrl), std::mem::take(&mut self.alt));
        // Ctrl and Alt go with a key that is no character as a number.
        let with = 1 + 2 * u8::from(alt) + 4 * u8::from(ctrl);
        let cursor = |last: char| match with {
            1 if self.screen().application_cursor() => format!("\x1bO{last}"),
            1 => format!("\x1b[{last}"),
            _ => format!("\x1b[1;{with}{last}"),
        };
        let page = |n: u8| if with == 1 { format!("\x1b[{n}~") } else { format!("\x1b[{n};{with}~") };
        match key {
            TermKey::Esc => return Term::sent('\x1b', false, alt),
            TermKey::Tab => return Term::sent('\t', false, alt),
            TermKey::Char(ch) => return Term::sent(ch, ctrl, alt),
            TermKey::Up => cursor('A'),
            TermKey::Down => cursor('B'),
            TermKey::Right => cursor('C'),
            TermKey::Left => cursor('D'),
            TermKey::Home => cursor('H'),
            TermKey::End => cursor('F'),
            TermKey::PageUp => page(5),
            TermKey::PageDown => page(6),
            TermKey::Ctrl | TermKey::Alt | TermKey::Keyboard => unreachable!("handled above"),
        }
        .into_bytes()
    }

    /// What a drag over a program that has the screen to itself sends it:
    /// the arrow up for each row a finger going down pulls into view, and
    /// the arrow down for each going up.
    pub fn turn(&self, rows: isize) -> Vec<u8> {
        let (lead, last) = (if self.screen().application_cursor() { "\x1bO" } else { "\x1b[" }, if rows > 0 { 'A' } else { 'B' });
        format!("{lead}{last}").repeat(rows.unsigned_abs()).into_bytes()
    }

    /// What typing `text` in one go sends: each line's end as Enter, and
    /// all of it marked as put in where the program asks for that.
    pub fn pasted(&mut self, text: &str) -> Vec<u8> {
        self.unselect();
        self.to_bottom();
        let text = text.replace("\r\n", "\r").replace('\n', "\r");
        if self.screen().bracketed_paste() {
            // Nothing put in ends the mark early.
            format!("\x1b[200~{}\x1b[201~", text.replace('\x1b', "")).into_bytes()
        } else {
            text.into_bytes()
        }
    }

    /// What is selected, from its start to its end.
    pub fn selection(&self) -> Option<(Place, Place)> {
        self.mark.map(|(a, b)| if a < b { (a, b) } else { (b, a) })
    }

    /// Where what can be done is offered with nothing selected.
    pub fn spot(&self) -> Option<Place> {
        self.spot
    }

    /// Select nothing, and offer nothing to do with it.
    pub fn unselect(&mut self) {
        self.mark = None;
        self.whole = false;
        self.spot = None;
        self.bubble = false;
    }

    /// The cell of the view at `row`, `col`, a wide character's second half
    /// told as its first, with the column it starts at.
    fn cell_at(&self, row: u16, col: u16) -> Option<(&vt100::Cell, u16)> {
        let cell = self.screen().cell(row, col)?;
        if cell.is_wide_continuation() && col > 0 {
            return Some((self.screen().cell(row, col - 1)?, col - 1));
        }
        Some((cell, col))
    }

    /// The character of the view at `row`, `col`, and the columns it takes
    /// up; none where nothing is written.
    fn char_at(&self, row: u16, col: u16) -> Option<(char, u16, u16)> {
        let (cell, from) = self.cell_at(row, col)?;
        let ch = ink(cell)?;
        Some((ch, from, from + if cell.is_wide() { 2 } else { 1 }))
    }

    /// The columns of row `row` of the view characters stand in: all but
    /// one a wide character did not fit in.
    fn filled(&self, row: u16) -> u16 {
        let cols = self.size().1;
        if self.screen().cell(row, cols - 1).is_some_and(is_gap) { cols - 1 } else { cols }
    }

    /// Select the word at column `x` of row `row` of the view, a path or a
    /// property's name whole, over the end of a row that wraps; with
    /// nothing written there, select nothing. What can be done is offered
    /// there either way.
    pub fn select_word(&mut self, row: u16, x: f32) {
        self.unselect();
        self.bubble = true;
        let (rows, cols) = self.screen().size();
        let (rows, cols) = (rows.get(), cols.get());
        let (row, col, top) = (row.min(rows - 1), (x.max(0.0) as u16).min(cols - 1), self.top());
        let Some((ch, from, to)) = self.char_at(row, col) else {
            self.spot = Some((top + usize::from(row), col));
            return;
        };
        let (mut a, mut b) = ((row, from), (row, to));
        if in_word(ch) {
            let word = |row: u16, col: u16| self.char_at(row, col).filter(|&(ch, ..)| in_word(ch));
            loop {
                let before = match a {
                    (0, 0) => None,
                    (row, 0) => self.screen().row_wrapped(row - 1).then(|| (row - 1, self.filled(row - 1) - 1)),
                    (row, col) => Some((row, col - 1)),
                };
                let Some((row, (_, from, _))) = before.and_then(|(row, col)| Some((row, word(row, col)?))) else { break };
                a = (row, from);
            }
            loop {
                let after = match b {
                    (row, col) if col < self.filled(row) => Some((row, col)),
                    (row, _) => (row + 1 < rows && self.screen().row_wrapped(row)).then_some((row + 1, 0)),
                };
                let Some((row, (_, _, to))) = after.and_then(|(row, col)| Some((row, word(row, col)?))) else { break };
                b = (row, to);
            }
        }
        let place = |(row, col): (u16, u16)| (top + usize::from(row), col);
        self.mark = Some((place(b), place(a)));
    }

    /// Select all that is kept, to the last character written; the view
    /// stays where it is.
    pub fn select_all(&mut self) {
        self.unselect();
        let back = self.screen().scrollback();
        self.to_bottom();
        let (rows, cols) = self.screen().size();
        let end = |row: u16| (0..cols.get()).rev().find_map(|col| self.char_at(row, col).map(|(_, _, to)| to));
        let last = (0..rows.get()).rev().find_map(|row| Some((self.live() + usize::from(row), end(row)?)));
        self.mark = last.map(|to| (to, (self.oldest(), 0)));
        self.parser.screen_mut().set_scrollback(back);
        self.whole = self.mark.is_some();
        self.bubble = self.whole;
    }

    /// Take hold of an end of the selection to move it: its `end`, or its
    /// start. The other end stays where it is.
    pub fn grab(&mut self, end: bool) {
        if let Some((from, to)) = self.selection() {
            self.mark = Some(if end { (to, from) } else { (from, to) });
            self.whole = false;
            self.bubble = false;
        }
    }

    /// Move the end of the selection held to column `x` of row `row` of the
    /// view, between the characters nearest there; it does not go onto the
    /// other end.
    pub fn extend_to(&mut self, row: u16, x: f32) {
        let Some((_, stays)) = self.mark else { return };
        let (_, cols) = self.screen().size();
        let col = (x.max(0.0).round() as u16).min(cols.get());
        // The middle of a wide character is no place between two.
        let col = match self.screen().cell(row, col) {
            Some(cell) if cell.is_wide_continuation() => if x < f32::from(col) { col - 1 } else { col + 1 },
            _ => col,
        };
        let to = (self.top() + usize::from(row), col);
        if to != stays {
            self.mark = Some((to, stays));
        }
    }

    /// What is selected as text: a line that wrapped in one piece, and the
    /// blanks after a line's last character left out.
    pub fn selected(&mut self) -> Option<String> {
        let (from, to) = self.selection()?;
        let (oldest, kept, back) = (self.oldest(), self.screen().scrollback_len(), self.screen().scrollback());
        let (_, cols) = self.screen().size();
        let mut text = String::new();
        for row in from.0..=to.0 {
            let place = self.show(row - oldest, kept);
            let screen = self.parser.screen();
            let a = if row == from.0 { from.1 } else { 0 };
            let b = if row == to.0 { to.1 } else { cols.get() };
            let line = screen.contents_between(place, a, place, b).replace(GAP, "");
            let on = b == cols.get() && screen.row_wrapped(place) && row != to.0;
            text.push_str(if on || b < cols.get() { &line } else { line.trim_end() });
            if !on && row != to.0 {
                text.push('\n');
            }
        }
        self.parser.screen_mut().set_scrollback(back);
        Some(text)
    }
}

/// How a cell's text is drawn.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Style {
    fg: Color,
    bg: Color,
    bold: bool,
    dim: bool,
    italic: bool,
    underline: bool,
    inverse: bool,
}

impl Style {
    fn of(cell: &vt100::Cell) -> Style {
        Style {
            fg: cell.fgcolor(),
            bg: cell.bgcolor(),
            bold: cell.bold(),
            dim: cell.dim(),
            italic: cell.italic(),
            underline: cell.underline(),
            inverse: cell.inverse(),
        }
    }

    /// Write what has a terminal draw so from here on.
    fn write(&self, out: &mut String) {
        out.push_str("\x1b[0");
        for (on, code) in [(self.bold, ";1"), (self.dim, ";2"), (self.italic, ";3"), (self.underline, ";4"), (self.inverse, ";7")] {
            if on {
                out.push_str(code);
            }
        }
        for (color, layer) in [(self.fg, 38), (self.bg, 48)] {
            match color {
                Color::Default => {}
                Color::Idx(i) => out.push_str(&format!(";{layer};5;{i}")),
                Color::Rgb(r, g, b) => out.push_str(&format!(";{layer};2;{r};{g};{b}")),
            }
        }
        out.push('m');
    }
}

/// The character drawn in a cell; none in a blank one.
fn ink(cell: &vt100::Cell) -> Option<char> {
    cell.contents().chars().next().filter(|&ch| !ch.is_whitespace() && ch != GAP)
}

/// Whether a character is part of a word as holding it selects one: of a
/// name, a path, or a property.
fn in_word(ch: char) -> bool {
    ch.is_alphanumeric() || "/-+~_.@%".contains(ch)
}

/// The control code Ctrl makes of a character, where it makes one.
fn control(ch: char) -> Option<u8> {
    match ch {
        'a'..='z' | 'A'..='Z' => Some(ch.to_ascii_uppercase() as u8 - b'@'),
        '@' | '[' | '\\' | ']' | '^' | '_' => Some(ch as u8 - b'@'),
        ' ' => Some(0),
        // The keys that send what Ctrl makes of `_` elsewhere.
        '/' | '-' => Some(0x1f),
        '?' => Some(0x7f),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::Layer;

    #[test]
    fn keys_send_what_a_terminal_sends() {
        let mut term = Term::new(24, 80);
        assert_eq!(term.typed(Cap::Char('l'), false), b"l");
        assert_eq!(term.typed(Cap::Char('l'), true), b"L");
        assert_eq!(term.typed(Cap::Char('/'), false), b"/");
        assert_eq!(term.typed(Cap::Space, false), b" ");
        assert_eq!(term.typed(Cap::Backspace, false), [0x7f]);
        assert_eq!(term.typed(Cap::Enter, false), b"\r");
        assert!(term.typed(Cap::Show(Layer::Symbols), false).is_empty());
        assert_eq!(term.key(TermKey::Esc), [0x1b]);
        assert_eq!(term.key(TermKey::Tab), b"\t");
    }

    #[test]
    fn ctrl_held_makes_the_next_character_a_control_code() {
        let mut term = Term::new(24, 80);
        assert!(term.key(TermKey::Ctrl).is_empty());
        assert!(term.ctrl);
        assert!(term.typed(Cap::Show(Layer::Symbols), false).is_empty(), "changing the layer keeps it held");
        assert_eq!(term.typed(Cap::Char('c'), false), [0x03]);
        assert!(!term.ctrl, "it lasts one key");
        assert_eq!(term.typed(Cap::Char('c'), false), b"c");
        term.key(TermKey::Ctrl);
        assert_eq!(term.typed(Cap::Char('['), false), [0x1b]);
        term.key(TermKey::Ctrl);
        assert_eq!(term.typed(Cap::Char('1'), false), b"1", "a digit has no control code");
        term.key(TermKey::Ctrl);
        term.key(TermKey::Ctrl);
        assert!(!term.ctrl, "a second press lets it go");
    }

    #[test]
    fn arrows_follow_the_mode_the_program_asked_for() {
        let mut term = Term::new(24, 80);
        assert_eq!(term.key(TermKey::Up), b"\x1b[A");
        assert_eq!(term.key(TermKey::Left), b"\x1b[D");
        // What a full-screen program sends to have the keys of an
        // application.
        term.feed(b"\x1b[?1h");
        assert_eq!(term.key(TermKey::Down), b"\x1bOB");
        assert_eq!(term.key(TermKey::Right), b"\x1bOC");
    }

    #[test]
    fn what_the_shell_writes_shows_and_a_view_scrolled_back_stays_put() {
        let mut term = Term::new(3, 20);
        term.feed(b"ishtar:/ # ls\r\nbin\r\netc\r\nvendor\r\nishtar:/ # ");
        assert_eq!(term.screen().contents(), "etc\nvendor\nishtar:/ # ");
        assert_eq!(term.screen().cursor_position(), (2, 11));
        term.scroll(2);
        assert_eq!(term.screen().contents(), "ishtar:/ # ls\nbin\netc");
        term.scroll(10);
        assert_eq!(term.screen().scrollback(), 2, "no further back than the oldest line kept");
        term.scroll(-1);
        assert_eq!(term.screen().scrollback(), 1);
        assert_eq!(term.screen().contents(), "bin\netc\nvendor");
        term.feed(b"x\r\ny\r\nz\r\n");
        assert_eq!(term.screen().contents(), "bin\netc\nvendor", "what is written goes on below the rows in view");
        assert_eq!(term.view(), select::View { total: 8, shown: 3, above: 1.0 });
        assert_eq!(term.typed(Cap::Char('q'), false), b"q");
        assert!(!term.scrolled(), "a key typed brings the live screen back");
        term.scroll_to(0);
        assert_eq!(term.screen().contents(), "ishtar:/ # ls\nbin\netc");
        term.to_bottom();
        assert_eq!(term.screen().contents(), "y\nz");
    }

    #[test]
    fn ctrl_and_alt_go_with_the_keys_of_the_rows_too() {
        let mut term = Term::new(24, 80);
        term.key(TermKey::Alt);
        assert_eq!(term.typed(Cap::Char('b'), false), b"\x1bb", "Alt puts Esc before a character");
        assert!(!term.alt);
        term.key(TermKey::Ctrl);
        assert_eq!(term.key(TermKey::Left), b"\x1b[1;5D");
        assert_eq!(term.key(TermKey::Left), b"\x1b[D", "held for one key");
        term.key(TermKey::Alt);
        assert_eq!(term.key(TermKey::Right), b"\x1b[1;3C");
        assert_eq!(term.key(TermKey::Home), b"\x1b[H");
        assert_eq!(term.key(TermKey::End), b"\x1b[F");
        assert_eq!(term.key(TermKey::Char('|')), b"|");
        term.key(TermKey::Ctrl);
        assert_eq!(term.key(TermKey::Char('/')), [0x1f]);
        term.feed(b"\x1b[?1h");
        assert_eq!(term.key(TermKey::Home), b"\x1bOH");
    }

    #[test]
    fn page_keys_turn_what_was_written_at_the_shell_and_go_to_a_full_screen_program() {
        let mut term = Term::new(5, 20);
        term.feed((0..20).map(|n| format!("line {n}\r\n")).collect::<String>().as_bytes());
        assert!(term.key(TermKey::PageUp).is_empty());
        assert_eq!(term.screen().scrollback(), 4, "a page less a row");
        assert!(term.key(TermKey::PageDown).is_empty());
        assert!(!term.scrolled());
        term.feed(b"\x1b[?1049h");
        assert_eq!(term.key(TermKey::PageUp), b"\x1b[5~");
        assert_eq!(term.key(TermKey::PageDown), b"\x1b[6~");
        assert_eq!(term.turn(2), b"\x1b[A\x1b[A", "a drag over it presses the arrows");
        assert_eq!(term.turn(-1), b"\x1b[B");
    }

    #[test]
    fn what_programs_ask_the_terminal_is_answered() {
        let mut term = Term::new(24, 80);
        assert_eq!(term.feed(b"ab\x1b[6n"), Told { answers: b"\x1b[1;3R".to_vec(), bell: false });
        assert_eq!(term.feed(b"\x1b[5n\x1b[c").answers, b"\x1b[0n\x1b[?1;2c");
        assert_eq!(term.feed(b"\x1b[18t").answers, b"\x1b[8;24;80t");
        assert_eq!(term.feed(b"\x07"), Told { answers: Vec::new(), bell: true });
        assert_eq!(term.feed(b"plain"), Told::default(), "told once");
    }

    #[test]
    fn a_word_held_is_selected_whole_and_copied_with_its_line_in_one_piece() {
        let mut term = Term::new(6, 10);
        term.feed(b"ls /sdcard/Download/a.zip x\r\nnext   \r\n");
        // The path wraps over three rows.
        term.select_word(1, 2.5);
        assert_eq!(term.selection(), Some(((0, 3), (2, 5))));
        assert_eq!(term.selected().as_deref(), Some("/sdcard/Download/a.zip"));
        assert!(term.bubble);
        term.grab(true);
        term.extend_to(3, 2.2);
        assert_eq!(term.selected().as_deref(), Some("/sdcard/Download/a.zip x\nne"));
        term.extend_to(0, 3.0);
        assert_eq!(term.selection(), Some(((0, 3), (3, 2))), "an end does not go onto the other");
        term.extend_to(0, 1.0);
        assert_eq!(term.selected().as_deref(), Some("s "), "past it, the two change over");
        // Its rows go on up as more is written, and it with them.
        term.select_word(3, 1.0);
        assert_eq!(term.selected().as_deref(), Some("next"));
        term.feed(b"a\r\nb\r\nc\r\n");
        assert_eq!(term.selected().as_deref(), Some("next"));
        assert_eq!(term.screen().scrollback(), 0, "copying leaves the view where it is");
        // Nothing is written there: something can be put in.
        term.select_word(3, 6.0);
        assert_eq!((term.selection(), term.spot(), term.bubble), (None, Some((term.top() + 3, 6)), true));
        term.typed(Cap::Char('x'), false);
        assert_eq!((term.spot(), term.bubble), (None, false));
        // Punctuation is a word of its own.
        let mut term = Term::new(4, 40);
        term.feed(b"[ro.product.model]: [22 11]\r\n");
        term.select_word(0, 5.0);
        assert_eq!(term.selected().as_deref(), Some("ro.product.model"));
        term.select_word(0, 0.5);
        assert_eq!(term.selected().as_deref(), Some("["));
    }

    #[test]
    fn all_that_is_kept_is_selected_and_copied_as_text() {
        let mut term = Term::new(3, 12);
        term.feed("一二三\r\nb   \r\n\r\nc\r\nd\r\n".as_bytes());
        term.scroll(1);
        term.select_all();
        assert_eq!(term.screen().scrollback(), 1, "the view stays");
        assert!(term.whole);
        assert_eq!(term.selected().as_deref(), Some("一二三\nb\n\nc\nd"), "no blanks at a line's end, nor after the last");
        assert_eq!(term.screen().scrollback(), 1);
        term.feed(b"e");
        assert!(!term.whole, "there is more now");
        // An end is never put inside a wide character.
        term.scroll_to(0);
        term.select_word(0, 1.0);
        term.grab(true);
        term.extend_to(0, 3.2);
        assert_eq!(term.selection(), Some(((0, 0), (0, 4))));
        term.extend_to(0, 2.8);
        assert_eq!(term.selection(), Some(((0, 0), (0, 2))));
        // A full-screen program's rows are not those selected.
        term.feed(b"\x1b[?1049h");
        assert_eq!(term.selection(), None);
    }

    #[test]
    fn lines_wrap_afresh_at_a_new_width_and_the_cursor_stays_on_its_character() {
        let mut term = Term::new(4, 12);
        term.feed(b"one\r\n\r\n0123456789abcdefg\r\n\x1b[31mred\x1b[m $ ls -l\x1b[3D");
        term.resize(4, 6);
        assert_eq!(term.screen().contents(), "6789abcdefg\nred $ ls -l", "each line in one piece over its rows");
        term.resize(6, 20);
        assert_eq!(term.screen().contents(), "one\n\n0123456789abcdefg\nred $ ls -l", "and back, with nothing lost");
        assert_eq!(term.screen().cursor_position(), (3, 8), "on the space before -l");
        assert_eq!(term.screen().cell(3, 0).map(vt100::Cell::fgcolor), Some(Color::Idx(1)));
        assert_eq!(term.screen().cell(3, 4).map(vt100::Cell::fgcolor), Some(Color::Default));
        term.feed(b"X");
        assert_eq!(term.screen().contents(), "one\n\n0123456789abcdefg\nred $ lsX-l");
        assert_eq!(term.screen().cell(3, 8).map(vt100::Cell::fgcolor), Some(Color::Default));
    }

    #[test]
    fn a_wide_character_the_last_column_has_no_room_for_leaves_its_line_in_one_piece() {
        let mut term = Term::new(6, 8);
        // Each takes two columns, and the seventh is the last but one free.
        term.feed("a完成文件\r\nb\r\n".as_bytes());
        assert!(term.screen().row_wrapped(0) && !term.screen().row_wrapped(1), "the row wrapped, and the next ended");
        term.select_word(0, 1.0);
        assert_eq!(term.selected().as_deref(), Some("a完成文件"), "held from before the row's end");
        term.select_word(1, 0.0);
        assert_eq!(term.selected().as_deref(), Some("a完成文件"), "and from after it");
        term.select_all();
        assert_eq!(term.selected().as_deref(), Some("a完成文件\nb"), "nothing of the room left goes with it");
        for cols in [5, 4, 3, 12, 7, 20] {
            term.resize(6, cols);
        }
        assert_eq!(term.screen().contents(), "a完成文件\nb", "whatever the widths it went through");
        // A character comes in pieces, and one that is not wide wraps none.
        let mut term = Term::new(6, 8);
        for byte in "1234567完8\r\n1234567é8\r\n1234567".as_bytes() {
            term.feed(&[*byte]);
        }
        term.resize(6, 20);
        assert_eq!(term.screen().contents(), "1234567完8\n1234567é8\n1234567");
        // A line that ends one column short of its row's end is a line's
        // end, whatever the next starts with.
        let mut term = Term::new(6, 8);
        term.feed("1234567\r\n完成".as_bytes());
        assert!(!term.screen().row_wrapped(0));
        term.resize(6, 20);
        assert_eq!(term.screen().contents(), "1234567\n完成");
        // Bytes that make no character stop nothing.
        term.feed(b"\r\n\x1b[8G");
        term.resize(6, 8);
        term.feed(b"\x1b[8G\xe5\xae");
        term.feed(b"ok\r\n");
        assert!(term.screen().contents().contains("k"), "{:?}", term.screen().contents());
    }

    #[test]
    fn the_keyboard_coming_and_going_keeps_what_is_selected_and_in_view() {
        let mut term = Term::new(10, 20);
        term.feed((0..30).map(|n| format!("line {n}\r\n")).collect::<String>().as_bytes());
        term.feed(b"$ ");
        term.select_word(2, 0.5);
        assert_eq!(term.selected().as_deref(), Some("line"));
        let first = term.selection();
        term.resize(5, 20);
        assert_eq!(term.screen().contents(), "line 26\nline 27\nline 28\nline 29\n$ ", "the last rows stay in view");
        term.resize(10, 20);
        assert_eq!((term.selection(), term.screen().cursor_position()), (first, (9, 2)));
        term.scroll(8);
        let top = term.top();
        term.resize(5, 20);
        assert_eq!(term.top(), top, "a view scrolled back starts on the same row");
        term.resize(5, 20);
        assert_eq!(term.top(), top);
    }

    #[test]
    fn clearing_leaves_the_line_the_cursor_is_on() {
        let mut term = Term::new(4, 10);
        term.feed((0..9).map(|n| format!("line {n}\r\n")).collect::<String>().as_bytes());
        term.feed(b"ishtar:/ # ls -l");
        term.clear();
        assert_eq!(term.screen().contents(), "ishtar:/ # ls -l", "a line that wrapped stays whole");
        assert_eq!(term.screen().cursor_position(), (1, 6));
        assert_eq!(term.view().total, 4, "and nothing is above it");
        term.feed(b"a");
        assert_eq!(term.screen().cursor_position(), (1, 7), "what is typed goes on there");
    }

    #[test]
    fn what_is_put_in_ends_its_lines_as_enter_does() {
        let mut term = Term::new(4, 20);
        assert_eq!(term.pasted("ls\npwd\r\n"), b"ls\rpwd\r");
        term.feed(b"\x1b[?2004h");
        assert_eq!(term.pasted("a\x1b[201~b"), b"\x1b[200~a[201~b\x1b[201~", "marked where the program asks for it");
    }
}
