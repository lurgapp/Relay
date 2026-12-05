use std::sync::atomic::Ordering;

use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::Zeroizing;

use crate::codec::group_codec::{decode_chain_dist_payload, encode_chain_dist_payload};
use crate::codec::varint_len;
use crate::crypto::{self, blake3_kdf, derive_ecdh_wrap_key, routing_tag};
use crate::error::{RelayError, Result};
use crate::group::decode_group_id_hex;
use crate::identity::{direct_chat_id, Identity};
use crate::models::{
    new_packet_id, now_ms, Contact, CryptoMode, EnvelopeBody, GroupCipherPayload,
    GroupMessageContent, GroupMessageEnvelope, MeshPacket, PacketHeader, WireKind, WrappedChainKey,
    CURRENT_WIRE_VERSION, OUTBOX_PRIORITY_ACK, OUTBOX_PRIORITY_TEXT, PROTOCOL_VERSION,
};

use super::{RelayEngine, MAX_RATCHET_SKIP, RELAY_RETENTION_MS};

fn solve_tlv_ciphertext_len(base_overhead: usize, min_ct_len: usize) -> Result<(usize, usize)> {
    // Field 7 tag is 1 byte: ((7 << 3) | 2) = 0x3A.
    let min_wire = base_overhead
        .checked_add(1 + varint_len(min_ct_len as u64) + min_ct_len)
        .ok_or_else(|| RelayError::protocol("group payload too large"))?;
    let mut target_wire = crypto::bucket_for_wire_len(min_wire);
    for _ in 0..8 {
        let prefix_plus_tag = base_overhead + 1;
        if target_wire > prefix_plus_tag + min_ct_len {
            let rem = target_wire - prefix_plus_tag;
            let approx_ct = rem.saturating_sub(varint_len(rem as u64));
            for delta in 0..=4 {
                let ct = approx_ct.saturating_add(delta);
                if ct >= min_ct_len && prefix_plus_tag + varint_len(ct as u64) + ct == target_wire {
                    return Ok((target_wire, ct));
                }
            }
        }
        target_wire = crypto::bucket_for_wire_len(target_wire + 1);
    }
    Err(RelayError::protocol("group payload bucket underflow"))
}

impl RelayEngine {
    pub(super) fn queue_group_presence(&self, group_id: &str) -> Result<()> {
        let group_id_bytes = decode_group_id_hex(group_id)?;
        let Some((group_key, _)) = self.db.group_key(group_id)? else {
            return Ok(());
        };
        let msg_id = format!("presence:{}:{}", group_id, uuid::Uuid::new_v4());
        self.queue_group_message_content(
            group_id,
            group_id_bytes,
            &group_key,
            &msg_id,
            now_ms(),
            None,
            None,
            GroupMessageContent::Presence,
            OUTBOX_PRIORITY_TEXT,
            Some(&msg_id),
        )?;
        Ok(())
    }

