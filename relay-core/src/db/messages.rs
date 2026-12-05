use rusqlite::{params, OptionalExtension};

use crate::error::Result;
use crate::models::{Message, MessageKind, MessageStatus};

use super::rows::{message_from_joined_row, message_kind_str, message_status_str};
use super::Database;

impl Database {
    pub fn arm_messages_self_destruct(
        &self,
        chat_id: &str,
        message_ids: &[String],
        now: i64,
        outgoing_filter: Option<bool>,
    ) -> Result<Vec<Message>> {
        if message_ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut armed_ids = Vec::new();
        {
            let conn = self.conn.lock();
            for msg_id in message_ids {
                let changed = match outgoing_filter {
                    Some(is_out) => conn.execute(
                        "UPDATE messages
                         SET delete_at_ms = ?3 + (ttl_after_read_sec * 1000)
                         WHERE id=?1 AND chat_id=?2
                           AND is_outgoing=?4
                           AND ttl_after_read_sec IS NOT NULL AND ttl_after_read_sec > 0
                           AND delete_at_ms IS NULL",
                        params![msg_id, chat_id, now, is_out as i32],
                    )?,
                    None => conn.execute(
                        "UPDATE messages
                         SET delete_at_ms = ?3 + (ttl_after_read_sec * 1000)
                         WHERE id=?1 AND chat_id=?2
                           AND ttl_after_read_sec IS NOT NULL AND ttl_after_read_sec > 0
                           AND delete_at_ms IS NULL",
                        params![msg_id, chat_id, now],
                    )?,
                };
                if changed > 0 {
                    armed_ids.push(msg_id.clone());
                }
            }
        }
        let mut out = Vec::with_capacity(armed_ids.len());
        for id in armed_ids {
            if let Some(m) = self.get_message(&id)? {
                out.push(m);
            }
        }
        Ok(out)
    }

