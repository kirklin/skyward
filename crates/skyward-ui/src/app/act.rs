//! What a control does once it is tapped, typed on or swiped.

use super::home::{detach, section_of};
use super::*;

impl App {
    /// The home page's own layout, filled in the first time any of its
    /// ordering pages is used: until then the page draws the layout the
    /// phone ships.
    pub(super) fn materialize_home(&mut self) {
        if self.state.home_sections.is_empty() && self.state.home_top.is_empty() && rest_is_default(&self.state.home_rest) {
            let l = self.state.lang;
            let (top, sections, rest) = factory(l);
            self.state.home_top = top;
            self.state.home_rest_at = Some(sections.len());
            self.state.home_sections = sections;
            self.state.home_rest = rest;
        }
    }

    /// Whether a download asked for on the download page is under way, which
    /// the page stops rather than starts.
    pub fn fetching(&self) -> bool {
        matches!(self.state.fetch, Fetch::Running { .. })
    }

    /// Carry out a tapped control.
    pub(super) fn act(&mut self, action: Action, now: u64) -> Vec<Effect> {
        let l = self.state.lang;
        match action {
            Action::Open(s) => {
                if s == Screen::Search && self.screen() == Screen::Home && !self.split_active() {
                    // The bar moves up from where it stands unfolded: a
                    // page easing there for the keys gets there at once.
                    if let Some((rest, _)) = self.seek.take() {
                        self.top_mut().1 = rest;
                    }
                    self.start_morph(true, now);
                    self.push(s);
                } else {
                    self.open(s);
                }
                return self.arrive_at(s);
            }
            Action::OpenData => return self.open_data(),
            Action::Skip => {
                if self.stack.len() > self.min_stack() {
                    self.leave(true);
                    self.stack.pop();
                    self.settle_page();
                    self.refresh();
                } else if self.split_active() {
                    self.leave(true);
                    *self.top_mut() = (Screen::About, 0.0, Focus::Unset);
                    self.settle_page();
                    self.refresh();
                } else {
                    if self.split.is_none() {
                        self.leave(true);
                    }
                    self.go_home();
                }
            }
            Action::Back | Action::CloseSearch => return self.back(now),
            Action::Theme { dark } => {
                if self.state.dark != dark {
                    self.state.dark = dark;
                    self.refresh();
                }
            }
            // The switch moves at once; the runtime then tells how the WLAN
            // came up, or went off. How it was turned is kept between
            // starts.
            Action::Toggle(Switch::Wlan) => {
                let w = self.state.wlan.as_mut().expect("the WLAN switch shows on a phone whose WLAN is brought up");
                let on = matches!(w.power, Power::Off | Power::Failed(_));
                *w = Wlan { power: if on { Power::Starting } else { Power::Off }, ..Wlan::default() };
                self.state.wlan_on = on;
                self.state.asked_join = None;
                self.refresh();
                return vec![Effect::Wlan(on)];
            }
            // The zone the system's gave the clock stays as the one chosen,
            // where it is one the pages list.
            Action::Toggle(Switch::SystemTimeZone) => {
                if self.state.follow_system_zone
                    && let Some(at) = self.state.zone_listed()
                {
                    self.state.time_zone = at;
                }
                self.state.follow_system_zone.toggle();
                self.refresh();
            }
            Action::Toggle(switch) => {
                let on = match switch {
                    Switch::Vibrate => &mut self.state.vibrate,
                    Switch::FileTransfer => &mut self.state.file_transfer,
                    Switch::Adb => &mut self.state.adb,
                    Switch::Compress => &mut self.state.compress,
                    Switch::Verify => &mut self.state.verify,
                    Switch::Signature => &mut self.state.check_signature,
                    Switch::KeepRecovery => &mut self.state.keep_recovery,
                    Switch::ShowPassword => &mut self.state.show_password,
                    Switch::KeepBackups => &mut self.state.keep_backups,
                    Switch::KeepSystems => &mut self.state.keep_systems,
                    Switch::ThermalGuard => &mut self.state.thermal_guard,
                    Switch::HomeOpen => &mut self.state.home_keep_open,
                    Switch::Wlan | Switch::SystemTimeZone | Switch::ChargeStep(_) => {
                        unreachable!("the switch is turned above")
                    }
                };
                *on = !*on;
                let now_on = *on;
                self.refresh();
                match switch {
                    Switch::FileTransfer => return vec![Effect::FileTransfer(now_on)],
                    Switch::Adb => return vec![Effect::Adb(now_on)],
                    _ => {}
                }
            }
            Action::MountToggle(i) => {
                if self.state.mount_failure.take().is_some() {
                    self.refresh();
                }
                let row = &self.state.mounts.as_ref().expect("a partition toggled is one the page lists")[i];
                let base = row.base.clone();
                return vec![if row.mounted { Effect::Unmount(base) } else { Effect::Mount(base) }];
            }
            Action::RebootTarget(i) => {
                self.state.reboot = i;
                // What emergency download does stands above its control,
                // which the page eases on to where the screen cannot hold
                // both under the choices.
                let which = reboot_confirm(TARGETS[i]);
                if which == Confirm::Edl {
                    self.bring = Some((Action::Confirm(which), Some(now)));
                }
                self.refresh();
            }
            Action::WipeItem(item) => {
                let k = WIPES.iter().position(|&w| w == item).expect("the page offers only what it lists");
                self.state.wipe[k] = !self.state.wipe[k];
                self.refresh();
            }
            // What the reset chosen wipes and keeps shows under the
            // choices, to be read on the way down to its control.
            Action::ResetKeep(keep) => {
                self.state.reset_keep = Some(keep);
                self.refresh();
            }
            // A reset that cannot start yet says what it waits for.
            Action::Confirm(Confirm::FactoryReset) if self.reset_waits(now) => {}
            Action::Confirm(_) => self.say(l.pick(texts::toast::SLIDE_RIGHT), now),
            Action::Slider(_) | Action::Pattern => {}
            Action::Sideload => match self.state.install {
                Install::Idle | Install::Finished { .. } => {
                    self.begin_install(Install::Starting, Source::Computer, None);
                    if self.screen() == Screen::Installing {
                        self.refresh();
                    } else {
                        self.open(Screen::Installing);
                    }
                    return vec![Effect::Sideload];
                }
                _ => self.say(l.pick(INSTALL_UNFINISHED), now),
            },
            Action::FlashPartition(k) => {
                if let Install::Choosing(choice) = &mut self.state.install
                    && choice.partitions[k].fits
                {
                    choice.partition = Some(k);
                    self.refresh();
                }
            }
            Action::FlashSlots(pick) => {
                if let Install::Choosing(choice) = &mut self.state.install {
                    choice.pick = pick;
                    self.refresh();
                }
            }
            Action::SystemSize(k) => {
                if let Install::SystemChoosing(choice) = &mut self.state.install {
                    choice.size = k;
                    self.refresh();
                }
            }
            Action::PickSystem(who) => {
                if self.state.systems_work.is_none() {
                    self.state.system_pick = Some(who);
                    self.state.asking_delete = false;
                    self.state.confirm = 0.0;
                    self.refresh();
                }
            }
            Action::RebootTo(target) => return vec![Effect::Reboot(target)],
            Action::EnterRecovery => return vec![Effect::EnterRecovery],
            Action::Dismiss => {
                self.go_home();
                return vec![Effect::Dismiss];
            }
            Action::PickEntry(op) => {
                let path = self.entry_path();
                self.state.clip = Some(Clip { op, paths: vec![path] });
                return self.back(now);
            }
            Action::OpenFolderMenu => {
                self.state.folder_menu = true;
                self.refresh();
            }
            Action::TickEntries => {
                self.close_menu();
                self.set_ticking(true);
            }
            Action::NewFolder | Action::NewFile => {
                self.close_menu();
                self.state.new_name.clear();
                self.state.layer = Layer::Letters;
                self.open(if action == Action::NewFolder { Screen::NewFolder } else { Screen::NewFile });
            }
            Action::TickEntry(i) => {
                let name = self.state.files.entry(i).name.clone();
                let ticked = self.state.ticked.as_mut().expect("an entry is ticked while the folder has its entries ticked");
                if !ticked.remove(&name) {
                    ticked.insert(name);
                }
                self.refresh();
            }
            Action::TickAll => {
                let entries = self.state.files.entries.as_ref().expect("entries are ticked in a folder that was read");
                let ticked = self.state.ticked.as_mut().expect("all are ticked while the folder has its entries ticked");
                if ticked.len() == entries.len() {
                    ticked.clear();
                } else {
                    ticked.extend(entries.iter().map(|e| e.name.clone()));
                }
                self.refresh();
            }
            Action::PickTicked(op) => {
                let paths = self.ticked_paths();
                if paths.is_empty() {
                    self.say(l.pick(texts::toast::CHOOSE_ENTRIES), now);
                } else {
                    self.state.clip = Some(Clip { op, paths });
                    self.set_ticking(false);
                }
            }
            Action::DeleteTicked => {
                if self.ticked_paths().is_empty() {
                    self.say(l.pick(texts::toast::CHOOSE_ENTRIES), now);
                } else {
                    self.state.confirm = 0.0;
                    self.open(Screen::DeleteEntries);
                }
            }
            // A folder cannot go inside itself, and entries moved to the
            // folder they are in stay put: they stay picked for another
            // folder.
            Action::Paste => {
                let clip = self.state.clip.clone().expect("only picked entries are pasted");
                let folder = std::path::Path::new(&self.state.files.path);
                let named = |path: &String| file_name(path).unwrap_or_else(|| path.clone());
                let staying = clip.op == FileOp::Move && clip.paths.iter().all(|p| std::path::Path::new(p).parent() == Some(folder));
                if let Some(around) = clip.paths.iter().find(|p| folder.starts_with(p)) {
                    self.say(&texts::toast::inside_itself(l, named(around)), now);
                } else if let (true, [one]) = (staying, &clip.paths[..]) {
                    self.say(&texts::toast::already_there(l, named(one)), now);
                } else if staying {
                    self.say(l.pick(texts::toast::ALL_ALREADY_THERE), now);
                } else {
                    return vec![Effect::Paste { op: clip.op, paths: clip.paths, into: self.state.files.path.clone(), clash: None }];
                }
            }
            Action::Unpick => {
                self.state.clip = None;
                self.refresh();
            }
            Action::RenameEntry => {
                self.state.new_name = self.state.file.as_ref().expect("the file page shows an entry").name.as_str().into();
                self.state.layer = Layer::Letters;
                self.open(Screen::Rename);
            }
            Action::EditEntry => return vec![Effect::OpenText(self.entry_path())],
            Action::InstallEntry => {
                let size = self.state.file.as_ref().expect("the file page shows an entry").size;
                return self.install_opened(self.entry_path(), size, now);
            }
            Action::SaveText | Action::LeaveEditor { save: true } => {
                self.leaving_saved = action != Action::SaveText;
                let ed = self.state.editor.as_ref().expect("the editor page shows a file");
                return vec![Effect::SaveText { path: ed.path.clone(), bytes: ed.bytes() }];
            }
            Action::LeaveEditor { save: false } => self.leave_editor(),
            Action::OpenPermissions => self.open(Screen::Permissions),
            Action::ModeBit(bit) => {
                let mode = self.state.file.as_ref().expect("the permissions page shows an entry").mode;
                return vec![Effect::SetMode { path: self.entry_path(), mode: (mode ^ bit) & 0o7777 }];
            }
            Action::AskDelete => {
                self.state.asking_delete = true;
                self.state.confirm = 0.0;
                self.refresh();
            }
            Action::Resolve(choice) => {
                let Clash { clip, into, taken, .. } = self.state.clash.take().expect("a choice answers a clash");
                self.leave(true);
                self.stack.pop();
                self.settle_page();
                self.refresh();
                // Skipping every entry picked leaves nothing to do.
                if choice == ClashChoice::Skip && taken.len() == clip.paths.len() {
                    self.state.clip = None;
                    return Vec::new();
                }
                return vec![Effect::Paste { op: clip.op, paths: clip.paths, into, clash: Some(choice) }];
            }
            Action::StopJob => {
                let job = self.state.job.as_mut().expect("only work under way is stopped");
                if job.outcome.is_none() && !job.stopping {
                    job.stopping = true;
                    self.refresh();
                    return vec![Effect::StopJob];
                }
            }
            Action::StopRelabel => {
                let job = self.state.relabel.as_mut().expect("only work under way is stopped");
                if job.outcome.is_none() && !job.stopping {
                    job.stopping = true;
                    self.refresh();
                    return vec![Effect::StopRelabel];
                }
            }
            Action::OpenFilesystem(k) => {
                self.state.fs_chosen = k;
                self.state.fs_action = FsAction::Repair;
                self.open(Screen::Filesystem);
            }
            Action::ChooseFs(choice) => {
                let row = self.fs_row().expect("the page of a partition shows one that was read");
                let action = match choice {
                    FsChoice::Repair => FsAction::Repair,
                    FsChoice::Remake(k) => FsAction::Remake(row.others[k].clone()),
                };
                self.state.fs_action = action;
                self.refresh();
            }
            Action::ScreenOff(k) => {
                self.state.screen_off = k;
                self.refresh();
            }
            Action::TimeZone(k) => {
                self.state.time_zone = k;
                self.state.follow_system_zone = false;
                self.refresh();
            }
            Action::Language(l) => {
                self.state.lang = l;
                self.state.language_chosen = true;
                self.refresh();
            }
            Action::BackupPart(k) => {
                self.state.backup[k].toggle();
                self.refresh();
            }
            Action::BackupTo(place) => {
                self.state.backup_to = place;
                self.refresh();
            }
            // All a backup holds is ticked to restore at first.
            Action::OpenBackup(i) => {
                let entry = self.state.backups[i].clone();
                let parts = entry.held.as_ref().map_or([false; 5], |h| h.parts);
                self.state.restore = Some((entry, parts));
                self.state.asking_delete = false;
                self.open(Screen::RestoreBackup);
            }
            Action::RestorePart(k) => {
                let (_, parts) = self.state.restore.as_mut().expect("the restore page shows a backup");
                parts[k].toggle();
                self.refresh();
            }
            Action::NameBackup(field) => self.name_backup(field),
            Action::TypeIntoBackup(field) => {
                let naming = self.state.naming.as_mut().expect("the fields are on the page that names a backup");
                if naming.field != field {
                    naming.field = field;
                    self.refresh();
                }
            }
            Action::StopBackup => {
                let job = self.state.backup_job.as_mut().expect("only work under way is stopped");
                if job.outcome.is_none() && !job.stopping {
                    job.stopping = true;
                    self.refresh();
                    return vec![Effect::StopBackup];
                }
            }
            Action::LogPart(k) => {
                self.state.logs[k].toggle();
                self.refresh();
            }
            Action::LogsTo(k) => {
                self.state.logs_to = k;
                self.refresh();
            }
            Action::ExportLogs => {
                let (logs, storage) = (self.state.logs_chosen(), self.state.logs_to == 1);
                if logs.is_empty() {
                    self.say(l.pick(texts::toast::CHOOSE_LOGS), now);
                } else if storage && !self.state.data.storage_open() {
                    self.say(l.pick(DECRYPT_FIRST), now);
                } else {
                    return vec![Effect::ExportLogs { logs, storage }];
                }
            }
            Action::PickSlot(slot) => {
                self.state.next_slot = Some(slot);
                self.refresh();
            }
            // A key let go once the screen lock takes nothing types nothing.
            Action::Type(_) if self.screen() == Screen::Decrypt && !self.lock_takes() => {}
            Action::Type(cap) if self.screen() == Screen::Terminal => return self.term_typed(cap),
            Action::Type(cap) if self.screen() == Screen::Editor => self.edit_typed(cap),
            Action::Type(cap) => return self.type_key(cap, now),
            Action::Edit(part) => self.edit_part(part, now),
            Action::TermKey(key) => {
                let Some(term) = self.term.as_mut() else { return Vec::new() };
                let bytes = term.key(key);
                let running = term.running;
                self.refresh();
                if running && !bytes.is_empty() {
                    return vec![Effect::TermInput(bytes)];
                }
            }
            Action::ClearSearch => {
                self.state.search.clear();
                self.edits += 1;
                self.refresh();
            }
            Action::OpenEntry(i) => {
                let entry = self.state.files.entry(i).clone();
                match entry.kind {
                    FileKind::Folder { .. } | FileKind::Link { folder: true, .. } => {
                        let scroll = self.top().1;
                        self.state.files.leave(scroll);
                        return vec![Effect::ReadDir(self.state.files.inside(&entry.name))];
                    }
                    FileKind::File if matches!(files::file_type(&entry.name), FileType::Text | FileType::Code) => {
                        return vec![Effect::OpenText(self.state.files.inside(&entry.name))];
                    }
                    _ if installs(&entry) => {
                        let path = self.state.files.inside(&entry.name);
                        return self.install_opened(path, entry.size, now);
                    }
                    FileKind::File | FileKind::Link { folder: false, .. } | FileKind::Special => {
                        self.state.file = Some(entry);
                        self.open(Screen::FileInfo);
                    }
                }
            }
            // A shell already running goes to the folder; otherwise one starts
            // there.
            Action::TerminalHere => {
                let folder = self.state.files.path.clone();
                let running = self.term.as_ref().is_some_and(|term| term.running);
                self.open(Screen::Terminal);
                self.state.layer = Layer::Letters;
                if running {
                    return vec![Effect::ShellTo(folder)];
                }
                self.shell_folder = folder.clone();
                return vec![Effect::StartShell(folder)];
            }
            Action::ChooseEntry(i) => {
                let screen = self.screen();
                let Screen::Choose(place) = screen else { unreachable!("only a place's folder is chosen in") };
                let folder = self.state.folder(screen);
                let entry = folder.entry(i).clone();
                let path = folder.inside(&entry.name);
                match entry.kind {
                    FileKind::Folder { .. } | FileKind::Link { folder: true, .. } => {
                        let scroll = self.top().1;
                        self.state.folder_mut(screen).leave(scroll);
                        return vec![Effect::ReadPlace(place, path)];
                    }
                    FileKind::File | FileKind::Link { folder: false, .. } => return self.install_file(place, path, entry.size, now),
                    FileKind::Special => unreachable!("a place lists no special files"),
                }
            }
            Action::OpenAncestor(depth) => {
                let screen = self.screen();
                if let Some(path) = self.state.folder(screen).ancestor(depth) {
                    return vec![match screen {
                        Screen::Choose(place) => Effect::ReadPlace(place, path),
                        _ => Effect::ReadDir(path),
                    }];
                }
            }
            Action::JoinNetwork(i) => {
                let w = self.state.wlan.as_ref().expect("networks show on a phone whose WLAN is brought up");
                // A scan may have changed the list since the page was drawn.
                let Some(network) = w.networks.get(i).cloned() else { return Vec::new() };
                if w.joined.as_ref().is_some_and(|j| j.ssid == network.ssid) {
                    return self.act(Action::OpenJoined, now);
                }
                // One joined before is joined with the password kept for
                // it, and no password is asked for.
                let kept = self.state.saved.of(&network).map(|n| n.password.clone());
                match (network.security, kept) {
                    (Security::Wep, _) => self.say(l.pick(texts::toast::WEP_UNSUPPORTED), now),
                    (Security::Enterprise, _) => self.say(l.pick(texts::toast::ENTERPRISE_UNSUPPORTED), now),
                    (_, Some(password)) => return vec![self.join_wlan(network.ssid, network.name, network.security, password, true)],
                    (s, None) if s.password() => self.ask_password(network),
                    (_, None) => return vec![self.join_wlan(network.ssid, network.name, network.security, Secret::default(), false)],
                }
            }
            Action::NetworkDetails(i) => {
                let w = self.state.wlan.as_ref().expect("networks show on a phone whose WLAN is brought up");
                let Some(network) = w.networks.get(i).cloned() else { return Vec::new() };
                self.state.details = Some(network);
                self.open(Screen::WlanNetwork);
            }
            // A network out of range is shown as it was joined.
            Action::SavedDetails(i) => {
                let Some(kept) = self.state.saved.all().get(i) else { return Vec::new() };
                self.state.details =
                    Some(Network { ssid: kept.ssid.clone(), name: kept.name(), signal: 0, frequency: 0, bands: Default::default(), security: kept.security });
                self.open(Screen::WlanNetwork);
            }
            Action::OpenJoined | Action::JoinedDetails => {
                let w = self.state.wlan.as_ref().expect("a network is chosen on a phone whose WLAN is brought up");
                let Some(j) = w.joined.clone() else { return Vec::new() };
                // As found, where it still is; as it was chosen otherwise.
                let found = w.networks.iter().find(|n| n.ssid == j.ssid).cloned();
                let network = found.unwrap_or(Network {
                    ssid: j.ssid,
                    name: j.name,
                    signal: 0,
                    frequency: 0,
                    bands: Default::default(),
                    security: j.security,
                });
                if action == Action::OpenJoined && j.stage == Joining::WrongPassword {
                    self.ask_password(network);
                } else {
                    self.state.details = Some(network);
                    self.open(Screen::WlanNetwork);
                }
            }
            Action::LeaveNetwork => {
                let w = self.state.wlan.as_ref().expect("a network is left on a phone whose WLAN is brought up");
                let Some(ssid) = w.joined.as_ref().map(|j| j.ssid.clone()) else { return Vec::new() };
                if !self.state.left.contains(&ssid) {
                    self.state.left.push(ssid);
                }
                self.state.asked_join = None;
                let mut fx = self.back(now);
                fx.push(Effect::LeaveWlan);
                return fx;
            }
            Action::ForgetNetwork => {
                let ssid = self.state.details.as_ref().expect("a network is forgotten on its details page").ssid.clone();
                let w = self.state.wlan.as_ref().expect("a network is forgotten on a phone whose WLAN is brought up");
                let joined = w.joined.as_ref().is_some_and(|j| j.ssid == ssid);
                self.state.saved.forget(&ssid);
                self.state.left.retain(|left| *left != ssid);
                let mut fx = self.back(now);
                if joined {
                    self.state.asked_join = None;
                    fx.push(Effect::LeaveWlan);
                }
                return fx;
            }
            Action::Rescan => return vec![Effect::ScanWlan],
            Action::AddNetwork => {
                self.state.adding = Some(Adding { name: Line::default(), security: Security::Open, field: Field::Name, choosing: false });
                self.state.password.clear();
                self.state.show_password = false;
                self.state.layer = Layer::Letters;
                self.open(Screen::WlanAdd);
            }
            Action::TypeInto(field) => {
                let a = self.state.adding.as_mut().expect("the fields are on the page that adds a network");
                if a.field != field {
                    a.field = field;
                    self.refresh();
                }
            }
            Action::ChooseSecurity => {
                self.state.adding.as_mut().expect("the protection is on the page that adds a network").choosing = true;
                // The page draws the row held down while its list is open.
                self.row_press = None;
                self.row_art = None;
                self.refresh();
            }
            Action::PickSecurity(security) => {
                let a = self.state.adding.as_mut().expect("the protections open on the page that adds a network");
                a.security = security;
                a.choosing = false;
                // With no password to type, the keyboard types the name.
                if !security.password() {
                    a.field = Field::Name;
                }
                self.refresh();
            }
            // The keyboard types into the page's one field already; where
            // on it the finger is puts its cursor, as the touch is read.
            Action::Caret => {}
            Action::CloseChoices => {
                self.state.adding.as_mut().expect("the protections open on the page that adds a network").choosing = false;
                self.refresh();
            }
            // Asking takes a network, which the WLAN page joins.
            Action::CheckUpdate => {
                if !self.state.online() {
                    self.open(Screen::Wlan);
                    return self.arrive_at(Screen::Wlan);
                }
                if self.state.check != Check::Asking {
                    self.state.check = Check::Asking;
                    self.refresh();
                    return vec![Effect::CheckUpdate];
                }
            }
            // The package goes to internal storage, which the decrypt page
            // opens, over a network the WLAN page joins.
            Action::Download => {
                let release = self.state.newest().expect("the download is offered for the newest system").clone();
                if !self.state.data.storage_open() {
                    self.open(Screen::Decrypt);
                    return self.arrive_at(Screen::Decrypt);
                }
                if !self.state.online() {
                    self.open(Screen::Wlan);
                    return self.arrive_at(Screen::Wlan);
                }
                if !self.state.downloading() {
                    self.state.download = Some(DownloadJob { progress: None, rate: 0, waiting: false, outcome: None, stopping: false });
                    self.refresh();
                    return vec![Effect::Download(release)];
                }
            }
            Action::StopDownload => {
                let job = self.state.download.as_mut().expect("only a download under way is stopped");
                if job.outcome.is_none() && !job.stopping {
                    job.stopping = true;
                    self.refresh();
                    return vec![Effect::StopDownload];
                }
            }
            Action::InstallDownloaded => {
                let name = self.state.newest().expect("the package installed is the newest system's").name.clone();
                let Have::Whole(size) = self.state.have else { unreachable!("only a whole package is offered to install") };
                return self.install_file(Place::Storage, format!("{DOWNLOADS}/{name}"), size, now);
            }
            // Asking takes a network, which the WLAN page joins.
            Action::CheckSkyward => {
                if !self.state.online() {
                    self.open(Screen::Wlan);
                    return self.arrive_at(Screen::Wlan);
                }
                if self.state.skyward_check != SkywardCheck::Asking {
                    self.state.skyward_check = SkywardCheck::Asking;
                    self.refresh();
                    return vec![Effect::CheckSkyward];
                }
            }
            // The build goes into the recovery partitions an install may
            // write too, so one waits for the other.
            Action::UpdateSkyward => {
                let build = self.state.skyward_newest().and_then(|n| n.build.clone()).expect("the update is offered for the newest release's build");
                if !self.state.online() {
                    self.open(Screen::Wlan);
                    return self.arrive_at(Screen::Wlan);
                }
                if !matches!(self.state.install, Install::Idle | Install::Finished { .. }) {
                    self.say(l.pick(INSTALL_UNFINISHED), now);
                    return Vec::new();
                }
                if !self.state.updating_skyward() {
                    self.state.skyward_job = Some(SkywardJob { stage: None, rate: 0, waiting: false, outcome: None, stopping: false });
                    self.refresh();
                    return vec![Effect::UpdateSkyward(build)];
                }
            }
            // Only the download stops: writing, once begun, goes on to its
            // end.
            Action::StopSkywardUpdate => {
                let job = self.state.skyward_job.as_mut().expect("only an update under way is stopped");
                if job.outcome.is_none() && !job.stopping && !matches!(job.stage, Some(SkywardStage::Write { .. })) {
                    job.stopping = true;
                    self.refresh();
                    return vec![Effect::StopSkywardUpdate];
                }
            }
            Action::Unavailable(text) => self.say(text, now),
            Action::FilesOtg => return vec![Effect::FindImages { storage: true, usb: true }],
            Action::AccentReset => {
                self.state.accent = None;
                self.refresh();
            }
            Action::AppPage(by) => {
                self.state.app_page_taps += 1;
                let page = self.state.app_page as i32 + by;
                self.state.app_page = page.max(0) as usize;
                self.refresh();
                return Vec::new();
            }
            Action::ApplyStatic => {
                let s = &self.state.static_ip;
                let (address, mask, gateway, dns) = (s.address.trim().to_string(), s.mask.trim().to_string(), s.gateway.trim().to_string(), s.dns.trim().to_string());
                if address.is_empty() || mask.is_empty() {
                    self.report("地址与掩码都要填", now);
                    return Vec::new();
                }
                self.state.static_on = true;
                return vec![Effect::WlanStatic { address, mask, gateway, dns }];
            }
            Action::Avb(which) => {
                let (mut verity, mut verification) = match (self.state.avb_pending, &self.state.avb) {
                    (Some(pending), _) => pending,
                    (None, Some(Ok(now))) => *now,
                    _ => (true, true),
                };
                if which {
                    verification = !verification;
                } else {
                    verity = !verity;
                }
                self.state.avb_pending = Some((verity, verification));
                self.refresh();
            }
            Action::BackgroundReset => {
                self.state.background = None;
                self.refresh();
            }
            Action::DataAppOpen(k) => {
                self.state.app_at = Some(k);
                self.state.sys_at = None;
                return self.act(Action::Open(Screen::DataAppInfo), now);
            }
            // 卸载要先滑动确认：这里只把卡片立起来，真删在 Confirm 里。
            Action::DataAppRemove(k) => {
                let Some(Ok(list)) = &self.state.apps else { return Vec::new() };
                if list.get(k).is_none() {
                    return Vec::new();
                }
                self.state.app_confirm = Some(k);
                self.refresh();
                return Vec::new();
            }
            // 列表点到一行：打开这一行的详情，那儿才有开关和卸载。
            Action::DumpNow => {
                if let Some(name) = self.dumped_name() {
                    if !self.state.place_open(self.state.backup_to) {
                        let l = self.state.lang;
                        self.say(
                            match self.state.backup_to {
                                Place::Storage => l.pick3(["内部存储还没打开，先解密", "內部儲存空間還沒開啟，先解密", "Internal storage is not open yet. Decrypt first"]),
                                Place::UsbDrive => l.pick3(["U 盘还没连上", "USB 隨身碟還沒連上", "No USB drive is connected yet"]),
                            },
                            now,
                        );
                    } else {
                        let path = self.dumped_path(&name, now);
                        return vec![Effect::DumpImage { name, path }];
                    }
                }
            }
            Action::EditHomeTitle => {
                self.state.home_title_edit = crate::line::Line::from(self.state.home_title.as_str());
                self.state.layer = Layer::Letters;
                self.open(Screen::HomeTitle);
            }
            Action::EntryNameReset => {
                if let Some(entry) = self.state.entry_edit.take() {
                    self.state.entry_names.remove(entry.id());
                    self.refresh();
                }
                return self.back(now);
            }
            Action::FetchFromFile => {
                let at = "/sdcard/Download/link.txt";
                match std::fs::read_to_string(at) {
                    Ok(text) => {
                        let url = text.lines().map(str::trim).find(|line| !line.is_empty()).unwrap_or("").to_string();
                        let said = match url.is_empty() {
                            true => self.state.lang.pick3(["文件里没有链接", "檔案裡沒有連結", "The file holds no link"]).to_string(),
                            false => {
                                self.state.fetch_url = url;
                                tr!(self.state.lang, "已从文件读入链接", "已從檔案讀入連結", "The link was taken from the file").to_string()
                            }
                        };
                        self.say(&said, now);
                    }
                    Err(e) => {
                        let said = format!("{at}: {e}");
                        self.say(&said, now);
                    }
                }
                self.dirty = true;
            }
            // The folder served is the file manager's own: the switch serves
            // it or stops serving it, and changing it opens the file manager,
            // which the page returns to.
            Action::FetchStart => {
                let url = self.state.fetch_url.trim().to_string();
                if url.is_empty() {
                    self.say(self.state.lang.pick3(["请先输入网址", "請先輸入網址", "Type an address first"]), now);
                } else if self.fetching() {
                    self.say(self.state.lang.pick3(["已有下载在进行", "已有下載在進行", "A download is under way"]), now);
                } else {
                    self.state.fetch = Fetch::Running { done: 0, total: None };
                    return vec![Effect::Fetch(url)];
                }
            }
            Action::FetchStop => {
                if self.fetching() {
                    return vec![Effect::StopFetch];
                }
            }
            // An address too long to type can be put in a file from a computer
            // and taken from there with one tap.
            Action::FoldPalette(at) => {
                if let Some(open) = self.state.palette_open.get_mut(at) {
                    *open = !*open;
                }
                self.refresh();
            }
            // 给栏目图标挑一个预设色，或用主题自带的（2026-11-28）。
            Action::HomeDeleteSection(i) => {
                self.materialize_home();
                if i < self.state.home_sections.len() {
                    // 「其他」排在删掉的那栏后面时，位置往前挪一格。
                    if let Some(at) = self.state.home_rest_at
                        && i < at
                    {
                        self.state.home_rest_at = Some(at - 1);
                    }
                    let gone = self.state.home_sections.remove(i);
                    self.state.home_rest.extend(gone.entries);
                    self.state.home_pick = None;
                    self.state.section_view = None;
                    // 在二级页删的，退回去；在别处删的只是刷新。
                    if self.screen() == Screen::HomeSectionView {
                        return self.back(now);
                    }
                    self.refresh();
                }
            }
            Action::HomeEditSection(i) => {
                self.materialize_home();
                self.state.section_rest = false;
                if let Some(section) = self.state.home_sections.get(i) {
                    self.state.section_name = crate::line::Line::from(section.name.as_str());
                    self.state.section_icon = section.icon;
                    self.state.section_edit = Some(i);
                    self.state.layer = Layer::Letters;
                    self.open(Screen::HomeSection);
                }
            }
            Action::HomeNewSection => {
                self.materialize_home();
                self.state.section_rest = false;
                self.state.section_edit = None;
                self.state.section_name.clear();
                self.state.section_icon = crate::icons::Icon::Layers;
                self.state.layer = Layer::Letters;
                self.open(Screen::HomeSection);
            }
            Action::HomeOpenSection(i) => {
                // 第一次用的时候分组只在显示层（首页拿 `factory` 画的），`state`
                // 里还是空的：不先落地，这里 `i < len` 永远不成立，点栏标题
                // 什么都不发生 —— 真机上就是「文件模块这一栏点不开，里面的
                // 文件管理、模块管理也进不去」（2026-11-30 用户报的）。
                self.materialize_home();
                if i < self.state.home_sections.len() {
                    self.state.section_view = Some(i);
                    self.state.home_pick = None;
                    self.open(Screen::HomeSectionView);
                }
            }
            Action::HomePick(entry) => {
                self.materialize_home();
                self.state.home_pick = if self.state.home_pick == Some(entry) { None } else { Some(entry) };
                self.refresh();
            }
            Action::HomePlace(at) => {
                self.materialize_home();
                let Some(picked) = self.state.home_pick.take() else { return Vec::new() };
                if picked == at {
                    self.refresh();
                    return Vec::new();
                }
                let in_top = self.state.home_top.contains(&at);
                let target = if in_top { None } else { section_of(&self.state.home_sections, at) };
                detach(&mut self.state.home_sections, &mut self.state.home_top, &mut self.state.home_rest, picked);
                if in_top {
                    let pos = self.state.home_top.iter().position(|e| *e == at).unwrap_or(0);
                    self.state.home_top.insert(pos, picked);
                } else {
                    match target {
                        Some(i) if i < self.state.home_sections.len() => {
                            let pos = self.state.home_sections[i].entries.iter().position(|e| *e == at).unwrap_or(0);
                            self.state.home_sections[i].entries.insert(pos, picked);
                        }
                        _ => {
                            let pos = self.state.home_rest.iter().position(|e| *e == at).unwrap_or(0);
                            self.state.home_rest.insert(pos, picked);
                        }
                    }
                }
                self.refresh();
            }
            Action::HomeReset => {
                // 恢复的是出厂的摆法本身：顶置四条、三栏、其余进「其他」。
                // 以前这里是「清空 top，其余全塞进其他」，点完变成「四栏 + 其他 6 条」，
                // 跟出厂（`factory`）不是一回事（2026-11-28 用户按出来才发现）。
                let (top, sections, rest) = home::factory(l);
                self.state.entry_names.clear();
                self.state.home_title.clear();
                self.state.home_rest_at = None;
                self.state.home_sections = sections;
                self.state.home_rest_collapsed = true;
                self.state.home_rest_name.clear();
                self.state.home_top = top;
                self.state.home_rest = rest;
                self.state.home_pick = None;
                self.state.home_grab = None;
                self.refresh();
            }
            Action::HomeShiftSection { at, up } => {
                self.materialize_home();
                let len = self.state.home_sections.len();
                let to = if up { at.checked_sub(1) } else { (at + 1 < len).then_some(at + 1) };
                if let Some(to) = to {
                    self.state.home_sections.swap(at, to);
                    if self.state.section_view == Some(at) {
                        self.state.section_view = Some(to);
                    }
                    // 从原来的位置滑到新的位置，不是一下跳过去（2026-11-28）。
                    self.state.home_slide = Some((to, if up { 3.2 } else { -3.2 }));
                    self.refresh();
                }
            }
            // 「其他」在各栏之间挪：它不能删，只能挪。
            Action::HomeToSection(section) => {
                self.materialize_home();
                let Some(picked) = self.state.home_pick.take() else { return Vec::new() };
                detach(&mut self.state.home_sections, &mut self.state.home_top, &mut self.state.home_rest, picked);
                match section {
                    Some(i) if i < self.state.home_sections.len() => self.state.home_sections[i].entries.push(picked),
                    _ => self.state.home_rest.push(picked),
                }
                self.refresh();
            }
            Action::HomeToTop => {
                self.materialize_home();
                let Some(picked) = self.state.home_pick.take() else { return Vec::new() };
                detach(&mut self.state.home_sections, &mut self.state.home_top, &mut self.state.home_rest, picked);
                self.state.home_top.push(picked);
                self.refresh();
            }
            Action::ImageAction(which) => {
                self.state.image_action = which;
                self.refresh();
            }
            Action::ImagePick(k) => {
                self.state.image_pick = if self.state.image_pick == Some(k) { None } else { Some(k) };
                self.refresh();
            }
            Action::LayoutEnter(at) => {
                // 页面把目录过滤出来单独列，这里按同一套过滤取第几个。
                if let Ok(entries) = &self.state.layout_dir.entries
                    && let Some(folder) = entries.iter().filter(|entry| matches!(entry.kind, FileKind::Folder { .. })).nth(at)
                {
                    return vec![Effect::ReadDir(self.state.layout_dir.inside(&folder.name))];
                }
            }
            Action::LayoutExportHere => {
                return vec![Effect::ExportLayoutTo { path: self.state.layout_dir.path.clone() }];
            }
            Action::LayoutPick(at) => {
                if let Ok(entries) = &self.state.layout_dir.entries
                    && let Some(file) = entries.iter().filter(|entry| matches!(entry.kind, FileKind::File) && entry.name.ends_with(".json")).nth(at)
                {
                    return vec![Effect::ImportLayout { path: self.state.layout_dir.inside(&file.name) }];
                }
            }
            Action::LayoutUp => {
                if let Some(up) = self.state.layout_dir.up() {
                    return vec![Effect::ReadDir(up)];
                }
            }
            Action::ModuleOpen(k) => {
                self.state.module_at = Some(k);
                return self.act(Action::Open(Screen::ModuleInfo), now);
            }
            // 选 KernelSU 列表里这个位置的 KMI：回到上一页，页上就写它。
            Action::ModulePage(by) => {
                let page = self.state.module_page as i32 + by;
                self.state.module_page = page.max(0) as usize;
                self.refresh();
                return Vec::new();
            }
            Action::ModuleRemove(k) => {
                let Some(Ok(list)) = &self.state.modules else { return Vec::new() };
                if list.get(k).is_none() {
                    return Vec::new();
                }
                self.state.module_confirm = Some(k);
                self.refresh();
                return Vec::new();
            }
            // 文件页上那个 zip 当成模块装：zip 里必须有 module.prop。
            Action::ModuleToggle(k) => {
                let Some(Ok(list)) = &self.state.modules else { return Vec::new() };
                let Some(m) = list.get(k) else { return Vec::new() };
                return vec![Effect::ModuleSwitch(m.id.clone(), !m.enabled)];
            }
            Action::OpenOtgEntry(i) => {
                let entry = self.state.otg.entry(i).clone();
                match entry.kind {
                    FileKind::Folder { .. } | FileKind::Link { folder: true, .. } => {
                        self.state.otg.leave(self.top().1);
                        return vec![Effect::ReadOtg(self.state.otg.inside(&entry.name))];
                    }
                    _ => {
                        self.state.file_on_drive = true;
                        self.state.file = Some(entry);
                        self.open(Screen::FileInfo);
                    }
                }
            }
            // Across to the other side, the file kept picked: the page it
            // goes to is opened so that the folder it lands in can be walked
            // to, and the bar at the foot puts it down there.
            // 数据分区的应用：点一行看详情，卸载在详情里。
            // 搜索页这次找的是应用或模块：清空查询，进搜索页说清楚范围。
            Action::PickDump(k) => {
                self.state.dump_pick = if self.state.dump_pick == Some(k) { None } else { Some(k) };
                // 选中的那条下面多出「导出」一行：把它滚进屏幕，别让人再去找
                // （2026-11-28 用户提的）。
                if self.state.dump_pick.is_some() {
                    let step = self.theme().m.row_h;
                    let at = (self.top().1 + step).min(self.max_scroll());
                    self.top_mut().1 = at;
                }
                self.refresh();
            }
            Action::SearchApps | Action::SearchModules => {
                self.state.search_scope = if matches!(action, Action::SearchApps) {
                    crate::app::SearchScope::Apps
                } else {
                    crate::app::SearchScope::Modules
                };
                self.state.search.clear();
                self.state.keys_up = false;
                return self.act(Action::Open(Screen::Search), now);
            }
            Action::StoppedEnable(k) => {
                let Some(map) = &self.state.app_disabled else { return Vec::new() };
                let stopped: Vec<String> =
                    map.iter().filter(|(_, off)| **off).map(|(package, _)| package.clone()).collect();
                let Some(package) = stopped.get(k).cloned() else { return Vec::new() };
                self.state.app_state_queued.insert(package.clone(), false);
                return vec![Effect::QueueAppState { package, disable: false }];
            }
            Action::SysAppDisable(k) => {
                let Some(list) = &self.state.sys_apps else { return Vec::new() };
                let Some(a) = list.get(k) else { return Vec::new() };
                self.state.app_state_queued.insert(a.package.clone(), true);
                return vec![Effect::QueueAppState { package: a.package.clone(), disable: true }];
            }
            Action::SysAppEnable(k) => {
                let Some(list) = &self.state.sys_apps else { return Vec::new() };
                let Some(a) = list.get(k) else { return Vec::new() };
                self.state.app_state_queued.insert(a.package.clone(), false);
                return vec![Effect::QueueAppState { package: a.package.clone(), disable: false }];
            }
            Action::SysAppExport(k) => {
                let Some(list) = &self.state.sys_apps else { return Vec::new() };
                let Some(a) = list.get(k) else { return Vec::new() };
                return vec![Effect::ExportApk { from: a.dir.clone(), name: a.package.clone() }];
            }
            // 停用/启用系统应用：包管理器的状态在系统的 data 里，recovery
            // 改不了；把请求排进队列，系统启动后由它自己执行（2026-11-23）。
            // 已停用列表里的第 k 条：排一个启用回来。
            Action::SysAppOpen(k) => {
                let Some(list) = &self.state.sys_apps else { return Vec::new() };
                if list.get(k).is_none() {
                    return Vec::new();
                }
                self.state.app_at = None;
                self.state.sys_at = Some(k);
                return self.act(Action::Open(Screen::DataAppInfo), now);
            }
            Action::SysPage(by) => {
                let page = self.state.sys_page as i32 + by;
                self.state.sys_page = page.max(0) as usize;
                self.refresh();
                return Vec::new();
            }
            // 系统应用也点得开：详情页跟用户应用是同一页，只是没有卸载，
            // 换成把安装包导出到内部存储（2026-11-19）。
            Action::TileReset => {
                self.state.tile_tint = None;
                self.refresh();
            }
            // 展开/收起一组颜色卡：3 是壁纸那一组（2026-11-28）。
            Action::UseDhcp => {
                self.state.static_on = false;
                return vec![Effect::WlanDhcp];
            }
            // 首页分栏：点一条拎起来，再点一条放到它前面；点栏标题放到那栏末尾。
            Action::VbmetaDump => return vec![Effect::VbmetaDump],
            Action::VbmetaPick(k) => {
                self.state.vbmeta_choice = Some(k);
                self.state.vbmeta_note = None;
                self.refresh();
            }
            Action::WallpaperClear => {
                self.state.wallpaper_file = None;
                self.state.wallpaper_paper = None;
                self.state.wallpaper_original = None;
                self.state.wallpaper_thumbs.clear();
                self.refresh();
                // 解锁页那一份不写在设置里：光清状态，下次开机那张老图还在
                // （2026-11-29 主人：去掉壁纸失效）。让平台层把副本也删掉。
                return vec![Effect::ClearWallpaper];
            }
            // The switch moves at once; the runtime then tells how the WLAN
            // came up, or went off.
            Action::WallpaperDirDone => {
                let path = self.state.wallpaper_dir_edit.trim().to_string();
                if !path.is_empty() && path != self.state.wallpaper_dir {
                    self.state.wallpaper_dir = path;
                }
                let mut fx = self.back(now);
                fx.push(Effect::ListWallpapers);
                return fx;
            }
            Action::WallpaperPick => {
                self.open(Screen::WallpaperBrowse);
            }
            // 剩下这些动作的页面还没接上处理：不做事，等后续轮次。
            _ => return Vec::new(),
        }
        Vec::new()
    }

