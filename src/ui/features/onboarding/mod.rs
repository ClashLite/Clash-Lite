//! Read-only onboarding panel. Backend owns all progress; every control only emits a typed intent.
mod i18n;
mod labels;
mod steps;

#[cfg(test)]
use crate::ui::components::action;
use crate::ui::components::{
    TEXT_BODY, TEXT_CAPTION, TEXT_CAPTION as CAPTION, TEXT_PAGE, TEXT_SMALL, TEXT_TITLE, accent,
    card, card_tinted, danger_color, dialog_footer, ink, muted, selected_edge, selected_fill,
    surface_alt, task_action,
};
use clashlite::features::common::{FeatureCommand, RequestEnvelope};
use clashlite::features::onboarding::{Category, ErrorView, Snapshot, SourceKind, Stage};
#[cfg(not(test))]
use clashlite::service::Message;
use i18n::{tr, trf};
#[cfg(test)]
use labels::input_problem;
use labels::{bounded, diag_title, stage_step};
use nsh_core::prelude::*;
use serde_json::{Value, json};
use std::cell::RefCell;
use std::sync::atomic::{AtomicU64, Ordering};
use steps::{
    cancel_pending_view, commit_view, empty_view, error_view, recovery_view, result_view,
    review_view, select_view, skipped_view, source_view, validate_view, welcome_view,
};

const KINDS: [SourceKind; 6] = [
    SourceKind::VergeRev,
    SourceKind::FlClash,
    SourceKind::LiteBackup,
    SourceKind::GenericYaml,
    SourceKind::Url,
    SourceKind::Folder,
];
const CATEGORIES: [Category; 5] = [
    Category::Subscription,
    Category::Group,
    Category::Enhancement,
    Category::Network,
    Category::Preference,
];

#[derive(Clone, Copy)]
struct ViewState {
    source: Signal<SourceKind>,
    source_touched: Signal<bool>,
    input: Signal<String>,
    filter: Signal<String>,
    category: Signal<Option<Category>>,
    diag_filter: Signal<String>,
    expanded: Signal<bool>,
    confirm_reset: Signal<bool>,
    copy_status: Signal<String>,
}

thread_local! {
    static VIEW: RefCell<Option<ViewState>> = const { RefCell::new(None) };
}

fn view_state() -> ViewState {
    VIEW.with(|cell| {
        if let Some(state) = *cell.borrow() {
            return state;
        }
        // These fields deliberately outlive the workbench's dynamic regions.
        // Creating them under the first panel's owner disposed every signal as soon
        // as the page rerendered, so the next stage panicked on its first read.
        // A detached owner keeps the view state alive for the application graph.
        let state = Owner::detached().run(|| ViewState {
            source: signal(SourceKind::GenericYaml),
            source_touched: signal(false),
            input: signal(String::new()),
            filter: signal(String::new()),
            category: signal(None::<Category>),
            diag_filter: signal(String::new()),
            expanded: signal(false),
            confirm_reset: signal(false),
            copy_status: signal(String::new()),
        });
        *cell.borrow_mut() = Some(state);
        state
    })
}

static REQUEST_SEQ: AtomicU64 = AtomicU64::new(1);

fn snapshot_now() -> Option<Snapshot> {
    let s = clashlite::features::onboarding::snapshot_typed();
    (s.schema != 0).then_some(s)
}

/// UI sends only intent and a revision. The backend validates both and owns every write.
fn dispatch(action: &'static str, payload: Value) {
    let Some(snapshot) = snapshot_now() else {
        return;
    };
    let seq = REQUEST_SEQ.fetch_add(1, Ordering::Relaxed);
    let envelope = RequestEnvelope::new(
        format!("ui-{}-{seq}", std::process::id()),
        None,
        snapshot.revision,
    );
    let command = FeatureCommand::new("onboarding", action, envelope, payload);
    #[cfg(test)]
    {
        TEST_INBOX
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .push(command);
    }
    #[cfg(not(test))]
    {
        clashlite::session::send(Message::Feature(command));
    }
}

/// Starts a new import when the previous one is finished or was skipped. An unfinished
/// transaction keeps its recovery view.
pub(in crate::ui) fn begin() {
    if let Some(snapshot) = snapshot_now()
        && !snapshot.busy
        && matches!(
            snapshot.stage,
            Stage::Skipped | Stage::Empty | Stage::Welcome | Stage::Result
        )
    {
        dispatch("begin", json!({}));
    }
}

/// Leaving the page before anything was imported counts as skipping, so the first-run
/// prompt does not come back on every start. A running import or its result is kept.
pub(in crate::ui) fn leave() {
    if let Some(snapshot) = snapshot_now()
        && !snapshot.busy
        && matches!(
            snapshot.stage,
            Stage::Welcome
                | Stage::Source
                | Stage::Select
                | Stage::Review
                | Stage::Validate
                | Stage::Error
        )
    {
        dispatch("skip", json!({}));
    }
}

fn spawn_dialog(fut: impl std::future::Future<Output = ()> + 'static) {
    Owner::detached().run(move || {
        spawn(fut);
    });
}

#[cfg(test)]
static TEST_INBOX: std::sync::Mutex<Vec<FeatureCommand>> = std::sync::Mutex::new(Vec::new());
#[cfg(test)]
fn test_clear_inbox() {
    TEST_INBOX.lock().unwrap_or_else(|e| e.into_inner()).clear();
}
#[cfg(test)]
fn test_take_inbox() -> Vec<FeatureCommand> {
    std::mem::take(&mut *TEST_INBOX.lock().unwrap_or_else(|e| e.into_inner()))
}

