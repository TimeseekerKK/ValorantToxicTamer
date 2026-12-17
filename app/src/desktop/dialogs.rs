use super::*;
use vtt_core::{Change, WheelSettings};
use windows::{
    Win32::{System::Com::CoCreateGuid, UI::Input::KeyboardAndMouse::EnableWindow},
    core::HSTRING,
};

#[derive(Copy, Clone)]
pub(super) enum Editor {
    Message(Option<usize>),
    Categories,
    Settings,
    Wheel,
}
impl Editor {
    pub fn resource(self) -> PCWSTR {
        let id: usize = match self {
            Self::Message(_) => 101,
            Self::Categories => 102,
            Self::Settings => 103,
            Self::Wheel => 104,
        };
        PCWSTR(id as _)
    }
}

pub(super) fn alert(hwnd: HWND, err: impl ToString) {
    unsafe {
        MessageBoxW(
            Some(hwnd),
            &HSTRING::from(err.to_string()),
            w!("ValorantToxicTamer · Rust"),
            MB_ICONWARNING | MB_OK,
        );
    }
}
pub(super) fn confirm(hwnd: HWND, message: &str) -> bool {
    unsafe {
        MessageBoxW(
            Some(hwnd),
            &HSTRING::from(message),
            w!("确认操作"),
            MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2,
        ) == IDYES
    }
}
pub(super) fn ask_mcp(owner: HWND, text: &str) -> bool {
    let Ok(module) = (unsafe { GetModuleHandleW(None) }) else {
        return false;
    };
    let message = HSTRING::from(text);
    let start = Instant::now();
    unsafe {
        DialogBoxParamW(
            Some(HINSTANCE(module.0)),
            PCWSTR(106 as _),
            Some(owner),
            Some(confirm_proc),
            LPARAM(message.as_ptr() as isize),
        ) == 1
            && start.elapsed() < std::time::Duration::from_secs(30)
    }
}
unsafe extern "system" fn confirm_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> isize {
    unsafe {
        match msg {
            WM_INITDIALOG => {
                theme::install(hwnd);
                if SetDlgItemTextW(hwnd, 10, PCWSTR(l.0 as _)).is_err()
                    || SetTimer(Some(hwnd), 1, 30_000, None) == 0
                {
                    let _ = EndDialog(hwnd, 2);
                } else if let Ok(no) = GetDlgItem(Some(hwnd), 2) {
                    let _ = SetFocus(Some(no));
                }
                return 0;
            }
            WM_COMMAND if w.0 == 1 || w.0 == 2 => {
                let _ = EndDialog(hwnd, w.0 as isize);
            }
            WM_CLOSE | WM_TIMER => {
                let _ = EndDialog(hwnd, 2);
            }
            _ => return 0,
        }
        1
    }
}

pub(super) fn open_mcp(owner: HWND) -> Result<()> {
    let module = unsafe { GetModuleHandleW(None)? };
    let res = unsafe {
        DialogBoxParamW(
            Some(HINSTANCE(module.0)),
            PCWSTR(105 as _),
            Some(owner),
            Some(mcp_proc),
            LPARAM(owner.0 as isize),
        )
    };
    if res == -1 {
        return Err(Error::from_thread().into());
    }
    Ok(())
}

pub(super) fn open(hwnd: HWND, kind: Editor) -> Result<()> {
    access(|app| app.editor = Some(kind));
    let result = unsafe {
        DialogBoxParamW(
            Some(HINSTANCE(GetModuleHandleW(None)?.0)),
            kind.resource(),
            Some(hwnd),
            Some(proc),
            LPARAM(0),
        )
    };
    access(|app| app.editor = None);
    if result == -1 {
        return Err(Error::from_thread().into());
    }
    Ok(())
}

