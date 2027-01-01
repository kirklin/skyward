//! Fingers and keys: what a touch on the glass and a key going down or
//! coming up do.

use super::*;

impl App {
    /// An existing cue uses the original click on phones without profiles.
    pub(super) fn touch_feedback(&self, scene: HapticScene, existing: bool) -> Option<Effect> {
        if !self.state.vibrate {
            return None;
        }
        if self.detailed_haptics { Some(Effect::HapticScene(scene)) } else { existing.then_some(Effect::Haptic) }
    }

    /// A control activated by the user, with feedback before its work starts.
    pub(super) fn activate(&mut self, action: Action, now: u64) -> Vec<Effect> {
        let scene = match action {
            Action::Back | Action::CloseSearch => Some(HapticScene::Back),
            Action::Toggle(_) | Action::MountToggle(_) | Action::TickEntry(_) | Action::TickAll => Some(HapticScene::Switch),
            action if typing::is_key(action) => Some(HapticScene::Key),
            Action::Slider(_) | Action::Pattern | Action::Confirm(_) => None,
            _ => Some(HapticScene::Click),
        };
        let mut fx = self.act(action, now);
        if let Some(cue) = scene.and_then(|scene| self.touch_feedback(scene, false)) {
            fx.insert(0, cue);
        }
        fx
    }

    /// Preview a new slider detent. On release include a detent skipped
    /// while moving too quickly for short pulses to be distinct.
    fn slider_feedback(&mut self, which: Slider, now: u64, released: bool) -> Option<Effect> {
        if !self.detailed_haptics {
            return self.touch_feedback(HapticScene::Slider, released && which == Slider::Vibration);
        }
        let cue = self.touch_feedback(HapticScene::Slider, false)?;
        let detent = (self.level(which) * 10.0).round() as u8;
        if self.slider_haptic.is_some_and(|(last, at)| last == detent || (!released && now.saturating_sub(at) < 80)) {
            return None;
        }
        self.slider_haptic = Some((detent, now));
        Some(cue)
    }

