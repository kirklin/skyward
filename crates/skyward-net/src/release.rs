//! The phone maker's update server: which system is the newest for the
//! installed one, asked the way the stock updater asks it, and where the
//! full package of that system is.

use aes::cipher::block_padding::Pkcs7;
use aes::cipher::{BlockDecryptMut, BlockEncryptMut, KeyIvInit};
use anyhow::{bail, ensure, Context, Result};
use base64::Engine;
use ctr::cipher::StreamCipher;
use rand::RngCore;
use rsa::pkcs8::DecodePublicKey;
use rsa::{Oaep, RsaPublicKey};
use serde::Deserialize;
use sha1::Sha1;
use std::time::{SystemTime, UNIX_EPOCH};

/// The key and first block the stock updater seals its questions with,
/// and the server its answers, when no account is signed in.
const KEY: &[u8; 16] = b"miuiotavalided11";
const IV: &[u8; 16] = b"0102030405060708";

/// The stock updater's version the server is told of, which it asks of an
/// Android 15 or later.
const UPDATER: &str = "9.3.7";

/// What the server says when it has answered.
const ANSWERED: u32 = 2000;

type Sealer = cbc::Encryptor<aes::Aes128>;
type Opener = cbc::Decryptor<aes::Aes128>;

/// The installed system, as the server is told of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    /// ro.product.mod_device: the phone, and after it the region its system
    /// is for, such as `_global`; the Chinese system has none.
    pub device: String,
    /// The system's version, such as OS3.0.308.0.WMACNXM.
    pub version: String,
    /// ro.build.version.release.
    pub android: String,
    pub unlocked: bool,
}

impl Installed {
    /// The region the server knows the system's by: what follows the
    /// phone's name in its device name, the European one under its own.
    fn region(&self) -> String {
        match self.device.split_once('_').map(|(_, rest)| rest) {
            None => "CN".into(),
            Some("global") => "MI".into(),
            Some("eea_global") => "EU".into(),
            Some(rest) => rest.trim_end_matches("_global").to_uppercase(),
        }
    }

    /// The question, as the stock updater puts it.
    pub fn question(&self) -> String {
        let region = self.region();
        let language = if region == "CN" { "zh_CN" } else { "en_US" };
        // A system whose version says it is for developers is on their
        // branch; any other on the stable one.
        let branch = if self.version.to_uppercase().ends_with(".DEV") { "X" } else { "F" };
        let mut q = serde_json::json!({
            "b": branch,
            "c": self.android,
            "d": self.device,
            "f": "1",
            "id": "",
            "l": language,
            "ov": self.version,
            "p": self.device,
            "pn": self.device,
            "r": region,
            "security": "",
            "token": "",
            "unlock": if self.unlocked { "1" } else { "0" },
            "v": format!("MIUI-{}", self.version),
        });
        if self.android.split('.').next().and_then(|major| major.parse::<u32>().ok()).is_some_and(|major| major >= 15) {
            q["options"] = serde_json::json!({ "av": UPDATER });
        }
        q.to_string()
    }
}

/// A question sealed, as the form carries it.
pub fn seal(question: &str) -> String {
    let sealed = Sealer::new(KEY.into(), IV.into()).encrypt_padded_vec_mut::<Pkcs7>(question.as_bytes());
    base64::engine::general_purpose::URL_SAFE.encode(sealed)
}

/// An answer opened.
pub fn open(answer: &str) -> Result<String> {
    let sealed = base64::engine::general_purpose::STANDARD
        .decode(answer.trim())
        .context("the update server's answer is not sealed the way it seals them")?;
    let opened = Opener::new(KEY.into(), IV.into())
        .decrypt_padded_vec_mut::<Pkcs7>(&sealed)
        .map_err(|_| anyhow::anyhow!("the update server's answer does not open with its key"))?;
    String::from_utf8(opened).context("the update server's answer is not text")
}

