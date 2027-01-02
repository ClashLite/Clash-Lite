//! Advanced feature editors (CPUI counterpart of `src/ui/features/`):
//! Enhance, Network (advanced DNS/TUN) and Migration.
//! Every subsystem is snapshot-driven and writes through the same
//! `Message::Feature(FeatureCommand)` intents the NSH frontend sends;
//! destructive migration operations use the backend preview
//! transactions exactly like NSH. Page-local drafts live in thread-local
//! state in this module (the shell owns no per-page slot).

use crate::ui_cpui::CpuiApp;
use crate::ui_cpui::components as c;
use crate::ui_cpui::theme::Palette;
use crate::ui_shared::tokens;
use clashlite::i18n::{feature_format, feature_locales, feature_tr};
use cpui::{FileDialog, Sizing, Style, Ui};
use serde_json::{Value, json};
use std::cell::RefCell;

thread_local! {
    static STATE: RefCell<FeatState> = RefCell::new(FeatState::default());
}

#[derive(Default)]
struct FeatState {
    tab: usize,
    enhance: EnhanceState,
    network: NetworkState,
    #[cfg(test)]
    network_fixture: Option<Value>,
    migration: MigrationState,
}

fn with_state<R>(f: impl FnOnce(&mut FeatState) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

fn loc(table: clashlite::i18n::FeatureTable, key: &str) -> &'static str {
    feature_tr(table, key).unwrap_or("")
}
fn enh(key: &str) -> &'static str {
    loc(feature_locales::ENHANCE, key)
}
fn net(key: &str) -> &'static str {
    loc(feature_locales::NETWORK, key)
}
fn mig(key: &str) -> &'static str {
    loc(feature_locales::MIGRATION, key)
}
fn fmt(table: clashlite::i18n::FeatureTable, key: &str, args: &[(&str, &str)]) -> String {
    feature_format(loc(table, key), args)
}

fn send_feature(
    module: &str,
    action: &str,
    profile_id: Option<String>,
    revision: u64,
    payload: Value,
) -> String {
    crate::ui_shared::features::send_command(module, "cpui", action, profile_id, revision, payload)
}

// --- JSON snapshot helpers ---------------------------------------------------

fn get_str(v: &Value, key: &str) -> String {
    crate::ui_shared::features::SnapshotView(v).string(key)
}
fn get_bool(v: &Value, key: &str) -> bool {
    crate::ui_shared::features::SnapshotView(v).bool(key)
}
fn get_u64(v: &Value, key: &str) -> u64 {
    crate::ui_shared::features::SnapshotView(v).u64(key)
}
fn get_arr<'a>(v: &'a Value, key: &str) -> &'a [Value] {
    crate::ui_shared::features::SnapshotView(v).array(key)
}
fn rev_of(v: &Value) -> u64 {
    crate::ui_shared::features::SnapshotView(v).revision()
}
fn parse_lines(text: &str) -> Vec<String> {
    crate::ui_shared::features::parse_lines(text)
}
fn lines_value(text: &str) -> Value {
    json!(parse_lines(text))
}

fn active_card(app: &CpuiApp) -> Option<(u64, String)> {
    app.status
        .library
        .cards
        .iter()
        .find(|c| c.active)
        .map(|c| (c.id, c.name.clone()))
}

/// Dialog kinds for the three feature editors, opened from their inline
/// entry rows (订阅扩展 / 高级 DNS 与 TUN / 备份与迁移).
pub const DIALOG_KINDS: [&str; 3] = ["feature-enhance", "feature-network", "feature-migration"];

/// Opens the feature-editor overlay on `tab` (0 enhance, 1 network,
/// 2 migration) from wherever the entry row lives.
pub fn open(app: &mut CpuiApp, tab: usize) {
    with_state(|s| {
        s.tab = tab.min(2);
        s.network.iface_open = false;
        s.network.iface_query.clear();
    });
    app.drafts.open_dialog(DIALOG_KINDS[tab.min(2)]);
}

pub fn dialog_open(app: &CpuiApp) -> bool {
    DIALOG_KINDS.iter().any(|k| app.drafts.dialog_open(k))
}

/// Whether the network dialog's interface picker menu is currently open
/// (the shell lets it consume the first Esc).
pub(crate) fn interface_picker_open() -> bool {
    with_state(|s| s.tab == 1 && s.network.iface_open)
}

/// Shell-level overlay: each feature editor opens as its own centered
/// modal matching NSH `features/mod.rs` (no nested top-level tab bar).
pub fn render_dialog(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    let strings = clashlite::i18n::t();
    let tab = with_state(|s| s.tab);
    // The advanced DNS/TUN editor owns its fixed header, tabs and footer.
    if tab == 1 {
        network::render(ui, app, pal);
        return;
    }
    let mut close_clicked = false;
    let title = match tab {
        0 => strings.studio.enhance_global,
        _ => strings.studio.migration,
    };
    c::overlay_panel_with_header(
        ui,
        pal,
        860.0,
        |ui| {
            ui.column().w(Sizing::FILL).gap(12.0).children(|ui| {
                ui.row()
                    .w(Sizing::FILL)
                    .gap(12.0)
                    .items_center()
                    .justify_between()
                    .children(|ui| {
                        c::card_title(ui, pal, title);
                        if c::close_button(ui, pal, strings.common.close) {
                            close_clicked = true;
                        }
                    });
                c::divider(ui, pal);
            });
        },
        |ui| match tab {
            0 => enhance::render(ui, app, pal),
            _ => migration::render(ui, app, pal),
        },
    );
    if close_clicked {
        app.drafts.close_dialog();
    }
}

/// Editor (modal) title: NSH `section_header` typography via
/// [`c::card_title`] (TEXT_TITLE SemiBold), never the framework heading.
fn heading(ui: &mut Ui<'_>, pal: &Palette, text: &str) {
    c::card_title(ui, pal, text);
}
fn hint(ui: &mut Ui<'_>, pal: &Palette, text: &str) {
    c::muted_caption(ui, pal, text);
}
fn field_label(ui: &mut Ui<'_>, pal: &Palette, text: &str) {
    c::row_label(ui, pal, text);
}

// ============================ ENHANCE =======================================

const ENH_YAML_TEMPLATE: &str =
    "# Clash YAML override (Merge)\nprepend-rules:\n  - DOMAIN-SUFFIX,example.com,DIRECT\n";
const ENH_JS_TEMPLATE: &str = "function main(config, profileName) {\n  return config;\n}\n";

#[derive(Default)]
struct EnhanceState {
    view: EnhanceView,
    edit_id: String,
    edit_is_script: bool,
    scope_idx: usize, // 0 global, 1 profile
    selected_source: String,
    name: String,
    code_text: String,
    error: String,
    status_msg: String,
    status_is_err: bool,
    confirm_delete: Option<String>,
    pending_apply: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum EnhanceView {
    #[default]
    List,
    Editor,
}

mod enhance {
    use super::*;

    fn normal_sources(app: &CpuiApp) -> Vec<(String, String)> {
        app.status
            .library
            .cards
            .iter()
            .filter(|card| {
                !card
                    .draft
                    .as_ref()
                    .is_some_and(|(k, _)| k.starts_with("enhanced:"))
            })
            .map(|card| (card.id.to_string(), card.name.clone()))
            .collect()
    }

    fn target_profile(source_id: &str) -> Option<String> {
        if source_id.is_empty() {
            None
        } else if source_id.starts_with("native-") {
            Some(source_id.to_owned())
        } else {
            Some(format!("native-{source_id}"))
        }
    }

    pub(super) fn build_definition(is_script: bool, code: &str) -> Result<Value, String> {
        if is_script {
            if code.trim().is_empty() {
                return Err(enh("enhance.script.source_missing").to_owned());
            }
            Ok(json!({"format": 1, "source": code}))
        } else {
            match serde_yaml::from_str::<Value>(code) {
                Ok(v) if v.is_object() => Ok(v),
                Ok(_) => Err(enh("enhance.ui.definition_invalid").to_owned()),
                Err(err) => Err(err.to_string()),
            }
        }
    }

    fn open_new(is_script: bool, has_source: bool) {
        with_state(|s| {
            let e = &mut s.enhance;
            e.view = EnhanceView::Editor;
            e.edit_id.clear();
            e.edit_is_script = is_script;
            e.scope_idx = usize::from(has_source && !e.selected_source.is_empty());
            e.name.clear();
            e.code_text = if is_script {
                ENH_JS_TEMPLATE.to_owned()
            } else {
                ENH_YAML_TEMPLATE.to_owned()
            };
            e.error.clear();
        });
    }

    fn open_edit(item: &Value) {
        let is_script = get_str(item, "kind") == "script";
        let body = if is_script {
            item["definition"]["source"]
                .as_str()
                .unwrap_or(ENH_JS_TEMPLATE)
                .to_owned()
        } else {
            serde_yaml::to_string(&item["definition"])
                .unwrap_or_else(|_| ENH_YAML_TEMPLATE.to_owned())
        };
        with_state(|s| {
            let e = &mut s.enhance;
            e.view = EnhanceView::Editor;
            e.edit_id = get_str(item, "id");
            e.edit_is_script = is_script;
            e.scope_idx = usize::from(get_str(item, "scope") == "profile");
            e.name = get_str(item, "name");
            e.code_text = body;
            e.error.clear();
        });
    }

    pub(super) fn render(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
        let snap = clashlite::features::enhance::snapshot();
        let sources = normal_sources(app);
        with_state(|s| {
            if s.enhance.selected_source.is_empty()
                || !sources
                    .iter()
                    .any(|(id, _)| *id == s.enhance.selected_source)
            {
                s.enhance.selected_source = active_card(app)
                    .map(|(id, _)| id.to_string())
                    .filter(|id| sources.iter().any(|(sid, _)| sid == id))
                    .or_else(|| sources.first().map(|(id, _)| id.clone()))
                    .unwrap_or_default();
            }
            if s.enhance.pending_apply {
                match snap["preview"]["status"].as_str().unwrap_or("") {
                    "ready" => {
                        s.enhance.pending_apply = false;
                        let target = target_profile(&s.enhance.selected_source);
                        let rev = rev_of(&snap);
                        send_feature("enhance", "confirm", target.clone(), rev, json!({}));
                        send_feature("enhance", "activate", target, rev, json!({}));
                        s.enhance.status_is_err = false;
                        s.enhance.status_msg = enh("enhance.ui.last_ok").to_owned();
                    }
                    "failed" | "cancelled" => {
                        s.enhance.pending_apply = false;
                        s.enhance.status_is_err = true;
                        s.enhance.status_msg = enh("enhance.preview.failed").to_owned();
                    }
                    _ => {}
                }
            }
        });

        let view = with_state(|s| s.enhance.view);
        match view {
            EnhanceView::List => render_list(ui, pal, &snap, &sources),
            EnhanceView::Editor => render_editor(ui, pal, &snap, &sources),
        }
    }

