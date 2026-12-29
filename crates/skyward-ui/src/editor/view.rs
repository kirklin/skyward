//! The editor page as it is drawn: where the file is and where the cursor
//! is over the card, the rows in view on the card
//! beside their line numbers, colored by what they say, what is selected
//! with a handle at each end, what can be done with it offered beside it,
//! how far down the text the view stands, and under the card the editor's
//! keys, a page of them at a time, or the bar that finds and replaces.

use super::{advance, notation, plain, Bar, EditAct, EditKey, Editor, Field, Hit, Row, Rule, Rules, Tint, PAGES};
use crate::canvas::Canvas;
use crate::color::{mix, Rgba};
use crate::font::{Face, Fonts};
use crate::geom::Rect;
use crate::lang::Lang;
use crate::line::Line;
use crate::select::{self, key_fill, key_rect, strip_height, Beside, Icon, KEY_GAP_DP, KEY_H_DP, STRIP_PAD_DP};
use crate::texts;
use crate::theme::Theme;
use crate::widgets::{self, Caret, TextBox};

/// The type sizes the editor takes, in dp, and the one it starts with.
pub const TEXT_DP: std::ops::RangeInclusive<u8> = 7..=24;
pub const TEXT_START_DP: u8 = 13;

/// A row's height for each unit of the type's size, and the inner padding
/// of the card, in dp.
const PITCH: f32 = 20.0 / 13.0;
const PAD_DP: f32 = 10.0;

/// The dots under the editor's keys that tell which page of them shows.
const DOT_R_DP: f32 = 2.0;
const DOT_STEP_DP: f32 = 10.0;

/// How tall the line over the card is that says where the file is and
/// where the cursor is, and how far under the bar its words are centred.
const CAPTION_DP: f32 = 26.0;
const CAPTION_CY_DP: f32 = 10.0;

/// How far what that line says stands apart.
const CAPTION_GAP_DP: f32 = 8.0;

pub use crate::select::KEY_RADIUS_DP;

/// What stands between the card and the bottom of the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Under {
    /// Nothing: the card reaches the bottom, for reading.
    Nothing,
    /// The keyboard and one row over it: the bar that goes to a line.
    Line,
    /// The keyboard and two rows over it: the editor's keys.
    Keys,
    /// The keyboard and three rows over it: the bar that finds and
    /// replaces.
    Find,
}

/// A part of the editor page that answers a finger.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditPart {
    Key(EditKey),
    Do(EditAct),
    /// The handle at the end of the selection, or the one at its start.
    Handle(bool),
    /// The handle of the cursor.
    Grip,
    /// The mark that shows how far down the text the view stands.
    Thumb,
}

impl Editor {
    /// What stands under the card as the editor is.
    pub fn under(&self) -> Under {
        match (&self.bar, self.keys) {
            (Some(Bar::Goto { .. }), _) => Under::Line,
            (Some(Bar::Find { .. }), _) => Under::Find,
            (None, true) => Under::Keys,
            (None, false) => Under::Nothing,
        }
    }
}

/// Where the card and what is under it sit on the page, and how many rows
/// and columns the card holds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub card: Rect,
    /// The top left of the first cell.
    pub x0: f32,
    pub y0: f32,
    /// The type size, a cell's width, and a row's height.
    pub px: f32,
    pub cell: f32,
    pub pitch: f32,
    pub rows: usize,
    pub cols: usize,
    /// The top of what stands under the card.
    pub strip: f32,
}

/// The card, and the top of what stands under it.
fn card(t: &Theme, under: Under) -> (Rect, f32) {
    let m = &t.m;
    let top = widgets::bar_bottom(t) + m.dp(CAPTION_DP);
    let above_keyboard = m.h as f32 - widgets::keyboard_height(t);
    let strip = match under {
        Under::Nothing => m.h as f32 - m.bottom_margin,
        Under::Line => above_keyboard - strip_height(t, 1),
        Under::Keys => above_keyboard - strip_height(t, 2),
        Under::Find => above_keyboard - strip_height(t, 3),
    };
    (Rect::new(m.margin, top, m.w as f32 - m.margin * 2.0, strip - top), strip)
}

/// How wide a cell is for each unit of the type's size: the advance of the
/// monospaced face.
pub fn em(f: &Fonts) -> f32 {
    // Measured on a probe canvas: the width does not depend on the canvas.
    Canvas::new(1, 1).text_width(&f.mono, "0", 1000.0) / 1000.0
}

/// Lay out the editor page for type of `size` dp whose cells are `em` of it
/// wide, with `under` under the card.
pub fn layout(t: &Theme, em: f32, size: u8, under: Under) -> Layout {
    let m = &t.m;
    let (card, strip) = card(t, under);
    let (px, pad) = (m.dp(f32::from(size)), m.dp(PAD_DP));
    // Rows of whole pixels meet without seams, and their letters stay as
    // sharp as they scroll.
    let (cell, pitch) = (em * px, (px * PITCH).round());
    let fit = |room: f32, step: f32| ((room - pad * 2.0) / step).floor().max(1.0) as usize;
    Layout { card, x0: card.x + pad, y0: (card.y + pad).round(), px, cell, pitch, rows: fit(card.h, pitch), cols: fit(card.w, cell), strip }
}

