use serde::{Deserialize, Serialize};

use crate::error::{RelayError, Result};

pub const PROTOCOL_VERSION: u8 = 1;
pub const WIRE_MAGIC: &[u8; 4] = b"RLY1";
pub const FRAME_MAGIC: &[u8; 2] = b"RF";
pub const FRAME_OVERHEAD: usize = 27;
pub const BROADCAST_CHAT_ID: &str = "nearby";
pub const BROADCAST_TAG: [u8; 16] = *b"RELAY-NEARBY-v01";
pub const MAX_PACKET_BYTES: usize = 1_048_576;
pub const MAX_FRAME_BYTES: u32 = 262_144;
pub const OUTBOX_PRIORITY_ACK: u8 = 0;
pub const OUTBOX_PRIORITY_TEXT: u8 = 1;
pub const OUTBOX_PRIORITY_MANIFEST: u8 = 2;
pub const OUTBOX_PRIORITY_CHUNK: u8 = 3;

// ---------------------------------------------------------------------------
// FFI value types
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum MediaType {
    Image,
    Voice,
    File,
}

impl MediaType {
    pub fn mime_hint(self) -> &'static str {
        match self {
            Self::Image => "image/webp",
            Self::Voice => "audio/mp4",
            Self::File => "application/octet-stream",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum MessageKind {
    Text,
    Image,
    Voice,
    File,
    System,
    Broadcast,
}

impl MessageKind {
    pub fn from_media(media: MediaType) -> Self {
        match media {
            MediaType::Image => Self::Image,
            MediaType::Voice => Self::Voice,
            MediaType::File => Self::File,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum MessageStatus {
    /// Waiting in the local durable queue.
    Queued,
    /// Handed to at least one radio neighbour.
    Sent,
    /// A signed end-to-end ACK arrived from the recipient.
    Delivered,
    /// Permanently failed (missing file, malformed packet, ...).
    Failed,
    /// Incoming message already stored locally.
    Received,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, uniffi::Enum)]
pub enum ChatKind {
    Direct,
    Group,
    Broadcast,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct IdentityInfo {
    pub user_id: String,
    pub nickname: String,
    pub ed25519_public_key: Vec<u8>,
    pub x25519_public_key: Vec<u8>,
    pub revocation_public_key: Vec<u8>,
    pub rotation_seq: u64,
    pub qr_payload: String,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Contact {
    pub id: String,
    pub nickname: String,
    pub user_id: String,
    pub ed25519_public_key: Vec<u8>,
    pub x25519_public_key: Vec<u8>,
    pub revocation_public_key: Option<Vec<u8>>,
    pub direct_chat_id: String,
    pub verified: bool,
    pub key_changed_warning: bool,
    pub revoked: bool,
    pub rotation_seq: u64,
    pub added_at_ms: i64,
    pub last_seen_ms: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum QrContactStatus {
    NewContact,
    MatchesVerified,
    NeedsVerification,
    KeyChanged,
    KeyRevoked,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct QrInspection {
    pub status: QrContactStatus,
    pub nickname: String,
    pub new_user_id: String,
    pub old_user_id: Option<String>,
    pub old_fingerprint: Option<String>,
    pub new_fingerprint: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ChatMigration {
    pub old_chat_id: String,
    pub new_chat_id: String,
}

#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct PeerReputationInfo {
    pub peer_id: String,
    pub score: f64,
    pub forwarded_count: u64,
    pub acked_count: u64,
    pub drop_count: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MediaInfo {
    pub id: String,
    pub media_type: MediaType,
    pub mime_type: String,
    pub file_name: String,
    pub file_path: Option<String>,
    pub size_bytes: u64,
    pub duration_ms: Option<u32>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub chunk_size: u32,
    pub total_chunks: u32,
    pub received_chunks: u32,
    pub complete: bool,
    pub sha256_hex: String,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct Message {
    pub id: String,
    pub chat_id: String,
    pub sender_id: String,
    pub sender_name: String,
    pub kind: MessageKind,
    pub text: String,
    pub media: Option<MediaInfo>,
    pub reply_to_id: Option<String>,
    pub status: MessageStatus,
    pub is_outgoing: bool,
    pub timestamp_ms: i64,
    pub delivered_at_ms: Option<i64>,
    pub packet_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct GroupInfo {
    pub group_id: String,
    pub name: String,
    pub group_key: Vec<u8>,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct ChatSummary {
    pub id: String,
    pub title: String,
    pub kind: ChatKind,
    pub last_message_preview: String,
    pub last_message_at_ms: i64,
    pub unread_count: u32,
    pub member_count: u32,
    pub nearby_member_count: u32,
    pub can_delete: bool,
    pub ttl: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct OutboundPacket {
    pub packet_id: String,
    pub peer_id: String,
    pub bytes: Vec<u8>,
    pub kind: String,
    pub priority: u8,
    pub frame_index: u32,
    pub frame_total: u32,
    pub created_at_ms: i64,
    pub target_peers: Vec<String>,
    pub jitter_delay_ms: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct DeliveryReceipt {
    pub message_id: String,
    pub chat_id: String,
    pub status: MessageStatus,
    pub timestamp_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct MediaProgress {
    pub message_id: String,
    pub media_id: String,
    pub received_chunks: u32,
    pub total_chunks: u32,
    pub complete: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct PeerObservation {
    pub peer_id: String,
    pub nickname: String,
    pub rssi_dbm: i32,
    pub last_seen_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, uniffi::Record)]
pub struct EngineEvents {
    pub messages: Vec<Message>,
    pub receipts: Vec<DeliveryReceipt>,
    pub media_progress: Vec<MediaProgress>,
    pub peers: Vec<PeerObservation>,
    pub deleted_chat_ids: Vec<String>,
    pub migrated_chats: Vec<ChatMigration>,
    pub warnings: Vec<String>,
}

impl EngineEvents {
    pub fn merge(&mut self, mut other: EngineEvents) {
        self.messages.append(&mut other.messages);
        self.receipts.append(&mut other.receipts);
        self.media_progress.append(&mut other.media_progress);
        self.peers.append(&mut other.peers);
        self.deleted_chat_ids.append(&mut other.deleted_chat_ids);
        self.migrated_chats.append(&mut other.migrated_chats);
        self.warnings.append(&mut other.warnings);
    }

    pub fn warn(&mut self, message: impl Into<String>) {
        self.warnings.push(message.into());
    }
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct RelayStats {
    pub user_id: Option<String>,
    pub outbox_packets: u64,
    pub relay_pool_packets: u64,
    pub relay_pool_bytes: u64,
    pub relay_pool_quota_bytes: u64,
    pub contacts: u64,
    pub messages: u64,
    pub active_sessions: u32,
    pub seen_packets: u64,
    pub pow_difficulty_bits: u32,
    pub transit_pow_difficulty_bits: u32,
}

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
}

pub type MeshPacketType = WireKind;

impl WireKind {
    pub fn priority(self) -> u8 {
        match self {
            Self::Ack
            | Self::NoiseHandshake
            | Self::DeleteChat
            | Self::KeyRotation
            | Self::KeyRevocation => OUTBOX_PRIORITY_ACK,
            Self::Text | Self::Broadcast | Self::GroupText | Self::SenderKey | Self::GroupMessage => {
                OUTBOX_PRIORITY_TEXT
            }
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

// ---------------------------------------------------------------------------
// Encrypted application envelope
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Envelope {
    pub version: u8,
    pub sender_id: String,
    pub sender_name: String,
    pub message_id: String,
    pub chat_id: String,
    pub timestamp_ms: i64,
    pub body: EnvelopeBody,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum EnvelopeBody {
    Ack {
        ack_for_message_id: String,
    },
    Text {
        text: String,
        reply_to: Option<String>,
    },
    MediaManifest {
        manifest: MediaManifest,
        caption: String,
        reply_to: Option<String>,
    },
    MediaChunk {
        media_id: String,
        index: u32,
        total: u32,
        data: Vec<u8>,
    },
    Noise {
        step: u8,
        data: Vec<u8>,
    },
    SenderKey {
        chat_id: String,
        title: String,
        epoch: u64,
        key: [u8; 32],
        members: Vec<MemberDescriptor>,
    },
    GroupText {
        chat_id: String,
        nonce: [u8; 12],
        ciphertext: Vec<u8>,
    },
    Broadcast {
        text: String,
        reply_to: Option<String>,
    },
    DeleteChat {
        chat_id: String,
    },
    KeyRotation {
        cert: KeyRotationCert,
        chain: Vec<KeyRotationCert>,
    },
    KeyRevocation {
        cert: KeyRevocationCert,
    },
    GroupSenderChain {
        chat_id: String,
        epoch: u64,
        chain_index: u32,
        chain_key: [u8; 32],
    },
}

/// Cross-signing certificate proving continuity from `old_ed25519` to `new_ed25519`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyRotationCert {
    pub version: u8,
    pub old_ed25519: [u8; 32],
    pub new_ed25519: [u8; 32],
    pub new_x25519: [u8; 32],
    pub nickname: String,
    pub rotated_at_ms: i64,
    pub seq: u64,
    #[serde(with = "sig64_serde")]
    pub sig_by_old: [u8; 64],
    #[serde(with = "sig64_serde")]
    pub sig_by_new: [u8; 64],
}

impl KeyRotationCert {
    pub fn canonical_bytes(&self) -> Result<Vec<u8>> {
        #[derive(Serialize)]
        struct Canonical<'a> {
            domain: &'static str,
            version: u8,
            old_ed25519: &'a [u8; 32],
            new_ed25519: &'a [u8; 32],
            new_x25519: &'a [u8; 32],
            nickname: &'a str,
            rotated_at_ms: i64,
            seq: u64,
        }
        Ok(bincode::serialize(&Canonical {
            domain: "relay-key-rotation-v1",
            version: self.version,
            old_ed25519: &self.old_ed25519,
            new_ed25519: &self.new_ed25519,
            new_x25519: &self.new_x25519,
            nickname: &self.nickname,
            rotated_at_ms: self.rotated_at_ms,
            seq: self.seq,
        })?)
    }
}

/// Emergency revocation certificate signed by the offline Revocation Key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KeyRevocationCert {
    pub version: u8,
    pub revoked_ed25519: [u8; 32],
    pub revocation_public: [u8; 32],
    pub replacement_ed25519: Option<[u8; 32]>,
    pub replacement_x25519: Option<[u8; 32]>,
    pub revoked_at_ms: i64,
    pub reason: String,
    #[serde(with = "sig64_serde")]
    pub sig_by_revocation: [u8; 64],
}

impl KeyRevocationCert {
    pub fn canonical_bytes(&self) -> Result<Vec<u8>> {
        #[derive(Serialize)]
        struct Canonical<'a> {
            domain: &'static str,
            version: u8,
            revoked_ed25519: &'a [u8; 32],
            revocation_public: &'a [u8; 32],
            replacement_ed25519: &'a Option<[u8; 32]>,
            replacement_x25519: &'a Option<[u8; 32]>,
            revoked_at_ms: i64,
            reason: &'a str,
        }
        Ok(bincode::serialize(&Canonical {
            domain: "relay-key-revocation-v1",
            version: self.version,
            revoked_ed25519: &self.revoked_ed25519,
            revocation_public: &self.revocation_public,
            replacement_ed25519: &self.replacement_ed25519,
            replacement_x25519: &self.replacement_x25519,
            revoked_at_ms: self.revoked_at_ms,
            reason: &self.reason,
        })?)
    }
}

/// Per-member ephemeral ECDH encrypted Sender ChainKey wrap.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WrappedChainKey {
    pub recipient_tag: [u8; 16],
    pub nonce: [u8; 12],
    pub ciphertext: Vec<u8>,
}

/// Forward-secret Sender Keys wire container for `WireKind::GroupMessage`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupCipherPayload {
    pub version: u8,
    pub epoch: u64,
    pub chain_index: u32,
    pub ephemeral_x25519: [u8; 32],
    pub member_wraps: Vec<WrappedChainKey>,
    pub qr_bootstrap_wrap: Option<Vec<u8>>,
    pub ciphertext: Vec<u8>,
}

impl GroupCipherPayload {
    pub fn encode(&self) -> Result<Vec<u8>> {
        Ok(bincode::serialize(self)?)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let p: Self = bincode::deserialize(bytes)
            .map_err(|_| RelayError::protocol("malformed group cipher payload"))?;
        if p.version != 2 {
            return Err(RelayError::protocol("unsupported group cipher version"));
        }
        Ok(p)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupPlaintext {
    pub chat_id: String,
    pub sender_id: String,
    pub sender_name: String,
    pub message_id: String,
    pub text: String,
    pub reply_to: Option<String>,
    pub timestamp_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupMessageEnvelope {
    pub version: u8,
    pub group_id: String,
    pub message_id: String,
    pub sender_pubkey: [u8; 32],
    pub sender_nickname: String,
    pub timestamp_ms: i64,
    pub reply_to_id: Option<String>,
    pub content: GroupMessageContent,
    #[serde(with = "sig64_serde")]
    pub signature: [u8; 64],
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum GroupMessageContent {
    Text {
        text: String,
    },
    MediaManifest {
        manifest: MediaManifest,
        caption: String,
    },
    MediaChunk {
        media_id: String,
        index: u32,
        total: u32,
        data: Vec<u8>,
    },
    Presence,
    MemberLeft,
    GroupDeleted,
    KeyRotation {
        cert: KeyRotationCert,
    },
    KeyRevocation {
        cert: KeyRevocationCert,
    },
    EpochRotate {
        new_epoch: u64,
        reason: String,
    },
}

impl GroupMessageEnvelope {
    pub fn signing_bytes(&self) -> Result<Vec<u8>> {
        #[derive(Serialize)]
        struct Signed<'a> {
            domain: &'static str,
            version: u8,
            group_id: &'a str,
            message_id: &'a str,
            sender_pubkey: &'a [u8; 32],
            sender_nickname: &'a str,
            timestamp_ms: i64,
            reply_to_id: &'a Option<String>,
            content: &'a GroupMessageContent,
        }
        Ok(bincode::serialize(&Signed {
            domain: "relay-group-msg-v1",
            version: self.version,
            group_id: &self.group_id,
            message_id: &self.message_id,
            sender_pubkey: &self.sender_pubkey,
            sender_nickname: &self.sender_nickname,
            timestamp_ms: self.timestamp_ms,
            reply_to_id: &self.reply_to_id,
            content: &self.content,
        })?)
    }

    pub fn encode(&self) -> Result<Vec<u8>> {
        Ok(bincode::serialize(self)?)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let env: Self = bincode::deserialize(bytes)
            .map_err(|_| RelayError::protocol("malformed group message envelope"))?;
        if env.version != PROTOCOL_VERSION {
            return Err(RelayError::protocol("unsupported group envelope version"));
        }
        Ok(env)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemberDescriptor {
    pub user_id: String,
    pub nickname: String,
    pub ed25519_public_key: [u8; 32],
    pub x25519_public_key: [u8; 32],
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaManifest {
    pub media_id: String,
    pub media_type: MediaType,
    pub mime_type: String,
    pub file_name: String,
    pub size_bytes: u64,
    pub chunk_size: u32,
    pub total_chunks: u32,
    pub sha256_hex: String,
    pub duration_ms: Option<u32>,
    pub width: Option<u32>,
    pub height: Option<u32>,
}

impl Envelope {
    pub fn encode(&self) -> Result<Vec<u8>> {
        Ok(bincode::serialize(self)?)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let envelope: Self = bincode::deserialize(bytes)
            .map_err(|_| RelayError::protocol("malformed application envelope"))?;
        if envelope.version != PROTOCOL_VERSION {
            return Err(RelayError::protocol("unsupported envelope version"));
        }
        Ok(envelope)
    }
}

pub fn new_message_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

pub fn new_packet_id() -> [u8; 16] {
    let id = uuid::Uuid::new_v4();
    let mut out = [0u8; 16];
    out.copy_from_slice(id.as_bytes());
    out
}

pub fn now_ms() -> i64 {
    use std::time::{SystemTime, UNIX_EPOCH};
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

mod sig64_serde {
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(value: &[u8; 64], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_bytes(value)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<[u8; 64], D::Error> {
        let bytes: Vec<u8> = Vec::<u8>::deserialize(deserializer)?;
        bytes
            .try_into()
            .map_err(|_| serde::de::Error::custom("signature must be 64 bytes"))
    }
}