    fn render_list(ui: &mut Ui<'_>, pal: &Palette, snap: &Value, sources: &[(String, String)]) {
        let items = get_arr(snap, "items");
        let rev = rev_of(snap);
        let (selected_src, confirm_del, status_msg, status_is_err, pending_apply) =
            with_state(|s| {
                (
                    s.enhance.selected_source.clone(),
                    s.enhance.confirm_delete.clone(),
                    s.enhance.status_msg.clone(),
                    s.enhance.status_is_err,
                    s.enhance.pending_apply,
                )
            });

        ui.column().w(Sizing::FILL).gap(12.0).children(|ui| {
            ui.row()
                .w(Sizing::FILL)
                .gap(8.0)
                .items_center()
                .justify_between()
                .children(|ui| {
                    if !sources.is_empty() {
                        let opts: Vec<(usize, String)> = sources
                            .iter()
                            .enumerate()
                            .map(|(i, (_, n))| (i, n.clone()))
                            .collect();
                        let mut cur = sources
                            .iter()
                            .position(|(id, _)| *id == selected_src)
                            .unwrap_or(0);
                        ui.row().gap(8.0).items_center().children(|ui| {
                            hint(ui, pal, enh("enhance.ui.choose"));
                            if c::dropdown(ui, pal, "enh-source", &mut cur, &opts)
                                && let Some((id, _)) = sources.get(cur)
                            {
                                with_state(|s| s.enhance.selected_source = id.clone());
                            }
                        });
                    }
                    if !items.is_empty() {
                        ui.row().gap(8.0).items_center().children(|ui| {
                            if c::action(ui, enh("enhance.ui.new_merge"), true) {
                                open_new(false, !sources.is_empty());
                            }
                            if c::action(ui, enh("enhance.ui.new_script"), true) {
                                open_new(true, !sources.is_empty());
                            }
                        });
                    }
                });

            if items.is_empty() {
                c::card(ui, pal, |ui| {
                    ui.column().w(Sizing::FILL).gap(10.0).children(|ui| {
                        hint(
                            ui,
                            pal,
                            "YAML Merge (prepend-rules / dns / tun) · JS Script (function main(config))",
                        );
                        ui.row().w(Sizing::FILL).gap(10.0).children(|ui| {
                            if c::primary_action(ui, enh("enhance.ui.new_merge"), true) {
                                open_new(false, !sources.is_empty());
                            }
                            if c::action(ui, enh("enhance.ui.new_script"), true) {
                                open_new(true, !sources.is_empty());
                            }
                        });
                    });
                });
            } else {
                for (idx, item) in items.iter().enumerate() {
                    let id = get_str(item, "id");
                    let name = get_str(item, "name");
                    let is_script = get_str(item, "kind") == "script";
                    let mut enabled = get_bool(item, "enabled");
                    let trusted = get_bool(item, "trusted");
                    let digest = get_str(item, "digest");
                    let scope = if get_str(item, "scope") == "profile" {
                        enh("enhance.ui.scope.profile")
                    } else {
                        enh("enhance.ui.scope.global")
                    };
                    let tag = if is_script { "JS" } else { "YAML" };

                    c::card(ui, pal, |ui| {
                        ui.row()
                            .w(Sizing::FILL)
                            .gap(10.0)
                            .items_center()
                            .justify_between()
                            .children(|ui| {
                                ui.column().w(Sizing::Grow(1.0)).gap(2.0).children(|ui| {
                                    ui.row().gap(6.0).items_center().children(|ui| {
                                        c::status_badge(
                                            ui,
                                            pal,
                                            tag,
                                            if is_script { pal.warn } else { pal.accent },
                                            false,
                                        );
                                        ui.text(name.clone()).text_color(pal.ink);
                                    });
                                    hint(ui, pal, scope);
                                });
                                ui.row().gap(6.0).items_center().children(|ui| {
                                    if confirm_del.as_deref() == Some(id.as_str()) {
                                        if c::danger_action(ui, enh("enhance.ui.delete"), true) {
                                            with_state(|s| s.enhance.confirm_delete = None);
                                            send_feature("enhance", "delete", None, rev, json!({"id": id}));
                                        }
                                        if c::action(ui, clashlite::i18n::t().common.cancel, true) {
                                            with_state(|s| s.enhance.confirm_delete = None);
                                        }
                                    } else {
                                        let was_enabled = enabled;
                                        if c::toggle(ui, pal, &format!("enh-on-{id}"), &mut enabled, true) {
                                            if !was_enabled && !trusted && !digest.is_empty() {
                                                send_feature(
                                                    "enhance",
                                                    "trust",
                                                    None,
                                                    rev,
                                                    json!({"id": id, "digest": digest, "trusted": true}),
                                                );
                                            }
                                            send_feature(
                                                "enhance",
                                                "set_enabled",
                                                None,
                                                rev,
                                                json!({"id": id, "enabled": enabled}),
                                            );
                                        }
                                        if idx > 0 && c::action(ui, "↑", true) {
                                            send_feature("enhance", "move", None, rev, json!({"id": id, "direction": "up"}));
                                        }
                                        if idx + 1 < items.len() && c::action(ui, "↓", true) {
                                            send_feature("enhance", "move", None, rev, json!({"id": id, "direction": "down"}));
                                        }
                                        if c::action(ui, enh("enhance.ui.edit"), true) {
                                            open_edit(item);
                                        }
                                        if c::action(ui, enh("enhance.ui.delete"), true) {
                                            with_state(|s| s.enhance.confirm_delete = Some(id.clone()));
                                        }
                                    }
                                });
                            });
                    });
                }
            }

            c::divider(ui, pal);
            ui.row()
                .w(Sizing::FILL)
                .gap(10.0)
                .items_center()
                .justify_between()
                .children(|ui| {
                    let msg = if status_msg.is_empty() {
                        enh("enhance.v4.preview_footer_note")
                    } else {
                        status_msg.as_str()
                    };
                    ui.text(msg.to_owned())
                        .text_size(tokens::TEXT_CAPTION)
                        .text_color(if status_is_err { pal.danger } else { pal.muted });
                    if !items.is_empty() && !selected_src.is_empty() {
                        let lbl = if pending_apply {
                            enh("enhance.ui.status.running")
                        } else {
                            enh("enhance.v4.publish_switch")
                        };
                        if c::primary_action(ui, lbl, !pending_apply) {
                            let target = target_profile(&selected_src);
                            with_state(|s| {
                                s.enhance.pending_apply = true;
                                s.enhance.status_msg.clear();
                                s.enhance.status_is_err = false;
                            });
                            send_feature("enhance", "preview_native", target, rev, json!({}));
                        }
                    }
                });
        });
    }

    fn render_editor(ui: &mut Ui<'_>, pal: &Palette, snap: &Value, sources: &[(String, String)]) {
        let rev = rev_of(snap);
        let (edit_id, is_script, mut scope_idx, mut name, mut code, err, selected_src) =
            with_state(|s| {
                let e = &s.enhance;
                (
                    e.edit_id.clone(),
                    e.edit_is_script,
                    e.scope_idx,
                    e.name.clone(),
                    e.code_text.clone(),
                    e.error.clone(),
                    e.selected_source.clone(),
                )
            });

        ui.column().w(Sizing::FILL).gap(12.0).children(|ui| {
            ui.row()
                .w(Sizing::FILL)
                .gap(8.0)
                .items_center()
                .justify_between()
                .children(|ui| {
                    ui.row().gap(8.0).items_center().children(|ui| {
                        if c::action(ui, clashlite::i18n::t().studio.back, true) {
                            with_state(|s| s.enhance.view = EnhanceView::List);
                        }
                        heading(
                            ui,
                            pal,
                            if !edit_id.is_empty() {
                                enh("enhance.ui.editor")
                            } else if is_script {
                                enh("enhance.ui.new_script")
                            } else {
                                enh("enhance.ui.new_merge")
                            },
                        );
                    });
                    ui.row().gap(8.0).items_center().children(|ui| {
                        if is_script && c::action(ui, enh("enhance.v4.script_dry_run"), true) {
                            let target = target_profile(&selected_src);
                            send_feature(
                                "enhance",
                                "dry_run_script",
                                target,
                                rev,
                                json!({"source": code}),
                            );
                        }
                        if c::primary_action(ui, enh("enhance.ui.save"), true) {
                            if name.trim().is_empty() {
                                with_state(|s| {
                                    s.enhance.error = enh("enhance.ui.need_name").to_owned()
                                });
                            } else {
                                match build_definition(is_script, &code) {
                                    Ok(def) => {
                                        let is_global = scope_idx == 0;
                                        let profile_id = if is_global {
                                            None
                                        } else {
                                            target_profile(&selected_src)
                                        };
                                        let mut payload = json!({
                                            "name": name.trim(),
                                            "kind": if is_script { "script" } else { "merge" },
                                            "scope": if is_global { "global" } else { "profile" },
                                            "definition": def,
                                            "format_version": 1,
                                            "trust": true,
                                            "enabled": true,
                                        });
                                        if !edit_id.is_empty() {
                                            payload["id"] = Value::String(edit_id.clone());
                                        }
                                        if let Some(pid) = profile_id.as_deref() {
                                            payload["profile_id"] = Value::String(pid.to_owned());
                                        }
                                        send_feature("enhance", "save", profile_id, rev, payload);
                                        with_state(|s| {
                                            s.enhance.error.clear();
                                            s.enhance.status_is_err = false;
                                            s.enhance.status_msg =
                                                enh("enhance.ui.last_ok").to_owned();
                                            s.enhance.view = EnhanceView::List;
                                        });
                                    }
                                    Err(msg) => with_state(|s| s.enhance.error = msg),
                                }
                            }
                        }
                    });
                });

            ui.row()
                .w(Sizing::FILL)
                .gap(10.0)
                .items_center()
                .children(|ui| {
                    ui.column().w(Sizing::Grow(1.0)).gap(4.0).children(|ui| {
                        field_label(ui, pal, enh("enhance.ui.name"));
                        if c::field(
                            ui,
                            pal,
                            &mut name,
                            enh("enhance.ui.name_placeholder"),
                            !err.is_empty(),
                        ) {
                            with_state(|s| {
                                s.enhance.name = name.clone();
                                s.enhance.error.clear();
                            });
                        }
                    });
                    if !sources.is_empty() {
                        let scopes = [
                            enh("enhance.ui.scope.global"),
                            enh("enhance.ui.scope.profile"),
                        ];
                        if c::segmented_bar(ui, pal, "enh-scope", &mut scope_idx, &scopes) {
                            with_state(|s| s.enhance.scope_idx = scope_idx);
                        }
                    }
                });

            field_label(
                ui,
                pal,
                if is_script {
                    "main.js (JavaScript)"
                } else {
                    "override.yaml (YAML)"
                },
            );
            if c::multiline_field(ui, pal, &mut code, "", 14, true) {
                with_state(|s| {
                    s.enhance.code_text = code.clone();
                    s.enhance.error.clear();
                });
            }

            if !err.is_empty() {
                ui.text(err)
                    .text_size(tokens::TEXT_CAPTION)
                    .text_color(pal.danger);
            }
        });
    }
}

// ============================ NETWORK =======================================

#[derive(Clone)]
struct NetworkState {
    seeded: bool,
    source_idx: usize,
    nameserver: String,
    fallback: String,
    default_ns: String,
    proxy_ns: String,
    direct_ns: String,
    enhanced_idx: usize,
    fake_range: String,
    fake_filter: String,
    respect_rules: bool,
    ipv6: bool,
    fb_geoip: bool,
    fb_code: String,
    fb_ipcidr: String,
    fb_domain: String,
    stack_idx: usize,
    auto_route: bool,
    auto_detect: bool,
    strict_route: bool,
    mtu: String,
    interface_text: String,
    ipv6_route: bool,
    device: String,
    hijack: String,
    exclude: String,
    policy: Vec<(String, String)>,
    policy_search: String,
    policy_focus: Option<usize>,
    migrate_text: String,
    seed_key: String,
    seed_values: std::sync::Arc<Value>,
    focus_path: String,
    /// Advanced DNS/TUN dialog page: 0 DNS, 1 TUN.
    page: usize,
    /// Outbound-interface picker menu open + its search text.
    iface_open: bool,
    iface_query: String,
}

impl Default for NetworkState {
    fn default() -> Self {
        Self {
            seeded: false,
            seed_values: std::sync::Arc::default(),
            focus_path: String::new(),
            source_idx: 0,
            nameserver: "system".into(),
            fallback: String::new(),
            default_ns: String::new(),
            proxy_ns: String::new(),
            direct_ns: String::new(),
            enhanced_idx: 0,
            fake_range: "198.18.0.1/16".into(),
            fake_filter:
                "*.lan\n+.local\n+.home.arpa\n+.msftconnecttest.com\n+.msftncsi.com\ntime.*.com"
                    .into(),
            respect_rules: false,
            ipv6: true,
            fb_geoip: false,
            fb_code: "CN".into(),
            fb_ipcidr: String::new(),
            fb_domain: String::new(),
            stack_idx: 2,
            auto_route: true,
            auto_detect: true,
            strict_route: true,
            mtu: "1500".into(),
            interface_text: "auto".into(),
            ipv6_route: false,
            device: "ClashLite".into(),
            hijack: "any:53".into(),
            exclude: String::new(),
            policy: Vec::new(),
            policy_search: String::new(),
            policy_focus: None,
            migrate_text: String::new(),
            seed_key: String::new(),
            page: 1,
            iface_open: false,
            iface_query: String::new(),
        }
    }
}

fn recommended_settings() -> Value {
    json!({
        "dns":{"nameserver":["system"],"fallback":[],"policy":[],"enhanced_mode":"inherit",
        "fake_ip_range":"198.18.0.1/16","fake_ip_filter":["*.lan","+.local","+.home.arpa",
        "+.msftconnecttest.com","+.msftncsi.com","time.*.com"],"default_nameserver":[],
        "proxy_server_nameserver":[],"direct_nameserver":[],"respect_rules":false,
        "fallback_filter":{"geoip":false,"geoip_code":"CN","ipcidr":[],"domain":[]}},
        "tun":{"stack":"mixed","auto_route":true,"auto_detect_interface":true,"strict_route":true,
        "dns_hijack":["any:53"],"route_exclude_address":[],"mtu":1500,"interface":"auto",
        "ipv6_route":false,"device":"ClashLite"},
        "ipv6": null
    })
}

fn valid_server(s: &str) -> bool {
    if s == "system" {
        return true;
    }
    if s.len() > 256 || s.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    if let Some((scheme, rest)) = s.split_once("://") {
        return matches!(scheme, "udp" | "tcp" | "tls" | "https" | "quic")
            && url::Url::parse(s).is_ok_and(|u| u.host_str().is_some_and(|h| !h.is_empty()))
            && !rest.contains('@');
    }
    s.parse::<std::net::IpAddr>().is_ok() || s.parse::<std::net::SocketAddr>().is_ok()
}

fn valid_pattern(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 253
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '*' | '+' | ':'))
}

