use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};

use crate::error::{RelayError, Result};
use crate::group::{percent_decode, percent_encode};
use crate::models::{LEGACY_V1_CAPABILITIES, LOCAL_CAPABILITIES};

use super::{normalize_nickname, Identity, PEER_QR_PREFIX, QR_PREFIX};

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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    capabilities: Option<u32>,
}

#[derive(Debug, Clone)]
pub struct ScannedIdentity {
    pub nickname: String,
    pub ed25519_public_key: [u8; 32],
    pub x25519_public_key: [u8; 32],
    pub revocation_public_key: Option<[u8; 32]>,
    pub capabilities: u32,
}

impl Identity {
    pub fn qr_payload(&self) -> String {
        self.qr_payload_with_capabilities(LOCAL_CAPABILITIES)
    }

    pub fn qr_payload_with_capabilities(&self, capabilities: u32) -> String {
        let rev_hex = if self.revocation_public != [0u8; 32] {
            Some(hex::encode(self.revocation_public))
        } else {
            None
        };
        let signed = peer_qr_v2_signing_bytes(
            &self.nickname,
            &self.ed_public,
            &self.x_public,
            rev_hex.as_deref(),
            self.created_at_ms,
            capabilities,
        );
        let signature = self
            .sign_bytes(&signed)
            .map(hex::encode)
            .unwrap_or_default();
        let mut uri = format!(
            "{PEER_QR_PREFIX}v=2&name={}&ed={}&x={}",
            percent_encode(&self.nickname),
            hex::encode(self.ed_public),
            hex::encode(self.x_public),
        );
        if let Some(ref rev) = rev_hex {
            uri.push_str("&rev=");
            uri.push_str(rev);
        }
        uri.push_str(&format!(
            "&ts={}&cap={}&sig={}",
            self.created_at_ms, capabilities, signature
        ));
        uri
    }
}

fn peer_qr_v2_signing_bytes(
    nickname: &str,
    ed25519_public: &[u8; 32],
    x25519_public: &[u8; 32],
    revocation_public_hex: Option<&str>,
    created_at_ms: i64,
    capabilities: u32,
) -> Vec<u8> {
    format!(
        "relay-peer-v2|{}|{}|{}|{}|{}|{}",
        nickname,
        hex::encode(ed25519_public),
        hex::encode(x25519_public),
        revocation_public_hex.unwrap_or(""),
        created_at_ms,
        capabilities,
    )
    .into_bytes()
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
    let trimmed = payload.trim();
    if let Some(query) = trimmed.strip_prefix(PEER_QR_PREFIX) {
        return parse_peer_query_qr(query);
    }
    if trimmed.starts_with("relay://id/") && !trimmed.starts_with(QR_PREFIX) {
        return Err(RelayError::invalid("Требуется обновить Relay"));
    }
    let encoded = trimmed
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
    if envelope.v == 0 || envelope.v > 2 {
        return Err(RelayError::invalid("Требуется обновить Relay"));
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
    let revocation_public_key = parse_optional_hex_32(envelope.revocation_public_key.as_deref())?;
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
        capabilities: envelope.capabilities.unwrap_or(LEGACY_V1_CAPABILITIES),
    })
}

fn parse_optional_hex_32(raw: Option<&str>) -> Result<Option<[u8; 32]>> {
    match raw {
        Some(hex_str) if !hex_str.trim().is_empty() => {
            let bytes = hex::decode(hex_str.trim())
                .map_err(|_| RelayError::invalid("QR key is not hex"))?;
            let arr: [u8; 32] = bytes
                .try_into()
                .map_err(|_| RelayError::invalid("QR key must be 32 bytes"))?;
            Ok(Some(arr))
        }
        _ => Ok(None),
    }
}