impl Layout {
    /// Which row of the text page height `y` is on: the first in view above
    /// them, the last below.
    pub fn row_at(&self, ed: &Editor, y: f32) -> usize {
        let y = y.clamp(self.y0, self.y0 + self.rows as f32 * self.pitch - 1.0);
        ed.top() + ((y - self.y0 + self.part(ed)) / self.pitch).floor() as usize
    }

    /// How many columns into the text page `x` is, past the line numbers.
    pub fn col_at(&self, ed: &Editor, x: f32) -> f32 {
        (x - self.text_x(ed)) / self.cell
    }

    /// Whether page `x` is on the line numbers.
    pub fn on_numbers(&self, ed: &Editor, x: f32) -> bool {
        x < self.x0 + (ed.gutter() as f32 - 0.5) * self.cell
    }

    /// Where the text would start, past the line numbers, with none of it
    /// scrolled out of view to the left.
    fn margin(&self, ed: &Editor) -> f32 {
        self.x0 + ed.gutter() as f32 * self.cell
    }

    /// Where the text starts, past the line numbers or out of view behind
    /// them.
    pub fn text_x(&self, ed: &Editor) -> f32 {
        self.margin(ed) - (ed.left_out() * self.cell).round()
    }

    /// The pixels of the first row in view that are scrolled out of it.
    fn part(&self, ed: &Editor) -> f32 {
        (ed.part() * self.pitch).round()
    }

    /// The top of the row `i` rows after the first in view.
    pub fn row_y(&self, ed: &Editor, i: isize) -> f32 {
        self.y0 + i as f32 * self.pitch - self.part(ed)
    }

    /// Where the mark that shows how far down the text the view stands is;
    /// none while the view shows all of it.
    pub fn thumb(&self, t: &Theme, ed: &Editor) -> Option<Rect> {
        select::thumb(t, self.card, t.m.dp(PAD_DP), stands(ed))
    }

    /// How many rows are above the view with the top of that mark dragged
    /// to page height `y`.
    pub fn scrolled_to(&self, t: &Theme, ed: &Editor, y: f32) -> f64 {
        select::dragged_to(t, self.card, t.m.dp(PAD_DP), stands(ed), y)
    }

    /// Whether page height `y` is on the strip of the editor's keys, which a
    /// finger swipes along from one page of them to the next.
    pub fn on_keys(&self, t: &Theme, y: f32) -> bool {
        (self.strip..self.strip + strip_height(t, 2)).contains(&y)
    }
}

/// How far down its text the editor's view stands.
fn stands(ed: &Editor) -> select::View {
    select::View { total: ed.total(), shown: ed.view(), above: ed.above() }
}

/// What drawing the page gave: the cursor to lay over it as it blinks,
/// and the parts that answer a finger, the topmost last.
pub struct Drawn {
    pub caret: Option<Caret>,
    pub parts: Vec<(Rect, EditPart)>,
    /// Where the text of each field of the bar under the card stands: of
    /// the two that find and replace, and of the one that takes a line's
    /// number, which is no part of its own.
    pub fields: Vec<(Option<Field>, TextBox)>,
}

/// What the page is drawn from beside the editor itself.
pub struct Look<'a> {
    pub lang: Lang,
    /// The parts fingers hold down.
    pub held: &'a [EditPart],
    /// Text was cut or copied, and can be put in.
    pub clip: bool,
}

/// `text` as it fits a room `room` wide: one too long gives up its start.
fn tail(c: &Canvas, face: &Face, text: &str, px: f32, room: f32) -> String {
    let mut shown = text.to_string();
    let mut rest = text.chars();
    while c.text_width(face, &shown, px) > room && rest.next().is_some() {
        shown = format!("…{}", rest.as_str());
    }
    shown
}

/// The file's name, as the page that asks before leaving it unsaved says
/// it.
pub fn name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Draw over the card where the file is, its name standing out from the
/// folders it is in, and across from that the cursor's line and column, or
/// how much is selected, and the encoding the file is kept in.
fn caption(c: &mut Canvas, t: &Theme, f: &Fonts, l: Lang, ed: &Editor) {
    let m = &t.m;
    let px = m.label_px;
    let (line, at) = ed.at();
    let stands = ed.selected_count().map_or_else(|| format!("{}:{}", line + 1, at + 1), |n| texts::editor::selected(l, n as u64));
    let cy = widgets::bar_bottom(t) + m.dp(CAPTION_CY_DP);
    let (left, mut right) = (m.margin + m.inner, m.w as f32 - m.margin - m.inner);
    for words in [ed.format().encoding.short(), &stands] {
        right -= c.text_width(&f.label, words, px);
        c.text_vc(&f.label, words, right, cy, px, t.pal.section, None);
        right -= m.dp(CAPTION_GAP_DP);
    }
    let path = tail(c, &f.label, &ed.path, px, right - m.dp(CAPTION_GAP_DP) - left);
    let (folder, name) = path.split_at(path.rfind('/').map_or(0, |at| at + 1));
    c.text_vc(&f.label, folder, left, cy, px, t.pal.section, None);
    c.text_vc(&f.label, name, left + c.text_width(&f.label, folder, px), cy, px, t.pal.text, None);
}

