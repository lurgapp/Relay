use rusqlite::params;
use zeroize::Zeroizing;

use crate::backup::BackupPayload;
use crate::error::Result;
use crate::identity::Identity;
use crate::models::{now_ms, ChatKind, BROADCAST_CHAT_ID};

use super::rows::{media_type_str, message_kind_str, message_status_str};
use super::Database;

fn chat_kind_str(kind: ChatKind) -> &'static str {
    match kind {
        ChatKind::Direct => "direct",
        ChatKind::Group => "group",
        ChatKind::Broadcast => "broadcast",
    }
}

impl Database {
    pub fn restore_backup_payload(&self, payload: &BackupPayload) -> Result<Identity> {
        let id = &payload.identity;
        let restored = Identity::from_all_secret_parts(
            id.nickname.clone(),
            id.created_at_ms,
            id.rotation_seq,
            &id.ed25519_secret,
            &id.x25519_secret,
            id.revocation_public,
            id.revocation_secret.as_ref(),
        )?;

        let ed_sealed = self.seal_secret(b"identity:ed", &id.ed25519_secret)?;
        let x_sealed = self.seal_secret(b"identity:x", &id.x25519_secret)?;
        let rev_sealed = match id.revocation_secret {
            Some(ref sec) => Some(self.seal_secret(b"identity:rev", sec)?),
            None => None,
        };
        let rev_pub = id.revocation_public.map(|k| k.to_vec());

        let mut sealed_chats = Vec::with_capacity(payload.chats.len());
        for chat in &payload.chats {
            let sealed_key = match chat.sender_key {
                Some(ref key) => {
                    Some(self.seal_secret(format!("group:{}", chat.id).as_bytes(), key)?)
                }
                None => None,
            };
            sealed_chats.push((chat, sealed_key));
        }

        let mut sealed_chains = Vec::with_capacity(payload.sender_chains.len());
        for sc in &payload.sender_chains {
            let aad = format!("chain:{}:{}:{}", sc.chat_id, sc.sender_id, sc.epoch);
            let sealed = self.seal_secret(aad.as_bytes(), &sc.chain_key)?;
            sealed_chains.push((sc, sealed));
        }

        let mut sealed_skipped = Vec::with_capacity(payload.skipped_keys.len());
        for sk in &payload.skipped_keys {
            let aad = format!(
                "skip:{}:{}:{}:{}",
                sk.chat_id, sk.sender_id, sk.epoch, sk.msg_index
            );
            let sealed = self.seal_secret(aad.as_bytes(), &sk.message_key)?;
            sealed_skipped.push((sk, sealed));
        }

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
            "INSERT INTO identity (id, nickname, created_at_ms, ed_secret, x_secret, ed_public, x_public, revocation_secret, revocation_public, rotation_seq)
             VALUES (1, ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                restored.nickname,
                restored.created_at_ms,
                ed_sealed,
                x_sealed,
                restored.ed25519_public().to_vec(),
                restored.x25519_public().to_vec(),
                rev_sealed,
                rev_pub,
                restored.rotation_seq as i64,
            ],
        )?;

        for cert in &id.rotation_certs {
            let cert_bytes = Zeroizing::new(cert.encode()?);
            tx.execute(
                "INSERT OR REPLACE INTO key_rotation_history (seq, cert_bytes) VALUES (?1, ?2)",
                params![cert.seq as i64, cert_bytes.as_slice()],
            )?;
        }

