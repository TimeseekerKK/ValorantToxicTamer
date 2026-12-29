use dialogs::Editor;
use local::Local;
use std::{cell::RefCell, env, fs, path::Path, time::Instant};
use vtt_core::sender::Sender;
use vtt_core::{Category, Library, Message, Session};
use vtt_platform::input::GameWindow;
use vtt_platform::{TRAY_EVENT, Tray};
use vtt_ui::*;
use windows::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{HiDpi::*, Input::KeyboardAndMouse::SetFocus, WindowsAndMessaging::*},
    },
    core::{Error, PCWSTR, w},
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const OPEN: usize = 1;
const EXIT: usize = 2;
const FREE_RENDERER: usize = 3;
const SENDING: usize = 5;
const STARTUP_UPDATE_CHECK: usize = 9;
const STARTUP_UPDATE_DONE: u32 = 0x8015;
const SEARCH_BG: COLORREF = theme::color(palette::FIELD);

type UpdateCheckMessage = (
    vtt_storage::preferences::Channel,
    std::result::Result<Option<crate::updates::Release>, String>,
);

pub(super) struct UpdateNotice {
    channel: Option<vtt_storage::preferences::Channel>,
    available: Option<crate::updates::Release>,
    generation: usize,
    auto_checked: bool,
    cancel: std::sync::Arc<crate::updates::Cancel>,
    rx: Option<std::sync::mpsc::Receiver<UpdateCheckMessage>>,
    worker: Option<std::thread::JoinHandle<()>>,
}

impl Default for UpdateNotice {
    fn default() -> Self {
        Self {
            channel: None,
            available: None,
            generation: 0,
            auto_checked: false,
            cancel: std::sync::Arc::new(crate::updates::Cancel::default()),
            rx: None,
            worker: None,
        }
    }
}

