use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use x25519_dalek::{PublicKey, StaticSecret};

use crate::crypto::fingerprint;
use crate::error::{RelayError, Result};
use crate::models::{now_ms, IdentityInfo};

pub const QR_PREFIX: &str = "relay://id/v1/";

#[derive(Debug, Clone, Serialize, Deserialize)]
struct QrEnvelope {
    v: u8,
    nickname: String,
    ed25519_public_key: String,
    x25519_public_key: String,
    created_at_ms: i64,
    signature: String,
}

#[derive(Debug, Clone)]
pub struct ScannedIdentity {
    pub nickname: String,
    pub ed25519_public_key: [u8; 32],
    pub x25519_public_key: [u8; 32],
}

pub struct Identity {
    pub nickname: String,
    pub created_at_ms: i64,
    signing_key: SigningKey,
    x_secret: StaticSecret,
}

impl Identity {
    pub fn generate(nickname: &str) -> Result<Self> {
        let nickname = normalize_nickname(nickname)?;
        let mut ed_bytes = crate::crypto::secure_random::<32>();
        let signing_key = SigningKey::from_bytes(&ed_bytes);
        ed_bytes.fill(0);
        let x_secret = StaticSecret::from(crate::crypto::secure_random::<32>());
        Ok(Self {
            nickname,
            created_at_ms: now_ms(),
            signing_key,
            x_secret,
        })
    }

    pub fn from_secret_parts(
        nickname: String,
        created_at_ms: i64,
        ed25519_secret: [u8; 32],
        x25519_secret: [u8; 32],
    ) -> Self {
        Self {
            nickname,
            created_at_ms,
            signing_key: SigningKey::from_bytes(&ed25519_secret),
            x_secret: StaticSecret::from(x25519_secret),
        }
    }

    pub fn ed25519_public(&self) -> [u8; 32] {
        self.signing_key.verifying_key().to_bytes()
    }

    pub fn x25519_public(&self) -> [u8; 32] {
        PublicKey::from(&self.x_secret).to_bytes()
    }

    pub fn x25519_secret(&self) -> &StaticSecret {
        &self.x_secret
    }

    pub fn signing_key(&self) -> &SigningKey {
        &self.signing_key
    }

    pub fn user_id(&self) -> String {
        hex::encode(self.ed25519_public())
    }

    pub fn fingerprint(&self) -> String {
        fingerprint(&self.ed25519_public())
    }

    pub fn info(&self) -> IdentityInfo {
        IdentityInfo {
            user_id: self.user_id(),
            nickname: self.nickname.clone(),
            ed25519_public_key: self.ed25519_public().to_vec(),
            x25519_public_key: self.x25519_public().to_vec(),
            qr_payload: self.qr_payload(),
            created_at_ms: self.created_at_ms,
        }
    }

    pub fn qr_payload(&self) -> String {
        let envelope = QrEnvelope {
            v: 1,
            nickname: self.nickname.clone(),
            ed25519_public_key: hex::encode(self.ed25519_public()),
            x25519_public_key: hex::encode(self.x25519_public()),
            created_at_ms: self.created_at_ms,
            signature: hex::encode(
                self.signing_key
                    .sign(&qr_signing_bytes(
                        &self.nickname,
                        &self.ed25519_public(),
                        &self.x25519_public(),
                        self.created_at_ms,
                    ))
                    .to_bytes(),
            ),
        };
        let json = serde_json::to_vec(&envelope).unwrap_or_default();
        format!("{QR_PREFIX}{}", URL_SAFE_NO_PAD.encode(json))
    }

    pub fn secret_ed25519(&self) -> [u8; 32] {
        self.signing_key.to_bytes()
    }

    pub fn secret_x25519(&self) -> [u8; 32] {
        self.x_secret.to_bytes()
    }
}

fn qr_signing_bytes(
    nickname: &str,
    ed25519_public: &[u8; 32],
    x25519_public: &[u8; 32],
    created_at_ms: i64,
) -> Vec<u8> {
    format!(
        "relay-identity-v1|{}|{}|{}|{}",
        nickname,
        hex::encode(ed25519_public),
        hex::encode(x25519_public),
        created_at_ms
    )
    .into_bytes()
}

pub fn normalize_nickname(nickname: &str) -> Result<String> {
    let trimmed = nickname.trim();
    if trimmed.is_empty() {
        return Err(RelayError::invalid("nickname must not be empty"));
    }
    if trimmed.chars().count() > 48 {
        return Err(RelayError::invalid(
            "nickname must be 48 characters or fewer",
        ));
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err(RelayError::invalid("nickname contains control characters"));
    }
    Ok(trimmed.to_string())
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
    if envelope.v != 1 {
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
        &nickname,
        &ed25519_public_key,
        &x25519_public_key,
        envelope.created_at_ms,
    );
    verifying_key
        .verify_strict(&signed, &signature)
        .map_err(|_| RelayError::invalid("QR identity signature is invalid"))?;

    Ok(ScannedIdentity {
        nickname,
        ed25519_public_key,
        x25519_public_key,
    })
}

pub fn direct_chat_id(a: &str, b: &str) -> String {
    if a <= b {
        format!("dm:{a}:{b}")
    } else {
        format!("dm:{b}:{a}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn qr_roundtrip_and_tamper() {
        let identity = Identity::generate("Nora").unwrap();
        let parsed = parse_qr_payload(&identity.qr_payload()).unwrap();
        assert_eq!(parsed.nickname, "Nora");
        assert_eq!(parsed.ed25519_public_key, identity.ed25519_public());

        let mut tampered = identity.qr_payload();
        let last = tampered.pop().unwrap();
        tampered.push(if last == 'A' { 'B' } else { 'A' });
        assert!(parse_qr_payload(&tampered).is_err());
    }

    #[test]
    fn direct_chat_id_is_symmetric() {
        assert_eq!(direct_chat_id("a", "b"), direct_chat_id("b", "a"));
    }
}