/// The colors of what a text says, on the light card and on the dark: a
/// comment, a text in quotes, a number, a word of the language, a name, and
/// a tag. Each stands out from the card as clearly as small words must.
const LIGHT: [Rgba; 6] =
    [Rgba::rgb(98, 107, 117), Rgba::rgb(24, 121, 52), Rgba::rgb(164, 81, 0), Rgba::rgb(125, 74, 219), Rgba::rgb(9, 96, 200), Rgba::rgb(196, 40, 86)];
const DARK: [Rgba; 6] =
    [Rgba::rgb(139, 148, 158), Rgba::rgb(126, 208, 138), Rgba::rgb(248, 178, 106), Rgba::rgb(200, 164, 255), Rgba::rgb(125, 186, 255), Rgba::rgb(255, 138, 158)];

/// The color of what is `tint`.
fn ink(t: &Theme, tint: Tint) -> Rgba {
    let table = if t.dark { &DARK } else { &LIGHT };
    match tint {
        Tint::Plain => t.pal.text,
        Tint::Comment => table[0],
        Tint::Text => table[1],
        Tint::Number => table[2],
        Tint::Word => table[3],
        Tint::Name => table[4],
        Tint::Tag => table[5],
    }
}

/// The text of the card as its rows are drawn from.
struct Sheet<'a> {
    t: &'a Theme,
    f: &'a Fonts,
    l: &'a Layout,
    ed: &'a Editor,
    /// Where the text starts.
    x0: f32,
    selection: Option<Hit>,
    /// What finding is kept to.
    within: Option<Hit>,
    /// The two brackets that go together at the cursor.
    brackets: Option<Hit>,
    /// The line the cursor is on stands out.
    lit: Option<usize>,
}

impl Sheet<'_> {
    /// The columns of `row` that what is from one place to another takes,
    /// and whether the break at the end of its line is of it, too; none if
    /// it takes nothing of the row.
    fn takes(&self, row: &Row, (from, to): Hit) -> Option<(usize, usize, bool)> {
        let end = row.start + row.text.chars().count();
        if !(from.0..=to.0).contains(&row.line) {
            return None;
        }
        let a = if from.0 < row.line { row.start } else { from.1 };
        let (b, past) = if to.0 > row.line { (end, row.last) } else { (to.1, false) };
        if a > end || b < row.start || !(a < b || past) {
            return None;
        }
        let (a, b) = span(row, a.max(row.start), b.min(end));
        Some((a, b, past))
    }

    /// Draw `row` with its top at `y` on `c`, whose corner is `off` from
    /// the page's: what lies under its text, `under` between the two, and
    /// the text, colored as `tints` have its line.
    fn row(&self, c: &mut Canvas, row: &Row, y: f32, tints: &[(usize, Tint)], off: (f32, f32), under: impl FnOnce(&mut Canvas)) {
        let (t, l, m) = (self.t, self.l, &self.t.m);
        let (x0, y) = (self.x0 - off.0, y - off.1);
        let top = y - m.dp(1.5).round();
        if self.lit == Some(row.line) {
            let from = l.margin(self.ed) - l.cell * 0.4 - off.0;
            let to = l.card.x + l.card.w - m.dp(PAD_DP) * 0.7 - off.0;
            c.fill_rect(from, top, to - from, l.pitch, mix(t.pal.card, t.pal.text, 0.05));
        }
        let wash = |c: &mut Canvas, what: Hit, color: Rgba| {
            if let Some((a, b, past)) = self.takes(row, what) {
                let more = if past { l.cell * 0.5 } else { 0.0 };
                c.fill_rect(x0 + a as f32 * l.cell, top, (b - a) as f32 * l.cell + more, l.pitch, color);
            }
        };
        if let Some(within) = self.within {
            wash(c, within, mix(t.pal.card, t.pal.text, 0.07));
        }
        let (start, end) = ((row.line, row.start), (row.line, row.start + row.text.chars().count()));
        let hits = self.ed.hits();
        for &hit in hits[hits.partition_point(|&(_, to)| to <= start)..].iter().take_while(|&&(from, _)| from < end) {
            wash(c, hit, mix(t.pal.card, t.pal.accent, 0.16));
        }
        // How far in the line is, by a hairline at each stop.
        if row.first {
            for stop in self.ed.stops(row.line) {
                let x = (x0 + stop as f32 * l.cell).round();
                c.fill_rect(x, top, m.dp(0.6).round().max(1.0), l.pitch, mix(t.pal.card, t.pal.text, 0.12));
            }
        }
        if let Some((a, b)) = self.brackets {
            for at in [a, b] {
                wash(c, (at, (at.0, at.1 + 1)), mix(t.pal.card, t.pal.accent, 0.26));
            }
        }
        // What is selected, and past the end of a line whose break is.
        if let Some(selection) = self.selection {
            wash(c, selection, mix(t.pal.card, t.pal.accent, 0.36));
        }
        under(c);
        text_row(c, t, self.f, l, x0, y, row, tints);
    }
}

