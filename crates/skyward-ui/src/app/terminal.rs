//! The terminal page: its shell's screen, and the keys that go to it.

use super::*;

/// How the terminal page's shell ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TermEnd {
    /// It exited with this code.
    Exited(i32),
    /// This signal stopped it.
    Signalled(i32),
    /// Neither, as the system says it.
    Other(String),
}

/// The least two fingers count as apart as they come down to set the type
/// larger or smaller, in dp.
const PINCH_MIN_DP: f32 = 40.0;

impl App {
    /// Where the terminal's screen and its keys sit, as they stand.
    pub(super) fn term_layout(&self) -> term::Layout {
        let keyboard = self.term.as_ref().is_none_or(|term| term.keys);
        term::layout(&self.theme(), self.term_em, self.state.term_text, keyboard)
    }

    /// How many rows and columns the terminal's screen holds, for a shell
    /// about to start on it.
    pub fn term_size(&mut self, f: &Fonts) -> (u16, u16) {
        self.term_em = term::em(f);
        let l = self.term_layout();
        (l.rows, l.cols)
    }

    /// A shell has started for the terminal page, on a blank screen of
    /// `rows` by `cols`. The keyboard stays as the last shell had it.
    pub fn term_started(&mut self, rows: u16, cols: u16) {
        let keys = self.term.as_ref().is_none_or(|term| term.keys);
        let mut term = Term::new(rows, cols);
        term.keys = keys;
        self.term = Some(term);
        self.refresh();
    }

    /// What the shell wrote. What a program asked the terminal goes back to
    /// it answered, and the motor taps for a bell rung on the page shown.
    pub fn term_output(&mut self, bytes: &[u8]) -> Vec<Effect> {
        let term = self.term.as_mut().expect("only a shell that started writes");
        let told = term.feed(bytes);
        let mut fx = Vec::new();
        if self.screen() == Screen::Terminal {
            self.refresh_term();
            if told.bell && self.display_on {
                fx.extend(self.touch_feedback(HapticScene::Click, true));
            }
        }
        if !told.answers.is_empty() {
            fx.push(Effect::TermInput(told.answers));
        }
        fx
    }

    /// The shell has ended as `end` says; its screen says so, and that
    /// Enter starts another.
    pub fn term_ended(&mut self, end: TermEnd) {
        let (l, term) = (self.state.lang, self.term.as_mut().expect("only a shell that started ends"));
        let said = texts::terminal::restart(l, fmt::term_end(l, &end));
        term.feed(format!("\r\n[{said}]\r\n").as_bytes());
        term.running = false;
        if self.screen() == Screen::Terminal {
            self.refresh();
        }
    }

    /// The terminal's screen changed: draw again what lies above the
    /// keyboard, which stays as it was.
    fn refresh_term(&mut self) {
        let t = self.theme();
        let keyboard = if self.term.as_ref().is_none_or(|term| term.keys) { widgets::keyboard_height(&t) } else { 0.0 };
        self.refresh_rows(0, (t.m.h as f32 - keyboard).floor() as u32);
    }

    /// Fit the terminal's screen to its card as it now stands. Where that
    /// changes how much it holds, the shell is to be told.
    pub(super) fn fit_term(&mut self) -> Option<Effect> {
        let l = self.term_layout();
        let term = self.term.as_mut()?;
        if term.size() != (l.rows, l.cols) {
            term.resize(l.rows, l.cols);
            self.refresh();
        }
        self.tell_term()
    }

    /// Tell the shell how much its screen holds, where that is not what it
    /// was last told. While two fingers set the type's size it is not told:
    /// a shell writes its prompt again at every new width, and one told of
    /// each size on the way leaves a row of them behind.
    pub(super) fn tell_term(&mut self) -> Option<Effect> {
        if matches!(self.drag, Drag::Pinch { .. }) {
            return None;
        }
        let term = self.term.as_mut()?;
        let (rows, cols) = term.size();
        if std::mem::replace(&mut term.told, (rows, cols)) == (rows, cols) {
            return None;
        }
        term.running.then_some(Effect::TermSize { rows, cols })
    }

    /// Set the terminal's type to `size` dp, or as near as it goes.
    fn set_term_text(&mut self, size: u8) -> Vec<Effect> {
        let size = size.clamp(*term::TEXT_DP.start(), *term::TEXT_DP.end());
        if size == self.state.term_text {
            return Vec::new();
        }
        self.state.term_text = size;
        self.refresh();
        self.fit_term().into_iter().collect()
    }

