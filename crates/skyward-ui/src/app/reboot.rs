//! The reboot page and the fastboot page: where the phone leaves for, and
//! how fastboot stands.

use super::*;

/// Where the reboot page sends the device, in the order it lists them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    System,
    Recovery,
    Fastboot,
    Bootloader,
    Edl,
    PowerOff,
}

pub const TARGETS: [Target; 6] = [Target::System, Target::Recovery, Target::Fastboot, Target::Bootloader, Target::Edl, Target::PowerOff];

/// The control the reboot page asks for a restart to `target` with.
/// Emergency download has its own: nothing shows on the screen there, and
/// the phone stays in it until it is forced to restart.
pub fn reboot_confirm(target: Target) -> Confirm {
    match target {
        Target::Edl => Confirm::Edl,
        Target::System | Target::Recovery | Target::Fastboot | Target::Bootloader | Target::PowerOff => Confirm::Reboot,
    }
}

/// Where the fastboot page goes, in the order it lists them: the volume
/// keys move between them and the power key takes one.
pub const FASTBOOT_CHOICES: [(Text, Action); 4] = [
    (texts::installed::REBOOT_TO_SYSTEM, Action::RebootTo(Target::System)),
    (texts::afterwards::ENTER_RECOVERY, Action::EnterRecovery),
    (texts::fastboot::REBOOT_TO_BOOTLOADER, Action::RebootTo(Target::Bootloader)),
    (texts::reboot::target::POWER_OFF, Action::RebootTo(Target::PowerOff)),
];

/// How far a computer has the USB port.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UsbLink {
    /// No cable, or nothing answering at its other end.
    Unplugged,
    /// Plugged in, with the computer still setting the port up.
    Connecting,
    /// Set up by the computer, which can send commands.
    Connected,
}

/// Fastboot as its page shows it: whether the phone's fastbootd runs and
/// how far a computer has the port, as the runtime last read them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fastboot {
    pub running: bool,
    pub link: UsbLink,
}

impl App {
    /// The runtime read whether fastbootd runs and how far a computer has
    /// the port: keep it and show it if it changed.
    pub fn set_fastboot(&mut self, running: bool, link: UsbLink) {
        let now = Fastboot { running, link };
        if self.state.fastboot != now {
            self.state.fastboot = now;
            self.refresh();
        }
    }

