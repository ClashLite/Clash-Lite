use super::*;
pub(in crate::ui) const SITES: [(&str, &str); 6] = [
    ("Apple", "www.apple.com"),
    ("Microsoft", "www.microsoft.com"),
    ("Google", "www.google.com"),
    ("GitHub", "github.com"),
    ("YouTube", "www.youtube.com"),
    ("X", "x.com"),
];
#[derive(Debug, Clone, PartialEq)]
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

#[derive(Clone, Copy)]
pub(in crate::ui) struct Checks {
    owner: Owner,
    result: Signal<[Option<Result<Measurement, String>>; 6]>,
    busy: Signal<[bool; 6]>,
    all: Signal<bool>,
    generation: Signal<u64>,
}
impl Checks {
    pub(in crate::ui) fn new() -> Self {
        Self {
            owner: Owner::current(),
            result: signal(Default::default()),
            busy: signal([false; 6]),
            all: signal(false),
            generation: signal(0),
        }
    }
    pub(in crate::ui) fn reset(self) {
        self.result.set(Default::default());
        self.busy.set([false; 6]);
        self.all.set(false);
        self.generation
            .set(self.generation.get_untracked().wrapping_add(1));
    }
    fn run(self, index: usize) {
        let Some(port) = session::status().http_port else {
            return;
        };
        let mut busy = self.busy.get_untracked();
        if busy[index] {
            return;
        }
        busy[index] = true;
        self.busy.set(busy);
        let generation = self.generation.get_untracked();
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let _ = tx.send_blocking(probe(SITES[index].1, port));
        });
        run_task(self.owner, async move {
            let response = rx.recv().await.unwrap_or(Err("测试已中断".into()));
            if generation != self.generation.get_untracked() {
                return;
            }
            let mut results = self.result.get_untracked();
            results[index] = Some(response);
            self.result.set(results);
            let mut busy = self.busy.get_untracked();
            busy[index] = false;
            self.busy.set(busy);
            if !busy.contains(&true) {
                self.all.set(false);
            }
        });
    }
}
pub(in crate::ui) fn tests(i: Inputs, page: Signal<Page>) -> impl IntoElement {
    let s = session::status();
    let checks = i.checks;
    let busy = checks.busy.get();
    let results = checks.result.get();
    let ready = s.http_port.is_some() && s.phase == "running";
    let mut grid = view().flex_row().flex_wrap().gap_3();
    for (index, (name, host)) in SITES.iter().enumerate() {
        let (label, color) = if busy[index] {
            ("测试中…".to_string(), accent())
        } else {
            match &results[index] {
                None => ("未测试".into(), muted()),
                Some(Err(e)) => (e.clone(), latency(0)),
                Some(Ok(m)) => (format!("HTTP {}   ·   {} ms", m.code, m.ms), latency(m.ms)),
            }
        };
        grid = grid.child(
            view().flex_1().min_w(px(240.)).max_w(px(420.)).child(card(
                view()
                    .gap_3()
                    .child(
                        view()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(icons::mark(i, "", "", host, 32.))
                            .child(
                                view().flex_1().child(title(*name)).child(
                                    text(*host)
                                        .text_size(px(12.))
                                        .text_color(rgb(muted()))
                                        .number_of_lines(1),
                                ),
                            )
                            .child(task_action(
                                "测试",
                                ready,
                                busy[index],
                                false,
                                move || checks.run(index),
                            )),
                    )
                    .child(view().flex_row().child(status_badge(
                        label,
                        color,
                        busy[index] || results[index].is_some(),
                    ))),
            )),
        );
    }
    let out = view()
        .gap_4()
        .child(section_header(
            "网站连通性",
            None,
            Some(
                task_action(
                    "测试全部",
                    ready && !busy.contains(&true),
                    checks.all.get() && busy.contains(&true),
                    true,
                    move || {
                        checks.all.set(true);
                        for k in 0..SITES.len() {
                            checks.run(k);
                        }
                    },
                )
                .into_element(),
            ),
        ))
        .when(!ready, |v| {
            v.child(empty(page, "启动带 HTTP 或混合端口的代理后即可测试。"))
        })
        .child(grid);
    let groups = session::groups().unwrap_or_default().groups;
    let choice = i.speed_group.get();
    let eligible: Vec<_> = groups
        .iter()
        .filter(|g| !g.members.is_empty() && (g.name != "GLOBAL" || s.mode == "global"))
        .collect();
    let current = eligible
        .iter()
        .find(|g| g.name == choice)
        .or_else(|| eligible.first());
    let mut rows = view().gap_3().child(section_header(
        "下载测速",
        Some("GitHub 下载 · 每个独立节点 4 MiB".into()),
        None,
    ));
    if let Some(group) = current {
        let mut buttons = view().flex_row().flex_wrap().items_center().gap_2().child(
            dropdown({
                let name = group.name.clone();
                move || name.clone()
            })
            .items(
                eligible
                    .iter()
                    .map(|g| nsh_base::SelectItem::new(g.name.clone(), g.name.clone()))
                    .collect::<Vec<_>>(),
            )
            .value(Some(SharedString::from(group.name.clone())))
            .on_change(move |v: &Option<SharedString>| {
                if let Some(name) = v {
                    i.speed_group.set(name.to_string())
                }
            })
            .disabled(s.bandwidth.running)
            .min_w(px(180.))
            .flex_1(),
        );
        for (label, auto) in [("只测速", false), ("测速并选最快", true)] {
            if auto && !group.selectable() {
                continue;
            }
            let name = group.name.clone();
            let enabled = s.phase == "running" && !s.testing();
            let press = move || session::send(Message::Bandwidth(Some((name.clone(), auto))));
            buttons = buttons.child(task_action(
                label,
                enabled,
                s.bandwidth.running && s.bandwidth_auto == auto,
                auto,
                press,
            ));
        }
        rows = rows.child(buttons);
        if s.delay_group.is_some() {
            rows = rows.child(subtle("正在测试延迟，完成后可开始下载测速。"));
        }
    } else {
        rows = rows.child(subtle("暂无可测速的代理组"));
    }
    rows = rows.when(!s.bandwidth.message.is_empty(), |v| {
        v.child(subtle(s.bandwidth.message.clone()))
    });
    if s.bandwidth.running {
        rows = rows.child(danger_action("停止", true, || {
            session::send(Message::Bandwidth(None))
        }));
    }
    let mut rates: Vec<_> = s.bandwidth.rates.iter().collect();
    rates.sort_by_key(|(_, rate)| std::cmp::Reverse(**rate));
    for (name, rate) in rates {
        rows = rows.child(info_row(name.clone(), crate::bandwidth::speed(*rate), true));
    }
    out.child(card(rows)).child(card(
        view()
            .gap_3()
            .child(section_header(
                "本地启动检查",
                Some("状态来自当前服务。".into()),
                None,
            ))
            .child(info_row(
                "YAML 配置",
                if s.yaml.is_empty() {
                    "未选择"
                } else {
                    "已选择"
                },
                true,
            ))
            .child(info_row("内核状态", commands::phase_label(&s), true))
            .child(info_row(
                "流量采样",
                if s.rate.is_some() {
                    "已收到"
                } else {
                    "等待采样"
                },
                true,
            )),
    ))
}
#[test]
fn http_latency() {
    let m = Measurement::parse("200 0.328").unwrap();
    assert_eq!(m.ms, 328);
    assert!(Measurement::parse("000 1").is_err());
}
