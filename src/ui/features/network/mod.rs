//! DNS/TUN advanced settings panel styled with Clash Lite's native card and
//! setting-row primitives. Reads the network snapshot and emits `Message::Feature`
//! intents only; every edit and transition goes through the backend state machine.

use crate::ui::components::{
    CHECK, CONTROL_RADIUS, SegmentSpec, TEXT_CAPTION, TEXT_SMALL, TEXT_TITLE, accent, action, card,
    chevron, compact, control, danger_action, danger_color, divider, edge, hover_fill,
    icon_tooltip, ink, mint, modal_close, muted, primary_action, section_header, selected_fill,
    setting_row, setting_toggle, sliding_segmented, status_badge, surface, surface_alt, symbol,
    toggle_track, warn_color, weight_semibold,
};
use crate::ui_shared::tokens::{NETWORK_DIALOG_HEIGHT, NETWORK_DIALOG_WIDTH};
use clashlite::features::common::{FeatureCommand, RequestEnvelope};
use clashlite::service::Message;
use nsh_base::button;
use nsh_core::prelude::*;
use serde_json::{Value, json};
use std::cell::Cell;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

fn loc(key: &'static str) -> &'static str {
    clashlite::i18n::feature_tr(clashlite::i18n::feature_locales::NETWORK, key).unwrap_or(key)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum NetTab {
    Dns,
    Tun,
}

// Only the mounted dialog may consume the shell's Escape event.
thread_local! {
    static ACTIVE_DIALOG: Cell<Option<DialogState>> = const { Cell::new(None) };
}

#[derive(Clone, Copy)]
struct DialogState {
    owner: Owner,
    snapshot: Signal<Arc<Value>>,
    page_revision: Signal<u64>,
    tab: Signal<NetTab>,
    picker: Signal<bool>,
    ticket: Signal<u64>,
}

impl DialogState {
    // Poll only briefly after an intent. Keep the focused text input
    // mounted while the service validates successive edits.
    fn refresh_after(self, ticket: u64, attempts: u8, reload: bool) {
        self.owner.run(move || {
            set_timeout(std::time::Duration::from_millis(80), move || {
                if !self.owner.is_live() || self.ticket.get_untracked() != ticket {
                    return;
                }
                let next = clashlite::features::network::snapshot();
                let prev = self.snapshot.get_untracked();
                if *prev != next {
                    let focus = &next["view"]["focus_path"];
                    if focus != &prev["view"]["focus_path"]
                        && let Some(path) = focus.as_str()
                    {
                        if path.starts_with("dns") || path == "ipv6" {
                            self.tab.set(NetTab::Dns);
                        } else if path.starts_with("tun") {
                            self.tab.set(NetTab::Tun);
                        }
                    }
                    let rebuild = [
                        "/profile/id",
                        "/view/focus_path",
                        "/view/policy_search",
                        "/draft/tun/interface",
                        "/draft/tun/auto_detect_interface",
                        "/draft/tun/stack",
                        "/draft/tun/ipv6_route",
                        "/draft/tun/strict_route",
                        "/draft/tun/auto_route",
                        "/draft/dns/enhanced_mode",
                        "/draft/dns/respect_rules",
                        "/draft/dns/fallback_filter/geoip",
                        "/draft/ipv6",
                    ]
                    .iter()
                    .any(|path| prev.pointer(path) != next.pointer(path))
                        || prev["draft"]["dns"]["policy"].as_array().map(Vec::len)
                            != next["draft"]["dns"]["policy"].as_array().map(Vec::len)
                        || (next["draft"] != prev["draft"]
                            && (reload || next["source"] != "custom"));
                    self.snapshot.set(Arc::new(next));
                    if rebuild {
                        self.page_revision
                            .set(self.page_revision.get_untracked() + 1);
                    }
                }
                if attempts > 1 {
                    self.refresh_after(ticket, attempts - 1, reload);
                }
            });
        });
    }
}

pub(crate) fn handle_escape() -> bool {
    if let Some(state) = ACTIVE_DIALOG.with(Cell::get)
        && state.picker.get_untracked()
    {
        state.picker.set(false);
        return true;
    }
    false
}

/// Display label for a raw interface value: localized for automatic
/// detection, the exact name for known/current values, and the entered
/// value labelled as such for a hand-typed name.
fn iface_display(raw: &str, known: &[String], current: &str) -> String {
    if raw.is_empty() || raw == "auto" {
        loc("interface_auto").to_owned()
    } else if known.iter().any(|n| n == raw) || raw == current {
        raw.to_owned()
    } else {
        format!("{}「{}」", loc("interface_custom"), raw)
    }
}

#[derive(Clone)]
struct Ctx {
    profile_id: Option<String>,
    revision: u64,
    base: std::cell::RefCell<Arc<Value>>,
}

impl Ctx {
    fn from_snapshot(s: &Value) -> Self {
        Self {
            profile_id: s["profile"]["id"].as_str().map(str::to_owned),
            revision: s["profile"]["revision"].as_u64().unwrap_or(0),
            base: std::cell::RefCell::new(Arc::new(s["draft"].clone())),
        }
    }
    fn edit(&self, draft: Value) {
        let mut patch = Vec::new();
        diff_leaves(&self.base.borrow(), &draft, &mut Vec::new(), &mut patch);
        if !patch.is_empty() {
            // Each input owns a clone of Ctx. Its next keystroke is based
            // on the previous value it submitted, even when reverting it.
            self.base.replace(Arc::new(draft));
            send(self, "edit", json!({ "patch": patch }));
        }
    }
}

use crate::ui_shared::network::diff_leaves;

thread_local! {
    // Kept between rebuilds so post-render reveal targets the row actually committed.
    static POLICY_FOCUS_REF: Cell<Option<ElementRef>> = const { Cell::new(None) };
}

fn next_request_id() -> String {
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0);
    format!("network-ui-{now}-{n}")
}

fn send(ctx: &Ctx, action_name: &str, payload: Value) {
    let fresh = clashlite::features::network::snapshot();
    let same_profile = fresh["profile"]["id"].as_str() == ctx.profile_id.as_deref();
    let revision = if same_profile {
        fresh["profile"]["revision"]
            .as_u64()
            .unwrap_or(ctx.revision)
    } else {
        ctx.revision
    };
    let envelope = RequestEnvelope::new(next_request_id(), ctx.profile_id.clone(), revision);
    let cmd = FeatureCommand::new("network", action_name, envelope, payload);
    clashlite::session::send(Message::Feature(cmd));
    if let Some(state) = ACTIVE_DIALOG.with(Cell::get) {
        let ticket = state.ticket.get_untracked() + 1;
        state.ticket.set(ticket);
        state.refresh_after(
            ticket,
            6,
            matches!(
                action_name,
                "reset_defaults" | "source" | "discard" | "migrate" | "load_native"
            ),
        );
    }
}

fn get<'a>(v: &'a Value, path: &str) -> &'a Value {
    let mut cur = v;
    for p in path.split('.') {
        let next = match p.parse::<usize>() {
            Ok(i) => cur.get(i),
            Err(_) => cur.get(p),
        };
        cur = next.unwrap_or(&Value::Null);
    }
    cur
}

fn join_lines(v: &Value) -> String {
    v.as_array()
        .map(|a| {
            a.iter()
                .map(|x| {
                    x.as_str()
                        .map(str::to_owned)
                        .unwrap_or_else(|| x.to_string())
                })
                .collect::<Vec<_>>()
                .join("\n")
        })
        .unwrap_or_else(|| v.as_str().unwrap_or("").to_owned())
}

fn parse_lines(s: &str) -> Vec<Value> {
    s.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| Value::String(l.to_owned()))
        .collect()
}

fn scalar_text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

fn preview_value(v: &Value) -> String {
    let s = match v {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    };
    if s.chars().count() > 140 {
        format!("{}…", s.chars().take(140).collect::<String>())
    } else {
        s
    }
}

fn rows_stack(rows: Vec<AnyElement>) -> View {
    let mut body = view().py_1();
    for (n, row) in rows.into_iter().enumerate() {
        if n > 0 {
            body = body.child(divider());
        }
        body = body.child(row);
    }
    body
}

fn field_block(label: &'static str, hint: Option<&'static str>, field: AnyElement) -> AnyElement {
    view()
        .flex_col()
        .gap_2()
        .py(px(12.))
        .w_full()
        .min_w(px(0.))
        .child(
            view()
                .flex_col()
                .gap(px(2.))
                .child(text(loc(label)).text_color(ink()))
                .when_some(hint, |v, h| {
                    v.child(text(loc(h)).text_size(px(TEXT_CAPTION)).text_color(muted()))
                }),
        )
        .child(field)
        .into_element()
}

