"""Host-only routing fixture. Serves paired profiles and never forwards a request."""
from contextlib import ExitStack, contextmanager
import re
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from socketserver import BaseRequestHandler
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
    return f"""mode: rule
hosts:
  direct.test: 127.0.0.1
dns:
  enable: {"true" if layout == "plain" else "false"}
  use-hosts: false
  enhanced-mode: fake-ip
  fake-ip-range: 198.18.0.1/16
  nameserver: [127.0.0.1:19153]
proxies:
  - {{name: AppExit, type: http, server: 127.0.0.1, port: 19281}}
  - {{name: WebExit, type: http, server: 127.0.0.1, port: 19282}}
proxy-groups:
  - {{name: Proxy, type: select, proxies: [AppExit, WebExit]}}
rules:
  - DOMAIN,direct.test,DIRECT
  - {rule}
  - DOMAIN,one.test,{web}
  - DOMAIN,two.test,{web}
  - MATCH,REJECT
{extra}""".encode()


class LocalHandler(BaseHTTPRequestHandler):
    def setup(self):
        super().setup()
        self.connection.settimeout(6)

    def log_message(self, *args):
        pass

    def do_GET(self):
        path = re.fullmatch(r"/(?:(sub|set)-)?([ab])\.yaml", self.path)
        if self.server.server_port != 19280 or not path:
            return self.send_error(404)
        data = profile(path[2] == "b", path[1] or "plain")
        self.send_response(200)
        self.send_header("Content-Type", "application/yaml")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_CONNECT(self):
        marker = {19281: 90, 19282: 91}.get(self.server.server_port)
        if not marker or self.path not in ("one.test:443", "two.test:443"):
            return self.send_error(403)
        self.send_response(200)
        self.end_headers()
        if self.rfile.read(1) == b"A":
            self.wfile.write(bytes([marker]))
            print(self.path, marker, flush=True)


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
        for port in (19280, 19281, 19282, 19283):
            handler = Direct if port == 19283 else LocalHandler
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
