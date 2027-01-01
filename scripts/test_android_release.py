"""Offline release tests. No credentials, network, Android SDK or device needed."""
import base64
import json
import os
from pathlib import Path
from types import SimpleNamespace
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch
import zipfile

SCRIPTS = Path(__file__).resolve().parent
if str(SCRIPTS) not in sys.path:
    sys.path.insert(0, str(SCRIPTS))

import android_release as release

ABI = "arm64-v8a"
VERSION = "1.0.0"
SOURCE = "b" * 40


def history(tag, *, preview=False, draft=False, date="2027-01-01"):
    name = release.filename(tag[1:], ABI)
    return dict(tag_name=tag, draft=draft, prerelease=preview, published_at=date,
                assets=[dict(name=name, size=4)])


class AndroidReleaseTests(unittest.TestCase):
    def test_stable_and_preview_baselines_skip_drafts_and_desktop_only(self):
        stable = history("v0.6.2")
        preview = history("v0.6.3-beta.1", preview=True)
        choices = release.baselines([history("v1.0.0", draft=True), dict(stable, assets=[]),
                                     history("v0.6.1", date="2026-01-01"), stable, preview])
        self.assertEqual({tag for tag, _ in choices}, {"v0.6.2", "v0.6.3-beta.1"})
        for data in [[], [preview], [dict(stable, assets=[{"name": "debug.apk"}])],
                     [dict(stable, assets=stable["assets"] * 2)]]:
            with self.assertRaises(ValueError):
                release.baselines(data)

    def test_code_must_advance_past_signed_baselines(self):
        releases = [[history("v0.6.2"), history("v0.6.3-beta.1", preview=True)]]

        def download(command, check):
            self.assertTrue(check)
            self.assertEqual(command[:3], ["gh", "release", "download"])
            (Path(command[-1]) / command[-3]).write_bytes(b"data")

        with patch.object(subprocess, "check_output", return_value=json.dumps(releases)), \
                patch.object(subprocess, "run", side_effect=download), \
                patch.object(release, "check_signer") as signer, \
                patch.object(release, "identity", side_effect=[8, 12, 8, release.MAX_CODE]):
            self.assertEqual(release.next_code(), 13)
            self.assertEqual(signer.call_count, 2)
            with self.assertRaisesRegex(ValueError, "exhausted"):
                release.next_code()
            signer.side_effect = ValueError("untrusted")
            with self.assertRaisesRegex(ValueError, "untrusted"):
                release.next_code()
        for n in [7, 8, release.MAX_CODE + 1]:
            with self.assertRaises(ValueError):
                release.metadata(VERSION, n, SOURCE, ABI)

    def test_single_legacy_signer_with_old_and_new_build_tools(self):
        prefix = "Number of signers: 1\n"
        lines = [f"{label} certificate SHA-256 digest: {release.CERT}\n"
                 for label in ("Signer #1", "V3.0 Signer:")]
        with patch.object(release, "tool", return_value="apksigner"), patch.object(subprocess, "check_output") as run:
            for line in lines:
                run.return_value = prefix + line
                release.check_signer("sample.apk")
            for bad in ["", prefix, prefix + "".join(lines), lines[0], prefix.replace("1", "2") + lines[1],
                        prefix + lines[0].replace(release.CERT, "1" * 64)]:
                run.return_value = bad
                with self.assertRaises(ValueError):
                    release.check_signer("sample.apk")
            run.side_effect = subprocess.CalledProcessError(1, "apksigner")
            with self.assertRaises(subprocess.CalledProcessError):
                release.check_signer("sample.apk")

    def test_identity_requires_production_id_version_minimum_and_abi(self):
        manifest = "\n".join([
            "package: name='app.clashlite' versionCode='9' versionName='1.0.0'",
            "sdkVersion:'28'", "targetSdkVersion:'36'", "native-code: 'arm64-v8a'",
            "launchable-activity: name='app.clashlite.MainActivity'",
            "uses-permission: name='android.permission.REQUEST_INSTALL_PACKAGES'",
        ])
        with patch.object(release, "tool", return_value="aapt"), patch.object(subprocess, "check_output") as run:
            run.return_value = manifest
            self.assertEqual(release.identity("old.apk", VERSION, ABI), 9)
            for invalid in (manifest.replace("app.clashlite", "app.clashlite.android"),
                            manifest.replace("'9'", "'8'"), manifest.replace(VERSION, "1.0.1"),
                            manifest.replace("'28'", "'29'"), manifest.replace(ABI, "x86_64"),
                            manifest + "\napplication-debuggable", ""):
                run.return_value = invalid
                with self.assertRaises((ValueError, SystemExit)):
                    release.identity("wrong.apk", VERSION, ABI, 9)

    def test_fingerprint_rejects_unexpected_or_cross_abi_runtime(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(release.compose, "check_profiles"), \
                patch.object(release.compose, "check_payload"):
            path = Path(tmp) / "sample.apk"
            with zipfile.ZipFile(path, "w") as z:
                for name in release.compose.RUNTIME:
                    z.writestr(f"lib/{ABI}/{name}", b"data")
                z.writestr(f"lib/{ABI}/libandroidx.graphics.path.so", b"graphics")
            core, payload = release.fingerprint(path, ABI)
            self.assertEqual(len(core), 64)
            with zipfile.ZipFile(path, "a") as z:
                z.writestr("classes2.dex", b"changed")
            self.assertNotEqual(release.fingerprint(path, ABI)[1], payload)
            with zipfile.ZipFile(path, "a") as z:
                z.writestr("lib/x86_64/libextra.so", b"bad")
            with self.assertRaisesRegex(ValueError, "ABI"):
                release.fingerprint(path, ABI)

    def test_signing_requires_complete_records_for_exact_source(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(release, "identity"), \
                patch.object(release, "fingerprint", return_value=("core", "payload")):
            root = Path(tmp)
            with self.assertRaises(ValueError):
                release.signing_inputs(root, VERSION, 9, SOURCE)
            for abi in release.ANDROID_ABIS:
                d = root / f"unsigned-android-{abi}"
                d.mkdir()
                info = release.metadata(VERSION, 9, SOURCE, abi)
                path = d / ("unsigned-" + info["name"])
                path.write_bytes(b"fixture")
                info.update(core="core", payload="payload", sha256=release.android.sha256_file(path))
                (d / "candidate.json").write_text(json.dumps(info), encoding="utf8")
            self.assertEqual(len(release.signing_inputs(root, VERSION, 9, SOURCE)), 1)
            extra = root / "unsigned-android-x86_64"
            extra.mkdir()
            with self.assertRaisesRegex(ValueError, "unexpected unsigned"):
                release.signing_inputs(root, VERSION, 9, SOURCE)
            extra.rmdir()
            for fields in ((VERSION, 10, SOURCE), (VERSION, 9, "a" * 40)):
                with self.assertRaises(ValueError):
                    release.signing_inputs(root, *fields)
            path.write_bytes(b"modified")
            with self.assertRaises(ValueError):
                release.signing_inputs(root, VERSION, 9, SOURCE)

    def test_only_arm64_can_be_published(self):
        self.assertEqual(release.ANDROID_ABIS, (ABI,))
        for abi in ("x86_64", "armeabi-v7a", "all"):
            with self.assertRaises(ValueError):
                release.metadata(VERSION, 9, SOURCE, abi)
        with patch.object(os, "environ", {}), patch.object(release, "signing_inputs") as inputs:
            with self.assertRaisesRegex(ValueError, "secrets are missing"):
                release.sign(None, None, VERSION, 9, SOURCE)
            inputs.assert_not_called()

    def test_partial_signing_never_exposes_output_or_sidecars(self):
        secrets = dict(zip(release.SECRETS, [base64.b64encode(b"fake").decode(), "example", "alias"]))
        inputs = [("source.apk", dict(release.metadata(VERSION, 9, SOURCE, abi), core="c", payload="p"))
                  for abi in release.ANDROID_ABIS]
        with tempfile.TemporaryDirectory() as tmp, patch.object(release, "tool", return_value="apksigner"), \
                patch.object(release, "signing_inputs", return_value=inputs):
            root = Path(tmp)
            out = root / "signed"

            def sign(command, **kwargs):
                self.assertFalse(out.exists())
                path = Path(command[command.index("--out") + 1])
                path.write_bytes(b"signed")
                return SimpleNamespace(returncode=0)

            with patch.object(os, "environ", secrets.copy()), patch.object(subprocess, "run", side_effect=sign), \
                    patch.object(release, "verify_file", return_value=("c", "changed")):
                with self.assertRaisesRegex(ValueError, "contents changed"):
                    release.sign(root, out, VERSION, 9, SOURCE)
            self.assertEqual(list(root.iterdir()), [])

            def with_sidecar(command, **kwargs):
                result = sign(command)
                path = Path(command[command.index("--out") + 1])
                path.with_suffix(".idsig").touch()
                return result

            with patch.object(os, "environ", secrets.copy()), patch.object(subprocess, "run", side_effect=with_sidecar), \
                    patch.object(release, "verify_file", return_value=("c", "p")):
                with self.assertRaisesRegex(ValueError, "Unexpected signing output"):
                    release.sign(root, out, VERSION, 9, SOURCE)
            self.assertEqual(list(root.iterdir()), [])
            with patch.object(os, "environ", secrets.copy()), patch.object(subprocess, "run", side_effect=sign), \
                    patch.object(release, "verify_file", return_value=("c", "p")):
                release.sign(root, out, VERSION, 9, SOURCE)
            self.assertEqual({p.name for p in out.iterdir()}, {info["name"] for _, info in inputs})
            self.assertEqual(list(root.iterdir()), [out])

    def test_signer_keeps_secrets_out_of_arguments_and_removes_failed_key(self):
        data = [base64.b64encode(b"fake").decode(), "test-pass", "alias"]
        sample = release.metadata(VERSION, 9, SOURCE, ABI)
        seen = []

        def fail(command, env, capture_output):
            self.assertTrue(capture_output)
            # JAR signing adds META-INF entries and invalidates the measured payload.
            for scheme, enabled in (("v1", "false"), ("v2", "true"), ("v3", "true"), ("v4", "false")):
                flag = f"--{scheme}-signing-enabled"
                self.assertIn(flag, command)
                self.assertEqual(command[command.index(flag) + 1], enabled)
            self.assertNotIn(data[1], command)
            self.assertEqual(env["CLASHLITE_SIGN_PASS"], data[1])
            self.assertTrue(set(release.SECRETS).isdisjoint(env))
            key = Path(command[command.index("--ks") + 1])
            seen.append(key)
            self.assertEqual(key.read_bytes(), b"fake")
            return SimpleNamespace(returncode=1)

        with tempfile.TemporaryDirectory() as tmp, patch.object(os, "environ", dict(zip(release.SECRETS, data))), \
                patch.object(release, "tool", return_value="apksigner"), \
                patch.object(release, "signing_inputs", return_value=[("fake.apk", sample)]), \
                patch.object(subprocess, "run", side_effect=fail):
            with self.assertRaisesRegex(ValueError, "signing failed"):
                release.sign(Path(tmp), Path(tmp) / "out", VERSION, 9, SOURCE)
            self.assertFalse(seen[0].exists())
            self.assertFalse((Path(tmp) / "out").exists())
            with self.assertRaisesRegex(ValueError, "missing"):
                release.sign(Path(tmp), Path(tmp) / "out", VERSION, 9, SOURCE)


if __name__ == "__main__":
    unittest.main()
