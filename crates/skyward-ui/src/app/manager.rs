//! The file manager: the folders it walks, the places a file to install is
//! chosen from, and work on files as its page follows it.

use super::*;

/// Where the USB drive plugged in is shown.
pub const USB_DRIVE: &str = "/mnt/usb";

/// What a USB drive plugged in that cannot be read is said to be, and what
/// is asked for while none is plugged in.
pub const USB_DRIVE_UNREADABLE: Text = texts::usb_drive::UNREADABLE;
pub const USB_DRIVE_WANTED: Text = texts::usb_drive::WANTED;

/// Where a file to install is chosen from, and where backups go and are
/// found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// The owner's internal storage, which opens with the data partition.
    Storage,
    /// A USB drive plugged into the port, which the runtime shows read
    /// only.
    UsbDrive,
}

/// The USB drive plugged in, as the runtime found it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UsbDrive {
    /// Shown, for a file on it to be chosen.
    Shown,
    /// Nothing on it could be read: why.
    Unreadable(String),
}

/// What can be done with an entry picked in the file manager.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileOp {
    Copy,
    Move,
}

/// Why a folder was not made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FolderRefused {
    /// An entry of the folder it goes in has the name, as the folder
    /// compares names: shared storage takes names in any case.
    Taken,
    /// The folder it goes in is on a filesystem shown read only.
    ReadOnly,
    /// What went wrong, as the system says it.
    Failed(String),
}

/// The entries picked to copy or move, while the file manager looks for
/// the folder they go to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clip {
    pub op: FileOp,
    /// Where each entry is, in the order the folder they were picked in
    /// lists them.
    pub paths: Vec<String>,
}

/// A copy or move waiting on what to do with the names taken where it
/// goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Clash {
    pub clip: Clip,
    /// The folder the entry goes to.
    pub into: String,
    /// The names taken there.
    pub taken: Vec<String>,
    /// One of those names is a folder's there and a folder's among the
    /// entries going.
    pub folders: bool,
}

/// What to do with an entry of the same name already where one goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClashChoice {
    /// The new entry takes the old one's place.
    Replace,
    /// A folder's entries go into the folder of its name, each taking the
    /// place of the one of its name there; what only the old folder holds
    /// stays.
    Merge,
    /// The old entry stays, and the new one is left out.
    Skip,
    /// The new entry gets a name of its own beside the old one.
    KeepBoth,
}

/// Work on files as its page shows it: the entries it covers, and for a
/// copy or move the folder they go into.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileTask {
    Copy { paths: Vec<String>, into: String },
    Move { paths: Vec<String>, into: String },
    Delete { paths: Vec<String> },
}

impl FileTask {
    /// Where each entry the work covers is.
    pub fn paths(&self) -> &[String] {
        match self {
            FileTask::Copy { paths, .. } | FileTask::Move { paths, .. } | FileTask::Delete { paths } => paths,
        }
    }
}

/// How work on files ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum JobEnd {
    Done,
    /// Stopped as asked, with what was done by then left as it is.
    Stopped,
    Failed(String),
}

/// Work on files under way: what it is, how far it has come, and how it
/// ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileJob {
    pub task: FileTask,
    /// Bytes and entries, each as done and out of how many; none while the
    /// work still measures what it covers.
    pub progress: Option<((u64, u64), (u64, u64))>,
    /// How many of the entries the work covers it is through with.
    pub finished: u64,
    pub outcome: Option<JobEnd>,
    /// Stopping was asked for and is under way.
    pub stopping: bool,
}

/// An entry of a folder, as the file manager lists it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileRow {
    pub name: String,
    pub kind: FileKind,
    /// Bytes; for a link, the link's own.
    pub size: u64,
    /// Last changed, in Unix seconds.
    pub modified: i64,
    /// Type and permission bits, as `st_mode` holds them.
    pub mode: u32,
    pub uid: u32,
    pub gid: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileKind {
    /// A folder, and how many entries it holds when it can be read.
    Folder { items: Option<usize> },
    File,
    /// A symbolic link: where it points, and whether that is a folder.
    Link { target: String, folder: bool },
    /// A device, socket or pipe.
    Special,
    /// An entry nothing more can be told of than its name.
    Unreadable,
}

/// What the file page tells of its entry beside what its folder lists.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FileMore {
    /// The names of the entry's owner and group; none for a number the
    /// phone has no name for.
    pub owner: Option<String>,
    pub group: Option<String>,
    /// Its SELinux label, where its filesystem keeps one.
    pub label: Option<String>,
    /// What a folder holds, in bytes.
    pub size: FolderSize,
    /// A file's checksums.
    pub sums: FileSums,
}

/// How many bytes a folder holds, with every folder in it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FolderSize {
    #[default]
    Measuring,
    Known(u64),
    /// Something in it could not be read.
    Unreadable,
}

/// The checksums of a file, worked out once asked for.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum FileSums {
    #[default]
    Unasked,
    /// Being worked out: what share of the file is read.
    Working(f32),
    Known { md5: String, sha256: String },
}

/// A folder as a list of its entries shows it: where it is, what is in it
/// as the runtime read it or why it could not, and when it was read, in
/// Unix seconds: dates in the list are told against that day.
#[derive(Clone, Debug, PartialEq)]
pub struct Folder {
    pub path: String,
    pub entries: Result<Vec<FileRow>, String>,
    pub listed: i64,
    /// The folders left for one inside them, outermost first, with how far
    /// each was scrolled.
    left: Vec<(String, f32)>,
}

impl Folder {
    /// The folder at `path`, not read yet.
    pub fn new(path: &str) -> Folder {
        Folder { path: path.into(), entries: Ok(Vec::new()), listed: 0, left: Vec::new() }
    }

    /// The entry at this place in the list.
    pub(super) fn entry(&self, i: usize) -> &FileRow {
        &self.entries.as_ref().expect("an entry touched is one the list shows")[i]
    }

    /// Where the entry of this name in the folder is.
    pub(super) fn inside(&self, name: &str) -> String {
        std::path::Path::new(&self.path).join(name).to_string_lossy().into_owned()
    }

    /// The folder this one is in; none for the root.
    pub(super) fn up(&self) -> Option<String> {
        std::path::Path::new(&self.path).parent().map(|p| p.to_string_lossy().into_owned())
    }

    /// The folder this many levels below the root, by its place in the
    /// path shown over the list; none for this folder itself.
    pub(super) fn ancestor(&self, depth: usize) -> Option<String> {
        let path = std::path::Path::new(&self.path);
        let names: Vec<_> = path.components().filter(|c| matches!(c, std::path::Component::Normal(_))).collect();
        if depth >= names.len() {
            return None;
        }
        let mut up = if path.has_root() { std::path::PathBuf::from("/") } else { std::path::PathBuf::new() };
        up.extend(&names[..depth]);
        Some(up.to_string_lossy().into_owned())
    }

    /// Going into a folder inside this one: this one keeps how far it was
    /// scrolled, for coming back.
    pub(super) fn leave(&mut self, scroll: f32) {
        self.left.push((self.path.clone(), scroll));
    }

    /// How far `path` is scrolled as it takes this folder's place: where it
    /// was left, for a folder gone back up to; its top for any other.
    fn scroll_for(&mut self, path: &str) -> f32 {
        let kept = self.left.iter().position(|(left, _)| left == path);
        let scroll = kept.map_or(0.0, |k| self.left[k].1);
        self.left.truncate(kept.unwrap_or(self.left.len()));
        scroll
    }
}

/// Whether a list in a place shows an entry: a folder, or a file the
/// installer takes. Hidden entries are left out, as the stock file manager
/// leaves them out.
fn installable(e: &FileRow) -> bool {
    if e.name.starts_with('.') {
        return false;
    }
    match e.kind {
        FileKind::Folder { .. } | FileKind::Link { folder: true, .. } => true,
        FileKind::File | FileKind::Link { folder: false, .. } => installs(e),
        FileKind::Special | FileKind::Unreadable => false,
    }
}

/// Whether the installer takes a file by its name: an update package, a
/// zip that installs itself, or a partition image.
pub(crate) fn installs(e: &FileRow) -> bool {
    let named = std::path::Path::new(&e.name).extension().is_some_and(|ext| ext.eq_ignore_ascii_case("zip") || ext.eq_ignore_ascii_case("img"));
    named && matches!(e.kind, FileKind::File | FileKind::Link { folder: false, .. })
}

/// The last part of `path`, as the installing page names the file there.
pub(super) fn file_name(path: &str) -> Option<String> {
    std::path::Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned())
}

impl App {
    /// Open what can be done with entry `i` of the folder shown, held long
    /// enough to, with a tap of the motor.
    pub(super) fn held_entry(&mut self, i: usize) -> Vec<Effect> {
        let entry = self.state.files.entry(i).clone();
        let tap = self.touch_feedback(HapticScene::LongPress, true);
        self.show_entry(entry).into_iter().chain(tap).collect()
    }

    /// Open what can be done with `entry` of the folder shown, with what is
    /// to be looked up of it.
    pub(super) fn show_entry(&mut self, entry: FileRow) -> Vec<Effect> {
        let inspect = Effect::Inspect { path: self.state.files.inside(&entry.name), folder: matches!(entry.kind, FileKind::Folder { .. }) };
        self.state.file = Some(entry);
        self.state.file_more = FileMore::default();
        self.state.asking_delete = false;
        self.open(Screen::FileInfo);
        vec![inspect]
    }

    /// What the phone tells of the entry at `path`, the one the file page
    /// describes: the names of its owner and group, and its label.
    pub fn file_inspected(&mut self, path: &str, owner: Option<String>, group: Option<String>, label: Option<String>) {
        if self.describes(path) {
            let more = &mut self.state.file_more;
            (more.owner, more.group, more.label) = (owner, group, label);
            self.refresh();
        }
    }

    /// How many bytes the folder at `path` holds; none where something in
    /// it could not be read.
    pub fn folder_measured(&mut self, path: &str, size: Option<u64>) {
        if self.describes(path) {
            self.state.file_more.size = size.map_or(FolderSize::Unreadable, FolderSize::Known);
            self.refresh();
        }
    }

