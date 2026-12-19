//! Game input is opt-in. Keep the original verified window through selection.
use super::*;
use vtt_core::sender::Input;
use windows::Win32::UI::Input::{
    KeyboardAndMouse::{GetAsyncKeyState, VK_CONTROL, VK_LMENU, VK_LWIN, VK_RWIN, VK_SHIFT},
    *,
};

pub(super) const HOLD: usize = 4;
pub(super) const WATCH: usize = 6;
const CLASS: PCWSTR = w!("VTT.Rust.Wheel");
pub(super) struct Overlay {
    pub window: HWND,
}

fn register(usage: u16, target: Option<HWND>, background: bool) -> windows::core::Result<()> {
    let device = RAWINPUTDEVICE {
        usUsagePage: 1,
        usUsage: usage,
        dwFlags: if target.is_some() {
            if background {
                RIDEV_INPUTSINK
            } else {
                RAWINPUTDEVICE_FLAGS(0)
            }
        } else {
            RIDEV_REMOVE
        },
        hwndTarget: target.unwrap_or_default(),
    };
    unsafe { RegisterRawInputDevices(&[device], size_of::<RAWINPUTDEVICE>() as u32) }
}
pub(super) struct Listener {
    alt: bool,
}
impl Listener {
    pub fn prepare(owner: HWND, needed: bool) -> Result<Option<Self>> {
        if !needed {
            return Ok(None);
        }
        register(6, Some(owner), true)?;
        Ok(Some(Self { alt: false }))
    }
}
impl Drop for Listener {
    fn drop(&mut self) {
        let _ = register(6, None, false);
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        let _ = register(2, None, false);
        unsafe {
            let _ = DestroyWindow(self.window);
        }
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_ERASEBKGND => LRESULT(1),
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut ps);
                let mut area = RECT::default();
                if !dc.is_invalid()
                    && GetClientRect(hwnd, &mut area).is_ok()
                    && area.right > 0
                    && area.bottom > 0
                {
                    let _ = access(|app| app.render(dc, area, None));
                }
                let _ = EndPaint(hwnd, &ps);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, w, l),
        }
    }
}

pub(super) fn register_class(instance: HINSTANCE) -> Result<()> {
    let wc = WNDCLASSW {
        lpszClassName: CLASS,
        hInstance: instance,
        lpfnWndProc: Some(proc),
        ..Default::default()
    };
    if unsafe { RegisterClassW(&wc) } == 0 {
        return Err(Error::from_thread().into());
    }
    Ok(())
}

impl Overlay {
    pub fn create(owner: HWND) -> Result<Self> {
        let (scale, game) = access(|app| {
            (
                app.view.layout.scale,
                app.game_target.as_ref().map(GameWindow::handle),
            )
        })
        .ok_or("预览窗口不可用")?;
        unsafe {
            let mut rect = RECT::default();
            GetWindowRect(game.unwrap_or(owner), &mut rect)?;
            let scale = if let Some(target) = game {
                (GetDpiForWindow(target) as f32 / 96.)
                    .min((rect.right - rect.left) as f32 / OVERLAY_WIDTH as f32)
                    .min((rect.bottom - rect.top) as f32 / OVERLAY_HEIGHT as f32)
                    .max(0.5)
            } else {
                scale
            };
            let width = (OVERLAY_WIDTH as f32 * scale).round() as i32;
            let height = (OVERLAY_HEIGHT as f32 * scale).round() as i32;
            let window = CreateWindowExW(
                WS_EX_TRANSPARENT
                    | WS_EX_NOACTIVATE
                    | WS_EX_TOOLWINDOW
                    | WS_EX_LAYERED
                    | if game.is_some() {
                        WS_EX_TOPMOST
                    } else {
                        WINDOW_EX_STYLE(0)
                    },
                CLASS,
                w!(""),
                WS_POPUP,
                (rect.left + rect.right - width) / 2,
                (rect.top + rect.bottom - height) / 2,
                width,
                height,
                game.is_none().then_some(owner),
                None,
                Some(HINSTANCE(GetModuleHandleW(None)?.0)),
                None,
            )?;
            let overlay = Self { window };
            SetLayeredWindowAttributes(window, COLORREF(0xff00ff), 248, LWA_COLORKEY | LWA_ALPHA)?;
            register(2, Some(owner), game.is_some())?;
            Ok(overlay)
        }
    }
    pub fn show(&self) {
        unsafe {
            let _ = ShowWindow(self.window, SW_SHOWNOACTIVATE);
            let _ = UpdateWindow(self.window);
        }
    }
}

