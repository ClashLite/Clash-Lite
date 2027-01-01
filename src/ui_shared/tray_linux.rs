//! Standalone Linux native tray used identically by the NSH and CPUI
//! frontends: a GTK-free `org.kde.StatusNotifierItem` plus
//! `com.canonical.dbusmenu` service over a `zbus` session connection,
//! modelled on `cpui-desktop`'s Linux tray. A dedicated thread owns the
//! connection and re-registers with the watcher when it (re)appears; the UI
//! thread only swaps the latest [`TraySpec`] into shared state.
//!
//! The pure helpers ([`rgba_to_argb_pixmap`], [`build_layout`]) carry no
//! `zbus` dependency so they stay unit-testable on every platform; the
//! D-Bus objects themselves are `#[cfg(target_os = "linux")]`.

use super::{TrayActionId, TrayEvent, TrayIconKind, TrayItemSpec, TraySpec};
#[cfg(target_os = "linux")]
use std::sync::Arc;
use std::sync::Mutex;
use std::task::Waker;

#[cfg(target_os = "linux")]
use std::sync::atomic::{AtomicU32, Ordering};
#[cfg(target_os = "linux")]
use std::thread::JoinHandle;

#[cfg(target_os = "linux")]
const WATCHER: &str = "org.kde.StatusNotifierWatcher";
#[cfg(target_os = "linux")]
const WATCHER_PATH: &str = "/StatusNotifierWatcher";
#[cfg(target_os = "linux")]
const ITEM_PATH: &str = "/StatusNotifierItem";
#[cfg(target_os = "linux")]
const MENU_PATH: &str = "/MenuBar";
const APP_ID: &str = "app.clashlite.desktop";
const TITLE: &str = "Clash Lite";
/// The sizes the icon is given in, for the panel to take the closest.
const SIZES: [u32; 6] = [16, 22, 24, 32, 48, 64];

// ---------------------------------------------------------------------------
// Pure menu tree (no zbus): sequential i32 ids, 0 = root, 1.. = items in
// depth-first order, mirroring the ids `Event` reports back.

#[derive(Debug, PartialEq)]
pub(super) enum Kind {
    Root,
    Item {
        action: TrayActionId,
        label: String,
        checked: bool,
        disabled: bool,
    },
    Separator,
    Submenu {
        label: String,
    },
}

#[derive(Debug, PartialEq)]
pub(super) struct Node {
    pub(super) id: i32,
    pub(super) kind: Kind,
    pub(super) children: Vec<Node>,
}

#[derive(Debug, PartialEq)]
pub(super) struct Layout {
    pub(super) revision: u32,
    pub(super) root: Node,
}

impl Layout {
    pub(super) fn new(revision: u32) -> Layout {
        Layout {
            revision,
            root: Node {
                id: 0,
                kind: Kind::Root,
                children: Vec::new(),
            },
        }
    }

    pub(super) fn find(&self, id: i32) -> Option<&Node> {
        fn search(node: &Node, id: i32) -> Option<&Node> {
            if node.id == id {
                return Some(node);
            }
            node.children.iter().find_map(|child| search(child, id))
        }
        search(&self.root, id)
    }
}

/// Flattens `spec.items` into the DBusMenu tree, assigning stable
/// sequential ids depth-first (a submenu takes its id before its
/// children), so an `Event(id, "clicked", ..)` maps back to exactly one
/// [`TrayActionId`] with no string encoding.
pub(super) fn build_layout(spec: &TraySpec, revision: u32) -> Layout {
    fn nodes(items: &[TrayItemSpec], next: &mut i32) -> Vec<Node> {
        items
            .iter()
            .map(|item| {
                let id = *next;
                *next += 1;
                match item {
                    TrayItemSpec::Action {
                        id: action,
                        label,
                        checked,
                        disabled,
                    } => Node {
                        id,
                        kind: Kind::Item {
                            action: action.clone(),
                            label: label.clone(),
                            checked: *checked,
                            disabled: *disabled,
                        },
                        children: Vec::new(),
                    },
                    TrayItemSpec::Separator => Node {
                        id,
                        kind: Kind::Separator,
                        children: Vec::new(),
                    },
                    TrayItemSpec::Submenu { label, items } => Node {
                        id,
                        kind: Kind::Submenu {
                            label: label.clone(),
                        },
                        children: nodes(items, next),
                    },
                }
            })
            .collect()
    }
    let mut next = 1;
    Layout {
        revision,
        root: Node {
            id: 0,
            kind: Kind::Root,
            children: nodes(&spec.items, &mut next),
        },
    }
}

