//! Stage on the executable's volume. A child must open the desktop and
//! report its exact version before it may start processing normal events.
use super::{CURRENT, Cancel, Release, Result, http};
use std::{
    env,
    fs::{self, File},
    io::{self, BufRead, BufReader, Read, Write},
    os::windows::{fs::OpenOptionsExt, process::CommandExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::Duration,
};
use tempfile::TempDir;
use windows::{
    Win32::Storage::FileSystem::{MOVEFILE_WRITE_THROUGH, MoveFileExW},
    core::HSTRING,
};

pub struct Package {
    dir: TempDir,
    target: PathBuf,
    release: Release,
}

fn move_new(from: &Path, to: &Path) -> io::Result<()> {
    // Never replace a file created by another process in the meantime.
    unsafe {
        MoveFileExW(
            &HSTRING::from(from.as_os_str()),
            &HSTRING::from(to.as_os_str()),
            MOVEFILE_WRITE_THROUGH,
        )
    }
    .map_err(io::Error::other)
}
fn checked_file(path: &Path, release: &Release) -> Result<File> {
    // Share reads only until the newly launched child acknowledges readiness.
    let file = File::options().read(true).share_mode(1).open(path)?;
    release.verify(&file)?;
    Ok(file)
}

impl Package {
    fn new(target: PathBuf, release: Release) -> Result<Self> {
        let base = target.parent().ok_or("无法定位安装目录。")?;
        if !target
            .file_name()
            .is_some_and(|s| s.eq_ignore_ascii_case("vtt-preview.exe"))
            || !target.symlink_metadata()?.is_file()
        {
            return Err("仅支持原名为 vtt-preview.exe 的主程序。".into());
        }
        let dir = tempfile::Builder::new()
            .prefix(".vtt-rust-update-")
            .tempdir_in(base)?;
        Ok(Self {
            dir,
            target,
            release,
        })
    }
    fn staged(&self) -> PathBuf {
        self.dir.path().join("candidate.exe")
    }
    pub fn version(&self) -> &str {
        &self.release.version
    }

    pub fn download(release: Release, cancel: &Cancel, progress: &AtomicU64) -> Result<Self> {
        let package = Self::new(env::current_exe()?, release)?;
        let path = package.staged();
        {
            let mut file = File::create_new(&path)?;
            http::get(
                &package.release.url,
                package.release.size,
                cancel,
                |chunk| {
                    file.write_all(chunk)?;
                    progress.fetch_add(chunk.len() as u64, Ordering::Relaxed);
                    Ok(())
                },
            )?;
            file.sync_all()?;
        }
        checked_file(&path, &package.release)?;
        Ok(package)
    }
    pub fn apply(self) -> Result<()> {
        let target = self.target.clone();
        let result = self.replace(|path, version| launch(path, version, true));
        if let Err(err) = result {
            return Err(
                format!("Rust 更新未完成。{err}\n程序原路径为 {}", target.display()).into(),
            );
        }
        Ok(())
    }
    fn replace(self, start: impl FnOnce(&Path, &str) -> Result<()>) -> Result<()> {
        let staged = self.staged();
        checked_file(&staged, &self.release)?;
        let previous = self.dir.path().join("previous.exe");
        move_new(&self.target, &previous)?;
        // Never let TempDir clean up a successfully moved original.
        let backup = self.dir.keep();
        let mut moved = false;
        let result = (|| -> Result<()> {
            move_new(&staged, &self.target)?;
            moved = true;
            let _guard = checked_file(&self.target, &self.release)?;
            start(&self.target, &self.release.version)
        })();
        if let Err(err) = result {
            let rollback = (|| -> io::Result<()> {
                if moved {
                    move_new(&self.target, &staged)?;
                }
                move_new(&previous, &self.target)
            })();
            if let Err(restore) = rollback {
                return Err(format!(
                    "{err}\n自动回滚失败：{restore}\n旧程序保留在 {}",
                    previous.display()
                )
                .into());
            }
            let _ = fs::remove_file(&staged);
            let _ = fs::remove_dir(backup);
            return Err(format!("{err}\n已恢复旧版程序，请重新打开。").into());
        }
        Ok(())
    }
}

fn launch(path: &Path, version: &str, commit: bool) -> Result<()> {
    let mut child = Command::new(path)
        .arg("--update-ready")
        .current_dir(path.parent().ok_or("程序目录无效")?)
        .creation_flags(0x08000000)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut stdin = child.stdin.take().ok_or("更新握手失败")?;
    let stdout = child.stdout.take().ok_or("更新握手失败")?;
    let expected = format!("VTT-RUST {version}\n");
    let (send, recv) = mpsc::channel();
    std::thread::spawn(move || {
        let mut data = Vec::new();
        let _ = send.send(
            BufReader::new(stdout.take(128))
                .read_until(b'\n', &mut data)
                .map(|_| data),
        );
    });
    let result = (|| -> Result<()> {
        let received = recv
            .recv_timeout(Duration::from_secs(20))
            .map_err(|_| "新版本启动超时。")?
            .map_err(|_| "新版本未能初始化桌面。")?;
        if received != expected.as_bytes() {
            return Err("实际版本与发布清单不一致。".into());
        }
        if commit {
            stdin.write_all(b"G")?;
        }
        Ok(())
    })();
    drop(stdin);
    if result.is_err() || !commit {
        // This is our own pre-launch child. It has not entered the event loop.
        for _ in 0..40 {
            if child.try_wait()?.is_some() {
                return result;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
        let _ = child.kill();
        child.wait()?;
    }
    result
}

pub fn ready() -> Result<()> {
    let mut out = io::stdout().lock();
    writeln!(out, "VTT-RUST v{CURRENT}")?;
    out.flush()?;
    let mut command = [0];
    io::stdin().read_exact(&mut command)?;
    if command != *b"G" {
        return Err("更新未确认，已停止。".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};

    fn stage(target: &Path, bytes: &[u8], version: &str) -> Result<Package> {
        let package = Package::new(
            target.into(),
            Release {
                version: version.into(),
                url: String::new(),
                size: bytes.len() as u64,
                digest: format!("sha256:{:x}", Sha256::digest(bytes)),
            },
        )?;
        fs::write(package.staged(), bytes)?;
        Ok(package)
    }

    #[test]
    fn reject_tampering_and_restore_on_failure() -> Result<()> {
        let root = tempfile::tempdir()?;
        let target = root.path().join("vtt-preview.exe");
        fs::write(&target, b"original")?;
        let package = stage(&target, b"MZok", "v1.0.0")?;
        fs::write(package.staged(), b"MZxx")?;
        assert!(package.replace(|_, _| panic!()).is_err());
        assert_eq!(fs::read(&target)?, b"original");

        let package = stage(&target, b"MZok", "v1.0.0")?;
        let locked = File::options().read(true).share_mode(1).open(&target)?;
        assert!(package.replace(|_, _| panic!()).is_err());
        drop(locked);
        assert_eq!(fs::read(&target)?, b"original");

        let package = stage(&target, b"MZok", "v1.0.0")?;
        let err = package.replace(|_, _| Err("启动失败".into())).unwrap_err();
        assert!(err.to_string().contains("已恢复"));
        assert_eq!(fs::read(&target)?, b"original");
        assert_eq!(root.path().read_dir()?.count(), 1);
        Ok(())
    }

    #[test]
    fn retain_backup_if_rollback_blocked() -> Result<()> {
        let root = tempfile::tempdir()?;
        let target = root.path().join("vtt-preview.exe");
        fs::write(&target, b"original")?;
        let package = stage(&target, b"MZok", "v1.0.0")?;
        let staged = package.staged();
        let backup = package.dir.path().join("previous.exe");
        let err = package
            .replace(|_, _| {
                fs::write(&staged, b"occupied")?;
                Err("启动失败".into())
            })
            .unwrap_err();
        assert!(err.to_string().contains("自动回滚失败"));
        assert_eq!(fs::read(backup)?, b"original");
        assert_eq!(fs::read(staged)?, b"occupied");
        Ok(())
    }

    #[test]
    #[ignore = "requires a built preview and Windows desktop"]
    fn rust_update_handoff() -> Result<()> {
        let binary = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("dist/rust-preview/vtt-preview.exe");
        let bytes = fs::read(binary)?;
        let root = tempfile::tempdir()?;
        let target = root.path().join("vtt-preview.exe");
        let mut original = bytes.clone();
        original.extend_from_slice(b"old marker");
        fs::write(&target, &original)?;
        let data = root.path().join("rust-data");
        fs::create_dir(&data)?;
        let sentinel = data.join("sentinel");
        fs::write(&sentinel, b"unchanged")?;

        // Keep an actual mapped image active throughout both rename operations.
        let mut host = Command::new(&target)
            .arg("--mcp-stdio")
            .current_dir(root.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let mut stdin = host.stdin.take().unwrap();
        let mut stdout = BufReader::new(host.stdout.take().unwrap());
        stdin.write_all(b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\n")?;
        let mut reply = String::new();
        assert!(stdout.read_line(&mut reply)? > 0);
        let logs = root.path().join("rust-logs/diagnostics.log");
        assert!(!logs.exists());

        let test = |path: &Path, version: &str| launch(path, version, false);
        let bad = stage(&target, &bytes, "v9.99.999-beta.12345678")?;
        let err = bad.replace(test).unwrap_err();
        assert!(err.to_string().contains("实际版本"), "{err}");
        assert_eq!(fs::read(&target)?, original);
        let good = stage(&target, &bytes, &format!("v{CURRENT}"))?;
        let backup = good.dir.path().join("previous.exe");
        good.replace(test)?;
        assert_eq!(fs::read(&backup)?, original);
        assert_eq!(fs::read(&target)?, bytes);
        assert_eq!(fs::read(&sentinel)?, b"unchanged");
        let entries = fs::read_to_string(logs)?;
        assert!(entries.contains("application   启动"));
        assert!(!entries.contains("sentinel") && !entries.contains("vtt-preview.exe"));
        assert!(!data.join("application.lock").exists());
        assert!(host.try_wait()?.is_none());
        drop(stdin);
        assert!(host.wait()?.success());
        root.close()?;
        Ok(())
    }
}
