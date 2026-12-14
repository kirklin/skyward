//! The same challenge guards startup and changes in Settings. Cancelling
//! at any step leaves the old credential in place.

use anyhow::{Context, Result, ensure};
use skyward_crypto::access::{Kind, Lock};
use skyward_sys::{Power, bcb};
use skyward_ui::app::{AccessMethod, Answer, Keys, Prompt, Target};
use std::fs;
use std::io::ErrorKind;
use std::path::Path;

/// A plain request to enter recovery would bring the user straight
/// back here. Only retire that request on an explicit system restart.
/// Pending work belongs to the authenticated recovery, including when
/// rebooting back into it. Never select another slot here.
pub fn prepare_restart(target: Target, misc: &Path) -> Result<Option<Power>> {
    match target {
        Target::Recovery => Ok(Some(Power::Recovery)),
        Target::System => {
            let message = bcb::read(misc)?;
            let request = message.request();
            if !matches!(request.work, bcb::Work::Menu | bcb::Work::Exit) || !request.unknown.is_empty() {
                return Ok(None);
            }
            match message.command.as_str() {
                "" => {}
                // Preserve the status, stage and other fields of misc.
                "boot-recovery" => bcb::write(misc, &bcb::Bcb::default())?,
                _ => return Ok(None),
            }
            Ok(Some(Power::System))
        }
        _ => Ok(None),
    }
}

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

/// Keep the normal recovery path available for repairing a damaged
/// metadata partition. Only a read failure gets this treatment.
pub fn startup(record: Result<Lock>, prompt: impl FnOnce(Lock) -> Result<Outcome>) -> Result<Outcome> {
    match record {
        Err(_) => Ok(Outcome::Granted(None)),
        Ok(lock) if lock.kind().is_none() => Ok(Outcome::Granted(Some(AccessMethod::Off))),
        Ok(lock) => prompt(lock),
    }
}

pub enum Reply {
    Answer(Answer),
    Cancelled,
    RestartRequested,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    /// None means the lock could not be read. Keep it distinct from Off.
    Granted(Option<AccessMethod>),
    RestartRequested,
    Cancelled,
    Saved,
}

