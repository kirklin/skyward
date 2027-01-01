//! What the pages show and the user changes, all in one place.

use super::*;

/// Something the recovery started without, as it could not be opened or
/// read: the pages come up all the same, and the home page tells of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Missing {
    /// The vibration motor.
    Vibration,
    /// The panel's backlight, so its brightness stays as it is.
    Brightness,
    /// The settings kept from the starts before.
    Settings,
    /// The phone's details, but for what its configuration tells.
    Details,
}

/// Choices the pages show and the user changes, and where installing
/// stands.
#[derive(Clone, Debug, PartialEq)]
pub struct State {
    /// The language the pages speak.
    pub lang: Lang,
    /// The language was chosen on the language page, now or at an earlier
    /// start, where otherwise it is the one the system names.
    pub language_chosen: bool,
    pub dark: bool,
    /// The screen's brightness, as a share of the panel's normal maximum.
    pub brightness: f32,
    /// How long the screen stays on with nothing touched, by its place in
    /// [`SCREEN_OFF`].
    pub screen_off: usize,
    /// The clock and the times on the pages keep the time zone the
    /// installed system is set to, where that is known.
    pub follow_system_zone: bool,
    /// The time zone chosen on its pages, by its place in [`TIME_ZONES`],
    /// which the clock keeps while the system's is not followed or not
    /// known.
    pub time_zone: usize,
    /// The time zone the installed system is set to, as far as it is
    /// known: read from the data partition once it opens, and until then
    /// the one read at an earlier start, or the one the system is built to
    /// start in.
    pub system_zone: Option<SystemZone>,
    /// The time, in Unix seconds and to the minute, at which the time zone
    /// pages tell how far each zone is from UTC.
    pub now: i64,
    pub vibrate: bool,
    /// How strongly the motor taps, from 0 at the slider's left end to 1
    /// at its right.
    pub vibration: f32,
    /// A computer connected over USB is offered internal storage.
    pub file_transfer: bool,
    /// Load the WLAN driver and bring the chip up as the recovery starts.
    pub preheat_wlan: bool,
    /// The WLAN is being brought up before it is asked for.
    pub wlan_preparing: bool,
    /// A computer connected over USB gets a root shell over adb.
    pub adb: bool,
    pub reboot: usize,
    /// What the wipe page has chosen, by place in [`WIPES`].
    pub wipe: [bool; WIPES.len()],
    /// Wiping internal storage leaves the backups kept in it.
    pub keep_backups: bool,
    /// What the factory reset page has chosen to leave of internal
    /// storage; nothing is chosen until the user chooses.
    pub reset_keep: Option<Keep>,
    /// A factory reset that keeps files leaves the second system too.
    pub keep_systems: bool,
    /// The update that holds a factory reset back, where one does.
    pub reset_hold: Option<Hold>,
    /// A factory reset that keeps files stopped once files had gone, and
    /// is still to be gone on with.
    pub reset_unfinished: bool,
    /// What the wipe pages know of the data partition.
    pub sizes: Sizes,
    /// What the recovery started without, in the order the home page tells
    /// of it.
    pub missing: Vec<Missing>,
    /// The phone has a cache partition, which the wipe page then offers.
    pub cache_partition: bool,
    /// How many folders of its own the phone keeps logs in on the data
    /// partition, which erasing the logs takes in.
    pub phone_logs: usize,
    pub pattern: Vec<usize>,
    /// How far the swipe-to-confirm knob is dragged, 0 to 1.
    pub confirm: f32,
    pub install: Install,
    /// Where the package being installed comes from.
    pub source: Source,
    /// The name of the file being installed, when it is one on the phone.
    pub package_name: Option<String>,
    /// What the install script last run showed, its latest lines.
    pub script_output: Vec<String>,
    /// How far back from the latest line the script output box shows, in pixels.
    pub script_output_back: f32,
    /// The script output lines wrapped for the box, kept between frames so
    /// scrolling does not lay every line out again.
    pub script_output_fit: std::cell::RefCell<crate::widgets::OutputFit>,
    /// A zip's install script runs only if the zip was signed with one of
    /// the phone's update keys.
    pub check_signature: bool,
    /// The phone keeps its recovery in a partition of each slot, which the
    /// install page then offers to keep Skyward in.
    pub recovery_partitions: bool,
    /// Skyward goes back into the recovery partitions an install writes
    /// over.
    pub keep_recovery: bool,
    /// An update older than the installed system installs too, erasing the
    /// data partition with it.
    pub allow_downgrade: bool,
    /// How Skyward went back into the recovery partitions the install
    /// wrote over, where it did.
    pub reflash: Option<Reflash>,
    /// The mount page's partitions, as the runtime last read them, or why
    /// it could not.
    pub mounts: Result<Vec<MountRow>, String>,
    pub mount_failure: Option<MountFailure>,
    /// Which of [`BACKUP_PARTS`] a backup takes.
    pub backup: [bool; 5],
    /// Where a backup goes.
    pub backup_to: Place,
    pub compress: bool,
    pub verify: bool,
    /// What the backup made next is called, and what is noted of it; none
    /// where nothing was typed.
    pub backup_name: Option<String>,
    pub backup_note: Option<String>,
    /// A backup's name and note as they are typed on their page.
    pub naming: Option<Naming>,
    /// The backups found, newest first, those that cannot be read last.
    pub backups: Vec<BackupEntry>,
    /// The backup the restore page shows, as it was found, and which of its
    /// parts to restore.
    pub restore: Option<(BackupEntry, [bool; 5])>,
    /// Backing up or restoring under way, or how it last ended.
    pub backup_job: Option<BackupJob>,
    /// Which logs to export, by place in [`LOGS`].
    pub logs: [bool; LOGS.len()],
    /// Which of the logs that are not always there the phone has now.
    pub log_sources: LogSources,
    /// Where the logs go: 0 for the temporary folder, 1 for internal
    /// storage.
    pub logs_to: usize,
    /// What the phone's boot control holds of the slots, as the runtime
    /// last read it for the slot or reboot page, or why it could not.
    pub boot_slots: Option<Result<BootSlots, String>>,
    /// The slot picked on the slot page to start next; with none picked,
    /// the page shows the one the boot control starts next.
    pub next_slot: Option<Slot>,
    /// The phone has what a second system needs: boot and init_boot
    /// partitions in both slots, which a switch writes, and recovery
    /// partitions apart from them, which keep Skyward through it.
    pub dual_boot: bool,
    /// The systems, as the runtime last read them, or why it could not;
    /// none until it has.
    pub systems: Option<Result<Overview, String>>,
    /// The system picked on the systems page to start next; with none
    /// picked, the page shows the one that starts.
    pub system_pick: Option<Who>,
    /// Work on the systems under way.
    pub systems_work: Option<SystemsWork>,
    /// Why the second system's start stopped, as its first program told
    /// it, which the systems page shows.
    pub system_notice: Option<String>,
    /// Where the data partition stands, and what is typed at the screen
    /// lock its users' own files wait on.
    pub data: Data,
    pub code: String,
    /// How the phone's secure hardware turned down the last try at that
    /// screen lock, until another is begun or the wait it asks for is
    /// over.
    pub turned_down: Option<TurnedDown>,
    /// What is typed in the search field.
    pub search: Line,
    /// The on-screen keyboard's layer.
    pub layer: Layer,
    /// The keys of the on-screen keyboard fingers hold down, and the choice
    /// of a list open over the page a finger holds down.
    pub held: Vec<Action>,
    /// The folder the file manager shows.
    pub files: Folder,
    /// The folder of internal storage a file to install is chosen in, its
    /// path from the top of the storage.
    pub storage: Folder,
    /// The USB drive plugged in, as the runtime last found it, and the
    /// folder of it a file to install is chosen in, its path from the top
    /// of the drive.
    pub usb_drive: Option<UsbDrive>,
    pub drive: Folder,
    /// The order folders list their entries in.
    pub order: Order,
    /// The file manager lists hidden entries, whose names start with a
    /// dot, among the others.
    pub show_hidden: bool,
    /// The entry the file page describes, and what was looked up of it.
    pub file: Option<FileRow>,
    pub file_more: FileMore,
    pub fastboot: Fastboot,
    pub erase: Erase,
    pub asked: Asked,
    /// The entries of the folder shown that are ticked, by name, while the
    /// file manager has its entries ticked to copy, move or delete several
    /// at once.
    pub ticked: Option<BTreeSet<String>>,
    /// The list of what can be done in the folder shown is open under the
    /// round button that opens it.
    pub folder_menu: bool,
    /// The entries picked to copy or move, while a folder for them is
    /// looked for.
    pub clip: Option<Clip>,
    /// What is typed as an entry's new name, or as the name of a folder or
    /// a file to make.
    pub new_name: Line,
    /// The text file the editor page shows, as typed so far.
    pub editor: Option<Editor>,
    /// The list of choices open on the page of its details.
    pub text_choice: Option<TextChoice>,
    /// The editor's type size, in dp, and whether its lines wrap at the
    /// card's width.
    pub edit_text: u8,
    pub edit_wrap: bool,
    /// The text last cut or copied in the editor, kept to put in again
    /// there or in another file.
    pub text_clip: Option<String>,
    /// The terminal's type size, in dp.
    pub term_text: u8,
    /// Deleting the entry the file page shows, or the backup the restore
    /// page shows, was asked for; a swipe confirms it.
    pub asking_delete: bool,
    /// A copy or move waiting on what to do with the names taken where it
    /// goes, and those names.
    pub clash: Option<Clash>,
    /// Work on files under way, or how it last ended.
    pub job: Option<FileJob>,
    /// Giving the data partition's files their SELinux labels under way, or
    /// how it last ended.
    pub relabel: Option<RelabelJob>,
    /// The filesystem page's partitions, as the runtime last read them, or
    /// why it could not; none until it has.
    pub filesystems: Option<Result<Vec<FsRow>, String>>,
    /// Which of them the page for one shows, and what it is to do to it:
    /// a repair, which leaves what it holds as it is, until another is
    /// chosen.
    pub fs_chosen: usize,
    pub fs_action: FsAction,
    /// Work on whole partitions under way, or how it last ended.
    pub part_work: Option<PartWork>,
    /// Where an update the system installed stands, as the runtime last
    /// read it.
    pub update: Standing,
    /// The WLAN, as the runtime last told it; none on a phone whose WLAN the
    /// recovery does not bring up.
    pub wlan: Option<Wlan>,
    /// The WLAN's switch as it was last turned, which is kept between
    /// starts: the WLAN comes on again with the recovery where it was on.
    pub wlan_on: bool,
    /// The networks joined before, kept between starts with what each was
    /// joined with, the one joined last first.
    pub saved: SavedNetworks,
    /// The networks kept that are not joined by themselves again until the
    /// recovery starts anew: those the user left, and those that refused
    /// the password kept for them.
    pub left: Vec<Vec<u8>>,
    /// The network the pages last asked the runtime to join, while it is
    /// the one being joined or the runtime has yet to tell of it; no other
    /// is joined by itself meanwhile.
    pub asked_join: Option<AskedJoin>,
    /// The network the password page is for, and what is typed there.
    pub joining: Option<Network>,
    /// The network the details page is of, as it was found.
    pub details: Option<Network>,
    /// The network the page that adds one is adding.
    pub adding: Option<Adding>,
    /// The password typed on the password page or the page that adds a
    /// network, and whether it shows.
    pub password: Line,
    pub show_password: bool,
    /// The phone maker's update server is known, and the update page asks
    /// it.
    pub update_server: bool,
    pub check: Check,
    pub have: Have,
    /// Downloading the newest system's full package, or how that last
    /// ended.
    pub download: Option<DownloadJob>,
    pub skyward_check: SkywardCheck,
    /// Updating Skyward, or how that last ended.
    pub skyward_job: Option<SkywardJob>,
    /// How fast data went over the network joined in the last second.
    pub traffic: Traffic,
}

