pub const RELAY_POOL_QUOTA_BYTES: u64 = 150 * 1024 * 1024;
pub const RELAY_POOL_PER_ENTITY_PERCENT: u64 = 5;

pub struct RelayPacketMeta<'a> {
    pub packet_id: &'a [u8; 16],
    pub bytes: &'a [u8],
    pub kind: &'a str,
    pub ttl: u8,
    pub sender_ed25519: &'a [u8; 32],
    pub routing_tag: &'a [u8; 16],
    pub pow_bits: u32,
    pub link_peer_id: &'a str,
    pub quota_bytes: u64,
    pub expires_at_ms: i64,
}

#[derive(Debug, Clone)]
pub struct StoredPacket {
    pub packet_id: [u8; 16],
    pub peer_id: String,
    pub bytes: Vec<u8>,
    pub kind: String,
    pub priority: u8,
    pub message_id: Option<String>,
    pub attempts: u32,
    #[allow(dead_code)]
    pub last_sent_at_ms: Option<i64>,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone)]
pub struct StoredRelayPacket {
    pub packet_id: [u8; 16],
    pub bytes: Vec<u8>,
    pub kind: String,
    pub ttl: u8,
    pub stored_at_ms: i64,
}
