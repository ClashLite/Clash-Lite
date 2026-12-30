"""Assert replies from the two Android QA packages. Never installs or starts a VPN."""
import argparse
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import time

DEV = "app.clashlite.android"
QA = "app.clashlite.qa."
PACKAGES = ("alpha", "beta")
TWINS = ("twinone", "twintwo")
HOSTS = {
    "routes": ("one.test", "two.test", "direct.test"),
    "first": ("one.test",),
    "traffic": ("one.test",),
    "resolver": ("resolver.home.arpa",),
}
HOSTS["dual"] = (*HOSTS["routes"], "192.0.2.123", "2001:db8::123")
MARKS = {"90": "reply=90", "91": "reply=91", "92": "reply=92",
         "bulk": "sent=2097152 received=2097152",
         "v4": "A=true AAAA=false", "dual": "A=true AAAA=true"}


def scope(dump, owner, uids):
    """Reject missing, ambiguous, non-Dev and unexpectedly broad VPN scopes."""
    lines = [line for line in dump.splitlines() if "ni{VPN CONNECTED" in line]
    if len(lines) != 1 or f"VPN:{DEV}" + "}" not in lines[0]:
        raise ValueError("expected exactly one connected Dev VPN")
    entry = lines[0]
    number = re.search(r"network\{(\d+)}", entry)
    owner_uid = re.search(r"\bOwnerUid:\s*(\d+)\b", entry)
    ranges = re.search(r"\bUids?:\s*<\{([^}]+)}>", entry)
    if not (number and owner_uid and ranges and uids) or int(owner_uid[1]) != owner:
        raise ValueError("missing network, owner or explicit app scope")
    # The OS may also include each SDK sandbox (app UID + 10000).
    allowed = set(uids) | {uid + 10000 for uid in uids}
    actual = set()
    for part in ranges[1].split(","):
        pair = re.fullmatch(r"\s*(\d+)(?:-(\d+))?\s*", part)
        if not pair:
            raise ValueError("unsupported UID list")
        first, last = int(pair[1]), int(pair[2] or pair[1])
        if not 0 <= last - first < len(allowed):
            raise ValueError("unexpected UID range")
        actual.update(range(first, last + 1))
    if not set(uids) <= actual <= allowed:
        raise ValueError("VPN does not match the selected QA packages")
    return number[1]


def parse(check, spec):
    if spec == "bypass":
        return {}
    keys = HOSTS[check]
    values = spec.split(",")
    choices = {"resolver": ("v4", "dual"), "traffic": ("bulk",)}.get(
        check, ("90", "91", "92", "closed"))
    if len(keys) != len(values) or any(v not in choices for v in values):
        raise ValueError("expected a marker per fixture host")
    return dict(zip(keys, values))


def verify(package, expected, output):
    """Use only runner progress events, never cached logcat or a repeated result bundle."""
    prefix = "INSTRUMENTATION_STATUS: observation="
    events = [line[len(prefix):] for line in output.splitlines() if line.startswith(prefix)]
    if re.findall(r"^INSTRUMENTATION_CODE: (.*)$", output, re.M) != ["-1"]:
        raise ValueError(f"{package}: runner did not finish successfully")
    return verify_events(package, expected, events)


def verify_events(package, expected, events):
    identity = QA + package + " "
    if not expected:
        if events != [identity + "bypass"]:
            raise ValueError(f"{package}: not bypassed")
        return ["bypass"]
    if len(events) != len(expected):
        raise ValueError(f"{package}: unexpected observation count")
    result = []
    for event, (host, mark) in zip(events, expected.items()):
        if not event.startswith(identity + host + " "):
            raise ValueError(f"{package}: wrong identity or missing {host}")
        observed = event[len(identity + host + " "):]
        if mark == "closed":
            ok = observed == "closed" or re.fullmatch(
                r"(?:connect|reply) (?:ConnectException|SocketException) same VPN", observed)
        else:
            ok = observed == MARKS[mark]
        if not ok:
            # Do not print untrusted errors returned by the OS or another app.
            safe = ("closed", "dns UnknownHostException same VPN", "VPN changed", "bypass",
                    "unexpected answer", "no fixture address or VPN changed",
                    "connect ConnectException same VPN", "reply SocketTimeoutException same VPN")
            outcome = observed if observed in MARKS.values() or observed in safe else "invalid/missing"
            raise ValueError(f"{package} {host}: expected {mark}, received {outcome}")
        result.append(host + "=" + mark)
    return result


