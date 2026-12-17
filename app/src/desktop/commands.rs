//! MCP calls are serialized on the GUI thread. Never hold a desktop borrow
//! while a confirmation dialog pumps nested window messages.
use super::*;
use crate::mcp::{Service, catalog};
use serde_json::{Value, json};
use std::{collections::HashSet, time::Duration};
use vtt_core::{ALL, Change, Settings, UNCATEGORIZED, WheelSettings, sender::Channel};
use vtt_storage::snapshots;
use windows::Win32::System::Com::CoCreateGuid;

pub(super) const SEND_TIMER: usize = 8;

pub(super) struct Pending {
    channel: Channel,
    row: usize,
    revision: String,
    due: Instant,
}

enum Operation {
    Read(Value),
    Change(Change, Value),
    Backup,
    Select(Vec<String>),
    Pause(bool),
    Configure(Settings),
    Wheel(WheelSettings),
    Send(Channel, usize),
}

pub(super) fn dispatch(hwnd: HWND, confirm: impl FnOnce(HWND, &str) -> bool) {
    let Some(call) = access(|a| a.mcp.as_ref()?.receive()).flatten() else {
        return;
    };
    let result = process(hwnd, &call.request, confirm, || call.reply.is_closed());
    let name = catalog::known_name(call.request["name"].as_str().unwrap_or_default());
    let status = match (name, result.is_ok()) {
        (_, false) => "未完成",
        ("send_next", true) => "已排队，未验证送达",
        ("tools/list", true) => "已连接",
        _ => "成功",
    };
    access(|app| {
        app.journal.mcp(name, status);
        if let Some(dialog) = app.history_window {
            unsafe {
                let _ = PostMessageW(Some(dialog), dialogs::REFRESH_HISTORY, WPARAM(0), LPARAM(0));
            }
        }
    });
    let response = match result {
        Ok(result) => json!({"result":result}),
        Err(error) => json!({"error":error.to_string()}),
    };
    let _ = call.reply.send(response);
}

fn process(
    hwnd: HWND,
    request: &Value,
    confirm: impl FnOnce(HWND, &str) -> bool,
    cancelled: impl Fn() -> bool,
) -> Result<Value> {
    let name = request["name"].as_str().ok_or("缺少工具名称。")?;
    let args = &request["arguments"];
    let (op, prompt, before) = access(|app| -> Result<_> {
        let (op, prompt) = app.prepare(name, args)?;
        if prompt.is_some() {
            app.modal = true;
        }
        Ok((op, prompt, app.revision()?))
    })
    .ok_or("程序忙，请稍后再试。")??;
    let accepted = prompt
        .as_ref()
        .is_none_or(|text| !cancelled() && confirm(hwnd, text));
    let mut changed = false;
    let result = access(|app| -> Result<_> {
        if prompt.is_some() {
            app.modal = false;
        }
        if !accepted || cancelled() {
            return Err("用户拒绝、请求已取消或确认超时。".into());
        }
        if before != app.revision()? {
            return Err("确认期间状态发生变化，已取消。".into());
        }
        let mut value = match op {
            Operation::Read(value) => value,
            op => {
                app.require_idle(name)?;
                let value = app.apply_operation(hwnd, op)?;
                changed = true;
                value
            }
        };
        if name != "tools/list" {
            value["revision"] = json!(app.revision()?);
        }
        Ok(value)
    })
    .ok_or("桌面程序不可用。")??;
    if changed {
        refresh(hwnd);
    }
    Ok(result)
}

impl Desktop {
    fn service(&self) -> Result<&Service> {
        self.mcp.as_ref().ok_or_else(|| "服务已停止。".into())
    }
    fn revision(&self) -> Result<String> {
        Ok(format!(
            "{}-{}",
            self.service()?.session,
            self.view.session.revision()
        ))
    }
    fn idle(&self) -> bool {
        !self.modal
            && !self.sender.busy()
            && self.overlay.is_none()
            && self.game_target.is_none()
            && !self.view.wheel.sorting
    }
    fn require_idle(&self, name: &str) -> Result<()> {
        if !self.idle() || (self.pending.is_some() && name != "pause_sending") {
            return Err("正在输入、确认、编辑或选择类别，请稍后再试。".into());
        }
        Ok(())
    }

