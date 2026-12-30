//! The terminal page as it is drawn: the rows in view on a card that takes
//! all the room there is over the keys, what is selected with a handle at
//! each end and what can be done with it beside it, the mark that shows
//! how far back the view stands, and under the card the terminal's own keys.

use super::{Term, TermAct, TermKey, TERM_KEYS};
use crate::canvas::Canvas;
use crate::color::{mix, Rgba};
use crate::font::Fonts;
use crate::geom::Rect;
use crate::lang::Lang;
use crate::select::{self, Beside, Icon};
use crate::texts;
use crate::theme::Theme;
use crate::widgets;

pub use crate::select::KEY_RADIUS_DP;

/// How tall a row is for each unit of the type's size, the card's inner
/// padding, and how far under the bar the card starts, in dp.
const PITCH: f32 = 1.42;
const PAD_DP: f32 = 10.0;
const TOP_DP: f32 = 2.0;

/// The round button that goes back to the live screen: its size, and how
/// far in from the card's corner it stands.
const BOTTOM_D_DP: f32 = 38.0;
const BOTTOM_IN_DP: f32 = 12.0;

/// A part of the terminal page that answers a finger.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TermPart {
    Key(TermKey),
    Do(TermAct),
    /// The handle at the end of the selection, or the one at its start.
    Handle(bool),
    /// The mark that shows how far back the view stands.
    Thumb,
}

/// Where the screen and the terminal's own keys sit on the page, and how
/// many rows and columns the screen holds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    /// The card the screen is drawn on.
    pub card: Rect,
    /// The top left of the first cell.
    pub x0: f32,
    pub y0: f32,
    /// The type size, a cell's width, and a row's height.
    pub px: f32,
    pub cell: f32,
    pub pitch: f32,
    pub rows: u16,
    pub cols: u16,
    /// The top of the terminal's own keys.
    pub strip: f32,
}

/// How wide a cell is for each unit of the type's size: the advance of the
/// monospaced face.
pub fn em(f: &Fonts) -> f32 {
    // Measured on a probe canvas: the width does not depend on the canvas.
    Canvas::new(1, 1).text_width(&f.mono, "0", 1000.0) / 1000.0
}

/// Lay out the terminal page for type of `size` dp whose cells are `em` of
/// it wide, with the keyboard under it or put away.
pub fn layout(t: &Theme, em: f32, size: u8, keyboard: bool) -> Layout {
    let m = &t.m;
    let under = if keyboard { widgets::keyboard_height(t) } else { m.bottom_margin };
    let strip = m.h as f32 - under - select::strip_height(t, TERM_KEYS.len());
    let top = widgets::bar_bottom(t) + m.dp(TOP_DP);
    let card = Rect::new(m.margin, top, m.w as f32 - m.margin * 2.0, strip - top);
    let (px, pad) = (m.dp(f32::from(size)), m.dp(PAD_DP));
    // Rows of whole pixels meet without seams.
    let (cell, pitch) = (em * px, (px * PITCH).round());
    let fit = |room: f32, step: f32| ((room - pad * 2.0) / step).floor().max(1.0) as u16;
    Layout { card, x0: card.x + pad, y0: (card.y + pad).round(), px, cell, pitch, rows: fit(card.h, pitch), cols: fit(card.w, cell), strip }
}

impl Layout {
    /// Which row of the view page height `y` is on: the first above them,
    /// the last below.
    pub fn row_at(&self, y: f32) -> u16 {
        (((y - self.y0) / self.pitch).floor().max(0.0) as u16).min(self.rows - 1)
    }

    /// How many columns into the screen page `x` is.
    pub fn col_at(&self, x: f32) -> f32 {
        (x - self.x0) / self.cell
    }

    /// The left edge of column `col`, on a whole pixel, and the top of row
    /// `row` of the view.
    pub fn at(&self, row: u16, col: u16) -> (f32, f32) {
        ((self.x0 + f32::from(col) * self.cell).round(), self.y0 + f32::from(row) * self.pitch)
    }

    /// Where the mark that shows how far back the view stands is; none
    /// while there is nothing before what is in view.
    pub fn thumb(&self, t: &Theme, term: &Term) -> Option<Rect> {
        select::thumb(t, self.card, t.m.dp(PAD_DP), term.view())
    }

    /// How many of the rows kept are above the view with the top of that
    /// mark dragged to page height `y`.
    pub fn scrolled_to(&self, t: &Theme, term: &Term, y: f32) -> usize {
        select::dragged_to(t, self.card, t.m.dp(PAD_DP), term.view(), y).round() as usize
    }
}

