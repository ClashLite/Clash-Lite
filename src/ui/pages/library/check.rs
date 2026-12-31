//! Configuration check for one card or an unsaved draft: the verdict, where each problem
//! is, what the app takes over and the changes the user may accept. Read-only; nothing is
//! saved or enabled from here, and checking a card never switches to it.
use super::*;
use clashlite::features::common::{FeatureCommand, RequestEnvelope};
use clashlite::features::compat::check::{CheckOutcome, KernelVerdict, Stage};

#[derive(Clone, PartialEq)]
pub(in crate::ui) struct Target {
    /// Native card id. `None` checks text that does not belong to a card.
    pub id: Option<u64>,
    pub name: String,
    /// Unsaved text checked instead of the card's snapshot.
    pub draft: Option<String>,
}

#[derive(Clone, Copy)]
pub(in crate::ui) struct Check {
    owner: Owner,
    pub(in crate::ui) target: Signal<Option<Target>>,
    acknowledged: Signal<Vec<String>>,
    result: Signal<Option<CheckOutcome>>,
    /// Id of the request in flight; a late reply to an older request is dropped.
    request: Signal<String>,
    busy: Signal<bool>,
    notice: Signal<String>,
    expanded: Signal<bool>,
    /// The checked text was edited after the result came; the result no longer applies.
    pub(in crate::ui) stale: Signal<bool>,
    /// Parse problems as editor marks, so a draft shows them where they are.
    pub(in crate::ui) marks: Signal<Vec<nsh_base::editor::EditorDiagnostic>>,
}

static REQUESTS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

impl Check {
    pub(in crate::ui) fn new() -> Self {
        Self {
            owner: Owner::current(),
            target: signal(None),
            acknowledged: signal(Vec::new()),
            result: signal(None),
            request: signal(String::new()),
            busy: signal(false),
            notice: signal(String::new()),
            expanded: signal(false),
            stale: signal(false),
            marks: signal(Vec::new()),
        }
    }

    /// The text of a checked draft changed: whatever the check found is history now, and
    /// so is what the user agreed to for that text.
    pub(in crate::ui) fn edited(self) {
        if self
            .target
            .get_untracked()
            .is_some_and(|target| target.draft.is_some())
        {
            self.stale.set(true);
            self.marks.set(Vec::new());
            self.acknowledged.set(Vec::new());
        }
    }

    /// Checks a card's stored snapshot. The card stays as unused as it was.
    pub(in crate::ui) fn open_card(self, id: u64, name: &str) {
        self.target.set(Some(Target {
            id: Some(id),
            name: name.to_owned(),
            draft: None,
        }));
        self.restart();
    }

    /// Checks text that is not saved yet, with the routing of the card it belongs to.
    pub(in crate::ui) fn open_draft(self, id: Option<u64>, name: &str, draft: String) {
        self.target.set(Some(Target {
            id,
            name: name.to_owned(),
            draft: Some(draft),
        }));
        self.restart();
    }

    fn restart(self) {
        self.acknowledged.set(Vec::new());
        self.stale.set(false);
        self.result.set(None);
        self.marks.set(Vec::new());
        self.expanded.set(
            self.target
                .get_untracked()
                .is_some_and(|t| t.draft.is_some()),
        );
        self.run();
    }

    pub(in crate::ui) fn close(self) {
        self.target.set(None);
        // Nothing can answer a closed check any more.
        self.request.set(String::new());
        self.busy.set(false);
    }

    #[cfg(test)]
    pub(in crate::ui) fn agreed(self) -> Vec<String> {
        self.acknowledged.get_untracked()
    }