impl Drop for UpdateNotice {
    fn drop(&mut self) {
        self.cancel
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

impl UpdateNotice {
    pub(super) fn cancel_pending(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.cancel
            .store(true, std::sync::atomic::Ordering::Relaxed);
        self.rx = None;
        self.worker = None;
    }

    pub(super) fn suppress_auto_check(&mut self) {
        self.auto_checked = true;
        self.cancel_pending();
    }

    pub(super) fn clear(&mut self) {
        self.cancel_pending();
        self.channel = None;
        self.available = None;
    }

    pub(super) fn should_auto_check(&self) -> bool {
        !self.auto_checked
    }

    fn start_once(&mut self, hwnd: HWND, dir: &Path) -> Result<()> {
        let prefs = vtt_storage::preferences::Preferences::load(dir);
        self.auto_checked = true;
        self.cancel_pending();
        let generation = self.generation;
        let channel = prefs.channel;
        let cancel = std::sync::Arc::new(crate::updates::Cancel::default());
        let worker_cancel = std::sync::Arc::clone(&cancel);
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        let owner = hwnd.0 as usize;
        let worker = std::thread::Builder::new()
            .name("vtt-update-check".into())
            .spawn(move || {
                let outcome = crate::updates::online(channel.key(), &worker_cancel)
                    .map_err(|e| e.to_string());
                let _ = tx.send((channel, outcome));
                unsafe {
                    let _ = PostMessageW(
                        Some(HWND(owner as _)),
                        STARTUP_UPDATE_DONE,
                        WPARAM(generation),
                        LPARAM(0),
                    );
                }
            })?;
        self.cancel = cancel;
        self.rx = Some(rx);
        self.worker = Some(worker);
        Ok(())
    }

    fn finish(
        &mut self,
        generation: usize,
        current_channel: vtt_storage::preferences::Channel,
    ) -> Option<std::result::Result<(), String>> {
        if generation != self.generation {
            return None;
        }
        let rx = self.rx.take()?;
        let _ = self.worker.take();
        let (checked_channel, outcome) = rx.try_recv().ok()?;
        if checked_channel != current_channel {
            return None;
        }
        match outcome {
            Ok(release) => {
                self.record_for_version(checked_channel, release.as_ref(), crate::updates::CURRENT);
                Some(Ok(()))
            }
            Err(err) => Some(Err(err)),
        }
    }

    pub(super) fn record(
        &mut self,
        channel: vtt_storage::preferences::Channel,
        release: Option<&crate::updates::Release>,
    ) {
        self.record_for_version(channel, release, crate::updates::CURRENT);
    }

    pub(super) fn record_for_version(
        &mut self,
        channel: vtt_storage::preferences::Channel,
        release: Option<&crate::updates::Release>,
        current: &str,
    ) {
        self.auto_checked = true;
        self.cancel_pending();
        self.channel = Some(channel);
        self.available = release
            .filter(|r| crate::updates::is_newer(current, &r.version).unwrap_or(false))
            .cloned();
    }

    pub(super) fn has_update(&self) -> bool {
        self.available.is_some()
    }

    pub(super) fn version(&self) -> Option<&str> {
        self.available.as_ref().map(|r| r.version.as_str())
    }

    pub(super) fn available_for(
        &self,
        channel: vtt_storage::preferences::Channel,
    ) -> Option<&crate::updates::Release> {
        (self.channel == Some(channel))
            .then_some(self.available.as_ref())
            .flatten()
    }
}

struct Desktop {
    journal: diagnostics::Journal,
    history_window: Option<HWND>,
    update: Option<crate::updates::Package>,
    update_notice: UpdateNotice,
    mcp: Option<crate::mcp::Service>,
    pending: Option<commands::Pending>,
    listener: Option<overlay::Listener>,
    game_target: Option<GameWindow>,
    local: Option<Local>,
    sender: Sender,
    modal: bool,
    editor: Option<Editor>,
    overlay: Option<overlay::Overlay>,
    view: View,
    paint: Option<Renderer>,
    use_webui: bool,
    ui: Option<ui_bridge::UiHost>,
    webui_import: Option<ui_bridge::WebImport>,
    webui_update: Option<ui_bridge::WebUpdate>,
    webui_packs: Option<packs_bridge::WebPacks>,
    tray: Option<Tray>,
    edit: HWND,
    font: HFONT,
    brush: HBRUSH,
    icon: HICON,
    taskbar_created: u32,
}

thread_local! {
    static DESKTOP:RefCell<Option<Desktop>>=const{RefCell::new(None)};
}

fn access<T>(f: impl FnOnce(&mut Desktop) -> T) -> Option<T> {
    DESKTOP.with(|state| state.try_borrow_mut().ok()?.as_mut().map(f))
}

impl Drop for Desktop {
    fn drop(&mut self) {
        self.journal.event("application", "退出");
        unsafe {
            let _ = DeleteObject(self.font.into());
            let _ = DeleteObject(self.brush.into());
        }
    }
}

fn samples(count: usize) -> Library {
    let mut lib = Library::default();
    let groups = [
        ("team", "配合"),
        ("info", "报点"),
        ("cheer", "鼓励"),
        ("plan", "战术"),
    ];
    lib.categories
        .extend(groups.iter().map(|&(id, name)| Category {
            id: id.into(),
            name: name.into(),
        }));
    let lines = [
        "等我一下，我们一起进。",
        "A 点有脚步声。",
        "漂亮，打得好！",
        "这回合一起走 B。",
        "我来封烟，你们注意身后。",
        "中路暂时安全。",
        "别急，还有时间。",
        "先稳住，等队友回防。",
        "需要支援，麻烦看一下。",
        "小心侧面。",
        "好配合！",
        "保留技能，等下一波。",
        "我来帮你补位。",
        "对面正在转点。",
        "没关系，下一局加油。",
        "先拿信息，再决定去哪边。",
    ];
    lib.messages = (0..count)
        .map(|index| Message {
            category: groups[index % groups.len()].0.into(),
            text: lines[index % lines.len()].into(),
        })
        .collect();
    lib
}

fn model(library: Library) -> Result<View> {
    let session = Session::new(library)?;
    let mut presets: Vec<_> = session
        .library()
        .categories
        .iter()
        .filter(|c| session.available(&c.id))
        .take(6)
        .map(|c| c.id.clone())
        .collect();
    if presets.is_empty() {
        presets.push(vtt_core::UNCATEGORIZED.into())
    }
    Ok(View::new(session, &presets))
}

impl Desktop {
    fn trigger(&mut self, hwnd: HWND, event: &MSG) {
        if self.modal || self.overlay.is_some() || self.game_target.is_some() || self.sender.busy()
        {
            return;
        }
        let Some(local) = self.local.as_ref() else {
            return;
        };
        let Some(channel) = local
            .hotkeys
            .channel(event.wParam.0, event.lParam.0, event.time)
        else {
            return;
        };
        self.cancel_pending(hwnd);
        self.begin_input(hwnd, channel);
    }
    fn begin_input(&mut self, hwnd: HWND, channel: vtt_core::sender::Channel) -> bool {
        let Some(local) = self.local.as_ref() else {
            return false;
        };
        let cooldown = std::time::Duration::from_secs_f64(local.config.cooldown);
        let source = match channel {
            vtt_core::sender::Channel::Team => "input.team",
            vtt_core::sender::Channel::All => "input.all",
        };
        if unsafe { SetTimer(Some(hwnd), SENDING, 20, None) } == 0 {
            self.journal.event(source, "计时器启动失败");
            self.view.status = "无法启动发送计时器，未执行输入。".into();
            return false;
        }
        match self
            .sender
            .start(&self.view.session, channel, cooldown, GameWindow::verify)
        {
            Ok(()) => {
                self.journal.event(source, "开始输入");
                self.view.status = "正在输入…".into();
            }
            Err(err) => {
                self.journal.event(source, diagnostics::input_failure(&err));
                unsafe {
                    let _ = KillTimer(Some(hwnd), SENDING);
                }
                self.view.status = err;
            }
        }
        self.sender.busy()
    }
    fn complete(&mut self, hwnd: HWND) -> bool {
        if let Some(result) = self.sender.poll(&mut self.view.session) {
            unsafe {
                let _ = KillTimer(Some(hwnd), SENDING);
            }
            self.view.status = match result {
                Ok(()) => {
                    self.journal.event("input", "输入完成，未验证送达");
                    "输入流程完成，未验证游戏或服务器送达。".into()
                }
                Err(err) => {
                    self.journal
                        .event("input", diagnostics::input_failure(&err));
                    format!("已中止，进度未推进。{err}。重试前请检查聊天框。")
                }
            };
            self.reset_wheel();
            return true;
        }
        false
    }
    fn stop(&mut self) {
        self.update_notice.cancel_pending();
        self.webui_import = None;
        self.webui_update = None;
        if let Some(mut ui) = self.ui.take() {
            ui.shutdown();
        }
        self.mcp = None;
        self.listener = None;
        if let Some(local) = self.local.as_mut() {
            local.hotkeys = Default::default()
        }
        self.sender.stop();
    }
    fn apply_selection(&mut self) {
        if self.sender.busy() {
            return;
        }
        if let Some(ids) = self
            .view
            .wheel
            .selection(&self.view.session)
            .map(<[_]>::to_vec)
            && let Err(err) = self.view.choose(&ids)
        {
            self.view.status = err.into();
        }
    }
    fn reset_wheel(&mut self) {
        self.view.reset_wheel();
    }
    fn toggle_pause(&mut self) {
        if !self.view.enabled {
            return;
        }
        if let Err(err) = self.set_paused(!self.sender.paused()) {
            self.view.status = err;
            return;
        }
        self.view.status = if self.view.paused {
            "已暂停两个频道。"
        } else {
            "已继续发送。"
        }
        .into();
        self.reset_wheel();
    }
    fn set_paused(&mut self, paused: bool) -> std::result::Result<(), String> {
        self.sender.pause(paused)?;
        self.view.paused = self.sender.paused();
        self.journal
            .event("input", if paused { "暂停" } else { "继续" });
        Ok(())
    }
    fn use_all(&mut self) {
        if !self.sender.busy()
            && !self.view.session.selected().is_empty()
            && let Err(err) = self.view.choose(&[])
        {
            self.view.status = err.into();
        }
    }
    fn pointer(&mut self, msg: u32, l: LPARAM) -> bool {
        let layout = self.view.layout;
        let (x, y) = pointer_position(layout, l);
        if msg == WM_LBUTTONDOWN && inside(layout.next, x, y) {
            if self.view.enabled {
                self.toggle_pause();
                return true;
            } else {
                self.view.status = if self.view.session.advance().is_some() {
                    "已模拟推进一条，没有提交输入。"
                } else {
                    "没有可用消息，请先添加消息或重新选择类别。"
                }
                .into();
            }
            self.reset_wheel();
            return true;
        }
        if msg == WM_LBUTTONDOWN
            && inside(layout.use_all, x, y)
            && !self.view.session.selected().is_empty()
        {
            self.use_all();
            return true;
        }
        if msg == WM_LBUTTONDOWN && inside(layout.apply, x, y) {
            self.apply_selection();
            return true;
        }
        let dx = x - layout.cx;
        let dy = y - layout.cy;
        let distance = dx.hypot(dy);
        if distance > layout.radius {
            if msg == WM_MOUSEMOVE && x < layout.list_width + 29. && !self.view.wheel.sorting {
                return self.view.wheel.hover.take().is_some();
            }
            return false;
        }
        let before = self.view.wheel.hover;
        if distance < INNER_RADIUS {
            self.view.wheel.point_at(0., 0.);
            return before.is_some();
        }
        self.view.wheel.point_at(dx, dy);
        if msg == WM_MOUSEMOVE {
            return before != self.view.wheel.hover;
        }
        self.view
            .wheel
            .click(&self.view.session, msg == WM_LBUTTONDOWN);
        true
    }

    fn render(&mut self, dc: HDC, area: RECT, layout: Option<Layout>) -> windows::core::Result<()> {
        if self.paint.is_none() {
            self.paint = Some(Renderer::new()?)
        }
        let result = unsafe {
            self.paint
                .as_mut()
                .unwrap()
                .draw(dc, area, &self.view, layout)
        };
        if result.is_err() {
            self.paint = None
        }
        result
    }
}

fn pointer_position(layout: Layout, l: LPARAM) -> (f32, f32) {
    layout.logical(l.0 as i16, (l.0 >> 16) as i16)
}

fn search_click(hwnd: HWND, l: LPARAM) -> bool {
    let Some((edit, clear)) = access(|app| {
        let view = &mut app.view;
        if app.modal || view.query.is_empty() {
            return None;
        }
        let (x, y) = pointer_position(view.layout, l);
        let actions = view.empty_search(view.layout);
        if inside(view.layout.clear, x, y)
            || actions.as_ref().is_some_and(|a| inside(a.clear, x, y))
        {
            return Some((app.edit, true));
        }
        if actions
            .and_then(|a| a.all)
            .is_some_and(|bounds| inside(bounds, x, y))
        {
            view.set_filter(vtt_core::ALL.into());
            return Some((app.edit, false));
        }
        None
    })
    .flatten() else {
        return false;
    };
    // SetWindowTextW sends EN_CHANGE synchronously. Release the state borrow first.
    unsafe {
        if clear {
            let _ = SetWindowTextW(edit, w!(""));
        } else {
            refresh(hwnd);
        }
        if GetForegroundWindow() == hwnd {
            let _ = SetFocus(Some(edit));
        }
    }
    true
}

fn refresh(hwnd: HWND) {
    tray::sync();
    let use_webui = access(|app| {
        if let Some(ui) = &app.ui {
            ui.notify_changed();
        }
        app.use_webui
    })
    .unwrap_or(false);
    if !use_webui {
        unsafe {
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
    }
}

fn show(hwnd: HWND) {
    show_ui(hwnd, false);
}

fn show_ui(hwnd: HWND, focus_search: bool) {
    show_ui_panel(hwnd, focus_search.then_some("search"));
}

pub(super) fn new_category_id() -> Result<String> {
    use windows::Win32::System::Com::CoCreateGuid;
    Ok(format!("{:032x}", unsafe { CoCreateGuid()? }.to_u128()))
}

fn show_ui_panel(hwnd: HWND, panel: Option<&str>) {
    let webui = access(|app| {
        if !app.use_webui {
            return Ok(false);
        }
        if let Some(ui) = app.ui.as_mut() {
            if ui.is_alive() {
                ui.focus(panel);
                return Ok(true);
            }
            app.ui = None;
        }
        match ui_bridge::UiHost::open(hwnd, panel) {
            Ok(host) => {
                app.ui = Some(host);
                Ok(true)
            }
            Err(err) => {
                app.use_webui = false;
                app.journal.event("ui", "WebView2 启动失败，已回退原生界面");
                app.view.status = format!("WebView2 界面启动失败，已回退原生界面。{err}");
                Err(())
            }
        }
    });
    if matches!(webui, Some(Ok(true))) {
        return;
    }
    unsafe {
        let _ = KillTimer(Some(hwnd), FREE_RENDERER);
        let _ = ShowWindow(
            hwnd,
            if IsIconic(hwnd).as_bool() {
                SW_RESTORE
            } else {
                SW_SHOW
            },
        );
        let _ = SetForegroundWindow(hwnd);
        refresh(hwnd);
    }
}

// Windows may synchronously re-enter this callback. No mutable state is held
// while changing focus, showing the menu, or destroying a window.
unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_ERASEBKGND => return LRESULT(1),
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut ps);
                let mut area = RECT::default();
                if !dc.is_invalid()
                    && GetClientRect(hwnd, &mut area).is_ok()
                    && area.right > 0
                    && area.bottom > 0
                    && let Some(Err(_)) = access(|app| app.render(dc, area, Some(app.view.layout)))
                {
                    let _ = FillRect(dc, &area, HBRUSH(GetStockObject(BLACK_BRUSH).0));
                    let mut error: Vec<_> =
                        "绘制失败，请关闭并重新打开窗口。".encode_utf16().collect();
                    DrawTextW(
                        dc,
                        &mut error,
                        &mut area,
                        DT_CENTER | DT_SINGLELINE | DT_VCENTER,
                    );
                }
                let _ = EndPaint(hwnd, &ps);
            }
            WM_CTLCOLOREDIT => {
                let dc = HDC(w.0 as _);
                SetTextColor(dc, theme::color(palette::INK));
                SetBkColor(dc, SEARCH_BG);
                if let Some(brush) = access(|app| app.brush) {
                    return LRESULT(brush.0 as isize);
                }
            }
            WM_COMMAND if (w.0 >> 16) == EN_CHANGE as usize => {
                if let Some(edit) = access(|app| app.edit) {
                    let mut data = vec![0; GetWindowTextLengthW(edit) as usize + 1];
                    let len = GetWindowTextW(edit, &mut data) as usize;
                    access(|app| app.view.search(String::from_utf16_lossy(&data[..len])));
                    refresh(hwnd);
                }
            }
            WM_COMMAND if w.0 == EXIT => {
                if access(|app| !app.modal) == Some(true) {
                    overlay::finish(hwnd, false);
                    access(|app| app.stop());
                    let _ = DestroyWindow(hwnd);
                }
            }
            WM_COMMAND if w.0 == OPEN => show(hwnd),
            WM_INPUT => {
                overlay::input(hwnd, l);
                return DefWindowProcW(hwnd, msg, w, l);
            }
            WM_ACTIVATEAPP if w.0 == 0 => overlay::finish(hwnd, false),
            crate::mcp::REQUEST => commands::dispatch(hwnd, dialogs::ask_mcp),
            ui_bridge::UI_REQUEST => ui_bridge::dispatch(hwnd),
            ui_bridge::UI_NATIVE => ui_bridge::run_deferred_native(hwnd, w.0),
            ui_bridge::UI_CLOSED => {
                let action = access(|app| {
                    if app.ui.as_ref().is_none_or(|u| u.id() != w.0) {
                        return 0;
                    }
                    let connected = app.ui.take().is_some_and(|u| u.was_connected());
                    if !connected && app.use_webui {
                        app.use_webui = false;
                        app.journal.event("ui", "WebView2 启动失败，已回退原生界面");
                        app.view.status = "WebView2 界面未能完成初始化，已回退到原生界面。".into();
                        return 1;
                    }
                    if app.tray.is_none() { 2 } else { 0 }
                });
                match action {
                    Some(1) => show(hwnd),
                    Some(2) => {
                        let _ = DestroyWindow(hwnd);
                    }
                    _ => (),
                }
            }
            WM_TIMER if w.0 == commands::SEND_TIMER => {
                access(|app| app.submit_pending(hwnd));
                refresh(hwnd);
            }
            WM_TIMER if w.0 == overlay::HOLD => overlay::begin(hwnd),
            WM_TIMER if w.0 == overlay::WATCH => overlay::watch(hwnd),
            WM_TIMER if w.0 == SENDING => {
                if access(|app| app.complete(hwnd)).unwrap_or(false) {
                    refresh(hwnd);
                }
            }
            WM_TIMER if w.0 == STARTUP_UPDATE_CHECK => {
                let _ = KillTimer(Some(hwnd), STARTUP_UPDATE_CHECK);
                access(|app| {
                    if !app.update_notice.should_auto_check() {
                        return;
                    }
                    if let Some(dir) = app.local.as_ref().map(|local| local.dir.clone())
                        && app.webui_update.as_ref().is_none_or(|st| !st.is_busy())
                        && app.update_notice.start_once(hwnd, &dir).is_ok()
                    {
                        app.journal.event("update", "开始启动检查");
                    }
                });
            }
            STARTUP_UPDATE_DONE => {
                let changed = access(|app| {
                    let Some(dir) = app.local.as_ref().map(|local| local.dir.clone()) else {
                        return false;
                    };
                    let current_channel = vtt_storage::preferences::Preferences::load(&dir).channel;
                    match app.update_notice.finish(w.0, current_channel) {
                        Some(Ok(())) => {
                            app.journal.event(
                                "update",
                                if app.update_notice.has_update() {
                                    "启动检查发现新版本"
                                } else {
                                    "启动检查完成，已是最新"
                                },
                            );
                            if let Some(st) = app.webui_update.as_mut() {
                                st.sync_from_notice(&app.update_notice);
                            }
                            true
                        }
                        Some(Err(_)) => {
                            app.journal.event("update", "启动检查失败");
                            false
                        }
                        None => false,
                    }
                })
                .unwrap_or(false);
                if changed {
                    refresh(hwnd);
                }
            }
            WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_RBUTTONDOWN => {
                if overlay::active() {
                    return LRESULT(0);
                }
                if msg != WM_MOUSEMOVE {
                    access(|app| app.cancel_pending(hwnd));
                    if msg == WM_LBUTTONDOWN && search_click(hwnd, l) {
                        return LRESULT(0);
                    }
                    // Return typing focus from search. A synthetic click on an
                    // inactive window must not activate it or start text services.
                    let focus = windows::Win32::UI::Input::KeyboardAndMouse::GetFocus();
                    if access(|app| app.edit == focus) == Some(true) {
                        let _ = SetFocus(Some(hwnd));
                    }
                    if let Some(action) = access(|app| management::hit(app, msg, w, l)).flatten() {
                        management::run(hwnd, action);
                        return LRESULT(0);
                    }
                }
                if access(|app| app.pointer(msg, l)) == Some(true) {
                    refresh(hwnd)
                }
            }
            WM_MOUSEWHEEL => {
                let lines = -(w.0 as i32 >> 16) as isize * 3 / 120;
                access(|app| app.view.scroll(lines));
                refresh(hwnd);
            }
            TRAY_EVENT => match l.0 as u32 {
                WM_LBUTTONDBLCLK => tray::reveal(hwnd),
                WM_RBUTTONUP => tray::popup(hwnd),
                _ => (),
            },
            WM_TIMER if w.0 == FREE_RENDERER => {
                let _ = KillTimer(Some(hwnd), FREE_RENDERER);
                if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
                    access(|app| app.paint = None);
                }
            }
            WM_SIZE if w.0 == SIZE_MINIMIZED as usize => {
                SetTimer(Some(hwnd), FREE_RENDERER, 15000, None);
            }
            WM_SIZE => {
                let _ = KillTimer(Some(hwnd), FREE_RENDERER);
                if let Err(error) = window::resize(hwnd) {
                    access(|app| app.view.status = format!("窗口布局调整失败。{error}"));
                }
            }
            WM_GETMINMAXINFO if l.0 != 0 => {
                // Windows supplies a writable MINMAXINFO for this callback.
                window::minimum(hwnd, &mut *(l.0 as *mut MINMAXINFO));
            }
            WM_DPICHANGED if l.0 != 0 => {
                let bounds = *(l.0 as *const RECT);
                overlay::finish(hwnd, false);
                if let Err(error) = window::dpi_changed(hwnd, (w.0 & 0xffff) as u32, bounds) {
                    access(|app| app.view.status = format!("显示缩放调整失败。{error}"));
                }
            }
            WM_CLOSE => {
                if access(|app| app.modal) == Some(true) {
                    return LRESULT(0);
                }
                overlay::finish(hwnd, false);
                if access(|app| app.tray.is_some()) == Some(true) {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                    SetTimer(Some(hwnd), FREE_RENDERER, 15000, None);
                } else {
                    let _ = DestroyWindow(hwnd);
                }
            }
            WM_DESTROY => {
                access(|app| {
                    app.stop();
                    app.tray = None
                });
                PostQuitMessage(0);
            }
            _ if msg >= 0xc000 && access(|app| app.taskbar_created) == Some(msg) => {
                if !tray::restore(hwnd) {
                    show(hwnd);
                }
            }
            _ => return DefWindowProcW(hwnd, msg, w, l),
        }
        LRESULT(0)
    }
}

