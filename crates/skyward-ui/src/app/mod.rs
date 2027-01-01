//! The recovery's pages as one machine: what it holds, what touches, keys
//! and the clock do to it, and what it asks of the runtime in return. Each
//! page's own types, methods and tests are in the module named for it.

use crate::canvas::{Canvas, Run};
use crate::charge;
use crate::color::{mix, Rgba};
use crate::editor::{self, EditAct, EditKey, EditPart, Editor, Under};
use crate::files::{self, FileType};
use crate::fling::{Fling, Tracker};
use crate::fmt;
use crate::focus::{self, Group, Spot, Stop};
use crate::font::Fonts;
use crate::geom::Rect;
use crate::glow::{self, GlowClock};
use crate::lang::{same, Lang, Text};
use crate::line::Line;
use crate::motion::{self, Spring};
use crate::pages::{self, Band, Ctx};
use crate::sprite::{Blurs, Sprite};
use crate::search;
use crate::select;
use crate::settings::Settings;
use crate::term::{self, Term, TermAct, TermKey, TermPart};
use crate::texts;
use crate::theme::Theme;
use crate::widgets::{self, Bar, Bolt, Cap, Layer, WlanMark};
use skyward_info::DeviceInfo;
use skyward_install::{Candidate as FlashCandidate, Event, ImageKind, Outcome, Place as FlashPlace, Reflash, Refusal, Stage, Target as FlashTarget};
use skyward_net::download::{Failure, Progress};
use skyward_net::github::{Build, Newest};
use skyward_net::release::{Release, Unanswered};
use skyward_net::saved::{Saved, SavedNetworks, SSID_MAX};
use skyward_net::supplicant::Security;
use skyward_net::wlan::{Joined, Network, Power, Stage as Joining, Traffic, Wlan};
use skyward_systems::{Other, Overview, Who};
use skyward_vab::{BootSlots, Hold, Slot, SnapshotState, Standing};
use std::borrow::Cow;
use std::collections::BTreeSet;

mod act;
mod backup;
mod brightness;
mod decrypt;
mod draw;
mod editing;
mod entry;
mod filesystem;
mod frame;
mod input;
mod install;
mod keys;
mod manager;
mod mount;
mod nav;
mod order;
mod power;
mod prefs;
mod reboot;
mod relabel;
mod scroll;
mod skyward;
mod state;
mod systems;
mod split;
mod terminal;
#[cfg(test)]
mod testing;
mod typing;
mod update;
mod wipe;
mod wlan;

pub use backup::*;
pub use brightness::*;
pub use decrypt::*;
pub use editing::TextChoice;
use editing::Grasp;
pub use entry::*;
pub use filesystem::*;
pub use frame::*;
pub use install::*;
pub use manager::*;
pub use mount::*;
pub use order::*;
pub use prefs::*;
pub use reboot::*;
pub use relabel::*;
pub use skyward::*;
pub use state::*;
pub use systems::*;
pub use terminal::*;
pub use update::*;
pub use wipe::*;
pub use wlan::*;

/// The pages of the recovery.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Screen {
    Decrypt,
    Home,
    Settings,
    Reboot,
    Wipe,
    /// A factory reset: what it leaves of internal storage, what it erases
    /// and what stays.
    FactoryReset,
    /// Mounting and unmounting the slot's partitions.
    Mount,
    Install,
    /// A place's folders and the files in them that can be installed, to
    /// choose one.
    Choose(Place),
    /// Installing a package, which the computer sends with `adb sideload`
    /// or which is a file chosen in a place, and how it went.
    Installing,
    About,
    Specs,
    /// How long the screen stays on with nothing touched.
    ScreenOff,
    /// Finding a feature or partition by name, typed on the screen's own
    /// keyboard.
    Search,
    Backup,
    /// The backups found, to restore one.
    Restore,
    /// One backup, and what to restore from it.
    RestoreBackup,
    /// A backup's name and note, typed on the screen's keyboard: those of
    /// the one the backup page is about to make, or of the one the restore
    /// page shows.
    BackupName,
    /// Backing up or restoring under way, and how it ended.
    BackupJob,
    /// Tools for the experienced: files, a terminal, the logs.
    Advanced,
    Files,
    /// One file, and what can be done with it.
    FileInfo,
    /// The permission bits of the entry the file page shows, a switch each.
    Permissions,
    /// A text file, read, changed on the screen's keyboard and saved.
    Editor,
    /// The encoding of the file the editor shows, its line endings, and how
    /// much text it holds.
    TextDetails,
    /// The file the editor shows has changes not saved, and is about to
    /// be left: whether to save them first is the user's to choose.
    Unsaved,
    Terminal,
    /// Giving the data partition's files the SELinux labels the installed
    /// system's rules give them: what it does and a swipe to start, then
    /// how far it has come and how it ended.
    Relabel,
    /// The partitions whose filesystems can be repaired or made afresh as
    /// another.
    Filesystems,
    /// One of them: what it holds, and what to do to it, with a swipe to
    /// do it.
    Filesystem,
    /// Work on whole partitions under way, and how it ended: the
    /// filesystem page's, or what the system asked for before the recovery
    /// started.
    PartWork,
    Language,
    /// Whether the clock keeps the installed system's time zone, and the
    /// parts of the world to choose one from.
    TimeZone,
    /// The time zones of one part of the world.
    TimeZones(Region),
    /// Saving the logs, as a bug report asks for them.
    Logs,
    /// Where an update the system installed stands, and merging it into
    /// the slot it went to.
    Update,
    /// Skyward's newest release, and updating to it: its build for the
    /// phone downloaded and written into the recovery partitions.
    SkywardUpdate,
    /// Skyward's own licence.
    License,
    /// The interface typeface and the terms it is used under.
    FontLicense,
    /// Which slot the phone starts from next.
    Slot,
    /// The installed system and the one Skyward installed beside it: which
    /// of them starts, switching between them, and taking the other away.
    Systems,
    /// The phone's own fastbootd serving the computer's fastboot, and where
    /// to go from it. Its only page, worked with the keys: the partitions
    /// the touchscreen runs from are left out while fastbootd rewrites
    /// super.
    Fastboot,
    /// Erasing what the system asked to erase before the recovery started,
    /// all user data or the cache alone: how far it has come, and where to
    /// go if it stops.
    Erase,
    /// The system could not start Android and asks whether to erase all
    /// user data, which may be what keeps it from starting.
    CantStart,
    /// Something the system asked of the recovery that it does not do.
    Unhandled,
    /// A new name for the entry the file page shows, typed on the screen's
    /// keyboard.
    Rename,
    /// The name of a folder to make in the folder the file manager shows,
    /// typed on the screen's keyboard.
    NewFolder,
    /// The name of a file to make there and open in the editor, typed on
    /// the screen's keyboard.
    NewFile,
    /// The folder an entry is copied or moved to already holds that name;
    /// what to do is the user's to choose.
    Clash,
    /// Copying, moving or deleting under way, and how it ended.
    FileJob,
    /// The entries ticked in the file manager, about to be deleted: how
    /// many, and a swipe to confirm.
    DeleteEntries,
    /// The WLAN switch, the network chosen and how joining it goes, and
    /// the networks in range.
    Wlan,
    /// The password of the network chosen, typed on the screen's keyboard.
    WlanPassword,
    /// The network joined, and the address and the rest it gave.
    WlanNetwork,
    /// A network added by hand: its name, how it is protected and its
    /// password, typed on the screen's keyboard.
    WlanAdd,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Confirm {
    Reboot,
    /// Restart to emergency download, which the reboot page asks for apart
    /// from every other place it restarts to.
    Edl,
    Wipe,
    Flash,
    Backup,
    Restore,
    /// Start next from the slot chosen on the slot page.
    Slot,
    /// Carry out the factory reset its page has set.
    FactoryReset,
    /// Delete the entry the file page shows.
    DeleteEntry,
    /// Delete the entries ticked in the file manager.
    DeleteEntries,
    /// Delete the backup the restore page shows.
    DeleteBackup,
    /// Install the update that waits to be agreed to.
    Install,
    /// Install an update that erases all user data after it.
    InstallWipe,
    /// Run the install script of the zip that waits to be agreed to.
    RunScript,
    /// Merge the update that waits in the slot the phone runs from.
    Merge,
    /// Give the data partition's files the SELinux labels the installed
    /// system's rules give them.
    Relabel,
    /// Do to the partition the filesystem page shows what it chose.
    Filesystem,
    /// Switch to the system picked on the systems page, and restart into
    /// it.
    SwitchSystem,
    /// Take the other system away.
    RemoveSystem,
    /// Install the system the installer holds with the room chosen.
    InstallSystem,
}

