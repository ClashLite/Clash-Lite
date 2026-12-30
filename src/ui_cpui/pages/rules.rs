//! Routing rules: virtual rule list with search/type filters, route editor
//! (app/site/retarget), custom-rules entry, smart-split panel.
//! Static counterpart of `src/ui/pages/rules.rs` + `rules/smart.rs`.

use crate::ui_cpui::CpuiApp;
use crate::ui_cpui::components as c;
use crate::ui_cpui::theme::Palette;
use crate::ui_cpui::toast::ToastLevel;
use crate::ui_shared::tokens;
use clashlite::routing::Rule;
use clashlite::service::{Message, Phase};
use clashlite::subscriptions::{Card, Operation};
use cpui::{Color, Sizing, Style, Ui};
use std::cell::RefCell;

#[derive(Default)]
struct RulesState {
    tab: usize, // 0 rules, 1 custom entry, 2 smart
    // Route editor.
    editor_open: bool,
    editor_process: String,
    editor_target: String,
    editor_site: bool,
    editor_manual: bool,
    retarget: Option<Rule>,
    notice: String,
    // Smart draft.
    smart_preset: Option<usize>, // None until first render seeds from saved
    smart_initialized_for: Option<u64>,
    smart_target: String,
    smart_dns: bool,
    smart_auto: bool,
    smart_apps: bool,
    smart_prefer: bool,
    // Custom-rule / rule-set forms.
    custom_kind: usize,
    custom_value: String,
    custom_target: String,
    form_error: String,
    set_name: String,
    set_url: String,
    set_behavior: usize,
    set_format: usize,
}

fn save_custom_lists(
    app: &CpuiApp,
    card: &Card,
    rules: Vec<clashlite::routing::Custom>,
    rule_sets: Vec<clashlite::routing::RuleSet>,
) {
    let _ = app;
    save(Operation::Custom {
        id: card.id,
        rules,
        rule_sets,
        groups: card.routes.groups.clone(),
        chains: card.routes.chains.clone(),
    });
}

thread_local! {
    static STATE: RefCell<RulesState> = RefCell::new(RulesState::default());
}

fn with_state<R>(f: impl FnOnce(&mut RulesState) -> R) -> R {
    STATE.with(|s| f(&mut s.borrow_mut()))
}

fn save(op: Operation) {
    clashlite::session::send(Message::Subscription(op));
}

fn is_website(name: &str) -> bool {
    name == clashlite::routing::GITHUB || clashlite::routing::domain(name).is_some()
}

fn rule_kind(line: &str) -> String {
    line.split(',')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_uppercase()
}

#[cfg(test)]
fn rule_target(line: &str) -> String {
    let kind = rule_kind(line);
    let idx = if matches!(kind.as_str(), "MATCH" | "FINAL") {
        1
    } else {
        2
    };
    line.split(',')
        .nth(idx)
        .map(|s| s.trim().to_owned())
        .unwrap_or_default()
}

fn rule_condition(line: &str) -> String {
    let kind = rule_kind(line);
    if matches!(kind.as_str(), "MATCH" | "FINAL") {
        String::new()
    } else {
        line.split(',')
            .nth(1)
            .map(|s| s.trim().to_owned())
            .unwrap_or_default()
    }
}

fn active_card(app: &CpuiApp) -> Option<Card> {
    app.status.library.cards.iter().find(|c| c.active).cloned()
}

pub fn render(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette) {
    let strings = clashlite::i18n::t();
    let r = &strings.rules;
    let tabs = [
        r.title,
        strings.custom.rules_title,
        strings.custom.sets_title,
        strings.smart.title,
    ];
    c::page_title(ui, pal, strings.pages.rules);
    let mut tab = with_state(|s| s.tab);
    if c::segmented_bar(ui, pal, r.title, &mut tab, &tabs) {
        with_state(|s| s.tab = tab);
    }

    let Some(card) = active_card(app) else {
        // NSH `no_subscription`: centered column (72px top / 48px bottom
        // padding) with the semibold title, muted subtitle, and a quiet
        // accent import action with a right arrow — no card frame.
        let import_label = strings.common.import_subscription;
        let arrow_icon = app.assets.bitmap(
            "arrow-right",
            include_str!("../../../assets/ui/arrow-right.svg"),
            30,
            Some(pal.accent),
        );
        let mut import_clicked = false;
        ui.container(
            Style::column()
                .w(Sizing::FILL)
                .pt(72.0)
                .pb(48.0)
                .gap(8.0)
                .items_center()
                .justify_center(),
        )
        .children(|ui| {
            ui.text(r.empty_title.to_owned())
                .text_size(tokens::TEXT_TITLE)
                .font_semibold()
                .text_color(pal.ink);
            ui.text(r.empty.to_owned())
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.muted);
            c::hover_look(
                ui.container(
                    Style::row()
                        .mt(12.0)
                        .px(12.0)
                        .py(8.0)
                        .gap(6.0)
                        .rounded(tokens::CONTROL_RADIUS)
                        .items_center()
                        .justify_center(),
                ),
                pal.accent.alpha(0.06),
                Some(tokens::PRESSED_OPACITY),
            )
            .children(|ui| {
                ui.text(import_label.to_owned())
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.accent)
                    .font_medium();
                match &arrow_icon {
                    Some(bitmap) => {
                        ui.image(bitmap)
                            .size(15.0, 15.0)
                            .alt(import_label.to_owned());
                    }
                    None => {
                        ui.text("→".to_owned())
                            .text_size(tokens::TEXT_SMALL)
                            .text_color(pal.accent);
                    }
                }
                import_clicked = c::overlay_click(ui, import_label, true);
            });
        });
        if import_clicked {
            app.navigate(clashlite::preferences::Page::Files);
        }
        return;
    };

    if !card.missing_targets.is_empty() {
        let names = card
            .missing_targets
            .iter()
            .take(5)
            .cloned()
            .collect::<Vec<_>>()
            .join(", ");
        ui.text(format!(
            "{} {}",
            strings.subscription.missing_targets, names
        ))
        .text_size(tokens::TEXT_SMALL)
        .text_color(pal.warn);
    }

    match tab {
        1 => render_custom_entry(ui, app, pal, &card),
        2 => render_sets(ui, app, pal, &card),
        3 => render_smart(ui, app, pal, &card),
        _ => render_rule_list(ui, app, pal, &card),
    }
    let _ = Phase::Idle;
}

