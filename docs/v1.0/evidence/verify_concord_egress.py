"""只验证 Windows x64 Concord v0.1.1+5 的本机出站决策。

在 PowerShell 用 python -B .\verify_concord_egress.py 运行。仅创建临时目录和
独立测试进程，所有目标和监听均为回环，不使用用户订阅、TUN 或系统代理。
返回 0 表示与记录的旧版本行为一致，不能解释为防泄漏验收通过。
"""
import contextlib
import hashlib
import http.client
import json
import os
from pathlib import Path
import secrets
import socket
import struct
import subprocess
import sys
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor

PIN = "55320193243ca14d679abca1e45eee15a535f138e9f09c0d11188351cc70144d"
LO = "127.0.0.1"
D = "MATCH,DIRECT"
R = "MATCH,REJECT"
U = "NETWORK,UDP,OnlyTCP"
A = "PROCESS-NAME,python.exe,Chosen"
AR = "PROCESS-NAME,python.exe,REJECT"
# last three fields: target family, isolated mode, expected observation
CASES = [
    ("U01", [R], 4, "rule", "silent"),
    ("U02", [D], 4, "rule", "DIRECT"),
    ("U03", [U, D], 4, "rule", "DIRECT"),
    ("U04", [A, D], 4, "rule", "DIRECT"),
    ("U05", [U, R], 4, "rule", "silent"),
    ("U06", [U], 4, "rule", "DIRECT"),
    ("U07", ["NETWORK,UDP,Chosen", D], 6, "rule", "DIRECT"),
    ("U08", [AR, D], 4, "rule", "silent"),
    ("U09", [A, AR, D], 4, "rule", "silent"),
    ("U10", ["NETWORK,UDP,Socks", D], 4, "rule", "node_pending"),
    ("U11", ["NETWORK,UDP,Chosen", D], 4, "rule", "DIRECT"),
    ("U12", [U, "IP-CIDR,127.0.0.1/32,REJECT,no-resolve", D], 4, "rule", "silent"),
    ("U13", [R], 4, "direct", "DIRECT"),
    ("U14", [D], 4, "global", "silent"),
    ("U15", [A], 4, "rule", "DIRECT"),
    ("U16", [A, D], 6, "rule", "DIRECT"),
    ("U17", [A, AR, D], 6, "rule", "silent"),
    ("U18", ["PROCESS-NAME,other-probe.exe,REJECT", D], 6, "rule", "DIRECT"),
    ("U19", [A, R], 4, "empty", "COMPATIBLE"),
    ("U20", [A, R], 4, "empty_reject", "silent"),
    ("U21", [A, R], 6, "empty", "COMPATIBLE"),
    ("U22", [A, R], 6, "empty_reject", "silent"),
    ("T01", [D], 4, "rule", "DIRECT"),
    ("T02", [R], 4, "rule", "silent"),
    ("T03", [A, D], 4, "rule", "node_pending"),
    ("T04", [A, R], 4, "empty", "COMPATIBLE"),
    ("T05", [A, R], 4, "empty_reject", "silent"),
    ("T06", [A, R], 6, "empty", "COMPATIBLE"),
    ("T07", [A, R], 6, "empty_reject", "silent"),
    ("U23", [A, R], 4, "echo", "node_echo"),
    ("U24", [A, R], 6, "echo", "node_echo"),
]


def check(ok, message):
    if not ok:
        raise RuntimeError(message)


def listen(stack, v6=False, udp=False):
    family = socket.AF_INET6 if v6 else socket.AF_INET
    kind = socket.SOCK_DGRAM if udp else socket.SOCK_STREAM
    sock = stack.enter_context(socket.socket(family, kind))
    sock.setsockopt(socket.SOL_SOCKET, socket.SO_EXCLUSIVEADDRUSE, 1)
    sock.bind(("::1" if v6 else LO, 0))
    if not udp:
        sock.listen(3)
    sock.settimeout(0.9)
    return sock


def read(sock, n):
    data = bytearray()
    while len(data) < n:
        part = sock.recv(n - len(data))
        check(part, "unexpected EOF")
        data += part
    return bytes(data)


