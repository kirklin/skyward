//! The backup and restore pages, and the page that follows either at work.

use super::*;

/// What a backup can take, in the order the backup page lists it.
pub const BACKUP_PARTS: [Text; 5] = [
    texts::backup::part::BOOT,
    texts::backup::part::SYSTEM,
    texts::backup::part::DATA,
    texts::backup::part::MEDIA,
    texts::backup::part::MODEM,
];

/// Where the data partition's files and the users' own in internal storage
/// are among [`BACKUP_PARTS`]: both are read and written only with every
/// user's files open.
pub const DATA_PART: usize = 2;
pub const MEDIA_PART: usize = 3;

/// A backup found in a place's Skyward/backups folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackupEntry {
    pub place: Place,
    /// Its folder's name: when it was begun.
    pub name: String,
    /// What it holds, as its manifest records it, or why that cannot be
    /// read: a backup that did not finish has none.
    pub held: Result<Held, String>,
}

/// What a backup holds, and where it was made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Held {
    /// When it was made, in Unix seconds.
    pub made: i64,
    /// What its user calls it, and what its user noted of it.
    pub name: Option<String>,
    pub note: Option<String>,
    /// The bytes its files take.
    pub size: u64,
    /// Which of [`BACKUP_PARTS`] it holds.
    pub parts: [bool; 5],
    /// The phone it was made on, by its codename, the system it ran, as
    /// its version reads, and the slot it was made from.
    pub device: String,
    pub system: Option<String>,
    pub slot: Option<Slot>,
    /// What of the phone's files did not read as it was made, and so is
    /// not in it.
    pub left_out: Vec<LeftOut>,
}

/// The texts a backup's user gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BackupField {
    Name,
    Note,
}

/// A backup's name and note as they are typed on their page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Naming {
    /// The backup found that they are typed for, by its place and its
    /// folder's name; none for the backup about to be made.
    pub of: Option<(Place, String)>,
    pub name: Line,
    pub note: Line,
    /// What the keyboard types into.
    pub field: BackupField,
}

/// A backup's name or note as it is kept: what was typed, on one line with
/// its words a space apart and none around it; none if that leaves nothing.
pub fn label(typed: &str) -> Option<String> {
    let kept = typed.split_whitespace().collect::<Vec<_>>().join(" ");
    (!kept.is_empty()).then_some(kept)
}

/// Something of the phone's files that did not read as a backup was made,
/// and so is not in it: where it is on the phone, and why it did not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LeftOut {
    pub path: String,
    pub why: LeftOutWhy,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LeftOutWhy {
    /// The key it is encrypted with is not in the kernel: the system
    /// encrypts it anew each time it starts.
    NoKey,
    /// It changed while the backup was made.
    Changed,
    /// The system could not read it: what it said.
    Failed(String),
}

/// The reasons files are left out of a backup, in the order the pages
/// tell of them.
pub const LEFT_OUT_KINDS: usize = 3;

impl LeftOutWhy {
    /// Its place among the reasons, in the order the pages tell of them.
    pub fn kind(&self) -> usize {
        match self {
            LeftOutWhy::NoKey => 0,
            LeftOutWhy::Changed => 1,
            LeftOutWhy::Failed(_) => 2,
        }
    }
}

/// Backing up or restoring, as its page shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BackupJob {
    /// Restoring a backup, rather than making one.
    pub restore: bool,
    /// Where the backup goes, or comes from.
    pub place: Place,
    /// Each part is read back to check it: all once they are written, for a
    /// backup; all before any is written, for a restore.
    pub checks: bool,
    /// The parts it goes through, by name with their bytes; none while it
    /// still measures them.
    pub plan: Vec<(String, u64)>,
    pub at: Option<BackupAt>,
    pub outcome: Option<BackupEnd>,
    /// Stopping was asked for and is under way.
    pub stopping: bool,
}

/// The part under way, by its place in the plan, and how far it has come:
/// bytes done of how many in this pass over it, and whether this is the
/// pass that checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BackupAt {
    pub item: usize,
    pub done: u64,
    pub of: u64,
    pub checking: bool,
}

