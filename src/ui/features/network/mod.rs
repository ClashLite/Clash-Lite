//! DNS/TUN advanced settings panel. It reads the network snapshot and emits
//! `Message::Feature` intents only: every edit and transient change goes through
//! the backend-owned state machine. No host command is issued from this module.

use crate::features::common::{FeatureCommand, RequestEnvelope};
use crate::service::Message;
use crate::ui::components::{
    accent, action, compact, control, danger_action, danger_color, edge, ink, muted,
    primary_action, segment_button, setting_switch, warn_color,
};
use nsh_core::prelude::*;
use serde_json::{Value, json};
use std::cell::Cell;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

const EN: &str = include_str!("../../../../locales/features/network/en.json");
const ZH: &str = include_str!("../../../../locales/features/network/zh-CN.json");

fn strings() -> &'static (Value, Value) {
    static STRINGS: OnceLock<(Value, Value)> = OnceLock::new();
    STRINGS.get_or_init(|| {
        (
            serde_json::from_str(EN).unwrap_or(Value::Null),
            serde_json::from_str(ZH).unwrap_or(Value::Null),
        )
    })
}

/// The build script only compiles locale files at `locales/`; this module uses its
/// own side-by-side JSON without touching that shared build script.
fn loc(key: &'static str) -> &'static str {
    let (en, zh) = strings();
    let table = if crate::i18n::current_tag() == "zh-CN" {
        zh
    } else {
        en
    };
    table.get(key).and_then(Value::as_str).unwrap_or(key)
}

#[derive(Clone)]
struct Ctx {
    profile_id: Option<String>,
    revision: u64,
}

impl Ctx {
    fn from_snapshot(s: &Value) -> Self {
        Self {
            profile_id: s["profile"]["id"].as_str().map(str::to_owned),
            revision: s["profile"]["revision"].as_u64().unwrap_or(0),
        }
    }
    fn edit(&self, draft: Value) {
        send(self, "edit", json!({ "settings": draft }));
    }
}

thread_local! {
    // A copied ElementRef is kept between rebuilds so the post-render reveal
    // targets the row that was actually committed for the focused path.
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
    let envelope = RequestEnvelope::new(next_request_id(), ctx.profile_id.clone(), ctx.revision);
    let cmd = FeatureCommand::new("network", action_name, envelope, payload);
    crate::session::send(Message::Feature(cmd));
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

fn card_view() -> View {
    view()
        .flex_col()
        .gap_2()
        .p_3()
        .w_full()
        .min_w(px(0.))
        .rounded(px(12.))
        .border_1()
        .border_color(rgb(edge()))
        .bg(rgb(control()))
}

fn heading(label: &'static str, hint: &'static str) -> AnyElement {
    view()
        .flex_col()
        .gap_1()
        .w_full()
        .min_w(px(0.))
        .child(
            text(loc(label))
                .font_weight(FontWeight::SEMIBOLD)
                .text_size(px(16.)),
        )
        .child(text(loc(hint)).text_size(px(12.)).text_color(rgb(muted())))
        .into_element()
}

fn chip(label: impl Into<String>, color: u32) -> AnyElement {
    view()
        .px_2()
        .py_1()
        .rounded(px(6.))
        .border_1()
        .border_color(rgb(color))
        .child(text(label.into()).text_size(px(12.)).text_color(rgb(color)))
        .into_element()
}

fn labeled(label: &'static str, hint: &'static str, field: AnyElement) -> AnyElement {
    view()
        .flex_col()
        .gap_1()
        .w_full()
        .min_w(px(0.))
        .child(
            text(loc(label))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(ink())),
        )
        .child(text(loc(hint)).text_size(px(12.)).text_color(rgb(muted())))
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
        .rounded(px(8.))
        .border_1()
        .border_color(rgb(edge()))
        .bg(rgb(control()))
        .px_3();
    let field = if multiline {
        field.multiline(true).min_h(px(64.))
    } else {
        field.h(px(36.))
    };
    field.into_element()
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

fn reason_label(can: &Value, key: &str) -> String {
    let code = can[format!("{key}_reason")].as_str().unwrap_or("");
    let mapped = match code {
        "no_changes" => loc("reason_no_changes"),
        "validation.failed" => loc("reason_validation_failed"),
        "draft.unsaved" => loc("reason_draft_unsaved"),
        "preview.missing" => loc("reason_preview_missing"),
        "preview.expired" => loc("reason_preview_expired"),
        "preview.stale" => loc("reason_preview_stale"),
        "host.recovery_required" => loc("reason_host_recovery"),
        "host.interface_unavailable" => loc("reason_iface_unavailable"),
        "compat.authorization_required" => loc("reason_authorization_required"),
        "compat.adoption_required" => loc("reason_adoption_required"),
        _ => loc("reason_unknown"),
    };
    if code.is_empty() {
        mapped.to_owned()
    } else {
        format!("{mapped} ({code})")
    }
}

fn header_card(snap: &Value) -> AnyElement {
    let mut c = card_view();
    c = c.child(
        view()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                text(loc("title"))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(22.)),
            )
            .child(chip(loc("sim_badge"), warn_color())),
    );
    c = c.child(text(loc("subtitle")).text_color(rgb(muted())));
    c = c.child(text(loc("sim_note")).text_color(rgb(warn_color())));
    let status = crate::session::status();
    if status.save_failed {
        c = c.child(text(crate::i18n::t().service.save_failed).text_color(rgb(warn_color())));
    } else if let Some(error) = status.error.as_ref().or(status.network_error.as_ref()) {
        c = c.child(text(error.clone()).text_color(rgb(warn_color())));
    } else if status.dns.custom
        && status.dns.advanced.as_ref().is_some_and(|value| {
            crate::features::network::model_digest(value) == snap["preview"]["settings_digest"]
        })
    {
        c = c.child(text(loc("native_saved")));
    }
    c = c.child(
        text(loc("keyboard_hint"))
            .text_color(rgb(muted()))
            .text_size(px(12.)),
    );
    let platform = snap["platform"]["platform"].as_str().unwrap_or("unknown");
    c = c.child(view().flex_row().flex_wrap().gap_2().child(chip(
        format!("{}: {platform}", loc("caps_platform")),
        accent(),
    )));
    c.into_element()
}

