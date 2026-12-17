//! The worker only reads a snapshot. Committing stays on the owning desktop thread.
use super::*;
use std::{
    io,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::JoinHandle,
};
use vtt_core::{Change, UNCATEGORIZED};
use vtt_storage::Import;
use windows::{Win32::UI::Input::KeyboardAndMouse::EnableWindow, core::HSTRING};

struct State {
    snapshot: Arc<Library>,
    initial: usize,
    cancel: Arc<AtomicBool>,
    worker: Option<JoinHandle<io::Result<Import>>>,
    ready: Option<Import>,
    accepted: Option<(usize, bool)>,
}

thread_local! {static STATE: RefCell<Option<State>> = const { RefCell::new(None) };}

impl Drop for State {
    fn drop(&mut self) {
        // A slow file read must never hold up closing the modal dialog.
        self.cancel.store(true, Ordering::Relaxed);
    }
}

impl State {
    fn start(view: &View, path: PathBuf) -> Result<Self> {
        let snapshot = view.session.snapshot();
        let library = Arc::clone(&snapshot);
        let target = if view.filter == vtt_core::ALL {
            UNCATEGORIZED
        } else {
            &view.filter
        };
        let initial = snapshot
            .categories
            .iter()
            .position(|c| c.id == target)
            .ok_or("目标类别不存在")?;
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let worker = std::thread::Builder::new()
            .name("vtt-import".into())
            .spawn(move || {
                let file = fs::File::open(path)?;
                vtt_storage::import_txt(file, &library, || flag.load(Ordering::Relaxed))
            })?;
        Ok(Self {
            snapshot,
            initial,
            cancel,
            worker: Some(worker),
            ready: None,
            accepted: None,
        })
    }

    fn poll(&mut self, hwnd: HWND) -> Result<()> {
        if !self.worker.as_ref().is_some_and(|job| job.is_finished()) {
            return Ok(());
        }
        let worker = self.worker.take().ok_or("导入任务已结束")?;
        unsafe {
            let _ = KillTimer(Some(hwnd), 1);
        }
        let data = worker.join().map_err(|_| "读取 TXT 的任务意外结束")??;
        let total = data.count(false);
        let title = format!(
            "共 {total} 条，重复 {} 条。以下预览前 {} 条。",
            total - data.count(true),
            total.min(5)
        );
        unsafe {
            SetDlgItemTextW(hwnd, 12, &HSTRING::from(title))?;
        }
        self.ready = Some(data);
        self.render(hwnd)
    }

    fn render(&self, hwnd: HWND) -> Result<()> {
        let Some(data) = &self.ready else {
            return Ok(());
        };
        let skip = dialogs::checked(hwnd, 13);
        let count = data.count(skip);
        let summary = format!("将追加 {count} 条，跳过 {} 条。", data.count(false) - count);
        let mut lines = Vec::new();
        for (i, (text, duplicate)) in data.preview().take(5).enumerate() {
            let label = match (duplicate, skip) {
                (true, true) => "重复，跳过",
                (true, false) => "重复，保留",
                _ => "追加",
            };
            let mut chars = text.chars();
            let mut excerpt: String = chars.by_ref().take(100).collect();
            if chars.next().is_some() {
                excerpt.push('…');
            }
            lines.push(format!("{}  【{label}】 {excerpt}", i + 1));
        }
        unsafe {
            SetDlgItemTextW(hwnd, 10, &HSTRING::from(lines.join("\r\n")))?;
            SetDlgItemTextW(hwnd, 14, &HSTRING::from(summary))?;
            SetDlgItemTextW(hwnd, 1, &HSTRING::from(format!("追加 {count} 条")))?;
            let _ = EnableWindow(GetDlgItem(Some(hwnd), 1)?, count > 0);
        }
        Ok(())
    }