    /// The field the keyboard types into on this page, where the page has
    /// fields: the lock's code is typed with no field to show it.
    pub(super) fn typing(&mut self) -> Option<&mut Line> {
        Some(match self.screen() {
            Screen::Search => &mut self.state.search,
            Screen::Editor => return self.state.editor.as_mut().and_then(Editor::bar_field),
            Screen::Rename | Screen::NewFolder | Screen::NewFile => &mut self.state.new_name,
            Screen::WlanPassword => &mut self.state.password,
            Screen::WlanAdd => {
                let a = self.state.adding.as_mut().expect("the page adds a network");
                match a.field {
                    Field::Name => &mut a.name,
                    Field::Password => &mut self.state.password,
                    // 手动 IP 那四格的输入框还没接上，先落到密码那一行。
                    Field::Address | Field::Mask | Field::Gateway | Field::Dns => &mut self.state.password,
                }
            }
            Screen::BackupName => {
                let naming = self.state.naming.as_mut().expect("the page names a backup");
                match naming.field {
                    BackupField::Name => &mut naming.name,
                    BackupField::Note => &mut naming.note,
                }
            }
            _ => return None,
        })
    }

    /// A character typed on this page's keyboard, or with none the key
    /// that takes one away: into the field where its cursor stands, or
    /// onto the end of the lock's code.
    fn typed(&mut self, ch: Option<char>) {
        if self.screen() == Screen::Decrypt {
            match ch {
                Some(ch) => self.state.code.push(ch),
                None => {
                    self.state.code.pop();
                }
            }
        } else {
            let field = self.typing().expect("the keyboard types into a field");
            match ch {
                Some(ch) => field.insert(ch),
                None => {
                    field.backspace();
                }
            }
        }
        self.edits += 1;
    }

