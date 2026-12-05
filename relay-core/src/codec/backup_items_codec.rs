use crate::backup::{BackupMedia, BackupMessage, BackupSenderChain, BackupSkippedKey};
use crate::error::Result;
use crate::models::{MediaType, MessageKind, MessageStatus};

use super::{TlvReader, TlvWriter};

fn msg_kind_u8(k: MessageKind) -> u8 {
    match k {
        MessageKind::Text => 0,
        MessageKind::Image => 1,
        MessageKind::Voice => 2,
        MessageKind::File => 3,
        MessageKind::System => 4,
        MessageKind::Broadcast => 5,
    }
}

fn msg_kind_from_u8(v: u8) -> MessageKind {
    match v {
        0 => MessageKind::Text,
        1 => MessageKind::Image,
        2 => MessageKind::Voice,
        3 => MessageKind::File,
        5 => MessageKind::Broadcast,
        _ => MessageKind::System,
    }
}

fn msg_status_u8(s: MessageStatus) -> u8 {
    match s {
        MessageStatus::Queued => 0,
        MessageStatus::Sent => 1,
        MessageStatus::Delivered => 2,
        MessageStatus::Failed => 3,
        MessageStatus::Received => 4,
    }
}

fn msg_status_from_u8(v: u8) -> MessageStatus {
    match v {
        0 => MessageStatus::Queued,
        1 => MessageStatus::Sent,
        2 => MessageStatus::Delivered,
        3 => MessageStatus::Failed,
        _ => MessageStatus::Received,
    }
}

fn media_type_u8(m: MediaType) -> u8 {
    match m {
        MediaType::Image => 0,
        MediaType::Voice => 1,
        MediaType::File => 2,
    }
}

fn media_type_from_u8(v: u8) -> MediaType {
    match v {
        0 => MediaType::Image,
        1 => MediaType::Voice,
        _ => MediaType::File,
    }
}

pub fn encode_backup_sender_chain(sc: &BackupSenderChain) -> Vec<u8> {
    let mut w = TlvWriter::with_capacity(128);
    w.write_str(1, &sc.chat_id);
    w.write_str(2, &sc.sender_id);
    w.write_u64(3, sc.epoch);
    w.write_u32(4, sc.chain_index);
    w.write_bytes(5, &sc.chain_key);
    w.into_vec()
}

pub fn decode_backup_sender_chain(bytes: &[u8]) -> Result<BackupSenderChain> {
    let mut r = TlvReader::new(bytes);
    let mut chat_id = String::new();
    let mut sender_id = String::new();
    let mut epoch = 0u64;
    let mut chain_index = 0u32;
    let mut chain_key = [0u8; 32];
    while let Some((f, wt)) = r.next_field()? {
        match f {
            1 => chat_id = r.read_str(wt)?,
            2 => sender_id = r.read_str(wt)?,
            3 => epoch = r.read_u64(wt)?,
            4 => chain_index = r.read_u32(wt)?,
            5 => chain_key = r.read_fixed_bytes::<32>(wt)?,
            _ => r.skip_field(wt)?,
        }
    }
    Ok(BackupSenderChain {
        chat_id,
        sender_id,
        epoch,
        chain_index,
        chain_key,
    })
}

pub fn encode_backup_skipped_key(sk: &BackupSkippedKey) -> Vec<u8> {
    let mut w = TlvWriter::with_capacity(128);
    w.write_str(1, &sk.chat_id);
    w.write_str(2, &sk.sender_id);
    w.write_u64(3, sk.epoch);
    w.write_u32(4, sk.msg_index);
    w.write_bytes(5, &sk.message_key);
    w.into_vec()
}

pub fn decode_backup_skipped_key(bytes: &[u8]) -> Result<BackupSkippedKey> {
    let mut r = TlvReader::new(bytes);
    let mut chat_id = String::new();
    let mut sender_id = String::new();
    let mut epoch = 0u64;
    let mut msg_index = 0u32;
    let mut message_key = [0u8; 32];
    while let Some((f, wt)) = r.next_field()? {
        match f {
            1 => chat_id = r.read_str(wt)?,
            2 => sender_id = r.read_str(wt)?,
            3 => epoch = r.read_u64(wt)?,
            4 => msg_index = r.read_u32(wt)?,
            5 => message_key = r.read_fixed_bytes::<32>(wt)?,
            _ => r.skip_field(wt)?,
        }
    }
    Ok(BackupSkippedKey {
        chat_id,
        sender_id,
        epoch,
        msg_index,
        message_key,
    })
}

