//! The state shape the UI reads.
//!
//! One serializable tree so the Svelte layer can hold a single store and the
//! Rust side can push whole-state or targeted updates without the two drifting.

use serde::{Deserialize, Serialize};

pub type Millis = i64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Platform {
    Windows,
    MacOs,
    Linux,
    Ios,
    Android,
}

impl Platform {
    /// The monospace badge text used throughout the design.
    pub fn badge(self) -> &'static str {
        match self {
            Platform::Windows => "WIN",
            Platform::MacOs => "MAC",
            Platform::Linux => "LNX",
            Platform::Ios => "iOS",
            Platform::Android => "AND",
        }
    }

    pub fn current() -> Self {
        #[cfg(target_os = "windows")]
        return Platform::Windows;
        #[cfg(target_os = "macos")]
        return Platform::MacOs;
        #[cfg(target_os = "ios")]
        return Platform::Ios;
        #[cfg(target_os = "android")]
        return Platform::Android;
        #[cfg(not(any(
            target_os = "windows",
            target_os = "macos",
            target_os = "ios",
            target_os = "android"
        )))]
        return Platform::Linux;
    }
}

/// The name shown to other devices until the user renames it: the computer's.
///
/// Asked of the system, not read from `HOSTNAME` or `/etc/hostname`. An app
/// started from the desktop has no `HOSTNAME`, and macOS and some Linux systems
/// have no such file, so every Mac was called "Copycat device".
pub fn default_device_name() -> String {
    device_name_from(&gethostname::gethostname().to_string_lossy())
}

fn device_name_from(hostname: &str) -> String {
    // macOS adds the domain it answers to on the local network.
    let name = hostname.trim().trim_end_matches(".local");
    if name.is_empty() || name == "localhost" {
        return "Copycat device".to_string();
    }
    name.to_string()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ClipKind {
    Text,
    Link,
    Rich,
}

impl ClipKind {
    /// The kind tag in history rows.
    pub fn tag(self) -> &'static str {
        match self {
            ClipKind::Text => "TEXT",
            ClipKind::Link => "LINK",
            ClipKind::Rich => "RICH",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            ClipKind::Text => "text",
            ClipKind::Link => "link",
            ClipKind::Rich => "rich",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "text" => ClipKind::Text,
            "link" => ClipKind::Link,
            "rich" => ClipKind::Rich,
            _ => return None,
        })
    }
}

/// History filter chips. `Text` deliberately includes rich text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Filter {
    #[default]
    All,
    Text,
    Links,
}

impl Filter {
    pub fn accepts(self, kind: ClipKind) -> bool {
        match self {
            Filter::All => true,
            Filter::Text => matches!(kind, ClipKind::Text | ClipKind::Rich),
            Filter::Links => kind == ClipKind::Link,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Retention {
    Day1,
    #[default]
    Days7,
    Days30,
    Forever,
}

impl Retention {
    /// Clips older than this timestamp are due for deletion.
    /// `None` means keep everything.
    pub fn cutoff(self, now: Millis) -> Option<Millis> {
        const DAY: Millis = 24 * 60 * 60 * 1000;
        Some(match self {
            Retention::Day1 => now - DAY,
            Retention::Days7 => now - 7 * DAY,
            Retention::Days30 => now - 30 * DAY,
            Retention::Forever => return None,
        })
    }

    /// Label for the segmented control in Settings.
    pub fn label(self) -> &'static str {
        match self {
            Retention::Day1 => "1 day",
            Retention::Days7 => "7 days",
            Retention::Days30 => "30 days",
            Retention::Forever => "Forever",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Device {
    pub id: String,
    pub name: String,
    pub platform: Platform,
    pub ip: Option<String>,
    /// Hex-encoded Ed25519 public key; pinned at approval and never renegotiated.
    pub public_key: String,
    pub sync_on: bool,
    pub online: bool,
    pub last_seen: Millis,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Clip {
    pub id: String,
    pub kind: ClipKind,
    pub mime: String,
    pub size: u64,
    /// BLAKE3 of the content, hex. Drives both dedupe and the echo guard.
    pub hash: String,
    /// Device id this clip came from; `None` means it originated here.
    pub from: Option<String>,
    pub ts: Millis,
    /// Short text shown in the row. Empty for sensitive clips.
    pub preview: String,
    /// A concealed copy: recorded so the user sees it was skipped, never synced,
    /// never copyable.
    pub sensitive: bool,
}

/// How a join request ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum JoinOutcome {
    /// Both users confirmed the words, and each device trusts the other.
    Approved,
    /// Somebody in the group approved it. The new device's user has yet to
    /// confirm, so nothing is trusted, but there is nothing left to answer.
    Answered,
    /// Refused, or the words did not match.
    Denied,
    /// Nobody answered in time. Not a refusal: it may ask again.
    Expired,
    /// The asking device went away.
    Withdrawn,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingRequest {
    pub public_key: String,
    pub name: String,
    pub platform: Platform,
    pub ip: String,
    /// The three words both sides must show, from [`crate::fingerprint::pair_words`].
    pub fingerprint: String,
    pub requested_at: Millis,
    /// Already in the group, meeting a member it missed: the dialog says so
    /// instead of "wants to join".
    #[serde(default)]
    pub member: bool,
}

/// Our own request to join, or to meet a member: its words have to be confirmed
/// here as well as on the other screen.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OutgoingRequest {
    pub public_key: String,
    pub device_id: String,
    pub name: String,
    /// The three words both sides must show, from [`crate::fingerprint::pair_words`].
    pub fingerprint: String,
    /// Confirmed on this side; the other one has yet to answer.
    pub confirmed: bool,
    /// Asking to be let into the group: every device in it shows these words.
    /// False between two members, where only the one asked does.
    pub joining: bool,
}

/// A device in the group whose Copycat speaks another protocol version, so the
/// two cannot connect until one of them is updated.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Incompatible {
    pub device_id: String,
    pub name: String,
    /// It has the newer version: this device is the one to update.
    pub newer: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppState {
    pub this_device: Device,
    pub devices: Vec<Device>,
    pub paused_all: bool,
    pub pending_requests: Vec<PendingRequest>,
    pub outgoing_requests: Vec<OutgoingRequest>,
    pub history: Vec<Clip>,
    pub filter: Filter,
    pub retention: Retention,
    pub skip_sensitive: bool,
    pub excluded_apps: Vec<String>,
    pub ios_send_on_open: bool,
    pub group_code: Option<String>,
    pub incompatible: Vec<Incompatible>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_is_named_after_its_computer() {
        assert_eq!(device_name_from("my-pc\n"), "my-pc");
        assert_eq!(device_name_from("My-MacBook.local"), "My-MacBook");
        assert_eq!(device_name_from("localhost"), "Copycat device");
        assert_eq!(device_name_from(""), "Copycat device");
        // Whatever this machine is called, it must be found without `HOSTNAME`.
        assert!(!default_device_name().is_empty());
    }
}
