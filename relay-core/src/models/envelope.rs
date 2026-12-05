use serde::{Deserialize, Serialize};

use crate::error::{RelayError, Result};

use super::{sig64_serde, MediaType, PROTOCOL_VERSION};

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
        ttl_after_read_sec: Option<u32>,
    },
    MediaManifest {
        manifest: MediaManifest,
        caption: String,
        reply_to: Option<String>,
        ttl_after_read_sec: Option<u32>,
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
    ReadReceipt {
        message_ids: Vec<String>,
    },
    SetAutoDelete {
        chat_id: String,
        seconds: Option<u32>,
    },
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
