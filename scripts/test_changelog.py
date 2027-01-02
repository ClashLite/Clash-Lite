"""Exercise version planning, release boundaries and publication in local Git repositories."""
from contextlib import contextmanager
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

sys.path.insert(0, str(Path(__file__).resolve().parent))
import changelog
import publish
from release import git, next_version, plan, prepare
import verify_release

REPO_ROOT = Path(__file__).resolve().parent.parent

MAIN = "refs/heads/main"
FEATURE = "refs/heads/feature"
LOG = Path("ChangeLog.md")
BASE = "# 更新日志\n\n## Unreleased\n\n"
DAY = "2026-12-19"


@contextmanager
def repository():
    before = Path.cwd()
    with tempfile.TemporaryDirectory() as tmp:
        try:
            os.chdir(tmp)
            git("init", "--bare", "-q", "remote.git")
            git("init", "-q", "-b", "main", "work")
            os.chdir("work")
            git("config", "user.name", "Local Test")
            git("config", "user.email", "test@example.invalid")
            git("config", "commit.gpgsign", "false")
            git("config", "tag.gpgsign", "false")
            git("config", "core.hooksPath", "unused-hooks")
            git("remote", "add", "origin", "../remote.git")
            LOG.write_text(BASE + "- **全平台·A**：one\n", encoding="utf-8")
            Path("Cargo.toml").write_text(
                '[package]\nname = "clashlite"\nversion.workspace = true\n\n'
                '[workspace]\nmembers = [\n    ".",\n    "crates/sample",\n]\n\n'
                '[workspace.package]\nversion = "1.0.0"\n',
                encoding="utf-8",
            )
            Path("crates/sample").mkdir(parents=True)
            Path("crates/sample/Cargo.toml").write_text(
                '[package]\nname = "clashlite-sample"\nversion.workspace = true\n',
                encoding="utf-8",
            )
            Path("Cargo.lock").write_text(
                '[[package]]\nname = "clashlite"\nversion = "1.0.0"\n\n'
                '[[package]]\nname = "clashlite-sample"\nversion = "1.0.0"\n\n'
                '[[package]]\nname = "other-dep"\nversion = "1.0.0"\n',
                encoding="utf-8",
            )
            git("add", ".")
            git("commit", "-qm", "Start")
            git("tag", "v1.0.0")
            yield
        finally:
            os.chdir(before)


