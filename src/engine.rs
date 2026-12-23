//! The engine: everything that talks LocalSend, on top of the official core.
//!
//! The GUI never touches the network. It holds an [`Engine`], calls its
//! methods and reads [`Event`]s from the channel it passed to
//! [`Engine::start`]. The engine owns the listener (the core's HTTP server),
//! discovery (multicast and subnet scan) and the sending side.

use crate::config::Config;
use crate::identity::Identity;
use crate::util::{create_unique, format_bytes};
use bytes::Bytes;
use futures_util::StreamExt;
use localsend::discovery::{
    DeviceChannel, DeviceIdentity, DiscoveredDevice, DiscoveryConfig, DiscoveryEvent, DiscoveryHandle,
    HttpChannel, StatefulDevice, DEFAULT_DISCOVERY_TIMEOUT,
};
use localsend::http::client::v2::LsHttpClientV2;
use localsend::http::client::ClientError;
use localsend::http::dto_v2::{PrepareUploadRequestDtoV2, RegisterDtoV2};
use localsend::http::server::common::save::FileUploadTarget;
use localsend::http::server::v2::{PrepareUploadDecisionV2, ServerEventV2, SessionEndReasonV2};
use localsend::http::server::web::WebConfig;
use localsend::http::server::{start_with_port, ServerConfigV2, ServerHandle};
use localsend::http::state::ClientInfo;
use localsend::model::discovery::{DeviceType, ProtocolType, PROTOCOL_VERSION_V2};
use localsend::model::transfer::{FileContent, FileDto, FileMetadata};
use localsend::multicast::{MulticastDevice, DEFAULT_MULTICAST_GROUP, DEFAULT_MULTICAST_GROUP_V6, DEFAULT_PORT};
use localsend::reqwest;
use localsend::util::interface::{local_interface_addresses, InterfaceFilter};
use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;
use uuid::Uuid;
use walkdir::WalkDir;

/// Text up to this size is sent as a message (the preview of one text file);
/// longer text goes as a `.txt` file. The limit of the official apps.
pub const MAX_MESSAGE_BYTES: usize = 16 * 1024;

// ---------------------------------------------------------------------------
// The vocabulary shared with the GUI
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceKind {
    Mobile,
    Desktop,
    Web,
    Headless,
    Server,
}

impl From<Option<&DeviceType>> for DeviceKind {
    fn from(value: Option<&DeviceType>) -> Self {
        match value {
            Some(DeviceType::Mobile) => DeviceKind::Mobile,
            Some(DeviceType::Web) => DeviceKind::Web,
            Some(DeviceType::Headless) => DeviceKind::Headless,
            Some(DeviceType::Server) => DeviceKind::Server,
            _ => DeviceKind::Desktop,
        }
    }
}

/// A device on the network that confirmed it speaks LocalSend.
#[derive(Debug, Clone, PartialEq)]
pub struct Device {
    pub fingerprint: String,
    pub alias: String,
    pub model: Option<String>,
    pub kind: DeviceKind,
    pub host: String,
    pub port: u16,
    pub secure: bool,
}