    pub fn delete_expired_messages(&self, now: i64) -> Result<(Vec<String>, Vec<String>)> {
        let conn = self.conn.lock();
        let mut expired: Vec<(String, String, Option<String>)> = Vec::new();
        {
            let mut stmt = conn.prepare(
                "SELECT id, chat_id, media_id FROM messages
                 WHERE delete_at_ms IS NOT NULL AND delete_at_ms <= ?1",
            )?;
            let rows = stmt.query_map(params![now], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, Option<String>>(2)?,
                ))
            })?;
            for item in rows.filter_map(|r| r.ok()) {
                expired.push(item);
            }
        }
        if expired.is_empty() {
            return Ok((Vec::new(), Vec::new()));
        }

        let mut deleted_ids = Vec::with_capacity(expired.len());
        let mut media_paths = Vec::new();
        let mut touched_chats = std::collections::HashSet::new();

        let tx = conn.unchecked_transaction()?;
        for (msg_id, chat_id, media_id) in expired {
            if let Some(mid) = &media_id {
                if let Some(path) = tx
                    .query_row(
                        "SELECT file_path FROM media WHERE id=?1 AND file_path IS NOT NULL",
                        params![mid],
                        |row| row.get::<_, String>(0),
                    )
                    .optional()?
                {
                    media_paths.push(path);
                }
                tx.execute("DELETE FROM media_chunks WHERE media_id=?1", params![mid])?;
                tx.execute("DELETE FROM media WHERE id=?1", params![mid])?;
            }
            tx.execute("DELETE FROM outbox WHERE message_id=?1", params![&msg_id])?;
            let removed = tx.execute("DELETE FROM messages WHERE id=?1", params![&msg_id])?;
            if removed > 0 {
                deleted_ids.push(msg_id);
                touched_chats.insert(chat_id);
            }
        }
        for chat_id in touched_chats {
            Self::refresh_chat_preview_tx(&tx, &chat_id)?;
        }
        tx.commit()?;
        Ok((deleted_ids, media_paths))
    }

    pub fn delete_message_local(&self, message_id: &str) -> Result<Option<(String, Vec<String>)>> {
        let conn = self.conn.lock();
        let row: Option<(String, Option<String>)> = conn
            .query_row(
                "SELECT chat_id, media_id FROM messages WHERE id=?1",
                params![message_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let Some((chat_id, media_id)) = row else {
            return Ok(None);
        };
        let mut media_paths = Vec::new();
        let tx = conn.unchecked_transaction()?;
        if let Some(mid) = &media_id {
            if let Some(path) = tx
                .query_row(
                    "SELECT file_path FROM media WHERE id=?1 AND file_path IS NOT NULL",
                    params![mid],
                    |row| row.get::<_, String>(0),
                )
                .optional()?
            {
                media_paths.push(path);
            }
            tx.execute("DELETE FROM media_chunks WHERE media_id=?1", params![mid])?;
            tx.execute("DELETE FROM media WHERE id=?1", params![mid])?;
        }
        tx.execute(
            "DELETE FROM outbox WHERE message_id=?1",
            params![message_id],
        )?;
        tx.execute("DELETE FROM messages WHERE id=?1", params![message_id])?;
        Self::refresh_chat_preview_tx(&tx, &chat_id)?;
        tx.commit()?;
        Ok(Some((chat_id, media_paths)))
    }

    pub fn insert_message(&self, message: &Message, media_id: Option<&str>) -> Result<bool> {
        let conn = self.conn.lock();
        let changed = conn.execute(
            "INSERT OR IGNORE INTO messages
                (id,chat_id,sender_id,sender_name,kind,text,reply_to,status,is_outgoing,
                 timestamp_ms,delivered_at_ms,packet_id,media_id,ttl_after_read_sec,delete_at_ms)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)",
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
                message.ttl_after_read_sec.map(|v| v as i64),
                message.delete_at_ms,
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

    pub fn set_message_packet_id(&self, message_id: &str, packet_id: &str) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute(
            "UPDATE messages SET packet_id=?2 WHERE id=?1",
            params![message_id, packet_id],
        )?;
        Ok(())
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
                    md.received_chunks,md.complete,md.sha256_hex,
                    m.ttl_after_read_sec,m.delete_at_ms
             FROM messages m LEFT JOIN media md ON md.id=m.media_id
             WHERE m.id=?1",
        )?;
        let message = stmt
            .query_row(params![message_id], message_from_joined_row)
            .optional()?;
        Ok(message)
    }

    pub fn get_message_by_packet_id(&self, packet_id_hex: &str) -> Result<Option<Message>> {
        let conn = self.conn.lock();
        let mut stmt = conn.prepare(
            "SELECT m.id,m.chat_id,m.sender_id,m.sender_name,m.kind,m.text,m.reply_to,m.status,
                    m.is_outgoing,m.timestamp_ms,m.delivered_at_ms,m.packet_id,
                    md.id,md.media_type,md.mime_type,md.file_name,md.file_path,md.size_bytes,
                    md.duration_ms,md.width,md.height,md.chunk_size,md.total_chunks,
                    md.received_chunks,md.complete,md.sha256_hex,
                    m.ttl_after_read_sec,m.delete_at_ms
             FROM messages m LEFT JOIN media md ON md.id=m.media_id
             WHERE m.packet_id=?1",
        )?;
        let message = stmt
            .query_row(params![packet_id_hex], message_from_joined_row)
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
                    md.received_chunks,md.complete,md.sha256_hex,
                    m.ttl_after_read_sec,m.delete_at_ms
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
                    md.received_chunks,md.complete,md.sha256_hex,
                    m.ttl_after_read_sec,m.delete_at_ms
             FROM messages m LEFT JOIN media md ON md.id=m.media_id
             ORDER BY m.timestamp_ms DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit.clamp(1, 500)], message_from_joined_row)?;
        Ok(rows.filter_map(|r| r.ok()).collect())
    }
}
