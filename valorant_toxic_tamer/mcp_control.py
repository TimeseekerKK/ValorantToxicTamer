"""Desktop-side tool dispatch. All calls run on the GUI thread."""
from datetime import datetime
import re
import secrets
import time

from PySide6.QtCore import Qt, QTimer
from PySide6.QtWidgets import QApplication, QMessageBox

from .config_manager import validate_config
from .mcp_tools import TOOLS, validate
from .message_manager import ALL_CATEGORY, UNCATEGORIZED
from .wheel_settings import validate_wheel_settings


def ask(title, details):
    from .ui_theme import style_message_box

    box = QMessageBox(QMessageBox.Icon.Question, "MCP · " + title, "",
                      QMessageBox.StandardButton.Yes | QMessageBox.StandardButton.No)
    box.setTextFormat(Qt.TextFormat.PlainText)
    box.setText(details)
    box.setDefaultButton(QMessageBox.StandardButton.No)
    style_message_box(box, QMessageBox.StandardButton.No)
    box.button(QMessageBox.StandardButton.Yes).setText("允许这一次")
    box.button(QMessageBox.StandardButton.No).setText("拒绝")
    timer = QTimer(box)
    timer.setSingleShot(True)
    timer.timeout.connect(box.reject)
    timer.start(30000)
    return box.exec() == QMessageBox.StandardButton.Yes