/// What a control does when touched.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Open(Screen),
    /// Leave the decrypt page for the page it was opened from; the page
    /// the recovery started on, for the home page without keeping it
    /// behind.
    Skip,
    /// Try opening the data partition again, after it did not open.
    OpenData,
    Back,
    Theme { dark: bool },
    Toggle(Switch),
    RebootTarget(usize),
    /// Choose or leave out what the wipe page erases.
    WipeItem(Wipe),
    /// Choose what a factory reset leaves of internal storage.
    ResetKeep(Keep),
    /// A slider's track: touching or dragging it sets the slider's level.
    Slider(Slider),
    /// Mount or unmount the mount page's partition at this index.
    MountToggle(usize),
    /// A swipe-to-confirm track; dragging the knob to the far end confirms.
    Confirm(Confirm),
    /// The pattern grid on the unlock page.
    Pattern,
    /// Start receiving a package over USB.
    Sideload,
    /// Send the image to one of the partitions it fits.
    FlashPartition(usize),
    /// Send the image to these slots.
    FlashSlots(Pick),
    /// Leave the recovery for this target at once.
    RebootTo(Target),
    /// Stop fastboot and bring the recovery's own pages up, without
    /// restarting.
    EnterRecovery,
    /// Leave what the system asked of the recovery for the recovery's own
    /// pages.
    Dismiss,
    /// Keep the screen on for this choice in [`SCREEN_OFF`].
    ScreenOff(usize),
    /// Keep the time zone at this place in [`TIME_ZONES`].
    TimeZone(usize),
    /// Speak this language.
    Language(Lang),
    /// Tick or untick a part of the backup, by its place in
    /// [`BACKUP_PARTS`].
    BackupPart(usize),
    /// Send the backup to this place.
    BackupTo(Place),
    /// Open a backup found, by its place in the list, to restore it.
    OpenBackup(usize),
    /// Tick or untick a part of the backup being restored.
    RestorePart(usize),
    /// Open the page a backup's name and note are typed on, the keyboard
    /// typing into this one of them: for the backup about to be made, on
    /// the backup page, and for the one shown, on the restore page.
    NameBackup(BackupField),
    /// Type into this field of the page that names a backup.
    TypeIntoBackup(BackupField),
    /// Stop backing up, or checking a backup before it is restored.
    StopBackup,
    /// Tick or untick a log to export, by its place in [`LOGS`].
    LogPart(usize),
    /// Save the logs to the temporary folder, or to internal storage.
    LogsTo(usize),
    /// Save the logs ticked where they are to go.
    ExportLogs,
    /// Pick this slot to start next; a swipe then switches to it.
    PickSlot(Slot),
    /// Pick this system to start next; a swipe then switches to it.
    PickSystem(Who),
    /// Give the root of the system being installed the size at this place
    /// in those offered.
    SystemSize(usize),
    /// A key of the on-screen keyboard.
    Type(Cap),
    /// A part of the terminal page: one of its own keys, something done with
    /// the screen, a handle of the selection, or the mark that scrolls it.
    Term(TermPart),
    /// A part of the editor page: a key of its rows above the keyboard, a
    /// handle of the selection, or another of its controls.
    Edit(EditPart),
    /// Empty the search field.
    ClearSearch,
    /// Leave the search, by the round button beside its field.
    CloseSearch,
    /// Open the file manager's entry at this place in the folder: a folder
    /// to look in, a text file to edit, or what can be done with any other.
    OpenEntry(usize),
    /// Open the terminal in the folder the file manager shows.
    TerminalHere,
    /// Open the entry at this place in a place's folder: a folder to look
    /// in, or the file to install.
    ChooseEntry(usize),
    /// Go up to the folder this many levels below the top of the list
    /// shown, by its place in the path shown over the list.
    OpenAncestor(usize),
    /// Pick the entry the file page shows to copy or move, and look for
    /// where it goes.
    PickEntry(FileOp),
    /// Open the list of what can be done in the folder the file manager
    /// shows, under the round button that opens it.
    OpenFolderMenu,
    /// Have the file manager's entries ticked, to copy, move or delete
    /// several at once.
    TickEntries,
    /// Work out the checksums of the file the file page shows.
    SumEntry,
    /// List the entries of folders by this, or the other way round where
    /// they are already.
    Sort(SortBy),
    /// List hidden entries in the file manager, or leave them out.
    ToggleHidden,
    /// Open the page a folder to make in the folder shown is named on.
    NewFolder,
    /// Open the page a file to make in the folder shown is named on.
    NewFile,
    /// Tick the entry at this place in the folder, or take its tick away.
    TickEntry(usize),
    /// Tick every entry of the folder, or none once all are.
    TickAll,
    /// Pick the entries ticked to copy or move, and look for where they
    /// go.
    PickTicked(FileOp),
    /// Open the page that asks before the entries ticked are deleted.
    DeleteTicked,
    /// Copy or move the entries picked into the folder shown.
    Paste,
    /// Put the entries picked down again.
    Unpick,
    /// Give the entry the file page shows a new name.
    RenameEntry,
    /// Open the file the file page shows to edit it.
    EditEntry,
    /// Install the file the file page shows.
    InstallEntry,
    /// Write the file the editor page shows as it now stands.
    SaveText,
    /// Leave the file the editor shows with its changes not saved: after
    /// saving them, or without them.
    LeaveEditor { save: bool },
    /// Open the list of what this of the text can be, on the page of its
    /// details, and take the choice at this place of the list open there.
    ChooseText(TextChoice),
    PickText(usize),
    /// Open the page of the permissions of the entry the file page shows.
    OpenPermissions,
    /// Turn this permission bit of the entry the file page shows on or off.
    ModeBit(u32),
    /// Ask to delete the entry the file page shows, or the backup the
    /// restore page shows; a swipe then confirms.
    AskDelete,
    /// How to go on when a name is taken where an entry goes.
    Resolve(ClashChoice),
    /// Stop giving the data partition's files their labels.
    StopRelabel,
    /// Open the page of the filesystem page's partition at this place.
    OpenFilesystem(usize),
    /// Choose what to do to the partition that page shows.
    ChooseFs(FsChoice),
    /// Stop copying, moving or deleting.
    StopJob,
    /// Join the network at this place in the list of those in range, with
    /// the password kept for it where it was joined before, or open the
    /// page of the one joined.
    JoinNetwork(usize),
    /// Open the details of the network at this place in the list of those
    /// in range.
    NetworkDetails(usize),
    /// Open the details of the network at this place among those kept, one
    /// that is not in range.
    SavedDetails(usize),
    /// The network chosen: its password again once refused, its details
    /// otherwise.
    OpenJoined,
    /// Open the details of the network chosen, however joining it goes.
    JoinedDetails,
    /// Leave the network joined, which stays kept, and is not joined by
    /// itself again until the recovery starts anew.
    LeaveNetwork,
    /// Keep the network the details page shows no longer, and leave it
    /// where it is the one joined.
    ForgetNetwork,
    /// Look for the networks in range again.
    Rescan,
    /// Open the page that adds a network by hand.
    AddNetwork,
    /// Type into this field of the page that adds a network.
    TypeInto(Field),
    /// The field of a page that has one: a finger on its text puts the
    /// cursor there.
    Caret,
    /// Open the protections a network added by hand can have.
    ChooseSecurity,
    /// Take this protection, and close the list.
    PickSecurity(Security),
    /// Close the list open over the page, choosing nothing.
    CloseChoices,
    /// Ask the update server for the newest system.
    CheckUpdate,
    /// Download the newest system's full package, or carry on downloading
    /// it.
    Download,
    StopDownload,
    /// Install the full package downloaded.
    InstallDownloaded,
    /// Ask GitHub for Skyward's newest release.
    CheckSkyward,
    /// Download the newest release's build for the phone and write it into
    /// the recovery partitions.
    UpdateSkyward,
    /// Stop downloading the build.
    StopSkywardUpdate,
    /// A control whose work is not wired up yet; touching it says so.
    Unavailable(&'static str),
}

/// What a finger on the glass does, in screen pixels: the finger by the
/// number the panel follows it under from when it comes down until it
/// lifts, then where it is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Touch {
    Down(u32, f32, f32),
    Move(u32, f32, f32),
    Up(u32),
}

impl Touch {
    /// The finger's number.
    pub fn finger(self) -> u32 {
        match self {
            Touch::Down(finger, ..) | Touch::Move(finger, ..) | Touch::Up(finger) => finger,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Power,
    VolumeUp,
    VolumeDown,
    Back,
}

/// Where a screenshot went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shot {
    /// Into the gallery's screenshots, in the owner's shared storage.
    Album,
    /// Into the recovery's own memory, to go into the gallery's once the
    /// owner's storage opens.
    Held,
}

/// An interaction with its own haptic waveform.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HapticScene {
    Click,
    Key,
    Back,
    Switch,
    Slider,
    LongPress,
    ScreenOff,
}

