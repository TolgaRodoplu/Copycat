//! Clipboard logic that must not regress.
//!
//! The echo guard is the one to watch: without it, two devices bounce a single
//! copy between each other forever, and the symptom is a saturated network
//! rather than anything obviously wrong with the clipboard.

use copycat_core::clipboard::{hash_of, kind_of, preview_of, EchoGuard};
use copycat_core::state::ClipKind;
use copycat_core::transport::Control;

#[test]
fn echo_guard_suppresses_what_we_wrote() {
    let guard = EchoGuard::default();
    let ours = hash_of(b"https://example.com/invoice");
    let theirs = hash_of(b"something the user typed");

    assert!(
        !guard.contains(&ours),
        "nothing is suppressed to start with"
    );

    guard.remember(&ours);
    assert!(
        guard.contains(&ours),
        "a clip we wrote must not be announced back"
    );
    assert!(!guard.contains(&theirs), "unrelated content is unaffected");
}

#[test]
fn echo_guard_holds_many_hashes() {
    let guard = EchoGuard::default();
    let hashes: Vec<String> = (0..50)
        .map(|i| hash_of(format!("clip {i}").as_bytes()))
        .collect();

    for hash in &hashes {
        guard.remember(hash);
    }
    // A fixed-size ring that dropped the oldest would break the echo guard for
    // a burst of copies, which is exactly when a loop would start.
    for hash in &hashes {
        assert!(guard.contains(hash), "hash fell out of the guard too early");
    }
}

#[test]
fn links_are_told_apart_from_text() {
    assert_eq!(kind_of("https://example.com/menu"), ClipKind::Link);
    assert_eq!(kind_of("http://192.168.0.10:7421/"), ClipKind::Link);
    assert_eq!(
        kind_of("  https://example.com  "),
        ClipKind::Link,
        "trimmed first"
    );

    assert_eq!(kind_of("Café Lumen · 14 Harbor St"), ClipKind::Text);
    assert_eq!(
        kind_of("see https://example.com for details"),
        ClipKind::Text,
        "a sentence containing a URL is still text"
    );
    assert_eq!(
        kind_of("https://"),
        ClipKind::Text,
        "too short to be a real link"
    );
    assert_eq!(
        kind_of("ftp://example.com"),
        ClipKind::Text,
        "only http(s) is a link"
    );
}

#[test]
fn hashing_distinguishes_content() {
    assert_eq!(hash_of(b"same"), hash_of(b"same"), "stable");
    assert_ne!(hash_of(b"same"), hash_of(b"Same"), "case matters");
    assert_ne!(
        hash_of(b"text"),
        hash_of(b"text "),
        "trailing space matters"
    );
    assert_eq!(hash_of(b"x").len(), 64, "32 bytes as hex");
}

#[test]
fn previews_are_one_short_line() {
    assert_eq!(preview_of("  hello   world \n"), "hello world");

    let long = "word ".repeat(200);
    let preview = preview_of(&long);
    assert!(
        preview.chars().count() <= 121,
        "got {} chars",
        preview.chars().count()
    );
    assert!(preview.ends_with('…'), "a truncated preview should say so");
    assert!(!preview.contains('\n'));
}

#[test]
fn previews_do_not_split_a_character() {
    // Truncating by byte offset would panic or produce invalid UTF-8 here.
    let emoji = "🔑".repeat(300);
    let preview = preview_of(&emoji);
    assert!(preview.ends_with('…'));
    assert!(preview.chars().count() <= 121);
}

#[test]
fn a_clip_message_round_trips_over_the_wire() {
    let clip = Control::Clip {
        id: "1760000000000-abcd1234".into(),
        kind: ClipKind::Link,
        mime: "text/plain".into(),
        size: 26,
        hash: hash_of(b"https://example.com/invoice"),
        ts: 1_760_000_000_000,
        text: "https://example.com/invoice".into(),
        preview: "https://example.com/invoice".into(),
    };

    let encoded = serde_json::to_vec(&clip).unwrap();
    let decoded: Control = serde_json::from_slice(&encoded).unwrap();
    assert_eq!(clip, decoded);
}

/// The receiver recomputes the hash and drops a clip that fails. This pins the
/// property that makes that check meaningful.
#[test]
fn a_tampered_clip_fails_its_hash() {
    let original = "https://example.com/invoice";
    let claimed = hash_of(original.as_bytes());
    let tampered = "https://evil.example.com/invoice";

    assert_ne!(hash_of(tampered.as_bytes()), claimed);
}
