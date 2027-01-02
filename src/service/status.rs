use super::*;
#[derive(Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Library {
    pub cards: Vec<Card>,
    pub busy: bool,
    #[serde(default)]
    pub refreshing: Option<u64>,
    #[serde(default)]
    pub automatic: bool,
    pub result: Option<Result<String, String>>,
    /// The batch refresh running now or just finished.
    #[serde(default)]
    pub updates: Option<crate::subscriptions::Batch>,
    /// The user asked to stop the batch; the download in flight still finishes.
    #[serde(default)]
    pub cancelling: bool,
    /// Name of the card removed last while the service can still put it back.
    #[serde(default)]
    pub removed: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removal_ticket: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_user_agent: Option<String>,
}
/// Serialized in lowercase, as the earlier string values were.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Phase {
    /// No status has arrived from the service yet.
    #[default]
    Connecting,
    Idle,
    Starting,
    Running,
}
/// Android's first run after an in-place upgrade. Never part of desktop IPC.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LegacyLoad {
    Reading,
    Failed(u64),
    HistoryFailed(u64),
}

/// Runtime status of the local read-only MCP server (`127.0.0.1`).
#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpStatus {
    pub running: bool,
    pub port: u16,
    pub endpoint: String,
    pub token: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

#[derive(Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Status {
    #[serde(skip)]
    pub legacy_load: Option<LegacyLoad>,
    #[serde(default)]
    pub started_at: u64,
    /// Two reloads can share a wall-clock second. Never reuse a pending test on a new core.
    #[serde(default)]
    pub core_generation: u64,
    #[serde(default)]
    pub proxy_started_at: u64,
    #[serde(default)]
    pub bandwidth: Box<crate::bandwidth::Report>,
    #[serde(default)]
    pub bandwidth_auto: bool,
    #[serde(default)]
    pub delay_group: Option<String>,
    #[serde(default)]
    pub delay_node: Option<String>,
    #[serde(default)]
    pub update: Box<crate::updater::State>,
    #[serde(default)]
    pub update_prompt: bool,
    #[serde(default)]
    pub update_confirm: bool,
    #[serde(default)]
    pub network: Mode,
    #[serde(default)]
    pub tun_authorizing: bool,
    #[serde(default)]
    pub proxy_authorizing: bool,
    #[serde(default)]
    pub system_proxy: Option<crate::network::SystemProxy>,
    #[serde(default)]
    pub recovery: bool,
    #[serde(default)]
    pub network_error: Option<String>,
    #[serde(default)]
    pub library: Box<Library>,
    #[serde(default)]
    pub dns: crate::dns::Settings,
    #[serde(default)]
    pub bypass: Vec<String>,
    #[serde(default)]
    pub notice: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notice_success: Option<bool>,
    pub prefs: Preferences,
    pub save_failed: bool,
    pub available: bool,
    pub yaml: String,
    pub phase: Phase,
    pub error: Option<String>,
    #[serde(default)]
    pub restart_exhausted: bool,
    pub version: String,
    #[serde(default)]
    pub mode: crate::proxy::ProxyMode,
    #[serde(default)]
    pub favorites: std::collections::BTreeSet<String>,
    pub endpoint: String,
    #[serde(default)]
    pub http_port: Option<u16>,
    pub rate: Option<Rate>,
    #[serde(skip)]
    pub samples: std::sync::Arc<std::collections::VecDeque<(u64, u64)>>,
    /// Bytes down and up since this core started, summed from its once-a-second rates.
    #[serde(skip)]
    pub totals: (u64, u64),
    #[serde(skip)]
    pub traffic: std::sync::Arc<crate::traffic::Summary>,
    #[serde(default)]
    pub geo: GeoState,
    /// The last quick repair, kept only while it has something to show.
    #[serde(default)]
    pub repair: Option<RepairReport>,
    /// Local read-only MCP server runtime state.
    #[serde(default)]
    pub mcp: McpStatus,
}
impl Status {
    /// The mobile tunnel must keep its listener throughout authorization and recovery.
    pub fn mobile_port_locked(&self) -> bool {
        // The TUN can outlive a stopped or failed engine while Android hands it off.
        self.phase != Phase::Idle
            || self.network.active()
            || self.tun_authorizing
            || self.proxy_authorizing
            || self.recovery
    }

