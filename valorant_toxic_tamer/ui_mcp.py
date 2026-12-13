"""Non-modal so callers can test the connection with the panel open."""
from PySide6.QtWidgets import (QApplication, QDialog, QGridLayout, QHBoxLayout,
                               QListWidget, QVBoxLayout)

from .mcp_tools import PERMISSIONS
from .ui_theme import Panel, TacticalCheckBox
from .ui_widgets import action_button, label, separator


class McpDialog(QDialog):
    def __init__(self, parent, service):
        super().__init__(parent)
        self.service = service
        self.setWindowTitle("MCP 服务与权限")
        self.setMinimumWidth(580)
        outer = QVBoxLayout(self)
        outer.setContentsMargins(20, 18, 20, 18)
        outer.setSpacing(8)
        heading = QHBoxLayout()
        self.enabled = TacticalCheckBox("启用本机 MCP 服务")
        heading.addWidget(self.enabled)
        heading.addStretch()
        self.state = label("", "muted")
        heading.addWidget(self.state)
        outer.addLayout(heading)
        outer.addWidget(label("只连接当前 Windows 用户。授权读取后，客户端可能将消息发给云端模型。"
                              "配置含密钥，请勿分享。关闭服务或重置密钥会让旧配置失效。", "muted", True))
        panel = Panel()
        grid = QGridLayout(panel)
        grid.setContentsMargins(14, 12, 14, 12)
        grid.setSpacing(6)
        self.boxes = {}
        for index, (key, title) in enumerate(PERMISSIONS.items()):
            box = TacticalCheckBox(title)
            grid.addWidget(box, index % 5, index // 5)
            self.boxes[key] = box
        outer.addWidget(panel)
        outer.addWidget(label("修改消息库前自动备份。删除、恢复、改设置和发送需逐次确认。"
                              "权限独立保存，修改后请重新连接客户端。", "muted", True))
        row = QHBoxLayout()
        self.copy_toml = action_button(self, "复制 Codex 配置", lambda: self.copy(True))
        self.copy_json = action_button(self, "复制 JSON 配置", lambda: self.copy(False))
        self.reset = action_button(self, "重置密钥", self.rotate)
        for button in (self.copy_toml, self.copy_json, self.reset):
            row.addWidget(button)
        outer.addLayout(row)
        outer.addWidget(separator())
        outer.addWidget(label("本次运行记录 · 最近 100 条", "section"))
        self.log = QListWidget()
        self.log.setMinimumHeight(64)
        self.log.setMaximumHeight(98)
        outer.addWidget(self.log)
        self.notice = label("", "muted", True)
        outer.addWidget(self.notice)
        footer = QHBoxLayout()
        footer.addStretch()
        footer.addWidget(action_button(self, "关闭", self.reject))
        self.save_button = action_button(self, "保存 MCP 设置", self.save, primary=True)
        footer.addWidget(self.save_button)
        outer.addLayout(footer)
        service.changed.connect(self.refresh)

    def showEvent(self, event):
        super().showEvent(event)
        self.enabled.setChecked(bool(self.service.token))
        for key, box in self.boxes.items():
            box.setChecked(key in self.service.permissions)
        self.notice.setText(self.service.error or "先启用并保存，再复制配置到客户端。连接时请保持托盘程序运行。")
        self.refresh()

    def refresh(self):
        enabled = bool(self.service.token)
        self.state.setText("● 正在监听本机请求" if enabled else "● 已关闭")
        for button in (self.copy_toml, self.copy_json, self.reset):
            button.setEnabled(enabled)
        self.log.clear()
        self.log.addItems(list(self.service.history))

    def save(self):
        try:
            self.service.save(self.enabled.isChecked(), {key for key, box in self.boxes.items() if box.isChecked()})
            self.notice.setText("设置已保存。请重新连接客户端。" if self.service.token else "服务已关闭，旧配置已失效。")
        except (ValueError, OSError):
            self.notice.setText(self.service.error)

    def rotate(self):
        from .mcp_control import ask
        if ask("重置密钥", "重置后所有旧配置立即失效，需要重新复制配置。确定继续？"):
            try:
                self.service.save(True, self.service.permissions, reset=True)
                self.notice.setText("密钥已重置，请重新复制配置。")
            except (ValueError, OSError):
                self.notice.setText(self.service.error)

    def copy(self, toml):
        QApplication.clipboard().setText(self.service.client_config(toml))
        self.notice.setText("已复制，配置中包含密钥，请仅粘贴到可信客户端的本地配置文件。")
