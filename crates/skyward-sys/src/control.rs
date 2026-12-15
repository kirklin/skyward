use anyhow::{ensure, Context, Result};
use std::io::{self, BufRead, BufReader, Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::time::Duration;

/// Where init says which descriptor holds the socket it made for the
/// recovery service.
const SOCKET_ENV: &str = "ANDROID_SOCKET_recovery";

/// Where init makes that socket, for a program to connect to.
pub const SOCKET: &str = "/dev/socket/recovery";

/// How long a program that connected has to send its byte.
const READ_TIMEOUT: Duration = Duration::from_secs(1);

/// How long an answer may take to go out to a program that does not read
/// it: the pages wait for no one.
const WRITE_TIMEOUT: Duration = Duration::from_secs(1);

/// How long a program that asked waits for the answer: the recovery takes
/// requests between turns of its pages, which may be drawing or reading.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(10);

/// The most connections taken in one turn, so that programs connecting
/// over and over cannot hold the pages up; the rest wait for the next.
const MOST_PER_TURN: usize = 8;

/// What a program asks of the recovery over its socket.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Request {
    /// adbd, for `adb reboot fastboot`.
    Fastboot,
    /// fastbootd, for `fastboot reboot recovery`.
    Recovery,
    /// A program in a shell, for `twrp sideload`: wait for `adb sideload`,
    /// as the menu's ADB sideload does.
    Sideload,
}

impl Request {
    fn parse(byte: u8) -> Option<Request> {
        Some(match byte {
            b'f' => Request::Fastboot,
            b'r' => Request::Recovery,
            b's' => Request::Sideload,
            _ => return None,
        })
    }

    fn byte(self) -> u8 {
        match self {
            Request::Fastboot => b'f',
            Request::Recovery => b'r',
            Request::Sideload => b's',
        }
    }

    /// Whether the program that asks waits for an answer. adbd and
    /// fastbootd write their byte and go, as they always have.
    pub fn answered(self) -> bool {
        matches!(self, Request::Sideload)
    }
}

/// Whether an answer says the recovery does what was asked: `ok`, or `ok:`
/// and a note. Anything else, `busy:` or `refused:` and the reason, says
/// it does not.
pub fn accepted(answer: &str) -> bool {
    answer == "ok" || answer.starts_with("ok:")
}

/// A request taken off the socket, with the connection its answer goes back
/// over when the program waits for one.
#[derive(Debug)]
pub struct Call {
    pub request: Request,
    connection: Option<UnixStream>,
}

impl Call {
    /// Tell the program that asked how it went, in one line. For a request
    /// that is not answered nothing is written. A program that has gone
    /// hears nothing, and the error says so; it is the caller's to log, not
    /// to stop over.
    pub fn answer(self, text: &str) -> io::Result<()> {
        let Some(mut connection) = self.connection else { return Ok(()) };
        connection.write_all(format!("{}\n", text.trim_end()).as_bytes())
    }
}

/// The socket init makes for the recovery service: adbd and fastbootd each
/// connect and write one byte, to have the recovery go over to fastboot or
/// come back from it; a program in a shell writes one to start sideload,
/// and reads the answer back.
pub struct Control {
    listener: UnixListener,
}

impl Control {
    /// The socket init handed this process, listening; none when the
    /// process was not started by init as the recovery service.
    pub fn open() -> Result<Option<Control>> {
        let Ok(var) = std::env::var(SOCKET_ENV) else { return Ok(None) };
        let fd: RawFd = var.parse().with_context(|| format!("{SOCKET_ENV} is {var:?}"))?;
        // init binds the socket and leaves the listening to the service; the
        // phone's own programs the recovery starts are not to inherit it.
        if unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) } < 0 || unsafe { libc::listen(fd, 4) } < 0 {
            return Err(io::Error::last_os_error()).context("listen on the recovery socket");
        }
        Control::over(unsafe { UnixListener::from_raw_fd(fd) }).map(Some)
    }

    fn over(listener: UnixListener) -> Result<Control> {
        listener.set_nonblocking(true).context("stop the recovery socket from blocking")?;
        Ok(Control { listener })
    }

    /// What to wait on for a program to connect.
    pub fn fd(&self) -> RawFd {
        self.listener.as_raw_fd()
    }

    /// The requests waiting, in the order the programs connected, and why
    /// each connection that asked for nothing was left. Nothing a program
    /// does on the socket stops the recovery: a byte that asks for nothing
    /// is answered as refused where the program can hear it, and a
    /// connection that sends nothing in time, or closes first, is let go.
    pub fn requests(&self) -> (Vec<Call>, Vec<String>) {
        let (mut calls, mut left) = (Vec::new(), Vec::new());
        for _ in 0..MOST_PER_TURN {
            let stream = match self.listener.accept() {
                Ok((stream, _)) => stream,
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => break,
                Err(e) => {
                    left.push(format!("accept on the recovery socket: {e}"));
                    break;
                }
            };
            match take(stream) {
                Ok(call) => calls.push(call),
                Err(why) => left.push(why),
            }
        }
        (calls, left)
    }
}

