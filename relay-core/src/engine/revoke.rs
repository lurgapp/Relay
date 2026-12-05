use std::sync::atomic::Ordering;

use ed25519_dalek::{Signature, VerifyingKey};

use crate::crypto;
use crate::error::{RelayError, Result};
use crate::identity::Identity;
use crate::models::{
    new_packet_id, now_ms, ChatKind, CryptoMode, EngineEvents, MeshPacket, PacketHeader,
    RevokeMessagePayload, WireKind, BROADCAST_TAG, OUTBOX_PRIORITY_ACK, PROTOCOL_VERSION,
};

use super::ephemeral::shred_media_files;
use super::{RelayEngine, RELAY_RETENTION_MS};

fn decode_packet_id_hex(hex_str: &str) -> Option<[u8; 16]> {
    let bytes = hex::decode(hex_str).ok()?;
    bytes.try_into().ok()
}

#[uniffi::export]
impl RelayEngine {
    pub fn revoke_message_for_everyone(&self, chat_id: String, message_id: String) -> Result<()> {
        let me = self.require_identity()?;
        let msg = self
            .db
            .get_message(&message_id)?
            .ok_or_else(|| RelayError::invalid("message does not exist"))?;
        if msg.chat_id != chat_id {
            return Err(RelayError::invalid("message does not belong to this chat"));
        }
        let kind = self.db.chat_kind(&chat_id)?;
        let is_group_admin = kind == ChatKind::Group
            && self.db.group_creator(&chat_id)?.as_deref() == Some(me.user_id().as_str());
        if !msg.is_outgoing && !is_group_admin {
            return Err(RelayError::invalid(
                "only the author or group admin can revoke a message for everyone",
            ));
        }

        let mut packet_ids = Vec::new();
        if let Some(pid_hex) = msg.packet_id.as_deref() {
            if let Some(pid) = decode_packet_id_hex(pid_hex) {
                packet_ids.push(pid);
            }
        }
        for out_pid in self.db.outbox_packet_ids_for_message(&message_id)? {
            if !packet_ids.contains(&out_pid) {
                packet_ids.push(out_pid);
            }
        }
        let target_packet_id = packet_ids.first().copied().unwrap_or([0u8; 16]);
        let also_packet_ids = if packet_ids.len() > 1 {
            packet_ids[1..].to_vec()
        } else {
            Vec::new()
        };

        let mut payload = RevokeMessagePayload {
            version: PROTOCOL_VERSION,
            target_packet_id,
            also_packet_ids,
            target_message_id: message_id.clone(),
            chat_or_group_id: chat_id.clone(),
            author_pubkey: me.ed25519_public(),
            timestamp_ms: now_ms(),
            signature: [0u8; 64],
        };
        let sign_bytes = payload.canonical_bytes()?;
        payload.signature = me.sign_bytes(&sign_bytes)?;

        // Purge from local outbox, pending radio frames, DB, and media files.
        for pid in &packet_ids {
            let _ = self.db.delete_outbox_packet(pid);
            let _ = self
                .db
                .record_revoked_packet(pid, &me.ed25519_public(), now_ms());
        }
        self.remove_pending_packets(&packet_ids);
        if let Some((_, media_paths)) = self.db.delete_message_local(&message_id)? {
            shred_media_files(&self.media_dir, &media_paths);
        }

        let packet = self.build_revoke_packet(&me, &payload)?;
        let bytes = packet.encode()?;
        let revoke_outbox_id = format!("revokemsg:{message_id}");
        self.db.enqueue_packet(
            &packet.header.packet_id,
            "*",
            &bytes,
            WireKind::RevokeMessage.as_str(),
            OUTBOX_PRIORITY_ACK,
            Some(&revoke_outbox_id),
        )?;
        self.event_queue
            .lock()
            .revoked_message_ids
            .push(message_id);
        Ok(())
    }
}

