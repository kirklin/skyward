//! What a control does once it is tapped, typed on or swiped.

use super::*;

impl App {
    /// The enabled module that says it can open this kind of file, and the
    /// place of its page among those found: a module off is as if it were not
    /// there, and the choice falls back to Skyward's own way of opening.
    fn module_for(&self, kind: FileType) -> Option<(usize, String)> {
        let want = format!("open:{}", kind.capability());
        let found = self.state.addons.as_ref()?;
        found
            .iter()
            .enumerate()
            .find(|(_, found)| {
                !self.state.addons_off.contains(found.name())
                    && found.state == skyward_addon::State::Ready
                    && found.manifest.as_ref().is_some_and(|m| m.offers(&want))
            })
            .map(|(i, found)| (i, found.name().to_string()))
    }

    /// Carry out a tapped control.
    pub(super) fn act(&mut self, action: Action, now: u64) -> Vec<Effect> {
        let l = self.state.lang;
        match action {
            Action::Open(s) => {
                // The user goes where they asked to go: a page waiting on
                // the data partition asked for the decrypt page, not them.
                self.state.decrypt_asked = false;
                // Every way into the install page is one that wants what
                // the page installs by itself, but the systems page's, which
                // says so after.
                if s == Screen::Install {
                    self.state.install_second = false;
                }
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
            Action::Back | Action::CloseSearch => {
                if self.screen() == Screen::Archive && !self.state.archive_dir.is_empty() {
                    let parent = self.state.archive_dir.rsplit_once('/').map_or(String::new(), |(p, _)| p.to_string());
                    return self.archive_to(&parent);
                }
                return self.back(now);
            }
            Action::Theme { dark } => {
                if self.state.dark != dark {
                    self.state.dark = dark;
                    self.refresh();
                }
            }
            // The switch moves at once; the runtime then tells how the WLAN
            // came up, or went off.
            Action::Toggle(Switch::Wlan) => {
                let w = self.state.wlan.as_mut().expect("the WLAN switch shows on a phone whose WLAN is brought up");
                let on = matches!(w.power, Power::Off | Power::Failed(_));
                *w = Wlan { power: if on { Power::Starting } else { Power::Off }, ..Wlan::default() };
                // The WLAN is left as the switch leaves it, to come up with
                // the pages at a start after.
                self.state.wlan_on = on;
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
                    Switch::Compress => &mut self.state.compress,
                    Switch::Verify => &mut self.state.verify,
                    Switch::Signature => &mut self.state.check_signature,
                    Switch::KeepRecovery => &mut self.state.keep_recovery,
                    Switch::ShowPassword => &mut self.state.show_password,
                    Switch::Wlan | Switch::SystemTimeZone => unreachable!("the switch is turned above"),
                };
                *on = !*on;
                let now_on = *on;
                self.refresh();
                if switch == Switch::FileTransfer {
                    return vec![Effect::FileTransfer(now_on)];
                }
            }
            Action::PickAvb(check, on) => self.pick_avb(check, on),
            Action::AvbBackup => return vec![Effect::AvbBackup],
            Action::AvbRestore => return vec![Effect::AvbRestore],
            Action::PickKsu(on) => self.pick_ksu(on),
            Action::PickKsuFlavor(at) => self.pick_ksu_flavor(at),
            Action::PickKsuModule => {
                self.state.ksu_picking = true;
                return self.act(Action::Open(Screen::Choose(Place::Storage)), now);
            }
            Action::ClearKsuModule => {
                self.state.ksu_custom = None;
                self.state.ksu_custom_version = None;
                self.refresh();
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
                self.refresh();
            }
            // Everything takes in every part, so choosing it leaves the
            // parts out, and choosing a part on its own leaves it out.
            Action::WipeItem(item) => {
                let k = WIPES.iter().position(|&w| w == item).expect("the page offers only what it lists");
                let on = !self.state.wipe[k];
                match (on, item) {
                    (true, Wipe::All) => {
                        self.state.wipe = [false; WIPES.len()];
                        self.state.wipe[k] = true;
                    }
                    (true, _) => {
                        self.state.wipe[0] = false;
                        self.state.wipe[k] = true;
                    }
                    (false, _) => self.state.wipe[k] = false,
                }
                self.refresh();
            }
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
                if let Install::Choosing(choice) = &mut self.state.install {
                    choice.partition = k;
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
            Action::InstallSecond => {
                self.state.install_second = true;
                self.open(Screen::Install);
                return self.arrive_at(Screen::Install);
            }
            Action::RebootTo(target) => return vec![Effect::Reboot(target)],
            Action::EnterRecovery => return vec![Effect::EnterRecovery],
            Action::Dismiss => {
                self.go_home();
                return vec![Effect::Dismiss];
            }
            Action::PickEntry(op) => {
                let path = self.entry_path();
                self.state.clip = Some(Clip { op, path });
                return self.back(now);
            }
            // A folder cannot go inside itself, and an entry moved to the
            // folder it is in stays put: the entry stays picked for another
            // folder.
            Action::Paste => {
                let clip = self.state.clip.clone().expect("only a picked entry is pasted");
                let (path, folder) = (std::path::Path::new(&clip.path), std::path::Path::new(&self.state.files.path));
                let name = path.file_name().map_or_else(|| clip.path.clone(), |n| n.to_string_lossy().into_owned());
                if folder.starts_with(path) {
                    self.say(&texts::toast::inside_itself(l, name), now);
                } else if clip.op == FileOp::Move && path.parent() == Some(folder) {
                    self.say(&texts::toast::already_there(l, name), now);
                } else {
                    return vec![Effect::Paste { op: clip.op, path: clip.path, into: self.state.files.path.clone(), clash: None }];
                }
            }
            Action::Unpick => {
                self.state.clip = None;
                self.refresh();
            }
            Action::RenameEntry => {
                self.state.new_name = self.state.file.as_ref().expect("the file page shows an entry").name.clone();
                self.state.layer = Layer::Letters;
                self.open(Screen::Rename);
            }
            Action::EditEntry => return vec![Effect::OpenText(self.entry_path())],
            Action::InstallEntry => {
                let size = self.state.file.as_ref().expect("the file page shows an entry").size;
                return self.install_opened(self.entry_path(), size, now);
            }
            Action::SaveText => {
                let ed = self.state.editor.as_ref().expect("the editor page shows a file");
                return vec![Effect::SaveText { path: ed.path.clone(), text: ed.text() }];
            }
            Action::OpenPermissions => self.open(Screen::Permissions),
            Action::ModeBit(bit) => {
                let mode = self.state.file.as_ref().expect("the permissions page shows an entry").mode;
                return vec![Effect::SetMode { path: self.entry_path(), mode: (mode ^ bit) & 0o7777 }];
            }
            Action::AskDelete => {
                self.state.module_menu = false;
                self.state.asking_delete = true;
                self.state.confirm = 0.0;
                self.refresh();
            }
            Action::Resolve(choice) => {
                let (clip, into, _) = self.state.clash.take().expect("a choice answers a clash");
                self.leave(true);
                self.stack.pop();
                self.settle_page();
                self.refresh();
                // Skipping the one entry picked leaves nothing to do.
                if choice == ClashChoice::Skip {
                    self.state.clip = None;
                    return Vec::new();
                }
                return vec![Effect::Paste { op: clip.op, path: clip.path, into, clash: Some(choice) }];
            }
            Action::StopJob => {
                let job = self.state.job.as_mut().expect("only work under way is stopped");
                if job.outcome.is_none() && !job.stopping {
                    job.stopping = true;
                    self.refresh();
                    return vec![Effect::StopJob];
                }
            }
            // The labels are looked at first, and repaired only where what
            // was found is the owner's to see.
            Action::LookRelabel | Action::FixRelabel => {
                let fix = action == Action::FixRelabel;
                match self.state.data {
                    Data::Open | Data::Locked { .. } => return vec![if fix { Effect::Relabel } else { Effect::LookRelabel }],
                    Data::Opening => self.say(l.pick(DATA_OPENING), now),
                    Data::Erased => self.say(l.pick(DATA_ERASED), now),
                    Data::Closed | Data::Failed(_) => self.say(l.pick(texts::toast::OPEN_DATA_FIRST), now),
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
            Action::OpenModule(i) => {
                self.state.module_open = Some(i);
                self.state.asking_delete = false;
                self.state.module_menu = false;
                self.state.config_field = None;
                self.state.confirm = 0.0;
                // A module that draws its own page is opened here to be set
                // up: what it declares, and how to reach what it draws. One
                // Skyward draws is opened on the page itself, where its
                // settings and the button that runs it are.
                self.state.module_edit = self.state.shown_draws_itself();
                self.open(Screen::Module);
            }
            // A module that draws its own page is opened from the list of
            // the ones that can be, and runs as it opens.
            Action::LaunchModule(i) => {
                self.state.module_open = Some(i);
                self.state.module_edit = false;
                self.state.asking_delete = false;
                self.state.module_menu = false;
                self.state.config_field = None;
                self.state.confirm = 0.0;
                self.open(Screen::Module);
                match self.state.runnable_shown() {
                    Some(id) => return vec![Effect::RunModule { id, args: Vec::new() }],
                    None => return Vec::new(),
                }
            }
            // A control on a page a module declared: what it answers by is
            // read from the page itself, in the order the page draws them.
            Action::ModuleAct(i) => {
                let word = self
                    .state
                    .shown_run()
                    .and_then(|run| run.page.as_ref())
                    .and_then(|page| page.actions().get(i).map(|word| (*word).to_string()));
                match word {
                    Some(word) => return vec![Effect::ModuleEvent(format!("act {word}"))],
                    None => return Vec::new(),
                }
            }
            // The button on a module's page that runs it: the settings it
            // declared are already kept, so it starts at once, on the page.
            Action::RunModuleShown => {
                self.state.module_edit = false;
                self.state.config_field = None;
                match self.state.runnable_shown() {
                    Some(id) => return vec![Effect::RunModule { id, args: Vec::new() }],
                    None => return Vec::new(),
                }
            }
            Action::StopModuleShown => return vec![Effect::StopModule],
            Action::ModuleMenu(i) => {
                self.state.module_open = Some(i);
                self.state.module_menu = true;
                self.state.asking_delete = false;
                self.state.config_field = None;
                self.row_press = None;
                self.row_art = None;
                self.refresh();
                return if self.state.vibrate { vec![Effect::Haptic] } else { Vec::new() };
            }
            Action::CloseModuleMenu => {
                self.state.module_menu = false;
                self.refresh();
            }
            Action::TypeConfig(i) => {
                self.state.layer = Layer::Letters;
                let field = self.state.addon_shown().and_then(|found| {
                    found.manifest.as_ref().and_then(|manifest| manifest.config.get(i).map(|f| (found.name().to_string(), f.key.clone())))
                });
                if let Some(field) = field {
                    self.state.config_field = Some(field);
                    self.refresh();
                }
            }
            // A setting that is not typed: a switch, or one of the words
            // a field offers. What is picked is kept the same way a typed
            // one is, so it reaches the module as its own environment.
            Action::SetConfig(field, choice) => {
                let picked = self.state.addon_shown().and_then(|found| {
                    let setting = found.manifest.as_ref()?.config.get(field)?;
                    let value = match setting.kind {
                        skyward_addon::ConfigKind::Bool => (if choice == 0 { "false" } else { "true" }).to_string(),
                        _ => setting.choices.get(choice)?.clone(),
                    };
                    Some((found.name().to_string(), setting.key.clone(), value))
                });
                if let Some((id, key, value)) = picked {
                    self.state.addons_values.entry(id).or_default().insert(key.clone(), value.clone());
                    self.refresh();
                    // A module already running hears what the owner picked:
                    // it can change what it is doing without being stopped.
                    return vec![Effect::ModuleEvent(format!("set {key} {value}"))];
                }
            }
            Action::ToggleModule => {
                self.state.module_menu = false;
                let id = self.state.addon_shown().map(|found| found.name().to_string());
                if let Some(id) = id {
                    let off = !self.state.addons_off.contains(&id);
                    if off {
                        self.state.addons_off.insert(id.clone());
                    } else {
                        self.state.addons_off.remove(&id);
                    }
                    self.refresh();
                    return vec![Effect::SetAddonOff(id, off)];
                }
            }
            Action::ImportAddon => {
                self.state.importing = true;
                return self.act(Action::Open(Screen::Choose(Place::Storage)), now);
            }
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
                let ([recovery, kernel], storage) = (self.state.logs, self.state.logs_to == 1);
                if !recovery && !kernel {
                    self.say(l.pick(texts::toast::CHOOSE_LOGS), now);
                } else if storage && !self.state.data.storage_open() {
                    self.say(l.pick(DECRYPT_FIRST), now);
                } else {
                    return vec![Effect::ExportLogs { recovery, kernel, storage }];
                }
            }
            Action::PickSlot(slot) => {
                // A slot the bootloader may not start has nothing whole in
                // it: picking it would leave the phone with nothing to start.
                let whole = self.state.slot_whole[slot.number() as usize]
                    && match &self.state.boot_slots {
                        Some(Ok(slots)) => slots.bootable[slot.number() as usize],
                        _ => true,
                    };
                if !whole {
                    self.say(l.pick(texts::slot::NO_SYSTEM), now);
                } else {
                    self.state.next_slot = Some(slot);
                    self.refresh();
                }
            }
            Action::Type(cap) if self.screen() == Screen::Terminal => return self.term_typed(cap),
            Action::Type(cap) if self.screen() == Screen::Editor => self.edit_typed(cap),
            Action::Type(cap) => return self.type_key(cap, now),
            Action::TermKey(key) if self.screen() == Screen::Editor => {
                let ed = self.state.editor.as_mut().expect("the editor page shows a file");
                match key {
                    TermKey::Tab => ed.insert('\t'),
                    TermKey::Left => ed.left(),
                    TermKey::Up => ed.up(),
                    TermKey::Down => ed.down(),
                    TermKey::Right => ed.right(),
                    TermKey::Esc | TermKey::Ctrl => unreachable!("the editor's row has no {key:?}"),
                }
                self.edits += 1;
                self.refresh_text();
            }
            Action::TermKey(key) => {
                let Some(term) = self.term.as_mut() else { return Vec::new() };
                let bytes = term.key(key);
                let running = term.running;
                self.refresh();
                if running && !bytes.is_empty() {
                    return vec![Effect::TermInput(bytes)];
                }
            }
            Action::Nothing => {}
            Action::ArchiveEntry(i) => {
                let Some(items) = self.state.archive_tree.get(&self.state.archive_dir) else { return Vec::new() };
                let Some((name, _, folder)) = items.get(i).cloned() else { return Vec::new() };
                if folder {
                    let into = if self.state.archive_dir.is_empty() {
                        name
                    } else {
                        format!("{}/{}", self.state.archive_dir, name)
                    };
                    return self.archive_to(&into);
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
                    // A picture opens on the page Skyward keeps for one, with
                    // no module in between; a module the owner put there that
                    // says it opens pictures still has its say first.
                    FileKind::File | FileKind::Link { folder: false, .. }
                        if files::file_type(&entry.name) == FileType::Picture
                            && self.module_for(FileType::Picture).is_none() =>
                    {
                        let path = self.state.files.inside(&entry.name);
                        return vec![Effect::OpenPicture(path)];
                    }
                    // A module the owner left on may open this kind of file:
                    // it takes the file's path, and runs on its own page.
                    _ if self.module_for(files::file_type(&entry.name)).is_some() => {
                        let (i, id) = self.module_for(files::file_type(&entry.name)).expect("the guard found one");
                        let path = self.state.files.inside(&entry.name);
                        self.state.module_open = Some(i);
                        self.state.asking_delete = false;
                        self.state.module_menu = false;
                        self.state.config_field = None;
                        self.state.confirm = 0.0;
                        self.open(Screen::Module);
                        return vec![Effect::RunModule { id, args: vec![path] }];
                    }
                    FileKind::File if matches!(files::file_type(&entry.name), FileType::Text | FileType::Code) => {
                        return vec![Effect::OpenText(self.state.files.inside(&entry.name))];
                    }
                    // A zip in the file manager is opened by what it holds:
                    // a module is imported, an update is installed, and any
                    // other zip has its files taken out beside it.
                    _ if files::file_type(&entry.name) == FileType::Archive => {
                        let path = self.state.files.inside(&entry.name);
                        return vec![Effect::OpenZip(path)];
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
            // A module declared an action on this kind of file: hand it the
            // path and open its page, as opening a file with a module does.
            Action::FileHook(at) => {
                let id = self.state.addons.as_ref().and_then(|found| found.get(at)).map(|found| found.name().to_string());
                let Some(id) = id else { return Vec::new() };
                let path = self.state.files.inside(&self.state.file.as_ref().map_or_else(String::new, |e| e.name.clone()));
                self.state.module_open = Some(at);
                self.state.asking_delete = false;
                self.state.module_menu = false;
                self.state.config_field = None;
                self.state.confirm = 0.0;
                self.open(Screen::Module);
                return vec![Effect::RunModule { id, args: vec![path] }];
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
                    FileKind::File | FileKind::Link { folder: false, .. } => {
                        // A package chosen for a module is taken apart and
                        // put beside the recovery, not installed: what a
                        // module is is not what an install package is.
                        if self.state.ksu_picking {
                            // The file a user chose is patched in instead of
                            // the one the image carries; nothing is installed.
                            self.state.ksu_picking = false;
                            self.state.ksu_custom = Some(path.clone());
                            self.state.ksu_custom_version = None;
                            self.back(now);
                            self.open(Screen::KernelSu);
                            self.refresh();
                            return vec![Effect::ReadKsuModule(path)];
                        }
                        if self.state.importing {
                            // The path here is from the place's top; the
                            // runtime needs it whole.
                            return self.import_addon(place, entry.name.clone(), path);
                        }
                        return self.install_file(place, path, entry.size, now);
                    }
                    FileKind::Special => unreachable!("a place lists no special files"),
                }
            }
            Action::OpenAncestor(depth) => {
                let screen = self.screen();
                if screen == Screen::Archive {
                    let root_parts = std::path::Path::new(&self.state.archive_root)
                        .components()
                        .filter(|c| matches!(c, std::path::Component::Normal(_)))
                        .count();
                    let all: Vec<String> = std::path::Path::new(&self.state.archive.path)
                        .components()
                        .filter(|c| matches!(c, std::path::Component::Normal(_)))
                        .map(|c| c.as_os_str().to_string_lossy().into_owned())
                        .collect();
                    if depth < root_parts {
                        return self.back(now);
                    }
                    let into = all[root_parts..all.len().min(depth)].join("/");
                    return self.archive_to(&into);
                }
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
                match network.security {
                    Security::Wep => self.say(l.pick(texts::toast::WEP_UNSUPPORTED), now),
                    Security::Enterprise => self.say(l.pick(texts::toast::ENTERPRISE_UNSUPPORTED), now),
                    s if s.password() => self.ask_password(network),
                    _ => {
                        // What joins is kept, to be joined again at a start
                        // after.
                        self.pend(network.ssid.clone(), network.name.clone(), network.security, String::new());
                        return vec![Effect::JoinWlan {
                            ssid: network.ssid,
                            name: network.name,
                            security: network.security,
                            password: Secret::default(),
                        }]
                    }
                }
            }
            Action::NetworkDetails(i) => {
                let w = self.state.wlan.as_ref().expect("networks show on a phone whose WLAN is brought up");
                let Some(network) = w.networks.get(i).cloned() else { return Vec::new() };
                self.state.details = Some(network);
                self.open(Screen::WlanNetwork);
            }
            Action::OpenJoined => {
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
                if j.stage == Joining::WrongPassword {
                    self.ask_password(network);
                } else {
                    self.state.details = Some(network);
                    self.open(Screen::WlanNetwork);
                }
            }
            Action::LeaveNetwork => {
                // A network let go is not joined again by itself.
                if let Some(ssid) = self.state.wlan.as_ref().and_then(|w| w.joined.as_ref()).map(|joined| joined.ssid.clone()) {
                    self.forget_network(&ssid);
                }
                let mut fx = self.back(now);
                fx.push(Effect::LeaveWlan);
                return fx;
            }
            Action::Rescan => return vec![Effect::ScanWlan],
            Action::AddNetwork => {
                self.state.adding = Some(Adding { name: String::new(), security: Security::Open, field: Field::Name, choosing: false });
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
                    // The download waits on the data partition: answered, it
                    // goes back to where the download was asked for.
                    self.state.decrypt_asked = true;
                    self.open(Screen::Decrypt);
                    return self.arrive_at(Screen::Decrypt);
                }
                if !self.state.online() {
                    self.open(Screen::Wlan);
                    return self.arrive_at(Screen::Wlan);
                }
                if !self.state.downloading() {
                    self.state.download = Some(DownloadJob { progress: None, rate: 0, outcome: None, stopping: false });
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
                    self.state.skyward_job = Some(SkywardJob { stage: None, rate: 0, outcome: None, stopping: false });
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
        }
        Vec::new()
    }

    /// The text the keyboard types into on this page.
    fn typing(&mut self) -> &mut String {
        match self.screen() {
            Screen::Search => &mut self.state.search,
            Screen::Decrypt => &mut self.state.code,
            Screen::Rename => &mut self.state.new_name,
            Screen::WlanPassword => &mut self.state.password,
            Screen::WlanAdd => {
                let a = self.state.adding.as_mut().expect("the page adds a network");
                match a.field {
                    Field::Name => &mut a.name,
                    Field::Password => &mut self.state.password,
                }
            }
            Screen::Module => {
                // The module's page draws a keyboard before a field is
                // picked; keys then have nowhere to go.
                let Some((id, key)) = self.state.config_field.clone() else {
                    return &mut self.state.module_scratch;
                };
                self.state.addons_values.entry(id).or_default().entry(key).or_default()
            }
            s => panic!("{s:?} has no text field"),
        }
    }

    /// A key of the on-screen keyboard. A capital lasts one letter; return
    /// opens the first result of a search, and runs a terminal's command.
    fn type_key(&mut self, cap: Cap, now: u64) -> Vec<Effect> {
        // No field chosen on a module's page means the keys go nowhere.
        if self.screen() == Screen::Module && self.state.config_field.is_none() {
            return Vec::new();
        }
        let (l, layer) = (self.state.lang, self.state.layer);
        match cap {
            Cap::Char(ch) => {
                let shifted = self.state.layer == Layer::Shifted;
                self.typing().push(if shifted { ch.to_ascii_uppercase() } else { ch });
                self.edits += 1;
                if shifted {
                    self.state.layer = Layer::Letters;
                }
            }
            Cap::Space => {
                self.typing().push(' ');
                self.edits += 1;
            }
            Cap::Backspace => {
                self.typing().pop();
                self.edits += 1;
            }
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
                    let name = self.state.new_name.clone();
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
                // A password the network's protection cannot take is turned
                // down here; one it can goes, and the WLAN page shows how
                // joining goes.
                // A setting the owner typed is kept as typed, and the
                // keyboard folds away from the module's page.
                Screen::Module => {
                    let typed = self.state.config_field.take();
                    self.refresh();
                    return match typed {
                        Some((id, key)) => self
                            .state
                            .addons_values
                            .get(&id)
                            .and_then(|values| values.get(&key))
                            .map(|value| vec![Effect::ModuleEvent(format!("set {key} {value}"))])
                            .unwrap_or_default(),
                        None => Vec::new(),
                    };
                }
                Screen::WlanPassword => {
                    let network = self.state.joining.clone().expect("the password page is for a network");
                    match refused(l, network.security, &self.state.password) {
                        Some(why) => self.say(why, now),
                        None => {
                            let password = Secret(std::mem::take(&mut self.state.password));
                            self.pend(network.ssid.clone(), network.name.clone(), network.security, password.0.clone());
                            let mut fx = self.back(now);
                            fx.push(Effect::JoinWlan { ssid: network.ssid, name: network.name, security: network.security, password });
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
                            let (name, security) = (a.name.clone(), a.security);
                            let password = match security.password() {
                                true => Secret(std::mem::take(&mut self.state.password)),
                                false => Secret::default(),
                            };
                            self.pend(name.clone().into_bytes(), name.clone(), security, password.0.clone());
                            let mut fx = self.back(now);
                            fx.push(Effect::JoinWlan { ssid: name.clone().into_bytes(), name, security, password });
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
            // A track a module declared: sliding it home is the word that
            // track answers by, read from the page in the order it draws
            // them, and sent back the way a touch on the page is.
            Confirm::Module(at) => {
                let word = self
                    .state
                    .shown_run()
                    .and_then(|run| run.page.as_ref())
                    .and_then(|page| page.confirms().get(at).map(|word| (*word).to_string()));
                match word {
                    Some(word) => fx.push(Effect::ModuleEvent(format!("act {word}"))),
                    None => self.say(l.pick(texts::toast::SLIDE_RIGHT), now),
                }
            }
            Confirm::Reboot => fx.push(Effect::Reboot(TARGETS[self.state.reboot])),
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
                let backup = Effect::Backup { parts: s.backup, place: s.backup_to, compress: s.compress, verify: s.verify };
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
            // The page keeps the change picked until the swipe makes it.
            Confirm::Avb => {
                if let Some((check, on)) = self.state.avb_next.take() {
                    self.refresh();
                    fx.push(Effect::SetAvb { check, on });
                }
            }
            // So does this one, which names what the swipe does.
            Confirm::Ksu => {
                if let Some(on) = self.state.ksu_next.take() {
                    let of = if on { self.ksu_flavor() } else { None };
                    self.refresh();
                    fx.push(Effect::SetKsu { on, of, custom: self.state.ksu_custom.clone() });
                }
            }
            Confirm::FactoryReset => fx.push(Effect::FactoryReset),
            Confirm::Merge => {
                if self.state.update == Standing::Waiting {
                    self.state.update = Standing::Merging(0.0);
                    self.refresh();
                    fx.push(Effect::Merge);
                }
            }
            Confirm::DeleteEntry => fx.push(Effect::Delete(self.entry_path())),
            Confirm::RemoveModule => {
                if let Some((id, name)) = self.state.addon_shown().map(|found| (found.name().to_string(), found.title())) {
                    self.state.addon_job = Some(AddonJob::Removing { name });
                    self.refresh();
                    fx.push(Effect::RemoveAddon(id));
                }
            }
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
                if let Install::Choosing(choice) = &self.state.install {
                    let FlashTarget { name, place } = choice.partitions[choice.partition].clone();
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
        app.touch(Touch::Down(x, y), &f, 0);
        assert_eq!(app.state.key_held(), Some(Cap::Char('q')));
        app.touch(Touch::Up, &f, 0);
        assert_eq!(app.state.held, None);
        assert_eq!(app.state.search, "q");
    }
}
