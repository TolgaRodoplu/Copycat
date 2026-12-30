//! Copy text on one device, paste it on another.
//!
//!     # terminal 1
//!     COPYCAT_DATA_DIR=./.dev/a COPYCAT_NAME="Studio PC" \
//!       cargo run -p copycat-core --example sync -- 4827
//!
//!     # terminal 2
//!     COPYCAT_DATA_DIR=./.dev/b COPYCAT_NAME="MacBook Air" \
//!       cargo run -p copycat-core --example sync -- 4827
//!
//! Confirm the words on both. Then copy anything in any application and
//! watch it appear on the other side. Both instances share this machine's real
//! clipboard, so to see it work here, copy something and read the log; on two
//! machines you simply paste.
//!
//! `COPYCAT_AUTO_APPROVE=1` confirms without prompting. `COPYCAT_JOINING=1` on
//! a fresh data dir starts as a device joining the group, which asks and is
//! answered by the other instance; without it both count as members.
//!
//! `COPYCAT_PORT=28420` listens on a fixed port (one a firewall lets in)
//! instead of one the OS picks.
//!
//! `COPYCAT_EXCLUDE=app1,app2` makes this instance ignore copies made by those
//! processes: with both instances on one machine and one clipboard, it lets
//! only the other one send.

use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use copycat_core::identity::parse_hex_key;
use copycat_core::state::default_device_name;
use copycat_core::sync::{Node, NodeConfig, SyncEvent};

#[tokio::main]
async fn main() -> Result<()> {
    // RUST_LOG=debug to see connection-level detail.
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();

    let code = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "4827".to_string());

    let node = Node::new(NodeConfig {
        data_dir: std::env::var("COPYCAT_DATA_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from(".dev/default")),
        device_name: std::env::var("COPYCAT_NAME").unwrap_or_else(|_| default_device_name()),
        group_code: code.clone(),
        port: std::env::var("COPYCAT_PORT")
            .ok()
            .and_then(|p| p.parse().ok())
            .unwrap_or(0),
        joining: std::env::var("COPYCAT_JOINING").is_ok(),
    })?;

    let state = node.state(Default::default())?;
    println!(
        "this device : {} ({})",
        state.this_device.name,
        node.device_id()
    );
    println!("group code  : {code}");
    println!("quic port   : {}", node.port()?);
    println!("key         : {}", node.key_fingerprint());
    println!("trusted     : {} device(s)", state.devices.len());
    println!(
        "history     : {} clip(s) kept {}",
        state.history.len(),
        state.retention.label()
    );
    println!("watching the clipboard — copy something\n");

    if let Ok(apps) = std::env::var("COPYCAT_EXCLUDE") {
        node.set_excluded_apps(apps.split(',').map(str::to_string).collect())?;
    }

    tokio::spawn(report(node.clone()));

    node.run().await
}

/// Turn node events into log lines. The Tauri app turns the same events
/// into UI updates.
async fn report(node: Arc<Node>) {
    let mut events = node.subscribe();
    let auto_approve = std::env::var("COPYCAT_AUTO_APPROVE").is_ok();

    loop {
        let event = match events.recv().await {
            Ok(event) => event,
            // Lagged: the printer fell behind the node. Nothing to do but
            // carry on from the newest events.
            Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => {
                println!("(dropped {n} events)");
                continue;
            }
            Err(_) => return,
        };

        match event {
            SyncEvent::PeerOnline {
                name,
                addr,
                platform,
                ..
            } => {
                println!("online  {name} [{}] at {addr}", platform.badge())
            }
            SyncEvent::PeerOffline { device_id } => println!("offline {device_id}"),

            SyncEvent::AwaitingApproval {
                name,
                platform,
                fingerprint,
                public_key,
                ..
            } => {
                println!(
                    "\nasked {name} [{}] to approve us\n  words: {fingerprint}\n  (these must match the other screen)",
                    platform.badge()
                );
                answer(&node, &public_key, auto_approve).await;
            }

            SyncEvent::PairingRequested {
                name,
                platform,
                addr,
                fingerprint,
                public_key,
                ..
            } => {
                println!(
                    "\n{name} wants to join\n  {} · {addr}\n  words: {fingerprint}\n  (these must match the other screen)",
                    platform.badge()
                );
                answer(&node, &public_key, auto_approve).await;
            }
            SyncEvent::DevicesChanged => println!("a member told us about a device it approved"),
            SyncEvent::PairingResolved { device_id, outcome } => {
                println!("{outcome:?}: {device_id}\n")
            }

            SyncEvent::ClipSent { hash, peers } => {
                println!("sent    {} to {peers} peer(s)", &hash[..12])
            }
            SyncEvent::ClipReceived { clip } => println!(
                "RECEIVED [{}] {:?} — now on your clipboard",
                clip.kind.tag(),
                clip.preview
            ),
            SyncEvent::ClipSkipped { reason } => println!("skipped — {reason}"),
            SyncEvent::HistoryCleared { by } => println!(
                "history cleared{}",
                by.map(|id| format!(" by {id}")).unwrap_or_default()
            ),
            SyncEvent::Problem { message } => println!("problem: {message}"),
        }
    }
}

async fn answer(node: &Arc<Node>, public_key: &str, auto_approve: bool) {
    let approve = if auto_approve {
        println!("  auto-approving");
        true
    } else {
        ask().await
    };
    let Some(key) = parse_hex_key(public_key) else {
        println!("  malformed key, ignoring");
        return;
    };
    let result = if approve {
        node.approve(&key)
    } else {
        node.deny(&key)
    };
    if let Err(e) = result {
        println!("  could not answer: {e:#}");
    }
}

async fn ask() -> bool {
    print!("  do the words match? [y/N] ");
    tokio::task::spawn_blocking(|| {
        use std::io::{BufRead, Write};
        std::io::stdout().flush().ok();
        let mut line = String::new();
        std::io::stdin().lock().read_line(&mut line).ok();
        matches!(line.trim(), "y" | "Y" | "yes")
    })
    .await
    .unwrap_or(false)
}