class PlatformNoteTests(unittest.TestCase):
    def test_scope_required_only_for_new_or_revised_entries(self):
        old = {"旧条目": (False, "不动历史")}
        changelog.check_scopes(old, old)
        for title in ("未标分类", "桌面·旧写法", "Android·", "Android、Android·重复",
                      "Windows、macOS、Linux·应写桌面端", "macOS、Linux、Windows、Android·应写全平台"):
            with self.subTest(title=title), self.assertRaisesRegex(ValueError, "platform"):
                changelog.check_scopes({title: (False, "new")}, old)
        with self.assertRaisesRegex(ValueError, "platform"):
            changelog.check_scopes({"旧条目": (False, "新改动")}, old)

    def test_baseline_compares_ci_commit_and_uncommitted_work(self):
        with repository():
            current = changelog.read_log()["Unreleased"]
            self.assertEqual(changelog.previous_unreleased(""), current)
            LOG.write_text(BASE + "- **A**：one\n- **未分类**：bad\n", encoding="utf-8")
            git("commit", "-qam", "Unscoped")
            with self.assertRaisesRegex(ValueError, "platform"):
                changelog.check_scopes(changelog.read_log()["Unreleased"], changelog.previous_unreleased("HEAD~1"))

    def test_brackets_inline_blocks_and_archive_roundtrip(self):
        with repository():
            LOG.write_text(BASE + "[macos]:1.优化托盘 2.兼容 13.2\n[windows]：\n1. **窗口**：记忆位置\n"
                           "[桌面端]:\n2. 通用操作\n[Android]:修复节点列表\n", encoding="utf-8")
            entries = changelog.read_log()["Unreleased"]
            self.assertEqual(list(entries), ["macOS·优化托盘", "macOS·兼容 13.2", "Windows·窗口",
                                              "桌面端·通用操作", "Android·修复节点列表"])
            changelog.check_scopes(entries)
            changelog.archive("v1.0.1", DAY)
            self.assertEqual(changelog.read_log()["v1.0.1"], entries)
            for invalid in ("[Windos]:1.拼写", "[macOS]:", "[Android]:\n[Linux]:1.空组"):
                LOG.write_text(BASE + invalid, encoding="utf-8")
                with self.assertRaises(ValueError):
                    changelog.read_log()

    def test_number_across_visible_sections_only(self):
        notes = ("[macos]:1.支持 13.2 2.菜单\n[Android]:1.手机\n"
                 "[桌面端]:1. 窗口\n[全平台]:1. 通用\n2.0.1 说明")
        self.assertEqual(changelog.platform_notes(notes, "macos"), "1.支持 13.2\n2.菜单\n3. 窗口\n4. 通用\n2.0.1 说明")
        self.assertEqual(changelog.platform_notes(notes, "android"), "1.手机\n2. 通用\n2.0.1 说明")
        self.assertEqual(changelog.platform_notes("5. 旧说明", "linux"), "5. 旧说明")

    def test_platform_filter_compact_input_and_version_numbers(self):
        notes = "[macos]:1.修复 13.2 2.新增菜单\n[Windows]：1.文件\n[桌面端]:共用\n[android]:手机"
        self.assertEqual(changelog.platform_notes(notes, "macos"), "1.修复 13.2\n2.新增菜单\n共用")
        self.assertEqual(changelog.platform_notes(notes, "windows"), "1.文件\n共用")
        self.assertEqual(changelog.platform_notes(notes, "android"), "手机")

    def test_grouping_keeps_full_archive_keys_and_legacy_text(self):
        changes = {"桌面端·窗口": (False, "还原"), "Android·测速": (False, "手动"),
                   "macOS、Linux·托盘": (False, "更新"), "Android·预览": (True, "撤销"),
                   "全平台·版本": (False, "说明")}
        changelog.check_scopes(changes)
        output = changelog.render_release(changes)
        self.assertEqual(output.count("### [Android]:"), 1)
        self.assertIn("### [桌面端]:", output)
        self.assertIn("### [macOS、Linux]:", output)
        self.assertIn("**撤销·预览**", output)
        self.assertIn("**Android·测速**", changelog.render(changes))
        self.assertEqual(changelog.render_release({"旧条目": (False, "原样")}), "1. **旧条目**：原样")
        self.assertEqual(changelog.render_release({}), "")

    def test_stable_rollup_rejects_unscoped_preview_before_archiving(self):
        # v0.7.0 combined two legacy previews with otherwise correctly scoped entries.
        with repository():
            raw = (BASE + "[Android]:1.切回稳定版\n\n"
                   f"## v1.1.0-alpha.2 - {DAY}\n\n1. **托盘·菜单**：桌面菜单\n\n"
                   f"## v1.1.0-alpha.1 - {DAY}\n\n1. **界面·CPUI**：切换引擎\n")
            LOG.write_text(raw, encoding="utf-8")
            self.assertIn("界面·CPUI", changelog.read_log()["v1.1.0-alpha.1"])
            for mode in ("preview", "draft", "publish"):
                with self.subTest(mode=mode), self.assertRaisesRegex(ValueError, "platform"):
                    plan(MAIN, "all", mode, "minor", "stable")
            with self.assertRaisesRegex(ValueError, "platform"):
                changelog.archive("v1.1.0", DAY)
            self.assertEqual(LOG.read_text(encoding="utf-8"), raw)
            # A lower patch must never collect a higher preview's notes.
            _, notes = plan(MAIN, "all", "publish", "patch", "stable")
            self.assertEqual(notes, "### [Android]:\n\n1. 切回稳定版")

    def test_rejects_replayed_stable_entries_but_keeps_revisions(self):
        with repository():
            history = f"\n## v1.0.0-fix - {DAY}\n\n### [Android]:\n1. **更新**：提示\n"
            for scope in ("Android", "全平台", "Android、Linux"):
                LOG.write_text(BASE + f"[{scope}]:\n1. **更新**：提示\n" + history, encoding="utf-8")
                with self.subTest(scope=scope), self.assertRaisesRegex(ValueError, "v1.0.0-fix"):
                    plan(MAIN, "all", "publish", "patch", "stable")
            LOG.write_text(BASE + "[桌面端]:\n1. **更新**：提示\n[Android]:\n1. **更新**：新提示\n"
                           + history, encoding="utf-8")
            self.assertIn("新提示", plan(MAIN, "all", "publish", "patch", "stable")[1])

    def test_overlapping_groups_cannot_repeat_the_same_note(self):
        items = {"桌面端·显示": (False, "修复"), "Windows·显示": (False, "修复")}
        with self.assertRaisesRegex(ValueError, "windows"):
            changelog.validate_notes(items)

    def test_rendered_limits_apply_after_combining_visible_scopes(self):
        # Form exact boundary lengths including numbering, punctuation and newlines.
        def make(scope, count, limit, fill):
            measure = len if scope == "Android" else lambda s: len(s.encode("utf-8"))
            fixed = "\n".join(f"{i + 1}. N{i}：" for i in range(count))
            repeat, tail = divmod(limit - measure(fixed), count * measure(fill))
            return {f"{scope if i % 2 else '全平台'}·N{i}":
                    (False, fill * repeat + ("x" * tail if i == 0 else "")) for i in range(count)}

        for scope, maximum, fill, error in [("Android", 8000, "x", "8000"),
                                             ("Linux", 16383, "界", "16384")]:
            with self.subTest(scope=scope):
                changelog.validate_notes(make(scope, 21, maximum, fill))
                with self.assertRaisesRegex(ValueError, error):
                    changelog.validate_notes(make(scope, 21, maximum + 1, fill))
        one = {"Android·旧说明": (False, "x" * (512 - len("1. 旧说明：")))}
        changelog.validate_notes(one)
        with self.assertRaisesRegex(ValueError, "512"):
            changelog.validate_notes({"Android·旧说明": (False, one["Android·旧说明"][1] + "x")})