#[cfg(test)]
fn create(view: View, local: Option<Local>) -> Result<HWND> {
    create_with_log(view, local, diagnostics::Journal::default(), false)
}

fn create_with_log(
    mut view: View,
    local: Option<Local>,
    journal: diagnostics::Journal,
    use_webui: bool,
) -> Result<HWND> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        overlay::register_class(instance)?;
        let icon = LoadIconW(Some(instance), PCWSTR(1 as _))?;
        let class = w!("ValorantToxicTamer.MainWindow");
        let wc = WNDCLASSW {
            lpszClassName: class,
            hInstance: instance,
            lpfnWndProc: Some(wndproc),
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            hIcon: icon,
            ..Default::default()
        };
        if RegisterClassW(&wc) == 0 {
            return Err(Error::from_thread().into());
        }
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            class,
            if local.is_some() {
                w!("ValorantToxicTamer")
            } else {
                w!("ValorantToxicTamer · 只读预览")
            },
            window::style(),
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            WIDTH,
            HEIGHT,
            None,
            None,
            Some(instance),
            None,
        )?;
        view.resize(window::initial(hwnd)?);
        let [x, y, width, height] = view.layout.search_pixels();
        let edit = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("EDIT"),
            w!(""),
            WS_VISIBLE | WS_CHILD | WS_TABSTOP | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
            x,
            y,
            width,
            height,
            Some(hwnd),
            None,
            Some(instance),
            None,
        )?;
        let font = window::font(view.layout)?;
        SendMessageW(edit, WM_SETFONT, Some(WPARAM(font.0 as usize)), None);
        let mut app = Desktop {
            journal,
            history_window: None,
            update: None,
            update_notice: UpdateNotice::default(),
            mcp: None,
            pending: None,
            listener: None,
            game_target: None,
            local,
            sender: Sender::default(),
            modal: false,
            editor: None,
            overlay: None,
            view,
            paint: None,
            use_webui,
            ui: None,
            webui_import: None,
            webui_update: None,
            webui_packs: None,
            tray: Tray::register(hwnd, icon),
            edit,
            font,
            brush: CreateSolidBrush(SEARCH_BG),
            icon,
            taskbar_created: RegisterWindowMessageW(w!("TaskbarCreated")),
        };
        // Allow Explorer (medium integrity) to deliver taskbar notifications when elevated.
        let _ = ChangeWindowMessageFilterEx(hwnd, app.taskbar_created, MSGFLT_ALLOW, None);
        let _ = ChangeWindowMessageFilterEx(hwnd, vtt_platform::TRAY_EVENT, MSGFLT_ALLOW, None);
        if let Some(dir) = app.local.as_ref().map(|local| local.dir.clone()) {
            if app.tray.is_none() {
                app.journal.event("tray", "注册失败");
            }
            app.restore_hotkeys(hwnd);
            match crate::mcp::Service::restore(hwnd, &dir) {
                Ok(Some(service)) => {
                    app.mcp = Some(service);
                    app.journal.mcp("MCP", "已恢复");
                }
                Ok(None) => (),
                Err(_) => {
                    app.journal.mcp("MCP", "恢复失败");
                    app.view.status =
                        "MCP 配置无法恢复，服务已关闭。请在「MCP 权限」中检查或清除配置。".into()
                }
            }
            dialogs::mcp_title(hwnd, &app)?;
        }
        DESKTOP.with(|state| *state.borrow_mut() = Some(app));
        tray::sync();
        Ok(hwnd)
    }
}

