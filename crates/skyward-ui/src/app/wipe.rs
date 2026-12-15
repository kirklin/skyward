//! The wipe page, the factory reset page and the page that follows erasing.

use super::*;

/// A part of the phone the wipe page erases on its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Wipe {
    /// Each app's own data, for every user.
    AppData,
    /// The files users share between apps.
    Media,
    /// The modules a root tool loads as the system starts.
    Modules,
    /// Each app's caches, for every user.
    AppCaches,
    SystemCaches,
    /// What ART compiled ahead of time.
    Art,
    /// The cache partition, on phones that have one.
    Cache,
    Logs,
    /// The updates the system downloaded.
    Updates,
}

/// What the wipe page offers, in the order it lists them.
pub const WIPES: [Wipe; 9] =
    [Wipe::AppData, Wipe::Media, Wipe::Modules, Wipe::AppCaches, Wipe::SystemCaches, Wipe::Art, Wipe::Logs, Wipe::Updates, Wipe::Cache];

impl Wipe {
    /// The part erasing it goes through.
    pub fn part(self) -> Part {
        match self {
            Wipe::AppData => Part::AppData,
            Wipe::Media => Part::Media,
            Wipe::Modules => Part::Modules,
            Wipe::AppCaches => Part::AppCaches,
            Wipe::SystemCaches => Part::SystemCaches,
            Wipe::Art => Part::Art,
            Wipe::Cache => Part::Cache,
            Wipe::Logs => Part::Logs,
            Wipe::Updates => Part::Updates,
        }
    }
}

/// What a factory reset leaves of the owner's internal storage.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Keep {
    /// All the owner put there; what apps kept in it goes with the apps.
    Storage,
    /// Only the backups Skyward keeps there.
    Backups,
    /// Nothing: the data partition is erased whole, and its key with it.
    #[default]
    Nothing,
}

/// What stands in the way of the factory reset the page has set.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResetWaits {
    /// What to leave of internal storage is not chosen yet.
    Choice,
    /// An update has to be finished by the system first.
    Update,
    /// The owner's files have to be open for any of them to be kept.
    Decrypt,
}

/// What the wipe pages know of the data partition, as it is measured.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sizes {
    /// How open the data partition was when measuring began: the owner's
    /// files, and every user's. Measured again once it differs.
    pub of: Option<(bool, bool)>,
    /// The bytes each part takes, where it is measured.
    pub parts: Vec<(Part, u64)>,
    /// The users besides the owner.
    pub others: Vec<u32>,
    /// A root tool keeps modules.
    pub modules: bool,
}

impl Sizes {
    /// The bytes `part` takes, once measured.
    pub fn of(&self, part: Part) -> Option<u64> {
        self.parts.iter().find(|(p, _)| *p == part).map(|&(_, bytes)| bytes)
    }
}

/// A part of the phone that erasing goes through, in the order it does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// The data partition, whole.
    Data,
    Cache,
    /// /metadata, which holds the key the data partition is opened with.
    Metadata,
    /// The parts of the data partition the wipe page names.
    AppData,
    Media,
    AppCaches,
    SystemCaches,
    Art,
    Logs,
    Updates,
    Modules,
    /// What a factory reset that keeps the users' files goes through: the
    /// second system where it is not kept, the apps and their data, the
    /// accounts and settings with all else the system keeps, and what goes
    /// of internal storage.
    Systems,
    Apps,
    Settings,
    Storage,
}

/// Erasing as its page shows it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Erase {
    /// Everything users keep on the phone, as a factory reset erases it.
    pub reset: bool,
    /// What a factory reset leaves of internal storage, and whether it
    /// leaves the second system.
    pub keep: Keep,
    pub keep_systems: bool,
    /// The system asked for it before the recovery started; once it is
    /// done, the phone leaves on its own.
    pub asked: bool,
    pub parts: Vec<Part>,
    /// The bytes each of `parts` deleted, or is deleting, where it tells.
    pub sizes: Vec<Option<u64>>,
    /// How many of `parts` are erased; the one after them is under way.
    pub done: usize,
    /// How far the part under way has come, entries of how many, where it
    /// tells.
    pub progress: Option<(u64, u64)>,
    /// How erasing ended: done, or why it stopped.
    pub outcome: Option<Result<(), EraseStop>>,
}