pub(super) fn select(hwnd: HWND, id: i32, index: usize) {
    unsafe {
        SendDlgItemMessageW(hwnd, id, CB_SETCURSEL, WPARAM(index), LPARAM(0));
    }
}
pub(super) fn combo(
    hwnd: HWND,
    id: i32,
    values: impl IntoIterator<Item = String>,
    index: usize,
) -> Result<()> {
    for item in values {
        let s = HSTRING::from(item);
        if unsafe {
            SendDlgItemMessageW(
                hwnd,
                id,
                CB_ADDSTRING,
                WPARAM(0),
                LPARAM(s.as_ptr() as isize),
            )
        }
        .0 < 0
        {
            return Err("无法填充选项".into());
        }
    }
    select(hwnd, id, index);
    Ok(())
}
pub(super) fn chosen(hwnd: HWND, id: i32) -> Result<usize> {
    let result = unsafe { SendDlgItemMessageW(hwnd, id, CB_GETCURSEL, WPARAM(0), LPARAM(0)) };
    Ok(usize::try_from(result.0).map_err(|_| "请选择有效选项")?)
}
fn text(hwnd: HWND) -> Result<String> {
    let edit = unsafe { GetDlgItem(Some(hwnd), 10)? };
    let mut buffer = vec![0; unsafe { GetWindowTextLengthW(edit) } as usize + 1];
    let count = unsafe { GetWindowTextW(edit, &mut buffer) };
    Ok(String::from_utf16(&buffer[..count as usize])?)
}
fn check(hwnd: HWND, id: i32, value: bool) {
    unsafe {
        SendDlgItemMessageW(hwnd, id, BM_SETCHECK, WPARAM(value as usize), LPARAM(0));
    }
}
pub(super) fn checked(hwnd: HWND, id: i32) -> bool {
    unsafe { SendDlgItemMessageW(hwnd, id, BM_GETCHECK, WPARAM(0), LPARAM(0)).0 == 1 }
}

fn category_status(hwnd: HWND, session: &Session) -> Result<()> {
    let id = &session
        .library()
        .categories
        .get(chosen(hwnd, 11)?)
        .ok_or("类别不存在")?
        .id;
    let editable = id != vtt_core::UNCATEGORIZED;
    let count = session.count(id);
    let hint = if editable {
        format!("共 {count} 条消息。删除类别后，消息会移入「未分类」。")
    } else {
        format!("共 {count} 条消息。「未分类」是内置类别，无法重命名或删除。")
    };
    unsafe {
        for button in [3, 4] {
            let _ = EnableWindow(GetDlgItem(Some(hwnd), button)?, editable);
        }
        SetDlgItemTextW(hwnd, 18, &HSTRING::from(hint))?;
    }
    Ok(())
}

fn init(hwnd: HWND, editor: Editor, app: &Desktop) -> Result<()> {
    theme::install(hwnd);
    let local = app.local.as_ref().ok_or("未打开可编辑的消息库")?;
    let lib = app.view.session.library();
    let names = || lib.categories.iter().map(|c| c.name.clone());
    let selected = || {
        lib.categories
            .iter()
            .position(|c| c.id == app.view.filter)
            .or_else(|| {
                lib.categories
                    .iter()
                    .position(|c| c.id == vtt_core::UNCATEGORIZED)
            })
            .unwrap_or(0)
    };
    unsafe {
        match editor {
            Editor::Message(row) => {
                let index;
                if let Some(row) = row {
                    let item = lib.messages.get(row).ok_or("消息不存在")?;
                    index = lib
                        .categories
                        .iter()
                        .position(|c| c.id == item.category)
                        .ok_or("类别不存在")?;
                    SetDlgItemTextW(hwnd, 10, &HSTRING::from(&item.text))?;
                } else {
                    index = selected();
                    SetWindowTextW(hwnd, w!("新增消息"))?;
                    let _ = ShowWindow(GetDlgItem(Some(hwnd), 3)?, SW_HIDE);
                }
                combo(hwnd, 11, names(), index)?;
            }
            Editor::Categories => {
                combo(hwnd, 11, names(), selected())?;
                category_status(hwnd, &app.view.session)?;
            }
            Editor::Settings => {
                let cfg = &local.config;
                let keys = || (1..=11).map(|i| format!("F{i}"));
                for (id, key) in [(11, &cfg.team_hotkey), (12, &cfg.all_hotkey)] {
                    combo(
                        hwnd,
                        id,
                        keys(),
                        keys().position(|k| &k == key).ok_or("快捷键无效")?,
                    )?;
                }
                combo(
                    hwnd,
                    13,
                    (9..=16).map(|i| i.to_string()),
                    (cfg.font_size - 9) as usize,
                )?;
                SetDlgItemTextW(hwnd, 10, &HSTRING::from(cfg.cooldown.to_string()))?;
                SetDlgItemTextW(hwnd, 19, &HSTRING::from(local.dir.as_os_str()))?;
                check(hwnd, 14, cfg.start_hidden);
                check(hwnd, 16, cfg.autostart);
                check(hwnd, 15, local.hotkeys.enabled());
            }
            Editor::Wheel => {
                check(hwnd, 14, local.wheel.enabled);
                for slot in 0..6 {
                    let index = local
                        .wheel
                        .categories
                        .get(slot)
                        .and_then(|id| lib.categories.iter().position(|c| &c.id == id))
                        .map_or(0, |i| i + 1);
                    combo(
                        hwnd,
                        21 + slot as i32,
                        std::iter::once("（空）".into()).chain(names()),
                        index,
                    )?;
                }
            }
        }
    }
    Ok(())
}