    fn prepare(&self, name: &str, args: &Value) -> Result<(Operation, Option<String>)> {
        let service = self.service()?;
        if name == "tools/list" {
            return Ok((Operation::Read(catalog::list(&service.grants)), None));
        }
        let grant = catalog::check(&service.grants, name, args)?;
        if matches!(grant, "status" | "read") || name == "list_backups" {
            return Ok((Operation::Read(self.query(name, args)?), None));
        }
        self.require_idle(name)?;
        if let Some(rev) = args["revision"].as_str()
            && rev != self.revision()?
        {
            return Err("消息库已经变化，请重新查询后再操作。".into());
        }
        let local = self.local.as_ref().ok_or("未打开本地库。")?;
        let session = &self.view.session;
        let lib = session.library();
        let category = args["category"].as_str().unwrap_or(UNCATEGORIZED);
        if category == ALL || lib.category_name(category).is_none() {
            return Err("请选择已有的实际类别。".into());
        }
        let mut seen = HashSet::new();
        let mut row = |v: &Value| -> Result<usize> {
            let index = v.as_u64().ok_or("缺少行号")? as usize;
            if index >= lib.messages.len() || !seen.insert(index) {
                return Err("行号重复或超出范围。".into());
            }
            Ok(index)
        };
        let mut prompt = None;
        let op = match name {
            "create_backup" => Operation::Backup,
            "pause_sending" | "resume_sending" => Operation::Pause(name == "pause_sending"),
            "select_categories" => {
                Operation::Select(serde_json::from_value(args["categories"].clone())?)
            }
            "send_next" => {
                if !self.view.enabled || !local.hotkeys.enabled() {
                    return Err("请先在设置中启用本次运行的游戏发送快捷键。".into());
                }
                if self.sender.paused() || !self.sender.cooldown_remaining().is_zero() {
                    return Err("已暂停或正在冷却。".into());
                }
                let index = *session.preview(1).first().ok_or("没有可发送的消息。")?;
                let text = &lib.messages[index].text;
                if text.chars().count() > 500 {
                    return Err("消息过长，无法完整确认。".into());
                }
                let (channel, target) = if args["channel"] == "team" {
                    (Channel::Team, "队伍")
                } else {
                    (Channel::All, "全体")
                };
                prompt = Some(format!(
                    "单次发送到【{target}】。允许后请在 5 秒内切回游戏并关闭聊天框，未切回将取消。\r\n\r\n{text}"
                ));
                Operation::Send(channel, index)
            }
            "update_settings" => {
                if args.as_object().is_none_or(|v| v.is_empty()) {
                    return Err("请指定要修改的设置。".into());
                }
                let mut cfg = local.config.clone();
                if let Some(v) = args["team_hotkey"].as_str() {
                    cfg.team_hotkey = v.into();
                }
                if let Some(v) = args["all_hotkey"].as_str() {
                    cfg.all_hotkey = v.into();
                }
                if let Some(v) = args["cooldown"].as_f64() {
                    cfg.cooldown = v;
                }
                cfg.validate()?;
                prompt = Some(format!(
                    "修改发送设置？\r\n队伍 {}，全体 {}，冷却 {} 秒",
                    cfg.team_hotkey, cfg.all_hotkey, cfg.cooldown
                ));
                Operation::Configure(cfg)
            }
            "set_wheel_settings" => {
                let wheel: WheelSettings = serde_json::from_value(args.clone())?;
                wheel.validate()?;
                let names = wheel
                    .categories
                    .iter()
                    .map(|id| lib.category_name(id).ok_or("类别不存在。"))
                    .collect::<std::result::Result<Vec<_>, _>>()?;
                prompt = Some(format!(
                    "{}浮动轮盘并保存以下顺序？\r\n{}",
                    if wheel.enabled { "启用" } else { "关闭" },
                    names.join(" → ")
                ));
                Operation::Wheel(wheel)
            }
            "add_messages" => {
                let lines: Vec<String> = serde_json::from_value(args["messages"].clone())?;
                let added = lines.len();
                Operation::Change(
                    Change::Append(category.into(), lines),
                    json!({"added":added}),
                )
            }
            "update_messages" => {
                let mut edits = Vec::new();
                for item in args["changes"].as_array().ok_or("缺少修改列表")? {
                    edits.push((
                        row(&item["row"])?,
                        item["text"].as_str().ok_or("缺少正文")?.into(),
                    ));
                }
                Operation::Change(Change::Edit(edits), json!({}))
            }
            "move_messages" | "delete_messages" => {
                let rows = args["rows"]
                    .as_array()
                    .ok_or("缺少行号")?
                    .iter()
                    .map(row)
                    .collect::<Result<Vec<_>>>()?;
                let change = if name == "delete_messages" {
                    let examples = rows
                        .iter()
                        .take(5)
                        .map(|i| lib.messages[*i].text.chars().take(100).collect::<String>())
                        .collect::<Vec<_>>()
                        .join("\r\n");
                    prompt = Some(format!(
                        "确定删除 {} 条消息？以下最多显示五条。\r\n{examples}",
                        rows.len()
                    ));
                    Change::Delete(rows)
                } else {
                    Change::Move(rows, category.into())
                };
                Operation::Change(change, json!({}))
            }
            "create_category" => {
                let id = format!("{:032x}", unsafe { CoCreateGuid()? }.to_u128());
                let response = json!({"category":id});
                Operation::Change(
                    Change::Create(Category {
                        id,
                        name: args["name"].as_str().ok_or("缺少名称")?.into(),
                    }),
                    response,
                )
            }
            "rename_category" => Operation::Change(
                Change::Rename(
                    category.into(),
                    args["name"].as_str().ok_or("缺少名称")?.into(),
                ),
                json!({}),
            ),
            "delete_category" => {
                if category == UNCATEGORIZED {
                    return Err("不能删除未分类。".into());
                }
                prompt = Some(format!(
                    "删除「{}」并将 {} 条消息移入未分类？",
                    lib.category_name(category).ok_or("类别不存在")?,
                    session.count(category)
                ));
                Operation::Change(Change::Remove(category.into()), json!({}))
            }
            "restore_backup" | "undo_last_change" => {
                let id = if name == "undo_last_change" {
                    service
                        .undo
                        .as_ref()
                        .filter(|(rev, _)| *rev == session.revision())
                        .map(|(_, id)| id.as_str())
                        .ok_or("没有可安全撤销的修改。")?
                } else {
                    args["backup_id"].as_str().ok_or("缺少备份 ID")?
                };
                let previous = snapshots::load(&local.dir, id)?;
                prompt = Some(format!(
                    "使用 {id} 覆盖消息库？\r\n当前 {} 条，恢复后 {} 条。",
                    lib.messages.len(),
                    previous.messages.len()
                ));
                Operation::Change(Change::Restore(previous), json!({}))
            }
            _ => return Err("未知工具。".into()),
        };
        Ok((op, prompt))
    }