/// The newest system, and where its full package is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    pub version: String,
    /// The package's own name.
    pub name: String,
    /// Where it can be downloaded, best first. The server signs each for a
    /// day only.
    pub urls: Vec<String>,
    /// The package's MD5, in hex.
    pub md5: String,
    /// How big the server says it is, such as 7.1G, in units of 1024.
    pub size: String,
    /// How many bytes it is, as where it is downloaded from says; none
    /// until that is asked.
    pub length: Option<u64>,
}

/// Why the server gave no answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Unanswered {
    /// The network joined wants a login in a browser first.
    Login,
    /// The network joined does not reach the internet: why.
    Offline(String),
    /// The server could not be asked, or its answer not read: why.
    Failed(String),
}

#[derive(Deserialize)]
struct Answer {
    #[serde(rename = "Code")]
    code: Option<Code>,
    #[serde(rename = "LatestRom")]
    latest: Option<Rom>,
    #[serde(rename = "MirrorList", default)]
    mirrors: Vec<String>,
}

#[derive(Deserialize)]
struct Code {
    code: u32,
    message: Option<String>,
}

#[derive(Deserialize)]
struct Rom {
    version: String,
    filename: String,
    md5: String,
    filesize: String,
}

/// The newest system the opened `answer` tells of; none when the server
/// knows of none for the installed system.
pub fn release(answer: &str) -> Result<Option<Release>> {
    let a: Answer = serde_json::from_str(answer).context("read the update server's answer")?;
    if let Some(code) = &a.code {
        ensure!(
            code.code == ANSWERED,
            "the update server answered {}{}",
            code.code,
            code.message.as_deref().map(|m| format!(" ({m})")).unwrap_or_default()
        );
    }
    let Some(rom) = a.latest else { return Ok(None) };
    let name = rom.filename.split('?').next().unwrap_or_default().to_string();
    ensure!(!name.is_empty() && !name.contains('/'), "the update server names the package {}", rom.filename);
    // A mirror that keeps to HTTPS comes before one that does not.
    let mut mirrors = a.mirrors;
    mirrors.sort_by_key(|m| !m.starts_with("https://"));
    let urls = mirrors.iter().map(|m| format!("{}/{}/{}", m.trim_end_matches('/'), rom.version, rom.filename)).collect::<Vec<_>>();
    if urls.is_empty() {
        bail!("the update server says of no place to download {name}");
    }
    Ok(Some(Release { version: rom.version, name, urls, md5: rom.md5.to_lowercase(), size: rom.filesize, length: None }))
}

/// How many bytes the package at `url` is, as its server says.
pub fn length(agent: &ureq::Agent, url: &str) -> Result<u64> {
    let head = agent.head(url).call().context("ask the server about the package")?;
    ensure!(head.status().is_success(), "the server answered {}", head.status());
    crate::download::content_length(head.headers()).context("the server does not say how long the package is")
}

/// Ask `server` which system is the newest for `installed`.
pub fn ask(agent: &ureq::Agent, server: &str, installed: &Installed) -> Result<Option<Release>> {
    let q = seal(&installed.question());
    let mut response = agent
        .post(server)
        .send_form([("q", q.as_str()), ("t", ""), ("s", "1")])
        .with_context(|| format!("ask {server}"))?;
    let status = response.status();
    ensure!(status.is_success(), "{server} answered {status}");
    let body = response.body_mut().read_to_string().with_context(|| format!("read the answer of {server}"))?;
    release(&open(&body)?)
}

/// The installed ColorOS / OPLUS system, as the OPLUS `/update/v6` server is
/// told of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OplusInstalled {
    /// `ro.product.model`, e.g. `OPD2413`.
    pub model: String,
    /// `ro.build.version.ota`, e.g. `OPD2413_11.F.33_2330_202611050127`.
    pub ota_version: String,
    /// `ro.build.oplus_nv_id`, e.g. `10010111`.
    pub nv_carrier: String,
    /// `ro.oplus.pipeline_key`, e.g. `ALLNET`.
    pub pipeline_key: String,
}

/// What a recovery hands [`ask_query`] to ask a vendor update server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Query {
    Xiaomi(Installed),
    Oplus(OplusInstalled),
}