    pub fn touch(&mut self, mut ev: Touch, f: &Fonts, now: u64) -> Vec<Effect> {
        // A finger on the dark panel lights nothing, as on the phone's own
        // system, where the power key lights it.
        if !self.display_on {
            return Vec::new();
        }
        let finger = ev.finger();
        let down = matches!(ev, Touch::Down(..));
        // A finger coming down under the number of one never seen to lift
        // takes its place.
        if down {
            if self.finger == Some(finger) {
                self.finger = None;
                self.drag = Drag::Idle;
            }
            self.key_holds.retain(|hold| hold.finger != finger);
        }
        // A finger on the charging screen sends it away for the page, and
        // does nothing else until it lifts.
        if self.charge_shown() {
            match ev {
                Touch::Down(..) => {
                    self.dismiss_charging(now);
                    self.drag = Drag::Waking;
                    self.finger = Some(finger);
                }
                Touch::Up(_) if self.finger == Some(finger) => self.finger = None,
                Touch::Move(..) | Touch::Up(_) => {}
            }
            return Vec::new();
        }
        // A finger landing just after the panel lit only keeps it awake.
        if down && self.just_woke(now) {
            self.stir(now);
            if self.finger.is_none() {
                self.drag = Drag::Waking;
                self.finger = Some(finger);
            }
            return Vec::new();
        }
        // A finger on the glass puts the keys' light out, whatever a key
        // held down was doing comes to nothing, and a page sliding comes to
        // rest.
        if down {
            if self.keys {
                self.keys = false;
                self.adjusting = false;
                self.dirty = true;
            }
            self.drop_button();
            self.end_turn();
        }
        self.stir(now);
        self.keep_keys_of_page();
        // The page follows the first finger to come down off the keys; any
        // other finger only types.
        let leads = self.finger == Some(finger);
        let split = self.split_active();
        let sidebar_w = if split {
            let sp = self.split.as_mut().expect("split active");
            let sw = sp.sidebar_w as f32;
            match ev {
                // A swipe in from the edge is followed across both panes.
                _ if leads && matches!(self.drag, Drag::Edge { .. }) => {}
                Touch::Down(_, x, _) if x < sw => {
                    // The sidebar has no keys for a finger joining another.
                    if self.finger.is_some() {
                        return Vec::new();
                    }
                    self.finger = Some(finger);
                    sp.touch_sidebar = true;
                    sp.key_pane = Pane::Sidebar;
                    // A finger on the sidebar closes a list open over the
                    // page beside it.
                    self.close_menu();
                    return self.touch_sidebar(ev, now);
                }
                Touch::Down(_, x, y) => {
                    if self.finger.is_none() {
                        sp.touch_sidebar = false;
                    }
                    sp.key_pane = Pane::Detail;
                    ev = Touch::Down(finger, x - sw, y);
                }
                Touch::Move(..) if leads && sp.touch_sidebar => return self.touch_sidebar(ev, now),
                Touch::Move(_, x, y) => ev = Touch::Move(finger, x - sw, y),
                Touch::Up(_) if leads && sp.touch_sidebar => {
                    sp.touch_sidebar = false;
                    self.finger = None;
                    return self.touch_sidebar(ev, now);
                }
                Touch::Up(_) => {}
            }
            sw
        } else {
            0.0
        };
        let t = self.theme();
        let m = t.m;
        let (slop, edge) = (m.dp(8.0), m.dp(20.0));
        let scroll = self.top().1;
        let mut fx = Vec::new();
        let pressing = self.pressing();
        match ev {
            Touch::Up(_) if leads => self.finger = None,
            Touch::Down(_, x, y) if self.finger.is_none() => self.lead = (x, y),
            Touch::Move(_, x, y) if leads => self.lead = (x, y),
            _ => {}
        }
        match ev {
            Touch::Down(_, x, y) if self.finger.is_some() => {
                if let Some((key, rect)) = self.hit_at(&t, x, y, scroll).filter(|&(action, _)| typing::is_key(action)) {
                    fx.extend(self.key_touched(finger, key, self.on_glass(key, rect, scroll), x, y, None, now));
                } else {
                    self.pinch(finger, x, y);
                }
            }
            Touch::Down(_, x, y) => {
                self.tracker.clear();
                self.tracker.add(now, y);
                self.field = None;
                // Under a list open from a round button nothing answers: a
                // finger on a choice of it presses that, and one anywhere
                // else closes the list and does nothing more.
                if let Some(menu) = self.frame.as_ref().and_then(|fr| fr.menu.as_ref()) {
                    let choice = menu.hits.iter().find(|h| h.rect.contains(x, y)).map(|h| h.action);
                    self.finger = Some(finger);
                    self.drag = match choice {
                        Some(action) => Drag::Press { x, y, action: Some(action), edge: None, at: now },
                        None => {
                            self.close_menu();
                            Drag::Held
                        }
                    };
                    self.show_held();
                    return fx;
                }
                let side = if !split && x < edge {
                    Some(true)
                } else if x > m.w as f32 - edge {
                    Some(false)
                } else {
                    None
                };
                // The first page has nothing to go back to: its edges are
                // like the rest of it.
                let at_edge = side.filter(|_| self.can_edge_back());
                // A swipe in from an edge goes back over whatever the page is
                // doing: a finger landing there leaves a gliding or springing
                // page alone until it drags the page, and presses nothing.
                if at_edge.is_some() && self.in_motion(now) {
                    self.finger = Some(finger);
                    self.drag = Drag::Press { x, y, action: None, edge: at_edge, at: now };
                    return fx;
                }
                // A terminal's screen or the editor's text gliding stops
                // under a finger landing on it, which holds it to scroll on.
                let glided = self.glide.take().filter(|glide| !glide.fling().at(now).1);
                let history = self.frame.as_ref().and_then(|fr| fr.scrollback).filter(|(r, _)| r.contains(x, y + scroll));
                if let (Some(glide), Some((_, pitch))) = (glided, history) {
                    self.finger = Some(finger);
                    self.drag = match glide {
                        Glide::Rows { .. } => Drag::History { last: y, carry: 0.0, pitch },
                        Glide::Text { .. } => Drag::Pan { last: (x, y), across: None },
                    };
                    return fx;
                }
                // Anywhere else it stops such a page and holds it; the
                // control under the finger is not pressed.
                if self.catch(now) {
                    self.finger = Some(finger);
                    self.drag = Drag::Scroll { last: y };
                    return fx;
                }
                let hit = self.hit_at(&t, x, y, scroll);
                // A finger on a key holds that key, and leaves the page to
                // the next finger.
                if let Some((key, rect)) = hit.filter(|&(action, _)| typing::is_key(action)) {
                    fx.extend(self.key_touched(finger, key, self.on_glass(key, rect, scroll), x, y, at_edge, now));
                    self.show_held();
                    return fx;
                }
                self.finger = Some(finger);
                let action = hit.map(|h| h.0);
                // A finger on a field puts the field's cursor as it lifts
                // or slides along the text.
                self.field = action.and_then(|action| self.field_of(action));
                // A row of the page darkens behind its words a moment after
                // the finger lands on it, if the finger stays.
                let row = hit
                    .filter(|&(a, r)| self.frame.as_ref().is_some_and(|fr| fr.hits.contains(&Hit { rect: r, action: a })))
                    .filter(|&(a, r)| {
                        let plain = !matches!(
                            a,
                            Action::Open(Screen::Search) | Action::Confirm(_) | Action::TypeInto(_) | Action::TypeIntoBackup(_) | Action::Caret | Action::Edit(_) | Action::Term(_)
                        );
                        row_wide(&t, r) && plain
                    })
                    .map(|(_, r)| r);
                self.drag = match hit {
                    // A handle of the editor's text is held at once.
                    Some((Action::Edit(part @ (EditPart::Handle(_) | EditPart::Grip)), _)) => self.grab_handle(part, x, y + scroll, now),
                    Some((Action::Term(TermPart::Handle(end)), _)) => self.grab_term_handle(end, x, y, now),
                    Some((Action::Slider(which), track)) => {
                        self.slider_haptic = None;
                        self.set_slider(&t, which, track, x);
                        fx.extend(self.slider_feedback(which, now, false));
                        Drag::Slider(which, track)
                    }
                    Some((Action::Confirm(which), track)) if self.on_knob(track, x) => {
                        let knob_x = track.x + (track.w - track.h) * self.state.confirm;
                        Drag::Confirm { which, track, grab: x - knob_x }
                    }
                    Some((Action::Pattern, _)) => {
                        self.state.pattern.clear();
                        self.trace(&t, x, y + scroll);
                        if !self.state.pattern.is_empty() {
                            fx.extend(self.touch_feedback(HapticScene::Key, false));
                        }
                        Drag::Pattern
                    }
                    _ => {
                        if let Some(rect) = row {
                            self.row_press = Some(RowPress { rect, rise: now + ROW_PRESS_DELAY_MS, fall: None });
                            self.row_art = None;
                        }
                        Drag::Press { x, y, action, edge: at_edge, at: now }
                    }
                };
            }
            Touch::Move(_, x, y) if !leads => {
                if let Drag::Pinch { other, span, from, .. } = self.drag
                    && other == finger
                {
                    self.drag = Drag::Pinch { other, at: (x, y), span, from };
                    return self.pinched();
                }
                let Some(k) = self.key_holds.iter().position(|hold| hold.finger == finger) else { return fx };
                let hold = self.key_holds[k];
                let (dx, dy) = (x - hold.x, y - hold.y);
                let rect = hold.rect;
                // A finger wavering on its key keeps it; one gone further
                // has left it.
                let on_key = x >= rect.x - slop && x < rect.x + rect.w + slop && y >= rect.y - slop && y < rect.y + rect.h + slop;
                match hold.edge {
                    // A key at the edge gives way to a swipe in from there,
                    // which the page then follows.
                    Some(from_left) if self.finger.is_none() && dx.abs() > slop && dx.abs() > dy.abs() => {
                        fx.extend(self.key_left(k, now));
                        self.key_holds.remove(k);
                        self.finger = Some(finger);
                        self.drag =
                            Drag::Edge { start: hold.x + sidebar_w, from_left, armed: false, x: x + sidebar_w, cy: hold.y - m.dp(CUE_LIFT_DP) };
                        self.dirty = true;
                    }
                    // A finger going on along the editor's keys turns their
                    // page, wherever on a key it came down: from near the
                    // key's side it is off it well before it has gone far
                    // enough to turn them.
                    _ if matches!((hold.action, hold.stage), (Action::Edit(EditPart::Key(_)), KeyStage::Waiting { .. } | KeyStage::Left))
                        && self.on_edit_keys(hold.y)
                        && dx.abs() > m.dp(KEY_SWIPE_DP)
                        && dx.abs() > dy.abs() * 1.5 =>
                    {
                        fx.extend(self.key_left(k, now));
                        self.key_holds[k].stage = KeyStage::Spent;
                        fx.extend(self.turn_keys(dx < 0.0));
                    }
                    _ if !on_key => fx.extend(self.key_left(k, now)),
                    _ => {}
                }
            }
            Touch::Move(_, x, y) => match std::mem::replace(&mut self.drag, Drag::Idle) {
                Drag::Press { x: x0, y: y0, action, edge: at_edge, at } => {
                    self.tracker.add(now, y);
                    let (dx, dy) = (x - x0, y - y0);
                    self.drag = match at_edge {
                        Some(from_left) if dx.abs() > slop && dx.abs() > dy.abs() => {
                            self.dirty = true;
                            Drag::Edge { start: x0 + sidebar_w, from_left, armed: false, x: x + sidebar_w, cy: y0 - m.dp(CUE_LIFT_DP) }
                        }
                        // A finger sliding along a field takes the field's
                        // cursor with it, the keyboard typing into that
                        // field from then on.
                        _ if dx.abs() > slop && dx.abs() > dy.abs() && self.field.is_some() => {
                            let field = self.field.take().expect("the finger came down on a field");
                            fx.extend(self.act(action.expect("a field answers the finger on it"), now));
                            self.drag_caret(field, x, now + CARET_CREEP_MS)
                        }
                        // A finger sliding off a choice of a list open
                        // over the page lets the choice go, and the page
                        // under the list stays where it is.
                        _ if dy.abs() > slop && self.menu_open() => Drag::Held,
                        // The mark that shows where the editor's view
                        // stands is dragged from where the finger took it.
                        _ if dy.abs() > slop && matches!(action, Some(Action::Edit(EditPart::Thumb) | Action::Term(TermPart::Thumb))) => {
                            let grab = self.thumb_grab(y0);
                            self.drag_thumb(grab, y);
                            Drag::Thumb { grab }
                        }
                        // The editor's text goes with the finger, one way
                        // at a time; its keys turn their page.
                        _ if dx.abs() > slop && dx.abs() > dy.abs() && self.on_edit_keys(y0) => {
                            fx.extend(self.turn_keys(dx < 0.0));
                            Drag::Held
                        }
                        _ if self.screen() == Screen::Editor && dx.abs().max(dy.abs()) > slop && self.editor_layout().card.contains(x0, y0) => {
                            let across = dx.abs() > dy.abs() && !self.state.editor.as_ref().is_some_and(Editor::wraps);
                            let by = if across { dx } else { dy };
                            self.tracker.clear();
                            self.tracker.add(now, if across { x } else { y });
                            self.pan_text(by - by.clamp(-slop, slop), across);
                            Drag::Pan { last: (x, y), across: Some(across) }
                        }
                        _ if dy.abs() > slop => {
                            if let Some(view) = self.frame.as_ref().and_then(|fr| fr.script_box).filter(|v| v.rect.contains(x0, y0 + scroll)) {
                                let back = (self.state.script_output_back + (y - y0)).clamp(0.0, view.max_back);
                                let rows = (
                                    view.rect.y.floor().max(0.0) as u32,
                                    ((view.rect.y + view.rect.h).ceil() as u32).min(self.h),
                                );
                                if back != self.state.script_output_back {
                                    self.state.script_output_back = back;
                                    self.refresh_rows(rows.0, rows.1);
                                }
                                Drag::Output { last: y, max: view.max_back, rows }
                            } else {
                                let history = self.frame.as_ref().and_then(|fr| fr.scrollback).filter(|(r, _)| r.contains(x0, y0 + scroll));
                                if let Some((_, pitch)) = history {
                                    self.scroll_history(y0, y, 0.0, pitch, &mut fx)
                                } else {
                                    // A page still gliding or springing back is
                                    // caught where it has got to; one at rest
                                    // follows the finger from where it came down.
                                    if !self.catch(now) {
                                        self.drag_by(y0 - y);
                                    }
                                    Drag::Scroll { last: y }
                                }
                            }
                        }
                        _ => Drag::Press { x: x0, y: y0, action, edge: at_edge, at },
                    };
                    if !matches!(self.drag, Drag::Press { .. }) {
                        self.let_row_go(now);
                    }
                }
                Drag::Scroll { last } => {
                    self.tracker.add(now, y);
                    self.drag_by(last - y);
                    self.drag = Drag::Scroll { last: y };
                }
                Drag::Edge { start, from_left, armed, cy, .. } => {
                    let travel = if from_left { x - start } else { start - x };
                    let ready = travel > m.dp(BACK_SWIPE_DP);
                    // A tap of the motor as the `<` appears, as the system
                    // gives.
                    if ready && !armed {
                        fx.extend(self.touch_feedback(HapticScene::Back, true));
                    }
                    self.drag = Drag::Edge { start, from_left, armed: ready, x, cy };
                    self.dirty = true;
                }
                Drag::Slider(which, track) => {
                    self.set_slider(&t, which, track, x);
                    fx.extend(self.slider_feedback(which, now, false));
                    self.drag = Drag::Slider(which, track);
                }
                Drag::Confirm { which, track, grab } => {
                    let travel = (track.w - track.h).max(1.0);
                    self.state.confirm = ((x - grab - track.x) / travel).clamp(0.0, 1.0);
                    self.repaint_confirm(&t, f, which, track);
                    self.drag = Drag::Confirm { which, track, grab };
                }
                Drag::Pattern => {
                    let before = self.state.pattern.len();
                    self.trace(&t, x, y + scroll);
                    if self.state.pattern.len() > before {
                        fx.extend(self.touch_feedback(HapticScene::Key, false));
                    }
                    self.drag = Drag::Pattern;
                }
                Drag::History { last, carry, pitch } => {
                    self.tracker.add(now, y);
                    self.drag = self.scroll_history(last, y, carry, pitch, &mut fx);
                }
                Drag::Output { last, max, rows } => {
                    let back = (self.state.script_output_back + (y - last)).clamp(0.0, max);
                    if back != self.state.script_output_back {
                        self.state.script_output_back = back;
                        self.refresh_rows(rows.0, rows.1);
                    }
                    self.drag = Drag::Output { last: y, max, rows };
                }
                Drag::Pan { last, across } => {
                    let (dx, dy) = (x - last.0, y - last.1);
                    let wraps = self.state.editor.as_ref().is_none_or(Editor::wraps);
                    let across = across.or_else(|| (dx.hypot(dy) > slop / 2.0).then(|| dx.abs() > dy.abs() && !wraps));
                    self.drag = match across {
                        Some(across) => {
                            self.tracker.add(now, if across { x } else { y });
                            self.pan_text(if across { dx } else { dy }, across);
                            Drag::Pan { last: (x, y), across: Some(across) }
                        }
                        None => Drag::Pan { last, across },
                    };
                }
                pinch @ Drag::Pinch { .. } => {
                    self.drag = pinch;
                    fx.extend(self.pinched());
                }
                Drag::Handle { what, off, from, moved, next, .. } => {
                    // A finger that only wavers where it holds the cursor
                    // or the text moves nothing.
                    let moved = moved || (x - from.0).hypot(y - from.1) > slop;
                    if moved {
                        self.move_handle(what, off, (x, y));
                    }
                    self.drag = Drag::Handle { what, off, from, at: (x, y), moved, next };
                }
                Drag::Thumb { grab } => {
                    self.drag_thumb(grab, y);
                    self.drag = Drag::Thumb { grab };
                }
                Drag::Caret { field, next, .. } => self.drag = self.drag_caret(field, x, next),
                Drag::Waking => self.drag = Drag::Waking,
                Drag::Held => self.drag = Drag::Held,
                Drag::Idle => {}
            },
            Touch::Up(_) if !leads => {
                if matches!(self.drag, Drag::Pinch { other, .. } if other == finger) {
                    self.drag = Drag::Held;
                    fx.extend(self.tell_term());
                }
                if let Some(k) = self.key_holds.iter().position(|hold| hold.finger == finger) {
                    fx.extend(self.key_lifted(k, now));
                }
            }
            Touch::Up(_) => match std::mem::replace(&mut self.drag, Drag::Idle) {
                // A tap on the editor's text, the mark that scrolls it
                // included, puts the cursor there.
                Drag::Press { x, y, action: None | Some(Action::Edit(EditPart::Thumb)), .. } if self.screen() == Screen::Editor => {
                    self.text_tapped(x, y + scroll, now)
                }
                Drag::Press { x, y, action: None | Some(Action::Term(TermPart::Thumb)), .. } if self.screen() == Screen::Terminal => {
                    fx.extend(self.term_tapped(x, y));
                }
                Drag::Press { x, action: Some(a), .. } => {
                    if let Some(p) = &mut self.row_press {
                        p.lift(now);
                    }
                    let field = self.field.take();
                    fx.extend(self.activate(a, now));
                    // A tap on a field also puts its cursor where the
                    // finger was.
                    if let Some(field) = field {
                        self.put_caret(&field, x);
                    }
                }
                Drag::Handle { what, moved, .. } => self.drop_handle(what, moved),
                Drag::Pinch { .. } => fx.extend(self.tell_term()),
                Drag::Pan { across, .. } => {
                    // A finger lifted while still moving sends the text
                    // gliding on.
                    let speed = self.tracker.velocity(now);
                    match across {
                        Some(across) if speed.abs() >= m.dp(MIN_FLING_DP) => {
                            let speed = speed.clamp(-m.dp(MAX_FLING_DP), m.dp(MAX_FLING_DP));
                            self.glide = Some(Glide::Text { fling: Fling::new(now, 0.0, speed, self.px_per_dp * 160.0), across, gone: 0.0 });
                        }
                        _ => self.text_rests(),
                    }
                }
                Drag::History { pitch, .. } => {
                    // A finger lifted while still moving sends the rows
                    // gliding on.
                    let speed = self.tracker.velocity(now);
                    if speed.abs() >= m.dp(MIN_FLING_DP) {
                        let speed = speed.clamp(-m.dp(MAX_FLING_DP), m.dp(MAX_FLING_DP));
                        self.glide = Some(Glide::Rows { fling: Fling::new(now, 0.0, speed, self.px_per_dp * 160.0), pitch, rows: 0 });
                    }
                }
                Drag::Scroll { .. } if self.pull != 0.0 => {
                    // A page let go past its end springs back.
                    self.bounce = Some(Spring::new(now, motion::rubber(self.pull, self.h as f32), 0.0, 0.4));
                    self.pull = 0.0;
                    self.dirty = true;
                }
                Drag::Scroll { .. } => {
                    // A finger lifted while still moving sends the page
                    // gliding on. One lifted slower leaves it where it is,
                    // but for a search bar part folded, which settles
                    // folded or unfolded; so does one lifted in the fold
                    // whose glide would end in it too.
                    let speed = -self.tracker.velocity(now);
                    let folding = |s: f32| self.frame.as_ref().is_some_and(|fr| fr.settle(s) != s);
                    let glide = (speed.abs() >= m.dp(MIN_FLING_DP)).then(|| {
                        let speed = speed.clamp(-m.dp(MAX_FLING_DP), m.dp(MAX_FLING_DP));
                        Fling::new(now, scroll, speed, self.px_per_dp * 160.0)
                    });
                    match glide {
                        Some(glide) if !(folding(scroll) && folding(glide.at(u64::MAX).0)) => self.fling = Some(glide),
                        _ => self.settle_fold(now),
                    }
                }
                Drag::Edge { armed: true, .. } => fx.extend(self.back(now)),
                Drag::Edge { start, from_left, x, cy, .. } => {
                    // Short of going back, the cue sinks back into the edge.
                    let travel = if from_left { x - start } else { start - x };
                    let depth = widgets::back_cue_depth(&t, travel);
                    self.cue = Some((from_left, cy, Spring::new(now, depth, 0.0, 0.15)));
                    self.dirty = true;
                }
                Drag::Confirm { which, track, .. } => {
                    let done = self.state.confirm > SLID;
                    self.state.confirm = 0.0;
                    self.repaint_confirm(&t, f, which, track);
                    if done {
                        fx.extend(self.touch_feedback(HapticScene::Click, false));
                        fx.extend(self.confirmed(which, now));
                    }
                }
                Drag::Pattern => fx.extend(self.drawn(now)),
                // Let go, the strength slider taps the motor as strongly as
                // it was left at.
                Drag::Slider(which, _) => fx.extend(self.slider_feedback(which, now, true)),
                _ => {}
            },
        }
        if self.pressing() != pressing {
            self.dirty = true;
        }
        self.show_held();
        fx
    }

