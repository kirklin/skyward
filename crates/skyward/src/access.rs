//! The same challenge guards startup and changes in Settings. Cancelling
//! at any step leaves the old credential in place.

use anyhow::{Context, Result, ensure};
use skyward_crypto::access::{Kind, Lock};
use skyward_ui::app::{AccessMethod, Answer, Keys, Prompt};
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

/// On a mounted filesystem only a missing record means first use. In
/// particular, a broken link cannot stand in for an absent record.
pub fn read(file: &Path) -> Result<Lock> {
    let folder = file.parent().context("recovery lock has no parent")?;
    for path in [folder, file] {
        match fs::symlink_metadata(path) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Lock::off()),
            Err(e) => return Err(e).context("stat recovery lock"),
            Ok(meta) if path == folder => ensure!(meta.is_dir(), "invalid recovery lock folder"),
            Ok(meta) => ensure!(meta.is_file() && meta.len() <= 1024, "invalid recovery lock file"),
        }
    }
    Lock::read(&fs::read_to_string(file).context("read recovery lock")?)
}

pub fn method(lock: &Lock) -> AccessMethod {
    match lock.kind() {
        None => AccessMethod::Off,
        Some(Kind::Pin) => AccessMethod::Pin,
        Some(Kind::Password) => AccessMethod::Password,
        Some(Kind::Pattern) => AccessMethod::Pattern,
    }
}

fn keys(kind: Kind) -> Keys {
    match kind {
        Kind::Pin => Keys::Digits,
        Kind::Password => Keys::Letters,
        Kind::Pattern => Keys::Pattern,
    }
}

/// With no change requested, true alone admits the caller to recovery.
/// Otherwise true means the change has been saved.
pub fn run(
    mut lock: Lock,
    change: Option<AccessMethod>,
    mut ask: impl FnMut(Prompt, Keys, bool, u64) -> Result<Option<Answer>>,
    save: impl Fn(&Lock) -> Result<()>,
) -> Result<bool> {
    if let Some(kind) = lock.kind() {
        let prompt = if change.is_none() { Prompt::Start } else { Prompt::Current };
        let mut wrong = false;
        loop {
            let Some(answer) = ask(prompt, keys(kind), wrong, lock.delay_ms())? else { return Ok(false) };
            if lock.verify(&answer.0, &save)? {
                break;
            }
            wrong = true;
        }
    }
    let kind = match change {
        None => return Ok(true),
        Some(AccessMethod::Off) => {
            save(&Lock::off())?;
            return Ok(true);
        }
        Some(AccessMethod::Pin) => Kind::Pin,
        Some(AccessMethod::Password) => Kind::Password,
        Some(AccessMethod::Pattern) => Kind::Pattern,
    };
    let mut prompt = Prompt::New;
    let mut wrong = false;
    loop {
        let Some(first) = ask(prompt, keys(kind), wrong, 0)? else { return Ok(false) };
        wrong = true;
        if !kind.accepts(&first.0) {
            prompt = Prompt::Invalid;
            continue;
        }
        let Some(second) = ask(Prompt::Repeat, keys(kind), false, 0)? else { return Ok(false) };
        if first == second {
            save(&Lock::new(kind, &first.0)?)?;
            return Ok(true);
        }
        prompt = Prompt::New;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn answer(code: &str) -> Option<Answer> {
        Some(Answer(code.to_owned().into()))
    }

    #[test]
    fn a_missing_record_is_distinct_from_an_unreadable_one() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let file = folder.path().join("access.json");
        assert!(read(&file)?.kind().is_none());
        fs::write(&file, "")?;
        assert!(read(&file).is_err());
        fs::write(&file, " ".repeat(1024) + &Lock::off().text()?)?;
        assert!(read(&file).is_err());
        #[cfg(unix)]
        {
            let link = folder.path().join("link");
            std::os::unix::fs::symlink("missing", &link)?;
            assert!(read(&link).is_err());
            assert!(read(&link.join("access.json")).is_err());
        }
        Ok(())
    }

    #[test]
    fn first_start_needs_no_input_or_write() -> Result<()> {
        assert_eq!(method(&Lock::off()), AccessMethod::Off);
        assert!(run(Lock::off(), None, |_, _, _, _| panic!(), |_| panic!())?);
        Ok(())
    }

    #[test]
    fn mismatched_or_cancelled_setup_writes_nothing() -> Result<()> {
        for change in [AccessMethod::Pin, AccessMethod::Pattern] {
            let mut steps = [Prompt::New, Prompt::Repeat, Prompt::New].into_iter();
            let mut replies = [answer("1236"), answer("1235"), None].into_iter();
            assert!(!run(Lock::off(), Some(change), |prompt, _, _, _| {
                assert_eq!(Some(prompt), steps.next());
                Ok(replies.next().unwrap())
            }, |_| panic!())?);
        }
        Ok(())
    }

    #[test]
    fn mixed_passwords_use_the_full_keyboard_and_keep_case_across_restart() -> Result<()> {
        let text = RefCell::new(String::new());
        let save = |lock: &Lock| { text.replace(lock.text()?); Ok(()) };
        let mut replies = [
            (Prompt::New, "letters"),
            (Prompt::Invalid, "Ab 12!"),
            (Prompt::Repeat, "Ab 12!"),
        ].into_iter();
        assert!(run(Lock::off(), Some(AccessMethod::Password), |prompt, keys, wrong, _| {
            let (expected, code) = replies.next().unwrap();
            assert_eq!((prompt, keys, wrong), (expected, Keys::Letters, expected == Prompt::Invalid));
            Ok(answer(code))
        }, save)?);
        let lock = Lock::read(&text.borrow())?;
        assert_eq!(method(&lock), AccessMethod::Password);
        let mut attempts = ["ab 12!", "Ab 12!"].into_iter();
        assert!(run(lock, None, |prompt, keys, _, _| {
            assert_eq!((prompt, keys), (Prompt::Start, Keys::Letters));
            Ok(answer(attempts.next().unwrap()))
        }, save)?);
        assert!(attempts.next().is_none());
        Ok(())
    }

    #[test]
    fn changing_or_removing_the_lock_requires_the_current_answer() -> Result<()> {
        let text = RefCell::new(String::new());
        let save = |lock: &Lock| { text.replace(lock.text()?); Ok(()) };
        assert!(run(Lock::off(), Some(AccessMethod::Pattern), |_, _, _, _| Ok(answer("1236")), save)?);
        for change in [None, Some(AccessMethod::Pin), Some(AccessMethod::Password), Some(AccessMethod::Off)] {
            let lock = Lock::read(&text.borrow())?;
            assert!(!run(lock, change, |prompt, control, _, _| {
                assert_eq!(prompt, if change.is_some() { Prompt::Current } else { Prompt::Start });
                assert_eq!(control, Keys::Pattern);
                Ok(None)
            }, save)?);
        }
        let lock = Lock::read(&text.borrow())?;
        assert!(run(lock, Some(AccessMethod::Off), |_, _, _, _| Ok(answer("1236")), save)?);
        assert!(Lock::read(&text.borrow())?.kind().is_none());
        Ok(())
    }
}
