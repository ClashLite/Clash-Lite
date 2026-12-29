"""Host-only routing fixture. Serves paired profiles and never forwards a request."""
from contextlib import ExitStack, contextmanager
import re
from pathlib import Path
from ipaddress import ip_address
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from socketserver import BaseRequestHandler, StreamRequestHandler
from threading import Thread
import time


def profile(swap, layout="plain"):
    app, web = ("WebExit", "AppExit") if swap else ("AppExit", "WebExit")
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
  fake-ip-filter: [resolver.test]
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
        path = re.fullmatch(r"/(?:(sub|set|dual|select|smart)-)?([ab])\.yaml", self.path)
        if self.server.server_port != 19280:
            return self.send_error(404)
        if self.path in ("/combined.yaml", "/combined-blocked.yaml", "/combined-nodes.yaml", "/combined-sites.yaml"):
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

    def do_CONNECT(self):
        marker = {19281: 90, 19282: 91}.get(self.server.server_port)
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
            names = {b"\x08resolver\x04test\0": "resolver.test",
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
            if name == "resolver.test":
                ip = ip_address("192.0.2.123" if kind == 1 else "2001:db8::123").packed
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
