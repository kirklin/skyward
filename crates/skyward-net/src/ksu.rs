//! Multi-channel KernelSU GitHub Releases client: queries the latest release
//! of Official KernelSU, SukiSU-Ultra (Nova), or KernelSU-Next and matches
//! the arm64 LKM + `ksuinit` (or `ksud`) assets for the running kernel's KMI.

use anyhow::{bail, ensure, Context, Result};
use serde::Deserialize;

const API_VERSION: &str = "2022-11-28";

/// Selectable upstream KernelSU distribution channel.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Channel {
    #[default]
    Official,
    SukiSu,
    Next,
}

impl Channel {
    pub const ALL: [Channel; 3] = [Channel::Official, Channel::SukiSu, Channel::Next];

    /// Display label used in the UI and logs.
    pub const fn name(self) -> &'static str {
        match self {
            Channel::Official => "KernelSU",
            Channel::SukiSu => "SukiSU-Ultra",
            Channel::Next => "KernelSU-Next",
        }
    }

    /// GitHub `owner/repo` slug.
    pub const fn repo(self) -> &'static str {
        match self {
            Channel::Official => "tiann/KernelSU",
            Channel::SukiSu => "SukiSU-Nova/SukiSU-Nova",
            Channel::Next => "KernelSU-Next/KernelSU-Next",
        }
    }

    /// GitHub REST API endpoint for the latest release of this channel.
    pub const fn latest_url(self) -> &'static str {
        match self {
            Channel::Official => "https://api.github.com/repos/tiann/KernelSU/releases/latest",
            Channel::SukiSu => "https://api.github.com/repos/SukiSU-Nova/SukiSU-Nova/releases/latest",
            Channel::Next => "https://api.github.com/repos/KernelSU-Next/KernelSU-Next/releases/latest",
        }
    }
}

/// A downloadable release asset with SHA-256 verification metadata.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asset {
    pub name: String,
    pub url: String,
    pub link: String,
    pub size: u64,
    pub sha256: String,
}

impl Asset {
    /// Download URLs in preference order: short-lived API redirect target first, then github.com link.
    pub fn sources(&self, located: Option<String>) -> Vec<String> {
        located.into_iter().chain([self.link.clone()]).collect()
    }
}

/// Bootstrap executable supplied by a release to inject the LKM into `init_boot`/`boot`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Patcher {
    /// Standalone `ksuinit` arm64 binary used directly with pure-Rust CPIO patching.
    KsuInit(Asset),
    /// Full `ksud` arm64 binary whose `boot-patch` extracts its embedded `ksuinit`.
    Ksud(Asset),
}

impl Patcher {
    pub fn asset(&self) -> &Asset {
        match self {
            Patcher::KsuInit(a) | Patcher::Ksud(a) => a,
        }
    }
}

/// Latest KernelSU release resolved for a specific channel and KMI.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KsuRelease {
    pub channel: Channel,
    pub tag: String,
    pub kmi: String,
    pub lkm: Option<Asset>,
    pub patcher: Option<Patcher>,
}

impl KsuRelease {
    pub fn ready(&self) -> bool {
        self.lkm.is_some() && self.patcher.is_some()
    }

    pub fn total_size(&self) -> Option<u64> {
        Some(self.lkm.as_ref()?.size + self.patcher.as_ref()?.asset().size)
    }
}

#[derive(Deserialize)]
struct RawRelease {
    tag_name: String,
    assets: Vec<RawAsset>,
}

#[derive(Deserialize)]
struct RawAsset {
    url: String,
    name: String,
    size: u64,
    digest: Option<String>,
    browser_download_url: String,
}

#[derive(Deserialize)]
struct ApiError {
    message: String,
}

fn to_asset(raw: &RawAsset) -> Result<Asset> {
    let sha256 = raw
        .digest
        .as_deref()
        .and_then(|d| d.strip_prefix("sha256:"))
        .with_context(|| format!("GitHub gives no SHA-256 of {}", raw.name))?;
    ensure!(
        sha256.len() == 64 && sha256.bytes().all(|b| b.is_ascii_hexdigit()),
        "GitHub gives {} the invalid SHA-256 {sha256}",
        raw.name
    );
    Ok(Asset {
        name: raw.name.clone(),
        url: raw.url.clone(),
        link: raw.browser_download_url.clone(),
        size: raw.size,
        sha256: sha256.to_lowercase(),
    })
}

