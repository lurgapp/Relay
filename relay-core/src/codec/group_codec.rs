use crate::error::{RelayError, Result};
use crate::models::{
    GroupCipherPayload, GroupMessageContent, GroupMessageEnvelope, GroupPlaintext, MediaManifest,
    RevokeMessagePayload, WrappedChainKey,
};

use super::cert_codec::{
    decode_key_revocation_cert, decode_key_rotation_cert, decode_media_manifest,
    encode_key_revocation_cert, encode_key_rotation_cert, encode_media_manifest,
};
use super::{TlvReader, TlvWriter};

fn encode_wrapped_chain_key(wck: &WrappedChainKey) -> Vec<u8> {
    let mut w = TlvWriter::with_capacity(96);
    w.write_bytes(1, &wck.recipient_tag);
    w.write_bytes(2, &wck.nonce);
    w.write_bytes(3, &wck.ciphertext);
    w.into_vec()
}

fn decode_wrapped_chain_key(bytes: &[u8]) -> Result<WrappedChainKey> {
    let mut r = TlvReader::new(bytes);
    let mut recipient_tag = [0u8; 16];
    let mut nonce = [0u8; 12];
    let mut ciphertext = Vec::new();
    while let Some((f, wt)) = r.next_field()? {
        match f {
            1 => recipient_tag = r.read_fixed_bytes::<16>(wt)?,
            2 => nonce = r.read_fixed_bytes::<12>(wt)?,
            3 => ciphertext = r.read_bytes(wt)?.to_vec(),
            _ => r.skip_field(wt)?,
        }
    }
    Ok(WrappedChainKey {
        recipient_tag,
        nonce,
        ciphertext,
    })
}

pub fn encode_chain_dist_payload(chain_index: u32, chain_key: &[u8; 32]) -> Vec<u8> {
    let mut w = TlvWriter::with_capacity(48);
    w.write_u32(1, chain_index);
    w.write_bytes(2, chain_key);
    w.into_vec()
}

pub fn decode_chain_dist_payload(bytes: &[u8]) -> Result<(u32, [u8; 32])> {
    let mut r = TlvReader::new(bytes);
    let mut chain_index = 0u32;
    let mut chain_key: Option<[u8; 32]> = None;
    while let Some((f, wt)) = r.next_field()? {
        match f {
            1 => chain_index = r.read_u32(wt)?,
            2 => chain_key = Some(r.read_fixed_bytes::<32>(wt)?),
            _ => r.skip_field(wt)?,
        }
    }
    Ok((
        chain_index,
        chain_key.ok_or_else(|| RelayError::protocol("missing chain key in wrap"))?,
    ))
}

pub fn encode_group_cipher_prefix(p: &GroupCipherPayload) -> Vec<u8> {
    let mut w = TlvWriter::with_capacity(128);
    w.write_u8(1, p.version);
    w.write_u64(2, p.epoch);
    w.write_u32(3, p.chain_index);
    w.write_bytes(4, &p.ephemeral_x25519);
    for wrap in &p.member_wraps {
        w.write_bytes(5, &encode_wrapped_chain_key(wrap));
    }
    w.write_optional_bytes(6, p.qr_bootstrap_wrap.as_deref());
    w.into_vec()
}

pub fn encode_group_cipher_payload(p: &GroupCipherPayload) -> Vec<u8> {
    let prefix = encode_group_cipher_prefix(p);
    let mut w = TlvWriter::with_capacity(prefix.len() + p.ciphertext.len() + 8);
    let mut out = prefix;
    w.write_bytes(7, &p.ciphertext);
    out.extend_from_slice(&w.into_vec());
    out
}

pub fn decode_group_cipher_payload(bytes: &[u8]) -> Result<GroupCipherPayload> {
    let mut r = TlvReader::new(bytes);
    let mut version = 0u8;
    let mut epoch = 0u64;
    let mut chain_index = 0u32;
    let mut ephemeral_x25519 = [0u8; 32];
    let mut member_wraps = Vec::new();
    let mut qr_bootstrap_wrap = None;
    let mut ciphertext = Vec::new();

    while let Some((f, wt)) = r.next_field()? {
        match f {
            1 => version = r.read_u8(wt)?,
            2 => epoch = r.read_u64(wt)?,
            3 => chain_index = r.read_u32(wt)?,
            4 => ephemeral_x25519 = r.read_fixed_bytes::<32>(wt)?,
            5 => member_wraps.push(decode_wrapped_chain_key(r.read_bytes(wt)?)?),
            6 => qr_bootstrap_wrap = Some(r.read_bytes(wt)?.to_vec()),
            7 => ciphertext = r.read_bytes(wt)?.to_vec(),
            _ => r.skip_field(wt)?,
        }
    }
    if version != 2 {
        return Err(RelayError::protocol("unsupported group cipher version"));
    }
    Ok(GroupCipherPayload {
        version,
        epoch,
        chain_index,
        ephemeral_x25519,
        member_wraps,
        qr_bootstrap_wrap,
        ciphertext,
    })
}

