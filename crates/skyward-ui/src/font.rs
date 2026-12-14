use ab_glyph::{Font, FontRef, GlyphId, PxScale, ScaleFont, VariableFont};
use anyhow::{anyhow, Result};
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;

/// One weight instance of a typeface. MiSans ships as a variable font, so
/// every UI weight is the same file with a different `wght` coordinate.
pub struct Face {
    pub(crate) font: FontRef<'static>,
    upem: f32,
    height: f32,
    /// What drawing text in the face has worked out, kept: outlining a
    /// glyph of a variable font, its points moved for the weight, and
    /// rasterizing it cost more than all else a page draws.
    known: RefCell<Known>,
}

/// A glyph's ink: coverage from 0 to 255 for each pixel of a `w` × `h`
/// box whose top-left corner lies (`x`, `y`) from the whole pixel holding
/// the pen position.
pub(crate) struct Ink {
    pub x: i32,
    pub y: i32,
    pub w: u32,
    pub h: u32,
    pub cov: Vec<u8>,
}

/// Glyphs are drawn this many positions to a pixel each way, and their
/// ink kept for each.
pub(crate) const SUBPIXELS: f32 = 4.0;

/// So many glyph inks at the most are kept; past that, they are drawn
/// anew.
const GLYPHS_KEPT: usize = 16_384;

#[derive(Default)]
struct Known {
    /// Each character's glyph and advance, unscaled.
    chars: HashMap<char, (GlyphId, f32)>,
    /// The reference ideograph's ink extent at each em size.
    inks: HashMap<u32, (f32, f32)>,
    /// Each glyph's ink at each size and position within a pixel; nothing
    /// for a glyph without an outline.
    glyphs: HashMap<(u16, u32, u8, u8), Option<Rc<Ink>>>,
}

impl Face {
    fn new(data: &'static [u8], index: u32, weight: f32) -> Result<Self> {
        let mut font =
            FontRef::try_from_slice_and_index(data, index).map_err(|e| anyhow!("parse font: {e}"))?;
        font.set_variation(b"wght", weight);
        let upem = font.units_per_em().ok_or_else(|| anyhow!("font has no units-per-em"))?;
        let height = font.height_unscaled();
        Ok(Face { font, upem, height, known: RefCell::new(Known::default()) })
    }

    /// The glyph for `ch`, and how far it advances the pen at `scale`.
    pub(crate) fn glyph(&self, ch: char, scale: PxScale) -> (GlyphId, f32) {
        let (id, advance) = *self.known.borrow_mut().chars.entry(ch).or_insert_with(|| {
            let id = self.font.glyph_id(ch);
            (id, self.font.h_advance_unscaled(id))
        });
        (id, advance * scale.x / self.height)
    }

    /// The ink of glyph `id` at `scale`, drawn `qx` and `qy` quarters of a
    /// pixel right of and below a whole pixel.
    pub(crate) fn ink_of(&self, id: GlyphId, scale: PxScale, qx: u8, qy: u8) -> Option<Rc<Ink>> {
        let key = (id.0, scale.x.to_bits(), qx, qy);
        if let Some(ink) = self.known.borrow().glyphs.get(&key) {
            return ink.clone();
        }
        // Rasterize with 2 spare columns on each side: ab_glyph_rasterizer's
        // draw_line_scalar can write to x = -1 on negative floor rounding,
        // which wraps into the previous row's rightmost column and fills the
        // rest of the glyph's bounding box with stray coverage.
        const SPARE: u32 = 2;
        let at = ab_glyph::point(qx as f32 / SUBPIXELS, qy as f32 / SUBPIXELS);
        let scale_factor = self.font.as_scaled(scale).scale_factor();
        let ink = self.font.outline(id).map(|outline| {
            let b = outline.px_bounds(scale_factor, at);
            let (w, h) = (b.width() as u32, b.height() as u32);
            let mut raster = ab_glyph_rasterizer::Rasterizer::new((w + 2 * SPARE) as usize, h as usize);
            let h_factor = scale_factor.horizontal;
            let v_factor = -scale_factor.vertical;
            let ox = at.x - b.min.x + SPARE as f32;
            let oy = at.y - b.min.y;
            let map = |&ab_glyph::Point { x, y }| ab_glyph_rasterizer::point(x * h_factor + ox, y * v_factor + oy);
            for curve in &outline.curves {
                match curve {
                    ab_glyph::OutlineCurve::Line(p0, p1) => raster.draw_line(map(p0), map(p1)),
                    ab_glyph::OutlineCurve::Quad(p0, p1, p2) => raster.draw_quad(map(p0), map(p1), map(p2)),
                    ab_glyph::OutlineCurve::Cubic(p0, p1, p2, p3) => raster.draw_cubic(map(p0), map(p1), map(p2), map(p3)),
                }
            }
            let mut cov = vec![0u8; (w * h) as usize];
            raster.for_each_pixel_2d(|gx, gy, c| {
                if gx >= SPARE && gx < SPARE + w {
                    cov[(gy * w + (gx - SPARE)) as usize] = (c.clamp(0.0, 1.0) * 255.0).round() as u8;
                }
            });
            Rc::new(Ink { x: b.min.x as i32, y: b.min.y as i32, w, h, cov })
        });
        let mut known = self.known.borrow_mut();
        if known.glyphs.len() >= GLYPHS_KEPT {
            known.glyphs.clear();
        }
        known.glyphs.insert(key, ink.clone());
        ink
    }