class DesktopTools:
    def __init__(self, app, permissions, record):
        self.app, self.permissions, self.record = app, permissions, record
        self.messages, self.sender = app.messages, app.sender
        self.session = secrets.token_hex(8)
        self.undo = None
        self.pending = False
        self.send_state = "无请求"
        self.confirm = ask

    @property
    def revision(self):
        return f"{self.session}-{self.messages.revision}"

    def available(self):
        return [tool for permission, tool in TOOLS.values() if permission in self.permissions]

    def call(self, name, args):
        if not isinstance(name, str) or name not in TOOLS:
            raise ValueError("未知工具。")
        permission, tool = TOOLS[name]
        if permission not in self.permissions:
            raise ValueError("此工具未获授权。")
        validate(tool["inputSchema"], args)
        if self.app.quitting:
            raise ValueError("程序正在退出。")
        if permission in ("status", "read") or name == "list_backups":
            with self.sender.lock:
                return {"revision": self.revision, **self.read(name, args)}
        if not self.idle() or (self.pending and name != "pause_sending"):
            raise ValueError("正在输入、导入、确认或选择类别，请稍后再试。")
        if args.get("revision", self.revision) != self.revision:
            raise ValueError("消息库已经变化，请重新查询后再操作。")
        before = self.revision
        result = self.sender.edit(lambda: self.write(name, args))
        window = self.app.window
        if window is not None:
            if before != self.revision:
                window.management.sync_categories()
                window.reload_messages()
            if window.settings_loaded:
                if name == "update_settings":
                    window.settings.load_settings()
                elif name == "set_wheel_settings":
                    window.settings.update_wheel_button()
            if window.isVisible():
                window.refresh_status()
        return {"revision": self.revision, **result}

    def idle(self):
        return (self.app._wheel_can_open() and not (self.app.wheel and self.app.wheel.visible)
                and QApplication.activePopupWidget() is None)

    def require(self, title, details):
        before = self.revision
        if not self.confirm(title, details):
            raise ValueError("用户拒绝或确认超时。")
        if not self.permissions or not self.idle() or self.revision != before:
            raise ValueError("确认期间状态发生变化，已取消。")

    def read(self, name, args):
        m, s = self.messages, self.sender
        if name == "get_status":
            return dict(paused=s.paused, busy=s.busy, cooldown_remaining=max(0, s.ready_at - s.clock()),
                        categories=m.wheel_categories, category=m.current_category,
                        position=m.position + 1 if m.current_count else 0, count=m.current_count,
                        last_send_request=self.send_state)
        if name == "get_settings":
            wheel = self.app.wheel_settings
            return dict(settings=self.app.config.value.copy(), wheel=dict(enabled=wheel.enabled, categories=wheel.categories))
        if name == "list_categories":
            return {"categories": [{**c, "count": m.category_count(c["id"])} for c in m.categories]}
        if name == "preview_messages":
            return {"messages": m.preview_current(5)}
        if name == "list_backups":
            return {"backups": [p.stem for p in self.snapshots()], "can_undo": bool(self.undo and self.undo[0] == self.revision)}
        rows = m.rows_for(args.get("category", ALL_CATEGORY))
        query = args.get("query", "").casefold()
        if query:
            rows = [i for i in rows if query in m.text_at(i).casefold()]
        start = args.get("offset", 0)
        return {"total": len(rows), "messages": [
            dict(row=i, text=m.text_at(i), category=m.category_for(i))
            for i in rows[start:start + args.get("limit", 50)]]}

    def snapshots(self):
        return sorted((p for p in self.messages.path.parent.glob("mcp-*.json")
                       if re.fullmatch(r"mcp-(auto|manual)-\d{20}-[a-f0-9]{8}\.json", p.name)
                       and not p.is_symlink() and p.is_file()), reverse=True)

    def backup_path(self, kind):
        stamp = datetime.now().strftime("%Y%m%d%H%M%S%f")
        return self.messages.path.with_name(f"mcp-{kind}-{stamp}-{secrets.token_hex(4)}.json")

    def trim_backups(self, newest):
        try:
            existing = [p for p in self.snapshots() if p.name.startswith("mcp-auto-") and p != newest]
            for old in existing[9:]:
                old.unlink(missing_ok=True)
        except OSError:
            self.record("backup", "旧快照清理失败")

    def write(self, name, args):
        m, s = self.messages, self.sender
        if name == "create_backup":
            if sum(p.name.startswith("mcp-manual-") for p in self.snapshots()) >= 20:
                raise ValueError("已有 20 份手动备份，请在数据文件夹中整理后重试。")
            path = self.backup_path("manual")
            m.export_backup(path)
            return {"backup_id": path.stem}
        if name in ("pause_sending", "resume_sending"):
            s.set_paused(name == "pause_sending")
            return {"paused": s.paused}
        if name == "select_categories":
            s.select_wheel_categories(args["categories"])
            return {"categories": m.wheel_categories}
        if name == "send_next":
            return self.request_send(args["channel"])
        if name == "update_settings":
            window = self.app.window
            if window and window.settings_loaded and window.settings.has_changes:
                raise ValueError("设置页有未保存的修改。")
            if not args:
                raise ValueError("请指定要修改的设置。")
            value = {**self.app.config.value, **args}
            validate_config(value)
            self.require("修改发送设置", f"队伍 {value['team_hotkey']}，全体 {value['all_hotkey']}，冷却 {value['cooldown']} 秒")
            self.app.save_settings(value)
            return {"saved": True}
        if name == "set_wheel_settings":
            validate_wheel_settings(args)
            titles = [m.category_name(cid) for cid in args["categories"]]
            self.require("修改轮盘", ("启用" if args["enabled"] else "关闭") + "类别轮盘\n" + " → ".join(titles))
            self.app.save_wheel_settings(args["enabled"], tuple(args["categories"]))
            return {"saved": True}

        rows = args.get("rows", [item["row"] for item in args.get("changes", [])])
        if len(set(rows)) != len(rows) or any(row >= m.count for row in rows):
            raise ValueError("行号重复或超出范围。")
        cid = args.get("category", UNCATEGORIZED)
        if cid == ALL_CATEGORY or cid not in {c["id"] for c in m.categories}:
            raise ValueError("请选择已有的实际类别。")
        library = None
        if name == "delete_messages":
            self.require("删除消息", f"确定删除 {len(rows)} 条消息？\n" +
                         "\n".join(m.text_at(i)[:100] for i in rows[:5]))
        elif name == "delete_category":
            self.require("删除类别", f"删除「{m.category_name(cid)}」并将 {m.category_count(cid)} 条消息移入未分类？")
        elif name in ("restore_backup", "undo_last_change"):
            if name == "undo_last_change":
                if not self.undo or self.undo[0] != self.revision:
                    raise ValueError("没有可安全撤销的修改。")
                backup_id = self.undo[1]
            else:
                backup_id = args["backup_id"]
            path = next((p for p in self.snapshots() if p.stem == backup_id), None)
            if path is None:
                raise ValueError("备份不存在。")
            library = m.read_backup(path)
            self.require("覆盖消息库", f"使用 {backup_id} 恢复消息库？\n当前 {m.count} 条，恢复后 {len(library['messages'])} 条。")

        before = self.revision
        path = self.backup_path("auto")
        with m.backup_on_change(path):
            result = self.mutate(name, args, rows, cid, library)
        if self.revision == before:
            return {"changed": False}
        self.undo = (self.revision, path.stem)
        self.trim_backups(path)
        return {**result, "changed": True, "backup_id": path.stem}

    def mutate(self, name, args, rows, cid, library):
        m = self.messages
        result = {}
        if name == "add_messages":
            m.append(args["messages"], cid)
            result["added"] = len(args["messages"])
        elif name == "update_messages":
            m.edit_many({item["row"]: item["text"] for item in args["changes"]})
        elif name == "move_messages":
            m.move_to_category(rows, cid)
        elif name == "delete_messages":
            m.delete_messages(rows)
        elif name == "create_category":
            result["category"] = m.create_category(args["name"])
        elif name == "rename_category":
            m.rename_category(cid, args["name"])
        elif name == "delete_category":
            m.delete_category(cid)
        elif name in ("restore_backup", "undo_last_change"):
            m.restore_backup(library)
        else:
            raise ValueError("未知操作。")
        return result

    def request_send(self, channel):
        s, m = self.sender, self.messages
        if s.paused or not m.current or s.clock() < s.ready_at:
            raise ValueError("当前暂停、冷却中或没有可发送的消息。")
        if len(m.current) > 500:
            raise ValueError("消息过长，无法完整确认。")
        snapshot = self.revision, m.current_row, s.started_count
        target = "队伍" if channel == "team" else "全体"
        self.require("单次发送", f"发送到【{target}】\n\n{m.current}\n\n允许后请在 5 秒内切回游戏并关闭聊天框。未切回将取消。")
        self.pending = True
        self.send_state = "已确认，等待切回游戏"
        deadline = time.monotonic() + 6

        def submit():
            self.pending = False
            valid = ("send" in self.permissions and time.monotonic() <= deadline and self.idle() and not s.paused
                     and snapshot == (self.revision, m.current_row, s.started_count))
            started = valid and self.app.trigger(channel)
            self.send_state = "输入已启动，未验证送达" if started else "已取消或未能启动输入"
            self.record("send_next", self.send_state)

        QTimer.singleShot(5000, submit)
        return {"state": self.send_state, "delivery_verified": False}
