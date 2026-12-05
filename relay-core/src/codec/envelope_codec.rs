use crate::error::{RelayError, Result};
use crate::models::{Envelope, EnvelopeBody};

use super::cert_codec::{
    decode_key_revocation_cert, decode_key_rotation_cert, decode_media_manifest,
    decode_member_descriptor, encode_key_revocation_cert, encode_key_rotation_cert,
    encode_media_manifest, encode_member_descriptor,
};
use super::{TlvReader, TlvWriter};

fn encode_envelope_body(body: &EnvelopeBody) -> (u32, Vec<u8>) {
    let mut w = TlvWriter::with_capacity(128);
    let kind = match body {
        EnvelopeBody::Ack { ack_for_message_id } => {
            w.write_str(1, ack_for_message_id);
            1
        }
        EnvelopeBody::Text {
            text,
            reply_to,
            ttl_after_read_sec,
        } => {
            w.write_str(1, text);
            w.write_optional_str(2, reply_to.as_deref());
            w.write_optional_u32(3, *ttl_after_read_sec);
            2
        }
        EnvelopeBody::MediaManifest {
            manifest,
            caption,
            reply_to,
            ttl_after_read_sec,
        } => {
            w.write_bytes(1, &encode_media_manifest(manifest));
            w.write_str(2, caption);
            w.write_optional_str(3, reply_to.as_deref());
            w.write_optional_u32(4, *ttl_after_read_sec);
            3
        }
        EnvelopeBody::MediaChunk {
            media_id,
            index,
            total,
            data,
        } => {
            w.write_str(1, media_id);
            w.write_u32(2, *index);
            w.write_u32(3, *total);
            w.write_bytes(4, data);
            4
        }
        EnvelopeBody::Noise { step, data } => {
            w.write_u8(1, *step);
            w.write_bytes(2, data);
            5
        }
        EnvelopeBody::SenderKey {
            chat_id,
            title,
            epoch,
            key,
            members,
        } => {
            w.write_str(1, chat_id);
            w.write_str(2, title);
            w.write_u64(3, *epoch);
            w.write_bytes(4, key);
            for m in members {
                w.write_bytes(5, &encode_member_descriptor(m));
            }
            6
        }
        EnvelopeBody::GroupText {
            chat_id,
            nonce,
            ciphertext,
        } => {
            w.write_str(1, chat_id);
            w.write_bytes(2, nonce);
            w.write_bytes(3, ciphertext);
            7
        }
        EnvelopeBody::Broadcast { text, reply_to } => {
            w.write_str(1, text);
            w.write_optional_str(2, reply_to.as_deref());
            8
        }
        EnvelopeBody::DeleteChat { chat_id } => {
            w.write_str(1, chat_id);
            9
        }
        EnvelopeBody::KeyRotation { cert, chain } => {
            w.write_bytes(1, &encode_key_rotation_cert(cert));
            for item in chain {
                w.write_bytes(2, &encode_key_rotation_cert(item));
            }
            10
        }
        EnvelopeBody::KeyRevocation { cert } => {
            w.write_bytes(1, &encode_key_revocation_cert(cert));
            11
        }
        EnvelopeBody::GroupSenderChain {
            chat_id,
            epoch,
            chain_index,
            chain_key,
        } => {
            w.write_str(1, chat_id);
            w.write_u64(2, *epoch);
            w.write_u32(3, *chain_index);
            w.write_bytes(4, chain_key);
            12
        }
        EnvelopeBody::ReadReceipt { message_ids } => {
            w.write_repeated_str(1, message_ids);
            13
        }
        EnvelopeBody::SetAutoDelete { chat_id, seconds } => {
            w.write_str(1, chat_id);
            w.write_optional_u32(2, *seconds);
            14
        }
        EnvelopeBody::Unknown { kind, raw } => {
            return (*kind, raw.clone());
        }
    };
    (kind, w.into_vec())
}

