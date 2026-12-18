//! Main-window shortcuts only. Nested dialogs have their own message loops.
use super::*;
use management::Action;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

pub(super) fn dispatch(hwnd: HWND, event: &MSG) -> Result<bool> {
    let key = VIRTUAL_KEY(event.wParam.0 as u16);
    if event.message != WM_KEYDOWN && !(event.message == WM_SYSKEYDOWN && key == VK_F10) {
        return Ok(false);
    }
    let down = |vk: VIRTUAL_KEY| unsafe { GetKeyState(vk.0 as i32) < 0 };
    if down(VK_MENU) {
        return Ok(false);
    }
    handle(
        hwnd,
        event.hwnd,
        key,
        down(VK_CONTROL),
        down(VK_SHIFT),
        event.lParam.0 & (1 << 30) != 0,
    )
}

pub(super) fn find(hwnd: HWND) -> Result<bool> {
    handle(hwnd, hwnd, VK_F, true, false, false)
}

pub(super) fn handle(
    hwnd: HWND,
    source: HWND,
    key: VIRTUAL_KEY,
    ctrl: bool,
    shift: bool,
    repeat: bool,
) -> Result<bool> {
    let Some(edit) = access(|app| (!app.modal).then_some(app.edit)).flatten() else {
        return Ok(false);
    };
    if source != hwnd && source != edit {
        return Ok(false);
    }
    if repeat && matches!(key, VK_RETURN | VK_ESCAPE) {
        return Ok(true);
    }
    if ctrl && (key == VK_F || key == VK_A && source == edit) {
        unsafe {
            if source != edit {
                let _ = SetFocus(Some(edit));
            }
            SendMessageW(edit, 0xb1, Some(WPARAM(0)), Some(LPARAM(-1))); // EM_SETSEL
        }
    } else if source == edit {
        unsafe {
            match key {
                VK_RETURN => {
                    let _ = SetFocus(Some(hwnd));
                    access(|app| app.view.navigate(Navigation::Home, false));
                }
                VK_ESCAPE if GetWindowTextLengthW(edit) > 0 => SetWindowTextW(edit, w!(""))?,
                VK_ESCAPE => {
                    let _ = SetFocus(Some(hwnd));
                }
                _ => return Ok(false),
            }
        }
    } else {
        let Some(command) = access(|app| command(&app.view, key, ctrl, shift, repeat)).flatten()
        else {
            return Ok(false);
        };
        if let Command::Manage(action) = command {
            access(|app| app.cancel_pending(hwnd));
            management::run(hwnd, action);
            return Ok(true);
        }
        access(|app| match command {
            Command::Move(movement) => app.view.navigate(movement, shift),
            Command::SelectAll => app.view.mark_all(),
            Command::ClearMarks => app.view.marked.clear(),
            Command::ClearFocus => app.view.clear_focus(),
            Command::ApplyWheel => app.apply_selection(),
            Command::CancelWheel => app.reset_wheel(),
            Command::Ignore | Command::Manage(_) => (),
        });
    }
    access(|app| app.cancel_pending(hwnd));
    refresh(hwnd);
    Ok(true)
}

enum Command {
    Move(Navigation),
    SelectAll,
    ClearMarks,
    ClearFocus,
    ApplyWheel,
    CancelWheel,
    Manage(Action),
    Ignore,
}

