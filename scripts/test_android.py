import hashlib
import importlib.util
import json
import re
import sys
from unittest import mock
import tempfile
import unittest
import zipfile
import xml.etree.ElementTree as ET
from pathlib import Path

SCRIPTS_DIR = Path(__file__).resolve().parent
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))

import android
import android_abi
import android_audit
import android_compose
import android_recheck


class MobileParityTests(unittest.TestCase):
    def test_targeted_recheck_runs_only_requested_groups_without_repeating_service_cases(self):
        selected = list(android_recheck.plan(["mobile_routing", "smart", "mobile_routing"]))
        self.assertEqual([label for label, _, _ in selected], ["smart", "mobile_routing"])
        self.assertEqual(selected[1][1], ["-p", "clashlite-android-ffi", "--test", "mobile_routing"])
        self.assertEqual(selected[1][2], ("mobile_routing",))
        self.assertEqual(set(selected[0][2]), {
            "smart::tests::live_route_matrix", "smart::tests::live_profile_toggle",
            "smart::tests::live_smart_boundary_load",
        })
        self.assertEqual(list(android_recheck.plan(["service", "mobile_dns"])),
                         list(android_recheck.plan("service")))
        self.assertEqual(list(android_recheck.plan(["all", "smart"])), list(android_recheck.plan("all")))
        self.assertEqual(list(android_recheck.plan([])), [])
        self.assertEqual(list(android_recheck.plan(["smart::tests::live_public_manifest"])), [])

    def test_recheck_cli_filters_before_running_cargo_and_propagates_failure(self):
        argv = ["android_recheck.py", "--concord", __file__, "--suite", "mobile_dns",
                "--suite", "mobile_dns", "--suite", "mobile_routing"]
        with mock.patch.object(sys, "argv", argv), mock.patch.object(android_recheck, "check_local_files"), \
             mock.patch.object(android_recheck.subprocess, "run") as run, mock.patch("builtins.print"):
            run.side_effect = [
                mock.Mock(returncode=0, stdout="test mobile_dns ... ok\ntest result: ok. 1 passed; 0 failed; 0 ignored;"),
                mock.Mock(returncode=1, stdout="test mobile_routing ... FAILED"),
            ]
            self.assertEqual(android_recheck.main(), 1)
            self.assertEqual([item.args[0][-1] for item in run.call_args_list], ["mobile_dns", "mobile_routing"])
            run.reset_mock()
            argv[-1] = "smart::tests::live_public_manifest"
            with mock.patch.object(sys, "stderr"):
                with self.assertRaises(SystemExit):
                    android_recheck.main()
            run.assert_not_called()

    def test_local_suite_requires_all_named_cases_and_no_ambient_manual_tests(self):
        full = list(android_recheck.plan("all"))
        seen = [case for _, _, tests in full for case in tests]
        self.assertGreater(len(seen), 40)
        self.assertEqual(len(set(seen)), len(seen))
        self.assertEqual(list(android_recheck.plan("unreviewed")), [])
        self.assertNotIn("network::tests::live_guard_launch_and_host_loss", seen)
        self.assertNotIn("updater::tests::live_update_via_proxy", seen)
        data = "test a::case ... ok\ntest result: ok. 1 passed; 0 failed; 0 ignored; 0 measured"
        self.assertTrue(android_recheck.verified(data, ("a::case",)))
        for text, names in [("", ("a",)), (data, ("other",)), (data, ()),
                            (data, ("a::case", "missing")), (data.replace("0 ignored;", "1 ignored;"), ("a::case",)),
                            (data.replace("... ok", "... FAILED"), ("a::case",))]:
            self.assertFalse(android_recheck.verified(text, names))

    def test_recheck_pins_local_core_and_both_geo_files_before_any_launch(self):
        with tempfile.TemporaryDirectory() as td, \
             mock.patch.object(android_recheck.platform, "machine", return_value="AMD64"), \
             mock.patch.object(android_recheck.sys, "platform", "win32"):
            root = Path(td)
            digest = hashlib.sha256(b"fixture").hexdigest()
            (root / "concord.lock").write_text(f"v1\ncore-x86_64-pc-windows-msvc.exe {digest}\n")
            geo = ["GeoSite.dat", "Country.mmdb"]
            (root / "geodata.lock").write_text("".join(f"{name} {digest}\n" for name in geo))
            exe = root / "concord.exe"
            inputs = [exe, *(root / name for name in geo)]
            for item in inputs:
                item.write_bytes(b"fixture")
            android_recheck.check_local_files(exe, root)
            for item in inputs:
                item.write_bytes(b"wrong")
                with self.assertRaises(SystemExit):
                    android_recheck.check_local_files(exe, root)
                item.write_bytes(b"fixture")
            (root / "concord.lock").write_text("v1\n")
            with self.assertRaises(SystemExit):
                android_recheck.check_local_files(exe, root)


