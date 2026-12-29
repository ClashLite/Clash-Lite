//! Small, explicit IPC surface. Never serialize the service Status or accept raw service messages.
use clashlite::{
    commands, network,
    preferences::Page,
    proxy::{ProxyMode, Request},
    service::{Action, Message, Phase, Status},
    session, smart,
    subscriptions::{Card, Operation},
};
use serde::Deserialize;
use serde_json::{Value, json};

type Result<T> = std::result::Result<T, &'static str>;
const LIMIT: usize = 64 * 1024;
const PAGE_SIZE: usize = 48;

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Call {
    Status {},
    StartExit {},
    ExitResult {
        token: u64,
        chinese: bool,
        reveal: bool,
    },
    ClearExit {},
    Logs {
        core: bool,
        level: Option<String>,
        search: String,
        offset: usize,
    },
    Diagnostic {},
    StopCore {},
    Port {
        value: Option<std::num::NonZeroU16>,
    },
    #[cfg(target_os = "android")]
    Vault {
        enabled: bool,
    },
    GeoInterval {
        days: u8,
    },
    ProbeOptions {},
    Probe {
        target: clashlite::proxy::ProbeTarget,
        timeout: u16,
    },
    Connections {
        search: String,
        #[serde(default)]
        route: usize,
        offset: usize,
    },
    CloseAll {
        profile: String,
        confirmed: bool,
    },
    RuleForConnection {
        profile: String,
        id: String,
    },
    CloseConnection {
        id: String,
    },
    Dns {},
    SaveDns {
        custom: bool,
        nameserver: String,
        fallback: String,
    },
    Ipv6 {
        enabled: bool,
    },
    Profiles {
        offset: usize,
    },
    Providers {
        id: String,
        offset: usize,
    },
    ReloadProviders {
        id: String,
    },
    UpdateProvider {
        id: String,
        kind: clashlite::proxy::ProviderKind,
        name: String,
    },
    Nodes {
        group: String,
        #[serde(default)]
        sort: bool,
        #[serde(default)]
        hide: bool,
        #[serde(default)]
        pinned: bool,
        search: String,
        offset: usize,
    },
    Open {
        page: Page,
    },
    Import {
        text: String,
    },
    ProfileHistory {
        id: String,
    },
    RestoreVersion {
        id: String,
        version: String,
    },
    CopyProfile {
        id: String,
        version: Option<String>,
        name: String,
    },
    UndoRemove {
        removed: String,
    },
    DismissRemoval {
        removed: String,
    },
    RevealLink {
        id: String,
    },
    SelectProfile {
        id: String,
    },
    Rename {
        id: String,
        name: String,
    },
    Remove {
        id: String,
    },
    Update {
        id: String,
    },
    SetInterval {
        id: String,
        minutes: Option<u32>,
    },
    Merge {
        name: String,
        ids: Vec<String>,
    },
    UpdateMany {
        ids: Vec<String>,
    },
    RetryFailed {},
    UpdateAll {},
    CancelUpdates {},
    Connect {},
    Stop {},
    Refresh {},
    Select {
        group: String,
        node: String,
    },
    Delay {
        group: String,
    },
    DelayNode {
        node: String,
    },
    CancelDelay {},
    Mode {
        mode: ProxyMode,
    },
    Rules {
        id: String,
    },
    Targets {
        id: String,
        offset: usize,
        search: String,
    },
    Overrides {
        id: String,
        app: bool,
        offset: usize,
        search: String,
    },
    Route {
        id: String,
        app: bool,
        value: String,
        target: Option<String>,
    },
    Smart {
        id: String,
        settings: Option<smart::Settings>,
    },
    #[cfg(target_os = "android")]
    ImportFile {
        file: String,
    },
    #[cfg(target_os = "android")]
    DecodeImage {
        file: String,
    },
    #[cfg(target_os = "android")]
    AppStatus {
        package: String,
    },
    #[cfg(target_os = "android")]
    Apps {
        selected: Option<Vec<String>>,
        search: String,
        system: bool,
        refresh: bool,
        offset: usize,
    },
    #[cfg(target_os = "android")]
    Vpn {},
    #[cfg(target_os = "android")]
    SaveVpn {
        enabled: bool,
        include: bool,
        packages: Vec<String>,
        mtu: u16,
    },
}

pub(super) fn card<'a>(status: &'a Status, id: &str) -> Result<&'a Card> {
    let key: u64 = id.parse().map_err(|_| "profile")?;
    status
        .library
        .cards
        .iter()
        .find(|c| c.id == key)
        .ok_or("profile")
}

fn vault_enabled(status: &Status) -> bool {
    #[cfg(unix)]
    return status.prefs.vault.is_some();
    #[cfg(not(unix))]
    {
        let _ = status;
        false
    }
}

fn can_stop_local_core(s: &Status) -> bool {
    s.phase == Phase::Running
        && !s.network.active()
        && !s.tun_authorizing
        && !s.proxy_authorizing
        && !s.recovery
        && !s.library.busy
        && s.delay_group.is_none()
        && s.delay_node.is_none()
}

// Validate before acknowledging the command. Otherwise Compose would discard
// the user's draft before the asynchronous service can report an invalid host.
fn site_key(value: String, deleting: bool) -> Result<String> {
    if deleting {
        // Legacy entries may predate normalization. They must remain removable.
        return Ok(value);
    }
    clashlite::routing::domain(&value).ok_or("invalid_domain")
}

fn require_active(s: &Status, id: &str) -> Result<()> {
    if s.phase != Phase::Running {
        return Err("offline");
    }
    if !card(s, id)?.active {
        return Err("profile");
    }
    Ok(())
}

fn provider_page(list: &[clashlite::proxy::Provider], offset: usize) -> Value {
    let mut result = page(list.iter(), offset);
    result["empty"] = list
        .iter()
        .filter(|p| p.vehicle == "HTTP" && p.count == 0)
        .count()
        .into();
    result
}

