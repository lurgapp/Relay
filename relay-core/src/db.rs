use std::path::Path;

use parking_lot::{Mutex, RwLock};
use rusqlite::{params, Connection, OptionalExtension, Row};
use zeroize::Zeroizing;

use crate::crypto::{self, is_sealed_blob, open_with_kek, seal_with_kek};
use crate::error::{RelayError, Result};
use crate::identity::Identity;
use crate::models::{
    now_ms, ChatKind, ChatSummary, Contact, GroupInfo, KeyRotationCert, MediaInfo, MediaManifest,
    MediaType, Message, MessageKind, MessageStatus, PeerReputationInfo, BROADCAST_CHAT_ID,
};

pub const RELAY_POOL_QUOTA_BYTES: u64 = 150 * 1024 * 1024;
const MAX_SKIPPED_KEYS_PER_CHAIN: usize = 256;

#[derive(Debug, Clone)]
pub struct StoredPacket {
    pub packet_id: [u8; 16],
    pub peer_id: String,
    pub bytes: Vec<u8>,
    pub kind: String,
    pub priority: u8,
    pub message_id: Option<String>,
    pub attempts: u32,
    #[allow(dead_code)]
    pub last_sent_at_ms: Option<i64>,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone)]
pub struct StoredRelayPacket {
    pub packet_id: [u8; 16],
    pub bytes: Vec<u8>,
    pub kind: String,
    pub stored_at_ms: i64,
}

pub struct Database {
    conn: Mutex<Connection>,
    kek: RwLock<Option<Zeroizing<[u8; 32]>>>,
}

