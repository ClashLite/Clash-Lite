use super::*;
use sha2::{Digest, Sha256};
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpListener,
};

fn fixture() -> (Vec<u8>, Vec<u8>, Package) {
    let mut data = vec![42; 512 * 1024];
    data[..4].copy_from_slice(b"PK\x03\x04");
    let sha = Sha256::digest(&data)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    let json = serde_json::json!({"tag_name":"v9.10.0","draft":false,"prerelease":false,
        "assets":[{"name":filename("9.10.0").unwrap(),"size":data.len(),"digest":format!("sha256:{sha}")}]}).to_string().into_bytes();
    let State::Available(p) = select(&json, "9.9.0").unwrap() else {
        panic!()
    };
    (data, json, p)
}

fn mock(
    responses: Vec<(String, Vec<u8>)>,
) -> (
    Worker,
    mpsc::Receiver<State>,
    thread::JoinHandle<Vec<String>>,
) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let repository = format!("http://{}", listener.local_addr().unwrap());
    listener.set_nonblocking(true).unwrap();
    let (events, rx) = mpsc::channel();
    let server = thread::spawn(move || {
        responses
            .into_iter()
            .map(|(header, body)| {
                let start = Instant::now();
                let mut stream = loop {
                    if let Ok((s, _)) = listener.accept() {
                        break s;
                    }
                    assert!(start.elapsed() < Duration::from_secs(10));
                    thread::sleep(Duration::from_millis(10));
                };
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                let req = BufReader::new(&stream)
                    .lines()
                    .map(|l| l.unwrap())
                    .take_while(|l| !l.is_empty())
                    .collect::<Vec<_>>()
                    .join("\n");
                write!(stream, "HTTP/1.1 {header}\r\nConnection: close\r\n\r\n").unwrap();
                let _ = stream.write_all(&body);
                if body.len() == 131072 {
                    thread::sleep(Duration::from_millis(650));
                }
                req.to_ascii_lowercase()
            })
            .collect()
    });
    (
        Worker {
            repository,
            events,
            cancel: Arc::default(),
        },
        rx,
        server,
    )
}
fn full(data: Vec<u8>) -> (String, Vec<u8>) {
    (format!("200 OK\r\nContent-Length: {}", data.len()), data)
}

#[test]
fn exit_then_restart_or_cancel() {
    for discard in [false, true] {
        let (data, json, p) = fixture();
        let tmp = tempfile::tempdir().unwrap();
        let mut manager = Manager::new(tmp.path(), false);
        let dir = manager.dir.clone();
        fs::create_dir(&dir).unwrap();
        let (worker, rx, server) = mock(vec![(full(data.clone()).0, data[..131072].to_vec())]);
        let cancel = worker.cancel.clone();
        let dest = dir.clone();
        let pkg = p.clone();
        let handle = thread::spawn(move || {
            let _ = worker.download(&dest, &pkg);
        });
        while !matches!(
            rx.recv_timeout(Duration::from_secs(5)).unwrap(),
            State::Downloading { received: 1.., .. }
        ) {}
        manager.job = Some(Job { cancel, rx, handle });
        if discard {
            manager.command(Action::Cancel);
        }
        drop(manager);
        server.join().unwrap();
        assert!(!p.path(&dir).unwrap().exists());
        if discard {
            assert!(!p.partial(&dir).exists());
            continue;
        }
        let n = fs::metadata(p.partial(&dir)).unwrap().len() as usize;
        assert!(n > 0 && n < data.len());
        let header = format!(
            "206 Partial Content\r\nContent-Length: {}\r\nContent-Range: bytes {n}-{}/{}",
            data.len() - n,
            data.len() - 1,
            data.len()
        );
        let (worker, _, server) = mock(vec![full(json), (header, data[n..].to_vec())]);
        assert!(matches!(
            worker.check(&dir, &worker.repository).unwrap(),
            State::Ready(_)
        ));
        assert!(server.join().unwrap()[1].contains(&format!("range: bytes={n}-")));
        assert!(verified(&p.path(&dir).unwrap(), &p));
    }
}

#[test]
fn ignored_range_restarts_and_bad_digest_is_discarded() {
    let (data, _, p) = fixture();
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path();
    fs::write(p.partial(dir), &data[..500]).unwrap();
    let (worker, _, server) = mock(vec![full(data.clone()), full(data.clone())]);
    assert!(matches!(worker.download(dir, &p).unwrap(), State::Ready(_)));
    let requests = server.join().unwrap();
    assert!(requests[0].contains("range: bytes=500-"));
    assert!(!requests[1].contains("range:"));
    let mut corrupt = data;
    corrupt[10] = 0;
    fs::remove_file(p.path(dir).unwrap()).unwrap();
    let (worker, _, server) = mock(vec![full(corrupt)]);
    assert!(matches!(worker.download(dir, &p), Err(BAD_FILE)));
    server.join().unwrap();
    assert!(!p.partial(dir).exists() && !p.path(dir).unwrap().exists());
}

#[test]
fn only_resume_matching_stable_package() {
    let (_, json, mut p) = fixture();
    assert!(matches!(select(&json, "10.0.0"), Ok(State::Current)));
    let mut info: serde_json::Value = serde_json::from_slice(&json).unwrap();
    info["assets"][0]["digest"] = serde_json::Value::Null;
    assert!(select(info.to_string().as_bytes(), "1.0.0").is_err());
    info["prerelease"] = true.into();
    assert!(matches!(
        select(info.to_string().as_bytes(), "1.0.0"),
        Ok(State::Empty)
    ));
    let tmp = tempfile::tempdir().unwrap();
    p.sha256 = "0".repeat(64);
    fs::write(p.partial(tmp.path()), b"old").unwrap();
    let (worker, _, server) = mock(vec![full(json)]);
    assert!(matches!(
        worker.check(tmp.path(), &worker.repository),
        Ok(State::Available(_))
    ));
    server.join().unwrap();
}