/// Work the runtime carries out on the UI's behalf.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    Reboot(Target),
    /// A short tap of the vibration motor.
    Haptic,
    /// Feedback for a specific interaction on phones with a haptic profile.
    HapticScene(HapticScene),
    /// Feedback as the power key turns the screen off.
    Ticks,
    /// Save what the panel shows as a picture: into the gallery's
    /// screenshots in the owner's shared storage where `storage` says it is
    /// open, and otherwise held until it is, telling how it went with
    /// [`App::screenshot_saved`].
    Screenshot { storage: bool },
    /// Offer internal storage to a computer over USB, or stop.
    FileTransfer(bool),
    /// Load the WLAN driver and bring the chip up before the WLAN is asked for.
    WlanPreheat,
    /// Give a computer connected over USB a root shell over adb, or stop.
    Adb(bool),
    /// Start receiving a package over USB.
    Sideload,
    /// Start installing the file at this path from the top of a place,
    /// telling how it goes as [`Effect::Sideload`] does.
    InstallFile(Place, String),
    /// Start installing the file at this full path, opened in the file
    /// manager, telling how it goes as [`Effect::Sideload`] does.
    InstallPath(String),
    /// Write the image the installer holds to `partition`, which lies in
    /// `place`, in the slots `pick` means there.
    Flash { partition: String, place: FlashPlace, pick: Pick },
    /// Stop waiting for the computer, for where an image goes, or for an
    /// update to be agreed to.
    Cancel,
    /// Read the slot's partitions for the mount page, which has just opened.
    ReadMounts,
    /// Read what the boot control holds of the slots, telling it with
    /// [`App::set_boot_slots`].
    ReadSlots,
    /// Have the bootloader start this slot next, telling how it went with
    /// [`App::slot_switched`].
    SetSlot(Slot),
    /// Read the systems for the systems page, telling them with
    /// [`App::set_systems`].
    ReadSystems,
    /// Write this system's boot set into the boot partitions and restart
    /// into it, telling of a switch that did not go with
    /// [`App::systems_work_failed`].
    SwitchSystem(Who),
    /// Take the other system away, telling how it went with
    /// [`App::set_systems`] or [`App::systems_work_failed`].
    RemoveSystem,
    /// Install the system the installer holds with a root of `size` bytes.
    InstallSystem { size: u64 },
    /// Mount the slot's partition with this base name, such as `system`.
    Mount(String),
    /// Unmount the slot's partition with this base name.
    Unmount(String),
    /// List the folder at this path for the file manager.
    ReadDir(String),
    /// Look up what the file page tells of the entry at this path beside
    /// what its folder lists, telling it with [`App::file_inspected`], and
    /// measure a folder, telling that with [`App::folder_measured`].
    Inspect { path: String, folder: bool },
    /// Work out the checksums of the file at this path, telling them with
    /// [`App::file_summed`].
    SumFile(String),
    /// List the folder at this path from the top of a place, to choose a
    /// file to install in, telling what it holds with [`App::set_place`].
    ReadPlace(Place, String),
    /// Open the data partition as far as it opens with nothing a user
    /// knows, telling what waits with [`App::data_waiting`] or why it did
    /// not open with [`App::data_failed`].
    OpenData,
    /// Open the own files of `user` with what they entered at their screen
    /// lock, telling what still waits with [`App::data_waiting`] or why it
    /// did not open with [`App::unlock_failed`]; a wait the phone's secure
    /// hardware told the length of is kept, and told again with
    /// [`App::held_off`] as the recovery starts and as the phone wakes.
    Unlock { user: u32, code: String },
    /// Hand the USB port back from fastboot to adb, bring up what the
    /// recovery runs from the slot's partitions, then show its pages with
    /// [`App::enter_recovery`].
    EnterRecovery,
    /// Carry out a factory reset that leaves `keep` of internal storage
    /// and, with `systems`, the second system, telling how it goes with
    /// [`App::erase_at`] and [`App::erase_ended`].
    FactoryReset { keep: Keep, systems: bool },
    /// Erase what the wipe page has chosen, telling how it goes with
    /// [`App::erase_at`], [`App::erase_progress`] and [`App::erase_ended`].
    Wipe(Vec<Wipe>),
    /// Measure what each part of the data partition takes and tell which
    /// update holds a factory reset back, with [`App::wipe_measured`],
    /// [`App::wipe_others`], [`App::wipe_modules`] and
    /// [`App::reset_held`].
    MeasureWipe,
    /// Install the update held for the user to agree to.
    Install,
    /// Forget what the system asked of the recovery, so that the next start
    /// goes where its reboot reason says.
    Dismiss,
    /// End the terminal page's shell, with whatever holds its terminal, and
    /// start another as [`Effect::StartShell`] does.
    RestartShell(String),
    /// Start a shell for the terminal page in this folder, on a screen of
    /// the size [`App::term_size`] gives, telling of it with
    /// [`App::term_started`].
    StartShell(String),
    /// Have the terminal page's shell go to this folder if it waits for a
    /// command; one running a command is left to it, and [`App::report`]
    /// says so.
    ShellTo(String),
    /// Send these bytes to the shell, as typed.
    TermInput(Vec<u8>),
    /// The terminal page's screen now holds this many rows and columns: tell
    /// the shell and what it runs.
    TermSize { rows: u16, cols: u16 },
    /// Copy or move entries into a folder; with no choice made yet, names
    /// taken there are told with [`App::file_clash`] instead of going on.
    Paste { op: FileOp, paths: Vec<String>, into: String, clash: Option<ClashChoice> },
    /// Give an entry a new name; how it went comes back with
    /// [`App::renamed`].
    Rename { path: String, name: String },
    /// Make a folder of this name in the folder `into`; how it went comes
    /// back with [`App::folder_made`], after the folder is listed again.
    MakeFolder { into: String, name: String },
    /// Make an empty file of this name in the folder `into`; how it went
    /// comes back with [`App::file_made`], after the folder is listed
    /// again.
    MakeFile { into: String, name: String },
    /// Give an entry these permission bits; how it went comes back with
    /// [`App::mode_set`].
    SetMode { path: String, mode: u32 },
    /// Read the file at this path to edit it, as much as
    /// [`editor::MAX_BYTES`] and one byte more, telling what it holds with
    /// [`App::text_opened`].
    OpenText(String),
    /// Write `bytes` as the contents of the file at `path`, which keeps
    /// what it has beside them; how it went comes back with
    /// [`App::text_saved`].
    SaveText { path: String, bytes: Vec<u8> },
    /// Delete entries, folders whole.
    Delete(Vec<String>),
    /// Stop the work on files under way.
    StopJob,
    /// Give the data partition's files the SELinux labels the installed
    /// system's rules give them, telling how it goes with
    /// [`App::relabel_started`], [`App::relabel_progress`] and
    /// [`App::relabel_ended`].
    Relabel,
    /// Stop giving the data partition's files their labels.
    StopRelabel,
    /// Read the partitions for the filesystem page, which has just opened,
    /// telling them with [`App::set_filesystems`].
    ReadFilesystems,
    /// Do `action` to the filesystem page's partition by its name, telling
    /// how it goes with [`App::part_work_started`], [`App::part_listed`],
    /// [`App::part_at`], [`App::part_ended`] and [`App::part_work_ended`];
    /// making the data partition afresh as another filesystem is a factory
    /// reset, which tells as erasing tells.
    Filesystem { name: String, action: FsAction },
    /// Save the logs chosen, with what is known of the phone, into a
    /// folder of their own in internal storage or the temporary folder,
    /// saying where with [`App::report`].
    ExportLogs { logs: Vec<Log>, storage: bool },
    /// Look which of the logs that are not always there the phone has
    /// now, telling with [`App::set_log_sources`].
    ReadLogSources,
    /// Back up the parts ticked, by their place in [`BACKUP_PARTS`], into
    /// a folder of their own in `place`, called `name` with `note` noted of
    /// it where they were typed, telling how it goes with
    /// [`App::backup_started`], [`App::backup_plan`], [`App::backup_at`]
    /// and [`App::backup_ended`].
    Backup { parts: [bool; 5], place: Place, compress: bool, verify: bool, name: Option<String>, note: Option<String> },
    /// Restore the parts ticked of the backup in the folder `name` of
    /// `place`, telling how it goes as a backup does.
    Restore { place: Place, name: String, parts: [bool; 5] },
    /// Look for backups in the places that can be read, telling what is
    /// found with [`App::set_backups`].
    FindBackups { storage: bool, usb: bool },
    /// Delete the backup in the folder `name` of `place`, telling how it
    /// went with [`App::backup_deleted`].
    DeleteBackup { place: Place, name: String },
    /// Call the backup in the folder `folder` of `place` `name` and note
    /// `note` of it, either none for a backup with none, telling how it
    /// went with [`App::backup_named`]. Its folder keeps its name.
    NameBackup { place: Place, folder: String, name: Option<String>, note: Option<String> },
    /// Stop the backup under way, or the check before a restore.
    StopBackup,
    /// Read where the update stands, telling it with [`App::set_update`].
    ReadUpdate,
    /// Turn the WLAN on or off; how it stands comes back with
    /// [`App::set_wlan`].
    Wlan(bool),
    ScanWlan,
    /// Join a network, one that was `hidden` from the scans as it was
    /// joined before among them; once it is joined, what it was joined
    /// with comes back with [`App::wlan_joined`].
    JoinWlan { ssid: Vec<u8>, name: String, security: Security, password: Secret, hidden: bool },
    LeaveWlan,
    /// Ask the update server for the newest system, telling what it
    /// answered with [`App::update_checked`].
    CheckUpdate,
    /// Download `release`'s full package into [`DOWNLOADS`], telling how it
    /// goes with [`App::download_progress`] and [`App::download_ended`].
    Download(Release),
    StopDownload,
    /// Ask GitHub for Skyward's newest release, telling what it answered
    /// with [`App::skyward_checked`].
    CheckSkyward,
    /// Download `build` and write it into the recovery partitions, telling
    /// how it goes with [`App::skyward_progress`] and
    /// [`App::skyward_ended`].
    UpdateSkyward(Build),
    StopSkywardUpdate,
    /// Merge the update that waits in the slot the phone runs from,
    /// telling how it goes with [`App::set_update`].
    Merge,
}

enum Drag {
    Idle,
    /// Finger down and not yet past the touch slop. `edge` is set when the
    /// press began at a screen edge (true for the left one).
    /// `at` is when it came down: held long enough over an entry of the file
    /// manager, it opens what can be done with that entry.
    Press { x: f32, y: f32, action: Option<Action>, edge: Option<bool>, at: u64 },
    /// A press held long enough to have done its work; nothing it does
    /// counts until it lifts.
    Held,
    Scroll { last: f32 },
    /// Swiping in from a screen edge, the finger now `x` across; the cue
    /// keeps to height `cy`, set by where the swipe began. Past the
    /// threshold, lifting goes back.
    Edge { start: f32, from_left: bool, armed: bool, x: f32, cy: f32 },
    Slider(Slider, Rect),
    Confirm { which: Confirm, track: Rect, grab: f32 },
    /// Scrolling a terminal's screen back through what the shell wrote,
    /// `carry` being the part of a row not yet scrolled.
    History { last: f32, carry: f32, pitch: f32 },
    /// Scrolling the install script's output inside its box, the finger
    /// last at `last`, `max` being how far back its lines go, and the
    /// screen rows the box draws for a partial repaint.
    Output { last: f32, max: f32, rows: (u32, u32) },
    /// Scrolling the editor's text, the finger last at `last`: down and up,
    /// or across where `across` says so; neither yet, until the finger has
    /// gone far enough to tell.
    Pan { last: (f32, f32), across: Option<bool> },
    /// Setting the terminal's or the editor's type larger or smaller with a
    /// second finger, `other`, now at `at`: how far apart the two were as it
    /// came down, and the type size then.
    Pinch { other: u32, at: (f32, f32), span: f32, from: u8 },
    /// Moving `what` of the editor's or the terminal's text, as an end of
    /// the selection by its handle: how far the finger is from the middle
    /// of the row's end it holds, where it came down, where it is on the
    /// page, whether it has gone anywhere yet, and when the text next
    /// scrolls under a finger held past the edge of the card.
    Handle { what: Grasp, off: (f32, f32), from: (f32, f32), at: (f32, f32), moved: bool, next: u64 },
    /// Dragging the mark that shows how far through its text the editor's or
    /// the terminal's view stands, held `grab` below the mark's top.
    Thumb { grab: f32 },
    /// Moving a field's cursor along its text: the field as the page
    /// showed it when the finger came down, where the finger is across
    /// the page, which way the field has text out of sight past the end
    /// the finger is beyond (true for before what it shows), and when
    /// the cursor next moves on a character that way.
    Caret { field: widgets::TextBox, x: f32, past: Option<bool>, next: u64 },
    Pattern,
    /// A finger that landed just after the panel lit; nothing it does
    /// counts until it lifts.
    Waking,
}