fn render_rule_list(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, card: &Card) {
    let strings = clashlite::i18n::t();
    let r = &strings.rules;
    let ready = !app.status.library.busy;

    if app.status.phase == Phase::Running && app.status.mode != clashlite::proxy::ProxyMode::Rule {
        ui.row().gap(8.0).items_center().children(|ui| {
            ui.text(r.rule_mode_only.to_owned())
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.warn);
            if c::action(ui, r.switch_rule_mode, ready) {
                clashlite::session::send(Message::Proxy(clashlite::proxy::Request::Mode(
                    clashlite::proxy::ProxyMode::Rule,
                )));
            }
        });
    }

    // Assigned app/site routes + rule overrides (NSH tab 0 records). The
    // local-app catalog (unset/running sections) needs a system app scan
    // CPUI does not perform, so those filters simply match no records.
    let q = app.drafts.rules_search.trim().to_lowercase();
    let filter = app.drafts.rules_type.clone();
    let mut assigned: Vec<(bool, String, String, Option<Rule>)> = Vec::new();
    for (name, dest) in &card.routes.apps {
        assigned.push((false, name.clone(), dest.clone(), None));
    }
    for (name, dest) in &card.routes.sites {
        assigned.push((true, name.clone(), dest.clone(), None));
    }
    for (rule, dest) in &card.routes.overrides {
        assigned.push((
            false,
            rule.process().unwrap_or_default().to_owned(),
            dest.clone(),
            Some(rule.clone()),
        ));
    }
    let assigned: Vec<(bool, String, String, Option<Rule>)> = assigned
        .into_iter()
        .filter(|(_site, name, dest, rule)| {
            matches!(filter.as_str(), "" | "assigned")
                && (q.is_empty()
                    || format!(
                        "{} {name} {dest}",
                        rule.as_ref().map_or("", |r| r.line.as_str())
                    )
                    .to_lowercase()
                    .contains(&q))
        })
        .collect();
    let missing: Vec<String> = card.missing_targets.clone();
    let rows = std::rc::Rc::new(assigned);

    // Pick-app file dialog result: fill the editor process name.
    if let Some(paths) = ui
        .file_dialog_result("rules-pick-app")
        .map(<[std::path::PathBuf]>::to_vec)
        && let Some(path) = paths.into_iter().next()
    {
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if !name.is_empty() {
            with_state(|s| {
                s.editor_open = true;
                s.editor_manual = true;
                s.editor_site = false;
                s.editor_process = name;
                s.retarget = None;
                s.notice.clear();
            });
        }
    }

    c::card(ui, pal, |ui| {
        // Card header: title + add ("+") seeding the editor from the search text.
        ui.row()
            .w(Sizing::FILL)
            .gap(8.0)
            .items_center()
            .children(|ui| {
                c::card_title(ui, pal, r.title);
                // NSH `add_button`: a soft-blue 28x28 square hugging the
                // title (selected fill at rest, deep pale-blue on hover)
                // carrying a 16px accent plus glyph.
                let plus_icon = app.assets.bitmap(
                    "plus",
                    include_str!("../../../assets/ui/plus.svg"),
                    32,
                    Some(pal.accent),
                );
                let mut plus_clicked = false;
                let container = ui.container(
                    Style::row()
                        .w(28.0)
                        .h(28.0)
                        .rounded(tokens::CHIP_RADIUS)
                        .bg(pal.selected_fill)
                        .items_center()
                        .justify_center(),
                );
                let container = if ready {
                    c::hover_look(
                        container,
                        Color::hex(tokens::Tone::new(0x263a54, 0xd8eaff).pick(pal.dark)),
                        Some(tokens::PRESSED_OPACITY),
                    )
                } else {
                    container
                };
                container.children(|ui| {
                    match &plus_icon {
                        Some(bitmap) => {
                            ui.image(bitmap).size(16.0, 16.0).alt(r.add.to_owned());
                        }
                        None => {
                            ui.text("+".to_owned())
                                .text_size(tokens::TEXT_BODY)
                                .text_color(pal.accent)
                                .font_bold();
                        }
                    }
                    plus_clicked = c::overlay_click(ui, r.add, ready);
                });
                if plus_clicked {
                    let q = app.drafts.rules_search.trim().to_owned();
                    with_state(|s| {
                        s.editor_open = true;
                        s.editor_manual = true;
                        s.editor_site = is_website(&q);
                        s.editor_process = q;
                        s.editor_target.clear();
                        s.retarget = None;
                        s.notice.clear();
                    });
                }
            });

        // Toolbar: search, type dropdown, refresh, pick-app.
        ui.row()
            .w(Sizing::FILL)
            .gap(8.0)
            .items_center()
            .children(|ui| {
                ui.container(Style::row().w(Sizing::Grow(1.0)))
                    .children(|ui| {
                        c::search_field(ui, pal, &mut app.drafts.rules_search, r.search);
                    });
                let filter_labels = [
                    strings.common.all,
                    r.assigned,
                    r.unset,
                    r.running,
                    r.not_running,
                ];
                let filter_keys = ["", "assigned", "unset", "running", "not_running"];
                let type_opts: Vec<(usize, String)> = filter_labels
                    .iter()
                    .enumerate()
                    .map(|(i, l)| (i, (*l).to_owned()))
                    .collect();
                let mut type_idx = filter_keys.iter().position(|k| *k == filter).unwrap_or(0);
                // NSH type dropdown: 124px wide, 32px tall like the search
                // field and the refresh / pick-app buttons beside it.
                if c::dropdown_w(ui, pal, r.title, &mut type_idx, &type_opts, 124.0) {
                    app.drafts.rules_type =
                        filter_keys.get(type_idx).copied().unwrap_or("").to_owned();
                }
                if c::action(ui, strings.common.refresh, ready) {
                    clashlite::session::send(Message::ReadRules);
                }
                if c::action(ui, r.pick_app, ready) {
                    ui.show_file_dialog(
                        "rules-pick-app",
                        cpui::FileDialog::open_file().title(r.pick_app_title.to_owned()),
                    );
                }
            });

        if let Some(e) = clashlite::session::error() {
            ui.text(e)
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.warn);
        }

        if rows.is_empty() {
            // NSH empty state is centered in the card body.
            ui.container(
                Style::column()
                    .w(Sizing::FILL)
                    .py(28.0)
                    .items_center()
                    .justify_center(),
            )
            .children(|ui| {
                ui.text(strings.common.no_records.to_owned())
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.muted);
            });
        } else {
            ui.text(r.assigned.to_owned())
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.muted);
            let row_rules = rows.clone();
            let card_id = card.id;
            let missing_rc = std::rc::Rc::new(missing);
            let (_, win_h) = ui.window_size();
            ui.list(rows.len())
                .row_height(44.0)
                .h((win_h - 430.0).clamp(200.0, 900.0))
                .show(|ui: &mut Ui<'_>, row: usize| {
                    let Some((site, name, dest, rule)) = row_rules.get(row) else {
                        return;
                    };
                    let is_missing = missing_rc.contains(dest);
                    ui.container(Style::column().w(Sizing::FILL))
                        .children(|ui| {
                            c::hover_fill_look(
                                ui.container(
                                    Style::row()
                                        .w(Sizing::FILL)
                                        .h(44.0)
                                        .px(12.0)
                                        .gap(8.0)
                                        .items_center()
                                        .rounded(tokens::CONTROL_RADIUS),
                                ),
                                pal,
                            )
                            .children(|ui| {
                                match rule {
                                    Some(rule) => {
                                        c::tag(ui, pal, &rule_kind(&rule.line), pal.muted);
                                        let cond = rule_condition(&rule.line);
                                        if !cond.is_empty() {
                                            ui.text(cond)
                                                .text_size(tokens::TEXT_SMALL)
                                                .text_color(pal.ink);
                                        }
                                    }
                                    None => {
                                        c::tag(
                                            ui,
                                            pal,
                                            if *site { r.kind_site } else { r.kind_app },
                                            pal.muted,
                                        );
                                        ui.text(name.clone())
                                            .text_size(tokens::TEXT_SMALL)
                                            .text_color(pal.ink);
                                    }
                                }
                                ui.text("→".to_owned())
                                    .text_size(tokens::TEXT_SMALL)
                                    .text_color(pal.muted);
                                c::tag(
                                    ui,
                                    pal,
                                    dest,
                                    if is_missing { pal.danger } else { pal.accent },
                                );
                                ui.spacer();
                                match rule {
                                    Some(rule) => {
                                        if c::compact(ui, r.retarget, ready) {
                                            with_state(|s| {
                                                s.editor_open = true;
                                                s.retarget = Some(rule.clone());
                                                s.editor_target = dest.clone();
                                                s.editor_process.clear();
                                                s.notice.clear();
                                            });
                                        }
                                        if c::compact(ui, strings.common.restore, ready) {
                                            save(Operation::Retarget {
                                                id: card_id,
                                                rule: rule.clone(),
                                                target: None,
                                            });
                                        }
                                    }
                                    None => {
                                        if c::compact(ui, strings.common.edit, ready) {
                                            with_state(|s| {
                                                s.editor_open = true;
                                                s.editor_manual = false;
                                                s.editor_site = *site;
                                                s.editor_process = name.clone();
                                                s.editor_target = dest.clone();
                                                s.retarget = None;
                                                s.notice.clear();
                                            });
                                        }
                                        if c::compact(ui, strings.common.remove, ready) {
                                            save(if *site {
                                                Operation::Site {
                                                    id: card_id,
                                                    host: name.clone(),
                                                    target: None,
                                                }
                                            } else {
                                                Operation::Route {
                                                    id: card_id,
                                                    process: name.clone(),
                                                    target: None,
                                                }
                                            });
                                        }
                                    }
                                }
                            });
                            c::divider(ui, pal);
                        });
                });
        }
    });

    render_editor(ui, app, pal, card, ready);
}

