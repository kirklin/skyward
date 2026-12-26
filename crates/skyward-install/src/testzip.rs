//! Zips for tests, as big as a phone's release and kept in no memory:
//! mostly zeros, with the headers and directory written byte by byte.

use crate::package::UPDATE_BINARY;
use std::io::{self, Read, Seek, SeekFrom};

/// A file mostly of zeros it does not keep: what it holds, piece by
/// piece, and how much of it was read.
pub struct Sparse {
    parts: Vec<(u64, Vec<u8>)>,
    pub len: u64,
    at: u64,
    /// How many bytes were read.
    pub read: u64,
}

impl Sparse {
    /// `pieces` in turn: bytes, or that many zeros.
    pub fn new(pieces: Vec<Piece>) -> Sparse {
        let (mut parts, mut len) = (Vec::new(), 0);
        for piece in pieces {
            match piece {
                Piece::Bytes(b) => {
                    let n = b.len() as u64;
                    parts.push((len, b));
                    len += n;
                }
                Piece::Zeros(n) => len += n,
            }
        }
        Sparse { parts, len, at: 0, read: 0 }
    }
}

pub enum Piece {
    Bytes(Vec<u8>),
    Zeros(u64),
}

impl Read for Sparse {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = (buf.len() as u64).min(self.len.saturating_sub(self.at)) as usize;
        buf[..n].fill(0);
        for (start, bytes) in &self.parts {
            let end = start + bytes.len() as u64;
            let (from, to) = (self.at.max(*start), (self.at + n as u64).min(end));
            if from < to {
                buf[(from - self.at) as usize..(to - self.at) as usize].copy_from_slice(&bytes[(from - start) as usize..(to - start) as usize]);
            }
        }
        self.at += n as u64;
        self.read += n as u64;
        Ok(n)
    }
}

impl Seek for Sparse {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.at = match pos {
            SeekFrom::Start(at) => at,
            SeekFrom::End(by) => self.len.checked_add_signed(by).ok_or_else(|| io::Error::other("before the start"))?,
            SeekFrom::Current(by) => self.at.checked_add_signed(by).ok_or_else(|| io::Error::other("before the start"))?,
        };
        Ok(self.at)
    }
}

pub fn crc32(data: &[u8]) -> u32 {
    let mut crc = !0u32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            crc = if crc & 1 == 1 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

pub fn le(out: &mut Vec<u8>, fields: &[(u64, usize)]) {
    for &(v, n) in fields {
        out.extend_from_slice(&v.to_le_bytes()[..n]);
    }
}

/// The extended timestamp a central directory entry holds where the
/// local header has access and creation times: its flags, and none of
/// the times, as the release zips for the S20 FE have it.
const CENTRAL_TIMES: [u8; 5] = [0x55, 0x54, 1, 0, 0b110];

fn local_times() -> Vec<u8> {
    let mut t = vec![0x55, 0x54, 9, 0, 0b110];
    t.extend_from_slice(&[1, 0, 0, 0, 2, 0, 0, 0]);
    t
}

/// A zip of 5 GiB the way the S20 FE's releases are: its first entry
/// stored and past 4 GiB, the install script after it, its directory
/// past 4 GiB and found through the ZIP64 end records, and the times
/// in its directory shorter than their flags say.
pub fn release_zip(script: &[u8]) -> Sparse {
    const BIG: u64 = 5 << 30;
    let big_name = b"system.new.dat.br";
    let script_name = UPDATE_BINARY.as_bytes();
    let mut head = Vec::new();
    let mut zip64 = vec![0x01, 0x00, 16, 0];
    le(&mut zip64, &[(BIG, 8), (BIG, 8)]);
    le(&mut head, &[(0x0403_4b50, 4), (45, 2), (0, 2), (0, 2), (0, 2), (0x5821, 2), (0, 4), (0xFFFF_FFFF, 4), (0xFFFF_FFFF, 4)]);
    le(&mut head, &[(big_name.len() as u64, 2), ((zip64.len() + local_times().len()) as u64, 2)]);
    head.extend_from_slice(big_name);
    head.extend_from_slice(&zip64);
    head.extend_from_slice(&local_times());
    let script_at = head.len() as u64 + BIG;

    let crc = crc32(script);
    let mut tail = Vec::new();
    le(&mut tail, &[(0x0403_4b50, 4), (20, 2), (0, 2), (0, 2), (0, 2), (0x5821, 2), (u64::from(crc), 4), (script.len() as u64, 4), (script.len() as u64, 4)]);
    le(&mut tail, &[(script_name.len() as u64, 2), (local_times().len() as u64, 2)]);
    tail.extend_from_slice(script_name);
    tail.extend_from_slice(&local_times());
    tail.extend_from_slice(script);
    let directory_at = script_at + tail.len() as u64;

    let mut directory = Vec::new();
    let central = |d: &mut Vec<u8>, name: &[u8], crc: u64, size: u64, at: u64, zip64: &[u8]| {
        le(d, &[(0x0201_4b50, 4), (0x031E, 2), (45, 2), (0, 2), (0, 2), (0, 2), (0x5821, 2), (crc, 4), (size, 4), (size, 4)]);
        le(d, &[(name.len() as u64, 2), ((zip64.len() + CENTRAL_TIMES.len()) as u64, 2), (0, 2), (0, 2), (0, 2), (0, 4), (at, 4)]);
        d.extend_from_slice(name);
        d.extend_from_slice(zip64);
        d.extend_from_slice(&CENTRAL_TIMES);
    };
    central(&mut directory, big_name, 0, 0xFFFF_FFFF, 0, &zip64);
    let mut at64 = vec![0x01, 0x00, 8, 0];
    le(&mut at64, &[(script_at, 8)]);
    central(&mut directory, script_name, u64::from(crc), script.len() as u64, 0xFFFF_FFFF, &at64);
    let directory_len = directory.len() as u64;
    let end64_at = directory_at + directory_len;
    le(&mut directory, &[(0x0606_4b50, 4), (44, 8), (45, 2), (45, 2), (0, 4), (0, 4), (2, 8), (2, 8), (directory_len, 8), (directory_at, 8)]);
    le(&mut directory, &[(0x0706_4b50, 4), (0, 4), (end64_at, 8), (1, 4)]);
    le(&mut directory, &[(0x0605_4b50, 4), (0, 2), (0, 2), (2, 2), (2, 2), (directory_len, 4), (0xFFFF_FFFF, 4), (0, 2)]);
    tail.extend_from_slice(&directory);
    Sparse::new(vec![Piece::Bytes(head), Piece::Zeros(BIG), Piece::Bytes(tail)])
}
