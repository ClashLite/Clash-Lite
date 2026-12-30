"""Run Android's shared import/probe/transfer tests against local Concord listeners.

Pass a trusted Concord executable. Requires Python cryptography for a disposable
localhost certificate. --extended also uses Paramiko, aioquic and h2 for local test peers. Nothing is installed, no system proxy is changed.
"""
import argparse
import base64
from contextlib import ExitStack
import datetime as dt
import socketserver
import json
import os
from pathlib import Path
import socket
import subprocess
import tempfile
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

UUID = "11111111-2222-3333-4444-555555555555"
HOST = "127.0.0.1"
ROOT = Path(__file__).resolve().parents[1]


def certificate(root):
    from cryptography import x509
    from cryptography.hazmat.primitives import hashes, serialization
    from cryptography.hazmat.primitives.asymmetric import ec
    key = ec.generate_private_key(ec.SECP256R1())
    name = x509.Name([x509.NameAttribute(x509.NameOID.COMMON_NAME, "localhost")])
    now = dt.datetime.now(dt.timezone.utc)
    cert = (x509.CertificateBuilder().subject_name(name).issuer_name(name)
            .public_key(key.public_key()).serial_number(x509.random_serial_number())
            .not_valid_before(now - dt.timedelta(minutes=5))
            .not_valid_after(now + dt.timedelta(hours=1))
            .add_extension(x509.SubjectAlternativeName([x509.DNSName("localhost")]), False)
            .sign(key, hashes.SHA256()))
    pem = serialization.Encoding.PEM
    (root / "server.crt").write_bytes(cert.public_bytes(pem))
    (root / "server.key").write_bytes(key.private_bytes(
        pem, serialization.PrivateFormat.PKCS8, serialization.NoEncryption()))


def fixture(root):
    ports = set()

    def port():
        while True:
            with socket.socket() as tcp, socket.socket(type=socket.SOCK_DGRAM) as udp:
                tcp.bind((HOST, 0))
                n = tcp.getsockname()[1]
                if n in ports:
                    continue
                try:
                    udp.bind((HOST, n))
                except OSError:
                    continue
                ports.add(n)
                return n

    tls = "certificate: server.crt, private-key: server.key"
    cfg = ["mode: rule", "allow-lan: false", "ipv6: false", "log-level: warning",
           "rules: ['IP-CIDR,127.0.0.0/8,DIRECT,no-resolve','MATCH,REJECT']", "listeners:"]
    cases = []

    def add(name, server, client, link=""):
        n = port()
        cfg.append(f"  - {{name: in-{name}, listen: {HOST}, port: {n}, {server}}}")
        if name == "vmess":
            vm = dict(v="2", ps=name, add=HOST, port=n, id=UUID, aid=0, net="tcp", scy="auto")
            link = "vmess://" + base64.b64encode(json.dumps(vm).encode()).decode()
        elif link:
            link = link.replace("PORT", str(n)) + "#" + name
        node = f"{{name: {name}, server: {HOST}, port: {n}, {client}}}"
        cases.append(dict(name=name, node=node, link=link))

    add("ss", "type: shadowsocks, cipher: aes-128-gcm, password: secret",
        "type: ss, cipher: aes-128-gcm, password: secret",
        "ss://YWVzLTEyOC1nY206c2VjcmV0@127.0.0.1:PORT")
    add("vmess", f"type: vmess, users: [{{uuid: {UUID}, alterId: 0}}]",
        f"type: vmess, uuid: {UUID}, alterId: 0, cipher: auto")
    add("vless", f"type: vless, allow-insecure: true, users: [{{uuid: {UUID}}}]",
        f"type: vless, uuid: {UUID}", f"vless://{UUID}@127.0.0.1:PORT")
    local = "sni: localhost, skip-cert-verify: true"
    query = "127.0.0.1:PORT?sni=localhost&insecure=1"
    add("trojan", f"type: trojan, {tls}, users: [{{password: pw}}]",
        f"type: trojan, password: pw, {local}", "trojan://pw@" + query)
    add("hysteria2", f"type: hysteria2, {tls}, users: {{alice: pw}}",
        f"type: hysteria2, password: pw, {local}", "hysteria2://pw@" + query)
    add("tuic", f"type: tuic, {tls}, users: {{{UUID}: pw}}",
        f"type: tuic, uuid: {UUID}, password: pw, {local}", f"tuic://{UUID}:pw@" + query)
    add("http", "type: http", "type: http", "http://127.0.0.1:PORT")
    add("socks5", "type: socks", "type: socks5")
    add("anytls", f"type: anytls, {tls}, users: {{alice: pw}}",
        f"type: anytls, password: pw, {local}", "anytls://pw@" + query)
    add("snell", "type: snell, psk: secret, version: 1, udp: false",
        "type: snell, psk: secret, version: 1")
    add("ssr", "type: shadowsocks, cipher: aes-128-cfb, password: secret",
        "type: ssr, cipher: aes-128-cfb, password: secret, protocol: origin, obfs: plain")
    add("shadowquic",
        "type: shadowquic, users: [{username: alice, password: secret}], alpn: [h3], "
        "jls-upstream: {addr: '127.0.0.1:9', sni: sq.test, proxy: DIRECT}",
        "type: shadowquic, username: alice, password: secret, sni: sq.test, alpn: [h3], udp: true")
    for mode in ["TCP", "UDP"]:
        add("mieru-" + mode.lower(),
            f"type: mieru, transport: {mode}, users: {{alice: secret}}",
            f"type: mieru, transport: {mode}, username: alice, password: secret, multiplexing: MULTIPLEXING_LOW, udp: true")
    hy = next(c for c in cases if c["name"] == "hysteria2")
    cases.append(dict(name="hy2", node=hy["node"].replace("name: hysteria2", "name: hy2"),
                      link=hy["link"].replace("hysteria2", "hy2")))
    (root / "config.yaml").write_text("\n".join(cfg) + "\n", encoding="utf-8")
    return cases