        for c in &payload.contacts {
            tx.execute(
                "INSERT INTO contacts
                    (id, nickname, user_id, ed_public, x_public, revocation_public, direct_chat_id,
                     verified, key_changed_warning, revoked, rotation_seq, added_at_ms, last_seen_ms, capabilities)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14)",
                params![
                    c.id,
                    c.nickname,
                    c.user_id,
                    c.ed25519_public_key,
                    c.x25519_public_key,
                    c.revocation_public_key,
                    c.direct_chat_id,
                    c.verified as i32,
                    c.key_changed_warning as i32,
                    c.revoked as i32,
                    c.rotation_seq as i64,
                    c.added_at_ms,
                    c.last_seen_ms,
                    c.capabilities as i64,
                ],
            )?;
        }

        for (chat, sealed_key) in sealed_chats {
            tx.execute(
                "INSERT INTO chats
                    (id, kind, title, ttl, sender_key, sender_key_epoch, creator_id, created_at_ms,
                     last_message_at_ms, last_message_preview, unread, auto_delete_sec, capabilities)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13)",
                params![
                    chat.id,
                    chat_kind_str(chat.kind),
                    chat.title,
                    chat.ttl as i32,
                    sealed_key,
                    chat.sender_key_epoch as i64,
                    chat.creator_id,
                    chat.created_at_ms,
                    chat.last_message_at_ms,
                    chat.last_message_preview,
                    chat.unread as i64,
                    chat.auto_delete_sec.map(|v| v as i64),
                    chat.capabilities as i64,
                ],
            )?;
            for member in &chat.members {
                tx.execute(
                    "INSERT OR REPLACE INTO chat_members (chat_id, user_id, nickname, ed_public, x_public)
                     VALUES (?1,?2,?3,?4,?5)",
                    params![
                        chat.id,
                        member.user_id,
                        member.nickname,
                        member.ed25519_public_key.to_vec(),
                        member.x25519_public_key.to_vec(),
                    ],
                )?;
            }
        }

        tx.execute(
            "INSERT OR IGNORE INTO chats
                (id, kind, title, ttl, created_at_ms, last_message_at_ms, last_message_preview, unread)
             VALUES (?1, 'broadcast', 'Локальный эфир (Рядом)', 2, ?2, 0, '', 0)",
            params![BROADCAST_CHAT_ID, now_ms()],
        )?;

        let now = now_ms();
        for (sc, sealed) in sealed_chains {
            tx.execute(
                "INSERT OR REPLACE INTO group_sender_chains
                    (chat_id, sender_id, epoch, chain_index, chain_key, updated_at_ms)
                 VALUES (?1,?2,?3,?4,?5,?6)",
                params![
                    sc.chat_id,
                    sc.sender_id,
                    sc.epoch as i64,
                    sc.chain_index as i64,
                    sealed,
                    now,
                ],
            )?;
        }
        for (sk, sealed) in sealed_skipped {
            tx.execute(
                "INSERT OR REPLACE INTO group_skipped_keys
                    (chat_id, sender_id, epoch, msg_index, message_key, created_at_ms)
                 VALUES (?1,?2,?3,?4,?5,?6)",
                params![
                    sk.chat_id,
                    sk.sender_id,
                    sk.epoch as i64,
                    sk.msg_index as i64,
                    sealed,
                    now,
                ],
            )?;
        }

        if payload.include_history {
            for msg in &payload.messages {
                if msg.delete_at_ms.is_some_and(|d| d <= now) {
                    continue;
                }
                tx.execute(
                    "INSERT OR IGNORE INTO messages
                        (id,chat_id,sender_id,sender_name,kind,text,reply_to,status,is_outgoing,
                         timestamp_ms,delivered_at_ms,packet_id,media_id,ttl_after_read_sec,delete_at_ms)
                     VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15)",
                    params![
                        msg.id,
                        msg.chat_id,
                        msg.sender_id,
                        msg.sender_name,
                        message_kind_str(msg.kind),
                        msg.text,
                        msg.reply_to_id,
                        message_status_str(msg.status),
                        msg.is_outgoing as i32,
                        msg.timestamp_ms,
                        msg.delivered_at_ms,
                        msg.packet_id,
                        msg.media_id,
                        msg.ttl_after_read_sec.map(|v| v as i64),
                        msg.delete_at_ms,
                    ],
                )?;
            }
            for md in &payload.media {
                tx.execute(
                    "INSERT OR REPLACE INTO media
                        (id,message_id,chat_id,media_type,mime_type,file_name,file_path,size_bytes,
                         duration_ms,width,height,chunk_size,total_chunks,received_chunks,complete,sha256_hex)
                     VALUES (?1,?2,?3,?4,?5,?6,NULL,?7,?8,?9,?10,?11,?12,0,0,?13)",
                    params![
                        md.id,
                        md.message_id,
                        md.chat_id,
                        media_type_str(md.media_type),
                        md.mime_type,
                        md.file_name,
                        md.size_bytes as i64,
                        md.duration_ms,
                        md.width,
                        md.height,
                        md.chunk_size,
                        md.total_chunks,
                        md.sha256_hex,
                    ],
                )?;
            }
        }

        tx.commit()?;
        Ok(restored)
    }
}
