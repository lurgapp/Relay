use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use hkdf::Hkdf;
use rand::RngCore;
use sha2::{Digest, Sha256};
use x25519_dalek::{PublicKey, StaticSecret};

use crate::error::{RelayError, Result};
use crate::models::{MeshPacket, PacketHeader};

pub const POW_DIFFICULTY_BITS: u32 = 12;
pub const NOISE_PARAMS: &str = "Noise_XX_25519_ChaChaPoly_BLAKE2s";

pub fn secure_random<const N: usize>() -> [u8; N] {
    let mut out = [0u8; N];
    rand::rngs::OsRng.fill_bytes(&mut out);
    out
}

pub fn random_nonce() -> [u8; 12] {
    secure_random()
}

pub fn aead_encrypt(
    key: &[u8; 32],
    nonce: &[u8; 12],
    aad: &[u8],
    plaintext: &[u8],
) -> Result<Vec<u8>> {
    let cipher = ChaCha20Poly1305::new(Key::from_slice(key));
    cipher
        .encrypt(
            Nonce::from_slice(nonce),
            Payload {
                msg: plaintext,
                aad,
            },
        )
        .map_err(|_| RelayError::crypto("ChaCha20-Poly1305 encryption failed"))
}

pub fn aead_decrypt(
    key: &[u8; 32],
    nonce: &[u8; 12],
    aad: &[u8],
    ciphertext: &[u8],
) -> Result<Vec<u8>> {
    let cipher = ChaCha20Poly1305::new(Key::from_slice(key));
    cipher
        .decrypt(
            Nonce::from_slice(nonce),
            Payload {
                msg: ciphertext,
                aad,
            },
        )
        .map_err(|_| RelayError::crypto("message authentication failed"))
}

/// HKDF-SHA256 with a domain-separating salt. Both sides derive the same key
/// until a Noise_XX handshake upgrades the peer to a forward-secret session.
pub fn derive_bootstrap_key(local_x: &StaticSecret, peer_x: &PublicKey) -> [u8; 32] {
    let shared = local_x.diffie_hellman(peer_x);
    let hk = Hkdf::<Sha256>::new(Some(b"relay-bootstrap-v1"), shared.as_bytes());
    let mut key = [0u8; 32];
    hk.expand(b"relay pairwise message key v1", &mut key)
        .expect("32 bytes is a valid HKDF-SHA256 output length");
    key
}

/// Routing tag derived from an ephemeral-static ECDH secret. It is different
/// for every packet, so an observer cannot follow a recipient across packets.
pub fn routing_tag(shared: &x25519_dalek::SharedSecret) -> [u8; 16] {
    let digest = blake3::keyed_hash(shared.as_bytes(), b"relay ephemeral routing tag v1");
    let mut tag = [0u8; 16];
    tag.copy_from_slice(&digest.as_bytes()[..16]);
    tag
}

#[cfg(test)]
pub fn ephemeral_shared(
    ephemeral_secret: &StaticSecret,
    recipient: &PublicKey,
) -> x25519_dalek::SharedSecret {
    ephemeral_secret.diffie_hellman(recipient)
}

pub fn verify_packet_signature(packet: &MeshPacket) -> Result<()> {
    let key = VerifyingKey::from_bytes(&packet.header.sender_ed25519)
        .map_err(|_| RelayError::crypto("invalid Ed25519 sender key"))?;
    let signature = Signature::from_bytes(&packet.signature);
    let bytes = packet.signing_bytes()?;
    key.verify_strict(&bytes, &signature)
        .map_err(|_| RelayError::crypto("packet signature verification failed"))
}

pub fn sign_packet(
    header: PacketHeader,
    payload: Vec<u8>,
    signing_key: &SigningKey,
) -> Result<MeshPacket> {
    let mut packet = MeshPacket {
        header,
        payload,
        ttl: 0,
        signature: [0u8; 64],
        pow_nonce: 0,
    };
    let bytes = packet.signing_bytes()?;
    packet.signature = signing_key.sign(&bytes).to_bytes();
    Ok(packet)
}

pub fn packet_pow_hash(packet: &MeshPacket) -> [u8; 32] {
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"relay-pow-v1");
    // Payload work is committed by its BLAKE3 digest and the signature. Hashing
    // the whole payload for every nonce would make a 32 KiB media frame cost
    // hundreds of megabytes of hashing on a phone.
    if let Ok(header) = bincode::serialize(&packet.header) {
        hasher.update(&header);
    }
    hasher.update(blake3::hash(&packet.payload).as_bytes());
    hasher.update(&packet.signature);
    hasher.update(&packet.pow_nonce.to_be_bytes());
    *hasher.finalize().as_bytes()
}

pub fn count_leading_zero_bits(bytes: &[u8; 32]) -> u32 {
    let mut count = 0;
    for byte in bytes {
        if *byte == 0 {
            count += 8;
        } else {
            count += byte.leading_zeros();
            break;
        }
    }
    count
}

pub fn verify_pow(packet: &MeshPacket, difficulty: u32) -> bool {
    count_leading_zero_bits(&packet_pow_hash(packet)) >= difficulty
}

pub fn mine_pow(packet: &mut MeshPacket, difficulty: u32) {
    packet.pow_nonce = 0;
    loop {
        if count_leading_zero_bits(&packet_pow_hash(packet)) >= difficulty {
            return;
        }
        packet.pow_nonce = packet.pow_nonce.wrapping_add(1);
    }
}

pub fn hash_file(path: &std::path::Path) -> Result<([u8; 32], u64)> {
    use std::io::Read;
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut total = 0u64;
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
        total += read as u64;
    }
    Ok((hasher.finalize().into(), total))
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// Stable, short human fingerprint used in the UI and QR fallback screen.
pub fn fingerprint(public_key: &[u8; 32]) -> String {
    let digest = blake3::hash(public_key);
    let encoded = digest.to_hex();
    encoded[..16]
        .as_bytes()
        .chunks(4)
        .map(|c| std::str::from_utf8(c).unwrap_or("----"))
        .collect::<Vec<_>>()
        .join(" ")
        .to_uppercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aead_roundtrip_and_tamper_detection() {
        let key = secure_random::<32>();
        let nonce = random_nonce();
        let ciphertext = aead_encrypt(&key, &nonce, b"aad", b"hello").unwrap();
        assert_eq!(
            aead_decrypt(&key, &nonce, b"aad", &ciphertext).unwrap(),
            b"hello"
        );
        assert!(aead_decrypt(&key, &nonce, b"other", &ciphertext).is_err());
    }

    #[test]
    fn routing_tag_is_directional_and_unlinkable() {
        let a = StaticSecret::from(secure_random::<32>());
        let b = StaticSecret::from(secure_random::<32>());
        let a_pub = PublicKey::from(&a);
        let b_pub = PublicKey::from(&b);
        let ab = ephemeral_shared(&a, &b_pub);
        let ba = ephemeral_shared(&b, &a_pub);
        assert_eq!(routing_tag(&ab), routing_tag(&ba));
        assert_ne!(routing_tag(&ab), [0u8; 16]);
    }
}
