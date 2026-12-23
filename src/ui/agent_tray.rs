//! Native AppKit tray for the macOS agent process.
//!
//! The agent owns the service and kernel but no window. Running the NSH
//! runtime just to hold a tray menu cost a fixed footprint on every launch,
//! so this module runs a bare `NSApplication` with an `NSStatusItem`. The
//! menu is rebuilt from a fresh service snapshot each time it opens (same
//! actions as the former NSH `agent_menu`), and a 250ms timer drives the
//! two-line speed readout and quit forwarding. The speed icon still goes
//! through `macos.m`'s `lite_set_tray_speed`, which captures whichever
//! status item this process creates.

use crate::commands::{self, can_start};
use crate::i18n::t;
use crate::preferences::Page;
use crate::service::{Action, Message, Phase, Status};
use crate::session;
use std::cell::RefCell;
use std::sync::atomic::Ordering;

#[derive(Clone, Debug, PartialEq)]
enum AgentAction {
    OpenApp,
    Show(Page),
    ShowChecks(Page),
    Start,
    Stop,
    SetMode(crate::proxy::ProxyMode),
    /// Resolved against a fresh status at click time, like the old closures.
    Command(String),
    Toggle(&'static str),
    ToggleSpeed,
    Reveal(&'static str),
    Quit,
}

#[derive(Clone, Debug)]
struct MenuSpec {
    title: String,
    checked: bool,
    disabled: bool,
    action: Option<AgentAction>,
    separator: bool,
    children: Vec<MenuSpec>,
}

impl MenuSpec {
    fn item(title: impl Into<String>, action: AgentAction) -> Self {
        Self {
            title: title.into(),
            checked: false,
            disabled: false,
            action: Some(action),
            separator: false,
            children: Vec::new(),
        }
    }
    fn label(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            checked: false,
            disabled: true,
            action: None,
            separator: false,
            children: Vec::new(),
        }
    }
    fn separator() -> Self {
        Self {
            title: String::new(),
            checked: false,
            disabled: false,
            action: None,
            separator: true,
            children: Vec::new(),
        }
    }
    fn submenu(title: impl Into<String>, children: Vec<MenuSpec>) -> Self {
        Self {
            title: title.into(),
            checked: false,
            disabled: false,
            action: None,
            separator: false,
            children,
        }
    }
    fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }
    fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }
}

fn execute(action: &AgentAction) {
    match action {
        AgentAction::OpenApp => crate::mac_lite::show_helper(None, false),
        AgentAction::Show(page) => crate::mac_lite::show_helper(Some(*page), false),
        AgentAction::ShowChecks(page) => crate::mac_lite::show_helper(Some(*page), true),
        AgentAction::Start => session::send(Message::Run(Action::Start)),
        AgentAction::Stop => session::send(Message::Run(Action::Stop)),
        AgentAction::SetMode(mode) => {
            session::send(Message::Proxy(crate::proxy::Request::Mode(*mode)))
        }
        AgentAction::Command(id) => {
            if let Some(msg) = commands::command(id, &session::status()) {
                session::send(msg);
            }
        }
        AgentAction::Toggle(key) => {
            let s = session::status();
            if s.phase == Phase::Idle && s.yaml.is_empty() {
                crate::mac_lite::show_helper(Some(Page::Files), false);
                return;
            }
            if s.phase == Phase::Idle {
                crate::mac_lite::show_helper(Some(Page::Home), false);
            }
            if let Some(msg) = commands::command(key, &s) {
                session::send(msg);
            }
        }
        AgentAction::ToggleSpeed => {
            session::TRAY_SPEED.fetch_xor(true, Ordering::Relaxed);
            session::poke();
        }
        AgentAction::Reveal(id) => super::reveal(id),
        AgentAction::Quit => {
            crate::mac_lite::close_helpers();
            session::send(Message::Quit);
        }
    }
}

fn profile_spec(status: &Status) -> MenuSpec {
    let mut items = vec![MenuSpec::item(
        t().tray.manage_subscriptions.to_owned(),
        AgentAction::Show(Page::Files),
    )];
    for card in status.library.cards.iter().take(40) {
        items.push(
            MenuSpec::item(
                card.name.clone(),
                AgentAction::Command(format!("sub:{}", card.id)),
            )
            .checked(card.active)
            .disabled(status.library.busy || card.active),
        );
    }
    MenuSpec::submenu(t().pages.files.to_owned(), items)
}

