//! The verified boot page: what the slot's vbmeta image says of dm-verity
//! and verification, the change a swipe makes, and the copy of the image
//! kept on the metadata partition so that a change can be undone without a
//! computer.

use super::*;

/// What a slot's verified boot stands at, as the page shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Avb {
    pub state: skyward_vab::avb::State,
    /// The bootloader is locked, so it turns away a slot whose vbmeta image
    /// was changed.
    pub locked: bool,
}

/// The text a check is named by on the page.
pub(super) fn check_name(check: AvbCheck) -> Text {
    match check {
        AvbCheck::Verity => texts::avb::VERITY,
        AvbCheck::Verification => texts::avb::VERIFICATION,
    }
}

impl App {
    /// What the runtime read of the slot's verified boot.
    pub fn set_avb(&mut self, read: Result<Avb, String>) {
        self.state.avb = Some(read);
    }

    /// Pick the change to the flags that a swipe makes, leaving any other.
    pub(super) fn pick_avb(&mut self, check: AvbCheck, on: bool) {
        self.state.avb_next = Some((check, on));
        self.state.confirm = 0.0;
        self.refresh();
    }

    /// How changing the flags went: the change then waits for nothing, and
    /// the page shows what the runtime reads next.
    pub fn avb_changed(&mut self, check: AvbCheck, on: bool, went: Result<(), String>, now: u64) {
        self.state.avb_next = None;
        let l = self.state.lang;
        match went {
            Ok(()) => {
                let state = l.pick(if on { texts::avb::ON } else { texts::avb::OFF });
                self.say(&texts::avb::changed(l, l.pick(check_name(check)), state), now);
            }
            Err(why) => self.say(&why, now),
        }
        self.refresh();
    }

    /// How keeping a copy of the image went.
    pub fn avb_kept(&mut self, went: Result<(), String>, now: u64) {
        let l = self.state.lang;
        match went {
            Ok(()) => self.say(l.pick(texts::avb::BACKED_UP), now),
            Err(why) => self.say(&why, now),
        }
        self.refresh();
    }

    /// How putting a copy back went.
    pub fn avb_put_back(&mut self, went: Result<(), String>, now: u64) {
        let l = self.state.lang;
        match went {
            Ok(()) => self.say(l.pick(texts::avb::RESTORED), now),
            Err(why) => self.say(&why, now),
        }
        self.refresh();
    }
}
