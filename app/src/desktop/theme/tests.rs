use super::*;
use vtt_core::Change;
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;

// Intercept the native copy request so the test never changes the clipboard.
unsafe extern "system" fn capture_copy(
    hwnd: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    unsafe {
        if msg == WM_COPY {
            let selection = SendMessageW(hwnd, 0xb0, None, None); // EM_GETSEL
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, selection.0);
            return LRESULT(0);
        }
        DefSubclassProc(hwnd, msg, w, l)
    }
}

fn exercise(owner: HWND, output: Option<&Path>) -> Result<()> {
    unsafe {
        let instance = HINSTANCE(GetModuleHandleW(None)?.0);
        for resource in 101..=108 {
            let editor = match resource {
                101 => Some(Editor::Message(Some(0))),
                102 => Some(Editor::Categories),
                103 => Some(Editor::Settings),
                104 => Some(Editor::Wheel),
                _ => None,
            };
            access(|app| app.editor = editor);
            // The MCP and update dialogs use the isolated test directory.
            // No service is enabled and no online check is started.
            let dialog = CreateDialogParamW(
                Some(instance),
                PCWSTR(resource as _),
                Some(owner),
                match resource {
                    101..=104 => Some(dialogs::proc),
                    105 => Some(dialogs::mcp_proc),
                    107 => Some(update_dialog::procedure),
                    _ => None,
                },
                LPARAM(owner.0 as isize),
            )?;
            if matches!(resource, 106 | 108) {
                install(dialog);
                SetDlgItemTextW(dialog, 10, w!("示例内容"))?;
            }
            let item = |id| GetDlgItem(Some(dialog), id).unwrap();
            assert!(!IsWindowVisible(dialog).as_bool());
            let default_id = || SendMessageW(dialog, DM_GETDEFID, None, None).0 & 0xffff;
            let expected = if resource <= 104 { 1 } else { 2 };
            assert_eq!(default_id(), expected, "dialog {resource}");
            if resource == 105 {
                assert!(IsWindowEnabled(item(26)).as_bool());
                for id in [22, 23, 25] {
                    assert!(!IsWindowEnabled(item(id)).as_bool());
                }
            }
            if resource == 107 {
                use vtt_storage::preferences::{Channel, Preferences};
                let dir = access(|app| app.local.as_ref().unwrap().dir.clone()).unwrap();
                let select = |index| {
                    dialogs::select(dialog, 11, index);
                    SendMessageW(
                        dialog,
                        WM_COMMAND,
                        Some(WPARAM(11 | ((CBN_SELCHANGE as usize) << 16))),
                        Some(LPARAM(item(11).0 as _)),
                    );
                };
                assert_eq!(dialogs::chosen(dialog, 11)?, 0);
                SendMessageW(item(11), WM_MOUSEWHEEL, Some(WPARAM(0xff88 << 16)), None);
                assert_eq!(dialogs::chosen(dialog, 11)?, 0);
                let prefs = Preferences::load(&dir);
                assert_eq!(IsWindowEnabled(item(14)).as_bool(), prefs.invalid);
                if prefs.invalid {
                    SendMessageW(item(14), BM_CLICK, None, None);
                    assert_eq!(Preferences::load(&dir), Preferences::default());
                    assert!(!IsWindowEnabled(item(14)).as_bool());
                }
                select(1);
                assert_eq!(Preferences::load(&dir).channel, Channel::Beta);
                update_dialog::simulate_check(dialog)?;
                assert!(IsWindowEnabled(item(13)).as_bool());
                select(0);
                assert_eq!(Preferences::load(&dir).channel, Channel::Stable);
                assert!(!IsWindowEnabled(item(13)).as_bool());
            }
            if resource == 102 {
                assert_eq!(dialogs::chosen(dialog, 11)?, 1);
                for index in [0, 1] {
                    SendDlgItemMessageW(dialog, 11, CB_SETCURSEL, WPARAM(index), LPARAM(0));
                    SendMessageW(
                        dialog,
                        WM_COMMAND,
                        Some(WPARAM(11 | ((CBN_SELCHANGE as usize) << 16))),
                        Some(LPARAM(item(11).0 as _)),
                    );
                    assert_eq!(IsWindowEnabled(item(3)).as_bool(), index == 1);
                    assert_eq!(IsWindowEnabled(item(4)).as_bool(), index == 1);
                    let mut hint = [0; 128];
                    let n = GetWindowTextW(item(18), &mut hint);
                    assert!(
                        String::from_utf16(&hint[..n as usize])?
                            .contains(&format!("{index} 条消息"))
                    );
                }
            }
            if resource == 103 {
                assert_eq!(GetNextDlgTabItem(dialog, Some(item(11)), false)?, item(12));
                assert!(!dialogs::checked(dialog, 23));
                SendMessageW(item(14), BM_CLICK, None, None);
                assert!(dialogs::checked(dialog, 14));
                assert!(!dialogs::checked(dialog, 15));
                SendMessageW(item(23), BM_CLICK, None, None);
                assert!(dialogs::checked(dialog, 23));
                assert!(dialogs::checked(dialog, 15));
            }
            configure(dialog, false);
            probe::capture_dialog(dialog, None)?;
            configure(dialog, true);
            let path = output.map(|dir| dir.join(format!("dialog-{resource}.bmp")));
            if path.is_some() && resource <= 103 {
                SetWindowPos(
                    dialog,
                    None,
                    -12000,
                    -12000,
                    0,
                    0,
                    SWP_NOSIZE | SWP_NOZORDER | SWP_SHOWWINDOW | SWP_NOACTIVATE,
                )?;
            }
            assert_eq!(
                probe::capture_dialog(dialog, path.as_deref())?,
                (color(BG), color(MINT)),
                "dialog {resource}"
            );
            assert_eq!(default_id(), expected);
            if resource == 103 {
                assert!(dialogs::checked(dialog, 14));
                assert_eq!(GetNextDlgTabItem(dialog, Some(item(11)), false)?, item(12));
                let path = item(19);
                let expected = access(|app| app.local.as_ref().unwrap().dir.clone()).unwrap();
                let expected = windows::core::HSTRING::from(expected.as_os_str());
                let mut text = vec![0; expected.len() + 1];
                let n = GetWindowTextW(path, &mut text);
                assert_eq!(&text[..n as usize], &expected[..]);
                assert_ne!(GetWindowLongW(path, GWL_STYLE) & ES_READONLY, 0);
                assert!(SetWindowSubclass(path, Some(capture_copy), 8, 0).as_bool());
                SendMessageW(
                    dialog,
                    WM_COMMAND,
                    Some(WPARAM(21)),
                    Some(LPARAM(item(21).0 as _)),
                );
                assert_eq!(
                    GetWindowLongPtrW(path, GWLP_USERDATA) as u32,
                    (n as u32) << 16
                );
                let _ = RemoveWindowSubclass(path, Some(capture_copy), 8);
            }
            let mut client = RECT::default();
            GetClientRect(dialog, &mut client)?;
            let mut origin = POINT::default();
            ClientToScreen(dialog, &mut origin).ok()?;
            let mut next = GetWindow(dialog, GW_CHILD);
            while let Ok(child) = next {
                let mut r = RECT::default();
                GetWindowRect(child, &mut r)?;
                assert!(
                    r.right > r.left && r.bottom > r.top,
                    "empty child in dialog {resource}"
                );
                assert!(
                    r.left >= origin.x
                        && r.top >= origin.y
                        && r.right <= origin.x + client.right
                        && r.bottom <= origin.y + client.bottom,
                    "clipped child in dialog {resource}"
                );
                next = GetWindow(child, GW_HWNDNEXT);
            }
            if editor.is_some() {
                // Ask the native dialog manager for the new frame size. Sending
                // WM_DPICHANGED by itself cannot change a monitor's actual DPI.
                let mut frame = RECT::default();
                GetWindowRect(dialog, &mut frame)?;
                let dpi = GetDpiForWindow(dialog) as i32;
                let target = if dpi >= 144 { 96 } else { 144 };
                let mut size = SIZE {
                    cx: frame.right - frame.left,
                    cy: frame.bottom - frame.top,
                };
                let ok = SendMessageW(
                    dialog,
                    WM_GETDPISCALEDSIZE,
                    Some(WPARAM(target as usize)),
                    Some(LPARAM((&raw mut size) as isize)),
                );
                assert_ne!(ok.0, 0);
                assert!(size.cx > 0 && size.cy > 0);
                assert_eq!(size.cx > frame.right - frame.left, target > dpi);
                assert_eq!(size.cy > frame.bottom - frame.top, target > dpi);
            }
            DestroyWindow(dialog)?;
        }
    }
    Ok(())
}

#[test]
#[ignore = "run in a separate process for native window classes and GDI/USER handles"]
fn native_dialog_theme() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (view, local) = Local::open(dir.path().into())?;
    let owner = create(view, Some(local))?;
    access(|app| -> Result<()> {
        app.change(Change::Create(Category {
            id: "team".into(),
            name: "队伍配合".into(),
        }))?;
        app.change(Change::Append(
            "team".into(),
            vec!["一起进，等烟散。".into()],
        ))?;
        app.view.filter = "team".into();
        Ok(())
    })
    .unwrap()?;
    let output = env::var_os("VTT_DIALOG_SNAPSHOTS");
    fs::write(dir.path().join("update_settings.json"), "broken")?;
    exercise(owner, output.as_deref().map(Path::new))?;
    // Warm the hidden-only path too, even when exporting offscreen images.
    exercise(owner, None)?;
    let before = vtt_platform::handles()?;
    for _ in 0..5 {
        exercise(owner, None)?;
    }
    let after = vtt_platform::handles()?;
    assert_eq!(&before[1..], &after[1..], "dialog GDI/USER handles grew");
    unsafe {
        DestroyWindow(owner)?;
    }
    DESKTOP.with(|state| state.borrow_mut().take());
    Ok(())
}
