pub const RELAY_POOL_QUOTA_BYTES: u64 = 150 * 1024 * 1024;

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
    pub stored_at_ms: i64,
}
