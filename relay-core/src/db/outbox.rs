use rusqlite::{params, OptionalExtension};

use crate::error::Result;
use crate::models::{now_ms, DecodedWirePacket, MeshPacket};

use super::rows::blob_id;
use super::types::StoredPacket;
use super::Database;

impl Database {
    pub fn clear_noise_outbox(&self, peer_id: &str) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "DELETE FROM outbox WHERE peer_id=?1 AND kind='NOISE'",
            params![peer_id],
        )?;
        Ok(())
    }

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

    pub fn enqueue_packets_batch(
        &self,
        batch: &[([u8; 16], String, Vec<u8>, &'static str, u8, String)],
    ) -> Result<()> {
        if batch.is_empty() {
            return Ok(());
        }
        let now = now_ms();
        let conn = self.conn.lock();
        let tx = conn.unchecked_transaction()?;
        {
            let mut stmt = tx.prepare_cached(
                "INSERT OR IGNORE INTO outbox
                    (packet_id,peer_id,bytes,kind,priority,message_id,attempts,last_sent_at_ms,created_at_ms)
                 VALUES (?1,?2,?3,?4,?5,?6,0,NULL,?7)",
            )?;
            for (packet_id, peer_id, bytes, kind, priority, message_id) in batch {
                stmt.execute(params![
                    packet_id.as_slice(),
                    peer_id,
                    bytes,
                    kind,
                    *priority as i32,
                    message_id,
                    now
                ])?;
            }
        }
        tx.commit()?;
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

    pub fn outbox_packet_ids_for_message(&self, message_id: &str) -> Result<Vec<[u8; 16]>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare("SELECT packet_id FROM outbox WHERE message_id=?1")?;
        let rows = stmt.query_map(params![message_id], |row| {
            blob_id(row.get::<_, Vec<u8>>(0)?)
        })?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }

    pub fn record_revoked_packet(
        &self,
        packet_id: &[u8; 16],
        author_ed25519: &[u8; 32],
        now: i64,
    ) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "INSERT OR IGNORE INTO revoked_packets (packet_id, author_ed25519, revoked_at_ms)
             VALUES (?1, ?2, ?3)",
            params![packet_id.to_vec(), author_ed25519.to_vec(), now],
        )?;
        Ok(())
    }

    pub fn is_packet_revoked(
        &self,
        packet_id: &[u8; 16],
        author_ed25519: &[u8; 32],
    ) -> Result<bool> {
        let conn = self.conn.lock();
        let found: Option<i32> = conn
            .query_row(
                "SELECT 1 FROM revoked_packets WHERE packet_id=?1 AND author_ed25519=?2",
                params![packet_id.to_vec(), author_ed25519.to_vec()],
                |row| row.get(0),
            )
            .optional()?;
        Ok(found.is_some())
    }

    /// Remove an undelivered packet from `relay_pool` if its outer signed sender key
    /// matches `author_ed25519`. Prevents unauthorized nodes from purging someone
    /// else's transit packets.
    pub fn purge_relay_packet_if_author(
        &self,
        packet_id: &[u8; 16],
        author_ed25519: &[u8; 32],
    ) -> Result<bool> {
        let conn = self.conn.lock();
        let stored: Option<Vec<u8>> = conn
            .query_row(
                "SELECT bytes FROM relay_pool WHERE packet_id=?1",
                params![packet_id.to_vec()],
                |row| row.get(0),
            )
            .optional()?;
        let Some(raw) = stored else {
            return Ok(false);
        };
        let authorized = match MeshPacket::decode_wire(&raw) {
            Ok(DecodedWirePacket::Current(pkt)) => pkt.header.sender_ed25519 == *author_ed25519,
            Ok(DecodedWirePacket::FutureTransit(f)) => f.sender_ed25519 == *author_ed25519,
            Err(_) => true,
        };
        if !authorized {
            return Ok(false);
        }
        let changed = conn.execute(
            "DELETE FROM relay_pool WHERE packet_id=?1",
            params![packet_id.to_vec()],
        )?;
        Ok(changed > 0)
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
}
