"""Local desktop listener. No TCP port, no desktop commands outside the tool catalog."""
from collections import deque
from datetime import datetime
import json
import logging
from pathlib import Path
import re
import secrets
import sys

from PySide6.QtCore import QObject, QTimer, Signal
from PySide6.QtNetwork import QLocalServer

from .config_manager import atomic_json
from .mcp_control import DesktopTools
from .mcp_tools import DEFAULT_PERMISSIONS, PERMISSIONS, TOOLS
from .mcp_wire import LIMIT, pack, pipe_name, unpack

logger = logging.getLogger("ValorantToxicTamer.mcp")


class McpService(QObject):
    changed = Signal()

    def __init__(self, app, directory):
        super().__init__()
        self.app = app
        self.path = directory / "mcp.json"
        self.permissions = set(DEFAULT_PERMISSIONS)
        self.server = self.tools = None
        self.token = ""
        self.history = deque(maxlen=100)
        self.clients = set()
        self.handling = False
        self.error = ""
        if self.path.exists():
            try:
                value = json.loads(self.path.read_text(encoding="utf-8"))
                permissions, token = value["permissions"], value["token"]
                if (not isinstance(permissions, list) or not set(permissions) <= PERMISSIONS.keys()
                        or not isinstance(token, str) or (token and not re.fullmatch("[0-9a-f]{64}", token))):
                    raise ValueError
                self.permissions = set(permissions)
                if token:
                    self.start(token)
            except (OSError, KeyError, TypeError, ValueError, RecursionError):
                self.error = "MCP 配置无效或监听失败，服务已关闭。请重新保存。"

    def start(self, token):
        server = QLocalServer(self)
        server.setSocketOptions(QLocalServer.SocketOption.UserAccessOption)
        server.newConnection.connect(self.accept)
        if not server.listen(pipe_name(token)):
            server.deleteLater()
            raise ValueError("无法启动本机 MCP 服务。")
        self.token, self.server = token, server
        self.tools = DesktopTools(self.app, self.permissions.copy(), self.record)

    def stop(self):
        if self.server:
            self.tools.permissions.clear()
            self.server.close()
            self.server.deleteLater()
            self.server = self.tools = None
        for sock in tuple(self.clients):
            sock.abort()
        self.token = ""

    def save(self, enabled, permissions, reset=False):
        if not set(permissions) <= PERMISSIONS.keys():
            raise ValueError("未知权限。")
        token = (self.token if not reset and self.token else secrets.token_hex(32)) if enabled else ""
        self.stop()
        self.permissions = set(permissions)
        try:
            if token:
                self.start(token)
            atomic_json(self.path, {"permissions": sorted(permissions), "token": token})
        except (ValueError, OSError):
            self.stop()
            self.error = "保存失败，本次运行已停用。重启前请检查原配置。"
            self.changed.emit()
            raise
        self.error = ""
        self.record("MCP", "已启用" if enabled else "已关闭，旧凭据失效")

    def client_config(self, toml=False):
        if not self.token:
            raise ValueError("请先启用并保存 MCP 服务。")
        exe, args = Path(sys.executable), ["--mcp-stdio"]
        if not getattr(sys, "frozen", False):
            exe = exe.with_name("python.exe")
            args.insert(0, str(Path(__file__).resolve().parents[1] / "main.py"))
        if toml:
            return ('[mcp_servers.valorant_toxic_tamer]\ncommand = ' + json.dumps(str(exe), ensure_ascii=False)
                    + '\nargs = ' + json.dumps(args, ensure_ascii=False)
                    + '\nenv = { VTT_MCP_TOKEN = "' + self.token + '" }\n')
        return json.dumps({"mcpServers": {"valorant_toxic_tamer": {
            "command": str(exe), "args": args, "env": {"VTT_MCP_TOKEN": self.token}}}}, ensure_ascii=False, indent=2)

    def record(self, name, result):
        logger.info("%s %s", name, result)
        self.history.appendleft(f"{datetime.now():%H:%M:%S}   {name}   {result}")
        self.changed.emit()

    def accept(self):
        while self.server and self.server.hasPendingConnections():
            sock = self.server.nextPendingConnection()
            if len(self.clients) >= 8:
                sock.abort()
                sock.deleteLater()
                continue
            self.clients.add(sock)
            sock.setReadBufferSize(LIMIT)
            sock.disconnected.connect(lambda s=sock: self.drop(s))
            timer = QTimer(sock)
            timer.setSingleShot(True)
            timer.timeout.connect(sock.abort)
            timer.start(5000)
            sock.readyRead.connect(lambda s=sock, t=timer: self.receive(s, t))
            self.receive(sock, timer)

    def drop(self, sock):
        self.clients.discard(sock)
        sock.deleteLater()

    def receive(self, sock, timer):
        if sock not in self.clients or not timer.isActive() or hasattr(sock, "answered"):
            return
        if not sock.canReadLine():
            if sock.bytesAvailable() >= LIMIT:
                sock.abort()
            return
        line = bytes(sock.readLine())
        if not hasattr(sock, "nonce"):
            if not re.fullmatch(rb"[0-9a-f]{64}\n", line) or sock.bytesAvailable():
                sock.abort()
                return
            sock.nonce = line[:-1]
            sock.challenge = secrets.token_hex(32)
            sock.write(pack(self.token, b"hello" + sock.nonce, sock.challenge))
            return
        timer.stop()
        try:
            request = unpack(self.token, b"request" + sock.challenge.encode(), line)
            if not isinstance(request, dict):
                raise ValueError
        except (ValueError, RecursionError):
            sock.abort()
            return
        if self.handling:
            response = {"error": "正在处理另一请求。"}
        else:
            self.handling = True
            try:
                response = self.dispatch(request)
            finally:
                self.handling = False
        if sock in self.clients:
            context = b"response" + sock.nonce
            try:
                data = pack(self.token, context, response)
            except ValueError:
                data = pack(self.token, context, {"error": "结果过大，请缩小查询范围。"})
            sock.write(data)
            sock.answered = True
            timer.start(5000)
            sock.disconnectFromServer()

    def dispatch(self, request):
        name = request.get("name")
        if name == "tools/list":
            self.record(name, "已连接")
            return {"result": self.tools.available()}
        if not isinstance(name, str) or name not in TOOLS:
            return {"error": "未知工具。"}
        try:
            result = self.tools.call(name, request.get("arguments"))
        except (KeyError, OSError, UnicodeError, RecursionError):
            error = "类别、数据或本地文件无效，请检查后重试。"
        except ValueError as exc:
            error = str(exc)
        except Exception:
            error = "处理失败，请先核对当前状态。"
        else:
            self.record(name, "成功")
            return {"result": result}
        self.record(name, "未完成")
        return {"error": error}
