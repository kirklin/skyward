//! twrp as scripts written for TWRP and OrangeFox run it in the recovery:
//! `twrp sideload`, which leaves the recovery waiting for `adb sideload`, as
//! its menu's ADB sideload does. It asks the recovery over its socket and
//! says what the recovery answered: it ends with 0 once sideload waits,
//! with 2 when the recovery is busy or refuses, which it says why, and with
//! 3 when no answer came: the recovery could not be reached, or did not
//! answer in time, and how the phone stands is to be read from it (`adb
//! get-state`). The recovery starts sideload only once its answer has gone
//! out, so a twrp that gave up waiting leaves no sideload behind it. The
//! answer goes out before the port leaves adb for sideload, so an adb shell
//! that ran it may close without showing it; the computer sees the phone in
//! sideload then. The other commands of TWRP's are not this recovery's.

use super::Io;
use skyward_sys::control::{self, Request};
use std::ffi::OsString;
use std::path::Path;

/// How twrp ends.
const DONE: i32 = 0;
const MISUSED: i32 = 1;
const FAILED: i32 = 2;
const UNKNOWN: i32 = 3;

const USAGE: &str = "usage: twrp sideload\n";

/// What `args` ask the recovery for.
fn asked(args: &[OsString]) -> Result<Request, String> {
    match args.iter().map(|a| a.to_str()).collect::<Vec<_>>().as_slice() {
        [Some("sideload")] => Ok(Request::Sideload),
        [] => Err("no command".into()),
        [Some(command), ..] if *command != "sideload" => Err(format!("{command} is not a command this recovery takes")),
        _ => Err("sideload takes nothing after it".into()),
    }
}

pub(super) fn run(args: &[OsString], io: &mut Io) -> i32 {
    run_with(args, io, |request| control::ask(Path::new(control::SOCKET), request))
}

/// `skyward sideload`: the same request and the same answers, under
/// Skyward's own name, for scripts written for this recovery.
pub(super) fn sideload(io: &mut Io) -> i32 {
    tell("skyward sideload", io, control::ask(Path::new(control::SOCKET), Request::Sideload))
}

/// Run twrp, asking the recovery with `ask`.
fn run_with(args: &[OsString], io: &mut Io, ask: impl FnOnce(Request) -> anyhow::Result<Option<String>>) -> i32 {
    let request = match asked(args) {
        Ok(request) => request,
        Err(why) => {
            let _ = write!(io.errors, "twrp: {why}\n{USAGE}");
            return MISUSED;
        }
    };
    tell("twrp", io, ask(request))
}

/// Say what the recovery answered, as `name`, and give the status that
/// tells it: 0 for yes, 2 for no, 3 for no answer.
fn tell(name: &str, io: &mut Io, answer: anyhow::Result<Option<String>>) -> i32 {
    match answer {
        Ok(Some(answer)) if control::accepted(&answer) => {
            let _ = writeln!(io.output, "{answer}");
            DONE
        }
        Ok(Some(answer)) => {
            let _ = writeln!(io.errors, "{name}: {answer}");
            FAILED
        }
        Ok(None) => {
            let _ = writeln!(io.errors, "{name}: the recovery gave no answer");
            UNKNOWN
        }
        Err(e) => {
            let _ = writeln!(io.errors, "{name}: {e:#}");
            UNKNOWN
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn twrp(args: &[&str], answer: anyhow::Result<Option<String>>) -> (i32, String, String, Option<Request>) {
        let args: Vec<OsString> = args.iter().map(OsString::from).collect();
        let (mut output, mut errors) = (Vec::new(), Vec::new());
        let mut asked = None;
        let code = run_with(&args, &mut Io { input: &mut std::io::empty(), output: &mut output, errors: &mut errors }, |request| {
            asked = Some(request);
            answer
        });
        (code, String::from_utf8(output).unwrap(), String::from_utf8(errors).unwrap(), asked)
    }

    #[test]
    fn sideload_asks_the_recovery_and_says_what_it_answered() {
        let (code, out, err, asked) = twrp(&["sideload"], Ok(Some("ok".into())));
        assert_eq!((code, out.as_str(), err.as_str(), asked), (DONE, "ok\n", "", Some(Request::Sideload)));
        let (code, out, _, _) = twrp(&["sideload"], Ok(Some("ok: waiting for adb sideload already".into())));
        assert_eq!((code, out.as_str()), (DONE, "ok: waiting for adb sideload already\n"));
    }

    #[test]
    fn a_busy_or_refusing_recovery_fails_with_its_reason() {
        let (code, out, err, _) = twrp(&["sideload"], Ok(Some("busy: an install is under way".into())));
        assert_eq!((code, out.as_str(), err.as_str()), (FAILED, "", "twrp: busy: an install is under way\n"));
    }

    #[test]
    fn skyward_sideload_answers_as_twrp_does_under_its_own_name() {
        let (mut output, mut errors) = (Vec::new(), Vec::new());
        let mut io = Io { input: &mut std::io::empty(), output: &mut output, errors: &mut errors };
        assert_eq!(tell("skyward sideload", &mut io, Ok(Some("busy: fastboot runs".into()))), FAILED);
        assert_eq!(tell("skyward sideload", &mut io, Ok(Some("ok".into()))), DONE);
        assert_eq!(tell("skyward sideload", &mut io, Ok(None)), UNKNOWN);
        assert_eq!(String::from_utf8(output).unwrap(), "ok\n");
        assert_eq!(String::from_utf8(errors).unwrap(), "skyward sideload: busy: fastboot runs\nskyward sideload: the recovery gave no answer\n");
    }

    #[test]
    fn no_answer_is_neither_yes_nor_no() {
        let (code, _, err, _) = twrp(&["sideload"], Err(anyhow::anyhow!("the recovery closed the socket without answering")));
        assert_eq!((code, err.as_str()), (UNKNOWN, "twrp: the recovery closed the socket without answering\n"));
        let (code, _, _, _) = twrp(&["sideload"], Ok(None));
        assert_eq!(code, UNKNOWN);
    }

    #[test]
    fn anything_but_sideload_asks_nothing() {
        for args in [&[][..], &["backup"][..], &["sideload", "now"][..], &["install", "/sdcard/x.zip"][..]] {
            let (code, out, err, asked) = twrp(args, Ok(Some("ok".into())));
            assert_eq!((code, out.as_str(), asked), (MISUSED, "", None), "{args:?}");
            assert!(err.ends_with(USAGE), "{err:?}");
        }
        let (_, _, err, _) = twrp(&["backup"], Ok(None));
        assert!(err.starts_with("twrp: backup is not a command this recovery takes"), "{err:?}");
    }
}
