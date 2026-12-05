use std::sync::atomic::Ordering;

use x25519_dalek::PublicKey;
use zeroize::Zeroizing;

use crate::crypto::{self, derive_bootstrap_key, routing_tag, verify_packet_signature, verify_pow};
use crate::error::{RelayError, Result};
use crate::identity::Identity;
use crate::models::{
    now_ms, CryptoMode, DecodedWirePacket, EngineEvents, Envelope, EnvelopeBody,
    FutureTransitPacket, MeshPacket, WireKind, BROADCAST_TAG,
};

use super::{RelayEngine, MAX_CLOCK_SKEW_MS, MAX_RELAY_TTL, MAX_TEXT_BYTES, RELAY_RETENTION_MS};

impl RelayEngine {
    pub(super) fn is_addressed_to_me(&self, packet: &MeshPacket, me: &Identity) -> Result<bool> {
        if packet.header.kind == WireKind::GroupMessage {
            let group_id = hex::encode(packet.header.recipient_tag);
            return Ok(self.db.group_key(&group_id)?.is_some());
        }
        if (packet.header.kind == WireKind::Broadcast
            || packet.header.kind == WireKind::KeyRevocation
            || packet.header.kind == WireKind::RevokeMessage)
            && packet.header.recipient_tag == BROADCAST_TAG
        {
            return Ok(true);
        }
        let ephemeral = PublicKey::from(packet.header.ephemeral_x25519);
        let shared = me.x25519_diffie_hellman(&ephemeral)?;
        Ok(routing_tag(&shared) == packet.header.recipient_tag)
    }

    pub(super) fn decrypt_envelope(&self, packet: &MeshPacket, me: &Identity) -> Result<Envelope> {
        let padded = match packet.header.crypto {
            CryptoMode::SignedCleartext => Zeroizing::new(packet.payload.clone()),
            CryptoMode::Noise => Zeroizing::new(self.noise_decrypt(
                &packet.header.sender_id,
                &packet.header.nonce,
                &packet.payload,
            )?),
            CryptoMode::Bootstrap => {
                if packet.header.kind != WireKind::NoiseHandshake {
                    return Err(RelayError::protocol(
                        "Bootstrap crypto mode is restricted to Noise_XX handshake packets",
                    ));
                }
                let sender_x = PublicKey::from(packet.header.sender_x25519);
                let key = me.with_x25519_secret(|xs| Ok(derive_bootstrap_key(xs, &sender_x)))?;
                let aad = packet.header.encode()?;
                Zeroizing::new(crypto::aead_decrypt(
                    &key,
                    &packet.header.nonce,
                    &aad,
                    &packet.payload,
                )?)
            }
            CryptoMode::GroupKey => {
                return Err(RelayError::protocol(
                    "GroupKey payload must be decoded as GroupMessageEnvelope",
                ));
            }
        };
        let unpadded = Zeroizing::new(crypto::unpad_iso7816_4(&padded)?);
        Envelope::decode(&unpadded)
    }

    pub(super) fn remember_seen(&self, packet_id: &[u8; 16]) {
        {
            let mut bloom = self.bloom.lock();
            bloom.insert(packet_id);
        }
        if let Err(error) = self.db.mark_seen(packet_id, now_ms()) {
            log::warn!("failed to persist replay marker: {error}");
        }
    }