/// What glides on after a flick, and how far it has got.
#[derive(Clone, Copy)]
enum Glide {
    /// The terminal's screen: its rows' height, and how many rows it has
    /// scrolled so far.
    Rows { fling: Fling, pitch: f32, rows: isize },
    /// The editor's text, down and up or across, and how many pixels it has
    /// gone so far.
    Text { fling: Fling, across: bool, gone: f32 },
}

impl Glide {
    fn fling(&self) -> &Fling {
        match self {
            Glide::Rows { fling, .. } | Glide::Text { fling, .. } => fling,
        }
    }
}

/// A finger on a key of the on-screen keyboard or of the row above it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct KeyHold {
    finger: u32,
    /// The key, where on the glass it answered as the finger came down,
    /// and the page it is on.
    action: Action,
    rect: Rect,
    screen: Screen,
    /// Where the finger came down, and the screen edge it came down at
    /// (true for the left one) while a swipe in from there goes back.
    x: f32,
    y: f32,
    edge: Option<bool>,
    stage: KeyStage,
}

/// How far a key under a finger has come.
#[derive(Clone, Copy, Debug, PartialEq)]
enum KeyStage {
    /// To type as the finger lifts, or as another finger comes down on a
    /// key; a key that repeats types at `repeat` with the finger still on
    /// it.
    Waiting { repeat: Option<u64> },
    /// A key that repeats, held long enough: it types again at `next`.
    Repeating { next: u64 },
    /// Shift or Ctrl held down for the keys other fingers type: whether it
    /// was on as the finger came down, and whether a key has been typed
    /// with it.
    Modifier { was: bool, chorded: bool },
    /// The finger slid off it before it typed, and it types nothing. One
    /// going on along the editor's keys still turns their page.
    Left,
    /// Nothing more comes of it: it has typed, or its finger went on to do
    /// something else.
    Spent,
}

/// Where the keys are on a page.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Focus {
    /// Nowhere yet: the first control in view lights once the keys work
    /// the page.
    Unset,
    /// On no control, none showing where the keys scrolled the page.
    Off,
    /// On this control, as it was when the page was last drawn.
    On(Spot),
}

/// Which pane of a split view currently holds hardware-key focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Pane {
    Sidebar,
    Detail,
}

/// A button held down, and what holding it does.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Press {
    /// A volume key, moving the light down the page or up it, and again at
    /// `next`.
    Volume { down: bool, next: u64 },
    /// The power key on the control lit in `pane`, from `at`, which it works
    /// as it comes up; held long enough over an entry of the file manager, it
    /// opens what can be done with the entry, as a long press does.
    Power { pane: Pane, spot: Spot, at: u64 },
    /// The power key on a swipe-to-confirm control, whose knob slides along
    /// its track at `track` from `at` while the key is held; let go once
    /// it has slid far enough, the control confirms.
    Slide { which: Confirm, track: Rect, at: u64 },
    /// Done with: nothing more comes of it until it is let go.
    Spent,
}

const TOAST_MS: u64 = 2000;
/// How long a text field's cursor shows and then hides, as the stock
/// fields blink it.
const BLINK_MS: u64 = 500;
/// The spring the home page's search bar moves to the search page's field
/// on, and back: critically damped, fitted to frames of the stock settings
/// on a Xiaomi 17 Ultra.
const MORPH_PERIOD: f32 = 0.292;
/// Along the move, from 0 at the home page to 1 at the search page: where
/// the large title has faded away, and the stretch over which the button
/// leaving the search comes in.
const MORPH_TITLE_GONE: f32 = 0.6;
const MORPH_CANCEL: (f32, f32) = (0.45, 0.95);
/// How blurred that button is as it starts to show, in dp.
const MORPH_CANCEL_BLUR_DP: f32 = 8.0;
/// When what the search page shows under its field comes in after the move
/// starts, and how long it takes, in ms.
const MORPH_BODY_MS: (u64, u64) = (380, 120);
/// A row a finger lands on starts darkening this long after, as the stock
/// settings' rows do; a finger moving on before then scrolls the page, and
/// the row never shows pressed.
const ROW_PRESS_DELAY_MS: u64 = 90;
/// The spring a row held down darkens on, and fades back on once let go:
/// critically damped, fitted to frames of the stock settings on a Xiaomi
/// 17 Ultra.
const ROW_PRESS_PERIOD: f32 = 0.18;
/// A row let go before it showed pressed shows pressed from the lift this
/// long, as Android shows a quick tap.
const QUICK_TAP_MS: u64 = 64;
/// A page opening slides in on a critically damped spring of this period,
/// set off already moving this fast, in screen widths a second; a page
/// going back slides off on a spring of this period, from rest. Both fitted
/// to frames of the stock settings on a Xiaomi 17 Ultra.
const OPEN_PERIOD: f32 = 0.37;
const OPEN_SPEED: f32 = 2.94;
const BACK_PERIOD: f32 = 0.393;
/// While a page in front covers it wholly, the page behind stands this far
/// left, in screen widths, darkened this much.
const BEHIND_SHIFT: f32 = 0.25;
const BEHIND_DIM: f32 = 0.47;
/// The most lines of what an install script shows that its page keeps,
/// the latest; the log keeps them all.
const SCRIPT_LINES: usize = 500;
/// How long a finger rests on an entry, or on the editor's text, before
/// it counts as held, as the system's long press does.
const LONG_PRESS_MS: u64 = 400;
/// A second tap on the editor's text this soon after the first, and this
/// near it, selects the word there.
const DOUBLE_TAP_MS: u64 = 300;
const DOUBLE_TAP_DP: f32 = 16.0;
/// How often the editor's text scrolls under what a finger holds past the
/// edge of the card.
const TEXT_SCROLL_MS: u64 = 16;

/// How many files the editor keeps the place in of.
const STOOD: usize = 50;

/// How much larger or smaller a choice of the list sets the editor's or the
/// terminal's type, in dp.
const TEXT_STEP_DP: u8 = 2;

/// How far along the editor's keys a finger on one goes to turn their page.
const KEY_SWIPE_DP: f32 = 24.0;

/// How often the terminal's screen scrolls a row under a handle of the
/// selection held past the card's first or last row.
const HANDLE_SCROLL_MS: u64 = 60;
/// How often a field's cursor moves on a character under a finger held
/// past the end of the field, where the field has text out of sight.
const CARET_CREEP_MS: u64 = 60;
/// A finger lifted slower than this, in dp per second, leaves the page
/// where it is.
const MIN_FLING_DP: f32 = 50.0;
/// The fastest a page starts gliding, in dp per second.
const MAX_FLING_DP: f32 = 8000.0;
/// A glide running into a page's end faster than this, in dp per second,
/// swings out on the slower spring.
const HARD_BOUNCE_DP: f32 = 1667.0;
/// Scroll, in dp, over which a large title fades out.
const TITLE_FADE_DP: f32 = 20.0;
/// Blur, in dp, of a title faded out completely.
const TITLE_BLUR_DP: f32 = 25.0 / 3.0;
/// A search bar folding away: its icon and words fade out over the first
/// this many dp of the fold, then the bar over as many more, gone however
/// faint once its foot reaches its top. A page let go with the bar folded
/// this share of the way or further settles folded, and unfolded short of
/// it, on a critically damped spring of this period set off from rest.
/// Fitted to frames of the stock settings on a Xiaomi 17 Ultra.
const FOLD_FADE_DP: f32 = 26.0;
const FOLD_SETTLE: f32 = 0.5;
const FOLD_PERIOD: f32 = 0.354;
/// How far, in dp, a swipe from an edge has to come in to go back.
const BACK_SWIPE_DP: f32 = 56.0;
/// The back cue sits this far, in dp, above where the finger came down,
/// and stays at that height however the finger then wanders.
const CUE_LIFT_DP: f32 = 9.0;
/// On the About page, where the wordmark's area ends, in dp from the top:
/// the version has faded out by the time it passes under the bar.
const ABOUT_LOGO_DP: f32 = 160.0;
/// Scroll, in dp, over which the wordmark then shrinks and fades.
const ABOUT_LOGO_FADE_DP: f32 = 40.0;
/// Scroll, in dp, over which the About page's field fades out; the field's
/// discs sit in the band this far below the bar.
const ABOUT_FIELD_DP: f32 = 389.0;
/// The field is worked out every this many pixels and filled in between.
const FIELD_CELL: usize = 24;
/// Beside the list of pages the field rises out of the page colour over
/// this much of its pane's width, the list being of that colour.
const FIELD_RISE: f32 = 0.3;
/// Before the panel goes off it stays dim this long, in milliseconds, or
/// a fifth of the screen-off time when that is shorter.
const DIM_MS: u64 = 7000;
/// The dim level is this much below the brightness set, no brighter than
/// the ceiling, and never under the slider's floor unless the brightness
/// set is.
const DIM_DROP: f32 = 0.04;
const DIM_CEILING: f32 = 0.05;
/// The lowest brightness the slider sets, as a share of the panel's normal
/// maximum: some 10 nits where that maximum is 500, five times the dimmest
/// the phone's own system goes, so the pages read in a lit room as well.
const MIN_BRIGHTNESS: f32 = 0.02;
/// The brightness a recovery starts with, as a share of the panel's normal
/// maximum: 80 nits where that maximum is 500, the white the sRGB standard
/// sets a display to, and about what white paper gives off under the 300
/// lux of a lit room.
pub const START_BRIGHTNESS: f32 = 0.16;
/// How much of a slider's span a volume key moves it.
const SLIDER_STEP: f32 = 0.1;
/// Where the strength slider starts: one step of the keys from its left
/// end.
pub const SLIDER_START: f32 = SLIDER_STEP;
/// While the backlight eases, it steps once a frame of a 120 Hz panel.
const BACKLIGHT_STEP_MS: u64 = 8;
/// Just after the panel lights, a touch or key only keeps it awake: the
/// second tap of a wake habit, or the hand reaching for a phone whose
/// screen an install just lit, should not act. Android's double-tap window.
const WAKE_GUARD_MS: u64 = 400;
/// A volume key held this long moves the light again, then once every
/// [`REPEAT_MS`], as the system repeats a key held; a key of the on-screen
/// keyboard that erases or moves the cursor types again at the same pace.
const REPEAT_DELAY_MS: u64 = 400;
const REPEAT_MS: u64 = 50;
/// The power key and volume down pressed within this long of each other
/// take a screenshot, as the system's key combination does; the first of
/// the two waits this long, or until it is let go, before it does what it
/// does alone.
const CHORD_MS: u64 = 150;
/// How far along its track the knob of a swipe-to-confirm control has to
/// be let go to confirm.
const SLID: f32 = 0.9;
/// How long the power key held takes the knob the whole way along.
const SLIDE_MS: u64 = 700;
/// The response, in seconds, of the spring the page scrolls on to show
/// the control the keys moved to.
const SEEK_PERIOD: f32 = 0.35;
/// How strongly the light tints the control the keys are on, and the one
/// the power key is held down on.
const LIGHT_ALPHA: u8 = 36;
const LIGHT_HELD_ALPHA: u8 = 72;
/// How far past the screen, in screens, a long list keeps its rows drawn.
const NEAR_SCREENS: f32 = 0.5;