fn events(hwnd: HWND, hidden: bool) -> Result<()> {
    if access(|app| app.local.is_some()) == Some(true) {
        unsafe {
            let _ = SetTimer(Some(hwnd), STARTUP_UPDATE_CHECK, 2000, None);
        }
    }
    if !hidden || access(|app| app.tray.is_none()) == Some(true) {
        show(hwnd)
    }
    let mut event = MSG::default();
    unsafe {
        loop {
            match GetMessageW(&mut event, None, 0, 0).0 {
                -1 => return Err(Error::from_thread().into()),
                0 => return Ok(()),
                _ => {}
            }
            // Only accept queued hotkey events. Nested dialog loops must never send.
            if event.message == WM_HOTKEY && event.hwnd == hwnd {
                access(|app| app.trigger(hwnd, &event));
                refresh(hwnd);
                continue;
            }
            if matches!(
                event.message,
                WM_SYSKEYDOWN | WM_KEYDOWN | WM_SYSKEYUP | WM_KEYUP
            ) && event.wParam.0 == 0x12
                && event.lParam.0 & (1 << 24) == 0
            {
                if matches!(event.message, WM_SYSKEYUP | WM_KEYUP) {
                    overlay::finish(hwnd, true);
                } else if event.lParam.0 & (1 << 30) == 0 {
                    access(|app| app.cancel_pending(hwnd));
                    SetTimer(Some(hwnd), overlay::HOLD, 1000, None);
                }
                continue;
            }
            if matches!(event.message, WM_KEYDOWN | WM_SYSKEYDOWN) {
                let cancelling = overlay::active();
                overlay::finish(hwnd, false);
                if cancelling {
                    continue;
                }
            }
            if keyboard::dispatch(hwnd, &event)? {
                continue;
            }
            let _ = TranslateMessage(&event);
            DispatchMessageW(&event);
        }
    }
}