/// Why erasing did not start, or stopped short.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EraseStop {
    /// An update has to be finished by the system first.
    Update(Hold),
    /// The system does not make an emptied data partition afresh as it
    /// starts, so it is not erased this way.
    NotRebuilt,
    /// The phone has no cache partition.
    NoCache,
    /// The battery is at `level`, too low to reset on, with a charger in
    /// where `charging`.
    Battery { level: u8, charging: bool },
    /// The data partition is erased already, and holds nothing until the
    /// system makes it afresh.
    Erased,
    /// The data partition did not open, so nothing in it was erased: why.
    Closed(String),
    /// These users' own files are locked, and what was chosen is partly in
    /// them: nothing was erased.
    Locked(Vec<u32>),
    /// Erasing this part went wrong: what the system said.
    Failed(Part, String),
    /// A factory reset found before erasing anything that what it needs is
    /// not all here: what the system said. Nothing was erased.
    Unready(String),
    /// A factory reset went wrong at this part once it had begun to erase:
    /// what the system said. The phone may not start until it is reset
    /// again.
    Unfinished(Part, String),
}

impl App {
    /// Erasing has begun, going through `parts`: its page is the only one
    /// until it ends. `reset` for a factory reset, `asked` when the system
    /// asked for it before the recovery started.
    pub fn erase_started(&mut self, reset: bool, asked: bool, parts: Vec<Part>) {
        let sizes = vec![None; parts.len()];
        self.state.erase = Erase { reset, asked, parts, sizes, ..Erase::default() };
        self.stack = vec![(Screen::Erase, 0.0, Focus::Unset)];
        self.reset_split_caches();
        self.settle_page();
        self.refresh();
    }

    /// A factory reset that keeps `keep` of internal storage has begun,
    /// going through `parts`; with `keep_systems`, the second system stays.
    pub fn reset_started(&mut self, keep: Keep, keep_systems: bool, asked: bool, parts: Vec<Part>) {
        self.erase_started(true, asked, parts);
        self.state.erase.keep = keep;
        self.state.erase.keep_systems = keep_systems;
    }

    /// Erasing has come to `part`.
    pub fn erase_at(&mut self, part: Part) {
        let erase = &mut self.state.erase;
        erase.done = erase.parts.iter().position(|&p| p == part).expect("erasing comes only to the parts it set out with");
        erase.progress = None;
        self.refresh();
    }

    /// The part under way deletes `bytes`.
    pub fn erase_size(&mut self, bytes: u64) {
        let erase = &mut self.state.erase;
        let size = erase.sizes.get_mut(erase.done).expect("a part under way tells its size");
        *size = Some(size.unwrap_or(0) + bytes);
        self.refresh();
    }

    /// Whether something stands in the way of the factory reset its page
    /// has set, which is then said.
    pub(super) fn reset_waits(&mut self, now: u64) -> bool {
        let l = self.state.lang;
        let Some(waits) = self.state.reset_waits() else { return false };
        self.say(
            l.pick(match waits {
                ResetWaits::Choice => texts::toast::CHOOSE_RESET,
                ResetWaits::Update => texts::toast::RESET_HELD,
                ResetWaits::Decrypt => texts::toast::DECRYPT_FIRST,
            }),
            now,
        );
        true
    }

    /// The wipe pages measure the data partition as they open, and again
    /// once it is open further than when it was last measured: what was
    /// measured then stays shown until it is measured anew.
    pub(super) fn measure_wipe(&mut self) -> Effect {
        let open = (self.state.data.storage_open(), self.state.data == Data::Open);
        if self.state.sizes.of != Some(open) {
            self.state.sizes = Sizes { of: Some(open), ..Sizes::default() };
        }
        Effect::MeasureWipe
    }

    /// `part` of the data partition takes `bytes`.
    pub fn wipe_measured(&mut self, part: Part, bytes: u64) {
        let parts = &mut self.state.sizes.parts;
        match parts.iter_mut().find(|(p, _)| *p == part) {
            Some(known) => known.1 = bytes,
            None => parts.push((part, bytes)),
        }
        self.refresh();
    }

    /// The users the data partition holds besides the owner.
    pub fn wipe_others(&mut self, others: Vec<u32>) {
        self.state.sizes.others = others;
        self.refresh();
    }