    pub(super) fn dispatch_envelope(
        &self,
        packet: &MeshPacket,
        envelope: &Envelope,
        me: &Identity,
    ) -> Result<EngineEvents> {
        if envelope.message_id.len() > 80 || envelope.chat_id.len() > 200 {
            return Err(RelayError::protocol("envelope identifiers are malformed"));
        }
        match (&envelope.body, packet.header.kind) {
            (EnvelopeBody::Ack { ack_for_message_id }, WireKind::Ack) => {
                if ack_for_message_id.len() > 80 {
                    return Err(RelayError::protocol("ACK id is malformed"));
                }
                self.handle_ack(&envelope.sender_id, ack_for_message_id)
            }
            (
                EnvelopeBody::Text {
                    text,
                    reply_to,
                    ttl_after_read_sec,
                },
                WireKind::Text,
            ) => {
                if text.len() > MAX_TEXT_BYTES {
                    return Err(RelayError::protocol("incoming text exceeds 16 KiB"));
                }
                self.handle_text(packet, envelope, text, reply_to, *ttl_after_read_sec, me)
            }
            (
                EnvelopeBody::MediaManifest {
                    manifest,
                    caption,
                    reply_to,
                    ttl_after_read_sec,
                },
                WireKind::MediaManifest,
            ) => self.handle_media_manifest(
                packet,
                envelope,
                manifest,
                caption,
                reply_to,
                *ttl_after_read_sec,
                me,
            ),
            (
                EnvelopeBody::MediaChunk {
                    media_id,
                    index,
                    total,
                    data,
                },
                WireKind::MediaChunk,
            ) => self.handle_media_chunk(packet, envelope, media_id, *index, *total, data, me),
            (EnvelopeBody::Noise { step, data }, WireKind::NoiseHandshake) => {
                self.handle_noise(packet, envelope, *step, data)
            }
            (
                EnvelopeBody::SenderKey {
                    chat_id,
                    title,
                    epoch,
                    key,
                    members,
                },
                WireKind::SenderKey,
            ) => self.handle_sender_key(packet, envelope, chat_id, title, *epoch, key, members, me),
            (
                EnvelopeBody::GroupText {
                    chat_id,
                    nonce,
                    ciphertext,
                },
                WireKind::GroupText,
            ) => self.handle_group_text(packet, envelope, chat_id, nonce, ciphertext, me),
            (EnvelopeBody::Broadcast { text, reply_to }, WireKind::Broadcast) => {
                if text.len() > MAX_TEXT_BYTES {
                    return Err(RelayError::protocol("broadcast text exceeds 16 KiB"));
                }
                self.handle_broadcast(packet, envelope, text, reply_to)
            }
            (EnvelopeBody::DeleteChat { chat_id }, WireKind::DeleteChat) => {
                self.handle_delete_chat(envelope, chat_id, me)
            }
            (EnvelopeBody::KeyRotation { cert, chain }, WireKind::KeyRotation) => {
                self.handle_key_rotation(packet, envelope, cert, chain, me)
            }
            (EnvelopeBody::KeyRevocation { cert }, WireKind::KeyRevocation) => {
                self.handle_key_revocation(packet, envelope, cert, me)
            }
            (
                EnvelopeBody::GroupSenderChain {
                    chat_id,
                    epoch,
                    chain_index,
                    chain_key,
                },
                WireKind::SenderKey,
            ) => self.handle_group_sender_chain(
                packet,
                envelope,
                chat_id,
                *epoch,
                *chain_index,
                chain_key,
            ),
            (EnvelopeBody::ReadReceipt { message_ids }, WireKind::ReadReceipt) => {
                self.handle_read_receipt(envelope, message_ids, me)
            }
            (EnvelopeBody::SetAutoDelete { chat_id, seconds }, WireKind::SetAutoDelete) => {
                self.handle_set_auto_delete(packet, envelope, chat_id, *seconds, me)
            }
            (EnvelopeBody::Unknown { kind, .. }, _) => {
                let mut events = EngineEvents::default();
                events.warn(format!(
                    "ignored unsupported envelope body variant {kind} from newer Relay"
                ));
                Ok(events)
            }
            _ => Err(RelayError::protocol(
                "envelope body does not match the packet kind",
            )),
        }
    }

