//! Online community quote pack index fetching, SHA-256 verification, and submission URL builder.
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    ffi::c_void,
    ptr::{null, null_mut},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
use vtt_core::{MAX_PACK_BYTES, Pack, validate_pack_id};
use windows::{
    Win32::Networking::WinHttp::*,
    core::{Error, HSTRING, PCWSTR, w},
};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
pub type Cancel = AtomicBool;

pub const OWNER: &str = "TimeseekerKK";
pub const REPOSITORY: &str = "TimeseekerKK/ValorantToxicTamer-Packs";
pub const BASE_URL: &str = "https://timeseekerkk.github.io/ValorantToxicTamer-Packs";
pub const INDEX_URL: &str = "https://timeseekerkk.github.io/ValorantToxicTamer-Packs/index.json";
pub const SUBMIT_DISCUSSION_PREFIX: &str =
    "https://github.com/TimeseekerKK/ValorantToxicTamer-Packs/discussions/new";
pub const SUBMIT_DISCUSSION_CATEGORY: &str = "show-and-tell";
pub const MAX_INDEX_BYTES: u64 = 512 * 1024;
pub const MAX_PACK_DOWNLOAD_BYTES: u64 = MAX_PACK_BYTES as u64;

fn default_pack_version() -> String {
    "1.0.0".into()
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PackIndex {
    pub schema: u32,
    #[serde(default)]
    pub generated_at: String,
    pub packs: Vec<PackIndexEntry>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PackIndexEntry {
    pub id: String,
    pub name: String,
    pub author: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default = "default_pack_version")]
    pub pack_version: String,
    #[serde(default)]
    pub updated_at: String,
    pub category_count: usize,
    pub message_count: usize,
    #[serde(default)]
    pub category_names: Vec<String>,
    #[serde(default)]
    pub sample_messages: Vec<String>,
    pub path: String,
    pub size: u64,
    pub sha256: String,
}

impl PackIndex {
    pub fn validate(&self) -> Result<()> {
        if self.schema > 1 {
            return Err("语录广场索引格式较新，请先更新软件后再试。".into());
        }
        if self.schema != 1 {
            return Err("语录广场索引格式不受支持。".into());
        }
        let mut seen = std::collections::HashSet::new();
        for entry in &self.packs {
            entry.validate()?;
            if !seen.insert(entry.id.as_str()) {
                return Err("语录广场索引包含重复的语录包 ID。".into());
            }
        }
        Ok(())
    }
}