pub fn run(
    mut lock: Lock,
    change: Option<AccessMethod>,
    mut ask: impl FnMut(Prompt, Keys, bool, u64) -> Result<Reply>,
    save: impl Fn(&Lock) -> Result<()>,
) -> Result<Outcome> {
    if let Some(kind) = lock.kind() {
        let prompt = if change.is_none() { Prompt::Start } else { Prompt::Current };
        let mut wrong = false;
        loop {
            let answer = match ask(prompt, keys(kind), wrong, lock.delay_ms())? {
                Reply::Answer(answer) => answer,
                Reply::RestartRequested if change.is_none() => return Ok(Outcome::RestartRequested),
                _ => return Ok(Outcome::Cancelled),
            };
            if lock.verify(&answer.0, &save)? {
                break;
            }
            wrong = true;
        }
    }
    let kind = match change {
        None => return Ok(Outcome::Granted(Some(method(&lock)))),
        Some(AccessMethod::Off) => {
            save(&Lock::off())?;
            return Ok(Outcome::Saved);
        }
        Some(AccessMethod::Pin) => Kind::Pin,
        Some(AccessMethod::Password) => Kind::Password,
        Some(AccessMethod::Pattern) => Kind::Pattern,
    };
    let mut prompt = Prompt::New;
    let mut wrong = false;
    loop {
        let Reply::Answer(first) = ask(prompt, keys(kind), wrong, 0)? else { return Ok(Outcome::Cancelled) };
        wrong = true;
        if !kind.accepts(&first.0) {
            prompt = Prompt::Invalid;
            continue;
        }
        let Reply::Answer(second) = ask(Prompt::Repeat, keys(kind), false, 0)? else { return Ok(Outcome::Cancelled) };
        if first == second {
            save(&Lock::new(kind, &first.0)?)?;
            return Ok(Outcome::Saved);
        }
        prompt = Prompt::New;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    fn answer(code: &str) -> Reply {
        Reply::Answer(Answer(code.to_owned().into()))
    }

    #[test]
    fn only_an_explicit_system_restart_retires_a_plain_recovery_request() -> Result<()> {
        let misc = tempfile::NamedTempFile::new()?;
        let at = misc.path();
        fs::write(at, [0x55; 4096])?;
        let message = bcb::Bcb { command: "boot-recovery".into(), args: vec!["--locale=zh-CN".into()] };
        bcb::write(at, &message)?;
        let before = fs::read(at)?;
        assert_eq!(prepare_restart(Target::Recovery, at)?, Some(Power::Recovery));
        assert_eq!(fs::read(at)?, before);
        assert_eq!(prepare_restart(Target::System, at)?, Some(Power::System));
        assert_eq!(bcb::read(at)?, bcb::Bcb::default());
        let after = fs::read(at)?;
        assert_eq!(after[32..64], before[32..64]);
        assert_eq!(after[832..], before[832..]);
        assert_eq!(prepare_restart(Target::System, at)?, Some(Power::System));
        assert_eq!(fs::read(at)?, after);
        Ok(())
    }

    #[test]
    fn a_locked_restart_cannot_discard_pending_work_or_select_other_targets() -> Result<()> {
        let misc = tempfile::NamedTempFile::new()?;
        let at = misc.path();
        fs::write(at, [0; 2048])?;
        for arg in ["--wipe_data", "--update_package=/update.zip", "--sideload", "--fastboot", "--rescue", "--future-option"] {
            let message = bcb::Bcb { command: "boot-recovery".into(), args: vec![arg.into()] };
            bcb::write(at, &message)?;
            assert_eq!(prepare_restart(Target::System, at)?, None);
            assert_eq!(prepare_restart(Target::Recovery, at)?, Some(Power::Recovery));
            assert_eq!(bcb::read(at)?, message);
        }
        fs::write(at, [0xff; 2048])?;
        assert!(prepare_restart(Target::System, at).is_err());
        assert_eq!(prepare_restart(Target::Recovery, at)?, Some(Power::Recovery));
        for target in [Target::Bootloader, Target::Fastboot, Target::Edl, Target::PowerOff] {
            assert_eq!(prepare_restart(target, at)?, None);
        }
        assert_eq!(fs::read(at)?, [0xff; 2048]);
        Ok(())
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
    fn the_keyboard_keeps_one_extra_character_to_reject_an_overlong_credential() {
        use skyward_ui::app::Access;
        for (kind, prefix) in [(Kind::Pin, "0"), (Kind::Password, "a1")] {
            let input = Access { prompt: Prompt::New, keys: keys(kind), checking: false };
            let longest = prefix.to_owned() + &"0".repeat(input.capacity() - 1 - prefix.len());
            assert!(kind.accepts(&longest));
            assert!(!kind.accepts(&(longest + "0")));
        }
    }

    #[test]
    fn first_start_needs_no_input_or_write() -> Result<()> {
        assert_eq!(method(&Lock::off()), AccessMethod::Off);
        assert_eq!(startup(Ok(Lock::off()), |_| panic!())?, Outcome::Granted(Some(AccessMethod::Off)));
        Ok(())
    }

    #[test]
    fn mismatched_or_cancelled_setup_writes_nothing() -> Result<()> {
        for change in [AccessMethod::Pin, AccessMethod::Pattern] {
            let mut steps = [Prompt::New, Prompt::Repeat, Prompt::New].into_iter();
            let mut replies = [answer("1236"), answer("1235"), Reply::Cancelled].into_iter();
            assert_eq!(run(Lock::off(), Some(change), |prompt, _, _, _| {
                assert_eq!(Some(prompt), steps.next());
                Ok(replies.next().unwrap())
            }, |_| panic!())?, Outcome::Cancelled);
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
        assert_eq!(run(Lock::off(), Some(AccessMethod::Password), |prompt, keys, wrong, _| {
            let (expected, code) = replies.next().unwrap();
            assert_eq!((prompt, keys, wrong), (expected, Keys::Letters, expected == Prompt::Invalid));
            Ok(answer(code))
        }, save)?, Outcome::Saved);
        let lock = Lock::read(&text.borrow())?;
        assert_eq!(method(&lock), AccessMethod::Password);
        let mut attempts = ["ab 12!", "Ab 12!"].into_iter();
        assert_eq!(run(lock, None, |prompt, keys, _, _| {
            assert_eq!((prompt, keys), (Prompt::Start, Keys::Letters));
            Ok(answer(attempts.next().unwrap()))
        }, save)?, Outcome::Granted(Some(AccessMethod::Password)));
        assert!(attempts.next().is_none());
        Ok(())
    }

    #[test]
    fn settings_require_the_current_answer_before_changing_or_removing_the_lock() -> Result<()> {
        let text = RefCell::new(String::new());
        let save = |lock: &Lock| { text.replace(lock.text()?); Ok(()) };
        assert_eq!(run(Lock::off(), Some(AccessMethod::Pattern), |_, _, _, _| Ok(answer("1236")), save)?, Outcome::Saved);
        for change in [None, Some(AccessMethod::Pin), Some(AccessMethod::Password), Some(AccessMethod::Off)] {
            let lock = Lock::read(&text.borrow())?;
            assert_eq!(run(lock, change, |prompt, control, _, _| {
                assert_eq!(prompt, if change.is_some() { Prompt::Current } else { Prompt::Start });
                assert_eq!(control, Keys::Pattern);
                Ok(Reply::Cancelled)
            }, save)?, Outcome::Cancelled);
        }
        let lock = Lock::read(&text.borrow())?;
        assert_eq!(run(lock, Some(AccessMethod::Off), |_, _, _, _| Ok(answer("1236")), save)?, Outcome::Saved);
        assert!(Lock::read(&text.borrow())?.kind().is_none());
        Ok(())
    }

    #[test]
    fn a_read_error_allows_repair_but_a_verification_error_does_not() -> Result<()> {
        assert_eq!(startup(Err(anyhow::anyhow!("mount")), |_| panic!())?, Outcome::Granted(None));
        let lock = Lock::new(Kind::Pin, "0012")?;
        let text = lock.text()?;
        assert!(startup(Ok(lock), |lock| {
            run(lock, None, |_, _, _, _| Ok(answer("0012")), |_| anyhow::bail!("read only"))
        }).is_err());
        for (reply, outcome) in [
            (Reply::Cancelled, Outcome::Cancelled),
            (Reply::RestartRequested, Outcome::RestartRequested),
        ] {
            let mut reply = Some(reply);
            assert_eq!(run(Lock::read(&text)?, None, |_, _, _, _| Ok(reply.take().unwrap()), |_| panic!())?, outcome);
        }
        Ok(())
    }

    #[test]
    fn a_wrong_answer_cannot_disable_the_lock_or_grant_access() -> Result<()> {
        let lock = Lock::new(Kind::Pin, "0123")?;
        let text = RefCell::new(lock.text()?);
        for change in [None, Some(AccessMethod::Off)] {
            let saved = Lock::read(&text.borrow())?;
            let mut replies = [answer("1243"), Reply::Cancelled].into_iter();
            let result = run(saved, change, |_, _, _, _| Ok(replies.next().unwrap()), |record| {
                text.replace(record.text()?);
                Ok(())
            })?;
            assert_eq!(result, Outcome::Cancelled);
            assert_eq!(method(&Lock::read(&text.borrow())?), AccessMethod::Pin);
        }
        Ok(())
    }

    #[test]
    fn repair_access_leaves_an_unreadable_record_intact() -> Result<()> {
        let folder = tempfile::tempdir()?;
        let file = folder.path().join("access.json");
        fs::write(&file, "broken")?;
        assert_eq!(startup(read(&file), |_| panic!())?, Outcome::Granted(None));
        assert_eq!(fs::read_to_string(&file)?, "broken");
        Ok(())
    }
}
