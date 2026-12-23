//! Process-wide bridge between the service thread and the NSH window.
use crate::connections::Flow;
use crate::proxy::Snapshot;
use crate::service::{Action, Message, Phase, Status};
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
        mpsc::Sender,
    },
};

struct State {
    page: crate::preferences::Page,
    tx: Option<Sender<Message>>,
    pending: Vec<Message>,
    // UI readers share these snapshots. Updates mutate only while no reader
    // holds a clone, or copy once per update rather than once per read.
    status: Arc<Status>,
    toast: Option<String>,
    // Counts the manual library operations the service finished, seen before the UI
    // coalesces their snapshots. A caller compares it with what it saw when submitting.
    library_results: u64,
    groups: Option<Arc<Snapshot>>,
    providers: Option<Arc<Vec<crate::proxy::Provider>>>,
    providers_requested: bool,
    provider_busy: Option<String>,
    rules: Arc<Vec<crate::routing::Rule>>,
    route_targets: Arc<Vec<(String, bool)>>,
    error: Option<String>,
    events: Arc<std::collections::VecDeque<(u64, &'static str, String)>>,
    core_logs: Arc<std::collections::VecDeque<crate::logs::Entry>>,
    quiet: u8,
    last: Option<std::time::Instant>,
    flows: Arc<Vec<Arc<Flow>>>,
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
            page: Default::default(),
            tx: None,
            pending: Vec::new(),
            status: Arc::default(),
            toast: None,
            library_results: 0,
            groups: None,
            providers: None,
            providers_requested: false,
            provider_busy: None,
            rules: Arc::default(),
            route_targets: Arc::default(),
            error: None,
            events: Arc::default(),
            core_logs: Arc::default(),
            quiet: 0,
            last: None,
            flows: Arc::default(),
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

static FLOWS_DIRTY: AtomicBool = AtomicBool::new(false);
pub(crate) fn take_flow_change() -> bool {
    FLOWS_DIRTY.swap(false, Ordering::AcqRel)
}
pub(crate) fn rate() -> Option<crate::core::Rate> {
    state().lock().unwrap().status.rate
}
// Keep subscription cards, settings and update notes out of the per-second UI path.
pub(crate) struct HomeTraffic {
    pub rate: Option<crate::core::Rate>,
    pub samples: std::collections::VecDeque<(u64, u64)>,
    pub traffic: Arc<crate::traffic::Summary>,
}

pub(crate) fn home_traffic() -> HomeTraffic {
    let state = state().lock().expect("session");
    let s = &state.status;
    HomeTraffic {
        rate: s.rate,
        samples: s.samples.clone(),
        traffic: s.traffic.clone(),
    }
}

static HOME_DIRTY: AtomicBool = AtomicBool::new(false);
pub(crate) fn take_home_sample() -> bool {
    HOME_DIRTY.swap(false, Ordering::AcqRel)
}
static SHELL_DIRTY: AtomicBool = AtomicBool::new(true);
pub(crate) fn take_shell_change() -> bool {
    SHELL_DIRTY.swap(false, Ordering::AcqRel)
}
pub(crate) fn poke() {
    SHELL_DIRTY.store(true, Ordering::Release);
    // Mutation helpers are also exercised by isolated feature tests before a runtime is
    // bound; waking is best-effort and must not turn a successful save into a panic.
    if let Some(sender) = WAKE.get() {
        let _ = sender.try_send(());
    }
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

pub(crate) fn set_page(page: crate::preferences::Page) {
    state().lock().expect("session").page = page;
}

impl State {
    fn release_ui_caches(&mut self) {
        PAUSED.store(false, Ordering::Relaxed);
        self.flows = Arc::default();
        self.flow_error = None;
        self.last = None;
        self.quiet = 0;
        self.rules = Arc::default();
        self.route_targets = Arc::default();
        self.providers = None;
        self.providers_requested = false;
    }
}

/// Drops UI-only snapshots once the window closes so idle/tray mode does not
/// retain connection lists, parsed rules, or provider lists.
pub(crate) fn release_ui_caches() {
    state().lock().expect("session").release_ui_caches();
}
pub(crate) static INITIALIZED: AtomicBool = AtomicBool::new(false);
pub(crate) fn take_toast() -> Option<String> {
    state().lock().expect("session").toast.take()
}

/// How many manual library operations have finished so far.
pub(crate) fn library_results() -> u64 {
    state().lock().expect("session").library_results
}

// Capture completions before the UI coalesces busy and finished snapshots.
fn completion<'a>(old: &Status, new: &'a Status) -> Option<&'a str> {
    if let Some(msg) = new.notice.as_deref() {
        return Some(msg);
    }
    if !new.library.busy
        && !new.library.automatic
        && (old.library.busy || old.library.result != new.library.result)
        && let Some(Ok(msg) | Err(msg)) = &new.library.result
    {
        return Some(msg);
    }
    if !new.geo.busy
        && new.geo.result != old.geo.result
        && let Some(Ok(msg) | Err(msg)) = new.geo.result
    {
        return Some(msg);
    }
    let report = &new.bandwidth;
    (!report.running
        && !report.message.is_empty()
        && (old.bandwidth.running || old.bandwidth.message != report.message))
        .then_some(report.message.as_str())
}

/// Whether a published status finishes a library operation. Unlike `completion` this
/// also counts automatic results and results nobody is shown, so a caller can tell
/// its own operation's answer from an older one.
fn finished_library_operation(old: &Status, new: &Status) -> bool {
    !new.library.busy
        && new.library.result.is_some()
        && (old.library.busy || old.library.result != new.library.result)
}

pub(crate) fn note_status(mut status: Status) {
    let mut state = state().lock().expect("session");
    use crate::preferences::Page;
    let changed =
        status.library.cards != state.status.library.cards || status.yaml != state.status.yaml;
    if changed || state.status.phase != status.phase {
        state.groups = None;
        state.providers = None;
        state.providers_requested = false;
        state.provider_busy = None;
        state.flows = Arc::default();
        FLOWS_DIRTY.store(true, Ordering::Release);
        state.last = None;
        state.quiet = 0;
        state.flow_error = None;
        state.error = None;
        if changed {
            state.rules = Arc::default();
            state.route_targets = Arc::default();
        }
    }
    if state.status.phase != status.phase || status.network != state.status.network {
        state.log("INFO", crate::commands::phase_label(&status));
    }
    if status.error != state.status.error
        && let Some(e) = &status.error
    {
        state.log("ERROR", e.clone());
    }
    if status.network_error != state.status.network_error
        && let Some(e) = &status.network_error
    {
        state.log("WARN", e.clone());
    }
    let toast = completion(&state.status, &status).map(str::to_owned);
    let notify = toast.is_some() && VISIBLE.load(Ordering::Relaxed);
    if notify {
        state.toast = toast;
    }
    if finished_library_operation(&state.status, &status) {
        state.library_results = state.library_results.wrapping_add(1);
    }
    if let Some(n) = status.notice.take() {
        state.log("INFO", n);
    }
    if status.save_failed && !state.status.save_failed {
        state.log("ERROR", crate::i18n::t().common.save_failed.into());
    }
    if status.library.result != state.status.library.result
        && let Some(r) = &status.library.result
    {
        match r {
            Ok(t) => state.log("INFO", t.clone()),
            Err(e) => state.log("ERROR", e.clone()),
        }
    }
    if status.bandwidth.message != state.status.bandwidth.message
        && !status.bandwidth.message.is_empty()
    {
        state.log("INFO", status.bandwidth.message.clone());
    }
    // Each failed repair step is logged on its own so the record outlives the toast.
    if status.repair != state.status.repair
        && let Some(report) = &status.repair
    {
        for step in report.steps.iter().filter(|s| s.result.is_err()) {
            state.log(
                "ERROR",
                format!(
                    "{}: {}",
                    step.step.label(),
                    step.result.as_ref().err().map_or("", String::as_str)
                ),
            );
        }
    }
    if VISIBLE.load(Ordering::Relaxed)
        && let Some(tx) = &state.tx
    {
        if changed && matches!(state.page, Page::Rules | Page::Proxy | Page::Test) {
            let _ = tx.send(Message::Proxy(crate::proxy::Request::Refresh));
            if state.page == Page::Rules {
                let _ = tx.send(Message::ReadRules);
            }
        }
        if status.phase == Phase::Running
            && state.page == Page::Links
            && !PAUSED.load(Ordering::Relaxed)
            && state
                .last
                .is_none_or(|t| t.elapsed().as_millis() >= 850 * (1 + u128::from(state.quiet / 3)))
        {
            let _ = tx.send(Message::Connections(0));
        }
    }
    if state.awaiting_profile && !status.yaml.is_empty() {
        state.awaiting_profile = false;
        if status.phase == Phase::Idle && status.available && status.prefs.startup_running {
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
    if status.phase == Phase::Running && !state.saw_running {
        state.saw_running = true;
        let refresh = Message::Proxy(crate::proxy::Request::Refresh);
        if let Some(tx) = state.tx.clone() {
            let _ = tx.send(refresh);
        } else {
            state.pending.push(refresh);
        }
    }
    if status.phase != Phase::Running {
        state.saw_running = false;
    }
    if (status.update_prompt || status.update_confirm) && !state.saw_prompt {
        state.saw_prompt = true;
        SHOW.store(true, Ordering::Relaxed);
    }
    if !status.update_prompt && !status.update_confirm {
        state.saw_prompt = false;
    }
    // A sample updates the live widgets without rebuilding the page or its editors.
    let initial = !INITIALIZED.swap(true, Ordering::Release);
    if !initial && !notify && !SHOW.load(Ordering::Relaxed) {
        let rate_changed = status.rate != state.status.rate;
        if state.status.same_without_live_samples(&status) {
            let visible = VISIBLE.load(Ordering::Relaxed);
            let live = visible && (state.page == Page::Home || rate_changed);
            state.status = Arc::new(status);
            if live {
                HOME_DIRTY.store(true, Ordering::Release);
            }
            if live || (rate_changed && TRAY_SPEED.load(Ordering::Relaxed)) {
                let _ = wake_sender().try_send(());
            }
            return;
        }
    }
    state.status = Arc::new(status);
    poke();
}

pub(crate) static TRAY_SPEED: AtomicBool = AtomicBool::new(false);
pub(crate) static PAUSED: AtomicBool = AtomicBool::new(false);
pub(crate) static VISIBLE: AtomicBool = AtomicBool::new(false);
impl State {
    fn log(&mut self, level: &'static str, msg: String) {
        let events = Arc::make_mut(&mut self.events);
        events.truncate(299);
        events.push_front((crate::subscriptions::now(), level, msg));
    }

    fn push_core_logs(&mut self, entries: impl IntoIterator<Item = crate::logs::Entry>) {
        let logs = Arc::make_mut(&mut self.core_logs);
        for entry in entries {
            if logs.len() == CORE_LOG_LIMIT {
                logs.pop_back();
            }
            logs.push_front(entry);
        }
    }
}
pub(crate) fn events() -> Arc<std::collections::VecDeque<(u64, &'static str, String)>> {
    Arc::clone(&state().lock().unwrap().events)
}
pub(crate) fn clear() {
    let mut state = state().lock().unwrap();
    state.events = Arc::default();
    state.core_logs = Arc::default();
    drop(state);
    poke();
}
const CORE_LOG_LIMIT: usize = 1000;
pub(crate) fn note_core_logs(entries: Vec<crate::logs::Entry>) {
    let mut state = state().lock().unwrap();
    state.push_core_logs(entries);
    let shown = state.page == crate::preferences::Page::Logs && VISIBLE.load(Ordering::Relaxed);
    drop(state);
    if shown {
        poke();
    }
}
pub(crate) fn core_logs() -> Arc<std::collections::VecDeque<crate::logs::Entry>> {
    Arc::clone(&state().lock().unwrap().core_logs)
}
pub(crate) fn route_targets() -> Arc<Vec<(String, bool)>> {
    Arc::clone(&state().lock().unwrap().route_targets)
}
pub(crate) fn rules() -> Arc<Vec<crate::routing::Rule>> {
    Arc::clone(&state().lock().unwrap().rules)
}
pub(crate) fn error() -> Option<String> {
    state().lock().unwrap().error.clone()
}
pub(crate) fn groups_stale() -> bool {
    let s = state().lock().unwrap();
    s.error.is_some() && s.groups.is_some()
}
impl State {
    fn apply_groups(&mut self, reply: crate::proxy::Reply) {
        match reply {
            Ok(mut snap) => {
                self.error = None;
                if let Some(providers) = snap.providers.take() {
                    self.providers = Some(Arc::new(providers));
                    self.provider_busy = None;
                } else if let Some(rules) = snap.rules.take() {
                    self.rules = Arc::new(rules);
                    // Only names declared in the profile pass routing::check_target.
                    let groups: std::collections::HashSet<_> =
                        snap.groups.into_iter().map(|g| g.name).collect();
                    let mut targets: Vec<_> = snap
                        .nodes
                        .into_keys()
                        .filter(|n| n != "DIRECT" && crate::routing::valid_field(n))
                        .map(|n| {
                            let group = groups.contains(&n);
                            (n, group)
                        })
                        .collect();
                    targets.sort_by_key(|(_, group)| !group);
                    self.route_targets = Arc::new(targets);
                } else {
                    if let Some(active_id) = self
                        .status
                        .library
                        .cards
                        .iter()
                        .find(|c| c.active)
                        .map(|c| c.id)
                    {
                        crate::delay_cache::sync(active_id, &mut snap, crate::subscriptions::now());
                    }
                    self.groups = Some(Arc::new(snap));
                }
            }
            Err(e) => {
                self.log("WARN", e.clone());
                self.error = Some(e);
                self.provider_busy = None;
            }
        }
    }
}

pub(crate) fn note_groups(reply: crate::proxy::Reply) {
    state().lock().unwrap().apply_groups(reply);
    poke();
}
/// The list is read once per running core; returns `None` until it arrives.
pub(crate) fn providers() -> Option<Arc<Vec<crate::proxy::Provider>>> {
    let mut s = state().lock().unwrap();
    if s.providers.is_none() && !s.providers_requested && s.status.phase == Phase::Running {
        s.providers_requested = true;
        if let Some(tx) = s.tx.clone() {
            let _ = tx.send(Message::Proxy(crate::proxy::Request::Providers));
        }
    }
    s.providers.clone()
}
pub(crate) fn reload_providers() {
    let mut s = state().lock().unwrap();
    s.providers = None;
    s.providers_requested = false;
    drop(s);
    poke();
}
pub(crate) fn provider_busy() -> Option<String> {
    state().lock().unwrap().provider_busy.clone()
}
pub(crate) fn update_provider(kind: crate::proxy::ProviderKind, name: String) {
    let mut s = state().lock().unwrap();
    if s.provider_busy.is_some() {
        return;
    }
    s.provider_busy = Some(name.clone());
    let tx = s.tx.clone();
    drop(s);
    if let Some(tx) = tx {
        let _ = tx.send(Message::Proxy(crate::proxy::Request::UpdateProvider(
            kind, name,
        )));
    }
    poke();
}
fn merge_flows(old: &[Arc<Flow>], new: Vec<Flow>, secs: f64) -> Vec<Arc<Flow>> {
    // Most samples keep the previous order. Index only on the first mismatch.
    let mut index = None;
    new.into_iter()
        .enumerate()
        .map(|(position, mut f)| {
            let mut previous = || {
                if let Some(p) = old.get(position).filter(|p| p.id == f.id) {
                    return Some(p);
                }
                index
                    .get_or_insert_with(|| {
                        old.iter()
                            .map(|p| (&p.id, p))
                            .collect::<std::collections::HashMap<_, _>>()
                    })
                    .get(&f.id)
                    .copied()
            };
            if secs > 0.
                && !f.id.is_empty()
                && !old.is_empty()
                && let Some(p) = previous()
            {
                f.download_rate =
                    Some((f.down.saturating_sub(p.down) as f64 / secs).round() as u64);
                f.upload_rate = Some((f.up.saturating_sub(p.up) as f64 / secs).round() as u64);
                if p.as_ref() == &f {
                    return Arc::clone(p);
                }
            }
            Arc::new(f)
        })
        .collect()
}
pub(crate) fn note_flows(reply: crate::connections::Response) {
    let mut s = state().lock().unwrap();
    if s.status.phase != Phase::Running || PAUSED.load(Ordering::Relaxed) {
        return;
    }
    let now = std::time::Instant::now();
    match reply.1 {
        Ok(flows) => {
            let elapsed = s.last.map_or(0., |t| now.duration_since(t).as_secs_f64());
            let flows = merge_flows(&s.flows, flows, elapsed);
            if s.flows.as_slice() == flows.as_slice() && s.flow_error.is_none() {
                s.last = Some(now);
                s.quiet = (s.quiet + 1).min(9);
                return;
            }
            s.quiet = 0;
            s.flows = Arc::new(flows);
            s.flow_error = None;
        }
        Err(e) => {
            s.flows = Arc::default();
            s.flow_error = Some(e);
        }
    }
    s.last = Some(now);
    FLOWS_DIRTY.store(true, Ordering::Release);
    let _ = wake_sender().try_send(());
}
#[test]
fn completion_only_reports_manual_results_once_per_action() {
    let mut busy = Status::default();
    busy.library.busy = true;
    let mut done = Status::default();
    done.library.result = Some(Ok("fresh".into()));
    assert_eq!(completion(&busy, &done), Some("fresh"));
    assert_eq!(completion(&done, &done), None);
    assert_eq!(completion(&done, &busy), None);
    assert_eq!(completion(&busy, &done), Some("fresh"));
    done.library.automatic = true;
    assert_eq!(completion(&busy, &done), None);
    done.library.automatic = false;
    done.library.result = Some(Err("failed".into()));
    assert_eq!(completion(&busy, &done), Some("failed"));
}

#[test]
fn every_finished_library_operation_counts_once_including_repeats() {
    let idle = Status::default();
    let mut busy = Status::default();
    busy.library.busy = true;
    let mut done = Status::default();
    done.library.result = Some(Err("same".into()));
    assert!(!finished_library_operation(&idle, &idle));
    assert!(!finished_library_operation(&idle, &busy));
    assert!(finished_library_operation(&busy, &done));
    // The same answer to a repeated request is a new completion.
    assert!(!finished_library_operation(&done, &done));
    assert!(finished_library_operation(&busy, &done));
    // A background result counts too; the caller decides what it waits for.
    done.library.automatic = true;
    assert!(finished_library_operation(&busy, &done));
}

#[test]
fn repair_result_is_the_only_completion_of_its_publish() {
    let text = crate::i18n::t()
        .service
        .repair_failed(crate::i18n::t().diagnose.repair_step_core);
    let failed = Status {
        notice: Some(text.clone()),
        error: Some("kernel rejected the configuration".into()),
        repair: Some(crate::service::RepairReport {
            blocked: None,
            steps: Vec::new(),
        }),
        ..Status::default()
    };
    // A failed run names the failed step; the error beside it never becomes a second toast.
    assert_eq!(completion(&Status::default(), &failed), Some(text.as_str()));
    assert_ne!(
        Some(text.as_str()),
        Some(crate::i18n::t().service.quick_repair_done)
    );
    // The service clears the notice after publishing, so later ticks stay silent.
    let mut silent = failed.clone();
    silent.notice = None;
    assert_eq!(completion(&failed, &silent), None);
}

#[test]
fn completion_keeps_speed_progress_inline() {
    let mut progress = Status::default();
    progress.bandwidth.running = true;
    progress.bandwidth.message = "testing".into();
    assert_eq!(completion(&Status::default(), &progress), None);
    let mut done = progress.clone();
    done.bandwidth.running = false;
    done.bandwidth.message = "finished".into();
    assert_eq!(completion(&progress, &done), Some("finished"));
    assert_eq!(completion(&done, &done), None);
}

#[test]
fn group_failure_preserves_previous_snapshot_as_stale_and_clears_on_recovery() {
    let mut s = State {
        page: Default::default(),
        tx: None,
        pending: Vec::new(),
        status: Arc::default(),
        toast: None,
        library_results: 0,
        groups: None,
        providers: None,
        providers_requested: false,
        provider_busy: None,
        rules: Arc::default(),
        route_targets: Arc::default(),
        error: None,
        events: Arc::default(),
        core_logs: Arc::default(),
        quiet: 0,
        last: None,
        flows: Arc::default(),
        flow_error: None,
        awaiting_profile: false,
        saw_running: false,
        saw_prompt: false,
        local_once: false,
        dir: PathBuf::new(),
    };
    let mut initial = Snapshot {
        mode: crate::proxy::ProxyMode::Rule,
        ..Default::default()
    };
    initial.nodes.insert(
        "NodeA".into(),
        crate::proxy::Node {
            kind: "vmess".into(),
            udp: true,
            delay: Some(85),
        },
    );
    // Initial successful snapshot.
    s.apply_groups(Ok(initial.clone()));
    assert!(s.error.is_none());
    assert_eq!(s.groups.as_ref().unwrap().nodes["NodeA"].delay, Some(85));

    // Group request failure keeps previous snapshot intact (NodeA stays 85 ms, not 0).
    let err = "批量测速等待控制接口响应超时，请稍后重试。（op=delay stage=read_timeout elapsed=37500ms count=100）".to_owned();
    s.apply_groups(Err(err));
    assert!(s.error.is_some() && s.groups.is_some());
    assert_eq!(s.groups.as_ref().unwrap().nodes["NodeA"].delay, Some(85));
    assert_eq!(s.events.front().unwrap().1, "WARN");

    // Subsequent successful refresh clears the warning and stale state.
    s.apply_groups(Ok(initial));
    assert!(s.error.is_none());
}

#[test]
fn shared_snapshots_are_unchanged_by_later_updates() {
    let mut s = State {
        page: Default::default(),
        tx: None,
        pending: Vec::new(),
        status: Arc::default(),
        toast: None,
        library_results: 0,
        groups: None,
        providers: None,
        providers_requested: false,
        provider_busy: None,
        rules: Arc::default(),
        route_targets: Arc::default(),
        error: None,
        events: Arc::default(),
        core_logs: Arc::default(),
        quiet: 0,
        last: None,
        flows: Arc::default(),
        flow_error: None,
        awaiting_profile: false,
        saw_running: false,
        saw_prompt: false,
        local_once: false,
        dir: PathBuf::new(),
    };
    let mut initial = Snapshot {
        mode: crate::proxy::ProxyMode::Rule,
        ..Default::default()
    };
    initial.nodes.insert(
        "NodeA".into(),
        crate::proxy::Node {
            kind: "vmess".into(),
            udp: true,
            delay: Some(85),
        },
    );
    s.apply_groups(Ok(initial.clone()));
    let groups = Arc::clone(s.groups.as_ref().unwrap());
    let events = Arc::clone(&s.events);
    let mut updated = initial;
    updated.nodes.get_mut("NodeA").unwrap().delay = Some(10);
    s.apply_groups(Ok(updated));
    assert_eq!(groups.nodes["NodeA"].delay, Some(85));
    assert_eq!(s.groups.as_ref().unwrap().nodes["NodeA"].delay, Some(10));

    let event_count = events.len();
    s.log("INFO", "synthetic".into());
    assert_eq!(events.len(), event_count);
    assert_eq!(s.events.len(), event_count + 1);

    let logs = Arc::new(std::collections::VecDeque::from([crate::logs::Entry {
        time: 1,
        level: crate::logs::Level::Info,
        text: "old".into(),
    }]));
    s.core_logs = Arc::clone(&logs);
    s.push_core_logs([crate::logs::Entry {
        time: 2,
        level: crate::logs::Level::Warning,
        text: "new".into(),
    }]);
    assert_eq!(logs.len(), 1);
    assert_eq!(logs[0].text, "old");
    assert_eq!(s.core_logs.len(), 2);
    assert_eq!(s.core_logs[0].text, "new");
}

#[test]
fn release_ui_caches_drops_page_only_snapshots_and_keeps_tray_state() {
    let mut s = State {
        toast: None,
        library_results: 0,
        page: Default::default(),
        tx: None,
        pending: Vec::new(),
        status: Arc::new(Status {
            yaml: "demo.yaml".into(),
            ..Default::default()
        }),
        groups: Some(Arc::new(Snapshot::default())),
        providers: Some(Arc::new(vec![crate::proxy::Provider {
            name: "p".into(),
            kind: crate::proxy::ProviderKind::Proxy,
            vehicle: "HTTP".into(),
            count: 1,
            updated: String::new(),
        }])),
        providers_requested: true,
        provider_busy: None,
        rules: Arc::new(vec![crate::routing::Rule {
            scope: String::new(),
            index: 1,
            line: "DOMAIN,example.com,DIRECT".into(),
            category: 0,
        }]),
        route_targets: Arc::new(vec![("Auto".into(), true)]),
        error: None,
        events: Arc::new(std::collections::VecDeque::from([(
            1,
            "INFO",
            "kept".into(),
        )])),
        core_logs: Arc::default(),
        quiet: 3,
        last: Some(std::time::Instant::now()),
        flows: Arc::new(vec![Arc::new(Flow {
            id: "f1".into(),
            ..Default::default()
        })]),
        flow_error: Some("stale".into()),
        awaiting_profile: false,
        saw_running: false,
        saw_prompt: false,
        local_once: false,
        dir: PathBuf::new(),
    };
    s.release_ui_caches();
    assert!(s.flows.is_empty());
    assert!(s.flow_error.is_none());
    assert!(s.last.is_none());
    assert_eq!(s.quiet, 0);
    assert!(s.rules.is_empty());
    assert!(s.route_targets.is_empty());
    assert!(s.providers.is_none());
    assert!(!s.providers_requested);
    // Tray menu and recent events stay intact.
    assert_eq!(s.status.yaml, "demo.yaml");
    assert!(s.groups.is_some());
    assert_eq!(s.events.len(), 1);
}

#[test]
fn rate_by_connection() {
    let old = Flow {
        id: "a".into(),
        down: 20,
        up: 40,
        ..Default::default()
    };
    let new = vec![
        Flow::default(),
        Flow {
            id: "a".into(),
            down: 120,
            up: 5,
            ..Default::default()
        },
    ];
    let new = merge_flows(&[Arc::new(old)], new, 2.);
    assert_eq!(new[0].download_rate, None);
    assert_eq!(new[1].download_rate, Some(50));
    assert_eq!(new[1].upload_rate, Some(0));
}
#[test]
fn unchanged_connection_reuses_row_after_reordering() {
    let row = Arc::new(Flow {
        id: "same".into(),
        download_rate: Some(0),
        upload_rate: Some(0),
        ..Default::default()
    });
    let merged = merge_flows(
        std::slice::from_ref(&row),
        vec![
            Flow::default(),
            Flow {
                id: "same".into(),
                ..Default::default()
            },
        ],
        1.,
    );
    assert!(Arc::ptr_eq(&merged[1], &row));
}
pub(crate) fn note_quit() {
    QUIT.store(true, Ordering::Relaxed);
    poke();
}

pub(crate) fn quit_requested() -> bool {
    QUIT.load(Ordering::Relaxed)
}

/// Waits for the service thread to finish its teardown. Returns false on timeout.
pub(crate) fn wait_quit(limit: std::time::Duration) -> bool {
    let deadline = std::time::Instant::now() + limit;
    while !quit_requested() {
        if std::time::Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    true
}

pub(crate) fn take_show() -> bool {
    SHOW.swap(false, Ordering::Relaxed)
}

pub(crate) fn ask_show() {
    SHOW.store(true, Ordering::Relaxed);
    poke();
}

pub(crate) fn status() -> Arc<Status> {
    Arc::clone(&state().lock().expect("session").status)
}

// The dashboard repaints on every traffic sample. Only copy the visible labels.
pub(crate) fn group_preview() -> Vec<(String, String)> {
    let state = state().lock().expect("session");
    state
        .groups
        .iter()
        .flat_map(|snapshot| snapshot.groups.iter())
        .filter(|g| g.shown(state.status.mode))
        .take(3)
        .map(|g| (g.name.clone(), g.now.clone()))
        .collect()
}

pub(crate) fn groups() -> Option<Arc<Snapshot>> {
    state().lock().expect("session").groups.clone()
}

pub(crate) fn flows() -> (Arc<Vec<Arc<Flow>>>, Option<String>) {
    let state = state().lock().expect("session");
    (Arc::clone(&state.flows), state.flow_error.clone())
}

#[cfg(test)]
#[path = "alloc_probe.rs"]
pub(crate) mod alloc_probe;
