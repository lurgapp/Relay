use rusqlite::{params, OptionalExtension};

use crate::error::Result;
use crate::models::{now_ms, BROADCAST_CHAT_ID};

use super::Database;

impl Database {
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
            "DELETE FROM revoked_packets WHERE revoked_at_ms < ?1",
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
            "revoked_packets",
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
