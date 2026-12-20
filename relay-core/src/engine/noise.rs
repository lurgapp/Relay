use snow::HandshakeState;

use crate::codec::wire_codec::{decode_noise_handshake_payload, encode_noise_handshake_payload};
use crate::crypto;
use crate::error::{RelayError, Result};
use crate::identity::Identity;
use crate::models::{
    now_ms, Contact, EngineEvents, Envelope, EnvelopeBody, MeshPacket, MessageKind, MessageStatus,
    PeerObservation, WireKind, CURRENT_WIRE_VERSION, LEGACY_V1_CAPABILITIES, OUTBOX_PRIORITY_ACK,
    PROTOCOL_VERSION,
};

use super::{NoiseSession, RelayEngine, NOISE_RECOVERY_COOLDOWN_SECS};

pub(super) enum HandshakeStateHolder {
    Initiator(HandshakeState),
    Responder(HandshakeState),
}

pub(super) struct PendingHandshake {
    pub(super) state: HandshakeStateHolder,
}

impl RelayEngine {
    pub(super) fn has_noise_transport(&self, peer_id: &str) -> bool {
        self.sessions
            .lock()
            .get(peer_id)
            .is_some_and(|s| s.transport.is_some())
    }

    pub(super) fn noise_encrypt(
        &self,
        peer_id: &str,
        nonce: &[u8; 12],
        plaintext: &[u8],
    ) -> Result<Vec<u8>> {
        let sessions = self.sessions.lock();
        let session = sessions
            .get(peer_id)
            .ok_or_else(|| RelayError::SessionMissing {
                peer_id: peer_id.to_string(),
            })?;
        let transport = session
            .transport
            .as_ref()
            .ok_or_else(|| RelayError::SessionMissing {
                peer_id: peer_id.to_string(),
            })?;
        let n = u64::from_le_bytes(nonce[..8].try_into().expect("8-byte nonce prefix"));
        let mut out = vec![0u8; plaintext.len() + 64];
        let len = transport
            .write_message(n, plaintext, &mut out)
            .map_err(|_| RelayError::crypto("Noise transport encryption failed"))?;
        out.truncate(len);
        Ok(out)
    }

    pub(super) fn noise_decrypt(
        &self,
        peer_id: &str,
        nonce: &[u8; 12],
        ciphertext: &[u8],
    ) -> Result<Vec<u8>> {
        let sessions = self.sessions.lock();
        let session = sessions
            .get(peer_id)
            .ok_or_else(|| RelayError::SessionMissing {
                peer_id: peer_id.to_string(),
            })?;
        let transport = session
            .transport
            .as_ref()
            .ok_or_else(|| RelayError::SessionMissing {
                peer_id: peer_id.to_string(),
            })?;
        let n = u64::from_le_bytes(nonce[..8].try_into().expect("8-byte nonce prefix"));
        let mut out = vec![0u8; ciphertext.len() + 64];
        let len = transport
            .read_message(n, ciphertext, &mut out)
            .map_err(|_| RelayError::crypto("Noise transport authentication failed"))?;
        out.truncate(len);
        Ok(out)
    }

    pub(super) fn recover_noise_session(&self, packet: &MeshPacket) {
        let peer_id = &packet.header.sender_id;
        if self.pending_handshakes.lock().contains_key(peer_id) {
            return;
        }
        self.sessions.lock().remove(peer_id);
        let should_restart = {
            let mut guard = self.noise_recovery_at.lock();
            let now = std::time::Instant::now();
            match guard.get(peer_id) {
                Some(last)
                    if now.duration_since(*last).as_secs() < NOISE_RECOVERY_COOLDOWN_SECS =>
                {
                    false
                }
                _ => {
                    guard.insert(peer_id.clone(), now);
                    true
                }
            }
        };
        if !should_restart {
            return;
        }
        if let Ok(contact) = self.ensure_incoming_contact(packet, "") {
            let _ = self.start_noise_session(&contact);
        }
    }

