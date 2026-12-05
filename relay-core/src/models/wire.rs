use serde::{Deserialize, Serialize};

use crate::error::{RelayError, Result};

use super::{
    sig64_serde, FRAME_MAGIC, FRAME_OVERHEAD, MAX_FRAME_BYTES, MAX_PACKET_BYTES,
    OUTBOX_PRIORITY_ACK, OUTBOX_PRIORITY_CHUNK, OUTBOX_PRIORITY_MANIFEST, OUTBOX_PRIORITY_TEXT,
    PROTOCOL_VERSION, WIRE_MAGIC,
};

// ---------------------------------------------------------------------------
// Wire protocol
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
pub enum WireKind {
    Ack = 0,
    Text = 1,
    MediaManifest = 2,
    MediaChunk = 3,
    NoiseHandshake = 4,
    SenderKey = 5,
    Broadcast = 6,
    GroupText = 7,
    GroupMessage = 8,
    DeleteChat = 9,
    KeyRotation = 10,
    KeyRevocation = 11,
    RevokeMessage = 12,
    ReadReceipt = 13,
    SetAutoDelete = 14,
}

pub type MeshPacketType = WireKind;

impl WireKind {
    pub fn priority(self) -> u8 {
        match self {
            Self::Ack
            | Self::NoiseHandshake
            | Self::DeleteChat
            | Self::KeyRotation
            | Self::KeyRevocation
            | Self::RevokeMessage
            | Self::ReadReceipt
            | Self::SetAutoDelete => OUTBOX_PRIORITY_ACK,
            Self::Text
            | Self::Broadcast
            | Self::GroupText
            | Self::SenderKey
            | Self::GroupMessage => OUTBOX_PRIORITY_TEXT,
            Self::MediaManifest => OUTBOX_PRIORITY_MANIFEST,
            Self::MediaChunk => OUTBOX_PRIORITY_CHUNK,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ack => "ACK",
            Self::Text => "TEXT",
            Self::MediaManifest => "MEDIA_MANIFEST",
            Self::MediaChunk => "MEDIA_CHUNK",
            Self::NoiseHandshake => "NOISE",
            Self::SenderKey => "SENDER_KEY",
            Self::Broadcast => "BROADCAST",
            Self::GroupText => "GROUP_TEXT",
            Self::GroupMessage => "GROUP_MESSAGE",
            Self::DeleteChat => "DELETE_CHAT",
            Self::KeyRotation => "KEY_ROTATION",
            Self::KeyRevocation => "KEY_REVOCATION",
            Self::RevokeMessage => "REVOKE_MSG",
            Self::ReadReceipt => "READ_RECEIPT",
            Self::SetAutoDelete => "SET_AUTO_DELETE",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CryptoMode {
    /// X25519 bootstrap secret + HKDF-SHA256 + ChaCha20-Poly1305.
    Bootstrap = 0,
    /// Noise transport state (forward secret after Noise_XX).
    Noise = 1,
    /// Publicly signed cleartext used only by the "nearby" broadcast room.
    SignedCleartext = 2,
    /// Shared symmetric group_key + ChaCha20-Poly1305 + inner Ed25519 signature.
    GroupKey = 3,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PacketHeader {
    pub version: u8,
    pub kind: WireKind,
    pub packet_id: [u8; 16],
    pub sender_id: String,
    pub sender_ed25519: [u8; 32],
    pub sender_x25519: [u8; 32],
    /// One-time X25519 public key. Together with the recipient static key it
    /// produces an unlinkable routing tag and an ephemeral ECDH secret.
    pub ephemeral_x25519: [u8; 32],
    pub recipient_tag: [u8; 16],
    pub created_at_ms: i64,
    pub expires_at_ms: i64,
    pub crypto: CryptoMode,
    pub nonce: [u8; 12],
    pub payload_len: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MeshPacket {
    pub header: PacketHeader,
    pub payload: Vec<u8>,
    /// Unsigned hop budget. Relays may decrement it without possessing the
    /// author's signing key. Replay protection comes from the packet-id bloom
    /// filter and the signed expiry timestamp.
    pub ttl: u8,
    #[serde(with = "sig64_serde")]
    pub signature: [u8; 64],
    pub pow_nonce: u64,
}

impl MeshPacket {
    pub fn encode(&self) -> Result<Vec<u8>> {
        let body = bincode::serialize(self)?;
        if body.len() > MAX_PACKET_BYTES {
            return Err(RelayError::protocol("packet exceeds the maximum wire size"));
        }
        let mut out = Vec::with_capacity(WIRE_MAGIC.len() + body.len());
        out.extend_from_slice(WIRE_MAGIC);
        out.extend_from_slice(&body);
        Ok(out)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        if bytes.len() < WIRE_MAGIC.len() || &bytes[..WIRE_MAGIC.len()] != WIRE_MAGIC {
            return Err(RelayError::protocol("bad relay magic"));
        }
        if bytes.len() > MAX_PACKET_BYTES + WIRE_MAGIC.len() {
            return Err(RelayError::protocol("packet exceeds the maximum wire size"));
        }
        let packet: Self = bincode::deserialize(&bytes[WIRE_MAGIC.len()..])?;
        if packet.header.version != PROTOCOL_VERSION {
            return Err(RelayError::protocol(format!(
                "unsupported protocol version {}",
                packet.header.version
            )));
        }
        if packet.payload.len() != packet.header.payload_len as usize {
            return Err(RelayError::protocol("payload length mismatch"));
        }
        Ok(packet)
    }

    /// Bytes covered by the Ed25519 signature. The PoW nonce is intentionally
    /// not signed: it is a transport-level anti-abuse stamp.
    pub fn signing_bytes(&self) -> Result<Vec<u8>> {
        #[derive(Serialize)]
        struct Signed<'a> {
            magic: [u8; 4],
            header: &'a PacketHeader,
            payload: &'a [u8],
        }
        Ok(bincode::serialize(&Signed {
            magic: *WIRE_MAGIC,
            header: &self.header,
            payload: &self.payload,
        })?)
    }

    pub fn packet_id_hex(&self) -> String {
        hex::encode(self.header.packet_id)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FrameHeader {
    pub packet_id: [u8; 16],
    /// Byte offset inside the complete packet. Offset-based framing lets BLE
    /// and Wi-Fi Direct fragment different parts of the same packet without
    /// corrupting each other's reassembly.
    pub offset: u32,
    pub total_len: u32,
}

pub fn encode_frame(packet_id: [u8; 16], offset: u32, total_len: u32, data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(FRAME_OVERHEAD + data.len());
    out.extend_from_slice(FRAME_MAGIC);
    out.push(PROTOCOL_VERSION);
    out.extend_from_slice(&packet_id);
    out.extend_from_slice(&offset.to_be_bytes());
    out.extend_from_slice(&total_len.to_be_bytes());
    out.extend_from_slice(data);
    out
}

pub fn decode_frame(bytes: &[u8]) -> Option<(FrameHeader, &[u8])> {
    if bytes.len() < FRAME_OVERHEAD || &bytes[..2] != FRAME_MAGIC || bytes[2] != PROTOCOL_VERSION {
        return None;
    }
    let mut packet_id = [0u8; 16];
    packet_id.copy_from_slice(&bytes[3..19]);
    let offset = u32::from_be_bytes([bytes[19], bytes[20], bytes[21], bytes[22]]);
    let total_len = u32::from_be_bytes([bytes[23], bytes[24], bytes[25], bytes[26]]);
    let data = &bytes[FRAME_OVERHEAD..];
    if total_len == 0
        || data.is_empty()
        || offset as usize + data.len() > total_len as usize
        || total_len as usize > MAX_PACKET_BYTES
    {
        return None;
    }
    Some((
        FrameHeader {
            packet_id,
            offset,
            total_len,
        },
        data,
    ))
}

/// Split a complete packet into MTU-sized frames. A frame includes 27 bytes of
/// framing overhead, so a 4 KiB BLE MTU yields ~4069 bytes of payload.
pub fn fragment_packet(packet: &[u8], max_mtu: u32) -> Result<Vec<Vec<u8>>> {
    let mtu = max_mtu.clamp(64, MAX_FRAME_BYTES) as usize;
    let chunk = mtu.saturating_sub(FRAME_OVERHEAD).max(32);
    let packet_id = MeshPacket::decode(packet)
        .map(|p| p.header.packet_id)
        .map_err(|_| RelayError::protocol("cannot fragment an invalid packet"))?;
    let total_len = packet.len() as u32;
    let mut out = Vec::new();
    let mut offset = 0usize;
    while offset < packet.len() {
        let end = (offset + chunk).min(packet.len());
        out.push(encode_frame(
            packet_id,
            offset as u32,
            total_len,
            &packet[offset..end],
        ));
        offset = end;
    }
    Ok(out)
}