// A failed or fully filtered feed yields a reserved pseudo-node in Concord.
// A user node with the same name but a real protocol must stay selectable.
fn placeholder(s: &clashlite::proxy::Snapshot, name: &str) -> bool {
    name == "COMPATIBLE" && s.nodes.get(name).is_some_and(|n| n.kind == "Compatible")
}

pub(super) fn primary(
    s: &clashlite::proxy::Snapshot,
    mode: ProxyMode,
) -> Option<&clashlite::proxy::Group> {
    use clashlite::proxy::GLOBAL;
    let visible = |g: &&clashlite::proxy::Group| g.shown(mode) && g.selectable();
    match mode {
        ProxyMode::Direct => None,
        ProxyMode::Global => s.groups.iter().find(|g| g.name == GLOBAL && visible(g)),
        ProxyMode::Rule => s.groups.iter().find(visible),
    }
    .filter(|g| !placeholder(s, &g.now))
}

pub(super) fn selected_exit(
    snapshot: &clashlite::proxy::Snapshot,
    mode: ProxyMode,
) -> Option<String> {
    let first = match mode {
        ProxyMode::Global => primary(snapshot, mode),
        ProxyMode::Rule => {
            primary(snapshot, mode).or_else(|| snapshot.groups.iter().find(|g| g.shown(mode)))
        }
        ProxyMode::Direct => None,
    }?;
    group_exit(snapshot, first)
}

fn group_exit(
    snapshot: &clashlite::proxy::Snapshot,
    group: &clashlite::proxy::Group,
) -> Option<String> {
    let (_, name) = clashlite::proxy::resolve_exit(snapshot, group)?;
    (!placeholder(snapshot, &name)).then_some(name)
}

// Carry the same one-shot event as desktop. Only Compose decides how to display it.
fn put_notice(summary: &mut Value, event: Option<(session::ToastLevel, String)>) {
    if let Some((level, text)) = event {
        summary["notice"] = text.into();
        summary["notice_level"] = level.as_u8().into();
    }
}

fn overview(s: &Status, groups: Option<&clashlite::proxy::Snapshot>) -> Value {
    let active = s.library.cards.iter().find(|p| p.active);
    let group = groups.and_then(|snapshot| primary(snapshot, s.mode));
    let node = groups.and_then(|snapshot| selected_exit(snapshot, s.mode));
    let region = node.as_deref().and_then(|name| {
        let kind = groups
            .and_then(|snap| snap.nodes.get(name))
            .map(|n| n.kind.as_str());
        clashlite::regions::node_region(name, kind)
    });
    json!({
        "phase":s.phase, "connected":s.network.tun(), "authorizing":s.tun_authorizing,
        "can_stop_core":can_stop_local_core(s), "can_start_core":commands::can_start(s),
        "busy":s.library.busy, "mode":s.mode, "rate":s.rate,
        "group":group.map(|g| &g.name), "node":node, "region":region, "started":s.proxy_started_at,
        "today":s.traffic.today, "month":s.traffic.month,
        "days":s.traffic.days.iter().rev().take(30).map(|(_,up,down)| up.saturating_add(*down)).collect::<Vec<_>>(),
        "active":active.map(|c|c.id.to_string()), "profile":active.map(|c|&c.name),
        "count":s.library.cards.len(), "testing":s.delay_group.is_some()||s.delay_node.is_some(),
        "error":s.network_error.as_ref().or(s.error.as_ref()),
        "port":s.http_port, "version":s.version,"ipv6":s.prefs.ipv6,
        "port_locked":s.mobile_port_locked(), "saved_port":s.prefs.mixed_port,
        "save_failed":s.save_failed, "vault":vault_enabled(s),
        "custom_dns": s.dns.custom, "testing_node":s.delay_node,
        "geo_days":s.prefs.geo_days, "probe":s.prefs.probe_target, "timeout":s.prefs.probe_timeout_ms,
    })
}

fn nodes(
    snapshot: &clashlite::proxy::Snapshot,
    group: &str,
    search: &str,
    offset: usize,
    sort: bool,
    hide: bool,
    pinned: bool,
) -> Result<Value> {
    let groups = snapshot
        .groups
        .iter()
        .filter(|g| g.shown(snapshot.mode))
        .collect::<Vec<_>>();
    let current = groups
        .iter()
        .find(|g| g.name == group)
        .or_else(|| groups.first());
    let Some(current) = current else {
        return Ok(json!({"groups":[],"count":0,"rows":[]}));
    };
    let empty = current.members.iter().all(|n| placeholder(snapshot, n));
    let query = search.trim().to_lowercase();
    let delay = |name: &String| snapshot.nodes.get(name).and_then(|node| node.delay);
    let mut names: Vec<_> = current
        .members
        .iter()
        .filter(|name| {
            !placeholder(snapshot, name)
                && (!hide || delay(name) != Some(0))
                && (query.is_empty() || name.to_lowercase().contains(&query))
        })
        .collect();
    if sort {
        names.sort_by_key(|name| delay(name).filter(|d| *d > 0).unwrap_or(u64::MAX));
    }
    // Home displays a bounded page, so pin the selection before slicing.
    if pinned && let Some(pos) = names.iter().position(|name| **name == current.now) {
        names[..=pos].rotate_right(1);
    }
    let count = names.len();
    let rows = names
        .into_iter()
        .skip(offset)
        .take(PAGE_SIZE)
        .map(|name| {
            let node = snapshot.nodes.get(name);
            json!({"name":name,"delay":node.and_then(|v|v.delay),
            "kind":node.map(|v| &v.kind), "selected":current.now==*name,
            "region":clashlite::regions::node_region(name,node.map(|v|v.kind.as_str()))})
        })
        .collect::<Vec<_>>();
    // A selector can point at another group. Keep its choice for selection
    // acknowledgements, and show the same resolved exit as the overview.
    Ok(
        json!({"group":current.name,"empty":empty,"exit":group_exit(snapshot, current),
        "current":(!placeholder(snapshot, &current.now)).then_some(&current.now),"selectable":current.selectable() && !empty,
        "groups":groups.iter().map(|g|json!({"name":g.name,"kind":g.kind})).collect::<Vec<_>>(),
        "count":count,"rows":rows}),
    )
}

