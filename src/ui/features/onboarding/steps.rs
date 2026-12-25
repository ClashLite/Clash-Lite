//! Onboarding step views. Every control only emits a typed intent via `dispatch`.

use super::i18n::{tr, trf};
use super::labels::{
    bounded, category_key, diag_title, diagnostic_section, enables_configuration, input_problem,
    kind_key, loopback_key, phase_key, url_problem,
};
use super::{
    CATEGORIES, KINDS, ViewState, dispatch, footer, simple_button, spawn_dialog, title_line,
};
use crate::ui::components::{
    BTN_H, CONTROL_RADIUS, TEXT_BODY, TEXT_CAPTION, TEXT_CAPTION as CAPTION, TEXT_SMALL,
    TEXT_TITLE, accent, action, card, card_tinted, control, danger_color, edge, ink, mint, muted,
    segment_button, selected_edge, selected_fill, tag, task_action, warn_color,
};
use clashlite::features::onboarding::{
    Category, ChoiceView, RecoveryKind, Snapshot, SourceKind, TxStatus,
};
use nsh_base::input;
use nsh_core::prelude::*;
use serde_json::json;

pub(super) fn welcome_view() -> AnyElement {
    let content = card(
        view()
            .flex_col()
            .gap_2()
            .w_full()
            .min_w(px(0.))
            .child(
                text(tr("welcome.title"))
                    .text_size(px(TEXT_TITLE))
                    .text_color(ink())
                    .font_weight(FontWeight::MEDIUM),
            )
            .child(
                text(tr("welcome.body"))
                    .text_size(px(TEXT_BODY))
                    .text_color(muted()),
            )
            .child(
                text(tr("welcome.skip_hint"))
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
            ),
    )
    .test_id("onboarding-welcome")
    .into_element();
    let actions = footer(vec![
        simple_button(
            &tr("welcome.skip"),
            "onboarding-skip",
            true,
            false,
            "skip",
            json!({}),
        ),
        simple_button(
            &tr("welcome.start"),
            "onboarding-begin",
            true,
            true,
            "begin",
            json!({}),
        ),
    ]);
    view()
        .flex_col()
        .gap_3()
        .w_full()
        .min_w(px(0.))
        .child(content)
        .child(actions)
        .into_element()
}

pub(super) fn skipped_view() -> AnyElement {
    card(
        view()
            .flex_col()
            .gap_2()
            .w_full()
            .min_w(px(0.))
            .child(
                text(tr("skipped.title"))
                    .text_size(px(TEXT_TITLE))
                    .text_color(ink())
                    .font_weight(FontWeight::MEDIUM),
            )
            .child(
                text(tr("skipped.body"))
                    .text_size(px(TEXT_BODY))
                    .text_color(muted()),
            )
            .child(
                text(tr("skipped.note"))
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
            )
            .child(view().pt_2().child(simple_button(
                &tr("skipped.begin"),
                "onboarding-begin",
                true,
                false,
                "begin",
                json!({}),
            ))),
    )
    .test_id("onboarding-skipped")
    .into_element()
}

pub(super) fn empty_view() -> AnyElement {
    card(
        view()
            .flex_col()
            .gap_2()
            .w_full()
            .min_w(px(0.))
            .child(
                text(tr("errors.generic"))
                    .text_size(px(TEXT_BODY))
                    .text_color(muted()),
            )
            .child(simple_button(
                &tr("welcome.start"),
                "onboarding-begin",
                true,
                true,
                "begin",
                json!({}),
            )),
    )
    .test_id("onboarding-empty")
    .into_element()
}

pub(super) fn cancel_pending_view() -> AnyElement {
    card(
        view().child(
            text(tr("errors.generic"))
                .text_size(px(TEXT_BODY))
                .text_color(muted()),
        ),
    )
    .test_id("onboarding-cancel-pending")
    .into_element()
}

