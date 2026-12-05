use std::path::Path;

use crate::error::{RelayError, Result};
use crate::group::decode_group_id_hex;
use crate::identity::{direct_chat_id, Identity};
use crate::models::{
    new_message_id, now_ms, ChatKind, DeliveryReceipt, EngineEvents, Envelope, EnvelopeBody,
    GroupMessageContent, MeshPacket, Message, MessageKind, MessageStatus, WireKind,
    CAP_DISAPPEARING, OUTBOX_PRIORITY_ACK,
};

use super::RelayEngine;

pub(super) fn format_auto_delete_duration(seconds: Option<u32>) -> String {
    match seconds {
        None | Some(0) => "Выкл".to_string(),
        Some(60) => "1 минута".to_string(),
        Some(3600) => "1 час".to_string(),
        Some(86400) => "24 часа".to_string(),
        Some(604800) => "7 дней".to_string(),
        Some(s) if s % 86400 == 0 => format!("{} дн.", s / 86400),
        Some(s) if s % 3600 == 0 => format!("{} ч", s / 3600),
        Some(s) if s % 60 == 0 => format!("{} мин", s / 60),
        Some(s) => format!("{s} сек"),
    }
}

pub(super) fn shred_media_files(media_dir: &Path, paths: &[String]) {
    use std::io::{Seek, SeekFrom, Write};
    for raw_path in paths {
        let p = Path::new(raw_path);
        if !p.starts_with(media_dir) {
            continue;
        }
        if let Ok(mut file) = std::fs::OpenOptions::new().write(true).open(p) {
            if let Ok(meta) = file.metadata() {
                let len = meta.len().min(8 * 1024 * 1024) as usize;
                let _ = file.seek(SeekFrom::Start(0));
                let zeros = vec![0u8; len.min(64 * 1024)];
                let mut rem = len;
                while rem > 0 {
                    let n = rem.min(zeros.len());
                    if file.write_all(&zeros[..n]).is_err() {
                        break;
                    }
                    rem -= n;
                }
                let _ = file.sync_all();
            }
        }
        let _ = std::fs::remove_file(p);
    }
}

#[uniffi::export]
impl RelayEngine {
    pub fn set_chat_auto_delete(&self, chat_id: String, seconds: Option<u32>) -> Result<()> {
        let me = self.require_identity()?;
        let kind = self.db.chat_kind(&chat_id)?;
        if kind == ChatKind::Broadcast {
            return Err(RelayError::invalid(
                "автоудаление сообщений недоступно в локальном эфире",
            ));
        }
        let normalized = seconds.filter(|&s| s > 0);
        if normalized.is_some() {
            let caps = self.db.chat_capabilities(&chat_id)?;
            if (caps & CAP_DISAPPEARING) == 0 {
                return Err(RelayError::invalid(
                    "Собеседник использует старую версию Relay",
                ));
            }
        }
        self.db.set_chat_auto_delete(&chat_id, normalized)?;

        let sys_text = match normalized {
            Some(_) => format!(
                "Вы установили таймер автоудаления: {}",
                format_auto_delete_duration(normalized)
            ),
            None => "Вы отключили автоудаление сообщений".to_string(),
        };
        let sys_id = format!("autodel:{}", new_message_id());
        let ts = now_ms();
        let sys = Message {
            id: sys_id.clone(),
            chat_id: chat_id.clone(),
            sender_id: me.user_id(),
            sender_name: me.nickname.clone(),
            kind: MessageKind::System,
            text: sys_text,
            media: None,
            reply_to_id: None,
            status: MessageStatus::Received,
            is_outgoing: false,
            timestamp_ms: ts,
            delivered_at_ms: None,
            packet_id: None,
            ttl_after_read_sec: None,
            delete_at_ms: None,
        };
        if self.db.insert_message(&sys, None)? {
            if let Some(stored) = self.db.get_message(&sys_id)? {
                self.event_queue.lock().messages.push(stored);
            }
        }

        match kind {
            ChatKind::Direct => {
                if let Some(contact) = self.db.contact_for_chat(&chat_id)? {
                    let msg_id = format!("setautodel:{}", uuid::Uuid::new_v4());
                    self.queue_direct_envelope(
                        &contact,
                        &chat_id,
                        &msg_id,
                        ts,
                        WireKind::SetAutoDelete,
                        EnvelopeBody::SetAutoDelete {
                            chat_id: chat_id.clone(),
                            seconds: normalized,
                        },
                        7,
                        false,
                    )?;
                }
            }
            ChatKind::Group => {
                if let (Ok(group_id_bytes), Some((key, _))) =
                    (decode_group_id_hex(&chat_id), self.db.group_key(&chat_id)?)
                {
                    let msg_id = format!("gautodel:{}", uuid::Uuid::new_v4());
                    self.queue_group_message_content(
                        &chat_id,
                        group_id_bytes,
                        &key,
                        &msg_id,
                        ts,
                        None,
                        None,
                        GroupMessageContent::SetAutoDelete {
                            seconds: normalized,
                        },
                        OUTBOX_PRIORITY_ACK,
                        Some(&msg_id),
                    )?;
                }
            }
            ChatKind::Broadcast => {}
        }
        Ok(())
    }

