//! Checks for the pieces that are easiest to get wrong: fingerprint symmetry (a
//! mismatch here means approval can never succeed) and the retention sweep (an
//! off-by-one here silently deletes clips the user asked to keep).

use copycat_core::fingerprint::{key_groups, pair_words};
use copycat_core::identity::{device_id_for, Identity};
use copycat_core::state::{Clip, ClipKind, Retention};
use copycat_core::store::Store;

const DAY: i64 = 24 * 60 * 60 * 1000;
const NOW: i64 = 1_760_000_000_000;

fn key(seed: u8) -> [u8; 32] {
    [seed; 32]
}

#[test]
fn pair_words_depend_on_both_keys_and_both_numbers() {
    let base = pair_words(&key(1), &key(2), &key(3), &key(4));
    assert_eq!(base, pair_words(&key(1), &key(2), &key(3), &key(4)));
    assert_ne!(base, pair_words(&key(9), &key(2), &key(3), &key(4)));
    assert_ne!(base, pair_words(&key(1), &key(9), &key(3), &key(4)));
    assert_ne!(base, pair_words(&key(1), &key(2), &key(9), &key(4)));
    assert_ne!(base, pair_words(&key(1), &key(2), &key(3), &key(9)));
}

#[test]
fn pair_words_look_like_the_design() {
    let words = pair_words(&key(1), &key(2), &key(3), &key(4));
    let parts: Vec<&str> = words.split(" · ").collect();
    assert_eq!(
        parts.len(),
        3,
        "expected 'color · animal · nn', got {words:?}"
    );
    assert_eq!(
        parts[2].len(),
        2,
        "number should be zero-padded to two digits"
    );
    assert!(parts[2].chars().all(|c| c.is_ascii_digit()));
}

#[test]
fn key_groups_are_four_hex_quads() {
    let groups = key_groups(&key(7));
    let parts: Vec<&str> = groups.split(" · ").collect();
    assert_eq!(parts.len(), 4, "got {groups:?}");
    assert!(parts.iter().all(|p| p.len() == 4
        && p.chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_lowercase())));
}