fn apply(hwnd: HWND, owner: HWND, app: &mut Desktop, editor: Editor, action: usize) -> Result<()> {
    let lib = app.view.session.library();
    let category = |i: usize| {
        lib.categories
            .get(i)
            .map(|c| c.id.clone())
            .ok_or("类别不存在")
    };
    match editor {
        Editor::Message(row) => {
            let change = match (row, action) {
                (Some(row), 3) => Change::Delete(vec![row]),
                (Some(row), 1) => Change::Replace(
                    row,
                    Message {
                        text: text(hwnd)?,
                        category: category(chosen(hwnd, 11)?)?,
                    },
                ),
                (None, 1) => Change::Append(category(chosen(hwnd, 11)?)?, vec![text(hwnd)?]),
                _ => return Err("未知消息操作".into()),
            };
            app.change(change)
        }
        Editor::Categories => {
            let change = match action {
                1 => Change::Create(Category {
                    id: format!("{:032x}", unsafe { CoCreateGuid()? }.to_u128()),
                    name: text(hwnd)?,
                }),
                4 => Change::Rename(category(chosen(hwnd, 11)?)?, text(hwnd)?),
                3 => Change::Remove(category(chosen(hwnd, 11)?)?),
                _ => return Err("未知类别操作".into()),
            };
            app.change(change)
        }
        Editor::Settings => {
            let mut cfg = app.local.as_ref().ok_or("只读模式")?.config.clone();
            cfg.team_hotkey = format!("F{}", chosen(hwnd, 11)? + 1);
            cfg.all_hotkey = format!("F{}", chosen(hwnd, 12)? + 1);
            cfg.cooldown = text(hwnd)?
                .trim()
                .parse()
                .map_err(|_| "冷却时间应为 0.2 至 2 之间的数字")?;
            cfg.font_size = (chosen(hwnd, 13)? + 9) as u8;
            cfg.start_hidden = checked(hwnd, 14);
            cfg.autostart = checked(hwnd, 16);
            cfg.validate()?;
            app.configure(owner, cfg, checked(hwnd, 15))
        }
        Editor::Wheel => {
            let mut categories = Vec::new();
            for id in 21..=26 {
                let index = chosen(hwnd, id)?;
                if index != 0 {
                    categories.push(category(index - 1)?)
                }
            }
            app.set_presets(
                owner,
                WheelSettings {
                    categories,
                    enabled: checked(hwnd, 14),
                },
            )
        }
    }
}

pub(super) fn mcp_title(owner: HWND, app: &Desktop) -> Result<()> {
    let title = match &app.mcp {
        None => w!("ValorantToxicTamer · Rust 本地消息库"),
        Some(s) if s.grants[2..].iter().any(|&v| v) => {
            w!("ValorantToxicTamer · Rust 本地消息库 · MCP 已启用扩展权限")
        }
        Some(_) => w!("ValorantToxicTamer · Rust 本地消息库 · MCP 只读"),
    };
    unsafe {
        SetWindowTextW(owner, title)?;
    }
    Ok(())
}

