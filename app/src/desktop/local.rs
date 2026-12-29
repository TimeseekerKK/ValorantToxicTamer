use super::*;
use std::path::PathBuf;
use vtt_core::{Change, Settings, WheelSettings};
use vtt_platform::hotkey::Hotkeys;
use vtt_storage::{LibraryFile, Store, save_settings, save_wheel, settings, wheel_settings};

pub(super) struct Local {
    pub dir: PathBuf,
    pub file: LibraryFile,
    pub config: Settings,
    pub wheel: WheelSettings,
    pub hotkeys: Hotkeys,
    _app_mutex: Option<vtt_platform::AppMutex>,
}

impl Local {
    pub fn open(dir: PathBuf) -> Result<(View, Self)> {
        fs::create_dir_all(&dir)?;
        let (session, file) = Store::open(&dir.join("messages.json"))?.into_parts();
        let mut config = match fs::read(dir.join("config.json")) {
            Ok(bytes) => settings(&bytes)?,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                let mut defaults = Settings::default();
                defaults.start_hidden = false;
                defaults
            }
            Err(err) => return Err(err.into()),
        };
        if config.autostart
            && let Ok(active) = vtt_platform::startup::registered_here()
        {
            config.autostart = active;
        }
        let wheel = match fs::read(dir.join("category-wheel.json")) {
            Ok(bytes) => wheel_settings(&bytes)?,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => WheelSettings::default(),
            Err(err) => return Err(err.into()),
        };
        let local = Self {
            dir,
            file,
            config,
            wheel,
            hotkeys: Hotkeys::default(),
            _app_mutex: vtt_platform::AppMutex::acquire(),
        };
        let mut view = View::new(session, &[]);
        view.local = true;
        view.font_size = local.config.font_size;
        view.status =
            "单击编辑，右键调整顺序。按 ↑ ↓ 浏览，空格勾选，Shift 连选。发送快捷键可在设置中启用。"
                .into();
        local.reload(&mut view);
        Ok((view, local))
    }

    pub fn reload(&self, view: &mut View) {
        let lib = view.session.library();
        let mut presets: Vec<_> = self
            .wheel
            .categories
            .iter()
            .filter(|id| lib.category_name(id).is_some())
            .cloned()
            .collect();
        if presets.is_empty() {
            presets = lib
                .categories
                .iter()
                .filter(|c| view.session.available(&c.id))
                .take(6)
                .map(|c| c.id.clone())
                .collect();
        }
        if presets.is_empty() {
            presets.push(vtt_core::UNCATEGORIZED.into())
        }
        view.reload(&presets);
    }
}

impl Desktop {
    pub fn import_legacy(&mut self, plan: vtt_storage::migration::Transfer) -> Result<()> {
        if self.mcp.is_some() || self.sender.busy() || self.view.enabled || self.pending.is_some() {
            return Err("请先停用 MCP 和游戏发送，再导入旧版数据。".into());
        }
        let local = self.local.take().ok_or("未打开本地库")?;
        let dir = local.dir.clone();
        drop(local);
        let imported = plan.commit();
        self.view.local = false;
        let (mut view, local) = Local::open(dir).map_err(|err| {
            format!("无法重新打开本地库，已切换为只读。请检查文件并重新启动。{err}")
        })?;
        self.local = Some(local);
        view.resize(self.view.layout);
        self.view = view;
        imported?;
        self.view.status = "已导入旧版数据，旧版文件保留。游戏发送和登录启动未启用。".into();
        Ok(())
    }

    pub fn change(&mut self, change: Change) -> Result<()> {
        if self.sender.busy() {
            return Err("输入中，请稍后再编辑".into());
        }
        let local = self.local.as_mut().ok_or("只读模式")?;
        let restore = matches!(change, Change::Restore(_));
        let clear = matches!(change, Change::Clear(_));
        let import_pack = matches!(change, Change::ImportPack { .. });
        let focus = match &change {
            Change::Replace(row, _) | Change::Swap(_, row) => Some(*row),
            Change::Append(_, texts) if texts.len() == 1 => {
                Some(self.view.session.library().messages.len())
            }
            _ => None,
        };
        let before = self.view.session.revision();
        let snapshot = local
            .file
            .commit(&mut self.view.session, change)
            .inspect_err(|_| self.journal.event("storage", "消息库修改失败"))?;
        let changed = before != self.view.session.revision();
        if changed {
            local.reload(&mut self.view);
            if let Some(row) = focus {
                self.view.focus_row(row, false);
            }
        }
        self.view.status = if !changed {
            "内容未变化"
        } else if restore && snapshot.is_some() {
            "已恢复消息库，原库快照已保存在 data。"
        } else if import_pack && snapshot.is_some() {
            "已合并导入语录包，原库快照已保存在 data。"
        } else if clear && snapshot.is_some() {
            if self.view.session.progress().is_none() && !self.view.session.selected().is_empty() {
                "已清空，原库快照已保存在 data。当前发送类别不可用，请重新选择。"
            } else {
                "已清空，原库快照已保存在 data。可从「文件」菜单恢复。"
            }
        } else if self.view.session.preview(1).is_empty()
            && !self.view.session.selected().is_empty()
        {
            "已保存。当前类别不可用，请重新选择轮盘类别。"
        } else {
            "消息库已保存。"
        }
        .into();
        Ok(())
    }