fn source_card(ctx: &Ctx, snap: &Value) -> AnyElement {
    let mut c = card_view();
    c = c.child(heading("source_label", "source_hint"));
    let current = snap["source"].as_str().unwrap_or("");
    for (id, label_key, hint_key) in [
        (
            "recommended",
            "source_recommended",
            "source_desc_recommended",
        ),
        ("inherit", "source_inherit", "source_desc_inherit"),
        ("custom", "source_custom", "source_desc_custom"),
    ] {
        let active = current == id;
        let ctx2 = ctx.clone();
        let button = segment_button(loc(label_key), active, true, move || {
            send(&ctx2, "source", json!({ "source": id }));
        })
        .into_element();
        c = c.child(
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(button)
                .child(
                    text(loc(hint_key))
                        .text_color(rgb(muted()))
                        .text_size(px(12.)),
                ),
        );
    }
    let candidate = &snap["candidate"];
    c = c.child(
        text(format!(
            "{}: {} · {}: {} · {}: {}",
            loc("candidate_stage"),
            scalar_text(&candidate["stage"]),
            loc("candidate_origin"),
            scalar_text(&candidate["origin"]),
            loc("candidate_revision"),
            scalar_text(&candidate["revision"]),
        ))
        .text_color(rgb(muted()))
        .text_size(px(12.)),
    );
    c.into_element()
}

fn status_card(snap: &Value) -> AnyElement {
    let mut c = card_view();
    c = c.child(heading("status_label", "status_label"));
    let mut row = view().flex_row().flex_wrap().items_center().gap_2();
    row = row.child(chip(
        if snap["is_dirty"].as_bool().unwrap_or(false) {
            loc("status_dirty")
        } else {
            loc("status_clean")
        },
        accent(),
    ));
    row = row.child(chip(
        if snap["valid"].as_bool().unwrap_or(false) {
            loc("status_valid")
        } else {
            loc("status_invalid")
        },
        if snap["valid"].as_bool().unwrap_or(false) {
            accent()
        } else {
            danger_color()
        },
    ));
    row = row.child(chip(
        if snap["has_saved"].as_bool().unwrap_or(false) {
            loc("status_saved")
        } else {
            loc("status_no_saved")
        },
        muted(),
    ));
    let status = crate::session::status();
    let applied = status.dns.custom
        && status.dns.advanced.as_ref().is_some_and(|s| {
            crate::features::network::model_digest(s) == snap["preview"]["settings_digest"]
        });
    row = row.child(chip(
        if applied {
            loc("status_applied")
        } else {
            loc("status_not_applied")
        },
        if applied { accent() } else { muted() },
    ));
    let preview_label = if snap["preview"].is_null() {
        loc("preview_none")
    } else if snap["preview_expired"].as_bool().unwrap_or(false) {
        loc("preview_expired")
    } else if snap["preview_valid"].as_bool().unwrap_or(false) {
        loc("preview_ready")
    } else {
        loc("preview_stale")
    };
    row = row.child(chip(preview_label, accent()));
    c = c.child(row);
    if let Some(pv) = snap.get("preview").filter(|v| v.is_object()) {
        c = c.child(
            text(format!(
                "{}: {} ms ({} ms) · digest {}",
                loc("preview_label"),
                scalar_text(&pv["expires_in_ms"]),
                scalar_text(&pv["expires_ms"]),
                scalar_text(&pv["digest"]),
            ))
            .text_color(rgb(muted()))
            .text_size(px(12.)),
        );
    }
    let host = &snap["host"];
    if host["degraded"].as_str().is_some() {
        c = c.child(
            text(format!(
                "{}: {}",
                loc("reason_iface_unavailable"),
                scalar_text(&host["degraded"])
            ))
            .text_color(rgb(danger_color())),
        );
    }
    if host["pending_recovery"].as_bool().unwrap_or(false) {
        c = c.child(text(loc("reason_host_recovery")).text_color(rgb(warn_color())));
    }
    c.into_element()
}

