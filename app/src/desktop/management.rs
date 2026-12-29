use super::*;
#[cfg(test)]
mod tests;
use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf};
use vtt_core::{ALL, Change};
use windows::{
    Win32::UI::Controls::Dialogs::*,
    core::{HSTRING, PWSTR},
};

pub(super) enum Action {
    Editor(Editor),
    Files,
    Row(usize),
    Mark(usize),
    Range(usize),
    Context,
    Delete(Vec<usize>),
    Filter,
    Batch,
    File(usize),
    Mcp,
}

pub(super) fn hit(app: &Desktop, msg: u32, w: WPARAM, l: LPARAM) -> Option<Action> {
    app.local.as_ref()?;
    if app.modal {
        return None;
    }
    let layout = app.view.layout;
    let (x, y) = pointer_position(layout, l);
    if let Some(row) = app.view.row_at(x, y) {
        return Some(if msg == WM_RBUTTONDOWN {
            Action::Row(row)
        } else if w.0 & 0x0004 != 0 {
            // MK_SHIFT
            Action::Range(row)
        } else if x < 98. || w.0 & 0x0008 != 0 {
            // MK_CONTROL
            Action::Mark(row)
        } else {
            Action::Editor(Editor::Message(Some(row)))
        });
    }
    if msg != WM_LBUTTONDOWN {
        return None;
    }
    if inside(layout.filter, x, y) {
        return Some(Action::Filter);
    }
    if !app.view.rows.is_empty() && inside(MARKS, x, y) {
        return Some(Action::Batch);
    }
    for (bounds, editor) in [
        (layout.settings, Editor::Settings),
        (layout.add, Editor::Message(None)),
        (layout.categories, Editor::Categories),
        (layout.presets, Editor::Wheel),
    ] {
        if inside(bounds, x, y) {
            return Some(Action::Editor(editor));
        }
    }
    inside(layout.files, x, y).then_some(Action::Files)
}

pub(super) fn run(hwnd: HWND, action: Action) {
    if access(|app| {
        if app.sender.busy() || app.modal || app.local.is_none() {
            return false;
        }
        if let Action::Editor(Editor::Message(Some(row))) | Action::Row(row) = &action {
            app.view.focus_row(*row, false);
        }
        app.modal = true;
        true
    }) != Some(true)
    {
        return;
    }
    overlay::finish(hwnd, false);
    let result = match action {
        Action::Editor(editor) => dialogs::open(hwnd, editor),
        Action::Row(row) => row_menu(hwnd, row, None),
        Action::Context => context_menu(hwnd),
        Action::Delete(rows) => delete(hwnd, rows),
        Action::Files => files(hwnd),
        Action::Filter => filter(hwnd),
        Action::Mark(row) => {
            access(|app| app.view.toggle_mark(row));
            Ok(())
        }
        Action::Range(row) => {
            access(|app| app.view.focus_row(row, true));
            Ok(())
        }
        Action::Batch => batch(hwnd, None),
        Action::File(id) => file_action(hwnd, id),
        Action::Mcp => dialogs::open_mcp(hwnd),
    };
    if let Err(e) = result {
        dialogs::alert(hwnd, e)
    }
    access(|app| app.modal = false);
    if access(|app| app.update.is_some()) == Some(true) {
        unsafe {
            SendMessageW(hwnd, WM_COMMAND, Some(WPARAM(EXIT)), None);
        }
        return;
    }
    refresh(hwnd)
}