fn target_valid(owner: HWND) -> bool {
    access(|app| {
        app.game_target.as_ref().map_or_else(
            || unsafe { GetForegroundWindow() == owner },
            Input::foreground,
        )
    }) == Some(true)
}
pub(super) fn watch(owner: HWND) {
    if !target_valid(owner) || unsafe { GetAsyncKeyState(VK_LMENU.0 as i32) >= 0 } {
        finish(owner, false)
    }
}
fn keyboard(owner: HWND, key: RAWKEYBOARD) {
    if key.VKey == 0xff {
        return;
    }
    let down = key.Flags & 1 == 0;
    let left = key.VKey == VK_LMENU.0 || (key.VKey == 0x12 && key.Flags & 2 == 0);
    if !left {
        if down && access(|app| app.game_target.is_some()) == Some(true) {
            finish(owner, false)
        }
        return;
    }
    let changed = access(|app| {
        app.listener
            .as_mut()
            .is_some_and(|listener| std::mem::replace(&mut listener.alt, down) != down)
    });
    if changed != Some(true) {
        return;
    }
    if !down {
        if access(|app| app.game_target.is_some()) == Some(true) {
            finish(owner, true)
        }
        return;
    }
    if unsafe { GetForegroundWindow() } == owner
        || access(|app| app.modal || app.sender.busy() || app.overlay.is_some()) != Some(false)
    {
        return;
    }
    if let Ok(target) = GameWindow::verify() {
        access(|app| {
            app.cancel_pending(owner);
            app.game_target = Some(target);
        });
        unsafe {
            if SetTimer(Some(owner), HOLD, 1000, None) == 0
                || SetTimer(Some(owner), WATCH, 60, None) == 0
            {
                finish(owner, false)
            }
        }
    }
}
pub(super) fn begin(owner: HWND) {
    unsafe {
        let _ = KillTimer(Some(owner), HOLD);
        if !target_valid(owner)
            || GetAsyncKeyState(VK_LMENU.0 as i32) >= 0
            || [VK_CONTROL, VK_SHIFT, VK_LWIN, VK_RWIN]
                .iter()
                .any(|vk| GetAsyncKeyState(vk.0 as i32) < 0)
        {
            finish(owner, false);
            return;
        }
    }
    if active()
        || access(|app| {
            app.modal
                || app.sender.busy()
                || app.local.as_ref().is_some_and(|local| !local.wheel.enabled)
        }) != Some(false)
    {
        return;
    }
    if let Ok(overlay) = Overlay::create(owner) {
        access(|app| app.reset_wheel());
        overlay.show();
        access(|app| app.overlay = Some(overlay));
        if !target_valid(owner) {
            finish(owner, false)
        }
    } else {
        finish(owner, false);
        access(|app| app.view.status = "轮盘窗口创建失败，请检查鼠标输入设备。".into());
    }
}

pub(super) fn active() -> bool {
    access(|app| app.overlay.is_some()) == Some(true)
}

pub(super) fn finish(owner: HWND, confirm: bool) {
    unsafe {
        let _ = KillTimer(Some(owner), HOLD);
        let _ = KillTimer(Some(owner), WATCH);
    }
    let accept = confirm && target_valid(owner);
    access(|app| app.game_target = None);
    let Some(overlay) = access(|app| app.overlay.take()).flatten() else {
        return;
    };
    drop(overlay);
    access(|app| {
        if accept {
            app.apply_selection();
        }
        app.reset_wheel();
    });
    refresh(owner);
}

pub(super) fn input(owner: HWND, l: LPARAM) {
    if !active() && access(|app| app.listener.is_some()) != Some(true) {
        return;
    }
    let mut packet = RAWINPUT::default();
    let mut size = size_of::<RAWINPUT>() as u32;
    let read = unsafe {
        GetRawInputData(
            HRAWINPUT(l.0 as _),
            RID_INPUT,
            Some((&raw mut packet).cast()),
            &mut size,
            size_of::<RAWINPUTHEADER>() as u32,
        )
    };
    if read != u32::MAX
        && read >= (size_of::<RAWINPUTHEADER>() + size_of::<RAWKEYBOARD>()) as u32
        && packet.header.dwType == RIM_TYPEKEYBOARD.0
    {
        keyboard(owner, unsafe { packet.data.keyboard });
        return;
    }
    if read == u32::MAX
        || read < (size_of::<RAWINPUTHEADER>() + size_of::<RAWMOUSE>()) as u32
        || packet.header.dwType != RIM_TYPEMOUSE.0
        || !active()
        || !target_valid(owner)
    {
        return;
    }
    // SAFETY: device type and minimum size were checked before reading the union.
    let mouse = unsafe { packet.data.mouse };
    if mouse.usFlags.0 & MOUSE_MOVE_ABSOLUTE.0 != 0 {
        return;
    }
    let buttons = unsafe { mouse.Anonymous.Anonymous.usButtonFlags as u32 };
    let repaint = access(|app| {
        let draft = &mut app.view.wheel;
        let prev = draft.hover;
        draft.move_by(mouse.lLastX as f32, mouse.lLastY as f32);
        let click = buttons & (RI_MOUSE_LEFT_BUTTON_DOWN | RI_MOUSE_RIGHT_BUTTON_DOWN) != 0;
        if click {
            draft.click(&app.view.session, buttons & RI_MOUSE_LEFT_BUTTON_DOWN != 0)
        }
        (click || prev != draft.hover).then_some(app.overlay.as_ref()?.window)
    });
    if let Some(window) = repaint.flatten() {
        unsafe {
            let _ = InvalidateRect(Some(window), None, false);
        }
    }
}