impl Device {
    fn from_discovered(d: &DiscoveredDevice) -> Option<Self> {
        let http = d.http()?;
        Some(Self {
            fingerprint: d.fingerprint.clone(),
            alias: d.alias.clone(),
            model: d.device_model.clone(),
            kind: DeviceKind::from(d.device_type.as_ref()),
            host: http.host.clone(),
            port: http.port,
            secure: http.protocol == ProtocolType::Https,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Send,
    Receive,
}

pub type TransferId = u64;

#[derive(Debug, Clone)]
pub struct TransferInfo {
    pub id: TransferId,
    pub direction: Direction,
    /// The other device.
    pub peer: String,
    /// What is transferred: a file name, "3 files" or "Text".
    pub title: String,
    pub files: usize,
    pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransferState {
    /// Sender: waiting for the other side to accept.
    Waiting,
    Active,
    Done,
    Failed(String),
    Cancelled,
    Declined,
    /// The receiver wants a PIN; answer with [`Engine::retry_with_pin`].
    PinRequired { wrong: bool },
}

impl TransferState {
    pub fn is_final(&self) -> bool {
        matches!(
            self,
            TransferState::Done | TransferState::Failed(_) | TransferState::Cancelled | TransferState::Declined
        )
    }
}

#[derive(Debug, Clone)]
pub struct IncomingRequest {
    /// The session id; pass it to [`Engine::answer`].
    pub id: String,
    pub alias: String,
    pub fingerprint: String,
    /// Whether the sender's identity is proven by its TLS certificate, which
    /// is what allows trusting it.
    pub verified: bool,
    pub files: Vec<(String, u64)>,
    pub bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    Accept,
    Decline,
    /// Accept, and accept this device without asking from now on.
    AcceptAndTrust,
}

#[derive(Debug, Clone)]
pub enum Event {
    Device(Device),
    Request(IncomingRequest),
    /// The sender withdrew a request that was waiting for an answer.
    RequestWithdrawn(String),
    Message { alias: String, text: String },
    TransferNew(TransferInfo),
    TransferState { id: TransferId, state: TransferState, detail: String },
    Progress { id: TransferId, done: u64 },
    /// A device was marked as trusted by an answer; the GUI persists it.
    Trusted { fingerprint: String, alias: String },
    Notice(String),
}

pub enum Payload {
    Paths(Vec<PathBuf>),
    Text(String),
}

#[derive(Debug, Clone)]
pub struct Options {
    /// The multicast port. Only tests change it, to stay off the real LAN.
    pub multicast_port: u16,
    /// Announce this device on the multicast group.
    pub announce: bool,
    /// Scan the local /24 subnets for devices (HTTP register requests).
    pub scan_subnets: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self { multicast_port: DEFAULT_PORT, announce: true, scan_subnets: true }
    }
}

// ---------------------------------------------------------------------------
// Internals
// ---------------------------------------------------------------------------

#[derive(Clone)]
enum FileSource {
    Path(PathBuf),
    Bytes(Bytes),
}

#[derive(Clone)]
struct SendCancel {
    token: CancellationToken,
    by_peer: Arc<AtomicBool>,
}

/// Bytes moved so far by one transfer, read by the progress ticker.
#[derive(Default)]
struct Progress {
    /// Sender: cumulative bytes over all files.
    cumulative: AtomicU64,
    /// Receiver: bytes of finished files.
    finalized: AtomicU64,
    /// Receiver: bytes of files being written.
    in_flight: Mutex<HashMap<String, Arc<AtomicU64>>>,
    last_reported: AtomicU64,
}

impl Progress {
    fn done(&self) -> u64 {
        self.cumulative.load(Ordering::Relaxed)
            + self.finalized.load(Ordering::Relaxed)
            + self
                .in_flight
                .lock()
                .unwrap()
                .values()
                .map(|p| p.load(Ordering::Relaxed))
                .sum::<u64>()
    }

    /// The new value when it changed since the last call.
    fn changed(&self) -> Option<u64> {
        let now = self.done();
        (self.last_reported.swap(now, Ordering::Relaxed) != now).then_some(now)
    }
}

struct SendJob {
    id: TransferId,
    fingerprint: String,
    files: HashMap<String, FileDto>,
    sources: HashMap<String, FileSource>,
    total: u64,
    progress: Arc<Progress>,
    cancel: Mutex<SendCancel>,
    session_id: Mutex<Option<String>>,
    host: Mutex<String>,
}

struct SenderTarget {
    host: String,
    port: u16,
    protocol: ProtocolType,
    fingerprint: String,
}

struct ReceiveSession {
    id: TransferId,
    session_id: String,
    alias: String,
    sender: SenderTarget,
    files: HashMap<String, FileDto>,
    progress: Arc<Progress>,
    counters: Mutex<Counters>,
    started: Instant,
}

#[derive(Default)]
struct Counters {
    finished: usize,
    failed: usize,
    in_flight: usize,
    ended: Option<SessionEndReasonV2>,
    cancelled_locally: bool,
    reported: bool,
}

struct PendingRequest {
    id: TransferId,
    request: IncomingRequest,
    sender: SenderTarget,
    files: HashMap<String, FileDto>,
    decision_tx: oneshot::Sender<PrepareUploadDecisionV2>,
}

/// Ids are unique in the whole process, not per engine: saving the settings
/// replaces the engine, and the window goes on showing the old transfers.
fn next_id() -> TransferId {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

struct Shared {
    identity: Identity,
    cfg: RwLock<Config>,
    options: Options,
    events: mpsc::UnboundedSender<Event>,
    server: Arc<ServerHandle>,
    discovery: Arc<DiscoveryHandle>,
    pending: Mutex<HashMap<String, PendingRequest>>,
    receives: Mutex<HashMap<String, Arc<ReceiveSession>>>,
    sends: Mutex<HashMap<TransferId, Arc<SendJob>>>,
    /// Sends whose files are still being listed. Cancelling takes the id out.
    preparing: Mutex<HashSet<TransferId>>,
    tasks: TaskTracker,
    handle: tokio::runtime::Handle,
    shutdown: CancellationToken,
}

impl Shared {
    /// Runs on the engine's runtime, whatever thread the caller is on.
    fn spawn<F: std::future::Future<Output = ()> + Send + 'static>(&self, f: F) {
        self.tasks.spawn_on(f, &self.handle);
    }

    fn emit(&self, event: Event) {
        let _ = self.events.send(event);
    }

    fn set_state(&self, id: TransferId, state: TransferState, detail: impl Into<String>) {
        self.emit(Event::TransferState { id, state, detail: detail.into() });
    }

    fn protocol(&self) -> ProtocolType {
        if self.cfg.read().unwrap().https {
            ProtocolType::Https
        } else {
            ProtocolType::Http
        }
    }

    fn register_dto(&self) -> RegisterDtoV2 {
        let cfg = self.cfg.read().unwrap();
        RegisterDtoV2 {
            alias: cfg.alias.clone(),
            version: PROTOCOL_VERSION_V2.to_string(),
            device_model: Some(device_model()),
            device_type: Some(DeviceType::Desktop),
            fingerprint: self.identity.fingerprint.clone(),
            port: cfg.port,
            protocol: if cfg.https { ProtocolType::Https } else { ProtocolType::Http },
            download: false,
        }
    }

    /// Feeds a device that contacted our server into the discovery store.
    fn device_confirmed(self: &Arc<Self>, host: String, info: RegisterDtoV2) {
        if info.fingerprint == self.identity.fingerprint {
            return;
        }
        let device = DiscoveredDevice {
            alias: info.alias,
            version: info.version,
            device_model: info.device_model,
            device_type: info.device_type,
            fingerprint: info.fingerprint,
            channel: DeviceChannel::Http(HttpChannel { host, port: info.port, protocol: info.protocol }),
            download: info.download,
        };
        let discovery = self.discovery.clone();
        self.spawn(async move {
            discovery.observe_inbound(device).await;
        });
    }
}

fn device_model() -> String {
    match std::env::consts::OS {
        "macos" => "macOS",
        "linux" => "Linux",
        "openbsd" => "OpenBSD",
        "freebsd" => "FreeBSD",
        "netbsd" => "NetBSD",
        "windows" => "Windows",
        other => other,
    }
    .to_string()
}

// ---------------------------------------------------------------------------
// The engine
// ---------------------------------------------------------------------------

/// Stop signals of the server and of discovery.
type StopSenders = (oneshot::Sender<()>, oneshot::Sender<()>);

/// File descriptions, their sources, and the total size.
type Prepared = (HashMap<String, FileDto>, HashMap<String, FileSource>, u64);

#[derive(Clone)]
pub struct Engine {
    shared: Arc<Shared>,
    stop: Arc<Mutex<Option<StopSenders>>>,
}

impl std::fmt::Debug for Engine {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Engine")
    }
}

impl Engine {
    /// Starts the listener and discovery. Fails when the port is taken.
    /// Call from inside the tokio runtime.
    pub async fn start(
        cfg: Config,
        identity: Identity,
        options: Options,
        events: mpsc::UnboundedSender<Event>,
    ) -> anyhow::Result<Engine> {
        let (server_tx, server_rx) = mpsc::channel::<ServerEventV2>(32);
        let (server_stop_tx, server_stop_rx) = oneshot::channel::<()>();
        let (discovery_tx, discovery_rx) = mpsc::channel::<DiscoveryEvent>(64);
        let (discovery_stop_tx, discovery_stop_rx) = oneshot::channel::<()>();

        let protocol = if cfg.https { ProtocolType::Https } else { ProtocolType::Http };
        let client_info = ClientInfo {
            alias: cfg.alias.clone(),
            version: PROTOCOL_VERSION_V2.to_string(),
            device_model: Some(device_model()),
            device_type: Some(DeviceType::Desktop),
            token: identity.fingerprint.clone(),
        };
        let tls = cfg.https.then(|| localsend::http::server::TlsConfig {
            cert: identity.cert_pem.clone(),
            private_key: identity.key_pem.clone(),
        });
        let server = start_with_port(
            cfg.port,
            tls,
            client_info,
            None,
            Some(ServerConfigV2 { pin: cfg.pin(), verify_checksums: true, event_tx: server_tx }),
            WebConfig::default(),
            server_stop_rx,
        )
        .await
        .map_err(|e| anyhow::anyhow!("cannot listen on port {}: {e:#}", cfg.port))?;
        let port = server.port();

        let discovery = Arc::new(
            localsend::discovery::start(
                DiscoveryConfig {
                    group: DEFAULT_MULTICAST_GROUP,
                    group_v6: Some(DEFAULT_MULTICAST_GROUP_V6),
                    port: options.multicast_port,
                    interface_filter: InterfaceFilter::default(),
                    device: MulticastDevice {
                        alias: cfg.alias.clone(),
                        version: PROTOCOL_VERSION_V2.to_string(),
                        device_model: Some(device_model()),
                        device_type: Some(DeviceType::Desktop),
                        fingerprint: identity.fingerprint.clone(),
                        port,
                        protocol,
                        download: false,
                    },
                    identity: DeviceIdentity {
                        cert_pem: identity.cert_pem.clone(),
                        private_key_pem: identity.key_pem.clone(),
                    },
                    timeout: DEFAULT_DISCOVERY_TIMEOUT,
                    event_tx: Some(discovery_tx),
                },
                discovery_stop_rx,
            )
            .await,
        );

        let mut cfg = cfg;
        cfg.port = port;
        let shared = Arc::new(Shared {
            identity,
            cfg: RwLock::new(cfg),
            options,
            events,
            server: Arc::new(server),
            discovery,
            pending: Mutex::new(HashMap::new()),
            receives: Mutex::new(HashMap::new()),
            sends: Mutex::new(HashMap::new()),
            preparing: Mutex::new(HashSet::new()),
            tasks: TaskTracker::new(),
            handle: tokio::runtime::Handle::current(),
            shutdown: CancellationToken::new(),
        });
        if let Some(err) = shared.discovery.multicast_error() {
            shared.emit(Event::Notice(format!(
                "Multicast is unavailable ({err:#}); devices are found by scanning the network instead."
            )));
        }

        shared.spawn(server_loop(shared.clone(), server_rx));
        shared.spawn(discovery_loop(shared.clone(), discovery_rx));
        shared.spawn(ticker(shared.clone()));
        let engine = Engine { shared, stop: Arc::new(Mutex::new(Some((server_stop_tx, discovery_stop_tx)))) };
        engine.rescan();
        Ok(engine)
    }

    /// The port actually bound.
    pub fn port(&self) -> u16 {
        self.shared.server.port()
    }

    pub fn fingerprint(&self) -> &str {
        &self.shared.identity.fingerprint
    }

    /// Addresses this device can be reached at, for display.
    pub fn local_addresses(&self) -> Vec<String> {
        let mut ips: Vec<std::net::IpAddr> =
            self.shared.server.local_addresses().into_iter().filter(|a| a.is_ipv4()).map(|a| a.ip()).collect();
        ips.sort_by_key(|ip| address_rank(*ip));
        ips.into_iter().map(|ip| ip.to_string()).collect()
    }

    /// Applies the settings that need no restart: download folder, trusted devices.
    pub fn update_runtime_config(&self, cfg: &Config) {
        let mut mine = self.shared.cfg.write().unwrap();
        mine.download_dir = cfg.download_dir.clone();
        mine.auto_accept_trusted = cfg.auto_accept_trusted;
        mine.trusted = cfg.trusted.clone();
    }

    /// Announce ourselves, probe the manual addresses and scan the local
    /// subnets. Devices appear as [`Event::Device`].
    pub fn rescan(&self) {
        let sh = self.shared.clone();
        let hosts = sh.cfg.read().unwrap().manual_hosts.clone();
        self.shared.spawn(async move {
            let interface_ips = local_interface_addresses(&InterfaceFilter::default()).unwrap_or_default();
            let announce = async {
                if sh.options.announce {
                    sh.discovery.announce().await;
                }
            };
            let manual = async {
                for host in hosts {
                    let _ = probe_host(&sh, &host).await;
                }
            };
            let scan = async {
                if !sh.options.scan_subnets {
                    return;
                }
                // Multicast is blocked on many networks (guest wifi, some
                // routers): scanning the /24 subnets always runs.
                for ip in interface_ips {
                    let _ = sh.discovery.scan_subnet(ip, DEFAULT_PORT, ProtocolType::Https).await;
                }
            };
            tokio::join!(announce, manual, scan);
        });
    }

    /// Looks for a device at an address typed by hand (`host` or `host:port`).
    pub async fn add_host(&self, host: &str) -> Result<Device, String> {
        probe_host(&self.shared, host).await
    }

    /// Answers a request shown to the user.
    pub fn answer(&self, session_id: &str, answer: Answer) {
        let pending = self.shared.pending.lock().unwrap().remove(session_id);
        let Some(pending) = pending else { return };
        match answer {
            Answer::Decline => {
                let _ = pending.decision_tx.send(PrepareUploadDecisionV2::Decline);
                self.shared.set_state(pending.id, TransferState::Declined, "");
            }
            Answer::Accept | Answer::AcceptAndTrust => {
                if answer == Answer::AcceptAndTrust && pending.request.verified {
                    self.shared
                        .cfg
                        .write()
                        .unwrap()
                        .trust(&pending.request.fingerprint, &pending.request.alias);
                    self.shared.emit(Event::Trusted {
                        fingerprint: pending.request.fingerprint.clone(),
                        alias: pending.request.alias.clone(),
                    });
                }
                accept(&self.shared, pending);
            }
        }
    }

    /// Starts sending. The transfer shows up as [`Event::TransferNew`].
    pub fn send(&self, fingerprint: &str, payload: Payload, pin: Option<String>) -> Result<TransferId, String> {
        let sh = self.shared.clone();
        let device = sh
            .discovery
            .device_by_fingerprint(fingerprint)
            .ok_or("This device is no longer on the network.")?;
        let host = device
            .get_best_channel()
            .and_then(|c| c.http())
            .map(|h| h.host.clone())
            .ok_or("This device has no usable address.")?;
        let id = next_id();
        let peer = device.device.alias.clone();
        let fingerprint = fingerprint.to_string();
        let spawner = sh.clone();

        // Listing a big folder takes a moment: announce the transfer first.
        let (title, count) = match &payload {
            Payload::Text(_) => ("Text".to_string(), 1),
            Payload::Paths(paths) => (describe_paths(paths), paths.len()),
        };
        sh.preparing.lock().unwrap().insert(id);
        sh.emit(Event::TransferNew(TransferInfo {
            id,
            direction: Direction::Send,
            peer: peer.clone(),
            title,
            files: count,
            bytes: 0,
        }));
        sh.set_state(id, TransferState::Waiting, "Preparing");

        spawner.spawn(async move {
            let prepared = tokio::task::spawn_blocking(move || prepare_payload(payload)).await;
            let prepared = prepared.unwrap_or_else(|e| Err(e.to_string()));
            let (files, sources, total) = match prepared {
                Ok(prepared) => prepared,
                Err(reason) => {
                    if sh.preparing.lock().unwrap().remove(&id) {
                        sh.set_state(id, TransferState::Failed(reason), "");
                    }
                    return;
                }
            };
            let job = Arc::new(SendJob {
                id,
                fingerprint,
                files: files.clone(),
                sources,
                total,
                progress: Arc::new(Progress::default()),
                cancel: Mutex::new(SendCancel { token: CancellationToken::new(), by_peer: Arc::new(AtomicBool::new(false)) }),
                session_id: Mutex::new(None),
                host: Mutex::new(host),
            });
            {
                // Both under one lock, so that `cancel` finds the transfer in
                // one place or the other.
                let mut sends = sh.sends.lock().unwrap();
                if !sh.preparing.lock().unwrap().remove(&id) {
                    return; // cancelled meanwhile
                }
                sends.insert(id, job.clone());
            }
            sh.emit(Event::TransferNew(TransferInfo {
                id,
                direction: Direction::Send,
                peer,
                title: describe_files(&files),
                files: files.len(),
                bytes: total,
            }));
            run_send(sh, job, pin).await;
        });
        Ok(id)
    }

    /// Sends again after the receiver asked for a PIN.
    pub fn retry_with_pin(&self, id: TransferId, pin: String) {
        let job = self.shared.sends.lock().unwrap().get(&id).cloned();
        let Some(job) = job else { return };
        *job.cancel.lock().unwrap() = SendCancel { token: CancellationToken::new(), by_peer: Arc::new(AtomicBool::new(false)) };
        job.progress.cumulative.store(0, Ordering::Relaxed);
        let sh = self.shared.clone();
        self.shared.spawn(async move { run_send(sh, job, Some(pin)).await });
    }

    /// Cancels a transfer in either direction.
    pub fn cancel(&self, id: TransferId) {
        if self.shared.preparing.lock().unwrap().remove(&id) {
            self.shared.set_state(id, TransferState::Cancelled, "");
            return;
        }
        let job = self.shared.sends.lock().unwrap().get(&id).cloned();
        if let Some(job) = job {
            job.cancel.lock().unwrap().token.cancel();
            // A transfer that waits for a PIN has no running task to notice.
            self.shared.sends.lock().unwrap().remove(&id);
            self.shared.set_state(id, TransferState::Cancelled, "");
            return;
        }
        let session = self.shared.receives.lock().unwrap().values().find(|s| s.id == id).cloned();
        if let Some(session) = session {
            session.counters.lock().unwrap().cancelled_locally = true;
            let sh = self.shared.clone();
            self.shared.spawn(async move {
                sh.server.cancel_v2_session(&session.session_id).await;
                notify_sender_of_cancel(&sh, &session).await;
                finish_receive(&sh, &session, true);
            });
        }
    }

    /// Ends every receive and every request that waits for an answer.
    async fn end_receives(&self) {
        let pending: Vec<PendingRequest> = self.shared.pending.lock().unwrap().drain().map(|(_, p)| p).collect();
        for p in pending {
            let _ = p.decision_tx.send(PrepareUploadDecisionV2::Decline);
            self.shared.set_state(p.id, TransferState::Cancelled, "");
            self.shared.emit(Event::RequestWithdrawn(p.request.id));
        }
        let receives: Vec<Arc<ReceiveSession>> = self.shared.receives.lock().unwrap().values().cloned().collect();
        for session in receives {
            session.counters.lock().unwrap().cancelled_locally = true;
            self.shared.server.cancel_v2_session(&session.session_id).await;
            finish_receive(&self.shared, &session, true);
            let sh = self.shared.clone();
            self.shared.spawn(async move { notify_sender_of_cancel(&sh, &session).await });
        }
    }

    /// Stops the listener and discovery and waits until the port is free.
    /// What was being received ends as cancelled; a running send goes on and
    /// can still be cancelled through this engine.
    pub async fn stop(&self) {
        self.end_receives().await;
        let stop = self.stop.lock().unwrap().take();
        if let Some((server_stop, discovery_stop)) = stop {
            let _ = server_stop.send(());
            let _ = discovery_stop.send(());
        }
        self.shared.shutdown.cancel();
        let _ = tokio::time::timeout(Duration::from_secs(2), self.shared.server.wait_stopped()).await;
        let _ = tokio::time::timeout(Duration::from_secs(2), self.shared.discovery.wait_stopped()).await;
        // Whatever came in while stopping.
        self.end_receives().await;
        self.shared.tasks.close();
    }
}

// ---------------------------------------------------------------------------
// Discovery
// ---------------------------------------------------------------------------

/// Probes `host` or `host:port` over HTTPS, then plain HTTP.
async fn probe_host(sh: &Arc<Shared>, host: &str) -> Result<Device, String> {
    let host = host.trim();
    let (host, port) = split_host_port(host);
    if host.is_empty() {
        return Err("Enter an IP address.".into());
    }
    let mut last = String::new();
    for protocol in [ProtocolType::Https, ProtocolType::Http] {
        match sh.discovery.discover(&host, port, protocol).await {
            Ok(Some(device)) => {
                return Device::from_discovered(&device.device).ok_or_else(|| "No usable address.".to_string());
            }
            Ok(None) => return Err("That is this device.".into()),
            Err(e) => last = e.to_string(),
        }
    }
    Err(format!("No LocalSend device answered at {host}:{port} ({last})"))
}

pub fn split_host_port(input: &str) -> (String, u16) {
    let input = input.trim();
    // [v6]:port
    if let Some(rest) = input.strip_prefix('[') {
        if let Some((host, tail)) = rest.split_once(']') {
            let port = tail.strip_prefix(':').and_then(|p| p.parse().ok()).unwrap_or(DEFAULT_PORT);
            return (host.to_string(), port);
        }
    }
    // A bare IPv6 address has several colons: no port.
    if input.matches(':').count() == 1 {
        if let Some((host, port)) = input.split_once(':') {
            if let Ok(port) = port.parse() {
                return (host.to_string(), port);
            }
        }
    }
    (input.to_string(), DEFAULT_PORT)
}

async fn discovery_loop(sh: Arc<Shared>, mut rx: mpsc::Receiver<DiscoveryEvent>) {
    let mut warned_multicast = false;
    loop {
        let event = tokio::select! {
            _ = sh.shutdown.cancelled() => return,
            event = rx.recv() => match event { Some(e) => e, None => return },
        };
        match event {
            DiscoveryEvent::Discovered { device } | DiscoveryEvent::Updated { device } => {
                if device.fingerprint == sh.identity.fingerprint {
                    continue;
                }
                // The event carries one channel; the store knows the best one.
                let best = sh.discovery.device_by_fingerprint(&device.fingerprint);
                let source = best.as_ref().map(|d| &d.device).unwrap_or(&device);
                let mut view = Device::from_discovered(source);
                // Show the IPv4 address when there is one (a link-local IPv6
                // address with a scope id is correct but unreadable). Sending
                // still dials the store's best channel.
                if let (Some(best), Some(v)) = (&best, &mut view) {
                    let shown = best
                        .channels
                        .keys()
                        .filter_map(|c| c.http())
                        .filter(|h| h.host.parse::<std::net::Ipv4Addr>().is_ok())
                        .min_by_key(|h| h.host.clone())
                        .or_else(|| best.get_best_channel().and_then(|c| c.http()));
                    if let Some(http) = shown {
                        v.host = http.host.clone();
                        v.port = http.port;
                        v.secure = http.protocol == ProtocolType::Https;
                    }
                }
                if let Some(view) = view {
                    sh.emit(Event::Device(view));
                }
            }
            DiscoveryEvent::Unreachable { .. } => {}
            DiscoveryEvent::MulticastFailed => {
                if !warned_multicast {
                    warned_multicast = true;
                    sh.emit(Event::Notice("Multicast stopped working; scan again to find devices.".into()));
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Receiving
// ---------------------------------------------------------------------------

/// The text of a "message request": one small text file whose content is the
/// preview, so there is nothing left to download.
fn message_of(files: &HashMap<String, FileDto>) -> Option<&str> {
    if files.len() != 1 {
        return None;
    }
    let file = files.values().next()?;
    if file.file_type != "text" && !file.file_type.starts_with("text/") {
        return None;
    }
    if file.size > MAX_MESSAGE_BYTES as u64 {
        return None;
    }
    file.preview.as_deref().filter(|p| p.len() <= MAX_MESSAGE_BYTES)
}

async fn server_loop(sh: Arc<Shared>, mut rx: mpsc::Receiver<ServerEventV2>) {
    loop {
        let event = tokio::select! {
            _ = sh.shutdown.cancelled() => return,
            event = rx.recv() => match event { Some(e) => e, None => return },
        };
        handle_server_event(&sh, event);
    }
}

fn handle_server_event(sh: &Arc<Shared>, event: ServerEventV2) {
    match event {
        ServerEventV2::Register { ip, info } => sh.device_confirmed(ip.to_string(), info),
        ServerEventV2::PrepareUpload { session_id, ip, info, sender_fingerprint, files, decision_tx } => {
            if decision_tx.is_closed() {
                return;
            }
            // Over TLS the fingerprint is proven by the client certificate;
            // over plain HTTP it is only a claim and must not be trusted.
            let verified = sh.protocol() == ProtocolType::Https && sender_fingerprint.is_some();
            if verified {
                sh.device_confirmed(ip.to_string(), info.clone());
            }
            let alias = single_line(&info.alias);

            if let Some(text) = message_of(&files) {
                let _ = decision_tx.send(PrepareUploadDecisionV2::Accept(HashSet::new()));
                sh.emit(Event::Message { alias, text: text.to_string() });
                return;
            }

            let fingerprint = sender_fingerprint.unwrap_or_else(|| info.fingerprint.clone());
            let sender = SenderTarget { host: ip.to_string(), port: info.port, protocol: info.protocol, fingerprint: fingerprint.clone() };
            let id = next_id();
            let mut listed: Vec<(String, u64)> = files.values().map(|f| (single_line(&f.file_name), f.size)).collect();
            listed.sort_by(|a, b| a.0.cmp(&b.0));
            let bytes = files.values().map(|f| f.size).sum();
            let request = IncomingRequest { id: session_id.clone(), alias, fingerprint: fingerprint.clone(), verified, files: listed, bytes };
            let pending = PendingRequest { id, request: request.clone(), sender, files, decision_tx };
            sh.emit(Event::TransferNew(TransferInfo {
                id,
                direction: Direction::Receive,
                peer: request.alias.clone(),
                title: describe_listed(&request.files),
                files: request.files.len(),
                bytes,
            }));

            let auto = {
                let cfg = sh.cfg.read().unwrap();
                verified && cfg.auto_accept_trusted && cfg.is_trusted(&fingerprint)
            };
            if auto {
                accept(sh, pending);
            } else {
                sh.set_state(id, TransferState::Waiting, "Waiting for you");
                sh.pending.lock().unwrap().insert(session_id, pending);
                sh.emit(Event::Request(request));
            }
        }
        ServerEventV2::FileUpload { session_id, file_id, file, target_tx } => {
            let session = sh.receives.lock().unwrap().get(&session_id).cloned();
            let Some(session) = session else { return };
            let dir = sh.cfg.read().unwrap().download_dir.clone();
            let path = match create_unique(&dir, &file.file_name) {
                Ok(p) => p,
                Err(e) => {
                    let mut c = session.counters.lock().unwrap();
                    c.failed += 1;
                    drop(c);
                    sh.emit(Event::Notice(format!("Cannot save into {}: {e}", dir.display())));
                    return; // dropping target_tx fails the request
                }
            };
            let progress = Arc::new(AtomicU64::new(0));
            session.progress.in_flight.lock().unwrap().insert(file_id.clone(), progress.clone());
            session.counters.lock().unwrap().in_flight += 1;
            let sh2 = sh.clone();
            sh.spawn(async move {
                let result = receive_into(path, progress, target_tx).await;
                {
                    let mut c = session.counters.lock().unwrap();
                    c.in_flight -= 1;
                    match &result {
                        Ok(()) => c.finished += 1,
                        Err(_) => c.failed += 1,
                    }
                }
                let size = session.files.get(&file_id).map(|f| f.size).unwrap_or(0);
                session.progress.in_flight.lock().unwrap().remove(&file_id);
                if result.is_ok() {
                    session.progress.finalized.fetch_add(size, Ordering::Relaxed);
                }
                if let Err(e) = result {
                    sh2.emit(Event::Notice(format!("{}: could not receive a file: {e}", session.alias)));
                }
                maybe_finish_receive(&sh2, &session);
            });
        }
        ServerEventV2::SessionEnd { session_id, reason } => {
            let session = sh.receives.lock().unwrap().get(&session_id).cloned();
            if let Some(session) = session {
                session.counters.lock().unwrap().ended = Some(reason);
                maybe_finish_receive(sh, &session);
            }
        }
        ServerEventV2::PrepareUploadAborted { session_id } => {
            if let Some(p) = sh.pending.lock().unwrap().remove(&session_id) {
                sh.set_state(p.id, TransferState::Cancelled, "The sender gave up");
                sh.emit(Event::RequestWithdrawn(session_id));
            }
        }
        ServerEventV2::CancelReceived { ip, session_id } => {
            let jobs: Vec<Arc<SendJob>> = sh.sends.lock().unwrap().values().cloned().collect();
            for job in jobs {
                let same_session = job.session_id.lock().unwrap().as_deref() == Some(session_id.as_str());
                let same_host = *job.host.lock().unwrap() == ip.to_string();
                if same_session && same_host {
                    let cancel = job.cancel.lock().unwrap();
                    cancel.by_peer.store(true, Ordering::Relaxed);
                    cancel.token.cancel();
                }
            }
        }
        ServerEventV2::ListenerFailed { error } => {
            sh.emit(Event::Notice(format!("The listener stopped: {error}. Restart the app to receive again.")));
        }
    }
}

fn accept(sh: &Arc<Shared>, pending: PendingRequest) {
    let ids: HashSet<String> = pending.files.keys().cloned().collect();
    let session = Arc::new(ReceiveSession {
        id: pending.id,
        session_id: pending.request.id.clone(),
        alias: pending.request.alias.clone(),
        sender: pending.sender,
        files: pending.files,
        progress: Arc::new(Progress::default()),
        counters: Mutex::new(Counters::default()),
        started: Instant::now(),
    });
    // The session must be known before the sender is told to go ahead: its
    // first upload can arrive at once, and an upload for an unknown session
    // is refused with a 500.
    sh.receives.lock().unwrap().insert(session.session_id.clone(), session.clone());
    if pending.decision_tx.send(PrepareUploadDecisionV2::Accept(ids)).is_err() {
        sh.receives.lock().unwrap().remove(&session.session_id);
        sh.set_state(session.id, TransferState::Cancelled, "The request had already ended");
        return;
    }
    sh.set_state(session.id, TransferState::Active, "");
}

fn maybe_finish_receive(sh: &Arc<Shared>, session: &Arc<ReceiveSession>) {
    {
        let c = session.counters.lock().unwrap();
        if c.ended.is_none() || c.in_flight > 0 {
            return;
        }
    }
    finish_receive(sh, session, false);
}

fn finish_receive(sh: &Arc<Shared>, session: &Arc<ReceiveSession>, cancelled_here: bool) {
    let (finished, failed, ended, reported) = {
        let mut c = session.counters.lock().unwrap();
        let r = (c.finished, c.failed, c.ended, c.reported);
        c.reported = true;
        r
    };
    if reported {
        return;
    }
    sh.receives.lock().unwrap().remove(&session.session_id);
    let dir = sh.cfg.read().unwrap().download_dir.clone();
    let state = if cancelled_here || matches!(ended, Some(SessionEndReasonV2::Cancelled)) {
        TransferState::Cancelled
    } else if failed > 0 && finished == 0 {
        TransferState::Failed("Nothing could be saved".into())
    } else {
        TransferState::Done
    };
    let detail = match &state {
        TransferState::Done => format!(
            "Saved {finished} file{} to {} in {:.1}s{}",
            if finished == 1 { "" } else { "s" },
            dir.display(),
            session.started.elapsed().as_secs_f32(),
            if failed > 0 { format!(", {failed} failed") } else { String::new() }
        ),
        _ => format!("{finished} of {} files received", session.files.len()),
    };
    sh.emit(Event::Progress { id: session.id, done: session.progress.done() });
    sh.set_state(session.id, state, detail);
}

async fn notify_sender_of_cancel(sh: &Arc<Shared>, session: &ReceiveSession) {
    let sender = &session.sender;
    let expected = (sender.protocol == ProtocolType::Https).then(|| sender.fingerprint.clone());
    let Ok(client) = LsHttpClientV2::try_new(
        &sh.identity.key_pem,
        &sh.identity.cert_pem,
        expected,
        Some(Duration::from_secs(5)),
    ) else {
        return;
    };
    let _ = client.cancel(sender.protocol, &sender.host, sender.port, &session.session_id).await;
}

/// Lets the server write an upload into the file created for it at `path`.
/// The file is removed again unless it arrived in full.
async fn receive_into(
    path: PathBuf,
    progress: Arc<AtomicU64>,
    target_tx: oneshot::Sender<FileUploadTarget>,
) -> Result<(), String> {
    let (progress_tx, mut progress_rx) = mpsc::channel::<u64>(16);
    let (result_tx, result_rx) = oneshot::channel::<Result<(), String>>();
    let _ = target_tx.send(FileUploadTarget::Path { path: path.clone(), result_tx, progress_tx: Some(progress_tx) });
    let (result, ()) = tokio::join!(result_rx, async {
        while let Some(written) = progress_rx.recv().await {
            progress.store(written, Ordering::Relaxed);
        }
    });
    let result = result.unwrap_or_else(|_| Err("upload aborted".to_string()));
    if result.is_err() {
        let _ = tokio::fs::remove_file(&path).await;
    }
    result
}

// ---------------------------------------------------------------------------
// Sending
// ---------------------------------------------------------------------------

fn prepare_payload(payload: Payload) -> Result<Prepared, String> {
    match payload {
        Payload::Text(text) => {
            if text.is_empty() {
                return Err("There is no text to send.".into());
            }
            let id = Uuid::new_v4().to_string();
            let size = text.len() as u64;
            let preview = (text.len() <= MAX_MESSAGE_BYTES).then(|| text.clone());
            let file = FileDto {
                id: id.clone(),
                file_name: format!("{id}.txt"),
                size,
                file_type: "text/plain".to_string(),
                sha256: None,
                preview,
                metadata: None,
            };
            Ok((
                HashMap::from([(id.clone(), file)]),
                HashMap::from([(id, FileSource::Bytes(Bytes::from(text.into_bytes())))]),
                size,
            ))
        }
        Payload::Paths(paths) => {
            let mut files = HashMap::new();
            let mut sources = HashMap::new();
            let mut total = 0u64;
            for (path, name) in paths.iter().flat_map(|p| collect_path(p)) {
                let Ok(meta) = std::fs::metadata(&path) else { continue };
                if !meta.is_file() {
                    continue;
                }
                let id = Uuid::new_v4().to_string();
                total += meta.len();
                files.insert(
                    id.clone(),
                    FileDto {
                        id: id.clone(),
                        file_name: name,
                        size: meta.len(),
                        file_type: mime_guess::from_path(&path).first_or_octet_stream().to_string(),
                        sha256: None,
                        preview: None,
                        metadata: FileMetadata::from_fs_metadata(&meta),
                    },
                );
                sources.insert(id, FileSource::Path(path));
            }
            if files.is_empty() {
                return Err("None of the chosen files can be read.".into());
            }
            Ok((files, sources, total))
        }
    }
}

/// Expands a file or folder into (path, protocol file name). A folder keeps
/// its own name as the first component so the receiver recreates it.
pub fn collect_path(path: &Path) -> Vec<(PathBuf, String)> {
    let Ok(meta) = path.metadata() else { return Vec::new() };
    if meta.is_file() {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "unnamed".into());
        return vec![(path.to_path_buf(), name)];
    }
    if !meta.is_dir() {
        return Vec::new();
    }
    let root = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .or_else(|| path.canonicalize().ok()?.file_name().map(|n| n.to_string_lossy().into_owned()));
    let Some(root) = root else { return Vec::new() };
    WalkDir::new(path)
        .min_depth(1)
        .sort_by_file_name()
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_file())
        .filter_map(|e| {
            let relative = e.path().strip_prefix(path).ok()?;
            let name = std::iter::once(root.clone())
                .chain(relative.components().filter_map(|c| match c {
                    Component::Normal(n) => Some(n.to_string_lossy().into_owned()),
                    _ => None,
                }))
                .collect::<Vec<_>>()
                .join("/");
            Some((e.path().to_path_buf(), name))
        })
        .collect()
}

fn describe_paths(paths: &[PathBuf]) -> String {
    match paths {
        [one] => one.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "1 item".into()),
        many => format!("{} items", many.len()),
    }
}

fn describe_files(files: &HashMap<String, FileDto>) -> String {
    if files.len() == 1 {
        let f = files.values().next().unwrap();
        if f.preview.is_some() {
            return "Text".into();
        }
        return f.file_name.rsplit('/').next().unwrap_or(&f.file_name).to_string();
    }
    format!("{} files", files.len())
}

fn describe_listed(files: &[(String, u64)]) -> String {
    match files {
        [(name, _)] => name.rsplit('/').next().unwrap_or(name).to_string(),
        many => format!("{} files", many.len()),
    }
}

fn upload_body(content: FileContent, progress: impl Fn(u64) + Send + 'static) -> reqwest::Body {
    let mut sent = 0u64;
    let stream = content.into_stream().map(move |chunk| {
        let chunk = chunk?;
        sent += chunk.len() as u64;
        progress(sent);
        Ok::<Bytes, std::io::Error>(chunk)
    });
    reqwest::Body::wrap_stream(stream)
}

/// One attempt to deliver a job: prepare-upload, then one upload per accepted file.
async fn run_send(sh: Arc<Shared>, job: Arc<SendJob>, pin: Option<String>) {
    let id = job.id;
    let outcome = send_inner(&sh, &job, pin.as_deref()).await;
    match outcome {
        Outcome::Done(detail) => {
            sh.sends.lock().unwrap().remove(&id);
            sh.emit(Event::Progress { id, done: job.total });
            sh.set_state(id, TransferState::Done, detail);
        }
        Outcome::Failed(reason) => {
            sh.sends.lock().unwrap().remove(&id);
            sh.set_state(id, TransferState::Failed(reason), "");
        }
        Outcome::Cancelled => {
            sh.sends.lock().unwrap().remove(&id);
            sh.set_state(id, TransferState::Cancelled, "");
        }
        Outcome::Declined => {
            sh.sends.lock().unwrap().remove(&id);
            sh.set_state(id, TransferState::Declined, "");
        }
        // The job stays: the user may supply the PIN.
        Outcome::PinRequired => sh.set_state(id, TransferState::PinRequired { wrong: pin.is_some() }, ""),
    }
}

enum Outcome {
    Done(String),
    Failed(String),
    Cancelled,
    Declined,
    PinRequired,
}

async fn send_inner(sh: &Arc<Shared>, job: &Arc<SendJob>, pin: Option<&str>) -> Outcome {
    let cancel = job.cancel.lock().unwrap().clone();
    let device: Option<StatefulDevice> = sh.discovery.device_by_fingerprint(&job.fingerprint);
    let Some(device) = device else {
        return Outcome::Failed("The device is no longer on the network.".into());
    };
    let Some(http) = device.get_best_channel().and_then(|c| c.http()).cloned() else {
        return Outcome::Failed("The device has no usable address.".into());
    };
    *job.host.lock().unwrap() = http.host.clone();
    let protocol = http.protocol;
    let expected = (protocol == ProtocolType::Https).then(|| device.device.fingerprint.clone());
    let client = match LsHttpClientV2::try_new(&sh.identity.key_pem, &sh.identity.cert_pem, expected, None) {
        Ok(c) => c,
        Err(e) => return Outcome::Failed(format!("Cannot set up the connection: {e}")),
    };

    let is_message = job.files.len() == 1 && job.files.values().all(|f| f.preview.is_some());
    let payload = PrepareUploadRequestDtoV2 { info: sh.register_dto(), files: job.files.clone() };
    sh.set_state(job.id, TransferState::Waiting, "Waiting for the other device");
    let prepared = client
        .prepare_upload(protocol, &http.host, http.port, None, payload, pin, cancel.token.clone())
        .await;

    // Teach discovery which addresses work.
    if let Some(result) = channel_outcome(&prepared) {
        if let Some(channel) = device.get_best_channel() {
            sh.discovery.report_outbound(&job.fingerprint, channel.clone(), result);
        }
    }

    let prepared = match prepared {
        Ok(p) => p,
        Err(ClientError::Cancelled) => return Outcome::Cancelled,
        Err(ClientError::StatusCode(err)) => {
            return match err.status {
                401 => Outcome::PinRequired,
                403 => Outcome::Declined,
                409 => Outcome::Failed("The device is busy with another transfer.".into()),
                429 => Outcome::Failed("Too many requests. Try again in a moment.".into()),
                s => Outcome::Failed(format!("The device answered with an error ({s}).")),
            };
        }
        Err(e) => return Outcome::Failed(friendly_error(&e.to_string())),
    };

    let Some(response) = prepared.response else {
        return if is_message { Outcome::Done("Message delivered".into()) } else { Outcome::Declined };
    };
    if prepared.status_code != 200
        || response.session_id.is_empty()
        || response.files.is_empty()
        || response.files.iter().any(|(id, token)| !job.files.contains_key(id) || token.is_empty())
    {
        return Outcome::Failed("The device sent an invalid answer.".into());
    }
    *job.session_id.lock().unwrap() = Some(response.session_id.clone());
    sh.set_state(job.id, TransferState::Active, "");

    let mut ids: Vec<&String> = response.files.keys().collect();
    ids.sort_by_key(|id| &job.files[*id].file_name);
    let started = Instant::now();
    let mut sent_files = 0usize;
    let mut sent_bytes = 0u64;
    for file_id in ids {
        let token = &response.files[file_id];
        let file = &job.files[file_id];
        let content = match job.sources.get(file_id) {
            Some(FileSource::Path(p)) => FileContent::Path(p.clone()),
            Some(FileSource::Bytes(b)) => {
                let (tx, rx) = mpsc::channel(1);
                let _ = tx.try_send(b.clone());
                FileContent::Stream(rx)
            }
            None => return Outcome::Failed("Internal error: unknown file.".into()),
        };
        let body = {
            let progress = job.progress.clone();
            let base = sent_bytes;
            upload_body(content, move |n| progress.cumulative.store(base + n, Ordering::Relaxed))
        };
        let result = client
            .upload(protocol, &http.host, http.port, None, &response.session_id, file_id, token, body, cancel.token.clone())
            .await;
        match result {
            Ok(()) => {
                sent_files += 1;
                sent_bytes += file.size;
                job.progress.cumulative.store(sent_bytes, Ordering::Relaxed);
            }
            Err(ClientError::Cancelled) => {
                if !cancel.by_peer.load(Ordering::Relaxed) {
                    let _ = client.cancel(protocol, &http.host, http.port, &response.session_id).await;
                }
                return Outcome::Cancelled;
            }
            Err(e) => {
                let _ = client.cancel(protocol, &http.host, http.port, &response.session_id).await;
                return Outcome::Failed(format!("{}: {}", file.file_name, friendly_error(&e.to_string())));
            }
        }
    }
    if is_message && sent_files == 1 {
        return Outcome::Done("Message delivered".into());
    }
    Outcome::Done(format!(
        "Sent {sent_files} file{} ({}) in {:.1}s",
        if sent_files == 1 { "" } else { "s" },
        format_bytes(sent_bytes),
        started.elapsed().as_secs_f32()
    ))
}

fn channel_outcome<T>(result: &Result<T, ClientError>) -> Option<Result<(), String>> {
    match result {
        Err(err) if err.is_unreachable() => Some(Err(localsend::util::error::ErrorChain(err).to_string())),
        Ok(_) | Err(ClientError::StatusCode(_) | ClientError::Reqwest(_)) => Some(Ok(())),
        Err(_) => None,
    }
}

fn friendly_error(raw: &str) -> String {
    let lower = raw.to_lowercase();
    if lower.contains("connect") || lower.contains("timed out") || lower.contains("refused") {
        "Could not reach the device. Is it still on the network and is LocalSend running?".into()
    } else {
        raw.to_string()
    }
}

/// Home networks first (192.168/16), then 172.16/12, then 10/8 (often a VPN),
/// then the rest.
fn address_rank(ip: std::net::IpAddr) -> u8 {
    match ip {
        std::net::IpAddr::V4(v4) => match v4.octets() {
            [192, 168, ..] => 0,
            [172, b, ..] if (16..32).contains(&b) => 1,
            [10, ..] => 2,
            _ => 3,
        },
        std::net::IpAddr::V6(_) => 4,
    }
}

/// Peers control names: keep them to one printable line.
pub fn single_line(s: &str) -> String {
    s.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>().trim().to_string()
}

// ---------------------------------------------------------------------------
// Progress
// ---------------------------------------------------------------------------

async fn ticker(sh: Arc<Shared>) {
    let mut tick = tokio::time::interval(Duration::from_millis(150));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tick.tick().await;
        // A send may outlive the listener: report it to its end.
        if sh.shutdown.is_cancelled() && sh.preparing.lock().unwrap().is_empty() && sh.sends.lock().unwrap().is_empty() {
            return;
        }
        let sends: Vec<(TransferId, Arc<Progress>)> =
            sh.sends.lock().unwrap().values().map(|j| (j.id, j.progress.clone())).collect();
        let receives: Vec<(TransferId, Arc<Progress>)> =
            sh.receives.lock().unwrap().values().map(|s| (s.id, s.progress.clone())).collect();
        for (id, progress) in sends.into_iter().chain(receives) {
            if let Some(done) = progress.changed() {
                sh.emit(Event::Progress { id, done });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_host_and_port() {
        assert_eq!(split_host_port("192.168.1.5"), ("192.168.1.5".into(), DEFAULT_PORT));
        assert_eq!(split_host_port("192.168.1.5:4000"), ("192.168.1.5".into(), 4000));
        assert_eq!(split_host_port(" [fe80::1]:4000 "), ("fe80::1".into(), 4000));
        assert_eq!(split_host_port("fe80::1"), ("fe80::1".into(), DEFAULT_PORT));
    }

    #[test]
    fn text_becomes_a_message_or_a_file() {
        let (files, _, size) = prepare_payload(Payload::Text("hello".into())).unwrap();
        assert_eq!(size, 5);
        assert_eq!(message_of(&files), Some("hello"));
        let long = "x".repeat(MAX_MESSAGE_BYTES + 1);
        let (files, _, _) = prepare_payload(Payload::Text(long)).unwrap();
        assert_eq!(message_of(&files), None);
        assert!(prepare_payload(Payload::Text(String::new())).is_err());
    }

    #[test]
    fn folders_keep_their_name() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("photos");
        std::fs::create_dir_all(root.join("2024")).unwrap();
        std::fs::write(root.join("a.jpg"), "a").unwrap();
        std::fs::write(root.join("2024/b.jpg"), "b").unwrap();
        let mut names: Vec<String> = collect_path(&root).into_iter().map(|(_, n)| n).collect();
        names.sort();
        assert_eq!(names, vec!["photos/2024/b.jpg", "photos/a.jpg"]);
    }

    #[test]
    fn ranks_home_networks_before_vpns() {
        let mut ips: Vec<std::net::IpAddr> = ["10.44.55.176", "192.168.1.131", "172.20.0.4"].iter().map(|s| s.parse().unwrap()).collect();
        ips.sort_by_key(|ip| address_rank(*ip));
        assert_eq!(ips[0].to_string(), "192.168.1.131");
        assert_eq!(ips[2].to_string(), "10.44.55.176");
    }

    #[test]
    fn strips_control_characters_from_names() {
        assert_eq!(single_line("Bob\u{1b}[31m\nPhone "), "Bob [31m Phone");
    }
}