fn valid_cidr(s: &str) -> bool {
    let Some((ip, bits)) = s.split_once('/') else {
        return false;
    };
    let Ok(addr) = ip.parse::<std::net::IpAddr>() else {
        return false;
    };
    let Ok(b) = bits.parse::<u32>() else {
        return false;
    };
    match addr {
        std::net::IpAddr::V4(_) => b <= 32,
        std::net::IpAddr::V6(_) => b <= 128,
    }
}

fn valid_hijack(s: &str) -> bool {
    let body = s
        .strip_prefix("udp://")
        .or_else(|| s.strip_prefix("tcp://"))
        .unwrap_or(s);
    if let Some(port) = body.strip_prefix("any:") {
        return port.parse::<u16>().is_ok_and(|p| p != 0);
    }
    body.parse::<std::net::SocketAddr>()
        .is_ok_and(|a| a.port() != 0)
}

/// Local mirror of the backend network validation core rules
/// (`src/features/network/validate.rs`).
#[allow(dead_code)]
fn network_validate(settings: &Value, known_interfaces: &[String]) -> Vec<String> {
    let mut errs: Vec<String> = Vec::new();
    let dns = settings.get("dns").cloned().unwrap_or(Value::Null);
    let tun = settings.get("tun").cloned().unwrap_or(Value::Null);
    let servers = |v: &Value, key: &str, errs: &mut Vec<String>, required: bool| {
        let arr = v
            .get(key)
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if required && arr.is_empty() {
            errs.push(net("diag_dns_required").to_owned());
            return;
        }
        if arr.len() > 8 {
            errs.push(net("diag_dns_too_many").to_owned());
        }
        let mut seen: Vec<String> = Vec::new();
        for s in &arr {
            let s = s.as_str().unwrap_or_default();
            if !valid_server(s) {
                errs.push(net("diag_dns_server").to_owned());
            }
            let low = s.to_lowercase();
            if seen.contains(&low) {
                errs.push("duplicate_server".into());
            }
            seen.push(low);
        }
    };
    servers(&dns, "nameserver", &mut errs, true);
    servers(&dns, "fallback", &mut errs, false);
    servers(&dns, "proxy_server_nameserver", &mut errs, false);
    servers(&dns, "direct_nameserver", &mut errs, false);
    // default_nameserver: bootstrap only (system / IP / IP:port)
    if let Some(arr) = dns.get("default_nameserver").and_then(Value::as_array) {
        if arr.len() > 8 {
            errs.push(net("diag_dns_too_many").to_owned());
        }
        for s in arr {
            let s = s.as_str().unwrap_or_default();
            let ok = s == "system"
                || s.parse::<std::net::IpAddr>().is_ok()
                || s.parse::<std::net::SocketAddr>().is_ok();
            if !ok {
                errs.push(net("diag_dns_bootstrap").to_owned());
            }
        }
    }
    let mode = get_str(&dns, "enhanced_mode");
    if !matches!(mode.as_str(), "inherit" | "redir-host" | "fake-ip") {
        errs.push(net("diag_dns_mode").to_owned());
    }
    let range = get_str(&dns, "fake_ip_range");
    let range_ok = {
        let mut ok = false;
        if let Some((ip, bits)) = range.split_once('/')
            && let (Ok(std::net::IpAddr::V4(_)), Ok(b)) =
                (ip.parse::<std::net::IpAddr>(), bits.parse::<u32>())
        {
            ok = true;
            if mode == "fake-ip" && !(8..=30).contains(&b) {
                ok = false;
            }
        }
        ok
    };
    if !range_ok {
        errs.push(net("diag_dns_fake_ip_range").to_owned());
    }
    if let Some(arr) = dns.get("fake_ip_filter").and_then(Value::as_array) {
        let mut seen: Vec<String> = Vec::new();
        for s in arr {
            let s = s.as_str().unwrap_or_default();
            if !valid_pattern(s) {
                errs.push(net("diag_dns_fake_ip_filter").to_owned());
            }
            let low = s.to_lowercase();
            if seen.contains(&low) {
                errs.push(net("diag_dns_fake_ip_filter").to_owned());
            }
            seen.push(low);
        }
    }
    if let Some(arr) = dns.get("policy").and_then(Value::as_array) {
        let mut seen: Vec<String> = Vec::new();
        for row in arr {
            let pattern = get_str(row, "pattern");
            if !valid_pattern(&pattern) {
                errs.push(net("diag_dns_policy_pattern").to_owned());
            }
            let low = pattern.to_lowercase();
            if seen.contains(&low) {
                errs.push(net("diag_dns_policy_duplicate").to_owned());
            }
            seen.push(low);
            let srvs = row
                .get("servers")
                .and_then(Value::as_array)
                .cloned()
                .unwrap_or_default();
            if srvs.is_empty() || srvs.len() > 8 {
                errs.push(net("diag_dns_policy_empty").to_owned());
            }
            for s in &srvs {
                if !valid_server(s.as_str().unwrap_or_default()) {
                    errs.push(net("diag_dns_server").to_owned());
                }
            }
        }
    }
    if get_bool(&dns, "respect_rules")
        && dns
            .get("proxy_server_nameserver")
            .and_then(Value::as_array)
            .is_none_or(|a| a.is_empty())
    {
        errs.push(net("diag_dns_respect_rules").to_owned());
    }
    // TUN
    let stack = get_str(&tun, "stack");
    if !matches!(stack.as_str(), "system" | "gvisor" | "mixed") {
        errs.push(net("diag_tun_stack").to_owned());
    }
    match tun.get("mtu").and_then(Value::as_u64) {
        Some(mtu) if (576..=65535).contains(&mtu) => {
            if get_bool(&tun, "ipv6_route") && mtu < 1280 {
                errs.push(net("diag_tun_mtu_ipv6").to_owned());
            }
        }
        _ => errs.push(net("diag_tun_mtu").to_owned()),
    }
    let device = get_str(&tun, "device");
    if device.is_empty()
        || device.len() > 32
        || device == "auto"
        || !device
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
    {
        errs.push(net("diag_tun_device").to_owned());
    }
    if let Some(arr) = tun.get("dns_hijack").and_then(Value::as_array) {
        for s in arr {
            if !valid_hijack(s.as_str().unwrap_or_default()) {
                errs.push(net("diag_tun_dns_hijack").to_owned());
            }
        }
    }
    if let Some(arr) = tun.get("route_exclude_address").and_then(Value::as_array) {
        let mut seen: Vec<String> = Vec::new();
        for s in arr {
            let s = s.as_str().unwrap_or_default();
            if !valid_cidr(s) {
                errs.push(net("diag_tun_cidr_invalid").to_owned());
                continue;
            }
            if s.rsplit('/').next() == Some("0") {
                errs.push(net("diag_tun_excludes_all").to_owned());
            }
            let norm = s.to_lowercase();
            if seen.contains(&norm) {
                errs.push(net("diag_tun_cidr_duplicate").to_owned());
            }
            seen.push(norm);
        }
    }
    let iface = get_str(&tun, "interface");
    let auto_detect = get_bool(&tun, "auto_detect_interface");
    if iface == "auto" || iface.is_empty() {
        if !auto_detect {
            errs.push(net("diag_tun_interface_auto").to_owned());
        }
    } else {
        if auto_detect {
            errs.push(net("diag_tun_interface_conflict").to_owned());
        }
        if !known_interfaces.is_empty() && !known_interfaces.iter().any(|i| i == &iface) {
            errs.push(net("diag_tun_unknown_interface").to_owned());
        }
    }
    if get_bool(&tun, "ipv6_route") && settings.get("ipv6").and_then(Value::as_bool) == Some(false)
    {
        errs.push(net("diag_tun_ipv6_route_disabled").to_owned());
    }
    errs.dedup();
    errs
}

fn network_settings(st: &NetworkState) -> Value {
    let enhanced = ["inherit", "redir-host", "fake-ip"][st.enhanced_idx.min(2)];
    let stack = ["system", "gvisor", "mixed"][st.stack_idx.min(2)];
    let mtu: Value = st
        .mtu
        .trim()
        .parse::<u64>()
        .map_or_else(|_| json!(st.mtu.trim()), |n| json!(n));
    let policy: Vec<Value> = st
        .policy
        .iter()
        .map(|(pattern, servers)| json!({"pattern":pattern.trim(),"servers":parse_lines(servers)}))
        .collect();
    let nameserver = {
        let parsed = parse_lines(&st.nameserver);
        if parsed.is_empty() {
            json!(["system"])
        } else {
            json!(parsed)
        }
    };
    json!({
        "dns":{
            "nameserver":nameserver,
            "fallback":lines_value(&st.fallback),
            "policy":policy,
            "enhanced_mode":enhanced,
            "fake_ip_range":st.fake_range.trim(),
            "fake_ip_filter":lines_value(&st.fake_filter),
            "default_nameserver":lines_value(&st.default_ns),
            "proxy_server_nameserver":lines_value(&st.proxy_ns),
            "direct_nameserver":lines_value(&st.direct_ns),
            "respect_rules":st.respect_rules,
            "fallback_filter":{
                "geoip":st.fb_geoip,"geoip_code":st.fb_code.trim(),
                "ipcidr":lines_value(&st.fb_ipcidr),"domain":lines_value(&st.fb_domain)
            }
        },
        "tun":{
            "stack":stack,
            "auto_route":st.auto_route,
            "auto_detect_interface":st.auto_detect,
            "strict_route":st.strict_route,
            "dns_hijack":lines_value(&st.hijack),
            "route_exclude_address":lines_value(&st.exclude),
            "mtu":mtu,
            "interface":st.interface_text.trim(),
            "ipv6_route":st.ipv6_route,
            "device":st.device.trim()
        },
        "ipv6": st.ipv6
    })
}