    /// What typing `bytes` into the shell comes to.
    fn term_sends(&self, bytes: Vec<u8>) -> Vec<Effect> {
        if bytes.is_empty() || !term_runs(self.term.as_ref()) { Vec::new() } else { vec![Effect::TermInput(bytes)] }
    }

    /// A key of the keyboard on the terminal page. The layer keys change
    /// the keyboard; every other key goes to the shell, and once the shell
    /// has ended, Enter starts another.
    pub(super) fn term_typed(&mut self, cap: Cap) -> Vec<Effect> {
        let layer = self.state.layer;
        match cap {
            Cap::Shift => self.state.layer = if layer == Layer::Shifted { Layer::Letters } else { Layer::Shifted },
            Cap::Show(shown) => self.state.layer = shown,
            // A capital lasts one letter.
            Cap::Char(_) if layer == Layer::Shifted => self.state.layer = Layer::Letters,
            _ => {}
        }
        if self.state.layer == layer {
            self.refresh_term();
        } else {
            self.refresh();
        }
        let Some(term) = self.term.as_mut() else { return Vec::new() };
        if !term.running {
            return if cap == Cap::Enter { vec![Effect::StartShell(self.shell_folder.clone())] } else { Vec::new() };
        }
        let bytes = term.typed(cap, layer == Layer::Shifted);
        self.term_sends(bytes)
    }

    /// A part of the terminal page was tapped: one of its own keys, a
    /// choice offered beside the selection or in the list under the round
    /// button, or the button that brings the live screen back.
    pub(super) fn term_part(&mut self, part: TermPart) -> Vec<Effect> {
        // Setting the type leaves the list open, to set it again.
        if !matches!(part, TermPart::Do(TermAct::Larger | TermAct::Smaller)) {
            self.close_menu();
        }
        let Some(term) = self.term.as_mut() else { return Vec::new() };
        let mut bytes = Vec::new();
        match part {
            TermPart::Key(TermKey::Keyboard) => {
                term.key(TermKey::Keyboard);
                self.refresh();
                return self.fit_term().into_iter().collect();
            }
            TermPart::Key(key) => bytes = term.key(key),
            TermPart::Do(act) => match act {
                TermAct::Copy => {
                    if let Some(text) = term.selected() {
                        self.state.text_clip = Some(text);
                    }
                    term.unselect();
                }
                TermAct::Paste => {
                    if let Some(text) = &self.state.text_clip {
                        bytes = term.pasted(text);
                    }
                }
                TermAct::SelectAll => term.select_all(),
                TermAct::Menu => {
                    term.menu = true;
                    term.bubble = false;
                }
                TermAct::Larger => return self.set_term_text(self.state.term_text + TEXT_STEP_DP),
                TermAct::Smaller => return self.set_term_text(self.state.term_text - TEXT_STEP_DP),
                TermAct::Clear => term.clear(),
                TermAct::Restart => {
                    // Until another starts, none runs: one that does not is
                    // started again as after any end.
                    let (running, folder) = (std::mem::take(&mut term.running), self.shell_folder.clone());
                    return vec![if running { Effect::RestartShell(folder) } else { Effect::StartShell(folder) }];
                }
                TermAct::Bottom => term.to_bottom(),
            },
            // The handles and the mark are dragged; a tap does nothing.
            TermPart::Handle(_) | TermPart::Thumb => {}
        }
        self.refresh_term();
        self.term_sends(bytes)
    }

    /// Let go of what is selected on the terminal's screen, or of what is
    /// offered there; tells whether anything was.
    pub(super) fn let_term_go(&mut self) -> bool {
        let Some(term) = self.term.as_mut().filter(|term| term.selection().is_some() || term.bubble) else { return false };
        term.unselect();
        self.refresh_term();
        true
    }

    /// The row and column of the terminal's screen under page point `x`,
    /// `y` of the card.
    fn term_at(&self, x: f32, y: f32) -> (u16, f32) {
        let l = self.term_layout();
        (l.row_at(y), l.col_at(x))
    }

