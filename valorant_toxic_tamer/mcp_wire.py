"""One bounded, authenticated request per local pipe connection."""
import hashlib
import hmac
import json
import secrets
import time

from PySide6.QtNetwork import QLocalSocket

LIMIT = 1024 * 1024


def pipe_name(token):
    return "VTT-MCP-" + hashlib.sha256(token.encode()).hexdigest()[:32]


def sign(token, data):
    return hmac.digest(token.encode(), data, "sha256").hex().encode()


def pack(token, context, value):
    payload = json.dumps(value, ensure_ascii=False, allow_nan=False, separators=(",", ":")).encode()
    if len(payload) > LIMIT - 66:
        raise ValueError("数据过大，请减少单次操作数量。")
    return sign(token, context + payload) + b" " + payload + b"\n"


def unpack(token, context, line):
    tag, _, body = line.rstrip(b"\n").partition(b" ")
    if not hmac.compare_digest(tag, sign(token, context + body)):
        raise ValueError("本机连接认证失败。")
    return json.loads(body.decode("utf-8"))


def exchange(token, request):
    if not token:
        raise ValueError("缺少 VTT_MCP_TOKEN，请重新复制客户端配置。")
    sock = QLocalSocket()
    sock.setReadBufferSize(LIMIT)
    sock.connectToServer(pipe_name(token))
    if not sock.waitForConnected(1500):
        raise ValueError("请启动托盘程序，启用 MCP 服务并检查客户端配置。")

    def read_line(seconds):
        deadline = time.monotonic() + seconds
        while not sock.canReadLine():
            remaining = int((deadline - time.monotonic()) * 1000)
            if (remaining <= 0 or sock.bytesAvailable() >= LIMIT or not sock.waitForReadyRead(remaining)):
                raise ValueError("本机连接中断或超时，请检查软件状态，勿自动重试。")
        return bytes(sock.readLine())

    try:
        nonce = secrets.token_hex(32).encode()
        sock.write(nonce + b"\n")
        sock.flush()
        challenge = unpack(token, b"hello" + nonce, read_line(4)).encode()
        sock.write(pack(token, b"request" + challenge, request))
        sock.flush()
        response = unpack(token, b"response" + nonce, read_line(45))
        if "error" in response:
            raise ValueError(response["error"])
        return response["result"]
    finally:
        sock.abort()
