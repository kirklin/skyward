//! Throwaway measurement: serve `adb sideload` over TCP on the host, to see
//! how fast the computer's own adb sends a package when neither USB nor the
//! phone is in the way. Usage: tcp_loopback <address:port> [ahead] [batch]
use skyward_install::adb::{self, Connection, Link};
use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Instant;

struct Tcp(TcpStream);

impl Link for Tcp {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self.0.read(buf)? {
            0 => Err(io::Error::from(io::ErrorKind::ConnectionAborted)),
            n => Ok(n),
        }
    }
    fn write(&mut self, data: &[u8]) -> io::Result<()> {
        self.0.write_all(data)
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let at = args.get(1).map_or("127.0.0.1:5599", String::as_str);
    let ahead: usize = args.get(2).and_then(|a| a.parse().ok()).unwrap_or(adb::AHEAD);
    let guarded = args.iter().any(|a| a == "guarded");
    if guarded {
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let net = skyward_install::net::Network::listen(at.parse().unwrap(), std::time::Duration::from_secs(120), stop).unwrap();
        eprintln!("guarded, listening on {at}");
        let gate = adb::Gate::new(Vec::new(), |key| {
            eprintln!("the computer offers key {} ({}): allowed", key.fingerprint(), key.name);
            true
        });
        let mut conn = Connection::new(net, adb::banner(adb::SIDELOAD, "loopback", "loopback", "loopback")).guarded(gate);
        conn.try_asking(ahead, false);
        serve(&mut conn);
        eprintln!("passed: {}", conn.gate().unwrap().passed());
        return;
    }
    let listener = TcpListener::bind(at).expect("bind");
    eprintln!("listening on {at}, ahead {ahead}");
    loop {
        let (stream, from) = listener.accept().expect("accept");
        stream.set_nodelay(true).unwrap();
        eprintln!("computer at {from}");
        let mut conn = Connection::new(Tcp(stream), adb::banner(adb::SIDELOAD, "loopback", "loopback", "loopback"));
        conn.try_asking(ahead, false);
        serve(&mut conn);
    }
}

fn serve<L: Link>(conn: &mut Connection<L>) {
    let offer = match conn.accept() {
        Ok(offer) => offer,
        Err(e) => {
            eprintln!("no offer: {e}");
            return;
        }
    };
    let blocks = offer.blocks();
    let started = Instant::now();
    let mut out = vec![0u8; 1 << 22];
    let mut bytes = 0u64;
    for index in 0..blocks {
        let len = offer.block_len(index);
        if let Err(e) = conn.fetch(index, &mut out[..len]) {
            eprintln!("block {index}: {e}");
            break;
        }
        conn.bring_next();
        bytes += len as u64;
    }
    let took = started.elapsed().as_secs_f64();
    let _ = conn.finish();
    println!("{} MiB in {took:.2} s = {:.1} MB/s ({blocks} blocks); {}", bytes >> 20, bytes as f64 / took / 1e6, conn.wire().summary());
}
