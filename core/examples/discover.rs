//! Watch Copycat devices appear and disappear on the local network.
//!
//! A check that mDNS works on this machine and network, with no GUI involved.
//!
//!     cargo run -p copycat-core --example discover -- 4827
//!
//! Two on one machine, in separate terminals — the data dir is what keeps their
//! identities apart:
//!
//!     COPYCAT_DATA_DIR=./.dev/a cargo run -p copycat-core --example discover -- 4827
//!     COPYCAT_DATA_DIR=./.dev/b cargo run -p copycat-core --example discover -- 4827
//!
//! Each should print the other. Start a third with a different code and neither
//! should see it.

use std::path::PathBuf;

use copycat_core::discovery::{group_tag, validate_code, Advertisement, Discovery, DiscoveryEvent};
use copycat_core::identity::Identity;
use copycat_core::state::{default_device_name, Platform};

fn main() -> anyhow::Result<()> {
    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("warn")).init();

    let code = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "4827".to_string());
    validate_code(&code)?;

    let dir = std::env::var("COPYCAT_DATA_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(".dev/default"));

    let identity = Identity::load_or_create(&dir)?;
    let name = std::env::var("COPYCAT_NAME").unwrap_or_else(|_| default_device_name());
    let tag = group_tag(&code);

    // This example only discovers; nothing listens, so the advertised port is a
    // placeholder. The `sync` example advertises its real QUIC port.
    let ad = Advertisement {
        name: name.clone(),
        platform: Platform::current(),
        public_key: identity.public_key(),
        port: 7421,
        group_tag: tag.clone(),
    };

    println!("this device : {name} ({})", identity.device_id());
    println!("data dir    : {}", dir.display());
    println!("group code  : {code}  →  tag {tag}");
    println!("listening for peers, Ctrl-C to stop\n");

    let (discovery, events) = Discovery::start(&ad)?;

    for event in events.iter() {
        match discovery.classify(event) {
            Some(DiscoveryEvent::Found(peer)) => {
                let addrs: Vec<String> = peer.addrs.iter().map(|a| a.to_string()).collect();
                println!(
                    "+ {:<24} {:<4} {}  [{}]",
                    peer.name,
                    peer.platform.badge(),
                    addrs.join(", "),
                    peer.device_id
                )
            }
            Some(DiscoveryEvent::Incompatible(other)) => println!(
                "! {:<24} has {} version  [{}]",
                other.name,
                if other.newer { "a newer" } else { "an older" },
                other.device_id
            ),
            Some(DiscoveryEvent::Lost(id)) => println!("- gone: {id}"),
            None => {}
        }
    }

    discovery.shutdown()
}
