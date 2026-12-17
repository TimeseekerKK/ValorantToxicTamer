//! Cross-runtime checks are opt-in because the Rust build does not require Qt.
use std::{fs, path::PathBuf, process::Command};
use vtt_core::Change;
use vtt_storage::Store;

fn python() -> Command {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut process = Command::new(root.join(".venv/Scripts/python.exe"));
    process.current_dir(root).args(["-B", "-X", "utf8", "-c"]);
    process
}

#[test]
#[ignore = "requires the original Python and PySide6 environment"]
fn qt_lock_and_json_round_trip() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("messages.json");
    let lock = dir.path().join("application.lock");
    let setup = python()
        .arg(
            r#"
from pathlib import Path
from valorant_toxic_tamer.message_manager import MessageManager
import sys
m=MessageManager(Path(sys.argv[1]))
a=m.create_category("报点")
b=m.create_category("配合")
m.append(["A 点","B 点","中路"],a)
m.append(["集合","防守"],b)
m.select_wheel_categories([a,b])
m.advance()
print([x['row'] for x in m.preview_current(5)])
"#,
        )
        .arg(&path)
        .output()
        .unwrap();
    assert!(
        setup.status.success(),
        "{}",
        String::from_utf8_lossy(&setup.stderr)
    );
    let expected: Vec<usize> = serde_json::from_slice(&setup.stdout).unwrap();
    let mut store = Store::open(&path).unwrap();
    let order: Vec<_> = store
        .session()
        .library()
        .categories
        .iter()
        .skip(1)
        .map(|c| c.id.clone())
        .collect();
    store.select(&order).unwrap();
    store.advance();
    assert_eq!(store.session().preview(5), expected);
    assert!(Store::open(&path).is_err());
    let check = r#"
import sys
from PySide6.QtCore import QLockFile
lock=QLockFile(sys.argv[1])
lock.setStaleLockTime(0)
ok=lock.tryLock(0)
assert ok==(sys.argv[2]=='available')
if ok: lock.unlock()
"#;
    let qt_check = |flag: &str| {
        assert!(
            python()
                .arg(check)
                .arg(&lock)
                .arg(flag)
                .status()
                .unwrap()
                .success()
        )
    };
    qt_check("busy");
    store
        .commit(Change::Edit(vec![(0, "改过的消息🙂".into())]))
        .unwrap();
    drop(store);
    qt_check("available");
    let mut child = python()
        .arg(
            r#"
import sys
from pathlib import Path
from PySide6.QtCore import QLockFile
from valorant_toxic_tamer.message_manager import MessageManager
lock=QLockFile(sys.argv[1])
assert lock.tryLock(0)
assert MessageManager(Path(sys.argv[2])).text_at(0)=="改过的消息🙂"
print("locked",flush=True)
sys.stdin.readline()
lock.unlock()
"#,
        )
        .arg(&lock)
        .arg(&path)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    use std::io::{BufRead, BufReader};
    let mut line = String::new();
    BufReader::new(child.stdout.take().unwrap())
        .read_line(&mut line)
        .unwrap();
    let rejected = Store::open(&path).is_err();
    drop(child.stdin.take());
    assert!(child.wait().unwrap().success());
    assert_eq!(line.trim(), "locked");
    assert!(rejected);
    assert!(!lock.exists());
    assert!(fs::metadata(&path).unwrap().len() > 0);
    assert!(Store::open(&path).is_ok());
}

#[test]
#[ignore = "requires the original Python application"]
fn clearing_a_category_matches_python_with_interleaved_rows() {
    let root = tempfile::tempdir().unwrap();
    let output = python()
        .arg(
            r#"
import json, sys
from pathlib import Path
from valorant_toxic_tamer.message_manager import MessageManager
root = Path(sys.argv[1])
manager = MessageManager(root / "python.json")
a = manager.create_category("报点")
b = manager.create_category("配合")
for text, cid in [("A 点",a), ("集合",b), ("B 点",a), ("跟我走",b)]:
    manager.append([text],cid)
manager.export_backup(root / "rust.json")
manager.select_wheel_categories([b])
manager.advance()
manager.delete_messages(manager.rows_for(a))
print(json.dumps([a,b,[item["row"] for item in manager.preview_current(5)]]))
"#,
        )
        .arg(root.path())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let (a, b, expected): (String, String, Vec<usize>) =
        serde_json::from_slice(&output.stdout).unwrap();
    let mut store = Store::open(&root.path().join("rust.json")).unwrap();
    store.select(&[b]).unwrap();
    store.advance();
    store.commit(Change::Clear(a)).unwrap();
    assert_eq!(store.session().preview(5), expected);
    let py = fs::read(root.path().join("python.json")).unwrap();
    assert_eq!(
        store.session().library(),
        &vtt_storage::read_library(&py).unwrap().0
    );
}

#[test]
#[ignore = "requires the original Python application"]
fn txt_preview_and_category_export_match_python() {
    use vtt_storage::{export_txt, import_txt, read_library};

    let root = tempfile::tempdir().unwrap();
    let dir = root.path();
    let output = python()
        .arg(
            r#"
import json, sys
from pathlib import Path
from valorant_toxic_tamer.message_manager import MessageManager, prepare_txt_import
root = Path(sys.argv[1])
manager = MessageManager(root / 'messages.json')
target = manager.create_category('配合')
manager.append(['已有'], target)
manager.append(['另一类'], manager.create_category('报点'))
source = '已有\r\n 中路🙂 \r\n另一类\n中路🙂\u2028B 点\n\nb 点\n'
for encoding in ('utf-8-sig', 'gb18030'):
    path = root / encoding
    path.write_bytes(source.encode(encoding))
    preview = prepare_txt_import(path, manager.messages)
print(json.dumps([target, preview.messages, preview.unique_messages]))
manager.append(preview.unique_messages, target)
manager.export_txt(root / 'python.txt', target)
"#,
        )
        .arg(dir)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let (target, all, unique): (String, Vec<String>, Vec<String>) =
        serde_json::from_slice(&output.stdout).unwrap();
    let (mut library, _) = read_library(&fs::read(dir.join("messages.json")).unwrap()).unwrap();
    library.messages.truncate(2);
    for encoding in ["utf-8-sig", "gb18030"] {
        let bytes = fs::read(dir.join(encoding)).unwrap();
        let preview = import_txt(bytes.as_slice(), &library, || false).unwrap();
        assert!(preview.preview().map(|(text, _)| text).eq(all.iter()));
        assert_eq!(preview.into_messages(true), unique);
    }
    let mut session = vtt_core::Session::new(library).unwrap();
    session
        .apply(Change::Append(target.clone(), unique), |_| Ok(()))
        .unwrap();
    let path = dir.join("rust.txt");
    export_txt(&path, session.library(), &target).unwrap();
    assert_eq!(
        fs::read(path).unwrap(),
        fs::read(dir.join("python.txt")).unwrap()
    );
}