impl Default for State {
    fn default() -> Self {
        State {
            lang: Lang::Hans,
            language_chosen: false,
            dark: false,
            brightness: START_BRIGHTNESS,
            // Two minutes.
            screen_off: 3,
            follow_system_zone: true,
            time_zone: listed(FIRST_ZONE).expect("the first zone is one listed"),
            system_zone: None,
            now: 0,
            vibrate: true,
            vibration: SLIDER_START,
            file_transfer: true,
            preheat_wlan: false,
            wlan_preparing: false,
            adb: true,
            reboot: 0,
            wipe: [false; WIPES.len()],
            keep_backups: true,
            reset_keep: None,
            keep_systems: true,
            reset_hold: None,
            reset_unfinished: false,
            sizes: Sizes::default(),
            missing: Vec::new(),
            cache_partition: false,
            phone_logs: 0,
            pattern: Vec::new(),
            confirm: 0.0,
            install: Install::Idle,
            source: Source::Computer,
            package_name: None,
            script_output: Vec::new(),
            script_output_back: 0.0,
            script_output_fit: std::cell::RefCell::new(crate::widgets::OutputFit::default()),
            check_signature: false,
            recovery_partitions: false,
            keep_recovery: true,
            allow_downgrade: false,
            reflash: None,
            mounts: Ok(Vec::new()),
            mount_failure: None,
            backup: [true, true, false, false, true],
            backup_to: Place::Storage,
            compress: false,
            verify: true,
            backup_name: None,
            backup_note: None,
            naming: None,
            backups: Vec::new(),
            restore: None,
            backup_job: None,
            logs: [true; LOGS.len()],
            log_sources: LogSources::default(),
            logs_to: 0,
            boot_slots: None,
            next_slot: None,
            dual_boot: false,
            systems: None,
            system_pick: None,
            systems_work: None,
            system_notice: None,
            data: Data::Closed,
            code: String::new(),
            turned_down: None,
            search: Line::default(),
            layer: Layer::Letters,
            held: Vec::new(),
            files: Folder::new("/"),
            storage: Folder::new(""),
            usb_drive: None,
            drive: Folder::new(""),
            order: Order::default(),
            show_hidden: true,
            file: None,
            file_more: FileMore::default(),
            fastboot: Fastboot { running: false, link: UsbLink::Unplugged },
            erase: Erase::default(),
            asked: Asked::default(),
            ticked: None,
            folder_menu: false,
            clip: None,
            new_name: Line::default(),
            editor: None,
            text_choice: None,
            edit_text: editor::TEXT_START_DP,
            edit_wrap: true,
            text_clip: None,
            term_text: term::TEXT_START_DP,
            asking_delete: false,
            clash: None,
            job: None,
            relabel: None,
            filesystems: None,
            fs_chosen: 0,
            fs_action: FsAction::Repair,
            part_work: None,
            update: Standing::None,
            wlan: None,
            wlan_on: false,
            saved: SavedNetworks::default(),
            left: Vec::new(),
            asked_join: None,
            joining: None,
            details: None,
            adding: None,
            password: Line::default(),
            show_password: false,
            update_server: false,
            check: Check::Idle,
            have: Have::Nothing,
            download: None,
            skyward_check: SkywardCheck::Idle,
            skyward_job: None,
            traffic: Traffic::default(),
        }
    }
}