pub(super) fn source_view(snapshot: &Snapshot, ui: ViewState) -> AnyElement {
    let active = if ui.source_touched.get() {
        ui.source.get()
    } else {
        snapshot.source.unwrap_or_else(|| ui.source.get())
    };
    let busy = snapshot.busy;
    let mut card_body = view()
        .flex_col()
        .gap_3()
        .w_full()
        .min_w(px(0.))
        .child(
            text(tr("source.title"))
                .text_size(px(TEXT_TITLE))
                .text_color(ink())
                .font_weight(FontWeight::MEDIUM),
        )
        .child(
            text(tr("source.description"))
                .text_size(px(TEXT_SMALL))
                .text_color(muted()),
        )
        .child(
            text(tr("source.choose_kind"))
                .text_size(px(TEXT_SMALL))
                .text_color(ink()),
        )
        .child({
            let mut kinds = view().flex_row().flex_wrap().items_center().gap_2();
            for kind in KINDS {
                let label = tr(&format!("kinds.{}", kind_key(kind)));
                let pressed = kind;
                let enabled = !busy;
                kinds = kinds.child(
                    segment_button(&label, active == kind, enabled, move || {
                        ui.source.set(pressed);
                        ui.source_touched.set(true);
                        ui.copy_status.set(String::new());
                    })
                    .test_id(&format!("onboarding-source-kind-{}", kind_key(kind)))
                    .accessibility_label(label),
                );
            }
            kinds
        });
    if active == SourceKind::Url {
        // URL download belongs to the subscription/profile engine. Keep the link
        // in this guide so the user can paste the same value in Subscriptions
        // instead of retyping it, and never leave a Continue button that cannot run.
        card_body = card_body.child(
            card_tinted(
                selected_fill(),
                selected_edge(),
                text(tr("source.url_guide"))
                    .text_size(px(TEXT_SMALL))
                    .text_color(ink()),
            )
            .test_id("onboarding-url-guide"),
        );
        card_body = card_body
            .child(
                text(tr("source.url_input_label"))
                    .text_size(px(TEXT_SMALL))
                    .text_color(ink()),
            )
            .child(
                input()
                    .test_id("onboarding-url-input")
                    .label(tr("source.url_input_label"))
                    .value(move || ui.input.get())
                    .on_change(move |v: &str| ui.input.set(v.to_owned()))
                    .placeholder(tr("source.url_placeholder"))
                    .flex_1()
                    .w_full()
                    .min_w(px(0.))
                    .h(px(BTN_H))
                    .rounded(px(CONTROL_RADIUS))
                    .border_1()
                    .border_color(edge())
                    .bg(control())
                    .px_3(),
            )
            .child(
                text(tr("source.url_copy_help"))
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
            )
            .child(
                action(&tr("source.copy_url"), !busy, move || {
                    let value = ui.input.get();
                    let text = value.trim().to_string();
                    if let Some(problem) = url_problem(&text) {
                        ui.copy_status.set(problem);
                        return;
                    }
                    ui.copy_status.set(String::new());
                    spawn_dialog(async move {
                        let result = nsh_core::element::set_clipboard_text(text).await;
                        ui.copy_status.set(
                            if matches!(result, nsh_core::element::ClipboardWrite::Failed) {
                                tr("source.copy_failed")
                            } else {
                                tr("source.copied")
                            },
                        );
                    });
                })
                .test_id("onboarding-copy-url"),
            )
            .child(
                text(move || ui.copy_status.get())
                    .test_id("onboarding-copy-status")
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
            );
    }
    let needs_picker = active.needs_input() && active != SourceKind::Url;
    let pick_file = matches!(
        active,
        SourceKind::VergeRev
            | SourceKind::FlClash
            | SourceKind::LiteBackup
            | SourceKind::GenericYaml
    );
    let pick_folder = matches!(
        active,
        SourceKind::VergeRev | SourceKind::FlClash | SourceKind::LiteBackup | SourceKind::Folder
    );
    if needs_picker {
        // The input keeps its node while typing. Only the validation line and
        // footer below are a dynamic region that reads ui.input; rebuilding the
        // input on every character would drop focus and lose the pending edits.
        card_body = card_body.child(
            view()
                .flex_col()
                .gap_1()
                .w_full()
                .min_w(px(0.))
                .child(
                    text(tr("source.input_label"))
                        .text_size(px(TEXT_SMALL))
                        .text_color(ink()),
                )
                .child(
                    input()
                        .test_id("onboarding-source-input")
                        .label(tr("source.input_label"))
                        .value(move || ui.input.get())
                        .on_change(move |v: &str| ui.input.set(v.to_owned()))
                        .placeholder(tr("source.input_placeholder"))
                        .flex_1()
                        .w_full()
                        .min_w(px(0.))
                        .h(px(BTN_H))
                        .rounded(px(CONTROL_RADIUS))
                        .border_1()
                        .border_color(edge())
                        .bg(control())
                        .px_3(),
                )
                .child(
                    text(tr("source.input_help"))
                        .text_size(px(TEXT_CAPTION))
                        .text_color(muted()),
                ),
        );
        if pick_file || pick_folder {
            let mut pickers = view().flex_row().flex_wrap().items_center().gap_2();
            if pick_file {
                pickers = pickers.child(
                    action(&tr("source.pick_file"), !busy, move || {
                        spawn_dialog(async move {
                            if let Ok(Some(path)) = file_dialog()
                                .title(tr("source.pick_file"))
                                .open_file()
                                .await
                            {
                                ui.input.set(path.to_string_lossy().into_owned());
                            }
                        });
                    })
                    .test_id("onboarding-pick-file"),
                );
            }
            if pick_folder {
                pickers = pickers.child(
                    action(&tr("source.pick_folder"), !busy, move || {
                        spawn_dialog(async move {
                            if let Ok(Some(path)) = file_dialog()
                                .title(tr("source.pick_folder"))
                                .open_folder()
                                .await
                            {
                                ui.input.set(path.to_string_lossy().into_owned());
                            }
                        });
                    })
                    .test_id("onboarding-pick-folder"),
                );
            }
            card_body = card_body.child(pickers);
        }
    }
    let tail = dynamic(move || {
        let value = if active.needs_input() {
            ui.input.get()
        } else {
            String::new()
        };
        let problem = if active == SourceKind::Url {
            url_problem(&value)
        } else {
            active
                .needs_input()
                .then(|| input_problem(&value))
                .flatten()
        };
        let mut region = view().flex_col().gap_2().w_full().min_w(px(0.));
        if active.needs_input() {
            region = region.child(
                text(problem.clone().unwrap_or_default())
                    .text_size(px(TEXT_CAPTION))
                    .text_color(if problem.is_some() {
                        danger_color()
                    } else {
                        muted()
                    }),
            );
        }
        let payload = json!({"source": active, "input": value});
        let buttons = vec![
            simple_button(
                &tr("common.back"),
                "onboarding-back",
                !busy,
                false,
                "back",
                json!({}),
            ),
            simple_button(
                &tr("common.skip"),
                "onboarding-skip",
                !busy,
                false,
                "skip",
                json!({}),
            ),
            simple_button(
                &tr("source.continue"),
                "onboarding-continue",
                problem.is_none() && !busy,
                true,
                "choose_source",
                payload,
            ),
        ];
        let actions = footer(buttons);
        region.child(actions).into_element()
    });
    view()
        .flex_col()
        .gap_3()
        .w_full()
        .min_w(px(0.))
        .child(card(card_body).test_id("onboarding-source"))
        .child(tail)
        .into_element()
}