fn text_field(
    initial: String,
    hint: &'static str,
    multiline: bool,
    submit: impl Fn(String) + 'static,
) -> AnyElement {
    let value: Signal<String> = signal(initial);
    let field = nsh_base::input()
        .value(move || value.get())
        .on_change(move |v: &str| {
            value.set(v.to_owned());
            submit(v.to_owned());
        })
        .placeholder(hint)
        .w_full()
        .min_w(px(0.))
        .rounded(px(CONTROL_RADIUS))
        .border_1()
        .border_color(edge())
        .bg(control())
        .px_3();
    let field = if multiline {
        field.multiline(true).min_h(px(64.)).py_2()
    } else {
        field.h(px(34.))
    };
    field.into_element()
}

fn inline_input(
    initial: String,
    hint: &'static str,
    width: f32,
    submit: impl Fn(String) + 'static,
) -> AnyElement {
    view()
        .w(px(width))
        .max_w_full()
        .min_w(px(0.))
        .child(text_field(initial, hint, false, submit))
        .into_element()
}

fn atomic_button(
    ctx: &Ctx,
    label: &'static str,
    enabled: bool,
    action_name: &'static str,
    payload: Value,
    primary: bool,
) -> AnyElement {
    let ctx = ctx.clone();
    if primary {
        primary_action(loc(label), enabled, move || {
            send(&ctx, action_name, payload.clone())
        })
        .into_element()
    } else {
        action(loc(label), enabled, move || {
            send(&ctx, action_name, payload.clone())
        })
        .into_element()
    }
}

fn summary_badge(snap: &Value) -> (&'static str, AdaptiveColor) {
    let status = clashlite::session::status();
    let applied = status.dns.custom
        && status.dns.advanced.as_ref().is_some_and(|s| {
            clashlite::features::network::model_digest(s) == snap["preview"]["settings_digest"]
        });
    if snap["valid"].as_bool() == Some(false) {
        (loc("status_invalid"), danger_color())
    } else if applied && snap["is_dirty"].as_bool() != Some(true) {
        (loc("status_applied"), mint())
    } else if snap["preview_valid"].as_bool() == Some(true) {
        (loc("preview_ready"), accent())
    } else if snap["is_dirty"].as_bool() == Some(true) {
        (loc("status_dirty"), warn_color())
    } else if snap["has_saved"].as_bool() == Some(true) {
        (loc("status_saved"), accent())
    } else {
        (loc("status_not_applied"), muted())
    }
}

/// Settings-source selector in the scrolling body. It
/// applies to both dialog pages, so it stays outside the tab bodies.
fn source_row(ctx: &Ctx, snap: &Value) -> AnyElement {
    let current = snap["source"].as_str().unwrap_or("recommended");
    let source_desc = match current {
        "inherit" => loc("source_desc_inherit"),
        "custom" => loc("source_desc_custom"),
        _ => loc("source_desc_recommended"),
    };
    let source_bar = sliding_segmented(
        "network-source-bar",
        [
            ("recommended", "source_recommended"),
            ("inherit", "source_inherit"),
            ("custom", "source_custom"),
        ]
        .into_iter()
        .map(|(id, label_key)| {
            let ctx2 = ctx.clone();
            SegmentSpec::new(loc(label_key), current == id, true, move || {
                send(&ctx2, "source", json!({ "source": id }));
            })
        })
        .collect(),
    );

    setting_row(
        loc("source_label"),
        Some(source_desc.to_owned()),
        source_bar,
    )
    .into_element()
}

fn secondary_actions(ctx: &Ctx, snap: &Value, current_profile: Option<u64>) -> AnyElement {
    let mut actions = view().flex_row().flex_wrap().items_center().gap_2();
    let enabled = |key: &str| snap["can"][key] == true;
    let load_ctx = ctx.clone();
    if enabled("cancel") {
        actions = actions.child(atomic_button(
            ctx,
            "action_cancel",
            true,
            "cancel",
            Value::Null,
            false,
        ));
    }
    if enabled("retry") {
        actions = actions.child(atomic_button(
            ctx,
            "action_retry",
            true,
            "retry",
            Value::Null,
            false,
        ));
    }
    if enabled("discard") {
        actions = actions.child(atomic_button(
            ctx,
            "action_discard",
            true,
            "discard",
            Value::Null,
            false,
        ));
    }
    actions = actions.child(view().flex_1());
    actions = actions.child(
        action(
            clashlite::i18n::t().studio.load_current,
            current_profile.is_some() && snap["is_dirty"] != true,
            move || send(&load_ctx, "load_native", json!({ "id": current_profile })),
        )
        .into_element(),
    );
    actions = actions.child(atomic_button(
        ctx,
        "action_reset",
        enabled("reset"),
        "reset_defaults",
        Value::Null,
        false,
    ));
    actions.into_element()
}

/// Fixed footer actions: provenance/YAML toggles on the left, the key
/// draft operations on the right with Apply last. Every action the old
/// overview card offered stays reachable here.
fn footer_actions(ctx: &Ctx, snap: &Value, tools: AnyElement) -> AnyElement {
    let can = &snap["can"];
    let enabled = |k: &str| can[k].as_bool().unwrap_or(false);
    let can_apply = enabled("apply");
    let digest = snap["preview"]["digest"].as_str().unwrap_or("").to_owned();

    let mut actions = view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(tools);
    actions = actions.child(view().flex_1());
    // Key draft flow last, with the confirming Apply action at the right end.
    actions = actions.child(atomic_button(
        ctx,
        "action_save",
        enabled("save"),
        "save",
        Value::Null,
        enabled("save"),
    ));
    actions = actions.child(atomic_button(
        ctx,
        "action_preview",
        enabled("preview"),
        "preview",
        Value::Null,
        !enabled("save") && enabled("preview") && !can_apply,
    ));
    actions = actions.child(atomic_button(
        ctx,
        "action_apply",
        can_apply,
        "apply",
        json!({ "digest": digest }),
        can_apply,
    ));
    actions.into_element()
}

/// Only surface active alerts, host errors, or failure messages when present.
fn status_alerts(snap: &Value) -> Vec<AnyElement> {
    let mut body: Vec<AnyElement> = Vec::new();
    let status = clashlite::session::status();
    if status.save_failed {
        body.push(
            text(clashlite::i18n::t().service.save_failed)
                .text_size(px(TEXT_CAPTION))
                .text_color(warn_color())
                .into_element(),
        );
    }
    let technical = snap["view"]["diagnostics_details"]
        .as_bool()
        .unwrap_or(false);
    let host = &snap["host"];
    if host["degraded"].as_str().is_some() {
        body.push(
            text(format!(
                "{}: {}",
                loc("reason_iface_unavailable"),
                scalar_text(&host["degraded"])
            ))
            .text_size(px(TEXT_CAPTION))
            .text_color(danger_color())
            .into_element(),
        );
    }
    if host["pending_recovery"].as_bool().unwrap_or(false) {
        body.push(
            text(loc("reason_host_recovery"))
                .text_size(px(TEXT_CAPTION))
                .text_color(warn_color())
                .into_element(),
        );
    }
    if let Some(f) = snap.get("last_failure").filter(|v| v.is_object()) {
        let code = scalar_text(&f["code"]);
        let detail = if technical {
            format!(" ({code})")
        } else {
            String::new()
        };
        body.push(
            text(format!(
                "{}: {}{} · {}",
                loc("last_failure"),
                diagnostic_hint(&code),
                detail,
                loc("retry_hint"),
            ))
            .text_color(danger_color())
            .text_size(px(TEXT_CAPTION))
            .into_element(),
        );
    }
    for n in snap["notices"].as_array().into_iter().flatten() {
        let code = scalar_text(n);
        let detail = if technical {
            format!(" ({code})")
        } else {
            String::new()
        };
        body.push(
            text(format!("{}{}", diagnostic_hint(&code), detail))
                .text_size(px(TEXT_CAPTION))
                .text_color(warn_color())
                .into_element(),
        );
    }
    body
}

/// Human names for the structured field paths shown in provenance and
/// diagnostics. Raw paths remain available in the folded technical details.
fn field_label(path: &str) -> &'static str {
    let base = path.split('[').next().unwrap_or(path);
    match base {
        "dns.nameserver" => loc("field_dns_nameserver"),
        "dns.fallback" => loc("field_dns_fallback"),
        "dns.policy" => loc("field_dns_policy"),
        "dns.enhanced_mode" => loc("field_dns_enhanced_mode"),
        "dns.fake_ip_range" => loc("field_dns_fake_ip_range"),
        "dns.fake_ip_filter" => loc("field_dns_fake_ip_filter"),
        "dns.default_nameserver" => loc("field_dns_default_nameserver"),
        "dns.proxy_server_nameserver" => loc("field_dns_proxy_nameserver"),
        "dns.direct_nameserver" => loc("field_dns_direct_nameserver"),
        "dns.respect_rules" => loc("field_dns_respect_rules"),
        "dns.fallback_filter" => loc("field_dns_fallback_filter"),
        "dns.ipv6" | "ipv6" => loc("field_dns_ipv6"),
        "tun.stack" => loc("field_tun_stack"),
        "tun.auto_route" => loc("field_tun_auto_route"),
        "tun.auto_detect_interface" => loc("field_tun_auto_detect"),
        "tun.strict_route" => loc("field_tun_strict_route"),
        "tun.dns_hijack" => loc("field_tun_dns_hijack"),
        "tun.route_exclude_address" => loc("field_tun_route_exclude"),
        "tun.mtu" => loc("field_tun_mtu"),
        "tun.interface" => loc("field_tun_interface"),
        "tun.ipv6_route" => loc("field_tun_ipv6_route"),
        "tun.device" => loc("field_tun_device"),
        _ => loc("field_other"),
    }
}