impl State {
    /// The backups found in internal storage: how many, and the bytes
    /// those that read take.
    pub fn storage_backups(&self) -> (usize, u64) {
        let there = self.backups.iter().filter(|b| b.place == Place::Storage);
        there.fold((0, 0), |(n, bytes), b| (n + 1, bytes + b.held.as_ref().map_or(0, |h| h.size)))
    }

    /// Whether wiping internal storage leaves its backups: there are some,
    /// and the wipe page's switch keeps them.
    pub fn keeps_backups(&self) -> bool {
        self.keep_backups && self.storage_backups().0 > 0
    }

    /// The second system, where the phone holds one.
    pub fn second_system(&self) -> Option<&Other> {
        match &self.systems {
            Some(Ok(Overview { other: Some(other), .. })) => Some(other),
            _ => None,
        }
    }

    /// Whether a factory reset as the page has it set leaves the second
    /// system: there is one, files are kept, and the switch keeps it.
    pub fn keeps_systems(&self) -> bool {
        self.keep_systems && self.second_system().is_some() && matches!(self.reset_keep, Some(Keep::Storage | Keep::Backups))
    }

    /// Why the factory reset the page has set does not start yet, where
    /// anything stands in its way.
    pub fn reset_waits(&self) -> Option<ResetWaits> {
        match self.reset_keep {
            None => Some(ResetWaits::Choice),
            Some(_) if self.reset_hold.is_some() => Some(ResetWaits::Update),
            Some(Keep::Storage | Keep::Backups) if !self.data.storage_open() => Some(ResetWaits::Decrypt),
            Some(_) => None,
        }
    }