class Target(BaseHTTPRequestHandler):
    def do_GET(self):
        body = b"loopback-ok" if self.path == "/data" else b""
        self.send_response(200 if body else 204)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        if body:
            # Leave the stream open for Concord's live connection snapshot.
            time.sleep(0.4)
        self.wfile.write(body)

    def do_HEAD(self):
        self.send_response(204)
        self.end_headers()

    def log_message(self, fmt, *args):
        pass



def exchange(reader, writer, target):
    """Exercise a fixed HTTP fixture only. Never use a peer-supplied endpoint."""
    header = bytearray()
    while len(header) < 8192 and not header.endswith(b"\r\n\r\n"):
        part = reader.readline(8192 - len(header))
        if not part:
            return
        header.extend(part)
    if header.endswith(b"\r\n\r\n"):
        with socket.create_connection((HOST, target), timeout=4) as local:
            local.sendall(header)
            while chunk := local.recv(4096):
                writer(chunk)


class RelayFixture(socketserver.StreamRequestHandler):
    timeout = 5

    def handle(self):
        if self.rfile.read(2) != b"\x01\x01":
            return
        length = int.from_bytes(self.rfile.read(2), "big")
        destination = b"\x01\x7f\x00\x00\x01" + self.server.target.to_bytes(2, "big")
        expected = b"\x02\x00\x07" + destination + b"\x04\x00\x02\x00\x00"
        if length != len(expected) or self.rfile.read(length) != expected:
            return
        self.wfile.write(b"\x01\x00\x00\x00")
        exchange(self.rfile, self.wfile.write, self.server.target)