    /// ab_glyph scales by ascent-minus-descent; the UI sizes text by the em,
    /// the same way Android `sp` values are defined.
    pub fn scale(&self, em_px: f32) -> PxScale {
        PxScale::from(em_px * self.height / self.upem)
    }

    /// Whether the typeface draws `ch` itself.
    pub fn has(&self, ch: char) -> bool {
        self.font.glyph_id(ch).0 != 0
    }

    /// Vertical ink extent of the reference ideograph 「中」 relative to the
    /// baseline (negative is above). Rows centre text on this, as the stock
    /// settings do.
    pub fn ink(&self, em_px: f32) -> (f32, f32) {
        if let Some(&ink) = self.known.borrow().inks.get(&em_px.to_bits()) {
            return ink;
        }
        let ink = self.bounds('中', em_px);
        self.known.borrow_mut().inks.insert(em_px.to_bits(), ink);
        ink
    }

    /// The line text is set on, above and below the baseline (negative is
    /// above): the face's ascent and descent, which a text field's cursor
    /// spans.
    pub fn line(&self, em_px: f32) -> (f32, f32) {
        let k = em_px / self.upem;
        (-self.font.ascent_unscaled() * k, -self.font.descent_unscaled() * k)
    }

    /// Height of a capital letter above the baseline, for Latin lettering
    /// placed by its cap line.
    pub fn cap(&self, em_px: f32) -> f32 {
        -self.bounds('H', em_px).0
    }

    /// Where the ink of `text` set at `em_px` starts and ends along the
    /// line, from where the pen starts: its glyphs' leftmost ink and their
    /// rightmost, from their outlines, unrounded. The pen moves as a run of
    /// text is drawn, kerning and all.
    pub fn ink_span(&self, text: &str, em_px: f32) -> (f32, f32) {
        let scale = self.scale(em_px);
        let scaled = self.font.as_scaled(scale);
        let k = em_px / self.upem;
        let (mut pen, mut prev, mut span) = (0.0, None, (f32::MAX, f32::MIN));
        for ch in text.chars() {
            let (id, advance) = self.glyph(ch, scale);
            if let Some(p) = prev {
                pen += scaled.kern(p, id);
            }
            if let Some(o) = self.font.outline(id) {
                span = (span.0.min(pen + o.bounds.min.x * k), span.1.max(pen + o.bounds.max.x * k));
            }
            pen += advance;
            prev = Some(id);
        }
        span
    }

    /// How far along the line the pen stands before each character of
    /// `text` set at `em_px` and after the last, kerning and all: one
    /// more place than the text has characters.
    pub fn stops(&self, text: &str, em_px: f32) -> Vec<f32> {
        let scale = self.scale(em_px);
        let scaled = self.font.as_scaled(scale);
        let (mut pen, mut prev) = (0.0, None);
        let mut stops = vec![0.0];
        for ch in text.chars() {
            let (id, advance) = self.glyph(ch, scale);
            if let Some(p) = prev {
                pen += scaled.kern(p, id);
            }
            pen += advance;
            prev = Some(id);
            stops.push(pen);
        }
        stops
    }

