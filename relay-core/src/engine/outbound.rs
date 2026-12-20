use std::collections::HashSet;
use std::sync::atomic::Ordering;

use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::Zeroizing;

use crate::crypto::{self, derive_bootstrap_key, routing_tag, JITTER_MAX_MS, JITTER_MIN_MS};
use crate::db::{RelayPacketMeta, StoredPacket};
use crate::error::{RelayError, Result};
use crate::identity::Identity;
use crate::models::{
    new_packet_id, now_ms, Contact, CryptoMode, DecodedWirePacket, DeliveryReceipt, Envelope,
    EnvelopeBody, FutureTransitPacket, KeyRevocationCert, MeshPacket, MessageStatus, PacketHeader,
    WireKind, BROADCAST_CHAT_ID, BROADCAST_TAG, CURRENT_WIRE_VERSION, OUTBOX_PRIORITY_CHUNK,
    PROTOCOL_VERSION,
};

use super::{
    PendingWirePacket, RelayEngine, MAX_RELAY_TTL, OUTBOX_RETRY_MS, RELAY_RETENTION_MS, SPRAY_K,
};

impl RelayEngine {
    /// Select up to `SPRAY_K` (3) distinct independent neighbors sorted by
    /// descending Peer Reputation score, avoiding peers that already got this packet.
    pub(super) fn select_spray_targets(
        &self,
        packet_id: &[u8; 16],
        connected_peers: &[String],
        is_retransmit: bool,
    ) -> Vec<String> {
        if connected_peers.is_empty() {
            return Vec::new();
        }
        let mut history = self.spray_history.lock();
        if history.len() > 4096 {
            history.clear();
        }
        if is_retransmit {
            if let Some(prev) = history.remove(packet_id) {
                for p in prev {
                    let _ = self.db.record_peer_drop(&p);
                }
            }
        }
        let already = history.entry(*packet_id).or_default();
        if already.len() >= SPRAY_K {
            return Vec::new();
        }
        let mut candidates: Vec<(String, f64)> = connected_peers
            .iter()
            .filter(|p| !p.is_empty() && !already.contains(*p))
            .map(|p| (p.clone(), self.db.peer_score(p).unwrap_or(0.6)))
            .collect();
        candidates.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        let need = SPRAY_K.saturating_sub(already.len());
        let selected: Vec<String> = candidates.into_iter().take(need).map(|(p, _)| p).collect();
        for p in &selected {
            already.insert(p.clone());
            let _ = self.db.record_peer_forward(p);
        }
        selected
    }

    pub(super) fn store_relay(
        &self,
        packet: &MeshPacket,
        ttl: u8,
        link_peer_id: &str,
    ) -> Result<()> {
        if !self.relay_enabled.load(Ordering::Relaxed) {
            return Ok(());
        }
        let mut relayed = packet.clone();
        relayed.ttl = ttl;
        let bytes = relayed.encode()?;
        let expires = packet
            .header
            .expires_at_ms
            .min(now_ms() + RELAY_RETENTION_MS);
        let pow_bits = crypto::count_leading_zero_bits(&crypto::packet_pow_hash(packet));
        self.db.store_relay_packet(RelayPacketMeta {
            packet_id: &packet.header.packet_id,
            bytes: &bytes,
            kind: packet.header.kind.as_str(),
            ttl,
            sender_ed25519: &packet.header.sender_ed25519,
            routing_tag: &packet.header.recipient_tag,
            pow_bits,
            link_peer_id,
            quota_bytes: crate::db::RELAY_POOL_QUOTA_BYTES,
            expires_at_ms: expires,
        })?;
        Ok(())
    }