fn pick_category(hwnd: HWND, all: bool, point: Option<POINT>) -> Result<Option<String>> {
    let mut choices =
        access(|app| app.view.session.library().categories.clone()).ok_or("窗口不可用")?;
    if all {
        choices.insert(
            0,
            Category {
                id: ALL.into(),
                name: "全部消息".into(),
            },
        )
    }
    let names: Vec<_> = choices.iter().map(|c| c.name.as_str()).collect();
    let picked = menu_at(hwnd, &names, point)?;
    Ok(usize::try_from(picked)
        .ok()
        .and_then(|n| n.checked_sub(1))
        .and_then(|i| choices.get(i))
        .map(|c| c.id.clone()))
}
fn filter(hwnd: HWND) -> Result<()> {
    if let Some(category) = pick_category(hwnd, true, None)? {
        access(|app| app.view.set_filter(category));
    }
    Ok(())
}
fn context_menu(hwnd: HWND) -> Result<()> {
    let (row, mut point) = access(|app| {
        let view = &app.view;
        let layout = view.layout;
        let row = view.focused_row().filter(|_| view.marked.is_empty());
        let (x, y) = match row.and(view.focused_slot()) {
            Some(slot) => (98., ROW_Y + (slot + 1) as f32 * layout.row_height),
            None => (MARKS[0], MARKS[1] + MARKS[3]),
        };
        (
            row,
            POINT {
                x: layout.pixels(x),
                y: layout.pixels(y),
            },
        )
    })
    .ok_or("窗口不可用")?;
    unsafe {
        ClientToScreen(hwnd, &mut point).ok()?;
    }
    match row {
        Some(row) => row_menu(hwnd, row, Some(point)),
        None => batch(hwnd, Some(point)),
    }
}

fn deletion_prompt(lib: &Library, rows: &[usize]) -> Option<String> {
    if rows.is_empty() || rows.iter().any(|&row| row >= lib.messages.len()) {
        return None;
    }
    let mut prompt = format!("确定删除这 {} 条消息？\n", rows.len());
    for &row in rows.iter().take(5) {
        let mut chars = lib.messages[row].text.chars();
        let text: String = chars.by_ref().take(64).collect();
        let more = if chars.next().is_some() { "…" } else { "" };
        prompt.push_str(&format!("\n第 {} 条  {text}{more}", row + 1));
    }
    if rows.len() > 5 {
        prompt.push_str(&format!("\n另有 {} 条。", rows.len() - 5));
    }
    prompt.push_str("\n\n删除后自动保存。受影响类别和全部消息的发送进度会重置。");
    Some(prompt)
}

#[test]
fn deletion_preview_is_bounded_and_uses_library_numbers() {
    let mut lib = samples(16);
    lib.messages[2].text = "🙂".repeat(65);
    let prompt = deletion_prompt(&lib, &[2, 4, 6, 8, 10, 12]).unwrap();
    assert!(prompt.contains(&format!("第 3 条  {}…", "🙂".repeat(64))));
    assert!(prompt.contains("第 11 条") && !prompt.contains("第 13 条"));
    assert!(prompt.contains("另有 1 条"));
    assert!(deletion_prompt(&lib, &[]).is_none());
    assert!(deletion_prompt(&lib, &[1, 16]).is_none());
}

pub(super) fn confirm_delete(hwnd: HWND, rows: &[usize]) -> bool {
    access(|app| deletion_prompt(app.view.session.library(), rows))
        .flatten()
        .is_some_and(|prompt| dialogs::confirm(hwnd, &prompt))
}

fn delete(hwnd: HWND, rows: Vec<usize>) -> Result<()> {
    if confirm_delete(hwnd, &rows) {
        access(|app| app.change(Change::Delete(rows))).ok_or("窗口不可用")??;
    }
    Ok(())
}

fn batch(hwnd: HWND, point: Option<POINT>) -> Result<()> {
    let rows: Vec<_> =
        access(|app| app.view.marked.iter().copied().collect()).ok_or("窗口不可用")?;
    if rows.is_empty() {
        if menu_at(hwnd, &["全选当前结果"], point)? == 1 {
            access(|app| app.view.mark_all());
        }
        return Ok(());
    }
    match menu_at(
        hwnd,
        &[
            "移动到类别…",
            "删除所选消息…",
            "取消勾选",
            "全选当前结果",
            "导出所选为 TXT…",
        ],
        point,
    )? {
        1 => {
            if let Some(category) = pick_category(hwnd, false, point)? {
                access(|app| app.change(Change::Move(rows, category))).ok_or("窗口不可用")??;
            }
        }
        2 => return delete(hwnd, rows),
        3 => {
            access(|app| app.view.marked.clear());
        }
        4 => {
            access(|app| app.view.mark_all());
        }
        5 => return save(hwnd, Export::Marked),
        _ => (),
    }
    Ok(())
}

