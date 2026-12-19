use crate::crypto;
use crate::error::{RelayError, Result};
use crate::models::{
    now_ms, CryptoMode, DecodedWirePacket, FutureTransitPacket, MeshPacket, PacketHeader, WireKind,
    CURRENT_WIRE_VERSION, MAX_PACKET_BYTES, WIRE_MAGIC,
};

use super::{TlvReader, TlvWriter};

pub fn wire_kind_from_u8(v: u8) -> Option<WireKind> {
    match v {
        0 => Some(WireKind::Ack),
        1 => Some(WireKind::Text),
        2 => Some(WireKind::MediaManifest),
        3 => Some(WireKind::MediaChunk),
        4 => Some(WireKind::NoiseHandshake),
        5 => Some(WireKind::SenderKey),
        6 => Some(WireKind::Broadcast),
        7 => Some(WireKind::GroupText),
        8 => Some(WireKind::GroupMessage),
        9 => Some(WireKind::DeleteChat),
        10 => Some(WireKind::KeyRotation),
        11 => Some(WireKind::KeyRevocation),
        12 => Some(WireKind::RevokeMessage),
        13 => Some(WireKind::ReadReceipt),
        14 => Some(WireKind::SetAutoDelete),
        _ => None,
    }
}

pub fn crypto_mode_from_u8(v: u8) -> Option<CryptoMode> {
    match v {
        0 => Some(CryptoMode::Bootstrap),
        1 => Some(CryptoMode::Noise),
        2 => Some(CryptoMode::SignedCleartext),
        3 => Some(CryptoMode::GroupKey),
        _ => None,
    }
}

pub fn encode_packet_header(header: &PacketHeader) -> Vec<u8> {
    let mut w = TlvWriter::with_capacity(192);
    w.write_u8(1, header.wire_version);
    w.write_u8(2, header.kind as u8);
    w.write_bytes(3, &header.packet_id);
    w.write_str(4, &header.sender_id);
    w.write_bytes(5, &header.sender_ed25519);
    w.write_bytes(6, &header.sender_x25519);
    w.write_bytes(7, &header.ephemeral_x25519);
    w.write_bytes(8, &header.recipient_tag);
    w.write_i64(9, header.created_at_ms);
    w.write_i64(10, header.expires_at_ms);
    w.write_u8(11, header.crypto as u8);
    w.write_bytes(12, &header.nonce);
    w.write_u32(13, header.payload_len);
    w.into_vec()
}

pub fn decode_packet_header(bytes: &[u8]) -> Result<PacketHeader> {
    let mut r = TlvReader::new(bytes);
    let mut wire_version = 0u8;
    let mut kind: Option<WireKind> = None;
    let mut packet_id: Option<[u8; 16]> = None;
    let mut sender_id = String::new();
    let mut sender_ed25519 = [0u8; 32];
    let mut sender_x25519 = [0u8; 32];
    let mut ephemeral_x25519 = [0u8; 32];
    let mut recipient_tag = [0u8; 16];
    let mut created_at_ms = 0i64;
    let mut expires_at_ms = 0i64;
    let mut crypto_mode: Option<CryptoMode> = None;
    let mut nonce = [0u8; 12];
    let mut payload_len = 0u32;

    while let Some((field, wt)) = r.next_field()? {
        match field {
            1 => wire_version = r.read_u8(wt)?,
            2 => kind = wire_kind_from_u8(r.read_u8(wt)?),
            3 => packet_id = Some(r.read_fixed_bytes::<16>(wt)?),
            4 => sender_id = r.read_str(wt)?,
            5 => sender_ed25519 = r.read_fixed_bytes::<32>(wt)?,
            6 => sender_x25519 = r.read_fixed_bytes::<32>(wt)?,
            7 => ephemeral_x25519 = r.read_fixed_bytes::<32>(wt)?,
            8 => recipient_tag = r.read_fixed_bytes::<16>(wt)?,
            9 => created_at_ms = r.read_i64(wt)?,
            10 => expires_at_ms = r.read_i64(wt)?,
            11 => crypto_mode = crypto_mode_from_u8(r.read_u8(wt)?),
            12 => nonce = r.read_fixed_bytes::<12>(wt)?,
            13 => payload_len = r.read_u32(wt)?,
            _ => r.skip_field(wt)?,
        }
    }

    if wire_version == 0 {
        return Err(RelayError::protocol("missing or zero wire_version"));
    }
    Ok(PacketHeader {
        wire_version,
        kind: kind.ok_or_else(|| RelayError::protocol("unknown WireKind"))?,
        packet_id: packet_id.ok_or_else(|| RelayError::protocol("missing packet_id"))?,
        sender_id,
        sender_ed25519,
        sender_x25519,
        ephemeral_x25519,
        recipient_tag,
        created_at_ms,
        expires_at_ms,
        crypto: crypto_mode.ok_or_else(|| RelayError::protocol("unknown CryptoMode"))?,
        nonce,
        payload_len,
    })
}

