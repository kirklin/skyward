//! Going from page to page: one opened over another, gone back from, and
//! what each asks of the runtime as it opens.

use super::*;

/// What going back is told while work that can be stopped goes on.
const WAIT_OR_STOP: Text = texts::toast::back::WAIT_OR_STOP;

impl App {
    /// Open `screen` over the page shown, sliding in over it.
    pub(super) fn open(&mut self, screen: Screen) {
        if self.split_active() {
            self.split.as_mut().expect("split active").key_pane = Pane::Detail;
        }
        self.leave(false);
        self.push(screen);
    }

    pub(super) fn push(&mut self, screen: Screen) {
        self.stack.push((screen, 0.0, Focus::Unset));
        self.settle_page();
        self.refresh();
    }

    /// Snapshot the page as it last showed into a [`Turn`] ready to slide.
    pub(super) fn snapshot_turn(&mut self, back: bool) -> Option<Turn> {
        let view = self.shown.take()?;
        let w = self.pane_w();
        let mut left = self.backdrop.take().filter(|c| c.w == w && c.h == self.h).unwrap_or_else(|| Canvas::new(w, self.h));
        // The `<` comes up with the finger, before its page goes.
        let view = View { pressing: None, ..view };
        let t = self.theme();
        self.paint_page(&mut left, &t, None, &view);
        // A page left within the first frames of sliding in, before it was
        // drawn across, shows its colour where it was not drawn yet.
        if let Some(fr) = self.frame.as_ref().filter(|_| self.cols < w) {
            left.fill_rect(self.cols as f32, 0.0, (w - self.cols) as f32, self.h as f32, fr.bg);
        }
        Some(Turn { back, left, spring: None })
    }

    /// The page shown gives way to another, opened over it or, `back`, gone
    /// back to under it: draw it as it last showed, to slide away. Changes
    /// made before the slide's first frame keep the page that showed; a
    /// page rendered anew since it last showed gives way at once.
    pub(super) fn leave(&mut self, back: bool) {
        if let Some(turn) = self.turn.as_mut().filter(|t| t.spring.is_none()) {
            turn.back = back;
            return;
        }
        self.end_turn();
        let Some(turn) = self.snapshot_turn(back) else { return };
        self.turn = Some(turn);
        self.dirty = true;
    }

    /// Set the home page's search bar moving up to the search page's field,
    /// or back down, before the page changes: from where a move not yet
    /// done has it, at the speed it has.
    pub(super) fn start_morph(&mut self, into: bool, now: u64) {
        let (q, speed, title, cancel) = match self.morph.take() {
            Some(m) => {
                let (q, _) = m.at(now);
                let speed = (q - m.at(now.saturating_sub(8)).0) / 0.008;
                (q, speed, m.title, m.cancel)
            }
            None => (if into { 0.0 } else { 1.0 }, 0.0, None, None),
        };
        let target = if into { 1.0 } else { 0.0 };
        // The home page is the page shown, or the one under the search.
        let home = self.stack.len() - if into { 1 } else { 2 };
        // On the way down the keyboard goes with the search page's frame.
        let keyboard = if into { None } else { self.frame.as_ref().map(|fr| keyboard_strip(&self.theme(), fr)) };
        self.morph = Some(Morph {
            into,
            spring: Spring::new(now, (q - target) * 1000.0, speed * 1000.0, MORPH_PERIOD),
            start: now,
            scroll: self.stack[home].1,
            keyboard,
            body: None,
            title,
            cancel,
        });
        self.dirty = true;
    }

