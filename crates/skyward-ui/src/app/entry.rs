//! The page of one entry of the file manager: its name, its permissions,
//! and the editor its text opens in.

use super::*;

/// Why an entry was not renamed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RenameRefused {
    /// Another entry in the folder has the name, as the folder compares
    /// names: shared storage takes names in any case.
    Taken,
    /// What went wrong, as the system says it.
    Failed(String),
}

impl App {
    /// How renaming the entry the file page shows went: done, the folder
    /// comes back with the entry under its new name; refused, why.
    pub fn renamed(&mut self, outcome: Result<(), RenameRefused>, now: u64) {
        match outcome {
            Ok(()) => {
                self.leave(true);
                while matches!(self.screen(), Screen::Rename | Screen::FileInfo) {
                    self.stack.pop();
                }
                self.state.file = None;
                self.settle_page();
                self.refresh();
                self.say(self.state.lang.pick(texts::toast::RENAMED), now);
            }
            Err(RenameRefused::Taken) => self.say_taken(now),
            Err(RenameRefused::Failed(why)) => self.report(&why, now),
        }
    }

    /// The entry the file page shows was to have the permission bits
    /// `wanted`: those it has now, or why it has not.
    pub fn mode_set(&mut self, wanted: u32, outcome: Result<u32, String>, now: u64) {
        let l = self.state.lang;
        let bits = match outcome {
            Ok(bits) => bits,
            Err(why) => return self.report(&texts::toast::permissions_failed(l, why), now),
        };
        let entry = self.state.file.as_mut().expect("the permissions page shows an entry");
        entry.mode = (entry.mode & !0o7777) | bits;
        let name = entry.name.clone();
        if let Ok(entries) = &mut self.state.files.entries
            && let Some(listed) = entries.iter_mut().find(|e| e.name == name)
        {
            listed.mode = (listed.mode & !0o7777) | bits;
        }
        if bits != wanted {
            self.say(l.pick(texts::toast::PERMISSIONS_UNSUPPORTED), now);
        }
        self.refresh();
    }

    /// What the file at `path` holds, read to edit it: none if it holds
    /// more than [`editor::MAX_BYTES`]; or why it could not be read. Text
    /// opens on the editor page, wrapped to its card and with the keyboard
    /// away, to be read; a file that holds what no text does is turned
    /// down, saying why. A file edited before opens where it was left, and
    /// bytes its encoding makes nothing of are told of.
    pub fn text_opened(&mut self, f: &Fonts, path: String, read: Result<Option<Vec<u8>>, String>, now: u64) {
        let l = self.state.lang;
        let bytes = match read {
            Ok(Some(bytes)) => bytes,
            Ok(None) => return self.say(l.pick(texts::toast::TOO_BIG_TO_EDIT), now),
            Err(why) => return self.report(&texts::toast::read_failed(l, why), now),
        };
        let t = self.theme();
        self.text_em = editor::em(f);
        let lay = editor::layout(&t, self.text_em, self.state.edit_text, Under::Nothing);
        let Some(mut ed) = Editor::open(path, &bytes, lay.cols, lay.rows) else {
            return self.say(l.pick(texts::toast::NOT_TEXT), now);
        };
        ed.set_wrap(self.state.edit_wrap);
        if let Some((_, stood)) = self.stood.iter().find(|(path, _)| *path == ed.path) {
            ed.come_back(*stood);
        }
        let strays = ed.strays().then(|| texts::toast::stray_bytes(l, ed.format().encoding.name()));
        self.state.editor = Some(ed);
        self.state.layer = Layer::Letters;
        self.last_tap = None;
        self.leaving_saved = false;
        self.open(Screen::Editor);
        if let Some(strays) = strays {
            self.say(&strays, now);
        }
    }

