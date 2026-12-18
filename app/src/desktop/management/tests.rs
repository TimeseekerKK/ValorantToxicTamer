use super::*;

#[test]
#[ignore = "isolated native window and temporary message library"]
fn native_search_scope() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("messages.json");
    let original = serde_json::to_vec(&samples(32))?;
    fs::write(&file, &original)?;
    let (view, local) = Local::open(dir.path().into())?;
    let owner = create(view, Some(local))?;
    let (edit, progress) = access(|app| {
        app.view.session.advance();
        app.view.set_filter("team".into());
        assert_eq!(swap_target(&app.view, 0, 1), Some(4));
        assert_eq!(swap_target(&app.view, 0, -1), None);
        (app.edit, app.view.session.preview(5))
    })
    .unwrap();

    for (width, height, dpi) in [(1020, 710, 96), (1530, 1065, 144)] {
        let layout = Layout::new(width, height, dpi);
        access(|app| {
            app.view.resize(layout);
            app.view.set_filter("team".into());
        });
        let click = |[x, y, w, h]: [f32; 4]| {
            let point = LPARAM(
                ((layout.pixels(y + h / 2.) as isize) << 16) | layout.pixels(x + w / 2.) as isize,
            );
            unsafe {
                SendMessageW(owner, WM_LBUTTONDOWN, None, Some(point));
            }
        };
        unsafe {
            SetWindowTextW(edit, w!("脚步"))?;
        }
        let actions = access(|app| {
            assert_eq!(app.view.result_count(), "0 / 8 条");
            app.view.empty_search(layout).unwrap()
        })
        .unwrap();
        probe::capture_search(layout, &format!("search-{dpi}.bmp"))?;
        click(actions.all.unwrap());
        access(|app| {
            assert_eq!(app.view.filter, ALL);
            assert_eq!(app.view.query, "脚步");
            assert_eq!(app.view.rows, [1, 17]);
            assert_eq!(app.view.result_count(), "2 / 32 条");
            assert_eq!(swap_target(&app.view, 1, 1), None);
            assert_eq!(app.view.session.preview(5), progress);
        });
        unsafe {
            SetWindowTextW(edit, w!("没有这条消息"))?;
        }
        let actions = access(|app| app.view.empty_search(layout).unwrap()).unwrap();
        assert!(actions.all.is_none());
        click(actions.clear);
        assert_eq!(unsafe { GetWindowTextLengthW(edit) }, 0);
        assert_eq!(access(|app| app.view.rows.len()), Some(32));
    }

    access(|app| app.view.set_filter("team".into()));
    unsafe {
        SetWindowTextW(edit, w!("一起进"))?;
    }
    let plan = || access(|app| ClearPlan::new(&app.view)).unwrap();
    access(|app| {
        assert_eq!(app.view.rows, [0, 16]);
        app.view.toggle_mark(0);
    });
    plan().confirm(|prompt| {
        assert!(prompt.contains("配合") && prompt.contains("8 条") && prompt.contains("未匹配"));
        false
    })?;
    assert_eq!(fs::read(&file)?, original);
    assert_eq!(access(|app| app.view.marked.len()), Some(1));
    assert!(
        plan()
            .confirm(|_| {
                access(|app| app.view.set_filter("info".into()));
                true
            })
            .is_err()
    );
    assert_eq!(fs::read(&file)?, original);
    access(|app| app.view.set_filter("team".into()));
    let stale = plan();
    access(|app| app.change(Change::Swap(1, 2))).unwrap()?;
    assert!(stale.confirm(|_| true).is_err());
    access(|app| app.change(Change::Swap(1, 2))).unwrap()?;
    let before_clear = fs::read(&file)?;
    plan().confirm(|_| true)?;
    plan().confirm(|_| panic!("empty scope should not ask for confirmation"))?;
    let stored = vtt_storage::read_library(&fs::read(file)?)?.0;
    assert_eq!(stored.messages.len(), 24);
    assert!(stored.messages.iter().all(|m| m.category != "team"));
    assert_eq!(stored.category_name("team"), Some("配合"));
    let backup = fs::read_dir(dir.path())?
        .flatten()
        .find(|f| {
            f.file_name()
                .to_string_lossy()
                .starts_with("messages.before-clear-")
        })
        .unwrap();
    assert_eq!(fs::read(backup.path())?, before_clear);
    unsafe {
        DestroyWindow(owner)?;
    }
    DESKTOP.with(|state| state.borrow_mut().take());
    Ok(())
}