fn seed_network(st: &mut NetworkState, draft: &Value) {
    let fallback = recommended_settings();
    let draft = if draft.is_object() { draft } else { &fallback };
    let dns = draft.get("dns").cloned().unwrap_or(Value::Null);
    let tun = draft.get("tun").cloned().unwrap_or(Value::Null);
    let lines = |v: &Value, key: &str| -> String {
        v.get(key)
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default()
    };
    // NSH dns_section: a lone "system" renders as an empty box; clearing
    // the box submits ["system"] again (see network_settings).
    st.nameserver = lines(&dns, "nameserver");
    if st.nameserver.trim() == "system" {
        st.nameserver.clear();
    }
    st.fallback = lines(&dns, "fallback");
    st.default_ns = lines(&dns, "default_nameserver");
    st.proxy_ns = lines(&dns, "proxy_server_nameserver");
    st.direct_ns = lines(&dns, "direct_nameserver");
    st.enhanced_idx = match get_str(&dns, "enhanced_mode").as_str() {
        "redir-host" => 1,
        "fake-ip" => 2,
        _ => 0,
    };
    st.fake_range = get_str(&dns, "fake_ip_range");
    st.fake_filter = lines(&dns, "fake_ip_filter");
    st.respect_rules = get_bool(&dns, "respect_rules");
    st.ipv6 = draft.get("ipv6").and_then(Value::as_bool).unwrap_or(true);
    if let Some(fb) = dns.get("fallback_filter") {
        st.fb_geoip = get_bool(fb, "geoip");
        st.fb_code = get_str(fb, "geoip_code");
        st.fb_ipcidr = lines(fb, "ipcidr");
        st.fb_domain = lines(fb, "domain");
    }
    st.policy = get_arr(&dns, "policy")
        .iter()
        .map(|row| {
            let servers = row
                .get("servers")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_str)
                        .map(str::to_owned)
                        .collect::<Vec<_>>()
                        .join("\n")
                })
                .unwrap_or_default();
            (get_str(row, "pattern"), servers)
        })
        .collect();
    st.strict_route = get_bool(&tun, "strict_route");
    st.mtu = match &tun["mtu"] {
        Value::String(value) => value.clone(),
        Value::Null => String::new(),
        value => value.to_string(),
    };
    st.exclude = lines(&tun, "route_exclude_address");
    // The runtime always uses these values. Do not let a draft loaded from an
    // older build keep presenting controls that cannot take effect.
    st.stack_idx = 2;
    st.auto_route = true;
    st.auto_detect = true;
    st.interface_text = "auto".into();
    st.ipv6_route = false;
    st.device = "ClashLite".into();
    st.hijack = "any:53".into();
    st.seed_values = std::sync::Arc::new(network_settings(st));
    st.seeded = true;
}

use crate::ui_shared::network::{
    diagnostic_hint as net_diagnostic_hint, field_label as net_field_label,
    policy_index_from_path as net_policy_index_from_path, preview_value as net_preview_value,
};

mod network {
    use super::*;

    /// Fixed DNS/TUN underline tab: label plus a 2px bar
    /// in accent when selected, edge-tone otherwise.
    fn dialog_tab(ui: &mut Ui<'_>, pal: &Palette, label: &str, selected: bool) -> bool {
        let mut clicked = false;
        ui.container(Style::column().gap(6.0).px(6.0).items_center())
            .children(|ui| {
                ui.text(label.to_owned())
                    .text_size(tokens::TEXT_BODY)
                    .font_weight(if selected {
                        crate::ui_cpui::theme::weight_semibold()
                    } else {
                        crate::ui_cpui::theme::weight_medium()
                    })
                    .text_color(if selected { pal.accent } else { pal.muted });
                ui.container(
                    Style::row()
                        .w(Sizing::FILL)
                        .h(2.0)
                        .rounded(1.0)
                        .bg(if selected { pal.accent } else { pal.edge }),
                )
                .children(|_| {});
                clicked = c::overlay_click(ui, label, true);
            });
        clicked
    }

    /// Full-width label + trailing toggle row matching NSH settings rhythm.
    fn compact_toggle(ui: &mut Ui<'_>, pal: &Palette, label: &str, on: &mut bool) {
        ui.row()
            .w(Sizing::FILL)
            .min_h(36.0)
            .gap(12.0)
            .items_center()
            .justify_between()
            .children(|ui| {
                ui.text(label.to_owned())
                    .text_size(tokens::TEXT_BODY)
                    .text_color(pal.ink);
                c::toggle(ui, pal, label, on, true);
            });
    }

