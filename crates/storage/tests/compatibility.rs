use std::{fs, io};
use vtt_core::*;
use vtt_storage::*;

fn sample() -> Library {
    let mut lib = Library::default();
    for (id, name) in [("a", "报点"), ("b", "交流")] {
        lib.categories.push(Category {
            id: id.into(),
            name: name.into(),
        });
    }
    for (text, id) in [
        ("A1", "a"),
        ("A2", "a"),
        ("B1", "b"),
        ("B2", "b"),
        ("B3", "b"),
    ] {
        lib.messages.push(Message {
            text: text.into(),
            category: id.into(),
        });
    }
    lib.selected_categories = vec!["b".into(), "a".into()];
    lib
}

#[test]
fn preview_matches_successful_advances() {
    let mut s = Session::new(sample()).unwrap();
    assert_eq!(s.advance(), Some(0));
    s.select(&["a".into()]).unwrap();
    assert_eq!(s.advance(), Some(0));
    let order = ["b".into(), "a".into()];
    assert_eq!(s.draft_preview(&order), [2, 1, 3, 0, 4]);
    s.select(&order).unwrap();
    for _ in 0..7 {
        let before = s.preview(5);
        let actual = (0..5).map(|_| s.advance().unwrap()).collect::<Vec<_>>();
        assert_eq!(before, actual);
    }
    s.select(&[]).unwrap();
    assert_eq!(s.advance(), Some(1));
    assert!(s.select(&["a".into(), "a".into()]).is_err());
    assert!(s.select(&[UNCATEGORIZED.into()]).is_err());
}

#[test]
fn direction_deadzone_and_draft_cancellation() {
    let s = Session::new(sample()).unwrap();
    let mut w = Wheel::new(&s, &["a".into(), "b".into()]);
    w.move_by(0., -25.);
    assert!(w.selection(&s).is_none());
    w.move_by(0., -1.);
    assert_eq!(w.selection(&s).unwrap(), ["a"]);
    w.move_by(0., 7.);
    assert_eq!(w.hover, Some(0));
    w.move_by(0., 1.);
    assert_eq!(w.hover, None);
    w.point_at(120., 70.);
    w.click(&s, true);
    w.click(&s, true);
    assert_eq!(w.order, ["b"]);
    assert!(w.selection(&s).is_none());
    w.point_at(0., -100.);
    w.click(&s, true);
    assert_eq!(w.selection(&s).unwrap(), ["b", "a"]);
    w.click(&s, false);
    assert!(w.selection(&s).is_none());
    assert_eq!(s.preview(5), [0, 1, 2, 3, 4]);
}

#[test]
fn no_change_and_failed_save_do_not_mutate() {
    let mut s = Session::new(sample()).unwrap();
    s.advance();
    assert!(
        !s.apply(Change::Edit(vec![(0, "A1".into())]), |_| panic!())
            .unwrap()
    );
    assert!(s.apply(Change::Delete(vec![99]), |_| panic!()).is_err());
    assert!(
        s.apply(Change::Edit(vec![(0, "changed".into())]), |_| Err(
            io::Error::other("full")
        ))
        .is_err()
    );
    assert_eq!(s.revision(), 0);
    assert_eq!(s.library(), &sample());
    assert_eq!(s.preview(1), [1]);
}

#[test]
fn legacy_backup_is_byte_exact_and_lazy() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("messages.json");
    let data = "\u{feff} [\"甲\", \"乙\"]\n".as_bytes();
    fs::write(&path, data).unwrap();
    let mut store = Store::open(&path).unwrap();
    assert!(
        store
            .commit(Change::Edit(vec![(0, "甲".into())]))
            .unwrap()
            .is_none()
    );
    assert_eq!(fs::read(&path).unwrap(), data);
    let snapshot = store
        .commit(Change::Append(ALL.into(), vec!["丙".into()]))
        .unwrap()
        .unwrap();
    assert_eq!(fs::read(snapshot).unwrap(), data);
    assert_eq!(
        &read_library(&fs::read(&path).unwrap()).unwrap().0,
        store.session().library()
    );
    let old = fs::read(&path).unwrap();
    let before = store.commit(Change::Restore(sample())).unwrap().unwrap();
    assert_eq!(old, fs::read(before).unwrap());
    assert_eq!(store.session().library(), &sample());
}

