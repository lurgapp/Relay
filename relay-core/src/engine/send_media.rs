use std::path::PathBuf;

use crate::crypto;
use crate::error::{RelayError, Result};
use crate::group::decode_group_id_hex;
use crate::models::{
    new_message_id, now_ms, ChatKind, Contact, EnvelopeBody, GroupMessageContent, MediaInfo,
    MediaManifest, MediaType, Message, MessageKind, MessageStatus, WireKind, OUTBOX_PRIORITY_CHUNK,
    OUTBOX_PRIORITY_MANIFEST,
};

use super::send::{mime_for, safe_file_name};
use super::{RelayEngine, MAX_CHUNK_COUNT, MAX_MEDIA_BYTES};

#[uniffi::export]
impl RelayEngine {
    /// Default media chunk size is BLE-friendly (4 KiB). The Wi-Fi Direct path
    /// calls `send_media_message_chunked` with 32 KiB to reduce overhead.
    pub fn send_media_message(
        &self,
        chat_id: String,
        file_path: String,
        media_type: MediaType,
    ) -> Result<Message> {
        self.send_media_message_chunked(chat_id, file_path, media_type, 4096)
    }

    pub fn send_media_message_chunked(
        &self,
        chat_id: String,
        file_path: String,
        media_type: MediaType,
        chunk_size: u32,
    ) -> Result<Message> {
        let me = self.require_identity()?;
        if !(1024..=65_536).contains(&chunk_size) {
            return Err(RelayError::invalid("chunk size must be 1 KiB..64 KiB"));
        }
        let kind = self.db.chat_kind(&chat_id)?;
        if kind == ChatKind::Broadcast {
            return Err(RelayError::invalid(
                "media cannot be broadcast to the nearby room; use a direct chat",
            ));
        }
        if kind == ChatKind::Direct {
            let contact =
                self.db
                    .contact_for_chat(&chat_id)?
                    .ok_or_else(|| RelayError::UnknownPeer {
                        peer_id: chat_id.clone(),
                    })?;
            if !self.has_noise_transport(&contact.user_id) {
                let _ = self.start_noise_session(&contact);
                return Err(RelayError::SessionMissing {
                    peer_id: contact.user_id,
                });
            }
        }
        let path = PathBuf::from(&file_path);
        let metadata = std::fs::metadata(&path)?;
        if !metadata.is_file() {
            return Err(RelayError::invalid("media path is not a file"));
        }
        if metadata.len() == 0 {
            return Err(RelayError::invalid("media file is empty"));
        }
        if metadata.len() > MAX_MEDIA_BYTES {
            return Err(RelayError::invalid("media file exceeds 64 MiB"));
        }
        let (sha, size) = crypto::hash_file(&path)?;
        if size != metadata.len() {
            return Err(RelayError::storage("media file changed while being hashed"));
        }
        let total_chunks = size.div_ceil(chunk_size as u64) as u32;
        if total_chunks == 0 || total_chunks > MAX_CHUNK_COUNT {
            return Err(RelayError::invalid(
                "media file has an unsupported chunk count",
            ));
        }
        let media_id = uuid::Uuid::new_v4().to_string();
        let file_name = path
            .file_name()
            .and_then(|s| s.to_str())
            .map(safe_file_name)
            .unwrap_or_else(|| "media.bin".to_string());
        let mime = mime_for(media_type, &file_name);
        let manifest = MediaManifest {
            media_id: media_id.clone(),
            media_type,
            mime_type: mime.to_string(),
            file_name,
            size_bytes: size,
            chunk_size,
            total_chunks,
            sha256_hex: hex::encode(sha),
            duration_ms: None,
            width: None,
            height: None,
        };
        let message_id = new_message_id();
        let timestamp = now_ms();
        let ttl_sec = self.db.chat_auto_delete(&chat_id)?;
        let outgoing = Message {
            id: message_id.clone(),
            chat_id: chat_id.clone(),
            sender_id: me.user_id(),
            sender_name: me.nickname.clone(),
            kind: MessageKind::from_media(media_type),
            text: String::new(),
            media: Some(MediaInfo {
                id: media_id.clone(),
                media_type,
                mime_type: mime.to_string(),
                file_name: manifest.file_name.clone(),
                file_path: Some(file_path.clone()),
                size_bytes: size,
                duration_ms: None,
                width: None,
                height: None,
                chunk_size,
                total_chunks,
                received_chunks: total_chunks,
                complete: true,
                sha256_hex: manifest.sha256_hex.clone(),
            }),
            reply_to_id: None,
            status: MessageStatus::Queued,
            is_outgoing: true,
            timestamp_ms: timestamp,
            delivered_at_ms: None,
            packet_id: None,
            ttl_after_read_sec: ttl_sec,
            delete_at_ms: None,
        };
        self.db.insert_message(&outgoing, Some(&media_id))?;
        self.db
            .insert_media(&manifest, &message_id, &chat_id, Some(&file_path), true)?;
        self.dispatch_outgoing_media(
            kind,
            &chat_id,
            &message_id,
            &media_id,
            &path,
            &sha,
            size,
            chunk_size,
            total_chunks,
            timestamp,
            ttl_sec,
            &manifest,
        )
    }
}

