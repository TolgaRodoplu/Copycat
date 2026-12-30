//! Finding the other devices in your group, over mDNS.
//!
//! The 4-digit group code never goes on the wire. What gets advertised is
//! `groupTag = HMAC-SHA256(code, "copycat")[0..8]`, so a device on the same LAN
//! that isn't in your group learns only that *some* Copycat group exists — not
//! which code opens it. Peers whose tag differs are dropped before anything
//! else happens.
//!
//! Discovery establishes nothing about trust. A matching tag only means "worth
//! talking to"; the pinned-key handshake in [`crate::transport`] decides whether
//! we actually sync.

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};

use anyhow::{bail, Context, Result};
use hmac::{Hmac, KeyInit, Mac};
use mdns_sd::{IfKind, ResolvedService, ServiceDaemon, ServiceEvent, ServiceInfo, TxtProperties};
use sha2::Sha256;

use crate::identity::{device_id_for, hex_lower, parse_hex_key, DeviceId};
use crate::state::{Incompatible, Platform};

pub const SERVICE_TYPE: &str = "_copycat._tcp.local.";

/// Bumped when the handshake changes in a way older builds can't read, together
/// with the transport's ALPN. Stores update devices on different days, so a bump
/// cuts people's devices off from each other until all are updated: add to the
/// protocol instead wherever possible.
///
/// The TXT keys below must keep their meaning in every version. They are how a
/// device learns that the other one is merely newer, and can say so.
pub const PROTOCOL_VERSION: &str = "2";

// TXT keys, kept short — the whole record should fit one packet.
const KEY_VERSION: &str = "v";
const KEY_GROUP: &str = "g";
const KEY_NAME: &str = "n";
const KEY_PLATFORM: &str = "p";
const KEY_PUBKEY: &str = "k";

/// The rendezvous tag derived from a group code.
///
/// Truncated to 8 bytes: this is a grouping label, not a secret, and the full 32
/// would not fit comfortably alongside the rest of the TXT record. Reversing it
/// to the code is a 10,000-guess offline job, which is exactly why a matching
/// tag grants nothing on its own.
pub fn group_tag(code: &str) -> String {
    let mut mac =
        Hmac::<Sha256>::new_from_slice(code.as_bytes()).expect("HMAC accepts keys of any length");
    mac.update(b"copycat");
    hex_lower(&mac.finalize().into_bytes()[..8])
}

/// A fresh 4-digit group code, uniformly distributed.
pub fn random_code() -> Result<String> {
    // Rejection sampling: 0..=65535 modulo 10000 would make the low 5536
    // codes measurably likelier.
    loop {
        let mut buf = [0u8; 2];
        getrandom::fill(&mut buf).context("no OS entropy available")?;
        let n = u16::from_be_bytes(buf);
        if n < 60000 {
            return Ok(format!("{:04}", n % 10000));
        }
    }
}

/// What this device publishes about itself.
#[derive(Debug, Clone)]
pub struct Advertisement {
    pub name: String,
    pub platform: Platform,
    pub public_key: [u8; 32],
    /// The QUIC port [`crate::transport`] is listening on.
    pub port: u16,
    pub group_tag: String,
}

/// A peer worth attempting a handshake with: same group tag, not us.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Peer {
    pub device_id: DeviceId,
    pub name: String,
    pub platform: Platform,
    /// Every address the peer answers on, best first (see [`rank_addr`]).
    ///
    /// A machine typically has several — real LAN, loopback, and whatever
    /// VirtualBox or Hyper-V added — and mDNS reports them in arbitrary order.
    /// The transport layer walks this list until one connects.
    pub addrs: Vec<SocketAddr>,
    pub public_key: [u8; 32],
}

impl Peer {
    /// The address to try first.
    pub fn addr(&self) -> SocketAddr {
        self.addrs[0]
    }
}

/// Lower sorts first. Routable LAN addresses beat loopback, which would
/// connect us to ourselves, and link-local, which usually goes nowhere.
///
/// Limitation: a virtual-adapter address (192.168.56.x from VirtualBox) is
/// indistinguishable from a real LAN one by IP alone, so it can still sort
/// first and waste one connection attempt. Reading the interface list to
/// exclude virtual NICs is the upgrade if that proves slow in practice.
pub fn rank_addr(ip: IpAddr) -> u8 {
    match ip {
        IpAddr::V4(v4) if v4.is_loopback() => 40,
        IpAddr::V4(v4) if v4.is_link_local() => 30,
        IpAddr::V4(v4) if v4.is_private() => 0,
        IpAddr::V4(_) => 10,
        IpAddr::V6(v6) if v6.is_loopback() => 41,
        IpAddr::V6(v6) if v6.is_unicast_link_local() => 31,
        IpAddr::V6(_) => 20,
    }
}

