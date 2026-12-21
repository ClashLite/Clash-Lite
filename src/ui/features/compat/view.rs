//! Interactive configuration compatibility panel. All state changes are requested through
//! typed feature intents; the rendered view is derived from the backend snapshot only.
use super::{Ui, l, tr_or};
use crate::features::common::{FeatureCommand, RequestEnvelope};
use crate::features::compat;
use crate::service::Message;
use crate::ui::components as c;
use nsh_core::prelude::*;
use serde_json::Value;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

pub(super) const SAMPLE: &str = "port: 7890\nmode: rule\nlog-level: info\nallow-lan: false\nproxies: []\nproxy-groups: []\nrules:\n  - MATCH,DIRECT\n";

pub(super) fn build_options(
    api_port: &str,
    allow_lan: bool,
    ipv6: bool,
    tun_allowed: bool,
    secret: &str,
    reserved: &str,
    acknowledged: &str,
) -> Result<Value, &'static str> {
    let port: u16 = api_port.trim().parse().map_err(|_| "invalid_options")?;
    if port == 0 {
        return Err("invalid_options");
    }
    let mut reserved_ports: Vec<u16> = Vec::new();
    for token in reserved.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let p: u16 = token.parse().map_err(|_| "invalid_reserved")?;
        if p == 0 || !reserved_ports.contains(&p) {
            if p == 0 {
                return Err("invalid_reserved");
            }
            reserved_ports.push(p);
        }
    }
    let mut ack: Vec<String> = Vec::new();
    for token in acknowledged
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if token.len() > 256 || token.chars().any(|ch| ch.is_control()) {
            return Err("invalid_ack");
        }
        if !ack.iter().any(|p| p == token) {
            ack.push(token.to_string());
        }
    }
    let mut out = serde_json::json!({
        "api_port": port,
        "allow_lan": allow_lan,
        "ipv6": ipv6,
        "tun_allowed": tun_allowed,
        "reserved_ports": reserved_ports,
        "acknowledged": ack,
    });
    if !secret.is_empty() {
        if secret.len() > 512 || secret.chars().any(|ch| ch.is_control()) {
            return Err("invalid_options");
        }
        out["control_secret"] = Value::String(secret.to_string());
    }
    Ok(out)
}

fn fresh_request_id() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!(
        "ui-compat-{}-{nanos}-{}",
        std::process::id(),
        NEXT_ID.fetch_add(1, Ordering::Relaxed)
    )
}

pub(super) fn send_request(ui: Ui, action: &'static str, payload: Value) {
    if ui.busy.get() {
        return;
    }
    let fresh = compat::snapshot();
    let revision = fresh.get("revision").and_then(Value::as_u64).unwrap_or(0);
    let profile = fresh
        .get("profile_id")
        .and_then(Value::as_str)
        .map(str::to_string);
    let request_id = fresh_request_id();
    let envelope = RequestEnvelope::new(request_id.clone(), profile, revision);
    ui.busy.set(true);
    ui.notice.set(l("sent"));
    crate::session::send(Message::Feature(FeatureCommand::new(
        "compat", action, envelope, payload,
    )));
    let started = Instant::now();
    poll_request(ui, request_id, started);
}