    /// Go back a page. Leaving the installing page stops what can be
    /// stopped; while a package is being read or written, the page stays.
    /// In the file manager, back climbs a folder until it reaches the root,
    /// and in a place, until it reaches the place's top.
    pub(super) fn back(&mut self, now: u64) -> Vec<Effect> {
        let mut fx = Vec::new();
        if self.split_active() && self.stack.len() <= 2 {
            if self.screen() == Screen::Search {
                let prev = self.split.as_mut().and_then(|sp| sp.before_search.take()).unwrap_or(Screen::About);
                *self.top_mut() = (prev, 0.0, Focus::Unset);
                if let Some(sp) = &mut self.split {
                    sp.key_pane = Pane::Sidebar;
                }
                self.settle_page();
                self.refresh();
                fx.extend(self.arrive_at(prev));
            } else if self.keys && self.focus_pane() == Pane::Detail {
                self.split.as_mut().expect("split active").key_pane = Pane::Sidebar;
                self.dirty = true;
            }
            return fx;
        }
        if self.stack.len() <= 1 {
            return fx;
        }
        let morph = !self.split_active() && self.screen() == Screen::Search && self.stack[self.stack.len() - 2].0 == Screen::Home;
        if morph {
            self.start_morph(false, now);
        }
        let left = self.screen();
        if !self.try_leave(left, true, now, &mut fx) {
            return fx;
        }
        if !morph {
            self.leave(true);
        }
        self.stack.pop();
        self.state.confirm = 0.0;
        self.settle_page();
        self.refresh();
        // Coming back to the list of backups looks for them again: one may
        // have been made, deleted or opened up to be read since. So does
        // coming back to the partitions after work on one, which may have
        // changed what it holds. And so does coming back to a wipe page,
        // from the decrypt page above all, which opens what is measured
        // and the backups; the reset page has already looked for both.
        match self.screen() {
            Screen::Restore => fx.push(self.find_backups()),
            s @ (Screen::Wipe | Screen::FactoryReset) if left != Screen::FactoryReset => fx.extend(self.arrive_at(s)),
            Screen::Filesystem | Screen::Filesystems if left == Screen::PartWork => fx.push(Effect::ReadFilesystems),
            // What was typed at the shell, or an install script did, may
            // have changed the folder.
            s @ (Screen::Files | Screen::Choose(_)) if matches!(left, Screen::Terminal | Screen::Installing) => fx.extend(self.arrive_at(s)),
            _ => {}
        }
        fx
    }