impl Database {
    pub fn open_with_kek(path: &Path, kek: [u8; 32]) -> Result<Self> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let conn = Connection::open(path)?;
        Self::configure(&conn)?;
        let db = Self {
            conn: Mutex::new(conn),
            kek: RwLock::new(Some(Zeroizing::new(kek))),
        };
        db.migrate()?;
        db.migrate_plaintext_secrets_to_kek()?;
        Ok(db)
    }

    #[allow(dead_code)]
    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        Self::configure(&conn)?;
        let db = Self {
            conn: Mutex::new(conn),
            kek: RwLock::new(Some(crypto::secure_random_zeroizing::<32>())),
        };
        db.migrate()?;
        Ok(db)
    }

    pub fn lock_kek(&self) {
        *self.kek.write() = None;
    }

    pub fn unlock_kek(&self, kek: [u8; 32]) {
        *self.kek.write() = Some(Zeroizing::new(kek));
    }

    fn require_kek(&self) -> Result<Zeroizing<[u8; 32]>> {
        self.kek
            .read()
            .as_ref()
            .map(|k| Zeroizing::new(**k))
            .ok_or_else(|| RelayError::crypto("hardware master key session is locked"))
    }

    fn seal_secret(&self, aad: &[u8], secret: &[u8]) -> Result<Vec<u8>> {
        let kek = self.require_kek()?;
        seal_with_kek(&kek, aad, secret)
    }

    fn open_secret(&self, aad: &[u8], stored: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
        if is_sealed_blob(stored) {
            let kek = self.require_kek()?;
            open_with_kek(&kek, aad, stored)
        } else if stored.len() == 32 {
            // Legacy plaintext secret row: accept so migration can re-seal it.
            Ok(Zeroizing::new(stored.to_vec()))
        } else {
            Err(RelayError::storage("stored key blob is malformed"))
        }
    }

    fn configure(conn: &Connection) -> Result<()> {
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.execute_batch(
            "PRAGMA journal_mode=WAL;
             PRAGMA synchronous=NORMAL;
             PRAGMA foreign_keys=ON;
             PRAGMA temp_store=MEMORY;
             PRAGMA cache_size=-8192;",
        )?;
        Ok(())
    }

    fn migrate(&self) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute_batch(
            r#"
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
                last_seen_ms INTEGER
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
                unread INTEGER NOT NULL DEFAULT 0
            );

            CREATE TABLE IF NOT EXISTS chat_members (
                chat_id TEXT NOT NULL,
                user_id TEXT NOT NULL,
                nickname TEXT NOT NULL,
                ed_public BLOB NOT NULL,
                x_public BLOB NOT NULL,
                last_seen_ms INTEGER,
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
                FOREIGN KEY (chat_id) REFERENCES chats(id) ON DELETE CASCADE
            );
            CREATE INDEX IF NOT EXISTS idx_messages_chat_time
                ON messages(chat_id, timestamp_ms DESC);
            CREATE INDEX IF NOT EXISTS idx_messages_packet ON messages(packet_id);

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

            PRAGMA user_version = 2;
            "#,
        )?;
        conn.execute(
            "INSERT OR IGNORE INTO chats
                (id, kind, title, ttl, created_at_ms, last_message_at_ms, last_message_preview, unread)
             VALUES (?1, 'broadcast', 'Локальный эфир (Рядом)', 2, ?2, 0, '', 0)",
            params![BROADCAST_CHAT_ID, now_ms()],
        )?;
        Self::ensure_column(&conn, "chat_members", "last_seen_ms", "INTEGER")?;
        Self::ensure_column(&conn, "chats", "creator_id", "TEXT")?;
        Self::ensure_column(&conn, "identity", "revocation_secret", "BLOB")?;
        Self::ensure_column(&conn, "identity", "revocation_public", "BLOB")?;
        Self::ensure_column(&conn, "identity", "rotation_seq", "INTEGER NOT NULL DEFAULT 0")?;
        Self::ensure_column(&conn, "contacts", "revocation_public", "BLOB")?;
        Self::ensure_column(&conn, "contacts", "key_changed_warning", "INTEGER NOT NULL DEFAULT 0")?;
        Self::ensure_column(&conn, "contacts", "revoked", "INTEGER NOT NULL DEFAULT 0")?;
        Self::ensure_column(&conn, "contacts", "rotation_seq", "INTEGER NOT NULL DEFAULT 0")?;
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

    fn migrate_plaintext_secrets_to_kek(&self) -> Result<()> {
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

    // ---------------------------------------------------------------------
    // Identity
    // ---------------------------------------------------------------------

    pub fn save_identity(&self, identity: &Identity) -> Result<()> {
        let ed_sec = identity.secret_ed25519()?;
        let x_sec = identity.secret_x25519()?;
        let rev_sec = identity.secret_revocation()?;

        let ed_sealed = self.seal_secret(b"identity:ed", &*ed_sec)?;
        let x_sealed = self.seal_secret(b"identity:x", &*x_sec)?;
        let rev_sealed = match rev_sec {
            Some(sec) => Some(self.seal_secret(b"identity:rev", &*sec)?),
            None => None,
        };
        let rev_pub = if identity.revocation_public() != [0u8; 32] {
            Some(identity.revocation_public().to_vec())
        } else {
            None
        };

        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO identity (id, nickname, created_at_ms, ed_secret, x_secret, ed_public, x_public, revocation_secret, revocation_public, rotation_seq)
             VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(id) DO UPDATE SET
                nickname=excluded.nickname,
                ed_secret=excluded.ed_secret,
                x_secret=excluded.x_secret,
                ed_public=excluded.ed_public,
                x_public=excluded.x_public,
                revocation_secret=COALESCE(excluded.revocation_secret, identity.revocation_secret),
                revocation_public=COALESCE(excluded.revocation_public, identity.revocation_public),
                rotation_seq=excluded.rotation_seq",
            params![
                identity.nickname,
                identity.created_at_ms,
                ed_sealed,
                x_sealed,
                identity.ed25519_public().to_vec(),
                identity.x25519_public().to_vec(),
                rev_sealed,
                rev_pub,
                identity.rotation_seq as i64,
            ],
        )?;
        Ok(())
    }

    pub fn load_identity(&self) -> Result<Option<Identity>> {
        let conn = self.conn.lock();
        let row = conn
            .query_row(
                "SELECT nickname, created_at_ms, ed_secret, x_secret, revocation_secret, revocation_public, rotation_seq
                 FROM identity WHERE id=1",
                [],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, Vec<u8>>(2)?,
                        row.get::<_, Vec<u8>>(3)?,
                        row.get::<_, Option<Vec<u8>>>(4)?,
                        row.get::<_, Option<Vec<u8>>>(5)?,
                        row.get::<_, i64>(6)?,
                    ))
                },
            )
            .optional()?;
        drop(conn);
        match row {
            None => Ok(None),
            Some((nickname, created_at, ed_blob, x_blob, rev_sec_blob, rev_pub_blob, rot_seq)) => {
                let ed_raw = self.open_secret(b"identity:ed", &ed_blob)?;
                let x_raw = self.open_secret(b"identity:x", &x_blob)?;
                let mut ed = Zeroizing::new([0u8; 32]);
                let mut x = Zeroizing::new([0u8; 32]);
                if ed_raw.len() != 32 || x_raw.len() != 32 {
                    return Err(RelayError::storage("stored identity key has wrong length"));
                }
                ed.copy_from_slice(&ed_raw);
                x.copy_from_slice(&x_raw);

                let rev_sec: Option<Zeroizing<[u8; 32]>> = match rev_sec_blob {
                    Some(blob) => {
                        let raw = self.open_secret(b"identity:rev", &blob)?;
                        if raw.len() != 32 {
                            return Err(RelayError::storage("stored revocation key has wrong length"));
                        }
                        let mut arr = Zeroizing::new([0u8; 32]);
                        arr.copy_from_slice(&raw);
                        Some(arr)
                    }
                    None => None,
                };
                let rev_pub = match rev_pub_blob {
                    Some(b) if b.len() == 32 => {
                        let mut arr = [0u8; 32];
                        arr.copy_from_slice(&b);
                        Some(arr)
                    }
                    _ => None,
                };

                Ok(Some(Identity::from_all_secret_parts(
                    nickname,
                    created_at,
                    rot_seq.max(0) as u64,
                    &ed,
                    &x,
                    rev_pub,
                    rev_sec.as_deref(),
                )?))
            }
        }
    }

    pub fn save_rotation_cert(&self, cert: &KeyRotationCert) -> Result<()> {
        let bytes = bincode::serialize(cert)?;
        let conn = self.conn.lock();
        conn.execute(
            "INSERT OR REPLACE INTO key_rotation_history (seq, cert_bytes) VALUES (?1, ?2)",
            params![cert.seq as i64, bytes],
        )?;
        Ok(())
    }

    pub fn list_rotation_certs(&self) -> Result<Vec<KeyRotationCert>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare("SELECT cert_bytes FROM key_rotation_history ORDER BY seq ASC")?;
        let rows = stmt.query_map([], |row| row.get::<_, Vec<u8>>(0))?;
        let mut out = Vec::new();
        for blob in rows.filter_map(|r| r.ok()) {
            if let Ok(cert) = bincode::deserialize::<KeyRotationCert>(&blob) {
                out.push(cert);
            }
        }
        Ok(out)
    }

    // ---------------------------------------------------------------------
    // Contacts & chats
    // ---------------------------------------------------------------------

    pub fn upsert_contact(&self, contact: &Contact) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO contacts
                (id, nickname, user_id, ed_public, x_public, revocation_public, direct_chat_id,
                 verified, key_changed_warning, revoked, rotation_seq, added_at_ms, last_seen_ms)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)
             ON CONFLICT(id) DO UPDATE SET
                nickname=excluded.nickname,
                ed_public=excluded.ed_public,
                x_public=excluded.x_public,
                revocation_public=COALESCE(excluded.revocation_public, contacts.revocation_public),
                verified=MAX(contacts.verified, excluded.verified),
                key_changed_warning=excluded.key_changed_warning,
                revoked=excluded.revoked,
                rotation_seq=MAX(contacts.rotation_seq, excluded.rotation_seq),
                last_seen_ms=COALESCE(excluded.last_seen_ms, contacts.last_seen_ms)",
            params![
                contact.id,
                contact.nickname,
                contact.user_id,
                contact.ed25519_public_key,
                contact.x25519_public_key,
                contact.revocation_public_key,
                contact.direct_chat_id,
                contact.verified as i32,
                contact.key_changed_warning as i32,
                contact.revoked as i32,
                contact.rotation_seq as i64,
                contact.added_at_ms,
                contact.last_seen_ms,
            ],
        )?;
        conn.execute(
            "INSERT INTO chats (id, kind, title, ttl, created_at_ms)
             VALUES (?1, 'direct', ?2, 7, ?3)
             ON CONFLICT(id) DO UPDATE SET title=?2",
            params![
                contact.direct_chat_id,
                contact.nickname,
                contact.added_at_ms
            ],
        )?;
        Ok(())
    }

    pub fn contact_for_chat(&self, chat_id: &str) -> Result<Option<Contact>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id,nickname,user_id,ed_public,x_public,revocation_public,direct_chat_id,
                    verified,key_changed_warning,revoked,rotation_seq,added_at_ms,last_seen_ms
             FROM contacts WHERE direct_chat_id=?1 LIMIT 1",
        )?;
        Ok(stmt
            .query_row(params![chat_id], contact_from_row)
            .optional()?)
    }

    pub fn set_message_packet_id(&self, message_id: &str, packet_id: &str) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "UPDATE messages SET packet_id=?2 WHERE id=?1",
            params![message_id, packet_id],
        )?;
        Ok(())
    }

    pub fn clear_media_chunks(&self, media_id: &str) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "DELETE FROM media_chunks WHERE media_id=?1",
            params![media_id],
        )?;
        conn.execute(
            "UPDATE media SET received_chunks=0, complete=0 WHERE id=?1",
            params![media_id],
        )?;
        Ok(())
    }

    pub fn get_contact(&self, user_id: &str) -> Result<Option<Contact>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id,nickname,user_id,ed_public,x_public,revocation_public,direct_chat_id,
                    verified,key_changed_warning,revoked,rotation_seq,added_at_ms,last_seen_ms
             FROM contacts WHERE user_id=?1 OR id=?1 LIMIT 1",
        )?;
        let result = stmt
            .query_row(params![user_id], contact_from_row)
            .optional()?;
        Ok(result)
    }

    pub fn find_contact_by_revocation_key(&self, revocation_public: &[u8; 32]) -> Result<Option<Contact>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id,nickname,user_id,ed_public,x_public,revocation_public,direct_chat_id,
                    verified,key_changed_warning,revoked,rotation_seq,added_at_ms,last_seen_ms
             FROM contacts WHERE revocation_public=?1 LIMIT 1",
        )?;
        let result = stmt
            .query_row(params![revocation_public.to_vec()], contact_from_row)
            .optional()?;
        Ok(result)
    }

    pub fn list_contacts(&self) -> Result<Vec<Contact>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id,nickname,user_id,ed_public,x_public,revocation_public,direct_chat_id,
                    verified,key_changed_warning,revoked,rotation_seq,added_at_ms,last_seen_ms
             FROM contacts ORDER BY nickname COLLATE NOCASE",
        )?;
        let rows = stmt.query_map([], contact_from_row)?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    pub fn set_contact_verified(&self, user_id: &str, verified: bool, clear_warning: bool) -> Result<()> {
        let conn = self.conn.lock();
        if clear_warning {
            conn.execute(
                "UPDATE contacts SET verified=?2, key_changed_warning=0, revoked=0 WHERE user_id=?1 OR id=?1",
                params![user_id, verified as i32],
            )?;
        } else {
            conn.execute(
                "UPDATE contacts SET verified=?2 WHERE user_id=?1 OR id=?1",
                params![user_id, verified as i32],
            )?;
        }
        Ok(())
    }

    pub fn mark_contact_revoked(&self, user_id: &str) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "UPDATE contacts SET verified=0, key_changed_warning=1, revoked=1 WHERE user_id=?1 OR id=?1",
            params![user_id],
        )?;
        Ok(())
    }

    /// Migrate local user_id & direct chat IDs across DB tables after local key rotation.
    pub fn migrate_local_identity_in_chats(
        &self,
        old_user_id: &str,
        new_user_id: &str,
        new_nickname: &str,
        new_ed_public: &[u8; 32],
        new_x_public: &[u8; 32],
    ) -> Result<Vec<(String, String)>> {
        let contacts = self.list_contacts()?;
        let mut migrations = Vec::new();
        let conn = self.conn.lock();
        conn.execute("PRAGMA foreign_keys=OFF", [])?;
        let res = (|| -> Result<()> {
            let tx = conn.unchecked_transaction()?;
            for contact in contacts {
                let old_chat_id = contact.direct_chat_id.clone();
                let new_chat_id = crate::identity::direct_chat_id(new_user_id, &contact.user_id);
                if old_chat_id != new_chat_id {
                    tx.execute(
                        "UPDATE contacts SET direct_chat_id=?2 WHERE id=?1",
                        params![contact.id, new_chat_id],
                    )?;
                    tx.execute(
                        "UPDATE chats SET id=?2 WHERE id=?1",
                        params![old_chat_id, new_chat_id],
                    )?;
                    tx.execute(
                        "UPDATE messages SET chat_id=?2 WHERE chat_id=?1",
                        params![old_chat_id, new_chat_id],
                    )?;
                    tx.execute(
                        "UPDATE media SET chat_id=?2 WHERE chat_id=?1",
                        params![old_chat_id, new_chat_id],
                    )?;
                    migrations.push((old_chat_id, new_chat_id));
                }
            }
            tx.execute(
                "UPDATE chats SET creator_id=?2 WHERE creator_id=?1",
                params![old_user_id, new_user_id],
            )?;
            tx.execute(
                "UPDATE chat_members SET user_id=?2, nickname=?3, ed_public=?4, x_public=?5 WHERE user_id=?1",
                params![
                    old_user_id,
                    new_user_id,
                    new_nickname,
                    new_ed_public.to_vec(),
                    new_x_public.to_vec()
                ],
            )?;
            tx.execute(
                "UPDATE group_sender_chains SET sender_id=?2 WHERE sender_id=?1",
                params![old_user_id, new_user_id],
            )?;
            tx.execute(
                "UPDATE group_skipped_keys SET sender_id=?2 WHERE sender_id=?1",
                params![old_user_id, new_user_id],
            )?;
            tx.commit()?;
            Ok(())
        })();
        let _ = conn.execute("PRAGMA foreign_keys=ON", []);
        res?;
        Ok(migrations)
    }

    /// Update a remote contact after verifying a `KeyRotationCert` or manual QR replacement.
    #[allow(clippy::too_many_arguments)]
    pub fn migrate_contact_key(
        &self,
        old_user_id: &str,
        new_user_id: &str,
        new_nickname: &str,
        new_ed_public: &[u8; 32],
        new_x_public: &[u8; 32],
        new_revocation_public: Option<&[u8; 32]>,
        new_direct_chat_id: &str,
        seq: u64,
        verified: bool,
        key_changed_warning: bool,
        revoked: bool,
    ) -> Result<(String, String)> {
        let old_contact = self.get_contact(old_user_id)?.ok_or_else(|| RelayError::UnknownPeer {
            peer_id: old_user_id.to_string(),
        })?;
        let old_chat_id = old_contact.direct_chat_id;
        let conn = self.conn.lock();
        conn.execute("PRAGMA foreign_keys=OFF", [])?;
        let res = (|| -> Result<()> {
            let tx = conn.unchecked_transaction()?;
            tx.execute(
                "UPDATE contacts SET
                    id=?2,
                    user_id=?2,
                    nickname=?3,
                    ed_public=?4,
                    x_public=?5,
                    revocation_public=COALESCE(?6, revocation_public),
                    direct_chat_id=?7,
                    rotation_seq=?8,
                    verified=?9,
                    key_changed_warning=?10,
                    revoked=?11
                 WHERE user_id=?1 OR id=?1",
                params![
                    old_user_id,
                    new_user_id,
                    new_nickname,
                    new_ed_public.to_vec(),
                    new_x_public.to_vec(),
                    new_revocation_public.map(|k| k.to_vec()),
                    new_direct_chat_id,
                    seq as i64,
                    verified as i32,
                    key_changed_warning as i32,
                    revoked as i32,
                ],
            )?;
            if old_chat_id != new_direct_chat_id {
                tx.execute(
                    "UPDATE chats SET id=?2, title=?3 WHERE id=?1",
                    params![old_chat_id, new_direct_chat_id, new_nickname],
                )?;
                tx.execute(
                    "UPDATE messages SET chat_id=?2 WHERE chat_id=?1",
                    params![old_chat_id, new_direct_chat_id],
                )?;
                tx.execute(
                    "UPDATE media SET chat_id=?2 WHERE chat_id=?1",
                    params![old_chat_id, new_direct_chat_id],
                )?;
            }
            tx.execute(
                "UPDATE outbox SET peer_id=?2 WHERE peer_id=?1",
                params![old_user_id, new_user_id],
            )?;
            tx.execute(
                "UPDATE chat_members SET user_id=?2, nickname=?3, ed_public=?4, x_public=?5 WHERE user_id=?1",
                params![
                    old_user_id,
                    new_user_id,
                    new_nickname,
                    new_ed_public.to_vec(),
                    new_x_public.to_vec()
                ],
            )?;
            tx.execute(
                "UPDATE group_sender_chains SET sender_id=?2 WHERE sender_id=?1",
                params![old_user_id, new_user_id],
            )?;
            tx.execute(
                "UPDATE group_skipped_keys SET sender_id=?2 WHERE sender_id=?1",
                params![old_user_id, new_user_id],
            )?;
            tx.commit()?;
            Ok(())
        })();
        let _ = conn.execute("PRAGMA foreign_keys=ON", []);
        res?;
        Ok((old_chat_id, new_direct_chat_id.to_string()))
    }

    pub fn update_group_member_key(
        &self,
        old_user_id: &str,
        new_user_id: &str,
        new_nickname: &str,
        new_ed_public: &[u8; 32],
        new_x_public: &[u8; 32],
    ) -> Result<Vec<String>> {
        let conn = self.conn.lock();
        let mut group_ids = Vec::new();
        {
            let mut stmt = conn.prepare("SELECT chat_id FROM chat_members WHERE user_id=?1")?;
            let rows = stmt.query_map(params![old_user_id], |r| r.get::<_, String>(0))?;
            for gid in rows.filter_map(|r| r.ok()) {
                group_ids.push(gid);
            }
        }
        if !group_ids.is_empty() {
            conn.execute(
                "UPDATE chat_members SET user_id=?2, nickname=?3, ed_public=?4, x_public=?5 WHERE user_id=?1",
                params![
                    old_user_id,
                    new_user_id,
                    new_nickname,
                    new_ed_public.to_vec(),
                    new_x_public.to_vec()
                ],
            )?;
            conn.execute(
                "UPDATE group_sender_chains SET sender_id=?2 WHERE sender_id=?1",
                params![old_user_id, new_user_id],
            )?;
            conn.execute(
                "UPDATE group_skipped_keys SET sender_id=?2 WHERE sender_id=?1",
                params![old_user_id, new_user_id],
            )?;
        }
        Ok(group_ids)
    }

    pub fn touch_contact(&self, user_id: &str, timestamp_ms: i64) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "UPDATE contacts SET last_seen_ms=?2 WHERE user_id=?1 OR id=?1",
            params![user_id, timestamp_ms],
        )?;
        Ok(())
    }

    pub fn ensure_direct_chat(&self, chat_id: &str, title: &str) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO chats (id, kind, title, ttl, created_at_ms)
             VALUES (?1, 'direct', ?2, 7, ?3)
             ON CONFLICT(id) DO UPDATE SET title=?2",
            params![chat_id, title, now_ms()],
        )?;
        Ok(())
    }

    pub fn ensure_group_chat(
        &self,
        chat_id: &str,
        title: &str,
        key: &[u8; 32],
        epoch: u64,
    ) -> Result<()> {
        let sealed = self.seal_secret(format!("group:{chat_id}").as_bytes(), key)?;
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO chats (id, kind, title, ttl, sender_key, sender_key_epoch, created_at_ms)
             VALUES (?1, 'group', ?2, 5, ?3, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET title=?2, sender_key=?3, sender_key_epoch=?4",
            params![chat_id, title, sealed, epoch as i64, now_ms()],
        )?;
        Ok(())
    }

    pub fn ensure_qr_group_chat(
        &self,
        group_id: &str,
        name: &str,
        group_key: &[u8; 32],
        creator_id: Option<&str>,
        created_at: i64,
    ) -> Result<()> {
        let sealed = self.seal_secret(format!("group:{group_id}").as_bytes(), group_key)?;
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO chats (id, kind, title, ttl, sender_key, sender_key_epoch, creator_id, created_at_ms)
             VALUES (?1, 'group', ?2, 5, ?3, 1, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET
                title=?2,
                creator_id=COALESCE(chats.creator_id, excluded.creator_id)",
            params![group_id, name, sealed, creator_id, created_at],
        )?;
        Ok(())
    }

    pub fn rotate_group_epoch(&self, group_id: &str, new_key: &[u8; 32], new_epoch: u64) -> Result<()> {
        let sealed = self.seal_secret(format!("group:{group_id}").as_bytes(), new_key)?;
        let conn = self.conn.lock();
        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "UPDATE chats SET sender_key=?2, sender_key_epoch=?3 WHERE id=?1 AND kind='group'",
            params![group_id, sealed, new_epoch as i64],
        )?;
        tx.execute(
            "DELETE FROM group_sender_chains WHERE chat_id=?1 AND epoch < ?2",
            params![group_id, new_epoch as i64],
        )?;
        tx.execute(
            "DELETE FROM group_skipped_keys WHERE chat_id=?1 AND epoch < ?2",
            params![group_id, new_epoch as i64],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn save_sender_chain(
        &self,
        chat_id: &str,
        sender_id: &str,
        epoch: u64,
        chain_index: u32,
        chain_key: &[u8; 32],
    ) -> Result<()> {
        let aad = format!("chain:{chat_id}:{sender_id}:{epoch}");
        let sealed = self.seal_secret(aad.as_bytes(), chain_key)?;
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO group_sender_chains (chat_id, sender_id, epoch, chain_index, chain_key, updated_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(chat_id, sender_id, epoch) DO UPDATE SET
                chain_index=excluded.chain_index,
                chain_key=excluded.chain_key,
                updated_at_ms=excluded.updated_at_ms",
            params![
                chat_id,
                sender_id,
                epoch as i64,
                chain_index as i64,
                sealed,
                now_ms()
            ],
        )?;
        Ok(())
    }

    pub fn load_sender_chain(
        &self,
        chat_id: &str,
        sender_id: &str,
        epoch: u64,
    ) -> Result<Option<(u32, Zeroizing<[u8; 32]>)>> {
        let conn = self.conn.lock();
        let row: Option<(i64, Vec<u8>)> = conn
            .query_row(
                "SELECT chain_index, chain_key FROM group_sender_chains
                 WHERE chat_id=?1 AND sender_id=?2 AND epoch=?3",
                params![chat_id, sender_id, epoch as i64],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        drop(conn);
        match row {
            None => Ok(None),
            Some((idx, blob)) => {
                let aad = format!("chain:{chat_id}:{sender_id}:{epoch}");
                let raw = self.open_secret(aad.as_bytes(), &blob)?;
                if raw.len() != 32 {
                    return Err(RelayError::storage("stored chain key has wrong length"));
                }
                let mut key = Zeroizing::new([0u8; 32]);
                key.copy_from_slice(&raw);
                Ok(Some((idx.max(0) as u32, key)))
            }
        }
    }

    pub fn store_skipped_message_key(
        &self,
        chat_id: &str,
        sender_id: &str,
        epoch: u64,
        msg_index: u32,
        msg_key: &[u8; 32],
    ) -> Result<()> {
        let aad = format!("skip:{chat_id}:{sender_id}:{epoch}:{msg_index}");
        let sealed = self.seal_secret(aad.as_bytes(), msg_key)?;
        let conn = self.conn.lock();
        conn.execute(
            "INSERT OR IGNORE INTO group_skipped_keys
                (chat_id, sender_id, epoch, msg_index, message_key, created_at_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                chat_id,
                sender_id,
                epoch as i64,
                msg_index as i64,
                sealed,
                now_ms()
            ],
        )?;
        // Cap stored skipped keys per sender chain to bound storage.
        conn.execute(
            "DELETE FROM group_skipped_keys
             WHERE chat_id=?1 AND sender_id=?2 AND epoch=?3
               AND msg_index NOT IN (
                   SELECT msg_index FROM group_skipped_keys
                   WHERE chat_id=?1 AND sender_id=?2 AND epoch=?3
                   ORDER BY msg_index DESC LIMIT ?4
               )",
            params![
                chat_id,
                sender_id,
                epoch as i64,
                MAX_SKIPPED_KEYS_PER_CHAIN as i64
            ],
        )?;
        Ok(())
    }

    pub fn take_skipped_message_key(
        &self,
        chat_id: &str,
        sender_id: &str,
        epoch: u64,
        msg_index: u32,
    ) -> Result<Option<Zeroizing<[u8; 32]>>> {
        let conn = self.conn.lock();
        let blob: Option<Vec<u8>> = conn
            .query_row(
                "SELECT message_key FROM group_skipped_keys
                 WHERE chat_id=?1 AND sender_id=?2 AND epoch=?3 AND msg_index=?4",
                params![chat_id, sender_id, epoch as i64, msg_index as i64],
                |r| r.get(0),
            )
            .optional()?;
        if blob.is_some() {
            conn.execute(
                "DELETE FROM group_skipped_keys
                 WHERE chat_id=?1 AND sender_id=?2 AND epoch=?3 AND msg_index=?4",
                params![chat_id, sender_id, epoch as i64, msg_index as i64],
            )?;
        }
        drop(conn);
        match blob {
            None => Ok(None),
            Some(b) => {
                let aad = format!("skip:{chat_id}:{sender_id}:{epoch}:{msg_index}");
                let raw = self.open_secret(aad.as_bytes(), &b)?;
                if raw.len() != 32 {
                    return Err(RelayError::storage("skipped message key has wrong length"));
                }
                let mut key = Zeroizing::new([0u8; 32]);
                key.copy_from_slice(&raw);
                Ok(Some(key))
            }
        }
    }

    pub fn group_creator(&self, group_id: &str) -> Result<Option<String>> {
        let conn = self.conn.lock();
        let creator: Option<Option<String>> = conn
            .query_row(
                "SELECT creator_id FROM chats WHERE id=?1 AND kind='group'",
                params![group_id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(creator.flatten())
    }

    pub fn remove_group_member(&self, chat_id: &str, user_id: &str) -> Result<u32> {
        let conn = self.conn.lock();
        conn.execute(
            "DELETE FROM chat_members WHERE chat_id=?1 AND user_id=?2",
            params![chat_id, user_id],
        )?;
        let remaining: i64 = conn.query_row(
            "SELECT COUNT(*) FROM chat_members WHERE chat_id=?1",
            params![chat_id],
            |row| row.get(0),
        )?;
        Ok(remaining.max(0) as u32)
    }

    pub fn delete_chat_local(&self, chat_id: &str) -> Result<Vec<String>> {
        let conn = self.conn.lock();
        let mut paths = Vec::new();
        {
            let mut stmt = conn.prepare(
                "SELECT file_path FROM media WHERE chat_id=?1 AND file_path IS NOT NULL",
            )?;
            let rows = stmt.query_map(params![chat_id], |row| row.get::<_, String>(0))?;
            for p in rows.filter_map(|r| r.ok()) {
                paths.push(p);
            }
        }
        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM outbox WHERE message_id IN (SELECT id FROM messages WHERE chat_id=?1)",
            params![chat_id],
        )?;
        tx.execute("DELETE FROM media WHERE chat_id=?1", params![chat_id])?;
        tx.execute("DELETE FROM chats WHERE id=?1", params![chat_id])?;
        tx.commit()?;
        Ok(paths)
    }

    pub fn get_group(&self, group_id: &str) -> Result<Option<GroupInfo>> {
        let conn = self.conn.lock();
        let row = conn
            .query_row(
                "SELECT id, title, sender_key, created_at_ms FROM chats WHERE id=?1 AND kind='group'",
                params![group_id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, Option<Vec<u8>>>(2)?,
                        row.get::<_, i64>(3)?,
                    ))
                },
            )
            .optional()?;
        drop(conn);
        match row {
            Some((id, name, Some(blob), created_at)) => {
                let raw = self.open_secret(format!("group:{id}").as_bytes(), &blob)?;
                if raw.len() != 32 {
                    return Ok(None);
                }
                Ok(Some(GroupInfo {
                    group_id: id,
                    name,
                    group_key: raw.to_vec(),
                    created_at,
                }))
            }
            _ => Ok(None),
        }
    }

    pub fn list_group_ids(&self) -> Result<Vec<String>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare("SELECT id FROM chats WHERE kind='group'")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    pub fn upsert_group_member_seen(
        &self,
        chat_id: &str,
        user_id: &str,
        nickname: &str,
        ed_public: &[u8; 32],
        x_public: &[u8; 32],
        last_seen_ms: i64,
    ) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO chat_members (chat_id, user_id, nickname, ed_public, x_public, last_seen_ms)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(chat_id, user_id) DO UPDATE SET
                nickname = excluded.nickname,
                ed_public = excluded.ed_public,
                last_seen_ms = MAX(COALESCE(chat_members.last_seen_ms, 0), excluded.last_seen_ms)",
            params![
                chat_id,
                user_id,
                nickname,
                ed_public.to_vec(),
                x_public.to_vec(),
                last_seen_ms,
            ],
        )?;
        Ok(())
    }

    pub fn replace_group_members(
        &self,
        chat_id: &str,
        members: &[crate::models::MemberDescriptor],
    ) -> Result<()> {
        let conn = self.conn.lock();
        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM chat_members WHERE chat_id=?1",
            params![chat_id],
        )?;
        for member in members {
            tx.execute(
                "INSERT OR REPLACE INTO chat_members
                    (chat_id,user_id,nickname,ed_public,x_public)
                 VALUES (?1,?2,?3,?4,?5)",
                params![
                    chat_id,
                    member.user_id,
                    member.nickname,
                    member.ed25519_public_key.to_vec(),
                    member.x25519_public_key.to_vec(),
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn add_group_member(
        &self,
        chat_id: &str,
        member: &crate::models::MemberDescriptor,
    ) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT OR REPLACE INTO chat_members
                (chat_id,user_id,nickname,ed_public,x_public)
             VALUES (?1,?2,?3,?4,?5)",
            params![
                chat_id,
                member.user_id,
                member.nickname,
                member.ed25519_public_key.to_vec(),
                member.x25519_public_key.to_vec(),
            ],
        )?;
        Ok(())
    }

    pub fn group_key(&self, chat_id: &str) -> Result<Option<(Zeroizing<[u8; 32]>, u64)>> {
        let conn = self.conn.lock();
        let row = conn
            .query_row(
                "SELECT sender_key, sender_key_epoch FROM chats WHERE id=?1 AND kind='group'",
                params![chat_id],
                |row| Ok((row.get::<_, Option<Vec<u8>>>(0)?, row.get::<_, i64>(1)?)),
            )
            .optional()?;
        drop(conn);
        match row {
            Some((Some(blob), epoch)) => {
                let raw = self.open_secret(format!("group:{chat_id}").as_bytes(), &blob)?;
                if raw.len() != 32 {
                    return Err(RelayError::storage("stored group key has wrong length"));
                }
                let mut key = Zeroizing::new([0u8; 32]);
                key.copy_from_slice(&raw);
                Ok(Some((key, epoch.max(1) as u64)))
            }
            _ => Ok(None),
        }
    }

    pub fn chat_kind(&self, chat_id: &str) -> Result<ChatKind> {
        let conn = self.conn.lock();
        let kind: Option<String> = conn
            .query_row(
                "SELECT kind FROM chats WHERE id=?1",
                params![chat_id],
                |row| row.get(0),
            )
            .optional()?;
        match kind.as_deref() {
            Some("direct") => Ok(ChatKind::Direct),
            Some("group") => Ok(ChatKind::Group),
            Some("broadcast") => Ok(ChatKind::Broadcast),
            _ => Err(RelayError::UnknownChat {
                chat_id: chat_id.to_string(),
            }),
        }
    }

    pub fn chat_title(&self, chat_id: &str) -> Result<String> {
        let conn = self.conn.lock();
        conn.query_row(
            "SELECT title FROM chats WHERE id=?1",
            params![chat_id],
            |row| row.get(0),
        )
        .optional()?
        .ok_or_else(|| RelayError::UnknownChat {
            chat_id: chat_id.to_string(),
        })
    }

    pub fn chat_member_ids(&self, chat_id: &str) -> Result<Vec<String>> {
        let conn = self.conn.lock();
        let mut stmt =
            conn.prepare("SELECT user_id FROM chat_members WHERE chat_id=?1 ORDER BY nickname")?;
        let rows = stmt.query_map(params![chat_id], |row| row.get::<_, String>(0))?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    pub fn chat_members(&self, chat_id: &str) -> Result<Vec<crate::models::MemberDescriptor>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT user_id,nickname,ed_public,x_public FROM chat_members WHERE chat_id=?1 ORDER BY nickname",
        )?;
        let rows = stmt.query_map(params![chat_id], |row| {
            let ed: Vec<u8> = row.get(2)?;
            let x: Vec<u8> = row.get(3)?;
            let ed: [u8; 32] = ed.try_into().map_err(|_| {
                rusqlite::Error::FromSqlConversionFailure(
                    0,
                    rusqlite::types::Type::Blob,
                    Box::new(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        "ed key length",
                    )),
                )
            })?;
            let x: [u8; 32] = x.try_into().map_err(|_| {
                rusqlite::Error::FromSqlConversionFailure(
                    0,
                    rusqlite::types::Type::Blob,
                    Box::new(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        "x key length",
                    )),
                )
            })?;
            Ok(crate::models::MemberDescriptor {
                user_id: row.get(0)?,
                nickname: row.get(1)?,
                ed25519_public_key: ed,
                x25519_public_key: x,
            })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    pub fn list_chats(&self, my_user_id: &str) -> Result<Vec<ChatSummary>> {
        let conn = self.conn.lock();
        let nearby_cutoff = now_ms().saturating_sub(5 * 60 * 1000);
        let mut stmt = conn.prepare(
            "SELECT c.id,c.title,c.kind,c.last_message_preview,c.last_message_at_ms,c.unread,c.ttl,
                    (SELECT COUNT(*) FROM chat_members m WHERE m.chat_id=c.id),
                    (SELECT COUNT(*) FROM chat_members m WHERE m.chat_id=c.id AND m.user_id!=?1 AND COALESCE(m.last_seen_ms,0)>=?2),
                    c.creator_id
             FROM chats c
             ORDER BY (c.kind='broadcast') DESC,
                      COALESCE((SELECT MAX(m.rowid) FROM messages m WHERE m.chat_id=c.id), 0) DESC,
                      c.last_message_at_ms DESC, c.title COLLATE NOCASE",
        )?;
        let mut chats = Vec::new();
        let rows = stmt.query_map(params![my_user_id, nearby_cutoff], |row| {
            let kind: String = row.get(2)?;
            let mut member_count: u32 = row.get(7)?;
            let nearby_member_count: u32 = if kind == "group" { row.get(8)? } else { 0 };
            let creator_id: Option<String> = row.get(9)?;
            let parsed_kind = parse_chat_kind(&kind);
            let can_delete = match parsed_kind {
                ChatKind::Direct => true,
                ChatKind::Group => !my_user_id.is_empty() && creator_id.as_deref() == Some(my_user_id),
                ChatKind::Broadcast => false,
            };
            if kind == "direct" {
                member_count = 2;
            }
            Ok(ChatSummary {
                id: row.get(0)?,
                title: row.get(1)?,
                kind: parsed_kind,
                last_message_preview: row.get(3)?,
                last_message_at_ms: row.get(4)?,
                unread_count: row.get::<_, i64>(5)?.max(0) as u32,
                member_count: member_count.max(1),
                nearby_member_count,
                can_delete,
                ttl: row.get::<_, i64>(6)?.clamp(0, 255) as u8,
            })
        })?;
        for chat in rows {
            let chat = chat?;
            if chat.kind == ChatKind::Direct
                && !chat.id.contains(my_user_id)
                && chat.kind != ChatKind::Broadcast
            {
                // Keep the row: it may be a local draft. Filtering by member is
                // handled by the UI. The check only documents the chat format.
            }
            chats.push(chat);
        }
        Ok(chats)
    }

    pub fn mark_chat_read(&self, chat_id: &str) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute("UPDATE chats SET unread=0 WHERE id=?1", params![chat_id])?;
        Ok(())
    }

    fn bump_chat(
        &self,
        conn: &Connection,
        chat_id: &str,
        preview: &str,
        ts: i64,
        unread: bool,
    ) -> Result<()> {
        conn.execute(
            "UPDATE chats SET last_message_at_ms=?2, last_message_preview=?3,
                    unread=unread + CASE WHEN ?4 THEN 1 ELSE 0 END
             WHERE id=?1",
            params![chat_id, ts, preview, unread as i32],
        )?;
        Ok(())
    }

    // ---------------------------------------------------------------------
    // Messages
    // ---------------------------------------------------------------------

    pub fn insert_message(&self, message: &Message, media_id: Option<&str>) -> Result<bool> {
        let conn = self.conn.lock();
        let changed = conn.execute(
            "INSERT OR IGNORE INTO messages
                (id,chat_id,sender_id,sender_name,kind,text,reply_to,status,is_outgoing,
                 timestamp_ms,delivered_at_ms,packet_id,media_id)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
            params![
                message.id,
                message.chat_id,
                message.sender_id,
                message.sender_name,
                message_kind_str(message.kind),
                message.text,
                message.reply_to_id,
                message_status_str(message.status),
                message.is_outgoing as i32,
                message.timestamp_ms,
                message.delivered_at_ms,
                message.packet_id,
                media_id,
            ],
        )?;
        if changed > 0 {
            let preview = if message.text.is_empty() {
                match message.kind {
                    MessageKind::Image => "Фото".to_string(),
                    MessageKind::Voice => "Голосовое сообщение".to_string(),
                    MessageKind::File => "Файл".to_string(),
                    MessageKind::Broadcast => "Эфир".to_string(),
                    _ => String::new(),
                }
            } else {
                message.text.clone()
            };
            let preview: String = preview.chars().take(120).collect();
            self.bump_chat(
                &conn,
                &message.chat_id,
                &preview,
                message.timestamp_ms,
                !message.is_outgoing,
            )?;
        }
        Ok(changed > 0)
    }

    pub fn set_message_media_id(&self, message_id: &str, media_id: &str) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "UPDATE messages SET media_id=?2 WHERE id=?1",
            params![message_id, media_id],
        )?;
        Ok(())
    }

    pub fn update_message_status(
        &self,
        message_id: &str,
        status: MessageStatus,
        delivered_at_ms: Option<i64>,
    ) -> Result<Option<Message>> {
        let conn = self.conn.lock();
        conn.execute(
            "UPDATE messages SET status=?2, delivered_at_ms=COALESCE(?3, delivered_at_ms)
             WHERE id=?1 AND (status!='delivered' OR ?2='delivered')",
            params![message_id, message_status_str(status), delivered_at_ms],
        )?;
        drop(conn);
        self.get_message(message_id)
    }

    pub fn get_message(&self, message_id: &str) -> Result<Option<Message>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT m.id,m.chat_id,m.sender_id,m.sender_name,m.kind,m.text,m.reply_to,m.status,
                    m.is_outgoing,m.timestamp_ms,m.delivered_at_ms,m.packet_id,
                    md.id,md.media_type,md.mime_type,md.file_name,md.file_path,md.size_bytes,
                    md.duration_ms,md.width,md.height,md.chunk_size,md.total_chunks,
                    md.received_chunks,md.complete,md.sha256_hex
             FROM messages m LEFT JOIN media md ON md.id=m.media_id
             WHERE m.id=?1",
        )?;
        let message = stmt
            .query_row(params![message_id], message_from_joined_row)
            .optional()?;
        Ok(message)
    }

    pub fn list_messages(
        &self,
        chat_id: &str,
        limit: u32,
        before_ms: Option<i64>,
    ) -> Result<Vec<Message>> {
        let conn = self.conn.lock();
        let cutoff = before_ms.unwrap_or(i64::MAX);
        let mut stmt = conn.prepare(
            "SELECT m.id,m.chat_id,m.sender_id,m.sender_name,m.kind,m.text,m.reply_to,m.status,
                    m.is_outgoing,m.timestamp_ms,m.delivered_at_ms,m.packet_id,
                    md.id,md.media_type,md.mime_type,md.file_name,md.file_path,md.size_bytes,
                    md.duration_ms,md.width,md.height,md.chunk_size,md.total_chunks,
                    md.received_chunks,md.complete,md.sha256_hex
             FROM messages m LEFT JOIN media md ON md.id=m.media_id
             WHERE m.chat_id=?1 AND m.timestamp_ms < ?2
             ORDER BY m.rowid DESC LIMIT ?3",
        )?;
        let rows = stmt.query_map(
            params![chat_id, cutoff, limit.clamp(1, 500)],
            message_from_joined_row,
        )?;
        let mut out: Vec<Message> = rows.filter_map(|r| r.ok()).collect();
        out.reverse();
        Ok(out)
    }

    pub fn latest_messages(&self, limit: u32) -> Result<Vec<Message>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT m.id,m.chat_id,m.sender_id,m.sender_name,m.kind,m.text,m.reply_to,m.status,
                    m.is_outgoing,m.timestamp_ms,m.delivered_at_ms,m.packet_id,
                    md.id,md.media_type,md.mime_type,md.file_name,md.file_path,md.size_bytes,
                    md.duration_ms,md.width,md.height,md.chunk_size,md.total_chunks,
                    md.received_chunks,md.complete,md.sha256_hex
             FROM messages m LEFT JOIN media md ON md.id=m.media_id
             ORDER BY m.timestamp_ms DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit.clamp(1, 500)], message_from_joined_row)?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    // ---------------------------------------------------------------------
    // Media
    // ---------------------------------------------------------------------

    pub fn insert_media(
        &self,
        manifest: &MediaManifest,
        message_id: &str,
        chat_id: &str,
        file_path: Option<&str>,
        complete: bool,
    ) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT OR REPLACE INTO media
                (id,message_id,chat_id,media_type,mime_type,file_name,file_path,size_bytes,
                 duration_ms,width,height,chunk_size,total_chunks,received_chunks,complete,sha256_hex)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16)",
            params![
                manifest.media_id,
                message_id,
                chat_id,
                media_type_str(manifest.media_type),
                manifest.mime_type,
                manifest.file_name,
                file_path,
                manifest.size_bytes as i64,
                manifest.duration_ms,
                manifest.width,
                manifest.height,
                manifest.chunk_size,
                manifest.total_chunks,
                if complete { manifest.total_chunks } else { 0 },
                complete as i32,
                manifest.sha256_hex,
            ],
        )?;
        conn.execute(
            "UPDATE messages SET media_id=?2 WHERE id=?1",
            params![message_id, manifest.media_id],
        )?;
        Ok(())
    }

    pub fn media_message_id(&self, media_id: &str) -> Result<Option<String>> {
        let conn = self.conn.lock();
        Ok(conn
            .query_row(
                "SELECT message_id FROM media WHERE id=?1",
                params![media_id],
                |row| row.get(0),
            )
            .optional()?)
    }

    pub fn store_media_chunk(
        &self,
        media_id: &str,
        index: u32,
        data: &[u8],
    ) -> Result<(u32, u32, bool)> {
        let conn = self.conn.lock();
        let total: u32 = conn
            .query_row(
                "SELECT total_chunks FROM media WHERE id=?1",
                params![media_id],
                |row| row.get::<_, i64>(0),
            )
            .optional()?
            .ok_or_else(|| RelayError::protocol("media chunk for unknown media id"))?
            .clamp(0, u32::MAX as i64) as u32;
        conn.execute(
            "INSERT OR IGNORE INTO media_chunks (media_id,chunk_index,data) VALUES (?1,?2,?3)",
            params![media_id, index, data],
        )?;
        let received: u32 = conn.query_row(
            "SELECT COUNT(*) FROM media_chunks WHERE media_id=?1",
            params![media_id],
            |row| row.get::<_, i64>(0),
        )? as u32;
        let complete = received >= total && total > 0;
        conn.execute(
            "UPDATE media SET received_chunks=?2, complete=?3 WHERE id=?1",
            params![media_id, received, complete as i32],
        )?;
        Ok((received.min(total), total, complete))
    }

    pub fn media_chunks(&self, media_id: &str) -> Result<Vec<(u32, Vec<u8>)>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT chunk_index,data FROM media_chunks WHERE media_id=?1 ORDER BY chunk_index",
        )?;
        let rows = stmt.query_map(params![media_id], |row| {
            Ok((row.get::<_, i64>(0)? as u32, row.get::<_, Vec<u8>>(1)?))
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    pub fn media(&self, media_id: &str) -> Result<Option<MediaInfo>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id,media_type,mime_type,file_name,file_path,size_bytes,duration_ms,width,height,
                    chunk_size,total_chunks,received_chunks,complete,sha256_hex
             FROM media WHERE id=?1",
        )?;
        Ok(stmt
            .query_row(params![media_id], media_from_row)
            .optional()?)
    }

    pub fn media_for_message(&self, message_id: &str) -> Result<Option<MediaInfo>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id,media_type,mime_type,file_name,file_path,size_bytes,duration_ms,width,height,
                    chunk_size,total_chunks,received_chunks,complete,sha256_hex
             FROM media WHERE message_id=?1",
        )?;
        Ok(stmt
            .query_row(params![message_id], media_from_row)
            .optional()?)
    }

    pub fn set_media_path(&self, media_id: &str, file_path: &str) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "UPDATE media SET file_path=?2 WHERE id=?1",
            params![media_id, file_path],
        )?;
        Ok(())
    }

    pub fn clear_noise_outbox(&self, peer_id: &str) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "DELETE FROM outbox WHERE peer_id=?1 AND kind='NOISE'",
            params![peer_id],
        )?;
        Ok(())
    }

    pub fn complete_media(&self, media_id: &str, file_path: &str) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "UPDATE media SET file_path=?2, complete=1, received_chunks=total_chunks WHERE id=?1",
            params![media_id, file_path],
        )?;
        Ok(())
    }

    pub fn delete_media_chunks(&self, media_id: &str) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "DELETE FROM media_chunks WHERE media_id=?1",
            params![media_id],
        )?;
        Ok(())
    }

    pub fn media_storage_bytes(&self) -> Result<u64> {
        let conn = self.conn.lock();
        let size: i64 = conn.query_row(
            "SELECT COALESCE(SUM(LENGTH(data)),0) FROM media_chunks",
            [],
            |row| row.get(0),
        )?;
        Ok(size.max(0) as u64)
    }

    // ---------------------------------------------------------------------
    // Outbox and relay pool
    // ---------------------------------------------------------------------

    pub fn enqueue_packet(
        &self,
        packet_id: &[u8; 16],
        peer_id: &str,
        bytes: &[u8],
        kind: &str,
        priority: u8,
        message_id: Option<&str>,
    ) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT OR IGNORE INTO outbox
                (packet_id,peer_id,bytes,kind,priority,message_id,attempts,last_sent_at_ms,created_at_ms)
             VALUES (?1,?2,?3,?4,?5,?6,0,NULL,?7)",
            params![
                packet_id.to_vec(),
                peer_id,
                bytes,
                kind,
                priority as i32,
                message_id,
                now_ms()
            ],
        )?;
        Ok(())
    }

    /// Selective retransmit with exponential backoff:
    /// attempt 0 -> immediate, 1 -> 4s, 2 -> 8s, 3 -> 16s, 4 -> 32s, 5 -> 64s, 6 -> 128s, >=7 -> 256s.
    pub fn next_outbox(
        &self,
        now: i64,
        limit: u32,
        _base_retry_ms: i64,
    ) -> Result<Vec<StoredPacket>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT packet_id,peer_id,bytes,kind,priority,message_id,attempts,last_sent_at_ms,created_at_ms
             FROM outbox
             WHERE last_sent_at_ms IS NULL
                OR (?1 - last_sent_at_ms) >= (
                    CASE
                        WHEN attempts <= 0 THEN 0
                        WHEN attempts = 1 THEN 4000
                        WHEN attempts = 2 THEN 8000
                        WHEN attempts = 3 THEN 16000
                        WHEN attempts = 4 THEN 32000
                        WHEN attempts = 5 THEN 64000
                        WHEN attempts = 6 THEN 128000
                        ELSE 256000
                    END
                )
             ORDER BY priority ASC, created_at_ms ASC, packet_id ASC
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![now, limit.clamp(1, 256)], |row| {
            Ok(StoredPacket {
                packet_id: blob_id(row.get::<_, Vec<u8>>(0)?)?,
                peer_id: row.get(1)?,
                bytes: row.get(2)?,
                kind: row.get(3)?,
                priority: row.get::<_, i32>(4)?.clamp(0, 255) as u8,
                message_id: row.get(5)?,
                attempts: row.get::<_, i64>(6)?.max(0) as u32,
                last_sent_at_ms: row.get(7)?,
                created_at_ms: row.get(8)?,
            })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    pub fn mark_outbox_attempted(&self, packet_id: &[u8; 16]) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "UPDATE outbox SET attempts=attempts+1,last_sent_at_ms=?2 WHERE packet_id=?1",
            params![packet_id.to_vec(), now_ms()],
        )?;
        Ok(())
    }

    pub fn acknowledge_message(&self, message_id: &str, peer_id: &str) -> Result<()> {
        let conn = self.conn.lock();
        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM outbox WHERE message_id=?1 AND (peer_id=?2 OR peer_id='*')",
            params![message_id, peer_id],
        )?;
        tx.execute(
            "UPDATE messages SET status='delivered', delivered_at_ms=?3
             WHERE id=?1 AND is_outgoing=1 AND status!='delivered'",
            params![message_id, peer_id, now_ms()],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn delete_outbox_packet(&self, packet_id: &[u8; 16]) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "DELETE FROM outbox WHERE packet_id=?1",
            params![packet_id.to_vec()],
        )?;
        Ok(())
    }

    pub fn pending_text_outbox_for_peer(&self, peer_id: &str) -> Result<Vec<([u8; 16], String)>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT packet_id, message_id FROM outbox
             WHERE peer_id=?1 AND kind='TEXT' AND message_id IS NOT NULL",
        )?;
        let rows = stmt.query_map(params![peer_id], |row| {
            Ok((
                blob_id(row.get::<_, Vec<u8>>(0)?)?,
                row.get::<_, String>(1)?,
            ))
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    pub fn store_relay_packet(
        &self,
        packet_id: &[u8; 16],
        bytes: &[u8],
        kind: &str,
        ttl: u8,
        quota_bytes: u64,
        expires_at_ms: i64,
    ) -> Result<bool> {
        if bytes.len() as u64 > quota_bytes {
            return Ok(false);
        }
        let conn = self.conn.lock();
        let already: bool = conn
            .query_row(
                "SELECT 1 FROM relay_pool WHERE packet_id=?1",
                params![packet_id.to_vec()],
                |_| Ok(true),
            )
            .optional()?
            .unwrap_or(false);
        if already {
            return Ok(false);
        }
        let tx = conn.unchecked_transaction()?;
        let mut total: u64 = tx.query_row(
            "SELECT COALESCE(SUM(LENGTH(bytes)),0) FROM relay_pool",
            [],
            |row| row.get::<_, i64>(0),
        )? as u64;
        while total + bytes.len() as u64 > quota_bytes {
            let oldest: Option<Vec<u8>> = tx
                .query_row(
                    "SELECT packet_id FROM relay_pool ORDER BY stored_at_ms ASC LIMIT 1",
                    [],
                    |row| row.get(0),
                )
                .optional()?;
            match oldest {
                Some(id) => {
                    tx.execute("DELETE FROM relay_pool WHERE packet_id=?1", params![id])?;
                    // Recompute from the database rather than trusting an
                    // arithmetic estimate after deletes.
                    total = tx.query_row(
                        "SELECT COALESCE(SUM(LENGTH(bytes)),0) FROM relay_pool",
                        [],
                        |row| row.get::<_, i64>(0),
                    )? as u64;
                }
                None => break,
            }
        }
        tx.execute(
            "INSERT OR IGNORE INTO relay_pool
                (packet_id,bytes,kind,ttl,stored_at_ms,last_sent_at_ms,expires_at_ms)
             VALUES (?1,?2,?3,?4,?5,NULL,?6)",
            params![
                packet_id.to_vec(),
                bytes,
                kind,
                ttl as i32,
                now_ms(),
                expires_at_ms
            ],
        )?;
        tx.commit()?;
        Ok(true)
    }

    pub fn next_relay_packets(&self, now: i64, limit: u32) -> Result<Vec<StoredRelayPacket>> {
        let conn = self.conn.lock();
        conn.execute(
            "DELETE FROM relay_pool WHERE expires_at_ms <= ?1",
            params![now],
        )?;
        let mut stmt = conn.prepare(
            "SELECT packet_id,bytes,kind,stored_at_ms FROM relay_pool
             WHERE last_sent_at_ms IS NULL OR last_sent_at_ms <= ?1
             ORDER BY stored_at_ms ASC LIMIT ?2",
        )?;
        let cutoff = now.saturating_sub(45_000);
        let rows = stmt.query_map(params![cutoff, limit.clamp(1, 128)], |row| {
            Ok(StoredRelayPacket {
                packet_id: blob_id(row.get::<_, Vec<u8>>(0)?)?,
                bytes: row.get(1)?,
                kind: row.get(2)?,
                stored_at_ms: row.get(3)?,
            })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    pub fn clear_relay_pool(&self) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute("DELETE FROM relay_pool", [])?;
        Ok(())
    }

    pub fn reset_relay_attempts(&self) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute("UPDATE relay_pool SET last_sent_at_ms=NULL", [])?;
        Ok(())
    }

    pub fn mark_relay_attempted(&self, packet_id: &[u8; 16], ttl: u8) -> Result<()> {
        let conn = self.conn.lock();
        if ttl == 0 {
            conn.execute(
                "DELETE FROM relay_pool WHERE packet_id=?1",
                params![packet_id.to_vec()],
            )?;
        } else {
            conn.execute(
                "UPDATE relay_pool SET ttl=?2, last_sent_at_ms=?3 WHERE packet_id=?1",
                params![packet_id.to_vec(), ttl as i32, now_ms()],
            )?;
        }
        Ok(())
    }

    // ---------------------------------------------------------------------
    // Peer Reputation Scoring
    // ---------------------------------------------------------------------

    pub fn record_peer_forward(&self, peer_id: &str) -> Result<()> {
        if peer_id.trim().is_empty() || peer_id == "*" {
            return Ok(());
        }
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO peer_reputation (peer_id, score, forwarded_count, acked_count, drop_count, updated_at_ms)
             VALUES (?1, 0.6, 1, 0, 0, ?2)
             ON CONFLICT(peer_id) DO UPDATE SET
                forwarded_count = forwarded_count + 1,
                updated_at_ms = ?2",
            params![peer_id, now_ms()],
        )?;
        Ok(())
    }

    pub fn record_peer_ack_or_progress(&self, peer_id: &str) -> Result<()> {
        if peer_id.trim().is_empty() || peer_id == "*" {
            return Ok(());
        }
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO peer_reputation (peer_id, score, forwarded_count, acked_count, drop_count, updated_at_ms)
             VALUES (?1, 0.72, 0, 1, 0, ?2)
             ON CONFLICT(peer_id) DO UPDATE SET
                acked_count = acked_count + 1,
                score = MIN(1.0, score + 0.08 * (1.0 - score)),
                updated_at_ms = ?2",
            params![peer_id, now_ms()],
        )?;
        Ok(())
    }

    pub fn record_peer_drop(&self, peer_id: &str) -> Result<()> {
        if peer_id.trim().is_empty() || peer_id == "*" {
            return Ok(());
        }
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO peer_reputation (peer_id, score, forwarded_count, acked_count, drop_count, updated_at_ms)
             VALUES (?1, 0.45, 0, 0, 1, ?2)
             ON CONFLICT(peer_id) DO UPDATE SET
                drop_count = drop_count + 1,
                score = MAX(0.05, score * 0.78),
                updated_at_ms = ?2",
            params![peer_id, now_ms()],
        )?;
        Ok(())
    }

    pub fn list_peer_reputations(&self) -> Result<Vec<PeerReputationInfo>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT peer_id, score, forwarded_count, acked_count, drop_count
             FROM peer_reputation ORDER BY score DESC, acked_count DESC",
        )?;
        let rows = stmt.query_map([], |row| {
            Ok(PeerReputationInfo {
                peer_id: row.get(0)?,
                score: row.get(1)?,
                forwarded_count: row.get::<_, i64>(2)?.max(0) as u64,
                acked_count: row.get::<_, i64>(3)?.max(0) as u64,
                drop_count: row.get::<_, i64>(4)?.max(0) as u64,
            })
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    pub fn peer_score(&self, peer_id: &str) -> Result<f64> {
        let conn = self.conn.lock();
        let score: Option<f64> = conn
            .query_row(
                "SELECT score FROM peer_reputation WHERE peer_id=?1",
                params![peer_id],
                |r| r.get(0),
            )
            .optional()?;
        Ok(score.unwrap_or(0.6))
    }

    // ---------------------------------------------------------------------
    // Replay protection and maintenance
    // ---------------------------------------------------------------------

    pub fn is_seen(&self, packet_id: &[u8; 16]) -> Result<bool> {
        let conn = self.conn.lock();
        let seen: Option<i32> = conn
            .query_row(
                "SELECT 1 FROM seen_packets WHERE packet_id=?1",
                params![packet_id.to_vec()],
                |row| row.get(0),
            )
            .optional()?;
        Ok(seen.is_some())
    }

    pub fn mark_seen(&self, packet_id: &[u8; 16], now: i64) -> Result<bool> {
        let conn = self.conn.lock();
        let changed = conn.execute(
            "INSERT OR IGNORE INTO seen_packets (packet_id,seen_at_ms) VALUES (?1,?2)",
            params![packet_id.to_vec(), now],
        )?;
        Ok(changed > 0)
    }

    pub fn cleanup(&self, now: i64, seen_retention_ms: i64) -> Result<()> {
        let conn = self.conn.lock();
        let cutoff = now.saturating_sub(seen_retention_ms);
        conn.execute(
            "DELETE FROM seen_packets WHERE seen_at_ms < ?1",
            params![cutoff],
        )?;
        conn.execute(
            "DELETE FROM relay_pool WHERE expires_at_ms <= ?1",
            params![now],
        )?;
        Ok(())
    }

    pub fn wipe_all(&self) -> Result<()> {
        let conn = self.conn.lock();
        let tx = conn.unchecked_transaction()?;
        for table in [
            "group_skipped_keys",
            "group_sender_chains",
            "media_chunks",
            "media",
            "messages",
            "chat_members",
            "chats",
            "contacts",
            "outbox",
            "relay_pool",
            "seen_packets",
            "peer_reputation",
            "key_rotation_history",
            "identity",
        ] {
            tx.execute(&format!("DELETE FROM {table}"), [])?;
        }
        tx.execute(
            "INSERT INTO chats
                (id, kind, title, ttl, created_at_ms, last_message_at_ms, last_message_preview, unread)
             VALUES (?1, 'broadcast', 'Локальный эфир (Рядом)', 2, ?2, 0, '', 0)",
            params![BROADCAST_CHAT_ID, now_ms()],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn stats(&self) -> Result<(u64, u64, u64, u64, u64)> {
        let conn = self.conn.lock();
        let outbox: i64 = conn.query_row("SELECT COUNT(*) FROM outbox", [], |r| r.get(0))?;
        let relay: i64 = conn.query_row("SELECT COUNT(*) FROM relay_pool", [], |r| r.get(0))?;
        let relay_bytes: i64 = conn.query_row(
            "SELECT COALESCE(SUM(LENGTH(bytes)),0) FROM relay_pool",
            [],
            |r| r.get(0),
        )?;
        let contacts: i64 = conn.query_row("SELECT COUNT(*) FROM contacts", [], |r| r.get(0))?;
        let messages: i64 = conn.query_row("SELECT COUNT(*) FROM messages", [], |r| r.get(0))?;
        Ok((
            outbox as u64,
            relay as u64,
            relay_bytes as u64,
            contacts as u64,
            messages as u64,
        ))
    }

    pub fn seen_count(&self) -> Result<u64> {
        let conn = self.conn.lock();
        let count: i64 = conn.query_row("SELECT COUNT(*) FROM seen_packets", [], |r| r.get(0))?;
        Ok(count as u64)
    }
}

// -------------------------------------------------------------------------
// Row conversion helpers
// -------------------------------------------------------------------------

fn contact_from_row(row: &Row<'_>) -> rusqlite::Result<Contact> {
    let ed: Vec<u8> = row.get(3)?;
    let x: Vec<u8> = row.get(4)?;
    let rev: Option<Vec<u8>> = row.get(5)?;
    Ok(Contact {
        id: row.get(0)?,
        nickname: row.get(1)?,
        user_id: row.get(2)?,
        ed25519_public_key: ed,
        x25519_public_key: x,
        revocation_public_key: rev,
        direct_chat_id: row.get(6)?,
        verified: row.get::<_, i32>(7)? != 0,
        key_changed_warning: row.get::<_, i32>(8)? != 0,
        revoked: row.get::<_, i32>(9)? != 0,
        rotation_seq: row.get::<_, i64>(10)?.max(0) as u64,
        added_at_ms: row.get(11)?,
        last_seen_ms: row.get(12)?,
    })
}

fn message_from_joined_row(row: &Row<'_>) -> rusqlite::Result<Message> {
    let kind: String = row.get(4)?;
    let status: String = row.get(7)?;
    let media = match row.get::<_, Option<String>>(12)? {
        Some(id) => Some(MediaInfo {
            id,
            media_type: parse_media_type(&row.get::<_, String>(13)?),
            mime_type: row.get(14)?,
            file_name: row.get(15)?,
            file_path: row.get(16)?,
            size_bytes: row.get::<_, i64>(17)?.max(0) as u64,
            duration_ms: row.get::<_, Option<i64>>(18)?.map(|v| v.max(0) as u32),
            width: row.get::<_, Option<i64>>(19)?.map(|v| v.max(0) as u32),
            height: row.get::<_, Option<i64>>(20)?.map(|v| v.max(0) as u32),
            chunk_size: row.get::<_, i64>(21)?.max(0) as u32,
            total_chunks: row.get::<_, i64>(22)?.max(0) as u32,
            received_chunks: row.get::<_, i64>(23)?.max(0) as u32,
            complete: row.get::<_, i32>(24)? != 0,
            sha256_hex: row.get(25)?,
        }),
        None => None,
    };
    Ok(Message {
        id: row.get(0)?,
        chat_id: row.get(1)?,
        sender_id: row.get(2)?,
        sender_name: row.get(3)?,
        kind: parse_message_kind(&kind),
        text: row.get(5)?,
        reply_to_id: row.get(6)?,
        status: parse_message_status(&status),
        is_outgoing: row.get::<_, i32>(8)? != 0,
        timestamp_ms: row.get(9)?,
        delivered_at_ms: row.get(10)?,
        packet_id: row.get(11)?,
        media,
    })
}

fn media_from_row(row: &Row<'_>) -> rusqlite::Result<MediaInfo> {
    Ok(MediaInfo {
        id: row.get(0)?,
        media_type: parse_media_type(&row.get::<_, String>(1)?),
        mime_type: row.get(2)?,
        file_name: row.get(3)?,
        file_path: row.get(4)?,
        size_bytes: row.get::<_, i64>(5)?.max(0) as u64,
        duration_ms: row.get::<_, Option<i64>>(6)?.map(|v| v.max(0) as u32),
        width: row.get::<_, Option<i64>>(7)?.map(|v| v.max(0) as u32),
        height: row.get::<_, Option<i64>>(8)?.map(|v| v.max(0) as u32),
        chunk_size: row.get::<_, i64>(9)?.max(0) as u32,
        total_chunks: row.get::<_, i64>(10)?.max(0) as u32,
        received_chunks: row.get::<_, i64>(11)?.max(0) as u32,
        complete: row.get::<_, i32>(12)? != 0,
        sha256_hex: row.get(13)?,
    })
}

fn blob_id(bytes: Vec<u8>) -> rusqlite::Result<[u8; 16]> {
    bytes.try_into().map_err(|_| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Blob,
            Box::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "packet id must be 16 bytes",
            )),
        )
    })
}

