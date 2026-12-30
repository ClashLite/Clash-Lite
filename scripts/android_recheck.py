"""Run only reviewed Android parity scenarios on the local desktop core. No ADB or system VPN."""
from __future__ import annotations

import argparse
import hashlib
import os
from pathlib import Path
import platform
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]

# Never pass a filter supplied by the shell to --ignored. Other ignored tests
# include machine-wide proxy changes, external downloads and manual fixtures.
LOCAL = {
    "profiles": (
        "subscriptions::links::tests::imports::live_import_all_fifteen",
        "subscriptions::links::tests::imports::live_share_feed_keeps_last_good_snapshot",
        "subscriptions::links::tests::live_core_accepts_every_protocol",
        "subscriptions::tests::live_meta_subscription",
        "subscriptions::tests::live_boundary_subscription",
        "subscriptions::tests::live_combined_profile_imports",
        "subscriptions::tests::live_yaml_import_parity_and_rollback",
        "subscriptions::tests::live_android_import_survives_picked_cache_removal",
        "subscriptions::tests::live_batch_cancel_retry_merge_and_correct_legacy_site",
        "subscriptions::tests::live_editor_transform_patch_reset_and_reorder_keep_the_source",
        "subscriptions::tests::live_history_restore_and_local_copies",
        "subscriptions::tests::live_library",
        "subscriptions::tests::live_missing_targets_keep_last_good_profile_and_clear_after_refresh",
        "subscriptions::tests::live_provider_headers_and_html_rejection",
        "subscriptions::tests::live_refresh_recovers_after_outage_without_losing_cached_profile",
        "subscriptions::tests::live_scheduled_remote",
        "qr::tests::staged_qr_import_creates_a_durable_subscription",
        "core::tests::live_provider_failure_matrix",
    ),
    "network": (
        "service::tests::packaged_core_matches_pin",
        "core::tests::live_isolated_dns",
        "core::tests::live_custom_dns_and_flush",
        "core::tests::mobile_dns::live_policy_exceptions_and_listener_fallback",
        "core::tests::live_udp_and_ipv6_loopback",
        "core::tests::live_connections",
        "logs::tests::live_core_reports_matched_connections",
        "core::tests::live_app_and_site_precedence",
        "core::tests::live_process_routing",
        "core::tests::route_probe::live_batch_preview_and_merged_targets",
        "features::network::tests::native_concord_loopback",
        "geo::tests::live_install_accepts_bundled_and_rolls_back_corrupt",
    ),
    "smart": (
        "smart::tests::live_profile_toggle",
        "smart::tests::live_route_matrix",
        "smart::tests::live_smart_boundary_load",
    ),
    "nodes": (
        "core::tests::live_chain_loopback",
        "core::tests::live_reject_quarantined_node",
        "core::tests::mobile_groups::live_automatic_groups_pin_restore_release",
        "proxy::tests::live_global_selects_the_displayed_exit",
        "proxy::tests::live_slow_group",
        "proxy::tests::live_proxy_controls",
        "features::nodes::tests::custom_profile_concord_publish",
        "features::nodes::tests::n06_performance_gate_selection_feedback_p95",
        "routing::tests::live_core_chains_two_local_hops",
        "bandwidth::tests::local_group_download_visits_each_eligible_node_and_honors_cancellation",
    ),
    "recovery": (
        "service::tests::live_crashed_core_restarts",
        "service::tests::live_crashed_core_respects_disabled_restart",
        "service::tests::live_restart_limit_and_manual_retry",
    ),
    "migration": (
        "subscriptions::legacy::history::tests::live_archived_profiles_restore_or_copy_without_the_legacy_link",
        "subscriptions::legacy::tests::live_migrated_set_retries_after_outage_and_routes_to_the_saved_node",
        "subscriptions::legacy::tests::live_same_feed_refresh_keeps_upgraded_selectors_and_distinct_choices",
        "backup::tests::live_import_v041_profile",
        "updater::tests::slow_transfer_resumes_without_losing_prefix",
    ),
}
# Each service owns one process-wide session. Run the integration binaries separately.
SERVICE = {
    "mobile_session": "compose_session",
    "mobile_network": "mobile_network",
    "mobile_dns": "mobile_dns",
    "mobile_routing": "mobile_routing",
    "mobile_providers": "mobile_providers",
    "mobile_probes": "mobile_probes",
    "mobile_document": "mobile_document",
    "mobile_check": "mobile_check",
    "mobile_enhance": "mobile_enhance",
    "mobile_nodes": "mobile_nodes",
    "mobile_library": "mobile_library",
    "mobile_options": "mobile_options",
}