/// How the screen's content goes dark as the panel goes off, and comes up
/// as it lights, as the phone's own system moves it: to black in 365 ms
/// slowing as the cube of the time left, from black over 520 ms slowing as
/// its square.
const DARKEN: Ease = Ease::Out(365, 3);
const BRIGHTEN: Ease = Ease::Out(520, 2);
/// The charging screen comes over the page as the phone's own does, over
/// 420 ms slowing as the square of the time left, shows this long from
/// when the cable went in, and goes in 300 ms.
const CHARGE_SHOW: Ease = Ease::Out(420, 2);
const CHARGE_HIDE: Ease = Ease::Out(300, 2);
const CHARGE_MS: u64 = 4000;

/// How a part of the screen eases between shown and hidden.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Ease {
    /// A critically damped spring of this period, in seconds.
    Spring(f32),
    /// A straight run over this many milliseconds.
    Linear(u64),
    /// A run over this many milliseconds that slows to a stop, what is
    /// left of the way going as this power of the time left.
    Out(u64, i32),
}

impl Ease {
    fn progress(self, ms: u64) -> f32 {
        match self {
            Ease::Spring(period) => motion::settle(ms, period),
            Ease::Linear(span) => (ms as f32 / span as f32).min(1.0),
            Ease::Out(span, power) => 1.0 - (1.0 - (ms as f32 / span as f32).min(1.0)).powi(power),
        }
    }
}

/// The charging screen: when the cable went in, how far it shows over the
/// page, and whether the panel was dark then and goes dark again after.
struct Charging {
    since: u64,
    shown: Fade,
    dark_after: bool,
}

/// A part of the screen fading in or out: where it is headed, since when,
/// how far in it was then, and how it eases each way.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Fade {
    on: bool,
    since: u64,
    from: f32,
    show: Ease,
    hide: Ease,
}

impl Fade {
    fn hidden(show: Ease, hide: Ease) -> Fade {
        Fade { on: false, since: 0, from: 0.0, show, hide }
    }

    fn shown(show: Ease, hide: Ease) -> Fade {
        Fade { on: true, since: 0, from: 1.0, show, hide }
    }

    /// How far in, 0 to 1, at `now`.
    fn level(&self, now: u64) -> f32 {
        let (target, ease) = if self.on { (1.0, self.show) } else { (0.0, self.hide) };
        self.from + (target - self.from) * ease.progress(now.saturating_sub(self.since))
    }

    fn set(&mut self, on: bool, now: u64) {
        if on != self.on {
            self.from = self.level(now);
            self.since = now;
            self.on = on;
        }
    }

    /// Stand fully in or out at once.
    fn jump(&mut self, on: bool) {
        self.on = on;
        self.from = if on { 1.0 } else { 0.0 };
    }

    fn moving(&self, now: u64) -> bool {
        self.level(now) != if self.on { 1.0 } else { 0.0 }
    }
}

/// How the bar's title comes and goes: sharpening in on a spring and
/// blurring away on a quicker one, or on the About page, fading in a
/// straight line together with the bar.
fn title_fade(hero: bool) -> Fade {
    if hero {
        Fade::hidden(Ease::Linear(150), Ease::Linear(150))
    } else {
        Fade::hidden(Ease::Spring(0.3), Ease::Spring(0.15))
    }
}

fn bar_fade(hero: bool) -> Fade {
    if hero {
        Fade::hidden(Ease::Linear(150), Ease::Linear(150))
    } else {
        Fade::hidden(Ease::Linear(100), Ease::Linear(100))
    }
}

/// The panel at full brightness: it dims over half a second and comes
/// back quickly when touched.
fn full_brightness() -> Fade {
    Fade::shown(Ease::Linear(150), Ease::Linear(500))
}

/// The level the panel dims to shortly before it goes off, for the
/// brightness set.
fn dim_level(full: f32) -> f32 {
    (full - DIM_DROP).clamp(MIN_BRIGHTNESS, DIM_CEILING).min(full)
}

/// How long the panel stays dim before going off, for a screen-off time.
fn dim_span(after: u64) -> u64 {
    DIM_MS.min(after / 5)
}

/// Where a pinned strip shows on a page scrolled to `offset`: with the page,
/// or just under the bar once the page has carried it that far.
fn pinned_top(t: &Theme, p: &Pinned, offset: f32) -> f32 {
    (p.top - offset).max(widgets::bar_bottom(t))
}

/// Whether `r` reaches into the band of the screen from `top` to `bottom`.
fn within(r: Rect, (top, bottom): (f32, f32)) -> bool {
    r.y < bottom && r.y + r.h > top
}

/// Lay the sprite `blurs` keeps, moved by (`dx`, `dy`), in `color` at
/// `level` of its strength, blurred by `blur` pixels.
fn draw_faded(out: &mut Canvas, blurs: &mut Blurs, dx: f32, dy: f32, color: Rgba, level: f32, blur: f32) {
    if level > 0.0 {
        blurs.get(blur).draw(out, dx, dy, color, level);
    }
}

/// The home page's search bar moving up to become the search page's
/// field, or back down, as the stock settings move it: the home page's
/// content goes at once on the way up and comes along under the bar on
/// the way down; the large title fades and blurs as it goes up with the
/// bar; the button leaving the search fades and sharpens in; the keyboard
/// rises with the bar; and what the search page shows under its field
/// comes in last.
struct Morph {
    /// Up to the search page.
    into: bool,
    /// How far along it is, from 0 at the home page to 1 at the search
    /// page, as a spring in thousandths settling on the end it goes to.
    spring: Spring,
    start: u64,
    /// How far the home page was scrolled, where its bar stood.
    scroll: f32,
    /// The search page's keyboard, and where it rests.
    keyboard: Option<(Canvas, i32)>,
    /// What the search page shows between its field and the keyboard, and
    /// where.
    body: Option<(Canvas, i32)>,
    /// The home page's large title, and the button's disc and cross.
    title: Option<Blurs>,
    cancel: Option<(Blurs, Blurs)>,
}

impl Morph {
    /// How far along it is at `now`, and whether it has settled.
    fn at(&self, now: u64) -> (f32, bool) {
        let (x, done) = self.spring.at(now);
        (if self.into { 1.0 } else { 0.0 } + x / 1000.0, done)
    }
}

/// A row of the page under a finger, darkening behind its words and icon:
/// where it lies on the page, when it starts darkening, and when it starts
/// fading back.
#[derive(Clone, Copy, Debug, PartialEq)]
struct RowPress {
    rect: Rect,
    rise: u64,
    fall: Option<u64>,
}

impl RowPress {
    /// How dark the row is at `now`, from 0 to 1.
    fn level(&self, now: u64) -> f32 {
        if now < self.rise {
            return 0.0;
        }
        let up = |t: u64| motion::settle(t - self.rise, ROW_PRESS_PERIOD);
        match self.fall {
            Some(fall) if now >= fall => up(fall) * (1.0 - motion::settle(now - fall, ROW_PRESS_PERIOD)),
            _ => up(now),
        }
    }

    /// Whether it has faded back after being let go.
    fn gone(&self, now: u64) -> bool {
        self.fall.is_some_and(|fall| now >= fall && motion::settle(now - fall, ROW_PRESS_PERIOD) == 1.0)
    }

    /// Whether it is darkening or fading back at `now`.
    fn changing(&self, now: u64) -> bool {
        let dark = self.fall.is_none() && now >= self.rise && motion::settle(now - self.rise, ROW_PRESS_PERIOD) == 1.0;
        now >= self.rise && !dark && !self.gone(now)
    }

