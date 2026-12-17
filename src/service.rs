use crate::core::{Core, Files, Rate};
use crate::network::{Mode, Session};
use crate::preferences::{Change, Preferences};
use crate::subscriptions::{Card, Catalog, Operation};
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::mpsc::{self, RecvTimeoutError, Sender},
    time::Duration,
};
#[derive(Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Library {
    pub cards: Vec<Card>,
    pub busy: bool,
    pub result: Option<Result<String, String>>,
}
#[derive(Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Status {
    #[serde(default)]
    pub bandwidth: Box<crate::bandwidth::Report>,
    #[serde(default)]
    pub update: Box<crate::updater::State>,
    #[serde(default)]
    pub update_prompt: bool,
    #[serde(default)]
    pub geodata: Box<crate::geodata::Status>,
    #[serde(default)]
    pub network: Mode,
    #[serde(default)]
    pub recovery: bool,
    #[serde(default)]
    pub network_error: Option<String>,
    #[serde(default)]
    pub library: Box<Library>,
    pub prefs: Preferences,
    pub save_failed: bool,
    pub available: bool,
    pub yaml: String,
    pub phase: String,
    pub error: Option<String>,
    pub version: String,
    pub mode: String,
    pub endpoint: String,
    #[serde(default)]
    pub http_port: Option<u16>,
    pub rate: Option<Rate>,
}
impl Status {
    fn running(files: &Files, c: &Core) -> Self {
        Self {
            phase: "running".into(),
            version: c.version.clone(),
            mode: c.mode.clone(),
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
            available: files.exe.is_file(),
            version: env!("CONCORD_VERSION").into(),
            error: (!files.exe.is_file()).then(|| "内置内核缺失，请重新解压完整软件包。".into()),
            yaml: cards
                .iter()
                .find(|p| p.active)
                .map_or_else(|| name(&files.yaml), |p| p.name.clone()),
            library: Box::new(Library {
                cards,
                ..Default::default()
            }),
            phase: "idle".into(),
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
    UpdateGeoData,
    #[serde(skip)]
    GeoDataDone(Result<u64, String>),
    Network(Mode),
    ReadRules,
    Connections(u64),
    Subscription(Operation),

    #[serde(skip)]
    Prepared(Result<Catalog, &'static str>),
    Proxy(crate::proxy::Request),
    Run(Action),
    Pick(PathBuf),
    Set(Change),
    Quit,
}
pub(crate) fn verify_core(path: &Path) -> Result<(), &'static str> {
    if crate::core::digest(path).map_err(|_| "无法读取内置内核，请重新解压完整软件包。")?
        != env!("CONCORD_SHA256")
    {
        return Err("内核文件与软件包不匹配，请重新解压完整软件包。");
    }
    Ok(())
}
fn persist(path: &Path, files: &Files) -> std::io::Result<()> {
    let dir = path.parent().unwrap();
    std::fs::create_dir_all(dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer(&mut tmp, files)?;
    tmp.persist(path)?;
    Ok(())
}

pub fn start(
    dir: PathBuf,
    publish: impl Fn(Status) + Send + 'static,
    groups: impl Fn(crate::proxy::Reply) + Send + 'static,
    flows: impl Fn(crate::connections::Response) + Send + 'static,
    finished: impl FnOnce() + Send + 'static,
) -> Sender<Message> {
    let exe = std::env::current_exe()
        .expect("application path")
        .with_file_name(format!("concord{}", std::env::consts::EXE_SUFFIX));
    serve(dir, exe, publish, groups, flows, finished)
}
pub(crate) fn serve(
    dir: PathBuf,
    exe: PathBuf,
    publish: impl Fn(Status) + Send + 'static,
    groups: impl Fn(crate::proxy::Reply) + Send + 'static,
    flows: impl Fn(crate::connections::Response) + Send + 'static,
    finished: impl FnOnce() + Send + 'static,
) -> Sender<Message> {
    let path = dir.join("files.json");
    let mut files: Files = std::fs::read(&path)
        .ok()
        .and_then(|s| serde_json::from_slice(&s).ok())
        .unwrap_or_default();
    files.exe = exe;
    files.profiles.migrate(&files.yaml);
    let (tx, rx) = mpsc::channel();
    let mut view = Status::idle(&files);
    std::thread::spawn(move || {
        let mut session = Session::new(&dir);
        view.network_error = session.recover_startup().err().map(String::from);
        view.recovery = session.pending();
        let mut pending: Option<mpsc::Receiver<Result<Catalog, &'static str>>> = None;
        let mut auto_updating: Option<u64> = None;
        let mut auto_retry: std::collections::BTreeMap<u64, std::time::Instant> =
            Default::default();
        let mut geo_pending: Option<mpsc::Receiver<Result<u64, String>>> = None;
        let mut geo_state = crate::geodata::inspect(&dir);
        let mut updater = crate::updater::Manager::new(&dir, files.prefs.auto_update_check);
        let publish = |s: &Status,
                       busy: bool,
                       updater: &crate::updater::Manager,
                       geo: &crate::geodata::Status| {
            let mut status = s.clone();
            status.library.busy = busy;
            status.update_prompt = updater.prompt;
            (*status.update).clone_from(&updater.state);
            (*status.geodata).clone_from(geo);
            publish(status)
        };
        publish(&view, pending.is_some(), &updater, &geo_state);
        let mut core: Option<Core> = None;
        let mut fetching: Option<mpsc::Receiver<crate::connections::Response>> = None;
        let mut job: Option<crate::bandwidth::Job> = None;
        let mut delay: Option<mpsc::Receiver<crate::proxy::Reply>> = None;
        loop {
            if let (Some(j), Some(c)) = (&job, core.as_mut())
                && j.tick(&mut view.bandwidth, c, &groups)
            {
                if !view.bandwidth.running {
                    job = None;
                }
                publish(&view, pending.is_some(), &updater, &geo_state);
            }
            updater.port = core.as_ref().and_then(|c| c.http_port);
            if updater.tick(files.prefs.auto_update_check) {
                publish(&view, pending.is_some(), &updater, &geo_state);
            }
            if let Some(rx) = &fetching {
                match rx.try_recv() {
                    Ok(response) => {
                        fetching = None;
                        flows(response);
                    }
                    Err(mpsc::TryRecvError::Disconnected) => fetching = None,
                    Err(mpsc::TryRecvError::Empty) => {}
                }
            }
            if let Some(rx) = &delay
                && let Ok(result) = rx.try_recv()
            {
                delay = None;
                groups(result);
            }
            let completed = pending.as_ref().and_then(|r| match r.try_recv() {
                Ok(value) => Some(value),
                Err(mpsc::TryRecvError::Disconnected) => Some(Err("订阅任务中断。")),
                _ => None,
            });
            let geo_completed = geo_pending.as_ref().and_then(|r| match r.try_recv() {
                Ok(value) => Some(value),
                Err(mpsc::TryRecvError::Disconnected) => Some(Err("地理规则更新任务中断。".into())),
                _ => None,
            });
            let now_secs = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            let now_inst = std::time::Instant::now();
            auto_retry.retain(|_, until| *until > now_inst);
            if completed.is_none()
                && pending.is_none()
                && files.exe.is_file()
                && let Some(due_id) = files
                    .profiles
                    .due(now_secs)
                    .into_iter()
                    .find(|id| !auto_retry.contains_key(id))
            {
                let catalog = files.profiles.clone();
                let exe = files.exe.clone();
                let folder = dir.clone();
                let prefs = files.prefs;
                let proxy_port = core.as_ref().and_then(|c| c.http_port);
                let (send, receive) = mpsc::channel();
                pending = Some(receive);
                auto_updating = Some(due_id);
                std::thread::spawn(move || {
                    let _ = send.send(catalog.apply_with_proxy(
                        Operation::Update(due_id),
                        &folder,
                        &exe,
                        prefs,
                        proxy_port,
                    ));
                });
                publish(&view, true, &updater, &geo_state);
            }
            let sub_wait = if pending.is_some() {
                Some(Duration::from_millis(100))
            } else {
                files.profiles.next_due_in(now_secs).map(|d| {
                    if d.is_zero() {
                        auto_retry
                            .values()
                            .map(|until| until.saturating_duration_since(now_inst))
                            .min()
                            .unwrap_or(Duration::from_secs(60))
                    } else {
                        d
                    }
                })
            };
            let msg = if let Some(value) = completed {
                pending = None;
                Message::Prepared(value)
            } else if let Some(value) = geo_completed {
                geo_pending = None;
                Message::GeoDataDone(value)
            } else if let Some(c) = core.as_mut() {
                match rx.recv_timeout(Duration::from_millis(200)) {
                    Ok(m) => m,
                    Err(RecvTimeoutError::Disconnected) => break,
                    Err(RecvTimeoutError::Timeout) => {
                        #[cfg(all(windows, not(test)))]
                        if session.guard_failed() {
                            let next = session.mode.with_system(false);
                            let error = session
                                .set(Some(c), next)
                                .err()
                                .unwrap_or("恢复进程已退出，已关闭系统代理。");
                            view.network = session.mode;
                            view.recovery = session.pending();
                            view.network_error = Some(error.into());
                            publish(&view, pending.is_some(), &updater, &geo_state);
                        }
                        match c.poll() {
                            Ok(Some(rate)) => {
                                view.rate = Some(rate);
                                publish(&view, pending.is_some(), &updater, &geo_state)
                            }
                            Ok(None) => {}
                            Err(e) => {
                                fetching = None;
                                delay = None;
                                let issue = session.release(core.as_ref()).err();
                                session.stopped();
                                core = None;
                                job = None;
                                view = Status::idle(&files);
                                view.error = Some(e.into());
                                view.network_error = issue.map(String::from);
                                view.recovery = session.pending();
                                publish(&view, pending.is_some(), &updater, &geo_state)
                            }
                        }
                        continue;
                    }
                }
            } else if let Some(wait) = [
                sub_wait,
                geo_pending.as_ref().map(|_| Duration::from_millis(100)),
                updater.wait(),
            ]
            .into_iter()
            .flatten()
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
            let mut resume = None;
            match msg {
                Message::Connections(token) => {
                    if let Some(c) = &core
                        && fetching.is_none()
                    {
                        let api = c.controller.clone();
                        let (tx, rx) = mpsc::channel();
                        fetching = Some(rx);
                        std::thread::spawn(move || {
                            let _ = tx.send((token, crate::connections::fetch(&api)));
                        });
                    }
                    continue;
                }
                Message::ReadRules => {
                    groups(crate::proxy::read_profile(&files.yaml, true));
                    continue;
                }
                Message::Bandwidth(Some((name, auto))) => {
                    if job.is_some() {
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
                                job = Some(j);
                                view.bandwidth.running = true;
                                view.bandwidth.message = "准备独立下载测速…".into();
                            }
                            Err(e) => view.bandwidth.message = e.into(),
                        }
                    }
                }
                Message::Bandwidth(None) => {
                    if job.take().is_some() {
                        view.bandwidth.running = false;
                        view.bandwidth.message = "已取消，未切换节点。".into();
                    }
                }
                Message::Network(next) => {
                    view.network_error = session.set(core.as_ref(), next).err().map(String::from);
                }
                Message::Proxy(req) => {
                    use crate::proxy::Request;
                    if let Some(c) = core.as_mut() {
                        if matches!(req, Request::Delay(_)) {
                            if delay.is_some() {
                                groups(Err("测速正在进行。".into()));
                                continue;
                            }
                            let controller = c.controller.clone();
                            let mut mode = c.mode.clone();
                            let (tx, rx) = mpsc::channel();
                            delay = Some(rx);
                            std::thread::spawn(move || {
                                let _ = tx.send(controller.apply(req, &mut mode));
                            });
                        } else {
                            let reply = c.controller.apply(req, &mut c.mode);
                            if view.mode != c.mode {
                                view.mode = c.mode.clone();
                                publish(&view, pending.is_some(), &updater, &geo_state);
                            }
                            groups(reply);
                        }
                    } else if matches!(req, Request::Refresh) {
                        groups(crate::proxy::preview(&files.yaml));
                    } else {
                        groups(Err("请先启动代理服务。".into()))
                    }
                    continue;
                }
                Message::Quit => break,
                #[cfg(windows)]
                Message::Update(crate::updater::Action::Install) => {
                    if updater.install() {
                        break;
                    }
                }
                Message::Update(action) => updater.command(action),
                Message::UpdateGeoData => {
                    if geo_pending.is_some() {
                        continue;
                    }
                    geo_state = crate::geodata::inspect(&dir);
                    geo_state.busy = true;
                    geo_state.error = None;
                    geo_state.message = Some("正在从 MetaCubeX 下载最新 GeoSite.dat 与 Country.mmdb…".into());
                    let folder = dir.clone();
                    let proxy_port = core.as_ref().and_then(|c| c.http_port);
                    let (send, receive) = mpsc::channel();
                    geo_pending = Some(receive);
                    std::thread::spawn(move || {
                        let _ = send.send(crate::geodata::update(&folder, proxy_port));
                    });
                }
                Message::GeoDataDone(result) => {
                    geo_state = crate::geodata::inspect(&dir);
                    match result {
                        Ok(_) => {
                            geo_state.message = Some("地理规则数据已更新至最新版。".into());
                            geo_state.error = None;
                            if core.is_some() {
                                let active = session.mode;
                                if session.release(core.as_ref()).is_ok() {
                                    resume = Some(active);
                                    let previous_mode = view.mode.clone();
                                    fetching = None;
                                    delay = None;
                                    job = None;
                                    drop(core.take());
                                    if let Ok(c) = verify_core(&files.exe).and_then(|_| {
                                        Core::start_with_mode(&files, &dir, Some(&previous_mode))
                                    }) {
                                        view = Status::running(&files, &c);
                                        core = Some(c);
                                        geo_state.message =
                                            Some("地理规则数据已更新并重启内核生效。".into());
                                    }
                                }
                            }
                        }
                        Err(e) => {
                            geo_state.message = None;
                            geo_state.error = Some(e);
                        }
                    }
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
                    let catalog = files.profiles.clone();
                    let exe = files.exe.clone();
                    let folder = dir.clone();
                    let prefs = files.prefs;
                    let proxy_port = core.as_ref().and_then(|c| c.http_port);
                    let (send, receive) = mpsc::channel();
                    pending = Some(receive);
                    view.library.result = None;
                    std::thread::spawn(move || {
                        let _ =
                            send.send(catalog.apply_with_proxy(op, &folder, &exe, prefs, proxy_port));
                    });
                }
                Message::Prepared(Err(e)) => {
                    if let Some(id) = auto_updating.take() {
                        auto_retry.insert(id, std::time::Instant::now() + Duration::from_secs(300));
                    }
                    view.library.result = Some(Err(e.into()))
                }
                Message::Prepared(Ok(_)) | Message::Set(_) => {
                    let mut next = files.clone();
                    let subscription = matches!(msg, Message::Prepared(_));
                    let was_auto = subscription.then(|| auto_updating.take()).flatten();
                    match msg {
                        Message::Prepared(Ok(profiles)) => {
                            next.yaml = profiles.current();
                            next.profiles = profiles;
                            if core.is_some() && next.yaml.as_os_str().is_empty() {
                                view.library.result =
                                    Some(Err("请先停止服务再移除最后一个订阅。".into()));
                                publish(&view, false, &updater, &geo_state);
                                continue;
                            }
                        }
                        Message::Set(change) => next.prefs.apply(change),
                        _ => unreachable!(),
                    }
                    let old = files.profiles.clone();
                    let candidate = next.profiles.clone();
                    let mut saved = false;
                    let routing = files.profiles.routes() != next.profiles.routes()
                        && files.yaml == next.yaml;
                    let action = if routing {
                        "应用分流"
                    } else if subscription {
                        "订阅变更"
                    } else {
                        "配置修改"
                    };
                    if core.is_some()
                        && (files.prefs.core_changed(&next.prefs)
                            || files.yaml != next.yaml
                            || routing)
                    {
                        if let Err(e) = verify_core(&next.exe) {
                            if subscription {
                                candidate.cleanup(&files, &dir);
                                view.library.result = Some(Err(e.into()));
                            } else {
                                view.error = Some(e.into());
                            }
                            publish(&view, pending.is_some(), &updater, &geo_state);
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
                            publish(&view, pending.is_some(), &updater, &geo_state);
                            continue;
                        }
                        resume = Some(active);
                        let previous_mode = view.mode.clone();
                        job = None;
                        view = Status::idle(&next);
                        view.phase = "starting".into();
                        publish(&view, subscription || pending.is_some(), &updater, &geo_state);
                        fetching = None;
                        delay = None;
                        drop(core.take());
                        let result = Core::start_with_mode(
                            &next,
                            &dir,
                            routing.then_some(previous_mode.as_str()),
                        )
                        .and_then(|c| {
                            persist(&path, &next).map_err(|_| "无法保存设置。")?;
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
                                job = None;
                                view = Status::idle(&files);
                                match verify_core(&files.exe).and_then(|_| {
                                    Core::start_with_mode(&files, &dir, Some(&previous_mode))
                                }) {
                                    Ok(c) => {
                                        view = Status::running(&files, &c);
                                        core = Some(c);
                                        view.error =
                                            Some(format!("{action}失败，已恢复原设置。{e}"));
                                    }
                                    Err(reason) => {
                                        view.error = Some(format!(
                                            "{action}失败，原设置已保留，恢复运行失败。{reason}"
                                        ))
                                    }
                                }
                            }
                        }
                    } else if persist(&path, &next).is_ok() {
                        saved = true;
                        files = next;
                        view.prefs = files.prefs;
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
                    if subscription {
                        if saved && let Some(id) = was_auto {
                            auto_retry.remove(&id);
                        }
                        view.library.result = Some(if saved {
                            old.cleanup(&files, &dir);
                            Ok(if routing {
                                "应用分流已保存"
                            } else if was_auto.is_some() {
                                "订阅已自动更新"
                            } else {
                                "订阅已保存"
                            }
                            .into())
                        } else {
                            candidate.cleanup(&files, &dir);
                            Err(view
                                .error
                                .clone()
                                .unwrap_or_else(|| "无法保存订阅，请检查目录权限。".into()))
                        });
                    }
                }
                Message::Run(Action::Stop) => {
                    let issue = session.release(core.as_ref()).err();
                    session.stopped();
                    fetching = None;
                    delay = None;
                    core = None;
                    job = None;
                    view = Status::idle(&files);
                    view.network_error = issue.map(String::from);
                }
                Message::Run(Action::Start) if core.is_some() => continue,
                Message::Run(Action::Startup)
                    if core.is_some() || !view.available || view.yaml.is_empty() =>
                {
                    continue;
                }
                Message::Run(action @ (Action::Start | Action::Restart | Action::Startup)) => {
                    let active = session.mode;
                    if let Err(e) = session.release(core.as_ref()) {
                        view.network_error = Some(e.into());
                        view.network = session.mode;
                        view.recovery = session.pending();
                        publish(&view, pending.is_some(), &updater, &geo_state);
                        continue;
                    }
                    let startup_error = view.network_error.take();
                    resume = Some(active);
                    fetching = None;
                    delay = None;
                    core = None;
                    job = None;
                    view = Status::idle(&files);
                    view.phase = "starting".into();
                    publish(&view, pending.is_some(), &updater, &geo_state);
                    match verify_core(&files.exe).and_then(|_| Core::start(&files, &dir)) {
                        Ok(c) => {
                            geo_state = crate::geodata::inspect(&dir);
                            view = Status::running(&files, &c);
                            if matches!(action, Action::Startup) {
                                view.network_error = startup_error;
                                if cfg!(windows)
                                    && files.prefs.startup_proxy
                                    && !session.pending()
                                    && view.network_error.is_none()
                                {
                                    view.network_error =
                                        session.startup(&c).err().map(String::from);
                                }
                            }
                            core = Some(c)
                        }
                        Err(e) => {
                            view.phase = "idle".into();
                            view.error = Some(e.into())
                        }
                    }
                }
            }
            if let Some(active) = resume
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
            publish(&view, pending.is_some(), &updater, &geo_state)
        }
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
    fn settings_survive_service_restart() {
        let dir = tempfile::tempdir().unwrap();
        let open = || {
            let (tx, rx) = mpsc::channel();
            let service = start(
                dir.path().into(),
                move |s| tx.send(s).unwrap(),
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
            Change::AllowLan(true),
            Change::Ipv6(Some(true)),
            Change::CustomDns(false),
            Change::Providers(false),
            Change::Listeners(false),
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
            move || done.send(()).unwrap(),
        );
        let recv = || rx.recv_timeout(Duration::from_secs(25)).unwrap();
        let change = |msg| {
            service.send(msg).unwrap();
            while recv().phase != "starting" {}
            let result = recv();
            assert_eq!(result.phase, "running", "{:?}", result.error);
            result
        };
        assert_eq!(recv().phase, "idle");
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