impl PackIndexEntry {
    pub fn validate(&self) -> Result<()> {
        validate_pack_id(&self.id)?;
        if self.name.trim().is_empty() || self.author.trim().is_empty() {
            return Err("语录广场索引条目缺少名称或作者。".into());
        }
        let expected_path = format!("packs/{}.vttpack.json", self.id);
        if self.path != expected_path {
            return Err("语录包路径与 ID 不匹配。".into());
        }
        if self.size == 0 || self.size > MAX_PACK_DOWNLOAD_BYTES {
            return Err("语录包大小超出有效范围。".into());
        }
        if !self
            .sha256
            .strip_prefix("sha256:")
            .is_some_and(|hex| hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
        {
            return Err("语录包校验摘要格式无效。".into());
        }
        Ok(())
    }
}

struct Handle(*mut c_void);
impl Handle {
    fn new(raw: *mut c_void) -> windows::core::Result<Self> {
        if raw.is_null() {
            Err(Error::from_thread())
        } else {
            Ok(Self(raw))
        }
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}

fn validate_endpoint(url: &str) -> Result<(&str, &str)> {
    let Some(rest) = url.strip_prefix("https://") else {
        return Err("仅支持 HTTPS 语录广场地址。".into());
    };
    let Some((host, path)) = rest.split_once('/') else {
        return Err("语录广场地址格式无效。".into());
    };
    let allowed_prefix = "ValorantToxicTamer-Packs/";
    if host != "timeseekerkk.github.io"
        || !path.starts_with(allowed_prefix)
        || path.contains("..")
        || path.contains(['\\', '#', '?'])
        || !path.bytes().all(|b| b.is_ascii_graphic())
    {
        return Err("拒绝不受信任的语录广场地址。".into());
    }
    Ok((host, path))
}

fn http_get(url: &str, max: u64, cancel: &Cancel) -> Result<Vec<u8>> {
    let (host, path) = validate_endpoint(url)?;
    transfer(host, path, 443, true, max, cancel)
}

fn transfer(
    host: &str,
    path: &str,
    port: u16,
    secure: bool,
    max: u64,
    cancel: &Cancel,
) -> Result<Vec<u8>> {
    let deadline = Instant::now() + Duration::from_secs(30);
    let check = || -> Result<()> {
        if cancel.load(Ordering::Relaxed) {
            return Err("已取消加载。".into());
        }
        if Instant::now() >= deadline {
            return Err("连接语录广场超时，请检查网络或代理后重试。".into());
        }
        Ok(())
    };
    check()?;
    unsafe {
        let proxy = if secure {
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY
        } else {
            WINHTTP_ACCESS_TYPE_NO_PROXY
        };
        let session = Handle::new(WinHttpOpen(
            w!("ValorantToxicTamer-Rust/1"),
            proxy,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ))?;
        WinHttpSetTimeouts(session.0, 5000, 7000, 7000, 12000)?;
        let mut retries = 0;
        loop {
            check()?;
            let conn = Handle::new(WinHttpConnect(session.0, &HSTRING::from(host), port, 0))?;
            let flags = if secure {
                WINHTTP_FLAG_SECURE | WINHTTP_FLAG_REFRESH
            } else {
                WINHTTP_FLAG_REFRESH
            };
            let request = Handle::new(WinHttpOpenRequest(
                conn.0,
                w!("GET"),
                &HSTRING::from(format!("/{path}")),
                PCWSTR::null(),
                PCWSTR::null(),
                null(),
                flags,
            ))?;
            let h = request.0;
            WinHttpSetOption(
                Some(h),
                WINHTTP_OPTION_REDIRECT_POLICY,
                Some(&WINHTTP_OPTION_REDIRECT_POLICY_NEVER.to_ne_bytes()),
            )?;
            WinHttpSetOption(
                Some(h),
                WINHTTP_OPTION_DISABLE_FEATURE,
                Some(&(WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION).to_ne_bytes()),
            )?;
            let response = WinHttpSendRequest(h, None, None, 0, 0, 0)
                .and_then(|_| WinHttpReceiveResponse(h, null_mut()));
            if let Err(e) = response {
                if retries == 0
                    && matches!(
                        e.code().0 as u32 & 0xffff,
                        12002 | 12007 | 12029 | 12030 | 12031
                    )
                {
                    retries += 1;
                    std::thread::sleep(Duration::from_millis(400));
                    continue;
                }
                return Err(format!("无法连接语录广场。{e}").into());
            }
            check()?;
            let mut status = 0u32;
            let mut len = 4;
            WinHttpQueryHeaders(
                h,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                PCWSTR::null(),
                Some((&raw mut status).cast()),
                &mut len,
                null_mut(),
            )?;
            match status {
                200 => {}
                404 => return Err("语录广场索引或语录包尚未发布（HTTP 404）。".into()),
                _ => return Err(format!("语录广场服务器返回 HTTP {status}。").into()),
            }
            let mut output = Vec::new();
            let mut buf = vec![0u8; 32 * 1024];
            loop {
                check()?;
                let mut count = 0u32;
                WinHttpReadData(h, buf.as_mut_ptr().cast(), buf.len() as u32, &mut count)?;
                check()?;
                if count == 0 {
                    return Ok(output);
                }
                if output.len() as u64 + u64::from(count) > max {
                    return Err("下载内容超过允许大小上限。".into());
                }
                output.extend_from_slice(&buf[..count as usize]);
            }
        }
    }
}

pub fn parse_index_bytes(bytes: &[u8]) -> Result<PackIndex> {
    if bytes.len() as u64 > MAX_INDEX_BYTES {
        return Err("语录广场索引超过 512 KiB。".into());
    }
    let data = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let index: PackIndex = serde_json::from_slice(data)?;
    index.validate()?;
    Ok(index)
}

pub fn fetch_index(cancel: &Cancel) -> Result<PackIndex> {
    let bytes = http_get(INDEX_URL, MAX_INDEX_BYTES, cancel)?;
    parse_index_bytes(&bytes)
}

pub fn verify_and_parse_pack(entry: &PackIndexEntry, bytes: &[u8]) -> Result<Pack> {
    entry.validate()?;
    if bytes.len() as u64 != entry.size {
        return Err("语录包文件大小与索引标注不一致。".into());
    }
    let digest = format!("sha256:{:x}", Sha256::digest(bytes));
    if !entry.sha256.eq_ignore_ascii_case(&digest) {
        return Err("语录包 SHA-256 校验失败，已拒绝加载。".into());
    }
    let pack = vtt_storage::read_pack_bytes(bytes)?;
    if pack.meta.id != entry.id {
        return Err("语录包内容 ID 与索引不匹配。".into());
    }
    Ok(pack)
}

pub fn fetch_pack(entry: &PackIndexEntry, cancel: &Cancel) -> Result<Pack> {
    entry.validate()?;
    let url = format!("{BASE_URL}/{}", entry.path);
    let bytes = http_get(&url, entry.size, cancel)?;
    verify_and_parse_pack(entry, &bytes)
}

fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    for b in input.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

pub const MAX_SUBMIT_URL_LEN: usize = 5600;
pub const MAX_DISCUSSION_JSON_CHARS: usize = 60_000;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct SubmitLink {
    pub url: String,
    pub prefilled_json: bool,
    pub too_large: bool,
    pub compact_chars: usize,
}

fn push_query_param(url: &mut String, key: &str, value: &str) {
    let sep = if url.contains('?') { '&' } else { '?' };
    url.push(sep);
    url.push_str(key);
    url.push('=');
    url.push_str(&percent_encode(value));
}

fn build_discussion_body(
    pack: &Pack,
    include_intro: bool,
    json_block: &str,
    agreed_compliance: bool,
    agreed_license: bool,
) -> String {
    let tags = if pack.meta.tags.is_empty() {
        "无".to_owned()
    } else {
        pack.meta.tags.join(", ")
    };
    let mut sections = Vec::new();
    let mut info = vec![
        "## 语录包信息".to_owned(),
        String::new(),
        format!("- 名称：{}", pack.meta.name),
        format!("- 作者：{}", pack.meta.author),
        format!("- 标签：{tags}"),
    ];
    if pack.meta.author.eq_ignore_ascii_case(OWNER) {
        info.push(format!("- 自定义 ID：`{}`", pack.meta.id));
    }
    if !pack.meta.description.is_empty() {
        info.push(format!("- 简介：{}", pack.meta.description));
    }
    sections.push(info.join("\n"));

    if include_intro {
        sections.push(format!("## 分享介绍\n\n{}", pack.share_intro()));
    }

    let c1 = if agreed_compliance { "x" } else { " " };
    let c2 = if agreed_license { "x" } else { " " };
    sections.push(format!(
        "## 合规与授权确认\n\n\
         - [{c1}] 我已核对全部消息内容,不含色情涉政或广告引流,后果自负\n\
         - [{c2}] 我同意将本语录包以 CC0-1.0 方式公开共享供社区玩家自由导入与使用"
    ));

    sections.push(format!("## 语录包 JSON 内容\n\n```json\n{json_block}\n```"));
    sections.join("\n\n")
}

pub fn build_submit_link(pack: &Pack, agreed_compliance: bool, agreed_license: bool) -> SubmitLink {
    let title = format!("[语录包分享] {}", pack.meta.name);
    let mut base = String::from(SUBMIT_DISCUSSION_PREFIX);
    push_query_param(&mut base, "category", SUBMIT_DISCUSSION_CATEGORY);
    push_query_param(&mut base, "title", &title);

    let compact_json = serde_json::to_string(pack).unwrap_or_default();
    let compact_chars = compact_json.chars().count();
    let too_large = compact_chars > MAX_DISCUSSION_JSON_CHARS;

    if !compact_json.is_empty() && !too_large {
        for include_intro in [true, false] {
            let body = build_discussion_body(
                pack,
                include_intro,
                &compact_json,
                agreed_compliance,
                agreed_license,
            );
            let encoded_body = percent_encode(&body);
            if base.len() + "&body=".len() + encoded_body.len() <= MAX_SUBMIT_URL_LEN {
                let mut url = base;
                url.push_str("&body=");
                url.push_str(&encoded_body);
                return SubmitLink {
                    url,
                    prefilled_json: true,
                    too_large: false,
                    compact_chars,
                };
            }
        }
    }

    let placeholder = "请删除本行并按 Ctrl + V 粘贴客户端已复制的语录包 JSON 内容";
    for include_intro in [true, false] {
        let body = build_discussion_body(
            pack,
            include_intro,
            placeholder,
            agreed_compliance,
            agreed_license,
        );
        let encoded_body = percent_encode(&body);
        if base.len() + "&body=".len() + encoded_body.len() <= MAX_SUBMIT_URL_LEN {
            let mut url = base;
            url.push_str("&body=");
            url.push_str(&encoded_body);
            return SubmitLink {
                url,
                prefilled_json: false,
                too_large,
                compact_chars,
            };
        }
    }

    SubmitLink {
        url: base,
        prefilled_json: false,
        too_large,
        compact_chars,
    }
}

pub fn is_trusted_submit_url(url: &str) -> bool {
    url.starts_with(SUBMIT_DISCUSSION_PREFIX) && !url.contains(['\r', '\n']) && url.len() <= 6000
}

#[cfg(test)]
mod tests {
    use super::*;
    use vtt_core::{PACK_FORMAT, PACK_SCHEMA, PackCategory, PackMeta};

