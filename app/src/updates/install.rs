//! Download, verify, and hand off to the official Inno Setup installer.
use super::{Cancel, Release, Result, http};
use std::{
    env,
    fs::File,
    io::Write,
    os::windows::fs::{MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};
use tempfile::TempDir;
use windows::{
    Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
    core::{HSTRING, w},
};

pub struct Package {
    dir: TempDir,
    installer: PathBuf,
    release: Release,
}

fn checked_file(path: &Path, release: &Release) -> Result<File> {
    const OPEN_REPARSE_POINT: u32 = 0x00200000;
    const REPARSE_POINT: u32 = 0x400;
    let file = File::options()
        .read(true)
        .share_mode(1)
        .custom_flags(OPEN_REPARSE_POINT)
        .open(path)?;
    let meta = file.metadata()?;
    if !meta.is_file() || meta.file_attributes() & REPARSE_POINT != 0 {
        return Err("安装包不能是链接或特殊文件。".into());
    }
    release.verify(&file)?;
    Ok(file)
}

fn quote_dir_arg(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let trimmed = if raw.len() > 3 {
        raw.trim_end_matches(['\\', '/'])
    } else {
        raw.as_ref()
    };
    let trailing_slashes = trimmed.bytes().rev().take_while(|&b| b == b'\\').count();
    if trailing_slashes > 0 {
        format!("{trimmed}{}", "\\".repeat(trailing_slashes))
    } else {
        trimmed.to_owned()
    }
}

fn installer_args(install_dir: &Path) -> String {
    let dir = quote_dir_arg(install_dir);
    let data = quote_dir_arg(&install_dir.join("data"));
    format!("/DIR=\"{dir}\" /DATASOURCE=\"{data}\" /NORESTART")
}

impl Package {
    fn new(release: Release) -> Result<Self> {
        let dir = tempfile::Builder::new()
            .prefix("vtt-update-")
            .tempdir_in(env::temp_dir())?;
        let installer = dir
            .path()
            .join(format!("ValorantToxicTamer-Setup-{}.exe", release.version));
        Ok(Self {
            dir,
            installer,
            release,
        })
    }

    pub fn version(&self) -> &str {
        &self.release.version
    }

    pub fn download(release: Release, cancel: &Cancel, progress: &AtomicU64) -> Result<Self> {
        let package = Self::new(release)?;
        {
            let mut file = File::create_new(&package.installer)?;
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
        checked_file(&package.installer, &package.release)?;
        Ok(package)
    }

    pub fn apply(self) -> Result<()> {
        let _guard = checked_file(&self.installer, &self.release)?;
        let install_dir = env::current_exe()?
            .parent()
            .ok_or("无法定位安装目录。")?
            .to_path_buf();
        let params = installer_args(&install_dir);
        let result = unsafe {
            ShellExecuteW(
                None,
                w!("open"),
                &HSTRING::from(self.installer.as_os_str()),
                &HSTRING::from(params),
                &HSTRING::from(install_dir.as_os_str()),
                SW_SHOWNORMAL,
            )
        };
        if result.0 as isize <= 32 {
            return Err(format!("无法启动安装向导（代码 {}）。", result.0 as isize).into());
        }
        let _ = self.dir.keep();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    use std::fs;

    fn stage(bytes: &[u8], version: &str) -> Result<Package> {
        let package = Package::new(Release {
            version: version.into(),
            url: String::new(),
            size: bytes.len() as u64,
            digest: format!("sha256:{:x}", Sha256::digest(bytes)),
        })?;
        fs::write(&package.installer, bytes)?;
        Ok(package)
    }

    #[test]
    fn reject_tampering_and_format_installer_args() -> Result<()> {
        let package = stage(b"MZok", "v3.0.0-beta.1")?;
        {
            let _guard = checked_file(&package.installer, &package.release)?;
            assert!(fs::write(&package.installer, b"MZxx").is_err());
        }
        fs::write(&package.installer, b"MZxx")?;
        assert!(checked_file(&package.installer, &package.release).is_err());

        let args = installer_args(Path::new(r"D:\Apps\ValorantToxicTamer"));
        assert_eq!(
            args,
            r#"/DIR="D:\Apps\ValorantToxicTamer" /DATASOURCE="D:\Apps\ValorantToxicTamer\data" /NORESTART"#
        );
        let root_args = installer_args(Path::new(r"D:\"));
        assert_eq!(root_args, r#"/DIR="D:\\" /DATASOURCE="D:\data" /NORESTART"#);
        Ok(())
    }
}