    fn handle(&mut self, hwnd: HWND, msg: u32, w: WPARAM) -> Result<bool> {
        match msg {
            WM_INITDIALOG => {
                theme::install(hwnd);
                dialogs::combo(
                    hwnd,
                    11,
                    self.snapshot.categories.iter().map(|c| c.name.clone()),
                    self.initial,
                )?;
                unsafe {
                    let _ = EnableWindow(GetDlgItem(Some(hwnd), 1)?, false);
                    if SetTimer(Some(hwnd), 1, 80, None) == 0 {
                        return Err("无法启动导入计时器".into());
                    }
                    let _ = SetFocus(Some(GetDlgItem(Some(hwnd), 2)?));
                }
                // Focus was set explicitly to the non-destructive action.
                return Ok(false);
            }
            WM_TIMER if w.0 == 1 => self.poll(hwnd)?,
            WM_COMMAND if w.0 == 13 => self.render(hwnd)?,
            WM_COMMAND if w.0 == 1 => {
                if self.accept(hwnd)? {
                    unsafe {
                        EndDialog(hwnd, 1)?;
                    }
                }
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    fn accept(&mut self, hwnd: HWND) -> Result<bool> {
        let skip = dialogs::checked(hwnd, 13);
        if self.ready.as_ref().is_none_or(|data| data.count(skip) == 0) {
            return Ok(false);
        }
        self.accepted = Some((dialogs::chosen(hwnd, 11)?, skip));
        Ok(true)
    }

    fn commit(mut self, app: &mut Desktop) -> Result<()> {
        if !Arc::ptr_eq(&self.snapshot, &app.view.session.snapshot()) {
            return Err("预览期间消息库发生变化，请重新导入。".into());
        }
        let (index, skip) = self.accepted.ok_or("尚未确认导入")?;
        let category = self
            .snapshot
            .categories
            .get(index)
            .ok_or("目标类别不存在")?;
        let rows = self.ready.take().ok_or("没有导入预览")?.into_messages(skip);
        let count = rows.len();
        if count == 0 {
            return Err("没有可追加的消息".into());
        }
        let first = app.view.session.library().messages.len();
        app.change(Change::Append(category.id.clone(), rows))?;
        if let Some(next) = app.view.rows.iter().position(|&row| row >= first) {
            app.view.top = next.min(app.view.rows.len().saturating_sub(app.view.layout.rows));
        }
        app.view.status = format!("已向「{}」追加 {count} 条消息。", category.name);
        Ok(())
    }
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, w: WPARAM, _: LPARAM) -> isize {
    if msg == WM_CLOSE || (msg == WM_COMMAND && w.0 == 2) {
        unsafe {
            let _ = EndDialog(hwnd, 2);
        }
        return 1;
    }
    let result = STATE.with(|cell| {
        let Ok(mut slot) = cell.try_borrow_mut() else {
            return Ok(false);
        };
        let Some(state) = slot.as_mut() else {
            return Ok(false);
        };
        state.handle(hwnd, msg, w)
    });
    match result {
        Ok(handled) => handled as isize,
        Err(error) => {
            dialogs::alert(hwnd, error);
            unsafe {
                let _ = EndDialog(hwnd, 2);
            }
            1
        }
    }
}

pub(super) fn open(owner: HWND, path: PathBuf) -> Result<()> {
    let instance = unsafe { HINSTANCE(GetModuleHandleW(None)?.0) };
    let state = access(|app| State::start(&app.view, path)).ok_or("窗口不可用")??;
    STATE.with(|slot| slot.replace(Some(state)));
    let status = unsafe {
        DialogBoxParamW(
            Some(instance),
            PCWSTR(108 as _),
            Some(owner),
            Some(procedure),
            LPARAM(0),
        )
    };
    let state = STATE.with(|slot| slot.take()).ok_or("导入已取消")?;
    match status {
        -1 => Err(Error::from_thread().into()),
        1 => access(|app| state.commit(app)).ok_or("窗口不可用")?,
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;
    use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;

    fn preview(owner: HWND, path: &Path, initial: usize, expected: usize) -> Result<State> {
        let mut state = access(|app| State::start(&app.view, path.into())).unwrap()?;
        unsafe {
            let hwnd = CreateDialogParamW(
                Some(HINSTANCE(GetModuleHandleW(None)?.0)),
                PCWSTR(108 as _),
                Some(owner),
                None,
                LPARAM(0),
            )?;
            state.handle(hwnd, WM_INITDIALOG, WPARAM(0))?;
            let button = GetDlgItem(Some(hwnd), 1)?;
            assert!(!IsWindowEnabled(button).as_bool());
            assert!(!state.accept(hwnd)?);
            assert_eq!(dialogs::chosen(hwnd, 11)?, initial);
            let start = Instant::now();
            while state.ready.is_none() {
                assert!(start.elapsed() < Duration::from_secs(5));
                state.poll(hwnd)?;
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(IsWindowEnabled(button).as_bool());
            let mut text = [0; 2048];
            let mut content = || {
                let len = GetWindowTextW(GetDlgItem(Some(hwnd), 10).unwrap(), &mut text);
                String::from_utf16_lossy(&text[..len as usize])
            };
            assert!(content().contains("重复，保留"));
            SendDlgItemMessageW(hwnd, 13, BM_SETCHECK, WPARAM(1), LPARAM(0));
            state.handle(hwnd, WM_COMMAND, WPARAM(13))?;
            assert!(content().contains("重复，跳过"));
            assert_eq!(IsWindowEnabled(button).as_bool(), expected != 0);
            assert_eq!(state.ready.as_ref().unwrap().count(true), expected);
            SendDlgItemMessageW(hwnd, 11, CB_SETCURSEL, WPARAM(1), LPARAM(0));
            assert_eq!(state.accept(hwnd)?, expected != 0);
            DestroyWindow(hwnd)?;
        }
        Ok(state)
    }

    #[test]
    #[ignore = "requires a separate process for the native desktop class"]
    fn native_txt_workflow() -> Result<()> {
        let root = tempfile::tempdir()?;
        let dir = root.path().join("rust-data");
        let (view, local) = Local::open(dir.clone())?;
        let owner = create(view, Some(local))?;
        let path = root.path().join("中文.txt");
        fs::write(&path, "旧消息\r\n中路🙂\r\n中路🙂\r\nB 点\n中路集合")?;
        access(|app| -> Result<()> {
            app.change(Change::Create(Category {
                id: "a".into(),
                name: "报点".into(),
            }))?;
            app.change(Change::Append(UNCATEGORIZED.into(), vec!["旧消息".into()]))
        })
        .unwrap()?;
        let file = dir.join("messages.json");
        let initial = fs::read(&file)?;
        let pending = access(|app| State::start(&app.view, path.clone())).unwrap()?;
        let flag = pending.cancel.clone();
        drop(pending);
        assert!(flag.load(Ordering::Relaxed));
        drop(preview(owner, &path, 0, 3)?);
        assert_eq!(fs::read(&file)?, initial);

        let stale = preview(owner, &path, 0, 3)?;
        let accepted = preview(owner, &path, 0, 3)?;
        access(|app| -> Result<()> {
            accepted.commit(app)?;
            assert!(stale.commit(app).is_err());
            app.view.filter = "a".into();
            Ok(())
        })
        .unwrap()?;
        let (edit, layout) = access(|app| (app.edit, app.view.layout)).unwrap();
        unsafe {
            SetWindowTextW(edit, w!("中路"))?;
        }
        use windows::Win32::UI::Input::KeyboardAndMouse::{VK_A, VK_ESCAPE, VK_RETURN};
        let key = |source, vk, ctrl| keyboard::handle(owner, source, vk, ctrl, false, false);
        assert!(key(edit, VK_A, true)?);
        assert!(access(|app| app.view.marked.is_empty()).unwrap());
        assert!(key(edit, VK_RETURN, false)?);
        assert_eq!(access(|app| app.view.focused_row()), Some(Some(1)));
        assert!(key(owner, VK_A, true)?);
        assert_eq!(access(|app| app.view.marked.len()), Some(2));
        access(|app| management::check_exports(app, root.path())).unwrap()?;
        assert!(key(edit, VK_ESCAPE, false)?);
        assert_eq!(access(|app| app.view.rows.len()), Some(3));
        assert!(access(|app| app.view.marked.is_empty()).unwrap());
        unsafe {
            SetWindowTextW(edit, w!("中路"))?;
            let [x, y, _, _] = layout.clear;
            let scale = layout.scale;
            let point = LPARAM((((y + 5.) * scale) as isize) << 16 | ((x + 5.) * scale) as isize);
            SendMessageW(owner, WM_LBUTTONDOWN, None, Some(point));
            assert_eq!(GetWindowTextLengthW(edit), 0);
        }
        assert_eq!(access(|app| app.view.rows.len()), Some(3));
        let saved = fs::read(&file)?;
        let empty = preview(owner, &path, 1, 0)?;
        assert!(access(|app| empty.commit(app)).unwrap().is_err());
        assert_eq!(fs::read(&file)?, saved);
        unsafe {
            DestroyWindow(owner)?;
        }
        DESKTOP.with(|state| state.borrow_mut().take());
        let (view, _local) = Local::open(dir)?;
        let messages = &view.session.library().messages;
        assert_eq!(
            messages.iter().map(|m| m.text.as_str()).collect::<Vec<_>>(),
            ["旧消息", "中路🙂", "B 点", "中路集合"]
        );
        assert!(messages[1..].iter().all(|m| m.category == "a"));
        Ok(())
    }
}