    /// The control a finger at `x`, `y` lands on, and where it answers: on
    /// the page for one of the page's, on the glass for one held in place
    /// over it.
    fn hit_at(&self, t: &Theme, x: f32, y: f32, scroll: f32) -> Option<(Action, Rect)> {
        // The `<` stays put while the page scrolls; under the bar only it
        // answers. A pinned strip answers where it shows, over the rows
        // beneath it, and so does a docked one.
        let fr = self.frame.as_ref()?;
        let back = widgets::back_rect(t);
        let strip = fr.pinned.as_ref().map(|p| (p, pinned_top(t, p, scroll)));
        let on_strip = strip.filter(|&(p, top)| y >= top && y < top + p.canvas.h as f32);
        let dock = fr.dock.as_ref().map(|d| (d, self.h as f32 - d.canvas.h as f32));
        let on_dock = dock.filter(|&(_, top)| y >= top);
        let button = fr.answering().map(|(place, a)| (a, widgets::button_rect(t, place))).find(|(_, r)| r.contains(x, y));
        if fr.back && back.contains(x, y) {
            Some((Action::Back, back))
        } else if let Some(button) = button {
            Some(button)
        } else if let Some((d, top)) = on_dock {
            d.hits.iter().find(|h| h.rect.contains(x, y - top)).map(|h| (h.action, Rect { y: h.rect.y + top, ..h.rect }))
        } else if let Some((p, top)) = on_strip {
            p.hits.iter().find(|h| h.rect.contains(x, y - top)).map(|h| (h.action, Rect { y: h.rect.y + top, ..h.rect }))
        } else if self.bar.on && y < widgets::bar_bottom(t) {
            None
        } else {
            // A search bar folding away answers only on what is left of it.
            fr.hit(x, y + scroll).filter(|h| fr.shown(h.rect, scroll).is_some_and(|r| r.contains(x, y))).map(|h| (h.action, h.rect))
        }
    }

