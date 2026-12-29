"""Verify smart policies through Dev's mixed port, independently of app TUN probes."""
import argparse
import re
import socket
import subprocess
import sys

from verify_device import DEV, QA, PACKAGES, device, network_reader

NAMES = ("qa-cn.bilibili.com", "qa-global.google.com")
RUNTIME = r"files/run-[a-zA-Z0-9_-]+/accepted/[a-f0-9]+[.]body"


def validate(rows):
    """Only accept the known test profile with the TCP loopback resolver."""
    lines = rows.splitlines()
    if (lines.count("mixed-port: 7890") != 1 or lines.count("  nameserver:") != 1
            or lines.count("  fallback: null") != 1 or lines.count("  nameserver-policy: null") != 1):
        raise ValueError("unknown proxy or DNS policy")
    start = lines.index("  nameserver:") + 1
    if (len(lines) <= start + 1 or lines[start] != "    - tcp://127.0.0.1:19284"
            or lines[start + 1].startswith("    ")):
        raise ValueError("expected only the fixture resolver")
    for name in NAMES:
        if f"  - DOMAIN,{name},WebExit" not in lines or any(name + ":" in row for row in lines):
            raise ValueError("expected both synthetic rules without hosts overrides")
    if sorted(line.strip() for line in lines if line.startswith("    server:")) != [
            "server: 127.0.0.1", "server: 127.0.0.1"]:
        raise ValueError("expected two loopback servers")
    if sorted(line.strip() for line in lines if line.startswith("    port:")) != [
            "port: 19281", "port: 19282"]:
        raise ValueError("unexpected fixture ports")


def runtime(shell):
    # Inspect only the generated test runtime, never the user's subscriptions.
    pid = shell(f"pidof {DEV}:vpn").strip()
    if not re.fullmatch(r"[1-9]\d{0,8}", pid):
        raise ValueError("no unique Dev service")
    # After an APK replacement an older process may leave a runtime behind.
    # Count every body created since this process started, not just matching ones.
    times = shell(f"run-as {DEV} sh -c 'stat -c %Y /proc/{pid}; stat -c %Y:%n files/run-*/accepted/*.body'").splitlines()
    if not times or not times[0].isdecimal():
        raise ValueError("cannot establish Dev service start time")
    paths = []
    for row in times[1:]:
        stamp, _, path = row.partition(":")
        if not stamp.isdecimal() or not re.fullmatch(RUNTIME, path):
            raise ValueError("invalid runtime list")
        if int(stamp) >= int(times[0]):
            paths.append(path)
    if len(paths) != 1 or not re.fullmatch(RUNTIME, paths[0]):
        raise ValueError("no unique active smart fixture")
    pattern = ("^mixed-port:|^  (nameserver|fallback|nameserver-policy):|^  qa-(cn|global)[.]"
               "|^  - DOMAIN,qa-(cn|global)[.]|^    (server|port):")
    validate(shell(f"run-as {DEV} grep -A2 -E '{pattern}' {paths[0]}"))
    return pid, paths[0]


def probe(port, name):
    if name not in NAMES:
        raise ValueError("unexpected test domain")
    with socket.create_connection(("127.0.0.1", port), 7) as sock, sock.makefile("rb") as stream:
        sock.sendall(f"CONNECT {name}:19283 HTTP/1.1\r\nHost: {name}:19283\r\n\r\n".encode())
        if not re.match(rb"HTTP/1\.[01] 200 ", stream.readline(256)):
            raise ValueError("test proxy rejected the request")
        for _ in range(32):
            header = stream.readline(4096)
            if header == b"\r\n":
                break
            if not header.endswith(b"\r\n"):
                raise ValueError("invalid response")
        else:
            raise ValueError("too many headers")
        sock.sendall(b"A")
        result = stream.read(1)
        if not result or result[0] not in (90, 91, 92):
            raise ValueError("no fixture reply")
        return result[0]


def check(call, selected, expected):
    def shell(command):
        return call("shell", command)

    network = network_reader(shell, [QA + name for name in selected])
    initial = network()
    path = runtime(shell)
    mappings = [row.split()[-2:] for row in call("reverse", "--list").splitlines()]
    for port in range(19281, 19285):
        if [f"tcp:{port}"] * 2 not in mappings:
            raise ValueError("missing QA reverse mapping")
    forwarded = call("forward", "tcp:0", "tcp:7890").strip()
    if not re.fullmatch(r"[1-9]\d{0,4}", forwarded) or int(forwarded) > 65535:
        raise ValueError("cannot establish a temporary port")
    try:
        replies = []
        for name in NAMES:
            if network() != initial or runtime(shell) != path:
                raise ValueError("Dev network or active profile changed")
            replies.append(probe(int(forwarded), name))
        if network() != initial or runtime(shell) != path:
            raise ValueError("Dev network or active profile changed")
        if replies != list(expected):
            raise ValueError(f"unexpected replies {replies}")
        return f"PASS mixed-port smart network={initial} cn={replies[0]} global={replies[1]}"
    finally:
        call("forward", "--remove", "tcp:" + forwarded)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--serial", required=True)
    parser.add_argument("--alpha-only", action="store_true")
    parser.add_argument("cn", type=int, choices=(90, 91, 92))
    parser.add_argument("international", type=int, choices=(90, 91, 92))
    args = parser.parse_args()
    try:
        print(check(device(args.serial), ("alpha",) if args.alpha_only else PACKAGES,
                    (args.cn, args.international)))
    except (ValueError, OSError, subprocess.TimeoutExpired) as error:
        sys.exit("FAIL " + (str(error) if isinstance(error, ValueError) else "device or fixture unavailable"))


if __name__ == "__main__":
    main()
