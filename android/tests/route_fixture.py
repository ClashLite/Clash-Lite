"""Host-only routing fixture. Serves two profiles and never forwards a request."""
from contextlib import ExitStack, contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from threading import Thread
import time


def profile(swap):
    app, web = ("WebExit", "AppExit") if swap else ("AppExit", "WebExit")
    return f"""mode: rule
dns:
  enable: true
  enhanced-mode: fake-ip
  fake-ip-range: 198.18.0.1/16
  nameserver: [127.0.0.1:19153]
proxies:
  - {{name: AppExit, type: http, server: 127.0.0.1, port: 19281}}
  - {{name: WebExit, type: http, server: 127.0.0.1, port: 19282}}
proxy-groups:
  - {{name: Proxy, type: select, proxies: [AppExit, WebExit]}}
rules:
  - PROCESS-NAME,app.clashlite.qa.alpha,{app}
  - DOMAIN,one.test,{web}
  - DOMAIN,two.test,{web}
  - MATCH,REJECT
""".encode()


class LocalHandler(BaseHTTPRequestHandler):
    def setup(self):
        super().setup()
        self.connection.settimeout(6)

    def log_message(self, *args):
        pass

    def do_GET(self):
        if self.server.server_port != 19280 or self.path not in ("/a.yaml", "/b.yaml"):
            return self.send_error(404)
        data = profile(self.path == "/b.yaml")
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


@contextmanager
def servers():
    with ExitStack() as cleanup:
        for port in (19280, 19281, 19282):
            server = cleanup.enter_context(ThreadingHTTPServer(("127.0.0.1", port), LocalHandler))
            thread = Thread(target=server.serve_forever, daemon=True)
            thread.start()
            cleanup.callback(thread.join)
            cleanup.callback(server.shutdown)
        yield


if __name__ == "__main__":
    with servers():
        print("Loopback fixture ready for 15 minutes", flush=True)
        time.sleep(900)
