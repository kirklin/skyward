//! The text editor as fingers and the keyboard work it: typing into the
//! text or into the bar open over the keyboard, the editor's own keys,
//! taps and holds on the text, the handles of the selection, and the mark
//! that scrolls the text.

use super::*;
use crate::editor::Bar as EditBar;

/// What the keyboard's part of the editor page is drawn from: what stands
/// under the card, the keyboard's layer, and what its Enter key does.
type KeyboardLook = (Under, Layer, Option<EnterDoes>);

/// What the keyboard's Enter key does while a bar is open over it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EnterDoes {
    Next,
    Replace,
    Go,
}

impl App {
    fn ed(&self) -> &Editor {
        self.state.editor.as_ref().expect("the editor page shows a file")
    }

    fn ed_mut(&mut self) -> &mut Editor {
        self.state.editor.as_mut().expect("the editor page shows a file")
    }

    /// Where the editor's card and what is under it sit, as the editor
    /// stands.
    pub(super) fn editor_layout(&self) -> editor::Layout {
        editor::layout(&self.theme(), self.text_cell, self.ed().under())
    }

    fn keyboard_look(&self) -> KeyboardLook {
        let enter = self.ed().bar.as_ref().map(|bar| match bar {
            EditBar::Find { field: editor::Field::Query, .. } => EnterDoes::Next,
            EditBar::Find { field: editor::Field::With, .. } => EnterDoes::Replace,
            EditBar::Goto { .. } => EnterDoes::Go,
        });
        (self.ed().under(), self.state.layer, enter)
    }

    /// Wrap the editor's text to the card as it now stands, with or
    /// without the keyboard under it.
    pub(super) fn fit_editor(&mut self) {
        let l = self.editor_layout();
        self.ed_mut().resize(l.cols, l.rows);
    }

    /// The editor changed: wrap it to its card and draw the page again,
    /// all of it where the keyboard came, went or changed since it looked
    /// as `before`, else what lies above the keyboard.
    fn redraw_editor(&mut self, before: KeyboardLook) {
        self.fit_editor();
        self.edits += 1;
        if self.keyboard_look() == before {
            self.refresh_text();
        } else {
            self.refresh();
        }
    }

    /// The editor's text or cursor changed: draw again what lies above the
    /// keyboard, which stays as it was.
    pub(super) fn refresh_text(&mut self) {
        let t = self.theme();
        let keyboard = if self.ed().under() == Under::Nothing { 0.0 } else { widgets::keyboard_height(&t) };
        self.refresh_rows(0, (t.m.h as f32 - keyboard).floor() as u32);
    }

    /// Close the bar open over the keyboard, which goes back to letters
    /// from the digits a line's number is typed in.
    fn close_bar(&mut self) {
        if matches!(self.ed_mut().bar.take(), Some(EditBar::Goto { .. })) {
            self.state.layer = Layer::Letters;
        }
    }

    /// Go to the line whose number the bar holds, and close the bar; a
    /// bar that holds none stays.
    fn go_to_line(&mut self) {
        if self.ed_mut().goto() {
            self.close_bar();
        }
    }

    /// A key of the keyboard on the editor page. It types into the bar
    /// open over the keyboard, where Enter does what the bar is for; with
    /// none open, a character or a space goes in at the cursor, Enter
    /// breaks the line there and backspace takes away what is before it.
    /// The layer keys change the keyboard.
    pub(super) fn edit_typed(&mut self, cap: Cap) {
        let before = self.keyboard_look();
        let shifted = self.state.layer == Layer::Shifted;
        let ed = self.state.editor.as_mut().expect("the editor page shows a file");
        let in_bar = ed.bar.is_some();
        let typed = match cap {
            Cap::Char(ch) if shifted => Some(Some(ch.to_ascii_uppercase())),
            Cap::Char(ch) => Some(Some(ch)),
            Cap::Space => Some(Some(' ')),
            Cap::Backspace => Some(None),
            Cap::Enter | Cap::Shift | Cap::Show(_) => None,
        };
        match (typed, cap) {
            (Some(ch), _) if in_bar => ed.bar_typed(ch),
            (Some(Some(ch)), _) => ed.insert(ch),
            (Some(None), _) => ed.backspace(),
            (None, Cap::Enter) => match before.2 {
                None => ed.newline(),
                Some(EnterDoes::Next) => {
                    ed.find(true);
                }
                Some(EnterDoes::Replace) => {
                    ed.replace();
                }
                Some(EnterDoes::Go) => self.go_to_line(),
            },
            (None, Cap::Shift) => self.state.layer = if shifted { Layer::Letters } else { Layer::Shifted },
            (None, Cap::Show(shown)) => self.state.layer = shown,
            (None, _) => unreachable!("{cap:?} types a character"),
        }
        // A capital lasts one letter.
        if shifted && matches!(cap, Cap::Char(_)) {
            self.state.layer = Layer::Letters;
        }
        self.redraw_editor(before);
    }