#[test]
fn clear_snapshots_original_bytes_and_preserves_unrelated_progress() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("messages.json");
    let mut original = b"\xef\xbb\xbf  ".to_vec();
    original.extend(serde_json::to_vec(&sample())?);
    fs::write(&path, &original)?;
    let mut store = Store::open(&path)?;
    store.select(&["b".into()]).unwrap();
    store.advance();
    assert!(store.commit(Change::Clear("missing".into())).is_err());
    let snapshot = store.commit(Change::Clear("a".into()))?.unwrap();
    assert!(
        snapshot
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("messages.before-clear-")
    );
    assert_eq!(fs::read(&snapshot)?, original);
    assert_eq!(store.session().count("a"), 0);
    assert_eq!(store.session().progress(), Some(("b", 2, 3)));
    assert_eq!(store.session().preview(2), [1, 2]);
    assert_eq!(store.session().library().categories, sample().categories);
    assert_eq!(
        store.session().library().selected_categories,
        sample().selected_categories
    );
    assert!(store.commit(Change::Clear("a".into()))?.is_none());
    let remaining = fs::read(&path)?;
    let second = store.commit(Change::Clear(ALL.into()))?.unwrap();
    assert_eq!(fs::read(second)?, remaining);
    assert_eq!(store.session().progress(), None);
    assert_eq!(store.session().count(ALL), 0);
    assert_eq!(store.session().library().categories, sample().categories);
    store.commit(Change::Restore(read_library(&fs::read(snapshot)?)?.0))?;
    drop(store);
    assert_eq!(Store::open(&path)?.session().library(), &sample());
    Ok(())
}

#[test]
fn clear_aborts_on_disk_conflict_or_persistence_error() -> io::Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join("messages.json");
    export_library(&path, &sample())?;
    let mut store = Store::open(&path)?;
    store.advance();
    fs::write(&path, b"external")?;
    assert!(store.commit(Change::Clear(ALL.into())).is_err());
    assert_eq!(fs::read(&path)?, b"external");
    let (mut session, _file) = store.into_parts();
    assert!(
        session
            .apply(Change::Clear("b".into()), |_| Err(io::Error::other(
                "snapshot failed"
            )))
            .is_err()
    );
    assert_eq!(session.library(), &sample());
    assert_eq!(session.revision(), 0);
    assert_eq!(session.preview(1), [1]);
    Ok(())
}

#[test]
fn malformed_and_externally_changed_files_survive() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("messages.json");
    let mut store = Store::open(&path).unwrap();
    fs::write(&path, b"broken").unwrap();
    assert!(store.commit(Change::Restore(sample())).is_err());
    assert!(Store::open(&path).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"broken");
    assert_eq!(store.session().revision(), 0);
    drop(store);
    assert!(Store::open(&path).is_err());
    assert!(!dir.path().join("application.lock").exists());
    assert!(save_settings(&path, &Settings::default()).is_err());
    assert_eq!(fs::read(&path).unwrap(), b"broken");
}

#[test]
fn category_edits_retain_unaffected_progress() {
    let mut s = Session::new(sample()).unwrap();
    s.select(&["a".into(), "b".into()]).unwrap();
    s.advance();
    s.advance();
    s.apply(Change::Edit(vec![(0, "改".into())]), |_| Ok(()))
        .unwrap();
    assert_eq!(s.preview(2), [0, 3]);
    s.apply(Change::Remove("b".into()), |_| Ok(())).unwrap();
    assert!(s.preview(5).is_empty());
    assert_eq!(s.library().selected_categories, ["a"]);
    assert_eq!(s.library().messages[2].category, UNCATEGORIZED);
    s.select(&[]).unwrap();
    assert_eq!(s.preview(2), [0, 1]);
}

