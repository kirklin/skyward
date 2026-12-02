//! The kernel's uevents, each telling of a device added, removed or
//! changed. What a device needs made of it — its node, the names it is
//! known by — is told by the fields the uevent carries.

use std::collections::HashMap;

/// One uevent: the action on the device, and what the kernel says of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    /// `add`, `remove` or `change`.
    pub action: String,
    fields: HashMap<String, String>,
}

impl Event {
    /// Read one uevent off the wire: a header of `action@devpath`, then
    /// `KEY=value` pairs, each ended by a NUL.
    pub fn parse(raw: &[u8]) -> Option<Event> {
        let mut parts = raw.split(|&b| b == 0);
        let header = std::str::from_utf8(parts.next()?).ok()?;
        if header.is_empty() {
            return None;
        }
        let mut fields = HashMap::new();
        for part in parts {
            if part.is_empty() {
                continue;
            }
            let pair = match std::str::from_utf8(part) {
                Ok(pair) => pair,
                // A field that is not text is left out rather than the
                // whole event with it: what the others say of the device
                // is what is needed of it.
                Err(_) => continue,
            };
            if let Some((key, value)) = pair.split_once('=') {
                fields.insert(key.to_string(), value.to_string());
            }
        }
        let action = fields.get("ACTION").cloned().unwrap_or_else(|| header.split('@').next().unwrap_or_default().to_string());
        Some(Event { action, fields })
    }

    /// What the uevent says of `key`, where it says anything.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.fields.get(key).map(|s| s.as_str())
    }
}

#[cfg(target_os = "android")]
mod socket {
    use super::Event;
    use crate::sleep::Wakeful;
    use anyhow::{Context, Result};
    use std::io;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};

    /// The group the kernel sends its uevents to.
    const KERNEL_GROUP: u32 = 1;

    /// The kernel's uevent socket. A uevent keeps the phone awake until it
    /// is read.
    pub struct Listener {
        socket: OwnedFd,
        wakeful: Wakeful,
    }

    impl Listener {
        pub fn open() -> Result<Listener> {
            let fd = unsafe {
                libc::socket(libc::AF_NETLINK, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC | libc::SOCK_NONBLOCK, libc::NETLINK_KOBJECT_UEVENT)
            };
            if fd < 0 {
                return Err(io::Error::last_os_error()).context("open the uevent socket");
            }
            let socket = unsafe { OwnedFd::from_raw_fd(fd) };
            let mut addr: libc::sockaddr_nl = unsafe { std::mem::zeroed() };
            addr.nl_family = libc::AF_NETLINK as libc::sa_family_t;
            addr.nl_groups = KERNEL_GROUP;
            let len = std::mem::size_of::<libc::sockaddr_nl>() as libc::socklen_t;
            if unsafe { libc::bind(fd, (&addr as *const libc::sockaddr_nl).cast(), len) } != 0 {
                return Err(io::Error::last_os_error()).context("listen for the kernel's uevents");
            }
            let wakeful = Wakeful::new()?;
            wakeful.add(fd)?;
            Ok(Listener { socket, wakeful })
        }

        /// Readable while a uevent waits.
        pub fn fd(&self) -> RawFd {
            self.wakeful.fd()
        }

        /// Empty the socket: whether a uevent came, or so many came that
        /// the socket could not hold them all.
        pub fn heard(&self) -> Result<bool> {
            let mut buf = [0u8; 8192];
            let mut any = false;
            loop {
                let n = unsafe { libc::recv(self.socket.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len(), 0) };
                if n >= 0 {
                    any = true;
                    continue;
                }
                let err = io::Error::last_os_error();
                match err.raw_os_error() {
                    Some(libc::EAGAIN) => return Ok(any),
                    Some(libc::EINTR) => {}
                    Some(libc::ENOBUFS) => any = true,
                    _ => return Err(err).context("read the kernel's uevents"),
                }
            }
        }

        /// The uevents waiting, each read whole. The bool is whether so
        /// many came that some were lost, which asks for what is there to
        /// be read anew rather than for what the lost ones said.
        pub fn events(&self) -> Result<(Vec<Event>, bool)> {
            let mut buf = [0u8; 8192];
            let mut events = Vec::new();
            let mut lost = false;
            loop {
                let n = unsafe { libc::recv(self.socket.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len(), 0) };
                if n >= 0 {
                    if let Some(event) = Event::parse(&buf[..n as usize]) {
                        events.push(event);
                    }
                    continue;
                }
                let err = io::Error::last_os_error();
                match err.raw_os_error() {
                    Some(libc::EAGAIN) => return Ok((events, lost)),
                    Some(libc::EINTR) => {}
                    Some(libc::ENOBUFS) => lost = true,
                    _ => return Err(err).context("read the kernel's uevents"),
                }
            }
        }
    }
}

#[cfg(target_os = "android")]
pub use socket::Listener;

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(parts: &[&str]) -> Vec<u8> {
        let mut out = Vec::new();
        for part in parts {
            out.extend_from_slice(part.as_bytes());
            out.push(0);
        }
        out
    }

    #[test]
    fn reads_a_devicemapper_add() {
        let event = Event::parse(&raw(&[
            "add@/devices/virtual/block/dm-0",
            "ACTION=add",
            "DEVPATH=/devices/virtual/block/dm-0",
            "SUBSYSTEM=block",
            "MAJOR=253",
            "MINOR=0",
            "DEVNAME=dm-0",
            "DM_NAME=system-a",
            "DM_UUID=LVM-abcdef",
        ]))
        .unwrap();
        assert_eq!(event.action, "add");
        assert_eq!(event.get("MAJOR"), Some("253"));
        assert_eq!(event.get("MINOR"), Some("0"));
        assert_eq!(event.get("DM_NAME"), Some("system-a"));
        assert_eq!(event.get("DM_UUID"), Some("LVM-abcdef"));
    }

    #[test]
    fn takes_the_action_from_the_header_where_no_field_gives_it() {
        let event = Event::parse(&raw(&["remove@/devices/virtual/block/dm-1", "DEVPATH=/devices/virtual/block/dm-1"])).unwrap();
        assert_eq!(event.action, "remove");
    }

    #[test]
    fn a_field_over_the_header() {
        let event = Event::parse(&raw(&["add@/devices/virtual/block/dm-0", "ACTION=change"])).unwrap();
        assert_eq!(event.action, "change");
    }

    #[test]
    fn nothing_whole_is_nothing() {
        assert!(Event::parse(b"").is_none());
    }

    #[test]
    fn a_pair_without_an_equals_is_skipped() {
        let event = Event::parse(&raw(&["add@/devices/virtual/block/dm-0", "ACTION=add", "STRAY"])).unwrap();
        assert_eq!(event.action, "add");
        assert_eq!(event.get("STRAY"), None);
    }

    #[test]
    fn a_field_that_is_not_text_leaves_the_rest_of_the_event() {
        let mut bytes = raw(&["add@/devices/virtual/block/dm-0", "ACTION=add", "MAJOR=254", "MINOR=0"]);
        bytes.extend_from_slice(b"DM_NAME=\xff\xfe");
        bytes.push(0);
        let event = Event::parse(&bytes).expect("a field that is not text does not cost the event");
        assert_eq!(event.action, "add");
        assert_eq!(event.get("MAJOR"), Some("254"));
        assert_eq!(event.get("DM_NAME"), None, "the field that is not text is left out");
    }
}