    fn bounds(&self, ch: char, em_px: f32) -> (f32, f32) {
        let glyph = self.font.glyph_id(ch).with_scale_and_position(self.scale(em_px), ab_glyph::point(0.0, 0.0));
        let og = self.font.outline_glyph(glyph).unwrap_or_else(|| panic!("font has no outline for {ch:?}"));
        let b = og.px_bounds();
        (b.min.y, b.max.y)
    }
}

/// `wght` per text role, fitted on Xiaomi 17 Ultra screenshots:
/// for each string, the size and weight whose rendering matches the ink
/// width, height and colour-normalised coverage (`skyward-preview --match`).
pub struct Weights {
    pub title: f32,
    pub heading: f32,
    pub label: f32,
    pub body: f32,
    pub value: f32,
    pub badge: f32,
    pub status: f32,
    pub strong: f32,
    pub speed: f32,
    pub display: f32,
}

pub const STOCK_WEIGHTS: Weights = Weights {
    title: 322.0,
    heading: 365.0,
    label: 370.0,
    body: 315.0,
    value: 320.0,
    badge: 505.0,
    status: 485.0,
    strong: 545.0,
    speed: 680.0,
    display: 480.0,
};

pub struct Fonts {
    /// Large page title.
    pub title: Face,
    /// Row, card and grid-value titles.
    pub heading: Face,
    /// Section captions.
    pub label: Face,
    /// Subtitles, placeholders and explanatory text.
    pub body: Face,
    /// Trailing values.
    pub value: Face,
    pub badge: Face,
    pub status: Face,
    /// Digits inside the battery pill.
    pub strong: Face,
    /// How fast data goes, in the status bar.
    pub speed: Face,
    /// The About page wordmark.
    pub display: Face,
    /// The terminal's monospaced face, for the characters it has.
    pub mono: Face,
    /// What the UI typeface says about itself.
    pub info: FontInfo,
    /// What the monospaced typeface says about itself.
    pub mono_info: FontInfo,
    data: &'static [u8],
    index: u32,
}

/// A typeface's own name, version and copyright, from its name table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FontInfo {
    pub family: String,
    pub version: String,
    /// The copyright notice, when the font carries one; some leave it to the
    /// licence file that comes with them.
    pub copyright: Option<String>,
}

impl FontInfo {
    fn read(data: &[u8], index: u32) -> Result<FontInfo> {
        let face = ttf_parser::Face::parse(data, index).map_err(|e| anyhow!("parse font: {e}"))?;
        let name = |id: u16| -> Option<String> {
            face.names().into_iter().filter(|n| n.name_id == id && n.is_unicode()).find_map(|n| n.to_string())
        };
        let needed = |id: u16| name(id).ok_or_else(|| anyhow!("the font names no entry {id}"));
        let version = needed(ttf_parser::name_id::VERSION)?;
        Ok(FontInfo {
            family: needed(ttf_parser::name_id::FAMILY)?,
            // "Version 4.009" names the version twice in a row labelled 版本.
            version: version.trim_prefix("Version ").to_string(),
            copyright: name(ttf_parser::name_id::COPYRIGHT_NOTICE),
        })
    }
}

/// Read a font file for the life of the process: the faces borrow its bytes.
fn leak(path: &Path) -> Result<&'static [u8]> {
    let bytes = std::fs::read(path).map_err(|e| anyhow!("read font {}: {e}", path.display()))?;
    Ok(Box::leak(bytes.into_boxed_slice()))
}

impl Fonts {
    /// The UI typeface from `path` (face `index` of a collection) and the
    /// terminal's monospaced one from `mono`.
    pub fn load(path: impl AsRef<Path>, index: u32, mono: impl AsRef<Path>) -> Result<Self> {
        Self::load_with(path, index, mono, &STOCK_WEIGHTS)
    }