/// What the page is drawn from beside the terminal itself.
pub struct Look<'a> {
    pub lang: Lang,
    /// The parts fingers hold down.
    pub held: &'a [TermPart],
    /// Text was copied, and can be put in.
    pub clip: bool,
}

/// The sixteen colours a program names by number, for the light and the
/// dark card: the bright half brighter, and none lost against the card.
const LIGHT: [Rgba; 16] = [
    Rgba::rgb(29, 29, 31),
    Rgba::rgb(201, 40, 33),
    Rgba::rgb(31, 136, 61),
    Rgba::rgb(158, 116, 0),
    Rgba::rgb(31, 92, 214),
    Rgba::rgb(165, 50, 170),
    Rgba::rgb(0, 128, 145),
    Rgba::rgb(118, 118, 124),
    Rgba::rgb(96, 96, 102),
    Rgba::rgb(224, 66, 58),
    Rgba::rgb(52, 163, 82),
    Rgba::rgb(184, 140, 0),
    Rgba::rgb(74, 123, 247),
    Rgba::rgb(196, 86, 199),
    Rgba::rgb(23, 156, 173),
    Rgba::rgb(60, 60, 66),
];
const DARK: [Rgba; 16] = [
    Rgba::rgb(80, 80, 86),
    Rgba::rgb(242, 90, 82),
    Rgba::rgb(98, 197, 84),
    Rgba::rgb(229, 195, 74),
    Rgba::rgb(91, 140, 250),
    Rgba::rgb(198, 111, 224),
    Rgba::rgb(63, 199, 214),
    Rgba::rgb(208, 208, 212),
    Rgba::rgb(128, 128, 134),
    Rgba::rgb(255, 120, 112),
    Rgba::rgb(130, 222, 116),
    Rgba::rgb(245, 215, 110),
    Rgba::rgb(126, 165, 255),
    Rgba::rgb(218, 140, 240),
    Rgba::rgb(103, 218, 230),
    Rgba::rgb(255, 255, 255),
];

/// The colour a cell names, `fallback` for the default; bold makes the
/// first eight colours their bright halves, as terminals do.
fn color(t: &Theme, named: vt100::Color, bold: bool, fallback: Rgba) -> Rgba {
    let table = if t.dark { &DARK } else { &LIGHT };
    match named {
        vt100::Color::Default => fallback,
        vt100::Color::Idx(i @ 0..=7) if bold => table[i as usize + 8],
        vt100::Color::Idx(i @ 0..=15) => table[i as usize],
        // The 6×6×6 cube, then 24 greys.
        vt100::Color::Idx(i @ 16..=231) => {
            let level = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
            let i = i - 16;
            Rgba::rgb(level(i / 36), level(i / 6 % 6), level(i % 6))
        }
        vt100::Color::Idx(i) => {
            let v = 8 + (i - 232) * 10;
            Rgba::rgb(v, v, v)
        }
        vt100::Color::Rgb(r, g, b) => Rgba::rgb(r, g, b),
    }
}

/// Draw the terminal page over its keyboard: the shell's screen on its
/// card, with the cursor where the shell left it while the live screen is
/// in view, and what stands on it and under it. Returns the parts that
/// answer a finger, the topmost last.
pub fn draw(c: &mut Canvas, t: &Theme, f: &Fonts, l: &Layout, term: Option<&Term>, look: &Look) -> Vec<(Rect, TermPart)> {
    c.fill_round_rect(l.card.x, l.card.y, l.card.w, l.card.h, t.m.card_radius, t.pal.card);
    let mut parts = Vec::new();
    if let Some(term) = term {
        screen(c, t, f, l, term);
        over_screen(c, t, f, l, term, look, &mut parts);
    }
    keys(c, t, f, l, term, look, &mut parts);
    parts
}