    pub(super) fn render(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
        let strings = clashlite::i18n::t();
        #[cfg(test)]
        let snap = with_state(|s| s.network_fixture.clone())
            .unwrap_or_else(clashlite::features::network::snapshot);
        #[cfg(not(test))]
        let snap = clashlite::features::network::snapshot();
        let initialized = get_bool(&snap, "initialized");
        let profile_id = snap
            .get("profile")
            .map(|p| get_str(p, "id"))
            .filter(|s| !s.is_empty());
        let revision = snap
            .get("profile")
            .map(|p| get_u64(p, "revision"))
            .unwrap_or(0);
        let mut st = with_state(|s| s.network.clone());
        if !initialized {
            let mut close_clicked = false;
            c::overlay_panel_sized(
                ui,
                pal,
                tokens::NETWORK_DIALOG_WIDTH,
                tokens::NETWORK_DIALOG_HEIGHT,
                |ui| {
                    ui.row()
                        .w(Sizing::FILL)
                        .items_center()
                        .justify_between()
                        .children(|ui| {
                            c::card_title(ui, pal, strings.studio.network);
                            ui.spacer();
                            if c::close_button(ui, pal, strings.common.close) {
                                close_clicked = true;
                            }
                        });
                },
                |ui| {
                    c::card(ui, pal, |ui| {
                        ui.text(net("init_missing").to_owned())
                            .text_size(tokens::TEXT_SMALL)
                            .font_weight(crate::ui_cpui::theme::weight_semibold())
                            .text_color(pal.ink);
                        ui.text(net("refresh_missing").to_owned())
                            .text_size(tokens::TEXT_SMALL)
                            .text_color(pal.warn);
                    });
                },
                |_| {},
            );
            with_state(|s| s.network = st);
            if close_clicked {
                app.drafts.close_dialog();
            }
            return;
        }
        // Reseed only when the backend identity (profile/source/revision)
        // changes, so typing in a local draft is never clobbered.
        let source_str = snap
            .get("source")
            .and_then(Value::as_str)
            .unwrap_or("recommended")
            .to_owned();
        let seed_key = format!(
            "{}|{source_str}|{revision}",
            profile_id.clone().unwrap_or_default()
        );
        if !st.seeded || st.seed_key != seed_key {
            let draft = snap.get("draft").cloned().unwrap_or(Value::Null);
            seed_network(&mut st, &draft);
            st.seed_key = seed_key;
        }
        st.source_idx = match source_str.as_str() {
            "inherit" => 1,
            "custom" => 2,
            _ => 0,
        };
        let focus_path = get_str(&snap["view"], "focus_path");
        if st.focus_path != focus_path {
            if focus_path.starts_with("dns") || focus_path == "ipv6" {
                st.page = 0;
            } else if focus_path.starts_with("tun") {
                st.page = 1;
            }
            st.focus_path = focus_path;
            st.iface_open = false;
        }
        let can = snap.get("can").cloned().unwrap_or(Value::Null);
        let dirty = get_bool(&snap, "is_dirty");
        let technical = snap
            .get("view")
            .and_then(|v| v.get("diagnostics_details"))
            .and_then(Value::as_bool)
            .unwrap_or(false);
        // Footer state is captured before the panel call: the content
        // closure owns the draft, the footer re-reads it from state.
        let footer_view = snap.get("view").cloned().unwrap_or(Value::Null);
        let footer_provenance_open = get_bool(&footer_view, "provenance_open");
        let footer_migrate_open = get_bool(&footer_view, "migrate_open");
        let footer_preview_digest = snap
            .get("preview")
            .map(|p| get_str(p, "digest"))
            .unwrap_or_default();
        let applied = app.status.dns.custom
            && app.status.dns.advanced.as_ref().is_some_and(|s| {
                clashlite::features::network::model_digest(s)
                    == snap
                        .get("preview")
                        .and_then(|p| p.get("settings_digest"))
                        .and_then(Value::as_str)
                        .unwrap_or("")
            });
        let (badge_label, badge_color) = if !get_bool(&snap, "valid") {
            (net("status_invalid"), pal.danger)
        } else if applied && !dirty {
            (net("status_applied"), pal.mint)
        } else if get_bool(&snap, "preview_valid") {
            (net("preview_ready"), pal.accent)
        } else if dirty {
            (net("status_dirty"), pal.warn)
        } else if get_bool(&snap, "has_saved") {
            (net("status_saved"), pal.accent)
        } else {
            (net("status_not_applied"), pal.muted)
        };
        let source_desc = match source_str.as_str() {
            "inherit" => net("source_desc_inherit"),
            "custom" => net("source_desc_custom"),
            _ => net("source_desc_recommended"),
        };
        let current_profile = active_card(app).map(|(id, _)| id);
        let mut close_clicked = false;
        c::overlay_panel_sized(
            ui,
            pal,
            tokens::NETWORK_DIALOG_WIDTH,
            tokens::NETWORK_DIALOG_HEIGHT,
            |ui| {
                ui.column().w(Sizing::FILL).gap(12.0).children(|ui| {
                    ui.row()
                        .w(Sizing::FILL)
                        .gap(12.0)
                        .items_center()
                        .justify_between()
                        .children(|ui| {
                            ui.row().gap(8.0).items_center().children(|ui| {
                                c::card_title(ui, pal, strings.studio.network);
                                c::status_badge(ui, pal, badge_label, badge_color, true);
                            });
                            if c::close_button(ui, pal, strings.common.close) {
                                close_clicked = true;
                            }
                        });
                    c::divider(ui, pal);
                });
            },
            |ui| {
                // ---- Global preamble: subtitle, alerts, settings source & secondary actions ----
                ui.column().w(Sizing::FILL).gap(10.0).children(|ui| {
                    hint(ui, pal, net("subtitle"));
                    if app.status.save_failed {
                        ui.text(strings.service.save_failed)
                            .text_size(tokens::TEXT_CAPTION)
                            .text_color(pal.warn);
                    }
                    let host = snap.get("host").cloned().unwrap_or(Value::Null);
                    let degraded = get_str(&host, "degraded");
                    if !degraded.is_empty() {
                        ui.text(format!("{}: {degraded}", net("reason_iface_unavailable")))
                            .text_size(tokens::TEXT_CAPTION)
                            .text_color(pal.danger);
                    }
                    if get_bool(&host, "pending_recovery") {
                        ui.text(net("reason_host_recovery").to_owned())
                            .text_size(tokens::TEXT_CAPTION)
                            .text_color(pal.warn);
                    }
                    if let Some(f) = snap.get("last_failure").filter(|v| v.is_object()) {
                        let code = get_str(f, "code");
                        let detail = if technical {
                            format!(" ({code})")
                        } else {
                            String::new()
                        };
                        ui.text(format!(
                            "{}: {}{detail} · {}",
                            net("last_failure"),
                            net_diagnostic_hint(&code),
                            net("retry_hint")
                        ))
                        .text_size(tokens::TEXT_CAPTION)
                        .text_color(pal.danger);
                    }
                    for n in get_arr(&snap, "notices") {
                        let code = n.as_str().unwrap_or_default();
                        let detail = if technical {
                            format!(" ({code})")
                        } else {
                            String::new()
                        };
                        ui.text(format!("{}{detail}", net_diagnostic_hint(code)))
                            .text_size(tokens::TEXT_CAPTION)
                            .text_color(pal.warn);
                    }
                    let source_labels = [
                        net("source_recommended"),
                        net("source_inherit"),
                        net("source_custom"),
                    ];
                    let before_source = st.source_idx;
                    c::b4_row(ui, pal, net("source_label"), Some(source_desc), |ui| {
                        if c::segmented_bar(
                            ui,
                            pal,
                            net("source_label"),
                            &mut st.source_idx,
                            &source_labels,
                        ) && st.source_idx != before_source
                        {
                            let source = ["recommended", "inherit", "custom"][st.source_idx.min(2)];
                            send_feature(
                                "network",
                                "source",
                                profile_id.clone(),
                                revision,
                                json!({"source": source}),
                            );
                        }
                    });
                    ui.row()
                        .w(Sizing::FILL)
                        .gap(8.0)
                        .flex_wrap()
                        .items_center()
                        .children(|ui| {
                            if get_bool(&can, "cancel") && c::action(ui, net("action_cancel"), true)
                            {
                                send_feature(
                                    "network",
                                    "cancel",
                                    profile_id.clone(),
                                    revision,
                                    Value::Null,
                                );
                            }
                            if get_bool(&can, "retry") && c::action(ui, net("action_retry"), true) {
                                send_feature(
                                    "network",
                                    "retry",
                                    profile_id.clone(),
                                    revision,
                                    Value::Null,
                                );
                            }
                            if get_bool(&can, "discard")
                                && c::action(ui, net("action_discard"), true)
                            {
                                send_feature(
                                    "network",
                                    "discard",
                                    profile_id.clone(),
                                    revision,
                                    Value::Null,
                                );
                                st.seeded = false;
                            }
                            ui.spacer();
                            if c::action(
                                ui,
                                strings.studio.load_current,
                                current_profile.is_some() && !dirty,
                            ) {
                                send_feature(
                                    "network",
                                    "load_native",
                                    profile_id.clone(),
                                    revision,
                                    json!({"id": current_profile}),
                                );
                            }
                            if c::action(ui, net("action_reset"), get_bool(&can, "reset")) {
                                send_feature(
                                    "network",
                                    "reset_defaults",
                                    profile_id.clone(),
                                    revision,
                                    Value::Null,
                                );
                                st.seeded = false;
                            }
                        });
                });
                // ---- Diagnostics card (NSH diagnostics_card) ----
                {
                    let view = snap.get("view").cloned().unwrap_or(Value::Null);
                    let focus_path = get_str(&view, "focus_path");
                    let diags = get_arr(&snap, "diagnostics").to_vec();
                    if !diags.is_empty() || !focus_path.is_empty() {
                        c::card(ui, pal, |ui| {
                            c::section_header(ui, pal, net("diagnostics_title"), None, |ui| {
                                if !focus_path.is_empty()
                                    && c::compact(ui, net("clear_focus"), true)
                                {
                                    send_feature(
                                        "network",
                                        "view",
                                        profile_id.clone(),
                                        revision,
                                        json!({"focus_path": ""}),
                                    );
                                }
                            });
                            if !focus_path.is_empty() {
                                let shown = if technical {
                                    format!("{} · {focus_path}", net_field_label(&focus_path))
                                } else {
                                    net_field_label(&focus_path).to_owned()
                                };
                                ui.text(format!("{}: {shown}", net("focus_is")))
                                    .text_size(tokens::TEXT_CAPTION)
                                    .text_color(pal.warn);
                            }
                            if c::compact(
                                ui,
                                if technical {
                                    net("diagnostics_details_close")
                                } else {
                                    net("diagnostics_details_open")
                                },
                                true,
                            ) {
                                send_feature(
                                    "network",
                                    "view",
                                    profile_id.clone(),
                                    revision,
                                    json!({"diagnostics_details": !technical}),
                                );
                            }
                            for d in &diags {
                                let severity = get_str(d, "severity");
                                let color = if severity == "blocking" || severity == "error" {
                                    pal.danger
                                } else {
                                    pal.warn
                                };
                                let path = get_str(d, "path");
                                let code = get_str(d, "code");
                                let hint_text = net_diagnostic_hint(&code);
                                let title = if path.is_empty() {
                                    hint_text.to_owned()
                                } else {
                                    format!("{hint_text} · {}", net_field_label(&path))
                                };
                                c::card_tinted(ui, pal, pal.surface_alt, color, |ui| {
                                    ui.row().gap(12.0).items_center().children(|ui| {
                                        ui.column().gap(4.0).children(|ui| {
                                            ui.text(title.clone())
                                                .text_size(tokens::TEXT_SMALL)
                                                .font_weight(crate::ui_cpui::theme::weight_medium())
                                                .text_color(color);
                                            if technical {
                                                c::muted_caption(
                                                    ui,
                                                    pal,
                                                    &format!(
                                                        "{code} · {path} · {}",
                                                        get_str(d, "message")
                                                    ),
                                                );
                                            }
                                        });
                                        ui.spacer();
                                        if !path.is_empty() && c::compact(ui, net("locate"), true) {
                                            send_feature(
                                                "network",
                                                "view",
                                                profile_id.clone(),
                                                revision,
                                                json!({"focus_path": path}),
                                            );
                                        }
                                    });
                                });
                            }
                        });
                    }
                }
                // ---- Diff card (NSH diff_section) ----
                {
                    let blocks: Vec<(&str, Value)> = [
                        (
                            "diff_saved_title",
                            snap.get("diff_saved").cloned().unwrap_or(Value::Null),
                        ),
                        (
                            "diff_preview_title",
                            snap.get("diff_preview").cloned().unwrap_or(Value::Null),
                        ),
                        (
                            "diff_applied_title",
                            snap.get("diff_applied").cloned().unwrap_or(Value::Null),
                        ),
                    ]
                    .into_iter()
                    .filter(|(_, v)| v.as_array().is_some_and(|a| !a.is_empty()))
                    .collect();
                    if !blocks.is_empty() {
                        c::card(ui, pal, |ui| {
                            c::section_header(ui, pal, net("diff_title"), None, |_| {});
                            for (label_key, entries) in &blocks {
                                ui.text(net(label_key).to_owned())
                                    .text_size(tokens::TEXT_SMALL)
                                    .font_weight(crate::ui_cpui::theme::weight_medium())
                                    .text_color(pal.muted);
                                for e in entries.as_array().cloned().unwrap_or_default().iter() {
                                    c::card_tinted(ui, pal, pal.surface_alt, pal.edge, |ui| {
                                        ui.text(get_str(e, "path"))
                                            .text_size(tokens::TEXT_SMALL)
                                            .font_weight(crate::ui_cpui::theme::weight_medium())
                                            .text_color(pal.ink);
                                        let before =
                                            e.get("before").cloned().unwrap_or(Value::Null);
                                        let after = e.get("after").cloned().unwrap_or(Value::Null);
                                        c::muted_caption(
                                            ui,
                                            pal,
                                            &format!(
                                                "{}: {}",
                                                net("before"),
                                                net_preview_value(&before)
                                            ),
                                        );
                                        ui.text(format!(
                                            "{}: {}",
                                            net("after"),
                                            net_preview_value(&after)
                                        ))
                                        .text_size(tokens::TEXT_CAPTION)
                                        .text_color(pal.accent);
                                    });
                                }
                            }
                        });
                    }
                }
                // ---- DNS / TUN page switcher ----
                ui.column().w(Sizing::FILL).gap(0.0).pt(4.0).children(|ui| {
                    ui.row().w(Sizing::FILL).gap(20.0).children(|ui| {
                        if dialog_tab(ui, pal, net("tab_dns"), st.page == 0) {
                            st.page = 0;
                            st.iface_open = false;
                            st.iface_query.clear();
                        }
                        if dialog_tab(ui, pal, net("tab_tun"), st.page == 1) {
                            st.page = 1;
                            st.iface_open = false;
                            st.iface_query.clear();
                        }
                    });
                    c::divider(ui, pal);
                });
                if st.page == 0 {
                    // ---- DNS card ----
                    c::card(ui, pal, |ui| {
                        c::section_header(ui, pal, net("dns_title"), Some(net("dns_hint")), |_| {});
                        let modes = [
                            net("mode_inherit"),
                            net("mode_redir_host"),
                            net("mode_fake_ip"),
                        ];
                        let unsupported = !clashlite::dns::FAKE_IP_SUPPORTED;
                        let before_mode = st.enhanced_idx;
                        c::b4_row(
                            ui,
                            pal,
                            net("dns_enhanced"),
                            if unsupported {
                                Some(net("fake_ip_unsupported"))
                            } else {
                                None
                            },
                            |ui| {
                                c::segmented_bar(
                                    ui,
                                    pal,
                                    net("dns_enhanced"),
                                    &mut st.enhanced_idx,
                                    &modes,
                                );
                            },
                        );
                        if unsupported && st.enhanced_idx == 2 {
                            st.enhanced_idx = before_mode.min(1);
                        }
                        c::divider(ui, pal);
                        c::switch_tile(
                            ui,
                            pal,
                            net("dns_respect_rules"),
                            "",
                            &mut st.respect_rules,
                            true,
                        );
                        c::divider(ui, pal);
                        c::switch_tile(ui, pal, net("dns_ipv6"), "", &mut st.ipv6, true);
                        c::divider(ui, pal);
                        c::b4_row(ui, pal, net("dns_fake_ip_range"), None, |ui| {
                            ui.container(Style::column().w(220.0)).children(|ui| {
                                c::field(ui, pal, &mut st.fake_range, "198.18.0.1/16", false);
                            });
                        });
                        for (label_key, value, _rows) in [
                            ("dns_nameserver", &mut st.nameserver, 2),
                            ("dns_fallback", &mut st.fallback, 2),
                            ("dns_default", &mut st.default_ns, 2),
                            ("dns_proxy", &mut st.proxy_ns, 2),
                            ("dns_direct", &mut st.direct_ns, 2),
                            ("dns_fake_ip_filter", &mut st.fake_filter, 2),
                        ] {
                            c::divider(ui, pal);
                            field_label(ui, pal, net(label_key));
                            hint(ui, pal, net("list_hint"));
                            c::multiline_field(ui, pal, value, net("list_hint"), 2, false);
                        }
                    });
                    // ---- Fallback filter card ----
                    c::card(ui, pal, |ui| {
                        c::section_header(ui, pal, net("dns_fallback_filter"), None, |_| {});
                        c::switch_tile(ui, pal, net("fb_geoip"), "", &mut st.fb_geoip, true);
                        c::divider(ui, pal);
                        c::b4_row(ui, pal, net("fb_code"), None, |ui| {
                            ui.container(Style::column().w(140.0)).children(|ui| {
                                c::field(ui, pal, &mut st.fb_code, "CN", false);
                            });
                        });
                        c::divider(ui, pal);
                        field_label(ui, pal, net("fb_ipcidr"));
                        hint(ui, pal, net("list_hint"));
                        c::multiline_field(ui, pal, &mut st.fb_ipcidr, net("list_hint"), 2, false);
                        c::divider(ui, pal);
                        field_label(ui, pal, net("fb_domain"));
                        hint(ui, pal, net("list_hint"));
                        c::multiline_field(ui, pal, &mut st.fb_domain, net("list_hint"), 2, false);
                    });
                    // ---- Policy card ----
                    c::card(ui, pal, |ui| {
                        c::section_header(
                            ui,
                            pal,
                            net("policy_title"),
                            Some(net("policy_hint")),
                            |ui| {
                                if c::action(ui, net("policy_add"), true) {
                                    st.policy.push((String::new(), String::new()));
                                    st.policy_focus = Some(st.policy.len() - 1);
                                }
                            },
                        );
                        let backend_focus = snap
                            .get("view")
                            .and_then(|v| v.get("focus_path"))
                            .and_then(Value::as_str)
                            .and_then(net_policy_index_from_path);
                        let q = st.policy_search.trim().to_lowercase();
                        let ids: Vec<usize> = st
                            .policy
                            .iter()
                            .enumerate()
                            .filter(|(i, (pattern, servers))| {
                                st.policy_focus == Some(*i)
                                    || backend_focus == Some(*i)
                                    || q.is_empty()
                                    || pattern.to_lowercase().contains(&q)
                                    || servers.to_lowercase().contains(&q)
                            })
                            .map(|(i, _)| i)
                            .collect();
                        if !st.policy.is_empty() || !st.policy_search.is_empty() {
                            ui.row().gap(8.0).items_center().children(|ui| {
                                ui.container(Style::column().fill()).children(|ui| {
                                    c::search_field(
                                        ui,
                                        pal,
                                        &mut st.policy_search,
                                        net("policy_search_hint"),
                                    );
                                });
                                if !st.policy_search.is_empty()
                                    && c::compact(ui, net("policy_clear_search"), true)
                                {
                                    st.policy_search.clear();
                                }
                                c::muted_caption(
                                    ui,
                                    pal,
                                    &fmt(
                                        feature_locales::NETWORK,
                                        "policy_count",
                                        &[
                                            ("shown", &ids.len().to_string()),
                                            ("total", &st.policy.len().to_string()),
                                        ],
                                    ),
                                );
                            });
                        }
                        if st.policy.is_empty() {
                            ui.text(net("policy_empty").to_owned())
                                .text_size(tokens::TEXT_SMALL)
                                .text_color(pal.muted);
                        } else if ids.is_empty() {
                            ui.text(net("policy_no_matches").to_owned())
                                .text_size(tokens::TEXT_SMALL)
                                .text_color(pal.muted);
                        }
                        let mut remove_idx: Option<usize> = None;
                        let mut move_idx: Option<(usize, i32)> = None;
                        for &i in &ids {
                            let focused = st.policy_focus == Some(i) || backend_focus == Some(i);
                            let total = st.policy.len();
                            let (pattern, servers) = &mut st.policy[i];
                            c::card_tinted(
                                ui,
                                pal,
                                pal.surface_alt,
                                if focused { pal.accent } else { pal.edge },
                                |ui| {
                                    ui.row().gap(8.0).items_center().children(|ui| {
                                        ui.text(format!("#{i} · {pattern}", i = i + 1))
                                            .text_size(tokens::TEXT_SMALL)
                                            .font_weight(crate::ui_cpui::theme::weight_semibold())
                                            .text_color(if focused { pal.accent } else { pal.ink });
                                        ui.spacer();
                                        if c::compact(ui, net("policy_up"), i > 0) {
                                            move_idx = Some((i, -1));
                                        }
                                        if c::compact(ui, net("policy_down"), i + 1 < total) {
                                            move_idx = Some((i, 1));
                                        }
                                        if c::danger_action(ui, net("policy_remove"), true) {
                                            remove_idx = Some(i);
                                        }
                                    });
                                    field_label(ui, pal, net("policy_pattern"));
                                    c::field(
                                        ui,
                                        pal,
                                        pattern,
                                        net("policy_pattern_placeholder"),
                                        false,
                                    );
                                    field_label(ui, pal, net("policy_servers"));
                                    hint(ui, pal, net("list_hint"));
                                    c::multiline_field(
                                        ui,
                                        pal,
                                        servers,
                                        net("list_hint"),
                                        2,
                                        false,
                                    );
                                },
                            );
                        }
                        if let Some(i) = remove_idx
                            && i < st.policy.len()
                        {
                            st.policy.remove(i);
                            st.policy_focus = None;
                        }
                        if let Some((i, d)) = move_idx {
                            let j = (i as i32 + d)
                                .clamp(0, st.policy.len().saturating_sub(1) as i32)
                                as usize;
                            if i != j && i < st.policy.len() && j < st.policy.len() {
                                st.policy.swap(i, j);
                                st.policy_focus = Some(j);
                            }
                        }
                    });
                }
                if st.page == 1 {
                    // ---- TUN card: only settings the runtime actually honors ----
                    ui.column().w(Sizing::FILL).gap(10.).children(|ui| {
                        compact_toggle(ui, pal, net("tun_strict_route"), &mut st.strict_route);
                        c::divider(ui, pal);
                        ui.container(Style::column().fill().gap(4.)).children(|ui| {
                            ui.text(net("tun_mtu").to_owned())
                                .text_size(tokens::TEXT_BODY)
                                .text_color(pal.ink);
                            c::field(ui, pal, &mut st.mtu, "1500", false);
                        });
                        c::divider(ui, pal);
                        ui.row()
                            .w(Sizing::FILL)
                            .justify_between()
                            .items_center()
                            .children(|ui| {
                                field_label(ui, pal, net("tun_route_exclude"));
                                hint(ui, pal, net("list_hint"));
                            });
                        c::multiline_field(ui, pal, &mut st.exclude, net("list_hint"), 2, false);
                        hint(ui, pal, net("tun_hint"));
                    });
                }
                // ---- Provenance / YAML import folds (toggles live in the pinned
                // footer; the sections themselves stay in the scrolling body) ----
                let view = snap.get("view").cloned().unwrap_or(Value::Null);
                let provenance_open = get_bool(&view, "provenance_open");
                let migrate_open = get_bool(&view, "migrate_open");
                if provenance_open {
                    let details = get_bool(&view, "provenance_details");
                    c::card(ui, pal, |ui| {
                        c::section_header(
                            ui,
                            pal,
                            net("provenance_title"),
                            Some(net("provenance_hint")),
                            |_| {},
                        );
                        if c::compact(
                            ui,
                            if details {
                                net("provenance_details_close")
                            } else {
                                net("provenance_details_open")
                            },
                            true,
                        ) {
                            send_feature(
                                "network",
                                "view",
                                profile_id.clone(),
                                revision,
                                json!({"provenance_details": !details}),
                            );
                        }
                        if let Some(fields) = snap.get("provenance").and_then(Value::as_object) {
                            for (path, source) in fields {
                                c::divider(ui, pal);
                                let source_code = source.as_str().unwrap_or("");
                                let label = match source_code {
                                    "explicit" => net("provenance_explicit"),
                                    "inherited" => net("provenance_inherited"),
                                    "recommended" => net("provenance_recommended"),
                                    "custom" => net("provenance_custom"),
                                    "unset" => net("provenance_unset"),
                                    _ => net("reason_unknown"),
                                };
                                ui.row()
                                    .gap(12.0)
                                    .items_center()
                                    .justify_between()
                                    .children(|ui| {
                                        ui.column().gap(4.0).children(|ui| {
                                            ui.text(net_field_label(path).to_owned())
                                                .text_size(tokens::TEXT_SMALL)
                                                .text_color(pal.ink);
                                            if details {
                                                c::muted_caption(
                                                    ui,
                                                    pal,
                                                    &format!("{path} · {source_code}"),
                                                );
                                            }
                                        });
                                        ui.text(label.to_owned())
                                            .text_size(tokens::TEXT_CAPTION)
                                            .text_color(if source_code == "explicit" {
                                                pal.accent
                                            } else {
                                                pal.muted
                                            });
                                    });
                            }
                        }
                    });
                }
                if migrate_open {
                    c::card(ui, pal, |ui| {
                        c::section_header(
                            ui,
                            pal,
                            net("migrate_title"),
                            Some(net("migrate_hint")),
                            |_| {},
                        );
                        c::multiline_field(
                            ui,
                            pal,
                            &mut st.migrate_text,
                            net("migrate_placeholder"),
                            4,
                            false,
                        );
                        ui.row().gap(8.0).children(|ui| {
                            if c::action(ui, net("migrate_button"), true) {
                                send_feature(
                                    "network",
                                    "migrate",
                                    profile_id.clone(),
                                    revision,
                                    json!({"yaml": st.migrate_text}),
                                );
                            }
                        });
                    });
                }
                with_state(|s| s.network = st);
            },
            |ui| {
                // Compare the normalized controls, then submit only the fields the
                // user edited. Hidden DNS/TUN fields and inherited values stay intact.
                let mut patch = Vec::new();
                with_state(|s| {
                    crate::ui_shared::network::diff_leaves(
                        &s.network.seed_values,
                        &network_settings(&s.network),
                        &mut Vec::new(),
                        &mut patch,
                    )
                });
                let footer_can_save = !patch.is_empty() || get_bool(&can, "save");
                let footer_can_preview = patch.is_empty() && get_bool(&can, "preview");
                let footer_can_apply = patch.is_empty() && get_bool(&can, "apply");
                let footer_preview_primary =
                    !footer_can_save && footer_can_preview && !footer_can_apply;
                ui.row()
                    .w(Sizing::FILL)
                    .gap(8.0)
                    .items_center()
                    .children(|ui| {
                        if c::compact(
                            ui,
                            if footer_provenance_open {
                                net("provenance_close")
                            } else {
                                net("provenance_open")
                            },
                            true,
                        ) {
                            send_feature(
                                "network",
                                "view",
                                profile_id.clone(),
                                revision,
                                json!({"provenance_open": !footer_provenance_open}),
                            );
                        }
                        if c::compact(
                            ui,
                            if footer_migrate_open {
                                net("migrate_close")
                            } else {
                                net("migrate_open")
                            },
                            true,
                        ) {
                            send_feature(
                                "network",
                                "view",
                                profile_id.clone(),
                                revision,
                                json!({"migrate_open": !footer_migrate_open}),
                            );
                        }
                        ui.spacer();
                        if if footer_can_save {
                            c::primary_action(ui, net("action_save"), true)
                        } else {
                            c::action(ui, net("action_save"), false)
                        } {
                            if !patch.is_empty() {
                                send_feature(
                                    "network",
                                    "edit",
                                    profile_id.clone(),
                                    revision,
                                    json!({"patch":patch}),
                                );
                            }
                            send_feature(
                                "network",
                                "save",
                                profile_id.clone(),
                                revision,
                                Value::Null,
                            );
                        }
                        if if footer_preview_primary {
                            c::primary_action(ui, net("action_preview"), footer_can_preview)
                        } else {
                            c::action(ui, net("action_preview"), footer_can_preview)
                        } {
                            send_feature(
                                "network",
                                "preview",
                                profile_id.clone(),
                                revision,
                                Value::Null,
                            );
                        }
                        if if footer_can_apply {
                            c::primary_action(ui, net("action_apply"), true)
                        } else {
                            c::action(ui, net("action_apply"), false)
                        } {
                            send_feature(
                                "network",
                                "apply",
                                profile_id.clone(),
                                revision,
                                json!({"digest": footer_preview_digest}),
                            );
                        }
                    });
            },
        );
        if close_clicked {
            with_state(|s| s.network.iface_open = false);
            app.drafts.close_dialog();
        }
    }
}