#[test]
fn strict_config_compatibility() {
    let config=settings(br#"{"team_hotkey":"F8","all_hotkey":"F9","start_hidden":true,"cooldown":0.5,"autostart":false,"category_mode":"old"}"#).unwrap();
    assert_eq!(config.font_size, 13);
    assert!(!config.auto_enable_hotkeys);
    let enabled_config=settings(br#"{"team_hotkey":"F8","all_hotkey":"F9","start_hidden":true,"cooldown":0.5,"autostart":false,"auto_enable_hotkeys":true}"#).unwrap();
    assert!(enabled_config.auto_enable_hotkeys);
    assert!(
        !serde_json::to_string(&config)
            .unwrap()
            .contains("category_mode")
    );
    assert!(settings(b"{}").is_err());
    assert!(wheel_settings(br#"{"enabled":true,"categories":[]}"#).is_err());
    assert!(wheel_settings(br#"{"enabled":true,"categories":["a","a"]}"#).is_err());
    assert!(read_library(br#"["\u2028"]"#).is_err());
    let mut lib = sample();
    lib.categories[1].name = "Straße".into();
    lib.categories[2].name = "STRASSE".into();
    assert!(lib.validate().is_err());
}

#[test]
fn text_encodings_limits_dedup_and_cancel() {
    let lib = sample();
    let p = import_txt(
        "\u{feff} A1\r\n \n中\u{2028}中\n🙂".as_bytes(),
        &lib,
        || false,
    )
    .unwrap();
    assert_eq!(p.count(false), 4);
    assert_eq!(p.count(true), 2);
    assert_eq!(
        p.preview().collect::<Vec<_>>(),
        [("A1", true), ("中", false), ("中", true), ("🙂", false)]
    );
    assert_eq!(p.into_messages(true), ["中", "🙂"]);
    let gb = [0xd6, 0xd0, 0xce, 0xc4, 0x95, 0x30, 0x85, 0x32];
    assert_eq!(
        import_txt(&gb[..], &lib, || false)
            .unwrap()
            .into_messages(false),
        ["中文🙂"]
    );
    assert!(import_txt(&b"\xff"[..], &lib, || false).is_err());
    assert!(import_txt("x\n".repeat(MAX_LINES + 1).as_bytes(), &lib, || false).is_err());
    assert!(import_txt(&vec![b'A'; MAX_BYTES + 1][..], &lib, || false).is_err());
    assert_eq!(
        import_txt(&b"x"[..], &lib, || true).unwrap_err().kind(),
        io::ErrorKind::Interrupted
    );
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("test.txt");
    export_txt(&file, &lib, "a").unwrap();
    assert_eq!(fs::read(file).unwrap(), b"\xef\xbb\xbfA1\r\nA2\r\n");
}

#[test]
fn export_selected_rows_is_ordered_and_rejects_invalid_selections() -> io::Result<()> {
    let lib = sample();
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("筛选.txt");
    export_rows(&path, &lib, &[1, 3])?;
    let bytes = fs::read(&path)?;
    assert_eq!(bytes, b"\xef\xbb\xbfA2\r\nB2\r\n");
    for invalid in [&[][..], &[1, 1], &[3, 1], &[0, 5]] {
        assert!(export_rows(&path, &lib, invalid).is_err());
        assert_eq!(fs::read(&path)?, bytes);
    }
    let preview = import_txt(bytes.as_slice(), &lib, || false)?;
    assert_eq!(preview.count(true), 0);
    assert_eq!(preview.into_messages(false), ["A2", "B2"]);
    Ok(())
}

#[test]
fn pack_roundtrip_forward_compat_and_snapshot_trimming() -> io::Result<()> {
    let raw = r#"{
        "format": "vtt-pack",
        "schema": 1,
        "future_field": "ignored",
        "meta": {
            "id": "demo-pack",
            "name": "示例语录包",
            "author": "TimeseekerKK",
            "description": "兼容测试",
            "tags": ["优雅回怼", "整活玩梗"],
            "extra_meta": 42
        },
        "categories": [
            {"name": "报点", "messages": ["A1", "新报点"], "extra": true},
            {"name": "优雅回怼", "messages": ["枪法很艺术"]}
        ],
        "recommended_wheel": ["报点", "优雅回怼"]
    }"#
    .as_bytes();
    let pack = read_pack(raw, || false)?;
    assert_eq!(pack.meta.pack_version, "1.0.0");
    assert_eq!(pack.meta.license, "CC0-1.0");

    let dir = tempfile::tempdir()?;
    let pack_path = dir.path().join("demo.vttpack.json");
    write_pack(&pack_path, &pack)?;
    assert_eq!(read_pack_bytes(&fs::read(&pack_path)?)?, pack);
    assert!(read_pack(&vec![b' '; MAX_PACK_BYTES + 1][..], || false).is_err());
    assert_eq!(
        read_pack(raw, || true).unwrap_err().kind(),
        io::ErrorKind::Interrupted
    );

    let lib_path = dir.path().join("messages.json");
    export_library(&lib_path, &sample())?;
    let mut store = Store::open(&lib_path)?;
    store.select(&["b".into()]).unwrap();
    store.advance();

    let mut seq = 0usize;
    let plan = pack
        .plan_import(
            store.session().library(),
            &PackImportOptions {
                selected_categories: vec![0, 1],
                conflict: ConflictStrategy::Merge,
                skip_duplicates: true,
            },
            || {
                seq += 1;
                format!("pack-cat-{seq}")
            },
        )
        .unwrap();
    let snap = store
        .commit(Change::ImportPack {
            categories: plan.new_categories,
            messages: plan.messages,
        })?
        .unwrap();
    assert!(
        snap.file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("messages.before-import-pack-")
    );
    assert_eq!(store.session().count("a"), 3);
    assert_eq!(store.session().progress(), Some(("b", 2, 3)));

    // Create additional legacy and manual files that must never be trimmed.
    let keep_legacy = dir.path().join("messages.legacy-keep.json");
    fs::write(&keep_legacy, b"[]")?;
    let keep_other = dir.path().join("my-backup.json");
    fs::write(&keep_other, b"{}")?;

    for i in 0..14 {
        let mut next = sample();
        next.messages[0].text = format!("A1-{i}");
        store.commit(Change::Restore(next))?;
    }

    let auto_count = fs::read_dir(dir.path())?
        .filter_map(|e| e.ok())
        .filter(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            name.starts_with("messages.before-restore-")
                || name.starts_with("messages.before-clear-")
                || name.starts_with("messages.before-import-pack-")
        })
        .count();
    assert_eq!(auto_count, DESKTOP_SNAPSHOT_LIMIT);
    assert!(keep_legacy.exists());
    assert!(keep_other.exists());
    Ok(())
}