struct FutureHeaderFields {
    wire_version: u8,
    packet_id: [u8; 16],
    payload_len: Option<u32>,
    kind_label: String,
    sender_ed25519: [u8; 32],
    recipient_tag: [u8; 16],
    expires_at_ms: i64,
}

fn peek_future_header(bytes: &[u8]) -> Result<FutureHeaderFields> {
    let mut r = TlvReader::new(bytes);
    let mut wire_version = 0u8;
    let mut packet_id: Option<[u8; 16]> = None;
    let mut payload_len: Option<u32> = None;
    let mut kind_u8: Option<u8> = None;
    let mut sender_ed25519 = [0u8; 32];
    let mut recipient_tag = [0u8; 16];
    let mut expires_at_ms: Option<i64> = None;

    while let Some((field, wt)) = r.next_field()? {
        match field {
            1 => wire_version = r.read_u8(wt)?,
            2 => kind_u8 = Some(r.read_u8(wt)?),
            3 => packet_id = Some(r.read_fixed_bytes::<16>(wt)?),
            5 => {
                if let Ok(arr) = r.read_fixed_bytes::<32>(wt) {
                    sender_ed25519 = arr;
                }
            }
            8 => {
                if let Ok(arr) = r.read_fixed_bytes::<16>(wt) {
                    recipient_tag = arr;
                }
            }
            10 => expires_at_ms = Some(r.read_i64(wt)?),
            13 => payload_len = Some(r.read_u32(wt)?),
            _ => r.skip_field(wt)?,
        }
    }

    if wire_version == 0 {
        return Err(RelayError::protocol("missing or zero wire_version"));
    }
    let kind_label = kind_u8
        .and_then(wire_kind_from_u8)
        .map(|k| k.as_str().to_string())
        .unwrap_or_else(|| format!("FUTURE_V{wire_version}"));
    Ok(FutureHeaderFields {
        wire_version,
        packet_id: packet_id.ok_or_else(|| RelayError::protocol("missing packet_id"))?,
        payload_len,
        kind_label,
        sender_ed25519,
        recipient_tag,
        expires_at_ms: expires_at_ms.unwrap_or_else(|| now_ms() + 48 * 60 * 60 * 1000),
    })
}

pub fn encode_mesh_packet(packet: &MeshPacket) -> Result<Vec<u8>> {
    let header_bytes = encode_packet_header(&packet.header);
    let mut w = TlvWriter::with_capacity(header_bytes.len() + packet.payload.len() + 96);
    w.write_bytes(1, &header_bytes);
    w.write_bytes(2, &packet.payload);
    w.write_u8(3, packet.ttl);
    w.write_bytes(4, &packet.signature);
    w.write_u64(5, packet.pow_nonce);
    let body = w.into_vec();
    if body.len() > MAX_PACKET_BYTES {
        return Err(RelayError::protocol("packet exceeds the maximum wire size"));
    }
    let mut out = Vec::with_capacity(WIRE_MAGIC.len() + body.len());
    out.extend_from_slice(WIRE_MAGIC);
    out.extend_from_slice(&body);
    Ok(out)
}