/// Draw the editor page above its keyboard: the line over the card, the
/// card and what it shows, and what stands under it.
pub fn draw(c: &mut Canvas, t: &Theme, f: &Fonts, l: &Layout, ed: &Editor, look: &Look) -> Drawn {
    let m = &t.m;
    assert_eq!((ed.view(), ed.gutter() + ed.cols()), (l.rows, l.cols), "the editor is wrapped to the card it is drawn on");
    caption(c, t, f, look.lang, ed);
    c.fill_round_rect(l.card.x, l.card.y, l.card.w, l.card.h, m.card_radius, t.pal.card);
    let mut parts = Vec::new();
    // The rows that reach onto the card past those in view: into its edge
    // over them, and into what is left of it under them.
    let over = (m.dp(PAD_DP) / l.pitch).ceil() as usize;
    let under = ((l.card.y + l.card.h - l.y0) / l.pitch).ceil() as usize + 1 - l.rows;
    let rows = ed.visible(over, under);
    let x0 = l.text_x(ed);
    let selection = ed.selection();
    let editing = ed.bar.is_none();
    let (cursor_line, _) = ed.at();
    let typing = editing && ed.keys && selection.is_none();
    let within = match &ed.bar {
        Some(Bar::Find { rules: Rules { within, .. }, .. }) => *within,
        _ => None,
    };
    let brackets = if typing { ed.brackets() } else { None };
    let sheet = Sheet { t, f, l, ed, x0, selection, within, brackets, lit: typing.then_some(cursor_line) };
    // What the lines in view say, each read once.
    let mut said: Vec<(usize, Vec<(usize, Tint)>)> = Vec::new();
    for (_, row) in &rows {
        if said.last().is_none_or(|&(line, _)| line != row.line) {
            said.push((row.line, ed.tints(row.line)));
        }
    }
    let tints = |line: usize| said.iter().find(|(of, _)| *of == line).map_or(&[][..], |(_, tints)| tints);
    let faint = mix(t.pal.text, t.pal.card, 0.58);
    let edge = m.dp(1.0);
    let inside = Rect::new(l.card.x, l.card.y + edge, l.card.w, l.card.h - edge * 2.0);
    // The text goes under the line numbers where it is scrolled across.
    let left = if ed.wraps() { l.card.x } else { (l.margin(ed) - l.cell * 0.4).round() };
    let text_room = Rect::new(left, inside.y, l.card.x + l.card.w - left, inside.h);
    c.clipped(inside, |c| {
        for &(i, row) in rows.iter().filter(|(_, row)| row.first) {
            let number = (row.line + 1).to_string();
            let ink = if row.line == cursor_line { t.pal.text } else { faint };
            let x = l.x0 + (ed.gutter() - 1 - number.len()) as f32 * l.cell;
            c.text(&f.mono, &number, x, l.row_y(ed, i) - f.body.ink(l.px).0, l.px, ink, None);
        }
    });
    c.clipped(text_room, |c| {
        for (i, row) in &rows {
            sheet.row(c, row, l.row_y(ed, *i), tints(row.line), (0.0, 0.0), |_| {});
        }
    });
    // The cursor shows while nothing is selected and the keyboard types
    // into the text.
    let (row, x) = ed.cursor();
    let row = row as isize - ed.top() as isize;
    let foot = l.row_y(ed, row) + l.pitch;
    let cursor_x = x0 + x as f32 * l.cell;
    let shows = |x: f32, foot: f32| foot - l.pitch / 2.0 > inside.y && foot - l.pitch / 2.0 < inside.y + inside.h && x > left - l.cell * 0.1 && x < l.card.x + l.card.w;
    let shown = rows.iter().find(|(i, _)| *i == row).filter(|_| shows(cursor_x, foot));
    let mut caret = shown.filter(|_| typing).map(|(i, row)| {
        let y = l.row_y(ed, *i);
        let base = y - f.body.ink(l.px).0;
        let (top, bottom) = f.mono.line(l.px);
        // No more of it than is on the card.
        let (top, bottom) = ((base + top).max(inside.y), (base + bottom).min(inside.y + inside.h));
        let at = widgets::caret_rect(t, cursor_x, top, bottom);
        // The text goes over the cursor, as a text field draws them.
        widgets::caret_over(at, |art, dx, dy| {
            art.clear(t.pal.card);
            sheet.row(art, row, y, tints(row.line), (dx, dy), |art| widgets::draw_caret(art, t, Rect { x: at.x - dx, y: at.y - dy, ..at }));
        })
    });
    if let Some(thumb) = l.thumb(t, ed) {
        let held = look.held.contains(&EditPart::Thumb);
        parts.push((select::draw_thumb(c, t, l.card, thumb, held), EditPart::Thumb));
    }
    let mut fields = Vec::new();
    match &ed.bar {
        None if ed.keys => keys(c, t, f, l, ed, look, &mut parts),
        None => {}
        Some(Bar::Find { .. }) => {
            let (over, [find, put]) = find_bar(c, t, f, l, ed, look, &mut parts);
            caret = Some(over);
            fields.extend([(Some(Field::Query), find), (Some(Field::With), put)]);
        }
        Some(Bar::Goto { line }) => {
            let (over, [number]) = goto_bar(c, t, f, l, ed, look, line, &mut parts);
            caret = Some(over);
            fields.push((None, number));
        }
    }
    if editing {
        if let Some((from, to)) = ed.selection_spots() {
            for (end, (row, x)) in [(false, from), (true, to)] {
                let (x, foot) = (x0 + x as f32 * l.cell, l.row_y(ed, row as isize - ed.top() as isize) + l.pitch);
                if shows(x, foot) {
                    parts.push((select::handle(c, t, x, foot, end), EditPart::Handle(end)));
                }
            }
        } else if ed.grip && ed.keys && shows(cursor_x, foot) {
            parts.push((select::grip(c, t, cursor_x + m.dp(1.0), foot), EditPart::Grip));
        }
        if ed.bubble {
            bubble(c, t, f, l, ed, look, &mut parts);
        }
    }
    Drawn { caret, parts, fields }
}