    /// The bytes wiping what the wipe page has chosen frees, as far as
    /// they are measured, and how many parts are chosen.
    pub fn wipe_chosen(&self) -> (usize, u64) {
        let chosen = WIPES.iter().zip(self.wipe).filter(|(_, on)| *on);
        chosen.fold((0, 0), |(n, bytes), (&w, _)| (n + 1, bytes + self.wipe_size(w).unwrap_or(0)))
    }

    /// The bytes wiping `w` frees, once measured: of internal storage, all
    /// but the backups that stay.
    pub fn wipe_size(&self, w: Wipe) -> Option<u64> {
        let bytes = self.sizes.of(w.part())?;
        Some(match w {
            Wipe::Media if self.keeps_backups() => bytes.saturating_sub(self.storage_backups().1),
            _ => bytes,
        })
    }

    /// The logs the page offers: the recovery's and the kernel's always,
    /// the others where the phone has them now.
    pub fn logs_offered(&self) -> Vec<Log> {
        let there = |log: &Log| match log {
            Log::Recovery | Log::Kernel => true,
            Log::System => self.log_sources.system,
            Log::LastStart => self.log_sources.kept > 0,
        };
        LOGS.into_iter().filter(there).collect()
    }

    /// The logs an export takes: those offered that are ticked.
    pub fn logs_chosen(&self) -> Vec<Log> {
        let ticked = |log: &Log| LOGS.iter().zip(self.logs).any(|(l, on)| l == log && on);
        self.logs_offered().into_iter().filter(ticked).collect()
    }

