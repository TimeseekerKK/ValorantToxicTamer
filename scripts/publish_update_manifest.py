"""Generate a validated update feed from published Releases; optionally push gh-pages.

The client never calls the GitHub API. This maintainer-only tool uses gh's login.
Run after uploading and verifying Release assets. No token is written to the feed.
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import time
from urllib.parse import urlsplit
from urllib.request import Request, urlopen

ROOT = Path(__file__).resolve().parents[1]
REPOSITORY = "TimeseekerKK/ValorantToxicTamer"
MANIFEST_URL = f"https://timeseekerkk.github.io/ValorantToxicTamer/updates.json"
MAX_INSTALLER_SIZE = 256 * 1024 * 1024
VERSION_RE = re.compile(r"v(\d+)\.(\d+)\.(\d+)(?:-beta(?:\.([1-9]\d*))?)?")


def is_official_remote(remote):
    cleaned = remote.strip().casefold().removesuffix(".git")
    repo = REPOSITORY.casefold()
    return cleaned in {f"https://github.com/{repo}", f"git@github.com:{repo}"}


def atomic_json(path, payload):
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    data = (json.dumps(payload, ensure_ascii=False, indent=2) + "\n").encode("utf-8")
    fd, tmp_name = tempfile.mkstemp(prefix=f".{path.name}.", dir=path.parent)
    try:
        with os.fdopen(fd, "wb") as stream:
            stream.write(data)
            stream.flush()
            os.fsync(stream.fileno())
        os.replace(tmp_name, path)
    except BaseException:
        try:
            os.unlink(tmp_name)
        except OSError:
            pass
        raise


def version_tuple(tag):
    match = VERSION_RE.fullmatch(tag)
    if not match:
        raise ValueError(f"无效的版本号：{tag}")
    major, minor, patch = map(int, match.groups()[:3])
    tail = match.group(4)
    if "-beta" not in tag:
        return (major, minor, patch, 1, 0)
    return (major, minor, patch, 0, int(tail) if tail else 0)


def validate_manifest(payload):
    if (
        not isinstance(payload, dict)
        or type(payload.get("schema")) is not int
        or payload["schema"] != 1
        or not isinstance(payload.get("channels"), dict)
        or set(payload["channels"]) != {"stable", "beta"}
    ):
        raise ValueError("更新清单格式无效或版本不受支持。")
    releases = {}
    for channel, item in payload["channels"].items():
        if channel == "beta" and item is None:
            continue
        if not isinstance(item, dict) or set(item) != {"version", "url", "size", "digest"}:
            raise ValueError("更新清单的版本信息不完整。")
        tag = item["version"]
        if not isinstance(tag, str) or not VERSION_RE.fullmatch(tag):
            raise ValueError("更新清单的版本号无效。")
        version = version_tuple(tag)
        if (channel == "stable") != bool(version[3]):
            raise ValueError("更新清单的版本与渠道不匹配。")
        if not isinstance(item["url"], str):
            raise ValueError("更新文件地址无效。")
        parsed = urlsplit(item["url"])
        expected_path = f"/{REPOSITORY}/releases/download/{tag}/ValorantToxicTamer-Setup-{tag}.exe"
        if (
            parsed.scheme != "https"
            or parsed.netloc != "github.com"
            or parsed.path != expected_path
            or parsed.query
            or parsed.fragment
        ):
            raise ValueError("更新文件地址不属于本项目的 GitHub Release 安装包。")
        if type(item["size"]) is not int or not (0 < item["size"] <= MAX_INSTALLER_SIZE):
            raise ValueError("更新文件大小无效或超过上限。")
        if not isinstance(item["digest"], str) or not re.fullmatch(r"sha256:[0-9a-fA-F]{64}", item["digest"]):
            raise ValueError("更新清单缺少有效的 SHA-256 校验信息。")
        releases[channel] = item
    return releases


def build_manifest(releases, digest_resolver=None):
    candidates = {"stable": [], "beta": []}
    for release in releases:
        if not isinstance(release, dict) or release.get("draft"):
            continue
        tag = release.get("tag_name")
        if not isinstance(tag, str) or not VERSION_RE.fullmatch(tag):
            continue
        version = version_tuple(tag)
        if type(release.get("prerelease")) is not bool or release["prerelease"] != (version[3] == 0):
            raise ValueError(f"Release 渠道标记与版本号不符：{tag}")
        candidates["stable" if version[3] else "beta"].append(release)
    if not candidates["stable"]:
        raise ValueError("没有已发布的正式版，不能生成更新清单。")
    channels = {}
    for channel, items in candidates.items():
        if not items:
            channels[channel] = None
            continue
        release = max(items, key=lambda item: version_tuple(item["tag_name"]))
        tag = release["tag_name"]
        name = f"ValorantToxicTamer-Setup-{tag}.exe"
        assets = [
            asset
            for asset in release.get("assets", [])
            if asset.get("name") == name and asset.get("state") == "uploaded"
        ]
        if len(assets) != 1:
            raise ValueError(f"最新 {channel} Release 缺少唯一的已上传安装包：{name}")
        asset = assets[0]
        digest = asset.get("digest")
        if digest is None and digest_resolver is not None:
            digest = digest_resolver(tag, asset)
        channels[channel] = {
            "version": tag,
            "url": asset.get("browser_download_url"),
            "size": asset.get("size"),
            "digest": digest,
        }
    payload = {"schema": 1, "channels": channels}
    validate_manifest(payload)
    return payload


def run(args, **kwargs):
    if kwargs.get("text"):
        kwargs.setdefault("encoding", "utf-8")
    return subprocess.run(args, cwd=ROOT, check=True, capture_output=True, **kwargs).stdout


def verify_release_assets(release, inspect_asset):
    """Verify both deliverables before allowing the release into the feed."""
    tag = release.get("tag_name")
    if release.get("draft") or not isinstance(tag, str) or not VERSION_RE.fullmatch(tag):
        raise ValueError("只能核验已发布的正式版或 Beta。")
    if release.get("prerelease") != (version_tuple(tag)[3] == 0):
        raise ValueError("Release 渠道标记与版本号不符。")
    for name in (f"ValorantToxicTamer-Setup-{tag}.exe", "ValorantToxicTamer.exe"):
        assets = [
            asset
            for asset in release.get("assets", [])
            if asset.get("name") == name and asset.get("state") == "uploaded"
        ]
        if len(assets) != 1:
            raise ValueError(f"Release 缺少唯一的已上传附件：{name}")
        asset = assets[0]
        size, digest, magic = inspect_asset(tag, asset)
        expected = asset.get("digest")
        if (
            type(size) is not int
            or size <= 0
            or size != asset.get("size")
            or magic != b"MZ"
            or not re.fullmatch(r"sha256:[0-9a-f]{64}", digest)
            or (expected is not None and (not isinstance(expected, str) or expected.lower() != digest))
        ):
            raise ValueError(f"Release 附件大小、类型或 SHA-256 校验失败：{name}")


def wait_for_manifest(payload, *, timeout=300):
    deadline = time.monotonic() + timeout
    error = "公开清单仍未更新"
    while True:
        try:
            request = Request(f"{MANIFEST_URL}?verify={time.time_ns()}", headers={"Cache-Control": "no-cache"})
            with urlopen(request, timeout=20) as response:
                raw = response.read(65537)
            if len(raw) > 65536:
                raise ValueError("公开更新清单超过大小限制。")
            current = json.loads(raw)
            validate_manifest(current)
            if current == payload:
                return
        except (OSError, ValueError) as exc:
            error = str(exc)
        if time.monotonic() >= deadline:
            raise ValueError(f"更新清单已提交，但公开地址验证未完成：{error}。请重试同一版本的清单发布。")
        time.sleep(min(5, max(0, deadline - time.monotonic())))


def publish(payload):
    """Commit with an isolated index, preserve other files, and never force-push."""
    remote = run(["git", "remote", "get-url", "origin"], text=True).strip()
    if not is_official_remote(remote):
        raise ValueError("origin 不是本项目的官方仓库，停止发布。")
    refs = run(["git", "ls-remote", "--heads", "origin", "refs/heads/gh-pages"], text=True).split()
    parent = refs[0] if refs else None
    if parent:
        run(["git", "fetch", "origin", "refs/heads/gh-pages"])
        if run(["git", "rev-parse", "FETCH_HEAD"], text=True).strip() != parent:
            raise ValueError("gh-pages 已发生并发变化，请重新生成并发布。")
        current = validate_manifest(payload)
        previous = None
        try:
            raw_prev = run(["git", "show", f"{parent}:updates.json"], text=True)
            previous = validate_manifest(json.loads(raw_prev))
        except (subprocess.CalledProcessError, ValueError):
            previous = None
        if previous:
            for channel, release in previous.items():
                if channel not in current or version_tuple(current[channel]["version"]) < version_tuple(release["version"]):
                    raise ValueError("新清单落后于已发布清单，请重新读取 Release 后再发布。")
    with tempfile.TemporaryDirectory(prefix="vtt-feed-index-") as directory:
        environment = {**os.environ, "GIT_INDEX_FILE": str(Path(directory) / "index")}
        run(["git", "read-tree", parent] if parent else ["git", "read-tree", "--empty"], env=environment)
        content = (json.dumps(payload, ensure_ascii=False, indent=2) + "\n").encode("utf-8")
        for name, data in (("updates.json", content), (".nojekyll", b"")):
            blob = run(["git", "hash-object", "-w", "--stdin"], input=data).decode().strip()
            run(["git", "update-index", "--add", "--cacheinfo", f"100644,{blob},{name}"], env=environment)
        tree = run(["git", "write-tree"], env=environment, text=True).strip()
        if parent and tree == run(["git", "rev-parse", f"{parent}^{{tree}}"], text=True).strip():
            return parent
        arguments = ["git", "commit-tree", tree, "-m", "chore:更新官方版本清单"]
        if parent:
            arguments.extend(["-p", parent])
        commit = run(arguments, text=True).strip()
    run(["git", "push", "origin", f"{commit}:refs/heads/gh-pages"])
    return commit


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, default=ROOT / "artifacts/updates/updates.json")
    parser.add_argument("--publish", action="store_true", help="Push the generated feed to gh-pages without changing the current branch")
    parser.add_argument("--verify-tag", help="Download and verify both assets of this published release before publishing")
    parser.add_argument("--wait", action="store_true", help="Request a Pages build and verify the public feed after --publish")
    args = parser.parse_args()
    if args.wait and not args.publish:
        parser.error("--wait requires --publish")
    gh = shutil.which("gh") or str(ROOT / ".tools/gh.exe")
    try:
        pages = json.loads(run([gh, "api", "--paginate", "--slurp", f"repos/{REPOSITORY}/releases?per_page=100"], text=True))
        releases = [release for page in pages for release in page]

        inspected = {}

        def inspect_asset(tag, asset):
            key = (tag, asset["name"])
            if key in inspected:
                return inspected[key]
            with tempfile.TemporaryDirectory(prefix="vtt-feed-asset-") as directory:
                run([gh, "release", "download", tag, "--repo", REPOSITORY, "--pattern", asset["name"], "--dir", directory])
                path = Path(directory) / asset["name"]
                with path.open("rb") as stream:
                    magic = stream.read(2)
                    stream.seek(0)
                    result = (path.stat().st_size, "sha256:" + hashlib.file_digest(stream, "sha256").hexdigest(), magic)
                inspected[key] = result
                return result

        def resolve_digest(tag, asset):
            size, digest, magic = inspect_asset(tag, asset)
            if size != asset["size"] or magic != b"MZ":
                raise ValueError("下载的安装包大小或类型与 Release 不符，停止发布清单。")
            return digest

        if args.verify_tag:
            selected = [release for release in releases if release.get("tag_name") == args.verify_tag]
            if len(selected) != 1:
                raise ValueError("找不到唯一的待核验 Release。")
            verify_release_assets(selected[0], inspect_asset)

        if args.wait:
            settings = json.loads(run([gh, "api", f"repos/{REPOSITORY}/pages"], text=True))
            if settings.get("build_type") != "legacy" or settings.get("source") != {"branch": "gh-pages", "path": "/"}:
                raise ValueError("Pages 配置不是现有的 gh-pages 根目录发布，未自动修改站点配置。")

        payload = build_manifest(releases, resolve_digest)
        atomic_json(args.output, payload)
        print(str(args.output.resolve()))
        if args.publish:
            print("gh-pages:", publish(payload))
            if args.wait:
                run([gh, "api", "--method", "POST", f"repos/{REPOSITORY}/pages/builds"])
                wait_for_manifest(payload)
                print("公开更新清单已验证。")
        return 0
    except (OSError, ValueError, subprocess.SubprocessError) as exc:
        print(str(exc), file=sys.stderr)
        if isinstance(exc, subprocess.CalledProcessError) and exc.stderr:
            print(exc.stderr.decode() if isinstance(exc.stderr, bytes) else exc.stderr, file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