fn actions_card(ctx: &Ctx, snap: &Value) -> AnyElement {
    let can = &snap["can"];
    let enabled = |k: &str| can[k].as_bool().unwrap_or(false);
    let mut c = card_view();
    let mut row = view().flex_row().flex_wrap().items_center().gap_2();
    row = row.child(atomic_button(
        ctx,
        "action_save",
        enabled("save"),
        "save",
        Value::Null,
        true,
    ));
    row = row.child(atomic_button(
        ctx,
        "action_preview",
        enabled("preview"),
        "preview",
        Value::Null,
        true,
    ));
    let digest = snap["preview"]["digest"].as_str().unwrap_or("").to_owned();
    let apply_payload = json!({"digest":digest});
    row = row.child(atomic_button(
        ctx,
        "action_apply",
        snap["preview_valid"] == true && snap["valid"] == true,
        "apply",
        apply_payload,
        true,
    ));
    row = row.child(atomic_button(
        ctx,
        "action_cancel",
        enabled("cancel"),
        "cancel",
        Value::Null,
        false,
    ));
    row = row.child(atomic_button(
        ctx,
        "action_retry",
        enabled("retry"),
        "retry",
        Value::Null,
        false,
    ));
    row = row.child(atomic_button(
        ctx,
        "action_discard",
        enabled("discard"),
        "discard",
        Value::Null,
        false,
    ));
    row = row.child(atomic_button(
        ctx,
        "action_reset",
        enabled("reset"),
        "reset_defaults",
        Value::Null,
        false,
    ));
    c = c.child(row);
    for key in ["save", "preview"] {
        if can[key].as_bool() != Some(true) {
            c = c.child(
                text(format!("{}: {}", key, reason_label(can, key)))
                    .text_size(px(12.))
                    .text_color(rgb(muted())),
            );
        }
    }
    if let Some(f) = snap.get("feedback").filter(|v| v.is_object()) {
        let ok = f["ok"].as_bool().unwrap_or(false);
        let mut frow = view().flex_row().flex_wrap().items_center().gap_2();
        frow = frow.child(chip(
            if ok {
                loc("feedback_ok")
            } else {
                loc("feedback_failed")
            },
            if ok { accent() } else { danger_color() },
        ));
        frow = frow.child(
            text(format!(
                "{}: {} · {}: {} · {}: {}",
                loc("feedback_action"),
                scalar_text(&f["action"]),
                loc("diagnostics_title"),
                scalar_text(&f["code"]),
                loc("source_label"),
                scalar_text(&f["phase"]),
            ))
            .text_size(px(12.))
            .text_color(rgb(muted())),
        );
        c = c.child(frow);
    }
    if let Some(f) = snap.get("last_failure").filter(|v| v.is_object()) {
        c = c.child(
            text(format!(
                "{}: {} · {}",
                loc("last_failure"),
                scalar_text(&f["code"]),
                loc("retry_hint"),
            ))
            .text_color(rgb(danger_color()))
            .text_size(px(12.)),
        );
    }
    let notices = snap["notices"].as_array().cloned().unwrap_or_default();
    if !notices.is_empty() {
        c = c.child(text(loc("notices_title")).font_weight(FontWeight::SEMIBOLD));
        for n in notices {
            c = c.child(
                text(scalar_text(&n))
                    .text_size(px(12.))
                    .text_color(rgb(warn_color())),
            );
        }
    }
    c.into_element()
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

fn provenance_card(ctx: &Ctx, snap: &Value) -> AnyElement {
    let open = snap["view"]["provenance_open"].as_bool().unwrap_or(false);
    let mut c = card_view();
    c = c.child(heading("provenance_title", "provenance_hint"));
    c = c.child(fold_toggle(
        ctx,
        "provenance_open",
        open,
        "provenance_open",
        "provenance_close",
    ));
    if open && let Some(fields) = snap["provenance"].as_object() {
        // The form has a bounded set of scalar/list fields; policy rows are
        // deliberately not duplicated here. Paths stay literal so they can
        // be compared with diagnostics without a translation lookup.
        for (path, source) in fields {
            let label = match source.as_str().unwrap_or("") {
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
            c = c.child(
                view()
                    .flex_row()
                    .flex_wrap()
                    .gap_2()
                    .w_full()
                    .min_w(px(0.))
                    .child(text(path.clone()).font_weight(FontWeight::MEDIUM))
                    .child(text(label).text_color(rgb(color)).text_size(px(12.))),
            );
        }
    }
    c.into_element()
}

fn diagnostics_card(ctx: &Ctx, snap: &Value) -> AnyElement {
    let mut c = card_view();
    c = c.child(heading("diagnostics_title", "diagnostics_ok"));
    let focus_path = snap["view"]["focus_path"].as_str().unwrap_or("").to_owned();
    if focus_path.is_empty() {
        c = c.child(text(loc("diagnostics_ok")).text_color(rgb(muted())));
    } else {
        let mut orow = view().flex_row().flex_wrap().items_center().gap_2();
        orow = orow.child(chip(
            format!("{} {focus_path}", loc("focus_is")),
            warn_color(),
        ));
        let ctx2 = ctx.clone();
        orow = orow.child(
            compact(loc("clear_focus"), true, move || {
                send(&ctx2, "view", json!({ "focus_path": "" }));
            })
            .into_element(),
        );
        c = c.child(orow);
    }
    let diags = snap["diagnostics"].as_array().cloned().unwrap_or_default();
    if diags.is_empty() {
        c = c.child(text(loc("diagnostics_ok")).text_color(rgb(accent())));
        return c.into_element();
    }
    for d in diags {
        let severity = d["severity"].as_str().unwrap_or("info").to_owned();
        let color = if severity == "blocking" || severity == "error" {
            danger_color()
        } else {
            warn_color()
        };
        let path = d["path"].as_str().unwrap_or("").to_owned();
        let mut block = view()
            .flex_col()
            .gap_1()
            .w_full()
            .min_w(px(0.))
            .p_2()
            .rounded(px(8.))
            .border_1()
            .border_color(rgb(color));
        block = block.child(
            text(format!(
                "[{}] {} · {}",
                severity,
                scalar_text(&d["code"]),
                path
            ))
            .font_weight(FontWeight::MEDIUM)
            .text_color(rgb(color)),
        );
        block = block.child(text(scalar_text(&d["message"])));
        if !path.is_empty() {
            let ctx2 = ctx.clone();
            let path2 = path.clone();
            block = block.child(
                compact(loc("locate"), true, move || {
                    send(&ctx2, "view", json!({ "focus_path": path2 }));
                })
                .into_element(),
            );
        }
        c = c.child(block);
    }
    c.into_element()
}

fn diff_card(label: &'static str, entries: Option<&Value>) -> AnyElement {
    let mut c = card_view();
    c = c.child(
        text(loc(label))
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(14.)),
    );
    let empty = entries
        .and_then(Value::as_array)
        .is_none_or(|a| a.is_empty());
    if entries.is_none() || empty {
        c = c.child(text(loc("no_diff")).text_color(rgb(muted())));
        return c.into_element();
    }
    let list = entries
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    c = c.child(
        text(
            loc("policy_count")
                .replace("{shown}", &list.len().to_string())
                .replace("{total}", &list.len().to_string()),
        )
        .text_color(rgb(muted())),
    );
    for e in list {
        c = c.child(
            view()
                .flex_col()
                .gap_1()
                .p_2()
                .rounded(px(8.))
                .border_1()
                .border_color(rgb(edge()))
                .child(text(scalar_text(&e["path"])).font_weight(FontWeight::MEDIUM))
                .child(
                    text(format!(
                        "{}: {}",
                        loc("before"),
                        preview_value(&e["before"])
                    ))
                    .text_color(rgb(muted()))
                    .text_size(px(12.)),
                )
                .child(
                    text(format!("{}: {}", loc("after"), preview_value(&e["after"])))
                        .text_color(rgb(accent()))
                        .text_size(px(12.)),
                ),
        );
    }
    c.into_element()
}

fn diff_section(snap: &Value) -> AnyElement {
    let mut c = card_view();
    c = c.child(
        text(loc("diff_title"))
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(16.)),
    );
    c = c.child(diff_card("diff_saved_title", snap.get("diff_saved")));
    c = c.child(diff_card("diff_preview_title", snap.get("diff_preview")));
    c = c.child(diff_card("diff_applied_title", snap.get("diff_applied")));
    c.into_element()
}
fn dns_section(ctx: &Ctx, draft: &Value) -> AnyElement {
    let mut c = card_view();
    c = c.child(heading("dns_title", "dns_hint"));
    for (label, key, hint) in [
        ("dns_nameserver", "nameserver", "list_hint"),
        ("dns_fallback", "fallback", "list_hint"),
        ("dns_default", "default_nameserver", "list_hint"),
        ("dns_proxy", "proxy_server_nameserver", "list_hint"),
        ("dns_direct", "direct_nameserver", "list_hint"),
        ("dns_fake_ip_filter", "fake_ip_filter", "list_hint"),
    ] {
        let path = format!("dns.{key}");
        let initial = join_lines(get(draft, &path));
        let c2 = ctx.clone();
        let d2 = draft.clone();
        let field = text_field(initial, loc("list_hint"), true, move |text| {
            let mut d = d2.clone();
            d["dns"][key] = json!(parse_lines(&text));
            c2.edit(d);
        });
        c = c.child(labeled(label, hint, field));
    }
    for (label, key, hint) in [
        ("dns_enhanced", "enhanced_mode", "dns_scalar_hint"),
        ("dns_fake_ip_range", "fake_ip_range", "dns_scalar_hint"),
    ] {
        let path = format!("dns.{key}");
        let initial = scalar_text(get(draft, &path));
        let c2 = ctx.clone();
        let d2 = draft.clone();
        let field = text_field(initial, loc(hint), false, move |text| {
            let mut d = d2.clone();
            d["dns"][key] = Value::String(text);
            c2.edit(d);
        });
        c = c.child(labeled(label, hint, field));
    }
    let c2 = ctx.clone();
    let d2 = draft.clone();
    c = c.child(setting_switch(
        loc("dns_respect_rules"),
        draft["dns"]["respect_rules"].as_bool().unwrap_or(false),
        true,
        move || {
            let mut d = d2.clone();
            let next = !d["dns"]["respect_rules"].as_bool().unwrap_or(false);
            d["dns"]["respect_rules"] = json!(next);
            c2.edit(d);
        },
    ));
    let c2 = ctx.clone();
    let d2 = draft.clone();
    c = c.child(setting_switch(
        loc("dns_ipv6"),
        draft["ipv6"].as_bool().unwrap_or(false),
        true,
        move || {
            let mut d = d2.clone();
            let next = !d["ipv6"].as_bool().unwrap_or(false);
            d["ipv6"] = json!(next);
            c2.edit(d);
        },
    ));
    c.into_element()
}

