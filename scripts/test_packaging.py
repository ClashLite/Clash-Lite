"""Offline unit tests for packaging, installer builders, and release verification."""
import hashlib
import io
import os
from pathlib import Path
import re
import struct
import subprocess
import sys
import tarfile
import tempfile
import time
import unittest
from unittest import mock
import urllib.error
import xml.etree.ElementTree as ET
import zipfile
import zlib

SCRIPTS_DIR = Path(__file__).resolve().parent
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))

import android_compose
import desktop_ci
import installer
import misans_subset
import package
import release_matrix
import verify_release


def _png_stream(data: bytes):
    """Return ``((width, height, bit_depth, color_type), decompressed_scanlines)`` for a PNG."""
    if not data.startswith(b"\x89PNG\r\n\x1a\n"):
        raise AssertionError("not a PNG image")
    pos = 8
    width = height = bit_depth = color_type = None
    idat = bytearray()
    while pos + 8 <= len(data):
        length, kind = struct.unpack(">I4s", data[pos : pos + 8])
        chunk = data[pos + 8 : pos + 8 + length]
        pos += 12 + length
        if kind == b"IHDR":
            width, height, bit_depth, color_type = struct.unpack(">IIBB", chunk[:10])
        elif kind == b"IDAT":
            idat.extend(chunk)
        elif kind == b"IEND":
            break
    if width is None or height is None:
        raise AssertionError("PNG missing IHDR")
    return (width, height, bit_depth, color_type), zlib.decompress(bytes(idat))


def _png_info(data: bytes):
    """Return ``((width, height), top_left_alpha)`` from a PNG byte stream using stdlib only."""
    (width, height, bit_depth, color_type), raw = _png_stream(data)
    # Top-left pixel (0, 0) has no left or above neighbor, so its raw bytes
    # after decompression are identical under all five PNG filter methods.
    if color_type == 6 and bit_depth == 8:  # RGBA8
        alpha = raw[4]
    elif color_type == 6 and bit_depth == 16:  # RGBA16
        alpha = struct.unpack(">H", raw[7:9])[0]
    elif color_type == 4 and bit_depth == 8:  # GA8
        alpha = raw[2]
    else:
        alpha = None
    return (width, height), alpha


def _png_first_row_alphas(data: bytes):
    """Return the alpha values of the first scanline of an 8-bit RGBA PNG."""
    (width, _, bit_depth, color_type), raw = _png_stream(data)
    if color_type != 6 or bit_depth != 8:
        raise AssertionError("expected an 8-bit RGBA PNG")
    stride = width * 4
    method = raw[0]
    row = bytearray(raw[1 : 1 + stride])
    if method in (1, 4):  # Sub; Paeth reduces to the left neighbour without a row above
        for i in range(4, stride):
            row[i] = (row[i] + row[i - 4]) & 255
    elif method == 3:  # Average of the left neighbour and zero
        for i in range(4, stride):
            row[i] = (row[i] + (row[i - 4] >> 1)) & 255
    elif method not in (0, 2):  # None; Up reduces to no change without a row above
        raise AssertionError("unknown PNG filter method")
    return row[3::4]


