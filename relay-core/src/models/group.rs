use serde::{Deserialize, Serialize};

use crate::codec::group_codec;
use crate::error::Result;

use super::{sig64_serde, KeyRevocationCert, KeyRotationCert, MediaManifest};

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
    pub fn encode_prefix(&self) -> Result<Vec<u8>> {
        Ok(group_codec::encode_group_cipher_prefix(self))
    }

    pub fn encode(&self) -> Result<Vec<u8>> {
        Ok(group_codec::encode_group_cipher_payload(self))
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        group_codec::decode_group_cipher_payload(bytes)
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
    pub ttl_after_read_sec: Option<u32>,
}

impl GroupPlaintext {
    pub fn encode(&self) -> Vec<u8> {
        group_codec::encode_group_plaintext(self)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        group_codec::decode_group_plaintext(bytes)
    }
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
    pub ttl_after_read_sec: Option<u32>,
    #[serde(default)]
    pub sender_capabilities: Option<u32>,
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
    ReadReceipt {
        message_ids: Vec<String>,
    },
    SetAutoDelete {
        seconds: Option<u32>,
    },
    Unknown {
        kind: u32,
        raw: Vec<u8>,
    },
}

/// Signed cryptographic revocation packet (`REVOKE_MSG`).
/// Transit nodes inspect `target_packet_id` and `author_pubkey` to purge
/// undelivered packets from `relay_pool`, while recipients verify authorship
/// (or group admin) and delete the message locally.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RevokeMessagePayload {
    pub version: u8,
    pub target_packet_id: [u8; 16],
    pub also_packet_ids: Vec<[u8; 16]>,
    pub target_message_id: String,
    pub chat_or_group_id: String,
    pub author_pubkey: [u8; 32],
    pub timestamp_ms: i64,
    #[serde(with = "sig64_serde")]
    pub signature: [u8; 64],
}

impl RevokeMessagePayload {
    pub fn canonical_bytes(&self) -> Result<Vec<u8>> {
        Ok(group_codec::encode_revoke_canonical(self))
    }

    pub fn encode(&self) -> Result<Vec<u8>> {
        Ok(group_codec::encode_revoke_payload(self))
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        group_codec::decode_revoke_payload(bytes)
    }
}

impl GroupMessageEnvelope {
    pub fn signing_bytes(&self) -> Result<Vec<u8>> {
        Ok(group_codec::encode_group_envelope_signing_bytes(self))
    }

    pub fn encode(&self) -> Result<Vec<u8>> {
        Ok(group_codec::encode_group_envelope(self))
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        group_codec::decode_group_envelope(bytes)
    }
}
