//! Shell callbacks can arrive while a modal dialog has its own message loop.
use super::*;
use windows::core::HSTRING;

const SEARCH_MESSAGES: usize = 10;
const CONFIGURE: usize = 11;
const PRESETS_MENU: usize = 12;
const STATUS: usize = 13;
const PAUSE: usize = 14;
const ALL_MESSAGES: usize = 15;

fn tip(view: &View) -> &'static str {
    match (view.local, view.enabled, view.paused) {
        (false, _, _) => "ValorantToxicTamer · 只读预览",
        (_, false, _) => "ValorantToxicTamer · 发送未启用",
        (_, _, true) => "ValorantToxicTamer · 发送已暂停",
        _ => "ValorantToxicTamer · 发送已启用",
    }
}

pub(super) fn sync() {
    access(|app| {
        if let Some(tray) = &mut app.tray {
            tray.set_tip(tip(&app.view));
        }
    });
}

pub(super) fn restore(hwnd: HWND) -> bool {
    // The old registration uses the same (HWND, uID). Drop it before NIM_ADD.
    let Some((old, icon)) = access(|app| (app.tray.take(), app.icon)) else {
        return false;
    };
    drop(old);
    let Some(tray) = Tray::register(hwnd, icon) else {
        return false;
    };
    access(|app| app.tray = Some(tray));
    sync();
    true
}

pub(super) fn reveal(hwnd: HWND) {
    if access(|app| app.modal) == Some(false) {
        show(hwnd);
    } else {
        unsafe {
            let _ = SetForegroundWindow(GetLastActivePopup(hwnd));
        }
    }
}

struct Menu(HMENU);

impl Drop for Menu {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyMenu(self.0);
        }
    }
}

impl Menu {
    fn new(app: &Desktop) -> windows::core::Result<Self> {
        let menu = Self(unsafe { CreatePopupMenu()? });
        let add = |id, text: &str, enabled: bool| unsafe {
            let flags = if enabled {
                MF_STRING
            } else {
                MF_STRING | MF_GRAYED
            };
            AppendMenuW(menu.0, flags, id, &HSTRING::from(text))
        };
        let divider = || unsafe { AppendMenuW(menu.0, MF_SEPARATOR, 0, PCWSTR::null()) };
        let idle = !app.sender.busy();
        add(OPEN, "显示主窗口", true)?;
        add(SEARCH_MESSAGES, "搜索消息", true)?;
        if app.view.local {
            add(CONFIGURE, "设置…", idle)?;
            add(PRESETS_MENU, "轮盘预设…", idle)?;
        }
        add(STATUS, "运行状态…", true)?;
        divider()?;
        if app.view.enabled {
            add(
                PAUSE,
                if app.sender.paused() {
                    "继续发送"
                } else {
                    "暂停发送"
                },
                idle,
            )?;
        }
        add(
            ALL_MESSAGES,
            "切回全部消息",
            idle && !app.view.session.selected().is_empty(),
        )?;
        divider()?;
        add(EXIT, "退出程序", true)?;
        Ok(menu)
    }

    fn pick(&self, hwnd: HWND) -> windows::core::Result<usize> {
        unsafe {
            let mut point = POINT::default();
            GetCursorPos(&mut point)?;
            let _ = SetForegroundWindow(hwnd);
            let picked = TrackPopupMenu(
                self.0,
                TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
                point.x,
                point.y,
                None,
                hwnd,
                None,
            );
            let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
            Ok(picked.0 as usize)
        }
    }
}

