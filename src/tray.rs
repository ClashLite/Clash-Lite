use super::*;
use tray_icon::menu::{CheckMenuItem, PredefinedMenuItem, Submenu};

const MODES: [(&str, &str); 3] = [("rule", "规则"), ("global", "全局"), ("direct", "直连")];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TrayColor {
    Neutral,
    System,
    Tun,
}

impl TrayColor {
    fn from_status(s: &Status) -> Self {
        if s.phase != "running" {
            return Self::Neutral;
        }
        match s.network {
            network::Mode::Local => Self::Neutral,
            network::Mode::System => Self::System,
            network::Mode::Tun | network::Mode::Both => Self::Tun,
        }
    }

    fn pixels(self) -> Vec<u8> {
        let mut pixels = include_bytes!(concat!(env!("OUT_DIR"), "/tray.rgba")).to_vec();
        // Tint only active modes so the original mark remains unchanged.
        // Use a dark sail on yellow for contrast at small tray sizes.
        let (base, sail): ([u8; 3], [u8; 3]) = match self {
            Self::Neutral => return pixels,
            Self::System => ([255, 205, 14], [26, 31, 44]),
            Self::Tun => ([0, 135, 80], [255; 3]),
        };
        for pixel in pixels.as_chunks_mut::<4>().0 {
            let [r, g, b, _] = *pixel;
            let luma = (54 * u32::from(r) + 183 * u32::from(g) + 19 * u32::from(b)) / 256;
            let light = if self == Self::System {
                (luma.saturating_sub(35) * 2).min(255)
            } else {
                (luma * 3 / 2).min(255)
            };
            for ((channel, tint), ink) in pixel.iter_mut().zip(base).zip(sail) {
                *channel = ((u32::from(tint) * (255 - light) + u32::from(ink) * light) / 255) as u8;
            }
        }
        pixels
    }

    fn icon(self) -> Icon {
        Icon::from_rgba(self.pixels(), 64, 64).expect("64x64 tray mark")
    }
}

pub(super) struct Tray {
    icon: tray_icon::TrayIcon,
    color: std::cell::Cell<TrayColor>,
    pub label: MenuItem,
    start: MenuItem,
    stop: MenuItem,
    restart: MenuItem,
    modes: Submenu,
    choices: Vec<CheckMenuItem>,
    profiles: Submenu,
    proxies: Submenu,
    system: CheckMenuItem,
    tun: CheckMenuItem,
}