def extended_cases(stack, cases, target, root):
    import paramiko

    class Session(paramiko.ServerInterface):
        def check_auth_password(self, username, password):
            if (username, password) == ("fixture", "loopback"):
                return paramiko.AUTH_SUCCESSFUL
            return paramiko.AUTH_FAILED

        def check_channel_direct_tcpip_request(self, chanid, origin, destination):
            if destination == (HOST, target):
                return paramiko.OPEN_SUCCEEDED
            return paramiko.OPEN_FAILED_ADMINISTRATIVELY_PROHIBITED

    key = paramiko.ECDSAKey.generate()

    class SshFixture(socketserver.BaseRequestHandler):
        def handle(self):
            with paramiko.Transport(self.request) as transport:
                transport.add_server_key(key)
                transport.start_server(server=Session())
                while transport.is_active():
                    channel = transport.accept(5)
                    if channel is None:
                        break
                    with channel:
                        channel.settimeout(4)
                        with channel.makefile("rb") as reader:
                            exchange(reader, channel.sendall, target)

    def add(name, handler, options=""):
        server = stack.enter_context(socketserver.ThreadingTCPServer((HOST, 0), handler))
        server.daemon_threads = True
        server.target = target
        threading.Thread(target=server.serve_forever, daemon=True).start()
        stack.callback(server.shutdown)
        node = f"{{name: {name}, server: {HOST}, port: {server.server_address[1]}, type: {name}{options}}}"
        cases.append(dict(name=name, node=node, link=""))

    add("gost-relay", RelayFixture)
    add("ssh", SshFixture,
        f", username: fixture, password: loopback, host-key: ['{key.get_name()} {key.get_base64()}']")

    import ssl
    import h2.config
    import h2.connection
    import h2.events

    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(root / "server.crt", root / "server.key")
    context.set_alpn_protocols(["h2"])

    class H2Fixture(socketserver.BaseRequestHandler):
        def handle(self):
            self.request.settimeout(8)
            cfg = h2.config.H2Configuration(client_side=False, validate_inbound_headers=False)
            peer = h2.connection.H2Connection(config=cfg)
            requests = {}
            with context.wrap_socket(self.request, server_side=True) as stream:
                peer.initiate_connection()
                stream.sendall(peer.data_to_send())
                while data := stream.recv(16384):
                    for event in peer.receive_data(data):
                        if isinstance(event, h2.events.RequestReceived):
                            headers = dict(event.headers)
                            if (headers.get(b":method") != b"CONNECT" or
                                    headers.get(b":authority") != f"{HOST}:{target}".encode()):
                                return
                            requests[event.stream_id] = bytearray()
                            peer.send_headers(event.stream_id, [(b":status", b"200")])
                        elif isinstance(event, h2.events.DataReceived):
                            sid = event.stream_id
                            if sid not in requests:
                                continue
                            req = requests[sid]
                            req.extend(event.data)
                            if len(req) > 8192:
                                return
                            if b"\r\n\r\n" in req:
                                with socket.create_connection((HOST, target), timeout=4) as local:
                                    local.sendall(req)
                                    while chunk := local.recv(4096):
                                        peer.send_data(sid, chunk)
                                peer.end_stream(sid)
                                del requests[sid]
                    stream.sendall(peer.data_to_send())

    add("naive", H2Fixture, ", sni: localhost, skip-cert-verify: true")


def hysteria_fixture(stack, cases, root, target):
    """Hysteria v1 over aioquic, limited to the fixture's fixed loopback HTTP port."""
    import asyncio
    from aioquic.asyncio import serve
    from aioquic.quic.configuration import QuicConfiguration

    async def request(reader, writer):
        async def field():
            size = int.from_bytes(await reader.readexactly(2), "big")
            return await reader.readexactly(size)

        try:
            if writer.get_extra_info("stream_id") == 0:
                hello = await reader.readexactly(17)
                if hello[0] == 3 and await field() == b"local":
                    writer.write(b"\x01" + hello[9:17] * 2 + b"\x00\x00")
                    await reader.read(1)
                return
            if await reader.readexactly(1) != b"\x00" or await field() != HOST.encode():
                return
            if await reader.readexactly(2) != target.to_bytes(2, "big"):
                return
            writer.write(b"\x01" + bytes(6))
            req = await reader.readuntil(b"\r\n\r\n")
            response, local = await asyncio.open_connection(HOST, target)
            try:
                local.write(req)
                while data := await response.read(4096):
                    writer.write(data)
            finally:
                local.close()
        except (asyncio.IncompleteReadError, ConnectionError):
            pass
        finally:
            writer.close()

    config = QuicConfiguration(is_client=False, alpn_protocols=["hysteria"], max_datagram_frame_size=65536)
    config.load_cert_chain(str(root / "server.crt"), str(root / "server.key"))
    loop = asyncio.new_event_loop()
    handler = lambda r, w: loop.create_task(request(r, w))
    server = loop.run_until_complete(serve(HOST, 0, configuration=config, stream_handler=handler))
    port = server._transport.get_extra_info("sockname")[1]
    thread = threading.Thread(target=loop.run_forever, daemon=True)
    thread.start()

    def stop():
        loop.call_soon_threadsafe(server.close)
        loop.call_soon_threadsafe(loop.stop)
        thread.join()
        pending = asyncio.all_tasks(loop)
        for task in pending:
            task.cancel()
        if pending:
            loop.run_until_complete(asyncio.gather(*pending, return_exceptions=True))
        loop.close()

    stack.callback(stop)
    node = (f"{{name: hysteria, type: hysteria, server: {HOST}, port: {port}, auth-str: local, "
            "up: '10 Mbps', down: '10 Mbps', sni: localhost, skip-cert-verify: true}")
    cases.append(dict(name="hysteria", node=node, link=""))


