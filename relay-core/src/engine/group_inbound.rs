use ed25519_dalek::{Signature, VerifyingKey};

use crate::crypto;
use crate::error::{RelayError, Result};
use crate::identity::{normalize_nickname, verify_revocation_cert, verify_rotation_cert};
use crate::models::{
    now_ms, EngineEvents, GroupCipherPayload, GroupMessageContent, GroupMessageEnvelope,
    MediaProgress, MeshPacket, Message, MessageKind, MessageStatus, PeerObservation,
    LEGACY_V1_CAPABILITIES, MAX_FRAME_BYTES,
};

use super::{validate_manifest, RelayEngine, MAX_TEXT_BYTES};

impl RelayEngine {
    pub(super) fn handle_group_message_packet(&self, packet: &MeshPacket) -> Result<EngineEvents> {
        let me = self.require_identity()?;
        let group_id = hex::encode(packet.header.recipient_tag);
        let (group_key, current_epoch) = self
            .db
            .group_key(&group_id)?
            .ok_or_else(|| RelayError::protocol("group key is not available"))?;
        let aad = packet.header.encode()?;

        let padded_plaintext = if let Ok(wire_payload) = GroupCipherPayload::decode(&packet.payload)
        {
            if wire_payload.epoch < current_epoch {
                return Err(RelayError::protocol(
                    "dropped group message from superseded epoch",
                ));
            }
            let mk = self.resolve_group_message_key(
                &group_id,
                &packet.header.sender_id,
                &group_key,
                packet,
                &wire_payload,
                &me,
            )?;
            let dec =
                crypto::aead_decrypt(&mk, &packet.header.nonce, &aad, &wire_payload.ciphertext)?;
            crypto::unpad_iso7816_4(&dec)?
        } else {
            // Fallback for legacy unratcheted tests if constructed directly
            crypto::aead_decrypt(&group_key, &packet.header.nonce, &aad, &packet.payload)?
        };

        let env = GroupMessageEnvelope::decode(&padded_plaintext)?;

        if env.group_id != group_id {
            return Err(RelayError::protocol("group_id mismatch inside envelope"));
        }
        if env.sender_pubkey != packet.header.sender_ed25519 {
            return Err(RelayError::protocol(
                "group sender_pubkey does not match packet sender",
            ));
        }
        if env.message_id.len() > 80 {
            return Err(RelayError::protocol("group message_id is malformed"));
        }
        if let Some(reply) = &env.reply_to_id {
            if reply.len() > 80 {
                return Err(RelayError::protocol("group reply_to_id is malformed"));
            }
        }
        let vk = VerifyingKey::from_bytes(&env.sender_pubkey)
            .map_err(|_| RelayError::crypto("invalid Ed25519 sender key in group envelope"))?;
        let sig = Signature::from_bytes(&env.signature);
        let sign_bytes = env.signing_bytes()?;
        vk.verify_strict(&sign_bytes, &sig)
            .map_err(|_| RelayError::crypto("group envelope Ed25519 signature invalid"))?;

        let sender_id = hex::encode(env.sender_pubkey);
        let sender_nick = if env.sender_nickname.trim().is_empty() {
            format!("Узел {}", &sender_id[..sender_id.len().min(6)])
        } else {
            normalize_nickname(&env.sender_nickname).unwrap_or_else(|_| "Участник".into())
        };
        let now = now_ms();
        let member_caps = env.sender_capabilities.unwrap_or(LEGACY_V1_CAPABILITIES);
        if !matches!(
            env.content,
            GroupMessageContent::MemberLeft | GroupMessageContent::GroupDeleted
        ) {
            self.db.upsert_group_member_seen(
                &group_id,
                &sender_id,
                &sender_nick,
                &env.sender_pubkey,
                &packet.header.sender_x25519,
                now,
                member_caps,
            )?;
            if sender_id != me.user_id() {
                let _ = self.db.recompute_group_capabilities(
                    &group_id,
                    &me.user_id(),
                    self.local_capabilities(),
                );
            }
        }

        self.dispatch_group_content(packet, env, group_id, sender_id, sender_nick, now)
    }