fn fallback_filter_section(ctx: &Ctx, draft: &Value) -> AnyElement {
    let mut c = card_view();
    c = c.child(heading("dns_fallback_filter", "dns_scalar_hint"));
    let c2 = ctx.clone();
    let d2 = draft.clone();
    c = c.child(setting_switch(
        loc("fb_geoip"),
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
    ));
    let initial = scalar_text(&draft["dns"]["fallback_filter"]["geoip_code"]);
    let c2 = ctx.clone();
    let d2 = draft.clone();
    c = c.child(labeled(
        "fb_code",
        "field_hint",
        text_field(initial, loc("field_hint"), false, move |text| {
            let mut d = d2.clone();
            d["dns"]["fallback_filter"]["geoip_code"] = Value::String(text);
            c2.edit(d);
        }),
    ));
    for (label, key) in [("fb_ipcidr", "ipcidr"), ("fb_domain", "domain")] {
        let initial = join_lines(&draft["dns"]["fallback_filter"][key]);
        let c2 = ctx.clone();
        let d2 = draft.clone();
        let field = text_field(initial, loc("list_hint"), true, move |text| {
            let mut d = d2.clone();
            d["dns"]["fallback_filter"][key] = json!(parse_lines(&text));
            c2.edit(d);
        });
        c = c.child(labeled(label, "list_hint", field));
    }
    c.into_element()
}

