//! The weaver of a phone that keeps its slots in a secure element: where
//! the phone's own weaver service reaches the applet through the logical
//! channels the element answers nothing on, this serves the weaver
//! itself, speaking to the applet on the basic channel where it answers
//! every command at once. Found on houji, where NXP's weaver is told of
//! the slots and fails to read them through OMAPI's logical channels.

use crate::element::{self, Element};
use anyhow::{ensure, Context, Result};
use skyward_binder::driver::Binder;
use skyward_binder::parcel::{Parcel, Reader};
use skyward_binder::serve::{Object, Objects};
use skyward_binder::status::{self, Refusal};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// The weaver, as it registers with the service directory.
pub const SERVICE: &str = "android.hardware.weaver.IWeaver/default";
const INTERFACE: &str = "android.hardware.weaver.IWeaver";
const VERSION: i32 = 2;
const HASH: &str = "0d60d74c2704ad281e219244514516db8482ef3d";

const GET_CONFIG: u32 = 1;
const READ: u32 = 2;

/// How the weaver says a read went, as its second version answers.
const READ_OK: i32 = 0;
const READ_INCORRECT_KEY: i32 = 2;
const READ_THROTTLE: i32 = 3;

/// The applet the weaver keeps its slots in, named on the secure element.
const AID: &[u8] = &[0xa0, 0x00, 0x00, 0x03, 0x96, 0x10, 0x10];

/// What the applet says of how a read went, in the first byte of its answer.
const APPLET_OK: u8 = 0x00;
const APPLET_INCORRECT_KEY: u8 = 0x7f;
const APPLET_THROTTLE: u8 = 0x76;

/// The keys and values the applet keeps in each slot.
const KEY_BYTES: usize = 16;
const VALUE_BYTES: usize = 16;

/// What the applet is taken to say when it holds off further tries and
/// says nothing of how long: a minute.
const HOLDS_OFF: i64 = 60_000;

/// How many threads take the calls.
const THREADS: usize = 2;

/// How long the secure element's own service gets to say the chip is
/// connected once it is asked to start, which it does before any channel
/// opens.
const CONNECTS_IN: Duration = Duration::from_secs(5);

/// Turn what went wrong into how the caller's libbinder reads it.
fn refuse(e: impl std::fmt::Display) -> Refusal {
    Refusal::service(1, e.to_string())
}

/// A reply to a call that went through, carrying one structure of `fields`.
fn answered(fields: impl FnOnce(&mut Parcel)) -> Parcel {
    let mut reply = status::went_through();
    reply.i32(1);
    let at = reply.here();
    reply.i32(0);
    fields(&mut reply);
    let size = (reply.here() - at) as i32;
    reply.fill(at, size);
    reply
}

/// Send `ask` to the applet and give what it answered, without the status
/// the answer ends in.
fn command(element: &Element<'_>, ask: &[u8]) -> Result<Vec<u8>> {
    let answer = element.transmit(ask).context("send the applet a command")?;
    ensure!(answer.len() >= 2, "the applet answered {} bytes, too few for a status", answer.len());
    let said = &answer[answer.len() - 2..];
    ensure!(said == [0x90, 0x00], "the applet answered {:02x}{:02x}, not 9000", said[0], said[1]);
    Ok(answer[..answer.len() - 2].to_vec())
}

/// The object the secure element tells its state to, so its service
/// powers the chip up before it is asked anything of.
struct Told(Arc<AtomicBool>);

impl Object<Binder> for Told {
    fn interface(&self) -> &'static str {
        element::CALLBACK
    }
    fn version(&self) -> i32 {
        element::VERSION
    }
    fn hash(&self) -> &'static str {
        element::HASH
    }
    fn call(&self, _with: &Binder, code: u32, read: &mut Reader) -> Result<Option<Parcel>, Refusal> {
        if code != element::STATE_CHANGED {
            return Ok(None);
        }
        let (connected, _why) = element::state_changed(read).map_err(|e| Refusal::illegal_argument(format!("{e:#}")))?;
        self.0.store(connected, Ordering::SeqCst);
        Ok(Some(status::went_through()))
    }
}

/// The weaver, served on the basic channel of the phone's secure element.
struct Weaver {
    /// The object the secure element tells its state to.
    told: u64,
    /// Whether the secure element has been asked to start.
    started: AtomicBool,
    /// Whether the secure element has come to be connected.
    connected: Arc<AtomicBool>,
    /// Whether the applet is selected on the basic channel already.
    selected: AtomicBool,
}