#[test]
fn identity_round_trips_through_disk() {
    let dir = std::env::temp_dir().join(format!("copycat-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);

    let first = Identity::load_or_create(&dir).expect("create");
    let second = Identity::load_or_create(&dir).expect("reload");

    assert_eq!(
        first.public_key(),
        second.public_key(),
        "key changed on reload"
    );
    assert_eq!(first.device_id(), device_id_for(&first.public_key()));
    assert_eq!(first.device_id().len(), 16, "8 bytes of hex");

    std::fs::remove_dir_all(&dir).ok();
}

fn clip(id: &str, ts: i64) -> Clip {
    Clip {
        id: id.to_string(),
        kind: ClipKind::Text,
        mime: "text/plain".into(),
        size: 4,
        hash: format!("hash-{id}"),
        from: None,
        ts,
        preview: id.to_string(),
        sensitive: false,
    }
}

#[test]
fn sweep_deletes_exactly_what_is_past_the_cutoff() {
    let store = Store::open_in_memory().unwrap();

    // One clip either side of the 7-day line, and one exactly on it.
    store.insert_clip(&clip("fresh", NOW - DAY), None).unwrap();
    store
        .insert_clip(&clip("edge", NOW - 7 * DAY), None)
        .unwrap();
    store
        .insert_clip(&clip("stale", NOW - 8 * DAY), None)
        .unwrap();

    let removed = store.sweep_retention(Retention::Days7, NOW).unwrap();
    assert_eq!(removed, 1, "only the 8-day-old clip is past a 7-day window");

    let kept: Vec<String> = store
        .history(Default::default(), 10)
        .unwrap()
        .into_iter()
        .map(|c| c.id)
        .collect();
    assert_eq!(
        kept,
        vec!["fresh", "edge"],
        "edge clip sits on the cutoff and stays"
    );
}

#[test]
fn forever_sweeps_nothing() {
    let store = Store::open_in_memory().unwrap();
    store
        .insert_clip(&clip("ancient", NOW - 9999 * DAY), None)
        .unwrap();

    assert_eq!(store.sweep_retention(Retention::Forever, NOW).unwrap(), 0);
    assert_eq!(store.history(Default::default(), 10).unwrap().len(), 1);
}

#[test]
fn consecutive_identical_clips_are_deduped() {
    let store = Store::open_in_memory().unwrap();
    let mut again = clip("second", NOW + 1);
    again.hash = clip("first", NOW).hash.clone();

    assert!(store.insert_clip(&clip("first", NOW), None).unwrap());
    assert!(
        !store.insert_clip(&again, None).unwrap(),
        "same hash as latest"
    );
    assert!(store.insert_clip(&clip("third", NOW + 2), None).unwrap());
}

#[test]
fn denied_key_stays_blocked_for_ten_minutes() {
    let store = Store::open_in_memory().unwrap();
    let peer = key(42);

    store
        .record_request(
            &peer,
            "Galaxy Tab S9",
            copycat_core::state::Platform::Android,
            "192.168.0.20",
            NOW,
        )
        .unwrap();
    assert!(!store.is_blocked(&peer, NOW).unwrap());

    store.block(&peer, NOW).unwrap();
    assert!(
        store.is_blocked(&peer, NOW + 9 * 60 * 1000).unwrap(),
        "still blocked at 9min"
    );
    assert!(
        !store.is_blocked(&peer, NOW + 11 * 60 * 1000).unwrap(),
        "clear after 10min"
    );
}

/// A database from a build that still synced images and files: opening it must
/// drop their rows, columns and setting, and keep every text clip.
#[test]
fn opening_an_older_database_drops_image_and_file_clips() {
    let dir = std::env::temp_dir().join(format!("copycat-migrate-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("copycat.db");

    {
        let old = rusqlite::Connection::open(&path).unwrap();
        old.execute_batch(
            "CREATE TABLE history (
                id TEXT PRIMARY KEY, kind TEXT NOT NULL, mime TEXT NOT NULL,
                size INTEGER NOT NULL, hash TEXT NOT NULL, from_device TEXT,
                ts INTEGER NOT NULL, preview TEXT NOT NULL DEFAULT '',
                sensitive INTEGER NOT NULL DEFAULT 0, body BLOB, thumbnail BLOB,
                name TEXT, transferred INTEGER NOT NULL DEFAULT 0,
                complete INTEGER NOT NULL DEFAULT 1
            );
            CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
            INSERT INTO history (id, kind, mime, size, hash, ts, preview, body)
                VALUES ('t', 'text', 'text/plain', 5, 'h1', 3, 'hello', x'68656c6c6f');
            INSERT INTO history (id, kind, mime, size, hash, ts, preview, thumbnail)
                VALUES ('i', 'image', 'image/png', 9, 'h2', 2, 'Image', x'00');
            INSERT INTO history (id, kind, mime, size, hash, ts, preview, name)
                VALUES ('f', 'file', 'application/octet-stream', 9, 'h3', 1, 'a.pdf', 'a.pdf');
            INSERT INTO settings VALUES ('auto_sync_files', '0'), ('paused_all', '1');",
        )
        .unwrap();
    }

    let store = Store::open(&path).unwrap();
    let history = store.history(Default::default(), 10).unwrap();
    assert_eq!(history.len(), 1, "only the text clip is left");
    assert_eq!(history[0].id, "t");
    assert_eq!(
        store.clip_body("t").unwrap().as_deref(),
        Some(&b"hello"[..])
    );
    assert_eq!(store.get_setting("auto_sync_files").unwrap(), None);
    assert_eq!(
        store.get_setting("paused_all").unwrap().as_deref(),
        Some("1"),
        "other settings are kept"
    );
    drop(store);

    let columns: Vec<String> = {
        let conn = rusqlite::Connection::open(&path).unwrap();
        let mut stmt = conn
            .prepare("SELECT name FROM pragma_table_info('history')")
            .unwrap();
        stmt.query_map([], |r| r.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    for gone in ["thumbnail", "name", "transferred", "complete"] {
        assert!(!columns.iter().any(|c| c == gone), "{gone} is still there");
    }

    // Opening again is a no-op, not an error.
    Store::open(&path).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}
