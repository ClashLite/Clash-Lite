//! Process-wide bridge between the service thread and the NSH window.
use crate::connections::Flow;
use crate::proxy::Snapshot;
use crate::service::{Action, Message, Status};
use std::{
    path::PathBuf,
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc::Sender,
    },
};

struct State {
    tx: Option<Sender<Message>>,
    pending: Vec<Message>,
    status: Status,
    groups: Option<Snapshot>,
    flows: Vec<Flow>,
    flow_error: Option<String>,
    awaiting_profile: bool,
    saw_running: bool,
    saw_prompt: bool,
    local_once: bool,
    dir: PathBuf,
}

fn state() -> &'static Mutex<State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(|| {
        Mutex::new(State {
            tx: None,
            pending: Vec::new(),
            status: Status::default(),
            groups: None,
            flows: Vec::new(),
            flow_error: None,
            awaiting_profile: true,
            saw_running: false,
            saw_prompt: false,
            local_once: false,
            dir: PathBuf::new(),
        })
    })
}

static SHOW: AtomicBool = AtomicBool::new(false);
static START_OPEN: AtomicBool = AtomicBool::new(true);
static QUIT: AtomicBool = AtomicBool::new(false);
static WAKE: OnceLock<async_channel::Sender<()>> = OnceLock::new();
static WAKE_RX: Mutex<Option<async_channel::Receiver<()>>> = Mutex::new(None);

pub(crate) fn install(dir: PathBuf, local_once: bool, open_window: bool) {
    let (tx, rx) = async_channel::bounded(32);
    WAKE.set(tx).expect("session wake");
    let mut state = state().lock().expect("session");
    state.local_once = local_once;
    state.dir = dir;
    START_OPEN.store(open_window, Ordering::Relaxed);
    *WAKE_RX.lock().expect("wake") = Some(rx);
}

pub(crate) fn start_open() -> bool {
    START_OPEN.load(Ordering::Relaxed)
}

pub(crate) fn take_wake() -> async_channel::Receiver<()> {
    WAKE_RX.lock().expect("wake").take().expect("session wake")
}

pub(crate) fn data_dir() -> PathBuf {
    state().lock().expect("session").dir.clone()
}

fn wake_sender() -> &'static async_channel::Sender<()> {
    WAKE.get().expect("session wake")
}

pub(crate) fn poke() {
    let _ = wake_sender().try_send(());
}

pub(crate) fn bind_commands(tx: Sender<Message>) {
    let mut state = state().lock().expect("session");
    let pending = std::mem::take(&mut state.pending);
    state.tx = Some(tx.clone());
    drop(state);
    for msg in pending {
        let _ = tx.send(msg);
    }
}

pub(crate) fn send(msg: Message) {
    let mut state = state().lock().expect("session");
    if let Some(tx) = state.tx.clone() {
        drop(state);
        let _ = tx.send(msg);
    } else {
        state.pending.push(msg);
    }
}

pub(crate) fn note_status(status: Status) {
    let mut state = state().lock().expect("session");
    if state.awaiting_profile && !status.yaml.is_empty() {
        state.awaiting_profile = false;
        if status.phase == "idle" && status.available {
            let action = if state.local_once {
                state.local_once = false;
                Action::Start
            } else {
                Action::Startup
            };
            if let Some(tx) = state.tx.clone() {
                let _ = tx.send(Message::Run(action));
            } else {
                state.pending.push(Message::Run(action));
            }
        }
    }
    if status.phase == "running" && !state.saw_running {
        state.saw_running = true;
        let refresh = Message::Proxy(crate::proxy::Request::Refresh);
        if let Some(tx) = state.tx.clone() {
            let _ = tx.send(refresh);
        } else {
            state.pending.push(refresh);
        }
    }
    if status.phase != "running" {
        state.saw_running = false;
    }
    if status.update_prompt && !state.saw_prompt {
        state.saw_prompt = true;
        SHOW.store(true, Ordering::Relaxed);
    }
    if !status.update_prompt {
        state.saw_prompt = false;
    }
    state.status = status;
    poke();
}

pub(crate) fn note_groups(reply: crate::proxy::Reply) {
    if let Ok(snapshot) = reply {
        state().lock().expect("session").groups = Some(snapshot);
        poke();
    }
}

pub(crate) fn note_flows(reply: crate::connections::Response) {
    let mut state = state().lock().expect("session");
    match reply.1 {
        Ok(flows) => {
            state.flows = flows;
            state.flow_error = None;
        }
        Err(err) => state.flow_error = Some(err),
    }
    poke();
}

pub(crate) fn note_quit() {
    QUIT.store(true, Ordering::Relaxed);
    poke();
}

pub(crate) fn quit_requested() -> bool {
    QUIT.load(Ordering::Relaxed)
}

pub(crate) fn take_show() -> bool {
    SHOW.swap(false, Ordering::Relaxed)
}

pub(crate) fn ask_show() {
    SHOW.store(true, Ordering::Relaxed);
    poke();
}

pub(crate) fn status() -> Status {
    state().lock().expect("session").status.clone()
}

pub(crate) fn groups() -> Option<Snapshot> {
    state().lock().expect("session").groups.clone()
}

pub(crate) fn flows() -> (Vec<Flow>, Option<String>) {
    let state = state().lock().expect("session");
    (state.flows.clone(), state.flow_error.clone())
}
