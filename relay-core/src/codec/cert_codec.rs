use crate::error::{RelayError, Result};
use crate::models::{
    KeyRevocationCert, KeyRotationCert, MediaManifest, MediaType, MemberDescriptor,
};

use super::{TlvReader, TlvWriter};

fn media_type_to_u8(mt: MediaType) -> u8 {
    match mt {
        MediaType::Image => 0,
        MediaType::Voice => 1,
        MediaType::File => 2,
    }
}

fn media_type_from_u8(v: u8) -> Result<MediaType> {
    match v {
        0 => Ok(MediaType::Image),
        1 => Ok(MediaType::Voice),
        2 => Ok(MediaType::File),
        _ => Err(RelayError::protocol("unknown MediaType in TLV")),
    }
}

pub fn encode_media_manifest(m: &MediaManifest) -> Vec<u8> {
    let mut w = TlvWriter::with_capacity(128);
    w.write_str(1, &m.media_id);
    w.write_u8(2, media_type_to_u8(m.media_type));
    w.write_str(3, &m.mime_type);
    w.write_str(4, &m.file_name);
    w.write_u64(5, m.size_bytes);
    w.write_u32(6, m.chunk_size);
    w.write_u32(7, m.total_chunks);
    w.write_str(8, &m.sha256_hex);
    w.write_optional_u32(9, m.duration_ms);
    w.write_optional_u32(10, m.width);
    w.write_optional_u32(11, m.height);
    w.into_vec()
}

pub fn decode_media_manifest(bytes: &[u8]) -> Result<MediaManifest> {
    let mut r = TlvReader::new(bytes);
    let mut media_id = String::new();
    let mut media_type = MediaType::File;
    let mut mime_type = String::new();
    let mut file_name = String::new();
    let mut size_bytes = 0u64;
    let mut chunk_size = 0u32;
    let mut total_chunks = 0u32;
    let mut sha256_hex = String::new();
    let mut duration_ms = None;
    let mut width = None;
    let mut height = None;

    while let Some((field, wt)) = r.next_field()? {
        match field {
            1 => media_id = r.read_str(wt)?,
            2 => media_type = media_type_from_u8(r.read_u8(wt)?)?,
            3 => mime_type = r.read_str(wt)?,
            4 => file_name = r.read_str(wt)?,
            5 => size_bytes = r.read_u64(wt)?,
            6 => chunk_size = r.read_u32(wt)?,
            7 => total_chunks = r.read_u32(wt)?,
            8 => sha256_hex = r.read_str(wt)?,
            9 => duration_ms = Some(r.read_u32(wt)?),
            10 => width = Some(r.read_u32(wt)?),
            11 => height = Some(r.read_u32(wt)?),
            _ => r.skip_field(wt)?,
        }
    }
    Ok(MediaManifest {
        media_id,
        media_type,
        mime_type,
        file_name,
        size_bytes,
        chunk_size,
        total_chunks,
        sha256_hex,
        duration_ms,
        width,
        height,
    })
}

pub fn encode_member_descriptor(m: &MemberDescriptor) -> Vec<u8> {
    let mut w = TlvWriter::with_capacity(128);
    w.write_str(1, &m.user_id);
    w.write_str(2, &m.nickname);
    w.write_bytes(3, &m.ed25519_public_key);
    w.write_bytes(4, &m.x25519_public_key);
    w.into_vec()
}

pub fn decode_member_descriptor(bytes: &[u8]) -> Result<MemberDescriptor> {
    let mut r = TlvReader::new(bytes);
    let mut user_id = String::new();
    let mut nickname = String::new();
    let mut ed25519_public_key = [0u8; 32];
    let mut x25519_public_key = [0u8; 32];
    while let Some((field, wt)) = r.next_field()? {
        match field {
            1 => user_id = r.read_str(wt)?,
            2 => nickname = r.read_str(wt)?,
            3 => ed25519_public_key = r.read_fixed_bytes::<32>(wt)?,
            4 => x25519_public_key = r.read_fixed_bytes::<32>(wt)?,
            _ => r.skip_field(wt)?,
        }
    }
    Ok(MemberDescriptor {
        user_id,
        nickname,
        ed25519_public_key,
        x25519_public_key,
    })
}

pub fn encode_key_rotation_canonical(c: &KeyRotationCert) -> Vec<u8> {
    let mut w = TlvWriter::with_capacity(160);
    w.write_str(1, "relay-key-rotation-v1");
    w.write_u8(2, c.version);
    w.write_bytes(3, &c.old_ed25519);
    w.write_bytes(4, &c.new_ed25519);
    w.write_bytes(5, &c.new_x25519);
    w.write_str(6, &c.nickname);
    w.write_i64(7, c.rotated_at_ms);
    w.write_u64(8, c.seq);
    w.into_vec()
}