pub fn encode_backup_message(m: &BackupMessage) -> Vec<u8> {
    let mut w = TlvWriter::with_capacity(256);
    w.write_str(1, &m.id);
    w.write_str(2, &m.chat_id);
    w.write_str(3, &m.sender_id);
    w.write_str(4, &m.sender_name);
    w.write_u8(5, msg_kind_u8(m.kind));
    w.write_str(6, &m.text);
    w.write_optional_str(7, m.reply_to_id.as_deref());
    w.write_u8(8, msg_status_u8(m.status));
    w.write_bool(9, m.is_outgoing);
    w.write_i64(10, m.timestamp_ms);
    w.write_optional_i64(11, m.delivered_at_ms);
    w.write_optional_str(12, m.packet_id.as_deref());
    w.write_optional_str(13, m.media_id.as_deref());
    w.write_optional_u32(14, m.ttl_after_read_sec);
    w.write_optional_i64(15, m.delete_at_ms);
    w.into_vec()
}

pub fn decode_backup_message(bytes: &[u8]) -> Result<BackupMessage> {
    let mut r = TlvReader::new(bytes);
    let mut m = BackupMessage {
        id: String::new(),
        chat_id: String::new(),
        sender_id: String::new(),
        sender_name: String::new(),
        kind: MessageKind::Text,
        text: String::new(),
        reply_to_id: None,
        status: MessageStatus::Received,
        is_outgoing: false,
        timestamp_ms: 0,
        delivered_at_ms: None,
        packet_id: None,
        media_id: None,
        ttl_after_read_sec: None,
        delete_at_ms: None,
    };
    while let Some((f, wt)) = r.next_field()? {
        match f {
            1 => m.id = r.read_str(wt)?,
            2 => m.chat_id = r.read_str(wt)?,
            3 => m.sender_id = r.read_str(wt)?,
            4 => m.sender_name = r.read_str(wt)?,
            5 => m.kind = msg_kind_from_u8(r.read_u8(wt)?),
            6 => m.text = r.read_str(wt)?,
            7 => m.reply_to_id = Some(r.read_str(wt)?),
            8 => m.status = msg_status_from_u8(r.read_u8(wt)?),
            9 => m.is_outgoing = r.read_bool(wt)?,
            10 => m.timestamp_ms = r.read_i64(wt)?,
            11 => m.delivered_at_ms = Some(r.read_i64(wt)?),
            12 => m.packet_id = Some(r.read_str(wt)?),
            13 => m.media_id = Some(r.read_str(wt)?),
            14 => m.ttl_after_read_sec = Some(r.read_u32(wt)?),
            15 => m.delete_at_ms = Some(r.read_i64(wt)?),
            _ => r.skip_field(wt)?,
        }
    }
    Ok(m)
}

pub fn encode_backup_media(md: &BackupMedia) -> Vec<u8> {
    let mut w = TlvWriter::with_capacity(192);
    w.write_str(1, &md.id);
    w.write_str(2, &md.message_id);
    w.write_str(3, &md.chat_id);
    w.write_u8(4, media_type_u8(md.media_type));
    w.write_str(5, &md.mime_type);
    w.write_str(6, &md.file_name);
    w.write_u64(7, md.size_bytes);
    w.write_optional_u32(8, md.duration_ms);
    w.write_optional_u32(9, md.width);
    w.write_optional_u32(10, md.height);
    w.write_u32(11, md.chunk_size);
    w.write_u32(12, md.total_chunks);
    w.write_str(13, &md.sha256_hex);
    w.into_vec()
}

pub fn decode_backup_media(bytes: &[u8]) -> Result<BackupMedia> {
    let mut r = TlvReader::new(bytes);
    let mut md = BackupMedia {
        id: String::new(),
        message_id: String::new(),
        chat_id: String::new(),
        media_type: MediaType::File,
        mime_type: String::new(),
        file_name: String::new(),
        size_bytes: 0,
        duration_ms: None,
        width: None,
        height: None,
        chunk_size: 0,
        total_chunks: 0,
        sha256_hex: String::new(),
    };
    while let Some((f, wt)) = r.next_field()? {
        match f {
            1 => md.id = r.read_str(wt)?,
            2 => md.message_id = r.read_str(wt)?,
            3 => md.chat_id = r.read_str(wt)?,
            4 => md.media_type = media_type_from_u8(r.read_u8(wt)?),
            5 => md.mime_type = r.read_str(wt)?,
            6 => md.file_name = r.read_str(wt)?,
            7 => md.size_bytes = r.read_u64(wt)?,
            8 => md.duration_ms = Some(r.read_u32(wt)?),
            9 => md.width = Some(r.read_u32(wt)?),
            10 => md.height = Some(r.read_u32(wt)?),
            11 => md.chunk_size = r.read_u32(wt)?,
            12 => md.total_chunks = r.read_u32(wt)?,
            13 => md.sha256_hex = r.read_str(wt)?,
            _ => r.skip_field(wt)?,
        }
    }
    Ok(md)
}
