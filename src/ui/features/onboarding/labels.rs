//! Onboarding label, error and diagnostic rendering helpers.

use super::ViewState;
use super::i18n::{tr, trf};
use crate::ui::components::{
    BTN_H, CONTROL_RADIUS, TEXT_CAPTION as CAPTION, TEXT_SMALL, accent, action, control,
    danger_color, edge, ink, muted, surface_alt, tag, warn_color,
};
use clashlite::features::common::{Diagnostic, FeaturePhase, Severity};
use clashlite::features::onboarding::{Category, LoopbackStatus, Snapshot, SourceKind, Stage};
use nsh_base::input;
use nsh_core::prelude::*;

pub(super) fn kind_key(kind: SourceKind) -> &'static str {
    match kind {
        SourceKind::VergeRev => "verge_rev",
        SourceKind::FlClash => "fl_clash",
        SourceKind::LiteBackup => "lite_backup",
        SourceKind::GenericYaml => "generic_yaml",
        SourceKind::Url => "url",
        SourceKind::Folder => "folder",
        SourceKind::Skip => "skip",
    }
}

pub(super) fn category_key(category: Category) -> &'static str {
    match category {
        Category::Subscription => "subscription",
        Category::Group => "group",
        Category::Enhancement => "enhancement",
        Category::Network => "network",
        Category::Preference => "preference",
    }
}

pub(super) fn phase_key(phase: FeaturePhase) -> &'static str {
    match phase {
        FeaturePhase::Waiting => "waiting",
        FeaturePhase::Fetch => "fetch",
        FeaturePhase::Parse => "parse",
        FeaturePhase::Enhance => "enhance",
        FeaturePhase::Validate => "validate",
        FeaturePhase::Confirm => "confirm",
        FeaturePhase::Apply => "apply",
        FeaturePhase::Done => "done",
        FeaturePhase::Failed => "failed",
        FeaturePhase::Cancelled => "cancelled",
    }
}

pub(super) fn severity_key(severity: Severity) -> &'static str {
    match severity {
        Severity::Info => "severity_info",
        Severity::Warning => "severity_warning",
        Severity::Error => "severity_error",
        Severity::Blocking => "severity_blocking",
    }
}

pub(super) fn severity_color(severity: Severity) -> AdaptiveColor {
    match severity {
        Severity::Info => accent(),
        Severity::Warning => warn_color(),
        Severity::Error | Severity::Blocking => danger_color(),
    }
}

pub(super) fn loopback_key(status: LoopbackStatus) -> &'static str {
    match status {
        LoopbackStatus::NotChecked => "not_checked",
        LoopbackStatus::Passed => "passed",
        LoopbackStatus::Failed => "failed",
    }
}

pub(super) fn stage_step(stage: Stage) -> Option<(u32, u32)> {
    match stage {
        Stage::Welcome | Stage::Source => Some((1, 5)),
        Stage::Select => Some((2, 5)),
        Stage::Review => Some((3, 5)),
        Stage::Validate | Stage::Commit => Some((4, 5)),
        Stage::Result => Some((5, 5)),
        _ => None,
    }
}

pub(super) fn bounded(value: &str, max: usize) -> String {
    if value.chars().count() <= max {
        value.to_owned()
    } else {
        value.chars().take(max).collect::<String>() + "…"
    }
}

pub(super) fn known_error(code: &str) -> Option<String> {
    let key = format!("errors.codes.{code}");
    let value = tr(&key);
    if value != key {
        return Some(value);
    }
    // The native migration transaction answers with its own codes; the adapter prefixes
    // them and its reasons already have a translation.
    code.strip_prefix("host_").and_then(|native| {
        let value = clashlite::features::migration::native::diag_text(native);
        let unknown = clashlite::features::migration::locale::tr("diag.unknown_error");
        (value != unknown).then_some(value)
    })
}

/// Whether the import will also change which configuration is enabled.
pub(super) fn enables_configuration(snapshot: &Snapshot) -> bool {
    snapshot
        .choices
        .iter()
        .any(|c| c.selected && c.id.starts_with("activate:"))
}

pub(super) fn diag_title(code: &str) -> String {
    known_error(code).unwrap_or_else(|| tr("diagnostics.unknown_code"))
}

pub(super) fn input_problem(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        Some(tr("source.empty_input"))
    } else if trimmed.len() > 8192 {
        Some(tr("source.too_long"))
    } else if trimmed.chars().any(|c| c == '\0') {
        Some(tr("source.nul"))
    } else {
        None
    }
}

pub(super) fn url_problem(value: &str) -> Option<String> {
    input_problem(value).or_else(|| {
        let trimmed = value.trim();
        (!trimmed.starts_with("https://") && !trimmed.starts_with("http://"))
            .then(|| tr("source.url_invalid"))
    })
}

