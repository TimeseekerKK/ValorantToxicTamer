import json
import subprocess
import unittest
from unittest import mock

import scripts.publish_update_manifest as manifest


def make_item(tag, size=1024):
    return {
        "version": tag,
        "url": f"https://github.com/{manifest.REPOSITORY}/releases/download/{tag}/ValorantToxicTamer-Setup-{tag}.exe",
        "size": size,
        "digest": "sha256:" + ("a" * 64),
    }


def make_release(tag, *, prerelease=False, draft=False, size=1024):
    name = f"ValorantToxicTamer-Setup-{tag}.exe"
    return {
        "tag_name": tag,
        "prerelease": prerelease,
        "draft": draft,
        "assets": [
            {
                "name": name,
                "state": "uploaded",
                "size": size,
                "digest": "sha256:" + ("b" * 64),
                "browser_download_url": (
                    f"https://github.com/{manifest.REPOSITORY}/releases/download/{tag}/{name}"
                ),
            }
        ],
    }


class PublishUpdateManifestTests(unittest.TestCase):
    def test_version_tuple_orders_beta_and_stable(self):
        self.assertLess(
            manifest.version_tuple("v3.1.2-beta.1"),
            manifest.version_tuple("v3.1.2-beta.2"),
        )
        self.assertLess(
            manifest.version_tuple("v3.1.2-beta.2"),
            manifest.version_tuple("v3.1.2"),
        )
        self.assertLess(
            manifest.version_tuple("v3.1.2"),
            manifest.version_tuple("v3.2.0-beta.1"),
        )

    def test_is_official_remote_supports_https_and_ssh(self):
        repo = manifest.REPOSITORY
        self.assertTrue(manifest.is_official_remote(f"https://github.com/{repo}.git"))
        self.assertTrue(manifest.is_official_remote(f"https://github.com/{repo}"))
        self.assertTrue(manifest.is_official_remote(f"git@github.com:{repo}.git"))
        self.assertTrue(manifest.is_official_remote(f"git@github.com:{repo}"))
        self.assertFalse(manifest.is_official_remote("https://github.com/other/ValorantToxicTamer.git"))

    def test_validate_manifest_checks_size_limit(self):
        good = {"schema": 1, "channels": {"stable": make_item("v3.1.1"), "beta": None}}
        manifest.validate_manifest(good)
        too_large = {
            "schema": 1,
            "channels": {
                "stable": make_item("v3.1.1", size=manifest.MAX_INSTALLER_SIZE + 1),
                "beta": None,
            },
        }
        with self.assertRaises(ValueError):
            manifest.validate_manifest(too_large)

    def test_build_manifest_ignores_drafts_and_picks_latest(self):
        releases = [
            make_release("v3.1.0"),
            make_release("v3.1.1"),
            make_release("v3.2.0", draft=True),
            make_release("v3.1.2-beta.1", prerelease=True),
            make_release("v3.1.2-beta.2", prerelease=True),
        ]
        payload = manifest.build_manifest(releases)
        self.assertEqual(payload["channels"]["stable"]["version"], "v3.1.1")
        self.assertEqual(payload["channels"]["beta"]["version"], "v3.1.2-beta.2")

    def test_publish_recovers_when_previous_manifest_missing_or_corrupt(self):
        payload = {
            "schema": 1,
            "channels": {"stable": make_item("v3.1.1"), "beta": make_item("v3.1.2-beta.1")},
        }
        for failure in (
            subprocess.CalledProcessError(128, "git show"),
            "{not valid json",
        ):
            def fake_run(args, **_kwargs):
                if args[:3] == ["git", "remote", "get-url"]:
                    return f"git@github.com:{manifest.REPOSITORY}.git\n"
                if args[:2] == ["git", "ls-remote"]:
                    return "deadbeef\trefs/heads/gh-pages\n"
                if args[:2] == ["git", "fetch"]:
                    return ""
                if args[:2] == ["git", "rev-parse"] and args[2] == "FETCH_HEAD":
                    return "deadbeef\n"
                if args[:2] == ["git", "show"]:
                    if isinstance(failure, Exception):
                        raise failure
                    return failure
                if args[:2] == ["git", "read-tree"]:
                    return ""
                if args[:2] == ["git", "hash-object"]:
                    return b"abc123\n"
                if args[:2] == ["git", "update-index"]:
                    return ""
                if args[:2] == ["git", "write-tree"]:
                    return "newtree\n"
                if args[:2] == ["git", "rev-parse"]:
                    return "oldtree\n"
                if args[:2] == ["git", "commit-tree"]:
                    return "newcommit\n"
                if args[:2] == ["git", "push"]:
                    return ""
                raise AssertionError(f"unexpected command: {args}")

            with mock.patch.object(manifest, "run", side_effect=fake_run):
                self.assertEqual(manifest.publish(payload), "newcommit")

    def test_publish_rejects_downgrade_against_valid_previous_manifest(self):
        previous = json.dumps(
            {"schema": 1, "channels": {"stable": make_item("v3.2.0"), "beta": None}}
        )
        payload = {"schema": 1, "channels": {"stable": make_item("v3.1.1"), "beta": None}}

        def fake_run(args, **_kwargs):
            if args[:3] == ["git", "remote", "get-url"]:
                return f"https://github.com/{manifest.REPOSITORY}.git\n"
            if args[:2] == ["git", "ls-remote"]:
                return "deadbeef\trefs/heads/gh-pages\n"
            if args[:2] == ["git", "fetch"]:
                return ""
            if args[:2] == ["git", "rev-parse"] and args[2] == "FETCH_HEAD":
                return "deadbeef\n"
            if args[:2] == ["git", "show"]:
                return previous
            raise AssertionError(f"unexpected command: {args}")

        with mock.patch.object(manifest, "run", side_effect=fake_run):
            with self.assertRaises(ValueError):
                manifest.publish(payload)

    def test_verify_release_assets_requires_only_installer(self):
        release = make_release("v3.2.2")
        checked = []

        def ok_inspect(tag, asset):
            checked.append((tag, asset["name"]))
            return (1024, "sha256:" + ("b" * 64), b"MZ")

        manifest.verify_release_assets(release, ok_inspect)
        self.assertEqual(checked, [("v3.2.2", "ValorantToxicTamer-Setup-v3.2.2.exe")])

        missing = make_release("v3.2.2")
        missing["assets"] = []
        with self.assertRaises(ValueError):
            manifest.verify_release_assets(missing, ok_inspect)

        with self.assertRaises(ValueError):
            manifest.verify_release_assets(
                release, lambda _tag, _asset: (1024, "sha256:" + ("b" * 64), b"XX")
            )

        with self.assertRaises(ValueError):
            manifest.verify_release_assets(
                release, lambda _tag, _asset: (1024, "sha256:" + ("c" * 64), b"MZ")
            )


if __name__ == "__main__":
    unittest.main()