    /// Check whether `screen` can be left and clear its transient state.
    /// When `climb` is true, in-page sub-navigation (`Files`, `Choose`,
    /// `WlanAdd`) steps up one level instead of leaving; returns `false` when
    /// leaving is blocked or handled in place.
    pub(super) fn try_leave(&mut self, screen: Screen, climb: bool, now: u64, fx: &mut Vec<Effect>) -> bool {
        let l = self.state.lang;
        match screen {
            Screen::Mount => self.state.mount_failure = None,
            // A slot picked and not switched to is put down.
            Screen::Slot => self.state.next_slot = None,
            // So is a system; the page stays while the boot partitions are
            // being written, which nothing may cut short.
            Screen::Systems => {
                if self.state.systems_work.is_some() {
                    self.say(l.pick(texts::toast::back::WRITING), now);
                    return false;
                }
                self.state.system_pick = None;
                self.state.asking_delete = false;
            }
            Screen::Files => {
                // A list open over the folder closes first; then entries
                // being ticked are let go, and the folder stays.
                if climb && self.state.folder_menu {
                    self.close_menu();
                    return false;
                }
                if climb && self.state.ticked.is_some() {
                    self.set_ticking(false);
                    return false;
                }
                if climb && let Some(up) = self.state.files.up() {
                    fx.push(Effect::ReadDir(up));
                    return false;
                }
                // Leaving the file manager puts picked entries down.
                self.state.clip = None;
                self.state.ticked = None;
                self.state.folder_menu = false;
            }
            Screen::Choose(place) => {
                if climb && self.state.folder_menu {
                    self.close_menu();
                    return false;
                }
                self.state.folder_menu = false;
                if climb && let Some(up) = self.state.folder(Screen::Choose(place)).up() {
                    fx.push(Effect::ReadPlace(place, up));
                    return false;
                }
            }
            Screen::FileInfo => {
                self.state.file = None;
                self.state.asking_delete = false;
            }
            // Going back from the editor first closes what is open over
            // its text, one thing at a time: the list under its round
            // button, the bar over the keyboard, then the keyboard. A file
            // with changes not saved is left only from the page that asks
            // what to do with them, which opens over the editor.
            Screen::Editor => {
                let ed = self.state.editor.as_ref().expect("the editor page shows a file");
                let (menu, bar, keys, changed) = (ed.menu, ed.bar.is_some(), ed.keys, ed.changed());
                if climb && menu {
                    self.close_menu();
                    return false;
                }
                if climb && bar {
                    self.edit_part(EditPart::Do(EditAct::CloseBar), now);
                    return false;
                }
                if climb && keys {
                    self.edit_part(EditPart::Key(EditKey::HideKeys), now);
                    return false;
                }
                if changed {
                    if self.screen() != Screen::Unsaved {
                        self.close_menu();
                        self.open(Screen::Unsaved);
                    }
                    return false;
                }
                self.put_text_away();
            }
            // A list open over the page closes first.
            Screen::TextDetails => {
                if self.state.text_choice.take().is_some() && climb {
                    self.refresh();
                    return false;
                }
            }
            // Going back from the terminal first closes the list under its
            // round button, then lets go of what is selected.
            Screen::Terminal => {
                if climb && self.menu_open() {
                    self.close_menu();
                    return false;
                }
                if climb && self.let_term_go() {
                    return false;
                }
                self.close_menu();
            }
            // Turning the choice down leaves the entry picked, for another
            // folder.
            Screen::Clash => self.state.clash = None,
            Screen::WlanPassword => {
                self.state.joining = None;
                self.state.password.clear();
            }
            Screen::WlanNetwork => self.state.details = None,
            // A list open over the page closes first.
            Screen::WlanAdd => {
                if climb && let Some(a) = self.state.adding.as_mut().filter(|a| a.choosing) {
                    a.choosing = false;
                    self.refresh();
                    return false;
                }
                self.state.adding = None;
                self.state.password.clear();
            }
            Screen::FileJob => {
                if self.state.job.as_ref().is_some_and(|j| j.outcome.is_none()) {
                    self.say(l.pick(WAIT_OR_STOP), now);
                    return false;
                }
                self.state.job = None;
            }
            Screen::Relabel => {
                if self.state.relabel.as_ref().is_some_and(|j| j.outcome.is_none()) {
                    self.say(l.pick(WAIT_OR_STOP), now);
                    return false;
                }
                self.state.relabel = None;
            }
            // Work on a partition cannot be stopped halfway. Done, the
            // partition may hold another filesystem, and what is to be done
            // to it is chosen afresh.
            Screen::PartWork => {
                if self.state.part_work.as_ref().is_some_and(|w| w.outcome.is_none()) {
                    self.say(l.pick(texts::toast::back::WAIT), now);
                    return false;
                }
                self.state.part_work = None;
                self.state.fs_action = FsAction::Repair;
            }
            Screen::RestoreBackup => {
                self.state.restore = None;
                self.state.asking_delete = false;
            }
            // What was typed and not done with is given up.
            Screen::BackupName => self.state.naming = None,
            // The page stays while Skyward is updated: once downloaded, the
            // build is written at once, which nothing may cut short.
            Screen::SkywardUpdate => match self.state.skyward_job.as_ref().filter(|j| j.outcome.is_none()).map(|j| j.stage) {
                Some(Some(SkywardStage::Write { .. })) => {
                    self.say(l.pick(texts::toast::back::WRITING), now);
                    return false;
                }
                Some(_) => {
                    self.say(l.pick(WAIT_OR_STOP), now);
                    return false;
                }
                None => {}
            },
            // A restore that has begun writing cannot be stopped.
            Screen::BackupJob => {
                let job = self.state.backup_job.as_ref().expect("the backup page shows work");
                if job.outcome.is_none() {
                    let writing = job.restore && job.at.is_some_and(|a| !a.checking);
                    let said = if writing { texts::toast::back::RESTORING } else { WAIT_OR_STOP };
                    self.say(l.pick(said), now);
                    return false;
                }
                self.state.backup_job = None;
            }
            _ => {}
        }
        if screen == Screen::Installing {
            match self.state.install {
                // Checking a signature only reads the package, and stops
                // when the page is left.
                Install::Checking { stage: Some(Stage::Signature { .. }), .. } => {
                    self.state.install = Install::Ending;
                    fx.push(Effect::Cancel);
                }
                Install::Checking { .. } => {
                    self.say(l.pick(texts::toast::back::READING), now);
                    return false;
                }
                Install::Updating { .. } | Install::Scripting { .. } => {
                    self.say(l.pick(texts::toast::back::INSTALLING), now);
                    return false;
                }
                Install::Flashing { .. } => {
                    self.say(l.pick(texts::toast::back::FLASHING), now);
                    return false;
                }
                Install::Systeming { .. } => {
                    self.say(l.pick(texts::toast::back::INSTALLING), now);
                    return false;
                }
                Install::Opening => {
                    self.say(l.pick(DATA_OPENING), now);
                    return false;
                }
                Install::Wiping => {
                    self.say(l.pick(texts::toast::back::WIPING), now);
                    return false;
                }
                Install::Starting
                | Install::Locked(_)
                | Install::Waiting
                | Install::Choosing(_)
                | Install::SystemChoosing(_)
                | Install::Confirming { .. }
                | Install::ConfirmingScript => {
                    self.state.install = Install::Ending;
                    fx.push(Effect::Cancel);
                }
                // Rescue waits on for the computer's next command until
                // its page is left.
                Install::Finished { .. } | Install::Wiped(_) if self.state.source == Source::Rescue => {
                    self.state.install = Install::Ending;
                    fx.push(Effect::Cancel);
                }
                Install::Finished { .. } | Install::Wiped(_) => self.state.install = Install::Idle,
                Install::Idle | Install::Ending => {}
            }
        }
        true
    }

