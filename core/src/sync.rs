//! The running node: discovery, connections, pairing, and clipboard traffic.
//!
//! Everything above this is a driver. The desktop app turns [`SyncEvent`]s into
//! UI updates and calls [`Node::approve`] when a human clicks Approve; the
//! `sync` example prints them instead. Neither owns any protocol logic.
//!
//! # Connections are kept, not reopened
//!
//! A clip should land on the other device the instant it is copied, so the node
//! holds one live QUIC connection per peer and reuses it. Connections arrive
//! from both directions — we dial peers we discover, and they dial us — and
//! either is equally good once [`admit`] has authenticated it.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use anyhow::{bail, Context, Result};
use serde::Serialize;
use tokio::sync::{broadcast, oneshot};

use crate::clipboard::{self, ClipboardHandle, LocalClip, LocalClips, WatchSettings};
use crate::discovery::{self, Advertisement, Discovery, DiscoveryEvent, Peer};
use crate::identity::{hex_lower, parse_hex_key, DeviceId, Identity};
use crate::state::{
    AppState, Clip, Device, Filter, Incompatible, JoinOutcome, Millis, OutgoingRequest,
    PendingRequest, Platform, Retention,
};
use crate::store::Store;
use crate::transport::{
    accept_join, admit, answer_join, close_code, offer_join, peer_key, read_control,
    receive_pairing, receive_promptly, send_on, write_control, Admitted, Control, JoinAttempt,
    Transport, TrustStore, CLOSE_EXPIRED, CLOSE_REFUSED, MAX_MESSAGE, PAIRING_TIMEOUT,
};

/// How many history rows the UI gets in one [`Node::state`] call.
const HISTORY_PAGE: usize = 200;

/// How often to ask again the devices on the network we still do not trust.
///
/// A `Found` from mDNS comes once per device, and the first ask can be refused
/// for a reason that passes: the other device was not in the group yet, or the
/// connection failed. Without a retry the two never meet until one restarts.
const RECONCILE_EVERY: std::time::Duration = std::time::Duration::from_secs(30);

/// How much longer than [`PAIRING_TIMEOUT`] an ask waits for its answer: the
/// other side times out first and still sends its "no".
const ANSWER_GRACE: std::time::Duration = std::time::Duration::from_secs(10);

/// How long a joining device waits after one member turned it away before it
/// asks the next, so that the refusal has reached the whole group by then.
const NEXT_MEMBER_AFTER: std::time::Duration = std::time::Duration::from_secs(2);

/// How often a joining device tries again when the member it was asking
/// vanished, before it falls back to [`RECONCILE_EVERY`].
const VANISHED_RETRIES: usize = 5;

/// How many pairing exchanges this device takes part in per minute, counted
/// separately for the ones it starts and the ones it answers.
///
/// Whoever sits between two devices learns the words a moment before the screens
/// show them, and could hang up and retry until they happened to match. Each try
/// has a 1-in-400k chance, so a handful a minute gets nowhere.
const EXCHANGES_PER_MINUTE: usize = 10;

/// An open join request: what to show, and where to send the answer.
type PendingAnswer = (PendingRequest, oneshot::Sender<bool>);

/// A request another member is handling, and which one that is.
type RelayedRequest = (PendingRequest, DeviceId);

/// The same for a request we made. The sender is gone once the user answered.
type OutgoingAnswer = (OutgoingRequest, Option<oneshot::Sender<bool>>);

/// Counts exchanges against [`EXCHANGES_PER_MINUTE`].
#[derive(Default)]
struct ExchangeLimit(Mutex<VecDeque<std::time::Instant>>);

impl ExchangeLimit {
    fn take(&self) -> Result<()> {
        let mut recent = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let now = std::time::Instant::now();
        while recent
            .front()
            .is_some_and(|at| now.duration_since(*at).as_secs() >= 60)
        {
            recent.pop_front();
        }
        if recent.len() >= EXCHANGES_PER_MINUTE {
            bail!("too many pairing attempts in the last minute");
        }
        recent.push_back(now);
        Ok(())
    }
}

/// How long [`Node::leave`] waits for a device to hear that this one is going.
const FAREWELL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(3);

const SETTING_GROUP_CODE: &str = "group_code";
/// "1" once this device is in its group: it started the group, or a member
/// approved it. Until then it asks to join and answers no join requests.
const SETTING_MEMBER: &str = "member";

/// The group code this device last used, if it has ever joined one.
///
/// Readable without a running [`Node`], because the first launch has to show
/// onboarding *before* anything can start: a node cannot exist without a code.
pub fn saved_group_code(data_dir: &std::path::Path) -> Result<Option<String>> {
    if !data_dir.join("copycat.db").exists() {
        return Ok(None);
    }
    Store::open(&data_dir.join("copycat.db"))?.get_setting(SETTING_GROUP_CODE)
}

/// Pick a code for a brand-new group. The first device needs no approval.
pub fn create_group_code() -> Result<String> {
    discovery::random_code()
}

#[derive(Debug, Clone)]
pub struct NodeConfig {
    pub data_dir: std::path::PathBuf,
    pub device_name: String,
    pub group_code: String,
    /// The QUIC port, advertised over mDNS. 0 lets the OS choose, and so does a
    /// port that is already taken.
    pub port: u16,
    /// True on the first start in a group other devices already use: this
    /// device asks them to approve it and cannot approve anyone itself until
    /// one does. False when starting a new group. Only the first start counts;
    /// after that the node remembers which it is.
    pub joining: bool,
}

/// Everything the UI needs to hear about, as it happens.
///
/// Serialized straight through to the webview, so the field names here are the
/// field names the Svelte side reads.
#[derive(Debug, Clone, Serialize)]
// `rename_all` only renames the variants; the fields need their own.
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SyncEvent {
    PeerOnline {
        device_id: DeviceId,
        name: String,
        platform: Platform,
        addr: String,
    },
    PeerOffline {
        device_id: DeviceId,
    },
    /// *We* asked to join a group. Show the three words and have the user
    /// confirm them here too, with [`Node::approve`] or [`Node::deny`]: the
    /// other side's approval alone proves nothing about who it is.
    AwaitingApproval {
        public_key: String,
        device_id: DeviceId,
        name: String,
        platform: Platform,
        fingerprint: String,
        /// See [`OutgoingRequest::joining`].
        joining: bool,
    },
    /// *Another device* is asking to join us. Show Approve/Deny and answer with
    /// [`Node::approve`] or [`Node::deny`]; ignoring it times out after
    /// [`PAIRING_TIMEOUT`] (the approve dialog).
    PairingRequested {
        public_key: String,
        device_id: DeviceId,
        name: String,
        platform: Platform,
        addr: String,
        /// The three words to show. They must match the other screen.
        fingerprint: String,
        /// The asking device is already in the group and only missed this
        /// one (it was away when one of them was approved).
        member: bool,
    },
    /// Another device told us about a device it approved, so the device list
    /// changed without any dialog here.
    DevicesChanged,
    PairingResolved {
        device_id: DeviceId,
        outcome: JoinOutcome,
    },
    ClipReceived {
        clip: Clip,
    },
    ClipSent {
        hash: String,
        peers: usize,
    },
    /// A clip that was deliberately not sent, so the UI can show the
    /// "Hidden · not synced" row.
    ClipSkipped {
        reason: String,
    },
    /// History was wiped, here or by a peer's "clear on all devices".
    HistoryCleared {
        by: Option<DeviceId>,
    },
    Problem {
        message: String,
    },
}

pub struct Node {
    identity: Arc<Identity>,
    store: Arc<Store>,
    trust: Arc<TrustStore>,
    transport: Arc<Transport>,
    clipboard: ClipboardHandle,
    events: broadcast::Sender<SyncEvent>,

    /// Live connections by device, from either direction.
    links: Mutex<HashMap<DeviceId, crate::quinn::Connection>>,
    /// Where each discovered peer can be reached, best address first.
    addrs: Mutex<HashMap<DeviceId, Vec<std::net::SocketAddr>>>,
    /// Every peer discovery reported and has not lost, trusted or not: what
    /// [`Node::reconcile`] asks again.
    seen: Mutex<HashMap<DeviceId, Peer>>,
    /// Devices of the group whose version cannot connect to ours.
    incompatible: Mutex<HashMap<DeviceId, Incompatible>>,
    /// Join requests waiting on a human, with the details needed to redraw the
    /// dialog. Kept here and not only in the event stream, so reloading the
    /// window does not lose a request the node is still waiting on.
    pending: Mutex<HashMap<[u8; 32], PendingAnswer>>,
    /// Join requests other members are handling and passed on to us. Answering
    /// one sends the answer back to that member.
    relayed: Mutex<HashMap<[u8; 32], RelayedRequest>>,
    /// Requests of our own whose words the user has yet to confirm, or whose
    /// other side has yet to answer.
    outgoing: Mutex<HashMap<[u8; 32], OutgoingAnswer>>,
    exchanges_started: ExchangeLimit,
    exchanges_answered: ExchangeLimit,
    /// Taken by [`Node::run`], which is why it can only be called once.
    local_clips: Mutex<Option<LocalClips>>,
    /// Peers we are mid-handshake with, so repeated `Found` events do not open
    /// a second join request and put two dialogs on the other screen.
    courting: Mutex<HashSet<DeviceId>>,
    /// Removed by the user this session. [`Node::reconcile`] leaves them be:
    /// asking a device again 30 seconds after the user removed it would undo
    /// the removal by nagging. A fresh sighting still asks once.
    removed: Mutex<HashSet<DeviceId>>,

    /// Held while asking to join: a joining device asks one member at a time,
    /// and that member passes the request on. Asking them all would show the
    /// user a different set of words for each.
    asking: tokio::sync::Mutex<()>,
    /// Nobody answered our request to join. Asking on would put a new dialog on
    /// every screen every two minutes, so wait for [`Node::ask_again`].
    unanswered: AtomicBool,
    /// How long a request waits for the users. [`PAIRING_TIMEOUT`] but for tests.
    answer_within: Mutex<std::time::Duration>,
    /// The UI and Android call in from threads outside the runtime.
    runtime: tokio::runtime::Handle,

    config: NodeConfig,
    paused: Mutex<bool>,
    /// In the group, so it may approve others. See [`SETTING_MEMBER`].
    member: AtomicBool,
    /// Set once by [`Node::leave`]. Everything the node runs ends with it.
    stopped: tokio::sync::watch::Sender<bool>,
}

impl Node {
    /// Build a node and bind its endpoint. Nothing runs until [`Node::run`].
    pub fn new(config: NodeConfig) -> Result<Arc<Self>> {
        discovery::validate_code(&config.group_code)?;

        let identity = Arc::new(Identity::load_or_create(&config.data_dir)?);
        let store = Arc::new(Store::open(&config.data_dir.join("copycat.db"))?);

        // Drop clips the user no longer wants kept, before anything is shown.
        let retention = store.retention()?;
        store.sweep_retention(retention, clipboard::now_millis())?;
        // Image and file bodies from earlier builds, which synced those. The
        // store drops their rows; this drops the bytes.
        let blobs = config.data_dir.join("blobs");
        if blobs.exists() {
            if let Err(e) = std::fs::remove_dir_all(&blobs) {
                log::warn!("could not remove {}: {e}", blobs.display());
            }
        }

        // Trust is rebuilt from SQLite, which is what makes approval survive a
        // restart.
        let trust = Arc::new(TrustStore::new(
            store
                .devices()?
                .iter()
                .filter_map(|d| parse_hex_key(&d.public_key)),
        ));

        let transport = Arc::new(Transport::bind(&identity, trust.clone(), config.port)?);

        // Remembered so the next launch skips onboarding.
        store.set_setting(SETTING_GROUP_CODE, &config.group_code)?;

        let paused = store.get_setting("paused_all")?.as_deref() == Some("1");
        let skip_sensitive = store.get_setting("skip_sensitive")?.as_deref() != Some("0");
        let excluded_apps = store
            .get_setting("excluded_apps")?
            .map(|raw| serde_json::from_str(&raw).unwrap_or_default())
            .unwrap_or_default();

        let (clipboard, local_clips) = clipboard::watch(WatchSettings {
            skip_sensitive,
            excluded_apps,
            paused,
        })?;

        // Decided on the first start and remembered, so a device that restarts
        // while still waiting for approval keeps waiting. An install from
        // before this setting was already in its group.
        let member = match store.get_setting(SETTING_MEMBER)? {
            Some(value) => value == "1",
            None => !config.joining,
        };
        store.set_setting(SETTING_MEMBER, if member { "1" } else { "0" })?;

        let (events, _) = broadcast::channel(256);

        Ok(Arc::new(Self {
            identity,
            store,
            trust,
            transport,
            clipboard,
            events,
            links: Mutex::new(HashMap::new()),
            addrs: Mutex::new(HashMap::new()),
            seen: Mutex::new(HashMap::new()),
            incompatible: Mutex::new(HashMap::new()),
            pending: Mutex::new(HashMap::new()),
            relayed: Mutex::new(HashMap::new()),
            outgoing: Mutex::new(HashMap::new()),
            exchanges_started: ExchangeLimit::default(),
            exchanges_answered: ExchangeLimit::default(),
            local_clips: Mutex::new(Some(local_clips)),
            courting: Mutex::new(HashSet::new()),
            removed: Mutex::new(HashSet::new()),
            asking: tokio::sync::Mutex::new(()),
            unanswered: AtomicBool::new(false),
            answer_within: Mutex::new(PAIRING_TIMEOUT),
            runtime: tokio::runtime::Handle::current(),
            config,
            paused: Mutex::new(paused),
            member: AtomicBool::new(member),
            stopped: tokio::sync::watch::Sender::new(false),
        }))
    }