impl RelayEngine {
    fn build_revoke_packet(
        &self,
        me: &Identity,
        payload: &RevokeMessagePayload,
    ) -> Result<MeshPacket> {
        let encoded = payload.encode()?;
        let padded = crypto::pad_iso7816_4(&encoded, 0)?;
        let header = PacketHeader {
            version: PROTOCOL_VERSION,
            kind: WireKind::RevokeMessage,
            packet_id: new_packet_id(),
            sender_id: me.user_id(),
            sender_ed25519: me.ed25519_public(),
            sender_x25519: me.x25519_public(),
            ephemeral_x25519: crypto::secure_random::<32>(),
            recipient_tag: BROADCAST_TAG,
            created_at_ms: now_ms(),
            expires_at_ms: now_ms() + RELAY_RETENTION_MS,
            crypto: CryptoMode::SignedCleartext,
            nonce: [0u8; 12],
            payload_len: padded.len() as u32,
        };
        let mut packet =
            me.with_signing_key(|sk| crypto::sign_packet(header, padded.to_vec(), sk))?;
        packet.ttl = 7;
        crypto::mine_pow(&mut packet, self.pow_difficulty.load(Ordering::Relaxed));
        Ok(packet)
    }

    pub(super) fn remove_pending_packets(&self, packet_ids: &[[u8; 16]]) {
        if packet_ids.is_empty() {
            return;
        }
        let mut pending = self.pending_frames.lock();
        pending.retain(|item| !packet_ids.contains(&item.stored.packet_id));
    }

    pub(super) fn handle_revoke_message_packet(
        &self,
        packet: &MeshPacket,
    ) -> Result<EngineEvents> {
        if packet.header.crypto != CryptoMode::SignedCleartext
            || packet.header.recipient_tag != BROADCAST_TAG
        {
            return Err(RelayError::protocol(
                "RevokeMessage packet must use SignedCleartext broadcast tag",
            ));
        }
        let unpadded = crypto::unpad_iso7816_4(&packet.payload)?;
        let payload = RevokeMessagePayload::decode(&unpadded)?;
        if payload.author_pubkey != packet.header.sender_ed25519 {
            return Err(RelayError::crypto(
                "RevokeMessage author_pubkey does not match packet sender",
            ));
        }
        let vk = VerifyingKey::from_bytes(&payload.author_pubkey)
            .map_err(|_| RelayError::crypto("invalid Ed25519 key in RevokeMessage"))?;
        let sig = Signature::from_bytes(&payload.signature);
        let sign_bytes = payload.canonical_bytes()?;
        vk.verify_strict(&sign_bytes, &sig)
            .map_err(|_| RelayError::crypto("invalid RevokeMessage Ed25519 signature"))?;

        let now = now_ms();
        let mut target_pids = Vec::with_capacity(1 + payload.also_packet_ids.len());
        if payload.target_packet_id != [0u8; 16] {
            target_pids.push(payload.target_packet_id);
        }
        for pid in &payload.also_packet_ids {
            if *pid != [0u8; 16] && !target_pids.contains(pid) {
                target_pids.push(*pid);
            }
        }

        // Transit node duty: purge any matching undelivered packets from relay_pool
        // and record revocation so delayed copies are dropped if they arrive later.
        for pid in &target_pids {
            let _ = self
                .db
                .purge_relay_packet_if_author(pid, &payload.author_pubkey)?;
            let _ = self
                .db
                .record_revoked_packet(pid, &payload.author_pubkey, now)?;
        }
        self.remove_pending_packets(&target_pids);

        // Recipient duty: if the target message is stored locally, verify authority and delete it.
        let mut events = EngineEvents::default();
        let target_msg = self
            .db
            .get_message(&payload.target_message_id)?
            .or_else(|| {
                if payload.target_packet_id != [0u8; 16] {
                    self.db
                        .get_message_by_packet_id(&hex::encode(payload.target_packet_id))
                        .ok()
                        .flatten()
                } else {
                    None
                }
            });

        if let Some(msg) = target_msg {
            if msg.chat_id == payload.chat_or_group_id {
                let author_id = hex::encode(payload.author_pubkey);
                let is_author = msg.sender_id == author_id;
                let is_group_admin = self
                    .db
                    .chat_kind(&msg.chat_id)
                    .ok()
                    .is_some_and(|k| k == ChatKind::Group)
                    && self
                        .db
                        .group_creator(&msg.chat_id)
                        .ok()
                        .flatten()
                        .as_deref()
                        == Some(author_id.as_str());
                if is_author || is_group_admin {
                    if let Some((_, media_paths)) = self.db.delete_message_local(&msg.id)? {
                        shred_media_files(&self.media_dir, &media_paths);
                    }
                    events.revoked_message_ids.push(msg.id);
                }
            }
        }
        Ok(events)
    }
}