pub(super) fn diag_search_blob(d: &Diagnostic, title: &str) -> String {
    format!(
        "{} {} {} {} {}",
        d.code,
        d.path,
        d.message,
        title,
        tr(&format!("diagnostics.{}", severity_key(d.severity)))
    )
    .to_lowercase()
}

pub(super) fn diagnostic_el(d: &Diagnostic) -> AnyElement {
    let title = diag_title(&d.code);
    let mut row = view()
        .flex_col()
        .gap_1()
        .w_full()
        .min_w(px(0.))
        .p_2()
        .rounded(px(CONTROL_RADIUS))
        .bg(surface_alt())
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .items_center()
                .gap_2()
                .child(
                    text(title.clone())
                        .text_size(px(TEXT_SMALL))
                        .text_color(ink())
                        .font_weight(FontWeight::MEDIUM),
                )
                .child(tag(
                    tr(&format!("diagnostics.{}", severity_key(d.severity))),
                    severity_color(d.severity),
                )),
        );
    let message = bounded(d.message.trim(), 600);
    if !message.is_empty() && message != title {
        row = row.child(text(message).text_size(px(TEXT_SMALL)).text_color(muted()));
    }
    if !d.path.trim().is_empty() {
        row = row.child(
            text(trf("diagnostics.path", &[("path", &bounded(&d.path, 200))]))
                .text_size(px(CAPTION))
                .text_color(muted()),
        );
    }
    let mut meta = trf("diagnostics.code", &[("code", &d.code)]);
    if d.retryable {
        meta.push_str(" · ");
        meta.push_str(&tr("diagnostics.retryable"));
    }
    row.child(text(meta).text_size(px(CAPTION)).text_color(muted()))
        .into_element()
}

pub(super) fn diag_results(id: &str, items: &[Diagnostic], ui: ViewState) -> AnyElement {
    let query = ui.diag_filter.get().trim().to_lowercase();
    let filtered: Vec<&Diagnostic> = items
        .iter()
        .filter(|d| query.is_empty() || diag_search_blob(d, &diag_title(&d.code)).contains(&query))
        .collect();
    let expanded = ui.expanded.get();
    let limit = if expanded { usize::MAX } else { 12 };
    let count = filtered.len().to_string();
    let mut out = view().flex_col().gap_2().w_full().min_w(px(0.)).child(
        text(trf("diagnostics.summary_count", &[("count", &count)]))
            .text_size(px(CAPTION))
            .text_color(muted()),
    );
    if items.is_empty() {
        return out
            .child(
                text(tr("diagnostics.none"))
                    .text_size(px(TEXT_SMALL))
                    .text_color(muted()),
            )
            .into_element();
    }
    if filtered.is_empty() {
        out = out.child(
            text(tr("diagnostics.unavailable"))
                .text_size(px(TEXT_SMALL))
                .text_color(muted()),
        );
    } else {
        let mut list = view().flex_col().gap_2().w_full().min_w(px(0.));
        for d in filtered.iter().take(limit) {
            list = list.child(diagnostic_el(d));
        }
        out = out.child(
            scroll()
                .test_id(&format!("onboarding-diag-scroll-{id}"))
                .w_full()
                .min_w(px(0.))
                .max_h(px(240.))
                .scrollbar(true)
                .child(list),
        );
    }
    if filtered.len() > 12 {
        let ui_copy = ui;
        out = out.child(
            action(
                &tr(if expanded {
                    "diagnostics.show_less"
                } else {
                    "diagnostics.show_more"
                }),
                true,
                move || ui_copy.expanded.set(!expanded),
            )
            .test_id(&format!("onboarding-diag-toggle-{id}"))
            .accessibility_label(tr(if expanded {
                "diagnostics.show_less"
            } else {
                "diagnostics.show_more"
            })),
        );
    }
    out.into_element()
}

