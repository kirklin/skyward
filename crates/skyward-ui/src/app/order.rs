//! The order the entries of a folder are listed in: folders first, then by
//! what was chosen from the list under the page's round button.

use super::*;
use std::cmp::Ordering;

/// What the entries of a folder are listed by.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortBy {
    Name,
    /// When they were last changed.
    Modified,
    Size,
    /// The ending of their names.
    Kind,
}

/// The order entries are listed in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Order {
    pub by: SortBy,
    /// The last first: names from Z, the newest, the largest.
    pub down: bool,
}

impl Default for Order {
    fn default() -> Self {
        Order { by: SortBy::Name, down: false }
    }
}

impl Order {
    /// The order choosing `by` gives while entries are in this one: the
    /// other way round where they are listed by it already, and otherwise
    /// what is mostly looked for first, the newest and the largest.
    pub fn chosen(self, by: SortBy) -> Order {
        let down = if self.by == by { !self.down } else { matches!(by, SortBy::Modified | SortBy::Size) };
        Order { by, down }
    }

    /// Put `entries` in this order. Folders and links to folders come
    /// first; having no size or ending, they go by name where those count.
    /// Entries alike in what they are listed by go by name.
    pub fn sort(self, entries: &mut [FileRow]) {
        let folder = |e: &FileRow| matches!(e.kind, FileKind::Folder { .. } | FileKind::Link { folder: true, .. });
        let turned = |order: Ordering| if self.down { order.reverse() } else { order };
        entries.sort_by(|a, b| {
            let (in_a, in_b) = (folder(a), folder(b));
            let by = match self.by {
                _ if in_a != in_b => return in_b.cmp(&in_a),
                SortBy::Name => return turned(names(&a.name, &b.name)),
                SortBy::Modified => a.modified.cmp(&b.modified),
                SortBy::Size | SortBy::Kind if in_a => Ordering::Equal,
                SortBy::Size => a.size.cmp(&b.size),
                SortBy::Kind => ending(&a.name).cmp(&ending(&b.name)),
            };
            turned(by).then_with(|| names(&a.name, &b.name))
        });
    }
}

/// The ending of a name that says what the file holds, in lower case;
/// nothing for a name without one.
fn ending(name: &str) -> String {
    std::path::Path::new(name).extension().map(|ext| ext.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// How two names go: ignoring case, and a number in them by what it counts
/// to, so that `part2` goes before `part10`. Names that differ in nothing
/// else go by their letters as they are.
fn names(a: &str, b: &str) -> Ordering {
    let (mut x, mut y) = (a, b);
    loop {
        let (Some(p), Some(q)) = (x.chars().next(), y.chars().next()) else {
            return x.len().cmp(&y.len()).then_with(|| a.cmp(b));
        };
        let order = if p.is_ascii_digit() && q.is_ascii_digit() {
            let (m, n) = (number(&mut x), number(&mut y));
            m.len().cmp(&n.len()).then_with(|| m.cmp(n))
        } else {
            (x, y) = (&x[p.len_utf8()..], &y[q.len_utf8()..]);
            p.to_lowercase().cmp(q.to_lowercase())
        };
        if order != Ordering::Equal {
            return order;
        }
    }
}

/// The digits `name` starts with, taken off it, without the zeros before
/// them.
fn number<'a>(name: &mut &'a str) -> &'a str {
    let end = name.find(|ch: char| !ch.is_ascii_digit()).unwrap_or(name.len());
    let (digits, rest) = name.split_at(end);
    *name = rest;
    digits.trim_start_matches('0')
}

impl App {
    /// List the entries of folders by `by`, from now on, or the other way
    /// round. The folder shown goes to its top, where the first of them
    /// now are.
    pub(super) fn sort_by(&mut self, by: SortBy) {
        self.close_menu();
        let order = self.state.order.chosen(by);
        self.state.order = order;
        for folder in [&mut self.state.files, &mut self.state.storage, &mut self.state.drive] {
            if let Ok(entries) = &mut folder.entries {
                order.sort(entries);
            }
        }
        self.top_mut().1 = 0.0;
        self.fling = None;
        self.bounce = None;
        self.snap = true;
        self.refresh();
    }