    fn demo_pack() -> Pack {
        Pack {
            format: PACK_FORMAT.into(),
            schema: PACK_SCHEMA,
            meta: PackMeta {
                id: "gentle-comeback".into(),
                name: "优雅回怼精选".into(),
                author: "TimeseekerKK".into(),
                description: "不带脏字的体面回怼".into(),
                tags: vec!["优雅回怼".into()],
                pack_version: "1.0.0".into(),
                updated_at: "2026-12-29".into(),
                license: "CC0-1.0".into(),
            },
            categories: vec![PackCategory {
                name: "优雅回怼".into(),
                messages: vec!["枪法很有想象力".into()],
            }],
            recommended_wheel: vec!["优雅回怼".into()],
        }
    }

    #[test]
    fn endpoint_whitelist_and_pack_digest_verification() {
        assert!(validate_endpoint(INDEX_URL).is_ok());
        assert!(validate_endpoint(&format!("{BASE_URL}/packs/demo.vttpack.json")).is_ok());
        for bad in [
            "http://timeseekerkk.github.io/ValorantToxicTamer-Packs/index.json",
            "https://evil.example/ValorantToxicTamer-Packs/index.json",
            "https://timeseekerkk.github.io/ValorantToxicTamer/updates.json",
            "https://timeseekerkk.github.io/ValorantToxicTamer-Packs/../updates.json",
            "https://timeseekerkk.github.io/ValorantToxicTamer-Packs/index.json?x=1",
        ] {
            assert!(validate_endpoint(bad).is_err(), "should reject {bad}");
        }

        let pack = demo_pack();
        let bytes = serde_json::to_vec_pretty(&pack).unwrap();
        let digest = format!("sha256:{:x}", Sha256::digest(&bytes));
        let entry = PackIndexEntry {
            id: pack.meta.id.clone(),
            name: pack.meta.name.clone(),
            author: pack.meta.author.clone(),
            description: pack.meta.description.clone(),
            tags: pack.meta.tags.clone(),
            pack_version: pack.meta.pack_version.clone(),
            updated_at: pack.meta.updated_at.clone(),
            category_count: 1,
            message_count: 1,
            category_names: vec!["优雅回怼".into()],
            sample_messages: vec!["枪法很有想象力".into()],
            path: "packs/gentle-comeback.vttpack.json".into(),
            size: bytes.len() as u64,
            sha256: digest,
        };
        assert_eq!(verify_and_parse_pack(&entry, &bytes).unwrap(), pack);
        let mut wrong_hash = entry.clone();
        wrong_hash.sha256 = format!("sha256:{}", "0".repeat(64));
        assert!(verify_and_parse_pack(&wrong_hash, &bytes).is_err());
        let mut wrong_path = entry;
        wrong_path.path = "packs/other.vttpack.json".into();
        assert!(wrong_path.validate().is_err());
    }

