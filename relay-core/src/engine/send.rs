use crate::crypto;
use crate::error::{RelayError, Result};
use crate::group::decode_group_id_hex;
use crate::models::{
    new_message_id, now_ms, ChatKind, EnvelopeBody, GroupMessageContent, GroupPlaintext,
    MediaManifest, MediaType, Message, MessageKind, MessageStatus, WireKind, OUTBOX_PRIORITY_TEXT,
};

use super::{RelayEngine, MAX_CHUNK_COUNT, MAX_MEDIA_BYTES, MAX_TEXT_BYTES};

pub(super) fn validate_manifest(manifest: &MediaManifest) -> Result<()> {
    if manifest.media_id.is_empty() || manifest.media_id.len() > 80 {
        return Err(RelayError::protocol("media id is malformed"));
    }
    if manifest.file_name.is_empty() || manifest.file_name.len() > 200 {
        return Err(RelayError::protocol("media file name is malformed"));
    }
    if manifest.total_chunks == 0
        || manifest.total_chunks > MAX_CHUNK_COUNT
        || manifest.chunk_size < 1024
        || manifest.chunk_size > 65_536
        || manifest.size_bytes == 0
        || manifest.size_bytes > MAX_MEDIA_BYTES
    {
        return Err(RelayError::protocol("media manifest geometry is invalid"));
    }
    if manifest.sha256_hex.len() != 64 || hex::decode(&manifest.sha256_hex).is_err() {
        return Err(RelayError::protocol("media manifest hash is invalid"));
    }
    let expected_chunks = manifest.size_bytes.div_ceil(manifest.chunk_size as u64) as u32;
    if expected_chunks != manifest.total_chunks {
        return Err(RelayError::protocol(
            "media manifest chunk count is inconsistent",
        ));
    }
    Ok(())
}

pub(super) fn safe_file_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("media.bin");
    let cleaned: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let cleaned = cleaned.trim_matches(['.', ' ']).to_string();
    if cleaned.is_empty() {
        "media.bin".to_string()
    } else {
        cleaned.chars().take(96).collect()
    }
}

pub(super) fn mime_for(media_type: MediaType, file_name: &str) -> &'static str {
    let lower = file_name.to_ascii_lowercase();
    if lower.ends_with(".m4a") || lower.ends_with(".aac") {
        return "audio/mp4";
    }
    if lower.ends_with(".opus") || lower.ends_with(".ogg") {
        return "audio/ogg";
    }
    if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        return "image/jpeg";
    }
    if lower.ends_with(".png") {
        return "image/png";
    }
    if lower.ends_with(".webp") {
        return "image/webp";
    }
    media_type.mime_hint()
}

