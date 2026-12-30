"""Host-only routing fixture. Serves paired profiles and never forwards a request."""
from contextlib import ExitStack, contextmanager
import json
import re
from pathlib import Path
from socket import create_connection
from ipaddress import ip_address
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from socketserver import BaseRequestHandler, StreamRequestHandler
from threading import Thread
import time


def node_matrix(count):
    """Bounded phone fixture. Only the local marker responders are usable exits."""
    if count not in (12, 120, 1200):
        raise ValueError("unsupported fixture size")
    names = ["AppExit", "WebExit"]
    regions = ("香港", "日本", "新加坡", "美国", "德国", "英国")
    for index in range(count - len(names)):
        suffix = " · Long node name 跨行显示与搜索 0123456789" if index % 7 == 0 else ""
        # A real name may already start with a flag. Display it once but keep
        # the full identifier when selecting it or storing a favorite.
        prefix = "🇯🇵 " if index == 1 and count == 1200 else ""
        names.append(f"{prefix}{regions[index % len(regions)]} QA-{index + 3:04}{suffix}")
    proxies = [{"name": name, "type": "http", "server": "127.0.0.1",
                "port": 19280 if i == 4 else 19281 + i % 2} for i, name in enumerate(names)]
    # Port 19280 refuses probe requests. One timeout should be filterable after a test.
    primary = ["WebExit", "AppExit", *names[2:]]
    probe = {"url": "http://www.msftconnecttest.com/connecttest.txt", "interval": 3600, "lazy": True}
    groups = [
        {"name": "Balance", "type": "load-balance", "proxies": names[:2], **probe},
        {"name": "Proxy", "type": "select", "proxies": primary},
        {"name": "Auto", "type": "url-test", "proxies": names[:2], **probe},
        {"name": "Fallback", "type": "fallback", "proxies": names[:2], **probe},
        {"name": "🌐 Proxy", "type": "select", "proxies": names[:2]},
        {"name": "🌍 自动选择 · 长分组", "type": "url-test", "proxies": names[:2], **probe},
    ]
    heads, tail = profile(False, "select").decode().split("proxies:\n", 1)
    rules = tail.split("\nrules:\n", 1)[1]
    return (heads + "proxies: " + json.dumps(proxies, ensure_ascii=False) + "\nproxy-groups: "
            + json.dumps(groups, ensure_ascii=False) + "\nrules:\n" + rules).encode()


def profile(swap, layout="plain"):
    app, web = ("WebExit", "AppExit") if swap else ("AppExit", "WebExit")
    if layout == "match":
        # A minimal subscription without DNS, UDP support or domain conditions.
        # The device still needs to resolve fresh names before making a connection.
        return f"""mode: rule
ipv6: false
proxies:
  - {{name: AppExit, type: http, server: 127.0.0.1, port: 19281}}
  - {{name: WebExit, type: http, server: 127.0.0.1, port: 19282}}
proxy-groups:
  - {{name: Proxy, type: select, proxies: [{web}, {app}]}}
rules:
  - MATCH,Proxy
""".encode()
    match = "PROCESS-NAME,app.clashlite.qa.alpha"
    rule = f"{match},{app}"
    extra = ""
    if layout == "sub":
        extra = f"sub-rules:\n  inner:\n    - {rule}\n"
        rule = "SUB-RULE,(NETWORK,tcp),inner"
    elif layout == "set":
        extra = f"rule-providers:\n  qa:\n    type: inline\n    behavior: classical\n    payload:\n      - {match}\n"
        rule = f"RULE-SET,qa,{app}"
    groups = ""
    if layout == "select":
        # Both labels point only to the two synthetic exits, never an Internet proxy.
        rule = "DOMAIN,one.test,Proxy"
        groups = """  - {name: Auto, type: url-test, proxies: [AppExit, WebExit], url: http://www.msftconnecttest.com/connecttest.txt, interval: 300, lazy: true}
  - {name: Balance, type: load-balance, proxies: [AppExit, WebExit], url: http://www.msftconnecttest.com/connecttest.txt, interval: 300, lazy: true}
"""
    if layout == "smart":
        # Resolve through the fixture DNS only after policy selection. Putting
        # loopback in hosts makes the preset's no-resolve LAN rule win early.
        rule = "DOMAIN,qa-cn.bilibili.com,WebExit\n  - DOMAIN,qa-global.google.com,WebExit"
    literals = ""
    if layout == "dual":
        literals = f"  - IP-CIDR,192.0.2.123/32,{web},no-resolve\n  - IP-CIDR6,2001:db8::123/128,{web},no-resolve\n"
    return f"""mode: rule
ipv6: {"true" if layout == "dual" else "false"}
hosts:
  direct.test: 127.0.0.1
dns:
  enable: {"true" if layout in ("plain", "dual", "select", "smart") else "false"}
  use-hosts: false
  enhanced-mode: fake-ip
  fake-ip-range: 198.18.0.1/16
  fake-ip-filter: [resolver.home.arpa]
  nameserver: [{"tcp://127.0.0.1:19284" if layout == "smart" else "127.0.0.1:19153"}]
proxies:
  - {{name: AppExit, type: http, server: 127.0.0.1, port: 19281}}
  - {{name: WebExit, type: http, server: 127.0.0.1, port: 19282}}
proxy-groups:
  - {{name: Proxy, type: select, proxies: [AppExit, WebExit]}}
{groups}rules:
  - DOMAIN,direct.test,DIRECT
  - {rule}
  - DOMAIN,{"choose.test" if layout == "select" else "one.test"},{web}
  - DOMAIN,two.test,{web}
{literals}  - MATCH,REJECT
{extra}""".encode()