pub fn run(args: &[std::ffi::OsString]) -> Result<()> {
    let start = Instant::now();
    let (args, elevated) = match args.split_last() {
        Some((last, rest)) if last.to_str() == Some(vtt_platform::startup::ELEVATED_MARKER) => {
            (rest, true)
        }
        _ => (args, false),
    };
    let mode = args.first().and_then(|s| s.to_str()).unwrap_or("");
    if mode == "--import-data" && args.len() == 2 {
        let target = env::current_exe()?
            .parent()
            .ok_or("无法定位程序目录")?
            .join("data");
        vtt_storage::migration::Transfer::prepare(Path::new(&args[1]), &target)?.commit()?;
        return Ok(());
    }
    let desktop_start = matches!(
        (mode, args.len()),
        ("", 0) | ("--tray" | "--show" | "--admin" | "--legacy-ui", 1)
    );
    if desktop_start {
        if elevated {
            if !vtt_platform::startup::is_admin() {
                return Err("未获得管理员权限，程序无法启动。".into());
            }
        } else {
            let relaunch_mode = if mode == "--admin" { "--show" } else { mode };
            match vtt_platform::startup::relaunch_admin(relaunch_mode)? {
                vtt_platform::startup::Elevation::AlreadyAdmin => {}
                vtt_platform::startup::Elevation::Relaunched
                | vtt_platform::startup::Elevation::Cancelled => return Ok(()),
            }
        }
    }
    let mut journal = diagnostics::Journal::default();
    let (view, local) = match (mode, args.len()) {
        ("", 0) | ("--tray" | "--show" | "--admin" | "--legacy-ui", 1) => {
            let dir = env::current_exe()?
                .parent()
                .ok_or("无法定位程序目录")?
                .join("data");
            journal = diagnostics::Journal::open(dir.with_file_name("logs"));
            let (view, local) =
                Local::open(dir).inspect_err(|_| journal.event("storage", "打开本地库失败"))?;
            (view, Some(local))
        }
        ("--demo", 1) | ("--startup-check" | "--performance-check", 2) | ("--snapshot", 2 | 5) => {
            (model(samples(16))?, None)
        }
        ("--preview-library", 2) => (
            model(vtt_storage::read_library(&fs::read(&args[1])?)?.0)?,
            None,
        ),
        _ => return Err("未知启动参数".into()),
    };
    let use_webui = !matches!(
        mode,
        "--legacy-ui" | "--startup-check" | "--performance-check" | "--snapshot"
    );
    let hidden = mode == "--tray"
        || mode.is_empty() && local.as_ref().is_some_and(|l| l.config.start_hidden);
    let hwnd = create_with_log(view, local, journal, use_webui)?;
    let result = if matches!(
        mode,
        "--startup-check" | "--performance-check" | "--snapshot"
    ) {
        let path = Path::new(&args[1]);
        let result = if mode == "--snapshot" {
            probe::snapshot(path, &args[2..])
        } else {
            probe::run(hwnd, path, start, mode)
        };
        unsafe {
            DestroyWindow(hwnd)?;
        }
        result
    } else {
        events(hwnd, hidden)
    };
    let update = DESKTOP.with(|state| {
        state
            .borrow_mut()
            .take()
            .and_then(|mut app| app.update.take())
    });
    result?;
    if let Some(package) = update {
        package.apply()?;
    }
    Ok(())
}

mod commands;
mod diagnostics;
mod dialogs;
mod import_dialog;
mod keyboard;
mod local;
mod management;
mod overlay;
mod packs_bridge;
mod probe;
mod queries;
mod theme;
mod tray;
mod ui_bridge;
mod update_dialog;
mod window;