fn command(
    view: &View,
    key: VIRTUAL_KEY,
    ctrl: bool,
    shift: bool,
    repeat: bool,
) -> Option<Command> {
    let wheel = view.wheel.sorting || view.wheel.hover.is_some();
    let row = view.focused_row();
    Some(match key {
        VK_UP => Command::Move(Navigation::Up),
        VK_DOWN => Command::Move(Navigation::Down),
        VK_PRIOR => Command::Move(Navigation::PageUp),
        VK_NEXT => Command::Move(Navigation::PageDown),
        VK_HOME => Command::Move(Navigation::Home),
        VK_END => Command::Move(Navigation::End),
        VK_RETURN if wheel => Command::ApplyWheel,
        VK_ESCAPE if wheel => Command::CancelWheel,
        VK_ESCAPE if !view.marked.is_empty() => Command::ClearMarks,
        VK_ESCAPE => Command::ClearFocus,
        _ if !view.local => return None,
        VK_A if ctrl => Command::SelectAll,
        VK_N if ctrl && !repeat => Command::Manage(Action::Editor(Editor::Message(None))),
        _ if ctrl => return None,
        VK_SPACE | VK_DELETE | VK_F2 | VK_APPS | VK_F10 if repeat => Command::Ignore,
        VK_RETURN | VK_F2 => Command::Manage(Action::Editor(Editor::Message(Some(row?)))),
        VK_SPACE => Command::Manage(Action::Mark(
            row.or_else(|| view.rows.get(view.top).copied())?,
        )),
        VK_DELETE if !shift => Command::Manage(Action::Delete(if view.marked.is_empty() {
            vec![row?]
        } else {
            view.marked.iter().copied().collect()
        })),
        VK_APPS | VK_F10 if (key == VK_APPS || shift) && !view.rows.is_empty() => {
            Command::Manage(Action::Context)
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheel_and_readonly_guards_take_priority_over_editing() -> Result<()> {
        let mut view = model(samples(12))?;
        view.navigate(Navigation::Home, true);
        assert_eq!(view.focused_row(), Some(0));
        assert!(view.marked.is_empty());
        for key in [VK_RETURN, VK_F2, VK_SPACE, VK_DELETE, VK_APPS, VK_N, VK_A] {
            assert!(command(&view, key, matches!(key, VK_N | VK_A), false, false).is_none());
        }
        view.local = true;
        view.wheel.hover = Some(0);
        assert!(matches!(
            command(&view, VK_RETURN, false, false, false),
            Some(Command::ApplyWheel)
        ));
        view.navigate(Navigation::Down, false);
        assert!(matches!(
            command(&view, VK_RETURN, false, false, false),
            Some(Command::Manage(Action::Editor(Editor::Message(Some(1)))))
        ));
        view.toggle_mark(3);
        view.wheel.sorting = true;
        assert!(matches!(
            command(&view, VK_ESCAPE, false, false, false),
            Some(Command::CancelWheel)
        ));
        assert!(matches!(
            command(&view, VK_RETURN, false, false, false),
            Some(Command::ApplyWheel)
        ));
        assert!(matches!(
            command(&view, VK_F10, false, true, false),
            Some(Command::Manage(Action::Context))
        ));
        Ok(())
    }

    #[test]
    #[ignore = "requires its own native window and temporary library"]
    fn native_list_navigation() -> Result<()> {
        use vtt_core::Change;
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("messages.json");
        let initial = serde_json::to_vec(&samples(96))?;
        fs::write(&file, &initial)?;
        let (view, local) = Local::open(dir.path().into())?;
        let owner = create(view, Some(local))?;
        let edit = access(|app| {
            app.view.filter = "team".into();
            app.view.search(String::new());
            app.edit
        })
        .unwrap();
        let key = |vk, shift| handle(owner, owner, vk, false, shift, false);
        for vk in [VK_DELETE, VK_END, VK_SPACE, VK_DOWN] {
            assert!(!handle(owner, edit, vk, false, false, false)?);
        }
        assert!(handle(owner, edit, VK_RETURN, false, false, false)?);
        assert!(key(VK_DOWN, false)?);
        assert!(key(VK_SPACE, false)?);
        assert!(handle(owner, owner, VK_SPACE, false, false, true)?);
        assert!(key(VK_DOWN, true)?);
        assert!(key(VK_DOWN, true)?);
        let layout = access(|app| {
            assert_eq!(app.view.marked, [4, 8, 12].into());
            assert!(matches!(command(&app.view,VK_DELETE,false,false,false),
                Some(Command::Manage(Action::Delete(rows))) if rows == [4,8,12]));
            app.view.layout
        })
        .unwrap();
        assert!(key(VK_ESCAPE, false)?);
        for (modifiers, slot) in [(8, 2), (4, 5)] {
            let point = LPARAM(
                ((layout.pixels(ROW_Y + slot as f32 * layout.row_height + 4.) as isize) << 16)
                    | layout.pixels(205.) as isize,
            );
            let flags = WPARAM(modifiers);
            assert!(
                access(|app| matches!(
                    management::hit(app, WM_LBUTTONDOWN, flags, point),
                    Some(Action::Mark(_) | Action::Range(_))
                ))
                .unwrap()
            );
            unsafe {
                SendMessageW(owner, WM_LBUTTONDOWN, Some(flags), Some(point));
            }
        }
        access(|app| {
            assert_eq!(app.view.marked, [8, 12, 16, 20].into());
            assert_eq!(app.view.focused_row(), Some(20));
            assert_eq!(app.view.session.preview(2), [0, 1]);
        });
        assert_eq!(fs::read(&file)?, initial);
        assert!(key(VK_ESCAPE, false)?);
        assert!(key(VK_END, false)?);
        access(|app| -> Result<()> {
            assert!(matches!(command(&app.view,VK_DELETE,false,false,false),
                Some(Command::Manage(Action::Delete(rows))) if rows == [92]));
            let original = app.view.session.library().messages[92].clone();
            app.change(Change::Swap(92, 88))?;
            assert_eq!(app.view.focused_row(), Some(88));
            assert_eq!(app.view.session.library().messages[88], original);
            app.change(Change::Delete(vec![88]))?;
            assert_eq!(app.view.focused_row(), None);
            assert!(command(&app.view, VK_DELETE, false, false, false).is_none());
            Ok(())
        })
        .unwrap()?;
        unsafe {
            DestroyWindow(owner)?;
        }
        DESKTOP.with(|state| state.borrow_mut().take());
        assert_eq!(
            vtt_storage::read_library(&fs::read(file)?)?
                .0
                .messages
                .len(),
            95
        );
        Ok(())
    }
}