    pub(super) fn rotate_group_keys_internal(&self, group_id: &str, reason: &str) -> Result<()> {
        let me = self.require_identity()?;
        let Some((_, current_epoch)) = self.db.group_key(group_id)? else {
            return Ok(());
        };
        let new_epoch = current_epoch.saturating_add(1);
        let new_group_key = crypto::secure_random_zeroizing::<32>();
        self.db
            .rotate_group_epoch(group_id, &new_group_key, new_epoch)?;
        let fresh_chain = crypto::secure_random_zeroizing::<32>();
        self.db
            .save_sender_chain(group_id, &me.user_id(), new_epoch, 0, &fresh_chain)?;

        for member in self.db.chat_members(group_id)? {
            if member.user_id == me.user_id() {
                continue;
            }
            let contact = match self.db.get_contact(&member.user_id)? {
                Some(c) => c,
                None => Contact {
                    id: member.user_id.clone(),
                    nickname: member.nickname.clone(),
                    user_id: member.user_id.clone(),
                    ed25519_public_key: member.ed25519_public_key.to_vec(),
                    x25519_public_key: member.x25519_public_key.to_vec(),
                    revocation_public_key: None,
                    direct_chat_id: direct_chat_id(&me.user_id(), &member.user_id),
                    verified: false,
                    key_changed_warning: false,
                    revoked: false,
                    rotation_seq: 0,
                    added_at_ms: now_ms(),
                    last_seen_ms: None,
                    capabilities: 0,
                },
            };
            let _ = self.queue_direct_envelope(
                &contact,
                group_id,
                &format!("gchain:{group_id}:{new_epoch}:{}", uuid::Uuid::new_v4()),
                now_ms(),
                WireKind::SenderKey,
                EnvelopeBody::GroupSenderChain {
                    chat_id: group_id.to_string(),
                    epoch: new_epoch,
                    chain_index: 0,
                    chain_key: *fresh_chain,
                },
                7,
                false,
            );
        }

        if let Ok(group_id_bytes) = decode_group_id_hex(group_id) {
            let msg_id = format!("epochrot:{group_id}:{new_epoch}:{}", uuid::Uuid::new_v4());
            let _ = self.queue_group_message_content(
                group_id,
                group_id_bytes,
                &new_group_key,
                &msg_id,
                now_ms(),
                None,
                None,
                GroupMessageContent::EpochRotate {
                    new_epoch,
                    reason: reason.to_string(),
                },
                OUTBOX_PRIORITY_ACK,
                Some(&msg_id),
            );
        }
        Ok(())
    }

