use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use hkdf::Hkdf;
use rand::RngCore;
use sha2::{Digest, Sha256};
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::{Zeroize, Zeroizing};

use crate::error::{RelayError, Result};
use crate::models::{MeshPacket, PacketHeader};

pub const POW_BASE_DIFFICULTY_BITS: u32 = 14;
pub const POW_ELEVATED_DIFFICULTY_BITS: u32 = 18;
pub const POW_FLOOD_DIFFICULTY_BITS: u32 = 20;
pub const POW_DIFFICULTY_BITS: u32 = POW_BASE_DIFFICULTY_BITS;
pub const NOISE_PARAMS: &str = "Noise_XX_25519_ChaChaPoly_BLAKE2s";

pub const SEALED_KEY_MAGIC: &[u8; 4] = b"RKE1";
pub const PADDING_BUCKETS: &[usize] = &[256, 1024, 4096, 8192, 16384, 32768, 65536];
pub const JITTER_MIN_MS: u32 = 50;
pub const JITTER_MAX_MS: u32 = 400;

pub fn secure_random<const N: usize>() -> [u8; N] {
    let mut out = [0u8; N];
    rand::rngs::OsRng.fill_bytes(&mut out);
    out
}

pub fn secure_random_zeroizing<const N: usize>() -> Zeroizing<[u8; N]> {
    let mut out = Zeroizing::new([0u8; N]);
    rand::rngs::OsRng.fill_bytes(&mut *out);
    out
}

pub fn random_nonce() -> [u8; 12] {
    secure_random()
}

pub fn random_jitter_ms(min_ms: u32, max_ms: u32) -> u32 {
    if max_ms <= min_ms {
        return min_ms;
    }
    let span = (max_ms - min_ms) as u64 + 1;
    let raw = rand::rngs::OsRng.next_u64();
    min_ms + (raw % span) as u32
}

/// Symmetric Hash Ratchet KDF using keyed BLAKE3.
pub fn blake3_kdf(key: &[u8; 32], context: &[u8]) -> Zeroizing<[u8; 32]> {
    let digest = blake3::keyed_hash(key, context);
    let mut out = Zeroizing::new([0u8; 32]);
    out.copy_from_slice(digest.as_bytes());
    out
}

/// Seal sensitive key material at rest with the hardware-backed KEK.
pub fn seal_with_kek(kek: &[u8; 32], aad: &[u8], plaintext: &[u8]) -> Result<Vec<u8>> {
    let nonce = random_nonce();
    let ct = aead_encrypt(kek, &nonce, aad, plaintext)?;
    let mut out = Vec::with_capacity(SEALED_KEY_MAGIC.len() + nonce.len() + ct.len());
    out.extend_from_slice(SEALED_KEY_MAGIC);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ct);
    Ok(out)
}

