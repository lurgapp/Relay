use rusqlite::{params, Connection, OptionalExtension};

use crate::error::{RelayError, Result};
use crate::models::{now_ms, ChatKind, ChatSummary, MemberDescriptor, MessageKind};

use super::rows::{parse_chat_kind, parse_message_kind};
use super::Database;

impl Database {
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

    pub fn chat_members(&self, chat_id: &str) -> Result<Vec<MemberDescriptor>> {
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
            Ok(MemberDescriptor {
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
                    c.creator_id,
                    c.auto_delete_sec,
                    c.capabilities,
                    COALESCE((SELECT ct.capabilities FROM contacts ct WHERE ct.direct_chat_id=c.id LIMIT 1), 0)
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
            let auto_delete_sec: Option<u32> = row.get::<_, Option<i64>>(10)?.and_then(|v| {
                if v > 0 {
                    Some(v.min(u32::MAX as i64) as u32)
                } else {
                    None
                }
            });
            let chat_caps = row.get::<_, i64>(11)?.max(0) as u32;
            let contact_caps = row.get::<_, i64>(12)?.max(0) as u32;
            let parsed_kind = parse_chat_kind(&kind);
            let capabilities = match parsed_kind {
                ChatKind::Direct => contact_caps,
                ChatKind::Group => chat_caps,
                ChatKind::Broadcast => 0,
            };
            let can_delete = match parsed_kind {
                ChatKind::Direct => true,
                ChatKind::Group => {
                    !my_user_id.is_empty() && creator_id.as_deref() == Some(my_user_id)
                }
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
                auto_delete_sec,
                capabilities,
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

    pub fn chat_capabilities(&self, chat_id: &str) -> Result<u32> {
        let conn = self.conn.lock();
        let row: Option<(String, i64, i64)> = conn
            .query_row(
                "SELECT c.kind, c.capabilities,
                        COALESCE((SELECT ct.capabilities FROM contacts ct WHERE ct.direct_chat_id=c.id LIMIT 1), 0)
                 FROM chats c WHERE c.id=?1",
                params![chat_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        match row {
            Some((kind, chat_caps, contact_caps)) => match parse_chat_kind(&kind) {
                ChatKind::Direct => Ok(contact_caps.max(0) as u32),
                ChatKind::Group => Ok(chat_caps.max(0) as u32),
                ChatKind::Broadcast => Ok(0),
            },
            None => Err(RelayError::UnknownChat {
                chat_id: chat_id.to_string(),
            }),
        }
    }

    pub fn mark_chat_read(&self, chat_id: &str) -> Result<()> {
        let conn = self.conn.lock();
        conn.execute("UPDATE chats SET unread=0 WHERE id=?1", params![chat_id])?;
        Ok(())
    }

    pub fn chat_auto_delete(&self, chat_id: &str) -> Result<Option<u32>> {
        let conn = self.conn.lock();
        let val: Option<Option<i64>> = conn
            .query_row(
                "SELECT auto_delete_sec FROM chats WHERE id=?1",
                params![chat_id],
                |row| row.get(0),
            )
            .optional()?;
        Ok(val.flatten().and_then(|v| {
            if v > 0 {
                Some(v.min(u32::MAX as i64) as u32)
            } else {
                None
            }
        }))
    }

    pub fn set_chat_auto_delete(&self, chat_id: &str, seconds: Option<u32>) -> Result<()> {
        let normalized = seconds.filter(|&s| s > 0).map(|s| s as i64);
        let conn = self.conn.lock();
        let changed = conn.execute(
            "UPDATE chats SET auto_delete_sec=?2 WHERE id=?1",
            params![chat_id, normalized],
        )?;
        if changed == 0 {
            return Err(RelayError::UnknownChat {
                chat_id: chat_id.to_string(),
            });
        }
        Ok(())
    }

    pub(super) fn refresh_chat_preview_tx(
        tx: &rusqlite::Transaction<'_>,
        chat_id: &str,
    ) -> Result<()> {
        let latest: Option<(String, String, i64)> = tx
            .query_row(
                "SELECT kind, text, timestamp_ms FROM messages
                 WHERE chat_id=?1
                 ORDER BY rowid DESC LIMIT 1",
                params![chat_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        match latest {
            Some((kind_str, text, ts)) => {
                let preview = if text.is_empty() {
                    match parse_message_kind(&kind_str) {
                        MessageKind::Image => "Фото".to_string(),
                        MessageKind::Voice => "Голосовое сообщение".to_string(),
                        MessageKind::File => "Файл".to_string(),
                        MessageKind::Broadcast => "Эфир".to_string(),
                        _ => String::new(),
                    }
                } else {
                    text
                };
                let preview: String = preview.chars().take(120).collect();
                tx.execute(
                    "UPDATE chats SET last_message_at_ms=?2, last_message_preview=?3 WHERE id=?1",
                    params![chat_id, ts, preview],
                )?;
            }
            None => {
                tx.execute(
                    "UPDATE chats SET last_message_at_ms=0, last_message_preview='' WHERE id=?1",
                    params![chat_id],
                )?;
            }
        }
        Ok(())
    }

    pub(super) fn bump_chat(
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
}