    fn apply_operation(&mut self, hwnd: HWND, op: Operation) -> Result<Value> {
        let local = self.local.as_ref().ok_or("未打开本地库。")?;
        match op {
            Operation::Read(_) => unreachable!(),
            Operation::Backup => {
                Ok(json!({"backup_id":snapshots::manual(&local.dir,self.view.session.library())?}))
            }
            Operation::Change(change, mut result) => {
                let local = self.local.as_mut().ok_or("未打开本地库。")?;
                let Some(id) = local.file.commit_mcp(&mut self.view.session, change)? else {
                    return Ok(json!({"changed":false}));
                };
                local.reload(&mut self.view);
                if let Some(service) = self.mcp.as_mut() {
                    service.undo = Some((self.view.session.revision(), id.clone()));
                }
                self.view.status = "MCP 已修改消息库，原库已自动备份。".into();
                result["changed"] = json!(true);
                result["backup_id"] = json!(id);
                Ok(result)
            }
            Operation::Select(ids) => {
                self.view.choose(&ids)?;
                Ok(json!({"categories":ids}))
            }
            Operation::Pause(value) => {
                self.cancel_pending(hwnd);
                self.set_paused(value)?;
                self.view.status = if value {
                    "MCP 已暂停发送。"
                } else {
                    "MCP 已解除暂停。"
                }
                .into();
                Ok(json!({"paused":value}))
            }
            Operation::Configure(cfg) => {
                self.configure(hwnd, cfg, self.view.enabled)?;
                Ok(json!({"saved":true}))
            }
            Operation::Wheel(wheel) => {
                self.set_presets(hwnd, wheel)?;
                Ok(json!({"saved":true}))
            }
            Operation::Send(channel, row) => {
                let revision = self.revision()?;
                if self.view.session.preview(1) != [row]
                    || !self.view.enabled
                    || self.sender.paused()
                {
                    return Err("发送状态已变化。".into());
                }
                let due = Instant::now() + Duration::from_secs(5);
                if unsafe { SetTimer(Some(hwnd), SEND_TIMER, 5000, None) } == 0 {
                    return Err("无法启动发送计时器。".into());
                }
                self.pending = Some(Pending {
                    channel,
                    row,
                    revision,
                    due,
                });
                let state = "已确认，等待切回游戏";
                if let Some(service) = self.mcp.as_mut() {
                    service.last_send = state;
                }
                self.view.status = state.into();
                Ok(json!({"state":state,"delivery_verified":false}))
            }
        }
    }
    pub(super) fn cancel_pending(&mut self, hwnd: HWND) {
        if self.pending.take().is_some() {
            unsafe {
                let _ = KillTimer(Some(hwnd), SEND_TIMER);
            }
            if let Some(service) = self.mcp.as_mut() {
                service.last_send = "已取消或未能启动输入";
            }
            self.view.status = "已取消 MCP 发送请求。".into();
        }
    }
    pub(super) fn submit_pending(&mut self, hwnd: HWND) {
        if let Some(channel) = self.take_pending(hwnd, Instant::now())
            && self.begin_input(hwnd, channel)
            && let Some(service) = self.mcp.as_mut()
        {
            service.last_send = "输入已启动，未验证送达";
        }
    }
    fn take_pending(&mut self, hwnd: HWND, now: Instant) -> Option<Channel> {
        let p = self.pending.as_ref()?;
        if now < p.due {
            let remaining = (p.due - now).as_millis() as u32 + 1;
            if unsafe { SetTimer(Some(hwnd), SEND_TIMER, remaining, None) } == 0 {
                self.cancel_pending(hwnd);
            }
            return None;
        }
        let valid = now.duration_since(p.due) <= Duration::from_secs(1)
            && self.idle()
            && self.view.enabled
            && self.local.as_ref().is_some_and(|l| l.hotkeys.enabled())
            && !self.sender.paused()
            && self
                .service()
                .is_ok_and(|s| catalog::allowed(&s.grants, "send"))
            && self.revision().is_ok_and(|r| r == p.revision)
            && self.view.session.preview(1) == [p.row];
        let channel = p.channel;
        self.cancel_pending(hwnd);
        valid.then_some(channel)
    }
}