    /// A part of the editor page was tapped: one of its keys, a choice
    /// offered beside the selection or in the list under the round button,
    /// or a control of the bar open over the keyboard.
    pub(super) fn edit_part(&mut self, part: EditPart, now: u64) {
        let l = self.state.lang;
        self.close_menu();
        let before = self.keyboard_look();
        let mut said = None;
        let ed = self.state.editor.as_mut().expect("the editor page shows a file");
        match part {
            EditPart::Key(key) => {
                ed.bubble = false;
                match key {
                    EditKey::Undo => {
                        ed.undo();
                    }
                    EditKey::Redo => {
                        ed.redo();
                    }
                    EditKey::Find => ed.open_find(),
                    EditKey::Top => ed.to_top(),
                    EditKey::Bottom => ed.to_bottom(),
                    EditKey::PageUp => ed.page_up(),
                    EditKey::PageDown => ed.page_down(),
                    EditKey::HideKeys => ed.keys = false,
                    EditKey::Tab => ed.insert('\t'),
                    EditKey::Home => ed.home(),
                    EditKey::End => ed.end(),
                    EditKey::Left => ed.left(),
                    EditKey::Up => ed.up(),
                    EditKey::Down => ed.down(),
                    EditKey::Right => ed.right(),
                    EditKey::Delete => ed.delete(),
                }
            }
            EditPart::Do(act) => match act {
                EditAct::Cut => {
                    if let Some(text) = ed.cut() {
                        self.state.text_clip = Some(text);
                    }
                    ed.bubble = false;
                }
                EditAct::Copy => {
                    if let Some(text) = ed.selected() {
                        self.state.text_clip = Some(text);
                    }
                    ed.bubble = false;
                }
                EditAct::Paste => {
                    if let Some(text) = &self.state.text_clip {
                        ed.paste(text);
                    }
                    ed.bubble = false;
                }
                EditAct::SelectAll => ed.select_all(),
                EditAct::Menu => {
                    ed.menu = true;
                    ed.bubble = false;
                }
                EditAct::Find => ed.open_find(),
                EditAct::Goto => {
                    ed.open_goto();
                    self.state.layer = Layer::Digits;
                }
                EditAct::Go => self.go_to_line(),
                EditAct::Prev => {
                    ed.find(false);
                }
                EditAct::Next => {
                    ed.find(true);
                }
                EditAct::Replace => {
                    ed.replace();
                }
                EditAct::ReplaceAll => {
                    let n = ed.replace_all();
                    said = (n > 0).then(|| texts::editor::replaced(l, n as u64));
                }
                EditAct::CloseBar => self.close_bar(),
                EditAct::Into(into) => {
                    if let Some(EditBar::Find { field, .. }) = &mut ed.bar {
                        *field = into;
                    }
                }
            },
            // The handles and the mark are dragged; a tap does nothing.
            EditPart::Handle(_) | EditPart::Thumb => {}
        }
        self.redraw_editor(before);
        if let Some(said) = said {
            self.say(&said, now);
        }
    }

    /// The row and column of the text under page point `x`, `y` of the
    /// card: the first row for a point above the rows, the last for one
    /// below.
    fn text_at(&self, x: f32, y: f32) -> (usize, f32) {
        let (l, ed) = (self.editor_layout(), self.ed());
        (ed.top() + l.row_at(y), l.col_at(ed, x))
    }

    /// A tap at `x`, `y` on the editor's card puts the cursor between the
    /// characters nearest it and brings the keyboard up; a second tap
    /// there soon after selects the word the first was on.
    pub(super) fn text_tapped(&mut self, x: f32, y: f32, now: u64) {
        if !self.editor_layout().card.contains(x, y) {
            return;
        }
        let before = self.keyboard_look();
        let near = self.theme().m.dp(DOUBLE_TAP_DP);
        let again = self.last_tap.filter(|&(at, tx, ty, ..)| now <= at + DOUBLE_TAP_MS && (x - tx).abs() <= near && (y - ty).abs() <= near);
        let (row, col) = self.text_at(x, y);
        self.close_bar();
        let ed = self.ed_mut();
        match again {
            // The text may have moved under the finger as the keyboard
            // came up: the word is the one first tapped.
            Some((.., row, col)) => ed.select_word(row, col),
            None => ed.place(row, col),
        }
        ed.keys = true;
        self.last_tap = again.is_none().then_some((now, x, y, row, col));
        self.redraw_editor(before);
    }

    /// The editor's text held at `x`, `y`: the word there is selected,
    /// with what can be done with it offered beside it, and the motor
    /// taps.
    pub(super) fn held_text(&mut self, x: f32, y: f32) -> Vec<Effect> {
        if !self.editor_layout().card.contains(x, y) {
            return Vec::new();
        }
        let before = self.keyboard_look();
        let (row, col) = self.text_at(x, y);
        self.close_bar();
        self.ed_mut().select_word(row, col);
        self.last_tap = None;
        self.redraw_editor(before);
        if self.state.vibrate {
            vec![Effect::Haptic]
        } else {
            Vec::new()
        }
    }

    /// A finger came down at `x`, `y` on the handle of the selection's
    /// end, or of its start: it holds that end, which follows it.
    pub(super) fn grab_handle(&mut self, end: bool, x: f32, y: f32, now: u64) -> Drag {
        let before = self.keyboard_look();
        let l = self.editor_layout();
        let ed = self.ed_mut();
        let (from, to) = ed.selection_spots().expect("a handle shows at an end of a selection");
        let (row, col) = if end { to } else { from };
        ed.grab(end);
        // The finger keeps as far from the middle of the row's end as it
        // came down, so the end does not jump under it.
        let held = (l.text_x(ed) + col as f32 * l.cell, l.y0 + (row.saturating_sub(ed.top()) as f32 + 0.5) * l.pitch);
        self.redraw_editor(before);
        Drag::Handle { off: (x - held.0, y - held.1), at: (x, y), next: now + HANDLE_SCROLL_MS }
    }

    /// The finger holding an end of the selection is at `at`: the end goes
    /// to the text under where the finger holds it.
    pub(super) fn move_handle(&mut self, off: (f32, f32), at: (f32, f32)) {
        let (row, col) = self.text_at(at.0 - off.0, at.1 - off.1);
        self.ed_mut().extend_to(row, col);
        self.edits += 1;
        self.refresh_text();
    }

