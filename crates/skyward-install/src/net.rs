//! `adb sideload` over the WLAN: the phone listens where its WLAN address
//! is, as adbd does on port 5555, for one computer at a time. A computer
//! that goes away is waited for again, as a cable put back is; one that
//! never comes, or the screen cancelling, ends the waiting.

use crate::adb::Link;
use std::io::{self, ErrorKind, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Where adbd listens on a network, and so where `adb connect <address>`
/// looks without being told.
pub const PORT: u16 = 5555;

/// How often waiting looks whether it is to stop.
const LOOK: Duration = Duration::from_millis(200);

/// How long a computer that says nothing while a read waits on it is
/// waited for before it is taken to have gone, as a cable pulled out is.
const SILENT: Duration = Duration::from_secs(60);

/// What the screen answers a computer asking to be let in: no, once
/// waiting is stopped or `until` has passed with no answer, so that a
/// computer the screen is not answering about keeps the listening from
/// ending by itself no longer than one that never came.
pub fn answer(answers: &Receiver<bool>, stop: &AtomicBool, until: Instant) -> bool {
    loop {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() || stop.load(Ordering::SeqCst) {
            return false;
        }
        match answers.recv_timeout(left.min(LOOK)) {
            Ok(allow) => return allow,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return false,
        }
    }
}

/// The computer's side of a connection over the network.
pub struct Network {
    listener: TcpListener,
    stream: Option<TcpStream>,
    /// Set to stop waiting: a read then fails with
    /// [`ErrorKind::Interrupted`].
    stop: Arc<AtomicBool>,
    /// Until when a computer is waited for to connect and prove who it is,
    /// as the screen said: the listening ends by itself then, with
    /// [`ErrorKind::TimedOut`], and so does a computer that connected and
    /// has not proved who it is by then.
    until: Instant,
    /// Whether the computer on the connection proved who it is, so that it
    /// stays past `until`.
    trusted: bool,
    /// Who connected last, for the log.
    pub peer: Option<SocketAddr>,
}

impl Network {
    /// Listen at `address`, for a computer to connect until `wait` has
    /// passed; `stop` stops the waiting.
    pub fn listen(address: SocketAddr, wait: Duration, stop: Arc<AtomicBool>) -> io::Result<Network> {
        let listener = TcpListener::bind(address)?;
        listener.set_nonblocking(true)?;
        Ok(Network { listener, stream: None, stop, until: Instant::now() + wait, trusted: false, peer: None })
    }

    /// Where it listens.
    pub fn address(&self) -> io::Result<SocketAddr> {
        self.listener.local_addr()
    }

    fn stopped(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    /// The computer's connection, waiting for one to come where there is
    /// none.
    fn connection(&mut self) -> io::Result<&mut TcpStream> {
        while self.stream.is_none() {
            if self.stopped() {
                return Err(ErrorKind::Interrupted.into());
            }
            if Instant::now() >= self.until {
                return Err(io::Error::new(ErrorKind::TimedOut, "no computer connected in time"));
            }
            match self.listener.accept() {
                Ok((stream, peer)) => {
                    stream.set_nonblocking(false)?;
                    stream.set_nodelay(true)?;
                    stream.set_read_timeout(Some(LOOK))?;
                    self.peer = Some(peer);
                    self.stream = Some(stream);
                }
                Err(e) if e.kind() == ErrorKind::WouldBlock => std::thread::sleep(LOOK),
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        Ok(self.stream.as_mut().expect("there is one now"))
    }

    /// Let the computer go, as though its cable came out: the next one
    /// proves who it is again.
    fn gone(&mut self) -> io::Error {
        if let Some(stream) = self.stream.take() {
            let _ = stream.shutdown(std::net::Shutdown::Both);
        }
        self.trusted = false;
        ErrorKind::ConnectionAborted.into()
    }

    /// Whether the time for a computer to come and prove who it is ran out.
    fn too_late(&self) -> bool {
        !self.trusted && Instant::now() >= self.until
    }
}

impl Link for Network {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let mut silent = Duration::ZERO;
        loop {
            if self.too_late() {
                let _ = self.gone();
                return Err(io::Error::new(ErrorKind::TimedOut, "no computer proved who it is in time"));
            }
            let read = self.connection()?.read(buf);
            match read {
                Ok(0) => return Err(self.gone()),
                Ok(n) => return Ok(n),
                Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    if self.stopped() {
                        return Err(ErrorKind::Interrupted.into());
                    }
                    silent += LOOK;
                    if silent >= SILENT {
                        return Err(self.gone());
                    }
                }
                Err(e) if e.kind() == ErrorKind::Interrupted => {}
                Err(_) => return Err(self.gone()),
            }
        }
    }

    fn trusted(&mut self) {
        self.trusted = true;
    }

    fn refused(&mut self) {
        let _ = self.gone();
    }

    fn write(&mut self, data: &[u8]) -> io::Result<()> {
        let Some(stream) = self.stream.as_mut() else { return Err(ErrorKind::ConnectionAborted.into()) };
        match stream.write_all(data) {
            Ok(()) => Ok(()),
            Err(_) => Err(self.gone()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::Ipv4Addr;

    fn listening(wait: Duration) -> (Network, Arc<AtomicBool>) {
        let stop = Arc::new(AtomicBool::new(false));
        let net = Network::listen((Ipv4Addr::LOCALHOST, 0).into(), wait, stop.clone()).unwrap();
        (net, stop)
    }

    #[test]
    fn a_computer_that_goes_away_is_waited_for_again_and_the_next_is_read() {
        let (mut net, _) = listening(Duration::from_secs(10));
        let at = net.address().unwrap();
        let first = std::thread::spawn(move || {
            let mut c = TcpStream::connect(at).unwrap();
            c.write_all(b"first").unwrap();
        });
        let mut buf = [0u8; 16];
        let n = net.read(&mut buf).unwrap();
        assert_eq!(&buf[..n], b"first");
        net.write(b"back").unwrap();
        first.join().unwrap();
        assert_eq!(net.read(&mut buf).unwrap_err().kind(), ErrorKind::ConnectionAborted, "the computer closed");
        assert_eq!(net.write(b"x").unwrap_err().kind(), ErrorKind::ConnectionAborted, "nothing to write to");
        let second = std::thread::spawn(move || {
            let mut c = TcpStream::connect(at).unwrap();
            c.write_all(b"second").unwrap();
            let mut back = [0u8; 4];
            c.read_exact(&mut back).unwrap();
            back
        });
        let n = net.read(&mut buf).unwrap();
        assert_eq!(&buf[..n], b"second");
        net.write(b"okay").unwrap();
        assert_eq!(&second.join().unwrap(), b"okay");
    }

    #[test]
    fn waiting_ends_when_stopped_and_when_no_computer_comes_in_time() {
        let (mut net, stop) = listening(Duration::from_secs(30));
        stop.store(true, Ordering::SeqCst);
        assert_eq!(net.read(&mut [0u8; 4]).unwrap_err().kind(), ErrorKind::Interrupted);
        let (mut net, _) = listening(Duration::from_millis(300));
        let started = Instant::now();
        assert_eq!(net.read(&mut [0u8; 4]).unwrap_err().kind(), ErrorKind::TimedOut);
        assert!(started.elapsed() < Duration::from_secs(5));
    }

    #[test]
    fn a_computer_that_has_not_proved_who_it_is_goes_when_the_time_runs_out_and_one_that_has_stays() {
        let (mut net, _) = listening(Duration::from_millis(600));
        let at = net.address().unwrap();
        let chatty = std::thread::spawn(move || {
            let mut c = TcpStream::connect(at).unwrap();
            // It keeps talking, never proving who it is.
            for _ in 0..40 {
                if c.write_all(b"CNXN").is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        });
        let started = Instant::now();
        let ended = loop {
            match net.read(&mut [0u8; 4]) {
                Ok(_) => continue,
                Err(e) => break e,
            }
        };
        assert_eq!(ended.kind(), ErrorKind::TimedOut);
        assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());
        chatty.join().unwrap();

        let (mut net, _) = listening(Duration::from_millis(400));
        let at = net.address().unwrap();
        let mut c = TcpStream::connect(at).unwrap();
        c.write_all(b"one").unwrap();
        net.read(&mut [0u8; 8]).unwrap();
        net.trusted();
        std::thread::sleep(Duration::from_millis(600));
        c.write_all(b"two").unwrap();
        let mut buf = [0u8; 8];
        let n = net.read(&mut buf).unwrap();
        assert_eq!(&buf[..n], b"two", "past the time, once it proved who it is");
    }

    #[test]
    fn the_screen_is_waited_for_only_until_listening_would_have_ended() {
        let (tell, answers) = std::sync::mpsc::channel();
        let stop = AtomicBool::new(false);
        tell.send(true).unwrap();
        assert!(answer(&answers, &stop, Instant::now() + Duration::from_secs(5)));
        let started = Instant::now();
        assert!(!answer(&answers, &stop, Instant::now() + Duration::from_millis(300)), "no answer in time is no");
        assert!(started.elapsed() < Duration::from_secs(2));
        stop.store(true, Ordering::SeqCst);
        tell.send(true).unwrap();
        assert!(!answer(&answers, &stop, Instant::now() + Duration::from_secs(5)), "stopped is no");
        let (tell, answers) = std::sync::mpsc::channel::<bool>();
        drop(tell);
        assert!(!answer(&answers, &AtomicBool::new(false), Instant::now() + Duration::from_secs(5)), "no screen is no");
    }

    #[test]
    fn a_read_waiting_on_a_computer_that_says_nothing_ends_when_stopped() {
        let (mut net, stop) = listening(Duration::from_secs(10));
        let at = net.address().unwrap();
        let quiet = TcpStream::connect(at).unwrap();
        let stopper = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(500));
            stop.store(true, Ordering::SeqCst);
        });
        assert_eq!(net.read(&mut [0u8; 4]).unwrap_err().kind(), ErrorKind::Interrupted);
        stopper.join().unwrap();
        drop(quiet);
    }
}
