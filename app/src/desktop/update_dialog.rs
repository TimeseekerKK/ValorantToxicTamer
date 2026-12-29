use super::*;
use crate::updates::{self, Cancel, Package, Release};
use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    thread::JoinHandle,
};
use vtt_storage::preferences::{Channel, Preferences};
use windows::{
    Win32::UI::{
        Input::KeyboardAndMouse::EnableWindow,
        Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
    },
    core::HSTRING,
};

enum Outcome {
    Checked(Option<Release>),
    Verified(Package),
}
#[derive(Default)]
struct State {
    preferences: Preferences,
    worker: Option<JoinHandle<std::result::Result<Outcome, String>>>,
    cancel: Arc<Cancel>,
    received: Arc<AtomicU64>,
    expected: u64,
    available: Option<Release>,
    verified: Option<Package>,
}
thread_local! {static STATE:RefCell<State>=RefCell::new(State::default());}

#[cfg(test)]
pub(super) fn simulate_check(dialog: HWND) -> Result<()> {
    use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
    STATE.with(|cell| {
        let mut state = cell.borrow_mut();
        state.worker = Some(std::thread::spawn(|| {
            Ok(Outcome::Checked(Some(Release {
                version: "v1.0.0-beta.1".to_owned(),
                url: String::new(),
                size: 10,
                digest: String::new(),
            })))
        }));
        state.buttons(dialog)?;
        unsafe {
            for id in 11..=14 {
                assert!(!IsWindowEnabled(GetDlgItem(Some(dialog), id)?).as_bool());
            }
        }
        dialogs::select(dialog, 11, 0);
        state.change_channel(dialog, false)?;
        assert_eq!(dialogs::chosen(dialog, 11)?, 1);
        while state.worker.is_some() {
            std::thread::yield_now();
            state.poll(dialog)?;
        }
        Ok(())
    })
}

fn label(dialog: HWND, id: i32, text: &str) -> Result<()> {
    unsafe {
        SetDlgItemTextW(dialog, id, &HSTRING::from(text))?;
    }
    Ok(())
}
fn directory() -> Result<std::path::PathBuf> {
    access(|app| app.local.as_ref().map(|local| local.dir.clone()))
        .flatten()
        .ok_or_else(|| "未打开本地消息库。".into())
}

fn log(status: &'static str) {
    access(|app| app.journal.event("update", status));
}

// Scrolling the dialog must not silently persist a different update channel.
unsafe extern "system" fn channel_input(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    id: usize,
    _: usize,
) -> LRESULT {
    unsafe {
        if msg == WM_MOUSEWHEEL && SendMessageW(hwnd, CB_GETDROPPEDSTATE, None, None).0 == 0 {
            return LRESULT(0);
        }
        if msg == WM_NCDESTROY {
            let _ = RemoveWindowSubclass(hwnd, Some(channel_input), id);
        }
        DefSubclassProc(hwnd, msg, w, l)
    }
}

fn warning(target: &str) -> Result<&'static str> {
    Ok(if updates::downgrade(updates::CURRENT, target)? {
        "目标正式版低于当前 Beta，安装后将降级。\r\n"
    } else {
        ""
    })
}

impl State {
    fn init(&mut self, dialog: HWND) -> Result<()> {
        self.preferences = Preferences::load(&directory()?);
        if self.preferences.invalid {
            log("更新设置读取失败，暂用正式版");
        }
        dialogs::combo(
            dialog,
            11,
            ["正式版".into(), "Beta".into()],
            usize::from(self.preferences.channel == Channel::Beta),
        )?;
        unsafe {
            SetWindowSubclass(GetDlgItem(Some(dialog), 11)?, Some(channel_input), 2, 0).ok()?;
        }
        label(dialog, 9, &format!("当前版本 v{}", updates::CURRENT))?;
        self.intro(dialog, None)
    }

