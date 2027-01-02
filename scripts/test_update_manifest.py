"""Build update.json from synthetic artifacts in a temporary directory."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import unittest
from unittest.mock import patch
from urllib.error import HTTPError

sys.path.insert(0, str(Path(__file__).parent))
import changelog  # noqa: E402
import publish  # noqa: E402
import release_status  # noqa: E402
import site_notes  # noqa: E402
import update_manifest  # noqa: E402
from release_matrix import filenames  # noqa: E402


class ManifestTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.dir = Path(tmp.name)

    def test_scope_notes_in_manifest_and_legacy_fallback(self):
        notes = self.dir / "notes.md"
        notes.write_text("## 本版更新\n### Android\n1. **手机**：测试\n### 桌面端\n1. **电脑**：测试\n"
                         "### Linux、macOS\n1. **托盘**：测试\n### 全平台\n1. **通用**：测试\n", encoding="utf-8")
        scoped = update_manifest.read_notes(notes)
        mobile = update_manifest.android_entry("v1.2.3", "arm64-v8a", 42, "a" * 64, scoped)
        self.assertIn("手机", mobile["notes"])
        self.assertNotIn("电脑", mobile["notes"])
        self.assertIn("通用", mobile["notes"])
        self.assertNotIn("###", mobile["notes"])
        self.release("v1.2.3")
        sums = update_manifest.read_sums(self.dir / "SHA256SUMS.txt")
        for entry in update_manifest.entries("v1.2.3", self.dir, sums, scoped):
            self.assertIn("电脑", entry["notes"])
            self.assertNotIn("手机", entry["notes"])
            self.assertEqual("托盘" in entry["notes"], entry["platform"] != "windows")
        desktop = update_manifest.platform_notes(scoped, "windows")
        self.assertIn("电脑", desktop)
        self.assertNotIn("手机", desktop)
        self.assertNotIn("托盘", desktop)
        self.assertIn("托盘", update_manifest.platform_notes(scoped, "linux"))
        self.assertIn("托盘", update_manifest.platform_notes(scoped, "macos"))
        self.assertEqual(update_manifest.platform_notes("原始说明", "android"), "原始说明")
        self.assertEqual(update_manifest.platform_notes("### 桌面端\n仅桌面", "android"), "")

    def release(self, tag):
        version = tag[1:]
        lines = []
        for i, name in enumerate(filenames(version, desktop_only=True)):
            (self.dir / name).write_bytes(b"x" * (100 + i))
            lines.append(f"{i:064x}  {name}")
        (self.dir / "SHA256SUMS.txt").write_text("\n".join(lines) + "\n", encoding="utf-8")
        sums = update_manifest.read_sums(self.dir / "SHA256SUMS.txt")
        return update_manifest.entries(tag, self.dir, sums, "1. **A**：说明")

    @staticmethod
    def public_release(tag, apk=None):
        assets = [
            dict(name=name, size=100 + i, state="uploaded", digest=f"sha256:{i:064x}",
                 browser_download_url=f"{update_manifest.REPOSITORY}/releases/download/{tag}/{name}")
            for i, name in enumerate(filenames(tag[1:], desktop_only=True))
        ]
        assets.append(dict(name="SHA256SUMS.txt", size=101, state="uploaded"))
        if apk:
            assets.append(dict(name=apk["url"].split("/")[-1], state="uploaded", size=apk["size"],
                               digest="sha256:" + apk["sha256"], browser_download_url=apk["url"]))
        return dict(tag_name=tag, assets=assets, prerelease=False, draft=False)

    def unified(self, tag, *, omit=None, wrong=None, notes=None):
        folder = self.dir / tag
        folder.mkdir(exist_ok=True)
        lines = []
        assets = []
        for i, name in enumerate(filenames(tag[1:])):
            if name == omit:
                continue
            data = b"sample" * (100 + i)
            digest = hashlib.sha256(data).hexdigest()
            (folder / name).write_bytes(b"tampered" if name == wrong else data)
            lines.append(f"{digest}  {name}")
            assets.append(dict(name=name, size=len(data), state="uploaded", digest="sha256:" + digest,
                               browser_download_url=f"{update_manifest.REPOSITORY}/releases/download/{tag}/{name}"))
        sums = folder / "SHA256SUMS.txt"
        sums.write_text("\n".join(lines) + "\n", encoding="utf8")
        assets.append(dict(name=sums.name, size=sums.stat().st_size, state="uploaded",
                           digest="sha256:" + hashlib.sha256(sums.read_bytes()).hexdigest(),
                           browser_download_url=f"{update_manifest.REPOSITORY}/releases/download/{tag}/{sums.name}"))
        manifest = self.dir / "update.json"
        argv = ["update_manifest.py", "--tag", tag, "--unified", "--dir", str(folder), "--output", str(manifest)]
        if notes:
            argv.extend(["--notes", str(notes)])
        if manifest.exists():
            argv.extend(["--merge", str(manifest)])
        with patch.object(sys, "argv", argv), patch("android_release.identity", return_value=11):
            update_manifest.main()
        return (dict(tag_name=tag, draft=False, prerelease="beta" in tag, assets=assets),
                json.loads(manifest.read_text(encoding="utf8")))

    def test_release_notes_match_github_and_every_website_package(self):
        tag = "v1.2.3"
        log = self.dir / "ChangeLog.md"
        log.write_text("# 更新日志\n## Unreleased\n## v1.2.3 - 2027-01-02\n"
                       "[Android]:1.回到稳定版\n[桌面端]:1.CPUI\n[Windows]:1.退出码\n"
                       "[macOS、Linux]:1.托盘\n[macOS]:1.系统代理\n[Linux]:1.解析器\n[全平台]:1.DNS\n",
                       encoding="utf-8")
        sections = changelog.read_log(log)
        notes = self.dir / "changes.md"
        text = changelog.render_release(sections[tag])
        notes.write_text(text, encoding="utf-8")
        release, rows = self.unified(tag, notes=notes)
        body = f"# 下载\n## 本版更新\n{text}\n\n## 安装与升级\n- Windows"
        site = site_notes.update_notes({}, tag, notes, log)
        expected = {
            "android": "1. 回到稳定版\n2. DNS",
            "windows": "1. CPUI\n2. 退出码\n3. DNS",
            "macos": "1. CPUI\n2. 托盘\n3. 系统代理\n4. DNS",
            "linux": "1. CPUI\n2. 托盘\n3. 解析器\n4. DNS",
        }
        self.assertEqual({r["platform"] for r in rows}, set(expected))
        for r in rows:
            self.assertEqual(r["notes"], expected[r["platform"]])
        web = self.dir / "clashlite-web"
        (web / "data").mkdir(parents=True)
        (web / "data/notes.json").write_text(json.dumps(site), encoding="utf-8")
        (web / "update.json").write_text(json.dumps(rows), encoding="utf-8")
        (self.dir / "notes.md").write_text(body, encoding="utf-8")
        publish.verify_notes_files(tag, "publish", self.dir)
        (web / "data/notes.json").write_text("{}", encoding="utf-8")
        publish.verify_notes_files(tag, "draft", self.dir)
        with self.assertRaisesRegex(ValueError, "notes.json"):
            publish.verify_notes_files(tag, "publish", self.dir)
        for i, row in enumerate(rows):
            damaged = rows.copy()
            damaged[i] = dict(row, notes="1. 来自其他平台")
            with self.subTest(url=row["url"]), self.assertRaisesRegex(ValueError, row["platform"]):
                update_manifest.validate_release_notes(tag, sections, body, damaged, site)
        for bad in ("", body.replace("## 本版更新", "## 本版更新\n桌面端泄漏"), body + "\n## 本版更新"):
            with self.assertRaisesRegex(ValueError, "GitHub"):
                update_manifest.validate_release_notes(tag, sections, bad, rows, site)
        release["body"] = body
        for live, code in ((site, 0), (None, 1), ({tag: "旧公告"}, 1)):
            with self.subTest(live=live), patch("release_status.fetch_json", side_effect=[release, rows, live]), \
                    patch("release_status.read_log", return_value=sections), patch("sys.stderr"):
                self.assertEqual(release_status.main(["--unified", "--tag", tag, "--check-notes"]), code)

    def test_preview_without_android_changes_does_not_reuse_stable_notes(self):
        tag = "v1.2.4-beta.1"
        sections = {tag: {"桌面端·菜单": (False, "更新")}}
        notes = self.dir / "changes.md"
        text = changelog.render_release(sections[tag])
        notes.write_text(text, encoding="utf-8")
        self.unified("v1.2.3")
        _, rows = self.unified(tag, notes=notes)
        body = f"## 本版更新\n{text}\n## 安装与升级"
        old = {"v1.2.3": "历史未分组说明"}
        update_manifest.validate_release_notes(tag, sections, body, rows, old)
        with self.assertRaisesRegex(ValueError, "Preview"):
            update_manifest.validate_release_notes(tag, sections, body, rows, {**old, tag: text})
        current = next(r for r in rows if r["platform"] == "android" and r["version"] == tag[1:])
        self.assertEqual(current["notes"], "")
        current["notes"] = "1. CPUI"
        with self.assertRaisesRegex(ValueError, "android"):
            update_manifest.validate_release_notes(tag, sections, body, rows, old)

    def test_unified_release_keeps_legacy_and_advances_both_families(self):
        old = update_manifest.android_entry("v0.6.2", "arm64-v8a", 4096, "de" * 32)
        legacy = dict(old, url=update_manifest.HANDOFF_URL)
        (self.dir / "update.json").write_text(json.dumps([old, legacy]), encoding="utf8")
        for tag in ("v0.6.3", "v0.6.4-beta.1", "v0.6.4"):
            release, rows = self.unified(tag)
            self.assertIn(legacy, rows)
            self.assertNotIn(old, rows)
            self.assertIn("17 packages", release_status.check(release, rows, tag, unified=True))
            self.assertEqual(update_manifest.verify_live_manifest(
                "url", rows, tag=tag, unified=True, fetcher=lambda url: rows, timeout=0), rows)
            keep = {"0.6.2", tag[1:]}
            if release["prerelease"]:
                keep.add("0.6.3")
            self.assertEqual({r["version"] for r in rows}, keep)
            current = [r for r in rows if r["version"] == tag[1:]]
            self.assertEqual([r["version_code"] for r in current if r["platform"] == "android"], [11])
            self.assertFalse(any("version_code" in r for r in current if r["platform"] != "android"))
            self.assertCountEqual([r["abis"][0] for r in current if r["platform"] == "android"],
                                  update_manifest.ANDROID_ABIS)
            for row in current:
                bad = [r for r in rows if r != row]
                with self.subTest(url=row["url"]), self.assertRaises(ValueError):
                    release_status.check(release, bad, tag, unified=True)
            self.assertEqual(self.unified(tag)[1], rows)

    def test_unified_rejects_missing_abi_tampering_and_duplicate_assets(self):
        tag = "v1.2.3"
        for kw in ({"omit": "ClashLite-1.2.3-android-arm64-v8a.apk"},
                   {"wrong": "ClashLite-1.2.3-android-arm64-v8a.apk"},
                   {"wrong": "ClashLite-1.2.3-macos-arm64.dmg"}):
            with self.subTest(kw=kw), self.assertRaises(ValueError):
                self.unified(tag, **kw)
            self.assertFalse((self.dir / "update.json").exists())
        release, rows = self.unified(tag)
        assets = release["assets"]
        for items in (assets[:-2] + assets[-1:], assets + assets[:1], assets[:-1] + [dict(assets[-1], digest="")]):
            with self.assertRaises(ValueError):
                release_status.check(dict(release, assets=items), rows, tag, unified=True)
        apk = next(r for r in rows if r["platform"] == "android")
        for changed in (rows + [apk], [dict(r, abis=["x86_64"]) if r["platform"] == "android" else r for r in rows]):
            with self.assertRaises(ValueError):
                update_manifest.validate_unified(changed, tag)

    def test_public_release_matches_only_the_requested_channel(self):
        tag = "v1.2.0"
        rows = self.release(tag)
        release = self.public_release(tag)
        assets = release["assets"]
        mixed = self.release("v1.3.0-beta.1") + rows
        self.assertIn(tag, release_status.check(release, mixed))
        for key, value in (("size", 0), ("sha256", "f" * 64), ("abis", []),
                           ("version_channel", ["beta"]), ("url", "https://example.org/")):
            with self.subTest(key=key), self.assertRaises(ValueError):
                release_status.check(release, [dict(rows[0], **{key: value}), *rows[1:]])
        for bad in (rows[1:], rows + rows[:1]):
            with self.assertRaises(ValueError):
                release_status.check(release, bad)
        with self.assertRaises(ValueError):
            release_status.check(dict(release, assets=assets[:-1]), rows)

    def test_rate_limits_never_trigger_immediate_retries(self):
        for status, headers, code in [
            (403, {}, 1), (404, {}, 1), (429, {"Retry-After": "60"}, 2),
            (403, {"X-RateLimit-Remaining": "0", "X-RateLimit-Reset": "200"}, 2),
        ]:
            exc = HTTPError(release_status.API, status, "blocked", headers, None)
            with self.subTest(status=status), patch("sys.stderr"), patch.object(
                release_status, "fetch_json", side_effect=exc
            ) as request:
                self.assertEqual(release_status.main([]), code)
                request.assert_called_once()

    def test_lists_only_packages_the_app_can_install(self):
        fresh = self.release("v1.2.0")
        urls = [e["url"] for e in fresh]
        self.assertEqual({e["platform"] for e in fresh}, {"windows", "linux", "macos"})
        self.assertFalse(any(u.endswith((".pkg", ".tar.gz")) for u in urls))
        self.assertTrue(any(u.endswith("-macos-arm64.dmg") for u in urls))
        self.assertTrue(any(u.endswith("-macos-x64.dmg") for u in urls))
        self.assertTrue(any(u.endswith("-linux-arm64.AppImage") for u in urls))
        self.assertTrue(any(u.endswith("-windows-x64-setup.exe") for u in urls))
        for entry in fresh:
            name = entry["url"].rsplit("/", 1)[1]
            self.assertTrue(entry["url"].startswith(
                "https://github.com/ClashLite/Clash-Lite/releases/download/v1.2.0/"))
            self.assertEqual(entry["size"], (self.dir / name).stat().st_size)
            self.assertRegex(entry["sha256"], r"^[0-9a-f]{64}$")
            self.assertEqual(entry["version_channel"], ["stable", "beta"])

    def test_validate_platforms_requires_all_three(self):
        fresh = self.release("v1.2.0")
        update_manifest.validate_platforms(fresh, tag="v1.2.0")
        without_mac = [e for e in fresh if e["platform"] != "macos"]
        with self.assertRaisesRegex(ValueError, "macos"):
            update_manifest.validate_platforms(without_mac, tag="v1.2.0")

    def test_numeric_preview_order(self):
        self.assertGreater(update_manifest.version_key({"version": "1.0.0-beta.10"}),
                           update_manifest.version_key({"version": "1.0.0-beta.9"}))
        self.assertGreater(update_manifest.version_key({"version": "1.0.0-rc.1"}),
                           update_manifest.version_key({"version": "1.0.0-beta.10"}))
        self.assertGreater(update_manifest.version_key({"version": "1.0.0"}),
                           update_manifest.version_key({"version": "1.0.0-rc.1"}))
        self.assertGreater(update_manifest.version_key({"version": "1.0.0-fix"}),
                           update_manifest.version_key({"version": "1.0.0"}))

    def test_missing_checksum_is_an_error(self):
        self.release("v1.2.0")
        with self.assertRaises(ValueError):
            update_manifest.entries("v1.2.0", self.dir, {})
        with self.assertRaises(ValueError):
            update_manifest.entries("1.2.0", self.dir, {})

    def test_android_and_desktop_update_independently(self):
        stable = self.release("v1.2.0")
        mobile = [dict(stable[0], platform="android", version=v)
                  for v in ("0.1.4", "1.2.0", "1.3.0-beta.1")]
        mobile[-1]["version_channel"] = ["beta"]
        for desktop in (stable, self.release("v1.3.0-beta.1")):
            merged = update_manifest.merge(mobile, desktop)
            self.assertCountEqual(merged, mobile + desktop)
        self.assertCountEqual(update_manifest.merge(stable, mobile[:1]), stable + mobile[:1])

    def test_stable_fix_uses_the_same_channel_on_all_platforms(self):
        tag = "v0.6.3-fix"
        rows = self.release(tag)
        apk = update_manifest.android_entry(tag, "arm64-v8a", 4096, "de" * 32)
        release = self.public_release(tag, apk)
        self.assertTrue(all(row["version_channel"] == ["stable", "beta"] for row in [*rows, apk]))
        self.assertIn(tag, release_status.check(release, rows + [apk]))
        with self.assertRaises(ValueError):
            release_status.check(dict(release, prerelease=True), rows + [apk], tag)

    def test_desktop_release_accepts_verified_android_rows_for_the_same_tag(self):
        tag = "v0.6.2"
        rows = self.release(tag)
        base = f"{update_manifest.REPOSITORY}/releases/download/{tag}"
        name = "ClashLite-0.6.2-android-arm64-v8a.apk"
        apk = dict(platform="android", version="0.6.2", abis=["arm64-v8a"], channels=["*"],
                   version_channel=["stable", "beta"], sha256="de" * 32, size=4096, url=f"{base}/{name}")
        release = self.public_release(tag, apk)
        assets = release["assets"]
        old = dict(apk, url=apk["url"].replace("Clash-Lite/", "ClashLite-Android/"))
        self.assertIn(tag, release_status.check(release, rows + [old, apk]))
        self.assertIn(tag, release_status.check(release, rows + [apk]))
        with self.assertRaises(ValueError):
            release_status.check(release, rows + [old])
        newer = update_manifest.android_entry("v0.6.3", "arm64-v8a", 4096, "ab" * 32)
        self.assertIn(tag, release_status.check(release, rows + [old, newer]))
        with self.assertRaises(ValueError):
            release_status.check(release, rows + [old, dict(newer, url="https://example.org/app.apk")])
        with self.assertRaises(ValueError):
            release_status.check(dict(release, assets=assets[:-1]), rows + [old, apk])
        for digest in (apk["sha256"], "sha256:" + "00" * 32, "sha256:bad"):
            bad = dict(assets[-1], digest=digest)
            with self.subTest(digest=digest), self.assertRaises(ValueError):
                release_status.check(dict(release, assets=assets[:-1] + [bad]), rows + [old, apk])
        for change in ({"sha256": "0" * 64}, {"size": 9}, {"abis": ["x86_64"]},
                       {"url": "https://example.org/file.apk"}, {"version_channel": ["beta"]}):
            with self.subTest(change=change), self.assertRaises(ValueError):
                release_status.check(release, rows + [apk, dict(old, **change)])
        with self.assertRaises(ValueError):
            release_status.check(release, rows + [old, apk, apk])

    def legacy_candidate(self, cmd, minimum=26):
        # Old clients pick the URL by ABI alone. Run the real CLI flow with synthetic aapt output.
        with patch.object(sys, "argv", cmd[1:]), patch.object(update_manifest, "_legacy_badging",
                return_value=f"sdkVersion:'{minimum}'\n"), patch("builtins.print"):
            update_manifest.main()

    def test_old_client_cannot_be_offered_a_package_above_its_api_floor(self):
        for text in ("", "sdkVersion:'invalid'", "sdkVersion:'26'\nsdkVersion:'28'",
                     "sdkVersion:'27'", "sdkVersion:'28'", "sdkVersion:'29'"):
            with self.subTest(text=text), patch.object(update_manifest, "_legacy_badging", return_value=text):
                with self.assertRaisesRegex(ValueError, "API 26"):
                    update_manifest.check_legacy_minimum(self.dir / "synthetic.apk")

    def test_android9_handoff_requires_the_exact_release_and_both_hosts(self):
        info = ("package: name='app.clashlite' versionCode='8' versionName='0.6.2'\n"
                "sdkVersion:'28'\nnative-code: 'arm64-v8a'\n")
        for wrong in ("", info.replace("28", "26"), info.replace("28", "29"),
                      info.replace("0.6.2", "0.6.3"), info.replace("arm64-v8a", "x86_64"),
                      info.replace("app.clashlite", "app.clashlite.android"),
                      info + "application-debuggable\n", info + "sdkVersion:'28'\n"):
            with self.subTest(wrong=wrong), patch.object(update_manifest, "_legacy_badging", return_value=wrong):
                with self.assertRaisesRegex(ValueError, "API 28"):
                    update_manifest.check_legacy_minimum("synthetic.apk", android9_handoff=True)
        desktop = self.release("v0.7.0-alpha.1") + self.release("v0.6.2")[::-1]
        original = self.dir / "website.json"
        original.write_text(json.dumps(desktop), encoding="utf-8")
        name = "ClashLite-0.6.2-android-arm64-v8a.apk"
        (self.dir / "legacy").mkdir()
        old = self.dir / "legacy" / name
        data = b"synthetic" * 40
        old.write_bytes(data)
        (self.dir / name).write_bytes(data)
        sha = hashlib.sha256(data).hexdigest()
        (self.dir / "SHA256SUMS.txt").write_text(f"{sha}  {name}\n", encoding="utf-8")
        out = self.dir / "out.json"
        cmd = ["update_manifest.py", "--android", "--legacy-apk", str(old), "--tag", "v0.6.2",
               "--android9-handoff", "--dir", str(self.dir), "--merge", str(original), "--output", str(out)]
        for extra in ("--prune-dead", "--handoff-only"):
            with patch.object(sys, "argv", cmd + [extra]), patch("sys.stderr"), self.assertRaises(SystemExit):
                update_manifest.main()
        with patch.object(sys, "argv", cmd), patch.object(update_manifest, "_legacy_badging", return_value=info):
            update_manifest.main()
        merged = json.loads(out.read_text(encoding="utf-8"))
        self.assertEqual(merged[:-2], desktop)
        self.assertEqual(merged[-2]["url"], update_manifest.android_url("v0.6.2", "arm64-v8a"))
        self.assertEqual(merged[-1]["url"], update_manifest.HANDOFF_URL)
        self.assertEqual({entry["sha256"] for entry in merged[-2:]}, {sha})

    def test_android_handoff_uses_identical_bytes_and_preserves_desktop_and_legacy(self):
        desktop = self.release("v0.6.2")
        original = self.dir / "original.json"
        original.write_text(json.dumps(desktop), encoding="utf-8")
        name = "ClashLite-0.6.2-android-arm64-v8a.apk"
        data = b"PK\x03\x04" + b"synthetic" * 40
        (self.dir / name).write_bytes(data)
        (self.dir / "legacy").mkdir()
        old = self.dir / "legacy" / name
        old.write_bytes(data)
        sha = hashlib.sha256(data).hexdigest()
        (self.dir / "SHA256SUMS.txt").write_text(f"{sha}  {name}\n", encoding="utf-8")
        out = self.dir / "updated.json"
        cmd = [sys.executable, str(Path(__file__).with_name("update_manifest.py")),
               "--android", "--legacy-apk", str(old), "--tag", "v0.6.2",
               "--dir", str(self.dir), "--merge", str(original), "--output", str(out)]
        out.write_bytes(b"keep existing manifest")
        with self.assertRaisesRegex(ValueError, "API 26"):
            self.legacy_candidate(cmd, 28)
        self.assertEqual(out.read_bytes(), b"keep existing manifest")
        self.legacy_candidate(cmd)
        merged = json.loads(out.read_text(encoding="utf-8"))
        self.assertCountEqual([e for e in merged if e["platform"] != "android"], desktop)
        mobile = [e for e in merged if e["platform"] == "android"]
        self.assertEqual(len(mobile), 2)
        self.assertTrue(mobile[0]["url"].startswith(update_manifest.REPOSITORY + "/"))
        self.assertEqual({e["sha256"] for e in mobile}, {sha})
        self.assertEqual({e["size"] for e in mobile}, {len(data)})
        self.assertEqual({e["url"] for e in mobile}, {
            f"https://github.com/ClashLite/{repo}/releases/download/v0.6.2/{name}"
            for repo in ("Clash-Lite", "ClashLite-Android")})
        self.assertEqual(update_manifest.merge(merged, mobile), merged)
        current = next(e for e in mobile if "/Clash-Lite/" in e["url"])
        legacy = next(e for e in mobile if "/ClashLite-Android/" in e["url"])
        for incomplete in ([], desktop, [legacy], [dict(current, sha256="bad")]):
            with self.subTest(rows=len(incomplete)), self.assertRaises(ValueError):
                update_manifest.verify_live_manifest(
                    "https://example.invalid/", incomplete, tag="v0.6.2", android=True,
                    fetcher=lambda _: self.fail("Incomplete local input must not poll the website"),
                    timeout=0)
        later = dict(current, version="0.6.3", url=current["url"].replace("0.6.2", "0.6.3"))
        self.assertCountEqual(update_manifest.merge(merged, [later]), desktop + [legacy, later])
        old.write_bytes(data[:-1] + b"!")
        failed = subprocess.run(cmd, capture_output=True, text=True)
        self.assertNotEqual(failed.returncode, 0)
        self.assertIn("identical ARM64 APK", failed.stderr)
        self.assertEqual(json.loads(out.read_text(encoding="utf-8")), merged)
        changed = [dict(e, sha256="00" * 32) for e in mobile]
        with self.assertRaises(ValueError):
            update_manifest.merge(merged, changed)
        next_desktop = self.release("v0.6.3")
        self.assertCountEqual(update_manifest.merge(merged, next_desktop), mobile + next_desktop)

    def test_legacy_only_handoff_keeps_desktop_and_never_invents_a_main_download(self):
        tag = update_manifest.HANDOFF_TAG
        desktop = self.release(tag)
        original = self.dir / "original.json"
        original.write_text(json.dumps(desktop), encoding="utf-8")
        name = update_manifest.HANDOFF_URL.rsplit("/", 1)[1]
        data = b"offline migration fixture"
        (self.dir / name).write_bytes(data)
        old = self.dir / "readback" / name
        old.parent.mkdir()
        old.write_bytes(data)
        sha = hashlib.sha256(data).hexdigest()
        (self.dir / "SHA256SUMS.txt").write_text(f"{sha}  {name}\n", encoding="utf-8")
        out = self.dir / "candidate.json"
        cmd = [sys.executable, str(Path(__file__).with_name("update_manifest.py")),
               "--android", "--handoff-only", "--legacy-apk", str(old), "--tag", tag,
               "--dir", str(self.dir), "--merge", str(original), "--output", str(out)]
        out.write_bytes(b"keep existing manifest")
        with self.assertRaisesRegex(ValueError, "API 26"):
            self.legacy_candidate(cmd, 28)
        self.assertEqual(out.read_bytes(), b"keep existing manifest")
        self.legacy_candidate(cmd)
        manifest = json.loads(out.read_text(encoding="utf-8"))
        legacy = dict(update_manifest.android_entry(tag, "arm64-v8a", len(data), sha),
                      url=update_manifest.HANDOFF_URL)
        self.assertEqual(manifest, desktop + [legacy])
        verified = update_manifest.verify_live_manifest(
            "https://example.invalid/", manifest, tag=tag, android=True, handoff_only=True,
            fetcher=lambda _: manifest, timeout=0)
        self.assertEqual(verified, manifest)
        main = update_manifest.android_entry("v0.6.3", "arm64-v8a", 4096, "ab" * 32)
        self.assertCountEqual(update_manifest.merge(manifest, [main]), desktop + [main, legacy])
        for invalid in (desktop, manifest + [main], desktop + [dict(legacy, sha256="wrong")],
                        desktop + [dict(legacy, url="https://example.invalid/not-published.apk")]):
            with self.assertRaises(ValueError):
                update_manifest.verify_live_manifest(
                    "https://example.invalid/", invalid, tag=tag, android=True, handoff_only=True,
                    fetcher=lambda _: self.fail("Do not fetch an invalid local manifest"), timeout=0)
        def without(option):
            index = cmd.index(option)
            return cmd[:index] + cmd[index + 2:]

        for bad in (cmd + ["--prune-dead"], cmd + ["--tag", "v0.6.3"],
                    without("--legacy-apk"), without("--merge")):
            self.assertNotEqual(subprocess.run(bad, capture_output=True).returncode, 0)
        for rows in ([], desktop + [main], desktop + [dict(legacy, sha256="00" * 32)]):
            original.write_text(json.dumps(rows), encoding="utf-8")
            self.assertNotEqual(subprocess.run(cmd, capture_output=True).returncode, 0)
        original.write_text(json.dumps(desktop), encoding="utf-8")
        old.write_bytes(data[:-1] + b"!")
        self.assertNotEqual(subprocess.run(cmd, capture_output=True).returncode, 0)
        self.assertEqual(json.loads(out.read_text(encoding="utf-8")), manifest)

    def test_desktop_verifies_a_separate_legacy_release_with_the_same_version(self):
        tag = update_manifest.HANDOFF_TAG
        old = dict(update_manifest.android_entry(tag, "arm64-v8a", 4096, "ab" * 32),
                   url=update_manifest.HANDOFF_URL)
        rows = self.release(tag) + [old]
        desktop = self.public_release(tag)
        legacy = self.public_release(tag, old)
        asset = legacy["assets"][-1]
        fetched = []
        message = release_status.check(desktop, rows,
            handoff_fetcher=lambda url: fetched.append(url) or legacy)
        self.assertEqual(fetched, ["https://api.github.com/repos/ClashLite/ClashLite-Android/releases/tags/" + tag])
        self.assertIn(tag, message)
        with self.assertRaises(ValueError):
            release_status.check(desktop, rows)
        for invalid in (dict(legacy, tag_name="v0.6.3"), dict(legacy, draft=True),
                        dict(legacy, prerelease=True), dict(legacy, assets=[]),
                        dict(legacy, assets=[asset, asset])):
            with self.assertRaises(ValueError):
                release_status.check(desktop, rows, handoff_fetcher=lambda _: invalid)
        for change in ({"digest": "sha256:" + "00" * 32}, {"size": 1024}, {"state": "deleted"},
                       {"browser_download_url": "https://example.invalid/wrong.apk"}):
            with self.assertRaises(ValueError):
                release_status.check(desktop, rows,
                    handoff_fetcher=lambda _: dict(legacy, assets=[dict(asset, **change)]))

    def test_android_manifest_rejects_empty_wrong_tag_missing_or_corrupt_packages(self):
        tag = "v0.6.2"
        name = "ClashLite-0.6.2-android-arm64-v8a.apk"
        data = b"test apk"
        digest = hashlib.sha256(data).hexdigest()
        with self.assertRaises(ValueError):
            update_manifest.android_entries(tag, self.dir, {})
        for invalid in ("0.6.2", "v0.6.2/other", "v0.6.2-beta.0"):
            with self.subTest(tag=invalid), self.assertRaises(ValueError):
                update_manifest.android_entries(invalid, self.dir, {})
        with self.assertRaises(FileNotFoundError):
            update_manifest.android_entries(tag, self.dir, {name: digest})
        for size in (0, 3, 256 * 1024 * 1024 + 1):
            with self.subTest(size=size), self.assertRaises(ValueError):
                update_manifest.android_entry(tag, "arm64-v8a", size, digest)
        (self.dir / name).write_bytes(data)
        for sums in ({}, {name: "ab" * 32}, {name: "bad"}):
            with self.subTest(sums=sums), self.assertRaises(ValueError):
                update_manifest.android_entries(tag, self.dir, sums)
        with self.assertRaises(ValueError):
            update_manifest.android_entries(tag, self.dir, {name: digest}, legacy_apk=self.dir / name)
        with self.assertRaises(ValueError):
            update_manifest.android_entries("v0.6.3", self.dir, {}, legacy_apk=self.dir / name)
        for tag in ("v0.6.3", "v0.6.3-beta.1", "v0.6.3-fix"):
            sums = {}
            for abi in ("arm64-v8a", "x86_64", "armeabi-v7a"):
                path = self.dir / f"ClashLite-{tag[1:]}-android-{abi}.apk"
                path.write_bytes(data)
                sums[path.name] = digest
            with patch("android_release.identity", return_value=11) as identity:
                rows = update_manifest.android_entries(tag, self.dir, sums)
            identity.assert_called_once_with(self.dir / f"ClashLite-{tag[1:]}-android-arm64-v8a.apk",
                                             tag[1:], "arm64-v8a")
            self.assertEqual(rows[0]["version_code"], 11)
            self.assertEqual([r["abis"] for r in rows], [["arm64-v8a"]])
            for row in rows:
                self.assertEqual(row["version_channel"], ["beta"] if "beta" in tag else ["stable", "beta"])
                self.assertTrue(row["url"].startswith(update_manifest.REPOSITORY + "/releases/download/"))
            with self.assertRaises(ValueError):
                update_manifest.android_entries(tag, self.dir, sums, legacy_apk=self.dir / name)
            self.assertEqual(update_manifest.verify_live_manifest(
                "https://example.invalid/", rows, tag=tag, android=True,
                fetcher=lambda _: rows, timeout=0), rows)

    def test_preview_keeps_stable_and_stable_replaces_older(self):
        stable = self.release("v1.2.0")
        preview = self.release("v1.3.0-beta.1")
        self.assertEqual(preview[0]["version_channel"], ["beta"])
        merged = update_manifest.merge(stable, preview)
        self.assertEqual({e["version"] for e in merged}, {"1.2.0", "1.3.0-beta.1"})
        rc = self.release("v1.3.0-rc.1")
        self.assertEqual(rc[0]["version_channel"], ["beta"])
        merged = update_manifest.merge(merged, rc)
        self.assertEqual({e["version"] for e in merged}, {"1.2.0", "1.3.0-rc.1"})
        newer = self.release("v1.3.0")
        merged = update_manifest.merge(merged, newer)
        self.assertEqual({e["version"] for e in merged}, {"1.3.0"})

    def test_command_line_writes_json(self):
        self.release("v1.2.0")
        notes = self.dir / "notes.md"
        notes.write_text("# v1.2.0\n\n1. **A**：说明\n", encoding="utf-8")
        out = self.dir / "update.json"
        subprocess.run(
            [sys.executable, str(Path(__file__).with_name("update_manifest.py")),
             "--tag", "v1.2.0", "--dir", str(self.dir), "--notes", str(notes),
             "--output", str(out)],
            check=True, capture_output=True,
        )
        data = json.loads(out.read_text(encoding="utf-8"))
        self.assertTrue(data)
        self.assertEqual(data[0]["notes"], "1. **A**：说明")

    def _start_server(self, handler_cls):
        server = ThreadingHTTPServer(("127.0.0.1", 0), handler_cls)
        thread = threading.Thread(target=server.serve_forever, daemon=True)
        thread.start()
        # unittest runs cleanups in reverse order. Stop polling before closing the socket.
        self.addCleanup(server.server_close)
        self.addCleanup(thread.join)
        self.addCleanup(server.shutdown)
        return f"http://127.0.0.1:{server.server_address[1]}"

    def test_prune_dead_removes_404_and_keeps_live_links(self):
        class Handler(BaseHTTPRequestHandler):
            def do_HEAD(self):
                if self.path == "/alive-head":
                    self.send_response(200)
                elif self.path == "/alive-get-only":
                    self.send_response(405)
                elif self.path == "/gone":
                    self.send_response(410)
                else:
                    self.send_response(404)
                self.end_headers()

            def do_GET(self):
                if self.path == "/alive-get-only":
                    self.send_response(206)
                    self.send_header("Content-Length", "1")
                    self.end_headers()
                    self.wfile.write(b"x")
                else:
                    self.send_response(404)
                    self.end_headers()

            def log_message(self, format, *args):
                pass

        base = self._start_server(Handler)
        items = [
            {"version": "0.4.2", "platform": "windows", "url": f"{base}/missing"},
            {"version": "0.4.2", "platform": "linux", "url": f"{base}/gone"},
            {"version": "0.4.3", "platform": "windows", "url": f"{base}/alive-head"},
            {"version": "0.4.3", "platform": "macos", "url": f"{base}/alive-get-only"},
            {"version": "0.4.1", "platform": "linux", "url": "not-a-url"},
        ]
        live, removed = update_manifest.prune_dead(items)
        self.assertEqual([e["url"] for e in live], [f"{base}/alive-head", f"{base}/alive-get-only"])
        self.assertEqual(len(removed), 3)

    def test_cli_prune_dead_drops_stale_stable_entries(self):
        class Handler(BaseHTTPRequestHandler):
            def do_HEAD(self):
                self.send_response(404)
                self.end_headers()

            def log_message(self, format, *args):
                pass

        base = self._start_server(Handler)
        self.release("v1.3.0-beta.1")
        existing = self.dir / "existing.json"
        existing.write_text(json.dumps([{
            "platform": "windows",
            "version": "1.2.0",
            "url": f"{base}/releases/download/v1.2.0/ClashLite-1.2.0-windows-x64.zip",
            "sha256": "a" * 64,
            "size": 1234,
            "abis": ["x86_64", "x64"],
            "channels": ["zip"],
            "version_channel": ["stable", "beta"],
            "notes": "",
        }]), encoding="utf-8")
        out = self.dir / "update.json"
        subprocess.run(
            [sys.executable, str(Path(__file__).with_name("update_manifest.py")),
             "--tag", "v1.3.0-beta.1", "--dir", str(self.dir),
             "--merge", str(existing), "--output", str(out), "--prune-dead"],
            check=True, capture_output=True,
        )
        data = json.loads(out.read_text(encoding="utf-8"))
        self.assertEqual({e["version"] for e in data}, {"1.3.0-beta.1"})
        self.assertEqual({e["platform"] for e in data}, {"windows", "linux", "macos"})

    def test_verify_live_manifest_retries_until_updated(self):
        expected = self.release("v1.2.0")
        stale = [{"version": "1.1.0", "platform": "windows", "url": "https://example.com/old.zip"}]
        state = {"calls": 0}

        class Handler(BaseHTTPRequestHandler):
            def do_GET(self):
                state["calls"] += 1
                payload = stale if state["calls"] == 1 else expected
                body = json.dumps(payload).encode("utf-8")
                self.send_response(200)
                self.send_header("Content-Type", "application/json")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def log_message(self, format, *args):
                pass

        base = self._start_server(Handler)
        live = update_manifest.verify_live_manifest(
            f"{base}/update.json",
            expected,
            tag="v1.2.0",
            timeout=5,
            interval=0,
            sleep=lambda _: None,
        )
        self.assertEqual(live, expected)
        self.assertEqual(state["calls"], 2)

    def test_verify_live_manifest_fails_on_timeout(self):
        expected = self.release("v1.2.0")
        with self.assertRaisesRegex(RuntimeError, "did not match expected content"):
            update_manifest.verify_live_manifest(
                "https://example.invalid/update.json",
                expected,
                tag="v1.2.0",
                timeout=0,
                interval=0,
                fetcher=lambda _: [],
                sleep=lambda _: None,
            )


if __name__ == "__main__":
    unittest.main()