// Only encode the requested slice. A large subscription may have thousands of
// targets, and a single oversized reply would otherwise make the rules page unusable.
fn page<T: serde::Serialize>(items: impl Iterator<Item = T>, offset: usize) -> Value {
    projected_page(items, offset, |v| json!(v))
}

fn projected_page<T>(
    items: impl Iterator<Item = T>,
    offset: usize,
    project: impl Fn(T) -> Value,
) -> Value {
    let mut rows = Vec::new();
    let mut bytes = 0;
    let mut count = 0;
    let mut full = false;
    for item in items {
        count += 1;
        if count <= offset || full {
            continue;
        }
        let item = project(item);
        bytes += item.to_string().len() + 1;
        if !rows.is_empty() && bytes > LIMIT - 2048 {
            full = true;
            continue;
        }
        rows.push(item);
        full = rows.len() >= PAGE_SIZE;
    }
    json!({"rows":rows, "count":count})
}

fn target_page(
    routes: &clashlite::routing::Routes,
    available: &[(String, bool)],
    query: &str,
    offset: usize,
) -> Value {
    let mut seen = std::collections::HashSet::new();
    let q = query.trim().to_lowercase();
    let choices = available
        .iter()
        .map(|(name, _)| name)
        .chain(routes.groups.iter().map(|g| &g.name))
        .chain(routes.chains.iter().map(|c| &c.name))
        .filter(|name| {
            !matches!(name.as_str(), "DIRECT" | "REJECT" | "REJECT-DROP" | "PASS")
                && (q.is_empty() || name.to_lowercase().contains(&q))
                && seen.insert(name.as_str())
        });
    page(choices, offset)
}

fn override_page(
    rules: &std::collections::BTreeMap<String, String>,
    query: &str,
    offset: usize,
) -> Value {
    let q = query.trim().to_lowercase();
    let matches = rules
        .iter()
        .filter(|(key, _)| q.is_empty() || key.to_lowercase().contains(&q));
    page(matches, offset)
}

fn send(msg: Message) -> Value {
    session::send(msg);
    json!({"accepted":true})
}

#[cfg(target_os = "android")]
fn picked_file(file: &str) -> Result<std::path::PathBuf> {
    use clashlite::platform::android;
    let dir = android::data_dir().ok_or("storage")?;
    let path = dir
        .parent()
        .ok_or("storage")?
        .join("cache/picked")
        .join(file);
    if path.file_name().and_then(|n| n.to_str()) != Some(file)
        || android::picked_document_name(&path, Some(dir)).is_none()
        || !path.is_file()
        || path.is_symlink()
    {
        return Err("invalid");
    }
    Ok(path)
}

