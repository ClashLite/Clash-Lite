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
    });
    app.drafts.open_dialog(DIALOG_KINDS[tab.min(2)]);
}

pub fn dialog_open(app: &CpuiApp) -> bool {
    DIALOG_KINDS.iter().any(|k| app.drafts.dialog_open(k))
}

pub(crate) fn interface_picker_open() -> bool {
    false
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
    seed_rev: u64,
    page: usize, // 0 DNS, 1 TUN
    advanced_open: bool,
    nameserver: String,
    fallback: String,
    enhanced_idx: usize, // 0 inherit, 1 redir-host, 2 fake-ip
    fake_range: String,
    fake_filter: String,
    default_ns: String,
    proxy_ns: String,
    direct_ns: String,
    respect_rules: bool,
    ipv6_idx: usize, // 0 inherit, 1 on, 2 off
    fb_geoip: bool,
    fb_code: String,
    fb_ipcidr: String,
    fb_domain: String,
    policy: Vec<(String, String)>,
    strict_route: bool,
    mtu: String,
    exclude: String,
}

impl Default for NetworkState {
    fn default() -> Self {
        Self::from_config(&clashlite::features::network::NetworkConfig::default())
    }
}

impl NetworkState {
    fn from_config(cfg: &clashlite::features::network::NetworkConfig) -> Self {
        Self {
            seeded: true,
            seed_rev: 0,
            page: 0,
            advanced_open: !cfg.default_nameserver.is_empty()
                || !cfg.proxy_server_nameserver.is_empty()
                || !cfg.direct_nameserver.is_empty()
                || cfg.respect_rules
                || cfg.ipv6.is_some()
                || cfg.fallback_filter != clashlite::features::network::FallbackFilter::default(),
            nameserver: cfg.nameserver.join("\n"),
            fallback: cfg.fallback.join("\n"),
            enhanced_idx: match cfg.enhanced_mode.as_str() {
                "redir-host" => 1,
                "fake-ip" => 2,
                _ => 0,
            },
            fake_range: cfg.fake_ip_range.clone(),
            fake_filter: cfg.fake_ip_filter.join("\n"),
            default_ns: cfg.default_nameserver.join("\n"),
            proxy_ns: cfg.proxy_server_nameserver.join("\n"),
            direct_ns: cfg.direct_nameserver.join("\n"),
            respect_rules: cfg.respect_rules,
            ipv6_idx: match cfg.ipv6 {
                None => 0,
                Some(true) => 1,
                Some(false) => 2,
            },
            fb_geoip: cfg.fallback_filter.geoip,
            fb_code: cfg.fallback_filter.geoip_code.clone(),
            fb_ipcidr: cfg.fallback_filter.ipcidr.join("\n"),
            fb_domain: cfg.fallback_filter.domain.join("\n"),
            policy: cfg
                .policy
                .iter()
                .map(|(p, s)| (p.clone(), s.join(", ")))
                .collect(),
            strict_route: cfg.tun.strict_route,
            mtu: cfg.tun.mtu.to_string(),
            exclude: cfg.tun.route_exclude_address.join("\n"),
        }
    }

    fn to_config(&self) -> (clashlite::features::network::NetworkConfig, bool) {
        let mtu_parsed = self.mtu.trim().parse::<u16>();
        let mtu_ok = mtu_parsed.is_ok();
        let cfg = clashlite::features::network::NetworkConfig {
            nameserver: parse_lines(&self.nameserver),
            fallback: parse_lines(&self.fallback),
            policy: self
                .policy
                .iter()
                .map(|(p, s)| {
                    let srvs = s
                        .split(',')
                        .map(str::trim)
                        .filter(|v| !v.is_empty())
                        .map(str::to_owned)
                        .collect();
                    (p.trim().to_owned(), srvs)
                })
                .collect(),
            enhanced_mode: match self.enhanced_idx {
                1 => "redir-host",
                2 => "fake-ip",
                _ => "inherit",
            }
            .into(),
            fake_ip_range: self.fake_range.trim().to_owned(),
            fake_ip_filter: parse_lines(&self.fake_filter),
            default_nameserver: parse_lines(&self.default_ns),
            proxy_server_nameserver: parse_lines(&self.proxy_ns),
            direct_nameserver: parse_lines(&self.direct_ns),
            respect_rules: self.respect_rules,
            fallback_filter: clashlite::features::network::FallbackFilter {
                geoip: self.fb_geoip,
                geoip_code: self.fb_code.trim().to_ascii_uppercase(),
                ipcidr: parse_lines(&self.fb_ipcidr),
                domain: parse_lines(&self.fb_domain),
            },
            tun: clashlite::features::network::TunConfig {
                strict_route: self.strict_route,
                mtu: mtu_parsed.unwrap_or(0),
                route_exclude_address: parse_lines(&self.exclude),
            },
            ipv6: match self.ipv6_idx {
                1 => Some(true),
                2 => Some(false),
                _ => None,
            },
        };
        (cfg, mtu_ok)
    }
}

