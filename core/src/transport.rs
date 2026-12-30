//! QUIC transport with pinned-key mutual authentication.
//!
//! # What makes a peer trusted
//!
//! Not the group code, and not the certificate. Trust is a 32-byte Ed25519
//! public key that a human approved once, stored in [`crate::store`]. Every
//! connection — inbound and outbound — presents a self-signed certificate, and
//! [`PinnedVerifier`] accepts it only if the key inside matches one we pinned.
//! There is no CA, no chain building, and no hostname check, because none of
//! those would tell us anything we care about.
//!
//! The TLS handshake does the other half of the work: it proves the peer holds
//! the private key for the certificate it presented. So "the key matches a pin"
//! plus "the handshake verified" equals "this is the device the user approved".
//! That is why [`PinnedVerifier::verify_tls13_signature`] delegates to rustls
//! instead of returning `Ok` — rubber-stamping it there would reduce pinning to
//! a public-key lookup any eavesdropper could pass.
//!
//! # Authentication is not authorization
//!
//! The listener accepts **any** well-formed Ed25519 certificate, because a
//! device that has never been approved still has to be able to ask. TLS tells
//! us which key dialled in; [`admit`] then decides what that key may do:
//!
//! * pinned key  -> [`Admitted::Trusted`], full control stream
//! * unknown key -> [`Admitted::Pairing`], and the only legal message is
//!   [`Control::JoinRequest`]
//!
//! Pinning the listener instead would be tighter-looking and wrong — a new
//! device would be refused before it could request approval, so no device could
//! ever join. Outbound connections to peers we already know *do* pin, so we
//! refuse to hand a clip to an impostor sitting at a known address.
//!
//! # Pairing
//!
//! The asking device commits to a random number, the other side sends its own,
//! and only then does the asking device reveal the first ([`offer_join`],
//! [`answer_join`]). Both numbers go into the three words both screens show
//! ([`crate::fingerprint::pair_words`]), so neither side, nor anyone between
//! them, can choose what the words will be.
//!
//! A human confirms the words on *both* devices before either pins the other.
//! One side is not enough: whoever answers a join request could be anyone, and
//! an unconfirmed "approved" would let a stranger approve itself. Deny blocks
//! the key for ten minutes.

use std::collections::HashSet;
use std::net::SocketAddr;
use std::sync::{Arc, RwLock};
use std::time::Duration;

use anyhow::{bail, Context, Result};
use quinn::rustls::client::danger::{
    HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier,
};
use quinn::rustls::crypto::{verify_tls12_signature, verify_tls13_signature, CryptoProvider};
use quinn::rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use quinn::rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use quinn::rustls::{DigitallySignedStruct, DistinguishedName, Error as TlsError, SignatureScheme};
use quinn::{ClientConfig, Endpoint, ServerConfig};
use serde::{Deserialize, Serialize};

use crate::identity::{device_id_for, DeviceId, Identity};
use crate::state::{ClipKind, JoinOutcome, Millis, PendingRequest, Platform};

/// Protocol identifier negotiated during the TLS handshake. A mismatch here is
/// a clean rejection rather than a confusing parse failure later.
const ALPN: &[u8] = b"copycat/2";

/// The port apps listen on, fixed so a firewall can open it. Peers still learn
/// the real one from mDNS, so a device that had to fall back stays reachable.
pub const DEFAULT_PORT: u16 = 28420;

/// How long a pending join request stays open on both sides.
pub const PAIRING_TIMEOUT: Duration = Duration::from_secs(120);

/// How long each step of the exchange before the words may take. No human is
/// involved yet, so a slow peer is a broken or a stalling one.
pub const EXCHANGE_TIMEOUT: Duration = Duration::from_secs(10);

/// Why a pairing connection was closed, as its QUIC error code. Anything else
/// means the other device went away.
pub const CLOSE_REFUSED: u32 = 1;
pub const CLOSE_EXPIRED: u32 = 2;

/// How long a denied key is refused before it may ask again.
pub const DENY_BLOCK: Duration = Duration::from_secs(600);

/// How long one dial attempt may take.
///
/// QUIC's default idle timeout of 30s also bounds the handshake, which is far
/// too patient here: [`Transport::connect_any`] walks every address mDNS
/// reported — loopback and virtual adapters included — so four dead addresses
/// would stall for two minutes.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(4);