/// Wait for this exact request's sanitized reply; unrelated/stale `last` values never complete it.
/// Bounded so an unavailable service cannot leave the workbench permanently busy.
fn poll_request(ui: Ui, request_id: String, started: Instant) {
    let snap = compat::snapshot();
    let matched = snap
        .get("last")
        .and_then(|v| v.get("request_id"))
        .and_then(Value::as_str)
        .is_some_and(|id| id == request_id);
    if matched || started.elapsed() >= Duration::from_secs(30) {
        let accepted = snap
            .get("last")
            .and_then(|v| v.get("ok"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        ui.snap.set(snap);
        ui.busy.set(false);
        ui.notice.set(if !matched {
            l("request_timeout")
        } else if accepted {
            l("notice_ready")
        } else {
            l("request_failed")
        });
        return;
    }
    set_timeout(Duration::from_millis(80), move || {
        poll_request(ui, request_id, started);
    });
}

fn open_actions(ui: Ui, action: &'static str, with_options: bool) {
    if ui.busy.get() {
        return;
    }
    let yaml = ui.yaml.get();
    if yaml.trim().is_empty() {
        ui.notice.set(l("need_yaml"));
        return;
    }
    let options = match build_options(
        &ui.api_port.get(),
        ui.allow_lan.get(),
        ui.ipv6.get(),
        ui.tun_allowed.get(),
        &ui.secret.get(),
        &ui.reserved.get(),
        &ui.acknowledged.get(),
    ) {
        Ok(v) => v,
        Err(key) => {
            ui.notice.set(l(key));
            return;
        }
    };
    let payload = if with_options {
        serde_json::json!({ "yaml": yaml, "options": options })
    } else {
        serde_json::json!({ "yaml": yaml })
    };
    send_request(ui, action, payload);
}

fn handle_press(ui: Ui, action: &'static str) {
    match action {
        "parse" => open_actions(ui, "parse", true),
        "finalize" => open_actions(ui, "finalize", true),
        "confirm" => {
            if ui.busy.get() {
                return;
            }
            let snap = ui.snap.get();
            let pending = snap.get("pending");
            let digest = pending
                .and_then(|p| p.get("digest"))
                .and_then(Value::as_str)
                .map(str::to_string);
            let state_revision = pending
                .and_then(|p| p.get("state_revision"))
                .and_then(Value::as_u64);
            match (digest, state_revision) {
                (Some(digest), Some(state_revision)) => send_request(
                    ui,
                    "confirm",
                    serde_json::json!({ "digest": digest, "state_revision": state_revision }),
                ),
                (None, _) if pending.is_some() => ui.notice.set(l("need_digest")),
                _ => ui.notice.set(l("no_pending")),
            }
        }
        "cancel" => {
            if ui.snap.get().get("pending").is_some_and(Value::is_object) {
                send_request(ui, "cancel", serde_json::json!({}));
            } else {
                ui.notice.set(l("no_pending"));
            }
        }
        "verify_kernel" => {
            if ui.busy.get() {
                return;
            }
            let snap = ui.snap.get();
            let pending = snap.get("pending");
            let digest = pending
                .and_then(|p| p.get("digest"))
                .and_then(Value::as_str)
                .map(str::to_string);
            let exe = ui.kernel_exe.get().trim().to_string();
            if exe.is_empty() {
                ui.notice.set(l("need_exe"));
                return;
            }
            match digest {
                Some(digest) => send_request(
                    ui,
                    "verify_kernel",
                    serde_json::json!({ "digest": digest, "exe": exe }),
                ),
                None => ui.notice.set(l("no_pending")),
            }
        }
        "refresh" => send_request(ui, "status", serde_json::json!({})),
        "capabilities" => send_request(ui, "capabilities", serde_json::json!({})),
        "use_current" => {
            let current = crate::session::status().yaml.clone();
            if current.trim().is_empty() {
                ui.notice.set(l("no_current_config"));
            } else {
                ui.yaml.set(current);
                ui.acknowledged.set(String::new());
                ui.notice.set(l("current_loaded"));
            }
        }
        _ => {}
    }
}

fn compact(v: &Value) -> String {
    let s = serde_json::to_string(v).unwrap_or_else(|_| "null".into());
    if s.chars().count() > 220 {
        format!("{}…", s.chars().take(219).collect::<String>())
    } else {
        s
    }
}

fn pretty_limited(v: &Value, limit: usize) -> String {
    let s = serde_json::to_string_pretty(v).unwrap_or_else(|_| "null".into());
    if s.chars().count() > limit {
        format!("{}\n…", s.chars().take(limit).collect::<String>())
    } else {
        s
    }
}

fn caption(value: impl Into<String>) -> impl IntoElement {
    text(value.into())
        .text_size(px(c::TEXT_CAPTION))
        .text_color(c::muted())
}

fn field_line(label: &str, value: impl Into<String>) -> AnyElement {
    view()
        .flex_row()
        .items_center()
        .flex_wrap()
        .gap_2()
        .child(caption(label.to_string()))
        .child(
            text(value.into())
                .text_size(px(c::TEXT_SMALL))
                .text_color(c::ink()),
        )
        .into_element()
}

fn heading(title: String) -> impl IntoElement {
    view().child(
        text(title)
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(c::TEXT_TITLE))
            .text_color(c::ink()),
    )
}

fn block(title: String, content: AnyElement) -> AnyElement {
    view()
        .gap_2()
        .p_4()
        .rounded(px(c::CARD_RADIUS))
        .border_1()
        .border_color(c::edge())
        .bg(c::surface())
        .flex_col()
        .child(heading(title))
        .child(content)
        .into_element()
}

fn mono(text_value: String) -> AnyElement {
    view()
        .p_3()
        .rounded(px(8.))
        .bg(c::control())
        .border_1()
        .border_color(c::edge())
        .child(
            text(text_value)
                .text_size(px(c::TEXT_CAPTION))
                .text_color(c::ink()),
        )
        .into_element()
}

fn error(snap: &Value, key: &str) -> AnyElement {
    let msg = if snap.get("initialized").and_then(Value::as_bool) == Some(false) {
        l("uninitialized")
    } else {
        l(key)
    };
    view()
        .p_3()
        .rounded(px(8.))
        .bg(c::danger_soft())
        .border_1()
        .border_color(c::danger_color())
        .child(
            text(msg)
                .text_color(c::danger_color())
                .text_size(px(c::TEXT_SMALL)),
        )
        .into_element()
}

fn render_status(snap: &Value, ui: Ui) -> AnyElement {
    let initialized = snap
        .get("initialized")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    let busy = ui.busy.get();
    let mut col = view().gap_3().flex_col();
    if !initialized {
        col = col.child(error(snap, "uninitialized"));
    }
    let persisted = snap
        .get("state_persisted_ok")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    col = col
        .child(field_line(
            &l("platform"),
            snap.get("platform").and_then(Value::as_str).unwrap_or("-"),
        ))
        .child(field_line(
            &l("revision"),
            snap.get("revision")
                .map(Value::to_string)
                .unwrap_or_else(|| "-".into()),
        ))
        .child(field_line(
            &l("state_revision"),
            snap.get("state_revision")
                .map(Value::to_string)
                .unwrap_or_else(|| "-".into()),
        ))
        .child(field_line(
            &l("persistence"),
            if persisted {
                l("persisted")
            } else {
                l("error_state")
            },
        ))
        .child(field_line(
            &l("profile"),
            snap.get("profile_id")
                .and_then(Value::as_str)
                .unwrap_or("-"),
        ))
        .child(field_line(&l("kernel_runtime"), l("kernel_not_verified")));
    if let Some(code) = snap.get("state_error").and_then(Value::as_str) {
        col = col.child(error(snap, code));
    }
    let mut row = view()
        .flex_row()
        .items_center()
        .flex_wrap()
        .gap_2()
        .child(heading(l("status_heading")))
        .child(view().flex_1());
    row = row.child(c::action(&l("refresh"), !busy, move || {
        handle_press(ui, "refresh")
    }));
    card_block(row.into_element(), col.into_element())
}

fn card_block(header: AnyElement, body: AnyElement) -> AnyElement {
    view()
        .flex_col()
        .gap_3()
        .p_4()
        .rounded(px(c::CARD_RADIUS))
        .border_1()
        .border_color(c::edge())
        .bg(c::surface())
        .child(header)
        .child(body)
        .into_element()
}

fn render_active(snap: &Value) -> AnyElement {
    let active = snap.get("active").filter(|v| !v.is_null());
    let content = match active {
        None => text(l("no_active"))
            .text_size(px(c::TEXT_SMALL))
            .text_color(c::muted())
            .into_element(),
        Some(active) => {
            let mut col = view().gap_2().flex_col();
            if let Some(summary) = active.get("summary") {
                if let Some(rev) = summary.get("revision").or_else(|| active.get("revision")) {
                    col = col.child(field_line(&l("active_rev"), rev.to_string()));
                }
                col = col.child(mono(pretty_limited(summary, 7000)));
                col = col.child(render_diff(summary));
                col = col.child(render_traces(summary));
            } else {
                col = col.child(mono(pretty_limited(active, 7000)));
            }
            col.into_element()
        }
    };
    block(l("active_heading"), content)
}

fn render_diff(summary: &Value) -> AnyElement {
    let diffs = summary
        .get("diff")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if diffs.is_empty() {
        return field_line(&l("diff"), l("none"));
    }
    let mut col = view().gap_1().flex_col().child(caption(l("diff")));
    for d in diffs.iter().take(120) {
        let path = d.get("path").and_then(Value::as_str).unwrap_or("?");
        let kind = d.get("kind").and_then(Value::as_str).unwrap_or("");
        let stage = d.get("stage").and_then(Value::as_str).unwrap_or("");
        let reason = d.get("reason").and_then(Value::as_str).unwrap_or("");
        let action = d.get("action").and_then(Value::as_str).unwrap_or("");
        let before = compact(d.get("before").unwrap_or(&Value::Null));
        let after = compact(d.get("after").unwrap_or(&Value::Null));
        let line = format!(
            "{path} · {kind}/{stage}/{action} · {reason} | {}: {before} → {}: {after}",
            l("before"),
            l("after")
        );
        col = col.child(
            text(line)
                .text_size(px(c::TEXT_CAPTION))
                .text_color(c::ink()),
        );
    }
    if diffs.len() > 120 {
        col = col.child(caption(format!("… +{}", diffs.len() - 120)));
    }
    col.into_element()
}

fn render_traces(summary: &Value) -> AnyElement {
    let traces = summary
        .get("traces")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if traces.is_empty() {
        return field_line(&l("traces"), l("none"));
    }
    let mut col = view().gap_1().flex_col().child(caption(l("traces")));
    for t in traces.iter().take(100) {
        let path = t.get("path").and_then(Value::as_str).unwrap_or("?");
        let class = t
            .get("classification")
            .and_then(Value::as_str)
            .unwrap_or("");
        let decision = t.get("decision").and_then(Value::as_str).unwrap_or("");
        let action = t.get("action").and_then(Value::as_str).unwrap_or("");
        let verification = t.get("verification").and_then(Value::as_str).unwrap_or("");
        let reason = t.get("reason").and_then(Value::as_str).unwrap_or("");
        let line = format!("{path} · {class}/{decision}/{action} · {verification} · {reason}");
        col = col.child(
            text(line)
                .text_size(px(c::TEXT_CAPTION))
                .text_color(c::ink()),
        );
    }
    if traces.len() > 100 {
        col = col.child(caption(format!("… +{}", traces.len() - 100)));
    }
    col.into_element()
}

fn render_pending(snap: &Value, ui: Ui) -> AnyElement {
    let busy = ui.busy.get();
    let pending = snap.get("pending").filter(|v| v.is_object());
    let body = match pending {
        None => view()
            .gap_2()
            .flex_col()
            .child(
                text(l("no_pending_desc"))
                    .text_color(c::muted())
                    .text_size(px(c::TEXT_SMALL)),
            )
            .into_element(),
        Some(p) => {
            let mut col = view().gap_2().flex_col();
            col = col.child(field_line(
                &l("digest"),
                p.get("digest").and_then(Value::as_str).unwrap_or("-"),
            ));
            col = col.child(field_line(
                &l("state_revision"),
                p.get("state_revision")
                    .map(Value::to_string)
                    .unwrap_or_else(|| "-".into()),
            ));
            col = col.child(field_line(
                &l("expires"),
                p.get("expires_at")
                    .map(Value::to_string)
                    .unwrap_or_else(|| "-".into()),
            ));
            col = col.child(field_line(
                &l("needs_confirmation"),
                compact(p.get("needs_confirmation").unwrap_or(&Value::Null)),
            ));
            if let Some(kv) = p.get("kernel_verification").filter(|v| !v.is_null()) {
                let ok = kv.get("ok").and_then(Value::as_bool).unwrap_or(false);
                col = col.child(field_line(
                    &l("verification"),
                    if ok {
                        l("kernel_verified")
                    } else {
                        l("kernel_not_run")
                    },
                ));
                col = col.child(mono(pretty_limited(kv, 3500)));
            } else {
                col = col.child(field_line(&l("verification"), l("kernel_not_run")));
            }
            if let Some(summary) = p.get("summary") {
                col = col.child(mono(pretty_limited(summary, 8000)));
                col = col.child(render_diff(summary));
                col = col.child(render_traces(summary));
            }
            if let Some(diags) = p.get("diagnostics").and_then(Value::as_array) {
                let mut dc = view().gap_1().flex_col();
                for d in diags.iter().take(60) {
                    dc = dc.child(diag_line(d));
                }
                col = col.child(dc);
            }
            col.into_element()
        }
    };
    let header = view()
        .flex_row()
        .items_center()
        .flex_wrap()
        .gap_2()
        .child(heading(l("pending_heading")))
        .child(view().flex_1())
        .child(c::action(
            &l("confirm"),
            !busy && pending.is_some(),
            move || handle_press(ui, "confirm"),
        ))
        .child(c::action(
            &l("cancel"),
            !busy && pending.is_some(),
            move || handle_press(ui, "cancel"),
        ))
        .into_element();
    card_block(header, body)
}

fn diag_line(d: &Value) -> AnyElement {
    let severity = d
        .get("severity")
        .or_else(|| d.get("level"))
        .and_then(Value::as_str)
        .unwrap_or("error");
    let code = d.get("code").and_then(Value::as_str).unwrap_or("");
    let path = d.get("path").and_then(Value::as_str).unwrap_or("");
    let message = d.get("message").and_then(Value::as_str).unwrap_or("");
    let color = if severity == "error" || severity == "blocking" {
        c::danger_color()
    } else if severity == "warning" {
        c::warn_color()
    } else {
        c::muted()
    };
    text(format!("[{severity}] {code} {path} — {message}"))
        .text_size(px(c::TEXT_CAPTION))
        .text_color(color)
        .into_element()
}

fn render_last(snap: &Value) -> AnyElement {
    let Some(last) = snap.get("last").filter(|v| v.is_object()) else {
        return block(
            l("last_heading"),
            text(l("no_last"))
                .text_color(c::muted())
                .text_size(px(c::TEXT_SMALL))
                .into_element(),
        );
    };
    let ok = last.get("ok").and_then(Value::as_bool).unwrap_or(false);
    let action = last.get("action").and_then(Value::as_str).unwrap_or("-");
    let data = last.get("data").unwrap_or(&Value::Null);
    let mut col = view().gap_2().flex_col();
    col = col.child(field_line(&l("action_label"), action));
    col = col.child(field_line(
        &l("result"),
        if ok { l("ok") } else { l("failed") },
    ));
    if let Some(stage) = data.get("stage").and_then(Value::as_str) {
        col = col.child(field_line(&l("stage"), stage));
    }
    if let Some(diags) = last
        .get("diagnostics")
        .and_then(Value::as_array)
        .filter(|a| !a.is_empty())
    {
        let mut dc = view().gap_1().flex_col();
        for d in diags.iter().take(80) {
            dc = dc.child(diag_line(d));
        }
        col = col.child(dc);
    }
    if action == "capabilities" {
        let counts = data.get("counts").unwrap_or(&Value::Null);
        col = col.child(mono(pretty_limited(counts, 3000)));
    } else if let Some(parsed) = data.get("parsed").filter(|v| !v.is_null()) {
        col = col
            .child(caption(l("raw_stage")))
            .child(mono(pretty_limited(parsed, 5000)));
    }
    if let Some(summary) = data.get("summary").filter(|v| !v.is_null()) {
        col = col.child(mono(pretty_limited(summary, 8000)));
        col = col.child(render_diff(summary));
        col = col.child(render_traces(summary));
    }
    if let Some(traces) = data
        .get("traces")
        .and_then(Value::as_array)
        .filter(|a| !a.is_empty())
    {
        col = col.child(render_traces(data));
        let _ = traces;
    }
    let wrapped = error_or_ok(last, col.into_element());
    block(l("last_heading"), wrapped)
}

fn error_or_ok(last: &Value, content: AnyElement) -> AnyElement {
    let ok = last.get("ok").and_then(Value::as_bool).unwrap_or(false);
    let title = if ok { l("ok") } else { l("failed") };
    let color = if ok { c::mint() } else { c::danger_color() };
    view()
        .gap_2()
        .flex_col()
        .child(text(title).text_size(px(c::TEXT_SMALL)).text_color(color))
        .child(content)
        .into_element()
}

/// Borrow zero-copy text from the build-time-compiled locale table.
fn hint(key: &str) -> &'static str {
    let locale_key = match key {
        "api_port" => "api_port_hint",
        "control_secret_hint"
        | "reserved_ports_hint"
        | "acknowledged_hint"
        | "kernel_exe_hint"
        | "capability_search_hint"
        | "input_hint" => key,
        _ => "input_hint",
    };
    super::l_static(locale_key).unwrap_or("")
}

