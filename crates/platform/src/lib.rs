//! Windows resources used by the tray and diagnostics.
pub mod hotkey;
pub mod input;
mod security;
pub mod startup;
pub use security::CurrentUserPipeSecurity;
use windows::Win32::{
    Foundation::{CloseHandle, FILETIME, HANDLE, HWND},
    System::{ProcessStatus::*, SystemInformation::GetSystemTimePreciseAsFileTime, Threading::*},
    UI::{Shell::*, WindowsAndMessaging::HICON},
};

/// Named mutex matched by Inno Setup's `AppMutex` directive to detect running instances.
pub struct AppMutex(HANDLE);

impl AppMutex {
    pub fn acquire() -> Option<Self> {
        use windows::core::w;
        // SAFETY: valid constant UTF-16 name; handle is released in Drop.
        unsafe { CreateMutexW(None, false, w!("Local\\ValorantToxicTamer")) }
            .ok()
            .map(Self)
    }
}

impl Drop for AppMutex {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

pub struct Tray {
    data: NOTIFYICONDATAW,
    tip: &'static str,
}
pub const TRAY_EVENT: u32 = 0x8001;

pub fn process_age_ms() -> windows::core::Result<f64> {
    fn ticks(t: FILETIME) -> u64 {
        (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)
    }
    let [mut created, mut exit, mut kernel, mut user] = [FILETIME::default(); 4];
    unsafe {
        GetProcessTimes(
            GetCurrentProcess(),
            &mut created,
            &mut exit,
            &mut kernel,
            &mut user,
        )?;
        Ok(ticks(GetSystemTimePreciseAsFileTime()).saturating_sub(ticks(created)) as f64 / 10000.)
    }
}

pub fn handles() -> windows::core::Result<[u32; 3]> {
    let mut count = 0;
    unsafe {
        let process = GetCurrentProcess();
        GetProcessHandleCount(process, &mut count)?;
        Ok([
            count,
            GetGuiResources(process, GR_GDIOBJECTS),
            GetGuiResources(process, GR_USEROBJECTS),
        ])
    }
}

impl Tray {
    pub fn register(hwnd: HWND, icon: HICON) -> Option<Self> {
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: 1,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: TRAY_EVENT,
            hIcon: icon,
            ..Default::default()
        };
        let tip = "ValorantToxicTamer";
        Self::write_tip(&mut data, tip);
        // SAFETY: Windows copies the notification structure on this call.
        if unsafe { Shell_NotifyIconW(NIM_ADD, &data) }.as_bool() {
            Some(Self { data, tip })
        } else {
            None
        }
    }

    fn write_tip(data: &mut NOTIFYICONDATAW, tip: &str) {
        let mut used = 0;
        for ch in tip.chars() {
            if used + ch.len_utf16() >= data.szTip.len() {
                break;
            }
            used += ch.encode_utf16(&mut data.szTip[used..]).len();
        }
        data.szTip[used] = 0;
    }

    pub fn set_tip(&mut self, tip: &'static str) -> bool {
        if self.tip == tip {
            return true;
        }
        Self::write_tip(&mut self.data, tip);
        self.data.uFlags = NIF_TIP;
        if unsafe { Shell_NotifyIconW(NIM_MODIFY, &self.data) }.as_bool() {
            self.tip = tip;
            true
        } else {
            false
        }
    }
}
impl Drop for Tray {
    fn drop(&mut self) {
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &self.data);
        }
    }
}

pub fn memory() -> windows::core::Result<(usize, usize)> {
    let mut info = PROCESS_MEMORY_COUNTERS_EX {
        cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        ..Default::default()
    };
    // SAFETY: cb includes the extended fields and the API accepts both layouts.
    unsafe {
        GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut info).cast(), info.cb)?;
    }
    Ok((info.WorkingSetSize, info.PrivateUsage))
}

pub fn private_working_set() -> Option<usize> {
    let mut info = PROCESS_MEMORY_COUNTERS_EX2 {
        cb: size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32,
        ..Default::default()
    };
    // Older Windows builds can return only the shorter counters structure.
    unsafe {
        GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut info).cast(), info.cb).ok()?;
    }
    (info.PrivateWorkingSetSize > 0).then_some(info.PrivateWorkingSetSize)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_mutex_can_be_acquired_and_released() {
        assert!(AppMutex::acquire().is_some());
    }
}
