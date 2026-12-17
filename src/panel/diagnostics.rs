use super::*;
use subscriptions::button;
pub(super) const SITES: [(&str, &str); 6] = [
    ("Apple", "www.apple.com"),
    ("Microsoft", "www.microsoft.com"),
    ("Google", "www.google.com"),
    ("GitHub", "github.com"),
    ("YouTube", "www.youtube.com"),
    ("Wikipedia", "www.wikipedia.org"),
];
#[derive(Debug)]
struct Measurement {
    code: u16,
    ms: u64,
}
impl Measurement {
    fn parse(text: &str) -> Result<Self, String> {
        let (code, secs) = text.trim().split_once(' ').ok_or("无响应")?;
        let code = code
            .parse()
            .ok()
            .filter(|n| (100..600).contains(n))
            .ok_or("无响应")?;
        let seconds = secs
            .parse::<f64>()
            .ok()
            .filter(|n| n.is_finite() && *n >= 0.)
            .ok_or("无响应")?;
        // A zero delay in the node UI means timeout. A completed request never does.
        Ok(Self {
            code,
            ms: ((seconds * 1000.).round() as u64).max(1),
        })
    }
}
fn columns(width: f32) -> usize {
    let available = width - if width < 820. { 72. } else { 182. } - 48.;
    // Keep both rows balanced until all six sites fit on one line.
    if available >= 6. * 212. + 5. * 12. {
        6
    } else if available >= 3. * 212. + 2. * 12. {
        3
    } else {
        2
    }
}
#[derive(Default)]
pub(super) struct Probes {
    generation: u64,
    results: [Option<Result<Measurement, String>>; SITES.len()],
    busy: [bool; SITES.len()],
}
impl Probes {
    pub fn reset(&mut self) {
        *self = Self {
            generation: self.generation + 1,
            ..Default::default()
        };
    }
}
fn probe(host: &str, port: u16) -> Result<Measurement, String> {
    let output = crate::subscriptions::curl()?
        .args([
            "-q",
            "--silent",
            "--head",
            "--noproxy",
            "",
            "--proxy",
            &format!("http://127.0.0.1:{port}"),
            "--connect-timeout",
            "5",
            "--max-time",
            "8",
            "--output",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
            "--write-out",
            "%{http_code} %{time_total}",
            &format!("https://{host}/"),
        ])
        .output()
        .map_err(|_| "无法启动 curl")?;
    if !output.status.success() {
        return Err(if output.status.code() == Some(28) {
            "超时"
        } else {
            "连接失败"
        }
        .into());
    }
    Measurement::parse(&String::from_utf8_lossy(&output.stdout))
}
impl Dashboard {
    fn check_site(&mut self, i: usize, cx: &mut Context<Self>) {
        let Some(port) = self.state.http_port else {
            return;
        };
        if self.probes.busy[i] {
            return;
        }
        self.probes.busy[i] = true;
        let generation = self.probes.generation;
        let task = cx
            .background_executor()
            .spawn(async move { probe(SITES[i].1, port) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                if generation == this.probes.generation {
                    this.probes.results[i] = Some(result);
                    this.probes.busy[i] = false;
                    cx.notify()
                }
            });
        })
        .detach();
        cx.notify()
    }
    pub(super) fn sites(&self, t: Theme, width: gpui::Pixels, cx: &mut Context<Self>) -> gpui::Div {
        let ready = self.state.http_port.is_some();
        let all = ready && !self.probes.busy.contains(&true);
        let cols = columns(width.into());
        col()
            .gap_3()
            .child(
                row()
                    .justify_between()
                    .child(title(16.).child("网站连通性"))
                    .child(button(t, "测试全部", all).when(all, |v| {
                        v.on_click(cx.listener(|this, _, _, cx| {
                            for i in 0..SITES.len() {
                                this.check_site(i, cx)
                            }
                        }))
                    })),
            )
            .when(!ready, |v| {
                v.child(t.small().child("请先启动服务并启用混合或 HTTP 端口。"))
            })
            .children(SITES.chunks(cols).enumerate().map(|(r, sites)| {
                row()
                    .id(("site-row", r))
                    .children(sites.iter().enumerate().map(|(j, &(name, host))| {
                        let i = r * cols + j;
                        let busy = self.probes.busy[i];
                        let enabled = ready && !busy;
                        let result = self.probes.results[i].as_ref().filter(|_| !busy);
                        let (text, color, strength) = match result {
                            Some(Ok(m)) => style::signal(t, Some(m.ms)),
                            Some(Err(e)) => (e.clone(), t.warn, 0),
                            None if busy => ("测试中…".into(), t.blue, 0),
                            None => ("未测试".into(), t.muted, 0),
                        };
                        t.card()
                            .id(("site", i))
                            .flex_1()
                            .min_w_0()
                            .rounded(px(18.))
                            .p_3()
                            .gap_3()
                            .child(
                                row()
                                    .gap_2()
                                    .when_some(self.site_icons.get(host, 34.), |v, img| {
                                        v.child(img)
                                    })
                                    .child(
                                        col()
                                            .flex_1()
                                            .min_w_0()
                                            .child(title(15.).truncate().child(name))
                                            .child(
                                                t.small().text_size(px(11.)).truncate().child(host),
                                            ),
                                    ),
                            )
                            .child(
                                row()
                                    .gap_1()
                                    .child(style::bars(color, strength))
                                    .child(title(14.).text_color(rgb(color)).child(text))
                                    .child(div().flex_1())
                                    .when_some(result.and_then(|v| v.as_ref().ok()), |v, m| {
                                        v.child(
                                            t.small()
                                                .text_size(px(10.))
                                                .when(m.code >= 400, |v| v.text_color(rgb(t.warn)))
                                                .child(format!("HTTP {}", m.code)),
                                        )
                                    })
                                    .child(
                                        button(t, "测试", enabled)
                                            .h(px(28.))
                                            .px_2()
                                            .rounded(px(10.))
                                            .when(enabled, |v| {
                                                v.on_click(cx.listener(move |this, _, _, cx| {
                                                    this.check_site(i, cx)
                                                }))
                                            }),
                                    ),
                            )
                    }))
            }))
    }
    pub(super) fn logs(&self, t: Theme, cx: &mut Context<Self>) -> gpui::Div {
        let names = ["全部", "INFO", "WARN", "ERROR"];
        let matches = |level: usize| self.log_filter == 0 || self.log_filter == level;
        t.card()
            .gap_3()
            .child(
                row()
                    .flex_wrap()
                    .gap_2()
                    .children(names.into_iter().enumerate().map(|(i, name)| {
                        button(t, name, true)
                            .when(self.log_filter == i, |v| {
                                v.border_color(rgb(t.blue)).text_color(rgb(t.blue))
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.log_filter = i;
                                cx.notify()
                            }))
                    }))
                    .child(div().flex_1())
                    .child(
                        button(t, "清空", true).on_click(cx.listener(|this, _, _, cx| {
                            this.events.clear();
                            cx.notify()
                        })),
                    ),
            )
            .child(t.small().child("本次面板会话 · 应用日志"))
            .when(!self.events.iter().any(|(level, _)| matches(*level)), |v| {
                v.child(t.small().child("暂无匹配记录"))
            })
            .children(
                self.events
                    .iter()
                    .rev()
                    .filter(|(level, _)| matches(*level))
                    .map(|(level, e)| {
                        col().gap_2().child(t.line()).child(
                            row()
                                .child(
                                    title(13.)
                                        .w(px(60.))
                                        .text_color(
                                            rgb([t.muted, t.blue, 0xdb9221, t.warn][*level]),
                                        )
                                        .child(names[*level]),
                                )
                                .child(div().flex_1().child(e.clone())),
                        )
                    }),
            )
    }
}

