//! The recovery lock has its own prompt and result. It borrows the
//! full-screen keypad and grid without opening the data partition.

use super::*;
use zeroize::{Zeroize, Zeroizing};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccessMethod {
    Off,
    Pin,
    Password,
    Pattern,
}

impl AccessMethod {
    pub const ALL: [Self; 4] = [Self::Off, Self::Pin, Self::Password, Self::Pattern];

    pub fn label(self) -> Text {
        match self {
            Self::Off => texts::access::NONE,
            Self::Pin => texts::access::PIN,
            Self::Password => texts::access::PASSWORD,
            Self::Pattern => texts::access::PATTERN,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Prompt {
    Start,
    Current,
    New,
    Invalid,
    Repeat,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Access {
    pub prompt: Prompt,
    pub keys: Keys,
    pub checking: bool,
}

impl Access {
    /// Allow one extra character to reject, rather than silently
    /// truncate, an answer longer than the limit.
    pub fn capacity(self) -> usize {
        if self.keys == Keys::Letters { 33 } else { 17 }
    }

    pub fn at_start(self) -> bool {
        self.prompt == Prompt::Start
    }

    /// Only credential input and the two restarts are available at startup.
    pub(super) fn allows(self, action: Action) -> bool {
        if self.checking {
            return false;
        }
        match action {
            Action::RebootTo(Target::System | Target::Recovery) => self.at_start(),
            Action::Back | Action::LeaveAccess => !self.at_start(),
            Action::Type(_) | Action::Pattern => true,
            _ => false,
        }
    }

    pub fn note(self) -> Text {
        use texts::access::*;
        match self.prompt {
            Prompt::Start => UNLOCK,
            Prompt::Current => CURRENT,
            Prompt::New | Prompt::Invalid => match self.keys {
                Keys::Digits => NEW_PIN,
                Keys::Letters => NEW_PASSWORD,
                Keys::Pattern => NEW_PATTERN,
            },
            Prompt::Repeat => REPEAT,
        }
    }
}

/// The runtime can log effects without printing an answer.
#[derive(Clone, PartialEq)]
pub struct Answer(pub Zeroizing<String>);

impl std::fmt::Debug for Answer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Answer(..)")
    }
}

impl App {
    /// Use a fresh page stack, including on tablets. There is no home
    /// page behind this control, nor any previous user's lock.
    pub fn access(w: u32, h: u32, density: f32, prompt: Prompt, keys: Keys) -> Self {
        // Leave room for the keypad on short landscape panels too.
        let density = density.min(h as f32 / 680.0).min(w as f32 / 360.0);
        let mut app = Self::new(Screen::Decrypt, w, h, density);
        let access = Access { prompt, keys, checking: false };
        app.state.access = Some(access);
        app.state.code = String::with_capacity(access.capacity());
        app.state.pattern = Vec::with_capacity(9);
        app
    }

    pub fn clear_answer(&mut self) {
        self.state.code.zeroize();
        self.state.pattern.zeroize();
        self.refresh();
    }

    pub fn set_access_method(&mut self, method: Option<AccessMethod>) {
        self.state.access_method = method;
        self.refresh();
    }

    pub fn access_saved(&mut self, method: AccessMethod, now: u64) {
        self.stir(now);
        self.came(Missing::AccessAttempts);
        self.set_access_method(Some(method));
        self.say(self.state.lang.pick(texts::common::DONE), now);
    }

    pub fn access_reboot_blocked(&mut self, now: u64) {
        self.say(self.state.lang.pick(texts::access::REBOOT_BLOCKED), now);
    }

    pub fn access_reboot_failed(&mut self, now: u64) {
        self.say(self.state.lang.pick(texts::common::UNEXPECTED), now);
    }

    pub fn access_busy(&mut self, now: u64) {
        self.say(self.state.lang.pick(texts::access::BUSY), now);
    }

    pub fn access_failed(&mut self, now: u64) {
        self.say(self.state.lang.pick(texts::access::FAILED), now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::*;

    #[test]
    fn protection_is_optional_and_survives_screen_sleep_without_a_new_prompt() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Settings, W, H, PPD);
        let hits = &app.whole_frame(&f, &i).hits;
        let entry = Action::Open(Screen::RecoveryLock);
        assert_eq!(hits.iter().filter(|hit| hit.action == entry).count(), 1);
        assert!(!hits.iter().any(|hit| matches!(hit.action, Action::ChangeAccess(_))));
        assert!(app.act(entry, 0).is_empty());
        assert_eq!(app.screen(), Screen::RecoveryLock);
        assert_eq!(app.state.access_method, Some(AccessMethod::Off));
        let choices: Vec<_> = app.frame(&f, &i).hits.iter().map(|hit| hit.action).collect();
        assert_eq!(choices, AccessMethod::ALL.map(Action::ChangeAccess));
        assert!(tap(&mut app, &f, &i, choices[0]).is_empty());
        assert_eq!(tap(&mut app, &f, &i, choices[2]), [Effect::ChangeAccess(AccessMethod::Password)]);
        assert_eq!(app.state.access_method, Some(AccessMethod::Off), "nothing has been saved yet");
        app.started_without(Missing::AccessAttempts);
        app.access_saved(AccessMethod::Password, 0);
        assert!(!app.state.missing.contains(&Missing::AccessAttempts));
        app.sleep(1);
        app.wake(2);
        assert_eq!(app.screen(), Screen::RecoveryLock);
        assert!(app.state.access.is_none());
        assert_eq!(app.act(choices[0], 1000), [Effect::ChangeAccess(AccessMethod::Off)]);
        assert_eq!(app.state.access_method, Some(AccessMethod::Password));
        app.access_saved(AccessMethod::Off, 1001);
        app.key(Key::Back, 1002);
        assert_eq!(app.screen(), Screen::Settings);
        assert_eq!(app.state.access_method, Some(AccessMethod::Off));
    }

    #[test]
    fn a_remade_partition_can_clear_or_replace_the_method_without_reporting_a_save() {
        let mut app = App::new(Screen::RecoveryLock, W, H, PPD);
        app.access_saved(AccessMethod::Pin, 0);
        for method in [None, Some(AccessMethod::Password), Some(AccessMethod::Off)] {
            app.set_access_method(method);
            assert_eq!(app.state.access_method, method);
            let effects = app.act(Action::ChangeAccess(AccessMethod::Off), 1);
            assert_eq!(effects.is_empty(), method == Some(AccessMethod::Off));
        }
    }

    #[test]
    fn the_password_keyboard_types_letters_numbers_spaces_and_symbols() {
        let (f, i) = (fonts(), info());
        let mut app = App::access(W, H, PPD, Prompt::New, Keys::Letters);
        for cap in [
            Cap::Shift, Cap::Char('a'), Cap::Char('b'), Cap::Space, Cap::Show(Layer::Digits),
            Cap::Char('1'), Cap::Char('2'), Cap::Show(Layer::Symbols), Cap::Char('#'),
        ] {
            tap(&mut app, &f, &i, Action::Type(cap));
        }
        let effects = tap(&mut app, &f, &i, Action::Type(Cap::Enter));
        assert!(matches!(&effects[..], [Effect::Answer(a)] if a.0.as_str() == "Ab 12#"));
        assert!(app.state.code.is_empty());
    }

    #[test]
    fn the_hardware_keys_can_enter_a_mixed_password() {
        let (f, i) = (fonts(), info());
        let mut app = App::access(W, H, PPD, Prompt::Start, Keys::Letters);
        app.touchscreen_missing();
        let mut effects = Vec::new();
        for cap in [
            Cap::Char('a'), Cap::Char('b'), Cap::Show(Layer::Digits), Cap::Char('1'),
            Cap::Char('2'), Cap::Char('3'), Cap::Char('4'), Cap::Enter,
        ] {
            app.frame(&f, &i);
            light_on(&mut app, &f, &i, Stop::Hit(Action::Type(cap)));
            effects.extend(press(&mut app, Key::Power, 0));
        }
        assert!(matches!(&effects[..], [Effect::Answer(a)] if a.0.as_str() == "ab1234"));
    }

    #[test]
    fn startup_has_no_skip_sidebar_data_or_screenshot() {
        let (f, i) = (fonts(), info());
        for (w, h) in [(W, H), (2560, 1600)] {
            let mut app = App::access(w, h, 2.0, Prompt::Start, Keys::Digits);
            assert!(app.arrive().is_empty());
            assert!(!app.split_active());
            assert!(app.frame(&f, &i).hits.iter().all(|hit| matches!(hit.action, Action::Type(_) | Action::RebootTo(Target::System | Target::Recovery))));
            for action in [
                Action::Skip, Action::OpenData, Action::Back, Action::Open(Screen::Home), Action::LeaveAccess,
                Action::RebootTo(Target::PowerOff), Action::RebootTo(Target::Bootloader), Action::RebootTo(Target::Fastboot), Action::RebootTo(Target::Edl),
            ] {
                assert!(app.act(action, 0).is_empty());
            }
            app.key(Key::Power, 1);
            assert!(app.key(Key::VolumeDown, 2).is_empty());
            assert_eq!(app.screen(), Screen::Decrypt);
            assert_eq!(app.state.data, Data::Closed);
        }
    }

    #[test]
    fn only_one_redacted_answer_is_sent_and_sleep_clears_partial_input() {
        let (f, i) = (fonts(), info());
        let mut app = App::access(W, H, PPD, Prompt::Start, Keys::Digits);
        tap(&mut app, &f, &i, Action::Type(Cap::Char('8')));
        app.sleep(1);
        assert!(app.state.code.is_empty());
        app.wake(2);
        for ch in "0123".chars() {
            tap_at(&mut app, &f, &i, Action::Type(Cap::Char(ch)), 1000);
        }
        let effects = tap_at(&mut app, &f, &i, Action::Type(Cap::Enter), 1000);
        assert!(!format!("{effects:?}").contains("0123"));
        assert!(matches!(&effects[..], [Effect::Answer(a)] if a.0.as_str() == "0123"));
        assert!(app.act(Action::Type(Cap::Enter), 1001).is_empty());
        assert!(app.state.code.is_empty());
        assert_eq!(app.state.data, Data::Closed);
    }

    #[test]
    fn the_grid_leaves_room_for_cancel_and_observes_the_delay() {
        let (f, i) = (fonts(), info());
        let mut app = App::access(720, 1280, PPD, Prompt::Current, Keys::Pattern);
        app.held_off(30000, 0);
        assert!(app.frame(&f, &i).pattern.is_none());
        app.tick(30000);
        assert!(app.frame(&f, &i).pattern.is_some());
        assert_eq!(tap_at(&mut app, &f, &i, Action::LeaveAccess, 30001), vec![Effect::LeaveAccess]);
    }

    #[test]
    fn a_locked_recovery_offers_both_restarts_even_during_a_wait() {
        let (f, i) = (fonts(), info());
        for keys in [Keys::Digits, Keys::Letters, Keys::Pattern] {
            for target in [Target::System, Target::Recovery] {
                let action = Action::RebootTo(target);
                let mut app = App::access(720, 1280, PPD, Prompt::Start, keys);
                assert_eq!(tap(&mut app, &f, &i, action), [Effect::Reboot(target)]);
                app.held_off(30000, 0);
                assert_eq!(tap(&mut app, &f, &i, action), [Effect::Reboot(target)]);
                for prompt in [Prompt::Current, Prompt::New, Prompt::Repeat] {
                    let mut settings = App::access(W, H, PPD, prompt, keys);
                    assert!(settings.act(action, 0).is_empty());
                }
            }
        }
    }

    #[test]
    fn startup_never_offers_a_lock_change_even_during_a_wait() {
        let (f, i) = (fonts(), info());
        for keys in [Keys::Digits, Keys::Letters, Keys::Pattern] {
            let mut app = App::access(720, 1280, PPD, Prompt::Start, keys);
            for waiting in [false, true] {
                if waiting {
                    app.held_off(30000, 0);
                }
                let frame = app.frame(&f, &i);
                assert!(!frame.back);
                for hit in &frame.hits {
                    match hit.action {
                        Action::RebootTo(Target::System | Target::Recovery) => {}
                        Action::Type(_) | Action::Pattern if !waiting => {}
                        other => panic!("unexpected startup control: {other:?}"),
                    }
                }
                for method in AccessMethod::ALL {
                    assert!(app.act(Action::ChangeAccess(method), 0).is_empty());
                }
                assert!(app.confirmed(Confirm::FactoryReset, 0).is_empty());
                assert_eq!(app.state.access.unwrap().prompt, Prompt::Start);
            }
            let mut settings = App::access(W, H, PPD, Prompt::Current, keys);
            assert!(settings.frame(&f, &i).back);
        }
    }

    #[test]
    fn the_lock_bar_shows_the_current_slot_and_battery_when_available() {
        let mut i = info();
        let app = App::access(W, H, PPD, Prompt::Start, Keys::Digits);
        i.slot = None;
        i.battery = None;
        assert_eq!((app.bar("", &i).slot, app.bar("", &i).battery), (None, None));
        for slot in [Slot::A, Slot::B] {
            i.slot = Some(slot);
            i.battery = Some(battery_at(73, skyward_info::Charge::Charging));
            let bar = app.bar("", &i);
            assert_eq!((bar.slot, bar.battery), (Some(slot.letter()), Some((73, Some(Bolt::Charging)))));
        }
    }
}
