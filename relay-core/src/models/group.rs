use serde::{Deserialize, Serialize};

use crate::error::{RelayError, Result};

use super::{sig64_serde, KeyRevocationCert, KeyRotationCert, MediaManifest, PROTOCOL_VERSION};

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
    pub ttl_after_read_sec: Option<u32>,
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
        #[derive(Serialize)]
        struct Signed<'a> {
            domain: &'static str,
            version: u8,
            target_packet_id: &'a [u8; 16],
            also_packet_ids: &'a [[u8; 16]],
            target_message_id: &'a str,
            chat_or_group_id: &'a str,
            author_pubkey: &'a [u8; 32],
            timestamp_ms: i64,
        }
        Ok(bincode::serialize(&Signed {
            domain: "relay-revoke-msg-v1",
            version: self.version,
            target_packet_id: &self.target_packet_id,
            also_packet_ids: &self.also_packet_ids,
            target_message_id: &self.target_message_id,
            chat_or_group_id: &self.chat_or_group_id,
            author_pubkey: &self.author_pubkey,
            timestamp_ms: self.timestamp_ms,
        })?)
    }

    pub fn encode(&self) -> Result<Vec<u8>> {
        Ok(bincode::serialize(self)?)
    }

    pub fn decode(bytes: &[u8]) -> Result<Self> {
        let payload: Self = bincode::deserialize(bytes)
            .map_err(|_| RelayError::protocol("malformed RevokeMessage payload"))?;
        if payload.version != PROTOCOL_VERSION {
            return Err(RelayError::protocol("unsupported RevokeMessage version"));
        }
        Ok(payload)
    }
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
            ttl_after_read_sec: Option<u32>,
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
            ttl_after_read_sec: self.ttl_after_read_sec,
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
