use anyhow::{anyhow, Context, Result};
use evdev::raw_stream::RawDevice;
use evdev::{AbsoluteAxisCode, EventSummary, InputEvent, KeyCode, PropType, SynchronizationCode};
use skyward_config::Write;
use skyward_sys::sleep::Wakeful;
use skyward_ui::app::{Key, Touch};
use skyward_ui::slots::Slots;
use std::collections::HashSet;
use std::ffi::CString;
use std::fs;
use std::io::{self, ErrorKind};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::path::PathBuf;

pub enum Event {
    /// A touch and when the panel reported it, on [`monotonic_ms`]'s clock.
    Touch(Touch, u64),
    /// A button going down, or coming back up.
    Key(Key, bool),
}

/// Milliseconds on the monotonic clock, which the touch panel stamps its
/// events with.
pub fn monotonic_ms() -> u64 {
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    let rc = unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    assert_eq!(rc, 0, "read the monotonic clock");
    ts.tv_sec as u64 * 1000 + ts.tv_nsec as u64 / 1_000_000
}

fn set_nonblocking(fd: RawFd) -> io::Result<()> {
    let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
    if flags < 0 || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

const KEYS: [KeyCode; 4] = [KeyCode::KEY_POWER, KeyCode::KEY_VOLUMEUP, KeyCode::KEY_VOLUMEDOWN, KeyCode::KEY_BACK];

fn key_of(code: KeyCode) -> Option<Key> {
    match code {
        KeyCode::KEY_POWER => Some(Key::Power),
        KeyCode::KEY_VOLUMEUP => Some(Key::VolumeUp),
        KeyCode::KEY_VOLUMEDOWN => Some(Key::VolumeDown),
        KeyCode::KEY_BACK => Some(Key::Back),
        _ => None,
    }
}

/// A device read failed because it was unplugged.
fn gone(e: &io::Error) -> bool {
    e.raw_os_error() == Some(libc::ENODEV)
}

/// Each slot's value of a multitouch axis. The kernel keeps multitouch
/// values per slot, apart from the axis state the ABS queries return, and
/// hands them out through EVIOCGMTSLOTS: the axis code, then one value per
/// slot.
fn slot_values(dev: &RawDevice, axis: AbsoluteAxisCode, slots: usize) -> io::Result<Vec<i32>> {
    let mut buf = vec![0i32; 1 + slots];
    buf[0] = i32::from(axis.0);
    // _IOC(_IOC_READ, 'E', 0x0a, size)
    let request = (2u32 << 30) | (((buf.len() * 4) as u32) << 16) | (u32::from(b'E') << 8) | 0x0a;
    if unsafe { libc::ioctl(dev.as_raw_fd(), request as _, buf.as_mut_ptr()) } < 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(buf.split_off(1))
}

/// The direct-touch panel: every finger it follows, each in a slot of its
/// own (multitouch protocol B).
struct Panel {
    dev: RawDevice,
    path: PathBuf,
    x_range: (i32, i32),
    y_range: (i32, i32),
    slots: Slots,
    /// How far the controller's own axes are turned from the panel's, in
    /// degrees clockwise, as the phone's own system turns them.
    rotation: u16,
    /// The kernel dropped events that were not read in time; what arrives
    /// up to the next report is incomplete.
    dropped: bool,
}

impl Panel {
    fn new(path: PathBuf, dev: RawDevice, rotation: u16) -> Result<Self> {
        let mut x_range = None;
        let mut y_range = None;
        let mut slots = 1;
        for (axis, info) in dev.get_absinfo().context("read touch axis ranges")? {
            match axis {
                AbsoluteAxisCode::ABS_MT_POSITION_X => x_range = Some((info.minimum(), info.maximum())),
                AbsoluteAxisCode::ABS_MT_POSITION_Y => y_range = Some((info.minimum(), info.maximum())),
                AbsoluteAxisCode::ABS_MT_SLOT => slots = info.maximum() as usize + 1,
                _ => {}
            }
        }
        let x_range = x_range.ok_or_else(|| anyhow!("touch panel reports no X range"))?;
        let y_range = y_range.ok_or_else(|| anyhow!("touch panel reports no Y range"))?;
        // Stamp events with the clock the UI keeps time by: how fast a
        // finger moved when it lifted is measured from these stamps.
        // EVIOCSCLOCKID: _IOW('E', 0xa0, int)
        let request = (1u32 << 30) | (4u32 << 16) | (u32::from(b'E') << 8) | 0xa0;
        let clock: libc::c_int = libc::CLOCK_MONOTONIC;
        if unsafe { libc::ioctl(dev.as_raw_fd(), request as _, &clock) } < 0 {
            return Err(io::Error::last_os_error()).context("stamp touch events with the monotonic clock");
        }
        set_nonblocking(dev.as_raw_fd()).context("make touch non-blocking")?;
        let mut panel = Panel { dev, path, x_range, y_range, slots: Slots::new(slots), rotation, dropped: false };
        // The kernel drops a position equal to the one a slot already holds,
        // so a touch landing where the last one lifted carries no position;
        // start from what the panel holds now.
        panel.resync().context("read the touch state")?;
        eprintln!("touch {:?}: x {:?} y {:?}, {slots} slots, slot 0 at {:?}", panel.dev.name().unwrap_or("?"), x_range, y_range, panel.slots.at(0));
        Ok(panel)
    }

    /// Read the current slot and every slot's finger back from the panel.
    fn resync(&mut self) -> io::Result<()> {
        let count = self.slots.count();
        let current = self.dev.get_abs_state()?[usize::from(AbsoluteAxisCode::ABS_MT_SLOT.0)].value as usize;
        let contacts = slot_values(&self.dev, AbsoluteAxisCode::ABS_MT_TRACKING_ID, count)?;
        let xs = slot_values(&self.dev, AbsoluteAxisCode::ABS_MT_POSITION_X, count)?;
        let ys = slot_values(&self.dev, AbsoluteAxisCode::ABS_MT_POSITION_Y, count)?;
        self.slots.restore(current, &contacts, &xs, &ys);
        Ok(())
    }

    fn read(&mut self, w: f32, h: f32, out: &mut Vec<Event>) -> io::Result<()> {
        let events: Vec<InputEvent> = match self.dev.fetch_events() {
            Ok(events) => events.collect(),
            Err(e) if e.kind() == ErrorKind::WouldBlock => return Ok(()),
            Err(e) => return Err(e),
        };
        for e in events {
            match e.destructure() {
                // Skip to the next report and read the state back there.
                EventSummary::Synchronization(_, SynchronizationCode::SYN_DROPPED, _) => self.dropped = true,
                EventSummary::Synchronization(_, SynchronizationCode::SYN_REPORT, _) => {
                    if std::mem::take(&mut self.dropped) {
                        self.resync()?;
                    }
                    let time = e.as_ref().time;
                    let at = time.tv_sec as u64 * 1000 + time.tv_usec as u64 / 1000;
                    let span = |r: (i32, i32)| (r.1 - r.0).max(1) as f32;
                    let (x_range, y_range) = (self.x_range, self.y_range);
                    let (xr, yr) = (span(x_range), span(y_range));
                    let rotation = self.rotation;
                    let place = move |x: i32, y: i32| {
                        let u = (x - x_range.0) as f32 / xr;
                        let v = (y - y_range.0) as f32 / yr;
                        turn(u, v, w, h, rotation)
                    };
                    out.extend(self.slots.report(place).into_iter().map(|touch| Event::Touch(touch, at)));
                }
                _ if self.dropped => {}
                EventSummary::AbsoluteAxis(_, AbsoluteAxisCode::ABS_MT_SLOT, v) => self.slots.select(v as usize),
                EventSummary::AbsoluteAxis(_, AbsoluteAxisCode::ABS_MT_TRACKING_ID, v) => self.slots.contact(v),
                EventSummary::AbsoluteAxis(_, AbsoluteAxisCode::ABS_MT_POSITION_X, v) => self.slots.x(v),
                EventSummary::AbsoluteAxis(_, AbsoluteAxisCode::ABS_MT_POSITION_Y, v) => self.slots.y(v),
                _ => {}
            }
        }
        Ok(())
    }
}

/// Where a finger at `(u, v)` on the controller's own axes, each from 0 to
/// 1, is on a panel `w` by `h` whose axes are turned `rotation` degrees
/// clockwise from the controller's. A quarter turn swaps the axes: the
/// controller's X runs down the panel and its Y runs across it, from the
/// far side.
fn turn(u: f32, v: f32, w: f32, h: f32, rotation: u16) -> (f32, f32) {
    match rotation {
        90 => ((1.0 - v) * w, u * h),
        180 => ((1.0 - u) * w, (1.0 - v) * h),
        270 => (v * w, (1.0 - u) * h),
        _ => (u * w, v * h),
    }
}

/// The touchscreen and the hardware buttons. /dev/input is watched, so a
/// device that shows up later, such as a touch panel whose driver module
/// loads after the UI starts, is picked up when it appears.
pub struct Inputs {
    watch: OwnedFd,
    /// The watch and every device taken in: a touch or a key press keeps
    /// the phone awake until it is read.
    wakeful: Wakeful,
    panel: Option<Panel>,
    buttons: Vec<(PathBuf, RawDevice)>,
    seen: HashSet<PathBuf>,
    /// What the touchscreen is told each time its panel is taken in.
    touch_writes: Vec<Write>,
    /// How far the touchscreen's own axes are turned from the panel's.
    rotation: u16,
    w: f32,
    h: f32,
}

impl Inputs {
    pub fn open(w: u32, h: u32, touch_writes: Vec<Write>, rotation: u16) -> Result<Self> {
        let fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
        if fd < 0 {
            return Err(io::Error::last_os_error()).context("create inotify instance");
        }
        let watch = unsafe { OwnedFd::from_raw_fd(fd) };
        let dir = CString::new("/dev/input")?;
        // IN_ATTRIB too: ueventd sets a node's owner and mode right after
        // creating it, and the node may only open once that is done.
        if unsafe { libc::inotify_add_watch(fd, dir.as_ptr(), libc::IN_CREATE | libc::IN_ATTRIB) } < 0 {
            return Err(io::Error::last_os_error()).context("watch /dev/input");
        }
        let wakeful = Wakeful::new()?;
        wakeful.add(fd)?;
        let mut inputs = Inputs {
            watch,
            wakeful,
            panel: None,
            buttons: Vec::new(),
            seen: HashSet::new(),
            touch_writes,
            rotation,
            w: w as f32,
            h: h as f32,
        };
        inputs.scan()?;
        if inputs.panel.is_none() {
            eprintln!("no touch panel yet; waiting for one to appear under /dev/input");
        }
        Ok(inputs)
    }

    /// Take in the devices under /dev/input not seen before: the first
    /// direct multitouch device as the panel, and every device with a
    /// power, volume or back key as buttons. A panel taken in is told what
    /// the device description writes to the touchscreen.
    fn scan(&mut self) -> Result<()> {
        for (path, dev) in evdev::raw_stream::enumerate() {
            if !self.seen.insert(path.clone()) {
                continue;
            }
            let direct = dev.properties().contains(PropType::DIRECT);
            let mt = dev
                .supported_absolute_axes()
                .is_some_and(|a| a.contains(AbsoluteAxisCode::ABS_MT_POSITION_X) && a.contains(AbsoluteAxisCode::ABS_MT_POSITION_Y));
            let keys = dev.supported_keys().is_some_and(|k| KEYS.iter().any(|c| k.contains(*c)));
            eprintln!("input {}: {:?} direct={direct} multitouch={mt} keys={keys}", path.display(), dev.name().unwrap_or("?"));
            if direct && mt && self.panel.is_none() {
                self.wakeful.add(dev.as_raw_fd())?;
                self.panel = Some(Panel::new(path, dev, self.rotation)?);
                for w in &self.touch_writes {
                    fs::write(&w.path, &w.value).with_context(|| format!("write {} to {}", w.value, w.path))?;
                    skyward_sys::kmsg(&format!("wrote {} to {} for the touchscreen", w.value, w.path))?;
                }
            } else if keys {
                set_nonblocking(dev.as_raw_fd()).context("make buttons non-blocking")?;
                self.wakeful.add(dev.as_raw_fd())?;
                self.buttons.push((path, dev));
            }
        }
        Ok(())
    }

    /// Empty the watch's queue; true when /dev/input changed.
    fn changed(&self) -> Result<bool> {
        let mut buf = [0u8; 4096];
        let mut any = false;
        loop {
            let n = unsafe { libc::read(self.watch.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) };
            if n >= 0 {
                any = true;
                continue;
            }
            let err = io::Error::last_os_error();
            match err.kind() {
                ErrorKind::WouldBlock => return Ok(any),
                ErrorKind::Interrupted => continue,
                _ => return Err(err).context("read /dev/input changes"),
            }
        }
    }

    /// Whether a touch panel has come up.
    pub fn has_panel(&self) -> bool {
        self.panel.is_some()
    }

    /// Readable while a device has something queued, or /dev/input changed.
    pub fn fd(&self) -> RawFd {
        self.wakeful.fd()
    }

    /// Everything the devices have queued, as touches and key presses.
    pub fn read(&mut self) -> Result<Vec<Event>> {
        if self.changed()? {
            self.scan()?;
        }
        let mut out = Vec::new();
        if let Some(panel) = &mut self.panel {
            match panel.read(self.w, self.h, &mut out) {
                Ok(()) => {}
                Err(e) if gone(&e) => {
                    eprintln!("input {}: removed", panel.path.display());
                    // The fingers it followed lift with it.
                    let at = monotonic_ms();
                    out.extend(panel.slots.lift_all().into_iter().map(|touch| Event::Touch(touch, at)));
                    self.seen.remove(&panel.path);
                    self.panel = None;
                }
                Err(e) => return Err(e).context("read touch events"),
            }
        }
        let mut removed = Vec::new();
        for (i, (path, b)) in self.buttons.iter_mut().enumerate() {
            match b.fetch_events() {
                Ok(events) => {
                    // The kernel's own repeats of a key held are left out;
                    // the UI times its own.
                    for e in events {
                        if let EventSummary::Key(_, code, value @ (0 | 1)) = e.destructure()
                            && let Some(k) = key_of(code)
                        {
                            out.push(Event::Key(k, value == 1));
                        }
                    }
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => {}
                Err(e) if gone(&e) => {
                    eprintln!("input {}: removed", path.display());
                    removed.push(i);
                }
                Err(e) => return Err(e).context("read button events"),
            }
        }
        for i in removed.into_iter().rev() {
            let (path, _) = self.buttons.remove(i);
            self.seen.remove(&path);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::turn;

    /// A panel 3392 wide and 2400 tall, as the tablet's comes up, whose
    /// controller reports the panel as it stands: 2400 across and 3392 down.
    const W: f32 = 3392.0;
    const H: f32 = 2400.0;

    #[test]
    fn a_controller_that_reports_the_panel_as_it_shows_needs_no_turn() {
        assert_eq!(turn(0.0, 0.0, W, H, 0), (0.0, 0.0));
        assert_eq!(turn(1.0, 1.0, W, H, 0), (W, H));
        assert_eq!(turn(0.25, 0.5, W, H, 0), (W / 4.0, H / 2.0));
    }

    #[test]
    fn a_quarter_turn_carries_the_controller_s_corners_onto_the_panel_s() {
        // The controller's own top left is the panel's top right at 90,
        // and its bottom left at 270.
        assert_eq!(turn(0.0, 0.0, W, H, 90), (W, 0.0));
        assert_eq!(turn(1.0, 0.0, W, H, 90), (W, H));
        assert_eq!(turn(0.0, 1.0, W, H, 90), (0.0, 0.0));
        assert_eq!(turn(0.0, 0.0, W, H, 270), (0.0, H));
        assert_eq!(turn(1.0, 0.0, W, H, 270), (0.0, 0.0));
        assert_eq!(turn(0.0, 1.0, W, H, 270), (W, H));
    }

    #[test]
    fn a_half_turn_keeps_the_axes_and_reverses_both() {
        assert_eq!(turn(0.0, 0.0, W, H, 180), (W, H));
        assert_eq!(turn(1.0, 1.0, W, H, 180), (0.0, 0.0));
        assert_eq!(turn(0.25, 0.5, W, H, 180), (W * 0.75, H * 0.5));
    }

    #[test]
    fn a_quarter_turn_sends_the_controller_s_width_down_the_panel_s_height() {
        // The controller's X runs from its left to its right, which a
        // quarter turn makes the panel's top to its bottom, whatever the
        // two sizes are.
        for rotation in [90, 270] {
            let (x0, y0) = turn(0.0, 0.5, W, H, rotation);
            let (x1, y1) = turn(1.0, 0.5, W, H, rotation);
            assert_eq!(x0, x1, "the middle of the controller's height stays at one place across the panel");
            assert!((y1 - y0).abs() == H, "the controller's whole width runs down the panel's whole height");
        }
    }
}
