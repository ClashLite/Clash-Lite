//! Shared desktop Agent/UI line-JSON IPC layer used by `mac_lite` (macOS) and
//! `desktop_agent` (Windows/Linux). Platform modules supply only transport
//! setup, authentication, and process spawning.

use crate::preferences::Page;
use crate::service::Message;
use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Read, Write},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
        mpsc::Sender,
    },
    time::Duration,
};

/// Framed byte stream shared by Unix sockets (macOS/Linux) and loopback TCP (Windows).
pub(crate) trait StreamIo: Read + Write + Send {
    fn try_clone_box(&self) -> std::io::Result<Box<dyn StreamIo>>;
}

impl StreamIo for std::net::TcpStream {
    fn try_clone_box(&self) -> std::io::Result<Box<dyn StreamIo>> {
        Ok(Box::new(self.try_clone()?))
    }
}

#[cfg(unix)]
impl StreamIo for std::os::unix::net::UnixStream {
    fn try_clone_box(&self) -> std::io::Result<Box<dyn StreamIo>> {
        Ok(Box::new(self.try_clone()?))
    }
}

pub(crate) type Writer = Arc<Mutex<Box<dyn StreamIo>>>;

static CONNECTIONS: OnceLock<Mutex<Vec<(u64, Writer)>>> = OnceLock::new();
static NEXT_CONNECTION: AtomicU64 = AtomicU64::new(1);
static SERVICE_TX: OnceLock<Sender<Message>> = OnceLock::new();

fn connections() -> &'static Mutex<Vec<(u64, Writer)>> {
    CONNECTIONS.get_or_init(|| Mutex::new(Vec::new()))
}

pub(crate) fn bind_service(tx: Sender<Message>) {
    let _ = SERVICE_TX.set(tx);
}

pub fn has_client() -> bool {
    !connections()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_empty()
}

pub(crate) fn encode_line<T: serde::Serialize, R>(
    value: &T,
    f: impl FnOnce(&[u8]) -> R,
) -> serde_json::Result<R> {
    thread_local! {
        static BUF: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    BUF.with_borrow_mut(|buf| {
        buf.clear();
        let out = match serde_json::to_writer(&mut *buf, value) {
            Ok(()) => {
                buf.push(b'\n');
                Ok(f(buf))
            }
            Err(err) => Err(err),
        };
        if buf.capacity() > 1024 * 1024 {
            buf.clear();
            buf.shrink_to(16 * 1024);
        }
        out
    })
}

pub(crate) fn write_line<T: serde::Serialize>(writer: &Writer, value: &T) -> std::io::Result<()> {
    encode_line(value, |bytes| {
        let mut stream = writer.lock().unwrap_or_else(|e| e.into_inner());
        stream.write_all(bytes)?;
        stream.flush()
    })
    .map_err(std::io::Error::other)?
}

fn remove_connection(id: u64) {
    let mut list = connections().lock().unwrap_or_else(|e| e.into_inner());
    list.retain(|(connection, _)| *connection != id);
    if list.is_empty() {
        drop(list);
        crate::session::set_remote_visibility(false, None);
        crate::session::poke();
    }
}

/// Serves one authenticated connection until EOF or error.
pub(crate) fn serve_reader(
    mut reader: BufReader<Box<dyn StreamIo>>,
    writer_stream: Box<dyn StreamIo>,
) {
    let id = NEXT_CONNECTION.fetch_add(1, Ordering::Relaxed);
    let writer: Writer = Arc::new(Mutex::new(writer_stream));
    connections()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .push((id, Arc::clone(&writer)));
    crate::session::poke();

    let write_stream = Arc::clone(&writer);
    let closed = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let write_closed = Arc::clone(&closed);
    crate::platform::spawn_compact("agent-ipc-write", 512 * 1024, move || {
        send_channels(&write_stream, &write_closed);
        remove_connection(id);
    });

    let mut line = String::new();
    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {}
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Ok(req) = serde_json::from_str::<ClientReq>(trimmed) {
            handle_client_message(req, &writer);
        }
        if line.capacity() > 64 * 1024 {
            line.clear();
            line.shrink_to(16 * 1024);
        }
    }
    closed.store(true, Ordering::Release);
    crate::session::notify_channel_change();
    remove_connection(id);
}

#[derive(serde::Serialize)]
struct Envelope<'a, T: serde::Serialize> {
    op: &'a str,
    rev: u64,
    data: &'a T,
}

#[derive(serde::Serialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub(crate) enum WireOut<'a, T: serde::Serialize> {
    Reply { id: u64, value: &'a T },
    Show { page: Option<Page>, checks: bool },
    Close,
}