    pub(super) fn start_noise_session(&self, contact: &Contact) -> Result<()> {
        if self.sessions.lock().contains_key(&contact.user_id) {
            return Ok(());
        }
        let me = self.require_identity()?;
        let params: snow::params::NoiseParams = crypto::NOISE_PARAMS
            .parse()
            .map_err(|_| RelayError::crypto("invalid Noise parameters"))?;
        let local_x = me.secret_x25519()?;
        let mut handshake = snow::Builder::new(params)
            .local_private_key(&*local_x)
            .build_initiator()
            .map_err(|_| RelayError::crypto("could not initialize Noise_XX initiator"))?;
        drop(local_x);
        let mut message = vec![0u8; 4096];
        let len = handshake
            .write_message(&[], &mut message)
            .map_err(|_| RelayError::crypto("could not write Noise handshake 1"))?;
        message.truncate(len);
        let packet = self.build_direct_packet(
            &me,
            contact,
            Envelope {
                version: PROTOCOL_VERSION,
                sender_id: me.user_id(),
                sender_name: me.nickname.clone(),
                message_id: format!("noise:{}:1", uuid::Uuid::new_v4()),
                chat_id: contact.direct_chat_id.clone(),
                timestamp_ms: now_ms(),
                body: EnvelopeBody::Noise {
                    step: 1,
                    data: message,
                },
            },
            WireKind::NoiseHandshake,
            7,
            true,
        )?;
        let bytes = packet.encode()?;
        self.db.enqueue_packet(
            &packet.header.packet_id,
            &contact.user_id,
            &bytes,
            WireKind::NoiseHandshake.as_str(),
            OUTBOX_PRIORITY_ACK,
            None,
        )?;
        // Keep the initiator HandshakeState needed for message 2. The
        // transport slot is populated when message 2 is processed.
        self.pending_handshakes.lock().insert(
            contact.user_id.clone(),
            PendingHandshake {
                state: HandshakeStateHolder::Initiator(handshake),
            },
        );
        Ok(())
    }

    pub(super) fn reencrypt_pending_direct_texts(&self, contact: &Contact) -> Result<()> {
        let pending = self.db.pending_text_outbox_for_peer(&contact.user_id)?;
        for (old_packet_id, message_id) in pending {
            let Some(msg) = self.db.get_message(&message_id)? else {
                continue;
            };
            if !msg.is_outgoing
                || msg.status == MessageStatus::Delivered
                || msg.kind != MessageKind::Text
            {
                continue;
            }
            self.db.delete_outbox_packet(&old_packet_id)?;
            self.pending_frames
                .lock()
                .retain(|item| item.stored.packet_id != old_packet_id);
            let new_packet_id = self.queue_direct_envelope(
                contact,
                &msg.chat_id,
                &msg.id,
                msg.timestamp_ms,
                WireKind::Text,
                EnvelopeBody::Text {
                    text: msg.text,
                    reply_to: msg.reply_to_id,
                    ttl_after_read_sec: msg.ttl_after_read_sec,
                },
                7,
                false,
            )?;
            self.db
                .set_message_packet_id(&msg.id, &hex::encode(new_packet_id))?;
        }
        Ok(())
    }

    pub(super) fn handle_noise(
        &self,
        packet: &MeshPacket,
        envelope: &Envelope,
        step: u8,
        data: &[u8],
    ) -> Result<EngineEvents> {
        if data.len() > 8192 {
            return Err(RelayError::protocol("Noise message is too large"));
        }
        if data.is_empty() {
            return Err(RelayError::protocol("empty Noise handshake message"));
        }
        let peer_id = envelope.sender_id.clone();
        let contact = self.ensure_incoming_contact(packet, &envelope.sender_name)?;
        let me = self.require_identity()?;
        let mut events = EngineEvents::default();
        match step {
            1 => self.handle_noise_step1(&me, &contact, &peer_id, data)?,
            2 => self.handle_noise_step2(&me, &contact, &peer_id, data, &mut events)?,
            3 => {
                self.handle_noise_step3(&contact, peer_id, &envelope.message_id, data, &mut events)?
            }
            _ => return Err(RelayError::protocol("unknown Noise handshake step")),
        }
        Ok(events)
    }

