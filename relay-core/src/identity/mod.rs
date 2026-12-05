use ed25519_dalek::{Signer, SigningKey};
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::{ZeroizeOnDrop, Zeroizing};

use crate::crypto::{self, fingerprint, open_with_kek, seal_with_kek, secure_random_zeroizing};
use crate::error::{RelayError, Result};
use crate::models::{now_ms, IdentityInfo, KeyRotationCert};

mod certs;
mod qr;
#[cfg(test)]
mod tests;

pub use certs::*;
pub use qr::*;

pub const QR_PREFIX: &str = "relay://id/v1/";
pub const PEER_QR_PREFIX: &str = "relay://peer?";
pub const REVOKE_KEY_PREFIX: &str = "relay://revoke-key/v1/";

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
            None => (revocation_public_override.unwrap_or([0u8; 32]), None),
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

    pub fn x25519_diffie_hellman(
        &self,
        peer_public: &PublicKey,
    ) -> Result<x25519_dalek::SharedSecret> {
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
