"""Offline Concord integration test. Requires Linux user namespaces, iproute2, GNOME GIO, OpenSSL and /dev/net/tun."""
import contextlib
import http.client
import json
import os
from pathlib import Path
import socket
import struct
import ssl
import subprocess
import sys
import tempfile
import threading
import time

V6 = "2001:db8:2::2"
SERVER = """
import http.server, socket
class Handler(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(self.client_address[0].encode())
    def log_message(self, *unused):
        pass
class Server(http.server.HTTPServer):
    address_family = socket.AF_INET6
server = Server(('::', 0), Handler)
print(server.server_port, flush=True)
server.serve_forever()
"""


def ip(*args):
    return subprocess.check_output(["ip", *args], text=True, timeout=5)


@contextlib.contextmanager
def private_peer():
    assert [name for _, name in socket.if_nameindex()] == ["lo"]
    ip("link", "set", "lo", "up")
    ip("link", "add", "client0", "type", "veth", "peer", "name", "peer0")
    with subprocess.Popen(["unshare", "-n", sys.executable, "-c", SERVER],
                          stdout=subprocess.PIPE, text=True) as peer:
        try:
            port = int(peer.stdout.readline())
            ip("link", "set", "peer0", "netns", str(peer.pid))
            def remote(*args):
                subprocess.run(["nsenter", "-t", str(peer.pid), "-n", "ip", *args],
                               check=True, timeout=5)

            remote("link", "set", "lo", "up")
            remote("link", "set", "peer0", "up")
            remote("addr", "add", "198.51.100.2/24", "dev", "peer0")
            remote("addr", "add", "2001:db8:1::2/64", "dev", "peer0", "nodad")
            remote("addr", "add", V6 + "/128", "dev", "lo", "nodad")
            ip("link", "set", "client0", "up")
            ip("addr", "add", "198.51.100.1/24", "dev", "client0")
            ip("addr", "add", "2001:db8:1::1/64", "dev", "client0", "nodad")
            ip("route", "add", "default", "via", "198.51.100.2")
            ip("-6", "route", "add", "default", "via", "2001:db8:1::2")
            yield port
        finally:
            peer.terminate()


def make_tls(folder):
    def openssl(*args):
        subprocess.run(["openssl", *args], cwd=folder, check=True, stderr=subprocess.PIPE)
    openssl("req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", "ca.key",
            "-out", "ca.pem", "-subj", "/CN=Temporary DNS CA", "-days", "1")
    openssl("req", "-newkey", "rsa:2048", "-nodes", "-keyout", "test.key",
            "-out", "test.csr", "-subj", "/CN=127.0.0.1")
    Path(folder, "ext").write_text("subjectAltName=IP:127.0.0.1\nextendedKeyUsage=serverAuth\n")
    openssl("x509", "-req", "-in", "test.csr", "-CA", "ca.pem", "-CAkey", "ca.key",
            "-CAcreateserial", "-out", "test.pem", "-days", "1", "-extfile", "ext")
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(Path(folder, "test.pem"), Path(folder, "test.key"))
    return context


def doh_query(reader, conn, seen):
    import base64
    import urllib.parse
    request = reader.readline()
    if not request:
        return
    method, path, _ = request.decode("ascii").split()
    headers = http.client.parse_headers(reader)
    if method == "GET":
        raw = urllib.parse.parse_qs(urllib.parse.urlsplit(path).query)["dns"][0]
        buf = base64.urlsafe_b64decode(raw + "===")
    else:
        buf = reader.read(int(headers["Content-Length"]))
    reply = answer_for(buf, seen)
    conn.sendall(b"HTTP/1.1 200 OK\r\nContent-Type: application/dns-message\r\n"
                 + f"Content-Length: {len(reply)}\r\nConnection: close\r\n\r\n".encode() + reply)


def tls_dns(sock, context, seen, doh):
    def handle(stream):
        try:
            with context.wrap_socket(stream, server_side=True) as conn, conn.makefile("rb") as reader:
                if doh:
                    doh_query(reader, conn, seen)
                    return
                while header := reader.read(2):
                    buf = reader.read(int.from_bytes(header, "big"))
                    reply = answer_for(buf, seen)
                    conn.sendall(len(reply).to_bytes(2, "big") + reply)
        except OSError:
            pass
    while True:
        try:
            stream, _ = sock.accept()
        except OSError:
            return
        threading.Thread(target=handle, args=(stream,), daemon=True).start()


