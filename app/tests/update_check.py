"""Compare the delivered EXE with the original publisher and channel selector offline."""
from dataclasses import asdict
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parents[2]))
from scripts.publish_update_manifest import build_manifest
from valorant_toxic_tamer import updater
from valorant_toxic_tamer.update_settings import REPOSITORY


def release(tag, payload):
    name = f"ValorantToxicTamer-Setup-{tag}.exe"
    url = f"https://github.com/{REPOSITORY}/releases/download/{tag}/{name}"
    asset = dict(name=name, size=len(payload), state="uploaded", browser_download_url=url,
                 digest="sha256:" + hashlib.sha256(payload).hexdigest())
    return dict(tag_name=tag, prerelease="-beta" in tag, assets=[asset])


def check():
    with tempfile.TemporaryDirectory() as tmp:
        manifest = Path(tmp) / "updates.json"
        package = Path(tmp) / "test.bin"

        def run(version, channel, *paths):
            return subprocess.run([sys.argv[1], "--verify-update", manifest, version, channel, *paths],
                                  capture_output=True, timeout=10, cwd=tmp,
                                  creationflags=subprocess.CREATE_NO_WINDOW)

        stable = release("v2.0.0", b"MZstable")
        beta = release("v2.1.0-beta.10", b"MZbeta")
        for releases in ([stable], [stable, beta]):
            feed = build_manifest(releases)
            manifest.write_text(json.dumps(feed), encoding="utf-8")
            with patch.object(updater, "_manifest_json", return_value=feed):
                for version in ("1.9", "2.0.0", "v2.1.0-beta.2", "v2.1.0"):
                    for channel in ("stable", "beta"):
                        expected = updater.latest_release(version, channel=channel)
                        process = run(version, channel)
                        assert process.returncode == 0, process.stderr
                        assert json.loads(process.stdout) == (asdict(expected) if expected else None)

        package.write_bytes(b"MZbeta")
        assert run("1.9", "beta", package).returncode == 0
        package.write_bytes(b"MZfake")
        assert run("1.9", "beta", package).returncode != 0
        package.write_bytes(b"not-exe")
        manifest.write_text(json.dumps(build_manifest([release("v2.0.0", b"not-exe")])), encoding="utf-8")
        assert run("1.9", "stable", package).returncode != 0
        print("Verified 16 offline channel selections and three package checks.")

        def rust(*args):
            return subprocess.run([sys.argv[1], *args], capture_output=True, timeout=10,
                                  cwd=tmp, creationflags=subprocess.CREATE_NO_WINDOW)

        # Exercise both feed commands against the exact EXE packaged for delivery.
        binary = Path(sys.argv[1]).resolve()
        releases = Path(tmp) / "releases.json"
        tag = "rust-v0.1.0-beta.1"
        url = f"https://github.com/{REPOSITORY}/releases/download/{tag}/vtt-preview.exe"
        asset = dict(name="vtt-preview.exe", state="uploaded", size=binary.stat().st_size,
                     browser_download_url=url, digest="sha256:" + hashlib.sha256(binary.read_bytes()).hexdigest())
        releases.write_text(json.dumps([dict(tag_name=tag, draft=False, prerelease=True,
                                            assets=[asset])]), encoding="utf-8")
        generated = rust("--build-rust-feed", releases)
        assert generated.returncode == 0, generated.stderr
        manifest.write_bytes(generated.stdout)
        assert run("0.1.0", "beta").returncode != 0
        args = ("--verify-rust-update", manifest, "0.1.0-dev")
        checked = rust(*args, "beta", binary)
        assert checked.returncode == 0, checked.stderr
        assert json.loads(checked.stdout)["url"] == url
        assert json.loads(rust(*args, "stable").stdout) is None
        assert rust(*args, "beta", package).returncode != 0
        print("Verified isolated Rust feed generation, channel selection and executable integrity.")


if __name__ == "__main__":
    check()