    /// What the page shown first asks of the runtime as it shows.
    pub fn arrive(&mut self) -> Vec<Effect> {
        self.arrive_at(self.screen())
    }

    /// What a page asks of the runtime as it opens: what it shows read, or
    /// started. The decrypt page opens the data partition, which is also
    /// how it learns which control a user's screen lock is answered with.
    pub(super) fn arrive_at(&mut self, s: Screen) -> Vec<Effect> {
        match s {
            Screen::Mount => vec![Effect::ReadMounts],
            Screen::Filesystems => vec![Effect::ReadFilesystems],
            Screen::Slot | Screen::Reboot => vec![Effect::ReadSlots],
            Screen::Systems => vec![Effect::ReadSystems],
            Screen::Restore => vec![self.find_backups()],
            // The wipe pages tell what wiping takes of the backups kept in
            // internal storage and of a second system, and how much each
            // part holds.
            Screen::Wipe | Screen::FactoryReset => {
                let systems = self.state.dual_boot.then_some(Effect::ReadSystems);
                let measure = self.measure_wipe();
                std::iter::once(self.find_backups()).chain(systems).chain(std::iter::once(measure)).collect()
            }
            Screen::Logs => vec![Effect::ReadLogSources],
            Screen::Files => vec![Effect::ReadDir(self.state.files.path.clone())],
            Screen::Choose(place) if self.state.place_open(place) => vec![Effect::ReadPlace(place, self.state.folder(s).path.clone())],
            Screen::Search => {
                self.state.search.clear();
                self.state.layer = Layer::Letters;
                Vec::new()
            }
            Screen::Terminal => {
                self.state.layer = Layer::Letters;
                if self.term.is_none() {
                    self.shell_folder = "/".into();
                    vec![Effect::StartShell(self.shell_folder.clone())]
                } else {
                    self.fit_term().into_iter().collect()
                }
            }
            Screen::Decrypt if matches!(self.state.data, Data::Closed | Data::Failed(_)) => self.open_data(),
            // As the stock updater does, the page asks the update server as
            // it opens, once a network is joined and nothing has been heard.
            Screen::Update => {
                let mut fx = vec![Effect::ReadUpdate];
                if self.state.update_server && matches!(self.state.check, Check::Idle | Check::Failed(_)) && self.state.online() {
                    self.state.check = Check::Asking;
                    fx.push(Effect::CheckUpdate);
                }
                fx
            }
            // Skyward's own page asks GitHub the same way.
            Screen::SkywardUpdate if matches!(self.state.skyward_check, SkywardCheck::Idle | SkywardCheck::Failed(_)) && self.state.online() => {
                self.state.skyward_check = SkywardCheck::Asking;
                vec![Effect::CheckSkyward]
            }
            Screen::Wlan if self.state.wlan.as_ref().is_some_and(|w| w.power == Power::On) => vec![Effect::ScanWlan],
            _ => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::*;

    #[test]
    fn rows_open_pages_and_back_returns() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        tap(&mut app, &f, &i, Action::Open(Screen::Settings));
        assert_eq!(app.screen(), Screen::Settings);
        tap_back(&mut app, &f, &i, 0);
        assert_eq!(app.screen(), Screen::Home);
        app.key(Key::Back, 0);
        assert_eq!(app.screen(), Screen::Home, "back on the first page stays there");
    }

    #[test]
    fn the_back_control_stays_put_while_the_page_scrolls() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        tap(&mut app, &f, &i, Action::Open(Screen::Settings));
        app.frame(&f, &i);
        app.touch(Touch::Down(0, 700.0, 2400.0), &f, 0);
        app.touch(Touch::Move(0, 700.0, 2200.0), &f, 0);
        app.touch(Touch::Move(0, 700.0, 2100.0), &f, 0);
        app.touch(Touch::Up(0), &f, 0);
        assert_eq!(app.top().1, 300.0);
        tap_back(&mut app, &f, &i, 0);
        assert_eq!(app.screen(), Screen::Home);
    }

