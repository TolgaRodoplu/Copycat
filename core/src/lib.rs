//! Copycat core: identity, discovery, transport, clipboard, store.
//!
//! Deliberately free of any Tauri dependency so the desktop app, the mobile
//! app and the mobile share/widget extensions can all link it.

pub mod clipboard;
pub mod discovery;
pub mod fingerprint;
pub mod identity;
pub mod state;
pub mod store;
pub mod sync;
pub mod transport;

/// Re-exported so callers can handle discovery events without depending on
/// mdns-sd directly, and can never end up on a mismatched version.
pub use mdns_sd;

/// Re-exported for the same reason: the app layer drives the accept loop and
/// needs `Endpoint` and `Connection`, and `quinn::rustls` must be the exact
/// version the transport's verifier was built against.
pub use quinn;

/// Re-exported because [`sync::Node::subscribe`] hands back a
/// `tokio::sync::broadcast::Receiver`, so every caller needs its error type.
pub use tokio;