pub(super) fn toggle_ack(current: &str, path: &str) -> String {
    let mut items: Vec<&str> = current
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if let Some(pos) = items.iter().position(|p| *p == path) {
        items.remove(pos);
    } else {
        items.push(path);
    }
    items.join(",")
}

pub(super) fn is_ack(current: &str, path: &str) -> bool {
    current.split(',').map(str::trim).any(|p| p == path)
}

pub(super) fn ack_candidates(snap: &Value) -> Vec<String> {
    let data = snap.get("last").and_then(|v| v.get("data"));
    let mut out: Vec<String> = Vec::new();
    let mut push = |path: &str| {
        let path = path.trim();
        if !path.is_empty() && !out.iter().any(|p| p == path) {
            out.push(path.to_string());
        }
    };
    if let Some(items) = data
        .and_then(|d| d.get("needs_confirmation"))
        .and_then(Value::as_array)
    {
        for path in items.iter().filter_map(Value::as_str) {
            push(path);
        }
    }
    // Before the user acknowledges anything `needs_confirmation` is empty, but the diagnostics
    // already identify every path that needs a decision. Build the checklist from them.
    for diag in data
        .and_then(|d| d.get("diagnostics"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        if diag.get("code").and_then(Value::as_str) == Some("compat_needs_confirmation")
            && let Some(path) = diag.get("path").and_then(Value::as_str)
        {
            push(path);
        }
    }
    out
}

fn option_inputs(ui: Ui, snap: &Value) -> AnyElement {
    let busy = ui.busy.get();
    let mut col = view().gap_3().flex_col();
    col = col.child(c::setting_row(
        &l("api_port"),
        None,
        c::field(ui.api_port, hint("api_port")),
    ));
    for (label_key, active, sig, on_key, off_key) in [
        (
            "allow_lan",
            ui.allow_lan.get(),
            ui.allow_lan,
            "allow_lan",
            "allow_lan",
        ),
        ("ipv6", ui.ipv6.get(), ui.ipv6, "ipv6", "ipv6"),
        (
            "tun_allowed",
            ui.tun_allowed.get(),
            ui.tun_allowed,
            "tun_allowed",
            "tun_allowed",
        ),
    ] {
        let label = format!("{}: {}", l(label_key), if active { "✓" } else { "—" });
        let _ = (on_key, off_key);
        col = col.child(
            c::segment_button(&label, active, !busy, move || sig.set(!active)).into_element(),
        );
    }
    col = col.child(c::setting_row(
        &l("control_secret"),
        Some(l("control_secret_hint")),
        c::masked_field(ui.secret, hint("control_secret_hint")),
    ));
    col = col.child(c::setting_row(
        &l("reserved_ports"),
        Some(l("reserved_ports_hint")),
        c::field(ui.reserved, hint("reserved_ports_hint")),
    ));
    col = col.child(c::setting_row(
        &l("acknowledged"),
        Some(l("acknowledged_hint")),
        c::field(ui.acknowledged, hint("acknowledged_hint")),
    ));
    let pending_acks = ack_candidates(snap);
    if !pending_acks.is_empty() {
        let current = ui.acknowledged.get();
        let mut list = view()
            .gap_2()
            .flex_col()
            .child(caption(l("ack_list_label")));
        for item in pending_acks.iter() {
            let selected = is_ack(&current, item);
            let label = format!("{} {item}", if selected { "✓" } else { "□" });
            let path = item.to_string();
            let sig = ui.acknowledged;
            list = list.child(
                c::segment_button(&label, selected, !busy, move || {
                    sig.set(toggle_ack(&sig.get(), &path));
                })
                .into_element(),
            );
        }
        col = col.child(list);
    }
    col.child(
        text(l("secret_note"))
            .text_size(px(c::TEXT_CAPTION))
            .text_color(c::muted()),
    )
    .into_element()
}

fn render_config(ui: Ui, snap: &Value) -> AnyElement {
    let busy = ui.busy.get();
    let pending_ready = snap
        .get("pending")
        .and_then(|p| p.get("digest"))
        .and_then(Value::as_str)
        .is_some();
    let mut col = view().gap_4().flex_col();
    col = col.child(render_active(snap));
    let yaml_input = nsh_base::input()
        .value(move || ui.yaml.get())
        .on_change(move |v: &str| {
            if ui.yaml.get() != v {
                ui.yaml.set(v.to_owned());
                // Acknowledgements are bound to the reviewed text, not just a path name.
                ui.acknowledged.set(String::new());
            }
        })
        .placeholder(l("yaml_placeholder"))
        .multiline(true)
        .min_h(px(170.))
        .flex_1()
        .rounded(px(c::CONTROL_RADIUS))
        .border_1()
        .border_color(c::edge())
        .bg(c::control())
        .text_color(c::ink())
        .px_3()
        .py_2();
    let yaml_tools = view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(c::action(&l("sample"), !busy, move || {
            ui.yaml.set(SAMPLE.to_string())
        }))
        .child(c::action(&l("use_current"), !busy, move || {
            handle_press(ui, "use_current")
        }))
        .child(c::action(&l("copy_candidate"), !busy, move || {
            let yaml = ui.yaml.get();
            if yaml.trim().is_empty() {
                ui.notice.set(l("need_yaml"));
                return;
            }
            let ok_msg = l("copied");
            let fail_msg = l("copy_failed");
            spawn(async move {
                let result = nsh_core::element::set_clipboard_text(yaml).await;
                ui.notice.set(
                    if matches!(result, nsh_core::element::ClipboardWrite::Failed) {
                        fail_msg
                    } else {
                        ok_msg
                    },
                );
            });
        }))
        .child(c::action(&l("clear"), !busy, move || {
            ui.yaml.set(String::new())
        }))
        .child(view().flex_1());
    let yaml_card = view()
        .gap_2()
        .p_4()
        .rounded(px(c::CARD_RADIUS))
        .border_1()
        .border_color(c::edge())
        .bg(c::surface())
        .flex_col()
        .child(heading(l("config_heading")))
        .child(caption(l("yaml_label")))
        .child(yaml_input)
        .child(yaml_tools)
        .into_element();
    col = col.child(yaml_card);
    col = col.child(block(l("options_heading"), option_inputs(ui, snap)));
    let enabled_yaml = !busy && !ui.yaml.get().trim().is_empty();
    let actions = view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(c::primary_action(&l("parse"), enabled_yaml, move || {
            handle_press(ui, "parse")
        }))
        .child(c::primary_action(&l("finalize"), enabled_yaml, move || {
            handle_press(ui, "finalize")
        }))
        .child(c::action(
            &l("confirm"),
            !busy && pending_ready,
            move || handle_press(ui, "confirm"),
        ))
        .child(c::action(&l("cancel"), !busy && pending_ready, move || {
            handle_press(ui, "cancel")
        }))
        .into_element();
    let verify_row = view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(c::field(ui.kernel_exe, hint("kernel_exe_hint")))
        .child(c::action(
            &l("verify_kernel"),
            !busy && pending_ready && !ui.kernel_exe.get().trim().is_empty(),
            move || handle_press(ui, "verify_kernel"),
        ))
        .into_element();
    let action_body = view()
        .gap_3()
        .flex_col()
        .child(actions)
        .child(caption(l("kernel_exe")))
        .child(verify_row)
        .into_element();
    col = col.child(block(l("actions_heading"), action_body));
    col = col.child(render_pending(snap, ui));
    col = col.child(render_last(snap));
    col.into_element()
}

fn capability_row(f: &Value) -> AnyElement {
    let path = f.get("path").and_then(Value::as_str).unwrap_or("?");
    let class = f
        .get("classification")
        .and_then(Value::as_str)
        .unwrap_or("");
    let decision = f.get("decision").and_then(Value::as_str).unwrap_or("");
    let risk = f.get("risk").and_then(Value::as_str).unwrap_or("");
    let verification = f.get("verification").and_then(Value::as_str).unwrap_or("");
    let transform = f
        .get("transform")
        .map(compact)
        .unwrap_or_else(|| "-".into());
    let platforms = f
        .get("platforms")
        .map(compact)
        .unwrap_or_else(|| "-".into());
    let notes = f.get("notes").and_then(Value::as_str).unwrap_or("");
    let title = format!(
        "{path} · {} / {} · {}",
        tr_or("classification", class),
        tr_or("decision", decision),
        tr_or("risk", risk)
    );
    let detail = format!(
        "{}: {} · {}: {} · {}: {} · {}: {}",
        l("transform"),
        transform,
        l("platforms"),
        platforms,
        l("verification"),
        tr_or("verified", verification),
        l("notes"),
        notes
    );
    view()
        .gap_1()
        .p_3()
        .rounded(px(8.))
        .bg(c::control())
        .border_1()
        .border_color(c::edge())
        .child(
            text(title)
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(c::TEXT_SMALL))
                .text_color(c::ink()),
        )
        .child(
            text(detail)
                .text_size(px(c::TEXT_CAPTION))
                .text_color(c::muted()),
        )
        .into_element()
}

