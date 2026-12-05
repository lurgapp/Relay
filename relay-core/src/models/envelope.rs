use serde::{Deserialize, Serialize};

use crate::codec::{cert_codec, envelope_codec};
use crate::error::Result;

use super::{sig64_serde, MediaType};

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
    Unknown {
        kind: u32,
        raw: Vec<u8>,
    },
}

impl Envelope {
    pub fn encode(&self) -> Result<Vec<u8>> {
        Ok(envelope_codec::encode_envelope(self))
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        envelope_codec::decode_envelope(bytes)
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
        Ok(cert_codec::encode_key_rotation_canonical(self))
    }

    pub fn encode(&self) -> Result<Vec<u8>> {
        Ok(cert_codec::encode_key_rotation_cert(self))
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        cert_codec::decode_key_rotation_cert(bytes)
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
        Ok(cert_codec::encode_key_revocation_canonical(self))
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