    /// Equality of everything except the four live traffic fields. The session
    /// wake loop uses this to skip rebuilding UI on traffic-only updates
    /// without cloning the previous status or its sample buffers.
    pub(crate) fn same_without_live_samples(&self, other: &Self) -> bool {
        self.legacy_load == other.legacy_load
            && self.started_at == other.started_at
            && self.core_generation == other.core_generation
            && self.proxy_started_at == other.proxy_started_at
            && self.bandwidth == other.bandwidth
            && self.bandwidth_auto == other.bandwidth_auto
            && self.delay_group == other.delay_group
            && self.delay_node == other.delay_node
            && self.update == other.update
            && self.update_prompt == other.update_prompt
            && self.update_confirm == other.update_confirm
            && self.network == other.network
            && self.tun_authorizing == other.tun_authorizing
            && self.proxy_authorizing == other.proxy_authorizing
            && self.system_proxy == other.system_proxy
            && self.recovery == other.recovery
            && self.network_error == other.network_error
            && self.library == other.library
            && self.dns == other.dns
            && self.bypass == other.bypass
            && self.notice == other.notice
            && self.notice_success == other.notice_success
            && self.prefs == other.prefs
            && self.save_failed == other.save_failed
            && self.available == other.available
            && self.yaml == other.yaml
            && self.phase == other.phase
            && self.error == other.error
            && self.restart_exhausted == other.restart_exhausted
            && self.version == other.version
            && self.mode == other.mode
            && self.favorites == other.favorites
            && self.endpoint == other.endpoint
            && self.http_port == other.http_port
            && self.geo == other.geo
            && self.repair == other.repair
            && self.mcp == other.mcp
    }

    pub fn testing(&self) -> bool {
        self.bandwidth.running || self.delay_group.is_some() || self.delay_node.is_some()
    }
    pub(super) fn running(files: &Files, c: &Core) -> Self {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Self {
            started_at: crate::subscriptions::now(),
            core_generation: NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            phase: Phase::Running,
            version: c.version.clone(),
            mode: c.mode,
            endpoint: c.endpoint.clone(),
            http_port: c.http_port,
            ..Self::idle(files)
        }
    }
    pub(super) fn idle(files: &Files) -> Self {
        fn name(p: &Path) -> String {
            p.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        }
        let cards = files.profiles.cards();
        Self {
            prefs: files.prefs,
            dns: files.dns.clone(),
            bypass: files.bypass.clone(),
            available: files.exe.is_file(),
            version: env!("CONCORD_VERSION").into(),
            favorites: files
                .profiles
                .choices()
                .map(|c| c.favorites.clone())
                .unwrap_or_default(),
            error: (!files.exe.is_file()).then(|| t().service.core_missing.into()),
            yaml: cards
                .iter()
                .find(|p| p.active)
                .map_or_else(|| name(&files.yaml), |p| p.name.clone()),
            library: Box::new(Library {
                cards,
                removed: files
                    .profiles
                    .removed_card()
                    .map(|kept| kept.name().to_owned()),
                removal_ticket: files.profiles.removed_card().map(|kept| kept.ticket),
                default_user_agent: files.profiles.default_user_agent().map(str::to_owned),
                ..Default::default()
            }),
            phase: Phase::Idle,
            ..Default::default()
        }
    }
}
#[derive(Serialize, Deserialize, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    #[serde(skip)]
    Startup,
    Start,
    Stop,
    Restart,
}