    /// Which way the text scrolls under an end of the selection whose
    /// handle a finger at `at` holds `off` from the end: up a row while
    /// the end is held above the card's first row and there is text
    /// before it, down a row while the finger, which holds the handle
    /// from under its row, is below the last row and there is text after.
    pub(super) fn handle_past(&self, off: (f32, f32), at: (f32, f32)) -> Option<isize> {
        let (l, ed) = (self.editor_layout(), self.ed());
        if at.1 - off.1 < l.y0 && ed.top() > 0 {
            Some(-1)
        } else if at.1 > l.y0 + l.rows as f32 * l.pitch && ed.top() + ed.view() < ed.total() {
            Some(1)
        } else {
            None
        }
    }

    /// Scroll the text `rows` rows under an end of the selection held
    /// past the card's first or last row, and take the end along.
    pub(super) fn pull_handle(&mut self, rows: isize, off: (f32, f32), at: (f32, f32)) {
        self.ed_mut().scroll(rows);
        self.move_handle(off, at);
    }

    /// The finger let the end of the selection go: what can be done with
    /// the selection is offered beside it again.
    pub(super) fn drop_handle(&mut self) {
        self.ed_mut().bubble = true;
        self.edits += 1;
        self.refresh_text();
    }

    /// How far below the top of the mark that shows where the view stands
    /// page height `y` is, for a finger to drag the mark from there.
    pub(super) fn thumb_grab(&self, y: f32) -> f32 {
        let l = self.editor_layout();
        let thumb = l.thumb(&self.theme(), self.ed()).expect("the mark is dragged while it shows");
        (y - thumb.y).clamp(0.0, thumb.h)
    }