fn policy_index_from_path(path: &str) -> Option<usize> {
    path.strip_prefix("dns.policy[")
        .and_then(|rest| rest.split(']').next())
        .and_then(|n| n.parse::<usize>().ok())
}

fn policy_section(ctx: &Ctx, snap: &Value, draft: &Value) -> AnyElement {
    let mut c = card_view();
    c = c.child(heading("policy_title", "policy_hint"));
    let query = snap["view"]["policy_query"]
        .as_str()
        .unwrap_or("")
        .to_owned();
    let c2 = ctx.clone();
    let search = text_field(
        query.clone(),
        loc("policy_search_hint"),
        false,
        move |text| send(&c2, "view", json!({ "policy_query": text })),
    );
    c = c.child(labeled("policy_search", "policy_search_hint", search));
    let rows = draft["dns"]["policy"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    let mut add_row = view().flex_row().flex_wrap().gap_2();
    let c2 = ctx.clone();
    let d2 = draft.clone();
    add_row = add_row.child(
        action(loc("policy_add"), true, move || {
            let mut d = d2.clone();
            let new_index = d["dns"]["policy"].as_array().map(Vec::len).unwrap_or(0);
            if let Some(arr) = d["dns"]["policy"].as_array_mut() {
                arr.push(json!({ "pattern": "example.com", "servers": ["1.1.1.1"] }));
            }
            c2.edit(d);
            send(
                &c2,
                "view",
                json!({ "focus_path": format!("dns.policy[{new_index}]") }),
            );
        })
        .into_element(),
    );
    let c2 = ctx.clone();
    add_row = add_row.child(
        compact(loc("source_custom"), true, move || {
            send(&c2, "view", json!({ "policy_query": "" }));
        })
        .into_element(),
    );
    c = c.child(add_row);
    let needle = query.trim().to_ascii_lowercase();
    let focus_idx = policy_index_from_path(snap["view"]["focus_path"].as_str().unwrap_or(""));
    let ids: Vec<usize> = rows
        .iter()
        .enumerate()
        .filter(|(index, row)| {
            // A diagnostic target stays visible even if the search would hide it.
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
    c = c.child(
        text(
            loc("policy_count")
                .replace("{shown}", &ids.len().to_string())
                .replace("{total}", &rows.len().to_string()),
        )
        .text_size(px(12.))
        .text_color(rgb(muted())),
    );
    if rows.is_empty() {
        c = c.child(text(loc("policy_empty")).text_color(rgb(muted())));
    } else if ids.is_empty() {
        c = c.child(text(loc("policy_no_matches")).text_color(rgb(muted())));
    }
    for idx in ids {
        let row = &rows[idx];
        let focused = focus_idx == Some(idx);
        let mut block = view()
            .flex_col()
            .gap_2()
            .p_3()
            .w_full()
            .min_w(px(0.))
            .rounded(px(10.))
            .border_1()
            .border_color(rgb(if focused { accent() } else { edge() }));
        block = block.child(
            text(format!("#{} · {}", idx + 1, scalar_text(&row["pattern"])))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(rgb(if focused { accent() } else { ink() })),
        );
        let initial = scalar_text(&row["pattern"]);
        let c2 = ctx.clone();
        let d2 = draft.clone();
        let pat = text_field(initial, loc("policy_pattern"), false, move |text| {
            let mut d = d2.clone();
            if let Some(target) = d["dns"]["policy"].get_mut(idx) {
                target["pattern"] = Value::String(text);
                c2.edit(d);
            }
        });
        block = block.child(labeled("policy_pattern", "field_hint", pat));
        let initial = join_lines(&row["servers"]);
        let c2 = ctx.clone();
        let d2 = draft.clone();
        let srv = text_field(initial, loc("list_hint"), true, move |text| {
            let mut d = d2.clone();
            if let Some(target) = d["dns"]["policy"].get_mut(idx) {
                target["servers"] = json!(parse_lines(&text));
                c2.edit(d);
            }
        });
        block = block.child(labeled("policy_servers", "list_hint", srv));
        let mut row_buttons = view().flex_row().flex_wrap().gap_2();
        {
            let c2 = ctx.clone();
            let d2 = draft.clone();
            let rows_len = rows.len();
            row_buttons = row_buttons.child(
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
                .into_element(),
            );
        }
        {
            let c2 = ctx.clone();
            let d2 = draft.clone();
            let rows_len = rows.len();
            row_buttons = row_buttons.child(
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
                .into_element(),
            );
        }
        {
            let c2 = ctx.clone();
            let d2 = draft.clone();
            let rows_len = rows.len();
            row_buttons = row_buttons.child(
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
                .into_element(),
            );
        }
        block = block.child(row_buttons);
        let row_ref = element_ref();
        block = block.element_ref(&row_ref);
        c = c.child(block);
        if focused {
            POLICY_FOCUS_REF.with(|slot| slot.set(Some(row_ref)));
            // Ordering is never changed by a diagnostic jump: the row stays in
            // its semantic position and the enclosing scroll view is asked to
            // centre the committed target after this rebuild.
            nsh_core::element::after_render(move || {
                POLICY_FOCUS_REF.with(|slot| {
                    if let Some(target) = slot.get() {
                        target.reveal(RevealOptions::default().vertical(ScrollAlignment::Center));
                    }
                });
            });
        }
    }
    c.into_element()
}
fn tun_section(ctx: &Ctx, snap: &Value, draft: &Value) -> AnyElement {
    let mut c = card_view();
    c = c.child(heading("tun_title", "tun_hint"));
    let mut stack_row = view().flex_row().flex_wrap().items_center().gap_2();
    let current_stack = draft["tun"]["stack"].as_str().unwrap_or("");
    for stack in ["system", "gvisor", "mixed"] {
        let c2 = ctx.clone();
        let d2 = draft.clone();
        let active = current_stack == stack;
        stack_row = stack_row.child(
            segment_button(stack, active, true, move || {
                let mut d = d2.clone();
                d["tun"]["stack"] = json!(stack);
                c2.edit(d);
            })
            .into_element(),
        );
    }
    c = c.child(labeled(
        "tun_stack",
        "tun_scalar_hint",
        stack_row.into_element(),
    ));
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
        c = c.child(labeled(label, "list_hint", field));
    }
    let initial = scalar_text(&draft["tun"]["mtu"]);
    let c2 = ctx.clone();
    let d2 = draft.clone();
    let mtu = text_field(initial, loc("tun_scalar_hint"), false, move |text| {
        let mut d = d2.clone();
        let next = match text.trim().parse::<u64>() {
            Ok(n) => json!(n),
            Err(_) => Value::String(text),
        };
        d["tun"]["mtu"] = next;
        c2.edit(d);
    });
    c = c.child(labeled("tun_mtu", "tun_scalar_hint", mtu));
    for (label, key) in [("tun_interface", "interface"), ("tun_device", "device")] {
        let initial = scalar_text(&draft["tun"][key]);
        let c2 = ctx.clone();
        let d2 = draft.clone();
        let field = text_field(initial, loc("tun_scalar_hint"), false, move |text| {
            let mut d = d2.clone();
            d["tun"][key] = Value::String(text);
            c2.edit(d);
        });
        c = c.child(labeled(label, "tun_scalar_hint", field));
    }
    c = c.child(text(loc("interfaces_title")).font_weight(FontWeight::MEDIUM));
    let mut ifaces = view().flex_row().flex_wrap().items_center().gap_2();
    ifaces = ifaces.child(chip(
        "auto",
        if draft["tun"]["interface"].as_str() == Some("auto") {
            accent()
        } else {
            muted()
        },
    ));
    let iface_list = snap["platform"]["known_interfaces"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    if iface_list.is_empty() {
        ifaces = ifaces.child(
            text(loc("interfaces_empty"))
                .text_color(rgb(muted()))
                .text_size(px(12.)),
        );
    }
    for iface in iface_list {
        let name = scalar_text(&iface);
        if name.is_empty() {
            continue;
        }
        let c2 = ctx.clone();
        let d2 = draft.clone();
        let n2 = name.clone();
        let active = draft["tun"]["interface"].as_str() == Some(name.as_str());
        ifaces = ifaces.child(
            segment_button(&name, active, true, move || {
                let mut d = d2.clone();
                d["tun"]["interface"] = Value::String(n2.clone());
                d["tun"]["auto_detect_interface"] = json!(false);
                c2.edit(d);
            })
            .into_element(),
        );
    }
    c = c.child(ifaces);
    for (label, key) in [
        ("tun_auto_route", "auto_route"),
        ("tun_auto_detect", "auto_detect_interface"),
        ("tun_strict_route", "strict_route"),
        ("tun_ipv6_route", "ipv6_route"),
    ] {
        let c2 = ctx.clone();
        let d2 = draft.clone();
        c = c.child(setting_switch(
            loc(label),
            draft["tun"][key].as_bool().unwrap_or(false),
            true,
            move || {
                let mut d = d2.clone();
                let next = !d["tun"][key].as_bool().unwrap_or(false);
                d["tun"][key] = json!(next);
                if key == "auto_detect_interface" && next {
                    d["tun"]["interface"] = json!("auto");
                }
                c2.edit(d);
            },
        ));
    }
    c.into_element()
}

fn caps_section(snap: &Value) -> AnyElement {
    let mut c = card_view();
    c = c.child(heading("caps_title", "sim_note"));
    let caps = &snap["platform"];
    let mut row = view().flex_row().flex_wrap().items_center().gap_2();
    row = row.child(chip(
        format!(
            "{}: {}",
            loc("caps_platform"),
            scalar_text(&caps["platform"])
        ),
        accent(),
    ));
    for (label, key) in [
        ("caps_tun", "tun"),
        ("caps_fake_ip", "fake_ip"),
        ("caps_ipv6", "ipv6"),
        ("caps_elevation", "requires_elevation"),
    ] {
        let yes = caps[key].as_bool().unwrap_or(false);
        row = row.child(chip(
            format!(
                "{}: {}",
                loc(label),
                if yes { loc("cap_yes") } else { loc("cap_no") }
            ),
            if yes { accent() } else { muted() },
        ));
    }
    c = c.child(row);
    c = c.child(
        text(loc("interfaces_hint"))
            .text_size(px(12.))
            .text_color(rgb(muted())),
    );
    c.into_element()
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
    let mut c = card_view();
    c = c.child(heading("sim_title", "sim_hint"));
    let mut row = view().flex_row().flex_wrap().items_center().gap_2();
    row = row.child(sim_button(
        ctx,
        loc("sim_permission").to_owned(),
        true,
        json!({ "kind": "permission_denied" }),
    ));
    row = row.child(sim_button(
        ctx,
        loc("sim_partial").to_owned(),
        true,
        json!({ "kind": "partial_failure", "after": 2, "rollback_failure": false }),
    ));
    row = row.child(sim_button(
        ctx,
        loc("sim_partial_rollback").to_owned(),
        true,
        json!({ "kind": "partial_failure", "after": 2, "rollback_failure": true }),
    ));
    row = row.child(sim_button(
        ctx,
        loc("sim_crash").to_owned(),
        true,
        json!({ "kind": "crash", "after": 1 }),
    ));
    row = row.child(sim_button(
        ctx,
        loc("sim_sleep").to_owned(),
        true,
        json!({ "kind": "sleep" }),
    ));
    row = row.child(sim_button(
        ctx,
        loc("sim_resume").to_owned(),
        true,
        json!({ "kind": "resume" }),
    ));
    row = row.child(sim_button(
        ctx,
        loc("sim_advance").to_owned(),
        true,
        json!({ "kind": "advance_time", "ms": 300000 }),
    ));
    row = row.child(sim_button(
        ctx,
        loc("sim_external").to_owned(),
        true,
        json!({ "kind": "external_change", "resource": "dns" }),
    ));
    row = row.child(sim_button(
        ctx,
        format!("{} (tun)", loc("sim_external")),
        true,
        json!({ "kind": "external_change", "resource": "tun" }),
    ));
    row = row.child(sim_button(
        ctx,
        format!("{} (route)", loc("sim_external")),
        true,
        json!({ "kind": "external_change", "resource": "route:exclude:0" }),
    ));
    row = row.child(sim_button(
        ctx,
        loc("sim_clear").to_owned(),
        true,
        json!({ "kind": "clear_faults" }),
    ));
    c = c.child(row);
    let ifaces = snap["platform"]["known_interfaces"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    for iface in ifaces {
        let name = scalar_text(&iface);
        if name.is_empty() {
            continue;
        }
        let mut irow = view().flex_row().flex_wrap().items_center().gap_2();
        irow = irow.child(chip(name.clone(), muted()));
        irow = irow.child(sim_button(
            ctx,
            format!("{}: {name}", loc("sim_remove")),
            true,
            json!({ "kind": "interface_removed", "interface": name }),
        ));
        irow = irow.child(sim_button(
            ctx,
            format!("{}: {name}", loc("sim_restore")),
            true,
            json!({ "kind": "interface_restored", "interface": name }),
        ));
        c = c.child(irow);
    }
    let sim = &snap["sim"];
    c = c.child(
        text(format!(
            "permission_denied={} · failure_after={} · rollback_failure={} · crash_after={} · clock_offset_ms={}",
            scalar_text(&sim["permission_denied"]),
            scalar_text(&sim["failure_after"]),
            scalar_text(&sim["rollback_failure"]),
            scalar_text(&sim["crash_after"]),
            scalar_text(&sim["clock_offset_ms"]),
        ))
        .text_size(px(12.))
        .text_color(rgb(muted())),
    );
    c.into_element()
}

fn migrate_section(ctx: &Ctx) -> AnyElement {
    let mut c = card_view();
    c = c.child(heading("migrate_title", "migrate_hint"));
    let value: Signal<String> = signal(String::new());
    let input = nsh_base::input()
        .value(move || value.get())
        .on_change(move |v: &str| value.set(v.to_owned()))
        .placeholder(loc("migrate_placeholder"))
        .multiline(true)
        .w_full()
        .min_w(px(0.))
        .min_h(px(90.))
        .rounded(px(8.))
        .border_1()
        .border_color(rgb(edge()))
        .bg(rgb(control()))
        .px_3();
    c = c.child(input);
    let c2 = ctx.clone();
    c = c.child(
        action(loc("migrate_button"), true, move || {
            let yaml = value.get();
            send(&c2, "migrate", json!({ "yaml": yaml }));
        })
        .into_element(),
    );
    c.into_element()
}

/// Entry point frozen by the workbench host. Reads the shared snapshot only; every
/// mutation is a `Message::Feature` command processed by the network backend.
pub(crate) fn panel() -> AnyElement {
    let snap = crate::features::network::snapshot();
    if !snap["initialized"].as_bool().unwrap_or(false) {
        return view()
            .test_id("network-panel")
            .flex_col()
            .gap_2()
            .w_full()
            .min_w(px(0.))
            .p_4()
            .child(
                text(loc("title"))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(22.)),
            )
            .child(text(loc("init_missing")).text_color(rgb(muted())))
            .child(text(loc("refresh_missing")).text_color(rgb(warn_color())))
            .into_element();
    }
    let ctx = Ctx::from_snapshot(&snap);
    let draft = snap["draft"].clone();
    let current = crate::session::status()
        .library
        .cards
        .iter()
        .find(|c| c.active)
        .map(|c| c.id);
    let load_ctx = Ctx::from_snapshot(&snap);
    let mut root = view()
        .test_id("network-panel")
        .flex_col()
        .gap_3()
        .w_full()
        .min_w(px(0.))
        .child(header_card(&snap))
        .child(crate::ui::components::action(
            crate::i18n::t().studio.load_current,
            current.is_some() && snap["is_dirty"] != true,
            move || send(&load_ctx, "load_native", json!({"id":current})),
        ))
        .child(source_card(&ctx, &snap))
        .child(status_card(&snap))
        .child(actions_card(&ctx, &snap))
        .child(diagnostics_card(&ctx, &snap))
        .child(diff_section(&snap))
        .child(dns_section(&ctx, &draft))
        .child(fallback_filter_section(&ctx, &draft))
        .child(policy_section(&ctx, &snap, &draft))
        .child(tun_section(&ctx, &snap, &draft))
        .child(provenance_card(&ctx, &snap))
        .child(caps_section(&snap));
    #[cfg(test)]
    {
        let sim_open = snap["view"]["sim_open"].as_bool().unwrap_or(false);
        root = root.child(fold_toggle(
            &ctx,
            "sim_open",
            sim_open,
            "sim_open",
            "sim_close",
        ));
        if sim_open {
            root = root.child(sim_section(&ctx, &snap));
        }
    }
    let migrate_open = snap["view"]["migrate_open"].as_bool().unwrap_or(false);
    root = root.child(fold_toggle(
        &ctx,
        "migrate_open",
        migrate_open,
        "migrate_open",
        "migrate_close",
    ));
    if migrate_open {
        root = root.child(migrate_section(&ctx));
    }
    root.into_element()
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
    fn ui_locale_tables_are_parseable_and_have_identical_keys() {
        let (en, zh) = strings();
        let en = en.as_object().expect("English locale object");
        let zh = zh.as_object().expect("Chinese locale object");
        assert!(en.keys().all(|k| zh.contains_key(k)));
        assert!(zh.keys().all(|k| en.contains_key(k)));
        assert_eq!(en["title"].as_str(), Some("DNS and TUN advanced settings"));
        assert!(
            en.values()
                .all(|v| v.as_str().is_some_and(|s| !s.is_empty()))
        );
        assert!(
            zh.values()
                .all(|v| v.as_str().is_some_and(|s| !s.is_empty()))
        );
    }
}