def resolve(sock, seen):
    while True:
        try:
            buf, addr = sock.recvfrom(4096)
        except OSError:
            return
        sock.sendto(answer_for(buf, seen), addr)


def answer_for(buf, seen):
    name = buf[13:13 + buf[12]]
    seen.add(name)
    end = buf.index(b"\0", 12) + 5
    missing = name.startswith(b"missing")
    answer = not missing and buf[end - 3] == 1
    packet = buf[:2] + bytes([0x81, 0x83 if missing else 0x80, 0, 1, 0, int(answer), 0, 0, 0, 0])
    packet += buf[12:end]
    if answer:
        packet += bytes([192, 12, 0, 1, 0, 1, 0, 0, 0, 10, 0, 4, 198, 51, 100, 2])
    return packet


def dns_check(name, seen):
    label = name.encode()
    packet = struct.pack("!6H", 121, 256, 1, 0, 0, 0)
    packet += bytes([len(label)]) + label + b"\x05probe\x04test\0\0\1\0\1"
    with socket.socket(type=socket.SOCK_DGRAM) as client:
        client.settimeout(4)
        client.connect(("192.0.2.53", 53))
        client.send(packet)
        reply = client.recv(4096)
        assert label in seen and reply[:2] == packet[:2]
        if name.startswith("missing"):
            assert reply[3] & 15 == 3 and reply[6:8] == b"\0\0"
        else:
            assert reply[3] & 15 == 0 and socket.inet_aton("198.51.100.2") in reply


def get(host, port, proxy=None):
    dest = ("127.0.0.1", proxy) if proxy else (host, port)
    url_host = f"[{host}]" if ":" in host else host
    with contextlib.closing(http.client.HTTPConnection(*dest, timeout=5)) as conn:
        conn.request("GET", f"http://{url_host}:{port}/" if proxy else "/")
        response = conn.getresponse()
        return response.status, response.read()


def desktop_proxy(folder, mixed, enabled):
    # A fresh process reads the private GNOME keyfile, without shell proxy overrides.
    env = dict(HOME=folder, PATH="/usr/bin:/bin", XDG_CONFIG_HOME=folder,
               XDG_CURRENT_DESKTOP="GNOME", GSETTINGS_BACKEND="keyfile",
               GIO_USE_PROXY_RESOLVER="gnome")
    for section, key, value in [(".http", "host", "127.0.0.1"), (".http", "port", str(mixed)),
                                 ("", "mode", "manual" if enabled else "none")]:
        subprocess.run(["gsettings", "set", "org.gnome.system.proxy" + section, key, value],
                       env=env, check=True, timeout=5)
    lookup = ("from gi.repository import Gio; "
              "print(Gio.ProxyResolver.get_default().lookup('http://proxy.probe.test', None)[0])")
    addr = subprocess.check_output(["/usr/bin/python3", "-c", lookup], env=env,
                                   text=True, timeout=5).strip()
    if enabled:
        assert addr == f"http://127.0.0.1:{mixed}", addr
        return int(addr.rsplit(":", 1)[1])
    assert addr == "direct://", addr


def proxy_check(name, port, proxy, seen):
    assert get(name + ".probe.test", port, proxy) == (200, b"::ffff:198.51.100.1")
    assert name.encode() in seen
    failed = "missing" + name
    try:
        status, _ = get(failed + ".probe.test", port, proxy)
        assert status >= 400
    except (http.client.RemoteDisconnected, ConnectionResetError):
        pass
    assert failed.encode() in seen


def api(port, enabled=None):
    with contextlib.closing(http.client.HTTPConnection("127.0.0.1", port, timeout=5)) as conn:
        body = None if enabled is None else json.dumps({
            "tun": {"enable": enabled, "device": "ClashLite", "auto-route": True}})
        conn.request("GET" if body is None else "PATCH", "/configs", body,
                     {"Authorization": "Bearer synthetic", "Content-Type": "application/json"})
        result = conn.getresponse()
        assert result.status in (200, 204), result.status
        return json.loads(result.read())["tun"] if body is None else None


def reserve(kind=socket.SOCK_STREAM):
    s = socket.socket(type=kind)
    s.bind(("127.0.0.1", 0))
    return s


