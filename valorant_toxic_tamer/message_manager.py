from pathlib import Path
from contextlib import contextmanager
from dataclasses import dataclass
from copy import deepcopy
import json
import os
import unicodedata
from uuid import uuid4
from bisect import bisect_left

from .config_manager import atomic_json, atomic_text_writer, load_json

MAX_IMPORT_BYTES = 8 * 1024 * 1024
MAX_IMPORT_LINES = 20000
ALL_CATEGORY = "all"
UNCATEGORIZED = "uncategorized"


def validate_category_name(name):
    if (not isinstance(name, str) or not name.strip() or name != name.strip()
            or len(name) > 40 or any(unicodedata.category(c).startswith("C") for c in name)):
        raise ValueError("类别名称须为 1–40 个字符，不能包含控制字符或首尾空格")


def empty_library():
    return {"version": 2, "categories": [{"id": UNCATEGORIZED, "name": "未分类"}],
            "messages": [], "selected_categories": [ALL_CATEGORY]}


def upgrade_library(value):
    if isinstance(value, list):
        library = empty_library()
        library["messages"] = [{"text": text, "category": UNCATEGORIZED} for text in value]
        return library
    return value


def validate_library(value):
    if isinstance(value, list):
        validate_messages(value)
        return
    if (not isinstance(value, dict) or set(value) != {
            "version", "categories", "messages", "selected_categories"}
            or type(value["version"]) is not int or value["version"] != 2):
        raise ValueError("消息库格式或版本不受支持")
    if not isinstance(value["categories"], list) or not isinstance(value["messages"], list):
        raise ValueError("类别和消息必须是列表")
    ids, names = set(), {"全部消息"}
    for category in value["categories"]:
        if not isinstance(category, dict) or set(category) != {"id", "name"}:
            raise ValueError("类别格式不正确")
        cid, name = category["id"], category["name"]
        validate_category_name(name)
        if not isinstance(cid, str) or not cid or cid == ALL_CATEGORY or cid in ids or name.casefold() in names:
            raise ValueError("类别标识或名称重复")
        if (cid == UNCATEGORIZED) != (name == "未分类"):
            raise ValueError("不能修改内置的未分类类别")
        ids.add(cid)
        names.add(name.casefold())
    if UNCATEGORIZED not in ids:
        raise ValueError("缺少未分类类别")
    for message in value["messages"]:
        if not isinstance(message, dict) or set(message) != {"text", "category"}:
            raise ValueError("消息格式不正确")
        if not isinstance(message["category"], str) or message["category"] not in ids:
            raise ValueError("消息所属类别不存在")
        validate_messages([message["text"]])
    selected = value["selected_categories"]
    if (not isinstance(selected, list) or any(not isinstance(cid, str) for cid in selected)
            or len(selected) != len(set(selected))
            or any(cid not in ids | {ALL_CATEGORY} for cid in selected)
            or (ALL_CATEGORY in selected and len(selected) != 1)):
        raise ValueError("发送类别无效；全部消息不能与其他类别同时选择")


@dataclass(frozen=True)
class ImportPreview:
    messages: tuple[str, ...]
    unique_messages: tuple[str, ...]

    @property
    def duplicate_count(self):
        return len(self.messages) - len(self.unique_messages)


def prepare_txt_import(path: Path, existing=(), cancel=None) -> ImportPreview:
    """Read and validate without touching application data; safe in a worker."""
    def check():
        if cancel is not None and cancel.is_set():
            raise ValueError("导入已取消。")
    check()
    chunks, size = [], 0
    with path.open("rb") as stream:
        while size <= MAX_IMPORT_BYTES:
            check()
            chunk = stream.read(min(65536, MAX_IMPORT_BYTES + 1 - size))
            if not chunk:
                break
            chunks.append(chunk)
            size += len(chunk)
    raw = b"".join(chunks)
    if len(raw) > MAX_IMPORT_BYTES:
        raise ValueError("TXT 文件不能超过 8 MiB，请拆分后导入。")
    try:
        content = raw.decode("utf-8-sig")
    except UnicodeDecodeError:
        content = raw.decode("gb18030")
    lines = tuple(line.strip() for line in content.splitlines() if line.strip())
    if not lines:
        raise ValueError("TXT 文件中没有非空消息")
    if len(lines) > MAX_IMPORT_LINES:
        raise ValueError("单次最多导入 20000 条消息，请拆分后导入。")
    for offset in range(0, len(lines), 128):
        check()
        validate_messages(list(lines[offset:offset + 128]))
    check()
    return ImportPreview(lines, deduplicate_messages(lines, existing))


