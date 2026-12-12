//! A small, isolated event loop shared by startup and Settings. It has
//! neither the recovery socket nor the dispatcher that carries out work.
//! In particular, no answer is logged, dumped, or sent to Android.

use super::*;
use skyward_ui::app::{AccessMethod, Answer, Prompt};
use skyward_ui::settings::Settings;

/// Passed by value into the regular pages. There is no saved session.
pub struct Granted {
    pub(super) settings: Kept,
    pub(super) method: AccessMethod,
}

/// A restarted recovery can inherit a live port. Close it before reading
/// either file. Only a successful return lets the caller serve USB or
/// consume the request in misc.
pub fn guard(cfg: &DeviceConfig, font: &Path, mono: &Path) -> Result<Granted> {
    skyward_sys::usb::set_adb(false);
    skyward_sys::usb::set_mtp(false);
    if ["sys.usb.config", "sys.usb.state"].iter().any(|name| skyward_sys::prop(name).is_some_and(|v| v != "none"))
        || skyward_sys::prop("init.svc.adbd").is_some_and(|v| v != "stopped")
    {
        skyward_sys::usb::set("none", Duration::from_secs(5))?;
    }
    let lock = settings::read_access();
    let kept = settings::read()?;
    let method = lock.as_ref().ok().map(crate::access::method);
    if method != Some(AccessMethod::Off) {
        let fonts = Fonts::load(font, 0, mono)?;
        let mut surface = open_surface()?;
        let (w, h) = surface.size();
        let mut inputs = Inputs::open(w, h, cfg.touch.writes.clone())?;
        let mut backlight = Backlight::open().ok();
        let info = skyward_info::DeviceInfo::of_config(cfg, None);
        let mut panel = Panel {
            surface: &mut surface,
            inputs: &mut inputs,
            backlight: &mut backlight,
            fonts: &fonts,
            info: &info,
            density: cfg.display.density as f32 / 160.0,
            settings: kept.held(),
        };
        match lock.and_then(|lock| panel.run(lock, None)) {
            Ok(true) => {}
            Ok(false) => anyhow::bail!("recovery locked"),
            Err(e) => {
                skyward_sys::kmsg(&format!("recovery lock unavailable: {e:#}"))?;
                panel.ask(Prompt::Unreadable, Keys::Digits, false, 0)?;
                anyhow::bail!("recovery lock unavailable");
            }
        }
    }
    let method = method.context("recovery lock unavailable")?;
    skyward_sys::usb::set_adb(kept.adb());
    Ok(Granted { settings: kept, method })
}

impl Pages<'_> {
    pub(super) fn change_access(&mut self, change: AccessMethod) -> Result<()> {
        let settings = self.app.settings();
        let mut panel = Panel {
            surface: &mut self.surface,
            inputs: &mut self.inputs,
            backlight: &mut self.backlight,
            fonts: &self.fonts,
            info: &self.info,
            density: self.cfg.display.density as f32 / 160.0,
            settings: Some(&settings),
        };
        let result = settings::read_access().and_then(|lock| panel.run(lock, Some(change)));
        let now = monotonic_ms();
        self.app.refresh();
        match result {
            Ok(true) => self.app.access_saved(change, now),
            Ok(false) => {}
            Err(e) => {
                skyward_sys::kmsg(&format!("changing the recovery lock failed: {e:#}"))?;
                self.app.access_failed(now);
            }
        }
        Ok(())
    }
}

struct Panel<'a> {
    surface: &'a mut KmsSurface,
    inputs: &'a mut Inputs,
    backlight: &'a mut Option<Backlight>,
    fonts: &'a Fonts,
    info: &'a skyward_info::DeviceInfo,
    density: f32,
    settings: Option<&'a Settings>,
}

impl Panel<'_> {
    fn run(&mut self, lock: skyward_crypto::access::Lock, change: Option<AccessMethod>) -> Result<bool> {
        crate::access::run(lock, change, |prompt, keys, wrong, delay| self.ask(prompt, keys, wrong, delay), settings::write_access)
    }

    fn ask(&mut self, prompt: Prompt, keys: Keys, wrong: bool, delay: u64) -> Result<Option<Answer>> {
        ensure!(self.density > 0.0, "missing display density");
        let (w, h) = self.surface.size();
        let mut app = App::access(w, h, self.density, prompt, keys);
        app.take_settings(self.settings, None);
        if !self.inputs.has_panel() {
            app.touchscreen_missing();
        }
        let mut frame = Canvas::new(w, h);
        // Discard input queued while deriving a verifier or saving a file.
        self.inputs.read()?;
        let start = monotonic_ms();
        if delay > 0 {
            app.held_off(delay, start);
        } else if wrong {
            app.unlock_failed(NotUnlocked::Wrong, start);
        }
        loop {
            let now = monotonic_ms();
            let mut effects = app.tick(now);
            for input in self.inputs.read()? {
                effects.extend(match input {
                    Event::Touch(t, at) => {
                        if app.display_on() && matches!(t, Touch::Down(..)) {
                            app.frame(self.fonts, self.info);
                        }
                        app.touch(t, self.fonts, at)
                    }
                    Event::Key(k, true) => app.key(k, now),
                    Event::Key(k, false) => app.key_up(k, now),
                });
            }
            let light = app.panel(now);
            if light.is_some() {
                if app.take_dirty() || !self.surface.is_on() {
                    app.compose(&mut frame, self.fonts, self.info, "", now);
                    self.surface.present(&frame)?;
                }
            } else if self.surface.is_on() {
                frame.data.fill(0);
                self.surface.present(&frame)?;
                self.surface.settle()?;
                self.surface.rest()?;
            }
            if let Some(backlight) = self.backlight {
                backlight.show(light)?;
            }
            for effect in effects {
                match effect {
                    Effect::Answer(answer) if prompt != Prompt::Unreadable && now - start >= delay => return Ok(Some(answer)),
                    Effect::LeaveAccess => {
                        app.clear_answer();
                        if matches!(prompt, Prompt::Start | Prompt::Unreadable) {
                            skyward_sys::power(Power::Off)?;
                        }
                        return Ok(None);
                    }
                    _ => {}
                }
            }
            let timeout = app.deadline(now).map_or(1000, |at| at.saturating_sub(now).min(1000) as i32);
            wait(&[self.inputs.fd()], timeout)?;
        }
    }
}