    /// Whether a root tool keeps modules in the data partition. With none
    /// left, none is chosen to be erased.
    pub fn wipe_modules(&mut self, there: bool) {
        self.state.sizes.modules = there;
        if !there {
            self.state.wipe[WIPES.iter().position(|&w| w == Wipe::Modules).expect("the modules are a choice")] = false;
        }
        self.refresh();
    }

    /// The update that holds a factory reset back, where one does, as the
    /// reset page tells it before anything is slid.
    pub fn reset_held(&mut self, hold: Option<Hold>) {
        self.state.reset_hold = hold;
        self.refresh();
    }

    /// A factory reset that kept `keep` of internal storage was cut off
    /// before it was through, and the phone came back to go on with it:
    /// its page opens as it was set, over the home page.
    pub fn reset_cut_off(&mut self, keep: Keep, keep_systems: bool) -> Vec<Effect> {
        self.state.reset_keep = Some(keep);
        self.state.keep_systems = keep_systems;
        self.state.reset_unfinished = true;
        self.open(Screen::FactoryReset);
        self.arrive_at(Screen::FactoryReset)
    }

    /// The part under way has come `done` entries of `total`.
    pub fn erase_progress(&mut self, done: u64, total: u64) {
        self.state.erase.progress = Some((done, total));
        self.refresh();
    }

