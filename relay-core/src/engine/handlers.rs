use std::sync::atomic::Ordering;

use crate::crypto;
use crate::error::{RelayError, Result};
use crate::identity::{direct_chat_id, normalize_nickname, Identity};
use crate::models::{
    now_ms, Contact, DeliveryReceipt, EngineEvents, Envelope, EnvelopeBody, MediaManifest,
    MediaProgress, MeshPacket, Message, MessageKind, MessageStatus, WireKind, BROADCAST_CHAT_ID,
    MAX_FRAME_BYTES,
};

use super::{safe_file_name, validate_manifest, RelayEngine};

impl RelayEngine {
    pub(super) fn publish_incoming(&self, message: &Message) -> Result<EngineEvents> {
        let mut events = EngineEvents::default();
        if self
            .db
            .insert_message(message, message.media.as_ref().map(|m| m.id.as_str()))?
        {
            if let Some(stored) = self.db.get_message(&message.id)? {
                events.messages.push(stored);
            }
        }
        Ok(events)
    }

    pub(super) fn handle_ack(&self, sender: &str, ack_for: &str) -> Result<EngineEvents> {
        let mut events = EngineEvents::default();
        if ack_for.starts_with("noise:") {
            self.db.clear_noise_outbox(sender)?;
        }
        self.db.acknowledge_message(ack_for, sender)?;
        if let Some(message) = self.db.get_message(ack_for)? {
            events.receipts.push(DeliveryReceipt {
                message_id: message.id.clone(),
                chat_id: message.chat_id.clone(),
                status: MessageStatus::Delivered,
                timestamp_ms: now_ms(),
            });
        }
        Ok(events)
    }

    pub(super) fn handle_text(
        &self,
        packet: &MeshPacket,
        envelope: &Envelope,
        text: &str,
        reply_to: &Option<String>,
        ttl_after_read_sec: Option<u32>,
        me: &Identity,
    ) -> Result<EngineEvents> {
        let contact = self.ensure_incoming_contact(packet, &envelope.sender_name)?;
        let chat_id = direct_chat_id(&me.user_id(), &contact.user_id);
        self.db.ensure_direct_chat(&chat_id, &contact.nickname)?;
        if let Some(reply) = reply_to {
            if reply.len() > 80 {
                return Err(RelayError::protocol("reply id is malformed"));
            }
        }
        let message = Message {
            id: envelope.message_id.clone(),
            chat_id: chat_id.clone(),
            sender_id: contact.user_id.clone(),
            sender_name: envelope.sender_name.clone(),
            kind: MessageKind::Text,
            text: text.to_string(),
            media: None,
            reply_to_id: reply_to.clone(),
            status: MessageStatus::Received,
            is_outgoing: false,
            timestamp_ms: envelope.timestamp_ms,
            delivered_at_ms: None,
            packet_id: Some(packet.packet_id_hex()),
            ttl_after_read_sec: ttl_after_read_sec.filter(|&s| s > 0),
            delete_at_ms: None,
        };
        let mut events = self.publish_incoming(&message)?;
        self.send_ack(&contact, &chat_id, &envelope.message_id)?;
        self.db.touch_contact(&contact.user_id, now_ms())?;
        Ok(std::mem::take(&mut events))
    }

