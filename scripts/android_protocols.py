"""Run Android's shared import/probe/transfer tests against local Concord listeners.

Pass a trusted Concord executable. Requires Python cryptography for a disposable
localhost certificate. Nothing is installed, no system proxy is changed.
"""
import argparse
import base64
import datetime as dt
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
    add("http", "type: http", "type: http")
    add("socks5", "type: socks", "type: socks5")
    add("anytls", f"type: anytls, {tls}, users: {{alice: pw}}",
        f"type: anytls, password: pw, {local}")
    add("snell", "type: snell, psk: secret, version: 1, udp: false",
        "type: snell, psk: secret, version: 1")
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


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("concord", type=Path)
    exe = parser.parse_args().concord.resolve(strict=True)
    test = "subscriptions::links::tests::live_protocol_matrix"
    cargo = ["cargo", "test", "--locked", "-p", "clashlite", "--lib"]
    subprocess.run([*cargo, "--no-run"], cwd=ROOT, check=True)
    with tempfile.TemporaryDirectory() as tmp, ThreadingHTTPServer((HOST, 0), Target) as http:
        root = Path(tmp)
        certificate(root)
        cases = fixture(root)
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
