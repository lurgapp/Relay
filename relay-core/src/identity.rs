use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use crate::crypto::{self, fingerprint, open_with_kek, seal_with_kek, secure_random_zeroizing};
use crate::error::{RelayError, Result};
use crate::models::{now_ms, IdentityInfo, KeyRevocationCert, KeyRotationCert};

pub const QR_PREFIX: &str = "relay://id/v1/";
pub const REVOKE_KEY_PREFIX: &str = "relay://revoke-key/v1/";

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

#[derive(Debug, Clone, Serialize, Deserialize)]
struct RevocationBundleJson {
    v: u8,
    identity_ed25519: String,
    revocation_public: String,
    revocation_secret: String,
}

#[derive(Debug, Clone)]
pub struct ScannedIdentity {
    pub nickname: String,
    pub ed25519_public_key: [u8; 32],
    pub x25519_public_key: [u8; 32],
    pub revocation_public_key: Option<[u8; 32]>,
}

pub struct ParsedRevocationBundle {
    pub identity_ed25519: [u8; 32],
    #[allow(dead_code)]
    pub revocation_public: [u8; 32],
    pub revocation_secret: Zeroizing<[u8; 32]>,
}

/// Active-session identity handle. Private keys are kept encrypted in RAM under
/// an ephemeral per-session key and decrypted into `Zeroizing<[u8; 32]>` only
/// for the duration of a single signing or ECDH operation.
#[derive(ZeroizeOnDrop)]
pub struct Identity {
    #[zeroize(skip)]
    pub nickname: String,
    #[zeroize(skip)]
    pub created_at_ms: i64,
    #[zeroize(skip)]
    pub rotation_seq: u64,
    #[zeroize(skip)]
    ed_public: [u8; 32],
    #[zeroize(skip)]
    x_public: [u8; 32],
    #[zeroize(skip)]
    revocation_public: [u8; 32],
    session_ram_key: Zeroizing<[u8; 32]>,
    ed_secret_sealed: Vec<u8>,
    x_secret_sealed: Vec<u8>,
    revocation_secret_sealed: Option<Vec<u8>>,
}

impl Identity {
    pub fn generate(nickname: &str) -> Result<Self> {
        let nickname = normalize_nickname(nickname)?;
        let ed_secret = secure_random_zeroizing::<32>();
        let x_secret = secure_random_zeroizing::<32>();
        let rev_secret = secure_random_zeroizing::<32>();
        Self::from_all_secret_parts(
            nickname,
            now_ms(),
            0,
            &ed_secret,
            &x_secret,
            None,
            Some(&rev_secret),
        )
    }

    #[allow(dead_code)]
    pub fn from_secret_parts(
        nickname: String,
        created_at_ms: i64,
        ed25519_secret: [u8; 32],
        x25519_secret: [u8; 32],
    ) -> Self {
        let ed = Zeroizing::new(ed25519_secret);
        let x = Zeroizing::new(x25519_secret);
        let rev = secure_random_zeroizing::<32>();
        Self::from_all_secret_parts(nickname, created_at_ms, 0, &ed, &x, None, Some(&rev))
            .expect("valid 32-byte key parts")
    }

    pub fn from_all_secret_parts(
        nickname: String,
        created_at_ms: i64,
        rotation_seq: u64,
        ed25519_secret: &[u8; 32],
        x25519_secret: &[u8; 32],
        revocation_public_override: Option<[u8; 32]>,
        revocation_secret: Option<&[u8; 32]>,
    ) -> Result<Self> {
        let session_ram_key = secure_random_zeroizing::<32>();
        let ed_signing = SigningKey::from_bytes(ed25519_secret);
        let ed_public = ed_signing.verifying_key().to_bytes();
        drop(ed_signing);

        let x_static = StaticSecret::from(*x25519_secret);
        let x_public = PublicKey::from(&x_static).to_bytes();
        drop(x_static);

        let (revocation_public, revocation_secret_sealed) = match revocation_secret {
            Some(sec) => {
                let rev_signing = SigningKey::from_bytes(sec);
                let rev_pub = rev_signing.verifying_key().to_bytes();
                drop(rev_signing);
                let sealed = seal_with_kek(&session_ram_key, b"ram:rev", sec)?;
                (revocation_public_override.unwrap_or(rev_pub), Some(sealed))
            }
            None => (
                revocation_public_override.unwrap_or([0u8; 32]),
                None,
            ),
        };

        let ed_secret_sealed = seal_with_kek(&session_ram_key, b"ram:ed", ed25519_secret)?;
        let x_secret_sealed = seal_with_kek(&session_ram_key, b"ram:x", x25519_secret)?;

        Ok(Self {
            nickname,
            created_at_ms,
            rotation_seq,
            ed_public,
            x_public,
            revocation_public,
            session_ram_key,
            ed_secret_sealed,
            x_secret_sealed,
            revocation_secret_sealed,
        })
    }

