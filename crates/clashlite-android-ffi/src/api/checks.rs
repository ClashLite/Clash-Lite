//! Foreground reachability tests. Clients can select only the shared built-in
//! targets. Never retry a proxy request directly if the tunnel disappears.
use super::{Message, Phase, Result, Status, projected_page, send};
use clashlite::{
    bandwidth::Review,
    ipinfo::Route,
    probes::{self, MEDIA, SITES},
    proxy::{Group, Snapshot},
    session,
};
use serde_json::{Value, json};
use std::sync::{
    Arc, LazyLock, Mutex,
    atomic::{AtomicBool, Ordering},
};

const COUNT: usize = SITES.len() + MEDIA.len();
// The caller never supplies an address or a port. Only these fixed site probes
// can explicitly opt out of the active route. Media still requires the core.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize, serde::Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum SiteRoute {
    #[default]
    Auto,
    Direct,
    Proxy,
}

impl SiteRoute {
    fn resolve(self, active: Option<Route>, proxy: Option<Route>) -> Option<Route> {
        active?;
        match self {
            Self::Auto => active,
            Self::Direct => Some(Route::Local),
            Self::Proxy => proxy,
        }
    }
}

#[derive(Default)]
struct Run {
    route: SiteRoute,
    key: Option<String>,
    cancel: Arc<AtomicBool>,
    pending: [bool; COUNT],
    rows: [Value; COUNT],
    workers: usize,
}

impl Run {
    fn reset(&mut self, key: Option<String>) {
        self.cancel.store(true, Ordering::Release);
        *self = Self {
            key,
            workers: self.workers,
            ..Self::default()
        };
    }
    fn sync(&mut self, key: Option<String>, route: SiteRoute) {
        if self.key != key {
            self.reset(key);
        }
        if self.route != route {
            // A change between site paths never invalidates a media-only test.
            if self.pending[..SITES.len()].iter().any(|busy| *busy) {
                self.stop();
            }
            self.rows[..SITES.len()].fill(Value::Null);
            self.route = route;
        }
    }
    fn begin(&mut self, indices: &[usize]) -> Result<Arc<AtomicBool>> {
        if self.key.is_none() {
            return Err("offline");
        }
        if indices.is_empty() || indices.len() > SITES.len() {
            return Err("invalid");
        }
        if self.workers != 0 {
            return Err("busy");
        }
        let mut pending = [false; COUNT];
        for &idx in indices {
            if idx >= COUNT || pending[idx] {
                return Err("invalid");
            }
            pending[idx] = true;
        }
        self.pending = pending;
        for &i in indices {
            self.rows[i] = Value::Null;
        }
        self.workers = indices.len().min(4);
        Ok(self.cancel.clone())
    }
    fn complete(&mut self, token: &Arc<AtomicBool>, idx: usize, result: Value) {
        if !Arc::ptr_eq(&self.cancel, token) || token.load(Ordering::Acquire) {
            return;
        }
        self.pending[idx] = false;
        self.rows[idx] = result;
    }
    fn stop(&mut self) {
        self.cancel.store(true, Ordering::Release);
        self.cancel = Arc::default();
        self.pending.fill(false);
    }
    fn view(&self, route: Option<Route>, media: bool) -> Value {
        let rows: Vec<_> = SITES
            .iter()
            .chain(MEDIA.iter())
            .enumerate()
            .map(|(index, (name, host))| {
                json!({"index":index,"name":name,"host":host,"busy":self.pending[index],
                "media":index>=SITES.len(),"result":self.rows[index]})
            })
            .collect();
        json!({"rows":rows,"route":self.route,"busy":self.workers>0,"available":route.is_some(),
            "proxy":matches!(route,Some(Route::Proxy(_))),"media":media})
    }
}

static CHECKS: LazyLock<Mutex<Run>> = LazyLock::new(Mutex::default);
pub(super) fn current(s: &Status, network: u64) -> (Option<String>, Option<Route>, Option<Route>) {
    let route = Route::current(s).filter(|r| {
        network != 0 && !s.tun_authorizing && !s.proxy_authorizing && *r != Route::Proxy(0)
    });
    let media = route
        .and(s.http_port)
        .filter(|port| *port > 0 && s.phase == Phase::Running)
        .map(Route::Proxy);
    let key = route
        .and_then(|_| crate::exit::route_key(s, network))
        .map(|v| {
            let exit = session::groups()
                .as_deref()
                .and_then(|snap| super::selected_exit(snap, s.mode));
            format!(
                "{v}|{media:?}|{:?}|{exit:?}|{}|{}",
                s.mode, s.started_at, s.core_generation
            )
        });
    (key, route, media)
}

pub(super) fn status(s: &Status, network: u64, choice: SiteRoute) -> Value {
    let (key, active, media) = current(s, network);
    let mut run = CHECKS.lock().expect("checks");
    run.sync(key, choice);
    run.view(choice.resolve(active, media), media.is_some())
}

fn checked_route(
    s: &Status,
    network: u64,
    choice: SiteRoute,
    indices: &[usize],
    expect_proxy: Option<bool>,
) -> Result<(Option<String>, Route, Option<Route>)> {
    let (key, active, media) = current(s, network);
    let route = choice.resolve(active, media).ok_or("offline")?;
    if indices.iter().any(|&i| i >= SITES.len()) && media.is_none() {
        return Err("offline");
    }
    // A tap on “follow” reviewed while the VPN was active must not turn into
    // a direct request if the tunnel disappears before the command arrives.
    if indices.iter().any(|&i| i < SITES.len())
        && expect_proxy.is_some_and(|expected| expected != matches!(route, Route::Proxy(_)))
    {
        return Err("stale");
    }
    Ok((key, route, media))
}

