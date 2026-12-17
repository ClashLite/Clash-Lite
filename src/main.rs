#![cfg_attr(windows, windows_subsystem = "windows")]
mod bandwidth;
mod connections;
mod core;
mod geodata;
mod network;
mod panel;
mod platform;
mod preferences;
mod proxy;
mod routing;
mod service;
mod subscriptions;
mod updater;
use serde::{Deserialize, Serialize};
use service::{Action, Message, Status};
use std::{
    io::{BufRead, BufReader, Write},
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
};
use tao::{
    event::{Event, StartCause},
    event_loop::{ControlFlow, EventLoopBuilder},
};
use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuItem},
};

#[derive(Serialize, Deserialize)]
enum Update {
    Groups(proxy::Reply),
    Flows(connections::Response),
    Status(Status),
    Focus,
    Navigate(Page),
    Light,
}
enum Signal {
    Groups(proxy::Reply),
    Flows(connections::Response),
    Show,
    Menu(String),
    #[cfg(debug_assertions)]
    Reload(std::path::PathBuf),
    State(Status),
    Done,
    Closed(u32),
}

/// Only the panel owns a GPU context. Anonymous pipes carry a sanitized snapshot
/// and explicit commands. Neither pipe is exposed as a network service.
struct Panel {
    child: Child,
    input: mpsc::SyncSender<Update>,
}
impl Panel {
    fn open(
        current: &mut Option<Self>,
        executable: &std::path::Path,
        status: &Status,
        commands: mpsc::Sender<Message>,
        proxy: tao::event_loop::EventLoopProxy<Signal>,
    ) -> std::io::Result<()> {
        if let Some(p) = current
            && p.child.try_wait()?.is_none()
            && p.input.try_send(Update::Focus).is_ok()
        {
            return Ok(());
        }
        *current = None;
        let mut child = Command::new(executable)
            .arg("--panel")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let mut writer = child.stdin.take().unwrap();
        let id = child.id();
        let reader = BufReader::new(child.stdout.take().unwrap());
        let (input, rx) = mpsc::sync_channel(4);
        input.send(Update::Status(status.clone())).unwrap();
        thread::spawn(move || {
            for update in rx {
                if serde_json::to_writer(&mut writer, &update).is_err()
                    || writer.write_all(b"\n").is_err()
                {
                    break;
                }
            }
        });
        thread::spawn(move || {
            for line in reader.lines().map_while(Result::ok) {
                if let Ok(msg) = serde_json::from_str(&line)
                    && commands.send(msg).is_err()
                {
                    break;
                }
            }
            let _ = proxy.send_event(Signal::Closed(id));
        });
        *current = Some(Self { child, input });
        Ok(())
    }
}
impl Drop for Panel {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

mod tray;
use preferences::Page;
use tray::Tray;
fn main() {
    if std::env::args_os().any(|s| s == "--panel") {
        return panel::run();
    }
    // Preserve a local-only session across an explicit restart without editing preferences.
    let local_once = std::env::args_os().any(|s| s == "--local-once");
    let silent = std::env::args_os().any(|s| s == "--tray");
    let dev = cfg!(debug_assertions) && std::env::args_os().any(|s| s == "--dev-host");
    let dir = dirs::data_local_dir().expect("local data").join(if dev {
        "app.clashlite.dev/core"
    } else {
        "app.clashlite.desktop/core"
    });
    #[cfg(windows)]
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--proxy-guard")) {
        network::guard_main(&dir);
        return;
    }
    std::fs::create_dir_all(&dir).expect("local storage");
    let events = EventLoopBuilder::<Signal>::with_user_event().build();
    #[cfg(target_os = "macos")]
    let events = {
        use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
        let mut events = events;
        events.set_activation_policy(ActivationPolicy::Accessory);
        events
    };

