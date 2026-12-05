use crate::crypto;
use crate::error::{RelayError, Result};
use crate::identity::{normalize_nickname, Identity};
use crate::models::{
    now_ms, Contact, EngineEvents, Envelope, EnvelopeBody, GroupPlaintext, MemberDescriptor,
    MeshPacket, Message, MessageKind, MessageStatus, WireKind,
};

use super::{RelayEngine, MAX_TEXT_BYTES};

impl RelayEngine {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn handle_sender_key(
        &self,
        packet: &MeshPacket,
        envelope: &Envelope,
        chat_id: &str,
        title: &str,
        epoch: u64,
        key: &[u8; 32],
        members: &[MemberDescriptor],
        me: &Identity,
    ) -> Result<EngineEvents> {
        if !chat_id.starts_with("group:") || members.is_empty() || members.len() > 65 {
            return Err(RelayError::protocol(
                "invalid group sender-key distribution",
            ));
        }
        if !members
            .iter()
            .any(|member| member.user_id == envelope.sender_id)
        {
            return Err(RelayError::protocol(
                "sender-key distributor is not a group member",
            ));
        }
        let title = normalize_nickname(title)?;
        let existing = self.db.chat_members(chat_id)?;
        if !existing.is_empty() {
            if !existing
                .iter()
                .any(|member| member.user_id == envelope.sender_id)
            {
                return Err(RelayError::protocol(
                    "sender-key distributor is not a current member",
                ));
            }
            if existing
                .iter()
                .any(|current| !members.iter().any(|m| m.user_id == current.user_id))
            {
                return Err(RelayError::protocol(
                    "sender-key distribution cannot evict existing members",
                ));
            }
        }
        self.db.ensure_group_chat(chat_id, &title, key, epoch)?;
        self.db.replace_group_members(chat_id, members)?;
        let mut events = EngineEvents::default();
        if !members.iter().any(|m| m.user_id == me.user_id()) {
            return Err(RelayError::protocol(
                "sender-key distribution omitted the local identity",
            ));
        }
        let system_id = format!("syskey:{chat_id}:{epoch}");
        let system = Message {
            id: system_id,
            chat_id: chat_id.to_string(),
            sender_id: envelope.sender_id.clone(),
            sender_name: envelope.sender_name.clone(),
            kind: MessageKind::System,
            text: format!("Групповой ключ обновлён · эпоха {epoch}"),
            media: None,
            reply_to_id: None,
            status: MessageStatus::Received,
            is_outgoing: false,
            timestamp_ms: envelope.timestamp_ms,
            delivered_at_ms: None,
            packet_id: Some(packet.packet_id_hex()),
            ttl_after_read_sec: None,
            delete_at_ms: None,
        };
        if self.db.insert_message(&system, None)? {
            if let Some(stored) = self.db.get_message(&system.id)? {
                events.messages.push(stored);
            }
        }
        if let Some(contact) = self.db.get_contact(&envelope.sender_id)? {
            if let Err(error) = self.send_ack(&contact, chat_id, &envelope.message_id) {
                events.warn(format!("could not queue sender-key ACK: {error}"));
            }
        }
        Ok(events)
    }

    pub(super) fn handle_group_sender_chain(
        &self,
        _packet: &MeshPacket,
        envelope: &Envelope,
        chat_id: &str,
        epoch: u64,
        chain_index: u32,
        chain_key: &[u8; 32],
    ) -> Result<EngineEvents> {
        let Some((_, current_epoch)) = self.db.group_key(chat_id)? else {
            return Err(RelayError::protocol("group does not exist locally"));
        };
        if epoch > current_epoch {
            let new_group_key = crypto::secure_random_zeroizing::<32>();
            self.db.rotate_group_epoch(chat_id, &new_group_key, epoch)?;
        }
        self.db
            .save_sender_chain(chat_id, &envelope.sender_id, epoch, chain_index, chain_key)?;
        if let Some(contact) = self.db.get_contact(&envelope.sender_id)? {
            let _ = self.send_ack(&contact, chat_id, &envelope.message_id);
        }
        Ok(EngineEvents::default())
    }

    pub(super) fn handle_group_text(
        &self,
        packet: &MeshPacket,
        envelope: &Envelope,
        chat_id: &str,
        nonce: &[u8; 12],
        ciphertext: &[u8],
        me: &Identity,
    ) -> Result<EngineEvents> {
        let (key, _) = self
            .db
            .group_key(chat_id)?
            .ok_or_else(|| RelayError::protocol("group key is not available"))?;
        let plaintext = crypto::aead_decrypt(&key, nonce, chat_id.as_bytes(), ciphertext)?;
        let inner: GroupPlaintext = bincode::deserialize(&plaintext)
            .map_err(|_| RelayError::protocol("group plaintext is malformed"))?;
        if inner.sender_id != envelope.sender_id || inner.chat_id != chat_id {
            return Err(RelayError::protocol(
                "group plaintext sender or chat mismatch",
            ));
        }
        if inner.text.len() > MAX_TEXT_BYTES {
            return Err(RelayError::protocol("group text exceeds 16 KiB"));
        }
        if !self
            .db
            .chat_member_ids(chat_id)?
            .iter()
            .any(|id| id == &inner.sender_id)
        {
            return Err(RelayError::protocol("group message author is not a member"));
        }
        let message = Message {
            id: inner.message_id.clone(),
            chat_id: chat_id.to_string(),
            sender_id: inner.sender_id.clone(),
            sender_name: inner.sender_name.clone(),
            kind: MessageKind::Text,
            text: inner.text,
            media: None,
            reply_to_id: inner.reply_to.clone(),
            status: MessageStatus::Received,
            is_outgoing: false,
            timestamp_ms: inner.timestamp_ms,
            delivered_at_ms: None,
            packet_id: Some(packet.packet_id_hex()),
            ttl_after_read_sec: inner.ttl_after_read_sec,
            delete_at_ms: None,
        };
        let mut events = self.publish_incoming(&message)?;
        let _ = me;
        if let Some(contact) = self.db.get_contact(&envelope.sender_id)? {
            if let Err(error) = self.send_ack(&contact, chat_id, &envelope.message_id) {
                events.warn(format!("could not queue group ACK: {error}"));
            }
        }
        Ok(events)
    }

    pub(super) fn queue_sender_key(
        &self,
        member: &MemberDescriptor,
        chat_id: &str,
        title: &str,
        key: &[u8; 32],
        epoch: u64,
        members: &[MemberDescriptor],
    ) -> Result<[u8; 16]> {
        let contact =
            self.db
                .get_contact(&member.user_id)?
                .ok_or_else(|| RelayError::UnknownPeer {
                    peer_id: member.user_id.clone(),
                })?;
        let body = EnvelopeBody::SenderKey {
            chat_id: chat_id.to_string(),
            title: title.to_string(),
            epoch,
            key: *key,
            members: members.to_vec(),
        };
        let message_id = format!("key:{chat_id}:{epoch}");
        self.queue_direct_envelope(
            &contact,
            chat_id,
            &message_id,
            now_ms(),
            WireKind::SenderKey,
            body,
            7,
            false,
        )
    }

    pub(super) fn group_recipients(&self, chat_id: &str) -> Result<Vec<Contact>> {
        let me = self.require_identity()?;
        let mut out = Vec::new();
        for member in self.db.chat_members(chat_id)? {
            if member.user_id == me.user_id() {
                continue;
            }
            if let Some(contact) = self.db.get_contact(&member.user_id)? {
                out.push(contact);
            }
        }
        Ok(out)
    }
}