    pub(super) fn handle_broadcast(
        &self,
        packet: &MeshPacket,
        envelope: &Envelope,
        text: &str,
        reply_to: &Option<String>,
    ) -> Result<EngineEvents> {
        let message = Message {
            id: envelope.message_id.clone(),
            chat_id: BROADCAST_CHAT_ID.to_string(),
            sender_id: envelope.sender_id.clone(),
            sender_name: envelope.sender_name.clone(),
            kind: MessageKind::Broadcast,
            text: text.to_string(),
            media: None,
            reply_to_id: reply_to.clone(),
            status: MessageStatus::Received,
            is_outgoing: false,
            timestamp_ms: envelope.timestamp_ms,
            delivered_at_ms: None,
            packet_id: Some(packet.packet_id_hex()),
            ttl_after_read_sec: None,
            delete_at_ms: None,
        };
        self.publish_incoming(&message)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn handle_media_manifest(
        &self,
        packet: &MeshPacket,
        envelope: &Envelope,
        manifest: &MediaManifest,
        caption: &str,
        reply_to: &Option<String>,
        ttl_after_read_sec: Option<u32>,
        me: &Identity,
    ) -> Result<EngineEvents> {
        validate_manifest(manifest)?;
        let contact = self.ensure_incoming_contact(packet, &envelope.sender_name)?;
        let chat_id = direct_chat_id(&me.user_id(), &contact.user_id);
        self.db.ensure_direct_chat(&chat_id, &contact.nickname)?;
        let kind = MessageKind::from_media(manifest.media_type);
        let message = Message {
            id: envelope.message_id.clone(),
            chat_id: chat_id.clone(),
            sender_id: contact.user_id.clone(),
            sender_name: envelope.sender_name.clone(),
            kind,
            text: caption.chars().take(1024).collect(),
            media: None,
            reply_to_id: reply_to.clone(),
            status: MessageStatus::Received,
            is_outgoing: false,
            timestamp_ms: envelope.timestamp_ms,
            delivered_at_ms: None,
            packet_id: Some(packet.packet_id_hex()),
            ttl_after_read_sec: ttl_after_read_sec.filter(|&s| s > 0),
            delete_at_ms: None,
        };
        let inserted = self.db.insert_message(&message, Some(&manifest.media_id))?;
        self.db
            .insert_media(manifest, &envelope.message_id, &chat_id, None, false)?;
        let mut events = EngineEvents::default();
        if inserted {
            if let Some(stored) = self.db.get_message(&envelope.message_id)? {
                events.messages.push(stored);
            }
            events.media_progress.push(MediaProgress {
                message_id: envelope.message_id.clone(),
                media_id: manifest.media_id.clone(),
                received_chunks: 0,
                total_chunks: manifest.total_chunks,
                complete: false,
            });
        }
        Ok(events)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn handle_media_chunk(
        &self,
        _packet: &MeshPacket,
        _envelope: &Envelope,
        media_id: &str,
        index: u32,
        total: u32,
        data: &[u8],
        _me: &Identity,
    ) -> Result<EngineEvents> {
        let media = self
            .db
            .media(media_id)?
            .ok_or_else(|| RelayError::protocol("chunk arrived before its manifest"))?;
        if index >= total || total != media.total_chunks {
            return Err(RelayError::protocol("media chunk geometry is invalid"));
        }
        if data.len() > media.chunk_size as usize + 64 || data.len() > MAX_FRAME_BYTES as usize {
            return Err(RelayError::protocol("media chunk is too large"));
        }
        let message_id = self
            .db
            .media_message_id(media_id)?
            .ok_or_else(|| RelayError::storage("media row lost its message"))?;
        let owner = self
            .db
            .get_message(&message_id)?
            .ok_or_else(|| RelayError::storage("media row lost its message"))?
            .sender_id;
        if owner != _envelope.sender_id {
            return Err(RelayError::protocol(
                "media chunk author does not own this attachment",
            ));
        }
        let (received, total, complete) = self.db.store_media_chunk(media_id, index, data)?;
        let mut events = EngineEvents::default();
        events.media_progress.push(MediaProgress {
            message_id: message_id.clone(),
            media_id: media_id.to_string(),
            received_chunks: received,
            total_chunks: total,
            complete,
        });
        if complete {
            match self.assemble_media(media_id) {
                Ok(Some(message)) => {
                    events.messages.push(message.clone());
                    if let Some(contact) = self
                        .db
                        .get_contact(&message.sender_id)?
                        .or_else(|| self.db.contact_for_chat(&message.chat_id).ok().flatten())
                    {
                        if let Err(error) = self.send_ack(&contact, &message.chat_id, &message_id) {
                            events.warn(format!("could not queue media ACK: {error}"));
                        }
                    }
                }
                Ok(None) => {}
                Err(error) => events.warn(format!("media reassembly failed: {error}")),
            }
        }
        Ok(events)
    }

    pub(super) fn assemble_media(&self, media_id: &str) -> Result<Option<Message>> {
        let media = self
            .db
            .media(media_id)?
            .ok_or_else(|| RelayError::storage("media row disappeared"))?;
        let chunks = self.db.media_chunks(media_id)?;
        if chunks.len() != media.total_chunks as usize {
            return Ok(None);
        }
        let mut joined = Vec::with_capacity(media.size_bytes as usize);
        for (expected, (index, chunk)) in chunks.iter().enumerate() {
            if *index != expected as u32 {
                return Err(RelayError::protocol("media chunk sequence has a hole"));
            }
            joined.extend_from_slice(chunk);
        }
        if joined.len() as u64 != media.size_bytes {
            return Err(RelayError::protocol("assembled media has the wrong size"));
        }
        if crypto::sha256_hex(&joined) != media.sha256_hex {
            return Err(RelayError::crypto("assembled media SHA-256 mismatch"));
        }
        let name = safe_file_name(&media.file_name);
        let output = self
            .media_dir
            .join(format!("{}_{}", media.id.replace(':', "_"), name));
        let temp = output.with_extension("part");
        std::fs::write(&temp, &joined)?;
        std::fs::rename(&temp, &output)?;
        self.db
            .complete_media(media_id, &output.to_string_lossy())?;
        if let Err(error) = self.db.delete_media_chunks(media_id) {
            log::warn!("assembled media chunks could not be released: {error}");
        }
        let message_id = self
            .db
            .media_message_id(media_id)?
            .ok_or_else(|| RelayError::storage("media row lost its message"))?;
        self.db.get_message(&message_id)
    }

    pub(super) fn ensure_incoming_contact(
        &self,
        packet: &MeshPacket,
        claimed_nickname: &str,
    ) -> Result<Contact> {
        let user_id = packet.header.sender_id.clone();
        if let Some(existing) = self.db.get_contact(&user_id)? {
            self.db.touch_contact(&user_id, now_ms())?;
            return Ok(existing);
        }
        let me = self.require_identity()?;
        let nickname = if claimed_nickname.trim().is_empty() {
            format!("Узел {}", &user_id[..user_id.len().min(6)])
        } else {
            normalize_nickname(claimed_nickname).unwrap_or_else(|_| "Неизвестный узел".into())
        };
        let contact = Contact {
            id: user_id.clone(),
            nickname,
            user_id: user_id.clone(),
            ed25519_public_key: packet.header.sender_ed25519.to_vec(),
            x25519_public_key: packet.header.sender_x25519.to_vec(),
            revocation_public_key: None,
            direct_chat_id: direct_chat_id(&me.user_id(), &user_id),
            verified: false,
            key_changed_warning: false,
            revoked: false,
            rotation_seq: 0,
            added_at_ms: now_ms(),
            last_seen_ms: Some(now_ms()),
        };
        self.db.upsert_contact(&contact)?;
        Ok(contact)
    }

    pub(super) fn send_ack(
        &self,
        contact: &Contact,
        chat_id: &str,
        message_id: &str,
    ) -> Result<()> {
        if !self.ack_enabled.load(Ordering::Relaxed) {
            return Ok(());
        }
        self.send_ack_with(contact, chat_id, message_id)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn send_ack_with(
        &self,
        contact: &Contact,
        chat_id: &str,
        message_id: &str,
    ) -> Result<()> {
        self.send_ack_mode(contact, chat_id, message_id, false)
    }

    pub(super) fn send_ack_bootstrap(
        &self,
        contact: &Contact,
        chat_id: &str,
        message_id: &str,
    ) -> Result<()> {
        if !self.ack_enabled.load(Ordering::Relaxed) {
            return Ok(());
        }
        self.send_ack_mode(contact, chat_id, message_id, true)
    }

    fn send_ack_mode(
        &self,
        contact: &Contact,
        chat_id: &str,
        message_id: &str,
        force_bootstrap: bool,
    ) -> Result<()> {
        let body = EnvelopeBody::Ack {
            ack_for_message_id: message_id.to_string(),
        };
        self.queue_direct_envelope(
            contact,
            chat_id,
            &format!("ack:{message_id}"),
            now_ms(),
            WireKind::Ack,
            body,
            7,
            force_bootstrap,
        )?;
        Ok(())
    }
}