/// Ask `server` which system is the newest for `query`, using the vendor
/// protocol that matches it.
pub fn ask_query(agent: &ureq::Agent, server: &str, query: &Query) -> Result<Option<Release>> {
    match query {
        Query::Xiaomi(installed) => ask(agent, server, installed),
        Query::Oplus(installed) => ask_oplus(agent, server, installed),
    }
}

/// OPLUS `/update/v6` RSA public key (SPKI DER, base64) used to wrap each
/// request's random AES-256-CTR session key in `protectedKey`.
const OPLUS_PUBKEY_B64: &str = "MIIBIjANBgkqhkiG9w0BAQEFAAOCAQ8AMIIBCgKCAQEApXYGXQpNL7gmMzzvajHaoZIHQQvBc2cOEhJc7/tsaO4sT0unoQnwQKfNQCuv7qC1Nu32eCLuewe9LSYhDXr9KSBWjOcCFXVXteLO9WCaAh5hwnUoP/5/Wz0jJwBA+yqs3AaGLA9wJ0+B2lB1vLE4FZNE7exUfwUc03fJxHG9nCLKjIZlrnAAHjRCd8mpnADwfkCEIPIGhnwq7pdkbamZcoZfZud1+fPsELviB9u447C6bKnTU4AaMcR9Y2/uI6TJUTcgyCp+ilgU0JxemrSIPFk3jbCbzamQ6Shkw/jDRzYoXpBRg/2QDkbq+j3ljInu0RHDfOeXf3VBfHSnQ66HCwIDAQAB";
const OPLUS_NEGOTIATION_VERSION: &str = "1615879139745";
const OPLUS_DOWNLOAD_USER_ID: &str = "oplus-ota|00000001";
const OPLUS_NO_PACKAGE: i64 = 2004;

type Aes256Ctr = ctr::Ctr128BE<aes::Aes256>;

fn oplus_aes_ctr(data: &[u8], key: &[u8; 32], iv: &[u8; 16]) -> Vec<u8> {
    let mut cipher = Aes256Ctr::new(key.into(), iv.into());
    let mut out = data.to_vec();
    cipher.apply_keystream(&mut out);
    out
}

fn oplus_wrap_key(aes_key: &[u8; 32]) -> Result<String> {
    let der = base64::engine::general_purpose::STANDARD
        .decode(OPLUS_PUBKEY_B64)
        .context("decode OPLUS RSA public key")?;
    let pubkey = RsaPublicKey::from_public_key_der(&der).context("parse OPLUS RSA public key")?;
    let plain = base64::engine::general_purpose::STANDARD.encode(aes_key);
    let enc = pubkey
        .encrypt(&mut rand::rngs::OsRng, Oaep::new::<Sha1>(), plain.as_bytes())
        .context("encrypt OPLUS session key")?;
    Ok(base64::engine::general_purpose::STANDARD.encode(enc))
}

fn oplus_device_id() -> String {
    const ALNUM: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
    let mut bytes = [0u8; 64];
    rand::rngs::OsRng.fill_bytes(&mut bytes);
    bytes.into_iter().map(|b| ALNUM[(b as usize) % ALNUM.len()] as char).collect()
}

/// Convert an installed OPLUS `otaVersion` (e.g.
/// `OPD2413_11.F.33_2330_202611050127`) into that branch's baseline query
/// (`OPD2413_11.F.01_0001_197001010000`) so `/update/v6` returns the latest
/// full A/B package rather than an incremental diff or empty 2004 response.
pub fn oplus_branch_baseline(model: &str, ota_version: &str) -> String {
    if let Some((_, rest)) = ota_version.split_once("_11.")
        && let Some((branch, _)) = rest.split_once('.')
        && !branch.is_empty()
        && branch.bytes().all(|b| b.is_ascii_alphanumeric())
    {
        return format!("{model}_11.{branch}.01_0001_197001010000");
    }
    ota_version.to_string()
}

fn format_gib(bytes: u64) -> String {
    let gib = bytes as f64 / (1024.0 * 1024.0 * 1024.0);
    format!("{gib:.1}G")
}

