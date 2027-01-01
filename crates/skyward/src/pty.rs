//! A shell on a pseudo-terminal, for the terminal page.

use anyhow::{bail, Context, Result};
use skyward_ui::app::TermEnd;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::Path;
use std::process::{Child, Command, ExitStatus, Stdio};

/// The shell a recovery ramdisk carries.
const SHELL: &str = "/system/bin/sh";

/// How long a write waits for the shell to make room for what was typed.
const WRITE_TIMEOUT_MS: i32 = 1000;

pub struct Shell {
    /// The screen's side of the terminal.
    master: File,
    child: Child,
    /// Readable once the shell has ended.
    ended: OwnedFd,
}

impl Shell {
    /// Start the shell in `folder`, on a new pseudo-terminal of `rows` by
    /// `cols`. It leads a session of its own with the terminal as its
    /// controlling one, so Ctrl-C reaches whatever runs in the foreground.
    /// Its prompt names the phone, `codename`, and the folder it is in, as
    /// the system's own shell does over adb. What is made in it is open for
    /// others to read, as a shell's usually is: the umask init starts the
    /// recovery with keeps all of it from them.
    pub fn start(rows: u16, cols: u16, codename: &str, folder: &Path) -> Result<Shell> {
        let (mut master, mut slave) = (-1, -1);
        let size = libc::winsize { ws_row: rows, ws_col: cols, ws_xpixel: 0, ws_ypixel: 0 };
        if unsafe { libc::openpty(&mut master, &mut slave, std::ptr::null_mut(), std::ptr::null(), &size) } != 0 {
            return Err(io::Error::last_os_error()).context("open a pseudo-terminal");
        }
        let (master, slave) = unsafe { (OwnedFd::from_raw_fd(master), OwnedFd::from_raw_fd(slave)) };
        // Nothing the shell starts is to hold the screen's side open, and
        // the screen reads it only when there is something to read.
        let fd = master.as_raw_fd();
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
        if unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) } != 0
            || flags < 0
            || unsafe { libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK) } != 0
        {
            return Err(io::Error::last_os_error()).context("set the pseudo-terminal up");
        }
        let mut command = Command::new(SHELL);
        command
            .current_dir(folder)
            .env("TERM", "xterm-256color")
            .env("HOME", "/")
            .env("HOSTNAME", codename)
            .env("PS1", "${HOSTNAME}:${PWD:-?} # ")
            // The socket init made for the recovery service means nothing to
            // what the shell runs.
            .env_remove("ANDROID_SOCKET_recovery")
            .stdin(Stdio::from(slave.try_clone().context("share the terminal")?))
            .stdout(Stdio::from(slave.try_clone().context("share the terminal")?))
            .stderr(Stdio::from(slave));
        unsafe {
            command.pre_exec(|| {
                if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) < 0 {
                    return Err(io::Error::last_os_error());
                }
                libc::umask(0o022);
                Ok(())
            });
        }
        let child = command.spawn().with_context(|| format!("start {SHELL}"))?;
        let ended = unsafe { libc::syscall(libc::SYS_pidfd_open, child.id() as libc::pid_t, 0) };
        if ended < 0 {
            return Err(io::Error::last_os_error()).context("watch the shell");
        }
        let ended = unsafe { OwnedFd::from_raw_fd(ended as RawFd) };
        Ok(Shell { master: File::from(master), child, ended })
    }

    /// What to wait on: the shell writing, and the shell ending.
    pub fn fds(&self) -> [RawFd; 2] {
        [self.master.as_raw_fd(), self.ended.as_raw_fd()]
    }

    /// What the shell wrote since the last call. Once nothing holds the
    /// shell's side open, there is nothing more to read.
    pub fn read(&mut self) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        let mut buf = [0u8; 16 * 1024];
        loop {
            match self.master.read(&mut buf) {
                Ok(0) => return Ok(out),
                Ok(n) => out.extend_from_slice(&buf[..n]),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock || e.raw_os_error() == Some(libc::EIO) => return Ok(out),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e).context("read what the shell wrote"),
            }
        }
    }

    /// Send the shell what was typed.
    pub fn write(&mut self, bytes: &[u8]) -> Result<()> {
        let mut at = 0;
        while at < bytes.len() {
            match self.master.write(&bytes[at..]) {
                Ok(n) => at += n,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                    let mut room = libc::pollfd { fd: self.master.as_raw_fd(), events: libc::POLLOUT, revents: 0 };
                    match unsafe { libc::poll(&mut room, 1, WRITE_TIMEOUT_MS) } {
                        n if n < 0 => return Err(io::Error::last_os_error()).context("wait for the shell to take what was typed"),
                        0 => bail!("the shell has taken nothing typed for {WRITE_TIMEOUT_MS} ms"),
                        _ => {}
                    }
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e).context("send the shell what was typed"),
            }
        }
        Ok(())
    }

    /// The screen now holds `rows` by `cols`: whatever runs in the
    /// foreground hears of it, and draws itself again to fit.
    pub fn resize(&self, rows: u16, cols: u16) -> Result<()> {
        let size = libc::winsize { ws_row: rows, ws_col: cols, ws_xpixel: 0, ws_ypixel: 0 };
        if unsafe { libc::ioctl(self.master.as_raw_fd(), libc::TIOCSWINSZ as _, &size) } != 0 {
            return Err(io::Error::last_os_error()).context("tell the shell how large its screen is");
        }
        Ok(())
    }

    /// End the shell, with whatever holds its terminal in the foreground.
    pub fn end(mut self) -> Result<()> {
        // A command that will not let go of the terminal is what the shell
        // is ended for; none holding it is nothing to stop.
        let holder = unsafe { libc::tcgetpgrp(self.master.as_raw_fd()) };
        if holder > 0 {
            unsafe { libc::kill(-holder, libc::SIGKILL) };
        }
        self.child.kill().context("end the shell")?;
        self.child.wait().context("wait for the shell to end")?;
        Ok(())
    }

    /// How the shell ended, once it has.
    pub fn ended(&mut self) -> Result<Option<ExitStatus>> {
        self.child.try_wait().context("see whether the shell has ended")
    }

    /// Whether the shell waits for a command: it, not a command it started,
    /// holds the terminal.
    pub fn waiting(&self) -> Result<bool> {
        let holder = unsafe { libc::tcgetpgrp(self.master.as_raw_fd()) };
        if holder < 0 {
            return Err(io::Error::last_os_error()).context("ask who holds the terminal");
        }
        Ok(holder as u32 == self.child.id())
    }

    /// Have the shell, waiting for a command, go to `folder`: whatever was
    /// typed on its line is cleared, and the command shows as if typed.
    pub fn change_to(&mut self, folder: &str) -> Result<()> {
        self.write(&cd(folder))
    }
}