impl Weaver {
    /// The secure element's own service, asked to start where it has not
    /// been yet, with the applet of the weaver selected on its basic
    /// channel.
    fn applet<'a>(&self, with: &'a Binder) -> Result<Element<'a>, Refusal> {
        let element = Element::find(with, "eSE1")
            .map_err(refuse)?
            .ok_or_else(|| refuse("the phone has no secure element named eSE1"))?;
        if !self.started.swap(true, Ordering::SeqCst) {
            element.init(self.told).map_err(|e| {
                self.started.store(false, Ordering::SeqCst);
                refuse(format!("ask the secure element to start: {e:#}"))
            })?;
        }
        // The chip powers up as its service is asked to start; no channel
        // opens before it is connected.
        let until = Instant::now() + CONNECTS_IN;
        while !self.connected.load(Ordering::SeqCst) {
            if Instant::now() >= until {
                self.started.store(false, Ordering::SeqCst);
                return Err(refuse("the secure element eSE1 is not connected"));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        // The applet is selected on the basic channel, where it answers.
        // Where it is selected already it is left alone, as selecting it
        // again turns every read after it down. A channel taken from an
        // earlier read is reset and the applet selected again.
        if self.selected.load(Ordering::SeqCst) {
            return Ok(element);
        }
        for attempt in 1..=3 {
            match element.open_basic(AID, 0x00) {
                Ok(answer) => {
                    let _ = skyward_sys::kmsg(&format!("weaver: the applet is selected on the basic channel, it answered {} bytes", answer.len()));
                    self.selected.store(true, Ordering::SeqCst);
                    return Ok(element);
                }
                Err(element::NotOpened::NoChannel) => {
                    let _ = skyward_sys::kmsg("weaver: the basic channel is taken, going on with the applet where it is");
                    self.selected.store(true, Ordering::SeqCst);
                    return Ok(element);
                }
                Err(e) => {
                    let _ = skyward_sys::kmsg(&format!("weaver: the basic channel did not open on try {attempt}: {e:?}"));
                    if attempt < 3 {
                        if let Err(e) = element.reset() {
                            let _ = skyward_sys::kmsg(&format!("weaver: the secure element did not reset: {e:#}"));
                        }
                        std::thread::sleep(Duration::from_millis(200));
                    }
                }
            }
        }
        self.started.store(false, Ordering::SeqCst);
        self.selected.store(false, Ordering::SeqCst);
        Err(refuse("the applet of the weaver did not come to be selected on the basic channel"))
    }
}

impl Object<Binder> for Weaver {
    fn interface(&self) -> &'static str {
        INTERFACE
    }
    fn version(&self) -> i32 {
        VERSION
    }
    fn hash(&self) -> &'static str {
        HASH
    }

    fn call(&self, with: &Binder, code: u32, read: &mut Reader) -> Result<Option<Parcel>, Refusal> {
        let element = self.applet(with)?;
        Ok(Some(match code {
            GET_CONFIG => {
                // 80 02 00 00 00: how many slots the applet keeps.
                let answer = command(&element, &[0x80, 0x02, 0x00, 0x00, 0x00]).map_err(refuse)?;
                if answer.len() < 2 {
                    return Err(refuse("the applet said nothing of its slots"));
                }
                let slots = i32::from(u16::from_be_bytes([answer[0], answer[1]]));
                answered(|reply| {
                    reply.i32(slots);
                    reply.i32(KEY_BYTES as i32);
                    reply.i32(VALUE_BYTES as i32);
                })
            }
            READ => {
                let slot = read.i32().map_err(|e| Refusal::illegal_argument(format!("{e:#}")))?;
                let key = read.blob().map_err(|e| Refusal::illegal_argument(format!("{e:#}")))?;
                if key.len() != KEY_BYTES {
                    return Err(Refusal::illegal_argument(format!(
                        "a key of {} bytes is not the {KEY_BYTES} the applet keeps its slots behind",
                        key.len()
                    )));
                }
                // 80 06 00 00 Lc <slot BE32> <key> 00: what the
                // slot keeps behind the key. The length is of the
                // slot number and the key alone, as the applet takes
                // the trailing zero as the end mark of the key.
                let mut ask = Vec::with_capacity(5 + 4 + KEY_BYTES + 1);
                ask.extend_from_slice(&[0x80, 0x06, 0x00, 0x00, (4 + KEY_BYTES) as u8]);
                ask.extend_from_slice(&(slot as u32).to_be_bytes());
                ask.extend_from_slice(&key);
                ask.push(0);
                let answer = command(&element, &ask).map_err(refuse)?;
                if answer.is_empty() {
                    return Err(refuse(format!("the applet answered nothing of slot {slot}")));
                }
                let (said, value, wait) = match answer[0] {
                    APPLET_OK => {
                        if answer.len() < 1 + VALUE_BYTES {
                            return Err(refuse(format!("the applet kept less than {VALUE_BYTES} bytes of slot {slot}")));
                        }
                        (READ_OK, answer[1..=VALUE_BYTES].to_vec(), 0)
                    }
                    APPLET_INCORRECT_KEY => (READ_INCORRECT_KEY, Vec::new(), 0),
                    APPLET_THROTTLE => {
                        let wait = match answer.len() >= 3 {
                            true => i64::from(u16::from_be_bytes([answer[1], answer[2]])) * 1000,
                            false => HOLDS_OFF,
                        };
                        (READ_THROTTLE, Vec::new(), wait)
                    }
                    tag => return Err(refuse(format!("the applet answered {tag:02x} of slot {slot}"))),
                };
                answered(|reply| {
                    reply.i64(wait);
                    reply.blob(&value);
                    reply.i32(said);
                })
            }
            _ => return Ok(None),
        }))
    }
}

/// Serve the weaver for as long as the program runs, and register it with
/// the service directory.
pub fn start() -> Result<()> {
    let objects: Arc<Objects<Binder>> = Arc::new(Objects::default());
    let binder = Arc::new(Binder::serving(objects.clone()).context("open the driver to serve the weaver through")?);
    for thread in 0..THREADS {
        let taking = binder.clone();
        std::thread::Builder::new()
            .name(format!("weaver-{thread}"))
            .spawn(move || {
                let Err(e) = taking.serve();
                let _ = skyward_sys::kmsg(&format!("weaver: a thread stopped taking calls: {e:#}"));
            })
            .context("start a thread to take the weaver's calls")?;
    }
    let connected = Arc::new(AtomicBool::new(false));
    let told = objects.keep(Arc::new(Told(connected.clone())));
    let weaver = objects.keep(Arc::new(Weaver { told, started: AtomicBool::new(false), connected, selected: AtomicBool::new(false) }));
    skyward_binder::service::add(&binder, SERVICE, weaver)?;
    Ok(())
}