    let proxy = events.create_proxy();
    if !platform::primary(&dir, silent, move || {
        let _ = proxy.send_event(Signal::Show);
    })
    .expect("instance")
    {
        return;
    }
    let state = events.create_proxy();
    let done = events.create_proxy();
    let replies = events.create_proxy();
    let flows = events.create_proxy();
    let tx = service::start(
        dir.clone(),
        move |s| {
            let _ = state.send_event(Signal::State(s));
        },
        move |r| {
            let _ = replies.send_event(Signal::Groups(r));
        },
        move |r| {
            let _ = flows.send_event(Signal::Flows(r));
        },
        move || {
            let _ = done.send_event(Signal::Done);
        },
    );
    let proxy = events.create_proxy();
    let mut awaiting_profile = true;
    TrayIconEvent::set_event_handler(Some(move |e| {
        if matches!(
            e,
            TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            }
        ) {
            let _ = proxy.send_event(Signal::Show);
        }
    }));
    let proxy = events.create_proxy();
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
        let _ = proxy.send_event(Signal::Menu(e.id.0));
    })));
    let executable = std::env::current_exe().expect("application path");
    #[cfg(debug_assertions)]
    if dev {
        // Only the development launcher owns this pipe. EOF also covers Ctrl+C.
        let proxy = events.create_proxy();
        let commands = tx.clone();
        let host = executable.clone();
        thread::spawn(move || {
            for line in std::io::stdin().lock().lines().map_while(Result::ok) {
                if !matches!(line.as_str(), "panel-a" | "panel-b") {
                    break;
                }
                let path = host.with_file_name(line + std::env::consts::EXE_SUFFIX);
                if proxy.send_event(Signal::Reload(path)).is_err() {
                    return;
                }
            }
            let _ = commands.send(Message::Quit);
        });
    }
    #[cfg(debug_assertions)]
    let mut executable = executable;
    let mut tray = None;
    let mut status = Status::default();
    let mut panel: Option<Panel> = None;
    let proxy = events.create_proxy();
    events.run(move |e, _, flow| {
        *flow = ControlFlow::Wait;
        match e {
            Event::NewEvents(StartCause::Init) => {
                let icon = Tray::new();
                icon.refresh(&status);
                tray = Some(icon);
                if !silent {
                    let _ = proxy.send_event(Signal::Show);
                }
            }
            #[cfg(debug_assertions)]
            Event::UserEvent(Signal::Reload(path)) => {
                executable = path;
                if panel.take().is_some() {
                    let _ = proxy.send_event(Signal::Show);
                }
            }
            Event::UserEvent(Signal::Menu(id)) => match id.as_str() {
                "light" => {
                    if let Some(p) = &panel {
                        let _ = p.input.try_send(Update::Light);
                    }
                }
                "bin" | "profiles" | "data" => tray::open_folder(&id, &dir, &executable),
                "open" | "files" | "nodes" | "links" | "logs" | "settings" => {
                    let page = match id.as_str() {
                        "files" => Page::Files,
                        "nodes" => Page::Proxy,
                        "links" => Page::Links,
                        "logs" => Page::Logs,
                        "settings" => Page::Settings,
                        _ => Page::Home,
                    };
                    if Panel::open(&mut panel, &executable, &status, tx.clone(), proxy.clone())
                        .is_ok()
                        && let Some(p) = &panel
                    {
                        let _ = p.input.try_send(Update::Navigate(page));
                    }
                }
                _ => {
                    if let Some(msg) = tray::command(&id, &status) {
                        if matches!(msg, Message::Network(_)) && tray::can_start(&status) {
                            let _ = tx.send(Message::Run(Action::Start));
                        }
                        let _ = tx.send(msg);
                    }
                    if let Some(tray) = &tray {
                        tray.refresh(&status);
                    }
                }
            },
            Event::UserEvent(Signal::Show) => {
                if Panel::open(&mut panel, &executable, &status, tx.clone(), proxy.clone()).is_err()
                    && let Some(tray) = &tray
                {
                    tray.label.set_text("面板启动失败");
                }
            }
            Event::UserEvent(Signal::Flows(r)) => {
                if let Some(p) = &panel {
                    let _ = p.input.try_send(Update::Flows(r));
                }
            }
            Event::UserEvent(Signal::Groups(reply)) => {
                if status.phase == "running"
                    && let Some(tray) = &tray
                    && let Ok(data) = &reply
                    && data.rules.is_none()
                {
                    tray.groups(Some(data));
                }
                if let Some(p) = &panel {
                    let _ = p.input.try_send(Update::Groups(reply));
                }
            }
            Event::UserEvent(Signal::State(s)) => {
                // Wait for the first imported profile on a fresh install. A manual
                // stop or a failed start must never trigger an automatic retry.
                if awaiting_profile && !s.yaml.is_empty() {
                    awaiting_profile = false;
                    if s.phase == "idle" && s.available {
                        let _ = tx.send(Message::Run(if local_once {
                            Action::Start
                        } else {
                            Action::Startup
                        }));
                    }
                }
                if s.phase == "running" && status.phase != "running" {
                    let _ = tx.send(Message::Proxy(proxy::Request::Refresh));
                }
                if (s.phase != status.phase
                    || s.mode != status.mode
                    || s.library != status.library
                    || s.network_error != status.network_error
                    || s.network != status.network
                    || s.error != status.error
                    || s.available != status.available
                    || s.yaml != status.yaml)
                    && let Some(tray) = &tray
                {
                    tray.refresh(&s)
                }
                if let Some(p) = &mut panel {
                    if p.child.try_wait().ok().flatten().is_some() {
                        panel = None
                    } else {
                        let _ = p.input.try_send(Update::Status(s.clone()));
                    }
                }
                if s.update_prompt && !status.update_prompt {
                    let _ = proxy.send_event(Signal::Show);
                }
                status = s;
            }
            Event::UserEvent(Signal::Closed(id)) => {
                if panel.as_ref().is_some_and(|p| p.child.id() == id) {
                    panel = None
                }
            }
            Event::UserEvent(Signal::Done) => {
                drop(panel.take());
                drop(tray.take());
                *flow = ControlFlow::Exit;
            }
            _ => {}
        }
    })
}