/// Draw the rows in view.
fn screen(c: &mut Canvas, t: &Theme, f: &Fonts, l: &Layout, term: &Term) {
    let m = &t.m;
    let screen = term.screen();
    let px = l.px;
    // The ideographs of the UI face stand in the middle of their row, and
    // every character on the baseline they have there.
    let (ink_top, ink_bottom) = f.body.ink(px);
    let base = (l.pitch - (ink_bottom - ink_top)) / 2.0 - ink_top;
    let picked = mix(t.pal.card, t.pal.accent, 0.36);
    let selection = term.selection();
    let (cursor_row, cursor_col) = screen.cursor_position();
    let cursor = term.running && !screen.hide_cursor() && !term.scrolled();
    let (rows, cols) = screen.size();
    for row in 0..l.rows.min(rows.get()) {
        let place = term.top() + usize::from(row);
        for col in 0..l.cols.min(cols.get()) {
            let Some(cell) = screen.cell(row, col) else { continue };
            if cell.is_wide_continuation() {
                continue;
            }
            let span = if cell.is_wide() { 2 } else { 1 };
            let ((x, y), (end, _)) = (l.at(row, col), l.at(row, col + span));
            let mut fg = color(t, cell.fgcolor(), cell.bold(), t.pal.text);
            let mut bg = color(t, cell.bgcolor(), false, t.pal.card);
            if cell.inverse() {
                std::mem::swap(&mut fg, &mut bg);
            }
            if selection.is_some_and(|(from, to)| from <= (place, col) && (place, col) < to) {
                (fg, bg) = (if cell.inverse() { t.pal.text } else { fg }, picked);
            }
            if cursor && (row, col) == (cursor_row, cursor_col) {
                (fg, bg) = (t.pal.card, t.pal.accent);
            }
            if cell.dim() {
                fg = mix(fg, bg, 0.45);
            }
            if bg != t.pal.card {
                c.fill_rect(x, y, end - x, l.pitch, bg);
            }
            if let Some(ch) = super::ink(cell) {
                let face = if f.mono.has(ch) { &f.mono } else { &f.body };
                let glyph = cell.contents();
                let gw = c.text_width(face, glyph, px);
                let gx = x + (l.cell * f32::from(span) - gw) / 2.0;
                c.text(face, glyph, gx, y + base, px, fg, None);
                // The face has one weight: bold is the same stroke twice.
                if cell.bold() {
                    c.text(face, glyph, gx + m.dp(0.4), y + base, px, fg, None);
                }
            }
            if cell.underline() {
                c.fill_rect(x, (y + base + m.dp(2.0)).round(), end - x, m.dp(1.0).round().max(1.0), fg);
            }
        }
    }
}

/// Draw what stands on the screen: the mark that shows how far back the
/// view stands, the button that brings the live screen back, the handles of
/// the selection, and what can be done with it.
fn over_screen(c: &mut Canvas, t: &Theme, f: &Fonts, l: &Layout, term: &Term, look: &Look, parts: &mut Vec<(Rect, TermPart)>) {
    let m = &t.m;
    if let Some(thumb) = l.thumb(t, term) {
        let held = look.held.contains(&TermPart::Thumb);
        parts.push((select::draw_thumb(c, t, l.card, thumb, held), TermPart::Thumb));
    }
    if term.scrolled() {
        let part = TermPart::Do(TermAct::Bottom);
        let (d, inset) = (m.dp(BOTTOM_D_DP), m.dp(BOTTOM_IN_DP));
        let at = Rect::new(l.card.x + l.card.w - inset - d, l.card.y + l.card.h - inset - d, d, d);
        c.shadow_round_rect(at.x, at.y, d, d, d / 2.0, m.dp(6.0), t.pal.shadow.with_alpha(t.pal.shadow.a.saturating_mul(2)));
        let fill = if look.held.contains(&part) { mix(t.pal.popup, t.pal.text, 0.16) } else { t.pal.popup };
        c.fill_round_rect(at.x, at.y, d, d, d / 2.0, fill);
        let (cx, cy) = at.centre();
        select::draw_icon(c, t, Icon::Bottom, cx, cy, t.pal.text);
        parts.push((at, part));
    }
    let rows = usize::from(l.rows);
    let selection = term.selection();
    // The foot of a place's row, where a handle hangs, while it is in view.
    let foot = |(row, col): super::Place| {
        let row = row.checked_sub(term.top()).filter(|&row| row < rows)?;
        let (x, y) = l.at(row as u16, col);
        Some((x, y + l.pitch))
    };
    if let Some((from, to)) = selection {
        for (end, place) in [(false, from), (true, to)] {
            if let Some((x, y)) = foot(place) {
                parts.push((select::handle(c, t, x, y, end), TermPart::Handle(end)));
            }
        }
    }
    if !term.bubble {
        return;
    }
    let lang = look.lang;
    let mut offered = Vec::new();
    if selection.is_some() {
        offered.push((TermAct::Copy, lang.pick(texts::editor::COPY)));
    }
    if look.clip && term.running {
        offered.push((TermAct::Paste, lang.pick(texts::editor::PASTE)));
    }
    if !term.whole {
        offered.push((TermAct::SelectAll, lang.pick(texts::editor::SELECT_ALL)));
    }
    let Some((from, to)) = selection.or(term.spot().map(|spot| (spot, spot))) else { return };
    let in_view = |row: usize| row.saturating_sub(term.top()).min(rows - 1) as u16;
    let (first, last) = (in_view(from.0), in_view(to.0));
    let mid = if from.0 == to.0 { (l.at(first, from.1).0 + l.at(first, to.1).0) / 2.0 } else { l.card.x + l.card.w / 2.0 };
    let beside = Beside { top: l.at(first, 0).1, foot: l.at(last, 0).1 + l.pitch, mid, handles: selection.is_some() };
    let drawn = select::bubble(c, t, f, l.card, beside, &offered, |act| look.held.contains(&TermPart::Do(act)));
    parts.extend(drawn.into_iter().map(|(at, act)| (at, TermPart::Do(act))));
}

