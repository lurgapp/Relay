mod domain;
mod envelope;
mod group;
mod wire;

pub use domain::*;
pub use envelope::*;
pub use group::*;
pub use wire::*;

pub const CURRENT_WIRE_VERSION: u8 = 2;
pub const PROTOCOL_VERSION: u8 = CURRENT_WIRE_VERSION;
pub const FRAME_VERSION: u8 = 1;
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

pub const CAP_TEXT: u32 = 1 << 0;
pub const CAP_MEDIA_CHUNKS: u32 = 1 << 1;
pub const CAP_GROUP_RATCHET: u32 = 1 << 2;
pub const CAP_DISAPPEARING: u32 = 1 << 3;
pub const CAP_REVOKE: u32 = 1 << 4;
pub const LOCAL_CAPABILITIES: u32 =
    CAP_TEXT | CAP_MEDIA_CHUNKS | CAP_GROUP_RATCHET | CAP_DISAPPEARING | CAP_REVOKE;
pub const LEGACY_V1_CAPABILITIES: u32 = CAP_TEXT | CAP_MEDIA_CHUNKS;

#[uniffi::export]
pub fn relay_local_capabilities() -> u32 {
    LOCAL_CAPABILITIES
}

#[uniffi::export]
pub fn relay_cap_disappearing() -> u32 {
    CAP_DISAPPEARING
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

pub(crate) mod sig64_serde {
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
