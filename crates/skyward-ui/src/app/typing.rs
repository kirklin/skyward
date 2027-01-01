//! Fingers on the keys of the on-screen keyboard and of the row above it:
//! each finger has its own key, and the keys type in the order their
//! fingers came down; Shift and Ctrl held go with the keys other fingers
//! type; and the keys that erase or move the cursor type again and again
//! while held.

use super::*;

/// Whether `action` is a key of the on-screen keyboard or of the rows above
/// it, the terminal's or the editor's.
pub(super) fn is_key(action: Action) -> bool {
    matches!(action, Action::Type(_) | Action::Term(TermPart::Key(_)) | Action::Edit(EditPart::Key(_)))
}

/// Whether a key held down types again and again: those that erase, those
/// that move the cursor or the line it is on, and the editor's undo and
/// redo.
fn repeats(action: Action) -> bool {
    use EditKey::{Delete, Down, Left, LowerLine, PageDown, PageUp, RaiseLine, Redo, Right, Undo, Up};
    matches!(
        action,
        Action::Type(Cap::Backspace)
            | Action::Term(TermPart::Key(TermKey::Left | TermKey::Up | TermKey::Down | TermKey::Right | TermKey::PageUp | TermKey::PageDown))
            | Action::Edit(EditPart::Key(Left | Up | Down | Right | Delete | PageUp | PageDown | RaiseLine | LowerLine | Undo | Redo))
    )
}

impl App {
    /// Whether Shift, Ctrl or Alt is on, for the key that turns it on and off;
    /// none for any other key, and for one with nothing to turn.
    fn modifier_on(&self, action: Action) -> Option<bool> {
        match (action, self.state.layer) {
            (Action::Type(Cap::Shift), Layer::Shifted) => Some(true),
            (Action::Type(Cap::Shift), Layer::Letters) => Some(false),
            (Action::Term(TermPart::Key(TermKey::Ctrl)), _) => self.term.as_ref().map(|term| term.ctrl),
            (Action::Term(TermPart::Key(TermKey::Alt)), _) => self.term.as_ref().map(|term| term.alt),
            _ => None,
        }
    }

    /// Turn Shift or Ctrl on or off, as tapping its key does.
    fn set_modifier(&mut self, action: Action, on: bool, now: u64) -> Vec<Effect> {
        if self.modifier_on(action) == Some(!on) {
            self.act(action, now)
        } else {
            Vec::new()
        }
    }

    /// The keys fingers hold are those of the page showing: with their page
    /// gone, nothing more comes of them.
    pub(super) fn keep_keys_of_page(&mut self) {
        let screen = self.screen();
        self.key_holds.retain(|hold| hold.screen == screen);
    }

    /// Type a key a finger holds, as tapping it does. Shift and Ctrl held
    /// by other fingers go with it and stay on after it, where a tap of
    /// theirs lasts one key.
    fn strike(&mut self, action: Action, now: u64) -> Vec<Effect> {
        // A key typed while another finger is on a field changes what the
        // field holds: that finger puts the cursor nowhere more.
        self.field = None;
        if matches!(self.drag, Drag::Caret { .. }) {
            self.drag = Drag::Held;
        }
        let mut fx = self.activate(action, now);
        self.keep_keys_of_page();
        for k in 0..self.key_holds.len() {
            if let KeyStage::Modifier { was, .. } = self.key_holds[k].stage {
                self.key_holds[k].stage = KeyStage::Modifier { was, chorded: true };
                fx.extend(self.set_modifier(self.key_holds[k].action, true, now));
            }
        }
        fx
    }