/// How backing up or restoring ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BackupEnd {
    /// A backup made, in the folder of this name, without what of the
    /// phone's files did not read.
    Saved { name: String, left_out: Vec<LeftOut> },
    /// A backup restored, but for what it held in the folders of users gone
    /// since, which only the system makes: where those were.
    Restored { unmade: Vec<String> },
    /// Stopped as asked: a backup stopped leaves nothing of itself, and a
    /// restore stops only while nothing is written.
    Stopped,
    Refused(BackupRefusal),
    /// What went wrong, as the system says it.
    Failed(String),
}

/// Why backing up or restoring did not start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BackupRefusal {
    /// Too little room where the backup goes: the bytes it takes, and the
    /// bytes free.
    Room { needed: u64, free: u64 },
    /// An update is in flight, and the slot's partitions in super are its
    /// to change.
    Update(SnapshotState),
    /// The backup was made on another phone, by its codename.
    OtherPhone(String),
    /// This partition is not the size it was backed up at, as after an
    /// update.
    Resized(String),
    /// The data partition was backed up on a newer Android than the phone
    /// runs, which does not read its files: the release the backup was
    /// made on, and the phone's.
    OlderAndroid { was: String, now: String },
    /// The battery is too low to write the phone's partitions on: its
    /// level, and whether it charges.
    LowCharge { level: u8, charging: bool },
}

impl App {
    /// What was found in the places looked in for backups: the newest
    /// first, by when each was made, and those that cannot be read after
    /// them, by their folder's name, which is when each was begun.
    pub fn set_backups(&mut self, mut backups: Vec<BackupEntry>) {
        let key = |e: &BackupEntry| (e.held.is_ok(), e.held.as_ref().map_or(0, |h| h.made), e.name.clone());
        backups.sort_by_key(|e| std::cmp::Reverse(key(e)));
        self.state.backups = backups;
        self.refresh();
    }

    /// Look for backups in the places that can be read now.
    pub(super) fn find_backups(&self) -> Effect {
        Effect::FindBackups { storage: self.state.place_open(Place::Storage), usb: self.state.place_open(Place::UsbDrive) }
    }

    /// Backing up, or restoring, has begun: its page shows how far it comes.
    /// `checks` when each part is read back to check it.
    pub fn backup_started(&mut self, restore: bool, place: Place, checks: bool) {
        self.state.backup_job = Some(BackupJob { restore, place, checks, plan: Vec::new(), at: None, outcome: None, stopping: false });
        self.open(Screen::BackupJob);
    }

    /// The parts the work goes through, once they are measured.
    pub fn backup_plan(&mut self, plan: Vec<(String, u64)>) {
        self.state.backup_job.as_mut().expect("only work under way is measured").plan = plan;
        if self.screen() == Screen::BackupJob {
            self.refresh();
        }
    }

    /// How far the work has come.
    pub fn backup_at(&mut self, at: BackupAt) {
        self.state.backup_job.as_mut().expect("only work under way moves on").at = Some(at);
        if self.screen() == Screen::BackupJob {
            self.refresh();
        }
    }

    /// Backing up or restoring has ended: its page says how, lit for the
    /// user to read. A backup made has taken the name and note typed for
    /// it, and the next is named afresh.
    pub fn backup_ended(&mut self, end: BackupEnd, now: u64) {
        if matches!(end, BackupEnd::Saved { .. }) {
            self.state.backup_name = None;
            self.state.backup_note = None;
        }
        let job = self.state.backup_job.as_mut().expect("only work under way ends");
        job.stopping = false;
        job.outcome = Some(end);
        self.wake(now);
        self.refresh();
    }

    /// Open the page a backup's name and note are typed on, from those it
    /// has, the keyboard typing into `field`: for the backup the restore
    /// page shows, from that page, and for the one about to be made, from
    /// the backup page.
    pub(super) fn name_backup(&mut self, field: BackupField) {
        let (of, name, note) = match (self.screen(), &self.state.restore) {
            (Screen::RestoreBackup, Some((entry, _))) => {
                let held = entry.held.as_ref().expect("only a backup that reads is named");
                (Some((entry.place, entry.name.clone())), held.name.clone(), held.note.clone())
            }
            _ => (None, self.state.backup_name.clone(), self.state.backup_note.clone()),
        };
        self.state.naming = Some(Naming { of, name: name.unwrap_or_default().into(), note: note.unwrap_or_default().into(), field });
        self.state.layer = Layer::Letters;
        self.open(Screen::BackupName);
    }

