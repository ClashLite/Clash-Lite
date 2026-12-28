use super::*;
// YAML allows a sequence to start in the same column as its key.
// When that occurs, rank list entries between the key and nested fields.
// Leave ordinary files to NSH's incremental indentation folding.
fn yaml_folds(body: &str) -> Option<Vec<EditorFoldRange>> {
    let mut stack: Vec<(usize, u32, bool)> = Vec::new();
    let mut ranges = Vec::new();
    let mut extra = false;
    let mut last = 0;
    for (index, line) in body.lines().enumerate() {
        let text = line.trim_start();
        if text.is_empty() || text.starts_with('#') {
            continue;
        }
        let item = text == "-" || text.starts_with("- ");
        let depth = (line.len() - text.len()) * 2 + usize::from(item);
        while let Some(&(level, start, key)) = stack.last() {
            if level < depth && !(level + 1 == depth && item && !key) {
                extra |= item && level + 1 == depth;
                break;
            }
            stack.pop();
            if last > start {
                ranges.push(EditorFoldRange::new(start, last));
            }
        }
        last = index as u32;
        let key = text
            .split_once(" #")
            .map_or(text, |(key, _)| key)
            .trim_end()
            .ends_with(':');
        stack.push((depth, last, key));
    }
    if !extra {
        return None;
    }
    for (_, start, _) in stack {
        if last > start {
            ranges.push(EditorFoldRange::new(start, last));
        }
    }
    ranges.sort_unstable_by_key(|r| r.start_line);
    Some(ranges)
}
#[test]
fn yaml_sequence_folds_end_before_the_next_key() {
    let ranges = yaml_folds(
        "proxies:\n- name: a\n  type: ss\n- name: b\nrules: # routes\n- MATCH,DIRECT\nmode: rule",
    )
    .unwrap();
    assert_eq!(
        ranges
            .iter()
            .map(|r| (r.start_line, r.end_line))
            .collect::<Vec<_>>(),
        [(0, 3), (1, 2), (4, 5)]
    );
    assert!(yaml_folds("rules:\n  - MATCH,DIRECT").is_none());
}
fn line_hint(body: &str, cursor: EditorPosition) -> String {
    let row = cursor.line + 1;
    let mut offset = cursor.column as usize;
    let line = body
        .split('\n')
        .nth(cursor.line as usize)
        .unwrap_or_default();
    let col = line
        .chars()
        .take_while(|ch| {
            if offset < ch.len_utf16() {
                return false;
            }
            offset -= ch.len_utf16();
            true
        })
        .count()
        + 1;
    let ed = &t().files.editor;
    let hint = if line.contains("PROCESS-NAME") {
        ed.process_name
    } else if line.contains("DOMAIN-SUFFIX") {
        ed.domain_suffix
    } else if line.contains("MATCH") {
        ed.match_rule
    } else {
        ed.general
    };
    ed.position(row, col, hint)
}
#[test]
fn hints_use_utf16_caret() {
    let ed = &t().files.editor;
    assert_eq!(
        line_hint("中文😀\nMATCH,DIRECT", EditorPosition::new(1, 0)),
        ed.position(2, 1, ed.match_rule)
    );
    assert_eq!(
        line_hint("😀a", EditorPosition::new(0, 2)),
        ed.position(1, 2, ed.general)
    );
}

/// Differences listed before the rest is only counted.
const COMPARE_SHOWN: usize = 200;

/// Where an open document differs from the file it came from, one line each, with
/// secrets left out by the diff. `Err` when either side is not a YAML document.
pub(super) fn compare_lines(
    source: &std::path::Path,
    draft: &str,
) -> std::result::Result<Vec<String>, ()> {
    use clashlite::features::compat::yaml::{self, Limits};
    let disk = std::fs::read_to_string(source).map_err(|_| ())?;
    let parse = |text: &str| yaml::parse_with(text, Limits::default()).value;
    let (Some(before), Some(after)) = (parse(&disk), parse(draft)) else {
        return Err(());
    };
    let diffs = clashlite::features::compat::diff::diff_trees(
        "edit",
        "compare",
        "source_changed",
        "review",
        &before,
        &after,
    );
    let shown = |v: &serde_json::Value| {
        let text = match v {
            serde_json::Value::String(s) => s.clone(),
            serde_json::Value::Null => "—".into(),
            other => serde_json::to_string(other).unwrap_or_default(),
        };
        text.chars().take(120).collect::<String>()
    };
    let mut lines: Vec<String> = diffs
        .iter()
        .take(COMPARE_SHOWN)
        .map(|d| format!("{}  {} → {}", d.path, shown(&d.before), shown(&d.after)))
        .collect();
    if diffs.len() > COMPARE_SHOWN {
        lines.push(t().files.editor.compare_more(diffs.len() - COMPARE_SHOWN));
    }
    Ok(lines)
}