    /// A tap at `x`, `y` on the terminal's screen lets go of what is
    /// selected, or offers again what can be done with it where the tap is
    /// on it; with nothing selected, it brings the keyboard back up.
    pub(super) fn term_tapped(&mut self, x: f32, y: f32) -> Vec<Effect> {
        if !self.term_layout().card.contains(x, y) {
            return Vec::new();
        }
        let (row, col) = self.term_at(x, y);
        let Some(term) = self.term.as_mut() else { return Vec::new() };
        let place = (term.top() + usize::from(row), col.max(0.0) as u16);
        if term.selection().is_some_and(|(from, to)| from <= place && place < to) && !term.bubble {
            term.bubble = true;
            self.refresh_term();
        } else if !self.let_term_go() && self.term.as_ref().is_some_and(|term| !term.keys) {
            return self.term_part(TermPart::Key(TermKey::Keyboard));
        }
        Vec::new()
    }

    /// The terminal's screen held at `x`, `y`: the word there is selected,
    /// with what can be done with it offered beside it, and the motor taps.
    pub(super) fn held_term(&mut self, x: f32, y: f32) -> Vec<Effect> {
        if !self.term_layout().card.contains(x, y) {
            return Vec::new();
        }
        let (row, col) = self.term_at(x, y);
        let Some(term) = self.term.as_mut() else { return Vec::new() };
        term.select_word(row, col);
        self.refresh_term();
        self.touch_feedback(HapticScene::LongPress, true).into_iter().collect()
    }

    /// A finger came down at `x`, `y` on the handle of the selection's
    /// end, or of its start: it holds that end, which follows it.
    pub(super) fn grab_term_handle(&mut self, end: bool, x: f32, y: f32, now: u64) -> Drag {
        let l = self.term_layout();
        let term = self.term.as_mut().expect("a handle shows on a screen");
        let (from, to) = term.selection().expect("a handle shows at an end of a selection");
        let (row, col) = if end { to } else { from };
        // The finger keeps as far from the middle of the row's end as it
        // came down, so the end does not jump under it.
        let (hx, hy) = l.at(row.saturating_sub(term.top()) as u16, col);
        term.grab(end);
        self.refresh_term();
        Drag::Handle { what: Grasp::End, off: (x - hx, y - hy - l.pitch / 2.0), from: (x, y), at: (x, y), moved: true, next: now + HANDLE_SCROLL_MS }
    }

    /// The finger holding an end of the selection is at `at`: the end goes
    /// to the text under where the finger holds it.
    pub(super) fn move_term_handle(&mut self, off: (f32, f32), at: (f32, f32)) {
        let (row, col) = self.term_at(at.0 - off.0, at.1 - off.1);
        self.term.as_mut().expect("a handle shows on a screen").extend_to(row, col);
        self.refresh_term();
    }

    /// Which way the screen scrolls under an end of the selection whose
    /// handle a finger at `at` holds `off` from the end: back a row while
    /// the end is held above the first row and there is more before it,
    /// forward while the finger is below the last and there is more after.
    pub(super) fn term_handle_past(&self, off: (f32, f32), at: (f32, f32)) -> Option<isize> {
        let (l, view) = (self.term_layout(), self.term.as_ref()?.view());
        if at.1 - off.1 < l.y0 && view.above > 0.0 {
            Some(-1)
        } else if at.1 > l.y0 + f32::from(l.rows) * l.pitch && view.above < (view.total - view.shown) as f64 {
            Some(1)
        } else {
            None
        }
    }

    /// A second finger, `other`, came down at `x`, `y` beside one on the
    /// terminal's screen or the editor's text: drawing the two apart or
    /// together from here on sets the type larger or smaller.
    pub(super) fn pinch(&mut self, other: u32, x: f32, y: f32) {
        let on_text = match self.drag {
            Drag::Press { action, .. } => matches!(action, None | Some(Action::Term(TermPart::Thumb) | Action::Edit(EditPart::Thumb))),
            Drag::History { .. } | Drag::Pan { .. } | Drag::Held => true,
            _ => false,
        };
        let (card, from) = match self.screen() {
            Screen::Terminal if self.term.is_some() => (self.term_layout().card, self.state.term_text),
            Screen::Editor => (self.editor_layout().card, self.state.edit_text),
            _ => return,
        };
        if on_text && !self.menu_open() && card.contains(x, y) && card.contains(self.lead.0, self.lead.1) {
            let span = (x - self.lead.0).hypot(y - self.lead.1).max(self.theme().m.dp(PINCH_MIN_DP));
            self.drag = Drag::Pinch { other, at: (x, y), span, from };
        }
    }

