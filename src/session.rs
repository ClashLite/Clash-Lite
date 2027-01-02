//! Process-wide bridge between the service thread and the NSH window.
use crate::connections::Flow;
use crate::proxy::Snapshot;
use crate::service::{Action, Message, Phase, Status};
use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::Sender,
    },
};

#[derive(Default)]
pub struct RuleList {
    /// A successfully read profile may legitimately declare zero rules.
    pub loaded: bool,
    pub items: Arc<Vec<crate::routing::Rule>>,
    pub processes: std::collections::HashSet<String>,
}

impl RuleList {
    pub fn new(items: Vec<crate::routing::Rule>) -> Self {
        Self::from_shared(Arc::new(items))
    }

    /// Builds the list around an existing allocation (snapshot cache, IPC
    /// payload) instead of copying it again.
    pub fn from_shared(items: Arc<Vec<crate::routing::Rule>>) -> Self {
        let processes = items
            .iter()
            .filter_map(|rule| rule.process())
            .map(str::to_lowercase)
            .collect();
        Self {
            loaded: true,
            items,
            processes,
        }
    }
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
#[repr(u8)]
pub enum ToastLevel {
    Working = 0,
    Info = 1,
    Success = 2,
    Warn = 3,
    Error = 4,
}

impl ToastLevel {
    pub fn as_u8(self) -> u8 {
        self as u8
    }

    pub fn from_u8(value: u8) -> Self {
        match value {
            0 => Self::Working,
            2 => Self::Success,
            3 => Self::Warn,
            4 => Self::Error,
            _ => Self::Info,
        }
    }
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct ProviderProgress {
    pub busy: Option<(crate::proxy::ProviderKind, String)>,
    pub error: Option<String>,
    /// The id is issued when the request is accepted and returned on completion.
    /// Idle after a profile change never acknowledges a previous request.
    pub ticket: Option<u64>,
}

pub struct ProviderView {
    pub rows: Option<Arc<Vec<crate::proxy::Provider>>>,
    pub revision: u64,
    pub progress: ProviderProgress,
}

#[derive(Default)]
struct State {
    page: crate::preferences::Page,
    tx: Option<Sender<Message>>,
    pending: Vec<Message>,
    // UI readers share these snapshots. Updates mutate only while no reader
    // holds a clone, or copy once per update rather than once per read.
    status: Arc<Status>,
    toast: Option<(ToastLevel, String)>,
    // Counts all library operations the service finished, seen before the UI
    // coalesces their snapshots. A caller compares it with what it saw when submitting.
    library_results: u64,
    // Oldest active-route draft that may be carried to the latest revision.
    edit_floor: u64,
    groups: Option<Arc<Snapshot>>,
    providers: Option<Arc<Vec<crate::proxy::Provider>>>,
    providers_requested: bool,
    provider_progress: ProviderProgress,
    rules: Arc<RuleList>,
    route_targets: Arc<Vec<(String, bool)>>,
    error: Option<String>,
    log_heads: [u64; 2],
    events: Arc<std::collections::VecDeque<(u64, String, String)>>,
    core_logs: Arc<std::collections::VecDeque<crate::logs::Entry>>,
    quiet: u8,
    last: Option<std::time::Instant>,
    flows: Arc<Vec<Arc<Flow>>>,
    flow_error: Option<String>,
    // Only a desktop launch can carry a one-shot startup intent.
    profile_start: Option<Action>,
    saw_running: bool,
    saw_prompt: bool,
    dir: PathBuf,
}

fn state() -> &'static Mutex<State> {
    static STATE: OnceLock<Mutex<State>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(State::default()))
}

static SHOW: AtomicBool = AtomicBool::new(false);
static START_OPEN: AtomicBool = AtomicBool::new(true);
static QUIT: AtomicBool = AtomicBool::new(false);
static RELAUNCH: AtomicBool = AtomicBool::new(false);
static LOCAL_QUIT: AtomicBool = AtomicBool::new(false);
static RUN_CHECKS: AtomicBool = AtomicBool::new(false);
static HELPER: AtomicBool = AtomicBool::new(false);
// Per-channel revisions for the macOS agent IPC. Each bump site is the
// mutation that owns the channel, so the agent sends only what changed
// (traffic-only samples bump just RATE, never the full status).
static CH_STATUS: AtomicU64 = AtomicU64::new(0);
static CH_RATE: AtomicU64 = AtomicU64::new(0);
static CH_GROUPS: AtomicU64 = AtomicU64::new(0);
static CH_PROVIDERS: AtomicU64 = AtomicU64::new(0);
static CH_RULES: AtomicU64 = AtomicU64::new(0);
static CH_LOGS: AtomicU64 = AtomicU64::new(0);
static CH_FLOWS: AtomicU64 = AtomicU64::new(0);
static CH_FEATURES: AtomicU64 = AtomicU64::new(0);

/// Per-channel revision for the macOS agent IPC. The payload stays
/// private so only `from_atomic`, `Default` (the counters' initial
/// value), and `NEVER_SENT` mint one; a bare `u64` cannot be passed
/// where a channel revision is expected, or vice versa.
#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ChannelRev(u64);

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
impl ChannelRev {
    /// Sentinel initial state differing from every counter value a
    /// fresh connection can observe, so the first sync always sends.
    pub(crate) const NEVER_SENT: Self = Self(u64::MAX);

    pub(crate) fn from_atomic(counter: &AtomicU64) -> Self {
        Self(counter.load(Ordering::Acquire))
    }