/// The columns that the characters of `row`'s line from `from` to `to`,
/// both of the row, take.
fn span(row: &Row, from: usize, to: usize) -> (usize, usize) {
    if plain(row.text) {
        return (row.col + from - row.start, row.col + to - row.start);
    }
    let (mut a, mut b, mut col) = (None, None, row.col);
    for (n, ch) in row.text.chars().enumerate() {
        let at = row.start + n;
        if at == from {
            a = Some(col);
        }
        if at == to {
            b = Some(col);
            break;
        }
        col += advance(ch, col);
    }
    (a.unwrap_or(col), b.unwrap_or(col))
}

/// Draw the text of `row` from `x0`, where its line's first column is, its
/// top at `y`: each character in the cells it takes and the color `tints`
/// have for it, a tab as the room to its stop, and a control character or a
/// byte that is not text dimmed as what stands for it.
#[allow(clippy::too_many_arguments)]
fn text_row(c: &mut Canvas, t: &Theme, f: &Fonts, l: &Layout, x0: f32, y: f32, row: &Row, tints: &[(usize, Tint)]) {
    // Every row sits on the baseline the UI face would give it, as the
    // terminal's rows do.
    let base = y - f.body.ink(l.px).0;
    let mut col = row.col;
    let mut buf = [0u8; 4];
    let mut runs = tints.iter().skip_while(|&&(end, _)| end <= row.byte).peekable();
    for (b, ch) in row.text.char_indices() {
        let w = advance(ch, col);
        while runs.next_if(|&&(end, _)| end <= row.byte + b).is_some() {}
        if ch != ' ' && ch != '\t' {
            let stands = notation(ch);
            let glyph = stands.as_deref().unwrap_or_else(|| ch.encode_utf8(&mut buf));
            let tint = runs.peek().map_or(Tint::Plain, |&&(_, tint)| tint);
            let ink = if stands.is_some() { mix(t.pal.text, t.pal.card, 0.45) } else { ink(t, tint) };
            let face = if glyph.chars().all(|g| f.mono.has(g)) { &f.mono } else { &f.body };
            let gw = c.text_width(face, glyph, l.px);
            c.text(face, glyph, x0 + col as f32 * l.cell + (l.cell * w as f32 - gw) / 2.0, base, l.px, ink, None);
        }
        col += w;
    }
}

/// Draw what can be done with the selection, or at the cursor, beside it.
fn bubble(c: &mut Canvas, t: &Theme, f: &Fonts, l: &Layout, ed: &Editor, look: &Look, parts: &mut Vec<(Rect, EditPart)>) {
    let lang = look.lang;
    let selection = ed.selection_spots();
    let mut offered = Vec::new();
    if selection.is_some() {
        offered.push((EditAct::Cut, lang.pick(texts::editor::CUT)));
        offered.push((EditAct::Copy, lang.pick(texts::editor::COPY)));
    }
    if look.clip {
        offered.push((EditAct::Paste, lang.pick(texts::editor::PASTE)));
    }
    if !ed.all_selected() {
        offered.push((EditAct::SelectAll, lang.pick(texts::editor::SELECT_ALL)));
    }
    // Where it points: the rows of the selection in view, or the cursor's.
    let last = ed.top() + l.rows - 1;
    let ((r0, c0), (r1, c1)) = selection.unwrap_or((ed.cursor(), ed.cursor()));
    if selection.is_none() && !(ed.top()..=last).contains(&r0) {
        return;
    }
    let x0 = l.text_x(ed);
    let place = |row: usize| (row.clamp(ed.top(), last) - ed.top()) as isize;
    let mid = match r0 == r1 {
        true => x0 + (c0 + c1) as f32 / 2.0 * l.cell,
        false => l.card.x + l.card.w / 2.0,
    };
    let beside = Beside { top: l.row_y(ed, place(r0)), foot: l.row_y(ed, place(r1)) + l.pitch, mid, handles: selection.is_some() || ed.grip };
    let drawn = select::bubble(c, t, f, l.card, beside, &offered, |act| look.held.contains(&EditPart::Do(act)));
    parts.extend(drawn.into_iter().map(|(at, act)| (at, EditPart::Do(act))));
}

/// The top of row `row` of what stands under the card, and its height.
fn key_row(t: &Theme, l: &Layout, row: usize) -> (f32, f32) {
    let m = &t.m;
    (l.strip + m.dp(STRIP_PAD_DP) + row as f32 * m.dp(KEY_H_DP + KEY_GAP_DP), m.dp(KEY_H_DP))
}

