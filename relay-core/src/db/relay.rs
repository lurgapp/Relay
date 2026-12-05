use rusqlite::{params, OptionalExtension};

use crate::error::Result;
use crate::models::{now_ms, PeerReputationInfo};

use super::rows::blob_id;
use super::types::{RelayPacketMeta, StoredRelayPacket, RELAY_POOL_PER_ENTITY_PERCENT};
use super::Database;

impl Database {
    pub fn store_relay_packet(&self, meta: RelayPacketMeta<'_>) -> Result<bool> {
        let incoming_len = meta.bytes.len() as u64;
        let per_entity_quota = meta
            .quota_bytes
            .saturating_mul(RELAY_POOL_PER_ENTITY_PERCENT)
            / 100;
        if incoming_len > meta.quota_bytes || incoming_len > per_entity_quota {
            return Ok(false);
        }
        let conn = self.conn.lock();
        let already: bool = conn
            .query_row(
                "SELECT 1 FROM relay_pool WHERE packet_id=?1",
                params![meta.packet_id.as_slice()],
                |_| Ok(true),
            )
            .optional()?
            .unwrap_or(false);
        if already {
            return Ok(false);
        }
        let now = now_ms();
        let tx = conn.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM relay_pool WHERE expires_at_ms <= ?1",
            params![now],
        )?;

        let sender_bytes: u64 = tx.query_row(
            "SELECT COALESCE(SUM(LENGTH(bytes)),0) FROM relay_pool WHERE sender_key=?1",
            params![meta.sender_ed25519.as_slice()],
            |row| row.get::<_, i64>(0),
        )? as u64;
        if sender_bytes + incoming_len > per_entity_quota {
            return Ok(false);
        }

        let tag_bytes: u64 = tx.query_row(
            "SELECT COALESCE(SUM(LENGTH(bytes)),0) FROM relay_pool WHERE routing_tag=?1",
            params![meta.routing_tag.as_slice()],
            |row| row.get::<_, i64>(0),
        )? as u64;
        if tag_bytes + incoming_len > per_entity_quota {
            return Ok(false);
        }

        let trusted_contact: bool = tx
            .query_row(
                "SELECT 1 FROM contacts WHERE ed_public=?1 AND verified=1 AND revoked=0 LIMIT 1",
                params![meta.sender_ed25519.as_slice()],
                |_| Ok(true),
            )
            .optional()?
            .unwrap_or(false);
        let group_id = hex::encode(meta.routing_tag);
        let trusted_group: bool = meta.kind == "GROUP_MESSAGE"
            && tx
                .query_row(
                    "SELECT 1 FROM chats WHERE id=?1 AND kind='group' LIMIT 1",
                    params![group_id],
                    |_| Ok(true),
                )
                .optional()?
                .unwrap_or(false);
        let is_trusted: i32 = if trusted_contact || trusted_group {
            1
        } else {
            0
        };

        let incoming_score: f64 = tx
            .query_row(
                "SELECT score FROM peer_reputation WHERE peer_id=?1",
                params![meta.link_peer_id],
                |r| r.get(0),
            )
            .optional()?
            .unwrap_or(0.6);

        let mut total: u64 = tx.query_row(
            "SELECT COALESCE(SUM(LENGTH(bytes)),0) FROM relay_pool",
            [],
            |row| row.get::<_, i64>(0),
        )? as u64;
        while total + incoming_len > meta.quota_bytes {
            let candidate: Option<(Vec<u8>, u32, f64)> = tx
                .query_row(
                    "SELECT r.packet_id, r.pow_bits, COALESCE(p.score, 0.6)
                     FROM relay_pool r
                     LEFT JOIN peer_reputation p ON p.peer_id = r.link_peer_id
                     WHERE r.is_trusted = 0
                     ORDER BY r.pow_bits ASC, COALESCE(p.score, 0.6) ASC, r.stored_at_ms ASC
                     LIMIT 1",
                    [],
                    |row| {
                        Ok((
                            row.get(0)?,
                            row.get::<_, i64>(1)?.max(0) as u32,
                            row.get(2)?,
                        ))
                    },
                )
                .optional()?;
            match candidate {
                Some((id, cand_pow, cand_score)) => {
                    if is_trusted == 0
                        && (cand_pow > meta.pow_bits
                            || (cand_pow == meta.pow_bits && cand_score > incoming_score))
                    {
                        return Ok(false);
                    }
                    tx.execute("DELETE FROM relay_pool WHERE packet_id=?1", params![id])?;
                    // Recompute from the database rather than trusting an
                    // arithmetic estimate after deletes.
                    total = tx.query_row(
                        "SELECT COALESCE(SUM(LENGTH(bytes)),0) FROM relay_pool",
                        [],
                        |row| row.get::<_, i64>(0),
                    )? as u64;
                }
                None => return Ok(false),
            }
        }
        tx.execute(
            "INSERT OR IGNORE INTO relay_pool
                (packet_id,bytes,kind,ttl,sender_key,routing_tag,pow_bits,link_peer_id,is_trusted,stored_at_ms,last_sent_at_ms,expires_at_ms)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,NULL,?11)",
            params![
                meta.packet_id.as_slice(),
                meta.bytes,
                meta.kind,
                meta.ttl as i32,
                meta.sender_ed25519.as_slice(),
                meta.routing_tag.as_slice(),
                meta.pow_bits as i64,
                meta.link_peer_id,
                is_trusted,
                now,
                meta.expires_at_ms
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
            "SELECT packet_id,bytes,kind,ttl,stored_at_ms FROM relay_pool
             WHERE last_sent_at_ms IS NULL OR last_sent_at_ms <= ?1
             ORDER BY stored_at_ms ASC LIMIT ?2",
        )?;
        let cutoff = now.saturating_sub(45_000);
        let rows = stmt.query_map(params![cutoff, limit.clamp(1, 128)], |row| {
            Ok(StoredRelayPacket {
                packet_id: blob_id(row.get::<_, Vec<u8>>(0)?)?,
                bytes: row.get(1)?,
                kind: row.get(2)?,
                ttl: row.get::<_, i64>(3)?.clamp(0, 255) as u8,
                stored_at_ms: row.get(4)?,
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
}