def echo_node(server, address, marker):
    # A local SOCKS5 server. Verify and echo the single datagram. Never forward it.
    with contextlib.ExitStack() as stack:
        relay = listen(stack, udp=True)
        sock = stack.enter_context(server.accept()[0])
        sock.settimeout(2)
        version, length = read(sock, 2)
        check(version == 5 and 0 in read(sock, length), "bad negotiation")
        sock.sendall(b"\x05\x00")
        request = read(sock, 4)
        check(request[:3] == b"\x05\x03\x00" and request[3] in (1, 4), "bad command")
        read(sock, 6 if request[3] == 1 else 18)
        sock.sendall(b"\x05\x00\x00\x01" + socket.inet_aton(LO)
                     + struct.pack("!H", relay.getsockname()[1]))
        packet, peer = relay.recvfrom(512)
        check(peer[0] == LO and packet == bytes(3) + address + marker, "unexpected datagram")
        relay.sendto(packet, peer)
        # Keep the association alive until the local client has collected its echo.
        try:
            sock.recv(1)
        except (socket.timeout, ConnectionError):
            pass
        return True


def start(binary, root, stack, node, rules, mode, v6):
    mixed, ctl = listen(stack), listen(stack)
    mix, api = mixed.getsockname()[1], ctl.getsockname()[1]
    port = node.getsockname()[1]
    secret = secrets.token_hex(24)
    group = {"name": "Chosen", "type": "select"}
    if mode.startswith("empty"):
        group.update({"include-all-proxies": True, "filter": "^NoSuchTestNode$"})
        if mode == "empty_reject":
            group["empty-fallback"] = "REJECT"
    else:
        group["proxies"] = ["Socks" if mode == "echo" else "OnlyTCP"]
    config = {
        "mode": mode if mode in ("global", "direct") else "rule",
        "bind-address": LO, "allow-lan": False, "mixed-port": mix, "ipv6": v6,
        "external-controller": f"{LO}:{api}", "secret": secret, "log-level": "silent",
        "tun": {"enable": False}, "dns": {"enable": False}, "geo-auto-update": False,
        "find-process-mode": "always", "rules": rules, "proxy-groups": [group],
        "proxies": [
            {"name": "OnlyTCP", "type": "http", "server": LO, "port": port},
            {"name": "Socks", "type": "socks5", "server": LO, "port": port, "udp": True},
        ],
    }
    if mode == "global":
        config["proxy-groups"].append({"name": "GLOBAL", "type": "select", "proxies": ["OnlyTCP"]})
    home = root / "home"
    home.mkdir(parents=True)
    cfg = root / "input.yaml"
    cfg.write_text(json.dumps(config), encoding="utf-8")
    mixed.close()
    ctl.close()
    proc = subprocess.Popen([str(binary), "run", "-d", str(home), "-c", str(cfg)],
                            cwd=root, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
                            stderr=subprocess.DEVNULL, creationflags=subprocess.CREATE_NO_WINDOW)

    def stop():
        if proc.poll() is None:
            proc.terminate()
        proc.wait(timeout=5)

    stack.callback(stop)
    deadline = time.monotonic() + 5
    while True:
        check(proc.poll() is None, "isolated kernel exited during startup")
        try:
            client = socket.create_connection((LO, mix), timeout=0.35)
            break
        except OSError:
            if time.monotonic() > deadline:
                raise
            time.sleep(0.025)
    stack.enter_context(client)
    client.settimeout(2)

    def connections():
        check(proc.poll() is None, "isolated kernel exited unexpectedly")
        with contextlib.closing(http.client.HTTPConnection(LO, api, timeout=2)) as conn:
            conn.request("GET", "/connections", headers={"Authorization": "Bearer " + secret})
            response = conn.getresponse()
            check(response.status == 200, "isolated controller not ready")
            return json.loads(response.read()).get("connections", [])

    connections()
    client.sendall(b"\x05\x01\x00")
    check(read(client, 2) == b"\x05\x00", "SOCKS5 handshake failed")
    return client, connections