    /// Where on the glass the control hit at `rect` answers: one of the
    /// page's is `scroll` above its place on the page.
    fn on_glass(&self, action: Action, rect: Rect, scroll: f32) -> Rect {
        let on_page = self.frame.as_ref().is_some_and(|fr| fr.hits.contains(&Hit { rect, action }));
        Rect { y: if on_page { rect.y - scroll } else { rect.y }, ..rect }
    }

    /// The button a finger holds down, which shows held at once: `<`, the
    /// search page's round button, or the home page's search bar.
    pub(super) fn pressing(&self) -> Option<Action> {
        let button = |a: Action| self.frame.iter().flat_map(|fr| fr.answering()).any(|(_, of)| of == a);
        match self.drag {
            Drag::Press { action: Some(a @ (Action::Back | Action::CloseSearch | Action::Open(Screen::Search))), .. } => Some(a),
            Drag::Press { action: Some(a), .. } if button(a) => Some(a),
            _ => None,
        }
    }

    /// The finger left the row it held, scrolling the page or swiping: a
    /// row not darkening yet never does, and one darkening fades back.
    fn let_row_go(&mut self, now: u64) {
        if scroll::let_row_go(&mut self.row_press, &mut self.row_art, now) {
            self.dirty = true;
        }
    }

    /// No touchscreen answers: the keys work the pages, their light shown
    /// from now on.
    pub fn touchscreen_missing(&mut self) {
        self.keys = true;
        self.dirty = true;
    }

