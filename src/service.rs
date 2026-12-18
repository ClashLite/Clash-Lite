use crate::core::{Core, Files, Rate};
use crate::i18n::t;
use crate::network::{Mode, Session};
#[cfg(any(target_os = "macos", target_os = "linux"))]
use crate::platform::TunGrant as Grant;
use crate::preferences::{Change, Preferences};
use crate::subscriptions::{Card, Catalog, Operation};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::mpsc::{self, RecvTimeoutError, Sender},
    time::Duration,
};
#[cfg(target_os = "macos")]
const SYSTEM_PROXY_REFRESH: Option<Duration> = Some(Duration::from_secs(2));
#[cfg(not(target_os = "macos"))]
const SYSTEM_PROXY_REFRESH: Option<Duration> = None;
#[derive(Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Library {
    pub cards: Vec<Card>,
    pub busy: bool,
    #[serde(default)]
    pub automatic: bool,
    pub result: Option<Result<String, String>>,
}
/// Serialized in lowercase, as the earlier string values were.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    /// No status has arrived from the service yet.
    #[default]
    Connecting,
    Idle,
    Starting,
    Running,
}
#[derive(Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Status {
    #[serde(default)]
    pub started_at: u64,
    #[serde(default)]
    pub bandwidth: Box<crate::bandwidth::Report>,
    #[serde(skip)]
    pub bandwidth_auto: bool,
    #[serde(skip)]
    pub delay_group: Option<String>,
    #[serde(skip)]
    pub delay_node: Option<String>,
    #[serde(default)]
    pub update: Box<crate::updater::State>,
    #[serde(default)]
    pub update_prompt: bool,
    #[serde(default)]
    pub update_confirm: bool,
    #[serde(default)]
    pub network: Mode,
    #[serde(skip)]
    pub tun_authorizing: bool,
    #[serde(skip)]
    pub proxy_authorizing: bool,
    #[serde(default)]
    pub system_proxy: Option<crate::network::SystemProxy>,
    #[serde(default)]
    pub recovery: bool,
    #[serde(default)]
    pub network_error: Option<String>,
    #[serde(default)]
    pub library: Box<Library>,
    #[serde(default)]
    pub dns: crate::dns::Settings,
    #[serde(default)]
    pub notice: Option<String>,
    pub prefs: Preferences,
    pub save_failed: bool,
    pub available: bool,
    pub yaml: String,
    pub phase: Phase,
    pub error: Option<String>,
    pub version: String,
    pub mode: crate::proxy::ProxyMode,
    pub endpoint: String,
    #[serde(default)]
    pub http_port: Option<u16>,
    pub rate: Option<Rate>,
    #[serde(skip)]
    pub samples: std::collections::VecDeque<(u64, u64)>,
}
impl Status {
    pub fn testing(&self) -> bool {
        self.bandwidth.running || self.delay_group.is_some() || self.delay_node.is_some()
    }
    fn running(files: &Files, c: &Core) -> Self {
        Self {
            started_at: crate::subscriptions::now(),
            phase: Phase::Running,
            version: c.version.clone(),
            mode: c.mode,
            endpoint: c.endpoint.clone(),
            http_port: c.http_port,
            ..Self::idle(files)
        }
    }
    fn idle(files: &Files) -> Self {
        fn name(p: &Path) -> String {
            p.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        }
        let cards = files.profiles.cards();
        Self {
            prefs: files.prefs,
            dns: files.dns.clone(),
            available: files.exe.is_file(),
            version: env!("CONCORD_VERSION").into(),
            error: (!files.exe.is_file()).then(|| t().service.core_missing.into()),
            yaml: cards
                .iter()
                .find(|p| p.active)
                .map_or_else(|| name(&files.yaml), |p| p.name.clone()),
            library: Box::new(Library {
                cards,
                ..Default::default()
            }),
            phase: Phase::Idle,
            ..Default::default()
        }
    }
}
#[derive(Serialize, Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    #[serde(skip)]
    Startup,
    Start,
    Stop,
    Restart,
}
#[derive(Serialize, Deserialize)]
pub enum Message {
    Bandwidth(Option<(String, bool)>),
    Update(crate::updater::Action),
    Network(Mode),
    ReadRules,
    #[serde(skip)]
    ReadLink(u64, async_channel::Sender<Option<String>>),
    Connections(u64),
    CloseConnections(Option<String>),
    Subscription(Operation),

    #[serde(skip)]
    Prepared(Result<Catalog, &'static str>),
    Proxy(crate::proxy::Request),
    Run(Action),
    Pick(PathBuf),
    Set(Change),
    Dns(crate::dns::Settings),
    FlushDns,
    Backup {
        path: PathBuf,
        links: bool,
    },
    Restore(PathBuf),
    Quit,
}
pub(crate) fn verify_core(path: &Path) -> Result<(), &'static str> {
    if crate::core::digest(path).map_err(|_| t().service.core_unreadable)? != env!("CONCORD_SHA256")
    {
        return Err(t().service.core_mismatch);
    }
    Ok(())
}
fn routing_changed(old: &Files, next: &Files) -> bool {
    old.profiles.routes() != next.profiles.routes() && old.yaml == next.yaml
}

/// Names the change when it needs a running core to restart, for error messages.
fn restart_reason(old: &Files, next: &Files, subscription: bool) -> Option<&'static str> {
    let dns = old.prefs.secure_dns != next.prefs.secure_dns
        || old.dns.effective() != next.dns.effective();
    let lan = old.prefs.allow_lan != next.prefs.allow_lan;
    let port = old.prefs.mixed_port != next.prefs.mixed_port;
    let yaml = old.yaml != next.yaml;
    let routing = routing_changed(old, next);
    if !(routing || yaml || dns || lan || port) {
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
    } else {
        t().service.restart.port
    })
}

fn spawn_catalog(
    pending: &mut Option<mpsc::Receiver<Result<Catalog, &'static str>>>,
    job: impl FnOnce() -> Result<Catalog, &'static str> + Send + 'static,
) {
    let (send, receive) = mpsc::channel();
    *pending = Some(receive);
    std::thread::spawn(move || {
        let _ = send.send(job());
    });
}

fn save_state(path: &Path, files: &Files, view: &mut Status) {
    view.prefs = files.prefs;
    view.save_failed = persist(path, files).is_err();
}

