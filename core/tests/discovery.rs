//! Discovery checks that don't need a network.
//!
//! The one that matters most: a record advertising a *different* group must be
//! rejected, and the raw code must never appear in what we broadcast. Both are
//! silent failures if they regress — you'd get a working app that either syncs
//! with strangers or leaks the code to the LAN.

use std::collections::HashSet;

use copycat_core::discovery::{
    group_tag, random_code, sort_addrs, validate_code, Advertisement, Discovery, DiscoveryEvent,
    PROTOCOL_VERSION, SERVICE_TYPE,
};
use copycat_core::identity::{device_id_for, hex_lower, Identity};
use copycat_core::mdns_sd::{IntoTxtProperties, ServiceEvent, TxtProperties};
use copycat_core::state::Platform;

#[test]
fn group_tag_is_stable_and_code_specific() {
    assert_eq!(group_tag("4827"), group_tag("4827"), "same code, same tag");
    assert_ne!(group_tag("4827"), group_tag("4828"));
    assert_eq!(group_tag("4827").len(), 16, "8 bytes as hex");
}

#[test]
fn group_tag_does_not_contain_the_code() {
    // Not proof of preimage resistance — just that we didn't accidentally ship
    // the code itself as the "tag".
    let code = "4827";
    assert!(!group_tag(code).contains(code));
}

#[test]
fn random_codes_are_four_digits_and_spread_out() {
    let mut seen = HashSet::new();
    for _ in 0..500 {
        let code = random_code().unwrap();
        assert_eq!(code.len(), 4, "{code:?}");
        assert!(code.bytes().all(|b| b.is_ascii_digit()), "{code:?}");
        validate_code(&code).unwrap();
        seen.insert(code);
    }
    // 500 draws from 10k: a constant generator or a tiny range would collapse this.
    assert!(
        seen.len() > 400,
        "only {} distinct codes in 500 draws",
        seen.len()
    );
}

#[test]
fn validate_code_rejects_the_obvious_mistakes() {
    for bad in ["", "123", "12345", "abcd", "12 4", "１２３４"] {
        assert!(validate_code(bad).is_err(), "{bad:?} should be rejected");
    }
    assert!(validate_code("0000").is_ok());
}

/// Build the TXT record a peer would advertise.
///
/// `ResolvedService` itself is `#[non_exhaustive]`, so the tests drive
/// `peer_from_txt` instead — same filtering, one less struct to fake.
fn txt_for(
    public_key: &[u8; 32],
    name: &str,
    platform_code: &str,
    tag: &str,
    version: &str,
) -> TxtProperties {
    let props: Vec<(String, String)> = vec![
        ("v".into(), version.into()),
        ("g".into(), tag.into()),
        ("n".into(), name.into()),
        ("p".into(), platform_code.into()),
        ("k".into(), hex_lower(public_key)),
    ];
    props.as_slice().into_txt_properties()
}

const PEER_ADDR: &str = "192.168.0.20:7421";

fn addrs() -> Vec<std::net::SocketAddr> {
    vec![PEER_ADDR.parse().unwrap()]
}

/// A live `Discovery` bound to a throwaway identity, so `classify` has a
/// self-id and a group tag to compare against.
fn discovery_for(tag: &str) -> (Discovery, [u8; 32]) {
    let me = Identity::generate().unwrap();
    let key = me.public_key();
    let ad = Advertisement {
        name: "Studio PC".into(),
        platform: Platform::Windows,
        public_key: key,
        port: 7421,
        group_tag: tag.to_string(),
    };
    let (discovery, _events) = Discovery::start(&ad).expect("mDNS daemon");
    (discovery, key)
}

#[test]
fn accepts_a_peer_in_the_same_group() {
    let tag = group_tag("4827");
    let (discovery, _mine) = discovery_for(&tag);
    let peer_key = [7u8; 32];

    let txt = txt_for(&peer_key, "iPhone 15", "ios", &tag, PROTOCOL_VERSION);
    let peer = discovery
        .peer_from_txt(&txt, addrs())
        .expect("same group, should resolve");

    assert_eq!(peer.name, "iPhone 15");
    assert_eq!(peer.platform, Platform::Ios);
    assert_eq!(peer.public_key, peer_key);
    assert_eq!(peer.device_id, device_id_for(&peer_key));
    assert_eq!(peer.addr().to_string(), PEER_ADDR);

    discovery.shutdown().ok();
}

#[test]
fn rejects_a_peer_from_another_group() {
    let (discovery, _mine) = discovery_for(&group_tag("4827"));

    let txt = txt_for(
        &[7u8; 32],
        "Stranger",
        "lnx",
        &group_tag("9999"),
        PROTOCOL_VERSION,
    );
    assert!(
        discovery.peer_from_txt(&txt, addrs()).is_none(),
        "different code must not resolve"
    );

    discovery.shutdown().ok();
}

#[test]
fn rejects_our_own_advertisement() {
    let tag = group_tag("4827");
    let (discovery, mine) = discovery_for(&tag);

    // Our own record loops back to us because multicast loop is on.
    let txt = txt_for(&mine, "Studio PC", "win", &tag, PROTOCOL_VERSION);
    assert!(
        discovery.peer_from_txt(&txt, addrs()).is_none(),
        "must not discover self"
    );

    discovery.shutdown().ok();
}