pub fn encode_mesh_signing_bytes(packet: &MeshPacket) -> Vec<u8> {
    let header_bytes = encode_packet_header(&packet.header);
    let mut w = TlvWriter::with_capacity(header_bytes.len() + packet.payload.len() + 32);
    w.write_bytes(1, WIRE_MAGIC);
    w.write_bytes(2, &header_bytes);
    w.write_bytes(3, &packet.payload);
    w.into_vec()
}

pub fn decode_wire_packet(bytes: &[u8]) -> Result<DecodedWirePacket> {
    if bytes.len() < WIRE_MAGIC.len() || &bytes[..WIRE_MAGIC.len()] != WIRE_MAGIC {
        return Err(RelayError::protocol("bad relay magic"));
    }
    if bytes.len() > MAX_PACKET_BYTES + WIRE_MAGIC.len() {
        return Err(RelayError::protocol("packet exceeds the maximum wire size"));
    }
    let mut r = TlvReader::new(&bytes[WIRE_MAGIC.len()..]);
    let mut header_bytes: Option<&[u8]> = None;
    let mut payload: Option<&[u8]> = None;
    let mut ttl = 0u8;
    let mut has_ttl = false;
    let mut signature = [0u8; 64];
    let mut pow_nonce = 0u64;

    while let Some((field, wt)) = r.next_field()? {
        match field {
            1 => header_bytes = Some(r.read_bytes(wt)?),
            2 => payload = Some(r.read_bytes(wt)?),
            3 => {
                ttl = r.read_u8(wt)?;
                has_ttl = true;
            }
            4 => signature = r.read_fixed_bytes::<64>(wt)?,
            5 => pow_nonce = r.read_u64(wt)?,
            _ => r.skip_field(wt)?,
        }
    }

    let hdr_slice = header_bytes.ok_or_else(|| RelayError::protocol("missing packet header"))?;
    let payload_vec = payload.unwrap_or(&[]).to_vec();
    let future_fields = peek_future_header(hdr_slice)?;

    if future_fields.wire_version > CURRENT_WIRE_VERSION {
        if !has_ttl {
            return Err(RelayError::protocol("future packet missing ttl"));
        }
        if let Some(expected_len) = future_fields.payload_len {
            if payload_vec.len() != expected_len as usize {
                return Err(RelayError::protocol(
                    "future packet payload length mismatch",
                ));
            }
        }
        if !crypto::is_valid_padding_bucket(payload_vec.len()) {
            return Err(RelayError::protocol(
                "future packet has invalid size bucket",
            ));
        }
        return Ok(DecodedWirePacket::FutureTransit(FutureTransitPacket {
            wire_version: future_fields.wire_version,
            packet_id: future_fields.packet_id,
            ttl,
            payload_len: payload_vec.len(),
            kind_label: future_fields.kind_label,
            sender_ed25519: future_fields.sender_ed25519,
            recipient_tag: future_fields.recipient_tag,
            expires_at_ms: future_fields.expires_at_ms,
            raw_bytes: bytes.to_vec(),
        }));
    }

    let header = decode_packet_header(hdr_slice)?;
    if payload_vec.len() != header.payload_len as usize {
        return Err(RelayError::protocol("payload length mismatch"));
    }
    Ok(DecodedWirePacket::Current(MeshPacket {
        header,
        payload: payload_vec,
        ttl,
        signature,
        pow_nonce,
    }))
}

pub fn encode_noise_handshake_payload(wire_version: u8, capabilities: u32) -> Vec<u8> {
    let mut w = TlvWriter::with_capacity(16);
    w.write_u8(1, wire_version);
    w.write_u32(2, capabilities);
    w.into_vec()
}

pub fn decode_noise_handshake_payload(bytes: &[u8]) -> Result<(u8, u32)> {
    let mut r = TlvReader::new(bytes);
    let mut wire_version = 1u8;
    let mut capabilities = 0u32;
    while let Some((field, wt)) = r.next_field()? {
        match field {
            1 => wire_version = r.read_u8(wt)?,
            2 => capabilities = r.read_u32(wt)?,
            _ => r.skip_field(wt)?,
        }
    }
    Ok((wire_version, capabilities))
}