pub(super) fn can_start(s: &Status) -> bool {
    s.phase == "idle" && s.available && !s.yaml.is_empty() && !s.library.busy
}
fn clear(menu: &Submenu) {
    for i in (0..menu.items().len()).rev() {
        menu.remove_at(i);
    }
}
fn caption(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(64)
        .collect::<String>()
        .replace('&', "&&")
}
impl Tray {
    pub fn new() -> Self {
        let item = |id, text| MenuItem::with_id(id, text, true, None);
        let separator = PredefinedMenuItem::separator;
        let label = item("state", "已停止");
        label.set_enabled(false);
        let start = item("start", "启动");
        let stop = item("stop", "停止");
        let restart = item("restart", "重启");
        let modes = Submenu::new("出站模式", true);
        let choices = MODES
            .iter()
            .map(|&(mode, title)| {
                let choice = CheckMenuItem::with_id(mode, title, true, false, None);
                modes.append(&choice).unwrap();
                choice
            })
            .collect();
        let profiles = Submenu::new("订阅", true);
        let proxies = Submenu::new("代理", true);
        let system = CheckMenuItem::with_id("system", "系统代理", false, false, None);
        let tun = CheckMenuItem::with_id("tun", "TUN 模式", false, false, None);
        let folders = Submenu::with_items(
            "打开目录",
            true,
            &[
                &item("data", "数据目录"),
                &item("profiles", "订阅目录"),
                &item("bin", "程序目录"),
            ],
        )
        .unwrap();
        let more = Submenu::with_items(
            "更多",
            true,
            &[
                &label,
                &start,
                &stop,
                &restart,
                &separator(),
                &item("links", "连接"),
                &item("logs", "日志"),
                &item("settings", "设置"),
            ],
        )
        .unwrap();
        let menu = Menu::with_items(&[
            &item("open", "仪表板"),
            &separator(),
            &modes,
            &separator(),
            &profiles,
            &proxies,
            &separator(),
            &system,
            &tun,
            &separator(),
            &item("light", "轻量模式"),
            &folders,
            &more,
            &separator(),
            &item("quit", "退出"),
        ])
        .unwrap();
        let icon = TrayIconBuilder::new()
            .with_icon(TrayColor::Neutral.icon())
            .with_tooltip("Clash Lite")
            .with_menu(Box::new(menu))
            .with_menu_on_left_click(cfg!(target_os = "linux"))
            .build()
            .unwrap();
        let tray = Self {
            icon,
            color: std::cell::Cell::new(TrayColor::Neutral),
            label,
            start,
            stop,
            restart,
            modes,
            choices,
            profiles,
            proxies,
            system,
            tun,
        };
        tray.groups(None);
        tray
    }
    pub fn groups(&self, data: Option<&proxy::Snapshot>) {
        clear(&self.proxies);
        self.proxies
            .append(&MenuItem::with_id("nodes", "管理代理", true, None))
            .unwrap();
        let Some(data) = data else { return };
        // Bound native menu resources for large subscriptions. The panel has the full list.
        for g in data
            .groups
            .iter()
            .filter(|g| g.selectable() && (g.name != "GLOBAL" || data.mode == "global"))
            .take(12)
        {
            let menu = Submenu::new(caption(&g.name), true);
            for node in g.members.iter().take(32) {
                let id = serde_json::to_string(&(&g.name, node)).unwrap();
                let marker = if node == &g.now { "✓  " } else { "    " };
                menu.append(&MenuItem::with_id(
                    id,
                    format!("{marker}{}", caption(node)),
                    true,
                    None,
                ))
                .unwrap();
            }
            if g.members.len() > 32 {
                menu.append(&MenuItem::with_id("nodes", "查看全部…", true, None))
                    .unwrap();
            }
            self.proxies.append(&menu).unwrap();
        }
    }
    pub fn refresh(&self, s: &Status) {
        let color = TrayColor::from_status(s);
        if color != self.color.get() && self.icon.set_icon(Some(color.icon())).is_ok() {
            self.color.set(color);
        }
        let running = s.phase == "running";
        let text = match s.phase.as_str() {
            "starting" => "校验中",
            "running" if s.network_error.is_some() => "运行中 · 请检查网络接入",
            "running" => match s.network {
                network::Mode::System => "运行中 · 系统代理",
                network::Mode::Tun => "运行中 · TUN",
                network::Mode::Local => "运行中 · 系统代理和 TUN 均未开启",
                network::Mode::Both => "运行中 · 系统代理 + TUN",
            },
            _ if s.error.is_some() => "启动异常",
            _ => "已停止",
        };
        self.label.set_text(text);
        self.start.set_enabled(can_start(s));
        self.stop.set_enabled(running);
        self.restart.set_enabled(running);
        let _ = self.icon.set_tooltip(Some(format!("Clash Lite · {text}")));
        let mut name = "出站模式".to_string();
        for ((mode, title), choice) in MODES.iter().zip(&self.choices) {
            let checked = running && s.mode == *mode;
            choice.set_checked(checked);
            if checked {
                name = format!("出站模式 ({title})");
            }
        }
        self.modes.set_text(name);
        self.modes.set_enabled(running);
        self.system.set_enabled(
            cfg!(windows) && !s.recovery && (can_start(s) || (running && s.http_port.is_some())),
        );
        self.tun.set_enabled(
            cfg!(windows) && (can_start(s) || running) && (!s.recovery || s.network.tun()),
        );
        self.system.set_checked(s.network.system());
        self.tun.set_checked(s.network.tun());
        clear(&self.profiles);
        self.profiles
            .append(&MenuItem::with_id("files", "管理订阅", true, None))
            .unwrap();
        for card in s.library.cards.iter().take(40) {
            self.profiles
                .append(&CheckMenuItem::with_id(
                    format!("sub:{}", card.id),
                    caption(&card.name),
                    !s.library.busy && !card.active,
                    card.active,
                    None,
                ))
                .unwrap();
        }
        if !running {
            self.groups(None);
        }
    }
}
pub(super) fn command(id: &str, s: &Status) -> Option<Message> {
    use proxy::Request;
    Some(match id {
        "start" => Message::Run(Action::Start),
        "stop" => Message::Run(Action::Stop),
        "restart" => Message::Run(Action::Restart),
        "quit" => Message::Quit,
        "system" => Message::Network(s.network.with_system(!s.network.system())),
        "tun" => Message::Network(s.network.with_tun(!s.network.tun())),
        "rule" | "global" | "direct" => Message::Proxy(Request::Mode(id.into())),
        _ if id.starts_with("sub:") => {
            Message::Subscription(subscriptions::Operation::Select(id[4..].parse().ok()?))
        }
        _ => {
            let (group, node) = serde_json::from_str::<(String, String)>(id).ok()?;
            Message::Proxy(Request::Select(group, node))
        }
    })
}

pub(super) fn open_folder(id: &str, dir: &std::path::Path, exe: &std::path::Path) {
    let folder = match id {
        "bin" => exe.parent().unwrap_or(dir).to_owned(),
        "profiles" => dir.join("profiles"),
        _ => dir.to_owned(),
    };
    reveal_folder(&folder);
}

