//! Nodes workbench panel: snapshot-driven, localized, and intent-only.
use crate::ui::components::*;
use clashlite::session;
use nsh_core::prelude::*;
use serde_json::{Value, json};
#[cfg(test)]
use std::time::Duration;

mod extra_tabs;
mod groups_tab;
mod nodes_tab;
mod state;

use extra_tabs::*;
use groups_tab::*;
use nodes_tab::*;
use state::*;

fn labeled_input(label: String, sig: Signal<String>, secret: bool) -> AnyElement {
    let input: AnyElement = if secret {
        masked_field(sig, "").into_element()
    } else {
        field(sig, "").into_element()
    };
    view()
        .flex_col()
        .gap_1()
        .min_w(px(150.))
        .child(text(label).text_size(px(TEXT_CAPTION)).text_color(muted()))
        .child(input)
        .into_element()
}
fn badge_color(ok: bool) -> AdaptiveColor {
    if ok { mint() } else { danger_color() }
}

pub(in crate::ui) fn open(source: Option<(u64, String)>) {
    let u = ui();
    let snap = clashlite::features::nodes::snapshot();
    u.creating
        .set(source.is_some() || active_id(&snap).is_none());
    if active_profile(&snap).is_some_and(needs_node) {
        u.tab.set(4);
    }
    u.snap.set(snap);
    u.custom_name.set(String::new());
    u.source.set(source);
    clear_error(u);
}

fn creation(u: Ui, existing: bool) -> AnyElement {
    let labels = &clashlite::i18n::t().studio;
    let source = u.source.get();
    let id = source.as_ref().map(|(id, _)| *id);
    let (label, hint) = match source {
        Some((_, name)) => (
            labels.copy_custom,
            format!("{} · {}", name, labels.copy_hint),
        ),
        None => (labels.new_custom, labels.load_hint.to_string()),
    };
    let mut buttons = view().flex_row().flex_wrap().gap_2().child(primary_action(
        label,
        !session::status().library.busy,
        move || {
            let value = u.custom_name.get_untracked();
            let name = value.trim();
            if name.is_empty() || name.chars().count() > 64 || name.chars().any(char::is_control) {
                u.form_error.set(labels.invalid_custom_name.into());
                return;
            }
            if u.snap.get_untracked()["profiles"]
                .as_array()
                .is_some_and(|list| {
                    list.iter()
                        .any(|p| p["stage"] == "custom" && p["name"] == name)
                })
            {
                u.form_error.set(tr("err.duplicate_profile"));
                return;
            }
            clear_error(u);
            send("load_native", json!({"name":name,"id":id}));
        },
    ));
    if existing {
        buttons = buttons.child(action(&tr("group.cancel"), true, move || {
            clear_error(u);
            u.creating.set(false);
        }));
    }
    let mut form = view()
        .gap_3()
        .test_id("custom-create")
        .child(
            text(tr("ui.title"))
                .font_weight(crate::ui::components::weight_semibold())
                .text_size(px(TEXT_PAGE)),
        )
        .child(text(hint).text_color(muted()))
        .child(labeled_input(
            labels.custom_name.into(),
            u.custom_name,
            false,
        ));
    let error = u.form_error.get();
    if !error.is_empty() {
        form = form.child(text(error).text_color(danger_color()));
    }
    form.child(buttons).into_element()
}