    #[test]
    fn submit_url_is_trusted_and_prefills_small_packs_only() {
        let small = build_submit_link(&demo_pack(), true, true);
        assert!(is_trusted_submit_url(&small.url));
        assert!(small.prefilled_json);
        assert!(small.url.contains("category=show-and-tell"));
        assert!(small.url.contains("&body="));
        assert!(small.url.contains("gentle-comeback"));
        assert!(small.url.contains("%5Bx%5D"));

        let unchecked = build_submit_link(&demo_pack(), false, false);
        assert!(!unchecked.url.contains("%5Bx%5D"));
        assert!(unchecked.url.contains("%5B%20%5D"));

        let mut other = demo_pack();
        other.meta.author = "OtherPlayer".into();
        let other_link = build_submit_link(&other, true, true);
        assert!(is_trusted_submit_url(&other_link.url));
        assert!(other_link.prefilled_json);

        let mut large = demo_pack();
        large.categories[0].messages = (1..=60)
            .map(|i| format!("这是一条用于测试大语录包降级剪贴板粘贴指引的中文消息第{i}条"))
            .collect();
        let large_link = build_submit_link(&large, true, true);
        assert!(is_trusted_submit_url(&large_link.url));
        assert!(!large_link.prefilled_json);
        assert!(!large_link.too_large);
        assert!(large_link.url.contains("&body="));

        let mut huge = demo_pack();
        huge.categories[0].messages = (1..=1900)
            .map(|i| {
                format!(
                    "这是一条超过讨论区正文上限的超长测试消息内容示例编号{i:04}用于校验上限提醒文案"
                )
            })
            .collect();
        let huge_link = build_submit_link(&huge, true, true);
        assert!(!huge_link.prefilled_json);
        assert!(huge_link.too_large);
        assert!(huge_link.compact_chars > MAX_DISCUSSION_JSON_CHARS);

        assert!(!is_trusted_submit_url("https://example.com/phish"));
        assert!(!is_trusted_submit_url(
            "https://github.com/TimeseekerKK/ValorantToxicTamer-Packs/issues/new"
        ));
    }

