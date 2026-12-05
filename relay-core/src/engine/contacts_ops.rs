use crate::crypto;
use crate::error::{RelayError, Result};
use crate::identity::{direct_chat_id, parse_qr_payload};
use crate::models::{
    now_ms, ChatMigration, Contact, Message, MessageKind, MessageStatus, PeerReputationInfo,
    QrContactStatus, QrInspection,
};

use super::RelayEngine;

#[uniffi::export]
impl RelayEngine {
    pub fn rotate_group_keys(&self, group_id: String) -> Result<()> {
        self.rotate_group_keys_internal(&group_id, "ручное обновление ключей группы")
    }

    pub fn inspect_qr_payload(&self, qr_payload: String) -> Result<QrInspection> {
        let me = self.require_identity()?;
        let scanned = parse_qr_payload(&qr_payload)?;
        if scanned.ed25519_public_key == me.ed25519_public() {
            return Err(RelayError::invalid("cannot add your own identity"));
        }
        let new_user_id = hex::encode(scanned.ed25519_public_key);
        let new_fp = crypto::fingerprint(&scanned.ed25519_public_key);

        if let Some(existing) = self.db.get_contact(&new_user_id)? {
            let status = if existing.revoked || existing.key_changed_warning {
                QrContactStatus::KeyRevoked
            } else if existing.verified {
                QrContactStatus::MatchesVerified
            } else {
                QrContactStatus::NeedsVerification
            };
            return Ok(QrInspection {
                status,
                nickname: existing.nickname,
                new_user_id,
                old_user_id: Some(existing.user_id),
                old_fingerprint: Some(new_fp.clone()),
                new_fingerprint: new_fp,
                message: if status == QrContactStatus::MatchesVerified {
                    "Ключ безопасности полностью совпадает".into()
                } else {
                    "Контакт будет отмечен как подтверждённый".into()
                },
            });
        }

        if let Some(rev_pub) = scanned.revocation_public_key {
            if let Some(existing) = self.db.find_contact_by_revocation_key(&rev_pub)? {
                let mut old_ed = [0u8; 32];
                if existing.ed25519_public_key.len() == 32 {
                    old_ed.copy_from_slice(&existing.ed25519_public_key);
                }
                let old_fp = crypto::fingerprint(&old_ed);
                let status = if existing.revoked {
                    QrContactStatus::KeyRevoked
                } else {
                    QrContactStatus::KeyChanged
                };
                return Ok(QrInspection {
                    status,
                    nickname: existing.nickname,
                    new_user_id,
                    old_user_id: Some(existing.user_id),
                    old_fingerprint: Some(old_fp.clone()),
                    new_fingerprint: new_fp.clone(),
                    message: format!(
                        "Ключ собеседника изменился ({old_fp} → {new_fp}). Подтвердите замену, если доверяете этому QR."
                    ),
                });
            }
        }

        Ok(QrInspection {
            status: QrContactStatus::NewContact,
            nickname: scanned.nickname,
            new_user_id,
            old_user_id: None,
            old_fingerprint: None,
            new_fingerprint: new_fp,
            message: "Новый контакт для добавления".into(),
        })
    }