def deduplicate_messages(messages, existing=()):
    seen = set(existing)
    unique = []
    for line in messages:
        if line not in seen:
            unique.append(line)
            seen.add(line)
    return tuple(unique)


def validate_messages(messages):
    if not isinstance(messages, list):
        raise ValueError("消息文件必须是字符串列表")
    for message in messages:
        if not isinstance(message, str) or not message.strip():
            raise ValueError("消息不能为空")
        if any(unicodedata.category(c) in ("Cc", "Cs", "Zl", "Zp") for c in message):
            raise ValueError("每条消息只能占一行，不能包含换行、制表符或控制字符")


class MessageManager:
    def __init__(self, path: Path):
        self.path = path
        value = load_json(path, empty_library(), validate_library)
        self._legacy = isinstance(value, list)
        value = upgrade_library(value)
        self._library = value
        self._positions = {}
        self._wheel_categories = ()
        self._wheel_index = 0
        self._keys = list(range(len(value["messages"])))
        self._next_key = len(self._keys)
        self.revision = 0
        self._change_backup = None
        self.last_change = ("reset", ())
        self._rebuild()

    @staticmethod
    def _entry(text, category):
        return {"text": text, "category": category}

    def _rebuild(self):
        self._messages = [m["text"] for m in self._library["messages"]]
        self._names = {c["id"]: c["name"] for c in self._library["categories"]}
        self._rows = {cid: [] for cid in self._names}
        self._rows[ALL_CATEGORY] = list(range(len(self._messages)))
        for row, entry in enumerate(self._library["messages"]):
            self._rows[entry["category"]].append(row)
        self._positions = {cid: self._positions.get(cid, 0) % max(1, len(rows))
                           for cid, rows in self._rows.items()}

    @property
    def count(self):
        return len(self._messages)

    def text_at(self, row):
        return self._messages[row]

    def key_at(self, row):
        return self._keys[row]

    def iter_messages(self):
        return zip(self._keys, self._messages)

    def category_count(self, cid):
        return len(self._rows[cid])

    def category_offset(self, cid, row):
        rows = self._rows[cid]
        offset = bisect_left(rows, row)
        return offset if offset < len(rows) and rows[offset] == row else -1

    def current_state(self):
        cid = self.current_category
        if cid is None:
            return None, 0, 0, None, None
        position = self._positions[cid]
        row = self._rows[cid][position]
        return cid, len(self._rows[cid]), position, row, self._messages[row]

    def upcoming_in_category(self, cid, limit):
        """Read upcoming texts from the saved position, wrapping at the end."""
        rows = self._rows.get(cid)
        if not rows:
            return ()
        position = self._positions[cid]
        return tuple(self._messages[rows[(position + offset) % len(rows)]]
                     for offset in range(limit))

    def preview_current(self, limit):
        """Include the live alternation offset without advancing any cursor."""
        if self.current_category is None:
            return []
        order = self._wheel_categories or (ALL_CATEGORY,)
        result = []
        for n in range(limit):
            cid = order[(self._wheel_index + n) % len(order)]
            rows = self._rows[cid]
            row = rows[(self._positions[cid] + n // len(order)) % len(rows)]
            result.append({"row": row, "category": self.category_for(row), "text": self.text_at(row)})
        return result

    @property
    def messages(self):
        return self._messages.copy()

    @property
    def categories(self):
        return deepcopy(self._library["categories"])

    @property
    def wheel_categories(self):
        return self._wheel_categories

    def select_wheel_categories(self, categories):
        """Apply a session-only single or alternating selection. Empty selects all messages."""
        categories = tuple(categories)
        if (any(not isinstance(cid, str) or cid == ALL_CATEGORY or not self._rows.get(cid)
                for cid in categories)
                or len(categories) != len(set(categories))):
            raise ValueError("轮盘只能选择有效且有消息的类别，每个类别只能选择一次。")
        self._wheel_categories = categories
        self._wheel_index = 0

    def category_name(self, cid):
        if cid == ALL_CATEGORY:
            return "全部消息"
        return self._names[cid]

    def rows_for(self, cid):
        if cid not in self._rows:
            raise ValueError("类别不存在")
        return self._rows[cid].copy()

    def category_for(self, row):
        return self._library["messages"][row]["category"]

    @property
    def current_category(self):
        if self._wheel_categories:
            if any(not self._rows.get(cid) for cid in self._wheel_categories):
                return None
            return self._wheel_categories[self._wheel_index]
        return ALL_CATEGORY if self._rows[ALL_CATEGORY] else None

    @property
    def position(self):
        cid = self.current_category
        return self._positions[cid] if cid else 0

    @property
    def current_count(self):
        cid = self.current_category
        return len(self._rows[cid]) if cid else 0

    @property
    def current_row(self):
        cid = self.current_category
        return self._rows[cid][self._positions[cid]] if cid else None

    @property
    def index(self):
        row = self.current_row
        return row if row is not None else 0

    @index.setter
    def index(self, row):
        cid = self.current_category
        if cid and row in self._rows[cid]:
            self._positions[cid] = self._rows[cid].index(row)

    @property
    def current(self):
        row = self.current_row
        return self._messages[row] if row is not None else None

    def advance(self):
        cid = self.current_category
        if cid is None:
            return
        self._positions[cid] = (self._positions[cid] + 1) % len(self._rows[cid])
        if self._wheel_categories:
            self._wheel_index = (self._wheel_index + 1) % len(self._wheel_categories)

    @contextmanager
    def backup_on_change(self, path):
        """Take one snapshot only after validation, immediately before committing."""
        previous = self._change_backup
        self._change_backup = path
        try:
            yield
        finally:
            self._change_backup = previous

    def _commit(self, library, reset=(), *, rebuild=True,
                keys=None, change=("reset", ()), backup_path=None):
        # Public operations validate their changed values before constructing a
        # copy-on-write candidate. Full validation remains mandatory on load.
        # An unchanged library must not migrate legacy data or reset progress.
        if library == self._library:
            return False
        backups = []
        if self._legacy and (backup_path is None or self._change_backup is not None):
            backups.append(self.path.with_name(f"{self.path.stem}.legacy-{uuid4().hex}.json"))
        if self._change_backup is not None or backup_path is not None:
            backups.append(self._change_backup or backup_path)
        for backup_path in backups:
            original = self.path.read_bytes()
            created = False
            try:
                with backup_path.open("xb") as stream:
                    created = True
                    stream.write(original)
                    stream.flush()
                    os.fsync(stream.fileno())
            except OSError:
                if created:
                    backup_path.unlink(missing_ok=True)
                raise
        atomic_json(self.path, library)
        self._legacy = False
        self._library = library
        if keys is not None:
            self._keys = keys
        self.revision += 1
        self.last_change = change
        for cid in reset:
            self._positions[cid] = 0
        if rebuild:
            self._rebuild()
        else:
            if change[0] == "edit":
                for row in change[1]:
                    self._messages[row] = library["messages"][row]["text"]
            self._names = {c["id"]: c["name"] for c in library["categories"]}
            for cid in self._names:
                self._rows.setdefault(cid, [])
                self._positions.setdefault(cid, 0)
        return True

    def _category_name(self, name, excluding=None):
        name = name.strip()
        validate_category_name(name)
        if name.casefold() == "全部消息" or any(
                cid != excluding and old.casefold() == name.casefold() for cid, old in self._names.items()):
            raise ValueError("类别标识或名称重复")
        return name

    def create_category(self, name):
        cid = uuid4().hex
        name = self._category_name(name)
        library = {**self._library, "categories": self._library["categories"] + [{"id": cid, "name": name}]}
        self._commit(library, rebuild=False, change=("metadata", ()))
        return cid

    def rename_category(self, cid, name):
        if cid in (ALL_CATEGORY, UNCATEGORIZED) or cid not in self._rows:
            raise ValueError("内置类别不能重命名")
        name = self._category_name(name, cid)
        if name == self.category_name(cid):
            return False
        library = {**self._library, "categories": [
            {**c, "name": name} if c["id"] == cid else c for c in self._library["categories"]]}
        return self._commit(library, rebuild=False, change=("metadata", ()))

    def delete_category(self, cid):
        if cid in (ALL_CATEGORY, UNCATEGORIZED) or cid not in self._rows:
            raise ValueError("内置类别不能删除")
        library = self._library.copy()
        library["categories"] = [c for c in library["categories"] if c["id"] != cid]
        library["messages"] = [{**entry, "category": UNCATEGORIZED} if entry["category"] == cid else entry
                               for entry in self._library["messages"]]
        # Keep older readers able to open version 2 libraries and backups.
        library["selected_categories"] = [c for c in library["selected_categories"] if c != cid]
        return self._commit(library, (UNCATEGORIZED,), change=("metadata", ()))

    def _edit_entries(self, entries, affected, *, keys=None, change=("reset", ())):
        library = {**self._library, "messages": entries}
        return self._commit(library, set(affected) | {ALL_CATEGORY}, keys=keys, change=change,
                            rebuild=change[0] != "edit")

    def _new_keys(self, count):
        keys = list(range(self._next_key, self._next_key + count))
        self._next_key += count
        return keys

    def append(self, messages, category=UNCATEGORIZED):
        messages = list(messages)
        validate_messages(messages)
        if category == ALL_CATEGORY:
            category = UNCATEGORIZED
        if category not in self._rows:
            raise ValueError("类别不存在")
        return self._edit_entries(self._library["messages"] + [self._entry(t, category) for t in messages],
                                  (category,), keys=self._keys + self._new_keys(len(messages)),
                                  change=("append", (self.count,)))

    def edit_message(self, row, text):
        return self.edit_many({row: text})

    def edit_many(self, replacements):
        validate_messages(list(replacements.values()))
        entries = self._library["messages"].copy()
        for row, text in replacements.items():
            entries[row] = {**entries[row], "text": text}
        return self._edit_entries(entries, {entries[row]["category"] for row in replacements},
                                  change=("edit", tuple(replacements)))

    def delete_messages(self, rows):
        rows = set(rows)
        entries = self._library["messages"]
        return self._edit_entries([e for i, e in enumerate(entries) if i not in rows],
                                  {e["category"] for i, e in enumerate(entries) if i in rows},
                                  keys=[key for i, key in enumerate(self._keys) if i not in rows],
                                  change=("delete", tuple(sorted(rows))))

    def move_to_category(self, rows, category):
        if category == ALL_CATEGORY or category not in self._rows:
            raise ValueError("请选择一个实际类别")
        rows = [row for row in rows if self.category_for(row) != category]
        if not rows:
            return False
        entries = self._library["messages"].copy()
        affected = {category}
        for row in rows:
            affected.add(entries[row]["category"])
            entries[row] = {**entries[row], "category": category}
        return self._edit_entries(entries, affected, change=("move_category", tuple(rows)))

    def swap(self, row, target):
        entries = self._library["messages"].copy()
        affected = {entries[row]["category"], entries[target]["category"]}
        entries[row], entries[target] = entries[target], entries[row]
        keys = self._keys.copy()
        keys[row], keys[target] = keys[target], keys[row]
        return self._edit_entries(entries, affected, keys=keys, change=("swap", (row, target)))

    def replace(self, messages):
        validate_messages(messages)
        return self._edit_entries([self._entry(t, UNCATEGORIZED) for t in messages], self._rows,
                                  keys=self._new_keys(len(messages)))

    def import_txt(self, path: Path):
        preview = prepare_txt_import(path, self.messages)
        return self.append(preview.messages)

    def export_backup(self, path: Path):
        atomic_json(path, self._library)

    @staticmethod
    def read_backup(path: Path):
        value = json.loads(path.read_text(encoding="utf-8-sig"))
        validate_library(value)
        return upgrade_library(value)

    def restore_backup(self, library):
        validate_library(library)
        library = upgrade_library(library)
        if library == self._library:
            return None
        backup_path = self._change_backup or self.path.with_name(f"{self.path.stem}.before-restore-{uuid4().hex}.json")
        # Copy the validated snapshot so the caller cannot mutate the live library.
        library = deepcopy(library)
        next_key = self._next_key + len(library["messages"])
        keys = list(range(self._next_key, next_key))
        self._commit(library, self._rows, keys=keys, backup_path=backup_path)
        self._next_key = next_key
        return backup_path

    def export_txt(self, path: Path, category=ALL_CATEGORY):
        rows = self.rows_for(category)
        with atomic_text_writer(path, "utf-8-sig") as stream:
            stream.write("")  # Emit the BOM even for an empty category.
            for row in rows:
                stream.write(self._messages[row] + "\n")
