"""Build update.json from synthetic artifacts in a temporary directory."""
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import threading
import unittest

sys.path.insert(0, str(Path(__file__).parent))
import update_manifest  # noqa: E402
from release_matrix import filenames  # noqa: E402


class ManifestTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.dir = Path(tmp.name)

    def release(self, tag):
        version = tag[1:]
        lines = []
        for i, name in enumerate(filenames(version)):
            (self.dir / name).write_bytes(b"x" * (100 + i))
            lines.append(f"{i:064x}  {name}")
        (self.dir / "SHA256SUMS.txt").write_text("\n".join(lines) + "\n", encoding="utf-8")
        sums = update_manifest.read_sums(self.dir / "SHA256SUMS.txt")
        return update_manifest.entries(tag, self.dir, sums, "1. **A**：说明")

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

    def test_missing_checksum_is_an_error(self):
        self.release("v1.2.0")
        with self.assertRaises(ValueError):
            update_manifest.entries("v1.2.0", self.dir, {})
        with self.assertRaises(ValueError):
            update_manifest.entries("1.2.0", self.dir, {})

    def test_preview_keeps_stable_and_stable_replaces_older(self):
        stable = self.release("v1.2.0")
        preview = self.release("v1.3.0-beta.1")
        self.assertEqual(preview[0]["version_channel"], ["beta"])
        merged = update_manifest.merge(stable, preview)
        self.assertEqual({e["version"] for e in merged}, {"1.2.0", "1.3.0-beta.1"})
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
        self.addCleanup(server.shutdown)
        self.addCleanup(server.server_close)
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