    pub fn subscribe(&self) -> broadcast::Receiver<SyncEvent> {
        self.events.subscribe()
    }

    pub fn device_id(&self) -> DeviceId {
        self.identity.device_id()
    }

    pub fn port(&self) -> Result<u16> {
        self.transport.port()
    }

    pub fn group_code(&self) -> &str {
        &self.config.group_code
    }

    /// Drive the node until the clipboard thread or the mDNS daemon stops.
    ///
    /// Takes `self` as an `Arc` and owns the clipboard receiver, so it can only
    /// be called once.
    pub async fn run(self: Arc<Self>) -> Result<()> {
        let port = self.transport.port()?;

        let (discovery, raw_events) = Discovery::start(&Advertisement {
            name: self.config.device_name.clone(),
            platform: Platform::current(),
            public_key: self.identity.public_key(),
            port,
            group_tag: discovery::group_tag(&self.config.group_code),
        })?;

        tokio::spawn(self.clone().accept_loop());

        // mdns-sd is a synchronous channel, so it gets its own blocking thread
        // and forwards into async.
        let (peer_tx, mut peer_rx) = tokio::sync::mpsc::unbounded_channel();
        let discovery = Arc::new(discovery);
        let classifier = discovery.clone();
        std::thread::Builder::new()
            .name("copycat-mdns".into())
            .spawn(move || {
                for event in raw_events.iter() {
                    if let Some(classified) = classifier.classify(event) {
                        if peer_tx.send(classified).is_err() {
                            break;
                        }
                    }
                }
                let _ = classifier.shutdown();
            })
            .context("spawning the mDNS thread")?;

        // Stopping the daemon ends the thread above, which waits on its events.
        let mut stopped = self.stopped.subscribe();
        tokio::spawn(async move {
            if stopped.wait_for(|stopped| *stopped).await.is_ok() {
                let _ = discovery.shutdown();
            }
        });

        // One loop owns the clipboard receiver, so `self` must be mutable here —
        // hence the split: shared state behind Arc, the receiver taken by value.
        let node = self.clone();
        tokio::spawn(async move {
            while let Some(event) = peer_rx.recv().await {
                match event {
                    DiscoveryEvent::Found(peer) => node.clone().on_peer_found(peer),
                    DiscoveryEvent::Incompatible(other) => node.on_incompatible(other),
                    DiscoveryEvent::Lost(id) => node.on_peer_lost(&id),
                }
            }
        });

        let node = self.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(RECONCILE_EVERY);
            // The first tick is immediate, and discovery has found nobody yet.
            tick.tick().await;
            let mut stopped = node.stopped.subscribe();
            loop {
                tokio::select! {
                    _ = tick.tick() => node.reconcile(),
                    _ = stopped.wait_for(|stopped| *stopped) => return,
                }
            }
        });

        self.clipboard_loop().await
    }

    /// Announce clips copied on this device.
    async fn clipboard_loop(self: Arc<Self>) -> Result<()> {
        let mut local_clips = self
            .local_clips
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .context("Node::run was already called")?;

        let mut stopped = self.stopped.subscribe();
        loop {
            // Dropping the receiver is what ends the clipboard thread.
            let local = tokio::select! {
                local = local_clips.recv() => local,
                _ = stopped.wait_for(|stopped| *stopped) => None,
            };
            let Some(local) = local else {
                return Ok(());
            };
            if let Err(e) = self.on_local_clip(local).await {
                self.emit(SyncEvent::Problem {
                    message: format!("{e:#}"),
                });
            }
        }
    }

    async fn on_local_clip(self: &Arc<Self>, local: LocalClip) -> Result<()> {
        let now = clipboard::now_millis();
        let id = format!("{}-{}", now, &local.hash[..8]);

        let clip = Clip {
            id: id.clone(),
            kind: local.kind,
            mime: local.mime.clone(),
            size: local.size,
            hash: local.hash.clone(),
            from: None,
            ts: now,
            preview: local.preview.clone(),
            sensitive: local.sensitive,
        };

        // Returns false when this is the same content as the newest row, which
        // is the dedupe guard for applications that write the clipboard twice.
        if !self.store.insert_clip(&clip, Some(local.text.as_bytes()))? {
            return Ok(());
        }

        // The UI translates these reasons by their exact text (app/src/lib/i18n.ts).
        if local.sensitive {
            self.emit(SyncEvent::ClipSkipped {
                reason: "concealed by the source application".into(),
            });
            return Ok(());
        }

        if *self.paused.lock().unwrap_or_else(|e| e.into_inner()) {
            self.emit(SyncEvent::ClipSkipped {
                reason: "syncing is paused here".into(),
            });
            return Ok(());
        }

        let sent = self.broadcast_clip(&Control::clip(&local, id, now)).await;
        self.emit(SyncEvent::ClipSent {
            hash: local.hash,
            peers: sent,
        });
        Ok(())
    }

    /// Send to every trusted peer with sync on. Returns how many got it.
    async fn broadcast_clip(self: &Arc<Self>, msg: &Control) -> usize {
        let targets: Vec<DeviceId> = match self.store.devices() {
            Ok(devices) => devices
                .into_iter()
                .filter(|d| d.sync_on)
                .map(|d| d.id)
                .collect(),
            Err(e) => {
                self.emit(SyncEvent::Problem {
                    message: format!("reading devices: {e:#}"),
                });
                return 0;
            }
        };

        let mut sent = 0;
        for device_id in targets {
            match self.send_to(&device_id, msg).await {
                Ok(()) => {
                    sent += 1;
                    if let Err(e) = self.store.touch_device(&device_id, clipboard::now_millis()) {
                        log::debug!("could not record the sync with {device_id}: {e:#}");
                    }
                }
                Err(e) => log::info!("could not send to {device_id}: {e:#}"),
            }
        }
        sent
    }

    /// Send one message to one peer, redialing if the held connection is gone.
    async fn send_to(self: &Arc<Self>, device_id: &str, msg: &Control) -> Result<()> {
        if let Some(conn) = self.live_link(device_id) {
            if send_on(&conn, msg).await.is_ok() {
                return Ok(());
            }
            // Stale connection: drop it and fall through to a fresh dial.
            self.forget_link(device_id, &conn);
        }

        let conn = self.connection_to(device_id).await?;
        send_on(&conn, msg).await?;
        Ok(())
    }

    fn live_link(&self, device_id: &str) -> Option<crate::quinn::Connection> {
        let links = self.links.lock().unwrap_or_else(|e| e.into_inner());
        links
            .get(device_id)
            .filter(|conn| conn.close_reason().is_none())
            .cloned()
    }

    fn remember_link(&self, device_id: DeviceId, conn: crate::quinn::Connection) {
        let before = self
            .links
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(device_id, conn);
        // Now online, unless this only replaces a connection that still works.
        if before.is_none_or(|held| held.close_reason().is_some()) {
            self.emit(SyncEvent::DevicesChanged);
        }
    }

    fn drop_link(&self, device_id: &str) {
        self.links
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(device_id);
    }

    /// Forget `conn` as the link to `device_id`, if it still is one. Two
    /// connections to a peer can overlap (both sides dial at once, or a redial
    /// races the old one closing), and the old one ending must not take the
    /// newer link with it.
    fn forget_link(&self, device_id: &str, conn: &crate::quinn::Connection) {
        let mut links = self.links.lock().unwrap_or_else(|e| e.into_inner());
        if links
            .get(device_id)
            .is_some_and(|held| held.stable_id() == conn.stable_id())
        {
            links.remove(device_id);
            drop(links);
            // Offline from here on, which the UI has no other way to learn.
            self.emit(SyncEvent::DevicesChanged);
        }
    }

    /// Note where a trusted device was just reached, for [`Node::last_address`].
    fn remember_address(&self, device_id: &str, addr: std::net::SocketAddr) {
        if let Err(e) = self.store.set_device_ip(device_id, &addr.to_string()) {
            log::debug!("could not record where {device_id} is: {e:#}");
        }
    }

    /// Where a trusted device was last reached. Rows from before the port was
    /// kept hold only the IP, which gets the default port.
    fn last_address(&self, device_id: &str) -> Option<std::net::SocketAddr> {
        let ip = self
            .store
            .devices()
            .ok()?
            .into_iter()
            .find(|d| d.id == device_id)?
            .ip?;
        ip.parse().ok().or_else(|| {
            ip.parse::<std::net::IpAddr>()
                .ok()
                .map(|ip| std::net::SocketAddr::new(ip, crate::transport::DEFAULT_PORT))
        })
    }

    // ---- inbound ----

    async fn accept_loop(self: Arc<Self>) {
        while let Some(incoming) = self.transport.endpoint().accept().await {
            let node = self.clone();
            tokio::spawn(async move {
                let conn = match incoming.await {
                    Ok(conn) => conn,
                    // A refused handshake: an unpinned key that tried a trusted
                    // dial, or a malformed certificate.
                    Err(e) => {
                        log::debug!("refused a connection: {e}");
                        return;
                    }
                };

                match admit(&node.trust, &conn) {
                    Ok(Admitted::Trusted { device_id, .. }) => {
                        node.remember_address(&device_id, conn.remote_address());
                        node.remember_link(device_id.clone(), conn.clone());
                        node.catch_up(&device_id);
                        node.serve_trusted(&device_id, conn).await;
                    }
                    Ok(Admitted::Pairing { .. }) => {
                        if let Err(e) = node.serve_pairing(conn).await {
                            log::debug!("pairing attempt ended: {e:#}");
                        }
                    }
                    Err(e) => log::debug!("could not identify a peer: {e:#}"),
                }
            });
        }
    }

    /// Honour a trusted peer's control messages until it hangs up.
    ///
    /// Each message is its own unidirectional stream, so a slow one never holds
    /// up the next — the reason this is QUIC and not one TCP socket.
    async fn serve_trusted(self: &Arc<Self>, device_id: &str, conn: crate::quinn::Connection) {
        while let Ok(mut recv) = conn.accept_uni().await {
            match read_control(&mut recv, MAX_MESSAGE).await {
                Ok(msg) => {
                    if let Err(e) = self.handle_trusted(device_id, &conn, msg).await {
                        self.emit(SyncEvent::Problem {
                            message: format!("{e:#}"),
                        });
                    }
                }
                Err(e) => log::debug!("bad message from {device_id}: {e:#}"),
            }
        }
        self.forget_link(device_id, &conn);
    }

    /// A live connection to a peer, dialling if the held one is gone.
    ///
    /// A dialled connection is served like an accepted one: the peer adopts it
    /// as its link and sends over it, so something on this side must read.
    async fn connection_to(self: &Arc<Self>, device_id: &str) -> Result<crate::quinn::Connection> {
        if let Some(conn) = self.live_link(device_id) {
            return Ok(conn);
        }

        let addrs = self
            .addrs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(device_id)
            .cloned()
            .unwrap_or_default();

        // Discovery can lag a minute or more after either side restarts,
        // while the peer is listening where it was. Pinning means only that
        // device can answer there, so a stale address costs a timeout at most.
        let addrs = if addrs.is_empty() {
            self.last_address(device_id).into_iter().collect()
        } else {
            addrs
        };
        if addrs.is_empty() {
            bail!("{device_id} has not been seen on the network");
        }

        let conn = self.transport.connect_any(&addrs).await?;
        self.remember_link(device_id.to_string(), conn.clone());
        self.catch_up(device_id);
        let node = self.clone();
        let (device, served) = (device_id.to_string(), conn.clone());
        tokio::spawn(async move { node.serve_trusted(&device, served).await });
        Ok(conn)
    }

    async fn handle_trusted(
        self: &Arc<Self>,
        device_id: &str,
        conn: &crate::quinn::Connection,
        msg: Control,
    ) -> Result<()> {
        match msg {
            Control::Clip {
                id,
                kind,
                mime,
                size,
                hash,
                ts,
                text,
                preview: _,
            } => {
                // A peer whose sync toggle is off gets nothing accepted from it
                // either — the switch is symmetric.
                let allowed = self
                    .store
                    .devices()?
                    .into_iter()
                    .any(|d| d.id == device_id && d.sync_on);
                if !allowed {
                    return Ok(());
                }
                if *self.paused.lock().unwrap_or_else(|e| e.into_inner()) {
                    return Ok(());
                }

                // Verify before trusting the bytes: a mismatch means corruption
                // or tampering, and pasting it would be worse than dropping it.
                let actual = clipboard::hash_of(text.as_bytes());
                if actual != hash {
                    bail!("clip {id} from {device_id} failed its hash check");
                }

                let clip = Clip {
                    id,
                    kind,
                    mime,
                    size,
                    hash,
                    from: Some(device_id.to_string()),
                    ts,
                    // Derived here from the verified text, not taken from the
                    // sender's label.
                    preview: clipboard::preview_of(&text),
                    sensitive: false,
                };

                if !self.store.insert_clip(&clip, Some(text.as_bytes()))? {
                    return Ok(());
                }

                self.store
                    .touch_device(device_id, clipboard::now_millis())?;
                self.emit(SyncEvent::ClipReceived { clip });

                // `apply` registers the hash with the echo guard first, so the
                // watcher will not announce it back.
                self.clipboard.apply(text)?;
                Ok(())
            }
            Control::Purge { before } => {
                let removed = self.store.clear_history_before(before)?;
                log::info!("purge from {device_id} removed {removed} clip(s)");
                self.emit(SyncEvent::HistoryCleared {
                    by: Some(device_id.to_string()),
                });
                Ok(())
            }
            Control::Ping => {
                let mut send = conn.open_uni().await?;
                write_control(&mut send, &Control::Pong).await?;
                send.finish()?;
                Ok(())
            }
            Control::Pong => Ok(()),
            Control::Leaving => {
                if let Some(key) = self.store.pinned_key(device_id)? {
                    self.on_departed(&key)?;
                    // It may not have reached everyone we can.
                    let msg = Control::PeersLeft {
                        public_keys: vec![hex_lower(&key)],
                    };
                    for member in self.store.devices()? {
                        self.send_soon(member.id, msg.clone());
                    }
                }
                conn.close(0u32.into(), b"goodbye");
                Ok(())
            }
            Control::PeersLeft { public_keys } => {
                for public_key in public_keys {
                    let key =
                        parse_hex_key(&public_key).context("PeersLeft carries a malformed key")?;
                    if key != self.identity.public_key() {
                        self.on_departed(&key)?;
                    }
                }
                Ok(())
            }
            Control::PeerApproved {
                public_key,
                name,
                platform,
                approved_at,
            } => {
                // Another trusted device approved someone. Pin them too, so the
                // first approval anywhere admits the device everywhere.
                let key =
                    parse_hex_key(&public_key).context("PeerApproved carries a malformed key")?;
                // Already trusted: pinning again would overwrite what the user
                // set for it here (its name, its sync switch). Announcements
                // repeat, because every device that approves one announces it.
                // And one that left stays gone, whatever a member that was away
                // at the time still believes.
                let known = key == self.identity.public_key()
                    || self.trust.is_pinned(&key)
                    || self.store.departed()?.contains(&key);
                if !known {
                    log::info!("{device_id} vouched for {name}, trusting it too");
                    self.pin_device(&key, &name, platform, None, approved_at)?;
                    self.emit(SyncEvent::DevicesChanged);
                }

                // Our own ask to it needs no answer any more either.
                self.end_outgoing(&key);
                self.end_relayed(&key, None, JoinOutcome::Approved);

                // If our own dialog was open for this device, close it.
                if let Some((_, answer)) = self
                    .pending
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .remove(&key)
                {
                    let _ = answer.send(true);
                }
                Ok(())
            }
            Control::JoinRelay { request } => {
                self.on_relayed_request(device_id, request);
                Ok(())
            }
            Control::JoinAnswer {
                public_key,
                fingerprint,
                approved,
            } => {
                let key =
                    parse_hex_key(&public_key).context("JoinAnswer carries a malformed key")?;
                match self.take_pending(&key, &fingerprint) {
                    Some(answer) => {
                        log::info!("{device_id} answered a join request for the group");
                        let _ = answer.send(approved);
                    }
                    // Answered or ended before this arrived. Say so again, in
                    // case the message that said it the first time was lost.
                    None => {
                        let over = Control::JoinOver {
                            public_key,
                            fingerprint,
                            outcome: JoinOutcome::Withdrawn,
                        };
                        send_on(conn, &over).await?;
                    }
                }
                Ok(())
            }
            Control::JoinOver {
                public_key,
                fingerprint,
                outcome,
            } => {
                let key = parse_hex_key(&public_key).context("JoinOver carries a malformed key")?;
                let ended = self.end_relayed(&key, Some(&fingerprint), outcome);
                // Refused here as well, or the device could simply ask us next.
                if outcome == JoinOutcome::Denied && !self.trust.is_pinned(&key) {
                    let now = clipboard::now_millis();
                    let (name, platform, ip) = match &ended {
                        Some(r) => (r.name.as_str(), r.platform, r.ip.as_str()),
                        None => ("", Platform::current(), ""),
                    };
                    self.store.record_request(&key, name, platform, ip, now)?;
                    self.store.block(&key, now)?;
                }
                Ok(())
            }
            // It asks to join although we trust it: it removed us. Hang up,
            // so its ask fails at once instead of waiting for an answer that
            // never comes, and it can ask again once we have removed it too.
            Control::JoinRequest { .. } => {
                log::info!(
                    "{device_id} asked to join but is trusted here; it must have removed us"
                );
                conn.close(0u32.into(), b"already trusted here");
                Ok(())
            }
            // A trusted peer has no reason to send this.
            Control::JoinChallenge { .. }
            | Control::JoinReveal { .. }
            | Control::JoinResponse { .. }
            | Control::JoinConfirm
            | Control::JoinDone => {
                bail!("unexpected pairing message from the trusted peer {device_id}")
            }
        }
    }

    /// Walk an unknown device through approval.
    async fn serve_pairing(self: &Arc<Self>, conn: crate::quinn::Connection) -> Result<()> {
        // A device still waiting to be let in has no trust to give, and its
        // user expects to answer on a device that is already in the group.
        if !self.is_member() {
            conn.close(0u32.into(), b"not in the group yet");
            bail!("not in the group yet, so not answering join requests");
        }

        let msg = receive_promptly(&conn).await?;
        let attempt = accept_join(&conn, &msg)?;

        let now = clipboard::now_millis();
        if self.store.is_blocked(&attempt.public_key, now)? {
            conn.close(CLOSE_REFUSED.into(), b"refused recently");
            bail!("{} was denied recently and is still blocked", attempt.name);
        }

        self.exchanges_answered.take()?;
        let fingerprint = answer_join(&conn, &self.identity.public_key(), &attempt).await?;

        self.store.record_request(
            &attempt.public_key,
            &attempt.name,
            attempt.platform,
            &attempt.addr.to_string(),
            now,
        )?;

        let request = PendingRequest {
            public_key: hex_lower(&attempt.public_key),
            name: attempt.name.clone(),
            platform: attempt.platform,
            ip: attempt.addr.to_string(),
            fingerprint: fingerprint.clone(),
            requested_at: now,
            member: attempt.member,
        };
        log::info!(
            "{} at {} asks to {}",
            attempt.name,
            attempt.addr,
            if attempt.member {
                "meet us (already in the group)"
            } else {
                "join"
            }
        );

        let (answer_tx, answer_rx) = oneshot::channel();
        self.pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(attempt.public_key, (request.clone(), answer_tx));
        // It asks us directly now, so an earlier relay of it is out of date.
        self.relayed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&attempt.public_key);

        self.emit(SyncEvent::PairingRequested {
            public_key: request.public_key.clone(),
            device_id: attempt.device_id.clone(),
            name: attempt.name.clone(),
            platform: attempt.platform,
            addr: attempt.addr.to_string(),
            fingerprint: request.fingerprint.clone(),
            member: attempt.member,
        });
        self.tell_members(
            &request,
            Control::JoinRelay {
                request: request.clone(),
            },
        );

        // Both sides give up after the same two minutes, so neither is left
        // showing a dialog the other has forgotten.
        let decision = tokio::select! {
            answer = tokio::time::timeout(self.answer_time(), answer_rx) => match answer {
                Ok(Ok(true)) => JoinOutcome::Answered,
                Ok(Ok(false)) => JoinOutcome::Denied,
                // Replaced by a newer request from the same device.
                Ok(Err(_)) => JoinOutcome::Withdrawn,
                Err(_) => JoinOutcome::Expired,
            },
            // The other user said the words differ, or it was let in elsewhere.
            _ = conn.closed() => JoinOutcome::Withdrawn,
        };
        self.take_pending(&attempt.public_key, &request.fingerprint);
        self.tell_members(
            &request,
            Control::JoinOver {
                public_key: request.public_key.clone(),
                fingerprint: request.fingerprint.clone(),
                outcome: decision,
            },
        );

        let approved = match decision {
            JoinOutcome::Withdrawn | JoinOutcome::Approved => {
                self.withdraw(&attempt)?;
                return Ok(());
            }
            // Not blocked: nobody said no, so it is welcome to ask again.
            JoinOutcome::Expired => {
                log::info!("nobody answered {} in time", attempt.name);
                self.store.clear_request(&attempt.public_key)?;
                self.emit(SyncEvent::PairingResolved {
                    device_id: attempt.device_id.clone(),
                    outcome: JoinOutcome::Expired,
                });
                conn.close(CLOSE_EXPIRED.into(), b"nobody answered");
                return Ok(());
            }
            JoinOutcome::Denied => false,
            JoinOutcome::Answered => true,
        };

        if approved {
            // Another device may have given the answer, so take our own dialog
            // down as well.
            self.emit(SyncEvent::PairingResolved {
                device_id: attempt.device_id.clone(),
                outcome: JoinOutcome::Answered,
            });
            // Their user has to have confirmed the words too. Pinning on our
            // answer alone would trust a device whose owner is still looking
            // at different words.
            let confirmed = async {
                send_on(&conn, &Control::JoinResponse { approved: true }).await?;
                let wait = self.answer_time() + ANSWER_GRACE;
                match tokio::time::timeout(wait, receive_pairing(&conn)).await?? {
                    Control::JoinConfirm => Ok(()),
                    other => bail!("expected a confirmation, got {other:?}"),
                }
            };
            if let Err(e) = confirmed.await {
                log::info!("{} did not confirm the words: {e:#}", attempt.name);
                self.withdraw(&attempt)?;
                return Ok(());
            }
        }

        // A fresh timestamp: `now` above marks when the request arrived, and a
        // human may have taken a minute to answer. Recording that as `last_seen`
        // would make a freshly approved device look stale.
        self.resolve_pairing(&attempt, approved, clipboard::now_millis())?;

        let last = if approved {
            Control::JoinDone
        } else {
            Control::JoinResponse { approved: false }
        };
        send_on(&conn, &last).await?;
        // Hold the connection until the peer closes, so the answer is actually
        // delivered — `finish` does not wait for that.
        conn.closed().await;

        // Only now: the new device pins us when it reads the answer, and until
        // then a trusted connection from us would arrive there as a stranger.
        if approved {
            self.introduce_group_to(&attempt).await;
        }
        Ok(())
    }

    /// The other side ended a request before both users had confirmed it. Not a
    /// denial, so it is not blocked, and it may be trusted by now through
    /// another member's announcement.
    fn withdraw(&self, attempt: &JoinAttempt) -> Result<()> {
        self.store.clear_request(&attempt.public_key)?;
        self.emit(SyncEvent::PairingResolved {
            device_id: attempt.device_id.clone(),
            outcome: if self.trust.is_pinned(&attempt.public_key) {
                JoinOutcome::Approved
            } else {
                JoinOutcome::Withdrawn
            },
        });
        Ok(())
    }

    fn answer_time(&self) -> std::time::Duration {
        *self.answer_within.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Take the open request from `key` if it still shows `fingerprint`. A
    /// device that asks again replaces its request, words and all.
    fn take_pending(&self, key: &[u8; 32], fingerprint: &str) -> Option<oneshot::Sender<bool>> {
        let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        if pending.get(key)?.0.fingerprint != fingerprint {
            return None;
        }
        pending.remove(key).map(|(_, answer)| answer)
    }

    // ---- one request, every device in the group ----

    /// Send news of a join request to the rest of the group. Members meeting
    /// each other settle it between the two of them, so nothing is sent then.
    fn tell_members(self: &Arc<Self>, request: &PendingRequest, msg: Control) {
        if request.member {
            return;
        }
        let members = match self.store.devices() {
            Ok(devices) => devices,
            Err(e) => {
                log::warn!("could not list the group: {e:#}");
                return;
            }
        };
        for member in members {
            if member.public_key == request.public_key {
                continue;
            }
            let (node, msg) = (self.clone(), msg.clone());
            tokio::spawn(async move {
                if let Err(e) = node.send_to(&member.id, &msg).await {
                    log::debug!("could not tell {} about a join request: {e:#}", member.name);
                }
            });
        }
    }

    /// Tell a member that just connected what it may have missed while its app
    /// was closed: who left the group, and the requests still waiting here.
    fn catch_up(self: &Arc<Self>, device_id: &str) {
        let waiting: Vec<PendingRequest> = self
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .map(|(request, _)| request.clone())
            .filter(|request| !request.member)
            .collect();
        let mut news: Vec<Control> = waiting
            .into_iter()
            .map(|request| Control::JoinRelay { request })
            .collect();
        match self.store.departed() {
            Ok(keys) if !keys.is_empty() => news.push(Control::PeersLeft {
                public_keys: keys.iter().map(|key| hex_lower(key)).collect(),
            }),
            Ok(_) => {}
            Err(e) => log::warn!("could not list who left the group: {e:#}"),
        }
        for msg in news {
            self.send_soon(device_id.to_string(), msg);
        }
    }

    /// Send without waiting. A member out of reach is brought up to date when
    /// it next connects (see [`Node::catch_up`]).
    fn send_soon(self: &Arc<Self>, device_id: DeviceId, msg: Control) {
        let node = self.clone();
        tokio::spawn(async move {
            if let Err(e) = node.send_to(&device_id, &msg).await {
                log::debug!("could not bring {device_id} up to date: {e:#}");
            }
        });
    }

    /// Remove a device that left, and remember it for members that are away.
    fn on_departed(&self, key: &[u8; 32]) -> Result<()> {
        self.store.record_departed(key)?;
        if self.trust.is_pinned(key) {
            let id = crate::identity::device_id_for(key);
            log::info!("{id} left the group");
            self.remove_device(&id)?;
            self.emit(SyncEvent::DevicesChanged);
        }
        Ok(())
    }

    /// Show a request another member is handling. The user answers it like one
    /// made to us, and the answer goes back to that member.
    fn on_relayed_request(self: &Arc<Self>, from: &str, request: PendingRequest) {
        let Some(key) = parse_hex_key(&request.public_key) else {
            return;
        };
        if self.trust.is_pinned(&key)
            || key == self.identity.public_key()
            || self
                .pending
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .contains_key(&key)
            // Refused moments ago, and this was sent before that got around.
            || self
                .store
                .is_blocked(&key, clipboard::now_millis())
                .unwrap_or(false)
        {
            return;
        }
        let entry = (request.clone(), from.to_string());
        let before = self
            .relayed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key, entry.clone());
        // Repeated whenever we reconnect.
        if before.as_ref() == Some(&entry) {
            return;
        }
        log::info!("{from} passed on a join request from {}", request.name);
        self.emit(SyncEvent::PairingRequested {
            public_key: request.public_key,
            device_id: crate::identity::device_id_for(&key),
            name: request.name,
            platform: request.platform,
            addr: request.ip,
            fingerprint: request.fingerprint.clone(),
            member: false,
        });

        // The member says when it is over, unless it vanishes too.
        let node = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(node.answer_time() + ANSWER_GRACE).await;
            node.end_relayed(&key, Some(&request.fingerprint), JoinOutcome::Expired);
        });
    }

    /// Take a relayed request down, if it is still up. With `fingerprint`, only
    /// the one showing those words.
    fn end_relayed(
        &self,
        key: &[u8; 32],
        fingerprint: Option<&str>,
        outcome: JoinOutcome,
    ) -> Option<PendingRequest> {
        let ended = {
            let mut relayed = self.relayed.lock().unwrap_or_else(|e| e.into_inner());
            let current = &relayed.get(key)?.0.fingerprint;
            if fingerprint.is_some_and(|words| words != current) {
                return None;
            }
            relayed.remove(key).map(|(request, _)| request)
        };
        self.emit(SyncEvent::PairingResolved {
            device_id: crate::identity::device_id_for(key),
            outcome,
        });
        ended
    }

    /// Tell a device we just let in who else is in the group.
    ///
    /// The rest of the group trusts it now (see the announcement in
    /// [`Node::resolve_pairing`]), and this makes that mutual. Without it the
    /// new device trusted only us, refused everyone else's connections, and
    /// sent its own clips to us alone.
    async fn introduce_group_to(self: &Arc<Self>, attempt: &JoinAttempt) {
        // Discovery may not have reported it yet, but the pairing connection
        // came from the address it listens on.
        self.addrs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .entry(attempt.device_id.clone())
            .or_insert_with(|| vec![attempt.addr]);

        let devices = match self.store.devices() {
            Ok(devices) => devices,
            Err(e) => {
                log::warn!("could not list the group for {}: {e:#}", attempt.name);
                return;
            }
        };
        for device in devices.into_iter().filter(|d| d.id != attempt.device_id) {
            let msg = Control::PeerApproved {
                public_key: device.public_key,
                name: device.name,
                platform: device.platform,
                approved_at: device.last_seen,
            };
            if let Err(e) = self.send_to(&attempt.device_id, &msg).await {
                log::warn!("could not introduce the group to {}: {e:#}", attempt.name);
                return;
            }
        }
    }

    fn resolve_pairing(
        self: &Arc<Self>,
        attempt: &JoinAttempt,
        approved: bool,
        now: Millis,
    ) -> Result<()> {
        if approved {
            self.pin_device(
                &attempt.public_key,
                &attempt.name,
                attempt.platform,
                Some(attempt.addr.to_string()),
                now,
            )?;
            self.store.clear_request(&attempt.public_key)?;

            log::info!("approved {}", attempt.name);

            // Tell the rest of the group, so they trust it too and a device
            // that asked several of us at once stops asking: first approval
            // wins. Dialled if need be: a member we have not exchanged a clip
            // with yet has no connection open, and skipping it left the new
            // device a stranger there.
            let msg = Control::PeerApproved {
                public_key: hex_lower(&attempt.public_key),
                name: attempt.name.clone(),
                platform: attempt.platform,
                approved_at: now,
            };
            let others: Vec<DeviceId> = self
                .store
                .devices()?
                .into_iter()
                .map(|d| d.id)
                .filter(|id| *id != attempt.device_id)
                .collect();
            for id in others {
                let (node, msg) = (self.clone(), msg.clone());
                tokio::spawn(async move {
                    if let Err(e) = node.send_to(&id, &msg).await {
                        log::info!("could not tell {id} about the new device: {e:#}");
                    }
                });
            }
        } else {
            log::info!("denied {}", attempt.name);
            self.store.block(&attempt.public_key, now)?;
        }

        self.emit(SyncEvent::PairingResolved {
            device_id: attempt.device_id.clone(),
            outcome: if approved {
                JoinOutcome::Approved
            } else {
                JoinOutcome::Denied
            },
        });
        Ok(())
    }

    fn pin_device(
        &self,
        key: &[u8; 32],
        name: &str,
        platform: Platform,
        ip: Option<String>,
        now: Millis,
    ) -> Result<()> {
        // An approval landing while this device leaves must not follow it out.
        if self.is_stopped() {
            bail!("this device is leaving the group");
        }
        self.trust.pin(*key);
        self.store.upsert_device(
            &Device {
                id: crate::identity::device_id_for(key),
                name: name.to_string(),
                platform,
                ip,
                public_key: hex_lower(key),
                sync_on: true,
                online: true,
                last_seen: now,
            },
            key,
        )
    }

    // ---- discovery ----

    fn on_incompatible(&self, other: Incompatible) {
        let before = self
            .incompatible
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(other.device_id.clone(), other.clone());
        if before.as_ref() != Some(&other) {
            log::info!(
                "{} has {} version of Copycat and cannot connect",
                other.name,
                if other.newer { "a newer" } else { "an older" }
            );
            self.emit(SyncEvent::DevicesChanged);
        }
    }

    fn forget_incompatible(&self, device_id: &str) {
        let known = self
            .incompatible
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(device_id);
        if known.is_some() {
            self.emit(SyncEvent::DevicesChanged);
        }
    }

    fn on_peer_found(self: Arc<Self>, peer: Peer) {
        if self.is_stopped() {
            return;
        }
        // Updated since, if it could not connect before.
        self.forget_incompatible(&peer.device_id);
        // `Found` repeats with a growing address list, so this is an upsert and
        // the newest list wins. Only the first sighting is news for the UI.
        let first_sighting = self
            .addrs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(peer.device_id.clone(), peer.addrs.clone())
            .is_none();
        self.seen
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(peer.device_id.clone(), peer.clone());

        if first_sighting {
            log::info!(
                "found {} ({}) at {}, {}",
                peer.name,
                peer.device_id,
                peer.addr(),
                if self.trust.is_pinned(&peer.public_key) {
                    "trusted"
                } else {
                    "not trusted yet"
                }
            );
            self.emit(SyncEvent::PeerOnline {
                device_id: peer.device_id.clone(),
                name: peer.name.clone(),
                platform: peer.platform,
                addr: peer.addr().to_string(),
            });
        }

        if !self.trust.is_pinned(&peer.public_key) {
            if self.asks_to_join(&peer.device_id) {
                tokio::spawn(self.court(peer));
            }
            return;
        }

        self.remember_address(&peer.device_id, peer.addr());

        // Establish the connection now rather than on the first copy, so a clip
        // is not waiting on a handshake.
        if self.live_link(&peer.device_id).is_none() {
            tokio::spawn(async move {
                match self.transport.connect_any(&peer.addrs).await {
                    Ok(conn) => {
                        self.remember_link(peer.device_id.clone(), conn.clone());
                        self.catch_up(&peer.device_id);
                        self.serve_trusted(&peer.device_id, conn).await;
                    }
                    Err(e) => log::debug!("could not reach {}: {e:#}", peer.name),
                }
            });
        }
    }

    fn is_member(&self) -> bool {
        self.member.load(Ordering::Relaxed)
    }

    /// Ask again every device on the network we still do not trust.
    ///
    /// [`Node::court`] skips anyone already being asked or already answered,
    /// so this only retries the attempts that failed: most often an ask that
    /// reached a device not yet in the group, which can only refuse, and which
    /// may be in it now.
    fn reconcile(self: &Arc<Self>) {
        if self.is_stopped() {
            return;
        }
        let strangers: Vec<Peer> = self
            .seen
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .filter(|peer| !self.trust.is_pinned(&peer.public_key))
            .cloned()
            .collect();
        let removed = self
            .removed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone();
        let strangers: Vec<Peer> = strangers
            .into_iter()
            .filter(|peer| !removed.contains(&peer.device_id))
            .collect();
        for peer in strangers {
            if self.asks_to_join(&peer.device_id) {
                tokio::spawn(self.clone().court(peer));
            }
        }

        // And reconnect to trusted devices with no connection: one that
        // restarted is not reported by discovery again until it is lost
        // first, and until then nothing would dial it before the next copy.
        let unlinked: Vec<DeviceId> = match self.store.devices() {
            Ok(devices) => devices
                .into_iter()
                .filter(|d| d.ip.is_some() && self.live_link(&d.id).is_none())
                .map(|d| d.id)
                .collect(),
            Err(e) => {
                log::debug!("could not list devices to reconnect: {e:#}");
                return;
            }
        };
        for id in unlinked {
            let node = self.clone();
            tokio::spawn(async move {
                if let Err(e) = node.connection_to(&id).await {
                    log::debug!("could not reconnect to {id}: {e:#}");
                }
            });
        }
    }

    /// Whether this device should ask an unknown peer to approve it.
    ///
    /// A device joining the group always asks: the decision belongs to the
    /// devices already in it, and only they answer (see [`Node::serve_pairing`]).
    /// It asks one of them at a time (see [`Node::court`]). Two members that do not know each other yet
    /// (one was away when the other approved someone) need exactly one of
    /// them to ask, or both show a dialog for the other; comparing device ids
    /// picks the same one on both machines without any negotiation. A member
    /// that picks a joining device this way is refused, and the joining
    /// device asks it instead.
    fn asks_to_join(&self, peer: &str) -> bool {
        !self.is_member() || self.device_id().as_str() < peer
    }

    /// Ask an unknown peer to approve us, once at a time.
    ///
    /// The three words are shown here too: the user has to compare them against
    /// the other screen, so both sides must display before either approves.
    async fn court(self: Arc<Self>, peer: Peer) {
        if !self
            .courting
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(peer.device_id.clone())
        {
            return;
        }
        let release = || {
            self.courting
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&peer.device_id);
        };

        let joining = !self.is_member();
        let _turn = if joining {
            let turn = self.asking.lock().await;
            // Let in, or left unanswered, while waiting for this turn. Whoever
            // let us in introduces the others; one it could not is asked at the
            // next reconcile, as a member.
            if self.is_member() || self.unanswered.load(Ordering::Relaxed) {
                release();
                return;
            }
            Some(turn)
        } else {
            None
        };

        let result = self.request_join(&peer).await;
        self.end_outgoing(&peer.public_key);

        match result {
            Ok(JoinOutcome::Expired) if joining => {
                self.unanswered.store(true, Ordering::Relaxed);
                release();
            }
            Ok(JoinOutcome::Denied) if joining => {
                tokio::time::sleep(NEXT_MEMBER_AFTER).await;
            }
            // It vanished with the words on screen: an app being reopened, most
            // likely. Do not leave the user waiting for the next reconcile.
            Ok(JoinOutcome::Withdrawn) => {
                release();
                if joining {
                    tokio::spawn(self.clone().ask_soon());
                }
            }
            Ok(_) => {}
            // Released so a later `Found` — with more addresses — retries.
            Err(e) => {
                release();
                log::debug!("join request to {} failed: {e:#}", peer.name);
            }
        }
    }

    /// Ask to join again within seconds, after a member vanished mid-request.
    /// Boxed, since this and [`Node::court`] call each other.
    fn ask_soon(
        self: Arc<Self>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send>> {
        Box::pin(async move {
            for _ in 0..VANISHED_RETRIES {
                tokio::time::sleep(NEXT_MEMBER_AFTER).await;
                let busy = !self
                    .outgoing
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .is_empty();
                if busy || self.is_member() {
                    return;
                }
                self.reconcile();
            }
        })
    }

    /// Ask to join once more, after nobody answered or somebody refused.
    pub fn ask_again(self: &Arc<Self>) -> Result<()> {
        let _runtime = self.runtime.enter();
        if self.is_member()
            || !self
                .outgoing
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .is_empty()
        {
            return Ok(());
        }
        // Words rejected here block that device; asking on purpose lifts it.
        let seen: Vec<Peer> = self
            .seen
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .cloned()
            .collect();
        for peer in seen {
            self.store.clear_request(&peer.public_key)?;
        }
        self.unanswered.store(false, Ordering::Relaxed);
        self.courting
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.reconcile();
        Ok(())
    }

    async fn request_join(&self, peer: &Peer) -> Result<JoinOutcome> {
        if self
            .store
            .is_blocked(&peer.public_key, clipboard::now_millis())?
        {
            bail!("{} was denied recently and is still blocked", peer.name);
        }

        let conn = self.transport.connect_any_for_pairing(&peer.addrs).await?;
        // A pairing dial accepts any key. The one that answered must be the one
        // discovery announced, because that is the one we would pin.
        if peer_key(&conn)? != peer.public_key {
            bail!("another device answered at {}'s address", peer.name);
        }

        self.exchanges_started.take()?;
        let joining = !self.is_member();
        let offered = offer_join(
            &conn,
            &self.identity.public_key(),
            &self.config.device_name,
            Platform::current(),
            !joining,
        )
        .await;
        let fingerprint = match offered {
            Ok(fingerprint) => fingerprint,
            Err(_) if close_code(&conn) == Some(CLOSE_REFUSED) => {
                self.emit(SyncEvent::PairingResolved {
                    device_id: peer.device_id.clone(),
                    outcome: JoinOutcome::Denied,
                });
                return Ok(JoinOutcome::Denied);
            }
            Err(e) => return Err(e),
        };

        let (confirm_tx, confirm_rx) = oneshot::channel();
        self.outgoing
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(
                peer.public_key,
                (
                    OutgoingRequest {
                        public_key: hex_lower(&peer.public_key),
                        device_id: peer.device_id.clone(),
                        name: peer.name.clone(),
                        fingerprint: fingerprint.clone(),
                        confirmed: false,
                        joining,
                    },
                    Some(confirm_tx),
                ),
            );

        // Only now, with the words known on both sides. Emitting before the
        // dial would show "Waiting for approval" for a device we never reached,
        // and the first address mDNS offers is often one that cannot be dialled.
        self.emit(SyncEvent::AwaitingApproval {
            public_key: hex_lower(&peer.public_key),
            device_id: peer.device_id.clone(),
            name: peer.name.clone(),
            platform: peer.platform,
            fingerprint,
            joining,
        });

        let result = self.finish_join(peer, &conn, confirm_rx).await;
        // Whatever the outcome, the other side is waiting on this connection.
        conn.close(0u32.into(), b"pairing over");
        self.end_outgoing(&peer.public_key);

        let outcome = match result {
            // Trusted meanwhile through another member, which ends this ask in
            // one of several ways, all of them fine.
            _ if self.trust.is_pinned(&peer.public_key) => JoinOutcome::Approved,
            Ok(outcome) => outcome,
            Err(e) => {
                log::info!("the join request to {} broke off: {e:#}", peer.name);
                JoinOutcome::Withdrawn
            }
        };
        self.emit(SyncEvent::PairingResolved {
            device_id: peer.device_id.clone(),
            outcome,
        });
        Ok(outcome)
    }

    /// Wait for both users to confirm the words, then trust each other.
    ///
    /// The other side saying "approved" is only its word. Trusting it without
    /// this side's user would let any device on the network that worked out the
    /// group tag approve itself, and receive every clip from then on.
    async fn finish_join(
        &self,
        peer: &Peer,
        conn: &crate::quinn::Connection,
        confirm_rx: oneshot::Receiver<bool>,
    ) -> Result<JoinOutcome> {
        // Bounded: the other side answers within PAIRING_TIMEOUT or gives up,
        // and one that never does would otherwise hold this ask, and every
        // retry of it, forever.
        let both = async {
            let theirs = async {
                match receive_pairing(conn).await? {
                    Control::JoinResponse { approved } => Ok(approved),
                    other => bail!("expected a join response, got {other:?}"),
                }
            };
            tokio::pin!(theirs, confirm_rx);
            let (mut they_did, mut we_did) = (false, false);
            while !(they_did && we_did) {
                tokio::select! {
                    answer = &mut theirs, if !they_did => {
                        match answer {
                            Ok(true) => they_did = true,
                            Ok(false) => return Ok(JoinOutcome::Denied),
                            Err(_) if close_code(conn) == Some(CLOSE_EXPIRED) => {
                                return Ok(JoinOutcome::Expired);
                            }
                            Err(e) => return Err(e),
                        }
                    }
                    answer = &mut confirm_rx, if !we_did => match answer {
                        Ok(true) => we_did = true,
                        Ok(false) => {
                            log::info!("the words for {} were rejected here", peer.name);
                            // Blocking marks a recorded request, and only
                            // incoming ones are recorded otherwise.
                            let now = clipboard::now_millis();
                            self.store.record_request(
                                &peer.public_key,
                                &peer.name,
                                peer.platform,
                                &peer.addr().to_string(),
                                now,
                            )?;
                            self.store.block(&peer.public_key, now)?;
                            return Ok(JoinOutcome::Denied);
                        }
                        // Dropped: another member vouched for it.
                        Err(_) => return Ok(JoinOutcome::Withdrawn),
                    },
                    // Both users can still be reading, so watch for a hang-up.
                    _ = conn.closed() => {
                        if close_code(conn) == Some(CLOSE_EXPIRED) {
                            return Ok(JoinOutcome::Expired);
                        }
                        bail!("{} hung up", peer.name)
                    }
                }
            }
            anyhow::Ok(JoinOutcome::Approved)
        };
        let agreed = match tokio::time::timeout(self.answer_time() + ANSWER_GRACE, both).await {
            Ok(agreed) => agreed?,
            Err(_) => {
                log::info!("the words for {} were not confirmed in time", peer.name);
                JoinOutcome::Expired
            }
        };
        if agreed != JoinOutcome::Approved || self.trust.is_pinned(&peer.public_key) {
            return Ok(agreed);
        }

        send_on(conn, &Control::JoinConfirm).await?;
        match receive_promptly(conn).await? {
            Control::JoinDone => {}
            other => bail!("expected the end of pairing, got {other:?}"),
        }

        // They pinned us, so we pin them. Skipping this leaves our own outbound
        // verifier refusing the device that just let us in, and their trusted
        // connections arriving here as strangers.
        self.pin_device(
            &peer.public_key,
            &peer.name,
            peer.platform,
            Some(peer.addr().to_string()),
            clipboard::now_millis(),
        )?;
        // In the group now, so this device answers the next one to join.
        self.store.set_setting(SETTING_MEMBER, "1")?;
        self.member.store(true, Ordering::Relaxed);
        Ok(JoinOutcome::Approved)
    }

    /// Forget our own request to `key`. Dropping the sender wakes the ask.
    fn end_outgoing(&self, key: &[u8; 32]) {
        self.outgoing
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(key);
    }

    fn on_peer_lost(&self, device_id: &str) {
        log::info!("lost {device_id}");
        self.forget_incompatible(device_id);
        self.addrs
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(device_id);
        self.seen
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(device_id);
        // Its connection stays if it still works: discovery loses devices that
        // are merely quiet, and one that is gone has closed it or times out.
        self.courting
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(device_id);
        self.emit(SyncEvent::PeerOffline {
            device_id: device_id.to_string(),
        });
    }

    // ---- commands from the UI ----

    /// Confirm the words for a device: one asking to join, here or at another
    /// member, or one we asked.
    pub fn approve(self: &Arc<Self>, public_key: &[u8; 32]) -> Result<()> {
        self.answer_pairing(public_key, true)
    }

    /// Say the words do not match, or refuse. The key is blocked for ten minutes,
    /// on every device in the group if it asked to join.
    pub fn deny(self: &Arc<Self>, public_key: &[u8; 32]) -> Result<()> {
        self.answer_pairing(public_key, false)
    }

    fn answer_pairing(self: &Arc<Self>, public_key: &[u8; 32], approved: bool) -> Result<()> {
        let relayed = self
            .relayed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(public_key);
        if let Some((request, member)) = relayed {
            let node = self.clone();
            self.runtime
                .spawn(async move { node.answer_relayed(request, &member, approved).await });
            return Ok(());
        }

        let incoming = self
            .pending
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(public_key);
        let answer = match incoming {
            Some((_, answer)) => Some(answer),
            // Kept, unlike an incoming one: its card stays up until the other
            // side has answered too.
            None => self
                .outgoing
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get_mut(public_key)
                .and_then(|(request, answer)| {
                    request.confirmed = approved;
                    answer.take()
                }),
        };
        let answer =
            answer.context("no pending request for that device — it may have timed out")?;
        answer
            .send(approved)
            .map_err(|_| anyhow::anyhow!("the requesting device disconnected"))
    }

    /// Send the user's answer to the member handling the request.
    async fn answer_relayed(
        self: &Arc<Self>,
        request: PendingRequest,
        member: &str,
        approved: bool,
    ) {
        let answer = Control::JoinAnswer {
            public_key: request.public_key.clone(),
            fingerprint: request.fingerprint,
            approved,
        };
        let sent = self.send_to(member, &answer).await;
        if let Some(key) = parse_hex_key(&request.public_key) {
            self.emit(SyncEvent::PairingResolved {
                device_id: crate::identity::device_id_for(&key),
                outcome: match (&sent, approved) {
                    (Ok(()), true) => JoinOutcome::Answered,
                    (Ok(()), false) => JoinOutcome::Denied,
                    (Err(_), _) => JoinOutcome::Withdrawn,
                },
            });
        }
        if let Err(e) = sent {
            self.emit(SyncEvent::Problem {
                message: format!("the answer did not reach the group: {e:#}"),
            });
        }
    }

    /// Hang up on everyone, so they notice at once and not after a timeout. For
    /// a process about to exit; the node is of no use afterwards.
    pub fn hang_up(&self) {
        // Ends discovery too, so the others forget the address at once.
        self.stopped.send_replace(true);
        let endpoint = self.transport.endpoint();
        endpoint.close(0u32.into(), b"closing");
        // Long enough to get the packets out, short enough not to be felt.
        self.runtime
            .block_on(tokio::time::sleep(std::time::Duration::from_millis(250)));
    }

    /// The clipboard a phone app drives by hand, having no watcher thread: see
    /// the mobile [`clipboard::watch`].
    #[cfg(any(target_os = "android", target_os = "ios"))]
    pub fn phone_clipboard(&self) -> &ClipboardHandle {
        &self.clipboard
    }

    /// The local master switch. Nothing is sent or accepted while paused.
    pub fn set_paused(&self, paused: bool) -> Result<()> {
        *self.paused.lock().unwrap_or_else(|e| e.into_inner()) = paused;
        self.clipboard.update_settings(|s| s.paused = paused);
        self.store
            .set_setting("paused_all", if paused { "1" } else { "0" })
    }

    pub fn set_device_sync(&self, device_id: &str, on: bool) -> Result<()> {
        self.store.set_device_sync(device_id, on)
    }

    pub fn rename_device(&self, device_id: &str, name: &str) -> Result<()> {
        self.store.rename_device(device_id, name)
    }

    /// Forget a device. It must be approved again to come back.
    pub fn remove_device(&self, device_id: &str) -> Result<()> {
        if let Some(key) = self.store.pinned_key(device_id)? {
            self.trust.unpin(&key);
        }
        self.drop_link(device_id);
        // An earlier, answered ask would otherwise stop it ever being asked
        // again when it is next discovered.
        self.courting
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(device_id);
        self.removed
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(device_id.to_string());
        self.store.remove_device(device_id)
    }

    fn is_stopped(&self) -> bool {
        *self.stopped.borrow()
    }

    /// Whether this device is in its group, or still asking to be let in.
    pub fn is_joining(&self) -> bool {
        !self.is_member()
    }

    /// Leave the group for good: tell its devices, stop, and forget the code,
    /// the devices and this device's key. History stays.
    ///
    /// The key goes too because a device that was out of reach still trusts it.
    /// It would hang up on a join request from it, thinking it already in.
    ///
    /// Returns once everything the node ran has ended, so that the next one can
    /// have the port, which a firewall may allow by number.
    pub async fn leave(self: Arc<Self>) -> Result<()> {
        let devices = self.store.devices()?;
        self.stopped.send_replace(true);

        let farewells: Vec<_> = devices
            .into_iter()
            .map(|device| {
                let node = self.clone();
                tokio::spawn(tokio::time::timeout(FAREWELL_TIMEOUT, async move {
                    let conn = node.connection_to(&device.id).await?;
                    send_on(&conn, &Control::Leaving).await?;
                    conn.closed().await;
                    Ok::<_, anyhow::Error>(())
                }))
            })
            .collect();
        for farewell in farewells {
            if !matches!(farewell.await, Ok(Ok(Ok(())))) {
                log::info!("a device was not told that this one left; the others will tell it");
            }
        }

        let endpoint = self.transport.endpoint();
        endpoint.close(0u32.into(), b"left the group");
        let _ = tokio::time::timeout(FAREWELL_TIMEOUT, endpoint.wait_idle()).await;

        self.store.forget_group(
            &self.identity.public_key(),
            &[SETTING_GROUP_CODE, SETTING_MEMBER],
        )?;
        Identity::delete(&self.config.data_dir)?;
        log::info!("left the group");

        let port = self.transport.port()?;
        let node = Arc::downgrade(&self);
        drop(self);
        for _ in 0..100 {
            // QUIC lets go of its socket a moment after the node is gone.
            let free = || std::net::UdpSocket::bind((std::net::Ipv4Addr::UNSPECIFIED, port));
            if node.strong_count() == 0 && free().is_ok() {
                return Ok(());
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
        log::warn!("something still holds the old node; the next may get another port");
        Ok(())
    }

    pub fn set_retention(&self, retention: Retention) -> Result<()> {
        self.store.set_retention(retention)?;
        self.store
            .sweep_retention(retention, clipboard::now_millis())?;
        Ok(())
    }

    /// Drop this device's history. Other devices keep theirs.
    pub fn clear_history(&self) -> Result<usize> {
        let removed = self.store.clear_history()?;
        self.emit(SyncEvent::HistoryCleared { by: None });
        Ok(removed)
    }

    /// Drop history here and ask every trusted device to do the same.
    ///
    /// Bounded at "now", so a clip copied while the purge is in flight survives
    /// rather than being silently destroyed.
    pub async fn clear_history_everywhere(self: &Arc<Self>) -> Result<usize> {
        let before = clipboard::now_millis();
        let removed = self.store.clear_history_before(before)?;
        self.emit(SyncEvent::HistoryCleared { by: None });
        self.broadcast_clip(&Control::Purge { before }).await;
        Ok(removed)
    }

    /// Applications never to sync a copy from, by process name.
    pub fn set_excluded_apps(&self, apps: Vec<String>) -> Result<()> {
        let encoded = serde_json::to_string(&apps)?;
        self.clipboard.update_settings(|s| s.excluded_apps = apps);
        self.store.set_setting("excluded_apps", &encoded)
    }

    pub fn set_skip_sensitive(&self, skip: bool) -> Result<()> {
        self.clipboard.update_settings(|s| s.skip_sensitive = skip);
        self.store
            .set_setting("skip_sensitive", if skip { "1" } else { "0" })
    }

    /// Copy a stored clip back onto the clipboard.
    pub fn copy_from_history(&self, clip_id: &str) -> Result<()> {
        let clip = self
            .store
            .clip(clip_id)?
            .context("that clip is no longer in history")?;

        if clip.sensitive {
            bail!("that clip was concealed by its source application and was never stored");
        }
        let body = self
            .store
            .clip_body(clip_id)?
            .context("that clip has no stored body")?;
        let text = String::from_utf8(body).context("that clip is not text")?;
        self.clipboard.apply(text)
    }

    /// A full snapshot for the UI.
    pub fn state(&self, filter: Filter) -> Result<AppState> {
        let mut devices = self.store.devices()?;
        for device in &mut devices {
            // Connected, not merely seen by discovery, which goes on listing a
            // device for minutes after it was switched off.
            device.online = self.live_link(&device.id).is_some();
        }

        let settings = self.clipboard.settings();

        Ok(AppState {
            this_device: Device {
                id: self.device_id(),
                name: self.config.device_name.clone(),
                platform: Platform::current(),
                ip: None,
                public_key: hex_lower(&self.identity.public_key()),
                sync_on: true,
                online: true,
                last_seen: clipboard::now_millis(),
            },
            devices,
            paused_all: *self.paused.lock().unwrap_or_else(|e| e.into_inner()),
            pending_requests: self
                .pending
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .values()
                .map(|(request, _)| request.clone())
                .chain(
                    self.relayed
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .values()
                        .map(|(request, _)| request.clone()),
                )
                .collect(),
            outgoing_requests: self
                .outgoing
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .values()
                .map(|(request, _)| request.clone())
                .collect(),
            history: self.store.history(filter, HISTORY_PAGE)?,
            filter,
            retention: self.store.retention()?,
            skip_sensitive: settings.skip_sensitive,
            excluded_apps: settings.excluded_apps,
            ios_send_on_open: true,
            group_code: Some(self.config.group_code.clone()),
            incompatible: self
                .incompatible
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .values()
                .cloned()
                .collect(),
        })
    }

    /// This device's key fingerprint, for the Settings card.
    pub fn key_fingerprint(&self) -> String {
        crate::fingerprint::key_groups(&self.identity.public_key())
    }

    fn emit(&self, event: SyncEvent) {
        // An error means nobody is subscribed, which is fine.
        let _ = self.events.send(event);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    /// A node on loopback with its own data dir. `run` is never called, so
    /// there is no mDNS: peers are introduced by hand with [`introduce`].
    fn node(name: &str) -> Arc<Node> {
        node_with(name, false)
    }

    /// A node on its first start in a group other devices already use.
    fn joiner(name: &str) -> Arc<Node> {
        node_with(name, true)
    }

    fn node_with(name: &str, joining: bool) -> Arc<Node> {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        // Tests run in parallel and reuse names, so the time alone can repeat.
        static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let data_dir = std::env::temp_dir().join(format!(
            "copycat-sync-{name}-{}-{nanos}-{n}",
            std::process::id()
        ));
        let node = Node::new(NodeConfig {
            data_dir,
            device_name: name.into(),
            group_code: "4827".into(),
            port: 0,
            joining,
        })
        .unwrap();
        tokio::spawn(node.clone().accept_loop());
        node
    }

    /// What approval and discovery would have done: each trusts the other and
    /// knows where to reach it.
    fn introduce(a: &Node, b: &Node) {
        for (from, to) in [(a, b), (b, a)] {
            from.pin_device(&to.identity.public_key(), "peer", Platform::Linux, None, 0)
                .unwrap();
            let addr =
                std::net::SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, to.port().unwrap()));
            from.addrs
                .lock()
                .unwrap()
                .insert(to.device_id(), vec![addr]);
        }
    }

    /// `node` as discovery would report it to another device on loopback.
    fn as_peer(node: &Node) -> Peer {
        Peer {
            device_id: node.device_id(),
            name: node.config.device_name.clone(),
            platform: Platform::Linux,
            addrs: vec![std::net::SocketAddr::from((
                std::net::Ipv4Addr::LOCALHOST,
                node.port().unwrap(),
            ))],
            public_key: node.identity.public_key(),
        }
    }

    async fn eventually(what: &str, check: impl Fn() -> bool) {
        for _ in 0..100 {
            if check() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("timed out waiting for {what}");
    }

    /// Sending with no connection held dials one, and the peer adopts it as its
    /// link. Whatever the peer then sends back over it must be read.
    #[tokio::test]
    async fn a_peer_can_answer_over_a_connection_we_dialled_to_send() {
        let (a, b) = (node("a"), node("b"));
        introduce(&a, &b);
        let mut events = a.subscribe();

        a.send_to(&b.device_id(), &Control::Ping).await.unwrap();
        eventually("b to adopt the connection", || {
            b.live_link(&a.device_id()).is_some()
        })
        .await;

        b.send_to(&a.device_id(), &Control::Purge { before: 0 })
            .await
            .unwrap();

        let heard = tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                if let Ok(SyncEvent::HistoryCleared { by }) = events.recv().await {
                    return by;
                }
            }
        })
        .await;
        assert_eq!(
            heard.ok().flatten(),
            Some(b.device_id()),
            "b's message was sent into a connection a never reads"
        );
    }

    /// Two connections to one peer can overlap — both sides dial at once, or
    /// a redial races an old one closing. The old one ending must not take the
    /// newer link with it.
    #[tokio::test]
    async fn an_old_connection_closing_keeps_the_newer_link() {
        let (a, b) = (node("a"), node("b"));
        introduce(&a, &b);
        let addr = std::net::SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, b.port().unwrap()));

        let old = a.transport.connect(addr).await.unwrap();
        let new = a.transport.connect(addr).await.unwrap();
        a.remember_link(b.device_id(), new.clone());

        old.close(0u32.into(), b"replaced");
        a.serve_trusted(&b.device_id(), old).await;

        assert_eq!(
            a.live_link(&b.device_id()).map(|c| c.stable_id()),
            Some(new.stable_id()),
        );
    }

    /// The device that is new to the group asks, whichever device id sorts
    /// first. Asking the other way round put the dialog on the joining device.
    #[tokio::test]
    async fn the_joining_device_is_the_one_that_asks() {
        // Ids are random. The case that went wrong is the member's sorting
        // first, so make sure that is the one tested. Both are drawn again: a
        // member with a very high id would take thousands of tries to beat.
        let (member, new) = loop {
            let (member, new) = (node("member"), joiner("new"));
            if member.device_id() < new.device_id() {
                break (member, new);
            }
        };

        // The member may still try the other way, as it would with another
        // member it does not know, and is refused (the next test).
        assert!(new.asks_to_join(&member.device_id()));
    }

    /// Two members that do not know each other (one was offline when the
    /// other approved someone) still need exactly one of them to ask.
    #[tokio::test]
    async fn between_two_members_exactly_one_asks() {
        let (a, b) = (node("a"), node("b"));
        assert_ne!(
            a.asks_to_join(&b.device_id()),
            b.asks_to_join(&a.device_id())
        );
    }

    /// A device that is not in the group yet has nobody's trust to give, so a
    /// join request sent to it is refused without asking anyone.
    #[tokio::test]
    async fn a_joining_device_answers_no_join_requests() {
        let (member, new) = (node("member"), joiner("new"));
        let mut events = new.subscribe();

        let asked =
            tokio::time::timeout(Duration::from_secs(3), member.request_join(&as_peer(&new)))
                .await
                .expect("the refusal should be prompt");
        assert!(asked.is_err(), "a joining device answered a join request");

        while let Ok(event) = events.try_recv() {
            assert!(
                !matches!(event, SyncEvent::PairingRequested { .. }),
                "the joining device was asked to approve"
            );
        }
    }

    /// Once approved, the new device is a member: it answers the next device
    /// to join, including after a restart.
    #[tokio::test]
    async fn approval_makes_the_joining_device_a_member() {
        let (member, new) = (node("member"), joiner("new"));
        join_through(&member, &new).await;

        assert!(new.is_member(), "still refusing join requests");
        assert_eq!(
            new.store.get_setting(SETTING_MEMBER).unwrap().as_deref(),
            Some("1"),
            "membership is lost on restart"
        );
    }

    /// `asker` asks `answerer`, up to both screens showing words.
    async fn ask(asker: &Arc<Node>, answerer: &Arc<Node>) -> Asked {
        let (mut here, mut there) = (asker.subscribe(), answerer.subscribe());
        let asking = tokio::spawn({
            let (asker, answerer) = (asker.clone(), as_peer(answerer));
            async move { asker.request_join(&answerer).await }
        });
        let words = tokio::time::timeout(Duration::from_secs(3), async {
            let asker_words = loop {
                if let Ok(SyncEvent::AwaitingApproval { fingerprint, .. }) = here.recv().await {
                    break fingerprint;
                }
            };
            let answerer_words = loop {
                if let Ok(SyncEvent::PairingRequested { fingerprint, .. }) = there.recv().await {
                    break fingerprint;
                }
            };
            (asker_words, answerer_words)
        })
        .await
        .expect("the words never showed on both screens");
        Asked { asking, words }
    }

    struct Asked {
        asking: tokio::task::JoinHandle<Result<JoinOutcome>>,
        words: (String, String),
    }

    /// Have `new` join through `approver`, both users confirming. Returns once
    /// each trusts the other.
    async fn join_through(approver: &Arc<Node>, new: &Arc<Node>) {
        let asked = ask(new, approver).await;
        assert_eq!(asked.words.0, asked.words.1, "the screens disagree");
        approver.approve(&new.identity.public_key()).unwrap();
        new.approve(&approver.identity.public_key()).unwrap();
        asked.asking.await.unwrap().unwrap();
    }

    fn trusts(a: &Node, b: &Node) -> bool {
        a.trust.is_pinned(&b.identity.public_key())
    }

    /// Whichever user confirms first, nothing is trusted until the other has.
    #[tokio::test]
    async fn neither_side_trusts_the_other_until_both_confirm() {
        for asker_first in [true, false] {
            let (member, new) = (node("member"), joiner("new"));
            let asked = ask(&new, &member).await;
            let confirm = |asker: bool| {
                if asker {
                    new.approve(&member.identity.public_key()).unwrap();
                } else {
                    member.approve(&new.identity.public_key()).unwrap();
                }
            };

            confirm(asker_first);
            tokio::time::sleep(Duration::from_millis(300)).await;
            assert!(!trusts(&member, &new), "the member trusted too early");
            assert!(!trusts(&new, &member), "the new device trusted too early");

            confirm(!asker_first);
            asked.asking.await.unwrap().unwrap();
            assert!(trusts(&member, &new) && trusts(&new, &member));
        }
    }

    /// The asking user sees different words and says so, after the other user
    /// already approved.
    #[tokio::test]
    async fn rejecting_the_words_on_the_asking_side_ends_it_for_both() {
        let (member, new) = (node("member"), joiner("new"));
        let asked = ask(&new, &member).await;

        member.approve(&new.identity.public_key()).unwrap();
        new.deny(&member.identity.public_key()).unwrap();
        asked.asking.await.unwrap().unwrap();
        tokio::time::sleep(Duration::from_millis(300)).await;

        assert!(!trusts(&member, &new) && !trusts(&new, &member));
        assert!(!new.is_member());
        assert!(
            new.request_join(&as_peer(&member)).await.is_err(),
            "asked a device again right after rejecting its words"
        );
    }

    /// A dialog for a device that hung up must not stay open to be approved.
    #[tokio::test]
    async fn hanging_up_takes_the_dialog_down() {
        let (member, new) = (node("member"), joiner("new"));
        let _asked = ask(&new, &member).await;
        assert_eq!(member.state(Filter::All).unwrap().pending_requests.len(), 1);

        new.deny(&member.identity.public_key()).unwrap();
        eventually("the dialog to close", || {
            member
                .state(Filter::All)
                .unwrap()
                .pending_requests
                .is_empty()
        })
        .await;
    }

    /// A device announced under one key but answering with another is not the
    /// device the user would be trusting.
    #[tokio::test]
    async fn asking_refuses_a_device_that_answers_with_another_key() {
        let (new, member, other) = (joiner("new"), node("member"), node("other"));
        let mut peer = as_peer(&member);
        peer.addrs = as_peer(&other).addrs;
        assert!(new.request_join(&peer).await.is_err());
        assert!(new.outgoing.lock().unwrap().is_empty());
    }

    /// Hanging up and retrying until the words match must run out of tries.
    #[tokio::test]
    async fn pairing_attempts_are_limited() {
        let member = node("member");
        let mut refused = 0;
        for _ in 0..EXCHANGES_PER_MINUTE + 3 {
            let stranger = Identity::load_or_create(&joiner("stranger").config.data_dir).unwrap();
            let transport = Transport::bind(&stranger, Arc::new(TrustStore::default()), 0).unwrap();
            let conn = transport
                .connect_any_for_pairing(&as_peer(&member).addrs)
                .await
                .unwrap();
            let key = stranger.public_key();
            let words = offer_join(&conn, &key, "x", Platform::Linux, false).await;
            refused += words.is_err() as usize;
        }
        assert_eq!(refused, 3);
    }

    /// Three devices: `host` and `other` in the group, `new` asking `host`.
    /// Returns once `other` shows the request too.
    async fn ask_a_group() -> (Arc<Node>, Arc<Node>, Arc<Node>, Asked) {
        let (host, other, new) = (node("host"), node("other"), joiner("new"));
        introduce(&host, &other);
        let asked = ask(&new, &host).await;
        eventually("the request to reach the other member", || {
            requests(&other).len() == 1
        })
        .await;
        (host, other, new, asked)
    }

    fn requests(node: &Node) -> Vec<PendingRequest> {
        node.state(Filter::All).unwrap().pending_requests
    }

    fn is_blocked(node: &Node, device: &Node) -> bool {
        node.store
            .is_blocked(&device.identity.public_key(), clipboard::now_millis())
            .unwrap()
    }

    /// One set of words, whichever screen the user looks at, and one answer.
    #[tokio::test]
    async fn any_member_can_approve_and_all_show_the_same_words() {
        let (host, other, new, asked) = ask_a_group().await;
        assert_eq!(requests(&other)[0].fingerprint, asked.words.0);
        assert_eq!(requests(&host)[0].fingerprint, asked.words.0);

        other.approve(&new.identity.public_key()).unwrap();
        eventually("the host to close its dialog", || {
            requests(&host).is_empty()
        })
        .await;
        assert!(requests(&other).is_empty());
        assert!(!trusts(&host, &new), "trusted before the new device agreed");

        new.approve(&host.identity.public_key()).unwrap();
        assert_eq!(asked.asking.await.unwrap().unwrap(), JoinOutcome::Approved);
        eventually("everyone to trust everyone", || {
            [&host, &other]
                .iter()
                .all(|m| trusts(m, &new) && trusts(&new, m))
        })
        .await;
    }

    /// Refusing used to count on one device only, and another one approving
    /// later still let the device into the whole group.
    #[tokio::test]
    async fn any_member_can_refuse_for_the_whole_group() {
        for refused_by_host in [true, false] {
            let (host, other, new, asked) = ask_a_group().await;
            let member = if refused_by_host { &host } else { &other };
            member.deny(&new.identity.public_key()).unwrap();

            assert_eq!(asked.asking.await.unwrap().unwrap(), JoinOutcome::Denied);
            eventually("every dialog to close and the device to be blocked", || {
                [&host, &other]
                    .iter()
                    .all(|m| requests(m).is_empty() && is_blocked(m, &new))
            })
            .await;
            assert_eq!(
                new.request_join(&as_peer(&other)).await.unwrap(),
                JoinOutcome::Denied,
                "the next member put the request up again"
            );
        }
    }

    /// An answer to words that are no longer on screen decides nothing.
    #[tokio::test]
    async fn an_answer_to_an_earlier_exchange_is_ignored() {
        let (host, other, new, _asked) = ask_a_group().await;
        let conn = host.connection_to(&other.device_id()).await.unwrap();
        let stale = Control::JoinAnswer {
            public_key: hex_lower(&new.identity.public_key()),
            fingerprint: "red · fox · 1".into(),
            approved: true,
        };
        host.handle_trusted(&other.device_id(), &conn, stale)
            .await
            .unwrap();
        assert_eq!(requests(&host).len(), 1, "a stale answer was accepted");
    }

    /// Nobody looking is not a no. It used to block the device for ten minutes.
    #[tokio::test]
    async fn a_request_nobody_answers_expires_without_blocking() {
        let (host, other, new) = (node("host"), node("other"), joiner("new"));
        introduce(&host, &other);
        *host.answer_within.lock().unwrap() = Duration::from_secs(1);
        let asked = ask(&new, &host).await;

        assert_eq!(asked.asking.await.unwrap().unwrap(), JoinOutcome::Expired);
        eventually("the dialogs to close", || {
            requests(&host).is_empty() && requests(&other).is_empty()
        })
        .await;
        assert!(!is_blocked(&host, &new) && !is_blocked(&other, &new));
        ask(&new, &host).await;
    }

    /// The phone's app was closed when the request came in, or restarts while
    /// it waits: the request must be there once it is back.
    #[tokio::test]
    async fn a_member_that_connects_later_gets_the_waiting_request() {
        let (host, other, new) = (node("host"), node("other"), joiner("new"));
        introduce(&host, &other);
        // The host has no way to reach it yet.
        host.addrs.lock().unwrap().clear();
        let asked = ask(&new, &host).await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        assert!(requests(&other).is_empty());

        other
            .send_to(&host.device_id(), &Control::Ping)
            .await
            .unwrap();
        eventually("the waiting request to arrive", || {
            requests(&other).len() == 1
        })
        .await;
        assert_eq!(requests(&other)[0].fingerprint, asked.words.0);
    }

    /// Leaving removes the device everywhere, keeps its history, and frees the
    /// port for the group it joins next.
    #[tokio::test]
    async fn leaving_a_group_forgets_it_on_both_sides() {
        let (a, b) = (node("a"), node("b"));
        introduce(&a, &b);
        let running = tokio::spawn(a.clone().run());
        a.on_local_clip(LocalClip::of(
            "kept".into(),
            clipboard::hash_of(b"kept"),
            false,
        ))
        .await
        .unwrap();
        let (dir, old_id) = (a.config.data_dir.clone(), a.device_id());
        let port = a.port().unwrap();
        let node = Arc::downgrade(&a);

        a.leave().await.unwrap();

        assert_eq!(node.strong_count(), 0, "something of the old node lives on");
        running.await.unwrap().unwrap();
        assert!(b.store.devices().unwrap().is_empty());
        assert!(b.trust.is_empty(), "still trusted after it left");
        assert_eq!(saved_group_code(&dir).unwrap(), None);

        let next = Node::new(NodeConfig {
            data_dir: dir,
            device_name: "a".into(),
            group_code: "1111".into(),
            port,
            joining: true,
        })
        .unwrap();
        assert_eq!(next.port().unwrap(), port, "the port was not free");
        assert!(next.is_joining() && next.trust.is_empty());
        assert_ne!(next.device_id(), old_id);
        assert_eq!(next.state(Filter::All).unwrap().history.len(), 1);
    }

    /// Stores update devices on different days. Until the other one catches up,
    /// the user is told, instead of seeing it offline for no reason.
    #[tokio::test]
    async fn a_device_with_another_version_is_reported_until_updated() {
        let (a, b) = (node("a"), node("b"));
        a.on_incompatible(Incompatible {
            device_id: b.device_id(),
            name: "b".into(),
            newer: true,
        });
        assert_eq!(a.state(Filter::All).unwrap().incompatible.len(), 1);
        a.clone().on_peer_found(as_peer(&b));
        assert!(a.state(Filter::All).unwrap().incompatible.is_empty());
    }

    /// Quitting showed the device as online for up to two minutes more, until
    /// discovery forgot it.
    #[tokio::test]
    async fn a_device_that_quits_is_offline_at_once() {
        let (a, b) = (node("a"), node("b"));
        introduce(&a, &b);
        let b_is_online = || a.state(Filter::All).unwrap().devices[0].online;
        assert!(!b_is_online(), "online without a connection");
        a.send_to(&b.device_id(), &Control::Ping).await.unwrap();
        assert!(b_is_online());

        let mut events = a.subscribe();
        let quitting = b.clone();
        tokio::task::spawn_blocking(move || quitting.hang_up())
            .await
            .unwrap();
        eventually("b to show as offline", || !b_is_online()).await;
        let told = tokio::time::timeout(Duration::from_secs(1), async {
            while !matches!(events.recv().await, Ok(SyncEvent::DevicesChanged)) {}
        });
        assert!(told.await.is_ok(), "the UI was not told");
    }

    /// Switched off while another device left: it must not keep the dead entry,
    /// nor bring it back by introducing it to anyone.
    #[tokio::test]
    async fn a_device_that_was_away_hears_who_left() {
        let (leaver, member, away) = (node("leaver"), node("member"), node("away"));
        introduce(&leaver, &member);
        introduce(&member, &away);
        // `away` knows the leaver, which cannot reach it. Neither can `member`.
        let gone = leaver.identity.public_key();
        away.pin_device(&gone, "leaver", Platform::Linux, None, 0)
            .unwrap();
        member.addrs.lock().unwrap().remove(&away.device_id());

        leaver.leave().await.unwrap();
        assert!(!member.trust.is_pinned(&gone));
        assert!(away.trust.is_pinned(&gone), "the test reached it after all");

        away.send_to(&member.device_id(), &Control::Ping)
            .await
            .unwrap();
        eventually("the device that was away to hear it", || {
            !away.trust.is_pinned(&gone)
        })
        .await;
        assert_eq!(away.store.devices().unwrap().len(), 1);

        // An introduction from someone who has not heard yet changes nothing.
        let conn = away.connection_to(&member.device_id()).await.unwrap();
        let stale = Control::PeerApproved {
            public_key: hex_lower(&gone),
            name: "leaver".into(),
            platform: Platform::Linux,
            approved_at: 0,
        };
        away.handle_trusted(&member.device_id(), &conn, stale)
            .await
            .unwrap();
        assert!(!away.trust.is_pinned(&gone), "the dead entry came back");
    }

    /// Two devices, and the other one was off: nobody else can tell it. Coming
    /// back must still replace the old entry instead of adding a second one.
    #[tokio::test]
    async fn coming_back_clears_the_old_entry() {
        let (leaver, other) = (node("leaver"), node("other"));
        let old = leaver.identity.public_key();
        other
            .pin_device(&old, "leaver", Platform::Linux, None, 0)
            .unwrap();
        let dir = leaver.config.data_dir.clone();
        leaver.leave().await.unwrap();

        let back = Node::new(NodeConfig {
            data_dir: dir,
            device_name: "leaver".into(),
            group_code: "4827".into(),
            port: 0,
            joining: true,
        })
        .unwrap();
        tokio::spawn(back.clone().accept_loop());
        introduce(&back, &other);
        back.send_to(&other.device_id(), &Control::Ping)
            .await
            .unwrap();
        eventually("the old entry to go", || !other.trust.is_pinned(&old)).await;
        assert!(trusts(&other, &back));
    }

    /// A wrong code, corrected while waiting: nothing to say goodbye to, but
    /// the request on the other screens must go.
    #[tokio::test]
    async fn leaving_while_asking_to_join_takes_the_request_back() {
        let (host, new) = (node("host"), joiner("new"));
        let asked = ask(&new, &host).await;
        new.leave().await.unwrap();
        eventually("the request to close", || requests(&host).is_empty()).await;
        assert!(!matches!(
            asked.asking.await.unwrap(),
            Ok(JoinOutcome::Approved)
        ));
    }

    /// With several members around, the user sees one card, not one each.
    #[tokio::test]
    async fn a_joining_device_asks_one_member_at_a_time() {
        let (a, b, new) = (node("a"), node("b"), joiner("new"));
        introduce(&a, &b);
        for member in [&a, &b] {
            new.clone().on_peer_found(as_peer(member));
        }
        eventually("the first ask", || !new.outgoing.lock().unwrap().is_empty()).await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        let outgoing = new.state(Filter::All).unwrap().outgoing_requests;
        assert_eq!(outgoing.len(), 1);
        assert!(outgoing[0].joining);
        assert!(requests(&a).len() == 1 && requests(&b).len() == 1);
        assert_eq!(requests(&a)[0].fingerprint, requests(&b)[0].fingerprint);
    }

    /// The member being asked closes (an Android app restarting, say): the new
    /// device moves on to the next one within seconds.
    #[tokio::test]
    async fn the_request_moves_on_when_the_member_vanishes() {
        let (a, b, new) = (node("a"), node("b"), joiner("new"));
        for member in [&a, &b] {
            new.clone().on_peer_found(as_peer(member));
        }
        eventually("the first ask", || {
            requests(&a).len() + requests(&b).len() == 1
        })
        .await;
        let (first, second) = if requests(&a).len() == 1 {
            (&a, &b)
        } else {
            (&b, &a)
        };
        first.transport.endpoint().close(0u32.into(), b"closing");
        eventually("the other member to be asked", || {
            requests(second).len() == 1
        })
        .await;
    }

    /// The same with only one member: it is asked again once it is back.
    #[tokio::test]
    async fn a_member_that_drops_the_request_is_asked_again() {
        let (member, new) = (node("member"), joiner("new"));
        new.clone().on_peer_found(as_peer(&member));
        new.seen
            .lock()
            .unwrap()
            .insert(member.device_id(), as_peer(&member));
        eventually("the first ask", || requests(&member).len() == 1).await;
        let words = requests(&member)[0].fingerprint.clone();

        // What a restart does to the connection, with the node still there.
        let key = member.identity.public_key();
        let hung_up = new.outgoing.lock().unwrap().remove(&key);
        drop(hung_up);
        tokio::time::sleep(Duration::from_secs(3)).await;
        eventually("the second ask", || {
            requests(&member)
                .first()
                .is_some_and(|r| r.fingerprint != words)
        })
        .await;
    }

    /// Left unanswered, a joining device waits for the user to ask again.
    #[tokio::test]
    async fn an_unanswered_device_asks_again_only_when_told_to() {
        let (member, new) = (node("member"), joiner("new"));
        *member.answer_within.lock().unwrap() = Duration::from_millis(500);
        new.clone().on_peer_found(as_peer(&member));
        eventually("the request to run out", || {
            new.unanswered.load(Ordering::Relaxed)
        })
        .await;
        new.reconcile();
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert!(
            requests(&member).is_empty(),
            "asked on without being told to"
        );

        new.ask_again().unwrap();
        eventually("the new ask", || requests(&member).len() == 1).await;
    }

    /// The bug from the three-device test: a phone that had just joined
    /// approved the next device, held no connection to the desktop yet, and
    /// the announcement was skipped. The desktop never trusted the new device.
    #[tokio::test]
    async fn an_approval_reaches_members_with_no_connection_open() {
        let (approver, other, new) = (node("approver"), node("other"), joiner("new"));
        introduce(&approver, &other);
        assert!(approver.live_link(&other.device_id()).is_none());

        join_through(&approver, &new).await;

        let key = new.identity.public_key();
        eventually("the other member to trust the new device", || {
            other.trust.is_pinned(&key)
        })
        .await;
    }

    /// The new device must trust the rest of the group too, or it refuses
    /// their connections and sends its clips to its approver alone.
    #[tokio::test]
    async fn the_new_device_learns_the_rest_of_the_group() {
        let (approver, other, new) = (node("approver"), node("other"), joiner("new"));
        introduce(&approver, &other);

        join_through(&approver, &new).await;

        let key = other.identity.public_key();
        eventually("the new device to trust the other member", || {
            new.trust.is_pinned(&key)
        })
        .await;
        assert!(
            new.store
                .devices()
                .unwrap()
                .iter()
                .any(|d| d.id == other.device_id()),
            "the other member is missing from the new device's list"
        );
    }

    /// Announcements repeat (every approver sends one), and one about a device
    /// already trusted here must not undo what the user set for it.
    #[tokio::test]
    async fn an_announcement_keeps_what_the_user_set() {
        let (a, b, c) = (node("a"), node("b"), node("c"));
        introduce(&a, &b);
        introduce(&b, &c);
        b.rename_device(&c.device_id(), "Kitchen tablet").unwrap();
        b.set_device_sync(&c.device_id(), false).unwrap();

        let conn = b.connection_to(&a.device_id()).await.unwrap();
        let announcement = Control::PeerApproved {
            public_key: hex_lower(&c.identity.public_key()),
            name: "c".into(),
            platform: Platform::Linux,
            approved_at: 0,
        };
        b.handle_trusted(&a.device_id(), &conn, announcement)
            .await
            .unwrap();

        let device = b
            .store
            .devices()
            .unwrap()
            .into_iter()
            .find(|d| d.id == c.device_id())
            .unwrap();
        assert_eq!(device.name, "Kitchen tablet");
        assert!(!device.sync_on, "the sync switch was turned back on");
    }

    /// The other half of the bug: the desktop asked the new device while it
    /// was not in the group yet, was refused, and never asked again. Once the
    /// new device is a member, the next reconcile asks it, and says it is a
    /// member asking rather than a stranger joining.
    #[tokio::test]
    async fn a_refused_ask_is_retried_once_the_other_device_is_in() {
        let member = node("member");
        // The member must be the one that asks, so its id sorts first.
        let new = loop {
            let new = joiner("new");
            if member.device_id() < new.device_id() {
                break new;
            }
        };
        member
            .seen
            .lock()
            .unwrap()
            .insert(new.device_id(), as_peer(&new));
        let mut events = new.subscribe();

        member.reconcile();
        eventually("the refused ask to be released", || {
            member.courting.lock().unwrap().is_empty()
        })
        .await;

        // Approved by somebody else meanwhile.
        new.member.store(true, Ordering::Relaxed);
        member.reconcile();

        let asked_as_member = tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                if let Ok(SyncEvent::PairingRequested { member, .. }) = events.recv().await {
                    return member;
                }
            }
        })
        .await
        .expect("the member never asked again");
        assert!(asked_as_member, "the ask did not say it came from a member");
    }

    /// Seen in the three-device test: the phone's mDNS had not seen the
    /// desktop yet, the desktop had dialled the phone and clips flowed both
    /// ways, and the phone still listed the desktop as offline.
    #[tokio::test]
    async fn a_device_with_a_live_connection_is_online() {
        let (a, b) = (node("a"), node("b"));
        introduce(&a, &b);
        // b has trust in a but has never discovered it.
        b.addrs.lock().unwrap().clear();

        a.send_to(&b.device_id(), &Control::Ping).await.unwrap();
        eventually("b to adopt the connection", || {
            b.live_link(&a.device_id()).is_some()
        })
        .await;

        let state = b.state(Filter::All).unwrap();
        let seen_as = state
            .devices
            .iter()
            .find(|d| d.id == a.device_id())
            .unwrap();
        assert!(seen_as.online, "listed offline while connected");
    }

    /// Seen in the three-device test: after a restart the phone's discovery
    /// took minutes to see the desktop again, and every copy in between
    /// failed with "has not been seen on the network". The desktop was still
    /// listening where the phone last reached it.
    #[tokio::test]
    async fn a_peer_not_yet_rediscovered_is_reached_where_it_was() {
        let (a, b) = (node("a"), node("b"));
        introduce(&a, &b);
        let where_a_was =
            std::net::SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, a.port().unwrap()));
        b.remember_address(&a.device_id(), where_a_was);
        // A restart: discovery has not reported a yet.
        b.addrs.lock().unwrap().clear();

        b.send_to(&a.device_id(), &Control::Ping)
            .await
            .expect("not reached at its last address");
    }

    /// A stranger who worked out the group tag advertises itself and answers
    /// "approved" to whoever asks. Nobody on this side agreed to anything, so
    /// it must not become trusted.
    #[tokio::test]
    async fn a_stranger_cannot_approve_itself_into_the_group() {
        let stranger = node("stranger");
        // The victim must be the one that asks; a real attacker picks its key
        // until this holds.
        let victim = loop {
            let victim = node("victim");
            if victim.device_id() < stranger.device_id() {
                break victim;
            }
        };
        let mut events = stranger.subscribe();

        victim.clone().on_peer_found(as_peer(&stranger));
        let key = tokio::time::timeout(Duration::from_secs(3), async {
            loop {
                if let Ok(SyncEvent::PairingRequested { public_key, .. }) = events.recv().await {
                    return parse_hex_key(&public_key).unwrap();
                }
            }
        })
        .await
        .expect("the victim never asked");
        stranger.approve(&key).unwrap();
        tokio::time::sleep(Duration::from_millis(500)).await;

        assert!(
            !victim.trust.is_pinned(&stranger.identity.public_key()),
            "trusted a stranger with nobody on this side agreeing"
        );
    }

    /// Seen in the test: the phone removed the desktop and asked it again
    /// while the desktop still trusted the phone. The desktop rejected the
    /// ask but kept the connection open, and the phone waited for an answer
    /// with no end, which also stopped every retry.
    #[tokio::test]
    async fn asking_a_device_that_still_trusts_us_fails_fast() {
        let (a, b) = (node("a"), node("b"));
        introduce(&a, &b);
        a.remove_device(&b.device_id()).unwrap();

        let asked = tokio::time::timeout(Duration::from_secs(3), a.request_join(&as_peer(&b)))
            .await
            .expect("still waiting for an answer that will never come");
        assert!(asked.is_err());
    }

    /// Removing a device the user can still see on the network must not turn
    /// into an ask every 30 seconds.
    #[tokio::test]
    async fn reconcile_leaves_a_removed_device_alone() {
        let a = node("a");
        // a must be the side that would ask.
        let b = loop {
            let b = node("b");
            if a.device_id() < b.device_id() {
                break b;
            }
        };
        introduce(&a, &b);
        a.remove_device(&b.device_id()).unwrap();
        a.seen.lock().unwrap().insert(b.device_id(), as_peer(&b));
        let mut events = a.subscribe();

        a.reconcile();

        // The ask runs in its own task; give it time to be sent if it was
        // going to be.
        let asked = tokio::time::timeout(Duration::from_secs(1), async {
            loop {
                if let Ok(SyncEvent::AwaitingApproval { .. }) = events.recv().await {
                    return;
                }
            }
        })
        .await;
        assert!(asked.is_err(), "asked a device the user removed");
    }

    /// Events reach the webview exactly as serialized, and the UI reads
    /// camelCase fields. Renaming only the variants left `public_key` in the
    /// JSON, so Approve on a live join request sent no key at all.
    #[test]
    fn event_fields_are_camel_case_for_the_ui() {
        let event = SyncEvent::PairingRequested {
            public_key: "ab".into(),
            device_id: "cd".into(),
            name: "Phone".into(),
            platform: Platform::Android,
            addr: "192.168.0.10:28420".into(),
            fingerprint: "cyan · oryx · 49".into(),
            member: false,
        };
        let json = serde_json::to_value(&event).unwrap();
        assert_eq!(json["type"], "pairingRequested");
        assert_eq!(json["publicKey"], "ab");
        assert_eq!(json["deviceId"], "cd");
    }
}