    /// The finger lifted at `now`: a row that had not shown pressed yet
    /// shows it a moment.
    fn lift(&mut self, now: u64) {
        if now < self.rise {
            self.rise = now;
            self.fall = Some(now + QUICK_TAP_MS);
        } else {
            self.fall = Some(now);
        }
    }
}

/// How a page showed on a frame: how far scrolled, and how far past an end
/// with that; how far its bar and the bar's title had come in; where the
/// keys' light was; whether the cursor showed; how dark the row a finger
/// held was; and the button a finger held.
#[derive(Clone, Copy, Debug, PartialEq)]
struct View {
    scroll: f32,
    offset: f32,
    bar: f32,
    title: f32,
    light: Option<(Group, Rect, f32, Rgba)>,
    caret: bool,
    row: f32,
    pressing: Option<Action>,
}

/// A page sliding over another as it opens or goes back, as the stock
/// settings slide them. A page opened comes in from the right edge over
/// the page it opens from, which shifts a quarter of the way left and
/// darkens; going back, the page left slides off to the right over the
/// page gone back to, which comes back from the left and brightens. The
/// page in front has its left corners rounded as the screen's are.
struct Turn {
    /// Going back: the page in front is the page left; else the page
    /// opened.
    back: bool,
    /// The page left, as it last showed.
    left: Canvas,
    /// How far from the left edge the page in front stands, in thousandths
    /// of the screen's width, as a spring settling where it goes; set off
    /// on the first frame of the slide.
    spring: Option<Spring>,
}

/// Whether a control is a row: as wide as the cards it lies on.
fn row_wide(t: &Theme, r: Rect) -> bool {
    let m = &t.m;
    (r.x - m.margin).abs() < 0.5 && (r.w - (m.w as f32 - m.margin * 2.0)).abs() < 0.5
}

/// The whole pixels of the page's `canvas` a held row's `rect` covers:
/// left, top, width and height.
fn row_part(r: Rect, canvas: &Canvas) -> (u32, u32, u32, u32) {
    let (x0, y0) = (r.x.floor().max(0.0) as u32, r.y.floor().max(0.0) as u32);
    let (x1, y1) = (((r.x + r.w).ceil() as u32).min(canvas.w), ((r.y + r.h).ceil() as u32).min(canvas.h));
    (x0, y0, x1 - x0, y1 - y0)
}

/// The keyboard at the foot of a typing page's `frame`, and where it rests.
fn keyboard_strip(t: &Theme, frame: &Frame) -> (Canvas, i32) {
    let top = (t.m.h as f32 - widgets::keyboard_height(t)).floor() as i32;
    let mut strip = Canvas::new(frame.canvas.w, (frame.canvas.h as i32 - top).max(0) as u32);
    strip.put_rows(&frame.canvas, top, frame.canvas.h as i32, 0);
    (strip, top)
}

