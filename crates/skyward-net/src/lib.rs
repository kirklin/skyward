pub mod dhcp;
pub mod dns;
pub mod download;
pub mod github;
pub mod http;
#[cfg(target_os = "android")]
pub mod iface;
pub mod reach;
pub mod release;
pub mod supplicant;
pub mod wlan;

/// Work stopped because it was asked to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Stopped;

impl std::fmt::Display for Stopped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("stopped as asked")
    }
}

impl std::error::Error for Stopped {}

/// Whether an error from setting an interface up is the busy answer a driver
/// gives while it is still calibrating: worth waiting out, unlike a failure
/// a retry cannot change. The io::Error sits under a context layer.
pub fn busy(e: &anyhow::Error) -> bool {
    e.chain().any(|cause| {
        cause
            .downcast_ref::<std::io::Error>()
            .is_some_and(|io| io.raw_os_error() == Some(libc::EBUSY))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_busy_refusal_is_told_from_a_real_failure() {
        let busy_error = anyhow::Error::new(std::io::Error::from_raw_os_error(libc::EBUSY)).context("bring wlan0 up");
        assert!(busy(&busy_error), "a busy deep in the chain is the calibration race");
        let other = anyhow::Error::new(std::io::Error::from_raw_os_error(libc::ENODEV)).context("bring wlan0 up");
        assert!(!busy(&other), "a device that is gone will not come back on a retry");
        assert!(!busy(&anyhow::anyhow!("no driver")), "a plain error is not busy");
    }
}
