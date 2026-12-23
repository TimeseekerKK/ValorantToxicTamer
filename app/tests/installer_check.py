"""Exercise the official installer in a disposable, unregistered directory."""
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
COMPILER = ROOT / ".tools/InnoSetup6/ISCC.exe"
EXE = ROOT / "target/release/ValorantToxicTamer.exe"
TEST_GUID = "9F8E42B9-71FF-473F-B92B-F8851AEAA32D"
QUIET = ["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/NOICONS"]


def run(path, *args, fail=False):
    result = subprocess.run(
        [path, *args],
        cwd=ROOT,
        timeout=60,
        creationflags=subprocess.CREATE_NO_WINDOW,
    )
    if (result.returncode == 0) == fail:
        raise AssertionError(f"{path.name} returned {result.returncode}")


def snapshot(directory):
    return {p.name: hashlib.sha256(p.read_bytes()).digest() for p in directory.iterdir()}


def check(version, exe_path=None):
    exe_source = Path(exe_path) if exe_path else EXE
    with tempfile.TemporaryDirectory(prefix="VTT 安装测试 ") as tmp:
        stage = Path(tmp)
        run(
            COMPILER,
            "/Q",
            f"/DAppVersion={version}",
            f"/DAppExe={exe_source}",
            "/DTestBuild",
            f"/DAppGuid={TEST_GUID}",
            f"/O{stage}",
            "/Fsmoke",
            ROOT / "installer/ValorantToxicTamer.iss",
        )
        setup = stage / "smoke.exe"
        target = stage / "ValorantToxicTamer"
        args = [*QUIET, "/CURRENTUSER", f"/DIR={target}"]
        base = target / "data"
        exe = target / "ValorantToxicTamer.exe"
        run(setup, *args)
        assert exe.read_bytes() == exe_source.read_bytes()
        assert (target / ".vtt-install").read_text(encoding="ascii") == TEST_GUID
        assert not base.exists()

        source = stage / "旧程序" / "data"
        source.mkdir(parents=True)
        (source / "messages.json").write_text('["中路🙂","注意侧面"]', encoding="utf-8-sig")
        config = dict(
            team_hotkey="F6",
            all_hotkey="F7",
            cooldown=0.9,
            start_hidden=False,
            autostart=True,
            font_size=14,
        )
        (source / "config.json").write_text(json.dumps(config), encoding="utf-8")
        (source / "category-wheel.json").write_text(
            '{"enabled":false,"categories":[]}', encoding="utf-8"
        )
        (source / "mcp.json").write_text("not an importable credential", encoding="utf-8")
        original = snapshot(source)
        run(exe, "--import-data", source)
        assert snapshot(source) == original
        assert not (base / "mcp.json").exists()
        assert (base / "messages.json").read_bytes() == (source / "messages.json").read_bytes()
        assert json.loads((base / "config.json").read_bytes()) == dict(
            config, autostart=False, auto_enable_hotkeys=False
        )
        run(exe, "--import-data", source, fail=True)
        assert snapshot(source) == original

        (base / "mcp.dpapi").write_bytes(b"disposable encrypted credential fixture")
        before = snapshot(base)
        lock = base / "application.lock"
        lock.touch()
        run(setup, *args, fail=True)
        lock.unlink()
        run(setup, *args)
        assert before == snapshot(base)
        assert exe.read_bytes() == exe_source.read_bytes()

        run(target / "unins000.exe", *QUIET, "/KEEPDATA=1")
        deadline = time.monotonic() + 10
        while (target / "unins000.exe").exists() and time.monotonic() < deadline:
            time.sleep(0.1)
        assert not exe.exists()
        assert not (target / "unins000.exe").exists()
        del before["mcp.dpapi"]
        assert before == snapshot(base)
        assert snapshot(source) == original
        print("Verified installation, legacy import, busy lock, reinstall and uninstall.")


if __name__ == "__main__":
    check(sys.argv[1], sys.argv[2] if len(sys.argv) > 2 else None)
