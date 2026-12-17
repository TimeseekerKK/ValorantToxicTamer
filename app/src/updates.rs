//! The original installer feed is offline-only. The Rust desktop accepts
//! only its separate, edition-tagged feed and versioned Rust assets.
mod feed;
mod http;
mod install;
pub use install::{Package, ready};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    ffi::OsString,
    fs::File,
    io::{self, Read},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const LIMIT: u64 = 65536;
const REPOSITORY: &str = "TimeseekerKK/ValorantToxicTamer";

#[derive(PartialEq, Eq, PartialOrd, Ord, Debug)]
struct Version {
    parts: [u64; 3],
    stable: bool,
    sequence: u64,
}
impl Version {
    fn parse(text: &str, published: bool) -> Result<Self> {
        let invalid = "更新版本号无效。";
        let text = if published {
            text.strip_prefix('v').ok_or(invalid)?
        } else {
            text.strip_prefix(['v', 'V']).unwrap_or(text)
        };
        let integer = |s: &str| -> Result<u64> {
            if s.is_empty() || !s.bytes().all(|c| c.is_ascii_digit()) {
                return Err(invalid.into());
            }
            Ok(s.parse()?)
        };
        let (base, stable, sequence) = match text.split_once("-beta") {
            None => (text, true, 0),
            Some((base, "")) => (base, false, 0),
            Some((base, tail)) => {
                let number = tail.strip_prefix('.').ok_or(invalid)?;
                if number.starts_with('0') {
                    return Err(invalid.into());
                }
                (base, false, integer(number)?)
            }
        };
        let mut fields = base.split('.');
        let major = integer(fields.next().ok_or(invalid)?)?;
        let minor = integer(fields.next().ok_or(invalid)?)?;
        let patch = match fields.next() {
            Some(p) => integer(p)?,
            None if !published => 0,
            None => return Err(invalid.into()),
        };
        if fields.next().is_some() {
            return Err(invalid.into());
        }
        Ok(Self {
            parts: [major, minor, patch],
            stable,
            sequence,
        })
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Feed {
    schema: u32,
    #[serde(default)]
    edition: Option<String>,
    channels: Channels,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Channels {
    stable: serde_json::Value,
    // The beta key is mandatory, but a JSON null means no beta is available.
    beta: serde_json::Value,
}
#[derive(Deserialize, Serialize, Debug)]
#[serde(deny_unknown_fields)]
pub struct Release {
    pub version: String,
    pub url: String,
    pub size: u64,
    pub digest: String,
}
impl Release {
    fn validate(&self, stable: bool, rust: bool) -> Result<Version> {
        let tag = &self.version;
        let version = Version::parse(tag, true)?;
        if version.stable != stable {
            return Err("更新版本与渠道不匹配。".into());
        }
        let asset = if rust {
            format!("rust-{tag}/vtt-preview.exe")
        } else {
            format!("{tag}/ValorantToxicTamer-Setup-{tag}.exe")
        };
        if self.url != format!("https://github.com/{REPOSITORY}/releases/download/{asset}") {
            return Err("更新地址与项目、版本或程序类型不匹配。".into());
        }
        if rust && self.size > 32 * 1024 * 1024 {
            return Err("Rust 更新包超过 32 MiB。".into());
        }
        if self.size == 0
            || !self
                .digest
                .strip_prefix("sha256:")
                .is_some_and(|hex| hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return Err("文件大小或 SHA-256 无效。".into());
        }
        Ok(version)
    }
    fn verify(&self, mut input: impl Read) -> Result<()> {
        let mut hash = Sha256::new();
        let mut magic = [0u8; 2];
        input.read_exact(&mut magic)?;
        if &magic != b"MZ" {
            return Err("更新文件不含 Windows EXE 文件头。".into());
        }
        hash.update(magic);
        let mut len = 2u64;
        let mut chunk = [0u8; 65536];
        loop {
            let n = input.read(&mut chunk)?;
            if n == 0 {
                break;
            }
            len += n as u64;
            if len > self.size {
                return Err("文件超出清单标注大小。".into());
            }
            hash.update(&chunk[..n]);
        }
        if len != self.size {
            return Err("更新文件不完整。".into());
        }
        if !self
            .digest
            .eq_ignore_ascii_case(&format!("sha256:{:x}", hash.finalize()))
        {
            return Err("更新文件 SHA-256 不匹配。".into());
        }
        Ok(())
    }
}
#[cfg(test)]
fn select(input: impl Read, current: &str, channel: &str) -> Result<Option<Release>> {
    select_for(input, current, channel, false)
}

pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
pub fn downgrade(current: &str, target: &str) -> Result<bool> {
    Ok(!current.ends_with("-dev")
        && Version::parse(target, true)? < Version::parse(current, false)?)
}
pub const FEED: &str = "https://timeseekerkk.github.io/ValorantToxicTamer/rust-updates.json";
pub type Cancel = std::sync::atomic::AtomicBool;
pub fn online(channel: &str, cancel: &Cancel) -> Result<Option<Release>> {
    if !matches!(channel, "stable" | "beta") {
        return Err("未知更新渠道。".into());
    }
    let mut manifest = Vec::new();
    http::get(FEED, LIMIT, cancel, |chunk| {
        manifest.extend_from_slice(chunk);
        Ok(())
    })?;
    select_for(&manifest[..], CURRENT, channel, true)
}

fn select_for(
    input: impl Read,
    current: &str,
    channel: &str,
    rust: bool,
) -> Result<Option<Release>> {
    if !matches!(channel, "stable" | "beta") {
        return Err("未知更新渠道。".into());
    }
    let dev = rust && current.ends_with("-dev");
    let current = Version::parse(
        if dev {
            current.trim_end_matches("-dev")
        } else {
            current
        },
        false,
    )?;
    let mut bytes = Vec::new();
    input.take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() > LIMIT as usize {
        return Err("更新清单超过 64 KiB。".into());
    }
    let feed: Feed = serde_json::from_slice(&bytes)?;
    if feed.schema != 1 {
        return Err("更新清单格式不受支持。".into());
    }
    if feed.edition.as_deref() != rust.then_some("rust-preview") {
        return Err("清单不属于当前程序，已停止更新。".into());
    }
    let mut selected: Option<(Version, Release)> = None;
    for (stable, item) in [(true, feed.channels.stable), (false, feed.channels.beta)] {
        if item.is_null() && (!stable || rust) {
            continue;
        }
        let release: Release = serde_json::from_value(item)?;
        let version = release.validate(stable, rust)?;
        if (stable || channel == "beta")
            && selected.as_ref().is_none_or(|(best, _)| &version > best)
        {
            selected = Some((version, release))
        }
    }
    let Some((version, release)) = selected else {
        return Ok(None);
    };
    Ok((version > current
        || (dev && version.parts == current.parts)
        || (channel == "stable" && !current.stable))
        .then_some(release))
}

pub fn command(mode: &str, args: &[OsString]) -> Result<()> {
    match (mode, args) {
        ("--check-rust-update", [channel]) => {
            let selected = online(channel.to_str().ok_or("渠道无效")?, &Cancel::new(false))?;
            serde_json::to_writer(io::stdout().lock(), &selected)?;
        }
        ("--build-rust-feed", [releases]) => {
            let manifest = feed::generate(io::BufReader::new(File::open(releases)?))?;
            serde_json::to_writer_pretty(io::stdout().lock(), &manifest)?;
        }
        ("--verify-update" | "--verify-rust-update", _) => {
            return check(args, mode == "--verify-rust-update");
        }
        _ => return Err("更新参数无效。".into()),
    }
    Ok(())
}

fn check(args: &[OsString], rust: bool) -> Result<()> {
    let [manifest, current, channel, rest @ ..] = args else {
        return Err("缺少清单、当前版本或渠道。".into());
    };
    if rest.len() > 1 {
        return Err("参数过多。".into());
    }
    let selected = select_for(
        File::open(manifest)?,
        current.to_str().ok_or("版本无效")?,
        channel.to_str().ok_or("渠道无效")?,
        rust,
    )?;
    if let Some(path) = rest.first() {
        selected
            .as_ref()
            .ok_or("无匹配的更新版本。")?
            .verify(File::open(path)?)?;
    }
    serde_json::to_writer(io::stdout().lock(), &selected)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn release(tag: &str) -> serde_json::Value {
        json!({"version":tag,"url":format!("https://github.com/{REPOSITORY}/releases/download/{tag}/ValorantToxicTamer-Setup-{tag}.exe"),
               "size":4,"digest":format!("sha256:{:x}",Sha256::digest(b"MZok"))})
    }
    #[test]
    fn channels_order_and_rollback() {
        assert!(downgrade("2.1.0-beta.2", "v2.0.0").unwrap());
        assert!(!downgrade("2.0.0-beta.2", "v2.0.0").unwrap());
        assert!(!downgrade("0.1.0-dev", "v0.1.0-beta.1").unwrap());
        let manifest=json!({"schema":1,"channels":{"stable":release("v2.0.0"),"beta":release("v2.1.0-beta.10")}}).to_string();
        let pick = |current, channel| {
            select(manifest.as_bytes(), current, channel)
                .unwrap()
                .map(|r| r.version)
        };
        assert_eq!(pick("v2.1.0-beta.2", "stable").as_deref(), Some("v2.0.0"));
        assert_eq!(
            pick("V2.1-beta.2", "beta").as_deref(),
            Some("v2.1.0-beta.10")
        );
        assert_eq!(pick("2.1.0", "beta"), None);
        assert_eq!(pick("2.0.0", "stable"), None);
        assert_eq!(pick("2.0.0-beta", "stable").as_deref(), Some("v2.0.0"));
    }
    #[test]
    fn reject_bad_feeds_and_bad_packages() {
        let good = json!({"schema":1,"channels":{"stable":release("v2.0.0"),"beta":null}});
        let check = |f: &serde_json::Value| select(f.to_string().as_bytes(), "1.0", "stable");
        let target = check(&good).unwrap().unwrap();
        target.verify(&b"MZok"[..]).unwrap();
        for bad in ["MZ", "MZok!", "MZxx"] {
            assert!(target.verify(bad.as_bytes()).is_err())
        }
        for (name, v) in [
            ("url", json!("https://example.test/")),
            ("digest", json!("sha256:xx")),
            ("size", json!(true)),
            ("size", json!(0)),
            ("version", json!("v2.0.0-beta.01")),
        ] {
            let mut feed = good.clone();
            feed["channels"]["stable"][name] = v;
            assert!(check(&feed).is_err())
        }
        let mut invalid = good.clone();
        invalid["channels"]["beta"] = release("v2.0.0");
        assert!(check(&invalid).is_err());
        invalid["channels"].as_object_mut().unwrap().remove("beta");
        assert!(check(&invalid).is_err());
        assert!(select(&vec![b' '; 65537][..], "1.0", "stable").is_err());
    }
}
