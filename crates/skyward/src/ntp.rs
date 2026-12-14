//! SNTP：连上网络后问一次时间服务器，把系统时钟校准（2026-12-12）。
//!
//! 只做一次、几个服务器轮着问，第一个答上的就用。时间服务器答的是
//! 1900 纪元的秒数，换算成 1970 毫秒再交给 `skyward_sys::clock` 设。

use anyhow::{Context, Result};
use std::net::UdpSocket;
use std::time::Duration;

const PORT: u16 = 123;
/// 1900-01-01 到 1970-01-01 的秒数。
const EPOCH: u64 = 2_208_988_800;

/// 依次问这几台，第一台答上的就设进时钟；全都失败返回最后一个错。
pub fn sync(servers: &[&str]) -> Result<u64> {
    let mut last = None;
    for server in servers {
        match ask(server) {
            Ok(ms) => {
                skyward_sys::clock::set_realtime(ms)?;
                return Ok(ms);
            }
            Err(e) => last = Some(e),
        }
    }
    Err(last.unwrap_or_else(|| anyhow::anyhow!("没有时间服务器应答")))
}

fn ask(server: &str) -> Result<u64> {
    let socket = UdpSocket::bind("0.0.0.0:0").context("bind a UDP socket")?;
    socket.set_read_timeout(Some(Duration::from_secs(3)))?;
    let mut packet = [0u8; 48];
    // LI = 0, VN = 3, Mode = 3 (client).
    packet[0] = 0x1b;
    socket
        .send_to(&packet, format!("{server}:{PORT}"))
        .with_context(|| format!("ask {server}"))?;
    let mut reply = [0u8; 48];
    let (n, _) = socket.recv_from(&mut reply).with_context(|| format!("read {server}'s answer"))?;
    if n < 48 {
        anyhow::bail!("{server} answered {n} bytes");
    }
    let secs = u32::from_be_bytes([reply[40], reply[41], reply[42], reply[43]]) as u64;
    let frac = u32::from_be_bytes([reply[44], reply[45], reply[46], reply[47]]) as u64;
    if secs < EPOCH {
        anyhow::bail!("{server} answered a time before 1970");
    }
    Ok((secs - EPOCH) * 1000 + frac * 1000 / (1u64 << 32))
}