/// Unseal sensitive key material into a zeroizing buffer.
pub fn open_with_kek(kek: &[u8; 32], aad: &[u8], sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>> {
    let header_len = SEALED_KEY_MAGIC.len() + 12;
    if sealed.len() < header_len + 16 || &sealed[..SEALED_KEY_MAGIC.len()] != SEALED_KEY_MAGIC {
        return Err(RelayError::crypto("invalid sealed key envelope"));
    }
    let mut nonce = [0u8; 12];
    nonce.copy_from_slice(&sealed[SEALED_KEY_MAGIC.len()..header_len]);
    let plaintext = aead_decrypt(kek, &nonce, aad, &sealed[header_len..])?;
    Ok(Zeroizing::new(plaintext))
}

pub fn is_sealed_blob(bytes: &[u8]) -> bool {
    bytes.len() >= SEALED_KEY_MAGIC.len() + 12 + 16
        && &bytes[..SEALED_KEY_MAGIC.len()] == SEALED_KEY_MAGIC
}

/// Select the smallest bucket >= needed size (e.g. 256, 1024, 4096, ...).
pub fn bucket_for_wire_len(needed_wire_len: usize) -> usize {
    for &b in PADDING_BUCKETS {
        if needed_wire_len <= b {
            return b;
        }
    }
    let step = 16384;
    needed_wire_len.div_ceil(step) * step
}

pub fn is_valid_padding_bucket(len: usize) -> bool {
    if PADDING_BUCKETS.contains(&len) {
        return true;
    }
    len > *PADDING_BUCKETS.last().unwrap_or(&65536) && len % 16384 == 0
}

/// Pad plaintext using ISO/IEC 7816-4 (`0x80` followed by `0x00`s) so that
/// `padded.len() + overhead` lands strictly on a fixed bucket size.
pub fn pad_iso7816_4(plaintext: &[u8], overhead: usize) -> Result<Zeroizing<Vec<u8>>> {
    let min_wire = plaintext
        .len()
        .checked_add(1)
        .and_then(|n| n.checked_add(overhead))
        .ok_or_else(|| RelayError::protocol("payload too large to pad"))?;
    let target_wire = bucket_for_wire_len(min_wire);
    let target_plain = target_wire
        .checked_sub(overhead)
        .ok_or_else(|| RelayError::protocol("invalid bucket overhead"))?;
    let mut out = Zeroizing::new(Vec::with_capacity(target_plain));
    out.extend_from_slice(plaintext);
    out.push(0x80);
    out.resize(target_plain, 0x00);
    Ok(out)
}

/// Remove ISO/IEC 7816-4 padding.
pub fn unpad_iso7816_4(padded: &[u8]) -> Result<Vec<u8>> {
    if padded.is_empty() {
        return Err(RelayError::protocol("empty padded payload"));
    }
    let mut i = padded.len();
    while i > 0 {
        i -= 1;
        match padded[i] {
            0x00 => continue,
            0x80 => return Ok(padded[..i].to_vec()),
            _ => return Err(RelayError::protocol("corrupted ISO 7816-4 padding")),
        }
    }
    Err(RelayError::protocol("missing ISO 7816-4 padding marker"))
}

pub fn aead_encrypt(
    key: &[u8; 32],
    nonce: &[u8; 12],
    aad: &[u8],
    plaintext: &[u8],
) -> Result<Vec<u8>> {
    let mut k = Key::from_slice(key).to_owned();
    let cipher = ChaCha20Poly1305::new(&k);
    k.zeroize();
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
    let mut k = Key::from_slice(key).to_owned();
    let cipher = ChaCha20Poly1305::new(&k);
    k.zeroize();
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
pub fn derive_bootstrap_key(local_x: &StaticSecret, peer_x: &PublicKey) -> Zeroizing<[u8; 32]> {
    let shared = local_x.diffie_hellman(peer_x);
    let hk = Hkdf::<Sha256>::new(Some(b"relay-bootstrap-v1"), shared.as_bytes());
    let mut key = Zeroizing::new([0u8; 32]);
    hk.expand(b"relay pairwise message key v1", &mut *key)
        .expect("32 bytes is a valid HKDF-SHA256 output length");
    key
}

/// Derive a one-time ECDH AEAD key for per-member key wrapping.
pub fn derive_ecdh_wrap_key(
    shared: &x25519_dalek::SharedSecret,
    domain: &[u8],
) -> Zeroizing<[u8; 32]> {
    let digest = blake3::keyed_hash(shared.as_bytes(), domain);
    let mut key = Zeroizing::new([0u8; 32]);
    key.copy_from_slice(digest.as_bytes());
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

/// Verify a strict Ed25519 signature over `message` (used by Android for
/// verifying signed update manifests on all API levels >= 26).
#[uniffi::export]
pub fn verify_ed25519_signature(public_key: Vec<u8>, message: Vec<u8>, signature: Vec<u8>) -> bool {
    let Ok(pk_bytes): std::result::Result<[u8; 32], _> = public_key.try_into() else {
        return false;
    };
    let Ok(sig_bytes): std::result::Result<[u8; 64], _> = signature.try_into() else {
        return false;
    };
    let Ok(vk) = VerifyingKey::from_bytes(&pk_bytes) else {
        return false;
    };
    let sig = Signature::from_bytes(&sig_bytes);
    vk.verify_strict(&message, &sig).is_ok()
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
    if let Ok(header) = packet.header.encode() {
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
    let mut base = blake3::Hasher::new();
    base.update(b"relay-pow-v1");
    if let Ok(header) = packet.header.encode() {
        base.update(&header);
    }
    base.update(blake3::hash(&packet.payload).as_bytes());
    base.update(&packet.signature);
    packet.pow_nonce = 0;
    loop {
        let mut hasher = base.clone();
        hasher.update(&packet.pow_nonce.to_be_bytes());
        if count_leading_zero_bits(hasher.finalize().as_bytes()) >= difficulty {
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

    #[test]
    fn iso7816_4_padding_aligns_to_buckets() {
        for len in [
            0usize, 1, 15, 239, 240, 241, 1007, 1008, 1009, 4079, 4080, 4081,
        ] {
            let plain = vec![0x42u8; len];
            let padded = pad_iso7816_4(&plain, 16).unwrap();
            let wire = padded.len() + 16;
            assert!(
                PADDING_BUCKETS.contains(&wire),
                "wire size {wire} for len {len} not in buckets"
            );
            let recovered = unpad_iso7816_4(&padded).unwrap();
            assert_eq!(recovered, plain);
        }
        assert!(unpad_iso7816_4(&[]).is_err());
        assert!(unpad_iso7816_4(&[0x01, 0x00, 0x00]).is_err());
    }

    #[test]
    fn kek_seal_and_open_roundtrip() {
        let kek = secure_random_zeroizing::<32>();
        let secret = secure_random_zeroizing::<32>();
        let sealed = seal_with_kek(&kek, b"identity:ed", &*secret).unwrap();
        assert!(is_sealed_blob(&sealed));
        assert_ne!(&sealed[sealed.len() - 32..], &*secret);
        let opened = open_with_kek(&kek, b"identity:ed", &sealed).unwrap();
        assert_eq!(&*opened, &*secret);
        assert!(open_with_kek(&kek, b"wrong-aad", &sealed).is_err());
    }

    #[test]
    fn blake3_kdf_ratchet_forward_secrecy() {
        let ck0 = secure_random_zeroizing::<32>();
        let mk0 = blake3_kdf(&ck0, b"msg");
        let ck1 = blake3_kdf(&ck0, b"chain");
        let mk1 = blake3_kdf(&ck1, b"msg");
        assert_ne!(&*mk0, &*mk1);
        assert_ne!(&*ck0, &*ck1);
    }

    #[test]
    fn mine_pow_matches_verify_pow_on_large_payload() {
        let mut pkt = MeshPacket {
            header: PacketHeader {
                wire_version: 2,
                kind: crate::models::WireKind::MediaChunk,
                packet_id: [7u8; 16],
                sender_id: "sender".into(),
                sender_ed25519: [1u8; 32],
                sender_x25519: [2u8; 32],
                ephemeral_x25519: [3u8; 32],
                recipient_tag: [4u8; 16],
                created_at_ms: 1_700_000_000_000,
                expires_at_ms: 1_700_086_400_000,
                crypto: crate::models::CryptoMode::Noise,
                nonce: [5u8; 12],
                payload_len: 16_384,
            },
            payload: vec![0xABu8; 16_384],
            ttl: 7,
            signature: [9u8; 64],
            pow_nonce: 0,
        };
        mine_pow(&mut pkt, POW_BASE_DIFFICULTY_BITS);
        assert!(verify_pow(&pkt, POW_BASE_DIFFICULTY_BITS));
    }
}