/// Draw the terminal's own keys under the card. Ctrl and Alt show on while
/// they are, and the key that puts the keyboard away shows what it does.
fn keys(c: &mut Canvas, t: &Theme, f: &Fonts, l: &Layout, term: Option<&Term>, look: &Look, parts: &mut Vec<(Rect, TermPart)>) {
    let m = &t.m;
    for (row, keys) in TERM_KEYS.iter().enumerate() {
        for (k, &key) in keys.iter().enumerate() {
            let r = select::key_rect(t, l.strip, row, k, keys.len());
            let part = TermPart::Key(key);
            let on = term.is_some_and(|term| match key {
                TermKey::Ctrl => term.ctrl,
                TermKey::Alt => term.alt,
                _ => false,
            });
            let (fill, ink) = if on { (t.pal.accent, select::LIT_INK) } else { (select::key_fill(t, look.held.contains(&part)), t.pal.text) };
            c.fill_round_rect(r.x, r.y, r.w, r.h, m.dp(KEY_RADIUS_DP), fill);
            let (cx, cy) = r.centre();
            match face(key, term.is_none_or(|term| term.keys)) {
                Face::Word(word) => c.text_center(&f.value, word, cx, cy, m.dp(13.0), ink),
                Face::Mark(ch) => c.text_center(&f.value, ch.encode_utf8(&mut [0; 4]), cx, cy, m.dp(16.0), ink),
                Face::Icon(icon) => select::draw_icon(c, t, icon, cx, cy, ink),
            }
            parts.push((r, part));
        }
    }
}

/// What a key shows: its name, the character it types, or a drawing.
enum Face {
    Word(&'static str),
    Mark(char),
    Icon(Icon),
}

/// What `key` shows with the keyboard up or put away.
fn face(key: TermKey, keyboard: bool) -> Face {
    match key {
        TermKey::Esc => Face::Word("Esc"),
        TermKey::Tab => Face::Word("Tab"),
        TermKey::Ctrl => Face::Word("Ctrl"),
        TermKey::Alt => Face::Word("Alt"),
        TermKey::Char(ch) => Face::Mark(ch),
        TermKey::Keyboard => Face::Icon(if keyboard { Icon::HideKeys } else { Icon::ShowKeys }),
        TermKey::Home => Face::Icon(Icon::Home),
        TermKey::End => Face::Icon(Icon::End),
        TermKey::PageUp => Face::Icon(Icon::PageUp),
        TermKey::PageDown => Face::Icon(Icon::PageDown),
        TermKey::Left => Face::Icon(Icon::Left),
        TermKey::Up => Face::Icon(Icon::Up),
        TermKey::Down => Face::Icon(Icon::Down),
        TermKey::Right => Face::Icon(Icon::Right),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn named_colours_come_from_the_page_and_the_cube() {
        let t = Theme::light(1440, 3200, 3.5);
        assert_eq!(color(&t, vt100::Color::Default, false, t.pal.text), t.pal.text);
        assert_eq!(color(&t, vt100::Color::Idx(1), false, t.pal.text), LIGHT[1]);
        assert_eq!(color(&t, vt100::Color::Idx(1), true, t.pal.text), LIGHT[9], "bold red is bright red");
        assert_eq!(color(&t, vt100::Color::Idx(196), false, t.pal.text), Rgba::rgb(255, 0, 0));
        assert_eq!(color(&t, vt100::Color::Idx(232), false, t.pal.text), Rgba::rgb(8, 8, 8));
        assert_eq!(color(&t, vt100::Color::Rgb(1, 2, 3), false, t.pal.text), Rgba::rgb(1, 2, 3));
    }
}
