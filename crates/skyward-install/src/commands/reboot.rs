//! reboot as adbd and a shell run it in the recovery, on a phone whose
//! configuration asks for it: `reboot [-p] [TARGET]`. A target given goes
//! to init as it is, `reboot,TARGET`. With none, the phone starts the system
//! with no reason, as the recovery's own "System" starts it; the stock
//! command says `shell`, which Samsung's kernel takes as no reason it knows
//! and so leaves the one that brings the phone back to the recovery. `-p`
//! powers the phone off.

use super::Io;
use std::ffi::OsString;

/// How reboot ends.
const DONE: i32 = 0;
const MISUSED: i32 = 1;
const FAILED: i32 = 2;

const USAGE: &str = "usage: reboot [-p] [TARGET]\n";

/// What init is asked for, as `sys.powerctl` takes it.
fn asked(args: &[OsString]) -> Result<String, String> {
    let mut off = false;
    let mut target: Option<String> = None;
    for arg in args {
        let arg = arg.to_str().ok_or("a target that is not text")?;
        match arg {
            "-p" => off = true,
            _ if arg.starts_with('-') => return Err(format!("unknown option {arg}")),
            _ if target.is_some() => return Err("more than one target".into()),
            _ => target = Some(arg.to_string()),
        }
    }
    Ok(match (off, target) {
        (true, None) => "shutdown,".into(),
        (true, Some(reason)) => format!("shutdown,{reason}"),
        (false, None) => "reboot,".into(),
        (false, Some(target)) => format!("reboot,{target}"),
    })
}

pub(super) fn run(args: &[OsString], io: &mut Io) -> i32 {
    let command = match asked(args) {
        Ok(command) => command,
        Err(why) => {
            let _ = write!(io.errors, "reboot: {why}\n{USAGE}");
            return MISUSED;
        }
    };
    match skyward_sys::set_prop("sys.powerctl", &command) {
        // init takes it from here; the program is stopped along with the rest.
        Ok(()) => {
            std::thread::sleep(std::time::Duration::from_secs(30));
            DONE
        }
        Err(e) => {
            let _ = writeln!(io.errors, "reboot: ask init for {command}: {e:#}");
            FAILED
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    #[test]
    fn no_target_starts_the_system_with_no_reason() {
        assert_eq!(asked(&args(&[])), Ok("reboot,".into()), "as the recovery's own System, not `shell`");
    }

    #[test]
    fn a_target_given_goes_through_as_it_is() {
        for target in ["recovery", "download", "bootloader", "shell", "fastboot"] {
            assert_eq!(asked(&args(&[target])), Ok(format!("reboot,{target}")));
        }
    }

    #[test]
    fn dash_p_powers_off_and_other_options_are_refused() {
        assert_eq!(asked(&args(&["-p"])), Ok("shutdown,".into()));
        assert_eq!(asked(&args(&["-p", "battery"])), Ok("shutdown,battery".into()));
        assert!(asked(&args(&["-f"])).is_err());
        assert!(asked(&args(&["recovery", "download"])).is_err());
    }
}
