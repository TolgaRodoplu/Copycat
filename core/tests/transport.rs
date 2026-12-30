//! Transport and pairing, over real QUIC on loopback.
//!
//! These are the tests worth having in the whole project. Every one of them
//! fails open if the pinning logic regresses — you would get an app that syncs
//! your clipboard to a stranger and looks completely normal doing it.

use std::sync::Arc;
use std::time::Duration;

use copycat_core::clipboard::{hash_of, MAX_TEXT};
use copycat_core::fingerprint::pair_commitment;
use copycat_core::identity::{device_id_for, hex_lower, Identity};
use copycat_core::quinn;
use copycat_core::state::{ClipKind, Platform};
use copycat_core::transport::{
    accept_join, admit, answer_join, offer_join, peer_key, public_key_from_cert, read_control,
    receive_pairing, send_on, write_control, Admitted, Control, Transport, TrustStore, MAX_MESSAGE,
    MAX_PAIRING_MESSAGE,
};

/// A device: its identity, its endpoint, and the keys it trusts.
struct Device {
    identity: Identity,
    transport: Transport,
    trust: Arc<TrustStore>,
}

impl Device {
    fn new() -> Self {
        let identity = Identity::generate().unwrap();
        let trust = Arc::new(TrustStore::default());
        // Port 0: the OS picks, and the test learns it from `addr()`.
        let transport = Transport::bind(&identity, trust.clone(), 0).unwrap();
        Self {
            identity,
            transport,
            trust,
        }
    }

    fn addr(&self) -> std::net::SocketAddr {
        let port = self.transport.port().unwrap();
        (std::net::Ipv4Addr::LOCALHOST, port).into()
    }

    fn key(&self) -> [u8; 32] {
        self.identity.public_key()
    }

    /// `quinn::Endpoint` is cheap to clone, so a spawned accept loop can own one
    /// without moving the whole device.
    fn endpoint(&self) -> quinn::Endpoint {
        self.transport.endpoint().clone()
    }
}

/// Accept exactly one connection and hand it back.
async fn accept_one(endpoint: quinn::Endpoint) -> quinn::Connection {
    endpoint.accept().await.unwrap().await.unwrap()
}

#[test]
fn the_certificate_carries_the_identity_key() {
    let identity = Identity::generate().unwrap();
    let (cert, _key) = identity.quic_credentials().unwrap();

    assert_eq!(
        public_key_from_cert(&cert),
        Some(identity.public_key()),
        "the key extracted from the cert must be the identity key"
    );
}

#[test]
fn a_certificate_without_an_ed25519_key_is_rejected() {
    assert_eq!(public_key_from_cert(b"not a certificate at all"), None);
    assert_eq!(public_key_from_cert(&[]), None);
    // The SPKI header present but truncated before the 32 key bytes.
    let truncated = [
        0x30, 0x2a, 0x30, 0x05, 0x06, 0x03, 0x2b, 0x65, 0x70, 0x03, 0x21, 0x00, 0xde, 0xad,
    ];
    assert_eq!(public_key_from_cert(&truncated), None);
}

#[tokio::test]
async fn a_taken_port_falls_back_to_a_free_one() {
    let first = Device::new();
    let taken = first.transport.port().unwrap();

    let identity = Identity::generate().unwrap();
    let second = Transport::bind(&identity, Arc::new(TrustStore::default()), taken).unwrap();

    assert_ne!(second.port().unwrap(), taken);
}

#[tokio::test]
async fn an_unknown_device_is_admitted_only_for_pairing() {
    let alice = Device::new();
    let bob = Device::new();

    let alice_trust = alice.trust.clone();
    let alice_ep = alice.endpoint();
    let accept = tokio::spawn(async move {
        let conn = accept_one(alice_ep).await;
        admit(&alice_trust, &conn).unwrap()
    });

    let _conn = bob
        .transport
        .connect_for_pairing(alice.addr())
        .await
        .expect("an unknown device must be able to reach the listener");

    let verdict = accept.await.unwrap();
    assert_eq!(
        verdict,
        Admitted::Pairing {
            public_key: bob.key(),
            device_id: device_id_for(&bob.key()),
        },
        "an unpinned key must be admitted for pairing only"
    );
    assert!(!verdict.is_trusted());
}

