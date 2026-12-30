//! The text editor as fingers and the keyboard work it: typing into the
//! text or into the bar open over the keyboard, the editor's own keys,
//! taps and holds on the text, the handles of the selection, and the mark
//! that scrolls the text.

use super::*;
use crate::editor::Bar as EditBar;

/// What the keyboard's part of the editor page is drawn from: what stands
/// under the card, the keyboard's layer, and what its Enter key does.
type KeyboardLook = (Under, Layer, Option<EnterDoes>);

/// What a finger holding a part of the editor's or the terminal's text
/// moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Grasp {
    /// The end of the selection whose handle it is on.
    End,
    /// The cursor, by its handle or from where the finger held the text.
    Cursor,
    /// What is selected on from the word or the line it held.
    Taken,
}

/// How the text scrolls under what a finger holds past the edge of the
/// card: how many rows down it and columns across it at a time, a part of
/// one counted in, and how long after that again.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Pull {
    pub(super) rows: f32,
    pub(super) cols: f32,
    pub(super) every: u64,
}

/// What can be chosen of a text on the page of its details.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextChoice {
    /// The encoding it is read in, and the one it is saved in.
    ReadAs,
    SaveAs,
    /// What its lines end with.
    Ending,
    /// What its lines are indented by.
    Indent,
}