fn dispatch(call: Call) -> Result<Value> {
    let s = session::status();
    let subscription = |op| {
        if s.library.busy {
            return Err("busy");
        }
        Ok(send(Message::Subscription(op)))
    };
    let proxy = |op| {
        if s.phase != Phase::Running {
            return Err("offline");
        }
        Ok(send(Message::Proxy(op)))
    };
    match call {
        Call::StartExit {} => super::exit::start(&s),
        Call::ExitResult {
            token,
            chinese,
            reveal,
        } => Ok(super::exit::read(&s, token, chinese, reveal)),
        Call::ClearExit {} => {
            super::exit::clear();
            Ok(json!({}))
        }
        Call::Status {} => {
            let mut summary = overview(&s, session::groups().as_deref());
            summary["rev"] = session::groups_rev().into();
            summary["providers_rev"] = session::providers_rev().into();
            summary["rules_rev"] = session::rules_rev().into();
            summary["results"] = session::library_results().into();
            put_notice(&mut summary, session::take_toast_event());
            Ok(summary)
        }
        Call::Logs {
            core,
            level,
            search,
            offset,
        } => {
            use clashlite::logs::matching_rows;
            let query = search.trim().to_lowercase();
            let level = level.as_deref();
            if level.is_some_and(|l| !matches!(l, "WARN" | "INFO" | "DEBUG" | "ERROR")) {
                return Err("invalid");
            }
            let row = |(ts, level, msg): (u64, &str, &str)| json!({"time":ts,"level":level,"message":msg.chars().take(600).collect::<String>()});
            if core {
                let logs = session::core_logs();
                let entries = logs
                    .iter()
                    .map(|e| (e.time, e.level.badge(), e.text.as_str()));
                Ok(projected_page(
                    matching_rows(entries, level, &query),
                    offset,
                    row,
                ))
            } else {
                let events = session::events();
                let entries = events
                    .iter()
                    .map(|(ts, lvl, msg)| (*ts, lvl.as_str(), msg.as_str()));
                Ok(projected_page(
                    matching_rows(entries, level, &query),
                    offset,
                    row,
                ))
            }
        }
        Call::Port { value } => {
            if s.mobile_port_locked() || s.library.busy {
                return Err("busy");
            }
            Ok(send(Message::Set(
                clashlite::preferences::Change::MixedPort(value),
            )))
        }
        Call::StopCore {} => {
            if !can_stop_local_core(&s) {
                return Err("busy");
            }
            Ok(send(Message::Run(Action::Stop)))
        }
        #[cfg(target_os = "android")]
        Call::Vault { enabled } => {
            if s.library.busy || enabled == vault_enabled(&s) {
                return Err("busy");
            }
            let key = if enabled {
                Some(
                    clashlite::subscriptions::vault::create(s.prefs.previous_vault)
                        .map_err(|_| "storage")?,
                )
            } else {
                None
            };
            Ok(send(Message::Set(clashlite::preferences::Change::Vault(
                key,
            ))))
        }
        Call::GeoInterval { days } => {
            if !matches!(days, 0 | 1 | 7 | 30) {
                return Err("invalid");
            }
            Ok(send(Message::Set(clashlite::preferences::Change::GeoDays(
                days,
            ))))
        }
        Call::ProbeOptions {} => Ok(json!({
            "targets":clashlite::proxy::ProbeTarget::ALL.map(|t|(t,t.label())),
            "timeouts":clashlite::proxy::PROBE_TIMEOUTS,
        })),
        Call::Probe { target, timeout } => {
            if !clashlite::proxy::PROBE_TIMEOUTS.contains(&timeout) {
                return Err("invalid");
            }
            Ok(send(Message::Set(clashlite::preferences::Change::Probe(
                target, timeout,
            ))))
        }
        Call::Diagnostic {} => {
            // Use the same category-only export as the shared core. No raw log or URL.
            let events = session::events();
            let logs = session::core_logs();
            let entries = events
                .iter()
                .take(150)
                .map(|(ts, lvl, msg)| (*ts, lvl.as_str(), msg.as_str(), false));
            let core = logs
                .iter()
                .take(150)
                .map(|e| (e.time, e.level.badge(), e.text.as_str(), true));
            Ok(json!({"text":clashlite::logs::diagnostic(&s, entries.chain(core))}))
        }
        Call::Connections {
            search,
            route,
            offset,
        } => {
            use clashlite::connections::{matches_flow, matches_route};
            if route > 2 {
                return Err("invalid");
            }
            let (flows, error) = session::flows();
            let query = search.trim().to_lowercase();
            let matches = flows.iter().filter(|f| {
                matches_route(f, route) && (query.is_empty() || matches_flow(f, &query))
            });
            let mut page = projected_page(matches, offset, |f| {
                json!({"id": f.id, "host":f.host, "network":f.network, "process":f.process,
                "chain":f.chain, "rule":f.rule, "down":f.down, "up":f.up,
                "down_rate":f.download_rate,"up_rate":f.upload_rate})
            });
            page["error"] = error.into();
            Ok(page)
        }
        Call::RuleForConnection { profile, id } => {
            let c = card(&s, &profile)?;
            if !c.active || id.is_empty() {
                return Err("invalid");
            }
            let (flows, _) = session::flows();
            let flow = flows.iter().find(|f| f.id == id).ok_or("invalid")?;
            let domain = clashlite::routing::domain(clashlite::connections::host_only(&flow.host));
            // Look up the owner only for an explicit edit. A shared UID is ambiguous.
            #[cfg(target_os = "android")]
            let app = clashlite::connections::flow_package(&flow.process, |name| {
                use clashlite::platform::android;
                android::package_identity(name) == Some(android::PackageIdentity::Unique)
            });
            #[cfg(not(target_os = "android"))]
            let app: Option<String> = None;
            if app.is_none() && domain.is_none() {
                return Err("no_target");
            }
            let mut choices = target_page(&c.routes, &session::route_targets(), "", 0);
            choices["site_target"] = json!(domain.as_ref().and_then(|d| c.routes.sites.get(d)));
            choices["app_target"] = json!(app.as_ref().and_then(|a| c.routes.apps.get(a)));
            choices["site"] = domain.into();
            choices["app"] = app.into();
            Ok(choices)
        }
        Call::CloseConnection { id } => {
            if s.phase != Phase::Running
                || id.is_empty()
                || !session::flows().0.iter().any(|f| f.id == id)
            {
                return Err("invalid");
            }
            session::send(Message::CloseConnections(Some(id)));
            Ok(send(Message::Connections(0)))
        }
        Call::CloseAll { profile, confirmed } => {
            if !confirmed
                || s.phase != Phase::Running
                || !card(&s, &profile)?.active
                || session::flows().0.is_empty()
            {
                return Err("invalid");
            }
            session::send(Message::CloseConnections(None));
            Ok(send(Message::Connections(0)))
        }
        Call::Dns {} => Ok(json!({
            "custom":s.dns.custom, "ipv6":s.prefs.ipv6,
            "nameserver":clashlite::dns::format_servers(&s.dns.nameserver),
            "fallback":clashlite::dns::format_servers(&s.dns.fallback)
        })),
        Call::SaveDns {
            custom,
            nameserver,
            fallback,
        } => {
            let mut dns = s.dns.clone();
            dns.custom = custom;
            if custom {
                dns.nameserver =
                    clashlite::dns::parse_servers(&nameserver).map_err(|_| "invalid")?;
                dns.fallback = clashlite::dns::parse_servers(&fallback).map_err(|_| "invalid")?;
                dns.validate().map_err(|_| "invalid")?;
            }
            Ok(send(Message::Dns(dns)))
        }
        Call::Ipv6 { enabled } => Ok(send(Message::Set(clashlite::preferences::Change::Ipv6(
            enabled,
        )))),
        Call::Profiles { offset } => {
            let batch = s.library.updates.as_ref();
            let mut page = projected_page(s.library.cards.iter(), offset, |c| {
                super::profiles::row(c, batch)
            });
            page["remote"] = s.library.cards.iter().filter(|c| c.remote).count().into();
            page["removed"] = json!(s.library.removed);
            page["batch"] = batch.is_some().into();
            page["cancelling"] = s.library.cancelling.into();
            page["refreshing"] = json!(s.library.refreshing.map(|id| id.to_string()));
            page["failed"] = batch.map_or(0, |b| b.failed.len()).into();
            Ok(page)
        }
        Call::Providers { id, offset } => {
            require_active(&s, &id)?;
            let providers = session::providers();
            let busy = session::provider_busy();
            let mut result = provider_page(
                providers.as_deref().map(Vec::as_slice).unwrap_or_default(),
                offset,
            );
            result["pending"] = providers.is_none().into();
            result["busy"] = busy.into();
            result["error"] = session::error().into();
            Ok(result)
        }
        Call::ReloadProviders { id } => {
            require_active(&s, &id)?;
            if session::provider_busy().is_some() {
                return Err("busy");
            }
            session::reload_providers();
            Ok(json!({}))
        }
        Call::UpdateProvider { id, kind, name } => {
            require_active(&s, &id)?;
            if session::provider_busy().is_some() || s.library.busy {
                return Err("busy");
            }
            let list = session::providers().ok_or("busy")?;
            if !list
                .iter()
                .any(|p| p.kind == kind && p.name == name && p.vehicle == "HTTP")
            {
                return Err("invalid");
            }
            session::update_provider(kind, name);
            Ok(json!({}))
        }
        Call::Nodes {
            group,
            sort,
            hide,
            pinned,
            search,
            offset,
        } => {
            let Some(snapshot) = session::groups() else {
                return Ok(json!({"rows":[],"groups":[],"count":0}));
            };
            nodes(&snapshot, &group, &search, offset, sort, hide, pinned)
        }
        Call::Open { page } => {
            if page != Page::Home {
                super::exit::clear();
            }
            session::set_page(page);
            if s.phase == Phase::Running {
                match page {
                    Page::Home | Page::Proxy | Page::Test => {
                        session::send(Message::Proxy(Request::Refresh))
                    }
                    Page::Links => session::send(Message::Connections(0)),
                    Page::Rules => session::send(Message::ReadRules),
                    _ => {}
                }
            }
            Ok(json!({}))
        }
        Call::Import { text } => {
            if s.library.busy {
                return Err("busy");
            }
            // Keep user input inside the text tag, including text that starts with file: or image:.
            let op = clashlite::subscriptions::shared_operation(
                &format!("text:{text}"),
                &session::data_dir(),
            )
            .map_err(|_| "invalid")?;
            subscription(op)
        }
        Call::RevealLink { id } => {
            // Links stay out of every snapshot. Read only for an explicit, short-lived reveal.
            let id = card(&s, &id)?.id;
            let link = super::profiles::query(|tx| Message::ReadLink(id, tx))?.ok_or("profile")?;
            Ok(json!({"link":link}))
        }
        Call::ProfileHistory { id } => {
            let id = card(&s, &id)?.id;
            Ok(super::profiles::versions(&super::profiles::history(id)?))
        }
        Call::RestoreVersion { id, version } => {
            let id = card(&s, &id)?.id;
            super::profiles::check_version(&super::profiles::history(id)?, &version)?;
            subscription(Operation::RestoreVersion { id, version })
        }
        Call::CopyProfile { id, version, name } => {
            let id = card(&s, &id)?.id;
            let name = super::profiles::copy_name(&name)?;
            let op = if let Some(version) = version {
                super::profiles::check_version(&super::profiles::history(id)?, &version)?;
                Operation::SaveVersionAs { id, version, name }
            } else {
                Operation::SaveLocalCopy { id, name }
            };
            subscription(op)
        }
        Call::UndoRemove { removed } => {
            if s.library.removed.as_deref() != Some(&removed) {
                return Err("profile");
            }
            subscription(Operation::UndoRemove)
        }
        Call::DismissRemoval { removed } => {
            if s.library.busy || s.library.removed.as_deref() != Some(&removed) {
                return Err("profile");
            }
            Ok(send(Message::DismissRemoval))
        }
        Call::SelectProfile { id } => subscription(Operation::Select(card(&s, &id)?.id)),
        Call::Remove { id } => subscription(Operation::Remove(card(&s, &id)?.id)),
        Call::Update { id } => subscription(Operation::Update(card(&s, &id)?.id)),
        Call::Rename { id, name } => {
            let c = card(&s, &id)?;
            subscription(super::profiles::edit(c, &name, c.interval)?)
        }
        Call::SetInterval { id, minutes } => {
            let c = card(&s, &id)?;
            if !c.remote {
                return Err("profile");
            }
            subscription(super::profiles::edit(c, &c.name, minutes)?)
        }
        Call::UpdateMany { ids } => {
            subscription(Operation::UpdateMany(super::profiles::ids(&s, ids, true)?))
        }
        Call::Merge { name, ids } => {
            if ids.len() < 2
                || name.trim().is_empty()
                || name.len() > 256
                || name.chars().any(char::is_control)
            {
                return Err("invalid");
            }
            subscription(Operation::Merge {
                name: name.trim().to_owned(),
                ids: super::profiles::ids(&s, ids, false)?,
            })
        }
        Call::RetryFailed {} => {
            let batch = s.library.updates.as_ref().ok_or("profile")?;
            let ids = batch.failed.iter().map(|(id, _)| id.to_string()).collect();
            subscription(Operation::UpdateMany(super::profiles::ids(&s, ids, true)?))
        }
        Call::UpdateAll {} => subscription(Operation::UpdateAll),
        Call::CancelUpdates {} => {
            if !s.library.busy || s.library.updates.is_none() || s.library.cancelling {
                return Err("busy");
            }
            Ok(send(Message::CancelUpdates))
        }
        Call::Connect {} => {
            if s.network.tun() || !commands::can_toggle(&s, "tun", false) {
                return Err("busy");
            }
            Ok(send(Message::Network(network::Mode::Tun)))
        }
        Call::Stop {} => Ok(send(Message::Network(network::Mode::Local))),
        Call::Refresh {} => {
            if s.phase == Phase::Idle && commands::can_start(&s) {
                Ok(send(Message::Run(Action::Start)))
            } else {
                proxy(Request::Refresh)
            }
        }
        Call::Select { group, node } => proxy(Request::Select(group, node)),
        Call::Delay { group } => proxy(Request::Delay(group)),
        Call::DelayNode { node } => proxy(Request::NodeDelay(node)),
        Call::CancelDelay {} => proxy(Request::CancelDelay),
        Call::Mode { mode } => proxy(Request::Mode(mode)),
        Call::Rules { id } => {
            let routes = &card(&s, &id)?.routes;
            let mut page = target_page(routes, &session::route_targets(), "", 0);
            page["smart"] = json!(routes.smart.as_ref().map(|a| &a.settings));
            Ok(page)
        }
        Call::Targets { id, offset, search } => {
            let routes = &card(&s, &id)?.routes;
            Ok(target_page(
                routes,
                &session::route_targets(),
                &search,
                offset,
            ))
        }
        Call::Overrides {
            id,
            app,
            offset,
            search,
        } => {
            let routes = &card(&s, &id)?.routes;
            let rules = if app { &routes.apps } else { &routes.sites };
            Ok(override_page(rules, &search, offset))
        }
        Call::Route {
            id,
            app,
            value,
            target,
        } => {
            let id = card(&s, &id)?.id;
            if app {
                #[cfg(target_os = "android")]
                if target.is_some() {
                    use clashlite::routing::AppWarning;
                    match catalog::warning(&value)? {
                        Some(AppWarning::Shared) => return Err("shared_uid"),
                        Some(AppWarning::Unknown) => return Err("missing_app"),
                        _ => {}
                    }
                }
                subscription(Operation::Route {
                    id,
                    process: value,
                    target,
                })
            } else {
                subscription(Operation::Site {
                    id,
                    host: site_key(value, target.is_none())?,
                    target,
                })
            }
        }
        Call::Smart { id, settings } => subscription(Operation::Smart {
            id: card(&s, &id)?.id,
            settings,
        }),
        #[cfg(target_os = "android")]
        Call::ImportFile { file } => {
            use clashlite::platform::android;
            let path = picked_file(&file)?;
            let result = if s.library.busy {
                Err("busy")
            } else {
                clashlite::subscriptions::shared_operation(
                    &format!("file:{}", path.display()),
                    &session::data_dir(),
                )
                .map_err(|_| "invalid")
                .and_then(|op| match op {
                    // A text attachment may contain a URL rather than local configuration.
                    // Show its address before starting any network request.
                    Operation::Import(clashlite::subscriptions::Source::Remote(url)) => {
                        Ok(json!({"text":url}))
                    }
                    other => subscription(other),
                })
            };
            if result.is_err() {
                android::discard_picked_document(&path);
            }
            result
        }
        #[cfg(target_os = "android")]
        Call::DecodeImage { file } => {
            let path = picked_file(&file)?;
            // Return only a checked draft. Decoding must not fetch or store a subscription.
            let payload = clashlite::qr::decode_staged(&path).map_err(|_| "qr")?;
            let text = match payload.into_operation().map_err(|_| "invalid")? {
                Operation::Import(clashlite::subscriptions::Source::Remote(url)) => url,
                Operation::Paste(links) => links,
                _ => return Err("invalid"),
            };
            Ok(json!({"text":text}))
        }
        #[cfg(target_os = "android")]
        Call::AppStatus { package } => {
            use clashlite::routing::AppWarning;
            let warning = catalog::warning(&package)?;
            Ok(json!({
                "warning":warning.map(AppWarning::message),
                "editable":matches!(warning, None | Some(AppWarning::Bypass))
            }))
        }
        #[cfg(target_os = "android")]
        Call::Apps {
            search,
            system,
            refresh,
            offset,
            selected,
        } => catalog::page(&search, system, refresh, offset, selected),
        #[cfg(target_os = "android")]
        Call::Vpn {} => {
            use clashlite::platform::android;
            let config = android::load_vpn_settings(android::data_dir().ok_or("storage")?);
            Ok(
                json!({"enabled":config.per_app_enable,"include":config.per_app_whitelist,
                "packages":config.per_app_packages,"mtu":config.mtu}),
            )
        }
        #[cfg(target_os = "android")]
        Call::SaveVpn {
            enabled,
            include,
            packages,
            mtu,
        } => {
            use clashlite::platform::android;
            if s.network.tun() || s.tun_authorizing {
                return Err("busy");
            }
            if enabled && include && packages.is_empty() {
                return Err("empty_allowlist");
            }
            if !(1280..=9000).contains(&mtu)
                || packages.len() > 1024
                || packages.iter().any(|name| {
                    name.is_empty()
                        || name.len() > 255
                        || !name
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'_')
                })
            {
                return Err("invalid");
            }
            let dir = android::data_dir().ok_or("storage")?;
            let mut config = android::load_vpn_settings(dir);
            config.per_app_enable = enabled;
            config.per_app_whitelist = include;
            config.per_app_packages = packages;
            config.mtu = mtu;
            android::save_vpn_settings(dir, &config).map_err(|_| "storage")?;
            Ok(json!({"accepted":true}))
        }
    }
}

