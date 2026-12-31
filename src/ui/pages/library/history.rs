//! Earlier versions of one card: what replaced them and when, a read-only preview, a
//! restore and a save-as. Nothing here changes a card by itself; the catalog records the
//! current content first, so a restore can itself be restored.
use super::*;

#[derive(Clone, Copy)]
pub(in crate::ui) struct History {
    owner: Owner,
    id: Signal<Option<u64>>,
    name: Signal<String>,
    versions: Signal<Vec<clashlite::subscriptions::Version>>,
    loading: Signal<bool>,
    notice: Signal<String>,
    /// Number of the request in flight; a reply to an older one is dropped.
    request: Signal<u64>,
    /// The version shown in the preview.
    selected: Signal<Option<String>>,
    text: Signal<Option<SharedString>>,
    /// The version whose restore (`false`) or save-as (`true`) is being confirmed.
    confirm: Signal<Option<(String, bool)>>,
    save_name: Signal<String>,
}

// A stalled service or helper connection must not leave the dialog spinning.
async fn receive<T: 'static>(
    rx: async_channel::Receiver<T>,
) -> Result<T, async_channel::RecvError> {
    let deadline = rx.clone();
    let timeout = set_timeout(std::time::Duration::from_secs(12), move || {
        deadline.close();
    });
    let result = rx.recv().await;
    timeout.cancel();
    result
}

impl History {
    pub(in crate::ui) fn new() -> Self {
        Self {
            // The menu and version rows disappear before asynchronous replies arrive.
            owner: Owner::current(),
            id: signal(None),
            name: signal(String::new()),
            versions: signal(Vec::new()),
            loading: signal(false),
            notice: signal(String::new()),
            request: signal(0),
            selected: signal(None),
            text: signal(None),
            confirm: signal(None),
            save_name: signal(String::new()),
        }
    }

    pub(in crate::ui) fn open(self, id: u64, name: &str) {
        self.reset();
        self.id.set(Some(id));
        self.name.set(name.to_owned());
        self.loading.set(true);
        let request = self.request.get_untracked();
        let (tx, rx) = async_channel::bounded(1);
        session::send(Message::ReadHistory(id, tx));
        run_task(self.owner, async move {
            let versions = receive(rx).await;
            if self.request.get_untracked() != request || self.id.get_untracked() != Some(id) {
                return;
            }
            match versions {
                Ok(list) => self.versions.set(list),
                Err(_) => self.notice.set(t().files.history_unreadable.into()),
            }
            self.loading.set(false);
        });
    }

    pub(in crate::ui) fn close(self) {
        self.reset();
        self.id.set(None);
    }

    fn reset(self) {
        self.request
            .set(self.request.get_untracked().wrapping_add(1));
        self.versions.set(Vec::new());
        self.loading.set(false);
        self.notice.set(String::new());
        self.selected.set(None);
        self.text.set(None);
        self.confirm.set(None);
        self.save_name.set(String::new());
    }

    pub(in crate::ui) fn is_open(self) -> bool {
        self.id.get_untracked().is_some()
    }

    /// Esc first leaves a pending restore or save-as, then the list.
    pub(in crate::ui) fn dismiss(self) -> bool {
        if !self.is_open() {
            return false;
        }
        if self.confirm.get_untracked().is_some() {
            self.confirm.set(None);
        } else {
            self.close();
        }
        true
    }

    fn preview(self, version: String) {
        if self.selected.get_untracked().as_deref() == Some(version.as_str())
            && self.text.get_untracked().is_some()
        {
            return;
        }
        self.selected.set(Some(version.clone()));
        self.text.set(None);
        self.notice.set(String::new());
        let Some(id) = self.id.get_untracked() else {
            return;
        };
        let (tx, rx) = async_channel::bounded(1);
        session::send(Message::ReadVersion {
            id,
            version: version.clone(),
            tx,
        });
        let request = self.request.get_untracked();
        run_task(self.owner, async move {
            let result = receive(rx).await;
            if self.request.get_untracked() != request {
                return;
            }
            // Another version was picked meanwhile.
            if self.selected.get_untracked().as_deref() != Some(version.as_str()) {
                return;
            }
            match result {
                Ok(Ok(text)) => self.text.set(Some(text.into())),
                Ok(Err(error)) => self.notice.set(error),
                Err(_) => self.notice.set(t().files.history_unreadable.into()),
            }
        });
    }