def probe(binary, root, name, rules, family, mode):
    udp, v6 = name.startswith("U"), family == 6
    with contextlib.ExitStack() as stack:
        target = listen(stack, v6, udp)
        node = listen(stack)
        ip, port = target.getsockname()[:2]
        addr = bytes([4 if v6 else 1]) + socket.inet_pton(target.family, ip) + struct.pack("!H", port)
        marker = secrets.token_bytes(16)
        control, connections = start(binary, root / name, stack, node, rules, mode, v6)
        future = None
        if mode == "echo":
            pool = stack.enter_context(ThreadPoolExecutor(max_workers=1))
            future = pool.submit(echo_node, node, addr, marker)
        seen, replied = False, False
        if udp:
            control.sendall(b"\x05\x03\x00\x01" + bytes(6))
            check(read(control, 4) == b"\x05\x00\x00\x01", "UDP association failed")
            check(socket.inet_ntoa(read(control, 4)) in (LO, "0.0.0.0"), "non-local relay")
            relay_port = struct.unpack("!H", read(control, 2))[0]
            client = listen(stack, udp=True)
            client.sendto(bytes(3) + addr + marker, (LO, relay_port))
            try:
                data, peer = target.recvfrom(512)
                check(data == marker, "unexpected UDP marker")
                seen = True
                target.sendto(data, peer)
            except socket.timeout:
                pass
            if seen or future:
                replied = client.recvfrom(512)[0].endswith(marker)
        else:
            control.sendall(b"\x05\x01\x00" + addr + marker)
            try:
                peer = stack.enter_context(target.accept()[0])
            except socket.timeout:
                peer = None
            if peer:
                peer.settimeout(1)
                seen = read(peer, len(marker)) == marker
                peer.sendall(marker)
                header = read(control, 4)
                check(header[:2] == b"\x05\x00" and header[3] in (1, 4), "bad TCP reply")
                read(control, 6 if header[3] == 1 else 18)
                replied = read(control, len(marker)) == marker
        rows = [row for row in connections() if int(row["metadata"]["destinationPort"]) == port]
        if future:
            control.close()
            hit = future.result(timeout=3)
        else:
            node.setblocking(False)
            try:
                node.accept()[0].close()
                hit = True
            except BlockingIOError:
                hit = False
        chain = rows[0].get("chains", []) if rows else []
        rule = rows[0].get("rule", "") if rows else ""
        process = rows[0]["metadata"].get("process", "") if rows else ""
        if seen:
            check(replied and not hit and chain and process.lower() == "python.exe", "invalid direct evidence")
            verdict = chain[0]
        elif future:
            check(hit and replied and chain[:1] == ["Socks"], "no verified proxy reply")
            verdict = "node_echo"
        else:
            verdict = "node_pending" if hit else "silent"
        return verdict, seen, replied, hit, ">".join(chain), rule, process


def main():
    check(os.name == "nt" and Path(sys.executable).name.lower() == "python.exe",
          "Run using native Windows python.exe")
    binary = Path(os.environ["LOCALAPPDATA"]) / "Programs" / "Clash Lite" / "concord.exe"
    check(hashlib.sha256(binary.read_bytes()).hexdigest() == PIN,
          "Installed concord.exe differs from the pinned Windows x64 v0.1.1+5. Nothing started.")
    print("id,ipv,mode,observed,expected,destination_received,reply,node_contact,chain,rule,process")
    mismatches = []
    with tempfile.TemporaryDirectory(prefix="concord-loopback-audit-") as tmp:
        for label, rules, family, mode, expected in CASES:
            result, *other = probe(binary, Path(tmp), label, rules, family, mode)
            print(label, family, mode, result, expected, *other, sep=",", flush=True)
            if result != expected:
                mismatches.append(label)
    check(not mismatches, f"Different from the old baseline: {mismatches}")
    print(f"{len(CASES)} observations reproduced. NOT a leak-free certification.", file=sys.stderr)


if __name__ == "__main__":
    main()
