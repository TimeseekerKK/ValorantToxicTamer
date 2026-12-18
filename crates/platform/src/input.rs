use vtt_core::sender::{Input, Key, Outcome};
use windows::Win32::{
    Foundation::CloseHandle,
    System::Diagnostics::ToolHelp::*,
    UI::{
        Input::KeyboardAndMouse::*,
        WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId},
    },
};

#[derive(PartialEq, Eq, Debug)]
pub struct GameWindow {
    window: usize,
    pid: u32,
}

impl GameWindow {
    pub fn handle(&self) -> windows::Win32::Foundation::HWND {
        windows::Win32::Foundation::HWND(self.window as _)
    }
    fn current() -> Option<Self> {
        unsafe {
            let hwnd = GetForegroundWindow();
            let mut pid = 0;
            if hwnd.is_invalid() || GetWindowThreadProcessId(hwnd, Some(&mut pid)) == 0 || pid == 0
            {
                return None;
            }
            Some(Self {
                window: hwnd.0 as usize,
                pid,
            })
        }
    }
    pub fn verify() -> Result<Self, String> {
        let target = Self::current().ok_or("没有前台窗口")?;
        let name = process_name(target.pid).map_err(|e| format!("无法确认前台进程：{e}"))?;
        if !name.eq_ignore_ascii_case("VALORANT-Win64-Shipping.exe") || !target.foreground() {
            return Err("无畏契约不在前台，已忽略快捷键".into());
        }
        Ok(target)
    }
}

fn process_name(pid: u32) -> windows::core::Result<String> {
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)?;
        let result = (|| {
            let mut entry = PROCESSENTRY32W {
                dwSize: size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            Process32FirstW(snapshot, &mut entry)?;
            while entry.th32ProcessID != pid {
                Process32NextW(snapshot, &mut entry)?;
            }
            let end = entry
                .szExeFile
                .iter()
                .position(|c| *c == 0)
                .unwrap_or(entry.szExeFile.len());
            Ok(String::from_utf16_lossy(&entry.szExeFile[..end]))
        })();
        let _ = CloseHandle(snapshot);
        result
    }
}

fn event(vk: VIRTUAL_KEY, scan: u16, flags: KEYBD_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: scan,
                dwFlags: flags,
                ..Default::default()
            },
        },
    }
}
fn key(key: Key, up: bool) -> Result<INPUT, String> {
    let flags = if up {
        KEYEVENTF_KEYUP
    } else {
        KEYBD_EVENT_FLAGS(0)
    };
    match key {
        Key::Enter => Ok(event(VK_RETURN, 0, flags)),
        Key::Shift => {
            let scan = unsafe { MapVirtualKeyW(VK_LSHIFT.0 as u32, MAPVK_VK_TO_VSC) };
            if scan == 0 {
                return Err("无法获取左 Shift 扫描码".into());
            }
            Ok(event(
                VIRTUAL_KEY(0),
                scan as u16,
                flags | KEYEVENTF_SCANCODE,
            ))
        }
    }
}
fn emit(batch: &[INPUT]) -> Outcome {
    let sent = unsafe { SendInput(batch, size_of::<INPUT>() as i32) } as usize;
    if sent == batch.len() {
        Ok(())
    } else {
        Err(format!(
            "Windows 只接受了 {sent}/{} 个输入事件",
            batch.len()
        ))
    }
}

fn unicode(ch: char) -> ([INPUT; 4], usize) {
    let mut batch = [INPUT::default(); 4];
    let mut n = 0;
    for unit in ch.encode_utf16(&mut [0; 2]) {
        for flag in [KEYEVENTF_UNICODE, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP] {
            batch[n] = event(VIRTUAL_KEY(0), *unit, flag);
            n += 1;
        }
    }
    (batch, n)
}

impl Input for GameWindow {
    fn foreground(&self) -> bool {
        Self::current().as_ref() == Some(self)
    }
    fn modifiers(&self) -> bool {
        [VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN, VK_RWIN]
            .iter()
            .any(|vk| unsafe { GetAsyncKeyState(vk.0 as i32) < 0 })
    }
    fn press(&mut self, keys: &[Key]) -> Outcome {
        let batch = keys
            .iter()
            .map(|&k| key(k, false))
            .collect::<Result<Vec<_>, _>>()?;
        emit(&batch)
    }
    fn release(&mut self, k: Key) -> Outcome {
        emit(&[key(k, true)?])
    }
    fn character(&mut self, ch: char) -> Outcome {
        let (batch, n) = unicode(ch);
        let result = emit(&batch[..n]);
        if result.is_err() {
            for up in batch[1..n].iter().step_by(2) {
                let _ = emit(std::slice::from_ref(up));
            }
        }
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unicode_pairs_and_channel_keys() {
        let (events, n) = unicode('🙂');
        assert_eq!(n, 4);
        let expected: Vec<_> = "🙂".encode_utf16().collect();
        for (i, e) in events.iter().enumerate() {
            let k = unsafe { e.Anonymous.ki };
            assert_eq!(k.wScan, expected[i / 2]);
            assert_eq!(k.dwFlags.contains(KEYEVENTF_KEYUP), i % 2 == 1);
            assert!(k.dwFlags.contains(KEYEVENTF_UNICODE));
        }
        assert_eq!(unicode('中').1, 2);
        assert_eq!(
            unsafe { key(Key::Enter, false).unwrap().Anonymous.ki.wVk },
            VK_RETURN
        );
        assert!(unsafe {
            key(Key::Shift, true)
                .unwrap()
                .Anonymous
                .ki
                .dwFlags
                .contains(KEYEVENTF_SCANCODE | KEYEVENTF_KEYUP)
        });
    }
}