def check(core, folder, peer, resolver, tls, doh):
    seen = set()
    plain = set()
    threading.Thread(target=resolve, args=(resolver, plain), daemon=True).start()
    tls.listen()
    threading.Thread(target=tls_dns, args=(tls, make_tls(folder), seen, doh), daemon=True).start()
    encrypted = "tls://127.0.0.1:" + str(tls.getsockname()[1])
    if doh:
        encrypted = f"https://127.0.0.1:{tls.getsockname()[1]}/dns-query"
    target = "127.0.0.1:" + str(resolver.getsockname()[1])
    source = get(V6, peer)
    assert source == (200, b"2001:db8:1::1")
    with reserve() as control, reserve() as proxy:
        port, mixed = control.getsockname()[1], proxy.getsockname()[1]
        config = {
            "mixed-port": mixed, "external-controller": f"127.0.0.1:{port}",
            "secret": "synthetic", "mode": "rule", "ipv6": True,
            "rules": [f"IP-CIDR6,{V6}/128,DIRECT,no-resolve", "DOMAIN-SUFFIX,probe.test,DIRECT", "DOMAIN-SUFFIX,corp.test,DIRECT", "MATCH,REJECT"],
            "dns": {"enable": True, "nameserver": [encrypted], "nameserver-policy": {"+.corp.test": [target]}},
            "tun": {"enable": False, "dns-hijack": ["any:53"]},
        }
        path = Path(folder) / "test.yaml"
        path.write_text(json.dumps(config), encoding="utf8")
    with subprocess.Popen([*core, "run", "-d", folder, "-c", str(path)], cwd=folder,
                          env=dict(os.environ, SSL_CERT_FILE=folder + "/ca.pem"),
                          stdout=subprocess.DEVNULL) as proc:
        try:
            for _ in range(60):
                try:
                    api(port)
                    break
                except ConnectionRefusedError:
                    time.sleep(0.1)
            proxy_check("proxy", peer, desktop_proxy(folder, mixed, True), seen)
            assert get(V6, peer, mixed) == source
            print("HTTP proxy: DNS success, failure and IPv6 direct rule passed")
            desktop_proxy(folder, mixed, False)
            api(port, True)
            assert api(port)["enable"]
            assert "dev ClashLite" in ip("-6", "route", "get", V6)
            assert "dev ClashLite" in ip("route", "get", "192.0.2.53")
            dns_check("good", seen)
            dns_check("missing", seen)
            assert get(V6, peer) == source
            proxy_check("dual", peer, desktop_proxy(folder, mixed, True), seen)
            assert get("internal.corp.test", peer, mixed)[0] == 200
            assert plain == {b"internal"} and b"internal" not in seen
            assert get(V6, peer, mixed) == source
            print("TUN and HTTP proxy together: split DNS and IPv6 passed")
            desktop_proxy(folder, mixed, False)
            api(port, False)
            assert not api(port)["enable"]
            assert "dev client0" in ip("-6", "route", "get", V6)
            assert "dev client0" in ip("route", "get", "192.0.2.53")
            assert get(V6, peer) == source
            print("Original IPv4 and IPv6 routes restored")
        finally:
            proc.terminate()


if __name__ == "__main__":
    if sys.platform != "linux" or not __debug__:
        raise SystemExit("Requires Linux with assertions enabled")
    if len(sys.argv) < 2:
        raise SystemExit("Usage: python3 scripts/test_linux_egress.py target/debug/concord")
    if sys.argv[1] != "--isolated":
        os.environ.update(ORIG_NET=os.readlink("/proc/self/ns/net"), ORIG_MNT=os.readlink("/proc/self/ns/mnt"))
        os.execvp("unshare", ["unshare", "-Urnm", sys.executable, __file__, "--isolated", *sys.argv[1:]])
    assert os.readlink("/proc/self/ns/net") != os.environ["ORIG_NET"]
    assert os.readlink("/proc/self/ns/mnt") != os.environ["ORIG_MNT"]
    assert [name for _, name in socket.if_nameindex()] == ["lo"]
    subprocess.run(["mount", "-t", "tmpfs", "tmpfs", "/run"], check=True)
    core = [str(Path(x).resolve()) if not x.startswith("-") else x for x in sys.argv[2:]]
    with private_peer() as server:
        for doh in (False, True):
            print("Testing DoH" if doh else "Testing DoT")
            with tempfile.TemporaryDirectory() as tmp, reserve(socket.SOCK_DGRAM) as dns, reserve() as tls:
                check(core, tmp, server, dns, tls, doh)
