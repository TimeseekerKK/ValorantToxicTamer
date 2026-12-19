//! Import only the Python application's active library, settings and wheel.
//! Leave the original installation and its credentials in place.
use super::*;
use std::os::windows::fs::MetadataExt;
use tempfile::TempDir;

const FILES: [&str; 3] = ["messages.json", "config.json", "category-wheel.json"];
const REPARSE_POINT: u32 = 0x400;

pub(super) fn lock(path: &Path) -> io::Result<File> {
    const DELETE_ON_CLOSE: u32 = 0x04000000;
    const OPEN_REPARSE_POINT: u32 = 0x00200000;
    if let Ok(meta) = path.symlink_metadata()
        && (!meta.is_file() || meta.file_attributes() & REPARSE_POINT != 0 || meta.len() > 0)
    {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "锁文件异常或被占用，请确认程序未在运行。",
        ));
    }
    let file = File::options()
        .create(true)
        .write(true)
        .share_mode(0)
        .custom_flags(DELETE_ON_CLOSE | OPEN_REPARSE_POINT)
        .open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.file_attributes() & REPARSE_POINT != 0 || meta.len() > 0 {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "锁文件异常。"));
    }
    Ok(file)
}

fn check_directory(path: &Path) -> io::Result<()> {
    let meta = path.symlink_metadata()?;
    if !meta.is_dir() || meta.file_attributes() & REPARSE_POINT != 0 {
        return Err(invalid("数据目录必须是普通目录，不能是链接。"));
    }
    Ok(())
}

fn read(dir: &Path) -> io::Result<[Option<Vec<u8>>; 3]> {
    let mut values = [None, None, None];
    for (i, name) in FILES.iter().enumerate() {
        let path = dir.join(name);
        let meta = match path.symlink_metadata() {
            Err(e) if i > 0 && e.kind() == io::ErrorKind::NotFound => continue,
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                return Err(invalid("旧版目录缺少 messages.json。"));
            }
            result => result?,
        };
        if !meta.is_file() || meta.file_attributes() & REPARSE_POINT != 0 {
            return Err(invalid(format!("不能导入链接或特殊文件：{name}")));
        }
        values[i] = Some(fs::read(path)?);
    }
    Ok(values)
}

fn empty_target(target: &Path, allow_lock: bool) -> io::Result<()> {
    match check_directory(target) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        result => result?,
    }
    for entry in fs::read_dir(target)? {
        if !allow_lock || entry?.file_name() != "application.lock" {
            return Err(invalid(
                "Rust 数据目录非空，未覆盖任何文件。仅导入消息可使用「从 JSON 恢复消息库」。",
            ));
        }
    }
    Ok(())
}

pub struct Transfer {
    _locks: [File; 2],
    stage: TempDir,
    target: PathBuf,
    source: PathBuf,
    original: [Option<Vec<u8>>; 3],
    expected: [Option<Vec<u8>>; 3],
    pub count: usize,
}

impl Transfer {
    /// The running preview may still own its application.lock during preparation.
    pub fn prepare(source: &Path, target: &Path) -> io::Result<Self> {
        check_directory(source)?;
        empty_target(target, true)?;
        let source = source.canonicalize()?;
        let base = parent(target).canonicalize()?;
        let dest = base.join(target.file_name().ok_or_else(|| invalid("无效目标目录"))?);
        if dest.starts_with(&source) || source.starts_with(&dest) {
            return Err(invalid("新旧数据目录不能相同或互相包含。"));
        }
        let locks = [
            lock(&base.join(".vtt-data-migration.lock"))
                .map_err(|_| invalid("另一项迁移正在进行或目标目录不可写。"))?,
            lock(&source.join("application.lock"))
                .map_err(|_| invalid("旧版数据正在使用或无法锁定。请先从托盘退出旧版程序。"))?,
        ];
        let original = read(&source)?;
        let (library, _) = read_library(original[0].as_deref().unwrap())?;
        let mut expected = original.clone();
        if let Some(bytes) = original[1].as_deref() {
            let mut cfg = settings(bytes)?;
            // Run entries belong to the installation, not to the imported data.
            cfg.autostart = false;
            cfg.auto_enable_hotkeys = false;
            expected[1] = Some(serde_json::to_vec_pretty(&cfg).map_err(invalid)?);
        }
        if let Some(bytes) = original[2].as_deref() {
            wheel_settings(bytes)?;
        }
        let stage = Builder::new().prefix(".vtt-import-").tempdir_in(&base)?;
        for (name, value) in FILES.iter().zip(&expected) {
            if let Some(bytes) = value {
                let mut file = File::create_new(stage.path().join(name))?;
                file.write_all(bytes)?;
                file.sync_all()?;
            }
        }
        Ok(Self {
            _locks: locks,
            stage,
            source,
            target: dest,
            original,
            expected,
            count: library.messages.len(),
        })
    }

