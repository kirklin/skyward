//! What the editor and the terminal share of a card of text: the handles
//! at the ends of what is selected, what can be done with it offered beside
//! it, the mark that shows how far through the text the view stands, and
//! the keys that stand between the card and the keyboard.

use crate::canvas::Canvas;
use crate::color::{mix, over, Rgba};
use crate::font::Fonts;
use crate::geom::Rect;
use crate::theme::Theme;

/// A handle at an end of the selection: its radius, and the square that
/// answers a finger on it.
const HANDLE_R_DP: f32 = 9.0;
const HANDLE_HIT_DP: f32 = 40.0;

/// The mark that shows how far through the text the view stands: how wide
/// and how short at least it is, how far in from the card's edge, and how
/// wide the strip is that answers a finger on it.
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

/// The keys under the card: a row's height, the gap between two rows and
/// between two keys, and the room over the first row and under the last.
pub const KEY_H_DP: f32 = 38.0;
pub const KEY_GAP_DP: f32 = 6.0;
pub const STRIP_PAD_DP: f32 = 8.0;
/// How round the keys' corners are.
pub const KEY_RADIUS_DP: f32 = 8.0;

/// How tall `rows` rows of keys are with the room over and under them.
pub fn strip_height(t: &Theme, rows: usize) -> f32 {
    let n = rows as f32;
    t.m.dp(STRIP_PAD_DP * 2.0 + KEY_H_DP * n + KEY_GAP_DP * (n - 1.0))
}

/// Where key `k` of the `n` of row `row` is, on a strip whose top is at
/// `top`.
pub fn key_rect(t: &Theme, top: f32, row: usize, k: usize, n: usize) -> Rect {
    let m = &t.m;
    let gap = m.dp(KEY_GAP_DP);
    let w = (m.w as f32 - m.margin * 2.0 - gap * (n as f32 - 1.0)) / n as f32;
    Rect::new(m.margin + k as f32 * (w + gap), top + m.dp(STRIP_PAD_DP) + row as f32 * m.dp(KEY_H_DP + KEY_GAP_DP), w, m.dp(KEY_H_DP))
}

/// The ink of a key lit in the accent, as on the keyboard's own.
pub const LIT_INK: Rgba = Rgba::rgb(255, 255, 255);

/// How far towards what is under it the ink of a control goes that has
/// nothing to do.
pub const IDLE_FAINT: f32 = 0.72;

/// The fill of a key under the card, darker while a finger holds it.
pub fn key_fill(t: &Theme, held: bool) -> Rgba {
    if held {
        mix(t.pal.card, t.pal.text, 0.16)
    } else {
        t.pal.card
    }
}

/// Draw the handle of an end of the selection hanging from (`x`, `y`), the
/// foot of the row at that end: a drop whose point is there, to the left
/// for the start and to the right for the end. Returns where it answers.
pub fn handle(c: &mut Canvas, t: &Theme, x: f32, y: f32, end: bool) -> Rect {
    let m = &t.m;
    let r = m.dp(HANDLE_R_DP);
    let cx = if end { x + r } else { x - r };
    c.fill_circle(cx, y + r, r, t.pal.accent);
    c.fill_rect(x.min(cx), y, r, r, t.pal.accent);
    let hit = m.dp(HANDLE_HIT_DP);
    Rect::new(cx - hit / 2.0, y - m.dp(6.0), hit, hit)
}

/// Draw the handle of the cursor hanging from (`x`, `y`), the foot of its
/// row: a drop whose point is there. Returns where it answers.
pub fn grip(c: &mut Canvas, t: &Theme, x: f32, y: f32) -> Rect {
    let m = &t.m;
    let r = m.dp(HANDLE_R_DP);
    let (cy, side) = (y + r * std::f32::consts::SQRT_2, r * std::f32::consts::FRAC_1_SQRT_2);
    c.fill_circle(x, cy, r, t.pal.accent);
    // From the point down to where its sides meet the circle.
    c.fill_convex(&[(x, y), (x + side, y + side), (x, cy), (x - side, y + side)], t.pal.accent);
    let hit = m.dp(HANDLE_HIT_DP);
    Rect::new(x - hit / 2.0, y - m.dp(4.0), hit, hit)
}

/// The view of a card's text: how many rows there are, how many are in
/// view, and how many are above those, a part of one counted in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct View {
    pub total: usize,
    pub shown: usize,
    pub above: f64,
}