#[derive(Serialize, Deserialize)]
pub enum Message {
    #[serde(skip)]
    RetryLegacy {
        attempt: u64,
        skip_history: bool,
    },
    #[cfg(test)]
    #[serde(skip)]
    CrashTestCore,
    Bandwidth(Option<(String, bool)>),
    /// The in-process Android confirmation must survive the service queue.
    #[serde(skip)]
    ReviewedBandwidth(String, bool, crate::bandwidth::Review),
    Update(crate::updater::Action),
    Network(Mode),
    #[cfg(any(target_os = "android", test))]
    #[serde(skip)]
    AndroidVpnStopped(u64),
    ReadRules,
    /// Rebase idle counters after midnight without a background wakeup timer.
    #[serde(skip)]
    RefreshTraffic,
    #[cfg(any(target_os = "android", test))]
    #[serde(skip)]
    StageBackup {
        links: bool,
        tx: async_channel::Sender<Result<crate::backup::mobile::Staged, &'static str>>,
    },
    #[serde(skip)]
    ReadLink(u64, async_channel::Sender<Option<String>>),
    #[serde(skip)]
    ReadHistory(
        u64,
        async_channel::Sender<Vec<crate::subscriptions::Version>>,
    ),
    #[serde(skip)]
    ReadVersion {
        id: u64,
        version: String,
        tx: async_channel::Sender<Result<String, String>>,
    },
    /// Ends the undo window of the last removal from its strip.
    DismissRemoval(u64),
    SubscriptionUserAgent(Option<String>),
    #[serde(skip)]
    RenderConfig(async_channel::Sender<Result<String, String>>),
    QuickRepair,
    /// Only the in-process mobile adapter can send a confirmed maintenance plan.
    #[serde(skip)]
    MobileMaintenance(MobileMaintenance, u64),
    Connections(u64),
    CloseConnections(Option<String>),
    /// A mobile confirmation is only valid for the core that supplied the rows.
    #[serde(skip)]
    ProfileCloseConnections {
        profile: u64,
        core_generation: u64,
        id: Option<String>,
    },
    Subscription(Operation),
    /// In-process confirmations are bound to the catalog revision visible
    /// when the mobile panel opened.
    #[serde(skip)]
    MobileCatalog(u64, Operation),
    #[serde(skip)]
    MobileCancelUpdates(u64),
    /// Stops the running batch refresh after the download in flight.
    CancelUpdates,
    Feature(crate::features::common::FeatureCommand),
    #[serde(skip)]
    PrecheckExtensions(crate::features::enhance::review::Request),

    #[serde(skip)]
    Prepared(crate::subscriptions::Prepared),
    /// In-process mobile actions carry the profile seen by the user through
    /// to the service queue, even if another request changes profiles first.
    #[serde(skip)]
    ProfileProxy(u64, crate::proxy::Request),
    /// Only a stopped, unchanged profile can accept a preview operation.
    #[serde(skip)]
    MobilePreview {
        profile: u64,
        revision: u64,
        request: crate::proxy::Request,
    },
    /// An automatic probe is valid only for the originating VPN connection.
    #[serde(skip)]
    MobileExitDelay {
        profile: u64,
        core_generation: u64,
        node: String,
    },
    Proxy(crate::proxy::Request),
    Run(Action),
    Pick(PathBuf),
    Set(Change),
    ResetMcpToken,
    Dns(crate::dns::Settings),
    /// Save the secure preset and custom payload together, with one restart.
    DnsMode(bool, crate::dns::Settings),
    /// Check the mobile editor's snapshot again on the service thread.
    #[serde(skip)]
    MobileDnsMode(u64, bool, crate::dns::Settings),
    /// Extra hosts that skip the system proxy, already split by [`crate::network::parse_bypass`].
    Bypass(Vec<String>),
    FlushDns,
    /// A fixed-target diagnostic. No controller secret or raw error leaves Rust.
    #[serde(skip)]
    MobileDiagnosis(crate::diagnose::mobile::Job),
    Backup {
        path: PathBuf,
        links: bool,
    },
    Restore(PathBuf),
    #[serde(skip)]
    RestoreBundle(Box<crate::backup::Bundle>),
    Geo(GeoRequest),
    Quit,
}
#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub enum GeoRequest {
    /// Downloads from the given sources; empty strings mean the defaults.
    Update {
        site: String,
        mmdb: String,
    },
    Reset,
}
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GeoState {
    #[serde(default)]
    pub scheduled: bool,
    pub meta: crate::geo::Meta,
    pub busy: bool,
    pub result: Option<Result<String, String>>,
}

/// UI-independent control handle over the Rust service thread, shared by desktop UI,
/// headless tests, and future Web dashboard backends.
#[derive(Clone)]
pub struct ServiceClient {
    tx: mpsc::Sender<Message>,
}

