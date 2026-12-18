//! Keep the frame in physical monitor coordinates. Only the client area
//! enters Layout, so title bar and taskbar sizes never offset a click.
use super::*;

pub(super) fn style() -> WINDOW_STYLE {
    WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN
}

fn dpi(hwnd: HWND) -> u32 {
    match unsafe { GetDpiForWindow(hwnd) } {
        0 => unsafe { GetDpiForSystem() }.max(96),
        value => value,
    }
}

fn work_area(monitor: HMONITOR) -> windows::core::Result<RECT> {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        GetMonitorInfoW(monitor, &mut info).ok()?;
    }
    Ok(info.rcWork)
}

fn size(hwnd: HWND, ratio: f32) -> windows::core::Result<RECT> {
    let dpi = dpi(hwnd);
    let work = work_area(unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) })?;
    let mut border = RECT::default();
    unsafe {
        AdjustWindowRectExForDpi(&mut border, style(), false, WINDOW_EX_STYLE::default(), dpi)?;
    }
    let (bw, bh) = (border.right - border.left, border.bottom - border.top);
    let (w, h) = (work.right - work.left, work.bottom - work.top);
    let fit = ((w - bw - 16) as f32 / WIDTH as f32).min((h - bh - 16) as f32 / HEIGHT as f32);
    let factor = (dpi as f32 / 96.).min(fit).max(0.1) * ratio;
    let width = (WIDTH as f32 * factor).round() as i32 + bw;
    let height = (HEIGHT as f32 * factor).round() as i32 + bh;
    let left = work.left + (w - width) / 2;
    let top = work.top + (h - height) / 2;
    Ok(RECT {
        left,
        top,
        right: left + width,
        bottom: top + height,
    })
}

pub(super) fn minimum(hwnd: HWND, info: &mut MINMAXINFO) {
    if let Ok(rect) = size(hwnd, 0.8) {
        info.ptMinTrackSize.x = rect.right - rect.left;
        info.ptMinTrackSize.y = rect.bottom - rect.top;
    }
}

fn place(hwnd: HWND, bounds: RECT) -> windows::core::Result<()> {
    unsafe {
        SetWindowPos(
            hwnd,
            None,
            bounds.left,
            bounds.top,
            bounds.right - bounds.left,
            bounds.bottom - bounds.top,
            SWP_NOACTIVATE | SWP_NOZORDER,
        )
    }
}

fn client(hwnd: HWND, dpi: u32) -> windows::core::Result<Layout> {
    let mut area = RECT::default();
    unsafe {
        GetClientRect(hwnd, &mut area)?;
    }
    Ok(Layout::new(area.right, area.bottom, dpi))
}

pub(super) fn initial(hwnd: HWND) -> windows::core::Result<Layout> {
    place(hwnd, size(hwnd, 1.)?)?;
    client(hwnd, dpi(hwnd))
}

pub(super) fn font(layout: Layout) -> windows::core::Result<HFONT> {
    let font = unsafe {
        CreateFontW(
            -layout.pixels(16.).max(1),
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            DEFAULT_QUALITY,
            0,
            w!("Microsoft YaHei UI"),
        )
    };
    if font.is_invalid() {
        return Err(Error::from_thread());
    }
    Ok(font)
}

pub(super) fn resize(hwnd: HWND) -> windows::core::Result<()> {
    resize_at(hwnd, dpi(hwnd))
}