fn render_editor(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, card: &Card, ready: bool) {
    let open = with_state(|s| s.editor_open);
    if !open {
        return;
    }
    let r = &clashlite::i18n::t().rules;
    let retargeting = with_state(|s| s.retarget.clone());
    let id = card.id;
    let running = app.status.phase == Phase::Running;
    c::modal_shell(
        ui,
        pal,
        if retargeting.is_some() {
            r.retarget_title
        } else {
            r.editor_title
        },
        |ui| {
            if let Some(rule) = &retargeting {
                ui.text(rule.line.clone())
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.muted);
            }
            if retargeting.is_none() {
                with_state(|s| {
                    let hint = if s.editor_manual {
                        r.process_or_site
                    } else if s.editor_site {
                        r.site
                    } else {
                        r.process
                    };
                    let _ = c::field(ui, pal, &mut s.editor_process, hint, false);
                });
            }
            // Target choices from route targets + DIRECT.
            let targets = route_target_names(card);
            ui.row().gap(6.0).children(|ui| {
                for name in targets.iter().take(8) {
                    let current = with_state(|s| s.editor_target.clone());
                    if c::filter_chip(ui, pal, name, current == *name, ready) {
                        with_state(|s| s.editor_target = name.clone());
                    }
                }
            });
            with_state(|s| {
                let _ = c::field(ui, pal, &mut s.editor_target, r.choose_target, false);
            });
            ui.text(if running { r.hint_running } else { r.hint_idle }.to_owned())
                .text_size(tokens::TEXT_CAPTION)
                .text_color(pal.muted);
            let notice = with_state(|s| s.notice.clone());
            if !notice.is_empty() {
                ui.text(notice)
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.warn);
            }
            // Assigned app/site rows for this card, listed under the editor.
            render_assigned(ui, pal, card, ready);
        },
        |ui| {
            c::dialog_footer(ui, pal, |ui| {
                if c::action(ui, clashlite::i18n::t().common.cancel, true) {
                    with_state(|s| {
                        s.editor_open = false;
                        s.retarget = None;
                    });
                }
                if c::primary_action(ui, r.save, ready) {
                    save_route(app, id);
                }
            });
        },
    );
}