    /// The name and note typed are done with. Those of the backup about to
    /// be made are kept for it, and the page goes. Those of a backup found
    /// are written into it, the page staying until it hears how that went;
    /// as the backup has them already, the page goes at once.
    pub(super) fn backup_name_typed(&mut self, now: u64) -> Vec<Effect> {
        let naming = self.state.naming.as_ref().expect("the page names a backup");
        let (name, note) = (label(&naming.name), label(&naming.note));
        let Some((place, folder)) = naming.of.clone() else {
            self.state.backup_name = name;
            self.state.backup_note = note;
            return self.back(now);
        };
        let held = self.state.restore.as_ref().and_then(|(entry, _)| entry.held.as_ref().ok()).expect("the backup named is the one the restore page shows");
        if held.name == name && held.note == note {
            return self.back(now);
        }
        vec![Effect::NameBackup { place, folder, name, note }]
    }

    /// How writing the name and note typed into the backup the restore
    /// page shows went: written, that page comes back showing them, as
    /// does the list it was opened from; not, why.
    pub fn backup_named(&mut self, outcome: Result<(), String>, now: u64) {
        if let Err(why) = outcome {
            return self.report(&texts::toast::save_failed(self.state.lang, why), now);
        }
        let naming = self.state.naming.take().expect("a backup is named from its page");
        let (place, folder) = naming.of.expect("only a backup found is written into");
        let (name, note) = (label(&naming.name), label(&naming.note));
        let shown = self.state.restore.as_mut().map(|(entry, _)| entry);
        for entry in self.state.backups.iter_mut().chain(shown).filter(|e| e.place == place && e.name == folder) {
            if let Ok(held) = &mut entry.held {
                held.name = name.clone();
                held.note = note.clone();
            }
        }
        self.leave(true);
        while self.screen() == Screen::BackupName {
            self.stack.pop();
        }
        self.settle_page();
        self.refresh();
        self.say(self.state.lang.pick(texts::toast::SAVED), now);
    }

