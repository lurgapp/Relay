use rusqlite::{params, Connection, OptionalExtension};

use crate::crypto::{self, is_sealed_blob};
use crate::error::Result;
use crate::identity::Identity;
use crate::models::{now_ms, BROADCAST_CHAT_ID};

use super::Database;

const SCHEMA_CORE_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS identity (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    nickname TEXT NOT NULL,
    created_at_ms INTEGER NOT NULL,
    ed_secret BLOB NOT NULL,
    x_secret BLOB NOT NULL,
    ed_public BLOB NOT NULL,
    x_public BLOB NOT NULL,
    revocation_secret BLOB,
    revocation_public BLOB,
    rotation_seq INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS key_rotation_history (
    seq INTEGER PRIMARY KEY,
    cert_bytes BLOB NOT NULL
);

CREATE TABLE IF NOT EXISTS contacts (
    id TEXT PRIMARY KEY,
    nickname TEXT NOT NULL,
    user_id TEXT NOT NULL UNIQUE,
    ed_public BLOB NOT NULL,
    x_public BLOB NOT NULL,
    revocation_public BLOB,
    direct_chat_id TEXT NOT NULL,
    verified INTEGER NOT NULL DEFAULT 0,
    key_changed_warning INTEGER NOT NULL DEFAULT 0,
    revoked INTEGER NOT NULL DEFAULT 0,
    rotation_seq INTEGER NOT NULL DEFAULT 0,
    added_at_ms INTEGER NOT NULL,
    last_seen_ms INTEGER,
    capabilities INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS chats (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    title TEXT NOT NULL,
    ttl INTEGER NOT NULL DEFAULT 7,
    sender_key BLOB,
    sender_key_epoch INTEGER NOT NULL DEFAULT 0,
    creator_id TEXT,
    created_at_ms INTEGER NOT NULL,
    last_message_at_ms INTEGER NOT NULL DEFAULT 0,
    last_message_preview TEXT NOT NULL DEFAULT '',
    unread INTEGER NOT NULL DEFAULT 0,
    auto_delete_sec INTEGER,
    capabilities INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS chat_members (
    chat_id TEXT NOT NULL,
    user_id TEXT NOT NULL,
    nickname TEXT NOT NULL,
    ed_public BLOB NOT NULL,
    x_public BLOB NOT NULL,
    last_seen_ms INTEGER,
    capabilities INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (chat_id, user_id),
    FOREIGN KEY (chat_id) REFERENCES chats(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS messages (
    id TEXT PRIMARY KEY,
    chat_id TEXT NOT NULL,
    sender_id TEXT NOT NULL,
    sender_name TEXT NOT NULL,
    kind TEXT NOT NULL,
    text TEXT NOT NULL DEFAULT '',
    reply_to TEXT,
    status TEXT NOT NULL,
    is_outgoing INTEGER NOT NULL,
    timestamp_ms INTEGER NOT NULL,
    delivered_at_ms INTEGER,
    packet_id TEXT,
    media_id TEXT,
    ttl_after_read_sec INTEGER,
    delete_at_ms INTEGER,
    FOREIGN KEY (chat_id) REFERENCES chats(id) ON DELETE CASCADE
);
CREATE INDEX IF NOT EXISTS idx_messages_chat_time
    ON messages(chat_id, timestamp_ms DESC);
CREATE INDEX IF NOT EXISTS idx_messages_packet ON messages(packet_id);
"#;

const SCHEMA_TRANSPORT_SQL: &str = r#"
CREATE TABLE IF NOT EXISTS media (
    id TEXT PRIMARY KEY,
    message_id TEXT NOT NULL,
    chat_id TEXT NOT NULL,
    media_type TEXT NOT NULL,
    mime_type TEXT NOT NULL,
    file_name TEXT NOT NULL,
    file_path TEXT,
    size_bytes INTEGER NOT NULL,
    duration_ms INTEGER,
    width INTEGER,
    height INTEGER,
    chunk_size INTEGER NOT NULL,
    total_chunks INTEGER NOT NULL,
    received_chunks INTEGER NOT NULL DEFAULT 0,
    complete INTEGER NOT NULL DEFAULT 0,
    sha256_hex TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_media_message ON media(message_id);

CREATE TABLE IF NOT EXISTS media_chunks (
    media_id TEXT NOT NULL,
    chunk_index INTEGER NOT NULL,
    data BLOB NOT NULL,
    PRIMARY KEY (media_id, chunk_index),
    FOREIGN KEY (media_id) REFERENCES media(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS outbox (
    packet_id BLOB PRIMARY KEY,
    peer_id TEXT NOT NULL,
    bytes BLOB NOT NULL,
    kind TEXT NOT NULL,
    priority INTEGER NOT NULL,
    message_id TEXT,
    attempts INTEGER NOT NULL DEFAULT 0,
    last_sent_at_ms INTEGER,
    created_at_ms INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_outbox_priority
    ON outbox(priority, created_at_ms);

CREATE TABLE IF NOT EXISTS relay_pool (
    packet_id BLOB PRIMARY KEY,
    bytes BLOB NOT NULL,
    kind TEXT NOT NULL,
    ttl INTEGER NOT NULL,
    sender_key BLOB NOT NULL DEFAULT X'',
    routing_tag BLOB NOT NULL DEFAULT X'',
    pow_bits INTEGER NOT NULL DEFAULT 0,
    link_peer_id TEXT NOT NULL DEFAULT '',
    is_trusted INTEGER NOT NULL DEFAULT 0,
    stored_at_ms INTEGER NOT NULL,
    last_sent_at_ms INTEGER,
    expires_at_ms INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_relay_expiry ON relay_pool(expires_at_ms);

CREATE TABLE IF NOT EXISTS seen_packets (
    packet_id BLOB PRIMARY KEY,
    seen_at_ms INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_seen_time ON seen_packets(seen_at_ms);

CREATE TABLE IF NOT EXISTS group_sender_chains (
    chat_id TEXT NOT NULL,
    sender_id TEXT NOT NULL,
    epoch INTEGER NOT NULL,
    chain_index INTEGER NOT NULL,
    chain_key BLOB NOT NULL,
    updated_at_ms INTEGER NOT NULL,
    PRIMARY KEY (chat_id, sender_id, epoch),
    FOREIGN KEY (chat_id) REFERENCES chats(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS group_skipped_keys (
    chat_id TEXT NOT NULL,
    sender_id TEXT NOT NULL,
    epoch INTEGER NOT NULL,
    msg_index INTEGER NOT NULL,
    message_key BLOB NOT NULL,
    created_at_ms INTEGER NOT NULL,
    PRIMARY KEY (chat_id, sender_id, epoch, msg_index),
    FOREIGN KEY (chat_id) REFERENCES chats(id) ON DELETE CASCADE
);

CREATE TABLE IF NOT EXISTS peer_reputation (
    peer_id TEXT PRIMARY KEY,
    score REAL NOT NULL DEFAULT 0.6,
    forwarded_count INTEGER NOT NULL DEFAULT 0,
    acked_count INTEGER NOT NULL DEFAULT 0,
    drop_count INTEGER NOT NULL DEFAULT 0,
    updated_at_ms INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS revoked_packets (
    packet_id BLOB PRIMARY KEY,
    author_ed25519 BLOB NOT NULL,
    revoked_at_ms INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_revoked_time ON revoked_packets(revoked_at_ms);

PRAGMA user_version = 3;
"#;

impl Database {
    pub(super) fn migrate(&self) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute_batch(SCHEMA_CORE_SQL)?;
        conn.execute_batch(SCHEMA_TRANSPORT_SQL)?;
        conn.execute(
            "INSERT OR IGNORE INTO chats
                (id, kind, title, ttl, created_at_ms, last_message_at_ms, last_message_preview, unread)
             VALUES (?1, 'broadcast', 'Локальный эфир (Рядом)', 2, ?2, 0, '', 0)",
            params![BROADCAST_CHAT_ID, now_ms()],
        )?;
        Self::ensure_column(&conn, "chat_members", "last_seen_ms", "INTEGER")?;
        Self::ensure_column(
            &conn,
            "chat_members",
            "capabilities",
            "INTEGER NOT NULL DEFAULT 0",
        )?;
        Self::ensure_column(&conn, "chats", "creator_id", "TEXT")?;
        Self::ensure_column(&conn, "chats", "auto_delete_sec", "INTEGER")?;
        Self::ensure_column(&conn, "chats", "capabilities", "INTEGER NOT NULL DEFAULT 0")?;
        Self::ensure_column(
            &conn,
            "contacts",
            "capabilities",
            "INTEGER NOT NULL DEFAULT 0",
        )?;
        Self::ensure_column(&conn, "messages", "ttl_after_read_sec", "INTEGER")?;
        Self::ensure_column(&conn, "messages", "delete_at_ms", "INTEGER")?;
        conn.execute(
            "CREATE INDEX IF NOT EXISTS idx_messages_delete_at ON messages(delete_at_ms)",
            [],
        )?;
        Self::ensure_column(&conn, "identity", "revocation_secret", "BLOB")?;
        Self::ensure_column(&conn, "identity", "revocation_public", "BLOB")?;
        Self::ensure_column(
            &conn,
            "identity",
            "rotation_seq",
            "INTEGER NOT NULL DEFAULT 0",
        )?;
        Self::ensure_column(&conn, "contacts", "revocation_public", "BLOB")?;
        Self::ensure_column(
            &conn,
            "contacts",
            "key_changed_warning",
            "INTEGER NOT NULL DEFAULT 0",
        )?;
        Self::ensure_column(&conn, "contacts", "revoked", "INTEGER NOT NULL DEFAULT 0")?;
        Self::ensure_column(
            &conn,
            "contacts",
            "rotation_seq",
            "INTEGER NOT NULL DEFAULT 0",
        )?;
        Self::ensure_column(
            &conn,
            "relay_pool",
            "sender_key",
            "BLOB NOT NULL DEFAULT X''",
        )?;
        Self::ensure_column(
            &conn,
            "relay_pool",
            "routing_tag",
            "BLOB NOT NULL DEFAULT X''",
        )?;
        Self::ensure_column(
            &conn,
            "relay_pool",
            "pow_bits",
            "INTEGER NOT NULL DEFAULT 0",
        )?;
        Self::ensure_column(
            &conn,
            "relay_pool",
            "link_peer_id",
            "TEXT NOT NULL DEFAULT ''",
        )?;
        Self::ensure_column(
            &conn,
            "relay_pool",
            "is_trusted",
            "INTEGER NOT NULL DEFAULT 0",
        )?;
        conn.execute_batch(
            "CREATE INDEX IF NOT EXISTS idx_relay_sender ON relay_pool(sender_key);
             CREATE INDEX IF NOT EXISTS idx_relay_tag ON relay_pool(routing_tag);
             CREATE INDEX IF NOT EXISTS idx_relay_evict ON relay_pool(is_trusted, pow_bits, stored_at_ms);",
        )?;
        Ok(())
    }

    fn ensure_column(conn: &Connection, table: &str, column: &str, col_def: &str) -> Result<()> {
        let has_col: bool = {
            let mut stmt = conn.prepare(&format!("PRAGMA table_info({table})"))?;
            let cols = stmt.query_map([], |row| row.get::<_, String>(1))?;
            let found = cols.filter_map(|r| r.ok()).any(|c| c == column);
            found
        };
        if !has_col {
            conn.execute(
                &format!("ALTER TABLE {table} ADD COLUMN {column} {col_def}"),
                [],
            )?;
        }
        Ok(())
    }

    pub(super) fn migrate_plaintext_secrets_to_kek(&self) -> Result<()> {
        // Re-seal any legacy unencrypted identity keys on open, and provision
        // a hardware-sealed Revocation Key if upgrading from a pre-1.4.0 DB.
        if let Some(identity) = self.load_identity()? {
            let conn = self.conn.lock();
            let row: Option<(Vec<u8>, Vec<u8>, Option<Vec<u8>>)> = conn
                .query_row(
                    "SELECT ed_secret, x_secret, revocation_secret FROM identity WHERE id=1",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;
            drop(conn);
            if let Some((ed, x, rev)) = row {
                let needs_rev = rev.is_none() || identity.revocation_public() == [0u8; 32];
                if !is_sealed_blob(&ed) || !is_sealed_blob(&x) || needs_rev {
                    if needs_rev {
                        let ed_sec = identity.secret_ed25519()?;
                        let x_sec = identity.secret_x25519()?;
                        let new_rev = crypto::secure_random_zeroizing::<32>();
                        let upgraded = Identity::from_all_secret_parts(
                            identity.nickname.clone(),
                            identity.created_at_ms,
                            identity.rotation_seq,
                            &ed_sec,
                            &x_sec,
                            None,
                            Some(&new_rev),
                        )?;
                        self.save_identity(&upgraded)?;
                    } else {
                        self.save_identity(&identity)?;
                    }
                }
            }
        }
        // Re-seal any legacy unencrypted group sender_keys.
        let group_ids = self.list_group_ids()?;
        for gid in group_ids {
            let raw: Option<Vec<u8>> = {
                let conn = self.conn.lock();
                conn.query_row(
                    "SELECT sender_key FROM chats WHERE id=?1",
                    params![gid],
                    |r| r.get::<_, Option<Vec<u8>>>(0),
                )
                .optional()?
                .flatten()
            };
            if let Some(blob) = raw {
                if blob.len() == 32 && !is_sealed_blob(&blob) {
                    let sealed = self.seal_secret(format!("group:{gid}").as_bytes(), &blob)?;
                    let conn = self.conn.lock();
                    conn.execute(
                        "UPDATE chats SET sender_key=?2 WHERE id=?1",
                        params![gid, sealed],
                    )?;
                }
            }
        }
        Ok(())
    }
}
