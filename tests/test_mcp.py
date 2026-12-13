"""Isolated desktop and real stdio/pipe tests. No UAC or keyboard injection."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time
import tomllib
from types import SimpleNamespace
import unittest
from unittest.mock import Mock, patch

os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")
from PySide6.QtWidgets import QApplication
from PySide6.QtCore import QTimer

from valorant_toxic_tamer.config_manager import ConfigManager
from valorant_toxic_tamer.mcp_control import ask
from valorant_toxic_tamer.mcp_service import McpService
from valorant_toxic_tamer.mcp_stdio import Protocol
from valorant_toxic_tamer.mcp_tools import PERMISSIONS, TOOLS
from valorant_toxic_tamer.mcp_wire import pack, unpack
from valorant_toxic_tamer.message_manager import MessageManager
from valorant_toxic_tamer.sender import Sender
from valorant_toxic_tamer.ui import MainWindow
from valorant_toxic_tamer.wheel_settings import WheelSettings


class McpTests(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.qt = QApplication.instance() or QApplication([])

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.root = Path(tmp.name)
        self.m = MessageManager(self.root / "messages.json")
        self.s = Sender(self.m, Mock())
        config = ConfigManager(self.root / "config.json")
        wheel = WheelSettings(self.root / "category-wheel.json")
        self.app = SimpleNamespace(messages=self.m, sender=self.s, window=None, wheel=None, quitting=False,
                                   _wheel_can_open=lambda: not self.s.busy, trigger=Mock(return_value=True),
                                   config=config, wheel_settings=wheel, save_settings=config.save,
                                   save_wheel_settings=wheel.save)
        self.service = McpService(self.app, self.root)
        self.addCleanup(self.service.stop)
        self.assertFalse(self.service.token)
        self.assertFalse(self.service.path.exists())
        self.service.save(True, PERMISSIONS)
        self.tools = self.service.tools
        self.tools.confirm = Mock(return_value=True)
        self.call = self.tools.call

    def test_bulk_changes_and_revision(self):
        cid = self.call("create_category", {"name": "鼓励"})["category"]
        rev = self.call("add_messages", {"messages": ["加油", "冲", "你好"]})["revision"]
        self.assertEqual(self.call("search_messages", {"query": "油"})["messages"][0]["row"], 0)
        self.call("update_messages", {"revision": rev, "changes": [{"row": 1, "text": "稳"}, {"row": 0, "text": "好"}]})
        self.assertEqual(self.m.messages, ["好", "稳", "你好"])
        with self.assertRaises(ValueError):
            self.call("delete_messages", {"revision": rev, "rows": [0]})
        self.call("move_messages", {"revision": self.tools.revision, "rows": [1, 2], "category": cid})
        self.assertEqual(self.m.category_count(cid), 2)
        self.call("rename_category", {"revision": self.tools.revision, "category": cid, "name": "问候"})
        self.assertEqual(self.call("list_categories", {})["categories"][-1]["name"], "问候")
        self.call("delete_category", {"revision": self.tools.revision, "category": cid})
        self.assertEqual(self.m.category_count("uncategorized"), 3)
        self.assertEqual(MessageManager(self.m.path).messages, self.m.messages)

    def test_atomic_edit_and_rejections(self):
        self.m.append(["A", "B"])
        rev = self.tools.revision
        for changes in ([{"row": 0, "text": "C"}, {"row": 1, "text": "D\n"}],
                        [{"row": 0, "text": "C"}, {"row": 0, "text": "D"}],
                        [{"row": 2, "text": "C"}], [{"row": True, "text": "C"}]):
            with self.assertRaises(ValueError):
                self.call("update_messages", {"revision": rev, "changes": changes})
        self.tools.confirm.return_value = False
        for name, args in (("delete_messages", {"revision": rev, "rows": [0]}),
                           ("add_messages", {"messages": ["x"], "path": "any"}),
                           ("update_settings", {"autostart": True}),
                           ("restore_backup", {"revision": rev, "backup_id": "../messages"})):
            with self.assertRaises(ValueError):
                self.call(name, args)
        self.assertEqual(self.tools.revision, rev)
        self.assertEqual(self.m.messages, ["A", "B"])
        self.s.busy = True
        with self.assertRaises(ValueError):
            self.call("pause_sending", {})
        self.assertTrue(self.call("get_status", {})["busy"])

    def test_live_preview_and_settings(self):
        a = self.m.create_category("A")
        b = self.m.create_category("B")
        self.m.append(["1", "2"], a)
        self.m.append(["3", "4"], b)
        self.call("select_categories", {"categories": [a, b]})
        self.m.advance()
        preview = self.call("preview_messages", {})["messages"]
        for item in preview:
            self.assertEqual(item["text"], self.m.current)
            self.m.advance()
        self.call("update_settings", {"cooldown": 1.2})
        self.call("set_wheel_settings", {"enabled": True, "categories": [b, a]})
        self.assertEqual(self.call("get_settings", {})["wheel"]["categories"], (b, a))
        self.assertTrue(self.call("pause_sending", {})["paused"])
        self.assertFalse(self.call("resume_sending", {})["paused"])

    def test_backup_restore_and_undo(self):
        self.m.append(["a", "b"])
        backup = self.call("create_backup", {})["backup_id"]
        self.call("delete_messages", {"revision": self.tools.revision, "rows": [1]})
        self.assertTrue(self.call("list_backups", {})["can_undo"])
        self.call("undo_last_change", {"revision": self.tools.revision})
        self.assertEqual(self.m.messages, ["a", "b"])
        self.m.append(["c"])
        with self.assertRaises(ValueError):
            self.call("undo_last_change", {"revision": self.tools.revision})
        self.call("restore_backup", {"revision": self.tools.revision, "backup_id": backup})
        self.assertEqual(self.m.messages, ["a", "b"])

    def test_only_successful_changes_rotate_snapshots(self):
        for i in range(12):
            self.call("add_messages", {"messages": [str(i)]})
        self.assertEqual(len(self.tools.snapshots()), 10)
        snapshots = self.tools.snapshots()
        self.call("update_messages", {"revision": self.tools.revision, "changes": [{"row": 0, "text": "0"}]})
        with self.assertRaises(ValueError):
            self.call("add_messages", {"messages": ["bad\nline"]})
        self.assertEqual(self.tools.snapshots(), snapshots)
        self.assertIsNone(self.m._change_backup)
        self.call("undo_last_change", {"revision": self.tools.revision})
        self.assertEqual(self.m.count, 11)

    def test_first_change_keeps_original_legacy_backup(self):
        original = b'["legacy"]'
        self.m.path.write_bytes(original)
        self.app.messages = self.s.messages = MessageManager(self.m.path)
        self.service.save(True, PERMISSIONS)
        self.service.tools.call("add_messages", {"messages": ["new"]})
        self.assertEqual(next(self.root.glob("messages.legacy-*.json")).read_bytes(), original)
        self.assertEqual(self.service.tools.snapshots()[0].read_bytes(), original)

    def test_corrupt_config_and_invalid_credentials_fail_closed(self):
        self.service.stop()
        self.service.path.write_text('{"permissions":["send"],"token":"invalid"}')
        other = McpService(self.app, self.root)
        self.addCleanup(other.stop)
        self.assertFalse(other.token)
        self.assertIsNone(other.server)
        self.assertTrue(other.error)

    def test_send_requires_confirmation_and_stable_state(self):
        self.m.append(["A"])
        self.tools.confirm.return_value = False
        with self.assertRaises(ValueError):
            self.call("send_next", {"channel": "team"})
        self.tools.confirm.return_value = True
        with patch("valorant_toxic_tamer.mcp_control.QTimer.singleShot") as timer:
            self.call("send_next", {"channel": "all"})
            self.m.append(["B"])
            timer.call_args.args[1]()
            self.app.trigger.assert_not_called()
            self.call("send_next", {"channel": "team"})
            timer.call_args.args[1]()
            self.app.trigger.assert_called_once_with("team")
            self.call("send_next", {"channel": "all"})
            self.service.stop()
            timer.call_args.args[1]()
            self.app.trigger.assert_called_once()

    def test_confirmation_timeout_defaults_to_rejection(self):
        class FastTimer(QTimer):
            def start(self, milliseconds):
                super().start(10)

        with patch("valorant_toxic_tamer.mcp_control.QTimer", FastTimer):
            self.assertFalse(ask("超时测试", "不应自动同意"))

    def test_pending_send_is_canceled_by_pause_or_expiry(self):
        self.m.append(["A"])
        with patch("valorant_toxic_tamer.mcp_control.QTimer.singleShot") as timer:
            self.call("send_next", {"channel": "team"})
            self.call("pause_sending", {})
            timer.call_args.args[1]()
            self.call("resume_sending", {})
            self.call("send_next", {"channel": "team"})
            with patch("valorant_toxic_tamer.mcp_control.time.monotonic", return_value=float("inf")):
                timer.call_args.args[1]()
        self.app.trigger.assert_not_called()

    def test_session_permissions_and_configs(self):
        service = self.service
        old = service.token
        service.save(True, {"status"}, reset=True)
        self.assertNotEqual(old, service.token)
        self.assertEqual({t["name"] for t in service.tools.available()}, {"get_status", "get_settings"})
        with self.assertRaises(ValueError):
            service.tools.call("list_messages", {})
        config = tomllib.loads(service.client_config(True))["mcp_servers"]["valorant_toxic_tamer"]
        self.assertEqual(config, json.loads(service.client_config())["mcpServers"]["valorant_toxic_tamer"])
        self.assertEqual(config["env"]["VTT_MCP_TOKEN"], service.token)
        service.stop()
        other = McpService(self.app, self.root)
        self.addCleanup(other.stop)
        self.assertEqual(other.token, config["env"]["VTT_MCP_TOKEN"])
        other.save(False, set())
        self.assertFalse(other.token)
        self.assertNotIn(config["env"]["VTT_MCP_TOKEN"], other.path.read_text())

    def test_authentication_and_protocol(self):
        packet = pack("key", b"challenge", {"name": "hello"})
        for key, context in (("wrong", b"challenge"), ("key", b"different")):
            with self.assertRaises(ValueError):
                unpack(key, context, packet)
        protocol = Protocol("")
        msg = {"jsonrpc": "2.0", "id": 0, "method": "tools/list"}
        self.assertIn("error", protocol.handle(msg))
        self.assertIsNone(protocol.handle({"jsonrpc": "2.0", "method": "notifications/initialized"}))
        self.assertIn("error", protocol.handle(msg))

    def test_window_refresh_and_settings(self):
        w = MainWindow(self.m, self.app.config, self.s, self.app.save_settings,
                       wheel_settings=self.app.wheel_settings, mcp_service=lambda: self.service)
        self.app.window = w
        try:
            w.show()
            w.tabs.setCurrentIndex(1)
            w.settings.open_mcp()
            self.qt.processEvents()
            d = w.settings.mcp_dialog
            self.assertTrue(d.copy_json.isEnabled())
            self.call("add_messages", {"messages": ["甲", "乙"]})
            self.assertEqual(w.management.list_widget.count(), 2)
            w.settings.cooldown.setText("1.1")
            with self.assertRaises(ValueError):
                self.call("update_settings", {"cooldown": 1})
            d.enabled.setChecked(False)
            d.save_button.click()
            self.assertFalse(self.service.token)
        finally:
            w.shutdown()
            w.hide()
            w.deleteLater()
            self.qt.processEvents()

    def test_real_stdio_pipe(self):
        program = os.getenv("VTT_TEST_EXE")
        command = [program] if program else [sys.executable, str(Path(__file__).resolve().parents[1] / "main.py")]
        batch = ["中文" * 400] * 120
        messages = [
            {"id": 0, "method": "initialize", "params": {"protocolVersion": "2025-11-25"}},
            {"method": "notifications/initialized"}, {"id": 1, "method": "tools/list"},
            {"id": 2, "method": "tools/call", "params": {"name": "add_messages", "arguments": {"messages": ["你好"]}}},
            {"id": 3, "method": "tools/call", "params": {"name": "list_messages"}},
            {"id": 4, "method": "tools/call", "params": {"name": "add_messages", "arguments": {"messages": batch}}},
            {"id": 5, "method": "tools/call", "params": {"name": "list_messages", "arguments": {"limit": 150}}},
        ]
        data = "".join(json.dumps({"jsonrpc": "2.0", **m}) + "\n" for m in messages).encode()
        with subprocess.Popen([*command, "--mcp-stdio"], env={**os.environ, "VTT_MCP_TOKEN": self.service.token},
                              stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE) as process:
            from concurrent.futures import ThreadPoolExecutor
            with ThreadPoolExecutor(1) as executor:
                io = executor.submit(process.communicate, data, timeout=25)
                while not io.done():
                    self.qt.processEvents()
                    time.sleep(.005)
                try:
                    out, err = io.result()
                except subprocess.TimeoutExpired:
                    process.kill()
                    raise
            self.assertEqual(process.returncode, 0, err)
        responses = [json.loads(line) for line in out.splitlines()]
        self.assertEqual(len(responses), 6, (out[:256], err))
        self.assertIn("result", responses[1], responses)
        self.assertEqual(len(responses[1]["result"]["tools"]), len(TOOLS))
        self.assertIn("你好", responses[3]["result"]["content"][0]["text"])
        self.assertEqual(len(json.loads(responses[5]["result"]["content"][0]["text"])["messages"]), 121)
        self.assertEqual(self.m.messages, ["你好", *batch])
        self.assertNotIn("你好", str(self.service.history))