fn header(u: Ui, snap: &Value) -> AnyElement {
    let mut box_ = view().flex_col().gap_2().w_full();
    let mut row = view()
        .flex_row()
        .items_center()
        .flex_wrap()
        .gap_2()
        .w_full();
    row = row.child(
        view()
            .flex_col()
            .gap_1()
            .child(
                text(tr("ui.title"))
                    .font_weight(crate::ui::components::weight_semibold())
                    .text_size(px(TEXT_PAGE)),
            )
            .child(
                text(tr("ui.subtitle"))
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
            ),
    );
    row = row.child(view().flex_1());
    let uid = u;
    row = row.child(action(&tr("ui.refresh"), true, move || {
        uid.snap.set(clashlite::features::nodes::snapshot());
        uid.reply.set(None);
    }));
    if let Some(profile) = active_profile(snap) {
        let count = active_profile(snap)
            .and_then(|p| p["node_count"].as_u64())
            .unwrap_or(0);
        row = row.child(tag(
            format!(
                "{}: {}",
                vstr(profile, "name"),
                tr("ui.count").replace("{count}", &count.to_string())
            ),
            accent(),
        ));
    }
    box_ = box_.child(row);
    if let Some(publish) = snap.get("publish").filter(|p| p.is_object()) {
        let (message, ok) = if publish["stale"] == true {
            (tr("ui.publish_stale"), None)
        } else if publish["ok"] == true {
            (
                tr("ui.publish_ok").replace(
                    "{time}",
                    &publish["at_ms"].as_u64().unwrap_or(0).to_string(),
                ),
                Some(true),
            )
        } else {
            (
                tr("ui.publish_failed")
                    .replace("{error}", publish["error"].as_str().unwrap_or_default()),
                Some(false),
            )
        };
        box_ = box_.child(
            text(format!("{}: {message}", tr("ui.publish_status")))
                .text_color(ok.map(badge_color).unwrap_or_else(muted)),
        );
    }
    let status = session::status();

    let labels = &clashlite::i18n::t().studio;
    let mut profiles = view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(action(labels.new_custom, true, move || {
            u.source.set(None);
            u.custom_name.set(String::new());
            clear_error(u);
            u.creating.set(true);
        }))
        .child(primary_action(
            labels.publish,
            active_profile(snap).is_some_and(|p| !needs_node(p))
                && u.preview.get().is_none()
                && !status.library.busy,
            move || send("activate", json!({})),
        ));

    box_ = box_.child(text(labels.draft_hint).text_color(muted()));
    if let Some(list) = snap["profiles"].as_array() {
        let mut seen = std::collections::HashMap::new();
        for p in list {
            let id = p["profile_id"].as_str().unwrap_or_default().to_owned();
            let mut name = p["name"].as_str().unwrap_or(&id).to_owned();
            let count = seen.entry(name.clone()).or_insert(0usize);
            *count += 1;
            if *count > 1 {
                name = format!("{name} ({count})");
            }
            let is_active = p["active"].as_bool().unwrap_or(false);
            let pick = id.clone();
            profiles = profiles.child(segment_button(&name, is_active, true, move || {
                send("profile_select", json!({"profile_id": pick}));
            }));
        }
    }
    box_ = box_.child(profiles);
    box_.into_element()
}