pub fn encode_group_plaintext(p: &GroupPlaintext) -> Vec<u8> {
    let mut w = TlvWriter::with_capacity(192);
    w.write_str(1, &p.chat_id);
    w.write_str(2, &p.sender_id);
    w.write_str(3, &p.sender_name);
    w.write_str(4, &p.message_id);
    w.write_str(5, &p.text);
    w.write_optional_str(6, p.reply_to.as_deref());
    w.write_i64(7, p.timestamp_ms);
    w.write_optional_u32(8, p.ttl_after_read_sec);
    w.into_vec()
}

pub fn decode_group_plaintext(bytes: &[u8]) -> Result<GroupPlaintext> {
    let mut r = TlvReader::new(bytes);
    let mut chat_id = String::new();
    let mut sender_id = String::new();
    let mut sender_name = String::new();
    let mut message_id = String::new();
    let mut text = String::new();
    let mut reply_to = None;
    let mut timestamp_ms = 0i64;
    let mut ttl_after_read_sec = None;

    while let Some((f, wt)) = r.next_field()? {
        match f {
            1 => chat_id = r.read_str(wt)?,
            2 => sender_id = r.read_str(wt)?,
            3 => sender_name = r.read_str(wt)?,
            4 => message_id = r.read_str(wt)?,
            5 => text = r.read_str(wt)?,
            6 => reply_to = Some(r.read_str(wt)?),
            7 => timestamp_ms = r.read_i64(wt)?,
            8 => ttl_after_read_sec = Some(r.read_u32(wt)?),
            _ => r.skip_field(wt)?,
        }
    }
    Ok(GroupPlaintext {
        chat_id,
        sender_id,
        sender_name,
        message_id,
        text,
        reply_to,
        timestamp_ms,
        ttl_after_read_sec,
    })
}

fn encode_group_content(content: &GroupMessageContent) -> (u32, Vec<u8>) {
    let mut w = TlvWriter::with_capacity(128);
    let kind = match content {
        GroupMessageContent::Text { text } => {
            w.write_str(1, text);
            1
        }
        GroupMessageContent::MediaManifest { manifest, caption } => {
            w.write_bytes(1, &encode_media_manifest(manifest));
            w.write_str(2, caption);
            2
        }
        GroupMessageContent::MediaChunk {
            media_id,
            index,
            total,
            data,
        } => {
            w.write_str(1, media_id);
            w.write_u32(2, *index);
            w.write_u32(3, *total);
            w.write_bytes(4, data);
            3
        }
        GroupMessageContent::Presence => 4,
        GroupMessageContent::MemberLeft => 5,
        GroupMessageContent::GroupDeleted => 6,
        GroupMessageContent::KeyRotation { cert } => {
            w.write_bytes(1, &encode_key_rotation_cert(cert));
            7
        }
        GroupMessageContent::KeyRevocation { cert } => {
            w.write_bytes(1, &encode_key_revocation_cert(cert));
            8
        }
        GroupMessageContent::EpochRotate { new_epoch, reason } => {
            w.write_u64(1, *new_epoch);
            w.write_str(2, reason);
            9
        }
        GroupMessageContent::ReadReceipt { message_ids } => {
            w.write_repeated_str(1, message_ids);
            10
        }
        GroupMessageContent::SetAutoDelete { seconds } => {
            w.write_optional_u32(1, *seconds);
            11
        }
        GroupMessageContent::Unknown { kind, raw } => {
            return (*kind, raw.clone());
        }
    };
    (kind, w.into_vec())
}

