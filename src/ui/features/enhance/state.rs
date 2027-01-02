//! Lightweight reactive state and backend dispatchers for Plan A Enhance UI
//! (YAML Merge + JS Script).

use clashlite::features::enhance::i18n::tr;
use clashlite::session;
use nsh_core::prelude::*;
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};
use std::time::Duration;

pub(super) const YAML_TEMPLATE: &str = "# Clash YAML override (Merge)\n# Supports prepend-rules / append-rules / top-level fields\nprepend-rules:\n  - DOMAIN-SUFFIX,example.com,DIRECT\n";
pub(super) const JS_TEMPLATE: &str = "function main(config, profileName) {\n  return config;\n}\n";

pub(super) const POLL_INTERVAL: Duration = Duration::from_millis(80);
const SETTLE_TICKS: u32 = 250;

thread_local! {
    pub(super) static UI_SNAP: Signal<Value> = Owner::detached().run(|| signal(clashlite::features::enhance::snapshot()));
    static POLL_OWNER: Cell<Option<Owner>> = const { Cell::new(None) };
    static POLL_TIMER: Cell<bool> = const { Cell::new(false) };
    static POLL_SETTLE: RefCell<PollSettle> = const { RefCell::new(PollSettle::new()) };
    static OPEN_SOURCE: RefCell<Option<Option<(String, String)>>> = const { RefCell::new(None) };
    static ACTIVE_STATE: Cell<Option<EnhanceState>> = const { Cell::new(None) };
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum EnhanceView {
    List,
    Editor,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum EditKind {
    Merge,
    Script,
}

impl EditKind {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            EditKind::Merge => "merge",
            EditKind::Script => "script",
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct EnhanceState {
    pub view: Signal<EnhanceView>,
    pub selected_source_id: Signal<String>,
    pub panel_width: Signal<f32>,
    pub pending_delete_id: Signal<Option<String>>,
    pub pending_apply: Signal<bool>,
    pub status_msg: Signal<String>,
    pub status_is_error: Signal<bool>,

    // Editor draft fields
    pub edit_id: Signal<Option<String>>,
    pub edit_kind: Signal<EditKind>,
    pub edit_name: Signal<String>,
    pub edit_scope_global: Signal<bool>,
    pub edit_source: Signal<String>,
    pub edit_expanded: Signal<bool>,
    pub edit_cursor: Signal<(u32, u32)>,
    pub draft_error: Signal<String>,
}

impl EnhanceState {
    pub(super) fn new(opened_source: Option<(String, String)>) -> Self {
        let sources = normal_sources();
        let initial_source = opened_source
            .map(|(id, _)| id)
            .filter(|id| sources.iter().any(|(sid, _)| sid == id))
            .or_else(|| {
                let s = session::status();
                s.library
                    .cards
                    .iter()
                    .find(|c| {
                        c.active
                            && !c
                                .draft
                                .as_ref()
                                .is_some_and(|(k, _)| k.starts_with("enhanced:"))
                    })
                    .map(|c| c.id.to_string())
            })
            .or_else(|| sources.first().map(|(id, _)| id.clone()))
            .unwrap_or_default();

        Self {
            view: signal(EnhanceView::List),
            selected_source_id: signal(initial_source),
            panel_width: signal(812.),
            pending_delete_id: signal(None),
            pending_apply: signal(false),
            status_msg: signal(String::new()),
            status_is_error: signal(false),
            edit_id: signal(None),
            edit_kind: signal(EditKind::Merge),
            edit_name: signal(String::new()),
            edit_scope_global: signal(true),
            edit_source: signal(String::new()),
            edit_expanded: signal(false),
            edit_cursor: signal((1, 1)),
            draft_error: signal(String::new()),
        }
    }

    pub(super) fn open_new(self, kind: EditKind) {
        self.edit_id.set(None);
        self.edit_kind.set(kind);
        self.edit_name.set(String::new());
        self.edit_scope_global
            .set(self.selected_source_id.get_untracked().is_empty());
        self.edit_source.set(match kind {
            EditKind::Merge => YAML_TEMPLATE.to_owned(),
            EditKind::Script => JS_TEMPLATE.to_owned(),
        });
        self.edit_expanded.set(false);
        self.edit_cursor.set((1, 1));
        self.draft_error.set(String::new());
        self.view.set(EnhanceView::Editor);
    }

    pub(super) fn open_edit(self, item: &Value) {
        let id = item["id"].as_str().unwrap_or_default().to_owned();
        let kind = if item["kind"].as_str() == Some("script") {
            EditKind::Script
        } else {
            EditKind::Merge
        };
        let name = item["name"].as_str().unwrap_or_default().to_owned();
        let is_global = item["scope"].as_str() != Some("profile");
        let body = if kind == EditKind::Script {
            item["definition"]["source"]
                .as_str()
                .unwrap_or(JS_TEMPLATE)
                .to_owned()
        } else {
            serde_yaml::to_string(&item["definition"]).unwrap_or_else(|_| YAML_TEMPLATE.to_owned())
        };
        self.edit_id.set(Some(id));
        self.edit_kind.set(kind);
        self.edit_name.set(name);
        self.edit_scope_global.set(is_global);
        self.edit_source.set(body);
        self.edit_expanded.set(false);
        self.edit_cursor.set((1, 1));
        self.draft_error.set(String::new());
        self.view.set(EnhanceView::Editor);
    }
}

pub(crate) fn open(source: Option<(String, String)>) {
    OPEN_SOURCE.with(|cell| *cell.borrow_mut() = Some(source));
}

pub(super) fn take_open_source() -> Option<(String, String)> {
    OPEN_SOURCE.with(|cell| cell.borrow_mut().take().flatten())
}

pub(super) fn register_active_state(st: EnhanceState) {
    ACTIVE_STATE.with(|cell| cell.set(Some(st)));
}

pub(super) fn current_active_state() -> Option<EnhanceState> {
    ACTIVE_STATE.with(Cell::get)
}

pub(super) fn snapshot() -> Value {
    UI_SNAP.with(|sig| sig.get())
}

pub(super) fn normal_sources() -> Vec<(String, String)> {
    session::status()
        .library
        .cards
        .iter()
        .filter(|c| {
            !c.draft
                .as_ref()
                .is_some_and(|(k, _)| k.starts_with("enhanced:"))
        })
        .map(|c| (c.id.to_string(), c.name.clone()))
        .collect()
}

pub(super) fn source_name(id: &str) -> String {
    let raw = id.strip_prefix("native-").unwrap_or(id);
    normal_sources()
        .into_iter()
        .find(|(sid, _)| sid == raw)
        .map(|(_, name)| name)
        .unwrap_or_else(|| raw.to_owned())
}

pub(super) fn preview_target_profile(source_id: &str) -> Option<String> {
    if source_id.is_empty() {
        None
    } else if source_id.starts_with("native-") {
        Some(source_id.to_owned())
    } else {
        Some(format!("native-{source_id}"))
    }
}

#[derive(Default)]
pub(super) struct PollSettle {
    baseline: Option<Value>,
    remaining: u32,
}

impl PollSettle {
    pub(super) const fn new() -> Self {
        Self {
            baseline: None,
            remaining: 0,
        }
    }

    pub(super) fn kick(&mut self, baseline: &Value, ticks: u32) {
        self.baseline = Some(baseline.clone());
        self.remaining = ticks;
    }

    pub(super) fn on_snapshot(&mut self, snap: &Value) -> Option<Duration> {
        if let Some(delay) = poll_delay(snap) {
            self.baseline = Some(snap.clone());
            self.remaining = SETTLE_TICKS;
            return Some(delay);
        }
        if self.remaining == 0 {
            self.baseline = None;
            return None;
        }
        if self
            .baseline
            .as_ref()
            .is_some_and(|b| snapshot_differs(b, snap))
        {
            self.baseline = None;
            self.remaining = 0;
            return None;
        }
        self.remaining = self.remaining.saturating_sub(1);
        if self.remaining == 0 {
            self.baseline = None;
            None
        } else {
            Some(POLL_INTERVAL)
        }
    }
}

pub(super) fn snapshot_differs(a: &Value, b: &Value) -> bool {
    a != b
}

pub(super) fn poll_delay(snap: &Value) -> Option<Duration> {
    let status = snap["preview"]["status"].as_str();
    matches!(status, Some("running" | "cancelling")).then_some(POLL_INTERVAL)
}

fn refresh_ui_snapshot(next: Value) {
    let changed = UI_SNAP.with(|sig| {
        if snapshot_differs(&sig.get_untracked(), &next) {
            sig.set(next.clone());
            true
        } else {
            false
        }
    });
    if changed {
        handle_auto_apply(&next);
    }
}

/// Completes the one-click "Apply to subscription" flow automatically once the
/// backend preview settles into `ready` (confirm + activate) or `failed`.
fn handle_auto_apply(snap: &Value) {
    let Some(st) = current_active_state() else {
        return;
    };
    if !st.pending_apply.get_untracked() {
        return;
    }
    let status = snap["preview"]["status"].as_str().unwrap_or("");
    match status {
        "ready" => {
            st.pending_apply.set(false);
            let target = preview_target_profile(&st.selected_source_id.get_untracked());
            send("confirm", json!({}), target.as_deref());
            send("activate", json!({}), target.as_deref());
            st.status_is_error.set(false);
            st.status_msg.set(tr("enhance.ui.last_ok").to_owned());
        }
        "failed" | "cancelled" => {
            st.pending_apply.set(false);
            let err = snap["preview"]["diagnostics"]
                .as_array()
                .and_then(|a| a.first())
                .and_then(|d| d["code"].as_str().map(tr).or_else(|| d["message"].as_str()))
                .unwrap_or_else(|| tr("enhance.preview.failed"));
            st.status_is_error.set(true);
            st.status_msg.set(err.to_owned());
        }
        _ => {}
    }
}

fn schedule_poll(owner: Owner, delay: Duration) {
    POLL_TIMER.with(|cell| cell.set(true));
    owner.run(move || {
        set_timeout(delay, move || {
            let snap = clashlite::features::enhance::snapshot();
            refresh_ui_snapshot(snap.clone());
            let next = POLL_SETTLE.with(|s| s.borrow_mut().on_snapshot(&snap));
            if let Some(wait) = next {
                schedule_poll(owner, wait);
            } else {
                POLL_TIMER.with(|cell| cell.set(false));
            }
        });
    });
}

pub(super) fn arm_polling() {
    let owner = POLL_OWNER.with(|cell| {
        if let Some(existing) = cell.get() {
            existing
        } else {
            let fresh = Owner::detached();
            cell.set(Some(fresh));
            fresh
        }
    });
    let snap = clashlite::features::enhance::snapshot();
    refresh_ui_snapshot(snap.clone());
    if poll_delay(&snap).is_some() && !POLL_TIMER.with(Cell::get) {
        schedule_poll(owner, POLL_INTERVAL);
    }
}

pub(super) fn send(action: &str, payload: Value, profile_id: Option<&str>) {
    let snap = clashlite::features::enhance::snapshot();
    let revision = snap["revision"].as_u64().unwrap_or(0);
    crate::ui_shared::features::send_command(
        "enhance",
        "nsh",
        action,
        profile_id.map(str::to_owned),
        revision,
        payload,
    );
    refresh_ui_snapshot(clashlite::features::enhance::snapshot());
    POLL_SETTLE.with(|s| s.borrow_mut().kick(&snap, SETTLE_TICKS));
    if !POLL_TIMER.with(Cell::get) {
        let owner = POLL_OWNER.with(|cell| {
            cell.get().unwrap_or_else(|| {
                let fresh = Owner::detached();
                cell.set(Some(fresh));
                fresh
            })
        });
        schedule_poll(owner, Duration::ZERO);
    }
}
