//! Drawing a page with the browser module beside the recovery.
//!
//! The module is a browser of its own, run in a folder that holds the world
//! it expects. Asked for an address, it draws that one page and ends, and
//! the recovery reads the picture it wrote. What the picture looks like is
//! the module's business; Skyward shows it and nothing more.

use crate::addon;
use anyhow::{bail, Context, Result};
use std::fs;

/// Where that module writes the page it drew, in its own folder.
const SHOT: &str = "tmp/skyward-chromium.png";

/// The page at `url`, as the browser module drew it, or why it drew none.
pub fn draw(url: &str) -> Result<Vec<u8>, String> {
    drawn(url).map_err(|e| format!("{e:#}"))
}

fn drawn(url: &str) -> Result<Vec<u8>> {
    let found = addon::web()?;
    let shot = found.at.join(SHOT);
    // A picture left by an earlier page is not this page's.
    let _ = fs::remove_file(&shot);
    addon::noted(&format!("drawing {url} with the module {}", found.name()));
    let run = addon::Run::start(&found, &[url])?;
    let status = run.wait()?;
    addon::noted(&format!("the module {} ended with {status}", found.name()));
    if !status.success() {
        addon::noted(&format!("the module drew nothing, ending with {status}"));
        let short = match status.code() {
            Some(code) => format!("exit {code}"),
            None => "stopped".to_string(),
        };
        bail!("{short}");
    }
    fs::read(&shot).with_context(|| format!("read the page the module wrote at {}", shot.display()))
}
