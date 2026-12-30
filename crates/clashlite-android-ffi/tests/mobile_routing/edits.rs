//! Group and chain edits must alter actual flows and leave the source intact.
use super::{Matrix, Value, call, domain, json, reject, until};
use crate::common::receive;
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{Shutdown, TcpStream},
    thread,
    time::Duration,
};

const RELAY: &str = "relay.qa.test";
const BATCH: &str = "DOMAIN,relay.qa.test,TwoHop\nDOMAIN-SUFFIX,qa.test,qa-b";

impl Matrix {
    fn packet(&self, cmd: Value) -> Value {
        json!({"op":"overlay","id":self.id,"command":cmd})
    }

    fn list(&self, section: &str) -> Value {
        call(self.packet(json!({"action":"list","section":section,"offset":0,"search":""})))
    }

    fn version(&self) -> Value {
        self.list("rule")["version"].take()
    }

    fn read(&self, section: &str) -> Value {
        call(
            self.packet(
                json!({"action":"read","section":section,"version":self.version(),"index":0}),
            ),
        )["value"]
            .take()
    }

    // Mirror the mobile editor. Only wait on the published read state,
    // never retry an edit, even if its reply was lost.
    fn await_groups(&self) {
        let ready = until("group snapshot ready", |s| s["groups_ready"] == true);
        assert_eq!(ready["active"], self.id);
        assert_eq!(ready["phase"], "running");
    }

    fn edit(&self, change: Value) -> Value {
        if change["edit"] == "group" || change["edit"] == "chain" {
            self.await_groups();
        }
        self.packet(json!({"action":"apply","version":self.version(),"change":change}))
    }

    fn save(&self, change: Value) {
        let request = self.edit(change);
        let result = call(request.clone());
        assert_eq!(result["accepted"], true, "unexpected reply {result}");
        until("overlay applied", |s| {
            s["phase"] == "running" && s["busy"] == false && self.version() != result["version"]
        });
        reject(request, "stale");
    }

    fn candidates(&self, scope: &str, exclude: &str) -> Vec<String> {
        self.await_groups();
        let v=call(self.packet(json!({"action":"candidates","version":self.version(),"scope":scope,"exclude":exclude,"search":"","offset":0})));
        serde_json::from_value(v["rows"].clone()).unwrap()
    }