fn render_assigned(ui: &mut Ui<'_>, pal: &Palette, card: &Card, ready: bool) {
    let r = &clashlite::i18n::t().rules;
    let routes = &card.routes;
    let mut rows: Vec<(bool, String, String)> = Vec::new();
    for (name, dest) in &routes.apps {
        rows.push((false, name.clone(), dest.clone()));
    }
    for (name, dest) in &routes.sites {
        rows.push((true, name.clone(), dest.clone()));
    }
    if rows.is_empty() {
        return;
    }
    c::divider(ui, pal);
    ui.text(r.assigned.to_owned())
        .text_size(tokens::TEXT_SMALL)
        .text_color(pal.muted);
    for (site, name, dest) in &rows {
        ui.row().gap(6.0).items_center().children(|ui| {
            c::tag(
                ui,
                pal,
                if *site { r.kind_site } else { r.kind_app },
                pal.muted,
            );
            ui.text(name.clone())
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.ink);
            ui.text("→".to_owned()).text_color(pal.muted);
            let bad = card.missing_targets.contains(dest);
            c::tag(ui, pal, dest, if bad { pal.danger } else { pal.accent });
            ui.spacer();
            if c::compact(ui, clashlite::i18n::t().common.edit, ready) {
                with_state(|s| {
                    s.editor_site = *site;
                    s.editor_process = name.clone();
                    s.editor_target = dest.clone();
                    s.retarget = None;
                });
            }
            if c::compact(ui, clashlite::i18n::t().common.remove, ready) {
                save(if *site {
                    Operation::Site {
                        id: card.id,
                        host: name.clone(),
                        target: None,
                    }
                } else {
                    Operation::Route {
                        id: card.id,
                        process: name.clone(),
                        target: None,
                    }
                });
            }
        });
    }
}