    pub(super) fn store_future_relay(
        &self,
        packet: &FutureTransitPacket,
        ttl: u8,
        link_peer_id: &str,
    ) -> Result<()> {
        if !self.relay_enabled.load(Ordering::Relaxed) {
            return Ok(());
        }
        let expires = packet.expires_at_ms.min(now_ms() + RELAY_RETENTION_MS);
        self.db.store_relay_packet(RelayPacketMeta {
            packet_id: &packet.packet_id,
            bytes: &packet.raw_bytes,
            kind: &packet.kind_label,
            ttl,
            sender_ed25519: &packet.sender_ed25519,
            routing_tag: &packet.recipient_tag,
            pow_bits: 0,
            link_peer_id,
            quota_bytes: crate::db::RELAY_POOL_QUOTA_BYTES,
            expires_at_ms: expires,
        })?;
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn queue_direct_envelope(
        &self,
        recipient: &Contact,
        chat_id: &str,
        message_id: &str,
        timestamp_ms: i64,
        kind: WireKind,
        body: EnvelopeBody,
        ttl: u8,
        force_bootstrap: bool,
    ) -> Result<[u8; 16]> {
        let me = self.require_identity()?;
        let envelope = Envelope {
            version: PROTOCOL_VERSION,
            sender_id: me.user_id(),
            sender_name: me.nickname.clone(),
            message_id: message_id.to_string(),
            chat_id: chat_id.to_string(),
            timestamp_ms,
            body,
        };
        let packet = self.build_direct_packet(
            &me,
            recipient,
            envelope,
            kind,
            ttl.min(MAX_RELAY_TTL),
            force_bootstrap,
        )?;
        let bytes = packet.encode()?;
        self.db.enqueue_packet(
            &packet.header.packet_id,
            &recipient.user_id,
            &bytes,
            kind.as_str(),
            kind.priority(),
            Some(message_id),
        )?;
        Ok(packet.header.packet_id)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn build_direct_envelope_bytes(
        &self,
        recipient: &Contact,
        chat_id: &str,
        message_id: &str,
        timestamp_ms: i64,
        kind: WireKind,
        body: EnvelopeBody,
        ttl: u8,
        force_bootstrap: bool,
    ) -> Result<([u8; 16], Vec<u8>)> {
        let me = self.require_identity()?;
        let envelope = Envelope {
            version: PROTOCOL_VERSION,
            sender_id: me.user_id(),
            sender_name: me.nickname.clone(),
            message_id: message_id.to_string(),
            chat_id: chat_id.to_string(),
            timestamp_ms,
            body,
        };
        let packet = self.build_direct_packet(
            &me,
            recipient,
            envelope,
            kind,
            ttl.min(MAX_RELAY_TTL),
            force_bootstrap,
        )?;
        let bytes = packet.encode()?;
        Ok((packet.header.packet_id, bytes))
    }

    pub(super) fn refill_outbound(&self, mtu: u32, connected_peers: &[String]) -> Result<()> {
        let now = now_ms();
        let stored = self.db.next_outbox(now, 64, OUTBOX_RETRY_MS)?;
        let mut marked_messages = HashSet::new();
        {
            let mut pending = self.pending_frames.lock();
            for packet in stored {
                let wire = match MeshPacket::decode(&packet.bytes) {
                    Ok(w) => w,
                    Err(_) => {
                        self.db.delete_outbox_packet(&packet.packet_id)?;
                        continue;
                    }
                };
                if packet.peer_id != "*" && packet.kind != "NOISE" {
                    if wire.header.crypto == CryptoMode::Bootstrap {
                        self.db.delete_outbox_packet(&packet.packet_id)?;
                        continue;
                    }
                    if wire.header.crypto == CryptoMode::Noise
                        && !self.has_noise_transport(&packet.peer_id)
                    {
                        continue;
                    }
                }
                let delete_after_pop = packet.kind == "ACK"
                    || (packet.kind == "READ_RECEIPT" && packet.attempts >= 3)
                    || (packet.kind == "SET_AUTO_DELETE" && packet.attempts >= 5)
                    || (packet.kind == "REVOKE_MSG" && packet.attempts >= 5)
                    || (packet.kind == "BROADCAST" && packet.attempts >= 1)
                    || (packet.kind == "NOISE" && packet.attempts >= 3)
                    || (packet.kind == "DELETE_CHAT" && packet.attempts >= 5)
                    || (packet.kind == "KEY_ROTATION" && packet.attempts >= 8)
                    || (packet.kind == "KEY_REVOCATION" && packet.attempts >= 8)
                    || (packet.kind == "GROUP_MESSAGE"
                        && (packet
                            .message_id
                            .as_deref()
                            .is_some_and(|id| id.starts_with("presence:"))
                            || packet.attempts >= 2));
                if delete_after_pop {
                    self.db.delete_outbox_packet(&packet.packet_id)?;
                } else {
                    self.db.mark_outbox_attempted(&packet.packet_id)?;
                }
                let is_retransmit = packet.attempts > 0;
                let target_peers =
                    self.select_spray_targets(&packet.packet_id, connected_peers, is_retransmit);
                let jitter_delay_ms = if packet.kind == "ACK" {
                    crypto::random_jitter_ms(JITTER_MIN_MS, 180)
                } else {
                    crypto::random_jitter_ms(JITTER_MIN_MS, JITTER_MAX_MS)
                };
                if let Some(message_id) = &packet.message_id {
                    if marked_messages.insert(message_id.clone()) {
                        if let Some(msg) = self.db.get_message(message_id)? {
                            if msg.is_outgoing && msg.status == MessageStatus::Queued {
                                if let Some(updated) = self.db.update_message_status(
                                    message_id,
                                    MessageStatus::Sent,
                                    None,
                                )? {
                                    self.event_queue.lock().receipts.push(DeliveryReceipt {
                                        message_id: updated.id,
                                        chat_id: updated.chat_id,
                                        status: MessageStatus::Sent,
                                        timestamp_ms: now,
                                    });
                                }
                            }
                        }
                    }
                }
                pending.push_back(PendingWirePacket {
                    stored: StoredPacket {
                        peer_id: if packet.peer_id.is_empty() {
                            "*".to_string()
                        } else {
                            packet.peer_id
                        },
                        ..packet
                    },
                    sent_bytes: 0,
                    mtu,
                    target_peers,
                    jitter_delay_ms,
                });
            }
        }
        let relay = self.db.next_relay_packets(now, 24)?;
        let mut pending = self.pending_frames.lock();
        for packet in relay {
            let (bytes, effective_ttl) = match MeshPacket::decode_wire(&packet.bytes) {
                Ok(DecodedWirePacket::Current(wire)) => {
                    if wire.ttl == 0 {
                        self.db.mark_relay_attempted(&packet.packet_id, 0)?;
                        continue;
                    }
                    (wire.encode()?, wire.ttl)
                }
                Ok(DecodedWirePacket::FutureTransit(_)) => {
                    if packet.ttl == 0 {
                        self.db.mark_relay_attempted(&packet.packet_id, 0)?;
                        continue;
                    }
                    (packet.bytes.clone(), packet.ttl)
                }
                Err(_) => {
                    self.db.mark_relay_attempted(&packet.packet_id, 0)?;
                    continue;
                }
            };
            let target_peers = self.select_spray_targets(&packet.packet_id, connected_peers, false);
            if !connected_peers.is_empty() && target_peers.is_empty() {
                continue;
            }
            self.db
                .mark_relay_attempted(&packet.packet_id, effective_ttl)?;
            let jitter_delay_ms = crypto::random_jitter_ms(JITTER_MIN_MS, JITTER_MAX_MS);
            pending.push_back(PendingWirePacket {
                stored: StoredPacket {
                    packet_id: packet.packet_id,
                    peer_id: "*".to_string(),
                    bytes,
                    kind: packet.kind,
                    priority: OUTBOX_PRIORITY_CHUNK,
                    message_id: None,
                    attempts: 0,
                    last_sent_at_ms: None,
                    created_at_ms: packet.stored_at_ms,
                },
                sent_bytes: 0,
                mtu,
                target_peers,
                jitter_delay_ms,
            });
        }
        Ok(())
    }

    pub(super) fn build_direct_packet(
        &self,
        me: &Identity,
        recipient: &Contact,
        envelope: Envelope,
        kind: WireKind,
        ttl: u8,
        force_bootstrap: bool,
    ) -> Result<MeshPacket> {
        if recipient.ed25519_public_key.len() != 32 || recipient.x25519_public_key.len() != 32 {
            return Err(RelayError::invalid("recipient keys are malformed"));
        }
        let recipient_x: [u8; 32] = recipient
            .x25519_public_key
            .as_slice()
            .try_into()
            .map_err(|_| RelayError::invalid("recipient X25519 key is malformed"))?;
        let recipient_public = PublicKey::from(recipient_x);
        let ephemeral_bytes = crypto::secure_random_zeroizing::<32>();
        let ephemeral = StaticSecret::from(*ephemeral_bytes);
        let ephemeral_public = PublicKey::from(&ephemeral);
        let shared = ephemeral.diffie_hellman(&recipient_public);
        let tag = routing_tag(&shared);
        let is_noise_handshake = kind == WireKind::NoiseHandshake;
        if !is_noise_handshake && (force_bootstrap || !self.has_noise_transport(&recipient.user_id))
        {
            return Err(RelayError::SessionMissing {
                peer_id: recipient.user_id.clone(),
            });
        }
        let use_noise = !is_noise_handshake;
        let crypto_mode = if use_noise {
            CryptoMode::Noise
        } else {
            CryptoMode::Bootstrap
        };
        let plaintext = Zeroizing::new(envelope.encode()?);
        let padded = crypto::pad_iso7816_4(&plaintext, 16)?;
        let nonce = crypto::random_nonce();
        let expected_ciphertext_len = padded.len() + 16;
        let header = PacketHeader {
            wire_version: CURRENT_WIRE_VERSION,
            kind,
            packet_id: new_packet_id(),
            sender_id: me.user_id(),
            sender_ed25519: me.ed25519_public(),
            sender_x25519: me.x25519_public(),
            ephemeral_x25519: ephemeral_public.to_bytes(),
            recipient_tag: tag,
            created_at_ms: now_ms(),
            expires_at_ms: now_ms() + RELAY_RETENTION_MS,
            crypto: crypto_mode,
            nonce,
            payload_len: expected_ciphertext_len as u32,
        };
        let aad = header.encode()?;
        let ciphertext = if use_noise {
            self.noise_encrypt(&recipient.user_id, &nonce, &padded)?
        } else {
            let key =
                me.with_x25519_secret(|xs| Ok(derive_bootstrap_key(xs, &recipient_public)))?;
            crypto::aead_encrypt(&key, &nonce, &aad, &padded)?
        };
        if ciphertext.len() != expected_ciphertext_len {
            return Err(RelayError::crypto("unexpected ciphertext length"));
        }
        let mut packet = me.with_signing_key(|sk| crypto::sign_packet(header, ciphertext, sk))?;
        packet.ttl = ttl;
        crypto::mine_pow(&mut packet, self.pow_difficulty.load(Ordering::Relaxed));
        Ok(packet)
    }

    pub(super) fn build_broadcast_packet(
        &self,
        chat_id: &str,
        message_id: &str,
        body: EnvelopeBody,
        ttl: u8,
    ) -> Result<MeshPacket> {
        let me = self.require_identity()?;
        let sender_name = if self.broadcast_visible.load(Ordering::Relaxed) {
            me.nickname.clone()
        } else {
            "Аноним".to_string()
        };
        let envelope = Envelope {
            version: PROTOCOL_VERSION,
            sender_id: me.user_id(),
            sender_name,
            message_id: message_id.to_string(),
            chat_id: chat_id.to_string(),
            timestamp_ms: now_ms(),
            body,
        };
        let plaintext = envelope.encode()?;
        let padded = crypto::pad_iso7816_4(&plaintext, 0)?;
        let ephemeral = crypto::secure_random::<32>();
        let header = PacketHeader {
            wire_version: CURRENT_WIRE_VERSION,
            kind: WireKind::Broadcast,
            packet_id: new_packet_id(),
            sender_id: me.user_id(),
            sender_ed25519: me.ed25519_public(),
            sender_x25519: me.x25519_public(),
            ephemeral_x25519: ephemeral,
            recipient_tag: BROADCAST_TAG,
            created_at_ms: now_ms(),
            expires_at_ms: now_ms() + 24 * 60 * 60 * 1000,
            crypto: CryptoMode::SignedCleartext,
            nonce: [0u8; 12],
            payload_len: padded.len() as u32,
        };
        let mut packet =
            me.with_signing_key(|sk| crypto::sign_packet(header, padded.to_vec(), sk))?;
        packet.ttl = ttl.min(2);
        crypto::mine_pow(&mut packet, self.pow_difficulty.load(Ordering::Relaxed));
        Ok(packet)
    }

    pub(super) fn build_revocation_broadcast(
        &self,
        message_id: &str,
        cert: KeyRevocationCert,
    ) -> Result<MeshPacket> {
        let me = self.require_identity()?;
        let envelope = Envelope {
            version: PROTOCOL_VERSION,
            sender_id: me.user_id(),
            sender_name: me.nickname.clone(),
            message_id: message_id.to_string(),
            chat_id: BROADCAST_CHAT_ID.to_string(),
            timestamp_ms: cert.revoked_at_ms,
            body: EnvelopeBody::KeyRevocation { cert },
        };
        let plaintext = envelope.encode()?;
        let padded = crypto::pad_iso7816_4(&plaintext, 0)?;
        let header = PacketHeader {
            wire_version: CURRENT_WIRE_VERSION,
            kind: WireKind::KeyRevocation,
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
}