fn summary(app: &Desktop) -> String {
    let view = &app.view;
    let lib = view.session.library();
    let mode = if !view.local {
        "只读预览"
    } else if !view.enabled {
        "发送未启用"
    } else if app.sender.busy() {
        "正在输入"
    } else if app.sender.paused() {
        "发送已暂停"
    } else {
        "发送已启用"
    };
    let wheel = match &app.local {
        None => "仅主窗口试用",
        Some(local) if !local.wheel.enabled => "已关闭",
        Some(_) if app.listener.is_some() => "主窗口和游戏前台",
        Some(_) => "仅主窗口",
    };
    let mut lines = vec![
        format!("v{}  ·  {mode}", crate::updates::CURRENT),
        format!(
            "消息库共 {} 条，{} 个自建类别",
            lib.messages.len(),
            lib.categories.len().saturating_sub(1)
        ),
        format!("当前范围    {}", view.mode_label()),
        format!("下一条    {}", view.progress_label()),
        format!("浮动轮盘    {wheel}"),
    ];
    if let Some(local) = &app.local {
        let state = if local.hotkeys.enabled() {
            "已注册"
        } else {
            "未注册"
        };
        lines.push(format!(
            "快捷键（{state}）    队伍 {}  /  全体 {}",
            local.config.team_hotkey, local.config.all_hotkey
        ));
        lines.push(format!("发送冷却    {} 秒", local.config.cooldown));
        lines.push(format!(
            "MCP 服务    {}",
            if app.mcp.is_some() {
                "已启用"
            } else {
                "已关闭"
            }
        ));
    }
    lines.join("\r\n")
}

fn dispatch(hwnd: HWND, id: usize) {
    match id {
        OPEN => reveal(hwnd),
        SEARCH_MESSAGES => {
            if access(|app| app.use_webui) == Some(true) {
                show_ui(hwnd, true);
            } else {
                show(hwnd);
                let _ = keyboard::find(hwnd);
            }
        }
        CONFIGURE | PRESETS_MENU => {
            if access(|app| app.use_webui) == Some(true) {
                let panel = if id == CONFIGURE { "settings" } else { "wheel" };
                show_ui_panel(hwnd, Some(panel));
            } else {
                show(hwnd);
                let editor = if id == CONFIGURE {
                    Editor::Settings
                } else {
                    Editor::Wheel
                };
                management::run(hwnd, management::Action::Editor(editor));
            }
        }
        STATUS => {
            if let Some(text) = access(|app| {
                app.modal = true;
                summary(app)
            }) {
                unsafe {
                    MessageBoxW(
                        Some(hwnd),
                        &HSTRING::from(text),
                        w!("运行状态"),
                        MB_OK | MB_ICONINFORMATION,
                    );
                }
                access(|app| app.modal = false);
            }
        }
        PAUSE | ALL_MESSAGES => {
            access(|app| {
                if id == PAUSE {
                    app.toggle_pause()
                } else {
                    app.use_all()
                }
            });
        }
        EXIT => unsafe {
            SendMessageW(hwnd, WM_COMMAND, Some(WPARAM(EXIT)), None);
        },
        _ => (),
    }
}

pub(super) fn popup(hwnd: HWND) {
    if access(|app| app.modal) != Some(false) {
        reveal(hwnd);
        return;
    }
    overlay::finish(hwnd, false);
    let result = access(|app| {
        app.cancel_pending(hwnd);
        app.modal = true;
        Menu::new(app)
    });
    let Some(menu) = result else { return };
    let picked = menu.and_then(|menu| menu.pick(hwnd));
    access(|app| app.modal = false);
    match picked {
        Ok(EXIT) => return dispatch(hwnd, EXIT),
        Ok(id) => dispatch(hwnd, id),
        Err(e) => dialogs::alert(hwnd, e),
    }
    refresh(hwnd);
}

#[cfg(test)]
mod tests {
    use super::*;
    use vtt_core::{Change, UNCATEGORIZED, WheelSettings};

    fn label(menu: &Menu, id: usize) -> String {
        let mut text = [0; 48];
        let len = unsafe { GetMenuStringW(menu.0, id as u32, Some(&mut text), MF_BYCOMMAND) };
        String::from_utf16_lossy(&text[..len as usize])
    }