#[uniffi::export]
impl RelayEngine {
    pub fn send_text_message(
        &self,
        chat_id: String,
        text: String,
        reply_to_id: Option<String>,
    ) -> Result<Message> {
        let me = self.require_identity()?;
        if text.trim().is_empty() {
            return Err(RelayError::invalid("message text is empty"));
        }
        if text.len() > MAX_TEXT_BYTES {
            return Err(RelayError::invalid("message text exceeds 16 KiB"));
        }
        if let Some(reply) = &reply_to_id {
            if reply.len() > 80 {
                return Err(RelayError::invalid("reply id is malformed"));
            }
        }
        let kind = self.db.chat_kind(&chat_id)?;
        if kind == ChatKind::Broadcast && reply_to_id.is_some() {
            return Err(RelayError::invalid(
                "replies in the nearby broadcast room are not supported",
            ));
        }
        if kind == ChatKind::Direct {
            let contact =
                self.db
                    .contact_for_chat(&chat_id)?
                    .ok_or_else(|| RelayError::UnknownPeer {
                        peer_id: chat_id.clone(),
                    })?;
            if !self.has_noise_transport(&contact.user_id) {
                let _ = self.start_noise_session(&contact);
                return Err(RelayError::SessionMissing {
                    peer_id: contact.user_id,
                });
            }
        }
        let message_id = new_message_id();
        let timestamp = now_ms();
        let ttl_sec = if kind == ChatKind::Broadcast {
            None
        } else {
            self.db.chat_auto_delete(&chat_id)?
        };
        let outgoing = Message {
            id: message_id.clone(),
            chat_id: chat_id.clone(),
            sender_id: me.user_id(),
            sender_name: me.nickname.clone(),
            kind: if kind == ChatKind::Broadcast {
                MessageKind::Broadcast
            } else {
                MessageKind::Text
            },
            text: text.clone(),
            media: None,
            reply_to_id: reply_to_id.clone(),
            status: MessageStatus::Queued,
            is_outgoing: true,
            timestamp_ms: timestamp,
            delivered_at_ms: None,
            packet_id: None,
            ttl_after_read_sec: ttl_sec,
            delete_at_ms: None,
        };
        self.db.insert_message(&outgoing, None)?;

        let first_packet = match kind {
            ChatKind::Broadcast => {
                let body = EnvelopeBody::Broadcast {
                    text: text.clone(),
                    reply_to: None,
                };
                let packet = self.build_broadcast_packet(&chat_id, &message_id, body, 2)?;
                let packet_id = packet.header.packet_id;
                let bytes = packet.encode()?;
                self.db.enqueue_packet(
                    &packet_id,
                    "*",
                    &bytes,
                    WireKind::Broadcast.as_str(),
                    OUTBOX_PRIORITY_TEXT,
                    Some(&message_id),
                )?;
                packet_id
            }
            ChatKind::Direct => {
                let contact =
                    self.db
                        .contact_for_chat(&chat_id)?
                        .ok_or_else(|| RelayError::UnknownPeer {
                            peer_id: chat_id.clone(),
                        })?;
                let body = EnvelopeBody::Text {
                    text: text.clone(),
                    reply_to: reply_to_id.clone(),
                    ttl_after_read_sec: ttl_sec,
                };
                self.queue_direct_envelope(
                    &contact,
                    &chat_id,
                    &message_id,
                    timestamp,
                    WireKind::Text,
                    body,
                    7,
                    false,
                )?
            }
            ChatKind::Group => {
                if let Ok(group_id_bytes) = decode_group_id_hex(&chat_id) {
                    let (key, _) = self
                        .db
                        .group_key(&chat_id)?
                        .ok_or_else(|| RelayError::protocol("group key is unavailable"))?;
                    self.queue_group_message_content(
                        &chat_id,
                        group_id_bytes,
                        &key,
                        &message_id,
                        timestamp,
                        reply_to_id.clone(),
                        ttl_sec,
                        GroupMessageContent::Text { text: text.clone() },
                        OUTBOX_PRIORITY_TEXT,
                        Some(&message_id),
                    )?
                } else {
                    self.send_legacy_group_text(
                        &me,
                        &chat_id,
                        &message_id,
                        &text,
                        &reply_to_id,
                        timestamp,
                        ttl_sec,
                    )?
                }
            }
        };
        self.db
            .set_message_packet_id(&message_id, &hex::encode(first_packet))?;
        self.db
            .get_message(&message_id)?
            .ok_or_else(|| RelayError::storage("outgoing message disappeared"))
    }
}

impl RelayEngine {
    #[allow(clippy::too_many_arguments)]
    fn send_legacy_group_text(
        &self,
        me: &crate::identity::Identity,
        chat_id: &str,
        message_id: &str,
        text: &str,
        reply_to_id: &Option<String>,
        timestamp: i64,
        ttl_after_read_sec: Option<u32>,
    ) -> Result<[u8; 16]> {
        let (key, _) = self
            .db
            .group_key(chat_id)?
            .ok_or_else(|| RelayError::protocol("group sender key is unavailable"))?;
        let nonce = crypto::random_nonce();
        let plain = GroupPlaintext {
            chat_id: chat_id.to_string(),
            sender_id: me.user_id(),
            sender_name: me.nickname.clone(),
            message_id: message_id.to_string(),
            text: text.to_string(),
            reply_to: reply_to_id.clone(),
            timestamp_ms: timestamp,
            ttl_after_read_sec,
        };
        let plaintext = bincode::serialize(&plain)?;
        let ciphertext = crypto::aead_encrypt(&key, &nonce, chat_id.as_bytes(), &plaintext)?;
        let body = EnvelopeBody::GroupText {
            chat_id: chat_id.to_string(),
            nonce,
            ciphertext,
        };
        let recipients = self.group_recipients(chat_id)?;
        if recipients.is_empty() {
            return Err(RelayError::invalid("group has no reachable members"));
        }
        let mut first = None;
        for recipient in recipients {
            let id = self.queue_direct_envelope(
                &recipient,
                chat_id,
                message_id,
                timestamp,
                WireKind::GroupText,
                body.clone(),
                7,
                false,
            )?;
            if first.is_none() {
                first = Some(id);
            }
        }
        Ok(first.expect("non-empty recipients"))
    }
}
