use crate::core::{Core, Files, Rate};
use crate::i18n::t;
use crate::network::{Mode, Session};
#[cfg(any(target_os = "macos", target_os = "linux"))]
use crate::platform::TunGrant as Grant;
use crate::preferences::{Change, Preferences};
use crate::subscriptions::{Card, Operation};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
    sync::mpsc::{self, RecvTimeoutError, Sender},
    time::Duration,
};
mod catalog;
#[cfg(any(target_os = "android", test))]
mod legacy;
mod lifecycle;
mod net;
mod preview;
pub(crate) mod queries;
#[cfg(any(target_os = "macos", windows, target_os = "linux"))]
pub(crate) use queries::invalidate_rules_cache;
mod repair;
mod revive;
mod status;
mod store;
use repair::RepairOps;
pub use repair::{MobileMaintenance, RepairBlock, RepairPlan, RepairReport};
pub use status::{Action, GeoRequest, GeoState, LegacyLoad, Library, Message, Phase, Status};
use store::{load_files, persist, save_state};
#[cfg(target_os = "macos")]
const SYSTEM_PROXY_REFRESH: Option<Duration> = Some(Duration::from_secs(2));
#[cfg(not(target_os = "macos"))]
const SYSTEM_PROXY_REFRESH: Option<Duration> = None;
pub(crate) fn verify_core(path: &Path) -> Result<(), &'static str> {
    let digest = crate::core::digest(path).map_err(|err| match err.kind() {
        std::io::ErrorKind::NotFound => t().service.core_missing,
        std::io::ErrorKind::PermissionDenied => t().core.permission,
        _ => t().service.core_unreadable,
    })?;
    if digest != env!("CONCORD_SHA256") {
        return Err(t().service.core_mismatch);
    }
    Ok(())
}
fn routing_changed(old: &Files, next: &Files) -> bool {
    if old.yaml != next.yaml {
        return false;
    }
    let (a, b) = (old.profiles.routes(), next.profiles.routes());
    if a == b {
        return false;
    }
    if let (Some(a), Some(b)) = (a, b)
        && crate::smart::same_runtime(a.smart.as_ref(), b.smart.as_ref())
    {
        let mut comparable = a.clone();
        comparable.smart.clone_from(&b.smart);
        return &comparable != b;
    }
    true
}

/// Names the change when it needs a running core to restart, for error messages.
fn restart_reason(old: &Files, next: &Files, subscription: bool) -> Option<&'static str> {
    let dns = old.prefs.secure_dns != next.prefs.secure_dns
        || old.dns.effective() != next.dns.effective();
    let lan = old.prefs.allow_lan != next.prefs.allow_lan;
    let port = old.prefs.mixed_port != next.prefs.mixed_port;
    let ipv6 = old.prefs.ipv6 != next.prefs.ipv6;
    let sniffer = old.prefs.sniffer != next.prefs.sniffer;
    let yaml = old.yaml != next.yaml;
    let routing = routing_changed(old, next);
    if !(routing || yaml || dns || lan || port || ipv6 || sniffer) {
        return None;
    }
    Some(if routing {
        t().service.restart.routing
    } else if subscription || yaml {
        t().service.restart.subscription
    } else if dns {
        t().service.restart.dns
    } else if lan {
        t().service.restart.lan
    } else if ipv6 {
        t().service.restart.ipv6
    } else if sniffer {
        t().service.restart.sniffer
    } else {
        t().service.restart.port
    })
}

// Stay on the existing snapshot channel without losing which action failed.
// On a transport error the session keeps its last known rows. When the
// controller returned fresh counts we publish those even on a content error.
fn provider_snapshot(reply: crate::proxy::Reply, update: bool) -> crate::proxy::Snapshot {
    let mut snapshot = reply.unwrap_or_else(|error| crate::proxy::Snapshot {
        provider_error: Some(error),
        ..Default::default()
    });
    snapshot.provider_update = update;
    snapshot
}

// A provider reply contains counts, not the new members of the active groups.
// Read membership on the service thread after accepting the current epoch.
pub(crate) fn publish_provider_result(
    core: Option<&mut Core>,
    reply: crate::proxy::Reply,
    mut publish: impl FnMut(crate::proxy::Reply),
) {
    let loaded = reply.is_ok();
    publish(Ok(provider_snapshot(reply, true)));
    if loaded && let Some(c) = core {
        publish(
            c.controller
                .apply(crate::proxy::Request::Refresh, &mut c.mode),
        );
    }
}

fn spawn_catalog(
    pending: &mut Option<mpsc::Receiver<crate::subscriptions::Prepared>>,
    job: impl FnOnce() -> crate::subscriptions::Prepared + Send + 'static,
) {
    let (send, receive) = mpsc::channel();
    *pending = Some(receive);
    std::thread::spawn(move || {
        let _ = send.send(job());
    });
}

// A running service is positive evidence. A missing core or network mode may
// just mean recovery, a blocked takeover, or --local-once. Only explicit
// Stop / network switches clear the corresponding persisted intent.
fn checkpoint_startup(
    path: &std::path::Path,
    files: &mut Files,
    view: &mut Status,
    running: bool,
    mode: Mode,
    proxy_override: bool,
) {
    let prefs = &mut files.prefs;
    let previous = *prefs;
    if running {
        prefs.startup_running = true;
        if !view.recovery && view.network_error.is_none() {
            prefs.startup_proxy |= mode.system() && !proxy_override;
            prefs.startup_tun |= mode.tun();
        }
    }
    if previous != *prefs || view.save_failed {
        save_state(path, files, view);
    }
}

/// The host-side changes of a repair. Runs on the service thread, which owns the
/// proxy session, the core and the settings file.
struct LiveRepair<'a, 's> {
    session: &'a mut Session<'s>,
    core: &'a mut Option<Core>,
    tasks: &'a mut CoreTasks,
    files: &'a mut Files,
    dir: &'a Path,
    path: &'a Path,
    view: &'a mut Status,
}

