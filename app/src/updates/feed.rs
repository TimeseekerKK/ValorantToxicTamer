//! Generate the Rust feed offline from a GitHub Releases JSON array.
use super::{Release, Result, Version};
use serde::Deserialize;
use serde_json::{Value, json};
use std::io::Read;

#[derive(Deserialize)]
struct Published {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    state: String,
    size: u64,
    digest: Option<String>,
    browser_download_url: String,
}

fn channel(best: Option<(Version, Published)>) -> Result<Option<Release>> {
    let Some((v, entry)) = best else {
        return Ok(None);
    };
    let mut assets = entry
        .assets
        .into_iter()
        .filter(|a| a.name == "vtt-preview.exe");
    let asset = assets.next().ok_or("缺少 vtt-preview.exe。")?;
    if assets.next().is_some() || asset.state != "uploaded" {
        return Err("主程序附件重复或尚未上传完成。".into());
    }
    let release = Release {
        version: entry.tag_name["rust-".len()..].to_owned(),
        url: asset.browser_download_url,
        size: asset.size,
        digest: asset.digest.ok_or("附件缺少 SHA-256。")?,
    };
    release.validate(v.stable, true)?;
    Ok(Some(release))
}

pub(super) fn generate(input: impl Read) -> Result<Value> {
    let mut stable = None;
    let mut beta = None;
    for entry in serde_json::from_reader::<_, Vec<Published>>(input)? {
        let Some(tag) = entry.tag_name.strip_prefix("rust-v") else {
            continue;
        };
        if entry.draft {
            continue;
        }
        let version = Version::parse(&format!("v{tag}"), true)?;
        if version.stable == entry.prerelease {
            return Err(format!("发布渠道与标签 {} 不匹配。", entry.tag_name).into());
        }
        let best = if version.stable {
            &mut stable
        } else {
            &mut beta
        };
        if best.as_ref().is_none_or(|(v, _)| &version > v) {
            *best = Some((version, entry));
        }
    }
    if stable.is_none() && beta.is_none() {
        return Err("输入中没有已发布的 Rust 版本。".into());
    }
    Ok(json!({
        "schema":1, "edition":"rust-preview",
        "channels":{"stable":channel(stable)?, "beta":channel(beta)?}
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::updates::{REPOSITORY, select_for};

    fn entry(tag: &str) -> Value {
        json!({
            "tag_name":tag, "draft":false, "prerelease":tag.contains("-beta"),
            "assets":[{
                "name":"vtt-preview.exe", "state":"uploaded", "size":42,
                "browser_download_url":format!("https://github.com/{REPOSITORY}/releases/download/{tag}/vtt-preview.exe"),
                "digest":format!("sha256:{}", "a".repeat(64))
            }]
        })
    }

    #[test]
    fn rust_channels_roundtrip() -> Result<()> {
        let mut draft = entry("rust-v3.0.0");
        draft["draft"] = json!(true);
        let releases = json!([
            entry("v4.0.0"),
            draft,
            entry("rust-v0.1.0-beta.10"),
            entry("rust-v0.1.0-beta.2")
        ]);
        let mut feed = generate(releases.to_string().as_bytes())?;
        let pick = |feed: &Value, current: &str, channel: &str| -> Result<Option<String>> {
            Ok(select_for(feed.to_string().as_bytes(), current, channel, true)?.map(|r| r.version))
        };
        assert_eq!(pick(&feed, "0.1.0-dev", "stable")?, None);
        assert_eq!(
            pick(&feed, "0.1.0-dev", "beta")?.as_deref(),
            Some("v0.1.0-beta.10")
        );
        assert_eq!(pick(&feed, "0.1.0", "beta")?, None);
        let releases = json!([entry("rust-v0.1.0"), entry("rust-v0.1.0-beta.10")]);
        feed = generate(releases.to_string().as_bytes())?;
        assert_eq!(
            pick(&feed, "0.1.0-beta.2", "beta")?.as_deref(),
            Some("v0.1.0")
        );
        assert!(select_for(feed.to_string().as_bytes(), "0.0.1", "stable", false).is_err());
        feed["channels"]["stable"]["size"] = json!(32 * 1024 * 1024 + 1);
        assert!(pick(&feed, "0.1.0-dev", "stable").is_err());
        feed["channels"]["stable"]["size"] = json!(42);
        feed.as_object_mut().unwrap().remove("edition");
        assert!(pick(&feed, "0.1.0-dev", "stable").is_err());
        Ok(())
    }

    #[test]
    fn reject_missing_or_invalid_assets() {
        let bad = |v: Value| generate(json!([v]).to_string().as_bytes()).is_err();
        assert!(bad(entry("v2.0.0")));
        let good = entry("rust-v1.0.0");
        for (key, value) in [
            ("state", json!("new")),
            ("name", json!("setup.exe")),
            ("digest", Value::Null),
            (
                "browser_download_url",
                json!("https://example.org/vtt-preview.exe"),
            ),
        ] {
            let mut invalid = good.clone();
            invalid["assets"][0][key] = value;
            assert!(bad(invalid));
        }
        let mut duplicate = good.clone();
        duplicate["assets"]
            .as_array_mut()
            .unwrap()
            .push(good["assets"][0].clone());
        assert!(bad(duplicate));
        let mut beta = good;
        beta["prerelease"] = json!(true);
        assert!(bad(beta));
    }
}