    fn handle_noise_step1(
        &self,
        me: &Identity,
        contact: &Contact,
        peer_id: &str,
        data: &[u8],
    ) -> Result<()> {
        {
            let pending = self.pending_handshakes.lock();
            if let Some(existing) = pending.get(peer_id) {
                if matches!(existing.state, HandshakeStateHolder::Initiator(_))
                    && me.user_id().as_str() < peer_id
                {
                    return Ok(());
                }
            }
        }
        self.sessions.lock().remove(peer_id);
        let params: snow::params::NoiseParams = crypto::NOISE_PARAMS
            .parse()
            .map_err(|_| RelayError::crypto("invalid Noise parameters"))?;
        let local_x = me.secret_x25519()?;
        let mut handshake = snow::Builder::new(params)
            .local_private_key(&*local_x)
            .build_responder()
            .map_err(|_| RelayError::crypto("could not initialize Noise_XX responder"))?;
        drop(local_x);
        let mut payload = vec![0u8; 8192];
        handshake
            .read_message(data, &mut payload)
            .map_err(|_| RelayError::crypto("Noise handshake 1 authentication failed"))?;
        let hs_payload =
            encode_noise_handshake_payload(CURRENT_WIRE_VERSION, self.local_capabilities());
        let mut reply = vec![0u8; 8192];
        let len = handshake
            .write_message(&hs_payload, &mut reply)
            .map_err(|_| RelayError::crypto("could not write Noise handshake 2"))?;
        reply.truncate(len);
        self.pending_handshakes.lock().insert(
            peer_id.to_string(),
            PendingHandshake {
                state: HandshakeStateHolder::Responder(handshake),
            },
        );
        self.enqueue_noise_message(me, contact, peer_id, 2, reply)
    }

    fn handle_noise_step2(
        &self,
        me: &Identity,
        contact: &Contact,
        peer_id: &str,
        data: &[u8],
        events: &mut EngineEvents,
    ) -> Result<()> {
        let mut pending = self.pending_handshakes.lock();
        let entry = pending
            .remove(peer_id)
            .ok_or_else(|| RelayError::protocol("unexpected Noise handshake 2"))?;
        let HandshakeStateHolder::Initiator(mut handshake) = entry.state else {
            pending.insert(peer_id.to_string(), entry);
            return Err(RelayError::protocol("Noise role mismatch at step 2"));
        };
        let mut payload = vec![0u8; 8192];
        let payload_len = match handshake.read_message(data, &mut payload) {
            Ok(len) => len,
            Err(_) => {
                // Keep active initiator state so stale/replayed step-2 frames cannot abort it.
                pending.insert(
                    peer_id.to_string(),
                    PendingHandshake {
                        state: HandshakeStateHolder::Initiator(handshake),
                    },
                );
                return Err(RelayError::crypto("Noise handshake 2 authentication failed"));
            }
        };
        let peer_caps = if payload_len == 0 {
            LEGACY_V1_CAPABILITIES
        } else {
            decode_noise_handshake_payload(&payload[..payload_len])
                .map(|(_, caps)| caps)
                .unwrap_or(LEGACY_V1_CAPABILITIES)
        };
        let hs_payload =
            encode_noise_handshake_payload(CURRENT_WIRE_VERSION, self.local_capabilities());
        let mut reply = vec![0u8; 8192];
        let len = handshake
            .write_message(&hs_payload, &mut reply)
            .map_err(|_| RelayError::crypto("could not write Noise handshake 3"))?;
        reply.truncate(len);
        let transport = handshake
            .into_stateless_transport_mode()
            .map_err(|_| RelayError::crypto("could not enter Noise transport mode"))?;
        drop(pending);
        let _ = self.db.set_contact_capabilities(peer_id, peer_caps);
        let mut updated_contact = contact.clone();
        updated_contact.capabilities = peer_caps;
        self.sessions.lock().insert(
            peer_id.to_string(),
            NoiseSession {
                transport: Some(transport),
            },
        );
        let _ = self.db.clear_noise_outbox(peer_id);
        if let Err(error) = self.reencrypt_pending_direct_texts(&updated_contact) {
            events.warn(format!("could not re-encrypt queued texts: {error}"));
        }
        self.enqueue_noise_message(me, &updated_contact, peer_id, 3, reply)?;
        self.flush_post_handshake_control(peer_id, &updated_contact);
        events.peers.push(PeerObservation {
            peer_id: peer_id.to_string(),
            nickname: updated_contact.nickname.clone(),
            rssi_dbm: 0,
            last_seen_ms: now_ms(),
        });
        events.warn("Noise_XX session established");
        Ok(())
    }