    #[test]
    fn a_page_opened_slides_in_over_the_page_it_opens_from_and_back_off_it() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        let mut c = Canvas::new(W, H);
        app.compose(&mut c, &f, &i, "12:00", 0);
        let home = shot(&c);
        tap_at(&mut app, &f, &i, Action::Open(Screen::Mount), 1000);
        assert_eq!(app.screen(), Screen::Mount);
        assert_eq!(app.deadline(1000), Some(0), "it slides frame by frame");
        // The slide sets off with its first frame, the page opened still
        // past the right edge.
        app.compose(&mut c, &f, &i, "12:00", 1000);
        let first = shot(&c);
        app.compose(&mut c, &f, &i, "12:00", 1050);
        let mid = shot(&c);
        app.compose(&mut c, &f, &i, "12:00", 3000);
        assert!(app.turn.is_none(), "come to rest, the page left is let go");
        assert_ne!(app.deadline(3000), Some(0));
        let mount = shot(&c);
        for y in [H / 3, H / 2, H - 200] {
            check_slide(&first, &mount, &home, y, (W, 0, 256));
            check_slide(&mid, &mount, &home, y, slid(false, 50));
        }
        let (front, _, _) = slid(false, 50);
        assert!((front as f32 / W as f32 - 0.728).abs() < 0.01, "about three quarters of the way in after 50 ms: {front}");