    pub(super) fn run_edits(&self) {
        assert_eq!(self.list("group")["total"], 0);
        assert!(self.candidates("members", "").contains(&"qa-a".to_string()));
        self.save(
            json!({"edit":"group","value":{"name":"HopPicker","members":["qa-a"],"kind":"select"}}),
        );
        assert_eq!(self.read("group")["members"], json!(["qa-a"]));
        assert!(
            self.candidates("entry", "")
                .contains(&"HopPicker".to_string())
        );
        assert!(
            !self
                .candidates("hop", "")
                .contains(&"HopPicker".to_string())
        );

        let old = self.version();
        let invalid =
            call(self.edit(
                json!({"edit":"chain","value":{"name":"TwoHop","hops":["qa-a","HopPicker"]}}),
            ));
        assert!(invalid["issue"].is_string());
        assert_eq!(self.version(), old);
        self.save(json!({"edit":"chain","value":{"name":"TwoHop","hops":["HopPicker","qa-b"]}}));
        self.save(json!({"edit":"group","index":0,"value":{"name":"NewPicker","members":["qa-a"],"kind":"select"}}));
        assert_eq!(self.read("chain")["hops"], json!(["NewPicker", "qa-b"]));

        let bad = call(self.edit(json!({"edit":"append","input":format!("{BATCH}\nINVALID")})));
        assert_eq!(bad["line"], 3);
        assert_eq!(self.list("rule")["total"], 0);
        self.save(json!({"edit":"append","input":BATCH}));
        let export =
            call(self.packet(json!({"action":"export","version":self.version(),"offset":0})));
        let rows: Vec<String> = serde_json::from_value(export["rows"].clone()).unwrap();
        assert_eq!(rows.join("\n"), BATCH);
        assert_eq!(self.preview(RELAY)["source"], "custom");
        assert_eq!(self.preview(RELAY)["target"], "TwoHop");
        self.two_hops(131);
        self.save(json!({"edit":"move","section":"rule","index":1,"to":0}));
        assert_eq!(self.preview(RELAY)["target"], "qa-b");
        domain(self.port, RELAY, &self.origin, Some(&self.b), 132);
        self.save(json!({"edit":"move","section":"rule","index":1,"to":0}));
        self.site(RELAY, Some("TwoHop"));
        reject(
            self.edit(json!({"edit":"delete","section":"chain","index":0})),
            "overlay_used",
        );
        let impact = || {
            call(self.packet(json!({"action":"read","section":"group",
            "index":0,"version":self.version()})))["impact"]
                .take()
        };
        let remove_entry = json!({"edit":"delete","section":"group","index":0});
        assert_eq!(
            impact(),
            json!({"blocked":true,"rules":1,"groups":0,"chains":1})
        );
        reject(self.edit(remove_entry.clone()), "overlay_used");
        self.two_hops(133);
        self.site(RELAY, None);
        assert_eq!(
            impact(),
            json!({"blocked":false,"rules":1,"groups":0,"chains":1})
        );
        self.save(remove_entry);
        assert_eq!(self.list("group")["total"], 0);
        assert_eq!(self.list("chain")["total"], 0);
        assert_eq!(self.list("rule")["total"], 1);
        assert_eq!(self.preview(RELAY)["target"], "qa-b");
        domain(self.port, RELAY, &self.origin, Some(&self.b), 135);
        self.save(json!({"edit":"delete","section":"rule","index":0}));
        assert_eq!(self.preview(RELAY)["source"], "profile");
        domain(self.port, RELAY, &self.origin, Some(&self.a), 134);
    }

    fn two_hops(&self, marker: u8) {
        // A may relay only to this test's own B. Verify the destination before
        // dialing the known loopback address, never anything read from the wire.
        thread::scope(|threads| {
            let first = threads.spawn(|| {
                let mut a = receive(&self.a);
                let expected = self.b.local_addr().unwrap();
                let mut headers = BufReader::new(&a).lines();
                assert!(
                    headers
                        .next()
                        .unwrap()
                        .unwrap()
                        .starts_with(&format!("CONNECT {expected} "))
                );
                assert!(headers.any(|line| line.unwrap().is_empty()));
                let b = TcpStream::connect(expected).unwrap();
                let timeout = Some(Duration::from_secs(5));
                b.set_read_timeout(timeout).unwrap();
                b.set_write_timeout(timeout).unwrap();
                a.write_all(b"HTTP/1.1 200 OK\r\n\r\n").unwrap();
                fn pass(mut input: TcpStream, mut output: TcpStream) -> usize {
                    let mut total = 0;
                    let mut buf = [0u8; 2048];
                    loop {
                        match input.read(&mut buf) {
                            Ok(0) => break,
                            Ok(n) => {
                                output.write_all(&buf[..n]).unwrap();
                                total += n;
                            }
                            Err(e) if e.kind() == std::io::ErrorKind::ConnectionReset => break,
                            Err(e) => panic!("relay failed: {e}"),
                        }
                    }
                    let _ = output.shutdown(Shutdown::Write);
                    total
                }
                let (read, write) = (a.try_clone().unwrap(), b.try_clone().unwrap());
                let upstream = thread::spawn(move || pass(read, write));
                let rx = pass(b, a);
                let tx = upstream.join().unwrap();
                assert!(rx > 512 && tx > 512);
                eprintln!("two hops {marker} {tx}/{rx}");
            });
            drop(domain(
                self.port,
                RELAY,
                &self.origin,
                Some(&self.b),
                marker,
            ));
            first.join().unwrap();
        });
    }
}