    fn dispatch_group_content(
        &self,
        packet: &MeshPacket,
        env: GroupMessageEnvelope,
        group_id: String,
        sender_id: String,
        sender_nick: String,
        now: i64,
    ) -> Result<EngineEvents> {
        let mut events = EngineEvents::default();
        match env.content {
            GroupMessageContent::Text { text } => {
                if text.len() > MAX_TEXT_BYTES {
                    return Err(RelayError::protocol("incoming group text exceeds 16 KiB"));
                }
                let message = Message {
                    id: env.message_id,
                    chat_id: group_id,
                    sender_id,
                    sender_name: sender_nick,
                    kind: MessageKind::Text,
                    text,
                    media: None,
                    reply_to_id: env.reply_to_id,
                    status: MessageStatus::Received,
                    is_outgoing: false,
                    timestamp_ms: env.timestamp_ms,
                    delivered_at_ms: None,
                    packet_id: Some(packet.packet_id_hex()),
                    ttl_after_read_sec: env.ttl_after_read_sec,
                    delete_at_ms: None,
                };
                events.merge(self.publish_incoming(&message)?);
            }
            GroupMessageContent::MediaManifest { manifest, caption } => {
                validate_manifest(&manifest)?;
                let kind = MessageKind::from_media(manifest.media_type);
                let message = Message {
                    id: env.message_id.clone(),
                    chat_id: group_id.clone(),
                    sender_id,
                    sender_name: sender_nick,
                    kind,
                    text: caption.chars().take(1024).collect(),
                    media: None,
                    reply_to_id: env.reply_to_id,
                    status: MessageStatus::Received,
                    is_outgoing: false,
                    timestamp_ms: env.timestamp_ms,
                    delivered_at_ms: None,
                    packet_id: Some(packet.packet_id_hex()),
                    ttl_after_read_sec: env.ttl_after_read_sec,
                    delete_at_ms: None,
                };
                let inserted = self.db.insert_message(&message, Some(&manifest.media_id))?;
                self.db
                    .insert_media(&manifest, &env.message_id, &group_id, None, false)?;
                if inserted {
                    if let Some(stored) = self.db.get_message(&env.message_id)? {
                        events.messages.push(stored);
                    }
                    events.media_progress.push(MediaProgress {
                        message_id: env.message_id,
                        media_id: manifest.media_id,
                        received_chunks: 0,
                        total_chunks: manifest.total_chunks,
                        complete: false,
                    });
                }
            }
            GroupMessageContent::MediaChunk {
                media_id,
                index,
                total,
                data,
            } => {
                self.handle_group_media_chunk(
                    &group_id,
                    &sender_id,
                    media_id,
                    index,
                    total,
                    &data,
                    &mut events,
                )?;
            }
            other => {
                self.dispatch_group_control(
                    packet,
                    env.message_id,
                    env.timestamp_ms,
                    other,
                    group_id,
                    sender_id,
                    sender_nick,
                    now,
                    &mut events,
                )?;
            }
        }
        Ok(events)
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_group_media_chunk(
        &self,
        group_id: &str,
        sender_id: &str,
        media_id: String,
        index: u32,
        total: u32,
        data: &[u8],
        events: &mut EngineEvents,
    ) -> Result<()> {
        let media = self
            .db
            .media(&media_id)?
            .ok_or_else(|| RelayError::protocol("group chunk arrived before its manifest"))?;
        if index >= total || total != media.total_chunks {
            return Err(RelayError::protocol(
                "group media chunk geometry is invalid",
            ));
        }
        if data.len() > media.chunk_size as usize + 64 || data.len() > MAX_FRAME_BYTES as usize {
            return Err(RelayError::protocol("group media chunk is too large"));
        }
        let message_id = self
            .db
            .media_message_id(&media_id)?
            .ok_or_else(|| RelayError::storage("media row lost its message"))?;
        let msg_row = self
            .db
            .get_message(&message_id)?
            .ok_or_else(|| RelayError::storage("media row lost its message"))?;
        if msg_row.chat_id != group_id || msg_row.sender_id != sender_id {
            return Err(RelayError::protocol(
                "group media chunk author or chat mismatch",
            ));
        }
        let (received, total, complete) = self.db.store_media_chunk(&media_id, index, data)?;
        events.media_progress.push(MediaProgress {
            message_id,
            media_id: media_id.clone(),
            received_chunks: received,
            total_chunks: total,
            complete,
        });
        if complete {
            match self.assemble_media(&media_id) {
                Ok(Some(message)) => {
                    events.messages.push(message);
                }
                Ok(None) => {}
                Err(error) => events.warn(format!("group media reassembly failed: {error}")),
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn dispatch_group_control(
        &self,
        packet: &MeshPacket,
        message_id: String,
        timestamp_ms: i64,
        content: GroupMessageContent,
        group_id: String,
        sender_id: String,
        sender_nick: String,
        now: i64,
        events: &mut EngineEvents,
    ) -> Result<()> {
        match content {
            GroupMessageContent::Presence => {
                events.peers.push(PeerObservation {
                    peer_id: sender_id,
                    nickname: sender_nick,
                    rssi_dbm: 0,
                    last_seen_ms: now,
                });
            }
            GroupMessageContent::MemberLeft => {
                let remaining = self.db.remove_group_member(&group_id, &sender_id)?;
                if remaining == 0 {
                    self.purge_chat_local(&group_id)?;
                    events.deleted_chat_ids.push(group_id);
                } else {
                    let sys = Message {
                        id: message_id,
                        chat_id: group_id.clone(),
                        sender_id: sender_id.clone(),
                        sender_name: sender_nick.clone(),
                        kind: MessageKind::System,
                        text: format!("{sender_nick} вышел из группы"),
                        media: None,
                        reply_to_id: None,
                        status: MessageStatus::Received,
                        is_outgoing: false,
                        timestamp_ms,
                        delivered_at_ms: None,
                        packet_id: Some(packet.packet_id_hex()),
                        ttl_after_read_sec: None,
                        delete_at_ms: None,
                    };
                    events.merge(self.publish_incoming(&sys)?);
                    events.peers.push(PeerObservation {
                        peer_id: sender_id,
                        nickname: sender_nick,
                        rssi_dbm: 0,
                        last_seen_ms: now,
                    });
                    // Post-compromise / Forward Secrecy: start a fresh epoch with new ChainKeys.
                    let _ = self.rotate_group_keys_internal(&group_id, "выход участника");
                }
            }
            GroupMessageContent::GroupDeleted => {
                let expected_creator = self.db.group_creator(&group_id)?;
                if expected_creator.as_deref() != Some(sender_id.as_str()) {
                    return Err(RelayError::protocol(
                        "only the group creator can delete the group",
                    ));
                }
                self.purge_chat_local(&group_id)?;
                events.deleted_chat_ids.push(group_id);
            }
            other => {
                self.dispatch_group_key_control(
                    packet,
                    message_id,
                    timestamp_ms,
                    other,
                    group_id,
                    sender_id,
                    sender_nick,
                    events,
                )?;
            }
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn dispatch_group_key_control(
        &self,
        packet: &MeshPacket,
        message_id: String,
        timestamp_ms: i64,
        content: GroupMessageContent,
        group_id: String,
        sender_id: String,
        sender_nick: String,
        events: &mut EngineEvents,
    ) -> Result<()> {
        match content {
            GroupMessageContent::KeyRotation { cert } => {
                verify_rotation_cert(&cert)?;
                let old_id = hex::encode(cert.old_ed25519);
                let new_id = hex::encode(cert.new_ed25519);
                if old_id != sender_id && new_id != sender_id {
                    return Err(RelayError::protocol(
                        "group KeyRotationCert does not match packet sender",
                    ));
                }
                let _ = self.db.update_group_member_key(
                    &old_id,
                    &new_id,
                    &cert.nickname,
                    &cert.new_ed25519,
                    &cert.new_x25519,
                )?;
                let sys = Message {
                    id: message_id,
                    chat_id: group_id,
                    sender_id: new_id,
                    sender_name: cert.nickname.clone(),
                    kind: MessageKind::System,
                    text: format!("{} обновил ключи шифрования (Cross-Signing)", cert.nickname),
                    media: None,
                    reply_to_id: None,
                    status: MessageStatus::Received,
                    is_outgoing: false,
                    timestamp_ms: cert.rotated_at_ms,
                    delivered_at_ms: None,
                    packet_id: Some(packet.packet_id_hex()),
                    ttl_after_read_sec: None,
                    delete_at_ms: None,
                };
                events.merge(self.publish_incoming(&sys)?);
            }
            GroupMessageContent::KeyRevocation { cert } => {
                verify_revocation_cert(&cert)?;
                let revoked_id = hex::encode(cert.revoked_ed25519);
                let sys = Message {
                    id: message_id,
                    chat_id: group_id,
                    sender_id: revoked_id,
                    sender_name: sender_nick.clone(),
                    kind: MessageKind::System,
                    text: format!(
                        "⚠️ Ключ участника {sender_nick} отозван владельцем: {}",
                        cert.reason
                    ),
                    media: None,
                    reply_to_id: None,
                    status: MessageStatus::Received,
                    is_outgoing: false,
                    timestamp_ms: cert.revoked_at_ms,
                    delivered_at_ms: None,
                    packet_id: Some(packet.packet_id_hex()),
                    ttl_after_read_sec: None,
                    delete_at_ms: None,
                };
                events.merge(self.publish_incoming(&sys)?);
            }
            GroupMessageContent::EpochRotate { new_epoch, reason } => {
                let sys = Message {
                    id: message_id,
                    chat_id: group_id,
                    sender_id,
                    sender_name: sender_nick,
                    kind: MessageKind::System,
                    text: format!("Групповые ключи обновлены · эпоха {new_epoch} ({reason})"),
                    media: None,
                    reply_to_id: None,
                    status: MessageStatus::Received,
                    is_outgoing: false,
                    timestamp_ms,
                    delivered_at_ms: None,
                    packet_id: Some(packet.packet_id_hex()),
                    ttl_after_read_sec: None,
                    delete_at_ms: None,
                };
                events.merge(self.publish_incoming(&sys)?);
            }
            GroupMessageContent::ReadReceipt { message_ids } => {
                self.handle_group_read_receipt(&group_id, &sender_id, &message_ids, events)?;
            }
            GroupMessageContent::SetAutoDelete { seconds } => {
                self.handle_group_set_auto_delete(
                    packet,
                    message_id,
                    timestamp_ms,
                    &group_id,
                    sender_id,
                    sender_nick,
                    seconds,
                    events,
                )?;
            }
            GroupMessageContent::Unknown { kind, .. } => {
                events.warn(format!(
                    "ignored unsupported group content variant {kind} from newer Relay"
                ));
            }
            _ => {}
        }
        Ok(())
    }
}