    /// Release the preview lock first. A live lock, a concurrent edit or any
    /// new target entry prevents the directory rename.
    pub fn commit(self) -> io::Result<()> {
        check_directory(&self.source)?;
        if read(&self.source)? != self.original
            || read(self.stage.path())? != self.expected
            || fs::read_dir(self.stage.path())?.count() != self.expected.iter().flatten().count()
        {
            return Err(invalid("源文件已变化或复制校验失败，未导入。"));
        }
        empty_target(&self.target, false)?;
        if self.target.try_exists()? {
            let mut moved = Vec::new();
            for (name, value) in FILES.iter().zip(&self.expected) {
                if value.is_some() {
                    let dst = self.target.join(name);
                    if let Err(err) = fs::rename(self.stage.path().join(name), &dst) {
                        for path in moved {
                            let _ = fs::remove_file(path);
                        }
                        return Err(err);
                    }
                    moved.push(dst);
                }
            }
            return Ok(());
        }
        fs::rename(self.stage.path(), &self.target)?;
        let _ = self.stage.keep();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn legacy_import_excludes_secrets_and_preserves_originals() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let source = root.path().join("旧版 数据");
        let dest = root.path().join("data");
        fs::create_dir(&source)?;
        fs::create_dir(&dest)?;
        fs::write(source.join("messages.json"), r#"["中路🙂","B 点"]"#)?;
        fs::write(source.join("mcp.json"), "not imported")?;
        let mut cfg = Settings::default();
        cfg.autostart = true;
        cfg.auto_enable_hotkeys = true;
        cfg.team_hotkey = "F6".into();
        save_settings(&source.join("config.json"), &cfg)?;
        save_wheel(
            &source.join("category-wheel.json"),
            &WheelSettings {
                enabled: true,
                categories: vec![UNCATEGORIZED.into()],
            },
        )?;
        let before = read(&source)?;
        let preview = Store::open(&dest.join("messages.json"))?;
        let plan = Transfer::prepare(&source, &dest)?;
        assert_eq!(plan.count, 2);
        assert!(Store::open(&source.join("messages.json")).is_err());
        drop(preview);
        plan.commit()?;
        let imported = Store::open(&dest.join("messages.json"))?;
        assert_eq!(imported.session().library().messages[0].text, "中路🙂");
        let config = settings(&fs::read(dest.join("config.json"))?)?;
        assert!(!config.autostart);
        assert!(!config.auto_enable_hotkeys);
        assert_eq!(config.team_hotkey, "F6");
        assert_eq!(before, read(&source)?);
        assert_eq!(before[2], read(&dest)?[2]);
        assert!(!dest.join("mcp.json").exists());
        assert!(Transfer::prepare(&source, &dest).is_err());
        Ok(())
    }
    #[test]
    fn conflicts_corruption_and_cancellation_leave_no_partial_library() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let source = root.path().join("source");
        let dest = root.path().join("target");
        fs::create_dir(&source)?;
        fs::write(source.join("messages.json"), "[]")?;
        assert!(Transfer::prepare(&source, &source.join("new")).is_err());
        let guard = Store::open(&source.join("messages.json"))?;
        assert!(Transfer::prepare(&source, &dest).is_err());
        drop(guard);
        drop(Transfer::prepare(&source, &dest)?);
        let plan = Transfer::prepare(&source, &dest)?;
        fs::write(plan.stage.path().join("messages.json"), "bad")?;
        assert!(plan.commit().is_err());
        let plan = Transfer::prepare(&source, &dest)?;
        fs::write(source.join("config.json"), "bad")?;
        assert!(plan.commit().is_err());
        assert!(Transfer::prepare(&source, &dest).is_err());
        assert!(!dest.exists());
        save_wheel(
            &source.join("category-wheel.json"),
            &WheelSettings::default(),
        )?;
        fs::remove_file(source.join("config.json"))?;
        let plan = Transfer::prepare(&source, &dest)?;
        fs::create_dir(&dest)?;
        fs::write(dest.join("keep"), "original")?;
        assert!(plan.commit().is_err());
        assert_eq!(fs::read(dest.join("keep"))?, b"original");
        assert!(!dest.join("messages.json").exists());
        assert!(!source.join("application.lock").exists());
        Ok(())
    }

    #[test]
    fn zero_byte_orphan_lock_recovers_but_non_empty_lock_is_rejected() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let data = root.path().join("data");
        fs::create_dir(&data)?;
        let lock_path = data.join("application.lock");
        fs::write(&lock_path, b"")?;
        let store = Store::open(&data.join("messages.json"))?;
        assert!(Store::open(&data.join("messages.json")).is_err());
        drop(store);
        assert!(!lock_path.exists());

        fs::write(&lock_path, b"occupied")?;
        assert!(Store::open(&data.join("messages.json")).is_err());
        assert_eq!(fs::read(&lock_path)?, b"occupied");
        Ok(())
    }

    #[test]
    fn commit_preserves_existing_empty_target_directory() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let source = root.path().join("source");
        let dest = root.path().join("dest");
        fs::create_dir(&source)?;
        fs::create_dir(&dest)?;
        fs::write(source.join("messages.json"), r#"["保留目录"]"#)?;
        let plan = Transfer::prepare(&source, &dest)?;
        plan.commit()?;
        assert!(dest.is_dir());
        assert_eq!(
            fs::read(dest.join("messages.json"))?,
            "[\"保留目录\"]".as_bytes()
        );
        Ok(())
    }
}