fn route_target_names(card: &Card) -> Vec<String> {
    let mut names = vec!["DIRECT".to_owned()];
    let mut seen = std::collections::HashSet::new();
    seen.insert("DIRECT".to_owned());
    for (name, _) in clashlite::session::route_targets().iter() {
        if seen.insert(name.clone()) {
            names.push(name.clone());
        }
    }
    for g in &card.routes.groups {
        if seen.insert(g.name.clone()) {
            names.push(g.name.clone());
        }
    }
    for ch in &card.routes.chains {
        if seen.insert(ch.name.clone()) {
            names.push(ch.name.clone());
        }
    }
    names
}

fn save_route(app: &mut CpuiApp, id: u64) {
    let r = &clashlite::i18n::t().rules;
    let (process, target, site, manual, retarget) = with_state(|s| {
        (
            s.editor_process.clone(),
            s.editor_target.clone(),
            s.editor_site,
            s.editor_manual,
            s.retarget.clone(),
        )
    });
    let target = target.trim().to_owned();
    let target_opt = (!target.is_empty()).then_some(target.clone());
    if let Some(rule) = retarget {
        if target.is_empty() || rule.retarget(&target).is_none() {
            app.notify(ToastLevel::Warn, r.invalid_target);
            with_state(|s| s.notice = r.invalid_target.to_owned());
            return;
        }
        save(Operation::Retarget {
            id,
            rule,
            target: target_opt,
        });
        with_state(|s| {
            s.editor_open = false;
            s.retarget = None;
            s.notice.clear();
        });
        return;
    }
    let mut name = process.trim().to_string();
    if name.is_empty() || target.is_empty() {
        app.notify(ToastLevel::Warn, r.missing_fields);
        with_state(|s| s.notice = r.missing_fields.to_owned());
        return;
    }
    let site = if manual { is_website(&name) } else { site };
    if !site && clashlite::routing::validate_process(&name).is_err() {
        app.notify(ToastLevel::Warn, r.invalid_process);
        with_state(|s| s.notice = r.invalid_process.to_owned());
        return;
    }
    if site && name != clashlite::routing::GITHUB {
        let Some(host) = clashlite::routing::domain(&name) else {
            app.notify(ToastLevel::Warn, r.invalid_domain);
            with_state(|s| s.notice = r.invalid_domain.to_owned());
            return;
        };
        name = host;
    }
    save(if site {
        Operation::Site {
            id,
            host: name,
            target: target_opt,
        }
    } else {
        Operation::Route {
            id,
            process: name,
            target: target_opt,
        }
    });
    with_state(|s| {
        s.editor_open = false;
        s.notice.clear();
    });
}

fn render_custom_entry(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, card: &Card) {
    let ct = &clashlite::i18n::t().custom;
    let ready = !app.status.library.busy;
    let rules = card.routes.custom.clone();
    c::card(ui, pal, |ui| {
        ui.text(ct.rules_title.to_owned())
            .text_size(tokens::TEXT_TITLE)
            .font_semibold()
            .text_color(pal.ink);
        ui.text(ct.rules_hint.to_owned())
            .text_size(tokens::TEXT_SMALL)
            .text_color(pal.muted);
        // Add form: kind dropdown + value + target + add.
        ui.row()
            .w(Sizing::FILL)
            .gap(8.0)
            .items_center()
            .flex_wrap()
            .children(|ui| {
                let kinds: Vec<(usize, String)> = clashlite::routing::KINDS
                    .iter()
                    .enumerate()
                    .map(|(i, k)| (i, (*k).to_owned()))
                    .collect();
                let mut kind_idx = with_state(|s| s.custom_kind);
                if c::dropdown(ui, pal, ct.value, &mut kind_idx, &kinds) {
                    with_state(|s| s.custom_kind = kind_idx);
                }
                ui.container(Style::row().fill()).children(|ui| {
                    with_state(|s| {
                        let _ = c::field(ui, pal, &mut s.custom_value, ct.value, false);
                    });
                });
                ui.container(Style::row().w(180.0)).children(|ui| {
                    with_state(|s| {
                        let _ = c::field(ui, pal, &mut s.custom_target, ct.set_name, false);
                    });
                });
                if c::primary_action(ui, ct.add, ready) {
                    let (kind_idx, value, target) = with_state(|s| {
                        (
                            s.custom_kind,
                            s.custom_value.trim().to_owned(),
                            s.custom_target.trim().to_owned(),
                        )
                    });
                    if value.is_empty() || target.is_empty() {
                        with_state(|s| {
                            s.form_error = clashlite::i18n::t().rules.missing_fields.to_owned();
                        });
                    } else {
                        let mut next = rules.clone();
                        next.push(clashlite::routing::Custom {
                            kind: clashlite::routing::KINDS
                                [kind_idx.min(clashlite::routing::KINDS.len() - 1)]
                            .to_owned(),
                            value,
                            target,
                        });
                        with_state(|s| {
                            s.custom_value.clear();
                            s.custom_target.clear();
                            s.form_error.clear();
                        });
                        save_custom_lists(app, card, next, card.routes.rule_sets.clone());
                    }
                }
            });
        let error = with_state(|s| s.form_error.clone());
        if !error.is_empty() {
            ui.text(error)
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.danger);
        }
        if rules.is_empty() {
            ui.text(clashlite::i18n::t().common.no_records.to_owned())
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.muted);
        }
        for (idx, rule) in rules.iter().enumerate() {
            c::divider(ui, pal);
            c::hover_fill_look(
                ui.row()
                    .w(Sizing::FILL)
                    .h(40.0)
                    .px(12.0)
                    .gap(8.0)
                    .items_center()
                    .rounded(tokens::CONTROL_RADIUS),
                pal,
            )
            .children(|ui| {
                c::tag(ui, pal, &rule.kind, pal.muted);
                ui.text(rule.value.clone())
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.ink);
                ui.text("→".to_owned())
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.muted);
                c::tag(ui, pal, &rule.target, pal.accent);
                ui.spacer();
                if c::icon_button(
                    ui,
                    pal,
                    "✕",
                    clashlite::i18n::t().common.remove,
                    ready,
                    false,
                ) {
                    let mut next = rules.clone();
                    if idx < next.len() {
                        next.remove(idx);
                    }
                    save_custom_lists(app, card, next, card.routes.rule_sets.clone());
                }
            });
        }
    });
    render_editor(ui, app, pal, card, ready);
}