    /// How far the checksums of the file at `path` have come, or what they
    /// are, or why they could not be worked out.
    pub fn file_summed(&mut self, path: &str, sums: Result<FileSums, String>, now: u64) {
        if !self.describes(path) {
            return;
        }
        self.state.file_more.sums = match sums {
            Ok(sums) => sums,
            Err(why) => {
                self.report(&texts::toast::read_failed(self.state.lang, why), now);
                FileSums::Unasked
            }
        };
        if self.screen() == Screen::FileInfo {
            self.refresh();
        }
    }

    /// Whether the file page describes the entry at `path`, itself or under
    /// a page opened from it.
    fn describes(&self, path: &str) -> bool {
        self.state.file.as_ref().is_some_and(|e| self.state.files.inside(&e.name) == path)
    }

    /// Have the entries of the folder shown ticked, none of them yet, or
    /// stop having them ticked. The keys stay on the entry they were on,
    /// whose row now ticks it or opens it.
    pub(super) fn set_ticking(&mut self, on: bool) {
        self.state.ticked = on.then(BTreeSet::new);
        let folder = self.stack.iter_mut().find(|(screen, _, _)| *screen == Screen::Files);
        if let Some((_, _, Focus::On(spot))) = folder {
            spot.stop = match spot.stop {
                Stop::Hit(Action::OpenEntry(k)) if on => Stop::Hit(Action::TickEntry(k)),
                Stop::Hit(Action::TickEntry(k)) if !on => Stop::Hit(Action::OpenEntry(k)),
                other => other,
            };
        }
        self.refresh();
    }

    /// Whether a list is open under a round button of the bar: the file
    /// manager's, the editor's, or the terminal's.
    pub(super) fn menu_open(&self) -> bool {
        self.state.folder_menu || self.state.editor.as_ref().is_some_and(|ed| ed.menu) || self.term.as_ref().is_some_and(|term| term.menu)
    }

    /// Close the list open under the file manager's round button, the
    /// editor's or the terminal's, if one is open. The page under it
    /// stands as drawn with the list taken off it, and the keys go back
    /// from a choice of the list to the button.
    pub(super) fn close_menu(&mut self) {
        let (of, button) = if std::mem::take(&mut self.state.folder_menu) {
            // Where a file to install is chosen, the button is that page's.
            let page = self.screen();
            (if matches!(page, Screen::Choose(_)) { page } else { Screen::Files }, Action::OpenFolderMenu)
        } else if let Some(ed) = self.state.editor.as_mut().filter(|ed| ed.menu) {
            ed.menu = false;
            (Screen::Editor, Action::Edit(EditPart::Do(EditAct::Menu)))
        } else if let Some(term) = self.term.as_mut().filter(|term| term.menu) {
            term.menu = false;
            (Screen::Terminal, Action::Term(TermPart::Do(TermAct::Menu)))
        } else {
            return;
        };
        let page = self.stack.iter_mut().find(|(screen, _, _)| *screen == of);
        if let Some((_, _, focus @ Focus::On(Spot { group: Group::Menu, .. }))) = page {
            *focus = Focus::On(Spot { stop: Stop::Button(button), group: Group::Fixed, rect: Rect::new(0.0, 0.0, 0.0, 0.0) });
        }
        if self.screen() == of
            && let Some(frame) = &mut self.frame
        {
            frame.menu = None;
        }
        self.spots = None;
        self.layer = None;
        self.dirty = true;
    }

    /// How making a folder in the folder shown went, told once the folder
    /// is listed again. Made, the folder comes back with the new one in
    /// view and the keys on it; refused, the page it was named on says why.
    pub fn folder_made(&mut self, outcome: Result<String, FolderRefused>, now: u64) {
        let l = self.state.lang;
        let name = match outcome {
            Ok(name) => name,
            Err(FolderRefused::Taken) => return self.say_taken(now),
            Err(FolderRefused::ReadOnly) => return self.say(l.pick(texts::toast::NEW_FOLDER_READ_ONLY), now),
            Err(FolderRefused::Failed(why)) => return self.report(&texts::toast::new_folder_failed(l, why), now),
        };
        self.leave(true);
        while self.screen() == Screen::NewFolder {
            self.stack.pop();
        }
        self.settle_page();
        self.refresh();
        let listed = self.state.files.entries.as_ref().ok().and_then(|entries| entries.iter().position(|e| e.name == name));
        if let Some(k) = listed.filter(|_| self.screen() == Screen::Files) {
            let row = Action::OpenEntry(k);
            self.top_mut().2 = Focus::On(Spot { stop: Stop::Hit(row), group: Group::Page, rect: Rect::new(0.0, 0.0, 0.0, 0.0) });
            self.bring = Some((row, None));
        }
    }

    /// Where each entry ticked is, in the order the folder lists them.
    pub(super) fn ticked_paths(&self) -> Vec<String> {
        let ticked = self.state.ticked.as_ref().expect("entries are ticked while the folder has them ticked");
        let entries = self.state.files.entries.as_ref().expect("entries are ticked in a folder that was read");
        entries.iter().filter(|e| ticked.contains(&e.name)).map(|e| self.state.files.inside(&e.name)).collect()
    }

    /// The names `taken` are entries of `into` already, where a copy or
    /// move of `paths` goes: what to do with them is the user's to choose.
    /// `folders` where one of them is a folder going where a folder is,
    /// which can be merged.
    pub fn file_clash(&mut self, op: FileOp, paths: Vec<String>, into: String, taken: Vec<String>, folders: bool) {
        self.state.clash = Some(Clash { clip: Clip { op, paths }, into, taken, folders });
        self.open(Screen::Clash);
    }

    /// Work on files has begun: its page shows how far it comes, in place
    /// of the page that asked before deleting. The entries ticked are let
    /// go, as the work is theirs now.
    pub fn file_job_started(&mut self, task: FileTask) {
        if matches!(task, FileTask::Copy { .. } | FileTask::Move { .. }) {
            self.state.clip = None;
        }
        self.state.job = Some(FileJob { task, progress: None, finished: 0, outcome: None, stopping: false });
        if self.state.ticked.is_some() {
            self.set_ticking(false);
        }
        // The work's page takes the place of the page that asked, sliding
        // in over it.
        if matches!(self.screen(), Screen::FileInfo | Screen::DeleteEntries) {
            self.leave(false);
            self.state.file = None;
            self.state.asking_delete = false;
            self.stack.pop();
        }
        self.open(Screen::FileJob);
    }

    /// How far work on files has come, in bytes and in entries, and how
    /// many of the entries it covers it is through with.
    pub fn file_progress(&mut self, bytes: (u64, u64), entries: (u64, u64), finished: u64) {
        let job = self.state.job.as_mut().expect("only work under way moves on");
        job.progress = Some((bytes, entries));
        job.finished = finished;
        if self.screen() == Screen::FileJob {
            self.refresh();
        }
    }

    /// Work on files has ended. Done, its page goes and says so; stopped
    /// or failed, the page stays and says why, lit for the user to read.
    pub fn file_job_ended(&mut self, end: JobEnd, now: u64) {
        let job = self.state.job.as_mut().expect("only work under way ends");
        job.stopping = false;
        let done = match (&end, &job.task) {
            (JobEnd::Done, FileTask::Copy { .. }) => Some(texts::toast::COPIED),
            (JobEnd::Done, FileTask::Move { .. }) => Some(texts::toast::MOVED),
            (JobEnd::Done, FileTask::Delete { .. }) => Some(texts::toast::DELETED),
            _ => None,
        };
        job.outcome = Some(end);
        match done {
            Some(said) => {
                self.state.job = None;
                if self.screen() == Screen::FileJob {
                    self.leave(true);
                    self.stack.pop();
                    self.settle_page();
                }
                self.refresh();
                self.say(self.state.lang.pick(said), now);
            }
            None => {
                self.wake(now);
                self.refresh();
            }
        }
    }

    /// The runtime listed a folder for the file manager at `listed`, in Unix
    /// seconds, or could not: it becomes the folder shown.
    pub fn set_files(&mut self, folder: String, files: Result<Vec<FileRow>, String>, listed: i64) {
        let shown = |e: &FileRow| self.state.show_hidden || !e.name.starts_with('.');
        let files = files.map(|entries| entries.into_iter().filter(shown).collect());
        self.show_folder(Screen::Files, folder, files, listed);
    }

    /// The runtime listed a folder of `place` at `listed`, its path from
    /// the place's top, or could not: it becomes the folder shown to choose
    /// a file to install in, with what it holds that may be installed.
    pub fn set_place(&mut self, place: Place, folder: String, files: Result<Vec<FileRow>, String>, listed: i64) {
        let files = files.map(|entries| entries.into_iter().filter(installable).collect());
        self.show_folder(Screen::Choose(place), folder, files, listed);
    }

    /// The runtime found the USB drive plugged in, shown or not, or found
    /// none. Another drive, or none, starts its folders over from the top,
    /// and one shown while its page is up is read at once. The backups
    /// listed are looked for again, and a backup on a drive gone leaves its
    /// page.
    pub fn set_usb_drive(&mut self, drive: Option<UsbDrive>) -> Vec<Effect> {
        if drive == self.state.usb_drive {
            return Vec::new();
        }
        self.state.usb_drive = drive;
        self.state.drive = Folder::new("");
        self.refresh();
        // The file manager looks again at a folder the drive shows in.
        let mount = std::path::Path::new(USB_DRIVE);
        let files = std::path::Path::new(&self.state.files.path);
        if self.screen() == Screen::Files && (files.starts_with(mount) || mount.parent() == Some(files)) {
            return vec![Effect::ReadDir(self.state.files.path.clone())];
        }
        let gone = !self.state.place_open(Place::UsbDrive) && self.state.restore.as_ref().is_some_and(|(e, _)| e.place == Place::UsbDrive);
        match self.screen() {
            Screen::RestoreBackup | Screen::BackupName if gone => {
                self.state.restore = None;
                self.state.naming = None;
                self.state.asking_delete = false;
                self.state.confirm = 0.0;
                self.leave(true);
                while matches!(self.screen(), Screen::RestoreBackup | Screen::BackupName) {
                    self.stack.pop();
                }
                self.settle_page();
                return vec![self.find_backups()];
            }
            Screen::Restore => return vec![self.find_backups()],
            _ => {}
        }
        let page = Screen::Choose(Place::UsbDrive);
        if self.screen() != page {
            return Vec::new();
        }
        *self.top_mut() = (page, 0.0, Focus::Unset);
        self.fling = None;
        self.bounce = None;
        self.seek = None;
        self.pull = 0.0;
        self.snap = true;
        self.arrive_at(page)
    }

