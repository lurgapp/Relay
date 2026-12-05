use std::sync::atomic::Ordering;
use std::sync::Arc;

use crate::error::Result;
use crate::group::decode_group_id_hex;
use crate::identity::{
    direct_chat_id, normalize_nickname, parse_revocation_bundle, sign_revocation_cert, Identity,
};
use crate::models::{
    now_ms, ChatMigration, Contact, EngineEvents, EnvelopeBody, GroupMessageContent, IdentityInfo,
    Message, MessageKind, MessageStatus, WireKind, OUTBOX_PRIORITY_ACK,
};

use super::RelayEngine;

#[uniffi::export]
impl RelayEngine {
    /// Idempotent bootstrap. Existing identities are never silently replaced:
    /// deleting an identity would break every existing conversation.
    pub fn init_identity(&self, nickname: String) -> Result<IdentityInfo> {
        if let Some(identity) = self.identity.read().as_ref() {
            return Ok(identity.info());
        }
        let nickname = normalize_nickname(&nickname)?;
        let mut guard = self.identity.write();
        if let Some(identity) = guard.as_ref() {
            return Ok(identity.info());
        }
        let identity = Arc::new(Identity::generate(&nickname)?);
        self.db.save_identity(&identity)?;
        *guard = Some(identity.clone());
        Ok(identity.info())
    }

    pub fn update_nickname(&self, nickname: String) -> Result<IdentityInfo> {
        let nickname = normalize_nickname(&nickname)?;
        let current = self.require_identity()?;
        let ed_sec = current.secret_ed25519()?;
        let x_sec = current.secret_x25519()?;
        let rev_sec = current.secret_revocation()?;
        let replacement = Identity::from_all_secret_parts(
            nickname,
            current.created_at_ms,
            current.rotation_seq,
            &ed_sec,
            &x_sec,
            Some(current.revocation_public()),
            rev_sec.as_deref(),
        )?;
        self.db.save_identity(&replacement)?;
        let info = replacement.info();
        *self.identity.write() = Some(Arc::new(replacement));
        Ok(info)
    }

    pub fn get_identity(&self) -> Result<Option<IdentityInfo>> {
        Ok(self.identity.read().as_ref().map(|i| i.info()))
    }

    pub fn qr_payload(&self) -> Result<String> {
        Ok(self
            .require_identity()?
            .qr_payload_with_capabilities(self.local_capabilities()))
    }

    pub fn fingerprint(&self) -> Result<String> {
        Ok(self.require_identity()?.fingerprint())
    }

    pub fn export_revocation_key(&self) -> Result<String> {
        self.require_identity()?.export_revocation_bundle()
    }

    pub fn set_relay_enabled(&self, enabled: bool) {
        self.relay_enabled.store(enabled, Ordering::Relaxed);
    }

    pub fn set_ack_enabled(&self, enabled: bool) {
        self.ack_enabled.store(enabled, Ordering::Relaxed);
    }

    pub fn set_broadcast_visible(&self, visible: bool) {
        self.broadcast_visible.store(visible, Ordering::Relaxed);
    }

