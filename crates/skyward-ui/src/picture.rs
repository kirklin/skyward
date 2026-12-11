//! A picture opened in the file manager, read into a canvas the pages
//! draw.
//!
//! The formats are the ones the image reader knows: PNG, JPEG, GIF, WebP,
//! BMP, TIFF, ICO and the rest. The format is taken from what the file
//! holds rather than from its name, so a picture copied under the wrong
//! ending still opens.

use crate::canvas::Canvas;
use image::ImageReader;
use std::path::Path;

/// A picture the page shows: its canvas, and where it came from.
pub struct Picture {
    /// The place the picture was read from, as the page says it.
    pub path: String,
    /// The picture itself, drawn anew into this page's own colours.
    pub canvas: Canvas,
}

/// Read the picture at `path` into a canvas, whatever format it holds.
pub fn open(path: &str) -> anyhow::Result<Picture> {
    let at = Path::new(path);
    let image = ImageReader::open(at)?.with_guessed_format()?.decode()?;
    let rgba = image.to_rgba8();
    let (w, h) = rgba.dimensions();
    // A canvas of its full size holds every row and every column, which is
    // what a picture is: its own bytes go across whole, in the same row-by-
    // row order the page keeps.
    let mut canvas = Canvas::new(w, h);
    canvas.data = rgba.into_raw();
    Ok(Picture { path: path.to_string(), canvas })
}