    /// How writing the file the editor page shows went: done, it stands as
    /// saved, and a file saved to be left is left; or why not.
    pub fn text_saved(&mut self, outcome: Result<(), String>, now: u64) {
        let leaving = std::mem::take(&mut self.leaving_saved);
        match outcome {
            Ok(()) => {
                self.state.editor.as_mut().expect("the editor page shows a file").saved();
                if leaving {
                    self.leave_editor();
                } else {
                    self.refresh();
                }
                self.say(self.state.lang.pick(texts::toast::SAVED), now);
            }
            Err(why) => self.report(&texts::toast::save_failed(self.state.lang, why), now),
        }
    }

    /// Leave the file the editor shows as it stands, from the page that
    /// asked whether to save it: that page and the editor's both go.
    pub(super) fn leave_editor(&mut self) {
        self.leave(true);
        while matches!(self.screen(), Screen::Unsaved | Screen::Editor) {
            self.stack.pop();
        }
        self.put_text_away();
        self.settle_page();
        self.refresh();
    }

    /// How making a file in the folder shown went, told once the folder is
    /// listed again. Made, the page it was named on gives way to the
    /// editor on the new file, empty and with the keyboard up; refused,
    /// that page says why.
    pub fn file_made(&mut self, f: &Fonts, outcome: Result<String, FolderRefused>, now: u64) {
        let l = self.state.lang;
        let name = match outcome {
            Ok(name) => name,
            Err(FolderRefused::Taken) => return self.say_taken(now),
            Err(FolderRefused::ReadOnly) => return self.say(l.pick(texts::toast::NEW_FILE_READ_ONLY), now),
            Err(FolderRefused::Failed(why)) => return self.report(&texts::toast::new_file_failed(l, why), now),
        };
        self.leave(false);
        while self.screen() == Screen::NewFile {
            self.stack.pop();
        }
        let path = self.state.files.inside(&name);
        self.text_opened(f, path, Ok(Some(Vec::new())), now);
        self.state.editor.as_mut().expect("an empty file is text").keys = true;
        self.fit_editor();
    }

    /// The name typed for an entry is another entry's in the folder.
    pub(super) fn say_taken(&mut self, now: u64) {
        let said = texts::toast::name_taken(self.state.lang, &self.state.new_name);
        self.say(&said, now);
    }