/// Idle timeout for an established connection, with [`KEEP_ALIVE`] below it so a
/// live-but-quiet peer is never dropped. A peer that actually vanished is
/// noticed within this window.
const IDLE_TIMEOUT: Duration = Duration::from_secs(20);
const KEEP_ALIVE: Duration = Duration::from_secs(5);

/// Shared by both ends: keep live connections up, notice dead ones promptly.
fn transport_config() -> Arc<quinn::TransportConfig> {
    let mut cfg = quinn::TransportConfig::default();
    cfg.max_idle_timeout(Some(
        IDLE_TIMEOUT
            .try_into()
            .expect("idle timeout fits in a VarInt"),
    ));
    cfg.keep_alive_interval(Some(KEEP_ALIVE));
    Arc::new(cfg)
}

/// Messages on the control stream.
///
/// Each message travels on a fresh unidirectional stream; see `write_control`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Control {
    /// Sent by an unpinned device, on a pairing connection, asking to join.
    JoinRequest {
        /// Hex-encoded Ed25519 public key. Checked against the key the TLS
        /// layer actually authenticated — a lie here is caught, not trusted.
        public_key: String,
        name: String,
        platform: Platform,
        /// The asking device is already in the group and is only meeting a
        /// member it missed. Changes the wording of the dialog, nothing else:
        /// the answer is still a human's.
        member: bool,
        /// Hex [`crate::fingerprint::pair_commitment`] to the nonce that
        /// [`Control::JoinReveal`] discloses later.
        commitment: String,
    },
    /// The answering side's nonce (hex), sent once it holds the commitment.
    JoinChallenge {
        nonce: String,
    },
    /// The asking side's nonce (hex). Must match its commitment.
    JoinReveal {
        nonce: String,
    },
    /// What the human on the answering side decided.
    JoinResponse {
        approved: bool,
    },
    /// The human on the asking side saw the same words. Only now does the
    /// answering side pin it.
    JoinConfirm,
    /// The answering side has pinned the asking one, which may do the same.
    JoinDone,
    /// A trusted device was asked to let someone in, and passes the request on
    /// with its words, so the user can answer on any device in the group.
    JoinRelay {
        request: PendingRequest,
    },
    /// The user answered a relayed request here. `fingerprint` is the words they
    /// saw: an answer to an earlier exchange must not decide a newer one.
    JoinAnswer {
        public_key: String,
        fingerprint: String,
        approved: bool,
    },
    /// A relayed request needs no answer any more.
    JoinOver {
        public_key: String,
        fingerprint: String,
        outcome: JoinOutcome,
    },
    /// A device we already trust telling us it approved someone.
    ///
    /// This is how "the first device to approve wins" propagates: every other
    /// device pins the key and dismisses its own dialog.
    PeerApproved {
        public_key: String,
        name: String,
        platform: Platform,
        approved_at: Millis,
    },
    /// The sending device is leaving the group: remove it. Answered by closing
    /// the connection, so it knows it was heard.
    Leaving,
    /// Devices that left the group, by hex key, for a member that was away when
    /// they did.
    PeersLeft {
        public_keys: Vec<String>,
    },
    /// A clip copied on the sending device, its text inline: it is small, and a
    /// second round trip would make pasting feel slow.
    Clip {
        id: String,
        kind: ClipKind,
        mime: String,
        size: u64,
        /// BLAKE3 of the text, hex. The receiver checks it, so a corrupted or
        /// tampered clip is dropped rather than pasted.
        hash: String,
        ts: Millis,
        text: String,
        /// The row label, a one-line excerpt. The receiver derives its own from
        /// the text and ignores this; it stays so that builds which still read
        /// it can decode the message. Not covered by the hash.
        preview: String,
    },
    /// "Clear on all devices": drop every clip recorded at or before `before`.
    ///
    /// Bounded by a timestamp rather than "everything", so a clip copied *after*
    /// the user pressed clear is not destroyed by a purge that arrives late.
    Purge {
        before: Millis,
    },
    /// Liveness, so a peer that vanished without unregistering from mDNS is
    /// noticed rather than assumed online.
    Ping,
    Pong,
}

impl Control {
    /// Build the wire message for a clip copied locally.
    pub fn clip(local: &crate::clipboard::LocalClip, id: String, ts: Millis) -> Self {
        Control::Clip {
            id,
            kind: local.kind,
            mime: local.mime.clone(),
            size: local.size,
            hash: local.hash.clone(),
            ts,
            text: local.text.clone(),
            preview: local.preview.clone(),
        }
    }
}

