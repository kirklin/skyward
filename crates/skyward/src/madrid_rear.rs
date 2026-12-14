// SPDX-License-Identifier: AGPL-3.0-or-later
//! Madrid DSI-2 is a status display. Never pass it the main canvas.
use anyhow::Result;
use skyward_ui::{Canvas, Fonts, Rgba, Surface, surface::kms::KmsSurface};

pub struct Rear {
    surface: KmsSurface,
    last: Option<(String, Option<(u8, bool)>)>,
}

impl Rear {
    pub fn open(front: &KmsSurface) -> Option<Self> {
        match front.open_madrid_rear() {
            Ok(surface) => Some(Self { surface, last: None }),
            Err(e) => {
                eprintln!("madrid: rear display unavailable: {e:#}");
                None
            }
        }
    }

    pub fn update(&mut self, front: &mut KmsSurface, awake: bool, clock: &str,
                  battery: Option<(u8, bool)>, fonts: &Fonts) -> Result<()> {
        if !awake {
            if !self.surface.is_off() {
                self.surface.turn_off()?;
                self.last = None;
            }
            return Ok(());
        }
        if self.last.as_ref().is_some_and(|(t, b)| t == clock && *b == battery) {
            return Ok(());
        }
        // Both CRTCs use one DRM file. Drain the main flip before committing
        // the rear frame, which uses a blocking commit without a flip event.
        front.settle()?;
        let mut page = Canvas::new(976, 596);
        page.clear(Rgba::rgb(0, 0, 0));
        let mint = Rgba::rgb(112, 235, 204);
        let white = Rgba::rgb(239, 245, 250);
        page.text_center(&fonts.heading, "Skyward", 488., 99., 52., mint);
        page.text_center(&fonts.display, clock, 488., 269., 182., white);
        if let Some((level, charging)) = battery {
            let level = level.min(100);
            let label = if charging { format!("+ {level}%") } else { format!("{level}%") };
            let color = if level < 16 && !charging { Rgba::rgb(255, 147, 110) } else { mint };
            page.text_center(&fonts.strong, &label, 488., 423., 58., color);
            page.fill_round_rect(268., 486., 440., 16., 8., Rgba::rgb(44, 50, 56));
            if level > 0 {
                let width = 4.4 * level as f32;
                page.fill_round_rect(268., 486., width, 16., 8_f32.min(width / 2.), color);
            }
        }
        let mut scan = Canvas::new(596, 976);
        rotate(&page.data, &mut scan.data, 976, 596);
        self.surface.present(&scan)?;
        self.last = Some((clock.to_owned(), battery));
        Ok(())
    }

    pub fn stop(&mut self) {
        if let Err(e) = self.surface.turn_off() {
            eprintln!("madrid: rear display power down failed: {e:#}");
        }
    }
}

// SurfaceFlinger reports ROTATION_90 for the 596 x 976 framebuffer.
fn rotate(src: &[u8], dst: &mut [u8], width: usize, height: usize) {
    for y in 0..height {
        for x in 0..width {
            let from = (y * width + x) * 4;
            let to = (x * height + height - 1 - y) * 4;
            dst[to..to + 4].copy_from_slice(&src[from..from + 4]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clockwise_preserves_channels() {
        let src: Vec<u8> = (0..24).collect();
        let mut dst = [0; 24];
        rotate(&src, &mut dst, 3, 2);
        let expected: Vec<u8> = [3, 0, 4, 1, 5, 2].into_iter()
            .flat_map(|i| i * 4..i * 4 + 4).collect();
        assert_eq!(dst.as_slice(), expected.as_slice());
    }
}