/// A page's title drawn large and drawn for the bar, each with its blurred
/// versions as they are needed, and what the two were drawn for: the
/// words, the dark theme, and how many round buttons the bar's makes room
/// for.
type Titles = ((Cow<'static, str>, bool, usize), Blurs, Blurs);

pub struct App {
    pub state: State,
    detailed_haptics: bool,
    slider_haptic: Option<(u8, u64)>,
    /// The pages open, the one shown last: each with how far it is
    /// scrolled and where the keys are on it.
    stack: Vec<(Screen, f32, Focus)>,
    frame: Option<Frame>,
    /// The controls of the page drawn, in the order the keys go through
    /// them.
    spots: Option<Vec<Spot>>,
    /// The keys are working the pages: the control they are on is lit. A
    /// touch puts the light out, and a volume key brings it back.
    keys: bool,
    /// The button held down, and what holding it does.
    button: Option<(Key, Press)>,
    /// The first of the power key and volume down gone down, waiting for
    /// the other to take a screenshot, and when it went down.
    chord: Option<(Key, u64)>,
    /// The page scrolling of its own accord, to show the control the keys
    /// moved to or to fold its search bar whole or not at all: where it
    /// comes to rest, and the spring taking it there.
    seek: Option<(f32, Spring)>,
    /// A swipe-to-confirm control whose knob the power key moved, to draw
    /// again with the page.
    knob: Option<(Confirm, Rect)>,
    /// The slider lit takes the volume keys, until the power key lets it
    /// go.
    adjusting: bool,
    /// How tall the page was when last drawn: one being drawn again, as
    /// work under way tells how far it has come, scrolls as far meanwhile.
    height: f32,
    /// The rows of the page's long list drawn so far, by their place in it;
    /// those far off screen are let go, their canvases kept spare for the
    /// next rows to be drawn on.
    drawn: Vec<(usize, Canvas)>,
    spare: Vec<Canvas>,
    /// The current page's large and bar titles. A page can change its
    /// title in place, as work on files does once it ends.
    titles: Option<Titles>,
    /// The icon and words of the current page's folding search bar, for
    /// its words and the theme.
    search_words: Option<((&'static str, bool), Canvas)>,
    /// The `<` chip for the theme (dark or not), and where it goes.
    chip: Option<(bool, Canvas, i32, i32)>,
    /// The chip behind the round button at the right end of the bar, as
    /// for `<`.
    button_chip: Option<(bool, Canvas, i32, i32)>,
    /// The folder the terminal page's shell last started in, where Enter
    /// starts it again once it has ended.
    shell_folder: String,
    /// How wide a cell of the editor's text is for each unit of its type's
    /// size, measured as a file opens.
    text_em: f32,
    /// Where the cursor and the view were in the files last edited, the
    /// latest last, to come back to them.
    stood: Vec<(String, (editor::Pos, usize))>,
    /// What can be done with the editor's selection is away while its text
    /// scrolls, and comes back once it rests.
    unbubbled: bool,
    /// How wide a cell of the terminal is for each unit of its type's size,
    /// measured as a shell starts.
    term_em: f32,
    /// When and where on the page the editor's text was last tapped, and
    /// the row and column of the text there: a second tap there soon
    /// after selects the word.
    last_tap: Option<(u64, f32, f32, usize, f32)>,
    /// The file the editor shows is being saved to be left: once it is
    /// written, its page goes.
    leaving_saved: bool,
    /// The About page field's dither, made for the screen once.
    dither: Option<glow::Dither>,
    toast: Option<(String, u64)>,
    /// When a pattern the secure hardware turned down, still showing on
    /// the decrypt page's grid, is wiped from it.
    pattern_wipe: Option<u64>,
    drag: Drag,
    /// The field the finger `drag` follows came down on, as the page
    /// showed its text then.
    field: Option<widgets::TextBox>,
    /// The finger `drag` follows: the first to come down anywhere but on a
    /// key of the on-screen keyboard, until it lifts. The page follows it
    /// alone; fingers beside it only type.
    finger: Option<u32>,
    /// Where that finger was last seen.
    lead: (f32, f32),
    /// The fingers on keys of the on-screen keyboard and of the row above
    /// it, each with its own key, in the order they came down.
    key_holds: Vec<KeyHold>,
    tracker: Tracker,
    /// The page gliding on after a flick.
    fling: Option<Fling>,
    /// A terminal's screen or the editor's text gliding on after a flick.
    glide: Option<Glide>,
    /// How far a dragging finger has pulled the page past an end:
    /// negative past the top, positive past the bottom.
    pull: f32,
    /// The page springing back after being pulled or thrown past an end.
    bounce: Option<Spring>,
    /// The back cue shrinking away after a swipe that did not go back:
    /// its edge, where it sits, and its depth.
    cue: Option<(bool, f32, Spring)>,
    title: Fade,
    bar: Fade,
    /// A page was put up, or the file manager's folder changed: once it is
    /// rendered, the bar and its title stand as its scroll has them,
    /// without easing in or out.
    snap: bool,
    /// The control of the page that touching does this to comes into view
    /// once the page is rendered: there at once, as a folder just made
    /// does in the folder listed again, or easing there from the time
    /// given, as the control does that a page grown longer under a finger
    /// has put past the screen's end.
    bring: Option<(Action, Option<u64>)>,
    /// The About page's moving field, while that page shows.
    glow: Option<GlowClock>,
    /// The terminal page's shell, from when it is first opened; it goes on
    /// while other pages show.
    term: Option<Term>,
    display_on: bool,
    /// When the screen was last touched or a key pressed; set on the first
    /// tick, so the time before the UI started does not count.
    active: Option<u64>,
    /// When the panel last lit from dark, for the brief guard that keeps a
    /// stray touch or key from acting on a page just put up.
    woke_at: Option<u64>,
    /// The panel at full brightness, or easing to the dim level it takes
    /// shortly before going off.
    bright: Fade,
    /// The screen's content against black: it goes dark as the panel goes
    /// off, under the backlight held then, and comes up as the panel lights.
    curtain: Fade,
    darkening: Option<f32>,
    /// The charging screen, from when a cable goes in until it has gone,
    /// with the level and what the charger does drawn for it, and the
    /// screen it is drawn on while it comes or goes over the page.
    charging: Option<Charging>,
    charge_art: Option<charge::Art>,
    charge_canvas: Option<Canvas>,
    /// While a text field's cursor is up: the page, how many edits had
    /// been typed, and when it came up whole on them. It shows for the
    /// first half of each blink from then on, so it is whole again at each
    /// edit and on each page it comes up on.
    blink: Option<(Screen, u64, u64)>,
    /// Edits typed into any text field so far.
    edits: u64,
    /// Whether the frame last composed showed the cursor.
    caret_shown: bool,
    /// The home page's search bar on its way to the search page's field,
    /// or back.
    morph: Option<Morph>,
    /// The row a finger holds down, or let go of while it fades back, and
    /// the part of the page it lies on as drawn and as drawn held down.
    row_press: Option<RowPress>,
    row_art: Option<(Canvas, Canvas)>,
    /// How the page showed on the last frame, while it can be drawn so
    /// again: until it is rendered anew.
    shown: Option<View>,
    /// A page sliding in over the page left, or off over the page gone
    /// back to.
    turn: Option<Turn>,
    /// While a page slides: the page shown drawn on its own, and how it
    /// showed, to slide it again as it was while it shows the same.
    layer: Option<(View, Canvas)>,
    /// Bands of rows of the page drawn that show what has changed since,
    /// to draw again.
    stale: Vec<(u32, u32)>,
    /// How many columns from the left edge of the page's rows drawn are
    /// drawn; a page opened is drawn across as it slides in.
    cols: u32,
    /// The canvas the last page left was drawn on, to draw the next on.
    backdrop: Option<Canvas>,
    /// Split-pane state, when the panel is wide enough for a sidebar.
    split: Option<split::Split>,
    /// How round the screen's corners are, in pixels.
    corners: f32,
    dirty: bool,
    w: u32,
    h: u32,
    px_per_dp: f32,
}

impl App {
    pub fn enable_detailed_haptics(&mut self) {
        self.detailed_haptics = true;
    }

    pub fn new(start: Screen, w: u32, h: u32, px_per_dp: f32) -> Self {
        let split = crate::theme::is_split(w, h, px_per_dp).then(|| split::Split::new(w, h, px_per_dp));
        let stack = if split.is_some() && start == Screen::Home {
            vec![(Screen::Home, 0.0, Focus::Unset), (Screen::About, 0.0, Focus::Unset)]
        } else {
            vec![(start, 0.0, Focus::Unset)]
        };
        let hero = stack.last().expect("stack non-empty").0 == Screen::About;
        App {
            state: State::default(),
            detailed_haptics: false,
            slider_haptic: None,
            stack,
            frame: None,
            spots: None,
            // The touchscreen may run from the partitions fastboot leaves
            // out, so its page starts worked with the keys.
            keys: start == Screen::Fastboot,
            button: None,
            chord: None,
            seek: None,
            knob: None,
            adjusting: false,
            height: 0.0,
            drawn: Vec::new(),
            spare: Vec::new(),
            titles: None,
            search_words: None,
            chip: None,
            button_chip: None,
            shell_folder: "/".into(),
            text_em: 0.0,
            stood: Vec::new(),
            unbubbled: false,
            term_em: 0.0,
            last_tap: None,
            leaving_saved: false,
            dither: None,
            toast: None,
            pattern_wipe: None,
            drag: Drag::Idle,
            field: None,
            finger: None,
            lead: (0.0, 0.0),
            key_holds: Vec::new(),
            tracker: Tracker::default(),
            fling: None,
            glide: None,
            pull: 0.0,
            bounce: None,
            cue: None,
            title: title_fade(hero),
            bar: bar_fade(hero),
            snap: false,
            bring: None,
            glow: None,
            term: None,
            display_on: true,
            active: None,
            woke_at: None,
            bright: full_brightness(),
            curtain: Fade::shown(BRIGHTEN, DARKEN),
            darkening: None,
            charging: None,
            charge_art: None,
            charge_canvas: None,
            blink: None,
            edits: 0,
            caret_shown: false,
            morph: None,
            row_press: None,
            row_art: None,
            shown: None,
            turn: None,
            layer: None,
            stale: Vec::new(),
            cols: 0,
            backdrop: None,
            split,
            corners: 0.0,
            dirty: true,
            w,
            h,
            px_per_dp,
        }
    }

    /// Whether the UI is currently presenting the split view.
    pub(super) fn split_active(&self) -> bool {
        self.split.is_some() && self.stack[0].0 == Screen::Home
    }

    /// Width of the active detail page canvas (`detail_w` in split view, `self.w` otherwise).
    pub(super) fn pane_w(&self) -> u32 {
        match &self.split {
            Some(sp) if self.stack[0].0 == Screen::Home => sp.detail_w,
            _ => self.w,
        }
    }

    /// How far in from its left edge, in pixels, the About page's field
    /// rises out of the page colour: beside the list of pages, a part of
    /// its pane; on a page that fills the screen, not at all.
    pub(super) fn field_rise(&self) -> usize {
        match &self.split {
            Some(sp) if self.split_active() => (sp.detail_w as f32 * FIELD_RISE).round() as usize,
            _ => 0,
        }
    }

    /// Minimum stack depth in the current layout mode (`2` in split view, `1` otherwise).
    pub(super) fn min_stack(&self) -> usize {
        if self.split_active() { 2 } else { 1 }
    }

    /// Whether an edge-swipe back gesture can leave the current page.
    pub(super) fn can_edge_back(&self) -> bool {
        self.stack.len() > self.min_stack() || (self.split_active() && self.screen() == Screen::Search)
    }

    /// Drop width-dependent rendering caches when switching between fullscreen and split view.
    pub(super) fn reset_split_caches(&mut self) {
        self.dither = None;
        self.backdrop = None;
        self.layer = None;
        self.turn = None;
        self.drawn.clear();
        self.spare.clear();
        self.chip = None;
        self.button_chip = None;
        self.titles = None;
        self.search_words = None;
    }

    /// Transition to the root recovery view (`[Home, About]` on split, `[Home]` on phone).
    pub(super) fn go_home(&mut self) {
        if self.split.is_some() {
            let outgoing = (!self.split_active()).then(|| self.snapshot_turn(true)).flatten();
            let sp = self.split.as_mut().expect("checked above");
            sp.stop_motion();
            sp.invalidate_frame();
            sp.active = Some(Screen::About);
            sp.before_search = None;
            sp.scroll = 0.0;
            sp.key_pane = Pane::Sidebar;
            sp.turn = outgoing;
            sp.snap = true;
            self.stack = vec![(Screen::Home, 0.0, Focus::Unset), (Screen::About, 0.0, Focus::Unset)];
            self.reset_split_caches();
        } else {
            self.stack = vec![(Screen::Home, 0.0, Focus::Unset)];
        }
        self.settle_page();
        self.refresh();
    }

    /// The screen's corners are rounded to `radius` pixels: so are the
    /// leading corners of a page sliding over another.
    pub fn set_screen_corners(&mut self, radius: f32) {
        self.corners = radius;
    }

    pub fn theme(&self) -> Theme {
        let w = self.pane_w();
        if self.state.dark {
            Theme::dark(w, self.h, self.px_per_dp)
        } else {
            Theme::light(w, self.h, self.px_per_dp)
        }
    }

    pub fn screen(&self) -> Screen {
        self.top().0
    }

    fn top(&self) -> &(Screen, f32, Focus) {
        self.stack.last().expect("the page stack always holds a page")
    }

    fn top_mut(&mut self) -> &mut (Screen, f32, Focus) {
        self.stack.last_mut().expect("the page stack always holds a page")
    }

    /// Whether the panel needs a new frame since the last call.
    pub fn take_dirty(&mut self) -> bool {
        std::mem::take(&mut self.dirty)
    }

    /// When time next has to pass through [`App::tick`]: at once while
    /// something on the lit screen moves on its own, a frame on while the
    /// backlight eases, else when a key held types again, a shown message
    /// should disappear or the panel should dim or go off.
    pub fn deadline(&self, now: u64) -> Option<u64> {
        let sliding = matches!(self.button, Some((_, Press::Slide { .. }))) && self.state.confirm < 1.0;
        let moving = self.display_on
            && (self.fling.is_some()
                || self.glide.is_some()
                || self.bounce.is_some()
                || self.seek.is_some()
                || sliding
                || self.cue.is_some()
                || self.title.moving(now)
                || self.bar.moving(now)
                || self.morph.is_some()
                || self.turn.is_some()
                || self.row_press.is_some_and(|p| p.changing(now) || p.gone(now))
                || self.glowing());
        // The content going dark or coming up, and the charging screen's
        // tide, move a frame at a time while the panel is lit.
        let lit = self.panel(now).is_some();
        if moving || (lit && (self.curtain.moving(now) || self.charging.is_some())) {
            return Some(0);
        }
        let darkens = self.row_press.map(|p| p.rise).filter(|&rise| rise > now);
        let easing = self.bright.moving(now).then_some(now + BACKLIGHT_STEP_MS);
        let held = match self.drag {
            Drag::Press { action: Some(Action::OpenEntry(_)), at, .. } => Some(at + LONG_PRESS_MS),
            Drag::Press { action: None, at, .. } if matches!(self.screen(), Screen::Editor | Screen::Terminal) => Some(at + LONG_PRESS_MS),
            Drag::Handle { at, off, next, moved: true, .. } if self.handle_past(off, at).is_some() => Some(next),
            Drag::Caret { past: Some(_), next, .. } => Some(next),
            _ => None,
        };
        let repeat = match self.button {
            Some((_, Press::Volume { next, .. })) => Some(next),
            Some((_, Press::Power { spot: Spot { stop: Stop::Hit(Action::OpenEntry(_)), .. }, at, .. })) => Some(at + LONG_PRESS_MS),
            _ => None,
        };
        let blink = self.blink_at(now).filter(|_| self.display_on).map(|(_, next)| next);
        let chord = self.chord.map(|(_, at)| at + CHORD_MS);
        let sidebar = self.split.as_ref().filter(|_| self.split_active()).and_then(|sp| sp.has_deadline(now));
        [
            self.toast.as_ref().map(|t| t.1),
            easing,
            self.idle_due(),
            held,
            repeat,
            self.key_repeat_due(),
            blink,
            darkens,
            chord,
            sidebar,
            self.lock_deadline(),
        ]
        .into_iter()
            .flatten()
            .min()
    }

    /// Whether a text field's cursor shows at `now`, and when it next turns;
    /// `None` while no cursor is up.
    fn blink_at(&self, now: u64) -> Option<(bool, u64)> {
        let (_, _, since) = self.blink?;
        let n = now.saturating_sub(since) / BLINK_MS;
        Some((n.is_multiple_of(2), since + (n + 1) * BLINK_MS))
    }

    /// When sitting idle next changes the lit panel: when it dims, or once
    /// it is dimming, when it goes off.
    fn idle_due(&self) -> Option<u64> {
        let (active, after) = (self.active?, SCREEN_OFF[self.state.screen_off]?);
        if !self.display_on {
            return None;
        }
        Some(if self.bright.on { active + after - dim_span(after) } else { active + after })
    }

    /// Let time pass: the panel dims and goes off once left alone long
    /// enough, a gliding page moves on, a page past its end springs back,
    /// the bar and its title follow the scroll, and a message past its
    /// deadline goes away.
    pub fn tick(&mut self, now: u64) -> Vec<Effect> {
        let mut fx = Vec::new();
        // The key waiting for its partner in a screenshot, left alone long
        // enough, does what it does alone.
        if self.chord.is_some_and(|(_, at)| now >= at + CHORD_MS) {
            fx.extend(self.let_chord_go(now));
        }
        // An entry of the file manager held long enough, under a finger or
        // the power key, opens what can be done with it, a folder as much as
        // a file, with a tap of the motor.
        if let Drag::Press { action: Some(Action::OpenEntry(i)), at, .. } = self.drag
            && now >= at + LONG_PRESS_MS
        {
            self.drag = Drag::Held;
            fx.extend(self.held_entry(i));
        }
        // The editor's text or the terminal's held long enough has the word
        // under the finger selected, with a tap of the motor.
        if let Drag::Press { action: None, x, y, at, .. } = self.drag
            && now >= at + LONG_PRESS_MS
        {
            match self.screen() {
                Screen::Editor => {
                    self.drag = Drag::Held;
                    fx.extend(self.held_text(x, y, now));
                }
                Screen::Terminal => {
                    self.drag = Drag::Held;
                    fx.extend(self.held_term(x, y));
                }
                _ => {}
            }
        }
        // What a finger holds of a text past the edge of the card scrolls
        // the text under it.
        if let Drag::Handle { what, off, from, at, moved: true, next } = self.drag
            && now >= next
            && let Some(pull) = self.handle_past(off, at)
        {
            self.drag = Drag::Handle { what, off, from, at, moved: true, next: now + pull.every };
            self.pull_handle(pull, what, off, at);
        }
        // A field's cursor held past the end of the field moves on through
        // the text out of sight there, a character at a time.
        if let Drag::Caret { past: Some(_), next, .. } = self.drag
            && now >= next
        {
            self.creep_caret(now);
        }
        if let Some((key, Press::Power { spot: Spot { stop: Stop::Hit(Action::OpenEntry(i)), .. }, at, .. })) = self.button
            && now >= at + LONG_PRESS_MS
        {
            self.button = Some((key, Press::Spent));
            fx.extend(self.held_entry(i));
        }
        let active = *self.active.get_or_insert(now);
        if let (true, Some(after)) = (self.display_on, SCREEN_OFF[self.state.screen_off]) {
            let idle = now.saturating_sub(active);
            if idle >= after {
                self.sleep(now);
            } else if idle >= after - dim_span(after) {
                self.bright.set(false, now);
            }
        }
        // The charging screen goes once it has shown long enough: on a
        // panel lit for it, with the panel, else for the page.
        if self.display_on && self.charging.as_ref().is_some_and(|c| c.shown.on && now >= c.since + CHARGE_MS) {
            let c = self.charging.as_mut().expect("the charging screen shows");
            if c.dark_after {
                self.sleep(now);
            } else {
                c.shown.set(false, now);
            }
        }
        if self.charging.as_ref().is_some_and(|c| !c.shown.on && !c.shown.moving(now)) {
            self.end_charging();
        }
        // Once the content is dark, the panel is off, and what showed goes
        // with it.
        if !self.display_on && self.darkening.is_some() && self.curtain.level(now) <= 0.0 {
            self.darkening = None;
            self.end_charging();
        }
        if self.curtain.moving(now) || self.charging.is_some() {
            self.dirty = true;
        }
        if self.toast.as_ref().is_some_and(|m| now >= m.1) {
            self.toast = None;
            self.dirty = true;
        }
        self.tick_lock(now);
        if self.blink_at(now).is_some_and(|(on, _)| on != self.caret_shown) || self.morph.is_some() || self.turn.is_some() {
            self.dirty = true;
        }
        if let Some(p) = self.row_press {
            if p.gone(now) {
                self.row_press = None;
                self.row_art = None;
                self.dirty = true;
            } else if p.changing(now) {
                self.dirty = true;
            }
        }
        let max = self.max_scroll();
        let hard_bounce = self.theme().m.dp(HARD_BOUNCE_DP);
        let mut s = self.top().1;
        if scroll::tick(&mut s, &mut self.fling, &mut self.bounce, &mut self.seek, self.frame.as_ref(), max, hard_bounce, now) {
            self.top_mut().1 = s;
            self.dirty = true;
        }
        match self.glide {
            Some(Glide::Rows { fling, pitch, rows: scrolled }) => {
                let (y, done) = fling.at(now);
                let rows = (y / pitch).trunc() as isize;
                if rows != scrolled {
                    fx.extend(self.scroll_rows(rows - scrolled));
                }
                self.glide = (!done).then_some(Glide::Rows { fling, pitch, rows });
            }
            // At the end of the text there is nothing left to glide through.
            Some(Glide::Text { fling, across, gone }) => {
                let (at, done) = fling.at(now);
                let moved = at == gone || self.pan_text(at - gone, across);
                self.glide = (moved && !done).then_some(Glide::Text { fling, across, gone: at });
                if self.glide.is_none() {
                    self.text_rests();
                }
            }
            None => {}
        }
        // The power key held on a swipe-to-confirm control slides its knob.
        if let Some((_, Press::Slide { which, track, at })) = self.button {
            let along = (now.saturating_sub(at) as f32 / SLIDE_MS as f32).min(1.0);
            if along != self.state.confirm {
                self.state.confirm = along;
                self.knob = Some((which, track));
                self.dirty = true;
            }
        }
        // A volume key held moves the light on and on, once the page it
        // last moved on has been drawn.
        if let Some((key, Press::Volume { down, next })) = self.button
            && now >= next
            && self.pane_frame(self.focus_pane()).is_some()
        {
            self.button = Some((key, Press::Volume { down, next: now + REPEAT_MS }));
            fx.extend(self.volume(down, now));
        }
        // A key of the on-screen keyboard that repeats, held long enough,
        // types again and again.
        fx.extend(self.repeat_key(now));
        self.show_held();
        if let Some((_, _, s)) = self.cue {
            self.dirty = true;
            if s.at(now).1 {
                self.cue = None;
            }
        }
        if self.screen() == Screen::About {
            let look = self.theme().hero.glow;
            match &mut self.glow {
                Some(g) if std::ptr::eq(g.look(), look) => g.advance(now),
                _ => self.glow = Some(GlowClock::new(look, now)),
            }
            if self.glowing() {
                self.dirty = true;
            }
        }
        self.follow_scroll(now);
        if self.split_active() {
            self.tick_sidebar(now);
        }
        fx
    }

    /// Whether the About page's field is on screen, moving.
    fn glowing(&self) -> bool {
        self.glow.is_some() && self.display_on && self.top().1 < self.theme().m.dp(ABOUT_FIELD_DP)
    }

    /// Whether the bar's title and the bar belong over the rendered page
    /// where it is scrolled: the title once the large one has faded, the bar
    /// once the content slides under it. On the About page both come once
    /// the version has faded out.
    fn bar_wanted(&self) -> Option<(bool, bool)> {
        let t = self.theme();
        scroll::bar_wanted(self.frame.as_ref(), self.top().1, &t)
    }

    /// Bring the bar and its title in or out as the page scrolls.
    fn follow_scroll(&mut self, now: u64) {
        let Some((title, bar)) = self.bar_wanted() else { return };
        self.title.set(title, now);
        self.bar.set(bar, now);
        if self.title.moving(now) || self.bar.moving(now) {
            self.dirty = true;
        }
    }

    /// How far past its end the page shows at `now`: negative past the
    /// top, positive past the bottom.
    fn overscroll(&self, now: u64) -> f32 {
        scroll::overscroll(self.pull, self.bounce, self.h, now)
    }

    /// Something laid over the page changed (the clock): compose again.
    pub fn redraw(&mut self) {
        self.dirty = true;
    }

    /// The settings the pages show, as they are kept between starts.
    pub fn settings(&self) -> Settings {
        Settings::of(&self.state)
    }

    /// Take the settings `kept` from the starts before, and speak the
    /// language chosen then, or else the one the system `named`, or else
    /// the one the pages last spoke.
    pub fn take_settings(&mut self, kept: Option<&Settings>, named: Option<Lang>) {
        if let Some(kept) = kept {
            kept.apply(&mut self.state);
        }
        if !self.state.language_chosen
            && let Some(lang) = named.or(kept.and_then(Settings::spoken))
        {
            self.state.lang = lang;
        }
        self.refresh();
    }

    /// The page's readings changed (battery, storage): render it again.
    pub fn refresh(&mut self) {
        self.frame = None;
        self.stale.clear();
        self.spots = None;
        self.knob = None;
        self.row_art = None;
        self.shown = None;
        self.layer = None;
        self.spare.extend(self.drawn.drain(..).map(|(_, c)| c));
        if let Some(sp) = &mut self.split {
            sp.invalidate_frame();
        }
        self.dirty = true;
    }

    /// What the page shows changed only in rows `first..end`: draw those
    /// again, and the rest stays as drawn.
    fn refresh_rows(&mut self, first: u32, end: u32) {
        if self.frame.is_none() {
            return;
        }
        self.stale.push((first, end));
        self.spots = None;
        self.shown = None;
        self.layer = None;
        self.dirty = true;
    }
}
