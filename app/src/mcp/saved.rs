//! Optional MCP session persistence. DPAPI protects the token and the grants
//! together, using the current Windows user and this particular data directory.
use super::{Service, catalog, wire};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Write},
    os::windows::{ffi::OsStrExt, fs::MetadataExt},
    path::Path,
};
use windows::{
    Win32::{
        Foundation::{HLOCAL, HWND, LocalFree},
        Security::Cryptography::*,
    },
    core::PCWSTR,
};

const NAME: &str = "mcp.dpapi";
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Credentials {
    version: u8,
    permissions: Vec<String>,
    token: String,
}

fn blob(bytes: &[u8]) -> io::Result<CRYPT_INTEGER_BLOB> {
    Ok(CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(bytes.len()).map_err(io::Error::other)?,
        pbData: bytes.as_ptr().cast_mut(),
    })
}
fn crypt(dir: &Path, data: &[u8], protect: bool) -> io::Result<Vec<u8>> {
    let mut entropy = b"ValorantToxicTamer/Rust/MCP/1".to_vec();
    entropy.extend(
        dir.canonicalize()?
            .as_os_str()
            .encode_wide()
            .flat_map(u16::to_le_bytes),
    );
    let input = blob(data)?;
    let extra = blob(&entropy)?;
    let mut output = CRYPT_INTEGER_BLOB::default();
    // SAFETY: input and entropy stay alive throughout the synchronous call.
    // The returned buffer belongs to LocalAlloc and must be freed once.
    unsafe {
        let result = if protect {
            CryptProtectData(
                &input,
                PCWSTR::null(),
                Some(&extra),
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                None,
                Some(&extra),
                None,
                None,
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        result.map_err(io::Error::other)?;
        if output.pbData.is_null() {
            return Err(io::Error::other("无法读取 Windows 加密结果。"));
        }
        let data = std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(output.pbData.cast())));
        Ok(data)
    }
}

impl Service {
    pub fn has_saved(dir: &Path) -> io::Result<bool> {
        match dir.join(NAME).symlink_metadata() {
            Ok(meta) if meta.is_file() && meta.file_attributes() & 0x400 == 0 => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e),
            _ => Err(io::Error::other("MCP 配置必须为普通文件。")),
        }
    }
    pub fn remember(&mut self, dir: &Path) -> io::Result<()> {
        if Self::has_saved(dir)? {
            return Err(io::Error::other("已有保存的 MCP 配置，请先清除。"));
        }
        self.persist(dir)
    }
    fn persist(&mut self, dir: &Path) -> io::Result<()> {
        let settings = Credentials {
            version: 1,
            permissions: catalog::PERMISSIONS
                .iter()
                .zip(self.grants)
                .filter(|(_, enabled)| *enabled)
                .map(|(name, _)| name.to_string())
                .collect(),
            token: self.token.clone(),
        };
        let data = crypt(dir, &serde_json::to_vec(&settings)?, true)?;
        vtt_storage::atomic(&dir.join(NAME), |f| f.write_all(&data))?;
        self.remembered = true;
        Ok(())
    }
    pub fn rotate(&mut self, hwnd: HWND, dir: &Path) -> io::Result<()> {
        if Self::has_saved(dir)? != self.remembered {
            return Err(io::Error::other("保存状态已变化，请先停用服务。"));
        }
        // Keep the old listener usable until both the new pipe and the
        // optional encrypted replacement are ready. Drop joins the old worker.
        let mut next = Self::start(hwnd, self.grants)?;
        if self.remembered {
            next.persist(dir)?;
        }
        *self = next;
        Ok(())
    }
    pub fn forget(dir: &Path) -> io::Result<()> {
        if Self::has_saved(dir)? {
            fs::remove_file(dir.join(NAME))?;
        }
        Ok(())
    }
    pub fn restore(hwnd: HWND, dir: &Path) -> io::Result<Option<Self>> {
        if !Self::has_saved(dir)? {
            return Ok(None);
        }
        let path = dir.join(NAME);
        let invalid = || io::Error::other("存储的 MCP 配置无效。");
        if !(1..=16384).contains(&path.metadata()?.len()) {
            return Err(invalid());
        }
        let settings: Credentials = serde_json::from_slice(&crypt(dir, &fs::read(path)?, false)?)?;
        let grants =
            catalog::PERMISSIONS.map(|name| settings.permissions.iter().any(|p| p == name));
        if settings.version != 1
            || !wire::valid(settings.token.as_bytes())
            || settings.permissions.is_empty()
            || grants.iter().filter(|&&v| v).count() != settings.permissions.len()
        {
            return Err(invalid());
        }
        Self::listen(hwnd, grants, settings.token, true).map(Some)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rotation_keeps_grants_and_rolls_back_on_save_failure() -> io::Result<()> {
        use std::os::windows::fs::OpenOptionsExt;
        let root = tempfile::tempdir()?;
        let dir = root.path();
        let hwnd = HWND::default();
        let mut service = Service::start(hwnd, [true; 10])?;
        let first = service.token.clone();
        service.rotate(hwnd, dir)?;
        assert!(first != service.token && !Service::has_saved(dir)?);
        service.remember(dir)?;
        let token = service.token.clone();
        let session = service.session.clone();
        let path = dir.join(NAME);
        let bytes = fs::read(&path)?;
        let guard = fs::File::options().read(true).share_mode(1).open(&path)?;
        assert!(service.rotate(hwnd, dir).is_err());
        assert!(service.token == token && fs::read(&path)? == bytes);
        drop(guard);
        service.undo = Some((1, "old".into()));
        service.rotate(hwnd, dir)?;
        assert!(service.undo.is_none() && service.session != session && service.token != token);
        let new = service.token.clone();
        drop(service);
        let restored = Service::restore(hwnd, dir)?.unwrap();
        assert!(restored.grants == [true; 10] && restored.token == new);
        Ok(())
    }
    #[test]
    fn protected_grants_and_token_survive_only_explicit_restart() -> io::Result<()> {
        let first = tempfile::tempdir()?;
        let second = tempfile::tempdir()?;
        let dir = first.path();
        let hwnd = HWND::default();
        let mut grants = catalog::DEFAULT;
        grants[3] = true;
        let mut service = Service::start(hwnd, grants)?;
        assert!(!Service::has_saved(dir)?);
        let old = service.session.clone();
        let token = service.token.clone();
        service.remember(dir)?;
        drop(service);
        let path = dir.join(NAME);
        let mut bytes = fs::read(&path)?;
        assert!(!bytes.windows(token.len()).any(|v| v == token.as_bytes()));
        fs::write(second.path().join(NAME), &bytes)?;
        assert!(Service::restore(hwnd, second.path()).is_err());
        let restored = Service::restore(hwnd, dir)?.unwrap();
        assert!(restored.token == token && restored.grants == grants && restored.remembered);
        assert_ne!(restored.session, old);
        drop(restored);
        let i = bytes.len() / 2;
        bytes[i] ^= 1;
        fs::write(&path, &bytes)?;
        assert!(Service::restore(hwnd, dir).is_err());
        assert_eq!(fs::read(path)?, bytes);
        Service::forget(dir)?;
        assert!(Service::restore(hwnd, dir)?.is_none());
        Ok(())
    }
}