    /// A button went down. With the keys working the page, the volume keys
    /// move the light from control to control and the power key works the
    /// one lit as it comes back up; otherwise the first volume press lights
    /// a control, and the power key turns the panel off. The power key and
    /// volume down together take a screenshot instead: whichever of the two
    /// goes down first waits [`CHORD_MS`] for the other, or until it is let
    /// go, and then does what it does alone, as pressed when it went down.
    pub fn key(&mut self, key: Key, now: u64) -> Vec<Effect> {
        // Any button stops a gliding page, and brings a sliding one to rest.
        self.fling = None;
        if let Some(sp) = &mut self.split {
            sp.fling = None;
        }
        self.end_turn();
        if let Some((first, at)) = self.chord
            && matches!((first, key), (Key::Power, Key::VolumeDown) | (Key::VolumeDown, Key::Power))
            && now < at + CHORD_MS
        {
            return self.screenshot(key, now);
        }
        let mut fx = self.let_chord_go(now);
        if !self.display_on {
            // The power key lights the dark panel, and does only that, as on
            // the phone's own system; the other keys leave it dark.
            if key == Key::Power {
                self.wake(now);
            }
            self.button = Some((key, Press::Spent));
            return fx;
        }
        // A key other than power sends the charging screen away for the
        // page, and does nothing else.
        if key != Key::Power && self.charge_shown() {
            self.dismiss_charging(now);
            self.button = Some((key, Press::Spent));
            return fx;
        }
        // A button pressed just after the panel lit only keeps it awake, so
        // a power press meant to wake it does not turn it back off.
        if self.just_woke(now) {
            self.stir(now);
            self.button = Some((key, Press::Spent));
            return fx;
        }
        self.stir(now);
        if matches!(key, Key::Power | Key::VolumeDown) {
            self.chord = Some((key, now));
            return fx;
        }
        fx.extend(self.key_down(key, now, now));
        fx
    }

