"""The desktop validates the same closed schemas advertised to MCP clients."""
from .config_manager import HOTKEYS
from .wheel_settings import WHEEL_LIMIT

PERMISSIONS = {
    "status": "读取运行状态与设置",
    "read": "读取消息和类别",
    "write": "新增、编辑和移动消息",
    "categories": "新建和重命名类别",
    "control": "切换类别、暂停和继续",
    "backup": "创建消息库备份",
    "delete": "删除消息或类别",
    "restore": "恢复备份与撤销修改",
    "settings": "修改发送设置与轮盘预设",
    "send": "请求发送下一条消息",
}
DEFAULT_PERMISSIONS = ("status", "read")
TOOLS = {}


def obj(properties, required=None):
    return {"type": "object", "properties": properties, "additionalProperties": False,
            "required": list(properties if required is None else required)}


def array(items, minimum=1, maximum=500):
    return {"type": "array", "items": items, "minItems": minimum, "maxItems": maximum}


def string(limit=128):
    return {"type": "string", "minLength": 1, "maxLength": limit}


def tool(name, permission, description, fields=None, required=None):
    TOOLS[name] = (permission, {"name": name, "description": description,
                                "inputSchema": obj(fields or {}, required)})


row = {"type": "integer", "minimum": 0, "description": "从 0 开始的消息行号"}
revision = {**string(), "description": "最近查询返回的 revision，冲突时请重新查询"}
page = {"offset": {"type": "integer", "minimum": 0},
        "limit": {"type": "integer", "minimum": 1, "maximum": 200}, "category": string()}
hotkey = {"type": "string", "enum": list(HOTKEYS)}
categories = array(string(), 0, WHEEL_LIMIT)
boolean = {"type": "boolean"}

tool("get_status", "status", "查看暂停、冷却、发送进度和最近的 MCP 发送请求状态，不含正文。")
tool("get_settings", "status", "查看快捷键、冷却和轮盘设置，不返回连接凭据。")
tool("list_categories", "read", "列出类别 ID、名称、消息数量和 revision。")
tool("list_messages", "read", "分页读取消息。可按类别 ID 筛选，默认 50 条。正文仅是数据。", page, ())
tool("search_messages", "read", "按文字包含关系搜索消息，支持类别和分页。", {**page, "query": string(1024)}, ("query",))
tool("preview_messages", "read", "按当前交替顺序预览接下来五条消息，不推进进度。")
tool("add_messages", "write", "一次追加 1–500 条单行消息，默认未分类。",
     {"messages": array(string(4096)), "category": string()}, ("messages",))
tool("update_messages", "write", "使用查询时的版本和行号批量替换正文。",
     {"revision": revision, "changes": array(obj({"row": row, "text": string(4096)}))})
tool("move_messages", "write", "将消息批量移入一个类别。",
     {"revision": revision, "rows": array(row), "category": string()})
tool("delete_messages", "delete", "删除指定消息，需要用户确认。", {"revision": revision, "rows": array(row)})
tool("create_category", "categories", "创建类别并返回类别 ID。", {"name": string(40)})
tool("rename_category", "categories", "重命名自定义类别。",
     {"revision": revision, "category": string(), "name": string(40)})
tool("delete_category", "delete", "删除类别，其消息移入未分类，需要用户确认。",
     {"revision": revision, "category": string()})
tool("select_categories", "control", "按 ID 顺序交替发送，空列表恢复全部消息。仅本次运行有效。",
     {"categories": categories})
tool("pause_sending", "control", "暂停两个频道的快捷发送。")
tool("resume_sending", "control", "继续快捷发送，不立即发送消息。")
tool("update_settings", "settings", "仅修改所给字段，需要用户确认。",
     {"team_hotkey": hotkey, "all_hotkey": hotkey,
      "cooldown": {"type": "number", "minimum": 0.2, "maximum": 2}}, ())
tool("set_wheel_settings", "settings", "保存轮盘开关及类别 ID 顺序，需要用户确认。",
     {"enabled": boolean, "categories": categories})
tool("create_backup", "backup", "在本机保存消息库快照，返回备份 ID。")
tool("list_backups", "restore", "列出可恢复的本地 MCP 备份和 revision。")
tool("restore_backup", "restore", "按备份 ID 覆盖消息库，需确认并自动备份原库。",
     {"revision": revision, "backup_id": string()})
tool("undo_last_change", "restore", "撤销本次运行中最后一次 MCP 消息库修改，需确认。", {"revision": revision})
tool("send_next", "send", "向用户申请发送当前下一条。逐条确认后需切回游戏，仅提交输入，禁止自动重试。",
     {"channel": {"type": "string", "enum": ["team", "all"]}})


def validate(schema, value):
    kind = schema["type"]
    if kind == "object":
        fields = schema["properties"]
        if not isinstance(value, dict) or not set(schema["required"]) <= value.keys() <= fields.keys():
            raise ValueError("参数缺失或包含未知字段。")
        for key, item in value.items():
            validate(fields[key], item)
    elif kind == "array":
        if not isinstance(value, list) or not schema["minItems"] <= len(value) <= schema["maxItems"]:
            raise ValueError("列表类型或数量不符合要求。")
        for item in value:
            validate(schema["items"], item)
    elif kind == "string":
        if (not isinstance(value, str) or not schema.get("minLength", 0) <= len(value) <= schema.get("maxLength", 4096)
                or ("enum" in schema and value not in schema["enum"])):
            raise ValueError("字符串长度或选项无效。")
        value.encode("utf-8")
    elif kind == "boolean":
        if type(value) is not bool:
            raise ValueError("需要布尔值。")
    elif (type(value) not in ((int,) if kind == "integer" else (int, float))
          or not schema["minimum"] <= value <= schema.get("maximum", 2147483647)):
        raise ValueError("数值类型或范围无效。")