pub(super) const REFRESH_HISTORY: u32 = WM_APP + 45;

pub(super) fn update_mcp(
    dialog: HWND,
    owner: HWND,
    action: usize,
    app: &mut Desktop,
) -> Result<()> {
    use crate::mcp::Service;
    use crate::mcp::catalog;
    let dir = app
        .local
        .as_ref()
        .ok_or("只读预览不提供 MCP 服务")?
        .dir
        .clone();
    if action == 25 {
        let service = app.mcp.as_mut().ok_or("请先启用服务。")?;
        service.rotate(owner, &dir).map_err(|e| {
            app.journal.mcp("MCP", "密钥重置失败");
            format!("重置失败，原密钥仍有效。{e}")
        })?;
        app.cancel_pending(owner);
        app.journal.mcp("MCP", "密钥已重置，请更新客户端配置");
    }
    let mut saved = app.mcp.is_none() && Service::has_saved(&dir)?;
    if action == 21 {
        if app.mcp.is_some() || saved {
            // Only report revocation once a restart cannot revive the same token.
            Service::forget(&dir)
                .map_err(|e| format!("清除已保存的 MCP 配置失败，停用未生效。{e}"))?;
            app.cancel_pending(owner);
            app.mcp = None;
            app.journal.mcp("MCP", "已停用，旧密钥失效");
            saved = false;
        } else {
            let grants = std::array::from_fn(|i| checked(dialog, 30 + i as i32));
            if !grants.contains(&true) {
                return Err("请至少选择一项权限。".into());
            }
            let mut service = Service::start(owner, grants)?;
            if checked(dialog, 24) {
                service.remember(&dir)?;
            }
            app.mcp = Some(service);
            app.journal.mcp("MCP", "已启用");
        }
    }
    let stale = saved && app.mcp.is_none();
    if matches!(action, 0 | 21 | 25) {
        mcp_title(owner, app)?;
        check(dialog, 24, app.mcp.as_ref().is_some_and(|s| s.remembered));
        unsafe {
            let _ = EnableWindow(GetDlgItem(Some(dialog), 24)?, app.mcp.is_none() && !stale);
            for id in [22, 23, 25] {
                let _ = EnableWindow(GetDlgItem(Some(dialog), id)?, app.mcp.is_some());
            }
        }
        let grants = app.mcp.as_ref().map_or(catalog::DEFAULT, |s| s.grants);
        for (i, value) in grants.into_iter().enumerate() {
            let id = 30 + i as i32;
            check(dialog, id, value);
            unsafe {
                let _ = EnableWindow(GetDlgItem(Some(dialog), id)?, app.mcp.is_none() && !stale);
            }
        }
    }
    let button = match &app.mcp {
        Some(_) => w!("停用服务"),
        None if stale => w!("清除配置"),
        None => w!("启用服务"),
    };
    let config = matches!(action, 22 | 23);
    let (text, hint) = if config {
        (
            app.mcp
                .as_ref()
                .ok_or("请先启用服务。")?
                .config(action == 23)?,
            w!("配置含密钥，请勿分享。按 Ctrl+C 复制。"),
        )
    } else if stale {
        (
            app.journal.history(),
            w!("恢复失败，服务未启用。清除配置后可生成新密钥。"),
        )
    } else {
        (
            app.journal.history(),
            w!("本次运行最近 100 条。诊断日志也会记录操作名和结果。"),
        )
    };
    app.history_window = (!config).then_some(dialog);
    unsafe {
        SetDlgItemTextW(dialog, 21, button)?;
        SetDlgItemTextW(dialog, 10, &HSTRING::from(text))?;
        SetDlgItemTextW(dialog, 90, hint)?;
        if config {
            let _ = SetFocus(Some(GetDlgItem(Some(dialog), 10)?));
            SendDlgItemMessageW(dialog, 10, 0xb1, WPARAM(0), LPARAM(-1)); // EM_SETSEL
        }
    }
    Ok(())
}