/// The set of keys we will talk to, shared with the TLS verifier.
///
/// Approving a device adds to this live, without rebuilding the endpoint.
#[derive(Debug, Default)]
pub struct TrustStore {
    pinned: RwLock<HashSet<[u8; 32]>>,
}

impl TrustStore {
    pub fn new(keys: impl IntoIterator<Item = [u8; 32]>) -> Self {
        Self {
            pinned: RwLock::new(keys.into_iter().collect()),
        }
    }

    pub fn pin(&self, key: [u8; 32]) {
        self.pinned.write().expect("trust store lock").insert(key);
    }

    pub fn unpin(&self, key: &[u8; 32]) {
        self.pinned.write().expect("trust store lock").remove(key);
    }

    pub fn is_pinned(&self, key: &[u8; 32]) -> bool {
        self.pinned.read().expect("trust store lock").contains(key)
    }

    pub fn len(&self) -> usize {
        self.pinned.read().expect("trust store lock").len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Which keys a TLS config will accept.
#[derive(Clone)]
pub enum Mode {
    /// Only keys the user approved. Used when *we* dial a peer we know, so an
    /// impostor at a familiar address gets nothing.
    Trusted(Arc<TrustStore>),
    /// Any well-formed Ed25519 key: authenticate it, authorize nothing.
    ///
    /// Used by the listener and by outbound pairing dials. A connection admitted
    /// this way is untrusted until [`admit`] says otherwise.
    AnyKey,
}

/// Accepts a certificate only if the Ed25519 key inside it is one we pinned.
pub struct PinnedVerifier {
    mode: Mode,
    provider: Arc<CryptoProvider>,
}

impl PinnedVerifier {
    pub fn new(mode: Mode, provider: Arc<CryptoProvider>) -> Self {
        Self { mode, provider }
    }

    /// The key the certificate carries, or an error if it isn't an Ed25519 cert.
    fn key_of(cert: &CertificateDer<'_>) -> Result<[u8; 32], TlsError> {
        public_key_from_cert(cert).ok_or(TlsError::InvalidCertificate(
            quinn::rustls::CertificateError::BadEncoding,
        ))
    }

    fn check(&self, cert: &CertificateDer<'_>) -> Result<[u8; 32], TlsError> {
        let key = Self::key_of(cert)?;
        match &self.mode {
            Mode::AnyKey => Ok(key),
            Mode::Trusted(store) if store.is_pinned(&key) => Ok(key),
            Mode::Trusted(_) => Err(TlsError::InvalidCertificate(
                quinn::rustls::CertificateError::ApplicationVerificationFailure,
            )),
        }
    }
}

impl std::fmt::Debug for PinnedVerifier {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mode = match self.mode {
            Mode::AnyKey => "any-key",
            Mode::Trusted(_) => "trusted",
        };
        f.debug_struct("PinnedVerifier")
            .field("mode", &mode)
            .finish()
    }
}

impl ServerCertVerifier for PinnedVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, TlsError> {
        // Intermediates and server name are deliberately ignored: there is no
        // chain to build and the "name" is an invented one, since peers are
        // reached by IP from mDNS. The pinned key is the whole identity check.
        self.check(end_entity)?;
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        // Real verification, not `Ok(assertion())`. This is what proves the peer
        // holds the private key behind the pinned public key.
        verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

impl ClientCertVerifier for PinnedVerifier {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        // No CAs, so no hints to offer.
        &[]
    }