    pub fn configure(&mut self, hwnd: HWND, config: Settings, enabled: bool) -> Result<()> {
        if self.sender.busy() {
            return Err("输入中，请稍后再修改设置".into());
        }
        let local = self.local.as_mut().ok_or("只读模式")?;
        let listen = enabled && local.wheel.enabled;
        let listener = overlay::Listener::prepare(hwnd, listen && self.listener.is_none())?;
        local
            .hotkeys
            .configure(hwnd, &config, enabled, || {
                vtt_platform::startup::save(local.config.autostart, config.autostart, || {
                    save_settings(&local.dir.join("config.json"), &config)
                        .map_err(|e| e.to_string())
                })
            })
            .inspect_err(|_| self.journal.event("hotkeys", "注册或保存设置失败"))?;
        self.journal
            .event("hotkeys", if enabled { "已注册" } else { "未启用" });
        if !listen {
            self.listener = None
        } else if listener.is_some() {
            self.listener = listener
        }
        self.view.keys = format!("队伍 {}  /  全体 {}", config.team_hotkey, config.all_hotkey);
        self.view.enabled = enabled;
        self.view.paused = self.sender.paused();
        self.view.font_size = config.font_size;
        local.config = config;
        self.view.status = if enabled && self.view.paused {
            "快捷键已注册，当前暂停发送。"
        } else if enabled && local.config.auto_enable_hotkeys {
            "已启用游戏发送，下次启动将自动开启。请确认聊天框已关闭，按快捷键前松开修饰键。"
        } else if enabled {
            "已启用游戏发送。请确认聊天框已关闭，按快捷键前松开修饰键。"
        } else if local.config.auto_enable_hotkeys {
            "设置已保存，当前未启用发送（下次启动将自动开启）。"
        } else {
            "设置已保存，游戏发送未启用。"
        }
        .into();
        Ok(())
    }

    pub(super) fn restore_hotkeys(&mut self, hwnd: HWND) {
        let Some(local) = self.local.as_mut() else {
            return;
        };
        if !local.config.auto_enable_hotkeys {
            return;
        }
        let config = local.config.clone();
        let listen = local.wheel.enabled;
        let listener = match overlay::Listener::prepare(hwnd, listen && self.listener.is_none()) {
            Ok(listener) => listener,
            Err(err) => {
                self.journal.event("hotkeys", "启动自动启用失败");
                self.view.status = format!("启动时自动启用发送快捷键失败，请检查设置。{err}");
                return;
            }
        };
        if let Err(err) = local.hotkeys.configure(hwnd, &config, true, || Ok(())) {
            self.journal.event("hotkeys", "启动自动启用失败");
            self.view.status = format!("启动时自动启用发送快捷键失败：{err}");
            return;
        }
        self.journal.event("hotkeys", "启动已自动注册");
        if let Some(listener) = listener {
            self.listener = Some(listener);
        }
        self.view.keys = format!("队伍 {}  /  全体 {}", config.team_hotkey, config.all_hotkey);
        self.view.enabled = true;
        self.view.paused = self.sender.paused();
        self.view.status =
            "已自动启用游戏发送快捷键。请确认聊天框已关闭，按快捷键前松开修饰键。".into();
    }

    pub fn set_presets(&mut self, hwnd: HWND, settings: WheelSettings) -> Result<()> {
        if self.sender.busy() {
            return Err("输入中，请稍后再修改设置".into());
        }
        let local = self.local.as_mut().ok_or("只读模式")?;
        if settings.categories.iter().any(|id| {
            !self
                .view
                .session
                .library()
                .categories
                .iter()
                .any(|c| &c.id == id)
        }) {
            return Err("有预设类别已删除，请重新选择。".into());
        }
        let listen = settings.enabled && local.hotkeys.enabled();
        let listener = overlay::Listener::prepare(hwnd, listen && self.listener.is_none())?;
        save_wheel(&local.dir.join("category-wheel.json"), &settings)?;
        if !listen {
            self.listener = None
        } else if listener.is_some() {
            self.listener = listener
        }
        local.wheel = settings;
        if !local.wheel.enabled {
            self.view.choose(&[])?;
        }
        local.reload(&mut self.view);
        self.view.status = if local.wheel.enabled {
            "轮盘预设已保存。"
        } else {
            "已关闭浮动轮盘，切回全部消息。"
        }
        .into();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey, VK_F1,
    };

    #[test]
    #[ignore = "requires an interactive desktop with spare F-keys"]
    fn startup_auto_enable_hotkeys() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let (view, local) = Local::open(dir.path().into())?;
        let mut free = Vec::new();
        for i in (1..=11).rev() {
            let vk = VK_F1.0 as u32 + i - 1;
            unsafe {
                if RegisterHotKey(None, 0x3120, MOD_NOREPEAT, vk).is_ok() {
                    let _ = UnregisterHotKey(None, 0x3120);
                    free.push(format!("F{i}"));
                    if free.len() == 2 {
                        break;
                    }
                }
            }
        }
        assert_eq!(free.len(), 2);
        assert!(!view.enabled);
        assert!(!local.hotkeys.enabled());
        assert!(!local.config.auto_enable_hotkeys);
        let mut cfg = local.config.clone();
        cfg.team_hotkey = free[0].clone();
        cfg.all_hotkey = free[1].clone();
        cfg.auto_enable_hotkeys = true;
        save_settings(&local.dir.join("config.json"), &cfg)?;
        drop((view, local));

        let (view, local) = Local::open(dir.path().into())?;
        let hwnd = create(view, Some(local))?;
        access(|app| {
            let local = app.local.as_ref().unwrap();
            assert!(local.config.auto_enable_hotkeys);
            assert!(app.view.enabled);
            assert!(local.hotkeys.enabled());
            assert!(app.view.keys.contains(&free[0]));
            assert!(app.view.keys.contains(&free[1]));
        });
        unsafe {
            DestroyWindow(hwnd)?;
        }
        DESKTOP.with(|state| state.borrow_mut().take());
        Ok(())
    }
}
