//! Local SQLite: trusted devices, clip history, pending/blocked peers, settings.
//!
//! Nothing here reaches the network. The store is the single source of truth for
//! what this device trusts and remembers.

use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use anyhow::{Context, Result};
use rusqlite::{params, Connection, OptionalExtension};

use crate::state::{Clip, ClipKind, Device, Filter, Millis, Platform, Retention};

const SCHEMA: &str = "
PRAGMA journal_mode = WAL;
PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS devices (
    id          TEXT PRIMARY KEY,
    name        TEXT NOT NULL,
    platform    TEXT NOT NULL,
    ip          TEXT,
    public_key  BLOB NOT NULL UNIQUE,
    sync_on     INTEGER NOT NULL DEFAULT 1,
    last_seen   INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS history (
    id          TEXT PRIMARY KEY,
    kind        TEXT NOT NULL,
    mime        TEXT NOT NULL,
    size        INTEGER NOT NULL,
    hash        TEXT NOT NULL,
    from_device TEXT,
    ts          INTEGER NOT NULL,
    preview     TEXT NOT NULL DEFAULT '',
    sensitive   INTEGER NOT NULL DEFAULT 0,
    body        BLOB
);

CREATE INDEX IF NOT EXISTS history_ts   ON history (ts DESC);
CREATE INDEX IF NOT EXISTS history_hash ON history (hash);

-- Peers that asked to join, plus peers we denied. A denied key stays blocked
-- until `blocked_until`, so a rejected device cannot re-prompt immediately.
-- Keys that left the group, to tell members that were away at the time. A device
-- gets a new key when it leaves, so none of these ever comes back.
CREATE TABLE IF NOT EXISTS departed (
    public_key BLOB PRIMARY KEY
);

CREATE TABLE IF NOT EXISTS pending (
    public_key    BLOB PRIMARY KEY,
    name          TEXT NOT NULL,
    platform      TEXT NOT NULL,
    ip            TEXT NOT NULL,
    requested_at  INTEGER NOT NULL,
    blocked_until INTEGER
);

CREATE TABLE IF NOT EXISTS settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
";

pub struct Store {
    db: Mutex<Connection>,
}

// Limitation: one connection behind one mutex. Clipboard traffic is a handful of
// small writes per minute, so contention is not a real concern; a connection
// pool (r2d2) is the upgrade if that ever changes.
impl Store {
    fn conn(&self) -> MutexGuard<'_, Connection> {
        // A poisoned lock means another thread panicked mid-query. Recovering
        // the guard is safe here: every method takes the lock, runs one
        // self-contained statement, and drops it.
        self.db.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("creating {}", parent.display()))?;
        }
        let conn = Connection::open(path).with_context(|| format!("opening {}", path.display()))?;
        conn.execute_batch(SCHEMA).context("applying schema")?;
        let store = Self {
            db: Mutex::new(conn),
        };
        store.migrate();
        Ok(store)
    }

    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        conn.execute_batch(SCHEMA).context("applying schema")?;
        Ok(Self {
            db: Mutex::new(conn),
        })
    }

    /// Clear out what earlier builds stored for image and file clips, which
    /// Copycat no longer syncs: their rows, the columns only they used, and
    /// their setting.
    ///
    /// Every statement is safe to repeat, and "no such column" is the expected
    /// outcome on every launch after the first — so each is attempted and its
    /// failure ignored. Anything that cannot be repeated like this will need a
    /// real version counter.
    fn migrate(&self) {
        const STATEMENTS: &[&str] = &[
            "DELETE FROM history WHERE kind IN ('image', 'file')",
            "ALTER TABLE history DROP COLUMN thumbnail",
            "ALTER TABLE history DROP COLUMN name",
            "ALTER TABLE history DROP COLUMN transferred",
            "ALTER TABLE history DROP COLUMN complete",
            "DELETE FROM settings WHERE key = 'auto_sync_files'",
        ];
        let conn = self.conn();
        for statement in STATEMENTS {
            let _ = conn.execute(statement, []);
        }
    }

    // ---- settings ----

    pub fn get_setting(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn()
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                params![key],
                |r| r.get(0),
            )
            .optional()?)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.conn().execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    pub fn retention(&self) -> Result<Retention> {
        Ok(match self.get_setting("retention")?.as_deref() {
            Some("day1") => Retention::Day1,
            Some("days30") => Retention::Days30,
            Some("forever") => Retention::Forever,
            _ => Retention::Days7,
        })
    }

    pub fn set_retention(&self, r: Retention) -> Result<()> {
        self.set_setting(
            "retention",
            match r {
                Retention::Day1 => "day1",
                Retention::Days7 => "days7",
                Retention::Days30 => "days30",
                Retention::Forever => "forever",
            },
        )
    }

    // ---- devices ----

    pub fn upsert_device(&self, d: &Device, public_key: &[u8; 32]) -> Result<()> {
        self.conn().execute(
            "INSERT INTO devices (id, name, platform, ip, public_key, sync_on, last_seen)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT (id) DO UPDATE SET
                name = excluded.name,
                platform = excluded.platform,
                ip = excluded.ip,
                sync_on = excluded.sync_on,
                last_seen = excluded.last_seen",
            params![
                d.id,
                d.name,
                platform_str(d.platform),
                d.ip,
                &public_key[..],
                d.sync_on,
                d.last_seen
            ],
        )?;
        Ok(())
    }

    /// Trusted devices. `online` is runtime state and always comes back false —
    /// the discovery layer fills it in.
    pub fn devices(&self) -> Result<Vec<Device>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id, name, platform, ip, public_key, sync_on, last_seen
             FROM devices ORDER BY name COLLATE NOCASE",
        )?;
        let rows = stmt.query_map([], |r| {
            let key: Vec<u8> = r.get(4)?;
            Ok(Device {
                id: r.get(0)?,
                name: r.get(1)?,
                platform: platform_from(&r.get::<_, String>(2)?),
                ip: r.get(3)?,
                public_key: crate::identity::hex_lower(&key),
                sync_on: r.get(5)?,
                online: false,
                last_seen: r.get(6)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// A clip just went to or came from this device: what "synced N ago" shows.
    pub fn touch_device(&self, id: &str, at: Millis) -> Result<()> {
        self.conn().execute(
            "UPDATE devices SET last_seen = ?2 WHERE id = ?1",
            params![id, at],
        )?;
        Ok(())
    }

    /// Where this device was last reached, `ip:port`. A fallback for when
    /// discovery has not seen it (yet): see `Node::connection_to`.
    pub fn set_device_ip(&self, id: &str, addr: &str) -> Result<()> {
        self.conn().execute(
            "UPDATE devices SET ip = ?2 WHERE id = ?1",
            params![id, addr],
        )?;
        Ok(())
    }

    pub fn set_device_sync(&self, id: &str, on: bool) -> Result<()> {
        self.conn().execute(
            "UPDATE devices SET sync_on = ?2 WHERE id = ?1",
            params![id, on],
        )?;
        Ok(())
    }

    pub fn rename_device(&self, id: &str, name: &str) -> Result<()> {
        self.conn().execute(
            "UPDATE devices SET name = ?2 WHERE id = ?1",
            params![id, name],
        )?;
        Ok(())
    }

    /// Removing a device drops the pin, so it must be approved again to return.
    pub fn remove_device(&self, id: &str) -> Result<()> {
        self.conn()
            .execute("DELETE FROM devices WHERE id = ?1", params![id])?;
        Ok(())
    }

    /// The pinned key for a peer, which is what the transport layer authenticates against.
    pub fn pinned_key(&self, id: &str) -> Result<Option<[u8; 32]>> {
        let key: Option<Vec<u8>> = self
            .conn()
            .query_row(
                "SELECT public_key FROM devices WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()?;
        match key {
            Some(k) => Ok(Some(k.try_into().map_err(|_| {
                anyhow::anyhow!("stored key for {id} is not 32 bytes")
            })?)),
            None => Ok(None),
        }
    }

    // ---- history ----

    /// Record a clip. Returns false if an identical clip is already the most
    /// recent entry — the dedupe guard for a clipboard that re-reports the same
    /// content.
    pub fn insert_clip(&self, clip: &Clip, body: Option<&[u8]>) -> Result<bool> {
        let latest: Option<String> = self
            .conn()
            .query_row(
                "SELECT hash FROM history ORDER BY ts DESC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .optional()?;
        if latest.as_deref() == Some(clip.hash.as_str()) {
            return Ok(false);
        }

        self.conn().execute(
            "INSERT INTO history
                (id, kind, mime, size, hash, from_device, ts, preview, sensitive, body)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                clip.id,
                clip.kind.as_str(),
                clip.mime,
                clip.size as i64,
                clip.hash,
                clip.from,
                clip.ts,
                clip.preview,
                clip.sensitive,
                body,
            ],
        )?;
        Ok(true)
    }

    /// One clip by id.
    pub fn clip(&self, clip_id: &str) -> Result<Option<Clip>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id, kind, mime, size, hash, from_device, ts, preview, sensitive
             FROM history WHERE id = ?1",
        )?;
        let mut rows = stmt.query_map(params![clip_id], read_clip)?;
        match rows.next() {
            Some(clip) => Ok(Some(clip?)),
            None => Ok(None),
        }
    }

    pub fn history(&self, filter: Filter, limit: usize) -> Result<Vec<Clip>> {
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT id, kind, mime, size, hash, from_device, ts, preview, sensitive
             FROM history ORDER BY ts DESC",
        )?;
        let rows = stmt.query_map([], read_clip)?;

        let mut out = Vec::new();
        for clip in rows {
            let clip = clip?;
            if filter.accepts(clip.kind) {
                out.push(clip);
                if out.len() == limit {
                    break;
                }
            }
        }
        Ok(out)
    }

    pub fn clip_body(&self, id: &str) -> Result<Option<Vec<u8>>> {
        Ok(self
            .conn()
            .query_row("SELECT body FROM history WHERE id = ?1", params![id], |r| {
                r.get(0)
            })
            .optional()?
            .flatten())
    }

    /// Delete clips past the retention window. Returns how many went.
    pub fn sweep_retention(&self, retention: Retention, now: Millis) -> Result<usize> {
        let Some(cutoff) = retention.cutoff(now) else {
            return Ok(0);
        };
        Ok(self
            .conn()
            .execute("DELETE FROM history WHERE ts < ?1", params![cutoff])?)
    }

    pub fn clear_history(&self) -> Result<usize> {
        Ok(self.conn().execute("DELETE FROM history", [])?)
    }

    /// Delete clips at or before `before`, for an incoming purge.
    pub fn clear_history_before(&self, before: Millis) -> Result<usize> {
        Ok(self
            .conn()
            .execute("DELETE FROM history WHERE ts <= ?1", params![before])?)
    }

    pub fn record_departed(&self, public_key: &[u8; 32]) -> Result<()> {
        self.conn().execute(
            "INSERT OR IGNORE INTO departed (public_key) VALUES (?1)",
            params![&public_key[..]],
        )?;
        Ok(())
    }

    pub fn departed(&self) -> Result<Vec<[u8; 32]>> {
        let conn = self.conn();
        let mut stmt = conn.prepare("SELECT public_key FROM departed")?;
        let keys = stmt.query_map([], |r| r.get(0))?;
        Ok(keys.collect::<rusqlite::Result<_>>()?)
    }

    /// Forget the group: its devices, their requests and the settings in
    /// `keys`. All or nothing, since half of it would leave a device that
    /// trusts a group it is no longer in. History stays, and so does `own`, the
    /// key this device used: if it comes back, it can clear its old entry.
    pub fn forget_group(&self, own: &[u8; 32], keys: &[&str]) -> Result<()> {
        let mut conn = self.conn();
        let tx = conn.transaction()?;
        tx.execute("DELETE FROM devices", [])?;
        tx.execute("DELETE FROM pending", [])?;
        tx.execute("DELETE FROM departed", [])?;
        tx.execute(
            "INSERT INTO departed (public_key) VALUES (?1)",
            params![&own[..]],
        )?;
        for key in keys {
            tx.execute("DELETE FROM settings WHERE key = ?1", params![key])?;
        }
        tx.commit()?;
        Ok(())
    }

    // ---- pending / blocked ----

    pub fn record_request(
        &self,
        public_key: &[u8; 32],
        name: &str,
        platform: Platform,
        ip: &str,
        now: Millis,
    ) -> Result<()> {
        self.conn().execute(
            "INSERT INTO pending (public_key, name, platform, ip, requested_at)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (public_key) DO UPDATE SET
                name = excluded.name,
                ip = excluded.ip,
                requested_at = excluded.requested_at",
            params![&public_key[..], name, platform_str(platform), ip, now],
        )?;
        Ok(())
    }

    /// Deny blocks the key for ten minutes.
    pub fn block(&self, public_key: &[u8; 32], now: Millis) -> Result<()> {
        const TEN_MINUTES: Millis = 10 * 60 * 1000;
        self.conn().execute(
            "UPDATE pending SET blocked_until = ?2 WHERE public_key = ?1",
            params![&public_key[..], now + TEN_MINUTES],
        )?;
        Ok(())
    }

    pub fn is_blocked(&self, public_key: &[u8; 32], now: Millis) -> Result<bool> {
        let until: Option<Option<Millis>> = self
            .conn()
            .query_row(
                "SELECT blocked_until FROM pending WHERE public_key = ?1",
                params![&public_key[..]],
                |r| r.get(0),
            )
            .optional()?;
        Ok(matches!(until, Some(Some(t)) if t > now))
    }

    pub fn clear_request(&self, public_key: &[u8; 32]) -> Result<()> {
        self.conn().execute(
            "DELETE FROM pending WHERE public_key = ?1",
            params![&public_key[..]],
        )?;
        Ok(())
    }
}

/// Build a [`Clip`] from a row. Every query that selects clips uses this, so
/// their column lists must stay in step with it.
fn read_clip(r: &rusqlite::Row<'_>) -> rusqlite::Result<Clip> {
    Ok(Clip {
        id: r.get(0)?,
        kind: ClipKind::parse(&r.get::<_, String>(1)?).unwrap_or(ClipKind::Text),
        mime: r.get(2)?,
        size: r.get::<_, i64>(3)? as u64,
        hash: r.get(4)?,
        from: r.get(5)?,
        ts: r.get(6)?,
        preview: r.get(7)?,
        sensitive: r.get(8)?,
    })
}

fn platform_str(p: Platform) -> &'static str {
    match p {
        Platform::Windows => "windows",
        Platform::MacOs => "macos",
        Platform::Linux => "linux",
        Platform::Ios => "ios",
        Platform::Android => "android",
    }
}

fn platform_from(s: &str) -> Platform {
    match s {
        "windows" => Platform::Windows,
        "macos" => Platform::MacOs,
        "ios" => Platform::Ios,
        "android" => Platform::Android,
        _ => Platform::Linux,
    }
}