pub(super) unsafe extern "system" fn mcp_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> isize {
    unsafe {
        let (owner, action) = match msg {
            WM_INITDIALOG => {
                theme::install(hwnd);
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, l.0);
                (HWND(l.0 as _), 0)
            }
            REFRESH_HISTORY => {
                if let Some(history) =
                    access(|app| (app.history_window == Some(hwnd)).then(|| app.journal.history()))
                        .flatten()
                {
                    let _ = SetDlgItemTextW(hwnd, 10, &HSTRING::from(history));
                }
                return 1;
            }
            WM_DESTROY => {
                access(|app| app.history_window = None);
                return 0;
            }
            WM_COMMAND if matches!(w.0, 21..=23 | 25 | 26) => {
                if w.0 == 25
                    && !confirm(
                        hwnd,
                        "重置 MCP 密钥？旧客户端将立即断开，待发送请求和撤销记录将清除。权限和重启恢复设置将保留。请重新复制配置。",
                    )
                {
                    return 1;
                }
                (HWND(GetWindowLongPtrW(hwnd, GWLP_USERDATA) as _), w.0)
            }
            WM_CLOSE | WM_COMMAND if msg == WM_CLOSE || w.0 == 2 => {
                let _ = EndDialog(hwnd, 0);
                return 1;
            }
            _ => return 0,
        };
        if let Some(Err(e)) = access(|app| update_mcp(hwnd, owner, action, app)) {
            alert(hwnd, e)
        }
        1
    }
}

