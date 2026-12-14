//! An optional lock on the recovery itself, independent of Android users
//! and of the keys that open their files. The file lives outside /data.
//! Someone able to replace it can remove the lock altogether.

use anyhow::{Result, anyhow, ensure};
use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;
use zeroize::Zeroizing;

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Pin,
    Password,
    Pattern,
}

impl Kind {
    /// A PIN keeps its leading zeros. A pattern lists the dots, including
    /// those passed over, numbered from one across each row.
    pub fn accepts(self, code: &str) -> bool {
        match self {
            Self::Pin => (4..=16).contains(&code.len()) && code.bytes().all(|b| b.is_ascii_digit()),
            // Only characters the recovery keyboard can enter. Spaces
            // and case are significant, including at either end.
            Self::Password => (6..=32).contains(&code.len())
                && code.bytes().all(|b| (b' '..=b'~').contains(&b))
                && code.bytes().any(|b| b.is_ascii_alphabetic())
                && code.bytes().any(|b| b.is_ascii_digit()),
            Self::Pattern => (4..=9).contains(&code.len()) && code.bytes().enumerate().all(|(i, b)| {
                (b'1'..=b'9').contains(&b) && !code.as_bytes()[..i].contains(&b)
            }),
        }
    }
}

/// The version fixes the cost and the lengths. No parameter read from a
/// file can ask the recovery to allocate more memory.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "lowercase", tag = "version")]
enum Record {
    Off {},
    V1 { kind: Kind, salt: [u8; 16], verifier: [u8; 32], failures: u32 },
}

pub struct Lock(Record);

impl Lock {
    pub fn off() -> Self {
        Self(Record::Off {})
    }

    pub fn read(text: &str) -> Result<Self> {
        serde_json::from_str(text).map(Self).map_err(|_| anyhow!("invalid recovery lock"))
    }

    pub fn text(&self) -> Result<String> {
        Ok(serde_json::to_string(&self.0)?)
    }

    pub fn kind(&self) -> Option<Kind> {
        match self.0 {
            Record::Off {} => None,
            Record::V1 { kind, .. } => Some(kind),
        }
    }

    pub fn new(kind: Kind, code: &str) -> Result<Self> {
        ensure!(kind.accepts(code), "invalid recovery credential");
        let mut salt = [0; 16];
        getrandom::fill(&mut salt).map_err(|_| anyhow!("no randomness for the recovery lock"))?;
        let verifier = derive(kind, &salt, code)?;
        Ok(Self(Record::V1 { kind, salt, verifier: *verifier, failures: 0 }))
    }

    /// Repeat the delay in full on restart. The wall clock is unreliable
    /// here and the counter is written only on an attempt.
    pub fn delay_ms(&self) -> u64 {
        match self.0 {
            Record::V1 { failures: n @ 5.., .. } => 30_000 << (n - 5).min(4),
            _ => 0,
        }
    }

    /// The caller observes delay_ms before taking an answer. Charge the
    /// try before doing the expensive work, so a restart cannot undo a
    /// persisted attempt. The caller decides how to handle write errors.
    pub fn verify(&mut self, code: &str, mut save: impl FnMut(&Self) -> Result<()>) -> Result<bool> {
        let Record::V1 { kind, salt, verifier, ref mut failures } = self.0 else {
            anyhow::bail!("no recovery lock to verify");
        };
        *failures = failures.saturating_add(1);
        save(self)?;
        if !kind.accepts(code) || !bool::from(verifier.ct_eq(&*derive(kind, &salt, code)?)) {
            return Ok(false);
        }
        self.0 = Record::V1 { kind, salt, verifier, failures: 0 };
        save(self)?;
        Ok(true)
    }
}

fn derive(kind: Kind, salt: &[u8; 16], code: &str) -> Result<Zeroizing<[u8; 32]>> {
    // scrypt with a 64 MiB working set. Domain separate the controls
    // even if the digits they send happen to coincide.
    let mut domain = [0; 17];
    domain[0] = match kind {
        Kind::Pin => 1,
        Kind::Pattern => 2,
        Kind::Password => 3,
    };
    domain[1..].copy_from_slice(salt);
    let mut out = Zeroizing::new([0; 32]);
    let params = scrypt::Params::new(16, 8, 1, out.len()).map_err(|_| anyhow!("invalid scrypt parameters"))?;
    scrypt::scrypt(code.as_bytes(), &domain, &params, &mut *out).map_err(|_| anyhow!("could not derive recovery verifier"))?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_valid_digits_and_distinct_dots_are_kept() {
        assert!(Kind::Pin.accepts("0000") && Kind::Pin.accepts("0123456789012345"));
        for bad in ["", "123", "123a", "00000000000000000", "１２３４"] {
            assert!(!Kind::Pin.accepts(bad));
        }
        assert!(Kind::Pattern.accepts("123698745"));
        for bad in ["123", "1123", "0123", "1234a"] {
            assert!(!Kind::Pattern.accepts(bad));
        }
    }

    #[test]
    fn passwords_require_both_letters_and_digits_and_fit_the_keyboard() {
        assert!(Kind::Password.accepts(" A1!b "));
        assert!(Kind::Password.accepts(&"a1".repeat(16)));
        for bad in ["123456", "abcdef", "abc12", "a12345\n", "a12345é", &"a1".repeat(17)] {
            assert!(!Kind::Password.accepts(bad));
        }
    }

    #[test]
    fn damaged_records_never_turn_the_lock_off() {
        for bad in ["", "null", "{}", r#"{"version":"v2"}"#, r#"{"version":"off","kind":"pin"}"#, r#"{"version":"v1","salt":[]}"#] {
            assert!(Lock::read(bad).is_err());
        }
        assert!(Lock::read(&Lock::off().text().unwrap()).unwrap().kind().is_none());
    }

    #[test]
    fn attempts_survive_restart_and_only_a_durable_success_opens_the_lock() -> Result<()> {
        let mut lock = Lock::new(Kind::Pin, "00123")?;
        for wait in [0, 0, 0, 0, 30000, 60000, 120000, 240000, 480000, 480000] {
            assert!(!lock.verify("123", |_| Ok(()))?);
            lock = Lock::read(&lock.text()?)?;
            assert_eq!(lock.delay_ms(), wait);
        }
        assert!(lock.verify("00123", |_| anyhow::bail!("read only")).is_err());
        assert!(lock.verify("00123", |_| Ok(()))?);
        assert_eq!(lock.delay_ms(), 0);
        Ok(())
    }

    #[test]
    fn changing_the_kind_does_not_make_a_pin_a_pattern() -> Result<()> {
        let text = Lock::new(Kind::Pin, "1236")?.text()?;
        let mut changed = Lock::read(&text.replace("pin", "pattern"))?;
        assert!(!changed.verify("1236", |_| Ok(()))?);
        Ok(())
    }
}