    /// The fingers of a pinch moved: the type is as much larger or smaller
    /// as they are further apart or closer.
    pub(super) fn pinched(&mut self) -> Vec<Effect> {
        let Drag::Pinch { at, span, from, .. } = self.drag else { return Vec::new() };
        let apart = (at.0 - self.lead.0).hypot(at.1 - self.lead.1);
        let size = (f32::from(from) * apart / span).round() as u8;
        if self.screen() == Screen::Editor {
            self.set_edit_text(size);
            return Vec::new();
        }
        self.set_term_text(size)
    }

    /// Scroll the terminal's screen as a finger goes from `last` to `y`: a
    /// row for each row's height.
    pub(super) fn scroll_history(&mut self, last: f32, y: f32, carry: f32, pitch: f32, fx: &mut Vec<Effect>) -> Drag {
        let carry = carry + (y - last);
        let rows = (carry / pitch).trunc();
        if rows != 0.0 {
            fx.extend(self.scroll_rows(rows as isize));
        }
        Drag::History { last: y, carry: carry - rows * pitch, pitch }
    }

    /// Scroll the terminal's screen as a finger going down `rows` rows'
    /// heights does, or up for fewer than none: back to what the shell
    /// wrote before. A program that has the screen to itself is sent the
    /// arrow keys that do as much there.
    pub(super) fn scroll_rows(&mut self, rows: isize) -> Vec<Effect> {
        if let Some(term) = self.term.as_mut() {
            if term.full_screen() {
                let bytes = term.turn(rows);
                return self.term_sends(bytes);
            }
            term.scroll(rows);
            self.refresh_term();
        }
        Vec::new()
    }
}