fn find_lkm(assets: &[RawAsset], kmi: &str) -> Result<Option<Asset>> {
    let preferred = [format!("lkm-aarch64-{kmi}_kernelsu.ko"), format!("aarch64_{kmi}_kernelsu.ko")];
    for name in &preferred {
        if let Some(a) = assets.iter().find(|a| a.name == *name) {
            return to_asset(a).map(Some);
        }
    }
    let suffix = format!("{kmi}_kernelsu.ko");
    if let Some(a) = assets
        .iter()
        .find(|a| a.name.contains("aarch64") && a.name.ends_with(&suffix) && !a.name.contains("susfs"))
    {
        return to_asset(a).map(Some);
    }
    Ok(None)
}

fn find_patcher(assets: &[RawAsset]) -> Result<Option<Patcher>> {
    if let Some(a) = assets.iter().find(|a| a.name == "ksuinit-aarch64") {
        return Ok(Some(Patcher::KsuInit(to_asset(a)?)));
    }
    for name in ["ksud-aarch64-unknown-linux-musl", "ksud-aarch64-linux-android"] {
        if let Some(a) = assets.iter().find(|a| a.name == name) {
            return Ok(Some(Patcher::Ksud(to_asset(a)?)));
        }
    }
    Ok(None)
}

/// Parse GitHub's `/releases/latest` JSON payload for `channel` and `kmi`.
pub fn parse_release(answer: &str, channel: Channel, kmi: &str) -> Result<KsuRelease> {
    let raw: RawRelease = serde_json::from_str(answer).context("read GitHub's KernelSU release answer")?;
    ensure!(!raw.tag_name.trim().is_empty(), "KernelSU release has an empty tag");
    let lkm = find_lkm(&raw.assets, kmi)?;
    let patcher = find_patcher(&raw.assets)?;
    Ok(KsuRelease {
        channel,
        tag: raw.tag_name,
        kmi: kmi.to_string(),
        lkm,
        patcher,
    })
}