#[allow(dead_code)]
impl ServiceClient {
    pub fn new(tx: mpsc::Sender<Message>) -> Self {
        Self { tx }
    }
    pub fn send(&self, msg: Message) -> bool {
        self.tx.send(msg).is_ok()
    }
    pub fn run(&self, action: Action) -> bool {
        self.send(Message::Run(action))
    }
    pub fn set_pref(&self, change: Change) -> bool {
        self.send(Message::Set(change))
    }
    pub fn set_network(&self, mode: Mode) -> bool {
        self.send(Message::Network(mode))
    }
    pub fn proxy(&self, req: crate::proxy::Request) -> bool {
        self.send(Message::Proxy(req))
    }
    pub fn quick_repair(&self) -> bool {
        self.send(Message::QuickRepair)
    }
    pub fn quit(&self) -> bool {
        self.send(Message::Quit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mobile_listener_stays_locked_until_all_network_transitions_finish() {
        for phase in [
            Phase::Idle,
            Phase::Connecting,
            Phase::Starting,
            Phase::Running,
        ] {
            for network in [Mode::Local, Mode::Tun, Mode::System, Mode::Both] {
                for flags in 0..8 {
                    let status = Status {
                        phase,
                        network,
                        tun_authorizing: flags & 1 != 0,
                        proxy_authorizing: flags & 2 != 0,
                        recovery: flags & 4 != 0,
                        ..Default::default()
                    };
                    let editable = matches!((phase, network, flags), (Phase::Idle, Mode::Local, 0));
                    assert_eq!(
                        status.mobile_port_locked(),
                        !editable,
                        "{phase:?}/{network:?}/{flags}"
                    );
                }
            }
        }
    }

    #[test]
    fn live_sample_changes_keep_the_static_status_equal() {
        let base = Status::default();
        let mut live = base.clone();
        live.rate = Some(crate::core::Rate { down: 10, up: 20 });
        std::sync::Arc::make_mut(&mut live.samples).push_back((10, 20));
        live.totals = (30, 40);
        live.traffic = std::sync::Arc::new(Default::default());

        assert!(base != live);
        assert!(base.same_without_live_samples(&live));
        assert!(live.same_without_live_samples(&base));
    }

    #[test]
    fn non_live_status_changes_force_the_dashboard_to_refresh() {
        let base = Status::default();
        macro_rules! changed {
            ($field:ident = $value:expr) => {{
                let mut other = base.clone();
                other.$field = $value;
                assert!(base != other, "{}", stringify!($field));
                assert!(!base.same_without_live_samples(&other), stringify!($field));
                assert!(!other.same_without_live_samples(&base), stringify!($field));
            }};
        }

        changed!(started_at = 1);
        changed!(core_generation = 1);
        changed!(proxy_started_at = 1);
        changed!(bandwidth_auto = true);
        changed!(delay_group = Some("synthetic-group".into()));
        changed!(delay_node = Some("synthetic-node".into()));
        changed!(update_prompt = true);
        changed!(update_confirm = true);
        changed!(network = crate::network::Mode::System);
        changed!(tun_authorizing = true);
        changed!(proxy_authorizing = true);
        changed!(recovery = true);
        changed!(network_error = Some("synthetic".into()));
        changed!(
            library = Box::new(Library {
                busy: true,
                ..Default::default()
            })
        );
        changed!(
            dns = crate::dns::Settings {
                fake_ip: true,
                ..Default::default()
            }
        );
        changed!(bypass = vec!["localhost".into()]);
        changed!(notice = Some("synthetic notice".into()));
        changed!(notice_success = Some(false));
        changed!(save_failed = true);
        changed!(available = true);
        changed!(yaml = "synthetic profile".into());
        changed!(phase = Phase::Idle);
        changed!(error = Some("synthetic error".into()));
        changed!(restart_exhausted = true);
        changed!(version = "synthetic".into());
        changed!(mode = crate::proxy::ProxyMode::Direct);
        changed!(endpoint = "synthetic".into());
        changed!(http_port = Some(7890));
        let mut prefs = base.clone();
        prefs.prefs.dark = Some(true);
        assert!(!base.same_without_live_samples(&prefs));
        let mut geo = base.clone();
        geo.geo.busy = true;
        assert!(!base.same_without_live_samples(&geo));
        let mut removed = base.clone();
        removed.library.removed = Some("removed last".into());
        assert!(!base.same_without_live_samples(&removed));
        changed!(
            repair = Some(RepairReport {
                blocked: Some(RepairBlock::NoConfig),
                steps: Vec::new(),
            })
        );
    }
}
