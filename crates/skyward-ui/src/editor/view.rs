//! The editor page as it is drawn: the file's name in the bar, where it is
//! and where the cursor is over the card, the rows in view on the card
//! beside their line numbers, what is selected with a handle at each end,
//! what can be done with it offered beside it, how far down the text the
//! view stands, and under the card the editor's keys or the bar that finds
//! and replaces.

use super::{advance, notation, Bar, EditAct, EditKey, Editor, Field, KEYS};
use crate::canvas::Canvas;
use crate::color::{mix, over, Rgba};
use crate::font::{Face, Fonts};
use crate::geom::Rect;
use crate::lang::Lang;
use crate::line::Line;
use crate::texts;
use crate::theme::Theme;
use crate::widgets::{self, Caret, TextBox};

/// Type size, line pitch and inner padding of the card, in dp.
const TEXT_DP: f32 = 13.0;
const PITCH_DP: f32 = 20.0;
const PAD_DP: f32 = 10.0;

/// How tall the line over the card is that says where the file is and
/// where the cursor is, and how far under the bar its words are centred.
const CAPTION_DP: f32 = 26.0;
const CAPTION_CY_DP: f32 = 10.0;

/// The keys under the card: a row's height, the gap between two rows and
/// between two keys, and the room over the first row and under the last.
const KEY_H_DP: f32 = 38.0;
const KEY_GAP_DP: f32 = 6.0;
const STRIP_PAD_DP: f32 = 8.0;
/// How round the keys' corners are.
pub const KEY_RADIUS_DP: f32 = 8.0;

/// A handle at an end of the selection: its radius, and the square that
/// answers a finger on it.
const HANDLE_R_DP: f32 = 9.0;
const HANDLE_HIT_DP: f32 = 40.0;

/// The mark that shows how far down the text the view stands: how wide and
/// how short at least it is, how far in from the card's edge, and how wide
/// the strip is that answers a finger on it.
const THUMB_W_DP: f32 = 3.5;
const THUMB_MIN_DP: f32 = 28.0;
const THUMB_IN_DP: f32 = 3.0;
const THUMB_HIT_DP: f32 = 28.0;

/// What is offered beside the selection: a choice's height, the room each
/// side of its words, its corners, and how far it stands off the row.
const BUBBLE_H_DP: f32 = 40.0;
const BUBBLE_PAD_DP: f32 = 14.0;
const BUBBLE_RADIUS_DP: f32 = 12.0;
const BUBBLE_OFF_DP: f32 = 8.0;
const BUBBLE_SHADOW_DP: f32 = 8.0;

/// What stands between the card and the bottom of the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Under {
    /// Nothing: the card reaches the bottom, for reading.
    Nothing,
    /// The keyboard and one row over it: the bar that goes to a line.
    Line,
    /// The keyboard and two rows over it: the editor's keys, or the bar
    /// that finds and replaces.
    Keys,
}

/// A part of the editor page that answers a finger.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditPart {
    Key(EditKey),
    Do(EditAct),
    /// The handle at the end of the selection, or the one at its start.
    Handle(bool),
    /// The mark that shows how far down the text the view stands.
    Thumb,
}