class AndroidAbiTests(unittest.TestCase):
    def test_api_scope_reads_manifest_and_keeps_unsupported_rows_visible(self):
        with tempfile.TemporaryDirectory() as temp, mock.patch.object(android_audit, "find_build_tool", return_value="aapt"):
            root = Path(temp)
            apk = root / "test.apk"
            by_api = {str(api): {"missing_required": ["tls"] if api < 29 else []} for api in android_abi.LEVELS}
            report = {"libraries": {"libx.so": {"api": by_api, "build_api_note": 28, "elf_tls": True}},
                      "unresolved_required_total": 3}
            for sdk, count in [(26, 3), (27, 2), (28, 1), (29, 0)]:
                with mock.patch.object(android_audit.subprocess, "check_output",
                                       return_value=f"package: name='app.clashlite.android'\nsdkVersion:'{sdk}'\n"):
                    android_audit.declared_apis(report, apk, root)
                self.assertEqual(report["min_sdk"], sdk)
                self.assertEqual(report["unresolved_declared_total"], count)
                self.assertEqual(report["elf_tls_libraries"], ["libx.so"])
                self.assertEqual(report["newer_build_api_libraries"], ["libx.so"] if sdk < 28 else [])
                self.assertEqual(report["incompatible_tls_libraries"], ["libx.so"] if sdk < 29 else [])
                if sdk < 29:
                    with self.assertRaisesRegex(SystemExit, "ELF TLS"):
                        android_audit.check_declared(report)
                else:
                    android_audit.check_declared(report)
                self.assertEqual(report["unresolved_required_total"], 3)
                self.assertEqual(report["unresolved_by_api"], {"26": 1, "27": 1, "28": 1, "29": 0})
            for output in ("", "sdkVersion:'25'", "sdkVersion:'30'", "sdkVersion:'26'\nsdkVersion:'28'"):
                with mock.patch.object(android_audit.subprocess, "check_output", return_value=output):
                    with self.assertRaises(SystemExit):
                        android_audit.declared_apis(report, apk, root)

    def test_versioned_imports_are_matched_by_default_exports_only(self):
        data = """
          1: 00000000 0 FUNC GLOBAL DEFAULT UND normal@LIBC
          2: 00000000 0 FUNC WEAK DEFAULT UND optional
          3: 00000000 0 FUNC GLOBAL DEFAULT 11 normal@@LIBC
          4: 00000000 0 FUNC WEAK DEFAULT 11 other@LIBC_N
          5: 00000000 0 FUNC GLOBAL HIDDEN 11 secret
        """
        self.assertEqual(android_abi.symbols(data),
                         ({"normal@LIBC"}, {"optional"}, {"normal@LIBC", "normal", "other@LIBC_N"}))
        for empty in ("", "Num: Value Size Type Bind Vis Ndx Name\n", "0: 0 0 FUNC LOCAL DEFAULT UND"):
            with self.assertRaises(SystemExit):
                android_abi.symbols(empty)
        self.assertEqual(android_abi.api_note("NT_ANDROID_TYPE_IDENT\n description data: 1d 00 00 00 32 "), 29)
        self.assertIsNone(android_abi.api_note("description data: 1a 00 00 00 32"))

    def test_note_with_unusual_alignment_needs_a_valid_android_ident_section(self):
        # LLVM refuses to decode the x86 AndroidX graphics note at alignment 2.
        note = ("Hex dump of section '.note.android.ident':\n"
                "0x00000270 08000000 04000000 01000000 416e6472 ............Andr\n"
                "0x00000280 6f696400 15000000                   oid.....\n")
        self.assertEqual(android_abi.ident_api(note), 21)
        self.assertEqual(android_abi.ident_api(note.replace("15000000", "1d000000")), 29)
        for bad in ("", note[:45], note.replace("416e6472", "00000000"),
                    note.replace("01000000", "02000000"), note.replace("04000000", "84000000"),
                    note.replace("00000280", "00000281"), note.replace(".android.ident", ".other")):
            self.assertIsNone(android_abi.ident_api(bad))

    def test_inventory_sums_actual_bytes_and_rejects_incomplete_or_mixed_libraries(self):
        with tempfile.TemporaryDirectory() as temp:
            apk = Path(temp) / "fixture.apk"
            def fixture(names):
                with zipfile.ZipFile(apk, "w") as bundle:
                    for name in names:
                        bundle.writestr(f"lib/{android_compose.ABI}/{name}", b"abc")
                    for name in ("assets/geo/Country.mmdb", "META-INF/CERT.RSA", "classes.dex", "resources.arsc"):
                        bundle.writestr(name, b"1234")
                with zipfile.ZipFile(apk) as bundle:
                    return android_abi.inventory(bundle, apk.stat().st_size)
            runtime = android_compose.RUNTIME
            sizes, libs = fixture(runtime)
            self.assertEqual(set(libs), set(runtime))
            self.assertEqual(sizes["geo"], 4)
            self.assertEqual(sizes["v1_signing_entries"], 4)
            self.assertEqual(sizes["signing_block"], 0)
            self.assertEqual(sum(sizes.values()), apk.stat().st_size)
            for bad in ((), runtime[1:], (*runtime, "libnsh.so"), (*runtime, "../x86/libsample.so")):
                with self.assertRaises(SystemExit):
                    fixture(bad)

    def test_early_android_rejects_elf_tls_even_without_unresolved_symbols(self):
        header = "Machine: AArch64\n  LOAD 0 0 0 1 1 R E 0x4000\n  TLS 0 0 0 4 8 R 0x8\n"
        for api in (26, 27, 28):
            with self.assertRaisesRegex(SystemExit, "ELF TLS"):
                android_compose.check_elf(header, "libexample.so", "arm64-v8a", api)
        android_compose.check_elf(header, "libexample.so", "arm64-v8a", 29)
        self.assertTrue(android_compose.has_elf_tls(header))
        self.assertFalse(android_compose.has_elf_tls("  LOAD 0 0 0 1 1 R E 0x4000\n TLS-like text"))

    def test_binary_target_above_minimum_is_rejected_even_if_symbols_exist(self):
        header = ("Machine: AArch64\n  LOAD 0 0 0 1 1 R E 0x4000\n"
                  "NT_ANDROID_TYPE_IDENT\n description data: 1d 00 00 00 32 \n")
        with self.assertRaisesRegex(SystemExit, "API 29"):
            android_compose.check_elf(header, "libexample.so", "arm64-v8a", 26)
        android_compose.check_elf(header, "libexample.so", "arm64-v8a", 29)
        android_compose.check_elf(header.replace("1d", "1a"), "libexample.so", "arm64-v8a", 26)
        with self.assertRaisesRegex(SystemExit, "minSdk"):
            android_audit.check_declared({"newer_build_api_libraries": ["a.so"], "incompatible_tls_libraries": []})

    def test_compose_audit_requires_elf_machine_to_match_its_apk_directory(self):
        symbols = "\n".join("1: 0 0 FUNC GLOBAL DEFAULT 12 " + n for n in android_compose.JNI_SYMBOLS)
        with tempfile.TemporaryDirectory() as temp:
            base = Path(temp)
            elf = base / "bin/llvm-readelf"
            apk = base / "app.apk"
            for abi in android.ABI_TARGETS:
                with zipfile.ZipFile(apk, "w") as bundle:
                    for name in android_compose.RUNTIME:
                        bundle.writestr(f"lib/{abi}/{name}", b"x")

                for machine in android.ABI_MACHINES.values():
                    header = f"Machine: {machine}\n  LOAD 0 0 0 1 1 R E 0x4000\n"

                    def read(_, path, *args):
                        return header if "-h" in args else symbols

                    with self.subTest(abi=abi, machine=machine), mock.patch.object(android_abi, "read", side_effect=read):
                        if machine == android.ABI_MACHINES[abi]:
                            self.assertEqual(android_abi.inspect(apk, elf)["abi"], abi)
                        else:
                            with self.assertRaisesRegex(SystemExit, "machine mismatch"):
                                android_abi.inspect(apk, elf)

    def test_actual_api_rows_ignore_optional_but_report_missing_required_dependencies(self):
        with tempfile.TemporaryDirectory() as temp:
            base = Path(temp)
            apk = base / "fixture.apk"
            with zipfile.ZipFile(apk, "w") as bundle:
                for name in android_compose.RUNTIME:
                    bundle.writestr(f"lib/{android_compose.ABI}/{name}", b"123")
            header = ("Machine: AArch64\n  LOAD 0 0 0 1 1 R E 0x4000\n"
                      "  1 (NEEDED) Shared library: [libc.so]\n")
            elf = base / "bin/llvm-readelf"
            runtime = "\n".join("1: 0 0 FUNC GLOBAL DEFAULT 12 " + n for n in android_compose.JNI_SYMBOLS)
            runtime += "\n2: 0 0 FUNC GLOBAL DEFAULT UND sample@LIBC\n3: 0 0 FUNC WEAK DEFAULT UND extra\n"
            for level in android_abi.LEVELS:
                directory = base / "sysroot/usr/lib/aarch64-linux-android" / str(level)
                directory.mkdir(parents=True)
                (directory / "libc.so").touch()

            def reader(_, path, *args):
                if "-h" in args:
                    return header
                if path.name == "libc.so":
                    export = "other" if path.parent.name == "26" else "sample"
                    return f"1: 0 0 FUNC GLOBAL DEFAULT 8 {export}@@LIBC"
                return runtime

            with mock.patch.object(android_abi, "read", side_effect=reader):
                report = android_abi.inspect(apk, elf)
                self.assertEqual(report["unresolved_required_total"], len(android_compose.RUNTIME))
                by_api = report["libraries"][android_compose.LIB]["api"]
                self.assertEqual(by_api["26"]["missing_required"], ["sample@LIBC"])
                self.assertFalse(by_api["27"]["missing_required"])
                self.assertEqual(by_api["29"]["missing_optional"], ["extra"])
                (directory / "libc.so").unlink()
                with self.assertRaisesRegex(SystemExit, "Missing NDK"):
                    android_abi.inspect(apk, elf)