    /// `finger` came down at `x`, `y` on the key `action`, which answers in
    /// `rect` of the glass; `edge` is the screen edge it came down at while
    /// a swipe in from there goes back. The keys held before it give way:
    /// one still to type types now, so that keys come out in the order
    /// their fingers came down, and one repeating stops. Shift and Ctrl go
    /// on at once, for the keys other fingers type while they are held.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn key_touched(&mut self, finger: u32, action: Action, rect: Rect, x: f32, y: f32, edge: Option<bool>, now: u64) -> Vec<Effect> {
        let screen = self.screen();
        let mut waiting = Vec::new();
        for hold in &mut self.key_holds {
            match hold.stage {
                KeyStage::Waiting { .. } => {
                    hold.stage = KeyStage::Spent;
                    hold.edge = None;
                    waiting.push(hold.action);
                }
                KeyStage::Repeating { .. } => hold.stage = KeyStage::Spent,
                KeyStage::Modifier { .. } | KeyStage::Left | KeyStage::Spent => {}
            }
        }
        let mut fx = Vec::new();
        for held in waiting {
            fx.extend(self.strike(held, now));
        }
        // A key typed may have left the page, and the key under the finger
        // with it.
        if self.screen() != screen {
            return fx;
        }
        let stage = match self.modifier_on(action) {
            Some(was) => {
                fx.extend(self.touch_feedback(HapticScene::Key, false));
                fx.extend(self.set_modifier(action, true, now));
                KeyStage::Modifier { was, chorded: false }
            }
            None => KeyStage::Waiting { repeat: repeats(action).then_some(now + REPEAT_DELAY_MS) },
        };
        self.key_holds.push(KeyHold { finger, action, rect, screen, x, y, edge, stage });
        fx
    }

    /// The finger on the key at `k` slid off it, or went on to swipe: the
    /// key comes to nothing, and one repeating stops. Shift or Ctrl goes
    /// back to how it stood before the finger, or off if a key was typed
    /// with it.
    pub(super) fn key_left(&mut self, k: usize, now: u64) -> Vec<Effect> {
        let hold = &mut self.key_holds[k];
        let (action, stage) = (hold.action, std::mem::replace(&mut hold.stage, KeyStage::Spent));
        hold.edge = None;
        match stage {
            KeyStage::Modifier { was, chorded } => self.set_modifier(action, was && !chorded, now),
            KeyStage::Waiting { .. } | KeyStage::Left => {
                hold.stage = KeyStage::Left;
                Vec::new()
            }
            KeyStage::Repeating { .. } | KeyStage::Spent => Vec::new(),
        }
    }

    /// The finger on the key at `k` lifted: a key still to type types.
    /// Shift or Ctrl that went with another finger's key goes off; lifted
    /// with none typed, it has turned over, as a tap of it does.
    pub(super) fn key_lifted(&mut self, k: usize, now: u64) -> Vec<Effect> {
        let hold = self.key_holds.remove(k);
        match hold.stage {
            KeyStage::Waiting { .. } => self.strike(hold.action, now),
            KeyStage::Modifier { was, chorded } => self.set_modifier(hold.action, !was && !chorded, now),
            KeyStage::Repeating { .. } | KeyStage::Left | KeyStage::Spent => Vec::new(),
        }
    }

    /// When a key held next types again.
    pub(super) fn key_repeat_due(&self) -> Option<u64> {
        self.key_holds
            .iter()
            .filter_map(|hold| match hold.stage {
                KeyStage::Waiting { repeat } => repeat,
                KeyStage::Repeating { next } => Some(next),
                KeyStage::Modifier { .. } | KeyStage::Left | KeyStage::Spent => None,
            })
            .min()
    }

    /// A key that repeats, held long enough, types, and again every
    /// [`REPEAT_MS`] from then on.
    pub(super) fn repeat_key(&mut self, now: u64) -> Vec<Effect> {
        self.keep_keys_of_page();
        let due = self.key_holds.iter().position(|hold| match hold.stage {
            KeyStage::Waiting { repeat } => repeat.is_some_and(|at| now >= at),
            KeyStage::Repeating { next } => now >= next,
            KeyStage::Modifier { .. } | KeyStage::Left | KeyStage::Spent => false,
        });
        let Some(k) = due else { return Vec::new() };
        let hold = &mut self.key_holds[k];
        hold.stage = KeyStage::Repeating { next: now + REPEAT_MS };
        // A key that has typed no longer gives way to a swipe in from the
        // edge.
        hold.edge = None;
        let action = hold.action;
        self.strike(action, now)
    }

    /// The text of the field a finger on `action` is on, as the page
    /// drawn shows it.
    pub(super) fn field_of(&self, action: Action) -> Option<widgets::TextBox> {
        let fields = &self.frame.as_ref()?.fields;
        fields.iter().find(|(of, _)| *of == action).map(|(_, field)| field.clone())
    }

    /// The line the keyboard types into, where `field` was drawn holding
    /// a line as long: the one a finger on it moves the cursor of.
    fn line_of(&mut self, field: &widgets::TextBox) -> Option<&mut Line> {
        self.typing().filter(|line| field.holds(line))
    }

    /// The cursor of the field the keyboard types into moved: it shows
    /// where it now stands, lit, above the keyboard, which stays as drawn.
    fn caret_moved(&mut self) {
        self.edits += 1;
        let t = self.theme();
        self.refresh_rows(0, (t.m.h as f32 - widgets::keyboard_height(&t)).floor() as u32);
    }

    /// A finger tapped `field`, which the keyboard types into, at page
    /// width `x`: the cursor goes between the characters nearest there.
    pub(super) fn put_caret(&mut self, field: &widgets::TextBox, x: f32) {
        if let Some(line) = self.line_of(field) {
            field.put(line, x);
            self.caret_moved();
        }
    }

    /// A finger dragging along `field` is at page width `x`: the cursor
    /// follows it, and past an end of the field with text out of sight
    /// there it moves on at `next`.
    pub(super) fn drag_caret(&mut self, field: widgets::TextBox, x: f32, next: u64) -> Drag {
        let Some(line) = self.line_of(&field) else { return Drag::Held };
        field.put(line, x);
        let past = field.past(line, x);
        self.caret_moved();
        Drag::Caret { field, x, past, next }
    }

    /// The cursor a finger holds past an end of its field moves on a
    /// character through the text out of sight there.
    pub(super) fn creep_caret(&mut self, now: u64) {
        let Drag::Caret { field, x, past: Some(back), .. } = std::mem::replace(&mut self.drag, Drag::Held) else {
            unreachable!("only a cursor held past its field's end moves on")
        };
        let Some(line) = self.line_of(&field) else { return };
        field.creep(line, back);
        let past = field.past(line, x);
        self.caret_moved();
        self.drag = Drag::Caret { field, x, past, next: now + CARET_CREEP_MS };
    }

    /// The fingers on keys let them go, with nothing more coming of them:
    /// the panel no longer shows their page.
    pub(super) fn let_keys_go(&mut self) {
        self.key_holds.clear();
        self.show_held();
    }

    /// The keys fingers rest on, the choice of a list open over the page a
    /// finger holds, and the control of the editor or terminal page one
    /// holds, show held down: what is newly held or let go is drawn again.
    pub(super) fn show_held(&mut self) {
        self.keep_keys_of_page();
        let shown = is_key;
        let typing = self.key_holds.iter().filter(|hold| !matches!(hold.stage, KeyStage::Left | KeyStage::Spent) && shown(hold.action));
        let mut held: Vec<Action> = typing.map(|hold| hold.action).collect();
        match self.drag {
            Drag::Press {
                action: Some(choice @ (Action::PickSecurity(_) | Action::TickEntries | Action::NewFolder | Action::NewFile | Action::Sort(_) | Action::ToggleHidden | Action::PickText(_) | Action::Edit(EditPart::Do(_)) | Action::Term(TermPart::Do(_)))),
                ..
            } => held.push(choice),
            Drag::Thumb { .. } if self.screen() == Screen::Terminal => held.push(Action::Term(TermPart::Thumb)),
            Drag::Thumb { .. } => held.push(Action::Edit(EditPart::Thumb)),
            _ => {}
        }
        if held == self.state.held {
            return;
        }
        let was = std::mem::replace(&mut self.state.held, held);
        self.dirty = true;
        // Only the rows of what is let go and what is held change; a round
        // button of the bar is laid over the page, which stays. A list
        // open from a round button stands on the glass, and is drawn again
        // with the rows of the page under its choice.
        let scroll = self.top().1;
        let held = &self.state.held;
        let changed = was.iter().filter(|a| !held.contains(a)).chain(held.iter().filter(|a| !was.contains(a)));
        let rects: Option<Vec<Rect>> = self.frame.as_ref().and_then(|fr| {
            let of_page = |a: &Action| fr.hits.iter().filter(|h| h.action == *a).map(|h| h.rect).collect::<Vec<Rect>>();
            let of_list = |a: &Action| fr.menu.as_ref()?.hits.iter().find(|h| h.action == *a).map(|h| Rect { y: h.rect.y + scroll, ..h.rect });
            let in_bar = |a: &Action| fr.buttons.iter().any(|button| button.action == *a);
            let all: Vec<Vec<Rect>> = changed.filter(|a| !in_bar(a)).map(|a| of_list(a).map_or_else(|| of_page(a), |rect| vec![rect])).collect();
            (!all.iter().any(Vec::is_empty)).then(|| all.concat())
        });
        match rects {
            Some(rects) => rects.into_iter().for_each(|r| self.refresh_rows(r.y.floor() as u32, (r.y + r.h).ceil() as u32)),
            None => self.refresh(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::*;

    /// `finger` comes down on the control doing `action`.
    fn down(app: &mut App, f: &Fonts, i: &DeviceInfo, finger: u32, action: Action, now: u64) -> Vec<Effect> {
        let (x, y) = spot(app, f, i, action);
        app.touch(Touch::Down(finger, x, y), f, now)
    }

    /// `finger` taps the control doing `action`.
    fn tap_with(app: &mut App, f: &Fonts, i: &DeviceInfo, finger: u32, action: Action, now: u64) -> Vec<Effect> {
        let mut fx = down(app, f, i, finger, action, now);
        fx.extend(app.touch(Touch::Up(finger), f, now));
        fx
    }

    fn key(ch: char) -> Action {
        Action::Type(Cap::Char(ch))
    }

    /// The terminal, its shell running.
    fn terminal(f: &Fonts, i: &DeviceInfo) -> App {
        let mut app = App::new(Screen::Settings, W, H, PPD);
        tap(&mut app, f, i, Action::Open(Screen::Terminal));
        let (rows, cols) = app.term_size(f);
        app.term_started(rows, cols);
        app
    }

    /// The editor on a file holding `text`, its start tapped: the cursor
    /// is there, and the keyboard is up.
    fn editing(f: &Fonts, i: &DeviceInfo, text: &[u8]) -> App {
        let mut app = App::new(Screen::Files, W, H, PPD);
        app.set_files("/tmp".into(), Ok(vec![entry("a.txt", FileKind::File)]), LISTED);
        app.text_opened(f, "/tmp/a.txt".into(), Ok(Some(text.to_vec())), 0);
        tap_text(&mut app, f, i, 0, 0.0, 0);
        app
    }

    fn edit_key(key: EditKey) -> Action {
        Action::Edit(EditPart::Key(key))
    }

    fn cursor(app: &App) -> (usize, usize) {
        app.state.editor.as_ref().expect("a file is open").cursor()
    }

    #[test]
    fn a_key_held_on_either_side_of_the_space_bar_is_drawn() {
        let (f, i) = (fonts(), info());
        let mut app = editing(&f, &i, b"a");
        app.state.layer = Layer::Symbols;
        app.refresh();
        check_drawn(&mut app, &f, &i, 1000);
        for (k, ch) in [',', '?', '.', '7'].into_iter().enumerate() {
            let at = 2000 + 100 * k as u64;
            down(&mut app, &f, &i, 0, key(ch), at);
            check_drawn(&mut app, &f, &i, at + 10);
            app.touch(Touch::Up(0), &f, at + 50);
            check_drawn(&mut app, &f, &i, at + 60);
        }
    }

    #[test]
    fn detailed_feedback_taps_once_for_a_typed_key_and_stays_quiet_when_muted() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Search, &f, &i);
        app.enable_detailed_haptics();
        assert!(down(&mut app, &f, &i, 0, key('a'), 0).is_empty());
        assert_eq!(app.touch(Touch::Up(0), &f, 10), [Effect::HapticScene(HapticScene::Key)]);
        app.state.vibrate = false;
        assert!(tap_with(&mut app, &f, &i, 0, key('b'), 20).is_empty());
        assert_eq!(app.state.search, "ab");
    }

    #[test]
    fn two_fingers_type_their_keys_in_the_order_they_came_down() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Search, &f, &i);
        down(&mut app, &f, &i, 0, key('a'), 0);
        assert_eq!(app.state.search, "", "a key types as its finger lifts");
        assert_eq!(app.state.keys_held(), [Cap::Char('a')]);
        down(&mut app, &f, &i, 1, key('b'), 10);
        assert_eq!(app.state.search, "a", "or as the next finger comes down");
        assert_eq!(app.state.keys_held(), [Cap::Char('b')], "typed, the first key no longer shows held");
        app.touch(Touch::Up(1), &f, 20);
        assert_eq!(app.state.search, "ab");
        app.touch(Touch::Up(0), &f, 30);
        assert_eq!(app.state.search, "ab", "the first finger lifting types nothing again");
        assert_eq!(app.state.held, []);

        // Each finger comes down before the other lifts.
        down(&mut app, &f, &i, 0, key('c'), 40);
        down(&mut app, &f, &i, 1, key('d'), 50);
        app.touch(Touch::Up(0), &f, 60);
        down(&mut app, &f, &i, 0, key('e'), 70);
        app.touch(Touch::Up(1), &f, 80);
        down(&mut app, &f, &i, 1, key('f'), 90);
        app.touch(Touch::Up(1), &f, 100);
        app.touch(Touch::Up(0), &f, 110);
        assert_eq!(app.state.search, "abcdef");
        assert!(app.key_holds.is_empty() && app.finger.is_none());
    }

    #[test]
    fn every_key_a_finger_rests_on_is_drawn_held() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Search, &f, &i);
        let mut c = Canvas::new(W, H);
        let grey = |app: &mut App, c: &mut Canvas, ch: char, now: u64| {
            let rect = app.frame(&f, &i).hits.iter().find(|h| h.action == key(ch)).expect("the key is on the page").rect;
            app.compose(c, &f, &i, "12:00", now);
            // Clear of the letter, in the key's corner.
            grey_at(c, rect.x + rect.w * 0.2, rect.y + rect.h * 0.2)
        };
        let rest = grey(&mut app, &mut c, 'a', 900);
        down(&mut app, &f, &i, 0, Action::Type(Cap::Shift), 1000);
        down(&mut app, &f, &i, 1, key('b'), 1100);
        app.touch(Touch::Up(1), &f, 1280);
        down(&mut app, &f, &i, 1, key('a'), 1300);
        assert_eq!(app.state.keys_held(), [Cap::Shift, Cap::Char('a')]);
        assert!(grey(&mut app, &mut c, 'a', 1400) < rest, "the letter under the second finger");
        assert_eq!(grey(&mut app, &mut c, 's', 1400), rest, "and not the one beside it");
        app.touch(Touch::Up(1), &f, 1500);
        assert_eq!(grey(&mut app, &mut c, 'a', 1600), rest, "let go, it is as it was");
        assert_eq!(app.state.keys_held(), [Cap::Shift]);
    }

    #[test]
    fn three_fingers_down_together_type_all_three_keys_once() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Search, &f, &i);
        down(&mut app, &f, &i, 0, key('a'), 0);
        down(&mut app, &f, &i, 1, key('b'), 0);
        down(&mut app, &f, &i, 2, key('c'), 0);
        assert_eq!(app.state.search, "ab");
        app.touch(Touch::Up(0), &f, 10);
        app.touch(Touch::Up(2), &f, 20);
        app.touch(Touch::Up(1), &f, 30);
        assert_eq!(app.state.search, "abc");
    }

    #[test]
    fn shift_held_goes_with_every_key_another_finger_types() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Search, &f, &i);
        let shift = Action::Type(Cap::Shift);
        down(&mut app, &f, &i, 0, shift, 0);
        assert_eq!(app.state.layer, Layer::Shifted, "on as the finger comes down");
        tap_with(&mut app, &f, &i, 1, key('a'), 10);
        assert_eq!(app.state.layer, Layer::Shifted, "and on after a key");
        tap_with(&mut app, &f, &i, 1, key('b'), 20);
        assert_eq!(app.state.search, "AB");
        app.touch(Touch::Up(0), &f, 30);
        assert_eq!(app.state.layer, Layer::Letters, "off once let go");
        tap(&mut app, &f, &i, key('c'));
        assert_eq!(app.state.search, "ABc");

        // Tapped, it lasts one letter, and a second tap takes it back.
        tap(&mut app, &f, &i, shift);
        assert_eq!(app.state.layer, Layer::Shifted);
        type_text(&mut app, &f, &i, "de");
        assert_eq!(app.state.search, "ABcDe");
        tap(&mut app, &f, &i, shift);
        tap(&mut app, &f, &i, shift);
        assert_eq!(app.state.layer, Layer::Letters);

        // Held while already on, it goes off when let go after a key.
        tap(&mut app, &f, &i, shift);
        down(&mut app, &f, &i, 0, shift, 40);
        tap_with(&mut app, &f, &i, 1, key('f'), 50);
        assert_eq!(app.state.layer, Layer::Shifted);
        app.touch(Touch::Up(0), &f, 60);
        assert_eq!(app.state.layer, Layer::Letters);
        assert_eq!(app.state.search, "ABcDeF");
    }

    #[test]
    fn shift_slid_off_stands_as_it_did_before_the_finger() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Search, &f, &i);
        let shift = Action::Type(Cap::Shift);
        let (x, y) = spot(&mut app, &f, &i, shift);
        app.touch(Touch::Down(0, x, y), &f, 0);
        assert_eq!(app.state.layer, Layer::Shifted);
        app.touch(Touch::Move(0, x + 600.0, y), &f, 10);
        assert_eq!(app.state.layer, Layer::Letters);
        app.touch(Touch::Up(0), &f, 20);
        assert_eq!(app.state.layer, Layer::Letters);
        assert_eq!(app.state.search, "");
    }

    #[test]
    fn ctrl_held_goes_with_every_key_another_finger_types() {
        let (f, i) = (fonts(), info());
        let mut app = terminal(&f, &i);
        let ctrl = Action::Term(TermPart::Key(TermKey::Ctrl));
        assert!(down(&mut app, &f, &i, 0, ctrl, 0).is_empty());
        assert!(app.term.as_ref().unwrap().ctrl, "on as the finger comes down");
        assert_eq!(tap_with(&mut app, &f, &i, 1, key('c'), 10), vec![Effect::TermInput(vec![0x03])]);
        assert_eq!(tap_with(&mut app, &f, &i, 1, key('d'), 20), vec![Effect::TermInput(vec![0x04])]);
        assert!(app.touch(Touch::Up(0), &f, 30).is_empty());
        assert!(!app.term.as_ref().unwrap().ctrl, "off once let go");
        assert_eq!(tap(&mut app, &f, &i, key('l')), vec![Effect::TermInput(b"l".to_vec())]);

        // Tapped, it goes with one key.
        assert!(tap(&mut app, &f, &i, ctrl).is_empty());
        assert_eq!(tap(&mut app, &f, &i, key('c')), vec![Effect::TermInput(vec![0x03])]);
        assert_eq!(tap(&mut app, &f, &i, key('c')), vec![Effect::TermInput(b"c".to_vec())]);
    }

    #[test]
    fn backspace_held_erases_again_and_again_until_let_go() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Search, &f, &i);
        type_text(&mut app, &f, &i, "abcdefgh");
        // The page has opened out of the home page's search bar and come
        // to rest.
        app.tick(900);
        app.compose(&mut Canvas::new(W, H), &f, &i, "12:00", 900);
        let backspace = Action::Type(Cap::Backspace);
        down(&mut app, &f, &i, 0, backspace, 1000);
        assert_eq!(app.state.search, "abcdefgh", "nothing goes as the finger comes down");
        assert_eq!(app.deadline(1000), Some(1000 + REPEAT_DELAY_MS), "time passes again when it is to erase");
        assert!(app.tick(1000 + REPEAT_DELAY_MS - 1).is_empty());
        assert_eq!(app.state.search, "abcdefgh");
        assert!(app.tick(1000 + REPEAT_DELAY_MS).is_empty(), "the motor stays still");
        assert_eq!(app.state.search, "abcdefg", "held long enough, it erases");
        assert_eq!(app.deadline(1000 + REPEAT_DELAY_MS), Some(1000 + REPEAT_DELAY_MS + REPEAT_MS));
        app.tick(1000 + REPEAT_DELAY_MS + REPEAT_MS - 1);
        assert_eq!(app.state.search, "abcdefg");
        app.tick(1000 + REPEAT_DELAY_MS + REPEAT_MS);
        app.tick(1000 + REPEAT_DELAY_MS + 2 * REPEAT_MS);
        assert_eq!(app.state.search, "abcde", "and again every {REPEAT_MS} ms");
        app.touch(Touch::Up(0), &f, 1000 + REPEAT_DELAY_MS + 2 * REPEAT_MS + 10);
        assert_eq!(app.state.search, "abcde", "let go, it has erased all it will");
        app.tick(5000);
        assert_eq!(app.state.search, "abcde");
        assert_eq!(app.key_repeat_due(), None);

        // Tapped, it erases once.
        down(&mut app, &f, &i, 0, backspace, 6000);
        app.touch(Touch::Up(0), &f, 6000 + REPEAT_DELAY_MS - 1);
        assert_eq!(app.state.search, "abcd");
        app.tick(9000);
        assert_eq!(app.state.search, "abcd");
    }

    #[test]
    fn an_arrow_held_is_sent_to_the_shell_again_and_again_until_the_finger_slides_off() {
        let (f, i) = (fonts(), info());
        let mut app = terminal(&f, &i);
        let left = vec![Effect::TermInput(b"\x1b[D".to_vec())];
        let (x, y) = spot(&mut app, &f, &i, Action::Term(TermPart::Key(TermKey::Left)));
        assert!(app.touch(Touch::Down(0, x, y), &f, 1000).is_empty());
        assert_eq!(app.tick(1000 + REPEAT_DELAY_MS), left);
        assert_eq!(app.tick(1000 + REPEAT_DELAY_MS + REPEAT_MS), left);
        // The finger wavers on the key, and keeps it.
        assert!(app.touch(Touch::Move(0, x + 4.0, y - 4.0), &f, 1000 + REPEAT_DELAY_MS + REPEAT_MS + 10).is_empty());
        assert_eq!(app.tick(1000 + REPEAT_DELAY_MS + 2 * REPEAT_MS), left);
        // Off the key, it stops, and coming back does not start it again.
        assert!(app.touch(Touch::Move(0, x, y - 400.0), &f, 1000 + REPEAT_DELAY_MS + 2 * REPEAT_MS + 10).is_empty());
        assert_eq!(app.key_repeat_due(), None);
        assert!(app.tick(3000).is_empty());
        assert!(app.touch(Touch::Move(0, x, y), &f, 3010).is_empty());
        assert!(app.tick(4000).is_empty());
        assert!(app.touch(Touch::Up(0), &f, 4010).is_empty());
        assert_eq!(app.top().1, 0.0, "and the finger scrolled nothing");
    }

    #[test]
    fn the_editors_arrows_held_move_the_cursor_on_and_on() {
        let (f, i) = (fonts(), info());
        let mut app = editing(&f, &i, b"echo hi\necho ho\n");
        assert_eq!(cursor(&app), (0, 0));
        down(&mut app, &f, &i, 0, edit_key(EditKey::Right), 1000);
        app.tick(1000 + REPEAT_DELAY_MS);
        app.tick(1000 + REPEAT_DELAY_MS + REPEAT_MS);
        app.tick(1000 + REPEAT_DELAY_MS + 2 * REPEAT_MS);
        assert_eq!(cursor(&app), (0, 3));
        app.touch(Touch::Up(0), &f, 1000 + REPEAT_DELAY_MS + 2 * REPEAT_MS + 10);
        assert_eq!(cursor(&app), (0, 3), "let go after repeating, it moves no further");
        tap_at(&mut app, &f, &i, edit_key(EditKey::Down), 3000);
        assert_eq!(cursor(&app), (1, 3), "tapped, an arrow moves once");
        down(&mut app, &f, &i, 0, edit_key(EditKey::Left), 4000);
        app.tick(4000 + REPEAT_DELAY_MS);
        app.tick(4000 + REPEAT_DELAY_MS + REPEAT_MS);
        app.touch(Touch::Up(0), &f, 4000 + REPEAT_DELAY_MS + REPEAT_MS + 10);
        assert_eq!(cursor(&app), (1, 1));
        // The editor's backspace repeats too.
        tap_at(&mut app, &f, &i, edit_key(EditKey::Right), 5000);
        tap_at(&mut app, &f, &i, edit_key(EditKey::Right), 5010);
        tap_at(&mut app, &f, &i, edit_key(EditKey::Right), 5020);
        down(&mut app, &f, &i, 0, Action::Type(Cap::Backspace), 6000);
        app.tick(6000 + REPEAT_DELAY_MS);
        app.tick(6000 + REPEAT_DELAY_MS + REPEAT_MS);
        app.touch(Touch::Up(0), &f, 6000 + REPEAT_DELAY_MS + REPEAT_MS + 10);
        assert_eq!(ed(&app).text(), "echo hi\nec ho\n");
        // So do the key that takes away what is after the cursor, and the
        // keys that take changes back and make them again.
        down(&mut app, &f, &i, 0, edit_key(EditKey::Delete), 7000);
        app.tick(7000 + REPEAT_DELAY_MS);
        app.tick(7000 + REPEAT_DELAY_MS + REPEAT_MS);
        app.touch(Touch::Up(0), &f, 7000 + REPEAT_DELAY_MS + REPEAT_MS + 10);
        assert_eq!(ed(&app).text(), "echo hi\neco\n");
        down(&mut app, &f, &i, 0, edit_key(EditKey::Undo), 8000);
        app.tick(8000 + REPEAT_DELAY_MS);
        app.tick(8000 + REPEAT_DELAY_MS + REPEAT_MS);
        app.touch(Touch::Up(0), &f, 8000 + REPEAT_DELAY_MS + REPEAT_MS + 10);
        assert_eq!(ed(&app).text(), "echo hi\necho ho\n", "what was deleted and what was erased are both back");
        assert_eq!(app.state.held, [], "and no key shows held once let go");
    }

    #[test]
    fn the_editors_keys_show_held_and_two_fingers_type_them_in_turn() {
        let (f, i) = (fonts(), info());
        let mut app = editing(&f, &i, b"ab\ncd\n");
        down(&mut app, &f, &i, 0, edit_key(EditKey::Down), 1000);
        assert_eq!(app.state.held, [edit_key(EditKey::Down)], "a key of the editor's rows shows held like the keyboard's");
        assert_eq!(cursor(&app), (0, 0), "and does its work as the finger lifts");
        down(&mut app, &f, &i, 1, key('x'), 1010);
        assert_eq!(cursor(&app), (1, 0), "or as the next finger comes down");
        app.touch(Touch::Up(0), &f, 1020);
        app.touch(Touch::Up(1), &f, 1030);
        assert_eq!(ed(&app).text(), "ab\nxcd\n");
    }

    #[test]
    fn a_key_repeating_stops_as_another_finger_comes_down_on_a_key() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Search, &f, &i);
        type_text(&mut app, &f, &i, "abcdef");
        down(&mut app, &f, &i, 0, Action::Type(Cap::Backspace), 1000);
        app.tick(1000 + REPEAT_DELAY_MS);
        assert_eq!(app.state.search, "abcde");
        down(&mut app, &f, &i, 1, key('x'), 1000 + REPEAT_DELAY_MS + 10);
        app.tick(3000);
        assert_eq!(app.state.search, "abcde", "nothing more is erased");
        app.touch(Touch::Up(1), &f, 3010);
        app.touch(Touch::Up(0), &f, 3020);
        assert_eq!(app.state.search, "abcdex");

        // One not yet repeating erases once, before the other key types.
        down(&mut app, &f, &i, 0, Action::Type(Cap::Backspace), 4000);
        down(&mut app, &f, &i, 1, key('y'), 4100);
        assert_eq!(app.state.search, "abcde");
        app.tick(6000);
        app.touch(Touch::Up(0), &f, 6010);
        app.touch(Touch::Up(1), &f, 6020);
        assert_eq!(app.state.search, "abcdey");
    }

    #[test]
    fn a_key_held_comes_to_nothing_once_its_page_is_left_or_the_panel_goes_dark() {
        let (f, i) = (fonts(), info());
        let mut app = terminal(&f, &i);
        down(&mut app, &f, &i, 0, Action::Term(TermPart::Key(TermKey::Left)), 1000);
        app.key(Key::Back, 1100);
        assert_ne!(app.screen(), Screen::Terminal);
        assert!(app.tick(1000 + REPEAT_DELAY_MS).is_empty(), "nothing is sent from another page");
        assert_eq!(app.key_repeat_due(), None);
        assert!(app.touch(Touch::Up(0), &f, 2000).is_empty());

        let mut app = opened(Screen::Search, &f, &i);
        down(&mut app, &f, &i, 0, key('a'), 1000);
        app.sleep(1100);
        assert_eq!(app.state.held, [], "no key shows held on the page lit again");
        app.wake(5000);
        app.touch(Touch::Up(0), &f, 9000);
        assert_eq!(app.state.search, "");
    }

    #[test]
    fn a_finger_on_the_page_leaves_the_keys_to_other_fingers() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Search, &f, &i);
        // The first finger rests above the keyboard, clear of any control.
        let top = app.frame(&f, &i).hits.iter().filter(|h| is_key(h.action)).map(|h| h.rect.y).fold(f32::MAX, f32::min);
        let (x, y) = (W as f32 / 2.0, top - 200.0);
        assert!(app.frame(&f, &i).hit(x, y).is_none());
        app.touch(Touch::Down(0, x, y), &f, 0);
        assert_eq!(app.finger, Some(0));
        tap_with(&mut app, &f, &i, 1, key('h'), 10);
        tap_with(&mut app, &f, &i, 2, key('i'), 20);
        assert_eq!(app.state.search, "hi");
        assert!(matches!(app.drag, Drag::Press { .. }), "and is still followed");
        app.touch(Touch::Up(0), &f, 30);
        assert_eq!(app.state.search, "hi");
    }

    #[test]
    fn a_swipe_in_from_the_edge_over_a_key_goes_back_and_types_nothing() {
        let (f, i) = (fonts(), info());
        let mut app = terminal(&f, &i);
        let (_, y) = spot(&mut app, &f, &i, key('q'));
        assert!(app.touch(Touch::Down(0, 10.0, y), &f, 0).is_empty());
        assert_eq!(app.key_holds.len(), 1, "the finger came down on a key");
        assert!(app.touch(Touch::Move(0, 90.0, y + 5.0), &f, 8).is_empty());
        assert!(app.key_holds.is_empty() && matches!(app.drag, Drag::Edge { .. }));
        app.touch(Touch::Move(0, 320.0, y + 10.0), &f, 16);
        let fx = app.touch(Touch::Up(0), &f, 24);
        assert!(fx.iter().all(|e| !matches!(e, Effect::TermInput(_))), "the key was not typed: {fx:?}");
        assert_eq!(app.screen(), Screen::Settings);

        // Shift at the edge, which went on under the finger, goes back off.
        let mut app = opened(Screen::Search, &f, &i);
        let (_, y) = spot(&mut app, &f, &i, Action::Type(Cap::Shift));
        app.touch(Touch::Down(0, 10.0, y), &f, 0);
        assert_eq!(app.state.layer, Layer::Shifted);
        app.touch(Touch::Move(0, 90.0, y), &f, 8);
        assert_eq!(app.state.layer, Layer::Letters);
        app.touch(Touch::Move(0, 320.0, y), &f, 16);
        app.touch(Touch::Up(0), &f, 24);
        assert_eq!(app.screen(), Screen::Home);

        // A key that has begun to repeat is past giving way to the swipe.
        let mut app = terminal(&f, &i);
        app.term_output(b"\x1b[?1049h");
        let last = Action::Term(TermPart::Key(TermKey::PageDown));
        let (x, y) = spot(&mut app, &f, &i, last);
        let edge = W as f32 - 50.0;
        assert!(app.frame(&f, &i).hit(edge, y).is_some_and(|h| h.action == last), "the key reaches the edge: {x}");
        app.touch(Touch::Down(0, edge, y), &f, 1000);
        assert_eq!(app.tick(1000 + REPEAT_DELAY_MS), vec![Effect::TermInput(b"\x1b[6~".to_vec())]);
        app.touch(Touch::Move(0, edge - 90.0, y), &f, 1000 + REPEAT_DELAY_MS + 10);
        assert!(!matches!(app.drag, Drag::Edge { .. }));
        app.touch(Touch::Move(0, edge - 600.0, y), &f, 1000 + REPEAT_DELAY_MS + 20);
        app.touch(Touch::Up(0), &f, 1000 + REPEAT_DELAY_MS + 30);
        assert_eq!(app.screen(), Screen::Terminal);
    }

    #[test]
    fn a_second_finger_does_not_disturb_the_page_scrolling_under_the_first() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Settings, W, H, PPD);
        let (x, y) = spot(&mut app, &f, &i, Action::Toggle(Switch::Vibrate));
        app.touch(Touch::Down(0, x, y), &f, 0);
        app.touch(Touch::Move(0, x, y - 100.0), &f, 10);
        assert_eq!(app.top().1, 100.0);
        // The second finger lands on a switch, drags and lifts.
        let (x1, y1) = spot(&mut app, &f, &i, Action::Toggle(Switch::Vibrate));
        app.touch(Touch::Down(1, x1, y1), &f, 20);
        app.touch(Touch::Move(1, x1, y1 + 300.0), &f, 30);
        assert_eq!(app.top().1, 100.0);
        assert!(app.touch(Touch::Up(1), &f, 40).is_empty());
        assert!(app.state.vibrate, "it works no control");
        assert!(matches!(app.drag, Drag::Scroll { .. }), "the first finger still scrolls");
        app.touch(Touch::Move(0, x, y - 300.0), &f, 50);
        assert_eq!(app.top().1, 300.0);
        app.touch(Touch::Up(0), &f, 500);
        assert_eq!(app.top().1, 300.0);
        assert_eq!(app.finger, None);
    }

    #[test]
    fn a_second_finger_does_not_move_a_slider_or_a_knob_held_by_the_first() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Settings, W, H, PPD);
        let track = app.frame(&f, &i).hits.iter().find(|h| h.action == Action::Slider(Slider::Brightness)).unwrap().rect;
        let y = track.centre().1 - app.top().1;
        let at = |part: f32| track.x + track.h / 2.0 + (track.w - track.h) * part;
        app.touch(Touch::Down(0, at(0.25), y), &f, 0);
        app.touch(Touch::Down(1, at(0.9), y), &f, 10);
        app.touch(Touch::Move(1, at(0.6), y), &f, 20);
        app.touch(Touch::Up(1), &f, 30);
        assert!((app.panel(30).unwrap() - brightness_at(0.25)).abs() < 1e-5, "the slider stays under the first finger");
        app.touch(Touch::Move(0, at(0.75), y), &f, 40);
        app.touch(Touch::Up(0), &f, 50);
        assert_eq!(app.state.brightness, brightness_at(0.75));

        let mut app = App::new(Screen::Reboot, W, H, PPD);
        tap(&mut app, &f, &i, Action::RebootTarget(3));
        let track = app.frame(&f, &i).hits.iter().find(|h| h.action == Action::Confirm(Confirm::Reboot)).unwrap().rect;
        let y = track.centre().1;
        app.touch(Touch::Down(0, track.x + track.h / 2.0, y), &f, 0);
        app.touch(Touch::Move(0, track.x + track.w / 2.0, y), &f, 10);
        let half = app.state.confirm;
        app.touch(Touch::Down(1, track.x + track.h / 2.0, y), &f, 20);
        app.touch(Touch::Move(1, track.x + track.h, y), &f, 30);
        assert!(app.touch(Touch::Up(1), &f, 40).is_empty());
        assert_eq!(app.state.confirm, half, "the knob stays under the first finger");
        app.touch(Touch::Move(0, track.x + track.w, y), &f, 50);
        assert_eq!(app.touch(Touch::Up(0), &f, 60), vec![Effect::Reboot(Target::Bootloader)]);
    }

    #[test]
    fn a_second_finger_does_not_end_a_swipe_back_or_tap_a_row() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Reboot, &f, &i);
        app.touch(Touch::Down(0, 10.0, 1600.0), &f, 0);
        app.touch(Touch::Move(0, 90.0, 1605.0), &f, 8);
        tap_with(&mut app, &f, &i, 1, Action::RebootTarget(3), 12);
        assert_eq!(app.state.reboot, 0, "the row under the second finger is not chosen");
        assert!(matches!(app.drag, Drag::Edge { .. }));
        app.touch(Touch::Move(0, 320.0, 1610.0), &f, 16);
        app.touch(Touch::Up(0), &f, 24);
        assert_eq!(app.screen(), Screen::Home);

        // A row held by the first finger opens as that finger lifts.
        let (x, y) = spot(&mut app, &f, &i, Action::Open(Screen::Backup));
        app.touch(Touch::Down(0, x, y), &f, 5000);
        tap_with(&mut app, &f, &i, 1, Action::Open(Screen::Reboot), 5010);
        assert_eq!(app.screen(), Screen::Home);
        app.touch(Touch::Up(0), &f, 5020);
        assert_eq!(app.screen(), Screen::Backup);
    }

    #[test]
    fn a_second_finger_joins_no_dot_to_a_pattern() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Decrypt, W, H, PPD);
        app.data_waiting(Some((0, Keys::Pattern)));
        let (cx, cy, span) = app.frame(&f, &i).pattern.expect("the grid is on the page");
        let dots = widgets::pattern_dots(cx, cy, span);
        let scroll = app.top().1;
        app.touch(Touch::Down(0, dots[0].0, dots[0].1 - scroll), &f, 0);
        app.touch(Touch::Move(0, dots[1].0, dots[1].1 - scroll), &f, 0);
        app.touch(Touch::Down(1, dots[8].0, dots[8].1 - scroll), &f, 0);
        app.touch(Touch::Move(1, dots[6].0, dots[6].1 - scroll), &f, 0);
        assert!(app.touch(Touch::Up(1), &f, 0).is_empty(), "the pattern is not sent as the second finger lifts");
        app.touch(Touch::Move(0, dots[4].0, dots[4].1 - scroll), &f, 0);
        app.touch(Touch::Move(0, dots[7].0, dots[7].1 - scroll), &f, 0);
        assert_eq!(app.touch(Touch::Up(0), &f, 0), vec![Effect::Unlock { user: 0, code: "1258".into() }]);
    }

    #[test]
    fn a_tap_on_a_field_puts_its_cursor_there_and_the_keys_type_and_erase_at_it() {
        let (f, i) = (fonts(), info());
        let mut app = in_sdcard(&f, &i);
        hold_entry(&mut app, &f, &i, 1);
        tap(&mut app, &f, &i, Action::RenameEntry);
        assert_eq!((app.state.new_name.as_str(), app.state.new_name.caret()), ("a.zip", 5), "the cursor starts after the name");
        let name = app.state.new_name.clone();
        let (x, y) = place(&mut app, &f, &i, Action::Caret, &name, 1);
        let blinks = app.edits;
        app.touch(Touch::Down(0, x + 2.0, y), &f, 1000);
        assert_eq!(app.state.new_name.caret(), 5, "a finger down moves nothing yet");
        app.touch(Touch::Up(0), &f, 1050);
        assert_eq!(app.state.new_name.caret(), 1, "lifted, the cursor stands where it was");
        assert!(app.edits > blinks, "and shows at once");
        check_drawn(&mut app, &f, &i, 1100);
        type_text(&mut app, &f, &i, "bc");
        assert_eq!((app.state.new_name.as_str(), app.state.new_name.caret()), ("abc.zip", 3));
        tap(&mut app, &f, &i, Action::Type(Cap::Backspace));
        assert_eq!((app.state.new_name.as_str(), app.state.new_name.caret()), ("ab.zip", 2));
        check_drawn(&mut app, &f, &i, 1200);
        // Left of the text is its start, where nothing is before the
        // cursor to erase; right of it is its end.
        let field = app.frame(&f, &i).fields[0].1.clone();
        let (left, right) = (field.rect.x + 2.0, field.rect.x + field.rect.w - 2.0);
        app.touch(Touch::Down(0, left, y), &f, 2000);
        app.touch(Touch::Up(0), &f, 2050);
        tap(&mut app, &f, &i, Action::Type(Cap::Backspace));
        assert_eq!((app.state.new_name.as_str(), app.state.new_name.caret()), ("ab.zip", 0));
        app.touch(Touch::Down(0, right, y), &f, 3000);
        app.touch(Touch::Up(0), &f, 3050);
        assert_eq!(app.state.new_name.caret(), 6);
        let rename = Effect::Rename { path: "/sdcard/a.zip".into(), name: "ab.zip".into() };
        assert_eq!(tap(&mut app, &f, &i, Action::Type(Cap::Enter)), vec![rename]);
    }

    #[test]
    fn a_finger_sliding_along_a_field_takes_the_cursor_and_moves_a_long_line_under_it() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Search, &f, &i);
        let text = "0123456789".repeat(8);
        app.state.search = text.as_str().into();
        app.refresh();
        let field = app.frame(&f, &i).fields[0].1.clone();
        let line = app.state.search.clone();
        let (x, y) = place(&mut app, &f, &i, Action::Caret, &line, 70);
        let first = (0..=80).find(|&k| place_shows(&field, &line, k)).expect("the line shows its end");
        assert!(first > 10, "the field is too narrow for the line: it shows from character {first}");
        // Sliding inside the field, the cursor follows and the line stays.
        app.touch(Touch::Down(0, x, y), &f, 1000);
        let to = field.at(&line, first + 5);
        app.touch(Touch::Move(0, to, y), &f, 1020);
        assert_eq!((app.state.search.caret(), app.state.search.first()), (first + 5, first));
        assert!(matches!(app.drag, Drag::Caret { past: None, .. }), "within the field nothing is timed");
        check_drawn(&mut app, &f, &i, 1030);
        // Held left of the field, it moves back a character every so often.
        app.touch(Touch::Move(0, field.x - 30.0, y), &f, 1040);
        assert_eq!(app.state.search.caret(), first, "at the first character shown");
        // The first is due a while after the finger began to slide.
        let due = 1020 + CARET_CREEP_MS;
        assert!(matches!(app.drag, Drag::Caret { past: Some(true), next, .. } if next == due), "with more before it, it is timed");
        assert!(app.deadline(1040).is_some_and(|at| at <= due), "and the app asks to be woken by then");
        app.tick(due - 1);
        assert_eq!(app.state.search.caret(), first, "not before it is due");
        app.tick(due);
        app.tick(due + CARET_CREEP_MS);
        app.tick(due + 2 * CARET_CREEP_MS);
        assert_eq!((app.state.search.caret(), app.state.search.first()), (first - 3, first - 3), "the line comes back under the finger");
        check_drawn(&mut app, &f, &i, due + 2 * CARET_CREEP_MS);
        // Held right of it, it moves on through what follows.
        let shown = app.frame(&f, &i).fields[0].1.clone();
        let line = app.state.search.clone();
        let last = (first - 3..=80).rev().find(|&k| place_shows(&shown, &line, k)).expect("the field shows the cursor");
        assert!(last < 80, "the line's end is out of sight again");
        app.touch(Touch::Move(0, field.x + field.room + 30.0, y), &f, 2000);
        assert_eq!(app.state.search.caret(), last, "at the last character shown");
        app.tick(2000 + CARET_CREEP_MS);
        app.tick(2000 + 2 * CARET_CREEP_MS);
        assert_eq!(app.state.search.caret(), last + 2);
        check_drawn(&mut app, &f, &i, 2000 + 2 * CARET_CREEP_MS);
        // Let go, it stays, and the keys type there.
        app.touch(Touch::Up(0), &f, 3000);
        app.tick(4000);
        assert_eq!(app.state.search.caret(), last + 2, "let go, it moves no further");
        tap(&mut app, &f, &i, key('x'));
        assert_eq!(app.state.search.chars().nth(last + 2), Some('x'));
        assert_eq!(app.state.search.count(), 81);
    }

    /// Whether `field` shows the place before character `k` of `line`.
    fn place_shows(field: &widgets::TextBox, line: &Line, k: usize) -> bool {
        let (mut start, mut end) = (line.clone(), line.clone());
        field.put(&mut start, -1e6);
        field.put(&mut end, 1e6);
        (start.caret()..=end.caret()).contains(&k)
    }

    #[test]
    fn a_key_typed_while_a_finger_slides_along_the_field_lets_the_cursor_go() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Search, &f, &i);
        app.state.search = "partition".into();
        app.refresh();
        let line = app.state.search.clone();
        let (x, y) = place(&mut app, &f, &i, Action::Caret, &line, 8);
        let (to, _) = place(&mut app, &f, &i, Action::Caret, &line, 4);
        app.touch(Touch::Down(0, x, y), &f, 0);
        app.touch(Touch::Move(0, to, y), &f, 10);
        assert_eq!(app.state.search.caret(), 4);
        tap_with(&mut app, &f, &i, 1, key('s'), 20);
        assert_eq!((app.state.search.as_str(), app.state.search.caret()), ("partsition", 5), "the key types where the cursor was taken");
        app.touch(Touch::Move(0, x, y), &f, 30);
        app.touch(Touch::Up(0), &f, 40);
        assert_eq!(app.state.search.caret(), 5, "the finger still down moves it no more");
        // The button that clears the field still answers over the text.
        tap(&mut app, &f, &i, Action::ClearSearch);
        assert_eq!((app.state.search.as_str(), app.state.search.caret()), ("", 0));
    }

    #[test]
    fn a_tap_on_one_of_two_fields_types_into_it_from_where_the_finger_was() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.state.wlan = Some(Wlan { power: Power::On, networks: Vec::new(), joined: None });
        app.act(Action::Open(Screen::Wlan), 0);
        tap(&mut app, &f, &i, Action::AddNetwork);
        type_text(&mut app, &f, &i, "home");
        tap(&mut app, &f, &i, Action::ChooseSecurity);
        tap(&mut app, &f, &i, Action::PickSecurity(Security::Psk));
        let adding = |app: &App| app.state.adding.clone().expect("the page adds a network");
        // The password shows as dots, and its cursor counts them.
        tap(&mut app, &f, &i, Action::TypeInto(Field::Password));
        assert_eq!(adding(&app).field, Field::Password);
        type_text(&mut app, &f, &i, "abcdefgh");
        let password = app.state.password.clone();
        tap_place(&mut app, &f, &i, Action::TypeInto(Field::Password), &password.masked(), 3, 1000);
        assert_eq!((adding(&app).field, app.state.password.caret()), (Field::Password, 3));
        type_text(&mut app, &f, &i, "z");
        assert_eq!(app.state.password, "abczdefgh");
        check_drawn(&mut app, &f, &i, 1100);
        // A tap on the other field types into that one, at the finger.
        let name = adding(&app).name;
        tap_place(&mut app, &f, &i, Action::TypeInto(Field::Name), &name, 2, 2000);
        assert_eq!((adding(&app).field, adding(&app).name.caret()), (Field::Name, 2));
        type_text(&mut app, &f, &i, "x");
        assert_eq!((adding(&app).name.as_str(), app.state.password.as_str()), ("hoxme", "abczdefgh"));
        assert_eq!(app.state.password.caret(), 4, "the field left keeps its cursor");
        check_drawn(&mut app, &f, &i, 2100);
        // Sliding along the field not typed into takes the keyboard to it.
        let password = app.state.password.clone();
        let (x, y) = place(&mut app, &f, &i, Action::TypeInto(Field::Password), &password.masked(), 8);
        let (to, _) = place(&mut app, &f, &i, Action::TypeInto(Field::Password), &password.masked(), 1);
        app.touch(Touch::Down(0, x, y), &f, 3000);
        app.touch(Touch::Move(0, to, y), &f, 3020);
        app.touch(Touch::Up(0), &f, 3040);
        assert_eq!((adding(&app).field, app.state.password.caret()), (Field::Password, 1));
        check_drawn(&mut app, &f, &i, 3100);
    }

    #[test]
    fn the_fields_that_name_a_backup_take_the_cursor_where_they_are_tapped() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Backup, &f, &i);
        app.data_waiting(None);
        tap(&mut app, &f, &i, Action::NameBackup(BackupField::Name));
        type_text(&mut app, &f, &i, "stock");
        tap(&mut app, &f, &i, Action::TypeIntoBackup(BackupField::Note));
        type_text(&mut app, &f, &i, "rooted");
        let naming = |app: &App| app.state.naming.clone().expect("the page names a backup");
        let name = naming(&app).name;
        tap_place(&mut app, &f, &i, Action::TypeIntoBackup(BackupField::Name), &name, 0, 1000);
        type_text(&mut app, &f, &i, "my");
        tap(&mut app, &f, &i, Action::Type(Cap::Space));
        assert_eq!((naming(&app).field, naming(&app).name.as_str(), naming(&app).name.caret()), (BackupField::Name, "my stock", 3));
        let note = naming(&app).note;
        tap_place(&mut app, &f, &i, Action::TypeIntoBackup(BackupField::Note), &note, 4, 2000);
        tap(&mut app, &f, &i, Action::Type(Cap::Backspace));
        assert_eq!((naming(&app).field, naming(&app).note.as_str()), (BackupField::Note, "rooed"));
        check_drawn(&mut app, &f, &i, 2100);
        assert!(tap(&mut app, &f, &i, Action::Type(Cap::Enter)).is_empty());
        assert_eq!((app.state.backup_name.as_deref(), app.state.backup_note.as_deref()), (Some("my stock"), Some("rooed")));
    }

    #[test]
    fn a_finger_coming_down_under_the_number_of_one_never_seen_to_lift_starts_afresh() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Search, &f, &i);
        down(&mut app, &f, &i, 0, key('a'), 0);
        down(&mut app, &f, &i, 0, key('b'), 10);
        app.touch(Touch::Up(0), &f, 20);
        assert_eq!(app.state.search, "b", "the key of the finger that vanished is not typed");
        assert!(app.key_holds.is_empty());
    }
}