impl TextChoice {
    /// What a line can be indented by, in the order listed.
    pub const INDENTS: [editor::Indent; 4] = [editor::Indent::Tab, editor::Indent::Spaces(2), editor::Indent::Spaces(4), editor::Indent::Spaces(8)];
}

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
        editor::layout(&self.theme(), self.text_em, self.state.edit_text, self.ed().under())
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
        if matches!(self.ed_mut().close_bar(), Some(EditBar::Goto { .. })) {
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

    /// Cut or copy what is selected, or put in what was cut or copied last.
    fn clip(&mut self, act: EditAct) {
        let ed = self.state.editor.as_mut().expect("the editor page shows a file");
        let taken = match act {
            EditAct::Cut => ed.cut(),
            EditAct::Copy => ed.selected(),
            _ => {
                if let Some(text) = &self.state.text_clip {
                    ed.paste(text);
                }
                None
            }
        };
        ed.bubble = false;
        if taken.is_some() {
            self.state.text_clip = taken;
        }
    }

    /// Open the bar that goes to a line, whose number the keyboard's digits
    /// type.
    fn open_goto(&mut self) {
        self.ed_mut().open_goto();
        self.state.layer = Layer::Digits;
    }

    /// Set the editor's type to `size` dp, or as near as it goes; the line
    /// at the top of the card stays there.
    pub(super) fn set_edit_text(&mut self, size: u8) {
        let size = size.clamp(*editor::TEXT_DP.start(), *editor::TEXT_DP.end());
        if size != self.state.edit_text {
            self.state.edit_text = size;
            self.fit_editor();
            self.refresh_text();
        }
    }

    /// A key of the editor's rows was tapped. What it says, if it could not
    /// do what it is for.
    fn edit_key(&mut self, key: EditKey) -> Option<&'static str> {
        let l = self.state.lang;
        let ed = self.state.editor.as_mut().expect("the editor page shows a file");
        ed.bubble = false;
        let done = match key {
            EditKey::Undo => {
                ed.undo();
                true
            }
            EditKey::Redo => {
                ed.redo();
                true
            }
            EditKey::Bracket => ed.to_bracket(),
            EditKey::Within => ed.select_within(),
            _ => {
                match key {
                    EditKey::Undo | EditKey::Redo | EditKey::Bracket | EditKey::Within => unreachable!("matched above"),
                    EditKey::Select => ed.set_extending(!ed.extending()),
                    EditKey::Cut => self.clip(EditAct::Cut),
                    EditKey::Copy => self.clip(EditAct::Copy),
                    EditKey::Paste => self.clip(EditAct::Paste),
                    EditKey::Top => ed.to_top(),
                    EditKey::Bottom => ed.to_bottom(),
                    EditKey::PageUp => ed.page_up(),
                    EditKey::PageDown => ed.page_down(),
                    EditKey::HideKeys => ed.keys = false,
                    EditKey::Tab => ed.tab(),
                    EditKey::Home => ed.home(),
                    EditKey::End => ed.end(),
                    EditKey::Left => ed.left(),
                    EditKey::Up => ed.up(),
                    EditKey::Down => ed.down(),
                    EditKey::Right => ed.right(),
                    EditKey::Delete => ed.delete(),
                    EditKey::Put(ch) => ed.insert(ch),
                    EditKey::DeleteLine => ed.delete_lines(),
                    EditKey::Duplicate => ed.duplicate(),
                    EditKey::RaiseLine => {
                        ed.raise_lines();
                    }
                    EditKey::LowerLine => {
                        ed.lower_lines();
                    }
                    EditKey::Comment => ed.comment_lines(),
                    EditKey::Outdent => ed.outdent_lines(),
                    EditKey::Indent => ed.indent_lines(),
                    EditKey::PickLine => ed.pick_lines(),
                    EditKey::Goto => self.open_goto(),
                    EditKey::SelectAll => ed.select_all(),
                }
                true
            }
        };
        (!done).then(|| l.pick(texts::editor::NO_BRACKET))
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
            EditPart::Key(key) => said = self.edit_key(key).map(str::to_string),
            EditPart::Do(act) => match act {
                EditAct::Cut | EditAct::Copy | EditAct::Paste => self.clip(act),
                EditAct::SelectAll => ed.select_all(),
                EditAct::Menu => {
                    ed.menu = true;
                    ed.bubble = false;
                }
                // Its button closes the bar again.
                EditAct::Find if matches!(ed.bar, Some(EditBar::Find { .. })) => self.close_bar(),
                EditAct::Find => {
                    self.close_bar();
                    self.ed_mut().open_find();
                }
                EditAct::Goto => self.open_goto(),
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
                EditAct::Rule(rule) => ed.turn_rule(rule),
                EditAct::Wrap => {
                    self.state.edit_wrap = !self.state.edit_wrap;
                    ed.set_wrap(self.state.edit_wrap);
                }
                EditAct::Larger => self.set_edit_text(self.state.edit_text + TEXT_STEP_DP),
                EditAct::Smaller => self.set_edit_text(self.state.edit_text.saturating_sub(TEXT_STEP_DP)),
                EditAct::Details => return self.open(Screen::TextDetails),
                EditAct::Into(into) => ed.type_into(into),
            },
            // The handles and the mark are dragged; a tap does nothing.
            EditPart::Handle(_) | EditPart::Grip | EditPart::Thumb => {}
        }
        self.redraw_editor(before);
        if let Some(said) = said {
            self.say(&said, now);
        }
    }

    /// The page of the editor's keys after the one that shows comes in its
    /// place, or the one before it, as a finger swipes along them.
    pub(super) fn turn_keys(&mut self, on: bool) -> Vec<Effect> {
        let ed = self.ed_mut();
        let page = if on { (ed.page + 1).min(editor::PAGES.len() - 1) } else { ed.page.saturating_sub(1) };
        if page == ed.page {
            return Vec::new();
        }
        ed.page = page;
        self.refresh_text();
        self.touch_feedback(HapticScene::Key, false).into_iter().collect()
    }

    /// Whether a swipe at page height `y` goes along the editor's keys.
    pub(super) fn on_edit_keys(&self, y: f32) -> bool {
        self.screen() == Screen::Editor && self.ed().under() == Under::Keys && self.editor_layout().on_keys(&self.theme(), y)
    }

    /// The row and column of the text under page point `x`, `y` of the
    /// card: the first row in view for a point above the rows, the last for
    /// one below.
    fn text_at(&self, x: f32, y: f32) -> (usize, f32) {
        let (l, ed) = (self.editor_layout(), self.ed());
        (l.row_at(ed, y), l.col_at(ed, x))
    }

    /// A tap at `x`, `y` on the editor's card puts the cursor between the
    /// characters nearest it, with its handle under it, and brings the
    /// keyboard up; a second tap there soon after selects the word the
    /// first was on. While the keys that move the cursor select, a tap
    /// selects up to there; and one on a line's number selects the line.
    pub(super) fn text_tapped(&mut self, x: f32, y: f32, now: u64) {
        let l = self.editor_layout();
        if !l.card.contains(x, y) {
            return;
        }
        let before = self.keyboard_look();
        let near = self.theme().m.dp(DOUBLE_TAP_DP);
        let again = self.last_tap.take().filter(|&(at, tx, ty, ..)| now <= at + DOUBLE_TAP_MS && (x - tx).abs() <= near && (y - ty).abs() <= near);
        let (row, col) = self.text_at(x, y);
        let on_number = l.on_numbers(self.ed(), x);
        self.close_bar();
        let ed = self.ed_mut();
        if on_number {
            ed.select_line(row, false);
        } else if ed.extending() {
            ed.reach(row, col);
        } else {
            match again {
                // The text may have moved under the finger as the keyboard
                // came up: the word is the one first tapped.
                Some((.., row, col)) => {
                    ed.select_word(row, col);
                }
                None => {
                    ed.place(row, col);
                    ed.grip = true;
                }
            }
            ed.keys = true;
            self.last_tap = again.is_none().then_some((now, x, y, row, col));
        }
        self.redraw_editor(before);
    }

    /// The editor's text held at `x`, `y`: the word there is selected, with
    /// what can be done with it offered beside it, and the motor taps. The
    /// finger then takes on what it slides over; where it is on no word, it
    /// slides the cursor along. A line's number held has the line selected,
    /// and with lines selected so already, those between, too.
    pub(super) fn held_text(&mut self, x: f32, y: f32, now: u64) -> Vec<Effect> {
        let l = self.editor_layout();
        if !l.card.contains(x, y) {
            return Vec::new();
        }
        let before = self.keyboard_look();
        let (row, col) = self.text_at(x, y);
        let on_number = l.on_numbers(self.ed(), x);
        self.close_bar();
        let ed = self.ed_mut();
        let what = if on_number {
            ed.select_line(row, true);
            Grasp::Taken
        } else if ed.select_word(row, col) {
            Grasp::Taken
        } else {
            Grasp::Cursor
        };
        self.last_tap = None;
        self.redraw_editor(before);
        self.drag = Drag::Handle { what, off: (0.0, 0.0), from: (x, y), at: (x, y), moved: false, next: now };
        self.touch_feedback(HapticScene::LongPress, true).into_iter().collect()
    }

    /// A finger came down at `x`, `y` on the handle of the selection's end
    /// or of its start, or of the cursor: it holds that, which follows it.
    pub(super) fn grab_handle(&mut self, part: EditPart, x: f32, y: f32, now: u64) -> Drag {
        let before = self.keyboard_look();
        let l = self.editor_layout();
        let ed = self.ed_mut();
        let (what, (row, col)) = match part {
            EditPart::Handle(end) => {
                let (from, to) = ed.selection_spots().expect("a handle shows at an end of a selection");
                ed.grab(end);
                (Grasp::End, if end { to } else { from })
            }
            _ => (Grasp::Cursor, ed.cursor()),
        };
        // The finger keeps as far from the middle of the row's end as it
        // came down, so the end does not jump under it.
        let row = row as isize - ed.top() as isize;
        let held = (l.text_x(ed) + col as f32 * l.cell, l.row_y(ed, row) + l.pitch / 2.0);
        self.redraw_editor(before);
        Drag::Handle { what, off: (x - held.0, y - held.1), from: (x, y), at: (x, y), moved: what == Grasp::End, next: now }
    }

    /// The finger holding an end of the selection, the cursor or what it
    /// took of the text is at `at`: the end goes to the text under where
    /// the finger holds it, the cursor does, or what is up to there is
    /// taken, too.
    pub(super) fn move_handle(&mut self, what: Grasp, off: (f32, f32), at: (f32, f32)) {
        if self.screen() == Screen::Terminal {
            return self.move_term_handle(off, at);
        }
        let (row, col) = self.text_at(at.0 - off.0, at.1 - off.1);
        let ed = self.ed_mut();
        match what {
            Grasp::End => ed.extend_to(row, col),
            Grasp::Cursor => ed.slide_to(row, col),
            Grasp::Taken => ed.spread_to(row, col),
        }
        self.edits += 1;
        self.refresh_text();
    }

    /// How the text scrolls under what a finger at `at` holds `off` from
    /// it: up while it is held above the card's first row, down while the
    /// finger, which holds a handle from under its row, is below the last
    /// row, and across while it is past an edge of text that does not wrap;
    /// the faster the further past.
    pub(super) fn handle_past(&self, off: (f32, f32), at: (f32, f32)) -> Option<Pull> {
        if self.screen() == Screen::Terminal {
            return self.term_handle_past(off, at).map(|rows| Pull { rows: rows as f32, cols: 0.0, every: HANDLE_SCROLL_MS });
        }
        let (m, l, ed) = (self.theme().m, self.editor_layout(), self.ed());
        let pace = |past: f32| if past > 0.0 { (0.12 + past / m.dp(80.0)).min(1.4) } else { 0.0 };
        let (x, y) = (at.0 - off.0, at.1 - off.1);
        let up = if ed.above() > 0.0 { pace(l.y0 - y) } else { 0.0 };
        let down = if ed.above() + (ed.view() as f64) < ed.total() as f64 { pace(at.1 - l.y0 - l.rows as f32 * l.pitch) } else { 0.0 };
        let edge = l.x0 + ed.gutter() as f32 * l.cell;
        let (back, on) = match ed.wraps() {
            true => (0.0, 0.0),
            false => (if ed.left_out() > 0.0 { pace(edge - x) } else { 0.0 }, pace(x - edge - ed.cols() as f32 * l.cell)),
        };
        let pull = Pull { rows: down - up, cols: (on - back) * 2.0, every: TEXT_SCROLL_MS };
        (pull.rows != 0.0 || pull.cols != 0.0).then_some(pull)
    }

    /// Scroll the text as `pull` has it under what a finger holds past the
    /// edge of the card, and take that along.
    pub(super) fn pull_handle(&mut self, pull: Pull, what: Grasp, off: (f32, f32), at: (f32, f32)) {
        if self.screen() == Screen::Terminal {
            self.term.as_mut().expect("a handle shows on a screen").scroll(-(pull.rows as isize));
        } else {
            let ed = self.ed_mut();
            let (down, across) = (ed.scroll_by(pull.rows), ed.scroll_across(pull.cols));
            if !down && !across {
                return;
            }
        }
        self.move_handle(what, off, at);
    }

    /// The finger let what it held go: what can be done with the selection
    /// is offered beside it again. The cursor's handle only tapped has what
    /// can be done at the cursor offered, or no longer.
    pub(super) fn drop_handle(&mut self, what: Grasp, moved: bool) {
        if self.screen() == Screen::Terminal {
            self.term.as_mut().expect("a handle shows on a screen").bubble = true;
            return self.refresh_rows(0, self.h);
        }
        let ed = self.ed_mut();
        match (what, moved) {
            (Grasp::Taken, false) => {}
            (Grasp::Cursor, false) if ed.keys => ed.bubble = !ed.bubble,
            (Grasp::Cursor, _) => {}
            (Grasp::End | Grasp::Taken, _) => ed.let_go(),
        }
        self.edits += 1;
        self.refresh_text();
    }

    /// Scroll the editor's text with a finger that went by `by` pixels: down
    /// or up, or across where it is `across` that it scrolls. What is
    /// offered beside the selection is away until the text rests. Whether
    /// the text moved.
    pub(super) fn pan_text(&mut self, by: f32, across: bool) -> bool {
        let l = self.editor_layout();
        let ed = self.ed_mut();
        let was = ed.bubble;
        let moved = if across { ed.scroll_across(-by / l.cell) } else { ed.scroll_by(-by / l.pitch) };
        ed.bubble = false;
        self.unbubbled |= was;
        if moved || was {
            self.refresh_text();
        }
        moved
    }

    /// The text scrolled rests: what can be done with the selection is
    /// offered beside it again, if it was before.
    pub(super) fn text_rests(&mut self) {
        let was = std::mem::take(&mut self.unbubbled);
        if self.screen() == Screen::Editor && was && self.ed().selection().is_some() {
            self.ed_mut().bubble = true;
            self.refresh_text();
        }
    }

    /// Put the file the editor shows away, keeping where in it the cursor
    /// and the view were for when it is next opened.
    pub(super) fn put_text_away(&mut self) {
        self.state.text_choice = None;
        let Some(ed) = self.state.editor.take() else { return };
        let stood = ed.stands();
        self.stood.retain(|(path, _)| *path != ed.path);
        if self.stood.len() == STOOD {
            self.stood.remove(0);
        }
        self.stood.push((ed.path, stood));
    }

    /// Open the list of what `of` can be on the page of the text's details.
    pub(super) fn choose_text(&mut self, of: TextChoice) {
        self.state.text_choice = Some(of);
        // The page draws the row held down while its list is open.
        self.row_press = None;
        self.row_art = None;
        self.refresh();
    }

    /// The `n`th choice of the list open on the page of the text's details
    /// was tapped. An encoding the text cannot be read or saved in is not
    /// taken, and why is said.
    pub(super) fn pick_text(&mut self, n: usize, now: u64) {
        let l = self.state.lang;
        let Some(of) = self.state.text_choice.take() else { return };
        let ed = self.state.editor.as_mut().expect("the page is of the file the editor shows");
        let format = ed.format();
        let mut said = None;
        match of {
            TextChoice::ReadAs => {
                let encoding = editor::Encoding::ALL[n];
                if encoding != format.encoding {
                    if !ed.read_as(encoding) {
                        said = Some(texts::editor::not_read_as(l, encoding.name()));
                    } else if ed.strays() {
                        said = Some(texts::toast::stray_bytes(l, encoding.name()));
                    }
                }
            }
            TextChoice::SaveAs => {
                let encoding = editor::Encoding::ALL[n];
                ed.set_format(editor::Format { encoding, ..format });
                if let Err((_, ch)) = ed.bytes() {
                    ed.set_format(format);
                    said = Some(texts::editor::not_in_encoding(l, encoding.name(), ch));
                }
            }
            TextChoice::Ending => ed.set_format(editor::Format { crlf: n == 1, ..format }),
            TextChoice::Indent => ed.set_indent(TextChoice::INDENTS[n]),
        }
        self.edits += 1;
        self.refresh();
        if let Some(said) = said {
            self.say(&said, now);
        }
    }

    /// How far below the top of the mark that shows where the view stands
    /// page height `y` is, for a finger to drag the mark from there.
    pub(super) fn thumb_grab(&self, y: f32) -> f32 {
        let t = self.theme();
        let thumb = match self.term.as_ref().filter(|_| self.screen() == Screen::Terminal) {
            Some(term) => self.term_layout().thumb(&t, term),
            None => self.editor_layout().thumb(&t, self.ed()),
        };
        let thumb = thumb.expect("the mark is dragged while it shows");
        (y - thumb.y).clamp(0.0, thumb.h)
    }

    /// The finger dragging that mark, holding it `grab` below its top, is
    /// at page height `y`: the view goes where the mark is dragged to.
    pub(super) fn drag_thumb(&mut self, grab: f32, y: f32) {
        let t = self.theme();
        if self.screen() == Screen::Terminal {
            let l = self.term_layout();
            let term = self.term.as_mut().expect("the mark shows on a screen");
            let above = l.scrolled_to(&t, term, y - grab);
            term.scroll_to(above);
            return self.refresh_rows(0, self.h);
        }
        let l = self.editor_layout();
        let above = l.scrolled_to(&t, self.ed(), y - grab);
        self.ed_mut().stand_at(above);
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

    /// Grasp the text at column `col` of row `row` of the view from `now`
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
        assert!(answers(&mut app, &f, &i, Action::SaveText), "cut, there is something to save");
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
        assert!(app.deadline(4020).is_some_and(|due| due <= 4020 + TEXT_SCROLL_MS));
        assert_eq!(ed(&app).above(), 0.0);
        app.tick(4020 + TEXT_SCROLL_MS);
        let step = ed(&app).above();
        assert!(step > 0.0 && step < 0.5, "a part of a row at a time: {step}");
        for k in 2..=24 {
            app.tick(4020 + k * TEXT_SCROLL_MS);
        }
        let near = ed(&app).above();
        assert!((near - step * 24.0).abs() < 0.01, "the text scrolls under the finger, {step} at a time to {near}");
        let last = ed(&app).top() + l.rows - 1;
        let (from, to) = ed(&app).selection().expect("it stays selected");
        assert_eq!(from, (4, 5));
        assert!((last - 1..=last + 1).contains(&to.0), "and the end stays over the finger, on the last rows in view: line {}", to.0);
        check_drawn(&mut app, &f, &i, 4020 + 24 * TEXT_SCROLL_MS);
        // The further under, the faster.
        app.touch(Touch::Move(0, x, H as f32 - 1.0), &f, 5000);
        let from = ed(&app).above();
        app.tick(5000 + TEXT_SCROLL_MS);
        assert!(ed(&app).above() - from > step * 1.2, "{} against {step}", ed(&app).above() - from);
        app.touch(Touch::Up(0), &f, 5100);
        let left = ed(&app).above();
        assert!(app.tick(6000).is_empty());
        assert_eq!(ed(&app).above(), left, "let go, it scrolls no further");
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
        let look = [EditAct::Wrap, EditAct::Larger, EditAct::Smaller, EditAct::Details];
        let list = |of: &[EditAct]| of.iter().chain(&look).map(|&choice| act(choice)).collect::<Vec<Action>>();
        assert_eq!(listed(&mut app, &f, &i), list(&[EditAct::Goto, EditAct::SelectAll]));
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
        assert_eq!(listed(&mut app, &f, &i), list(&[EditAct::Goto, EditAct::SelectAll, EditAct::Paste]), "what was copied can be put in");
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
        tap_at(&mut app, &f, &i, act(EditAct::Find), 1000);
        assert_eq!(ed(&app).under(), Under::Find, "the bar stands over the keyboard");
        assert!(app.editor_layout().rows < reading_rows);
        assert!(app.frame(&f, &i).caret.is_some(), "the cursor is in the bar");
        assert!(!app.frame(&f, &i).hits.iter().any(|h| matches!(h.action, Action::Edit(EditPart::Key(_)))), "in place of the editor's keys");
        check_drawn(&mut app, &f, &i, 1100);
        type_text(&mut app, &f, &i, "two");
        assert_eq!(ed(&app).hits(), [((0, 4), (0, 7)), ((1, 0), (1, 3)), ((2, 0), (2, 3))], "small letters find capitals too");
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
        // Its button opens the bar on the word selected.
        tap_text(&mut app, &f, &i, 1, 5.5, 8000);
        tap_text(&mut app, &f, &i, 1, 5.5, 8100);
        assert_eq!(selected(&app).as_deref(), Some("three"));
        tap_at(&mut app, &f, &i, act(EditAct::Find), 9000);
        assert_eq!((ed(&app).hits(), ed(&app).hit_selected()), ([((1, 4), (1, 9))].as_slice(), Some(0)));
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
        assert_eq!((fields(&app).0.as_str(), ed(&app).hits()), ("two", [((0, 4), (0, 7)), ((1, 0), (1, 3)), ((2, 0), (2, 3))].as_slice()));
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

    /// Where a finger takes hold of the cursor's handle, if it shows.
    fn grip(app: &mut App, f: &Fonts, i: &DeviceInfo) -> Option<(f32, f32)> {
        app.frame(f, i).hits.iter().find(|h| h.action == Action::Edit(EditPart::Grip)).map(|h| h.rect.centre())
    }

    /// The keys of the editor's rows as they show.
    fn keys(app: &mut App, f: &Fonts, i: &DeviceInfo) -> Vec<EditKey> {
        let key = |h: &Hit| if let Action::Edit(EditPart::Key(key)) = h.action { Some(key) } else { None };
        app.frame(f, i).hits.iter().filter_map(key).collect()
    }

    #[test]
    fn the_cursor_is_moved_by_its_handle_and_a_tap_of_it_offers_what_can_be_done() {
        let (f, i) = (fonts(), info());
        let mut app = reading(&f, &long());
        assert_eq!(grip(&mut app, &f, &i), None, "a text to be read has no cursor to move");
        tap_text(&mut app, &f, &i, 2, 4.0, 1000);
        let (x, y) = grip(&mut app, &f, &i).expect("the cursor tapped down has its handle");
        check_drawn(&mut app, &f, &i, 1100);
        let l = app.editor_layout();
        app.touch(Touch::Down(0, x, y), &f, 2000);
        app.touch(Touch::Move(0, x + 3.0 * l.cell, y + 2.0 * l.pitch), &f, 2020);
        assert_eq!((ed(&app).cursor(), selected(&app)), ((4, 7), None), "it goes with the finger");
        check_drawn(&mut app, &f, &i, 2030);
        app.touch(Touch::Up(0), &f, 2100);
        assert_eq!((ed(&app).bubble, grip(&mut app, &f, &i).is_some()), (false, true));
        // Only touched, it has what can be done there offered, and away.
        app.state.text_clip = Some("x".into());
        let (x, y) = grip(&mut app, &f, &i).unwrap();
        app.touch(Touch::Down(0, x, y), &f, 3000);
        app.touch(Touch::Move(0, x + 2.0, y), &f, 3010);
        app.touch(Touch::Up(0), &f, 3050);
        assert_eq!((ed(&app).cursor(), offered(&mut app, &f, &i)), ((4, 7), vec![EditAct::Paste, EditAct::SelectAll]));
        check_drawn(&mut app, &f, &i, 3100);
        let (x, y) = grip(&mut app, &f, &i).unwrap();
        app.touch(Touch::Down(0, x, y), &f, 4000);
        app.touch(Touch::Up(0), &f, 4050);
        assert_eq!(offered(&mut app, &f, &i), []);
        type_text(&mut app, &f, &i, "a");
        assert_eq!(grip(&mut app, &f, &i), None, "typing puts it away");
        check_drawn(&mut app, &f, &i, 5000);
    }

    #[test]
    fn a_finger_that_held_the_text_selects_on_as_it_slides() {
        let (f, i) = (fonts(), info());
        let mut app = reading(&f, "one two three\n\nfour five six\n");
        app.frame(&f, &i);
        let ((x, y), (x1, y1)) = (text_spot(&app, 0, 5.0), text_spot(&app, 2, 7.0));
        app.touch(Touch::Down(0, x, y), &f, 1000);
        app.tick(1000 + LONG_PRESS_MS);
        assert_eq!(selected(&app).as_deref(), Some("two"));
        app.touch(Touch::Move(0, x + 3.0, y), &f, 1500);
        assert_eq!(offered(&mut app, &f, &i), [EditAct::Cut, EditAct::Copy, EditAct::SelectAll], "a finger that wavers changes nothing");
        app.touch(Touch::Move(0, x1, y1), &f, 1600);
        assert_eq!(selected(&app).as_deref(), Some("two three\n\nfour fi"));
        assert_eq!(offered(&mut app, &f, &i), []);
        check_drawn(&mut app, &f, &i, 1610);
        app.touch(Touch::Up(0), &f, 1700);
        assert_eq!(offered(&mut app, &f, &i), [EditAct::Cut, EditAct::Copy, EditAct::SelectAll]);
        check_drawn(&mut app, &f, &i, 1710);
        // Held where no word is, the finger slides the cursor.
        tap_text(&mut app, &f, &i, 1, 0.0, 3000);
        let ((x, y), (x1, y1)) = (text_spot(&app, 1, 3.0), text_spot(&app, 2, 7.0));
        app.touch(Touch::Down(0, x, y), &f, 4000);
        app.tick(4000 + LONG_PRESS_MS);
        assert_eq!(ed(&app).cursor(), (1, 0));
        app.touch(Touch::Move(0, x1, y1), &f, 4600);
        app.touch(Touch::Up(0), &f, 4700);
        assert_eq!((ed(&app).cursor(), selected(&app)), ((2, 7), None));
    }

    #[test]
    fn a_lines_number_selects_the_line_and_one_held_selects_up_to_it() {
        let (f, i) = (fonts(), info());
        let mut app = reading(&f, &long());
        app.frame(&f, &i);
        let number = |app: &App, row: usize| (app.editor_layout().x0 + 2.0, text_spot(app, row, 0.0).1);
        let (x, y) = number(&app, 3);
        app.touch(Touch::Down(0, x, y), &f, 1000);
        app.touch(Touch::Up(0), &f, 1050);
        assert_eq!((selected(&app).as_deref(), ed(&app).keys), (Some("line 3 of the file"), false), "with the keyboard left as it is");
        check_drawn(&mut app, &f, &i, 1100);
        let (x, y) = number(&app, 6);
        app.touch(Touch::Down(0, x, y), &f, 2000);
        app.tick(2000 + LONG_PRESS_MS);
        assert_eq!(ed(&app).selection(), Some(((3, 0), (6, 18))));
        // The finger goes on by whole lines.
        let (x, y) = number(&app, 8);
        app.touch(Touch::Move(0, x, y), &f, 2600);
        app.touch(Touch::Up(0), &f, 2700);
        assert_eq!(ed(&app).selection(), Some(((3, 0), (8, 18))));
        check_drawn(&mut app, &f, &i, 2800);
    }

    #[test]
    fn a_swipe_along_the_editors_keys_shows_the_next_page_of_them() {
        let (f, i) = (fonts(), info());
        let mut app = reading(&f, "one\ntwo\n");
        tap_text(&mut app, &f, &i, 0, 1.0, 1000);
        let m = app.theme().m;
        for (page, rows) in editor::PAGES.iter().enumerate() {
            assert_eq!(keys(&mut app, &f, &i), rows.concat(), "page {page}");
            check_drawn(&mut app, &f, &i, 2000 + page as u64 * 100);
            // From on a key, which types nothing.
            let text = ed(&app).text();
            let (x, y) = spot(&mut app, &f, &i, key(rows[0][2]));
            app.touch(Touch::Down(0, x, y), &f, 2010 + page as u64 * 100);
            app.touch(Touch::Move(0, x - m.dp(12.0), y), &f, 2020 + page as u64 * 100);
            app.touch(Touch::Move(0, x - m.dp(40.0), y + 3.0), &f, 2030 + page as u64 * 100);
            app.touch(Touch::Up(0), &f, 2040 + page as u64 * 100);
            assert_eq!(ed(&app).text(), text);
        }
        assert_eq!(ed(&app).page, editor::PAGES.len() - 1, "the last page is where they end");
        // From between the keys, and back.
        let strip = app.editor_layout().strip;
        app.touch(Touch::Down(0, W as f32 / 2.0, strip + 2.0), &f, 5000);
        app.touch(Touch::Move(0, W as f32 / 2.0 + m.dp(30.0), strip + 2.0), &f, 5010);
        app.touch(Touch::Up(0), &f, 5020);
        assert_eq!(ed(&app).page, editor::PAGES.len() - 2);
        // From a key's side a finger is off the key before it has gone far
        // enough, and turns the page all the same, once.
        let side = app.frame(&f, &i).hits.iter().find(|h| h.action == key(EditKey::Comment)).expect("the key is there").rect;
        let (x, y) = (side.x + side.w - 2.0, side.y + side.h / 2.0);
        app.touch(Touch::Down(0, x, y), &f, 5500);
        for (at, gone) in [(5510, 14.0), (5520, 23.0), (5530, 45.0), (5540, 90.0), (5550, 140.0)] {
            app.touch(Touch::Move(0, x + m.dp(gone), y), &f, at);
        }
        app.touch(Touch::Up(0), &f, 5560);
        assert_eq!((ed(&app).page, ed(&app).text().as_str()), (editor::PAGES.len() - 3, "one\ntwo\n"));
        app.touch(Touch::Down(0, W as f32 / 2.0, strip + 2.0), &f, 5700);
        app.touch(Touch::Move(0, W as f32 / 2.0 - m.dp(30.0), strip + 2.0), &f, 5710);
        app.touch(Touch::Up(0), &f, 5720);
        // A key left up or down turns no page.
        let (x, y) = spot(&mut app, &f, &i, key(EditKey::Comment));
        app.touch(Touch::Down(0, x, y), &f, 6000);
        app.touch(Touch::Move(0, x, y + m.dp(60.0)), &f, 6010);
        app.touch(Touch::Up(0), &f, 6020);
        assert_eq!((ed(&app).page, ed(&app).text().as_str()), (editor::PAGES.len() - 2, "one\ntwo\n"));
    }

    #[test]
    fn the_pages_of_keys_type_marks_and_work_on_lines() {
        let (f, i) = (fonts(), info());
        let mut app = reading(&f, "b() {\n\tone\n}\n");
        tap_text(&mut app, &f, &i, 1, 5.0, 1000);
        app.state.editor.as_mut().unwrap().page = 1;
        app.refresh();
        tap_at(&mut app, &f, &i, key(EditKey::Put('|')), 2000);
        assert_eq!(ed(&app).text(), "b() {\n\to|ne\n}\n");
        app.state.editor.as_mut().unwrap().page = 2;
        app.refresh();
        for (n, (of, text)) in [
            (EditKey::Duplicate, "b() {\n\to|ne\n\to|ne\n}\n"),
            (EditKey::Outdent, "b() {\n\to|ne\no|ne\n}\n"),
            (EditKey::RaiseLine, "b() {\no|ne\n\to|ne\n}\n"),
            (EditKey::Indent, "b() {\n\to|ne\n\to|ne\n}\n"),
            (EditKey::LowerLine, "b() {\n\to|ne\n\to|ne\n}\n"),
            (EditKey::DeleteLine, "b() {\n\to|ne\n}\n"),
            (EditKey::PickLine, "b() {\n\to|ne\n}\n"),
        ]
        .into_iter()
        .enumerate()
        {
            tap_at(&mut app, &f, &i, key(of), 3000 + n as u64 * 100);
            assert_eq!(ed(&app).text(), text, "{of:?}");
            check_drawn(&mut app, &f, &i, 3050 + n as u64 * 100);
        }
        assert_eq!(selected(&app).as_deref(), Some("}"));
        app.state.editor.as_mut().unwrap().page = 3;
        app.refresh();
        tap_at(&mut app, &f, &i, key(EditKey::Bracket), 5000);
        assert_eq!(ed(&app).at(), (0, 4), "from the bracket that closes to the one it goes with");
        tap_text(&mut app, &f, &i, 1, 5.0, 5500);
        tap_at(&mut app, &f, &i, key(EditKey::Within), 6000);
        assert_eq!(selected(&app).as_deref(), Some("\n\to|ne\n"));
        tap_at(&mut app, &f, &i, key(EditKey::Top), 7000);
        assert_eq!(toast(&app), None);
        tap_at(&mut app, &f, &i, key(EditKey::Within), 7100);
        assert_eq!(toast(&app), Some("没有匹配的括号"));
        tap_at(&mut app, &f, &i, key(EditKey::Goto), 8000);
        assert_eq!((ed(&app).under(), app.state.layer), (Under::Line, Layer::Digits));
    }

    #[test]
    fn a_line_moved_goes_on_while_its_key_is_held() {
        let (f, i) = (fonts(), info());
        let mut app = reading(&f, &long());
        tap_text(&mut app, &f, &i, 1, 1.0, 1000);
        app.state.editor.as_mut().unwrap().page = 2;
        app.refresh();
        let (x, y) = spot(&mut app, &f, &i, key(EditKey::LowerLine));
        app.touch(Touch::Down(0, x, y), &f, 2000);
        for k in 0..3 {
            app.tick(2000 + REPEAT_DELAY_MS + k * REPEAT_MS);
        }
        app.touch(Touch::Up(0), &f, 2700);
        assert_eq!(ed(&app).at(), (4, 1));
        assert!(ed(&app).text().starts_with("line 0 of the file\nline 2 of the file\nline 3 of the file\nline 4 of the file\nline 1 of"));
    }

    #[test]
    fn the_key_that_selects_has_the_arrows_and_a_tap_select() {
        let (f, i) = (fonts(), info());
        let mut app = reading(&f, "one two three\n\n\n\n\nfour\n");
        tap_text(&mut app, &f, &i, 0, 4.0, 1000);
        let blank = grey_of(&mut app, &f, &i, EditKey::Select);
        tap_at(&mut app, &f, &i, key(EditKey::Select), 2000);
        assert_ne!(grey_of(&mut app, &f, &i, EditKey::Select), blank, "it shows lit");
        for k in 0..3 {
            tap_at(&mut app, &f, &i, key(EditKey::Right), 2100 + k * 100);
        }
        assert_eq!(selected(&app).as_deref(), Some("two"));
        check_drawn(&mut app, &f, &i, 2500);
        tap_text(&mut app, &f, &i, 5, 4.0, 3000);
        assert_eq!(selected(&app).as_deref(), Some("two three\n\n\n\n\nfour"), "up to where the finger taps");
        tap_at(&mut app, &f, &i, key(EditKey::Cut), 4000);
        assert_eq!((ed(&app).text().as_str(), app.state.text_clip.as_deref()), ("one \n", Some("two three\n\n\n\n\nfour")));
        assert!(!ed(&app).extending());
        tap_at(&mut app, &f, &i, key(EditKey::Paste), 5000);
        assert_eq!(ed(&app).text(), "one two three\n\n\n\n\nfour\n");
        check_drawn(&mut app, &f, &i, 5100);
    }

    /// How light the key `of` is, in its corner clear of what it shows.
    fn grey_of(app: &mut App, f: &Fonts, i: &DeviceInfo, of: EditKey) -> u8 {
        let rect = app.frame(f, i).hits.iter().find(|h| h.action == key(of)).expect("the key shows").rect;
        let mut c = Canvas::new(W, H);
        app.compose(&mut c, f, i, "12:00", 900);
        grey_at(&c, rect.x + rect.w * 0.12, rect.y + rect.h * 0.5)
    }

    #[test]
    fn lines_left_to_run_on_go_across_under_a_finger() {
        let (f, i) = (fonts(), info());
        let text = format!("{}\n{}", "0123456789".repeat(30), long());
        let mut app = reading(&f, &text);
        assert!(ed(&app).wraps());
        app.frame(&f, &i);
        let (x, y) = text_spot(&app, 4, 20.0);
        app.touch(Touch::Down(0, x, y), &f, 1000);
        app.touch(Touch::Move(0, x - 200.0, y), &f, 1010);
        app.touch(Touch::Up(0), &f, 1300);
        assert_eq!((ed(&app).left_out(), ed(&app).above(), ed(&app).keys), (0.0, 0.0, false), "lines that wrap go nowhere across, and no cursor is put down");
        tap(&mut app, &f, &i, act(EditAct::Menu));
        tap_at(&mut app, &f, &i, act(EditAct::Wrap), 2000);
        assert!(!ed(&app).wraps() && !app.state.edit_wrap);
        check_drawn(&mut app, &f, &i, 2100);
        app.touch(Touch::Down(0, x, y), &f, 3000);
        app.touch(Touch::Move(0, x - 200.0, y - 30.0), &f, 3010);
        app.touch(Touch::Move(0, x - 300.0, y - 80.0), &f, 3020);
        let left = ed(&app).left_out() * app.editor_layout().cell;
        assert!((left - 300.0).abs() < 30.0, "it goes with the finger: {left}");
        assert_eq!(ed(&app).above(), 0.0, "and that way alone");
        check_drawn(&mut app, &f, &i, 3030);
        app.touch(Touch::Up(0), &f, 3040);
        app.tick(3200);
        assert!(ed(&app).left_out() * app.editor_layout().cell > left + 20.0, "a flick glides on");
        app.tick(9000);
        check_drawn(&mut app, &f, &i, 9100);
        // The cursor going on past the edge takes the view along.
        tap_at(&mut app, &f, &i, act(EditAct::Find), 10100);
        type_text(&mut app, &f, &i, "file");
        assert!(ed(&app).left_out() < 20.0, "a match near the start of its line is in view");
        assert_eq!(selected(&app).as_deref(), Some("file"));
        check_drawn(&mut app, &f, &i, 11000);
        // The next file opens the same way.
        tap_at(&mut app, &f, &i, act(EditAct::CloseBar), 12000);
        app.text_opened(&f, "/tmp/b.txt".into(), Ok(Some(b"x".to_vec())), 13000);
        assert!(!ed(&app).wraps());
    }

    #[test]
    fn two_fingers_and_the_list_set_the_type_larger_and_smaller() {
        let (f, i) = (fonts(), info());
        let mut app = reading(&f, &long());
        app.frame(&f, &i);
        let (rows, size) = (app.editor_layout().rows, app.state.edit_text);
        let ((x, y), (_, y1)) = (text_spot(&app, 5, 5.0), text_spot(&app, 15, 5.0));
        app.touch(Touch::Down(0, x, y), &f, 1000);
        app.touch(Touch::Down(1, x, y1), &f, 1020);
        app.touch(Touch::Move(1, x, y + (y1 - y) * 1.5), &f, 1040);
        assert_eq!(app.state.edit_text, (f32::from(size) * 1.5).round() as u8);
        assert!(app.editor_layout().rows < rows);
        check_drawn(&mut app, &f, &i, 1050);
        app.touch(Touch::Up(1), &f, 1100);
        app.touch(Touch::Up(0), &f, 1120);
        assert_eq!((ed(&app).keys, selected(&app)), (false, None), "the fingers let go do nothing more");
        let large = app.state.edit_text;
        tap_at(&mut app, &f, &i, act(EditAct::Menu), 2000);
        tap_at(&mut app, &f, &i, act(EditAct::Smaller), 2100);
        assert_eq!(app.state.edit_text, large - TEXT_STEP_DP);
        for k in 0..20 {
            tap_at(&mut app, &f, &i, act(EditAct::Menu), 3000 + k * 100);
            tap_at(&mut app, &f, &i, act(EditAct::Larger), 3050 + k * 100);
        }
        assert_eq!(app.state.edit_text, *editor::TEXT_DP.end());
        check_drawn(&mut app, &f, &i, 6000);
    }

    #[test]
    fn the_text_goes_by_pixels_and_what_is_offered_comes_back_once_it_rests() {
        let (f, i) = (fonts(), info());
        let mut app = reading(&f, &long());
        hold_text(&mut app, &f, &i, 8, 1.5, 1000);
        let l = app.editor_layout();
        let (x, y) = text_spot(&app, 15, 8.0);
        app.touch(Touch::Down(0, x, y), &f, 3000);
        app.touch(Touch::Move(0, x, y - l.pitch), &f, 3010);
        app.touch(Touch::Move(0, x, y - l.pitch * 1.4), &f, 3100);
        assert!(ed(&app).part() > 0.0, "a row is scrolled out in part");
        assert_eq!(offered(&mut app, &f, &i), []);
        check_drawn(&mut app, &f, &i, 3110);
        app.touch(Touch::Up(0), &f, 3500);
        assert_eq!(offered(&mut app, &f, &i), [EditAct::Cut, EditAct::Copy, EditAct::SelectAll]);
        check_drawn(&mut app, &f, &i, 3510);
        // After a flick, it is back when the glide ends.
        let end = flick_text(&mut app, &f, 5000);
        assert_eq!(offered(&mut app, &f, &i), []);
        app.tick(end + 100);
        assert_eq!(offered(&mut app, &f, &i), []);
        app.tick(end + 20000);
        assert_eq!((app.glide.is_none(), offered(&mut app, &f, &i)), (true, vec![EditAct::Cut, EditAct::Copy, EditAct::SelectAll]));
        // A flick past the end of the text ends with it.
        for k in 0..4 {
            let end = flick_text(&mut app, &f, 40_000 + k * 20_000);
            for ms in (0..10_000).step_by(50) {
                app.tick(end + ms);
            }
        }
        assert_eq!((ed(&app).above(), app.glide.is_none()), ((ed(&app).total() - ed(&app).view()) as f64, true));
    }

    /// Flick the editor's text up from `start`; returns when the finger
    /// lifted.
    fn flick_text(app: &mut App, f: &Fonts, start: u64) -> u64 {
        let (x, y) = text_spot(app, 18, 8.0);
        app.touch(Touch::Down(0, x, y), f, start);
        for k in 1..=6 {
            app.touch(Touch::Move(0, x, y - 60.0 * k as f32), f, start + k * 8);
        }
        app.touch(Touch::Up(0), f, start + 50);
        start + 50
    }

    #[test]
    fn the_bar_turns_what_it_finds_by_on_and_off() {
        let (f, i) = (fonts(), info());
        let mut app = reading(&f, "adb=1\nadbd=2\nADB=3\nadb\n");
        tap_at(&mut app, &f, &i, act(EditAct::Find), 1000);
        type_text(&mut app, &f, &i, "adb");
        let rule = |rule| act(EditAct::Rule(rule));
        assert_eq!(ed(&app).hits().len(), 4);
        tap_at(&mut app, &f, &i, rule(editor::Rule::Case), 2000);
        assert_eq!(ed(&app).hits().len(), 3);
        check_drawn(&mut app, &f, &i, 2100);
        tap_at(&mut app, &f, &i, rule(editor::Rule::Word), 3000);
        assert_eq!(ed(&app).hits().len(), 2);
        tap_at(&mut app, &f, &i, rule(editor::Rule::Within), 3100);
        assert_eq!(ed(&app).hits().len(), 2, "with less than a line selected there is nothing to keep to");
        tap_at(&mut app, &f, &i, rule(editor::Rule::Regex), 4000);
        app.state.layer = Layer::Symbols;
        app.refresh();
        type_text(&mut app, &f, &i, "[");
        check_drawn(&mut app, &f, &i, 4100);
        tap_at(&mut app, &f, &i, act(EditAct::CloseBar), 5000);
        // Opened on lines selected, it keeps to them, by the same rules.
        app.state.editor.as_mut().unwrap().select_line(1, false);
        app.state.editor.as_mut().unwrap().select_line(2, true);
        app.refresh();
        tap_at(&mut app, &f, &i, act(EditAct::Find), 6000);
        let Some(EditBar::Find { rules, query, fresh, .. }) = &ed(&app).bar else { panic!("the bar is open") };
        assert!(rules.case && rules.word && rules.regex && rules.within == Some(((1, 0), (2, 5))));
        assert_eq!((query.as_str(), *fresh), ("adb[", true));
        check_drawn(&mut app, &f, &i, 6100);
        app.state.layer = Layer::Letters;
        app.refresh();
        type_text(&mut app, &f, &i, "a");
        assert_eq!((ed(&app).hits().len(), toast(&app)), (0, None), "a letter alone is no whole word there");
        tap_at(&mut app, &f, &i, rule(editor::Rule::Word), 7000);
        assert_eq!(ed(&app).hits(), [((1, 0), (1, 1))], "what was looked for gave way to the letter typed");
        tap_at(&mut app, &f, &i, rule(editor::Rule::Within), 7100);
        assert_eq!(ed(&app).hits().len(), 3);
    }

    #[test]
    fn the_details_tell_of_the_text_and_choose_how_it_is_kept() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Files, W, H, PPD);
        app.set_files("/tmp".into(), Ok(vec![entry("a.txt", FileKind::File)]), LISTED);
        let bytes = b"\xc4\xe3\xba\xc3\r\n\tx\r\n";
        app.text_opened(&f, "/tmp/a.txt".into(), Ok(Some(bytes.to_vec())), 0);
        tap(&mut app, &f, &i, act(EditAct::Menu));
        tap_at(&mut app, &f, &i, act(EditAct::Details), 1000);
        assert_eq!(app.screen(), Screen::TextDetails);
        let choose = |app: &mut App, of: TextChoice, n: usize, now: u64| {
            tap_at(app, &f, &i, Action::ChooseText(of), now);
            assert_eq!(app.state.text_choice, Some(of));
            check_drawn(app, &f, &i, now + 10);
            tap_at(app, &f, &i, Action::PickText(n), now + 50);
            assert_eq!(app.state.text_choice, None);
        };
        let at = |encoding| editor::Encoding::ALL.iter().position(|&e| e == encoding).unwrap();
        choose(&mut app, TextChoice::ReadAs, at(editor::Encoding::Utf8), 2000);
        assert_eq!((ed(&app).format().encoding, ed(&app).strays()), (editor::Encoding::Utf8, true));
        assert_eq!(toast(&app), Some("非 UTF-8 的字节显示为 <xx>，保存时保持不变"));
        choose(&mut app, TextChoice::ReadAs, at(editor::Encoding::Gb18030), 3000);
        assert_eq!((ed(&app).text().as_str(), ed(&app).changed()), ("你好\r\n\tx\r\n", false));
        // An encoding without the characters is not taken.
        choose(&mut app, TextChoice::SaveAs, at(editor::Encoding::Windows1251), 4000);
        assert_eq!(toast(&app), Some("Windows-1251 中没有“你”，请换一种编码保存"));
        assert_eq!((ed(&app).format().encoding, ed(&app).changed()), (editor::Encoding::Gb18030, false));
        choose(&mut app, TextChoice::SaveAs, at(editor::Encoding::Utf8), 5000);
        assert!(ed(&app).changed());
        let offers = |app: &mut App| app.frame(&f, &i).hits.iter().any(|h| h.action == Action::ChooseText(TextChoice::ReadAs));
        assert!(!offers(&mut app), "with changes not saved, it is not read again");
        choose(&mut app, TextChoice::Ending, 0, 6000);
        choose(&mut app, TextChoice::Indent, 2, 7000);
        assert_eq!(ed(&app).indent(), editor::Indent::Spaces(4));
        // Back closes the list first.
        tap_at(&mut app, &f, &i, Action::ChooseText(TextChoice::Ending), 8000);
        press(&mut app, Key::Back, 8100);
        assert_eq!((app.screen(), app.state.text_choice), (Screen::TextDetails, None));
        tap_at(&mut app, &f, &i, Action::ChooseText(TextChoice::Ending), 8500);
        app.frame(&f, &i);
        app.touch(Touch::Down(0, 200.0, H as f32 - 100.0), &f, 8600);
        app.touch(Touch::Up(0), &f, 8650);
        assert_eq!((app.screen(), app.state.text_choice, ed(&app).format().crlf), (Screen::TextDetails, None, false), "a tap beside it closes it");
        press(&mut app, Key::Back, 9000);
        assert_eq!(app.screen(), Screen::Editor);
        let saving = vec![Effect::SaveText { path: "/tmp/a.txt".into(), bytes: "你好\n\tx\n".as_bytes().to_vec() }];
        assert_eq!(tap(&mut app, &f, &i, Action::SaveText), saving);
        app.text_saved(Ok(()), 10000);
        assert!(!ed(&app).changed());
    }

    #[test]
    fn a_character_the_encoding_has_not_keeps_the_file_from_being_saved() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Files, W, H, PPD);
        app.text_opened(&f, "/tmp/a.txt".into(), Ok(Some(b"\xc4\xe3\xba\xc3\xca\xc0\xbd\xe7\n".to_vec())), 0);
        assert_eq!(ed(&app).format().encoding, editor::Encoding::Gb18030);
        let ed = app.state.editor.as_mut().unwrap();
        ed.set_format(editor::Format { encoding: editor::Encoding::Big5, crlf: false });
        ed.insert('这');
        app.refresh();
        assert_eq!(tap(&mut app, &f, &i, Action::SaveText), []);
        assert_eq!(toast(&app), Some("Big5 中没有“这”，请换一种编码保存"));
        assert!(!app.leaving_saved);
    }

    #[test]
    fn fingers_put_anywhere_leave_the_page_drawn_as_it_stands() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Files, W, H, PPD);
        app.set_files("/tmp".into(), Ok(vec![entry("a.txt", FileKind::File)]), LISTED);
        let text: String = (0..60).map(|n| format!("  if (n == {n}) {{ /* 第 {n} 行 */ call(\"{}\"); }}\n", "x".repeat(n))).collect();
        let mut seed = 5u32;
        let mut pick = |n: usize| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (seed >> 16) as usize % n
        };
        let mut now = 1000;
        for step in 0..50 {
            if !matches!(app.screen(), Screen::Editor | Screen::TextDetails) {
                app.text_opened(&f, "/tmp/a.java".into(), Ok(Some(text.clone().into_bytes())), now);
                now += 1000;
                app.tick(now);
            }
            app.frame(&f, &i);
            // Most fingers come down on a control of the page, or the list
            // open over it.
            let frame = app.frame(&f, &i);
            let hits: Vec<Rect> = frame.menu.as_ref().map_or(&frame.hits, |menu| &menu.hits).iter().map(|h| h.rect).collect();
            let anywhere = (pick(W as usize) as f32, pick(H as usize) as f32);
            let (x, y) = if hits.is_empty() || pick(3) == 0 { anywhere } else { hits[pick(hits.len())].centre() };
            app.touch(Touch::Down(0, x, y), &f, now);
            match pick(6) {
                0..3 => now += 40,
                3 => {
                    now += LONG_PRESS_MS + 20;
                    app.tick(now);
                }
                4 => {
                    let (dx, dy) = (pick(1200) as f32 - 600.0, pick(1200) as f32 - 600.0);
                    for k in 1..=4 {
                        now += 12;
                        app.tick(now);
                        app.touch(Touch::Move(0, x + dx * k as f32 / 4.0, y + dy * k as f32 / 4.0), &f, now);
                    }
                    now += pick(2) as u64 * 200;
                    app.tick(now);
                }
                _ => {
                    app.touch(Touch::Down(1, x, y + 300.0), &f, now + 5);
                    app.touch(Touch::Move(1, x, y + 200.0 + pick(300) as f32), &f, now + 20);
                    app.touch(Touch::Up(1), &f, now + 30);
                    now += 40;
                }
            }
            if step % 4 == 0 {
                check_drawn(&mut app, &f, &i, now);
            }
            app.touch(Touch::Up(0), &f, now);
            if pick(3) > 0 {
                now += [10, 60, 700][pick(3)];
            }
            check_drawn(&mut app, &f, &i, now);
        }
    }

    #[test]
    fn a_file_opened_again_stands_where_it_was_left() {
        let (f, i) = (fonts(), info());
        let mut app = reading(&f, &long());
        app.frame(&f, &i);
        app.state.editor.as_mut().unwrap().scroll_to(60);
        app.refresh();
        tap_text(&mut app, &f, &i, 4, 5.0, 1000);
        let stood = (ed(&app).at(), ed(&app).top());
        press(&mut app, Key::Back, 2000);
        press(&mut app, Key::Back, 3000);
        assert_eq!((app.screen(), app.state.editor.is_none()), (Screen::Files, true));
        app.text_opened(&f, "/tmp/b.txt".into(), Ok(Some(long().into_bytes())), 4000);
        assert_eq!((ed(&app).at(), ed(&app).top()), ((0, 0), 0), "another file opens at its start");
        press(&mut app, Key::Back, 5000);
        app.text_opened(&f, "/tmp/a.txt".into(), Ok(Some(long().into_bytes())), 6000);
        assert_eq!((ed(&app).at(), ed(&app).top()), stood);
    }

    #[test]
    fn the_bars_buttons_undo_and_find_with_the_keyboard_away() {
        let (f, i) = (fonts(), info());
        let mut app = reading(&f, "one\ntwo\n");
        app.state.editor.as_mut().unwrap().insert('x');
        app.state.editor.as_mut().unwrap().insert('y');
        app.refresh();
        check_drawn(&mut app, &f, &i, 100);
        tap_at(&mut app, &f, &i, key(EditKey::Undo), 1000);
        assert_eq!((ed(&app).text().as_str(), ed(&app).keys), ("one\ntwo\n", false), "taken back, the keyboard left away");
        assert!(!answers(&mut app, &f, &i, key(EditKey::Undo)) && !answers(&mut app, &f, &i, Action::SaveText), "there is no more to undo or to save");
        check_drawn(&mut app, &f, &i, 1100);
        // A finger where one with nothing to do stands does nothing.
        let (x, y) = widgets::button_rect(&app.theme(), 4).centre();
        assert!(app.touch(Touch::Down(0, x, y), &f, 1200).is_empty());
        assert!(app.touch(Touch::Up(0), &f, 1250).is_empty());
        tap_at(&mut app, &f, &i, key(EditKey::Redo), 2000);
        assert_eq!(ed(&app).text(), "xyone\ntwo\n");
        // The button that opens the bar that finds closes it, too, and
        // takes the keyboard from the digits of a line's number.
        tap_at(&mut app, &f, &i, act(EditAct::Menu), 3000);
        tap_at(&mut app, &f, &i, act(EditAct::Goto), 3100);
        assert_eq!(app.state.layer, Layer::Digits);
        tap_at(&mut app, &f, &i, act(EditAct::Find), 3200);
        assert_eq!((ed(&app).under(), app.state.layer), (Under::Find, Layer::Letters));
        tap_at(&mut app, &f, &i, act(EditAct::Find), 3300);
        assert_eq!(ed(&app).under(), Under::Keys);
        check_drawn(&mut app, &f, &i, 3400);
    }

    #[test]
    fn undo_held_in_the_bar_goes_on_and_a_finger_along_it_turns_no_keys() {
        let (f, i) = (fonts(), info());
        let mut app = reading(&f, "a\n");
        tap_text(&mut app, &f, &i, 0, 0.0, 100);
        for ch in ['1', ' ', '2', ' ', '3'] {
            app.state.editor.as_mut().unwrap().insert(ch);
        }
        app.refresh();
        let (x, y) = spot(&mut app, &f, &i, key(EditKey::Undo));
        app.touch(Touch::Down(0, x, y), &f, 1000);
        assert_eq!(app.state.held, [key(EditKey::Undo)], "it shows held");
        check_drawn(&mut app, &f, &i, 1050);
        app.tick(1000 + REPEAT_DELAY_MS);
        app.tick(1000 + REPEAT_DELAY_MS + REPEAT_MS);
        let left = ed(&app).text();
        app.touch(Touch::Up(0), &f, 1000 + REPEAT_DELAY_MS + REPEAT_MS + 10);
        assert_eq!((left.as_str(), ed(&app).text().as_str()), ("1 a\n", "1 a\n"), "a word at a time, and no more once let go");
        app.touch(Touch::Down(0, x, y), &f, 3000);
        app.touch(Touch::Move(0, x - app.theme().m.dp(120.0), y), &f, 3050);
        app.touch(Touch::Up(0), &f, 3100);
        assert_eq!((ed(&app).page, ed(&app).text().as_str()), (0, "1 a\n"), "slid off, it does nothing");
    }

    #[test]
    fn what_is_undone_with_the_bar_open_is_found_again() {
        let (f, i) = (fonts(), info());
        let mut app = reading(&f, "two two\ntwo\n");
        tap_at(&mut app, &f, &i, act(EditAct::Find), 1000);
        type_text(&mut app, &f, &i, "two");
        tap_at(&mut app, &f, &i, act(EditAct::Into(editor::Field::With)), 2000);
        type_text(&mut app, &f, &i, "longer");
        tap_at(&mut app, &f, &i, act(EditAct::ReplaceAll), 3000);
        assert_eq!((ed(&app).text().as_str(), ed(&app).hits()), ("longer longer\nlonger\n", [].as_slice()));
        tap_at(&mut app, &f, &i, key(EditKey::Undo), 4000);
        assert_eq!(ed(&app).text(), "two two\ntwo\n");
        assert_eq!(ed(&app).hits(), [((0, 0), (0, 3)), ((0, 4), (0, 7)), ((1, 0), (1, 3))], "the matches are those of the text as it is again");
        check_drawn(&mut app, &f, &i, 4100);
        tap_at(&mut app, &f, &i, act(EditAct::Replace), 5000);
        tap_at(&mut app, &f, &i, key(EditKey::Undo), 6000);
        assert_eq!((ed(&app).text().as_str(), ed(&app).hits().len(), ed(&app).hit_selected()), ("two two\ntwo\n", 3, Some(0)), "the match put back is selected");
        tap_at(&mut app, &f, &i, key(EditKey::Redo), 7000);
        assert_eq!((ed(&app).text().as_str(), ed(&app).hits()), ("longer two\ntwo\n", [((0, 7), (0, 10)), ((1, 0), (1, 3))].as_slice()));
        check_drawn(&mut app, &f, &i, 7100);
    }

    #[test]
    fn back_closes_what_is_open_over_the_text_one_thing_at_a_time() {
        let (f, i) = (fonts(), info());
        let mut app = reading(&f, "a\n");
        tap_text(&mut app, &f, &i, 0, 0.0, 1000);
        tap_at(&mut app, &f, &i, act(EditAct::Find), 2000);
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