// ============================ MIGRATION =====================================

#[derive(Clone)]
struct MigrationState {
    panel: usize,
    path: String,
    include_prefs: bool,
    include_dns: bool,
    include_links: bool,
    excluded: Vec<String>,
    active_choice: Option<String>,
    fingerprint_seen: String,
    confirm_apply: bool,
    confirm_undo: bool,
    confirm_discard: bool,
    confirm_webdav_clear: bool,
    confirm_restore: String,
    dv_endpoint: String,
    dv_user: String,
    dv_password: String,
    dv_remote: String,
    dv_keep: String,
    dv_seeded: bool,
    dv_saved_rev: u64,
}

impl Default for MigrationState {
    fn default() -> Self {
        Self {
            panel: 0,
            path: String::new(),
            include_prefs: true,
            include_dns: true,
            include_links: false,
            excluded: Vec::new(),
            active_choice: None,
            fingerprint_seen: String::new(),
            confirm_apply: false,
            confirm_undo: false,
            confirm_discard: false,
            confirm_webdav_clear: false,
            confirm_restore: String::new(),
            dv_endpoint: String::new(),
            dv_user: String::new(),
            dv_password: String::new(),
            dv_remote: String::new(),
            dv_keep: "10".into(),
            dv_seeded: false,
            dv_saved_rev: 0,
        }
    }
}

mod migration {
    use super::*;

    fn selection(st: &MigrationState, profiles: &[Value]) -> Vec<String> {
        let mut out: Vec<String> = profiles
            .iter()
            .filter(|p| get_bool(p, "valid") && !st.excluded.contains(&get_str(p, "stable")))
            .map(|p| get_str(p, "stable"))
            .collect();
        out.sort();
        out.dedup();
        out
    }

    fn preview_payload(st: &MigrationState, profiles: &[Value]) -> Value {
        let mut p = json!({"include_prefs":st.include_prefs,"include_dns":st.include_dns});
        if !st.excluded.is_empty() {
            p["selected_candidates"] = json!(selection(st, profiles));
        }
        if let Some(choice) = &st.active_choice {
            p["active_candidate"] = json!(choice);
        }
        p
    }