/// Whether a shell runs on the terminal.
fn term_runs(term: Option<&Term>) -> bool {
    term.is_some_and(|term| term.running)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::*;

    #[test]
    fn the_terminal_sends_every_key_to_its_shell() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Settings, W, H, PPD);
        assert_eq!(tap(&mut app, &f, &i, Action::Open(Screen::Terminal)), vec![Effect::StartShell("/".into())], "the page asks for a shell the first time");
        let (rows, cols) = app.term_size(&f);
        assert!(rows >= 20 && cols >= 40, "a screen of {rows} rows by {cols}");
        app.term_started(rows, cols);
        assert_eq!(tap(&mut app, &f, &i, Action::Type(Cap::Char('l'))), vec![Effect::TermInput(b"l".to_vec())]);
        assert_eq!(tap(&mut app, &f, &i, Action::Type(Cap::Enter)), vec![Effect::TermInput(b"\r".to_vec())]);
        assert!(tap(&mut app, &f, &i, Action::Term(TermPart::Key(TermKey::Ctrl))).is_empty());
        assert_eq!(tap(&mut app, &f, &i, Action::Type(Cap::Char('c'))), vec![Effect::TermInput(vec![0x03])]);
        assert_eq!(tap(&mut app, &f, &i, Action::Term(TermPart::Key(TermKey::Up))), vec![Effect::TermInput(b"\x1b[A".to_vec())]);
        app.term_output(b"ishtar:/ # ");
        tap_back(&mut app, &f, &i, 0);
        assert!(tap(&mut app, &f, &i, Action::Open(Screen::Terminal)).is_empty(), "the same shell goes on");
        app.term_ended(TermEnd::Exited(0));
        assert!(tap(&mut app, &f, &i, Action::Type(Cap::Char('l'))).is_empty(), "nothing runs to take the keys");
        assert_eq!(tap(&mut app, &f, &i, Action::Type(Cap::Enter)), vec![Effect::StartShell("/".into())]);
    }

    #[test]
    fn the_file_managers_button_opens_the_terminal_in_the_folder_shown() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Files, W, H, PPD);
        app.set_files("/sdcard/Download".into(), Ok(vec![entry("a.txt", FileKind::File)]), 0);
        assert_eq!(app.frame(&f, &i).buttons.first(), Some(&BarButton::new(widgets::Glyph::Terminal, Action::TerminalHere)));
        assert_eq!(tap_button(&mut app, &f, &i, 0), vec![Effect::StartShell("/sdcard/Download".into())], "a shell starts there");
        assert_eq!(app.screen(), Screen::Terminal);
        let (rows, cols) = app.term_size(&f);
        app.term_started(rows, cols);
        app.term_ended(TermEnd::Exited(0));
        assert_eq!(tap(&mut app, &f, &i, Action::Type(Cap::Enter)), vec![Effect::StartShell("/sdcard/Download".into())], "Enter starts it again there");
        app.term_started(rows, cols);
        tap_back(&mut app, &f, &i, 0);
        app.set_files("/data/adb".into(), Ok(Vec::new()), 0);
        assert_eq!(tap_button(&mut app, &f, &i, 0), vec![Effect::ShellTo("/data/adb".into())], "the shell running goes there");
        assert_eq!(app.screen(), Screen::Terminal);
    }

    #[test]
    fn the_bars_round_button_darkens_under_a_finger_on_the_frames_drawn() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Files, W, H, PPD);
        app.set_files("/data/adb".into(), Ok(vec![entry("a.txt", FileKind::File)]), LISTED);
        let t = app.theme();
        let (cx, cy, _) = widgets::button_disc(&t, 0);
        let k = (((cy - t.m.dp(5.0)) as u32 * W + (cx + t.m.dp(5.0)) as u32) * 4) as usize;
        let mut c = Canvas::new(W, H);
        let mut pixel = |app: &mut App, now: u64| {
            app.tick(now);
            app.compose(&mut c, &f, &i, "12:00", now);
            c.data[k..k + 4].to_vec()
        };
        let (x, y) = widgets::button_rect(&t, 0).centre();
        let rest = pixel(&mut app, 0);
        app.touch(Touch::Down(0, x, y), &f, 100);
        assert_ne!(pixel(&mut app, 100), rest, "held down, its disc darkens");
        assert_eq!(app.touch(Touch::Up(0), &f, 150), vec![Effect::StartShell("/data/adb".into())]);
        for now in (150..1000).step_by(8) {
            pixel(&mut app, now);
        }
        assert_eq!(app.screen(), Screen::Terminal, "the terminal slides in");
        app.text_opened(&f, "/data/adb/a.txt".into(), Ok(Some(b"a".to_vec())), 1000);
        app.state.editor.as_mut().expect("the editor page shows a file").insert('b');
        app.refresh();
        for now in (1000..1500).step_by(8) {
            pixel(&mut app, now);
        }
        let (x, y) = widgets::button_rect(&t, 1).centre();
        app.touch(Touch::Down(0, x, y), &f, 1500);
        pixel(&mut app, 1500);
        assert_eq!(app.touch(Touch::Up(0), &f, 1550), vec![Effect::SaveText { path: "/data/adb/a.txt".into(), bytes: b"ba".to_vec() }]);
    }

    fn part(part: TermAct) -> Action {
        Action::Term(TermPart::Do(part))
    }

    fn key(key: TermKey) -> Action {
        Action::Term(TermPart::Key(key))
    }

    /// The terminal, its shell having written `text`.
    fn showing(f: &Fonts, text: &str) -> App {
        let mut app = App::new(Screen::Settings, W, H, PPD);
        tap(&mut app, f, &info(), Action::Open(Screen::Terminal));
        let (rows, cols) = app.term_size(f);
        app.term_started(rows, cols);
        app.term_output(text.as_bytes());
        app
    }

    fn term(app: &App) -> &Term {
        app.term.as_ref().expect("the shell started")
    }

    /// Where the terminal shows column `col` of the row `row` of its view.
    fn cell_spot(app: &App, row: u16, col: f32) -> (f32, f32) {
        let l = app.term_layout();
        (l.x0 + col * l.cell, l.y0 + (f32::from(row) + 0.5) * l.pitch)
    }

    fn hold_cell(app: &mut App, f: &Fonts, i: &DeviceInfo, row: u16, col: f32, now: u64) -> Vec<Effect> {
        app.frame(f, i);
        let (x, y) = cell_spot(app, row, col);
        app.touch(Touch::Down(0, x, y), f, now);
        let fx = app.tick(now + LONG_PRESS_MS);
        app.touch(Touch::Up(0), f, now + LONG_PRESS_MS + 50);
        fx
    }

    /// What the page offers beside the selection.
    fn offered(app: &mut App, f: &Fonts, i: &DeviceInfo) -> Vec<TermAct> {
        let beside = [TermAct::Copy, TermAct::Paste, TermAct::SelectAll];
        let choice = |h: &Hit| match h.action {
            Action::Term(TermPart::Do(act)) if beside.contains(&act) => Some(act),
            _ => None,
        };
        app.frame(f, i).hits.iter().filter_map(choice).collect()
    }

    fn many() -> String {
        (0..100).map(|n| format!("line {n}\r\n")).collect()
    }

    #[test]
    fn what_is_held_on_the_terminal_is_copied_and_put_in_at_the_prompt() {
        let (f, i) = (fonts(), info());
        let mut app = showing(&f, "/sdcard/a.zip here\r\nishtar:/ # ");
        assert!(app.deadline(0).is_none_or(|due| due > 0));
        assert_eq!(hold_cell(&mut app, &f, &i, 0, 3.5, 1000), vec![Effect::Haptic], "the motor taps as the word is taken");
        assert_eq!(offered(&mut app, &f, &i), [TermAct::Copy, TermAct::SelectAll]);
        check_drawn(&mut app, &f, &i, 1700);
        // The end is dragged to the end of the line.
        let (x, y) = spot(&mut app, &f, &i, Action::Term(TermPart::Handle(true)));
        let cell = app.term_layout().cell;
        app.touch(Touch::Down(0, x, y), &f, 2000);
        assert_eq!(offered(&mut app, &f, &i), [], "a handle held, the choices stand aside");
        app.touch(Touch::Move(0, x + 5.0 * cell, y), &f, 2020);
        check_drawn(&mut app, &f, &i, 2030);
        app.touch(Touch::Up(0), &f, 2100);
        tap_at(&mut app, &f, &i, part(TermAct::Copy), 3000);
        assert_eq!(app.state.text_clip.as_deref(), Some("/sdcard/a.zip here"));
        assert_eq!(term(&app).selection(), None, "taken, it is let go");
        check_drawn(&mut app, &f, &i, 3100);
        // Held where nothing is written, what was copied can be put in.
        assert_eq!(hold_cell(&mut app, &f, &i, 4, 3.5, 4000), vec![Effect::Haptic]);
        assert_eq!(offered(&mut app, &f, &i), [TermAct::Paste, TermAct::SelectAll]);
        check_drawn(&mut app, &f, &i, 4700);
        assert_eq!(tap_at(&mut app, &f, &i, part(TermAct::Paste), 5000), vec![Effect::TermInput(b"/sdcard/a.zip here".to_vec())]);
        assert_eq!(offered(&mut app, &f, &i), []);
        // Back, and a tap elsewhere, let go of what is selected first.
        hold_cell(&mut app, &f, &i, 0, 3.5, 6000);
        tap_back(&mut app, &f, &i, 7000);
        assert_eq!((app.screen(), term(&app).selection()), (Screen::Terminal, None));
        hold_cell(&mut app, &f, &i, 0, 3.5, 8000);
        let (x, y) = cell_spot(&app, 6, 10.0);
        app.touch(Touch::Down(0, x, y), &f, 9000);
        app.touch(Touch::Up(0), &f, 9050);
        assert_eq!((term(&app).selection(), term(&app).keys), (None, true));
        check_drawn(&mut app, &f, &i, 9100);
    }

    #[test]
    fn the_keyboard_put_away_gives_the_screen_its_room_and_a_tap_brings_it_back() {
        let (f, i) = (fonts(), info());
        let mut app = showing(&f, &many());
        let up = app.term_layout();
        let fx = tap(&mut app, &f, &i, key(TermKey::Keyboard));
        let away = app.term_layout();
        assert!(away.rows > up.rows + 8, "{} rows, from {}", away.rows, up.rows);
        assert_eq!(fx, vec![Effect::TermSize { rows: away.rows, cols: up.cols }], "the shell hears of it");
        assert!(!app.frame(&f, &i).hits.iter().any(|h| matches!(h.action, Action::Type(_))), "no key of the keyboard is left");
        assert_eq!(tap(&mut app, &f, &i, key(TermKey::Up)), vec![Effect::TermInput(b"\x1b[A".to_vec())], "the terminal's own keys stay");
        check_drawn(&mut app, &f, &i, 100);
        // Output drawn onto the page as it stands leaves nothing stale.
        app.term_output(b"more\r\n");
        check_drawn(&mut app, &f, &i, 200);
        let (x, y) = cell_spot(&app, 3, 2.0);
        app.touch(Touch::Down(0, x, y), &f, 1000);
        assert_eq!(app.touch(Touch::Up(0), &f, 1050), vec![Effect::TermSize { rows: up.rows, cols: up.cols }]);
        assert!(term(&app).keys);
        check_drawn(&mut app, &f, &i, 1100);
        // Another shell starts with the keyboard as it was left.
        tap(&mut app, &f, &i, key(TermKey::Keyboard));
        app.term_ended(TermEnd::Exited(0));
        let (rows, cols) = app.term_size(&f);
        assert_eq!(rows, away.rows);
        app.term_started(rows, cols);
        assert!(!term(&app).keys);
    }

    #[test]
    fn the_round_buttons_list_sets_the_type_and_clears_and_starts_again() {
        let (f, i) = (fonts(), info());
        let mut app = showing(&f, &many());
        let start = app.term_layout();
        tap(&mut app, &f, &i, part(TermAct::Menu));
        check_drawn(&mut app, &f, &i, 100);
        let fx = tap(&mut app, &f, &i, part(TermAct::Smaller));
        let small = app.term_layout();
        assert_eq!(fx, vec![Effect::TermSize { rows: small.rows, cols: small.cols }]);
        assert!(small.cols > start.cols && small.rows > start.rows);
        assert!(app.menu_open(), "the list stays, to set it again");
        for _ in 0..4 {
            tap(&mut app, &f, &i, part(TermAct::Smaller));
        }
        assert_eq!(app.state.term_text, *term::TEXT_DP.start());
        assert!(app.term_layout().cols >= 80, "eighty columns fit at the smallest: {}", app.term_layout().cols);
        assert!(tap(&mut app, &f, &i, part(TermAct::Smaller)).is_empty(), "no smaller than that");
        for _ in 0..8 {
            tap(&mut app, &f, &i, part(TermAct::Larger));
        }
        assert_eq!(app.state.term_text, *term::TEXT_DP.end());
        check_drawn(&mut app, &f, &i, 200);
        assert!(press(&mut app, Key::Back, 300).is_empty());
        assert_eq!((app.screen(), app.menu_open()), (Screen::Terminal, false), "back closes the list");
        tap(&mut app, &f, &i, part(TermAct::Menu));
        assert!(tap(&mut app, &f, &i, part(TermAct::Clear)).is_empty());
        assert_eq!((term(&app).view().total, app.menu_open()), (usize::from(app.term_layout().rows), false));
        check_drawn(&mut app, &f, &i, 400);
        tap(&mut app, &f, &i, part(TermAct::Menu));
        assert_eq!(tap(&mut app, &f, &i, part(TermAct::Restart)), vec![Effect::RestartShell("/".into())]);
        assert!(tap(&mut app, &f, &i, Action::Type(Cap::Char('l'))).is_empty(), "nothing takes the keys until another runs");
        assert_eq!(tap(&mut app, &f, &i, Action::Type(Cap::Enter)), vec![Effect::StartShell("/".into())]);
    }

    #[test]
    fn two_fingers_drawn_apart_set_the_type_larger() {
        let (f, i) = (fonts(), info());
        let mut app = showing(&f, &many());
        app.frame(&f, &i);
        let from = app.state.term_text;
        let (x, y) = cell_spot(&app, 10, 10.0);
        app.touch(Touch::Down(0, x, y), &f, 1000);
        app.touch(Touch::Down(1, x + 200.0, y), &f, 1010);
        assert!(app.touch(Touch::Move(1, x + 300.0, y), &f, 1050).is_empty(), "the shell is not told of a size on the way");
        assert_eq!(app.state.term_text, from + from / 2);
        let l = app.term_layout();
        assert_eq!(term(&app).size(), (l.rows, l.cols), "its lines wrap at each");
        assert!(app.tick(1010 + LONG_PRESS_MS).is_empty(), "two fingers select nothing");
        app.touch(Touch::Move(0, x + 100.0, y), &f, 1600);
        assert_eq!(app.state.term_text, from, "together again, as it was");
        assert!(app.touch(Touch::Up(1), &f, 1700).is_empty(), "as the shell knows it");
        app.touch(Touch::Move(0, x + 100.0, y + 300.0), &f, 1750);
        app.touch(Touch::Up(0), &f, 1800);
        assert_eq!((app.state.term_text, term(&app).scrolled()), (from, false), "the finger left does nothing more");
        check_drawn(&mut app, &f, &i, 1900);
        // Whichever finger lifts first, the shell hears of the size they
        // left, once.
        for (at, first) in [(2000, 1), (3000, 0)] {
            app.touch(Touch::Down(0, x, y), &f, at);
            app.touch(Touch::Down(1, x + 200.0, y), &f, at + 10);
            for (step, apart) in [230.0, 260.0, if first == 1 { 300.0 } else { 150.0 }].into_iter().enumerate() {
                assert!(app.touch(Touch::Move(1, x + apart, y), &f, at + 50 + 10 * step as u64).is_empty());
            }
            let l = app.term_layout();
            assert_eq!(app.touch(Touch::Up(first), &f, at + 200), vec![Effect::TermSize { rows: l.rows, cols: l.cols }]);
            assert!(app.touch(Touch::Up(1 - first), &f, at + 250).is_empty());
        }
    }

    #[test]
    fn a_view_scrolled_back_has_a_mark_to_drag_and_a_button_to_the_end() {
        let (f, i) = (fonts(), info());
        let mut app = showing(&f, "short\r\n");
        let thumb = Action::Term(TermPart::Thumb);
        assert!(!app.frame(&f, &i).hits.iter().any(|h| h.action == thumb || h.action == part(TermAct::Bottom)));
        app.term_output(many().as_bytes());
        let (x, y) = spot(&mut app, &f, &i, thumb);
        app.touch(Touch::Down(0, x, y), &f, 1000);
        app.touch(Touch::Move(0, x, 0.0), &f, 1050);
        assert_eq!(app.state.held, [thumb]);
        assert_eq!(term(&app).view().above, 0.0, "at the top, the first line kept");
        check_drawn(&mut app, &f, &i, 1060);
        app.touch(Touch::Up(0), &f, 1100);
        app.term_output(b"new\r\n");
        assert_eq!(term(&app).view().above, 0.0, "what is written leaves the view where it is");
        assert!(tap_at(&mut app, &f, &i, part(TermAct::Bottom), 2000).is_empty());
        assert!(!term(&app).scrolled());
        check_drawn(&mut app, &f, &i, 2100);
    }

    #[test]
    fn a_drag_over_a_full_screen_program_presses_the_arrows() {
        let (f, i) = (fonts(), info());
        let mut app = showing(&f, "\x1b[?1049h\x1b[?1h");
        app.frame(&f, &i);
        let pitch = app.term_layout().pitch;
        let (x, y) = cell_spot(&app, 10, 10.0);
        app.touch(Touch::Down(0, x, y), &f, 0);
        assert_eq!(app.touch(Touch::Move(0, x, y - pitch * 2.2), &f, 100), vec![Effect::TermInput(b"\x1bOB\x1bOB".to_vec())]);
        app.touch(Touch::Up(0), &f, 900);
    }

    #[test]
    fn programs_are_answered_and_a_bell_taps_the_motor() {
        let (f, i) = (fonts(), info());
        let mut app = showing(&f, "");
        app.frame(&f, &i);
        assert_eq!(app.term_output(b"\x07"), vec![Effect::Haptic]);
        assert_eq!(app.term_output(b"\x1b[6n"), vec![Effect::TermInput(b"\x1b[1;1R".to_vec())]);
        app.state.vibrate = false;
        assert!(app.term_output(b"\x07").is_empty(), "not with the motor switched off");
    }

    #[test]
    fn a_key_of_the_terminals_rows_darkens_under_a_finger() {
        let (f, i) = (fonts(), info());
        let mut app = showing(&f, "");
        let (x, y) = spot(&mut app, &f, &i, key(TermKey::Esc));
        app.touch(Touch::Down(0, x, y), &f, 0);
        assert_eq!(app.state.held, [key(TermKey::Esc)]);
        check_drawn(&mut app, &f, &i, 10);
        assert_eq!(app.touch(Touch::Up(0), &f, 50), vec![Effect::TermInput(vec![0x1b])]);
        assert_eq!(app.state.held, []);
        check_drawn(&mut app, &f, &i, 60);
    }

    #[test]
    fn a_drag_on_the_terminal_scrolls_back_through_what_the_shell_wrote() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Terminal, W, H, PPD);
        let (rows, cols) = app.term_size(&f);
        app.term_started(rows, cols);
        let many: String = (0..100).map(|n| format!("line {n}\r\n")).collect();
        app.term_output(many.as_bytes());
        let (card, pitch) = app.frame(&f, &i).scrollback.expect("the terminal's screen scrolls back");
        let (x, y) = (card.x + card.w / 2.0, card.y + card.h / 3.0);
        app.touch(Touch::Down(0, x, y), &f, 0);
        app.touch(Touch::Move(0, x, y + pitch * 5.5), &f, 10);
        app.touch(Touch::Up(0), &f, 20);
        assert_eq!(app.term.as_ref().expect("the shell started").screen().scrollback(), 5, "down shows five older rows");
        assert_eq!(app.top().1, 0.0, "the page itself stays put");
    }
}