#[derive(Deserialize)]
struct OplusEnvelope {
    #[serde(rename = "responseCode")]
    code: i64,
    #[serde(rename = "errMsg")]
    err_msg: Option<String>,
    body: Option<String>,
}

#[derive(Deserialize)]
struct OplusCipherBody {
    cipher: String,
    iv: String,
}

#[derive(Deserialize)]
struct OplusData {
    #[serde(rename = "realVersionName")]
    real_version_name: Option<String>,
    #[serde(rename = "versionName")]
    version_name: Option<String>,
    #[serde(rename = "otaVersion")]
    ota_version: Option<String>,
    #[serde(default)]
    components: Vec<OplusComponent>,
}

#[derive(Deserialize)]
struct OplusComponent {
    #[serde(rename = "componentPackets")]
    packets: Option<OplusPackets>,
}

#[derive(Deserialize)]
struct OplusPackets {
    #[serde(rename = "manualUrl")]
    manual_url: Option<String>,
    md5: Option<String>,
    size: Option<serde_json::Value>,
    #[serde(rename = "sizeV2")]
    size_v2: Option<serde_json::Value>,
}

fn json_u64(v: Option<&serde_json::Value>) -> u64 {
    match v {
        Some(serde_json::Value::Number(n)) => n.as_u64().unwrap_or(0),
        Some(serde_json::Value::String(s)) => s.parse::<u64>().unwrap_or(0),
        _ => 0,
    }
}

/// Parse a decrypted OPLUS `/update/v6` JSON payload into a [`Release`] whose
/// single `urls` entry is still the raw `manualUrl` (before optional
/// `downloadCheck` redirect resolution).
pub fn oplus_release(answer: &str) -> Result<Option<Release>> {
    let data: OplusData = serde_json::from_str(answer).context("read the OPLUS update server's answer")?;
    if data.components.is_empty() {
        return Ok(None);
    }
    ensure!(
        data.components.len() == 1,
        "the OPLUS update server split the update into {} component packages",
        data.components.len()
    );
    let packets = data.components[0]
        .packets
        .as_ref()
        .context("the OPLUS update server gave no componentPackets")?;
    let manual_url = packets
        .manual_url
        .as_deref()
        .filter(|u| !u.is_empty())
        .context("the OPLUS update server gave no download URL")?;
    let md5 = packets
        .md5
        .as_deref()
        .filter(|m| !m.is_empty())
        .context("the OPLUS update server gave no MD5")?
        .to_lowercase();
    let version = data
        .real_version_name
        .or(data.version_name)
        .filter(|v| !v.is_empty())
        .context("the OPLUS update server gave no version name")?;
    let bytes = json_u64(packets.size.as_ref()).max(json_u64(packets.size_v2.as_ref()));
    let stem = data
        .ota_version
        .as_deref()
        .filter(|s| !s.is_empty())
        .unwrap_or(&version)
        .replace(['/', '\\', ' ', '?'], "_");
    let short_md5: String = md5.chars().take(8).collect();
    let name = format!("{stem}-{short_md5}.zip");
    let size = if bytes > 0 { format_gib(bytes) } else { String::new() };
    Ok(Some(Release {
        version,
        name,
        urls: vec![manual_url.to_string()],
        md5,
        size,
        length: (bytes > 0).then_some(bytes),
    }))
}

/// Resolve an OPLUS `downloadCheck` URL into its signed CDN direct URL via a
/// 302 redirect; non-`downloadCheck` URLs are returned unchanged.
fn oplus_resolve_url(agent: &ureq::Agent, manual_url: &str) -> Result<String> {
    if !manual_url.contains("downloadCheck") {
        return Ok(manual_url.to_string());
    }
    let response = agent
        .get(manual_url)
        .header("userId", OPLUS_DOWNLOAD_USER_ID)
        .header("Range", "bytes=0-0")
        .config()
        .max_redirects(0)
        .http_status_as_error(false)
        .build()
        .call()
        .with_context(|| format!("resolve {manual_url}"))?;
    let status = response.status();
    if status.is_redirection() {
        let loc = response
            .headers()
            .get(ureq::http::header::LOCATION)
            .with_context(|| format!("OPLUS downloadCheck answered {status} without Location"))?
            .to_str()
            .context("OPLUS downloadCheck Location is not text")?;
        return Ok(loc.to_string());
    }
    bail!("OPLUS downloadCheck answered {status}")
}