    /// The finger dragging that mark, holding it `grab` below its top, is
    /// at page height `y`: the view goes where the mark is dragged to.
    pub(super) fn drag_thumb(&mut self, grab: f32, y: f32) {
        let (t, l) = (self.theme(), self.editor_layout());
        let row = l.scrolled_to(&t, self.ed(), y - grab);
        self.ed_mut().scroll_to(row);
        self.refresh_text();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::*;

    fn act(act: EditAct) -> Action {
        Action::Edit(EditPart::Do(act))
    }

    fn key(key: EditKey) -> Action {
        Action::Edit(EditPart::Key(key))
    }

    /// The editor on /tmp/a.txt holding `text`, as it opens: to be read.
    fn reading(f: &Fonts, text: &str) -> App {
        let mut app = App::new(Screen::Files, W, H, PPD);
        app.set_files("/tmp".into(), Ok(vec![entry("a.txt", FileKind::File)]), LISTED);
        app.text_opened(f, "/tmp/a.txt".into(), Ok(Some(text.as_bytes().to_vec())), 0);
        app
    }

    /// Two hundred numbered lines.
    fn long() -> String {
        (0..200).map(|n| format!("line {n} of the file\n")).collect()
    }

    /// What the page offers beside the selection or the cursor.
    fn offered(app: &mut App, f: &Fonts, i: &DeviceInfo) -> Vec<EditAct> {
        let beside = [EditAct::Cut, EditAct::Copy, EditAct::Paste, EditAct::SelectAll];
        let choice = |h: &Hit| match h.action {
            Action::Edit(EditPart::Do(act)) if beside.contains(&act) => Some(act),
            _ => None,
        };
        app.frame(f, i).hits.iter().filter_map(choice).collect()
    }

    /// The choices of the list open under the round button.
    fn listed(app: &mut App, f: &Fonts, i: &DeviceInfo) -> Vec<Action> {
        app.frame(f, i).menu.as_ref().map_or_else(Vec::new, |menu| menu.hits.iter().map(|h| h.action).collect())
    }

    fn selected(app: &App) -> Option<String> {
        ed(app).selected()
    }

    /// Hold the text at column `col` of row `row` of the view from `now`
    /// until the word there is selected, and let go.
    fn hold_text(app: &mut App, f: &Fonts, i: &DeviceInfo, row: usize, col: f32, now: u64) -> Vec<Effect> {
        app.frame(f, i);
        let (x, y) = text_spot(app, row, col);
        app.touch(Touch::Down(0, x, y), f, now);
        let fx = app.tick(now + LONG_PRESS_MS);
        app.touch(Touch::Up(0), f, now + LONG_PRESS_MS + 50);
        fx
    }

    #[test]
    fn a_second_tap_selects_the_word_and_what_is_copied_is_put_in_elsewhere() {
        let (f, i) = (fonts(), info());
        let mut app = reading(&f, "echo hello world\n");
        tap_text(&mut app, &f, &i, 0, 6.2, 5000);
        assert_eq!((ed(&app).cursor(), selected(&app), ed(&app).keys), ((0, 6), None, true), "a tap puts the cursor down and brings the keyboard");
        check_drawn(&mut app, &f, &i, 5100);
        tap_text(&mut app, &f, &i, 0, 6.2, 5200);
        assert_eq!(selected(&app).as_deref(), Some("hello"), "a second tap soon after selects the word");
        assert_eq!(offered(&mut app, &f, &i), [EditAct::Cut, EditAct::Copy, EditAct::SelectAll]);
        let frame = app.frame(&f, &i);
        assert!(frame.caret.is_none(), "no cursor blinks in a selection");
        let handles = frame.hits.iter().filter(|h| matches!(h.action, Action::Edit(EditPart::Handle(_)))).count();
        assert_eq!(handles, 2, "each end has its handle");
        check_drawn(&mut app, &f, &i, 5300);
        tap_at(&mut app, &f, &i, act(EditAct::Copy), 6000);
        assert_eq!(app.state.text_clip.as_deref(), Some("hello"));
        assert_eq!(offered(&mut app, &f, &i), [], "the choices go once one is taken");
        assert_eq!((selected(&app).as_deref(), ed(&app).changed()), (Some("hello"), false), "what was copied stays selected, and the text is as it was");
        check_drawn(&mut app, &f, &i, 6100);
        tap_text(&mut app, &f, &i, 0, 40.0, 7000);
        assert_eq!((ed(&app).cursor(), selected(&app)), ((0, 16), None), "a tap past the end of a line goes to its end");
        tap_text(&mut app, &f, &i, 0, 40.0, 7200);
        assert_eq!(offered(&mut app, &f, &i), [EditAct::Paste, EditAct::SelectAll], "a second tap where no word is offers what was copied");
        tap_at(&mut app, &f, &i, act(EditAct::Paste), 8000);
        assert_eq!(ed(&app).text(), "echo hello worldhello\n");
        check_drawn(&mut app, &f, &i, 8100);
        // A tap long after another is a tap of its own.
        tap_text(&mut app, &f, &i, 0, 1.2, 9000);
        tap_text(&mut app, &f, &i, 0, 1.2, 9001 + DOUBLE_TAP_MS);
        assert_eq!((ed(&app).cursor(), selected(&app)), ((0, 1), None));
        // So is one somewhere else.
        tap_text(&mut app, &f, &i, 0, 1.2, 12000);
        tap_text(&mut app, &f, &i, 0, 12.2, 12100);
        assert_eq!((ed(&app).cursor(), selected(&app)), ((0, 12), None));
        // The third of three in a row starts over.
        tap_text(&mut app, &f, &i, 0, 12.2, 12200);
        assert_eq!(selected(&app).as_deref(), Some("worldhello"));
        tap_text(&mut app, &f, &i, 0, 12.2, 12300);
        assert_eq!((ed(&app).cursor(), selected(&app)), ((0, 12), None));
    }

    #[test]
    fn the_text_held_selects_a_word_with_the_keyboard_left_away() {
        let (f, i) = (fonts(), info());
        let mut app = reading(&f, "echo hello world\n");
        app.frame(&f, &i);
        let (x, y) = text_spot(&app, 0, 12.5);
        app.touch(Touch::Down(0, x, y), &f, 5000);
        assert!(app.deadline(5000).is_some_and(|due| due <= 5000 + LONG_PRESS_MS), "the page wakes to see the finger still there");
        assert!(app.tick(5000 + LONG_PRESS_MS - 1).is_empty());
        assert_eq!(selected(&app), None);
        assert_eq!(app.tick(5000 + LONG_PRESS_MS), vec![Effect::Haptic], "the motor taps as the word is taken");
        assert_eq!((selected(&app).as_deref(), ed(&app).keys), (Some("world"), false));
        app.touch(Touch::Up(0), &f, 5600);
        assert_eq!((selected(&app).as_deref(), ed(&app).keys), (Some("world"), false), "lifting leaves it selected and the page as it was");
        assert_eq!(offered(&mut app, &f, &i), [EditAct::Cut, EditAct::Copy, EditAct::SelectAll]);
        check_drawn(&mut app, &f, &i, 5700);
        tap_at(&mut app, &f, &i, act(EditAct::Cut), 6000);
        assert_eq!((ed(&app).text().as_str(), app.state.text_clip.as_deref(), selected(&app)), ("echo hello \n", Some("world"), None));
        assert_eq!(app.frame(&f, &i).second, Some((widgets::Glyph::Done, Action::SaveText)), "cut, there is something to save");
        check_drawn(&mut app, &f, &i, 6100);
        // A finger that moves before then scrolls, and selects nothing.
        let mut app = reading(&f, &long());
        app.frame(&f, &i);
        let (x, y) = text_spot(&app, 20, 2.5);
        app.touch(Touch::Down(0, x, y), &f, 5000);
        app.touch(Touch::Move(0, x, y - 300.0), &f, 5100);
        assert!(app.tick(5000 + LONG_PRESS_MS).is_empty());
        app.touch(Touch::Up(0), &f, 5900);
        assert_eq!((selected(&app), ed(&app).keys), (None, false));
        assert!(ed(&app).top() > 0);
        // With the motor switched off, the word is taken in silence.
        let mut app = reading(&f, "echo hello world\n");
        app.state.vibrate = false;
        assert!(hold_text(&mut app, &f, &i, 0, 0.5, 5000).is_empty());
        assert_eq!(selected(&app).as_deref(), Some("echo"));
    }

    #[test]
    fn a_handle_dragged_moves_its_end_and_scrolls_the_text_held_past_the_card() {
        let (f, i) = (fonts(), info());
        let mut app = reading(&f, &long());
        hold_text(&mut app, &f, &i, 2, 1.5, 1000);
        assert_eq!(ed(&app).selection(), Some(((2, 0), (2, 4))));
        let l = app.editor_layout();
        let (x, y) = spot(&mut app, &f, &i, Action::Edit(EditPart::Handle(true)));
        app.touch(Touch::Down(0, x, y), &f, 2000);
        assert_eq!(offered(&mut app, &f, &i), [], "a handle held, the choices stand aside");
        app.touch(Touch::Move(0, x + 3.0 * l.cell, y + 2.0 * l.pitch), &f, 2020);
        assert_eq!(ed(&app).selection(), Some(((2, 0), (4, 7))), "the end goes where the finger takes it");
        check_drawn(&mut app, &f, &i, 2030);
        assert!(app.tick(2500).is_empty());
        assert_eq!(selected(&app).map(|text| text.len()), Some(19 + 19 + 7), "and held within the card it stays");
        app.touch(Touch::Up(0), &f, 2600);
        assert_eq!(offered(&mut app, &f, &i), [EditAct::Cut, EditAct::Copy, EditAct::SelectAll], "let go, the choices come back");
        // The start does not go onto the end: it stops beside it.
        let (x, y) = spot(&mut app, &f, &i, Action::Edit(EditPart::Handle(false)));
        app.touch(Touch::Down(0, x, y), &f, 3000);
        app.touch(Touch::Move(0, x + 7.0 * l.cell, y + 2.0 * l.pitch), &f, 3020);
        app.touch(Touch::Up(0), &f, 3100);
        assert_eq!(ed(&app).selection(), Some(((2, 0), (4, 7))), "a place that would leave nothing selected is not taken");
        app.touch(Touch::Down(0, x, y), &f, 3200);
        app.touch(Touch::Move(0, x + 5.0 * l.cell, y + 2.0 * l.pitch), &f, 3220);
        app.touch(Touch::Up(0), &f, 3300);
        assert_eq!(ed(&app).selection(), Some(((4, 5), (4, 7))));
        // Held under the last row, the end takes a row more every so often.
        let (x, y) = spot(&mut app, &f, &i, Action::Edit(EditPart::Handle(true)));
        let under = l.y0 + l.rows as f32 * l.pitch + 4.0;
        assert!(under < H as f32, "the glass reaches under the last row");
        app.touch(Touch::Down(0, x, y), &f, 4000);
        app.touch(Touch::Move(0, x, under), &f, 4020);
        assert_eq!(app.deadline(4020), Some(4000 + HANDLE_SCROLL_MS));
        assert_eq!(ed(&app).top(), 0);
        app.tick(4000 + HANDLE_SCROLL_MS);
        app.tick(4000 + 2 * HANDLE_SCROLL_MS);
        app.tick(4000 + 3 * HANDLE_SCROLL_MS);
        assert_eq!(ed(&app).top(), 3, "the text scrolls under the finger");
        let (from, to) = ed(&app).selection().expect("it stays selected");
        assert_eq!(from, (4, 5));
        assert!((l.rows + 1..l.rows + 3).contains(&to.0), "and the end stays over the finger, on the last rows in view: line {}", to.0);
        check_drawn(&mut app, &f, &i, 4000 + 3 * HANDLE_SCROLL_MS);
        app.touch(Touch::Up(0), &f, 5000);
        assert!(app.tick(6000).is_empty());
        assert_eq!(ed(&app).top(), 3, "let go, it scrolls no further");
    }

    #[test]
    fn the_mark_at_the_cards_edge_is_dragged_through_a_long_file() {
        let (f, i) = (fonts(), info());
        let mut app = reading(&f, "short\n");
        assert!(!app.frame(&f, &i).hits.iter().any(|h| h.action == Action::Edit(EditPart::Thumb)), "a file all in view has no mark to drag");
        let mut app = reading(&f, &long());
        let l = app.editor_layout();
        let last = ed(&app).total() - ed(&app).view();
        let (x, y) = spot(&mut app, &f, &i, Action::Edit(EditPart::Thumb));
        app.touch(Touch::Down(0, x, y), &f, 1000);
        app.touch(Touch::Move(0, x, y + l.card.h / 2.0), &f, 1020);
        assert_eq!(app.state.held, [Action::Edit(EditPart::Thumb)], "the mark shows held");
        let half = ed(&app).top();
        assert!(half > last / 3 && half < last, "half way down the card is far into the file: {half} of {last}");
        check_drawn(&mut app, &f, &i, 1030);
        app.touch(Touch::Move(0, x, H as f32 - 1.0), &f, 1040);
        assert_eq!(ed(&app).top(), last, "at the bottom, the end of the file");
        app.touch(Touch::Move(0, x, 0.0), &f, 1060);
        assert_eq!(ed(&app).top(), 0, "and at the top its start");
        app.touch(Touch::Move(0, x, y + l.card.h / 2.0), &f, 1080);
        app.touch(Touch::Up(0), &f, 1100);
        assert_eq!((ed(&app).top(), ed(&app).cursor(), ed(&app).keys), (half, (0, 0), false), "let go, the view stays and no cursor is put down");
        assert_eq!(app.state.held, []);
        assert!(app.tick(3000).is_empty());
        assert_eq!(ed(&app).top(), half, "the view does not glide on");
    }

    #[test]
    fn the_round_button_lists_what_else_is_done_with_the_text() {
        let (f, i) = (fonts(), info());
        let mut app = reading(&f, "a\nb\n");
        assert!(tap(&mut app, &f, &i, act(EditAct::Menu)).is_empty());
        assert_eq!(listed(&mut app, &f, &i), [EditAct::Find, EditAct::Goto, EditAct::SelectAll].map(act));
        assert!(press(&mut app, Key::Back, 1000).is_empty());
        assert_eq!((app.screen(), listed(&mut app, &f, &i)), (Screen::Editor, Vec::new()), "back closes the list and leaves nothing");
        tap(&mut app, &f, &i, act(EditAct::Menu));
        tap_text(&mut app, &f, &i, 1, 0.5, 2000);
        assert_eq!((listed(&mut app, &f, &i), ed(&app).keys, ed(&app).cursor()), (Vec::new(), false, (0, 0)), "a finger elsewhere closes it and does nothing more");
        tap(&mut app, &f, &i, act(EditAct::Menu));
        tap_at(&mut app, &f, &i, act(EditAct::SelectAll), 3000);
        assert_eq!((selected(&app).as_deref(), listed(&mut app, &f, &i)), (Some("a\nb\n"), Vec::new()), "a choice taken closes it");
        assert_eq!(offered(&mut app, &f, &i), [EditAct::Cut, EditAct::Copy], "with all of it selected there is no more to select");
        check_drawn(&mut app, &f, &i, 3100);
        tap_at(&mut app, &f, &i, act(EditAct::Copy), 4000);
        tap_at(&mut app, &f, &i, act(EditAct::Menu), 5000);
        assert_eq!(listed(&mut app, &f, &i), [EditAct::Find, EditAct::Goto, EditAct::SelectAll, EditAct::Paste].map(act), "what was copied can be put in");
        tap_at(&mut app, &f, &i, act(EditAct::Paste), 6000);
        assert_eq!(ed(&app).text(), "a\nb\n", "over all of the text, the text itself");
        // What was copied is kept for the next file.
        tap_back(&mut app, &f, &i, 7000);
        tap(&mut app, &f, &i, Action::LeaveEditor { save: false });
        assert_eq!(app.screen(), Screen::Files);
        app.text_opened(&f, "/tmp/b.txt".into(), Ok(Some(b"x".to_vec())), 8000);
        tap_at(&mut app, &f, &i, act(EditAct::Menu), 9000);
        tap_at(&mut app, &f, &i, act(EditAct::Paste), 9100);
        assert_eq!(ed(&app).text(), "a\nb\nx");
    }

    #[test]
    fn the_bar_finds_each_match_and_replaces_one_or_all() {
        let (f, i) = (fonts(), info());
        let mut app = reading(&f, "one two\ntwo three\nTWO\n");
        let reading_rows = app.editor_layout().rows;
        tap(&mut app, &f, &i, act(EditAct::Menu));
        tap_at(&mut app, &f, &i, act(EditAct::Find), 1000);
        assert_eq!(ed(&app).under(), Under::Keys, "the bar stands over the keyboard");
        assert!(app.editor_layout().rows < reading_rows);
        assert!(app.frame(&f, &i).caret.is_some(), "the cursor is in the bar");
        assert!(!app.frame(&f, &i).hits.iter().any(|h| matches!(h.action, Action::Edit(EditPart::Key(_)))), "in place of the editor's keys");
        check_drawn(&mut app, &f, &i, 1100);
        type_text(&mut app, &f, &i, "two");
        assert_eq!(ed(&app).hits(), [(0, 4, 7), (1, 0, 3), (2, 0, 3)], "small letters find capitals too");
        assert_eq!((ed(&app).hit_selected(), ed(&app).changed()), (Some(0), false), "the first match is selected as it is typed");
        check_drawn(&mut app, &f, &i, 1200);
        tap_at(&mut app, &f, &i, Action::Type(Cap::Enter), 2000);
        assert_eq!(ed(&app).hit_selected(), Some(1), "Enter goes to the next");
        tap_at(&mut app, &f, &i, act(EditAct::Next), 2100);
        tap_at(&mut app, &f, &i, act(EditAct::Next), 2200);
        assert_eq!(ed(&app).hit_selected(), Some(0), "and round from the last to the first");
        tap_at(&mut app, &f, &i, act(EditAct::Prev), 2300);
        assert_eq!(ed(&app).hit_selected(), Some(2));
        tap_at(&mut app, &f, &i, act(EditAct::Next), 2400);
        tap_at(&mut app, &f, &i, act(EditAct::Into(editor::Field::With)), 3000);
        type_text(&mut app, &f, &i, "x");
        assert_eq!((ed(&app).hits().len(), ed(&app).text().as_str()), (3, "one two\ntwo three\nTWO\n"), "what to put in place is typed without looking again");
        tap_at(&mut app, &f, &i, Action::Type(Cap::Enter), 4000);
        assert_eq!((ed(&app).text().as_str(), ed(&app).hit_selected()), ("one x\ntwo three\nTWO\n", Some(0)), "Enter there replaces the match and goes on");
        check_drawn(&mut app, &f, &i, 4100);
        tap_at(&mut app, &f, &i, act(EditAct::ReplaceAll), 5000);
        assert_eq!((ed(&app).text().as_str(), toast(&app)), ("one x\nx three\nx\n", Some("已替换 2 处")));
        assert_eq!(ed(&app).hits(), []);
        app.toast = None;
        tap_at(&mut app, &f, &i, act(EditAct::ReplaceAll), 5500);
        assert_eq!(toast(&app), None, "with nothing found, nothing is said");
        tap_at(&mut app, &f, &i, act(EditAct::CloseBar), 6000);
        assert_eq!((ed(&app).bar.is_none(), ed(&app).keys), (true, true), "closed, the editor's keys stand there again");
        check_drawn(&mut app, &f, &i, 6100);
        tap_at(&mut app, &f, &i, key(EditKey::Undo), 7000);
        assert_eq!(ed(&app).text(), "one x\ntwo three\nTWO\n", "all that was replaced at once comes back at once");
        tap_at(&mut app, &f, &i, key(EditKey::Undo), 7100);
        assert_eq!((ed(&app).text().as_str(), ed(&app).changed()), ("one two\ntwo three\nTWO\n", false));
        tap_at(&mut app, &f, &i, key(EditKey::Redo), 7200);
        assert_eq!(ed(&app).text(), "one x\ntwo three\nTWO\n");
        // The key of the editor's rows opens the bar on the word selected.
        tap_text(&mut app, &f, &i, 1, 5.5, 8000);
        tap_text(&mut app, &f, &i, 1, 5.5, 8100);
        assert_eq!(selected(&app).as_deref(), Some("three"));
        tap_at(&mut app, &f, &i, key(EditKey::Find), 9000);
        assert_eq!((ed(&app).hits(), ed(&app).hit_selected()), ([(1, 4, 9)].as_slice(), Some(0)));
        // A tap on the text closes it and puts the cursor down.
        tap_text(&mut app, &f, &i, 0, 0.2, 10000);
        assert_eq!((ed(&app).bar.is_none(), ed(&app).cursor(), selected(&app)), (true, (0, 0), None));
    }

    #[test]
    fn a_line_is_gone_to_by_its_number() {
        let (f, i) = (fonts(), info());
        let mut app = reading(&f, &long());
        tap(&mut app, &f, &i, act(EditAct::Menu));
        tap_at(&mut app, &f, &i, act(EditAct::Goto), 1000);
        assert_eq!((ed(&app).under(), app.state.layer), (Under::Line, Layer::Digits), "the keyboard comes up on its digits under the bar");
        check_drawn(&mut app, &f, &i, 1100);
        tap_at(&mut app, &f, &i, Action::Type(Cap::Enter), 1200);
        assert!(ed(&app).bar.is_some(), "with no number typed the bar stays");
        type_text(&mut app, &f, &i, "150");
        check_drawn(&mut app, &f, &i, 1300);
        tap_at(&mut app, &f, &i, Action::Type(Cap::Enter), 2000);
        assert_eq!((ed(&app).at(), ed(&app).bar.is_none(), app.state.layer), ((149, 0), true, Layer::Letters), "Enter goes there and the letters come back");
        let (row, top, view) = (ed(&app).cursor().0, ed(&app).top(), ed(&app).view());
        assert!((top..top + view).contains(&row), "the line is in view: row {row} of {top} and {view} more");
        assert!(ed(&app).keys, "ready to be typed on");
        check_drawn(&mut app, &f, &i, 2100);
        tap_at(&mut app, &f, &i, act(EditAct::Menu), 3000);
        tap_at(&mut app, &f, &i, act(EditAct::Goto), 3100);
        type_text(&mut app, &f, &i, "999");
        tap_at(&mut app, &f, &i, act(EditAct::Go), 4000);
        assert_eq!(ed(&app).at(), (200, 0), "a number past the last line is the last line");
        tap_at(&mut app, &f, &i, act(EditAct::Menu), 5000);
        tap_at(&mut app, &f, &i, act(EditAct::Goto), 5100);
        tap_at(&mut app, &f, &i, act(EditAct::CloseBar), 5200);
        assert_eq!((ed(&app).bar.is_none(), app.state.layer, ed(&app).at()), (true, Layer::Letters, (200, 0)), "closed, nothing moves");
    }

    #[test]
    fn the_fields_of_the_bars_take_the_cursor_where_they_are_tapped() {
        let (f, i) = (fonts(), info());
        let mut app = reading(&f, "one two\ntwo three\nTWO\n");
        tap(&mut app, &f, &i, act(EditAct::Menu));
        tap_at(&mut app, &f, &i, act(EditAct::Find), 1000);
        type_text(&mut app, &f, &i, "to");
        assert_eq!(ed(&app).hits(), []);
        let fields = |app: &App| match &ed(app).bar {
            Some(EditBar::Find { query, with, field, .. }) => (query.clone(), with.clone(), *field),
            other => panic!("the bar that finds is open: {other:?}"),
        };
        // A letter put in between two typed is looked for at once.
        let (query, ..) = fields(&app);
        tap_place(&mut app, &f, &i, act(EditAct::Into(editor::Field::Query)), &query, 1, 2000);
        assert_eq!(fields(&app).0.caret(), 1);
        check_drawn(&mut app, &f, &i, 2100);
        type_text(&mut app, &f, &i, "w");
        assert_eq!((fields(&app).0.as_str(), ed(&app).hits()), ("two", [(0, 4, 7), (1, 0, 3), (2, 0, 3)].as_slice()));
        // The field that replaces takes the keyboard and the cursor by
        // one tap, and gives them back by another.
        tap_at(&mut app, &f, &i, act(EditAct::Into(editor::Field::With)), 3000);
        type_text(&mut app, &f, &i, "next");
        let (_, with, _) = fields(&app);
        tap_place(&mut app, &f, &i, act(EditAct::Into(editor::Field::With)), &with, 0, 3100);
        tap_at(&mut app, &f, &i, Action::Type(Cap::Backspace), 3200);
        type_text(&mut app, &f, &i, "a");
        assert_eq!((fields(&app).1.as_str(), fields(&app).2), ("anext", editor::Field::With));
        let (query, ..) = fields(&app);
        tap_place(&mut app, &f, &i, act(EditAct::Into(editor::Field::Query)), &query, 3, 4000);
        tap_at(&mut app, &f, &i, Action::Type(Cap::Backspace), 4100);
        assert_eq!((fields(&app).0.as_str(), fields(&app).0.caret(), fields(&app).2), ("tw", 2, editor::Field::Query));
        check_drawn(&mut app, &f, &i, 4200);
        tap_at(&mut app, &f, &i, act(EditAct::CloseBar), 5000);
        // The number of a line is typed into the one field of its bar.
        tap_at(&mut app, &f, &i, act(EditAct::Menu), 6000);
        tap_at(&mut app, &f, &i, act(EditAct::Goto), 6100);
        type_text(&mut app, &f, &i, "13");
        let number = |app: &App| match &ed(app).bar {
            Some(EditBar::Goto { line }) => line.clone(),
            other => panic!("the bar that goes to a line is open: {other:?}"),
        };
        let line = number(&app);
        tap_place(&mut app, &f, &i, Action::Caret, &line, 1, 7000);
        assert_eq!(number(&app).caret(), 1);
        check_drawn(&mut app, &f, &i, 7100);
        tap_at(&mut app, &f, &i, Action::Type(Cap::Backspace), 7200);
        type_text(&mut app, &f, &i, "2");
        assert_eq!(number(&app), "23");
        tap_at(&mut app, &f, &i, Action::Type(Cap::Enter), 8000);
        assert_eq!(ed(&app).at(), (3, 0), "a number past the last line is the last line");
    }

    #[test]
    fn back_closes_what_is_open_over_the_text_one_thing_at_a_time() {
        let (f, i) = (fonts(), info());
        let mut app = reading(&f, "a\n");
        tap_text(&mut app, &f, &i, 0, 0.0, 1000);
        tap_at(&mut app, &f, &i, key(EditKey::Find), 2000);
        tap_at(&mut app, &f, &i, act(EditAct::Menu), 3000);
        let open = |app: &App| (app.screen(), ed(app).menu, ed(app).bar.is_some(), ed(app).keys);
        assert_eq!(open(&app), (Screen::Editor, true, true, true));
        press(&mut app, Key::Back, 4000);
        assert_eq!(open(&app), (Screen::Editor, false, true, true), "the list first");
        press(&mut app, Key::Back, 5000);
        assert_eq!(open(&app), (Screen::Editor, false, false, true), "then the bar");
        press(&mut app, Key::Back, 6000);
        assert_eq!(open(&app), (Screen::Editor, false, false, false), "then the keyboard");
        check_drawn(&mut app, &f, &i, 6100);
        press(&mut app, Key::Back, 7000);
        assert_eq!((app.screen(), &app.state.editor), (Screen::Files, &None), "and then a file not changed is left");
    }

    #[test]
    fn the_key_that_puts_the_keyboard_away_gives_the_text_the_page() {
        let (f, i) = (fonts(), info());
        let mut app = reading(&f, &long());
        let reading_rows = app.editor_layout().rows;
        tap_text(&mut app, &f, &i, 30, 2.2, 1000);
        assert_eq!(ed(&app).cursor(), (30, 2));
        let (top, view) = (ed(&app).top(), ed(&app).view());
        assert!((top..top + view).contains(&30), "the text scrolls to keep the cursor over the keyboard: {top} and {view} more");
        tap_at(&mut app, &f, &i, key(EditKey::HideKeys), 2000);
        assert_eq!((ed(&app).keys, ed(&app).view(), ed(&app).cursor()), (false, reading_rows, (30, 2)));
        check_drawn(&mut app, &f, &i, 2100);
    }

    #[test]
    fn a_file_is_named_made_and_opened_to_be_written() {
        let (f, i) = (fonts(), info());
        let mut app = in_sdcard(&f, &i);
        tap(&mut app, &f, &i, Action::OpenFolderMenu);
        assert!(tap(&mut app, &f, &i, Action::NewFile).is_empty());
        assert_eq!((app.screen(), app.state.new_name.as_str(), app.state.folder_menu), (Screen::NewFile, "", false));
        assert_eq!(&*app.frame(&f, &i).title, "新建文件");
        for (name, why) in [("", "请输入名称"), ("..", "名称不能为\".\"或\"..\""), ("a/b", "名称不能包含\"/\""), ("DCIM", "该文件夹中已有\"DCIM\"")] {
            app.state.new_name = name.into();
            app.toast = None;
            app.refresh();
            assert!(tap(&mut app, &f, &i, Action::Type(Cap::Enter)).is_empty(), "{name:?} makes nothing");
            assert_eq!((app.screen(), toast(&app)), (Screen::NewFile, Some(why)), "{name:?}");
        }
        app.state.new_name = "run.sh".into();
        app.refresh();
        let make = Effect::MakeFile { into: "/sdcard".into(), name: "run.sh".into() };
        assert_eq!(tap(&mut app, &f, &i, Action::Type(Cap::Enter)), vec![make]);
        assert_eq!(app.screen(), Screen::NewFile, "the page stays until it hears how that went");
        for (refused, why) in [
            (FolderRefused::Taken, "该文件夹中已有\"run.sh\""),
            (FolderRefused::ReadOnly, "此位置为只读，无法新建文件"),
            (FolderRefused::Failed("make /sdcard/run.sh: No space left on device (os error 28)".into()), "新建文件失败：make /sdcard/run.sh: No space left on device (os error 28)"),
        ] {
            app.toast = None;
            app.file_made(&f, Err(refused), 0);
            assert_eq!((app.screen(), toast(&app), &app.state.editor), (Screen::NewFile, Some(why), &None), "the name can be typed again");
        }
        app.toast = None;
        app.set_files("/sdcard".into(), Ok(vec![entry("DCIM", folder(2)), entry("a.zip", FileKind::File), entry("run.sh", FileKind::File)]), LISTED);
        app.file_made(&f, Ok("run.sh".into()), 1000);
        assert_eq!((app.screen(), toast(&app)), (Screen::Editor, None));
        assert_eq!((ed(&app).path.as_str(), ed(&app).text().as_str(), ed(&app).keys, ed(&app).changed()), ("/sdcard/run.sh", "", true, false));
        assert!(app.frame(&f, &i).hits.iter().any(|h| h.action == Action::Type(Cap::Enter)), "the keyboard is up to write it");
        check_drawn(&mut app, &f, &i, 2000);
        type_text(&mut app, &f, &i, "ls");
        tap(&mut app, &f, &i, Action::Type(Cap::Enter));
        let saving = vec![Effect::SaveText { path: "/sdcard/run.sh".into(), bytes: b"ls\n".to_vec() }];
        assert_eq!(tap(&mut app, &f, &i, Action::SaveText), saving);
        app.text_saved(Ok(()), 3000);
        press(&mut app, Key::Back, 4000);
        press(&mut app, Key::Back, 5000);
        assert_eq!(app.screen(), Screen::Files, "the page it was named on is gone");
    }
}