    /// Fast one-tap key rotation with Cross-Signing (`KeyRotationCert`).
    /// Preserves all existing contacts, trust (`verified`), direct chats, and groups.
    pub fn rotate_identity(&self, nickname: Option<String>) -> Result<IdentityInfo> {
        let current = self.require_identity()?;
        let old_user_id = current.user_id();
        let (new_identity, cert) = current.rotate(nickname.as_deref())?;
        let new_identity = Arc::new(new_identity);

        self.db.save_rotation_cert(&cert)?;
        self.db.save_identity(&new_identity)?;
        let migrations = self.db.migrate_local_identity_in_chats(
            &old_user_id,
            &new_identity.user_id(),
            &new_identity.nickname,
            &new_identity.ed25519_public(),
            &new_identity.x25519_public(),
        )?;

        let info = new_identity.info();
        *self.identity.write() = Some(new_identity.clone());
        self.sessions.lock().clear();
        self.pending_handshakes.lock().clear();
        self.noise_recovery_at.lock().clear();

        let contacts = self.db.list_contacts()?;
        for contact in &contacts {
            let new_chat_id = direct_chat_id(&new_identity.user_id(), &contact.user_id);
            self.pending_key_rotations
                .lock()
                .insert(contact.user_id.clone());
            let _ = self.start_noise_session(contact);
            if self.db.chat_kind(&new_chat_id).is_ok() {
                let sys = Message {
                    id: format!("sysrot:{}:{}", cert.seq, contact.user_id),
                    chat_id: new_chat_id,
                    sender_id: new_identity.user_id(),
                    sender_name: new_identity.nickname.clone(),
                    kind: MessageKind::System,
                    text: format!(
                        "Ключи шифрования обновлены (#{}) · сертификат Cross-Signing отправлен",
                        cert.seq
                    ),
                    media: None,
                    reply_to_id: None,
                    status: MessageStatus::Received,
                    is_outgoing: false,
                    timestamp_ms: cert.rotated_at_ms,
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
            }
        }

        for group_id in self.db.list_group_ids()? {
            if let Ok(group_id_bytes) = decode_group_id_hex(&group_id) {
                if let Ok(Some((key, _))) = self.db.group_key(&group_id) {
                    let msg_id = format!("grot:{}:{}", cert.seq, uuid::Uuid::new_v4());
                    let _ = self.queue_group_message_content(
                        &group_id,
                        group_id_bytes,
                        &key,
                        &msg_id,
                        cert.rotated_at_ms,
                        None,
                        None,
                        GroupMessageContent::KeyRotation { cert: cert.clone() },
                        OUTBOX_PRIORITY_ACK,
                        Some(&msg_id),
                    );
                }
                let _ = self.rotate_group_keys_internal(&group_id, "ротация ключей участника");
            }
        }

        if !migrations.is_empty() {
            let mut eq = self.event_queue.lock();
            for (old_chat_id, new_chat_id) in migrations {
                eq.migrated_chats.push(ChatMigration {
                    old_chat_id,
                    new_chat_id,
                });
            }
        }
        Ok(info)
    }

    /// Backwards-compatible entry point used by the quick Settings button:
    /// rotates keys instantaneously with Cross-Signing instead of breaking chats.
    pub fn regenerate_identity(&self, nickname: String) -> Result<IdentityInfo> {
        let nickname = normalize_nickname(&nickname)?;
        if self.identity.read().is_some() {
            return self.rotate_identity(Some(nickname));
        }
        let identity = Arc::new(Identity::generate(&nickname)?);
        self.db.save_identity(&identity)?;
        let info = identity.info();
        *self.identity.write() = Some(identity);
        self.sessions.lock().clear();
        self.pending_handshakes.lock().clear();
        self.noise_recovery_at.lock().clear();
        Ok(info)
    }

    /// Emergency key revocation using an offline Revocation Key bundle.
    /// Generates a brand-new identity (or uses current), broadcasts a signed
    /// `KeyRevocationCert` across the mesh, and marks old keys compromised.
    pub fn revoke_identity_with_key(
        &self,
        revocation_bundle: String,
        reason: String,
    ) -> Result<IdentityInfo> {
        let parsed = parse_revocation_bundle(&revocation_bundle)?;
        let current = self.identity.read().clone();
        let nickname = current
            .as_ref()
            .map(|i| i.nickname.clone())
            .unwrap_or_else(|| "Relay".to_string());

        let new_identity = Arc::new(Identity::generate(&nickname)?);
        let old_user_id = hex::encode(parsed.identity_ed25519);

        let cert = sign_revocation_cert(
            parsed.identity_ed25519,
            &parsed.revocation_secret,
            Some(new_identity.ed25519_public()),
            Some(new_identity.x25519_public()),
            if reason.trim().is_empty() {
                "Экстренный отзыв ключа (компрометация устройства)"
            } else {
                &reason
            },
        )?;

        if let Some(cur) = current {
            if cur.ed25519_public() == parsed.identity_ed25519 {
                let migrations = self.db.migrate_local_identity_in_chats(
                    &old_user_id,
                    &new_identity.user_id(),
                    &new_identity.nickname,
                    &new_identity.ed25519_public(),
                    &new_identity.x25519_public(),
                )?;
                let mut eq = self.event_queue.lock();
                for (old_chat_id, new_chat_id) in migrations {
                    eq.migrated_chats.push(ChatMigration {
                        old_chat_id,
                        new_chat_id,
                    });
                }
            }
        }
        self.db.save_identity(&new_identity)?;
        let info = new_identity.info();
        *self.identity.write() = Some(new_identity.clone());
        self.sessions.lock().clear();
        self.pending_handshakes.lock().clear();
        self.noise_recovery_at.lock().clear();

        // Broadcast signed revocation certificate to mesh + direct contacts.
        let bcast_id = format!("revoke:{}", uuid::Uuid::new_v4());
        let bcast_pkt = self.build_revocation_broadcast(&bcast_id, cert.clone())?;
        let bcast_bytes = bcast_pkt.encode()?;
        self.db.enqueue_packet(
            &bcast_pkt.header.packet_id,
            "*",
            &bcast_bytes,
            WireKind::KeyRevocation.as_str(),
            OUTBOX_PRIORITY_ACK,
            Some(&bcast_id),
        )?;

        for contact in self.db.list_contacts()? {
            self.pending_key_revocations
                .lock()
                .insert(contact.user_id.clone(), cert.clone());
            let _ = self.start_noise_session(&contact);
        }

        for group_id in self.db.list_group_ids()? {
            if let Ok(group_id_bytes) = decode_group_id_hex(&group_id) {
                if let Ok(Some((key, _))) = self.db.group_key(&group_id) {
                    let msg_id = format!("grevoke:{}", uuid::Uuid::new_v4());
                    let _ = self.queue_group_message_content(
                        &group_id,
                        group_id_bytes,
                        &key,
                        &msg_id,
                        cert.revoked_at_ms,
                        None,
                        None,
                        GroupMessageContent::KeyRevocation { cert: cert.clone() },
                        OUTBOX_PRIORITY_ACK,
                        Some(&msg_id),
                    );
                }
            }
        }
        Ok(info)
    }

    pub fn panic_wipe(&self) -> Result<()> {
        self.db.wipe_all()?;
        self.seal_session();
        self.noise_recovery_at.lock().clear();
        self.fragments.lock().clear();
        self.pending_frames.lock().clear();
        self.spray_history.lock().clear();
        self.inbound_timestamps.lock().clear();
        self.last_group_presence_at.lock().clear();
        self.bloom.lock().clear();
        self.pending_key_rotations.lock().clear();
        self.pending_key_revocations.lock().clear();
        *self.event_queue.lock() = EngineEvents::default();
        Ok(())
    }
}

impl RelayEngine {
    pub(super) fn flush_post_handshake_control(&self, peer_id: &str, contact: &Contact) {
        if self.pending_key_rotations.lock().remove(peer_id) {
            if let Ok(chain) = self.db.list_rotation_certs() {
                if let Some(cert) = chain.last().cloned() {
                    if let Ok(me) = self.require_identity() {
                        let chat_id = direct_chat_id(&me.user_id(), peer_id);
                        let msg_id = format!("rot:{}:{}", cert.seq, uuid::Uuid::new_v4());
                        let _ = self.queue_direct_envelope(
                            contact,
                            &chat_id,
                            &msg_id,
                            cert.rotated_at_ms,
                            WireKind::KeyRotation,
                            EnvelopeBody::KeyRotation { cert, chain },
                            7,
                            false,
                        );
                    }
                }
            }
        }
        if let Some(cert) = self.pending_key_revocations.lock().remove(peer_id) {
            let msg_id = format!("revoke:{}:{}", contact.user_id, uuid::Uuid::new_v4());
            let _ = self.queue_direct_envelope(
                contact,
                &contact.direct_chat_id,
                &msg_id,
                now_ms(),
                WireKind::KeyRevocation,
                EnvelopeBody::KeyRevocation { cert },
                7,
                false,
            );
        }
    }
}