#[derive(serde::Serialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub(crate) enum ClientOut<'a> {
    Hello,
    Message {
        message: &'a Message,
    },
    Visible {
        visible: bool,
        page: Page,
    },
    Clear,
    ReadLink {
        id: u64,
        flow: u64,
    },
    RenderConfig {
        id: u64,
    },
    ReadHistory {
        id: u64,
        profile: u64,
    },
    ReadVersion {
        id: u64,
        profile: u64,
        version: &'a str,
    },
}

#[derive(serde::Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
#[allow(clippy::large_enum_variant)]
enum ClientReq {
    Hello,
    Message {
        message: Message,
    },
    Visible {
        #[serde(default)]
        visible: bool,
        #[serde(default)]
        page: Option<Page>,
    },
    Clear,
    ReadLink {
        id: u64,
        flow: u64,
    },
    RenderConfig {
        id: u64,
    },
    ReadHistory {
        id: u64,
        profile: u64,
    },
    ReadVersion {
        id: u64,
        profile: u64,
        version: String,
    },
    #[serde(other)]
    Unknown,
}

fn send_channel<T: serde::Serialize>(
    writer: &Writer,
    op: &str,
    rev: crate::session::ChannelRev,
    data: &T,
) -> bool {
    write_line(
        writer,
        &Envelope {
            op,
            rev: rev.as_u64(),
            data,
        },
    )
    .is_ok()
}

fn send_channels(writer: &Writer, closed: &std::sync::atomic::AtomicBool) {
    let mut sent = crate::session::ChannelRevs::never_sent();
    loop {
        if closed.load(Ordering::Acquire) {
            return;
        }
        let event_seq = crate::session::channel_event_seq();
        let revs = crate::session::channel_revisions();
        let (visible, page) = crate::session::remote_visible_page();
        if revs.status != sent.status {
            let data = crate::session::status_channel();
            if !send_channel(writer, "ch_status", revs.status, &data) {
                return;
            }
            sent.status = revs.status;
        }
        if revs.rate != sent.rate {
            let data = crate::session::rate_channel();
            if !send_channel(writer, "ch_rate", revs.rate, &data) {
                return;
            }
            sent.rate = revs.rate;
        }
        if revs.groups != sent.groups {
            let data = crate::session::groups_channel();
            if !send_channel(writer, "ch_groups", revs.groups, &data) {
                return;
            }
            sent.groups = revs.groups;
        }
        if revs.providers != sent.providers {
            let data = crate::session::providers_channel();
            if !send_channel(writer, "ch_providers", revs.providers, &data) {
                return;
            }
            sent.providers = revs.providers;
        }
        if revs.rules != sent.rules {
            let data = crate::session::rules_channel();
            if !send_channel(writer, "ch_rules", revs.rules, &data) {
                return;
            }
            sent.rules = revs.rules;
        }
        if revs.logs != sent.logs && visible && matches!(page, Page::Logs | Page::Test) {
            let data = crate::session::logs_channel();
            if !send_channel(writer, "ch_logs", revs.logs, &data) {
                return;
            }
            sent.logs = revs.logs;
        }
        if revs.flows != sent.flows && visible && page == Page::Links {
            let data = crate::session::flows_channel();
            if !send_channel(writer, "ch_flows", revs.flows, &data) {
                return;
            }
            sent.flows = revs.flows;
        }
        if revs.features != sent.features {
            let data = crate::session::features_channel();
            if !send_channel(writer, "ch_features", revs.features, &data) {
                return;
            }
            sent.features = revs.features;
        }
        crate::session::wait_channel_change(event_seq, Duration::from_millis(250));
    }
}

fn forward_reply<T: serde::Serialize + Send + 'static>(
    id: u64,
    writer: &Writer,
    make_msg: impl FnOnce(async_channel::Sender<T>) -> Message,
) {
    let (reply, response) = async_channel::bounded(1);
    let Some(tx) = SERVICE_TX.get() else {
        return;
    };
    if tx.send(make_msg(reply)).is_err() {
        return;
    }
    let writer = Arc::clone(writer);
    crate::platform::spawn_compact("agent-ipc-reply", 256 * 1024, move || {
        if let Ok(result) = response.recv_blocking() {
            let _ = write_line(&writer, &WireOut::Reply { id, value: &result });
        }
    });
}

fn handle_client_message(req: ClientReq, writer: &Writer) {
    match req {
        ClientReq::Message { message } => {
            if let Some(tx) = SERVICE_TX.get() {
                let _ = tx.send(message);
            }
        }
        ClientReq::Visible { visible, page } => {
            crate::session::set_remote_visibility(visible, page);
        }
        ClientReq::Clear => {
            crate::session::clear();
            crate::session::poke();
        }
        ClientReq::ReadLink { id, flow } => {
            forward_reply(id, writer, |reply| Message::ReadLink(flow, reply));
        }
        ClientReq::RenderConfig { id } => {
            forward_reply(id, writer, Message::RenderConfig);
        }
        ClientReq::ReadHistory { id, profile } => {
            forward_reply(id, writer, |reply| Message::ReadHistory(profile, reply));
        }
        ClientReq::ReadVersion {
            id,
            profile,
            version,
        } => {
            forward_reply(id, writer, |tx| Message::ReadVersion {
                id: profile,
                version,
                tx,
            });
        }
        ClientReq::Hello | ClientReq::Unknown => {}
    }
}