/// Read what one connection asks.
fn take(mut stream: UnixStream) -> Result<Call, String> {
    // Some systems hand on the listener's non-blocking mode.
    stream.set_nonblocking(false).map_err(|e| format!("let the recovery socket's connection block: {e}"))?;
    let mut ready = libc::pollfd { fd: stream.as_raw_fd(), events: libc::POLLIN, revents: 0 };
    match unsafe { libc::poll(&mut ready, 1, READ_TIMEOUT.as_millis() as i32) } {
        n if n < 0 => return Err(format!("wait on the recovery socket's connection: {}", io::Error::last_os_error())),
        0 => return Err(format!("a program connected to the recovery socket and sent nothing for {} ms", READ_TIMEOUT.as_millis())),
        _ => {}
    }
    let mut byte = [0u8; 1];
    match stream.read(&mut byte) {
        Ok(0) => return Err("a program connected to the recovery socket and closed it without asking".into()),
        Ok(_) => {}
        Err(e) => return Err(format!("read what was asked on the recovery socket: {e}")),
    }
    let Some(request) = Request::parse(byte[0]) else {
        let _ = stream.set_write_timeout(Some(WRITE_TIMEOUT));
        let _ = stream.write_all(format!("refused: {:#04x} asks for nothing this recovery knows\n", byte[0]).as_bytes());
        return Err(format!("the recovery socket got {:#04x}, which asks for nothing", byte[0]));
    };
    let connection = match request.answered() {
        true => {
            stream.set_write_timeout(Some(WRITE_TIMEOUT)).map_err(|e| format!("bound the time an answer takes: {e}"))?;
            Some(stream)
        }
        false => None,
    };
    Ok(Call { request, connection })
}

