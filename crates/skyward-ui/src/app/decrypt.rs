//! The decrypt page: where the data partition stands, and the control a
//! user's screen lock is answered with.

use super::*;

/// What work that needs the data partition is told while it is being
/// opened.
pub const DATA_OPENING: Text = texts::toast::DATA_OPENING;

/// What work on the data partition is told once it has been erased whole.
pub const DATA_ERASED: Text = texts::data::ERASED;

/// What work on internal storage is told before the data partition is
/// decrypted.
pub const DECRYPT_FIRST: Text = texts::toast::DECRYPT_FIRST;

/// Which control answers a user's screen lock, by the kind of lock it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Keys {
    Pattern,
    Digits,
    Letters,
}

/// Where the data partition stands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Data {
    /// Not opened; the decrypt page opens it as it shows.
    #[default]
    Closed,
    /// Being opened as far as it opens with nothing a user knows, which is
    /// also when each user's screen lock is read.
    Opening,
    /// Open, with this user's own files waiting on their screen lock,
    /// answered with `keys`; `checking` while what they entered is checked.
    Locked { user: u32, keys: Keys, checking: bool },
    /// Open, every user's own files with it.
    Open,
    /// Not opened, and why.
    Failed(String),
    /// Erased whole: nothing opens until the system makes it afresh, as it
    /// next starts.
    Erased,
}

impl Data {
    /// Whether the owner's internal storage can be read: the partition is
    /// open, and so are the owner's own files, which open first.
    pub fn storage_open(&self) -> bool {
        match self {
            Data::Open => true,
            // The owner is user 0.
            Data::Locked { user, .. } => *user != 0,
            _ => false,
        }
    }
}

/// Why what a user entered at their screen lock did not open their own
/// files, as [`App::unlock_failed`] is told it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NotUnlocked {
    /// The phone's secure hardware does not recognise it, and takes the
    /// next try at once.
    Wrong,
    /// The secure hardware takes no further try yet: for this many
    /// milliseconds, where it told how long.
    HeldOff(Option<u64>),
    /// Anything else, in its own words.
    Failed(String),
}

/// How the phone's secure hardware turned down the last try at the screen
/// lock the decrypt page asks for, which the page says under its title.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TurnedDown {
    /// What was entered is not the user's: said until they start to enter
    /// it again.
    Wrong,
    /// No further try is taken for a while the hardware did not tell the
    /// length of: said until they start to enter it again.
    Later,
    /// No further try is taken until `until`, on the clock of
    /// [`App::tick`]: the page counts the `left` seconds down, and its
    /// control takes nothing meanwhile.
    Wait { until: u64, left: u64 },
}

impl TurnedDown {
    /// No further try is taken for `left` milliseconds from `now`.
    fn wait(left: u64, now: u64) -> TurnedDown {
        TurnedDown::Wait { until: now + left, left: left.div_ceil(1000) }
    }
}

/// How long a pattern the secure hardware turned down stays on the grid,
/// in the colour of what went wrong, before the grid is wiped.
pub(super) const WRONG_PATTERN_MS: u64 = 1200;

impl App {
    /// The data partition is open: every user's own files with it, or
    /// those of `waiting`, the user and the control their screen lock is
    /// answered with, still closed.
    pub fn data_waiting(&mut self, waiting: Option<(u32, Keys)>) {
        self.state.data = match waiting {
            Some((user, keys)) => Data::Locked { user, keys, checking: false },
            None => Data::Open,
        };
        self.state.code.clear();
        self.state.pattern.clear();
        self.state.turned_down = None;
        self.pattern_wipe = None;
        self.refresh();
    }

    /// The data partition did not open, and why.
    pub fn data_failed(&mut self, why: String) {
        self.state.data = Data::Failed(why);
        self.refresh();
    }