/// Draw the page of the editor's keys that shows under the card, and the
/// dots that tell which of them it is. A key with nothing to do shows
/// faint, and the one that has the others select shows lit while it does.
fn keys(c: &mut Canvas, t: &Theme, f: &Fonts, l: &Layout, ed: &Editor, look: &Look, parts: &mut Vec<(Rect, EditPart)>) {
    let m = &t.m;
    let selected = ed.selection().is_some();
    for (row, keys) in PAGES[ed.page].iter().enumerate() {
        for (k, &key) in keys.iter().enumerate() {
            let r = key_rect(t, l.strip, row, k, keys.len());
            let part = EditPart::Key(key);
            let on = key == EditKey::Select && ed.extending();
            let fill = if on { t.pal.accent } else { key_fill(t, look.held.contains(&part)) };
            c.fill_round_rect(r.x, r.y, r.w, r.h, m.dp(KEY_RADIUS_DP), fill);
            let idle = match key {
                EditKey::Cut | EditKey::Copy => !selected,
                EditKey::Paste => !look.clip,
                _ => false,
            };
            let ink = match (on, idle) {
                (true, _) => select::LIT_INK,
                (_, true) => mix(t.pal.text, t.pal.card, select::IDLE_FAINT),
                _ => t.pal.text,
            };
            let (cx, cy) = r.centre();
            match face(look.lang, key) {
                Shows::Word(word) => c.text_center_in(&f.value, word, cx, cy, m.dp(13.0), ink, r.w - m.dp(6.0)),
                Shows::Mark(ch) => c.text_center(&f.value, ch.encode_utf8(&mut [0; 4]), cx, cy, m.dp(16.0), ink),
                Shows::Icon(icon) => select::draw_icon(c, t, icon, cx, cy, ink),
            }
            parts.push((r, part));
        }
    }
    let y = l.strip + strip_height(t, 2) - m.dp(STRIP_PAD_DP) / 2.0;
    let x = m.w as f32 / 2.0 - m.dp(DOT_STEP_DP) * (PAGES.len() - 1) as f32 / 2.0;
    for page in 0..PAGES.len() {
        let ink = mix(t.pal.bg, t.pal.text, if page == ed.page { 0.6 } else { 0.16 });
        c.fill_circle(x + m.dp(DOT_STEP_DP) * page as f32, y, m.dp(DOT_R_DP), ink);
    }
}

