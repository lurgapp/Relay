use std::path::Path;

use parking_lot::Mutex;
use rusqlite::{params, Connection, OptionalExtension, Row};

use crate::error::{RelayError, Result};
use crate::identity::Identity;
use crate::models::{
    now_ms, ChatKind, ChatSummary, Contact, GroupInfo, MediaInfo, MediaManifest, MediaType,
    Message, MessageKind, MessageStatus, BROADCAST_CHAT_ID,
};

pub const RELAY_POOL_QUOTA_BYTES: u64 = 150 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct StoredPacket {
    pub packet_id: [u8; 16],
    pub peer_id: String,
    pub bytes: Vec<u8>,
    pub kind: String,
    pub priority: u8,
    pub message_id: Option<String>,
    pub attempts: u32,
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
}

impl Database {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let conn = Connection::open(path)?;
        Self::configure(&conn)?;
        let db = Self {
            conn: Mutex::new(conn),
        };
        db.migrate()?;
        Ok(db)
    }

    #[allow(dead_code)]
    pub fn open_in_memory() -> Result<Self> {
        let conn = Connection::open_in_memory()?;
        Self::configure(&conn)?;
        let db = Self {
            conn: Mutex::new(conn),
        };
        db.migrate()?;
        Ok(db)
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
                x_public BLOB NOT NULL
            );

            CREATE TABLE IF NOT EXISTS contacts (
                id TEXT PRIMARY KEY,
                nickname TEXT NOT NULL,
                user_id TEXT NOT NULL UNIQUE,
                ed_public BLOB NOT NULL,
                x_public BLOB NOT NULL,
                direct_chat_id TEXT NOT NULL,
                verified INTEGER NOT NULL DEFAULT 0,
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

            PRAGMA user_version = 1;
            "#,
        )?;
        conn.execute(
            "INSERT OR IGNORE INTO chats
                (id, kind, title, ttl, created_at_ms, last_message_at_ms, last_message_preview, unread)
             VALUES (?1, 'broadcast', 'Локальный эфир (Рядом)', 2, ?2, 0, '', 0)",
            params![BROADCAST_CHAT_ID, now_ms()],
        )?;
        let has_last_seen: bool = {
            let mut stmt = conn.prepare("PRAGMA table_info(chat_members)")?;
            let cols = stmt.query_map([], |row| row.get::<_, String>(1))?;
            let found = cols.filter_map(|r| r.ok()).any(|c| c == "last_seen_ms");
            found
        };
        if !has_last_seen {
            conn.execute(
                "ALTER TABLE chat_members ADD COLUMN last_seen_ms INTEGER",
                [],
            )?;
        }
        let has_creator_id: bool = {
            let mut stmt = conn.prepare("PRAGMA table_info(chats)")?;
            let cols = stmt.query_map([], |row| row.get::<_, String>(1))?;
            let found = cols.filter_map(|r| r.ok()).any(|c| c == "creator_id");
            found
        };
        if !has_creator_id {
            conn.execute("ALTER TABLE chats ADD COLUMN creator_id TEXT", [])?;
        }
        Ok(())
    }

    // ---------------------------------------------------------------------
    // Identity
    // ---------------------------------------------------------------------

    pub fn save_identity(&self, identity: &Identity) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO identity (id, nickname, created_at_ms, ed_secret, x_secret, ed_public, x_public)
             VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(id) DO UPDATE SET
                nickname=excluded.nickname,
                ed_secret=excluded.ed_secret,
                x_secret=excluded.x_secret,
                ed_public=excluded.ed_public,
                x_public=excluded.x_public",
            params![
                identity.nickname,
                identity.created_at_ms,
                identity.secret_ed25519().to_vec(),
                identity.secret_x25519().to_vec(),
                identity.ed25519_public().to_vec(),
                identity.x25519_public().to_vec(),
            ],
        )?;
        Ok(())
    }

    pub fn load_identity(&self) -> Result<Option<Identity>> {
        let conn = self.conn.lock();
        let row = conn
            .query_row(
                "SELECT nickname, created_at_ms, ed_secret, x_secret FROM identity WHERE id=1",
                [],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, i64>(1)?,
                        row.get::<_, Vec<u8>>(2)?,
                        row.get::<_, Vec<u8>>(3)?,
                    ))
                },
            )
            .optional()?;
        match row {
            None => Ok(None),
            Some((nickname, created_at, ed, x)) => {
                let ed: [u8; 32] = ed
                    .try_into()
                    .map_err(|_| RelayError::storage("stored Ed25519 key has wrong length"))?;
                let x: [u8; 32] = x
                    .try_into()
                    .map_err(|_| RelayError::storage("stored X25519 key has wrong length"))?;
                Ok(Some(Identity::from_secret_parts(
                    nickname, created_at, ed, x,
                )))
            }
        }
    }

    // ---------------------------------------------------------------------
    // Contacts & chats
    // ---------------------------------------------------------------------

    pub fn upsert_contact(&self, contact: &Contact) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO contacts
                (id, nickname, user_id, ed_public, x_public, direct_chat_id, verified, added_at_ms, last_seen_ms)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)
             ON CONFLICT(id) DO UPDATE SET
                nickname=excluded.nickname,
                ed_public=excluded.ed_public,
                x_public=excluded.x_public,
                verified=MAX(contacts.verified, excluded.verified),
                last_seen_ms=COALESCE(excluded.last_seen_ms, contacts.last_seen_ms)",
            params![
                contact.id,
                contact.nickname,
                contact.user_id,
                contact.ed25519_public_key,
                contact.x25519_public_key,
                contact.direct_chat_id,
                contact.verified as i32,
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
            "SELECT id,nickname,user_id,ed_public,x_public,direct_chat_id,verified,added_at_ms,last_seen_ms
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
            "SELECT id,nickname,user_id,ed_public,x_public,direct_chat_id,verified,added_at_ms,last_seen_ms
             FROM contacts WHERE user_id=?1 OR id=?1 LIMIT 1",
        )?;
        let result = stmt
            .query_row(params![user_id], contact_from_row)
            .optional()?;
        Ok(result)
    }

    pub fn list_contacts(&self) -> Result<Vec<Contact>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT id,nickname,user_id,ed_public,x_public,direct_chat_id,verified,added_at_ms,last_seen_ms
             FROM contacts ORDER BY nickname COLLATE NOCASE",
        )?;
        let rows = stmt.query_map([], contact_from_row)?;
        Ok(rows.filter_map(|r| r.ok()).collect())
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
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO chats (id, kind, title, ttl, sender_key, sender_key_epoch, created_at_ms)
             VALUES (?1, 'group', ?2, 5, ?3, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET title=?2, sender_key=?3, sender_key_epoch=?4",
            params![chat_id, title, key.to_vec(), epoch as i64, now_ms()],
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
        let conn = self.conn.lock();
        conn.execute(
            "INSERT INTO chats (id, kind, title, ttl, sender_key, sender_key_epoch, creator_id, created_at_ms)
             VALUES (?1, 'group', ?2, 5, ?3, 1, ?4, ?5)
             ON CONFLICT(id) DO UPDATE SET
                title=?2,
                creator_id=COALESCE(chats.creator_id, excluded.creator_id)",
            params![group_id, name, group_key.to_vec(), creator_id, created_at],
        )?;
        Ok(())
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
        match row {
            Some((id, name, Some(key), created_at)) if key.len() == 32 => Ok(Some(GroupInfo {
                group_id: id,
                name,
                group_key: key,
                created_at,
            })),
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

    pub fn group_key(&self, chat_id: &str) -> Result<Option<([u8; 32], u64)>> {
        let conn = self.conn.lock();
        let row = conn
            .query_row(
                "SELECT sender_key, sender_key_epoch FROM chats WHERE id=?1 AND kind='group'",
                params![chat_id],
                |row| Ok((row.get::<_, Option<Vec<u8>>>(0)?, row.get::<_, i64>(1)?)),
            )
            .optional()?;
        match row {
            Some((Some(key), epoch)) => {
                let key: [u8; 32] = key
                    .try_into()
                    .map_err(|_| RelayError::storage("stored group key has wrong length"))?;
                Ok(Some((key, epoch as u64)))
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

    pub fn next_outbox(
        &self,
        now: i64,
        limit: u32,
        retry_after_ms: i64,
    ) -> Result<Vec<StoredPacket>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT packet_id,peer_id,bytes,kind,priority,message_id,attempts,created_at_ms
             FROM outbox
             WHERE last_sent_at_ms IS NULL OR last_sent_at_ms <= ?1
             ORDER BY priority ASC, created_at_ms ASC, packet_id ASC
             LIMIT ?2",
        )?;
        let cutoff = now.saturating_sub(retry_after_ms);
        let rows = stmt.query_map(params![cutoff, limit.clamp(1, 256)], |row| {
            Ok(StoredPacket {
                packet_id: blob_id(row.get::<_, Vec<u8>>(0)?)?,
                peer_id: row.get(1)?,
                bytes: row.get(2)?,
                kind: row.get(3)?,
                priority: row.get::<_, i32>(4)?.clamp(0, 255) as u8,
                message_id: row.get(5)?,
                attempts: row.get::<_, i64>(6)?.max(0) as u32,
                created_at_ms: row.get(7)?,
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
            "media_chunks",
            "media",
            "messages",
            "chat_members",
            "chats",
            "contacts",
            "outbox",
            "relay_pool",
            "seen_packets",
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
    Ok(Contact {
        id: row.get(0)?,
        nickname: row.get(1)?,
        user_id: row.get(2)?,
        ed25519_public_key: ed,
        x25519_public_key: x,
        direct_chat_id: row.get(5)?,
        verified: row.get::<_, i32>(6)? != 0,
        added_at_ms: row.get(7)?,
        last_seen_ms: row.get(8)?,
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