    /// What the user entered did not open their own files, and the page
    /// asks again. Turned down by the phone's secure hardware, the page
    /// says so under its title in the user's language, a pattern drawn
    /// shows as wrong for a moment, and a wait the hardware told the
    /// length of is counted down, with nothing entered meanwhile. Any other
    /// failure is shown as it says itself.
    pub fn unlock_failed(&mut self, why: NotUnlocked, now: u64) {
        if let Some(access) = &mut self.state.access {
            access.checking = false;
        }
        if let Data::Locked { checking, .. } = &mut self.state.data {
            *checking = false;
        }
        let refused = match why {
            NotUnlocked::Wrong => TurnedDown::Wrong,
            NotUnlocked::HeldOff(None | Some(0)) => TurnedDown::Later,
            NotUnlocked::HeldOff(Some(left)) => TurnedDown::wait(left, now),
            NotUnlocked::Failed(why) => {
                self.state.pattern.clear();
                self.refresh();
                self.report(&why, now);
                return;
            }
        };
        self.state.turned_down = Some(refused);
        self.pattern_wipe = (!self.state.pattern.is_empty()).then_some(now + WRONG_PATTERN_MS);
        self.refresh();
    }

    /// The phone's secure hardware takes no try at the screen lock asked
    /// for for another `left` milliseconds: what the runtime kept of a
    /// wait the hardware told the length of, told again as the recovery
    /// starts and as the phone wakes from a sleep the clock of
    /// [`App::tick`] stood still in. The page counts down from there; with
    /// none left, a wait it was counting is over.
    pub fn held_off(&mut self, left: u64, now: u64) {
        if self.state.access.is_none() && !matches!(self.state.data, Data::Locked { .. }) {
            return;
        }
        let refused = match (left, self.state.turned_down) {
            (0, Some(TurnedDown::Wait { .. })) => None,
            (0, said) => said,
            _ => Some(TurnedDown::wait(left, now)),
        };
        if refused != self.state.turned_down {
            self.state.turned_down = refused;
            self.redraw_lock();
        }
    }

    /// Whether the screen lock asked for takes what is entered: not while
    /// a try is checked, nor while the secure hardware holds off further
    /// ones for a time the page counts down.
    pub(super) fn lock_takes(&self) -> bool {
        let ready = match self.state.access {
            Some(access) => !access.checking && access.prompt != Prompt::Unreadable,
            None => matches!(self.state.data, Data::Locked { checking: false, .. }),
        };
        ready && !matches!(self.state.turned_down, Some(TurnedDown::Wait { .. }))
    }

    /// The user starts to enter their screen lock again: what the page
    /// said of the try before goes, and with it a pattern turned down that
    /// still shows.
    pub(super) fn entering(&mut self) {
        if !matches!(self.state.turned_down, Some(TurnedDown::Wrong | TurnedDown::Later)) {
            return;
        }
        self.state.turned_down = None;
        self.pattern_wipe = None;
        self.state.pattern.clear();
        // A pattern is traced on the page as it is drawn, so its page
        // stays: the words over the grid are drawn again, and the grid.
        let t = self.theme();
        match self.frame.as_ref().and_then(|fr| fr.pattern) {
            Some((_, cy, span)) => {
                self.refresh_rows(0, (cy - widgets::pattern_reach(&t, span)).floor() as u32);
                self.repaint_pattern(&t);
            }
            None => self.redraw_lock(),
        }
    }

    /// Let time pass at the screen lock: a pattern turned down is wiped
    /// once it has shown long enough, and a wait counts down to its end.
    pub(super) fn tick_lock(&mut self, now: u64) {
        if self.pattern_wipe.is_some_and(|at| now >= at) {
            self.pattern_wipe = None;
            self.state.pattern.clear();
            self.redraw_lock();
        }
        if let Some(TurnedDown::Wait { until, left }) = self.state.turned_down {
            let now_left = until.saturating_sub(now).div_ceil(1000);
            if now_left != left {
                self.state.turned_down = (now_left > 0).then_some(TurnedDown::Wait { until, left: now_left });
                self.redraw_lock();
            }
        }
    }