/// `label` with each underscore doubled, since a lone one marks the next
/// letter as the mnemonic key in a DBusMenu label.
pub(super) fn mnemonic_safe(label: &str) -> String {
    label.replace('_', "__")
}

// ---------------------------------------------------------------------------
// Pure icon scaling (no zbus): straight RGBA in, network-byte-order ARGB32
// out, as `IconPixmap` asks for.

/// `src_w` x `src_h` straight RGBA fitted into `size` x `size`, converted
/// to ARGB32 in network byte order (`[A, R, G, B]` per pixel).
pub(super) fn rgba_to_argb_pixmap(
    src_w: u32,
    src_h: u32,
    rgba: &[u8],
    size: u32,
) -> (i32, i32, Vec<u8>) {
    let argb = scaled_rgba(src_w, src_h, rgba, size)
        .as_chunks::<4>()
        .0
        .iter()
        .flat_map(|p| [p[3], p[0], p[1], p[2]])
        .collect();
    (size as i32, size as i32, argb)
}

fn pixmaps_for(kind: TrayIconKind) -> Vec<(i32, i32, Vec<u8>)> {
    let (w, h, rgba) = kind.rgba();
    SIZES
        .iter()
        .map(|&size| rgba_to_argb_pixmap(*w, *h, rgba, size))
        .collect()
}

/// Straight RGBA fitted into a `size` x `size` square, centered. Each
/// output pixel averages the part of the source it covers, weighted by
/// alpha, so a shrunk icon keeps soft edges and colors do not bleed from
/// transparent pixels (modelled on `cpui-desktop`'s tray `image::scaled`).
fn scaled_rgba(width: u32, height: u32, source: &[u8], size: u32) -> Vec<u8> {
    let mut out = vec![0_u8; size as usize * size as usize * 4];
    if width == 0 || height == 0 || size == 0 || source.len() < width as usize * height as usize * 4
    {
        return out;
    }
    let ratio = f64::from(size) / f64::from(width.max(height));
    let (fit_w, fit_h) = (
        ((f64::from(width) * ratio).round() as u32).clamp(1, size),
        ((f64::from(height) * ratio).round() as u32).clamp(1, size),
    );
    let (left, top) = ((size - fit_w) / 2, (size - fit_h) / 2);
    for y in 0..fit_h {
        let (y0, y1) = span(y, fit_h, height);
        for x in 0..fit_w {
            let (x0, x1) = span(x, fit_w, width);
            let mut sum = [0.0_f64; 4];
            let mut total = 0.0;
            for sy in rows(y0, y1, height) {
                let wy = overlap(f64::from(sy), y0, y1);
                for sx in rows(x0, x1, width) {
                    let weight = wy * overlap(f64::from(sx), x0, x1);
                    let at = (sy as usize * width as usize + sx as usize) * 4;
                    let alpha = f64::from(source[at + 3]) / 255.0;
                    for channel in 0..3 {
                        sum[channel] += f64::from(source[at + channel]) * alpha * weight;
                    }
                    sum[3] += alpha * weight;
                    total += weight;
                }
            }
            let at = ((top + y) as usize * size as usize + (left + x) as usize) * 4;
            if sum[3] > 0.0 {
                for channel in 0..3 {
                    out[at + channel] = (sum[channel] / sum[3]).round().clamp(0.0, 255.0) as u8;
                }
                out[at + 3] = (sum[3] / total * 255.0).round().clamp(0.0, 255.0) as u8;
            }
        }
    }
    out
}

/// Where in the source, from 0 to `source`, pixel `index` of `count`
/// begins and ends.
fn span(index: u32, count: u32, source: u32) -> (f64, f64) {
    let scale = f64::from(source) / f64::from(count);
    (f64::from(index) * scale, f64::from(index + 1) * scale)
}

/// How much of the source pixel `at` lies inside `from..to`.
fn overlap(at: f64, from: f64, to: f64) -> f64 {
    (to.min(at + 1.0) - from.max(at)).max(0.0)
}

/// The whole source pixels that `from..to` touches.
fn rows(from: f64, to: f64, source: u32) -> std::ops::Range<u32> {
    (from.floor() as u32)..(to.ceil() as u32).min(source)
}

