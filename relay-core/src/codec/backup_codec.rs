use crate::backup::{BackupChat, BackupContact, BackupIdentity, BackupPayload};
use crate::error::{RelayError, Result};
use crate::models::ChatKind;

use super::backup_items_codec::{
    decode_backup_media, decode_backup_message, decode_backup_sender_chain,
    decode_backup_skipped_key, encode_backup_media, encode_backup_message,
    encode_backup_sender_chain, encode_backup_skipped_key,
};
use super::cert_codec::{
    decode_key_rotation_cert, decode_member_descriptor, encode_key_rotation_cert,
    encode_member_descriptor,
};
use super::{TlvReader, TlvWriter};

fn chat_kind_u8(k: ChatKind) -> u8 {
    match k {
        ChatKind::Direct => 0,
        ChatKind::Group => 1,
        ChatKind::Broadcast => 2,
    }
}

fn chat_kind_from_u8(v: u8) -> ChatKind {
    match v {
        1 => ChatKind::Group,
        2 => ChatKind::Broadcast,
        _ => ChatKind::Direct,
    }
}

fn encode_backup_identity(id: &BackupIdentity) -> Vec<u8> {
    let mut w = TlvWriter::with_capacity(256);
    w.write_str(1, &id.nickname);
    w.write_i64(2, id.created_at_ms);
    w.write_u64(3, id.rotation_seq);
    w.write_bytes(4, &id.ed25519_secret);
    w.write_bytes(5, &id.x25519_secret);
    w.write_bytes(6, &id.ed25519_public);
    w.write_bytes(7, &id.x25519_public);
    w.write_optional_bytes(8, id.revocation_public.as_ref().map(|k| k.as_slice()));
    w.write_optional_bytes(9, id.revocation_secret.as_ref().map(|k| k.as_slice()));
    for cert in &id.rotation_certs {
        w.write_bytes(10, &encode_key_rotation_cert(cert));
    }
    w.into_vec()
}

fn decode_backup_identity(bytes: &[u8]) -> Result<BackupIdentity> {
    let mut r = TlvReader::new(bytes);
    let mut nickname = String::new();
    let mut created_at_ms = 0i64;
    let mut rotation_seq = 0u64;
    let mut ed25519_secret = [0u8; 32];
    let mut x25519_secret = [0u8; 32];
    let mut ed25519_public = [0u8; 32];
    let mut x25519_public = [0u8; 32];
    let mut revocation_public = None;
    let mut revocation_secret = None;
    let mut rotation_certs = Vec::new();

    while let Some((f, wt)) = r.next_field()? {
        match f {
            1 => nickname = r.read_str(wt)?,
            2 => created_at_ms = r.read_i64(wt)?,
            3 => rotation_seq = r.read_u64(wt)?,
            4 => ed25519_secret = r.read_fixed_bytes::<32>(wt)?,
            5 => x25519_secret = r.read_fixed_bytes::<32>(wt)?,
            6 => ed25519_public = r.read_fixed_bytes::<32>(wt)?,
            7 => x25519_public = r.read_fixed_bytes::<32>(wt)?,
            8 => revocation_public = Some(r.read_fixed_bytes::<32>(wt)?),
            9 => revocation_secret = Some(r.read_fixed_bytes::<32>(wt)?),
            10 => rotation_certs.push(decode_key_rotation_cert(r.read_bytes(wt)?)?),
            _ => r.skip_field(wt)?,
        }
    }
    Ok(BackupIdentity {
        nickname,
        created_at_ms,
        rotation_seq,
        ed25519_secret,
        x25519_secret,
        ed25519_public,
        x25519_public,
        revocation_public,
        revocation_secret,
        rotation_certs,
    })
}

fn encode_backup_contact(c: &BackupContact) -> Vec<u8> {
    let mut w = TlvWriter::with_capacity(256);
    w.write_str(1, &c.id);
    w.write_str(2, &c.nickname);
    w.write_str(3, &c.user_id);
    w.write_bytes(4, &c.ed25519_public_key);
    w.write_bytes(5, &c.x25519_public_key);
    w.write_optional_bytes(6, c.revocation_public_key.as_deref());
    w.write_str(7, &c.direct_chat_id);
    w.write_bool(8, c.verified);
    w.write_bool(9, c.key_changed_warning);
    w.write_bool(10, c.revoked);
    w.write_u64(11, c.rotation_seq);
    w.write_i64(12, c.added_at_ms);
    w.write_optional_i64(13, c.last_seen_ms);
    w.write_u32(14, c.capabilities);
    w.into_vec()
}

fn decode_backup_contact(bytes: &[u8]) -> Result<BackupContact> {
    let mut r = TlvReader::new(bytes);
    let mut c = BackupContact {
        id: String::new(),
        nickname: String::new(),
        user_id: String::new(),
        ed25519_public_key: Vec::new(),
        x25519_public_key: Vec::new(),
        revocation_public_key: None,
        direct_chat_id: String::new(),
        verified: false,
        key_changed_warning: false,
        revoked: false,
        rotation_seq: 0,
        added_at_ms: 0,
        last_seen_ms: None,
        capabilities: 0,
    };
    while let Some((f, wt)) = r.next_field()? {
        match f {
            1 => c.id = r.read_str(wt)?,
            2 => c.nickname = r.read_str(wt)?,
            3 => c.user_id = r.read_str(wt)?,
            4 => c.ed25519_public_key = r.read_bytes(wt)?.to_vec(),
            5 => c.x25519_public_key = r.read_bytes(wt)?.to_vec(),
            6 => c.revocation_public_key = Some(r.read_bytes(wt)?.to_vec()),
            7 => c.direct_chat_id = r.read_str(wt)?,
            8 => c.verified = r.read_bool(wt)?,
            9 => c.key_changed_warning = r.read_bool(wt)?,
            10 => c.revoked = r.read_bool(wt)?,
            11 => c.rotation_seq = r.read_u64(wt)?,
            12 => c.added_at_ms = r.read_i64(wt)?,
            13 => c.last_seen_ms = Some(r.read_i64(wt)?),
            14 => c.capabilities = r.read_u32(wt)?,
            _ => r.skip_field(wt)?,
        }
    }
    Ok(c)
}

