//! Showing a picture on the page that ran this: what the picture module the
//! recovery carries does.
//!
//! It is given the path of a picture where it starts, in the `path` setting
//! of its own page or as the first word a terminal runs it with. Pictures
//! the owner chose earlier are read from `picture.txt` as well, so a path
//! written by hand still works. Whatever the picture is — PNG, JPEG, GIF,
//! WebP, BMP, TIFF, ICO, and the other formats the image reader knows — is
//! drawn again as a PNG at `out/screen.png`, the one picture Skyward shows
//! under what a module printed.

use anyhow::{Context, Result};
use image::{ImageFormat, ImageReader};
use std::env;
use std::fs::{self, File};
use std::io::BufWriter;
use std::path::Path;

fn main() -> Result<()> {
    let mut words = env::args().skip(1);
    let setting = env::var("SKYWARD_PATH").ok().filter(|at| !at.trim().is_empty());
    // The module's own folder is in the image and cannot be written to, so
    // the owner's choice is read from the setting Skyward passes, from a
    // word given to run it with, and from the shared storage in that order.
    let path = words
        .next()
        .or(setting)
        .or_else(|| {
            ["/sdcard/Skyward/picture.txt", "picture.txt"]
                .iter()
                .find_map(|at| fs::read_to_string(at).ok().map(|text| text.trim().to_string()))
                .filter(|at| !at.is_empty())
        })
        .context("no picture: set one on the module's page, or put a path in sdcard/Skyward/picture.txt")?;
    let at = Path::new(&path);
    println!("showing {}", at.display());
    // The format is read from what the file holds, not from its name: a
    // picture copied under the wrong ending still opens.
    let image = ImageReader::open(at)
        .with_context(|| format!("open {}", at.display()))?
        .with_guessed_format()
        .with_context(|| format!("know the format of {}", at.display()))?
        .decode()
        .with_context(|| format!("read {}", at.display()))?;
    let (width, height) = (image.width(), image.height());
    // The module's own folder is a read-only image, so the picture goes to
    // the shared storage that Skyward reads back from.
    let out = Path::new("/sdcard/Skyward/out");
    fs::create_dir_all(out).context("make the picture folder")?;
    let shot = File::create(out.join("screen.png")).context("make the picture")?;
    image
        .write_to(&mut BufWriter::new(shot), ImageFormat::Png)
        .context("write the picture")?;
    println!("{} by {}, shown", width, height);
    Ok(())
}