    pub(super) fn render(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
        let snap = clashlite::features::migration::snapshot();
        let revision = get_u64(&snap, "revision");
        let busy = get_bool(&snap, "busy") || app.status.library.busy;
        let mut st = with_state(|s| s.migration.clone());
        // NSH native.rs: a new fingerprint resets only the selection +
        // confirm state; the typed path is never rewritten from the snap.
        let source = snap.get("source").cloned().unwrap_or(Value::Null);
        let fingerprint = get_str(&source, "fingerprint");
        if fingerprint != st.fingerprint_seen {
            st.fingerprint_seen = fingerprint;
            st.excluded.clear();
            st.active_choice = None;
            st.confirm_apply = false;
        }
        // A failed save keeps the revision unchanged, so the password draft
        // stays available for correction (NSH native.rs:144-156).
        let saved_rev = get_u64(&snap, "webdav_saved_rev");
        if saved_rev > st.dv_saved_rev {
            st.dv_saved_rev = saved_rev;
            st.dv_password.clear();
            st.confirm_webdav_clear = false;
            st.confirm_restore.clear();
        }
        // File-picker results (this frame).
        if let Some(picked) = ui
            .file_dialog_result("migration-source-file")
            .and_then(|paths| paths.first())
            .map(|p| p.to_string_lossy().into_owned())
        {
            st.path = picked;
            st.confirm_apply = false;
            send_feature(
                "migration",
                "scan",
                None,
                revision,
                json!({"path": st.path}),
            );
        }
        if let Some(picked) = ui
            .file_dialog_result("migration-source-folder")
            .and_then(|paths| paths.first())
            .map(|p| p.to_string_lossy().into_owned())
        {
            st.path = picked;
            st.confirm_apply = false;
            send_feature(
                "migration",
                "scan",
                None,
                revision,
                json!({"path": st.path}),
            );
        }
        let panels = [mig("ui.heading"), mig("ui.webdav_title")];
        c::segmented_bar(ui, pal, mig("ui.heading"), &mut st.panel, &panels);
        // Feedback banner directly under the sub-tabs (NSH native.rs:174-185):
        // error wins over notice, one card only.
        let banner_err = get_str(&snap, "error");
        let banner_notice = get_str(&snap, "notice");
        if !banner_err.is_empty() {
            c::card(ui, pal, |ui| {
                ui.text(banner_err)
                    .text_size(tokens::TEXT_CAPTION)
                    .text_color(pal.warn);
            });
        } else if !banner_notice.is_empty() {
            c::card(ui, pal, |ui| {
                hint(ui, pal, &banner_notice);
            });
        }
        if st.panel == 1 {
            render_webdav(ui, pal, &mut st, &snap, revision, busy);
            with_state(|s| s.migration = st);
            return;
        }
        let profiles: Vec<Value> = get_arr(&snap, "profiles").to_vec();
        let has_prefs = get_bool(&snap, "has_prefs");
        let has_dns = get_bool(&snap, "has_dns");
        c::card(ui, pal, |ui| {
            hint(ui, pal, mig("ui.intro"));
            c::field(ui, pal, &mut st.path, mig("ui.path_hint"), false);
            ui.row().gap(8.0).flex_wrap().items_center().children(|ui| {
                if c::primary_action(ui, mig("ui.pick_source"), !busy) {
                    ui.show_file_dialog(
                        "migration-source-file",
                        FileDialog::open_file().title(mig("ui.pick_source_title").to_owned()),
                    );
                }
                if c::action(ui, mig("ui.pick_source_folder"), !busy) {
                    ui.show_file_dialog(
                        "migration-source-folder",
                        FileDialog::open_folder()
                            .title(mig("ui.pick_source_folder_title").to_owned()),
                    );
                }
                if c::action(ui, mig("ui.load"), !busy && !st.path.trim().is_empty()) {
                    st.confirm_apply = false;
                    send_feature(
                        "migration",
                        "scan",
                        None,
                        revision,
                        json!({"path": st.path.trim()}),
                    );
                }
                if c::action(ui, mig("ui.clear_plan"), !busy) {
                    st.path.clear();
                    st.confirm_apply = false;
                    send_feature("migration", "clear", None, revision, json!({}));
                }
            });
            if !source.is_null() {
                hint(
                    ui,
                    pal,
                    &format!(
                        "{} · +{} / !{}",
                        get_str(&source, "format"),
                        get_u64(&snap, "valid_count"),
                        get_u64(&snap, "invalid_count")
                    ),
                );
                let mut source_active_count = 0usize;
                for p in &profiles {
                    if get_bool(p, "valid")
                        && !st.excluded.contains(&get_str(p, "stable"))
                        && get_bool(p, "active")
                    {
                        source_active_count += 1;
                    }
                }
                for p in profiles.iter().take(20) {
                    let stable = get_str(p, "stable");
                    let name = get_str(p, "name");
                    let valid = get_bool(p, "valid");
                    if !valid {
                        c::muted_caption(ui, pal, &format!("[SKIP] {name}"));
                        continue;
                    }
                    let included = !st.excluded.contains(&stable);
                    let is_active = match st.active_choice.as_deref() {
                        Some("") => false,
                        Some(c) => included && c == stable,
                        None => included && get_bool(p, "active"),
                    };
                    ui.row().gap(8.0).flex_wrap().items_center().children(|ui| {
                        let toggle = if included {
                            mig("ui.include_item")
                        } else {
                            mig("ui.skip_item")
                        };
                        if c::compact(ui, toggle, !busy) {
                            st.confirm_apply = false;
                            if included {
                                st.excluded.push(stable.clone());
                                if st.active_choice.as_deref() == Some(stable.as_str()) {
                                    st.active_choice = Some(String::new());
                                }
                            } else {
                                st.excluded.retain(|s| s != &stable);
                            }
                        }
                        c::muted_caption(
                            ui,
                            pal,
                            &if is_active {
                                format!("{name} · {}", mig("ui.active_tag"))
                            } else {
                                name.clone()
                            },
                        );
                        if included && (source_active_count > 1 || st.active_choice.is_some()) {
                            let set_label = if is_active {
                                mig("ui.active_tag")
                            } else {
                                mig("ui.select_active")
                            };
                            if c::compact(ui, set_label, !busy && !is_active) {
                                st.confirm_apply = false;
                                st.active_choice = Some(stable.clone());
                            }
                        }
                    });
                }
                if source_active_count > 1 || st.active_choice.is_some() {
                    ui.row().gap(8.0).flex_wrap().items_center().children(|ui| {
                        if source_active_count > 1 && st.active_choice.is_none() {
                            ui.text(mig("diag.multiple_active").to_owned())
                                .text_size(tokens::TEXT_CAPTION)
                                .text_color(pal.warn);
                        }
                        if c::compact(
                            ui,
                            mig("ui.active_none"),
                            !busy && st.active_choice.as_deref() != Some(""),
                        ) {
                            st.confirm_apply = false;
                            st.active_choice = Some(String::new());
                        }
                    });
                }
                let selected_param: Option<Vec<String>> = if st.excluded.is_empty() {
                    None
                } else {
                    Some(selection(&st, &profiles))
                };
                let active_param = st.active_choice.clone();
                if has_prefs
                    && c::switch_tile(ui, pal, mig("item.prefs"), "", &mut st.include_prefs, !busy)
                {
                    st.confirm_apply = false;
                }
                if has_dns
                    && c::switch_tile(ui, pal, mig("item.dns"), "", &mut st.include_dns, !busy)
                {
                    st.confirm_apply = false;
                }
                let matches_source = get_str(&snap, "source_path") == st.path;
                if c::primary_action(ui, mig("ui.preview"), !busy && matches_source) {
                    st.confirm_apply = false;
                    send_feature(
                        "migration",
                        "preview_native",
                        None,
                        revision,
                        preview_payload(&st, &profiles),
                    );
                }
                let plan = snap.get("plan").cloned().unwrap_or(Value::Null);
                if !plan.is_null() {
                    let summary = plan.get("summary").cloned().unwrap_or(Value::Null);
                    let plan_selected: Option<Vec<String>> = plan
                        .get("selected_candidates")
                        .and_then(Value::as_array)
                        .map(|arr| {
                            arr.iter()
                                .filter_map(Value::as_str)
                                .map(str::to_owned)
                                .collect()
                        });
                    let plan_active = plan
                        .get("active_candidate")
                        .and_then(Value::as_str)
                        .map(str::to_owned);
                    let matches_flags = plan.get("include_prefs").and_then(Value::as_bool)
                        == Some(st.include_prefs)
                        && plan.get("include_dns").and_then(Value::as_bool) == Some(st.include_dns)
                        && plan_selected == selected_param
                        && plan_active == active_param;
                    if !matches_flags || !matches_source {
                        hint(ui, pal, mig("ui.plan_stale"));
                    } else {
                        let token = get_u64(&plan, "token");
                        let duplicate_names = get_u64(&summary, "duplicate_names");
                        c::card(ui, pal, |ui| {
                            heading(ui, pal, mig("ui.plan_title"));
                            hint(
                                ui,
                                pal,
                                &fmt(
                                    feature_locales::MIGRATION,
                                    "ui.plan_profiles",
                                    &[("n", &get_u64(&summary, "profiles").to_string())],
                                ),
                            );
                            hint(
                                ui,
                                pal,
                                &fmt(
                                    feature_locales::MIGRATION,
                                    "ui.plan_active",
                                    &[("n", &get_u64(&summary, "active_profiles").to_string())],
                                ),
                            );
                            let skipped = get_u64(&summary, "skipped_invalid");
                            if skipped > 0 {
                                hint(
                                    ui,
                                    pal,
                                    &fmt(
                                        feature_locales::MIGRATION,
                                        "ui.plan_skipped",
                                        &[("n", &skipped.to_string())],
                                    ),
                                );
                            }
                            if get_u64(&summary, "same_name") > 0 {
                                hint(
                                    ui,
                                    pal,
                                    &fmt(
                                        feature_locales::MIGRATION,
                                        "ui.plan_same_name",
                                        &[("n", &get_u64(&summary, "same_name").to_string())],
                                    ),
                                );
                            }
                            if duplicate_names > 0 {
                                ui.text(mig("ui.plan_duplicate_names").to_owned())
                                    .text_size(tokens::TEXT_CAPTION)
                                    .text_color(pal.warn);
                            }
                            if get_bool(&summary, "active_conflict") {
                                ui.text(mig("ui.plan_active_conflict").to_owned())
                                    .text_size(tokens::TEXT_CAPTION)
                                    .text_color(pal.warn);
                            }
                            let keys = summary
                                .get("prefs_changed_keys")
                                .and_then(Value::as_array)
                                .map(|a| {
                                    a.iter()
                                        .filter_map(Value::as_str)
                                        .map(str::to_owned)
                                        .collect::<Vec<_>>()
                                        .join(", ")
                                })
                                .unwrap_or_default();
                            if !keys.is_empty() {
                                hint(
                                    ui,
                                    pal,
                                    &fmt(
                                        feature_locales::MIGRATION,
                                        "ui.plan_prefs_changed",
                                        &[("keys", &keys)],
                                    ),
                                );
                            }
                            if get_bool(&summary, "dns_changed") {
                                hint(ui, pal, mig("ui.plan_dns_changed"));
                            }
                            c::switch_tile(
                                ui,
                                pal,
                                mig("ui.confirm_check"),
                                "",
                                &mut st.confirm_apply,
                                !busy,
                            );
                            let can_apply = !busy && st.confirm_apply && duplicate_names == 0;
                            if c::primary_action(ui, mig("ui.apply"), can_apply) {
                                st.confirm_apply = false;
                                let mut payload = json!({
                                    "token": token,
                                    "confirm": true,
                                    "include_prefs": st.include_prefs,
                                    "include_dns": st.include_dns,
                                });
                                if let Some(sel) = &selected_param {
                                    payload["selected_candidates"] = json!(sel);
                                }
                                if let Some(act) = &active_param {
                                    payload["active_candidate"] = json!(act);
                                }
                                send_feature("migration", "apply_native", None, revision, payload);
                            }
                        });
                    }
                }
            }
        });
        // Restore point (undo).
        let undo = snap.get("undo").cloned().unwrap_or(Value::Null);
        if !undo.is_null() {
            c::card(ui, pal, |ui| {
                heading(ui, pal, mig("ui.restore_points_title"));
                hint(ui, pal, mig("ui.last_apply"));
                if get_bool(&undo, "interrupted") {
                    hint(ui, pal, mig("ui.undo_interrupted"));
                }
                c::switch_tile(
                    ui,
                    pal,
                    mig("ui.undo_confirm"),
                    "",
                    &mut st.confirm_undo,
                    !busy,
                );
                if c::primary_action(ui, mig("ui.undo"), !busy && st.confirm_undo) {
                    st.confirm_undo = false;
                    send_feature(
                        "migration",
                        "undo_native",
                        None,
                        revision,
                        json!({"id": get_u64(&undo, "id")}),
                    );
                }
                c::switch_tile(
                    ui,
                    pal,
                    mig("ui.discard_confirm"),
                    "",
                    &mut st.confirm_discard,
                    !busy,
                );
                if c::danger_action(
                    ui,
                    mig("ui.discard_restore_point"),
                    !busy && st.confirm_discard,
                ) {
                    st.confirm_discard = false;
                    send_feature(
                        "migration",
                        "discard_undo",
                        None,
                        revision,
                        json!({"id": get_u64(&undo, "id")}),
                    );
                }
            });
        }
        with_state(|s| s.migration = st);
    }