fn render_capabilities(ui: Ui, snap: &Value) -> AnyElement {
    let busy = ui.busy.get();
    let fields = snap
        .get("capability_table")
        .and_then(|c| c.get("fields"))
        .and_then(Value::as_array)
        .cloned();
    let mut col = view().gap_3().flex_col();
    col = col
        .child(heading(l("capabilities_heading")))
        .child(caption(l("capabilities_hint")));
    let counts = snap.get("capabilities").unwrap_or(&Value::Null);
    let classification = counts.get("by_classification").unwrap_or(&Value::Null);
    let decisions = counts.get("by_decision").unwrap_or(&Value::Null);
    let verification = counts.get("by_verification").unwrap_or(&Value::Null);
    col = col.child(mono(format!(
        "{}: {classification}\n{}: {decisions}\n{}: {verification}",
        l("classification"),
        l("decision"),
        l("verification")
    )));
    if let Some(fields) = fields {
        let query = ui.cap_search.get().trim().to_ascii_lowercase();
        let all_only = ui.cap_review.get();
        let total = fields.len();
        let matches: Vec<Value> = fields
            .into_iter()
            .filter(|f| {
                let class = f
                    .get("classification")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let decision = f.get("decision").and_then(Value::as_str).unwrap_or("");
                if all_only && class == "keep" && decision == "preserve" {
                    return false;
                }
                if query.is_empty() {
                    return true;
                }
                let hay = serde_json::to_string(f)
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                hay.contains(&query)
            })
            .collect();
        let shown = matches.len();
        col = col.child(c::field(ui.cap_search, hint("capability_search_hint")));
        let all_label = l("capability_all");
        let review_label = l("capability_review");
        col = col.child(
            c::segmented_bar(vec![
                c::segment_button(&all_label, !all_only, true, move || {
                    ui.cap_review.set(false)
                })
                .into_element(),
                c::segment_button(&review_label, all_only, true, move || {
                    ui.cap_review.set(true)
                })
                .into_element(),
            ])
            .into_element(),
        );
        col = col.child(field_line(&l("total_fields"), format!("{shown} / {total}")));
        if matches.is_empty() {
            col = col.child(
                text(l("no_capability_matches"))
                    .text_color(c::muted())
                    .text_size(px(c::TEXT_SMALL)),
            );
        } else {
            let limit = 80usize;
            let mut list = view().gap_2().flex_col();
            for f in matches.iter().take(limit) {
                list = list.child(capability_row(f));
            }
            if shown > limit {
                let msg = l("show_more")
                    .replace("{shown}", &limit.to_string())
                    .replace("{total}", &shown.to_string());
                list = list.child(caption(msg));
            }
            col = col.child(list);
        }
    } else {
        col = col
            .child(
                text(l("loading_capabilities"))
                    .text_color(c::muted())
                    .text_size(px(c::TEXT_SMALL)),
            )
            .child(c::primary_action(
                &l("load_capabilities"),
                !busy,
                move || handle_press(ui, "capabilities"),
            ));
    }
    col.into_element()
}