    fn verify_client_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _now: UnixTime,
    ) -> Result<ClientCertVerified, TlsError> {
        self.check(end_entity)?;
        Ok(ClientCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, TlsError> {
        verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }

    fn client_auth_mandatory(&self) -> bool {
        // Without this, an inbound peer could skip presenting a certificate and
        // we would have authenticated nobody.
        true
    }

    fn offer_client_auth(&self) -> bool {
        true
    }
}

/// Pull the Ed25519 public key out of a DER certificate.
///
/// Looks for the fixed SubjectPublicKeyInfo that an Ed25519 certificate always
/// has (RFC 8410 §4): `SEQUENCE { SEQUENCE { OID 1.3.101.112 }, BIT STRING }`.
/// Scanning for a known 12-byte header beats linking a full X.509 parser for one
/// field, and anything that doesn't match this exact shape is rejected.
pub fn public_key_from_cert(cert: &[u8]) -> Option<[u8; 32]> {
    const SPKI_ED25519: [u8; 12] = [
        0x30, 0x2a, // SEQUENCE, 42 bytes — SubjectPublicKeyInfo
        0x30, 0x05, // SEQUENCE, 5 bytes — AlgorithmIdentifier
        0x06, 0x03, 0x2b, 0x65, 0x70, // OID 1.3.101.112, id-Ed25519
        0x03, 0x21, // BIT STRING, 33 bytes
        0x00, // zero unused bits
    ];

    let at = cert
        .windows(SPKI_ED25519.len())
        .position(|w| w == SPKI_ED25519)?;
    let start = at + SPKI_ED25519.len();
    cert.get(start..start + 32)?.try_into().ok()
}

/// A bound QUIC endpoint that both listens and dials.
pub struct Transport {
    endpoint: Endpoint,
    client_trusted: ClientConfig,
    client_pairing: ClientConfig,
    device_id: DeviceId,
}

impl Transport {
    /// Bind a QUIC endpoint. `port` of 0 lets the OS choose, as does a `port`
    /// that is already taken, so always read the real one back with
    /// [`Transport::port`] and advertise that over mDNS.
    ///
    /// **Must be called inside a tokio runtime.** quinn spawns its driver task
    /// at construction, so calling this from a plain sync context fails with
    /// "no async runtime found" — which is what Tauri's `setup` hook is.
    ///
    /// The listener accepts only pinned keys. Outbound pairing attempts use a
    /// separate client config, so relaxing verification for a join request can
    /// never relax it for everything else.
    pub fn bind(identity: &Identity, trust: Arc<TrustStore>, port: u16) -> Result<Self> {
        // Deprecated only because ring has no post-quantum key exchange. The
        // alternative, aws-lc-rs, adds a C library to every platform build.
        #[allow(deprecated)]
        let provider = Arc::new(quinn::rustls::crypto::ring::default_provider());
        let server = server_config(provider.clone(), identity)?;

        // IPv4 only, deliberately. Binding `[::]` succeeds on Windows and then
        // silently receives nothing over IPv4, because IPV6_V6ONLY defaults on
        // and Rust's std does not clear it — a listener that looks healthy and
        // never hears a packet. A home LAN always has IPv4, and discovery
        // already ranks private IPv4 ahead of everything else.
        //
        // Limitation: an IPv6-only network cannot be served this way. The upgrade
        // is a socket2-built dual-stack socket with v6only(false) handed to
        // `Endpoint::new`, if that network ever shows up.
        let addr: SocketAddr = (std::net::Ipv4Addr::UNSPECIFIED, port).into();
        let endpoint = match Endpoint::server(server.clone(), addr) {
            Err(e) if port != 0 && e.kind() == std::io::ErrorKind::AddrInUse => {
                log::warn!("QUIC port {port} is taken, using a random one a firewall may block");
                Endpoint::server(server, (std::net::Ipv4Addr::UNSPECIFIED, 0).into())
            }
            bound => bound,
        }
        .context("binding the QUIC endpoint")?;

        Ok(Self {
            client_trusted: client_config(Mode::Trusted(trust), provider.clone(), identity)?,
            client_pairing: client_config(Mode::AnyKey, provider, identity)?,
            device_id: identity.device_id(),
            endpoint,
        })
    }

    pub fn port(&self) -> Result<u16> {
        Ok(self.endpoint.local_addr()?.port())
    }

    pub fn device_id(&self) -> &str {
        &self.device_id
    }

    pub fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }

    /// Connect to a peer we already trust.
    pub async fn connect(&self, addr: SocketAddr) -> Result<quinn::Connection> {
        self.dial(&self.client_trusted, addr).await
    }

    /// Connect to a peer we do not yet trust, to send a join request.
    pub async fn connect_for_pairing(&self, addr: SocketAddr) -> Result<quinn::Connection> {
        self.dial(&self.client_pairing, addr).await
    }

    async fn dial(&self, config: &ClientConfig, addr: SocketAddr) -> Result<quinn::Connection> {
        // The server name is a placeholder: peers are reached by IP and the
        // verifier ignores names entirely.
        let connecting = self
            .endpoint
            .connect_with(config.clone(), addr, "copycat")
            .context("starting the QUIC connection")?;

        match tokio::time::timeout(CONNECT_TIMEOUT, connecting).await {
            Ok(result) => result.with_context(|| format!("connecting to {addr}")),
            Err(_) => bail!("connecting to {addr}: no response within {CONNECT_TIMEOUT:?}"),
        }
    }

    /// Try each of a peer's addresses in order, returning the first that connects.
    ///
    /// mDNS reports loopback and virtual adapters alongside the real LAN
    /// address, so a single attempt is not enough.
    pub async fn connect_any(&self, addrs: &[SocketAddr]) -> Result<quinn::Connection> {
        self.dial_any(&self.client_trusted, addrs).await
    }

    /// As [`Transport::connect_any`], for a peer we do not yet trust.
    pub async fn connect_any_for_pairing(&self, addrs: &[SocketAddr]) -> Result<quinn::Connection> {
        self.dial_any(&self.client_pairing, addrs).await
    }

    async fn dial_any(
        &self,
        config: &ClientConfig,
        addrs: &[SocketAddr],
    ) -> Result<quinn::Connection> {
        let mut last = None;
        for addr in addrs {
            match self.dial(config, *addr).await {
                Ok(conn) => return Ok(conn),
                Err(e) => last = Some(e),
            }
        }
        Err(last.unwrap_or_else(|| anyhow::anyhow!("no addresses to try")))
    }

    pub fn close(&self) {
        self.endpoint.close(0u32.into(), b"shutdown");
    }
}

/// The listener's TLS config.
///
/// Deliberately [`Mode::AnyKey`]: see the module docs. Authorization happens in
/// [`admit`], not here.
fn server_config(provider: Arc<CryptoProvider>, identity: &Identity) -> Result<ServerConfig> {
    let (cert, key) = identity.quic_credentials()?;

    let mut crypto = quinn::rustls::ServerConfig::builder_with_provider(provider.clone())
        .with_protocol_versions(&[&quinn::rustls::version::TLS13])
        .context("TLS 1.3 unavailable")?
        .with_client_cert_verifier(Arc::new(PinnedVerifier::new(Mode::AnyKey, provider)))
        .with_single_cert(vec![cert], key)
        .context("installing the identity certificate")?;
    crypto.alpn_protocols = vec![ALPN.to_vec()];

    let mut config = ServerConfig::with_crypto(Arc::new(
        quinn::crypto::rustls::QuicServerConfig::try_from(crypto)
            .context("building the QUIC server config")?,
    ));
    config.transport_config(transport_config());
    Ok(config)
}

fn client_config(
    mode: Mode,
    provider: Arc<CryptoProvider>,
    identity: &Identity,
) -> Result<ClientConfig> {
    let (cert, key) = identity.quic_credentials()?;

    let mut crypto = quinn::rustls::ClientConfig::builder_with_provider(provider.clone())
        .with_protocol_versions(&[&quinn::rustls::version::TLS13])
        .context("TLS 1.3 unavailable")?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(PinnedVerifier::new(mode, provider)))
        .with_client_auth_cert(vec![cert], key)
        .context("installing the identity certificate")?;
    crypto.alpn_protocols = vec![ALPN.to_vec()];