    /// The history of one card, as a dialog over the list. `ready` is the service's.
    pub(in crate::ui) fn modal(self, ready: bool) -> Option<AnyElement> {
        let id = self.id.get()?;
        let f = &t().files;
        let selected = self.selected.get();
        let body = self.text.get();
        let notice = self.notice.get();
        let confirm = self.confirm.get();
        let versions = self.versions.get();
        let loading = self.loading.get();
        let mut footer = if cfg!(target_os = "android") {
            Vec::new()
        } else {
            vec![
                action(t().common.close, true, move || self.close()).into_element(),
                view().flex_1().into_element(),
            ]
        };
        // What the confirming button does, once the user answered the question.
        let mut question: Option<AnyElement> = None;
        match confirm {
            Some((version, save_as)) => {
                footer.push(
                    action(t().common.cancel, true, move || self.confirm.set(None)).into_element(),
                );
                if save_as {
                    let name = self.save_name.get_untracked();
                    question = Some(field(self.save_name, f.history_name).into_element());
                    footer.push(
                        primary_action(f.history_save_as, ready && valid_name(&name), move || {
                            self.confirm.set(None);
                            self.close();
                            submit(Operation::SaveVersionAs {
                                id,
                                version: version.clone(),
                                name: name.trim().to_owned(),
                            });
                        })
                        .into_element(),
                    );
                } else {
                    question = Some(warning(f.history_restore_hint).into_element());
                    footer.push(
                        primary_action(f.history_restore, ready, move || {
                            self.confirm.set(None);
                            self.close();
                            submit(Operation::RestoreVersion {
                                id,
                                version: version.clone(),
                            });
                        })
                        .into_element(),
                    );
                }
            }
            None => {
                if let Some(version) = &selected {
                    let save = version.clone();
                    let restore = version.clone();
                    let default_name = self.name.get_untracked();
                    footer.push(
                        action(f.history_save_as, ready, move || {
                            self.save_name.set(default_name.clone());
                            self.confirm.set(Some((save.clone(), true)));
                        })
                        .into_element(),
                    );
                    footer.push(
                        primary_action(f.history_restore, ready, move || {
                            self.confirm.set(Some((restore.clone(), false)))
                        })
                        .into_element(),
                    );
                }
            }
        }
        let mut list = view().flex_col().gap_1();
        if versions.is_empty() && notice.is_empty() {
            list = list.child(subtle(if loading {
                f.history_loading
            } else if cfg!(target_os = "android") {
                f.history_empty_short
            } else {
                f.history_empty
            }));
        }
        for version in &versions {
            let key = version.id.clone();
            let picked = selected.as_deref() == Some(key.as_str());
            list = list.child(
                button()
                    .test_id("history-version")
                    .items_stretch()
                    .p_2()
                    .rounded(px(CONTROL_RADIUS))
                    .border_1()
                    .border_color(if picked { selected_edge() } else { edge() })
                    .bg(if picked { selected_fill() } else { surface() })
                    .when(true, interactive)
                    .on_press(move || self.preview(key.clone()))
                    .child(text(history_line(version)).text_size(px(TEXT_SMALL)))
                    .when_some(history_detail(version), |v, detail| v.child(subtle(detail))),
            );
        }
        let preview_height = body.as_ref().map_or(52., |text| {
            (text.lines().take(14).count() as f32 * 19. + 16.).clamp(56., 260.)
        });
        let preview = view()
            .flex_1()
            .min_w(px(0.))
            .h_full()
            .rounded(px(CONTROL_RADIUS))
            .border_1()
            .border_color(edge())
            .overflow_hidden()
            .bg(control())
            .test_id("history-preview");
        let preview = match body {
            Some(body) => preview.child(
                nsh_base::editor()
                    .accessibility_label(f.history_preview)
                    .language("yaml")
                    .tab_size(2u32)
                    .read_only(true)
                    .default_value(body)
                    .size_full(),
            ),
            None if notice.is_empty() && selected.is_some() => preview.child(subtle(
                // Nothing is shown until the service answered, which it does quickly.
                f.history_loading,
            )),
            None => preview,
        };
        if cfg!(target_os = "android") {
            let content = view()
                .w_full()
                .gap_3()
                .child(list)
                .when(selected.is_some(), |v| {
                    v.child(
                        view()
                            .flex_row()
                            .w_full()
                            .h(px(preview_height))
                            .child(preview),
                    )
                })
                .when(!notice.is_empty(), |v| v.child(warning(notice)))
                .when_some(question, |v, row| {
                    v.child(view().flex_row().w_full().child(row))
                });
            return Some(
                modal_shell(
                    520.,
                    None,
                    true,
                    move || self.close(),
                    view()
                        .flex_shrink(1.)
                        .min_h(px(0.))
                        .gap_2()
                        .child(modal_header_close(f.history_title, move || self.close()))
                        .when(!versions.is_empty(), |v| v.child(subtle(self.name.get())))
                        .child(scroll().flex_shrink(1.).min_h(px(0.)).child(content))
                        .when(!footer.is_empty(), |v| v.child(dialog_footer(footer))),
                )
                .into_element(),
            );
        }
        Some(
            modal_shell(
                880.,
                Some(0.86),
                true,
                move || self.close(),
                view()
                    .flex_col()
                    .flex_1()
                    .min_h(px(0.))
                    .gap_3()
                    .child(title(format!("{} · {}", f.history_title, self.name.get())))
                    .child(subtle(
                        f.history_hint(clashlite::subscriptions::HISTORY_KEPT),
                    ))
                    .child(
                        view()
                            .flex_row()
                            .flex_1()
                            .min_h(px(0.))
                            .gap_3()
                            .child(scroll().w(px(300.)).flex_shrink(0.).child(list))
                            .child(
                                view()
                                    .flex_col()
                                    .flex_1()
                                    .min_w(px(0.))
                                    .gap_2()
                                    .child(preview),
                            )
                            .when(!notice.is_empty(), |v| v.child(warning(notice))),
                    )
                    .when_some(question, |v, row| v.child(row))
                    .child(dialog_footer(footer)),
            )
            .into_element(),
        )
    }
}