#[cfg(target_os = "android")]
pub(crate) mod catalog {
    use super::*;
    use clashlite::platform::android::{self, InstalledApp};
    use std::sync::Mutex;

    static APPS: Mutex<Option<Vec<InstalledApp>>> = Mutex::new(None);

    pub fn clear() {
        *APPS.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    pub(super) fn warning(package: &str) -> Result<Option<clashlite::routing::AppWarning>> {
        use android::PackageIdentity;
        let config = android::load_vpn_settings(android::data_dir().ok_or("storage")?);
        let shared = match android::package_identity(package) {
            Some(PackageIdentity::Unique) => Some(false),
            Some(PackageIdentity::Shared) => Some(true),
            _ => None,
        };
        Ok(clashlite::routing::app_warning(
            shared,
            config.per_app_enable,
            config.per_app_whitelist,
            config.per_app_packages.iter().any(|name| name == package),
        ))
    }

    pub(super) fn page(
        search: &str,
        system: bool,
        refresh: bool,
        offset: usize,
        selected: Option<Vec<String>>,
    ) -> Result<Value> {
        let config = android::load_vpn_settings(android::data_dir().ok_or("storage")?);
        // PackageManager can block on a newly installed app. Never hold this lock over its IPC.
        let cache = if refresh {
            None
        } else {
            APPS.lock().unwrap_or_else(|e| e.into_inner()).clone()
        };
        let apps = cache.unwrap_or_else(|| {
            let mut items = android::list_installed_apps();
            items.sort_by_cached_key(|item| item.label.to_lowercase());
            *APPS.lock().unwrap_or_else(|e| e.into_inner()) = Some(items.clone());
            items
        });
        if let Some(selected) = selected {
            if selected.len() > PAGE_SIZE || offset != 0 {
                return Err("invalid");
            }
            let rows = android::selected_apps(&apps, &selected, search, |name| {
                android::lookup_installed_app(name).map(|v| v.0)
            }).into_iter().map(|(row,missing)| json!({
                "package":row.package, "label":row.label, "missing":missing, "shared_uid":row.shared_uid
            })).collect::<Vec<_>>();
            return Ok(json!({"count":rows.len(),"rows":rows}));
        }
        let items = config.matching_apps(apps, search, system, |name| {
            android::lookup_installed_app(name).map(|p| p.0)
        });
        Ok(projected_page(items.iter(), offset, |row| json!(row)))
    }
}

pub fn exchange(raw: &str) -> String {
    let result = if raw.len() > LIMIT {
        Err("too_large")
    } else {
        serde_json::from_str::<Call>(raw)
            .map_err(|_| "invalid")
            .and_then(dispatch)
    };
    let data = match result {
        Ok(value) => value,
        Err(code) => json!({"failure":code}),
    }
    .to_string();
    if data.len() > LIMIT {
        r#"{"failure":"too_large"}"#.into()
    } else {
        data
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clashlite::proxy::{Group, Snapshot};

    #[test]
    fn status_preserves_notice_and_level_together() {
        use session::ToastLevel::*;
        let mut empty = json!({});
        put_notice(&mut empty, None);
        assert_eq!(empty, json!({}));
        for (level, code) in [(Working, 0), (Info, 1), (Success, 2), (Warn, 3), (Error, 4)] {
            let mut output = json!({});
            put_notice(&mut output, Some((level, "result".to_string())));
            assert_eq!(output, json!({"notice":"result","notice_level":code}));
        }
    }

    #[test]
    fn invalid_site_input_stays_in_the_editor() {
        assert_eq!(site_key("bad..domain".into(), false), Err("invalid_domain"));
        assert_eq!(
            site_key("https://user@host.test/".into(), false),
            Err("invalid_domain")
        );
        assert_eq!(
            site_key("https://Sub.Example.test/path?key=private".into(), false).unwrap(),
            "sub.example.test"
        );
        assert_eq!(site_key("Legacy.KEY".into(), true).unwrap(), "Legacy.KEY");
    }

    #[test]
    fn ipc_rejects_raw_messages_paths_and_oversized_inputs() {
        for raw in [
            r#"{"op":"quit"}"#,
            r#"{"op":"status","yaml":"data"}"#,
            r#"{"op":"import","path":"config.yml"}"#,
            r#"{"op":"select_profile","id":"-1"}"#,
        ] {
            assert!(exchange(raw).contains("failure"), "{raw}");
        }
        assert!(exchange(&"x".repeat(65537)).contains("too_large"));
    }

    #[test]
    fn summary_does_not_transfer_configuration_or_controller_secrets() {
        let status = Status {
            yaml: "SENSITIVE".into(),
            endpoint: "PRIVATE".into(),
            bypass: vec!["EXCLUDED".into()],
            ..Default::default()
        };
        let data = overview(&status, None).to_string();
        for secret in [
            "SENSITIVE",
            "PRIVATE",
            "EXCLUDED",
            "yaml",
            "endpoint",
            "bypass",
        ] {
            assert!(!data.contains(secret));
        }
    }

    #[test]
    fn settings_do_not_stop_a_tunnel_or_lock_an_idle_profile() {
        let mut status = Status {
            phase: Phase::Idle,
            ..Default::default()
        };
        assert_eq!(overview(&status, None)["port_locked"], false);
        assert!(!can_stop_local_core(&status));
        status.phase = Phase::Running;
        assert_eq!(overview(&status, None)["port_locked"], true);
        assert!(can_stop_local_core(&status));
        status.tun_authorizing = true;
        assert!(!can_stop_local_core(&status));
        status.tun_authorizing = false;
        status.network = network::Mode::Tun;
        assert!(!can_stop_local_core(&status));
        for raw in [
            r#"{"op":"port","value":0}"#,
            r#"{"op":"port","value":65536}"#,
        ] {
            assert!(serde_json::from_str::<Call>(raw).is_err());
        }
        assert!(serde_json::from_str::<Call>(r#"{"op":"port","value":null}"#).is_ok());
    }

    #[test]
    fn large_log_rows_fit_and_close_all_requires_confirmation() {
        let line = "测试".repeat(300);
        let mut offset = 0;
        while offset < 140 {
            let data = projected_page(0..140, offset, |i| json!({"time":i, "message":line}));
            assert!(data.to_string().len() < LIMIT);
            assert_eq!(data["rows"][0]["time"], offset);
            let count = data["rows"].as_array().unwrap().len();
            assert!((1..PAGE_SIZE).contains(&count));
            offset += count;
        }
        assert_eq!(offset, 140);
        for invalid in [
            r#"{"op":"close_all","profile":"1"}"#,
            r#"{"op":"close_all","profile":"1","confirmed":false}"#,
            r#"{"op":"close_connection","id":""}"#,
            r#"{"op":"connections","search":"","route":3,"offset":0}"#,
        ] {
            assert!(exchange(invalid).contains("failure"));
        }
    }

    #[test]
    fn large_policy_lists_search_and_page_before_binder_encoding() {
        let mut routes = clashlite::routing::Routes::default();
        let mut targets: Vec<_> = (0..5000)
            .map(|i| (format!("测试出口 / Example region {i:04}"), false))
            .collect();
        for (i, (target, _)) in targets.iter().enumerate() {
            routes
                .sites
                .insert(format!("site{i:04}.test"), target.clone());
            routes
                .apps
                .insert(format!("app.clashlite.qa.x{i}"), target.clone());
        }
        targets.extend([targets[0].clone(), ("DIRECT".into(), false)]);
        assert!(json!(&targets).to_string().len() > LIMIT);
        let first = target_page(&routes, &targets, "", 0);
        assert!(first.to_string().len() < LIMIT);
        assert_eq!(first["count"], 5000);
        assert_eq!(first["rows"].as_array().unwrap().len(), PAGE_SIZE);
        let last = target_page(&routes, &targets, "", 4999);
        assert_eq!(last["rows"], json!([targets[4999].0]));
        let search = target_page(&routes, &targets, "REGION 499", 1);
        assert_eq!(search["count"], 10);
        assert_eq!(search["rows"][0], targets[4991].0);
        let sites = override_page(&routes.sites, "", 4999);
        assert_eq!(sites["rows"], json!([["site4999.test", targets[4999].0]]));
        let apps = override_page(&routes.apps, "app.clashlite.qa.x4", 0);
        assert!(apps.to_string().len() < LIMIT);
        assert_eq!(apps["count"], 1111);
        assert_eq!(override_page(&routes.sites, "absent", 0)["rows"], json!([]));
    }

    #[test]
    fn provider_placeholders_are_not_real_nodes() {
        use clashlite::proxy::{Group, Node, Snapshot};
        let name = "COMPATIBLE";
        let mut snapshot = Snapshot::default();
        snapshot.groups.push(Group {
            name: "feed".into(),
            kind: "Selector".into(),
            now: name.into(),
            members: vec![name.into()],
            ..Default::default()
        });
        snapshot.nodes.insert(
            name.into(),
            Node {
                kind: "Compatible".into(),
                ..Default::default()
            },
        );
        let result = nodes(&snapshot, "", "", 0, false, false, false).unwrap();
        assert_eq!(result["empty"], true);
        assert_eq!(result["selectable"], false);
        assert!(result["current"].is_null());
        assert!(result["exit"].is_null());
        assert_eq!(result["rows"], json!([]));
        assert!(primary(&snapshot, ProxyMode::Rule).is_none());
        snapshot.nodes.get_mut(name).unwrap().kind = "Shadowsocks".into();
        assert_eq!(
            nodes(&snapshot, "", "", 0, false, false, false).unwrap()["rows"][0]["name"],
            name
        );
        assert_eq!(primary(&snapshot, ProxyMode::Rule).unwrap().now, name);
        assert!(primary(&snapshot, ProxyMode::Direct).is_none());
        snapshot.groups.push(Group {
            name: "GLOBAL".into(),
            kind: "Selector".into(),
            now: "B".into(),
            ..Default::default()
        });
        assert_eq!(primary(&snapshot, ProxyMode::Global).unwrap().now, "B");
        snapshot.groups[1].now = "feed".into();
        assert_eq!(
            selected_exit(&snapshot, ProxyMode::Global).as_deref(),
            Some(name)
        );
        assert!(selected_exit(&snapshot, ProxyMode::Direct).is_none());
    }

    #[test]
    fn nodes_keep_selected_group_and_resolve_its_exit_for_display() {
        use clashlite::proxy::{Group, Snapshot};
        let mut snapshot = Snapshot {
            mode: ProxyMode::Global,
            ..Default::default()
        };
        for (name, now) in [("GLOBAL", "Proxy"), ("Proxy", "AppExit")] {
            snapshot.groups.push(Group {
                name: name.into(),
                kind: "Selector".into(),
                now: now.into(),
                members: vec![now.into()],
                ..Default::default()
            });
        }
        let page = |s: &Snapshot| nodes(s, "GLOBAL", "", 0, false, false, false).unwrap();
        let first = page(&snapshot);
        assert_eq!(first["current"], "Proxy");
        assert_eq!(first["rows"][0]["selected"], true);
        assert_eq!(first["exit"], "AppExit");
        snapshot.groups[1].now = "WebExit".into();
        assert_eq!(page(&snapshot)["exit"], "WebExit");
        snapshot.groups[1].now = "GLOBAL".into();
        assert!(page(&snapshot)["exit"].is_null());
    }

    #[test]
    fn provider_page_counts_only_empty_remote_feeds() {
        use clashlite::proxy::{Provider, ProviderKind};
        let mut sources = (0..53)
            .map(|n| Provider {
                name: n.to_string(),
                kind: ProviderKind::Proxy,
                vehicle: "HTTP".into(),
                count: 1,
                updated: String::new(),
            })
            .collect::<Vec<_>>();
        sources[2].count = 0;
        sources[2].vehicle = "File".into();
        sources[50].count = 0;
        sources[50].kind = ProviderKind::Rule;
        let result = provider_page(&sources, 0);
        assert_eq!(result["count"], 53);
        assert_eq!(result["rows"].as_array().unwrap().len(), PAGE_SIZE);
        assert_eq!(result["empty"], 1);
        let second = provider_page(&sources, PAGE_SIZE);
        assert_eq!(second["rows"][2]["kind"], "Rule");
        assert_eq!(second["rows"][2]["name"], "50");
    }

    #[test]
    fn pages_filter_before_slicing_and_keep_selection() {
        let group = Group {
            name: "QA".into(),
            kind: "Selector".into(),
            now: "HK 50".into(),
            members: (0..1200).map(|i| format!("HK {i}")).collect(),
            ..Default::default()
        };
        let snapshot = Snapshot {
            groups: vec![group],
            ..Default::default()
        };
        let first = nodes(&snapshot, "", "", 0, false, false, false).unwrap();
        assert_eq!(first["rows"].as_array().unwrap().len(), PAGE_SIZE);
        let second = nodes(&snapshot, "QA", "", PAGE_SIZE, false, false, false).unwrap();
        assert_eq!(second["rows"][2]["selected"], true);
        assert_eq!(second["count"], 1200);
        let pinned = nodes(&snapshot, "QA", "", 0, false, false, true).unwrap();
        assert_eq!(pinned["rows"][0]["name"], "HK 50");
        let next = nodes(&snapshot, "QA", "", PAGE_SIZE, false, false, true).unwrap();
        assert_eq!(next["rows"][0]["name"], "HK 47");
        assert!(
            !next["rows"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v["selected"] == true)
        );
        let filtered = nodes(&snapshot, "QA", "hk 50", 0, false, false, false).unwrap();
        assert_eq!(filtered["rows"][0]["name"], "HK 50");
        assert_eq!(filtered["count"], 11);
        let end = nodes(&snapshot, "QA", "", usize::MAX, false, false, false).unwrap();
        assert_eq!(end["rows"], json!([]));
    }
}