    /// When the screen lock next changes on its own: a pattern turned down
    /// is wiped, or the wait counted on the page shown is a second
    /// shorter.
    pub(super) fn lock_deadline(&self) -> Option<u64> {
        let counted = match self.state.turned_down {
            Some(TurnedDown::Wait { until, left }) if self.display_on && self.screen() == Screen::Decrypt => Some(until.saturating_sub((left - 1) * 1000)),
            _ => None,
        };
        [self.pattern_wipe, counted].into_iter().flatten().min()
    }

    /// What the decrypt page says of the screen lock changed: draw the
    /// page again where it is the one shown.
    fn redraw_lock(&mut self) {
        if self.screen() == Screen::Decrypt {
            self.refresh();
        }
    }

    /// Open the data partition, the decrypt page saying so meanwhile.
    pub(super) fn open_data(&mut self) -> Vec<Effect> {
        self.state.data = Data::Opening;
        self.refresh();
        vec![Effect::OpenData]
    }

    /// Send what was entered at the screen lock of the user whose own
    /// files wait. A code typed is taken as it is sent, so its dots clear
    /// while it is checked; a pattern drawn stays on the grid meanwhile.
    /// Nothing more is entered until it has been checked.
    pub(super) fn unlock(&mut self, code: String) -> Vec<Effect> {
        if let Some(access) = &mut self.state.access {
            access.checking = true;
            self.clear_answer();
            return vec![Effect::Answer(Answer(code.into()))];
        }
        let Data::Locked { user, keys, .. } = self.state.data else { unreachable!("only a screen lock waiting takes what is entered") };
        self.state.data = Data::Locked { user, keys, checking: true };
        self.refresh();
        vec![Effect::Unlock { user, code }]
    }

    /// Add the dot under the finger to the pattern being drawn.
    pub(super) fn trace(&mut self, t: &Theme, x: f32, y: f32) {
        let Some((cx, cy, span)) = self.frame.as_ref().and_then(|fr| fr.pattern) else { return };
        self.entering();
        let reach = t.m.dp(widgets::PATTERN_REACH_DP);
        let dots = widgets::pattern_dots(cx, cy, span);
        if let Some(i) = dots.iter().position(|&(dx, dy)| (dx - x).hypot(dy - y) < reach) {
            self.join(t, i);
        }
    }

    /// Join dot `i` to the pattern being drawn, after the dot it passes
    /// straight over on its way from the last one, as the system's pattern
    /// lock joins that one too. A dot joined once is not joined again.
    pub(super) fn join(&mut self, t: &Theme, i: usize) {
        let drawn = &mut self.state.pattern;
        if drawn.contains(&i) {
            return;
        }
        if let Some(&last) = drawn.last() {
            let (row, col) = ((last / 3) as i32, (last % 3) as i32);
            let (rows, cols) = ((i / 3) as i32 - row, (i % 3) as i32 - col);
            // Two rows or columns away, and not a knight's move.
            let row = if rows.abs() == 2 && cols.abs() != 1 { row + rows.signum() } else { row };
            let col = if cols.abs() == 2 && rows.abs() != 1 { col + cols.signum() } else { col };
            let over = (row * 3 + col) as usize;
            if !drawn.contains(&over) {
                drawn.push(over);
            }
        }
        drawn.push(i);
        self.repaint_pattern(t);
    }