fn menu(hwnd: HWND, items: &[&str]) -> Result<i32> {
    menu_at(hwnd, items, None)
}

fn menu_at(hwnd: HWND, items: &[&str], anchor: Option<POINT>) -> Result<i32> {
    popup(hwnd, items, anchor, |_| true)
}

fn popup(
    hwnd: HWND,
    items: &[&str],
    anchor: Option<POINT>,
    enabled: impl Fn(usize) -> bool,
) -> Result<i32> {
    unsafe {
        let mut point = anchor.unwrap_or_default();
        if anchor.is_none() {
            GetCursorPos(&mut point)?;
        }
        let menu = CreatePopupMenu()?;
        let result = (|| -> Result<i32> {
            for (i, item) in items.iter().enumerate() {
                let flags = if item.is_empty() {
                    MF_SEPARATOR
                } else if enabled(i + 1) {
                    MF_STRING
                } else {
                    MF_STRING | MF_GRAYED
                };
                AppendMenuW(menu, flags, i + 1, &HSTRING::from(item.replace('&', "&&")))?;
            }
            Ok(TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON,
                point.x,
                point.y,
                None,
                hwnd,
                None,
            )
            .0)
        })();
        DestroyMenu(menu)?;
        result
    }
}

pub(super) fn swap_target(view: &View, row: usize, delta: isize) -> Option<usize> {
    if !view.query.trim().is_empty() {
        return None;
    }
    let index = view.rows.binary_search(&row).ok()?;
    view.rows.get(index.checked_add_signed(delta)?).copied()
}

fn row_menu(hwnd: HWND, row: usize, point: Option<POINT>) -> Result<()> {
    let (up, down, searching) = access(|app| {
        (
            swap_target(&app.view, row, -1),
            swap_target(&app.view, row, 1),
            !app.view.query.trim().is_empty(),
        )
    })
    .ok_or("窗口不可用")?;
    let up_label = if searching {
        "上移（请先清除关键词）"
    } else {
        "上移一条"
    };
    let down_label = if searching {
        "下移（请先清除关键词）"
    } else {
        "下移一条"
    };
    match popup(
        hwnd,
        &["编辑消息", up_label, down_label, "删除消息"],
        point,
        |id| match id {
            2 => up.is_some(),
            3 => down.is_some(),
            _ => true,
        },
    )? {
        1 => dialogs::open(hwnd, Editor::Message(Some(row))),
        action @ (2 | 3) => access(|app| {
            let target = swap_target(&app.view, row, if action == 2 { -1 } else { 1 })
                .ok_or("当前无法调整顺序")?;
            app.change(Change::Swap(row, target))
        })
        .ok_or("窗口不可用")?,
        4 => delete(hwnd, vec![row]),
        _ => Ok(()),
    }
}

pub(super) fn choose(hwnd: HWND, save: bool, txt: bool) -> Result<Option<PathBuf>> {
    choose_with_filter(
        hwnd,
        save,
        if txt {
            w!("消息文本 (*.txt)\0*.txt\0")
        } else {
            w!("消息库备份 (*.json)\0*.json\0")
        },
        if txt { w!("txt") } else { w!("json") },
        if txt { ".txt" } else { ".json" },
        None,
    )
}

pub(super) fn choose_pack(
    hwnd: HWND,
    save: bool,
    suggested_name: Option<&str>,
) -> Result<Option<PathBuf>> {
    choose_with_filter(
        hwnd,
        save,
        w!("语录包 (*.vttpack.json)\0*.vttpack.json\0JSON 文件 (*.json)\0*.json\0"),
        w!("vttpack.json"),
        ".json",
        suggested_name,
    )
}

