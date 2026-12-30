"""Instrument only a scratch copy of Concord's built-in loopback test peers."""
import argparse
from pathlib import Path
import shutil


HTTP = r"""
impl Stack {
    pub(crate) fn serve_qa(self: &Arc<Self>) {
        let (accepted, mut streams) = mpsc::unbounded_channel();
        lock(&self.inner).listeners.insert(8080, accepted);
        tokio::spawn(async move {
            while let Some(mut stream) = streams.recv().await {
                tokio::spawn(async move {
                    let mut header = Vec::new();
                    while header.len() < 8192 && !header.ends_with(b"\r\n\r\n") {
                        let Ok(byte) = stream.read_u8().await else { return };
                        header.push(byte);
                    }
                    if header.starts_with(b"GET /data ") {
                        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
                        let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 11\r\nConnection: close\r\n\r\nloopback-ok").await;
                    } else {
                        let _ = stream.write_all(b"HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n").await;
                    }
                    let _ = stream.shutdown().await;
                });
            }
        });
    }
}
"""

WG = """
#[tokio::test]
async fn clashlite_peer_wireguard() {
    let remote = server(PublicKey::from(&secret(2))).await;
    remote._stack.serve_qa();
    let value = json!({
        "name":"wireguard", "type":"wireguard", "udp":true, "private-key":b64(&[2; 32]),
        "ip":CLIENT_TUNNEL_IP.to_string(), "server":"127.0.0.1", "port":remote.port,
        "public-key":b64(remote.public.as_bytes())
    });
    std::fs::write(std::path::PathBuf::from(std::env::var_os("QA_PATH").unwrap()).join("wireguard.json"),
                   value.to_string()).unwrap();
    tokio::time::sleep(Duration::from_secs(120)).await;
}
"""

MASQUE = """
#[tokio::test]
async fn clashlite_peer_masque() {
    let h2 = fixture::h2_server(200).await;
    let h3 = fixture::h3_server(false, 200).await;
    for (network, remote) in [("h2", &h2), ("h3", &h3)] {
        let name = format!("masque-{network}");
        assert!(remote.addr.ip().is_loopback());
        let value = json!({
            "name":name, "type":"masque", "server":remote.addr.ip().to_string(), "port":remote.addr.port(),
            "private-key":remote.private, "public-key":remote.public, "ip":"10.8.0.2", "ipv6":"fd08::2",
            "network":network, "udp":true, "sni":"name-is-not-the-endpoint.example"
        });
        std::fs::write(std::path::PathBuf::from(std::env::var_os("QA_PATH").unwrap()).join(format!("{name}.json")),
                       value.to_string()).unwrap();
    }
    tokio::time::sleep(Duration::from_secs(120)).await;
}
"""


def stage(source, dest):
    if dest.resolve().is_relative_to(source.resolve()):
        raise ValueError("Use a fresh directory outside the upstream checkout")
    shutil.copytree(source, dest, ignore=shutil.ignore_patterns(".git", "target", "node_modules"))
    proxy = dest / "crates/proxy/src"
    for module, code in (("stack/serve.rs", HTTP), ("wireguard/tests.rs", WG), ("masque/tests.rs", MASQUE)):
        path = proxy / module
        body = path.read_text(encoding="utf-8")
        if module.startswith("masque"):
            hook = "wired.stack.serve_tcp_echo(7);"
            if body.count(hook) != 1:
                raise ValueError("Concord test fixture changed")
            body = body.replace(hook, hook + "\n    wired.stack.serve_qa();")
        path.write_text(body + "\n" + code, encoding="utf-8")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("dest", type=Path)
    args = parser.parse_args()
    stage(args.source, args.dest)
