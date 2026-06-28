//! Local viewed-state persistence (SQLite). There is NO GitHub representation for
//! per-hunk "viewed" — this is the authoritative store for it.

use std::path::Path;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::Result;
use rusqlite::Connection;
use serde::Serialize;

use crate::hunk_key::HunkKeys;

pub struct Store {
    conn: Mutex<Connection>,
}

/// Resolved per-hunk view status for a freshly-fetched PR.
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ViewState {
    /// Confirmed viewed (exact context match, or unambiguous content match).
    Viewed,
    /// Content matches a previously-viewed hunk but is ambiguous — ask the user to re-confirm.
    Reconfirm,
    Unviewed,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS viewed (
                user_login          TEXT    NOT NULL,
                pr_number           INTEGER NOT NULL,
                file_path           TEXT    NOT NULL,
                content_hash        TEXT    NOT NULL,
                context_hash        TEXT    NOT NULL,
                viewed              INTEGER NOT NULL DEFAULT 1,
                first_seen_head_sha TEXT    NOT NULL,
                last_seen_head_sha  TEXT    NOT NULL,
                viewed_at           INTEGER NOT NULL,
                PRIMARY KEY (user_login, pr_number, file_path, context_hash)
             );
             CREATE INDEX IF NOT EXISTS idx_content
                ON viewed (user_login, pr_number, file_path, content_hash);",
        )?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    /// Set (or clear) the viewed flag for one hunk (per user), keyed by its context_hash.
    pub fn set_viewed(
        &self,
        user: &str,
        pr: u64,
        file_path: &str,
        keys: &HunkKeys,
        viewed: bool,
        head_sha: &str,
    ) -> Result<()> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64;
        let conn = self.conn.lock().unwrap();
        conn.execute(
            "INSERT INTO viewed
                (user_login, pr_number, file_path, content_hash, context_hash, viewed,
                 first_seen_head_sha, last_seen_head_sha, viewed_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7, ?8)
             ON CONFLICT(user_login, pr_number, file_path, context_hash) DO UPDATE SET
                viewed = excluded.viewed,
                content_hash = excluded.content_hash,
                last_seen_head_sha = excluded.last_seen_head_sha,
                viewed_at = excluded.viewed_at",
            rusqlite::params![
                user,
                pr as i64,
                file_path,
                keys.content_hash,
                keys.context_hash,
                viewed as i64,
                head_sha,
                now,
            ],
        )?;
        Ok(())
    }

    /// Resolve the view status of a hunk on a freshly-loaded PR.
    ///
    /// Priority: exact context match → unambiguous content match → ambiguous content
    /// match (reconfirm) → unviewed. Biases toward re-showing over auto-hiding.
    pub fn resolve(
        &self,
        user: &str,
        pr: u64,
        file_path: &str,
        keys: &HunkKeys,
    ) -> Result<ViewState> {
        let conn = self.conn.lock().unwrap();

        let context_viewed: bool = conn
            .query_row(
                "SELECT viewed FROM viewed
                 WHERE user_login=?1 AND pr_number=?2 AND file_path=?3 AND context_hash=?4",
                rusqlite::params![user, pr as i64, file_path, keys.context_hash],
                |r| r.get::<_, i64>(0),
            )
            .map(|v| v != 0)
            .or_else(|e| match e {
                rusqlite::Error::QueryReturnedNoRows => Ok(false),
                other => Err(other),
            })?;
        if context_viewed {
            return Ok(ViewState::Viewed);
        }

        let content_matches: i64 = conn.query_row(
            "SELECT COUNT(*) FROM viewed
             WHERE user_login=?1 AND pr_number=?2 AND file_path=?3 AND content_hash=?4 AND viewed=1",
            rusqlite::params![user, pr as i64, file_path, keys.content_hash],
            |r| r.get(0),
        )?;

        Ok(if content_matches == 0 {
            ViewState::Unviewed
        } else if keys.ambiguous_content {
            ViewState::Reconfirm
        } else {
            ViewState::Viewed
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diff::parse_patch;
    use crate::hunk_key::compute_file_keys;

    fn mem_store(tag: &str) -> Store {
        // Unique temp DB per test so parallel tests don't collide.
        let path = std::env::temp_dir().join(format!("prr-test-{}-{tag}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        Store::open(&path).unwrap()
    }

    #[test]
    fn viewed_survives_line_shift() {
        let store = mem_store("shift");
        let before = compute_file_keys(
            "x.rs",
            &parse_patch("@@ -10,3 +10,3 @@\n c1\n-old\n+new\n c2"),
        );
        store
            .set_viewed("u", 1, "x.rs", &before[0], true, "sha_before")
            .unwrap();

        // PR force-pushed: same change now at a different line range.
        let after = compute_file_keys(
            "x.rs",
            &parse_patch("@@ -88,3 +90,3 @@\n c1\n-old\n+new\n c2"),
        );
        assert_eq!(
            store.resolve("u", 1, "x.rs", &after[0]).unwrap(),
            ViewState::Viewed
        );
    }

    #[test]
    fn edited_hunk_resets_to_unviewed() {
        let store = mem_store("edited");
        let before = compute_file_keys("x.rs", &parse_patch("@@ -1,1 +1,1 @@\n-old\n+new"));
        store
            .set_viewed("u", 2, "x.rs", &before[0], true, "s1")
            .unwrap();
        let edited = compute_file_keys("x.rs", &parse_patch("@@ -1,1 +1,1 @@\n-old\n+newer"));
        assert_eq!(
            store.resolve("u", 2, "x.rs", &edited[0]).unwrap(),
            ViewState::Unviewed
        );
    }

    #[test]
    fn unmark_clears_viewed() {
        let store = mem_store("unmark");
        let k = compute_file_keys("x.rs", &parse_patch("@@ -1,1 +1,1 @@\n-old\n+new"));
        store.set_viewed("u", 3, "x.rs", &k[0], true, "s1").unwrap();
        assert_eq!(
            store.resolve("u", 3, "x.rs", &k[0]).unwrap(),
            ViewState::Viewed
        );
        store
            .set_viewed("u", 3, "x.rs", &k[0], false, "s1")
            .unwrap();
        assert_eq!(
            store.resolve("u", 3, "x.rs", &k[0]).unwrap(),
            ViewState::Unviewed
        );
    }

    #[test]
    fn viewed_state_is_per_user() {
        let store = mem_store("peruser");
        let k = compute_file_keys("x.rs", &parse_patch("@@ -1,1 +1,1 @@\n-old\n+new"));
        store
            .set_viewed("alice", 7, "x.rs", &k[0], true, "s1")
            .unwrap();
        // bob must not see alice's viewed-state
        assert_eq!(
            store.resolve("alice", 7, "x.rs", &k[0]).unwrap(),
            ViewState::Viewed
        );
        assert_eq!(
            store.resolve("bob", 7, "x.rs", &k[0]).unwrap(),
            ViewState::Unviewed
        );
    }
}