def foreground(shell, package, check, expected, timeout=24):
    """One foreground cold launch, no request retries or fallback to earlier log entries."""
    if package not in PACKAGES or check not in ("routes", "dual", "resolver"):
        raise ValueError("check is unavailable from the QA activity")
    name = QA + package
    flag = "" if check == "routes" else f" --ez {check} true"
    started = shell("date +%s.%3N").strip()
    if not re.fullmatch(r"\d{10}\.\d{3}", started):
        raise ValueError("cannot establish the device start time")
    launch = shell(f"am start -S -W -n {name}/qa.fixture.RouteProbe --ez probe true{flag}")
    if not re.search(r"^Status: ok$", launch, re.M):
        raise ValueError("QA activity did not launch")
    pid = shell("pidof " + name).strip()
    if not re.fullmatch(r"[1-9]\d{0,8}", pid):
        raise ValueError("no unique QA process")
    end = time.monotonic() + timeout
    while True:
        # Poll the fixed probe tag; never reissue the request when data is missing.
        log = shell(f"logcat -d -v raw -T {started} --pid={pid} -s ClashRouteQA:I")
        events = [row for row in log.splitlines() if row.startswith(QA)]
        if len(events) >= max(1, len(expected)) or time.monotonic() >= end:
            return verify_events(package, expected, events)
        time.sleep(0.25)


def network_reader(shell, selected, *, shared_uid=False):
    ids = {}
    packages = TWINS if shared_uid else PACKAGES
    for pkg in (DEV, *(QA + p for p in packages)):
        listing = shell(f"pm list packages -U --user 0 {pkg}")
        matches = re.findall(r"^package:" + re.escape(pkg) + r"\s+uid:(\d+)\s*$", listing, re.M)
        if len(matches) != 1:
            raise ValueError(f"cannot identify {pkg}")
        ids[pkg] = int(matches[0])
    if any(not 10000 <= uid < 20000 for uid in ids.values()):
        raise ValueError("expected user 0 app UIDs")
    if shared_uid:
        pair = {QA + item for item in TWINS}
        uid, other = (ids[QA + item] for item in TWINS)
        if set(selected) != pair or uid != other or uid == ids[DEV]:
            raise ValueError("the QA pair must share one UID, separate from the owner")
        # Never assume the shared UID is limited to the two expected test packages.
        listing = shell(f"pm list packages --user 0 --uid {uid}")
        # Some package managers imply -U for --uid. Accept only our verified
        # UID as a suffix and reject a duplicate row or any extra package.
        rows = [row.removesuffix(f" uid:{uid}") for row in listing.splitlines()]
        if len(rows) != len(pair) or set(rows) != {"package:" + pkg for pkg in pair}:
            raise ValueError("unexpected packages in QA UID")
    elif len(set(ids.values())) != 3:
        raise ValueError("expected independent user 0 package UIDs")

    def network():
        return scope(shell("dumpsys connectivity | grep 'ni{VPN CONNECTED'"),
                     ids[DEV], [ids[p] for p in selected])

    return network


def run(shell, check, specs, *, activity=False, shared_uid=False):
    if check not in HOSTS or len(specs) != 2 or (activity and shared_uid):
        raise ValueError("expected two package results for a supported probe")
    packages = TWINS if shared_uid else PACKAGES
    expected = {name: parse(check, spec) for name, spec in zip(packages, specs)}
    selected = [QA + name for name, exp in expected.items() if exp]
    if not selected:
        raise ValueError("at least one QA app must be included")
    network = network_reader(shell, selected, shared_uid=shared_uid)
    initial = network()
    rows = []
    for name, wanted in expected.items():
        if activity:
            observations = foreground(shell, name, check, wanted)
        else:
            output = shell(f"am instrument -w -r -e check {check} {QA}{name}/qa.fixture.ProbeRunner")
            observations = verify(name, wanted, output)
        rows.append(f"{name} " + " ".join(observations))
        if network() != initial:
            raise ValueError("VPN changed while testing")
    source = " foreground" if activity else ""
    return [f"PASS {check} network={initial}{source}", *rows]


def device(serial):
    sdk = os.environ.get("ANDROID_HOME") or os.environ.get("ANDROID_SDK_ROOT")
    adb = shutil.which("adb", path=str(Path(sdk, "platform-tools")) if sdk else None)
    if not adb:
        raise ValueError("set ANDROID_HOME or add platform-tools to PATH")

    def call(*args):
        proc = subprocess.run([adb, "-s", serial, *args], capture_output=True,
                              timeout=60, text=True, encoding="utf-8", errors="replace")
        if proc.returncode:
            raise ValueError("ADB failed, verify the selected device and command")
        return proc.stdout

    return call


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--foreground", action="store_true",
                        help="cold start each dedicated QA activity instead of instrumentation")
    parser.add_argument("--shared-uid", action="store_true",
                        help="expect both members of the isolated QA pair on a single UID")
    parser.add_argument("--serial", required=True)
    parser.add_argument("check", choices=tuple(HOSTS))
    parser.add_argument("alpha", help="comma-separated 90,91,92 or closed; DNS v4 or dual; traffic bulk; or bypass")
    parser.add_argument("beta")
    options = parser.parse_args()
    try:
        call = device(options.serial)
        print(*run(lambda command: call("shell", command), options.check, [options.alpha, options.beta],
                   activity=options.foreground, shared_uid=options.shared_uid), sep="\n")
    except (ValueError, subprocess.TimeoutExpired) as error:
        detail = str(error) if isinstance(error, ValueError) else "command timed out"
        sys.exit("FAIL " + detail)


if __name__ == "__main__":
    main()