fn choose_with_filter(
    hwnd: HWND,
    save: bool,
    filter: PCWSTR,
    def_ext: PCWSTR,
    required_suffix: &str,
    suggested_name: Option<&str>,
) -> Result<Option<PathBuf>> {
    let mut buffer = vec![0u16; 32768];
    if let Some(name) = suggested_name {
        let encoded: Vec<u16> = name.encode_utf16().collect();
        if encoded.len() + 1 < buffer.len() {
            buffer[..encoded.len()].copy_from_slice(&encoded);
        }
    }
    let mut file = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd,
        lpstrFilter: filter,
        lpstrDefExt: def_ext,
        lpstrFile: PWSTR(buffer.as_mut_ptr()),
        nMaxFile: buffer.len() as u32,
        Flags: OFN_NOCHANGEDIR
            | OFN_PATHMUSTEXIST
            | OFN_EXPLORER
            | OFN_DONTADDTORECENT
            | OFN_HIDEREADONLY
            | if save {
                OFN_OVERWRITEPROMPT
            } else {
                OFN_FILEMUSTEXIST
            },
        ..Default::default()
    };
    unsafe {
        let ok = if save {
            GetSaveFileNameW(&mut file)
        } else {
            GetOpenFileNameW(&mut file)
        };
        if !ok.as_bool() {
            let code = CommDlgExtendedError().0;
            if code != 0 {
                return Err(format!("文件对话框错误 {code}").into());
            }
            return Ok(None);
        }
    }
    let end = buffer.iter().position(|c| *c == 0).ok_or("文件名过长")?;
    let path = PathBuf::from(OsString::from_wide(&buffer[..end]));
    if save
        && !path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.to_ascii_lowercase().ends_with(required_suffix))
    {
        return Err("请使用对应的文件扩展名".into());
    }
    Ok(Some(path))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Export {
    All,
    Category,
    Results,
    Marked,
    Backup,
}

fn export_choices(view: &View) -> Vec<(String, Export)> {
    let lib = view.session.library();
    let mut choices = Vec::new();
    if !view.marked.is_empty() {
        choices.push((format!("已勾选的 {} 条", view.marked.len()), Export::Marked));
    }
    if !view.query.trim().is_empty() && !view.rows.is_empty() {
        choices.push((
            format!("当前搜索结果（{} 条）", view.rows.len()),
            Export::Results,
        ));
    }
    if view.filter != ALL
        && let Some(name) = lib.category_name(&view.filter)
    {
        let count = view.session.count(&view.filter);
        if count > 0 {
            choices.push((
                format!("「{name}」整个类别（{count} 条）"),
                Export::Category,
            ));
        }
    }
    choices.push((
        format!("全部消息（{} 条）", lib.messages.len()),
        Export::All,
    ));
    choices
}

fn save(hwnd: HWND, scope: Export) -> Result<()> {
    let Some(path) = choose(hwnd, true, scope != Export::Backup)? else {
        return Ok(());
    };
    access(|app| export(app, &path, scope)).ok_or("窗口不可用")?
}

pub(super) fn validate_export_path(app: &Desktop, path: &Path) -> Result<()> {
    let parent = path.parent().ok_or("目标目录无效")?.canonicalize()?;
    let dir = &app.local.as_ref().ok_or("只读模式")?.dir;
    // Never export over configuration or an active message library.
    if parent.starts_with(dir.canonicalize()?)
        || parent.join("application.lock").exists()
        || [
            "messages.json",
            "config.json",
            "category-wheel.json",
            "mcp.json",
        ]
        .iter()
        .any(|name| {
            path.file_name()
                .is_some_and(|f| f.eq_ignore_ascii_case(name))
                && parent.file_name().is_some_and(|f| {
                    f.eq_ignore_ascii_case("data") || f.eq_ignore_ascii_case("rust-data")
                })
        })
    {
        return Err("请将导出文件保存在程序数据目录以外".into());
    }
    Ok(())
}

fn export(app: &mut Desktop, path: &Path, scope: Export) -> Result<()> {
    validate_export_path(app, path)?;
    let view = &app.view;
    let lib = view.session.library();
    match scope {
        Export::All => vtt_storage::export_txt(path, lib, ALL)?,
        Export::Category => vtt_storage::export_txt(path, lib, &view.filter)?,
        Export::Results => vtt_storage::export_rows(path, lib, &view.rows)?,
        Export::Marked => {
            vtt_storage::export_rows(path, lib, &view.marked.iter().copied().collect::<Vec<_>>())?
        }
        Export::Backup => vtt_storage::export_library(path, lib)?,
    }
    app.view.status = format!("已导出到 {}", path.display());
    Ok(())
}

struct ClearPlan {
    category: String,
    revision: u64,
    label: String,
    count: usize,
}