/// Where the mark that shows how far through the text `v` stands is on
/// `card`, whose rows start `pad` under its top; none while the view shows
/// all of the text.
pub fn thumb(t: &Theme, card: Rect, pad: f32, v: View) -> Option<Rect> {
    if v.total <= v.shown {
        return None;
    }
    let m = &t.m;
    let (top, room) = (card.y + pad, card.h - pad * 2.0);
    let h = (room * v.shown as f32 / v.total as f32).max(m.dp(THUMB_MIN_DP)).min(room);
    let y = top + (room - h) * (v.above / (v.total - v.shown) as f64) as f32;
    let w = m.dp(THUMB_W_DP);
    Some(Rect::new(card.x + card.w - m.dp(THUMB_IN_DP) - w, y, w, h))
}

/// How many rows are above the view with the top of that mark dragged to
/// page height `y`.
pub fn dragged_to(t: &Theme, card: Rect, pad: f32, v: View, y: f32) -> f64 {
    let Some(thumb) = thumb(t, card, pad, v) else { return 0.0 };
    let span = (card.h - pad * 2.0 - thumb.h).max(1.0);
    let along = ((y - card.y - pad) / span).clamp(0.0, 1.0);
    f64::from(along) * (v.total - v.shown) as f64
}

/// Draw that mark in `at`, bolder while a finger holds it. Returns where
/// it answers.
pub fn draw_thumb(c: &mut Canvas, t: &Theme, card: Rect, at: Rect, held: bool) -> Rect {
    let m = &t.m;
    let grow = if held { m.dp(1.5) } else { 0.0 };
    let ink = mix(t.pal.card, t.pal.text, if held { 0.5 } else { 0.22 });
    c.fill_round_rect(at.x - grow, at.y, at.w + grow, at.h, (at.w + grow) / 2.0, ink);
    let reach = m.dp(THUMB_HIT_DP);
    Rect::new(card.x + card.w - reach, at.y - m.dp(6.0), reach + m.margin, at.h + m.dp(12.0))
}

/// What the choices offered point to: the top of its first row in view,
/// the foot of its last, the middle of it across the card, and whether
/// handles hang from it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Beside {
    pub top: f32,
    pub foot: f32,
    pub mid: f32,
    pub handles: bool,
}

/// Draw what can be done with the selection, or at the cursor, on a
/// smaller card lifted off the text of `card` beside it: over its first row
/// where there is room, else under its last. Returns where each choice
/// answers.
pub fn bubble<T: Copy>(c: &mut Canvas, t: &Theme, f: &Fonts, card: Rect, beside: Beside, offered: &[(T, &str)], held: impl Fn(T) -> bool) -> Vec<(Rect, T)> {
    let mut parts = Vec::new();
    if offered.is_empty() {
        return parts;
    }
    let m = &t.m;
    // The choices side by side, on as many lines as the card's width takes.
    let (px, pad, item_h, inset) = (m.sub_px, m.dp(BUBBLE_PAD_DP), m.dp(BUBBLE_H_DP), m.dp(6.0));
    let room = card.w - inset * 2.0;
    let mut lines: Vec<Vec<(T, &str, f32)>> = vec![Vec::new()];
    let mut used = 0.0;
    for &(act, name) in offered {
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
    let above = beside.top - off - h;
    let below = beside.foot + if beside.handles { m.dp(HANDLE_R_DP * 2.0) + off / 2.0 } else { off };
    let (top, bottom) = (card.y + inset, card.y + card.h - inset);
    let y = if above >= top {
        above
    } else if below + h <= bottom {
        below
    } else {
        top
    };
    let x = (beside.mid - w / 2.0).clamp(card.x + inset, card.x + card.w - inset - w).round();
    let y = y.round();
    let radius = m.dp(BUBBLE_RADIUS_DP);
    c.shadow_round_rect(x, y, w, h, radius, m.dp(BUBBLE_SHADOW_DP), t.pal.shadow.with_alpha(t.pal.shadow.a.saturating_mul(2)));
    c.fill_round_rect(x, y, w, h, radius, t.pal.popup);
    for (k, line) in lines.iter().enumerate() {
        let mut ix = x;
        let iy = y + item_h * k as f32;
        for &(act, name, iw) in line {
            let at = Rect::new(ix, iy, iw, item_h);
            if held(act) {
                let gap = m.dp(3.0);
                c.fill_round_rect(at.x + gap, at.y + gap, at.w - gap * 2.0, at.h - gap * 2.0, radius - gap, over(t.pal.row_press, t.pal.popup));
            }
            c.text_center(&f.heading, name, at.x + at.w / 2.0, at.y + at.h / 2.0, px, t.pal.text);
            parts.push((at, act));
            ix += iw;
        }
    }
    parts
}

/// What a key under the card, or a round button of the bar over it, shows
/// where a drawing says it shorter than words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    /// An arrow turning back on itself, to the left and to the right.
    Undo,
    Redo,
    /// A magnifying glass.
    Find,
    /// An arrow up to a bar, and down to one.
    Top,
    Bottom,
    /// Two chevrons, one over the other.
    PageUp,
    PageDown,
    /// A keyboard, and a chevron under it that points where the keyboard
    /// goes: down to put it away, up to bring it back.
    HideKeys,
    ShowKeys,
    /// An arrow to a bar: the start of the line, and its end.
    Home,
    End,
    Left,
    Right,
    Up,
    Down,
    /// A key cap pointing right, with a cross in it: the keyboard's
    /// backspace turned round.
    Delete,
    /// The corners of a frame round a cursor.
    Select,
    /// The same corners round a block: all of it.
    SelectAll,
    /// A pair of scissors, a sheet over another, and a clipboard.
    Cut,
    Copy,
    Paste,
    /// A floppy disk.
    Save,
}