#[test]
fn rejects_an_unreadable_or_future_record() {
    let tag = group_tag("4827");
    let (discovery, _mine) = discovery_for(&tag);

    let future = txt_for(&[7u8; 32], "Next-gen", "win", &tag, "99");
    assert!(
        discovery.peer_from_txt(&future, addrs()).is_none(),
        "unknown protocol version"
    );

    // A truncated public key must not be padded or guessed at.
    let props: Vec<(String, String)> = vec![
        ("v".into(), PROTOCOL_VERSION.into()),
        ("g".into(), tag.clone()),
        ("n".into(), "Broken".into()),
        ("p".into(), "win".into()),
        ("k".into(), "deadbeef".into()),
    ];
    let broken: TxtProperties = props.as_slice().into_txt_properties();
    assert!(
        discovery.peer_from_txt(&broken, addrs()).is_none(),
        "short key must be rejected"
    );

    // A record with no group tag at all is not a wildcard match.
    let props: Vec<(String, String)> = vec![
        ("v".into(), PROTOCOL_VERSION.into()),
        ("n".into(), "Tagless".into()),
        ("k".into(), hex_lower(&[7u8; 32])),
    ];
    let tagless: TxtProperties = props.as_slice().into_txt_properties();
    assert!(
        discovery.peer_from_txt(&tagless, addrs()).is_none(),
        "missing group tag must be rejected"
    );

    discovery.shutdown().ok();
}

#[test]
fn classify_reports_departures_by_device_id() {
    let tag = group_tag("4827");
    let (discovery, _mine) = discovery_for(&tag);
    let peer_id = device_id_for(&[7u8; 32]);

    let event = ServiceEvent::ServiceRemoved(
        SERVICE_TYPE.to_string(),
        format!("{peer_id}.{SERVICE_TYPE}"),
    );
    assert_eq!(
        discovery.classify(event),
        Some(DiscoveryEvent::Lost(peer_id))
    );

    // Our own departure is not news.
    let mine = ServiceEvent::ServiceRemoved(
        SERVICE_TYPE.to_string(),
        format!("{}.{SERVICE_TYPE}", discovery.device_id()),
    );
    assert_eq!(discovery.classify(mine), None);

    discovery.shutdown().ok();
}

#[test]
fn a_peer_with_no_address_is_not_a_peer() {
    let tag = group_tag("4827");
    let (discovery, _mine) = discovery_for(&tag);

    let txt = txt_for(&[7u8; 32], "Unreachable", "win", &tag, PROTOCOL_VERSION);
    assert!(discovery.peer_from_txt(&txt, vec![]).is_none());

    discovery.shutdown().ok();
}

/// Real mDNS reports loopback, virtual adapters and the actual LAN all at once,
/// in HashSet order. Dialing the wrong one first is a silent connection failure,
/// so the ranking is worth pinning down.
#[test]
fn routable_addresses_sort_ahead_of_loopback() {
    let given: Vec<std::net::IpAddr> = ["::1", "127.0.0.1", "fe80::1", "192.168.0.30", "8.8.8.8"]
        .iter()
        .map(|a| a.parse().unwrap())
        .collect();

    let ordered: Vec<String> = sort_addrs(given, 7421)
        .iter()
        .map(|a| a.ip().to_string())
        .collect();

    assert_eq!(
        ordered,
        vec!["192.168.0.30", "8.8.8.8", "127.0.0.1"],
        "LAN first, loopback last, and no IPv6 while the transport is IPv4-only"
    );
}

/// The transport binds IPv4 only, so a v6 address is not a slow last resort —
/// it is four seconds of guaranteed timeout. Both must change together.
#[test]
fn ipv6_addresses_are_not_offered() {
    let only_v6: Vec<std::net::IpAddr> = ["::1", "fe80::1", "2001:db8::1"]
        .iter()
        .map(|a| a.parse().unwrap())
        .collect();

    assert!(sort_addrs(only_v6, 7421).is_empty());
}

#[test]
fn address_order_is_stable_across_runs() {
    let ips: Vec<std::net::IpAddr> = ["192.168.0.30", "172.16.0.1", "10.0.0.5"]
        .iter()
        .map(|a| a.parse().unwrap())
        .collect();

    // All three rank equally as private IPv4; the tiebreak must still be total,
    // or the first connection attempt changes between runs.
    let first = sort_addrs(ips.clone(), 7421);
    let reversed: Vec<_> = ips.into_iter().rev().collect();
    assert_eq!(first, sort_addrs(reversed, 7421));
}

#[test]
fn another_version_in_the_same_group_is_reported() {
    let (discovery, _) = discovery_for(&group_tag("4827"));
    let key = Identity::generate().unwrap().public_key();
    let record = |version: &str, code: &str| {
        [
            ("v", version.to_string()),
            ("g", group_tag(code)),
            ("n", "Phone".to_string()),
            ("k", hex_lower(&key)),
        ]
        .as_slice()
        .into_txt_properties()
    };

    let newer = discovery.incompatible_from_txt(&record("999", "4827"));
    assert!(newer.unwrap().newer);
    let older = discovery.incompatible_from_txt(&record("1", "4827"));
    assert!(!older.unwrap().newer);
    for (version, code) in [(PROTOCOL_VERSION, "4827"), ("999", "1111"), ("x", "4827")] {
        let txt = record(version, code);
        assert!(discovery.incompatible_from_txt(&txt).is_none());
    }

    discovery.shutdown().ok();
}