/// Map backend diagnostic codes to a user-facing, localized action hint.
/// The code and English engine text are kept only in folded technical details.
fn diagnostic_hint(code: &str) -> &'static str {
    match code {
        "settings.invalid_type" | "settings.unknown_field" => loc("diag_settings"),
        "dns.nameserver_empty" => loc("diag_dns_required"),
        "dns.too_many" => loc("diag_dns_too_many"),
        "dns.server_empty"
        | "dns.server_scheme"
        | "dns.server_port"
        | "dns.server_userinfo"
        | "dns.server_syntax"
        | "dns.duplicate_server"
        | "dns.default_server_not_ip" => loc("diag_dns_server"),
        "dns.bootstrap_cycle" => loc("diag_dns_bootstrap"),
        "dns.policy_pattern" => loc("diag_dns_policy_pattern"),
        "dns.policy_empty" => loc("diag_dns_policy_empty"),
        "dns.policy_duplicate" => loc("diag_dns_policy_duplicate"),
        "dns.enhanced_mode" => loc("diag_dns_mode"),
        "dns.fake_ip_range_invalid" => loc("diag_dns_fake_ip_range"),
        "dns.fake_ip_conflict_route" | "dns.fake_ip_conflict_resolver" => {
            loc("diag_dns_fake_ip_conflict")
        }
        "dns.fake_ip_filter_invalid" | "dns.duplicate_pattern" => loc("diag_dns_fake_ip_filter"),
        "dns.fallback_filter_ipcidr"
        | "dns.fallback_filter_domain"
        | "dns.fallback_filter_geoip_code" => loc("diag_dns_fallback_filter"),
        "dns.respect_rules_needs_server" => loc("diag_dns_respect_rules"),
        "dns.ipv6_disabled_warning" => loc("diag_dns_ipv6_disabled"),
        "dns.inherit_empty" => loc("diag_dns_inherit_empty"),
        "tun.stack" => loc("diag_tun_stack"),
        "tun.cidr_invalid" => loc("diag_tun_cidr_invalid"),
        "tun.cidr_duplicate" => loc("diag_tun_cidr_duplicate"),
        "tun.cidr_overlap" => loc("diag_tun_cidr_overlap"),
        "tun.excludes_all" => loc("diag_tun_excludes_all"),
        "tun.mtu_invalid" => loc("diag_tun_mtu"),
        "tun.mtu_ipv6" => loc("diag_tun_mtu_ipv6"),
        "tun.dns_hijack" => loc("diag_tun_dns_hijack"),
        "tun.interface_conflict" => loc("diag_tun_interface_conflict"),
        "tun.interface_auto_requires_detection" => loc("diag_tun_interface_auto"),
        "tun.unknown_interface" => loc("diag_tun_unknown_interface"),
        "tun.device" => loc("diag_tun_device"),
        "tun.ipv6_route_disabled" => loc("diag_tun_ipv6_route_disabled"),
        "platform.tun_unavailable" => loc("diag_platform_tun"),
        "platform.fake_ip_unavailable" => loc("diag_platform_fake_ip"),
        "platform.ipv6_unavailable" => loc("diag_platform_ipv6"),
        "validation.failed" => loc("diag_validation_failed"),
        "revision.conflict" | "edit.conflict" | "candidate.stale" | "candidate.conflict" => {
            loc("diag_edit_conflict")
        }
        "preview.missing" => loc("diag_preview_missing"),
        "preview.expired" => loc("diag_preview_expired"),
        "preview.stale" | "preview.digest_mismatch" | "preview.digest_missing" => {
            loc("diag_preview_stale")
        }
        "compat.authorization_required"
        | "compat.authorization_expired"
        | "compat.authorization_invalid"
        | "compat.authorization_mismatch"
        | "compat.host_only" => loc("diag_authorization"),
        "compat.adoption_required" => loc("diag_adoption"),
        "host.permission_denied" => loc("diag_host_permission"),
        "host.interface_unavailable" => loc("diag_interface_unavailable"),
        "host.recovery_required" => loc("diag_host_recovery"),
        "host.external_conflict" | "host.external_preserved" => loc("diag_external_changed"),
        "host.partial_failure" | "host.interrupted" => loc("diag_partial_failure"),
        "draft.unsaved" => loc("diag_draft_unsaved"),
        "state.write_failed" => loc("diag_state_write_failed"),
        "profile.mismatch" => loc("diag_profile_mismatch"),
        "invalid_payload" => loc("diag_invalid_payload"),
        "plan.failed" => loc("diag_plan_failed"),
        "retry.nothing" => loc("diag_retry_nothing"),
        "request_id_conflict" => loc("diag_request_conflict"),
        "migration.invalid_yaml" | "migration.invalid_legacy" | "migration.unsupported_shape" => {
            loc("diag_migration")
        }
        _ => loc("diag_generic"),
    }
}

fn diagnostics_card(ctx: &Ctx, snap: &Value) -> Option<AnyElement> {
    let focus_path = snap["view"]["focus_path"].as_str().unwrap_or("").to_owned();
    let diags = snap["diagnostics"].as_array().cloned().unwrap_or_default();
    if diags.is_empty() && focus_path.is_empty() {
        return None;
    }
    let mut body = view().gap_2().child(section_header(
        loc("diagnostics_title"),
        None,
        (!focus_path.is_empty()).then(|| {
            let ctx2 = ctx.clone();
            compact(loc("clear_focus"), true, move || {
                send(&ctx2, "view", json!({ "focus_path": "" }));
            })
            .into_element()
        }),
    ));
    if !focus_path.is_empty() {
        let label = field_label(&focus_path);
        let shown = if snap["view"]["diagnostics_details"]
            .as_bool()
            .unwrap_or(false)
        {
            format!("{label} · {focus_path}")
        } else {
            label.to_owned()
        };
        body = body.child(
            text(format!("{}: {shown}", loc("focus_is")))
                .text_size(px(TEXT_CAPTION))
                .text_color(warn_color()),
        );
    }
    let details = snap["view"]["diagnostics_details"]
        .as_bool()
        .unwrap_or(false);
    body = body.child(fold_toggle(
        ctx,
        "diagnostics_details",
        details,
        "diagnostics_details_open",
        "diagnostics_details_close",
    ));
    for d in diags {
        let severity = d["severity"].as_str().unwrap_or("info").to_owned();
        let color = if severity == "blocking" || severity == "error" {
            danger_color()
        } else {
            warn_color()
        };
        let path = d["path"].as_str().unwrap_or("").to_owned();
        let code = scalar_text(&d["code"]);
        let hint = diagnostic_hint(&code);
        let title = if path.is_empty() {
            hint.to_owned()
        } else {
            format!("{hint} · {}", field_label(&path))
        };
        let raw_detail = format!("{code} · {path} · {}", scalar_text(&d["message"]));
        let locate = (!path.is_empty()).then(|| {
            let ctx2 = ctx.clone();
            let path2 = path.clone();
            compact(loc("locate"), true, move || {
                send(&ctx2, "view", json!({ "focus_path": path2 }));
            })
            .into_element()
        });
        body = body.child(
            view()
                .flex_row()
                .items_center()
                .gap_3()
                .p_3()
                .w_full()
                .min_w(px(0.))
                .rounded(px(CONTROL_RADIUS))
                .bg(surface_alt())
                .border_1()
                .border_color(color)
                .child(
                    view()
                        .flex_1()
                        .min_w(px(0.))
                        .gap_1()
                        .child(
                            text(title)
                                .font_weight(FontWeight::MEDIUM)
                                .text_size(px(TEXT_SMALL))
                                .text_color(color),
                        )
                        .when(details, |v| {
                            v.child(
                                text(raw_detail)
                                    .text_size(px(TEXT_CAPTION))
                                    .text_color(muted()),
                            )
                        }),
                )
                .when_some(locate, |v, btn| v.child(btn)),
        );
    }
    Some(card(body).into_element())
}