pub(crate) fn panel() -> AnyElement {
    let ui = view_state();
    dynamic(move || {
        let Some(snapshot) = snapshot_now() else {
            return loading_view();
        };
        render(snapshot, ui)
    })
    .into_element()
}

fn loading_view() -> AnyElement {
    card(
        view().flex_col().gap_2().child(
            text(tr("loading"))
                .text_size(px(TEXT_BODY))
                .text_color(muted()),
        ),
    )
    .test_id("onboarding-loading")
    .into_element()
}

fn notice_banner(code: &str) -> AnyElement {
    let key = format!("notice.{code}");
    let value = tr(&key);
    let localized = if value == key {
        tr("notice.generic")
    } else {
        value
    };
    card_tinted(
        selected_fill(),
        selected_edge(),
        view().child(text(localized).text_size(px(TEXT_SMALL)).text_color(ink())),
    )
    .test_id("onboarding-notice")
    .into_element()
}

fn error_banner(error: &ErrorView) -> AnyElement {
    let title = diag_title(&error.code);
    let mut body = view()
        .flex_col()
        .gap_1()
        .child(
            text(tr("errors.title"))
                .text_size(px(TEXT_TITLE))
                .text_color(danger_color())
                .font_weight(FontWeight::MEDIUM),
        )
        .child(text(title).text_size(px(TEXT_BODY)).text_color(ink()))
        .child(
            text(if error.retryable {
                tr("errors.retryable")
            } else {
                tr("errors.non_retryable")
            })
            .text_size(px(TEXT_SMALL))
            .text_color(muted()),
        )
        .child(
            text(trf("diagnostics.code", &[("code", &error.code)]))
                .text_size(px(CAPTION))
                .text_color(muted()),
        );
    if !error.key.is_empty() {
        body = body.child(
            text(bounded(&error.key, 120))
                .text_size(px(CAPTION))
                .text_color(muted()),
        );
    }
    card_tinted(surface_alt(), danger_color(), body)
        .test_id("onboarding-error")
        .into_element()
}

fn header(snapshot: &Snapshot) -> AnyElement {
    let mut head = view()
        .flex_col()
        .gap_1()
        .w_full()
        .min_w(px(0.))
        .child(
            text(tr("eyebrow"))
                .text_size(px(TEXT_CAPTION))
                .text_color(accent())
                .font_weight(FontWeight::MEDIUM),
        )
        .child(
            text(tr("title"))
                .text_size(px(TEXT_PAGE))
                .text_color(ink())
                .font_weight(FontWeight::MEDIUM),
        )
        .child(
            text(tr("subtitle"))
                .text_size(px(TEXT_SMALL))
                .text_color(muted()),
        );
    if let Some((current, total)) = stage_step(snapshot.stage) {
        head = head.child(
            text(trf(
                "step",
                &[
                    ("current", &current.to_string()),
                    ("total", &total.to_string()),
                ],
            ))
            .text_size(px(TEXT_CAPTION))
            .text_color(muted()),
        );
    }
    head.into_element()
}

fn render(snapshot: Snapshot, ui: ViewState) -> AnyElement {
    let mut page = view()
        .test_id("onboarding-panel")
        .flex_col()
        .gap_3()
        .w_full()
        .min_w(px(0.))
        .child(header(&snapshot));
    if let Some(notice) = snapshot.notice.as_deref() {
        page = page.child(notice_banner(notice));
    }
    if let Some(error) = snapshot.error.as_ref() {
        page = page.child(error_banner(error));
    }
    let body = match snapshot.stage {
        Stage::Welcome => welcome_view(),
        Stage::Skipped => skipped_view(),
        Stage::Source => source_view(&snapshot, ui),
        Stage::Select => select_view(&snapshot, ui),
        Stage::Review => review_view(&snapshot, ui),
        Stage::Validate => validate_view(&snapshot, ui),
        Stage::Commit => commit_view(),
        Stage::Result => result_view(&snapshot),
        Stage::Recovery => recovery_view(&snapshot, ui),
        Stage::Error => error_view(&snapshot),
        Stage::Empty => empty_view(),
        Stage::CancelPending => cancel_pending_view(),
    };
    page = page.child(body);
    // The workbench already owns the page scroll container. A nested flex_1 scroll has no
    // bounded height there and collapses its content to one clipped row, so keep this view at
    // natural content height and let the host scroll the whole page.
    let root = view()
        .test_id("onboarding-frame")
        .flex_col()
        .w_full()
        .min_w(px(0.))
        .child(page);
    root.into_element()
}

fn title_line(title: String, subtitle: Option<String>) -> AnyElement {
    let mut col = view().flex_col().gap_1().w_full().min_w(px(0.)).child(
        text(title)
            .text_size(px(TEXT_TITLE))
            .text_color(ink())
            .font_weight(FontWeight::MEDIUM),
    );
    if let Some(sub) = subtitle {
        col = col.child(text(sub).text_size(px(TEXT_SMALL)).text_color(muted()));
    }
    col.into_element()
}

fn simple_button(
    label: &str,
    id: &str,
    enabled: bool,
    primary: bool,
    action: &'static str,
    payload: Value,
) -> AnyElement {
    let payload = std::rc::Rc::new(payload);
    let press = move || dispatch(action, (*payload).clone());
    task_action(label, enabled, false, primary, press)
        .test_id(id)
        .into_element()
}

fn footer(items: Vec<AnyElement>) -> AnyElement {
    dialog_footer(items).into_element()
}

#[cfg(test)]
mod tests;