class ReleaseTests(unittest.TestCase):
    def test_draft_assets_match_exactly_before_publication(self):
        import json

        tag = "v1.0.1"
        digest = "sha256:" + "a" * 64
        apk = dict(name="test.apk", state="uploaded", size=21, digest=digest)
        expected = {apk["name"]: (21, digest)}
        with patch("publish.gh") as gh:
            for assets in ([apk], [], [apk, apk], [dict(apk, state="starter")],
                           [dict(apk, digest="")], [dict(apk, size=20)], [apk, dict(apk, name="wrong")]):
                gh.return_value = json.dumps([[], [dict(tag_name=tag, draft=True, assets=assets)]])
                if assets == [apk]:
                    publish.verify_draft(tag, expected)
                else:
                    with self.subTest(assets=assets), self.assertRaises(ValueError):
                        publish.verify_draft(tag, expected)
            gh.return_value = json.dumps([[dict(tag_name=tag, draft=False, assets=[apk])]])
            with self.assertRaises(ValueError):
                publish.verify_draft(tag, expected)

    def test_publisher_rechecks_signatures_before_mutating_git(self):
        from release_matrix import filenames
        from verify_release import sha256_file

        with repository(), patch("publish.gh", return_value="[]") as gh:
            git("push", "-q", "origin", "main")
            original = git("rev-parse", "HEAD")
            prepare("1.0.1")
            changelog.archive("v1.0.1", DAY)
            directory = Path("artifacts")
            directory.mkdir()
            sums = directory / "SHA256SUMS.txt"
            lines = []
            for name in filenames("1.0.1"):
                path = directory / name
                path.write_bytes(name.encode())
                lines.append(f"{sha256_file(path)}  {name}")
            sums.write_text("\n".join(lines) + "\n", encoding="utf8")
            with patch("publish.verify_release"), patch("android_release.verify") as verify:
                verify.side_effect = ValueError("wrong certificate")
                with self.assertRaisesRegex(ValueError, "certificate"):
                    publish.publish(MAIN, original, "v1.0.1", "publish", "")
                self.assertEqual(verify.call_count, 1)
                self.assertEqual(git("rev-parse", "HEAD"), original)
                self.assertFalse(git("tag", "--list", "v1.0.1"))
                self.assertTrue(all(c.args[:2] == ("release", "list") for c in gh.call_args_list))
                verify.side_effect = None
                assets = publish.verified_assets("v1.0.1", directory)
                self.assertEqual(len(assets), 18)
                self.assertEqual(assets[sums.name], (sums.stat().st_size, "sha256:" + sha256_file(sums)))
                path.write_bytes(b"changed after preflight")
                with self.assertRaisesRegex(ValueError, "Checksum mismatch"):
                    publish.verified_assets("v1.0.1", directory)
                self.assertEqual(verify.call_count, 2)

    def test_missing_assets_never_reserve_a_tag(self):
        with repository(), patch("publish.gh", return_value="[]") as gh:
            git("push", "-q", "origin", "main")
            original = git("rev-parse", "HEAD")
            prepare("1.0.1")
            changelog.archive("v1.0.1", DAY)
            with self.assertRaises((FileNotFoundError, ValueError)):
                publish.publish(MAIN, original, "v1.0.1", "publish", "")
            self.assertEqual(git("rev-parse", "HEAD"), original)
            self.assertFalse(git("tag", "--list", "v1.0.1"))
            self.assertTrue(all(c.args[:2] == ("release", "list") for c in gh.call_args_list))

    def test_versions(self):
        for old, bump, channel, expected in [
            ("1.2.3", "major", "rc", "2.0.0-rc.1"),
            ("1.2.3", "minor", "rc", "1.3.0-rc.1"),
            ("1.2.3", "minor", "rc", "1.3.0-rc.1"),
            ("1.2.3", "patch", "stable", "1.2.4"),
            ("1.2.3-alpha.9", "continue", "rc", "1.2.3-rc.1"),
            ("1.2.3-alpha.10", "continue", "rc", "1.2.3-rc.1"),
            ("1.2.3-beta.9", "continue", "rc", "1.2.3-rc.1"),
            ("1.2.3-beta.10", "continue", "rc", "1.2.3-rc.1"),
            ("1.2.3-rc.9", "continue", "rc", "1.2.3-rc.10"),
            ("1.2.3-rc.10", "continue", "stable", "1.2.3"),
            ("1.2.3-beta.10", "continue", "stable", "1.2.3"),
            ("0.6.0", "patch", "stable", "0.6.1"),
        ]:
            self.assertEqual(next_version(old, bump, channel), expected)
        self.assertEqual(next_version("0.6.0", "patch", "stable", "fix"), "0.6.1-fix")
        self.assertEqual(next_version("0.6.1-rc.5", "continue", "stable", "fix"), "0.6.1-fix")
        self.assertEqual(next_version("0.6.1", "continue", "stable", "fix"), "0.6.1-fix")
        self.assertFalse(changelog.is_preview("0.6.1-fix"))
        self.assertTrue(changelog.is_preview("0.6.1-rc.5"))
        self.assertLess(changelog.version_key("0.6.1-rc.9"), changelog.version_key("0.6.1-fix"))
        self.assertLess(changelog.version_key("0.6.1"), changelog.version_key("0.6.1-fix"))
        with self.assertRaises(ValueError):
            next_version("0.6.0", "patch", "rc", "fix")
        for channel in ("alpha", "beta"):
            with self.assertRaises(ValueError):
                next_version("1.2.3", "patch", channel)
        with self.assertRaises(ValueError):
            next_version("1.2.3", "continue", "stable")
        with self.assertRaises(ValueError):
            next_version("0.6.1-fix", "continue", "stable", "fix")

    def test_incremental_previews_and_stable_reset(self):
        with repository():
            LOG.write_text(BASE + "[全平台]:\n- **A**：one\n- **B**：two\n- **C**：three\n", encoding="utf-8")
            changelog.archive("v1.1.0-alpha.1", DAY)
            history = LOG.read_text(encoding="utf-8")[len(BASE):]
            LOG.write_text(BASE + "[全平台]:\n- **A**：revised\n- **撤销·B**：removed\n\n" + history, encoding="utf-8")
            changelog.archive("v1.1.0-beta.1", DAY)
            with self.assertRaises(ValueError):
                changelog.archive("v1.1.0-beta.2", DAY)
            changelog.archive("v1.1.0", DAY)
            log = changelog.read_log()
            self.assertNotIn("全平台·C", log["v1.1.0-beta.1"])
            self.assertEqual(log["v1.1.0"], {"全平台·A": (False, "revised"), "全平台·C": (False, "three")})
            self.assertEqual(changelog.changes(log, True), {})
            self.assertIn("全平台·B", log["v1.1.0-alpha.1"])

    def test_bad_records(self):
        with repository():
            long_title = "标" * (changelog.MAX_TITLE_LEN + 1)
            long_desc = "长" * changelog.MAX_LINE_LEN
            for invalid in [
                "no title",
                "- **A**：a\n- **A**：b",
                "## Unreleased",
                "## v2.0.0 - bad",
                f"- **{long_title}**：desc",
                f"- **A**：{long_desc}",
            ]:
                LOG.write_text(BASE + invalid, encoding="utf-8")
                with self.assertRaises(ValueError):
                    changelog.read_log()

    def test_unreleased_quality_and_commit_audit(self):
        with repository():
            long_summary = "甲" * (changelog.WARN_DESC_LEN + 1)
            LOG.write_text(
                BASE
                + f"- **过长总结**：{long_summary}\n"
                + "- **多句合并**：改动一；改动二；改动三。\n"
                + "- **单点修改**：修复某个具体问题。\n",
                encoding="utf-8",
            )
            log = changelog.read_log()
            warnings = changelog.unreleased_warnings(log)
            self.assertEqual(len(warnings), 2)
            self.assertIn("过长总结", warnings[0])
            self.assertIn("多句合并", warnings[1])

            Path("src").mkdir()
            Path("src/app.rs").write_text("fn a() {}\n", encoding="utf-8")
            git("add", "src/app.rs")
            git("commit", "-qm", "fix(ui): 修复窗口闪烁")

            Path("src/perf.rs").write_text("fn b() {}\n", encoding="utf-8")
            git("add", "src/perf.rs")
            git("commit", "-qm", "perf(macos): 缓存托盘图标")

            Path("src/tests.rs").write_text("#[test] fn t() {}\n", encoding="utf-8")
            git("add", "src/tests.rs")
            git("commit", "-qm", "test(ui): 补充回归测试")

            Path(".github/workflows").mkdir(parents=True)
            Path(".github/workflows/ci.yml").write_text("name: ci\n", encoding="utf-8")
            git("add", ".github/workflows/ci.yml")
            git("commit", "-qm", "ci: 调整工作流")

            candidates = changelog.candidate_commits("v1.0.0")
            self.assertEqual(
                [c["subject"] for c in candidates],
                ["perf(macos): 缓存托盘图标", "fix(ui): 修复窗口闪烁"],
            )
            LOG.write_text(BASE + "- **窗口闪烁修复**：修复窗口闪烁。\n", encoding="utf-8")
            git("add", "ChangeLog.md")
            git("commit", "-qm", "docs: 补录部分日志")
            audit = changelog.audit_warnings(changelog.read_log(), "v1.0.0")
            self.assertTrue(any("2 runtime commit(s)" in w and "1 Unreleased" in w for w in audit))

            LOG.write_text(
                BASE + "- **窗口闪烁修复**：修复窗口闪烁。\n- **托盘图标缓存**：缓存托盘图标。\n",
                encoding="utf-8",
            )
            self.assertEqual(changelog.audit_warnings(changelog.read_log(), "v1.0.0"), [])

    def test_prepare_updates_workspace_and_lock_members(self):
        with repository():
            prepare("1.0.1")
            self.assertEqual(verify_release.check_workspace_versions(Path.cwd()), "1.0.1")
            lock_text = Path("Cargo.lock").read_text(encoding="utf-8")
            self.assertIn('name = "clashlite"\nversion = "1.0.1"', lock_text)
            self.assertIn('name = "clashlite-sample"\nversion = "1.0.1"', lock_text)
            self.assertIn('name = "other-dep"\nversion = "1.0.0"', lock_text)

    def test_check_workspace_versions_catches_drift(self):
        self.assertEqual(
            verify_release.check_workspace_versions(REPO_ROOT),
            verify_release.cargo_version(REPO_ROOT),
        )
        with repository():
            Path("Cargo.toml").write_text(
                '[package]\nname = "clashlite"\nversion = "1.0.0"\n\n'
                '[workspace]\nmembers = [".", "crates/sample"]\n\n'
                '[workspace.package]\nversion = "1.0.0"\n',
                encoding="utf-8",
            )
            with self.assertRaisesRegex(ValueError, "version.workspace = true"):
                verify_release.check_workspace_versions(Path.cwd())
        with repository():
            Path("crates/sample/Cargo.toml").write_text(
                '[package]\nname = "clashlite-sample"\nversion = "1.0.0"\n',
                encoding="utf-8",
            )
            with self.assertRaisesRegex(ValueError, "crates/sample/Cargo.toml"):
                verify_release.check_workspace_versions(Path.cwd())
        with repository():
            Path("Cargo.lock").write_text(
                '[[package]]\nname = "clashlite"\nversion = "1.0.0"\n\n'
                '[[package]]\nname = "clashlite-sample"\nversion = "0.9.9"\n',
                encoding="utf-8",
            )
            with self.assertRaisesRegex(ValueError, "clashlite-sample: 0.9.9 != 1.0.0"):
                verify_release.check_workspace_versions(Path.cwd())

    def test_global_tags_local_history(self):
        with repository():
            git("switch", "-qc", "feature")
            LOG.write_text(BASE + "- **Experimental**：feature\n", encoding="utf-8")
            git("commit", "-qam", "Feature")
            git("tag", "v1.1.0-alpha.10")
            git("tag", "v1.1.0-alpha.9")
            git("switch", "-q", "main")
            data, notes = plan(MAIN, "all", "publish", "continue", "stable")
            self.assertNotIn("Experimental", notes)
            self.assertEqual(data["tag"], "v1.1.0")
            self.assertEqual(plan(FEATURE, "all", "publish", "continue", "rc")[0]["tag"],
                             "v1.1.0-rc.1")
            # Main can still cut 1.0.x stable patches while rc previews exist.
            patch_plan, _ = plan(MAIN, "all", "publish", "patch", "stable")
            self.assertEqual(patch_plan["tag"], "v1.0.1")
            self.assertEqual(patch_plan["previous"], "1.0.0")
            git("tag", "v1.0.1")
            self.assertEqual(plan(MAIN, "all", "publish", "patch", "stable")[0]["tag"], "v1.0.2")
            self.assertEqual(plan(FEATURE, "all", "publish", "continue", "rc")[0]["tag"],
                             "v1.1.0-rc.1")
            self.assertEqual(len(plan(FEATURE, "macos", "build", "patch", "stable")[0]["matrix"]["include"]), 2)
            for ref, platform, mode, channel in [
                (FEATURE, "all", "publish", "stable"), (FEATURE, "all", "draft", "stable"),
                (MAIN, "linux", "draft", "alpha"), (MAIN, "windows", "publish", "beta"),
                ("refs/tags/v1.0.0", "all", "publish", "alpha"),
            ]:
                with self.assertRaises(ValueError):
                    plan(ref, platform, mode, "continue", channel)

    @patch("publish.verified_assets", return_value={})
    @patch("publish.gh", return_value="[]")
    def test_invalid_notes_do_not_reserve_a_version(self, gh, assets):
        with repository():
            git("push", "-q", "origin", "main")
            original = git("rev-parse", "HEAD")
            prepare("1.0.1")
            changelog.archive("v1.0.1", DAY)
            with patch("publish.verify_notes_files", side_effect=ValueError("stale notes")):
                with self.assertRaisesRegex(ValueError, "stale notes"):
                    publish.publish(MAIN, original, "v1.0.1", "publish", "")
            assets.assert_called_once()
            self.assertEqual(git("rev-parse", "HEAD"), original)
            self.assertFalse(git("tag", "-l", "v1.0.1"))
            self.assertEqual([call.args[:2] for call in gh.call_args_list], [("release", "list")])

    @patch("publish.verify_notes_files", new=lambda tag, mode: None)
    @patch("publish.verify_draft", new=lambda tag, expected: None)
    @patch("publish.verified_assets", new=lambda tag, directory: {})
    @patch("publish.gh")
    def test_stable_from_main_and_stale_checkout(self, gh):
        with repository():
            git("push", "-q", "origin", "main")
            original = git("rev-parse", "HEAD")
            git("checkout", "-q", "--detach", original)
            prepare("1.0.1")
            changelog.archive("v1.0.1", DAY)
            gh.side_effect = ["[]", "", "", ""]
            publish.publish(MAIN, original, "v1.0.1", "publish", "")
            self.assertIn("--latest=true", gh.call_args.args)
            self.assertIn("--prerelease=false", gh.call_args.args)
            self.assertEqual(len(gh.call_args_list[2].args[3:-1]), 18)
            self.assertEqual(git("rev-parse", "v1.0.1"), git("rev-parse", "HEAD"))
            with self.assertRaises(ValueError):
                plan(MAIN, "all", "publish", "patch", "stable")
            with self.assertRaisesRegex(ValueError, "Branch changed"):
                publish.publish(MAIN, original, "v1.0.2", "publish", "")

    @patch("publish.verify_notes_files", new=lambda tag, mode: None)
    @patch("publish.verify_draft", new=lambda tag, expected: None)
    @patch("publish.verified_assets", new=lambda tag, directory: {})
    @patch("publish.gh")
    def test_interrupted_release_and_resume(self, gh):
        with repository():
            git("switch", "-qc", "feature")
            git("push", "-q", "origin", "feature")
            original = git("rev-parse", "HEAD")
            tag = "v1.1.0-alpha.1"
            prepare(tag[1:])
            changelog.archive(tag, DAY)
            gh.side_effect = ["[]", "", subprocess.CalledProcessError(1, "gh")]
            with self.assertRaises(subprocess.CalledProcessError):
                publish.publish(FEATURE, original, tag, "publish", "")
            released = git("rev-parse", "HEAD")
            self.assertEqual(git("ls-remote", "origin", FEATURE).split()[0], released)
            self.assertEqual(git("ls-remote", "origin", "refs/tags/" + tag).split()[0], released)
            self.assertIn(tag[1:], Path("Cargo.lock").read_text())
            with self.assertRaises(ValueError):
                plan(MAIN, "all", "publish", "continue", "rc", tag)
            git("commit", "-q", "--allow-empty", "-m", "Later work")
            git("push", "-q", "origin", "feature")
            data, notes = plan(FEATURE, "all", "publish", "continue", "rc", tag)
            self.assertEqual(data["source"], released)
            git("checkout", "-q", "--detach", data["source"])
            self.assertEqual(data["tag"], tag)
            self.assertIn("one", notes)
            gh.side_effect = ['[{"tagName":"v1.1.0-alpha.1","isDraft":true}]', "", ""]
            publish.publish(FEATURE, released, tag, "publish", tag)
            self.assertIn("--latest=false", gh.call_args.args)
            self.assertEqual(git("rev-parse", "HEAD"), released)
            gh.side_effect = ['[{"tagName":"v1.1.0-alpha.1","isDraft":false}]']
            with self.assertRaises(ValueError):
                publish.publish(FEATURE, released, tag, "publish", tag)

    @patch("publish.verify_notes_files", new=lambda tag, mode: None)
    @patch("publish.verify_draft", new=lambda tag, expected: None)
    @patch("publish.verified_assets", new=lambda tag, directory: {})
    @patch("publish.gh")
    def test_stable_patch_publishes_and_resumes_alongside_newer_preview(self, gh):
        with repository():
            git("switch", "-qc", "feature")
            git("commit", "-q", "--allow-empty", "-m", "Preview work")
            git("tag", "v1.1.0-alpha.2")
            git("push", "-q", "origin", "feature", "refs/tags/v1.1.0-alpha.2")
            git("switch", "-q", "main")
            git("push", "-q", "origin", "main")
            original = git("rev-parse", "HEAD")
            git("checkout", "-q", "--detach", original)
            prepare("1.0.1")
            changelog.archive("v1.0.1", DAY)
            # First attempt uploads fail after pushing tag; must pass version guard despite v1.1.0-alpha.2.
            gh.side_effect = [
                '[{"tagName":"v1.1.0-alpha.2","isDraft":false}]',
                "",
                subprocess.CalledProcessError(1, "gh"),
            ]
            with self.assertRaises(subprocess.CalledProcessError):
                publish.publish(MAIN, original, "v1.0.1", "publish", "")
            released = git("rev-parse", "HEAD")
            self.assertEqual(git("ls-remote", "origin", "refs/tags/v1.0.1").split()[0], released)
            # Resume must also succeed on main while v1.1.0-alpha.2 exists.
            git("switch", "-q", "main")
            git("pull", "-q", "--ff-only", "origin", "main")
            git("commit", "-q", "--allow-empty", "-m", "Repair signing workflow")
            mobile, _ = plan(MAIN, "all", "android", "continue", "rc", "v1.0.1")
            self.assertEqual((mobile["source"], mobile["tag"]), (released, "v1.0.1"))
            for ref, tag in ((MAIN, ""), (FEATURE, "v1.0.1"), (MAIN, "v1.0.0"), (MAIN, "v1.0.1\n")):
                with self.assertRaises(ValueError):
                    plan(ref, "all", "android", "continue", "rc", tag)
            data, _ = plan(MAIN, "all", "publish", "patch", "stable", "v1.0.1")
            self.assertEqual(data["tag"], "v1.0.1")
            git("checkout", "-q", "--detach", data["source"])
            gh.side_effect = [
                '[{"tagName":"v1.1.0-alpha.2","isDraft":false},{"tagName":"v1.0.1","isDraft":true}]',
                "",
                "",
            ]
            publish.publish(MAIN, released, "v1.0.1", "publish", "v1.0.1")
            self.assertIn("--latest=true", gh.call_args.args)
            self.assertIn("--prerelease=false", gh.call_args.args)

    def test_stable_fix_continues_stable_line_beside_newer_preview(self):
        with repository():
            git("switch", "-qc", "feature")
            git("commit", "-q", "--allow-empty", "-m", "Preview work")
            git("tag", "v1.1.0-alpha.2")
            git("switch", "-q", "main")
            data, _ = plan(MAIN, "all", "preview", "continue", "stable", "", "fix")
            self.assertEqual(data["tag"], "v1.0.0-fix")
            self.assertEqual(data["previous"], "1.0.0")

    @patch("publish.verify_notes_files", new=lambda tag, mode: None)
    @patch("publish.verify_draft", new=lambda tag, expected: None)
    @patch("publish.verified_assets", new=lambda tag, directory: {})
    @patch("publish.gh")
    def test_stable_fix_suffix_publishes_as_latest(self, gh):
        with repository():
            git("push", "-q", "origin", "main")
            original = git("rev-parse", "HEAD")
            git("checkout", "-q", "--detach", original)
            prepare("1.0.1-fix")
            changelog.archive("v1.0.1-fix", DAY)
            gh.side_effect = ['[]', "", "", ""]
            publish.publish(MAIN, original, "v1.0.1-fix", "publish", "")
            self.assertIn("--latest=true", gh.call_args.args)
            self.assertIn("--prerelease=false", gh.call_args.args)


if __name__ == "__main__":
    unittest.main()