pub(super) fn toggle_style(
    mut b: nsh_base::ButtonElement,
    selected: bool,
    enabled: bool,
) -> nsh_base::ButtonElement {
    if selected {
        b = b
            .bg(selected_fill())
            .border_color(selected_edge())
            .text_color(ink());
    }
    if !enabled && !selected {
        b = b.opacity(0.55);
    }
    b
}

pub(super) fn select_choices(
    choices: &[ChoiceView],
    busy: bool,
    needle: &str,
    category: Option<Category>,
) -> AnyElement {
    let visible: Vec<&ChoiceView> = choices
        .iter()
        .filter(|c| {
            category.is_none_or(|cat| c.category == cat)
                && (needle.is_empty() || {
                    let text = format!("{} {} {}", c.label, c.detail, c.id).to_lowercase();
                    text.contains(needle)
                })
        })
        .collect();
    if visible.is_empty() {
        return text(tr("select.empty"))
            .text_size(px(TEXT_BODY))
            .text_color(muted())
            .into_element();
    }
    let mut rows = view().flex_col().gap_3().w_full().min_w(px(0.));
    for c in visible {
        let mut row = view().flex_col().gap_1().w_full().min_w(px(0.)).child({
            let label = c.label.clone();
            let allowed = !busy && (c.enabled || c.selected);
            let choice_id = c.id.clone();
            let selected = c.selected;
            let accessible = if selected {
                trf("select.remove", &[("label", &label)])
            } else {
                trf("select.add", &[("label", &label)])
            };
            let press_id = choice_id.clone();
            let b = segment_button(&label, selected, allowed, move || {
                dispatch(
                    "set_selection",
                    json!({"id": press_id, "selected": !selected}),
                );
            });
            toggle_style(b, selected, allowed)
                .test_id(&format!("onboarding-choice-{choice_id}"))
                .accessibility_label(accessible)
        });
        if !c.detail.is_empty() {
            row = row.child(
                text(bounded(&c.detail, 800))
                    .text_size(px(TEXT_SMALL))
                    .text_color(muted()),
            );
        }
        let mut meta = view()
            .flex_row()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(
                text(tr(&format!("categories.{}", category_key(c.category))))
                    .text_size(px(TEXT_CAPTION))
                    .text_color(accent()),
            )
            .child(
                text(if c.selected {
                    tr("select.selected")
                } else {
                    tr("select.not_selected")
                })
                .text_size(px(TEXT_CAPTION))
                .text_color(muted()),
            );
        if c.danger {
            meta = meta.child(tag(
                &trf("select.danger", &[("label", &c.label)]),
                warn_color(),
            ));
        }
        row = row.child(meta);
        if !c.requires.is_empty() {
            let names = c
                .requires
                .iter()
                .map(|id| {
                    choices
                        .iter()
                        .find(|x| &x.id == id)
                        .map(|x| x.label.clone())
                        .unwrap_or_else(|| id.clone())
                })
                .collect::<Vec<_>>()
                .join(", ");
            row = row.child(
                text(trf("select.requires", &[("names", &names)]))
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
            );
        }
        if !c.enabled && !c.selected {
            row = row.child(
                text(tr("select.unavailable"))
                    .text_size(px(TEXT_CAPTION))
                    .text_color(muted()),
            );
        }
        rows = rows.child(card(row).test_id(&format!("onboarding-choice-card-{}", c.id)));
    }
    rows.into_element()
}