    pub fn mark_messages_read(&self, chat_id: String, message_ids: Vec<String>) -> Result<()> {
        let _ = self.db.mark_chat_read(&chat_id);
        if message_ids.is_empty() {
            return Ok(());
        }
        let now = now_ms();
        let armed = self
            .db
            .arm_messages_self_destruct(&chat_id, &message_ids, now, Some(false))?;
        if armed.is_empty() {
            return Ok(());
        }
        let armed_ids: Vec<String> = armed.iter().map(|m| m.id.clone()).collect();
        self.event_queue.lock().messages.extend(armed);

        let kind = self.db.chat_kind(&chat_id)?;
        match kind {
            ChatKind::Direct => {
                if let Some(contact) = self.db.contact_for_chat(&chat_id)? {
                    let msg_id = format!("read:{}", uuid::Uuid::new_v4());
                    self.queue_direct_envelope(
                        &contact,
                        &chat_id,
                        &msg_id,
                        now,
                        WireKind::ReadReceipt,
                        EnvelopeBody::ReadReceipt {
                            message_ids: armed_ids,
                        },
                        7,
                        false,
                    )?;
                }
            }
            ChatKind::Group => {
                if let (Ok(group_id_bytes), Some((key, _))) =
                    (decode_group_id_hex(&chat_id), self.db.group_key(&chat_id)?)
                {
                    let msg_id = format!("gread:{}", uuid::Uuid::new_v4());
                    self.queue_group_message_content(
                        &chat_id,
                        group_id_bytes,
                        &key,
                        &msg_id,
                        now,
                        None,
                        None,
                        GroupMessageContent::ReadReceipt {
                            message_ids: armed_ids,
                        },
                        OUTBOX_PRIORITY_ACK,
                        Some(&msg_id),
                    )?;
                }
            }
            ChatKind::Broadcast => {}
        }
        Ok(())
    }
}

impl RelayEngine {
    pub(crate) fn purge_expired_messages(&self) -> Result<Vec<String>> {
        let (deleted_ids, media_paths) = self.db.delete_expired_messages(now_ms())?;
        if !media_paths.is_empty() {
            shred_media_files(&self.media_dir, &media_paths);
        }
        if !deleted_ids.is_empty() {
            self.event_queue
                .lock()
                .revoked_message_ids
                .extend(deleted_ids.clone());
        }
        Ok(deleted_ids)
    }

    pub(super) fn handle_read_receipt(
        &self,
        envelope: &Envelope,
        message_ids: &[String],
        me: &Identity,
    ) -> Result<EngineEvents> {
        let expected_chat_id = direct_chat_id(&me.user_id(), &envelope.sender_id);
        let mut events = EngineEvents::default();
        let now = now_ms();
        for msg_id in message_ids {
            if msg_id.len() > 80 {
                continue;
            }
            self.db.acknowledge_message(msg_id, &envelope.sender_id)?;
            if let Some(msg) = self.db.get_message(msg_id)? {
                if msg.chat_id == expected_chat_id && msg.is_outgoing {
                    events.receipts.push(DeliveryReceipt {
                        message_id: msg.id,
                        chat_id: msg.chat_id,
                        status: MessageStatus::Delivered,
                        timestamp_ms: now,
                    });
                }
            }
        }
        let armed =
            self.db
                .arm_messages_self_destruct(&expected_chat_id, message_ids, now, Some(true))?;
        events.messages.extend(armed);
        Ok(events)
    }