class AndroidHelperTests(unittest.TestCase):
    def test_compose_shared_upgrade_requires_the_measured_digest(self):
        with tempfile.TemporaryDirectory() as tmp:
            stage = Path(tmp)
            self.assertEqual(android_compose.engine_archive(stage, stage, None, 8),
                             android_compose.CONCORD_AAR)
            with self.assertRaises(SystemExit):
                android_compose.engine_archive(stage, stage, stage / "wrong", 8)
            with self.assertRaises(FileNotFoundError):
                android_compose.engine_archive(stage, stage, stage / "missing.so", None)
            library = stage / "fixture.so"
            library.touch()
            with mock.patch.object(android_compose.android_compact, "link") as link, \
                    mock.patch.object(android_compose, "package_runtime") as package:
                out = android_compose.engine_archive(stage, stage, library, None)
            self.assertEqual(out, stage / "shared.aar")
            link.assert_called_once_with(library.resolve(), stage / "linked", android_compose.ABI, stage)
            package.assert_called_once_with(stage / "linked/concord", android_compose.ABI, stage, out_aar=out)

            library.write_bytes(b"measured mobile")
            digest = android.sha256_file(library)
            for incorrect in (None, "", "not-a-digest", "0" * 64):
                with self.subTest(incorrect=incorrect), self.assertRaises(SystemExit):
                    android_compose.engine_archive(stage, stage, library, 8, shared_digest=incorrect)
            with self.assertRaises(SystemExit):
                android_compose.engine_archive(stage, stage, None, 8, shared_digest=digest)
            with self.assertRaises(SystemExit):
                android_compose.engine_archive(stage, stage, library, None, shared_digest=digest)
            with mock.patch.object(android_compose.android_compact, "link") as link, \
                    mock.patch.object(android_compose, "package_runtime") as pack:
                linked = stage / "linked"
                linked.mkdir()
                mobile = linked / "libconcord.so"
                mobile.write_bytes(b"changed during packaging")
                with self.assertRaises(SystemExit):
                    android_compose.engine_archive(stage, stage, library, 8, shared_digest=digest)
                pack.assert_not_called()
                mobile.write_bytes(library.read_bytes())
                path = android_compose.engine_archive(stage, stage, library, 8, shared_digest=digest)
                self.assertEqual(path, stage / "shared.aar")
                pack.assert_called_once_with(linked / "concord", android_compose.ABI, stage, out_aar=path)

    def test_compose_geo_requires_a_matching_nonempty_lock_before_packing(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            path = root / "assets/geo/sample.dat"
            path.parent.mkdir(parents=True)
            path.write_bytes(b"fixture")
            out = root / "compact.aar"
            with mock.patch.object(android_compose, "ROOT", root), \
                    mock.patch.object(android_compose, "_read_geodata_lock") as lock, \
                    mock.patch.object(android_compose, "package_geodata_aar") as pack:
                for entries in ([], [("sample.dat", "bad")], [("missing", "bad")]):
                    lock.return_value = entries
                    with self.assertRaises(SystemExit):
                        android_compose.compact_geo(out)
                    pack.assert_not_called()
                lock.return_value = [("sample.dat", android.sha256_file(path))]
                android_compose.compact_geo(out)
                pack.assert_called_once_with(path.parent, out, ["sample.dat"], compact=True)

    def test_android_app_transfer_and_language_policy(self):
        ns = "{http://schemas.android.com/apk/res/android}"
        source = android.ROOT / "android/app/src/main"
        app = ET.parse(source / "AndroidManifest.xml").find("application")
        self.assertEqual(app.get(ns + "allowBackup"), "false")
        self.assertEqual(app.get(ns + "fullBackupContent"), "false")
        self.assertEqual(app.get(ns + "dataExtractionRules"), "@xml/data_extraction_rules")
        rules = ET.parse(source / "res/xml/data_extraction_rules.xml").getroot()
        domains = {"root", "file", "database", "sharedpref", "external",
                   "device_root", "device_file", "device_database", "device_sharedpref"}
        for section in ("cloud-backup", "device-transfer"):
            exclusions = rules.find(section)
            self.assertIsNotNone(exclusions)
            self.assertEqual({(item.tag, item.get("domain"), item.get("path")) for item in exclusions},
                             {("exclude", domain, ".") for domain in domains})
        build = (android.ROOT / "android/app/build.gradle.kts").read_text(encoding="utf8")
        self.assertIn("bundle.language.enableSplit = false", build)

    def test_android_battery_settings_require_no_privileged_request(self):
        special = "REQUEST_IGNORE_BATTERY_OPTIMIZATIONS"
        for path in ("nsh.json", "android/app/src/main/AndroidManifest.xml",
                     "android/java/src/app/clashlite/android/AndroidBridge.java"):
            with self.subTest(path=path):
                self.assertFalse(special in (android.ROOT / path).read_text(encoding="utf8"))

    def test_compose_control_plane_is_private_except_for_the_system_tile(self):
        ns = "{http://schemas.android.com/apk/res/android}"
        app = ET.parse(android.ROOT / "android/app/src/main/AndroidManifest.xml").find("application")
        components = {node.get(ns + "name"): node for node in app if node.tag in
                      {"service", "receiver", "activity", "provider"}}
        exported = {name for name, node in components.items() if node.get(ns + "exported") != "false"}
        self.assertEqual(exported, {".MainActivity", ".android.ClashLiteTileService"})
        for name in ("CoreService", "ClashLiteVpnService", "ClashLiteTileService",
                     "BootCompletedReceiver", "VpnPermissionActivity", "UpdateJobService"):
            self.assertEqual(components[".android." + name].get(ns + "process"), ":vpn", name)
        for name in ("TileEntryActivity", "NodePickerActivity"):
            entry = components[".android." + name]
            self.assertIsNone(entry.find("intent-filter"))
            self.assertEqual(entry.get(ns + "excludeFromRecents"), "true")
        updates = components[".android.UpdateJobService"]
        self.assertEqual(updates.get(ns + "permission"), "android.permission.BIND_JOB_SERVICE")
        self.assertEqual(updates.get(ns + "enabled"), "${clashLiteUpdates}")
        tile = components[".android.ClashLiteTileService"]
        self.assertEqual(tile.get(ns + "permission"), "android.permission.BIND_QUICK_SETTINGS_TILE")
        self.assertEqual(tile.find("intent-filter/action").get(ns + "name"),
                         "android.service.quicksettings.action.QS_TILE")
        vpn = components[".android.ClashLiteVpnService"]
        self.assertEqual(vpn.get(ns + "permission"), "android.permission.BIND_VPN_SERVICE")

    def test_compose_api_28_is_the_only_build_floor_and_upgrades_need_shared_concord(self):
        self.assertEqual(android.MIN_API, 28)
        for abi, (target, prefix) in android.ABI_TARGETS.items():
            opts = android_compose.engine_toolchain(Path("bin"), 28, 8, abi, shared_runtime=True)
            self.assertIn(f"{prefix}28-clang", opts["CC_" + target.replace("-", "_")])
            with self.assertRaisesRegex(SystemExit, "shared Concord"):
                android_compose.engine_toolchain(Path("bin"), 28, 8, abi)
            for bad in (0, 25, 26, 27, 29, 30):
                for code in (None, 8):
                    with self.subTest(api=bad, code=code, abi=abi), self.assertRaises(SystemExit):
                        android_compose.engine_toolchain(Path("bin"), bad, code, abi, shared_runtime=True)

    def test_compose_prepare_does_not_fetch_the_api_29_relay(self):
        with mock.patch.object(android, "resolve_sdk_and_ndk", return_value=(Path("."), Path("."))), \
             mock.patch.object(android, "compile_vpn_jar") as jar, \
             mock.patch.object(android, "ensure_hev_aar") as hev, \
             mock.patch.object(android, "stage_geodata") as geo:
            android.main(["prepare", "--compose", "--allow-missing-concord"])
            jar.assert_called_once()
            geo.assert_called_once()
            hev.assert_not_called()
            android.main(["prepare", "--allow-missing-concord"])
            hev.assert_called_once()

    def test_compose_only_an_explicit_upgrade_enables_release_checks(self):
        inherited = {"CLASHLITE_OFFICIAL_RELEASE": "1"}
        for source in ({}, inherited):
            self.assertEqual(android_compose.engine_environment(source, None)["CLASHLITE_OFFICIAL_RELEASE"], "0")
        self.assertEqual(inherited["CLASHLITE_OFFICIAL_RELEASE"], "1")
        for bad_code in (0, android.LAST_RELEASE_CODE, 2_100_000_001):
            with self.assertRaises(SystemExit):
                android_compose.engine_environment({}, bad_code)
        self.assertEqual(android_compose.engine_environment({}, android.LAST_RELEASE_CODE + 1)["CLASHLITE_OFFICIAL_RELEASE"], "1")

    def test_compose_upgrade_provider_is_private_and_absent_from_the_dev_manifest(self):
        root = android.ROOT / "android/app/src"
        dev = (root / "main/AndroidManifest.xml").read_text(encoding="utf-8")
        self.assertNotIn("REQUEST_INSTALL_PACKAGES", dev)
        self.assertNotIn("UpdateProvider", dev)
        release = (root / "upgrade/AndroidManifest.xml").read_text(encoding="utf-8")
        self.assertIn("android.permission.REQUEST_INSTALL_PACKAGES", release)
        self.assertIn('android:authorities="${applicationId}.updates"', release)
        self.assertIn('android:exported="false"', release)
        self.assertIn('android:grantUriPermissions="true"', release)

    def test_compose_worker_rejects_a_mixed_runtime_even_with_valid_symbols(self):
        good = (b"libenhance.so\0libclashlite_android_ffi.so\0"
                b"clashlite_android_enhance_worker\0CLASH_LITE_ENHANCE_WORKER")
        stale = good.replace(b"libclashlite_android_ffi.so", b"libnsh.so")
        android_compose.check_worker_pair(good, good)
        for launcher, runtime in ((stale, good), (good, stale), (good, b""), (good[:-1], good)):
            with self.assertRaises(SystemExit):
                android_compose.check_worker_pair(launcher, runtime)

    def test_compose_load_segments_require_16k_even_for_a_single_library(self):
        segment = "  LOAD   0x00 0x00 0x00 0x120 0x240 R E 0x4000"
        android_compose.check_alignment(segment, "sample")
        for invalid in ("", "  Type Offset Align", segment + "\n" + segment.replace("4000", "1000")):
            with self.assertRaisesRegex(SystemExit, "16 KiB"):
                android_compose.check_alignment(invalid, "sample")

    def test_compose_dex_and_geo_follow_the_minimum_and_locked_data(self):
        payload = b"local Geo fixture"
        sites = "assets/geo/GeoSite.dat"
        geo = [("GeoSite.dat", hashlib.sha256(payload).hexdigest())]
        with tempfile.TemporaryDirectory() as tmp, mock.patch.object(android_compose, "_read_geodata_lock", return_value=geo):
            apk = Path(tmp) / "fixture.apk"

            def verify(entries, minimum=26):
                with zipfile.ZipFile(apk, "w") as archive:
                    for name, data in entries.items():
                        archive.writestr(name, data)
                with zipfile.ZipFile(apk) as archive:
                    android_compose.check_payload(archive, minimum)

            valid = {"classes.dex": b"dex\n038\0", sites: payload}
            verify(valid)
            newer = {**valid, "classes2.dex": b"dex\n039\0"}
            verify(newer, 29)
            codec = mock.Mock()
            codec.decompress.return_value = payload
            codec.error = ValueError
            frame = b"CLB1\0\0\0\x11compressed"
            with mock.patch.dict(sys.modules, {"brotli": codec}):
                verify({**valid, sites: frame})
                codec.decompress.assert_called_once_with(b"compressed")
                codec.decompress.return_value = payload[:-1]
                with self.assertRaisesRegex(SystemExit, "Truncated"):
                    verify({**valid, sites: frame})
                codec.decompress.side_effect = ValueError()
                with self.assertRaisesRegex(SystemExit, "Invalid"):
                    verify({**valid, sites: frame})
            for entries in ({}, {sites: payload}, {"classes.dex": b"dex\n038\0"}, newer,
                            {**valid, "classes.dex": b"dex\n036\0"}, {**valid, "classes.dex": b"no"},
                            {**valid, "classes3.dex": b"dex\n038\0"}, {**valid, sites: b"altered"},
                            {**valid, sites: b"CLB1\0\0\0\0"}):
                with self.subTest(entries=entries), self.assertRaises(SystemExit):
                    verify(entries)
            with mock.patch.object(android_compose, "_read_geodata_lock", return_value=[]):
                with self.assertRaises(SystemExit):
                    verify(valid)

    @mock.patch.object(android_compose, "check_payload", lambda bundle, min_api: None)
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
            android_compose.verify_packaged(base, apk, min_api=26)
            for bad in ({}, dict(contents, **{"libconcord.so": b"stripped"}),
                        dict(contents, **{"libnsh.so": b"unexpected"})):
                pack(bad)
                with self.assertRaises(SystemExit):
                    android_compose.verify_packaged(base, apk, min_api=26)

    def test_isolated_concord_build_never_replaces_the_prepared_aar(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            (root / "Cargo.toml").touch()
            target = "x86_64-linux-android"
            with mock.patch.object(android, "resolve_sdk_and_ndk", return_value=(root, root)), \
                    mock.patch.object(android.shutil, "which", return_value="tool"), \
                    mock.patch.object(android, "ensure_concord_ca_bundle"), \
                    mock.patch.object(android, "build_concord_env", return_value=(target, {})), \
                    mock.patch.object(android.subprocess, "check_call") as build, \
                    mock.patch.object(android, "verify_concord_binary", return_value="sha") as verify, \
                    mock.patch.object(android, "package_runtime") as package:
                android.cmd_build_concord(mock.Mock(abi="x86_64", source=root, runtime_dir=root / "staged"))
                self.assertEqual(Path(build.call_args.kwargs["env"]["CARGO_TARGET_DIR"]), root / "staged")
                self.assertEqual([a.args[0] for a in verify.call_args_list],
                                 [root / "staged" / target / "release" / lib for lib in ("concord","libconcord.so")])
                package.assert_not_called()

    def test_compose_cargo_and_ndk_follow_the_requested_abi(self):
        for abi, (target, prefix) in android.ABI_TARGETS.items():
            key = target.replace("-", "_")
            level = 28
            with self.subTest(abi=abi, level=level):
                env = android_compose.engine_toolchain(Path("tools"), level, None, abi)
                self.assertIn(f"{prefix}{level}-clang", env[f"CC_{key}"])
                self.assertIn(f"{prefix}{level}-clang++", env[f"CXX_{key}"])
                self.assertEqual(env[f"CC_{key}"], env[f"CARGO_TARGET_{key.upper()}_LINKER"])
            header = f"Machine: {android.ABI_MACHINES[abi]}\n"
            android.validate_android_concord_elf(header, abi)
            with self.assertRaises(SystemExit):
                other = next(a for a in android.ABI_TARGETS if a != abi)
                android.validate_android_concord_elf(header, other)

    @mock.patch.object(android_compose, "check_payload", lambda bundle, min_api: None)
    def test_compose_archive_and_package_never_mix_abis(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            cli = root / "concord"
            cli.touch()
            mobile = root / "libconcord.so"
            mobile.touch()
            for abi in android.ABI_TARGETS:
                with self.subTest(abi=abi), mock.patch.object(android_compose, "package_runtime") as pack:
                    archive = android_compose.engine_archive(root, root, None, None, abi, cli)
                    pack.assert_called_once_with(cli.resolve(), abi, root, out_aar=archive)
                    self.assertNotEqual(archive, android.CONCORD_AAR)
                    runtime = root / abi
                    runtime.mkdir()
                    apk = root / "x.apk"
                    with zipfile.ZipFile(apk, "w") as bundle:
                        for lib in android_compose.RUNTIME:
                            (runtime / lib).write_bytes(b"same")
                            bundle.writestr(f"lib/{abi}/{lib}", b"same")
                    android_compose.verify_packaged(root, apk, abi)
                    with zipfile.ZipFile(apk, "a") as bundle:
                        bundle.writestr(f"lib/{abi}/libhev-socks5-tunnel.so", b"test")
                    with self.assertRaises(SystemExit):
                        android_compose.verify_packaged(root, apk, abi)
                    android_compose.verify_packaged(root, apk, abi, 29)
                    with self.assertRaises(SystemExit):
                        android_compose.verify_packaged(root, apk, abi, 26)
                    other = next(a for a in android.ABI_TARGETS if a != abi)
                    with self.assertRaises(SystemExit):
                        android_compose.verify_packaged(root, apk, other, 29)
                    with zipfile.ZipFile(apk, "a") as bundle:
                        bundle.writestr(f"lib/{other}/libstale.so", b"other")
                    with self.assertRaises(SystemExit):
                        android_compose.verify_packaged(root, apk, abi, 29)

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

    def test_compose_manifest_distinguishes_dev_and_upgrade_even_for_the_same_version(self):
        dev = """package: name='app.clashlite.android' versionCode='5' versionName='0.6.2' other='1'
sdkVersion:'28'
targetSdkVersion:'36'
launchable-activity: name='app.clashlite.MainActivity' label='ClashLite'
native-code: 'arm64-v8a'
"""
        official = (dev.replace("app.clashlite.android", "app.clashlite").replace("'5'", "'8'")
                    + "uses-permission: name='android.permission.REQUEST_INSTALL_PACKAGES'\n")

        def check(text, code=None):
            android_compose.check_manifest(text, "arm64-v8a", 28, "0.6.2", code, minified=True)

        check(dev)
        check(official, 8)
        for bad, code in ((dev, 8), (official, None), ("", None), (dev + dev, None),
                          (dev + "application-debuggable\n", None), (dev.replace("'28'", "'26'"), None),
                          (dev.replace("'36'", "'35'"), None), (dev.replace("MainActivity", "Old"), None),
                          (dev.replace("0.6.2", "0.6.3"), None), (official.replace("'8'", "'7'"), 8),
                          (dev.replace("arm64-v8a", "arm64-v8a' 'x86_64"), None),
                          (official.replace("REQUEST_INSTALL_PACKAGES", "OTHER"), 8),
                          (dev + "uses-permission: name='android.permission.REQUEST_INSTALL_PACKAGES'\n", None)):
            with self.subTest(bad=bad, code=code), self.assertRaises(SystemExit):
                check(bad, code)
        android_compose.check_manifest(dev + "application-debuggable\n", "arm64-v8a", 28, "0.6.2",
                                       None, minified=False)

    def test_minified_apks_need_both_readable_baseline_files(self):
        import io
        prof = "assets/dexopt/baseline.prof"

        def check(items, compress=zipfile.ZIP_STORED):
            with zipfile.ZipFile(io.BytesIO(), "w", compression=compress) as apk:
                for name, content in items:
                    apk.writestr(name, content)
                android_compose.check_profiles(apk)

        items = [(prof, b"pro\x00010\x00body"), (prof + "m", b"prm\x00002\x00data")]
        check(items)
        for bad in ([], items[:1], items[1:], [items[0], (prof + "m", b"")],
                    [(prof, b"bad"), items[1]]):
            with self.subTest(bad=bad), self.assertRaises(SystemExit):
                check(bad)
        with self.assertRaises(SystemExit):
            check(items, zipfile.ZIP_DEFLATED)

    def test_compose_workflow_uses_pinned_sources_and_only_stages_verified_dev_artifacts(self):
        workflow = (SCRIPTS_DIR.parent / ".github/workflows/android.yml").read_text(encoding="utf-8")
        for required in ("android/gradlew", ":app:testDebugUnitTest", ":app:lintDebug",
                         "clashlite-android-ffi", "-PclashLiteMeasureDev=true", ":app:assembleMeasure",
                         "scripts/android_compact.py", "scripts/concord-android.lock",
                         "prepare --compose", "min_api", "scripts/android_audit.py",
                         "--declared-range", "apksigner", "zipalign", "SHA256SUMS.txt"):
            self.assertIn(required, workflow)
        for forbidden in ("nsh package", "NSH_BIN", ".nsh/out", "nsh-cli", "clashLiteUpgradeCode",
                          "secrets.", "release upload", "contents: write"):
            self.assertNotIn(forbidden, workflow)
        self.assertNotIn('REQ="$' + '{{', workflow)
        self.assertEqual(workflow.count(":app:assembleMeasure"), 1)
        self.assertNotIn("for API in", workflow)
        self.assertNotIn("android26-clang", workflow)
        self.assertIn("api$ANDROID_MIN_API.apk", workflow)
        self.assertIn("from scripts.android import MIN_API", workflow)
        self.assertIn("clashLiteMinApi=28", (SCRIPTS_DIR.parent / "android/gradle.properties").read_text(encoding="utf-8"))
        gradle = (SCRIPTS_DIR.parent / "android/app/build.gradle.kts").read_text(encoding="utf-8")
        self.assertIn('gradleProperty("clashLiteMinApi")', gradle)
        self.assertNotIn("hev-socks5-tunnel.aar", gradle)

    def test_hev_download_and_cached_inputs_are_pinned_before_use(self):
        with tempfile.TemporaryDirectory() as tmp:
            folder = Path(tmp)
            file = folder / "hev.aar"
            with zipfile.ZipFile(file, "w") as archive:
                archive.writestr("classes.jar", b"fixture")
                archive.writestr("jni/arm64-v8a/libhev-socks5-tunnel.so", b"fixture")
            with mock.patch.object(android, "HEV_AAR", file), mock.patch.object(android, "ROOT", folder), \
                    mock.patch.object(android, "ANDROID_LIBS_DIR", folder):
                with self.assertRaisesRegex(SystemExit, "digest"):
                    android.ensure_hev_aar()
                with mock.patch.object(android, "HEV_SHA256", android.sha256_file(file)):
                    android.ensure_hev_aar()
                data = file.read_bytes()
                file.unlink()
                with mock.patch.object(android, "download_file", side_effect=lambda url, dest, **kw: dest.write_bytes(data)):
                    with self.assertRaisesRegex(SystemExit, "digest"):
                        android.ensure_hev_aar()
                self.assertFalse(list(folder.iterdir()))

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
            self.assertIn("--target=aarch64-linux-android28", env["BINDGEN_EXTRA_CLANG_ARGS_aarch64_linux_android"])
            self.assertIn(
                "aarch64-linux-android28-clang",
                env["CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER"],
            )
            cmake_text = toolchain.read_text(encoding="utf-8")
            self.assertIn('set(ANDROID_ABI "arm64-v8a")', cmake_text)
            self.assertIn('set(ANDROID_PLATFORM "android-28")', cmake_text)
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
                self.assertTrue(env["CC_" + key].endswith(prefix + "28-clang.cmd"))
                self.assertTrue(env["CXX_" + key].endswith(prefix + "28-clang++.cmd"))
                self.assertIn("--target=" + prefix + "28", env[f"CARGO_TARGET_{key.upper()}_RUSTFLAGS"])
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