    /// Erasing has ended. What comes next is the user's to choose and the
    /// panel lights for it, unless the system asked for the erasing and it
    /// went well: the phone then leaves on its own. A data partition
    /// erased whole opens no more until the system makes it afresh.
    pub fn erase_ended(&mut self, outcome: Result<(), EraseStop>, now: u64) {
        let erase = &mut self.state.erase;
        if outcome.is_ok() {
            erase.done = erase.parts.len();
        }
        erase.progress = None;
        let data_gone = erase.parts.iter().position(|&p| p == Part::Data).is_some_and(|k| k < erase.done);
        if outcome.is_err() || !erase.asked {
            self.wake(now);
        }
        if data_gone {
            self.state.data = Data::Erased;
        }
        // A reset that keeps files and stopped once files had gone is gone
        // on with, here or after a restart; one that is through, of either
        // kind, leaves none to go on with.
        let erase = &self.state.erase;
        if erase.reset {
            match &outcome {
                Ok(()) => self.state.reset_unfinished = false,
                Err(EraseStop::Failed(..)) if erase.keep != Keep::Nothing && !erase.parts.is_empty() => self.state.reset_unfinished = true,
                Err(_) => {}
            }
        }
        // What was measured is of the partition as it was.
        self.state.sizes = Sizes::default();
        self.state.erase.outcome = Some(outcome);
        self.refresh();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::*;

    #[test]
    fn the_cant_start_page_retries_looks_around_or_goes_on_to_a_factory_reset() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::CantStart, W, H, PPD);
        app.set_asked(Asked { reason: Some("RescueParty".into()), ..Asked::default() });
        assert_eq!(tap(&mut app, &f, &i, Action::RebootTo(Target::System)), vec![Effect::Reboot(Target::System)]);
        let looked = vec![Effect::FindBackups { storage: false, usb: false }, Effect::MeasureWipe];
        assert_eq!(tap(&mut app, &f, &i, Action::Open(Screen::FactoryReset)), looked);
        assert_eq!(app.screen(), Screen::FactoryReset);
        tap(&mut app, &f, &i, Action::ResetKeep(Keep::Nothing));
        assert_eq!(swipe(&mut app, &f, &i, Confirm::FactoryReset), vec![Effect::FactoryReset { keep: Keep::Nothing, systems: false }]);
        app.key(Key::Back, 0);
        assert_eq!(app.screen(), Screen::CantStart, "the system's question is behind the reset page");
        assert_eq!(tap(&mut app, &f, &i, Action::Dismiss), vec![Effect::Dismiss]);
        assert_eq!(app.screen(), Screen::Home);
        app.key(Key::Back, 0);
        assert_eq!(app.screen(), Screen::Home, "the system's question is not behind it");
    }

    #[test]
    fn a_factory_reset_waits_for_a_choice_and_keeps_files_only_once_they_are_open() {
        let (f, i) = (fonts(), info());
        let mut app = reset_page(&f, &i);
        let offered = |app: &mut App, action: Action| app.frame(&f, &i).hits.iter().any(|h| h.action == action);
        assert_eq!(app.state.reset_waits(), Some(ResetWaits::Choice), "nothing is chosen for the user");
        assert!(swipe(&mut app, &f, &i, Confirm::FactoryReset).is_empty());
        assert!(offered(&mut app, Action::ResetKeep(Keep::Backups)), "locked files may hold backups to keep alone");
        assert!(!offered(&mut app, Action::Open(Screen::Decrypt)));
        tap(&mut app, &f, &i, Action::ResetKeep(Keep::Storage));
        assert_eq!(app.state.reset_waits(), Some(ResetWaits::Decrypt));
        assert!(swipe(&mut app, &f, &i, Confirm::FactoryReset).is_empty(), "files are kept only once the screen lock has opened them");
        assert!(offered(&mut app, Action::Open(Screen::Decrypt)), "the page leads to where they are opened");
        app.state.data = Data::Open;
        app.refresh();
        assert!(!offered(&mut app, Action::Open(Screen::Decrypt)));
        assert!(!offered(&mut app, Action::ResetKeep(Keep::Backups)), "open files with no backup in them leave none to keep alone");
        assert_eq!(swipe(&mut app, &f, &i, Confirm::FactoryReset), vec![Effect::FactoryReset { keep: Keep::Storage, systems: false }]);
        app.set_backups(vec![backup(Place::Storage, 6_200_000_000)]);
        tap(&mut app, &f, &i, Action::ResetKeep(Keep::Backups));
        assert_eq!(swipe(&mut app, &f, &i, Confirm::FactoryReset), vec![Effect::FactoryReset { keep: Keep::Backups, systems: false }]);
        app.reset_held(Some(Hold::Merging));
        assert_eq!(app.state.reset_waits(), Some(ResetWaits::Update));
        assert!(swipe(&mut app, &f, &i, Confirm::FactoryReset).is_empty(), "an update the system has to finish holds every kind back");
        tap(&mut app, &f, &i, Action::ResetKeep(Keep::Nothing));
        assert!(swipe(&mut app, &f, &i, Confirm::FactoryReset).is_empty());
    }

    /// A second system as the systems page reads it.
    fn second_system() -> Overview {
        let installed = skyward_systems::Named { name: "HyperOS".into(), version: None };
        let other = Other { id: "ubuntu".into(), name: "Ubuntu".into(), version: "24.04".into(), size: 8_000_000_000 };
        Overview { installed, other: Some(other), other_starts: false, changed: false, held: skyward_systems::Held::Recorded }
    }

    #[test]
    fn a_reset_that_keeps_files_keeps_the_second_system_unless_told_otherwise() {
        let (f, i) = (fonts(), info());
        let mut app = reset_page(&f, &i);
        app.state.data = Data::Open;
        app.state.systems = Some(Ok(second_system()));
        app.refresh();
        let keep = Action::Toggle(Switch::KeepSystems);
        let offered = |app: &mut App| app.frame(&f, &i).hits.iter().any(|h| h.action == keep);
        assert!(!offered(&mut app), "nothing is chosen yet");
        tap(&mut app, &f, &i, Action::ResetKeep(Keep::Nothing));
        assert!(!offered(&mut app), "erasing the data partition whole takes it");
        assert_eq!(swipe(&mut app, &f, &i, Confirm::FactoryReset), vec![Effect::FactoryReset { keep: Keep::Nothing, systems: false }]);
        tap(&mut app, &f, &i, Action::ResetKeep(Keep::Storage));
        assert!(offered(&mut app));
        assert_eq!(swipe(&mut app, &f, &i, Confirm::FactoryReset), vec![Effect::FactoryReset { keep: Keep::Storage, systems: true }]);
        tap(&mut app, &f, &i, keep);
        assert_eq!(swipe(&mut app, &f, &i, Confirm::FactoryReset), vec![Effect::FactoryReset { keep: Keep::Storage, systems: false }]);
    }

    #[test]
    fn a_reset_cut_off_shows_as_it_was_set_and_stays_to_be_gone_on_with_until_one_is_through() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        let looked = vec![Effect::FindBackups { storage: false, usb: false }, Effect::MeasureWipe];
        assert_eq!(app.reset_cut_off(Keep::Backups, true), looked);
        assert_eq!(app.screen(), Screen::FactoryReset);
        assert_eq!((app.state.reset_keep, app.state.keep_systems, app.state.reset_unfinished), (Some(Keep::Backups), true, true));
        app.state.data = Data::Open;
        app.refresh();
        let keeps = |app: &mut App| app.frame(&f, &i).hits.iter().filter(|h| matches!(h.action, Action::ResetKeep(_))).count();
        assert_eq!(keeps(&mut app), 3, "what was chosen shows though the files hold no backup");
        app.key(Key::Back, 0);
        assert_eq!(app.screen(), Screen::Home, "the home page is behind it");
        app.state.data = Data::Open;
        app.reset_started(Keep::Backups, true, false, vec![Part::Apps, Part::Settings, Part::Storage]);
        app.erase_at(Part::Settings);
        app.erase_ended(Err(EraseStop::Failed(Part::Settings, "Read-only file system".into())), 0);
        assert!(app.state.reset_unfinished, "files have gone, and the rest is still to go");
        app.erase_started(false, false, vec![Part::Art]);
        app.erase_ended(Ok(()), 0);
        assert!(app.state.reset_unfinished, "parts wiped on their own finish no reset");
        app.erase_started(true, false, vec![Part::Data, Part::Metadata]);
        app.erase_ended(Ok(()), 0);
        assert!(!app.state.reset_unfinished, "a reset that keeps nothing is one that is through");
    }

    #[test]
    fn a_reset_stopped_before_any_file_went_leaves_none_to_go_on_with() {
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.reset_started(Keep::Storage, false, false, vec![Part::Apps, Part::Settings, Part::Storage]);
        app.erase_ended(Err(EraseStop::Locked(vec![0])), 0);
        assert!(!app.state.reset_unfinished);
        app.reset_started(Keep::Storage, false, false, Vec::new());
        app.erase_ended(Err(EraseStop::Update(Hold::Merging)), 0);
        assert!(!app.state.reset_unfinished);
    }

    #[test]
    fn the_wipe_pages_tell_what_each_part_takes_as_it_is_measured() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.state.data = Data::Open;
        tap(&mut app, &f, &i, Action::Open(Screen::Wipe));
        assert_eq!(app.state.sizes.of, Some((true, true)));
        app.wipe_measured(Part::Media, 9_000_000_000);
        app.wipe_measured(Part::Art, 500_000_000);
        app.wipe_measured(Part::Art, 600_000_000);
        assert_eq!(app.state.sizes.of(Part::Art), Some(600_000_000), "measured again, the newer size shows");
        app.set_backups(vec![backup(Place::Storage, 2_000_000_000)]);
        assert_eq!(app.state.wipe_size(Wipe::Media), Some(7_000_000_000), "the backups that stay are not freed");
        tap(&mut app, &f, &i, Action::Toggle(Switch::KeepBackups));
        assert_eq!(app.state.wipe_size(Wipe::Media), Some(9_000_000_000));
        tap(&mut app, &f, &i, Action::WipeItem(Wipe::Media));
        tap(&mut app, &f, &i, Action::WipeItem(Wipe::Art));
        tap(&mut app, &f, &i, Action::WipeItem(Wipe::Logs));
        assert_eq!(app.state.wipe_chosen(), (3, 9_600_000_000), "a part not measured yet adds nothing");
        let looked = vec![Effect::FindBackups { storage: true, usb: false }, Effect::MeasureWipe];
        assert_eq!(tap(&mut app, &f, &i, Action::Open(Screen::FactoryReset)), looked);
        assert_eq!(app.state.sizes.of(Part::Media), Some(9_000_000_000), "what was measured stays shown while it is measured anew");
        assert!(app.key(Key::Back, 0).is_empty(), "the reset page has measured for the page under it");
        app.erase_started(false, false, vec![Part::Art]);
        app.erase_ended(Ok(()), 0);
        assert_eq!(app.state.sizes, Sizes::default(), "what was measured is of the partition before it was wiped");
    }

    #[test]
    fn coming_back_from_decrypting_measures_what_has_opened() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.state.data = Data::Locked { user: 0, keys: Keys::Digits, checking: false };
        tap(&mut app, &f, &i, Action::Open(Screen::Wipe));
        tap(&mut app, &f, &i, Action::Open(Screen::FactoryReset));
        assert_eq!(app.state.sizes.of, Some((false, false)));
        app.wipe_measured(Part::Data, 180_000_000_000);
        tap(&mut app, &f, &i, Action::ResetKeep(Keep::Storage));
        tap(&mut app, &f, &i, Action::Open(Screen::Decrypt));
        assert_eq!(app.screen(), Screen::Decrypt);
        app.state.data = Data::Open;
        let looked = vec![Effect::FindBackups { storage: true, usb: false }, Effect::MeasureWipe];
        assert_eq!(app.key(Key::Back, 0), looked, "the backups are looked for and the parts measured now that they can be read");
        assert_eq!(app.screen(), Screen::FactoryReset);
        assert_eq!((app.state.sizes.of, app.state.sizes.of(Part::Data)), (Some((true, true)), None), "a partition open further is measured from nothing");
        assert_eq!(app.state.reset_keep, Some(Keep::Storage), "what was chosen stays chosen");
    }

    /// The factory reset page, opened from the wipe page.
    fn reset_page(f: &Fonts, i: &DeviceInfo) -> App {
        let mut app = opened(Screen::Wipe, f, i);
        tap(&mut app, f, i, Action::Open(Screen::FactoryReset));
        app
    }

    #[test]
    fn root_modules_are_offered_only_where_a_root_tool_keeps_some() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Wipe, &f, &i);
        let offered = |app: &mut App| app.frame(&f, &i).hits.iter().any(|h| h.action == Action::WipeItem(Wipe::Modules));
        assert!(!offered(&mut app));
        app.wipe_modules(true);
        assert!(offered(&mut app));
        tap(&mut app, &f, &i, Action::WipeItem(Wipe::Modules));
        assert_eq!(swipe(&mut app, &f, &i, Confirm::Wipe), vec![Effect::Wipe(vec![Wipe::Modules])]);
        app.wipe_modules(false);
        assert!(swipe(&mut app, &f, &i, Confirm::Wipe).is_empty(), "with none left, none is chosen");
    }

    #[test]
    fn a_part_erased_tells_how_much_it_deleted() {
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.reset_started(Keep::Storage, false, false, vec![Part::Apps, Part::Settings]);
        app.erase_size(70_000_000_000);
        app.erase_at(Part::Settings);
        app.erase_size(1_000_000);
        app.erase_size(2_000_000);
        assert_eq!(app.state.erase.sizes, [Some(70_000_000_000), Some(3_000_000)]);
        assert_eq!((app.state.erase.keep, app.state.erase.reset), (Keep::Storage, true));
    }

    #[test]
    fn erasing_goes_part_by_part_and_offers_a_way_out_once_it_stops() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::CantStart, W, H, PPD);
        app.erase_started(true, true, vec![Part::Data, Part::Metadata]);
        assert_eq!(app.screen(), Screen::Erase);
        assert!(app.frame(&f, &i).hits.is_empty(), "nothing is to be done while erasing");
        app.key(Key::Back, 0);
        assert_eq!(app.screen(), Screen::Erase, "there is nothing to go back to");
        app.erase_at(Part::Metadata);
        assert_eq!(app.state.erase.done, 1);
        press(&mut app, Key::Power, 0);
        assert!(!app.display_on());
        app.erase_ended(Err(EraseStop::Failed(Part::Metadata, "make_f2fs ended with exit status: 1".into())), 1000);
        assert!(app.display_on(), "what comes next is the user's to choose");
        assert_eq!(app.state.data, Data::Erased, "the data partition went before /metadata failed");
        let later = 2000;
        assert_eq!(tap_at(&mut app, &f, &i, Action::RebootTo(Target::PowerOff), later), vec![Effect::Reboot(Target::PowerOff)]);
        assert_eq!(tap_at(&mut app, &f, &i, Action::Dismiss, later), vec![Effect::Dismiss]);
        assert_eq!(app.screen(), Screen::Home);
    }

    #[test]
    fn erasing_that_ends_well_leaves_nothing_to_choose() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.erase_started(false, true, vec![Part::Cache]);
        app.erase_ended(Ok(()), 0);
        assert_eq!(app.state.erase.done, 1, "every part is erased");
        assert!(app.frame(&f, &i).hits.is_empty(), "the runtime starts the system at once");
        assert_eq!(app.state.data, Data::Closed, "the data partition was not part of it");
    }

    #[test]
    fn the_wipe_page_erases_the_parts_chosen_and_leads_to_the_factory_reset() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Wipe, &f, &i);
        let chosen = |app: &App| WIPES.iter().zip(app.state.wipe).filter(|(_, on)| *on).map(|(&w, _)| w).collect::<Vec<_>>();
        assert!(swipe(&mut app, &f, &i, Confirm::Wipe).is_empty(), "nothing is chosen at first");
        for part in [Wipe::Updates, Wipe::Logs, Wipe::Art, Wipe::SystemCaches, Wipe::AppCaches, Wipe::Media, Wipe::AppData] {
            tap(&mut app, &f, &i, Action::WipeItem(part));
        }
        let parts = vec![Wipe::AppData, Wipe::Media, Wipe::AppCaches, Wipe::SystemCaches, Wipe::Art, Wipe::Logs, Wipe::Updates];
        assert_eq!(chosen(&app), parts, "every part the page lists can be chosen with the others");
        assert_eq!(swipe(&mut app, &f, &i, Confirm::Wipe), vec![Effect::Wipe(parts)], "in the order listed");
        for part in [Wipe::Updates, Wipe::Logs, Wipe::SystemCaches, Wipe::AppCaches, Wipe::Media, Wipe::AppData] {
            tap(&mut app, &f, &i, Action::WipeItem(part));
        }
        assert_eq!(swipe(&mut app, &f, &i, Confirm::Wipe), vec![Effect::Wipe(vec![Wipe::Art])]);
        tap(&mut app, &f, &i, Action::WipeItem(Wipe::Art));
        assert!(chosen(&app).is_empty(), "tapped again, a part is left out");
        tap(&mut app, &f, &i, Action::Open(Screen::FactoryReset));
        assert_eq!(app.screen(), Screen::FactoryReset);
        app.key(Key::Back, 0);
        assert_eq!(app.screen(), Screen::Wipe);
    }

    /// A backup found in `place`, taking `size` bytes.
    fn backup(place: Place, size: u64) -> BackupEntry {
        let held = Held {
            made: 1_792_348_260,
            name: None,
            note: None,
            size,
            parts: [true; 5],
            device: "ishtar".into(),
            system: None,
            slot: Some(Slot::B),
            left_out: Vec::new(),
        };
        BackupEntry { place, name: "20261021-200110".into(), held: Ok(held) }
    }

    #[test]
    fn the_wipe_page_looks_for_the_backups_and_the_second_system_wiping_takes() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        assert_eq!(tap(&mut app, &f, &i, Action::Open(Screen::Wipe)), vec![Effect::FindBackups { storage: false, usb: false }, Effect::MeasureWipe]);
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.state.dual_boot = true;
        app.state.data = Data::Open;
        let looked = vec![Effect::FindBackups { storage: true, usb: false }, Effect::ReadSystems, Effect::MeasureWipe];
        assert_eq!(tap(&mut app, &f, &i, Action::Open(Screen::Wipe)), looked, "a phone that can hold a second system is asked of it");
    }

    #[test]
    fn backups_in_internal_storage_stay_when_it_is_wiped_unless_the_switch_is_turned_off() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Wipe, &f, &i);
        let keep = Action::Toggle(Switch::KeepBackups);
        let offered = |app: &mut App| app.frame(&f, &i).hits.iter().any(|h| h.action == keep);
        assert!(!offered(&mut app), "with no backups found there is nothing to keep");
        assert!(!app.state.keeps_backups());
        app.set_backups(vec![backup(Place::UsbDrive, 141_000_000)]);
        assert!(!offered(&mut app), "a backup on the USB drive is not in what is wiped");
        app.set_backups(vec![backup(Place::Storage, 6_200_000_000), backup(Place::Storage, 800_000_000), backup(Place::UsbDrive, 141_000_000)]);
        assert_eq!(app.state.storage_backups(), (2, 7_000_000_000));
        assert!(offered(&mut app));
        assert!(app.state.keeps_backups(), "kept until told otherwise");
        tap(&mut app, &f, &i, keep);
        assert!(!app.state.keeps_backups());
        assert!(offered(&mut app), "the switch stays, to be turned on again");
    }

    #[test]
    fn the_home_page_tells_what_the_recovery_started_without_until_it_comes() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        let to_the_log = |app: &mut App| app.frame(&f, &i).hits.iter().filter(|h| h.action == Action::Open(Screen::Logs)).count();
        assert_eq!(to_the_log(&mut app), 0);
        app.started_without(Missing::Vibration);
        app.started_without(Missing::Details);
        app.started_without(Missing::Details);
        assert_eq!(to_the_log(&mut app), 2, "each is told once, with the way to the log");
        app.came(Missing::Details);
        assert_eq!(app.state.missing, [Missing::Vibration]);
        assert_eq!(to_the_log(&mut app), 1);
    }

    #[test]
    fn the_cache_partition_is_offered_only_on_a_phone_that_has_one() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Wipe, &f, &i);
        let offered = |app: &mut App| app.frame(&f, &i).hits.iter().any(|h| h.action == Action::WipeItem(Wipe::Cache));
        assert!(!offered(&mut app));
        app.state.cache_partition = true;
        app.refresh();
        assert!(offered(&mut app));
        tap(&mut app, &f, &i, Action::WipeItem(Wipe::Cache));
        tap(&mut app, &f, &i, Action::WipeItem(Wipe::Media));
        assert_eq!(swipe(&mut app, &f, &i, Confirm::Wipe), vec![Effect::Wipe(vec![Wipe::Media, Wipe::Cache])], "in the order listed");
    }

    #[test]
    fn erasing_the_user_chose_tells_its_progress_and_waits_for_them_at_the_end() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.erase_started(false, false, vec![Part::Media, Part::Art]);
        app.erase_progress(30, 120);
        assert_eq!(app.state.erase.progress, Some((30, 120)));
        app.erase_at(Part::Art);
        assert_eq!(app.state.erase.progress, None, "the next part starts from nothing");
        press(&mut app, Key::Power, 0);
        assert!(!app.display_on());
        app.erase_ended(Ok(()), 1000);
        assert!(app.display_on(), "how it ended waits to be read");
        assert_eq!(app.state.data, Data::Closed, "the data partition itself stays");
        let later = 2000;
        assert_eq!(tap_at(&mut app, &f, &i, Action::RebootTo(Target::System), later), vec![Effect::Reboot(Target::System)]);
        assert_eq!(tap_at(&mut app, &f, &i, Action::Dismiss, later), vec![Effect::Dismiss]);
        assert_eq!(app.screen(), Screen::Home);
    }

    #[test]
    fn parts_waiting_on_a_locked_user_erase_nothing_and_send_the_user_home_to_decrypt() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.state.data = Data::Locked { user: 0, keys: Keys::Digits, checking: false };
        app.erase_started(false, false, vec![Part::AppCaches, Part::Logs]);
        app.erase_ended(Err(EraseStop::Locked(vec![0])), 0);
        assert_eq!(app.state.erase.done, 0, "nothing was erased");
        assert_eq!(app.state.data, Data::Locked { user: 0, keys: Keys::Digits, checking: false }, "the partition stays as it was");
        assert_eq!(tap_at(&mut app, &f, &i, Action::Dismiss, 1000), vec![Effect::Dismiss]);
        assert_eq!(app.screen(), Screen::Home);
        assert_eq!(tap_at(&mut app, &f, &i, Action::Open(Screen::Decrypt), 1000), Vec::new(), "the screen lock is asked for at once");
        assert_eq!(app.screen(), Screen::Decrypt);
    }

    #[test]
    fn a_data_partition_erased_whole_is_not_opened_again() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.state.data = Data::Open;
        app.erase_started(true, false, vec![Part::Data, Part::Metadata]);
        app.erase_ended(Ok(()), 0);
        assert_eq!(app.state.data, Data::Erased);
        assert_eq!(tap_at(&mut app, &f, &i, Action::Dismiss, 1000), vec![Effect::Dismiss]);
        assert!(tap_at(&mut app, &f, &i, Action::Open(Screen::Decrypt), 1000).is_empty(), "nothing opens until the system makes it afresh");
        assert_eq!(app.screen(), Screen::Decrypt);
    }
}
