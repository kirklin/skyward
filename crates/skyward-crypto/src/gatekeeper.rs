//! Having the phone's secure world check a credential. The secure world
//! keeps what it needs to recognise each credential, counts the wrong
//! answers, and holds off further tries once there have been too many; none
//! of that can be worked around from outside. What it hands back for a
//! right answer is the note the key service wants before it will use a key
//! the credential guards.
//!
//! A phone has one of two kinds of credential service: the newer kind,
//! registered with the service directory, or the older kind, a hardware
//! service reached over the other driver. The newer kind is taken where the
//! phone describes one, as Android's own gatekeeperd takes it.

// The calls and answers serve the phone's own driver and the host tests.
#![cfg_attr(not(target_os = "android"), allow(dead_code))]

use crate::refused::Refused;
use crate::token::Token;
use anyhow::{bail, Context, Result};
use skyward_binder::hidl::{Answer, Message};
use skyward_binder::parcel::{Parcel, Reader};
use skyward_binder::status;

/// The newer kind, as it registers with the service directory.
pub const SERVICE: &str = "android.hardware.gatekeeper.IGatekeeper/default";
const INTERFACE: &str = "android.hardware.gatekeeper.IGatekeeper";

/// The older kind, a hardware service.
pub const HARDWARE_SERVICE: &str = "android.hardware.gatekeeper@1.0::IGatekeeper";
const INSTANCE: &str = "default";

/// The method that checks a credential, as each kind numbers its methods.
const VERIFY: u32 = 4;
const HARDWARE_VERIFY: u32 = 2;

/// How the older kind answers.
const RIGHT: i32 = 0;
const RIGHT_BUT_RENEW: i32 = 1;
const HOLDING_OFF: i32 = -2;

/// How the newer kind says it holds off further tries: in its answer,
/// which then tells how long, or as its own error, which does not.
const RETRY_TIMEOUT: i32 = -2;

/// How long the older kind's answer itself is: what it says, how long the
/// caller must wait, and the frame for the note.
const ANSWER_BYTES: usize = 24;

/// Where the note's frame says how long the note is.
const NOTE_LENGTH: std::ops::Range<usize> = 16..20;

/// The call that has the newer kind check `password` against what it
/// recognises in `slot`. Nothing asked for the note, so it answers no
/// challenge.
fn ask(slot: u32, enrolled: &[u8], password: &[u8]) -> Parcel {
    let mut call = Parcel::call(INTERFACE);
    call.i32(slot as i32);
    call.i64(0);
    call.blob(enrolled);
    call.blob(password);
    call
}

/// What the newer kind answered: the note it wrote for a right answer. A
/// credential it turned down fails as the [`Refused`] it is.
fn note(read: &mut Reader) -> Result<Token> {
    if let Err(e) = status::ok(read) {
        return Err(match status::refused_with(&e) {
            Some(RETRY_TIMEOUT) => e.context(Refused::HoldingOff(None)),
            Some(_) => e.context(Refused::Wrong),
            None => e.context("have the secure world check the credential"),
        });
    }
    let end = read.structure().context("read what the secure world said about the credential")?;
    // How it took the credential: right, where nothing is below zero, with
    // whether it is to be enrolled again; then how long to wait, which a
    // right answer leaves at nothing.
    let said = read.i32().context("read how the secure world took the credential")?;
    let wait = read.i32().context("read how long the secure world asks to wait")?;
    match said {
        0.. => {}
        RETRY_TIMEOUT => bail!(Refused::holding_off(wait.into())),
        _ => bail!(Refused::Wrong),
    }
    let note = written(read).context("read the note the secure world wrote")?;
    read.go(end)?;
    Ok(note)
}

/// A note as the newer kind hands it over: a structure of its own, with
/// the time it was written a structure inside it.
fn written(read: &mut Reader) -> Result<Token> {
    let end = read.structure()?;
    let challenge = read.i64()?;
    let user = read.i64()?;
    let authenticator = read.i64()?;
    let kind = read.i32()?;
    let at = read.structure()?;
    let when = read.i64()?;
    read.go(at)?;
    let mac = read.blob()?;
    read.go(end)?;
    if mac.is_empty() {
        bail!("the secure world took the credential but wrote no note for the key service");
    }
    Ok(Token { challenge, user, authenticator, kind, when, mac })
}

/// The call that has the older kind check `password` against `slot`.
fn ask_hardware(slot: u32, enrolled: &[u8], password: &[u8]) -> Message {
    let mut call = Message::call(HARDWARE_SERVICE);
    call.u32(slot);
    call.u64(0);
    call.bytes(enrolled);
    call.bytes(password);
    call
}