/// Draw `icon` centred on (`cx`, `cy`): lines as heavy as the keyboard's
/// own marks.
pub fn draw_icon(c: &mut Canvas, t: &Theme, icon: Icon, cx: f32, cy: f32, ink: Rgba) {
    draw_icon_at(c, t, icon, (cx, cy), 1.0, t.m.dp(1.6), ink);
}

/// Draw `icon` centred on (`cx`, `cy`), `grown` times as large as on a key,
/// in lines `sw` wide.
pub fn draw_icon_at(c: &mut Canvas, t: &Theme, icon: Icon, (cx, cy): (f32, f32), grown: f32, sw: f32, ink: Rgba) {
    let dp = |v: f32| t.m.dp(v) * grown;
    let at = |dx: f32, dy: f32| (cx + dp(dx), cy + dp(dy));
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
    match icon {
        Icon::Undo | Icon::Redo => {
            let s = if icon == Icon::Undo { 1.0 } else { -1.0 };
            arrow(c, &mut stroke, [3.0 * s, -3.0, -7.0 * s, -3.0]);
            stroke(c, [3.0 * s, 6.0, -3.0 * s, 6.0]);
            let (ax, ay) = at(3.0 * s, 1.5);
            // Round the right of its centre for undo, the left for redo.
            let start = if s > 0.0 { -quarter } else { quarter };
            c.stroke_arc(ax, ay, dp(4.5), start, quarter * 2.0, sw, ink);
        }
        Icon::Find => {
            let (gx, gy) = at(-1.5, -1.5);
            c.stroke_circle(gx, gy, dp(5.0), sw, ink);
            stroke(c, [2.1, 2.1, 6.5, 6.5]);
        }
        Icon::Top => {
            stroke(c, [-6.0, -7.0, 6.0, -7.0]);
            arrow(c, &mut stroke, [0.0, 7.0, 0.0, -3.0]);
        }
        Icon::Bottom => {
            stroke(c, [-6.0, 7.0, 6.0, 7.0]);
            arrow(c, &mut stroke, [0.0, -7.0, 0.0, 3.0]);
        }
        Icon::PageUp | Icon::PageDown => {
            let s = if icon == Icon::PageUp { 1.0 } else { -1.0 };
            for dy in [-3.0, 3.0] {
                stroke(c, [-5.0, (dy + 2.5) * s, 0.0, (dy - 2.5) * s]);
                stroke(c, [0.0, (dy - 2.5) * s, 5.0, (dy + 2.5) * s]);
            }
        }
        Icon::HideKeys | Icon::ShowKeys => {
            let (x, y) = at(-8.5, -8.0);
            c.stroke_round_rect(x, y, dp(17.0), dp(10.0), dp(2.2), sw, ink);
            stroke(c, [-3.5, -3.0, 3.5, -3.0]);
            let (ends, tip) = if icon == Icon::HideKeys { (5.0, 8.0) } else { (8.0, 5.0) };
            stroke(c, [-3.5, ends, 0.0, tip]);
            stroke(c, [0.0, tip, 3.5, ends]);
        }
        Icon::Home => {
            stroke(c, [-7.0, -5.0, -7.0, 5.0]);
            arrow(c, &mut stroke, [7.0, 0.0, -3.5, 0.0]);
        }
        Icon::End => {
            stroke(c, [7.0, -5.0, 7.0, 5.0]);
            arrow(c, &mut stroke, [-7.0, 0.0, 3.5, 0.0]);
        }
        Icon::Left => arrow(c, &mut stroke, [6.5, 0.0, -6.5, 0.0]),
        Icon::Right => arrow(c, &mut stroke, [-6.5, 0.0, 6.5, 0.0]),
        Icon::Up => arrow(c, &mut stroke, [0.0, 6.5, 0.0, -6.5]),
        Icon::Down => arrow(c, &mut stroke, [0.0, -6.5, 0.0, 6.5]),
        Icon::Delete => {
            let pts = [[9.5, 0.0], [4.3, -6.5], [-9.5, -6.5], [-9.5, 6.5], [4.3, 6.5]];
            for k in 0..pts.len() {
                let (a, b) = (pts[k], pts[(k + 1) % pts.len()]);
                stroke(c, [a[0], a[1], b[0], b[1]]);
            }
            stroke(c, [-5.5, -2.8, 0.1, 2.8]);
            stroke(c, [-5.5, 2.8, 0.1, -2.8]);
        }
        Icon::Select | Icon::SelectAll => {
            for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                stroke(c, [7.5 * sx, 7.5 * sy, 3.8 * sx, 7.5 * sy]);
                stroke(c, [7.5 * sx, 7.5 * sy, 7.5 * sx, 3.8 * sy]);
            }
            if icon == Icon::Select {
                stroke(c, [0.0, -3.6, 0.0, 3.6]);
            } else {
                let (x, y) = at(-3.8, -3.8);
                c.fill_round_rect(x, y, dp(7.6), dp(7.6), dp(1.4), ink);
            }
        }
        Icon::Cut => {
            for s in [-1.0, 1.0] {
                stroke(c, [4.6 * s, -7.5, -2.9 * s, 3.2]);
                let (x, y) = at(-4.4 * s, 5.2);
                c.stroke_circle(x, y, dp(2.5), sw, ink);
            }
        }
        Icon::Copy => {
            let (x, y) = at(-3.2, -3.2);
            c.stroke_round_rect(x, y, dp(10.4), dp(10.4), dp(2.2), sw, ink);
            for part in [[-7.0, 3.4, -7.0, -5.2], [-5.2, -7.0, 3.4, -7.0], [-7.0, -5.2, -5.2, -7.0]] {
                stroke(c, part);
            }
        }
        Icon::Paste => {
            let (x, y) = at(-6.4, -6.2);
            c.stroke_round_rect(x, y, dp(12.8), dp(14.0), dp(2.2), sw, ink);
            let (x, y) = at(-3.2, -8.4);
            c.fill_round_rect(x, y, dp(6.4), dp(4.2), dp(1.4), ink);
            stroke(c, [-3.0, 1.2, 3.0, 1.2]);
            stroke(c, [-3.0, 4.4, 3.0, 4.4]);
        }
        Icon::Save => {
            // The case with its corner cut off, the shutter at its top and
            // the label at its foot.
            let case = [[-5.4, -7.0], [3.6, -7.0], [7.0, -3.6], [7.0, 5.4], [5.4, 7.0], [-5.4, 7.0], [-7.0, 5.4], [-7.0, -5.4]];
            for k in 0..case.len() {
                let (a, b) = (case[k], case[(k + 1) % case.len()]);
                stroke(c, [a[0], a[1], b[0], b[1]]);
            }
            for part in [[-3.4, -7.0, -3.4, -3.0], [-3.4, -3.0, 2.4, -3.0], [2.4, -3.0, 2.4, -7.0]] {
                stroke(c, part);
            }
            for part in [[-4.0, 7.0, -4.0, 1.4], [-4.0, 1.4, 4.0, 1.4], [4.0, 1.4, 4.0, 7.0]] {
                stroke(c, part);
            }
        }
    }
}