    /// The power key and volume down went down together: what the panel
    /// shows is saved as a picture, with a tap of the motor, and neither key
    /// does anything more until let go.
    fn screenshot(&mut self, key: Key, now: u64) -> Vec<Effect> {
        self.chord = None;
        self.stir(now);
        self.button = Some((key, Press::Spent));
        let mut fx = Vec::new();
        if self.state.vibrate {
            fx.push(Effect::Haptic);
        }
        fx.push(Effect::Screenshot { storage: self.state.place_open(Place::Storage) });
        fx
    }

    /// The key waiting for its partner in a screenshot does what it does
    /// alone `now`, as pressed when it went down.
    pub(super) fn let_chord_go(&mut self, now: u64) -> Vec<Effect> {
        match self.chord.take() {
            Some((key, at)) => self.key_down(key, at, now),
            None => Vec::new(),
        }
    }

    /// What a button that went down `at` does on its own, `now`: a key
    /// held is timed from when it went down, the screen goes off from now.
    fn key_down(&mut self, key: Key, at: u64, now: u64) -> Vec<Effect> {
        match key {
            Key::Back => {
                self.button = Some((key, Press::Spent));
                self.activate(Action::Back, at)
            }
            Key::VolumeUp | Key::VolumeDown => {
                let down = key == Key::VolumeDown;
                self.button = Some((key, Press::Volume { down, next: at + REPEAT_DELAY_MS }));
                self.volume(down, at)
            }
            // A press before the page it lands on is drawn is lost, rather
            // than taken for one on nothing.
            Key::Power if self.keys && self.pane_frame(self.focus_pane()).is_none() => {
                self.button = Some((key, Press::Spent));
                Vec::new()
            }
            Key::Power => {
                self.dirty = true;
                let pane = self.focus_pane();
                match self.keys.then(|| self.lit_on(pane)).flatten() {
                    // Held on a swipe-to-confirm control, the key slides
                    // its knob along as a finger would.
                    Some(Spot { stop: Stop::Hit(Action::Confirm(which)), rect, .. }) => {
                        self.button = Some((key, Press::Slide { which, track: rect, at }))
                    }
                    Some(spot) => self.button = Some((key, Press::Power { pane, spot, at })),
                    // Turning the screen off, the key ticks the motor.
                    None => {
                        self.button = Some((key, Press::Spent));
                        self.sleep(now);
                        return if !self.detailed_haptics || self.state.vibrate { vec![Effect::Ticks] } else { Vec::new() };
                    }
                }
                Vec::new()
            }
        }
    }

    /// A button came back up: the power key works the control it went down
    /// on, or confirms with the knob it slid far enough. Let go before its
    /// partner in a screenshot came, the key waiting for it first does what
    /// it does alone.
    pub fn key_up(&mut self, key: Key, now: u64) -> Vec<Effect> {
        let mut fx = match self.chord {
            Some((first, _)) if first == key => self.let_chord_go(now),
            _ => Vec::new(),
        };
        let Some((down, press)) = self.button else { return fx };
        if down != key {
            return fx;
        }
        self.button = None;
        self.dirty = true;
        match press {
            Press::Power { pane, spot, .. } => fx.extend(self.work(pane, spot, now)),
            Press::Slide { which, track, .. } => {
                let done = self.state.confirm > SLID;
                self.let_knob_go(which, track);
                if done {
                    fx.extend(self.confirmed(which, now));
                } else {
                    self.say(self.state.lang.pick(texts::toast::HOLD_POWER), now);
                }
            }
            Press::Volume { .. } | Press::Spent => {}
        }
        fx
    }

    /// Whatever the button held down was doing comes to nothing until it is
    /// let go: a knob it slid goes back.
    pub(super) fn drop_button(&mut self) {
        let Some((key, press)) = self.button else { return };
        if let Press::Slide { which, track, .. } = press {
            self.let_knob_go(which, track);
        }
        self.button = Some((key, Press::Spent));
    }

    /// Let go of a swipe-to-confirm control's knob, which goes back to the
    /// start of its track.
    fn let_knob_go(&mut self, which: Confirm, track: Rect) {
        self.state.confirm = 0.0;
        self.knob = Some((which, track));
        self.dirty = true;
    }

    fn on_knob(&self, track: Rect, x: f32) -> bool {
        let knob_x = track.x + (track.w - track.h) * self.state.confirm;
        x >= knob_x && x <= knob_x + track.h
    }

    fn repaint_confirm(&mut self, t: &Theme, f: &Fonts, which: Confirm, track: Rect) {
        self.paint_knob(t, f, which, track);
        self.dirty = true;
    }