impl Editor {
    /// What stands under the card as the editor is.
    pub fn under(&self) -> Under {
        match (&self.bar, self.keys) {
            (Some(Bar::Goto { .. }), _) => Under::Line,
            (Some(Bar::Find { .. }), _) | (None, true) => Under::Keys,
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

/// How tall `rows` rows of keys are with the room over and under them.
fn strip_height(t: &Theme, rows: usize) -> f32 {
    let n = rows as f32;
    t.m.dp(STRIP_PAD_DP * 2.0 + KEY_H_DP * n + KEY_GAP_DP * (n - 1.0))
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
    };
    (Rect::new(m.margin, top, m.w as f32 - m.margin * 2.0, strip - top), strip)
}

/// How many rows the card shows with `under` under it.
pub fn rows(t: &Theme, under: Under) -> usize {
    let (card, _) = card(t, under);
    ((card.h - t.m.dp(PAD_DP) * 2.0) / t.m.dp(PITCH_DP)).floor().max(1.0) as usize
}

/// The advance of the monospaced face at the card's type size: one cell.
pub fn cell(t: &Theme, f: &Fonts) -> f32 {
    // Measured on a probe canvas: the width does not depend on the canvas.
    Canvas::new(1, 1).text_width(&f.mono, "0", t.m.dp(TEXT_DP))
}

/// Lay out the editor page for cells `cell` wide, with `under` under the
/// card.
pub fn layout(t: &Theme, cell: f32, under: Under) -> Layout {
    let m = &t.m;
    let (card, strip) = card(t, under);
    let pad = m.dp(PAD_DP);
    let cols = ((card.w - pad * 2.0) / cell).floor().max(1.0) as usize;
    Layout { card, x0: card.x + pad, y0: card.y + pad, px: m.dp(TEXT_DP), cell, pitch: m.dp(PITCH_DP), rows: rows(t, under), cols, strip }
}

impl Layout {
    /// Which row of the view page height `y` is on: the first above them,
    /// the last below.
    pub fn row_at(&self, y: f32) -> usize {
        (((y - self.y0) / self.pitch).floor().max(0.0) as usize).min(self.rows - 1)
    }

    /// How many columns into the text page `x` is, past the line numbers.
    pub fn col_at(&self, ed: &Editor, x: f32) -> f32 {
        (x - self.text_x(ed)) / self.cell
    }

    /// Where the text starts, past the line numbers.
    pub fn text_x(&self, ed: &Editor) -> f32 {
        self.x0 + ed.gutter() as f32 * self.cell
    }

    /// The top of row `i` of the view.
    fn row_y(&self, i: usize) -> f32 {
        self.y0 + i as f32 * self.pitch
    }

    /// The stretch the mark that shows where the view stands moves in: its
    /// top, and its height.
    fn track(&self, t: &Theme) -> (f32, f32) {
        let pad = t.m.dp(PAD_DP);
        (self.card.y + pad, self.card.h - pad * 2.0)
    }

    /// Where that mark is; none while the view shows all of the text.
    pub fn thumb(&self, t: &Theme, ed: &Editor) -> Option<Rect> {
        let (total, view) = (ed.total(), ed.view());
        if total <= view {
            return None;
        }
        let m = &t.m;
        let (top, room) = self.track(t);
        let h = (room * view as f32 / total as f32).max(m.dp(THUMB_MIN_DP)).min(room);
        let y = top + (room - h) * ed.top() as f32 / (total - view) as f32;
        let w = m.dp(THUMB_W_DP);
        Some(Rect::new(self.card.x + self.card.w - m.dp(THUMB_IN_DP) - w, y, w, h))
    }

    /// The first row in view with the top of that mark dragged to page
    /// height `y`.
    pub fn scrolled_to(&self, t: &Theme, ed: &Editor, y: f32) -> usize {
        let Some(thumb) = self.thumb(t, ed) else { return 0 };
        let (top, room) = self.track(t);
        let span = (room - thumb.h).max(1.0);
        let along = ((y - top) / span).clamp(0.0, 1.0);
        (along * (ed.total() - ed.view()) as f32).round() as usize
    }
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

/// The file's name, as the bar and the page that asks before leaving it
/// unsaved say it.
pub fn name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Draw the file's name in the bar, between `<` and the round buttons, and
/// under it where the file is and where the cursor stands in it.
fn head(c: &mut Canvas, t: &Theme, f: &Fonts, l: Lang, ed: &Editor) {
    let m = &t.m;
    let side = m.dp(60.0) + widgets::button_pitch(t);
    let px = m.account_title_px;
    let title = tail(c, &f.heading, name(&ed.path), px, m.w as f32 - side * 2.0);
    c.text_center(&f.heading, &title, m.w as f32 / 2.0, m.back_cy, px, t.pal.text);
    let (line, at) = ed.at();
    let stands = texts::editor::position(l, line + 1, at + 1);
    let cy = widgets::bar_bottom(t) + m.dp(CAPTION_CY_DP);
    let (left, right) = (m.margin + m.inner, m.w as f32 - m.margin - m.inner);
    let w = c.text_width(&f.label, &stands, m.label_px);
    c.text_vc(&f.label, &stands, right - w, cy, m.label_px, t.pal.section, None);
    let path = tail(c, &f.label, &ed.path, m.label_px, right - w - m.dp(16.0) - left);
    c.text_vc(&f.label, &path, left, cy, m.label_px, t.pal.section, None);
}

/// Draw the editor page above its keyboard: the bar's words, the card and
/// what it shows, and what stands under the card.
pub fn draw(c: &mut Canvas, t: &Theme, f: &Fonts, l: &Layout, ed: &Editor, look: &Look) -> Drawn {
    let m = &t.m;
    assert_eq!((ed.view(), ed.gutter() + ed.cols()), (l.rows, l.cols), "the editor is wrapped to the card it is drawn on");
    head(c, t, f, look.lang, ed);
    c.fill_round_rect(l.card.x, l.card.y, l.card.w, l.card.h, m.card_radius, t.pal.card);
    let mut parts = Vec::new();
    let rows = ed.visible();
    let x0 = l.text_x(ed);
    let selection = ed.selection();
    let (found, picked) = (mix(t.pal.card, t.pal.accent, 0.16), mix(t.pal.card, t.pal.accent, 0.36));
    let faint = mix(t.pal.text, t.pal.card, 0.58);
    let (cursor_line, _) = ed.at();
    for (i, &(line, start, text)) in rows.iter().enumerate() {
        let y = l.row_y(i);
        let end = start + text.chars().count();
        let mut wash = |from: usize, to: usize, past: bool, color: Rgba| {
            let (a, b) = span(text, start, from, to);
            let more = if past { l.cell * 0.5 } else { 0.0 };
            c.fill_rect(x0 + a as f32 * l.cell, y - m.dp(1.5), (b - a) as f32 * l.cell + more, l.pitch, color);
        };
        for &(_, a, b) in ed.hits().iter().filter(|&&(at, a, b)| at == line && a < end && b > start) {
            wash(a, b, false, found);
        }
        // What is selected, and past the end of a line whose break is.
        if let Some((from, to)) = selection {
            let last_row = rows.get(i + 1).is_none_or(|next| next.0 != line);
            let a = if from.0 < line { start } else { from.1 };
            let (b, past) = if to.0 > line { (end, last_row) } else { (to.1, false) };
            if (from.0..=to.0).contains(&line) && a <= end && b >= start && (a < b || past) {
                wash(a.max(start), b.min(end), past, picked);
            }
        }
        if start == 0 {
            let number = (line + 1).to_string();
            let ink = if line == cursor_line { t.pal.text } else { faint };
            let x = l.x0 + (ed.gutter() - 1 - number.len()) as f32 * l.cell;
            c.text(&f.mono, &number, x, y - f.body.ink(l.px).0, l.px, ink, None);
        }
        text_row(c, t, f, l, x0, y, text);
    }
    let editing = ed.bar.is_none();
    // The cursor shows while nothing is selected and the keyboard types
    // into the text.
    let (row, x) = ed.cursor();
    let shown = row.checked_sub(ed.top()).filter(|&i| i < rows.len());
    let mut caret = shown.filter(|_| editing && ed.keys && selection.is_none()).map(|i| {
        let y = l.row_y(i);
        let base = y - f.body.ink(l.px).0;
        let (top, bottom) = f.mono.line(l.px);
        let at = widgets::caret_rect(t, x0 + x as f32 * l.cell, base + top, base + bottom);
        // The text goes over the cursor, as a text field draws them.
        widgets::caret_over(at, |art, dx, dy| {
            art.clear(t.pal.card);
            widgets::draw_caret(art, t, Rect { x: at.x - dx, y: at.y - dy, ..at });
            text_row(art, t, f, l, x0 - dx, y - dy, rows[i].2);
        })
    });
    if let Some(thumb) = l.thumb(t, ed) {
        let held = look.held.contains(&EditPart::Thumb);
        let grow = if held { m.dp(1.5) } else { 0.0 };
        let ink = mix(t.pal.card, t.pal.text, if held { 0.5 } else { 0.22 });
        c.fill_round_rect(thumb.x - grow, thumb.y, thumb.w + grow, thumb.h, (thumb.w + grow) / 2.0, ink);
        let reach = m.dp(THUMB_HIT_DP);
        parts.push((Rect::new(l.card.x + l.card.w - reach, thumb.y - m.dp(6.0), reach + m.margin, thumb.h + m.dp(12.0)), EditPart::Thumb));
    }
    let mut fields = Vec::new();
    match &ed.bar {
        None if ed.keys => keys(c, t, f, l, ed, look, &mut parts),
        None => {}
        Some(Bar::Find { query, with, field, .. }) => {
            let (over, [find, put]) = find_bar(c, t, f, l, ed, look, (query, with, *field), &mut parts);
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
        let in_view = |(row, x): (usize, usize)| row.checked_sub(ed.top()).filter(|&i| i < l.rows).map(|i| (x0 + x as f32 * l.cell, l.row_y(i) + l.pitch));
        if let Some((from, to)) = ed.selection_spots() {
            for (end, spot) in [(false, from), (true, to)] {
                if let Some((x, y)) = in_view(spot) {
                    parts.push((handle(c, t, x, y, end), EditPart::Handle(end)));
                }
            }
        }
        if ed.bubble {
            bubble(c, t, f, l, ed, look, &mut parts);
        }
    }
    Drawn { caret, parts, fields }
}

/// The columns of a row, whose text starts at character `start` of its
/// line, that the line's characters from `from` to `to` take.
fn span(text: &str, start: usize, from: usize, to: usize) -> (usize, usize) {
    let (mut a, mut b, mut col) = (0, 0, 0);
    for (n, ch) in text.chars().enumerate() {
        let at = start + n;
        if at == from {
            a = col;
        }
        if at == to {
            b = col;
        }
        col += advance(ch, col);
    }
    let end = start + text.chars().count();
    (if from >= end { col } else { a }, if to >= end { col } else { b })
}

/// Draw a row of the file from `x0`, its top at `y`: each character in the
/// cells it takes, a tab as the room to its stop, and a control character
/// or a byte that is not text dimmed as what stands for it.
fn text_row(c: &mut Canvas, t: &Theme, f: &Fonts, l: &Layout, x0: f32, y: f32, text: &str) {
    // Every row sits on the baseline the UI face would give it, as the
    // terminal's rows do.
    let base = y - f.body.ink(l.px).0;
    let mut col = 0;
    let mut buf = [0u8; 4];
    for ch in text.chars() {
        let w = advance(ch, col);
        if ch != ' ' && ch != '\t' {
            let stands = notation(ch);
            let glyph = stands.as_deref().unwrap_or_else(|| ch.encode_utf8(&mut buf));
            let ink = if stands.is_some() { mix(t.pal.text, t.pal.card, 0.45) } else { t.pal.text };
            let face = if glyph.chars().all(|g| f.mono.has(g)) { &f.mono } else { &f.body };
            let gw = c.text_width(face, glyph, l.px);
            c.text(face, glyph, x0 + col as f32 * l.cell + (l.cell * w as f32 - gw) / 2.0, base, l.px, ink, None);
        }
        col += w;
    }
}

/// Draw the handle of an end of the selection hanging from (`x`, `y`), the
/// foot of the row at that end: a drop whose point is there, to the left
/// for the start and to the right for the end. Returns where it answers.
fn handle(c: &mut Canvas, t: &Theme, x: f32, y: f32, end: bool) -> Rect {
    let m = &t.m;
    let r = m.dp(HANDLE_R_DP);
    let cx = if end { x + r } else { x - r };
    c.fill_circle(cx, y + r, r, t.pal.accent);
    c.fill_rect(x.min(cx), y, r, r, t.pal.accent);
    let hit = m.dp(HANDLE_HIT_DP);
    Rect::new(cx - hit / 2.0, y - m.dp(6.0), hit, hit)
}

/// Draw what can be done with the selection, or at the cursor, on a card
/// lifted off the text beside it: over its first row where there is room,
/// else under its last.
fn bubble(c: &mut Canvas, t: &Theme, f: &Fonts, l: &Layout, ed: &Editor, look: &Look, parts: &mut Vec<(Rect, EditPart)>) {
    let m = &t.m;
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
    if offered.is_empty() {
        return;
    }
    // Where it points: the rows of the selection in view, or the cursor's.
    let last = ed.top() + l.rows - 1;
    let ((r0, c0), (r1, c1)) = selection.unwrap_or((ed.cursor(), ed.cursor()));
    if selection.is_none() && !(ed.top()..=last).contains(&r0) {
        return;
    }
    let x0 = l.text_x(ed);
    let (first, end) = (r0.clamp(ed.top(), last) - ed.top(), r1.clamp(ed.top(), last) - ed.top());
    let mid = match r0 == r1 {
        true => x0 + (c0 + c1) as f32 / 2.0 * l.cell,
        false => l.card.x + l.card.w / 2.0,
    };
    // The choices side by side, on as many lines as the card's width takes.
    let (px, pad, item_h, inset) = (m.sub_px, m.dp(BUBBLE_PAD_DP), m.dp(BUBBLE_H_DP), m.dp(6.0));
    let room = l.card.w - inset * 2.0;
    let mut lines: Vec<Vec<(EditAct, &str, f32)>> = vec![Vec::new()];
    let mut used = 0.0;
    for (act, name) in offered {
        let w = c.text_width(&f.heading, name, px) + pad * 2.0;
        if used + w > room && used > 0.0 {
            lines.push(Vec::new());
            used = 0.0;
        }
        lines.last_mut().expect("a line is there to add to").push((act, name, w));
        used += w;
    }
    let w = lines.iter().map(|line| line.iter().map(|item| item.2).sum::<f32>()).fold(0.0, f32::max);
    let h = item_h * lines.len() as f32;
    let off = m.dp(BUBBLE_OFF_DP);
    let above = l.row_y(first) - off - h;
    let below = l.row_y(end) + l.pitch + if selection.is_some() { m.dp(HANDLE_R_DP * 2.0) + off / 2.0 } else { off };
    let (top, bottom) = (l.card.y + inset, l.card.y + l.card.h - inset);
    let y = if above >= top {
        above
    } else if below + h <= bottom {
        below
    } else {
        top
    };
    let x = (mid - w / 2.0).clamp(l.card.x + inset, l.card.x + l.card.w - inset - w).round();
    let y = y.round();
    let radius = m.dp(BUBBLE_RADIUS_DP);
    c.shadow_round_rect(x, y, w, h, radius, m.dp(BUBBLE_SHADOW_DP), t.pal.shadow.with_alpha(t.pal.shadow.a.saturating_mul(2)));
    c.fill_round_rect(x, y, w, h, radius, t.pal.popup);
    for (k, line) in lines.iter().enumerate() {
        let mut ix = x;
        let iy = y + item_h * k as f32;
        for &(act, name, iw) in line {
            let at = Rect::new(ix, iy, iw, item_h);
            if look.held.contains(&EditPart::Do(act)) {
                let gap = m.dp(3.0);
                c.fill_round_rect(at.x + gap, at.y + gap, at.w - gap * 2.0, at.h - gap * 2.0, radius - gap, over(t.pal.row_press, t.pal.popup));
            }
            c.text_center(&f.heading, name, at.x + at.w / 2.0, at.y + at.h / 2.0, px, t.pal.text);
            parts.push((at, EditPart::Do(act)));
            ix += iw;
        }
    }
}

/// The top of row `row` of what stands under the card, and its height.
fn key_row(t: &Theme, l: &Layout, row: usize) -> (f32, f32) {
    let m = &t.m;
    (l.strip + m.dp(STRIP_PAD_DP) + row as f32 * m.dp(KEY_H_DP + KEY_GAP_DP), m.dp(KEY_H_DP))
}

/// The fill of a key under the card, darker while a finger holds it.
fn key_fill(t: &Theme, held: bool) -> Rgba {
    if held {
        mix(t.pal.card, t.pal.text, 0.16)
    } else {
        t.pal.card
    }
}

/// Draw the editor's two rows of keys under the card. Undo and redo show
/// faint while there is nothing for them to do.
fn keys(c: &mut Canvas, t: &Theme, f: &Fonts, l: &Layout, ed: &Editor, look: &Look, parts: &mut Vec<(Rect, EditPart)>) {
    let m = &t.m;
    let gap = m.dp(KEY_GAP_DP);
    for (row, keys) in KEYS.iter().enumerate() {
        let n = keys.len() as f32;
        let w = (m.w as f32 - m.margin * 2.0 - gap * (n - 1.0)) / n;
        let (y, h) = key_row(t, l, row);
        for (k, &key) in keys.iter().enumerate() {
            let r = Rect::new(m.margin + k as f32 * (w + gap), y, w, h);
            let part = EditPart::Key(key);
            c.fill_round_rect(r.x, r.y, r.w, r.h, m.dp(KEY_RADIUS_DP), key_fill(t, look.held.contains(&part)));
            let idle = match key {
                EditKey::Undo => !ed.can_undo(),
                EditKey::Redo => !ed.can_redo(),
                _ => false,
            };
            let ink = if idle { mix(t.pal.text, t.pal.card, 0.72) } else { t.pal.text };
            let (cx, cy) = r.centre();
            icon(c, t, f, key, cx, cy, ink);
            parts.push((r, part));
        }
    }
}

/// Draw what a key of the editor's rows shows, centred on (`cx`, `cy`):
/// lines as heavy as the keyboard's own marks.
fn icon(c: &mut Canvas, t: &Theme, f: &Fonts, key: EditKey, cx: f32, cy: f32, ink: Rgba) {
    let m = &t.m;
    let sw = m.dp(1.6);
    let at = |dx: f32, dy: f32| (cx + m.dp(dx), cy + m.dp(dy));
    let mut stroke = |c: &mut Canvas, [x0, y0, x1, y1]: [f32; 4]| {
        let (a, b) = (at(x0, y0), at(x1, y1));
        c.line(a.0, a.1, b.0, b.1, sw, ink);
    };
    // An arrow from its tail to its tip, with the two strokes of its head.
    let arrow = |c: &mut Canvas, stroke: &mut dyn FnMut(&mut Canvas, [f32; 4]), [x0, y0, x1, y1]: [f32; 4]| {
        stroke(c, [x0, y0, x1, y1]);
        if y0 == y1 {
            let dx = (x0 - x1).signum() * 4.0;
            stroke(c, [x1, y1, x1 + dx, y1 - 4.0]);
            stroke(c, [x1, y1, x1 + dx, y1 + 4.0]);
        } else {
            let dy = (y0 - y1).signum() * 4.0;
            stroke(c, [x1, y1, x1 - 4.0, y1 + dy]);
            stroke(c, [x1, y1, x1 + 4.0, y1 + dy]);
        }
    };
    let quarter = std::f32::consts::FRAC_PI_2;
    match key {
        // An arrow turning back on itself, to the left for undo.
        EditKey::Undo | EditKey::Redo => {
            let s = if key == EditKey::Undo { 1.0 } else { -1.0 };
            arrow(c, &mut stroke, [3.0 * s, -3.0, -7.0 * s, -3.0]);
            stroke(c, [3.0 * s, 6.0, -3.0 * s, 6.0]);
            let (ax, ay) = at(3.0 * s, 1.5);
            // Round the right of its centre for undo, the left for redo.
            let start = if s > 0.0 { -quarter } else { quarter };
            c.stroke_arc(ax, ay, m.dp(4.5), start, quarter * 2.0, sw, ink);
        }
        // A magnifying glass.
        EditKey::Find => {
            let (gx, gy) = at(-1.5, -1.5);
            c.stroke_circle(gx, gy, m.dp(5.0), sw, ink);
            stroke(c, [2.1, 2.1, 6.5, 6.5]);
        }
        // An arrow up to a bar, and down to one.
        EditKey::Top => {
            stroke(c, [-6.0, -7.0, 6.0, -7.0]);
            arrow(c, &mut stroke, [0.0, 7.0, 0.0, -3.0]);
        }
        EditKey::Bottom => {
            stroke(c, [-6.0, 7.0, 6.0, 7.0]);
            arrow(c, &mut stroke, [0.0, -7.0, 0.0, 3.0]);
        }
        // Two chevrons, one over the other.
        EditKey::PageUp | EditKey::PageDown => {
            let s = if key == EditKey::PageUp { 1.0 } else { -1.0 };
            for dy in [-3.0, 3.0] {
                stroke(c, [-5.0, (dy + 2.5) * s, 0.0, (dy - 2.5) * s]);
                stroke(c, [0.0, (dy - 2.5) * s, 5.0, (dy + 2.5) * s]);
            }
        }
        // A keyboard, and a chevron down under it.
        EditKey::HideKeys => {
            let (x, y) = at(-8.5, -8.0);
            c.stroke_round_rect(x, y, m.dp(17.0), m.dp(10.0), m.dp(2.2), sw, ink);
            stroke(c, [-3.5, -3.0, 3.5, -3.0]);
            stroke(c, [-3.5, 5.0, 0.0, 8.0]);
            stroke(c, [0.0, 8.0, 3.5, 5.0]);
        }
        EditKey::Tab => c.text_center(&f.value, "Tab", cx, cy, m.dp(13.0), ink),
        // An arrow to a bar: the start of the line, and its end.
        EditKey::Home => {
            stroke(c, [-7.0, -5.0, -7.0, 5.0]);
            arrow(c, &mut stroke, [7.0, 0.0, -3.5, 0.0]);
        }
        EditKey::End => {
            stroke(c, [7.0, -5.0, 7.0, 5.0]);
            arrow(c, &mut stroke, [-7.0, 0.0, 3.5, 0.0]);
        }
        EditKey::Left => arrow(c, &mut stroke, [6.5, 0.0, -6.5, 0.0]),
        EditKey::Right => arrow(c, &mut stroke, [-6.5, 0.0, 6.5, 0.0]),
        EditKey::Up => arrow(c, &mut stroke, [0.0, 6.5, 0.0, -6.5]),
        EditKey::Down => arrow(c, &mut stroke, [0.0, -6.5, 0.0, 6.5]),
        // A key cap pointing right, with a cross in it: the keyboard's
        // backspace turned round.
        EditKey::Delete => {
            let pts = [[9.5, 0.0], [4.3, -6.5], [-9.5, -6.5], [-9.5, 6.5], [4.3, 6.5]];
            for k in 0..pts.len() {
                let (a, b) = (pts[k], pts[(k + 1) % pts.len()]);
                stroke(c, [a[0], a[1], b[0], b[1]]);
            }
            stroke(c, [-5.5, -2.8, 0.1, 2.8]);
            stroke(c, [-5.5, 2.8, 0.1, -2.8]);
        }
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
/// selected or for all.
#[allow(clippy::too_many_arguments)]
fn find_bar(
    c: &mut Canvas,
    t: &Theme,
    f: &Fonts,
    l: &Layout,
    ed: &Editor,
    look: &Look,
    (query, with, field): (&Line, &Line, Field),
    parts: &mut Vec<(Rect, EditPart)>,
) -> (Caret, [TextBox; 2]) {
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
    let count = format!("{}/{found}", ed.hit_selected().map_or(0, |k| k + 1));
    let note = (!query.is_empty()).then_some((count.as_str(), found == 0));
    let find = Entry { at: Rect::new(left, y, x - left, h), text: query, hint: lang.pick(texts::editor::FIND), note, focused: field == Field::Query };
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
    let put = Entry { at: Rect::new(left, y, x - left, h), text: with, hint: lang.pick(texts::editor::REPLACE_WITH), note: None, focused: field == Field::With };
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
    let field = Entry { at: Rect::new(left, y, go.x - gap - left, h), text: line, hint: &range, note: None, focused: true };
    entries(c, t, f, [field])
}