fn dns_section(ctx: &Ctx, draft: &Value) -> AnyElement {
    let mut rows: Vec<AnyElement> = Vec::new();
    let current_mode = draft["dns"]["enhanced_mode"].as_str().unwrap_or("inherit");
    let mode_bar = sliding_segmented(
        "network-dns-mode",
        ["inherit", "redir-host", "fake-ip"]
            .into_iter()
            .map(|mode| {
                let c2 = ctx.clone();
                let d2 = draft.clone();
                let label = match mode {
                    "inherit" => loc("mode_inherit"),
                    "fake-ip" => loc("mode_fake_ip"),
                    _ => loc("mode_redir_host"),
                };
                let enabled = mode != "fake-ip" || clashlite::dns::FAKE_IP_SUPPORTED;
                SegmentSpec::new(label, current_mode == mode, enabled, move || {
                    let mut d = d2.clone();
                    d["dns"]["enhanced_mode"] = json!(mode);
                    c2.edit(d);
                })
            })
            .collect(),
    );
    rows.push(
        setting_row(
            loc("dns_enhanced"),
            (!clashlite::dns::FAKE_IP_SUPPORTED).then(|| loc("fake_ip_unsupported").to_owned()),
            mode_bar,
        )
        .into_element(),
    );

    let c2 = ctx.clone();
    let d2 = draft.clone();
    rows.push(
        setting_toggle(
            loc("dns_respect_rules"),
            None,
            draft["dns"]["respect_rules"].as_bool().unwrap_or(false),
            true,
            move || {
                let mut d = d2.clone();
                let next = !d["dns"]["respect_rules"].as_bool().unwrap_or(false);
                d["dns"]["respect_rules"] = json!(next);
                c2.edit(d);
            },
        )
        .into_element(),
    );

    let c2 = ctx.clone();
    let d2 = draft.clone();
    rows.push(
        setting_toggle(
            loc("dns_ipv6"),
            None,
            draft["ipv6"].as_bool().unwrap_or(true),
            true,
            move || {
                let mut d = d2.clone();
                let next = !d["ipv6"].as_bool().unwrap_or(true);
                d["ipv6"] = json!(next);
                c2.edit(d);
            },
        )
        .into_element(),
    );

    let c2 = ctx.clone();
    let d2 = draft.clone();
    rows.push(
        setting_row(
            loc("dns_fake_ip_range"),
            None,
            inline_input(
                scalar_text(get(draft, "dns.fake_ip_range")),
                "198.18.0.1/16",
                220.,
                move |text| {
                    let mut d = d2.clone();
                    d["dns"]["fake_ip_range"] = Value::String(text);
                    c2.edit(d);
                },
            ),
        )
        .into_element(),
    );

    for (label, key) in [
        ("dns_nameserver", "nameserver"),
        ("dns_fallback", "fallback"),
        ("dns_default", "default_nameserver"),
        ("dns_proxy", "proxy_server_nameserver"),
        ("dns_direct", "direct_nameserver"),
        ("dns_fake_ip_filter", "fake_ip_filter"),
    ] {
        let path = format!("dns.{key}");
        let is_nameserver = key == "nameserver";
        let raw_initial = join_lines(get(draft, &path));
        // Keep the internal "system" fallback out of the user-facing resolver list;
        // clearing the box restores ["system"] so validation and bootstrap stay valid.
        let initial = if is_nameserver && raw_initial.trim() == "system" {
            String::new()
        } else {
            raw_initial
        };
        let c2 = ctx.clone();
        let d2 = draft.clone();
        let field = text_field(initial, loc("list_hint"), true, move |text| {
            let mut d = d2.clone();
            let lines = parse_lines(&text);
            d["dns"][key] = if is_nameserver && lines.is_empty() {
                json!(["system"])
            } else {
                json!(lines)
            };
            c2.edit(d);
        });
        rows.push(field_block(label, Some("list_hint"), field));
    }

    view()
        .w_full()
        .min_w(px(0.))
        .child(
            text(loc("dns_hint"))
                .text_size(px(TEXT_CAPTION))
                .text_color(muted()),
        )
        .child(rows_stack(rows))
        .into_element()
}

fn fallback_filter_section(ctx: &Ctx, draft: &Value) -> AnyElement {
    let mut rows: Vec<AnyElement> = Vec::new();
    let c2 = ctx.clone();
    let d2 = draft.clone();
    rows.push(
        setting_toggle(
            loc("fb_geoip"),
            None,
            draft["dns"]["fallback_filter"]["geoip"]
                .as_bool()
                .unwrap_or(false),
            true,
            move || {
                let mut d = d2.clone();
                let next = !d["dns"]["fallback_filter"]["geoip"]
                    .as_bool()
                    .unwrap_or(false);
                d["dns"]["fallback_filter"]["geoip"] = json!(next);
                c2.edit(d);
            },
        )
        .into_element(),
    );

    let c2 = ctx.clone();
    let d2 = draft.clone();
    rows.push(
        setting_row(
            loc("fb_code"),
            None,
            inline_input(
                scalar_text(&draft["dns"]["fallback_filter"]["geoip_code"]),
                "CN",
                140.,
                move |text| {
                    let mut d = d2.clone();
                    d["dns"]["fallback_filter"]["geoip_code"] = Value::String(text);
                    c2.edit(d);
                },
            ),
        )
        .into_element(),
    );

    for (label, key) in [("fb_ipcidr", "ipcidr"), ("fb_domain", "domain")] {
        let initial = join_lines(&draft["dns"]["fallback_filter"][key]);
        let c2 = ctx.clone();
        let d2 = draft.clone();
        let field = text_field(initial, loc("list_hint"), true, move |text| {
            let mut d = d2.clone();
            d["dns"]["fallback_filter"][key] = json!(parse_lines(&text));
            c2.edit(d);
        });
        rows.push(field_block(label, Some("list_hint"), field));
    }

    view()
        .w_full()
        .min_w(px(0.))
        .child(
            text(loc("dns_fallback_filter"))
                .font_weight(weight_semibold())
                .text_size(px(TEXT_SMALL))
                .text_color(ink()),
        )
        .child(rows_stack(rows))
        .into_element()
}

fn policy_index_from_path(path: &str) -> Option<usize> {
    path.strip_prefix("dns.policy[")
        .and_then(|rest| rest.split(']').next())
        .and_then(|n| n.parse::<usize>().ok())
}

