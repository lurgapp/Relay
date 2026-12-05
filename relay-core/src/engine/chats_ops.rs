use crate::crypto;
use crate::error::{RelayError, Result};
use crate::group::{
    build_group_qr_with_creator, decode_group_id_hex, normalize_group_name, parse_group_qr,
};
use crate::models::{
    new_message_id, now_ms, ChatKind, ChatSummary, EnvelopeBody, GroupInfo, GroupMessageContent,
    Message, MessageKind, MessageStatus, WireKind, OUTBOX_PRIORITY_ACK,
};

use super::RelayEngine;

#[uniffi::export]
impl RelayEngine {
    pub fn list_chats(&self) -> Result<Vec<ChatSummary>> {
        // Listing rooms does not require a local identity: onboarding still
        // renders the nearby room before the user creates keys.
        let me = self
            .identity
            .read()
            .as_ref()
            .map(|i| i.user_id())
            .unwrap_or_default();
        self.db.list_chats(&me)
    }

    pub fn get_messages(
        &self,
        chat_id: String,
        limit: u32,
        before_ms: Option<i64>,
    ) -> Result<Vec<Message>> {
        self.db.list_messages(&chat_id, limit, before_ms)
    }

    pub fn mark_chat_read(&self, chat_id: String) -> Result<()> {
        self.db.mark_chat_read(&chat_id)
    }

    pub fn create_group(&self, name: String) -> Result<GroupInfo> {
        let me = self.require_identity()?;
        let name = normalize_group_name(&name)?;
        let group_id_bytes = crypto::secure_random::<16>();
        let group_id = hex::encode(group_id_bytes);
        let group_key = crypto::secure_random::<32>();
        let created_at = now_ms();
        let creator_id = me.user_id();
        let capabilities = self.local_capabilities();
        self.db.ensure_qr_group_chat(
            &group_id,
            &name,
            &group_key,
            Some(&creator_id),
            created_at,
            capabilities,
        )?;
        self.db.upsert_group_member_seen(
            &group_id,
            &me.user_id(),
            &me.nickname,
            &me.ed25519_public(),
            &me.x25519_public(),
            created_at,
            capabilities,
        )?;
        let sys = Message {
            id: new_message_id(),
            chat_id: group_id.clone(),
            sender_id: me.user_id(),
            sender_name: me.nickname.clone(),
            kind: MessageKind::System,
            text: format!("Группа «{name}» создана"),
            media: None,
            reply_to_id: None,
            status: MessageStatus::Received,
            is_outgoing: false,
            timestamp_ms: created_at,
            delivered_at_ms: None,
            packet_id: None,
            ttl_after_read_sec: None,
            delete_at_ms: None,
        };
        self.db.insert_message(&sys, None)?;
        Ok(GroupInfo {
            group_id,
            name,
            group_key: group_key.to_vec(),
            created_at,
            capabilities,
        })
    }

    pub fn export_group_qr(&self, group_id: String) -> Result<String> {
        let group = self
            .db
            .get_group(&group_id)?
            .ok_or_else(|| RelayError::UnknownChat {
                chat_id: group_id.clone(),
            })?;
        let creator_id = self.db.group_creator(&group_id)?;
        build_group_qr_with_creator(&group, creator_id.as_deref())
    }