pub fn media_type_str(media_type: MediaType) -> &'static str {
    match media_type {
        MediaType::Image => "image",
        MediaType::Voice => "voice",
        MediaType::File => "file",
    }
}

fn parse_media_type(value: &str) -> MediaType {
    match value {
        "image" => MediaType::Image,
        "voice" => MediaType::Voice,
        _ => MediaType::File,
    }
}

fn message_kind_str(kind: MessageKind) -> &'static str {
    match kind {
        MessageKind::Text => "text",
        MessageKind::Image => "image",
        MessageKind::Voice => "voice",
        MessageKind::File => "file",
        MessageKind::System => "system",
        MessageKind::Broadcast => "broadcast",
    }
}

fn parse_message_kind(value: &str) -> MessageKind {
    match value {
        "text" => MessageKind::Text,
        "image" => MessageKind::Image,
        "voice" => MessageKind::Voice,
        "file" => MessageKind::File,
        "broadcast" => MessageKind::Broadcast,
        _ => MessageKind::System,
    }
}

fn message_status_str(status: MessageStatus) -> &'static str {
    match status {
        MessageStatus::Queued => "queued",
        MessageStatus::Sent => "sent",
        MessageStatus::Delivered => "delivered",
        MessageStatus::Failed => "failed",
        MessageStatus::Received => "received",
    }
}