impl RepairOps for LiveRepair<'_, '_> {
    fn set_system_proxy(&mut self, on: bool) -> Result<(), String> {
        self.session
            .set(self.core.as_ref(), self.session.mode.with_system(on))
            .map_err(String::from)
    }
    fn start_core(&mut self) -> Result<(), String> {
        self.tasks.retire();
        *self.core = None;
        match verify_core(&self.files.exe).and_then(|()| Core::start(self.files, self.dir)) {
            Ok(next) => {
                *self.view = Status::running(self.files, &next);
                *self.core = Some(next);
                self.files.prefs.startup_running = true;
                Ok(())
            }
            Err(e) => {
                *self.view = Status::idle(self.files);
                Err(e.into())
            }
        }
    }
    fn persist(&mut self) -> Result<(), String> {
        save_state(self.path, self.files, self.view);
        if self.view.save_failed {
            Err(t().service.save_failed.into())
        } else {
            Ok(())
        }
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn remember_tun_network(prefs: &mut Preferences, mode: Mode, tun_changed: bool) {
    // Only called after positive readback. Turning TUN off keeps the grant.
    if tun_changed {
        prefs.startup_tun = mode.tun();
        prefs.tun_authorized = true;
    } else {
        prefs.startup_proxy = mode.system();
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn switch_tun_network(
    session: &mut Session<'_>,
    core: &mut Option<Core>,
    files: &mut Files,
    dir: &Path,
    next: Mode,
    approved: Option<Grant>,
) -> Result<(), &'static str> {
    // An already authorized session owns both sides of the hot switch.
    if !next.tun() || core.as_ref().is_none_or(Core::privileged_session) {
        return session.set(core.as_ref(), next);
    }
    if session.pending() {
        return Err(t().service.restore_first);
    }
    // Cancelled authorization must leave the old service and its ports intact.
    let grant = approved.ok_or(t().service.tun_reauth)?;
    let previous = session.mode.with_tun(false);
    let mode = core.as_ref().map(|c| c.mode);
    session.release(core.as_ref())?;
    drop(core.take());
    files.tun_grant = Some(grant);
    let start = |files: &Files| {
        verify_core(&files.exe)?;
        Core::start_with_mode(files, dir, mode)
    };
    let result = start(files).and_then(|new| {
        *core = Some(new);
        session.resume(core.as_ref(), next)
    });
    if result.is_err() {
        // Never destroy a listener that may still own the system proxy.
        if session.mode != Mode::Local {
            session.release(core.as_ref())?;
        }
        drop(core.take());
        files.tun_grant = None;
        *core = Some(start(files).map_err(|_| t().service.tun_recover_failed)?);
        session.resume(core.as_ref(), previous)?;
    }
    result
}

enum DelayUpdate {
    Node { name: String, delay: u64 },
    Done(Result<(), String>),
}

// Both an active controller and an isolated preview use the same probe URL,
// timeout, concurrency limit and per-node progress channel.
fn measure_members(
    controller: crate::proxy::Controller,
    probe: crate::proxy::Probe,
    members: Vec<String>,
    tx: &Sender<DelayUpdate>,
    cancel: &std::sync::Arc<AtomicBool>,
) {
    let queue = std::sync::Arc::new(std::sync::Mutex::new(std::collections::VecDeque::from(
        members,
    )));
    let workers = queue.lock().map(|q| q.len()).unwrap_or(1).clamp(1, 8);
    let mut handles = Vec::with_capacity(workers);
    for _ in 0..workers {
        let queue = queue.clone();
        let controller = controller.clone();
        let tx = tx.clone();
        let cancel = cancel.clone();
        handles.push(std::thread::spawn(move || {
            while !cancel.load(std::sync::atomic::Ordering::Relaxed) {
                let next = queue.lock().ok().and_then(|mut q| q.pop_front());
                let Some(name) = next else { break };
                let delay = controller.measure_node_delay(&name, probe).unwrap_or(0);
                if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                    break;
                }
                if tx.send(DelayUpdate::Node { name, delay }).is_err() {
                    break;
                }
            }
        }));
    }
    for handle in handles {
        let _ = handle.join();
    }
}

/// Generation of one core instance. The payload stays private so only
/// `Default` and `next` (on retire) can mint a generation inside this
/// module; a connection token remains a plain `u64` and can never be
/// passed where a generation is expected, or vice versa.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct CoreEpoch(u64);

impl CoreEpoch {
    fn next(self) -> Self {
        Self(self.0.wrapping_add(1))
    }
}

struct DelayTask {
    epoch: CoreEpoch,
    rx: mpsc::Receiver<DelayUpdate>,
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    // Only this probe owns these delay fields. None keeps the spinner
    // visible until a node replies. Selection and mode belong to the latest
    // controller snapshot, which is shared with Android.
    probed: std::collections::HashMap<String, Option<u64>>,
}

/// Background work bound to one core instance. Replacing or stopping the core
/// retires all of it, and late results from an older epoch are dropped.
#[derive(Default)]
struct CoreTasks {
    epoch: CoreEpoch,
    fetching: Option<(CoreEpoch, mpsc::Receiver<crate::connections::Response>)>,
    delay: Option<DelayTask>,
    providers: Option<(CoreEpoch, mpsc::Receiver<crate::proxy::Reply>)>,
    bandwidth: Option<crate::bandwidth::Job>,
}
impl CoreTasks {
    fn cancel_delay(&mut self) {
        if let Some(task) = self.delay.take() {
            task.cancel
                .store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }

    fn cancel_active_delay(&mut self, view: &mut Status) -> bool {
        self.cancel_delay();
        if view.delay_group.is_none() && view.delay_node.is_none() {
            return false;
        }
        // Dropping the delay receiver already isolates late replies. Advancing
        // the core epoch would discard pending connection and provider queries.
        view.delay_group = None;
        view.delay_node = None;
        true
    }

    fn retire(&mut self) {
        self.cancel_delay();
        *self = Self {
            epoch: self.epoch.next(),
            ..Self::default()
        };
    }
}

/// Takes a finished background result. Work started against an earlier core is
/// dropped, and `Some(None)` means the worker exited without replying.
fn take_current<T>(
    slot: &mut Option<(CoreEpoch, mpsc::Receiver<T>)>,
    current_epoch: CoreEpoch,
) -> Option<Option<T>> {
    let (epoch, rx) = slot.as_ref()?;
    if *epoch != current_epoch {
        *slot = None;
        return None;
    }
    let completed = match rx.try_recv() {
        Ok(result) => Some(Some(result)),
        Err(mpsc::TryRecvError::Disconnected) => Some(None),
        Err(mpsc::TryRecvError::Empty) => None,
    };
    if completed.is_some() {
        *slot = None;
    }
    completed
}

fn format_startup_logs(
    version: &str,
    mode: &str,
    profile: Option<&str>,
    endpoint: &str,
    api: std::net::SocketAddr,
    tun: bool,
) -> Vec<crate::logs::Entry> {
    let now = crate::subscriptions::now();
    let profile = profile.filter(|s| !s.is_empty()).unwrap_or("-");
    let mut entries = vec![crate::logs::Entry {
        time: now,
        level: crate::logs::Level::Info,
        text: format!(
            "Concord {version} started (mode={mode}, profile={profile}, tun={})",
            if tun { "on" } else { "off" }
        ),
    }];
    if !endpoint.is_empty() {
        entries.push(crate::logs::Entry {
            time: now,
            level: crate::logs::Level::Info,
            text: format!("Listening on {endpoint} (api={api})"),
        });
    }
    entries.push(crate::logs::Entry {
        time: now,
        level: crate::logs::Level::Debug,
        text: "Core log stream subscribed (level=debug)".to_owned(),
    });
    entries
}

fn core_startup_logs(
    core: &Core,
    files: &Files,
    mode: crate::proxy::ProxyMode,
    tun: bool,
) -> Vec<crate::logs::Entry> {
    let profile = files
        .profiles
        .cards()
        .into_iter()
        .find(|card| card.active)
        .map(|card| card.name);
    format_startup_logs(
        &core.version,
        mode.as_str(),
        profile.as_deref(),
        &core.endpoint,
        core.controller.address,
        tun,
    )
}

/// Re-bind the enhancer to every ordinary (non-enhanced) library snapshot.
/// Source bindings are in-memory, so startup and every adopted catalog must
/// refresh them; removed sources are forgotten so a future card id reuse
/// cannot inherit the old confirmation binding.
fn observe_enhance_sources(
    profiles: &crate::subscriptions::Catalog,
    known: &mut std::collections::HashMap<u64, (u64, PathBuf)>,
) {
    let mut next = std::collections::HashMap::new();
    for card in profiles.precheck_sources() {
        let stamp = (card.revision, card.path);
        // Catalog snapshots are immutable. Changing a label, reordering cards
        // or adopting a derived copy does not require parsing the same source.
        if known.get(&card.id) != Some(&stamp) {
            let tree = crate::subscriptions::read_snapshot(&stamp.1)
                .ok()
                .and_then(|text| serde_yaml::from_str::<serde_json::Value>(&text).ok());
            let Some(tree) = tree.filter(serde_json::Value::is_object) else {
                continue;
            };
            crate::features::enhance::runtime::observe_source(
                &format!("native-{}", card.id),
                card.revision,
                &tree,
            );
        }
        next.insert(card.id, stamp);
    }
    for id in known.keys().filter(|id| !next.contains_key(id)) {
        crate::features::enhance::runtime::forget_source(&format!("native-{id}"));
    }
    *known = next;
}

enum DelayPoll {
    Progress(Vec<(String, u64)>),
    Done(Result<(), String>, Vec<(String, u64)>),
}

pub(crate) fn service_poll_interval(task_busy: bool) -> Duration {
    // The core emits one traffic sample per second. Poll quickly only while a
    // background task needs low-latency progress; when merely visible and idle,
    // use the same 650 ms cadence as hidden idle to avoid 5 Hz wakeups.
    Duration::from_millis(if task_busy { 200 } else { 650 })
}

/// While a window is open, follow Debug logs for the Logs page; while hidden
/// in tray mode, follow Warning+ so routine DNS/TCP chatter does not churn
/// heap memory while Diagnostics still captures recent warnings and errors.
pub(crate) fn log_follow_level(visible: bool) -> crate::logs::Level {
    if visible {
        crate::logs::Level::Debug
    } else {
        crate::logs::Level::Warning
    }
}

fn poll_delay_task(slot: &mut Option<DelayTask>, current_epoch: CoreEpoch) -> Option<DelayPoll> {
    let task = slot.as_mut()?;
    if task.epoch != current_epoch {
        task.cancel
            .store(true, std::sync::atomic::Ordering::Relaxed);
        *slot = None;
        return None;
    }
    let mut updates = Vec::new();
    loop {
        match task.rx.try_recv() {
            Ok(DelayUpdate::Node { name, delay }) => {
                if let Some(value) = task.probed.get_mut(&name) {
                    *value = Some(delay);
                }
                updates.push((name, delay));
            }
            Ok(DelayUpdate::Done(result)) => {
                *slot = None;
                return Some(DelayPoll::Done(result, updates));
            }
            Err(mpsc::TryRecvError::Empty) => break,
            Err(mpsc::TryRecvError::Disconnected) => {
                *slot = None;
                return Some(DelayPoll::Done(
                    Err(t().service.delay_interrupted.into()),
                    updates,
                ));
            }
        }
    }
    (!updates.is_empty()).then_some(DelayPoll::Progress(updates))
}

// A probe only owns delay values. Applying its launch-time snapshot could
// revert a selection, a provider refresh or a mode switch made in the meantime.
fn merge_delays(
    mut current: crate::proxy::Snapshot,
    updates: Vec<(String, u64)>,
) -> Option<crate::proxy::Snapshot> {
    let mut changed = false;
    for (name, delay) in updates {
        if let Some(node) = current.nodes.get_mut(&name)
            && node.delay != Some(delay)
        {
            node.delay = Some(delay);
            changed = true;
        }
    }
    changed.then_some(current)
}

/// Concurrent selection, mode and refresh requests can return pre-probe
/// delays. Overlay only nodes owned by the current probe on a full reply.
fn merge_delay_snapshot(
    slot: &Option<DelayTask>,
    current_epoch: CoreEpoch,
    mut fresh: crate::proxy::Snapshot,
) -> crate::proxy::Snapshot {
    if let Some(task) = slot
        && task.epoch == current_epoch
        && fresh.providers.is_none()
        && fresh.rules.is_none()
    {
        for (name, delay) in &task.probed {
            if let Some(node) = fresh.nodes.get_mut(name) {
                node.delay = *delay;
            }
        }
    }
    fresh
}

pub fn start(
    dir: PathBuf,
    publish: impl Fn(Status) + Send + 'static,
    groups: impl Fn(crate::proxy::Reply) + Send + 'static,
    flows: impl Fn(crate::connections::Response) + Send + 'static,
    logs: impl Fn(Vec<crate::logs::Entry>) + Send + Sync + 'static,
    finished: impl FnOnce() + Send + 'static,
) -> Sender<Message> {
    let exe = std::env::current_exe()
        .expect("application path")
        .with_file_name(format!("concord{}", std::env::consts::EXE_SUFFIX));
    // Messages from loading settings appear before the window can report the
    // system's languages, so start from the saved choice and the environment.
    let saved = saved_prefs(&dir).map(|p| p.language).unwrap_or_default();
    crate::i18n::apply(saved, crate::i18n::environment().iter().map(String::as_str));
    serve_with_geo(dir, exe, None, publish, groups, flows, logs, finished)
}
/// Starts the service with explicit core executable and bundled geodata paths
/// (used on Android where `current_exe()` is `app_process64` and `nativeLibraryDir`
/// may only contain shared libraries).
#[allow(clippy::too_many_arguments)]
pub fn start_with_paths(
    dir: PathBuf,
    exe: PathBuf,
    bundled_geo: PathBuf,
    language: Option<crate::i18n::Language>,
    publish: impl Fn(Status) + Send + 'static,
    groups: impl Fn(crate::proxy::Reply) + Send + 'static,
    flows: impl Fn(crate::connections::Response) + Send + 'static,
    logs: impl Fn(Vec<crate::logs::Entry>) + Send + Sync + 'static,
    finished: impl FnOnce() + Send + 'static,
) -> Sender<Message> {
    let saved = language
        .or_else(|| saved_prefs(&dir).map(|p| p.language))
        .unwrap_or_default();
    crate::i18n::apply(saved, crate::i18n::environment().iter().map(String::as_str));
    serve_with_geo(
        dir,
        exe,
        Some(bundled_geo),
        publish,
        groups,
        flows,
        logs,
        finished,
    )
}
/// The saved choices, read before the service loads and repairs its files.
pub fn saved_prefs(dir: &Path) -> Option<Preferences> {
    std::fs::read(dir.join("files.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<Files>(&b).ok())
        .map(|f| f.prefs)
}
#[cfg(test)]
pub(crate) fn serve(
    dir: PathBuf,
    exe: PathBuf,
    publish: impl Fn(Status) + Send + 'static,
    groups: impl Fn(crate::proxy::Reply) + Send + 'static,
    flows: impl Fn(crate::connections::Response) + Send + 'static,
    logs: impl Fn(Vec<crate::logs::Entry>) + Send + Sync + 'static,
    finished: impl FnOnce() + Send + 'static,
) -> Sender<Message> {
    serve_with_geo(dir, exe, None, publish, groups, flows, logs, finished)
}
#[allow(clippy::too_many_arguments)]
fn serve_with_geo(
    dir: PathBuf,
    exe: PathBuf,
    bundled_geo: Option<PathBuf>,
    publish: impl Fn(Status) + Send + 'static,
    groups: impl Fn(crate::proxy::Reply) + Send + 'static,
    flows: impl Fn(crate::connections::Response) + Send + 'static,
    logs: impl Fn(Vec<crate::logs::Entry>) + Send + Sync + 'static,
    finished: impl FnOnce() + Send + 'static,
) -> Sender<Message> {
    let (tx, rx) = mpsc::channel();
    let self_tx = tx.clone();
    let logs: std::sync::Arc<dyn Fn(Vec<crate::logs::Entry>) + Send + Sync> =
        std::sync::Arc::new(logs);
    std::thread::spawn(move || {
        let mut session = Session::new(&dir);
        let recovery_error = session.recover_startup().err().map(String::from);
        let path = dir.join("files.json");
        #[cfg(target_os = "android")]
        crate::subscriptions::vault::set_android_dir(&dir);
        #[cfg(all(target_os = "android", not(test)))]
        if !path.is_file()
            && !legacy::wait_for_import(&rx, &publish, |skip_history| {
                crate::subscriptions::legacy::migrate_with_history(
                    &dir,
                    &exe,
                    || crate::platform::android::legacy_snapshot().map_err(|_| ()),
                    |id, index| {
                        if skip_history {
                            Ok(String::new())
                        } else {
                            crate::platform::android::legacy_history(id, index).map_err(|_| ())
                        }
                    },
                    true,
                    |files| {
                        files.prefs.vault =
                            Some(crate::subscriptions::vault::create(None).map_err(|_| ())?);
                        persist(&path, files).map_err(|_| ())
                    },
                )
            })
        {
            finished();
            return;
        }
        let (mut files, load_error) = load_files(&path);
        #[cfg(not(test))]
        {
            crate::features::init(&dir);
            crate::features::network::sync_host_dns(&files.dns);
        }
        // Service fixtures share a process with module tests. Opening an unrelated
        // fixture must not replace every module's temporary data directory.
        #[cfg(test)]
        let feature_init = std::sync::Once::new();
        files.exe = exe;
        files.bundled_geo = bundled_geo;
        files.profiles.migrate(&files.yaml);
        #[cfg(target_os = "android")]
        files.profiles.adopt_picked_sources(&dir);
        // A removal that was still undoable when the last run ended has no strip now.
        files.profiles.discard_removed(&dir);
        #[cfg(unix)]
        let unlock_result = crate::subscriptions::vault::unlock_on_startup(&mut files);
        session.bypass = files.bypass.clone();
        let mut view = Status::idle(&files);
        if view.error.is_none() {
            view.error = load_error;
        }
        #[cfg(unix)]
        if let Err(reason) = unlock_result {
            view.error = Some(reason.into());
        }
        view.network_error = recovery_error;
        view.recovery = session.pending();
        view.system_proxy = session.system_proxy(None);
        #[cfg(windows)]
        let mut proxy_watch = crate::network::ProxyWatch::default();
        let mut proxy_checked = std::time::Instant::now();
        #[cfg(target_os = "macos")]
        let mut tun_route_checked = std::time::Instant::now();
        #[cfg(target_os = "macos")]
        let mut tun_route_recovered: Option<std::time::Instant> = None;
        let mut pending: Option<mpsc::Receiver<crate::subscriptions::Prepared>> = None;
        let mut feature_worker: Option<mpsc::Sender<crate::features::Work>> = None;
        // Cancel switch of the batch refresh running on the catalog thread, if any.
        let mut update_cancel: Option<std::sync::Arc<AtomicBool>> = None;
        // Settings and expected profile count from a restore waiting on `pending`.
        let mut restoring: Option<(
            Preferences,
            crate::dns::Settings,
            Option<Vec<String>>,
            usize,
        )> = None;
        let mut enhance_sources = std::collections::HashMap::new();
        let mut native_apply_pending = false;
        #[cfg(not(test))]
        observe_enhance_sources(&files.profiles, &mut enhance_sources);
        let mut manual_update = false;
        let mut proxy_start_override = false;
        let mut updater = crate::updater::Manager::new(&dir, &files.prefs);
        let mut history = crate::traffic::History::load(&dir);
        let traffic = std::cell::RefCell::new(std::sync::Arc::new(
            history.summary(crate::traffic::today()),
        ));
        let geo = std::cell::RefCell::new(GeoState {
            meta: crate::geo::Meta::load(&dir),
            ..Default::default()
        });
        let mut geo_task: Option<mpsc::Receiver<Result<u64, &'static str>>> = None;
        let mut geo_restart = false;
        let mut geo_activation = lifecycle::GeoActivation::default();
        let mut geo_retry_at = 0;
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        let mut dns_checked_at = std::time::Instant::now();
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        let mut dns_pending: Option<Vec<String>> = None;
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        let mut dns_restart = false;
        // Status is rebuilt during a core restart. Keep the operation identity
        // through download, validation and applying the active profile.
        let catalog_change = std::cell::Cell::new(catalog::PendingChange::Save);
        let catalog_auto = std::cell::Cell::new(false);
        let proxy_started_at = std::cell::Cell::new(0u64);
        let publish = |s: &Status, busy: bool, updater: &crate::updater::Manager| {
            let mut status = s.clone();
            let proxy_active = status.phase == Phase::Running && status.network.active();
            let since = if proxy_active {
                let current = proxy_started_at.get();
                if current != 0 {
                    current
                } else {
                    let ts = crate::subscriptions::now();
                    proxy_started_at.set(ts);
                    ts
                }
            } else {
                proxy_started_at.set(0);
                0
            };
            status.proxy_started_at = since;
            status.traffic = traffic.borrow().clone();
            status.geo = geo.borrow().clone();
            status.library.busy = busy;
            if !busy {
                catalog_change.set(catalog::PendingChange::Save);
                catalog_auto.set(false);
            } else if catalog_auto.get() {
                // Starting a core rebuilds Status while the worker is still running.
                status.library.automatic = true;
            }
            status.library.refreshing = catalog_change.get().refreshing();
            status.update_prompt = updater.prompt;
            status.update_confirm = updater.confirm;
            (*status.update).clone_from(&updater.state);
            publish(status)
        };
        publish(&view, pending.is_some(), &updater);
        let mut core: Option<Core> = None;
        let mut tasks = CoreTasks::default();
        #[cfg(any(target_os = "macos", target_os = "linux"))]
        let mut authorization: Option<mpsc::Receiver<Result<Grant, &'static str>>> = None;
        #[cfg(target_os = "macos")]
        let mut proxy_authorization: Option<mpsc::Receiver<Result<(), &'static str>>> = None;
        let mut check_at = std::time::Instant::now();
        let mut smart_retry = None;
        let mut log_follow: Option<crate::logs::Follow> = None;
        let mut log_retry = std::time::Instant::now();
        let mut revive = revive::Revive::default();
        loop {
            let level = log_follow_level(
                crate::session::VISIBLE.load(std::sync::atomic::Ordering::Relaxed),
            );
            let desired = core.as_ref();
            let restart = match (desired, &log_follow) {
                (None, None) => false,
                (Some(c), Some(f)) if f.secret == c.controller.secret && f.level == level => {
                    // A stream the core closed is retried, but not in a tight loop.
                    !f.alive() && log_retry.elapsed() >= Duration::from_secs(5)
                }
                _ => true,
            };
            if restart {
                let new_core = match (desired, &log_follow) {
                    (Some(c), Some(f)) => f.secret != c.controller.secret,
                    (Some(_), None) => true,
                    _ => false,
                };
                log_retry = std::time::Instant::now();
                if new_core && let Some(c) = desired {
                    logs(core_startup_logs(c, &files, view.mode, session.mode.tun()));
                }
                log_follow =
                    desired.and_then(|c| crate::logs::follow(&c.controller, level, logs.clone()));
            }
            #[cfg(windows)]
            if proxy_watch.due(
                session.mode.system()
                    || crate::session::VISIBLE.load(std::sync::atomic::Ordering::Relaxed),
            ) {
                let changed = session.mode.system()
                    && core
                        .as_ref()
                        .and_then(|c| c.http_port)
                        .is_some_and(|port| session.check_windows_proxy(port) == Ok(true));
                let observed = session.system_proxy(core.as_ref());
                if changed {
                    view.network = session.mode;
                    view.recovery = session.pending();
                    view.network_error = Some(t().service.windows_proxy_changed.into());
                }
                if changed || view.system_proxy != observed {
                    view.system_proxy = observed;
                    publish(&view, pending.is_some(), &updater);
                }
            }
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            if core.is_none() {
                files.tun_grant = None;
            }
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            if !view.tun_authorizing {
                authorization = None;
            }
            #[cfg(target_os = "macos")]
            if !view.proxy_authorizing {
                proxy_authorization = None;
            }
            let refresh = SYSTEM_PROXY_REFRESH.filter(|_| {
                session.mode.system()
                    || crate::session::VISIBLE.load(std::sync::atomic::Ordering::Relaxed)
            });
            if refresh.is_some_and(|interval| proxy_checked.elapsed() >= interval) {
                #[cfg(target_os = "macos")]
                let relinquished = session.mode.system()
                    && core
                        .as_ref()
                        .and_then(|c| c.http_port)
                        .is_some_and(|port| session.check_macos_proxy(port) == Ok(true));
                #[cfg(not(target_os = "macos"))]
                let relinquished = false;
                let next = session.system_proxy(core.as_ref());
                proxy_checked = std::time::Instant::now();
                if relinquished {
                    #[cfg(target_os = "macos")]
                    {
                        remember_tun_network(&mut files.prefs, session.mode, false);
                        save_state(&path, &files, &mut view);
                    }
                    view.network = session.mode;
                    view.recovery = session.pending();
                    view.system_proxy = next;
                    view.network_error = Some(t().service.macos_proxy_changed.into());
                    publish(&view, pending.is_some(), &updater);
                } else if view.system_proxy != next {
                    view.system_proxy = next;
                    publish(&view, pending.is_some(), &updater);
                }
            }
            #[cfg(target_os = "macos")]
            if session.mode.tun()
                && tun_route_checked.elapsed() >= Duration::from_secs(10)
                && let Some(c) = core.as_ref()
                && c.uses_fake_ip
                && let Some((probe, address)) = c.tun_route.as_ref()
            {
                use crate::platform::macos_tun::{TunRouteCheck, check_fake_ip_route};
                tun_route_checked = std::time::Instant::now();
                if let TunRouteCheck::Leaked(iface) = check_fake_ip_route(probe, address) {
                    let can_recover = tun_route_recovered
                        .is_none_or(|at| at.elapsed() >= Duration::from_secs(30));
                    if can_recover {
                        tun_route_recovered = Some(std::time::Instant::now());
                        let _ = c.set_tun(false);
                        let reenabled = c.set_tun(true);
                        let after = if reenabled.is_ok() {
                            check_fake_ip_route(probe, address)
                        } else {
                            TunRouteCheck::Leaked(iface.clone())
                        };
                        match after {
                            TunRouteCheck::Healthy(_) => tun_route_recovered = None,
                            TunRouteCheck::Leaked(_) => {
                                let _ = c.set_tun(false);
                                let now = std::time::SystemTime::now()
                                    .duration_since(std::time::UNIX_EPOCH)
                                    .map_or(0, |d| d.as_secs());
                                let entry = format!(
                                    "=== {now} reason=tun_route_lost before={iface} after={after:?} ===\n"
                                );
                                crate::core::append_crash_log(&dir, &entry);
                                session.mode = session.mode.with_tun(false);
                                view.network = session.mode;
                                view.network_error = Some(t().service.tun_route_lost.into());
                                tun_route_recovered = None;
                                publish(&view, pending.is_some(), &updater);
                            }
                            TunRouteCheck::Unknown => {}
                        }
                    }
                }
            }
            let merged_groups = |reply: crate::proxy::Reply| {
                groups(reply.map(|snap| merge_delay_snapshot(&tasks.delay, tasks.epoch, snap)));
            };
            if let (Some(j), Some(c)) = (&tasks.bandwidth, core.as_mut())
                && j.tick(&mut view.bandwidth, c, &merged_groups)
            {
                if !view.bandwidth.running {
                    if let Some((group, node)) = view.bandwidth.selected.take()
                        && files
                            .profiles
                            .remember(crate::proxy::Request::Select(group, node))
                    {
                        save_state(&path, &files, &mut view);
                    }
                    tasks.bandwidth = None;
                }
                publish(&view, pending.is_some(), &updater);
            }
            updater.port = core.as_ref().and_then(|c| c.http_port);
            updater.mirror = files.prefs.update_mirror;
            let switched = updater
                .set_beta(files.prefs.update_channel == crate::preferences::UpdateChannel::Beta);
            if switched || updater.tick(files.prefs.auto_update_check) {
                use crate::updater::State;
                if manual_update && !matches!(updater.state, State::Checking) {
                    manual_update = false;
                    let u = &t().update;
                    view.notice = match &updater.state {
                        State::Current | State::Empty
                            if cfg!(target_os = "android")
                                && updater.beta != crate::updater::is_preview_build() =>
                        {
                            Some(
                                if updater.beta {
                                    u.no_compatible_preview
                                } else {
                                    u.no_compatible_stable
                                }
                                .into(),
                            )
                        }
                        State::Current => Some(u.latest.into()),
                        State::Empty => Some(u.no_release.into()),
                        State::Failed(err) => Some(err.clone()),
                        State::Missing(version) => Some(t().update_state.missing(version)),
                        _ => None, // Available releases already open their own dialog.
                    };
                    publish(&view, pending.is_some(), &updater);
                    view.notice = None;
                } else {
                    publish(&view, pending.is_some(), &updater);
                }
            }
            if let Some((epoch, rx)) = &tasks.fetching {
                if *epoch != tasks.epoch {
                    tasks.fetching = None;
                } else {
                    match rx.try_recv() {
                        Ok(response) => {
                            tasks.fetching = None;
                            let unresponsive = match &response.1 {
                                Ok(_) => {
                                    revive.healthy();
                                    false
                                }
                                Err(_) => core.is_some() && revive.controller_timeout(),
                            };
                            flows(response);
                            if unresponsive {
                                tasks.retire();
                                if let Some(c) = core.as_mut() {
                                    c.record_exit(&dir, "unresponsive");
                                }
                                let issue =
                                    session.core_failed(files.prefs.fail_closed, core.as_ref());
                                core = None;
                                let issue = if files.prefs.fail_closed {
                                    session.reserve_failed_port().err().or(issue)
                                } else {
                                    issue
                                };
                                view = Status::idle(&files);
                                view.network = session.mode;
                                let reason = t().service.core_unresponsive;
                                view.error = Some(
                                    match revive.failure(
                                        files.prefs.auto_restart,
                                        std::time::Instant::now(),
                                    ) {
                                        Some(delay) => {
                                            t().service.core_restarting(reason, delay.as_secs())
                                        }
                                        None => reason.into(),
                                    },
                                );
                                view.network_error = issue.map(String::from);
                                view.recovery = session.pending();
                                publish(&view, pending.is_some(), &updater);
                            }
                        }
                        Err(mpsc::TryRecvError::Disconnected) => tasks.fetching = None,
                        Err(mpsc::TryRecvError::Empty) => {}
                    }
                }
            }
            if let Some(rx) = &geo_task {
                let done = match rx.try_recv() {
                    Ok(result) => Some(result),
                    Err(mpsc::TryRecvError::Disconnected) => {
                        Some(Err(t().service.task_interrupted))
                    }
                    Err(mpsc::TryRecvError::Empty) => None,
                };
                if let Some(result) = done {
                    geo_task = None;
                    geo_retry_at = if result.is_err() {
                        crate::subscriptions::now().saturating_add(6 * 3600)
                    } else {
                        0
                    };
                    let scheduled = geo.borrow().scheduled;
                    geo_restart = result.is_ok()
                        && geo_activation.installed(
                            cfg!(target_os = "android"),
                            scheduled,
                            core.as_ref().map(|_| view.core_generation),
                        );
                    let updated = if cfg!(target_os = "android") && scheduled {
                        t().geo.updated_next
                    } else {
                        t().geo.updated_ok
                    };
                    *geo.borrow_mut() = GeoState {
                        scheduled,
                        meta: crate::geo::Meta::load(&dir),
                        busy: false,
                        result: Some(result.map(|_| updated.to_owned()).map_err(|e| e.to_owned())),
                    };
                    publish(&view, pending.is_some(), &updater);
                }
            }
            if let Some(reply) = take_current(&mut tasks.providers, tasks.epoch) {
                let reply = reply.unwrap_or_else(|| Err(t().proxy.providers_failed.to_owned()));
                publish_provider_result(core.as_mut(), reply, &groups);
            }
            match poll_delay_task(&mut tasks.delay, tasks.epoch) {
                Some(DelayPoll::Progress(updates)) => {
                    if let Some(current) = crate::session::groups()
                        && let Some(next) =
                            merge_delays(std::sync::Arc::unwrap_or_clone(current), updates)
                    {
                        groups(Ok(next));
                    }
                }
                Some(DelayPoll::Done(result, updates)) => {
                    // Concord records a zero delay on a timeout even when the
                    // probe request returns 504. Read it before clearing the spinner.
                    if let Some(c) = core.as_mut() {
                        groups(
                            c.controller
                                .apply(crate::proxy::Request::Refresh, &mut c.mode),
                        );
                    } else if !updates.is_empty()
                        && let Some(current) = crate::session::groups()
                        && let Some(next) =
                            merge_delays(std::sync::Arc::unwrap_or_clone(current), updates)
                    {
                        // A short probe may complete in one poll, after its
                        // private controller has already been released.
                        groups(Ok(next));
                    }
                    crate::delay_cache::finish_probe();
                    view.delay_group = None;
                    view.delay_node = None;
                    if let Err(error) = result {
                        view.notice = Some(error);
                        view.notice_success = Some(false);
                    }
                    publish(&view, pending.is_some(), &updater);
                    view.notice = None;
                    view.notice_success = None;
                }
                None => {}
            }
            let completed = pending.as_ref().and_then(|r| match r.try_recv() {
                Ok(value) => Some(value),
                Err(mpsc::TryRecvError::Disconnected) => {
                    Some(Err(t().service.task_interrupted.into()))
                }
                _ => None,
            });
            let mut automatic = false;
            let now = crate::subscriptions::now();
            let smart_due = files.profiles.smart_due().map(|(id, due)| {
                let retry = smart_retry
                    .filter(|(profile, _)| *profile == id)
                    .map_or(0, |(_, when)| when);
                (id, due.max(retry))
            });
            let scheduled = if pending.is_none()
                && tasks.bandwidth.is_none()
                && check_at.elapsed() >= Duration::from_secs(1)
            {
                check_at = std::time::Instant::now();
                files
                    .profiles
                    .claim_due(now)
                    .map(Operation::Update)
                    .or_else(|| {
                        smart_due
                            .filter(|(_, due)| now >= *due)
                            .map(|(id, _)| Operation::RefreshSmart(id))
                    })
            } else {
                None
            };
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            let approved = if completed.is_none()
                && scheduled.is_none()
                && let Some(receiver) = &authorization
            {
                match receiver.try_recv() {
                    Err(mpsc::TryRecvError::Empty) => None,
                    Ok(Ok(grant)) => {
                        view.tun_authorizing = false;
                        Some(grant)
                    }
                    failure => {
                        view.tun_authorizing = false;
                        view.network_error = Some(
                            match failure {
                                Ok(Err(e)) => e,
                                _ => t().service.tun_auth_interrupted,
                            }
                            .into(),
                        );
                        publish(&view, pending.is_some(), &updater);
                        continue;
                    }
                }
            } else {
                None
            };
            #[cfg(target_os = "macos")]
            let proxy_granted = if completed.is_none()
                && scheduled.is_none()
                && approved.is_none()
                && let Some(receiver) = &proxy_authorization
            {
                match receiver.try_recv() {
                    Err(mpsc::TryRecvError::Empty) => false,
                    Ok(Ok(())) => {
                        view.proxy_authorizing = false;
                        true
                    }
                    failure => {
                        view.proxy_authorizing = false;
                        view.network_error = Some(
                            match failure {
                                Ok(Err(e)) => e,
                                _ => t().service.proxy_auth_interrupted,
                            }
                            .into(),
                        );
                        publish(&view, pending.is_some(), &updater);
                        continue;
                    }
                }
            } else {
                false
            };
            #[cfg(not(target_os = "macos"))]
            let proxy_granted = false;
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            let granted = approved.is_some();
            #[cfg(not(any(target_os = "macos", target_os = "linux")))]
            let granted = false;
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            if session.mode.tun()
                && pending.is_none()
                && !dns_restart
                && let Some(c) = core.as_ref()
                && !c.tun_dns_snapshot.is_empty()
                && dns_checked_at.elapsed() >= std::time::Duration::from_secs(10)
            {
                dns_checked_at = std::time::Instant::now();
                let latest = crate::core::physical_dns_servers();
                if !latest.is_empty() && latest != c.tun_dns_snapshot {
                    // Require two consecutive observations to ignore transient DHCP flips.
                    if dns_pending.as_ref() == Some(&latest) {
                        dns_pending = None;
                        dns_restart = true;
                    } else {
                        dns_pending = Some(latest);
                    }
                } else {
                    dns_pending = None;
                }
            }
            let revived =
                core.is_none() && pending.is_none() && revive.take_due(std::time::Instant::now());
            #[cfg(any(target_os = "macos", target_os = "linux"))]
            let reload_dns = dns_restart && core.is_some() && pending.is_none();
            #[cfg(not(any(target_os = "macos", target_os = "linux")))]
            let reload_dns = false;
            let mut scheduled_geo = false;
            let msg = if let Some(value) = completed {
                pending = None;
                Message::Prepared(value)
            } else if granted {
                Message::Network(session.mode.with_tun(true))
            } else if proxy_granted {
                Message::Network(session.mode.with_system(true))
            } else if revived && files.prefs.auto_restart {
                Message::Run(Action::Startup)
            } else if geo_restart && core.is_some() && pending.is_none() {
                geo_restart = false;
                Message::Run(Action::Restart)
            } else if reload_dns {
                #[cfg(any(target_os = "macos", target_os = "linux"))]
                {
                    dns_restart = false;
                }
                Message::Run(Action::Restart)
            } else if let Some(op) = scheduled {
                automatic = true;
                Message::Subscription(op)
            } else if files.prefs.geo_days != 0
                && (!cfg!(target_os = "android") || session.mode.tun())
                && geo_task.is_none()
                && pending.is_none()
                && tasks.bandwidth.is_none()
                && core.as_ref().and_then(|c| c.http_port).is_some()
                && {
                    let g = geo.borrow();
                    crate::geo::due(
                        files.prefs.geo_days,
                        g.meta.updated.max(g.meta.reset_at),
                        geo_retry_at,
                        now,
                    )
                }
            {
                scheduled_geo = true;
                let g = geo.borrow();
                Message::Geo(GeoRequest::Update {
                    site: g.meta.site_url.clone(),
                    mmdb: g.meta.mmdb_url.clone(),
                })
            } else if let Some(c) = core.as_mut() {
                // The core emits one sample per second. Commands wake the receiver immediately.
                let task_busy = pending.is_some()
                    || tasks.fetching.is_some()
                    || tasks.providers.is_some()
                    || tasks.delay.is_some()
                    || tasks.bandwidth.is_some();
                let interval = service_poll_interval(task_busy);
                let wait = updater
                    .wait()
                    .map_or(interval, |d| d.min(interval))
                    .max(Duration::from_millis(50));
                match rx.recv_timeout(wait) {
                    Ok(m) => m,
                    Err(RecvTimeoutError::Disconnected) => break,
                    Err(RecvTimeoutError::Timeout) => {
                        #[cfg(all(
                            any(windows, target_os = "linux", target_os = "macos"),
                            not(test)
                        ))]
                        if session.guard_failed() {
                            let next = session.mode.with_system(false);
                            let error = session
                                .set(Some(c), next)
                                .err()
                                .unwrap_or(t().service.guard_exited);
                            view.network = session.mode;
                            view.recovery = session.pending();
                            view.network_error = Some(error.into());
                            publish(&view, pending.is_some(), &updater);
                        }
                        match c.poll() {
                            Ok(Some(rate)) => {
                                revive.healthy();
                                let samples = std::sync::Arc::make_mut(&mut view.samples);
                                if samples.len() == 301 {
                                    samples.pop_front();
                                }
                                samples.push_back((rate.down, rate.up));
                                view.totals.0 = view.totals.0.saturating_add(rate.down);
                                view.totals.1 = view.totals.1.saturating_add(rate.up);
                                let today = crate::traffic::today();
                                history.add(today, rate.down, rate.up);
                                history.save(false);
                                *traffic.borrow_mut() = std::sync::Arc::new(history.summary(today));
                                view.rate = Some(rate);
                                publish(&view, pending.is_some(), &updater)
                            }
                            Ok(None) => {}
                            Err(e) => {
                                history.save(true);
                                tasks.retire();
                                if let Some(c) = core.as_mut() {
                                    c.record_exit(&dir, "poll_lost");
                                }
                                let issue =
                                    session.core_failed(files.prefs.fail_closed, core.as_ref());
                                core = None;
                                let issue = if files.prefs.fail_closed {
                                    session.reserve_failed_port().err().or(issue)
                                } else {
                                    issue
                                };
                                view = Status::idle(&files);
                                view.network = session.mode;
                                let restart = revive
                                    .failure(files.prefs.auto_restart, std::time::Instant::now());
                                view.restart_exhausted =
                                    files.prefs.auto_restart && restart.is_none();
                                view.error = Some(match restart {
                                    None if view.restart_exhausted => {
                                        t().service.restart_exhausted.into()
                                    }
                                    Some(delay) => t().service.core_restarting(e, delay.as_secs()),
                                    None => e.into(),
                                });
                                view.network_error = issue.map(String::from);
                                view.recovery = session.pending();
                                publish(&view, pending.is_some(), &updater)
                            }
                        }
                        continue;
                    }
                }
            } else if let Some(wait) =
                pending
                    .as_ref()
                    .map(|_| Duration::from_millis(100))
                    .or_else(|| updater.wait())
                    .into_iter()
                    .chain(files.profiles.refresh_wait(now))
                    .chain(smart_due.map(|(_, due)| {
                        Duration::from_secs(due.saturating_sub(now).clamp(1, 3600))
                    }))
                    .chain(refresh.map(|interval| interval.saturating_sub(proxy_checked.elapsed())))
                    .chain(revive.wait(std::time::Instant::now()))
                    .chain(geo_task.as_ref().map(|_| Duration::from_millis(200)))
                    .chain(tasks.delay.as_ref().map(|_| service_poll_interval(true)))
                    .min()
            {
                match rx.recv_timeout(wait) {
                    Ok(m) => m,
                    Err(RecvTimeoutError::Timeout) => continue,
                    Err(_) => break,
                }
            } else {
                match rx.recv() {
                    Ok(m) => m,
                    Err(_) => break,
                }
            };
            #[cfg(any(target_os = "android", test))]
            let msg = match msg {
                Message::AndroidVpnStopped(generation) => {
                    if !crate::network::android::current_vpn(generation) {
                        continue;
                    }
                    // Only a stop for the currently owned TUN cancels an
                    // automatic retry. A retired tunnel cannot cancel its replacement.
                    revive.cancel();
                    Message::Network(crate::network::Mode::Local)
                }
                other => other,
            };
            // Keep the listener alive if the OS still points at this instance.
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            let before_shutdown = session.mode;
            let mut release_warning = None;
            if matches!(
                msg,
                Message::Quit | Message::Run(Action::Stop | Action::Start | Action::Restart)
            ) {
                revive.cancel();
            }
            let shutting_down = match &msg {
                Message::Quit | Message::Run(Action::Stop) => true,
                #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
                Message::Update(crate::updater::Action::Install) => true,
                _ => false,
            };
            if shutting_down {
                // Stop records its own intent only after a successful release.
                if !matches!(msg, Message::Run(Action::Stop)) {
                    checkpoint_startup(
                        &path,
                        &mut files,
                        &mut view,
                        core.is_some(),
                        session.mode,
                        proxy_start_override,
                    );
                    if view.save_failed && !matches!(msg, Message::Quit) {
                        view.notice = Some(t().service.save_failed.into());
                        publish(&view, pending.is_some(), &updater);
                        continue;
                    }
                }
                history.save(true);
                match session.prepare_shutdown(core.as_ref()) {
                    Ok(warning) => release_warning = warning,
                    Err(e) => {
                        view.network = session.mode;
                        view.recovery = session.pending();
                        view.network_error = Some(t().service.proxy_kept(e));
                        publish(&view, pending.is_some(), &updater);
                        crate::session::ask_show();
                        continue;
                    }
                }
            }
            let mut resume = None;
            #[cfg(target_os = "android")]
            let mut handoff = None;
            // A manual takeover request may also start the local service. Never
            // retain it across a failed start or a later subscription import.
            let mut requested_network = None;
            let (msg, local_check) = match msg {
                Message::CheckProfile(request) => {
                    let (command, reply) = request.split();
                    (Message::Feature(command), Some(reply))
                }
                other => (other, None),
            };
            let needs_worker = matches!(
                &msg,
                Message::Feature(_) | Message::PrecheckExtensions(_) | Message::NodeEditor(..)
            );
            #[cfg(test)]
            if needs_worker {
                feature_init.call_once(|| {
                    crate::features::init(&dir);
                    crate::features::network::sync_host_dns(&files.dns);
                    observe_enhance_sources(&files.profiles, &mut enhance_sources);
                });
            }
            if needs_worker && feature_worker.is_none() {
                // Feature modules can block on host transactions (and some on
                // the loopback core); keeping them off the service loop lets
                // those transactions be answered here instead of deadlocking.
                let (commands, incoming) = mpsc::channel::<crate::features::Work>();
                std::thread::spawn(move || {
                    for work in incoming {
                        work.run();
                    }
                });
                feature_worker = Some(commands);
            }
            let queue_feature = |work: crate::features::Work| {
                if let Some(worker) = &feature_worker {
                    let _ = worker.send(work);
                } else {
                    work.run();
                }
            };
            let precheck = |request| {
                let batch = crate::features::enhance::review::Batch::new(
                    files.profiles.precheck_sources(),
                    request,
                );
                queue_feature(crate::features::Work::Precheck(batch));
            };
            let exit_delay = matches!(&msg, Message::MobileExitDelay { .. });
            let mobile_reset = matches!(
                &msg,
                Message::MobileMaintenance(MobileMaintenance::Reset, _)
            );
            let mut bandwidth_review = None;
            let msg = match msg {
                Message::ReviewedBandwidth(name, auto, review) => {
                    bandwidth_review = Some(review);
                    Message::Bandwidth(Some((name, auto)))
                }
                Message::MobileCatalog(revision, _) | Message::MobileCancelUpdates(revision)
                    if revision != crate::session::library_results() =>
                {
                    view.notice = Some(t().studio.stale.into());
                    view.notice_success = Some(false);
                    publish(&view, pending.is_some(), &updater);
                    view.notice = None;
                    view.notice_success = None;
                    continue;
                }
                Message::MobileCatalog(_, op) => Message::Subscription(op),
                Message::MobileCancelUpdates(_) => Message::CancelUpdates,
                Message::MobileDnsMode(revision, secure, settings) => {
                    if pending.is_some()
                        || restoring.is_some()
                        || session.pending()
                        || core.is_some() != (view.phase == Phase::Running)
                        || files.dns.revision(files.prefs.secure_dns) != revision
                    {
                        view.notice = Some(t().studio.stale.into());
                        view.notice_success = Some(false);
                        publish(&view, pending.is_some(), &updater);
                        view.notice = None;
                        view.notice_success = None;
                        continue;
                    }
                    Message::DnsMode(secure, settings)
                }
                Message::MobileMaintenance(task, revision) => {
                    if pending.is_some()
                        || restoring.is_some()
                        || geo_task.is_some()
                        || session.pending()
                        || session.mode.active()
                        || core.is_some() != (view.phase == Phase::Running)
                        || task.revision(&view) != Some(revision)
                    {
                        view.notice = Some(t().studio.stale.into());
                        view.notice_success = Some(false);
                        publish(&view, pending.is_some(), &updater);
                        view.notice = None;
                        view.notice_success = None;
                        continue;
                    }
                    match task {
                        MobileMaintenance::Repair => Message::QuickRepair,
                        MobileMaintenance::Reset => Message::Set(Change::Reset),
                    }
                }
                other => other,
            };
            // Keep the target stable while a validated restore is preparing its
            // files. A stop or a quit is always allowed.
            if restoring.is_some()
                && (native_apply_pending || cfg!(target_os = "android"))
                && matches!(
                    &msg,
                    Message::Set(_)
                        | Message::Dns(_)
                        | Message::DnsMode(_, _)
                        | Message::Run(Action::Start | Action::Restart | Action::Startup)
                )
                || (restoring.is_some()
                    && cfg!(target_os = "android")
                    && matches!(&msg, Message::Network(next) if next.active()))
            {
                view.error = Some(crate::features::migration::native::diag_text("target_busy"));
                publish(&view, pending.is_some(), &updater);
                continue;
            }
            let msg = match msg {
                Message::Feature(mut command)
                    if command.module == "config_check" && command.action == "check" =>
                {
                    // Only the service knows which snapshot a card id names, the policy
                    // and where the verified kernel is; the check itself runs on the worker.
                    let mut request = std::mem::take(&mut command.payload);
                    let id = request.get("id").and_then(serde_json::Value::as_u64);
                    let draft = match request.get_mut("yaml").map(serde_json::Value::take) {
                        Some(serde_json::Value::String(text)) => Some(text),
                        _ => None,
                    };
                    let Some((yaml, routes)) = files.profiles.check_target(id, draft) else {
                        // Dropping the private sender tells the editor the target changed.
                        // A read-only check must never complete an unrelated catalog job.
                        if local_check.is_some() {
                            continue;
                        }
                        view.library.result = Some(Err(t().studio.stale.into()));
                        publish(&view, pending.is_some(), &updater);
                        continue;
                    };
                    let kernel = verify_core(&files.exe).is_ok();
                    command.action = "run".into();
                    command.payload = serde_json::json!({
                        "policy": crate::features::compat::check::HostPolicy { ipv6: files.prefs.ipv6 },
                        "acknowledged": request.get("acknowledged").cloned().unwrap_or_else(|| serde_json::json!([])),
                        "routes": serde_json::to_value(&routes).unwrap_or(serde_json::Value::Null),
                        "exe": if kernel { files.exe.to_string_lossy() } else { "".into() },
                        "dir": dir.to_string_lossy(),
                    });
                    command.payload["yaml"] = serde_json::Value::String(yaml);
                    Message::Feature(command)
                }
                Message::Feature(command)
                    if command.module == "network" && command.action == "apply" =>
                {
                    if let Some(settings) = crate::features::network::native_settings(&command) {
                        Message::Dns(settings)
                    } else {
                        view.error = Some(t().studio.stale.into());
                        publish(&view, pending.is_some(), &updater);
                        continue;
                    }
                }
                Message::Network(next) => {
                    // Checking for a pending restore costs a filesystem probe, so it
                    // only runs on the path that could start a core.
                    let recovery_pending =
                        core.is_none() && next != Mode::Local && session.pending();
                    match net::network_route(core.is_some(), recovery_pending, next) {
                        net::NetworkRoute::RefuseRecovery => {
                            view.network_error = Some(t().service.recovery_pending.into());
                            publish(&view, pending.is_some(), &updater);
                            continue;
                        }
                        net::NetworkRoute::StartCore => {
                            requested_network = Some(next);
                            Message::Run(Action::Start)
                        }
                        net::NetworkRoute::Apply
                            if geo_activation.reconnect(
                                view.core_generation,
                                session.mode,
                                next,
                            ) =>
                        {
                            requested_network = Some(next);
                            Message::Run(Action::Restart)
                        }
                        net::NetworkRoute::Apply => Message::Network(next),
                    }
                }
                other => other,
            };
            let Some(msg) = queries::handle(msg, &files, &dir, &groups) else {
                continue;
            };
            // A mobile preview is only valid for an idle target. The message
            // may have been queued before a tunnel or a catalog job started.
            if let Message::Feature(command) = &msg
                && command.module == "migration"
                && matches!(
                    command.action.as_str(),
                    "preview_native" | "apply_native" | "undo_native"
                )
                && command.payload.get("mobile_revision").is_some()
                && (view.mobile_port_locked() || pending.is_some())
            {
                use crate::features::migration::native;
                native::set_feedback(None, Some(native::diag_text("target_busy")));
                continue;
            }
            // Start the matching catalog job in this same turn. Enqueuing an
            // untagged second RestoreBundle could associate the recovery with
            // another restore or preference save that was already waiting.
            let msg = match msg {
                Message::ProfileCloseConnections {
                    profile,
                    core_generation,
                    id,
                } => {
                    // The core may have been replaced between the mobile check
                    // and this turn, even when the active profile did not change.
                    if core.is_none()
                        || view.phase != Phase::Running
                        || core_generation == 0
                        || view.core_generation != core_generation
                        || files.profiles.active_id() != Some(profile)
                    {
                        view.notice = Some(t().connections.close_failed.into());
                        view.notice_success = Some(false);
                        publish(&view, pending.is_some(), &updater);
                        view.notice = None;
                        view.notice_success = None;
                        continue;
                    }
                    Message::CloseConnections(id)
                }
                Message::MobileExitDelay {
                    profile,
                    core_generation,
                    node,
                } => {
                    if !view.network.tun()
                        || view.phase != Phase::Running
                        || view.core_generation != core_generation
                        || files.profiles.active_id() != Some(profile)
                        || pending.is_some()
                        || view.testing()
                        || view.tun_authorizing
                    {
                        continue;
                    }
                    Message::Proxy(crate::proxy::Request::NodeDelay(node))
                }
                Message::MobilePreview {
                    profile,
                    revision,
                    request,
                } => {
                    if core.is_some()
                        || view.phase != Phase::Idle
                        || view.tun_authorizing
                        || files.profiles.active_id() != Some(profile)
                        || revision != crate::session::library_results()
                        || pending.is_some()
                        || crate::session::groups_stale()
                    {
                        view.notice = Some(t().studio.stale.into());
                        view.notice_success = Some(false);
                    } else if let Some(current) = crate::session::groups() {
                        let mut snapshot = std::sync::Arc::unwrap_or_clone(current);
                        let result = preview::apply(
                            request,
                            &mut snapshot,
                            &mut files,
                            &mut view,
                            &mut tasks,
                            &path,
                        );
                        match result {
                            Ok(()) => {
                                // Publish testing flags before the cleared delay snapshot.
                                publish(&view, false, &updater);
                                groups(Ok(snapshot));
                                continue;
                            }
                            Err(message) => {
                                view.notice = Some(message.into());
                                view.notice_success = Some(false);
                            }
                        }
                    }
                    publish(&view, pending.is_some(), &updater);
                    view.notice = None;
                    view.notice_success = None;
                    continue;
                }
                Message::ProfileProxy(id, req) => {
                    if files.profiles.active_id() != Some(id) {
                        continue;
                    }
                    Message::Proxy(req)
                }
                Message::Feature(command)
                    if command.module == "migration" && command.action == "apply_native" =>
                {
                    use crate::features::migration::native;
                    if pending.is_some() {
                        native::set_feedback(None, Some(native::diag_text("target_busy")));
                        continue;
                    }
                    match native::apply_command(&files, &command) {
                        Ok(bundle) => {
                            native_apply_pending = true;
                            Message::RestoreBundle(Box::new(bundle))
                        }
                        Err(code) => {
                            let msg = native::diag_text(&code);
                            native::set_feedback(None, Some(msg.clone()));
                            view.library.result = Some(Err(msg));
                            publish(&view, false, &updater);
                            continue;
                        }
                    }
                }
                other => other,
            };
            match msg {
                #[cfg(any(target_os = "android", test))]
                Message::AndroidVpnStopped(_) => unreachable!("normalized before dispatch"),
                Message::MobileMaintenance(..)
                | Message::MobileDnsMode(..)
                | Message::ReviewedBandwidth(..)
                | Message::CheckProfile(_)
                | Message::MobileCatalog(..)
                | Message::MobileCancelUpdates(_)
                | Message::ProfileCloseConnections { .. }
                | Message::MobileExitDelay { .. }
                | Message::MobilePreview { .. }
                | Message::ProfileProxy(..) => {
                    unreachable!("normalized before dispatch")
                }
                // Read-only queries were answered by `queries::handle` above.
                #[cfg(any(target_os = "android", test))]
                Message::StageBackup { .. } => {}
                Message::ReadLink(..)
                | Message::ReadHistory(..)
                | Message::ReadVersion { .. }
                | Message::RenderConfig(_)
                | Message::ReadRules => {}
                Message::Feature(command)
                    if command.module == "nodes" && command.action == "load_native" =>
                {
                    let reply = crate::features::nodes::load_native(command, &files);
                    view.notice = Some(
                        if reply.ok {
                            t().studio.custom_created
                        } else {
                            t().studio.custom_failed
                        }
                        .into(),
                    );
                    crate::features::common::remember_reply(reply);
                    publish(&view, pending.is_some(), &updater);
                    view.notice = None;
                    continue;
                }
                Message::Feature(mut command)
                    if command.module == "network" && command.action == "load_native" =>
                {
                    let current = files
                        .profiles
                        .cards()
                        .into_iter()
                        .find(|c| c.active && command.payload["id"] == c.id);
                    let raw = crate::subscriptions::read_snapshot(&files.yaml).ok();
                    if let (Some(card), Some(raw)) = (current, raw)
                        && let Ok(tree) = serde_yaml::from_str::<serde_json::Value>(&raw)
                    {
                        let pid = format!("native-{}", card.id);
                        command.envelope.profile_id = Some(pid.clone());
                        command.action = "context".into();
                        command.payload = serde_json::json!({"profile_id":pid,"revision":card.updated,"tree":{"dns":tree.get("dns").cloned().unwrap_or_else(||serde_json::json!({})),"ipv6":tree["ipv6"].as_bool().unwrap_or(files.prefs.ipv6)}});
                        crate::features::dispatch(command);
                        crate::features::network::sync_host_dns(&files.dns);
                    } else {
                        view.error = Some(t().studio.stale.into());
                        publish(&view, pending.is_some(), &updater);
                    }
                    continue;
                }
                Message::Feature(mut command)
                    if command.module == "enhance" && command.action == "preview_native" =>
                {
                    let explicit = command
                        .payload
                        .get("id")
                        .and_then(serde_json::Value::as_u64);
                    let cards = files.profiles.cards();
                    let source = cards.into_iter().find(|c| {
                        let normal = !c
                            .draft
                            .as_ref()
                            .is_some_and(|(key, _)| key.starts_with("enhanced:"));
                        normal && explicit.map_or(c.active, |id| c.id == id)
                    });
                    let tree = source
                        .as_ref()
                        .and_then(|card| files.profiles.snapshot_for_copy(card.id))
                        .and_then(|(_, raw)| serde_yaml::from_str::<serde_json::Value>(&raw).ok());
                    if let (Some(card), Some(tree)) = (source, tree)
                        && tree.is_object()
                    {
                        let pid = format!("native-{}", card.id);
                        crate::features::enhance::runtime::observe_source(
                            &pid,
                            card.updated,
                            &tree,
                        );
                        command.envelope.profile_id = Some(pid.clone());
                        if command.payload.get("checked_revision").is_none() {
                            command.envelope.base_revision =
                                crate::features::enhance::panel_summary()["revision"]
                                    .as_u64()
                                    .unwrap_or(0);
                        }
                        command.action = "preview".into();
                        command.payload = serde_json::json!({"candidate":{
                            "profile_id": pid,
                            "revision": card.updated,
                            "origin": "profile",
                            "tree": tree,
                            "tree_digest": crate::features::enhance::runtime::source_tree_digest(&tree),
                        }});
                        crate::features::dispatch(command);
                    } else {
                        view.library.result = Some(Err(t().studio.stale.into()));
                        publish(&view, pending.is_some(), &updater);
                    }
                    continue;
                }
                Message::Feature(command)
                    if command.module == "enhance" && command.action == "precheck_all_native" =>
                {
                    precheck(None);
                    continue;
                }
                Message::NodeEditor(command, reply) => {
                    let task =
                        crate::features::nodes::Task::prepare(command, reply, &files.profiles);
                    queue_feature(crate::features::Work::Nodes(Box::new(task)));
                    continue;
                }
                Message::PrecheckExtensions(request) => {
                    precheck(Some(request));
                    continue;
                }
                Message::Feature(ref command)
                    if matches!(command.module.as_str(), "nodes" | "enhance")
                        && command.action == "activate" =>
                {
                    if pending.is_some() {
                        continue;
                    }
                    let (catalog, exe, folder) =
                        (files.profiles.clone(), files.exe.clone(), dir.clone());
                    let request = command.clone();
                    spawn_catalog(&mut pending, move || {
                        let draft = if request.module == "nodes" {
                            crate::features::nodes::publication(&request)
                        } else if request.module == "enhance" {
                            crate::features::enhance::runtime::publication(&request)
                        } else {
                            None
                        }
                        .ok_or(t().studio.stale)?;
                        let node_target = if request.module == "nodes" {
                            Some((
                                request.envelope.profile_id.clone().unwrap_or_default(),
                                draft.digest.clone(),
                            ))
                        } else {
                            None
                        };
                        let outcome = catalog.publish_draft(draft, &folder, &exe);
                        if let Some((profile_id, digest)) = node_target {
                            let recorded = match &outcome {
                                Ok(_) => Ok(()),
                                Err(error) => Err(error.to_string()),
                            };
                            crate::features::nodes::record_publication(
                                &profile_id,
                                &digest,
                                recorded,
                            );
                        }
                        Ok(outcome?)
                    });
                    view.library.automatic = false;
                    view.library.result = None;
                }
                Message::Feature(command)
                    if command.module == "migration"
                        && matches!(
                            command.action.as_str(),
                            "preview_native" | "undo_native" | "webdav_upload" | "webdav_restore"
                        ) =>
                {
                    match command.action.as_str() {
                        "preview_native" => {
                            let reply = crate::features::migration::native::handle_with_files(
                                command, &files,
                            );
                            crate::features::common::remember_reply(reply);
                            publish(&view, pending.is_some(), &updater);
                        }
                        "undo_native" => {
                            if pending.is_some() {
                                continue;
                            }
                            match crate::features::migration::native::undo_command(&files, &command)
                            {
                                Ok(restored) => {
                                    if persist(&path, &restored).is_err() {
                                        view.error = Some(t().service.save_failed.into());
                                        crate::features::migration::native::set_feedback(
                                            None,
                                            view.error.clone(),
                                        );
                                        publish(&view, false, &updater);
                                    } else {
                                        let active = core.is_some().then_some(session.mode);
                                        let prior_mode = view.mode;
                                        if active.is_some() {
                                            if let Err(e) = session.release(core.as_ref()) {
                                                view.error = Some(e.into());
                                                publish(&view, false, &updater);
                                            } else {
                                                drop(core.take());
                                            }
                                        }
                                        if active.is_none() || view.error.is_none() {
                                            files = restored;
                                            core = None;
                                            view = Status::idle(&files);
                                            if active.is_some() {
                                                match Core::start_with_mode(
                                                    &files,
                                                    &dir,
                                                    Some(prior_mode),
                                                ) {
                                                    Ok(c) => {
                                                        view = Status::running(&files, &c);
                                                        core = Some(c);
                                                    }
                                                    Err(e) => view.error = Some(e.into()),
                                                }
                                            }
                                            let _ =
                                                crate::features::migration::native::commit_undo();
                                            view.library.result =
                                                Some(Ok(t().service.subscription_saved.into()));
                                            publish(&view, false, &updater);
                                        }
                                    }
                                }
                                Err(code) => {
                                    let msg = crate::features::migration::locale::tr(&format!(
                                        "diag.{code}"
                                    ));
                                    crate::features::migration::native::set_feedback(
                                        None,
                                        Some(msg.clone()),
                                    );
                                    view.library.result = Some(Err(msg));
                                    publish(&view, false, &updater);
                                }
                            }
                        }
                        "webdav_upload" => {
                            let links = command
                                .payload
                                .get("include_links")
                                .and_then(serde_json::Value::as_bool)
                                .unwrap_or(false);
                            crate::features::migration::native::spawn_webdav_upload(
                                files.clone(),
                                links,
                                command
                                    .payload
                                    .get("mobile_revision")
                                    .and_then(serde_json::Value::as_u64),
                            );
                        }
                        "webdav_restore" => {
                            if pending.is_some() {
                                continue;
                            }
                            let name = command
                                .payload
                                .get("name")
                                .and_then(serde_json::Value::as_str)
                                .unwrap_or("")
                                .to_owned();
                            let tx_back = self_tx.clone();
                            std::thread::spawn(move || {
                                match crate::features::migration::native::download_webdav_bundle(
                                    &name,
                                ) {
                                    Ok(bundle) => {
                                        let _ =
                                            tx_back.send(Message::RestoreBundle(Box::new(bundle)));
                                    }
                                    Err(msg) => {
                                        crate::features::migration::native::set_feedback(
                                            None,
                                            Some(msg),
                                        );
                                    }
                                }
                            });
                        }
                        _ => {}
                    }
                    continue;
                }
                Message::Feature(command) => {
                    queue_feature(match local_check {
                        Some(reply) => crate::features::Work::Check(command, reply),
                        None => crate::features::Work::Command(command),
                    });
                    continue;
                }
                Message::Connections(token) => {
                    net::start_fetch(
                        token,
                        core.as_ref().map(|c| &c.controller),
                        &mut tasks.fetching,
                        tasks.epoch,
                        crate::connections::fetch,
                    );
                    continue;
                }
                Message::SubscriptionUserAgent(ua) => {
                    match files.profiles.set_default_user_agent(ua) {
                        Ok(()) => {
                            view.library.default_user_agent =
                                files.profiles.default_user_agent().map(str::to_owned);
                            save_state(&path, &files, &mut view);
                        }
                        Err(msg) => {
                            view.notice = Some(msg.into());
                            view.notice_success = Some(false);
                        }
                    }
                    publish(&view, pending.is_some(), &updater);
                }
                Message::Bypass(list) => {
                    if !net::bypass_is_valid(&list) {
                        view.network_error = Some(t().settings.network.bypass_invalid.into());
                    } else {
                        view.network_error = session
                            .set_bypass(core.as_ref(), list)
                            .err()
                            .map(String::from);
                        files.bypass = session.bypass.clone();
                        view.bypass = files.bypass.clone();
                        save_state(&path, &files, &mut view);
                    }
                    view.network = session.mode;
                    view.recovery = session.pending();
                    view.system_proxy = session.system_proxy(core.as_ref());
                    publish(&view, pending.is_some(), &updater);
                }
                Message::RefreshTraffic => {
                    let today = crate::traffic::today();
                    if traffic
                        .borrow()
                        .days
                        .last()
                        .is_none_or(|(day, _, _)| *day != today)
                    {
                        *traffic.borrow_mut() = std::sync::Arc::new(history.summary(today));
                        publish(&view, pending.is_some(), &updater);
                    }
                    continue;
                }
                Message::MobileDiagnosis(job) => {
                    job.start(&view, core.as_ref().map(|c| &c.controller));
                    continue;
                }
                Message::FlushDns => {
                    let flushed = core.as_ref().is_some_and(|c| {
                        net::flush_dns(
                            |path| c.controller.call("POST", path, None).is_ok(),
                            c.uses_fake_ip || net::needs_fake_ip(&files.dns),
                        )
                    });
                    view.notice_success = Some(flushed);
                    view.notice = Some(if flushed {
                        t().service.dns_flushed.into()
                    } else {
                        t().service.dns_flush_failed.into()
                    });
                    publish(&view, pending.is_some(), &updater);
                    view.notice = None;
                    view.notice_success = None;
                    continue;
                }
                Message::CloseConnections(id) => {
                    net::close_connections(
                        core.as_ref().map(|c| &c.controller),
                        id.as_deref(),
                        crate::connections::close,
                        &flows,
                    );
                    continue;
                }
                Message::DismissRemoval(ticket) => {
                    if pending.is_some()
                        || restoring.is_some()
                        || ticket == 0
                        || files
                            .profiles
                            .removed_card()
                            .is_none_or(|kept| kept.ticket != ticket)
                    {
                        continue;
                    }
                    // A failed write must leave both the undo window and all its
                    // files recoverable. Only discard the files after the commit.
                    let mut next = files.clone();
                    next.profiles.omit_removals();
                    view.save_failed = persist(&path, &next).is_err();
                    if !view.save_failed {
                        files.profiles.discard_removed(&dir);
                        view.library.removed = None;
                        view.library.removal_ticket = None;
                    }
                    publish(&view, false, &updater);
                    continue;
                }
                Message::QuickRepair => {
                    revive.cancel();
                    let plan = RepairPlan::new(
                        files.dns != Default::default() || files.prefs.secure_dns,
                        session.mode.system() || session.pending(),
                        core.is_some(),
                        !files.yaml.as_os_str().is_empty(),
                        files.exe.is_file(),
                    );
                    // Nothing is changed when there is nothing to repair.
                    if plan.blocked.is_none() {
                        files.dns = Default::default();
                        files.prefs.secure_dns = false;
                    }
                    let report = {
                        let mut live = LiveRepair {
                            session: &mut session,
                            core: &mut core,
                            tasks: &mut tasks,
                            files: &mut files,
                            dir: &dir,
                            path: &path,
                            view: &mut view,
                        };
                        repair::run(&plan, &mut live)
                    };
                    view.network = session.mode;
                    view.recovery = session.pending();
                    view.system_proxy = session.system_proxy(core.as_ref());
                    view.notice = Some(repair::notice(&report));
                    // Only a failed run keeps a visible record next to the button.
                    view.repair = (report.failed() || report.blocked.is_some()).then_some(report);
                    view.notice_success = Some(view.repair.is_none());
                    crate::features::network::sync_host_dns(&files.dns);
                    if let Some(error) = view.repair.as_ref().and_then(RepairReport::first_error) {
                        view.error = Some(error.to_owned());
                    }
                    publish(&view, pending.is_some(), &updater);
                    // Left set, every later traffic tick would toast the result again.
                    view.notice = None;
                    view.notice_success = None;
                    continue;
                }
                Message::Bandwidth(Some((name, auto))) => {
                    let outcome = if view.testing() || pending.is_some() || restoring.is_some() {
                        Err(t().service.speed_busy)
                    } else if let Some(c) = core.as_mut()
                        && view.phase == Phase::Running
                        && !view.recovery
                        && !session.pending()
                    {
                        // Re-read Concord after dequeue, before the first byte of the download.
                        crate::bandwidth::Job::start(
                            c,
                            &files,
                            name,
                            auto,
                            session.mode.tun(),
                            &view,
                            bandwidth_review,
                        )
                    } else {
                        Err(t().service.start_first)
                    };
                    match outcome {
                        Ok(job) => {
                            *view.bandwidth = job.initial_report();
                            view.bandwidth_auto = auto;
                            tasks.bandwidth = Some(job);
                        }
                        Err(e) => {
                            // Reject stale confirmations without clearing a valid previous chart.
                            view.notice = Some(e.into());
                            view.notice_success = Some(false);
                            publish(&view, pending.is_some(), &updater);
                            view.notice = None;
                            view.notice_success = None;
                            continue;
                        }
                    }
                }
                Message::Bandwidth(None) => {
                    if let Some(j) = &tasks.bandwidth {
                        j.cancel();
                        view.bandwidth.message = t().service.speed_cancelling.into();
                    }
                }
                Message::Network(next) => {
                    requested_network = Some(next);
                }
                Message::Proxy(req) => {
                    use crate::proxy::Request;
                    if matches!(req, Request::Providers) {
                        let result = core
                            .as_ref()
                            .ok_or_else(|| t().service.start_first.to_owned())
                            .and_then(|c| c.controller.providers());
                        groups(Ok(provider_snapshot(result, false)));
                        continue;
                    }
                    if let Request::UpdateProvider(kind, name) = &req {
                        let Some(c) = core.as_ref() else {
                            groups(Ok(provider_snapshot(
                                Err(t().service.start_first.into()),
                                true,
                            )));
                            continue;
                        };
                        if tasks.providers.is_some() {
                            groups(Ok(provider_snapshot(
                                Err(t().service.provider_busy.into()),
                                true,
                            )));
                            continue;
                        }
                        let controller = c.controller.clone();
                        let (kind, name) = (*kind, name.clone());
                        let (tx, rx) = mpsc::channel();
                        tasks.providers = Some((tasks.epoch, rx));
                        std::thread::spawn(move || {
                            let _ = tx.send(controller.refresh_provider(kind, &name));
                        });
                        continue;
                    }
                    if let Request::ToggleFavorite(node) = req {
                        if files.profiles.remember(Request::ToggleFavorite(node)) {
                            view.favorites = files
                                .profiles
                                .choices()
                                .map(|c| c.favorites.clone())
                                .unwrap_or_default();
                            save_state(&path, &files, &mut view);
                            publish(&view, pending.is_some(), &updater);
                        }
                        continue;
                    }
                    if matches!(req, Request::CancelDelay) {
                        if tasks.cancel_active_delay(&mut view) {
                            if let Some(c) = core.as_mut() {
                                groups(
                                    c.controller
                                        .apply(crate::proxy::Request::Refresh, &mut c.mode),
                                );
                            }
                            crate::delay_cache::finish_probe();
                            publish(&view, pending.is_some(), &updater);
                        }
                        continue;
                    }
                    if let Some(c) = core.as_mut() {
                        let single = matches!(req, Request::NodeDelay(_));
                        if let Request::Delay(group) | Request::NodeDelay(group) = req {
                            if view.testing() {
                                groups(Err(t().service.speed_busy.into()));
                                continue;
                            }
                            let controller = c.controller.clone();
                            let probe = files.prefs.probe();
                            let (tx, rx) = mpsc::channel();
                            let cancel =
                                std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
                            let snap = crate::session::groups()
                                .map(std::sync::Arc::unwrap_or_clone)
                                .or_else(|| {
                                    c.controller
                                        .apply(crate::proxy::Request::Refresh, &mut c.mode)
                                        .ok()
                                });
                            let mut members = Vec::new();
                            let mut probed = std::collections::HashMap::new();
                            if single {
                                view.delay_node = Some(group.clone());
                            } else {
                                view.delay_group = Some(group.clone());
                            }
                            // Publish probe flags before sending the cleared snapshot
                            // so `note_groups` skips cache hydration on this tick.
                            publish(&view, pending.is_some(), &updater);
                            if let Some(mut s) = snap {
                                if single {
                                    if let Some(node) = s.nodes.get_mut(&group) {
                                        node.delay = None;
                                        probed.insert(group.clone(), None);
                                    }
                                    groups(Ok(s));
                                } else if let Some(g) = s.groups.iter().find(|g| g.name == group) {
                                    for name in &g.members {
                                        if let Some(node) = s.nodes.get_mut(name) {
                                            node.delay = None;
                                            members.push(name.clone());
                                            probed.insert(name.clone(), None);
                                        }
                                    }
                                    groups(Ok(s));
                                }
                            }
                            tasks.delay = Some(DelayTask {
                                epoch: tasks.epoch,
                                rx,
                                cancel: cancel.clone(),
                                probed,
                            });
                            std::thread::spawn(move || {
                                if single {
                                    let result = controller.test_node(&group, probe);
                                    // Automatic timeouts are shown in the latency badge.
                                    // Only an explicit test should raise an additional toast.
                                    let _ = tx.send(DelayUpdate::Done(if exit_delay {
                                        Ok(())
                                    } else {
                                        result
                                    }));
                                    return;
                                }
                                if members.is_empty() {
                                    let _ = tx.send(DelayUpdate::Done(
                                        controller.test_delay(&group, probe),
                                    ));
                                    return;
                                }
                                measure_members(controller, probe, members, &tx, &cancel);
                                if !cancel.load(std::sync::atomic::Ordering::Relaxed) {
                                    let _ = tx.send(DelayUpdate::Done(Ok(())));
                                }
                            });
                        } else {
                            let reply = c
                                .controller
                                .apply_for_profile(
                                    req.clone(),
                                    &mut c.mode,
                                    files.profiles.choices(),
                                )
                                .map(|snap| merge_delay_snapshot(&tasks.delay, tasks.epoch, snap));
                            if reply.is_ok() && files.profiles.remember(req) {
                                save_state(&path, &files, &mut view);
                                view.mode = c.mode;
                                publish(&view, pending.is_some(), &updater);
                            }
                            groups(reply);
                        }
                    } else if matches!(req, Request::Refresh) {
                        groups(crate::proxy::preview(&files.yaml).map(|mut preview| {
                            if let Some(choices) = files.profiles.choices() {
                                choices.restore_preview(&mut preview);
                            }
                            merge_delay_snapshot(&tasks.delay, tasks.epoch, preview)
                        }));
                    } else {
                        groups(Err(t().service.start_first.into()))
                    }
                    continue;
                }
                #[cfg(test)]
                Message::CrashTestCore => core.as_mut().unwrap().crash_for_test(),
                Message::RetryLegacy { .. } => continue,
                Message::Quit => break,
                #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
                Message::Update(crate::updater::Action::Install) => {
                    if updater.install() {
                        break;
                    }
                    if before_shutdown != Mode::Local {
                        view.network_error = release_warning
                            .or_else(|| session.resume(core.as_ref(), before_shutdown).err())
                            .map(String::from);
                    }
                }
                Message::Update(action) => {
                    if matches!(action, crate::updater::Action::Foreground)
                        && !files.prefs.auto_update_check
                    {
                        continue;
                    }
                    updater.command(action);
                    if matches!(action, crate::updater::Action::Check) {
                        manual_update = matches!(updater.state, crate::updater::State::Checking);
                    }
                }
                Message::Geo(request) => {
                    if geo_task.is_some() {
                        continue;
                    }
                    if matches!(request, GeoRequest::Reset)
                        && geo.borrow_mut().result.take().is_some()
                    {
                        publish(&view, pending.is_some(), &updater);
                    }
                    match request {
                        GeoRequest::Update { site, mmdb } => {
                            let (tx, rx) = mpsc::channel();
                            let (exe, folder) = (files.exe.clone(), dir.clone());
                            let port = core.as_ref().and_then(|c| c.http_port);
                            std::thread::spawn(move || {
                                let _ =
                                    tx.send(crate::geo::update(&exe, &folder, &site, &mmdb, port));
                            });
                            geo_task = Some(rx);
                            let mut g = geo.borrow_mut();
                            g.busy = true;
                            g.scheduled = scheduled_geo;
                            g.result = None;
                        }
                        GeoRequest::Reset => {
                            let result = crate::geo::reset(&dir);
                            if result.is_ok() {
                                geo_retry_at = 0;
                            }
                            geo_restart = result.is_ok()
                                && geo_activation.installed(
                                    cfg!(target_os = "android"),
                                    false,
                                    core.as_ref().map(|_| view.core_generation),
                                );
                            *geo.borrow_mut() = GeoState {
                                scheduled: false,
                                meta: crate::geo::Meta::load(&dir),
                                busy: false,
                                result: Some(
                                    result
                                        .map(|()| t().geo.reset_ok.to_owned())
                                        .map_err(|e| e.to_owned()),
                                ),
                            };
                        }
                    }
                    publish(&view, pending.is_some(), &updater);
                    continue;
                }
                Message::Subscription(Operation::UndoRemove(ticket)) => {
                    match catalog::start_undo(&mut pending, &files.profiles, ticket) {
                        catalog::UndoStart::Busy => continue,
                        catalog::UndoStart::Empty => {
                            view.library.result =
                                Some(Err(t().subscription.nothing_to_undo.into()));
                            publish(&view, false, &updater);
                            continue;
                        }
                        catalog::UndoStart::Started => {
                            catalog_change.set(catalog::PendingChange::Undo);
                            view.library.automatic = false;
                            view.library.result = None;
                        }
                    }
                }
                Message::Pick(_) | Message::Subscription(_) => {
                    let op = match msg {
                        Message::Pick(p) => {
                            Operation::Import(crate::subscriptions::Source::Local(p))
                        }
                        Message::Subscription(op) => op,
                        _ => unreachable!(),
                    };
                    let cx = catalog::OperationCx {
                        pending: &mut pending,
                        update_cancel: &mut update_cancel,
                        smart_retry: &mut smart_retry,
                        now,
                        files: &files,
                        folder: &dir,
                        port: core.as_ref().and_then(|c| c.http_port),
                    };
                    let accepted = catalog::PendingChange::for_operation(&op);
                    match catalog::start_operation(cx, op) {
                        catalog::OperationStart::Busy => continue,
                        catalog::OperationStart::Started(batch) => {
                            catalog_change.set(accepted);
                            catalog_auto.set(automatic);
                            view.library.automatic = automatic;
                            view.library.result = None;
                            view.library.updates = batch.then(crate::subscriptions::Batch::default);
                            view.library.cancelling = false;
                        }
                    }
                }
                Message::CancelUpdates => {
                    if catalog::cancel_updates(&update_cancel) {
                        view.library.cancelling = true;
                        publish(&view, pending.is_some(), &updater);
                    }
                    continue;
                }
                Message::Backup { path, links } => {
                    view.library.automatic = false;
                    view.library.result = None;
                    publish(&view, true, &updater);
                    let (bundle, skipped) = crate::backup::Bundle::new(&files, links);
                    let count = bundle.profiles.len();
                    view.library.result = Some(
                        crate::backup::write(&path, &bundle)
                            .map_err(String::from)
                            .map(|_| match skipped {
                                0 => t().service.exported(count),
                                n => t().service.exported_partial(count, n),
                            }),
                    );
                }
                Message::Restore(path) => {
                    if pending.is_some() {
                        #[cfg(target_os = "android")]
                        crate::platform::android::discard_picked_document(&path);
                        continue;
                    }
                    view.library.automatic = false;
                    view.library.result = None;
                    publish(&view, true, &updater);
                    let result = crate::backup::read(&path);
                    #[cfg(target_os = "android")]
                    crate::platform::android::discard_picked_document(&path);
                    let bundle = match result {
                        Ok(bundle) => bundle,
                        Err(e) => {
                            view.library.result = Some(Err(e.into()));
                            publish(&view, false, &updater);
                            continue;
                        }
                    };
                    let (prefs, dns) = bundle.settings(files.prefs);
                    let bypass = bundle.bypass();
                    restoring = Some((prefs, dns, bypass, bundle.profiles.len()));
                    let (catalog, exe, folder) =
                        (files.profiles.clone(), files.exe.clone(), dir.clone());
                    spawn_catalog(&mut pending, move || {
                        catalog
                            .restore(bundle.profiles, &folder, &exe)
                            .map_err(Into::into)
                    });
                }
                Message::RestoreBundle(_)
                    if pending.is_some()
                        || (cfg!(target_os = "android") && view.mobile_port_locked()) =>
                {
                    let message = crate::features::migration::native::diag_text("target_busy");
                    view.library.result = Some(Err(message));
                    publish(&view, pending.is_some(), &updater);
                }
                Message::RestoreBundle(bundle) => {
                    view.library.automatic = false;
                    view.library.result = None;
                    publish(&view, true, &updater);
                    let (prefs, dns) = bundle.settings(files.prefs);
                    let bypass = bundle.bypass();
                    restoring = Some((prefs, dns, bypass, bundle.profiles.len()));
                    let (catalog, exe, folder) =
                        (files.profiles.clone(), files.exe.clone(), dir.clone());
                    spawn_catalog(&mut pending, move || {
                        Ok(catalog.restore(bundle.profiles, &folder, &exe)?)
                    });
                }
                Message::Prepared(Err(e)) => {
                    restoring = None;
                    if native_apply_pending {
                        native_apply_pending = false;
                        let _ = crate::features::migration::native::abort_native_apply();
                    }
                    // A refusal changes nothing on disk. An undo whose card cannot be read
                    // back keeps its strip, the card and its versions: closing the strip is
                    // the only thing that deletes them, and the user does that on purpose.
                    view.library.result = Some(Err(e.message.as_ref().to_owned()));
                    // The whole batch was refused, so there is nothing to itemize.
                    view.library.updates = None;
                    view.library.cancelling = false;
                    files.profiles.record_failure(e);
                    view.library.cards = files.profiles.cards();
                    view.library.default_user_agent =
                        files.profiles.default_user_agent().map(str::to_owned);
                }
                #[cfg(target_os = "android")]
                Message::Set(Change::SecureDns(_)) if files.dns.custom => {
                    // A custom editor save may have reached the queue first.
                    view.notice = Some(t().studio.stale.into());
                    view.notice_success = Some(false);
                }
                Message::Dns(ref settings) | Message::DnsMode(_, ref settings)
                    if net::dns_validation_error(settings).is_some() =>
                {
                    view.error = net::dns_validation_error(settings);
                }
                Message::Prepared(Ok(_))
                | Message::Set(_)
                | Message::Dns(_)
                | Message::DnsMode(_, _) => {
                    let network_setting = cfg!(target_os = "android")
                        && matches!(
                            &msg,
                            Message::Dns(_)
                                | Message::DnsMode(_, _)
                                | Message::Set(
                                    Change::Fallback(_)
                                        | Change::Ipv6(_)
                                        | Change::Sniffer(_)
                                        | Change::SecureDns(_)
                                        | Change::AutoRestart(_)
                                        | Change::Reset
                                )
                        );
                    let sets_startup = !mobile_reset
                        && matches!(&msg, Message::Set(Change::StartupProxy(_) | Change::Reset));
                    let mut next = files.clone();
                    let subscription = matches!(msg, Message::Prepared(_));
                    let background = view.library.automatic || catalog_auto.get();
                    let mut restored = None;
                    let mut batch = None;
                    let mut copy_warning = false;
                    match msg {
                        Message::Prepared(Ok(mut profiles)) => {
                            batch = profiles.take_batch();
                            copy_warning = profiles.take_copy_warning();
                            profiles.merge_choices(&files.profiles);
                            if let Some((prefs, dns, bypass, total)) = restoring.take() {
                                let added = profiles.cards().len() - files.profiles.cards().len();
                                if added == 0 && total > 0 {
                                    if native_apply_pending {
                                        native_apply_pending = false;
                                        let _ =
                                            crate::features::migration::native::abort_native_apply(
                                            );
                                    }
                                    profiles.cleanup(&files, &dir);
                                    view.library.result =
                                        Some(Err(t().service.restore_none.into()));
                                    publish(&view, false, &updater);
                                    continue;
                                }
                                next.prefs = prefs;
                                next.dns = dns;
                                if let Some(bypass) = bypass {
                                    next.bypass = bypass;
                                }
                                restored = Some((added, total - added));
                            }
                            next.yaml = profiles.current();
                            next.profiles = profiles;
                            if core.is_some() && next.yaml.as_os_str().is_empty() {
                                if session.mode.active() {
                                    if native_apply_pending {
                                        native_apply_pending = false;
                                        let _ =
                                            crate::features::migration::native::abort_native_apply(
                                            );
                                    }
                                    view.library.result = Some(Err(t().service.remove_last.into()));
                                    publish(&view, false, &updater);
                                    continue;
                                }
                                // System proxy and TUN are both off: stop the idle background
                                // core so removing the last profile succeeds directly.
                                tasks.retire();
                                drop(core.take());
                                let saved_network = view.network;
                                let saved_system_proxy = view.system_proxy.clone();
                                let saved_recovery = view.recovery;
                                view = Status::idle(&files);
                                view.network = saved_network;
                                view.system_proxy = saved_system_proxy;
                                view.recovery = saved_recovery;
                            }
                        }
                        #[cfg(unix)]
                        Message::Set(Change::Vault(_))
                            if crate::subscriptions::vault::is_locked(&files) =>
                        {
                            view.error = Some(t().service.unlock_first.into());
                            publish(&view, pending.is_some(), &updater);
                            continue;
                        }
                        #[cfg(target_os = "android")]
                        Message::Set(Change::MixedPort(_)) if view.mobile_port_locked() => {
                            view.error = Some(t().settings.network.port_locked.into());
                            publish(&view, pending.is_some(), &updater);
                            continue;
                        }
                        Message::Set(Change::Reset) => {
                            if mobile_reset {
                                next.prefs.reset_mobile_network();
                            } else {
                                next.prefs.apply(Change::Reset);
                            }
                            next.dns = Default::default();
                        }
                        // Renderer choice only persists + republishes: it never
                        // restarts the core or touches system proxy/TUN
                        // (`restart_reason` ignores it by construction).
                        Message::Set(Change::UiBackend(v)) => next.prefs.ui_backend = v,
                        Message::Set(change) => next.prefs.apply(change),
                        Message::Dns(settings) => {
                            next.dns = net::dns_change(settings);
                        }
                        Message::DnsMode(secure, settings) => {
                            next.prefs.secure_dns = secure;
                            next.dns = net::dns_change(settings);
                        }
                        _ => unreachable!(),
                    }
                    let old = files.profiles.clone();
                    let candidate = next.profiles.clone();
                    let mut saved = false;
                    let routing = routing_changed(&files, &next);
                    if let Some(action) = restart_reason(&files, &next, subscription)
                        && core.is_some()
                    {
                        if let Err(e) = verify_core(&next.exe) {
                            if subscription {
                                candidate.cleanup(&files, &dir);
                                view.library.result = Some(Err(e.into()));
                            } else {
                                view.error = Some(e.into());
                            }
                            if subscription && native_apply_pending {
                                native_apply_pending = false;
                                let _ = crate::features::migration::native::abort_native_apply();
                            }
                            publish(&view, pending.is_some(), &updater);
                            continue;
                        }
                        let active = session.mode;
                        #[cfg(target_os = "android")]
                        {
                            handoff = crate::network::android::Handoff::begin(&mut session);
                        }
                        if let Err(e) = session.release(core.as_ref()) {
                            if subscription {
                                candidate.cleanup(&files, &dir);
                                view.library.result = Some(Err(e.into()));
                            }
                            view.network_error = Some(e.into());
                            view.network = session.mode;
                            view.recovery = session.pending();
                            if subscription && native_apply_pending {
                                native_apply_pending = false;
                                let _ = crate::features::migration::native::abort_native_apply();
                            }
                            publish(&view, pending.is_some(), &updater);
                            continue;
                        }
                        resume = Some(active);
                        let previous_mode = view.mode;
                        view = Status::idle(&next);
                        view.phase = Phase::Starting;
                        publish(&view, subscription || pending.is_some(), &updater);
                        tasks.retire();
                        drop(core.take());
                        let result =
                            Core::start_with_mode(&next, &dir, routing.then_some(previous_mode))
                                .and_then(|c| {
                                    persist(&path, &next).map_err(|_| t().service.save_failed)?;
                                    Ok(c)
                                });
                        match result {
                            Ok(c) => {
                                saved = true;
                                files = next;
                                view = Status::running(&files, &c);
                                core = Some(c);
                            }
                            Err(e) => {
                                view = Status::idle(&files);
                                match verify_core(&files.exe).and_then(|_| {
                                    Core::start_with_mode(&files, &dir, Some(previous_mode))
                                }) {
                                    Ok(c) => {
                                        view = Status::running(&files, &c);
                                        core = Some(c);
                                        view.error = Some(t().service.change_reverted(action, e));
                                    }
                                    Err(reason) => {
                                        view.error = Some(t().service.change_stuck(action, reason))
                                    }
                                }
                            }
                        }
                    } else if persist(&path, &next).is_ok() {
                        saved = true;
                        files = next;
                        view.prefs = files.prefs;
                        view.dns = files.dns.clone();
                        view.save_failed = false;
                        if subscription {
                            if core.is_none() && tasks.cancel_active_delay(&mut view) {
                                crate::delay_cache::finish_probe();
                            }
                            let status = Status::idle(&files);
                            view.yaml = status.yaml;
                            view.library = status.library;
                            view.error = status.error;
                        }
                    } else {
                        view.save_failed = true;
                    }
                    if saved {
                        if !files.prefs.auto_restart || mobile_reset {
                            revive.cancel();
                        }
                        if network_setting {
                            view.notice = Some(t().shell.settings_saved.into());
                            view.notice_success = Some(true);
                        }
                        proxy_start_override |= sets_startup;
                        // The catalog that ended an undo is the one on disk now.
                        files.profiles.purge_removed(&dir);
                        crate::features::network::sync_host_dns(&files.dns);
                        if subscription {
                            observe_enhance_sources(&files.profiles, &mut enhance_sources);
                            if copy_warning {
                                view.notice = Some(t().service.enhance_outdated.into());
                                view.notice_success = Some(false);
                            }
                        }
                    }
                    if subscription && native_apply_pending {
                        native_apply_pending = false;
                        if saved {
                            let _ = crate::features::migration::native::commit_native_apply(&files);
                        } else {
                            let _ = crate::features::migration::native::abort_native_apply();
                        }
                    }
                    if saved && core.is_none() && session.mode.system() && !files.prefs.fail_closed
                    {
                        view.network_error = session.release(None).err().map(String::from);
                    }
                    if subscription {
                        if !crate::session::VISIBLE.load(std::sync::atomic::Ordering::Relaxed) {
                            crate::platform::trim_memory();
                        }
                        view.library.automatic = background;
                        view.library.result = Some(if saved {
                            old.cleanup(&files, &dir);
                            if let Some(batch) = &batch {
                                // A batch that refreshed nothing is a failure, not a save.
                                if batch.nothing_done() && !batch.failed.is_empty() {
                                    Err(batch.summary())
                                } else {
                                    Ok(batch.summary())
                                }
                            } else if let Some((added, skipped)) = restored {
                                Ok(match skipped {
                                    0 => t().service.restored(added),
                                    n => t().service.restored_partial(added, n),
                                })
                            } else {
                                use catalog::PendingChange;
                                let notice = match catalog_change.get() {
                                    PendingChange::Remove => t().service.subscription_removed,
                                    PendingChange::Undo => t().service.subscription_undone,
                                    _ if routing && resume.is_some() => {
                                        t().service.routing_restarted
                                    }
                                    _ if routing => t().service.routing_later,
                                    _ if old.current() == files.yaml
                                        && old.smart_checked()
                                            != files.profiles.smart_checked() =>
                                    {
                                        t().smart.checked
                                    }
                                    PendingChange::Refresh(_) => t().service.subscription_updated,
                                    PendingChange::Save => t().service.subscription_saved,
                                };
                                Ok(notice.into())
                            }
                        } else {
                            candidate.cleanup(&files, &dir);
                            Err(view
                                .error
                                .clone()
                                .unwrap_or_else(|| t().service.subscription_save_failed.into()))
                        });
                        view.library.updates = batch;
                    }
                }
                Message::Run(action) => match lifecycle::decide(
                    action,
                    &view,
                    &files,
                    core.is_some(),
                    pending.is_some()
                        && !(cfg!(target_os = "android")
                            && requested_network.is_some_and(|mode| mode.tun())
                            && crate::commands::cached_vpn_start(&view, catalog_auto.get())),
                ) {
                    lifecycle::Decision::Stop => {
                        // Quit and internal restarts must not overwrite the user's intent.
                        files.prefs.startup_running = false;
                        let issue = session.release(core.as_ref()).err().or(release_warning);
                        session.stopped();
                        tasks.retire();
                        core = None;
                        view = Status::idle(&files);
                        view.network_error = issue.map(String::from);
                        save_state(&path, &files, &mut view);
                    }
                    lifecycle::Decision::Skip => continue,
                    lifecycle::Decision::Pending => {
                        publish(&view, true, &updater);
                        continue;
                    }
                    lifecycle::Decision::Start => {
                        if files.yaml.as_os_str().is_empty() {
                            view.error = Some(t().service.no_profile.into());
                            publish(&view, pending.is_some(), &updater);
                            continue;
                        }
                        if !files.yaml.is_file() {
                            view.error = Some(t().service.profile_missing.into());
                            publish(&view, pending.is_some(), &updater);
                            continue;
                        }
                        let active = session.mode;
                        let protecting = lifecycle::protecting(&files, core.is_some(), active);
                        #[cfg(target_os = "android")]
                        if !protecting {
                            handoff = crate::network::android::Handoff::begin(&mut session);
                        }
                        if !protecting && let Err(e) = session.release(core.as_ref()) {
                            view.network_error = Some(e.into());
                            view.network = session.mode;
                            view.recovery = session.pending();
                            publish(&view, pending.is_some(), &updater);
                            continue;
                        }
                        let retry = view.restart_exhausted
                            && matches!(action, Action::Start)
                            && requested_network.is_none();
                        let startup_error = view.network_error.take();
                        resume = Some(active);
                        tasks.retire();
                        core = None;
                        view = Status::idle(&files);
                        view.phase = Phase::Starting;
                        publish(&view, pending.is_some(), &updater);
                        #[cfg(target_os = "macos")]
                        let manual_resume = !files.prefs.startup_running
                            && matches!(action, Action::Start)
                            && requested_network.is_none();
                        #[cfg(not(target_os = "macos"))]
                        let manual_resume = false;
                        // Linux keeps the capability-carrying core for sessions that want TUN, so
                        // an ordinary start never runs with extra network privileges.
                        #[cfg(any(target_os = "macos", target_os = "linux"))]
                        if files.prefs.tun_authorized
                            && (cfg!(target_os = "macos") || files.prefs.startup_tun)
                        {
                            files.tun_grant = Grant::installed();
                        }
                        let started = verify_core(&files.exe).and_then(|_| {
                            if protecting {
                                session.preparing_restart();
                            }
                            Core::start(&files, &dir)
                        });
                        // Missing privileges, a changed binary or a refused embedded
                        // session must never prevent local service from starting.
                        #[cfg(any(target_os = "macos", target_os = "linux"))]
                        let started = if started.is_err() && files.tun_grant.take().is_some() {
                            verify_core(&files.exe).and_then(|_| Core::start(&files, &dir))
                        } else {
                            started
                        };
                        match started {
                            Ok(c) => {
                                view = Status::running(&files, &c);
                                if !files.prefs.startup_running {
                                    files.prefs.startup_running = true;
                                    // Manual Start after Stop leaves the system proxy off. macOS retains TUN intent.
                                    files.prefs.startup_proxy = active.system();
                                    #[cfg(not(target_os = "macos"))]
                                    {
                                        files.prefs.startup_tun = active.tun();
                                    }
                                    save_state(&path, &files, &mut view);
                                }
                                match lifecycle::restore_after_start(
                                    action,
                                    protecting,
                                    retry,
                                    manual_resume,
                                    cfg!(target_os = "android") && (revived || retry),
                                ) {
                                    lifecycle::Restore::Protecting => {
                                        // The proxy stayed claimed while the dead core lost its TUN device.
                                        view.network_error = startup_error;
                                        resume = Some(active.with_tun(files.prefs.startup_tun));
                                    }
                                    lifecycle::Restore::Startup => {
                                        view.network_error = startup_error;
                                        let proxy = crate::network::supported()
                                            && files.prefs.startup_proxy;
                                        let tun = crate::network::tun_supported()
                                            && files.prefs.startup_tun;
                                        if (proxy || tun)
                                            && !session.pending()
                                            && view.network_error.is_none()
                                        {
                                            view.network_error = session
                                                .startup(
                                                    &c,
                                                    Mode::Local.with_system(proxy).with_tun(tun),
                                                )
                                                .err()
                                                .map(String::from);
                                        }
                                    }
                                    lifecycle::Restore::None => {
                                        // A failed pre-start cleanup is a warning, not a start failure.
                                        view.network_error = startup_error;
                                    }
                                }
                                if protecting
                                    && let Err(e) = session.reconcile_protected(c.http_port)
                                {
                                    view.network_error = Some(e.into());
                                    resume = None;
                                }
                                core = Some(c)
                            }
                            Err(e) => {
                                if protecting {
                                    view.network_error = session
                                        .reserve_failed_port()
                                        .err()
                                        .map(String::from)
                                        .or(startup_error);
                                }
                                view.phase = Phase::Idle;
                                view.error = Some(e.into())
                            }
                        }
                    }
                },
            }
            if let Some(next) = requested_network
                && net::applies_now(next, core.is_some())
            {
                // Disconnecting leaves the local core running. Flush before the VPN
                // loses foreground priority, even during the first minute of use.
                if session.mode.active() && next == Mode::Local {
                    history.save(true);
                }
                #[cfg(any(target_os = "macos", target_os = "linux"))]
                let tun_changed = next.tun() != session.mode.tun();
                #[cfg(any(target_os = "macos", target_os = "linux"))]
                let change = {
                    #[cfg(target_os = "macos")]
                    let enable_system = next.system() && !session.mode.system();
                    #[cfg(target_os = "macos")]
                    if enable_system
                        && !proxy_granted
                        && !crate::network::macos::helper_installed()
                        && crate::network::macos::can_install_helper()
                    {
                        if session.pending() {
                            view.network_error = Some(t().service.backup_pending.into());
                            publish(&view, pending.is_some(), &updater);
                            continue;
                        }
                        if core.as_ref().and_then(|c| c.http_port).is_none() {
                            view.network_error = Some(t().service.need_port.into());
                            publish(&view, pending.is_some(), &updater);
                            continue;
                        }
                        if let Err(e) = crate::network::macos::preflight_enable(
                            core.as_ref().and_then(|c| c.http_port).unwrap_or(1),
                            &session.bypass,
                        ) {
                            view.network_error = Some(e.into());
                            publish(&view, pending.is_some(), &updater);
                            continue;
                        }
                        if !view.proxy_authorizing {
                            let (send, receive) = mpsc::channel();
                            std::thread::spawn(move || {
                                let _ = send.send(crate::network::macos::request_helper());
                            });
                            proxy_authorization = Some(receive);
                            view.proxy_authorizing = true;
                            view.network_error = None;
                        }
                        publish(&view, pending.is_some(), &updater);
                        continue;
                    }
                    let restart = core
                        .as_ref()
                        .is_some_and(|c| next.tun() && !c.privileged_session());
                    if restart && approved.is_none() {
                        if !view.tun_authorizing && !session.pending() {
                            let (send, receive) = mpsc::channel();
                            let exe = files.exe.clone();
                            std::thread::spawn(move || {
                                let _ = send.send(Grant::request(&exe));
                            });
                            authorization = Some(receive);
                            view.tun_authorizing = true;
                            view.network_error = None;
                        }
                        if session.pending() {
                            view.network_error = Some(t().service.restore_first.into());
                        }
                        publish(&view, pending.is_some(), &updater);
                        continue;
                    }
                    if restart {
                        tasks.retire();
                        view.phase = Phase::Starting;
                        publish(&view, pending.is_some(), &updater);
                    }
                    let result = switch_tun_network(
                        &mut session,
                        &mut core,
                        &mut files,
                        &dir,
                        next,
                        approved,
                    );
                    if restart {
                        view = core
                            .as_ref()
                            .map_or_else(|| Status::idle(&files), |c| Status::running(&files, c));
                    }
                    result
                };
                #[cfg(not(any(target_os = "macos", target_os = "linux")))]
                let change = session.set(core.as_ref(), next);
                let previous_error = view.network_error.take();
                view.network_error = change.err().map(String::from);
                // A deliberate retry can fail identically, with no status transition.
                if view.network_error == previous_error && view.network_error.is_some() {
                    view.notice.clone_from(&view.network_error);
                }
                if view.network_error.is_none() {
                    if core.is_some() {
                        files.prefs.startup_running = true;
                    }
                    #[cfg(any(target_os = "macos", target_os = "linux"))]
                    remember_tun_network(&mut files.prefs, session.mode, tun_changed);
                    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
                    {
                        files.prefs.startup_proxy = session.mode.system();
                        files.prefs.startup_tun = session.mode.tun();
                    }
                    save_state(&path, &files, &mut view);
                }
            } else if let Some(active) = resume
                && active != Mode::Local
                && core.is_some()
            {
                view.network_error = session
                    .resume(core.as_ref(), active)
                    .err()
                    .map(String::from);
            }
            #[cfg(target_os = "android")]
            if let Some(mut guard) = handoff {
                guard.accepted = session.mode.tun();
            }
            view.network = session.mode;
            view.recovery = session.pending();
            view.system_proxy = session.system_proxy(core.as_ref());
            proxy_checked = std::time::Instant::now();
            if view.notice_success == Some(true) && view.network_error.is_some() {
                view.notice = view.network_error.clone();
                view.notice_success = Some(false);
            }
            publish(&view, pending.is_some(), &updater);
            view.notice = None;
            view.notice_success = None;
        }
        drop(log_follow);
        let _ = session.release(core.as_ref());
        drop(core);
        drop(updater);
        finished();
    });
    tx
}

#[cfg(test)]
mod concurrency_tests;
#[cfg(test)]
mod tests;