def check_local_files(exe: Path, locks: Path) -> None:
    cpu = {"amd64": "x86_64", "arm64": "aarch64"}.get(platform.machine().lower(), platform.machine().lower())
    os_name = {"win32": "pc-windows-msvc.exe", "linux": "unknown-linux-gnu", "darwin": "apple-darwin"}.get(sys.platform)
    if not os_name or cpu not in ("x86_64", "aarch64"):
        raise SystemExit("Unsupported Concord test host")
    entries = (locks / "concord.lock").read_text(encoding="utf-8").splitlines()[1:]
    matches = [row.split() for row in entries if row.split() and row.split()[0].endswith(f"-{cpu}-{os_name}")]
    if len(matches) != 1 or len(matches[0]) != 2:
        raise SystemExit("Expected one pinned Concord for this host")
    geo = [row.split() for row in (locks / "geodata.lock").read_text(encoding="utf-8").splitlines() if row.strip()]
    if len(geo) != 2 or {row[0] for row in geo} != {"Country.mmdb", "GeoSite.dat"}:
        raise SystemExit("Incomplete geodata.lock")
    for path, digest in [(exe, matches[0][1]), *((exe.parent / name, sha) for name, sha in geo)]:
        with path.open("rb") as stream:
            if hashlib.file_digest(stream, "sha256").hexdigest() != digest:
                raise SystemExit(f"Digest mismatch for local {path.name}")


def plan(suite: str | list[str]):
    # Walk the allowlist once. Overlapping --suite selections never repeat a case.
    selected = {suite} if isinstance(suite, str) else set(suite)
    for name, cases in LOCAL.items():
        if "all" in selected or name in selected:
            yield name, ["-p", "clashlite", "--lib"], cases
    for binary, case in SERVICE.items():
        if "all" in selected or "service" in selected or binary in selected:
            yield binary, ["-p", "clashlite-android-ffi", "--test", binary], (case,)


def verified(output: str, cases: tuple[str, ...]) -> bool:
    passed = re.findall(r"^test ([\w:]+) \.\.\. ok\s*$", output, re.MULTILINE)
    return bool(cases) and sorted(passed) == sorted(cases) and (
        f"test result: ok. {len(cases)} passed; 0 failed; 0 ignored;" in output
    )


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--concord", required=True, type=Path, help="Pinned local executable beside both Geo files")
    parser.add_argument("--suite", choices=(*LOCAL, *SERVICE, "service", "all"), action="append",
                        help="Run a named group or Android service binary. Repeat to combine groups. Default: all.")
    args = parser.parse_args()
    exe = args.concord.resolve(strict=True)
    check_local_files(exe, ROOT / "scripts")
    env = {k: v for k, v in os.environ.items() if not k.upper().startswith("CLASHLITE_TEST_")}
    env.update(CLASHLITE_TEST_EXE=str(exe), CARGO_NET_OFFLINE="true")
    results = []
    for label, target, cases in plan(args.suite or "all"):
        print(f"==> {label} ({len(cases)} local tests)", flush=True)
        run = subprocess.run(["cargo", "test", "--offline", "--locked", *target, "--", "--exact", "--ignored",
                              "--test-threads=1", "--color", "never", *cases],
                             cwd=ROOT, env=env, text=True, encoding="utf-8", errors="replace",
                             stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        print(run.stdout, flush=True)
        results.append((label, run.returncode == 0 and verified(run.stdout, cases)))
    for name, ok in results:
        print(f"{name} {'PASS' if ok else 'FAIL'}")
    return 0 if results and all(ok for _, ok in results) else 1


if __name__ == "__main__":
    raise SystemExit(main())
