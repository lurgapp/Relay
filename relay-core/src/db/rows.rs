use rusqlite::Row;

use crate::models::{ChatKind, Contact, MediaInfo, MediaType, Message, MessageKind, MessageStatus};

pub(super) fn blob_id(bytes: Vec<u8>) -> rusqlite::Result<[u8; 16]> {
    bytes.try_into().map_err(|_| {
        rusqlite::Error::FromSqlConversionFailure(
            0,
            rusqlite::types::Type::Blob,
            Box::new(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "packet id must be 16 bytes",
            )),
        )
    })
}

pub fn media_type_str(media_type: MediaType) -> &'static str {
    match media_type {
        MediaType::Image => "image",
        MediaType::Voice => "voice",
        MediaType::File => "file",
    }
}

pub(super) fn parse_media_type(value: &str) -> MediaType {
    match value {
        "image" => MediaType::Image,
        "voice" => MediaType::Voice,
        _ => MediaType::File,
    }
}

pub(super) fn message_kind_str(kind: MessageKind) -> &'static str {
    match kind {
        MessageKind::Text => "text",
        MessageKind::Image => "image",
        MessageKind::Voice => "voice",
        MessageKind::File => "file",
        MessageKind::System => "system",
        MessageKind::Broadcast => "broadcast",
    }
}

pub(super) fn parse_message_kind(value: &str) -> MessageKind {
    match value {
        "text" => MessageKind::Text,
        "image" => MessageKind::Image,
        "voice" => MessageKind::Voice,
        "file" => MessageKind::File,
        "broadcast" => MessageKind::Broadcast,
        _ => MessageKind::System,
    }
}

pub(super) fn message_status_str(status: MessageStatus) -> &'static str {
    match status {
        MessageStatus::Queued => "queued",
        MessageStatus::Sent => "sent",
        MessageStatus::Delivered => "delivered",
        MessageStatus::Failed => "failed",
        MessageStatus::Received => "received",
    }
}

pub(super) fn parse_message_status(value: &str) -> MessageStatus {
    match value {
        "queued" => MessageStatus::Queued,
        "sent" => MessageStatus::Sent,
        "delivered" => MessageStatus::Delivered,
        "failed" => MessageStatus::Failed,
        _ => MessageStatus::Received,
    }
}

pub(super) fn parse_chat_kind(value: &str) -> ChatKind {
    match value {
        "group" => ChatKind::Group,
        "broadcast" => ChatKind::Broadcast,
        _ => ChatKind::Direct,
    }
}

pub(super) fn contact_from_row(row: &Row<'_>) -> rusqlite::Result<Contact> {
    let ed: Vec<u8> = row.get(3)?;
    let x: Vec<u8> = row.get(4)?;
    let rev: Option<Vec<u8>> = row.get(5)?;
    Ok(Contact {
        id: row.get(0)?,
        nickname: row.get(1)?,
        user_id: row.get(2)?,
        ed25519_public_key: ed,
        x25519_public_key: x,
        revocation_public_key: rev,
        direct_chat_id: row.get(6)?,
        verified: row.get::<_, i32>(7)? != 0,
        key_changed_warning: row.get::<_, i32>(8)? != 0,
        revoked: row.get::<_, i32>(9)? != 0,
        rotation_seq: row.get::<_, i64>(10)?.max(0) as u64,
        added_at_ms: row.get(11)?,
        last_seen_ms: row.get(12)?,
        capabilities: row.get::<_, i64>(13)?.max(0) as u32,
    })
}

pub(super) fn message_from_joined_row(row: &Row<'_>) -> rusqlite::Result<Message> {
    let kind: String = row.get(4)?;
    let status: String = row.get(7)?;
    let media = match row.get::<_, Option<String>>(12)? {
        Some(id) => Some(MediaInfo {
            id,
            media_type: parse_media_type(&row.get::<_, String>(13)?),
            mime_type: row.get(14)?,
            file_name: row.get(15)?,
            file_path: row.get(16)?,
            size_bytes: row.get::<_, i64>(17)?.max(0) as u64,
            duration_ms: row.get::<_, Option<i64>>(18)?.map(|v| v.max(0) as u32),
            width: row.get::<_, Option<i64>>(19)?.map(|v| v.max(0) as u32),
            height: row.get::<_, Option<i64>>(20)?.map(|v| v.max(0) as u32),
            chunk_size: row.get::<_, i64>(21)?.max(0) as u32,
            total_chunks: row.get::<_, i64>(22)?.max(0) as u32,
            received_chunks: row.get::<_, i64>(23)?.max(0) as u32,
            complete: row.get::<_, i32>(24)? != 0,
            sha256_hex: row.get(25)?,
        }),
        None => None,
    };
    Ok(Message {
        id: row.get(0)?,
        chat_id: row.get(1)?,
        sender_id: row.get(2)?,
        sender_name: row.get(3)?,
        kind: parse_message_kind(&kind),
        text: row.get(5)?,
        reply_to_id: row.get(6)?,
        status: parse_message_status(&status),
        is_outgoing: row.get::<_, i32>(8)? != 0,
        timestamp_ms: row.get(9)?,
        delivered_at_ms: row.get(10)?,
        packet_id: row.get(11)?,
        media,
        ttl_after_read_sec: row.get::<_, Option<i64>>(26)?.and_then(|v| {
            if v > 0 {
                Some(v.min(u32::MAX as i64) as u32)
            } else {
                None
            }
        }),
        delete_at_ms: row.get(27)?,
    })
}

pub(super) fn media_from_row(row: &Row<'_>) -> rusqlite::Result<MediaInfo> {
    Ok(MediaInfo {
        id: row.get(0)?,
        media_type: parse_media_type(&row.get::<_, String>(1)?),
        mime_type: row.get(2)?,
        file_name: row.get(3)?,
        file_path: row.get(4)?,
        size_bytes: row.get::<_, i64>(5)?.max(0) as u64,
        duration_ms: row.get::<_, Option<i64>>(6)?.map(|v| v.max(0) as u32),
        width: row.get::<_, Option<i64>>(7)?.map(|v| v.max(0) as u32),
        height: row.get::<_, Option<i64>>(8)?.map(|v| v.max(0) as u32),
        chunk_size: row.get::<_, i64>(9)?.max(0) as u32,
        total_chunks: row.get::<_, i64>(10)?.max(0) as u32,
        received_chunks: row.get::<_, i64>(11)?.max(0) as u32,
        complete: row.get::<_, i32>(12)? != 0,
        sha256_hex: row.get(13)?,
    })
}