    /// `folder` becomes the one the list on page `screen` shows. A folder
    /// gone back up to shows where it was left, as the stock file manager
    /// does; any other starts from its top.
    fn show_folder(&mut self, screen: Screen, folder: String, mut files: Result<Vec<FileRow>, String>, listed: i64) {
        if let Ok(entries) = &mut files {
            self.state.order.sort(entries);
        }
        let left = &self.state.folder(screen).path;
        if folder != *left && self.screen() == screen {
            // Climbing out of a folder, the keys come back to it; any other
            // folder starts them at its top.
            let came_from = std::path::Path::new(left).strip_prefix(&folder).ok().and_then(|rest| rest.components().next());
            let name = came_from.map(|c| c.as_os_str().to_string_lossy().into_owned());
            let k = name.and_then(|name| files.as_ref().ok()?.iter().position(|e| e.name == name));
            let row = if screen == Screen::Files { Action::OpenEntry } else { Action::ChooseEntry };
            self.top_mut().2 = match k {
                Some(k) => Focus::On(Spot { stop: Stop::Hit(row(k)), group: Group::Page, rect: Rect::new(0.0, 0.0, 0.0, 0.0) }),
                None => Focus::Unset,
            };
            self.top_mut().1 = self.state.folder_mut(screen).scroll_for(&folder);
            self.fling = None;
            self.bounce = None;
            self.seek = None;
            self.pull = 0.0;
            self.snap = true;
        }
        // The entry the file page describes stands as the folder it is in
        // lists it again, as after its file is saved.
        if screen == Screen::Files
            && folder == self.state.files.path
            && let (Some(file), Ok(entries)) = (self.state.file.as_mut(), &files)
            && let Some(listed) = entries.iter().find(|e| e.name == file.name)
        {
            // Another content has other checksums.
            if (file.size, file.modified) != (listed.size, listed.modified) {
                self.state.file_more.sums = FileSums::Unasked;
            }
            *file = listed.clone();
        }
        // Ticks stand for entries of the folder they were made in, as far
        // as it still holds them.
        if screen == Screen::Files {
            match (&files, folder == self.state.files.path) {
                (Ok(entries), true) => {
                    if let Some(ticked) = self.state.ticked.as_mut() {
                        ticked.retain(|name| entries.iter().any(|e| e.name == *name));
                    }
                }
                _ => self.state.ticked = None,
            }
        }
        let shown = self.state.folder_mut(screen);
        shown.path = folder;
        shown.entries = files;
        shown.listed = listed;
        self.refresh();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::*;
    use crate::widgets::Glyph;
    use skyward_install::Failure;

    #[test]
    fn the_file_manager_walks_folders_and_back_up_to_the_root() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Advanced, W, H, PPD);
        assert_eq!(tap(&mut app, &f, &i, Action::Open(Screen::Files)), vec![Effect::ReadDir("/".into())]);
        let link = FileKind::Link { target: "/storage/self/primary".into(), folder: true };
        app.set_files("/".into(), Ok(vec![entry("sdcard", link), entry("vendor", folder(12)), entry("init.rc", FileKind::File)]), LISTED);
        assert_eq!(tap(&mut app, &f, &i, Action::OpenEntry(1)), vec![Effect::ReadDir("/vendor".into())]);
        assert_eq!(tap(&mut app, &f, &i, Action::OpenEntry(0)), vec![Effect::ReadDir("/sdcard".into())], "a link to a folder opens like one");
        app.set_files("/vendor".into(), Ok(vec![entry("etc", folder(3))]), LISTED);
        assert_eq!(app.key(Key::Back, 0), vec![Effect::ReadDir("/".into())], "back climbs a folder");
        assert_eq!(app.screen(), Screen::Files);
        app.set_files("/".into(), Ok(vec![entry("vmlinux", FileKind::File), entry("init.rc", FileKind::File)]), LISTED);
        assert_eq!(tap(&mut app, &f, &i, Action::OpenEntry(0)), vec![Effect::OpenText("/init.rc".into())], "a text file opens to edit");
        assert_eq!(app.screen(), Screen::Files);
        let inspect = Effect::Inspect { path: "/vmlinux".into(), folder: false };
        assert_eq!(tap(&mut app, &f, &i, Action::OpenEntry(1)), vec![inspect]);
        assert_eq!(app.screen(), Screen::FileInfo);
        assert_eq!(app.state.file.as_ref().map(|e| e.name.as_str()), Some("vmlinux"));
        app.key(Key::Back, 0);
        assert_eq!(app.state.file, None);
        assert!(app.key(Key::Back, 0).is_empty(), "at the root, back leaves");
        assert_eq!(app.screen(), Screen::Advanced);
    }

    #[test]
    fn a_file_in_internal_storage_is_chosen_once_the_storage_is_open() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Install, &f, &i);
        // Closed, the storage leads to the decrypt page, which comes back.
        assert_eq!(tap(&mut app, &f, &i, Action::Open(Screen::Decrypt)), vec![Effect::OpenData]);
        app.data_waiting(None);
        tap(&mut app, &f, &i, Action::Skip);
        assert_eq!(app.screen(), Screen::Install);
        let storage = Screen::Choose(Place::Storage);
        assert_eq!(tap(&mut app, &f, &i, Action::Open(storage)), vec![Effect::ReadPlace(Place::Storage, String::new())]);
        let listed = vec![
            entry(".thumbnails", folder(9)),
            entry("Download", folder(3)),
            entry("OTA.ZIP", FileKind::File),
            entry("boot.img", FileKind::File),
            entry("notes.txt", FileKind::File),
            entry(".old.zip", FileKind::File),
            entry("fifo", FileKind::Special),
        ];
        app.set_place(Place::Storage, String::new(), Ok(listed), LISTED);
        let shown: Vec<&str> = app.state.storage.entries.as_ref().expect("listed").iter().map(|e| e.name.as_str()).collect();
        assert_eq!(shown, ["Download", "boot.img", "OTA.ZIP"], "folders and what can be installed, hidden ones left out");
        assert_eq!(tap(&mut app, &f, &i, Action::ChooseEntry(0)), vec![Effect::ReadPlace(Place::Storage, "Download".into())]);
        app.set_place(Place::Storage, "Download".into(), Ok(vec![entry("ota.zip", FileKind::File)]), LISTED);
        assert_eq!(tap(&mut app, &f, &i, Action::ChooseEntry(0)), vec![Effect::InstallFile(Place::Storage, "Download/ota.zip".into())]);
        assert_eq!((app.screen(), app.state.source), (Screen::Installing, Source::File(Place::Storage)));
        assert_eq!(app.state.install, Install::Checking { size: 4096, stage: None }, "the file is read at once");
        app.key(Key::Back, 0);
        assert_eq!(app.screen(), Screen::Installing, "a file being read keeps the page");
        app.install(Event::Finished(Outcome::Refused(Refusal::Unknown)), 0);
        tap_at(&mut app, &f, &i, Action::Back, 1000);
        assert_eq!((app.screen(), &app.state.install), (storage, &Install::Idle), "back to choose another");
        assert_eq!(app.key(Key::Back, 1000), vec![Effect::ReadPlace(Place::Storage, String::new())], "back climbs to the top");
        app.set_place(Place::Storage, String::new(), Ok(Vec::new()), LISTED);
        assert!(app.key(Key::Back, 1000).is_empty());
        assert_eq!(app.screen(), Screen::Install, "from the top, back leaves");
    }

    #[test]
    fn a_usb_drive_shows_its_files_as_soon_as_it_is_plugged_in() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Install, &f, &i);
        let page = Screen::Choose(Place::UsbDrive);
        assert!(tap(&mut app, &f, &i, Action::Open(page)).is_empty(), "with no drive, nothing to read");
        assert_eq!(app.screen(), page);
        assert!(app.frame(&f, &i).rows.is_none(), "the page waits for one");
        assert_eq!(app.set_usb_drive(Some(UsbDrive::Shown)), vec![Effect::ReadPlace(Place::UsbDrive, String::new())], "read once shown");
        app.set_place(Place::UsbDrive, String::new(), Ok(vec![entry("ROMs", folder(2))]), LISTED);
        assert_eq!(tap(&mut app, &f, &i, Action::ChooseEntry(0)), vec![Effect::ReadPlace(Place::UsbDrive, "ROMs".into())]);
        app.set_place(Place::UsbDrive, "ROMs".into(), Ok(vec![entry("boot.img", FileKind::File)]), LISTED);
        assert_eq!(tap(&mut app, &f, &i, Action::ChooseEntry(0)), vec![Effect::InstallFile(Place::UsbDrive, "ROMs/boot.img".into())]);
        assert_eq!(app.state.source, Source::File(Place::UsbDrive));
        app.install(Event::Finished(Outcome::Failed(Failure::Unreadable("read /mnt/usb/ROMs/boot.img: Input/output error".into()))), 0);
        tap_at(&mut app, &f, &i, Action::Back, 1000);
        assert_eq!(app.screen(), page, "back to choose another");
        assert!(app.set_usb_drive(None).is_empty());
        assert_eq!(app.state.drive.path, "", "a drive pulled out leaves nothing of its folders");
        assert!(app.frame(&f, &i).rows.is_none(), "the page waits for another");
        assert!(app.key(Key::Back, 1000).is_empty());
        assert_eq!(app.screen(), Screen::Install);
        let unreadable = Some(UsbDrive::Unreadable("sdg holds no filesystem the kernel reads".into()));
        assert!(app.set_usb_drive(unreadable).is_empty(), "another page reads nothing");
        assert!(tap_at(&mut app, &f, &i, Action::Open(page), 1000).is_empty(), "nothing on the drive can be read");
    }

    #[test]
    fn a_file_waits_for_the_install_before_it_to_end() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Install, &f, &i);
        app.data_waiting(None);
        tap(&mut app, &f, &i, Action::Open(Screen::Choose(Place::Storage)));
        app.set_place(Place::Storage, String::new(), Ok(vec![entry("ota.zip", FileKind::File)]), LISTED);
        app.state.install = Install::Ending;
        assert!(tap(&mut app, &f, &i, Action::ChooseEntry(0)).is_empty());
        assert_eq!(app.screen(), Screen::Choose(Place::Storage));
        assert_eq!(app.deadline(0), Some(TOAST_MS), "it says to wait");
    }

    #[test]
    fn an_entry_held_opens_what_can_be_done_with_it_a_folder_too() {
        let (f, i) = (fonts(), info());
        let mut app = in_sdcard(&f, &i);
        let (x, y) = spot(&mut app, &f, &i, Action::OpenEntry(0));
        app.touch(Touch::Down(0, x, y), &f, 1000);
        assert_eq!(app.deadline(1000), Some(1000 + LONG_PRESS_MS), "the press is timed");
        assert!(app.tick(1000 + LONG_PRESS_MS - 1).is_empty());
        assert_eq!(app.tick(1000 + LONG_PRESS_MS), vec![Effect::Inspect { path: "/sdcard/DCIM".into(), folder: true }, Effect::Haptic], "held long enough, it opens with a tap of the motor");
        assert_eq!(app.screen(), Screen::FileInfo);
        assert_eq!(app.state.file.as_ref().map(|e| e.name.as_str()), Some("DCIM"));
        assert!(app.touch(Touch::Up(0), &f, 1500).is_empty(), "lifting does not open the folder as well");
        assert_eq!(app.screen(), Screen::FileInfo);
    }

    #[test]
    fn a_picked_entry_goes_into_the_folder_the_bar_is_used_in() {
        let (f, i) = (fonts(), info());
        let mut app = in_sdcard(&f, &i);
        hold_entry(&mut app, &f, &i, 1);
        assert!(tap(&mut app, &f, &i, Action::PickEntry(FileOp::Copy)).is_empty());
        assert_eq!(app.screen(), Screen::Files, "back to the folders to pick one");
        assert_eq!(app.state.clip, Some(Clip { op: FileOp::Copy, paths: vec!["/sdcard/a.zip".into()] }));
        assert!(app.frame(&f, &i).dock.is_some(), "the bar is held at the bottom");
        assert_eq!(tap(&mut app, &f, &i, Action::OpenEntry(0)), vec![Effect::ReadDir("/sdcard/DCIM".into())]);
        app.set_files("/sdcard/DCIM".into(), Ok(Vec::new()), LISTED);
        let paste = Effect::Paste { op: FileOp::Copy, paths: vec!["/sdcard/a.zip".into()], into: "/sdcard/DCIM".into(), clash: None };
        assert_eq!(tap(&mut app, &f, &i, Action::Paste), vec![paste]);
        app.file_job_started(FileTask::Copy { paths: vec!["/sdcard/a.zip".into()], into: "/sdcard/DCIM".into() });
        assert_eq!(app.state.clip, None, "the entry is put down once the copy starts");
        assert_eq!(app.screen(), Screen::FileJob);
        app.file_progress((50, 100), (0, 1), 0);
        assert_eq!(app.key(Key::Back, 0), Vec::new());
        assert_eq!(app.screen(), Screen::FileJob, "the page stays while the copy runs");
        app.file_job_ended(JobEnd::Done, 0);
        assert_eq!(app.screen(), Screen::Files);
        assert_eq!(app.state.job, None);
    }

    #[test]
    fn a_folder_goes_nowhere_inside_itself_and_a_move_nowhere_it_is_already() {
        let (f, i) = (fonts(), info());
        let mut app = in_sdcard(&f, &i);
        let paste = |app: &mut App, op: FileOp, path: &str| {
            app.state.clip = Some(Clip { op, paths: vec![path.into()] });
            app.toast = None;
            app.refresh();
            tap(app, &f, &i, Action::Paste)
        };
        assert!(paste(&mut app, FileOp::Copy, "/sdcard").is_empty());
        assert_eq!(app.toast.as_ref().map(|t| t.0.as_str()), Some("无法将\"sdcard\"放入其自身中"));
        assert!(paste(&mut app, FileOp::Move, "/sdcard/a.zip").is_empty());
        assert_eq!(app.toast.as_ref().map(|t| t.0.as_str()), Some("\"a.zip\"已在该文件夹中"));
        assert!(app.state.clip.is_some(), "the entry stays picked, for another folder");
        let copy = Effect::Paste { op: FileOp::Copy, paths: vec!["/sdcard/a.zip".into()], into: "/sdcard".into(), clash: None };
        assert_eq!(paste(&mut app, FileOp::Copy, "/sdcard/a.zip"), vec![copy], "a copy where the entry is makes a second one");
    }

    #[test]
    fn a_taken_name_waits_for_the_user_to_choose() {
        let (f, i) = (fonts(), info());
        let mut app = in_sdcard(&f, &i);
        let picked = || vec![String::from("/tmp/a.zip")];
        app.state.clip = Some(Clip { op: FileOp::Move, paths: picked() });
        app.file_clash(FileOp::Move, picked(), "/sdcard".into(), vec!["a.zip".into()], false);
        assert_eq!(app.screen(), Screen::Clash);
        let merge = Action::Resolve(ClashChoice::Merge);
        assert!(!app.frame(&f, &i).hits.iter().any(|h| h.action == merge), "a file is not merged into another");
        let paste = Effect::Paste { op: FileOp::Move, paths: picked(), into: "/sdcard".into(), clash: Some(ClashChoice::KeepBoth) };
        assert_eq!(tap(&mut app, &f, &i, Action::Resolve(ClashChoice::KeepBoth)), vec![paste]);
        assert_eq!(app.screen(), Screen::Files);
        app.file_clash(FileOp::Move, picked(), "/sdcard".into(), vec!["a.zip".into()], false);
        app.key(Key::Back, 0);
        assert_eq!(app.screen(), Screen::Files, "turning the choice down goes back to the folder");
        assert!(app.state.clip.is_some(), "with the entry still picked, for another folder");
        app.file_clash(FileOp::Move, picked(), "/sdcard".into(), vec!["a.zip".into()], false);
        assert!(tap(&mut app, &f, &i, Action::Resolve(ClashChoice::Skip)).is_empty(), "skipping the entry leaves nothing to do");
        assert_eq!(app.screen(), Screen::Files);
        assert_eq!(app.state.clip, None, "and nothing picked");
        let folder = || vec![String::from("/tmp/DCIM")];
        app.state.clip = Some(Clip { op: FileOp::Copy, paths: folder() });
        app.file_clash(FileOp::Copy, folder(), "/sdcard".into(), vec!["DCIM".into()], true);
        let paste = Effect::Paste { op: FileOp::Copy, paths: folder(), into: "/sdcard".into(), clash: Some(ClashChoice::Merge) };
        assert_eq!(tap(&mut app, &f, &i, merge), vec![paste], "a folder goes into the folder of its name");
    }

    #[test]
    fn a_package_or_an_image_opened_in_the_file_manager_installs_and_another_is_chosen_there() {
        let (f, i) = (fonts(), info());
        let mut app = in_sdcard(&f, &i);
        assert_eq!(tap(&mut app, &f, &i, Action::OpenEntry(1)), vec![Effect::InstallPath("/sdcard/a.zip".into())]);
        assert_eq!((app.screen(), app.state.source), (Screen::Installing, Source::Opened { drive: false }));
        assert_eq!(app.state.package_name.as_deref(), Some("a.zip"), "the page names the file");
        app.install(Event::Finished(Outcome::Refused(Refusal::Unknown)), 0);
        tap_at(&mut app, &f, &i, Action::Back, 1000);
        assert_eq!((app.screen(), &app.state.install), (Screen::Files, &Install::Idle), "another file is chosen where this one was");
        let drive = format!("{USB_DRIVE}/ROMs");
        app.set_files(drive.clone(), Ok(vec![entry("boot.img", FileKind::File)]), LISTED);
        assert_eq!(tap_at(&mut app, &f, &i, Action::OpenEntry(0), 2000), vec![Effect::InstallPath(format!("{drive}/boot.img"))]);
        assert_eq!(app.state.source, Source::Opened { drive: true }, "the page warns about pulling the drive out");
    }

    #[test]
    fn a_folder_come_back_to_from_the_terminal_is_read_again_where_it_was() {
        let (f, i) = (fonts(), info());
        let mut app = in_sdcard(&f, &i);
        let listed: Vec<FileRow> = (0..60).map(|k| entry(&format!("file-{k:02}"), FileKind::File)).collect();
        app.set_files("/sdcard".into(), Ok(listed.clone()), LISTED);
        app.frame(&f, &i);
        app.top_mut().1 = 900.0;
        tap(&mut app, &f, &i, Action::TerminalHere);
        app.term_started(20, 40);
        assert_eq!(app.key(Key::Back, 1000), vec![Effect::ReadDir("/sdcard".into())]);
        app.set_files("/sdcard".into(), Ok(listed[1..].to_vec()), LISTED);
        app.frame(&f, &i);
        assert_eq!(app.top().1, 900.0);
        app.set_files("/sdcard".into(), Ok(listed[..2].to_vec()), LISTED);
        app.frame(&f, &i);
        assert_eq!(app.top().1, 0.0, "a folder that no longer fills the page stands at its top");
    }

    #[test]
    fn a_drive_pulled_out_has_its_folder_read_again() {
        let (f, i) = (fonts(), info());
        let mut app = in_sdcard(&f, &i);
        assert!(app.set_usb_drive(Some(UsbDrive::Shown)).is_empty(), "another folder stands as it is");
        let on_drive = format!("{USB_DRIVE}/ROMs");
        app.set_files(on_drive.clone(), Ok(vec![entry("ota.zip", FileKind::File)]), LISTED);
        assert_eq!(app.set_usb_drive(None), vec![Effect::ReadDir(on_drive)]);
    }

    #[test]
    fn a_file_opened_as_an_install_ends_waits_for_it() {
        let (f, i) = (fonts(), info());
        let mut app = in_sdcard(&f, &i);
        tap(&mut app, &f, &i, Action::OpenEntry(1));
        app.install(Event::Image { kind: ImageKind::Dtbo, size: 1 << 20, partitions: slotted(&["dtbo"]) }, 0);
        let again = Effect::ReadDir("/sdcard".into());
        assert_eq!(app.key(Key::Back, 1000), vec![Effect::Cancel, again], "a script may have changed the folder");
        assert_eq!(app.screen(), Screen::Files);
        assert!(tap_at(&mut app, &f, &i, Action::OpenEntry(1), 2000).is_empty());
        assert_eq!(toast(&app), Some("上一次安装尚未结束，请稍后再试"));
    }

    #[test]
    fn the_file_page_installs_what_the_installer_takes_and_nothing_else() {
        let (f, i) = (fonts(), info());
        let mut app = in_sdcard(&f, &i);
        hold_entry(&mut app, &f, &i, 1);
        assert_eq!(tap(&mut app, &f, &i, Action::InstallEntry), vec![Effect::InstallPath("/sdcard/a.zip".into())]);
        assert_eq!(app.screen(), Screen::Installing);
        let link = FileKind::Link { target: "/sdcard/a.zip".into(), folder: false };
        let taken = [entry("boot.IMG", FileKind::File), entry("b.zip", link)];
        let left = [entry("a.txt", FileKind::File), entry("img", FileKind::File), entry("c.zip", folder(1)), entry("d.zip", FileKind::Special)];
        for (e, offered) in taken.into_iter().map(|e| (e, true)).chain(left.into_iter().map(|e| (e, false))) {
            app.state.file = Some(e);
            app.state.install = Install::Idle;
            app.stack = vec![(Screen::FileInfo, 0.0, Focus::Unset)];
            app.refresh();
            let has = app.frame(&f, &i).hits.iter().any(|h| h.action == Action::InstallEntry);
            assert_eq!(has, offered, "{:?}", app.state.file);
        }
    }

    #[test]
    fn deleting_asks_with_a_swipe_and_runs_on_its_page() {
        let (f, i) = (fonts(), info());
        let mut app = in_sdcard(&f, &i);
        hold_entry(&mut app, &f, &i, 1);
        assert!(app.frame(&f, &i).hits.iter().all(|h| h.action != Action::Confirm(Confirm::DeleteEntry)));
        tap(&mut app, &f, &i, Action::AskDelete);
        assert_eq!(swipe(&mut app, &f, &i, Confirm::DeleteEntry), vec![Effect::Delete(vec!["/sdcard/a.zip".into()])]);
        app.file_job_started(FileTask::Delete { paths: vec!["/sdcard/a.zip".into()] });
        assert_eq!(app.screen(), Screen::FileJob);
        assert_eq!(tap(&mut app, &f, &i, Action::StopJob), vec![Effect::StopJob]);
        app.key(Key::Back, 0);
        assert_eq!(app.screen(), Screen::FileJob, "it stays until stopped");
        app.file_job_ended(JobEnd::Stopped, 0);
        assert_eq!(app.screen(), Screen::FileJob, "how it ended stays to be read");
        app.key(Key::Back, 1000);
        assert_eq!(app.screen(), Screen::Files, "back past the entry's page, which was for an entry being deleted");
    }

    /// A folder of four entries with its entries being ticked.
    fn ticking(f: &Fonts, i: &DeviceInfo) -> App {
        let mut app = in_sdcard(f, i);
        let listed = vec![entry("DCIM", folder(2)), entry("Music", folder(0)), entry("a.zip", FileKind::File), entry("b.txt", FileKind::File)];
        app.set_files("/sdcard".into(), Ok(listed), LISTED);
        tap(&mut app, f, i, Action::OpenFolderMenu);
        assert!(tap(&mut app, f, i, Action::TickEntries).is_empty());
        app
    }

    /// What the list open over the folder offers, from the top; nothing
    /// while it is closed.
    fn offered(app: &mut App, f: &Fonts, i: &DeviceInfo) -> Vec<Action> {
        app.frame(f, i).menu.as_ref().map_or_else(Vec::new, |menu| menu.hits.iter().map(|h| h.action).collect())
    }

    fn ticked(app: &App) -> Vec<&str> {
        app.state.ticked.as_ref().expect("the entries are being ticked").iter().map(String::as_str).collect()
    }

    #[test]
    fn the_bars_second_button_has_the_entries_ticked_and_back_ends_it() {
        let (f, i) = (fonts(), info());
        let mut app = in_sdcard(&f, &i);
        let fr = app.frame(&f, &i);
        assert_eq!(fr.buttons.get(1), Some(&BarButton::new(Glyph::More, Action::OpenFolderMenu)), "beside the terminal's button");
        assert_eq!(fr.buttons[0].action, Action::TerminalHere);
        assert!(fr.dock.is_none() && fr.menu.is_none());
        assert!(tap(&mut app, &f, &i, Action::OpenFolderMenu).is_empty());
        assert_eq!(offered(&mut app, &f, &i), folder_choices(&[Action::TickEntries, Action::NewFolder, Action::NewFile]));
        assert!(tap(&mut app, &f, &i, Action::TickEntries).is_empty());
        assert!(!app.state.folder_menu, "the list closes as its choice is taken");
        assert_eq!(ticked(&app), [""; 0], "none is ticked to begin with");
        let fr = app.frame(&f, &i);
        assert_eq!(&*fr.title, "请选择项目");
        assert_eq!(fr.buttons, [BarButton::new(Glyph::TickAll, Action::TickAll)], "one button, which ticks them all");
        let bar: Vec<Action> = fr.dock.as_ref().expect("the bar is held at the bottom").hits.iter().map(|h| h.action).collect();
        assert_eq!(bar, [Action::PickTicked(FileOp::Copy), Action::PickTicked(FileOp::Move), Action::DeleteTicked]);
        assert!(tap(&mut app, &f, &i, Action::TickEntry(1)).is_empty(), "a row ticks its entry and opens nothing");
        assert_eq!((app.screen(), ticked(&app)), (Screen::Files, vec!["a.zip"]));
        assert_eq!(&*app.frame(&f, &i).title, "已选择 1 项");
        tap(&mut app, &f, &i, Action::TickEntry(1));
        assert_eq!(ticked(&app), [""; 0], "and unticks it");
        tap(&mut app, &f, &i, Action::TickAll);
        assert_eq!(ticked(&app), ["DCIM", "a.zip"]);
        assert_eq!(&*app.frame(&f, &i).title, "已选择 2 项");
        tap(&mut app, &f, &i, Action::TickAll);
        assert_eq!(ticked(&app), [""; 0], "with all ticked, the button unticks them");
        tap(&mut app, &f, &i, Action::TickEntry(0));
        assert!(app.key(Key::Back, 0).is_empty(), "back ends the ticking and climbs nowhere");
        assert_eq!((app.screen(), &app.state.ticked, app.state.files.path.as_str()), (Screen::Files, &None, "/sdcard"));
        assert!(answers(&mut app, &f, &i, Action::OpenFolderMenu));
        assert_eq!(app.key(Key::Back, 0), vec![Effect::ReadDir("/".into())], "and back again climbs as before");
    }

    #[test]
    fn a_row_held_while_entries_are_ticked_only_ticks_its_entry() {
        let (f, i) = (fonts(), info());
        let mut app = ticking(&f, &i);
        let (x, y) = spot(&mut app, &f, &i, Action::TickEntry(0));
        app.touch(Touch::Down(0, x, y), &f, 1000);
        assert!(app.tick(1000 + LONG_PRESS_MS).is_empty());
        assert_eq!(app.screen(), Screen::Files, "no page opens for the entry");
        app.touch(Touch::Up(0), &f, 1000 + LONG_PRESS_MS + 100);
        assert_eq!((app.screen(), ticked(&app)), (Screen::Files, vec!["DCIM"]));
    }

    #[test]
    fn an_empty_folder_and_one_with_entries_picked_offer_no_ticking() {
        let (f, i) = (fonts(), info());
        let mut app = in_sdcard(&f, &i);
        app.state.clip = Some(Clip { op: FileOp::Copy, paths: vec!["/tmp/a".into()] });
        app.refresh();
        tap(&mut app, &f, &i, Action::OpenFolderMenu);
        let make = [Action::NewFolder, Action::NewFile];
        assert_eq!(offered(&mut app, &f, &i), folder_choices(&make), "the bar at the bottom is the paste bar's");
        app.key(Key::Back, 0);
        app.state.clip = None;
        app.set_files("/sdcard/DCIM".into(), Ok(Vec::new()), LISTED);
        tap(&mut app, &f, &i, Action::OpenFolderMenu);
        assert_eq!(offered(&mut app, &f, &i), [Action::NewFolder, Action::NewFile, Action::ToggleHidden], "nothing to tick or put in order");
        app.key(Key::Back, 0);
        app.set_files("/sdcard/DCIM".into(), Err("Permission denied (os error 13)".into()), LISTED);
        assert!(!answers(&mut app, &f, &i, Action::OpenFolderMenu), "and nothing is done in a folder that could not be read");
    }

    #[test]
    fn the_folders_list_closes_at_a_touch_off_it_and_at_back() {
        let (f, i) = (fonts(), info());
        let mut app = in_sdcard(&f, &i);
        let t = app.theme();
        let touch = |app: &mut App, (x, y): (f32, f32)| {
            let mut fx = app.touch(Touch::Down(0, x, y), &f, 0);
            fx.extend(app.touch(Touch::Up(0), &f, 0));
            fx
        };
        let entry = spot(&mut app, &f, &i, Action::OpenEntry(0));
        tap(&mut app, &f, &i, Action::OpenFolderMenu);
        let off = |app: &mut App, (x, y): (f32, f32)| app.frame(&f, &i).menu.as_ref().expect("the list is open").hits.iter().all(|h| !h.rect.contains(x, y));
        assert!(off(&mut app, entry));
        assert!(touch(&mut app, entry).is_empty(), "under the list, a folder is not gone into");
        assert_eq!((app.screen(), app.state.folder_menu), (Screen::Files, false), "the touch closes the list");
        tap(&mut app, &f, &i, Action::OpenFolderMenu);
        let terminal = widgets::button_rect(&t, 0).centre();
        assert!(off(&mut app, terminal));
        assert!(touch(&mut app, terminal).is_empty(), "nor does the bar's other button answer");
        assert_eq!((app.screen(), app.state.folder_menu), (Screen::Files, false));
        tap(&mut app, &f, &i, Action::OpenFolderMenu);
        assert!(app.key(Key::Back, 0).is_empty(), "back closes the list and climbs nowhere");
        assert_eq!((app.screen(), app.state.folder_menu, app.state.files.path.as_str()), (Screen::Files, false, "/sdcard"));
        assert_eq!(app.key(Key::Back, 0), vec![Effect::ReadDir("/".into())], "and back again climbs as before");
        app.frame(&f, &i);
        assert_eq!(touch(&mut app, entry), vec![Effect::ReadDir("/sdcard/DCIM".into())], "with the list closed the folder answers again");
    }

    #[test]
    fn a_choice_of_the_folders_list_shows_held_and_is_let_go_by_sliding_off_it() {
        let (f, i) = (fonts(), info());
        let mut app = in_sdcard(&f, &i);
        let listed: Vec<FileRow> = (0..40).map(|k| entry(&format!("file-{k:02}"), FileKind::File)).collect();
        app.set_files("/sdcard".into(), Ok(listed), LISTED);
        let mut c = Canvas::new(W, H);
        app.compose(&mut c, &f, &i, "12:00", 0);
        let closed = shot(&c);
        tap(&mut app, &f, &i, Action::OpenFolderMenu);
        app.compose(&mut c, &f, &i, "12:00", 0);
        let popup = app.theme().pal.popup.r;
        let (at, size, choices) = {
            let menu = app.frame(&f, &i).menu.as_ref().expect("the list is open");
            (menu.at, (menu.canvas.w as i32, menu.canvas.h as i32), menu.hits.iter().map(|h| h.rect).collect::<Vec<Rect>>())
        };
        let end = |r: Rect| (r.x + r.w - 30.0, r.y + r.h / 2.0);
        for &choice in &choices {
            let (x, y) = end(choice);
            assert_eq!(grey_at(&c, x, y), popup, "the list's card is drawn over the folder");
        }
        let apart = (0..H as i32).flat_map(|y| (0..W as i32).map(move |x| (x, y))).filter(|&(x, y)| {
            let within = x >= at.0 && x < at.0 + size.0 && y >= at.1 && y < at.1 + size.1;
            let k = ((y as u32 * W + x as u32) * 4) as usize;
            !within && c.data[k..k + 4] != closed.data[k..k + 4]
        });
        assert_eq!(apart.count(), 0, "and nothing else of the folder changes");
        let (x, y) = spot(&mut app, &f, &i, Action::NewFolder);
        app.touch(Touch::Down(0, x, y), &f, 100);
        assert_eq!(app.state.held, [Action::NewFolder]);
        app.compose(&mut c, &f, &i, "12:00", 100);
        let (first, second) = (end(choices[0]), end(choices[1]));
        assert_eq!(grey_at(&c, first.0, first.1), popup, "the other choice stays as it was");
        assert!(grey_at(&c, second.0, second.1) < popup, "the choice under the finger darkens");
        app.touch(Touch::Move(0, x, y + 400.0), &f, 150);
        assert_eq!(app.state.held, [], "slid off, the choice is let go");
        assert!(app.touch(Touch::Up(0), &f, 200).is_empty());
        assert_eq!((app.screen(), app.state.folder_menu, app.top().1), (Screen::Files, true, 0.0), "nothing is done, and the folder stays where it was");
        let (x, y) = (W as f32 / 2.0, H as f32 - 200.0);
        app.touch(Touch::Down(0, x, y), &f, 300);
        app.touch(Touch::Up(0), &f, 300);
        app.compose(&mut c, &f, &i, "12:00", 300);
        assert!(c.data == closed.data, "closed, the folder shows as it did before the list opened");
    }

    #[test]
    fn a_folder_is_named_made_and_brought_into_view() {
        let (f, i) = (fonts(), info());
        let mut app = in_sdcard(&f, &i);
        let mut listed: Vec<FileRow> = (0..40).map(|k| entry(&format!("folder-{k:02}"), folder(1))).collect();
        app.set_files("/sdcard".into(), Ok(listed.clone()), LISTED);
        tap(&mut app, &f, &i, Action::OpenFolderMenu);
        assert!(tap(&mut app, &f, &i, Action::NewFolder).is_empty());
        assert_eq!((app.screen(), app.state.new_name.as_str(), app.state.folder_menu), (Screen::NewFolder, "", false));
        assert_eq!(&*app.frame(&f, &i).title, "新建文件夹");
        type_text(&mut app, &f, &i, "zips");
        let make = Effect::MakeFolder { into: "/sdcard".into(), name: "zips".into() };
        assert_eq!(tap(&mut app, &f, &i, Action::Type(Cap::Enter)), vec![make]);
        assert_eq!(app.screen(), Screen::NewFolder, "the page stays until it hears how that went");
        listed.push(entry("zips", folder(0)));
        app.set_files("/sdcard".into(), Ok(listed), LISTED);
        app.folder_made(Ok("zips".into()), 1000);
        assert_eq!((app.screen(), app.toast.is_none()), (Screen::Files, true));
        let t = app.theme();
        let fr = app.frame(&f, &i);
        let row = fr.rows.as_ref().expect("the folder lists its entries").rect(40, fr.canvas.w as f32);
        let scroll = app.top().1;
        assert!(scroll > 0.0, "the folder scrolls to the one made");
        assert!(row.y - scroll >= widgets::bar_bottom(&t) && row.y + row.h - scroll <= H as f32, "which shows whole: {row:?} at {scroll}");
        assert_eq!(lit(&mut app, &f, &i), Some(Stop::Hit(Action::OpenEntry(40))), "and the keys are on it");
        assert_eq!(app.key(Key::Back, 2000), vec![Effect::ReadDir("/".into())], "the page it was named on is gone");
    }

    #[test]
    fn a_message_stands_above_the_bar_and_the_keys_a_page_holds_at_the_bottom() {
        let (f, i) = (fonts(), info());
        let mut app = in_sdcard(&f, &i);
        let t = app.theme();
        // The rows a message changes on the screen: the first and the last.
        let said = |app: &mut App| {
            let (mut with, mut without) = (Canvas::new(W, H), Canvas::new(W, H));
            app.compose(&mut with, &f, &i, "12:00", 0);
            app.toast = None;
            app.refresh();
            app.compose(&mut without, &f, &i, "12:00", 0);
            let row = (W * 4) as usize;
            let changed: Vec<usize> = (0..H as usize).filter(|y| with.data[y * row..(y + 1) * row] != without.data[y * row..(y + 1) * row]).collect();
            (*changed.first().expect("the message shows") as f32, *changed.last().expect("the message shows") as f32)
        };
        app.say("已保存", 0);
        let (top, _) = said(&mut app);
        assert!((top - (H as f32 - t.m.dp(120.0))).abs() <= 1.0, "over a page that holds nothing there it stands near the bottom edge: {top}");
        tap(&mut app, &f, &i, Action::OpenFolderMenu);
        tap(&mut app, &f, &i, Action::TickEntries);
        tap(&mut app, &f, &i, Action::DeleteTicked);
        assert_eq!(toast(&app), Some("请先选择项目"));
        let bar = H as f32 - app.frame(&f, &i).dock.as_ref().expect("the bar under the ticks").canvas.h as f32;
        let (_, bottom) = said(&mut app);
        assert!(bottom < bar && bar - bottom < t.m.dp(20.0), "its capsule ends just above the bar it answers for: {bottom} over {bar}");
        app.key(Key::Back, 0);
        tap(&mut app, &f, &i, Action::OpenFolderMenu);
        tap(&mut app, &f, &i, Action::NewFolder);
        tap(&mut app, &f, &i, Action::Type(Cap::Enter));
        assert_eq!(toast(&app), Some("请输入名称"));
        let keys = H as f32 - widgets::keyboard_height(&t);
        let (top, bottom) = said(&mut app);
        assert!(bottom < keys && keys - bottom < t.m.dp(20.0), "and just above the keys a name is typed on: {bottom} over {keys}");
        assert!(top > t.m.content_top, "and under the field: {top}");
    }

    #[test]
    fn a_new_folders_name_is_turned_down_where_it_is_typed() {
        let (f, i) = (fonts(), info());
        let mut app = in_sdcard(&f, &i);
        tap(&mut app, &f, &i, Action::OpenFolderMenu);
        tap(&mut app, &f, &i, Action::NewFolder);
        for (name, why) in [
            ("", "请输入名称"),
            (".", "名称不能为\".\"或\"..\""),
            ("..", "名称不能为\".\"或\"..\""),
            ("a/b", "名称不能包含\"/\""),
            ("DCIM", "该文件夹中已有\"DCIM\""),
            ("a.zip", "该文件夹中已有\"a.zip\""),
        ] {
            app.state.new_name = name.into();
            app.toast = None;
            app.refresh();
            assert!(tap(&mut app, &f, &i, Action::Type(Cap::Enter)).is_empty(), "{name:?} makes nothing");
            assert_eq!((app.screen(), toast(&app)), (Screen::NewFolder, Some(why)), "{name:?}");
        }
        app.state.new_name = "dcim".into();
        app.refresh();
        let make = Effect::MakeFolder { into: "/sdcard".into(), name: "dcim".into() };
        assert_eq!(tap(&mut app, &f, &i, Action::Type(Cap::Enter)), vec![make], "a name not listed is the folder's to take or turn down");
        for (refused, why) in [
            (FolderRefused::Taken, "该文件夹中已有\"dcim\""),
            (FolderRefused::ReadOnly, "此位置为只读，无法新建文件夹"),
            (FolderRefused::Failed("make /sdcard/dcim: No space left on device (os error 28)".into()), "新建文件夹失败：make /sdcard/dcim: No space left on device (os error 28)"),
        ] {
            app.toast = None;
            app.folder_made(Err(refused), 0);
            assert_eq!((app.screen(), toast(&app)), (Screen::NewFolder, Some(why)), "the name can be typed again");
        }
        assert_eq!(app.state.new_name, "dcim");
        app.key(Key::Back, 5000);
        assert_eq!((app.screen(), app.state.folder_menu), (Screen::Files, false), "back leaves the folder as it was");
        tap(&mut app, &f, &i, Action::OpenFolderMenu);
        tap(&mut app, &f, &i, Action::NewFolder);
        assert_eq!(app.state.new_name, "", "and the next folder is named from nothing");
    }

    #[test]
    fn the_bar_under_the_ticks_asks_for_an_entry_first() {
        let (f, i) = (fonts(), info());
        let mut app = ticking(&f, &i);
        for (action, at) in [(Action::PickTicked(FileOp::Copy), 0), (Action::PickTicked(FileOp::Move), 10_000), (Action::DeleteTicked, 20_000)] {
            app.toast = None;
            assert!(tap_at(&mut app, &f, &i, action, at).is_empty());
            assert_eq!(toast(&app), Some("请先选择项目"), "{action:?}");
            assert_eq!((app.screen(), &app.state.clip, ticked(&app)), (Screen::Files, &None, vec![]), "{action:?}");
        }
    }

    #[test]
    fn ticked_entries_are_picked_together_and_go_where_the_bar_is_used() {
        let (f, i) = (fonts(), info());
        let mut app = ticking(&f, &i);
        for k in [3, 0, 2] {
            tap(&mut app, &f, &i, Action::TickEntry(k));
        }
        assert!(tap(&mut app, &f, &i, Action::PickTicked(FileOp::Move)).is_empty());
        let paths = || vec![String::from("/sdcard/DCIM"), "/sdcard/a.zip".into(), "/sdcard/b.txt".into()];
        assert_eq!(app.state.clip, Some(Clip { op: FileOp::Move, paths: paths() }), "in the order the folder lists them");
        assert_eq!(app.state.ticked, None, "the ticking ends as the paste bar takes its place");
        let fr = app.frame(&f, &i);
        assert_eq!(&*fr.title, "文件管理");
        let bar: Vec<Action> = fr.dock.as_ref().expect("the paste bar").hits.iter().map(|h| h.action).collect();
        assert_eq!(bar, [Action::Unpick, Action::Paste]);
        assert!(tap(&mut app, &f, &i, Action::Paste).is_empty());
        assert_eq!(toast(&app), Some("所选项目已在该文件夹中"), "a move within the folder moves nothing");
        assert_eq!(tap_at(&mut app, &f, &i, Action::OpenEntry(0), 10_000), vec![Effect::ReadDir("/sdcard/DCIM".into())]);
        app.set_files("/sdcard/DCIM".into(), Ok(vec![entry("Camera", folder(9))]), LISTED);
        app.toast = None;
        assert!(tap_at(&mut app, &f, &i, Action::Paste, 20_000).is_empty());
        assert_eq!(toast(&app), Some("无法将\"DCIM\"放入其自身中"), "one of them is the folder shown");
        assert_eq!(tap_at(&mut app, &f, &i, Action::OpenEntry(0), 30_000), vec![Effect::ReadDir("/sdcard/DCIM/Camera".into())]);
        app.set_files("/sdcard/DCIM/Camera".into(), Ok(Vec::new()), LISTED);
        app.toast = None;
        assert!(tap_at(&mut app, &f, &i, Action::Paste, 40_000).is_empty());
        assert_eq!(toast(&app), Some("无法将\"DCIM\"放入其自身中"), "or a folder above the one shown");
        assert_eq!(app.state.clip.as_ref().map(|c| c.paths.len()), Some(3), "they stay picked, for another folder");
        app.set_files("/sdcard/Music".into(), Ok(Vec::new()), LISTED);
        let paste = Effect::Paste { op: FileOp::Move, paths: paths(), into: "/sdcard/Music".into(), clash: None };
        assert_eq!(tap_at(&mut app, &f, &i, Action::Paste, 50_000), vec![paste], "all go in one piece of work");
        app.file_job_started(FileTask::Move { paths: paths(), into: "/sdcard/Music".into() });
        assert_eq!((app.screen(), &app.state.clip), (Screen::FileJob, &None));
    }

    #[test]
    fn several_taken_names_are_chosen_for_at_once() {
        let (f, i) = (fonts(), info());
        let mut app = in_sdcard(&f, &i);
        let paths = || vec![String::from("/tmp/a.zip"), "/tmp/b.txt".into(), "/tmp/c".into()];
        let clash = |app: &mut App, taken: &[&str], folders: bool| {
            app.state.clip = Some(Clip { op: FileOp::Copy, paths: paths() });
            app.file_clash(FileOp::Copy, paths(), "/sdcard".into(), taken.iter().map(|name| name.to_string()).collect(), folders);
        };
        let offered = |app: &mut App| -> Vec<Action> { app.frame(&f, &i).hits.iter().map(|h| h.action).collect() };
        let choices = |all: &[ClashChoice]| -> Vec<Action> { all.iter().map(|&choice| Action::Resolve(choice)).collect() };
        clash(&mut app, &["a.zip", "b.txt"], false);
        assert_eq!(app.screen(), Screen::Clash);
        assert_eq!(offered(&mut app), choices(&[ClashChoice::Replace, ClashChoice::Skip, ClashChoice::KeepBoth]));
        let skip = Effect::Paste { op: FileOp::Copy, paths: paths(), into: "/sdcard".into(), clash: Some(ClashChoice::Skip) };
        assert_eq!(tap(&mut app, &f, &i, Action::Resolve(ClashChoice::Skip)), vec![skip], "the entry whose name is free still goes");
        clash(&mut app, &["a.zip", "b.txt", "c"], false);
        assert!(tap(&mut app, &f, &i, Action::Resolve(ClashChoice::Skip)).is_empty(), "with every name taken, skipping leaves nothing to do");
        assert_eq!((app.screen(), &app.state.clip), (Screen::Files, &None));
        clash(&mut app, &["a.zip", "c"], true);
        let with_merge = choices(&[ClashChoice::Merge, ClashChoice::Replace, ClashChoice::Skip, ClashChoice::KeepBoth]);
        assert_eq!(offered(&mut app), with_merge, "a folder among them can go into the folder of its name");
        let merge = Effect::Paste { op: FileOp::Copy, paths: paths(), into: "/sdcard".into(), clash: Some(ClashChoice::Merge) };
        assert_eq!(tap(&mut app, &f, &i, Action::Resolve(ClashChoice::Merge)), vec![merge]);
    }

    #[test]
    fn many_taken_names_scroll_under_the_choices() {
        let (f, i) = (fonts(), info());
        let mut app = in_sdcard(&f, &i);
        let names: Vec<String> = (0..80).map(|k| format!("IMG_{k:04}.jpg")).collect();
        let paths: Vec<String> = names.iter().map(|name| format!("/tmp/{name}")).collect();
        app.file_clash(FileOp::Copy, paths, "/sdcard".into(), names, false);
        let fr = app.frame(&f, &i);
        assert!(fr.canvas.h > H, "the page grows past the screen: {}", fr.canvas.h);
        let resolve = fr.hits.iter().find(|h| h.action == Action::Resolve(ClashChoice::KeepBoth)).expect("the choices follow the names").rect;
        assert!(resolve.y + resolve.h <= fr.canvas.h as f32, "and holds its last choice");
    }

    #[test]
    fn deleting_ticked_entries_asks_how_many_with_a_swipe() {
        let (f, i) = (fonts(), info());
        let mut app = ticking(&f, &i);
        tap(&mut app, &f, &i, Action::TickEntry(1));
        tap(&mut app, &f, &i, Action::TickEntry(3));
        assert!(tap(&mut app, &f, &i, Action::DeleteTicked).is_empty(), "nothing is deleted yet");
        assert_eq!(app.screen(), Screen::DeleteEntries);
        assert_eq!(&*app.frame(&f, &i).title, "删除");
        app.key(Key::Back, 0);
        assert_eq!((app.screen(), ticked(&app)), (Screen::Files, vec!["Music", "b.txt"]), "turned down, the ticks stay");
        tap_at(&mut app, &f, &i, Action::DeleteTicked, 1000);
        let paths = || vec![String::from("/sdcard/Music"), "/sdcard/b.txt".into()];
        assert_eq!(swipe(&mut app, &f, &i, Confirm::DeleteEntries), vec![Effect::Delete(paths())]);
        app.file_job_started(FileTask::Delete { paths: paths() });
        assert_eq!((app.screen(), &app.state.ticked), (Screen::FileJob, &None), "the work takes the entries over");
        app.file_progress((0, 0), (1, 2), 1);
        app.file_job_ended(JobEnd::Stopped, 2000);
        assert_eq!(app.state.job.as_ref().map(|job| (job.task.paths().len(), job.finished)), Some((2, 1)), "one deleted, one left");
        app.key(Key::Back, 3000);
        assert_eq!(app.screen(), Screen::Files, "back past the page that asked");
        assert!(answers(&mut app, &f, &i, Action::OpenFolderMenu), "with nothing being ticked");
    }

    #[test]
    fn work_on_several_entries_that_ends_short_tells_how_many_it_was_through_with() {
        let (f, i) = (fonts(), info());
        let mut app = in_sdcard(&f, &i);
        let paths = || vec![String::from("/sdcard/a.zip"), "/sdcard/b.txt".into(), "/sdcard/c".into()];
        app.file_job_started(FileTask::Copy { paths: paths(), into: "/tmp".into() });
        app.file_progress((10, 100), (1, 9), 1);
        let running = app.frame(&f, &i).canvas.h;
        app.file_job_ended(JobEnd::Failed("write /tmp/b.txt: No space left on device (os error 28)".into()), 0);
        let several = app.frame(&f, &i).canvas.h;
        app.key(Key::Back, 1000);
        app.file_job_started(FileTask::Copy { paths: paths()[..1].to_vec(), into: "/tmp".into() });
        app.file_progress((10, 100), (0, 1), 0);
        app.file_job_ended(JobEnd::Failed("write /tmp/a.zip: No space left on device (os error 28)".into()), 2000);
        let one = app.frame(&f, &i).canvas.h;
        assert_eq!(running, one, "the pages fill the screen");
        assert_eq!(several, one);
        let card = |app: &mut App| app.frame(&f, &i).hits.iter().find(|h| h.action == Action::Back).expect("the page ends in its button").rect.y;
        let one_at = card(&mut app);
        app.key(Key::Back, 3000);
        app.file_job_started(FileTask::Copy { paths: paths(), into: "/tmp".into() });
        app.file_progress((10, 100), (1, 9), 1);
        app.file_job_ended(JobEnd::Failed("write /tmp/a.zip: No space left on device (os error 28)".into()), 4000);
        assert!(card(&mut app) > one_at + 100.0, "the counts stand between the progress and the button");
    }

    #[test]
    fn ticks_follow_the_entries_a_folder_still_lists() {
        let (f, i) = (fonts(), info());
        let mut app = ticking(&f, &i);
        tap(&mut app, &f, &i, Action::TickAll);
        app.set_files("/sdcard".into(), Ok(vec![entry("DCIM", folder(2)), entry("new.txt", FileKind::File), entry("b.txt", FileKind::File)]), LISTED);
        assert_eq!(ticked(&app), ["DCIM", "b.txt"], "read again, the folder keeps the ticks of what it still holds");
        assert_eq!(&*app.frame(&f, &i).title, "已选择 2 项");
        app.set_files("/sdcard".into(), Err("read /sdcard: Input/output error (os error 5)".into()), LISTED);
        assert_eq!(app.state.ticked, None, "a folder that cannot be read has nothing to tick");
    }

    #[test]
    fn work_that_ends_on_its_page_takes_the_title_of_how_it_ended() {
        let (f, i) = (fonts(), info());
        let mut app = in_sdcard(&f, &i);
        app.file_job_started(FileTask::Copy { paths: vec!["/sdcard/a.zip".into()], into: "/tmp".into() });
        let mut c = Canvas::new(W, H);
        app.compose(&mut c, &f, &i, "12:00", 0);
        app.file_job_ended(JobEnd::Stopped, 0);
        app.compose(&mut c, &f, &i, "12:00", 16);
        assert_eq!(app.titles.as_ref().map(|((title, _, _), _, _)| &**title), Some("复制未完成"));
    }

    #[test]
    fn an_unreadable_folder_offers_nothing_to_open() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Files, W, H, PPD);
        app.set_files("/data".into(), Err("read /data: Permission denied (os error 13)".into()), LISTED);
        let fr = app.frame(&f, &i);
        assert!(fr.hits.is_empty() && fr.rows.is_none());
    }

    #[test]
    fn a_long_folder_scrolls_to_its_last_entry_in_one_list() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Files, W, H, PPD);
        let many = Vec::from_fn(5000, |k| entry(&format!("IMG_{k:05}.jpg"), FileKind::File));
        app.set_files("/sdcard/DCIM/Camera".into(), Ok(many), LISTED);
        let rows = app.frame(&f, &i).rows.as_ref().expect("the entries are listed").count();
        assert_eq!(rows, 5000, "every entry has its row");
        let mut c = Canvas::new(W, H);
        app.compose(&mut c, &f, &i, "12:00", 0);
        let end = app.max_scroll();
        scroll_to(&mut app, &f, end, 1000);
        app.compose(&mut c, &f, &i, "12:00", 2000);
        assert!(app.drawn.len() < 40, "only the rows near the screen are kept drawn: {}", app.drawn.len());
        assert!(app.drawn.iter().any(|(k, _)| *k == 4999), "the last row shows");
        tap_at(&mut app, &f, &i, Action::OpenEntry(4999), 3000);
        assert_eq!(app.screen(), Screen::FileInfo);
        assert_eq!(app.state.file.as_ref().map(|e| e.name.as_str()), Some("IMG_04999.jpg"));
    }

    #[test]
    fn a_folder_gone_back_up_to_shows_where_it_was_left() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Advanced, W, H, PPD);
        tap(&mut app, &f, &i, Action::Open(Screen::Files));
        let folders = Vec::from_fn(300, |k| entry(&format!("dir{k:03}"), folder(k)));
        app.set_files("/".into(), Ok(folders.clone()), LISTED);
        app.frame(&f, &i);
        scroll_to(&mut app, &f, 9000.0, 0);
        let (_, y) = spot(&mut app, &f, &i, Action::OpenEntry(36));
        assert!(y > 0.0 && y < H as f32, "row 36 is on screen at {y}");
        assert_eq!(tap_at(&mut app, &f, &i, Action::OpenEntry(36), 2000), vec![Effect::ReadDir("/dir036".into())]);
        app.set_files("/dir036".into(), Ok(vec![entry("a", FileKind::File)]), LISTED);
        assert_eq!(app.top().1, 0.0, "a folder opened starts from its top");
        assert_eq!(app.key(Key::Back, 3000), vec![Effect::ReadDir("/".into())]);
        app.set_files("/".into(), Ok(folders), LISTED);
        assert_eq!(app.top().1, 9000.0, "back up, the folder is where it was left");
    }

    #[test]
    fn a_folder_opened_or_gone_back_up_to_has_its_bar_from_its_first_frame() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Advanced, W, H, PPD);
        tap(&mut app, &f, &i, Action::Open(Screen::Files));
        let folders = Vec::from_fn(300, |k| entry(&format!("dir{k:03}"), folder(k)));
        app.set_files("/".into(), Ok(folders.clone()), LISTED);
        app.frame(&f, &i);
        scroll_to(&mut app, &f, 9000.0, 0);
        app.tick(2000);
        assert_eq!((app.title.level(2000), app.bar.level(2000)), (1.0, 1.0), "scrolled down, the bar is up");
        // The runtime lists a folder as it is asked to, then goes round its
        // loop: time passes, and the next frame is the folder's first.
        let mut c = Canvas::new(W, H);
        tap_at(&mut app, &f, &i, Action::OpenEntry(36), 3000);
        app.set_files("/dir036".into(), Ok(vec![entry("a", FileKind::File)]), LISTED);
        app.tick(3008);
        app.compose(&mut c, &f, &i, "12:00", 3008);
        assert_eq!((app.title.level(3008), app.bar.level(3008)), (0.0, 0.0), "a folder opened at its top has only its large title");
        app.tick(4008);
        assert_eq!(app.key(Key::Back, 4100), vec![Effect::ReadDir("/".into())]);
        app.set_files("/".into(), Ok(folders), LISTED);
        app.tick(4108);
        app.compose(&mut c, &f, &i, "12:00", 4108);
        assert_eq!((app.title.level(4108), app.bar.level(4108)), (1.0, 1.0), "back up, the list is under the bar from the first frame");
        assert_ne!(app.deadline(4108), Some(0), "nothing eases in after it");
    }

    #[test]
    fn the_path_goes_up_from_its_capsules_even_held_under_the_bar() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Files, W, H, PPD);
        let many = Vec::from_fn(200, |k| entry(&format!("lib{k:03}.so"), FileKind::File));
        app.set_files("/system/lib64".into(), Ok(many), LISTED);
        assert_eq!(tap(&mut app, &f, &i, Action::OpenAncestor(1)), vec![Effect::ReadDir("/system".into())]);
        scroll_to(&mut app, &f, 6000.0, 0);
        app.tick(2000);
        let t = app.theme();
        let (_, y) = spot(&mut app, &f, &i, Action::OpenAncestor(0));
        assert!(y > widgets::bar_bottom(&t) && y < widgets::bar_bottom(&t) + t.m.dp(51.0), "the capsules stay under the bar: {y}");
        let mut c = Canvas::new(W, H);
        app.compose(&mut c, &f, &i, "12:00", 2000);
        let (x, _) = spot(&mut app, &f, &i, Action::OpenAncestor(0));
        let px = |c: &Canvas, x: f32, y: f32| c.data[(y as usize * W as usize + x as usize) * 4..][..3].to_vec();
        assert_eq!(px(&c, x - t.m.dp(20.0), y), vec![243, 244, 247], "the root's capsule shows over the list");
        assert_eq!(tap_at(&mut app, &f, &i, Action::OpenAncestor(0), 3000), vec![Effect::ReadDir("/".into())]);
        // The strip's empty end covers the rows beneath it.
        app.touch(Touch::Down(0, W as f32 - t.m.dp(40.0), y), &f, 4000);
        assert!(app.touch(Touch::Up(0), &f, 4000).is_empty());
        assert_eq!(app.screen(), Screen::Files);
    }

    #[test]
    fn climbing_out_of_a_folder_the_keys_come_back_to_it() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Advanced, W, H, PPD);
        tap(&mut app, &f, &i, Action::Open(Screen::Files));
        let folders = Vec::from_fn(300, |k| entry(&format!("dir{k:03}"), folder(k)));
        app.set_files("/".into(), Ok(folders.clone()), LISTED);
        app.frame(&f, &i);
        press(&mut app, Key::VolumeDown, 0);
        assert_eq!(lit(&mut app, &f, &i), Some(Stop::Hit(Action::OpenEntry(0))), "the first entry, below the path");
        for _ in 0..40 {
            press(&mut app, Key::VolumeDown, 0);
        }
        assert_eq!(lit(&mut app, &f, &i), Some(Stop::Hit(Action::OpenEntry(40))));
        app.tick(5000);
        let row = app.lit().expect("lit");
        assert!(app.shows(&row, app.top().1), "scrolled into view");
        assert_eq!(press(&mut app, Key::Power, 5000), vec![Effect::ReadDir("/dir040".into())]);
        app.set_files("/dir040".into(), Ok(vec![entry("a", FileKind::File)]), LISTED);
        assert_eq!(lit(&mut app, &f, &i), Some(Stop::Hit(Action::OpenEntry(0))), "a folder opened lights its first entry");
        assert_eq!(app.key(Key::Back, 6000), vec![Effect::ReadDir("/".into())]);
        app.set_files("/".into(), Ok(folders), LISTED);
        assert_eq!(lit(&mut app, &f, &i), Some(Stop::Hit(Action::OpenEntry(40))), "back up, the folder left is lit");
    }
}