fn policy_section(ctx: &Ctx, snap: &Value, draft: &Value) -> AnyElement {
    let query = snap["view"]["policy_query"]
        .as_str()
        .unwrap_or("")
        .to_owned();
    let rows = draft["dns"]["policy"]
        .as_array()
        .cloned()
        .unwrap_or_default();

    let add_btn = {
        let c2 = ctx.clone();
        let d2 = draft.clone();
        action(loc("policy_add"), true, move || {
            let mut d = d2.clone();
            let new_index = d["dns"]["policy"].as_array().map(Vec::len).unwrap_or(0);
            if let Some(arr) = d["dns"]["policy"].as_array_mut() {
                arr.push(json!({ "pattern": "", "servers": [] }));
            }
            c2.edit(d);
            send(
                &c2,
                "view",
                json!({ "focus_path": format!("dns.policy[{new_index}]") }),
            );
        })
        .into_element()
    };

    let needle = query.trim().to_ascii_lowercase();
    let focus_idx = policy_index_from_path(snap["view"]["focus_path"].as_str().unwrap_or(""));
    let ids: Vec<usize> = rows
        .iter()
        .enumerate()
        .filter(|(index, row)| {
            focus_idx == Some(*index) || needle.is_empty() || {
                let pattern = row["pattern"].as_str().unwrap_or("");
                let servers = join_lines(&row["servers"]);
                format!("{pattern}\n{servers}")
                    .to_ascii_lowercase()
                    .contains(&needle)
            }
        })
        .map(|(i, _)| i)
        .collect();

    let mut body = view().gap_3().child(section_header(
        loc("policy_title"),
        Some(loc("policy_hint").to_owned()),
        Some(add_btn),
    ));

    if !rows.is_empty() || !query.is_empty() {
        let c2 = ctx.clone();
        let search = text_field(
            query.clone(),
            loc("policy_search_hint"),
            false,
            move |text| send(&c2, "view", json!({ "policy_query": text })),
        );
        let clear_btn = (!query.is_empty()).then(|| {
            let c2 = ctx.clone();
            compact(loc("policy_clear_search"), true, move || {
                send(&c2, "view", json!({ "policy_query": "" }));
            })
            .into_element()
        });
        body = body.child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .child(view().flex_1().min_w(px(0.)).child(search))
                .when_some(clear_btn, |v, btn| v.child(btn))
                .child(
                    text(
                        loc("policy_count")
                            .replace("{shown}", &ids.len().to_string())
                            .replace("{total}", &rows.len().to_string()),
                    )
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
                ),
        );
    }

    if rows.is_empty() {
        body = body.child(
            text(loc("policy_empty"))
                .text_size(px(TEXT_SMALL))
                .text_color(muted()),
        );
    } else if ids.is_empty() {
        body = body.child(
            text(loc("policy_no_matches"))
                .text_size(px(TEXT_SMALL))
                .text_color(muted()),
        );
    }

    for idx in ids {
        let row = &rows[idx];
        let focused = focus_idx == Some(idx);
        let rows_len = rows.len();

        let row_buttons = view()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child({
                let c2 = ctx.clone();
                let d2 = draft.clone();
                compact(loc("policy_up"), idx > 0, move || {
                    if idx == 0 || idx >= rows_len {
                        return;
                    }
                    let mut d = d2.clone();
                    if let Some(arr) = d["dns"]["policy"].as_array_mut() {
                        arr.swap(idx - 1, idx);
                    }
                    c2.edit(d);
                    send(
                        &c2,
                        "view",
                        json!({ "focus_path": format!("dns.policy[{}]", idx - 1) }),
                    );
                })
                .into_element()
            })
            .child({
                let c2 = ctx.clone();
                let d2 = draft.clone();
                compact(loc("policy_down"), idx + 1 < rows_len, move || {
                    if idx + 1 >= rows_len {
                        return;
                    }
                    let mut d = d2.clone();
                    if let Some(arr) = d["dns"]["policy"].as_array_mut() {
                        arr.swap(idx, idx + 1);
                    }
                    c2.edit(d);
                    send(
                        &c2,
                        "view",
                        json!({ "focus_path": format!("dns.policy[{}]", idx + 1) }),
                    );
                })
                .into_element()
            })
            .child({
                let c2 = ctx.clone();
                let d2 = draft.clone();
                danger_action(loc("policy_remove"), true, move || {
                    if idx >= rows_len {
                        return;
                    }
                    let mut d = d2.clone();
                    if let Some(arr) = d["dns"]["policy"].as_array_mut() {
                        arr.remove(idx);
                    }
                    c2.edit(d);
                    send(&c2, "view", json!({ "focus_path": "" }));
                })
                .into_element()
            });

        let pat = {
            let c2 = ctx.clone();
            let d2 = draft.clone();
            text_field(
                scalar_text(&row["pattern"]),
                loc("policy_pattern_placeholder"),
                false,
                move |text| {
                    let mut d = d2.clone();
                    if let Some(target) = d["dns"]["policy"].get_mut(idx) {
                        target["pattern"] = Value::String(text);
                        c2.edit(d);
                    }
                },
            )
        };
        let srv = {
            let c2 = ctx.clone();
            let d2 = draft.clone();
            text_field(
                join_lines(&row["servers"]),
                loc("list_hint"),
                true,
                move |text| {
                    let mut d = d2.clone();
                    if let Some(target) = d["dns"]["policy"].get_mut(idx) {
                        target["servers"] = json!(parse_lines(&text));
                        c2.edit(d);
                    }
                },
            )
        };

        let row_ref = element_ref();
        let block = view()
            .element_ref(&row_ref)
            .flex_col()
            .gap_2()
            .p_3()
            .w_full()
            .min_w(px(0.))
            .rounded(px(CONTROL_RADIUS))
            .bg(surface_alt())
            .border_1()
            .border_color(if focused { accent() } else { edge() })
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        text(format!("#{} · {}", idx + 1, scalar_text(&row["pattern"])))
                            .flex_1()
                            .font_weight(crate::ui::components::weight_semibold())
                            .text_size(px(TEXT_SMALL))
                            .text_color(if focused { accent() } else { ink() }),
                    )
                    .child(row_buttons),
            )
            .child(field_block("policy_pattern", None, pat))
            .child(field_block("policy_servers", Some("list_hint"), srv));
        body = body.child(block);

        if focused {
            POLICY_FOCUS_REF.with(|slot| slot.set(Some(row_ref)));
            nsh_core::element::after_render(move || {
                POLICY_FOCUS_REF.with(|slot| {
                    if let Some(target) = slot.get() {
                        target.reveal(RevealOptions::default().vertical(ScrollAlignment::Center));
                    }
                });
            });
        }
    }
    body.w_full().min_w(px(0.)).into_element()
}

/// One compact switch chip for the routing group: track + label on a
/// single press target, sized by content instead of a full settings row.
fn compact_toggle(label: &'static str, active: bool, press: impl Fn() + 'static) -> AnyElement {
    let hover = hover_fill();
    button()
        .flex_row()
        .items_center()
        .gap_2()
        .px_2()
        .py_1()
        .rounded(px(CONTROL_RADIUS))
        .cursor_pointer()
        .accessibility_label(label)
        .transition()
        .duration(120.)
        .hover(move |s| s.bg(hover))
        .on_press(press)
        .child(toggle_track(active))
        .child(text(label).text_size(px(TEXT_SMALL)).text_color(ink()))
        .into_element()
}

