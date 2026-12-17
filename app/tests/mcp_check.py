"""Exercise the delivered Windows-subsystem executable and the original Qt client."""
import json
import os
import subprocess
import sys

from PySide6.QtCore import QCoreApplication
from valorant_toxic_tamer.mcp_tools import TOOLS, DEFAULT_PERMISSIONS
from valorant_toxic_tamer.mcp_wire import exchange

app = QCoreApplication([])
token = os.environ["VTT_MCP_TOKEN"]
tools = exchange(token, {"name": "tools/list"})
writable = sys.argv[2] == "write"
assert tools == [tool for permission, tool in TOOLS.values() if writable or permission in DEFAULT_PERMISSIONS]
request = {"name": "preview_messages", "arguments": {}}
preview = exchange(token, request)
assert [m["row"] for m in preview["messages"]] == [1, 2, 0, 1, 2]
assert preview["messages"][0]["text"] == "中路🙂"


def rpc(method, key, **params):
    return {"jsonrpc": "2.0", "id": key, "method": method, "params": params}


def invoke(messages, secret):
    data = b"".join(json.dumps(m).encode() + b"\n" for m in messages)
    result = subprocess.run([sys.argv[1], "--mcp-stdio"], input=data, capture_output=True,
                            env=dict(os.environ, VTT_MCP_TOKEN=secret), timeout=12, check=True)
    assert not result.stderr
    assert token.encode() not in result.stdout
    return [json.loads(line) for line in result.stdout.splitlines()]


init = [rpc("initialize", 1, protocolVersion="2025-06-18"),
        {"jsonrpc": "2.0", "method": "notifications/initialized"},
        rpc("tools/list", 2)]
assert invoke(init, os.environ["REVOKED_TOKEN"] or "0" * 64)[1]["error"]["code"] == -32000
calls = [request, {"name": "get_status"}, {"name": "get_settings"}, {"name": "list_categories"},
         {"name": "search_messages", "arguments": {"query": "中路", "limit": 1}},
         {"name": "list_messages", "arguments": {"offset": 2}},
         {"name": "send_next"}, {"name": "add_messages", "arguments": {"messages": [] if writable else ["no"]}},
         {"name": "list_messages", "arguments": {"limit": True}},
         {"name": "get_status", "arguments": {"unexpected": 1}}]
messages = [rpc("tools/list", 0)] + init + [rpc("tools/call", i + 3, **call) for i, call in enumerate(calls)]
responses = invoke(messages, token)
assert [r["id"] for r in responses] == list(range(len(messages) - 1))
assert responses[0]["error"]["code"] == -32002
assert responses[1]["result"]["protocolVersion"] == "2025-06-18"
assert responses[2]["result"]["tools"] == tools
results = [r["result"] for r in responses[3:]]
assert all(r["isError"] for r in results[6:])
assert not any(r["isError"] for r in results[:6])
values = [json.loads(r["content"][0]["text"]) for r in results[:6]]
assert values[0] == preview
assert values[1]["position"] == 2 and values[1]["count"] == 3
assert values[2]["settings"]["team_hotkey"] == "F8"
assert values[3]["categories"][0]["count"] == 3
assert values[4]["total"] == 1 and values[4]["messages"][0]["row"] == 1
assert values[5]["total"] == 3 and values[5]["messages"][0]["row"] == 2
assert all(v["revision"] == preview["revision"] for v in values)
assert exchange(token, request) == preview

if not writable:
    sys.exit(0)


def call(tool, **args):
    return exchange(token, {"name": tool, "arguments": args})


def rejected(name, **args):
    try:
        call(name, **args)
    except ValueError:
        return
    raise AssertionError(name)


# Use the release stdio bridge to create a backup, then the original Qt client for edits.
backup = invoke(init + [rpc("tools/call", 3, name="create_backup")], token)[2]["result"]
assert not backup["isError"]
manual = json.loads(backup["content"][0]["text"])["backup_id"]
original = preview["revision"]
categories = []
for title in ["配合", "鼓励", "报点"]:
    result = call("create_category", name=title)
    categories.append(result["category"])
rev = result["revision"]
rejected("delete_messages", revision=original, rows=[0])
rejected("move_messages", revision=rev, rows=[0, 0], category=categories[1])
assert call("list_messages")["revision"] == rev
lines = ["消息 " + str(i) for i in range(100)]
added = call("add_messages", messages=lines, category=categories[0])
assert added["added"] == 100
edited = call("update_messages", revision=added["revision"],
              changes=[dict(row=3+i, text=line+"🙂") for i, line in enumerate(lines)])
assert call("search_messages", query="🙂", limit=2)["total"] == 101
moved = call("move_messages", revision=edited["revision"], rows=[3, 4], category=categories[1])
moved = call("move_messages", revision=moved["revision"], rows=[5], category=categories[2])
renamed = call("rename_category", revision=moved["revision"], category=categories[2], name="中路")
rev = renamed["revision"]
assert call("select_categories", categories=categories)["categories"] == categories
assert [m["row"] for m in call("preview_messages")["messages"]] == [6, 3, 5, 7, 4]
assert call("pause_sending")["paused"]
assert not call("resume_sending")["paused"]
rejected("send_next", channel="team")
rejected("update_settings", autostart=True)
rejected("delete_messages", revision=rev, rows=[1])
assert call("list_messages")["total"] == 103
deleted = call("delete_messages", revision=rev, rows=[1])
assert call("list_messages")["total"] == 102
assert call("list_backups")["can_undo"]
undone = call("undo_last_change", revision=deleted["revision"])
assert call("list_messages")["total"] == 103
assert call("update_settings", cooldown=0.7)["saved"]
assert call("set_wheel_settings", enabled=False, categories=[])["saved"]
snapshots = call("list_backups")["backups"]
assert len(snapshots) == 11 and manual in snapshots
rejected("restore_backup", backup_id="../messages", revision=undone["revision"])
restored = call("restore_backup", backup_id=manual, revision=undone["revision"])
assert restored["changed"] and call("list_messages")["total"] == 3
assert call("get_settings")["settings"]["cooldown"] == 0.7