fn resize_at(hwnd: HWND, dpi: u32) -> windows::core::Result<()> {
    let layout = client(hwnd, dpi)?;
    let Some((edit, old)) = access(|app| (app.edit, app.view.layout)) else {
        return Ok(());
    };
    if layout == old {
        return Ok(());
    }
    let [x, y, width, height] = layout.search_pixels();
    // Moving an EDIT control can synchronously call its parent.
    unsafe {
        if old.search_pixels() != layout.search_pixels() {
            SetWindowPos(
                edit,
                None,
                x,
                y,
                width,
                height,
                SWP_NOACTIVATE | SWP_NOZORDER,
            )?;
        }
        if old.pixels(16.) != layout.pixels(16.) {
            let next = font(layout)?;
            SendMessageW(
                edit,
                WM_SETFONT,
                Some(WPARAM(next.0 as usize)),
                Some(LPARAM(1)),
            );
            if let Some(previous) = access(|app| std::mem::replace(&mut app.font, next)) {
                let _ = DeleteObject(previous.into());
            }
        }
    }
    access(|app| app.view.resize(layout));
    unsafe {
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
    Ok(())
}

pub(super) fn dpi_changed(hwnd: HWND, new_dpi: u32, mut rect: RECT) -> windows::core::Result<()> {
    if !unsafe { IsZoomed(hwnd) }.as_bool() {
        let work = work_area(unsafe { MonitorFromRect(&rect, MONITOR_DEFAULTTONEAREST) })?;
        let width = (rect.right - rect.left).min(work.right - work.left);
        let height = (rect.bottom - rect.top).min(work.bottom - work.top);
        rect.left = rect.left.clamp(work.left, work.right - width);
        rect.top = rect.top.clamp(work.top, work.bottom - height);
        rect.right = rect.left + width;
        rect.bottom = rect.top + height;
    }
    place(hwnd, rect)?;
    resize_at(hwnd, new_dpi)
}

#[cfg(test)]
mod tests {
    use super::*;
    use vtt_platform::handles;

    fn check_edit(hwnd: HWND, edit: HWND, layout: Layout) -> Result<()> {
        let mut origin = POINT::default();
        let mut bounds = RECT::default();
        unsafe {
            ClientToScreen(hwnd, &mut origin).ok()?;
            GetWindowRect(edit, &mut bounds)?;
            let font = SendMessageW(edit, WM_GETFONT, None, None);
            assert_eq!(font.0, access(|app| app.font.0 as isize).unwrap());
            let mut info = LOGFONTW::default();
            let length = size_of::<LOGFONTW>() as i32;
            assert_eq!(
                GetObjectW(HGDIOBJ(font.0 as _), length, Some((&raw mut info).cast())),
                length
            );
            assert_eq!(info.lfHeight, -layout.pixels(16.));
        }
        let actual = [
            bounds.left - origin.x,
            bounds.top - origin.y,
            bounds.right - bounds.left,
            bounds.bottom - bounds.top,
        ];
        assert_eq!(actual, layout.search_pixels());
        Ok(())
    }

    #[test]
    #[ignore = "creates an isolated hidden native window"]
    fn native_window_layout() -> Result<()> {
        let dir = tempfile::tempdir()?;
        fs::write(
            dir.path().join("messages.json"),
            serde_json::to_vec(&samples(1024))?,
        )?;
        let (view, local) = Local::open(dir.path().into())?;
        let hwnd = create(view, Some(local))?;
        let edit = access(|app| app.edit).unwrap();
        let start = access(|app| {
            app.view.filter = "team".into();
            app.view.session.advance();
            app.view.session.preview(5)
        })
        .unwrap();
        unsafe {
            SetWindowTextW(edit, w!("一起进"))?;
        }
        access(|app| {
            assert_eq!(app.view.rows.len(), 64);
            app.view.marked.insert(0);
            app.view.scroll(isize::MAX);
        });
        let update = |width: i32, height: i32, requested: u32| -> Result<()> {
            unsafe {
                SetWindowPos(
                    hwnd,
                    None,
                    0,
                    0,
                    width,
                    height,
                    SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOMOVE,
                )?;
                assert_eq!(
                    access(|app| app.view.layout).unwrap(),
                    client(hwnd, dpi(hwnd))?
                );
                let mut bounds = RECT::default();
                GetWindowRect(hwnd, &mut bounds)?;
                SendMessageW(
                    hwnd,
                    WM_DPICHANGED,
                    Some(WPARAM(requested as usize * 0x10001)),
                    Some(LPARAM((&raw const bounds) as isize)),
                );
            }
            let layout = client(hwnd, requested)?;
            check_edit(hwnd, edit, layout)?;
            let row = access(|app| {
                let view = &app.view;
                assert_eq!(view.layout, layout);
                assert_eq!(view.query, "一起进");
                assert_eq!(view.filter, "team");
                assert!(view.marked.contains(&0));
                assert_eq!(view.session.preview(5), start);
                assert!(view.top + layout.rows <= view.rows.len());
                view.rows[view.top + layout.rows - 1]
            })
            .unwrap();
            let px = |x, y| LPARAM(((layout.pixels(y) as isize) << 16) | layout.pixels(x) as isize);
            let last_y = ROW_Y + (layout.rows as f32 - 0.5) * layout.row_height;
            let last = px(47., last_y);
            let right = px(layout.list_width + 20., last_y);
            access(|app| {
                assert!(
                    matches!(management::hit(app,WM_LBUTTONDOWN,WPARAM(0),right),
                    Some(management::Action::Editor(Editor::Message(Some(i)))) if i==row)
                );
                assert!(matches!(
                    management::hit(
                        app,
                        WM_LBUTTONDOWN,
                        WPARAM(0),
                        px(layout.add[0] + 10., layout.add[1] + 10.)
                    ),
                    Some(management::Action::Editor(Editor::Message(None)))
                ));
            });
            unsafe {
                SendMessageW(hwnd, WM_LBUTTONDOWN, None, Some(last));
                assert!(access(|app| app.view.marked.contains(&row)).unwrap());
                SendMessageW(hwnd, WM_LBUTTONDOWN, None, Some(last));
                SendMessageW(
                    hwnd,
                    WM_MOUSEMOVE,
                    None,
                    Some(px(layout.cx, layout.cy - layout.radius + 10.)),
                );
                assert_eq!(access(|app| app.view.wheel.hover), Some(Some(0)));
                assert!(!IsWindowVisible(hwnd).as_bool());
            }
            Ok(())
        };
        let exercise = || -> Result<()> {
            for (width, height, dpi) in [
                (900, 640, 96),
                (1500, 1000, 120),
                (1680, 1120, 144),
                (2048, 1550, 192),
            ] {
                update(width, height, dpi)?;
            }
            Ok(())
        };
        exercise()?;
        let before = handles()?;
        for _ in 0..10 {
            exercise()?;
        }
        let after = handles()?;
        assert_eq!(
            &before[1..],
            &after[1..],
            "GDI or USER handles grew across resizes"
        );
        unsafe {
            DestroyWindow(hwnd)?;
        }
        DESKTOP.with(|state| state.borrow_mut().take());
        Ok(())
    }
}