fn tun_section(ctx: &Ctx, snap: &Value, draft: &Value, open_sig: Signal<bool>) -> AnyElement {
    let current_stack = draft["tun"]["stack"].as_str().unwrap_or("");
    let stack_bar = sliding_segmented(
        "network-tun-stack",
        ["system", "gvisor", "mixed"]
            .into_iter()
            .map(|stack| {
                let c2 = ctx.clone();
                let d2 = draft.clone();
                let label = match stack {
                    "system" => loc("stack_system"),
                    "gvisor" => loc("stack_gvisor"),
                    _ => loc("stack_mixed"),
                };
                SegmentSpec::new(label, current_stack == stack, true, move || {
                    let mut d = d2.clone();
                    d["tun"]["stack"] = json!(stack);
                    c2.edit(d);
                })
            })
            .collect(),
    );

    // Device name and MTU share one row: the name takes the wider share,
    // MTU keeps a fixed compact width.
    let device_ctx = ctx.clone();
    let device_draft = draft.clone();
    let device_field = text_field(
        scalar_text(&draft["tun"]["device"]),
        loc("tun_scalar_hint"),
        false,
        move |text| {
            let mut d = device_draft.clone();
            d["tun"]["device"] = Value::String(text);
            device_ctx.edit(d);
        },
    );
    let mtu_ctx = ctx.clone();
    let mtu_draft = draft.clone();
    let mtu_field = text_field(
        scalar_text(&draft["tun"]["mtu"]),
        "1500",
        false,
        move |text| {
            let mut d = mtu_draft.clone();
            let next = match text.trim().parse::<u64>() {
                Ok(n) => json!(n),
                Err(_) => Value::String(text),
            };
            d["tun"]["mtu"] = next;
            mtu_ctx.edit(d);
        },
    );
    let pair_row = view()
        .flex_row()
        .gap_3()
        .w_full()
        .min_w(px(0.))
        .child(
            view()
                .flex_1()
                .min_w(px(0.))
                .gap(px(4.))
                .child(
                    text(loc("tun_device"))
                        .text_size(px(TEXT_SMALL))
                        .text_color(ink()),
                )
                .child(device_field),
        )
        .child(
            view()
                .w(px(132.))
                .flex_shrink(0.)
                .gap(px(4.))
                .child(
                    text(loc("tun_mtu"))
                        .text_size(px(TEXT_SMALL))
                        .text_color(ink()),
                )
                .child(mtu_field),
        );

    // One picker replaces the old auto-detect toggle, free-text interface
    // input and known-interface strip. Choosing "auto" enables detection;
    // any other choice (known, current or hand-typed) disables it.
    let known: Vec<String> = snap["platform"]["known_interfaces"]
        .as_array()
        .map(|list| {
            list.iter()
                .map(scalar_text)
                .filter(|n| !n.trim().is_empty())
                .collect()
        })
        .unwrap_or_default();
    let current_raw = draft["tun"]["interface"].as_str().unwrap_or("").to_owned();
    let current_effective = if current_raw.is_empty() {
        "auto".to_owned()
    } else {
        current_raw.clone()
    };
    let trigger_label = iface_display(&current_raw, &known, &current_raw);
    let trigger_tip = trigger_label.clone();
    let query_sig = signal(String::new());
    let search_ref = element_ref();
    let hover = hover_fill();
    let trigger = button()
        .test_id("network-interface-trigger")
        .accessibility_label(trigger_label.clone())
        .tooltip(icon_tooltip(trigger_tip))
        .flex_row()
        .items_center()
        .gap_2()
        .w(px(240.))
        .max_w_full()
        .h(px(34.))
        .px_3()
        .rounded(px(CONTROL_RADIUS))
        .border_1()
        .border_color(edge())
        .bg(control())
        .cursor_pointer()
        .transition()
        .duration(120.)
        .hover(move |s| s.bg(hover))
        .child(
            view()
                .flex_1()
                .min_w(px(0.))
                .overflow_hidden()
                .child(text(trigger_label).number_of_lines(1).text_color(ink())),
        )
        .child(chevron(true));

    let menu_ctx = ctx.clone();
    let menu_draft = draft.clone();
    let menu_known = known.clone();
    let menu_current = current_raw.clone();
    let menu_effective = current_effective.clone();
    let enter_ctx = ctx.clone();
    let enter_draft = draft.clone();
    let enter_known = known;
    let enter_current = current_raw;
    let menu_list = dynamic(move || {
        let query = query_sig.get();
        let options = crate::ui_shared::network::interface_options(
            &menu_known,
            &query,
            &menu_current,
            loc("interface_auto"),
        );
        let mut list = view().flex_col().gap_1();
        for option in options {
            let is_current = option == menu_effective;
            let label = iface_display(&option, &menu_known, &menu_current);
            let c2 = menu_ctx.clone();
            let d2 = menu_draft.clone();
            let picked = option.clone();
            let item_hover = hover_fill();
            list = list.child(
                button()
                    .accessibility_label(label.clone())
                    .tooltip(icon_tooltip(option.clone()))
                    .w_full()
                    .h(px(32.))
                    .px_2()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .rounded(px(CONTROL_RADIUS))
                    .cursor_pointer()
                    .when(is_current, |b| b.bg(selected_fill()))
                    .hover(move |s| s.bg(item_hover))
                    .on_press(move || {
                        let mut d = d2.clone();
                        d["tun"]["interface"] = Value::String(picked.clone());
                        d["tun"]["auto_detect_interface"] = json!(picked == "auto");
                        c2.edit(d);
                        open_sig.set(false);
                        query_sig.set(String::new());
                    })
                    .child(view().flex_1().min_w(px(0.)).overflow_hidden().child(
                        text(label).number_of_lines(1).text_color(if is_current {
                            accent()
                        } else {
                            ink()
                        }),
                    ))
                    .when(is_current, |b| b.child(symbol(CHECK, 14., accent()))),
            );
        }
        list.into_element()
    });
    let search = nsh_base::input()
        .test_id("network-interface-search")
        .element_ref(&search_ref)
        .value(move || query_sig.get())
        .on_change(move |v: &str| query_sig.set(v.to_owned()))
        .on_key_press(move |k: &str| {
            if k != "Enter" {
                return;
            }
            let typed = query_sig.get_untracked();
            let first = crate::ui_shared::network::interface_options(
                &enter_known,
                &typed,
                &enter_current,
                loc("interface_auto"),
            )
            .into_iter()
            .next();
            if let Some(picked) = first {
                let mut d = enter_draft.clone();
                d["tun"]["interface"] = Value::String(picked.clone());
                d["tun"]["auto_detect_interface"] = json!(picked == "auto");
                enter_ctx.edit(d);
                open_sig.set(false);
                query_sig.set(String::new());
            }
        })
        .placeholder(loc("interface_search"))
        .w_full()
        .min_w(px(0.))
        .h(px(32.))
        .rounded(px(CONTROL_RADIUS))
        .border_1()
        .border_color(accent())
        .bg(control())
        .px_2();

    let popover = nsh_base::popover()
        .open(move || Some(open_sig.get()))
        .on_open_change(move |event: &nsh_base::PopoverEvent| {
            if let nsh_base::PopoverEvent::OpenChange(open, _) = *event {
                open_sig.set(open);
                if open {
                    query_sig.set(String::new());
                }
            }
        })
        .on_open(move || {
            search_ref.focus();
        })
        .placement(nsh_core::overlay::Placement::Bottom)
        .align(nsh_core::overlay::Align::End)
        .offset(px(4.))
        .margin(px(8.))
        .close_on_escape(true)
        .close_on_press_outside(true)
        .popup_style(|s| crate::ui::components::menu_popup_style(s, 250., CONTROL_RADIUS, 8., true))
        .popup_starting_style(|s| crate::ui::components::menu_starting_style(s, true))
        .popup_ending_style(|s| crate::ui::components::menu_ending_style(s, true))
        .trigger(trigger)
        .child(
            view()
                .w(px(258.))
                .gap_2()
                .child(search)
                .child(
                    scroll()
                        .max_h(px(176.))
                        .scrollbar(true)
                        .w_full()
                        .child(menu_list),
                )
                .child(
                    text(loc("interfaces_hint"))
                        .text_size(px(TEXT_CAPTION))
                        .text_color(muted()),
                ),
        );
    let picker = view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_2()
        .child(text(loc("interface_label")).text_color(ink()))
        .child(popover);

    let mut routing = view().flex_row().flex_wrap().items_center().gap_2();
    for (label, key) in [
        ("tun_auto_route", "auto_route"),
        ("tun_strict_route", "strict_route"),
        ("tun_ipv6_route", "ipv6_route"),
    ] {
        let c2 = ctx.clone();
        let d2 = draft.clone();
        routing = routing.child(compact_toggle(
            loc(label),
            draft["tun"][key].as_bool().unwrap_or(false),
            move || {
                let mut d = d2.clone();
                let next = !d["tun"][key].as_bool().unwrap_or(false);
                d["tun"][key] = json!(next);
                c2.edit(d);
            },
        ));
    }

    let mut body = view()
        .flex_col()
        .gap_3()
        .w_full()
        .min_w(px(0.))
        .child(
            view()
                .flex_row()
                .items_center()
                .justify_between()
                .flex_wrap()
                .gap_2()
                .child(text(loc("tun_stack")).text_color(ink()))
                .child(stack_bar),
        )
        .child(pair_row)
        .child(picker)
        .child(routing);
    for (label, key) in [
        ("tun_dns_hijack", "dns_hijack"),
        ("tun_route_exclude", "route_exclude_address"),
    ] {
        let initial = join_lines(&draft["tun"][key]);
        let c2 = ctx.clone();
        let d2 = draft.clone();
        let field = text_field(initial, loc("list_hint"), true, move |text| {
            let mut d = d2.clone();
            d["tun"][key] = json!(parse_lines(&text));
            c2.edit(d);
        });
        body = body.child(
            view()
                .gap_2()
                .child(
                    view()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .child(text(loc(label)).text_color(ink()))
                        .child(
                            text(loc("list_hint"))
                                .text_size(px(TEXT_CAPTION))
                                .text_color(muted()),
                        ),
                )
                .child(field),
        );
    }
    body.child(
        text(loc("tun_hint"))
            .text_size(px(TEXT_CAPTION))
            .text_color(muted()),
    )
    .into_element()
}

fn diff_entries(label: &'static str, entries: Option<&Value>) -> Option<AnyElement> {
    let list = entries.and_then(Value::as_array)?;
    if list.is_empty() {
        return None;
    }
    let mut block = view().flex_col().gap_2().child(
        text(loc(label))
            .font_weight(FontWeight::MEDIUM)
            .text_size(px(TEXT_SMALL))
            .text_color(muted()),
    );
    for e in list {
        block = block.child(
            view()
                .flex_col()
                .gap_1()
                .p_2()
                .rounded(px(CONTROL_RADIUS))
                .bg(surface_alt())
                .border_1()
                .border_color(edge())
                .child(
                    text(scalar_text(&e["path"]))
                        .font_weight(FontWeight::MEDIUM)
                        .text_size(px(TEXT_SMALL)),
                )
                .child(
                    text(format!(
                        "{}: {}",
                        loc("before"),
                        preview_value(&e["before"])
                    ))
                    .text_color(muted())
                    .text_size(px(TEXT_CAPTION)),
                )
                .child(
                    text(format!("{}: {}", loc("after"), preview_value(&e["after"])))
                        .text_color(accent())
                        .text_size(px(TEXT_CAPTION)),
                ),
        );
    }
    Some(block.into_element())
}

fn diff_section(snap: &Value) -> Option<AnyElement> {
    let blocks: Vec<AnyElement> = [
        diff_entries("diff_saved_title", snap.get("diff_saved")),
        diff_entries("diff_preview_title", snap.get("diff_preview")),
        diff_entries("diff_applied_title", snap.get("diff_applied")),
    ]
    .into_iter()
    .flatten()
    .collect();
    if blocks.is_empty() {
        return None;
    }
    let mut body = view()
        .gap_3()
        .child(section_header(loc("diff_title"), None, None));
    for block in blocks {
        body = body.child(block);
    }
    Some(card(body).into_element())
}

fn provenance_card(ctx: &Ctx, snap: &Value) -> AnyElement {
    let mut body = view().gap_2().child(section_header(
        loc("provenance_title"),
        Some(loc("provenance_hint").to_owned()),
        None,
    ));
    let details = snap["view"]["provenance_details"]
        .as_bool()
        .unwrap_or(false);
    body = body.child(fold_toggle(
        ctx,
        "provenance_details",
        details,
        "provenance_details_open",
        "provenance_details_close",
    ));
    if let Some(fields) = snap["provenance"].as_object() {
        let mut rows = Vec::new();
        for (path, source) in fields {
            let source_code = source.as_str().unwrap_or("");
            let label = match source_code {
                "explicit" => loc("provenance_explicit"),
                "inherited" => loc("provenance_inherited"),
                "recommended" => loc("provenance_recommended"),
                "custom" => loc("provenance_custom"),
                "unset" => loc("provenance_unset"),
                _ => loc("reason_unknown"),
            };
            let color = if source.as_str() == Some("explicit") {
                accent()
            } else {
                muted()
            };
            let mut name = view().gap_1().child(
                text(field_label(path))
                    .text_size(px(TEXT_SMALL))
                    .text_color(ink()),
            );
            if details {
                name = name.child(
                    text(format!("{path} · {source_code}"))
                        .text_size(px(TEXT_CAPTION))
                        .text_color(muted()),
                );
            }
            rows.push(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .py_1()
                    .child(name)
                    .child(text(label).text_color(color).text_size(px(TEXT_CAPTION)))
                    .into_element(),
            );
        }
        body = body.child(rows_stack(rows));
    }
    card(body).into_element()
}