fn node_spec(status: &Status) -> MenuSpec {
    let mut label = t().pages.proxy.to_owned();
    let mut items = vec![MenuSpec::item(
        t().tray.manage_proxies.to_owned(),
        AgentAction::Show(Page::Proxy),
    )];
    if status.phase == Phase::Running
        && let Some(snapshot) = session::groups()
    {
        if status.mode != crate::proxy::ProxyMode::Direct
            && let Some((_, name)) = super::dashboard::exit_node(&snapshot, status.mode)
        {
            let mut short: String = name.chars().take(28).collect();
            if short.len() < name.len() {
                short.push('…');
            }
            label = t().tray.server(short);
        }
        for group in snapshot
            .groups
            .iter()
            .filter(|g| g.selectable() && g.shown(snapshot.mode))
            .take(12)
        {
            let mut nodes = Vec::new();
            for node in group.members.iter().take(32) {
                let id = serde_json::to_string(&(&group.name, node)).unwrap_or_default();
                let title = if node == &group.now {
                    format!("✓ {node}")
                } else {
                    node.clone()
                };
                nodes.push(MenuSpec::item(title, AgentAction::Command(id)));
            }
            items.push(MenuSpec::submenu(group.name.clone(), nodes));
        }
    }
    MenuSpec::submenu(label, items)
}

/// The menu shown by the tray status item, built from one status snapshot.
fn build_spec(status: &Status) -> Vec<MenuSpec> {
    let label = commands::tray_label(status);
    let running = status.phase == Phase::Running;
    let needs_profile = status.phase == Phase::Idle && status.yaml.is_empty();
    let service = if running {
        MenuSpec::item(t().common.stop.to_owned(), AgentAction::Stop)
    } else if needs_profile {
        MenuSpec::item(
            t().common.import_subscription.to_owned(),
            AgentAction::Show(Page::Files),
        )
    } else {
        MenuSpec::item(t().common.start.to_owned(), AgentAction::Start).disabled(!can_start(status))
    };
    let routing = MenuSpec::submenu(
        if running {
            t().tray.routing(status.mode.label())
        } else {
            t().mode.title.to_owned()
        },
        crate::proxy::ProxyMode::ALL
            .into_iter()
            .map(|mode| {
                MenuSpec::item(mode.label().to_owned(), AgentAction::SetMode(mode))
                    .checked(running && status.mode == mode)
                    .disabled(!running)
            })
            .collect(),
    );
    let toggle_item = |title: String, key: &'static str, active: bool| {
        MenuSpec::item(title, AgentAction::Toggle(key))
            .checked(active)
            .disabled(!needs_profile && !commands::can_toggle(status, key, active))
    };
    let system = toggle_item(
        if needs_profile {
            t().tray.system_needs_profile.to_owned()
        } else {
            t().tray.system_takeover.to_owned()
        },
        "system",
        status.network.system(),
    );
    let tun = toggle_item(
        if needs_profile {
            t().tray.tun_needs_profile.to_owned()
        } else {
            t().common.tun_mode.to_owned()
        },
        "tun",
        status.network.tun(),
    );
    let folders = MenuSpec::submenu(
        t().tray.open_folder.to_owned(),
        [
            MenuSpec::item(t().tray.data_folder.to_owned(), AgentAction::Reveal("data")),
            MenuSpec::item(
                t().tray.profiles_folder.to_owned(),
                AgentAction::Reveal("profiles"),
            ),
            MenuSpec::item(t().tray.app_folder.to_owned(), AgentAction::Reveal("bin")),
        ]
        .into_iter()
        .collect(),
    );
    let extra = [
        MenuSpec::item(t().pages.links.to_owned(), AgentAction::Show(Page::Links)),
        MenuSpec::item(t().pages.logs.to_owned(), AgentAction::Show(Page::Logs)),
        MenuSpec::item(
            t().pages.settings.to_owned(),
            AgentAction::Show(Page::Settings),
        ),
    ];
    let profiles = profile_spec(status);
    let nodes = node_spec(status);
    let tr = &t().tray;
    let speed = session::TRAY_SPEED.load(Ordering::Relaxed);
    let mut more = vec![profiles, folders];
    more.extend(extra);
    vec![
        MenuSpec::item(tr.open_app.to_owned(), AgentAction::OpenApp),
        MenuSpec::label(label),
        service,
        MenuSpec::separator(),
        system,
        tun,
        MenuSpec::separator(),
        routing,
        nodes,
        MenuSpec::item(
            tr.connectivity.to_owned(),
            AgentAction::ShowChecks(Page::Test),
        )
        .disabled(!running || status.http_port.is_none()),
        MenuSpec::separator(),
        MenuSpec::item(tr.show_speed.to_owned(), AgentAction::ToggleSpeed).checked(speed),
        MenuSpec::submenu(tr.more.to_owned(), more),
        MenuSpec::separator(),
        MenuSpec::item(tr.quit_app.to_owned(), AgentAction::Quit),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spec_mirrors_agent_menu_order_and_gating() {
        let mut status = Status {
            phase: Phase::Idle,
            ..Default::default()
        };
        let spec = build_spec(&status);
        // Open, label, import (no profile yet), separator, toggles, ...
        assert_eq!(spec[2].action, Some(AgentAction::Show(Page::Files)));
        assert!(spec[3].separator);
        assert_eq!(spec[14].action, Some(AgentAction::Quit));
        status.yaml = "x".into();
        let spec = build_spec(&status);
        // Start is gated on can_start (available defaults false).
        assert_eq!(spec[2].action, Some(AgentAction::Start));
        assert!(spec[2].disabled);
    }
}