fn open_folder(hwnd: HWND, logs: bool) -> Result<()> {
    use windows::Win32::UI::Shell::ShellExecuteW;
    let dir = access(|app| -> Result<_> {
        if logs {
            return Ok(app.journal.folder()?);
        }
        Ok(app.local.as_ref().ok_or("未打开本地消息库")?.dir.clone())
    })
    .ok_or("窗口不可用")??;
    if !dir.is_dir() {
        return Err("本地数据目录不存在。".into());
    }
    let result = unsafe {
        ShellExecuteW(
            Some(hwnd),
            w!("open"),
            &HSTRING::from(dir.as_os_str()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if result.0 as isize <= 32 {
        return Err("无法打开文件夹。".into());
    }
    Ok(())
}

pub(super) unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, _: LPARAM) -> isize {
    let Some(editor) = access(|app| app.editor).flatten() else {
        return 0;
    };
    unsafe {
        match msg {
            WM_INITDIALOG => {
                if let Some(Err(err)) = access(|app| init(hwnd, editor, app)) {
                    alert(hwnd, err);
                    let _ = EndDialog(hwnd, 0);
                }
            }
            WM_CLOSE => {
                let _ = EndDialog(hwnd, 0);
            }
            WM_COMMAND if w.0 == 2 => {
                let _ = EndDialog(hwnd, 0);
            }
            WM_COMMAND
                if matches!(editor, Editor::Categories)
                    && w.0 == (11 | ((CBN_SELCHANGE as usize) << 16)) =>
            {
                if let Some(Err(err)) = access(|app| category_status(hwnd, &app.view.session)) {
                    alert(hwnd, err);
                }
            }
            WM_COMMAND if matches!(w.0, 20 | 22) && matches!(editor, Editor::Settings) => {
                if w.0 == 22 && access(|app| app.journal.failed) == Some(true) {
                    alert(
                        hwnd,
                        "最近一次写入诊断日志失败。请检查 rust-logs 目录和磁盘空间。",
                    );
                    return 1;
                }
                if let Err(err) = open_folder(hwnd, w.0 == 22) {
                    alert(hwnd, err);
                }
            }
            WM_COMMAND if w.0 == 21 && matches!(editor, Editor::Settings) => {
                if let Ok(path) = GetDlgItem(Some(hwnd), 19) {
                    let _ = SetFocus(Some(path));
                    SendMessageW(path, 0xb1, Some(WPARAM(0)), Some(LPARAM(-1))); // EM_SETSEL
                    SendMessageW(path, WM_COPY, None, None);
                }
            }
            WM_COMMAND if w.0 == 17 && matches!(editor, Editor::Settings) => {
                let Ok(owner) = GetParent(hwnd) else { return 0 };
                let Ok(module) = GetModuleHandleW(None) else {
                    return 0;
                };
                if DialogBoxParamW(
                    Some(HINSTANCE(module.0)),
                    PCWSTR(105 as _),
                    Some(hwnd),
                    Some(mcp_proc),
                    LPARAM(owner.0 as isize),
                ) == -1
                {
                    alert(hwnd, Error::from_thread());
                }
            }
            WM_COMMAND if matches!(w.0, 1 | 3 | 4) => {
                if w.0 == 3 {
                    let accepted = match editor {
                        Editor::Categories => confirm(hwnd, "删除该类别并将其中的消息移入未分类？"),
                        Editor::Message(Some(row)) => management::confirm_delete(hwnd, &[row]),
                        _ => false,
                    };
                    if !accepted {
                        return 1;
                    }
                }
                let Ok(owner) = GetParent(hwnd) else { return 0 };
                match access(|app| apply(hwnd, owner, app, editor, w.0)) {
                    Some(Ok(())) => {
                        let _ = EndDialog(hwnd, 1);
                    }
                    Some(Err(err)) => alert(hwnd, err),
                    None => return 0,
                }
            }
            _ => return 0,
        }
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vtt_core::UNCATEGORIZED;

    #[test]
    #[ignore = "requires the delivered EXE and original Qt client"]
    fn mcp_interop() -> Result<()> {
        use std::{process::Command, time::Duration};
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let dir = tempfile::tempdir()?;
        let (view, local) = Local::open(dir.path().into())?;
        let logs = dir.path().join("logs");
        let owner = create_with_log(
            view,
            Some(local),
            diagnostics::Journal::open(logs.clone()),
            false,
        )?;
        let dialog = unsafe {
            CreateDialogParamW(
                Some(HINSTANCE(GetModuleHandleW(None)?.0)),
                PCWSTR(105 as _),
                Some(owner),
                Some(mcp_proc),
                LPARAM(owner.0 as isize),
            )?
        };
        let (mut previous, mut token) = access(|app| -> Result<(String, String)> {
            app.change(Change::Append(
                UNCATEGORIZED.into(),
                vec!["A 点".into(), "中路🙂".into(), "B 点".into()],
            ))?;
            app.view.session.advance();
            update_mcp(dialog, owner, 0, app)?;
            assert!(!checked(dialog, 24));
            check(dialog, 24, true);
            update_mcp(dialog, owner, 21, app)?;
            assert!(crate::mcp::Service::has_saved(dir.path())?);
            assert!(!text(dialog)?.contains("VTT_MCP_TOKEN"));
            update_mcp(dialog, owner, 22, app)?;
            let initial = text(dialog)?;
            app.mcp = None;
            app.mcp = crate::mcp::Service::restore(owner, dir.path())?;
            update_mcp(dialog, owner, 0, app)?;
            update_mcp(dialog, owner, 22, app)?;
            assert!(checked(dialog, 24) && text(dialog)? == initial);
            let config: serde_json::Value = serde_json::from_str(&text(dialog)?)?;
            let secret = config["mcpServers"]["valorant_toxic_tamer"]["env"]["VTT_MCP_TOKEN"]
                .as_str()
                .unwrap()
                .to_owned();
            update_mcp(dialog, owner, 23, app)?;
            assert!(text(dialog)?.contains(&secret));
            update_mcp(dialog, owner, 25, app)?;
            assert!(checked(dialog, 24) && text(dialog)?.contains("已重置"));
            assert!(!text(dialog)?.contains(&secret));
            update_mcp(dialog, owner, 22, app)?;
            let config: serde_json::Value = serde_json::from_str(&text(dialog)?)?;
            let fresh = config["mcpServers"]["valorant_toxic_tamer"]["env"]["VTT_MCP_TOKEN"]
                .as_str()
                .unwrap()
                .to_owned();
            assert!(fresh != secret);
            update_mcp(dialog, owner, 26, app)?;
            Ok((secret, fresh))
        })
        .unwrap()?;
        for writable in [false, true] {
            let mut confirmations = Vec::new();
            let mut child = Command::new(root.join(".venv/Scripts/python.exe"))
                .current_dir(root)
                .args([
                    "-B",
                    "-X",
                    "utf8",
                    "-c",
                    include_str!("../../tests/mcp_check.py"),
                ])
                .arg(root.join("dist/rust-preview/vtt-preview.exe"))
                .env("VTT_MCP_TOKEN", &token)
                .env("REVOKED_TOKEN", &previous)
                .arg(if writable { "write" } else { "read" })
                .spawn()?;
            let start = Instant::now();
            let status = loop {
                if let Some(status) = child.try_wait()? {
                    break status;
                }
                if start.elapsed() > Duration::from_secs(35) {
                    child.kill()?;
                    child.wait()?;
                    return Err("MCP test timeout".into());
                }
                unsafe {
                    let mut msg = MSG::default();
                    while PeekMessageW(
                        &mut msg,
                        Some(owner),
                        crate::mcp::REQUEST,
                        crate::mcp::REQUEST,
                        PM_REMOVE,
                    )
                    .as_bool()
                    {
                        if writable {
                            // Simulated decisions only for the isolated test library.
                            commands::dispatch(owner, |_, prompt| {
                                confirmations.push(prompt.to_owned());
                                confirmations.len() != 1 && !prompt.contains("单次发送")
                            });
                        } else {
                            DispatchMessageW(&msg);
                        }
                    }
                }
                std::thread::sleep(Duration::from_millis(2));
            };
            assert!(status.success());
            unsafe {
                let mut msg = MSG::default();
                while PeekMessageW(
                    &mut msg,
                    Some(dialog),
                    REFRESH_HISTORY,
                    REFRESH_HISTORY,
                    PM_REMOVE,
                )
                .as_bool()
                {
                    DispatchMessageW(&msg);
                }
            }
            let history = text(dialog)?;
            let log = fs::read_to_string(logs.join("diagnostics.log"))?;
            for content in [&history, &log] {
                assert!(content.contains("preview_messages") && content.contains("未完成"));
                for sensitive in [
                    &token[..],
                    &previous,
                    "中路",
                    "VTT_MCP_TOKEN",
                    "unexpected",
                    "A 点",
                ] {
                    assert!(!content.contains(sensitive));
                }
            }
            if writable {
                assert_eq!(confirmations.len(), 6);
                assert!(confirmations[0].contains("删除"));
                assert!(confirmations[1].contains("删除"));
                assert!(confirmations[2].contains("覆盖"));
                assert!(confirmations[3].contains("修改发送设置"));
                assert!(confirmations[4].contains("轮盘"));
                assert!(confirmations[5].contains("覆盖"));
                commands::check_local_guards(owner)?;
            }
            previous = token;
            token = access(|app| -> Result<String> {
                if !writable {
                    assert_eq!(app.view.session.preview(1), [1]);
                }
                update_mcp(dialog, owner, 21, app)?;
                assert!(app.mcp.is_none() && !text(dialog)?.contains(&previous));
                assert!(!checked(dialog, 24) && !crate::mcp::Service::has_saved(dir.path())?);
                if writable {
                    return Ok(String::new());
                }
                for id in 30..40 {
                    check(dialog, id, true);
                }
                update_mcp(dialog, owner, 21, app)?;
                update_mcp(dialog, owner, 22, app)?;
                let config: serde_json::Value = serde_json::from_str(&text(dialog)?)?;
                assert!(!text(dialog)?.contains(&previous));
                update_mcp(dialog, owner, 26, app)?;
                Ok(
                    config["mcpServers"]["valorant_toxic_tamer"]["env"]["VTT_MCP_TOKEN"]
                        .as_str()
                        .unwrap()
                        .into(),
                )
            })
            .unwrap()?;
        }
        unsafe {
            DestroyWindow(dialog)?;
            DestroyWindow(owner)?;
        }
        DESKTOP.with(|state| state.borrow_mut().take());
        let (view, local) = Local::open(dir.path().into())?;
        assert_eq!(view.session.library().messages.len(), 3);
        assert_eq!(local.config.cooldown, 0.7);
        assert!(!local.hotkeys.enabled());
        Ok(())
    }

    // Instantiate the actual compiled dialog resources without showing a window.
    fn exercise(owner: HWND, kind: Editor, fill: impl FnOnce(HWND)) -> Result<()> {
        unsafe {
            let dialog = CreateDialogParamW(
                Some(HINSTANCE(GetModuleHandleW(None)?.0)),
                kind.resource(),
                Some(owner),
                None,
                LPARAM(0),
            )?;
            let result = (|| {
                access(|app| init(dialog, kind, app)).unwrap()?;
                fill(dialog);
                access(|app| apply(dialog, owner, app, kind, 1)).unwrap()
            })();
            DestroyWindow(dialog)?;
            result
        }
    }

    #[test]
    fn edit_search_settings_and_reopen() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let (view, local) = Local::open(dir.path().into())?;
        let owner = create(view, Some(local))?;
        let legacy = tempfile::tempdir()?;
        fs::write(legacy.path().join("messages.json"), "[]")?;
        let plan = vtt_storage::migration::Transfer::prepare(legacy.path(), dir.path())?;
        access(|app| app.import_legacy(plan)).unwrap()?;
        assert!(dir.path().join("messages.json").exists());
        assert!(vtt_storage::Store::open(&dir.path().join("messages.json")).is_err());
        assert_eq!(fs::read(legacy.path().join("messages.json"))?, b"[]");
        exercise(owner, Editor::Categories, |d| unsafe {
            SetDlgItemTextW(d, 10, w!("报点")).unwrap()
        })?;
        exercise(owner, Editor::Message(None), |d| unsafe {
            SetDlgItemTextW(d, 10, w!("A 点")).unwrap();
            select(d, 11, 1);
        })?;
        exercise(owner, Editor::Message(None), |d| unsafe {
            SetDlgItemTextW(d, 10, w!("B 点")).unwrap()
        })?;
        access(|app| {
            app.view.search("B".into());
            assert_eq!(app.view.row_at(202., ROW_Y + 1.), Some(1));
        });
        exercise(owner, Editor::Message(Some(1)), |d| unsafe {
            assert_eq!(text(d).unwrap(), "B 点");
            SetDlgItemTextW(d, 10, w!("中路🙂")).unwrap();
            select(d, 11, 1);
        })?;
        assert_eq!(access(|app| app.view.rows.len()), Some(0));
        exercise(owner, Editor::Settings, |d| unsafe {
            assert!(!checked(d, 15));
            select(d, 11, 5);
            select(d, 12, 6);
            select(d, 13, 5);
            SetDlgItemTextW(d, 10, w!("0.6")).unwrap();
            check(d, 14, true);
        })?;
        assert!(exercise(owner, Editor::Settings, |d| select(d, 11, 6)).is_err());
        exercise(owner, Editor::Wheel, |d| {
            check(d, 14, true);
            select(d, 21, 2);
            select(d, 22, 1);
        })?;
        assert!(exercise(owner, Editor::Wheel, |d| select(d, 22, 2)).is_err());
        unsafe {
            DestroyWindow(owner)?;
        }
        DESKTOP.with(|state| state.borrow_mut().take());
        let (view, local) = Local::open(dir.path().into())?;
        let lib = view.session.library();
        assert_eq!(lib.messages.len(), 2);
        assert_eq!(lib.messages[1].text, "中路🙂");
        assert_eq!(lib.messages[1].category, lib.categories[1].id);
        assert_eq!(local.config.team_hotkey, "F6");
        assert_eq!(local.config.all_hotkey, "F7");
        assert_eq!(local.config.cooldown, 0.6);
        assert!(local.config.start_hidden);
        assert_eq!(view.font_size, 14);
        assert_eq!(
            local.wheel.categories,
            [lib.categories[1].id.clone(), UNCATEGORIZED.into()]
        );
        assert!(local.wheel.enabled && !local.hotkeys.enabled());
        Ok(())
    }
}