fn decode_envelope_body(kind: u32, bytes: &[u8]) -> Result<EnvelopeBody> {
    let mut r = TlvReader::new(bytes);
    match kind {
        1 => {
            let mut ack_for_message_id = String::new();
            while let Some((f, wt)) = r.next_field()? {
                match f {
                    1 => ack_for_message_id = r.read_str(wt)?,
                    _ => r.skip_field(wt)?,
                }
            }
            Ok(EnvelopeBody::Ack { ack_for_message_id })
        }
        2 => {
            let mut text = String::new();
            let mut reply_to = None;
            let mut ttl_after_read_sec = None;
            while let Some((f, wt)) = r.next_field()? {
                match f {
                    1 => text = r.read_str(wt)?,
                    2 => reply_to = Some(r.read_str(wt)?),
                    3 => ttl_after_read_sec = Some(r.read_u32(wt)?),
                    _ => r.skip_field(wt)?,
                }
            }
            Ok(EnvelopeBody::Text {
                text,
                reply_to,
                ttl_after_read_sec,
            })
        }
        3 => {
            let mut manifest = None;
            let mut caption = String::new();
            let mut reply_to = None;
            let mut ttl_after_read_sec = None;
            while let Some((f, wt)) = r.next_field()? {
                match f {
                    1 => manifest = Some(decode_media_manifest(r.read_bytes(wt)?)?),
                    2 => caption = r.read_str(wt)?,
                    3 => reply_to = Some(r.read_str(wt)?),
                    4 => ttl_after_read_sec = Some(r.read_u32(wt)?),
                    _ => r.skip_field(wt)?,
                }
            }
            Ok(EnvelopeBody::MediaManifest {
                manifest: manifest
                    .ok_or_else(|| RelayError::protocol("MediaManifest missing manifest"))?,
                caption,
                reply_to,
                ttl_after_read_sec,
            })
        }
        4 => {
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
            Ok(EnvelopeBody::MediaChunk {
                media_id,
                index,
                total,
                data,
            })
        }
        5 => {
            let mut step = 0u8;
            let mut data = Vec::new();
            while let Some((f, wt)) = r.next_field()? {
                match f {
                    1 => step = r.read_u8(wt)?,
                    2 => data = r.read_bytes(wt)?.to_vec(),
                    _ => r.skip_field(wt)?,
                }
            }
            Ok(EnvelopeBody::Noise { step, data })
        }
        6 => {
            let mut chat_id = String::new();
            let mut title = String::new();
            let mut epoch = 0u64;
            let mut key = [0u8; 32];
            let mut members = Vec::new();
            while let Some((f, wt)) = r.next_field()? {
                match f {
                    1 => chat_id = r.read_str(wt)?,
                    2 => title = r.read_str(wt)?,
                    3 => epoch = r.read_u64(wt)?,
                    4 => key = r.read_fixed_bytes::<32>(wt)?,
                    5 => members.push(decode_member_descriptor(r.read_bytes(wt)?)?),
                    _ => r.skip_field(wt)?,
                }
            }
            Ok(EnvelopeBody::SenderKey {
                chat_id,
                title,
                epoch,
                key,
                members,
            })
        }
        7 => {
            let mut chat_id = String::new();
            let mut nonce = [0u8; 12];
            let mut ciphertext = Vec::new();
            while let Some((f, wt)) = r.next_field()? {
                match f {
                    1 => chat_id = r.read_str(wt)?,
                    2 => nonce = r.read_fixed_bytes::<12>(wt)?,
                    3 => ciphertext = r.read_bytes(wt)?.to_vec(),
                    _ => r.skip_field(wt)?,
                }
            }
            Ok(EnvelopeBody::GroupText {
                chat_id,
                nonce,
                ciphertext,
            })
        }
        8 => {
            let mut text = String::new();
            let mut reply_to = None;
            while let Some((f, wt)) = r.next_field()? {
                match f {
                    1 => text = r.read_str(wt)?,
                    2 => reply_to = Some(r.read_str(wt)?),
                    _ => r.skip_field(wt)?,
                }
            }
            Ok(EnvelopeBody::Broadcast { text, reply_to })
        }
        9 => {
            let mut chat_id = String::new();
            while let Some((f, wt)) = r.next_field()? {
                match f {
                    1 => chat_id = r.read_str(wt)?,
                    _ => r.skip_field(wt)?,
                }
            }
            Ok(EnvelopeBody::DeleteChat { chat_id })
        }
        10 => {
            let mut cert = None;
            let mut chain = Vec::new();
            while let Some((f, wt)) = r.next_field()? {
                match f {
                    1 => cert = Some(decode_key_rotation_cert(r.read_bytes(wt)?)?),
                    2 => chain.push(decode_key_rotation_cert(r.read_bytes(wt)?)?),
                    _ => r.skip_field(wt)?,
                }
            }
            Ok(EnvelopeBody::KeyRotation {
                cert: cert.ok_or_else(|| RelayError::protocol("KeyRotation missing cert"))?,
                chain,
            })
        }
        11 => {
            let mut cert = None;
            while let Some((f, wt)) = r.next_field()? {
                match f {
                    1 => cert = Some(decode_key_revocation_cert(r.read_bytes(wt)?)?),
                    _ => r.skip_field(wt)?,
                }
            }
            Ok(EnvelopeBody::KeyRevocation {
                cert: cert.ok_or_else(|| RelayError::protocol("KeyRevocation missing cert"))?,
            })
        }
        12 => {
            let mut chat_id = String::new();
            let mut epoch = 0u64;
            let mut chain_index = 0u32;
            let mut chain_key = [0u8; 32];
            while let Some((f, wt)) = r.next_field()? {
                match f {
                    1 => chat_id = r.read_str(wt)?,
                    2 => epoch = r.read_u64(wt)?,
                    3 => chain_index = r.read_u32(wt)?,
                    4 => chain_key = r.read_fixed_bytes::<32>(wt)?,
                    _ => r.skip_field(wt)?,
                }
            }
            Ok(EnvelopeBody::GroupSenderChain {
                chat_id,
                epoch,
                chain_index,
                chain_key,
            })
        }
        13 => {
            let mut message_ids = Vec::new();
            while let Some((f, wt)) = r.next_field()? {
                match f {
                    1 => message_ids.push(r.read_str(wt)?),
                    _ => r.skip_field(wt)?,
                }
            }
            Ok(EnvelopeBody::ReadReceipt { message_ids })
        }
        14 => {
            let mut chat_id = String::new();
            let mut seconds = None;
            while let Some((f, wt)) = r.next_field()? {
                match f {
                    1 => chat_id = r.read_str(wt)?,
                    2 => seconds = Some(r.read_u32(wt)?),
                    _ => r.skip_field(wt)?,
                }
            }
            Ok(EnvelopeBody::SetAutoDelete { chat_id, seconds })
        }
        other => Ok(EnvelopeBody::Unknown {
            kind: other,
            raw: bytes.to_vec(),
        }),
    }
}