pub(super) fn select_view(snapshot: &Snapshot, ui: ViewState) -> AnyElement {
    let category = ui.category.get();
    let busy = snapshot.busy;
    let selected_count = snapshot.choices.iter().filter(|c| c.selected).count();
    let mut body = view()
        .flex_col()
        .gap_3()
        .w_full()
        .min_w(px(0.))
        .child(title_line(
            tr("select.title"),
            Some(trf(
                "select.subtitle",
                &[("name", snapshot.candidate_name.as_deref().unwrap_or("—"))],
            )),
        ));
    if let Some(revision) = snapshot.candidate_revision {
        body = body.child(
            text(trf(
                "select.revision",
                &[("revision", &revision.to_string())],
            ))
            .text_size(px(TEXT_CAPTION))
            .text_color(muted()),
        );
    }
    if snapshot.snapshot_only {
        body = body.child(
            text(tr("select.snapshot_only"))
                .text_size(px(TEXT_SMALL))
                .text_color(warn_color()),
        );
    }
    body = body.child(
        text(trf(
            "select.count",
            &[
                ("selected", &selected_count.to_string()),
                ("total", &snapshot.choices.len().to_string()),
            ],
        ))
        .text_size(px(TEXT_SMALL))
        .text_color(muted()),
    );
    if !snapshot.candidate_diagnostics.is_empty() {
        body = body.child(diagnostic_section(
            "candidate",
            &tr("select.diagnostics"),
            &snapshot.candidate_diagnostics,
            ui,
        ));
    }
    body = body.child(
        view()
            .flex_col()
            .gap_1()
            .child(
                text(tr("select.filter_label"))
                    .text_size(px(TEXT_SMALL))
                    .text_color(ink()),
            )
            .child(
                input()
                    .test_id("onboarding-filter")
                    .label(tr("select.filter_label"))
                    .value(move || ui.filter.get())
                    .on_change(move |v: &str| ui.filter.set(v.to_owned()))
                    .placeholder(tr("select.filter_placeholder"))
                    .flex_1()
                    .w_full()
                    .min_w(px(0.))
                    .h(px(BTN_H))
                    .rounded(px(CONTROL_RADIUS))
                    .border_1()
                    .border_color(edge())
                    .bg(control())
                    .px_3(),
            ),
    );
    let mut cats = view().flex_row().flex_wrap().items_center().gap_2();
    cats = cats.child(
        segment_button(
            &tr("select.all_categories"),
            category.is_none(),
            true,
            move || ui.category.set(None),
        )
        .test_id("onboarding-category-all"),
    );
    for c in CATEGORIES {
        let label = tr(&format!("categories.{}", category_key(c)));
        let ui_copy = ui;
        cats = cats.child(
            segment_button(&label, category == Some(c), true, move || {
                ui_copy.category.set(Some(c))
            })
            .test_id(&format!("onboarding-category-{}", category_key(c)))
            .accessibility_label(label),
        );
    }
    body = body.child(cats);
    if snapshot.choices.is_empty() {
        body = body.child(
            text(tr("select.empty_source"))
                .text_size(px(TEXT_BODY))
                .text_color(muted()),
        );
    } else {
        // Keystrokes only invalidate this list region. The filter input itself
        // stays mounted so focus and the in-progress composition are retained.
        let choices = snapshot.choices.clone();
        body = body.child(dynamic(move || {
            let needle = ui.filter.get().trim().to_lowercase();
            select_choices(&choices, busy, &needle, ui.category.get())
        }));
    }
    let actions = footer(vec![
        simple_button(
            &tr("select.back"),
            "onboarding-back",
            !busy,
            false,
            "back",
            json!({}),
        ),
        simple_button(
            &tr("select.skip"),
            "onboarding-skip",
            !busy,
            false,
            "skip",
            json!({}),
        ),
        simple_button(
            &tr("select.review"),
            "onboarding-review",
            !busy,
            true,
            "review",
            json!({}),
        ),
    ]);
    body = body.child(actions);
    body.into_element()
}