fn fold_toggle(
    ctx: &Ctx,
    key: &'static str,
    open: bool,
    open_label: &'static str,
    close_label: &'static str,
) -> AnyElement {
    let ctx = ctx.clone();
    compact(
        loc(if open { close_label } else { open_label }),
        true,
        move || {
            let mut payload = serde_json::Map::new();
            payload.insert(key.to_owned(), Value::Bool(!open));
            send(&ctx, "view", Value::Object(payload));
        },
    )
    .into_element()
}

fn migrate_section(ctx: &Ctx) -> AnyElement {
    let value: Signal<String> = signal(String::new());
    let input = nsh_base::input()
        .value(move || value.get())
        .on_change(move |v: &str| value.set(v.to_owned()))
        .placeholder(loc("migrate_placeholder"))
        .multiline(true)
        .w_full()
        .min_w(px(0.))
        .min_h(px(90.))
        .rounded(px(CONTROL_RADIUS))
        .border_1()
        .border_color(edge())
        .bg(control())
        .px_3();
    let c2 = ctx.clone();
    card(
        view()
            .gap_3()
            .child(section_header(
                loc("migrate_title"),
                Some(loc("migrate_hint").to_owned()),
                None,
            ))
            .child(input)
            .child(
                view().flex_row().child(
                    action(loc("migrate_button"), true, move || {
                        let yaml = value.get();
                        send(&c2, "migrate", json!({ "yaml": yaml }));
                    })
                    .into_element(),
                ),
            ),
    )
    .into_element()
}

#[cfg(test)]
fn sim_button(ctx: &Ctx, label: String, enabled: bool, payload: Value) -> AnyElement {
    let ctx = ctx.clone();
    action(&label, enabled, move || {
        send(&ctx, "simulate", payload.clone())
    })
    .into_element()
}

#[cfg(test)]
fn sim_section(ctx: &Ctx, snap: &Value) -> AnyElement {
    let mut row = view().flex_row().flex_wrap().items_center().gap_2();
    for (label, payload) in [
        (
            loc("sim_permission").to_owned(),
            json!({ "kind": "permission_denied" }),
        ),
        (
            loc("sim_partial").to_owned(),
            json!({ "kind": "partial_failure", "after": 2, "rollback_failure": false }),
        ),
        (
            loc("sim_partial_rollback").to_owned(),
            json!({ "kind": "partial_failure", "after": 2, "rollback_failure": true }),
        ),
        (
            loc("sim_crash").to_owned(),
            json!({ "kind": "crash", "after": 1 }),
        ),
        (loc("sim_sleep").to_owned(), json!({ "kind": "sleep" })),
        (loc("sim_resume").to_owned(), json!({ "kind": "resume" })),
        (
            loc("sim_advance").to_owned(),
            json!({ "kind": "advance_time", "ms": 300000 }),
        ),
        (
            loc("sim_external").to_owned(),
            json!({ "kind": "external_change", "resource": "dns" }),
        ),
        (
            loc("sim_clear").to_owned(),
            json!({ "kind": "clear_faults" }),
        ),
    ] {
        row = row.child(sim_button(ctx, label, true, payload));
    }
    let sim = &snap["sim"];
    card(
        view()
            .gap_2()
            .child(section_header(
                loc("sim_title"),
                Some(loc("sim_hint").to_owned()),
                None,
            ))
            .child(row)
            .child(
                text(format!(
                    "permission_denied={} · failure_after={} · rollback_failure={} · crash_after={} · clock_offset_ms={}",
                    scalar_text(&sim["permission_denied"]),
                    scalar_text(&sim["failure_after"]),
                    scalar_text(&sim["rollback_failure"]),
                    scalar_text(&sim["crash_after"]),
                    scalar_text(&sim["clock_offset_ms"]),
                ))
                .text_size(px(TEXT_CAPTION))
                .text_color(muted()),
            ),
    )
    .into_element()
}

/// Entry point for the advanced DNS & TUN dialog. The dialog is capped at
/// `NETWORK_DIALOG_WIDTH` x `NETWORK_DIALOG_HEIGHT`, centered by the modal
/// shell in `features/mod.rs`; header and footer stay fixed while only the
/// body scrolls, and the DNS/TUN tabs switch the body page.
pub(crate) fn panel(close: impl Fn() + Copy + 'static) -> AnyElement {
    panel_with_snapshot(close, clashlite::features::network::snapshot())
}