#[cfg(test)]
pub(super) fn check_local_guards(hwnd: HWND) -> Result<()> {
    let call = |name: &str, arguments: Value| {
        process(
            hwnd,
            &json!({"name":name,"arguments":arguments}),
            |_, _| true,
            || false,
        )
    };
    let created = call("create_category", json!({"name":"临时"}))?;
    let delete = json!({"name":"delete_category","arguments":{"category":created["category"],"revision":created["revision"]}});
    let cancelled = std::cell::Cell::new(false);
    assert!(
        process(
            hwnd,
            &delete,
            |_, _| {
                cancelled.set(true);
                true
            },
            || cancelled.get()
        )
        .is_err()
    );
    assert_eq!(
        call("list_categories", json!({}))?["revision"],
        created["revision"]
    );
    let deleted = process(hwnd, &delete, |_, text| text.contains("临时"), || false)?;
    assert_eq!(deleted["changed"], true);
    access(|app| app.modal = true);
    assert!(call("add_messages", json!({"messages":["拒绝"]})).is_err());
    access(|app| app.modal = false);
    access(|app| app.change(Change::Edit(vec![(0, "手动修改".into())]))).unwrap()?;
    let backups = call("list_backups", json!({}))?;
    assert_eq!(backups["can_undo"], false);
    assert!(call("undo_last_change", json!({"revision":backups["revision"]})).is_err());
    access(|app| -> Result<()> {
        let value = Operation::Send(Channel::Team, 0);
        assert!(app.apply_operation(hwnd, value).is_err());
        app.pending = Some(Pending {
            channel: Channel::Team,
            row: 0,
            revision: app.revision()?,
            due: Instant::now(),
        });
        app.submit_pending(hwnd);
        assert!(app.pending.is_none() && !app.sender.busy());
        Ok(())
    })
    .unwrap()
}