fn decode_group_content(kind: u32, bytes: &[u8]) -> Result<GroupMessageContent> {
    let mut r = TlvReader::new(bytes);
    match kind {
        1 => {
            let mut text = String::new();
            while let Some((f, wt)) = r.next_field()? {
                match f {
                    1 => text = r.read_str(wt)?,
                    _ => r.skip_field(wt)?,
                }
            }
            Ok(GroupMessageContent::Text { text })
        }
        2 => {
            let mut manifest: Option<MediaManifest> = None;
            let mut caption = String::new();
            while let Some((f, wt)) = r.next_field()? {
                match f {
                    1 => manifest = Some(decode_media_manifest(r.read_bytes(wt)?)?),
                    2 => caption = r.read_str(wt)?,
                    _ => r.skip_field(wt)?,
                }
            }
            Ok(GroupMessageContent::MediaManifest {
                manifest: manifest
                    .ok_or_else(|| RelayError::protocol("group MediaManifest missing manifest"))?,
                caption,
            })
        }
        3 => {
            let mut media_id = String::new();
            let mut index = 0u32;
            let mut total = 0u32;
            let mut data = Vec::new();
            while let Some((f, wt)) = r.next_field()? {
                match f {
                    1 => media_id = r.read_str(wt)?,
                    2 => index = r.read_u32(wt)?,
                    3 => total = r.read_u32(wt)?,
                    4 => data = r.read_bytes(wt)?.to_vec(),
                    _ => r.skip_field(wt)?,
                }
            }
            Ok(GroupMessageContent::MediaChunk {
                media_id,
                index,
                total,
                data,
            })
        }
        4 => Ok(GroupMessageContent::Presence),
        5 => Ok(GroupMessageContent::MemberLeft),
        6 => Ok(GroupMessageContent::GroupDeleted),
        7 => {
            let mut cert = None;
            while let Some((f, wt)) = r.next_field()? {
                match f {
                    1 => cert = Some(decode_key_rotation_cert(r.read_bytes(wt)?)?),
                    _ => r.skip_field(wt)?,
                }
            }
            Ok(GroupMessageContent::KeyRotation {
                cert: cert.ok_or_else(|| RelayError::protocol("group KeyRotation missing cert"))?,
            })
        }
        8 => {
            let mut cert = None;
            while let Some((f, wt)) = r.next_field()? {
                match f {
                    1 => cert = Some(decode_key_revocation_cert(r.read_bytes(wt)?)?),
                    _ => r.skip_field(wt)?,
                }
            }
            Ok(GroupMessageContent::KeyRevocation {
                cert: cert
                    .ok_or_else(|| RelayError::protocol("group KeyRevocation missing cert"))?,
            })
        }
        9 => {
            let mut new_epoch = 0u64;
            let mut reason = String::new();
            while let Some((f, wt)) = r.next_field()? {
                match f {
                    1 => new_epoch = r.read_u64(wt)?,
                    2 => reason = r.read_str(wt)?,
                    _ => r.skip_field(wt)?,
                }
            }
            Ok(GroupMessageContent::EpochRotate { new_epoch, reason })
        }
        10 => {
            let mut message_ids = Vec::new();
            while let Some((f, wt)) = r.next_field()? {
                match f {
                    1 => message_ids.push(r.read_str(wt)?),
                    _ => r.skip_field(wt)?,
                }
            }
            Ok(GroupMessageContent::ReadReceipt { message_ids })
        }
        11 => {
            let mut seconds = None;
            while let Some((f, wt)) = r.next_field()? {
                match f {
                    1 => seconds = Some(r.read_u32(wt)?),
                    _ => r.skip_field(wt)?,
                }
            }
            Ok(GroupMessageContent::SetAutoDelete { seconds })
        }
        other => Ok(GroupMessageContent::Unknown {
            kind: other,
            raw: bytes.to_vec(),
        }),
    }
}

pub fn encode_group_envelope_signing_bytes(env: &GroupMessageEnvelope) -> Vec<u8> {
    let (content_kind, content_bytes) = encode_group_content(&env.content);
    let mut w = TlvWriter::with_capacity(content_bytes.len() + 192);
    w.write_str(1, "relay-group-msg-v1");
    w.write_u8(2, env.version);
    w.write_str(3, &env.group_id);
    w.write_str(4, &env.message_id);
    w.write_bytes(5, &env.sender_pubkey);
    w.write_str(6, &env.sender_nickname);
    w.write_i64(7, env.timestamp_ms);
    w.write_optional_str(8, env.reply_to_id.as_deref());
    w.write_optional_u32(9, env.ttl_after_read_sec);
    w.write_u32(10, content_kind);
    w.write_bytes(11, &content_bytes);
    w.write_optional_u32(12, env.sender_capabilities);
    w.into_vec()
}

pub fn encode_group_envelope(env: &GroupMessageEnvelope) -> Vec<u8> {
    let (content_kind, content_bytes) = encode_group_content(&env.content);
    let mut w = TlvWriter::with_capacity(content_bytes.len() + 256);
    w.write_u8(1, env.version);
    w.write_str(2, &env.group_id);
    w.write_str(3, &env.message_id);
    w.write_bytes(4, &env.sender_pubkey);
    w.write_str(5, &env.sender_nickname);
    w.write_i64(6, env.timestamp_ms);
    w.write_optional_str(7, env.reply_to_id.as_deref());
    w.write_optional_u32(8, env.ttl_after_read_sec);
    w.write_u32(9, content_kind);
    w.write_bytes(10, &content_bytes);
    w.write_bytes(11, &env.signature);
    w.write_optional_u32(12, env.sender_capabilities);
    w.into_vec()
}