#[tokio::test]
async fn a_pinned_device_is_admitted_as_trusted() {
    let alice = Device::new();
    let bob = Device::new();

    // The state after a human approved Bob on Alice.
    alice.trust.pin(bob.key());
    bob.trust.pin(alice.key());

    let alice_trust = alice.trust.clone();
    let alice_ep = alice.endpoint();
    let accept = tokio::spawn(async move {
        let conn = accept_one(alice_ep).await;
        admit(&alice_trust, &conn).unwrap()
    });

    bob.transport
        .connect(alice.addr())
        .await
        .expect("a pinned peer must connect");

    assert!(accept.await.unwrap().is_trusted());
}

#[tokio::test]
async fn we_refuse_to_dial_a_peer_we_have_not_pinned() {
    let alice = Device::new();
    let bob = Device::new();

    // Alice trusts Bob, but Bob has not pinned Alice — so Bob's *outbound*
    // verifier must refuse her, even though her listener would accept him.
    alice.trust.pin(bob.key());

    let alice_ep = alice.endpoint();
    let _accept = tokio::spawn(async move {
        if let Some(incoming) = alice_ep.accept().await {
            let _ = incoming.await;
        }
    });

    let result = bob.transport.connect(alice.addr()).await;
    assert!(
        result.is_err(),
        "connect() must not talk to a server whose key we never pinned"
    );
}

#[tokio::test]
async fn pinning_takes_effect_without_rebinding() {
    let alice = Device::new();
    let bob = Device::new();
    alice.trust.pin(bob.key());

    let alice_addr = alice.addr();
    let alice_key = alice.key();
    let alice_ep = alice.endpoint();
    let _accept = tokio::spawn(async move {
        while let Some(incoming) = alice_ep.accept().await {
            let _ = incoming.await;
        }
    });

    // Bob has not pinned Alice yet, so his own verifier refuses her — with the
    // listener already running, this is a real rejection, not a timeout.
    assert!(bob.transport.connect(alice_addr).await.is_err());

    // Approval arrives mid-session, with the endpoint already bound.
    bob.trust.pin(alice_key);

    assert!(
        bob.transport.connect(alice_addr).await.is_ok(),
        "a freshly pinned key must work on the live endpoint"
    );
}

#[tokio::test]
async fn both_sides_see_the_same_three_words() {
    let alice = Device::new();
    let bob = Device::new();
    let (alice_key, bob_key) = (alice.key(), bob.key());

    let mut seen = std::collections::HashSet::new();
    for _ in 0..3 {
        let alice_ep = alice.endpoint();
        let accept = tokio::spawn(async move {
            let conn = accept_one(alice_ep).await;
            let msg = receive_pairing(&conn).await.unwrap();
            let attempt = accept_join(&conn, &msg).unwrap();
            let words = answer_join(&conn, &alice_key, &attempt).await.unwrap();
            (attempt, words)
        });

        let conn = bob
            .transport
            .connect_for_pairing(alice.addr())
            .await
            .unwrap();
        let bobs = offer_join(&conn, &bob_key, "Galaxy Tab S9", Platform::Android, false)
            .await
            .unwrap();
        let (attempt, alices) = accept.await.unwrap();

        assert_eq!(attempt.name, "Galaxy Tab S9");
        assert_eq!(attempt.platform, Platform::Android);
        assert_eq!(attempt.public_key, bob_key, "the key TLS authenticated");
        assert_eq!(bobs, alices, "the two screens must show the same words");
        seen.insert(bobs);
    }
    // Words fixed by the keys could be searched for in advance.
    assert!(seen.len() > 1, "the same two devices always get {seen:?}");
}

