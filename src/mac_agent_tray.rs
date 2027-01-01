//! Native AppKit tray for the macOS agent process.
//!
//! The agent owns the service and kernel but no window. Running the NSH
//! runtime just to hold a tray menu cost a fixed footprint on every launch,
//! so this module runs a bare `NSApplication` with an `NSStatusItem`. The
//! menu is rebuilt from a fresh service snapshot each time it opens, and a
//! 250ms timer drives the two-line speed readout and quit forwarding. The
//! status icon is rendered natively from raw SVG bytes via AppKit so the
//! standalone agent binary needs no Rust image/SVG crates.

use crate::commands;
use crate::i18n::t;
use crate::preferences::Page;
use crate::service::{Message, Phase, Status};
use crate::session;
use std::cell::RefCell;
use std::ffi::{CString, c_char};
use std::sync::atomic::Ordering;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
enum TrayIcon {
    Stopped = 0,
    Default = 1,
    System = 2,
    Tun = 3,
}

impl TrayIcon {
    fn for_status(status: &Status) -> Self {
        use crate::network::Mode;
        if status.phase != Phase::Running {
            return Self::Stopped;
        }
        match status.network {
            Mode::Local => Self::Default,
            Mode::System => Self::System,
            Mode::Tun | Mode::Both => Self::Tun,
        }
    }
}

/// Monochrome cat silhouette derived from `icons/icon.svg`, passed directly
/// to AppKit's native SVG decoder as a C string.
const TRAY_GLYPH_SVG_C: &str = concat!(
    "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"64\" height=\"64\" viewBox=\"48 64 304 282\">",
    "<path fill=\"#000000\" fill-rule=\"evenodd\" d=\"",
    "M 82 184 C 78 147 82 112 95 86 Q 100 74 111 82 ",
    "Q 136 99 166 124 Q 200 114 234 124 ",
    "Q 264 99 289 82 Q 300 74 305 86 ",
    "C 318 112 322 147 318 184 ",
    "C 332 204 340 219 340 238 ",
    "C 340 287 275 334 200 334 ",
    "C 125 334 60 287 60 238 ",
    "C 60 219 68 204 82 184 Z ",
    "M 124 232 a 18 24 0 1 0 36 0 a 18 24 0 1 0 -36 0 Z ",
    "M 230 239 C 237 208 284 208 291 239 ",
    "C 293 248 281 251 279 242 ",
    "C 274 224 247 224 242 242 ",
    "C 240 251 228 248 230 239 Z ",
    "M 183 268 Q 179 261 188 260 ",
    "Q 200 258 212 260 Q 221 261 217 268 ",
    "L 205 280 Q 200 285 195 280 Z\"/>",
    "</svg>\0"
);

unsafe extern "C" {
    fn lite_set_tray_speed_svg(
        icon_state: i32,
        svg_utf8: *const c_char,
        up_line: *const c_char,
        down_line: *const c_char,
    );
}

fn compact_speed(bytes_per_sec: u64, arrow: char) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    let value = bytes_per_sec as f64;
    if value < MIB {
        let kb = value / KIB;
        if kb < 100.0 {
            format!("{kb:.1}K/s{arrow}")
        } else {
            format!("{kb:.0}K/s{arrow}")
        }
    } else if value < GIB {
        let mb = value / MIB;
        if mb < 100.0 {
            format!("{mb:.1}M/s{arrow}")
        } else {
            format!("{mb:.0}M/s{arrow}")
        }
    } else {
        let gb = value / GIB;
        format!("{gb:.1}G/s{arrow}")
    }
}