        tap_back(&mut app, &f, &i, 4000);
        assert_eq!(app.screen(), Screen::Home);
        app.compose(&mut c, &f, &i, "12:00", 4000);
        let first = shot(&c);
        app.compose(&mut c, &f, &i, "12:00", 4060);
        let mid = shot(&c);
        app.compose(&mut c, &f, &i, "12:00", 6000);
        assert!(app.turn.is_none());
        let home = shot(&c);
        for y in [H / 3, H / 2, H - 200] {
            check_slide(&first, &mount, &home, y, (0, W / 4, ((1.0 - BEHIND_DIM) * 256.0).round() as u32));
            check_slide(&mid, &mount, &home, y, slid(true, 60));
        }
    }

    #[test]
    fn a_page_sliding_has_its_leading_corners_rounded_as_the_screens_are() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.set_screen_corners(140.0);
        let mut c = Canvas::new(W, H);
        app.compose(&mut c, &f, &i, "12:00", 0);
        let home = shot(&c);
        tap_at(&mut app, &f, &i, Action::Open(Screen::Mount), 1000);
        app.compose(&mut c, &f, &i, "12:00", 1000);
        app.compose(&mut c, &f, &i, "12:00", 1050);
        let mid = shot(&c);
        app.compose(&mut c, &f, &i, "12:00", 3000);
        let mount = shot(&c);
        let (front, behind, keep) = slid(false, 50);
        let at = |c: &Canvas, x: u32, y: u32| c.data[((y * W + x) * 4) as usize] as u32;
        let y = H - 3;
        assert_eq!(at(&mid, front + 5, y), (at(&home, front + 5 + behind, y) * keep) >> 8, "the corner's tip shows the page behind");
        assert_eq!(at(&mid, front + 140, y), at(&mount, 140, y), "past the corner's curve the page in front is whole");
        assert_eq!(at(&mid, front + 5, H / 2), at(&mount, 5, H / 2), "between the corners its edge is straight");
    }

    #[test]
    fn a_finger_brings_a_sliding_page_to_rest_and_a_page_never_shown_gives_way_at_once() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        let mut c = Canvas::new(W, H);
        app.compose(&mut c, &f, &i, "12:00", 0);
        tap_at(&mut app, &f, &i, Action::Open(Screen::Mount), 1000);
        app.compose(&mut c, &f, &i, "12:00", 1000);
        app.touch(Touch::Down(0, W as f32 / 2.0, H as f32 / 2.0), &f, 1030);
        assert!(app.turn.is_none(), "a finger brings it to rest");
        app.touch(Touch::Up(0), &f, 1060);

        // A page rendered anew since it last showed is not drawn as it
        // stands: what replaces it shows at once.
        app.refresh();
        tap_back(&mut app, &f, &i, 2000);
        assert_eq!(app.screen(), Screen::Home);
        assert!(app.turn.is_none());
    }

    #[test]
    fn every_unfinished_entry_now_opens_its_page() {
        let (f, i) = (fonts(), DeviceInfo { slot: Some(Slot::B), ..info() });
        let routes: [(Screen, Screen); 13] = [
            (Screen::Home, Screen::Search),
            (Screen::Home, Screen::Backup),
            (Screen::Home, Screen::Restore),
            (Screen::Home, Screen::Advanced),
            (Screen::Advanced, Screen::Files),
            (Screen::Advanced, Screen::Terminal),
            (Screen::Advanced, Screen::Logs),
            (Screen::Settings, Screen::Language),
            (Screen::Settings, Screen::TimeZone),
            (Screen::Settings, Screen::Terminal),
            (Screen::About, Screen::Logs),
            (Screen::Specs, Screen::License),
            (Screen::Specs, Screen::FontLicense),
        ];
        for (from, to) in routes {
            let mut app = App::new(from, W, H, PPD);
            tap(&mut app, &f, &i, Action::Open(to));
            assert_eq!(app.screen(), to, "from {from:?}");
        }
        let mut app = App::new(Screen::Reboot, W, H, PPD);
        tap(&mut app, &f, &i, Action::Open(Screen::Slot));
        assert_eq!(app.screen(), Screen::Slot);
    }
}