// ---------------------------------------------------------------------------
// Shared state between the UI thread (`sync`/`poll_events`) and the D-Bus
// worker thread serving the two interfaces.

struct Shared {
    events: Mutex<Vec<TrayEvent>>,
    waker: Mutex<Option<Waker>>,
    #[cfg(target_os = "linux")]
    inner: Mutex<InnerState>,
}

#[cfg(target_os = "linux")]
struct InnerState {
    pixmaps: Vec<(i32, i32, Vec<u8>)>,
    tooltip: String,
    menu: Layout,
}

impl Shared {
    fn push(&self, event: TrayEvent) {
        self.events.lock().expect("tray events").push(event);
        if let Some(waker) = self.waker.lock().expect("tray waker").as_ref() {
            waker.wake_by_ref();
        }
    }
}

#[cfg(target_os = "linux")]
enum Command {
    Icon,
    Tooltip,
    Menu(u32),
}

#[cfg(target_os = "linux")]
#[allow(dead_code)]
pub(super) struct Inner {
    shared: Arc<Shared>,
    commands: Option<async_channel::Sender<Command>>,
    thread: Option<JoinHandle<()>>,
    last_hash: u64,
    last_icon: Option<TrayIconKind>,
    last_tooltip: Option<String>,
}

#[cfg(target_os = "linux")]
impl Inner {
    pub(super) fn new() -> Result<Self, String> {
        let shared = Arc::new(Shared {
            events: Mutex::new(Vec::new()),
            waker: Mutex::new(None),
            inner: Mutex::new(InnerState {
                pixmaps: Vec::new(),
                tooltip: String::new(),
                menu: Layout::new(1),
            }),
        });
        let (connection, service) = zbus::block_on(connect(&shared)).map_err(|e| e.to_string())?;
        let (commands, queue) = async_channel::unbounded::<Command>();
        let thread_shared = Arc::clone(&shared);
        let thread = std::thread::Builder::new()
            .name("clashlite-tray".into())
            .spawn(move || {
                let _ = thread_shared;
                zbus::block_on(run(connection, service, queue))
            })
            .map_err(|e| format!("tray thread: {e}"))?;
        Ok(Self {
            shared,
            commands: Some(commands),
            thread: Some(thread),
            last_hash: 0,
            last_icon: None,
            last_tooltip: None,
        })
    }

    pub(super) fn sync(&mut self, spec: &TraySpec) {
        if spec.hash == self.last_hash {
            return;
        }
        self.last_hash = spec.hash;
        let icon_changed = self.last_icon != Some(spec.icon);
        let tooltip_changed = self.last_tooltip.as_deref() != Some(spec.tooltip.as_str());
        self.last_icon = Some(spec.icon);
        self.last_tooltip = Some(spec.tooltip.clone());
        let revision = {
            let mut inner = self.shared.inner.lock().expect("tray inner");
            if icon_changed {
                inner.pixmaps = pixmaps_for(spec.icon);
            }
            inner.tooltip.clone_from(&spec.tooltip);
            let revision = inner.menu.revision + 1;
            inner.menu = build_layout(spec, revision);
            revision
        };
        if icon_changed {
            self.send(Command::Icon);
        }
        if tooltip_changed {
            self.send(Command::Tooltip);
        }
        self.send(Command::Menu(revision));
    }

    pub(super) fn poll_events(&mut self) -> Vec<TrayEvent> {
        std::mem::take(&mut *self.shared.events.lock().expect("tray events"))
    }

    pub(super) fn set_waker(&mut self, waker: Waker) {
        *self.shared.waker.lock().expect("tray waker") = Some(waker);
    }

    fn send(&self, command: Command) {
        if let Some(commands) = &self.commands {
            let _ = commands.try_send(command);
        }
    }
}