    /// How deleting the backup the restore page shows went: deleted, the
    /// page goes, and the backups left are looked for; not, why.
    pub fn backup_deleted(&mut self, outcome: Result<(), String>, now: u64) -> Vec<Effect> {
        match outcome {
            Ok(()) => {
                self.state.restore = None;
                self.state.asking_delete = false;
                if self.screen() == Screen::RestoreBackup {
                    self.leave(true);
                    self.stack.pop();
                    self.settle_page();
                }
                self.refresh();
                self.say(self.state.lang.pick(texts::toast::DELETED), now);
                vec![self.find_backups()]
            }
            Err(why) => {
                self.report(&texts::files::job::delete_failed(self.state.lang, why), now);
                Vec::new()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::*;

    #[test]
    fn madrid_slot_a_is_opt_in_and_does_not_change_the_saved_selection() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Backup, &f, &i);
        app.data_waiting(Some((10, Keys::Digits)));
        app.state.madrid_from_a = Some(false);
        app.state.verify = false;
        let old = app.state.backup;
        tap(&mut app, &f, &i, Action::MadridSourceA);
        assert!(matches!(swipe(&mut app, &f, &i, Confirm::Backup).as_slice(),
            [Effect::Backup { from_a: true, parts: [true, true, false, false, false], verify: true, .. }]));
        assert_eq!(app.state.backup, old);
        assert!(!app.state.verify);
    }

    #[test]
    fn a_backup_takes_what_is_ticked_to_where_it_is_sent() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Backup, &f, &i);
        assert_eq!(app.state.backup, [true, true, false, false, true]);
        assert!(swipe(&mut app, &f, &i, Confirm::Backup).is_empty(), "internal storage waits for the data partition");
        assert_eq!(app.deadline(0), Some(TOAST_MS), "and says so");
        // The owner's files open first; another user's still wait.
        app.data_waiting(Some((10, Keys::Digits)));
        let first = Effect::Backup { from_a: false, parts: [true, true, false, false, true], place: Place::Storage, compress: false, verify: true, name: None, note: None };
        assert_eq!(swipe(&mut app, &f, &i, Confirm::Backup), vec![first]);
        tap(&mut app, &f, &i, Action::BackupPart(MEDIA_PART));
        assert!(swipe(&mut app, &f, &i, Confirm::Backup).is_empty(), "the users' own files are backed up only with every user's files open");
        tap(&mut app, &f, &i, Action::BackupPart(MEDIA_PART));
        tap(&mut app, &f, &i, Action::BackupPart(DATA_PART));
        assert!(swipe(&mut app, &f, &i, Confirm::Backup).is_empty(), "and so is the data partition");
        app.data_waiting(None);
        tap(&mut app, &f, &i, Action::BackupPart(0));
        assert_eq!(app.state.backup, [false, true, true, false, true]);
        tap(&mut app, &f, &i, Action::BackupTo(Place::UsbDrive));
        tap(&mut app, &f, &i, Action::Toggle(Switch::Compress));
        tap(&mut app, &f, &i, Action::Toggle(Switch::Verify));
        assert!(swipe(&mut app, &f, &i, Confirm::Backup).is_empty(), "no drive is plugged in");
        app.set_usb_drive(Some(UsbDrive::Shown));
        tap(&mut app, &f, &i, Action::BackupPart(MEDIA_PART));
        let second = Effect::Backup { from_a: false, parts: [false, true, true, true, true], place: Place::UsbDrive, compress: true, verify: false, name: None, note: None };
        assert_eq!(swipe(&mut app, &f, &i, Confirm::Backup), vec![second]);
        for k in 1..5 {
            tap(&mut app, &f, &i, Action::BackupPart(k));
        }
        assert!(swipe(&mut app, &f, &i, Confirm::Backup).is_empty(), "nothing ticked, nothing backed up");
    }

    /// A backup found in `place`, made at `made`, holding `parts`.
    fn found(place: Place, made: i64, parts: [bool; 5]) -> BackupEntry {
        let held = Held {
            made,
            name: None,
            note: None,
            size: 6_200_000_000,
            parts,
            device: "ishtar".into(),
            system: Some("OS3.0.305.0.WMACNXM".into()),
            slot: Some(Slot::B),
            left_out: Vec::new(),
        };
        BackupEntry { place, name: fmt::stamp(made, State::default().zone()), held: Ok(held) }
    }

    #[test]
    fn backups_found_are_listed_newest_first_and_those_unread_last() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        assert_eq!(tap(&mut app, &f, &i, Action::Open(Screen::Restore)), vec![Effect::FindBackups { storage: false, usb: false }]);
        let unread = BackupEntry { place: Place::Storage, name: "20261021-150000".into(), held: Err("read backup.toml: not found".into()) };
        let (old, new) = (found(Place::UsbDrive, 1_792_000_000, [true; 5]), found(Place::Storage, 1_792_348_260, [true; 5]));
        app.set_backups(vec![unread.clone(), old.clone(), new.clone()]);
        assert_eq!(app.state.backups, [new, old, unread]);
        let opens = app.frame(&f, &i).hits.iter().filter(|h| matches!(h.action, Action::OpenBackup(_))).count();
        assert_eq!(opens, 3, "each opens, one that cannot be read to be deleted");
    }

    #[test]
    fn a_backup_found_opens_to_choose_what_to_restore() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Restore, &f, &i);
        assert!(app.frame(&f, &i).hits.is_empty(), "nothing found, nothing to open");
        app.set_backups(vec![found(Place::Storage, 1_792_348_260, [true, true, false, false, true])]);
        tap(&mut app, &f, &i, Action::OpenBackup(0));
        assert_eq!(app.screen(), Screen::RestoreBackup);
        let parts: Vec<Action> =
            app.frame(&f, &i).hits.iter().map(|h| h.action).filter(|a| matches!(a, Action::RestorePart(_))).collect();
        assert_eq!(parts, [Action::RestorePart(0), Action::RestorePart(1), Action::RestorePart(4)], "only what the backup holds");
        tap(&mut app, &f, &i, Action::RestorePart(1));
        assert_eq!(app.state.restore.as_ref().map(|r| r.1), Some([true, false, false, false, true]));
        let name = fmt::stamp(1_792_348_260, State::default().zone());
        assert_eq!(swipe(&mut app, &f, &i, Confirm::Restore), vec![Effect::Restore {
            place: Place::Storage,
            name: name.clone(),
            parts: [true, false, false, false, true]
        }]);
        for k in [0, 4] {
            tap(&mut app, &f, &i, Action::RestorePart(k));
        }
        assert!(swipe(&mut app, &f, &i, Confirm::Restore).is_empty(), "nothing ticked, nothing restored");
        assert_eq!(app.key(Key::Back, 0), vec![Effect::FindBackups { storage: false, usb: false }], "back on the list, it is looked for again");
        assert_eq!((app.screen(), app.state.restore.clone()), (Screen::Restore, None));
    }

    #[test]
    fn a_data_backup_is_restored_only_with_every_users_files_open() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Restore, &f, &i);
        app.set_backups(vec![found(Place::Storage, 1_792_348_260, [false, false, true, true, false])]);
        tap(&mut app, &f, &i, Action::OpenBackup(0));
        assert!(swipe(&mut app, &f, &i, Confirm::Restore).is_empty());
        assert_eq!(app.deadline(0), Some(TOAST_MS), "the page says to decrypt first");
        tap(&mut app, &f, &i, Action::RestorePart(DATA_PART));
        assert!(swipe(&mut app, &f, &i, Confirm::Restore).is_empty(), "the users' own files wait for it as the data partition does");
        assert_eq!(toast(&app), Some("恢复 data 分区或内部存储需先完成「解密」"));
        tap(&mut app, &f, &i, Action::RestorePart(DATA_PART));
        app.data_waiting(None);
        let fx = swipe(&mut app, &f, &i, Confirm::Restore);
        assert!(matches!(&fx[..], [Effect::Restore { parts: [false, false, true, true, false], .. }]), "{fx:?}");
    }

    #[test]
    fn a_data_partition_erased_is_restored_once_the_system_has_made_it_again() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Restore, &f, &i);
        app.set_usb_drive(Some(UsbDrive::Shown));
        app.set_backups(vec![found(Place::UsbDrive, 1_792_348_260, [true, false, true, true, false])]);
        tap(&mut app, &f, &i, Action::OpenBackup(0));
        app.state.data = Data::Erased;
        assert!(swipe(&mut app, &f, &i, Confirm::Restore).is_empty(), "there is nothing yet to put the files into");
        assert_eq!(toast(&app), Some("data 分区已清除，需先启动一次系统，重新创建后再恢复"), "and the page says what makes it");
        for k in [DATA_PART, MEDIA_PART] {
            tap(&mut app, &f, &i, Action::RestorePart(k));
        }
        let fx = swipe(&mut app, &f, &i, Confirm::Restore);
        assert!(matches!(&fx[..], [Effect::Restore { parts: [true, false, false, false, false], .. }]), "the boot partitions wait for nothing: {fx:?}");
    }

    #[test]
    fn a_backup_made_on_another_phone_is_not_restored_here() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Restore, &f, &i);
        let mut other = found(Place::Storage, 1_792_348_260, [true; 5]);
        other.held.as_mut().unwrap().device = "aurora".into();
        let unread = BackupEntry { place: Place::Storage, name: "20261021-150000".into(), held: Err("read backup.toml: not found".into()) };
        app.set_backups(vec![other, unread]);
        for k in 0..2 {
            tap(&mut app, &f, &i, Action::OpenBackup(k));
            let actions: Vec<Action> = app.frame(&f, &i).hits.iter().map(|h| h.action).collect();
            assert!(!actions.contains(&Action::Confirm(Confirm::Restore)) && actions.contains(&Action::AskDelete), "{k}: {actions:?}");
            app.key(Key::Back, 0);
        }
    }

    #[test]
    fn a_backup_is_deleted_once_a_swipe_confirms_it() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Restore, &f, &i);
        app.data_waiting(None);
        let entry = found(Place::Storage, 1_792_348_260, [true; 5]);
        app.set_backups(vec![entry.clone()]);
        tap(&mut app, &f, &i, Action::OpenBackup(0));
        assert!(app.frame(&f, &i).hits.iter().all(|h| h.action != Action::Confirm(Confirm::DeleteBackup)), "asked for first");
        tap(&mut app, &f, &i, Action::AskDelete);
        assert_eq!(swipe(&mut app, &f, &i, Confirm::DeleteBackup), vec![Effect::DeleteBackup { place: Place::Storage, name: entry.name }]);
        assert!(app.backup_deleted(Err("Permission denied".into()), 0).is_empty());
        assert_eq!(app.screen(), Screen::RestoreBackup, "not deleted, the page stays and says why");
        assert_eq!(app.backup_deleted(Ok(()), 0), vec![Effect::FindBackups { storage: true, usb: false }]);
        assert_eq!((app.screen(), app.state.restore.clone()), (Screen::Restore, None));
    }

    #[test]
    fn a_backup_on_a_drive_pulled_out_leaves_its_page() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.set_usb_drive(Some(UsbDrive::Shown));
        assert_eq!(tap(&mut app, &f, &i, Action::Open(Screen::Restore)), vec![Effect::FindBackups { storage: false, usb: true }]);
        app.set_backups(vec![found(Place::UsbDrive, 1_792_348_260, [true; 5])]);
        tap(&mut app, &f, &i, Action::OpenBackup(0));
        assert_eq!(app.set_usb_drive(None), vec![Effect::FindBackups { storage: false, usb: false }]);
        assert_eq!((app.screen(), app.state.restore.clone()), (Screen::Restore, None));
        assert_eq!(app.set_usb_drive(Some(UsbDrive::Shown)), vec![Effect::FindBackups { storage: false, usb: true }], "one plugged in is looked in");
    }

    #[test]
    fn a_backup_takes_the_name_and_note_typed_for_it_and_the_next_is_named_afresh() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Backup, &f, &i);
        app.data_waiting(None);
        tap(&mut app, &f, &i, Action::NameBackup(BackupField::Name));
        assert_eq!(app.screen(), Screen::BackupName);
        type_text(&mut app, &f, &i, "stock");
        tap(&mut app, &f, &i, Action::Type(Cap::Space));
        tap(&mut app, &f, &i, Action::TypeIntoBackup(BackupField::Note));
        type_text(&mut app, &f, &i, "rooted");
        assert!(tap(&mut app, &f, &i, Action::Type(Cap::Enter)).is_empty());
        assert_eq!((app.screen(), &app.state.naming), (Screen::Backup, &None));
        assert_eq!((app.state.backup_name.as_deref(), app.state.backup_note.as_deref()), (Some("stock"), Some("rooted")), "without the space after it");
        // The page opens again from what was typed, on the field touched,
        // and going back from it gives up what was typed since.
        tap(&mut app, &f, &i, Action::NameBackup(BackupField::Note));
        let typed = Naming { of: None, name: "stock".into(), note: "rooted".into(), field: BackupField::Note };
        assert_eq!(app.state.naming, Some(typed));
        tap(&mut app, &f, &i, Action::Type(Cap::Backspace));
        app.key(Key::Back, 0);
        assert_eq!((app.screen(), app.state.backup_note.as_deref()), (Screen::Backup, Some("rooted")));
        let named = |fx: &[Effect]| match fx {
            [Effect::Backup { name, note, .. }] => (name.clone(), note.clone()),
            other => panic!("no backup was asked for: {other:?}"),
        };
        assert_eq!(named(&swipe(&mut app, &f, &i, Confirm::Backup)), (Some("stock".into()), Some("rooted".into())));
        // A backup that was not made leaves them for the next try.
        app.backup_started(false, Place::Storage, true);
        app.backup_ended(BackupEnd::Stopped, 0);
        tap_at(&mut app, &f, &i, Action::Back, 1000);
        assert_eq!(named(&swipe_at(&mut app, &f, &i, Confirm::Backup, 2000)), (Some("stock".into()), Some("rooted".into())));
        app.backup_started(false, Place::Storage, true);
        app.backup_ended(BackupEnd::Saved { name: "20261021-200110".into(), left_out: Vec::new() }, 3000);
        tap_at(&mut app, &f, &i, Action::Back, 4000);
        assert_eq!(named(&swipe_at(&mut app, &f, &i, Confirm::Backup, 5000)), (None, None), "one made has taken them");
    }

    #[test]
    fn a_backup_found_is_called_anew_where_it_is() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Restore, &f, &i);
        app.set_usb_drive(Some(UsbDrive::Shown));
        let entry = found(Place::Storage, 1_792_348_260, [true, true, false, false, true]);
        app.set_backups(vec![entry.clone(), found(Place::UsbDrive, 1_792_000_000, [true; 5])]);
        tap(&mut app, &f, &i, Action::OpenBackup(0));
        tap(&mut app, &f, &i, Action::NameBackup(BackupField::Name));
        let untyped = Naming { of: Some((Place::Storage, entry.name.clone())), name: Line::default(), note: Line::default(), field: BackupField::Name };
        assert_eq!(app.state.naming, Some(untyped));
        assert!(tap(&mut app, &f, &i, Action::Type(Cap::Enter)).is_empty(), "as the backup has them, nothing is written");
        assert_eq!(app.screen(), Screen::RestoreBackup);
        tap(&mut app, &f, &i, Action::NameBackup(BackupField::Name));
        type_text(&mut app, &f, &i, "daily");
        let call = Effect::NameBackup { place: Place::Storage, folder: entry.name.clone(), name: Some("daily".into()), note: None };
        assert_eq!(tap(&mut app, &f, &i, Action::Type(Cap::Enter)), vec![call.clone()]);
        assert_eq!(app.screen(), Screen::BackupName, "the page stays until it hears how that went");
        app.backup_named(Err("put .backup.toml.0.saving in place of backup.toml: Read-only file system (os error 30)".into()), 0);
        assert!(toast(&app).is_some_and(|t| t.starts_with("保存失败：put .backup.toml.0.saving")), "{:?}", app.toast);
        assert_eq!(app.screen(), Screen::BackupName, "not written, the name can be sent again");
        assert_eq!(tap(&mut app, &f, &i, Action::Type(Cap::Enter)), vec![call]);
        app.backup_named(Ok(()), 0);
        assert_eq!((app.screen(), toast(&app), &app.state.naming), (Screen::RestoreBackup, Some("已保存"), &None));
        let name = |e: &BackupEntry| e.held.as_ref().unwrap().name.clone();
        assert_eq!(app.state.restore.as_ref().map(|(e, _)| name(e)), Some(Some("daily".into())), "the page shows it");
        assert_eq!(app.state.backups.iter().map(name).collect::<Vec<_>>(), [Some("daily".into()), None], "and so does the list, for that backup alone");
        // Its folder is the one it was begun in, where a restore finds it.
        let restore = Effect::Restore { place: Place::Storage, name: entry.name.clone(), parts: [true, true, false, false, true] };
        assert_eq!(swipe(&mut app, &f, &i, Confirm::Restore), vec![restore]);
        // A name erased is taken away, and a note is typed in its own field.
        tap(&mut app, &f, &i, Action::NameBackup(BackupField::Name));
        for _ in 0..5 {
            tap(&mut app, &f, &i, Action::Type(Cap::Backspace));
        }
        tap(&mut app, &f, &i, Action::TypeIntoBackup(BackupField::Note));
        type_text(&mut app, &f, &i, "rooted");
        let call = Effect::NameBackup { place: Place::Storage, folder: entry.name, name: None, note: Some("rooted".into()) };
        assert_eq!(tap(&mut app, &f, &i, Action::Type(Cap::Enter)), vec![call]);
    }

    #[test]
    fn a_backup_that_cannot_be_read_takes_no_name() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Restore, &f, &i);
        let unread = BackupEntry { place: Place::Storage, name: "20261021-150000".into(), held: Err("read backup.toml: not found".into()) };
        let mut other = found(Place::Storage, 1_792_348_260, [true; 5]);
        other.held.as_mut().unwrap().device = "aurora".into();
        app.set_backups(vec![other, unread]);
        let names = |app: &mut App| app.frame(&f, &i).hits.iter().any(|h| matches!(h.action, Action::NameBackup(_)));
        tap(&mut app, &f, &i, Action::OpenBackup(0));
        assert!(names(&mut app), "one made on another phone reads, and is named as any other");
        app.key(Key::Back, 0);
        tap(&mut app, &f, &i, Action::OpenBackup(1));
        assert!(!names(&mut app), "one with no manifest has nowhere to keep a name");
    }

    #[test]
    fn a_backup_on_a_drive_pulled_out_while_it_is_named_leaves_both_pages() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.set_usb_drive(Some(UsbDrive::Shown));
        tap(&mut app, &f, &i, Action::Open(Screen::Restore));
        app.set_backups(vec![found(Place::UsbDrive, 1_792_348_260, [true; 5])]);
        tap(&mut app, &f, &i, Action::OpenBackup(0));
        tap(&mut app, &f, &i, Action::NameBackup(BackupField::Note));
        type_text(&mut app, &f, &i, "x");
        assert_eq!(app.set_usb_drive(None), vec![Effect::FindBackups { storage: false, usb: false }]);
        assert_eq!((app.screen(), app.state.restore.clone(), app.state.naming.clone()), (Screen::Restore, None, None));
    }

    #[test]
    fn backing_up_shows_how_far_it_has_come_and_stops_when_asked() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Backup, &f, &i);
        app.data_waiting(None);
        app.backup_started(false, Place::Storage, true);
        assert_eq!(app.screen(), Screen::BackupJob);
        app.key(Key::Back, 0);
        assert_eq!(app.screen(), Screen::BackupJob, "the page stays while the backup goes on");
        app.backup_plan(vec![("boot".into(), 200), ("system".into(), 800)]);
        app.backup_at(BackupAt { item: 1, done: 400, of: 800, checking: false });
        assert_eq!(tap(&mut app, &f, &i, Action::StopBackup), vec![Effect::StopBackup]);
        assert!(app.state.backup_job.as_ref().unwrap().stopping);
        assert!(app.frame(&f, &i).hits.iter().all(|h| h.action != Action::StopBackup), "only one stop is asked for");
        app.backup_ended(BackupEnd::Stopped, 0);
        tap_at(&mut app, &f, &i, Action::Back, 1000);
        assert_eq!((app.screen(), app.state.backup_job.clone()), (Screen::Backup, None));
    }

    #[test]
    fn a_restore_checks_its_backup_first_and_goes_on_to_its_end_once_writing() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Restore, &f, &i);
        app.set_backups(vec![found(Place::Storage, 1_792_348_260, [true; 5])]);
        tap(&mut app, &f, &i, Action::OpenBackup(0));
        app.backup_started(true, Place::Storage, true);
        app.backup_plan(vec![("boot".into(), 200), ("data".into(), 800)]);
        app.backup_at(BackupAt { item: 0, done: 100, of: 200, checking: true });
        let stops = |app: &mut App| app.frame(&f, &i).hits.iter().any(|h| h.action == Action::StopBackup);
        assert!(stops(&mut app), "nothing is written while the backup is checked");
        app.backup_at(BackupAt { item: 0, done: 0, of: 400, checking: false });
        assert!(!stops(&mut app), "what has begun to be written is not stopped");
        app.key(Key::Back, 0);
        assert_eq!(app.screen(), Screen::BackupJob);
        app.backup_ended(BackupEnd::Restored { unmade: vec!["/data/user/10".into()] }, 0);
        assert_eq!(tap_at(&mut app, &f, &i, Action::RebootTo(Target::System), 1000), vec![Effect::Reboot(Target::System)]);
    }
}