/// Query GitHub for the latest release of `channel` and match assets for `kmi`.
pub fn ask(agent: &ureq::Agent, channel: Channel, kmi: &str, running: &str) -> Result<KsuRelease> {
    let url = channel.latest_url();
    let mut response = agent
        .get(url)
        .header("Accept", "application/vnd.github+json")
        .header("X-GitHub-Api-Version", API_VERSION)
        .header("User-Agent", format!("Skyward/{running}"))
        .call()
        .with_context(|| format!("ask {url}"))?;
    let status = response.status();
    let body = response
        .body_mut()
        .read_to_string()
        .with_context(|| format!("read answer of {url}"))?;
    if !status.is_success() {
        let msg = match serde_json::from_str::<ApiError>(&body) {
            Ok(e) => format!("GitHub answered {status}: {}", e.message),
            Err(_) => format!("GitHub answered {status}"),
        };
        bail!(msg);
    }
    parse_release(&body, channel, kmi)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE_OFFICIAL: &str = r#"{
      "tag_name": "v3.3.2",
      "assets": [
        {"url": "https://api.github.com/a/1", "name": "ksuinit-aarch64", "size": 608096, "digest": "sha256:0000000000000000000000000000000000000000000000000000000000000001", "browser_download_url": "https://github.com/tiann/KernelSU/releases/download/v3.3.2/ksuinit-aarch64"},
        {"url": "https://api.github.com/a/2", "name": "lkm-aarch64-android15-6.6_kernelsu.ko", "size": 387560, "digest": "sha256:0000000000000000000000000000000000000000000000000000000000000002", "browser_download_url": "https://github.com/tiann/KernelSU/releases/download/v3.3.2/lkm-aarch64-android15-6.6_kernelsu.ko"}
      ]
    }"#;

    const SAMPLE_SUKISU: &str = r#"{
      "tag_name": "v3.0.0",
      "assets": [
        {"url": "https://api.github.com/b/1", "name": "ksuinit-aarch64", "size": 644672, "digest": "sha256:8ccf81d30ba553aae9c66e617e0440fbad3d1ad48c5f046c636566a448ea1763", "browser_download_url": "https://github.com/SukiSU-Nova/SukiSU-Nova/releases/download/v3.0.0/ksuinit-aarch64"},
        {"url": "https://api.github.com/b/2", "name": "lkm-aarch64-android15-6.6_kernelsu.ko", "size": 570520, "digest": "sha256:e95d40f51d5a6aa59f5321a39e704240569c6bd167131a052678a4871984ec3e", "browser_download_url": "https://github.com/SukiSU-Nova/SukiSU-Nova/releases/download/v3.0.0/lkm-aarch64-android15-6.6_kernelsu.ko"}
      ]
    }"#;

    const SAMPLE_NEXT: &str = r#"{
      "tag_name": "v3.4.2",
      "assets": [
        {"url": "https://api.github.com/c/1", "name": "ksud-aarch64-unknown-linux-musl", "size": 8955248, "digest": "sha256:0000000000000000000000000000000000000000000000000000000000000003", "browser_download_url": "https://github.com/KernelSU-Next/KernelSU-Next/releases/download/v3.4.2/ksud-aarch64-unknown-linux-musl"},
        {"url": "https://api.github.com/c/2", "name": "ksud-aarch64-linux-android", "size": 7059592, "digest": "sha256:0000000000000000000000000000000000000000000000000000000000000004", "browser_download_url": "https://github.com/KernelSU-Next/KernelSU-Next/releases/download/v3.4.2/ksud-aarch64-linux-android"},
        {"url": "https://api.github.com/c/3", "name": "android15-6.6_susfs_guard_lkm.ko", "size": 447336, "digest": "sha256:0000000000000000000000000000000000000000000000000000000000000005", "browser_download_url": "https://github.com/KernelSU-Next/KernelSU-Next/releases/download/v3.4.2/android15-6.6_susfs_guard_lkm.ko"},
        {"url": "https://api.github.com/c/4", "name": "aarch64_android15-6.6_kernelsu.ko", "size": 435208, "digest": "sha256:0000000000000000000000000000000000000000000000000000000000000006", "browser_download_url": "https://github.com/KernelSU-Next/KernelSU-Next/releases/download/v3.4.2/aarch64_android15-6.6_kernelsu.ko"}
      ]
    }"#;

    #[test]
    fn matches_assets_across_all_three_channels() {
        let off = parse_release(SAMPLE_OFFICIAL, Channel::Official, "android15-6.6").unwrap();
        assert!(off.ready());
        assert_eq!(off.tag, "v3.3.2");
        assert!(matches!(off.patcher, Some(Patcher::KsuInit(_))));
        assert_eq!(off.total_size(), Some(608096 + 387560));

        let suki = parse_release(SAMPLE_SUKISU, Channel::SukiSu, "android15-6.6").unwrap();
        assert!(suki.ready());
        assert_eq!(suki.tag, "v3.0.0");
        assert!(matches!(suki.patcher, Some(Patcher::KsuInit(_))));

        let next = parse_release(SAMPLE_NEXT, Channel::Next, "android15-6.6").unwrap();
        assert!(next.ready());
        assert_eq!(next.tag, "v3.4.2");
        assert_eq!(next.lkm.as_ref().unwrap().name, "aarch64_android15-6.6_kernelsu.ko");
        match &next.patcher {
            Some(Patcher::Ksud(a)) => assert_eq!(a.name, "ksud-aarch64-unknown-linux-musl"),
            other => panic!("expected static musl ksud asset, got {other:?}"),
        }
    }

    #[test]
    fn unsupported_kmi_leaves_lkm_none() {
        let off = parse_release(SAMPLE_OFFICIAL, Channel::Official, "android11-5.4").unwrap();
        assert!(!off.ready());
        assert!(off.lkm.is_none());
        assert!(off.patcher.is_some());
    }
}