    pub fn load_with(path: impl AsRef<Path>, index: u32, mono: impl AsRef<Path>, w: &Weights) -> Result<Self> {
        Self::from_bytes(leak(path.as_ref())?, index, leak(mono.as_ref())?, w)
    }

    /// The faces over font files already read: one copy of the bytes backs
    /// every weight instance.
    fn from_bytes(data: &'static [u8], index: u32, mono_data: &'static [u8], w: &Weights) -> Result<Self> {
        let face = |wght: f32| Face::new(data, index, wght);
        Ok(Fonts {
            title: face(w.title)?,
            heading: face(w.heading)?,
            label: face(w.label)?,
            body: face(w.body)?,
            value: face(w.value)?,
            badge: face(w.badge)?,
            status: face(w.status)?,
            strong: face(w.strong)?,
            speed: face(w.speed)?,
            display: face(w.display)?,
            // A single-weight file: the coordinate asks for the weight it is.
            mono: Face::new(mono_data, 0, 400.0)?,
            info: FontInfo::read(data, index)?,
            mono_info: FontInfo::read(mono_data, 0)?,
            data,
            index,
        })
    }

    /// An extra instance at an arbitrary `wght` coordinate.
    pub fn face(&self, weight: f32) -> Result<Face> {
        Face::new(self.data, self.index, weight)
    }

    /// `(tag, min, default, max)` for every variation axis.
    pub fn axes(&self) -> Vec<(String, f32, f32, f32)> {
        self.title
            .font
            .variations()
            .into_iter()
            .map(|a| (String::from_utf8_lossy(&a.tag).into_owned(), a.min_value, a.default_value, a.max_value))
            .collect()
    }
}

/// The typefaces the recovery image carries, from the repository. Their
/// files are read once for the whole test program: each read is kept for
/// the life of the process, and MiSans alone is 20 MB.
#[cfg(test)]
pub(crate) fn bundled() -> Fonts {
    static FILES: std::sync::OnceLock<(&'static [u8], &'static [u8])> = std::sync::OnceLock::new();
    let &(data, mono) = FILES.get_or_init(|| {
        let dir = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../resources/fonts"));
        (leak(&dir.join("MiSansVF.ttf")).unwrap(), leak(&dir.join("KirkMono-Regular.ttf")).unwrap())
    });
    Fonts::from_bytes(data, 0, mono, &STOCK_WEIGHTS).unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_as_tall_as_the_stock_search_fields_cursor() {
        // Xiaomi 17 Ultra, 3 px a dp, the search field's 16.9 dp text: its
        // placeholder's ink 47 px tall, its cursor 69 px, measured on screen.
        let f = bundled();
        let em = 16.9 * 3.0;
        let (ink_top, ink_bottom) = f.heading.ink(em);
        let (top, bottom) = f.heading.line(em);
        assert!((ink_bottom - ink_top - 47.0).abs() <= 2.0, "ink {ink_top}..{ink_bottom}");
        assert!((bottom - top - 69.0).abs() <= 2.0, "line {top}..{bottom}");
    }

    #[test]
    fn padded_rasterizer_prevents_cross_row_underflow_fill_on_display_y() {
        let f = bundled();
        let scale = f.display.scale(99.2);
        let (id, _) = f.display.glyph('y', scale);
        let baseline_sum: u64 = f.display.ink_of(id, scale, 0, 0).unwrap().cov.iter().map(|&c| u64::from(c)).sum();
        for qx in 0..4u8 {
            let ink = f.display.ink_of(id, scale, qx, 0).unwrap();
            let sum: u64 = ink.cov.iter().map(|&c| u64::from(c)).sum();
            // Without horizontal padding, qx=2 underflows into the previous
            // row and fills the whole bounding box with translucent ink.
            assert_eq!(ink.cov[(ink.h as usize - 1) * ink.w as usize + ink.w as usize - 1], 0, "qx={qx} bottom-right corner must stay clear");
            let diff = sum.abs_diff(baseline_sum);
            assert!(diff * 10 < baseline_sum, "qx={qx} total ink {sum} diverged from qx=0 ink {baseline_sum}");
        }
    }
}