/// What clears a shell's line and takes it to `folder`, the folder's name
/// quoted for any character it holds.
fn cd(folder: &str) -> Vec<u8> {
    format!("\x15cd -- '{}'\r", folder.replace('\'', r"'\''")).into_bytes()
}

/// How a shell ended, as the terminal page tells it.
pub fn how(status: ExitStatus) -> TermEnd {
    match (status.code(), status.signal()) {
        (Some(code), _) => TermEnd::Exited(code),
        (None, Some(signal)) => TermEnd::Signalled(signal),
        (None, None) => TermEnd::Other(status.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use skyward_ui::term::Term;
    use std::time::{Duration, Instant};

    /// How long the shell may take to do what a test asks of it.
    const PATIENCE: Duration = Duration::from_secs(5);

    /// A shell and the screen it draws on, as the terminal page has them.
    struct Page {
        shell: Shell,
        term: Term,
    }

    impl Page {
        fn open(rows: u16, cols: u16) -> Page {
            let shell = Shell::start(rows, cols, "ishtar", Path::new("/system")).unwrap();
            let mut page = Page { shell, term: Term::new(rows, cols) };
            page.until("ishtar:/system ");
            page
        }

        /// Take in what the shell writes, and answer what it asks, until
        /// the screen shows `text`.
        fn until(&mut self, text: &str) {
            self.until_times(text, 1);
        }

        /// The same, until the screen shows `text` so many times.
        fn until_times(&mut self, text: &str, times: usize) {
            let end = Instant::now() + PATIENCE;
            while self.term.screen().contents().matches(text).count() < times {
                assert!(Instant::now() < end, "no {text:?} on the screen:\n{}", self.term.screen().contents());
                std::thread::sleep(Duration::from_millis(10));
                let wrote = self.shell.read().unwrap();
                let told = self.term.feed(&wrote);
                self.shell.write(&told.answers).unwrap();
            }
        }

        fn run(&mut self, command: &str) {
            self.shell.write(format!("{command}\r").as_bytes()).unwrap();
        }
    }

    #[test]
    fn on_the_phone_a_screen_of_another_size_is_told_to_what_runs_on_it() {
        let mut page = Page::open(24, 80);
        page.run("stty size");
        page.until("\n24 80");
        page.run("trap 'echo now $(stty size)' WINCH; echo set");
        page.until("\nset");
        page.shell.resize(40, 52).unwrap();
        page.term.resize(40, 52);
        page.run("");
        page.until("now 40 52");
        page.shell.end().unwrap();
    }

    #[test]
    fn on_the_phone_a_prompt_stays_one_as_its_screen_changes_width() {
        let mut page = Page::open(24, 52);
        page.run("PS1='here # '; clear");
        page.until("here # ");
        for cols in [30, 80, 41] {
            page.shell.resize(24, cols).unwrap();
            page.term.resize(24, cols);
            let end = Instant::now() + Duration::from_millis(300);
            while Instant::now() < end {
                let wrote = page.shell.read().unwrap();
                page.term.feed(&wrote);
                std::thread::sleep(Duration::from_millis(10));
            }
            assert_eq!(page.term.screen().contents().matches("here #").count(), 1, "at {cols} columns:\n{}", page.term.screen().contents());
        }
        page.shell.end().unwrap();
    }

    #[test]
    fn on_the_phone_names_past_ascii_are_listed_and_others_may_read_what_is_made() {
        let mut page = Page::open(24, 80);
        let dir = tempfile::tempdir().unwrap();
        page.run(&format!("cd {} && mkdir 资料 && touch 说明.txt && clear && ls", dir.path().display()));
        page.until("资料");
        page.until("说明.txt");
        page.run("stat -c '%a' 资料 说明.txt");
        page.until("\n755\n644");
        page.shell.end().unwrap();
    }

    #[test]
    fn on_the_phone_what_a_program_asks_the_terminal_is_answered() {
        let mut page = Page::open(24, 80);
        page.run("clear; stty raw -echo; printf 'ab\\033[6n'; dd bs=1 count=6 2>/dev/null | od -An -c; stty sane");
        page.until("033   [   1   ;   3   R");
        page.shell.end().unwrap();
    }

    #[test]
    fn on_the_phone_a_full_screen_program_takes_the_arrows_and_gives_the_screen_back() {
        let mut page = Page::open(24, 80);
        // Not every phone's recovery carries a full-screen program: this
        // takes the screen, shows the nine bytes three arrows send, and
        // gives the screen back at the next key.
        let dir = tempfile::tempdir().unwrap();
        let program = "stty raw -echo; printf '\\033[?1049h\\033[Htaken'\ndd bs=1 count=9 2>/dev/null | od -An -c\ndd bs=1 count=1 2>/dev/null\nprintf '\\033[?1049l'; stty sane\n";
        std::fs::write(dir.path().join("full"), program).unwrap();
        page.run(&format!("sh {}/full", dir.path().display()));
        page.until("taken");
        assert!(page.term.full_screen() && !page.term.screen().contents().contains("ishtar"), "it has the screen to itself");
        let turned = page.term.turn(-3);
        assert!(!turned.is_empty(), "a drag turns the program's page with the arrows");
        page.shell.write(&turned).unwrap();
        page.until("033   [   B 033   [   B 033   [   B");
        page.shell.write(b"q").unwrap();
        // The first prompt is back, and the next below it.
        page.until_times("ishtar:/system ", 2);
        assert!(!page.term.full_screen());
        page.run("echo back");
        page.until("\nback");
        page.shell.end().unwrap();
    }

    #[test]
    fn on_the_phone_ending_a_shell_ends_the_command_that_holds_its_terminal() {
        let mut page = Page::open(24, 80);
        assert!(page.shell.waiting().unwrap());
        page.run("sh -c 'trap \"\" HUP INT TERM; echo pid $$; echo up; while :; do sleep 1; done'");
        page.until("\nup");
        assert!(!page.shell.waiting().unwrap(), "the command holds the terminal");
        let shown = page.term.screen().contents();
        let pid: libc::pid_t = shown.rsplit("\npid ").next().unwrap().lines().next().unwrap().parse().unwrap();
        assert_eq!(unsafe { libc::kill(pid, 0) }, 0, "it runs");
        page.shell.end().unwrap();
        let end = Instant::now() + PATIENCE;
        while unsafe { libc::kill(pid, 0) } == 0 {
            assert!(Instant::now() < end, "{pid} still runs");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn on_the_phone_a_shell_tells_how_it_ended() {
        let mut page = Page::open(24, 80);
        page.run("exit 3");
        let end = Instant::now() + PATIENCE;
        let status = loop {
            if let Some(status) = page.shell.ended().unwrap() {
                break status;
            }
            assert!(Instant::now() < end);
            std::thread::sleep(Duration::from_millis(10));
        };
        assert_eq!(how(status), TermEnd::Exited(3));
    }
}