fn feedback(u: Ui) -> AnyElement {
    let mut box_ = view().flex_col().gap_2().w_full();
    let msg = u.form_error.get();
    if !msg.is_empty() {
        let dismiss = u;
        box_ = box_.child(
            view()
                .flex_row()
                .items_center()
                .gap_2()
                .p_2()
                .rounded(px(CONTROL_RADIUS))
                .bg(control())
                .border_1()
                .border_color(danger_color())
                .child(text(msg).text_color(danger_color()).flex_1())
                .child(compact(&tr("group.cancel"), true, move || {
                    dismiss.form_error.set(String::new());
                }))
                .into_element(),
        );
    }
    let snap = u.snap.get();
    if let Some(undo) = snap["undo_delete"].as_object() {
        let label = undo.get("label").and_then(Value::as_str).unwrap_or("");
        box_ = box_.child(
            view()
                .flex_row()
                .items_center()
                .flex_wrap()
                .gap_2()
                .p_2()
                .rounded(px(CONTROL_RADIUS))
                .bg(surface_alt())
                .border_1()
                .border_color(edge())
                .child(
                    text(tr("ui.undo_delete_banner").replace("{name}", label))
                        .text_size(px(TEXT_SMALL))
                        .flex_1(),
                )
                .child(compact(&tr("ui.undo_delete"), true, move || {
                    send("undo_delete", json!({}));
                }))
                .into_element(),
        );
    }
    if let Some(r) = u.reply.get().filter(|r| !r.ok || !r.diagnostics.is_empty()) {
        let color = badge_color(r.ok);
        let action_label = tr(&format!("action.{}", r.action));
        let mut card_view = view()
            .flex_col()
            .gap_1()
            .p_2()
            .rounded(px(CONTROL_RADIUS))
            .bg(surface_alt())
            .border_1()
            .border_color(edge())
            .child(
                view()
                    .flex_row()
                    .items_center()
                    .flex_wrap()
                    .gap_2()
                    .child(status_badge(
                        if r.ok {
                            tr("ui.reply_ok")
                        } else {
                            tr("ui.reply_error")
                        },
                        color,
                        true,
                    ))
                    .child(text(action_label).font_weight(crate::ui::components::weight_semibold()))
                    .child(
                        text(r.request_id)
                            .text_color(muted())
                            .text_size(px(TEXT_CAPTION)),
                    ),
            );
        for d in &r.diagnostics {
            let sev_color = match d.severity.as_str() {
                "info" => mint(),
                "warning" => warn_color(),
                _ => {
                    if r.ok {
                        muted()
                    } else {
                        danger_color()
                    }
                }
            };
            card_view = card_view.child(
                text(format!(
                    "{} · {} · {}: {}",
                    d.severity, d.code, d.path, d.message
                ))
                .text_size(px(TEXT_SMALL))
                .text_color(if d.severity == "info" && r.ok {
                    muted()
                } else {
                    sev_color
                }),
            );
        }
        box_ = box_.child(card_view);
    }
    if let Some(p) = u.preview.get() {
        let intent_label = tr(&format!("action.{}", p.intent));
        let mut pv = view()
            .flex_col()
            .gap_2()
            .p_3()
            .rounded(px(SUBCARD_RADIUS))
            .bg(surface())
            .border_1()
            .border_color(warn_color())
            .child(
                text(format!("{} · {}", tr("ui.preview_banner"), intent_label))
                    .font_weight(crate::ui::components::weight_semibold()),
            )
            .child(
                text(tr("ui.preview_summary"))
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
            )
            .child(text(p.summary.clone()).text_size(px(TEXT_SMALL)));
        let pid_confirm = p.preview_id.clone();
        let digest_confirm = p.digest.clone();
        let confirm = primary_action(&tr("action.confirm"), true, move || {
            let mut payload = json!({"preview_id": pid_confirm, "digest": digest_confirm});
            if let Some(id) = active_id(&clashlite::features::nodes::snapshot()) {
                payload["profile_id"] = Value::String(id);
            }
            send("confirm", payload);
        });
        let pid_cancel = p.preview_id.clone();
        let cancel = action(&tr("group.cancel"), true, move || {
            send("cancel_preview", json!({"preview_id": pid_cancel}));
        });
        pv = pv.child(view().flex_row().gap_2().child(confirm).child(cancel));
        box_ = box_.child(pv);
    }
    box_.into_element()
}

fn tabs(u: Ui) -> AnyElement {
    let labels = [
        "ui.tab_nodes",
        "ui.tab_groups",
        "ui.tab_delay",
        "ui.tab_bulk",
        "ui.tab_local",
        "ui.tab_history",
    ];
    let mut bar = Vec::new();
    for (i, key) in labels.iter().enumerate() {
        bar.push(SegmentSpec::new(
            tr(key),
            u.tab.get() == i,
            true,
            move || {
                u.tab.set(i);
            },
        ));
    }
    sliding_segmented("nodes-feature-tabs", bar).into_element()
}

fn render(u: Ui) -> AnyElement {
    let snap = u.snap.get();
    if u.creating.get() || (!snap.is_null() && active_profile(&snap).is_none()) {
        return creation(u, active_profile(&snap).is_some());
    }
    let tab = u.tab.get();
    let mut box_ = view().flex_col().gap_3().w_full();
    box_ = box_.child(header(u, &snap));
    box_ = box_.child(feedback(u));
    if u.preview.get().is_some_and(|p| p.intent == "local_add") {
        return box_.into_element();
    }
    if active_profile(&snap).is_some() {
        box_ = box_.child(node_editor(u, &snap)).child(tabs(u));
    }
    let body = if snap.is_null() {
        view()
            .child(text(tr("ui.not_initialized")).text_color(warn_color()))
            .into_element()
    } else if let Some(p) = active_profile(&snap) {
        match tab {
            0 => nodes_tab(u, &snap, p),
            1 => groups_tab(u, &snap, p),
            2 => delay_tab(u, &snap, p),
            3 => bulk_tab(u, &snap, p),
            4 => local_tab(u, &snap, p),
            _ => history_tab(u, &snap, p),
        }
    } else {
        creation(u, false)
    };
    box_ = box_.child(body);
    box_.into_element()
}

