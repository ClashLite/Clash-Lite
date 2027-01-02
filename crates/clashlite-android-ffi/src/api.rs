//! Small, explicit IPC surface. Never serialize the service Status or accept raw service messages.
use clashlite::{
    commands, network,
    preferences::Page,
    proxy::{ProxyMode, Request},
    service::{Action, LegacyLoad, Message, MobileMaintenance, Phase, Status},
    session, smart,
    subscriptions::{Card, Operation},
};
use serde::Deserialize;
use serde_json::{Value, json};

type Result<T> = std::result::Result<T, &'static str>;
const LIMIT: usize = 64 * 1024;
const PAGE_SIZE: usize = 48;

#[cfg(any(target_os = "android", test))]
pub(crate) mod archives;
pub(crate) mod checks;
#[cfg(any(target_os = "android", test))]
mod cloud;
pub(crate) mod config_check;
pub(crate) mod diagnosis;
pub(crate) mod document;
pub(crate) mod enhance;
#[cfg(any(target_os = "android", test))]
pub(super) mod exit_probe;
mod geodata;
pub(crate) mod links;
#[cfg(any(target_os = "android", test))]
mod migration;
mod network_settings;
mod overlays;
mod policies;
mod profile_options;
#[cfg(any(target_os = "android", test))]
pub(crate) mod scope;
pub(super) mod timeline;
mod upgrade;
mod usage;

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
enum Call {
    RetryLegacy {
        attempt: u64,
        #[serde(default)]
        skip_history: bool,
    },
    Status {
        #[serde(default)]
        traffic: bool,
        cached_day: Option<i64>,
    },
    CachedExit {
        network: u64,
        chinese: bool,
    },
    StartExit {
        #[serde(default)]
        network: u64,
        #[serde(default)]
        refresh: bool,
    },
    ExitResult {
        token: u64,
        #[serde(default)]
        network: u64,
        chinese: bool,
        reveal: bool,
    },
    ClearExit {},
    Logs {
        query: timeline::Query,
        frame: Option<u64>,
        offset: usize,
    },
    LogReport {
        query: timeline::Query,
        frame: u64,
    },
    LogSource {
        core: bool,
        ascending: bool,
        frame: u64,
    },
    LogLine {
        query: timeline::Query,
        frame: u64,
        index: usize,
    },
    ClearLogs {
        confirmed: bool,
    },
    Diagnostic {},
    RunDiagnosis {
        network: u64,
        core_generation: u64,
    },
    Diagnosis {
        network: u64,
        ticket: u64,
    },
    CancelDiagnosis {
        ticket: u64,
    },
    #[cfg(target_os = "android")]
    Migration {
        command: migration::Command,
    },
    #[cfg(target_os = "android")]
    MigrationFile {
        file: String,
    },
    #[cfg(target_os = "android")]
    Cloud {
        command: Box<cloud::Command>,
    },
    #[cfg(target_os = "android")]
    BackupDownload {
        revision: u64,
        name: String,
    },
    #[cfg(target_os = "android")]
    BackupProgress {
        token: u64,
    },
    #[cfg(target_os = "android")]
    BackupExport {
        links: bool,
    },
    #[cfg(target_os = "android")]
    BackupPreview {
        file: String,
    },
    #[cfg(target_os = "android")]
    BackupRestore {
        token: u64,
        confirmed: bool,
    },
    #[cfg(target_os = "android")]
    BackupDrop {
        token: u64,
    },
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
    Geodata {
        command: geodata::Command,
    },
    AppUpdate {
        command: upgrade::Command,
    },
    ProbeOptions {},
    Checks {
        network: u64,
        #[serde(default)]
        route: checks::SiteRoute,
    },
    RunChecks {
        network: u64,
        indices: Vec<usize>,
        #[serde(default)]
        route: checks::SiteRoute,
        expect_proxy: Option<bool>,
    },
    CancelChecks {},
    Bandwidth {
        group: String,
        offset: usize,
    },
    RunBandwidth {
        group: String,
        auto: bool,
        confirmed: bool,
        key: String,
    },
    CancelBandwidth {},
    Probe {
        target: clashlite::proxy::ProbeTarget,
        timeout: u16,
    },
    Connections(links::Query),
    PauseConnections {
        profile: String,
        core_generation: u64,
        paused: bool,
    },
    CloseAll {
        profile: String,
        core_generation: u64,
        confirmed: bool,
    },
    RuleForConnection {
        profile: String,
        core_generation: u64,
        id: String,
    },
    CloseConnection {
        profile: String,
        core_generation: u64,
        id: String,
    },
    Dns {},
    CheckDnsEntries(network_settings::Entries),
    PreviewDns(network_settings::Draft),
    SaveDns(network_settings::Draft),
    FlushDns {},
    SecureDns {
        enabled: bool,
    },
    AutoRestart {
        enabled: bool,
    },
    Maintenance {
        action: MobileMaintenance,
        confirm: Option<u64>,
    },
    Sniffer {
        enabled: bool,
    },
    PortFallback {
        enabled: bool,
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
    NodeGroups {
        offset: usize,
    },
    Nodes {
        group: String,
        #[serde(default)]
        sort: bool,
        #[serde(default)]
        hide: bool,
        #[serde(default)]
        pinned: bool,
        #[serde(default)]
        favorites_only: bool,
        #[serde(default)]
        country: Option<String>,
        search: String,
        offset: usize,
    },
    Open {
        page: Page,
    },
    Import {
        text: String,
    },
    ConfigCheck {
        id: String,
        command: config_check::Command,
    },
    Document {
        id: String,
        command: document::Command,
    },
    ProfileOptions {
        id: String,
        command: profile_options::Command,
    },
    ProfileHistory {
        id: String,
    },
    RestoreVersion {
        revision: u64,
        id: String,
        version: String,
    },
    CopyProfile {
        revision: u64,
        id: String,
        version: Option<String>,
        name: String,
    },
    UndoRemove {
        ticket: u64,
    },
    DismissRemoval {
        ticket: u64,
    },
    RevealLink {
        id: String,
    },
    SelectProfile {
        id: String,
    },
    Rename {
        revision: u64,
        id: String,
        name: String,
    },
    Remove {
        revision: u64,
        id: String,
    },
    Update {
        revision: u64,
        id: String,
    },
    SetInterval {
        revision: u64,
        id: String,
        minutes: Option<u32>,
    },
    Merge {
        revision: u64,
        name: String,
        ids: Vec<String>,
    },
    UpdateMany {
        revision: u64,
        ids: Vec<String>,
    },
    RetryFailed {
        revision: u64,
    },
    UpdateAll {
        revision: u64,
    },
    CancelUpdates {
        revision: u64,
    },
    Connect {},
    Stop {},
    Refresh {},
    Select {
        id: String,
        group: String,
        node: String,
    },
    Unpin {
        id: String,
        group: String,
    },
    Favorite {
        id: String,
        group: String,
        node: String,
        enabled: bool,
    },
    Delay {
        id: String,
        group: String,
    },
    DelayNode {
        id: String,
        node: String,
    },
    CancelDelay {
        id: String,
    },
    Mode {
        mode: ProxyMode,
    },
    Rules {
        id: String,
    },
    ProfileRules {
        id: String,
        search: String,
        category: usize,
        changed: bool,
        offset: usize,
    },
    Retarget {
        id: String,
        revision: u64,
        version: u64,
        slot: usize,
        target: Option<String>,
    },
    #[cfg(target_os = "android")]
    SiteCorrection {
        id: String,
        host: String,
    },
    #[cfg(target_os = "android")]
    ConvertSite {
        id: String,
        version: u64,
        host: String,
        package: String,
        expected: String,
        bypass: bool,
    },
    RefreshSmart {
        id: String,
        version: u64,
    },
    Enhance {
        profile: Option<String>,
        revision: Option<u64>,
        command: Box<enhance::Command>,
    },
    Overlay {
        id: String,
        command: Box<overlays::Command>,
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
        version: u64,
        app: bool,
        value: String,
        target: Option<String>,
    },
    SmartTarget {
        id: String,
        version: u64,
        target: String,
    },
    Smart {
        id: String,
        version: u64,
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
    Vpn {
        #[serde(default)]
        summary: bool,
        #[serde(default)]
        offset: usize,
    },
    #[cfg(target_os = "android")]
    BootReminder {
        enabled: bool,
    },
    #[cfg(target_os = "android")]
    Mtu {
        mtu: u16,
    },
    #[cfg(target_os = "android")]
    SaveVpn {
        chunk: scope::Chunk,
    },
}

fn import_error(reason: &'static str) -> &'static str {
    if reason == clashlite::i18n::t().subscription.invalid_share_list {
        "share_list"
    } else {
        "invalid"
    }
}

// 相机和系统文档统一生成草稿，只有用户确认后才调用 Import。
#[cfg(any(target_os = "android", test))]
pub(super) fn qr_draft(payload: clashlite::qr::Payload) -> Result<String> {
    match payload.into_operation().map_err(|_| "invalid")? {
        Operation::Import(clashlite::subscriptions::Source::Remote(url)) => Ok(url),
        Operation::Paste(links) => Ok(links),
        _ => Err("invalid"),
    }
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

fn checked_connections<'a>(
    status: &'a Status,
    profile: &str,
    core_generation: u64,
) -> Result<(&'a Card, session::ConnectionView)> {
    let card = card(status, profile).map_err(|_| "connection_stale")?;
    let view = session::connection_view();
    if core_generation == 0
        || !card.active
        || status.phase != Phase::Running
        || status.core_generation != core_generation
        || view.profile != Some(card.id)
        || view.core_generation != core_generation
    {
        return Err("connection_stale");
    }
    Ok((card, view))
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

fn require_active(s: &Status, id: &str) -> Result<u64> {
    Ok(active_card(s, id)?.id)
}

fn node_profile(s: &Status, id: &str) -> Result<u64> {
    if s.phase == Phase::Idle && s.library.cards.iter().any(|p| p.active) {
        let profile = card(s, id)?;
        return profile.active.then_some(profile.id).ok_or("profile");
    }
    require_active(s, id)
}

fn active_card<'a>(s: &'a Status, id: &str) -> Result<&'a Card> {
    if s.phase != Phase::Running {
        return Err("offline");
    }
    let profile = card(s, id)?;
    if !profile.active {
        return Err("profile");
    }
    Ok(profile)
}

fn provider_page(
    list: &[clashlite::proxy::Provider],
    offset: usize,
    routes: &clashlite::routing::Routes,
) -> Value {
    let mut result = projected_page(list.iter(), offset, |provider| {
        let mut row = json!(provider);
        // 内核列表包含订阅原文及同名节点源。只能按类型、精确名称回到自定义规则集，不能用展示行号删除。
        if provider.kind == clashlite::proxy::ProviderKind::Rule
            && provider.vehicle == "HTTP"
            && let Some(index) = routes
                .rule_sets
                .iter()
                .position(|s| s.name == provider.name)
        {
            row["set_index"] = index.into();
            row["in_use"] = overlays::set_in_use(&routes.custom, &provider.name).into();
        }
        row
    });
    result["warning"] = clashlite::proxy::Provider::warning(list).into();
    result["empty"] = list.iter().filter(|p| p.empty_remote()).count().into();
    result
}

// A failed or fully filtered feed yields a reserved pseudo-node in Concord.
// A user node with the same name but a real protocol must stay selectable.
fn placeholder(s: &clashlite::proxy::Snapshot, name: &str) -> bool {
    s.nodes
        .get(name)
        .is_some_and(clashlite::proxy::Node::is_internal_policy)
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

// Attach a typed completion only to the operation that emitted the notice.
// A concurrent VPN success must not turn a cancelled download into a checkmark.
fn completed_task(s: &Status, message: &str) -> Option<&'static str> {
    if !s.geo.busy && s.geo.result.as_ref().and_then(|r| r.as_deref().ok()) == Some(message) {
        return Some(if s.geo.scheduled { "geo_next" } else { "geo" });
    }
    if !s.library.busy
        && !s.save_failed
        && s.library.result.as_ref().and_then(|r| r.as_deref().ok()) == Some(message)
        && s.library
            .updates
            .as_ref()
            .is_none_or(|b| b.failed.is_empty() && b.cancelled.is_empty())
    {
        return Some("catalog");
    }
    None
}

fn overview(s: &Status, groups: Option<&clashlite::proxy::Snapshot>) -> Value {
    let active = s.library.cards.iter().find(|p| p.active);
    // 测速页跟随默认标签。排序只影响浏览，通知、测速出口和 IP 查询仍按实际路径解析。
    let group = groups
        .filter(|_| s.mode != ProxyMode::Direct)
        .and_then(|snapshot| node_tabs(snapshot, s.mode).next());
    let node = if s.phase == Phase::Idle {
        group
            .filter(|g| g.can_preselect() && !g.now.is_empty())
            .map(|g| g.now.clone())
    } else {
        groups.and_then(|snapshot| selected_exit(snapshot, s.mode))
    };
    // The selected group may refer to another selector. Report the final exit.
    let detail = node.as_ref().and_then(|name| groups?.nodes.get(name));
    let kind = detail.map(|n| n.kind.as_str());
    let region = node
        .as_deref()
        .and_then(|name| clashlite::regions::node_region(name, kind));
    let mut summary = json!({
        "phase":s.phase, "connected":s.network.tun(), "authorizing":s.tun_authorizing,
        "can_stop_core":can_stop_local_core(s), "can_start_core":commands::can_start(s),
        "busy":s.library.busy, "mode":s.mode, "rate":s.rate,
        "group":group.map(|g| &g.name), "node":node, "region":region, "started":s.proxy_started_at,
        "node_kind":kind, "node_delay":detail.and_then(|n| n.delay), "node_udp":detail.is_some_and(|n| n.udp),
        "active":active.map(|c|c.id.to_string()), "profile":active.map(|c|&c.name),
        "count":s.library.cards.len(), "favorite_count":s.favorites.len(),
        "testing":s.delay_group.is_some()||s.delay_node.is_some(), "bandwidth":s.bandwidth.running,
        "error":s.network_error.as_ref().or(s.error.as_ref()),
        "port":s.http_port, "version":s.version,"ipv6":s.prefs.ipv6,
        "port_locked":s.mobile_port_locked(), "saved_port":s.prefs.mixed_port,
        "save_failed":s.save_failed, "vault":vault_enabled(s),
        "network_editable":network_settings::ready(s).is_ok(), "custom_dns": s.dns.custom, "sniffer":s.prefs.sniffer, "port_fallback":s.prefs.fallback, "testing_node":s.delay_node,
        "secure_dns":s.prefs.secure_dns, "auto_restart":s.prefs.auto_restart,
        "can_repair":MobileMaintenance::Repair.allowed(s), "can_reset":MobileMaintenance::Reset.allowed(s),
        "geo_days":s.prefs.geo_days, "probe":s.prefs.probe_target, "timeout":s.prefs.probe_timeout_ms,
    });
    summary["listeners"] = if s.phase == Phase::Running {
        s.endpoint.as_str()
    } else {
        ""
    }
    .into();
    summary["groups_ready"] = (s.phase == Phase::Running && groups.is_some()).into();
    summary
}

fn can_unpin(snapshot: &clashlite::proxy::Snapshot, group: &str) -> bool {
    snapshot
        .groups
        .iter()
        .any(|g| g.shown(snapshot.mode) && g.name == group && g.fixed && g.can_pin())
}

fn has_member(snapshot: &clashlite::proxy::Snapshot, group: &str, node: &str) -> bool {
    !placeholder(snapshot, node)
        && snapshot.groups.iter().any(|g| {
            g.shown(snapshot.mode)
                && g.name == group
                && snapshot.listed_members(g).any(|n| n == node)
        })
}

#[derive(Default)]
struct NodeFilters<'a> {
    sort: bool,
    hide: bool,
    pinned: bool,
    favorites: Option<&'a std::collections::BTreeSet<String>>,
    favorites_only: bool,
    country: Option<&'a str>,
}

// Concord reports Selector while the offline YAML preview retains type: select.
// Move one group, leaving all other tabs and the routing snapshot in their original order.
fn node_tabs(
    snapshot: &clashlite::proxy::Snapshot,
    mode: ProxyMode,
) -> impl Iterator<Item = &clashlite::proxy::Group> {
    let visible = snapshot.groups.iter().filter(move |g| g.shown(mode));
    let first = visible.clone().min_by_key(|g| {
        if g.name == clashlite::proxy::GLOBAL {
            return 0;
        }
        if !g.kind.eq_ignore_ascii_case("select") && !g.kind.eq_ignore_ascii_case("selector") {
            return 4;
        }
        if g.members.is_empty() && !snapshot.local_groups.contains_key(&g.name) {
            return 3;
        }
        // Common display name is only a tie-breaker between manual selectors.
        // Mirror the decorative globe stripping in Compose without renaming the group.
        let label = g.name.trim_end().trim_start_matches(|c: char| {
            c.is_whitespace() || matches!(c, '🌐' | '🌍' | '🌎' | '🌏' | '\u{fe0f}')
        });
        if label == "选择代理节点" || label.eq_ignore_ascii_case("Select proxy node") {
            1
        } else {
            2
        }
    });
    first
        .into_iter()
        .chain(visible.filter(move |g| !first.is_some_and(|first| std::ptr::eq(first, *g))))
}

fn group_label(group: &clashlite::proxy::Group) -> Value {
    let kind = match group.kind.as_str() {
        "select" => "Selector",
        "url-test" => "URLTest",
        "load-balance" => "LoadBalance",
        "fallback" => "Fallback",
        other => other,
    };
    json!({"name":group.name,"kind":kind})
}

// Bound UTF-8 and escaped JSON, not just the number of entries. Long labels
// must not turn a valid subscription into a failed Binder reply.
fn node_slice(items: impl Iterator<Item = Value>, budget: usize) -> Vec<Value> {
    let mut used = 0;
    items
        .take(PAGE_SIZE)
        .take_while(|item| {
            used += item.to_string().len() + 1;
            used <= budget
        })
        .collect()
}

fn node_page(
    snapshot: &clashlite::proxy::Snapshot,
    group: &str,
    search: &str,
    offset: usize,
    filters: NodeFilters<'_>,
) -> Result<Value> {
    use clashlite::proxy::members;
    let NodeFilters {
        sort,
        hide,
        pinned,
        favorites,
        favorites_only,
        country,
    } = filters;
    let mut groups = node_tabs(snapshot, snapshot.mode).collect::<Vec<_>>();
    // Match the desktop's read-only All nodes view for a plain proxies list.
    // This virtual label never enters the profile or becomes a controller target.
    let all;
    if groups.is_empty() {
        let members: Vec<_> = snapshot
            .nodes
            .iter()
            .filter(|(_, node)| node.is_endpoint())
            .map(|(name, _)| name.clone())
            .collect();
        if !members.is_empty() {
            all = clashlite::proxy::Group {
                name: clashlite::i18n::t().groups.all_nodes.into(),
                members,
                ..Default::default()
            };
            groups.push(&all);
        }
    }
    let current = groups
        .iter()
        .find(|g| !group.is_empty() && g.name == group)
        .or_else(|| groups.first());
    let Some(current) = current else {
        return Ok(json!({"groups":[],"count":0,"rows":[]}));
    };
    let mut empty = true;
    let mut endpoints = false;
    let query = members::lower_query(search.trim());
    let region = (!query.is_empty())
        .then(|| clashlite::regions::query_region(&query))
        .flatten();
    let favorite = |name: &str| favorites.is_some_and(|names| names.contains(name));
    // Return the available regions only on the first page, independent of active filters.
    let mut counts = std::collections::HashMap::new();
    let collect = !pinned && offset == 0;
    // A repeated name is the same selector target and would duplicate a Compose key.
    let mut seen = std::collections::HashSet::new();
    let mut names: Vec<_> = snapshot
        .listed_members(current)
        .filter(|name| {
            let node = snapshot.nodes.get(*name);
            if node.is_some_and(clashlite::proxy::Node::is_internal_policy)
                || !seen.insert(name.as_str())
            {
                return false;
            }
            empty = false;
            endpoints |= node.is_some_and(clashlite::proxy::Node::is_endpoint);
            let kind = node.map(|v| v.kind.as_str());
            let code = if collect || country.is_some() || region.is_some() {
                clashlite::regions::node_region_cow(name, kind)
            } else {
                None
            };
            if collect && let Some(code) = &code {
                *counts.entry(code.clone()).or_default() += 1;
            }
            (!hide || node.and_then(|n| n.delay) != Some(0))
                && (!favorites_only || favorite(name))
                && (country.is_none() || code.as_deref() == country)
                && (members::matches_query_lowered(name, node, &query)
                    || region.is_some_and(|c| code.as_deref() == Some(c)))
        })
        .collect();
    members::sort_members(&mut names, &snapshot.nodes, sort);
    let (_, totals) = members::ranked_regions(counts);
    let countries = members::ordered_regions(&totals);
    let counts: std::collections::BTreeMap<_, _> = totals.into_iter().collect();
    // Home displays a bounded page, so pin the selection before slicing.
    if pinned && let Some(pos) = names.iter().position(|name| **name == current.now) {
        names[..=pos].rotate_right(1);
    }
    let count = names.len();
    let labels = if offset == 0 {
        node_slice(groups.iter().copied().map(group_label), LIMIT / 4)
    } else {
        Vec::new()
    };
    let mut result = json!({"group":current.name,"empty":empty,"exit":group_exit(snapshot, current),
        "fixed":current.fixed,"fixed_target":snapshot.fixed_targets.get(&current.name),"countries":countries, "country_counts":counts,
        "current":(!placeholder(snapshot, &current.now)).then_some(&current.now),"selectable":(current.selectable() || current.can_preselect()) && !empty,
        "endpoints":endpoints,
        "group_count":groups.len(), "groups":labels,"count":count});
    let budget = LIMIT.saturating_sub(result.to_string().len() + 256);
    let candidates = names
        .into_iter()
        .skip(offset)
        .map(|name| {
            let node = snapshot.nodes.get(name);
            json!({"name":name,"delay":node.and_then(|v|v.delay), "favorite":favorite(name),
            "endpoint":node.is_some_and(clashlite::proxy::Node::is_endpoint),
            "kind":node.map(|v| &v.kind), "selected":current.now==*name, "udp":node.is_some_and(|v|v.udp),
            "region":clashlite::regions::node_region(name,node.map(|v|v.kind.as_str()))})
        });
    let rows = node_slice(candidates, budget);
    if offset < count && rows.is_empty() {
        return Err("too_large");
    }
    result["rows"] = rows.into();
    Ok(result)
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
    let q = query.trim().to_lowercase();
    let choices = smart::proxy_targets(routes, available)
        .map(|(name, _)| name)
        .filter(|name| q.is_empty() || name.to_lowercase().contains(&q));
    page(choices, offset)
}

// Use the complete profile, not the first page delivered to the selector.
fn smart_group(
    routes: &clashlite::routing::Routes,
    available: &[(String, bool)],
    target: &str,
) -> Option<bool> {
    smart::proxy_targets(routes, available)
        .find_map(|(name, group)| (name == target).then_some(group))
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

// Before a failed legacy import is resolved, even a normal preference write
// could create files.json. Only allow progress, diagnostics, and a current retry.
fn startup_guard(state: Option<LegacyLoad>, call: &Call) -> Result<()> {
    match (state, call) {
        (
            Some(LegacyLoad::Failed(expected)),
            Call::RetryLegacy {
                attempt,
                skip_history: false,
            },
        )
        | (Some(LegacyLoad::HistoryFailed(expected)), Call::RetryLegacy { attempt, .. })
            if expected == *attempt =>
        {
            Ok(())
        }
        (_, Call::RetryLegacy { .. }) => Err("stale"),
        (None, _) | (_, Call::Status { .. } | Call::Diagnostic {}) => Ok(()),
        _ => Err("busy"),
    }
}

fn dispatch(call: Call) -> Result<Value> {
    let (s, library_version, edit_floor) = session::library_edit_view();
    startup_guard(s.legacy_load, &call)?;
    // A rule editor may outlive the visible subscription. Guard both this
    // lookup and the service queue, just like bulk subscription edits.
    let policy = match &call {
        Call::Route { version, .. }
        | Call::Smart { version, .. }
        | Call::RefreshSmart { version, .. }
        | Call::Retarget { version, .. } => Some(*version),
        #[cfg(target_os = "android")]
        Call::ConvertSite { version, .. } => Some(*version),
        _ => None,
    };
    if policy.is_some_and(|version| version != library_version) {
        return Err("stale");
    }
    let base = match &call {
        Call::RestoreVersion { revision, .. }
        | Call::CopyProfile { revision, .. }
        | Call::Remove { revision, .. }
        | Call::Rename { revision, .. }
        | Call::SetInterval { revision, .. }
        | Call::Merge { revision, .. }
        | Call::UpdateMany { revision, .. }
        | Call::Update { revision, .. }
        | Call::RetryFailed { revision, .. }
        | Call::UpdateAll { revision, .. }
        | Call::CancelUpdates { revision, .. } => Some(*revision),
        _ => policy,
    };
    if base.is_some_and(|expected| expected != library_version) {
        return Err("profile");
    }
    let subscription = |op| {
        if s.library.busy {
            return Err("busy");
        }
        Ok(send(match base {
            Some(revision) => Message::MobileCatalog(revision, op),
            None => Message::Subscription(op),
        }))
    };
    let for_profile = |profile, request| {
        if matches!(request, Request::CancelDelay) {
            return Ok(send(Message::ProfileProxy(profile, request)));
        }
        if s.tun_authorizing || s.library.busy {
            return Err("busy");
        }
        if s.phase == Phase::Idle {
            if session::groups_stale() {
                return Err("profile");
            }
            Ok(send(Message::MobilePreview {
                profile,
                revision: library_version,
                request,
            }))
        } else {
            Ok(send(Message::ProfileProxy(profile, request)))
        }
    };
    let proxy = |op| {
        if s.phase != Phase::Running {
            return Err("offline");
        }
        Ok(send(Message::Proxy(op)))
    };
    match call {
        Call::RetryLegacy {
            attempt,
            skip_history,
        } => Ok(send(Message::RetryLegacy {
            attempt,
            skip_history,
        })),
        Call::CachedExit { network, chinese } => Ok(super::exit::cached(&s, network, chinese)),
        Call::StartExit { network, refresh } => super::exit::start(&s, network, refresh),
        Call::ExitResult {
            token,
            network,
            chinese,
            reveal,
        } => Ok(super::exit::read(&s, network, token, chinese, reveal)),
        Call::ClearExit {} => {
            super::exit::clear();
            Ok(json!({}))
        }
        Call::Status {
            traffic,
            cached_day,
        } => {
            if let Some(progress) = s.legacy_load {
                let retry = match progress {
                    LegacyLoad::Reading => None,
                    LegacyLoad::Failed(attempt) | LegacyLoad::HistoryFailed(attempt) => {
                        Some(attempt)
                    }
                };
                #[cfg(target_os = "android")]
                let transfer = clashlite::platform::android::progress::migration();
                #[cfg(not(target_os = "android"))]
                let transfer = Value::Null;
                return Ok(
                    json!({"phase":"legacy","legacy_retry":retry,"transfer":transfer,
                   "legacy_history_failed":matches!(progress, LegacyLoad::HistoryFailed(_))}),
                );
            }
            let (groups, revision) = session::groups_view();
            let mut summary = overview(&s, groups.as_deref());
            summary["geo"] = geodata::state(&s.geo);
            summary["automatic"] = (s.library.busy && s.library.automatic).into();
            #[cfg(target_os = "android")]
            if s.geo.busy || s.library.busy {
                summary["transfer"] = json!(clashlite::platform::android::progress::current(
                    s.geo.busy,
                    s.library.busy,
                ));
            }
            if traffic {
                let day = clashlite::traffic::today();
                if let Some(daily) = usage::details(&s.traffic, day, cached_day) {
                    summary["traffic"] = daily;
                } else if s.traffic.is_computed() {
                    session::send(Message::RefreshTraffic);
                }
            }
            if clashlite::IS_RELEASE {
                summary["upgrade"] = upgrade::state(&s);
            }
            summary["rev"] = revision.into();
            summary["core_generation"] = s.core_generation.into();
            summary["providers_rev"] = session::providers_rev().into();
            summary["rules_rev"] = session::rules_rev().into();
            summary["results"] = library_version.into();
            summary["edit_floor"] = edit_floor.into();
            summary["removal_ticket"] = s.library.removal_ticket.into();
            summary["last_ok"] =
                json!(!s.save_failed && s.library.result.as_ref().is_some_and(|r| r.is_ok()));
            let notice = session::take_toast_event();
            if let Some((session::ToastLevel::Success, message)) = &notice
                && let Some(task) = completed_task(&s, message)
            {
                summary["completed_task"] = task.into();
            }
            put_notice(&mut summary, notice);
            Ok(summary)
        }
        Call::Logs {
            query,
            frame,
            offset,
        } => timeline::page(query, frame, offset),
        Call::LogReport { query, frame } => timeline::report(&s, query, frame),
        Call::LogSource {
            core,
            ascending,
            frame,
        } => timeline::source(&s, core, ascending, frame),
        Call::LogLine {
            query,
            frame,
            index,
        } => timeline::line(query, frame, index),
        Call::ClearLogs { confirmed } => {
            if !confirmed {
                return Err("invalid");
            }
            session::clear();
            timeline::release();
            Ok(json!({"cleared":true}))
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
        Call::Geodata { command } => Ok(send(geodata::change(&s.geo, command)?)),
        Call::GeoInterval { days } => {
            if s.geo.busy {
                return Err("busy");
            }
            if !matches!(days, 0 | 1 | 7 | 30) {
                return Err("invalid");
            }
            Ok(send(Message::Set(clashlite::preferences::Change::GeoDays(
                days,
            ))))
        }
        Call::RunDiagnosis {
            network,
            core_generation,
        } => diagnosis::begin(&s, network, core_generation),
        Call::Diagnosis { network, ticket } => diagnosis::read(&s, network, ticket),
        Call::CancelDiagnosis { ticket } => {
            diagnosis::cancel(ticket);
            Ok(json!({}))
        }
        Call::Checks { network, route } => Ok(checks::status(&s, network, route)),
        Call::RunChecks {
            network,
            indices,
            route,
            expect_proxy,
        } => {
            if s.bandwidth.running {
                return Err("busy");
            }
            checks::start(&s, network, indices, route, expect_proxy)
        }
        Call::CancelChecks {} => {
            checks::cancel();
            Ok(json!({}))
        }
        Call::Bandwidth { group, offset } => Ok(checks::bandwidth(&s, &group, offset)),
        Call::RunBandwidth {
            group,
            auto,
            confirmed,
            key,
        } => checks::begin_bandwidth(&s, group, auto, confirmed, &key),
        Call::CancelBandwidth {} => Ok(send(Message::Bandwidth(None))),
        Call::AppUpdate { command } => upgrade::handle(&s, command),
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
        #[cfg(target_os = "android")]
        Call::Migration { command } => migration::execute(command, &s),
        #[cfg(target_os = "android")]
        Call::MigrationFile { file } => {
            let path = picked_file(&file)?;
            let result = migration::scan(&s, &path);
            clashlite::platform::android::discard_picked_document(&path);
            result
        }
        #[cfg(target_os = "android")]
        Call::Cloud { command } => cloud::execute(*command, &s),
        #[cfg(target_os = "android")]
        Call::BackupDownload { revision, name } => {
            archives::download(&s, library_version, revision, name)
        }
        #[cfg(target_os = "android")]
        Call::BackupProgress { token } => archives::progress(token),
        #[cfg(target_os = "android")]
        Call::BackupExport { links } => archives::export(&s, links),
        #[cfg(target_os = "android")]
        Call::BackupPreview { file } => {
            let path = picked_file(&file)?;
            let result = archives::preview(&s, library_version, &path);
            clashlite::platform::android::discard_picked_document(&path);
            result
        }
        #[cfg(target_os = "android")]
        Call::BackupRestore { token, confirmed } => {
            archives::restore(&s, library_version, token, confirmed)
        }
        #[cfg(target_os = "android")]
        Call::BackupDrop { token } => {
            archives::cancel(token);
            Ok(json!({}))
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
        Call::Connections(query) => links::page(query),
        Call::PauseConnections {
            profile,
            core_generation,
            paused,
        } => {
            let profile = profile.parse().map_err(|_| "connection_stale")?;
            if !session::pause_mobile_connections(profile, core_generation, paused) {
                return Err("connection_stale");
            }
            if !paused {
                session::send(Message::Connections(0));
            }
            Ok(json!({"paused":paused}))
        }
        Call::RuleForConnection {
            profile,
            core_generation,
            id,
        } => {
            let (c, view) = checked_connections(&s, &profile, core_generation)?;
            if id.is_empty() {
                return Err("invalid");
            }
            let flow = view.rows.iter().find(|f| f.id == id).ok_or("invalid")?;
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
            policies::read(library_version, |view| {
                let mut choices = target_page(&c.routes, &view.targets, "", 0);
                choices["version"] = library_version.into();
                choices["site_target"] = json!(domain.as_ref().and_then(|d| c.routes.sites.get(d)));
                choices["app_target"] = json!(app.as_ref().and_then(|a| c.routes.apps.get(a)));
                choices["site"] = domain.into();
                choices["app"] = app.into();
                Ok(choices)
            })
        }
        Call::CloseConnection {
            profile,
            core_generation,
            id,
        } => {
            let (c, view) = checked_connections(&s, &profile, core_generation)?;
            if id.is_empty() || !view.rows.iter().any(|f| f.id == id) {
                return Err("invalid");
            }
            session::send(Message::ProfileCloseConnections {
                profile: c.id,
                core_generation,
                id: Some(id),
            });
            Ok(send(Message::Connections(0)))
        }
        Call::CloseAll {
            profile,
            core_generation,
            confirmed,
        } => {
            let (c, view) = checked_connections(&s, &profile, core_generation)?;
            if !confirmed || view.rows.is_empty() {
                return Err("invalid");
            }
            session::send(Message::ProfileCloseConnections {
                profile: c.id,
                core_generation,
                id: None,
            });
            Ok(send(Message::Connections(0)))
        }
        Call::Dns {} => Ok(network_settings::form(&s)),
        Call::CheckDnsEntries(draft) => Ok(draft.check()),
        Call::PreviewDns(draft) => network_settings::preview(&s, draft),
        Call::SaveDns(draft) => network_settings::save(&s, draft).map(send),
        Call::FlushDns {} => network_settings::flush(&s).map(send),
        Call::SecureDns { enabled } => {
            network_settings::change(&s, clashlite::preferences::Change::SecureDns(enabled))
                .map(send)
        }
        Call::AutoRestart { enabled } => {
            network_settings::change(&s, clashlite::preferences::Change::AutoRestart(enabled))
                .map(send)
        }
        Call::Maintenance { action, confirm } => network_settings::maintenance(&s, action, confirm),
        Call::Sniffer { enabled } => {
            network_settings::change(&s, clashlite::preferences::Change::Sniffer(enabled)).map(send)
        }
        Call::PortFallback { enabled } => {
            network_settings::change(&s, clashlite::preferences::Change::Fallback(enabled))
                .map(send)
        }
        Call::Ipv6 { enabled } => {
            network_settings::change(&s, clashlite::preferences::Change::Ipv6(enabled)).map(send)
        }
        Call::Profiles { offset } => {
            let batch = s.library.updates.as_ref();
            let mut page = projected_page(s.library.cards.iter(), offset, |c| {
                super::profiles::row(c, batch)
            });
            page["remote"] = s.library.cards.iter().filter(|c| c.remote).count().into();
            page["revision"] = library_version.into();
            page["removed"] = json!(s.library.removed);
            page["removal_ticket"] = s.library.removal_ticket.into();
            page["batch"] = batch.is_some().into();
            page["cancelling"] = s.library.cancelling.into();
            page["refreshing"] = json!(s.library.refreshing.map(|id| id.to_string()));
            page["failed"] = batch.map_or(0, |b| b.failed.len()).into();
            Ok(page)
        }
        Call::Providers { id, offset } => {
            let profile = active_card(&s, &id)?;
            let view = session::provider_view();
            let mut result = provider_page(
                view.rows.as_deref().map(Vec::as_slice).unwrap_or_default(),
                offset,
                &profile.routes,
            );
            result["version"] = library_version.into();
            let progress = view.progress;
            let (kind, name) = progress.busy.unzip();
            result["pending"] = (view.rows.is_none() && progress.error.is_none()).into();
            result["revision"] = view.revision.into();
            result["busy"] = name.into();
            result["busy_kind"] = json!(kind);
            result["ticket"] = progress.ticket.into();
            result["error"] = progress.error.into();
            Ok(result)
        }
        Call::ReloadProviders { id } => {
            require_active(&s, &id)?;
            if session::provider_progress().busy.is_some() {
                return Err("busy");
            }
            session::reload_providers();
            Ok(json!({}))
        }
        Call::UpdateProvider { id, kind, name } => {
            let profile = require_active(&s, &id)?;
            if session::provider_progress().busy.is_some() || s.library.busy {
                return Err("busy");
            }
            let list = session::providers().ok_or("busy")?;
            if !list
                .iter()
                .any(|p| p.kind == kind && p.name == name && p.vehicle == "HTTP")
            {
                return Err("invalid");
            }
            let ticket = session::begin_provider_update(Some(profile), kind, name).ok_or("busy")?;
            Ok(json!({"ticket":ticket}))
        }
        Call::NodeGroups { offset } => {
            let (groups, revision) = session::groups_view();
            let rows = groups.as_ref().map_or_else(Vec::new, |snapshot| {
                node_slice(
                    node_tabs(snapshot, snapshot.mode)
                        .skip(offset)
                        .map(group_label),
                    LIMIT - 256,
                )
            });
            Ok(json!({"revision":revision, "rows":rows}))
        }
        Call::Nodes {
            group,
            sort,
            hide,
            pinned,
            favorites_only,
            country,
            search,
            offset,
        } => {
            let (snapshot, revision) = session::groups_view();
            let Some(snapshot) = snapshot else {
                // A normal Refresh command can start the core. Ask the shared service
                // for a local preview only on first use, then wait for its revision.
                let preview = s.library.cards.iter().find(|p| p.active).filter(|_| {
                    offset == 0 && s.phase == Phase::Idle && session::error().is_none()
                });
                if let Some(profile) = preview {
                    session::send(Message::ProfileProxy(profile.id, Request::Refresh));
                }
                return Ok(json!({"rows":[],"groups":[],"count":0,"revision":revision,
                    "pending":preview.is_some() || s.phase == Phase::Starting}));
            };
            let mut result = node_page(
                &snapshot,
                &group,
                &search,
                offset,
                NodeFilters {
                    sort,
                    hide,
                    pinned,
                    favorites: Some(&s.favorites),
                    favorites_only,
                    country: country.as_deref(),
                },
            )?;
            result["revision"] = revision.into();
            if let Some(name) = result["group"].as_str() {
                let editable = s
                    .library
                    .cards
                    .iter()
                    .find(|c| c.active)
                    .is_some_and(|p| p.routes.groups.iter().any(|g| g.name == name));
                result["editable"] = editable.into();
            }
            Ok(result)
        }
        Call::Open { page } => {
            if page != Page::Files {
                config_check::release();
                enhance::release();
                document::release();
            }
            if page != Page::Logs {
                timeline::release();
            }
            session::set_page(page);
            if page != Page::Test {
                diagnosis::release();
            }
            if page != Page::Links {
                links::release();
                session::leave_mobile_connections();
            }
            if page == Page::Rules && s.library.cards.iter().any(|p| p.active) {
                // Rules are read from the current subscription, even before VPN startup.
                session::send(Message::ReadRules);
            }
            if s.phase == Phase::Idle
                && page == Page::Home
                && session::groups().is_none()
                && let Some(profile) = s.library.cards.iter().find(|p| p.active)
            {
                // Restore the saved chip after a cold launch. Never invoke Call::Refresh
                // (which would also start the local proxy).
                session::send(Message::ProfileProxy(profile.id, Request::Refresh));
            }
            if s.phase == Phase::Running {
                match page {
                    Page::Home | Page::Proxy | Page::Test => {
                        session::send(Message::Proxy(Request::Refresh))
                    }
                    Page::Links => session::send(Message::Connections(0)),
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
            .map_err(import_error)?;
            subscription(op)
        }
        Call::RevealLink { id } => {
            // Links stay out of every snapshot. Read only for an explicit, short-lived reveal.
            let id = card(&s, &id)?.id;
            let link = super::profiles::query(|tx| Message::ReadLink(id, tx))?.ok_or("profile")?;
            Ok(json!({"link":link}))
        }
        Call::ConfigCheck { id, command } => {
            config_check::handle(&s, library_version, &id, command)
        }
        Call::Document { id, command } => document::handle(&s, library_version, &id, command),
        Call::ProfileOptions { id, command } => {
            profile_options::handle(&s, library_version, &id, command)
        }
        Call::ProfileHistory { id } => {
            let id = card(&s, &id)?.id;
            let mut versions = super::profiles::versions(&super::profiles::history(id)?);
            versions["revision"] = library_version.into();
            Ok(versions)
        }
        Call::RestoreVersion { id, version, .. } => {
            let id = card(&s, &id)?.id;
            super::profiles::check_version(&super::profiles::history(id)?, &version)?;
            subscription(Operation::RestoreVersion { id, version })
        }
        Call::CopyProfile {
            id, version, name, ..
        } => {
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
        Call::UndoRemove { ticket } | Call::DismissRemoval { ticket }
            if ticket == 0 || s.library.removal_ticket != Some(ticket) =>
        {
            Err("profile")
        }
        Call::UndoRemove { ticket } => subscription(Operation::UndoRemove(ticket)),
        Call::DismissRemoval { .. } if s.library.busy => Err("busy"),
        Call::DismissRemoval { ticket } => Ok(send(Message::DismissRemoval(ticket))),
        Call::SelectProfile { id } => subscription(Operation::Select(card(&s, &id)?.id)),
        Call::Remove { id, .. } => subscription(Operation::Remove(card(&s, &id)?.id)),
        Call::Update { id, .. } => subscription(Operation::Update(card(&s, &id)?.id)),
        Call::Rename { id, name, .. } => {
            let c = card(&s, &id)?;
            subscription(super::profiles::edit(c, &name, c.interval)?)
        }
        Call::SetInterval { id, minutes, .. } => {
            let c = card(&s, &id)?;
            if !c.remote {
                return Err("profile");
            }
            subscription(super::profiles::edit(c, &c.name, minutes)?)
        }
        Call::UpdateMany { ids, .. } => {
            subscription(Operation::UpdateMany(super::profiles::ids(&s, ids, true)?))
        }
        Call::Merge { name, ids, .. } => {
            if ids.len() < 2 {
                return Err("invalid");
            }
            subscription(Operation::Merge {
                name: super::profiles::copy_name(&name)?,
                ids: super::profiles::ids(&s, ids, false)?,
            })
        }
        Call::RetryFailed { .. } => {
            let batch = s.library.updates.as_ref().ok_or("profile")?;
            let ids = batch.failed.iter().map(|(id, _)| id.to_string()).collect();
            subscription(Operation::UpdateMany(super::profiles::ids(&s, ids, true)?))
        }
        Call::UpdateAll { .. } => subscription(Operation::UpdateAll),
        Call::CancelUpdates { .. } => {
            if !s.library.busy || s.library.updates.is_none() || s.library.cancelling {
                return Err("busy");
            }
            Ok(send(Message::MobileCancelUpdates(library_version)))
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
        Call::Select { id, group, node } => {
            let profile = node_profile(&s, &id)?;
            if s.library.busy {
                return Err("busy");
            }
            let snapshot = session::groups().ok_or("offline")?;
            if !has_member(&snapshot, &group, &node)
                || !snapshot.groups.iter().any(|g| {
                    g.name == group
                        && (g.selectable() || (s.phase == Phase::Idle && g.can_preselect()))
                })
            {
                return Err("invalid");
            }
            for_profile(profile, Request::Select(group, node))
        }
        Call::Unpin { id, group } => {
            let profile = node_profile(&s, &id)?;
            if s.library.busy || !can_unpin(session::groups().as_deref().ok_or("offline")?, &group)
            {
                return Err("busy");
            }
            for_profile(profile, Request::Unpin(group))
        }
        Call::Favorite {
            id,
            group,
            node,
            enabled,
        } => {
            let profile = node_profile(&s, &id)?;
            let snapshot = session::groups().ok_or("offline")?;
            if s.library.busy || !has_member(&snapshot, &group, &node) {
                return Err("busy");
            }
            if s.favorites.contains(&node) == enabled {
                return Ok(json!({}));
            }
            for_profile(profile, Request::ToggleFavorite(node))
        }
        Call::Delay { .. } | Call::DelayNode { .. } if s.testing() || s.library.busy => Err("busy"),
        Call::Delay { id, group } => {
            let profile = node_profile(&s, &id)?;
            let current = session::groups().ok_or("offline")?;
            let available = if s.phase == Phase::Idle {
                !current.preview_targets(&group).is_empty()
            } else {
                current.groups.iter().any(|g| {
                    g.name == group
                        && g.shown(current.mode)
                        && g.members.iter().any(|n| !placeholder(&current, n))
                })
            };
            if !available {
                return Err("invalid");
            }
            for_profile(profile, Request::Delay(group))
        }
        Call::DelayNode { id, node } => {
            let profile = node_profile(&s, &id)?;
            let current = session::groups().ok_or("offline")?;
            if !current.nodes.contains_key(&node)
                || placeholder(&current, &node)
                || (s.phase == Phase::Idle && !current.nodes[&node].is_endpoint())
            {
                return Err("invalid");
            }
            for_profile(profile, Request::NodeDelay(node))
        }
        Call::CancelDelay { id } => {
            let profile = node_profile(&s, &id)?;
            for_profile(profile, Request::CancelDelay)
        }
        Call::Mode { mode } => proxy(Request::Mode(mode)),
        Call::Enhance {
            profile,
            revision,
            command,
        } => enhance::handle(&s, library_version, profile.as_deref(), revision, *command),
        Call::Overlay { id, command } => overlays::handle(&s, &id, library_version, *command),
        Call::Rules { id } => {
            let routes = &policies::active(&s, &id)?.routes;
            policies::read(library_version, |view| {
                let mut page = target_page(routes, &view.targets, "", 0);
                page["version"] = library_version.into();
                page["smart"] = json!(routes.smart.as_ref().map(|a| &a.settings));
                page["smart_defaults"] =
                    json!(smart::Settings::draft(smart::Preset::Mainland, None));
                page["smart_cached"] = routes
                    .smart
                    .as_ref()
                    .is_some_and(smart::Active::has_saved_revision)
                    .into();
                page["checked"] = json!(routes.smart.as_ref().map(|a| a.checked));
                Ok(page)
            })
        }
        Call::ProfileRules {
            id,
            search,
            category,
            changed,
            offset,
        } => {
            let profile = policies::active(&s, &id)?;
            policies::read(library_version, |view| {
                let mut page = policies::page(
                    &profile.routes,
                    &view.rules.items,
                    &search,
                    category,
                    changed,
                    offset,
                )?;
                page["revision"] = view.revision.into();
                page["version"] = library_version.into();
                Ok(page)
            })
        }
        Call::Retarget {
            id,
            slot,
            revision,
            target,
            ..
        } => {
            let profile = policies::active(&s, &id)?;
            let (rules, current) = session::rules_view();
            if current != revision {
                return Err("stale");
            }
            subscription(policies::retarget(profile, &rules.items, slot, target)?)
        }
        #[cfg(target_os = "android")]
        Call::SiteCorrection { id, host } => {
            let profile = policies::active(&s, &id)?;
            catalog::correction(&profile.routes, &host)
        }
        #[cfg(target_os = "android")]
        Call::ConvertSite {
            id,
            host,
            package,
            expected,
            bypass,
            ..
        } => {
            let profile = policies::active(&s, &id)?;
            let suggestion = catalog::correction(&profile.routes, &host)?;
            if suggestion["package"] != package
                || suggestion["target"] != expected
                || suggestion["bypass"] != bypass
            {
                return Err("stale");
            }
            subscription(Operation::ConvertSiteToApp {
                id: profile.id,
                host,
                package,
                expected_target: expected,
            })
        }
        Call::RefreshSmart { id, .. } => {
            let profile = policies::active(&s, &id)?;
            if profile.routes.smart.is_none() {
                return Err("stale");
            }
            subscription(Operation::RefreshSmart(profile.id))
        }
        Call::Targets { id, offset, search } => {
            let routes = &policies::active(&s, &id)?.routes;
            policies::read(library_version, |view| {
                Ok(target_page(routes, &view.targets, &search, offset))
            })
        }
        Call::Overrides {
            id,
            app,
            offset,
            search,
        } => {
            let routes = &policies::active(&s, &id)?.routes;
            let rules = if app { &routes.apps } else { &routes.sites };
            let mut page = override_page(rules, &search, offset);
            page["version"] = library_version.into();
            Ok(page)
        }
        Call::Route {
            id,
            app,
            value,
            target,
            ..
        } => {
            let id = policies::active(&s, &id)?.id;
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
        Call::SmartTarget {
            id,
            version,
            target,
        } => {
            if version != library_version {
                return Err("stale");
            }
            let routes = &policies::active(&s, &id)?.routes;
            policies::read(version, |view| {
                Ok(json!({"group": smart_group(routes, &view.targets, &target)}))
            })
        }
        Call::Smart { id, settings, .. } => {
            let profile = policies::active(&s, &id)?;
            if let Some(draft) = &settings {
                let view = session::routing_view();
                if view.version != library_version || !view.rules.loaded {
                    return Err("stale");
                }
                if smart_group(&profile.routes, &view.targets, &draft.target).is_none() {
                    return Err("smart_target_missing");
                }
            }
            subscription(Operation::Smart {
                id: profile.id,
                settings,
            })
        }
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
                .map_err(import_error)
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
            Ok(json!({"text":qr_draft(payload)?}))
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
        Call::Vpn { summary, offset } => scope::load(summary, offset),
        #[cfg(target_os = "android")]
        Call::BootReminder { enabled } => {
            use clashlite::platform::android;
            let dir = android::data_dir().ok_or("storage")?;
            let mut config = android::read_vpn_settings(dir)?;
            let previous = config.auto_connect_boot;
            if enabled && !android::can_post_boot_reminder() {
                return Err("notification");
            }
            android::set_auto_connect_on_boot(enabled).map_err(|_| "storage")?;
            config.auto_connect_boot = enabled;
            if android::save_vpn_settings(dir, &config).is_err() {
                let _ = android::set_auto_connect_on_boot(previous);
                return Err("storage");
            }
            Ok(json!({"accepted":true}))
        }
        #[cfg(target_os = "android")]
        Call::Mtu { mtu } => {
            use clashlite::platform::android;
            if s.network.tun() || s.tun_authorizing {
                return Err("busy");
            }
            if !(1280..=9000).contains(&mtu) {
                return Err("invalid");
            }
            let dir = android::data_dir().ok_or("storage")?;
            let mut config = android::read_vpn_settings(dir)?;
            config.mtu = mtu;
            android::save_vpn_settings(dir, &config).map_err(|_| "storage")?;
            Ok(json!({"accepted":true}))
        }
        #[cfg(target_os = "android")]
        Call::SaveVpn { chunk } => scope::save(&s, chunk),
    }
}

#[cfg(target_os = "android")]
pub(crate) mod catalog {
    use super::*;
    use clashlite::platform::android::{self, InstalledApp};
    use std::sync::{Arc, Mutex};

    struct Cache {
        revision: u64,
        rows: Option<Arc<[InstalledApp]>>,
    }
    static APPS: Mutex<Cache> = Mutex::new(Cache {
        revision: 1,
        rows: None,
    });

    pub fn clear() {
        let mut cache = APPS.lock().unwrap_or_else(|e| e.into_inner());
        cache.revision = cache.revision.wrapping_add(1);
        cache.rows = None;
    }

    fn directory(refresh: bool) -> Result<(u64, Arc<[InstalledApp]>)> {
        if refresh {
            clear();
        }
        let revision = {
            let cache = APPS.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(rows) = &cache.rows {
                return Ok((cache.revision, rows.clone()));
            }
            cache.revision
        };
        // Never hold a lock across PackageManager IPC. A scan which ends
        // after UI teardown must not repopulate the released catalog.
        let mut items = android::list_installed_apps();
        items.sort_by_cached_key(|item| (item.label.to_lowercase(), item.package.clone()));
        let mut cache = APPS.lock().unwrap_or_else(|e| e.into_inner());
        if cache.revision != revision {
            return Err("stale");
        }
        Ok((
            revision,
            cache.rows.get_or_insert_with(|| items.into()).clone(),
        ))
    }

    /// Look up only the explicitly opened website. Never convert by display name,
    /// fuzzy package prefix or the UID of a second app.
    pub(super) fn correction(routes: &clashlite::routing::Routes, host: &str) -> Result<Value> {
        if !routes.sites.contains_key(host) {
            return Err("stale");
        }
        let cache = APPS.lock().unwrap_or_else(|e| e.into_inner()).rows.clone();
        let config = android::read_vpn_settings(android::data_dir().ok_or("storage")?)?;
        let Some((app, target, bypass)) = config.site_suggestion(
            routes,
            host,
            cache.as_deref().unwrap_or_default(),
            android::lookup_installed_app,
        ) else {
            return Ok(json!({}));
        };
        Ok(json!({"package":app.package,"label":app.label,"target":target,"bypass":bypass}))
    }

    pub(super) fn warning(package: &str) -> Result<Option<clashlite::routing::AppWarning>> {
        let config = android::read_vpn_settings(android::data_dir().ok_or("storage")?)?;
        Ok(config.assignment_warning(package, android::package_identity(package)))
    }

    pub(super) fn page(
        search: &str,
        system: bool,
        refresh: bool,
        offset: usize,
        selected: Option<Vec<String>>,
    ) -> Result<Value> {
        // Keep the directory available for explicit repair of an invalid scope.
        let config = match android::read_vpn_settings(android::data_dir().ok_or("storage")?) {
            Ok(config) => config,
            Err("scope_invalid") => android::blocked_vpn_settings(),
            Err(error) => return Err(error),
        };
        let (revision, apps) = directory(refresh)?;
        if let Some(selected) = selected {
            if selected.len() > PAGE_SIZE || offset != 0 {
                return Err("invalid");
            }
            let rows = android::selected_apps(&apps, &selected, search, |name| {
                android::lookup_installed_app(name).map(|v| v.0)
            }).into_iter().map(|(row,missing)| json!({
                "package":row.package, "label":row.label, "missing":missing, "shared_uid":row.shared_uid
            })).collect::<Vec<_>>();
            return Ok(json!({"count":rows.len(),"rows":rows,"revision":revision}));
        }
        let items = config.app_rows(&apps, search, system, |name| {
            android::lookup_installed_app(name).map(|p| p.0)
        });
        let mut response = projected_page(items.into_iter(), offset, |(row, missing)| {
            let mut value = json!(row);
            value["missing"] = missing.into();
            value
        });
        response["revision"] = revision.into();
        Ok(response)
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
mod tests;