    let mut config = ClientConfig::new(Arc::new(
        quinn::crypto::rustls::QuicClientConfig::try_from(crypto)
            .context("building the QUIC client config")?,
    ));
    config.transport_config(transport_config());
    Ok(config)
}

/// The authenticated peer key behind a connection.
///
/// Read from the certificate the TLS handshake already verified, so this is the
/// peer's real key — not whatever it claims in a message body.
pub fn peer_key(conn: &quinn::Connection) -> Result<[u8; 32]> {
    let certs = conn
        .peer_identity()
        .context("connection has no peer identity")?
        .downcast::<Vec<CertificateDer<'static>>>()
        .map_err(|_| anyhow::anyhow!("unexpected peer identity type"))?;

    let end_entity = certs.first().context("peer presented no certificate")?;
    public_key_from_cert(end_entity).context("peer certificate is not Ed25519")
}

/// The most a device that has not been approved may send in one message. A
/// join request is small by construction; anything larger is a bug or someone
/// trying to exhaust memory.
pub const MAX_PAIRING_MESSAGE: usize = 64 * 1024;

/// The most a trusted peer may send in one message: room for a clip at the
/// full text limit. JSON writes a control character as a six-byte `\u0001`
/// escape, so a clip of nothing else is six times its text; the rest is
/// headroom for the other fields.
pub const MAX_MESSAGE: usize = 6 * crate::clipboard::MAX_TEXT + 64 * 1024;

