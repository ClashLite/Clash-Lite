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
mod revive;
mod status;
mod store;
pub use status::{Action, GeoRequest, GeoState, Message, Phase, Status};
use store::{load_files, persist, save_state};
#[cfg(target_os = "macos")]
const SYSTEM_PROXY_REFRESH: Option<Duration> = Some(Duration::from_secs(2));
#[cfg(not(target_os = "macos"))]
const SYSTEM_PROXY_REFRESH: Option<Duration> = None;
pub(crate) fn verify_core(path: &Path) -> Result<(), &'static str> {
    if crate::core::digest(path).map_err(|_| t().service.core_unreadable)? != env!("CONCORD_SHA256")
    {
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
    let saved = saved_prefs(&dir).map(|p| p.language).unwrap_or_default();
    crate::i18n::apply(saved, crate::i18n::environment().iter().map(String::as_str));
    serve(dir, exe, publish, groups, flows, logs, finished)
}
/// The saved choices, read before the service loads and repairs its files.
pub(crate) fn saved_prefs(dir: &Path) -> Option<Preferences> {
    std::fs::read(dir.join("files.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<Files>(&b).ok())
        .map(|f| f.prefs)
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
    let self_tx = tx.clone();
    let logs: std::sync::Arc<dyn Fn(Vec<crate::logs::Entry>) + Send + Sync> =
        std::sync::Arc::new(logs);
    std::thread::spawn(move || {
        let mut session = Session::new(&dir);
        let recovery_error = session.recover_startup().err().map(String::from);
        let path = dir.join("files.json");
        let (mut files, load_error) = load_files(&path);
        #[cfg(not(test))]
        crate::features::init(&dir);
        // Service fixtures share a process with module tests. Opening an unrelated
        // fixture must not replace every module's temporary data directory.
        #[cfg(test)]
        let feature_init = std::sync::Once::new();
        #[cfg(unix)]
        let locked = crate::subscriptions::vault::unlock(&mut files).is_err();
        files.exe = exe;
        files.profiles.migrate(&files.yaml);
        session.bypass = files.bypass.clone();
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
        let publish = |s: &Status, busy: bool, updater: &crate::updater::Manager| {
            let mut status = s.clone();
            status.traffic = traffic.borrow().clone();
            status.geo = geo.borrow().clone();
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
        let mut smart_retry = None;
        let mut log_follow: Option<crate::logs::Follow> = None;
        let mut log_retry = std::time::Instant::now();
        let mut revive = revive::Revive::default();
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
                                    match revive
                                        .crashed(std::time::Instant::now())
                                        .filter(|_| files.prefs.auto_restart)
                                    {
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
                    geo_restart = result.is_ok() && core.is_some();
                    *geo.borrow_mut() = GeoState {
                        meta: crate::geo::Meta::load(&dir),
                        busy: false,
                        result: Some(result.map(|_| t().geo.updated_ok)),
                    };
                    publish(&view, pending.is_some(), &updater);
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
            let revived =
                core.is_none() && pending.is_none() && revive.take_due(std::time::Instant::now());
            let msg = if let Some(value) = completed {
                pending = None;
                Message::Prepared(value)
            } else if revived {
                Message::Run(Action::Startup)
            } else if geo_restart && core.is_some() && pending.is_none() {
                geo_restart = false;
                Message::Run(Action::Restart)
            } else if let Some(op) = scheduled {
                automatic = true;
                Message::Subscription(op)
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
                                revive.healthy();
                                if view.samples.len() == 301 {
                                    view.samples.pop_front();
                                }
                                view.samples.push_back((rate.down, rate.up));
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
                                view.error = Some(
                                    match revive
                                        .crashed(std::time::Instant::now())
                                        .filter(|_| files.prefs.auto_restart)
                                    {
                                        Some(delay) => {
                                            t().service.core_restarting(e, delay.as_secs())
                                        }
                                        None => e.into(),
                                    },
                                );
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
            // A manual takeover request may also start the local service. Never
            // retain it across a failed start or a later subscription import.
            let mut requested_network = None;
            #[cfg(test)]
            if matches!(&msg, Message::Feature(_)) {
                feature_init.call_once(|| crate::features::init(&dir));
            }
            let msg = match msg {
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
                    } else {
                        view.error = Some(t().studio.stale.into());
                        publish(&view, pending.is_some(), &updater);
                    }
                    continue;
                }
                Message::Feature(mut command)
                    if command.module == "enhance" && command.action == "preview_native" =>
                {
                    let source = files
                        .profiles
                        .cards()
                        .into_iter()
                        .find(|c| c.active && command.payload["id"] == c.id);
                    let tree = crate::subscriptions::read_snapshot(&files.yaml)
                        .ok()
                        .and_then(|raw| serde_yaml::from_str::<serde_json::Value>(&raw).ok());
                    if let (Some(card), Some(tree)) = (source, tree)
                        && !card
                            .draft
                            .as_ref()
                            .is_some_and(|(key, _)| key.starts_with("enhanced:"))
                    {
                        command.action = "preview".into();
                        command.payload = serde_json::json!({"candidate":{"profile_id":format!("native-{}",card.id),"revision":card.updated,"origin":"profile","tree":tree}});
                        crate::features::dispatch(command);
                    } else {
                        view.library.result = Some(Err(t().studio.stale.into()));
                        publish(&view, pending.is_some(), &updater);
                    }
                    continue;
                }
                Message::Feature(ref command)
                    if (matches!(command.module.as_str(), "nodes" | "enhance")
                        || (cfg!(any(test, feature = "experimental-workbenches"))
                            && command.module == "profiles"))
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
                            #[cfg(any(test, feature = "experimental-workbenches"))]
                            {
                                crate::features::profiles::publication(&request)
                            }
                            #[cfg(not(any(test, feature = "experimental-workbenches")))]
                            {
                                None
                            }
                        }
                        .ok_or(t().studio.stale)?;
                        catalog.publish_draft(draft, &folder, &exe)
                    });
                    view.library.automatic = false;
                    view.library.result = None;
                }
                Message::Feature(command)
                    if command.module == "migration"
                        && matches!(
                            command.action.as_str(),
                            "apply_native" | "webdav_upload" | "webdav_restore"
                        ) =>
                {
                    match command.action.as_str() {
                        "apply_native" => {
                            if pending.is_some() {
                                continue;
                            }
                            let include_prefs = command
                                .payload
                                .get("include_prefs")
                                .and_then(serde_json::Value::as_bool)
                                .unwrap_or(true);
                            let include_dns = command
                                .payload
                                .get("include_dns")
                                .and_then(serde_json::Value::as_bool)
                                .unwrap_or(true);
                            match crate::features::migration::native::build_native_bundle(
                                &files,
                                include_prefs,
                                include_dns,
                            ) {
                                Ok(bundle) => {
                                    let _ = self_tx.send(Message::RestoreBundle(bundle));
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
                                        let _ = tx_back.send(Message::RestoreBundle(bundle));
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
                    crate::features::dispatch(command);
                    continue;
                }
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
                Message::Bypass(list) => {
                    let joined = list.join(",");
                    if crate::network::parse_bypass(&joined).as_ref() != Ok(&list) {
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
                Message::FlushDns => {
                    let Some(c) = &core else {
                        continue;
                    };
                    let flushed = c.controller.call("POST", "/cache/dns/flush", None).is_ok()
                        && (!files.dns.effective().is_some_and(|d| d.fake_ip)
                            || c.controller
                                .call("POST", "/cache/fakeip/flush", None)
                                .is_ok());
                    view.notice = Some(if flushed {
                        t().service.dns_flushed.into()
                    } else {
                        t().service.dns_flush_failed.into()
                    });
                    publish(&view, pending.is_some(), &updater);
                    view.notice = None;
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
                Message::RenderConfig(tx) => {
                    let rendered = crate::core::render_redacted_config(&files, &dir);
                    let _ = tx.try_send(rendered);
                    continue;
                }
                Message::QuickRepair => {
                    revive.cancel();
                    // 1. Reset DNS overrides to defaults so bad resolvers cannot keep blocking traffic.
                    files.dns = crate::dns::Settings::default();
                    files.prefs.secure_dns = false;
                    // 2. Restore system proxy cleanly before restarting core.
                    let had_system = session.mode.system();
                    if had_system || session.pending() {
                        let _ = session.set(core.as_ref(), session.mode.with_system(false));
                    }
                    // 3. Restart running core (or start if profile is ready) and re-apply system proxy if it was active.
                    let mut repair_err: Option<String> = None;
                    if !files.yaml.as_os_str().is_empty() && files.exe.is_file() {
                        tasks.retire();
                        core = None;
                        match verify_core(&files.exe).and_then(|()| Core::start(&files, &dir)) {
                            Ok(next) => {
                                view = Status::running(&files, &next);
                                core = Some(next);
                                if had_system
                                    && let Err(e) =
                                        session.set(core.as_ref(), session.mode.with_system(true))
                                {
                                    repair_err = Some(e.into());
                                }
                            }
                            Err(e) => {
                                view = Status::idle(&files);
                                repair_err = Some(e.into());
                            }
                        }
                    } else {
                        view = Status::idle(&files);
                    }
                    view.network = session.mode;
                    view.recovery = session.pending();
                    view.system_proxy = session.system_proxy(core.as_ref());
                    view.error = repair_err;
                    view.notice = Some(t().service.quick_repair_done.into());
                    save_state(&path, &files, &mut view);
                    publish(&view, pending.is_some(), &updater);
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
                            Err(e) => {
                                view.notice = Some(e.into());
                                publish(&view, pending.is_some(), &updater);
                                view.notice = None;
                                continue;
                            }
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
                        if tasks.delay.is_some()
                            || view.delay_group.is_some()
                            || view.delay_node.is_some()
                        {
                            tasks.delay = None;
                            tasks.epoch = tasks.epoch.wrapping_add(1);
                            view.delay_group = None;
                            view.delay_node = None;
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
                #[cfg(all(test, unix))]
                Message::CrashTestCore => core.as_mut().unwrap().crash_for_test(),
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
                            g.result = None;
                        }
                        GeoRequest::Reset => {
                            let result = crate::geo::reset(&dir);
                            geo_restart = result.is_ok() && core.is_some();
                            *geo.borrow_mut() = GeoState {
                                meta: crate::geo::Meta::load(&dir),
                                busy: false,
                                result: Some(result.map(|()| t().geo.reset_ok)),
                            };
                        }
                    }
                    publish(&view, pending.is_some(), &updater);
                    continue;
                }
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
                    if let Operation::RefreshSmart(id) = &op {
                        smart_retry = Some((*id, now.saturating_add(3600)));
                    }
                    let (catalog, exe, folder) =
                        (files.profiles.clone(), files.exe.clone(), dir.clone());
                    let port = core.as_ref().and_then(|c| c.http_port);
                    spawn_catalog(&mut pending, move || {
                        catalog.apply_via(op, &folder, &exe, port)
                    });
                    view.library.automatic = automatic;
                    view.library.result = None;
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
                        continue;
                    }
                    view.library.automatic = false;
                    view.library.result = None;
                    publish(&view, true, &updater);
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
                }
                Message::RestoreBundle(bundle) => {
                    if pending.is_some() {
                        continue;
                    }
                    view.library.automatic = false;
                    view.library.result = None;
                    publish(&view, true, &updater);
                    let (prefs, dns) = bundle.settings(files.prefs);
                    restoring = Some((prefs, dns, bundle.profiles.len()));
                    let (catalog, exe, folder) =
                        (files.profiles.clone(), files.exe.clone(), dir.clone());
                    spawn_catalog(&mut pending, move || {
                        catalog.restore(bundle.profiles, &folder, &exe)
                    });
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
                    let background = view.library.automatic;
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
                        Message::Set(Change::Reset) => {
                            next.prefs.apply(Change::Reset);
                            next.dns = Default::default();
                        }
                        Message::Set(change) => next.prefs.apply(change),
                        Message::Dns(mut settings) => {
                            settings.sync_advanced();
                            next.dns = settings;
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
                        view.library.automatic = background;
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
                                } else if old.current() == files.yaml
                                    && old.smart_checked() != files.profiles.smart_checked()
                                {
                                    t().smart.checked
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
mod tests;