pub(super) fn review_view(snapshot: &Snapshot, ui: ViewState) -> AnyElement {
    let mut body = view()
        .flex_col()
        .gap_3()
        .w_full()
        .min_w(px(0.))
        .child(title_line(tr("review.title"), Some(tr("review.intro"))));
    let review = snapshot.review.clone();
    let Some(review) = review else {
        return body
            .child(
                text(tr("errors.generic"))
                    .text_size(px(TEXT_BODY))
                    .text_color(muted()),
            )
            .into_element();
    };
    let mut summary = view().flex_col().gap_1().w_full().min_w(px(0.)).child(
        text(tr("review.summary"))
            .text_size(px(TEXT_SMALL))
            .text_color(ink())
            .font_weight(FontWeight::MEDIUM),
    );
    for row in &review.rows {
        let label = tr(&format!("categories.{}", category_key(row.category)));
        let line = format!(
            "{label} · {}",
            trf(
                "review.available",
                &[
                    ("selected", &row.selected.to_string()),
                    ("total", &row.total.to_string())
                ]
            )
        );
        summary = summary.child(text(line).text_size(px(TEXT_SMALL)).text_color(muted()));
    }
    if review.rows.is_empty() {
        summary = summary.child(
            text(trf(
                "review.selected_count",
                &[("selected", &snapshot.selected.to_string())],
            ))
            .text_size(px(TEXT_SMALL))
            .text_color(muted()),
        );
    }
    body = body.child(card(summary));
    let mut status_row = view()
        .flex_row()
        .flex_wrap()
        .items_center()
        .gap_2()
        .child(tag(
            tr(if review.ready {
                "review.ready"
            } else {
                "review.not_ready"
            }),
            if review.ready { mint() } else { warn_color() },
        ));
    if !review.ready {
        status_row = status_row.child(
            text(tr("review.not_ready"))
                .text_size(px(TEXT_CAPTION))
                .text_color(muted()),
        );
    }
    body = body.child(status_row);
    body = body.child(
        text(trf("review.digest", &[("digest", &review.digest)]))
            .text_size(px(CAPTION))
            .text_color(muted()),
    );
    body = body.child(diagnostic_section(
        "blockers",
        &tr("review.blockers"),
        &review.blockers,
        ui,
    ));
    body = body.child(diagnostic_section(
        "warnings",
        &tr("review.warnings"),
        &review.warnings,
        ui,
    ));
    let digest = review.digest.clone();
    let actions = footer(vec![
        simple_button(
            &tr("common.back"),
            "onboarding-back",
            !snapshot.busy,
            false,
            "back",
            json!({}),
        ),
        simple_button(
            &tr("common.skip"),
            "onboarding-skip",
            !snapshot.busy,
            false,
            "skip",
            json!({}),
        ),
        simple_button(
            &tr("review.validate"),
            "onboarding-validate",
            review.ready && !snapshot.busy,
            true,
            "validate",
            json!({"digest": digest}),
        ),
    ]);
    body = body.child(actions);
    body.into_element()
}

