use std::collections::HashMap;

use relay_core::{ChatKind, ChatSummary, Contact, Message, MessageKind, MessageStatus, RelayStats};

use crate::format::{
    color_index, format_auto_delete_short, format_bytes, format_chat_time, format_clock, initials,
    node_word, participant_label,
};
use crate::transport::ble::BlePeerInfo;
use crate::transport::LanPeer;
use crate::{ChatItem, DiagnosticsData, MessageItem, PeerItem};

pub fn chat_kind_code(kind: ChatKind) -> i32 {
    match kind {
        ChatKind::Direct => 0,
        ChatKind::Group => 1,
        ChatKind::Broadcast => 2,
    }
}

pub fn msg_kind_code(kind: MessageKind) -> i32 {
    match kind {
        MessageKind::Text => 0,
        MessageKind::Image => 1,
        MessageKind::Voice => 2,
        MessageKind::File => 3,
        MessageKind::System => 4,
        MessageKind::Broadcast => 5,
    }
}

pub fn msg_status_code(status: MessageStatus) -> i32 {
    match status {
        MessageStatus::Queued => 0,
        MessageStatus::Sent => 1,
        MessageStatus::Delivered => 2,
        MessageStatus::Failed => 3,
        MessageStatus::Received => 4,
    }
}

pub fn flatten_preview(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn normalize_newlines(s: &str) -> String {
    s.replace("\r\n", "\n").replace('\r', "\n")
}

pub fn map_chat(chat: &ChatSummary, contacts: &HashMap<String, Contact>) -> ChatItem {
    let preview = if chat.last_message_preview.trim().is_empty() {
        match chat.kind {
            ChatKind::Broadcast => "TTL 2 прыжка".to_string(),
            ChatKind::Group => format!("Рядом: {} • Приватная группа", chat.nearby_member_count),
            ChatKind::Direct => "Личный E2EE-чат".to_string(),
        }
    } else {
        flatten_preview(&chat.last_message_preview)
    };

    let contact = contacts.values().find(|c| c.direct_chat_id == chat.id);
    ChatItem {
        id: chat.id.clone().into(),
        title: chat.title.clone().into(),
        initials: initials(&chat.title).into(),
        avatar_idx: color_index(&chat.id),
        kind: chat_kind_code(chat.kind),
        preview: preview.into(),
        time: format_chat_time(chat.last_message_at_ms).into(),
        unread: chat.unread_count as i32,
        member_count: chat.member_count as i32,
        nearby_count: chat.nearby_member_count as i32,
        auto_delete_short: format_auto_delete_short(chat.auto_delete_sec).into(),
        can_delete: chat.can_delete,
        verified: contact.map(|c| c.verified).unwrap_or(false),
        key_warning: contact
            .map(|c| c.key_changed_warning || c.revoked)
            .unwrap_or(false),
    }
}

pub fn map_message(msg: &Message, by_id: &HashMap<String, &Message>) -> MessageItem {
    let reply_msg = msg.reply_to_id.as_deref().and_then(|id| by_id.get(id).copied());
    let (reply_sender, reply_preview) = match reply_msg {
        Some(r) => {
            let preview = if !r.text.trim().is_empty() {
                flatten_preview(&r.text)
            } else {
                match r.kind {
                    MessageKind::Image => "Фотография".to_string(),
                    MessageKind::Voice => "Голосовое сообщение".to_string(),
                    MessageKind::File => "Файл".to_string(),
                    _ => "Сообщение".to_string(),
                }
            };
            (r.sender_name.clone(), preview)
        }
        None if msg.reply_to_id.is_some() => (String::new(), "Ответ на сообщение".to_string()),
        None => (String::new(), String::new()),
    };

    let (media_name, media_size, media_path, media_progress, media_progress_label, media_complete) =
        match &msg.media {
            Some(m) => {
                let total = m.total_chunks.max(1);
                let recv = m.received_chunks.min(total);
                (
                    m.file_name.clone(),
                    format_bytes(m.size_bytes),
                    m.file_path.clone().unwrap_or_default(),
                    recv as f32 / total as f32,
                    format!("{recv}/{total}"),
                    m.complete,
                )
            }
            None => (String::new(), String::new(), String::new(), 1.0, String::new(), true),
        };

    let ttl_label = msg
        .ttl_after_read_sec
        .map(|s| format_auto_delete_short(Some(s)))
        .filter(|s| !s.is_empty())
        .map(|s| format!("⏱ {s}"))
        .unwrap_or_default();

    MessageItem {
        id: msg.id.clone().into(),
        sender_id: msg.sender_id.clone().into(),
        sender_name: msg.sender_name.clone().into(),
        sender_color_idx: color_index(&msg.sender_id),
        kind: msg_kind_code(msg.kind),
        text: normalize_newlines(&msg.text).into(),
        time: format_clock(msg.timestamp_ms).into(),
        status: msg_status_code(msg.status),
        is_outgoing: msg.is_outgoing,
        reply_to_id: msg.reply_to_id.clone().unwrap_or_default().into(),
        reply_sender: reply_sender.into(),
        reply_preview: reply_preview.into(),
        media_name: media_name.into(),
        media_size: media_size.into(),
        media_path: media_path.into(),
        media_progress,
        media_progress_label: media_progress_label.into(),
        media_complete,
        ttl_label: ttl_label.into(),
    }
}

pub fn chat_subtitle(kind: i32, node_count: i32, nearby_members: i32) -> String {
    match kind {
        2 => format!("{node_count} {} • радиус 2 прыжка", node_word(node_count)),
        1 => format!("{} рядом", participant_label(nearby_members)),
        _ => {
            if node_count > 0 {
                format!("личный чат • {node_count} {} рядом", node_word(node_count))
            } else {
                "ожидание узлов рядом".to_string()
            }
        }
    }
}

pub fn map_peers(lan_peers: &[LanPeer], ble_peers: &[BlePeerInfo]) -> Vec<PeerItem> {
    let mut out: Vec<PeerItem> = ble_peers
        .iter()
        .map(|p| PeerItem {
            id: format!("ble:{}", p.route_hex).into(),
            name: format!("BLE {}", &p.route_hex[..p.route_hex.len().min(6)]).into(),
            endpoint: format!("{} dBm", p.rssi).into(),
            transport: "Bluetooth LE".into(),
            active: p.connected,
        })
        .collect();
    out.extend(lan_peers.iter().map(|p| PeerItem {
        id: p.id.clone().into(),
        name: p.name.clone().into(),
        endpoint: p.endpoint.to_string().into(),
        transport: "LAN TCP".into(),
        active: p.active,
    }));
    out
}

pub fn map_diagnostics(
    stats: Option<&RelayStats>,
    ble_active: bool,
    ble_peers: i32,
    lan_peers: i32,
    lan_listening: bool,
    lan_port: u16,
    keyring_backend: &str,
) -> DiagnosticsData {
    let (pool_label, outbox_label, active_sessions, pow_label) = match stats {
        Some(s) => (
            format!(
                "{} из {}",
                format_bytes(s.relay_pool_bytes),
                format_bytes(s.relay_pool_quota_bytes)
            ),
            format!("{} пак. • {} в буфере", s.outbox_packets, s.relay_pool_packets),
            s.active_sessions as i32,
            format!(
                "{} бит • транзит {} бит",
                s.pow_difficulty_bits, s.transit_pow_difficulty_bits
            ),
        ),
        None => (
            "0 Б".to_string(),
            "0 пак.".to_string(),
            0,
            "14 бит".to_string(),
        ),
    };

    DiagnosticsData {
        mesh_active: ble_active || lan_listening || lan_peers > 0 || ble_peers > 0,
        node_count: ble_peers + lan_peers,
        ble_active,
        ble_peers,
        lan_peers,
        lan_listening,
        lan_port: lan_port as i32,
        relay_pool_label: pool_label.into(),
        outbox_label: outbox_label.into(),
        active_sessions,
        pow_label: pow_label.into(),
        keyring_backend: keyring_backend.into(),
    }
}