pub(super) fn render(ui: Ui) -> AnyElement {
    let snap = ui.snap.get();
    let tab = ui.tab.get();
    let notice = ui.notice.get();
    let busy = ui.busy.get();
    let mut tabs = view().flex_row().items_center().flex_wrap().gap_2();
    let config_label = l("tab_config");
    let cap_label = l("tab_capabilities");
    tabs = tabs
        .child(
            c::segment_button(&config_label, tab == "config", true, move || {
                ui.tab.set("config".into())
            })
            .into_element(),
        )
        .child(
            c::segment_button(&cap_label, tab == "capabilities", true, move || {
                ui.tab.set("capabilities".into())
            })
            .into_element(),
        )
        .child(view().flex_1())
        .child(c::tag(notice, if busy { c::accent() } else { c::muted() }))
        .child(c::action(&l("copy_report"), true, move || {
            let report = super::redacted_report(&ui.snap.get());
            let ok_msg = l("copied");
            let fail_msg = l("copy_failed");
            spawn(async move {
                let result = nsh_core::element::set_clipboard_text(report).await;
                ui.notice.set(
                    if matches!(result, nsh_core::element::ClipboardWrite::Failed) {
                        fail_msg
                    } else {
                        ok_msg
                    },
                );
            });
        }));
    let body = if tab == "capabilities" {
        render_capabilities(ui, &snap)
    } else {
        render_config(ui, &snap)
    };
    view()
        .p_4()
        .gap_4()
        .flex_col()
        .max_w(px(980.))
        .child(
            view()
                .gap_1()
                .flex_col()
                .child(
                    text(l("title"))
                        .font_weight(FontWeight::BOLD)
                        .text_size(px(c::TEXT_PAGE))
                        .text_color(c::ink()),
                )
                .child(caption(l("subtitle"))),
        )
        .child(tabs.into_element())
        .child(render_status(&snap, ui))
        .child(body)
        .into_element()
}