    /// A key of the on-screen keyboard. A capital lasts one letter; return
    /// opens the first result of a search, and runs a terminal's command.
    fn type_key(&mut self, cap: Cap, now: u64) -> Vec<Effect> {
        let (l, layer) = (self.state.lang, self.state.layer);
        if self.screen() == Screen::Decrypt {
            self.entering();
        }
        match cap {
            Cap::Char(ch) => {
                let shifted = self.state.layer == Layer::Shifted;
                self.typed(Some(if shifted { ch.to_ascii_uppercase() } else { ch }));
                if shifted {
                    self.state.layer = Layer::Letters;
                }
            }
            Cap::Space => self.typed(Some(' ')),
            Cap::Backspace => self.typed(None),
            Cap::Shift => {
                self.state.layer = if self.state.layer == Layer::Shifted { Layer::Letters } else { Layer::Shifted };
            }
            Cap::Show(layer) => self.state.layer = layer,
            Cap::Enter => match self.screen() {
                Screen::Search => {
                    if let Some(first) = search::find_on(&self.state.search, l, |screen| self.state.offers(screen)).first() {
                        return self.act(Action::Open(first.screen), now);
                    }
                }
                Screen::Decrypt if self.state.code.is_empty() => self.say(l.pick(texts::toast::ENTER_LOCK), now),
                Screen::Decrypt => {
                    let code = std::mem::take(&mut self.state.code);
                    return self.unlock(code);
                }
                // A name the folder cannot take is turned down here, in
                // the user's words; an unchanged one leaves the page.
                Screen::Rename => {
                    let name = self.state.new_name.to_string();
                    let current = &self.state.file.as_ref().expect("the file page shows an entry").name;
                    let taken = self.state.files.entries.as_ref().is_ok_and(|entries| entries.iter().any(|e| e.name == name));
                    match name.as_str() {
                        "" => self.say(l.pick(texts::toast::ENTER_NAME), now),
                        "." | ".." => self.say(l.pick(texts::toast::NAME_DOTS), now),
                        _ if name.contains('/') => self.say(l.pick(texts::toast::NAME_SLASH), now),
                        _ if name == *current => return self.back(now),
                        _ if taken => self.say_taken(now),
                        _ => return vec![Effect::Rename { path: self.entry_path(), name }],
                    }
                }
                // So is the name of a folder or a file to make, which the
                // folder shown must not list already.
                screen @ (Screen::NewFolder | Screen::NewFile) => {
                    let name = self.state.new_name.to_string();
                    let taken = self.state.files.entries.as_ref().is_ok_and(|entries| entries.iter().any(|e| e.name == name));
                    let into = self.state.files.path.clone();
                    match name.as_str() {
                        "" => self.say(l.pick(texts::toast::ENTER_NAME), now),
                        "." | ".." => self.say(l.pick(texts::toast::NAME_DOTS), now),
                        _ if name.contains('/') => self.say(l.pick(texts::toast::NAME_SLASH), now),
                        _ if taken => self.say_taken(now),
                        _ if screen == Screen::NewFolder => return vec![Effect::MakeFolder { into, name }],
                        _ => return vec![Effect::MakeFile { into, name }],
                    }
                }
                Screen::BackupName => return self.backup_name_typed(now),
                // A password the network's protection cannot take is turned
                // down here; one it can goes, and the WLAN page shows how
                // joining goes.
                Screen::WlanPassword => {
                    let network = self.state.joining.clone().expect("the password page is for a network");
                    match refused(l, network.security, &self.state.password) {
                        Some(why) => self.say(why, now),
                        None => {
                            let password = Secret(self.state.password.take());
                            let mut fx = self.back(now);
                            fx.push(self.join_wlan(network.ssid, network.name, network.security, password, false));
                            return fx;
                        }
                    }
                }
                // So is a name no network can have; the keyboard then types
                // into the field turned down.
                Screen::WlanAdd => {
                    let a = self.state.adding.as_mut().expect("the page adds a network");
                    let (field, why) = match a.name.len() {
                        0 => (Field::Name, Some(l.pick(texts::toast::ENTER_NETWORK_NAME).to_string())),
                        n if n > SSID_MAX => (Field::Name, Some(texts::toast::network_name_long(l, SSID_MAX))),
                        _ if a.security.password() => (Field::Password, refused(l, a.security, &self.state.password).map(str::to_string)),
                        _ => (Field::Name, None),
                    };
                    match why {
                        Some(why) => {
                            if a.field != field {
                                a.field = field;
                                self.refresh();
                            }
                            self.say(&why, now)
                        }
                        None => {
                            let (name, security) = (a.name.to_string(), a.security);
                            let password = match security.password() {
                                true => Secret(self.state.password.take()),
                                false => Secret::default(),
                            };
                            let mut fx = self.back(now);
                            fx.push(self.join_wlan(name.clone().into_bytes(), name, security, password, false));
                            return fx;
                        }
                    }
                }
                other => unreachable!("{other:?} shows no keyboard"),
            },
        }
        // What is typed shows above the keyboard, which stays as it was
        // while its keys do.
        if matches!(cap, Cap::Char(_) | Cap::Space | Cap::Backspace) && self.state.layer == layer {
            let t = self.theme();
            self.refresh_rows(0, (t.m.h as f32 - widgets::keyboard_height(&t)).floor() as u32);
        } else {
            self.refresh();
        }
        Vec::new()
    }