    fn intro(&self, dialog: HWND, backup: Option<&Path>) -> Result<()> {
        let hint = if self.preferences.invalid {
            "设置无法读取，暂用正式版。修复或切换渠道时会先备份原文件。"
        } else if self.preferences.channel == Channel::Beta {
            "自动保存。接收正式版和 Beta 中版本号最高的一版。测试功能可能不稳定。"
        } else {
            "自动保存。只接收正式版，从 Beta 切回时可能会降级。"
        };
        label(dialog, 90, hint)?;
        let info = match backup {
            Some(path) => format!("已修复设置，原文件已备份到 {}", path.display()),
            None => format!(
                "启动时自动检查一次当前渠道更新，也可随时手动重新检查。\r\n{}",
                updates::FEED
            ),
        };
        label(dialog, 10, &info)?;
        self.buttons(dialog)
    }

    fn change_channel(&mut self, dialog: HWND, repair: bool) -> Result<()> {
        let old = self.preferences.channel;
        if self.worker.is_some() || (repair && !self.preferences.invalid) {
            dialogs::select(dialog, 11, usize::from(old == Channel::Beta));
            return Ok(());
        }
        let channel = if repair || dialogs::chosen(dialog, 11)? == 0 {
            Channel::Stable
        } else {
            Channel::Beta
        };
        if old == channel && !self.preferences.invalid {
            return Ok(());
        }
        let backup = match self.preferences.save(&directory()?, channel) {
            Ok(path) => path,
            Err(e) => {
                dialogs::select(dialog, 11, usize::from(old == Channel::Beta));
                log("更新设置保存失败");
                dialogs::alert(dialog, format!("无法保存更新设置，仍使用原渠道。{e}"));
                return Ok(());
            }
        };
        log("更新设置已保存");
        access(|app| app.update_notice.clear());
        self.available = None;
        self.verified = None;
        self.intro(dialog, backup.as_deref())
    }

    fn buttons(&self, dialog: HWND) -> Result<()> {
        let busy = self.worker.is_some();
        unsafe {
            for id in [11, 12, 13, 14] {
                let enabled = !busy
                    && (id != 14 || self.preferences.invalid)
                    && (id != 13 || self.available.is_some() || self.verified.is_some());
                let _ = EnableWindow(GetDlgItem(Some(dialog), id)?, enabled);
            }
        }
        label(
            dialog,
            13,
            if self.verified.is_some() {
                "启动安装向导"
            } else {
                "下载并校验"
            },
        )?;
        label(dialog, 2, if busy { "取消并关闭" } else { "关闭" })
    }
    fn start(&mut self, dialog: HWND, id: usize) -> Result<()> {
        if self.worker.is_some() {
            return Ok(());
        }
        if id == 13
            && let Some(package) = &self.verified
        {
            if dialogs::confirm(
                dialog,
                &format!(
                    "{}关闭当前程序并运行 {} 安装向导？个人数据目录会保留。",
                    warning(package.version())?,
                    package.version()
                ),
            ) {
                unsafe {
                    EndDialog(dialog, 1)?;
                }
            }
            return Ok(());
        }
        let release = self.available.take().filter(|_| id == 13);
        if id == 13 && release.is_none() {
            return Err("请先检查更新。".into());
        }
        self.verified = None;
        self.expected = release.as_ref().map_or(0, |r| r.size);
        self.received.store(0, Ordering::Relaxed);
        let cancel = self.cancel.clone();
        let received = self.received.clone();
        let channel = self.preferences.channel.key();
        log(if release.is_some() {
            "开始下载"
        } else {
            "开始检查"
        });
        label(
            dialog,
            10,
            if release.is_some() {
                "正在下载…"
            } else {
                "正在检查更新清单…"
            },
        )?;
        self.worker = Some(
            std::thread::Builder::new()
                .name("vtt-update".into())
                .spawn(move || {
                    let result = match release {
                        None => updates::online(channel, &cancel).map(Outcome::Checked),
                        Some(r) => Package::download(r, &cancel, &received).map(Outcome::Verified),
                    };
                    result.map_err(|e| e.to_string())
                })?,
        );
        self.buttons(dialog)
    }
    fn poll(&mut self, dialog: HWND) -> Result<()> {
        let Some(worker) = &self.worker else {
            return Ok(());
        };
        if !worker.is_finished() {
            let now = self.received.load(Ordering::Relaxed);
            if let Some(percent) = (now * 100).checked_div(self.expected) {
                label(
                    dialog,
                    10,
                    &format!("正在下载 {}%（{} / {} 字节）", percent, now, self.expected),
                )?;
            }
            return Ok(());
        }
        let result = self
            .worker
            .take()
            .unwrap()
            .join()
            .unwrap_or_else(|_| Err("更新任务异常退出。".into()));
        log(match &result {
            Ok(Outcome::Checked(_)) => "检查完成",
            Ok(Outcome::Verified(_)) => "校验完成",
            Err(_) => "检查或下载失败",
        });
        let text = match result {
            Ok(Outcome::Checked(None)) => {
                let channel = self.preferences.channel;
                access(|app| app.update_notice.record(channel, None));
                "当前渠道没有可用更新。".to_owned()
            }
            Ok(Outcome::Checked(Some(r))) => {
                let details = format!(
                    "{}可用版本 {}（{} 字节）\r\n{}\r\n{}",
                    warning(&r.version)?,
                    r.version,
                    r.size,
                    r.url,
                    r.digest
                );
                let channel = self.preferences.channel;
                access(|app| app.update_notice.record(channel, Some(&r)));
                self.available = Some(r);
                details
            }
            Ok(Outcome::Verified(p)) => {
                let text = format!(
                    "{} 安装包已通过大小、EXE 文件头和 SHA-256 校验。选择「启动安装向导」后会关闭本程序并运行安装程序。",
                    p.version()
                );
                self.verified = Some(p);
                text
            }
            Err(e) => e,
        };
        label(dialog, 10, &text)?;
        self.buttons(dialog)
    }
}