    /// Where the entry the file page shows is.
    pub(super) fn entry_path(&self) -> String {
        let entry = self.state.file.as_ref().expect("the file page shows an entry");
        self.state.files.inside(&entry.name)
    }

}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::*;

    #[test]
    fn renaming_takes_the_name_typed() {
        let (f, i) = (fonts(), info());
        let mut app = in_sdcard(&f, &i);
        hold_entry(&mut app, &f, &i, 1);
        tap(&mut app, &f, &i, Action::RenameEntry);
        assert_eq!(app.screen(), Screen::Rename);
        assert_eq!(app.state.new_name, "a.zip", "the name it has to start from");
        for _ in 0..4 {
            tap(&mut app, &f, &i, Action::Type(Cap::Backspace));
        }
        type_text(&mut app, &f, &i, "b");
        let rename = Effect::Rename { path: "/sdcard/a.zip".into(), name: "ab".into() };
        assert_eq!(tap(&mut app, &f, &i, Action::Type(Cap::Enter)), vec![rename]);
        app.renamed(Err(RenameRefused::Failed("rename /sdcard/a.zip to ab: No space left on device (os error 28)".into())), 0);
        assert_eq!(app.screen(), Screen::Rename, "a name refused can be typed again");
        app.toast = None;
        app.renamed(Err(RenameRefused::Taken), 0);
        assert_eq!(app.toast.as_ref().map(|t| t.0.as_str()), Some("该文件夹中已有\"ab\""), "as the folder compares names");
        app.renamed(Ok(()), 0);
        assert_eq!(app.screen(), Screen::Files, "renamed, the folder shows again");
    }

    #[test]
    fn permissions_switch_a_bit_at_a_time_and_show_what_the_entry_took() {
        let (f, i) = (fonts(), info());
        let mut app = in_sdcard(&f, &i);
        hold_entry(&mut app, &f, &i, 1);
        tap(&mut app, &f, &i, Action::OpenPermissions);
        assert_eq!(app.screen(), Screen::Permissions);
        let bits: Vec<u32> = app.frame(&f, &i).hits.iter().filter_map(|h| if let Action::ModeBit(b) = h.action { Some(b) } else { None }).collect();
        assert_eq!(bits, [0o400, 0o200, 0o100, 0o040, 0o020, 0o010, 0o004, 0o002, 0o001, 0o4000, 0o2000, 0o1000]);
        let set = |mode| vec![Effect::SetMode { path: "/sdcard/a.zip".into(), mode }];
        assert_eq!(tap(&mut app, &f, &i, Action::ModeBit(0o002)), set(0o757), "everyone may write");
        app.mode_set(0o757, Ok(0o757), 0);
        assert_eq!(app.state.file.as_ref().unwrap().mode, 0o040_757, "its type stays");
        assert_eq!(tap(&mut app, &f, &i, Action::ModeBit(0o100)), set(0o657), "and back off");
        app.toast = None;
        app.mode_set(0o4757, Ok(0o757), 0);
        assert_eq!(app.toast.as_ref().map(|t| t.0.as_str()), Some("该位置不支持修改权限"), "a filesystem that kept none of it");
        app.mode_set(0o755, Err("give /sdcard/a.zip the permissions 0755: Read-only file system (os error 30)".into()), 0);
        assert!(app.toast.as_ref().is_some_and(|t| t.0.starts_with("修改权限失败：give /sdcard/a.zip")), "{:?}", app.toast);
        assert_eq!(app.state.file.as_ref().unwrap().mode, 0o040_757, "as it last was");
        tap_back(&mut app, &f, &i, 0);
        tap_back(&mut app, &f, &i, 0);
        assert_eq!(app.state.files.entries.as_ref().unwrap()[1].mode, 0o040_757, "the folder knows it too");
    }

    #[test]
    fn a_links_page_offers_no_permissions_of_its_own() {
        let (f, i) = (fonts(), info());
        let mut app = in_sdcard(&f, &i);
        app.state.file = Some(entry("latest", FileKind::Link { target: "DCIM".into(), folder: true }));
        app.open(Screen::FileInfo);
        assert!(!app.frame(&f, &i).hits.iter().any(|h| h.action == Action::OpenPermissions));
        app.state.file = Some(entry("a.zip", FileKind::File));
        app.refresh();
        assert!(app.frame(&f, &i).hits.iter().any(|h| h.action == Action::OpenPermissions));
    }

    #[test]
    fn a_text_file_opens_to_edit_and_saves_what_was_typed() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Advanced, W, H, PPD);
        tap(&mut app, &f, &i, Action::Open(Screen::Files));
        app.set_files("/data/adb".into(), Ok(vec![entry("run.sh", FileKind::File)]), LISTED);
        assert_eq!(tap(&mut app, &f, &i, Action::OpenEntry(0)), vec![Effect::OpenText("/data/adb/run.sh".into())]);
        app.text_opened(&f, "/data/adb/run.sh".into(), Ok(Some(b"echo hi\n".to_vec())), 0);
        assert_eq!(app.screen(), Screen::Editor);
        let [more, find] = [EditAct::Menu, EditAct::Find].map(|does| Action::Edit(EditPart::Do(does)));
        let [undo, redo] = [EditKey::Undo, EditKey::Redo].map(|key| Action::Edit(EditPart::Key(key)));
        let answering = |app: &mut App| app.frame(&f, &i).answering().collect::<Vec<_>>();
        assert_eq!(answering(&mut app), [(0, more), (2, find)], "nothing waits to be saved, or to be undone");
        let frame = app.frame(&f, &i);
        assert_eq!(frame.buttons.iter().map(|button| button.action).collect::<Vec<_>>(), [more, Action::SaveText, find, redo, undo], "each keeps its place");
        let typing = |h: &Hit| matches!(h.action, Action::Type(_) | Action::Edit(EditPart::Key(_)));
        assert!(!frame.hits.iter().any(typing), "it opens to be read, the keyboard away");
        let reading = app.editor_layout().rows;
        tap_text(&mut app, &f, &i, 0, 0.0, 0);
        let frame = app.frame(&f, &i);
        assert!(frame.caret.is_some());
        let keys: Vec<Action> = frame.hits.iter().map(|h| h.action).filter(|a| matches!(a, Action::Edit(EditPart::Key(_)))).collect();
        let rows: Vec<Action> = editor::PAGES[0].concat().into_iter().map(|key| Action::Edit(EditPart::Key(key))).collect();
        assert_eq!(keys, rows, "a tap on the text brings the keyboard up under the editor's keys");
        assert!(app.editor_layout().rows < reading, "and the text ends over them");
        tap(&mut app, &f, &i, Action::Type(Cap::Shift));
        tap(&mut app, &f, &i, Action::Type(Cap::Char('x')));
        assert_eq!(app.state.layer, Layer::Letters, "a capital lasts one letter");
        tap(&mut app, &f, &i, Action::Type(Cap::Space));
        tap(&mut app, &f, &i, Action::Edit(EditPart::Key(EditKey::Tab)));
        tap(&mut app, &f, &i, Action::Type(Cap::Enter));
        assert_eq!(answering(&mut app), [(0, more), (1, Action::SaveText), (2, find), (4, undo)], "what was typed can be saved, and undone");
        let saving = vec![Effect::SaveText { path: "/data/adb/run.sh".into(), bytes: b"X \t\necho hi\n".to_vec() }];
        assert_eq!(tap(&mut app, &f, &i, Action::SaveText), saving);
        app.text_saved(Err("rename /data/adb/.run.sh.0.saving to /data/adb/run.sh: Read-only file system (os error 30)".into()), 0);
        assert!(toast(&app).is_some_and(|t| t.starts_with("保存失败：rename")), "{:?}", app.toast);
        assert!(answers(&mut app, &f, &i, Action::SaveText), "still to save");
        assert_eq!(tap(&mut app, &f, &i, Action::SaveText), saving);
        app.text_saved(Ok(()), 0);
        assert_eq!(toast(&app), Some("已保存"));
        assert_eq!(app.screen(), Screen::Editor, "saved, the file stays open");
        assert!(!answers(&mut app, &f, &i, Action::SaveText), "with nothing more to save");
        tap_back(&mut app, &f, &i, 0);
        assert_eq!((app.screen(), ed(&app).keys), (Screen::Editor, false), "back first puts the keyboard away");
        assert!(!app.frame(&f, &i).hits.iter().any(typing));
        assert_eq!(app.editor_layout().rows, reading, "and the text has the page's height again");
        tap_back(&mut app, &f, &i, 0);
        assert_eq!(app.screen(), Screen::Files, "then a file saved leaves at once");
        assert_eq!(app.state.editor, None);
    }

    /// The editor on a file holding "a", with "b" typed at its start.
    fn changed(f: &Fonts, i: &DeviceInfo) -> App {
        let mut app = App::new(Screen::Advanced, W, H, PPD);
        tap(&mut app, f, i, Action::Open(Screen::Files));
        app.set_files("/tmp".into(), Ok(vec![entry("a.txt", FileKind::File)]), LISTED);
        app.text_opened(f, "/tmp/a.txt".into(), Ok(Some(b"a".to_vec())), 0);
        tap_text(&mut app, f, i, 0, 0.0, 0);
        tap(&mut app, f, i, Action::Type(Cap::Char('b')));
        app
    }

    #[test]
    fn leaving_the_editor_with_changes_unsaved_asks_what_to_do_with_them() {
        let (f, i) = (fonts(), info());
        let mut app = changed(&f, &i);
        tap_back(&mut app, &f, &i, 1000);
        assert_eq!(app.screen(), Screen::Editor, "back first puts the keyboard away");
        tap_back(&mut app, &f, &i, 2000);
        assert_eq!(app.screen(), Screen::Unsaved, "and then asks before the file is left");
        assert_eq!(&*app.frame(&f, &i).title, "修改尚未保存");
        tap_back(&mut app, &f, &i, 3000);
        assert_eq!((app.screen(), ed(&app).text().as_str(), ed(&app).changed()), (Screen::Editor, "ba", true), "back from there keeps editing");
        tap_back(&mut app, &f, &i, 4000);
        assert_eq!(app.screen(), Screen::Unsaved);
        assert!(tap(&mut app, &f, &i, Action::LeaveEditor { save: false }).is_empty());
        assert_eq!((app.screen(), &app.state.editor, toast(&app)), (Screen::Files, &None, None), "the file is left without the changes");
        assert_eq!(press(&mut app, Key::Back, 5000), vec![Effect::ReadDir("/".into())], "and the pages that held it are gone");
    }

    #[test]
    fn the_page_that_asks_about_changes_saves_them_and_leaves_once_they_are_written() {
        let (f, i) = (fonts(), info());
        let mut app = changed(&f, &i);
        press(&mut app, Key::Back, 1000);
        press(&mut app, Key::Back, 2000);
        assert_eq!(app.screen(), Screen::Unsaved, "the key goes back as the bar's arrow does");
        let saving = vec![Effect::SaveText { path: "/tmp/a.txt".into(), bytes: b"ba".to_vec() }];
        assert_eq!(tap(&mut app, &f, &i, Action::LeaveEditor { save: true }), saving);
        assert_eq!(app.screen(), Screen::Unsaved, "the page stays until it hears how that went");
        app.text_saved(Err("write /tmp/.a.txt.0.saving: No space left on device (os error 28)".into()), 3000);
        assert_eq!(app.screen(), Screen::Unsaved, "a file that could not be saved is not left");
        assert!(toast(&app).is_some_and(|t| t.starts_with("保存失败：write")), "{:?}", app.toast);
        assert!(ed(&app).changed());
        assert_eq!(tap(&mut app, &f, &i, Action::LeaveEditor { save: true }), saving);
        app.text_saved(Ok(()), 4000);
        assert_eq!((app.screen(), &app.state.editor, toast(&app)), (Screen::Files, &None, Some("已保存")));

        // Saved from the editor itself after the page was turned away
        // from, the file stays open.
        let mut app = changed(&f, &i);
        press(&mut app, Key::Back, 1000);
        press(&mut app, Key::Back, 2000);
        tap(&mut app, &f, &i, Action::LeaveEditor { save: true });
        app.text_saved(Err("write /tmp/.a.txt.0.saving: No space left on device (os error 28)".into()), 3000);
        press(&mut app, Key::Back, 4000);
        assert_eq!(app.screen(), Screen::Editor);
        assert_eq!(tap(&mut app, &f, &i, Action::SaveText), saving);
        app.text_saved(Ok(()), 5000);
        assert_eq!((app.screen(), ed(&app).changed()), (Screen::Editor, false));
    }

    #[test]
    fn files_the_editor_does_not_take_are_turned_down_saying_why() {
        let (f, i) = (fonts(), info());
        let mut app = in_sdcard(&f, &i);
        let refused = [
            (Ok(None), "暂不支持编辑超过 16 MB 的文件"),
            (Ok(Some(b"\x7fELF\x02\x01\x01\0".to_vec())), "该文件不是文本文件，无法编辑"),
        ];
        for (read, said) in refused {
            app.toast = None;
            app.text_opened(&f, "/sdcard/a.bin".into(), read, 0);
            assert_eq!(app.screen(), Screen::Files);
            assert_eq!(toast(&app), Some(said));
        }
        app.text_opened(&f, "/sdcard/a.bin".into(), Err("open /sdcard/a.bin: Permission denied (os error 13)".into()), 0);
        assert_eq!(toast(&app), Some("读取失败：open /sdcard/a.bin: Permission denied (os error 13)"));
        assert_eq!(app.state.editor, None);
    }

    #[test]
    fn a_file_with_bytes_that_are_not_text_opens_saying_so_and_saves_them_as_they_were() {
        let (f, i) = (fonts(), info());
        let mut app = in_sdcard(&f, &i);
        let bytes = b"name=caf\xe9\nprice=4\n";
        app.text_opened(&f, "/sdcard/menu.ini".into(), Ok(Some(bytes.to_vec())), 0);
        assert_eq!((app.screen(), toast(&app)), (Screen::Editor, Some("非 UTF-8 的字节显示为 <xx>，保存时保持不变")));
        tap_text(&mut app, &f, &i, 1, 40.0, 100);
        tap(&mut app, &f, &i, Action::Type(Cap::Char('x')));
        let saved = Effect::SaveText { path: "/sdcard/menu.ini".into(), bytes: b"name=caf\xe9\nprice=4x\n".to_vec() };
        assert_eq!(tap(&mut app, &f, &i, Action::SaveText), vec![saved]);
        app.toast = None;
        app.text_opened(&f, "/sdcard/plain.ini".into(), Ok(Some("name=café\n".as_bytes().to_vec())), 0);
        assert_eq!(toast(&app), None, "a file that is all text opens saying nothing");
    }

    #[test]
    fn the_file_page_edits_a_file_or_the_one_a_link_leads_to_and_nothing_else() {
        let (f, i) = (fonts(), info());
        let mut app = in_sdcard(&f, &i);
        app.set_files("/sdcard".into(), Ok(vec![entry("DCIM", folder(2)), entry("fstab.qcom", FileKind::File)]), LISTED);
        hold_entry(&mut app, &f, &i, 1);
        assert_eq!(tap(&mut app, &f, &i, Action::EditEntry), vec![Effect::OpenText("/sdcard/fstab.qcom".into())], "a name that says nothing may be a text's");
        // Neither a table nor a drawing is named as text is, and both are.
        for (name, edited) in [("run.sh", true), ("list.CSV", true), ("icon.svg", true), ("a.zip", false), ("boot.img", false), ("IMG_1.jpg", false), ("app.apk", false)] {
            app.state.file = Some(entry(name, FileKind::File));
            app.refresh();
            assert_eq!(app.frame(&f, &i).hits.iter().any(|h| h.action == Action::EditEntry), edited, "{:?}", app.state.file);
        }
        let link = |folder: bool| FileKind::Link { target: "a.zip".into(), folder };
        for (kind, edited) in [(link(false), true), (link(true), false), (folder(2), false), (FileKind::Special, false), (FileKind::Unreadable, false)] {
            app.state.file = Some(entry("other", kind));
            app.refresh();
            assert_eq!(app.frame(&f, &i).hits.iter().any(|h| h.action == Action::EditEntry), edited, "{:?}", app.state.file);
        }
    }

    /// Whether the page shown draws the text `said`, on a line or over
    /// some.
    fn says(app: &mut App, f: &Fonts, i: &DeviceInfo, said: &str) -> bool {
        crate::canvas::watch_texts();
        app.refresh();
        app.frame(f, i);
        crate::canvas::take_watched().drawn.into_iter().map(|drawn| drawn.text).collect::<String>().contains(said)
    }

    #[test]
    fn the_file_page_names_the_owner_and_measures_a_folder() {
        let (f, i) = (fonts(), info());
        let mut app = in_sdcard(&f, &i);
        hold_entry(&mut app, &f, &i, 0);
        assert_eq!(app.state.file_more, FileMore::default());
        assert!(says(&mut app, &f, &i, "正在计算…") && says(&mut app, &f, &i, "所有者 0"));
        app.file_inspected("/sdcard/a.zip", Some("nobody".into()), None, None);
        assert_eq!(app.state.file_more, FileMore::default(), "what is found of another entry is not this one's");
        app.file_inspected("/sdcard/DCIM", Some("root".into()), None, Some("u:object_r:media_rw_data_file:s0".into()));
        app.folder_measured("/sdcard/DCIM", Some(3 << 20));
        for said in ["所有者 root", "用户组 0", "u:object_r:media_rw_data_file:s0", "3145728 字节"] {
            assert!(says(&mut app, &f, &i, said), "{said}");
        }
        app.folder_measured("/sdcard/DCIM", None);
        assert!(!says(&mut app, &f, &i, "3145728 字节"));
        assert!(!app.frame(&f, &i).hits.iter().any(|h| h.action == Action::SumEntry), "a folder has no checksums");
        app.key(Key::Back, 0);
        app.folder_measured("/sdcard/DCIM", Some(1));
        assert_eq!(app.screen(), Screen::Files, "told once the page is gone, nothing comes of it");
    }

    #[test]
    fn a_files_checksums_are_worked_out_once_asked_for() {
        let (f, i) = (fonts(), info());
        let mut app = in_sdcard(&f, &i);
        hold_entry(&mut app, &f, &i, 1);
        assert_eq!(tap(&mut app, &f, &i, Action::SumEntry), vec![Effect::SumFile("/sdcard/a.zip".into())]);
        assert!(tap(&mut app, &f, &i, Action::SumEntry).is_empty(), "once is enough");
        app.file_summed("/sdcard/a.zip", Ok(FileSums::Working(0.42)), 0);
        assert!(says(&mut app, &f, &i, "已完成 42%"));
        let known = FileSums::Known { md5: "900150983cd24fb0d6963f7d28e17f72".into(), sha256: "ba7816bf8f01cfea".into() };
        app.file_summed("/sdcard/a.zip", Ok(known.clone()), 0);
        assert!(says(&mut app, &f, &i, "900150983cd24fb0d6963f7d28e17f72") && says(&mut app, &f, &i, "ba7816bf8f01cfea"));
        assert!(!app.frame(&f, &i).hits.iter().any(|h| h.action == Action::SumEntry), "known, they need no working out");
        // Listed the same again they stand; changed, they are another's.
        app.set_files("/sdcard".into(), Ok(vec![entry("a.zip", FileKind::File)]), LISTED);
        assert_eq!(app.state.file_more.sums, known);
        app.set_files("/sdcard".into(), Ok(vec![FileRow { size: 9, ..entry("a.zip", FileKind::File) }]), LISTED);
        assert_eq!(app.state.file_more.sums, FileSums::Unasked);
        tap(&mut app, &f, &i, Action::SumEntry);
        app.file_summed("/sdcard/a.zip", Err("Input/output error".into()), 0);
        assert_eq!(app.state.file_more.sums, FileSums::Unasked, "to be asked for again");
        assert!(toast(&app).is_some_and(|said| said.contains("Input/output error")));
    }

    #[test]
    fn a_link_to_a_text_file_opens_to_edit() {
        let (f, i) = (fonts(), info());
        let mut app = in_sdcard(&f, &i);
        let link = FileKind::Link { target: "/system/etc/hosts.txt".into(), folder: false };
        app.set_files("/sdcard".into(), Ok(vec![entry("hosts.txt", link)]), LISTED);
        assert_eq!(tap(&mut app, &f, &i, Action::OpenEntry(0)), vec![Effect::OpenText("/sdcard/hosts.txt".into())]);
    }

    #[test]
    fn the_file_page_shows_a_file_as_saved() {
        let (f, i) = (fonts(), info());
        let mut app = in_sdcard(&f, &i);
        hold_entry(&mut app, &f, &i, 1);
        app.text_opened(&f, "/sdcard/a.zip".into(), Ok(Some(b"x".to_vec())), 0);
        let saved = FileRow { size: 9, modified: LISTED, ..entry("a.zip", FileKind::File) };
        app.set_files("/sdcard".into(), Ok(vec![entry("DCIM", folder(2)), saved.clone()]), LISTED);
        assert_eq!(app.state.file, Some(saved));
    }

    #[test]
    fn a_tap_on_the_text_moves_the_cursor_and_a_drag_or_a_flick_scrolls_it() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Files, W, H, PPD);
        let text: String = (0..200).map(|n| format!("line {n}\n")).collect();
        app.text_opened(&f, "/tmp/long.txt".into(), Ok(Some(text.into_bytes())), 0);
        tap_text(&mut app, &f, &i, 2, 4.2, 0);
        assert_eq!(ed(&app).cursor(), (2, 4), "after \"line\" on the third row");
        let (card, pitch) = app.frame(&f, &i).scrollback.expect("the editor's text scrolls");
        assert_eq!(card, app.editor_layout().card, "the card that ends over the keys");
        let (x, y) = (card.x + card.w / 2.0, card.y + card.h / 2.0);
        app.touch(Touch::Down(0, x, y), &f, 1000);
        app.touch(Touch::Move(0, x, y - pitch * 5.5), &f, 1010);
        app.touch(Touch::Up(0), &f, 1400);
        assert_eq!(ed(&app).top(), 5, "up shows the lines after");
        assert_eq!(ed(&app).cursor(), (2, 4), "a drag leaves the cursor where it was");
        assert_eq!(app.top().1, 0.0, "the page itself stays put");
        tap_at(&mut app, &f, &i, Action::Edit(EditPart::Key(EditKey::Down)), 2000);
        assert_eq!((ed(&app).cursor(), ed(&app).top()), ((3, 4), 3), "moving the cursor brings it into view");
        app.touch(Touch::Down(0, x, y), &f, 3000);
        for k in 1..=5 {
            app.touch(Touch::Move(0, x, y - pitch * k as f32), &f, 3000 + k * 8);
        }
        app.touch(Touch::Up(0), &f, 3045);
        let lifted = ed(&app).top();
        app.tick(3200);
        let gliding = ed(&app).top();
        assert!(gliding > lifted + 5, "a flick glides on: {lifted} to {gliding}");
        app.touch(Touch::Down(0, x, y), &f, 3210);
        app.touch(Touch::Up(0), &f, 3220);
        app.tick(4000);
        assert_eq!(ed(&app).top(), gliding, "a finger on it stops it there");
        assert_eq!(ed(&app).cursor(), (3, 4), "and puts no cursor down");
    }

    #[test]
    fn a_name_the_folder_cannot_take_is_turned_down_before_renaming() {
        let (f, i) = (fonts(), info());
        let mut app = in_sdcard(&f, &i);
        hold_entry(&mut app, &f, &i, 1);
        tap(&mut app, &f, &i, Action::RenameEntry);
        let refused =
            [("", "请输入名称"), ("..", "名称不能为\".\"或\"..\""), ("x/y", "名称不能包含\"/\""), ("DCIM", "该文件夹中已有\"DCIM\"")];
        for (name, said) in refused {
            app.state.new_name = name.into();
            app.toast = None;
            assert!(tap(&mut app, &f, &i, Action::Type(Cap::Enter)).is_empty(), "{name:?} is not renamed to");
            assert_eq!(app.toast.as_ref().map(|t| t.0.as_str()), Some(said));
            assert_eq!(app.screen(), Screen::Rename);
        }
        app.state.new_name = "a.zip".into();
        assert!(tap(&mut app, &f, &i, Action::Type(Cap::Enter)).is_empty());
        assert_eq!(app.screen(), Screen::FileInfo, "the name left as it was, the page goes");
    }
}