    pub fn join_group_from_qr(&self, qr_payload: String) -> Result<GroupInfo> {
        let me = self.require_identity()?;
        let parsed = parse_group_qr(&qr_payload)?;
        if let Some(existing) = self.db.get_group(&parsed.group_id)? {
            if existing.group_key != parsed.group_key.to_vec() {
                return Err(RelayError::invalid(
                    "group already exists with a different key",
                ));
            }
            self.db.upsert_group_member_seen(
                &parsed.group_id,
                &me.user_id(),
                &me.nickname,
                &me.ed25519_public(),
                &me.x25519_public(),
                now_ms(),
                self.local_capabilities(),
            )?;
            let _ = self.queue_group_presence(&parsed.group_id);
            return Ok(existing);
        }

        let created_at = now_ms();
        let capabilities = self.local_capabilities() & parsed.capabilities;
        self.db.ensure_qr_group_chat(
            &parsed.group_id,
            &parsed.name,
            &parsed.group_key,
            parsed.creator_id.as_deref(),
            created_at,
            capabilities,
        )?;
        self.db.upsert_group_member_seen(
            &parsed.group_id,
            &me.user_id(),
            &me.nickname,
            &me.ed25519_public(),
            &me.x25519_public(),
            created_at,
            self.local_capabilities(),
        )?;
        let sys = Message {
            id: new_message_id(),
            chat_id: parsed.group_id.clone(),
            sender_id: me.user_id(),
            sender_name: me.nickname.clone(),
            kind: MessageKind::System,
            text: format!("Вы присоединились к группе «{}»", parsed.name),
            media: None,
            reply_to_id: None,
            status: MessageStatus::Received,
            is_outgoing: false,
            timestamp_ms: created_at,
            delivered_at_ms: None,
            packet_id: None,
            ttl_after_read_sec: None,
            delete_at_ms: None,
        };
        self.db.insert_message(&sys, None)?;
        let _ = self.queue_group_presence(&parsed.group_id);
        Ok(GroupInfo {
            group_id: parsed.group_id,
            name: parsed.name,
            group_key: parsed.group_key.to_vec(),
            created_at,
            capabilities,
        })
    }

    /// Leave a group as any participant (creator or member). Notifies peers via
    /// an encrypted `MemberLeft` message and deletes the group locally.
    pub fn leave_group(&self, group_id: String) -> Result<()> {
        let me = self.require_identity()?;
        if self.db.chat_kind(&group_id)? != ChatKind::Group {
            return Err(RelayError::invalid("можно выйти только из группового чата"));
        }
        let _ = self.db.remove_group_member(&group_id, &me.user_id())?;
        if let (Ok(group_id_bytes), Some((key, _))) = (
            decode_group_id_hex(&group_id),
            self.db.group_key(&group_id)?,
        ) {
            let leave_id = format!("leavegroup:{}:{}", group_id, uuid::Uuid::new_v4());
            self.queue_group_message_content(
                &group_id,
                group_id_bytes,
                &key,
                &leave_id,
                now_ms(),
                None,
                None,
                GroupMessageContent::MemberLeft,
                OUTBOX_PRIORITY_ACK,
                Some(&leave_id),
            )?;
        }
        self.purge_chat_local(&group_id)?;
        Ok(())
    }

    /// Delete a direct chat (for self only, or for both participants) or a group
    /// (allowed exclusively for the group creator).
    pub fn delete_chat(&self, chat_id: String, for_everyone: bool) -> Result<()> {
        let me = self.require_identity()?;
        let kind = self.db.chat_kind(&chat_id)?;
        match kind {
            ChatKind::Broadcast => {
                return Err(RelayError::invalid("локальный эфир нельзя удалить"));
            }
            ChatKind::Group => {
                let creator_id = self.db.group_creator(&chat_id)?;
                if creator_id.as_deref() != Some(me.user_id().as_str()) {
                    return Err(RelayError::invalid(
                        "удалить группу может только её создатель",
                    ));
                }
                if for_everyone {
                    if let (Ok(group_id_bytes), Some((key, _))) =
                        (decode_group_id_hex(&chat_id), self.db.group_key(&chat_id)?)
                    {
                        let del_id = format!("delgroup:{}:{}", chat_id, uuid::Uuid::new_v4());
                        self.queue_group_message_content(
                            &chat_id,
                            group_id_bytes,
                            &key,
                            &del_id,
                            now_ms(),
                            None,
                            None,
                            GroupMessageContent::GroupDeleted,
                            OUTBOX_PRIORITY_ACK,
                            Some(&del_id),
                        )?;
                    }
                }
            }
            ChatKind::Direct => {
                if for_everyone {
                    if let Some(contact) = self.db.contact_for_chat(&chat_id)? {
                        let del_id = format!("delchat:{}", uuid::Uuid::new_v4());
                        self.queue_direct_envelope(
                            &contact,
                            &chat_id,
                            &del_id,
                            now_ms(),
                            WireKind::DeleteChat,
                            EnvelopeBody::DeleteChat {
                                chat_id: chat_id.clone(),
                            },
                            7,
                            false,
                        )?;
                    }
                }
            }
        }
        self.purge_chat_local(&chat_id)?;
        Ok(())
    }
}