    pub(crate) const fn as_u64(self) -> u64 {
        self.0
    }
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ChannelRevs {
    pub status: ChannelRev,
    pub rate: ChannelRev,
    pub groups: ChannelRev,
    pub providers: ChannelRev,
    pub rules: ChannelRev,
    pub logs: ChannelRev,
    pub flows: ChannelRev,
    pub features: ChannelRev,
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
impl ChannelRevs {
    /// Sentinel initial state: every channel differs, so a fresh
    /// connection receives a full first sync.
    pub(crate) fn never_sent() -> Self {
        Self {
            status: ChannelRev::NEVER_SENT,
            rate: ChannelRev::NEVER_SENT,
            groups: ChannelRev::NEVER_SENT,
            providers: ChannelRev::NEVER_SENT,
            rules: ChannelRev::NEVER_SENT,
            logs: ChannelRev::NEVER_SENT,
            flows: ChannelRev::NEVER_SENT,
            features: ChannelRev::NEVER_SENT,
        }
    }
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
pub(crate) fn channel_revisions() -> ChannelRevs {
    ChannelRevs {
        status: ChannelRev::from_atomic(&CH_STATUS),
        rate: ChannelRev::from_atomic(&CH_RATE),
        groups: ChannelRev::from_atomic(&CH_GROUPS),
        providers: ChannelRev::from_atomic(&CH_PROVIDERS),
        rules: ChannelRev::from_atomic(&CH_RULES),
        logs: ChannelRev::from_atomic(&CH_LOGS),
        flows: ChannelRev::from_atomic(&CH_FLOWS),
        features: ChannelRev::from_atomic(&CH_FEATURES),
    }
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
static CHANNEL_EVENT: OnceLock<(Mutex<u64>, std::sync::Condvar)> = OnceLock::new();

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
fn channel_event() -> &'static (Mutex<u64>, std::sync::Condvar) {
    CHANNEL_EVENT.get_or_init(|| (Mutex::new(0), std::sync::Condvar::new()))
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
pub(crate) fn notify_channel_change() {
    let (lock, cvar) = channel_event();
    let mut seq = lock.lock().unwrap_or_else(|e| e.into_inner());
    *seq = seq.wrapping_add(1);
    cvar.notify_all();
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
pub(crate) fn channel_event_seq() -> u64 {
    let (lock, _) = channel_event();
    *lock.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
pub(crate) fn wait_channel_change(seen: u64, timeout: std::time::Duration) {
    let (lock, cvar) = channel_event();
    let seq = lock.lock().unwrap_or_else(|e| e.into_inner());
    if *seq != seen {
        return;
    }
    let _ = cvar.wait_timeout_while(seq, timeout, |cur| *cur == seen);
}

fn bump(counter: &AtomicU64) {
    counter.fetch_add(1, Ordering::AcqRel);
    #[cfg(any(target_os = "macos", windows, target_os = "linux"))]
    notify_channel_change();
    wake_frontend();
}

static UI_WAKER: Mutex<Option<std::sync::Arc<dyn Fn() + Send + Sync>>> = Mutex::new(None);

/// Registers the active frontend's wake callback (CPUI `Waker::wake`).
pub fn set_ui_waker(wake: impl Fn() + Send + Sync + 'static) {
    *UI_WAKER.lock().expect("ui waker") = Some(std::sync::Arc::new(wake));
}

fn wake_frontend() {
    if let Some(wake) = UI_WAKER.lock().map_or(None, |w| w.clone()) {
        wake();
    }
}
static SHOW_PAGE: Mutex<Option<crate::preferences::Page>> = Mutex::new(None);
static WAKE: OnceLock<async_channel::Sender<()>> = OnceLock::new();
// Keep the bounded queue alive between UI mounts. Android can recreate the
// NSH engine while the session and its VPN are still running.
static WAKE_RX: OnceLock<async_channel::Receiver<()>> = OnceLock::new();

pub fn install(dir: PathBuf, local_once: bool, open_window: bool) {
    let action = if local_once {
        Action::Start
    } else {
        Action::Startup
    };
    install_session(dir, Some(action), open_window);
}

/// A cold Android service can be created by binding the UI or by a background job.
/// Neither supersedes a VPN already owned by another app. A live tunnel remains in
/// the existing service, while a new one requires an explicit connect command.
pub fn install_mobile(dir: PathBuf) {
    install_session(dir, None, true);
}

fn install_session(dir: PathBuf, profile_start: Option<Action>, open_window: bool) {
    HELPER.store(false, Ordering::Release);
    let (tx, rx) = async_channel::bounded(32);
    WAKE.set(tx).expect("session wake");
    let mut state = state().lock().expect("session");
    state.profile_start = profile_start;
    state.dir = dir;
    START_OPEN.store(open_window, Ordering::Relaxed);
    WAKE_RX.set(rx).expect("session wake receiver");
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
pub fn install_helper(
    dir: PathBuf,
    local_once: bool,
    open_window: bool,
    page: crate::preferences::Page,
) {
    install(dir, local_once, open_window);
    HELPER.store(true, Ordering::Release);
    *SHOW_PAGE.lock().expect("show page") = Some(page);
}

pub fn is_helper() -> bool {
    HELPER.load(Ordering::Acquire)
}

/// The visibility the agent reports to the service layer: whether a
/// window is attached and which page it shows.
#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
pub(crate) fn remote_visible_page() -> (bool, crate::preferences::Page) {
    (
        VISIBLE.load(Ordering::Relaxed),
        state().lock().expect("session").page,
    )
}

pub fn start_open() -> bool {
    START_OPEN.load(Ordering::Relaxed)
}

pub fn take_wake() -> async_channel::Receiver<()> {
    WAKE_RX.get().expect("session wake").clone()
}

pub fn data_dir() -> PathBuf {
    state().lock().expect("session").dir.clone()
}

fn wake_sender() -> &'static async_channel::Sender<()> {
    WAKE.get().expect("session wake")
}

pub type TrafficSamples = Arc<std::collections::VecDeque<(u64, u64)>>;

static FLOWS_DIRTY: AtomicBool = AtomicBool::new(false);
pub fn take_flow_change() -> bool {
    FLOWS_DIRTY.swap(false, Ordering::AcqRel)
}
pub fn rate() -> Option<crate::core::Rate> {
    state().lock().unwrap().status.rate
}
// Keep subscription cards, settings and update notes out of the per-second UI path.
pub struct HomeTraffic {
    pub rate: Option<crate::core::Rate>,
    pub samples: TrafficSamples,
    pub traffic: Arc<crate::traffic::Summary>,
}

pub fn link_traffic() -> (Option<crate::core::Rate>, TrafficSamples) {
    let state = state().lock().expect("session");
    (state.status.rate, Arc::clone(&state.status.samples))
}

pub fn home_traffic() -> HomeTraffic {
    let state = state().lock().expect("session");
    let s = &state.status;
    HomeTraffic {
        rate: s.rate,
        samples: Arc::clone(&s.samples),
        traffic: s.traffic.clone(),
    }
}

static HOME_DIRTY: AtomicBool = AtomicBool::new(false);
pub fn take_home_sample() -> bool {
    HOME_DIRTY.swap(false, Ordering::AcqRel)
}
static SHELL_DIRTY: AtomicBool = AtomicBool::new(true);
pub fn take_shell_change() -> bool {
    SHELL_DIRTY.swap(false, Ordering::AcqRel)
}
pub fn poke() {
    SHELL_DIRTY.store(true, Ordering::Release);
    // Any non-traffic mutation may carry feature-state changes, so the
    // features channel resyncs with it. Traffic-only updates bypass
    // poke() and bump just the rate channel.
    bump(&CH_FEATURES);
    // Mutation helpers are also exercised by isolated feature tests before a runtime is
    // bound; waking is best-effort and must not turn a successful save into a panic.
    if !mobile_suspended()
        && let Some(sender) = WAKE.get()
    {
        let _ = sender.try_send(());
    }
}

pub fn bind_commands(tx: Sender<Message>) {
    let mut state = state().lock().expect("session");
    let pending = std::mem::take(&mut state.pending);
    state.tx = Some(tx.clone());
    drop(state);
    for msg in pending {
        let _ = tx.send(msg);
    }
}

pub fn send(msg: Message) {
    let mut state = state().lock().expect("session");
    if HELPER.load(Ordering::Acquire) {
        drop(state);
        // HELPER is only set by a helper (window) process attached to an
        // agent; each desktop platform forwards over its own IPC module.
        #[cfg(target_os = "macos")]
        crate::mac_lite::client_message(msg);
        #[cfg(any(windows, target_os = "linux"))]
        crate::desktop_agent::client_message(msg);
        return;
    }
    if let Some(tx) = state.tx.clone() {
        drop(state);
        let _ = tx.send(msg);
    } else {
        state.pending.push(msg);
    }
}

pub fn mobile_page_visible(page: crate::preferences::Page) -> bool {
    VISIBLE.load(Ordering::Acquire) && state().lock().expect("session").page == page
}

pub fn set_page(page: crate::preferences::Page) {
    use crate::preferences::Page;
    let mut dropped = false;
    {
        let mut state = state().lock().expect("session");
        state.page = page;
        // Helper-only: page-scoped snapshots mirror agent state and resync on
        // re-entry (see set_remote_visibility), so holding them on other pages
        // only keeps their heap alive. The agent process keeps its copies for
        // the tray and service decisions.
        if !HELPER.load(Ordering::Acquire) {
            return;
        }
        if page != Page::Links && (!state.flows.is_empty() || state.flow_error.is_some()) {
            state.flows = Arc::default();
            state.flow_error = None;
            state.last = None;
            dropped = true;
        }
        if !matches!(page, Page::Logs | Page::Test)
            && (!state.events.is_empty() || !state.core_logs.is_empty())
        {
            state.events = Arc::default();
            state.core_logs = Arc::default();
            dropped = true;
        }
        // Only flows, logs, and providers are dropped on page switch; rules stay cached
        // until the window closes (see release_ui_caches) so switching back
        // to Rules or Files does not trigger a full IPC resync.
        if page != Page::Proxy {
            if state.providers.is_some() {
                dropped = true;
            }
            state.providers = None;
            state.providers_requested = false;
        }
    }
    if dropped {
        crate::platform::trim_memory_throttled();
    }
}

const IDLE_CORE_LOG_LIMIT: usize = 64;

fn shrink_if_sparse_vec<T>(v: &mut Vec<T>) {
    if v.capacity() > v.len().saturating_mul(2) + 32 {
        v.shrink_to_fit();
    }
}

fn shrink_if_sparse_deque<T>(v: &mut std::collections::VecDeque<T>) {
    if v.capacity() > v.len().saturating_mul(2) + 32 {
        v.shrink_to_fit();
    }
}

impl State {
    fn release_ui_caches(&mut self) {
        // A frozen list cannot outlive its snapshot. On resume, accept the first
        // fresh response even when Android reuses the previous activity.
        PAUSED.store(false, Ordering::Relaxed);
        self.pending.shrink_to_fit();
        self.flows = Arc::default();
        self.flow_error = None;
        self.last = None;
        self.quiet = 0;
        self.rules = Arc::default();
        self.route_targets = Arc::default();
        self.providers = None;
        self.providers_requested = false;
        if self.provider_progress.busy.is_none() {
            self.provider_progress = ProviderProgress::default();
        }
        if let Some(events) = Arc::get_mut(&mut self.events) {
            events.shrink_to_fit();
        }
        // Drop noisy Debug/Info core logs when no window is visible while
        // keeping recent Warning/Error entries for Diagnostics (`Page::Test`).
        let mut kept: std::collections::VecDeque<_> = self
            .core_logs
            .iter()
            .filter(|entry| {
                matches!(
                    entry.level,
                    crate::logs::Level::Error | crate::logs::Level::Warning
                )
            })
            .take(IDLE_CORE_LOG_LIMIT)
            .cloned()
            .collect();
        self.core_logs = if kept.is_empty() {
            Arc::default()
        } else {
            kept.shrink_to_fit();
            Arc::new(kept)
        };
    }
}

/// Drops UI-only snapshots once the window closes so idle/tray mode does not
/// retain connection lists, parsed rules, provider lists, or debug core logs.
pub fn release_ui_caches() {
    state().lock().expect("session").release_ui_caches();
    // Drop the query cache outside the session lock, just like detached windows.
    crate::service::queries::clear_rules_cache();
    crate::delay_cache::flush_and_unload();
    crate::platform::trim_memory();
}
pub static INITIALIZED: AtomicBool = AtomicBool::new(false);
pub fn take_toast() -> Option<String> {
    state()
        .lock()
        .expect("session")
        .toast
        .take()
        .map(|(_, s)| s)
}

pub fn take_toast_event() -> Option<(ToastLevel, String)> {
    state().lock().expect("session").toast.take()
}

/// How many manual library operations have finished so far.
pub fn library_results() -> u64 {
    state().lock().expect("session").library_results
}

// Capture completions before the UI coalesces busy and finished snapshots.
fn completion_event<'a>(old: &Status, new: &'a Status) -> Option<(ToastLevel, &'a str)> {
    if let Some(msg) = new.notice.as_deref() {
        // The service republishes a repeated network failure as a one-shot notice.
        let level = match new.notice_success {
            Some(true) => ToastLevel::Success,
            Some(false) => ToastLevel::Error,
            None if new.notice == new.network_error || new.save_failed => ToastLevel::Error,
            None => ToastLevel::Info,
        };
        // The log keeps the complete diagnostic. A probe toast only needs
        // the localized summary, without controller timings and status codes.
        if level == ToastLevel::Error
            && (old.delay_node.is_some() || old.delay_group.is_some())
            && let Some((summary, details)) = msg.rsplit_once(['(', '（'])
            && (details.starts_with("op=node_delay stage=")
                || details.starts_with("op=delay stage="))
        {
            return Some((level, summary.trim_end()));
        }
        return Some((level, msg));
    }
    if !new.library.busy
        && (!new.library.automatic || (cfg!(target_os = "android") && old.library.busy))
        && (old.library.busy || old.library.result != new.library.result)
        && let Some(result) = &new.library.result
    {
        return Some(match result {
            Ok(msg) => {
                let partial = new
                    .library
                    .updates
                    .as_ref()
                    .is_some_and(|u| !u.failed.is_empty());
                let level = if partial {
                    ToastLevel::Warn
                } else {
                    ToastLevel::Success
                };
                (level, msg.as_str())
            }
            Err(msg) => (ToastLevel::Error, msg.as_str()),
        });
    }
    if !new.geo.busy
        && (!new.geo.scheduled || (cfg!(target_os = "android") && old.geo.busy))
        && new.geo.result != old.geo.result
        && let Some(result) = &new.geo.result
    {
        return Some(match result {
            Ok(msg) => (ToastLevel::Success, msg.as_str()),
            Err(msg) => (ToastLevel::Error, msg.as_str()),
        });
    }
    // Global errors are events on transition, not page content. Explicit
    // operation notices above take priority over accompanying error fields.
    if new.network_error != old.network_error
        && let Some(msg) = new.network_error.as_deref()
    {
        return Some((ToastLevel::Error, msg));
    }
    if new.error != old.error
        && let Some(msg) = new.error.as_deref()
    {
        return Some((ToastLevel::Error, msg));
    }
    let report = &new.bandwidth;
    (!report.running
        && !report.message.is_empty()
        && (old.bandwidth.running || old.bandwidth.message != report.message))
        .then_some((ToastLevel::Info, report.message.as_str()))
}

#[cfg(test)]
fn completion<'a>(old: &Status, new: &'a Status) -> Option<&'a str> {
    completion_event(old, new).map(|(_, msg)| msg)
}

/// Whether a published status finishes a library operation. Unlike `completion` this
/// also counts automatic results and results nobody is shown, so a caller can tell
/// its own operation's answer from an older one.
fn finished_library_operation(old: &Status, new: &Status) -> bool {
    !new.library.busy
        && new.library.result.is_some()
        && (old.library.busy || old.library.result != new.library.result)
}

impl State {
    fn note_library_result(&mut self, next: &Status) {
        if !finished_library_operation(&self.status, next) {
            return;
        }
        self.library_results = self.library_results.wrapping_add(1);
        // The service identifies the in-flight refresh only in the busy snapshot.
        // Keep an active route draft only for a known, single, unrelated timer.
        // Catalog actions and the service queue still require the exact revision.
        let old = &self.status.library;
        let unrelated = old.busy
            && old.automatic
            && old.refreshing.is_some_and(|id| {
                old.cards.iter().find(|c| c.active).is_some_and(|active| {
                    id != active.id && next.library.cards.iter().find(|c| c.active) == Some(active)
                })
            });
        if !unrelated || self.library_results == 0 {
            self.edit_floor = self.library_results;
        }
    }
}

// Catalog metadata (including a different subscription's timer) must not
// invalidate the running groups, live flows or the paused connection list.
// The legacy yaml field is a display name when a profile is active.
fn runtime_changed(previous: &Status, next: &Status) -> bool {
    let before = previous.library.cards.iter().find(|p| p.active);
    let after = next.library.cards.iter().find(|p| p.active);
    match (before, after) {
        (Some(a), Some(b)) => {
            a.id != b.id
                || a.updated != b.updated
                || a.nodes != b.nodes
                || a.routes != b.routes
                || a.draft != b.draft
                || a.local != b.local
                || a.origin != b.origin
        }
        (None, None) => previous.yaml != next.yaml,
        _ => true,
    }
}

impl State {
    fn take_profile_start(&mut self, status: &Status) -> Option<Action> {
        if status.yaml.is_empty()
            || (!status.available && status.prefs.startup_running && status.phase == Phase::Idle)
        {
            return None;
        }
        let action = self.profile_start.take()?;
        (status.phase == Phase::Idle && status.available && status.prefs.startup_running)
            .then_some(action)
    }
}

pub fn note_status(mut status: Status) {
    let mut state = state().lock().expect("session");
    use crate::preferences::Page;
    let changed = runtime_changed(&state.status, &status);
    let reset = changed || state.status.phase != status.phase;
    // A new controller cannot inherit live IDs or a paused connection list.
    // Its generation alone doesn't invalidate the current group catalog.
    if reset || state.status.core_generation != status.core_generation {
        PAUSED.store(false, Ordering::Relaxed);
        state.flows = Arc::default();
        FLOWS_DIRTY.store(true, Ordering::Release);
        state.last = None;
        state.quiet = 0;
        state.flow_error = None;
        bump(&CH_FLOWS);
    }
    if reset {
        state.groups = None;
        state.providers = None;
        state.providers_requested = false;
        state.provider_progress = ProviderProgress::default();
        state.error = None;
        bump(&CH_GROUPS);
        bump(&CH_PROVIDERS);
        if changed {
            state.rules = Arc::default();
            state.route_targets = Arc::default();
            bump(&CH_RULES);
            // The parsed-rule cache is keyed by content and path; a profile or
            // subscription switch must also drop the old allocation even when
            // the rules page stays hidden and never asks for a refresh.
            crate::service::queries::invalidate_rules_cache();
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
    let toast = completion_event(&state.status, &status).map(|(lvl, msg)| (lvl, msg.to_owned()));
    let notify = toast.is_some() && VISIBLE.load(Ordering::Relaxed);
    if notify {
        state.toast = toast;
    }
    state.note_library_result(&status);
    if let Some(n) = status.notice.take() {
        state.log(
            if status.notice_success.take() == Some(false) {
                "WARN"
            } else {
                "INFO"
            },
            n,
        );
    }
    if status.geo.scheduled
        && status.geo.result != state.status.geo.result
        && let Some(result) = &status.geo.result
    {
        match result {
            Ok(msg) => state.log("INFO", msg.clone()),
            Err(msg) => state.log("WARN", msg.clone()),
        }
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
            if status.phase != Phase::Running {
                let _ = tx.send(Message::Proxy(crate::proxy::Request::Refresh));
            }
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
    if let Some(action) = state.take_profile_start(&status) {
        if let Some(tx) = &state.tx {
            let _ = tx.send(Message::Run(action));
        } else {
            state.pending.push(Message::Run(action));
        }
    }
    // Also rebuild the compact exit used by Home and notifications when
    // the active profile is replaced without a phase transition.
    if status.phase == Phase::Running && (!state.saw_running || changed) {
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
    // An old peak can move through the visible connection history even
    // when the newest rate stays constant.
    let links_changed = state.page == Page::Links
        && VISIBLE.load(Ordering::Relaxed)
        && !PAUSED.load(Ordering::Relaxed)
        && state.status.samples != status.samples;
    let initial = !INITIALIZED.swap(true, Ordering::Release);
    if !initial && !notify && !SHOW.load(Ordering::Relaxed) {
        let rate_changed = status.rate != state.status.rate;
        if state.status.same_without_live_samples(&status) {
            let visible = VISIBLE.load(Ordering::Relaxed);
            let live = links_changed || (visible && (state.page == Page::Home || rate_changed));
            state.status = Arc::new(status);
            if live {
                HOME_DIRTY.store(true, Ordering::Release);
            }
            if live || (rate_changed && TRAY_SPEED.load(Ordering::Relaxed)) {
                let _ = wake_sender().try_send(());
            }
            bump(&CH_RATE);
            return;
        }
    }
    state.status = Arc::new(status);
    if links_changed {
        HOME_DIRTY.store(true, Ordering::Release);
    }
    bump(&CH_STATUS);
    poke();
}

pub static TRAY_SPEED: AtomicBool = AtomicBool::new(false);
pub static PAUSED: AtomicBool = AtomicBool::new(false);
pub static VISIBLE: AtomicBool = AtomicBool::new(false);

// Only Android suspends the mounted UI. A desktop window hidden in the
// tray still needs its own wakeups and follows the existing desktop path.
static MOBILE_SUSPENDED: AtomicBool = AtomicBool::new(false);

pub(crate) fn mobile_suspended() -> bool {
    cfg!(any(target_os = "android", test)) && MOBILE_SUSPENDED.load(Ordering::Acquire)
}

/// Rules are only meaningful while a UI is on screen. A reply can arrive after
/// the last window hid (or the Android client detached), so both the parser's
/// fast path and the apply step use this same gate as the visibility setters.
pub(crate) fn rules_surface_visible() -> bool {
    VISIBLE.load(Ordering::Acquire) && !mobile_suspended()
}

#[cfg(any(target_os = "android", test))]
pub fn set_mobile_visibility(visible: bool) {
    VISIBLE.store(visible, Ordering::Relaxed);
    // Set this before dropping snapshots. Reply handlers check it while
    // holding the session lock, so an in-flight reply cannot refill them.
    MOBILE_SUSPENDED.store(!visible, Ordering::Release);
    if !visible {
        release_ui_caches();
    }
}

impl State {
    fn log(&mut self, level: &'static str, msg: String) {
        let events = Arc::make_mut(&mut self.events);
        self.log_heads[0] = self.log_heads[0].wrapping_add(1);
        events.truncate(299);
        events.push_front((crate::subscriptions::now(), level.to_owned(), msg));
        shrink_if_sparse_deque(events);
        bump(&CH_LOGS);
    }

    fn push_core_logs(&mut self, entries: impl IntoIterator<Item = crate::logs::Entry>) {
        let logs = Arc::make_mut(&mut self.core_logs);
        let mut pushed = false;
        for entry in entries {
            if logs.len() == CORE_LOG_LIMIT {
                logs.pop_back();
            }
            self.log_heads[1] = self.log_heads[1].wrapping_add(1);
            logs.push_front(entry);
            pushed = true;
        }
        if pushed {
            shrink_if_sparse_deque(logs);
            bump(&CH_LOGS);
        }
    }
}
pub use crate::logs::view::Snapshot as LogSnapshot;

/// Capture both log sources and their sequence numbers atomically.
pub fn log_snapshot() -> LogSnapshot {
    let state = state().lock().unwrap();
    LogSnapshot {
        events: state.events.clone(),
        core: state.core_logs.clone(),
        heads: state.log_heads,
    }
}

pub fn events() -> Arc<std::collections::VecDeque<(u64, String, String)>> {
    Arc::clone(&state().lock().unwrap().events)
}
pub fn clear() {
    #[cfg(target_os = "macos")]
    if HELPER.load(Ordering::Acquire) {
        crate::mac_lite::client_clear_logs();
    }
    #[cfg(any(windows, target_os = "linux"))]
    if HELPER.load(Ordering::Acquire) {
        crate::desktop_agent::client_clear_logs();
    }
    let mut state = state().lock().unwrap();
    state.events = Arc::default();
    state.core_logs = Arc::default();
    drop(state);
    bump(&CH_LOGS);
    poke();
}
const CORE_LOG_LIMIT: usize = 1000;
pub fn note_core_logs(entries: Vec<crate::logs::Entry>) {
    let mut state = state().lock().unwrap();
    state.push_core_logs(entries);
    let shown = state.page == crate::preferences::Page::Logs && VISIBLE.load(Ordering::Relaxed);
    drop(state);
    if shown {
        poke();
    }
}
pub fn core_logs() -> Arc<std::collections::VecDeque<crate::logs::Entry>> {
    Arc::clone(&state().lock().unwrap().core_logs)
}
pub fn route_targets() -> Arc<Vec<(String, bool)>> {
    Arc::clone(&state().lock().unwrap().route_targets)
}
pub fn rules() -> Arc<RuleList> {
    Arc::clone(&state().lock().unwrap().rules)
}
/// Consistent source rules, destination names and revisions for mobile queries.
pub struct RoutingView {
    pub rules: Arc<RuleList>,
    pub targets: Arc<Vec<(String, bool)>>,
    pub revision: u64,
    pub version: u64,
}

pub fn routing_view() -> RoutingView {
    let current = state().lock().expect("session");
    RoutingView {
        rules: current.rules.clone(),
        targets: current.route_targets.clone(),
        revision: rules_rev(),
        version: current.library_results,
    }
}

/// Pair original rule positions with the revision that owns them.
pub fn rules_view() -> (Arc<RuleList>, u64) {
    let current = state().lock().expect("session");
    (current.rules.clone(), rules_rev())
}

pub fn error() -> Option<String> {
    state().lock().unwrap().error.clone()
}
pub fn groups_stale() -> bool {
    let s = state().lock().unwrap();
    s.error.is_some() && s.groups.is_some()
}
impl State {
    fn apply_groups(&mut self, reply: crate::proxy::Reply) {
        match reply {
            Ok(mut snap) => {
                if snap.is_provider_reply() {
                    // Listing and updating are independent of group, test and rule
                    // reads. Only an update response can finish an update ticket.
                    if snap.provider_update {
                        self.provider_progress.busy = None;
                    } else if self.provider_progress.busy.is_some() {
                        return;
                    } else {
                        self.provider_progress.ticket = None;
                    }
                    if let Some(providers) = snap.providers.take() {
                        self.providers = Some(Arc::new(providers));
                    }
                    if let Some(error) = &snap.provider_error {
                        self.log("WARN", error.clone());
                    }
                    self.provider_progress.error = snap.provider_error;
                    self.providers_requested = true;
                    bump(&CH_PROVIDERS);
                } else {
                    self.error = None;
                    // The delay cache is synced by `note_groups` before the
                    // session lock is taken, so lock-held code never serializes
                    // or waits on filesystem I/O here.
                    snap.shrink_to_fit();
                    self.groups = Some(Arc::new(snap));
                    bump(&CH_GROUPS);
                }
            }
            Err(e) => {
                self.log("WARN", e.clone());
                self.error = Some(e);
                bump(&CH_GROUPS);
            }
        }
    }
}

/// Monotonic revision for rule lists and targets exposed through mobile IPC.
pub fn rules_rev() -> u64 {
    CH_RULES.load(Ordering::Acquire)
}

pub fn providers_rev() -> u64 {
    CH_PROVIDERS.load(Ordering::Acquire)
}
pub fn groups_rev() -> u64 {
    CH_GROUPS.load(Ordering::Acquire)
}

pub fn note_groups(reply: crate::proxy::Reply) {
    // Build the index before taking the session lock shared with UI readers.
    let notify = match reply {
        Ok(Snapshot {
            providers: None,
            rules: Some(items),
            groups,
            nodes,
            ..
        }) => {
            if !rules_surface_visible() {
                return;
            }
            let rules = Arc::new(RuleList::from_shared(items));
            // Only names declared in the profile pass routing::check_target.
            let groups: std::collections::HashSet<_> = groups.into_iter().map(|g| g.name).collect();
            let mut targets: Vec<_> = nodes
                .into_keys()
                .filter(|n| n != "DIRECT" && crate::routing::valid_field(n))
                .map(|n| {
                    let group = groups.contains(&n);
                    (n, group)
                })
                .collect();
            targets.sort_by_key(|(_, group)| !group);

            let mut state = state().lock().unwrap();
            // Hide clears the rules and bumps the lock-protected state before a
            // queued reply can install them; re-check under the same lock.
            if !rules_surface_visible() {
                return;
            }
            let error_changed = state.error.take().is_some();
            let rules_changed = !state.rules.loaded
                || state.rules.items != rules.items
                || *state.route_targets != targets;
            if rules_changed {
                state.rules = rules;
                state.route_targets = Arc::new(targets);
                bump(&CH_RULES);
            }
            error_changed || rules_changed
        }
        reply => {
            // Sync the delay cache before taking the session lock: hydration
            // and throttled serialization must not stall UI readers behind
            // the state mutex, and the disk write runs unlocked (see
            // `delay_cache::sync`).
            let mut reply = reply;
            if let Ok(snap) = &mut reply
                && !snap.is_provider_reply()
            {
                let cur = status();
                if let Some(active_id) = cur.library.cards.iter().find(|c| c.active).map(|c| c.id) {
                    // Never backfill cached delays while a probe is in flight, or
                    // freshly cleared `None` nodes lose their loading spinners.
                    let hydrate = cur.delay_group.is_none() && cur.delay_node.is_none();
                    crate::delay_cache::sync(active_id, snap, crate::subscriptions::now(), hydrate);
                }
            }
            let mut state = state().lock().unwrap();
            if mobile_suspended() && reply.as_ref().is_ok_and(|s| s.is_provider_reply()) {
                state.provider_progress = ProviderProgress::default();
                return;
            }
            state.apply_groups(reply);
            true
        }
    };
    if notify {
        poke();
    }
}
/// Read source rows and their operation status under one lock. Reads can
/// trigger a cold list lookup, never an update of a remote source.
pub fn provider_view() -> ProviderView {
    let mut s = state().lock().unwrap();
    let request = !mobile_suspended()
        && s.providers.is_none()
        && !s.providers_requested
        && s.provider_progress.busy.is_none()
        && s.status.phase == Phase::Running;
    if request {
        s.providers_requested = true;
        bump(&CH_PROVIDERS);
    }
    let view = ProviderView {
        rows: s.providers.clone(),
        progress: s.provider_progress.clone(),
        revision: providers_rev(),
    };
    drop(s);
    if request {
        send(Message::Proxy(crate::proxy::Request::Providers));
    }
    view
}

pub fn providers() -> Option<Arc<Vec<crate::proxy::Provider>>> {
    provider_view().rows
}

pub fn reload_providers() {
    let mut s = state().lock().unwrap();
    if s.provider_progress.busy.is_some() {
        return;
    }
    s.providers = None;
    s.providers_requested = false;
    s.provider_progress = ProviderProgress::default();
    bump(&CH_PROVIDERS);
    drop(s);
    poke();
}

pub fn provider_progress() -> ProviderProgress {
    state().lock().unwrap().provider_progress.clone()
}

/// Identity of the providers snapshot for change detection without cloning it.
pub fn providers_ptr() -> usize {
    state()
        .lock()
        .unwrap()
        .providers
        .as_ref()
        .map_or(0, |p| std::sync::Arc::as_ptr(p) as usize)
}
pub fn update_provider(kind: crate::proxy::ProviderKind, name: String) {
    let _ = begin_provider_update(None, kind, name);
}

/// Re-check identity at acceptance. A previous profile may have had an HTTP
/// source with precisely the same name.
pub fn begin_provider_update(
    profile: Option<u64>,
    kind: crate::proxy::ProviderKind,
    name: String,
) -> Option<u64> {
    let mut s = state().lock().unwrap();
    if s.provider_progress.busy.is_some()
        || s.status.phase != Phase::Running
        || s.status.library.busy
        || profile.is_some_and(|id| {
            !s.status
                .library
                .cards
                .iter()
                .any(|c| c.active && c.id == id)
        })
        || !s
            .providers
            .as_ref()?
            .iter()
            .any(|p| p.kind == kind && p.name == name && p.vehicle == "HTTP")
    {
        return None;
    }
    bump(&CH_PROVIDERS);
    let ticket = providers_rev();
    s.provider_progress = ProviderProgress {
        busy: Some((kind, name.clone())),
        error: None,
        ticket: Some(ticket),
    };
    drop(s);
    let request = crate::proxy::Request::UpdateProvider(kind, name);
    send(match profile {
        Some(id) => Message::ProfileProxy(id, request),
        None => Message::Proxy(request),
    });
    poke();
    Some(ticket)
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
pub fn note_flows(reply: crate::connections::Response) {
    let mut s = state().lock().unwrap();
    if mobile_suspended()
        || (cfg!(target_os = "android") && s.page != crate::preferences::Page::Links)
        || s.status.phase != Phase::Running
        || PAUSED.load(Ordering::Relaxed)
    {
        return;
    }
    let now = std::time::Instant::now();
    match reply.1 {
        Ok(flows) => {
            let elapsed = s.last.map_or(0., |t| now.duration_since(t).as_secs_f64());
            let mut flows = merge_flows(&s.flows, flows, elapsed);
            if s.flows.as_slice() == flows.as_slice() && s.flow_error.is_none() {
                s.last = Some(now);
                s.quiet = (s.quiet + 1).min(9);
                return;
            }
            shrink_if_sparse_vec(&mut flows);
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
    bump(&CH_FLOWS);
    let _ = wake_sender().try_send(());
}
#[test]
fn inactive_refresh_keeps_active_edit_but_not_catalog_ticket() {
    let mut old = Status::default();
    old.library.cards = serde_json::from_value(serde_json::json!([
        {"id":1,"name":"A","origin":"a","remote":true,"active":true,"updated":1},
        {"id":2,"name":"B","origin":"b","remote":true,"active":false,"updated":1}
    ]))
    .unwrap();
    old.library.busy = true;
    old.library.refreshing = Some(2);
    old.library.automatic = true;
    let mut new = old.clone();
    new.library.busy = false;
    new.library.refreshing = None;
    new.library.result = Some(Ok("ok".into()));
    new.library.cards[1].updated += 1;
    let complete = |before: &Status, after: &Status| {
        let mut local = State {
            status: Arc::new(before.clone()),
            library_results: 9,
            edit_floor: 7,
            ..Default::default()
        };
        local.note_library_result(after);
        (local.library_results, local.edit_floor)
    };
    assert_eq!(complete(&old, &old), (9, 7));
    assert_eq!(complete(&old, &new), (10, 7));
    let mut switched = new.clone();
    switched.library.cards[0].active = false;
    switched.library.cards[1].active = true;
    assert_eq!(complete(&old, &switched), (10, 10));
    let mut modified = new.clone();
    modified.library.cards[0].updated += 1;
    assert_eq!(complete(&old, &modified), (10, 10));
    // Same-second refresh, manual edits and unknown/bulk results stay strict.
    old.library.refreshing = Some(1);
    assert_eq!(complete(&old, &new), (10, 10));
    old.library.refreshing = None;
    assert_eq!(complete(&old, &new), (10, 10));
    old.library.refreshing = Some(2);
    old.library.automatic = false;
    assert_eq!(complete(&old, &new), (10, 10));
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
fn scheduled_geo_does_not_replace_subscription_feedback() {
    let old = Status::default();
    let mut done = Status::default();
    done.geo.result = Some(Err("geo".into()));
    assert_eq!(completion(&old, &done), Some("geo"));
    done.geo.scheduled = true;
    assert_eq!(completion(&old, &done), None);
    done.library.result = Some(Ok("import".into()));
    assert_eq!(completion(&old, &done), Some("import"));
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
fn probe_toast_keeps_the_summary_and_preserves_unrelated_notices() {
    let old = Status {
        delay_node: Some("synthetic".into()),
        ..Default::default()
    };
    for (detail, expected) in [
        (
            "Timeout (op=node_delay stage=http_status elapsed=2001ms status=504)",
            "Timeout",
        ),
        ("超时（op=delay stage=read_timeout elapsed=2001ms）", "超时"),
        ("Try again (offline)", "Try again (offline)"),
    ] {
        let failed = Status {
            notice: Some(detail.to_owned()),
            notice_success: Some(false),
            ..Default::default()
        };
        assert_eq!(
            completion_event(&old, &failed),
            Some((ToastLevel::Error, expected))
        );
        assert_eq!(
            completion_event(&Status::default(), &failed),
            Some((ToastLevel::Error, detail))
        );
    }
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
fn dns_cache_notice_carries_the_controller_result() {
    let old = Status::default();
    let words = &crate::i18n::t().service;
    for (text, kind) in [
        (words.dns_flushed, ToastLevel::Success),
        (words.dns_flush_failed, ToastLevel::Error),
    ] {
        let done = Status {
            notice: Some(text.into()),
            notice_success: Some(kind == ToastLevel::Success),
            ..Status::default()
        };
        assert_eq!(completion_event(&old, &done), Some((kind, text)));
    }
}

#[test]
fn global_errors_toast_once_per_attempt() {
    let clean = Status::default();
    let message = crate::i18n::t().network.existing;
    let mut failed = Status {
        network_error: Some(message.into()),
        ..Status::default()
    };
    assert_eq!(completion(&clean, &failed), Some(message));
    assert_eq!(completion(&failed, &failed), None);
    assert_eq!(completion(&failed, &clean), None);
    let previous = failed.clone();
    failed.notice = Some(message.into());
    assert_eq!(
        completion_event(&previous, &failed),
        Some((ToastLevel::Error, message))
    );
    assert_eq!(completion(&previous, &failed), Some(message));
    assert_eq!(completion(&failed, &previous), None);
    let app_error = Status {
        error: Some("offline".into()),
        ..Status::default()
    };
    assert_eq!(completion(&clean, &app_error), Some("offline"));
    assert_eq!(completion(&app_error, &app_error), None);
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
fn provider_failures_and_group_refreshes_keep_their_own_status() {
    use crate::proxy::ProviderKind;
    let mut s = State {
        providers: Some(Arc::new(vec![crate::proxy::Provider {
            kind: ProviderKind::Rule,
            name: "example".into(),
            count: 7,
            vehicle: "HTTP".into(),
            updated: String::new(),
        }])),
        provider_progress: ProviderProgress {
            busy: Some((ProviderKind::Rule, "example".into())),
            ticket: Some(42),
            error: None,
        },
        ..Default::default()
    };
    s.apply_groups(Err("group request".into()));
    assert!(s.provider_progress.busy.is_some());
    let list = || {
        Ok(Snapshot {
            providers: Some(vec![]),
            ..Default::default()
        })
    };
    s.apply_groups(list());
    assert!(s.provider_progress.busy.is_some());
    assert_eq!(s.providers.as_ref().unwrap()[0].count, 7);
    s.apply_groups(Ok(Snapshot {
        provider_update: true,
        provider_error: Some("source request".into()),
        ..Default::default()
    }));
    assert_eq!(s.error.as_deref(), Some("group request"));
    assert!(s.provider_progress.busy.is_none());
    assert_eq!(s.provider_progress.ticket, Some(42));
    assert_eq!(s.providers.as_ref().unwrap()[0].count, 7);
    s.apply_groups(Ok(Snapshot::default()));
    assert!(s.error.is_none());
    assert_eq!(s.provider_progress.error.as_deref(), Some("source request"));
    s.apply_groups(list());
    assert!(s.provider_progress.error.is_none());
    assert!(s.provider_progress.ticket.is_none());
    assert!(s.providers.unwrap().is_empty());
}

#[test]
fn group_failure_preserves_previous_snapshot_as_stale_and_clears_on_recovery() {
    let mut s = State::default();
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
    let mut s = State::default();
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
        edit_floor: 0,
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
        provider_progress: ProviderProgress::default(),
        rules: Arc::new(RuleList::new(vec![crate::routing::Rule {
            scope: String::new(),
            index: 1,
            line: "DOMAIN,example.com,DIRECT".into(),
            category: 0,
        }])),
        route_targets: Arc::new(vec![("Auto".into(), true)]),
        error: None,
        log_heads: [0; 2],
        events: Arc::new(std::collections::VecDeque::from([(
            1,
            "INFO".to_owned(),
            "kept".into(),
        )])),
        core_logs: Arc::new(std::collections::VecDeque::from([
            crate::logs::Entry {
                time: 3,
                level: crate::logs::Level::Debug,
                text: "debug noise".into(),
            },
            crate::logs::Entry {
                time: 2,
                level: crate::logs::Level::Warning,
                text: "keep warning".into(),
            },
            crate::logs::Entry {
                time: 1,
                level: crate::logs::Level::Error,
                text: "keep error".into(),
            },
        ])),
        quiet: 3,
        last: Some(std::time::Instant::now()),
        flows: Arc::new(vec![Arc::new(Flow {
            id: "f1".into(),
            ..Default::default()
        })]),
        flow_error: Some("stale".into()),
        profile_start: None,
        saw_running: false,
        saw_prompt: false,
        dir: PathBuf::new(),
    };
    s.release_ui_caches();
    assert!(s.flows.is_empty());
    assert!(s.flow_error.is_none());
    assert!(s.last.is_none());
    assert_eq!(s.quiet, 0);
    assert!(s.rules.items.is_empty());
    assert!(s.route_targets.is_empty());
    assert!(s.providers.is_none());
    assert!(!s.providers_requested);
    // Tray menu, recent events, and warning/error core logs stay intact.
    assert_eq!(s.status.yaml, "demo.yaml");
    assert!(s.groups.is_some());
    assert_eq!(s.events.len(), 1);
    assert_eq!(s.core_logs.len(), 2);
    assert!(s.core_logs.iter().all(|e| matches!(
        e.level,
        crate::logs::Level::Warning | crate::logs::Level::Error
    )));
}

// Mobile visibility, the wake receiver and the query cache are process-wide.
// Run these tests outside the desktop tests that share the same session.
#[cfg(test)]
pub(crate) fn isolated_mobile_test(name: &str) -> bool {
    const CHILD: &str = "CLASHLITE_UI_SLEEP_FIXTURE";
    if std::env::var(CHILD).as_deref() == Ok(name) {
        return true;
    }
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--exact", name, "--nocapture"])
        .env(CHILD, name)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("1 passed"));
    false
}

#[test]
fn mobile_cold_open_and_rebind_never_replay_a_saved_tunnel() {
    if !isolated_mobile_test("session::mobile_cold_open_and_rebind_never_replay_a_saved_tunnel") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    install_mobile(dir.path().into());
    let mut saved = Status {
        phase: Phase::Idle,
        available: true,
        yaml: "synthetic.yaml".into(),
        ..Status::default()
    };
    saved.prefs.startup_running = true;
    saved.prefs.startup_tun = true;
    // Cover the initial publish before the command channel is bound as well as later UI binds.
    note_status(saved.clone());
    let (tx, rx) = std::sync::mpsc::channel();
    bind_commands(tx);
    for visible in [true, false, true] {
        set_mobile_visibility(visible);
        note_status(saved.clone());
    }
    assert!(
        !rx.try_iter()
            .any(|m| matches!(m, Message::Run(_) | Message::Network(_)))
    );
    send(Message::Run(Action::Start));
    assert!(matches!(rx.try_recv(), Ok(Message::Run(Action::Start))));
}

#[test]
fn desktop_startup_waits_for_a_usable_profile_and_runs_once() {
    for action in [Action::Startup, Action::Start] {
        let mut session = State {
            profile_start: Some(action),
            ..State::default()
        };
        let mut status = Status {
            phase: Phase::Idle,
            ..Status::default()
        };
        status.prefs.startup_running = true;
        assert!(session.take_profile_start(&status).is_none());
        status.yaml = "synthetic.yaml".into();
        assert!(session.take_profile_start(&status).is_none());
        status.available = true;
        assert!(matches!(
            (action, session.take_profile_start(&status)),
            (Action::Startup, Some(Action::Startup)) | (Action::Start, Some(Action::Start))
        ));
        assert!(session.take_profile_start(&status).is_none());
        session.profile_start = Some(action);
        status.prefs.startup_running = false;
        assert!(session.take_profile_start(&status).is_none());
        status.prefs.startup_running = true;
        assert!(session.take_profile_start(&status).is_none());
    }
}

#[test]
fn mobile_background_discards_late_page_replies_until_resume() {
    if !isolated_mobile_test("session::mobile_background_discards_late_page_replies_until_resume") {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    install(dir.path().into(), false, true);
    let wake = take_wake();
    {
        let mut s = state().lock().unwrap();
        Arc::make_mut(&mut s.status).phase = Phase::Running;
        s.provider_progress.busy = Some((crate::proxy::ProviderKind::Proxy, "fixture".into()));
    }
    let deliver = || {
        note_flows((0, Ok(vec![Flow::default(); 1200])));
        note_groups(Ok(Snapshot {
            providers: Some(vec![]),
            ..Default::default()
        }));
        note_groups(Ok(Snapshot {
            rules: Some(Arc::new(vec![
                crate::routing::Rule {
                    scope: String::new(),
                    index: 1,
                    line: "MATCH,DIRECT".into(),
                    category: 0,
                };
                1200
            ])),
            ..Default::default()
        }));
    };
    set_mobile_visibility(false);
    deliver();
    // Group state is also the source of the running VPN notification.
    note_groups(Ok(Snapshot {
        groups: vec![crate::proxy::Group {
            name: "background".into(),
            ..Default::default()
        }],
        ..Default::default()
    }));
    {
        let s = state().lock().unwrap();
        assert_eq!(s.groups.as_ref().unwrap().groups[0].name, "background");
        assert!(s.flows.is_empty(), "late connections refilled the cache");
        assert!(s.rules.items.is_empty(), "late rules refilled the cache");
        assert!(s.providers.is_none(), "late providers refilled the cache");
        assert!(s.provider_progress.busy.is_none());
    }
    assert!(providers().is_none());
    assert!(!state().lock().unwrap().providers_requested);
    assert!(wake.is_empty());
    set_mobile_visibility(true);
    ask_show();
    assert!(wake.try_recv().is_ok());
    deliver();
    assert_eq!(flows().0.len(), 1200);
    assert_eq!(rules().items.len(), 1200);
    assert!(providers().is_some());

    // Same profile, phase and wall clock. A replacement core owns none of
    // the previous controller's live connection IDs, even on a paused UI.
    let prior = connection_view();
    let mut next = status().as_ref().clone();
    next.core_generation += 1;
    PAUSED.store(true, Ordering::Relaxed);
    note_status(next);
    let now = connection_view();
    assert_eq!(now.core_generation, prior.core_generation + 1);
    assert!(now.rows.is_empty());
    assert!(!PAUSED.load(Ordering::Relaxed));
    assert_eq!(prior.rows.len(), 1200);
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

// These tests publish or drop the same process-wide rule snapshot.
#[cfg(test)]
pub(crate) static RULES_TEST: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
fn note_groups_skips_rules_channel_bump_when_unchanged() {
    let _guard = RULES_TEST.lock().unwrap_or_else(|e| e.into_inner());
    VISIBLE.store(true, Ordering::Release);
    let sample_rule = crate::routing::Rule {
        scope: String::new(),
        index: 1,
        line: "DOMAIN,example.com,DIRECT".into(),
        category: 0,
    };
    let make_snapshot = |line: &str| {
        let mut nodes = std::collections::BTreeMap::new();
        nodes.insert("Auto".to_owned(), crate::proxy::Node::default());
        Ok(Snapshot {
            providers: None,
            rules: Some(Arc::new(vec![crate::routing::Rule {
                line: line.into(),
                ..sample_rule.clone()
            }])),
            groups: vec![crate::proxy::Group {
                name: "Auto".into(),
                ..Default::default()
            }],
            nodes,
            ..Default::default()
        })
    };

    note_groups(make_snapshot("DOMAIN,example.com,DIRECT"));
    let rev_after_first = CH_RULES.load(Ordering::Acquire);
    let ptr_after_first = rules();

    note_groups(make_snapshot("DOMAIN,example.com,DIRECT"));
    assert_eq!(CH_RULES.load(Ordering::Acquire), rev_after_first);
    assert!(Arc::ptr_eq(&rules(), &ptr_after_first));

    note_groups(make_snapshot("DOMAIN,changed.example.com,DIRECT"));
    assert!(CH_RULES.load(Ordering::Acquire) > rev_after_first);
    assert!(!Arc::ptr_eq(&rules(), &ptr_after_first));

    {
        let _guard = crate::service::queries::RULES_CACHE_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        release_ui_caches();
    }
    assert!(rules().items.is_empty());
    assert!(route_targets().is_empty());
    assert!(!routing_view().rules.loaded);
    let vacant = rules_rev();
    let empty = || {
        Ok(Snapshot {
            rules: Some(Arc::new(Vec::new())),
            ..Default::default()
        })
    };
    note_groups(empty());
    assert!(routing_view().rules.loaded);
    let loaded = rules_rev();
    assert!(
        loaded > vacant,
        "first successful read of an empty file must wake readers"
    );
    note_groups(empty());
    assert_eq!(rules_rev(), loaded);
    {
        let _guard = crate::service::queries::RULES_CACHE_TEST_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        release_ui_caches();
    }
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
#[test]
fn hidden_window_drops_late_rules_reply() {
    let _guard = RULES_TEST.lock().unwrap_or_else(|e| e.into_inner());
    let make_snapshot = |line: &str| {
        Ok(Snapshot {
            providers: None,
            rules: Some(Arc::new(vec![crate::routing::Rule {
                scope: String::new(),
                index: 1,
                line: line.into(),
                category: 0,
            }])),
            ..Default::default()
        })
    };

    set_remote_visibility(true, None);
    note_groups(make_snapshot("DOMAIN,first.example,DIRECT"));
    assert!(routing_view().rules.loaded);

    set_remote_visibility(false, None);
    assert!(rules().items.is_empty());
    // A ReadRules reply that outlived the hide must not repopulate state.
    note_groups(make_snapshot("DOMAIN,late.example,DIRECT"));
    assert!(rules().items.is_empty());
    assert!(!routing_view().rules.loaded);
}

#[test]
fn groups_rev_increments_even_when_previous_arc_drops() {
    let make_groups = |delay: Option<u64>| {
        let mut nodes = std::collections::BTreeMap::new();
        nodes.insert(
            "Node A".to_owned(),
            crate::proxy::Node {
                delay,
                ..Default::default()
            },
        );
        Ok(Snapshot {
            providers: None,
            groups: vec![crate::proxy::Group {
                name: "Auto".to_owned(),
                members: vec!["Node A".to_owned()],
                ..Default::default()
            }],
            nodes,
            ..Default::default()
        })
    };

    note_groups(make_groups(None));
    let rev1 = groups_rev();
    note_groups(make_groups(Some(88)));
    let rev2 = groups_rev();
    assert!(
        rev2 > rev1,
        "expected groups_rev to advance on delay update"
    );

    #[cfg(target_os = "macos")]
    {
        apply_remote_groups(GroupsMsg {
            groups: make_groups(Some(120)).ok().map(Arc::new),
            error: None,
        });
        let rev3 = groups_rev();
        assert!(
            rev3 > rev2,
            "expected apply_remote_groups to advance groups_rev"
        );
    }
}

#[cfg(target_os = "macos")]
#[test]
fn remote_visibility_keeps_rules_channel_revision() {
    let rev_before = CH_RULES.load(Ordering::Acquire);
    set_remote_visibility(true, Some(crate::preferences::Page::Rules));
    assert_eq!(CH_RULES.load(Ordering::Acquire), rev_before);
    set_remote_visibility(true, Some(crate::preferences::Page::Files));
    assert_eq!(CH_RULES.load(Ordering::Acquire), rev_before);
}

#[cfg(target_os = "macos")]
#[test]
fn channel_rev_never_sent_differs_from_normal_revisions() {
    assert_ne!(ChannelRev::default(), ChannelRev::NEVER_SENT);
    for raw in [0, 1, 2, 41] {
        let counter = AtomicU64::new(raw);
        assert_ne!(
            ChannelRev::from_atomic(&counter),
            ChannelRev::NEVER_SENT,
            "initial revision {raw}"
        );
    }
}

#[cfg(target_os = "macos")]
#[test]
fn channel_rev_bump_changes_revision_and_reads_are_stable() {
    let counter = AtomicU64::new(0);
    let before = ChannelRev::from_atomic(&counter);
    bump(&counter);
    let after = ChannelRev::from_atomic(&counter);
    assert_eq!(before.as_u64(), 0);
    assert_eq!(after.as_u64(), before.as_u64() + 1);
    assert_ne!(before, after);
    assert_eq!(after, ChannelRev::from_atomic(&counter));
}

#[cfg(target_os = "macos")]
#[test]
fn channel_revs_never_sent_triggers_first_send_on_every_channel() {
    let sent = ChannelRevs::never_sent();
    assert_eq!(sent.status, ChannelRev::NEVER_SENT);
    assert_eq!(sent.rate, ChannelRev::NEVER_SENT);
    assert_eq!(sent.groups, ChannelRev::NEVER_SENT);
    assert_eq!(sent.providers, ChannelRev::NEVER_SENT);
    assert_eq!(sent.rules, ChannelRev::NEVER_SENT);
    assert_eq!(sent.logs, ChannelRev::NEVER_SENT);
    assert_eq!(sent.flows, ChannelRev::NEVER_SENT);
    assert_eq!(sent.features, ChannelRev::NEVER_SENT);

    let current = channel_revisions();
    assert_ne!(current.status, sent.status);
    assert_ne!(current.rate, sent.rate);
    assert_ne!(current.groups, sent.groups);
    assert_ne!(current.providers, sent.providers);
    assert_ne!(current.rules, sent.rules);
    assert_ne!(current.logs, sent.logs);
    assert_ne!(current.flows, sent.flows);
    assert_ne!(current.features, sent.features);
}

pub fn note_quit() {
    QUIT.store(true, Ordering::Relaxed);
    poke();
}

pub fn quit_requested() -> bool {
    QUIT.load(Ordering::Relaxed)
}

pub fn request_relaunch() {
    RELAUNCH.store(true, Ordering::Relaxed);
}

pub fn relaunch_requested() -> bool {
    RELAUNCH.load(Ordering::Relaxed)
}

/// Waits for the service thread to finish its teardown. Returns false on timeout.
pub fn wait_quit(limit: std::time::Duration) -> bool {
    let deadline = std::time::Instant::now() + limit;
    while !quit_requested() {
        if std::time::Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    true
}

pub fn take_show() -> bool {
    SHOW.swap(false, Ordering::Relaxed)
}

pub fn take_show_page() -> Option<crate::preferences::Page> {
    SHOW_PAGE.lock().expect("show page").take()
}

pub fn initial_page(default: crate::preferences::Page) -> crate::preferences::Page {
    SHOW_PAGE
        .lock()
        .expect("show page")
        .take()
        .unwrap_or(default)
}

pub fn ask_show() {
    SHOW.store(true, Ordering::Relaxed);
    poke();
}

#[cfg(any(
    target_os = "macos",
    windows,
    target_os = "linux",
    target_os = "android"
))]
pub fn show_page(page: crate::preferences::Page) {
    *SHOW_PAGE.lock().expect("show page") = Some(page);
    SHOW.store(true, Ordering::Relaxed);
    poke();
}

pub fn request_local_quit() {
    LOCAL_QUIT.store(true, Ordering::Release);
    poke();
}

pub fn take_local_quit() -> bool {
    LOCAL_QUIT.swap(false, Ordering::AcqRel)
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
pub fn request_checks() {
    RUN_CHECKS.store(true, Ordering::Release);
}

pub fn take_run_checks() -> bool {
    RUN_CHECKS.swap(false, Ordering::AcqRel)
}

/// The agent keeps only the page identity of its attached helper. The helper
/// owns the actual window and local inputs.
#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
pub(crate) fn set_remote_visibility(visible: bool, page: Option<crate::preferences::Page>) {
    use crate::preferences::Page;
    VISIBLE.store(visible, Ordering::Relaxed);
    let mut state = state().lock().expect("session");
    if let Some(page) = page {
        state.page = page;
    }
    if !visible {
        state.release_ui_caches();
    }
    drop(state);
    if !visible {
        crate::service::queries::invalidate_rules_cache();
        crate::delay_cache::flush_and_unload();
        crate::platform::trim_memory();
    }
    // Flows and logs are dropped on page switch, so re-entering them must
    // resync. Rules remain cached until the window closes, so only real
    // content changes bump CH_RULES.
    if visible {
        match page {
            Some(Page::Links) => bump(&CH_FLOWS),
            Some(Page::Logs | Page::Test) => bump(&CH_LOGS),
            _ => {}
        }
    }
    notify_channel_change();
}

pub fn status() -> Arc<Status> {
    Arc::clone(&state().lock().expect("session").status)
}

/// Keep a paged editor's revision and the card it was derived from consistent.
pub fn library_view() -> (Arc<Status>, u64) {
    let (status, version, _) = library_edit_view();
    (status, version)
}

/// Read the active edit boundary atomically with its catalog ticket and profile.
pub fn library_edit_view() -> (Arc<Status>, u64, u64) {
    let state = state().lock().expect("session");
    (
        Arc::clone(&state.status),
        state.library_results,
        state.edit_floor,
    )
}

// The dashboard repaints on every traffic sample. Only copy the visible labels.
pub fn group_preview() -> Vec<(String, String)> {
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

/// A paged Android read must not label the previous snapshot with a new revision.
pub fn groups_view() -> (Option<Arc<Snapshot>>, u64) {
    let current = state().lock().expect("session");
    (current.groups.clone(), groups_rev())
}

pub fn groups() -> Option<Arc<Snapshot>> {
    state().lock().expect("session").groups.clone()
}

/// Stop the same sampler as the desktop pause button. A delayed command from
/// the old screen must never freeze another profile or a replacement core.
pub fn pause_mobile_connections(profile: u64, generation: u64, paused: bool) -> bool {
    let mut s = state().lock().expect("session");
    if generation == 0
        || s.page != crate::preferences::Page::Links
        || mobile_suspended()
        || s.status.phase != Phase::Running
        || s.status.core_generation != generation
        || !s
            .status
            .library
            .cards
            .iter()
            .any(|c| c.active && c.id == profile)
    {
        return false;
    }
    PAUSED.store(paused, Ordering::Relaxed);
    if !paused {
        // The time spent paused must not dilute the first live rate.
        s.last = None;
        s.quiet = 0;
    }
    true
}

pub fn leave_mobile_connections() {
    let mut s = state().lock().expect("session");
    PAUSED.store(false, Ordering::Relaxed);
    s.flows = Arc::default();
    s.flow_error = None;
    s.last = None;
    s.quiet = 0;
}

/// Read the connection rows and the runtime that produced them under one lock.
pub struct ConnectionView {
    pub profile: Option<u64>,
    pub core_generation: u64,
    pub rows: Arc<Vec<Arc<Flow>>>,
    pub error: Option<String>,
}

pub fn connection_view() -> ConnectionView {
    let state = state().lock().expect("session");
    let s = &state.status;
    ConnectionView {
        profile: s.library.cards.iter().find(|c| c.active).map(|c| c.id),
        core_generation: if s.phase == Phase::Running {
            s.core_generation
        } else {
            0
        },
        rows: Arc::clone(&state.flows),
        error: state.flow_error.clone(),
    }
}

pub fn flows() -> (Arc<Vec<Arc<Flow>>>, Option<String>) {
    let state = state().lock().expect("session");
    (Arc::clone(&state.flows), state.flow_error.clone())
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct WireFlow<T = Flow> {
    flow: T,
    // `Flow` marks per-second rates `#[serde(skip)]`; carry them explicitly so
    // the IPC wire format stays strongly typed without intermediate JSON Values.
    download_rate: Option<u64>,
    upload_rate: Option<u64>,
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct StatusMsg {
    status: Arc<Status>,
    // `Status` skips live sample buffers on its own serde impl; carry them
    // explicitly here without going through an intermediate `serde_json::Value`.
    // With serde's `rc` feature an `Arc` serializes exactly like its inner
    // value, so the wire format is unchanged while senders clone only the
    // handle and receivers reuse the decoded allocation.
    samples: TrafficSamples,
    totals: (u64, u64),
    traffic: Arc<crate::traffic::Summary>,
    toast: Option<String>,
    #[serde(default)]
    toast_level: Option<u8>,
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct RateMsg<S = std::collections::VecDeque<(u64, u64)>, T = crate::traffic::Summary> {
    rate: Option<crate::core::Rate>,
    samples: S,
    totals: (u64, u64),
    traffic: T,
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct GroupsMsg {
    groups: Option<Arc<crate::proxy::Snapshot>>,
    error: Option<String>,
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct ProvidersMsg {
    providers: Option<Arc<Vec<crate::proxy::Provider>>>,
    requested: bool,
    busy: Option<String>,
    #[serde(default)]
    kind: Option<crate::proxy::ProviderKind>,
    #[serde(default)]
    error: Option<String>,
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct RulesMsg {
    rules: Arc<Vec<crate::routing::Rule>>,
    targets: Arc<Vec<(String, bool)>>,
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct LogsMsg {
    #[serde(default)]
    heads: [u64; 2],
    events: Arc<std::collections::VecDeque<(u64, String, String)>>,
    core_logs: Arc<std::collections::VecDeque<crate::logs::Entry>>,
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct FlowsMsg<T = Vec<WireFlow>> {
    flows: T,
    flow_error: Option<String>,
    quiet: u8,
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct FeaturesMsg {
    features: serde_json::Value,
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
pub(crate) fn status_channel() -> StatusMsg {
    let mut state = state().lock().expect("session");
    let (toast, toast_level) = match state.toast.take() {
        Some((level, text)) => (Some(text), Some(level.as_u8())),
        None => (None, None),
    };
    StatusMsg {
        status: Arc::clone(&state.status),
        samples: Arc::clone(&state.status.samples),
        totals: state.status.totals,
        traffic: Arc::clone(&state.status.traffic),
        // Toasts are one-shot: whichever send takes one must not repeat it.
        toast,
        toast_level,
    }
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
// Share buffers for sending. Decode into owned values so inspecting a wire
// message does not allocate Arc headers until it is applied to the session.
pub(crate) fn rate_channel() -> RateMsg<TrafficSamples, Arc<crate::traffic::Summary>> {
    let state = state().lock().expect("session");
    let status = &state.status;
    RateMsg {
        rate: status.rate,
        samples: Arc::clone(&status.samples),
        totals: status.totals,
        traffic: Arc::clone(&status.traffic),
    }
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
pub(crate) fn groups_channel() -> GroupsMsg {
    let state = state().lock().expect("session");
    GroupsMsg {
        groups: state.groups.clone(),
        error: state.error.clone(),
    }
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
pub(crate) fn providers_channel() -> ProvidersMsg {
    let state = state().lock().expect("session");
    ProvidersMsg {
        providers: state.providers.clone(),
        requested: state.providers_requested,
        busy: state
            .provider_progress
            .busy
            .as_ref()
            .map(|(_, name)| name.clone()),
        kind: state.provider_progress.busy.as_ref().map(|(kind, _)| *kind),
        error: state.provider_progress.error.clone(),
    }
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
pub(crate) fn rules_channel() -> RulesMsg {
    let state = state().lock().expect("session");
    RulesMsg {
        rules: state.rules.items.clone(),
        targets: state.route_targets.clone(),
    }
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
pub(crate) fn logs_channel() -> LogsMsg {
    let state = state().lock().expect("session");
    LogsMsg {
        heads: state.log_heads,
        events: Arc::clone(&state.events),
        core_logs: Arc::clone(&state.core_logs),
    }
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
pub(crate) struct FlowRows(Arc<Vec<Arc<Flow>>>);

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
impl serde::Serialize for FlowRows {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        // Borrow rows from one immutable snapshot after releasing the session lock.
        serializer.collect_seq(self.0.iter().map(|flow| WireFlow {
            flow: flow.as_ref(),
            download_rate: flow.download_rate,
            upload_rate: flow.upload_rate,
        }))
    }
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
pub(crate) fn flows_channel() -> FlowsMsg<FlowRows> {
    let state = state().lock().expect("session");
    FlowsMsg {
        flows: FlowRows(Arc::clone(&state.flows)),
        flow_error: state.flow_error.clone(),
        quiet: state.quiet,
    }
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
pub(crate) fn features_channel() -> FeaturesMsg {
    FeaturesMsg {
        features: crate::features::remote_wire(),
    }
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
fn wake_ui() {
    SHELL_DIRTY.store(true, Ordering::Release);
    wake_frontend();
    if let Some(sender) = WAKE.get() {
        let _ = sender.try_send(());
    }
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
pub(crate) fn apply_remote_status(msg: StatusMsg) {
    let StatusMsg {
        status,
        samples,
        totals,
        traffic,
        toast,
        toast_level,
    } = msg;
    let mut status = status;
    // `Status` skips samples/totals/traffic when serialized, so restore
    // them from the outer Arc fields. A freshly decoded Arc is unique,
    // so `make_mut` reuses it instead of cloning the whole status.
    let restored = Arc::make_mut(&mut status);
    restored.samples = samples;
    restored.totals = totals;
    restored.traffic = traffic;
    let mut state = state().lock().expect("session");
    state.status = status;
    if let Some(toast) = toast {
        let level = toast_level.map_or(ToastLevel::Info, ToastLevel::from_u8);
        state.toast = Some((level, toast));
    }
    drop(state);
    INITIALIZED.store(true, Ordering::Release);
    HOME_DIRTY.store(true, Ordering::Release);
    wake_ui();
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
pub(crate) fn apply_remote_rate(msg: RateMsg) {
    let mut state = state().lock().expect("session");
    let status = Arc::make_mut(&mut state.status);
    status.rate = msg.rate;
    status.samples = Arc::new(msg.samples);
    status.totals = msg.totals;
    status.traffic = Arc::new(msg.traffic);
    drop(state);
    INITIALIZED.store(true, Ordering::Release);
    HOME_DIRTY.store(true, Ordering::Release);
    if let Some(sender) = WAKE.get() {
        let _ = sender.try_send(());
    }
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
pub(crate) fn apply_remote_groups(msg: GroupsMsg) {
    let mut state = state().lock().expect("session");
    state.groups = msg.groups;
    state.error = msg.error;
    drop(state);
    bump(&CH_GROUPS);
    HOME_DIRTY.store(true, Ordering::Release);
    wake_ui();
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
pub(crate) fn apply_remote_providers(msg: ProvidersMsg) {
    let mut state = state().lock().expect("session");
    state.providers = msg.providers;
    state.providers_requested = msg.requested;
    state.provider_progress = ProviderProgress {
        busy: msg
            .busy
            .map(|name| (msg.kind.unwrap_or(crate::proxy::ProviderKind::Proxy), name)),
        error: msg.error,
        ticket: None,
    };
    drop(state);
    wake_ui();
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
pub(crate) fn apply_remote_rules(msg: RulesMsg) {
    let rules = Arc::new(RuleList::from_shared(msg.rules));
    let mut state = state().lock().expect("session");
    state.rules = rules;
    state.route_targets = msg.targets;
    drop(state);
    wake_ui();
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
pub(crate) fn apply_remote_logs(msg: LogsMsg) {
    let mut state = state().lock().expect("session");
    state.log_heads = msg.heads;
    state.events = msg.events;
    state.core_logs = msg.core_logs;
    drop(state);
    wake_ui();
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
pub(crate) fn apply_remote_flows(msg: FlowsMsg) {
    let flows: Vec<Arc<Flow>> = msg
        .flows
        .into_iter()
        .map(|mut wire| {
            wire.flow.download_rate = wire.download_rate;
            wire.flow.upload_rate = wire.upload_rate;
            Arc::new(wire.flow)
        })
        .collect();
    let mut state = state().lock().expect("session");
    state.flows = Arc::new(flows);
    state.flow_error = msg.flow_error;
    state.quiet = msg.quiet;
    state.last = None;
    drop(state);
    FLOWS_DIRTY.store(true, Ordering::Release);
    wake_ui();
}

#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
pub(crate) fn apply_remote_features(msg: FeaturesMsg) {
    crate::features::apply_remote_wire(msg.features);
    HOME_DIRTY.store(true, Ordering::Release);
    wake_ui();
}

#[cfg(target_os = "macos")]
#[test]
fn remote_rate_updates_only_live_fields() {
    let yaml_before = status().yaml.clone();
    let mut samples = std::collections::VecDeque::new();
    samples.push_back((3, 4));
    let traffic = crate::traffic::Summary {
        today: (5, 6),
        month: (7, 8),
        days: vec![(1, 2, 3)],
    };
    apply_remote_rate(RateMsg {
        rate: Some(crate::core::Rate { down: 10, up: 20 }),
        samples,
        totals: (1, 2),
        traffic,
    });
    let rate = rate().expect("rate applied");
    assert_eq!((rate.down, rate.up), (10, 20));
    assert_eq!(status().totals, (1, 2));
    assert_eq!(status().yaml, yaml_before);
    assert_eq!(status().samples.front(), Some(&(3, 4)));
    assert_eq!(status().traffic.today, (5, 6));
}

#[cfg(target_os = "macos")]
#[test]
fn remote_status_and_flows_roundtrip_skipped_fields() {
    let mut samples = std::collections::VecDeque::new();
    samples.push_back((128, 256));
    let status_msg = StatusMsg {
        status: Arc::new(Status {
            yaml: "demo.yaml".into(),
            ..Status::default()
        }),
        samples: Arc::new(samples.clone()),
        totals: (1024, 2048),
        traffic: Arc::new(crate::traffic::Summary {
            today: (11, 22),
            month: (33, 44),
            days: vec![(1, 2, 3)],
        }),
        toast: Some("ok".into()),
        toast_level: Some(ToastLevel::Success.as_u8()),
    };
    let wire_status = serde_json::to_string(&status_msg).expect("encode status");
    let decoded_status: StatusMsg = serde_json::from_str(&wire_status).expect("decode status");
    assert_eq!(decoded_status.status.yaml, "demo.yaml");
    assert_eq!(*decoded_status.samples, samples);
    assert_eq!(decoded_status.totals, (1024, 2048));
    assert_eq!(decoded_status.traffic.today, (11, 22));
    assert_eq!(decoded_status.traffic.month, (33, 44));
    assert_eq!(decoded_status.traffic.days, vec![(1, 2, 3)]);
    assert_eq!(decoded_status.toast.as_deref(), Some("ok"));
    // `Status` serde skips the live fields; only the outer fields carry them.
    assert!(decoded_status.status.samples.is_empty());
    assert_eq!(decoded_status.status.totals, (0, 0));
    assert_eq!(
        *decoded_status.status.traffic,
        crate::traffic::Summary::default()
    );
    let decoded_samples = Arc::clone(&decoded_status.samples);
    let decoded_traffic = Arc::clone(&decoded_status.traffic);
    apply_remote_status(decoded_status);
    assert_eq!(status().yaml, "demo.yaml");
    assert_eq!(status().totals, (1024, 2048));
    assert!(Arc::ptr_eq(&status().samples, &decoded_samples));
    assert!(Arc::ptr_eq(&status().traffic, &decoded_traffic));
    assert_eq!(take_toast_event(), Some((ToastLevel::Success, "ok".into())));

    let flows_msg = FlowsMsg {
        flows: vec![WireFlow {
            flow: Flow {
                id: "f1".into(),
                host: "example.com".into(),
                down: 500,
                up: 100,
                ..Flow::default()
            },
            download_rate: Some(42),
            upload_rate: Some(7),
        }],
        flow_error: None,
        quiet: 2,
    };
    let mut row = flows_msg.flows[0].flow.clone();
    row.download_rate = Some(42);
    row.upload_rate = Some(7);
    let borrowed = FlowsMsg {
        flows: FlowRows(Arc::new(vec![Arc::new(row)])),
        flow_error: None,
        quiet: 2,
    };
    assert_eq!(
        serde_json::to_vec(&borrowed).unwrap(),
        serde_json::to_vec(&flows_msg).unwrap()
    );
    let wire_flows = serde_json::to_string(&flows_msg).expect("encode flows");
    let decoded_flows: FlowsMsg = serde_json::from_str(&wire_flows).expect("decode flows");
    assert_eq!(decoded_flows.flows.len(), 1);
    assert_eq!(decoded_flows.flows[0].flow.id, "f1");
    assert_eq!(decoded_flows.flows[0].download_rate, Some(42));
    assert_eq!(decoded_flows.flows[0].upload_rate, Some(7));
}

#[cfg(target_os = "macos")]
#[test]
fn remote_arc_messages_roundtrip_transparent_json() {
    // Arc fields serialize like their inner values, so decoding yields
    // equal contents in fresh Arc allocations.
    let groups = GroupsMsg {
        groups: Some(Arc::new(crate::proxy::Snapshot {
            groups: vec![crate::proxy::Group {
                name: "Auto".into(),
                members: vec!["Node A".into()],
                ..Default::default()
            }],
            ..Default::default()
        })),
        error: None,
    };
    let decoded_groups: GroupsMsg =
        serde_json::from_str(&serde_json::to_string(&groups).expect("encode groups"))
            .expect("decode groups");
    assert_eq!(
        decoded_groups.groups.as_deref().expect("groups").groups[0].name,
        "Auto"
    );

    let providers = vec![crate::proxy::Provider {
        kind: crate::proxy::ProviderKind::Proxy,
        name: "p".into(),
        vehicle: "FILE".into(),
        count: 1,
        updated: String::new(),
    }];
    let providers_msg = ProvidersMsg {
        providers: Some(Arc::new(providers.clone())),
        requested: true,
        busy: None,
        kind: None,
        error: None,
    };
    let decoded_providers: ProvidersMsg =
        serde_json::from_str(&serde_json::to_string(&providers_msg).expect("encode providers"))
            .expect("decode providers");
    assert_eq!(decoded_providers.providers.as_deref(), Some(&providers));

    let mut events = std::collections::VecDeque::new();
    events.push_back((1, "s".into(), "m".into()));
    let mut core_logs = std::collections::VecDeque::new();
    core_logs.push_back(crate::logs::Entry {
        time: 1,
        level: crate::logs::Level::Info,
        text: "ok".into(),
    });
    let logs_msg = LogsMsg {
        heads: [1, 2],
        events: Arc::new(events.clone()),
        core_logs: Arc::new(core_logs.clone()),
    };
    let decoded_logs: LogsMsg =
        serde_json::from_str(&serde_json::to_string(&logs_msg).expect("encode logs"))
            .expect("decode logs");
    assert_eq!(decoded_logs.heads, [1, 2]);
    assert_eq!(*decoded_logs.events, events);
    assert_eq!(*decoded_logs.core_logs, core_logs);
}

#[cfg(test)]
#[path = "alloc_probe.rs"]
pub(crate) mod alloc_probe;
