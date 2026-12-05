use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};

use crate::error::{RelayError, Result};

use super::{normalize_nickname, Identity, QR_PREFIX};

#[derive(Debug, Clone, Serialize, Deserialize)]
struct QrEnvelope {
    v: u8,
    nickname: String,
    ed25519_public_key: String,
    x25519_public_key: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    revocation_public_key: Option<String>,
    created_at_ms: i64,
    signature: String,
}

#[derive(Debug, Clone)]
pub struct ScannedIdentity {
    pub nickname: String,
    pub ed25519_public_key: [u8; 32],
    pub x25519_public_key: [u8; 32],
    pub revocation_public_key: Option<[u8; 32]>,
}

impl Identity {
    pub fn qr_payload(&self) -> String {
        let rev_hex = if self.revocation_public != [0u8; 32] {
            Some(hex::encode(self.revocation_public))
        } else {
            None
        };
        let version = if rev_hex.is_some() { 2 } else { 1 };
        let signed = qr_signing_bytes(
            version,
            &self.nickname,
            &self.ed_public,
            &self.x_public,
            rev_hex.as_deref(),
            self.created_at_ms,
        );
        let signature = self
            .sign_bytes(&signed)
            .map(hex::encode)
            .unwrap_or_default();
        let envelope = QrEnvelope {
            v: version,
            nickname: self.nickname.clone(),
            ed25519_public_key: hex::encode(self.ed_public),
            x25519_public_key: hex::encode(self.x_public),
            revocation_public_key: rev_hex,
            created_at_ms: self.created_at_ms,
            signature,
        };
        let json = serde_json::to_vec(&envelope).unwrap_or_default();
        format!("{QR_PREFIX}{}", URL_SAFE_NO_PAD.encode(json))
    }
}

fn qr_signing_bytes(
    version: u8,
    nickname: &str,
    ed25519_public: &[u8; 32],
    x25519_public: &[u8; 32],
    revocation_public_hex: Option<&str>,
    created_at_ms: i64,
) -> Vec<u8> {
    if version >= 2 {
        format!(
            "relay-identity-v2|{}|{}|{}|{}|{}",
            nickname,
            hex::encode(ed25519_public),
            hex::encode(x25519_public),
            revocation_public_hex.unwrap_or(""),
            created_at_ms
        )
        .into_bytes()
    } else {
        format!(
            "relay-identity-v1|{}|{}|{}|{}",
            nickname,
            hex::encode(ed25519_public),
            hex::encode(x25519_public),
            created_at_ms
        )
        .into_bytes()
    }
}

pub fn parse_qr_payload(payload: &str) -> Result<ScannedIdentity> {
    let encoded = payload
        .trim()
        .strip_prefix(QR_PREFIX)
        .ok_or_else(|| RelayError::invalid("not a Relay identity QR payload"))?;
    let raw = URL_SAFE_NO_PAD
        .decode(encoded)
        .map_err(|_| RelayError::invalid("QR payload is not valid base64url"))?;
    if raw.len() > 4096 {
        return Err(RelayError::invalid("QR payload is too large"));
    }
    let envelope: QrEnvelope = serde_json::from_slice(&raw)
        .map_err(|_| RelayError::invalid("QR payload JSON is malformed"))?;
    if envelope.v != 1 && envelope.v != 2 {
        return Err(RelayError::invalid("unsupported QR identity version"));
    }
    let nickname = normalize_nickname(&envelope.nickname)?;
    let ed_bytes = hex::decode(&envelope.ed25519_public_key)
        .map_err(|_| RelayError::invalid("QR Ed25519 key is not hex"))?;
    let x_bytes = hex::decode(&envelope.x25519_public_key)
        .map_err(|_| RelayError::invalid("QR X25519 key is not hex"))?;
    let sig_bytes = hex::decode(&envelope.signature)
        .map_err(|_| RelayError::invalid("QR signature is not hex"))?;
    if ed_bytes.len() != 32 || x_bytes.len() != 32 || sig_bytes.len() != 64 {
        return Err(RelayError::invalid("QR payload has invalid key lengths"));
    }
    let revocation_public_key = match &envelope.revocation_public_key {
        Some(hex_str) if !hex_str.trim().is_empty() => {
            let bytes = hex::decode(hex_str.trim())
                .map_err(|_| RelayError::invalid("QR revocation key is not hex"))?;
            let arr: [u8; 32] = bytes
                .try_into()
                .map_err(|_| RelayError::invalid("QR revocation key must be 32 bytes"))?;
            Some(arr)
        }
        _ => None,
    };
    let mut ed25519_public_key = [0u8; 32];
    ed25519_public_key.copy_from_slice(&ed_bytes);
    let mut x25519_public_key = [0u8; 32];
    x25519_public_key.copy_from_slice(&x_bytes);
    let verifying_key = VerifyingKey::from_bytes(&ed25519_public_key)
        .map_err(|_| RelayError::invalid("QR Ed25519 key is invalid"))?;
    let mut sig = [0u8; 64];
    sig.copy_from_slice(&sig_bytes);
    let signature = Signature::from_bytes(&sig);
    let signed = qr_signing_bytes(
        envelope.v,
        &nickname,
        &ed25519_public_key,
        &x25519_public_key,
        envelope.revocation_public_key.as_deref(),
        envelope.created_at_ms,
    );
    verifying_key
        .verify_strict(&signed, &signature)
        .map_err(|_| RelayError::invalid("QR identity signature is invalid"))?;

    Ok(ScannedIdentity {
        nickname,
        ed25519_public_key,
        x25519_public_key,
        revocation_public_key,
    })
}