    #[test]
    #[ignore = "requires a separate process for the native desktop class"]
    fn native_tray_workflow() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let (view, local) = Local::open(dir.path().into())?;
        let hwnd = create(view, Some(local))?;
        let category = UNCATEGORIZED.to_owned();
        let plan = WheelSettings {
            enabled: false,
            categories: vec![category.clone()],
        };
        access(|app| -> Result<()> {
            app.change(Change::Append(
                category.clone(),
                vec!["私有消息".into(), "第二条".into()],
            ))?;
            assert_eq!(app.view.session.advance(), Some(0));
            let menu = Menu::new(app)?;
            assert_eq!(label(&menu, CONFIGURE), "设置…");
            assert_eq!(label(&menu, PAUSE), "");
            assert_ne!(
                unsafe { GetMenuState(menu.0, ALL_MESSAGES as u32, MF_BYCOMMAND) } & MF_GRAYED.0,
                0
            );
            assert!(!summary(app).contains("私有消息"));
            // Exercise the UI state only. No hotkeys or keyboard input.
            app.view.enabled = true;
            app.view.choose(std::slice::from_ref(&category))?;
            app.view.session.advance();
            let menu = Menu::new(app)?;
            assert_eq!(label(&menu, PAUSE), "暂停发送");
            assert_eq!(
                unsafe { GetMenuState(menu.0, ALL_MESSAGES as u32, MF_BYCOMMAND) } & MF_GRAYED.0,
                0
            );
            assert!(summary(app).contains("锁定 · 未分类"));
            Ok(())
        })
        .unwrap()?;
        dispatch(hwnd, PAUSE);
        dispatch(hwnd, ALL_MESSAGES);
        access(|app| -> Result<()> {
            assert!(app.sender.paused() && app.view.paused);
            assert_eq!(label(&Menu::new(app)?, PAUSE), "继续发送");
            assert!(tip(&app.view).contains("暂停"));
            assert!(app.view.session.selected().is_empty());
            assert_eq!(app.view.session.preview(1), [1]);
            app.view.choose(std::slice::from_ref(&category))?;
            assert_eq!(app.view.session.preview(1), [1]);
            let invalid = WheelSettings {
                enabled: false,
                categories: vec!["gone".into()],
            };
            assert!(app.set_presets(hwnd, invalid).is_err());
            assert_eq!(app.view.session.selected(), std::slice::from_ref(&category));
            app.set_presets(hwnd, plan)?;
            assert!(app.sender.paused());
            assert!(app.view.session.selected().is_empty());
            assert_eq!(app.view.session.preview(1), [1]);
            Ok(())
        })
        .unwrap()?;
        dispatch(hwnd, PAUSE);
        access(|app| -> Result<()> {
            assert!(!app.view.paused && !app.sender.paused());
            app.view.enabled = false;
            let layout = app.view.layout;
            let point = |x: f32, y: f32| {
                LPARAM(((y * layout.scale) as isize) << 16 | (x * layout.scale) as isize)
            };
            let center = point(layout.cx, layout.cy - 40.);
            let button = point(layout.use_all[0] + 6., layout.use_all[1] + 7.);
            app.pointer(WM_LBUTTONDOWN, center);
            assert!(!app.view.wheel.sorting);
            app.view.choose(&[category])?;
            assert!(app.pointer(WM_LBUTTONDOWN, button));
            assert!(app.view.session.selected().is_empty());
            assert_eq!(app.view.session.preview(1), [1]);
            app.view.local = false;
            let menu = Menu::new(app)?;
            assert_eq!(label(&menu, CONFIGURE), "");
            assert_eq!(label(&menu, PRESETS_MENU), "");
            assert_eq!(label(&menu, STATUS), "运行状态…");
            Ok(())
        })
        .unwrap()?;
        unsafe {
            DestroyWindow(hwnd)?;
        }
        DESKTOP.with(|state| state.borrow_mut().take());
        Ok(())
    }
}