pub(super) fn validate_view(snapshot: &Snapshot, ui: ViewState) -> AnyElement {
    let mut body = view()
        .flex_col()
        .gap_3()
        .w_full()
        .min_w(px(0.))
        .child(title_line(tr("validate.title"), Some(tr("validate.intro"))));
    let Some(validation) = snapshot.validation.clone() else {
        return body
            .child(
                text(tr("errors.generic"))
                    .text_size(px(TEXT_BODY))
                    .text_color(muted()),
            )
            .into_element();
    };
    let state_label = if validation.running {
        tr("validate.running")
    } else if validation.passed {
        tr("validate.passed")
    } else {
        tr("validate.failed")
    };
    let mut status = view().flex_col().gap_2().w_full().min_w(px(0.)).child(
        text(state_label)
            .text_size(px(TEXT_BODY))
            .text_color(if validation.passed {
                mint()
            } else if validation.running {
                accent()
            } else {
                danger_color()
            })
            .font_weight(FontWeight::MEDIUM),
    );
    let progress = match validation.total {
        Some(total) => trf(
            "validate.progress",
            &[
                ("checked", &validation.checked.to_string()),
                ("total", &total.to_string()),
            ],
        ),
        None => trf(
            "validate.progress_unknown",
            &[("checked", &validation.checked.to_string())],
        ),
    };
    status = status.child(text(progress).text_size(px(TEXT_SMALL)).text_color(muted()));
    status = status.child(
        text(trf(
            "validate.loopback",
            &[(
                "status",
                &tr(&format!("loopback.{}", loopback_key(validation.loopback))),
            )],
        ))
        .text_size(px(TEXT_SMALL))
        .text_color(muted()),
    );
    if validation.running {
        status = status.child(
            text(tr("validate.cancel_hint"))
                .text_size(px(TEXT_CAPTION))
                .text_color(muted()),
        );
    }
    body = body.child(card(status));
    if !validation.phases.is_empty() {
        let mut phases = view().flex_col().gap_1().w_full().min_w(px(0.)).child(
            text(tr("validate.phases"))
                .text_size(px(TEXT_SMALL))
                .text_color(ink())
                .font_weight(FontWeight::MEDIUM),
        );
        for phase in validation.phases.iter().take(32) {
            let mut line = tr(&format!("phases.{}", phase_key(phase.phase)));
            if phase.checked > 0 {
                line.push_str(&format!(" · {}", phase.checked));
            }
            phases = phases.child(text(line).text_size(px(TEXT_CAPTION)).text_color(muted()));
        }
        body = body.child(card(phases));
    }
    if validation.diagnostics.is_empty() && !validation.running && !validation.passed {
        body = body.child(
            text(tr("validate.no_diagnostics"))
                .text_size(px(TEXT_SMALL))
                .text_color(muted()),
        );
    } else if !validation.diagnostics.is_empty() {
        body = body.child(diagnostic_section(
            "validation",
            &tr("validate.diagnostics"),
            &validation.diagnostics,
            ui,
        ));
    }
    if validation.running {
        body = body.child(
            view()
                .pt_2()
                .child(task_action(
                    &tr("validate.running"),
                    false,
                    true,
                    true,
                    || {},
                ))
                .test_id("onboarding-validate-busy"),
        );
    } else if validation.passed {
        let digest = validation.digest.clone();
        body = body.child(footer(vec![
            simple_button(
                &tr("common.back"),
                "onboarding-back",
                !snapshot.busy,
                false,
                "back",
                json!({}),
            ),
            simple_button(
                &tr("common.skip"),
                "onboarding-skip",
                !snapshot.busy,
                false,
                "skip",
                json!({}),
            ),
            simple_button(
                &tr(if enables_configuration(snapshot) {
                    "validate.import_activate"
                } else {
                    "validate.import"
                }),
                "onboarding-commit",
                !snapshot.busy,
                true,
                "commit",
                json!({"digest": digest}),
            ),
        ]));
    } else {
        let digest = validation.digest.clone();
        body = body.child(footer(vec![
            simple_button(
                &tr("common.back"),
                "onboarding-back",
                !snapshot.busy,
                false,
                "back",
                json!({}),
            ),
            simple_button(
                &tr("common.skip"),
                "onboarding-skip",
                !snapshot.busy,
                false,
                "skip",
                json!({}),
            ),
            simple_button(
                &tr("validate.retry"),
                "onboarding-validate",
                !snapshot.busy,
                true,
                "validate",
                json!({"digest": digest}),
            ),
        ]));
    }
    body.into_element()
}

pub(super) fn commit_view() -> AnyElement {
    card(
        view()
            .flex_col()
            .gap_2()
            .w_full()
            .min_w(px(0.))
            .child(
                text(tr("commit.title"))
                    .text_size(px(TEXT_TITLE))
                    .text_color(ink())
                    .font_weight(FontWeight::MEDIUM),
            )
            .child(
                text(tr("commit.body"))
                    .text_size(px(TEXT_BODY))
                    .text_color(muted()),
            )
            .child(
                text(tr("commit.busy"))
                    .text_size(px(TEXT_SMALL))
                    .text_color(accent()),
            ),
    )
    .test_id("onboarding-commit")
    .into_element()
}