    pub(in crate::ui) fn run(self) {
        let Some(target) = self.target.get_untracked() else {
            return;
        };
        if self.busy.get_untracked() {
            return;
        }
        let request = format!(
            "ui-check-{}-{}",
            std::process::id(),
            REQUESTS.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        );
        let mut payload = serde_json::json!({ "acknowledged": self.acknowledged.get_untracked() });
        if let Some(id) = target.id {
            payload["id"] = id.into();
        }
        if let Some(draft) = &target.draft {
            payload["yaml"] = draft.clone().into();
        }
        self.request.set(request.clone());
        self.busy.set(true);
        self.stale.set(false);
        self.notice.set(String::new());
        session::send(Message::Feature(FeatureCommand::new(
            "config_check",
            "check",
            RequestEnvelope::new(request.clone(), None, 0),
            payload,
        )));
        let started = std::time::Instant::now();
        self.owner.run(move || {
            set_timeout(std::time::Duration::from_millis(80), move || {
                self.poll(request, started)
            });
        });
    }

    fn poll(self, request: String, started: std::time::Instant) {
        // Closed or replaced by a newer request: this reply belongs to neither.
        if self.request.get_untracked() != request {
            return;
        }
        if let Some(outcome) = clashlite::features::compat::check::take(&request) {
            self.marks.set(editor_marks(&outcome));
            self.result.set(Some(outcome));
            self.busy.set(false);
            return;
        }
        // The kernel check alone may take up to 30 seconds.
        if started.elapsed() >= std::time::Duration::from_secs(45) {
            self.busy.set(false);
            self.notice.set(t().files.check_timeout.into());
            return;
        }
        set_timeout(std::time::Duration::from_millis(80), move || {
            self.poll(request, started)
        });
    }

    /// Accepts one risky change. Blocking errors are never offered here.
    pub(in crate::ui) fn acknowledge(self, path: &str) {
        let mut next = self.acknowledged.get_untracked();
        if next.iter().any(|p| p == path) {
            next.retain(|p| p != path);
        } else {
            next.push(path.to_owned());
        }
        self.acknowledged.set(next);
        self.run();
    }