/// Ask an OPLUS `/update/v6` `server` for the newest full package of
/// `installed`.
pub fn ask_oplus(agent: &ureq::Agent, server: &str, installed: &OplusInstalled) -> Result<Option<Release>> {
    let mut aes_key = [0u8; 32];
    let mut iv = [0u8; 16];
    rand::rngs::OsRng.fill_bytes(&mut aes_key);
    rand::rngs::OsRng.fill_bytes(&mut iv);
    let now_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0);
    let protected_key = serde_json::json!({
        "SCENE_1": {
            "protectedKey": oplus_wrap_key(&aes_key)?,
            "version": (u128::from(now_ms) * 1_000_000u128 + 86_400_000_000_000_000u128).to_string(),
            "negotiationVersion": OPLUS_NEGOTIATION_VERSION,
        }
    })
    .to_string();
    let inner = serde_json::json!({
        "mode": "0",
        "time": now_ms,
        "isRooted": "0",
        "isLocked": true,
        "type": "0",
        "deviceId": "0".repeat(64),
        "opex": { "check": true },
        "isSuportPki": false,
    })
    .to_string();
    let cipher = oplus_aes_ctr(inner.as_bytes(), &aes_key, &iv);
    let payload = serde_json::json!({
        "params": serde_json::json!({
            "cipher": base64::engine::general_purpose::STANDARD.encode(&cipher),
            "iv": base64::engine::general_purpose::STANDARD.encode(iv),
        })
        .to_string()
    })
    .to_string();
    let query_ota = oplus_branch_baseline(&installed.model, &installed.ota_version);
    let mut response = agent
        .post(server)
        .header("language", "zh-CN")
        .header("newLanguage", "zh-CN")
        .header("androidVersion", "unknown")
        .header("colorOSVersion", "unknown")
        .header("romVersion", "unknown")
        .header("infVersion", "1")
        .header("otaVersion", &query_ota)
        .header("model", &installed.model)
        .header("mode", "manual")
        .header("nvCarrier", &installed.nv_carrier)
        .header("pipelineKey", &installed.pipeline_key)
        .header("operator", &installed.pipeline_key)
        .header("companyId", "")
        .header("version", "2")
        .header("deviceId", &oplus_device_id())
        .header("Content-Type", "application/json; charset=utf-8")
        .header("protectedKey", &protected_key)
        .config()
        .http_status_as_error(false)
        .build()
        .send(payload.as_str())
        .with_context(|| format!("ask {server}"))?;
    let status = response.status();
    let text = response.body_mut().read_to_string().with_context(|| format!("read the answer of {server}"))?;
    ensure!(status.is_success(), "{server} answered {status}");
    let env: OplusEnvelope = serde_json::from_str(&text).context("read the OPLUS update envelope")?;
    if env.code == OPLUS_NO_PACKAGE {
        return Ok(None);
    }
    let Some(body_str) = env.body else {
        let msg = env.err_msg.unwrap_or_else(|| "empty body".into());
        bail!("the OPLUS update server answered {} ({msg})", env.code);
    };
    let cipher_body: OplusCipherBody = serde_json::from_str(&body_str).context("read the OPLUS cipher body")?;
    let c_bytes = base64::engine::general_purpose::STANDARD
        .decode(&cipher_body.cipher)
        .context("decode OPLUS response cipher")?;
    let iv_vec = base64::engine::general_purpose::STANDARD
        .decode(&cipher_body.iv)
        .context("decode OPLUS response iv")?;
    let resp_iv: [u8; 16] = iv_vec
        .try_into()
        .map_err(|_| anyhow::anyhow!("OPLUS response iv is not 16 bytes"))?;
    let plain = oplus_aes_ctr(&c_bytes, &aes_key, &resp_iv);
    let plain_text = String::from_utf8(plain).context("the OPLUS update server's answer is not UTF-8")?;
    let Some(mut rel) = oplus_release(&plain_text)? else {
        return Ok(None);
    };
    if let Some(first) = rel.urls.first().cloned() {
        let direct = oplus_resolve_url(agent, &first)?;
        rel.urls = vec![direct];
    }
    Ok(Some(rel))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn thirteen_ultra() -> Installed {
        Installed { device: "ishtar".into(), version: "OS3.0.306.0.WMACNXM".into(), android: "16".into(), unlocked: true }
    }

    #[test]
    fn the_question_says_what_the_stock_updater_says() {
        let q: serde_json::Value = serde_json::from_str(&thirteen_ultra().question()).unwrap();
        assert_eq!(q["d"], "ishtar");
        assert_eq!(q["pn"], "ishtar");
        assert_eq!(q["r"], "CN");
        assert_eq!(q["l"], "zh_CN");
        assert_eq!(q["b"], "F");
        assert_eq!(q["ov"], "OS3.0.306.0.WMACNXM");
        assert_eq!(q["v"], "MIUI-OS3.0.306.0.WMACNXM");
        assert_eq!(q["unlock"], "1");
        assert_eq!(q["options"]["av"], UPDATER);
        let older = Installed { android: "14".into(), ..thirteen_ultra() };
        let q: serde_json::Value = serde_json::from_str(&older.question()).unwrap();
        assert!(q.get("options").is_none(), "only Android 15 and later is asked the updater's version");
    }

    #[test]
    fn a_region_is_read_from_the_device_name() {
        let region = |device: &str| Installed { device: device.into(), ..thirteen_ultra() }.region();
        assert_eq!(region("ishtar"), "CN");
        assert_eq!(region("nuwa_global"), "MI");
        assert_eq!(region("nuwa_eea_global"), "EU");
        assert_eq!(region("nuwa_in_global"), "IN");
        assert_eq!(region("nuwa_tw_global"), "TW");
    }

    #[test]
    fn a_question_sealed_opens_again_as_the_server_opens_it() {
        let q = thirteen_ultra().question();
        let sealed = seal(&q);
        assert!(!sealed.contains('+') && !sealed.contains('/'), "sealed for a form, as the stock updater does");
        let standard = base64::engine::general_purpose::STANDARD.encode(base64::engine::general_purpose::URL_SAFE.decode(&sealed).unwrap());
        assert_eq!(open(&standard).unwrap(), q);
        assert!(open("not sealed").is_err());
    }

    /// What the server answered of the 13 Ultra's OS3.0.306.0.WMACNXM on
    /// 2026-10-22, with the parts that do not matter here left out.
    const ANSWERED_306: &str = r#"{"UserLevel":9,"LatestRom":{"type":"rom","device":"ishtar","name":"3.0.308.0.WMACNXM","md5":"E3D01BE14A3CF95D8E1171A1A2A28EB9","codebase":"16.0","branch":"F","filename":"ishtar-ota_full-OS3.0.308.0.WMACNXM-user-16.0-e3d01be14a.zip?t=1792686801&s=eb90f665fb7c903a898efb9c8c5e297d","filesize":"7.1G","version":"OS3.0.308.0.WMACNXM","changelog":{"系统":[{"txt":"修复 系统稳定性偶现问题，提升用户体验"}],"相机":[{"txt":"优化 拍照速度"},{"txt":"修复 偶现闪退"}]},"Erase":0},"CurrentRom":{"version":"OS3.0.306.0.WMACNXM","filename":"ishtar-ota_full-OS3.0.306.0.WMACNXM-user-16.0-42184b59d7.zip"},"IncrementRom":{"type":"ota","filename":"ishtar-ota_incremental-OS3.0.306.0.WMACNXM-OS3.0.308.0.WMACNXM-user-16.0-33f55688b4.zip?t=1792686801&s=cc6f4b0ca2124927b494954ab13cf29c"},"MirrorList":["http://superota.d.miui.com","https://ultimateota.d.miui.com","https://superota.d.miui.com"],"Code":{"code":2000,"message":"success"}}"#;

    #[test]
    fn the_answer_gives_the_newest_full_package_and_where_it_is() {
        let r = release(ANSWERED_306).unwrap().expect("the server knows a newer system");
        assert_eq!(r.version, "OS3.0.308.0.WMACNXM");
        assert_eq!(r.name, "ishtar-ota_full-OS3.0.308.0.WMACNXM-user-16.0-e3d01be14a.zip");
        assert_eq!(r.md5, "e3d01be14a3cf95d8e1171a1a2a28eb9");
        assert_eq!(r.size, "7.1G");
        assert_eq!(
            r.urls,
            [
                "https://ultimateota.d.miui.com/OS3.0.308.0.WMACNXM/ishtar-ota_full-OS3.0.308.0.WMACNXM-user-16.0-e3d01be14a.zip?t=1792686801&s=eb90f665fb7c903a898efb9c8c5e297d",
                "https://superota.d.miui.com/OS3.0.308.0.WMACNXM/ishtar-ota_full-OS3.0.308.0.WMACNXM-user-16.0-e3d01be14a.zip?t=1792686801&s=eb90f665fb7c903a898efb9c8c5e297d",
                "http://superota.d.miui.com/OS3.0.308.0.WMACNXM/ishtar-ota_full-OS3.0.308.0.WMACNXM-user-16.0-e3d01be14a.zip?t=1792686801&s=eb90f665fb7c903a898efb9c8c5e297d",
            ]
        );
        assert_eq!(r.length, None, "the length is asked of where the package is");
    }

    #[test]
    fn an_answer_with_nothing_or_a_failure_says_so() {
        assert_eq!(release(r#"{"Code":{"code":2000,"message":"success"},"MirrorList":[]}"#).unwrap(), None);
        let e = release(r#"{"Code":{"code":2001,"message":"device not found"}}"#).unwrap_err();
        assert_eq!(e.to_string(), "the update server answered 2001 (device not found)");
        let nowhere = r#"{"LatestRom":{"version":"V","filename":"a.zip","md5":"m","filesize":"1G"},"MirrorList":[]}"#;
        assert!(release(nowhere).is_err(), "a package with no place to download it from");
    }

    #[test]
    fn oplus_branch_baseline_normalizes_full_ota_query() {
        assert_eq!(
            oplus_branch_baseline("OPD2413", "OPD2413_11.F.33_2330_202611050127"),
            "OPD2413_11.F.01_0001_197001010000"
        );
        assert_eq!(
            oplus_branch_baseline("OPD2413", "OPD2413_11.A.37_0370_202509231754"),
            "OPD2413_11.A.01_0001_197001010000"
        );
        assert_eq!(oplus_branch_baseline("OPD2413", "unknown"), "unknown");
    }

    #[test]
    fn oplus_answer_parses_single_full_package_and_rejects_splits() {
        let sample = r#"{"versionName":"OPD2413_17.0.0.103(CN01)","realVersionName":"OPD2413_17.0.0.103(CN01)","otaVersion":"OPD2413_11.F.33_2330_202611050127","components":[{"componentPackets":{"manualUrl":"https://component-ota-cn.allawntech.com/downloadCheck?c=abc","md5":"E08A8F50A437F32F57A027C8D87969D3","size":"8568078658"}}]}"#;
        let r = oplus_release(sample).unwrap().expect("single full package");
        assert_eq!(r.version, "OPD2413_17.0.0.103(CN01)");
        assert_eq!(r.name, "OPD2413_11.F.33_2330_202611050127-e08a8f50.zip");
        assert_eq!(r.md5, "e08a8f50a437f32f57a027c8d87969d3");
        assert_eq!(r.length, Some(8_568_078_658));
        assert_eq!(r.size, "8.0G");
        assert_eq!(r.urls, ["https://component-ota-cn.allawntech.com/downloadCheck?c=abc"]);

        let split = r#"{"versionName":"V","components":[{"componentPackets":{"manualUrl":"https://a","md5":"m"}},{"componentPackets":{"manualUrl":"https://b","md5":"n"}}]}"#;
        assert!(oplus_release(split).is_err(), "multi-component split OTAs are refused");
    }
}