    fn handle_noise_step3(
        &self,
        contact: &Contact,
        peer_id: String,
        message_id: &str,
        data: &[u8],
        events: &mut EngineEvents,
    ) -> Result<()> {
        let mut pending = self.pending_handshakes.lock();
        let entry = pending
            .remove(&peer_id)
            .ok_or_else(|| RelayError::protocol("unexpected Noise handshake 3"))?;
        let HandshakeStateHolder::Responder(mut handshake) = entry.state else {
            pending.insert(peer_id.clone(), entry);
            return Err(RelayError::protocol("Noise role mismatch at step 3"));
        };
        let mut payload = vec![0u8; 8192];
        let payload_len = match handshake.read_message(data, &mut payload) {
            Ok(len) => len,
            Err(_) => {
                pending.insert(
                    peer_id,
                    PendingHandshake {
                        state: HandshakeStateHolder::Responder(handshake),
                    },
                );
                return Err(RelayError::crypto("Noise handshake 3 authentication failed"));
            }
        };
        let peer_caps = if payload_len == 0 {
            LEGACY_V1_CAPABILITIES
        } else {
            decode_noise_handshake_payload(&payload[..payload_len])
                .map(|(_, caps)| caps)
                .unwrap_or(LEGACY_V1_CAPABILITIES)
        };
        let transport = handshake
            .into_stateless_transport_mode()
            .map_err(|_| RelayError::crypto("could not enter Noise transport mode"))?;
        drop(pending);
        let _ = self.db.set_contact_capabilities(&peer_id, peer_caps);
        let mut updated_contact = contact.clone();
        updated_contact.capabilities = peer_caps;
        self.sessions.lock().insert(
            peer_id.clone(),
            NoiseSession {
                transport: Some(transport),
            },
        );
        let _ = self.db.clear_noise_outbox(&peer_id);
        if let Err(error) = self.reencrypt_pending_direct_texts(&updated_contact) {
            events.warn(format!("could not re-encrypt queued texts: {error}"));
        }
        // Both sides are now in Noise TransportState, so this ACK is encrypted
        // with Noise (never Bootstrap).
        if let Err(error) = self.send_ack(
            &updated_contact,
            &updated_contact.direct_chat_id,
            message_id,
        ) {
            events.warn(format!("could not ACK Noise handshake 3: {error}"));
        }
        self.flush_post_handshake_control(&peer_id, &updated_contact);
        events.peers.push(PeerObservation {
            peer_id,
            nickname: updated_contact.nickname.clone(),
            rssi_dbm: 0,
            last_seen_ms: now_ms(),
        });
        events.warn("Noise_XX session established");
        Ok(())
    }

    fn enqueue_noise_message(
        &self,
        me: &Identity,
        contact: &Contact,
        peer_id: &str,
        step: u8,
        data: Vec<u8>,
    ) -> Result<()> {
        let _ = peer_id;
        let packet = self.build_direct_packet(
            me,
            contact,
            Envelope {
                version: PROTOCOL_VERSION,
                sender_id: me.user_id(),
                sender_name: me.nickname.clone(),
                message_id: format!("noise:{}:{step}", uuid::Uuid::new_v4()),
                chat_id: contact.direct_chat_id.clone(),
                timestamp_ms: now_ms(),
                body: EnvelopeBody::Noise { step, data },
            },
            WireKind::NoiseHandshake,
            7,
            true,
        )?;
        let bytes = packet.encode()?;
        self.db.enqueue_packet(
            &packet.header.packet_id,
            &contact.user_id,
            &bytes,
            WireKind::NoiseHandshake.as_str(),
            OUTBOX_PRIORITY_ACK,
            None,
        )?;
        Ok(())
    }
}