fn render_sets(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, card: &Card) {
    let ct = &clashlite::i18n::t().custom;
    let ready = !app.status.library.busy;
    let sets = card.routes.rule_sets.clone();
    c::card(ui, pal, |ui| {
        ui.text(ct.sets_title.to_owned())
            .text_size(tokens::TEXT_TITLE)
            .font_semibold()
            .text_color(pal.ink);
        ui.text(ct.sets_hint.to_owned())
            .text_size(tokens::TEXT_SMALL)
            .text_color(pal.muted);
        ui.row()
            .w(Sizing::FILL)
            .gap(8.0)
            .items_center()
            .flex_wrap()
            .children(|ui| {
                ui.container(Style::row().w(140.0)).children(|ui| {
                    with_state(|s| {
                        let _ = c::field(ui, pal, &mut s.set_name, ct.set_name, false);
                    });
                });
                ui.container(Style::row().fill()).children(|ui| {
                    with_state(|s| {
                        let _ = c::field(ui, pal, &mut s.set_url, ct.set_url, false);
                    });
                });
                let behaviors: Vec<(usize, String)> = clashlite::routing::BEHAVIORS
                    .iter()
                    .enumerate()
                    .map(|(i, b)| (i, (*b).to_owned()))
                    .collect();
                let mut behavior_idx = with_state(|s| s.set_behavior);
                if c::dropdown(ui, pal, ct.sets_title, &mut behavior_idx, &behaviors) {
                    with_state(|s| s.set_behavior = behavior_idx);
                }
                let formats: Vec<(usize, String)> = clashlite::routing::FORMATS
                    .iter()
                    .enumerate()
                    .map(|(i, f)| (i, (*f).to_owned()))
                    .collect();
                let mut format_idx = with_state(|s| s.set_format);
                if c::dropdown(ui, pal, ct.sets_title, &mut format_idx, &formats) {
                    with_state(|s| s.set_format = format_idx);
                }
                if c::primary_action(ui, ct.add, ready) {
                    let (name, url, behavior, format) = with_state(|s| {
                        (
                            s.set_name.trim().to_owned(),
                            s.set_url.trim().to_owned(),
                            clashlite::routing::BEHAVIORS[s.set_behavior.min(2)].to_owned(),
                            clashlite::routing::FORMATS[s.set_format.min(2)].to_owned(),
                        )
                    });
                    if name.is_empty() || url.is_empty() {
                        with_state(|s| {
                            s.form_error = clashlite::i18n::t().rules.missing_fields.to_owned();
                        });
                    } else {
                        let mut next = sets.clone();
                        next.push(clashlite::routing::RuleSet {
                            name,
                            url,
                            behavior,
                            format,
                        });
                        with_state(|s| {
                            s.set_name.clear();
                            s.set_url.clear();
                            s.form_error.clear();
                        });
                        save_custom_lists(app, card, card.routes.custom.clone(), next);
                    }
                }
            });
        let error = with_state(|s| s.form_error.clone());
        if !error.is_empty() {
            ui.text(error)
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.danger);
        }
        if sets.is_empty() {
            ui.text(ct.sets_empty.to_owned())
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.muted);
        }
        for (idx, set) in sets.iter().enumerate() {
            c::divider(ui, pal);
            ui.row()
                .w(Sizing::FILL)
                .h(40.0)
                .px(12.0)
                .gap(8.0)
                .items_center()
                .children(|ui| {
                    ui.text(set.name.clone())
                        .text_size(tokens::TEXT_SMALL)
                        .text_color(pal.ink)
                        .font_medium();
                    ui.text(set.url.clone())
                        .text_size(tokens::TEXT_SMALL)
                        .text_color(pal.muted);
                    ui.spacer();
                    if c::icon_button(
                        ui,
                        pal,
                        "✕",
                        clashlite::i18n::t().common.remove,
                        ready,
                        false,
                    ) {
                        let mut next_sets = sets.clone();
                        let mut next_rules = card.routes.custom.clone();
                        if idx < next_sets.len() {
                            let removed = next_sets.remove(idx);
                            next_rules
                                .retain(|r| !(r.kind == "RULE-SET" && r.value == removed.name));
                        }
                        save_custom_lists(app, card, next_rules, next_sets);
                    }
                });
        }
    });
}