    pub fn verify_contact_qr(
        &self,
        contact_user_id: String,
        qr_payload: String,
        confirm_key_change: bool,
    ) -> Result<Contact> {
        let me = self.require_identity()?;
        let scanned = parse_qr_payload(&qr_payload)?;
        if scanned.ed25519_public_key == me.ed25519_public() {
            return Err(RelayError::invalid("cannot verify your own identity"));
        }
        let existing =
            self.db
                .get_contact(&contact_user_id)?
                .ok_or_else(|| RelayError::UnknownPeer {
                    peer_id: contact_user_id.clone(),
                })?;
        let new_user_id = hex::encode(scanned.ed25519_public_key);

        if existing.user_id == new_user_id {
            self.db
                .set_contact_verified(&existing.user_id, true, true)?;
            let updated =
                self.db
                    .get_contact(&existing.user_id)?
                    .ok_or(RelayError::UnknownPeer {
                        peer_id: existing.user_id,
                    })?;
            let sys = Message {
                id: format!("sysver:{}", uuid::Uuid::new_v4()),
                chat_id: updated.direct_chat_id.clone(),
                sender_id: updated.user_id.clone(),
                sender_name: updated.nickname.clone(),
                kind: MessageKind::System,
                text: "Ключ безопасности подтверждён повторно по QR".into(),
                media: None,
                reply_to_id: None,
                status: MessageStatus::Received,
                is_outgoing: false,
                timestamp_ms: now_ms(),
                delivered_at_ms: None,
                packet_id: None,
                ttl_after_read_sec: None,
                delete_at_ms: None,
            };
            if self.db.insert_message(&sys, None)? {
                if let Some(stored) = self.db.get_message(&sys.id)? {
                    self.event_queue.lock().messages.push(stored);
                }
            }
            return Ok(updated);
        }

        if !confirm_key_change {
            return Err(RelayError::invalid(
                "ключ контакта изменился — требуется явное подтверждение замены",
            ));
        }

        let new_chat_id = direct_chat_id(&me.user_id(), &new_user_id);
        let (old_chat_id, new_chat_id) = self.db.migrate_contact_key(
            &existing.user_id,
            &new_user_id,
            &scanned.nickname,
            &scanned.ed25519_public_key,
            &scanned.x25519_public_key,
            scanned.revocation_public_key.as_ref(),
            &new_chat_id,
            existing.rotation_seq.saturating_add(1),
            true,
            false,
            false,
        )?;
        self.sessions.lock().remove(&existing.user_id);
        self.pending_handshakes.lock().remove(&existing.user_id);
        self.noise_recovery_at.lock().remove(&existing.user_id);

        let updated = self
            .db
            .get_contact(&new_user_id)?
            .ok_or(RelayError::UnknownPeer {
                peer_id: new_user_id.clone(),
            })?;
        self.start_noise_session(&updated)?;

        let sys = Message {
            id: format!("sysqrchg:{}", uuid::Uuid::new_v4()),
            chat_id: new_chat_id.clone(),
            sender_id: new_user_id,
            sender_name: updated.nickname.clone(),
            kind: MessageKind::System,
            text: format!(
                "Ключ собеседника обновлён и подтверждён по QR ({})",
                crypto::fingerprint(&scanned.ed25519_public_key)
            ),
            media: None,
            reply_to_id: None,
            status: MessageStatus::Received,
            is_outgoing: false,
            timestamp_ms: now_ms(),
            delivered_at_ms: None,
            packet_id: None,
            ttl_after_read_sec: None,
            delete_at_ms: None,
        };
        if self.db.insert_message(&sys, None)? {
            if let Some(stored) = self.db.get_message(&sys.id)? {
                self.event_queue.lock().messages.push(stored);
            }
        }
        if old_chat_id != new_chat_id {
            self.event_queue.lock().migrated_chats.push(ChatMigration {
                old_chat_id,
                new_chat_id,
            });
        }
        Ok(updated)
    }

    pub fn clear_relay_pool(&self) -> Result<()> {
        self.db.clear_relay_pool()
    }

    /// Verify a scanned QR identity (< 4 KiB) and persist it as a trusted
    /// contact. The returned contact already has a durable direct chat.
    pub fn add_contact_from_qr(&self, qr_payload: String) -> Result<Contact> {
        let me = self.require_identity()?;
        let scanned = parse_qr_payload(&qr_payload)?;
        if scanned.ed25519_public_key == me.ed25519_public() {
            return Err(RelayError::invalid("cannot add your own identity"));
        }
        let user_id = hex::encode(scanned.ed25519_public_key);
        if let Some(rev_pub) = scanned.revocation_public_key {
            if let Some(existing) = self.db.find_contact_by_revocation_key(&rev_pub)? {
                if existing.user_id != user_id {
                    return self.verify_contact_qr(existing.user_id, qr_payload, true);
                }
            }
        }
        let direct = direct_chat_id(&me.user_id(), &user_id);
        let contact = Contact {
            id: user_id.clone(),
            nickname: scanned.nickname,
            user_id,
            ed25519_public_key: scanned.ed25519_public_key.to_vec(),
            x25519_public_key: scanned.x25519_public_key.to_vec(),
            revocation_public_key: scanned.revocation_public_key.map(|k| k.to_vec()),
            direct_chat_id: direct,
            verified: true,
            key_changed_warning: false,
            revoked: false,
            rotation_seq: 0,
            added_at_ms: now_ms(),
            last_seen_ms: None,
            capabilities: scanned.capabilities,
        };
        self.db.upsert_contact(&contact)?;
        self.start_noise_session(&contact)?;
        Ok(contact)
    }

    pub fn get_peer_reputations(&self) -> Result<Vec<PeerReputationInfo>> {
        self.db.list_peer_reputations()
    }

    pub fn list_contacts(&self) -> Result<Vec<Contact>> {
        self.db.list_contacts()
    }
}