/// Read one control message from a stream, refusing one over `limit` bytes:
/// [`MAX_MESSAGE`] from a trusted peer, [`MAX_PAIRING_MESSAGE`] otherwise.
///
/// Length-delimited JSON: compact enough for control traffic, and readable in a
/// packet capture while the protocol is still settling.
pub async fn read_control(recv: &mut quinn::RecvStream, limit: usize) -> Result<Control> {
    let mut len = [0u8; 4];
    recv.read_exact(&mut len)
        .await
        .context("reading message length")?;
    let len = u32::from_be_bytes(len) as usize;

    // Checked before allocating, so a claimed length costs nothing.
    if len > limit {
        bail!("control message of {len} bytes exceeds the {limit}-byte limit");
    }

    let mut buf = vec![0u8; len];
    recv.read_exact(&mut buf)
        .await
        .context("reading message body")?;
    serde_json::from_slice(&buf).context("decoding control message")
}

pub async fn write_control(send: &mut quinn::SendStream, msg: &Control) -> Result<()> {
    let body = serde_json::to_vec(msg).context("encoding control message")?;
    send.write_all(&(body.len() as u32).to_be_bytes())
        .await
        .context("writing message length")?;
    send.write_all(&body)
        .await
        .context("writing message body")?;
    Ok(())
}

/// What a freshly authenticated connection is allowed to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Admitted {
    /// A device the user approved. Its control stream is honoured in full.
    Trusted {
        public_key: [u8; 32],
        device_id: DeviceId,
    },
    /// An unknown device. Accept [`Control::JoinRequest`] and nothing else, and
    /// drop the connection after [`PAIRING_TIMEOUT`].
    Pairing {
        public_key: [u8; 32],
        device_id: DeviceId,
    },
}

impl Admitted {
    pub fn public_key(&self) -> &[u8; 32] {
        match self {
            Admitted::Trusted { public_key, .. } | Admitted::Pairing { public_key, .. } => {
                public_key
            }
        }
    }

    pub fn device_id(&self) -> &str {
        match self {
            Admitted::Trusted { device_id, .. } | Admitted::Pairing { device_id, .. } => device_id,
        }
    }

    pub fn is_trusted(&self) -> bool {
        matches!(self, Admitted::Trusted { .. })
    }
}

/// Classify an accepted connection. Call this before honouring any message.
///
/// The key comes from the certificate TLS already verified, so it cannot be
/// spoofed by anything in a message body.
pub fn admit(trust: &TrustStore, conn: &quinn::Connection) -> Result<Admitted> {
    let public_key = peer_key(conn)?;
    let device_id = device_id_for(&public_key);
    Ok(if trust.is_pinned(&public_key) {
        Admitted::Trusted {
            public_key,
            device_id,
        }
    } else {
        Admitted::Pairing {
            public_key,
            device_id,
        }
    })
}

/// A join request that arrived and passed the checks worth making before a
/// human is asked anything.
#[derive(Debug, Clone)]
pub struct JoinAttempt {
    /// The key TLS authenticated — not the one the message claimed.
    pub public_key: [u8; 32],
    pub device_id: DeviceId,
    pub name: String,
    pub platform: Platform,
    pub addr: SocketAddr,
    /// What it committed to, for [`answer_join`].
    pub commitment: [u8; 32],
    /// Says it is already in the group. See [`Control::JoinRequest`].
    pub member: bool,
}

/// Validate an inbound join request on a pairing connection.
///
/// Rejects a request whose claimed key differs from the one TLS authenticated.
/// Nothing is trusted and nothing is stored here — the caller still has to ask
/// a human, then pin via [`TrustStore::pin`].
pub fn accept_join(conn: &quinn::Connection, msg: &Control) -> Result<JoinAttempt> {
    let Control::JoinRequest {
        public_key,
        name,
        platform,
        member,
        commitment,
    } = msg
    else {
        bail!("a pairing connection may only send a join request");
    };

    let authenticated = peer_key(conn)?;
    let claimed = crate::identity::parse_hex_key(public_key)
        .context("join request carries a malformed public key")?;

    if claimed != authenticated {
        bail!("join request claims a key the TLS handshake did not authenticate");
    }

    Ok(JoinAttempt {
        device_id: device_id_for(&authenticated),
        public_key: authenticated,
        commitment: parse_nonce(commitment)?,
        name: name.clone(),
        platform: *platform,
        addr: conn.remote_address(),
        member: *member,
    })
}