impl ClearPlan {
    fn new(view: &View) -> Self {
        let category = view.filter.clone();
        let count = view.session.count(&category);
        let label = if category == ALL {
            "全部消息".to_string()
        } else {
            format!(
                "类别「{}」",
                view.session
                    .library()
                    .category_name(&category)
                    .unwrap_or("")
            )
        };
        Self {
            category,
            revision: view.session.revision(),
            label,
            count,
        }
    }

    fn confirm(self, ask: impl FnOnce(&str) -> bool) -> Result<()> {
        if self.count == 0 {
            return Ok(());
        }
        let prompt = format!(
            "确定清空{}，共 {} 条消息？\n\n范围包括未匹配关键词和未勾选的消息。类别会保留。\n\n清空前会自动备份整个消息库。备份失败时不会删除消息。",
            self.label, self.count
        );
        if !ask(&prompt) {
            return Ok(());
        }
        access(|app| {
            let view = &app.view;
            if view.filter != self.category
                || view.session.revision() != self.revision
                || view.session.count(&self.category) != self.count
            {
                return Err("消息库或当前类别已更改，已取消清空。".into());
            }
            app.change(Change::Clear(self.category))
        })
        .ok_or("窗口不可用")?
    }
}

fn files(hwnd: HWND) -> Result<()> {
    let clear = access(|app| ClearPlan::new(&app.view)).ok_or("窗口不可用")?;
    let action = popup(
        hwnd,
        &[
            "导入 TXT…",
            "导出 TXT…",
            "备份消息库为 JSON",
            "从 JSON 恢复消息库",
            "导入旧版数据（仅限空目录）",
            "检查更新…",
            "",
            &format!("清空{}（{} 条）…", clear.label, clear.count),
            "导入语录包 (.vttpack.json)…",
        ],
        None,
        |id| id != 8 || clear.count != 0,
    )?;
    file_action(hwnd, action as usize)
}

fn file_action(hwnd: HWND, action: usize) -> Result<()> {
    let clear = access(|app| ClearPlan::new(&app.view)).ok_or("窗口不可用")?;
    match action {
        0 => return Ok(()),
        2 => {
            let choices = access(|app| export_choices(&app.view)).ok_or("窗口不可用")?;
            let titles: Vec<_> = choices.iter().map(|(label, _)| label.as_str()).collect();
            let picked = menu(hwnd, &titles)?;
            if let Some((_, scope)) = choices.get((picked - 1) as usize) {
                return save(hwnd, *scope);
            }
            return Ok(());
        }
        3 => return save(hwnd, Export::Backup),
        6 => return update_dialog::open(hwnd),
        8 => return clear.confirm(|text| dialogs::confirm(hwnd, text)),
        9 => return import_pack_native(hwnd),
        1 | 4 | 5 => (),
        _ => return Ok(()),
    }
    let Some(path) = choose(hwnd, false, action == 1)? else {
        return Ok(());
    };
    match action {
        5 => {
            if !path
                .file_name()
                .is_some_and(|f| f.eq_ignore_ascii_case("messages.json"))
            {
                return Err("请选择旧版 data 目录中的 messages.json 文件。".into());
            }
            let dir = access(|app| app.local.as_ref().map(|l| l.dir.clone()))
                .flatten()
                .ok_or("未打开本地库")?;
            let plan = vtt_storage::migration::Transfer::prepare(
                path.parent().ok_or("旧版目录无效")?,
                &dir,
            )?;
            if !dialogs::confirm(
                hwnd,
                &format!(
                    "从 {} 导入 {} 条消息及已有的设置和轮盘预设？\n\n旧版数据会保留。登录启动、MCP 令牌和历史备份不会导入。",
                    path.display(),
                    plan.count
                ),
            ) {
                return Ok(());
            }
            access(|app| app.import_legacy(plan)).ok_or("窗口不可用")??;
            unsafe {
                SetWindowTextW(access(|app| app.edit).ok_or("搜索框不可用")?, w!(""))?;
            }
            Ok(())
        }
        1 => import_dialog::open(hwnd, path),
        4 => {
            let (lib, _) = vtt_storage::read_library(&fs::read(&path)?)?;
            let compare = access(|app| {
                let current = app.view.session.library();
                if current == &lib {
                    app.view.status = "备份与消息库一致，无需恢复。".into();
                    return None;
                }
                Some(format!(
                    "确定用以下备份覆盖当前消息库？\n{}\n\n当前：{} 个自建类别，{} 条消息\n恢复后：{} 个自建类别，{} 条消息\n\n已有消息库文件会先备份，恢复后发送进度将重置。",
                    path.display(), current.categories.len()-1, current.messages.len(),
                    lib.categories.len()-1,lib.messages.len()
                ))
            }).ok_or("窗口不可用")?;
            if !compare.is_some_and(|text| dialogs::confirm(hwnd, &text)) {
                return Ok(());
            }
            access(|app| app.change(Change::Restore(lib))).ok_or("窗口不可用")?
        }
        _ => Ok(()),
    }
}

