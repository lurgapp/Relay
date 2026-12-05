use rusqlite::params;

use crate::backup::{
    BackupChat, BackupContact, BackupIdentity, BackupMedia, BackupMessage, BackupPayload,
    BackupSenderChain, BackupSkippedKey, BACKUP_FORMAT_VERSION,
};
use crate::error::{RelayError, Result};
use crate::identity::Identity;
use crate::models::now_ms;

use super::rows::{parse_chat_kind, parse_media_type, parse_message_kind, parse_message_status};
use super::Database;

impl Database {
    pub fn export_backup_payload(
        &self,
        identity: &Identity,
        include_history: bool,
    ) -> Result<BackupPayload> {
        let ed_sec = identity.secret_ed25519()?;
        let x_sec = identity.secret_x25519()?;
        let rev_sec = identity.secret_revocation()?;
        let rev_pub = if identity.revocation_public() != [0u8; 32] {
            Some(identity.revocation_public())
        } else {
            None
        };
        let rotation_certs = self.list_rotation_certs()?;
        let backup_identity = BackupIdentity {
            nickname: identity.nickname.clone(),
            created_at_ms: identity.created_at_ms,
            rotation_seq: identity.rotation_seq,
            ed25519_secret: *ed_sec,
            x25519_secret: *x_sec,
            ed25519_public: identity.ed25519_public(),
            x25519_public: identity.x25519_public(),
            revocation_public: rev_pub,
            revocation_secret: rev_sec.map(|s| *s),
            rotation_certs,
        };

        let contacts: Vec<BackupContact> = self
            .list_contacts()?
            .into_iter()
            .map(|c| BackupContact {
                id: c.id,
                nickname: c.nickname,
                user_id: c.user_id,
                ed25519_public_key: c.ed25519_public_key,
                x25519_public_key: c.x25519_public_key,
                revocation_public_key: c.revocation_public_key,
                direct_chat_id: c.direct_chat_id,
                verified: c.verified,
                key_changed_warning: c.key_changed_warning,
                revoked: c.revoked,
                rotation_seq: c.rotation_seq,
                added_at_ms: c.added_at_ms,
                last_seen_ms: c.last_seen_ms,
                capabilities: c.capabilities,
            })
            .collect();

        let chats = self.load_chats_for_backup(include_history)?;
        let sender_chains = self.load_sender_chains_for_backup()?;
        let skipped_keys = self.load_skipped_keys_for_backup()?;
        let (messages, media) = if include_history {
            self.load_history_for_backup(now_ms())?
        } else {
            (Vec::new(), Vec::new())
        };

        Ok(BackupPayload {
            version: BACKUP_FORMAT_VERSION,
            created_at_ms: now_ms(),
            include_history,
            identity: backup_identity,
            contacts,
            chats,
            sender_chains,
            skipped_keys,
            messages,
            media,
        })
    }