pub(super) fn document(e: Editor, ready: bool) -> impl IntoElement {
    let saving = e.saving.get();
    let loading = e.loading.get();
    let close = move || e.request_document_close();

    let code = component_ref::<CodeEditor>();
    let language = if e.json.get() { "json" } else { "yaml" };
    // NSH adjusts existing folds on each edit. Re-index YAML only after
    // typing pauses, so large rule lists aren't scanned for every key.
    let ranges = signal(None);
    if !loading && language == "yaml" {
        let first = std::cell::Cell::new(true);
        effect(move || {
            let body = e.body.get();
            if first.replace(false) {
                ranges.set(yaml_folds(&body));
            } else {
                set_timeout(std::time::Duration::from_millis(250), move || {
                    ranges.set(yaml_folds(&body))
                });
            }
        });
    }
    let fold = move |command| {
        if let Some(api) = code.api::<EditorApi>() {
            api.run(command);
            api.focus();
        }
    };
    let ed = &t().files.editor;
    let header = view()
        .flex_row()
        .items_center()
        .gap_3()
        .flex_wrap()
        .when(!cfg!(target_os = "android"), |v| v.child(title(ed.title)))
        .child(
            text(language.to_uppercase())
                .text_size(px(TEXT_CAPTION))
                .text_color(muted()),
        )
        .when(!loading, |v| {
            v.child(compact(ed.fold_all, !saving, move || {
                fold(EditorCommand::FoldAll)
            }))
            .child(compact(ed.unfold_all, !saving, move || {
                fold(EditorCommand::UnfoldAll)
            }))
        })
        .child(view().flex_1())
        .when(!loading, |v| {
            v.child(compact(ed.check, !saving, move || {
                let mut text = e.body.get_untracked().to_string();
                if e.crlf.get_untracked() {
                    text = text.replace("\r\n", "\n");
                }
                e.check
                    .open_draft(e.id.get_untracked(), &e.name.get_untracked(), text)
            }))
        })
        .child(action(t().common.cancel, !saving, close))
        .when(!loading, |v| {
            v.child(primary_action(
                if saving { ed.checking } else { ed.save },
                ready && !saving,
                move || {
                    if let (Some(id), Some(original)) =
                        (e.id.get_untracked(), e.hash.get_untracked())
                    {
                        let mut text = e.body.get_untracked().to_string();
                        if e.crlf.get_untracked() {
                            text = text.replace("\r\n", "\n").replace('\n', "\r\n");
                        }
                        e.saving.set(true);
                        e.notice.set(String::new());
                        submit(Operation::SaveLocal { id, original, text });
                    }
                },
            ))
        });
    let conflict = e.conflict.get();
    let compare = e.compare.get();
    let save_as_new = ed.save_as_new;
    let mut conflict_card = view()
        .flex_col()
        .gap_2()
        .child(warning(ed.source_changed))
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .gap_2()
                .child(compact(
                    if compare.is_some() {
                        ed.compare_hide
                    } else {
                        ed.compare
                    },
                    true,
                    move || e.compare(),
                ))
                .child(
                    compact(save_as_new, ready && !saving, move || {
                        // The document becomes a card of its own; the one it came from stays.
                        if let (Some(id), Some(_)) = (e.id.get_untracked(), e.hash.get_untracked())
                        {
                            let mut text = e.body.get_untracked().to_string();
                            if e.crlf.get_untracked() {
                                text = text.replace("\r\n", "\n").replace('\n', "\r\n");
                            }
                            let name: String = e.name.get_untracked().chars().take(56).collect();
                            e.saving.set(true);
                            e.notice.set(String::new());
                            submit(Operation::SaveDraftAs {
                                id,
                                text,
                                name: t().files.editor.save_as_name(&name),
                            });
                        }
                    })
                    .test_id("document-save-as"),
                ),
        );
    conflict_card = match compare {
        Some(Ok(lines)) if lines.is_empty() => conflict_card.child(subtle(ed.compare_none)),
        Some(Ok(lines)) => conflict_card.child(
            scroll()
                .max_h(px(220.))
                .flex_col()
                .gap_1()
                .children(lines.into_iter().map(subtle)),
        ),
        Some(Err(())) => conflict_card.child(subtle(ed.compare_unreadable)),
        None => conflict_card,
    };
    #[cfg(target_os = "android")]
    let header = view()
        .gap_2()
        .child(modal_header_close(ed.title, close))
        .child(header);
    let body = if loading {
        view()
            .flex_1()
            .gap_3()
            .child(header)
            .child(subtle(ed.reading))
    } else {
        view()
            .flex_1()
            .gap_3()
            .child(header)
            .child(
                view()
                    .test_id("document-text")
                    .flex_1()
                    .min_h(px(100.))
                    .rounded(px(CONTROL_RADIUS))
                    .border_1()
                    .border_color(edge())
                    .overflow_hidden()
                    .bg(control())
                    .child(
                        nsh_base::editor()
                            .component_ref(&code)
                            .accessibility_label(ed.content)
                            .language(language)
                            .tab_size(2u32)
                            .line_numbers(true)
                            .folding(true)
                            .indent_guides(true)
                            .fold_ranges(move || ranges.get())
                            .diagnostics(e.check.marks)
                            .auto_focus(true)
                            .read_only(saving)
                            .default_value(e.body.get_untracked())
                            .on_change(move |v: &nsh_base::editor::EditorChange| {
                                e.body.set(v.value.clone());
                                e.check.edited();
                            })
                            .on_selection_change(move |all: &Vec<EditorSelection>| {
                                if let Some(sel) = all.last() {
                                    e.cursor.set(sel.head);
                                }
                            })
                            .size_full(),
                    ),
            )
            .child(dynamic(move || {
                let cursor = e.cursor.get();
                subtle(e.body.with(|s| line_hint(s, cursor)))
            }))
            // A changed document is closed only after the user answered this.
            .when(e.discard.get(), |v| {
                v.child(card(
                    view()
                        .flex_row()
                        .flex_wrap()
                        .items_center()
                        .gap_3()
                        .test_id("document-discard-question")
                        .child(warning(ed.discard_hint))
                        .child(view().flex_1())
                        .child(action(ed.keep_editing, true, move || e.discard.set(false)))
                        .child(
                            danger_action(ed.discard, true, move || e.close())
                                .test_id("document-discard"),
                        ),
                ))
            })
            .when(conflict, |v| v.child(card(conflict_card)))
            // The check of the draft shows its result here, not in a second dialog.
            .when(e.check.target.get().is_some(), |v| {
                v.child(card(
                    view()
                        .flex_col()
                        .gap_2()
                        .child(
                            text(ed.check_result)
                                .font_weight(crate::ui::components::weight_semibold()),
                        )
                        .child(e.check.body()),
                ))
            })
            .when(!e.notice.get().is_empty(), |v| {
                v.child(warning(e.notice.get()))
            })
    };
    // A native close removes the editor before it can ask about unsaved text.
    // Keep the modal mounted until the document state actually closes.
    nsh_core::element::modal()
        .animation(nsh_core::ModalAnimation::None)
        .close_on_escape(false)
        .on_cancel(move || {
            e.back();
        })
        .child(crate::ui::components::modal_panel(
            1040.,
            Some(0.90),
            !saving && !e.discard.get_untracked(),
            close,
            true,
            body,
        ))
}
#[cfg(test)]
mod fold_tests {
    use super::*;
    #[component]
    fn JsonDocument() -> impl IntoElement {
        let e = Editor::new();
        e.json.set(true);
        e.body
            .set("{\n  \"rules\": [\n    \"MATCH,DIRECT\"\n  ]\n}".into());
        document(e, true)
    }
    #[test]
    fn json_keeps_original_line_numbers_when_collapsed() {
        let config = nsh_engine::EngineConfig {
            viewport: nsh_core::Size::new(px(1050.), px(720.)),
            ..nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<JsonDocument>())
        };
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.wait_for("text:3").unwrap();
        app.press(t().files.editor.fold_all).unwrap();
        app.wait_for_gone("text:3", std::time::Duration::from_secs(2))
            .unwrap();
        app.wait_for("text:5").unwrap();
        app.press(t().files.editor.unfold_all).unwrap();
        app.wait_for("text:3").unwrap();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comparison_lists_changed_paths_and_leaves_secrets_out() {
        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("a.yaml");
        let disk = "mode: rule\nproxies:\n  - {name: a, type: ss, server: 1.1.1.1, port: 443, password: old}\n\
            rules: ['MATCH,DIRECT']\n";
        std::fs::write(&source, disk).unwrap();
        let draft = "mode: global\nproxies:\n  - {name: a, type: ss, server: 1.1.1.1, port: 443, password: new}\n";
        let lines = compare_lines(&source, draft).unwrap();
        let line = |needle: &str| {
            lines
                .iter()
                .find(|l| l.contains(needle))
                .unwrap_or_else(|| panic!("{needle} missing from {lines:?}"))
                .clone()
        };
        let mode = line("mode");
        assert!(mode.contains("rule") && mode.contains("global"), "{mode}");
        // The value of a secret field never reaches the list, on either side.
        let secret = line("password");
        assert!(
            secret.contains(clashlite::features::compat::redact::REDACTED),
            "{secret}"
        );
        assert!(
            !secret.contains("old") && !secret.contains("new"),
            "{secret}"
        );
        assert!(
            line("rules").contains("MATCH,DIRECT"),
            "a removed rule is listed"
        );
        assert_eq!(compare_lines(&source, disk).unwrap(), Vec::<String>::new());
        // Nothing is guessed when a side cannot be read or parsed.
        assert!(compare_lines(&dir.path().join("missing.yaml"), "mode: rule\n").is_err());
        assert!(compare_lines(&source, "\tmode: [rule, {]\n").is_err());
    }