pub fn encode_key_rotation_cert(c: &KeyRotationCert) -> Vec<u8> {
    let mut w = TlvWriter::with_capacity(300);
    w.write_u8(1, c.version);
    w.write_bytes(2, &c.old_ed25519);
    w.write_bytes(3, &c.new_ed25519);
    w.write_bytes(4, &c.new_x25519);
    w.write_str(5, &c.nickname);
    w.write_i64(6, c.rotated_at_ms);
    w.write_u64(7, c.seq);
    w.write_bytes(8, &c.sig_by_old);
    w.write_bytes(9, &c.sig_by_new);
    w.into_vec()
}

pub fn decode_key_rotation_cert(bytes: &[u8]) -> Result<KeyRotationCert> {
    let mut r = TlvReader::new(bytes);
    let mut version = 1u8;
    let mut old_ed25519 = [0u8; 32];
    let mut new_ed25519 = [0u8; 32];
    let mut new_x25519 = [0u8; 32];
    let mut nickname = String::new();
    let mut rotated_at_ms = 0i64;
    let mut seq = 0u64;
    let mut sig_by_old = [0u8; 64];
    let mut sig_by_new = [0u8; 64];

    while let Some((field, wt)) = r.next_field()? {
        match field {
            1 => version = r.read_u8(wt)?,
            2 => old_ed25519 = r.read_fixed_bytes::<32>(wt)?,
            3 => new_ed25519 = r.read_fixed_bytes::<32>(wt)?,
            4 => new_x25519 = r.read_fixed_bytes::<32>(wt)?,
            5 => nickname = r.read_str(wt)?,
            6 => rotated_at_ms = r.read_i64(wt)?,
            7 => seq = r.read_u64(wt)?,
            8 => sig_by_old = r.read_fixed_bytes::<64>(wt)?,
            9 => sig_by_new = r.read_fixed_bytes::<64>(wt)?,
            _ => r.skip_field(wt)?,
        }
    }
    Ok(KeyRotationCert {
        version,
        old_ed25519,
        new_ed25519,
        new_x25519,
        nickname,
        rotated_at_ms,
        seq,
        sig_by_old,
        sig_by_new,
    })
}

pub fn encode_key_revocation_canonical(c: &KeyRevocationCert) -> Vec<u8> {
    let mut w = TlvWriter::with_capacity(192);
    w.write_str(1, "relay-key-revocation-v1");
    w.write_u8(2, c.version);
    w.write_bytes(3, &c.revoked_ed25519);
    w.write_bytes(4, &c.revocation_public);
    w.write_optional_bytes(5, c.replacement_ed25519.as_ref().map(|k| k.as_slice()));
    w.write_optional_bytes(6, c.replacement_x25519.as_ref().map(|k| k.as_slice()));
    w.write_i64(7, c.revoked_at_ms);
    w.write_str(8, &c.reason);
    w.into_vec()
}

pub fn encode_key_revocation_cert(c: &KeyRevocationCert) -> Vec<u8> {
    let mut w = TlvWriter::with_capacity(256);
    w.write_u8(1, c.version);
    w.write_bytes(2, &c.revoked_ed25519);
    w.write_bytes(3, &c.revocation_public);
    w.write_optional_bytes(4, c.replacement_ed25519.as_ref().map(|k| k.as_slice()));
    w.write_optional_bytes(5, c.replacement_x25519.as_ref().map(|k| k.as_slice()));
    w.write_i64(6, c.revoked_at_ms);
    w.write_str(7, &c.reason);
    w.write_bytes(8, &c.sig_by_revocation);
    w.into_vec()
}

pub fn decode_key_revocation_cert(bytes: &[u8]) -> Result<KeyRevocationCert> {
    let mut r = TlvReader::new(bytes);
    let mut version = 1u8;
    let mut revoked_ed25519 = [0u8; 32];
    let mut revocation_public = [0u8; 32];
    let mut replacement_ed25519 = None;
    let mut replacement_x25519 = None;
    let mut revoked_at_ms = 0i64;
    let mut reason = String::new();
    let mut sig_by_revocation = [0u8; 64];

    while let Some((field, wt)) = r.next_field()? {
        match field {
            1 => version = r.read_u8(wt)?,
            2 => revoked_ed25519 = r.read_fixed_bytes::<32>(wt)?,
            3 => revocation_public = r.read_fixed_bytes::<32>(wt)?,
            4 => replacement_ed25519 = Some(r.read_fixed_bytes::<32>(wt)?),
            5 => replacement_x25519 = Some(r.read_fixed_bytes::<32>(wt)?),
            6 => revoked_at_ms = r.read_i64(wt)?,
            7 => reason = r.read_str(wt)?,
            8 => sig_by_revocation = r.read_fixed_bytes::<64>(wt)?,
            _ => r.skip_field(wt)?,
        }
    }
    Ok(KeyRevocationCert {
        version,
        revoked_ed25519,
        revocation_public,
        replacement_ed25519,
        replacement_x25519,
        revoked_at_ms,
        reason,
        sig_by_revocation,
    })
}
