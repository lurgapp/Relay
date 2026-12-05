use std::path::Path;

use crate::error::{RelayError, Result};
use crate::identity::{direct_chat_id, verify_revocation_cert, verify_rotation_cert, Identity};
use crate::models::{
    ChatMigration, EngineEvents, Envelope, KeyRevocationCert, KeyRotationCert, MeshPacket, Message,
    MessageKind, MessageStatus,
};

use super::RelayEngine;

impl RelayEngine {
    pub(super) fn handle_key_rotation(
        &self,
        packet: &MeshPacket,
        envelope: &Envelope,
        cert: &KeyRotationCert,
        chain: &[KeyRotationCert],
        me: &Identity,
    ) -> Result<EngineEvents> {
        verify_rotation_cert(cert)?;
        for link in chain {
            verify_rotation_cert(link)?;
        }
        if cert.new_ed25519 != packet.header.sender_ed25519 {
            return Err(RelayError::protocol(
                "KeyRotationCert new_ed25519 does not match packet sender",
            ));
        }

        // Find existing contact by direct old_ed25519 or by walking the rotation chain.
        let mut target_contact = self.db.get_contact(&hex::encode(cert.old_ed25519))?;
        if target_contact.is_none() {
            for link in chain.iter().rev() {
                let candidate_id = hex::encode(link.old_ed25519);
                if let Some(found) = self.db.get_contact(&candidate_id)? {
                    target_contact = Some(found);
                    break;
                }
            }
        }
        let Some(existing) = target_contact else {
            return Err(RelayError::UnknownPeer {
                peer_id: hex::encode(cert.old_ed25519),
            });
        };

        // Verify contiguous chain from `existing.ed25519_public_key` -> `cert.new_ed25519`.
        let mut expected_old = [0u8; 32];
        if existing.ed25519_public_key.len() != 32 {
            return Err(RelayError::storage(
                "existing contact Ed25519 key malformed",
            ));
        }
        expected_old.copy_from_slice(&existing.ed25519_public_key);
        if expected_old != cert.old_ed25519 {
            let mut cursor = expected_old;
            let mut linked = false;
            for link in chain {
                if link.old_ed25519 == cursor {
                    cursor = link.new_ed25519;
                    if cursor == cert.new_ed25519 {
                        linked = true;
                        break;
                    }
                }
            }
            if !linked {
                return Err(RelayError::crypto(
                    "KeyRotationCert chain does not link back to trusted contact key",
                ));
            }
        }
        if cert.seq <= existing.rotation_seq && existing.rotation_seq > 0 {
            return Ok(EngineEvents::default());
        }

        let new_user_id = hex::encode(cert.new_ed25519);
        let new_chat_id = direct_chat_id(&me.user_id(), &new_user_id);
        let (old_chat_id, new_chat_id) = self.db.migrate_contact_key(
            &existing.user_id,
            &new_user_id,
            &cert.nickname,
            &cert.new_ed25519,
            &cert.new_x25519,
            None,
            &new_chat_id,
            cert.seq,
            existing.verified,
            false,
            false,
        )?;
        self.sessions.lock().remove(&existing.user_id);
        self.pending_handshakes.lock().remove(&existing.user_id);
        self.noise_recovery_at.lock().remove(&existing.user_id);

        let mut events = EngineEvents::default();
        if old_chat_id != new_chat_id {
            events.migrated_chats.push(ChatMigration {
                old_chat_id,
                new_chat_id: new_chat_id.clone(),
            });
        }
        let sys = Message {
            id: format!("sysrot:{}:{}", cert.seq, new_user_id),
            chat_id: new_chat_id.clone(),
            sender_id: new_user_id.clone(),
            sender_name: cert.nickname.clone(),
            kind: MessageKind::System,
            text: format!(
                "Собеседник обновил ключи шифрования (#{}) · подпись подтверждена прежним ключом (Cross-Signing)",
                cert.seq
            ),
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

        if let Some(updated_contact) = self.db.get_contact(&new_user_id)? {
            let _ = self.send_ack(&updated_contact, &new_chat_id, &envelope.message_id);
            if !self.has_noise_transport(&new_user_id) {
                let _ = self.start_noise_session(&updated_contact);
            }
        }
        Ok(events)
    }

    pub(super) fn handle_key_revocation(
        &self,
        packet: &MeshPacket,
        envelope: &Envelope,
        cert: &KeyRevocationCert,
        me: &Identity,
    ) -> Result<EngineEvents> {
        verify_revocation_cert(cert)?;
        let revoked_user_id = hex::encode(cert.revoked_ed25519);
        let contact = self.db.get_contact(&revoked_user_id)?.or(self
            .db
            .find_contact_by_revocation_key(&cert.revocation_public)?);
        let Some(existing) = contact else {
            return Ok(EngineEvents::default());
        };
        if let Some(expected_rev) = &existing.revocation_public_key {
            if expected_rev.as_slice() != cert.revocation_public.as_slice() {
                return Err(RelayError::crypto(
                    "KeyRevocationCert key does not match contact revocation key",
                ));
            }
        } else {
            return Err(RelayError::crypto(
                "contact has no pinned revocation public key",
            ));
        }

        let mut events = EngineEvents::default();
        self.sessions.lock().remove(&existing.user_id);
        self.pending_handshakes.lock().remove(&existing.user_id);

        let target_chat_id = if let (Some(rep_ed), Some(rep_x)) =
            (cert.replacement_ed25519, cert.replacement_x25519)
        {
            let new_user_id = hex::encode(rep_ed);
            let new_chat_id = direct_chat_id(&me.user_id(), &new_user_id);
            let (old_chat_id, new_chat_id) = self.db.migrate_contact_key(
                &existing.user_id,
                &new_user_id,
                &existing.nickname,
                &rep_ed,
                &rep_x,
                Some(&cert.revocation_public),
                &new_chat_id,
                existing.rotation_seq.saturating_add(1),
                false,
                true,
                true,
            )?;
            if old_chat_id != new_chat_id {
                events.migrated_chats.push(ChatMigration {
                    old_chat_id,
                    new_chat_id: new_chat_id.clone(),
                });
            }
            new_chat_id
        } else {
            self.db.mark_contact_revoked(&existing.user_id)?;
            existing.direct_chat_id.clone()
        };

        let sys = Message {
            id: format!("sysrev:{}:{}", cert.revoked_at_ms, revoked_user_id),
            chat_id: target_chat_id,
            sender_id: existing.user_id.clone(),
            sender_name: existing.nickname.clone(),
            kind: MessageKind::System,
            text: format!(
                "⚠️ ВНИМАНИЕ: ключ собеседника отозван владельцем ({}). Требуется повторная ручная верификация по QR.",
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
        let _ = envelope;
        Ok(events)
    }

    pub(super) fn handle_delete_chat(
        &self,
        envelope: &Envelope,
        chat_id: &str,
        me: &Identity,
    ) -> Result<EngineEvents> {
        let expected_chat_id = direct_chat_id(&me.user_id(), &envelope.sender_id);
        if chat_id != expected_chat_id {
            return Err(RelayError::protocol(
                "delete_chat target does not match sender direct chat",
            ));
        }
        self.purge_chat_local(chat_id)?;
        let mut events = EngineEvents::default();
        events.deleted_chat_ids.push(chat_id.to_string());
        if let Some(contact) = self.db.get_contact(&envelope.sender_id)? {
            if let Err(error) = self.send_ack(&contact, chat_id, &envelope.message_id) {
                events.warn(format!("could not queue delete-chat ACK: {error}"));
            }
        }
        Ok(events)
    }

    pub(super) fn purge_chat_local(&self, chat_id: &str) -> Result<()> {
        let paths = self.db.delete_chat_local(chat_id)?;
        for raw_path in paths {
            let p = Path::new(&raw_path);
            if p.starts_with(&self.media_dir) {
                let _ = std::fs::remove_file(p);
            }
        }
        Ok(())
    }
}