    /// The keys of the on-screen keyboard fingers hold down.
    pub fn keys_held(&self) -> Vec<Cap> {
        self.held
            .iter()
            .filter_map(|action| match action {
                Action::Type(cap) => Some(*cap),
                _ => None,
            })
            .collect()
    }

    /// The folder the list on page `screen` shows: the file manager's, or
    /// a place's to choose a file to install in.
    pub fn folder(&self, screen: Screen) -> &Folder {
        match screen {
            Screen::Files => &self.files,
            Screen::Choose(Place::Storage) => &self.storage,
            Screen::Choose(Place::UsbDrive) => &self.drive,
            other => unreachable!("{other:?} lists no folder"),
        }
    }

    pub(super) fn folder_mut(&mut self, screen: Screen) -> &mut Folder {
        match screen {
            Screen::Files => &mut self.files,
            Screen::Choose(Place::Storage) => &mut self.storage,
            Screen::Choose(Place::UsbDrive) => &mut self.drive,
            other => unreachable!("{other:?} lists no folder"),
        }
    }

    /// Whether the files of `place` can be read: internal storage once it
    /// is open, a USB drive once the runtime shows it.
    pub fn place_open(&self, place: Place) -> bool {
        match place {
            Place::Storage => self.data.storage_open(),
            Place::UsbDrive => self.usb_drive == Some(UsbDrive::Shown),
        }
    }