    /// List hidden entries or leave them out, from now on: the folder shown
    /// is read again.
    pub(super) fn toggle_hidden(&mut self) -> Vec<Effect> {
        self.close_menu();
        self.state.show_hidden = !self.state.show_hidden;
        vec![Effect::ReadDir(self.state.files.path.clone())]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::*;

    fn listed(order: Order, entries: &[FileRow]) -> Vec<String> {
        let mut entries = entries.to_vec();
        order.sort(&mut entries);
        entries.into_iter().map(|e| e.name).collect()
    }

    fn file(name: &str, size: u64, modified: i64) -> FileRow {
        FileRow { size, modified, ..entry(name, FileKind::File) }
    }

    #[test]
    fn names_go_as_people_count_them() {
        let entries = ["part10", "Part2", "part1", "part02", "a", "B", "", "part", "第10章", "第9章"].map(|name| entry(name, FileKind::File));
        assert_eq!(listed(Order::default(), &entries), ["", "a", "B", "part", "part1", "Part2", "part02", "part10", "第9章", "第10章"]);
        let long = ["log.20261231000000000000000000", "log.3"].map(|name| entry(name, FileKind::File));
        assert_eq!(listed(Order::default(), &long), ["log.3", "log.20261231000000000000000000"], "a number longer than any type holds");
    }

    #[test]
    fn folders_come_first_whichever_way_the_rest_go() {
        let link = FileKind::Link { target: "/data/media/0".into(), folder: true };
        let newer = FileRow { modified: 50, ..entry("zeta", folder(1)) };
        let entries = [file("b.zip", 10, 30), file("a.txt", 30, 10), newer, entry("sdcard", link), file("c.txt", 20, 20), file("noted", 20, 40)];
        let order = |by, down| listed(Order { by, down }, &entries);
        assert_eq!(order(SortBy::Name, false), ["sdcard", "zeta", "a.txt", "b.zip", "c.txt", "noted"]);
        assert_eq!(order(SortBy::Name, true), ["zeta", "sdcard", "noted", "c.txt", "b.zip", "a.txt"]);
        assert_eq!(order(SortBy::Size, true), ["sdcard", "zeta", "a.txt", "c.txt", "noted", "b.zip"], "alike in size, by name");
        assert_eq!(order(SortBy::Size, false), ["sdcard", "zeta", "b.zip", "c.txt", "noted", "a.txt"]);
        assert_eq!(order(SortBy::Kind, false), ["sdcard", "zeta", "noted", "a.txt", "c.txt", "b.zip"]);
        assert_eq!(order(SortBy::Modified, true)[2..], ["noted", "b.zip", "c.txt", "a.txt"]);
    }

    #[test]
    fn an_order_chosen_again_turns_round() {
        let newest = Order::default().chosen(SortBy::Modified);
        assert_eq!(newest, Order { by: SortBy::Modified, down: true });
        assert_eq!(newest.chosen(SortBy::Modified), Order { by: SortBy::Modified, down: false });
        assert_eq!(newest.chosen(SortBy::Kind), Order { by: SortBy::Kind, down: false });
        assert!(Order::default().chosen(SortBy::Name).down);
    }

    #[test]
    fn the_folders_list_sorts_what_is_shown_at_once() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Advanced, W, H, PPD);
        tap(&mut app, &f, &i, Action::Open(Screen::Files));
        let entries: Vec<FileRow> = (0..40).map(|n| file(&format!("f{n}"), n, 100 - n as i64)).collect();
        let shown = |app: &App| app.state.files.entries.as_ref().expect("listed").iter().map(|e| e.name.clone()).take(2).collect::<Vec<_>>();
        app.set_files("/sdcard".into(), Ok(entries.iter().rev().cloned().collect()), LISTED);
        assert_eq!(shown(&app), ["f0", "f1"], "listed in order however they were read");
        app.frame(&f, &i);
        app.top_mut().1 = 500.0;
        app.refresh();
        tap(&mut app, &f, &i, Action::OpenFolderMenu);
        assert!(tap(&mut app, &f, &i, Action::Sort(SortBy::Size)).is_empty());
        assert_eq!((shown(&app), app.top().1, app.state.folder_menu), (vec!["f39".into(), "f38".into()], 0.0, false));
        check_drawn(&mut app, &f, &i, 100);
        app.set_files("/sdcard/more".into(), Ok(entries.clone()), LISTED);
        assert_eq!(shown(&app), ["f39", "f38"], "and every folder after it");
        tap(&mut app, &f, &i, Action::OpenFolderMenu);
        tap(&mut app, &f, &i, Action::Sort(SortBy::Size));
        assert_eq!(shown(&app), ["f0", "f1"], "chosen again, the other way round");
    }

    #[test]
    fn hidden_entries_are_left_out_once_asked() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Advanced, W, H, PPD);
        tap(&mut app, &f, &i, Action::Open(Screen::Files));
        let entries = || Ok(vec![entry(".thumbnails", folder(2)), entry("DCIM", folder(3)), entry(".nomedia", FileKind::File)]);
        app.set_files("/sdcard".into(), entries(), LISTED);
        tap(&mut app, &f, &i, Action::OpenFolderMenu);
        assert_eq!(tap(&mut app, &f, &i, Action::ToggleHidden), vec![Effect::ReadDir("/sdcard".into())]);
        app.set_files("/sdcard".into(), entries(), LISTED);
        assert_eq!(app.state.files.entries.as_ref().map(Vec::len), Ok(1));
        tap(&mut app, &f, &i, Action::OpenFolderMenu);
        assert_eq!(tap(&mut app, &f, &i, Action::ToggleHidden), vec![Effect::ReadDir("/sdcard".into())]);
        app.set_files("/sdcard".into(), entries(), LISTED);
        assert_eq!(app.state.files.entries.as_ref().map(Vec::len), Ok(3));
    }

    #[test]
    fn a_file_to_install_is_looked_for_in_the_same_order() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Install, &f, &i);
        app.data_waiting(None);
        let page = Screen::Choose(Place::Storage);
        tap(&mut app, &f, &i, Action::Open(page));
        app.set_place(Place::Storage, String::new(), Ok(vec![file("a.zip", 1, 10), file("b.zip", 2, 20)]), LISTED);
        tap(&mut app, &f, &i, Action::OpenFolderMenu);
        check_drawn(&mut app, &f, &i, 100);
        assert!(app.key(Key::Back, 200).is_empty());
        assert_eq!((app.screen(), app.state.folder_menu), (page, false), "back closes the list");
        tap(&mut app, &f, &i, Action::OpenFolderMenu);
        assert!(tap(&mut app, &f, &i, Action::Sort(SortBy::Modified)).is_empty());
        let first = app.state.storage.entries.as_ref().expect("listed")[0].name.clone();
        assert_eq!((app.screen(), first.as_str()), (page, "b.zip"), "the newest first");
        check_drawn(&mut app, &f, &i, 300);
    }
}