pub(super) fn result_view(snapshot: &Snapshot) -> AnyElement {
    let result = snapshot.result.clone().unwrap_or_default();
    let mut body = view()
        .flex_col()
        .gap_3()
        .w_full()
        .min_w(px(0.))
        .child(title_line(
            tr(if result.undone {
                "result.title_undone"
            } else {
                "result.title"
            }),
            None,
        ));
    let mut summary = view()
        .flex_col()
        .gap_1()
        .w_full()
        .min_w(px(0.))
        .child(
            text(tr("result.summary"))
                .text_size(px(TEXT_SMALL))
                .text_color(ink())
                .font_weight(FontWeight::MEDIUM),
        )
        .child(
            text(trf(
                "result.imported",
                &[("count", &result.imported.to_string())],
            ))
            .text_size(px(TEXT_BODY))
            .text_color(ink()),
        )
        .child(
            text(trf(
                "result.skipped",
                &[("count", &result.skipped.to_string())],
            ))
            .text_size(px(TEXT_BODY))
            .text_color(muted()),
        )
        .child(
            text(trf(
                "result.loopback",
                &[(
                    "status",
                    &tr(&format!(
                        "loopback.{}",
                        if result.loopback_validated {
                            "passed"
                        } else {
                            "not_checked"
                        }
                    )),
                )],
            ))
            .text_size(px(TEXT_SMALL))
            .text_color(muted()),
        )
        .child(
            text(tr("result.takeover"))
                .text_size(px(TEXT_SMALL))
                .text_color(muted()),
        );
    if result.activated && !result.undone {
        summary = summary.child(
            text(tr("result.active"))
                .text_size(px(TEXT_BODY))
                .text_color(mint()),
        );
    }
    if result.undone {
        summary = summary.child(
            text(tr("result.undone"))
                .text_size(px(TEXT_BODY))
                .text_color(mint()),
        );
    }
    body = body.child(card(summary).test_id("onboarding-result"));
    if result.restore_failed {
        let mut warning = tr("result.restore_failed");
        if let Some(code) = result.restore_error_code.as_deref() {
            warning.push(' ');
            warning.push_str(&trf("result.restore_code", &[("code", &diag_title(code))]));
        }
        body = body.child(
            card_tinted(
                selected_fill(),
                danger_color(),
                text(warning).text_size(px(TEXT_SMALL)).text_color(ink()),
            )
            .test_id("onboarding-restore-failed"),
        );
    }
    if let Some(code) = result.undo_error_code.as_deref() {
        body = body.child(
            card_tinted(
                selected_fill(),
                danger_color(),
                text(trf("result.undo_error", &[("code", &diag_title(code))]))
                    .text_size(px(TEXT_SMALL))
                    .text_color(ink()),
            )
            .test_id("onboarding-undo-error"),
        );
    }
    let mut actions: Vec<AnyElement> = Vec::new();
    if snapshot.completion_pending {
        actions.push(simple_button(
            &tr("result.retry_completion"),
            "onboarding-retry-completion",
            !snapshot.busy,
            true,
            "retry_completion",
            json!({}),
        ));
    }
    if result.restore_failed {
        actions.push(simple_button(
            &tr("result.retry_restore"),
            "onboarding-retry",
            !snapshot.busy,
            true,
            "retry",
            json!({}),
        ));
    }
    if result.undo_available && !result.undone {
        let label = tr("result.undo");
        actions.push(
            task_action(
                &label,
                !snapshot.busy && !snapshot.completion_pending,
                snapshot.busy,
                false,
                || dispatch("undo", json!({})),
            )
            .test_id("onboarding-undo")
            .into_element(),
        );
    }
    let can_begin = !result.restore_failed
        && !snapshot.busy
        && !snapshot.completion_pending
        && matches!(
            snapshot.tx_status,
            Some(TxStatus::Completed | TxStatus::Undone)
        );
    if can_begin {
        actions.push(simple_button(
            &tr("result.start_over"),
            "onboarding-begin",
            true,
            false,
            "begin",
            json!({}),
        ));
    }
    if result.undo_available && !result.undone {
        actions.push(
            text(tr("result.undo_hint"))
                .text_size(px(CAPTION))
                .text_color(muted())
                .into_element(),
        );
    }
    if !actions.is_empty() {
        body = body.child(footer(actions));
    }
    body.into_element()
}

