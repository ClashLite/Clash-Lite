use super::*;
#[derive(Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Library {
    pub cards: Vec<Card>,
    pub busy: bool,
    #[serde(default)]
    pub automatic: bool,
    pub result: Option<Result<String, String>>,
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
#[derive(Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Status {
    #[serde(default)]
    pub started_at: u64,
    #[serde(default)]
    pub bandwidth: Box<crate::bandwidth::Report>,
    #[serde(skip)]
    pub bandwidth_auto: bool,
    #[serde(skip)]
    pub delay_group: Option<String>,
    #[serde(skip)]
    pub delay_node: Option<String>,
    #[serde(default)]
    pub update: Box<crate::updater::State>,
    #[serde(default)]
    pub update_prompt: bool,
    #[serde(default)]
    pub update_confirm: bool,
    #[serde(default)]
    pub network: Mode,
    #[serde(skip)]
    pub tun_authorizing: bool,
    #[serde(skip)]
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
    pub prefs: Preferences,
    pub save_failed: bool,
    pub available: bool,
    pub yaml: String,
    pub phase: Phase,
    pub error: Option<String>,
    pub version: String,
    pub mode: crate::proxy::ProxyMode,
    pub endpoint: String,
    #[serde(default)]
    pub http_port: Option<u16>,
    pub rate: Option<Rate>,
    #[serde(skip)]
    pub samples: std::collections::VecDeque<(u64, u64)>,
    /// Bytes down and up since this core started, summed from its once-a-second rates.
    #[serde(skip)]
    pub totals: (u64, u64),
    #[serde(skip)]
    pub traffic: std::sync::Arc<crate::traffic::Summary>,
    #[serde(skip)]
    pub geo: GeoState,
}
impl Status {
    pub fn testing(&self) -> bool {
        self.bandwidth.running || self.delay_group.is_some() || self.delay_node.is_some()
    }
    pub(super) fn running(files: &Files, c: &Core) -> Self {
        Self {
            started_at: crate::subscriptions::now(),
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
            error: (!files.exe.is_file()).then(|| t().service.core_missing.into()),
            yaml: cards
                .iter()
                .find(|p| p.active)
                .map_or_else(|| name(&files.yaml), |p| p.name.clone()),
            library: Box::new(Library {
                cards,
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
    #[cfg(all(test, unix))]
    #[serde(skip)]
    CrashTestCore,
    Bandwidth(Option<(String, bool)>),
    Update(crate::updater::Action),
    Network(Mode),
    ReadRules,
    #[serde(skip)]
    ReadLink(u64, async_channel::Sender<Option<String>>),
    Connections(u64),
    CloseConnections(Option<String>),
    Subscription(Operation),

    #[serde(skip)]
    Prepared(Result<Catalog, &'static str>),
    Proxy(crate::proxy::Request),
    Run(Action),
    Pick(PathBuf),
    Set(Change),
    Dns(crate::dns::Settings),
    /// Extra hosts that skip the system proxy, already split by [`crate::network::parse_bypass`].
    Bypass(Vec<String>),
    FlushDns,
    Backup {
        path: PathBuf,
        links: bool,
    },
    Restore(PathBuf),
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
#[derive(Clone, Default, PartialEq)]
pub struct GeoState {
    pub meta: crate::geo::Meta,
    pub busy: bool,
    pub result: Option<Result<&'static str, &'static str>>,
}