pub(super) fn reveal_folder(folder: &std::path::Path) {
    if std::fs::create_dir_all(folder).is_ok() {
        let opener = if cfg!(windows) {
            "explorer.exe"
        } else if cfg!(target_os = "macos") {
            "open"
        } else {
            "xdg-open"
        };
        let _ = Command::new(opener).arg(folder).spawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tray_commands_preserve_other_switch_and_names() {
        let s = Status {
            network: network::Mode::Tun,
            ..Default::default()
        };
        assert!(matches!(
            command("system", &s),
            Some(Message::Network(network::Mode::Both))
        ));
        assert!(matches!(
            command("tun", &s),
            Some(Message::Network(network::Mode::Local))
        ));
        assert!(matches!(
            command("sub:7", &s),
            Some(Message::Subscription(subscriptions::Operation::Select(7)))
        ));
        let id = serde_json::to_string(&("A:B", "香港 & 01")).unwrap();
        assert!(
            matches!(command(&id,&s),Some(Message::Proxy(proxy::Request::Select(g,n))) if g=="A:B"&&n=="香港 & 01")
        );
    }
    #[test]
    fn tray_color_tracks_running_network_and_preserves_alpha() {
        use network::Mode::*;
        let mut s = Status {
            phase: "running".into(),
            ..Default::default()
        };
        for (mode, want) in [
            (Local, TrayColor::Neutral),
            (System, TrayColor::System),
            (Tun, TrayColor::Tun),
            (Both, TrayColor::Tun),
        ] {
            s.network = mode;
            assert_eq!(TrayColor::from_status(&s), want);
        }
        for phase in ["idle", "starting"] {
            s.phase = phase.into();
            assert_eq!(TrayColor::from_status(&s), TrayColor::Neutral);
        }
        let original = include_bytes!(concat!(env!("OUT_DIR"), "/tray.rgba"));
        for variant in [TrayColor::Neutral, TrayColor::System, TrayColor::Tun] {
            let pixels = variant.pixels();
            assert_eq!(pixels.len(), original.len());
            assert!(
                pixels
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .zip(original.as_chunks::<4>().0)
                    .all(|(a, b)| a[3] == b[3])
            );
            let sample = &pixels[4 * (32 * 64 + 8)..];
            match variant {
                TrayColor::Neutral => assert_eq!(pixels.as_slice(), original.as_slice()),
                TrayColor::System => assert!(sample[0] > 240 && sample[1] > 185 && sample[2] < 60),
                TrayColor::Tun => assert!(sample[1] > sample[2] + 35),
            }
        }
    }
    #[cfg(windows)]
    #[test]
    #[ignore = "creates a temporary native tray icon"]
    fn windows_tray_state() {
        let tray = Tray::new();
        let s = Status {
            phase: "running".into(),
            mode: "rule".into(),
            http_port: Some(17890),
            network: network::Mode::System,
            ..Default::default()
        };
        tray.refresh(&s);
        assert!(tray.system.is_enabled() && tray.system.is_checked());
        assert!(!tray.tun.is_checked());
        assert!(tray.choices[0].is_checked());
        assert_eq!(tray.modes.text(), "出站模式 (规则)");
        assert_eq!(tray.color.get(), TrayColor::System);
        for mode in [
            network::Mode::Tun,
            network::Mode::Both,
            network::Mode::Local,
        ] {
            let mut next = s.clone();
            next.network = mode;
            tray.refresh(&next);
            assert_eq!(tray.color.get(), TrayColor::from_status(&next));
            assert_eq!(tray.system.is_checked(), mode.system());
            assert_eq!(tray.tun.is_checked(), mode.tun());
        }
        let data = proxy::Snapshot {
            groups: vec![proxy::Group {
                name: "组".into(),
                kind: "Selector".into(),
                members: vec!["A".into(), "B".into()],
                ..Default::default()
            }],
            ..Default::default()
        };
        tray.groups(Some(&data));
        assert_eq!(tray.proxies.items().len(), 2);
        tray.refresh(&Status::default());
        assert_eq!(tray.proxies.items().len(), 1);
        assert!(!tray.system.is_enabled() && !tray.system.is_checked());
        tray.refresh(&Status {
            phase: "idle".into(),
            available: true,
            yaml: "test".into(),
            ..Default::default()
        });
        assert!(tray.system.is_enabled() && tray.tun.is_enabled());
        tray.refresh(&Status {
            phase: "running".into(),
            http_port: Some(7891),
            ..Default::default()
        });
        assert!(tray.system.is_enabled() && !tray.system.is_checked());
        assert!(tray.tun.is_enabled() && !tray.tun.is_checked());
    }
}