/// A card name as the catalog accepts it: 1 to 64 characters, none of them control.
fn valid_name(name: &str) -> bool {
    let trimmed = name.trim();
    !trimmed.is_empty() && trimmed.chars().count() <= 64 && !trimmed.chars().any(char::is_control)
}

/// What replaced a version, and when.
fn history_line(version: &clashlite::subscriptions::Version) -> String {
    let f = &t().files;
    f.history_line(history_kind(&version.kind), when(version.saved))
}

/// Where the version's content came from and how many nodes it had. Nothing is known
/// about content that predates the record, so only the node count is shown then.
fn history_detail(version: &clashlite::subscriptions::Version) -> Option<String> {
    let f = &t().files;
    let mut parts = Vec::new();
    if let Some(n) = version.nodes {
        parts.push(f.nodes(n));
    }
    if version.at != 0 {
        parts.push(f.history_adopted(when(version.at)));
    }
    (!parts.is_empty()).then(|| parts.join("  ·  "))
}

/// How long ago, without the "updated" the library's card ages carry.
fn when(time: u64) -> String {
    let f = &t().files;
    match clashlite::subscriptions::now().saturating_sub(time) {
        0..60 => f.history_now.into(),
        v @ 60..3600 => f.history_minutes_ago(v / 60),
        v @ 3600..86400 => f.history_hours_ago(v / 3600),
        v => f.history_days_ago(v / 86400),
    }
}

fn history_kind(kind: &str) -> &'static str {
    let f = &t().files;
    match kind {
        "edit" => f.history_kind_edit,
        "restore" => f.history_kind_restore,
        _ => f.history_kind_update,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clashlite::subscriptions::Version;

    fn version(kind: &str, at: u64, saved: u64, nodes: Option<usize>) -> Version {
        Version {
            id: "a".repeat(64),
            at,
            saved,
            kind: kind.into(),
            nodes,
        }
    }

    #[test]
    fn lines_name_what_replaced_a_version_and_where_it_came_from() {
        let f = &t().files;
        let now = clashlite::subscriptions::now();
        let edit = version("edit", now, now, Some(12));
        assert_eq!(
            history_line(&edit),
            f.history_line(f.history_kind_edit, f.history_now)
        );
        assert_eq!(
            history_detail(&edit),
            Some(format!(
                "{}  ·  {}",
                f.nodes(12),
                f.history_adopted(f.history_now)
            ))
        );
        let unknown = version("something else", 0, now, None);
        assert_eq!(
            history_line(&unknown),
            f.history_line(f.history_kind_update, f.history_now)
        );
        // Nothing is known about content that predates the record.
        assert_eq!(history_detail(&unknown), None);
        assert_eq!(
            history_line(&version("restore", 0, now, None)),
            f.history_line(f.history_kind_restore, f.history_now)
        );
        let old = version("update", now - 3 * 86400 - 10, now - 7200, None);
        assert_eq!(
            history_detail(&old).as_deref(),
            Some(f.history_adopted(f.history_days_ago(3)).as_str())
        );
        assert_eq!(when(now - 7200), f.history_hours_ago(2));
        assert_eq!(when(now - 300), f.history_minutes_ago(5));
    }

    #[test]
    fn save_as_names_follow_the_catalog_rules() {
        assert!(valid_name("副本"));
        assert!(valid_name(&"a".repeat(64)));
        assert!(!valid_name("  "));
        assert!(!valid_name(&"a".repeat(65)));
        assert!(!valid_name("a\nb"));
    }

    #[test]
    fn history_dismisses_the_question_before_the_list() {
        #[component]
        fn HistoryPreview() -> impl IntoElement {
            let e = Editor::new();
            e.history.open(7, "demo");
            e.history.selected.set(Some("v".into()));
            e.history.text.set(Some("rules: []\n".into()));
            assert!(e.history.is_open());
            e.history.confirm.set(Some(("v".into(), false)));
            e.dismiss();
            assert!(e.history.confirm.get_untracked().is_none());
            assert!(e.history.is_open());
            text("open")
        }
        let config = nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<HistoryPreview>());
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.wait_for("open").unwrap();
    }
}