/// Nodes workbench entry. All interaction is sent through Message::Feature and
/// renders only the sanitized snapshot plus the cached reply metadata.
pub(crate) fn panel() -> AnyElement {
    let u = ui();
    view()
        .flex_col()
        .w_full()
        .items_stretch()
        .child(dynamic(move || render(u)))
        .into_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[component]
    fn EmptyDraftProbe() -> impl IntoElement {
        let mut state = UI_STATE.with(|s| s.ui);
        state.snap = signal(json!({
            "active_profile":"one",
            "profiles":[{"profile_id":"one","name":"demo","stage":"custom","node_count":0,"providers":{}}],
            "node_kinds":clashlite::features::nodes::localnode::kinds()
        }));
        dynamic(move || render(state))
    }

    #[test]
    fn empty_draft_opens_protocol_fields_without_json() {
        let _session = crate::ui::tests::preview_session();
        let config = nsh_engine::EngineConfig {
            viewport: nsh_core::Size::new(px(980.), px(1100.)),
            ui_sets: vec![crate::ui::widget_registry()],
            ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<EmptyDraftProbe>())
        };
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.wait_for(&tr("local.add_title")).unwrap();
        assert!(!app.shows(&tr("ui.delete_replacement")));
        app.press(&tr("local.add_title")).unwrap();
        app.wait_for("aes-128-gcm").unwrap();
        app.wait_for(&tr("local.secret")).unwrap();
        app.press(&tr("local.kind_vless")).unwrap();
        app.wait_for(&tr("local.uuid")).unwrap();
        assert!(!app.shows("aes-128-gcm"));
        assert!(!app.shows(&tr("local.extra_hint")));
    }

    #[component]
    fn ReentryProbe() -> impl IntoElement {
        let show_nodes = signal(true);
        view()
            .flex_col()
            .w_full()
            .child(action("leave-nodes", true, move || show_nodes.set(false)))
            .child(action("enter-nodes", true, move || show_nodes.set(true)))
            .child(dynamic(move || {
                if show_nodes.get() {
                    // Polling fixtures in other tests may hold thousands of nodes.
                    // Give this preview its own empty snapshot on every mount.
                    let mut state = ui();
                    state.snap = signal(json!({"profiles":[]}));
                    render(state)
                } else {
                    view()
                        .w_full()
                        .child(text("other-module-visible"))
                        .into_element()
                }
            }))
    }

    #[test]
    fn panel_survives_leave_rerender_and_reentry_headless() {
        let _session = crate::ui::tests::preview_session();
        let config = nsh_engine::EngineConfig {
            viewport: nsh_core::Size::new(px(980.), px(720.)),
            ui_sets: vec![crate::ui::widget_registry()],
            ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<ReentryProbe>())
        };
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.wait_for(&tr("ui.title")).unwrap();
        app.wait_for("id:custom-create").unwrap();
        app.press("leave-nodes").unwrap();
        app.wait_for("other-module-visible").unwrap();
        app.wait_for_gone(&tr("ui.title"), Duration::from_secs(2))
            .unwrap();
        // Keep the panel unmounted across the polling interval, then remount it.
        std::thread::sleep(Duration::from_millis(450));
        app.press("enter-nodes").unwrap();
        app.wait_for(&tr("ui.title")).unwrap();
        app.wait_for("id:custom-create").unwrap();
        app.press(clashlite::i18n::t().studio.new_custom).unwrap();
        app.wait_for(clashlite::i18n::t().studio.invalid_custom_name)
            .unwrap();
        app.press("leave-nodes").unwrap();
        app.wait_for("other-module-visible").unwrap();
    }
}