fn encode_backup_chat(c: &BackupChat) -> Vec<u8> {
    let mut w = TlvWriter::with_capacity(256);
    w.write_str(1, &c.id);
    w.write_u8(2, chat_kind_u8(c.kind));
    w.write_str(3, &c.title);
    w.write_u8(4, c.ttl);
    w.write_optional_bytes(5, c.sender_key.as_ref().map(|k| k.as_slice()));
    w.write_u64(6, c.sender_key_epoch);
    w.write_optional_str(7, c.creator_id.as_deref());
    w.write_i64(8, c.created_at_ms);
    w.write_i64(9, c.last_message_at_ms);
    w.write_str(10, &c.last_message_preview);
    w.write_u32(11, c.unread);
    w.write_optional_u32(12, c.auto_delete_sec);
    for m in &c.members {
        w.write_bytes(13, &encode_member_descriptor(m));
    }
    w.write_u32(14, c.capabilities);
    w.into_vec()
}

fn decode_backup_chat(bytes: &[u8]) -> Result<BackupChat> {
    let mut r = TlvReader::new(bytes);
    let mut c = BackupChat {
        id: String::new(),
        kind: ChatKind::Direct,
        title: String::new(),
        ttl: 7,
        sender_key: None,
        sender_key_epoch: 0,
        creator_id: None,
        created_at_ms: 0,
        last_message_at_ms: 0,
        last_message_preview: String::new(),
        unread: 0,
        auto_delete_sec: None,
        capabilities: 0,
        members: Vec::new(),
    };
    while let Some((f, wt)) = r.next_field()? {
        match f {
            1 => c.id = r.read_str(wt)?,
            2 => c.kind = chat_kind_from_u8(r.read_u8(wt)?),
            3 => c.title = r.read_str(wt)?,
            4 => c.ttl = r.read_u8(wt)?,
            5 => c.sender_key = Some(r.read_fixed_bytes::<32>(wt)?),
            6 => c.sender_key_epoch = r.read_u64(wt)?,
            7 => c.creator_id = Some(r.read_str(wt)?),
            8 => c.created_at_ms = r.read_i64(wt)?,
            9 => c.last_message_at_ms = r.read_i64(wt)?,
            10 => c.last_message_preview = r.read_str(wt)?,
            11 => c.unread = r.read_u32(wt)?,
            12 => c.auto_delete_sec = Some(r.read_u32(wt)?),
            13 => c.members.push(decode_member_descriptor(r.read_bytes(wt)?)?),
            14 => c.capabilities = r.read_u32(wt)?,
            _ => r.skip_field(wt)?,
        }
    }
    Ok(c)
}

pub fn encode_backup_payload(p: &BackupPayload) -> Vec<u8> {
    let mut w = TlvWriter::with_capacity(4096);
    w.write_u8(1, p.version);
    w.write_i64(2, p.created_at_ms);
    w.write_bool(3, p.include_history);
    w.write_bytes(4, &encode_backup_identity(&p.identity));
    for c in &p.contacts {
        w.write_bytes(5, &encode_backup_contact(c));
    }
    for ch in &p.chats {
        w.write_bytes(6, &encode_backup_chat(ch));
    }
    for sc in &p.sender_chains {
        w.write_bytes(7, &encode_backup_sender_chain(sc));
    }
    for sk in &p.skipped_keys {
        w.write_bytes(8, &encode_backup_skipped_key(sk));
    }
    for m in &p.messages {
        w.write_bytes(9, &encode_backup_message(m));
    }
    for md in &p.media {
        w.write_bytes(10, &encode_backup_media(md));
    }
    w.into_vec()
}

pub fn decode_backup_payload(bytes: &[u8]) -> Result<BackupPayload> {
    let mut r = TlvReader::new(bytes);
    let mut version = 0u8;
    let mut created_at_ms = 0i64;
    let mut include_history = false;
    let mut identity: Option<BackupIdentity> = None;
    let mut contacts = Vec::new();
    let mut chats = Vec::new();
    let mut sender_chains = Vec::new();
    let mut skipped_keys = Vec::new();
    let mut messages = Vec::new();
    let mut media = Vec::new();

    while let Some((f, wt)) = r.next_field()? {
        match f {
            1 => version = r.read_u8(wt)?,
            2 => created_at_ms = r.read_i64(wt)?,
            3 => include_history = r.read_bool(wt)?,
            4 => identity = Some(decode_backup_identity(r.read_bytes(wt)?)?),
            5 => contacts.push(decode_backup_contact(r.read_bytes(wt)?)?),
            6 => chats.push(decode_backup_chat(r.read_bytes(wt)?)?),
            7 => sender_chains.push(decode_backup_sender_chain(r.read_bytes(wt)?)?),
            8 => skipped_keys.push(decode_backup_skipped_key(r.read_bytes(wt)?)?),
            9 => messages.push(decode_backup_message(r.read_bytes(wt)?)?),
            10 => media.push(decode_backup_media(r.read_bytes(wt)?)?),
            _ => r.skip_field(wt)?,
        }
    }
    Ok(BackupPayload {
        version,
        created_at_ms,
        include_history,
        identity: identity.ok_or_else(|| RelayError::protocol("malformed backup payload"))?,
        contacts,
        chats,
        sender_chains,
        skipped_keys,
        messages,
        media,
    })
}
