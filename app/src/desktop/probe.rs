//! Off-screen drawing exercises the same renderer as WM_PAINT. No user files,
//! global input hooks or key injection are needed.
use super::*;
use serde_json::json;
use std::io::Write;
use vtt_platform::{handles, memory, private_working_set, process_age_ms};

struct Bitmap {
    width: i32,
    height: i32,
    layout: Layout,
    dc: HDC,
    image: HBITMAP,
    previous: HGDIOBJ,
    bits: *mut std::ffi::c_void,
}
impl Bitmap {
    fn new(width: i32, height: i32, dpi: u32) -> Result<Self> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        unsafe {
            let mut bits = std::ptr::null_mut();
            let image = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
            let dc = CreateCompatibleDC(None);
            let previous = SelectObject(dc, image.into());
            let bitmap = Self {
                width,
                height,
                layout: Layout::new(width, height, dpi),
                dc,
                image,
                previous,
                bits,
            };
            if previous.is_invalid() || bits.is_null() {
                return Err(Error::from_thread().into());
            }
            Ok(bitmap)
        }
    }

    fn render(&self) -> Result<()> {
        let bounds = RECT {
            right: self.width,
            bottom: self.height,
            ..Default::default()
        };
        access(|app| app.render(self.dc, bounds, Some(self.layout)))
            .ok_or("预览窗口未初始化")??;
        Ok(())
    }

    fn save(&self, path: &Path) -> Result<()> {
        let size = (self.width * self.height * 4) as usize;
        let mut out = fs::File::create_new(path)?;
        out.write_all(b"BM")?;
        for field in [
            size as i32 + 54,
            0,
            54,
            40,
            self.width,
            -self.height,
            32 << 16 | 1,
            0,
            size as i32,
            0,
            0,
            0,
            0,
        ] {
            out.write_all(&field.to_le_bytes())?;
        }
        // SAFETY: a top-down 32 bpp DIB has width*4 byte aligned rows.
        unsafe {
            let _ = GdiFlush();
            out.write_all(std::slice::from_raw_parts(self.bits.cast::<u8>(), size))?;
        }
        Ok(())
    }
}

