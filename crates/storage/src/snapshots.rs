//! Only regular files matching the MCP backup namespace are visible to clients.
use super::*;
use std::{
    io::Read,
    os::windows::fs::MetadataExt,
    time::{SystemTime, UNIX_EPOCH},
};

fn valid(id: &str) -> bool {
    let Some(rest) = id
        .strip_prefix("mcp-auto-")
        .or_else(|| id.strip_prefix("mcp-manual-"))
    else {
        return false;
    };
    let Some((time, suffix)) = rest.split_once('-') else {
        return false;
    };
    time.len() == 20
        && time.bytes().all(|b| b.is_ascii_digit())
        && suffix.len() == 8
        && suffix
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}
fn regular(meta: &fs::Metadata) -> bool {
    const REPARSE_POINT: u32 = 0x400;
    meta.is_file() && meta.file_attributes() & REPARSE_POINT == 0
}
pub fn list(dir: &Path) -> io::Result<Vec<String>> {
    let mut ids = Vec::new();
    for item in fs::read_dir(dir)? {
        let item = item?;
        let name = item.file_name();
        if let Some(id) = name.to_str().and_then(|s| s.strip_suffix(".json"))
            && valid(id)
            && regular(&item.metadata()?)
        {
            ids.push(id.to_owned());
        }
    }
    ids.sort_unstable_by(|a, b| b.cmp(a));
    Ok(ids)
}
pub fn load(dir: &Path, id: &str) -> io::Result<Library> {
    if !valid(id) {
        return Err(invalid("无效的备份 ID"));
    }
    const OPEN_REPARSE_POINT: u32 = 0x00200000;
    let mut file = File::options()
        .read(true)
        .custom_flags(OPEN_REPARSE_POINT)
        .open(dir.join(format!("{id}.json")))?;
    if !regular(&file.metadata()?) {
        return Err(invalid("备份不是普通文件"));
    }
    let mut data = Vec::new();
    file.read_to_end(&mut data)?;
    Ok(read_library(&data)?.0)
}
pub fn manual(dir: &Path, library: &Library) -> io::Result<String> {
    if list(dir)?
        .iter()
        .filter(|id| id.starts_with("mcp-manual-"))
        .count()
        >= 20
    {
        return Err(invalid("已有 20 份手动备份，请先整理备份。"));
    }
    let path = save(dir, library, "manual")?;
    Ok(path.file_stem().unwrap().to_string_lossy().into_owned())
}
pub(super) fn save(dir: &Path, library: &Library, kind: &str) -> io::Result<PathBuf> {
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?
        .as_micros();
    let tag = getrandom::u32().map_err(|_| invalid("无法生成备份 ID"))?;
    let path = dir.join(format!("mcp-{kind}-{time:020}-{tag:08x}.json"));
    let mut temp = NamedTempFile::new_in(dir)?;
    serde_json::to_writer_pretty(temp.as_file_mut(), library).map_err(invalid)?;
    temp.as_file().sync_all()?;
    temp.persist_noclobber(&path).map_err(|e| e.error)?;
    Ok(path)
}
pub(super) fn trim(dir: &Path, newest: &str) {
    if let Ok(ids) = list(dir) {
        for id in ids
            .iter()
            .filter(|id| id.starts_with("mcp-auto-") && id.as_str() != newest)
            .skip(9)
        {
            let _ = fs::remove_file(dir.join(format!("{id}.json")));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn snapshots_follow_commits_and_never_accept_paths() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let path = root.join("messages.json");
        let store = Store::open(&path)?;
        let id = manual(root, store.session().library())?;
        let (mut session, mut file) = store.into_parts();
        let append = || Change::Append(UNCATEGORIZED.into(), vec!["测试".into()]);
        for n in 0..12 {
            let backup = file.commit_mcp(&mut session, append())?.unwrap();
            assert_eq!(load(root, &backup)?.messages.len(), n);
        }
        assert!(
            file.commit_mcp(&mut session, Change::Edit(vec![(0, "测试".into())]))?
                .is_none()
        );
        assert!(
            file.commit_mcp(&mut session, Change::Delete(vec![100]))
                .is_err()
        );
        assert!(load(root, &format!("../{id}")).is_err());
        assert!(load(root, "messages").is_err());
        assert!(load(root, &id)?.messages.is_empty());
        let before = list(root)?;
        assert_eq!(before.len(), 11);
        fs::write(path, "changed externally")?;
        assert!(file.commit_mcp(&mut session, append()).is_err());
        assert_eq!(list(root)?, before);
        assert_eq!(session.revision(), 12);
        Ok(())
    }
}