pub(super) fn start(
    s: &Status,
    network: u64,
    indices: Vec<usize>,
    choice: SiteRoute,
    expect_proxy: Option<bool>,
) -> Result<Value> {
    let (key, route, media) = checked_route(s, network, choice, &indices, expect_proxy)?;
    let mut run = CHECKS.lock().expect("checks");
    run.sync(key, choice);
    let token = run.begin(&indices)?;
    let workers = run.workers;
    for index in 0..workers {
        let token = token.clone();
        let ids = indices.clone();
        std::thread::spawn(move || {
            for &id in ids.iter().skip(index).step_by(workers) {
                if token.load(Ordering::Acquire) {
                    break;
                }
                let (host, transport, follow) = if id < SITES.len() {
                    (SITES[id].1, route, None)
                } else {
                    let host = MEDIA[id - SITES.len()].1;
                    (host, media.expect("checked proxy"), Some(host))
                };
                let sample =
                    probes::request(&format!("https://{host}/"), transport, follow, &token);
                let result = match sample {
                    Ok((m, locale)) => {
                        let label = if follow.is_none() {
                            None
                        } else if let Some(region) = locale
                            && (200..300).contains(&m.code)
                        {
                            Some(clashlite::i18n::t().probes.reachable_region(region))
                        } else {
                            Some(probes::media_status(m.code).to_owned())
                        };
                        json!({"code":m.code,"ms":m.ms,"label":label})
                    }
                    Err(message) => json!({"error":message}),
                };
                CHECKS.lock().expect("checks").complete(&token, id, result);
            }
            let mut run = CHECKS.lock().expect("checks");
            run.workers = run.workers.saturating_sub(1);
        });
    }
    Ok(run.view(Some(route), media.is_some()))
}

pub(super) fn cancel() {
    CHECKS.lock().expect("checks").stop();
}

#[cfg(any(target_os = "android", test))]
pub(crate) fn release() {
    CHECKS.lock().expect("checks").reset(None);
}

fn shown_group<'a>(s: &Status, snapshot: Option<&'a Snapshot>, name: &str) -> Option<&'a Group> {
    if s.mode == clashlite::proxy::ProxyMode::Direct {
        return None;
    }
    snapshot?
        .groups
        .iter()
        .find(|g| g.name == name && g.shown(s.mode) && !g.members.is_empty())
}
pub(super) fn bandwidth(s: &Status, name: &str, offset: usize) -> Value {
    let snapshot = session::groups();
    let group = shown_group(s, snapshot.as_deref(), name);
    let report = &s.bandwidth;
    let matched = group.is_some_and(|g| report.matches(s, g));
    let mut rows = if matched {
        report.rates.iter().collect::<Vec<_>>()
    } else {
        Vec::new()
    };
    rows.sort_by(|(a, x), (b, y)| y.cmp(x).then_with(|| a.cmp(b)));
    let mut data = projected_page(
        rows.into_iter(),
        offset,
        |(n, v)| json!({"node":n,"rate":v,"label":clashlite::bandwidth::speed(*v)}),
    );
    let count = group.map(|g| g.members.len()).unwrap_or(0);
    data["estimate"] = (count as u64 * clashlite::bandwidth::SIZE).into();
    data["members"] = count.into();
    data["key"] = group
        .zip(snapshot.as_deref())
        .map(|(g, snap)| Review::new(s, g, snap).key())
        .into();
    data["group"] = group.map(|g| g.name.as_str()).into();
    data["active"] = s
        .library
        .cards
        .iter()
        .find(|c| c.active)
        .map(|c| c.id.to_string())
        .into();
    data["mode"] = s.mode.as_str().into();
    data["core_generation"] = s.core_generation.into();
    data["selectable"] = group.is_some_and(Group::selectable).into();
    data["running"] = report.running.into();
    data["message"] = if matched {
        report.message.clone().into()
    } else {
        Value::Null
    };
    data
}

fn valid(
    s: &Status,
    snapshot: Option<&Snapshot>,
    name: &str,
    auto: bool,
    confirmed: bool,
    key: &str,
) -> Result<Review> {
    if !confirmed {
        return Err("invalid");
    }
    if s.phase != Phase::Running || s.tun_authorizing || s.proxy_authorizing || s.recovery {
        return Err("offline");
    }
    if s.testing() || s.library.busy || CHECKS.lock().expect("checks").workers > 0 {
        return Err("busy");
    }
    let g = shown_group(s, snapshot, name).ok_or("stale")?;
    if !g.selectable() && auto {
        return Err("invalid");
    }
    let review = Review::new(s, g, snapshot.ok_or("stale")?);
    if review.key() != key {
        return Err("stale");
    }
    Ok(review)
}
pub(super) fn begin_bandwidth(
    s: &Status,
    name: String,
    auto: bool,
    confirmed: bool,
    key: &str,
) -> Result<Value> {
    let review = valid(s, session::groups().as_deref(), &name, auto, confirmed, key)?;
    Ok(send(Message::ReviewedBandwidth(name, auto, review)))
}
#[cfg(test)]
mod tests;