/// Asks every attached UI process to exit cleanly (the agent keeps running).
pub fn close_helpers() {
    let message: WireOut<'static, ()> = WireOut::Close;
    let list = connections().lock().unwrap_or_else(|e| e.into_inner());
    for (_, writer) in list.iter() {
        let _ = write_line(writer, &message);
    }
}

/// Sends `Show` to all attached UI clients; returns true if at least one received it.
pub(crate) fn broadcast_show(page: Option<Page>, checks: bool) -> bool {
    let message: WireOut<'static, ()> = WireOut::Show { page, checks };
    let list = connections().lock().unwrap_or_else(|e| e.into_inner());
    let mut sent = false;
    for (_, writer) in list.iter() {
        if write_line(writer, &message).is_ok() {
            sent = true;
        }
    }
    sent
}

// ---------------------------------------------------------------------------
// Window-side client
// ---------------------------------------------------------------------------

enum Pending {
    Link(async_channel::Sender<Option<String>>),
    Render(async_channel::Sender<Result<String, String>>),
    History(async_channel::Sender<Vec<crate::subscriptions::Version>>),
    Version(async_channel::Sender<Result<String, String>>),
}

static CLIENT: OnceLock<Mutex<Box<dyn StreamIo>>> = OnceLock::new();
static PENDING: OnceLock<Mutex<HashMap<u64, Pending>>> = OnceLock::new();
static NEXT_REQUEST: AtomicU64 = AtomicU64::new(1);

fn pending() -> &'static Mutex<HashMap<u64, Pending>> {
    PENDING.get_or_init(|| Mutex::new(HashMap::new()))
}

fn client_write<T: serde::Serialize>(value: &T) {
    let Some(client) = CLIENT.get() else {
        return;
    };
    let _ = encode_line(value, |bytes| {
        let mut stream = client.lock().unwrap_or_else(|e| e.into_inner());
        let _ = stream.write_all(bytes);
        let _ = stream.flush();
    });
}

fn next_request() -> u64 {
    NEXT_REQUEST.fetch_add(1, Ordering::Relaxed)
}

pub(crate) fn client_message(message: Message) {
    match message {
        Message::ReadLink(flow, reply) => {
            let id = next_request();
            pending()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(id, Pending::Link(reply));
            client_write(&ClientOut::ReadLink { id, flow });
        }
        Message::RenderConfig(reply) => {
            let id = next_request();
            pending()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(id, Pending::Render(reply));
            client_write(&ClientOut::RenderConfig { id });
        }
        Message::ReadHistory(profile, reply) => {
            let id = next_request();
            pending()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(id, Pending::History(reply));
            client_write(&ClientOut::ReadHistory { id, profile });
        }
        Message::ReadVersion {
            id: profile,
            version,
            tx: reply,
        } => {
            let id = next_request();
            pending()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(id, Pending::Version(reply));
            client_write(&ClientOut::ReadVersion {
                id,
                profile,
                version: &version,
            });
        }
        message => {
            client_write(&ClientOut::Message { message: &message });
        }
    }
}

pub(crate) fn client_clear_logs() {
    client_write(&ClientOut::Clear);
}

pub fn client_visible(visible: bool, page: Page) {
    client_write(&ClientOut::Visible { visible, page });
}

#[derive(serde::Deserialize)]
#[serde(tag = "op")]
#[allow(dead_code)]
enum WireIn {
    #[serde(rename = "ch_status")]
    Status {
        rev: u64,
        data: Box<crate::session::StatusMsg>,
    },
    #[serde(rename = "ch_rate")]
    Rate {
        rev: u64,
        data: crate::session::RateMsg,
    },
    #[serde(rename = "ch_groups")]
    Groups {
        rev: u64,
        data: crate::session::GroupsMsg,
    },
    #[serde(rename = "ch_providers")]
    Providers {
        rev: u64,
        data: crate::session::ProvidersMsg,
    },
    #[serde(rename = "ch_rules")]
    Rules {
        rev: u64,
        data: crate::session::RulesMsg,
    },
    #[serde(rename = "ch_logs")]
    Logs {
        rev: u64,
        data: crate::session::LogsMsg,
    },
    #[serde(rename = "ch_flows")]
    Flows {
        rev: u64,
        data: crate::session::FlowsMsg,
    },
    #[serde(rename = "ch_features")]
    Features {
        rev: u64,
        data: crate::session::FeaturesMsg,
    },
    #[serde(rename = "reply")]
    Reply { id: u64, value: serde_json::Value },
    #[serde(rename = "show")]
    Show { page: Option<Page>, checks: bool },
    #[serde(rename = "close")]
    Close,
    #[serde(other)]
    Unknown,
}