#[test]
#[ignore = "requires an interactive desktop with spare F-keys"]
fn mcp_send_guard() -> Result<()> {
    // This test stops at the channel decision. No input worker or game window.
    let dir = tempfile::tempdir()?;
    let (view, local) = Local::open(dir.path().into())?;
    let hwnd = create(view, Some(local))?;
    access(|app| -> Result<()> {
        app.change(Change::Append(
            UNCATEGORIZED.into(),
            vec!["测试消息".into()],
        ))?;
        app.mcp = Some(Service::start(hwnd, [true; 10])?);
        let mut settings = Settings::default();
        for a in 1..11 {
            for b in a + 1..=11 {
                settings.team_hotkey = format!("F{a}");
                settings.all_hotkey = format!("F{b}");
                if app.configure(hwnd, settings.clone(), true).is_ok() {
                    return Ok(());
                }
            }
        }
        Err("没有两个可用的快捷键。".into())
    })
    .unwrap()?;
    let send = |allow: bool| {
        process(
            hwnd,
            &json!({"name":"send_next","arguments":{"channel":"all"}}),
            |_, text| {
                assert!(text.contains("全体") && text.contains("测试消息"));
                allow
            },
            || false,
        )
    };
    assert!(send(false).is_err());
    assert_eq!(send(true)?["delivery_verified"], false);
    assert!(send(true).is_err());
    access(|app| {
        let due = app.pending.as_ref().unwrap().due;
        assert_eq!(app.take_pending(hwnd, due - Duration::from_secs(2)), None);
        assert_eq!(app.take_pending(hwnd, due), Some(Channel::All));
        assert_eq!(app.take_pending(hwnd, due), None);
    });
    send(true)?;
    access(|app| {
        let due = app.pending.as_ref().unwrap().due;
        assert_eq!(app.take_pending(hwnd, due + Duration::from_secs(2)), None);
    });
    send(true)?;
    access(|app| {
        let due = app.pending.as_ref().unwrap().due;
        app.change(Change::Edit(vec![(0, "另一条测试消息".into())]))
            .unwrap();
        assert_eq!(app.take_pending(hwnd, due), None);
        assert!(!app.sender.busy());
    });
    send(true)?;
    unsafe {
        let dialog = CreateDialogParamW(
            Some(HINSTANCE(GetModuleHandleW(None)?.0)),
            PCWSTR(105 as _),
            Some(hwnd),
            None,
            LPARAM(0),
        )?;
        access(|app| -> Result<()> {
            let old = app.revision()?;
            dialogs::update_mcp(dialog, hwnd, 25, app)?;
            assert!(app.pending.is_none() && !app.sender.busy());
            assert_ne!(old, app.revision()?);
            Ok(())
        })
        .unwrap()?;
        DestroyWindow(dialog)?;
        DestroyWindow(hwnd)?;
    }
    DESKTOP.with(|state| state.borrow_mut().take());
    Ok(())
}