    /// Whether a network is joined and has given an address.
    pub fn online(&self) -> bool {
        matches!(&self.wlan, Some(Wlan { joined: Some(j), .. }) if matches!(j.stage, Joining::Connected(_)))
    }

    /// The newest system the update server told of.
    pub fn newest(&self) -> Option<&Release> {
        match &self.check {
            Check::Answered(Some(r)) => Some(r),
            _ => None,
        }
    }

    /// Whether the full package is being downloaded.
    pub fn downloading(&self) -> bool {
        self.download.as_ref().is_some_and(|d| d.outcome.is_none())
    }

    /// Skyward's newest release, as GitHub told of it.
    pub fn skyward_newest(&self) -> Option<&Newest> {
        match &self.skyward_check {
            SkywardCheck::Answered(n) => Some(n),
            _ => None,
        }
    }

    /// Whether Skyward is being updated.
    pub fn updating_skyward(&self) -> bool {
        self.skyward_job.as_ref().is_some_and(|j| j.outcome.is_none())
    }

    /// What the list open under the file manager's round button offers in
    /// the folder shown, from the top: having its entries ticked, where it
    /// lists any and none is picked already, making a folder or a file in
    /// it, the orders its entries can go in, and whether hidden ones show.
    pub fn folder_menu_items(&self) -> Vec<Action> {
        let listed = self.files.entries.as_ref().is_ok_and(|entries| !entries.is_empty());
        let tick = (listed && self.clip.is_none()).then_some(Action::TickEntries);
        let orders = if listed { &Self::ORDERS[..] } else { &[] };
        tick.into_iter().chain([Action::NewFolder, Action::NewFile]).chain(orders.iter().copied()).chain([Action::ToggleHidden]).collect()
    }

    /// The orders the list open under a folder's round button offers, the
    /// only choices it has where a file to install is chosen.
    pub const ORDERS: [Action; 4] =
        [Action::Sort(SortBy::Name), Action::Sort(SortBy::Modified), Action::Sort(SortBy::Size), Action::Sort(SortBy::Kind)];

    /// What the list open under the editor's round button offers, from
    /// the top: going to a line, selecting all the text, and putting in what
    /// was cut or copied, once something was; then wrapping its lines, its
    /// type larger and smaller, and the page of its details.
    pub fn editor_menu_items(&self) -> Vec<EditAct> {
        let paste = self.text_clip.is_some().then_some(EditAct::Paste);
        let look = [EditAct::Wrap, EditAct::Larger, EditAct::Smaller, EditAct::Details];
        [EditAct::Goto, EditAct::SelectAll].into_iter().chain(paste).chain(look).collect()
    }

    /// What the list open under the terminal's round button offers, from
    /// the top: putting in what was copied, once something was, selecting
    /// all the screen holds, setting its type larger or smaller, letting go
    /// of what was written, and starting the shell again.
    pub fn terminal_menu_items(&self) -> Vec<TermAct> {
        let paste = self.text_clip.is_some().then_some(TermAct::Paste);
        paste.into_iter().chain([TermAct::SelectAll, TermAct::Larger, TermAct::Smaller, TermAct::Clear, TermAct::Restart]).collect()
    }

    /// Whether the phone has the page `screen`: the WLAN page where the
    /// recovery brings the phone's WLAN up, and updating Skyward where the
    /// phone also keeps its recovery in a partition of each slot.
    pub fn offers(&self, screen: Screen) -> bool {
        match screen {
            Screen::Wlan => self.wlan.is_some(),
            Screen::SkywardUpdate => self.wlan.is_some() && self.recovery_partitions,
            Screen::Systems => self.dual_boot,
            _ => true,
        }
    }
}