fn sync_speed(status: &Status, force: bool) {
    thread_local! {
        static LAST: RefCell<Option<(TrayIcon, bool, String, String)>> = const { RefCell::new(None) };
    }
    let icon = TrayIcon::for_status(status);
    let enabled = session::TRAY_SPEED.load(Ordering::Relaxed);
    let (up_line, down_line) = if enabled {
        let (down, up) = if status.phase == Phase::Running {
            status.rate.map_or((0, 0), |r| (r.down, r.up))
        } else {
            (0, 0)
        };
        (compact_speed(up, '↑'), compact_speed(down, '↓'))
    } else {
        (String::new(), String::new())
    };
    let unchanged = LAST.with_borrow_mut(|last| {
        let same = !force
            && last.as_ref().is_some_and(|(previous, p_en, p_up, p_down)| {
                *previous == icon && *p_en == enabled && *p_up == up_line && *p_down == down_line
            });
        if !same {
            *last = Some((icon, enabled, up_line.clone(), down_line.clone()));
        }
        same
    });
    if unchanged || cfg!(test) {
        return;
    }
    let svg_ptr = TRAY_GLYPH_SVG_C.as_ptr().cast::<c_char>();
    let state = icon as i32;
    if enabled {
        let Ok(up) = CString::new(up_line) else {
            return;
        };
        let Ok(down) = CString::new(down_line) else {
            return;
        };
        // SAFETY: all pointers are NUL-terminated and live for the synchronous FFI call.
        unsafe { lite_set_tray_speed_svg(state, svg_ptr, up.as_ptr(), down.as_ptr()) };
    } else {
        // SAFETY: NULL strings restore the plain status bar icon.
        unsafe {
            lite_set_tray_speed_svg(state, svg_ptr, std::ptr::null(), std::ptr::null());
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum AgentAction {
    OpenApp,
    Show(Page),
    ShowChecks(Page),
    SetMode(crate::proxy::ProxyMode),
    /// Resolved against a fresh status at click time, like the old closures.
    Command(String),
    Toggle(&'static str),
    CopyEnv,
    ToggleSpeed,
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
        AgentAction::CopyEnv => {
            let s = session::status();
            if s.phase == Phase::Running
                && let Some(port) = s.http_port
            {
                let cmd = commands::proxy_env_command(port, s.prefs.env_type);
                write_clipboard(&cmd);
            }
        }
        AgentAction::ToggleSpeed => {
            session::TRAY_SPEED.fetch_xor(true, Ordering::Relaxed);
            session::poke();
        }
        AgentAction::Quit => {
            crate::mac_lite::close_helpers();
            session::send(Message::Quit);
        }
    }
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
            && let Some((_, name)) = crate::mac_lite::exit_node(&snapshot, status.mode)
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
    let running = status.phase == Phase::Running;
    let needs_profile = status.phase == Phase::Idle && status.yaml.is_empty();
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
    let nodes = node_spec(status);
    let tr = &t().tray;
    let speed = session::TRAY_SPEED.load(Ordering::Relaxed);
    let mut items = vec![
        MenuSpec::item(tr.open_app.to_owned(), AgentAction::OpenApp),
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
        MenuSpec::item(tr.copy_env.to_owned(), AgentAction::CopyEnv)
            .disabled(!running || status.http_port.is_none()),
        MenuSpec::separator(),
        MenuSpec::item(tr.show_speed.to_owned(), AgentAction::ToggleSpeed).checked(speed),
    ];
    if !speed {
        let (down, up) = if running {
            status.rate.map_or((0, 0), |r| (r.down, r.up))
        } else {
            (0, 0)
        };
        items.push(MenuSpec::label(compact_speed(up, '↑')));
        items.push(MenuSpec::label(compact_speed(down, '↓')));
    }
    items.push(MenuSpec::separator());
    items.push(MenuSpec::item(tr.quit_app.to_owned(), AgentAction::Quit));
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spec_mirrors_agent_menu_order_and_gating() {
        session::TRAY_SPEED.store(false, Ordering::Relaxed);
        let status = Status {
            phase: Phase::Running,
            rate: Some(crate::core::Rate {
                down: 5 * 1024,
                up: 2 * 1024,
            }),
            ..Default::default()
        };
        let spec = build_spec(&status);
        // No status label, start/stop item, or More submenu.
        assert_eq!(spec[0].action, Some(AgentAction::OpenApp));
        assert!(spec[1].separator);
        assert_eq!(spec[2].action, Some(AgentAction::Toggle("system")));
        assert!(spec.iter().all(|s| s.title != t().tray.more));
        assert!(spec.iter().all(|s| s.title != t().common.stop));
        // When speed view in the menu bar is off, speed lines appear inside the menu.
        let show_idx = spec
            .iter()
            .position(|s| s.action == Some(AgentAction::ToggleSpeed))
            .unwrap();
        assert_eq!(spec[show_idx + 1].title, "2.0K/s↑");
        assert!(spec[show_idx + 1].disabled);
        assert_eq!(spec[show_idx + 2].title, "5.0K/s↓");
        assert!(spec[show_idx + 2].disabled);
        let copy_env = spec
            .iter()
            .find(|s| s.action == Some(AgentAction::CopyEnv))
            .expect("copy env item");
        assert!(copy_env.disabled, "disabled without an active http_port");
        let mut with_port = status.clone();
        with_port.http_port = Some(7890);
        let copy_env_ready = build_spec(&with_port)
            .into_iter()
            .find(|s| s.action == Some(AgentAction::CopyEnv))
            .expect("copy env item");
        assert!(!copy_env_ready.disabled);
        assert_eq!(spec.last().unwrap().action, Some(AgentAction::Quit));

        // When menu bar speed view is enabled, duplicate lines are omitted.
        session::TRAY_SPEED.store(true, Ordering::Relaxed);
        let with_bar_speed = build_spec(&status);
        assert!(!with_bar_speed.iter().any(|s| s.title == "2.0K/s↑"));
        assert!(!with_bar_speed.iter().any(|s| s.title == "5.0K/s↓"));
        session::TRAY_SPEED.store(false, Ordering::Relaxed);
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
    NSApplicationTerminateReply, NSMenu, NSMenuDelegate, NSMenuItem, NSPasteboard,
    NSPasteboardTypeString, NSStatusBar, NSVariableStatusItemLength,
};

fn write_clipboard(text: &str) {
    let pb = NSPasteboard::generalPasteboard();
    pb.clearContents();
    let value = NSString::from_str(text);
    // SAFETY: `NSPasteboardTypeString` is a static Foundation constant valid for
    // the lifetime of the process, and `write_clipboard` runs on the AppKit main thread.
    let kind = unsafe { NSPasteboardTypeString };
    let _ = pb.setString_forType(&value, kind);
}
use objc2_foundation::{NSLocale, NSObject, NSObjectProtocol, NSString};

fn sync_language(status: &Status) {
    let langs = NSLocale::preferredLanguages();
    let system: Vec<String> = langs.iter().map(|s| s.to_string()).collect();
    crate::i18n::apply(status.prefs.language, system.iter().map(String::as_str));
    LAST_LANG.with(|slot| slot.set(Some(status.prefs.language)));
}

fn sync_language_if_changed(status: &Status) {
    if LAST_LANG.with(|slot| slot.get() != Some(status.prefs.language)) {
        sync_language(status);
    }
}

thread_local! {
    static ACTIONS: RefCell<Vec<AgentAction>> = const { RefCell::new(Vec::new()) };
    static TARGET: RefCell<Option<Retained<TrayTarget>>> = const { RefCell::new(None) };
    static LAST_LANG: std::cell::Cell<Option<crate::i18n::Language>> = const { std::cell::Cell::new(None) };
    static STARTUP_TRIM_TICKS: std::cell::Cell<u8> = const { std::cell::Cell::new(20) };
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
            sync_language_if_changed(&status);
            sync_speed(&status, false);
            STARTUP_TRIM_TICKS.with(|rem| {
                let n = rem.get();
                if n > 0 {
                    rem.set(n - 1);
                    if n == 1 {
                        crate::platform::trim_memory();
                    }
                }
            });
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

        #[unsafe(method(menuDidClose:))]
        fn menu_did_close(&self, _menu: &NSMenu) {
            // Do not drop the items or the action table here: recent macOS
            // dispatches the chosen item's action after the menu closes, so
            // clearing either makes every tray item a no-op. fill_menu
            // rebuilds both on the next open.
            crate::platform::trim_memory();
        }
    }
);

define_class!(
    /// Routes a system termination request through the service teardown:
    /// sending Quit first lets the service restore the network before
    /// the agent exits.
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
pub fn run() {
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
    status_item.setMenu(Some(&menu));
    if let Some(button) = status_item.button(mtm) {
        let tooltip = NSString::from_str("Clash Lite");
        button.setToolTip(Some(&tooltip));
        button.setAccessibilityLabel(Some(&tooltip));
    }

    let target =
        TARGET.with_borrow_mut(|slot| slot.get_or_insert_with(|| TrayTarget::make(mtm)).clone());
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
    sync_speed(&status, true);
    app.run();

    // Keep the delegate and menu delegate alive until the loop ends; the
    // status item is retained by the status bar, the menu by the item.
    drop((delegate, menu_delegate));
}