/// The asking side is bound to the number it promised. Without the check it
/// could wait for the other side's and then pick one giving the words it wants.
#[tokio::test]
async fn a_number_other_than_the_promised_one_is_refused() {
    let alice = Device::new();
    let bob = Device::new();
    let (alice_key, bob_key) = (alice.key(), bob.key());

    let alice_ep = alice.endpoint();
    let accept = tokio::spawn(async move {
        let conn = accept_one(alice_ep).await;
        let msg = receive_pairing(&conn).await.unwrap();
        let attempt = accept_join(&conn, &msg).unwrap();
        answer_join(&conn, &alice_key, &attempt).await
    });

    let conn = bob
        .transport
        .connect_for_pairing(alice.addr())
        .await
        .unwrap();
    let request = Control::JoinRequest {
        public_key: hex_lower(&bob_key),
        name: "Mallory".into(),
        platform: Platform::Linux,
        member: false,
        commitment: hex_lower(&pair_commitment(&bob_key, &alice_key, &[1; 32])),
    };
    send_on(&conn, &request).await.unwrap();
    assert!(matches!(
        receive_pairing(&conn).await.unwrap(),
        Control::JoinChallenge { .. }
    ));
    let reveal = Control::JoinReveal {
        nonce: hex_lower(&[2; 32]),
    };
    send_on(&conn, &reveal).await.unwrap();

    assert!(accept.await.unwrap().is_err());
}

#[tokio::test]
async fn a_join_request_cannot_claim_someone_elses_key() {
    let alice = Device::new();
    let bob = Device::new();
    let victim = Identity::generate().unwrap();

    let alice_ep = alice.endpoint();
    let accept = tokio::spawn(async move {
        let conn = accept_one(alice_ep).await;
        let mut recv = conn.accept_uni().await.unwrap();
        let msg = read_control(&mut recv, MAX_PAIRING_MESSAGE).await.unwrap();
        accept_join(&conn, &msg)
    });

    let conn = bob
        .transport
        .connect_for_pairing(alice.addr())
        .await
        .unwrap();
    let mut send = conn.open_uni().await.unwrap();
    write_control(
        &mut send,
        &Control::JoinRequest {
            // Bob holds his own private key but claims to be someone else, to
            // get the victim's fingerprint shown on Alice's screen.
            public_key: hex_lower(&victim.public_key()),
            name: "Totally Legit".into(),
            platform: Platform::Windows,
            member: false,
            commitment: "00".repeat(32),
        },
    )
    .await
    .unwrap();
    send.finish().unwrap();

    assert!(
        accept.await.unwrap().is_err(),
        "a claimed key that TLS did not authenticate must be rejected"
    );
}

#[tokio::test]
async fn a_pairing_connection_cannot_send_anything_but_a_join_request() {
    let alice = Device::new();
    let bob = Device::new();

    let alice_ep = alice.endpoint();
    let accept = tokio::spawn(async move {
        let conn = accept_one(alice_ep).await;
        let mut recv = conn.accept_uni().await.unwrap();
        let msg = read_control(&mut recv, MAX_PAIRING_MESSAGE).await.unwrap();
        accept_join(&conn, &msg)
    });

    let conn = bob
        .transport
        .connect_for_pairing(alice.addr())
        .await
        .unwrap();
    let mut send = conn.open_uni().await.unwrap();
    write_control(&mut send, &Control::Ping).await.unwrap();
    send.finish().unwrap();

    assert!(
        accept.await.unwrap().is_err(),
        "Ping on a pairing connection must be refused, not answered"
    );
}