impl RelayEngine {
    #[allow(clippy::too_many_arguments)]
    fn dispatch_outgoing_media(
        &self,
        kind: ChatKind,
        chat_id: &str,
        message_id: &str,
        media_id: &str,
        path: &PathBuf,
        sha: &[u8; 32],
        size: u64,
        chunk_size: u32,
        total_chunks: u32,
        timestamp: i64,
        ttl_after_read_sec: Option<u32>,
        manifest: &MediaManifest,
    ) -> Result<Message> {
        let qr_group_info = if kind == ChatKind::Group {
            if let Ok(group_id_bytes) = decode_group_id_hex(chat_id) {
                let (key, _) = self
                    .db
                    .group_key(chat_id)?
                    .ok_or_else(|| RelayError::protocol("group key is unavailable"))?;
                Some((group_id_bytes, key))
            } else {
                None
            }
        } else {
            None
        };

        let mut first_packet = None;
        let recipients = if qr_group_info.is_some() {
            Vec::new()
        } else {
            let list = match kind {
                ChatKind::Direct => vec![self.db.contact_for_chat(chat_id)?.ok_or_else(|| {
                    RelayError::UnknownPeer {
                        peer_id: chat_id.to_string(),
                    }
                })?],
                ChatKind::Group => self.group_recipients(chat_id)?,
                ChatKind::Broadcast => unreachable!(),
            };
            if list.is_empty() {
                self.db
                    .update_message_status(message_id, MessageStatus::Failed, None)?;
                return Err(RelayError::invalid("no recipients are available"));
            }
            list
        };

        if let Some((group_id_bytes, ref key)) = qr_group_info {
            let id = self.queue_group_message_content(
                chat_id,
                group_id_bytes,
                key,
                message_id,
                timestamp,
                None,
                ttl_after_read_sec,
                GroupMessageContent::MediaManifest {
                    manifest: manifest.clone(),
                    caption: String::new(),
                },
                OUTBOX_PRIORITY_MANIFEST,
                Some(message_id),
            )?;
            first_packet = Some(id);
        } else {
            for recipient in &recipients {
                let manifest_body = EnvelopeBody::MediaManifest {
                    manifest: manifest.clone(),
                    caption: String::new(),
                    reply_to: None,
                    ttl_after_read_sec,
                };
                let id = self.queue_direct_envelope(
                    recipient,
                    chat_id,
                    message_id,
                    timestamp,
                    WireKind::MediaManifest,
                    manifest_body,
                    7,
                    false,
                )?;
                if first_packet.is_none() {
                    first_packet = Some(id);
                }
            }
        }

        self.enqueue_media_chunks(
            chat_id,
            message_id,
            media_id,
            path,
            sha,
            size,
            chunk_size,
            total_chunks,
            timestamp,
            manifest,
            &qr_group_info,
            &recipients,
        )?;
        self.db.set_message_packet_id(
            message_id,
            &hex::encode(first_packet.expect("packet queued")),
        )?;
        self.db
            .get_message(message_id)?
            .ok_or_else(|| RelayError::storage("outgoing media message disappeared"))
    }

    #[allow(clippy::too_many_arguments)]
    fn enqueue_media_chunks(
        &self,
        chat_id: &str,
        message_id: &str,
        media_id: &str,
        path: &PathBuf,
        sha: &[u8; 32],
        size: u64,
        chunk_size: u32,
        total_chunks: u32,
        timestamp: i64,
        manifest: &MediaManifest,
        qr_group_info: &Option<([u8; 16], zeroize::Zeroizing<[u8; 32]>)>,
        recipients: &[Contact],
    ) -> Result<()> {
        let durable = self.media_dir.join(format!(
            "out_{}_{}",
            media_id,
            safe_file_name(&manifest.file_name)
        ));
        if durable != *path {
            std::fs::copy(path, &durable)?;
            if crypto::hash_file(&durable)?.0 != *sha {
                let _ = std::fs::remove_file(&durable);
                return Err(RelayError::storage("copied media failed integrity check"));
            }
        }
        self.db
            .set_media_path(media_id, &durable.to_string_lossy())?;
        let mut file = std::fs::File::open(&durable)?;
        let mut buffer = vec![0u8; chunk_size as usize];
        let mut direct_batch: Vec<([u8; 16], String, Vec<u8>, &'static str, u8, String)> =
            Vec::with_capacity(64);
        for index in 0..total_chunks {
            use std::io::Read;
            let mut filled = 0usize;
            while filled < buffer.len() {
                let read = file.read(&mut buffer[filled..])?;
                if read == 0 {
                    break;
                }
                filled += read;
            }
            if filled == 0 && size > 0 {
                return Err(RelayError::storage("media file ended unexpectedly"));
            }
            if let Some((group_id_bytes, ref key)) = qr_group_info {
                self.queue_group_message_content(
                    chat_id,
                    *group_id_bytes,
                    key,
                    &format!("chunk:{media_id}:{index}"),
                    timestamp,
                    None,
                    None,
                    GroupMessageContent::MediaChunk {
                        media_id: media_id.to_string(),
                        index,
                        total: total_chunks,
                        data: buffer[..filled].to_vec(),
                    },
                    OUTBOX_PRIORITY_CHUNK,
                    Some(message_id),
                )?;
            } else {
                let body = EnvelopeBody::MediaChunk {
                    media_id: media_id.to_string(),
                    index,
                    total: total_chunks,
                    data: buffer[..filled].to_vec(),
                };
                for recipient in recipients {
                    let (packet_id, bytes) = self.build_direct_envelope_bytes(
                        recipient,
                        chat_id,
                        message_id,
                        timestamp,
                        WireKind::MediaChunk,
                        body.clone(),
                        7,
                        false,
                    )?;
                    direct_batch.push((
                        packet_id,
                        recipient.user_id.clone(),
                        bytes,
                        WireKind::MediaChunk.as_str(),
                        WireKind::MediaChunk.priority(),
                        message_id.to_string(),
                    ));
                    if direct_batch.len() >= 64 {
                        self.db.enqueue_packets_batch(&direct_batch)?;
                        direct_batch.clear();
                    }
                }
            }
        }
        if !direct_batch.is_empty() {
            self.db.enqueue_packets_batch(&direct_batch)?;
        }
        Ok(())
    }
}