    fn validate_wire_packet(&self, packet: &MeshPacket, events: &mut EngineEvents) -> Result<bool> {
        let now = now_ms();
        if packet.header.expires_at_ms <= packet.header.created_at_ms {
            events.warn("dropped a packet with an invalid lifetime");
            return Ok(false);
        }
        if packet
            .header
            .expires_at_ms
            .saturating_sub(packet.header.created_at_ms)
            > RELAY_RETENTION_MS + MAX_CLOCK_SKEW_MS
        {
            events.warn("dropped a packet with excessive lifetime");
            return Ok(false);
        }
        if packet
            .header
            .expires_at_ms
            .saturating_add(MAX_CLOCK_SKEW_MS)
            <= now
        {
            events.warn("dropped an expired packet");
            return Ok(false);
        }
        if packet.header.created_at_ms > now.saturating_add(MAX_CLOCK_SKEW_MS) {
            events.warn("dropped a packet with a clock from the future");
            return Ok(false);
        }
        if packet.ttl > MAX_RELAY_TTL {
            events.warn("dropped a packet with an impossible TTL");
            return Ok(false);
        }
        if packet.header.crypto != CryptoMode::SignedCleartext && packet.payload.len() < 16 {
            events.warn("dropped a packet with truncated encrypted payload");
            return Ok(false);
        }
        {
            let bloom = self.bloom.lock();
            if bloom.contains(&packet.header.packet_id) {
                return Ok(false);
            }
        }
        if self.db.is_seen(&packet.header.packet_id)? {
            self.bloom.lock().insert(&packet.header.packet_id);
            return Ok(false);
        }
        if let Err(error) = verify_packet_signature(packet) {
            events.warn(error.to_string());
            return Ok(false);
        }
        if packet.header.sender_id != hex::encode(packet.header.sender_ed25519) {
            events.warn("dropped a packet whose sender id does not match its key");
            return Ok(false);
        }
        Ok(true)
    }

    fn handle_future_transit_packet(
        &self,
        link_peer_id: &str,
        future: FutureTransitPacket,
        events: &mut EngineEvents,
    ) -> Result<()> {
        if future.ttl > MAX_RELAY_TTL {
            events.warn("dropped a future-version packet with an impossible TTL");
            return Ok(());
        }
        {
            let bloom = self.bloom.lock();
            if bloom.contains(&future.packet_id) {
                return Ok(());
            }
        }
        if self.db.is_seen(&future.packet_id)? {
            self.bloom.lock().insert(&future.packet_id);
            return Ok(());
        }
        if !self.allow_packet(&format!("link:{link_peer_id}")) {
            events.warn("rate limit exceeded; future packet dropped");
            return Ok(());
        }
        if future.ttl > 0 {
            if let Err(error) = self.store_future_relay(
                &future,
                future.ttl.saturating_sub(1),
                link_peer_id,
            ) {
                events.warn(format!("relay pool rejected a future packet: {error}"));
            }
            self.remember_seen(&future.packet_id);
        }
        Ok(())
    }

    pub(super) fn handle_wire_packet(
        &self,
        link_peer_id: &str,
        bytes: &[u8],
    ) -> Result<EngineEvents> {
        let mut events = EngineEvents::default();
        self.record_inbound_traffic_and_update_pow();
        let packet = match MeshPacket::decode_wire(bytes) {
            Ok(DecodedWirePacket::Current(packet)) => packet,
            Ok(DecodedWirePacket::FutureTransit(future)) => {
                self.handle_future_transit_packet(link_peer_id, future, &mut events)?;
                return Ok(events);
            }
            Err(error) => {
                events.warn(error.to_string());
                return Ok(events);
            }
        };
        if !self.validate_wire_packet(&packet, &mut events)? {
            return Ok(events);
        }
        let me = match self.require_identity() {
            Ok(me) => me,
            Err(_) => {
                events.warn("packet dropped because no local identity exists");
                return Ok(events);
            }
        };
        if packet.header.sender_id == me.user_id() {
            return Ok(events);
        }
        if !self.allow_packet(&packet.header.sender_id) {
            events.warn("rate limit exceeded; packet dropped");
            return Ok(events);
        }
        let addressed = self.is_addressed_to_me(&packet, &me)?;
        let required_pow = if addressed {
            self.pow_difficulty.load(Ordering::Relaxed)
        } else {
            self.transit_pow_difficulty.load(Ordering::Relaxed)
        };
        if packet.header.kind != WireKind::Ack && !verify_pow(&packet, required_pow) {
            events.warn(format!(
                "dropped a packet with insufficient proof-of-work (required {required_pow} bits)"
            ));
            return Ok(events);
        }
        if self
            .db
            .is_packet_revoked(&packet.header.packet_id, &packet.header.sender_ed25519)?
        {
            self.remember_seen(&packet.header.packet_id);
            return Ok(events);
        }
        if packet.header.crypto == CryptoMode::Bootstrap
            && packet.header.kind != WireKind::NoiseHandshake
        {
            events.warn("dropped non-handshake packet using Bootstrap crypto mode");
            return Ok(events);
        }
        if !addressed {
            if packet.ttl > 0 {
                if let Err(error) =
                    self.store_relay(&packet, packet.ttl.saturating_sub(1), link_peer_id)
                {
                    events.warn(format!("relay pool rejected a packet: {error}"));
                }
                self.remember_seen(&packet.header.packet_id);
            }
            return Ok(events);
        }
        self.remember_seen(&packet.header.packet_id);
        let _ = self.db.record_peer_ack_or_progress(link_peer_id);
        self.deliver_addressed_packet(&packet, &me, link_peer_id, &mut events)?;
        Ok(events)
    }