fn parse_message_status(value: &str) -> MessageStatus {
    match value {
        "queued" => MessageStatus::Queued,
        "sent" => MessageStatus::Sent,
        "delivered" => MessageStatus::Delivered,
        "failed" => MessageStatus::Failed,
        _ => MessageStatus::Received,
    }
}

fn parse_chat_kind(value: &str) -> ChatKind {
    match value {
        "group" => ChatKind::Group,
        "broadcast" => ChatKind::Broadcast,
        _ => ChatKind::Direct,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text_message(id: &str, timestamp_ms: i64) -> Message {
        Message {
            id: id.to_string(),
            chat_id: BROADCAST_CHAT_ID.to_string(),
            sender_id: "peer".to_string(),
            sender_name: "peer".to_string(),
            kind: MessageKind::Broadcast,
            text: id.to_string(),
            media: None,
            reply_to_id: None,
            status: MessageStatus::Received,
            is_outgoing: false,
            timestamp_ms,
            delivered_at_ms: None,
            packet_id: Some(id.to_string()),
        }
    }

    #[test]
    fn messages_are_listed_by_arrival_order_not_sender_clock() {
        let db = Database::open_in_memory().expect("in-memory db");
        // The second packet arrives later but carries an older sender clock.
        // It must still render after the first packet, at the bottom.
        assert!(db
            .insert_message(&text_message("first", 2_000), None)
            .unwrap());
        assert!(db
            .insert_message(&text_message("second", 1_000), None)
            .unwrap());

        let messages = db.list_messages(BROADCAST_CHAT_ID, 10, None).unwrap();
        let ids: Vec<&str> = messages.iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, vec!["first", "second"]);
    }

    #[test]
    fn chat_summary_uses_local_arrival_order_for_late_messages() {
        let db = Database::open_in_memory().expect("in-memory db");
        db.insert_message(&text_message("first", 2_000), None)
            .unwrap();
        db.insert_message(&text_message("second", 1_000), None)
            .unwrap();

        let chats = db.list_chats("peer").unwrap();
        let broadcast = chats
            .iter()
            .find(|c| c.id == BROADCAST_CHAT_ID)
            .expect("broadcast chat");
        assert_eq!(broadcast.last_message_preview, "second");
    }
}
