use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, Zeroizing};

use crate::error::{RelayError, Result};
use crate::models::{now_ms, KeyRevocationCert, KeyRotationCert};

use super::{normalize_nickname, Identity, REVOKE_KEY_PREFIX};

#[derive(Debug, Clone, Serialize, Deserialize)]
struct RevocationBundleJson {
    v: u8,
    identity_ed25519: String,
    revocation_public: String,
    revocation_secret: String,
}

pub struct ParsedRevocationBundle {
    pub identity_ed25519: [u8; 32],
    #[allow(dead_code)]
    pub revocation_public: [u8; 32],
    pub revocation_secret: Zeroizing<[u8; 32]>,
}

impl Identity {
    pub fn export_revocation_bundle(&self) -> Result<String> {
        let rev_sec = self
            .secret_revocation()?
            .ok_or_else(|| RelayError::invalid("revocation key is not stored on this device"))?;
        let bundle = RevocationBundleJson {
            v: 1,
            identity_ed25519: hex::encode(self.ed_public),
            revocation_public: hex::encode(self.revocation_public),
            revocation_secret: hex::encode(&*rev_sec),
        };
        let mut json = serde_json::to_vec(&bundle)
            .map_err(|_| RelayError::crypto("failed to serialize revocation bundle"))?;
        let encoded = URL_SAFE_NO_PAD.encode(&json);
        json.zeroize();
        Ok(format!("{REVOKE_KEY_PREFIX}{encoded}"))
    }
}

pub fn verify_rotation_cert(cert: &KeyRotationCert) -> Result<()> {
    if cert.version != 1 {
        return Err(RelayError::protocol("unsupported KeyRotationCert version"));
    }
    if cert.old_ed25519 == cert.new_ed25519 {
        return Err(RelayError::protocol(
            "rotation cert must rotate to a distinct key",
        ));
    }
    if cert.seq == 0 {
        return Err(RelayError::protocol("rotation cert sequence must be >= 1"));
    }
    let _ = normalize_nickname(&cert.nickname)?;
    let old_vk = VerifyingKey::from_bytes(&cert.old_ed25519)
        .map_err(|_| RelayError::crypto("invalid old Ed25519 key in rotation cert"))?;
    let new_vk = VerifyingKey::from_bytes(&cert.new_ed25519)
        .map_err(|_| RelayError::crypto("invalid new Ed25519 key in rotation cert"))?;
    let canonical = cert.canonical_bytes()?;
    old_vk
        .verify_strict(&canonical, &Signature::from_bytes(&cert.sig_by_old))
        .map_err(|_| RelayError::crypto("KeyRotationCert old-key signature invalid"))?;
    new_vk
        .verify_strict(&canonical, &Signature::from_bytes(&cert.sig_by_new))
        .map_err(|_| RelayError::crypto("KeyRotationCert new-key proof-of-possession invalid"))?;
    Ok(())
}

pub fn sign_revocation_cert(
    revoked_ed25519: [u8; 32],
    revocation_secret: &[u8; 32],
    replacement_ed25519: Option<[u8; 32]>,
    replacement_x25519: Option<[u8; 32]>,
    reason: &str,
) -> Result<KeyRevocationCert> {
    let rev_sk = SigningKey::from_bytes(revocation_secret);
    let revocation_public = rev_sk.verifying_key().to_bytes();
    let mut cert = KeyRevocationCert {
        version: 1,
        revoked_ed25519,
        revocation_public,
        replacement_ed25519,
        replacement_x25519,
        revoked_at_ms: now_ms(),
        reason: reason.trim().chars().take(160).collect(),
        sig_by_revocation: [0u8; 64],
    };
    let canonical = cert.canonical_bytes()?;
    cert.sig_by_revocation = rev_sk.sign(&canonical).to_bytes();
    Ok(cert)
}

pub fn verify_revocation_cert(cert: &KeyRevocationCert) -> Result<()> {
    if cert.version != 1 {
        return Err(RelayError::protocol(
            "unsupported KeyRevocationCert version",
        ));
    }
    let rev_vk = VerifyingKey::from_bytes(&cert.revocation_public)
        .map_err(|_| RelayError::crypto("invalid revocation public key"))?;
    let canonical = cert.canonical_bytes()?;
    rev_vk
        .verify_strict(&canonical, &Signature::from_bytes(&cert.sig_by_revocation))
        .map_err(|_| RelayError::crypto("KeyRevocationCert signature invalid"))?;
    Ok(())
}

pub fn parse_revocation_bundle(payload: &str) -> Result<ParsedRevocationBundle> {
    let encoded = payload
        .trim()
        .strip_prefix(REVOKE_KEY_PREFIX)
        .ok_or_else(|| RelayError::invalid("not a Relay revocation key bundle"))?;
    let mut raw = Zeroizing::new(
        URL_SAFE_NO_PAD
            .decode(encoded)
            .map_err(|_| RelayError::invalid("revocation key bundle is not valid base64url"))?,
    );
    if raw.len() > 2048 {
        return Err(RelayError::invalid("revocation key bundle is too large"));
    }
    let json: RevocationBundleJson = serde_json::from_slice(&raw)
        .map_err(|_| RelayError::invalid("revocation key bundle JSON is malformed"))?;
    raw.zeroize();
    if json.v != 1 {
        return Err(RelayError::invalid(
            "unsupported revocation key bundle version",
        ));
    }
    let id_bytes = hex::decode(json.identity_ed25519.trim())
        .map_err(|_| RelayError::invalid("identity key is not hex"))?;
    let rev_pub_bytes = hex::decode(json.revocation_public.trim())
        .map_err(|_| RelayError::invalid("revocation public key is not hex"))?;
    let mut rev_sec_bytes = Zeroizing::new(
        hex::decode(json.revocation_secret.trim())
            .map_err(|_| RelayError::invalid("revocation secret key is not hex"))?,
    );
    if id_bytes.len() != 32 || rev_pub_bytes.len() != 32 || rev_sec_bytes.len() != 32 {
        return Err(RelayError::invalid(
            "revocation bundle has invalid key lengths",
        ));
    }
    let mut identity_ed25519 = [0u8; 32];
    identity_ed25519.copy_from_slice(&id_bytes);
    let mut revocation_public = [0u8; 32];
    revocation_public.copy_from_slice(&rev_pub_bytes);
    let mut revocation_secret = Zeroizing::new([0u8; 32]);
    revocation_secret.copy_from_slice(&rev_sec_bytes);
    rev_sec_bytes.zeroize();

    let sk = SigningKey::from_bytes(&revocation_secret);
    if sk.verifying_key().to_bytes() != revocation_public {
        return Err(RelayError::invalid(
            "revocation secret does not match revocation public key",
        ));
    }

    Ok(ParsedRevocationBundle {
        identity_ed25519,
        revocation_public,
        revocation_secret,
    })
}