pub(super) fn recovery_view(snapshot: &Snapshot, ui: ViewState) -> AnyElement {
    let kind = snapshot
        .recovery
        .unwrap_or(RecoveryKind::UnfinishedTransaction);
    let detail = match kind {
        RecoveryKind::CorruptPrefs => tr("recovery.corrupt_prefs"),
        RecoveryKind::CorruptState => tr("recovery.corrupt_state"),
        RecoveryKind::Unreadable => tr("recovery.unreadable"),
        RecoveryKind::UnfinishedTransaction => tr("recovery.unfinished_transaction"),
    };
    let mut detail_card = view()
        .flex_col()
        .gap_2()
        .w_full()
        .min_w(px(0.))
        .child(text(detail).text_size(px(TEXT_BODY)).text_color(ink()))
        .child(
            text(tr("recovery.note"))
                .text_size(px(TEXT_CAPTION))
                .text_color(muted()),
        );
    if !snapshot.data_dir.is_empty() {
        detail_card = detail_card.child(
            text(trf("recovery.data_dir", &[("path", &snapshot.data_dir)]))
                .text_size(px(TEXT_CAPTION))
                .text_color(muted()),
        );
    }
    let mut body = view()
        .flex_col()
        .gap_3()
        .w_full()
        .min_w(px(0.))
        .child(title_line(tr("recovery.title"), None))
        .child(card(detail_card).test_id("onboarding-recovery"));
    let can_resume = snapshot.tx_status == Some(TxStatus::Committing) && snapshot.tx_id.is_some();
    let mut buttons = Vec::new();
    if can_resume {
        buttons.push(simple_button(
            &tr("recovery.resume"),
            "onboarding-retry",
            !snapshot.busy,
            true,
            "retry",
            json!({}),
        ));
    } else {
        buttons.push(simple_button(
            &tr("recovery.recheck"),
            "onboarding-recheck",
            !snapshot.busy,
            true,
            "recheck",
            json!({}),
        ));
    }
    let can_skip = !snapshot.busy
        && snapshot.tx_id.is_none()
        && snapshot.recovery != Some(RecoveryKind::UnfinishedTransaction);
    if can_skip {
        buttons.push(simple_button(
            &tr("common.skip"),
            "onboarding-skip",
            true,
            false,
            "skip",
            json!({}),
        ));
    }
    let data_dir = snapshot.data_dir.clone();
    buttons.push(
        action(&tr("recovery.open_data"), !data_dir.is_empty(), move || {
            clashlite::commands::reveal_folder(std::path::Path::new(&data_dir));
        })
        .test_id("onboarding-open-data")
        .into_element(),
    );
    body = body.child(footer(buttons));
    if ui.confirm_reset.get() {
        let confirm = action(&tr("recovery.reset_confirm"), !snapshot.busy, move || {
            dispatch("reset", json!({}));
            ui.confirm_reset.set(false);
        })
        .test_id("onboarding-reset-confirm")
        .into_element();
        let cancel = action(&tr("recovery.cancel"), true, move || {
            ui.confirm_reset.set(false);
        })
        .test_id("onboarding-reset-cancel")
        .into_element();
        body = body.child(footer(vec![confirm, cancel]));
    } else {
        let reset = action(&tr("recovery.reset"), !snapshot.busy, move || {
            ui.confirm_reset.set(true);
        })
        .test_id("onboarding-reset")
        .into_element();
        body = body.child(footer(vec![reset]));
    }
    body.into_element()
}

pub(super) fn error_view(snapshot: &Snapshot) -> AnyElement {
    let mut actions = Vec::new();
    let retryable = snapshot.error.as_ref().is_some_and(|e| e.retryable);
    let mut body = view().flex_col().gap_3().w_full().min_w(px(0.));
    if retryable && snapshot.tx_id.is_some() {
        actions.push(simple_button(
            &tr("common.retry"),
            "onboarding-retry",
            !snapshot.busy,
            true,
            "retry",
            json!({}),
        ));
    }
    let can_leave = snapshot.tx_id.is_none() || snapshot.tx_status == Some(TxStatus::Failed);
    if can_leave {
        actions.push(simple_button(
            &tr("errors.back_source"),
            "onboarding-error-back",
            !snapshot.busy,
            false,
            "back",
            json!({}),
        ));
        actions.push(simple_button(
            &tr("common.skip"),
            "onboarding-skip",
            !snapshot.busy,
            false,
            "skip",
            json!({}),
        ));
    }
    if !actions.is_empty() {
        body = body.child(footer(actions));
    }
    body.into_element()
}