fn persist(path: &Path, files: &Files) -> std::io::Result<()> {
    let dir = path.parent().unwrap();
    std::fs::create_dir_all(dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    #[cfg(unix)]
    let protected;
    #[cfg(unix)]
    let files = if let Some(id) = files.prefs.vault {
        protected =
            crate::subscriptions::vault::sealed(files, id).map_err(std::io::Error::other)?;
        &protected
    } else {
        files
    };
    serde_json::to_writer(&mut tmp, files)?;
    tmp.as_file().sync_all()?;
    tmp.persist(path)?;
    Ok(())
}

// A file that cannot be read or parsed is moved aside, never overwritten by defaults.
fn load_files(path: &Path) -> (Files, Option<String>) {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (Files::default(), None),
        Err(_) => return (Files::default(), Some(quarantine(path))),
    };
    match serde_json::from_slice(&bytes) {
        Ok(files) => (files, None),
        Err(_) => (Files::default(), Some(quarantine(path))),
    }
}

fn quarantine(path: &Path) -> String {
    let aside = path.with_file_name(format!("files.broken-{}.json", crate::subscriptions::now()));
    match std::fs::rename(path, &aside) {
        Ok(()) => t()
            .service
            .settings_moved(aside.file_name().unwrap_or_default().to_string_lossy()),
        Err(_) => t().service.settings_stuck.into(),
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

/// Background work bound to one core instance. Replacing or stopping the core
/// retires all of it, and late results from an older epoch are dropped.
#[derive(Default)]
struct CoreTasks {
    epoch: u64,
    fetching: Option<(u64, mpsc::Receiver<crate::connections::Response>)>,
    delay: Option<(u64, mpsc::Receiver<Result<(), String>>)>,
    providers: Option<(u64, mpsc::Receiver<crate::proxy::Reply>)>,
    bandwidth: Option<crate::bandwidth::Job>,
}
impl CoreTasks {
    fn retire(&mut self) {
        *self = Self {
            epoch: self.epoch.wrapping_add(1),
            ..Self::default()
        };
    }
}

/// Takes a finished background result. Work started against an earlier core is
/// dropped, and `Some(None)` means the worker exited without replying.
fn take_current<T>(
    slot: &mut Option<(u64, mpsc::Receiver<T>)>,
    current_epoch: u64,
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

fn take_completed_delay(
    slot: &mut Option<(u64, mpsc::Receiver<Result<(), String>>)>,
    current_epoch: u64,
) -> Option<Result<(), String>> {
    take_current(slot, current_epoch)
        .map(|r| r.unwrap_or_else(|| Err(t().service.delay_interrupted.into())))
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
    let saved = std::fs::read(dir.join("files.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<Files>(&b).ok())
        .map(|f| f.prefs.language)
        .unwrap_or_default();
    crate::i18n::apply(saved, crate::i18n::environment().iter().map(String::as_str));
    serve(dir, exe, publish, groups, flows, logs, finished)
}
pub(crate) fn serve(
    dir: PathBuf,
    exe: PathBuf,
    publish: impl Fn(Status) + Send + 'static,
    groups: impl Fn(crate::proxy::Reply) + Send + 'static,
    flows: impl Fn(crate::connections::Response) + Send + 'static,
    logs: impl Fn(Vec<crate::logs::Entry>) + Send + Sync + 'static,
    finished: impl FnOnce() + Send + 'static,
) -> Sender<Message> {
    let (tx, rx) = mpsc::channel();
    let logs: std::sync::Arc<dyn Fn(Vec<crate::logs::Entry>) + Send + Sync> =
        std::sync::Arc::new(logs);
    std::thread::spawn(move || {
        let mut session = Session::new(&dir);
        let recovery_error = session.recover_startup().err().map(String::from);
        let path = dir.join("files.json");
        let (mut files, load_error) = load_files(&path);
        #[cfg(unix)]
        let locked = crate::subscriptions::vault::unlock(&mut files).is_err();
        files.exe = exe;
        files.profiles.migrate(&files.yaml);
        let mut view = Status::idle(&files);
        if view.error.is_none() {
            view.error = load_error;
        }
        #[cfg(unix)]
        if locked {
            view.error = Some(t().service.links_locked.into());
        }
        view.network_error = recovery_error;
        view.recovery = session.pending();
        view.system_proxy = session.system_proxy(None);
        #[cfg(windows)]
        let mut proxy_watch = crate::network::ProxyWatch::default();
        let mut proxy_checked = std::time::Instant::now();
        let mut pending: Option<mpsc::Receiver<Result<Catalog, &'static str>>> = None;
        // Settings and expected profile count from a restore waiting on `pending`.
        let mut restoring: Option<(Preferences, crate::dns::Settings, usize)> = None;
        let mut updater = crate::updater::Manager::new(&dir, files.prefs.auto_update_check);
        let publish = |s: &Status, busy: bool, updater: &crate::updater::Manager| {
            let mut status = s.clone();
            status.library.busy = busy;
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
        let mut notice_at: Option<std::time::Instant> = None;
        let mut log_follow: Option<crate::logs::Follow> = None;
        let mut log_retry = std::time::Instant::now();
        loop {
            let level = files.prefs.core_log;
            let desired = core.as_ref().filter(|_| level != crate::logs::Level::Off);
            let restart = match (desired, &log_follow) {
                (None, None) => false,
                (Some(c), Some(f)) if f.secret == c.controller.secret && f.level == level => {
                    // A stream the core closed is retried, but not in a tight loop.
                    !f.alive() && log_retry.elapsed() >= Duration::from_secs(5)
                }
                _ => true,
            };
            if restart {
                log_retry = std::time::Instant::now();
                log_follow =
                    desired.and_then(|c| crate::logs::follow(&c.controller, level, logs.clone()));
            }
            #[cfg(windows)]
            if proxy_watch.due(session.mode.system() && core.is_some())
                && let Some(port) = core.as_ref().and_then(|c| c.http_port)
                && session.check_windows_proxy(port) == Ok(true)
            {
                view.network = session.mode;
                view.recovery = session.pending();
                view.network_error = Some(t().service.windows_proxy_changed.into());
                publish(&view, pending.is_some(), &updater);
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
            if let (Some(j), Some(c)) = (&tasks.bandwidth, core.as_mut())
                && j.tick(&mut view.bandwidth, c, &groups)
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
            let switched = updater
                .set_beta(files.prefs.update_channel == crate::preferences::UpdateChannel::Beta);
            if notice_at.is_some_and(|at| at.elapsed() >= Duration::from_secs(5)) {
                notice_at = None;
                view.notice = None;
                publish(&view, pending.is_some(), &updater);
            }
            if switched || updater.tick(files.prefs.auto_update_check) {
                publish(&view, pending.is_some(), &updater);
            }
            if let Some((epoch, rx)) = &tasks.fetching {
                if *epoch != tasks.epoch {
                    tasks.fetching = None;
                } else {
                    match rx.try_recv() {
                        Ok(response) => {
                            tasks.fetching = None;
                            flows(response);
                        }
                        Err(mpsc::TryRecvError::Disconnected) => tasks.fetching = None,
                        Err(mpsc::TryRecvError::Empty) => {}
                    }
                }
            }
            if let Some(Some(reply)) = take_current(&mut tasks.providers, tasks.epoch) {
                groups(reply);
            }
            if let Some(result) = take_completed_delay(&mut tasks.delay, tasks.epoch) {
                view.delay_group = None;
                view.delay_node = None;
                // Only the service thread may publish a proxy snapshot. A selector
                // or mode may have changed while the worker was measuring.
                if let Some(c) = core.as_mut() {
                    groups(result.and_then(|()| {
                        c.controller
                            .apply(crate::proxy::Request::Refresh, &mut c.mode)
                    }));
                }
                publish(&view, pending.is_some(), &updater);
            }
            let completed = pending.as_ref().and_then(|r| match r.try_recv() {
                Ok(value) => Some(value),
                Err(mpsc::TryRecvError::Disconnected) => Some(Err(t().service.task_interrupted)),
                _ => None,
            });
            let mut automatic = false;
            let scheduled = if pending.is_none()
                && tasks.bandwidth.is_none()
                && check_at.elapsed() >= Duration::from_secs(1)
            {
                check_at = std::time::Instant::now();
                files.profiles.claim_due(crate::subscriptions::now())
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
            let msg = if let Some(value) = completed {
                pending = None;
                Message::Prepared(value)
            } else if let Some(id) = scheduled {
                automatic = true;
                Message::Subscription(Operation::Update(id))
            } else if granted {
                Message::Network(session.mode.with_tun(true))
            } else if proxy_granted {
                Message::Network(session.mode.with_system(true))
            } else if let Some(c) = core.as_mut() {
                // The core emits one sample per second. Commands wake the receiver immediately.
                let busy = pending.is_some()
                    || tasks.fetching.is_some()
                    || tasks.providers.is_some()
                    || tasks.delay.is_some()
                    || tasks.bandwidth.is_some()
                    || crate::session::VISIBLE.load(std::sync::atomic::Ordering::Relaxed);
                let interval = Duration::from_millis(if busy { 200 } else { 650 });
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
                        if !files.prefs.fail_closed && session.guard_failed() {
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
                                if view.samples.len() == 61 {
                                    view.samples.pop_front();
                                }
                                view.samples.push_back((rate.down, rate.up));
                                view.rate = Some(rate);
                                publish(&view, pending.is_some(), &updater)
                            }
                            Ok(None) => {}
                            Err(e) => {
                                tasks.retire();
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
                                view.error = Some(e.into());
                                view.network_error = issue.map(String::from);
                                view.recovery = session.pending();
                                publish(&view, pending.is_some(), &updater)
                            }
                        }
                        continue;
                    }
                }
            } else if let Some(wait) = pending
                .as_ref()
                .map(|_| Duration::from_millis(100))
                .or_else(|| updater.wait())
                .into_iter()
                .chain(files.profiles.refresh_wait(crate::subscriptions::now()))
                .chain(refresh.map(|interval| interval.saturating_sub(proxy_checked.elapsed())))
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
            // Keep the listener alive if the OS still points at this instance.
            #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
            let before_shutdown = session.mode;
            let mut release_warning = None;
            let shutting_down = match &msg {
                Message::Quit | Message::Run(Action::Stop) => true,
                #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
                Message::Update(crate::updater::Action::Install) => true,
                _ => false,
            };
            if shutting_down {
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
            // A manual takeover request may also start the local service. Never
            // retain it across a failed start or a later subscription import.
            let mut requested_network = None;
            let msg = match msg {
                Message::Network(next) if core.is_none() && next != Mode::Local => {
                    if session.pending() {
                        view.network_error = Some(t().service.recovery_pending.into());
                        publish(&view, pending.is_some(), &updater);
                        continue;
                    }
                    requested_network = Some(next);
                    Message::Run(Action::Start)
                }
                other => other,
            };
            match msg {
                Message::Connections(token) => {
                    if let Some(c) = &core
                        && tasks.fetching.is_none()
                    {
                        let api = c.controller.clone();
                        let (tx, rx) = mpsc::channel();
                        tasks.fetching = Some((tasks.epoch, rx));
                        std::thread::spawn(move || {
                            let _ = tx.send((token, crate::connections::fetch(&api)));
                        });
                    }
                    continue;
                }
                Message::FlushDns => {
                    let Some(c) = &core else {
                        continue;
                    };
                    let flushed = c.controller.call("POST", "/cache/dns/flush", None).is_ok()
                        && (!files.dns.effective().is_some_and(|d| d.fake_ip)
                            || c.controller
                                .call("POST", "/cache/fakeip/flush", None)
                                .is_ok());
                    notice_at = Some(std::time::Instant::now());
                    view.notice = Some(if flushed {
                        t().service.dns_flushed.into()
                    } else {
                        t().service.dns_flush_failed.into()
                    });
                    publish(&view, pending.is_some(), &updater);
                    continue;
                }
                Message::CloseConnections(id) => {
                    if let Some(c) = &core
                        && let Err(e) = crate::connections::close(&c.controller, id.as_deref())
                    {
                        flows((0, Err(e)));
                    }
                    continue;
                }
                Message::ReadLink(id, tx) => {
                    let _ = tx.try_send(files.profiles.link(id));
                    continue;
                }
                Message::ReadRules => {
                    groups(crate::proxy::read_profile(&files.yaml, true));
                    continue;
                }
                Message::Bandwidth(Some((name, auto))) => {
                    if view.testing() {
                        continue;
                    }
                    if let Some(c) = core.as_mut() {
                        *view.bandwidth = Default::default();
                        match crate::bandwidth::Job::start(
                            c,
                            &files,
                            name,
                            auto,
                            session.mode.tun(),
                        ) {
                            Ok(j) => {
                                tasks.bandwidth = Some(j);
                                view.bandwidth.running = true;
                                view.bandwidth_auto = auto;
                                view.bandwidth.message = t().service.speed_preparing.into();
                            }
                            Err(e) => view.bandwidth.message = e.into(),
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
                    if let (Some(c), Request::UpdateProvider(kind, name)) = (core.as_ref(), &req) {
                        if tasks.providers.is_some() {
                            groups(Err(t().service.provider_busy.into()));
                            continue;
                        }
                        let controller = c.controller.clone();
                        let (kind, name) = (*kind, name.clone());
                        let (tx, rx) = mpsc::channel();
                        tasks.providers = Some((tasks.epoch, rx));
                        std::thread::spawn(move || {
                            let _ = tx.send(controller.update_provider(kind, &name));
                        });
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
                            tasks.delay = Some((tasks.epoch, rx));
                            if single {
                                view.delay_node = Some(group.clone());
                            } else {
                                view.delay_group = Some(group.clone());
                            }
                            publish(&view, pending.is_some(), &updater);
                            std::thread::spawn(move || {
                                let _ = tx.send(if single {
                                    controller.test_node(&group, probe)
                                } else {
                                    controller.test_delay(&group, probe)
                                });
                            });
                        } else {
                            let reply = c.controller.apply(req.clone(), &mut c.mode);
                            if reply.is_ok() && files.profiles.remember(req) {
                                save_state(&path, &files, &mut view);
                                view.mode = c.mode;
                                publish(&view, pending.is_some(), &updater);
                            }
                            groups(reply);
                        }
                    } else if matches!(req, Request::Refresh) {
                        groups(crate::proxy::preview(&files.yaml));
                    } else {
                        groups(Err(t().service.start_first.into()))
                    }
                    continue;
                }
                Message::Quit => break,
                #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
                Message::Update(crate::updater::Action::Install) => {
                    if updater.install() {
                        break;
                    }
                    if before_shutdown.system() {
                        view.network_error = release_warning
                            .or_else(|| session.resume(core.as_ref(), before_shutdown).err())
                            .map(String::from);
                    }
                }
                Message::Update(action) => updater.command(action),
                Message::Pick(_) | Message::Subscription(_) => {
                    if pending.is_some() {
                        continue;
                    }
                    let op = match msg {
                        Message::Pick(p) => {
                            Operation::Import(crate::subscriptions::Source::Local(p))
                        }
                        Message::Subscription(op) => op,
                        _ => unreachable!(),
                    };
                    let (catalog, exe, folder) =
                        (files.profiles.clone(), files.exe.clone(), dir.clone());
                    spawn_catalog(&mut pending, move || catalog.apply(op, &folder, &exe));
                    view.library.automatic = automatic;
                    view.library.result = None;
                }
                Message::Backup { path, links } => {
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
                        continue;
                    }
                    let bundle = match crate::backup::read(&path) {
                        Ok(bundle) => bundle,
                        Err(e) => {
                            view.library.result = Some(Err(e.into()));
                            publish(&view, false, &updater);
                            continue;
                        }
                    };
                    let (prefs, dns) = bundle.settings(files.prefs);
                    restoring = Some((prefs, dns, bundle.profiles.len()));
                    let (catalog, exe, folder) =
                        (files.profiles.clone(), files.exe.clone(), dir.clone());
                    spawn_catalog(&mut pending, move || {
                        catalog.restore(bundle.profiles, &folder, &exe)
                    });
                    view.library.automatic = false;
                    view.library.result = None;
                }
                Message::Prepared(Err(e)) => {
                    restoring = None;
                    view.library.result = Some(Err(e.into()))
                }
                Message::Dns(ref settings) if settings.validate().is_err() => {
                    view.error = settings.validate().err().map(String::from);
                }
                Message::Prepared(Ok(_)) | Message::Set(_) | Message::Dns(_) => {
                    let mut next = files.clone();
                    let subscription = matches!(msg, Message::Prepared(_));
                    let mut restored = None;
                    match msg {
                        Message::Prepared(Ok(mut profiles)) => {
                            profiles.merge_choices(&files.profiles);
                            if let Some((prefs, dns, total)) = restoring.take() {
                                let added = profiles.cards().len() - files.profiles.cards().len();
                                if added == 0 && total > 0 {
                                    profiles.cleanup(&files, &dir);
                                    view.library.result =
                                        Some(Err(t().service.restore_none.into()));
                                    publish(&view, false, &updater);
                                    continue;
                                }
                                next.prefs = prefs;
                                next.dns = dns;
                                restored = Some((added, total - added));
                            }
                            next.yaml = profiles.current();
                            next.profiles = profiles;
                            if core.is_some() && next.yaml.as_os_str().is_empty() {
                                view.library.result = Some(Err(t().service.remove_last.into()));
                                publish(&view, false, &updater);
                                continue;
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
                        Message::Set(change) => next.prefs.apply(change),
                        Message::Dns(settings) => next.dns = settings,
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
                            publish(&view, pending.is_some(), &updater);
                            continue;
                        }
                        let active = session.mode;
                        if let Err(e) = session.release(core.as_ref()) {
                            if subscription {
                                candidate.cleanup(&files, &dir);
                                view.library.result = Some(Err(e.into()));
                            }
                            view.network_error = Some(e.into());
                            view.network = session.mode;
                            view.recovery = session.pending();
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
                            let status = Status::idle(&files);
                            view.yaml = status.yaml;
                            view.library = status.library;
                            view.error = status.error;
                        }
                    } else {
                        view.save_failed = true;
                    }
                    if saved && core.is_none() && session.mode.system() && !files.prefs.fail_closed
                    {
                        view.network_error = session.release(None).err().map(String::from);
                    }
                    if subscription {
                        view.library.result = Some(if saved {
                            old.cleanup(&files, &dir);
                            if let Some((added, skipped)) = restored {
                                Ok(match skipped {
                                    0 => t().service.restored(added),
                                    n => t().service.restored_partial(added, n),
                                })
                            } else {
                                Ok(if routing {
                                    if resume.is_some() {
                                        t().service.routing_restarted
                                    } else {
                                        t().service.routing_later
                                    }
                                } else {
                                    t().service.subscription_saved
                                }
                                .into())
                            }
                        } else {
                            candidate.cleanup(&files, &dir);
                            Err(view
                                .error
                                .clone()
                                .unwrap_or_else(|| t().service.subscription_save_failed.into()))
                        });
                    }
                }
                Message::Run(Action::Stop) => {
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
                Message::Run(Action::Start) if core.is_some() => continue,
                Message::Run(Action::Startup)
                    if !files.prefs.startup_running
                        || core.is_some()
                        || !view.available
                        || view.yaml.is_empty() =>
                {
                    continue;
                }
                Message::Run(action @ (Action::Start | Action::Restart | Action::Startup)) => {
                    if core.is_none() && pending.is_some() && matches!(action, Action::Start) {
                        publish(&view, true, &updater);
                        continue;
                    }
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
                    let protecting = core.is_none() && active.system() && files.prefs.fail_closed;
                    if !protecting && let Err(e) = session.release(core.as_ref()) {
                        view.network_error = Some(e.into());
                        view.network = session.mode;
                        view.recovery = session.pending();
                        publish(&view, pending.is_some(), &updater);
                        continue;
                    }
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
                            if matches!(action, Action::Startup) || manual_resume {
                                view.network_error = startup_error;
                                let proxy =
                                    crate::network::supported() && files.prefs.startup_proxy;
                                let tun =
                                    crate::network::tun_supported() && files.prefs.startup_tun;
                                if (proxy || tun)
                                    && !session.pending()
                                    && view.network_error.is_none()
                                {
                                    view.network_error = session
                                        .startup(&c, Mode::Local.with_system(proxy).with_tun(tun))
                                        .err()
                                        .map(String::from);
                                }
                            }
                            if protecting && let Err(e) = session.reconcile_protected(c.http_port) {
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
            }
            if let Some(next) = requested_network
                && (core.is_some() || next == Mode::Local)
            {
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
                        if let Err(e) = crate::network::macos::preflight_enable() {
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
                view.network_error = change.err().map(String::from);
                if view.network_error.is_none() {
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
            view.network = session.mode;
            view.recovery = session.pending();
            view.system_proxy = session.system_proxy(core.as_ref());
            proxy_checked = std::time::Instant::now();
            publish(&view, pending.is_some(), &updater)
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
mod tests {
    use super::*;

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    #[ignore = "requires ordinary pinned Concord; simulates a refused TUN grant on loopback"]
    fn refused_tun_restores_local_core() {
        let dir = tempfile::tempdir().unwrap();
        let mut files = Files {
            exe: std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
            yaml: dir.path().join("local.yaml"),
            ..Default::default()
        };
        verify_core(&files.exe).unwrap();
        let port = std::net::TcpListener::bind(("127.0.0.1", 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        std::fs::write(
            &files.yaml,
            format!("mixed-port: {port}\nmode: direct\nrules: ['MATCH,DIRECT']\n"),
        )
        .unwrap();
        let mut session = Session::new(dir.path());
        let mut core = Some(Core::start(&files, dir.path()).unwrap());
        let before = core.as_ref().unwrap().controller.secret.clone();
        assert!(
            switch_tun_network(
                &mut session,
                &mut core,
                &mut files,
                dir.path(),
                Mode::Tun,
                None
            )
            .is_err()
        );
        assert_eq!(before, core.as_ref().unwrap().controller.secret);
        let grant = Grant::unprivileged(files.exe.clone());
        assert!(
            switch_tun_network(
                &mut session,
                &mut core,
                &mut files,
                dir.path(),
                Mode::Tun,
                Some(grant)
            )
            .is_err()
        );
        assert!(files.tun_grant.is_none());
        assert_eq!(session.mode, Mode::Local);
        let restored = core.unwrap();
        assert!(!restored.privileged_session());
        assert_eq!(restored.http_port, Some(port));
        let config = restored.controller.call("GET", "/configs", None).unwrap();
        assert_eq!(config["tun"]["enable"], false);
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "requires pinned Concord and CAP_NET_ADMIN in a disposable network namespace (unshare -Urn)"]
    fn granted_tun_switches_on_and_off() {
        let device = || {
            std::fs::read_to_string("/proc/self/net/dev")
                .unwrap()
                .contains("ClashLite:")
        };
        let dir = tempfile::tempdir().unwrap();
        let mut files = Files {
            exe: std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
            yaml: dir.path().join("local.yaml"),
            ..Default::default()
        };
        let port = std::net::TcpListener::bind(("127.0.0.1", 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        std::fs::write(
            &files.yaml,
            format!("mixed-port: {port}\nmode: direct\nrules: ['MATCH,DIRECT']\n"),
        )
        .unwrap();
        let mut session = Session::new(dir.path());
        let mut core = Some(Core::start(&files, dir.path()).unwrap());
        assert!(!core.as_ref().unwrap().privileged_session());
        let grant = Grant::unprivileged(files.exe.clone());
        switch_tun_network(
            &mut session,
            &mut core,
            &mut files,
            dir.path(),
            Mode::Tun,
            Some(grant),
        )
        .unwrap();
        assert_eq!(session.mode, Mode::Tun);
        assert!(core.as_ref().unwrap().privileged_session());
        assert!(device());
        switch_tun_network(
            &mut session,
            &mut core,
            &mut files,
            dir.path(),
            Mode::Local,
            None,
        )
        .unwrap();
        assert_eq!(session.mode, Mode::Local);
        assert!(!device());
        assert_eq!(core.as_ref().unwrap().http_port, Some(port));
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn tun_intent_survives_quit_and_is_independent_of_proxy() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("files.json");
        let mut files = Files::default();
        assert!(!files.prefs.tun_authorized);
        for (mode, tun_change) in [
            (Mode::Tun, true),
            (Mode::Both, false),
            (Mode::System, true),
            (Mode::Local, false),
        ] {
            remember_tun_network(&mut files.prefs, mode, tun_change);
            persist(&path, &files).unwrap();
            files = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
            assert!(files.prefs.tun_authorized);
            assert_eq!(files.prefs.startup_tun, mode.tun());
            assert_eq!(files.prefs.startup_proxy, mode.system());
            assert!(files.tun_grant.is_none());
        }
    }

    #[test]
    fn both_probe_types_share_the_same_busy_state() {
        let mut view = Status::default();
        assert!(!view.testing());
        view.delay_group = Some(crate::proxy::GLOBAL.into());
        assert!(view.testing());
        view.delay_group = None;
        view.delay_node = None;
        view.bandwidth.running = true;
        assert!(view.testing());
        view.bandwidth.running = false;
        assert!(!view.testing());
    }

    #[test]
    fn failed_start_never_applies_network_request() {
        let s = &t().service;
        for (profile, reasons) in [
            ("", vec![s.no_profile]),
            ("missing.yaml", vec![s.profile_missing]),
            ("test.yaml", vec![s.core_missing, s.core_unreadable]),
        ] {
            let dir = tempfile::tempdir().unwrap();
            std::fs::write(dir.path().join("test.yaml"), "rules: ['MATCH,DIRECT']").unwrap();
            let mut files = Files::default();
            files.prefs.auto_update_check = false;
            files.prefs.startup_proxy = false;
            files.prefs.startup_running = false;
            if !profile.is_empty() {
                files.yaml = dir.path().join(profile);
            }
            persist(&dir.path().join("files.json"), &files).unwrap();
            let (tx, rx) = mpsc::channel();
            let (done, wait) = mpsc::channel();
            let svc = serve(
                dir.path().into(),
                dir.path().join("missing.exe"),
                move |s| tx.send(s).unwrap(),
                |_| {},
                |_| {},
                |_| {},
                move || done.send(()).unwrap(),
            );
            let recv = || rx.recv_timeout(Duration::from_secs(5)).unwrap();
            assert_eq!(recv().phase, Phase::Idle);
            for msg in [
                Message::Network(Mode::System),
                Message::Network(Mode::Tun),
                Message::Run(Action::Start),
            ] {
                svc.send(msg).unwrap();
                let mut status = recv();
                if status.phase == Phase::Starting {
                    status = recv();
                }
                assert_eq!(status.phase, Phase::Idle);
                let error = status.error.unwrap();
                assert!(reasons.iter().any(|r| error.contains(r)), "{error}");
                assert_eq!(status.network, Mode::Local);
                assert!(status.network_error.is_none());
                assert!(
                    !status.prefs.startup_running
                        && !status.prefs.startup_proxy
                        && !status.prefs.startup_tun
                );
            }
            svc.send(Message::Quit).unwrap();
            wait.recv_timeout(Duration::from_secs(5)).unwrap();
        }
    }

    #[test]
    #[ignore = "requires packaged Concord"]
    fn live_backup_and_restore() {
        use std::num::NonZeroU16;
        let finish = |rx: &mpsc::Receiver<Status>| loop {
            let s = rx.recv_timeout(Duration::from_secs(30)).unwrap();
            if let (false, Some(result)) = (s.library.busy, s.library.result.clone()) {
                // Leave nothing queued, so the next call sees only newer results.
                while rx.try_recv().is_ok() {}
                return (s, result);
            }
        };
        let start = |dir: &Path| {
            let mut files = Files::default();
            files.prefs.startup_proxy = false;
            files.prefs.startup_running = false;
            files.prefs.auto_update_check = false;
            persist(&dir.join("files.json"), &files).unwrap();
            let (tx, rx) = mpsc::channel();
            let svc = serve(
                dir.into(),
                std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
                move |s| tx.send(s).unwrap(),
                |_| {},
                |_| {},
                |_| {},
                || {},
            );
            (svc, rx)
        };
        let old = tempfile::tempdir().unwrap();
        let yaml = old.path().join("mine.yaml");
        std::fs::write(&yaml, "mode: rule\nrules: ['MATCH,DIRECT']\n").unwrap();
        let (svc, rx) = start(old.path());
        svc.send(Message::Pick(yaml)).unwrap();
        assert!(finish(&rx).1.is_ok());
        svc.send(Message::Set(Change::MixedPort(NonZeroU16::new(7999))))
            .unwrap();
        while rx
            .recv_timeout(Duration::from_secs(10))
            .unwrap()
            .prefs
            .mixed_port
            .is_none()
        {}
        let bundle = old.path().join("backup.json");
        svc.send(Message::Backup {
            path: bundle.clone(),
            links: false,
        })
        .unwrap();
        assert_eq!(finish(&rx).1, Ok(t().service.exported(1)));
        svc.send(Message::Quit).unwrap();

        let new = tempfile::tempdir().unwrap();
        let (svc, rx) = start(new.path());
        svc.send(Message::Restore(new.path().join("missing.json")))
            .unwrap();
        assert!(finish(&rx).1.is_err());
        svc.send(Message::Restore(bundle)).unwrap();
        let (status, result) = finish(&rx);
        assert_eq!(result, Ok(t().service.restored(1)));
        assert_eq!(status.library.cards.len(), 1);
        assert!(!status.prefs.startup_running);
        assert_eq!(status.phase, Phase::Idle);
        svc.send(Message::Quit).unwrap();
        let (saved, _) = load_files(&new.path().join("files.json"));
        assert_eq!(saved.prefs.mixed_port, NonZeroU16::new(7999));
        assert!(saved.yaml.starts_with(new.path().join("profiles")));
    }
    #[test]
    #[ignore = "requires packaged Concord"]
    fn live_session_restore() {
        use crate::proxy::Request;
        let dir = tempfile::tempdir().unwrap();
        let yaml = dir.path().join("test.yaml");
        let port = std::net::TcpListener::bind(("127.0.0.1", 0))
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        std::fs::write(&yaml,format!("mixed-port: {port}\nproxy-groups:\n  - {{name: Pick, type: select, proxies: [DIRECT, REJECT]}}\nrules: ['MATCH,Pick']\n")).unwrap();
        let path = dir.path().join("files.json");
        let mut files = Files {
            yaml,
            ..Default::default()
        };
        files.prefs.startup_proxy = false;
        files.prefs.auto_update_check = false;
        persist(&path, &files).unwrap();
        for round in 0..4 {
            let (tx, rx) = mpsc::channel();
            let (gt, gr) = mpsc::channel();
            let (done, wait) = mpsc::channel();
            let svc = serve(
                dir.path().into(),
                std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
                move |s| tx.send(s).unwrap(),
                move |g| gt.send(g).unwrap(),
                |_| {},
                |_| {},
                move || done.send(()).unwrap(),
            );
            let recv = || rx.recv_timeout(Duration::from_secs(15)).unwrap();
            let request = |req| {
                svc.send(Message::Proxy(req)).unwrap();
                gr.recv_timeout(Duration::from_secs(8)).unwrap().unwrap()
            };
            let initial = recv();
            assert_eq!(initial.prefs.startup_running, round != 2);
            svc.send(Message::Run(Action::Startup)).unwrap();
            if round == 2 {
                svc.send(Message::Set(Change::Fallback(false))).unwrap();
                assert_eq!(recv().phase, Phase::Idle);
                svc.send(Message::Run(Action::Start)).unwrap();
            }
            assert_eq!(recv().phase, Phase::Starting);
            let started = recv();
            assert_eq!(started.phase, Phase::Running, "{:?}", started.error);
            assert_eq!(started.network, Mode::Local);
            if round == 0 {
                request(Request::Select("Pick".into(), "REJECT".into()));
                request(Request::Mode(crate::proxy::ProxyMode::Global));
            } else {
                assert_eq!(started.mode, crate::proxy::ProxyMode::Global);
                let snap = request(Request::Refresh);
                assert_eq!(
                    snap.groups.iter().find(|g| g.name == "Pick").unwrap().now,
                    "REJECT"
                );
            }
            if round == 1 {
                svc.send(Message::Run(Action::Stop)).unwrap();
            }
            svc.send(Message::Quit).unwrap();
            wait.recv_timeout(Duration::from_secs(10)).unwrap();
        }
    }

    #[test]
    fn restart_reason_covers_every_core_setting() {
        let old = Files::default();
        let changed = |edit: &dyn Fn(&mut Files)| {
            let mut next = old.clone();
            edit(&mut next);
            next
        };
        assert_eq!(restart_reason(&old, &old, false), None);
        let startup = changed(&|f| f.prefs.startup_proxy = !f.prefs.startup_proxy);
        assert_eq!(restart_reason(&old, &startup, false), None);
        let port = changed(&|f| f.prefs.mixed_port = std::num::NonZeroU16::new(7999));
        assert_eq!(
            restart_reason(&old, &port, false),
            Some(t().service.restart.port)
        );
        assert_eq!(
            restart_reason(&old, &port, true),
            Some(t().service.restart.subscription)
        );
        let lan = changed(&|f| f.prefs.allow_lan = true);
        assert_eq!(
            restart_reason(&old, &lan, false),
            Some(t().service.restart.lan)
        );
        let secure = changed(&|f| f.prefs.secure_dns = true);
        assert_eq!(
            restart_reason(&old, &secure, false),
            Some(t().service.restart.dns)
        );
        let unused = changed(&|f| f.dns.nameserver = vec!["223.5.5.5".into()]);
        assert_eq!(restart_reason(&old, &unused, false), None);
        let dns = changed(&|f| f.dns.custom = true);
        assert_eq!(
            restart_reason(&old, &dns, false),
            Some(t().service.restart.dns)
        );
        let fake = changed(&|f| {
            f.dns.custom = true;
            f.dns.fake_ip = true;
        });
        assert_eq!(
            restart_reason(&dns, &fake, false).is_some(),
            crate::dns::FAKE_IP_SUPPORTED
        );
        let yaml = changed(&|f| f.yaml = "/profiles/next.yaml".into());
        assert_eq!(
            restart_reason(&old, &yaml, true),
            Some(t().service.restart.subscription)
        );
    }

    #[test]
    fn unreadable_settings_are_kept_aside() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("files.json");
        let (files, error) = load_files(&path);
        assert!(error.is_none());
        assert_eq!(files.prefs, Preferences::default());

        std::fs::write(&path, br#"{"yaml":"local.yaml","prefs":{"page":"Futu"#).unwrap();
        let (files, error) = load_files(&path);
        assert_eq!(files.prefs, Preferences::default());
        assert!(error.unwrap().contains("files.broken-"));
        assert!(!path.exists());
        let kept: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(kept.len(), 1);
        assert!(kept[0].starts_with("files.broken-"));
        assert_eq!(
            std::fs::read(dir.path().join(&kept[0])).unwrap(),
            br#"{"yaml":"local.yaml","prefs":{"page":"Futu"#
        );
    }

    #[test]
    fn stale_delay_results_are_discarded_after_kernel_switch() {
        let (tx, rx) = mpsc::channel();
        let mut slot = Some((1u64, rx));
        tx.send(Err("old-kernel-error".into())).unwrap();
        // Kernel switched to epoch 2 before the old delay worker completed.
        assert_eq!(take_completed_delay(&mut slot, 2), None);
        assert!(slot.is_none());

        // Same-epoch result is delivered cleanly.
        let (tx, rx) = mpsc::channel();
        let mut slot = Some((2u64, rx));
        tx.send(Ok(())).unwrap();
        assert_eq!(take_completed_delay(&mut slot, 2), Some(Ok(())));
        assert!(slot.is_none());
    }

    #[test]
    fn old_settings_keep_only_yaml() {
        let files: Files =
            serde_json::from_str(r#"{"exe":"other.exe","yaml":"local.yaml"}"#).unwrap();
        assert!(files.exe.as_os_str().is_empty());
        assert_eq!(files.yaml, Path::new("local.yaml"));
        assert!(serde_json::to_value(&files).unwrap().get("exe").is_none());
        assert_eq!(files.prefs, Preferences::default());
        assert!(serde_json::from_str::<Message>(r#"{"Pick":[true,"other.exe"]}"#).is_err());
    }

    #[test]
    fn upgrade_from_026_retains_subscriptions_and_new_choices() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("files.json");
        let local = dir.path().join("local.yaml");
        let cached = dir.path().join("snapshot.yaml");
        for file in [&local, &cached] {
            std::fs::write(file, "rules: ['MATCH,DIRECT']").unwrap();
        }
        // v0.2.6 predates per-profile choices and startup_running/startup_tun.
        let old = serde_json::json!({
            "yaml": cached,
            "profiles": {"active": 2, "items": [
                {"id":1,"name":"local","source":{"Local":local},"path":local,"updated":0,"nodes":1},
                {"id":2,"name":"remote","source":{"Remote":"https://example.invalid/sub"},
                "path":cached,"updated":crate::subscriptions::now(),"interval":60,"nodes":99,
                "routes":{"demo.exe":"DIRECT"}}
            ]},
            "prefs":{"dark":true,"page":"Files","mixed_port":8888,"fallback":true,
                "startup_proxy":false,"auto_update_check":false}
        });
        std::fs::write(&path, old.to_string()).unwrap();
        let (tx, rx) = mpsc::channel();
        let (done, wait) = mpsc::channel();
        let svc = serve(
            dir.path().into(),
            dir.path().join("missing.exe"),
            move |s| tx.send(s).unwrap(),
            |_| {},
            |_| {},
            |_| {},
            move || done.send(()).unwrap(),
        );
        let status = rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(status.yaml, "remote");
        assert_eq!(status.library.cards.len(), 2);
        assert!(status.library.cards[1].active);
        assert_eq!(status.library.cards[1].interval, Some(60));
        assert_eq!(status.library.cards[1].routes.apps["demo.exe"], "DIRECT");
        assert!(status.prefs.startup_running && !status.prefs.startup_tun);
        assert_eq!(status.prefs.mixed_port.unwrap().get(), 8888);
        svc.send(Message::Set(Change::Theme(Some(false)))).unwrap();
        svc.send(Message::Quit).unwrap();
        wait.recv_timeout(Duration::from_secs(5)).unwrap();
        let mut files: Files = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(files.yaml, cached);
        assert!(
            files
                .profiles
                .remember(crate::proxy::Request::Select("Pick".into(), "A".into()))
        );
        persist(&path, &files).unwrap();
        let saved: serde_json::Value =
            serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        let items = &saved["profiles"]["items"];
        assert_eq!(items[1]["choices"]["pinned"]["Pick"], "A");
        for i in 0..2 {
            if cfg!(windows) && i == 1 {
                assert!(
                    items[i]["source"]["Remote"]
                        .as_str()
                        .unwrap()
                        .starts_with("dpapi:v1:")
                );
                assert_eq!(
                    files.profiles.link(2).as_deref(),
                    Some("https://example.invalid/sub")
                );
            } else {
                assert_eq!(items[i]["source"], old["profiles"]["items"][i]["source"]);
            }
            assert_eq!(items[i]["path"], old["profiles"]["items"][i]["path"]);
        }
    }

    #[test]
    fn settings_survive_service_restart() {
        let dir = tempfile::tempdir().unwrap();
        let open = || {
            let (tx, rx) = mpsc::channel();
            let service = start(
                dir.path().into(),
                move |s| tx.send(s).unwrap(),
                |_| {},
                |_| {},
                |_| {},
                || {},
            );
            (service, rx)
        };
        let (tx, rx) = open();
        let mut expected = rx.recv().unwrap().prefs;
        for change in [
            Change::Theme(Some(true)),
            Change::Open(crate::preferences::Page::Files),
            Change::MixedPort(std::num::NonZeroU16::new(8001)),
            Change::Fallback(false),
            Change::StartupProxy(false),
            Change::AutoUpdateCheck(false),
        ] {
            expected.apply(change);
            tx.send(Message::Set(change)).unwrap();
            assert_eq!(
                rx.recv_timeout(Duration::from_secs(2)).unwrap().prefs,
                expected
            );
        }
        tx.send(Message::Quit).unwrap();
        let (tx, rx) = open();
        assert_eq!(rx.recv().unwrap().prefs, expected);
        tx.send(Message::Quit).unwrap();
    }
    #[test]
    fn reject_missing_and_replaced_core() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("concord");
        assert!(verify_core(&path).is_err());
        std::fs::write(&path, b"unexpected executable").unwrap();
        assert!(verify_core(&path).is_err());
    }

    #[test]
    #[ignore = "requires the packaged core"]
    fn live_port_change_and_rollback() {
        use std::net::{TcpListener, TcpStream};
        use std::num::NonZeroU16;
        let dir = tempfile::tempdir().unwrap();
        let bind = || TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let busy = bind();
        let old = bind();
        let new = bind();
        let port = |s: &TcpListener| s.local_addr().unwrap().port();
        let first = port(&old);
        let second = port(&new);
        let files = Files {
            yaml: dir.path().join("test.yaml"),
            prefs: Preferences {
                mixed_port: NonZeroU16::new(first),
                startup_proxy: false,
                fallback: false,
                ..Default::default()
            },
            ..Default::default()
        };
        std::fs::write(&files.yaml, "mode: direct\nrules: ['MATCH,DIRECT']\n").unwrap();
        let path = dir.path().join("files.json");
        persist(&path, &files).unwrap();
        let (tx, rx) = mpsc::channel();
        let (done, wait) = mpsc::channel();
        let service = serve(
            dir.path().into(),
            std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
            move |s| {
                let _ = tx.send(s);
            },
            |_| {},
            |_| {},
            |_| {},
            move || done.send(()).unwrap(),
        );
        let recv = || rx.recv_timeout(Duration::from_secs(25)).unwrap();
        let change = |msg| {
            service.send(msg).unwrap();
            while recv().phase != Phase::Starting {}
            let result = recv();
            assert_eq!(result.phase, Phase::Running, "{:?}", result.error);
            result
        };
        assert_eq!(recv().phase, Phase::Idle);
        drop(old);
        let started = change(Message::Run(Action::Startup));
        assert_eq!(started.network, Mode::Local);
        assert!(started.network_error.is_none());
        assert!(started.endpoint.ends_with(&format!(":{first}")));
        drop(new);
        let updated = change(Message::Set(Change::MixedPort(NonZeroU16::new(second))));
        assert!(updated.endpoint.ends_with(&format!(":{second}")));
        assert!(TcpStream::connect(("127.0.0.1", second)).is_ok());
        let restored = change(Message::Set(Change::MixedPort(NonZeroU16::new(port(
            &busy,
        )))));
        assert!(restored.error.is_some());
        assert_eq!(updated.endpoint, restored.endpoint);
        let saved: Files = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!(saved.prefs, updated.prefs);
        service.send(Message::Quit).unwrap();
        wait.recv_timeout(Duration::from_secs(5)).unwrap();
    }

    #[test]
    #[ignore = "requires the packaged core"]
    fn live_route_restart_and_quit() {
        use std::net::{TcpListener, TcpStream};
        let dir = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let files = Files {
            yaml: dir.path().join("sample.yaml"),
            prefs: Preferences {
                startup_proxy: false,
                auto_update_check: false,
                mixed_port: std::num::NonZeroU16::new(port),
                fallback: false,
                ..Default::default()
            },
            ..Default::default()
        };
        let yaml = "mode: rule\nrules: ['MATCH,DIRECT']\n";
        std::fs::write(&files.yaml, yaml).unwrap();
        let path = dir.path().join("files.json");
        persist(&path, &files).unwrap();
        let (tx, rx) = mpsc::channel();
        let (done, wait) = mpsc::channel();
        let svc = serve(
            dir.path().into(),
            std::env::var_os("CLASHLITE_TEST_EXE").unwrap().into(),
            move |s| {
                let _ = tx.send(s);
            },
            |_| {},
            |_| {},
            |_| {},
            move || done.send(()).unwrap(),
        );
        let recv = || rx.recv_timeout(Duration::from_secs(20)).unwrap();
        assert_eq!(recv().phase, Phase::Idle);
        drop(listener);
        svc.send(Message::Run(Action::Start)).unwrap();
        assert_eq!(recv().phase, Phase::Starting);
        let started = recv();
        assert_eq!(started.phase, Phase::Running, "{:?}", started.error);
        svc.send(Message::Subscription(Operation::Route {
            id: 1,
            process: "demo.exe".into(),
            target: Some("DIRECT".into()),
        }))
        .unwrap();
        let until = std::time::Instant::now() + Duration::from_secs(30);
        let mut restarting = false;
        loop {
            let status = rx
                .recv_timeout(until.saturating_duration_since(std::time::Instant::now()))
                .unwrap();
            restarting |= status.phase == Phase::Starting;
            if let Some(result) = status.library.result {
                result.unwrap();
                assert!(restarting);
                assert_eq!(status.phase, Phase::Running);
                assert_eq!(status.mode, started.mode);
                assert_eq!(status.network, Mode::Local);
                assert_eq!(status.http_port, Some(port));
                break;
            }
        }
        let saved: Files = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        assert_eq!(saved.profiles.routes().unwrap().apps["demo.exe"], "DIRECT");
        assert_eq!(std::fs::read_to_string(files.yaml).unwrap(), yaml);
        assert!(TcpStream::connect(("127.0.0.1", port)).is_ok());
        svc.send(Message::Quit).unwrap();
        wait.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(TcpStream::connect(("127.0.0.1", port)).is_err());
    }

    #[test]
    #[ignore = "requires the packaged core"]
    fn packaged_core_matches_pin() {
        let path = PathBuf::from(std::env::var_os("CLASHLITE_TEST_EXE").unwrap());
        verify_core(&path).unwrap();
        let status = Status::idle(&Files {
            exe: path,
            ..Default::default()
        });
        assert!(status.available);
        assert_eq!(status.version, env!("CONCORD_VERSION"));
    }
}