    /// Draw the swipe-to-confirm control at `track` on the page again, its
    /// knob where it has come to.
    pub(super) fn paint_knob(&mut self, t: &Theme, f: &Fonts, which: Confirm, track: Rect) {
        let (label, danger) = pages::confirm_label(which, &self.state);
        if let Some(fr) = self.frame.as_mut() {
            fr.canvas.fill_rect(track.x, track.y, track.w, track.h, t.pal.bg);
            widgets::confirm(&mut fr.canvas, t, f, track.y, label, danger, self.state.confirm);
        }
        self.layer = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::testing::*;
    use crate::color::over;

    #[test]
    fn a_row_held_darkens_behind_its_words_a_moment_after_the_finger_lands() {
        let (f, i) = (fonts(), info());
        let t = Theme::light(W, H, PPD);
        let mut app = App::new(Screen::Home, W, H, PPD);
        let mut c = Canvas::new(W, H);
        let row = app.frame(&f, &i).hits.iter().find(|h| h.action == Action::Open(Screen::Backup)).expect("on the home page").rect;
        // The card between the row's words and its arrow.
        let (x, y) = (W as f32 * 0.6, row.y + row.h / 2.0);
        app.compose(&mut c, &f, &i, "12:00", 0);
        let ink = darkest(&c, row);
        assert_eq!(grey_at(&c, x, y), t.pal.card.r);

        app.touch(Touch::Down(0, x, y), &f, 1000);
        let rise = 1000 + ROW_PRESS_DELAY_MS;
        assert_eq!(app.deadline(1000), Some(rise), "nothing moves until the row starts darkening");
        app.compose(&mut c, &f, &i, "12:00", 1000);
        assert!(app.row_art.is_none(), "a finger that may yet scroll does not wait for the row drawn held down");
        app.compose(&mut c, &f, &i, "12:00", rise);
        assert_eq!(grey_at(&c, x, y), t.pal.card.r, "it has not started yet");
        app.compose(&mut c, &f, &i, "12:00", rise + 30);
        let partway = grey_at(&c, x, y);
        assert!(partway < 255 && partway > 225, "darkening after 30 ms: {partway}");
        app.compose(&mut c, &f, &i, "12:00", 2000);
        assert_eq!(grey_at(&c, x, y), 225, "as dark as the stock settings' row held down");
        assert_eq!(darkest(&c, row), ink, "its words keep their ink");
        assert_ne!(app.deadline(2000), Some(0), "held still, nothing moves");

        // The finger moves on to scroll: the row fades back.
        app.touch(Touch::Move(0, x, y + t.m.dp(30.0)), &f, 2100);
        assert_eq!(app.deadline(2100), Some(0));
        app.touch(Touch::Up(0), &f, 2200);
        app.tick(3000);
        assert!(app.row_press.is_none() && app.row_art.is_none(), "faded, it is let go");
        assert_eq!(app.screen(), Screen::Home, "a scroll opens nothing");
    }

    #[test]
    fn a_row_scrolled_away_from_before_it_darkens_never_shows_held() {
        let (f, i) = (fonts(), info());
        let t = Theme::light(W, H, PPD);
        let mut app = App::new(Screen::Home, W, H, PPD);
        let row = app.frame(&f, &i).hits.iter().find(|h| h.action == Action::Open(Screen::Backup)).expect("on the home page").rect;
        let (x, y) = (W as f32 * 0.6, row.y + row.h / 2.0);
        app.touch(Touch::Down(0, x, y), &f, 1000);
        app.touch(Touch::Move(0, x, y + t.m.dp(30.0)), &f, 1050);
        assert!(app.row_press.is_none());
    }

    #[test]
    fn a_row_tapped_quickly_shows_held_from_the_lift_and_fades_back() {
        let (f, i) = (fonts(), info());
        let t = Theme::light(W, H, PPD);
        let mut app = App::new(Screen::Settings, W, H, PPD);
        let mut c = Canvas::new(W, H);
        let row = app.frame(&f, &i).hits.iter().find(|h| h.action == Action::Toggle(Switch::Vibrate)).expect("on the settings page").rect;
        let (x, y) = (W as f32 * 0.6, row.y + row.h / 2.0);
        tap_at(&mut app, &f, &i, Action::Toggle(Switch::Vibrate), 1000);
        assert!(!app.state.vibrate, "the tap worked the switch");
        app.compose(&mut c, &f, &i, "12:00", 1040);
        let held = grey_at(&c, x, y);
        assert!(held < t.pal.card.r, "held from the lift: {held}");
        app.tick(1040 + QUICK_TAP_MS + 1000);
        assert!(app.row_press.is_none(), "and let go once faded");
        app.compose(&mut c, &f, &i, "12:00", 2200);
        assert_eq!(grey_at(&c, x, y), t.pal.card.r);
    }

    #[test]
    fn the_back_control_and_the_search_buttons_darken_at_once_under_a_finger() {
        let (f, i) = (fonts(), info());
        let t = Theme::light(W, H, PPD);
        let mut c = Canvas::new(W, H);

        // `<`: a disc behind it, the `<` lighter on it.
        let mut app = opened(Screen::Mount, &f, &i);
        let (cx, cy, r) = widgets::back_disc(&t);
        let (bx, by) = widgets::back_rect(&t).centre();
        let around = Rect::new(cx - r, cy - r, r * 2.0, r * 2.0);
        app.compose(&mut c, &f, &i, "12:00", 5000);
        assert_eq!(grey_at(&c, cx + r * 0.6, cy), t.pal.bg.r);
        assert_eq!(darkest(&c, around), 0);
        app.touch(Touch::Down(0, bx, by), &f, 6000);
        app.compose(&mut c, &f, &i, "12:00", 6000);
        let disc = over(t.pal.button_press, t.pal.bg).r;
        assert_eq!(grey_at(&c, cx + r * 0.6, cy), disc, "darker at once");
        let arrow = darkest(&c, around);
        assert!(arrow.abs_diff(85) <= 2, "the stock `<` held down is 85, not {arrow}");
        // A finger moving off lets it go.
        app.touch(Touch::Move(0, bx, by + t.m.dp(40.0)), &f, 6050);
        app.compose(&mut c, &f, &i, "12:00", 6050);
        assert_eq!(grey_at(&c, cx + r * 0.6, cy), t.pal.bg.r);
        app.touch(Touch::Up(0), &f, 6100);
        assert_eq!(app.screen(), Screen::Mount);

        // The search page's round button.
        let mut app = App::new(Screen::Search, W, H, PPD);
        app.frame(&f, &i);
        let (_, button) = widgets::search_layout(&t);
        let (x, y) = button.centre();
        app.touch(Touch::Down(0, x, y), &f, 1000);
        app.compose(&mut c, &f, &i, "12:00", 1000);
        assert_eq!(grey_at(&c, x, y + button.h * 0.35), over(t.pal.button_press, t.pal.search).r);
        let cross = darkest(&c, button);
        assert!(cross.abs_diff(70) <= 2, "the stock cross held down is 70, not {cross}");

        // The home page's search bar, clear of its words.
        let mut app = App::new(Screen::Home, W, H, PPD);
        let bar = app.frame(&f, &i).hits.iter().find(|h| h.action == Action::Open(Screen::Search)).expect("on the home page").rect;
        let (x, y) = (bar.x + bar.w * 0.8, bar.y + bar.h / 2.0);
        app.touch(Touch::Down(0, x, y), &f, 1000);
        app.compose(&mut c, &f, &i, "12:00", 1000);
        assert_eq!(grey_at(&c, x, y), over(t.pal.button_press, t.pal.search).r);
    }

    #[test]
    fn swipe_from_the_left_edge_goes_back() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Reboot, &f, &i);
        app.touch(Touch::Down(0, 10.0, 1600.0), &f, 0);
        app.touch(Touch::Move(0, 90.0, 1605.0), &f, 0);
        app.touch(Touch::Move(0, 320.0, 1610.0), &f, 0);
        app.touch(Touch::Up(0), &f, 0);
        assert_eq!(app.screen(), Screen::Home);
    }

    #[test]
    fn a_short_edge_swipe_does_not_go_back() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Reboot, &f, &i);
        app.touch(Touch::Down(0, 10.0, 1600.0), &f, 0);
        app.touch(Touch::Move(0, 80.0, 1600.0), &f, 0);
        app.touch(Touch::Up(0), &f, 0);
        assert_eq!(app.screen(), Screen::Reboot);
    }

    #[test]
    fn the_first_page_has_no_edge_swipe_back() {
        let f = fonts();
        let mut app = App::new(Screen::Home, W, H, PPD);
        app.touch(Touch::Down(0, 10.0, 1600.0), &f, 0);
        app.touch(Touch::Move(0, 80.0, 1600.0), &f, 8);
        assert!(app.touch(Touch::Move(0, 400.0, 1600.0), &f, 16).is_empty(), "no tap of the motor");
        assert!(!matches!(app.drag, Drag::Edge { .. }), "no cue");
        app.touch(Touch::Up(0), &f, 24);
        assert_eq!(app.screen(), Screen::Home);
        assert_eq!(app.deadline(24), app.idle_due(), "nothing left on screen to settle");
    }

    #[test]
    fn the_back_cue_taps_once_as_it_arms_and_sinks_when_let_go() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Reboot, &f, &i);
        let ready = app.theme().m.dp(BACK_SWIPE_DP);
        app.touch(Touch::Down(0, 10.0, 1600.0), &f, 0);
        assert!(app.touch(Touch::Move(0, 80.0, 1600.0), &f, 8).is_empty());
        assert_eq!(app.touch(Touch::Move(0, 20.0 + ready, 1600.0), &f, 16), vec![Effect::Haptic]);
        assert!(app.touch(Touch::Move(0, 60.0 + ready, 1600.0), &f, 24).is_empty(), "one tap while armed");
        app.touch(Touch::Move(0, 40.0, 1600.0), &f, 32);
        app.touch(Touch::Up(0), &f, 40);
        assert_eq!(app.screen(), Screen::Reboot, "pulled back in, it does not go back");
        assert_eq!(app.deadline(40), Some(0), "the cue is sinking back");
        app.tick(1000);
        assert_eq!(app.deadline(1000), app.idle_due());
    }

    #[test]
    fn the_back_cue_stays_quiet_with_touch_vibration_off() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Reboot, &f, &i);
        app.state.vibrate = false;
        app.touch(Touch::Down(0, 10.0, 1600.0), &f, 0);
        app.touch(Touch::Move(0, 80.0, 1600.0), &f, 8);
        assert!(app.touch(Touch::Move(0, 400.0, 1600.0), &f, 16).is_empty());
    }

    #[test]
    fn the_back_cue_keeps_to_the_height_the_swipe_began_at() {
        let (f, i) = (fonts(), info());
        let mut app = opened(Screen::Reboot, &f, &i);
        let at = 1600.0 - app.theme().m.dp(CUE_LIFT_DP);
        app.touch(Touch::Down(0, 10.0, 1600.0), &f, 0);
        app.touch(Touch::Move(0, 80.0, 1610.0), &f, 8);
        app.touch(Touch::Move(0, 200.0, 1300.0), &f, 16);
        app.touch(Touch::Move(0, 150.0, 1900.0), &f, 24);
        let Drag::Edge { cy, .. } = app.drag else { panic!("still swiping in from the edge") };
        assert_eq!(cy, at, "the finger wandered up and down");
        app.touch(Touch::Move(0, 40.0, 2100.0), &f, 32);
        app.touch(Touch::Up(0), &f, 40);
        assert_eq!(app.cue.as_ref().map(|c| c.1), Some(at), "it sinks back where it was");
    }
}
