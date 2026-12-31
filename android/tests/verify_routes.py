"""Check the Android QA profiles on a local Concord before running device tests."""
from contextlib import closing
from pathlib import Path
import socket
import subprocess
import sys
import tempfile
import time
from urllib.request import build_opener, ProxyHandler

from route_fixture import servers


def free(kind):
    with closing(socket.socket(socket.AF_INET, kind)) as sock:
        sock.bind(("127.0.0.1", 0))
        return sock.getsockname()[1]


def lookup(port, name):
    query = bytes.fromhex("000101000001000000000000")
    query += b"".join(bytes([len(s)]) + s.encode() for s in name.split("."))
    with closing(socket.socket(socket.AF_INET, socket.SOCK_DGRAM)) as sock:
        sock.settimeout(2)
        sock.sendto(query + b"\0\0\1\0\1", ("127.0.0.1", port))
        reply = sock.recv(2048)
    if reply[:2] != query[:2] or reply[6:8] != b"\0\1" or reply[-4:-2] != bytes([198, 18]):
        raise RuntimeError("Missing synthetic DNS answer")
    return socket.inet_ntoa(reply[-4:])


def verify_resolver():
    with socket.create_connection(("127.0.0.1", 19284), 5) as sock, sock.makefile("rb") as stream:
        for name, kind, expected in (
            ("resolver.home.arpa", 1, "198.51.100.53"), ("resolver.home.arpa", 28, "2001:db8:53::1"),
            ("qa-cn.bilibili.com", 1, "127.0.0.1"), ("qa-global.google.com", 1, "127.0.0.1"),
            ("qa-global.google.com", 28, "::1"), ("resolver.home.arpa", 16, None),
        ):
            query = bytes.fromhex("000101000001000000000000")
            query += b"".join(bytes([len(s)]) + s.encode() for s in name.split("."))
            query += b"\0" + kind.to_bytes(2, "big") + b"\0\1"
            sock.sendall(len(query).to_bytes(2, "big") + query)
            size = int.from_bytes(stream.read(2), "big")
            answer = stream.read(size)
            if not expected:
                if size:
                    raise AssertionError("unexpected resolver response")
                continue
            family = socket.AF_INET if kind == 1 else socket.AF_INET6
            if not answer.startswith(b"\0\1\x81\x80") or not answer.endswith(socket.inet_pton(family, expected)):
                raise AssertionError("wrong answer")


def verify(exe, which, use_app, prefix="", preset=None):
    with build_opener(ProxyHandler({})).open(f"http://127.0.0.1:19280/{prefix}{which}.yaml", timeout=4) as f:
        profile = f.read().decode()
    smart = {"qa-cn.bilibili.com": 91, "qa-global.google.com": 91}
    if prefix == "smart-" and ("nameserver: [tcp://127.0.0.1:19284]" not in profile
                               or any(h + ":" in profile for h in smart)):
        raise AssertionError("smart tests must resolve locally after routing")
    if preset:
        # Use the two actual suffixes, isolating the QA listener from the rest of the preset.
        path = Path(__file__).resolve().parents[2] / "assets/smart" / (preset + ".yaml")
        lines = path.read_text(encoding="utf8").splitlines()
        # Include the real local-network exception. A hosts override otherwise
        # lets the test pass in isolation but silently shadows both smart suffixes.
        local, = [line[2:] for line in lines if line.startswith("- IP-CIDR,127.0.0.0/8,")]
        policies = ["  - " + local]
        for host in smart:
            suffix = "DOMAIN-SUFFIX," + host.split(".", 1)[1] + ","
            rule, = [line[2:] for line in lines if line.startswith("- " + suffix)]
            policy = rule.split(",")[-1]
            smart[host] = {"DIRECT": 92, "PROXY": 90}[policy]
            policies.append("  - " + rule.replace(",PROXY", ",AppExit"))
        if list(smart.values()) != ([92, 90] if preset == "mainland" else [90, 92]):
            raise AssertionError("preset policies changed")
        profile = profile.replace("rules:\n", "rules:\n" + "\n".join(policies) + "\n")
    mixed = free(socket.SOCK_STREAM)
    dns = free(socket.SOCK_DGRAM)
    profile = profile.replace("  enable:", f"  listen: 127.0.0.1:{dns}\n  enable:")
    if use_app:
        profile = profile.replace("app.clashlite.qa.alpha", Path(sys.executable).name)
    temp_root = Path(__file__).resolve().parents[2] / ".local"
    temp_root.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=temp_root) as tmp:
        config = f"mixed-port: {mixed}\nfind-process-mode: always\n" + profile
        Path(tmp, "config.yaml").write_text(config, encoding="utf8")
        proc = subprocess.Popen([exe, "run", "-d", tmp], cwd=tmp, stdout=subprocess.DEVNULL)
        try:
            for _ in range(100):
                if proc.poll() is not None:
                    raise RuntimeError("Concord failed to load the QA profile")
                try:
                    socket.create_connection(("127.0.0.1", mixed), 0.1).close()
                    break
                except OSError:
                    time.sleep(0.05)
            targets = ["one.test", "two.test", "direct.test"]
            if prefix == "dual-":
                targets.extend(["192.0.2.123", "[2001:db8::123]"])
            if prefix == "smart-":
                targets = list(smart)
            for name in targets:
                port = 19283 if name == "direct.test" or name in smart else 443
                ip = lookup(dns, name) if name in smart or (name.endswith(".test") and prefix in ("", "dual-")) else name
                with socket.create_connection(("127.0.0.1", mixed), 5) as sock:
                    sock.sendall(f"CONNECT {ip}:{port} HTTP/1.1\r\nHost: {ip}:{port}\r\n\r\n".encode())
                    with sock.makefile("rb") as stream:
                        if b"200" not in stream.readline(256):
                            raise RuntimeError("Connection refused")
                        while stream.readline(512) not in (b"\r\n", b""):
                            pass
                        sock.sendall(b"A")
                        reply = stream.read(1)
                        expected = 90 if use_app == (which == "a") else 91
                        if name == "direct.test":
                            expected = 92
                        if name in smart:
                            expected = smart[name]
                        if reply != bytes([expected]):
                            raise AssertionError((which, name, use_app, reply))
                        route = "app" if use_app else "site"
                        print(preset or prefix + which, name, "direct" if name == "direct.test" else route, expected, flush=True)
        finally:
            proc.terminate()
            proc.wait(timeout=10)


if __name__ == "__main__":
    with servers():
        verify_resolver()
        for preset in (None, "mainland", "overseas"):
            verify(Path(sys.argv[1]).resolve(strict=True), "a", False, "smart-", preset)
        for prefix in ("", "sub-", "set-", "dual-"):
            for which in ("a", "b"):
                for app in (False, True):
                    verify(Path(sys.argv[1]).resolve(strict=True), which, app, prefix)