use crate::ui_shared::network::{
    diagnostic_hint as net_diagnostic_hint, field_label as net_field_label,
};

mod network {
    use super::*;
    use clashlite::dns::TAILSCALE_ROUTE_EXCLUDES;
    use clashlite::features::network::{NetworkConfig, ValidationError, validate_config};
    use clashlite::service::Message;

    pub(super) fn render(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
        let strings = clashlite::i18n::t();
        let dns_rev = app.status.dns.revision(app.status.prefs.secure_dns);
        let baseline = NetworkConfig::from_dns(&app.status.dns);
        let mut st = with_state(|s| s.network.clone());
        if !st.seeded || st.seed_rev != dns_rev {
            let page = st.page;
            st = NetworkState::from_config(&baseline);
            st.seed_rev = dns_rev;
            st.page = page;
        }

        let (cfg, mtu_ok) = st.to_config();
        let mut errs = validate_config(&cfg);
        if !mtu_ok && !errs.iter().any(|e| e.code == "tun.mtu_range") {
            errs.push(ValidationError::new("tun.mtu_range", "tun.mtu"));
        }
        let valid = errs.is_empty();
        let dirty = cfg != baseline;

        let mut header_close = false;
        let mut footer_close = false;
        let mut apply_clicked = false;
        let mut reset_clicked = false;
        let mut discard_clicked = false;
        let mut page = st.page;

        c::overlay_panel_sized(
            ui,
            pal,
            tokens::NETWORK_DIALOG_WIDTH,
            tokens::NETWORK_DIALOG_HEIGHT,
            |ui| {
                ui.column().w(Sizing::FILL).gap(10.0).children(|ui| {
                    ui.row()
                        .w(Sizing::FILL)
                        .gap(12.0)
                        .items_center()
                        .justify_between()
                        .children(|ui| {
                            ui.column().gap(2.0).children(|ui| {
                                c::card_title(ui, pal, net("title"));
                                c::muted_caption(ui, pal, net("sim_note"));
                            });
                            ui.row().gap(8.0).items_center().children(|ui| {
                                if !valid {
                                    c::status_badge(
                                        ui,
                                        pal,
                                        net("status_invalid"),
                                        pal.danger,
                                        true,
                                    );
                                } else if dirty {
                                    c::status_badge(ui, pal, net("status_dirty"), pal.accent, true);
                                } else {
                                    c::status_badge(ui, pal, net("status_valid"), pal.mint, true);
                                }
                                if c::close_button(ui, pal, strings.common.close) {
                                    header_close = true;
                                }
                            });
                        });
                    c::segmented_bar(
                        ui,
                        pal,
                        net("title"),
                        &mut page,
                        &[net("tab_dns"), net("tab_tun")],
                    );
                });
            },
            |ui| {
                ui.column().w(Sizing::FILL).gap(12.0).children(|ui| {
                    if !errs.is_empty() {
                        c::card_tinted(ui, pal, pal.surface_alt, pal.danger, |ui| {
                            for err in errs.iter().take(4) {
                                ui.text(format!(
                                    "{} · {}",
                                    net_field_label(&err.path),
                                    net_diagnostic_hint(err.code)
                                ))
                                .text_size(tokens::TEXT_SMALL)
                                .text_color(pal.danger);
                            }
                        });
                    }
                    if st.page == 0 {
                        // ---- Basic DNS ----
                        c::card(ui, pal, |ui| {
                            c::section_header(
                                ui,
                                pal,
                                net("dns_title"),
                                Some(net("dns_hint")),
                                |_| {},
                            );
                            c::b4_row(ui, pal, net("dns_enhanced"), None, |ui| {
                                c::segmented_bar(
                                    ui,
                                    pal,
                                    net("dns_enhanced"),
                                    &mut st.enhanced_idx,
                                    &[net("source_inherit"), "Redir-Host", "Fake-IP"],
                                );
                            });
                            c::divider(ui, pal);
                            field_label(ui, pal, net("dns_nameserver"));
                            c::multiline_field(
                                ui,
                                pal,
                                &mut st.nameserver,
                                net("list_hint"),
                                3,
                                false,
                            );
                            c::divider(ui, pal);
                            field_label(ui, pal, net("dns_fallback"));
                            c::multiline_field(
                                ui,
                                pal,
                                &mut st.fallback,
                                net("list_hint"),
                                2,
                                false,
                            );
                            if st.enhanced_idx == 2 {
                                c::divider(ui, pal);
                                c::b4_row(ui, pal, net("dns_fake_ip_range"), None, |ui| {
                                    ui.container(Style::column().w(200.0)).children(|ui| {
                                        c::field(
                                            ui,
                                            pal,
                                            &mut st.fake_range,
                                            "198.18.0.1/16",
                                            false,
                                        );
                                    });
                                });
                                c::divider(ui, pal);
                                field_label(ui, pal, net("dns_fake_ip_filter"));
                                c::multiline_field(
                                    ui,
                                    pal,
                                    &mut st.fake_filter,
                                    net("list_hint"),
                                    3,
                                    false,
                                );
                            }
                        });
                        // ---- Policy ----
                        c::card(ui, pal, |ui| {
                            c::section_header(
                                ui,
                                pal,
                                net("policy_title"),
                                Some(net("policy_hint")),
                                |ui| {
                                    if c::action(ui, net("policy_add"), true) {
                                        st.policy.push((
                                            String::new(),
                                            net("policy_add_servers").to_owned(),
                                        ));
                                    }
                                },
                            );
                            if st.policy.is_empty() {
                                hint(ui, pal, net("policy_empty"));
                            } else {
                                let mut remove_at = None;
                                let mut move_up = None;
                                let mut move_down = None;
                                let total = st.policy.len();
                                for (i, (pat, srvs)) in st.policy.iter_mut().enumerate() {
                                    ui.row().w(Sizing::FILL).gap(8.0).items_center().children(
                                        |ui| {
                                            ui.container(Style::column().w(Sizing::FILL)).children(
                                                |ui| {
                                                    c::field(
                                                        ui,
                                                        pal,
                                                        pat,
                                                        net("policy_pattern"),
                                                        false,
                                                    );
                                                },
                                            );
                                            ui.container(Style::column().w(Sizing::FILL)).children(
                                                |ui| {
                                                    c::field(
                                                        ui,
                                                        pal,
                                                        srvs,
                                                        net("policy_servers"),
                                                        false,
                                                    );
                                                },
                                            );
                                            if c::compact(ui, "↑", i > 0) {
                                                move_up = Some(i);
                                            }
                                            if c::compact(ui, "↓", i + 1 < total) {
                                                move_down = Some(i);
                                            }
                                            if c::compact(ui, "×", true) {
                                                remove_at = Some(i);
                                            }
                                        },
                                    );
                                }
                                if let Some(i) = move_up {
                                    st.policy.swap(i - 1, i);
                                } else if let Some(i) = move_down {
                                    st.policy.swap(i, i + 1);
                                } else if let Some(i) = remove_at {
                                    st.policy.remove(i);
                                }
                            }
                        });
                        // ---- Advanced (collapsible) ----
                        c::card(ui, pal, |ui| {
                            c::section_header(
                                ui,
                                pal,
                                net("sim_badge"),
                                Some(net("fb_title")),
                                |ui| {
                                    if c::compact(
                                        ui,
                                        if st.advanced_open { "▴" } else { "▾" },
                                        true,
                                    ) {
                                        st.advanced_open = !st.advanced_open;
                                    }
                                },
                            );
                            if st.advanced_open {
                                c::divider(ui, pal);
                                for (k, val) in [
                                    ("dns_default", &mut st.default_ns),
                                    ("dns_proxy", &mut st.proxy_ns),
                                    ("dns_direct", &mut st.direct_ns),
                                ] {
                                    field_label(ui, pal, net(k));
                                    c::multiline_field(ui, pal, val, net("list_hint"), 2, false);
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
                                c::b4_row(ui, pal, net("dns_ipv6"), None, |ui| {
                                    c::segmented_bar(
                                        ui,
                                        pal,
                                        net("dns_ipv6"),
                                        &mut st.ipv6_idx,
                                        &[net("source_inherit"), "On", "Off"],
                                    );
                                });
                                c::divider(ui, pal);
                                c::switch_tile(
                                    ui,
                                    pal,
                                    net("fb_geoip"),
                                    "",
                                    &mut st.fb_geoip,
                                    true,
                                );
                                c::b4_row(ui, pal, net("fb_code"), None, |ui| {
                                    ui.container(Style::column().w(120.0)).children(|ui| {
                                        c::field(ui, pal, &mut st.fb_code, "CN", false);
                                    });
                                });
                                field_label(ui, pal, net("fb_ipcidr"));
                                c::multiline_field(
                                    ui,
                                    pal,
                                    &mut st.fb_ipcidr,
                                    net("list_hint"),
                                    2,
                                    false,
                                );
                                field_label(ui, pal, net("fb_domain"));
                                c::multiline_field(
                                    ui,
                                    pal,
                                    &mut st.fb_domain,
                                    net("list_hint"),
                                    2,
                                    false,
                                );
                            }
                        });
                    } else {
                        // ---- TUN ----
                        c::card_tinted(ui, pal, pal.surface_alt, pal.edge, |ui| {
                            hint(ui, pal, net("tun_hint"));
                        });
                        c::card(ui, pal, |ui| {
                            c::section_header(ui, pal, net("tun_title"), None, |_| {});
                            c::switch_tile(
                                ui,
                                pal,
                                net("tun_strict_route"),
                                "",
                                &mut st.strict_route,
                                true,
                            );
                            c::divider(ui, pal);
                            c::b4_row(ui, pal, net("tun_mtu"), Some("576 – 65535"), |ui| {
                                ui.container(Style::column().w(140.0)).children(|ui| {
                                    c::field(ui, pal, &mut st.mtu, "1500", false);
                                });
                            });
                            c::divider(ui, pal);
                            ui.row()
                                .w(Sizing::FILL)
                                .items_center()
                                .justify_between()
                                .children(|ui| {
                                    field_label(ui, pal, net("tun_route_exclude"));
                                    if c::compact(ui, "+ Tailscale", true) {
                                        let mut items = parse_lines(&st.exclude);
                                        for cidr in TAILSCALE_ROUTE_EXCLUDES {
                                            if !items.iter().any(|x| x.eq_ignore_ascii_case(cidr)) {
                                                items.push(cidr.to_owned());
                                            }
                                        }
                                        st.exclude = items.join("\n");
                                    }
                                });
                            c::multiline_field(
                                ui,
                                pal,
                                &mut st.exclude,
                                net("list_hint"),
                                3,
                                false,
                            );
                        });
                    }
                });
            },
            |ui| {
                ui.row()
                    .w(Sizing::FILL)
                    .gap(8.0)
                    .items_center()
                    .justify_between()
                    .children(|ui| {
                        ui.row().gap(8.0).items_center().children(|ui| {
                            if c::action(ui, net("action_reset"), true) {
                                reset_clicked = true;
                            }
                            if dirty && c::action(ui, net("action_discard"), true) {
                                discard_clicked = true;
                            }
                        });
                        ui.row().gap(8.0).items_center().children(|ui| {
                            if c::action(ui, strings.common.cancel, true) {
                                footer_close = true;
                            }
                            if c::primary_action(ui, net("action_apply"), valid) {
                                apply_clicked = true;
                            }
                        });
                    });
            },
        );

        st.page = page;
        let mut close_clicked = header_close || footer_close;

        if reset_clicked {
            let page = st.page;
            st = NetworkState::from_config(&NetworkConfig::default());
            st.seed_rev = dns_rev;
            st.page = page;
        } else if discard_clicked {
            let page = st.page;
            st = NetworkState::from_config(&baseline);
            st.seed_rev = dns_rev;
            st.page = page;
        } else if apply_clicked && valid {
            let (final_cfg, _) = st.to_config();
            if let Ok(next_dns) = final_cfg.into_dns(&app.status.dns) {
                clashlite::session::send(Message::Dns(next_dns));
                app.notify(
                    crate::ui_cpui::toast::ToastLevel::Success,
                    net("native_saved"),
                );
                close_clicked = true;
            }
        }
        with_state(|s| s.network = st);
        if close_clicked {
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
        open(&mut h.app, 1);
        h.resize(width as f32, 762);
        h.frame();
        h
    }

    #[test]
    fn network_tab_renders_dns_and_tun_sections() {
        let mut h = network_dialog(860);
        assert!(h.find(Role::Label, net("dns_nameserver")).is_some());
        assert!(h.find(Role::Label, net("tun_mtu")).is_none());
        h.click(Role::RadioButton, net("tab_tun"));
        h.frame();
        assert!(h.find(Role::Label, net("tun_mtu")).is_some());
        assert!(h.find(Role::Label, net("tun_route_exclude")).is_some());
        assert!(h.find(Role::Label, net("tun_strict_route")).is_some());
        assert!(h.find(Role::Label, net("tun_stack")).is_none());
        assert!(h.find(Role::Label, net("tun_dns_hijack")).is_none());
    }

    #[test]
    fn network_escape_closes_dialog() {
        for width in [860, 390] {
            let mut h = network_dialog(width);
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
    fn network_state_round_trips_editable_fields() {
        let st = NetworkState {
            mtu: "1400".into(),
            exclude: "192.168.0.0/16\n".into(),
            ..Default::default()
        };
        let (cfg, mtu_ok) = st.to_config();
        assert!(mtu_ok);
        assert_eq!(cfg.tun.mtu, 1400);
        assert_eq!(cfg.tun.route_exclude_address, vec!["192.168.0.0/16"]);
        assert_eq!(cfg.nameserver, vec!["system"]);
        assert!(clashlite::features::network::validate_config(&cfg).is_empty());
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