#[tokio::test]
async fn the_authenticated_key_is_readable_from_the_connection() {
    let alice = Device::new();
    let bob = Device::new();
    alice.trust.pin(bob.key());
    bob.trust.pin(alice.key());

    let bob_key = bob.key();
    let alice_ep = alice.endpoint();
    let accept = tokio::spawn(async move {
        let conn = accept_one(alice_ep).await;
        peer_key(&conn).unwrap()
    });

    bob.transport.connect(alice.addr()).await.unwrap();
    assert_eq!(accept.await.unwrap(), bob_key);
}

#[tokio::test]
async fn an_oversized_control_message_is_refused_before_allocation() {
    let alice = Device::new();
    let bob = Device::new();

    let alice_ep = alice.endpoint();
    let accept = tokio::spawn(async move {
        let conn = accept_one(alice_ep).await;
        let mut recv = conn.accept_uni().await.unwrap();
        read_control(&mut recv, MAX_PAIRING_MESSAGE).await
    });

    let conn = bob
        .transport
        .connect_for_pairing(alice.addr())
        .await
        .unwrap();
    let mut send = conn.open_uni().await.unwrap();
    // Claim 1 GiB before sending any of it.
    send.write_all(&(1024u32 * 1024 * 1024).to_be_bytes())
        .await
        .unwrap();
    send.finish().unwrap();

    let result = tokio::time::timeout(Duration::from_secs(5), accept).await;
    match result {
        Ok(joined) => assert!(
            joined.unwrap().is_err(),
            "oversized length must be rejected"
        ),
        Err(_) => panic!("read_control hung instead of rejecting an oversized length"),
    }
}

/// A trusted peer's clip at the full text limit must arrive, even when every
/// character is one JSON writes as a six-byte escape.
#[tokio::test]
async fn a_trusted_peer_can_send_the_largest_text_clip() {
    let alice = Device::new();
    let bob = Device::new();
    alice.trust.pin(bob.key());
    bob.trust.pin(alice.key());

    for text in [
        "a line of ordinary text\n".repeat(MAX_TEXT / 24),
        "\u{1}".repeat(MAX_TEXT),
    ] {
        let clip = Control::Clip {
            id: "1760000000000-abcd1234".into(),
            kind: ClipKind::Text,
            mime: "text/plain".into(),
            size: text.len() as u64,
            hash: hash_of(text.as_bytes()),
            ts: 1_760_000_000_000,
            text: text.clone(),
            preview: String::new(),
        };

        let alice_ep = alice.endpoint();
        let accept = tokio::spawn(async move {
            let conn = accept_one(alice_ep).await;
            let mut recv = conn.accept_uni().await.unwrap();
            read_control(&mut recv, MAX_MESSAGE).await
        });

        let conn = bob.transport.connect(alice.addr()).await.unwrap();
        let mut send = conn.open_uni().await.unwrap();
        write_control(&mut send, &clip).await.unwrap();
        send.finish().unwrap();

        assert_eq!(accept.await.unwrap().unwrap(), clip);
    }
}

/// The larger limit is for trusted peers only: a device that has not been
/// approved still gets 64 KB.
#[tokio::test]
async fn a_pairing_message_is_still_capped_at_64_kb() {
    let alice = Device::new();
    let bob = Device::new();

    let alice_ep = alice.endpoint();
    let accept = tokio::spawn(async move {
        let conn = accept_one(alice_ep).await;
        let mut recv = conn.accept_uni().await.unwrap();
        read_control(&mut recv, MAX_PAIRING_MESSAGE).await
    });

    let conn = bob
        .transport
        .connect_for_pairing(alice.addr())
        .await
        .unwrap();
    let mut send = conn.open_uni().await.unwrap();
    let name = "x".repeat(MAX_PAIRING_MESSAGE);
    write_control(
        &mut send,
        &Control::JoinRequest {
            public_key: hex_lower(&bob.key()),
            name,
            platform: Platform::Linux,
            member: false,
            commitment: "00".repeat(32),
        },
    )
    .await
    .unwrap();
    send.finish().unwrap();

    assert!(accept.await.unwrap().is_err());
}