// ---------------------------------------------------------------------------
// AppKit glue. Everything below runs on the main thread.
// ---------------------------------------------------------------------------

use objc2::{
    MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, ProtocolObject},
    sel,
};
use objc2_app_kit::{
    NSAccessibility, NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate,
    NSApplicationTerminateReply, NSMenu, NSMenuDelegate, NSMenuItem, NSStatusBar,
    NSVariableStatusItemLength,
};
use objc2_foundation::{NSLocale, NSObject, NSObjectProtocol, NSString};

fn sync_language(status: &Status) {
    let langs = NSLocale::preferredLanguages();
    let system: Vec<String> = langs.iter().map(|s| s.to_string()).collect();
    crate::i18n::apply(status.prefs.language, system.iter().map(String::as_str));
}

thread_local! {
    static ACTIONS: RefCell<Vec<AgentAction>> = const { RefCell::new(Vec::new()) };
    static TARGET: RefCell<Option<Retained<TrayTarget>>> = const { RefCell::new(None) };
}

define_class!(
    /// Receives menu-item clicks and the periodic tick.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = ()]
    #[name = "ClashLiteAgentTrayTarget"]
    struct TrayTarget;

    unsafe impl NSObjectProtocol for TrayTarget {}

    impl TrayTarget {
        #[unsafe(method(agentItemChosen:))]
        fn chosen(&self, sender: &NSMenuItem) {
            let tag = sender.tag();
            let action = ACTIONS.with_borrow(|actions| {
                usize::try_from(tag).ok().and_then(|i| actions.get(i).cloned())
            });
            if let Some(action) = action {
                execute(&action);
            }
        }

        #[unsafe(method(agentTick:))]
        fn tick(&self, _sender: Option<&AnyObject>) {
            let mtm = self.mtm();
            if session::quit_requested() {
                crate::mac_lite::close_helpers();
                NSApplication::sharedApplication(mtm).terminate(None);
                return;
            }
            if session::take_show() {
                crate::mac_lite::show_helper(session::take_show_page(), false);
            }
            let status = session::status();
            sync_language(&status);
            super::tray::sync_speed(&status, false);
        }
    }
);

define_class!(
    /// Rebuilds the status item's menu from a fresh snapshot before it opens.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = ()]
    #[name = "ClashLiteAgentMenuDelegate"]
    struct MenuDelegate;

    unsafe impl NSObjectProtocol for MenuDelegate {}

    unsafe impl NSMenuDelegate for MenuDelegate {
        #[unsafe(method(menuNeedsUpdate:))]
        fn menu_needs_update(&self, menu: &NSMenu) {
            let mtm = self.mtm();
            fill_menu(mtm, menu);
        }
    }
);

define_class!(
    /// Routes a system termination request through the service teardown:
    /// sending Quit first lets the service restore the network before
    /// `run_agent_process` returns and the process exits.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = ()]
    #[name = "ClashLiteAgentAppDelegate"]
    struct AppDelegate;

    unsafe impl NSObjectProtocol for AppDelegate {}

    unsafe impl NSApplicationDelegate for AppDelegate {
        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn should_handle_reopen(&self, _sender: &NSApplication, has_visible: bool) -> bool {
            if !has_visible {
                crate::mac_lite::show_helper(None, false);
            }
            true
        }

        #[unsafe(method(applicationShouldTerminate:))]
        fn should_terminate(&self, _sender: &NSApplication) -> NSApplicationTerminateReply {
            crate::mac_lite::close_helpers();
            if !session::quit_requested() {
                session::send(Message::Quit);
            }
            NSApplicationTerminateReply::TerminateNow
        }
    }
);

