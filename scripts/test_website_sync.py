"""Exercise the offline website checker on synthetic repositories."""
from contextlib import redirect_stdout, redirect_stderr
import io
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
import check_website_sync as site


class ImpactTests(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.root = Path(temp.name) / "ClashLite"
        self.web = self.root.parent / "ClashLite-web"
        self.root.mkdir()
        for module in (site, site.changes):
            switch = patch.object(module, "ROOT", self.root)
            switch.start()
            self.addCleanup(switch.stop)
        self.git("init", "-q", "-b", "main")
        self.git("config", "user.name", "Local Test")
        self.git("config", "user.email", "test@example.invalid")
        self.git("config", "commit.gpgsign", "false")
        self.git("config", "core.hooksPath", str(self.root / "disabled-hooks"))

    def git(self, *args):
        return subprocess.check_output(("git", *args), cwd=self.root, stderr=subprocess.PIPE).strip()

    def put(self, path, content="example\n"):
        file = self.root / path
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(content, encoding="utf-8")

    def commit(self):
        self.git("add", "-A")
        self.git("commit", "-qm", "fixture")
        return self.git("rev-parse", "HEAD").decode()

    def cli(self, *args):
        output = io.StringIO()
        with redirect_stdout(output):
            code = site.main([*args, "--json"])
        return code, json.loads(output.getvalue())

    def test_empty_unborn_then_first_commit(self):
        self.assertTrue(site.inspect()["no_sync"])
        self.put("android/app/src/main/Home.kt")
        self.assertEqual(site.inspect()["detected"], ["android"])
        head = self.commit()
        self.assertTrue(site.inspect()["no_sync"])
        code, info = self.cli("--before", "0"*40, "--after", head)
        self.assertEqual((code, info["detected"]), (0, ["android"]))
        self.assertIn("正式版截图", site.display(info))

    def test_staged_unstaged_untracked_deleted_and_rename(self):
        self.put("icons/source.svg", "<svg/>\n")
        self.put("docs/GUIDE.md")
        self.put("src/logic.rs")
        self.commit()
        self.git("mv", "icons/source.svg", "new name.svg")
        self.git("rm", "-q", "docs/GUIDE.md")
        self.put("src/logic.rs", "fn modify() {} // DNS\n")
        self.git("add", "src/logic.rs")
        self.put("src/logic.rs", "fn modify() {} // theme\n")
        self.put("docs/benchmarks/approved/report.json")
        before = self.git("status", "--porcelain")
        info = site.inspect()
        self.assertEqual(set(info["detected"]), {"brand", "guide", "network", "settings", "performance"})
        self.assertIn({"status": "R", "old_path": "icons/source.svg", "path": "new name.svg"}, info["changes"])
        self.assertEqual(before, self.git("status", "--porcelain"))

    def test_base_includes_local_range_does_not(self):
        self.put("README.md")
        base = self.commit()
        self.git("checkout", "-qb", "Dev")
        self.put("src/ui/home.rs")
        self.commit()
        self.git("checkout", "-q", "main")
        self.put("docs/ROADMAP.md")
        self.commit()
        self.put("docs/ANDROID.md")
        self.assertEqual(self.cli("--range", "main...Dev")[1]["detected"], ["desktop"])
        self.assertEqual(self.cli("--range", "main..Dev")[1]["detected"], ["desktop", "roadmap"])
        self.assertEqual(self.cli("--base", base)[1]["detected"], ["guide", "roadmap"])
        self.assertTrue(self.cli("--range", "main..main")[1]["no_sync"])

    def test_invalid_or_missing_base(self):
        self.put("docs/GUIDE.md")
        self.commit()
        code, info = self.cli("--range", "gone..HEAD")
        self.assertEqual(code, 0)
        self.assertTrue(info["unknown"])
        self.assertFalse(info["no_sync"])
        for args in [("--base=-p",), ("--range", "HEAD..absent"), ("--base=HEAD:docs/GUIDE.md",)]:
            with self.subTest(args=args):
                self.assertEqual(self.cli(*args)[0], 2)
        for args in [("--before", "main"), ("--range", "main"), ("--range", "MAIN....HEAD")]:
            with self.subTest(args=args), redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
                site.main(args)

    def test_missing_web_is_not_an_error_and_no_local_secrets(self):
        self.put("src/engine.rs", "let password = \"do-not-print\"; // TUN\n")
        code, info = self.cli("--web", str(self.web), "--strict")
        self.assertEqual(code, 0)
        self.assertTrue(info["unknown"])
        self.assertIn("network", info["detected"])
        self.assertNotIn("do-not-print", json.dumps(info))

    def test_worktree_sibling(self):
        self.put("README.md")
        self.commit()
        linked = self.root.parent / "scratch" / "feature"
        self.git("worktree", "add", "-q", "--detach", str(linked), "HEAD")
        self.web.mkdir()
        with patch.object(site, "ROOT", linked):
            self.assertEqual(site.website(None).resolve(), self.web.resolve())

    def test_false_positives_and_mapped_paths(self):
        for p in ["scripts/test_website_sync.py", "src/ui/tests/home.rs", "tests/test.rs", "AGENTS.md"]:
            self.assertFalse(site.classify(p))
        for path, kind in [("scripts/release_matrix.py", "download"), ("ChangeLog.md", "release"),
                           ("docs/preview/home-en-dark.webp", "preview"), ("src/subscriptions/mod.rs", "routing"),
                           ("android/app/src/main/Settings.kt", "settings"), ("src/network/proxy.rs", "network"),
                           ("scripts/update_manifest.py", "release"), ("locales/zh.json", "guide")]:
            self.assertIn(kind, site.classify(path))
        self.put("scripts/test_website_sync.py", "DNS TUN")
        self.assertTrue(site.inspect()["no_sync"])

    def test_published_files_and_dev_drift(self):
        assets = self.web / "assets"
        assets.mkdir(parents=True)
        for name in site.ASSETS:
            data = "RIFF1234WEBP" + name
            self.put("docs/preview/" + name, data)
            (assets / name).write_bytes(data.encode("ascii"))
        self.put("icons/icon.svg", "<svg/>")
        (assets / "icon.svg").write_bytes(b"<svg/>")
        self.put("Cargo.toml", 'version = "1.3.0"\n')
        manifest = self.web / "update.json"
        rows = [{"platform": platform, "version": "1.2.3", "version_channel": ["stable", "beta"],
                 "size": 777, "sha256": "1"*64,
                 "url": "https://github.com/ClashLite/Clash-Lite/releases/download/v1.2.3/" + platform}
                for platform in ("windows", "android")]
        manifest.write_text(json.dumps(rows), encoding="utf-8")
        self.commit()
        self.git("tag", "v1.2.3")
        self.put("docs/preview/home-en-dark.webp", "different\n")
        code, info = self.cli("--strict")
        self.assertEqual((code, info["errors"]), (0, []))
        self.assertEqual(info["comparison"]["workspace_version"], "1.3.0")
        self.assertEqual(info["comparison"]["resources"]["home-en-dark.webp"],
                         {"workspace": "review", "release": "same"})
        (assets / "home-zh-dark.webp").write_bytes(b"RIFF1234WEBPwrong")
        (assets / "home-en-dark.webp").unlink()
        (assets / "android-zh-dark.webp").write_bytes(b"not a webp")
        self.assertEqual(self.cli("--compare")[0], 0)
        self.assertEqual(self.cli("--strict")[0], 1)
        self.assertEqual(len(self.cli("--strict")[1]["errors"]), 3)

    def test_invalid_manifest(self):
        self.web.mkdir()
        path = self.web / "update.json"
        row = {"platform": "android", "version": "1.0.0", "version_channel": ["stable"],
               "url": "https://github.com/ClashLite/Clash-Lite/releases/download/v1.0.0/client.apk",
               "size": 1, "sha256": "c"*64}
        fixed = dict(row, version="1.0.0-fix", url=row["url"].replace("1.0.0", "1.0.0-fix"))
        path.write_text(json.dumps([row, fixed]), encoding="utf-8")
        errors = []
        self.assertEqual(site.manifest(path, errors), {"android": "1.0.0-fix"})
        self.assertFalse(errors)
        for data in ["[", "{}", "[]", "[null]", json.dumps([row, row]),
                     json.dumps([dict(row, sha256="bad")]), json.dumps([dict(row, size=True)]),
                     json.dumps([dict(row, version="1.0.0-beta.2", url=row["url"].replace("1.0.0","1.0.0-beta.2"))])]:
            path.write_text(data, encoding="utf-8")
            errors = []
            site.manifest(path, errors)
            self.assertTrue(errors)


if __name__ == "__main__":
    unittest.main()
