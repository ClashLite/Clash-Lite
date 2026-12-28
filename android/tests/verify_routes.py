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


def verify(exe, which, use_app, prefix=""):
    with build_opener(ProxyHandler({})).open(f"http://127.0.0.1:19280/{prefix}{which}.yaml", timeout=4) as f:
        profile = f.read().decode()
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
            for name in ("one.test", "two.test", "direct.test"):
                port = 19283 if name == "direct.test" else 443
                ip = name if prefix else lookup(dns, name)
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
                        if reply != bytes([expected]):
                            raise AssertionError((which, name, use_app, reply))
                        route = "app" if use_app else "site"
                        print(prefix + which, name, "direct" if name == "direct.test" else route, expected, flush=True)
        finally:
            proc.terminate()
            proc.wait(timeout=10)


if __name__ == "__main__":
    with servers():
        for prefix in ("", "sub-", "set-"):
            for which in ("a", "b"):
                for app in (False, True):
                    verify(Path(sys.argv[1]).resolve(strict=True), which, app, prefix)