class LocalHandler(BaseHTTPRequestHandler):
    def setup(self):
        super().setup()
        self.connection.settimeout(6)

    def log_message(self, *args):
        pass

    def answer_probe(self):
        port = self.server.server_port
        if port not in (19281, 19282):
            return self.send_error(403)
        time.sleep(0.035 if port == 19281 else 0.32)
        body = b"Microsoft Connect Test"
        self.send_response(200)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)
        print("delay", port, flush=True)

    def do_GET(self):
        if self.path == "http://www.msftconnecttest.com/connecttest.txt":
            return self.answer_probe()
        path = re.fullmatch(r"/(?:(sub|set|dual|select|smart|match)-)?([ab])\.yaml", self.path)
        if self.server.server_port != 19280:
            return self.send_error(404)
        if nodes := re.fullmatch(r"/matrix-(12|120|1200)\.yaml", self.path):
            data = node_matrix(int(nodes[1]))
            print("matrix", nodes[1], flush=True)
        elif self.path in ("/combined.yaml", "/combined-blocked.yaml", "/combined-nodes.yaml", "/combined-sites.yaml"):
            blocked = self.path == "/combined-blocked.yaml"
            name = "combined.yaml.in" if blocked or self.path == "/combined.yaml" else self.path[1:]
            text = Path(__file__).with_name(name).read_text(encoding="utf8").replace("@PORT@", "19280")
            if blocked:
                text = text.replace(", proxy: DIRECT", "")
            data = text.replace("\n", "\r\n").encode()
            print("combined", name, flush=True)
        elif path:
            print("subscription", path[1], path[2], flush=True)
            data = profile(path[2] == "b", path[1] or "plain")
        else:
            return self.send_error(404)
        self.send_response(200)
        self.send_header("Content-Type", "application/yaml")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def answer_chain(self):
        """A closed AppExit → WebExit check. Neither address comes from the caller."""
        self.send_response(200)
        self.end_headers()
        if self.rfile.readline(256).split()[:2] != [b"CONNECT", b"one.test:443"]:
            return
        for _ in range(16):
            line = self.rfile.readline(4096)
            if line == b"\r\n":
                break
            if not line or not line.endswith(b"\r\n"):
                return
        else:
            return
        # Reconstruct the sole legal request instead of relaying any client data.
        with create_connection(("127.0.0.1", 19282), timeout=4) as peer, peer.makefile("rb") as stream:
            peer.sendall(b"CONNECT one.test:443 HTTP/1.0\r\nHost: one.test:443\r\n\r\n")
            if stream.readline(256).split()[1:2] != [b"200"]:
                return
            for _ in range(16):
                if stream.readline(4096) == b"\r\n":
                    break
            else:
                return
            self.send_response(200)
            self.end_headers()
            if self.rfile.read(1) == b"A":
                peer.sendall(b"A")
                if stream.read(1) == bytes([91]):
                    self.wfile.write(bytes([91]))
                    print("chain AppExit WebExit one.test 91", flush=True)

    def do_CONNECT(self):
        marker = {19281: 90, 19282: 91}.get(self.server.server_port)
        if marker == 90 and self.path == "127.0.0.1:19282":
            return self.answer_chain()
        if marker and self.path == "www.msftconnecttest.com:80":
            self.send_response(200)
            self.end_headers()
            if self.rfile.readline(4096).startswith((b"GET /connecttest.txt ", b"HEAD /connecttest.txt ")):
                while line := self.rfile.readline(4096):
                    if line == b"\r\n":
                        return self.answer_probe()
            return
        if not marker or self.path not in (
            "127.0.0.1:19283", "qa-cn.bilibili.com:19283", "qa-global.google.com:19283",
            "direct.test:19283", "choose.test:443", "one.test:443", "two.test:443", "192.0.2.123:443", "[2001:db8::123]:443",
        ):
            return self.send_error(403)
        self.send_response(200)
        self.end_headers()
        request = self.rfile.read(1)
        if request == b"T" and self.path == "one.test:443":
            for index in range(128):
                data = self.rfile.read(16384)
                if data != bytes([index]) * 16384:
                    return
                time.sleep(0.125)
                self.wfile.write(data)
            print("bulk", marker, 128 * 16384, flush=True)
            return
        if request in (b"A", b"H"):
            self.wfile.write(bytes([marker]))
            print(self.path, marker, flush=True)
            if request == b"H":
                try:
                    for _ in range(90):
                        time.sleep(1)
                        self.wfile.write(bytes([marker]))
                except OSError:
                    print("held stream closed", marker, flush=True)