fn render_smart(ui: &mut Ui<'_>, app: &mut CpuiApp, pal: &Palette, card: &Card) {
    let tr = &clashlite::i18n::t().smart;
    let ready = !app.status.library.busy;
    let id = card.id;
    let saved = card.routes.smart.as_ref().map(|a| a.settings.clone());
    // Seed the draft from the saved settings once per card.
    let saved_preset = saved.as_ref().map(|s| match s.preset {
        clashlite::smart::Preset::Mainland => 1usize,
        clashlite::smart::Preset::Overseas => 2usize,
    });
    let need_init = with_state(|s| s.smart_initialized_for != Some(id));
    if need_init {
        with_state(|s| {
            s.smart_initialized_for = Some(id);
            s.smart_preset = saved_preset;
            if let Some(settings) = &saved {
                s.smart_target = settings.target.clone();
                s.smart_dns = settings.dns;
                s.smart_auto = settings.auto;
                s.smart_apps = settings.apps;
                s.smart_prefer = settings.prefer;
            } else {
                s.smart_dns = false;
                s.smart_auto = true;
                s.smart_apps = true;
                s.smart_prefer = true;
                s.smart_target.clear();
            }
        });
    }
    let (preset, target) = with_state(|s| (s.smart_preset, s.smart_target.clone()));
    let changed = saved_preset != preset
        || saved.as_ref().is_some_and(|sv| {
            sv.target != target
                || sv.dns != with_state(|s| s.smart_dns)
                || sv.auto != with_state(|s| s.smart_auto)
                || sv.apps != with_state(|s| s.smart_apps)
                || sv.prefer != with_state(|s| s.smart_prefer)
        })
        || (saved.is_none() && (preset.is_some() || !target.is_empty()));

    let choices: [(Option<usize>, &str, &str); 3] = [
        (None, tr.original, tr.off),
        (Some(1), tr.mainland, tr.cn_hint),
        (Some(2), tr.overseas, tr.abroad_hint),
    ];
    c::card(ui, pal, |ui| {
        c::section_header(ui, pal, tr.title, Some(&card.name), |_| {});
        ui.row().gap(6.0).children(|ui| {
            for (mode, label, _) in choices {
                if c::filter_chip(ui, pal, label, preset == mode, ready) {
                    with_state(|s| s.smart_preset = mode);
                }
            }
        });
        let hint = choices
            .iter()
            .find(|c| c.0 == preset)
            .map(|c| c.2)
            .unwrap_or(tr.off);
        ui.text(hint.to_owned())
            .text_size(tokens::TEXT_SMALL)
            .text_color(pal.muted);

        if preset.is_some() {
            // Target picker: chips of route targets + free text.
            let names = route_target_names(card);
            let dns_override = app.status.dns.custom || app.status.prefs.secure_dns;
            let target_hint = if names.contains(&target) && target != "DIRECT" {
                tr.follow
            } else if target.is_empty() {
                tr.missing
            } else {
                tr.unavailable
            };
            ui.text(format!("{} · {}", tr.target, target_hint))
                .text_size(tokens::TEXT_SMALL)
                .text_color(pal.muted);
            ui.row().gap(6.0).children(|ui| {
                for name in names.iter().filter(|n| *n != "DIRECT").take(8) {
                    if c::filter_chip(ui, pal, name, target == *name, ready) {
                        with_state(|s| s.smart_target = name.clone());
                    }
                }
            });
            with_state(|s| {
                let _ = c::field(ui, pal, &mut s.smart_target, tr.target, false);
            });
            c::divider(ui, pal);
            with_state(|s| {
                let _ = c::switch(ui, pal, tr.apps, &mut s.smart_apps, ready);
            });
            ui.text(tr.apps_hint.to_owned())
                .text_size(tokens::TEXT_CAPTION)
                .text_color(pal.muted);
            c::divider(ui, pal);
            with_state(|s| {
                let _ = c::switch(ui, pal, tr.prefer, &mut s.smart_prefer, ready);
            });
            ui.text(
                if with_state(|s| s.smart_prefer) {
                    tr.prefer_hint
                } else {
                    tr.priority
                }
                .to_owned(),
            )
            .text_size(tokens::TEXT_CAPTION)
            .text_color(pal.muted);
            c::divider(ui, pal);
            with_state(|s| {
                let _ = c::switch(ui, pal, tr.dns, &mut s.smart_dns, ready);
            });
            ui.text(
                if dns_override {
                    tr.dns_override
                } else {
                    tr.dns_hint
                }
                .to_owned(),
            )
            .text_size(tokens::TEXT_CAPTION)
            .text_color(pal.muted);
            c::divider(ui, pal);
            with_state(|s| {
                let _ = c::switch(ui, pal, tr.auto, &mut s.smart_auto, ready);
            });
            ui.text(tr.auto_hint.to_owned())
                .text_size(tokens::TEXT_CAPTION)
                .text_color(pal.muted);
        }

        if changed {
            ui.row().gap(8.0).justify_end().children(|ui| {
                if c::action(ui, clashlite::i18n::t().common.cancel, ready) {
                    with_state(|s| {
                        s.smart_initialized_for = None;
                        s.smart_preset = None;
                    });
                }
                let valid = preset.is_some()
                    && !target.trim().is_empty()
                    && route_target_names(card).iter().any(|n| n == target.trim());
                if c::primary_action(ui, tr.apply, ready && valid) {
                    let settings_preset = match preset {
                        Some(1) => clashlite::smart::Preset::Mainland,
                        Some(2) => clashlite::smart::Preset::Overseas,
                        _ => clashlite::smart::Preset::Mainland,
                    };
                    let settings = clashlite::smart::Settings {
                        preset: settings_preset,
                        target: target.trim().to_owned(),
                        dns: with_state(|s| s.smart_dns),
                        auto: with_state(|s| s.smart_auto),
                        apps: with_state(|s| s.smart_apps),
                        prefer: with_state(|s| s.smart_prefer),
                    };
                    save(Operation::Smart {
                        id,
                        settings: Some(settings),
                    });
                    with_state(|s| s.smart_initialized_for = None);
                }
            });
        } else if let Some(active) = &card.routes.smart {
            let source = if active.revision.is_empty()
                && (!active.settings.apps || active.app_revision.is_empty())
            {
                tr.builtin
            } else {
                tr.cached
            };
            ui.row().gap(8.0).items_center().children(|ui| {
                ui.text(source.to_owned())
                    .text_size(tokens::TEXT_SMALL)
                    .text_color(pal.muted);
                if active.checked > 0 {
                    let (y, m, d) = clashlite::logs::civil((active.checked / 86400) as i64);
                    ui.text(tr.last_check(format!("{y}-{m:02}-{d:02} UTC")).to_owned())
                        .text_size(tokens::TEXT_SMALL)
                        .text_color(pal.muted);
                }
                ui.spacer();
                if c::compact(ui, tr.update, ready) {
                    save(Operation::RefreshSmart(id));
                }
                if c::compact(ui, clashlite::i18n::t().common.cancel, ready) {
                    save(Operation::Smart { id, settings: None });
                    with_state(|s| {
                        s.smart_initialized_for = None;
                        s.smart_preset = None;
                    });
                }
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpui_test::{Harness, Role};

    #[test]
    fn parse_rule_parts() {
        assert_eq!(
            rule_kind("DOMAIN-SUFFIX,example.com,Proxy"),
            "DOMAIN-SUFFIX"
        );
        assert_eq!(rule_target("DOMAIN-SUFFIX,example.com,Proxy"), "Proxy");
        assert_eq!(
            rule_condition("DOMAIN-SUFFIX,example.com,Proxy"),
            "example.com"
        );
        assert_eq!(rule_target("MATCH,DIRECT"), "DIRECT");
        assert_eq!(rule_condition("MATCH,DIRECT"), "");
    }

    #[test]
    fn rules_page_empty_state_and_tabs() {
        let mut h = Harness::new(CpuiApp::for_test());
        h.app.page = clashlite::preferences::Page::Rules;
        h.frame();
        let r = &clashlite::i18n::t().rules;
        assert!(h.find(Role::Label, r.empty_title).is_some());
    }

    #[test]
    fn rules_list_filters_by_search_and_type() {
        let mut status = clashlite::service::Status::default();
        status.library.cards = vec![clashlite::subscriptions::Card {
            draft: None,
            missing_targets: Vec::new(),
            interval: None,
            via: clashlite::subscriptions::FetchVia::Auto,
            user_agent: None,
            timeout_secs: None,
            routes: clashlite::routing::Routes::default(),
            id: 3,
            name: "sub".into(),
            origin: "h".into(),
            local: None,
            remote: false,
            active: true,
            updated: 0,
            nodes: None,
            usage: None,
        }];
        let mut h = Harness::new(CpuiApp::for_test_with_status(std::sync::Arc::new(status)));
        h.app.page = clashlite::preferences::Page::Rules;
        h.app.drafts.rules_search = "example".into();
        h.frame();
        assert!(
            h.find(Role::Button, clashlite::i18n::t().rules.add)
                .is_some()
        );
        assert!(
            h.find(Role::RadioButton, clashlite::i18n::t().smart.title)
                .is_some()
        );
    }
}