fn parse_peer_query_qr(query: &str) -> Result<ScannedIdentity> {
    if query.len() > 4096 {
        return Err(RelayError::invalid("QR payload is too large"));
    }
    let mut v_param: Option<&str> = None;
    let mut name_param: Option<&str> = None;
    let mut ed_param: Option<&str> = None;
    let mut x_param: Option<&str> = None;
    let mut rev_param: Option<&str> = None;
    let mut ts_param: Option<&str> = None;
    let mut cap_param: Option<&str> = None;
    let mut sig_param: Option<&str> = None;

    for pair in query.split('&') {
        if pair.is_empty() {
            continue;
        }
        let (k, v) = pair
            .split_once('=')
            .ok_or_else(|| RelayError::invalid("malformed query parameter in peer QR"))?;
        match k {
            "v" => v_param = Some(v),
            "name" | "nickname" => name_param = Some(v),
            "ed" => ed_param = Some(v),
            "x" => x_param = Some(v),
            "rev" => rev_param = Some(v),
            "ts" => ts_param = Some(v),
            "cap" => cap_param = Some(v),
            "sig" => sig_param = Some(v),
            _ => {}
        }
    }

    // Check version FIRST so incompatible future versions fail cleanly with
    // an actionable upgrade message rather than missing-field errors.
    let version: u32 = match v_param {
        None => 1,
        Some(raw) => raw
            .trim()
            .parse::<u32>()
            .map_err(|_| RelayError::invalid("Требуется обновить Relay"))?,
    };
    if version == 0 || version > 2 {
        return Err(RelayError::invalid("Требуется обновить Relay"));
    }

    let ed_raw = ed_param.ok_or_else(|| RelayError::invalid("peer QR is missing ed"))?;
    let ed_bytes =
        hex::decode(ed_raw.trim()).map_err(|_| RelayError::invalid("QR Ed25519 key is not hex"))?;
    let ed25519_public_key: [u8; 32] = ed_bytes
        .try_into()
        .map_err(|_| RelayError::invalid("QR Ed25519 key must be 32 bytes"))?;
    let verifying_key = VerifyingKey::from_bytes(&ed25519_public_key)
        .map_err(|_| RelayError::invalid("QR Ed25519 key is invalid"))?;

    let x25519_public_key: [u8; 32] = match x_param {
        Some(x_raw) if !x_raw.trim().is_empty() => {
            let x_bytes = hex::decode(x_raw.trim())
                .map_err(|_| RelayError::invalid("QR X25519 key is not hex"))?;
            x_bytes
                .try_into()
                .map_err(|_| RelayError::invalid("QR X25519 key must be 32 bytes"))?
        }
        _ if version == 1 => verifying_key.to_montgomery().to_bytes(),
        _ => return Err(RelayError::invalid("peer QR is missing x")),
    };

    let nickname = match name_param {
        Some(n) => normalize_nickname(&percent_decode(n)?)?,
        None if version == 1 => format!("Узел {}", &hex::encode(ed25519_public_key)[..6]),
        None => return Err(RelayError::invalid("peer QR is missing name")),
    };

    let revocation_public_key = parse_optional_hex_32(rev_param)?;
    let rev_hex_clean = revocation_public_key.map(hex::encode);
    let created_at_ms: i64 = match ts_param {
        Some(ts) => ts
            .trim()
            .parse::<i64>()
            .map_err(|_| RelayError::invalid("peer QR timestamp is invalid"))?,
        None if version == 1 => 0,
        None => return Err(RelayError::invalid("peer QR is missing ts")),
    };

    let capabilities: u32 = match cap_param {
        Some(c) => c
            .trim()
            .parse::<u32>()
            .map_err(|_| RelayError::invalid("peer QR capabilities is invalid"))?,
        None if version == 1 => LEGACY_V1_CAPABILITIES,
        None => LOCAL_CAPABILITIES,
    };

    if let Some(sig_raw) = sig_param {
        let sig_bytes = hex::decode(sig_raw.trim())
            .map_err(|_| RelayError::invalid("QR signature is not hex"))?;
        let sig_arr: [u8; 64] = sig_bytes
            .try_into()
            .map_err(|_| RelayError::invalid("QR signature must be 64 bytes"))?;
        let signature = Signature::from_bytes(&sig_arr);
        if version >= 2 {
            let signed = peer_qr_v2_signing_bytes(
                &nickname,
                &ed25519_public_key,
                &x25519_public_key,
                rev_hex_clean.as_deref(),
                created_at_ms,
                capabilities,
            );
            verifying_key
                .verify_strict(&signed, &signature)
                .map_err(|_| RelayError::invalid("QR identity signature is invalid"))?;
        } else {
            let signed_id = qr_signing_bytes(
                1,
                &nickname,
                &ed25519_public_key,
                &x25519_public_key,
                rev_hex_clean.as_deref(),
                created_at_ms,
            );
            verifying_key
                .verify_strict(&signed_id, &signature)
                .map_err(|_| RelayError::invalid("QR identity signature is invalid"))?;
        }
    } else if version >= 2 {
        return Err(RelayError::invalid("peer QR v2 is missing signature"));
    }

    Ok(ScannedIdentity {
        nickname,
        ed25519_public_key,
        x25519_public_key,
        revocation_public_key,
        capabilities,
    })
}
