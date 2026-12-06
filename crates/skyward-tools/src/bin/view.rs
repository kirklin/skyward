//! Showing a picture on the page that ran this: what the picture module the
//! recovery carries does.
//!
//! It is given the path of a picture where it starts, in `picture.txt`
//! beside it, or as the first word a terminal runs it with. What it reads
//! is written whole to `out/screen.png`, the picture Skyward shows under
//! what a module printed, so that the page has nothing to decode but what
//! this one wrote.

use anyhow::{Context, Result};
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::Path;

fn main() -> Result<()> {
    let mut words = std::env::args().skip(1);
    let path = match words.next() {
        Some(word) => word,
        // The image's own folder cannot be written to, so the owner's
        // choice of picture is read from the shared storage.
        None => ["/sdcard/Skyward/picture.txt", "picture.txt"]
            .iter()
            .find_map(|at| fs::read_to_string(at).ok().map(|text| text.trim().to_string()))
            .context("no picture: put a path in sdcard/Skyward/picture.txt")?,
    };
    if path.is_empty() {
        anyhow::bail!("no picture: put a path in picture.txt, or give one to run it with");
    }
    let at = Path::new(&path);
    println!("showing {}", at.display());
    let file = File::open(at).with_context(|| format!("open {}", at.display()))?;
    let mut reader = png::Decoder::new(file).read_info().with_context(|| format!("read {}", at.display()))?;
    let mut pixels = vec![0u8; reader.output_buffer_size()];
    let frame = reader.next_frame(&mut pixels).with_context(|| format!("read {}", at.display()))?;
    // The module's own folder is a read-only image, so the picture goes to
    // the shared storage that Skyward reads back from.
    let out = Path::new("/sdcard/Skyward/out");
    fs::create_dir_all(out).context("make the picture folder")?;
    let shot = File::create(out.join("screen.png")).context("make the picture")?;
    let mut encoder = png::Encoder::new(BufWriter::new(shot), frame.width, frame.height);
    encoder.set_color(frame.color_type);
    encoder.set_depth(frame.bit_depth);
    encoder.write_header().context("write the picture")?.write_image_data(&pixels[..frame.buffer_size()]).context("write the picture")?;
    println!("{} by {}, shown", frame.width, frame.height);
    Ok(())
}
