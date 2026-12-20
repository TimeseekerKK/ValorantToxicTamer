//! The preview never edits the Python installation's Run entry.
use std::path::Path;
use windows::{
    Win32::{
        Foundation::{ERROR_CANCELLED, ERROR_FILE_NOT_FOUND},
        System::Registry::*,
        UI::{Shell::*, WindowsAndMessaging::SW_SHOWNORMAL},
    },
    core::{HSTRING, PCWSTR, w},
};

const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const NAME: PCWSTR = w!("ValorantToxicTamer");

fn command(path: &Path) -> Result<Vec<u16>, String> {
    use std::os::windows::ffi::OsStrExt;
    let quoted: Vec<_> = [34]
        .into_iter()
        .chain(path.as_os_str().encode_wide())
        .chain([34, 0])
        .collect();
    if quoted.len() > 260 {
        return Err("程序路径过长，请移到较短的路径后再启用登录启动。".into());
    }
    Ok(quoted)
}

fn read() -> Result<Option<Vec<u16>>, String> {
    let mut buf = [0u16; 261];
    let mut bytes = std::mem::size_of_val(&buf) as u32;
    let code = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN,
            NAME,
            RRF_RT_REG_SZ,
            None,
            Some(buf.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    };
    if code == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    code.ok().map_err(|e| format!("无法读取登录启动项。{e}"))?;
    Ok(Some(buf[..bytes as usize / 2].to_vec()))
}

fn write(value: Option<&[u16]>) -> Result<(), String> {
    let code = unsafe {
        match value {
            Some(s) => RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN,
                NAME,
                REG_SZ.0,
                Some(s.as_ptr().cast()),
                std::mem::size_of_val(s) as u32,
            ),
            None => RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, NAME),
        }
    };
    if value.is_none() && code == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    code.ok().map_err(|e| format!("无法修改登录启动项。{e}"))
}

/// A preview can be moved or uninstalled without removing its data.
pub fn registered_here() -> Result<bool, String> {
    let Some(entry) = read()? else {
        return Ok(false);
    };
    Ok(entry == command(&std::env::current_exe().map_err(|e| e.to_string())?)?)
}

// Never write a Run value on normal startup or unrelated settings changes.
pub fn save(
    previous: bool,
    enabled: bool,
    persist: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    if previous == enabled {
        return persist();
    }
    let cmd = command(&std::env::current_exe().map_err(|e| e.to_string())?)?;
    update(&cmd, enabled, read()?, write, persist)
}

fn update(
    cmd: &[u16],
    enabled: bool,
    old: Option<Vec<u16>>,
    mut set: impl FnMut(Option<&[u16]>) -> Result<(), String>,
    persist: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    if old.as_deref().is_some_and(|s| s != cmd) {
        return Err("另一个路径已占用登录启动项，请先在原位置关闭登录启动。".into());
    }
    let new = enabled.then_some(cmd);
    if old.as_deref() == new {
        return persist();
    }
    set(new)?;
    if let Err(error) = persist() {
        set(old.as_deref()).map_err(|e| format!("{error}\n恢复登录启动项失败。{e}"))?;
        return Err(error);
    }
    Ok(())
}

pub const ELEVATED_MARKER: &str = "--elevated";

fn elevated_params(mode: &str) -> String {
    if mode.is_empty() {
        ELEVATED_MARKER.into()
    } else {
        format!("{mode} {ELEVATED_MARKER}")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Elevation {
    AlreadyAdmin,
    Relaunched,
    Cancelled,
}

pub fn is_admin() -> bool {
    unsafe { IsUserAnAdmin() }.as_bool()
}

/// Called on normal desktop startup before opening the data directory.
pub fn relaunch_admin(mode: &str) -> Result<Elevation, String> {
    if is_admin() {
        return Ok(Elevation::AlreadyAdmin);
    }
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let exe_h = HSTRING::from(exe.as_os_str());
    let params_h = HSTRING::from(elevated_params(mode));
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(exe_h.as_ptr()),
        lpParameters: PCWSTR(params_h.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    match unsafe { ShellExecuteExW(&mut info) } {
        Ok(()) => Ok(Elevation::Relaunched),
        Err(e) if e.code() == ERROR_CANCELLED.to_hresult() => Ok(Elevation::Cancelled),
        Err(e) => Err(format!("管理员启动失败（{e}）。")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoted_command_and_rollback_without_registry_access() {
        let cmd = command(Path::new(r"K:\测试 a\VTT.exe")).unwrap();
        assert_eq!(
            String::from_utf16(&cmd).unwrap(),
            "\"K:\\测试 a\\VTT.exe\"\0"
        );
        for enable in [true, false] {
            let old = (!enable).then(|| cmd.clone());
            let mut writes = Vec::new();
            let result = update(
                &cmd,
                enable,
                old.clone(),
                |s| {
                    writes.push(s.map(<[u16]>::to_vec));
                    Ok(())
                },
                || Err("disk".into()),
            );
            assert_eq!(result, Err("disk".into()));
            assert_eq!(writes, [enable.then(|| cmd.clone()), old]);
        }
        assert!(update(&cmd, false, Some(vec![1]), |_| panic!(), || panic!()).is_err());
        assert!(update(&cmd, true, None, |_| Err("access".into()), || panic!()).is_err());
        assert!(save(false, false, || Ok(())).is_ok());
    }

    #[test]
    fn elevated_params_preserve_mode_and_marker() {
        assert_eq!(elevated_params(""), "--elevated");
        assert_eq!(elevated_params("--tray"), "--tray --elevated");
    }
}