/// Ask the recovery listening at `path` for `request`, and give its answer,
/// one line; none for a request that is not answered. A recovery that
/// closes without answering predates the request, or stopped.
pub fn ask(path: &Path, request: Request) -> Result<Option<String>> {
    let mut stream = UnixStream::connect(path).with_context(|| format!("connect to {}", path.display()))?;
    stream.write_all(&[request.byte()]).context("ask on the recovery socket")?;
    if !request.answered() {
        return Ok(None);
    }
    stream.set_read_timeout(Some(ANSWER_TIMEOUT)).context("bound the wait for the answer")?;
    let mut line = String::new();
    BufReader::new(stream.take(4096)).read_line(&mut line).context("read the recovery's answer")?;
    ensure!(!line.is_empty(), "the recovery closed the socket without answering");
    Ok(Some(line.trim_end().to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::Instant;

    fn socket(name: &str) -> PathBuf {
        let path = std::env::temp_dir().join(format!("skyward-{name}-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&path);
        path
    }

    fn requests(control: &Control) -> Vec<Request> {
        let (calls, left) = control.requests();
        assert!(left.is_empty(), "{left:?}");
        calls.into_iter().map(|c| c.request).collect()
    }

    /// The calls that come in before `deadline`, looked for as the pages
    /// look: a turn at a time.
    fn calls_within(control: &Control, deadline: Duration) -> Vec<Call> {
        let start = Instant::now();
        loop {
            let (calls, left) = control.requests();
            assert!(left.is_empty(), "{left:?}");
            if !calls.is_empty() || start.elapsed() > deadline {
                return calls;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn each_program_that_connects_asks_one_thing() {
        let path = socket("asks");
        let control = Control::over(UnixListener::bind(&path).unwrap()).unwrap();
        assert!(requests(&control).is_empty(), "no one has connected");
        for byte in *b"frs" {
            UnixStream::connect(&path).unwrap().write_all(&[byte]).unwrap();
        }
        assert_eq!(requests(&control), vec![Request::Fastboot, Request::Recovery, Request::Sideload]);
        assert!(requests(&control).is_empty(), "each is taken once");
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn a_byte_that_asks_for_nothing_is_refused_and_the_recovery_carries_on() {
        let path = socket("nothing");
        let control = Control::over(UnixListener::bind(&path).unwrap()).unwrap();
        let mut stream = UnixStream::connect(&path).unwrap();
        stream.write_all(b"x").unwrap();
        UnixStream::connect(&path).unwrap().write_all(b"f").unwrap();
        let (calls, left) = control.requests();
        assert_eq!(calls.iter().map(|c| c.request).collect::<Vec<_>>(), vec![Request::Fastboot], "the next program is still heard");
        assert_eq!(left.len(), 1);
        assert!(left[0].contains("0x78"), "{left:?}");
        let mut said = String::new();
        stream.read_to_string(&mut said).unwrap();
        assert!(said.starts_with("refused: 0x78"), "{said:?}");
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn a_connection_that_asks_nothing_is_let_go() {
        let path = socket("silent");
        let control = Control::over(UnixListener::bind(&path).unwrap()).unwrap();
        drop(UnixStream::connect(&path).unwrap());
        let silent = UnixStream::connect(&path).unwrap();
        let (calls, left) = control.requests();
        assert!(calls.is_empty());
        assert_eq!(left.len(), 2, "{left:?}");
        assert!(left[0].contains("closed it without asking"), "{left:?}");
        assert!(left[1].contains("sent nothing"), "{left:?}");
        drop(silent);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn programs_connecting_over_and_over_wait_for_the_next_turn() {
        let path = socket("flood");
        let control = Control::over(UnixListener::bind(&path).unwrap()).unwrap();
        let _held: Vec<UnixStream> = (0..MOST_PER_TURN + 2)
            .map(|_| {
                let mut s = UnixStream::connect(&path).unwrap();
                s.write_all(b"r").unwrap();
                s
            })
            .collect();
        assert_eq!(requests(&control).len(), MOST_PER_TURN);
        assert_eq!(requests(&control).len(), 2);
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn sideload_is_answered_and_fastboot_is_not() {
        let path = socket("answer");
        let control = Control::over(UnixListener::bind(&path).unwrap()).unwrap();
        let asking = path.clone();
        let asker = std::thread::spawn(move || ask(&asking, Request::Sideload));
        let mut calls = calls_within(&control, Duration::from_secs(5));
        assert_eq!(calls.len(), 1);
        let call = calls.remove(0);
        assert_eq!(call.request, Request::Sideload);
        call.answer("busy: an install is under way").unwrap();
        let said = asker.join().unwrap().unwrap();
        assert_eq!(said.as_deref(), Some("busy: an install is under way"));
        assert!(!accepted(said.as_deref().unwrap()));

        assert_eq!(ask(&path, Request::Fastboot).unwrap(), None, "adbd does not wait");
        let calls = calls_within(&control, Duration::from_secs(5));
        assert_eq!(calls.len(), 1);
        calls.into_iter().next().unwrap().answer("ok").unwrap();
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn a_recovery_that_closes_without_answering_is_an_error_to_the_asker() {
        let path = socket("closes");
        let control = Control::over(UnixListener::bind(&path).unwrap()).unwrap();
        let asking = path.clone();
        let asker = std::thread::spawn(move || ask(&asking, Request::Sideload));
        let calls = calls_within(&control, Duration::from_secs(5));
        drop(calls);
        let e = asker.join().unwrap().unwrap_err();
        assert!(format!("{e:#}").contains("without answering"), "{e:#}");
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn an_answer_to_a_program_that_has_gone_is_an_error() {
        let path = socket("gone");
        let control = Control::over(UnixListener::bind(&path).unwrap()).unwrap();
        let mut stream = UnixStream::connect(&path).unwrap();
        stream.write_all(b"s").unwrap();
        drop(stream);
        let mut calls = calls_within(&control, Duration::from_secs(5));
        assert_eq!(calls.len(), 1);
        assert!(calls.remove(0).answer("ok").is_err(), "the recovery learns that no one heard it, and starts nothing");
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn what_an_answer_accepts() {
        assert!(accepted("ok"));
        assert!(accepted("ok: waiting for adb sideload already"));
        assert!(!accepted("okay"));
        assert!(!accepted("busy: fastboot runs"));
        assert!(!accepted("refused: file transfer keeps internal storage"));
    }
}