    pub fn ed25519_public(&self) -> [u8; 32] {
        self.ed_public
    }

    pub fn x25519_public(&self) -> [u8; 32] {
        self.x_public
    }

    pub fn revocation_public(&self) -> [u8; 32] {
        self.revocation_public
    }

    /// Decrypt the Ed25519 secret into a `Zeroizing` buffer only for the scope
    /// of `f`, then wipe RAM immediately.
    pub fn with_signing_key<T>(&self, f: impl FnOnce(&SigningKey) -> Result<T>) -> Result<T> {
        let raw_vec = open_with_kek(&self.session_ram_key, b"ram:ed", &self.ed_secret_sealed)?;
        let mut arr = Zeroizing::new([0u8; 32]);
        if raw_vec.len() != 32 {
            return Err(RelayError::crypto("corrupted in-memory Ed25519 key"));
        }
        arr.copy_from_slice(&raw_vec);
        let sk = SigningKey::from_bytes(&arr);
        f(&sk)
    }

    /// Decrypt the X25519 secret into a `Zeroizing` buffer only for the scope
    /// of `f`, then wipe RAM immediately.
    pub fn with_x25519_secret<T>(&self, f: impl FnOnce(&StaticSecret) -> Result<T>) -> Result<T> {
        let raw_vec = open_with_kek(&self.session_ram_key, b"ram:x", &self.x_secret_sealed)?;
        let mut arr = Zeroizing::new([0u8; 32]);
        if raw_vec.len() != 32 {
            return Err(RelayError::crypto("corrupted in-memory X25519 key"));
        }
        arr.copy_from_slice(&raw_vec);
        let xs = StaticSecret::from(*arr);
        f(&xs)
    }

    pub fn sign_bytes(&self, bytes: &[u8]) -> Result<[u8; 64]> {
        self.with_signing_key(|sk| Ok(sk.sign(bytes).to_bytes()))
    }

    pub fn x25519_diffie_hellman(&self, peer_public: &PublicKey) -> Result<x25519_dalek::SharedSecret> {
        self.with_x25519_secret(|xs| Ok(xs.diffie_hellman(peer_public)))
    }

    pub fn secret_ed25519(&self) -> Result<Zeroizing<[u8; 32]>> {
        let raw_vec = open_with_kek(&self.session_ram_key, b"ram:ed", &self.ed_secret_sealed)?;
        let mut arr = Zeroizing::new([0u8; 32]);
        if raw_vec.len() != 32 {
            return Err(RelayError::crypto("corrupted Ed25519 key"));
        }
        arr.copy_from_slice(&raw_vec);
        Ok(arr)
    }

    pub fn secret_x25519(&self) -> Result<Zeroizing<[u8; 32]>> {
        let raw_vec = open_with_kek(&self.session_ram_key, b"ram:x", &self.x_secret_sealed)?;
        let mut arr = Zeroizing::new([0u8; 32]);
        if raw_vec.len() != 32 {
            return Err(RelayError::crypto("corrupted X25519 key"));
        }
        arr.copy_from_slice(&raw_vec);
        Ok(arr)
    }

    pub fn secret_revocation(&self) -> Result<Option<Zeroizing<[u8; 32]>>> {
        let Some(sealed) = &self.revocation_secret_sealed else {
            return Ok(None);
        };
        let raw_vec = open_with_kek(&self.session_ram_key, b"ram:rev", sealed)?;
        let mut arr = Zeroizing::new([0u8; 32]);
        if raw_vec.len() != 32 {
            return Err(RelayError::crypto("corrupted revocation key"));
        }
        arr.copy_from_slice(&raw_vec);
        Ok(Some(arr))
    }