    pub(super) fn repaint_pattern(&mut self, t: &Theme) {
        let Some(fr) = self.frame.as_mut() else { return };
        let Some((cx, cy, span)) = fr.pattern else { return };
        let r = widgets::pattern_reach(t, span);
        fr.canvas.fill_rect(cx - r, cy - r, r * 2.0, r * 2.0, t.pal.bg);
        widgets::pattern_lock(&mut fr.canvas, t, cx, cy, span, &self.state.pattern, self.state.turned_down.is_some());
        self.layer = None;
        self.dirty = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::*;

    /// Whether the page shows a key of the keypad or keyboard to tap.
    fn keys_shown(app: &mut App, f: &Fonts, i: &DeviceInfo) -> bool {
        app.frame(f, i).hits.iter().any(|h| matches!(h.action, Action::Type(_)))
    }

    #[test]
    fn the_decrypt_page_opens_the_partition_and_then_asks_with_the_users_own_control() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Home, W, H, PPD);
        assert_eq!(tap(&mut app, &f, &i, Action::Open(Screen::Decrypt)), vec![Effect::OpenData], "no swipe first");
        assert_eq!(app.state.data, Data::Opening);
        assert!(!keys_shown(&mut app, &f, &i) && app.frame(&f, &i).pattern.is_none(), "nothing to answer yet");
        app.data_waiting(Some((0, Keys::Pattern)));
        assert!(app.frame(&f, &i).pattern.is_some(), "the owner set a pattern, so the grid shows");
        app.data_waiting(Some((0, Keys::Digits)));
        assert!(keys_shown(&mut app, &f, &i), "for a code, the keypad");
        app.key(Key::Back, 0);
        assert!(tap(&mut app, &f, &i, Action::Open(Screen::Decrypt)).is_empty(), "open already, it is not opened again");
        let mut first = App::new(Screen::Decrypt, W, H, PPD);
        assert_eq!(first.arrive(), vec![Effect::OpenData], "a recovery that starts on the page opens it as well");
    }

    #[test]
    fn leaving_the_decrypt_page_goes_back_to_where_it_was_opened_from() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Decrypt, &f, &i);
        tap(&mut app, &f, &i, Action::Skip);
        assert_eq!((app.screen(), app.stack.len()), (Screen::Home, 1), "back on the home page, with no other behind it");
        let mut first = App::new(Screen::Decrypt, W, H, PPD);
        first.arrive();
        tap(&mut first, &f, &i, Action::Skip);
        assert_eq!((first.screen(), first.stack.len()), (Screen::Home, 1), "a recovery that started on the page goes on to the home page");
    }

    #[test]
    fn the_code_typed_on_the_keypad_is_sent_once_and_checked_before_more_is_taken() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Decrypt, W, H, PPD);
        app.data_waiting(Some((0, Keys::Digits)));
        for ch in "1234".chars() {
            tap(&mut app, &f, &i, Action::Type(Cap::Char(ch)));
        }
        assert_eq!(app.state.code, "1234");
        tap(&mut app, &f, &i, Action::Type(Cap::Backspace));
        assert_eq!(app.state.code, "123");
        let fx = tap(&mut app, &f, &i, Action::Type(Cap::Enter));
        assert_eq!(fx, vec![Effect::Unlock { user: 0, code: "123".into() }]);
        assert_eq!(app.state.code, "", "what was typed is gone once it is sent");
        assert_eq!(app.state.data, Data::Locked { user: 0, keys: Keys::Digits, checking: true });
        assert!(!keys_shown(&mut app, &f, &i), "nothing more is taken while it is checked");
        app.unlock_failed(NotUnlocked::Failed("KeyMint is not running".into()), 0);
        assert!(keys_shown(&mut app, &f, &i), "not opened, it is asked for again");
        assert_eq!(app.toast.as_ref().map(|t| t.0.as_str()), Some("KeyMint is not running"), "with why, as the failure says itself");
        assert_eq!((app.deadline(0), app.state.turned_down), (Some(TOAST_MS), None));
        app.data_waiting(None);
        assert_eq!(app.state.data, Data::Open);
    }

    /// The colour of the page drawn at (`x`, `y`).
    fn ink(app: &mut App, f: &Fonts, i: &DeviceInfo, x: f32, y: f32) -> Rgba {
        let px = &app.whole_frame(f, i).canvas.data[(y as usize * W as usize + x as usize) * 4..][..3];
        Rgba::rgb(px[0], px[1], px[2])
    }

    /// Draw the pattern through `dots` with a finger, and lift it.
    fn draw(app: &mut App, f: &Fonts, i: &DeviceInfo, dots: &[usize], now: u64) -> Vec<Effect> {
        let (cx, cy, span) = app.frame(f, i).pattern.expect("the grid takes a pattern");
        let at = widgets::pattern_dots(cx, cy, span);
        let scroll = app.top().1;
        app.touch(Touch::Down(0, at[dots[0]].0, at[dots[0]].1 - scroll), f, now);
        for &k in &dots[1..] {
            app.touch(Touch::Move(0, at[k].0, at[k].1 - scroll), f, now);
        }
        app.touch(Touch::Up(0), f, now)
    }

    #[test]
    fn the_recovery_grid_joins_each_dot_once_without_opening_data() {
        let (f, i) = (fonts(), info());
        let mut app = App::access(W, H, PPD, Prompt::Start, Keys::Pattern);
        let effects = draw(&mut app, &f, &i, &[0, 2, 0, 8], 0);
        assert!(matches!(&effects[..], [Effect::Answer(answer)] if answer.0.as_str() == "12369"));
        assert!(app.state.pattern.is_empty());
        assert_eq!(app.state.data, Data::Closed);
    }

    #[test]
    fn a_code_the_secure_hardware_turns_down_is_said_wrong_until_another_is_begun() {
        let (f, i) = (fonts(), info());
        for (keys, first, next) in [(Keys::Digits, '1', '2'), (Keys::Letters, 'q', 'w')] {
            let mut app = App::new(Screen::Decrypt, W, H, PPD);
            app.data_waiting(Some((0, keys)));
            tap(&mut app, &f, &i, Action::Type(Cap::Char(first)));
            tap(&mut app, &f, &i, Action::Type(Cap::Enter));
            // Whether the line under the title is written in the colour of
            // what went wrong.
            let said = |app: &mut App| {
                let t = app.theme();
                let rows = (t.m.dp(150.0) as usize * W as usize * 4)..(t.m.dp(182.0) as usize * W as usize * 4);
                let danger = [t.pal.danger.r, t.pal.danger.g, t.pal.danger.b, 255];
                app.whole_frame(&f, &i).canvas.data[rows].as_chunks::<4>().0.contains(&danger)
            };
            assert!(!said(&mut app));
            app.unlock_failed(NotUnlocked::Wrong, 1000);
            assert_eq!(app.state.turned_down, Some(TurnedDown::Wrong));
            assert!(app.toast.is_none(), "the page says it, and no message over it");
            assert!(said(&mut app), "under the title, in the colour of what went wrong");
            app.tick(1000 + 60_000);
            assert!(said(&mut app) && keys_shown(&mut app, &f, &i), "it stays, and the code is asked for again");
            tap_at(&mut app, &f, &i, Action::Type(Cap::Char(next)), 61_000);
            assert_eq!((app.state.turned_down, app.state.code.clone()), (None, next.to_string()), "gone once another is begun");
            assert!(!said(&mut app));
        }
    }

    #[test]
    fn a_pattern_stays_on_the_grid_while_it_is_checked_and_shows_wrong_for_a_moment_once_turned_down() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Decrypt, W, H, PPD);
        app.data_waiting(Some((0, Keys::Pattern)));
        let (cx, cy, span) = app.frame(&f, &i).pattern.expect("the grid is on the page");
        let first = widgets::pattern_dots(cx, cy, span)[0];
        let t = app.theme();
        assert_eq!(draw(&mut app, &f, &i, &[0, 1, 4, 7], 0), vec![Effect::Unlock { user: 0, code: "1258".into() }]);
        assert_eq!(app.state.pattern, [0, 1, 4, 7]);
        assert_eq!(ink(&mut app, &f, &i, first.0, first.1), t.pal.accent, "as it was drawn, while it is checked");
        app.unlock_failed(NotUnlocked::Wrong, 1000);
        assert_eq!((app.state.turned_down, app.state.pattern.as_slice()), (Some(TurnedDown::Wrong), &[0, 1, 4, 7][..]));
        assert_eq!(ink(&mut app, &f, &i, first.0, first.1), t.pal.danger, "turned down, in the colour of what went wrong");
        assert_eq!(app.deadline(1000), Some(1000 + WRONG_PATTERN_MS));
        app.tick(1000 + WRONG_PATTERN_MS - 1);
        assert_eq!(app.state.pattern, [0, 1, 4, 7]);
        app.tick(1000 + WRONG_PATTERN_MS);
        assert!(app.state.pattern.is_empty(), "then the grid is wiped");
        assert_eq!(app.state.turned_down, Some(TurnedDown::Wrong), "and the page goes on saying so");
        assert_eq!(ink(&mut app, &f, &i, first.0, first.1), t.pal.value);
        assert_eq!(draw(&mut app, &f, &i, &[2, 5, 8, 7], 5000), vec![Effect::Unlock { user: 0, code: "3698".into() }]);
        assert_eq!(app.state.turned_down, None, "until another is begun");
    }

    #[test]
    fn a_pattern_begun_over_one_turned_down_starts_from_an_empty_grid() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Decrypt, W, H, PPD);
        app.data_waiting(Some((0, Keys::Pattern)));
        draw(&mut app, &f, &i, &[0, 1, 4, 7], 0);
        app.unlock_failed(NotUnlocked::Wrong, 1000);
        let (cx, cy, span) = app.frame(&f, &i).pattern.expect("the grid takes another at once");
        let dots = widgets::pattern_dots(cx, cy, span);
        let t = app.theme();
        app.touch(Touch::Down(0, dots[8].0, dots[8].1), &f, 1100);
        assert_eq!((app.state.turned_down, app.state.pattern.as_slice(), app.pattern_wipe), (None, &[8][..], None));
        assert_eq!(ink(&mut app, &f, &i, dots[8].0, dots[8].1), t.pal.accent);
        assert_eq!(ink(&mut app, &f, &i, dots[0].0, dots[0].1), t.pal.value, "the one turned down is off the grid");
        app.touch(Touch::Move(0, dots[5].0, dots[5].1), &f, 1200);
        app.tick(1000 + WRONG_PATTERN_MS);
        assert_eq!(app.state.pattern, [8, 5], "and the wipe it waited for leaves the new one alone");
    }

    #[test]
    fn the_keys_begin_a_pattern_anew_over_one_turned_down() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Decrypt, W, H, PPD);
        app.data_waiting(Some((0, Keys::Pattern)));
        draw(&mut app, &f, &i, &[0, 1, 2, 5], 0);
        app.unlock_failed(NotUnlocked::Wrong, 1000);
        app.frame(&f, &i);
        light_on(&mut app, &f, &i, Stop::Dot(5));
        assert!(press(&mut app, Key::Power, 1100).is_empty(), "the last dot of the one turned down does not send it again");
        assert_eq!((app.state.turned_down, app.state.pattern.as_slice()), (None, &[5][..]));
    }

    #[test]
    fn a_wait_the_secure_hardware_asks_for_is_counted_down_with_nothing_entered_meanwhile() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Decrypt, W, H, PPD);
        app.data_waiting(Some((0, Keys::Digits)));
        tap(&mut app, &f, &i, Action::Type(Cap::Char('1')));
        tap(&mut app, &f, &i, Action::Type(Cap::Enter));
        app.unlock_failed(NotUnlocked::HeldOff(Some(29_001)), 1000);
        assert_eq!(app.state.turned_down, Some(TurnedDown::Wait { until: 30_001, left: 30 }));
        assert!(!keys_shown(&mut app, &f, &i), "the keypad takes nothing");
        assert!(app.act(Action::Type(Cap::Char('5')), 1500).is_empty() && app.state.code.is_empty(), "nor does a key let go late");
        assert_eq!(app.deadline(1000), Some(1001), "the count next changes as a whole second is left");
        app.tick(1001);
        assert_eq!(app.state.turned_down, Some(TurnedDown::Wait { until: 30_001, left: 29 }));
        assert_eq!(app.deadline(1001), Some(2001));
        app.tick(30_000);
        assert_eq!(app.state.turned_down, Some(TurnedDown::Wait { until: 30_001, left: 1 }));
        assert!(!keys_shown(&mut app, &f, &i));
        app.tick(30_001);
        assert_eq!(app.state.turned_down, None, "the wait over, the page asks as before");
        assert!(keys_shown(&mut app, &f, &i));
        tap_at(&mut app, &f, &i, Action::Type(Cap::Char('5')), 30_100);
        assert_eq!(app.state.code, "5");
    }

    #[test]
    fn a_grid_held_off_takes_no_pattern_from_a_finger_or_the_keys() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Decrypt, W, H, PPD);
        app.data_waiting(Some((0, Keys::Pattern)));
        draw(&mut app, &f, &i, &[0, 1, 4, 7], 0);
        app.unlock_failed(NotUnlocked::HeldOff(Some(30_000)), 1000);
        let fr = app.frame(&f, &i);
        assert!(fr.pattern.is_none() && fr.hits.iter().all(|h| h.action != Action::Pattern));
        assert_eq!(app.state.pattern, [0, 1, 4, 7], "the pattern turned down shows for its moment");
        app.tick(1000 + WRONG_PATTERN_MS);
        assert!(app.state.pattern.is_empty());
        app.frame(&f, &i);
        for k in 0..4 {
            press(&mut app, Key::VolumeDown, 3000 + k * 100);
            let on = lit(&mut app, &f, &i);
            assert!(matches!(on, Some(Stop::Hit(Action::Skip) | Stop::Back)), "the keys find only the ways off the page, and are on {on:?}");
        }
        app.tick(31_000);
        app.frame(&f, &i);
        light_on(&mut app, &f, &i, Stop::Dot(8));
        assert_eq!(draw(&mut app, &f, &i, &[2, 5, 8, 7], 32_000), vec![Effect::Unlock { user: 0, code: "3698".into() }]);
    }

    #[test]
    fn a_wait_goes_on_while_the_page_is_left_and_is_right_when_it_is_opened_again() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Decrypt, &f, &i);
        app.data_waiting(Some((0, Keys::Digits)));
        tap(&mut app, &f, &i, Action::Type(Cap::Char('1')));
        tap(&mut app, &f, &i, Action::Type(Cap::Enter));
        app.unlock_failed(NotUnlocked::HeldOff(Some(30_000)), 1000);
        tap_at(&mut app, &f, &i, Action::Skip, 2000);
        assert_eq!(app.screen(), Screen::Home);
        assert!(app.deadline(2000).is_none_or(|at| at > 3000), "off the page, nothing is drawn again for the count");
        app.tick(11_000);
        tap_at(&mut app, &f, &i, Action::Open(Screen::Decrypt), 11_000);
        assert_eq!(app.state.turned_down, Some(TurnedDown::Wait { until: 31_000, left: 20 }));
        assert!(!keys_shown(&mut app, &f, &i));
        tap_at(&mut app, &f, &i, Action::Skip, 12_000);
        app.tick(40_000);
        tap_at(&mut app, &f, &i, Action::Open(Screen::Decrypt), 40_000);
        assert_eq!(app.state.turned_down, None);
        assert!(keys_shown(&mut app, &f, &i), "over while away, the page asks as before");
    }

    #[test]
    fn a_wait_the_runtime_kept_is_counted_from_what_is_left_of_it() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Decrypt, W, H, PPD);
        app.held_off(20_000, 0);
        assert_eq!(app.state.turned_down, None, "no screen lock is asked for yet");
        app.data_waiting(Some((0, Keys::Letters)));
        app.held_off(20_000, 5000);
        assert_eq!(app.state.turned_down, Some(TurnedDown::Wait { until: 25_000, left: 20 }), "a recovery started again");
        assert!(!keys_shown(&mut app, &f, &i));
        app.held_off(4500, 6000);
        assert_eq!(app.state.turned_down, Some(TurnedDown::Wait { until: 10_500, left: 5 }), "a phone that slept through part of it");
        app.held_off(0, 7000);
        assert_eq!(app.state.turned_down, None, "or through the rest of it");
        assert!(keys_shown(&mut app, &f, &i));
        app.state.turned_down = Some(TurnedDown::Wrong);
        app.held_off(0, 8000);
        assert_eq!(app.state.turned_down, Some(TurnedDown::Wrong), "which leaves what else the page says");
        app.held_off(3000, 8000);
        app.data_waiting(Some((10, Keys::Digits)));
        assert_eq!(app.state.turned_down, None, "the next user's screen lock is asked for afresh");
    }

    #[test]
    fn a_wait_of_no_told_length_is_said_until_another_try_is_begun() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Decrypt, W, H, PPD);
        app.data_waiting(Some((0, Keys::Digits)));
        tap(&mut app, &f, &i, Action::Type(Cap::Char('1')));
        tap(&mut app, &f, &i, Action::Type(Cap::Enter));
        app.unlock_failed(NotUnlocked::HeldOff(None), 1000);
        assert_eq!(app.state.turned_down, Some(TurnedDown::Later));
        assert!(keys_shown(&mut app, &f, &i), "with no end to count to, the keypad stays");
        tap_at(&mut app, &f, &i, Action::Type(Cap::Char('2')), 2000);
        assert_eq!(app.state.turned_down, None);
    }

    #[test]
    fn nothing_typed_is_not_sent() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Decrypt, W, H, PPD);
        app.data_waiting(Some((0, Keys::Digits)));
        assert!(tap(&mut app, &f, &i, Action::Type(Cap::Enter)).is_empty());
        assert_eq!(app.deadline(0), Some(TOAST_MS), "the page says to type one first");
    }

    #[test]
    fn a_pattern_is_sent_as_the_numbers_of_the_dots_it_joins() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Decrypt, W, H, PPD);
        app.data_waiting(Some((0, Keys::Pattern)));
        let (cx, cy, span) = app.frame(&f, &i).pattern.expect("the grid is on the page");
        let dots = widgets::pattern_dots(cx, cy, span);
        let scroll = app.top().1;
        app.touch(Touch::Down(0, dots[0].0, dots[0].1 - scroll), &f, 0);
        for &which in &[1usize, 4, 7] {
            app.touch(Touch::Move(0, dots[which].0, dots[which].1 - scroll), &f, 0);
        }
        let fx = app.touch(Touch::Up(0), &f, 0);
        assert_eq!(fx, vec![Effect::Unlock { user: 0, code: "1258".into() }], "the dots counted from one across the rows");
        assert_eq!(app.state.pattern, [0, 1, 4, 7], "it stays on the grid while it is checked");
        assert!(app.frame(&f, &i).hits.iter().all(|h| h.action != Action::Pattern), "nothing more is drawn meanwhile");
        app.data_waiting(None);
        assert!(app.state.pattern.is_empty(), "and goes once it opened the files");
    }

    #[test]
    fn a_pattern_too_short_to_be_one_is_not_sent() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Decrypt, W, H, PPD);
        app.data_waiting(Some((0, Keys::Pattern)));
        let (cx, cy, span) = app.frame(&f, &i).pattern.expect("the grid is on the page");
        let dots = widgets::pattern_dots(cx, cy, span);
        let scroll = app.top().1;
        app.touch(Touch::Down(0, dots[0].0, dots[0].1 - scroll), &f, 0);
        app.touch(Touch::Move(0, dots[1].0, dots[1].1 - scroll), &f, 0);
        let fx = app.touch(Touch::Up(0), &f, 0);
        assert!(fx.is_empty());
        assert_eq!(app.deadline(0), Some(TOAST_MS), "the page says how many dots it takes");
    }

    #[test]
    fn a_partition_that_did_not_open_says_why_and_is_tried_again() {
        let (f, i) = (fonts(), info());
        let mut app = App::new(Screen::Decrypt, W, H, PPD);
        app.arrive();
        app.data_failed("KeyMint is not running".into());
        assert_eq!(tap(&mut app, &f, &i, Action::OpenData), vec![Effect::OpenData]);
        assert_eq!(app.state.data, Data::Opening);
    }
}