    fn load_chats_for_backup(&self, include_history: bool) -> Result<Vec<BackupChat>> {
        let raw_chats: Vec<(
            String,
            String,
            String,
            i64,
            Option<Vec<u8>>,
            i64,
            Option<String>,
            i64,
            i64,
            String,
            i64,
            Option<i64>,
            i64,
        )> = {
            let conn = self.conn.lock();
            let mut stmt = conn.prepare(
                "SELECT id,kind,title,ttl,sender_key,sender_key_epoch,creator_id,created_at_ms,
                        last_message_at_ms,last_message_preview,unread,auto_delete_sec,capabilities
                 FROM chats",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get(0)?,
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                    r.get(9)?,
                    r.get(10)?,
                    r.get(11)?,
                    r.get(12)?,
                ))
            })?;
            rows.filter_map(|r| r.ok()).collect()
        };

        let mut chats = Vec::with_capacity(raw_chats.len());
        for (
            id,
            kind_str,
            title,
            ttl,
            sender_key_blob,
            epoch,
            creator_id,
            created_at_ms,
            last_message_at_ms,
            last_message_preview,
            unread,
            auto_delete_sec,
            capabilities,
        ) in raw_chats
        {
            let sender_key = match sender_key_blob {
                Some(blob) => {
                    let raw = self.open_secret(format!("group:{id}").as_bytes(), &blob)?;
                    if raw.len() != 32 {
                        return Err(RelayError::storage("stored group key has wrong length"));
                    }
                    let mut arr = [0u8; 32];
                    arr.copy_from_slice(&raw);
                    Some(arr)
                }
                None => None,
            };
            let members = self.chat_members(&id)?;
            chats.push(BackupChat {
                id,
                kind: parse_chat_kind(&kind_str),
                title,
                ttl: ttl.clamp(0, 255) as u8,
                sender_key,
                sender_key_epoch: epoch.max(0) as u64,
                creator_id,
                created_at_ms,
                last_message_at_ms: if include_history {
                    last_message_at_ms
                } else {
                    0
                },
                last_message_preview: if include_history {
                    last_message_preview
                } else {
                    String::new()
                },
                unread: if include_history {
                    unread.max(0) as u32
                } else {
                    0
                },
                auto_delete_sec: auto_delete_sec.and_then(|v| {
                    if v > 0 {
                        Some(v.min(u32::MAX as i64) as u32)
                    } else {
                        None
                    }
                }),
                capabilities: capabilities.max(0) as u32,
                members,
            });
        }
        Ok(chats)
    }

    fn load_sender_chains_for_backup(&self) -> Result<Vec<BackupSenderChain>> {
        let raw_rows: Vec<(String, String, i64, i64, Vec<u8>)> = {
            let conn = self.conn.lock();
            let mut stmt = conn.prepare(
                "SELECT chat_id, sender_id, epoch, chain_index, chain_key FROM group_sender_chains",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?;
            rows.filter_map(|r| r.ok()).collect()
        };
        let mut out = Vec::with_capacity(raw_rows.len());
        for (chat_id, sender_id, epoch, chain_index, blob) in raw_rows {
            let epoch_u = epoch.max(0) as u64;
            let aad = format!("chain:{chat_id}:{sender_id}:{epoch_u}");
            let raw = self.open_secret(aad.as_bytes(), &blob)?;
            if raw.len() != 32 {
                return Err(RelayError::storage("stored chain key has wrong length"));
            }
            let mut chain_key = [0u8; 32];
            chain_key.copy_from_slice(&raw);
            out.push(BackupSenderChain {
                chat_id,
                sender_id,
                epoch: epoch_u,
                chain_index: chain_index.max(0) as u32,
                chain_key,
            });
        }
        Ok(out)
    }

    fn load_skipped_keys_for_backup(&self) -> Result<Vec<BackupSkippedKey>> {
        let raw_rows: Vec<(String, String, i64, i64, Vec<u8>)> = {
            let conn = self.conn.lock();
            let mut stmt = conn.prepare(
                "SELECT chat_id, sender_id, epoch, msg_index, message_key FROM group_skipped_keys",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))
            })?;
            rows.filter_map(|r| r.ok()).collect()
        };
        let mut out = Vec::with_capacity(raw_rows.len());
        for (chat_id, sender_id, epoch, msg_index, blob) in raw_rows {
            let epoch_u = epoch.max(0) as u64;
            let idx_u = msg_index.max(0) as u32;
            let aad = format!("skip:{chat_id}:{sender_id}:{epoch_u}:{idx_u}");
            let raw = self.open_secret(aad.as_bytes(), &blob)?;
            if raw.len() != 32 {
                return Err(RelayError::storage("skipped key has wrong length"));
            }
            let mut message_key = [0u8; 32];
            message_key.copy_from_slice(&raw);
            out.push(BackupSkippedKey {
                chat_id,
                sender_id,
                epoch: epoch_u,
                msg_index: idx_u,
                message_key,
            });
        }
        Ok(out)
    }

    fn load_history_for_backup(&self, now: i64) -> Result<(Vec<BackupMessage>, Vec<BackupMedia>)> {
        let conn = self.conn.lock();
        let mut msg_stmt = conn.prepare(
            "SELECT id,chat_id,sender_id,sender_name,kind,text,reply_to,status,is_outgoing,
                    timestamp_ms,delivered_at_ms,packet_id,media_id,ttl_after_read_sec,delete_at_ms
             FROM messages
             WHERE delete_at_ms IS NULL OR delete_at_ms > ?1
             ORDER BY rowid ASC",
        )?;
        let messages: Vec<BackupMessage> = msg_stmt
            .query_map(params![now], |r| {
                Ok(BackupMessage {
                    id: r.get(0)?,
                    chat_id: r.get(1)?,
                    sender_id: r.get(2)?,
                    sender_name: r.get(3)?,
                    kind: parse_message_kind(&r.get::<_, String>(4)?),
                    text: r.get(5)?,
                    reply_to_id: r.get(6)?,
                    status: parse_message_status(&r.get::<_, String>(7)?),
                    is_outgoing: r.get::<_, i32>(8)? != 0,
                    timestamp_ms: r.get(9)?,
                    delivered_at_ms: r.get(10)?,
                    packet_id: r.get(11)?,
                    media_id: r.get(12)?,
                    ttl_after_read_sec: r.get::<_, Option<i64>>(13)?.and_then(|v| {
                        if v > 0 {
                            Some(v.min(u32::MAX as i64) as u32)
                        } else {
                            None
                        }
                    }),
                    delete_at_ms: r.get(14)?,
                })
            })?
            .filter_map(|r| r.ok())
            .collect();

        let mut media_stmt = conn.prepare(
            "SELECT id,message_id,chat_id,media_type,mime_type,file_name,size_bytes,
                    duration_ms,width,height,chunk_size,total_chunks,sha256_hex
             FROM media",
        )?;
        let media: Vec<BackupMedia> = media_stmt
            .query_map([], |r| {
                Ok(BackupMedia {
                    id: r.get(0)?,
                    message_id: r.get(1)?,
                    chat_id: r.get(2)?,
                    media_type: parse_media_type(&r.get::<_, String>(3)?),
                    mime_type: r.get(4)?,
                    file_name: r.get(5)?,
                    size_bytes: r.get::<_, i64>(6)?.max(0) as u64,
                    duration_ms: r.get::<_, Option<i64>>(7)?.map(|v| v.max(0) as u32),
                    width: r.get::<_, Option<i64>>(8)?.map(|v| v.max(0) as u32),
                    height: r.get::<_, Option<i64>>(9)?.map(|v| v.max(0) as u32),
                    chunk_size: r.get::<_, i64>(10)?.max(0) as u32,
                    total_chunks: r.get::<_, i64>(11)?.max(0) as u32,
                    sha256_hex: r.get(12)?,
                })
            })?
            .filter_map(|r| r.ok())
            .collect();
        Ok((messages, media))
    }
}