pub fn encode_envelope(env: &Envelope) -> Vec<u8> {
    let (body_kind, body_bytes) = encode_envelope_body(&env.body);
    let mut w = TlvWriter::with_capacity(body_bytes.len() + 160);
    w.write_u8(1, env.version);
    w.write_str(2, &env.sender_id);
    w.write_str(3, &env.sender_name);
    w.write_str(4, &env.message_id);
    w.write_str(5, &env.chat_id);
    w.write_i64(6, env.timestamp_ms);
    w.write_u32(7, body_kind);
    w.write_bytes(8, &body_bytes);
    w.into_vec()
}

pub fn decode_envelope(bytes: &[u8]) -> Result<Envelope> {
    let mut r = TlvReader::new(bytes);
    let mut version = 0u8;
    let mut sender_id = String::new();
    let mut sender_name = String::new();
    let mut message_id = String::new();
    let mut chat_id = String::new();
    let mut timestamp_ms = 0i64;
    let mut body_kind = 0u32;
    let mut body_bytes: &[u8] = &[];

    while let Some((f, wt)) = r.next_field()? {
        match f {
            1 => version = r.read_u8(wt)?,
            2 => sender_id = r.read_str(wt)?,
            3 => sender_name = r.read_str(wt)?,
            4 => message_id = r.read_str(wt)?,
            5 => chat_id = r.read_str(wt)?,
            6 => timestamp_ms = r.read_i64(wt)?,
            7 => body_kind = r.read_u32(wt)?,
            8 => body_bytes = r.read_bytes(wt)?,
            _ => r.skip_field(wt)?,
        }
    }
    if version == 0 || body_kind == 0 {
        return Err(RelayError::protocol("malformed application envelope"));
    }
    let body = decode_envelope_body(body_kind, body_bytes)?;
    Ok(Envelope {
        version,
        sender_id,
        sender_name,
        message_id,
        chat_id,
        timestamp_ms,
        body,
    })
}
