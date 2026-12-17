"""Benchmark a running local HTTP CONNECT proxy. No proxy settings are changed."""
import json
import socket
import sys
import threading
import time

host = "127.0.0.1"
proxy = host, int(sys.argv[1])
block = bytes(65536)
server = socket.socket()
server.bind((host, 0))
server.listen()
target = "%s:%d" % server.getsockname()
header = f"CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n\r\n".encode()


def serve():
    while True:
        conn, _ = server.accept()
        with conn:
            conn.settimeout(5)
            if conn.recv(1) == b"s":
                conn.sendall(block[:1024])
            else:
                for _ in range(1024):
                    conn.sendall(block)


def trial(small):
    start = time.perf_counter()
    with socket.create_connection(proxy, 5) as conn:
        conn.sendall(header)
        buf = b""
        while b"\r\n\r\n" not in buf:
            part = conn.recv(4096)
            if not part or len(buf) > 8192:
                raise IOError("CONNECT failed")
            buf += part
        if buf.split()[1] != b"200":
            raise IOError("CONNECT rejected")
        conn.sendall(b"s" if small else b"b")
        remaining = 1024 if small else 64 * 1024**2
        while remaining:
            part = conn.recv(min(remaining, 262144))
            if not part:
                raise IOError("short response")
            remaining -= len(part)
        elapsed = time.perf_counter() - start
        return elapsed * 1000 if small else 64 / elapsed


threading.Thread(target=serve, daemon=True).start()
for _ in range(5):
    trial(True)
print(json.dumps({"ms": [trial(True) for _ in range(150)],
                  "MiBps": [trial(False) for _ in range(5)]}))
