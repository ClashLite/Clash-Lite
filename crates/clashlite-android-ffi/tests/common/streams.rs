//! Loopback DNS and observed HTTP CONNECT peers for bidirectional routing tests.
use crate::common::receive;
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, TcpListener, TcpStream, UdpSocket},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

pub struct Resolver {
    pub address: String,
    queries: Arc<Mutex<Vec<String>>>,
    stop: Arc<AtomicBool>,
    task: Option<thread::JoinHandle<()>>,
}

impl Drop for Resolver {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(task) = self.task.take() {
            let _ = task.join();
        }
    }
}

impl Resolver {
    pub fn open(label: &'static str, aliases: &'static [&'static str]) -> Self {
        let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = socket.local_addr().unwrap().to_string();
        let queries = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        socket
            .set_read_timeout(Some(Duration::from_millis(100)))
            .unwrap();
        let running = stop.clone();
        let log = queries.clone();
        let task = thread::spawn(move || {
            let mut buf = [0; 4096];
            while !running.load(Ordering::Acquire) {
                let Ok((n, peer)) = socket.recv_from(&mut buf) else {
                    continue;
                };
                if n < 17 || !peer.ip().is_loopback() {
                    continue;
                }
                let Some(end) = buf[12..n].iter().position(|b| *b == 0).map(|i| i + 17) else {
                    continue;
                };
                if end > n {
                    continue;
                }
                let mut labels = Vec::new();
                let mut i = 12;
                while i + 1 < end - 4 {
                    let len = buf[i] as usize;
                    if i + 1 + len > end - 5 {
                        break;
                    }
                    labels.push(String::from_utf8_lossy(&buf[i + 1..i + 1 + len]).into_owned());
                    i += 1 + len;
                }
                let name = labels.join(".").to_ascii_lowercase();
                let ok = name.ends_with(".test") || aliases.contains(&name.as_str());
                if ok {
                    eprintln!("resolver {label} {name} type {}", buf[end - 3]);
                    log.lock().unwrap().push(name);
                }
                let has_answer = ok && buf[end - 3] == 1;
                let mut answer = buf[..end].to_vec();
                answer[2..12].copy_from_slice(&[
                    0x81,
                    if ok { 0x80 } else { 0x83 },
                    0,
                    1,
                    0,
                    u8::from(has_answer),
                    0,
                    0,
                    0,
                    0,
                ]);
                if has_answer {
                    answer.extend([192, 12, 0, 1, 0, 1, 0, 0, 0, 10, 0, 4, 127, 0, 0, 1]);
                }
                let _ = socket.send_to(&answer, peer);
            }
        });
        Self {
            address,
            queries,
            stop,
            task: Some(task),
        }
    }
    pub fn saw(&self, name: &str) -> bool {
        self.queries.lock().unwrap().iter().any(|s| s == name)
    }
}

pub fn domain(
    port: u16,
    name: &str,
    server: &TcpListener,
    proxy: Option<&TcpListener>,
    marker: u8,
) -> (TcpStream, TcpStream) {
    let mut client = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).unwrap();
    let target = format!("{name}:{}", server.local_addr().unwrap().port());
    client
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();
    write!(
        client,
        "CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n\r\n"
    )
    .unwrap();
    let mut exit = receive(proxy.unwrap_or(server));
    if proxy.is_some() {
        let mut headers = BufReader::new(&exit).lines();
        let first = headers.next().unwrap().unwrap();
        assert!(first.starts_with("CONNECT "));
        assert!(headers.any(|line| line.unwrap().is_empty()));
        exit.write_all(b"HTTP/1.1 200 OK\r\n\r\n").unwrap();
    }
    let mut reply = BufReader::new(client);
    let mut first = String::new();
    reply.read_line(&mut first).unwrap();
    assert!(first.contains(" 200 "), "{first}");
    while {
        first.clear();
        reply.read_line(&mut first).unwrap() > 2
    } {}
    reply.get_mut().write_all(&[marker; 512]).unwrap();
    let mut data = [0; 512];
    exit.read_exact(&mut data).unwrap();
    assert_eq!(data, [marker; 512]);
    exit.write_all(&[marker + 1; 512]).unwrap();
    reply.read_exact(&mut data).unwrap();
    assert_eq!(data, [marker + 1; 512]);
    eprintln!("loopback {name} {marker} ok");
    (reply.into_inner(), exit)
}