/// What a key shows: what it does in a word or two, the character it types,
/// or a drawing.
enum Shows {
    Word(&'static str),
    Mark(char),
    Icon(Icon),
}

/// What `key` of the editor's rows shows.
fn face(l: Lang, key: EditKey) -> Shows {
    use texts::editor as said;
    let word = |text| Shows::Word(l.pick(text));
    match key {
        EditKey::Undo => Shows::Icon(Icon::Undo),
        EditKey::Redo => Shows::Icon(Icon::Redo),
        EditKey::Select => Shows::Icon(Icon::Select),
        EditKey::Cut => Shows::Icon(Icon::Cut),
        EditKey::Copy => Shows::Icon(Icon::Copy),
        EditKey::Paste => Shows::Icon(Icon::Paste),
        EditKey::Top => Shows::Icon(Icon::Top),
        EditKey::Bottom => Shows::Icon(Icon::Bottom),
        EditKey::PageUp => Shows::Icon(Icon::PageUp),
        EditKey::PageDown => Shows::Icon(Icon::PageDown),
        EditKey::HideKeys => Shows::Icon(Icon::HideKeys),
        EditKey::Tab => Shows::Word("Tab"),
        EditKey::Home => Shows::Icon(Icon::Home),
        EditKey::End => Shows::Icon(Icon::End),
        EditKey::Left => Shows::Icon(Icon::Left),
        EditKey::Right => Shows::Icon(Icon::Right),
        EditKey::Up => Shows::Icon(Icon::Up),
        EditKey::Down => Shows::Icon(Icon::Down),
        EditKey::Delete => Shows::Icon(Icon::Delete),
        EditKey::Put(ch) => Shows::Mark(ch),
        EditKey::DeleteLine => word(said::DELETE_LINE),
        EditKey::Duplicate => word(said::DUPLICATE),
        EditKey::RaiseLine => word(said::MOVE_UP),
        EditKey::LowerLine => word(said::MOVE_DOWN),
        EditKey::Comment => word(said::COMMENT),
        EditKey::Outdent => word(said::OUTDENT),
        EditKey::Indent => word(said::INDENT),
        EditKey::PickLine => word(said::SELECT_LINE),
        EditKey::Goto => word(said::TO_LINE),
        EditKey::Bracket => word(said::TO_BRACKET),
        EditKey::Within => word(said::IN_BRACKETS),
        EditKey::SelectAll => Shows::Icon(Icon::SelectAll),
    }
}

/// What a button of a bar under the card shows.
enum Mark<'a> {
    Close,
    Up,
    Down,
    Word(&'a str),
}

/// Draw a button of a bar under the card in `r`, darker while a finger
/// holds it.
fn bar_button(c: &mut Canvas, t: &Theme, f: &Fonts, r: Rect, mark: Mark, held: bool) {
    let m = &t.m;
    c.fill_round_rect(r.x, r.y, r.w, r.h, m.dp(KEY_RADIUS_DP), key_fill(t, held));
    let (cx, cy) = r.centre();
    let sw = m.dp(1.6);
    let mut stroke = |[x0, y0, x1, y1]: [f32; 4]| c.line(cx + m.dp(x0), cy + m.dp(y0), cx + m.dp(x1), cy + m.dp(y1), sw, t.pal.text);
    match mark {
        Mark::Close => {
            stroke([-5.0, -5.0, 5.0, 5.0]);
            stroke([-5.0, 5.0, 5.0, -5.0]);
        }
        Mark::Up => {
            stroke([-5.5, 2.75, 0.0, -2.75]);
            stroke([0.0, -2.75, 5.5, 2.75]);
        }
        Mark::Down => {
            stroke([-5.5, -2.75, 0.0, 2.75]);
            stroke([0.0, 2.75, 5.5, -2.75]);
        }
        Mark::Word(word) => c.text_center(&f.heading, word, cx, cy, m.sub_px, t.pal.text),
    }
}

/// How wide a button holding `word` is.
fn word_width(c: &Canvas, t: &Theme, f: &Fonts, word: &str) -> f32 {
    c.text_width(&f.heading, word, t.m.sub_px) + t.m.dp(14.0) * 2.0
}

/// A field of a bar under the card.
struct Entry<'a> {
    at: Rect,
    text: &'a Line,
    /// What it asks for, in grey while it holds nothing.
    hint: &'a str,
    /// What stands at its right end, and whether that tells of nothing
    /// found.
    note: Option<(&'a str, bool)>,
    /// The keyboard types into it.
    focused: bool,
    /// The first letter typed takes the place of all of its text.
    fresh: bool,
}

/// Draw a field of a bar under the card from (`x`, `y`), with its cursor
/// where it stands in its text if `caret`; text too long for it shows the
/// stretch the cursor stands in. Returns where the cursor and the text
/// are.
fn draw_entry(c: &mut Canvas, t: &Theme, f: &Fonts, e: &Entry, x: f32, y: f32, caret: bool) -> (Rect, TextBox) {
    let m = &t.m;
    let (w, h) = (e.at.w, e.at.h);
    c.fill_round_rect(x, y, w, h, m.dp(KEY_RADIUS_DP), t.pal.card);
    if e.focused {
        let sw = m.dp(1.5);
        c.stroke_round_rect(x + sw / 2.0, y + sw / 2.0, w - sw, h - sw, m.dp(KEY_RADIUS_DP) - sw / 2.0, sw, t.pal.accent);
    }
    let (pad, px, cy) = (m.dp(12.0), m.dp(15.0), y + h / 2.0);
    let mut room = w - pad * 2.0 - m.dp(4.0);
    if let Some((note, none)) = e.note {
        let nw = c.text_width(&f.value, note, m.label_px);
        let ink = if none { t.pal.danger } else { t.pal.value };
        c.text_vc(&f.value, note, x + w - pad - nw, cy, m.label_px, ink, None);
        room -= nw + m.dp(8.0);
    }
    let (shown, to_cursor) = widgets::field_text(&f.body, e.text, px, room);
    let (ink_top, ink_bottom) = f.body.ink(px);
    let base = cy - (ink_top + ink_bottom) / 2.0;
    let (top, bottom) = f.body.line(px);
    let at = widgets::caret_rect(t, x + pad + to_cursor, base + top, base + bottom);
    if e.fresh {
        let (top, bottom) = (base + top, base + bottom);
        c.fill_rect(x + pad, top, c.text_width(&f.body, shown, px), bottom - top, mix(t.pal.card, t.pal.accent, 0.3));
    }
    if caret {
        widgets::draw_caret(c, t, at);
    }
    if e.text.is_empty() {
        c.text(&f.body, e.hint, x + pad, base, px, t.pal.placeholder, None);
    } else {
        c.text(&f.body, shown, x + pad, base, px, t.pal.text, None);
    }
    (at, TextBox::new(Rect::new(x, y, w, h), x + pad, room, &f.body, e.text, px))
}

/// Draw the fields of a bar, and give the cursor of the one the keyboard
/// types into and where the text of each stands.
fn entries<const N: usize>(c: &mut Canvas, t: &Theme, f: &Fonts, all: [Entry; N]) -> (Caret, [TextBox; N]) {
    let mut caret = None;
    let texts = all.map(|e| {
        let (at, text) = draw_entry(c, t, f, &e, e.at.x, e.at.y, false);
        if e.focused {
            caret = Some(widgets::caret_over(at, |art, dx, dy| {
                draw_entry(art, t, f, &e, e.at.x - dx, e.at.y - dy, true);
            }));
        }
        text
    });
    (caret.expect("the keyboard types into a field of the bar"), texts)
}

/// Draw the bar that finds and replaces under the card: what to find,
/// which match of how many is selected, the match before and after, and
/// closing the bar; under them what to put in its place, for the match
/// selected or for all; and under those what finding goes by.
fn find_bar(c: &mut Canvas, t: &Theme, f: &Fonts, l: &Layout, ed: &Editor, look: &Look, parts: &mut Vec<(Rect, EditPart)>) -> (Caret, [TextBox; 2]) {
    let Some(Bar::Find { query, with, field, rules, wrong, fresh, .. }) = &ed.bar else { unreachable!("the bar that finds is open") };
    let m = &t.m;
    let lang = look.lang;
    let gap = m.dp(KEY_GAP_DP);
    let (left, right) = (m.margin, m.w as f32 - m.margin);
    let held = |act: EditAct| look.held.contains(&EditPart::Do(act));
    let mut button = |c: &mut Canvas, x: f32, y: f32, w: f32, h: f32, mark: Mark, act: EditAct| {
        let r = Rect::new(x, y, w, h);
        bar_button(c, t, f, r, mark, held(act));
        parts.push((r, EditPart::Do(act)));
    };
    // What to find.
    let (y, h) = key_row(t, l, 0);
    let mut x = right;
    for (mark, act) in [(Mark::Close, EditAct::CloseBar), (Mark::Down, EditAct::Next), (Mark::Up, EditAct::Prev)] {
        x -= h;
        button(c, x, y, h, h, mark, act);
        x -= gap;
    }
    let found = ed.hits().len();
    let count = match wrong {
        true => lang.pick(texts::editor::BAD_PATTERN).to_string(),
        false => format!("{}/{found}", ed.hit_selected().map_or(0, |k| k + 1)),
    };
    let note = (!query.is_empty()).then_some((count.as_str(), found == 0));
    let typing = *field == Field::Query;
    let find = Entry { at: Rect::new(left, y, x - left, h), text: query, hint: lang.pick(texts::editor::FIND), note, focused: typing, fresh: *fresh && typing };
    // What to put in its place.
    let (y, h) = key_row(t, l, 1);
    let mut x = right;
    for (word, act) in [(texts::editor::REPLACE_ALL, EditAct::ReplaceAll), (texts::editor::REPLACE, EditAct::Replace)] {
        let word = lang.pick(word);
        let w = word_width(c, t, f, word);
        x -= w;
        button(c, x, y, w, h, Mark::Word(word), act);
        x -= gap;
    }
    let at = Rect::new(left, y, x - left, h);
    let put = Entry { at, text: with, hint: lang.pick(texts::editor::REPLACE_WITH), note: None, focused: !typing, fresh: false };
    // What finding goes by, each lit while it is on.
    use texts::editor as said;
    let all = [(Rule::Case, said::MATCH_CASE), (Rule::Word, said::WHOLE_WORD), (Rule::Regex, said::REGEX), (Rule::Within, said::IN_SELECTION)];
    for (k, (rule, name)) in all.into_iter().enumerate() {
        let r = key_rect(t, l.strip, 2, k, all.len());
        let (on, act) = (rules.on(rule), EditAct::Rule(rule));
        let idle = rule == Rule::Within && !ed.can_look_within();
        let (fill, ink) = match (on, idle) {
            (true, _) => (t.pal.accent, select::LIT_INK),
            (_, true) => (t.pal.card, mix(t.pal.text, t.pal.card, select::IDLE_FAINT)),
            _ => (key_fill(t, held(act)), t.pal.text),
        };
        c.fill_round_rect(r.x, r.y, r.w, r.h, m.dp(KEY_RADIUS_DP), fill);
        let (cx, cy) = r.centre();
        c.text_center_in(&f.value, lang.pick(name), cx, cy, m.dp(13.0), ink, r.w - m.dp(6.0));
        parts.push((r, EditPart::Do(act)));
    }
    parts.push((find.at, EditPart::Do(EditAct::Into(Field::Query))));
    parts.push((put.at, EditPart::Do(EditAct::Into(Field::With))));
    entries(c, t, f, [find, put])
}

/// Draw the bar that goes to a line under the card: the line's number,
/// asked for as the first and the last there are, going there, and closing
/// the bar.
#[allow(clippy::too_many_arguments)]
fn goto_bar(
    c: &mut Canvas,
    t: &Theme,
    f: &Fonts,
    l: &Layout,
    ed: &Editor,
    look: &Look,
    line: &Line,
    parts: &mut Vec<(Rect, EditPart)>,
) -> (Caret, [TextBox; 1]) {
    let m = &t.m;
    let gap = m.dp(KEY_GAP_DP);
    let (left, right) = (m.margin, m.w as f32 - m.margin);
    let (y, h) = key_row(t, l, 0);
    let close = Rect::new(right - h, y, h, h);
    bar_button(c, t, f, close, Mark::Close, look.held.contains(&EditPart::Do(EditAct::CloseBar)));
    parts.push((close, EditPart::Do(EditAct::CloseBar)));
    let word = look.lang.pick(texts::editor::GO);
    let w = word_width(c, t, f, word);
    let go = Rect::new(close.x - gap - w, y, w, h);
    bar_button(c, t, f, go, Mark::Word(word), look.held.contains(&EditPart::Do(EditAct::Go)));
    parts.push((go, EditPart::Do(EditAct::Go)));
    let range = format!("1–{}", ed.line_count());
    let field = Entry { at: Rect::new(left, y, go.x - gap - left, h), text: line, hint: &range, note: None, focused: true, fresh: false };
    entries(c, t, f, [field])
}