/// What the older kind answered: the note it wrote for a right answer.
fn hardware_note(read: &mut Answer) -> Result<Token> {
    read.status().context("have the secure world check the credential")?;
    took(read.pointed().context("read what the secure world said about the credential")?)?;
    let note = read.pointed().context("read the note the secure world wrote")?;
    Token::of(note)
}

/// Whether the older kind's answer took the credential and wrote a note
/// for it. A credential it turned down fails as the [`Refused`] it is.
fn took(answer: &[u8]) -> Result<()> {
    if answer.len() < ANSWER_BYTES {
        bail!("the secure world answered {} bytes about the credential", answer.len());
    }
    let said = i32::from_le_bytes(answer[0..4].try_into().expect("four bytes"));
    let wait = i32::from_le_bytes(answer[4..8].try_into().expect("four bytes"));
    let length = u32::from_le_bytes(answer[NOTE_LENGTH].try_into().expect("four bytes"));
    match said {
        RIGHT | RIGHT_BUT_RENEW => {}
        HOLDING_OFF => bail!(Refused::holding_off(wait.into())),
        _ => bail!(Refused::Wrong),
    }
    if length == 0 {
        bail!("the secure world took the credential but wrote no note for the key service");
    }
    Ok(())
}

/// The phone's credential service, as this program talks to it.
#[cfg(target_os = "android")]
pub enum Gatekeeper<'a> {
    Newer(skyward_binder::driver::Handle<'a>),
    Older(skyward_binder::driver::Handle<'a>),
}

#[cfg(target_os = "android")]
impl<'a> Gatekeeper<'a> {
    /// Reach the running credential service: the newer kind through
    /// `binder` where the phone describes one, the older kind through
    /// `hardware` otherwise. Say so where it is not running.
    pub fn open(binder: &'a skyward_binder::driver::Binder, hardware: &'a skyward_binder::driver::Binder) -> Result<Gatekeeper<'a>> {
        use skyward_binder::{hidl, service};
        let not_running = |name: &str| format!("{name} is not running; the phone's credential service has to be started first");
        if service::declared(binder, SERVICE).unwrap_or(false) {
            let device = service::find(binder, SERVICE)?.with_context(|| not_running(SERVICE))?;
            return Ok(Gatekeeper::Newer(device));
        }
        let device = hidl::find(hardware, HARDWARE_SERVICE, INSTANCE)?.with_context(|| not_running(HARDWARE_SERVICE))?;
        Ok(Gatekeeper::Older(device))
    }

    /// What the service says it serves. This changes nothing and takes no
    /// credential, so it is what to call to see that the service answers.
    pub fn serves(&self) -> Result<String> {
        match self {
            Gatekeeper::Newer(device) => skyward_binder::service::interface(device),
            Gatekeeper::Older(device) => skyward_binder::hidl::describes(device),
        }
    }

    /// Which version of its interface the newer kind serves, which it
    /// answers only once it has taken the call as one for that interface.
    /// The older kind numbers its version in its own name, and has none to
    /// answer.
    pub fn version(&self) -> Result<Option<i32>> {
        match self {
            Gatekeeper::Newer(device) => skyward_binder::service::version(device, INTERFACE).map(Some),
            Gatekeeper::Older(_) => Ok(None),
        }
    }

    /// Have the secure world check `password` against what it recognises
    /// in `slot`, and give back the note it writes for a right answer.
    /// `enrolled` is what the phone recorded when that slot was enrolled.
    /// A phone keeps more than one slot for a user: one for what they
    /// type and one for the secret behind it.
    ///
    /// A wrong answer is counted against the slot by the secure world, so
    /// this is not something to call twice over on a guess.
    pub fn verify(&self, slot: u32, enrolled: &[u8], password: &[u8]) -> Result<Token> {
        let what = "have the secure world check the credential";
        match self {
            Gatekeeper::Newer(device) => {
                let reply = device.transact(VERIFY, &ask(slot, enrolled, password)).context(what)?;
                note(&mut reply.read())
            }
            Gatekeeper::Older(device) => {
                let reply = device.transact(HARDWARE_VERIFY, &ask_hardware(slot, enrolled, password)).context(what)?;
                hardware_note(&mut Answer::new(reply.bytes()))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// A structure as the other side writes it: that it is there, how long
    /// it is, then its fields.
    fn structure(p: &mut Parcel, fields: impl FnOnce(&mut Parcel)) {
        p.i32(1);
        let at = p.here();
        p.i32(0);
        fields(p);
        let size = (p.here() - at) as i32;
        p.fill(at, size);
    }

    /// A note as the newer kind writes it, in a reply that went through.
    fn answered(mac: &[u8]) -> Vec<u8> {
        said(0, 0, mac)
    }

    /// A reply of the newer kind that went through: how it took the
    /// credential, how long it asks to wait, and the note it wrote.
    fn said(how: i32, wait: i32, mac: &[u8]) -> Vec<u8> {
        let mut p = Parcel::default();
        p.i32(0);
        structure(&mut p, |p| {
            p.i32(how);
            p.i32(wait);
            structure(p, |p| {
                p.i64(0);
                p.i64(0x253c_22c3_acbb_a741);
                p.i64(9);
                p.i32(1);
                structure(p, |p| p.i64(1_700_000_000));
                p.blob(mac);
            });
        });
        p.bytes().to_vec()
    }

    fn refused(code: i32) -> Vec<u8> {
        let mut p = Parcel::default();
        p.i32(-8);
        p.string("");
        p.i32(0);
        p.i32(code);
        p.bytes().to_vec()
    }

    #[test]
    fn the_newer_kind_is_asked_with_the_slot_the_enrolment_and_the_password() {
        let call = ask(100_000, &[1; 58], &[2; 64]);
        let mut r = Reader::new(call.bytes());
        for _ in 0..3 {
            r.i32().unwrap();
        }
        assert_eq!(r.string().unwrap(), INTERFACE);
        assert_eq!(r.i32().unwrap(), 100_000);
        assert_eq!(r.i64().unwrap(), 0, "no challenge");
        assert_eq!(r.blob().unwrap(), vec![1; 58]);
        assert_eq!(r.blob().unwrap(), vec![2; 64]);
        assert_eq!(r.here(), call.bytes().len());
    }

    #[test]
    fn the_newer_kind_hands_over_the_note_field_by_field() {
        let reply = answered(&[0xAB; 32]);
        let token = note(&mut Reader::new(&reply)).unwrap();
        assert_eq!(
            token,
            Token { challenge: 0, user: 0x253c_22c3_acbb_a741, authenticator: 9, kind: 1, when: 1_700_000_000, mac: vec![0xAB; 32] }
        );
    }

    #[test]
    fn the_newer_kinds_refusals_are_told_apart() {
        let told = |reply: &[u8]| Refused::told_by(&note(&mut Reader::new(reply)).unwrap_err());
        assert_eq!(told(&refused(-1)), Some(Refused::Wrong));
        assert_eq!(told(&refused(RETRY_TIMEOUT)), Some(Refused::HoldingOff(None)), "its own error tells no length of time");
        assert_eq!(told(&said(RETRY_TIMEOUT, 30_000, &[])), Some(Refused::HoldingOff(Some(Duration::from_secs(30)))), "its answer does");
        assert_eq!(told(&said(-1, 0, &[])), Some(Refused::Wrong));
        assert_eq!(told(&answered(&[])), None, "a right answer with no note is no refusal");
        assert!(note(&mut Reader::new(&said(1, 0, &[0xAB; 32]))).is_ok(), "right, and to be enrolled again");
    }

    /// What the older kind says about a credential: how it took it, how
    /// long it asks to wait, and how long the note it wrote is.
    fn hardware_said(how: i32, wait: i32, note: u32) -> Vec<u8> {
        let mut answer = vec![0; ANSWER_BYTES];
        answer[0..4].copy_from_slice(&how.to_le_bytes());
        answer[4..8].copy_from_slice(&wait.to_le_bytes());
        answer[NOTE_LENGTH].copy_from_slice(&note.to_le_bytes());
        answer
    }

    #[test]
    fn the_older_kinds_refusals_are_told_apart() {
        let told = |answer: &[u8]| Refused::told_by(&took(answer).unwrap_err());
        assert!(took(&hardware_said(RIGHT, 0, 69)).is_ok());
        assert!(took(&hardware_said(RIGHT_BUT_RENEW, 0, 69)).is_ok());
        assert_eq!(told(&hardware_said(HOLDING_OFF, 29_001, 0)), Some(Refused::HoldingOff(Some(Duration::from_millis(29_001)))));
        assert_eq!(told(&hardware_said(-1, 0, 0)), Some(Refused::Wrong));
        assert_eq!(told(&hardware_said(RIGHT, 0, 0)), None, "a right answer with no note is no refusal");
        assert_eq!(told(&[0; 8]), None, "nor is an answer cut short");
    }
}