    fn render_webdav(
        ui: &mut Ui<'_>,
        pal: &Palette,
        st: &mut MigrationState,
        snap: &Value,
        revision: u64,
        busy: bool,
    ) {
        if !st.dv_seeded {
            if let Some(wd) = snap.get("webdav").filter(|v| v.is_object()) {
                st.dv_endpoint = get_str(wd, "endpoint");
                st.dv_user = get_str(wd, "username");
                let remote = get_str(wd, "remote");
                st.dv_remote = if remote.is_empty() {
                    "clash-lite".into()
                } else {
                    remote
                };
                st.dv_keep = wd
                    .get("keep")
                    .and_then(Value::as_u64)
                    .unwrap_or(10)
                    .to_string();
            }
            st.dv_seeded = true;
        }
        let webdav = snap.get("webdav").cloned().unwrap_or(Value::Null);
        let has_dav = webdav.is_object();
        let has_password = get_bool(&webdav, "has_password");
        c::card(ui, pal, |ui| {
            heading(ui, pal, mig("ui.webdav_title"));
            hint(ui, pal, mig("ui.remote_hint"));
            hint(ui, pal, mig("ui.webdav_endpoint"));
            c::field(
                ui,
                pal,
                &mut st.dv_endpoint,
                "https://example.invalid/dav",
                false,
            );
            hint(ui, pal, mig("ui.webdav_user"));
            c::field(ui, pal, &mut st.dv_user, mig("ui.placeholder_user"), false);
            hint(ui, pal, mig("ui.webdav_password"));
            hint(
                ui,
                pal,
                if has_password {
                    mig("ui.webdav_password_saved")
                } else {
                    mig("ui.webdav_password_none")
                },
            );
            c::masked_field(ui, pal, &mut st.dv_password, mig("ui.placeholder_password"));
            hint(ui, pal, mig("ui.webdav_remote"));
            c::field(ui, pal, &mut st.dv_remote, "clash-lite", false);
            hint(ui, pal, mig("ui.webdav_keep"));
            c::field(ui, pal, &mut st.dv_keep, "10", false);
            c::switch_tile(
                ui,
                pal,
                mig("ui.export_links"),
                "",
                &mut st.include_links,
                !busy,
            );
            ui.row().gap(8.0).flex_wrap().items_center().children(|ui| {
                if c::primary_action(ui, mig("ui.webdav_save"), !busy) {
                    let keep: u64 = st.dv_keep.trim().parse().unwrap_or(10);
                    send_feature(
                        "migration",
                        "webdav_save",
                        None,
                        revision,
                        json!({
                            "endpoint": st.dv_endpoint,
                            "username": st.dv_user,
                            "password": st.dv_password,
                            "remote": st.dv_remote,
                            "keep": keep
                        }),
                    );
                }
                if c::action(ui, mig("ui.webdav_test"), !busy && has_dav && has_password) {
                    send_feature("migration", "webdav_test", None, revision, json!({}));
                }
                if c::action(
                    ui,
                    mig("ui.webdav_backup"),
                    !busy && has_dav && has_password,
                ) {
                    send_feature(
                        "migration",
                        "webdav_upload",
                        None,
                        revision,
                        json!({"include_links": st.include_links}),
                    );
                }
                if c::action(ui, mig("ui.webdav_list"), !busy && has_dav && has_password) {
                    send_feature("migration", "webdav_list", None, revision, json!({}));
                }
                if c::action(ui, mig("ui.webdav_clear_password"), !busy && has_password) {
                    st.confirm_webdav_clear = false;
                    send_feature(
                        "migration",
                        "webdav_forget_password",
                        None,
                        revision,
                        json!({}),
                    );
                }
                if st.confirm_webdav_clear && has_dav {
                    hint(ui, pal, mig("ui.webdav_remove_confirm"));
                    if c::action(ui, mig("ui.cancel_action"), true) {
                        st.confirm_webdav_clear = false;
                    }
                    if c::danger_action(ui, mig("ui.webdav_remove_do"), !busy) {
                        st.confirm_webdav_clear = false;
                        send_feature("migration", "webdav_clear", None, revision, json!({}));
                    }
                } else if c::danger_action(ui, mig("ui.webdav_remove"), !busy && has_dav) {
                    st.confirm_webdav_clear = true;
                }
            });
            for v in get_arr(snap, "webdav_versions").iter().take(15) {
                let name = get_str(v, "name");
                if name.is_empty() {
                    continue;
                }
                ui.row().gap(8.0).flex_wrap().items_center().children(|ui| {
                    c::muted_caption(ui, pal, &name);
                    if st.confirm_restore == name {
                        hint(ui, pal, mig("ui.webdav_restore_confirm"));
                        if c::action(ui, mig("ui.cancel_action"), true) {
                            st.confirm_restore.clear();
                        }
                        if c::action(ui, mig("ui.webdav_restore_do"), !busy) {
                            st.confirm_restore.clear();
                            send_feature(
                                "migration",
                                "webdav_restore",
                                None,
                                revision,
                                json!({"name": name, "confirm": true}),
                            );
                        }
                    } else if c::action(ui, mig("ui.webdav_restore"), !busy) {
                        st.confirm_restore = name.clone();
                    }
                });
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_cpui::CpuiApp;
    use clashlite::preferences::Page;
    use cpui_test::{Harness, Role};

    fn harness() -> Harness<CpuiApp> {
        with_state(|s| *s = FeatState::default());
        let mut app = CpuiApp::for_test();
        app.page = Page::Settings;
        // Feature editors open as shell overlays from their entry rows.
        app.drafts.open_dialog("feature-enhance");
        Harness::new(app)
    }

    fn open_tab(h: &mut Harness<CpuiApp>, tab: usize) {
        open(&mut h.app, tab);
        h.resize(1200, 900);
        h.frame();
    }

    #[test]
    fn enhance_list_and_new_merge_editor_render() {
        let mut h = harness();
        open_tab(&mut h, 0);
        h.click(Role::Button, enh("enhance.ui.new_merge"));
        assert!(h.find(Role::Button, enh("enhance.ui.save")).is_some());
        h.click(Role::Button, enh("enhance.ui.save"));
        assert!(
            h.all(Role::Label)
                .iter()
                .any(|e| e.name() == Some(enh("enhance.ui.need_name")))
        );
    }

    fn network_dialog(width: u32) -> Harness<CpuiApp> {
        let mut h = harness();
        with_state(|s| {
            s.network_fixture = Some(json!({
                "initialized": true, "draft": recommended_settings(),
                "platform":{"known_interfaces":(0..64).map(|i|format!("utun{i}")).collect::<Vec<_>>()},
                "valid": true, "can": {"save":true}
            }))
        });
        open(&mut h.app, 1);
        h.resize(width as f32, 762);
        h.frame();
        h
    }

    #[test]
    fn network_seed_pins_tun_fields_the_runtime_controls() {
        let mut draft = recommended_settings();
        draft["tun"]["stack"] = json!("system");
        draft["tun"]["auto_route"] = json!(false);
        draft["tun"]["auto_detect_interface"] = json!(false);
        draft["tun"]["interface"] = json!("utun1");
        draft["tun"]["ipv6_route"] = json!(true);
        draft["tun"]["dns_hijack"] = json!(["1.1.1.1"]);
        draft["tun"]["device"] = json!("Other");
        draft["ipv6"] = Value::Null;
        let mut st = NetworkState::default();
        seed_network(&mut st, &draft);
        let settings = network_settings(&st);
        assert_eq!(settings["tun"]["stack"], "mixed");
        assert_eq!(settings["tun"]["auto_route"], true);
        assert_eq!(settings["tun"]["auto_detect_interface"], true);
        assert_eq!(settings["tun"]["interface"], "auto");
        assert_eq!(settings["tun"]["ipv6_route"], false);
        assert_eq!(settings["tun"]["dns_hijack"], json!(["any:53"]));
        assert_eq!(settings["tun"]["device"], "ClashLite");
        assert_eq!(settings["ipv6"], true);
    }

    #[test]
    fn network_tab_renders_dns_and_tun_sections() {
        let mut h = network_dialog(860);
        assert!(h.find(Role::Label, net("tun_mtu")).is_some());
        assert!(h.find(Role::Label, net("tun_route_exclude")).is_some());
        assert!(h.find(Role::Label, net("tun_strict_route")).is_some());
        assert!(h.find(Role::Label, net("tun_stack")).is_none());
        assert!(h.find(Role::Label, net("tun_dns_hijack")).is_none());
        assert!(h.find(Role::Button, net("interface_label")).is_none());
        assert!(h.find(Role::Label, net("dns_nameserver")).is_none());
        h.click(Role::Button, net("tab_dns"));
        h.frame();
        assert!(h.find(Role::Label, net("dns_nameserver")).is_some());
        assert!(h.find(Role::Label, net("tun_mtu")).is_none());
        assert!(h.find(Role::Button, net("provenance_open")).is_some());
        h.click(Role::Button, net("tab_tun"));
        h.frame();
        assert!(h.find(Role::Label, net("tun_mtu")).is_some());
    }

    #[test]
    fn network_retired_interface_picker_stays_absent() {
        for width in [860, 390] {
            let mut h = network_dialog(width);
            assert!(h.find(Role::Button, net("interface_label")).is_none());
            assert!(!interface_picker_open());
            h.key(cpui::Key::Escape);
            h.frame();
            assert!(!h.app.drafts.dialog_open("feature-network"));
        }
    }

    #[test]
    fn migration_tab_renders_scan_and_webdav() {
        let mut h = harness();
        open_tab(&mut h, 2);
        // The panel segmented stop shares this name, so match via `all`.
        assert!(
            h.all(Role::Label)
                .iter()
                .any(|e| e.name() == Some(mig("ui.heading")))
        );
        assert!(h.find(Role::Button, mig("ui.pick_source")).is_some());
        assert!(h.find(Role::Button, mig("ui.load")).is_some());
        h.click(Role::RadioButton, mig("ui.webdav_title"));
        assert!(h.find(Role::Label, mig("ui.webdav_endpoint")).is_some());
        assert!(h.find(Role::Button, mig("ui.webdav_save")).is_some());
    }

    #[test]
    fn network_validate_accepts_recommended_and_rejects_bad_tun() {
        let ok = recommended_settings();
        assert!(
            network_validate(&ok, &[]).is_empty(),
            "{:?}",
            network_validate(&ok, &[])
        );
        let mut bad = ok.clone();
        bad["tun"]["mtu"] = json!(100);
        bad["tun"]["stack"] = json!("bogus");
        bad["tun"]["route_exclude_address"] = json!(["999.0.0.0/24", "10.0.0.0/0"]);
        bad["dns"]["nameserver"] = json!([]);
        let errs = network_validate(&bad, &[]);
        assert!(errs.len() >= 3, "{errs:?}");
    }

    #[test]
    fn network_settings_round_trips_editable_fields() {
        let mut st = NetworkState::default();
        seed_network(&mut st, &recommended_settings());
        st.mtu = "1400".into();
        st.exclude = "192.168.0.0/16\n".into();
        let v = network_settings(&st);
        assert_eq!(v["tun"]["mtu"], json!(1400));
        assert_eq!(v["tun"]["stack"], json!("mixed"));
        assert_eq!(v["tun"]["route_exclude_address"], json!(["192.168.0.0/16"]));
        assert_eq!(v["dns"]["nameserver"], json!(["system"]));
    }

    #[test]
    fn enhance_merge_and_script_definitions_validate() {
        let yaml = enhance::build_definition(
            false,
            "prepend-rules:\n  - DOMAIN-SUFFIX,example.com,DIRECT\n",
        )
        .expect("yaml merge definition");
        assert_eq!(yaml["prepend-rules"][0], "DOMAIN-SUFFIX,example.com,DIRECT");
        let js = enhance::build_definition(true, "function main(c) { return c; }")
            .expect("js script definition");
        assert_eq!(js["format"], 1);
        assert!(enhance::build_definition(false, "not: [valid").is_err());
    }
}