def stack_cases(stack, cases, root, binary):
    """Only run explicitly supplied, trusted test executables built from the staged checkout."""
    peer_dir = root / "local-peers"
    peer_dir.mkdir()
    proc = subprocess.Popen([binary.resolve(strict=True), "clashlite_peer_", "--test-threads=2"],
                            env=dict(os.environ, QA_PATH=str(peer_dir)), cwd=peer_dir)

    def finish():
        proc.terminate()
        proc.wait(timeout=10)

    stack.callback(finish)
    for name in ("wireguard", "masque-h2", "masque-h3"):
        path = peer_dir / f"{name}.json"
        for _ in range(150):
            if proc.poll() is not None:
                raise RuntimeError("Local peer exited before publishing fixtures")
            try:
                config = json.loads(path.read_text(encoding="utf-8"))
                break
            except (FileNotFoundError, json.JSONDecodeError):
                time.sleep(0.1)
        else:
            raise TimeoutError(f"{name} fixture unavailable")
        if config["server"] != HOST or config["name"] != name:
            raise ValueError("Unexpected fixture endpoint")
        cases.insert(0, dict(name=name, link="", node=json.dumps(config)))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("concord", type=Path)
    parser.add_argument("--offline", action="store_true", help="Check failure paths without a live server")
    parser.add_argument("--peers", type=Path, help="Trusted concord-proxy test executable")
    parser.add_argument("--extended", action="store_true")
    args = parser.parse_args()
    exe = args.concord.resolve(strict=True)
    test = "subscriptions::links::tests::live_protocol_matrix"
    cargo = ["cargo", "test", "--locked", "-p", "clashlite", "--lib"]
    subprocess.run([*cargo, "--no-run"], cwd=ROOT, check=True)
    (ROOT / ".local").mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=ROOT / ".local") as tmp, ThreadingHTTPServer((HOST, 0), Target) as http, ExitStack() as stack:
        root = Path(tmp)
        certificate(root)
        cases = fixture(root)
        if args.extended:
            extended_cases(stack, cases, http.server_port, root)
            hysteria_fixture(stack, cases, root, http.server_port)
            cases.sort(key=lambda c: c["name"] not in ("hysteria", "naive", "gost-relay", "ssh", "ssr"))
        if args.offline:
            reserved = stack.enter_context(socket.socket())
            reserved.bind((HOST, 0))
            port = reserved.getsockname()[1]
            for protocol in ("openvpn", "easytier"):
                if protocol == "openvpn":
                    node = {"name": protocol, "type": protocol, "server": HOST, "port": port,
                            "ca": (root / "server.crt").read_text(), "username": "fixture",
                            "password": "offline", "proto": "tcp"}
                else:
                    node = {"name": protocol, "type": protocol, "network-name": "clashlite-qa",
                            "peers": [f"tcp://{HOST}:{port}"], "no-listener": True}
                cases.insert(0, dict(name=protocol, node=json.dumps(node), link=""))
        if args.peers:
            stack_cases(stack, cases, root, args.peers)
        path = root / "cases.json"
        path.write_text(json.dumps({"cases": cases, "port": http.server_port}), encoding="utf-8")
        env = dict(os.environ, CLASHLITE_TEST_EXE=str(exe), CLASHLITE_TEST_MATRIX=str(path))
        threading.Thread(target=http.serve_forever, daemon=True).start()
        proc = subprocess.Popen([str(exe), "run", "-d", str(root)], cwd=root)
        try:
            time.sleep(1)
            if proc.poll() is not None:
                raise RuntimeError("Concord fixture did not start")
            subprocess.run([*cargo, test, "--", "--exact", "--ignored", "--nocapture"],
                           env=env, cwd=ROOT, check=True, timeout=360)
        finally:
            proc.terminate()
            proc.wait(timeout=10)
            http.shutdown()


if __name__ == "__main__":
    main()