    pub(super) fn resolve_group_message_key(
        &self,
        group_id: &str,
        sender_id: &str,
        group_key: &[u8; 32],
        packet: &MeshPacket,
        payload: &GroupCipherPayload,
        me: &Identity,
    ) -> Result<Zeroizing<[u8; 32]>> {
        if let Some(mk) = self.db.take_skipped_message_key(
            group_id,
            sender_id,
            payload.epoch,
            payload.chain_index,
        )? {
            return Ok(mk);
        }

        let (mut r_idx, mut ck) =
            match self
                .db
                .load_sender_chain(group_id, sender_id, payload.epoch)?
            {
                Some((idx, key)) => (idx, key),
                None => {
                    // Try per-member ephemeral ECDH wrap first.
                    let eph_pub = PublicKey::from(payload.ephemeral_x25519);
                    let shared = me.x25519_diffie_hellman(&eph_pub)?;
                    let my_tag = routing_tag(&shared);
                    let mut unwrapped: Option<(u32, Zeroizing<[u8; 32]>)> = None;
                    for wrap in &payload.member_wraps {
                        if wrap.recipient_tag == my_tag {
                            let wrap_key =
                                derive_ecdh_wrap_key(&shared, b"relay-group-chain-wrap-v1");
                            if let Ok(pt) = crypto::aead_decrypt(
                                &wrap_key,
                                &wrap.nonce,
                                &my_tag,
                                &wrap.ciphertext,
                            ) {
                                if let Ok((idx, key_bytes)) = decode_chain_dist_payload(&pt) {
                                    unwrapped = Some((idx, Zeroizing::new(key_bytes)));
                                    break;
                                }
                            }
                        }
                    }
                    if unwrapped.is_none() && payload.epoch == 1 {
                        if let Some(boot_ct) = &payload.qr_bootstrap_wrap {
                            let boot_key = blake3_kdf(group_key, b"relay-qr-bootstrap-v1");
                            let boot_aad = format!(
                                "qrboot:{group_id}:{}:{}",
                                payload.epoch, payload.chain_index
                            );
                            if let Ok(pt) = crypto::aead_decrypt(
                                &boot_key,
                                &packet.header.nonce,
                                boot_aad.as_bytes(),
                                boot_ct,
                            ) {
                                if let Ok((idx, key_bytes)) = decode_chain_dist_payload(&pt) {
                                    unwrapped = Some((idx, Zeroizing::new(key_bytes)));
                                }
                            }
                        }
                    }
                    unwrapped.ok_or_else(|| {
                        RelayError::protocol("group sender chain key is unavailable for this epoch")
                    })?
                }
            };

        if payload.chain_index < r_idx {
            return Err(RelayError::protocol(
                "replayed or stale group ratchet message index",
            ));
        }
        if payload.chain_index - r_idx > MAX_RATCHET_SKIP {
            return Err(RelayError::protocol("group ratchet skip limit exceeded"));
        }
        while r_idx < payload.chain_index {
            let skipped_mk = blake3_kdf(&ck, b"msg");
            self.db.store_skipped_message_key(
                group_id,
                sender_id,
                payload.epoch,
                r_idx,
                &skipped_mk,
            )?;
            ck = blake3_kdf(&ck, b"chain");
            r_idx += 1;
        }
        let mk = blake3_kdf(&ck, b"msg");
        let next_ck = blake3_kdf(&ck, b"chain");
        self.db.save_sender_chain(
            group_id,
            sender_id,
            payload.epoch,
            payload.chain_index + 1,
            &next_ck,
        )?;
        Ok(mk)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn queue_group_message_content(
        &self,
        group_id: &str,
        group_id_bytes: [u8; 16],
        group_key: &[u8; 32],
        message_id: &str,
        timestamp_ms: i64,
        reply_to_id: Option<String>,
        ttl_after_read_sec: Option<u32>,
        content: GroupMessageContent,
        priority: u8,
        outbox_message_id: Option<&str>,
    ) -> Result<[u8; 16]> {
        let me = self.require_identity()?;
        let (_, epoch) = self
            .db
            .group_key(group_id)?
            .unwrap_or_else(|| (Zeroizing::new(*group_key), 1));
        let (chain_index, chain_key) =
            match self.db.load_sender_chain(group_id, &me.user_id(), epoch)? {
                Some((idx, ck)) => (idx, ck),
                None => (0u32, crypto::secure_random_zeroizing::<32>()),
            };
        let message_key = blake3_kdf(&chain_key, b"msg");
        let next_chain_key = blake3_kdf(&chain_key, b"chain");
        self.db.save_sender_chain(
            group_id,
            &me.user_id(),
            epoch,
            chain_index + 1,
            &next_chain_key,
        )?;

        let mut env = GroupMessageEnvelope {
            version: PROTOCOL_VERSION,
            group_id: group_id.to_string(),
            message_id: message_id.to_string(),
            sender_pubkey: me.ed25519_public(),
            sender_nickname: me.nickname.clone(),
            timestamp_ms,
            reply_to_id,
            sender_capabilities: Some(self.local_capabilities()),
            content,
            ttl_after_read_sec,
            signature: [0u8; 64],
        };
        let sign_bytes = env.signing_bytes()?;
        env.signature = me.sign_bytes(&sign_bytes)?;
        let plaintext = Zeroizing::new(env.encode()?);
        let nonce = crypto::random_nonce();

        let (eph_public, member_wraps, qr_bootstrap_wrap) = self.wrap_group_chain_keys(
            &me,
            group_id,
            group_key,
            epoch,
            chain_index,
            &chain_key,
            &nonce,
        )?;
        drop(chain_key);

        let mut wire_payload = GroupCipherPayload {
            version: 2,
            epoch,
            chain_index,
            ephemeral_x25519: eph_public.to_bytes(),
            member_wraps,
            qr_bootstrap_wrap,
            ciphertext: Vec::new(),
        };
        let base_overhead = wire_payload.encode_prefix()?.len();
        let min_ct_len = plaintext.len() + 1 + 16;
        let (target_wire, target_ct_len) = solve_tlv_ciphertext_len(base_overhead, min_ct_len)?;
        let target_plain = target_ct_len - 16;

        let mut padded_plain = Zeroizing::new(Vec::with_capacity(target_plain));
        padded_plain.extend_from_slice(&plaintext);
        padded_plain.push(0x80);
        padded_plain.resize(target_plain, 0x00);

        let header = PacketHeader {
            wire_version: CURRENT_WIRE_VERSION,
            kind: WireKind::GroupMessage,
            packet_id: new_packet_id(),
            sender_id: me.user_id(),
            sender_ed25519: me.ed25519_public(),
            sender_x25519: me.x25519_public(),
            ephemeral_x25519: [0u8; 32],
            recipient_tag: group_id_bytes,
            created_at_ms: now_ms(),
            expires_at_ms: now_ms() + RELAY_RETENTION_MS,
            crypto: CryptoMode::GroupKey,
            nonce,
            payload_len: target_wire as u32,
        };
        let aad = header.encode()?;
        let ciphertext = crypto::aead_encrypt(&message_key, &nonce, &aad, &padded_plain)?;
        drop(message_key);
        wire_payload.ciphertext = ciphertext;
        let final_payload = wire_payload.encode()?;
        if final_payload.len() != target_wire {
            return Err(RelayError::crypto("unexpected group padded payload length"));
        }
        let mut packet =
            me.with_signing_key(|sk| crypto::sign_packet(header, final_payload, sk))?;
        packet.ttl = 5;
        crypto::mine_pow(&mut packet, self.pow_difficulty.load(Ordering::Relaxed));
        let bytes = packet.encode()?;
        self.db.enqueue_packet(
            &packet.header.packet_id,
            "*",
            &bytes,
            WireKind::GroupMessage.as_str(),
            priority,
            outbox_message_id,
        )?;
        Ok(packet.header.packet_id)
    }

    #[allow(clippy::too_many_arguments)]
    fn wrap_group_chain_keys(
        &self,
        me: &Identity,
        group_id: &str,
        group_key: &[u8; 32],
        epoch: u64,
        chain_index: u32,
        chain_key: &[u8; 32],
        nonce: &[u8; 12],
    ) -> Result<(PublicKey, Vec<WrappedChainKey>, Option<Vec<u8>>)> {
        let eph_bytes = crypto::secure_random_zeroizing::<32>();
        let eph_secret = StaticSecret::from(*eph_bytes);
        let eph_public = PublicKey::from(&eph_secret);
        let members = self.db.chat_members(group_id)?;
        let mut member_wraps = Vec::new();
        let chain_dist_payload =
            Zeroizing::new(encode_chain_dist_payload(chain_index, chain_key));
        for member in &members {
            if member.user_id == me.user_id() {
                continue;
            }
            let member_pub = PublicKey::from(member.x25519_public_key);
            let shared = eph_secret.diffie_hellman(&member_pub);
            let tag = routing_tag(&shared);
            let wrap_key = derive_ecdh_wrap_key(&shared, b"relay-group-chain-wrap-v1");
            let wrap_nonce = crypto::random_nonce();
            let ct = crypto::aead_encrypt(&wrap_key, &wrap_nonce, &tag, &chain_dist_payload)?;
            member_wraps.push(WrappedChainKey {
                recipient_tag: tag,
                nonce: wrap_nonce,
                ciphertext: ct,
            });
        }
        // In epoch 1 before any member X25519 keys are known, attach a QR-bootstrap wrap
        // so QR joiners who haven't sent Presence yet can initialize the ratchet.
        let qr_bootstrap_wrap = if epoch == 1 && member_wraps.is_empty() {
            let boot_key = blake3_kdf(group_key, b"relay-qr-bootstrap-v1");
            let boot_aad = format!("qrboot:{group_id}:{epoch}:{chain_index}");
            Some(crypto::aead_encrypt(
                &boot_key,
                nonce,
                boot_aad.as_bytes(),
                &chain_dist_payload,
            )?)
        } else {
            None
        };
        drop(chain_dist_payload);
        Ok((eph_public, member_wraps, qr_bootstrap_wrap))
    }
}