    /// What a swipe-to-confirm control slid to its end does.
    pub(super) fn confirmed(&mut self, which: Confirm, now: u64) -> Vec<Effect> {
        let (l, mut fx) = (self.state.lang, Vec::new());
        match which {
            // Each of the reboot page's two controls restarts only to what
            // the page showed with it: a knob slid while the choice moved
            // between emergency download and the rest restarts nothing.
            Confirm::Reboot | Confirm::Edl => {
                let target = TARGETS[self.state.reboot];
                if reboot_confirm(target) == which {
                    fx.push(Effect::Reboot(target));
                }
            }
            Confirm::Wipe => {
                let chosen: Vec<Wipe> = WIPES.iter().zip(self.state.wipe).filter(|(_, on)| *on).map(|(&w, _)| w).collect();
                match chosen.is_empty() {
                    true => self.say(l.pick(texts::toast::CHOOSE_WIPE), now),
                    false => fx.push(Effect::Wipe(chosen)),
                }
            }
            Confirm::Install | Confirm::InstallWipe => {
                if let Install::Confirming { version, .. } = &self.state.install {
                    self.state.install = Install::Updating { version: version.clone(), stage: None, overwriting: false };
                    fx.push(Effect::Install);
                    self.refresh();
                }
            }
            Confirm::RunScript => {
                if self.state.install == Install::ConfirmingScript {
                    self.state.install = Install::Scripting { stage: None, running: false };
                    fx.push(Effect::Install);
                    self.refresh();
                }
            }
            Confirm::Backup => {
                let s = &self.state;
                let refused = if !s.backup.contains(&true) {
                    Some(texts::toast::CHOOSE_BACKUP)
                } else if (s.backup[DATA_PART] || s.backup[MEDIA_PART]) && s.data != Data::Open {
                    Some(texts::toast::DECRYPT_TO_BACK_UP)
                } else if s.place_open(s.backup_to) {
                    None
                } else {
                    Some(match (s.backup_to, &s.usb_drive) {
                        (Place::Storage, _) if s.data == Data::Erased => DATA_ERASED,
                        (Place::Storage, _) => DECRYPT_FIRST,
                        (Place::UsbDrive, Some(UsbDrive::Unreadable(_))) => USB_DRIVE_UNREADABLE,
                        (Place::UsbDrive, _) => USB_DRIVE_WANTED,
                    })
                };
                let (name, note) = (s.backup_name.clone(), s.backup_note.clone());
                let backup = Effect::Backup { parts: s.backup, place: s.backup_to, compress: s.compress, verify: s.verify, name, note };
                match refused {
                    Some(why) => self.say(l.pick(why), now),
                    None => fx.push(backup),
                }
            }
            Confirm::Restore => {
                let (entry, parts) = self.state.restore.as_ref().expect("the restore page shows a backup");
                let restore = Effect::Restore { place: entry.place, name: entry.name.clone(), parts: *parts };
                // The files of the data partition and of internal storage go
                // back into a data partition that is open: one erased is
                // made again by the system, as it next starts.
                let files = parts[DATA_PART] || parts[MEDIA_PART];
                if !parts.contains(&true) {
                    self.say(l.pick(texts::toast::CHOOSE_RESTORE), now);
                } else if files && self.state.data == Data::Erased {
                    self.say(l.pick(texts::toast::RESTORE_ONCE_MADE), now);
                } else if files && self.state.data != Data::Open {
                    self.say(l.pick(texts::toast::DECRYPT_TO_RESTORE), now);
                } else {
                    fx.push(restore);
                }
            }
            Confirm::DeleteBackup => {
                let (entry, _) = self.state.restore.as_ref().expect("the restore page shows a backup");
                fx.push(Effect::DeleteBackup { place: entry.place, name: entry.name.clone() });
            }
            Confirm::Slot => match (&self.state.boot_slots, self.state.next_slot) {
                (Some(Ok(slots)), Some(pick)) if pick != slots.active => fx.push(Effect::SetSlot(pick)),
                (Some(Ok(slots)), _) => self.say(&texts::toast::slot_already_next(l, slots.active.letter()), now),
                _ => self.say(l.pick(texts::slot::UNREADABLE), now),
            },
            Confirm::FactoryReset => {
                if let (Some(keep), false) = (self.state.reset_keep, self.reset_waits(now)) {
                    fx.push(Effect::FactoryReset { keep, systems: self.state.keeps_systems() });
                }
            }
            Confirm::Merge => {
                if self.state.update == Standing::Waiting {
                    self.state.update = Standing::Merging(0.0);
                    self.refresh();
                    fx.push(Effect::Merge);
                }
            }
            Confirm::DeleteApp => {
                if let Some(k) = self.state.app_confirm.take()
                    && let Some(Ok(list)) = &self.state.apps
                    && let Some(a) = list.get(k)
                {
                    fx.push(Effect::DataAppRemove(a.package.clone(), a.dir.clone()));
                }
                self.refresh();
            }
            Confirm::DeleteModule => {
                if let Some(k) = self.state.module_confirm.take()
                    && let Some(Ok(list)) = &self.state.modules
                    && let Some(m) = list.get(k)
                {
                    fx.push(Effect::ModuleRemove(m.id.clone(), !m.removing));
                }
                self.refresh();
            }
            // 写回一份镜像：没选中就什么都不做；写之前那一份会被整份核对。
            Confirm::ImageRestore => {
                if let Some(copy) = self.image_chosen() {
                    fx.push(Effect::RestoreImage {
                        place: self.state.backup_to,
                        file: copy.file.clone(),
                        partition: copy.partition.clone(),
                        sha256: copy.sha256.clone(),
                    });
                }
            }
            Confirm::ImageDelete => {
                if let Some(copy) = self.image_chosen() {
                    fx.push(Effect::DeleteImageBackup { place: self.state.backup_to, file: copy.file.clone() });
                }
            }
            Confirm::DeleteEntry => fx.push(Effect::Delete(vec![self.entry_path()])),
            Confirm::DeleteEntries => fx.push(Effect::Delete(self.ticked_paths())),
            // The partition has to be open; whether its users have unlocked
            // their own files makes no difference.
            Confirm::Relabel => match self.state.data {
                Data::Open | Data::Locked { .. } => fx.push(Effect::Relabel),
                Data::Opening => self.say(l.pick(DATA_OPENING), now),
                Data::Erased => self.say(l.pick(DATA_ERASED), now),
                Data::Closed | Data::Failed(_) => self.say(l.pick(texts::toast::OPEN_DATA_FIRST), now),
            },
            // The data partition is reached through its own key whether or
            // not it is open, but not while it is being opened or erased.
            Confirm::Filesystem => {
                let row = self.fs_row().expect("the page of a partition shows one that was read");
                let data = row.name == DATA_PARTITION;
                match (&self.state.fs_action, &self.state.data) {
                    (_, Data::Opening) if data => self.say(l.pick(DATA_OPENING), now),
                    (FsAction::Repair, Data::Erased) if data => self.say(l.pick(DATA_ERASED), now),
                    (action, _) => fx.push(Effect::Filesystem { name: row.name.clone(), action: action.clone() }),
                }
            }
            Confirm::Flash => {
                if let Install::Choosing(choice) = &self.state.install
                    && let Some(FlashTarget { name, place, .. }) = choice.chosen().cloned()
                {
                    fx.push(Effect::Flash { partition: name.clone(), place, pick: choice.pick });
                    self.state.install = Install::Flashing { partition: name, stage: None };
                    self.refresh();
                }
            }
            Confirm::SwitchSystem => {
                if let (Some(Ok(systems)), Some(pick)) = (&self.state.systems, self.state.system_pick)
                    && pick != starting(systems)
                {
                    fx.push(Effect::SwitchSystem(pick));
                    self.state.systems_work = Some(SystemsWork::Switching(pick));
                    self.state.system_pick = None;
                    self.refresh();
                }
            }
            Confirm::RemoveSystem => {
                fx.push(Effect::RemoveSystem);
                self.state.systems_work = Some(SystemsWork::Removing);
                self.state.asking_delete = false;
                self.state.system_pick = None;
                self.refresh();
            }
            Confirm::InstallSystem => {
                if let Install::SystemChoosing(choice) = &self.state.install {
                    fx.push(Effect::InstallSystem { size: choice.sizes[choice.size] });
                    self.state.install = Install::Systeming { name: choice.name.clone(), stage: None };
                    self.refresh();
                }
            }
            // 旧仓库这 6 个确认动作各有处理，还没搬。
            _ => {}
        }
        fx
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::*;

    #[test]
    fn search_finds_by_pinyin_typed_on_its_own_keyboard() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Search, &f, &i);
        type_text(&mut app, &f, &i, "bf");
        assert_eq!(app.state.search, "bf");
        let opens: Vec<Action> = app.frame(&f, &i).hits.iter().map(|h| h.action).filter(|a| matches!(a, Action::Open(_))).collect();
        assert_eq!(opens, [Action::Open(Screen::Backup)]);
        tap(&mut app, &f, &i, Action::Type(Cap::Backspace));
        assert_eq!(app.state.search, "b");
        tap(&mut app, &f, &i, Action::ClearSearch);
        assert_eq!(app.state.search, "");
        type_text(&mut app, &f, &i, "xpsj");
        tap(&mut app, &f, &i, Action::Type(Cap::Enter));
        assert_eq!(app.screen(), Screen::ScreenOff, "return opens the first result");
        app.key(Key::Back, 0);
        assert_eq!(app.screen(), Screen::Search);
    }

    #[test]
    fn shift_makes_one_capital_and_the_layers_switch() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Search, &f, &i);
        tap(&mut app, &f, &i, Action::Type(Cap::Shift));
        type_text(&mut app, &f, &i, "ab");
        assert_eq!(app.state.search, "Ab");
        tap(&mut app, &f, &i, Action::Type(Cap::Show(Layer::Digits)));
        type_text(&mut app, &f, &i, "1");
        tap(&mut app, &f, &i, Action::Type(Cap::Show(Layer::Symbols)));
        type_text(&mut app, &f, &i, "|");
        tap(&mut app, &f, &i, Action::Type(Cap::Space));
        assert_eq!(app.state.search, "Ab1| ");
        tap(&mut app, &f, &i, Action::Type(Cap::Show(Layer::Letters)));
        assert_eq!(app.state.layer, Layer::Letters);
    }

    #[test]
    fn a_key_shows_held_down_while_touched() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Search, &f, &i);
        let (x, y) = spot(&mut app, &f, &i, Action::Type(Cap::Char('q')));
        app.touch(Touch::Down(0, x, y), &f, 0);
        assert_eq!(app.state.keys_held(), [Cap::Char('q')]);
        app.touch(Touch::Up(0), &f, 0);
        assert_eq!(app.state.held, []);
        assert_eq!(app.state.search, "q");
    }
}