def _ico_frames(data: bytes):
    """Return ``{(width, height): top_left_alpha}`` for all frames in an ICO file."""
    reserved, img_type, count = struct.unpack("<HHH", data[:6])
    if reserved != 0 or img_type != 1:
        raise AssertionError("not an ICO image")
    frames = {}
    for i in range(count):
        base = 6 + i * 16
        w, h, _, _, _, _, size, offset = struct.unpack("<BBBBHHII", data[base : base + 16])
        w = 256 if w == 0 else w
        h = 256 if h == 0 else h
        payload = data[offset : offset + size]
        if payload.startswith(b"\x89PNG\r\n\x1a\n"):
            dim, alpha = _png_info(payload)
            frames[dim] = alpha
        else:
            hdr_size, bw, bh, _planes, bpp = struct.unpack("<IiiHH", payload[:16])
            dim = (bw, abs(bh) // 2)
            if bpp == 32:
                # Bottom-up BGRA DIB: top-left pixel is the start of the last row.
                row_bytes = bw * 4
                top_row = hdr_size + (dim[1] - 1) * row_bytes if bh > 0 else hdr_size
                alpha = payload[top_row + 3]
            else:
                alpha = None
            frames[dim] = alpha
    return frames


def make_synthetic_linux_zip(dest, *, executable=True, tamper_core=False):
    core_bytes = b"\x7fELFfake-concord-tampered" if tamper_core else b"\x7fELFfake-concord"
    core_sha = hashlib.sha256(b"\x7fELFfake-concord").hexdigest()
    geo_map = []
    with zipfile.ZipFile(dest, "w", zipfile.ZIP_DEFLATED) as z:
        for name, data in (("clashlite", b"\x7fELFfake-clashlite"), ("concord", core_bytes)):
            info = zipfile.ZipInfo(name)
            mode = 0o100755 if executable else 0o100644
            info.external_attr = mode << 16
            z.writestr(info, data)
        z.writestr(package.MISANS, b"synthetic-font")
        for geo_name, _ in package.GEO:
            payload = f"synthetic-{geo_name}".encode("utf-8")
            geo_map.append((geo_name, hashlib.sha256(payload).hexdigest()))
            z.writestr(geo_name, payload)
        for rel, dest_name in package.LICENSE_FILES:
            z.write(package.ROOT / rel, dest_name)
        for notice_name, text in package.notice_texts().items():
            z.writestr(notice_name, text)
        z.writestr("data/", "")
    return core_sha, geo_map


class PackageVerificationTests(unittest.TestCase):
    def test_android_runtime_exports_include_the_camera_decoder(self):
        decoder = "Java_app_clashlite_android_RustRuntime_scanQr"
        exports = [f"FUNC GLOBAL DEFAULT 5 {name}" for name in android_compose.JNI_SYMBOLS]
        android_compose.check_runtime_symbols("\n".join(exports))
        old = "\n".join(line for line in exports if not line.endswith(decoder))
        for symbols in (old, old + f"\nFUNC GLOBAL DEFAULT UND {decoder}", ""):
            with self.subTest(empty=not symbols), self.assertRaisesRegex(SystemExit, decoder if symbols else "Missing"):
                android_compose.check_runtime_symbols(symbols)

    def fixture_font(self, folder):
        # CI runs these offline tests before downloading the release font.
        path = folder / "MiSansVF.ttf"
        path.write_bytes(b"fixture-font")
        return mock.patch.object(package, "MISANS", path)


    def test_download_file_retries_transient_http_errors(self):
        calls = []

        def fake_urlopen(url, timeout):
            calls.append((url, timeout))
            if len(calls) < 3:
                raise urllib.error.HTTPError(
                    url, 503, "Backend.max_conn reached", hdrs=None, fp=None
                )
            return io.BytesIO(b"geo-payload")

        with tempfile.TemporaryDirectory() as tmp:
            dest = Path(tmp) / "geoip.dat"
            with mock.patch("urllib.request.urlopen", side_effect=fake_urlopen), mock.patch(
                "package.time.sleep"
            ) as sleep:
                package.download_file("https://example/geoip.dat", dest, timeout=90, backoff=1.0)
            self.assertEqual(dest.read_bytes(), b"geo-payload")
            self.assertEqual(len(calls), 3)
            self.assertEqual([c.args[0] for c in sleep.call_args_list], [1.0, 2.0])

    def test_download_file_does_not_retry_client_errors(self):
        def fake_urlopen(url, timeout):
            raise urllib.error.HTTPError(url, 404, "Not Found", hdrs=None, fp=None)

        with tempfile.TemporaryDirectory() as tmp:
            dest = Path(tmp) / "missing.dat"
            with mock.patch("urllib.request.urlopen", side_effect=fake_urlopen) as opener, mock.patch(
                "package.time.sleep"
            ) as sleep:
                with self.assertRaises(urllib.error.HTTPError):
                    package.download_file("https://example/missing.dat", dest, timeout=90)
            self.assertEqual(opener.call_count, 1)
            sleep.assert_not_called()

    def test_verify_windows_zip_requires_bundled_ui_font(self):
        core_bytes = b"MZfake-concord"
        core_sha = hashlib.sha256(core_bytes).hexdigest()
        for include_font in (True, False):
            with tempfile.TemporaryDirectory() as tmp:
                archive = Path(tmp) / "ClashLite-0.6.0-windows-x64.zip"
                geo_map = []
                with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as z:
                    z.writestr("clashlite.exe", b"MZfake-clashlite")
                    z.writestr("concord.exe", core_bytes)
                    for geo_name, _ in package.GEO:
                        payload = f"synthetic-{geo_name}".encode("utf-8")
                        geo_map.append((geo_name, hashlib.sha256(payload).hexdigest()))
                        z.writestr(geo_name, payload)
                    for rel, dest_name in package.LICENSE_FILES:
                        z.write(package.ROOT / rel, dest_name)
                    for notice_name, text in package.notice_texts().items():
                        z.writestr(notice_name, text)
                    z.writestr("data/", "")
                    if include_font:
                        for _, dest_name in package.WINDOWS_ASSET_FILES:
                            z.writestr(dest_name, b"synthetic-font")
                if include_font:
                    package.verify_archive(
                        archive,
                        system="windows",
                        binary_sha=core_sha,
                        geo=geo_map,
                        check_hashes=True,
                    )
                else:
                    with self.assertRaisesRegex(ValueError, "MiSansVF.ttf"):
                        package.verify_archive(
                            archive,
                            system="windows",
                            binary_sha=core_sha,
                            geo=geo_map,
                            check_hashes=True,
                        )

    def test_verify_linux_zip_success(self):
        with tempfile.TemporaryDirectory() as tmp:
            archive = Path(tmp) / "ClashLite-0.2.5-linux-x64.zip"
            core_sha, geo_map = make_synthetic_linux_zip(archive)
            package.verify_archive(
                archive,
                system="linux",
                binary_sha=core_sha,
                geo=geo_map,
                check_hashes=True,
            )

    def test_verify_linux_zip_rejects_non_executable(self):
        with tempfile.TemporaryDirectory() as tmp:
            archive = Path(tmp) / "ClashLite-0.2.5-linux-x64.zip"
            core_sha, geo_map = make_synthetic_linux_zip(archive, executable=False)
            with self.assertRaisesRegex(ValueError, "not executable"):
                package.verify_archive(
                    archive,
                    system="linux",
                    binary_sha=core_sha,
                    geo=geo_map,
                    check_hashes=True,
                )

    def test_verify_linux_zip_rejects_tampered_core(self):
        with tempfile.TemporaryDirectory() as tmp:
            archive = Path(tmp) / "ClashLite-0.2.5-linux-x64.zip"
            core_sha, geo_map = make_synthetic_linux_zip(archive, tamper_core=True)
            with self.assertRaisesRegex(ValueError, "Concord SHA-256 mismatch"):
                package.verify_archive(
                    archive,
                    system="linux",
                    binary_sha=core_sha,
                    geo=geo_map,
                    check_hashes=True,
                )

    def test_verify_macos_zip_requires_icns_and_bundle_files(self):
        with tempfile.TemporaryDirectory() as tmp:
            archive = Path(tmp) / "ClashLite-0.2.5-macos-arm64.zip"
            core_bytes = b"macho-concord"
            core_sha = hashlib.sha256(core_bytes).hexdigest()
            geo_map = []
            with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as z:
                z.writestr("Clash Lite.app/Contents/Info.plist", b"plist")
                z.writestr("Clash Lite.app/Contents/MacOS/clashlite", b"macho-app")
                z.writestr("Clash Lite.app/Contents/MacOS/concord", core_bytes)
                z.writestr("Clash Lite.app/Contents/Resources/AppIcon.icns", b"icns")
                for geo_name, _ in package.GEO:
                    payload = f"geo-{geo_name}".encode("utf-8")
                    geo_map.append((geo_name, hashlib.sha256(payload).hexdigest()))
                    z.writestr(f"Clash Lite.app/Contents/Resources/{geo_name}", payload)
                for rel, dest_name in package.LICENSE_FILES:
                    z.write(package.ROOT / rel, dest_name)
                for notice_name, text in package.notice_texts().items():
                    z.writestr(notice_name, text)
            package.verify_archive(
                archive,
                system="darwin",
                binary_sha=core_sha,
                geo=geo_map,
                check_hashes=True,
            )

    def _make_macos_zip(self, archive, core_bytes, *, root_notice=None, bundle_notice=None):
        geo_map = []
        with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as z:
            z.writestr("Clash Lite.app/Contents/Info.plist", b"plist")
            z.writestr("Clash Lite.app/Contents/MacOS/clashlite", b"macho-app")
            z.writestr("Clash Lite.app/Contents/MacOS/concord", core_bytes)
            z.writestr("Clash Lite.app/Contents/Resources/AppIcon.icns", b"icns")
            for geo_name, _ in package.GEO:
                payload = f"geo-{geo_name}".encode("utf-8")
                geo_map.append((geo_name, hashlib.sha256(payload).hexdigest()))
                z.writestr(f"Clash Lite.app/Contents/Resources/{geo_name}", payload)
            for rel, dest_name in package.LICENSE_FILES:
                z.write(package.ROOT / rel, dest_name)
            notices = package.notice_texts()
            for notice_name, text in notices.items():
                if notice_name == "Concord-NOTICE.txt" and root_notice is not None:
                    text = root_notice
                z.writestr(notice_name, text)
            if bundle_notice is not None:
                z.writestr("Clash Lite.app/Contents/Resources/Licenses/Concord-NOTICE.txt", bundle_notice)
        return geo_map

    def test_verify_macos_zip_accepts_documented_adhoc_signed_core(self):
        upstream_sha = hashlib.sha256(b"macho-concord-unsigned").hexdigest()
        signed_bytes = b"macho-concord-adhoc-signed"
        signed_sha = hashlib.sha256(signed_bytes).hexdigest()
        with tempfile.TemporaryDirectory() as tmp:
            archive = Path(tmp) / "ClashLite-0.5.0-macos-x64.zip"
            with mock.patch.object(package, "BINARY_SHA", upstream_sha):
                notice = package.notice_texts(bundled_core_sha=signed_sha)["Concord-NOTICE.txt"]
            geo_map = self._make_macos_zip(
                archive,
                signed_bytes,
                root_notice=notice,
                bundle_notice=notice,
            )
            package.verify_archive(
                archive,
                system="darwin",
                binary_sha=upstream_sha,
                geo=geo_map,
                check_hashes=True,
            )

    def test_verify_macos_zip_rejects_undocumented_core_mismatch(self):
        upstream_sha = hashlib.sha256(b"macho-concord-unsigned").hexdigest()
        with tempfile.TemporaryDirectory() as tmp:
            archive = Path(tmp) / "ClashLite-0.5.0-macos-x64.zip"
            geo_map = self._make_macos_zip(archive, b"macho-concord-tampered")
            with self.assertRaisesRegex(ValueError, "Concord SHA-256 mismatch"):
                package.verify_archive(
                    archive,
                    system="darwin",
                    binary_sha=upstream_sha,
                    geo=geo_map,
                    check_hashes=True,
                )

    def test_verify_macos_zip_rejects_mismatched_bundle_notice(self):
        upstream_sha = hashlib.sha256(b"macho-concord-unsigned").hexdigest()
        signed_bytes = b"macho-concord-adhoc-signed"
        signed_sha = hashlib.sha256(signed_bytes).hexdigest()
        with tempfile.TemporaryDirectory() as tmp:
            archive = Path(tmp) / "ClashLite-0.5.0-macos-x64.zip"
            with mock.patch.object(package, "BINARY_SHA", upstream_sha):
                root_notice = package.notice_texts(bundled_core_sha=signed_sha)["Concord-NOTICE.txt"]
                stale_bundle_notice = package.notice_texts()["Concord-NOTICE.txt"]
            geo_map = self._make_macos_zip(
                archive,
                signed_bytes,
                root_notice=root_notice,
                bundle_notice=stale_bundle_notice,
            )
            with self.assertRaisesRegex(ValueError, "Concord SHA-256 mismatch"):
                package.verify_archive(
                    archive,
                    system="darwin",
                    binary_sha=upstream_sha,
                    geo=geo_map,
                    check_hashes=True,
                )

    def test_mac_bundle_signs_unsigned_core_before_signing_app(self):
        unsigned_bytes = b"macho-concord-unsigned"
        signed_bytes = b"macho-concord-signed"
        upstream_sha = hashlib.sha256(unsigned_bytes).hexdigest()
        signed_sha = hashlib.sha256(signed_bytes).hexdigest()
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            folder = tmp_path / "release"
            folder.mkdir()
            (folder / "clashlite").write_bytes(b"macho-app")
            core = folder / "concord"
            core.write_bytes(unsigned_bytes)
            for name, _ in package.GEO:
                (folder / name).write_bytes(b"geo")
            out = tmp_path / "bundle"
            out.mkdir()
            calls = []

            def fake_run(cmd, **kwargs):
                calls.append(cmd)
                if cmd[:3] == ["codesign", "--verify", "--strict"]:
                    return mock.Mock(returncode=1)
                if cmd[:4] == ["codesign", "--force", "--sign", "-"] and cmd[4].endswith("concord"):
                    Path(cmd[4]).write_bytes(signed_bytes)
                return mock.Mock(returncode=0)

            with (
                mock.patch.object(package, "BINARY_SHA", upstream_sha),
                self.fixture_font(folder),
                mock.patch.object(package, "build_mac_icns") as icns,
                mock.patch.object(package.subprocess, "run", side_effect=fake_run),
            ):
                app, core_signed_sha = package.mac_bundle(folder, core, out)

            self.assertFalse((app / "Contents/Resources/MiSansVF.ttf").exists())
            icns.assert_called_once_with(
                package.ROOT / "icons/icon-macos.png", app / "Contents/Resources/AppIcon.icns"
            )
            self.assertEqual(core_signed_sha, signed_sha)
            self.assertTrue(calls[0][:3] == ["codesign", "--verify", "--strict"])
            self.assertTrue(calls[1][:4] == ["codesign", "--force", "--sign", "-"] and calls[1][4].endswith("concord"))
            self.assertTrue(calls[2][:4] == ["codesign", "--force", "--sign", "-"] and calls[2][4].endswith("Clash Lite.app"))
            self.assertEqual(calls[3][:4], ["codesign", "--verify", "--deep", "--strict"])
            notice = (app / "Contents/Resources/Licenses/Concord-NOTICE.txt").read_text(encoding="utf-8")
            self.assertIn(f"Upstream SHA-256: {upstream_sha}", notice)
            self.assertIn(f"Bundled SHA-256: {signed_sha}", notice)

    def test_mac_bundle_leaves_already_signed_core_untouched(self):
        signed_bytes = b"macho-concord-already-signed"
        upstream_sha = hashlib.sha256(signed_bytes).hexdigest()
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            folder = tmp_path / "release"
            folder.mkdir()
            (folder / "clashlite").write_bytes(b"macho-app")
            core = folder / "concord"
            core.write_bytes(signed_bytes)
            for name, _ in package.GEO:
                (folder / name).write_bytes(b"geo")
            out = tmp_path / "bundle"
            out.mkdir()
            calls = []

            def fake_run(cmd, **kwargs):
                calls.append(cmd)
                return mock.Mock(returncode=0)

            with (
                mock.patch.object(package, "BINARY_SHA", upstream_sha),
                self.fixture_font(folder),
                mock.patch.object(package, "build_mac_icns"),
                mock.patch.object(package.subprocess, "run", side_effect=fake_run),
            ):
                app, core_signed_sha = package.mac_bundle(folder, core, out)

            self.assertIsNone(core_signed_sha)
            self.assertEqual(len(calls), 3)
            self.assertEqual(calls[0][:3], ["codesign", "--verify", "--strict"])
            self.assertTrue(calls[1][:4] == ["codesign", "--force", "--sign", "-"] and calls[1][4].endswith("Clash Lite.app"))
            self.assertEqual(calls[2][:4], ["codesign", "--verify", "--deep", "--strict"])
            notice = (app / "Contents/Resources/Licenses/Concord-NOTICE.txt").read_text(encoding="utf-8")
            self.assertIn(f"SHA-256: {upstream_sha}", notice)
            self.assertNotIn("Bundled SHA-256:", notice)

    def test_mac_bundle_signs_unsigned_agent_before_signing_app(self):
        signed_bytes = b"macho-concord-already-signed"
        upstream_sha = hashlib.sha256(signed_bytes).hexdigest()
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            folder = tmp_path / "release"
            folder.mkdir()
            (folder / "clashlite").write_bytes(b"macho-app")
            (folder / "clashlite-agent").write_bytes(b"macho-agent-unsigned")
            core = folder / "concord"
            core.write_bytes(signed_bytes)
            for name, _ in package.GEO:
                (folder / name).write_bytes(b"geo")
            out = tmp_path / "bundle"
            out.mkdir()
            calls = []

            def fake_run(cmd, **kwargs):
                calls.append(cmd)
                if cmd[:3] == ["codesign", "--verify", "--strict"]:
                    return mock.Mock(returncode=1 if cmd[3].endswith("clashlite-agent") else 0)
                return mock.Mock(returncode=0)

            with (
                mock.patch.object(package, "BINARY_SHA", upstream_sha),
                self.fixture_font(folder),
                mock.patch.object(package, "build_mac_icns"),
                mock.patch.object(package.subprocess, "run", side_effect=fake_run),
            ):
                package.mac_bundle(folder, core, out)

            self.assertEqual(calls[0][:3], ["codesign", "--verify", "--strict"])
            self.assertTrue(calls[0][3].endswith("concord"))
            self.assertEqual(calls[1][:3], ["codesign", "--verify", "--strict"])
            self.assertTrue(calls[1][3].endswith("clashlite-agent"))
            self.assertEqual(calls[2][:4], ["codesign", "--force", "--sign", "-"])
            self.assertTrue(calls[2][4].endswith("clashlite-agent"))
            self.assertEqual(calls[3][:4], ["codesign", "--force", "--sign", "-"])
            self.assertTrue(calls[3][4].endswith("Clash Lite.app"))
            self.assertEqual(calls[4][:4], ["codesign", "--verify", "--deep", "--strict"])

    def test_package_signs_unsigned_mac_core_before_cargo_build(self):
        unsigned_bytes = b"macho-concord-unsigned"
        signed_bytes = b"macho-concord-signed"
        upstream_sha = hashlib.sha256(unsigned_bytes).hexdigest()
        signed_sha = hashlib.sha256(signed_bytes).hexdigest()
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            target_dir = tmp_path / "target"
            release_dir = target_dir / "release"
            release_dir.mkdir(parents=True)
            core = release_dir / "concord"
            core.write_bytes(unsigned_bytes)
            recorded = {}

            def fake_run(cmd, **kwargs):
                if cmd[:2] == ["cargo", "build"]:
                    recorded["env_sha"] = kwargs["env"].get("CLASHLITE_CONCORD_SHA256")
                    recorded["core_before_build"] = core.read_bytes()
                    (release_dir / "clashlite").write_bytes(b"app")
                return mock.Mock(returncode=0)

            def fake_sign(path):
                Path(path).write_bytes(signed_bytes)
                return signed_sha

            def fake_bundle(folder, bundled_core, bundle_tmp, *, core_signed_sha=None):
                recorded["bundle_signed_sha"] = core_signed_sha
                app = Path(bundle_tmp) / "Clash Lite.app"
                app.mkdir(parents=True)
                return app, core_signed_sha

            with (
                mock.patch.object(package, "SYSTEM", "darwin"),
                mock.patch.object(package, "REQUESTED", ""),
                mock.patch.object(package, "TARGET", target_dir),
                mock.patch.object(package, "BINARY_SHA", upstream_sha),
                mock.patch.object(package, "prepare_misans"),
                mock.patch.object(package, "prepare", return_value=core),
                mock.patch.object(package, "sign_mac_core_if_needed", side_effect=fake_sign),
                mock.patch.object(package, "mac_bundle", side_effect=fake_bundle),
                mock.patch.object(package, "verify_mac_bundle") as verify_mock,
                mock.patch.object(package.subprocess, "run", side_effect=fake_run),
            ):
                result = package.package(output_dir=target_dir)

            self.assertEqual(result, (target_dir / "Clash Lite.app").resolve())
            self.assertTrue(result.is_dir())
            self.assertEqual(list(target_dir.glob("*.zip")), [])
            verify_mock.assert_called_once_with(result, check_codesign=True)
            self.assertEqual(recorded["core_before_build"], signed_bytes)
            self.assertEqual(recorded["env_sha"], signed_sha)
            self.assertEqual(recorded["bundle_signed_sha"], signed_sha)

    def test_verify_mac_bundle_accepts_documented_ad_hoc_core_and_rejects_tamper(self):
        upstream_bytes = b"macho-concord-unsigned"
        signed_bytes = b"macho-concord-signed"
        upstream_sha = hashlib.sha256(upstream_bytes).hexdigest()
        signed_sha = hashlib.sha256(signed_bytes).hexdigest()
        with tempfile.TemporaryDirectory() as tmp:
            app = Path(tmp) / "Clash Lite.app"
            (app / "Contents/MacOS").mkdir(parents=True)
            (app / "Contents/Resources/Licenses").mkdir(parents=True)
            (app / "Contents/Info.plist").write_bytes(b"plist")
            (app / "Contents/MacOS/clashlite").write_bytes(b"bin")
            (app / "Contents/MacOS/concord").write_bytes(signed_bytes)
            (app / "Contents/Resources/AppIcon.icns").write_bytes(b"icns")
            geo_map = []
            for geo_name, _ in package.GEO:
                payload = f"geo-{geo_name}".encode()
                (app / "Contents/Resources" / geo_name).write_bytes(payload)
                geo_map.append((geo_name, hashlib.sha256(payload).hexdigest()))
            for rel, dest_name in package.LICENSE_FILES:
                (app / "Contents/Resources/Licenses" / dest_name).write_bytes(
                    (package.ROOT / rel).read_bytes()
                )
            with mock.patch.object(package, "BINARY_SHA", upstream_sha):
                for name, text in package.notice_texts(bundled_core_sha=signed_sha).items():
                    (app / "Contents/Resources/Licenses" / name).write_text(text, encoding="utf-8")

            package.verify_mac_bundle(app, binary_sha=upstream_sha, geo=geo_map, check_codesign=False)

            (app / "Contents/Resources/AppIcon.icns").unlink()
            with self.assertRaisesRegex(ValueError, "AppIcon.icns"):
                package.verify_mac_bundle(app, binary_sha=upstream_sha, geo=geo_map, check_codesign=False)
            (app / "Contents/Resources/AppIcon.icns").write_bytes(b"icns")

            (app / "Contents/MacOS/concord").write_bytes(b"tampered")
            with self.assertRaisesRegex(ValueError, "Concord SHA-256 mismatch"):
                package.verify_mac_bundle(app, binary_sha=upstream_sha, geo=geo_map, check_codesign=False)

    def test_build_installers_macos_direct_from_app_bundle_without_zip(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp).resolve()
            app = tmp_path / "Clash Lite.app"
            (app / "Contents/MacOS").mkdir(parents=True)
            captured = {}

            def fake_dmg(stage, stem, out_dir, **kwargs):
                captured["stage"] = stage
                captured["stem"] = stem
                out = out_dir / f"{stem}.dmg"
                out.write_bytes(b"dmg")
                return out

            with mock.patch.dict(installer.BUILDERS, {("darwin", "dmg"): fake_dmg}):
                outputs = installer.build_installers(
                    app,
                    tmp_path,
                    system="darwin",
                    formats="dmg",
                    version="0.6.0-rc.4",
                    arch_name="arm64",
                )

            self.assertEqual(captured["stage"], tmp_path)
            self.assertEqual(captured["stem"], "ClashLite-0.6.0-rc.4-macos-arm64")
            self.assertEqual(outputs, [tmp_path / "ClashLite-0.6.0-rc.4-macos-arm64.dmg"])

    def test_detach_dmg_volume_normalizes_slice_and_retries_force(self):
        calls = []
        sleeps = []

        def fake_run(cmd, **kwargs):
            calls.append(cmd)
            if len(calls) < 7:
                return mock.Mock(returncode=16, stdout=b"", stderr=b"Resource busy")
            return mock.Mock(returncode=0, stdout=b"", stderr=b"")

        installer.detach_dmg_volume("/dev/disk2s1", sleep=sleeps.append, run_cmd=fake_run)
        self.assertEqual(calls[0], ["hdiutil", "detach", "/dev/disk2"])
        self.assertEqual(calls[5], ["hdiutil", "detach", "-force", "/dev/disk2"])
        self.assertEqual(calls[6], ["hdiutil", "detach", "-force", "/dev/disk2"])
        self.assertEqual(sleeps, [1, 2, 2, 3, 4, 2])

    def test_detach_dmg_volume_raises_after_exhausting_retries(self):
        calls = []

        def fake_run(cmd, **kwargs):
            calls.append(cmd)
            return mock.Mock(returncode=16, stdout=b"", stderr=b"Resource busy")

        with self.assertRaises(installer.subprocess.CalledProcessError) as ctx:
            installer.detach_dmg_volume("/dev/disk3s1", sleep=lambda _: None, run_cmd=fake_run)
        self.assertEqual(ctx.exception.returncode, 16)
        self.assertEqual(ctx.exception.cmd, ["hdiutil", "detach", "-force", "/dev/disk3"])
        self.assertEqual(len(calls), 10)


class InstallerBuilderTests(unittest.TestCase):
    def test_resolve_formats(self):
        self.assertEqual(
            installer.resolve_formats("linux", "all"),
            ["deb", "rpm", "AppImage", "tar.gz"],
        )
        self.assertEqual(installer.resolve_formats("darwin", "all"), ["dmg"])
        self.assertEqual(installer.resolve_formats("windows", "all"), ["exe"])
        self.assertEqual(installer.resolve_formats("linux", "deb, tar.gz"), ["deb", "tar.gz"])
        for fmt in ("AppImage", "appimage", "APPIMAGE"):
            self.assertEqual(installer.resolve_formats("linux", fmt), ["AppImage"])
        for fmt in ("appimage,AppImage", "deb,", ","):
            with self.assertRaises(ValueError):
                installer.resolve_formats("linux", fmt)
        with self.assertRaises(ValueError):
            installer.resolve_formats("linux", "dmg")

    def test_desktop_icon_sizes_and_transparency(self):
        icons = package.ROOT / "icons"
        for name, size in (("icon.png", 1024), ("icon-512.png", 512)):
            dim, alpha = _png_info((icons / name).read_bytes())
            self.assertEqual(dim, (size, size))
            self.assertEqual(alpha, 0)
        frames = _ico_frames((icons / "icon.ico").read_bytes())
        for size in (16, 20, 24, 32, 40, 48, 64, 128, 256):
            self.assertIn((size, size), frames)
            self.assertEqual(frames[(size, size)], 0)

    def test_macos_icon_carries_edge_to_edge_plate(self):
        # macOS 27 puts artwork with transparent corners on a default gray plate, so the macOS
        # source needs an opaque plate that reaches the canvas edge while icon.png stays bare.
        data = (package.ROOT / "icons/icon-macos.png").read_bytes()
        dim, alpha = _png_info(data)
        self.assertEqual(dim, (1024, 1024))
        self.assertEqual(alpha, 0)
        # The bare round mark only touches the top edge at a handful of pixels; the plate spans ~40 %.
        opaque = sum(1 for value in _png_first_row_alphas(data) if value == 255)
        self.assertGreater(opaque, dim[0] * 0.3)

    def test_linux_tree_and_control_and_rpm_spec(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            stage = tmp_path / "payload"
            stage.mkdir()
            (stage / "clashlite").write_bytes(b"\x7fELFapp")
            (stage / "concord").write_bytes(b"\x7fELFcore")
            for geo_name, _ in package.GEO:
                (stage / geo_name).write_bytes(b"geo")
            (stage / "LICENSE").write_text("license", encoding="utf-8")
            (stage / "NOTICE").write_text("notice", encoding="utf-8")

            root = installer.prepare_linux_tree(stage, tmp_path / "tree")
            self.assertTrue((root / "opt/clashlite/clashlite").is_file())
            self.assertTrue((root / "opt/clashlite/concord").is_file())
            self.assertTrue((root / "usr/bin/clashlite").is_file())
            # installer.prepare_linux_tree generates all hicolor sizes when
            # Pillow is installed and falls back to 512x512 otherwise.
            expected_sizes = (
                (16, 32, 48, 128, 256, 512)
                if (root / "usr/share/icons/hicolor/16x16/apps/clashlite.png").is_file()
                else (512,)
            )
            for sz in expected_sizes:
                dim, _ = _png_info(
                    (root / f"usr/share/icons/hicolor/{sz}x{sz}/apps/clashlite.png").read_bytes()
                )
                self.assertEqual(dim, (sz, sz))
            self.assertTrue((root / "usr/share/doc/clashlite/copyright").is_file())
            if os.name != "nt":
                self.assertEqual((root / "usr/bin/clashlite").stat().st_mode & 0o777, 0o755)
                self.assertEqual((root / "opt/clashlite/clashlite").stat().st_mode & 0o777, 0o755)
                self.assertEqual((root / "opt/clashlite/concord").stat().st_mode & 0o777, 0o755)

            desktop = (root / "usr/share/applications/clashlite.desktop").read_text(encoding="utf-8")
            self.assertIn("Exec=/usr/bin/clashlite", desktop)
            self.assertIn("Icon=clashlite", desktop)
            self.assertIn("Comment[zh_CN]=", desktop)

            metainfo = root / "usr/share/metainfo/io.github.clashlite.clashlite.appdata.xml"
            self.assertTrue(metainfo.is_file())
            component = ET.fromstring(metainfo.read_text(encoding="utf-8"))
            self.assertEqual(component.tag, "component")
            self.assertEqual(component.findtext("id"), "io.github.clashlite.clashlite.desktop")
            self.assertEqual(component.findtext("launchable"), "clashlite.desktop")
            developer = component.find("developer")
            self.assertIsNotNone(developer)
            self.assertEqual(developer.get("id"), "io.github.clashlite")
            rating = component.find("content_rating")
            self.assertIsNotNone(rating)
            self.assertEqual(rating.get("type"), "oars-1.1")
            # AppStream: only <p> may carry xml:lang inside <description>
            # (a localized <description> fails appstreamcli with
            # metainfo-localized-description-tag and blocks the AppImage).
            xml_lang = "{http://www.w3.org/XML/1998/namespace}lang"
            descriptions = component.findall("description")
            self.assertEqual(len(descriptions), 1)
            self.assertIsNone(descriptions[0].get(xml_lang))
            paragraphs = descriptions[0].findall("p")
            self.assertEqual(len(paragraphs), 2)
            self.assertIsNone(paragraphs[0].get(xml_lang))
            self.assertEqual(paragraphs[1].get(xml_lang), "zh_CN")

            control = installer.render_deb_control("0.2.5", "amd64", installer.directory_size_kib(root))
            self.assertIn("Package: clashlite", control)
            self.assertIn("libgtk-4-1", control)
            self.assertIn("Homepage:", control)
            self.assertIn("Installed-Size:", control)

            spec = installer.render_rpm_spec("0.2.5", "x86_64", root)
            self.assertIn("BuildArch:      x86_64", spec)
            self.assertIn("AutoReqProv:    no", spec)
            self.assertIn("%global __os_install_post %{nil}", spec)
            self.assertIn("%global __strip /bin/true", spec)
            self.assertIn("%global _binary_filedigest_algorithm 8", spec)
            self.assertNotIn("/opt/clashlite/concord", spec)
            self.assertIn("/usr/bin/clashlite", spec)
            self.assertIn("/usr/share/icons/hicolor/*/apps/clashlite.png", spec)
            self.assertIn("/usr/share/metainfo/io.github.clashlite.clashlite.appdata.xml", spec)

            concord_bytes = b"\x7fELFcore"
            (stage / "concord").write_bytes(concord_bytes)
            good_sha = hashlib.sha256(concord_bytes).hexdigest()
            with mock.patch.object(
                installer,
                "run",
                return_value=subprocess.CompletedProcess(
                    ["rpm"],
                    0,
                    stdout=f"/opt/clashlite/clashlite\tdeadbeef\n/opt/clashlite/concord\t{good_sha}\n",
                ),
            ):
                installer.verify_rpm_concord_digest(tmp_path / "out.rpm", stage)
            with mock.patch.object(
                installer,
                "run",
                return_value=subprocess.CompletedProcess(
                    ["rpm"],
                    0,
                    stdout="/opt/clashlite/concord\t" + ("0" * 64) + "\n",
                ),
            ):
                with self.assertRaisesRegex(ValueError, "RPM modified /opt/clashlite/concord"):
                    installer.verify_rpm_concord_digest(tmp_path / "out.rpm", stage)

    def test_pre_release_versions_fit_each_package_format(self):
        for version, package_version, file_version in [
            ("0.4.2", "0.4.2", "0.4.2.0"),
            ("0.5.0-alpha.1", "0.5.0~alpha.1", "0.5.0.0"),
            ("0.5.0-beta.2+build.7", "0.5.0~beta.2+build.7", "0.5.0.0"),
            ("0.6.0-rc.1", "0.6.0~rc.1", "0.6.0.0"),
        ]:
            with self.subTest(version):
                self.assertEqual(installer.package_version(version), package_version)
                self.assertEqual(installer.file_version(version), file_version)
        self.assertEqual(installer.file_version("2026-12-26 13:42 dev"), "0.0.0.0")
        self.assertEqual(installer.file_version("2026-12-26-1342-dev"), "0.0.0.0")
        now = time.struct_time((2026, 12, 26, 13, 42, 0, 5, 360, -1))
        self.assertEqual(
            package.artifact_version(env={}, official_version="0.6.0-rc.5", now=now),
            "2026-12-26 13:42 dev",
        )
        self.assertEqual(
            package.artifact_version(
                env={"CLASHLITE_OFFICIAL_RELEASE": "1"},
                official_version="0.6.0-rc.5",
                now=now,
            ),
            "0.6.0-rc.5",
        )
        self.assertEqual(
            package.artifact_stem(
                "windows",
                "arm64",
                env={},
                official_version="0.6.0-rc.5",
                now=now,
            ),
            "ClashLite-2026-12-26-1342-dev-windows-arm64",
        )
        self.assertEqual(
            package.artifact_stem(
                "windows",
                "arm64",
                env={"CLASHLITE_OFFICIAL_RELEASE": "1"},
                official_version="0.6.0-rc.5",
                now=now,
            ),
            "ClashLite-0.6.0-rc.5-windows-arm64",
        )
        control = installer.render_deb_control("0.5.0-alpha.1", "amd64", 1)
        self.assertIn("Version: 0.5.0~alpha.1\n", control)
        spec = installer.render_rpm_spec("0.5.0-alpha.1", "x86_64", Path("."))
        self.assertIn("Version:        0.5.0~alpha.1\n", spec)
        iss = (package.ROOT / "scripts/windows.iss").read_text(encoding="utf-8")
        numeric = re.findall(r"^VersionInfo(?!ProductText)\w*Version=(.*)$", iss, re.M)
        self.assertTrue(numeric)
        self.assertEqual(set(numeric), {"{#FileVersion}"})
        self.assertIn("VersionInfoProductTextVersion={#AppVersion}", iss)

    def test_linux_tarball_build_and_verify(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            stage = tmp_path / "payload"
            stage.mkdir()
            (stage / "clashlite").write_bytes(b"\x7fELFapp" * 100)
            (stage / "concord").write_bytes(b"\x7fELFcore" * 100)
            for geo_name, _ in package.GEO:
                (stage / geo_name).write_bytes(b"geo" * 100)
            (stage / "LICENSE").write_text("license", encoding="utf-8")
            (stage / "NOTICE").write_text("notice", encoding="utf-8")

            out_dir = tmp_path / "out"
            out_dir.mkdir()
            stem = "ClashLite-0.2.5-linux-x64"
            tar_path = installer.linux_tarball(stage, stem, out_dir, min_size=128)
            self.assertTrue(tar_path.is_file())
            with tarfile.open(tar_path, "r:gz") as tar:
                names = set(tar.getnames())
            self.assertIn(f"{stem}/clashlite", names)
            self.assertIn(f"{stem}/concord", names)
            self.assertIn(f"{stem}/install-desktop.sh", names)
            self.assertIn(f"{stem}/uninstall-desktop.sh", names)
            self.assertIn(f"{stem}/icon.png", names)
            self.assertIn(f"{stem}/data", names)

    def test_linux_appdir_is_not_tied_to_a_distro(self):
        with tempfile.TemporaryDirectory() as tmp:
            stage = Path(tmp) / "payload"
            stage.mkdir()
            (stage / "clashlite").write_bytes(b"app")
            (stage / "concord").write_bytes(b"core")
            (stage / "data").mkdir()
            appdir = installer.stage_linux_appdir(stage, Path(tmp) / "ClashLite.AppDir")
            self.assertFalse((appdir / "usr/bin/data").exists())
            desktop = (appdir / "clashlite.desktop").read_text(encoding="utf-8")
            self.assertNotIn("Ubuntu", desktop)
            self.assertIn("Exec=clashlite", desktop)
            self.assertTrue(os.access(appdir / "AppRun", os.X_OK))
            self.assertTrue((appdir / "usr/bin/concord").is_file())
            self.assertTrue((appdir / "clashlite.png").is_file())
            metainfo = appdir / "usr/share/metainfo/io.github.clashlite.clashlite.appdata.xml"
            self.assertTrue(metainfo.is_file())
            self.assertEqual(
                ET.fromstring(metainfo.read_text(encoding="utf-8")).findtext("id"),
                "io.github.clashlite.clashlite.desktop",
            )
            self.assertTrue(
                (appdir / "usr/share/applications/clashlite.desktop").is_file()
            )

    def test_macos_dmg_layout_and_distribution_xml(self):
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            stage = tmp_path / "stage"
            (stage / "Clash Lite.app/Contents/MacOS").mkdir(parents=True)
            (stage / "Clash Lite.app/Contents/MacOS/clashlite").write_bytes(b"bin")
            (stage / "LICENSE").write_text("license", encoding="utf-8")
            (stage / "NOTICE").write_text("notice", encoding="utf-8")

            dmg_root = installer.stage_macos_dmg_root(stage, tmp_path / "dmg")
            entries = sorted(p.name for p in dmg_root.iterdir())
            self.assertEqual(entries, [".background", "Applications", "Clash Lite.app"])
            self.assertTrue((dmg_root / "Applications").is_symlink())
            bg_files = list((dmg_root / ".background").iterdir())
            self.assertEqual(len(bg_files), 1)
            self.assertTrue(bg_files[0].name in ("background.tiff", "background.png"))

        # Symmetric rectangular layout: app on left, Applications on right, equal margins.
        self.assertLess(installer.MACOS_DMG_APP_POS[0], installer.MACOS_DMG_APPS_POS[0])
        self.assertEqual(
            installer.MACOS_DMG_APP_POS[0] + installer.MACOS_DMG_APPS_POS[0],
            installer.MACOS_DMG_WIDTH,
        )
        self.assertEqual(installer.MACOS_DMG_APP_POS[1], installer.MACOS_DMG_HEIGHT // 2)
        self.assertEqual(installer.MACOS_DMG_APPS_POS[1], installer.MACOS_DMG_HEIGHT // 2)

        script = installer.render_macos_dmg_applescript("Clash Lite", "background.tiff")
        self.assertIn('position of item "Clash Lite.app" of container window to {160, 180}', script)
        self.assertIn('position of item "Applications" of container window to {440, 180}', script)
        self.assertIn('file ".background:background.tiff"', script)

        xml = installer.render_macos_distribution_xml("0.2.5", "arm64", "clashlite-component.pkg")
        self.assertIn('hostArchitectures="arm64"', xml)
        self.assertIn("clashlite-component.pkg", xml)
        self.assertIn("Clash Lite 0.2.5", xml)

    def test_windows_iss_contains_expected_guards(self):
        iss = (package.ROOT / "scripts/windows.iss").read_text(encoding="utf-8")
        self.assertIn("AppId=app.clashlite.desktop", iss)
        self.assertIn("Local\\app.clashlite.desktop", iss)
        self.assertIn(r"Local\app.clashlite.desktop.gpui", iss)
        self.assertIn("PrepareToInstall", iss)
        same_dir = iss.index("CompareText(AddBackslash(ExpandFileName(OldDir)), AddBackslash(ExpandConstant('{app}')))")
        uninstall = iss.index("ExecAsOriginalUser(Uninstaller")
        self.assertIn("Result := '';\n    Exit;", iss[same_dir:uninstall])
        self.assertNotIn("[UninstallDelete]", iss)
        self.assertIn("InitializeSetup", iss)
        self.assertIn("InitializeUninstall", iss)
        self.assertIn("App Paths\\clashlite.exe", iss)
        self.assertIn("创建桌面快捷方式", iss)
        self.assertIn('Name: "en"; MessagesFile: "compiler:Default.isl"', iss)
        self.assertIn('Name: "zh"; MessagesFile: "ChineseSimplified.isl"', iss)
        self.assertIn("ShowLanguageDialog=no", iss)
        self.assertIn("{cm:LaunchAfterInstall}", iss)
        self.assertIn("{cm:CreateDesktopShortcut}", iss)
        # Every custom message must exist in both languages, and no
        # user-facing string may stay hardcoded outside [CustomMessages].
        keys = {}
        for lang, key in re.findall(r"^(en|zh)\.(\w+)=", iss, re.M):
            keys.setdefault(lang, set()).add(key)
        self.assertEqual(keys.get("en"), keys.get("zh"))
        self.assertTrue(keys.get("en"))
        code_and_run = iss.split("[Code]", 1)[1] + iss.split("[Run]", 1)[1].split("[Code]", 1)[0]
        self.assertFalse(re.search(r"[\u4e00-\u9fff]", code_and_run))
        isl = (package.ROOT / "scripts/ChineseSimplified.isl").read_text(encoding="utf-8")
        self.assertIn("LanguageID=$0804", isl)
        self.assertIn("LanguageName=简体中文", isl)
        self.assertIn("VersionInfoVersion={#FileVersion}", iss)
        self.assertIn("recursesubdirs createallsubdirs", iss)


class SelectivePackageTests(unittest.TestCase):
    def test_every_desktop_artifact_is_individually_selectable(self):
        self.assertEqual(len(release_matrix.matrix()["include"]), 6)
        defaults = release_matrix.matrix(arch="default")["include"]
        self.assertEqual([(job["name"], job["fetch_depth"]) for job in defaults],
                         [("windows-x64", 1), ("macos-arm64", 1), ("linux-x64", 0)])
        suffixes = []
        for target in release_matrix.TARGETS:
            platform, arch = target["platform"], target["arch"]
            jobs = release_matrix.matrix(platform, arch)["include"]
            self.assertEqual(len(jobs), 1)
            self.assertEqual(jobs[0]["formats"], list(release_matrix.FORMATS[platform]))
            for fmt in release_matrix.FORMATS[platform]:
                with self.subTest(platform=platform, arch=arch, fmt=fmt):
                    job, = release_matrix.matrix(platform, arch, fmt)["include"]
                    self.assertEqual(job["formats"], [fmt])
                    for name in ("name", "runner", "rust"):
                        self.assertEqual(job[name], target[name])
                    suffixes.append(release_matrix.suffix(job, fmt))
        self.assertEqual(suffixes, release_matrix.desktop_suffixes())
        self.assertEqual(len(release_matrix.matrix("linux", "all", "tar.gz")["include"]), 2)
        self.assertEqual(len(release_matrix.matrix("all", "arm64")["include"]), 3)

    def test_rejects_unknown_arch_or_cross_platform_format(self):
        for choice in [("windows", "arm64", "dmg"), ("linux", "x86", "rpm"), ("all", "all", "zip"),
                       ("", "x64", "zip"), ("macos", "x64", ""), ("android", "arm64", "apk"),
                       ("linux", "x64", "zip,deb"), ("windows", "x64", "../exe")]:
            with self.subTest(choice=choice), self.assertRaises(ValueError):
                release_matrix.matrix(*choice)
        with mock.patch.object(package, "package") as builder, self.assertRaises(ValueError):
            desktop_ci.build("windows", "all", "zip", Path("unused"))
        builder.assert_not_called()

    def test_real_zip_and_tarball_omit_unrequested_outputs(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            payload = root / "input.zip"
            make_synthetic_linux_zip(payload)
            with zipfile.ZipFile(payload, "a") as z:
                z.writestr("fixture", os.urandom(1024 * 1024))
            for fmt in ("zip", "tar.gz"):
                job, = release_matrix.matrix("linux", "x64", fmt)["include"]
                folder = root / fmt
                folder.mkdir()
                with self.subTest(fmt=fmt), mock.patch.dict(installer.BUILDERS, {
                    key: mock.Mock(side_effect=AssertionError(key)) for key in installer.BUILDERS
                    if key != ("linux", "tar.gz")
                }):
                    files = desktop_ci.stage(job, payload, folder, "ClashLite-dev-linux-x64", "0.1.0-dev.1")
                    self.assertEqual(list(folder.iterdir()), files)
                    self.assertEqual([f.name for f in files], [f"ClashLite-dev-linux-x64.{fmt}"])
                    if fmt == "zip":
                        self.assertEqual(package.sha256_file(files[0]), package.sha256_file(payload))
                    else:
                        installer.verify_tarball(files[0], "ClashLite-dev-linux-x64")

    def test_rejects_missing_stale_or_invalid_output(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            payload = folder / "payload.zip"
            payload.write_bytes(b"not an archive")
            job, = release_matrix.matrix("windows", "x64", "exe")["include"]
            with mock.patch.object(installer, "build_installers"), self.assertRaises(ValueError):
                desktop_ci.stage(job, payload, folder, "sample", "1.0.0")
            job, = release_matrix.matrix("windows", "x64", "zip")["include"]
            with self.assertRaisesRegex(ValueError, "Unexpected output"):
                desktop_ci.stage(job, payload, folder, "sample", "1.0.0")
            out = folder / "fresh"
            out.mkdir()
            with self.assertRaisesRegex(ValueError, "too small"):
                desktop_ci.stage(job, payload, out, "sample", "1.0.0")


class ReleaseMatrixTests(unittest.TestCase):
    def test_android_jobs_signer_and_release_use_identical_abis_and_filenames(self):
        import android_ci
        import android_release
        import update_manifest

        self.assertEqual(len(android_ci.targets("all")), 3)  # Dev/Debug still allow explicit test targets.
        jobs = android_ci.targets("arm64-v8a")
        self.assertEqual(tuple(j["abi"] for j in jobs), release_matrix.ANDROID_ABIS)
        for version in ("0.6.3", "0.7.0-alpha.2"):
            expected = [name for name in release_matrix.filenames(version) if name.endswith(".apk")]
            self.assertEqual(expected, [android_release.filename(version, j["abi"]) for j in jobs])
            for name, job in zip(expected, jobs):
                url = update_manifest.android_url("v" + version, job["abi"])
                self.assertEqual(url.rsplit("/", 1)[-1], name)

    def test_every_concord_binary_has_one_release_target(self):
        assets = [
            line.split()[0]
            for line in (package.ROOT / "scripts/concord.lock").read_text(encoding="utf-8").splitlines()[1:]
        ]
        built = []
        for target in release_matrix.TARGETS:
            exe = ".exe" if target["platform"] == "windows" else ""
            version = (package.ROOT / "scripts/concord.lock").read_text(encoding="utf-8").splitlines()[0]
            built.append(f"concord-{version.replace('+', '.')}-{target['rust']}{exe}")
        self.assertEqual(sorted(built), sorted(assets))
        self.assertEqual(len(release_matrix.desktop_suffixes()), 16)
        self.assertEqual(len(release_matrix.expected_suffixes()), 17)
        self.assertFalse(any(s.startswith("macos-") and not s.endswith(".dmg") for s in release_matrix.expected_suffixes()))
        table = release_matrix.download_table("https://example/ClashLite-1.0.0")
        self.assertIn("linux-x64.AppImage", table)
        self.assertIn("linux-arm64.AppImage", table)
        self.assertEqual(sum(target["title"] in table for target in release_matrix.TARGETS), 6)
        self.assertIn("windows-arm64-setup.exe", table)
        self.assertIn("macos-x64.dmg", table)
        self.assertIn("macos-arm64.dmg", table)
        self.assertIn("linux-arm64.deb", table)
        self.assertEqual(table.count(".apk)"), 1)
        for abi in release_matrix.ANDROID_ABIS:
            self.assertEqual(table.count(f"android-{abi}.apk"), 1)


class ReleaseVerificationTests(unittest.TestCase):
    def _populate_release_dir(self, directory, version):
        for suffix in verify_release.EXPECTED_SUFFIXES:
            path = directory / f"ClashLite-{version}-{suffix}"
            if suffix.endswith(".zip"):
                with zipfile.ZipFile(path, "w") as z:
                    z.writestr("dummy.txt", b"hello" * 64)
            elif suffix.endswith(".apk"):
                abi = suffix[len("android-"):-4]
                with zipfile.ZipFile(path, "w") as z:
                    z.writestr("AndroidManifest.xml", b"manifest")
                    z.writestr("classes.dex", b"dex")
                    z.writestr(f"lib/{abi}/libconcord_mobile.so", b"core")
            elif suffix.endswith(".exe"):
                path.write_bytes(b"MZ" + b"\x00" * 512)
            elif suffix.endswith(".pkg"):
                path.write_bytes(b"xar!" + b"\x00" * 512)
            elif suffix.endswith(".deb"):
                path.write_bytes(b"!<arch>\n" + b"\x00" * 512)
            elif suffix.endswith(".rpm"):
                path.write_bytes(b"\xed\xab\xee\xdb" + b"\x00" * 512)
            elif suffix.endswith(".tar.gz"):
                path.write_bytes(b"\x1f\x8b" + b"\x00" * 512)
            elif suffix.endswith(".AppImage"):
                path.write_bytes(b"\x7fELF" + b"\x00" * 512)
            else:
                path.write_bytes(b"DMG-DATA" * 64)

    def test_verify_release_and_checksums(self):
        version = "9.9.9"
        tag = f"v{version}"
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            root = tmp_path / "repo"
            notes = root / "ChangeLog.md"
            root.mkdir()
            (root / "Cargo.toml").write_text(
                '[package]\nname = "clashlite"\nversion.workspace = true\n\n'
                f'[workspace.package]\nversion = "{version}"\n',
                encoding="utf-8",
            )
            notes.write_text(f"# 更新日志\n\n## Unreleased\n\n## {tag} - 2026-01-01\n\n1. **A**：说明\n", encoding="utf-8")
            artifacts = tmp_path / "artifacts"
            artifacts.mkdir()
            self._populate_release_dir(artifacts, version)
            sums = artifacts / "SHA256SUMS.txt"
            files = verify_release.verify_release(
                artifacts,
                tag,
                root=root,
                check_version=True,
                check_release_notes=True,
                write_sums=sums,
                min_size=64,
            )
            self.assertEqual(len(files), len(verify_release.EXPECTED_SUFFIXES))
            self.assertEqual(len(sums.read_text(encoding="utf-8").splitlines()), len(files))

    def test_job_directories_cannot_overwrite_each_other(self):
        version = "1.2.3"
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            jobs = root / "jobs"
            jobs.mkdir()
            for target in release_matrix.TARGETS:
                folder = jobs / f"ClashLite-{target['platform']}-{target['arch']}"
                folder.mkdir()
                for fmt in release_matrix.FORMATS[target["platform"]]:
                    (folder / f"ClashLite-{version}-{release_matrix.suffix(target, fmt)}").write_bytes(b"x")
            mobile = jobs / "ClashLite-android"
            with self.assertRaises(ValueError):
                verify_release.collect_artifacts(jobs, root / "out", version)
            mobile.mkdir()
            for abi in release_matrix.ANDROID_ABIS:
                (mobile / f"ClashLite-{version}-android-{abi}.apk").write_bytes(b"a")
            verify_release.collect_artifacts(jobs, root / "out", version)
            self.assertCountEqual([p.name for p in (root / "out").iterdir()], release_matrix.filenames(version))
            (mobile / next((jobs / "ClashLite-windows-x64").iterdir()).name).write_bytes(b"changed")
            with self.assertRaises(ValueError):
                verify_release.collect_artifacts(jobs, root / "out2", version)
            self.assertFalse((root / "out2").exists())

    def test_release_rejects_missing_wrong_and_extra_apks(self):
        version = "1.2.3"
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            self._populate_release_dir(folder, version)
            apk = folder / f"ClashLite-{version}-android-arm64-v8a.apk"
            data = apk.read_bytes()
            apk.unlink()
            with self.assertRaises(FileNotFoundError):
                verify_release.verify_release(folder, "v" + version, check_version=False, min_size=64)
            with zipfile.ZipFile(apk, "w") as z:
                z.writestr("AndroidManifest.xml", b"manifest")
                z.writestr("classes.dex", b"dex")
                z.writestr("lib/x86_64/libconcord_mobile.so", b"core")
            with self.assertRaisesRegex(ValueError, "ABI"):
                verify_release.verify_release(folder, "v" + version, check_version=False, min_size=64)
            apk.write_bytes(data)
            (folder / "extra.apk").write_bytes(data)
            with self.assertRaisesRegex(ValueError, "Unexpected"):
                verify_release.verify_release(folder, "v" + version, check_version=False, min_size=64)

    def test_checksum_set_rejects_tampering_duplicates_and_paths(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            apk = folder / "ClashLite-sample.apk"
            apk.write_bytes(b"sample")
            digest = verify_release.sha256_file(apk)
            sums = folder / "SHA256SUMS.txt"
            line = f"{digest}  {apk.name}\n"
            for content in ["", line * 2, "0" * 64 + "  " + apk.name, f"{digest}  ../{apk.name}",
                            f"{digest}  C:\\{apk.name}", f"{digest}  ./{apk.name}", f"{digest}  sub/{apk.name}"]:
                sums.write_text(content, encoding="utf8")
                with self.subTest(content=content), self.assertRaises(ValueError):
                    verify_release.verify_checksums_file(sums, folder, expected=[apk.name])
            sums.write_text(line, encoding="utf8")
            with self.assertRaises(ValueError):
                verify_release.verify_checksums_file(sums, folder, expected=[apk.name, "ClashLite-other.apk"])

    def test_verify_release_rejects_version_mismatch(self):
        with tempfile.TemporaryDirectory() as tmp:
            with self.assertRaisesRegex(ValueError, "does not match Cargo.toml"):
                verify_release.verify_release(Path(tmp), "v99.99.99", check_version=True, min_size=64)

    def test_misans_subset_charset_covers_core_and_gb2312_l1(self):
        charset = misans_subset.collect_charset()
        for ch in ("A", "z", "0", "•", "…", "代理", "規則", "香港", "臺灣", "日本", "東京", "あ", "カ"):
            for c in ch:
                self.assertIn(c, charset, f"missing expected char {c!r}")
        for rare in ("齉", "龥"):
            self.assertNotIn(rare, charset, f"unexpected rare char {rare!r}")

    def test_verify_release_rejects_bad_magic(self):
        version = verify_release.check_workspace_versions()
        self.assertEqual(package.APP_VERSION, version)
        with tempfile.TemporaryDirectory() as tmp:
            tmp_path = Path(tmp)
            self._populate_release_dir(tmp_path, version)
            (tmp_path / f"ClashLite-{version}-linux-x64.rpm").write_bytes(b"NOTRPM" * 64)
            with self.assertRaisesRegex(ValueError, "Invalid file header"):
                verify_release.verify_release(tmp_path, f"v{version}", min_size=64)


if __name__ == "__main__":
    unittest.main()
