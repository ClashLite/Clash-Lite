import importlib.util
import json
import re
import sys
from unittest import mock
import tempfile
import unittest
import zipfile
from pathlib import Path

SCRIPTS_DIR = Path(__file__).resolve().parent
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))

import android
import android_compose


class AndroidHelperTests(unittest.TestCase):
    def test_compose_load_segments_require_16k_even_for_a_single_library(self):
        segment = "  LOAD   0x00 0x00 0x00 0x120 0x240 R E 0x4000"
        android_compose.check_alignment(segment, "sample")
        for invalid in ("", "  Type Offset Align", segment + "\n" + segment.replace("4000", "1000")):
            with self.assertRaisesRegex(SystemExit, "16 KiB"):
                android_compose.check_alignment(invalid, "sample")

    def test_compose_packaging_preserves_verified_runtime_bytes(self):
        with tempfile.TemporaryDirectory() as tmp:
            base = Path(tmp)
            runtime = base / android_compose.ABI
            runtime.mkdir()
            apk = base / "dev.apk"
            contents = {name: name.encode() for name in android_compose.RUNTIME}
            for name, data in contents.items():
                (runtime / name).write_bytes(data)

            def pack(assets):
                with zipfile.ZipFile(apk, "w") as bundle:
                    for name, data in assets.items():
                        bundle.writestr(f"lib/{android_compose.ABI}/{name}", data)

            pack(contents)
            android_compose.verify_packaged(base, apk)
            for bad in ({}, dict(contents, **{"libconcord.so": b"stripped"}),
                        dict(contents, **{"libnsh.so": b"unexpected"})):
                pack(bad)
                with self.assertRaises(SystemExit):
                    android_compose.verify_packaged(base, apk)

    def test_dev_and_upgrade_identity_are_isolated(self):
        cfg = json.loads((android.ROOT / "nsh.json").read_text(encoding="utf-8"))
        before = json.dumps(cfg)
        android.configure_identity(cfg, None)
        self.assertEqual(json.dumps(cfg), before)
        for code in (0, 7, 2_100_000_001):
            with self.assertRaises(SystemExit):
                android.configure_identity(cfg, code)
        android.configure_identity(cfg, 8)
        self.assertEqual((cfg["id"], cfg["build"]), ("app.clashlite", 8))
        manifest = "".join(cfg["android"]["application"])
        self.assertIn("app.clashlite.android.ClashLiteVpnService", manifest)
        picker = next(item for item in cfg["android"]["application"] if "NodePickerActivity" in item)
        self.assertIn('android:exported="false"', picker)
        self.assertIn('android:excludeFromRecents="true"', picker)
        self.assertIn("app.clashlite.permission.AUTOMATION", manifest)
        provider = next(item for item in cfg["android"]["application"] if "UpdateProvider" in item)
        self.assertIn('android:authorities="app.clashlite.updates"', provider)
        self.assertIn('android:exported="false"', provider)
        self.assertIn('android:grantUriPermissions="true"', provider)
        self.assertNotIn("app.clashlite.android.permission.AUTOMATION", manifest)
        with self.assertRaises(SystemExit):
            android.configure_identity(cfg, None)

    def test_launcher_is_single_task_and_uses_its_own_scheme(self):
        xml = """E: activity (line=7)
            A: android:name(0x01010003)="com.longbridge.nsh.AppActivity"
            A: android:launchMode(0x0101001d)=0x2
            E: intent-filter
              E: data
                A: android:scheme(0x01010027)="app.clashlite.android"
        """
        android.check_launcher(xml, android.DEV_PACKAGE)
        android.check_launcher(xml.replace("=0x2", "=2"), android.DEV_PACKAGE)
        for bad in (xml.replace("=0x2", "=0x0"), xml + xml, xml.replace(android.DEV_PACKAGE, android.UPGRADE_PACKAGE)):
            with self.assertRaises(SystemExit):
                android.check_launcher(bad, android.DEV_PACKAGE)

    def test_workflow_abis_match_every_command(self):
        workflow = (SCRIPTS_DIR.parent / ".github/workflows/android.yml").read_text(encoding="utf-8")
        matrix = json.loads(re.search(r"abis=(\[.*?\])", workflow).group(1))
        self.assertCountEqual(matrix, android.ABI_TARGETS)
        for abi in matrix:
            target, _ = android.ABI_TARGETS[abi]
            self.assertIn(f'{abi}) echo "rust_target={target}"', workflow)
            for command in ("prepare", "build-concord", "build", "inspect"):
                with self.subTest(abi=abi, command=command):
                    args = [command, "--abi", abi]
                    if command == "build-concord":
                        args.extend(["--source", "."])
                    with mock.patch.object(android, "cmd_" + command.replace("-", "_")) as run:
                        android.main(args)
                        self.assertEqual(run.call_args.args[0].abi, abi)

    def test_apk_selection_rejects_stale_or_ambiguous_outputs(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            old = root / "z-old.apk"
            old.touch()
            previous = {old: old.stat().st_mtime_ns}
            with self.assertRaises(SystemExit):
                android.single_apk(root, previous)
            new = root / "a-new.apk"
            new.touch()
            self.assertEqual(android.single_apk(root, previous), new)
            with self.assertRaises(SystemExit):
                android.single_apk(root)

    def test_upgrade_changes_only_permission_names_in_aar(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            fake = root / "test.so"
            fake.write_bytes(b"ELF")
            dev, upgrade = root / "dev.aar", root / "candidate.aar"
            android.package_concord_aar(fake, "arm64-v8a", dev, fake, fake, fake)
            with zipfile.ZipFile(dev) as zf:
                self.assertIn("res/drawable/ic_qs_tile.xml", zf.namelist())
                self.assertIn(b"int drawable ic_qs_tile ", zf.read("R.txt"))
            original = dev.read_bytes()
            android.upgrade_aar(dev, upgrade)
            self.assertEqual(dev.read_bytes(), original)
            with zipfile.ZipFile(upgrade) as zf:
                self.assertEqual(zf.read("AndroidManifest.xml").count(b"app.clashlite.permission.AUTOMATION"), 2)
                self.assertEqual(zf.read("jni/arm64-v8a/libconcord_mobile.so"), b"ELF")
            with self.assertRaises(SystemExit):
                android.upgrade_aar(upgrade, root / "bad.aar")

    def test_validate_android_concord_elf_accepts_bionic_and_rejects_musl(self):
        bionic_out = (
            "ELF Header:\n"
            "  Machine:                           AArch64\n"
            "Dynamic section:\n"
            "  0x0000000000000001 (NEEDED)       Shared library: [libdl.so]\n"
            "  0x0000000000000001 (NEEDED)       Shared library: [libc.so]\n"
        )
        android.validate_android_concord_elf(bionic_out, "arm64-v8a")

        musl_out = (
            "ELF Header:\n"
            "  Machine:                           AArch64\n"
            "Dynamic section:\n"
            "  0x0000000000000001 (NEEDED)       Shared library: [libstdc++.so.6]\n"
            "  0x0000000000000001 (NEEDED)       Shared library: [libgcc_s.so.1]\n"
            "  0x0000000000000001 (NEEDED)       Shared library: [libc.so]\n"
        )
        with self.assertRaises(SystemExit) as ctx:
            android.validate_android_concord_elf(musl_out, "arm64-v8a")
        self.assertIn("NOT Android Bionic", str(ctx.exception))

        x64_out = (
            "ELF Header:\n"
            "  Machine:                           Advanced Micro Devices X86-64\n"
            "Dynamic section:\n"
            "  0x0000000000000001 (NEEDED)       Shared library: [libc.so]\n"
        )
        with self.assertRaises(SystemExit):
            android.validate_android_concord_elf(x64_out, "arm64-v8a")
        android.validate_android_concord_elf(x64_out, "x86_64")

    def test_package_concord_aar_contains_manifest_and_executable_so(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            fake_bin = root / "concord"
            fake_bin.write_bytes(b"\x7fELFfake")
            out_aar = root / "concord-bundle.aar"
            runtime = root / "libconcord.so"
            bridge = root / "liblite.so"
            runtime.write_bytes(b"android runtime")
            bridge.write_bytes(b"jni")
            android.package_concord_aar(fake_bin, "arm64-v8a", out_aar, runtime, bridge, fake_bin)
            with zipfile.ZipFile(out_aar, "r") as zf:
                names = set(zf.namelist())
                self.assertIn("AndroidManifest.xml", names)
                self.assertIn("classes.jar", names)
                self.assertIn("jni/arm64-v8a/libconcord.so", names)
                self.assertIn("jni/arm64-v8a/libenhance.so", names)
                self.assertEqual(zf.read("jni/arm64-v8a/libconcord_mobile.so"), b"android runtime")
                self.assertEqual(zf.read("jni/arm64-v8a/liblite.so"), b"jni")
                self.assertIn("res/drawable/ic_qs_tile.xml", names)
                self.assertEqual(zf.read("jni/arm64-v8a/libconcord.so"), b"\x7fELFfake")
                manifest_xml = zf.read("AndroidManifest.xml").decode("utf-8")
                self.assertIn("com.android.permission.GET_INSTALLED_APPS", manifest_xml)
                self.assertIn("app.clashlite.android.permission.AUTOMATION", manifest_xml)

    def test_verify_hev_aar_rejects_incomplete_archive(self):
        with tempfile.TemporaryDirectory() as tmp:
            bad = Path(tmp) / "bad.aar"
            with zipfile.ZipFile(bad, "w") as zf:
                zf.writestr("classes.jar", b"")
            with self.assertRaises(SystemExit):
                android.verify_hev_aar(bad)

    @unittest.skipUnless(importlib.util.find_spec("brotli"), "optional compact Geo encoder")
    def test_compact_geodata_frame(self):
        import brotli

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            raw = bytes(range(256)) * 5
            (root / "GeoSite.dat").write_bytes(raw)
            out = root / "compact.aar"
            android.package_geodata_aar(root, out, ["GeoSite.dat"], compact=True)
            with zipfile.ZipFile(out) as archive:
                frame = archive.read("assets/geo/GeoSite.dat")
            self.assertEqual(frame[:4], b"CLB1")
            self.assertEqual(int.from_bytes(frame[4:8], "big"), len(raw))
            self.assertEqual(brotli.decompress(frame[8:]), raw)

    def test_package_geodata_aar_contains_manifest_and_geo_assets(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            geo_dir = root / "geo"
            geo_dir.mkdir()
            (geo_dir / "GeoSite.dat").write_bytes(b"geosite-data")
            (geo_dir / "Country.mmdb").write_bytes(b"mmdb-data")
            out_aar = root / "geodata-bundle.aar"
            android.package_geodata_aar(geo_dir, out_aar, entries=["GeoSite.dat", "Country.mmdb"])
            with zipfile.ZipFile(out_aar, "r") as zf:
                names = set(zf.namelist())
                self.assertIn("AndroidManifest.xml", names)
                self.assertIn("classes.jar", names)
                self.assertEqual(zf.read("assets/geo/GeoSite.dat"), b"geosite-data")
                self.assertEqual(zf.read("assets/geo/Country.mmdb"), b"mmdb-data")
            previous = out_aar.read_bytes()
            with self.assertRaisesRegex(SystemExit, "Missing geodata file.*Missing.dat"):
                android.package_geodata_aar(geo_dir, out_aar, entries=["GeoSite.dat", "Missing.dat"])
            self.assertEqual(out_aar.read_bytes(), previous)
            self.assertFalse(out_aar.with_suffix(".aar.tmp").exists())

    def test_build_concord_env_sets_ndk_cmake_bindgen_and_boringssl_vars(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            sdk = root / "sdk"
            ndk = root / "ndk"
            toolchain = root / "android.toolchain.cmake"
            target, env = android.build_concord_env(sdk, ndk, "arm64-v8a", toolchain, base_env={})
            self.assertEqual(target, "aarch64-linux-android")
            self.assertEqual(env["ANDROID_HOME"], str(sdk))
            self.assertEqual(env["ANDROID_NDK_HOME"], str(ndk))
            self.assertEqual(env["ANDROID_NDK_ROOT"], str(ndk))
            self.assertEqual(env["CMAKE_GENERATOR"], "Ninja")
            self.assertEqual(env["CMAKE_TOOLCHAIN_FILE_aarch64_linux_android"], str(toolchain))
            self.assertEqual(env["BORING_BSSL_RUST_CPPLIB"], "c++_static")
            flags = env["CARGO_TARGET_AARCH64_LINUX_ANDROID_RUSTFLAGS"]
            self.assertIn("-C link-arg=-lc++abi", flags)
            self.assertIn("max-page-size=16384", flags)
            self.assertEqual(env["CFLAGS"], "-DNDEBUG")
            self.assertEqual(env["CXXFLAGS"], "-DNDEBUG")
            self.assertIn("--target=aarch64-linux-android26", env["BINDGEN_EXTRA_CLANG_ARGS_aarch64_linux_android"])
            self.assertIn(
                "aarch64-linux-android26-clang",
                env["CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER"],
            )
            cmake_text = toolchain.read_text(encoding="utf-8")
            self.assertIn('set(ANDROID_ABI "arm64-v8a")', cmake_text)
            self.assertIn('set(ANDROID_PLATFORM "android-26")', cmake_text)
            self.assertIn("android.toolchain.cmake", cmake_text)

    def test_windows_toolchain_for_every_abi(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            ndk = root / "ndk"
            host = ndk / "toolchains/llvm/prebuilt/windows-x86_64"
            (host / "lib/clang/18/include").mkdir(parents=True)
            for abi, (target, prefix) in android.ABI_TARGETS.items():
                toolchain = root / (abi + ".cmake")
                _, env = android.build_concord_env(root, ndk, abi, toolchain, base_env={})
                key = target.replace("-", "_")
                self.assertTrue(env["CC_" + key].endswith(prefix + "26-clang.cmd"))
                self.assertTrue(env["CXX_" + key].endswith(prefix + "26-clang++.cmd"))
                self.assertIn("--target=" + prefix + "26", env[f"CARGO_TARGET_{key.upper()}_RUSTFLAGS"])
                self.assertIn("/lib/clang/18/include", env["BINDGEN_EXTRA_CLANG_ARGS_" + key])
                self.assertNotIn(chr(92), toolchain.read_text(encoding="utf-8"))

    def test_validate_libnsh_jni_symbols_requires_entry_and_callbacks(self):
        ok_dynsym = "\n".join(
            f"   {idx}: 000000000001000{idx}    16 FUNC    GLOBAL DEFAULT   14 {sym}"
            for idx, sym in enumerate(android.REQUIRED_JNI_SYMBOLS, 1)
        )
        android.validate_libnsh_jni_symbols(ok_dynsym)
        with self.assertRaisesRegex(SystemExit, "Native_runRust"):
            android.validate_libnsh_jni_symbols(ok_dynsym.replace("Native_runRust", "Native_missing"))

        missing_one = "\n".join(ok_dynsym.splitlines()[:-1])
        with self.assertRaises(SystemExit) as ctx:
            android.validate_libnsh_jni_symbols(missing_one)
        self.assertIn("nativeOnFilePickerResult", str(ctx.exception))


if __name__ == "__main__":
    unittest.main()