    #[test]
    fn a_changed_document_is_closed_only_after_its_question_is_answered() {
        #[component]
        fn DirtyDocument() -> impl IntoElement {
            use crate::ui::{Inputs, Page, mobile_nav};
            let inputs = Inputs::new();
            let page = signal(Page::Files);
            mobile_nav::listen_back(
                page,
                inputs,
                signal(false),
                signal(false),
                [signal(None), signal(None)],
            );
            let e = inputs.files;
            e.id.set(Some(4));
            e.name.set("demo".into());
            e.hash
                .set(Some(clashlite::subscriptions::file_hash("mode: rule\n")));
            e.body.set(SharedString::from("mode: global\n"));
            assert!(e.dirty());
            // As on the page: built inside a dynamic view, shown while a document is open.
            dynamic(move || {
                view()
                    .child(text(format!("destination-{:?}", page.get())))
                    .when(e.hash.get().is_some(), |v| v.child(document(e, true)))
            })
        }
        let _guard = crate::ui::tests::preview_session();
        let config = nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<DirtyDocument>());
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.wait_for("document-text").unwrap();
        app.set_environment("Android back", |env| {
            env.os = nsh_core::platform::Os::Android
        })
        .unwrap();
        app.back().unwrap();
        app.wait_for("document-discard-question").unwrap();
        app.back().unwrap();
        app.wait_for_gone(
            "document-discard-question",
            std::time::Duration::from_secs(2),
        )
        .unwrap();
        app.wait_for("document-text").unwrap();
        let ed = &t().files.editor;
        app.press(t().common.cancel).unwrap();
        app.wait_for("document-discard-question").unwrap();
        // Keeping the document closes the question only.
        app.press(ed.keep_editing).unwrap();
        app.wait_for_gone(
            "document-discard-question",
            std::time::Duration::from_secs(2),
        )
        .unwrap();
        app.wait_for("document-text").unwrap();
        app.press(t().common.cancel).unwrap();
        app.wait_for("document-discard-question").unwrap();
        app.press(ed.discard).unwrap();
        app.wait_for_gone("document-text", std::time::Duration::from_secs(2))
            .unwrap();
        app.wait_for("destination-Files").unwrap();
        app.back().unwrap();
        app.wait_for("destination-Home").unwrap();
    }

    #[test]
    fn editing_a_checked_draft_makes_its_result_stale() {
        #[component]
        fn StaleCheck() -> impl IntoElement {
            let e = Editor::new();
            // A check of a card is about the card, not the text; editing does not age it.
            e.check.open_card(7, "demo");
            e.check.edited();
            assert!(!e.check.stale.get_untracked());
            e.check
                .open_draft(Some(7), "demo", "mode: rule\n".to_owned());
            assert!(!e.check.stale.get_untracked());
            e.check.marks.set(Vec::new());
            // What the user agreed to belongs to that text; it is not carried to the next.
            e.check.acknowledge("proxy-groups[0].interface-name");
            assert_eq!(e.check.agreed(), ["proxy-groups[0].interface-name"]);
            e.check.edited();
            assert!(e.check.stale.get_untracked());
            assert!(e.check.agreed().is_empty());
            text("stale")
        }
        let config = nsh_engine::EngineConfig::new(nsh_testing::windowed_root::<StaleCheck>());
        let mut app = nsh_testing::Headless::start(config).unwrap();
        app.wait_for("stale").unwrap();
    }
}