impl Drop for Bitmap {
    fn drop(&mut self) {
        unsafe {
            let _ = SelectObject(self.dc, self.previous);
            let _ = DeleteObject(self.image.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

#[cfg(test)]
pub(super) fn capture_dialog(hwnd: HWND, path: Option<&Path>) -> Result<(COLORREF, COLORREF)> {
    unsafe {
        let mut bounds = RECT::default();
        GetClientRect(hwnd, &mut bounds)?;
        let bitmap = Bitmap::new(bounds.right, bounds.bottom, GetDpiForWindow(hwnd))?;
        // WM_PRINT positions children relative to the outer window frame.
        let mut frame = RECT::default();
        let mut origin = POINT::default();
        GetWindowRect(hwnd, &mut frame)?;
        ClientToScreen(hwnd, &mut origin).ok()?;
        SendMessageW(hwnd, WM_ERASEBKGND, Some(WPARAM(bitmap.dc.0 as _)), None);
        let _ = SetViewportOrgEx(bitmap.dc, frame.left - origin.x, frame.top - origin.y, None);
        SendMessageW(
            hwnd,
            WM_PRINT,
            Some(WPARAM(bitmap.dc.0 as _)),
            Some(LPARAM(
                (PRF_CLIENT | PRF_CHILDREN | PRF_ERASEBKGND) as isize,
            )),
        );
        let _ = SetViewportOrgEx(bitmap.dc, 0, 0, None);
        if let Some(path) = path {
            bitmap.save(path)?;
        }
        let id = SendMessageW(hwnd, DM_GETDEFID, None, None).0 as i32 & 0xffff;
        let mut button = RECT::default();
        GetWindowRect(GetDlgItem(Some(hwnd), id)?, &mut button)?;
        Ok((
            GetPixel(bitmap.dc, 2, 2),
            GetPixel(
                bitmap.dc,
                button.left - origin.x + 6,
                button.top - origin.y + 6,
            ),
        ))
    }
}

#[cfg(test)]
pub(super) fn capture_search(layout: Layout, name: &str) -> Result<()> {
    let bitmap = Bitmap::new(
        layout.pixels(layout.width),
        layout.pixels(layout.height),
        (96. * layout.scale).round() as u32,
    )?;
    bitmap.render()?;
    let actions = access(|app| app.view.empty_search(layout))
        .flatten()
        .ok_or("缺少空搜索结果")?;
    for bounds in [Some(actions.clear), actions.all].into_iter().flatten() {
        let x = layout.pixels(bounds[0] + 5.);
        let y = layout.pixels(bounds[1] + 5.);
        assert_ne!(
            unsafe { GetPixel(bitmap.dc, x, y) },
            theme::color(palette::BG)
        );
    }
    if let Some(dir) = env::var_os("VTT_DIALOG_SNAPSHOTS") {
        bitmap.save(&Path::new(&dir).join(name))?;
    }
    Ok(())
}

pub(super) fn snapshot(path: &Path, dimensions: &[std::ffi::OsString]) -> Result<()> {
    let (width, height, dpi) = match dimensions {
        [] => (WIDTH, HEIGHT, 96),
        [w, h, d] => (
            w.to_str().ok_or("宽度无效")?.parse()?,
            h.to_str().ok_or("高度无效")?.parse()?,
            d.to_str().ok_or("DPI 无效")?.parse()?,
        ),
        _ => return Err("请同时指定宽度、高度和 DPI。".into()),
    };
    if !(640..=4096).contains(&width)
        || !(480..=4096).contains(&height)
        || !(72..=384).contains(&dpi)
    {
        return Err("无效的预览尺寸或 DPI。".into());
    }
    let bitmap = Bitmap::new(width, height, dpi)?;
    access(|app| {
        app.view.local = true;
        app.view.resize(bitmap.layout);
        app.view.focus_row(2, false);
        app.view.focus_row(4, true);
        app.view.status = "↑ ↓ 移动焦点，空格勾选，Shift 连选，Enter 编辑。".into();
    });
    bitmap.render()?;
    bitmap.save(path)
}

pub(super) fn run(hwnd: HWND, path: &Path, start: Instant, mode: &str) -> Result<()> {
    let startup = start.elapsed().as_secs_f64() * 1000.;
    let from_creation = process_age_ms()?;
    let tray = access(|app| app.tray.is_some()).unwrap_or(false);
    let (working_set, commit) = memory()?;
    let hidden_private = private_working_set();
    let timer = Instant::now();
    let bitmap = Bitmap::new(WIDTH, HEIGHT, 96)?;
    bitmap.render()?;
    let render = timer.elapsed().as_secs_f64() * 1000.;
    let rendered_private = private_working_set();
    let edit = access(|app| app.edit).ok_or("搜索框未初始化")?;
    let timer = Instant::now();
    let large = model(samples(20_000))?;
    access(|app| {
        let layout = app.view.layout;
        app.view = large;
        app.view.resize(layout);
    });
    bitmap.render()?;
    let load = timer.elapsed().as_secs_f64() * 1000.;
    let list_private = private_working_set();
    let timer = Instant::now();
    unsafe {
        SetWindowTextW(edit, w!("一起进"))?;
    }
    let search = timer.elapsed().as_secs_f64() * 1000.;
    let matches = access(|app| app.view.rows.len());
    unsafe {
        SetWindowTextW(edit, w!(""))?;
    }
    let search_private = private_working_set();
    let focus_before = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetFocus() };
    let layout = access(|app| app.view.layout).ok_or("缺少窗口布局")?;
    let click = |x: f32, y: f32| {
        let scale = layout.scale;
        let point = LPARAM(((y * scale) as isize) << 16 | (x * scale) as isize);
        unsafe {
            SendMessageW(hwnd, WM_LBUTTONDOWN, None, Some(point));
        }
    };
    click(layout.cx, layout.cy - 125.);
    let click_private = private_working_set();
    click(layout.cx + 119., layout.cy - 39.);
    let draft = access(|app| {
        app.view
            .wheel
            .selection(&app.view.session)
            .map(|ids| app.view.session.draft_preview(ids))
    });
    bitmap.render()?;
    click(layout.apply[0] + 5., layout.apply[1] + 5.);
    let mut actual = Vec::new();
    for _ in 0..5 {
        if let Some(row) = access(|app| app.view.session.preview(1).first().copied()).flatten() {
            actual.push(row);
        }
        click(layout.next[0] + 5., layout.next[1] + 5.);
    }
    let wheel_ok = draft.flatten().as_ref() == Some(&actual) && actual == [0, 1, 4, 5, 8];
    let focus_unchanged =
        focus_before == unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetFocus() };
    let mut stress = None;
    let overlay_ok = if mode == "--startup-check" {
        let before = unsafe { GetForegroundWindow() };
        let show_once = || -> Result<bool> {
            let popup = overlay::Overlay::create(hwnd)?;
            unsafe {
                SetWindowPos(
                    popup.window,
                    None,
                    -30000,
                    -30000,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER,
                )?;
            }
            popup.show();
            Ok(unsafe {
                IsWindowVisible(popup.window).as_bool() && GetForegroundWindow() == before
            })
        };
        let mut ok = show_once()?;
        for _ in 0..9 {
            ok &= show_once()?;
        }
        let initial = handles()?;
        for _ in 0..50 {
            ok &= show_once()?;
        }
        let middle = handles()?;
        for _ in 0..50 {
            ok &= show_once()?;
        }
        let final_count = handles()?;
        stress = Some(
            json!({"warmup":10,"iterations":100,"initial":initial,"middle":middle,"final":final_count}),
        );
        ok
    } else {
        true
    };
    let (after, after_commit) = memory()?;
    let loaded_private = private_working_set();
    drop(bitmap);
    unsafe {
        SendMessageW(hwnd, WM_TIMER, Some(WPARAM(FREE_RENDERER)), None);
    }
    let released = access(|app| app.paint.is_none()) == Some(true);
    // Simulate TaskbarCreated without restarting Explorer. NIM_MODIFY must
    // still find this icon after the old registration has been dropped.
    let restored = if mode == "--startup-check" {
        let restored = tray::restore(hwnd)
            && access(|app| {
                app.tray
                    .as_mut()
                    .is_some_and(|icon| icon.set_tip("ValorantToxicTamer · 托盘自检"))
            }) == Some(true);
        tray::sync();
        Some(restored)
    } else {
        None
    };
    let passed = tray
        && restored != Some(false)
        && matches == Some(1250)
        && wheel_ok
        && overlay_ok
        && released
        && focus_unchanged;
    let report = json!({
        "passed":passed,"tray":tray,"matches":matches,"wheel":wheel_ok,"rows":actual,
        "focus_unchanged":focus_unchanged, "tray_restored":restored,
        "overlay_no_activate":(mode=="--startup-check").then_some(overlay_ok),
        "process_start_ms":from_creation,"overlay_handles":stress,"renderer_released":released,
        "list_private_ws":list_private,"search_private_ws":search_private,"click_private_ws":click_private,
        "hidden_private_ws":hidden_private,"rendered_private_ws":rendered_private,"loaded_private_ws":loaded_private,"released_private_ws":private_working_set(),
        "startup_ms":startup,"first_frame_ms":render,"load_20000_ms":load,"search_ms":search,
        "working_set":working_set,"private_commit":commit,"loaded_working_set":after,"loaded_private_commit":after_commit
    });
    serde_json::to_writer_pretty(fs::File::create_new(path)?, &report)?;
    if !passed {
        return Err("原生预览自检未通过".into());
    }
    Ok(())
}