pub(crate) fn handle_server_message(line: &str) {
    let Ok(message) = serde_json::from_str::<WireIn>(line) else {
        return;
    };
    match message {
        WireIn::Status { data, .. } => crate::session::apply_remote_status(*data),
        WireIn::Rate { data, .. } => crate::session::apply_remote_rate(data),
        WireIn::Groups { data, .. } => crate::session::apply_remote_groups(data),
        WireIn::Providers { data, .. } => crate::session::apply_remote_providers(data),
        WireIn::Rules { data, .. } => crate::session::apply_remote_rules(data),
        WireIn::Logs { data, .. } => crate::session::apply_remote_logs(data),
        WireIn::Flows { data, .. } => crate::session::apply_remote_flows(data),
        WireIn::Features { data, .. } => crate::session::apply_remote_features(data),
        WireIn::Reply { id, value } => {
            let Some(pending_request) = pending()
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&id)
            else {
                return;
            };
            match pending_request {
                Pending::Link(sender) => {
                    if let Ok(result) = clashlite_common::from_json_value::<Option<String>>(&value)
                    {
                        let _ = sender.try_send(result);
                    }
                }
                Pending::Render(sender) => {
                    if let Ok(result) =
                        clashlite_common::from_json_value::<Result<String, String>>(&value)
                    {
                        let _ = sender.try_send(result);
                    }
                }
                Pending::History(sender) => {
                    if let Ok(result) = clashlite_common::from_json_value::<
                        Vec<crate::subscriptions::Version>,
                    >(&value)
                    {
                        let _ = sender.try_send(result);
                    }
                }
                Pending::Version(sender) => {
                    if let Ok(result) =
                        clashlite_common::from_json_value::<Result<String, String>>(&value)
                    {
                        let _ = sender.try_send(result);
                    }
                }
            }
        }
        WireIn::Show { page, checks } => {
            if checks {
                crate::session::request_checks();
            }
            if let Some(page) = page {
                crate::session::show_page(page);
            } else {
                crate::session::ask_show();
            }
        }
        WireIn::Close => crate::session::request_local_quit(),
        WireIn::Unknown => {}
    }
}

/// Attaches the UI process to an already-connected stream and starts the reader loop.
pub(crate) fn attach_client(stream: Box<dyn StreamIo>) -> Result<(), String> {
    let writer = stream.try_clone_box().map_err(|error| error.to_string())?;
    let _ = CLIENT.set(Mutex::new(writer));
    crate::platform::spawn_compact("agent-ipc-client", 512 * 1024, move || {
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        loop {
            line.clear();
            match reader.read_line(&mut line) {
                Ok(0) | Err(_) => break,
                Ok(_) => {}
            }
            let trimmed = line.trim();
            if !trimmed.is_empty() {
                handle_server_message(trimmed);
            }
            if line.capacity() > 64 * 1024 {
                line.clear();
                line.shrink_to(16 * 1024);
            }
        }
        crate::session::request_local_quit();
    });
    client_write(&ClientOut::Hello);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_condvar_wakes_immediately_on_notify() {
        let seq = crate::session::channel_event_seq();
        let handle = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(5));
            crate::session::notify_channel_change();
        });
        let started = std::time::Instant::now();
        crate::session::wait_channel_change(seq, Duration::from_secs(2));
        let elapsed = started.elapsed();
        handle.join().unwrap();
        assert!(
            elapsed < Duration::from_millis(200),
            "condvar should wake promptly on notify, took {elapsed:?}"
        );
    }

    #[test]
    fn wire_shapes_roundtrip_client_and_server_envelopes() {
        let show = serde_json::to_string(&WireOut::<()>::Show {
            page: Some(Page::Proxy),
            checks: true,
        })
        .unwrap();
        assert!(show.contains("\"op\":\"show\""));
        assert!(show.contains("\"checks\":true"));

        let close = serde_json::to_string(&WireOut::<()>::Close).unwrap();
        assert_eq!(close, "{\"op\":\"close\"}");
        assert!(matches!(
            serde_json::from_str::<WireIn>(&close).unwrap(),
            WireIn::Close
        ));

        let clear = serde_json::to_string(&ClientOut::Clear).unwrap();
        assert!(matches!(
            serde_json::from_str::<ClientReq>(&clear).unwrap(),
            ClientReq::Clear
        ));
    }
}