    #[test]
    #[ignore = "live end-to-end check against public GitHub Pages"]
    fn live_public_download_preview_and_merge_import() {
        let cancel = Cancel::new(false);
        let index = fetch_index(&cancel).expect("fetch live index.json");
        assert!(
            index.packs.len() >= 5,
            "expected at least 5 live packs including newly approved pack, got {}",
            index.packs.len()
        );
        let entry = index
            .packs
            .iter()
            .find(|p| p.id == "top-001")
            .expect("newly approved pack top-001 should appear in live index.json");
        let pack = fetch_pack(entry, &cancel).expect("download and SHA-256 verify top-001");
        assert_eq!(pack.meta.name, "珍藏版中指字符");
        assert_eq!(pack.message_count(), 10);

        // Simulate another user who already has existing personal messages.
        let dir = tempfile::tempdir().unwrap();
        let lib_path = dir.path().join("messages.json");
        let mut store = vtt_storage::Store::open(&lib_path).unwrap();
        store
            .commit(vtt_core::Change::Append(
                vtt_core::UNCATEGORIZED.into(),
                vec!["我原本的个人语录".into()],
            ))
            .unwrap();

        let analysis = pack.analyze(store.session().library());
        assert_eq!(analysis.total_messages, 10);
        assert_eq!(analysis.duplicate_messages, 0);

        let mut seq = 0usize;
        let plan = pack
            .plan_import(
                store.session().library(),
                &vtt_core::PackImportOptions {
                    selected_categories: vec![],
                    conflict: vtt_core::ConflictStrategy::Merge,
                    skip_duplicates: true,
                },
                || {
                    seq += 1;
                    format!("user-b-cat-{seq}")
                },
            )
            .unwrap();
        let snapshot = store
            .commit(vtt_core::Change::ImportPack {
                categories: plan.new_categories,
                messages: plan.messages,
            })
            .unwrap()
            .expect("should create pre-import snapshot");
        assert!(
            snapshot
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("messages.before-import-pack-")
        );
        assert_eq!(store.session().library().messages.len(), 11);
        assert_eq!(
            store.session().library().messages[0].text,
            "我原本的个人语录"
        );
        assert_eq!(store.session().count("user-b-cat-1"), 10);
    }
}