fn panel_with_snapshot(close: impl Fn() + Copy + 'static, snap: Value) -> AnyElement {
    if !snap["initialized"].as_bool().unwrap_or(false) {
        return view()
            .test_id("network-panel")
            .flex_col()
            .w_full()
            .max_w(px(NETWORK_DIALOG_WIDTH))
            .h_full()
            .max_h(px(NETWORK_DIALOG_HEIGHT))
            .min_h(px(0.))
            .rounded(px(16.))
            .border_1()
            .border_color(edge())
            .bg(surface())
            .text_color(ink())
            .shadow_lg()
            .overflow_hidden()
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .px_5()
                    .pt_4()
                    .pb_3()
                    .child(
                        text(clashlite::i18n::t().studio.network)
                            .font_weight(weight_semibold())
                            .text_size(px(TEXT_TITLE))
                            .text_color(ink()),
                    )
                    .child(modal_close(close)),
            )
            .child(divider())
            .child(
                view()
                    .flex_1()
                    .min_h(px(0.))
                    .flex_col()
                    .gap_2()
                    .px_5()
                    .py_3()
                    .child(
                        text(loc("init_missing"))
                            .text_size(px(TEXT_SMALL))
                            .text_color(ink()),
                    )
                    .child(
                        text(loc("refresh_missing"))
                            .text_size(px(TEXT_SMALL))
                            .text_color(warn_color()),
                    ),
            )
            .into_element();
    }
    let current = clashlite::session::status()
        .library
        .cards
        .iter()
        .find(|c| c.active)
        .map(|c| c.id);

    let open_sig = signal(false);
    let tab_sig = signal(
        if snap["view"]["focus_path"]
            .as_str()
            .unwrap_or_default()
            .starts_with("dns")
        {
            NetTab::Dns
        } else {
            NetTab::Tun
        },
    );

    let state = DialogState {
        owner: Owner::current(),
        snapshot: signal(Arc::new(snap)),
        page_revision: signal(0),
        tab: tab_sig,
        picker: open_sig,
        ticket: signal(0),
    };
    ACTIVE_DIALOG.with(|slot| slot.set(Some(state)));
    cleanup(|| ACTIVE_DIALOG.with(|slot| slot.set(None)));
    let footer = dynamic(move || {
        let snap = state.snapshot.get();
        let ctx = Ctx::from_snapshot(&snap);
        let provenance_open = snap["view"]["provenance_open"].as_bool().unwrap_or(false);
        let migrate_open = snap["view"]["migrate_open"].as_bool().unwrap_or(false);
        #[cfg(test)]
        let sim_open = snap["view"]["sim_open"].as_bool().unwrap_or(false);

        #[cfg_attr(not(test), allow(unused_mut))]
        let mut tools = view()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(fold_toggle(
                &ctx,
                "provenance_open",
                provenance_open,
                "provenance_open",
                "provenance_close",
            ))
            .child(fold_toggle(
                &ctx,
                "migrate_open",
                migrate_open,
                "migrate_open",
                "migrate_close",
            ));
        #[cfg(test)]
        {
            tools = tools.child(fold_toggle(
                &ctx,
                "sim_open",
                sim_open,
                "sim_open",
                "sim_close",
            ));
        }

        footer_actions(&ctx, &snap, tools.into_element())
    });
    let badge = dynamic(move || {
        let (label, color) = summary_badge(&state.snapshot.get());
        status_badge(label.to_owned(), color, true).into_element()
    });
    let header = view()
        .flex_row()
        .items_center()
        .justify_between()
        .gap_3()
        .px_5()
        .pt_4()
        .pb_3()
        .child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .min_w(px(0.))
                .child(
                    view().flex_1().min_w(px(0.)).overflow_hidden().child(
                        text(clashlite::i18n::t().studio.network)
                            .font_weight(weight_semibold())
                            .text_size(px(TEXT_TITLE))
                            .text_color(ink())
                            .number_of_lines(1),
                    ),
                )
                .child(badge),
        )
        .child(modal_close(close));

    let tabs = dynamic(move || {
        let mut tabs = view().flex_row().gap_5().items_center();
        for (key, target) in [("tab_dns", NetTab::Dns), ("tab_tun", NetTab::Tun)] {
            let selected = tab_sig.get() == target;
            tabs = tabs.child(
                button()
                    .px_2()
                    .gap_2()
                    .items_center()
                    .cursor_pointer()
                    .accessibility_label(loc(key))
                    .on_press(move || {
                        open_sig.set(false);
                        tab_sig.set(target);
                    })
                    .child(
                        text(loc(key))
                            .font_weight(weight_semibold())
                            .text_color(if selected { accent() } else { muted() }),
                    )
                    .child(view().h(px(2.)).w_full().bg(if selected {
                        accent()
                    } else {
                        surface()
                    })),
            );
        }
        tabs.into_element()
    });

    let page_body = dynamic(move || {
        let _ = state.page_revision.get();
        let page_snap = state.snapshot.get_untracked();
        let page_draft = &page_snap["draft"];
        let page_ctx = Ctx::from_snapshot(&page_snap);
        match tab_sig.get() {
            NetTab::Dns => view()
                .flex_col()
                .gap_3()
                .w_full()
                .min_w(px(0.))
                .child(dns_section(&page_ctx, page_draft))
                .child(fallback_filter_section(&page_ctx, page_draft))
                .child(policy_section(&page_ctx, &page_snap, page_draft))
                .into_element(),
            NetTab::Tun => tun_section(&page_ctx, &page_snap, page_draft, open_sig),
        }
    });
    let extra = dynamic(move || {
        let snap = state.snapshot.get();
        let ctx = Ctx::from_snapshot(&snap);
        let provenance_open = snap["view"]["provenance_open"] == true;
        let migrate_open = snap["view"]["migrate_open"] == true;
        #[cfg(test)]
        let sim_open = snap["view"]["sim_open"] == true;
        let mut scroll_body = view().gap_3().child(
            text(loc("subtitle"))
                .text_size(px(TEXT_CAPTION))
                .text_color(muted()),
        );
        for alert in status_alerts(&snap) {
            scroll_body = scroll_body.child(alert);
        }
        scroll_body = scroll_body
            .when_some(diagnostics_card(&ctx, &snap), |v, d| v.child(d))
            .when_some(diff_section(&snap), |v, d| v.child(d))
            .child(source_row(&ctx, &snap))
            .child(secondary_actions(&ctx, &snap, current));
        if provenance_open {
            scroll_body = scroll_body.child(provenance_card(&ctx, &snap));
        }
        if migrate_open {
            scroll_body = scroll_body.child(migrate_section(&ctx));
        }
        #[cfg(test)]
        if sim_open {
            scroll_body = scroll_body.child(sim_section(&ctx, &snap));
        }

        scroll_body.into_element()
    });
    let scroll_body = view()
        .gap_3()
        .w_full()
        .min_w(px(0.))
        .px_5()
        .py_3()
        .child(page_body)
        .child(extra);

    view()
        .test_id("network-panel")
        .flex_col()
        .w_full()
        .max_w(px(NETWORK_DIALOG_WIDTH))
        .h_full()
        .max_h(px(NETWORK_DIALOG_HEIGHT))
        .min_h(px(0.))
        .rounded(px(16.))
        .border_1()
        .border_color(edge())
        .bg(surface())
        .text_color(ink())
        .shadow_lg()
        .overflow_hidden()
        .child(header)
        .child(view().px_5().child(tabs))
        .child(divider())
        .child(
            scroll()
                .flex_1()
                .min_h(px(0.))
                .w_full()
                .scrollbar(true)
                .child(scroll_body),
        )
        .child(divider())
        .child(view().px_4().py_3().child(footer))
        .into_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_line_codec_round_trips_and_trims_blank_entries() {
        let edited = "203.0.113.1\n\n 203.0.113.2 \n";
        let encoded = json!(parse_lines(edited));
        assert_eq!(encoded, json!(["203.0.113.1", "203.0.113.2"]));
        assert_eq!(join_lines(&encoded), "203.0.113.1\n203.0.113.2");
        assert_eq!(join_lines(&json!("system")), "system");
    }

    #[test]
    fn ui_diagnostic_path_selects_the_edited_policy_row() {
        assert_eq!(policy_index_from_path("dns.policy[17]"), Some(17));
        assert_eq!(policy_index_from_path("dns.policy[17].pattern"), Some(17));
        assert_eq!(policy_index_from_path("dns.nameserver[0]"), None);
        assert_eq!(policy_index_from_path("dns.policy[x]"), None);
        let long = "x".repeat(200);
        assert_eq!(preview_value(&json!(long)).chars().count(), 141);
    }

    #[test]
    fn ui_diff_sends_base_for_concurrent_array_merge() {
        let base = json!({"dns": {"policy": [{"pattern": "a.example", "servers": ["1.1.1.1"]}], "fallback": ["1.1.1.1"]}});
        let next = json!({"dns": {"policy": [{"pattern": "a.example", "servers": ["1.1.1.1"]}, {"pattern": "b.example", "servers": ["8.8.8.8"]}], "fallback": ["1.1.1.1"]}});
        let mut out = Vec::new();
        diff_leaves(&base, &next, &mut Vec::new(), &mut out);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0]["path"], json!(["dns", "policy"]));
        assert_eq!(out[0]["base"], base["dns"]["policy"]);
        assert_eq!(out[0]["value"], next["dns"]["policy"]);
        let added = json!({"dns": {"new_key": true}});
        let mut added_out = Vec::new();
        diff_leaves(&json!({"dns": {}}), &added, &mut Vec::new(), &mut added_out);
        assert_eq!(added_out[0]["base"], Value::Null);
    }

    #[test]
    fn ui_diagnostics_use_localized_field_and_hint_instead_of_raw_codes() {
        assert_eq!(
            field_label("dns.policy[2].pattern"),
            loc("field_dns_policy")
        );
        assert_eq!(field_label("tun.stack"), loc("field_tun_stack"));
        assert_ne!(field_label("tun.ipv6_route"), "tun.ipv6_route");
        assert_eq!(diagnostic_hint("edit.conflict"), loc("diag_edit_conflict"));
        assert_eq!(diagnostic_hint("no.such.code"), loc("diag_generic"));
    }

    #[test]
    fn ui_iface_display_labels_auto_known_and_custom_names() {
        let known = vec!["en0".to_owned(), "Wi-Fi 2".to_owned()];
        assert_eq!(iface_display("auto", &known, "en0"), loc("interface_auto"));
        assert_eq!(iface_display("", &known, ""), loc("interface_auto"));
        assert_eq!(iface_display("en0", &known, "en0"), "en0");
        // A saved name that is no longer detected stays exact.
        assert_eq!(iface_display("en9", &known, "en9"), "en9");
        assert_eq!(
            iface_display("eth7", &known, "en0"),
            format!("{}「eth7」", loc("interface_custom"))
        );
    }

    #[test]
    fn ui_locale_tables_are_parseable_and_have_identical_keys() {
        let table = clashlite::i18n::feature_locales::NETWORK;
        assert!(!table.is_empty());
        assert_eq!(
            clashlite::i18n::feature_lookup(table, "en", "title"),
            Some("DNS and TUN advanced settings")
        );
        assert!(
            table
                .iter()
                .all(|(_, en, zh)| !en.is_empty() && !zh.is_empty())
        );
    }
}

#[cfg(test)]
#[component]
fn NetworkFixture() -> impl IntoElement {
    let names: Vec<_> = (0..64).map(|i| format!("utun{i}")).collect();
    let snapshot = json!({
        "initialized":true,
        "profile":{"id":"synthetic","revision":1},
        "draft":{
            "dns":{"nameserver":["system"],"enhanced_mode":"inherit","policy":[],
                "fallback_filter":{"geoip":false,"geoip_code":"CN"}},
            "tun":{"device":"ClashLite","stack":"mixed","mtu":1500,
                "interface":"auto","auto_detect_interface":true,"auto_route":true,
                "strict_route":false,"ipv6_route":false,"dns_hijack":["any:53"],
                "route_exclude_address":[]}
        },
        "platform":{"known_interfaces":names},
        "valid":true,"can":{"save":true}
    });
    view()
        .flex_1()
        .p_4()
        .items_center()
        .justify_center()
        .child(panel_with_snapshot(|| {}, snapshot))
}

#[test]
fn network_window_geometry() {
    let _s = crate::ui::tests::preview_session();
    for w in [860., 390.] {
        let config = nsh_engine::EngineConfig {
            viewport: nsh_core::Size::new(px(w), px(762.)),
            ui_sets: vec![crate::ui::widget_registry()],
            ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<NetworkFixture>())
        };
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.wait_for(loc("tab_tun")).unwrap();
        app.press("id:network-interface-trigger").unwrap();
        app.wait_for("id:network-interface-search").unwrap();
        app.type_text("id:network-interface-search", "utun63")
            .unwrap();
        app.wait_for("utun63").unwrap();
        app.press_key("Escape").unwrap();
        app.wait_for_gone(
            "id:network-interface-search",
            std::time::Duration::from_secs(2),
        )
        .unwrap();
        let panel = app.screen().layout("id:network-panel").unwrap().unwrap();
        assert_eq!(
            panel.bounds.size.width.0,
            (w - 32.).min(NETWORK_DIALOG_WIDTH)
        );
        assert_eq!(panel.bounds.size.height.0, NETWORK_DIALOG_HEIGHT);
        app.press(loc("tab_dns")).unwrap();
        app.wait_for(loc("dns_nameserver")).unwrap();
        app.press(loc("tab_tun")).unwrap();
        app.wait_for("id:network-interface-trigger").unwrap();
    }
}