    fn deliver_addressed_packet(
        &self,
        packet: &MeshPacket,
        me: &Identity,
        link_peer_id: &str,
        events: &mut EngineEvents,
    ) -> Result<()> {
        if packet.header.kind == WireKind::RevokeMessage
            && packet.header.recipient_tag == BROADCAST_TAG
        {
            match self.handle_revoke_message_packet(packet) {
                Ok(mut revoked_events) => events.merge(std::mem::take(&mut revoked_events)),
                Err(error) => {
                    events.warn(error.to_string());
                    return Ok(());
                }
            }
            if packet.ttl > 0 {
                if let Err(error) =
                    self.store_relay(packet, packet.ttl.saturating_sub(1), link_peer_id)
                {
                    events.warn(format!("could not relay RevokeMessage: {error}"));
                }
            }
            return Ok(());
        }

        let revocation_broadcast = packet.header.kind == WireKind::KeyRevocation
            && packet.header.recipient_tag == BROADCAST_TAG;
        let broadcast = (packet.header.kind == WireKind::Broadcast
            && packet.header.recipient_tag == BROADCAST_TAG)
            || revocation_broadcast;

        if packet.header.kind == WireKind::GroupMessage {
            if packet.header.crypto != CryptoMode::GroupKey {
                events.warn("group message packet did not use GroupKey crypto mode");
                return Ok(());
            }
            match self.handle_group_message_packet(packet) {
                Ok(mut delivered) => events.merge(std::mem::take(&mut delivered)),
                Err(error) => events.warn(error.to_string()),
            }
            if packet.ttl > 0 {
                if let Err(error) =
                    self.store_relay(packet, packet.ttl.saturating_sub(1), link_peer_id)
                {
                    events.warn(format!("could not relay a group message: {error}"));
                }
            }
            return Ok(());
        }

        if packet.header.crypto == CryptoMode::GroupKey {
            events.warn("GroupKey crypto mode used for a non-group packet");
            return Ok(());
        }

        if broadcast
            && ((packet.header.kind != WireKind::Broadcast
                && packet.header.kind != WireKind::KeyRevocation)
                || packet.header.crypto != CryptoMode::SignedCleartext)
        {
            events.warn("broadcast tag was used by a non-broadcast packet");
            return Ok(());
        }
        if packet.header.crypto == CryptoMode::SignedCleartext && !broadcast {
            events.warn("unsigned broadcast mode used for a unicast packet");
            return Ok(());
        }
        if packet.header.kind != WireKind::NoiseHandshake
            && !broadcast
            && packet.header.crypto != CryptoMode::Noise
        {
            events.warn("rejected application packet before Noise_XX TransportState");
            return Ok(());
        }

        let envelope = match self.decrypt_envelope(packet, me) {
            Ok(envelope) => envelope,
            Err(error) => {
                if packet.header.crypto == CryptoMode::Noise {
                    self.recover_noise_session(packet);
                }
                events.warn(error.to_string());
                return Ok(());
            }
        };
        if envelope.sender_id != packet.header.sender_id {
            events.warn("envelope sender does not match signed packet sender");
            return Ok(());
        }

        let result = self.dispatch_envelope(packet, &envelope, me);
        match result {
            Ok(mut delivered) => events.merge(std::mem::take(&mut delivered)),
            Err(error) => events.warn(error.to_string()),
        }

        // Nearby broadcasts travel up to two radio hops (revocations travel up to TTL).
        if broadcast && packet.ttl > 0 {
            if let Err(error) = self.store_relay(packet, packet.ttl.saturating_sub(1), link_peer_id)
            {
                events.warn(format!("could not relay a broadcast: {error}"));
            }
        }
        Ok(())
    }
}
