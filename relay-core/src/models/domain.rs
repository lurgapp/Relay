use serde::{Deserialize, Serialize};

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
    pub capabilities: u32,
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
pub struct BackupMetadata {
    pub format_version: u8,
    pub m_cost: u32,
    pub t_cost: u32,
    pub p_cost: u32,
    pub file_size_bytes: u64,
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
    pub ttl_after_read_sec: Option<u32>,
    pub delete_at_ms: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, uniffi::Record)]
pub struct GroupInfo {
    pub group_id: String,
    pub name: String,
    pub group_key: Vec<u8>,
    pub created_at: i64,
    pub capabilities: u32,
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
    pub auto_delete_sec: Option<u32>,
    pub capabilities: u32,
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
    pub revoked_message_ids: Vec<String>,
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
        self.revoked_message_ids
            .append(&mut other.revoked_message_ids);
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