fn fill_menu(mtm: MainThreadMarker, menu: &NSMenu) {
    menu.removeAllItems();
    let target =
        TARGET.with_borrow_mut(|slot| slot.get_or_insert_with(|| TrayTarget::make(mtm)).clone());
    let status = session::status();
    sync_language(&status);
    let specs = build_spec(&status);
    let mut actions: Vec<AgentAction> = Vec::new();
    append_items(mtm, menu, &specs, &target, &mut actions);
    ACTIONS.with_borrow_mut(|slot| *slot = actions);
}

fn append_items(
    mtm: MainThreadMarker,
    menu: &NSMenu,
    specs: &[MenuSpec],
    target: &TrayTarget,
    actions: &mut Vec<AgentAction>,
) {
    for spec in specs {
        if spec.separator {
            menu.addItem(&NSMenuItem::separatorItem(mtm));
            continue;
        }
        let title = NSString::from_str(&spec.title);
        let selector = spec.action.as_ref().map(|_| sel!(agentItemChosen:));
        // SAFETY: the selector is implemented by TrayTarget, key string is
        // a valid empty NSString for the call.
        let item = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &title,
                selector,
                &NSString::from_str(""),
            )
        };
        if spec.checked {
            item.setState(1);
        }
        if spec.disabled {
            item.setEnabled(false);
        }
        if spec.action.is_some() {
            let tag = actions.len() as isize;
            actions.push(spec.action.clone().expect("checked above"));
            item.setTag(tag);
            // SAFETY: TrayTarget implements agentItemChosen: and is kept
            // alive in the thread-local TARGET for the process lifetime.
            unsafe {
                item.setTarget(Some(target as &AnyObject));
                item.setAction(selector);
            }
        }
        if !spec.children.is_empty() {
            let submenu = NSMenu::new(mtm);
            append_items(mtm, &submenu, &spec.children, target, actions);
            item.setSubmenu(Some(&submenu));
        }
        menu.addItem(&item);
    }
}

impl TrayTarget {
    fn make(mtm: MainThreadMarker) -> Retained<Self> {
        // SAFETY: NSObject's initializer, ivars are ().
        unsafe { msg_send![super(Self::alloc(mtm).set_ivars(())), init] }
    }
}

/// Runs the agent's native event loop. Returns when the app terminates
/// (tray Quit or a system termination request), after which the caller
/// performs the service teardown as before.
pub(crate) fn run() {
    let mtm = MainThreadMarker::new().expect("agent tray on main thread");
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);

    let delegate: Retained<AppDelegate> =
        unsafe { msg_send![super(AppDelegate::alloc(mtm).set_ivars(())), init] };
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));

    let menu_delegate: Retained<MenuDelegate> =
        unsafe { msg_send![super(MenuDelegate::alloc(mtm).set_ivars(())), init] };

    let status_item =
        NSStatusBar::systemStatusBar().statusItemWithLength(NSVariableStatusItemLength);
    let menu = NSMenu::new(mtm);
    menu.setDelegate(Some(ProtocolObject::from_ref(&*menu_delegate)));
    fill_menu(mtm, &menu);
    status_item.setMenu(Some(&menu));
    if let Some(button) = status_item.button(mtm) {
        let tooltip = NSString::from_str("Clash Lite");
        button.setToolTip(Some(&tooltip));
        button.setAccessibilityLabel(Some(&tooltip));
    }

    let target = TARGET.with_borrow(|slot| slot.clone().expect("fill_menu made target"));
    // SAFETY: TrayTarget implements agentTick:; the timer retains its
    // target and TARGET keeps the same object alive regardless.
    unsafe {
        objc2_foundation::NSTimer::scheduledTimerWithTimeInterval_target_selector_userInfo_repeats(
            0.25,
            &*target as &AnyObject,
            sel!(agentTick:),
            None,
            true,
        );
    }

    let status = session::status();
    sync_language(&status);
    super::tray::sync_speed(&status, true);
    app.run();

    // Keep the delegate and menu delegate alive until the loop ends; the
    // status item is retained by the status bar, the menu by the item.
    drop((delegate, menu_delegate));
}