    pub(super) fn handle_set_auto_delete(
        &self,
        packet: &MeshPacket,
        envelope: &Envelope,
        chat_id: &str,
        seconds: Option<u32>,
        me: &Identity,
    ) -> Result<EngineEvents> {
        let expected_chat_id = direct_chat_id(&me.user_id(), &envelope.sender_id);
        if chat_id != expected_chat_id {
            return Err(RelayError::protocol(
                "set_auto_delete target does not match sender direct chat",
            ));
        }
        let contact = self.ensure_incoming_contact(packet, &envelope.sender_name)?;
        self.db.ensure_direct_chat(chat_id, &contact.nickname)?;
        let normalized = seconds.filter(|&s| s > 0);
        self.db.set_chat_auto_delete(chat_id, normalized)?;

        let sys_text = match normalized {
            Some(_) => format!(
                "{} установил(а) таймер автоудаления: {}",
                contact.nickname,
                format_auto_delete_duration(normalized)
            ),
            None => format!("{} отключил(а) автоудаление сообщений", contact.nickname),
        };
        let sys = Message {
            id: envelope.message_id.clone(),
            chat_id: chat_id.to_string(),
            sender_id: contact.user_id.clone(),
            sender_name: contact.nickname.clone(),
            kind: MessageKind::System,
            text: sys_text,
            media: None,
            reply_to_id: None,
            status: MessageStatus::Received,
            is_outgoing: false,
            timestamp_ms: envelope.timestamp_ms,
            delivered_at_ms: None,
            packet_id: Some(packet.packet_id_hex()),
            ttl_after_read_sec: None,
            delete_at_ms: None,
        };
        let mut events = self.publish_incoming(&sys)?;
        let _ = self.send_ack(&contact, chat_id, &envelope.message_id);
        Ok(std::mem::take(&mut events))
    }

    pub(super) fn handle_group_read_receipt(
        &self,
        group_id: &str,
        sender_id: &str,
        message_ids: &[String],
        events: &mut EngineEvents,
    ) -> Result<()> {
        let now = now_ms();
        for msg_id in message_ids {
            if msg_id.len() > 80 {
                continue;
            }
            if let Some(msg) = self.db.get_message(msg_id)? {
                if msg.chat_id == group_id && msg.is_outgoing {
                    self.db.acknowledge_message(msg_id, sender_id)?;
                    events.receipts.push(DeliveryReceipt {
                        message_id: msg.id,
                        chat_id: msg.chat_id,
                        status: MessageStatus::Delivered,
                        timestamp_ms: now,
                    });
                }
            }
        }
        let armed = self
            .db
            .arm_messages_self_destruct(group_id, message_ids, now, Some(true))?;
        events.messages.extend(armed);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn handle_group_set_auto_delete(
        &self,
        packet: &MeshPacket,
        message_id: String,
        timestamp_ms: i64,
        group_id: &str,
        sender_id: String,
        sender_nick: String,
        seconds: Option<u32>,
        events: &mut EngineEvents,
    ) -> Result<()> {
        let normalized = seconds.filter(|&s| s > 0);
        self.db.set_chat_auto_delete(group_id, normalized)?;
        let sys_text = match normalized {
            Some(_) => format!(
                "{sender_nick} установил(а) таймер автоудаления: {}",
                format_auto_delete_duration(normalized)
            ),
            None => format!("{sender_nick} отключил(а) автоудаление сообщений"),
        };
        let sys = Message {
            id: message_id,
            chat_id: group_id.to_string(),
            sender_id,
            sender_name: sender_nick,
            kind: MessageKind::System,
            text: sys_text,
            media: None,
            reply_to_id: None,
            status: MessageStatus::Received,
            is_outgoing: false,
            timestamp_ms,
            delivered_at_ms: None,
            packet_id: Some(packet.packet_id_hex()),
            ttl_after_read_sec: None,
            delete_at_ms: None,
        };
        events.merge(self.publish_incoming(&sys)?);
        Ok(())
    }
}