/// Order a peer's addresses best-first.
///
/// Public because [`Discovery::peer_from`] can't be driven from a test —
/// `ResolvedService` is `#[non_exhaustive]` — and this is the part that decides
/// whether the first connection attempt goes to the LAN or to loopback.
pub fn sort_addrs(ips: impl IntoIterator<Item = IpAddr>, port: u16) -> Vec<SocketAddr> {
    // IPv6 is dropped, not just deprioritised: `transport` binds IPv4 only (see
    // the note on `Transport::bind`), so dialling a v6 address can never work
    // and costs a 4-second timeout before the next one is tried. These two
    // decisions must change together.
    let mut ips: Vec<IpAddr> = ips.into_iter().filter(|ip| ip.is_ipv4()).collect();
    // Deterministic: mdns-sd hands addresses over in a HashSet, so without the
    // tiebreak the chosen address changes between runs.
    ips.sort_by_key(|ip| (rank_addr(*ip), ip.to_string()));
    ips.into_iter()
        .map(|ip| SocketAddr::new(ip, port))
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiscoveryEvent {
    /// Treat this as an upsert keyed on `device_id`, not as "a new device".
    ///
    /// mDNS resolves a peer's addresses progressively, so the same peer fires
    /// several times in a row with a growing `addrs` list — observed on a plain
    /// Windows box with one LAN adapter and one virtual one. The last one wins.
    Found(Peer),
    /// In our group, but with a version we cannot connect to.
    Incompatible(Incompatible),
    Lost(DeviceId),
}

pub struct Discovery {
    daemon: ServiceDaemon,
    fullname: String,
    my_device_id: DeviceId,
    my_group_tag: String,
}

impl Discovery {
    /// Advertise this device and start browsing for others.
    ///
    /// The returned receiver carries raw mDNS events; feed each one through
    /// [`Discovery::classify`] to get the ones that matter.
    pub fn start(ad: &Advertisement) -> Result<(Self, mdns_sd::Receiver<ServiceEvent>)> {
        let daemon = ServiceDaemon::new().context("starting the mDNS daemon")?;

        // IPv4 only, like the transport (see `sort_addrs`). mdns-sd answers a
        // query with addresses of the asker's family alone, so a phone asking
        // over IPv6 learned only IPv6 addresses of a desktop with global ones,
        // which are dropped here. Its next IPv4 query then had the answer
        // suppressed as already known, and the desktop stayed undiscovered for
        // 30 to 90 seconds while phones without global IPv6 found each other
        // at once.
        daemon
            .disable_interface(IfKind::IPv6)
            .context("limiting mDNS to IPv4")?;

        // Two instances on one machine need to see each other's packets, which
        // is how a single-PC test works. We filter ourselves out by device id in
        // `classify`, so the loopback copies are harmless.
        daemon.set_multicast_loop_v4(true).ok();

        let my_device_id = device_id_for(&ad.public_key);

        let mut txt = HashMap::new();
        txt.insert(KEY_VERSION.to_string(), PROTOCOL_VERSION.to_string());
        txt.insert(KEY_GROUP.to_string(), ad.group_tag.clone());
        txt.insert(KEY_NAME.to_string(), ad.name.clone());
        txt.insert(
            KEY_PLATFORM.to_string(),
            platform_code(ad.platform).to_string(),
        );
        txt.insert(KEY_PUBKEY.to_string(), hex_lower(&ad.public_key));

        // The instance name is the device id, so a ServiceRemoved tells us who
        // left without needing a lookup table.
        let info = ServiceInfo::new(
            SERVICE_TYPE,
            &my_device_id,
            &format!("{my_device_id}.local."),
            (),
            ad.port,
            txt,
        )
        .context("building the mDNS service record")?
        .enable_addr_auto();

        let fullname = info.get_fullname().to_string();
        daemon.register(info).context("registering over mDNS")?;
        let events = daemon.browse(SERVICE_TYPE).context("browsing for peers")?;

        Ok((
            Self {
                daemon,
                fullname,
                my_device_id,
                my_group_tag: ad.group_tag.clone(),
            },
            events,
        ))
    }

    /// Turn a raw mDNS event into something actionable, or `None` to ignore it.
    ///
    /// Drops: ourselves, other groups, and unreadable records.
    pub fn classify(&self, event: ServiceEvent) -> Option<DiscoveryEvent> {
        match event {
            ServiceEvent::ServiceResolved(service) => {
                if let Some(other) = self.incompatible_from_txt(&service.txt_properties) {
                    return Some(DiscoveryEvent::Incompatible(other));
                }
                let peer = self.peer_from(&service)?;
                Some(DiscoveryEvent::Found(peer))
            }
            ServiceEvent::ServiceRemoved(_, fullname) => {
                let id = instance_name(&fullname)?;
                if id == self.my_device_id {
                    return None;
                }
                Some(DiscoveryEvent::Lost(id))
            }
            _ => None,
        }
    }

    /// Parse a resolved record into a [`Peer`], rejecting anything not ours.
    pub fn peer_from(&self, service: &ResolvedService) -> Option<Peer> {
        let ips = service.addresses.iter().map(|a| a.to_ip_addr());
        self.peer_from_txt(&service.txt_properties, sort_addrs(ips, service.port))
    }

    /// The actual filtering, independent of how the record reached us.
    ///
    /// Split out from [`Discovery::peer_from`] because `ResolvedService` is
    /// `#[non_exhaustive]` and cannot be built outside mdns-sd — this is the
    /// seam the tests drive.
    pub fn peer_from_txt(&self, txt: &TxtProperties, addrs: Vec<SocketAddr>) -> Option<Peer> {
        if addrs.is_empty() {
            return None;
        }
        if txt.get_property_val_str(KEY_VERSION)? != PROTOCOL_VERSION {
            return None;
        }
        // Constant-time comparison is pointless here: the tag is public and the
        // attacker already has it from the air.
        if txt.get_property_val_str(KEY_GROUP)? != self.my_group_tag {
            return None;
        }

        let public_key = parse_hex_key(txt.get_property_val_str(KEY_PUBKEY)?)?;
        let device_id = device_id_for(&public_key);
        if device_id == self.my_device_id {
            return None;
        }

        Some(Peer {
            device_id,
            name: txt
                .get_property_val_str(KEY_NAME)
                .unwrap_or("Unknown device")
                .to_string(),
            platform: txt
                .get_property_val_str(KEY_PLATFORM)
                .and_then(platform_from_code)
                .unwrap_or(Platform::Linux),
            addrs,
            public_key,
        })
    }

    /// A device of our group with another protocol version, if that is what this
    /// record is. Anyone on the network can send one, so it may only ever lead
    /// to a message on screen.
    pub fn incompatible_from_txt(&self, txt: &TxtProperties) -> Option<Incompatible> {
        let version = txt.get_property_val_str(KEY_VERSION)?;
        if version == PROTOCOL_VERSION || txt.get_property_val_str(KEY_GROUP)? != self.my_group_tag
        {
            return None;
        }
        let device_id = device_id_for(&parse_hex_key(txt.get_property_val_str(KEY_PUBKEY)?)?);
        if device_id == self.my_device_id {
            return None;
        }
        let ours: u32 = PROTOCOL_VERSION.parse().ok()?;
        Some(Incompatible {
            device_id,
            name: txt
                .get_property_val_str(KEY_NAME)
                .unwrap_or("Unknown device")
                .chars()
                .take(40)
                .collect(),
            newer: version.parse::<u32>().ok()? > ours,
        })
    }

    /// Stop advertising. Peers see us drop off instead of timing out.
    pub fn shutdown(&self) -> Result<()> {
        self.daemon.unregister(&self.fullname).ok();
        self.daemon.shutdown().context("stopping the mDNS daemon")?;
        Ok(())
    }

    pub fn device_id(&self) -> &str {
        &self.my_device_id
    }
}

/// `"<id>._copycat._tcp.local."` -> `"<id>"`
fn instance_name(fullname: &str) -> Option<DeviceId> {
    let name = fullname.strip_suffix(&format!(".{SERVICE_TYPE}"))?;
    (!name.is_empty()).then(|| name.to_string())
}

fn platform_code(p: Platform) -> &'static str {
    match p {
        Platform::Windows => "win",
        Platform::MacOs => "mac",
        Platform::Linux => "lnx",
        Platform::Ios => "ios",
        Platform::Android => "and",
    }
}

fn platform_from_code(s: &str) -> Option<Platform> {
    Some(match s {
        "win" => Platform::Windows,
        "mac" => Platform::MacOs,
        "lnx" => Platform::Linux,
        "ios" => Platform::Ios,
        "and" => Platform::Android,
        _ => return None,
    })
}

/// Sanity check on the code itself before it is ever used as a rendezvous.
pub fn validate_code(code: &str) -> Result<()> {
    if code.len() != 4 || !code.bytes().all(|b| b.is_ascii_digit()) {
        bail!("a group code is exactly 4 digits");
    }
    Ok(())
}