/// Write one control message on a fresh unidirectional stream.
///
/// A stream per message keeps a large clip from blocking a small one, which is
/// the whole reason for choosing QUIC over TCP.
pub async fn send_on(conn: &quinn::Connection, msg: &Control) -> Result<()> {
    let mut send = conn.open_uni().await?;
    write_control(&mut send, msg).await?;
    send.finish()?;
    Ok(())
}

/// The next message on a pairing connection.
pub async fn receive_pairing(conn: &quinn::Connection) -> Result<Control> {
    let mut recv = conn
        .accept_uni()
        .await
        .context("waiting for a pairing message")?;
    read_control(&mut recv, MAX_PAIRING_MESSAGE).await
}

/// [`receive_pairing`], for the steps no human has to act on.
pub async fn receive_promptly(conn: &quinn::Connection) -> Result<Control> {
    tokio::time::timeout(EXCHANGE_TIMEOUT, receive_pairing(conn))
        .await
        .context("the other device stopped answering")?
}

/// The code the other side closed `conn` with, if it did so on purpose.
pub fn close_code(conn: &quinn::Connection) -> Option<u32> {
    match conn.close_reason()? {
        quinn::ConnectionError::ApplicationClosed(close) => {
            u32::try_from(close.error_code.into_inner()).ok()
        }
        _ => None,
    }
}

fn new_nonce() -> Result<[u8; 32]> {
    let mut nonce = [0u8; 32];
    getrandom::fill(&mut nonce).context("no OS entropy available")?;
    Ok(nonce)
}

/// Nonces and commitments travel like keys do: 32 bytes in hex.
fn parse_nonce(hex: &str) -> Result<[u8; 32]> {
    crate::identity::parse_hex_key(hex).context("malformed pairing number")
}

/// Ask the device on `conn` to let us in, up to the point where both sides can
/// show the three words, which are returned.
///
/// The commitment goes out before the other side's nonce arrives, and ours is
/// revealed after. So the other side picks its nonce blind, and we cannot change
/// ours once we could work out the words.
pub async fn offer_join(
    conn: &quinn::Connection,
    my_public_key: &[u8; 32],
    name: &str,
    platform: Platform,
    member: bool,
) -> Result<String> {
    use crate::identity::hex_lower;

    let peer = peer_key(conn)?;
    let mine = new_nonce()?;
    let commitment = crate::fingerprint::pair_commitment(my_public_key, &peer, &mine);
    send_on(
        conn,
        &Control::JoinRequest {
            public_key: hex_lower(my_public_key),
            name: name.to_string(),
            platform,
            member,
            commitment: hex_lower(&commitment),
        },
    )
    .await?;

    let theirs = match receive_promptly(conn).await? {
        Control::JoinChallenge { nonce } => parse_nonce(&nonce)?,
        other => bail!("expected a join challenge, got {other:?}"),
    };
    send_on(
        conn,
        &Control::JoinReveal {
            nonce: hex_lower(&mine),
        },
    )
    .await?;
    Ok(crate::fingerprint::pair_words(
        my_public_key,
        &peer,
        &mine,
        &theirs,
    ))
}

/// The answering half of [`offer_join`]: the three words for `attempt`.
///
/// Fails if the asking side reveals a nonce other than the one it committed to.
pub async fn answer_join(
    conn: &quinn::Connection,
    my_public_key: &[u8; 32],
    attempt: &JoinAttempt,
) -> Result<String> {
    let mine = new_nonce()?;
    send_on(
        conn,
        &Control::JoinChallenge {
            nonce: crate::identity::hex_lower(&mine),
        },
    )
    .await?;

    let theirs = match receive_promptly(conn).await? {
        Control::JoinReveal { nonce } => parse_nonce(&nonce)?,
        other => bail!("expected a join reveal, got {other:?}"),
    };
    let promised = crate::fingerprint::pair_commitment(&attempt.public_key, my_public_key, &theirs);
    if promised != attempt.commitment {
        bail!("{} revealed a number it did not commit to", attempt.name);
    }
    Ok(crate::fingerprint::pair_words(
        &attempt.public_key,
        my_public_key,
        &theirs,
        &mine,
    ))
}