class Resolver(StreamRequestHandler):
    """Closed TCP DNS fixture. It never forwards a query or logs arbitrary names."""

    def handle(self):
        self.request.settimeout(5)
        while header := self.rfile.read(2):
            size = int.from_bytes(header, "big")
            if not 12 <= size <= 4096:
                return
            query = self.rfile.read(size)
            if len(query) != size or query[4:6] != b"\0\1":
                return
            names = {b"\x08resolver\x04home\x04arpa\0": "resolver.home.arpa",
                     b"\x05qa-cn\x08bilibili\x03com\0": "qa-cn.bilibili.com",
                     b"\x09qa-global\x06google\x03com\0": "qa-global.google.com"}
            wire = next((wire for wire in names if query[12:].lower().startswith(wire)), None)
            if wire is None:
                return
            end = 12 + len(wire)
            if query[end + 2:end + 4] != b"\0\1":
                return
            name = names[wire]
            kind = int.from_bytes(query[end:end + 2], "big")
            if kind not in (1, 28):
                return
            if name == "resolver.home.arpa":
                # Never return the addresses used to check literal IP routes.
                # Concord remembers resolved names across a hot profile change.
                ip = ip_address("198.51.100.53" if kind == 1 else "2001:db8:53::1").packed
            else:
                ip = ip_address("127.0.0.1" if kind == 1 else "::1").packed
            reply = query[:2] + bytes.fromhex("81800001000100000000") + query[12:end + 4]
            reply += b"\xc0\x0c" + query[end:end + 4] + b"\0\0\0\1"
            reply += len(ip).to_bytes(2, "big") + ip
            self.wfile.write(len(reply).to_bytes(2, "big") + reply)
            print(name, "A" if kind == 1 else "AAAA", flush=True)


class Direct(BaseRequestHandler):
    """DIRECT goes to this loopback listener, not an HTTP CONNECT proxy."""

    def handle(self):
        self.request.settimeout(5)
        if self.request.recv(1) == b"A":
            self.request.sendall(bytes([92]))
            print("direct", 92, flush=True)


@contextmanager
def servers():
    with ExitStack() as cleanup:
        for port in range(19280, 19285):
            handler = {19283: Direct, 19284: Resolver}.get(port, LocalHandler)
            server = cleanup.enter_context(ThreadingHTTPServer(("127.0.0.1", port), handler))
            thread = Thread(target=server.serve_forever, daemon=True)
            thread.start()
            cleanup.callback(thread.join)
            cleanup.callback(server.shutdown)
        yield


if __name__ == "__main__":
    with servers():
        print("Loopback fixture ready for 15 minutes", flush=True)
        time.sleep(900)