    /// Generate a fresh `(Ed25519_new, X25519_new)` pair and cross-sign a
    /// `KeyRotationCert` using both `Ed25519_old` and `Ed25519_new`.
    pub fn rotate(&self, new_nickname: Option<&str>) -> Result<(Self, KeyRotationCert)> {
        let nickname = match new_nickname {
            Some(n) => normalize_nickname(n)?,
            None => self.nickname.clone(),
        };
        let new_ed_secret = secure_random_zeroizing::<32>();
        let new_x_secret = secure_random_zeroizing::<32>();
        let rev_secret = self.secret_revocation()?;
        let new_seq = self.rotation_seq.saturating_add(1);
        let new_identity = Self::from_all_secret_parts(
            nickname.clone(),
            self.created_at_ms,
            new_seq,
            &new_ed_secret,
            &new_x_secret,
            Some(self.revocation_public),
            rev_secret.as_deref(),
        )?;

        let mut cert = KeyRotationCert {
            version: 1,
            old_ed25519: self.ed_public,
            new_ed25519: new_identity.ed25519_public(),
            new_x25519: new_identity.x25519_public(),
            nickname,
            rotated_at_ms: now_ms(),
            seq: new_seq,
            sig_by_old: [0u8; 64],
            sig_by_new: [0u8; 64],
        };
        let canonical = cert.canonical_bytes()?;
        cert.sig_by_old = self.sign_bytes(&canonical)?;
        cert.sig_by_new = new_identity.sign_bytes(&canonical)?;
        Ok((new_identity, cert))
    }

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

    pub fn user_id(&self) -> String {
        hex::encode(self.ed_public)
    }

    pub fn fingerprint(&self) -> String {
        fingerprint(&self.ed_public)
    }

    pub fn info(&self) -> IdentityInfo {
        IdentityInfo {
            user_id: self.user_id(),
            nickname: self.nickname.clone(),
            ed25519_public_key: self.ed_public.to_vec(),
            x25519_public_key: self.x_public.to_vec(),
            revocation_public_key: self.revocation_public.to_vec(),
            rotation_seq: self.rotation_seq,
            qr_payload: self.qr_payload(),
            created_at_ms: self.created_at_ms,
        }
    }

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

pub fn verify_rotation_cert(cert: &KeyRotationCert) -> Result<()> {
    if cert.version != 1 {
        return Err(RelayError::protocol("unsupported KeyRotationCert version"));
    }
    if cert.old_ed25519 == cert.new_ed25519 {
        return Err(RelayError::protocol("rotation cert must rotate to a distinct key"));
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
        return Err(RelayError::protocol("unsupported KeyRevocationCert version"));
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
        return Err(RelayError::invalid("unsupported revocation key bundle version"));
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
        return Err(RelayError::invalid("revocation bundle has invalid key lengths"));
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

pub fn direct_chat_id(a: &str, b: &str) -> String {
    if a <= b {
        format!("dm:{a}:{b}")
    } else {
        format!("dm:{b}:{a}")
    }
}

#[allow(dead_code)]
pub fn test_fingerprint_of(key: &[u8; 32]) -> String {
    crypto::fingerprint(key)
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
        assert_eq!(
            parsed.revocation_public_key,
            Some(identity.revocation_public())
        );

        let mut tampered = identity.qr_payload();
        let last = tampered.pop().unwrap();
        tampered.push(if last == 'A' { 'B' } else { 'A' });
        assert!(parse_qr_payload(&tampered).is_err());
    }

    #[test]
    fn rotation_cross_signing_and_revocation_bundle_roundtrip() {
        let old_id = Identity::generate("Alice").unwrap();
        let (new_id, cert) = old_id.rotate(None).unwrap();
        assert_eq!(cert.old_ed25519, old_id.ed25519_public());
        assert_eq!(cert.new_ed25519, new_id.ed25519_public());
        assert_eq!(cert.seq, 1);
        verify_rotation_cert(&cert).unwrap();

        let bundle = new_id.export_revocation_bundle().unwrap();
        let parsed = parse_revocation_bundle(&bundle).unwrap();
        assert_eq!(parsed.revocation_public, old_id.revocation_public());
        let rev_cert = sign_revocation_cert(
            new_id.ed25519_public(),
            &parsed.revocation_secret,
            None,
            None,
            "device stolen",
        )
        .unwrap();
        verify_revocation_cert(&rev_cert).unwrap();
    }

    #[test]
    fn direct_chat_id_is_symmetric() {
        assert_eq!(direct_chat_id("a", "b"), direct_chat_id("b", "a"));
    }
}