    /// Fastboot has stopped and the recovery is up: its pages start again
    /// from the home page, which nothing can go back from to fastboot.
    pub fn enter_recovery(&mut self) {
        self.go_home();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_samsung_phone_offers_download_mode_for_the_bootloader_and_no_edl() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Reboot, &f, &i);
        let drawn = |app: &mut App| {
            crate::canvas::watch_texts();
            app.frame(&f, &i);
            crate::canvas::take_watched().drawn.into_iter().map(|d| d.text).collect::<Vec<String>>()
        };
        let titles = drawn(&mut app);
        assert!(["Bootloader", "EDL"].iter().all(|t| titles.iter().any(|d| d == t)) && !titles.iter().any(|t| t == "Download"), "elsewhere, as before: {titles:?}");
        app.state.download_mode = true;
        app.refresh();
        let titles = drawn(&mut app);
        assert!(titles.iter().any(|t| t == "Download"), "{titles:?}");
        assert!(!titles.iter().any(|t| t == "Bootloader" || t == "EDL"), "{titles:?}");
        let bootloader = TARGETS.iter().position(|t| *t == Target::Bootloader).unwrap();
        tap(&mut app, &f, &i, Action::RebootTarget(bootloader));
        assert_eq!(app.state.reboot, bootloader, "the place it has in TARGETS, as elsewhere");
    }
    use crate::app::testing::*;

    #[test]
    fn swiping_the_knob_reboots_to_the_chosen_target() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Reboot, W, H, PPD);
        tap(&mut app, &f, &i, Action::RebootTarget(3));
        let track = app.frame(&f, &i).hits.iter().find(|h| h.action == Action::Confirm(Confirm::Reboot)).unwrap().rect;
        let y = track.centre().1;
        app.touch(Touch::Down(0, track.x + track.h / 2.0, y), &f, 0);
        app.touch(Touch::Move(0, track.x + track.w / 2.0, y), &f, 0);
        app.touch(Touch::Move(0, track.x + track.w, y), &f, 0);
        let fx = app.touch(Touch::Up(0), &f, 0);
        assert_eq!(fx, vec![Effect::Reboot(Target::Bootloader)]);
        assert_eq!(app.state.confirm, 0.0, "the knob springs back");
    }

    #[test]
    fn letting_go_halfway_does_not_reboot() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Reboot, W, H, PPD);
        let track = app.frame(&f, &i).hits.iter().find(|h| h.action == Action::Confirm(Confirm::Reboot)).unwrap().rect;
        let y = track.centre().1;
        app.touch(Touch::Down(0, track.x + track.h / 2.0, y), &f, 0);
        app.touch(Touch::Move(0, track.x + track.w / 2.0, y), &f, 0);
        assert!(app.touch(Touch::Up(0), &f, 0).is_empty());
    }

    #[test]
    fn fastboot_is_chosen_and_restarted_to_like_any_target() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Reboot, W, H, PPD);
        let fastboot = TARGETS.iter().position(|t| *t == Target::Fastboot).unwrap();
        tap(&mut app, &f, &i, Action::RebootTarget(fastboot));
        assert_eq!(app.state.reboot, fastboot);
        assert_eq!(swipe(&mut app, &f, &i, Confirm::Reboot), vec![Effect::Reboot(Target::Fastboot)]);
    }

    /// Where [`TARGETS`] lists emergency download.
    fn edl() -> usize {
        TARGETS.iter().position(|t| *t == Target::Edl).unwrap()
    }

    /// The swipe-to-confirm controls on the reboot page, with where each
    /// sits.
    fn controls(app: &mut App, f: &Fonts, i: &DeviceInfo) -> Vec<(Confirm, Rect)> {
        let hits = &app.frame(f, i).hits;
        hits.iter()
            .filter_map(|h| match h.action {
                Action::Confirm(which) => Some((which, h.rect)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn emergency_download_says_what_it_does_above_a_control_of_its_own() {
        use crate::texts::reboot::edl as said;
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Reboot, W, H, PPD);
        let l = app.state.lang;
        let before = controls(&mut app, &f, &i);
        assert_eq!(before.iter().map(|c| c.0).collect::<Vec<_>>(), [Confirm::Reboot]);
        crate::canvas::watch_texts();
        assert!(tap(&mut app, &f, &i, Action::RebootTarget(edl())).is_empty(), "choosing it restarts nothing");
        let after = controls(&mut app, &f, &i);
        assert_eq!(after.iter().map(|c| c.0).collect::<Vec<_>>(), [Confirm::Edl], "the ordinary control is gone");
        let track = after[0].1;
        let drawn = crate::canvas::take_watched().drawn;
        // Each point is drawn a line at a time, so it is known by the words
        // its first line starts with.
        let heading = l.pick(said::ONCE_THERE);
        let starts = [said::SCREEN, said::COMPUTER, said::LEAVE].map(|text| l.pick(text).chars().take(4).collect::<String>());
        let above = |words: &str| drawn.iter().any(|d| d.text.starts_with(words) && d.bottom < track.y);
        assert!(above(heading), "the heading stands above the control");
        for words in &starts {
            assert!(above(words), "{words} stands above the control");
        }
        assert!(track.y > before[0].1.y, "which sits lower than the ordinary one did");
        let (ordinary, plain) = pages::confirm_label(Confirm::Reboot, &app.state);
        let (own, danger) = pages::confirm_label(Confirm::Edl, &app.state);
        assert!(danger && !plain, "it is drawn as the controls that cannot be undone are");
        assert_ne!(own, ordinary, "and says where it goes");
        assert_eq!(own, l.pick(crate::texts::confirm::ENTER_EDL));
    }

    #[test]
    fn its_own_control_restarts_to_emergency_download() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Reboot, W, H, PPD);
        tap(&mut app, &f, &i, Action::RebootTarget(edl()));
        assert_eq!(swipe(&mut app, &f, &i, Confirm::Edl), vec![Effect::Reboot(Target::Edl)]);
        assert_eq!(app.state.confirm, 0.0, "the knob springs back");
    }

    #[test]
    fn every_other_target_keeps_the_ordinary_control() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Reboot, W, H, PPD);
        let ordinary = controls(&mut app, &f, &i);
        tap(&mut app, &f, &i, Action::RebootTarget(edl()));
        for (k, &target) in TARGETS.iter().enumerate().filter(|(_, t)| **t != Target::Edl) {
            tap(&mut app, &f, &i, Action::RebootTarget(k));
            assert_eq!(controls(&mut app, &f, &i), ordinary, "{target:?} leaves the page as it was before emergency download was chosen");
            assert_eq!(swipe(&mut app, &f, &i, Confirm::Reboot), vec![Effect::Reboot(target)]);
        }
    }

    #[test]
    fn the_keys_reach_emergency_download_through_its_own_control() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Reboot, W, H, PPD);
        app.frame(&f, &i);
        light_on(&mut app, &f, &i, Stop::Hit(Action::RebootTarget(edl())));
        assert!(press(&mut app, Key::Power, 0).is_empty(), "the power key chooses it, and restarts nothing");
        assert_eq!(app.state.reboot, edl());
        light_on(&mut app, &f, &i, Stop::Hit(Action::Confirm(Confirm::Edl)));
        assert!(press(&mut app, Key::Power, 1000).is_empty(), "a short press on the control restarts nothing");
        app.key(Key::Power, 3000);
        app.tick(3000 + SLIDE_MS * 2);
        assert_eq!(app.key_up(Key::Power, 3000 + SLIDE_MS * 2), vec![Effect::Reboot(Target::Edl)], "held to the end, it confirms");
    }

    #[test]
    fn a_knob_slid_while_the_choice_moves_to_or_from_emergency_download_restarts_nothing() {
        let (f, i) = (fonts(), info());
        for (from, to, which) in [(0, edl(), Confirm::Reboot), (edl(), 0, Confirm::Edl)] {
            let mut app = App::new(Screen::Reboot, W, H, PPD);
            tap(&mut app, &f, &i, Action::RebootTarget(from));
            let track = controls(&mut app, &f, &i)[0].1;
            let y = track.centre().1 - app.top().1;
            app.touch(Touch::Down(0, track.x + track.h / 2.0, y), &f, 0);
            app.touch(Touch::Move(0, track.x + track.w, y), &f, 0);
            assert_eq!(app.state.confirm, 1.0, "the knob of {which:?} is at its end");
            app.act(Action::RebootTarget(to), 0);
            assert!(app.touch(Touch::Up(0), &f, 0).is_empty(), "{which:?} let go with {:?} chosen", TARGETS[to]);
        }
    }

    #[test]
    fn the_page_eases_on_to_show_the_control_of_emergency_download_in_every_language() {
        let (f, i) = (fonts(), DeviceInfo { slot: Some(skyward_vab::Slot::A), ..info() });
        for l in Lang::ALL {
            let mut app = App::new(Screen::Reboot, W, H, PPD);
            app.state.lang = l;
            tap(&mut app, &f, &i, Action::RebootTarget(edl()));
            let track = controls(&mut app, &f, &i)[0].1;
            assert!(track.y + track.h > H as f32, "{l:?}: under the choices and the slot, the screen cannot hold the control");
            assert_eq!(app.top().1, 0.0, "{l:?}: the page starts from where it was");
            app.tick(60);
            let under_way = app.top().1;
            assert!(under_way > 0.0, "{l:?}: and moves on");
            app.tick(5000);
            let scroll = app.top().1;
            assert!(scroll > under_way, "{l:?}: it has gone on from {under_way} to {scroll}");
            assert!(track.y + track.h - scroll < H as f32, "{l:?}: the control shows whole, ending at {}", track.y + track.h - scroll);
            assert!(track.y - scroll > H as f32 / 2.0, "{l:?}: under what is said of emergency download");
            assert_eq!(swipe(&mut app, &f, &i, Confirm::Edl), vec![Effect::Reboot(Target::Edl)], "{l:?}");
        }
    }

    #[test]
    fn a_page_that_holds_the_control_of_emergency_download_stays_where_it_is() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Reboot, W, H, PPD);
        tap(&mut app, &f, &i, Action::RebootTarget(edl()));
        let track = controls(&mut app, &f, &i)[0].1;
        assert!(track.y + track.h < H as f32, "with no slots to tell of, the screen holds it");
        app.tick(5000);
        assert_eq!(app.top().1, 0.0);
    }

    #[test]
    fn the_fastboot_page_is_worked_with_the_keys() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Fastboot, W, H, PPD);
        let choice = |k: usize| Some(Stop::Hit(FASTBOOT_CHOICES[k].1));
        assert_eq!(lit(&mut app, &f, &i), choice(0), "the first choice is lit as the page opens");
        assert!(press(&mut app, Key::VolumeDown, 0).is_empty());
        assert_eq!(lit(&mut app, &f, &i), choice(1), "down moves to the next choice");
        assert!(app.key(Key::Power, 0).is_empty(), "power takes it as it comes up");
        assert_eq!(app.key_up(Key::Power, 0), vec![Effect::EnterRecovery]);
        assert!(app.display_on(), "power leaves the panel on here");
        press(&mut app, Key::VolumeUp, 0);
        press(&mut app, Key::VolumeUp, 0);
        assert_eq!(lit(&mut app, &f, &i), choice(FASTBOOT_CHOICES.len() - 1), "up from the first goes round to the last");
        assert_eq!(press(&mut app, Key::Power, 0), vec![Effect::Reboot(Target::PowerOff)]);
        assert_eq!(tap(&mut app, &f, &i, Action::RebootTo(Target::Bootloader)), vec![Effect::Reboot(Target::Bootloader)], "a touch takes a choice too");
        assert!(press(&mut app, Key::Back, 0).is_empty());
        assert_eq!(app.screen(), Screen::Fastboot, "there is nothing to go back to");
    }

    #[test]
    fn the_recovery_comes_up_from_fastboot_at_the_home_page() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Fastboot, W, H, PPD);
        app.frame(&f, &i);
        app.enter_recovery();
        assert_eq!(app.screen(), Screen::Home);
        app.key(Key::Back, 0);
        assert_eq!(app.screen(), Screen::Home, "fastboot is not behind it");
        assert_eq!(lit(&mut app, &f, &i), Some(Stop::Hit(Action::Open(Screen::Search))), "the keys go on working the pages");
        app.touch(Touch::Down(0, W as f32 / 2.0, 200.0), &f, 0);
        app.touch(Touch::Up(0), &f, 0);
        assert_eq!(press(&mut app, Key::Power, 0), vec![Effect::Ticks]);
        assert!(!app.display_on(), "with the light put out, power turns the panel off");
    }
}