pub(super) fn diagnostic_section(
    id: &str,
    title: &str,
    items: &[Diagnostic],
    ui: ViewState,
) -> AnyElement {
    let mut section = view().flex_col().gap_2().w_full().min_w(px(0.)).child(
        text(title.to_owned())
            .text_size(px(TEXT_SMALL))
            .text_color(ink())
            .font_weight(FontWeight::MEDIUM),
    );
    if items.len() > 4 {
        section = section.child(
            input()
                .test_id(&format!("onboarding-diag-filter-{id}"))
                .label(tr("diagnostics.filter_placeholder"))
                .value(move || ui.diag_filter.get())
                .on_change(move |v: &str| {
                    ui.diag_filter.set(v.to_owned());
                    ui.expanded.set(false);
                })
                .placeholder(tr("diagnostics.filter_placeholder"))
                .flex_1()
                .w_full()
                .min_w(px(0.))
                .h(px(BTN_H))
                .rounded(px(CONTROL_RADIUS))
                .border_1()
                .border_color(edge())
                .bg(control())
                .px_3(),
        );
    }
    let owned_id = id.to_owned();
    let owned_items = items.to_vec();
    section
        .child(dynamic(move || diag_results(&owned_id, &owned_items, ui)))
        .into_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use clashlite::features::onboarding::ChoiceView;

    #[test]
    fn stage_step_maps_each_stage_to_its_progress_position() {
        let cases = [
            (Stage::Welcome, Some((1, 5))),
            (Stage::Source, Some((1, 5))),
            (Stage::Select, Some((2, 5))),
            (Stage::Review, Some((3, 5))),
            (Stage::Validate, Some((4, 5))),
            (Stage::Commit, Some((4, 5))),
            (Stage::Result, Some((5, 5))),
            (Stage::Empty, None),
            (Stage::Error, None),
            (Stage::CancelPending, None),
            (Stage::Recovery, None),
            (Stage::Skipped, None),
        ];
        for (stage, expected) in cases {
            assert_eq!(stage_step(stage), expected, "{stage:?}");
        }
    }

    #[test]
    fn bounded_truncates_by_characters_not_bytes() {
        assert_eq!(bounded("", 0), "");
        assert_eq!(bounded("", 4), "");
        assert_eq!(bounded("abc", 3), "abc");
        assert_eq!(bounded("abcd", 3), "abc…");
        assert_eq!(bounded("a", 0), "…");
        // Multi-byte characters count once each, so the cut never splits one.
        assert_eq!(bounded("héllo", 3), "hél…");
        assert_eq!(bounded("éééé", 4), "éééé");
        assert_eq!(bounded("ééééé", 4), "éééé…");
    }

    #[test]
    fn input_problem_enforces_the_backend_length_contract() {
        assert!(input_problem("").is_some());
        assert!(input_problem("  \t ").is_some());
        assert!(input_problem(&"x".repeat(8192)).is_none());
        assert!(input_problem(&"x".repeat(8193)).is_some());
        // The limit is on trimmed byte length, matching the backend check.
        assert!(input_problem(&"é".repeat(4096)).is_none());
        assert!(input_problem(&"é".repeat(4097)).is_some());
        assert!(input_problem(&format!("  {}  ", "x".repeat(8192))).is_none());
        assert!(input_problem("a\0b").is_some());
        assert!(input_problem("  C:\\synthetic-fixture.yaml  ").is_none());
    }

    #[test]
    fn url_problem_requires_an_http_url_after_the_input_checks() {
        assert!(url_problem("").is_some());
        assert!(url_problem("   ").is_some());
        assert!(url_problem("https://example.com/feed.yaml").is_none());
        assert!(url_problem("http://127.0.0.1/feed.yaml").is_none());
        assert!(url_problem("  https://example.com/feed.yaml  ").is_none());
        assert!(url_problem("ftp://example.com/feed.yaml").is_some());
        assert!(url_problem("example.com/feed.yaml").is_some());
        assert!(url_problem("http:/example.com").is_some());
        let long = format!("https://example.com/{}", "x".repeat(8192));
        assert!(url_problem(&long).is_some());
        assert!(url_problem("https://example.com/\0").is_some());
    }

    fn choice(id: &str, selected: bool) -> ChoiceView {
        ChoiceView {
            id: id.to_owned(),
            label: id.to_owned(),
            detail: String::new(),
            category: Category::Subscription,
            selected,
            enabled: true,
            danger: false,
            requires: Vec::new(),
        }
    }

    #[test]
    fn enables_configuration_only_for_a_selected_activate_choice() {
        let mut snapshot = Snapshot::default();
        assert!(!enables_configuration(&snapshot));

        snapshot.choices = vec![choice("activate:profile-1", false)];
        assert!(!enables_configuration(&snapshot));

        snapshot.choices = vec![choice("activate:profile-1", true)];
        assert!(enables_configuration(&snapshot));

        snapshot.choices = vec![choice("profile-1", true), choice("activate", true)];
        assert!(!enables_configuration(&snapshot));

        snapshot.choices = vec![
            choice("other:profile-1", true),
            choice("activate:profile-2", true),
        ];
        assert!(enables_configuration(&snapshot));
    }

    #[test]
    fn diag_search_blob_lowercases_code_path_message_title_and_severity() {
        let d = Diagnostic::new(
            "Mixed_Code",
            "Proxies/Group-One",
            Severity::Warning,
            "Something Failed",
        );
        let blob = diag_search_blob(&d, "A Title");
        assert_eq!(blob, blob.to_lowercase());
        for needle in [
            "mixed_code",
            "proxies/group-one",
            "something failed",
            "a title",
        ] {
            assert!(blob.contains(needle), "{needle} missing from {blob:?}");
        }
        assert!(blob.starts_with("mixed_code proxies/group-one something failed a title "));

        let empty = Diagnostic::new("", "", Severity::Info, "");
        let empty_blob = diag_search_blob(&empty, "");
        assert_eq!(empty_blob, empty_blob.to_lowercase());
        assert!(!empty_blob.contains("mixed_code"));
    }
}