#[cfg(target_os = "linux")]
impl Drop for Inner {
    fn drop(&mut self) {
        // The worker ends with its queue; dropping it drops the connection,
        // which releases the bus name and takes the icon off the panel.
        self.commands.take();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Makes the objects, takes a name for the item, and makes it known to the
/// watcher. Fails when there is no session bus or no panel hosts status
/// icons (GNOME needs an AppIndicator extension), like the reference.
#[cfg(target_os = "linux")]
async fn connect(shared: &Arc<Shared>) -> Result<(zbus::Connection, String), String> {
    use zbus::names::{BusName, WellKnownName};
    use zbus::{connection, fdo};
    static NEXT: AtomicU32 = AtomicU32::new(1);
    let service = format!(
        "org.kde.StatusNotifierItem-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    let connection = connection::Builder::session()
        .map_err(|e| format!("tray session bus: {e}"))?
        .name(service.as_str())
        .map_err(|e| format!("tray session bus: {e}"))?
        .serve_at(ITEM_PATH, Item::new(Arc::clone(shared)))
        .map_err(|e| format!("tray session bus: {e}"))?
        .serve_at(MENU_PATH, Menu::new(Arc::clone(shared)))
        .map_err(|e| format!("tray session bus: {e}"))?
        .build()
        .await
        .map_err(|e| format!("tray session bus: {e}"))?;
    let owner = fdo::DBusProxy::new(&connection)
        .await
        .map_err(|e| format!("tray session bus: {e}"))?;
    let watcher = WellKnownName::try_from(WATCHER).map_err(|e| e.to_string())?;
    let has_watcher = owner
        .name_has_owner(BusName::from(watcher))
        .await
        .map_err(|e| format!("tray session bus: {e}"))?;
    if !has_watcher {
        return Err("no panel hosts status icons (GNOME needs its AppIndicator extension)".into());
    }
    register(&connection, &service).await?;
    Ok((connection, service))
}

#[cfg(target_os = "linux")]
async fn register(connection: &zbus::Connection, service: &str) -> Result<(), String> {
    use zbus::Proxy;
    let watcher = Proxy::new(connection, WATCHER, WATCHER_PATH, WATCHER)
        .await
        .map_err(|e| format!("tray watcher: {e}"))?;
    watcher
        .call_method("RegisterStatusNotifierItem", &(service,))
        .await
        .map_err(|e| format!("tray watcher: {e}"))?;
    Ok(())
}

/// Tells the panel of changes, and re-registers when the watcher comes
/// back (shell restart). Ends when the command queue closes (`Drop`).
#[cfg(target_os = "linux")]
async fn run(
    connection: zbus::Connection,
    service: String,
    queue: async_channel::Receiver<Command>,
) {
    use futures_lite::{StreamExt, future};
    use zbus::fdo;
    let owners = async {
        let proxy = fdo::DBusProxy::new(&connection).await?;
        proxy
            .receive_name_owner_changed_with_args(&[(0, WATCHER)])
            .await
    }
    .await;
    let Ok(mut owners) = owners else {
        return;
    };
    loop {
        let command = async { queue.recv().await.ok().map(Input::Command) };
        let owner = async { owners.next().await.map(Input::Owner) };
        match future::or(command, owner).await {
            Some(Input::Command(command)) => {
                let _ = match command {
                    Command::Icon => item_icon_changed(&connection).await,
                    Command::Tooltip => item_tooltip_changed(&connection).await,
                    Command::Menu(revision) => menu_layout_changed(&connection, revision).await,
                };
            }
            Some(Input::Owner(change)) => {
                let appeared = change.args().is_ok_and(|args| args.new_owner().is_some());
                if appeared {
                    let _ = register(&connection, &service).await;
                }
            }
            None => break,
        }
    }
}

#[cfg(target_os = "linux")]
enum Input {
    Command(Command),
    Owner(zbus::fdo::NameOwnerChanged),
}

// ---------------------------------------------------------------------------
// org.kde.StatusNotifierItem

#[cfg(target_os = "linux")]
type Pixmaps = Vec<(i32, i32, Vec<u8>)>;

#[cfg(target_os = "linux")]
struct Item {
    shared: Arc<Shared>,
}

#[cfg(target_os = "linux")]
impl Item {
    fn new(shared: Arc<Shared>) -> Item {
        Item { shared }
    }

    fn pixmaps(&self) -> Pixmaps {
        self.shared
            .inner
            .lock()
            .map(|inner| inner.pixmaps.clone())
            .unwrap_or_default()
    }

    fn tooltip(&self) -> String {
        self.shared
            .inner
            .lock()
            .map(|inner| inner.tooltip.clone())
            .unwrap_or_default()
    }
}

#[cfg(target_os = "linux")]
#[zbus::interface(name = "org.kde.StatusNotifierItem")]
impl Item {
    #[zbus(property)]
    fn category(&self) -> &str {
        "ApplicationStatus"
    }

    #[zbus(property)]
    fn id(&self) -> &str {
        APP_ID
    }

    #[zbus(property)]
    fn title(&self) -> &str {
        TITLE
    }

    #[zbus(property)]
    fn status(&self) -> &str {
        "Active"
    }

    #[zbus(property)]
    fn window_id(&self) -> u32 {
        0
    }

    /// Empty, so a panel draws the pixmap, not a theme icon of the same name.
    #[zbus(property)]
    fn icon_name(&self) -> &str {
        ""
    }

    #[zbus(property)]
    fn icon_pixmap(&self) -> Pixmaps {
        self.pixmaps()
    }

    #[zbus(property)]
    fn overlay_icon_name(&self) -> &str {
        ""
    }

    #[zbus(property)]
    fn overlay_icon_pixmap(&self) -> Pixmaps {
        Pixmaps::new()
    }

    #[zbus(property)]
    fn attention_icon_name(&self) -> &str {
        ""
    }

    #[zbus(property)]
    fn attention_icon_pixmap(&self) -> Pixmaps {
        Pixmaps::new()
    }

    #[zbus(property)]
    fn tool_tip(&self) -> (String, Pixmaps, String, String) {
        (String::new(), Pixmaps::new(), self.tooltip(), String::new())
    }

    /// False, so a panel that activates on click does, and one that opens
    /// the menu on it opens it.
    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn menu(&self) -> zbus::zvariant::ObjectPath<'static> {
        zbus::zvariant::ObjectPath::from_static_str_unchecked(MENU_PATH)
    }

    fn activate(&self, _x: i32, _y: i32) {
        self.shared.push(TrayEvent::PrimaryClick);
    }

    /// A panel that has the menu draws it itself; nothing to do here.
    fn context_menu(&self, _x: i32, _y: i32) {}

    fn secondary_activate(&self, _x: i32, _y: i32) {}

    fn scroll(&self, _delta: i32, _orientation: &str) {}

    #[zbus(signal)]
    async fn new_icon(emitter: &zbus::object_server::SignalEmitter<'_>) -> zbus::Result<()>;

    #[zbus(signal)]
    async fn new_tool_tip(emitter: &zbus::object_server::SignalEmitter<'_>) -> zbus::Result<()>;
}

#[cfg(target_os = "linux")]
async fn item_icon_changed(connection: &zbus::Connection) -> zbus::Result<()> {
    let item = connection
        .object_server()
        .interface::<_, Item>(ITEM_PATH)
        .await?;
    Item::new_icon(item.signal_emitter()).await
}

#[cfg(target_os = "linux")]
async fn item_tooltip_changed(connection: &zbus::Connection) -> zbus::Result<()> {
    let item = connection
        .object_server()
        .interface::<_, Item>(ITEM_PATH)
        .await?;
    Item::new_tool_tip(item.signal_emitter()).await
}

// ---------------------------------------------------------------------------
// com.canonical.dbusmenu

#[cfg(target_os = "linux")]
type Properties = std::collections::HashMap<String, zbus::zvariant::OwnedValue>;
#[cfg(target_os = "linux")]
type Layout3 = (i32, Properties, Vec<zbus::zvariant::OwnedValue>);

#[cfg(target_os = "linux")]
fn properties(node: &Node, names: &[String]) -> Properties {
    use zbus::zvariant::Value;
    let value = |value: Value<'_>| {
        value
            .try_to_owned()
            .expect("a value with no file descriptor")
    };
    let mut all = Properties::new();
    match &node.kind {
        Kind::Root => {
            all.insert("children-display".into(), value("submenu".into()));
        }
        Kind::Separator => {
            all.insert("type".into(), value("separator".into()));
        }
        Kind::Submenu { label } => {
            all.insert("label".into(), value(mnemonic_safe(label).into()));
            all.insert("children-display".into(), value("submenu".into()));
        }
        Kind::Item {
            label,
            checked,
            disabled,
            ..
        } => {
            all.insert("label".into(), value(mnemonic_safe(label).into()));
            all.insert("enabled".into(), value((!*disabled).into()));
            // Always advertise the checkmark toggle so an unchecked row
            // reads the same as elsewhere; only checked rows differ.
            all.insert("toggle-type".into(), value("checkmark".into()));
            all.insert("toggle-state".into(), value(i32::from(*checked).into()));
        }
    }
    if !names.is_empty() {
        all.retain(|name, _| names.contains(name));
    }
    all
}

/// `node` and what is under it down to `depth` levels (all if negative).
#[cfg(target_os = "linux")]
fn layout(node: &Node, depth: i32, names: &[String]) -> Layout3 {
    use zbus::zvariant::{StructureBuilder, Value};
    let children = if depth == 0 {
        Vec::new()
    } else {
        node.children
            .iter()
            .map(|child| {
                let (id, properties, children) = layout(child, depth - 1, names);
                let structure = StructureBuilder::new()
                    .add_field(id)
                    .add_field(properties)
                    .add_field(children)
                    .build()
                    .expect("a structure of three fields");
                Value::Structure(structure)
                    .try_to_owned()
                    .expect("a value with no file descriptor")
            })
            .collect()
    };
    (node.id, properties(node, names), children)
}

#[cfg(target_os = "linux")]
struct Menu {
    shared: Arc<Shared>,
}

#[cfg(target_os = "linux")]
impl Menu {
    fn new(shared: Arc<Shared>) -> Menu {
        Menu { shared }
    }

    fn click(&self, id: i32) {
        let event =
            self.shared
                .inner
                .lock()
                .ok()
                .and_then(|inner| match &inner.menu.find(id)?.kind {
                    Kind::Item {
                        action,
                        disabled: false,
                        ..
                    } => Some(action.clone()),
                    _ => None,
                });
        if let Some(action) = event {
            self.shared.push(TrayEvent::Action(action));
        }
    }
}

#[cfg(target_os = "linux")]
#[zbus::interface(name = "com.canonical.dbusmenu")]
impl Menu {
    #[zbus(property)]
    fn version(&self) -> u32 {
        3
    }

    #[zbus(property)]
    fn text_direction(&self) -> &str {
        "ltr"
    }

    #[zbus(property)]
    fn status(&self) -> &str {
        "normal"
    }

    #[zbus(property)]
    fn icon_theme_path(&self) -> Vec<String> {
        Vec::new()
    }

    fn get_layout(
        &self,
        parent_id: i32,
        recursion_depth: i32,
        property_names: Vec<String>,
    ) -> zbus::fdo::Result<(u32, Layout3)> {
        let inner = self
            .shared
            .inner
            .lock()
            .map_err(|_| zbus::fdo::Error::Failed("poisoned".into()))?;
        let parent = inner
            .menu
            .find(parent_id)
            .ok_or_else(|| zbus::fdo::Error::InvalidArgs("no such item".into()))?;
        Ok((
            inner.menu.revision,
            layout(parent, recursion_depth, &property_names),
        ))
    }

    fn get_group_properties(
        &self,
        ids: Vec<i32>,
        property_names: Vec<String>,
    ) -> Vec<(i32, Properties)> {
        let Ok(inner) = self.shared.inner.lock() else {
            return Vec::new();
        };
        fn collect<'a>(node: &'a Node, ids: &[i32], found: &mut Vec<&'a Node>) {
            if ids.is_empty() || ids.contains(&node.id) {
                found.push(node);
            }
            for child in &node.children {
                collect(child, ids, found);
            }
        }
        let mut found = Vec::new();
        collect(&inner.menu.root, &ids, &mut found);
        found
            .into_iter()
            .map(|node| (node.id, properties(node, &property_names)))
            .collect()
    }

    fn get_property(&self, id: i32, name: String) -> zbus::fdo::Result<zbus::zvariant::OwnedValue> {
        let inner = self
            .shared
            .inner
            .lock()
            .map_err(|_| zbus::fdo::Error::Failed("poisoned".into()))?;
        let node = inner
            .menu
            .find(id)
            .ok_or_else(|| zbus::fdo::Error::InvalidArgs("no such item".into()))?;
        properties(node, std::slice::from_ref(&name))
            .remove(&name)
            .ok_or_else(|| zbus::fdo::Error::InvalidArgs("no such property".into()))
    }

    fn event(&self, id: i32, event_id: &str, _data: zbus::zvariant::Value<'_>, _timestamp: u32) {
        if event_id == "clicked" {
            self.click(id);
        }
    }

    fn event_group(&self, events: Vec<(i32, String, zbus::zvariant::OwnedValue, u32)>) -> Vec<i32> {
        for (id, event_id, _, _) in events {
            if event_id == "clicked" {
                self.click(id);
            }
        }
        Vec::new()
    }

    /// Always answers that nothing changed: the layout holds the whole menu.
    fn about_to_show(&self, _id: i32) -> bool {
        false
    }

    fn about_to_show_group(&self, _ids: Vec<i32>) -> (Vec<i32>, Vec<i32>) {
        (Vec::new(), Vec::new())
    }

    #[zbus(signal)]
    async fn layout_updated(
        emitter: &zbus::object_server::SignalEmitter<'_>,
        revision: u32,
        parent: i32,
    ) -> zbus::Result<()>;

    /// Declared for completeness; a full-layout change always goes through
    /// `LayoutUpdated`, so no property delta is ever emitted.
    #[zbus(signal)]
    async fn items_properties_updated(
        emitter: &zbus::object_server::SignalEmitter<'_>,
        updated_props: Vec<(i32, Properties)>,
        removed_props: Vec<(i32, String)>,
    ) -> zbus::Result<()>;
}

#[cfg(target_os = "linux")]
async fn menu_layout_changed(connection: &zbus::Connection, revision: u32) -> zbus::Result<()> {
    let menu = connection
        .object_server()
        .interface::<_, Menu>(MENU_PATH)
        .await?;
    Menu::layout_updated(menu.signal_emitter(), revision, 0).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_shared::tray::TrayActionId;

    fn spec(items: Vec<TrayItemSpec>) -> TraySpec {
        TraySpec {
            icon: TrayIconKind::Stopped,
            tooltip: "tip".into(),
            items,
            hash: 1,
        }
    }

    fn action(id: TrayActionId, label: &str) -> TrayItemSpec {
        TrayItemSpec::Action {
            id,
            label: label.into(),
            checked: false,
            disabled: false,
        }
    }

    #[test]
    fn argb_pixmap_reorders_rgba_to_network_argb() {
        let (w, h, px) = rgba_to_argb_pixmap(1, 1, &[10, 20, 30, 40], 1);
        assert_eq!((w, h), (1, 1));
        assert_eq!(px, [40, 10, 20, 30]);
        // Upscaled: every pixel is the single source pixel.
        let (w, h, px) = rgba_to_argb_pixmap(1, 1, &[255, 0, 0, 255], 16);
        assert_eq!((w, h), (16, 16));
        assert_eq!(px.len(), 16 * 16 * 4);
        assert!(px.as_chunks::<4>().0.iter().all(|p| p == &[255, 255, 0, 0]));
        // Short source never panics and stays transparent.
        let (_, _, px) = rgba_to_argb_pixmap(4, 4, &[1, 2], 2);
        assert_eq!(px, vec![0; 16]);
    }

    #[test]
    fn layout_ids_are_depth_first_and_round_trip() {
        let layout = build_layout(
            &spec(vec![
                action(TrayActionId::OpenDashboard, "Open"),
                TrayItemSpec::Separator,
                TrayItemSpec::Submenu {
                    label: "Mode".into(),
                    items: vec![action(TrayActionId::Quit, "Quit")],
                },
            ]),
            7,
        );
        assert_eq!(layout.revision, 7);
        assert_eq!(layout.root.id, 0);
        assert_eq!(layout.root.children.len(), 3);
        // Depth-first: root action 1, separator 2, submenu 3, its child 4.
        assert!(matches!(
            layout.find(1).map(|n| &n.kind),
            Some(Kind::Item {
                action: TrayActionId::OpenDashboard,
                ..
            })
        ));
        assert!(matches!(
            layout.find(2).map(|n| &n.kind),
            Some(Kind::Separator)
        ));
        assert!(matches!(
            layout.find(3).map(|n| &n.kind),
            Some(Kind::Submenu { label }) if label == "Mode"
        ));
        assert!(matches!(
            layout.find(4).map(|n| &n.kind),
            Some(Kind::Item {
                action: TrayActionId::Quit,
                ..
            })
        ));
        assert_eq!(layout.find(99), None);
    }

    #[test]
    fn checked_and_disabled_survive_flattening() {
        let layout = build_layout(
            &spec(vec![TrayItemSpec::Action {
                id: TrayActionId::ToggleTun,
                label: "TUN".into(),
                checked: true,
                disabled: true,
            }]),
            1,
        );
        assert!(matches!(
            layout.find(1).map(|n| &n.kind),
            Some(Kind::Item {
                checked: true,
                disabled: true,
                ..
            })
        ));
    }

    #[test]
    fn mnemonic_underscore_is_doubled() {
        assert_eq!(mnemonic_safe("a_b_c"), "a__b__c");
        assert_eq!(mnemonic_safe("plain"), "plain");
    }
}