pub fn decode_group_envelope(bytes: &[u8]) -> Result<GroupMessageEnvelope> {
    let mut r = TlvReader::new(bytes);
    let mut version = 0u8;
    let mut group_id = String::new();
    let mut message_id = String::new();
    let mut sender_pubkey = [0u8; 32];
    let mut sender_nickname = String::new();
    let mut timestamp_ms = 0i64;
    let mut reply_to_id = None;
    let mut ttl_after_read_sec = None;
    let mut content_kind = 0u32;
    let mut content_bytes: &[u8] = &[];
    let mut signature = [0u8; 64];
    let mut sender_capabilities = None;

    while let Some((f, wt)) = r.next_field()? {
        match f {
            1 => version = r.read_u8(wt)?,
            2 => group_id = r.read_str(wt)?,
            3 => message_id = r.read_str(wt)?,
            4 => sender_pubkey = r.read_fixed_bytes::<32>(wt)?,
            5 => sender_nickname = r.read_str(wt)?,
            6 => timestamp_ms = r.read_i64(wt)?,
            7 => reply_to_id = Some(r.read_str(wt)?),
            8 => ttl_after_read_sec = Some(r.read_u32(wt)?),
            9 => content_kind = r.read_u32(wt)?,
            10 => content_bytes = r.read_bytes(wt)?,
            11 => signature = r.read_fixed_bytes::<64>(wt)?,
            12 => sender_capabilities = Some(r.read_u32(wt)?),
            _ => r.skip_field(wt)?,
        }
    }
    if version == 0 || content_kind == 0 {
        return Err(RelayError::protocol("malformed group message envelope"));
    }
    let content = decode_group_content(content_kind, content_bytes)?;
    Ok(GroupMessageEnvelope {
        version,
        group_id,
        message_id,
        sender_pubkey,
        sender_nickname,
        timestamp_ms,
        reply_to_id,
        ttl_after_read_sec,
        sender_capabilities,
        content,
        signature,
    })
}

pub fn encode_revoke_canonical(p: &RevokeMessagePayload) -> Vec<u8> {
    let mut w = TlvWriter::with_capacity(192);
    w.write_str(1, "relay-revoke-msg-v1");
    w.write_u8(2, p.version);
    w.write_bytes(3, &p.target_packet_id);
    for pid in &p.also_packet_ids {
        w.write_bytes(4, pid);
    }
    w.write_str(5, &p.target_message_id);
    w.write_str(6, &p.chat_or_group_id);
    w.write_bytes(7, &p.author_pubkey);
    w.write_i64(8, p.timestamp_ms);
    w.into_vec()
}

pub fn encode_revoke_payload(p: &RevokeMessagePayload) -> Vec<u8> {
    let mut w = TlvWriter::with_capacity(256);
    w.write_u8(1, p.version);
    w.write_bytes(2, &p.target_packet_id);
    for pid in &p.also_packet_ids {
        w.write_bytes(3, pid);
    }
    w.write_str(4, &p.target_message_id);
    w.write_str(5, &p.chat_or_group_id);
    w.write_bytes(6, &p.author_pubkey);
    w.write_i64(7, p.timestamp_ms);
    w.write_bytes(8, &p.signature);
    w.into_vec()
}

pub fn decode_revoke_payload(bytes: &[u8]) -> Result<RevokeMessagePayload> {
    let mut r = TlvReader::new(bytes);
    let mut version = 0u8;
    let mut target_packet_id = [0u8; 16];
    let mut also_packet_ids = Vec::new();
    let mut target_message_id = String::new();
    let mut chat_or_group_id = String::new();
    let mut author_pubkey = [0u8; 32];
    let mut timestamp_ms = 0i64;
    let mut signature = [0u8; 64];

    while let Some((f, wt)) = r.next_field()? {
        match f {
            1 => version = r.read_u8(wt)?,
            2 => target_packet_id = r.read_fixed_bytes::<16>(wt)?,
            3 => also_packet_ids.push(r.read_fixed_bytes::<16>(wt)?),
            4 => target_message_id = r.read_str(wt)?,
            5 => chat_or_group_id = r.read_str(wt)?,
            6 => author_pubkey = r.read_fixed_bytes::<32>(wt)?,
            7 => timestamp_ms = r.read_i64(wt)?,
            8 => signature = r.read_fixed_bytes::<64>(wt)?,
            _ => r.skip_field(wt)?,
        }
    }
    if version == 0 {
        return Err(RelayError::protocol("malformed RevokeMessage payload"));
    }
    Ok(RevokeMessagePayload {
        version,
        target_packet_id,
        also_packet_ids,
        target_message_id,
        chat_or_group_id,
        author_pubkey,
        timestamp_ms,
        signature,
    })
}