    pub(in crate::ui) fn copy(
        self,
        notify: impl Fn(toast::ToastLevel, &'static str) + Copy + 'static,
    ) {
        let Some(outcome) = self.result.get_untracked() else {
            return;
        };
        let text = clashlite::features::compat::check::redacted_report(&outcome);
        run_task(self.owner, async move {
            let written = nsh_core::element::set_clipboard_text(text).await;
            if matches!(written, nsh_core::element::ClipboardWrite::Failed) {
                notify(toast::ToastLevel::Error, t().files.check_copy_failed);
            } else {
                notify(toast::ToastLevel::Info, t().files.check_copied);
            }
        });
    }

    /// The check of a card, as a dialog over the list.
    pub(in crate::ui) fn modal(
        self,
        inputs: Inputs,
        selected: Signal<Option<crate::ui::features::Tab>>,
    ) -> Option<AnyElement> {
        let target = self.target.get()?;
        if target.draft.is_some() {
            return None;
        }
        let f = &t().files;
        let mut footer = vec![action(t().common.close, true, move || self.close()).into_element()];
        if let Some(outcome) = self.result.get_untracked() {
            let usable = clashlite::features::compat::check::usable(&outcome);
            footer.push(
                action(f.check_copy, true, move || {
                    self.copy(move |level, message| inputs.notify_typed(level, message))
                })
                .into_element(),
            );
            // A problem worth fixing is fixed on a copy; the source itself stays as it is.
            if let (Some(id), false) = (target.id, usable)
                && !self.busy.get_untracked()
            {
                let name = target.name.clone();
                footer.push(
                    primary_action(f.check_copy_edit, true, move || {
                        self.close();
                        crate::ui::features::nodes::open(Some((id, name.clone())));
                        selected.set(Some(crate::ui::features::Tab::Nodes));
                    })
                    .into_element(),
                );
            }
        }
        Some(
            modal_shell(
                680.,
                if cfg!(target_os = "android") {
                    None
                } else {
                    Some(0.86)
                },
                true,
                move || self.close(),
                view()
                    .flex_col()
                    .when(cfg!(target_os = "android"), |v| v.flex_shrink(1.))
                    .when(!cfg!(target_os = "android"), |v| v.flex_1())
                    .min_h(px(0.))
                    .gap_3()
                    .child(dialog_title(
                        format!("{} · {}", f.check_title, target.name),
                        move || self.close(),
                    ))
                    .child(subtle(f.check_hint))
                    .child(
                        scroll()
                            .when(cfg!(target_os = "android"), |v| v.flex_shrink(1.))
                            .when(!cfg!(target_os = "android"), |v| v.flex_1())
                            .min_h(px(0.))
                            .w_full()
                            .child(self.body()),
                    )
                    .child(dialog_footer(footer)),
            )
            .into_element(),
        )
    }

    /// The result itself, shared by the dialog and the editor.
    pub(in crate::ui) fn body(self) -> AnyElement {
        let f = &t().files;
        let outcome = self.result.get();
        let busy = self.busy.get();
        let notice = self.notice.get();
        let acknowledged = self.acknowledged.get();
        let expanded = self.expanded.get();
        let stale = self.stale.get();
        let mut body = view().flex_col().gap_3();
        if busy {
            body = body.child(subtle(f.check_running));
        }
        if !notice.is_empty() {
            body = body.child(warning(notice));
        }
        if stale {
            body = body.child(warning(f.check_stale));
        }
        if let Some(outcome) = outcome.filter(|_| !stale) {
            let report = &outcome.report;
            let (verdict, color) = if report.blocked {
                (f.check_verdict_blocked, danger_color())
            } else if !report.needs_confirmation.is_empty() {
                (f.check_verdict_confirm, warn_color())
            } else {
                (f.check_verdict_pass, mint())
            };
            let kernel = match &outcome.kernel {
                KernelVerdict::NotRun => (f.check_kernel_not_run, muted()),
                KernelVerdict::Passed => (f.check_kernel_verified, mint()),
                KernelVerdict::Failed(_) => (f.check_kernel_failed, danger_color()),
            };
            body = body
                .child(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .gap_2()
                        .child(status_badge(verdict.into(), color, true))
                        .child(status_badge(kernel.0.into(), kernel.1, true)),
                )
                .when_some(
                    match &outcome.kernel {
                        KernelVerdict::Failed(reason) => Some(reason.clone()),
                        _ => None,
                    },
                    |v, reason| v.child(warning(reason)),
                )
                .when(report.diagnostics.is_empty(), |v| {
                    v.child(subtle(f.check_no_issues))
                })
                .when(!report.needs_confirmation.is_empty(), |v| {
                    v.child(
                        view()
                            .flex_col()
                            .gap_2()
                            .child(
                                text(f.check_confirm_title)
                                    .font_weight(crate::ui::components::weight_semibold()),
                            )
                            .child(subtle(f.check_confirm_hint))
                            .children(report.needs_confirmation.iter().map(|path| {
                                let on = acknowledged.iter().any(|p| p == path);
                                compact(
                                    &format!("{}  {path}", if on { "☑" } else { "☐" }),
                                    true,
                                    {
                                        let path = path.clone();
                                        move || self.acknowledge(&path)
                                    },
                                )
                                .text_color(if on {
                                    accent()
                                } else {
                                    ink()
                                })
                            })),
                    )
                })
                .when(!report.diagnostics.is_empty(), |v| {
                    v.child(
                        view()
                            .flex_col()
                            .gap_2()
                            .child(
                                text(f.check_issues)
                                    .font_weight(crate::ui::components::weight_semibold()),
                            )
                            .children(report.diagnostics.iter().map(|d| {
                                let (label, color) = match d.severity {
                                    clashlite::features::common::Severity::Error
                                    | clashlite::features::common::Severity::Blocking => {
                                        (t().diagnose.fail, danger_color())
                                    }
                                    clashlite::features::common::Severity::Warning => {
                                        (t().diagnose.warn, warn_color())
                                    }
                                    _ => (t().diagnose.pass, muted()),
                                };
                                view()
                                    .flex_row()
                                    .items_start()
                                    .gap_3()
                                    .child(status_badge(label.into(), color, true))
                                    .child(
                                        view()
                                            .flex_1()
                                            .child(text(d.path.clone()).font_weight(
                                                crate::ui::components::weight_semibold(),
                                            ))
                                            .child(subtle(d.message.clone())),
                                    )
                            })),
                    )
                })
                .when(!outcome.changes.is_empty(), |v| {
                    v.child(
                        view()
                            .flex_col()
                            .gap_2()
                            .child(compact(
                                &if expanded {
                                    f.check_taken_over_hide.to_owned()
                                } else {
                                    f.check_taken_over(outcome.changes.len())
                                },
                                true,
                                move || self.expanded.set(!self.expanded.get_untracked()),
                            ))
                            .when(expanded, |v| {
                                v.child(subtle(f.check_taken_over_hint)).children(
                                    outcome.changes.iter().map(|change| {
                                        subtle(format!("{}  {}", change.action, change.path))
                                    }),
                                )
                            }),
                    )
                });
        }
        body.child(
            view()
                .flex_row()
                .flex_wrap()
                .gap_2()
                .child(compact(f.check_run, !busy, move || self.run()))
                .when(self.target.get().is_some_and(|t| t.draft.is_some()), |v| {
                    v.child(subtle(f.check_draft_hint))
                }),
        )
        .into_element()
    }
}

/// Parse problems as marks at their position. Field-level notes have no single line.
fn editor_marks(outcome: &CheckOutcome) -> Vec<nsh_base::editor::EditorDiagnostic> {
    outcome
        .report
        .diagnostics
        .iter()
        .filter(|_| outcome.report.stage == Stage::Parse)
        .filter_map(|d| {
            let rest = d.path.strip_prefix("yaml[")?;
            let (line, column) = rest.strip_suffix(']')?.split_once(':')?;
            let position = nsh_base::editor::EditorPosition::new(
                line.parse().ok()?,
                column.parse::<u32>().ok()?.saturating_sub(1),
            );
            // The type is non-exhaustive, so it is filled in from its default.
            let mut mark = nsh_base::editor::EditorDiagnostic::default();
            mark.range = nsh_base::editor::EditorRange::new(position, position);
            mark.severity = nsh_base::editor::EditorDiagnosticSeverity::Error;
            mark.message = d.message.clone().into();
            Some(mark)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use clashlite::features::common::{Diagnostic, Severity};

    #[test]
    fn parse_problems_become_marks_at_their_position_and_field_notes_do_not() {
        let diagnostic = |path: &str| Diagnostic {
            code: "yaml_syntax".into(),
            path: path.into(),
            severity: Severity::Error,
            message: "line 3, column 5: expected a value".into(),
            retryable: false,
            needs_user: false,
            redacted: true,
        };
        let outcome = CheckOutcome {
            report: clashlite::features::compat::check::CheckReport {
                stage: Stage::Parse,
                blocked: true,
                needs_confirmation: Vec::new(),
                diagnostics: vec![
                    diagnostic("yaml[3:5]"),
                    diagnostic("proxies.0.name"),
                    diagnostic("yaml[x:1]"),
                ],
                digest: String::new(),
                original: serde_json::Value::Null,
                enforced: serde_json::Value::Null,
                traces: Vec::new(),
                counts: serde_json::Value::Null,
            },
            diff: serde_json::Value::Null,
            changes: Vec::new(),
            kernel: KernelVerdict::NotRun,
        };
        let marks = editor_marks(&outcome);
        assert_eq!(marks.len(), 1);
        assert_eq!(
            (marks[0].range.start.line, marks[0].range.start.column),
            (3, 4)
        );
    }
}
