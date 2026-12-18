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

pub(super) fn document(e: Editor, ready: bool) -> impl IntoElement {
    let saving = e.saving.get();
    let loading = e.loading.get();
    let close = move || {
        if !e.saving.get_untracked() {
            e.close()
        }
    };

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
        .child(title(ed.title))
        .child(status_badge(language.to_uppercase(), accent(), false))
        .when(!loading, |v| {
            v.child(compact(ed.fold_all, !saving, move || {
                fold(EditorCommand::FoldAll)
            }))
            .child(compact(ed.unfold_all, !saving, move || {
                fold(EditorCommand::UnfoldAll)
            }))
        })
        .child(view().flex_1())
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
                    .border_color(rgb(edge()))
                    .overflow_hidden()
                    .bg(rgb(control()))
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
                            .auto_focus(true)
                            .read_only(saving)
                            .default_value(e.body.get_untracked())
                            .on_change(move |v: &SharedString| e.body.set(v.clone()))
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
            .when(!e.notice.get().is_empty(), |v| {
                v.child(warning(e.notice.get()))
            })
    };
    modal_shell(1040., Some(0.90), !saving, close, body)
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