fn import_pack_native(hwnd: HWND) -> Result<()> {
    let Some(path) = choose_pack(hwnd, false, None)? else {
        return Ok(());
    };
    let pack = vtt_storage::read_pack(fs::File::open(&path)?, || false)?;
    let prompt = access(|app| {
        let analysis = pack.analyze(app.view.session.library());
        let add_count = analysis.total_messages.saturating_sub(analysis.duplicate_messages);
        format!(
            "确定合并导入以下语录包？\n{}\n作者：{} · {} 个分类，共 {} 条（预计新增 {} 条，跳过 {} 条重复）\n\n同名分类将合并，导入前会自动备份当前消息库。",
            pack.meta.name,
            pack.meta.author,
            pack.categories.len(),
            analysis.total_messages,
            add_count,
            analysis.duplicate_messages
        )
    })
    .ok_or("窗口不可用")?;
    if !dialogs::confirm(hwnd, &prompt) {
        return Ok(());
    }
    access(|app| {
        let mut id_err: Option<String> = None;
        let plan = pack.plan_import(
            app.view.session.library(),
            &vtt_core::PackImportOptions {
                selected_categories: vec![],
                conflict: vtt_core::ConflictStrategy::Merge,
                skip_duplicates: true,
            },
            || match new_category_id() {
                Ok(id) => id,
                Err(e) => {
                    id_err = Some(e.to_string());
                    String::new()
                }
            },
        );
        if let Some(err) = id_err {
            return Err(err.into());
        }
        let plan = plan?;
        if plan.new_categories.is_empty() && plan.messages.is_empty() {
            app.view.status = "语录包中的所有消息均已存在，未新增内容。".into();
            return Ok(());
        }
        app.change(Change::ImportPack {
            categories: plan.new_categories,
            messages: plan.messages,
        })
    })
    .ok_or("窗口不可用")?
}

#[cfg(test)]
pub(super) fn check_exports(app: &mut Desktop, root: &Path) -> Result<()> {
    assert_eq!(app.view.rows, [1, 3]);
    app.view.mark_all();
    assert_eq!(app.view.marked.iter().copied().collect::<Vec<_>>(), [1, 3]);
    app.view.marked.remove(&1);
    let choices = export_choices(&app.view);
    assert_eq!(choices.len(), 4);
    let path = root.join("导出.txt");
    for (scope, expected) in [
        (Export::Marked, "中路集合"),
        (Export::Results, "中路🙂\r\n中路集合"),
        (Export::Category, "中路🙂\r\nB 点\r\n中路集合"),
        (Export::All, "旧消息\r\n中路🙂\r\nB 点\r\n中路集合"),
    ] {
        assert!(choices.iter().any(|item| item.1 == scope));
        export(app, &path, scope)?;
        assert_eq!(
            fs::read_to_string(&path)?,
            format!("\u{feff}{expected}\r\n")
        );
    }
    assert!(export(app, &root.join("data/messages.json"), Export::Backup).is_err());
    let backup = root.join("backup.json");
    export(app, &backup, Export::Backup)?;
    assert_eq!(
        &vtt_storage::read_library(&fs::read(backup)?)?.0,
        app.view.session.library()
    );
    assert_eq!(app.view.session.preview(1), [0]);
    Ok(())
}