#[test]
fn probe_uses_selected_proxy_and_reports_rejection() {
    use std::{
        io::Read,
        net::TcpListener,
        time::{Duration, Instant},
    };
    let server = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    server.set_nonblocking(true).unwrap();
    let port = server.local_addr().unwrap().port();
    let worker = std::thread::spawn(move || probe("example.invalid", port));
    let start = Instant::now();
    let mut client = loop {
        match server.accept() {
            Ok((c, _)) => break c,
            Err(e)
                if e.kind() == std::io::ErrorKind::WouldBlock
                    && start.elapsed() < Duration::from_secs(5) =>
            {
                std::thread::sleep(Duration::from_millis(20))
            }
            Err(e) => panic!("expected local CONNECT: {e}"),
        }
    };
    client.set_nonblocking(false).unwrap();
    client
        .set_read_timeout(Some(Duration::from_secs(3)))
        .unwrap();
    let mut buf = [0; 8];
    client.read_exact(&mut buf).unwrap();
    assert_eq!(&buf, b"CONNECT ");
    client
        .write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n")
        .unwrap();
    drop(client);
    assert!(worker.join().unwrap().is_err());
}

#[test]
fn site_grid_and_latency() {
    assert_eq!([640., 820., 980., 1600.].map(columns), [2, 2, 3, 6]);
    for (value, ms, bars) in [
        ("200 0.0001", 1, 4),
        ("200 0.210", 210, 3),
        ("200 0.500", 500, 2),
        ("200 1.600", 1600, 1),
        ("403 0.501", 501, 1),
    ] {
        let m = Measurement::parse(value).unwrap();
        assert_eq!(m.ms, ms);
        let t = Theme::new(true);
        let (label, color, strength) = style::signal(t, Some(m.ms));
        assert_eq!(strength, bars);
        assert_eq!(label, format!("{ms} ms"));
        assert_eq!(color == t.warn, ms > 500);
    }
    assert!(Measurement::parse("000 0.0").is_err());
    assert!(Measurement::parse("200 NaN").is_err());
}