pub(super) unsafe extern "system" fn procedure(
    dialog: HWND,
    msg: u32,
    w: WPARAM,
    _: LPARAM,
) -> isize {
    unsafe {
        if msg == WM_CLOSE || (msg == WM_COMMAND && w.0 == 2) {
            let _ = EndDialog(dialog, 2);
            return 1;
        }
        let result = STATE.with(|cell| -> Result<bool> {
            let Ok(mut state) = cell.try_borrow_mut() else {
                return Ok(false);
            };
            match msg {
                WM_INITDIALOG => {
                    theme::install(dialog);
                    if SetTimer(Some(dialog), 1, 150, None) == 0 {
                        return Err("无法启动更新计时器。".into());
                    }
                    state.init(dialog)?;
                }
                WM_COMMAND if w.0 == (11 | ((CBN_SELCHANGE as usize) << 16)) => {
                    state.change_channel(dialog, false)?
                }
                WM_COMMAND if w.0 == 14 => state.change_channel(dialog, true)?,
                WM_COMMAND if matches!(w.0, 12 | 13) => state.start(dialog, w.0)?,
                WM_TIMER => state.poll(dialog)?,
                _ => return Ok(false),
            }
            Ok(true)
        });
        match result {
            Ok(handled) => handled as isize,
            Err(err) => {
                dialogs::alert(dialog, err);
                let _ = EndDialog(dialog, 2);
                1
            }
        }
    }
}

pub(super) fn open(owner: HWND) -> Result<()> {
    let status = unsafe {
        DialogBoxParamW(
            Some(HINSTANCE(GetModuleHandleW(None)?.0)),
            PCWSTR(107 as _),
            Some(owner),
            Some(procedure),
            LPARAM(0),
        )
    };
    let state = STATE.with(|cell| cell.take());
    state.cancel.store(true, Ordering::Relaxed);
    if status == -1 {
        return Err(Error::from_thread().into());
    }
    if status == 1 {
        let package = state.verified.ok_or("没有通过校验的更新包。")?;
        access(|app| app.update = Some(package)).ok_or("窗口不可用。")?;
    }
    Ok(())
}
