use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;

use ed25519_dalek::{Signature, VerifyingKey};
use parking_lot::{Mutex, RwLock};
use probabilistic_collections::bloom::BloomFilter;
use snow::{HandshakeState, StatelessTransportState};
use x25519_dalek::{PublicKey, StaticSecret};
use zeroize::Zeroizing;

use crate::crypto::{
    self, blake3_kdf, derive_bootstrap_key, derive_ecdh_wrap_key, routing_tag,
    verify_packet_signature, verify_pow, JITTER_MAX_MS, JITTER_MIN_MS, POW_BASE_DIFFICULTY_BITS,
    POW_DIFFICULTY_BITS, POW_ELEVATED_DIFFICULTY_BITS, POW_FLOOD_DIFFICULTY_BITS,
};
use crate::db::{Database, StoredPacket};
use crate::error::{RelayError, Result};
use crate::group::{
    build_group_qr_with_creator, decode_group_id_hex, normalize_group_name, parse_group_qr,
};
use crate::identity::{
    direct_chat_id, normalize_nickname, parse_qr_payload, parse_revocation_bundle,
    sign_revocation_cert, verify_revocation_cert, verify_rotation_cert, Identity,
};
use crate::models::*;

const MAX_TEXT_BYTES: usize = 16 * 1024;
const MAX_MEDIA_BYTES: u64 = 64 * 1024 * 1024;
const MAX_CHUNK_COUNT: u32 = 65_536;
const MAX_RELAY_TTL: u8 = 16;
const MAX_FRAGMENT_ASSEMBLIES: usize = 64;
const FRAGMENT_TTL_SECS: u64 = 120;
const OUTBOX_RETRY_MS: i64 = 4_000;
const SEEN_RETENTION_MS: i64 = 7 * 24 * 60 * 60 * 1000;
const RELAY_RETENTION_MS: i64 = 48 * 60 * 60 * 1000;
const MAX_CLOCK_SKEW_MS: i64 = 24 * 60 * 60 * 1000;
const NOISE_RECOVERY_COOLDOWN_SECS: u64 = 10;
const RATE_CAPACITY: f64 = 512.0;
const RATE_PER_SECOND: f64 = 120.0;
const LINK_RATE_CAPACITY: f64 = 256.0;
const LINK_RATE_PER_SECOND: f64 = 80.0;
const POW_WINDOW_SECS: u64 = 10;
const POW_ELEVATED_THRESHOLD: usize = 40;
const POW_FLOOD_THRESHOLD: usize = 120;
const SPRAY_K: usize = 3;
const MAX_RATCHET_SKIP: u32 = 512;

type SnowTransport = StatelessTransportState;

struct NoiseSession {
    transport: Option<SnowTransport>,
}

struct FragmentAssembly {
    total_len: u32,
    data: Vec<u8>,
    ranges: Vec<(u32, u32)>,
    updated: std::time::Instant,
}

impl FragmentAssembly {
    fn insert(&mut self, offset: u32, part: &[u8]) {
        let end = offset + part.len() as u32;
        self.data[offset as usize..end as usize].copy_from_slice(part);
        self.ranges.push((offset, end));
        self.ranges.sort_unstable();
        let mut merged: Vec<(u32, u32)> = Vec::with_capacity(self.ranges.len());
        for (start, end) in self.ranges.drain(..) {
            if let Some(last) = merged.last_mut() {
                if start <= last.1 {
                    last.1 = last.1.max(end);
                    continue;
                }
            }
            merged.push((start, end));
        }
        self.ranges = merged;
    }

    fn complete(&self) -> bool {
        self.ranges.len() == 1 && self.ranges[0] == (0, self.total_len)
    }
}

struct PendingWirePacket {
    stored: StoredPacket,
    sent_bytes: usize,
    mtu: u32,
    target_peers: Vec<String>,
    jitter_delay_ms: u32,
}

struct RateWindow {
    tokens: f64,
    last: std::time::Instant,
}

#[derive(uniffi::Object)]
pub struct RelayEngine {
    db: Database,
    media_dir: PathBuf,
    identity: RwLock<Option<Arc<Identity>>>,
    sessions: Mutex<HashMap<String, NoiseSession>>,
    pending_handshakes: Mutex<HashMap<String, PendingHandshake>>,
    noise_recovery_at: Mutex<HashMap<String, std::time::Instant>>,
    bloom: Mutex<BloomFilter<[u8; 16]>>,
    fragments: Mutex<HashMap<[u8; 16], FragmentAssembly>>,
    pending_frames: Mutex<VecDeque<PendingWirePacket>>,
    rate: Mutex<HashMap<String, RateWindow>>,
    link_rate: Mutex<HashMap<String, RateWindow>>,
    inbound_timestamps: Mutex<VecDeque<std::time::Instant>>,
    spray_history: Mutex<HashMap<[u8; 16], HashSet<String>>>,
    last_group_presence_at: Mutex<HashMap<String, std::time::Instant>>,
    event_queue: Mutex<EngineEvents>,
    pow_difficulty: AtomicU32,
    transit_pow_difficulty: AtomicU32,
    relay_enabled: AtomicBool,
    ack_enabled: AtomicBool,
    broadcast_visible: AtomicBool,
}

#[uniffi::export]
impl RelayEngine {
    /// Open or create the encrypted-at-rest SQLite store protected by the
    /// 32-byte hardware-backed KEK from Android Keystore (StrongBox / TEE).
    #[uniffi::constructor]
    pub fn new(db_path: String, media_dir: String, master_key: Vec<u8>) -> Result<Arc<Self>> {
        if db_path.trim().is_empty() {
            return Err(RelayError::invalid("database path is empty"));
        }
        if media_dir.trim().is_empty() {
            return Err(RelayError::invalid("media directory is empty"));
        }
        if master_key.len() != 32 {
            return Err(RelayError::crypto("hardware master key must be 32 bytes"));
        }
        let mut kek = Zeroizing::new([0u8; 32]);
        kek.copy_from_slice(&master_key);
        let media_dir = PathBuf::from(media_dir);
        std::fs::create_dir_all(&media_dir)?;
        let db = Database::open_with_kek(Path::new(&db_path), *kek)?;
        let identity = db.load_identity()?.map(Arc::new);
        let engine = Arc::new(Self {
            db,
            media_dir,
            identity: RwLock::new(identity),
            sessions: Mutex::new(HashMap::new()),
            pending_handshakes: Mutex::new(HashMap::new()),
            noise_recovery_at: Mutex::new(HashMap::new()),
            bloom: Mutex::new(BloomFilter::new(131_072, 0.001)),
            fragments: Mutex::new(HashMap::new()),
            pending_frames: Mutex::new(VecDeque::new()),
            rate: Mutex::new(HashMap::new()),
            link_rate: Mutex::new(HashMap::new()),
            inbound_timestamps: Mutex::new(VecDeque::new()),
            spray_history: Mutex::new(HashMap::new()),
            last_group_presence_at: Mutex::new(HashMap::new()),
            event_queue: Mutex::new(EngineEvents::default()),
            pow_difficulty: AtomicU32::new(POW_DIFFICULTY_BITS),
            transit_pow_difficulty: AtomicU32::new(POW_BASE_DIFFICULTY_BITS),
            relay_enabled: AtomicBool::new(true),
            ack_enabled: AtomicBool::new(true),
            broadcast_visible: AtomicBool::new(true),
        });
        engine.db.cleanup(now_ms(), SEEN_RETENTION_MS)?;
        Ok(engine)
    }

    /// Lock the active session, wiping decrypted keys and KEK from RAM.
    pub fn seal_session(&self) {
        *self.identity.write() = None;
        self.db.lock_kek();
        self.sessions.lock().clear();
        self.pending_handshakes.lock().clear();
    }

    /// Unlock the session with the hardware-backed 32-byte KEK.
    pub fn unlock_session(&self, master_key: Vec<u8>) -> Result<()> {
        if master_key.len() != 32 {
            return Err(RelayError::crypto("hardware master key must be 32 bytes"));
        }
        let mut kek = Zeroizing::new([0u8; 32]);
        kek.copy_from_slice(&master_key);
        self.db.unlock_kek(*kek);
        let identity = self.db.load_identity()?.map(Arc::new);
        *self.identity.write() = identity;
        Ok(())
    }

    // ------------------------------------------------------------------
    // Identity / contacts
    // ------------------------------------------------------------------

    /// Idempotent bootstrap. Existing identities are never silently replaced:
    /// deleting an identity would break every existing conversation.
    pub fn init_identity(&self, nickname: String) -> Result<IdentityInfo> {
        if let Some(identity) = self.identity.read().as_ref() {
            return Ok(identity.info());
        }
        let nickname = normalize_nickname(&nickname)?;
        let mut guard = self.identity.write();
        if let Some(identity) = guard.as_ref() {
            return Ok(identity.info());
        }
        let identity = Arc::new(Identity::generate(&nickname)?);
        self.db.save_identity(&identity)?;
        *guard = Some(identity.clone());
        Ok(identity.info())
    }

    pub fn update_nickname(&self, nickname: String) -> Result<IdentityInfo> {
        let nickname = normalize_nickname(&nickname)?;
        let current = self.require_identity()?;
        let ed_sec = current.secret_ed25519()?;
        let x_sec = current.secret_x25519()?;
        let rev_sec = current.secret_revocation()?;
        let replacement = Identity::from_all_secret_parts(
            nickname,
            current.created_at_ms,
            current.rotation_seq,
            &ed_sec,
            &x_sec,
            Some(current.revocation_public()),
            rev_sec.as_deref(),
        )?;
        self.db.save_identity(&replacement)?;
        let info = replacement.info();
        *self.identity.write() = Some(Arc::new(replacement));
        Ok(info)
    }

    pub fn get_identity(&self) -> Result<Option<IdentityInfo>> {
        Ok(self.identity.read().as_ref().map(|i| i.info()))
    }

    pub fn qr_payload(&self) -> Result<String> {
        Ok(self.require_identity()?.qr_payload())
    }

    pub fn fingerprint(&self) -> Result<String> {
        Ok(self.require_identity()?.fingerprint())
    }

    pub fn export_revocation_key(&self) -> Result<String> {
        self.require_identity()?.export_revocation_bundle()
    }

    pub fn set_relay_enabled(&self, enabled: bool) {
        self.relay_enabled.store(enabled, Ordering::Relaxed);
    }

    pub fn set_ack_enabled(&self, enabled: bool) {
        self.ack_enabled.store(enabled, Ordering::Relaxed);
    }

    pub fn set_broadcast_visible(&self, visible: bool) {
        self.broadcast_visible.store(visible, Ordering::Relaxed);
    }

    /// Fast one-tap key rotation with Cross-Signing (`KeyRotationCert`).
    /// Preserves all existing contacts, trust (`verified`), direct chats, and groups.
    pub fn rotate_identity(&self, nickname: Option<String>) -> Result<IdentityInfo> {
        let current = self.require_identity()?;
        let old_user_id = current.user_id();
        let (new_identity, cert) = current.rotate(nickname.as_deref())?;
        let new_identity = Arc::new(new_identity);

        self.db.save_rotation_cert(&cert)?;
        self.db.save_identity(&new_identity)?;
        let migrations = self.db.migrate_local_identity_in_chats(
            &old_user_id,
            &new_identity.user_id(),
            &new_identity.nickname,
            &new_identity.ed25519_public(),
            &new_identity.x25519_public(),
        )?;

        let info = new_identity.info();
        *self.identity.write() = Some(new_identity.clone());
        self.sessions.lock().clear();
        self.pending_handshakes.lock().clear();
        self.noise_recovery_at.lock().clear();

        let chain = self.db.list_rotation_certs()?;
        let contacts = self.db.list_contacts()?;
        for contact in &contacts {
            let new_chat_id = direct_chat_id(&new_identity.user_id(), &contact.user_id);
            let msg_id = format!("rot:{}:{}", cert.seq, uuid::Uuid::new_v4());
            let _ = self.queue_direct_envelope(
                contact,
                &new_chat_id,
                &msg_id,
                cert.rotated_at_ms,
                WireKind::KeyRotation,
                EnvelopeBody::KeyRotation {
                    cert: cert.clone(),
                    chain: chain.clone(),
                },
                7,
                true,
            );
            if self.db.chat_kind(&new_chat_id).is_ok() {
                let sys = Message {
                    id: format!("sysrot:{}:{}", cert.seq, contact.user_id),
                    chat_id: new_chat_id,
                    sender_id: new_identity.user_id(),
                    sender_name: new_identity.nickname.clone(),
                    kind: MessageKind::System,
                    text: format!(
                        "Ключи шифрования обновлены (#{}) · сертификат Cross-Signing отправлен",
                        cert.seq
                    ),
                    media: None,
                    reply_to_id: None,
                    status: MessageStatus::Received,
                    is_outgoing: false,
                    timestamp_ms: cert.rotated_at_ms,
                    delivered_at_ms: None,
                    packet_id: None,
                };
                if self.db.insert_message(&sys, None)? {
                    if let Some(stored) = self.db.get_message(&sys.id)? {
                        self.event_queue.lock().messages.push(stored);
                    }
                }
            }
        }

        for group_id in self.db.list_group_ids()? {
            if let Ok(group_id_bytes) = decode_group_id_hex(&group_id) {
                if let Ok(Some((key, _))) = self.db.group_key(&group_id) {
                    let msg_id = format!("grot:{}:{}", cert.seq, uuid::Uuid::new_v4());
                    let _ = self.queue_group_message_content(
                        &group_id,
                        group_id_bytes,
                        &key,
                        &msg_id,
                        cert.rotated_at_ms,
                        None,
                        GroupMessageContent::KeyRotation { cert: cert.clone() },
                        OUTBOX_PRIORITY_ACK,
                        Some(&msg_id),
                    );
                }
                let _ = self.rotate_group_keys_internal(&group_id, "ротация ключей участника");
            }
        }

        if !migrations.is_empty() {
            let mut eq = self.event_queue.lock();
            for (old_chat_id, new_chat_id) in migrations {
                eq.migrated_chats.push(ChatMigration {
                    old_chat_id,
                    new_chat_id,
                });
            }
        }
        Ok(info)
    }

    /// Backwards-compatible entry point used by the quick Settings button:
    /// rotates keys instantaneously with Cross-Signing instead of breaking chats.
    pub fn regenerate_identity(&self, nickname: String) -> Result<IdentityInfo> {
        let nickname = normalize_nickname(&nickname)?;
        if self.identity.read().is_some() {
            return self.rotate_identity(Some(nickname));
        }
        let identity = Arc::new(Identity::generate(&nickname)?);
        self.db.save_identity(&identity)?;
        let info = identity.info();
        *self.identity.write() = Some(identity);
        self.sessions.lock().clear();
        self.pending_handshakes.lock().clear();
        self.noise_recovery_at.lock().clear();
        Ok(info)
    }

    /// Emergency key revocation using an offline Revocation Key bundle.
    /// Generates a brand-new identity (or uses current), broadcasts a signed
    /// `KeyRevocationCert` across the mesh, and marks old keys compromised.
    pub fn revoke_identity_with_key(
        &self,
        revocation_bundle: String,
        reason: String,
    ) -> Result<IdentityInfo> {
        let parsed = parse_revocation_bundle(&revocation_bundle)?;
        let current = self.identity.read().clone();
        let nickname = current
            .as_ref()
            .map(|i| i.nickname.clone())
            .unwrap_or_else(|| "Relay".to_string());

        let new_identity = Arc::new(Identity::generate(&nickname)?);
        let old_user_id = hex::encode(parsed.identity_ed25519);

        let cert = sign_revocation_cert(
            parsed.identity_ed25519,
            &parsed.revocation_secret,
            Some(new_identity.ed25519_public()),
            Some(new_identity.x25519_public()),
            if reason.trim().is_empty() {
                "Экстренный отзыв ключа (компрометация устройства)"
            } else {
                &reason
            },
        )?;

        if let Some(cur) = current {
            if cur.ed25519_public() == parsed.identity_ed25519 {
                let migrations = self.db.migrate_local_identity_in_chats(
                    &old_user_id,
                    &new_identity.user_id(),
                    &new_identity.nickname,
                    &new_identity.ed25519_public(),
                    &new_identity.x25519_public(),
                )?;
                let mut eq = self.event_queue.lock();
                for (old_chat_id, new_chat_id) in migrations {
                    eq.migrated_chats.push(ChatMigration {
                        old_chat_id,
                        new_chat_id,
                    });
                }
            }
        }
        self.db.save_identity(&new_identity)?;
        let info = new_identity.info();
        *self.identity.write() = Some(new_identity.clone());
        self.sessions.lock().clear();
        self.pending_handshakes.lock().clear();
        self.noise_recovery_at.lock().clear();

        // Broadcast signed revocation certificate to mesh + direct contacts.
        let bcast_id = format!("revoke:{}", uuid::Uuid::new_v4());
        let bcast_pkt = self.build_revocation_broadcast(&bcast_id, cert.clone())?;
        let bcast_bytes = bcast_pkt.encode()?;
        self.db.enqueue_packet(
            &bcast_pkt.header.packet_id,
            "*",
            &bcast_bytes,
            WireKind::KeyRevocation.as_str(),
            OUTBOX_PRIORITY_ACK,
            Some(&bcast_id),
        )?;

        for contact in self.db.list_contacts()? {
            let msg_id = format!("revoke:{}:{}", contact.user_id, uuid::Uuid::new_v4());
            let _ = self.queue_direct_envelope(
                &contact,
                &contact.direct_chat_id,
                &msg_id,
                cert.revoked_at_ms,
                WireKind::KeyRevocation,
                EnvelopeBody::KeyRevocation { cert: cert.clone() },
                7,
                true,
            );
        }

        for group_id in self.db.list_group_ids()? {
            if let Ok(group_id_bytes) = decode_group_id_hex(&group_id) {
                if let Ok(Some((key, _))) = self.db.group_key(&group_id) {
                    let msg_id = format!("grevoke:{}", uuid::Uuid::new_v4());
                    let _ = self.queue_group_message_content(
                        &group_id,
                        group_id_bytes,
                        &key,
                        &msg_id,
                        cert.revoked_at_ms,
                        None,
                        GroupMessageContent::KeyRevocation { cert: cert.clone() },
                        OUTBOX_PRIORITY_ACK,
                        Some(&msg_id),
                    );
                }
            }
        }
        Ok(info)
    }

    pub fn rotate_group_keys(&self, group_id: String) -> Result<()> {
        self.rotate_group_keys_internal(&group_id, "ручное обновление ключей группы")
    }

    pub fn inspect_qr_payload(&self, qr_payload: String) -> Result<QrInspection> {
        let me = self.require_identity()?;
        let scanned = parse_qr_payload(&qr_payload)?;
        if scanned.ed25519_public_key == me.ed25519_public() {
            return Err(RelayError::invalid("cannot add your own identity"));
        }
        let new_user_id = hex::encode(scanned.ed25519_public_key);
        let new_fp = crypto::fingerprint(&scanned.ed25519_public_key);

        if let Some(existing) = self.db.get_contact(&new_user_id)? {
            let status = if existing.revoked || existing.key_changed_warning {
                QrContactStatus::KeyRevoked
            } else if existing.verified {
                QrContactStatus::MatchesVerified
            } else {
                QrContactStatus::NeedsVerification
            };
            return Ok(QrInspection {
                status,
                nickname: existing.nickname,
                new_user_id,
                old_user_id: Some(existing.user_id),
                old_fingerprint: Some(new_fp.clone()),
                new_fingerprint: new_fp,
                message: if status == QrContactStatus::MatchesVerified {
                    "Ключ безопасности полностью совпадает".into()
                } else {
                    "Контакт будет отмечен как подтверждённый".into()
                },
            });
        }

        if let Some(rev_pub) = scanned.revocation_public_key {
            if let Some(existing) = self.db.find_contact_by_revocation_key(&rev_pub)? {
                let mut old_ed = [0u8; 32];
                if existing.ed25519_public_key.len() == 32 {
                    old_ed.copy_from_slice(&existing.ed25519_public_key);
                }
                let old_fp = crypto::fingerprint(&old_ed);
                let status = if existing.revoked {
                    QrContactStatus::KeyRevoked
                } else {
                    QrContactStatus::KeyChanged
                };
                return Ok(QrInspection {
                    status,
                    nickname: existing.nickname,
                    new_user_id,
                    old_user_id: Some(existing.user_id),
                    old_fingerprint: Some(old_fp.clone()),
                    new_fingerprint: new_fp.clone(),
                    message: format!(
                        "Ключ собеседника изменился ({old_fp} → {new_fp}). Подтвердите замену, если доверяете этому QR."
                    ),
                });
            }
        }

        Ok(QrInspection {
            status: QrContactStatus::NewContact,
            nickname: scanned.nickname,
            new_user_id,
            old_user_id: None,
            old_fingerprint: None,
            new_fingerprint: new_fp,
            message: "Новый контакт для добавления".into(),
        })
    }

    pub fn verify_contact_qr(
        &self,
        contact_user_id: String,
        qr_payload: String,
        confirm_key_change: bool,
    ) -> Result<Contact> {
        let me = self.require_identity()?;
        let scanned = parse_qr_payload(&qr_payload)?;
        if scanned.ed25519_public_key == me.ed25519_public() {
            return Err(RelayError::invalid("cannot verify your own identity"));
        }
        let existing = self
            .db
            .get_contact(&contact_user_id)?
            .ok_or_else(|| RelayError::UnknownPeer {
                peer_id: contact_user_id.clone(),
            })?;
        let new_user_id = hex::encode(scanned.ed25519_public_key);

        if existing.user_id == new_user_id {
            self.db.set_contact_verified(&existing.user_id, true, true)?;
            let updated = self
                .db
                .get_contact(&existing.user_id)?
                .ok_or(RelayError::UnknownPeer {
                    peer_id: existing.user_id,
                })?;
            let sys = Message {
                id: format!("sysver:{}", uuid::Uuid::new_v4()),
                chat_id: updated.direct_chat_id.clone(),
                sender_id: updated.user_id.clone(),
                sender_name: updated.nickname.clone(),
                kind: MessageKind::System,
                text: "Ключ безопасности подтверждён повторно по QR".into(),
                media: None,
                reply_to_id: None,
                status: MessageStatus::Received,
                is_outgoing: false,
                timestamp_ms: now_ms(),
                delivered_at_ms: None,
                packet_id: None,
            };
            if self.db.insert_message(&sys, None)? {
                if let Some(stored) = self.db.get_message(&sys.id)? {
                    self.event_queue.lock().messages.push(stored);
                }
            }
            return Ok(updated);
        }

        if !confirm_key_change {
            return Err(RelayError::invalid(
                "ключ контакта изменился — требуется явное подтверждение замены",
            ));
        }

        let new_chat_id = direct_chat_id(&me.user_id(), &new_user_id);
        let (old_chat_id, new_chat_id) = self.db.migrate_contact_key(
            &existing.user_id,
            &new_user_id,
            &scanned.nickname,
            &scanned.ed25519_public_key,
            &scanned.x25519_public_key,
            scanned.revocation_public_key.as_ref(),
            &new_chat_id,
            existing.rotation_seq.saturating_add(1),
            true,
            false,
            false,
        )?;
        self.sessions.lock().remove(&existing.user_id);
        self.pending_handshakes.lock().remove(&existing.user_id);
        self.noise_recovery_at.lock().remove(&existing.user_id);

        let updated = self
            .db
            .get_contact(&new_user_id)?
            .ok_or(RelayError::UnknownPeer {
                peer_id: new_user_id.clone(),
            })?;
        self.start_noise_session(&updated)?;

        let sys = Message {
            id: format!("sysqrchg:{}", uuid::Uuid::new_v4()),
            chat_id: new_chat_id.clone(),
            sender_id: new_user_id,
            sender_name: updated.nickname.clone(),
            kind: MessageKind::System,
            text: format!(
                "Ключ собеседника обновлён и подтверждён по QR ({})",
                crypto::fingerprint(&scanned.ed25519_public_key)
            ),
            media: None,
            reply_to_id: None,
            status: MessageStatus::Received,
            is_outgoing: false,
            timestamp_ms: now_ms(),
            delivered_at_ms: None,
            packet_id: None,
        };
        if self.db.insert_message(&sys, None)? {
            if let Some(stored) = self.db.get_message(&sys.id)? {
                self.event_queue.lock().messages.push(stored);
            }
        }
        if old_chat_id != new_chat_id {
            self.event_queue.lock().migrated_chats.push(ChatMigration {
                old_chat_id,
                new_chat_id,
            });
        }
        Ok(updated)
    }

    pub fn clear_relay_pool(&self) -> Result<()> {
        self.db.clear_relay_pool()
    }

    pub fn panic_wipe(&self) -> Result<()> {
        self.db.wipe_all()?;
        self.seal_session();
        self.noise_recovery_at.lock().clear();
        self.fragments.lock().clear();
        self.pending_frames.lock().clear();
        self.spray_history.lock().clear();
        self.inbound_timestamps.lock().clear();
        self.last_group_presence_at.lock().clear();
        self.bloom.lock().clear();
        *self.event_queue.lock() = EngineEvents::default();
        Ok(())
    }

    /// Verify a scanned QR identity (< 4 KiB) and persist it as a trusted
    /// contact. The returned contact already has a durable direct chat.
    pub fn add_contact_from_qr(&self, qr_payload: String) -> Result<Contact> {
        let me = self.require_identity()?;
        let scanned = parse_qr_payload(&qr_payload)?;
        if scanned.ed25519_public_key == me.ed25519_public() {
            return Err(RelayError::invalid("cannot add your own identity"));
        }
        let user_id = hex::encode(scanned.ed25519_public_key);
        if let Some(rev_pub) = scanned.revocation_public_key {
            if let Some(existing) = self.db.find_contact_by_revocation_key(&rev_pub)? {
                if existing.user_id != user_id {
                    return self.verify_contact_qr(existing.user_id, qr_payload, true);
                }
            }
        }
        let direct = direct_chat_id(&me.user_id(), &user_id);
        let contact = Contact {
            id: user_id.clone(),
            nickname: scanned.nickname,
            user_id,
            ed25519_public_key: scanned.ed25519_public_key.to_vec(),
            x25519_public_key: scanned.x25519_public_key.to_vec(),
            revocation_public_key: scanned.revocation_public_key.map(|k| k.to_vec()),
            direct_chat_id: direct,
            verified: true,
            key_changed_warning: false,
            revoked: false,
            rotation_seq: 0,
            added_at_ms: now_ms(),
            last_seen_ms: None,
        };
        self.db.upsert_contact(&contact)?;
        self.start_noise_session(&contact)?;
        Ok(contact)
    }

    pub fn get_peer_reputations(&self) -> Result<Vec<PeerReputationInfo>> {
        self.db.list_peer_reputations()
    }

    pub fn list_contacts(&self) -> Result<Vec<Contact>> {
        self.db.list_contacts()
    }

    // ------------------------------------------------------------------
    // Chats
    // ------------------------------------------------------------------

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
        self.db.ensure_qr_group_chat(
            &group_id,
            &name,
            &group_key,
            Some(&creator_id),
            created_at,
        )?;
        self.db.upsert_group_member_seen(
            &group_id,
            &me.user_id(),
            &me.nickname,
            &me.ed25519_public(),
            &me.x25519_public(),
            created_at,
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
        };
        self.db.insert_message(&sys, None)?;
        Ok(GroupInfo {
            group_id,
            name,
            group_key: group_key.to_vec(),
            created_at,
        })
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
            )?;
            let _ = self.queue_group_presence(&parsed.group_id);
            return Ok(existing);
        }

        let created_at = now_ms();
        self.db.ensure_qr_group_chat(
            &parsed.group_id,
            &parsed.name,
            &parsed.group_key,
            parsed.creator_id.as_deref(),
            created_at,
        )?;
        self.db.upsert_group_member_seen(
            &parsed.group_id,
            &me.user_id(),
            &me.nickname,
            &me.ed25519_public(),
            &me.x25519_public(),
            created_at,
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
        };
        self.db.insert_message(&sys, None)?;
        let _ = self.queue_group_presence(&parsed.group_id);
        Ok(GroupInfo {
            group_id: parsed.group_id,
            name: parsed.name,
            group_key: parsed.group_key.to_vec(),
            created_at,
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

    /// Leave a group as any participant (creator or member). Notifies peers via
    /// an encrypted `MemberLeft` message and deletes the group locally.
    pub fn leave_group(&self, group_id: String) -> Result<()> {
        let me = self.require_identity()?;
        if self.db.chat_kind(&group_id)? != ChatKind::Group {
            return Err(RelayError::invalid("можно выйти только из группового чата"));
        }
        let _ = self.db.remove_group_member(&group_id, &me.user_id())?;
        if let (Ok(group_id_bytes), Some((key, _))) =
            (decode_group_id_hex(&group_id), self.db.group_key(&group_id)?)
        {
            let leave_id = format!("leavegroup:{}:{}", group_id, uuid::Uuid::new_v4());
            self.queue_group_message_content(
                &group_id,
                group_id_bytes,
                &key,
                &leave_id,
                now_ms(),
                None,
                GroupMessageContent::MemberLeft,
                OUTBOX_PRIORITY_ACK,
                Some(&leave_id),
            )?;
        }
        self.purge_chat_local(&group_id)?;
        Ok(())
    }

    // ------------------------------------------------------------------
    // Sending
    // ------------------------------------------------------------------

    pub fn send_text_message(
        &self,
        chat_id: String,
        text: String,
        reply_to_id: Option<String>,
    ) -> Result<Message> {
        let me = self.require_identity()?;
        if text.trim().is_empty() {
            return Err(RelayError::invalid("message text is empty"));
        }
        if text.len() > MAX_TEXT_BYTES {
            return Err(RelayError::invalid("message text exceeds 16 KiB"));
        }
        if let Some(reply) = &reply_to_id {
            if reply.len() > 80 {
                return Err(RelayError::invalid("reply id is malformed"));
            }
        }
        let kind = self.db.chat_kind(&chat_id)?;
        if kind == ChatKind::Broadcast && reply_to_id.is_some() {
            return Err(RelayError::invalid(
                "replies in the nearby broadcast room are not supported",
            ));
        }
        let message_id = new_message_id();
        let timestamp = now_ms();
        let outgoing = Message {
            id: message_id.clone(),
            chat_id: chat_id.clone(),
            sender_id: me.user_id(),
            sender_name: me.nickname.clone(),
            kind: if kind == ChatKind::Broadcast {
                MessageKind::Broadcast
            } else {
                MessageKind::Text
            },
            text: text.clone(),
            media: None,
            reply_to_id: reply_to_id.clone(),
            status: MessageStatus::Queued,
            is_outgoing: true,
            timestamp_ms: timestamp,
            delivered_at_ms: None,
            packet_id: None,
        };
        self.db.insert_message(&outgoing, None)?;

        let first_packet = match kind {
            ChatKind::Broadcast => {
                let body = EnvelopeBody::Broadcast {
                    text: text.clone(),
                    reply_to: None,
                };
                let packet = self.build_broadcast_packet(&chat_id, &message_id, body, 2)?;
                let packet_id = packet.header.packet_id;
                let bytes = packet.encode()?;
                self.db.enqueue_packet(
                    &packet_id,
                    "*",
                    &bytes,
                    WireKind::Broadcast.as_str(),
                    OUTBOX_PRIORITY_TEXT,
                    Some(&message_id),
                )?;
                packet_id
            }
            ChatKind::Direct => {
                let contact =
                    self.db
                        .contact_for_chat(&chat_id)?
                        .ok_or_else(|| RelayError::UnknownPeer {
                            peer_id: chat_id.clone(),
                        })?;
                let body = EnvelopeBody::Text {
                    text: text.clone(),
                    reply_to: reply_to_id.clone(),
                };
                self.queue_direct_envelope(
                    &contact,
                    &chat_id,
                    &message_id,
                    timestamp,
                    WireKind::Text,
                    body,
                    7,
                    false,
                )?
            }
            ChatKind::Group => {
                if let Ok(group_id_bytes) = decode_group_id_hex(&chat_id) {
                    let (key, _) = self
                        .db
                        .group_key(&chat_id)?
                        .ok_or_else(|| RelayError::protocol("group key is unavailable"))?;
                    self.queue_group_message_content(
                        &chat_id,
                        group_id_bytes,
                        &key,
                        &message_id,
                        timestamp,
                        reply_to_id.clone(),
                        GroupMessageContent::Text { text: text.clone() },
                        OUTBOX_PRIORITY_TEXT,
                        Some(&message_id),
                    )?
                } else {
                    let (key, _) = self
                        .db
                        .group_key(&chat_id)?
                        .ok_or_else(|| RelayError::protocol("group sender key is unavailable"))?;
                    let nonce = crypto::random_nonce();
                    let plain = GroupPlaintext {
                        chat_id: chat_id.clone(),
                        sender_id: me.user_id(),
                        sender_name: me.nickname.clone(),
                        message_id: message_id.clone(),
                        text: text.clone(),
                        reply_to: reply_to_id.clone(),
                        timestamp_ms: timestamp,
                    };
                    let plaintext = bincode::serialize(&plain)?;
                    let ciphertext =
                        crypto::aead_encrypt(&key, &nonce, chat_id.as_bytes(), &plaintext)?;
                    let body = EnvelopeBody::GroupText {
                        chat_id: chat_id.clone(),
                        nonce,
                        ciphertext,
                    };
                    let recipients = self.group_recipients(&chat_id)?;
                    if recipients.is_empty() {
                        return Err(RelayError::invalid("group has no reachable members"));
                    }
                    let mut first = None;
                    for recipient in recipients {
                        let id = self.queue_direct_envelope(
                            &recipient,
                            &chat_id,
                            &message_id,
                            timestamp,
                            WireKind::GroupText,
                            body.clone(),
                            7,
                            false,
                        )?;
                        if first.is_none() {
                            first = Some(id);
                        }
                    }
                    first.expect("non-empty recipients")
                }
            }
        };
        self.db
            .set_message_packet_id(&message_id, &hex::encode(first_packet))?;
        self.db
            .get_message(&message_id)?
            .ok_or_else(|| RelayError::storage("outgoing message disappeared"))
    }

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
        };
        self.db.insert_message(&outgoing, Some(&media_id))?;
        self.db
            .insert_media(&manifest, &message_id, &chat_id, Some(&file_path), true)?;

        let qr_group_info = if kind == ChatKind::Group {
            if let Ok(group_id_bytes) = decode_group_id_hex(&chat_id) {
                let (key, _) = self
                    .db
                    .group_key(&chat_id)?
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
                ChatKind::Direct => vec![self.db.contact_for_chat(&chat_id)?.ok_or_else(|| {
                    RelayError::UnknownPeer {
                        peer_id: chat_id.clone(),
                    }
                })?],
                ChatKind::Group => self.group_recipients(&chat_id)?,
                ChatKind::Broadcast => unreachable!(),
            };
            if list.is_empty() {
                self.db
                    .update_message_status(&message_id, MessageStatus::Failed, None)?;
                return Err(RelayError::invalid("no recipients are available"));
            }
            list
        };

        if let Some((group_id_bytes, ref key)) = qr_group_info {
            let id = self.queue_group_message_content(
                &chat_id,
                group_id_bytes,
                key,
                &message_id,
                timestamp,
                None,
                GroupMessageContent::MediaManifest {
                    manifest: manifest.clone(),
                    caption: String::new(),
                },
                OUTBOX_PRIORITY_MANIFEST,
                Some(&message_id),
            )?;
            first_packet = Some(id);
        } else {
            for recipient in &recipients {
                let manifest_body = EnvelopeBody::MediaManifest {
                    manifest: manifest.clone(),
                    caption: String::new(),
                    reply_to: None,
                };
                let id = self.queue_direct_envelope(
                    recipient,
                    &chat_id,
                    &message_id,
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

        let durable = self.media_dir.join(format!(
            "out_{}_{}",
            media_id,
            safe_file_name(&manifest.file_name)
        ));
        if durable != path {
            std::fs::copy(&path, &durable)?;
            if crypto::hash_file(&durable)?.0 != sha {
                let _ = std::fs::remove_file(&durable);
                return Err(RelayError::storage("copied media failed integrity check"));
            }
        }
        self.db
            .set_media_path(&media_id, &durable.to_string_lossy())?;
        let mut file = std::fs::File::open(&durable)?;
        let mut buffer = vec![0u8; chunk_size as usize];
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
                    &chat_id,
                    group_id_bytes,
                    key,
                    &format!("chunk:{media_id}:{index}"),
                    timestamp,
                    None,
                    GroupMessageContent::MediaChunk {
                        media_id: media_id.clone(),
                        index,
                        total: total_chunks,
                        data: buffer[..filled].to_vec(),
                    },
                    OUTBOX_PRIORITY_CHUNK,
                    Some(&message_id),
                )?;
            } else {
                let body = EnvelopeBody::MediaChunk {
                    media_id: media_id.clone(),
                    index,
                    total: total_chunks,
                    data: buffer[..filled].to_vec(),
                };
                for recipient in &recipients {
                    self.queue_direct_envelope(
                        recipient,
                        &chat_id,
                        &message_id,
                        timestamp,
                        WireKind::MediaChunk,
                        body.clone(),
                        7,
                        false,
                    )?;
                }
            }
        }

        self.db.set_message_packet_id(
            &message_id,
            &hex::encode(first_packet.expect("packet queued")),
        )?;
        self.db
            .get_message(&message_id)?
            .ok_or_else(|| RelayError::storage("outgoing media message disappeared"))
    }

    // ------------------------------------------------------------------
    // Radio I/O
    // ------------------------------------------------------------------

    /// Feed unframed or RF-framed bytes from BLE / Wi-Fi Direct. The method is
    /// deliberately synchronous: Android calls it from Dispatchers.IO. Internal
    /// locks are short-lived, and no lock is held across radio callbacks.
    pub fn on_bytes_received(&self, peer_id: String, raw_bytes: Vec<u8>) -> Result<EngineEvents> {
        let mut events = EngineEvents::default();
        if raw_bytes.is_empty() {
            return Ok(events);
        }
        // Per-link Token Bucket Rate Limiter at transport boundary (BLE/Wi-Fi MAC/Peer ID)
        // BEFORE fragment reassembly or cryptographic parsing.
        if !self.allow_link_bytes(&peer_id) {
            events.warn(format!("per-peer rate limit exceeded for link {peer_id}"));
            return Ok(events);
        }
        if raw_bytes.len() > MAX_PACKET_BYTES + 512 {
            events.warn("dropped an oversized transport datagram");
            return Ok(events);
        }
        if raw_bytes.starts_with(FRAME_MAGIC) {
            if let Some((header, data)) = decode_frame(&raw_bytes) {
                if header.total_len as usize > MAX_PACKET_BYTES {
                    events.warn("dropped oversized fragmented packet");
                    return Ok(events);
                }
                {
                    let bloom = self.bloom.lock();
                    if bloom.contains(&header.packet_id) {
                        return Ok(events);
                    }
                }
                let complete = {
                    let mut fragments = self.fragments.lock();
                    fragments.retain(|_, a| a.updated.elapsed().as_secs() < FRAGMENT_TTL_SECS);
                    if fragments.len() >= MAX_FRAGMENT_ASSEMBLIES
                        && !fragments.contains_key(&header.packet_id)
                    {
                        events.warn("fragment reassembly table is full");
                        return Ok(events);
                    }
                    let entry =
                        fragments
                            .entry(header.packet_id)
                            .or_insert_with(|| FragmentAssembly {
                                total_len: header.total_len,
                                data: vec![0u8; header.total_len as usize],
                                ranges: Vec::new(),
                                updated: std::time::Instant::now(),
                            });
                    if entry.total_len != header.total_len {
                        entry.total_len = header.total_len;
                        entry.data = vec![0u8; header.total_len as usize];
                        entry.ranges.clear();
                    }
                    entry.insert(header.offset, data);
                    entry.updated = std::time::Instant::now();
                    if entry.complete() {
                        Some(entry.data.clone())
                    } else {
                        None
                    }
                };
                if let Some(packet_bytes) = complete {
                    self.fragments.lock().remove(&header.packet_id);
                    events.merge(self.handle_wire_packet(&peer_id, &packet_bytes)?);
                }
                return Ok(events);
            }
            events.warn("malformed transport frame");
            return Ok(events);
        }
        if raw_bytes.starts_with(WIRE_MAGIC) {
            events.merge(self.handle_wire_packet(&peer_id, &raw_bytes)?);
        } else {
            events.warn("dropped bytes with an unknown transport framing");
        }
        Ok(events)
    }

    /// Pull a prioritised, MTU-correct frame batch. Ordering is strictly:
    /// ACK/control → text → media manifest → media chunks. Transit traffic is
    /// appended after locally-originated traffic.
    pub fn pop_outbound_packets(&self, max_mtu: u32, limit: u32) -> Result<Vec<OutboundPacket>> {
        self.pop_outbound_for_peers(max_mtu, limit, Vec::new())
    }

    /// Pull outbound packets using K-disjoint Epidemic Spray (K = 3) and
    /// Peer Reputation scoring over `connected_peers`.
    pub fn pop_outbound_for_peers(
        &self,
        max_mtu: u32,
        limit: u32,
        connected_peers: Vec<String>,
    ) -> Result<Vec<OutboundPacket>> {
        let mtu = max_mtu.clamp(64, MAX_FRAME_BYTES);
        let want = limit.clamp(1, 512) as usize;
        let mut pending = self.pending_frames.lock();
        if pending.is_empty() {
            drop(pending);
            self.refill_outbound(mtu, &connected_peers)?;
            pending = self.pending_frames.lock();
        }
        let mut out = Vec::with_capacity(want);
        while out.len() < want {
            let Some(front) = pending.front_mut() else {
                break;
            };
            front.mtu = mtu;
            let data = &front.stored.bytes;
            if front.sent_bytes >= data.len() {
                pending.pop_front();
                continue;
            }
            let chunk = mtu
                .saturating_sub(crate::models::FRAME_OVERHEAD as u32)
                .max(32) as usize;
            let total_len = data.len() as u32;
            let offset = front.sent_bytes as u32;
            let end = (front.sent_bytes + chunk).min(data.len());
            let frame = encode_frame(
                front.stored.packet_id,
                offset,
                total_len,
                &data[front.sent_bytes..end],
            );
            let packet = OutboundPacket {
                packet_id: hex::encode(front.stored.packet_id),
                peer_id: front.stored.peer_id.clone(),
                bytes: frame,
                kind: front.stored.kind.clone(),
                priority: front.stored.priority,
                frame_index: offset,
                frame_total: total_len,
                created_at_ms: front.stored.created_at_ms,
                target_peers: front.target_peers.clone(),
                jitter_delay_ms: if offset == 0 { front.jitter_delay_ms } else { 0 },
            };
            front.sent_bytes = end;
            if front.sent_bytes >= data.len() {
                pending.pop_front();
            }
            out.push(packet);
        }
        Ok(out)
    }

    /// A new radio link has opened. Store-carry-forward traffic is immediately
    /// eligible again for the new neighbour; packet-id dedup keeps this safe.
    pub fn on_link_up(&self, _peer_id: String) -> Result<()> {
        self.db.reset_relay_attempts()?;
        if self.identity.read().is_some() {
            if let Ok(groups) = self.db.list_group_ids() {
                for group_id in groups {
                    if decode_group_id_hex(&group_id).is_ok() {
                        let should_announce = {
                            let mut guard = self.last_group_presence_at.lock();
                            let now = std::time::Instant::now();
                            match guard.get(&group_id) {
                                Some(last) if now.duration_since(*last).as_secs() < 30 => false,
                                _ => {
                                    guard.insert(group_id.clone(), now);
                                    true
                                }
                            }
                        };
                        if should_announce {
                            let _ = self.queue_group_presence(&group_id);
                        }
                    }
                }
            }
        }
        Ok(())
    }

    pub fn drain_events(&self) -> EngineEvents {
        std::mem::take(&mut *self.event_queue.lock())
    }

    pub fn get_stats(&self) -> Result<RelayStats> {
        let (outbox, relay, relay_bytes, contacts, messages) = self.db.stats()?;
        let active_sessions = self
            .sessions
            .lock()
            .values()
            .filter(|s| s.transport.is_some())
            .count() as u32;
        Ok(RelayStats {
            user_id: self.identity.read().as_ref().map(|i| i.user_id()),
            outbox_packets: outbox,
            relay_pool_packets: relay,
            relay_pool_bytes: relay_bytes,
            relay_pool_quota_bytes: crate::db::RELAY_POOL_QUOTA_BYTES,
            contacts,
            messages,
            active_sessions,
            seen_packets: self.db.seen_count()?,
            pow_difficulty_bits: self.pow_difficulty.load(Ordering::Relaxed),
            transit_pow_difficulty_bits: self.transit_pow_difficulty.load(Ordering::Relaxed),
        })
    }
}

// Private implementation details are deliberately kept out of the UniFFI
// export block. UniFFI treats every method in an exported impl as FFI surface.
impl RelayEngine {
    // ------------------------------------------------------------------
    // Internal: identity and packet construction
    // ------------------------------------------------------------------

    fn require_identity(&self) -> Result<Arc<Identity>> {
        self.identity
            .read()
            .clone()
            .ok_or(RelayError::IdentityMissing)
    }

    /// Select up to `SPRAY_K` (3) distinct independent neighbors sorted by
    /// descending Peer Reputation score, avoiding peers that already got this packet.
    fn select_spray_targets(&self, packet_id: &[u8; 16], connected_peers: &[String], is_retransmit: bool) -> Vec<String> {
        if connected_peers.is_empty() {
            return Vec::new();
        }
        let mut history = self.spray_history.lock();
        if history.len() > 4096 {
            history.clear();
        }
        if is_retransmit {
            // Selective retransmit: penalize prior neighbors that failed to return ACK/progress,
            // then allow fresh selection across highest-reputation neighbors.
            if let Some(prev) = history.remove(packet_id) {
                for p in prev {
                    let _ = self.db.record_peer_drop(&p);
                }
            }
        }
        let already = history.entry(*packet_id).or_default();
        if already.len() >= SPRAY_K {
            return Vec::new();
        }
        let mut candidates: Vec<(String, f64)> = connected_peers
            .iter()
            .filter(|p| !p.is_empty() && !already.contains(*p))
            .map(|p| (p.clone(), self.db.peer_score(p).unwrap_or(0.6)))
            .collect();
        candidates.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        let need = SPRAY_K.saturating_sub(already.len());
        let selected: Vec<String> = candidates
            .into_iter()
            .take(need)
            .map(|(p, _)| p)
            .collect();
        for p in &selected {
            already.insert(p.clone());
            let _ = self.db.record_peer_forward(p);
        }
        selected
    }

    fn refill_outbound(&self, mtu: u32, connected_peers: &[String]) -> Result<()> {
        let now = now_ms();
        let stored = self.db.next_outbox(now, 64, OUTBOX_RETRY_MS)?;
        let mut marked_messages = HashSet::new();
        {
            let mut pending = self.pending_frames.lock();
            for packet in stored {
                let delete_after_pop = packet.kind == "ACK"
                    || (packet.kind == "BROADCAST" && packet.attempts >= 1)
                    || (packet.kind == "NOISE" && packet.attempts >= 3)
                    || (packet.kind == "DELETE_CHAT" && packet.attempts >= 5)
                    || (packet.kind == "KEY_ROTATION" && packet.attempts >= 8)
                    || (packet.kind == "KEY_REVOCATION" && packet.attempts >= 8)
                    || (packet.kind == "GROUP_MESSAGE"
                        && (packet
                            .message_id
                            .as_deref()
                            .is_some_and(|id| id.starts_with("presence:"))
                            || packet.attempts >= 2));
                if delete_after_pop {
                    self.db.delete_outbox_packet(&packet.packet_id)?;
                } else {
                    self.db.mark_outbox_attempted(&packet.packet_id)?;
                }
                let is_retransmit = packet.attempts > 0;
                let target_peers = self.select_spray_targets(&packet.packet_id, connected_peers, is_retransmit);
                let jitter_delay_ms = if packet.kind == "ACK" {
                    crypto::random_jitter_ms(JITTER_MIN_MS, 180)
                } else {
                    crypto::random_jitter_ms(JITTER_MIN_MS, JITTER_MAX_MS)
                };
                if let Some(message_id) = &packet.message_id {
                    if marked_messages.insert(message_id.clone()) {
                        if let Some(msg) = self.db.get_message(message_id)? {
                            if msg.is_outgoing && msg.status == MessageStatus::Queued {
                                if let Some(updated) = self.db.update_message_status(
                                    message_id,
                                    MessageStatus::Sent,
                                    None,
                                )? {
                                    self.event_queue.lock().receipts.push(DeliveryReceipt {
                                        message_id: updated.id,
                                        chat_id: updated.chat_id,
                                        status: MessageStatus::Sent,
                                        timestamp_ms: now,
                                    });
                                }
                            }
                        }
                    }
                }
                pending.push_back(PendingWirePacket {
                    stored: StoredPacket {
                        peer_id: if packet.peer_id.is_empty() {
                            "*".to_string()
                        } else {
                            packet.peer_id
                        },
                        ..packet
                    },
                    sent_bytes: 0,
                    mtu,
                    target_peers,
                    jitter_delay_ms,
                });
            }
        }
        let relay = self.db.next_relay_packets(now, 24)?;
        let mut pending = self.pending_frames.lock();
        for packet in relay {
            let wire = match MeshPacket::decode(&packet.bytes) {
                Ok(wire) => wire,
                Err(_) => {
                    self.db.mark_relay_attempted(&packet.packet_id, 0)?;
                    continue;
                }
            };
            if wire.ttl == 0 {
                self.db.mark_relay_attempted(&packet.packet_id, 0)?;
                continue;
            }
            let target_peers = self.select_spray_targets(&packet.packet_id, connected_peers, false);
            if !connected_peers.is_empty() && target_peers.is_empty() {
                // Already sprayed to K = 3 distinct neighbors; skip re-sending to same peers.
                continue;
            }
            let bytes = wire.encode()?;
            self.db.mark_relay_attempted(&packet.packet_id, wire.ttl)?;
            let jitter_delay_ms = crypto::random_jitter_ms(JITTER_MIN_MS, JITTER_MAX_MS);
            pending.push_back(PendingWirePacket {
                stored: StoredPacket {
                    packet_id: packet.packet_id,
                    peer_id: "*".to_string(),
                    bytes,
                    kind: packet.kind,
                    priority: OUTBOX_PRIORITY_CHUNK,
                    message_id: None,
                    attempts: 0,
                    last_sent_at_ms: None,
                    created_at_ms: packet.stored_at_ms,
                },
                sent_bytes: 0,
                mtu,
                target_peers,
                jitter_delay_ms,
            });
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn queue_direct_envelope(
        &self,
        recipient: &Contact,
        chat_id: &str,
        message_id: &str,
        timestamp_ms: i64,
        kind: WireKind,
        body: EnvelopeBody,
        ttl: u8,
        force_bootstrap: bool,
    ) -> Result<[u8; 16]> {
        let me = self.require_identity()?;
        let envelope = Envelope {
            version: PROTOCOL_VERSION,
            sender_id: me.user_id(),
            sender_name: me.nickname.clone(),
            message_id: message_id.to_string(),
            chat_id: chat_id.to_string(),
            timestamp_ms,
            body,
        };
        let packet = self.build_direct_packet(
            &me,
            recipient,
            envelope,
            kind,
            ttl.min(MAX_RELAY_TTL),
            force_bootstrap,
        )?;
        let bytes = packet.encode()?;
        self.db.enqueue_packet(
            &packet.header.packet_id,
            &recipient.user_id,
            &bytes,
            kind.as_str(),
            kind.priority(),
            Some(message_id),
        )?;
        Ok(packet.header.packet_id)
    }

    fn build_direct_packet(
        &self,
        me: &Identity,
        recipient: &Contact,
        envelope: Envelope,
        kind: WireKind,
        ttl: u8,
        force_bootstrap: bool,
    ) -> Result<MeshPacket> {
        if recipient.ed25519_public_key.len() != 32 || recipient.x25519_public_key.len() != 32 {
            return Err(RelayError::invalid("recipient keys are malformed"));
        }
        let recipient_x: [u8; 32] = recipient
            .x25519_public_key
            .as_slice()
            .try_into()
            .map_err(|_| RelayError::invalid("recipient X25519 key is malformed"))?;
        let recipient_public = PublicKey::from(recipient_x);
        let ephemeral_bytes = crypto::secure_random_zeroizing::<32>();
        let ephemeral = StaticSecret::from(*ephemeral_bytes);
        let ephemeral_public = PublicKey::from(&ephemeral);
        let shared = ephemeral.diffie_hellman(&recipient_public);
        let tag = routing_tag(&shared);
        let use_noise = !force_bootstrap && self.has_noise_transport(&recipient.user_id);
        let crypto_mode = if use_noise {
            CryptoMode::Noise
        } else {
            CryptoMode::Bootstrap
        };
        let plaintext = Zeroizing::new(envelope.encode()?);
        let padded = crypto::pad_iso7816_4(&plaintext, 16)?;
        let nonce = crypto::random_nonce();
        // Both ChaCha20-Poly1305 and the Noise transport MAC append exactly 16
        // bytes. The header is authenticated as AEAD associated data, so its
        // payload_len must already hold the final ciphertext length when the
        // header is hashed.
        let expected_ciphertext_len = padded.len() + 16;
        let header = PacketHeader {
            version: PROTOCOL_VERSION,
            kind,
            packet_id: new_packet_id(),
            sender_id: me.user_id(),
            sender_ed25519: me.ed25519_public(),
            sender_x25519: me.x25519_public(),
            ephemeral_x25519: ephemeral_public.to_bytes(),
            recipient_tag: tag,
            created_at_ms: now_ms(),
            expires_at_ms: now_ms() + RELAY_RETENTION_MS,
            crypto: crypto_mode,
            nonce,
            payload_len: expected_ciphertext_len as u32,
        };
        let aad = bincode::serialize(&header)?;
        let ciphertext = if use_noise {
            self.noise_encrypt(&recipient.user_id, &nonce, &padded)?
        } else {
            let key = me.with_x25519_secret(|xs| Ok(derive_bootstrap_key(xs, &recipient_public)))?;
            crypto::aead_encrypt(&key, &nonce, &aad, &padded)?
        };
        if ciphertext.len() != expected_ciphertext_len {
            return Err(RelayError::crypto("unexpected ciphertext length"));
        }
        let mut packet = me.with_signing_key(|sk| crypto::sign_packet(header, ciphertext, sk))?;
        packet.ttl = ttl;
        crypto::mine_pow(&mut packet, self.pow_difficulty.load(Ordering::Relaxed));
        Ok(packet)
    }

    fn build_broadcast_packet(
        &self,
        chat_id: &str,
        message_id: &str,
        body: EnvelopeBody,
        ttl: u8,
    ) -> Result<MeshPacket> {
        let me = self.require_identity()?;
        let sender_name = if self.broadcast_visible.load(Ordering::Relaxed) {
            me.nickname.clone()
        } else {
            "Аноним".to_string()
        };
        let envelope = Envelope {
            version: PROTOCOL_VERSION,
            sender_id: me.user_id(),
            sender_name,
            message_id: message_id.to_string(),
            chat_id: chat_id.to_string(),
            timestamp_ms: now_ms(),
            body,
        };
        let plaintext = envelope.encode()?;
        let padded = crypto::pad_iso7816_4(&plaintext, 0)?;
        let ephemeral = crypto::secure_random::<32>();
        let header = PacketHeader {
            version: PROTOCOL_VERSION,
            kind: WireKind::Broadcast,
            packet_id: new_packet_id(),
            sender_id: me.user_id(),
            sender_ed25519: me.ed25519_public(),
            sender_x25519: me.x25519_public(),
            ephemeral_x25519: ephemeral,
            recipient_tag: BROADCAST_TAG,
            created_at_ms: now_ms(),
            expires_at_ms: now_ms() + 24 * 60 * 60 * 1000,
            crypto: CryptoMode::SignedCleartext,
            nonce: [0u8; 12],
            payload_len: padded.len() as u32,
        };
        let mut packet =
            me.with_signing_key(|sk| crypto::sign_packet(header, padded.to_vec(), sk))?;
        packet.ttl = ttl.min(2);
        crypto::mine_pow(&mut packet, self.pow_difficulty.load(Ordering::Relaxed));
        Ok(packet)
    }

    fn build_revocation_broadcast(
        &self,
        message_id: &str,
        cert: KeyRevocationCert,
    ) -> Result<MeshPacket> {
        let me = self.require_identity()?;
        let envelope = Envelope {
            version: PROTOCOL_VERSION,
            sender_id: me.user_id(),
            sender_name: me.nickname.clone(),
            message_id: message_id.to_string(),
            chat_id: BROADCAST_CHAT_ID.to_string(),
            timestamp_ms: cert.revoked_at_ms,
            body: EnvelopeBody::KeyRevocation { cert },
        };
        let plaintext = envelope.encode()?;
        let padded = crypto::pad_iso7816_4(&plaintext, 0)?;
        let header = PacketHeader {
            version: PROTOCOL_VERSION,
            kind: WireKind::KeyRevocation,
            packet_id: new_packet_id(),
            sender_id: me.user_id(),
            sender_ed25519: me.ed25519_public(),
            sender_x25519: me.x25519_public(),
            ephemeral_x25519: crypto::secure_random::<32>(),
            recipient_tag: BROADCAST_TAG,
            created_at_ms: now_ms(),
            expires_at_ms: now_ms() + RELAY_RETENTION_MS,
            crypto: CryptoMode::SignedCleartext,
            nonce: [0u8; 12],
            payload_len: padded.len() as u32,
        };
        let mut packet =
            me.with_signing_key(|sk| crypto::sign_packet(header, padded.to_vec(), sk))?;
        packet.ttl = 7;
        crypto::mine_pow(&mut packet, self.pow_difficulty.load(Ordering::Relaxed));
        Ok(packet)
    }

    fn queue_sender_key(
        &self,
        member: &MemberDescriptor,
        chat_id: &str,
        title: &str,
        key: &[u8; 32],
        epoch: u64,
        members: &[MemberDescriptor],
    ) -> Result<[u8; 16]> {
        let contact =
            self.db
                .get_contact(&member.user_id)?
                .ok_or_else(|| RelayError::UnknownPeer {
                    peer_id: member.user_id.clone(),
                })?;
        let body = EnvelopeBody::SenderKey {
            chat_id: chat_id.to_string(),
            title: title.to_string(),
            epoch,
            key: *key,
            members: members.to_vec(),
        };
        let message_id = format!("key:{chat_id}:{epoch}");
        self.queue_direct_envelope(
            &contact,
            chat_id,
            &message_id,
            now_ms(),
            WireKind::SenderKey,
            body,
            7,
            false,
        )
    }

    fn group_recipients(&self, chat_id: &str) -> Result<Vec<Contact>> {
        let me = self.require_identity()?;
        let mut out = Vec::new();
        for member in self.db.chat_members(chat_id)? {
            if member.user_id == me.user_id() {
                continue;
            }
            if let Some(contact) = self.db.get_contact(&member.user_id)? {
                out.push(contact);
            }
        }
        Ok(out)
    }

    fn has_noise_transport(&self, peer_id: &str) -> bool {
        self.sessions
            .lock()
            .get(peer_id)
            .is_some_and(|s| s.transport.is_some())
    }

    fn noise_encrypt(&self, peer_id: &str, nonce: &[u8; 12], plaintext: &[u8]) -> Result<Vec<u8>> {
        let sessions = self.sessions.lock();
        let session = sessions
            .get(peer_id)
            .ok_or_else(|| RelayError::SessionMissing {
                peer_id: peer_id.to_string(),
            })?;
        let transport = session
            .transport
            .as_ref()
            .ok_or_else(|| RelayError::SessionMissing {
                peer_id: peer_id.to_string(),
            })?;
        let n = u64::from_le_bytes(nonce[..8].try_into().expect("8-byte nonce prefix"));
        let mut out = vec![0u8; plaintext.len() + 64];
        let len = transport
            .write_message(n, plaintext, &mut out)
            .map_err(|_| RelayError::crypto("Noise transport encryption failed"))?;
        out.truncate(len);
        Ok(out)
    }

    fn noise_decrypt(&self, peer_id: &str, nonce: &[u8; 12], ciphertext: &[u8]) -> Result<Vec<u8>> {
        let sessions = self.sessions.lock();
        let session = sessions
            .get(peer_id)
            .ok_or_else(|| RelayError::SessionMissing {
                peer_id: peer_id.to_string(),
            })?;
        let transport = session
            .transport
            .as_ref()
            .ok_or_else(|| RelayError::SessionMissing {
                peer_id: peer_id.to_string(),
            })?;
        let n = u64::from_le_bytes(nonce[..8].try_into().expect("8-byte nonce prefix"));
        let mut out = vec![0u8; ciphertext.len() + 64];
        let len = transport
            .read_message(n, ciphertext, &mut out)
            .map_err(|_| RelayError::crypto("Noise transport authentication failed"))?;
        out.truncate(len);
        Ok(out)
    }

    // ------------------------------------------------------------------
    // Internal: inbound packet pipeline
    // ------------------------------------------------------------------

    fn handle_wire_packet(&self, link_peer_id: &str, bytes: &[u8]) -> Result<EngineEvents> {
        let mut events = EngineEvents::default();
        self.record_inbound_traffic_and_update_pow();
        let packet = match MeshPacket::decode(bytes) {
            Ok(packet) => packet,
            Err(error) => {
                events.warn(error.to_string());
                return Ok(events);
            }
        };
        let now = now_ms();
        if packet.header.expires_at_ms <= packet.header.created_at_ms {
            events.warn("dropped a packet with an invalid lifetime");
            return Ok(events);
        }
        if packet.header.expires_at_ms.saturating_sub(packet.header.created_at_ms)
            > RELAY_RETENTION_MS + MAX_CLOCK_SKEW_MS
        {
            events.warn("dropped a packet with excessive lifetime");
            return Ok(events);
        }
        // Offline mesh phones frequently run without NTP sync and can easily
        // drift by tens of minutes or hours. Replay protection relies on
        // packet_id dedup + Ed25519 + PoW rather than tight wall-clock bounds.
        if packet.header.expires_at_ms.saturating_add(MAX_CLOCK_SKEW_MS) <= now {
            events.warn("dropped an expired packet");
            return Ok(events);
        }
        if packet.header.created_at_ms > now.saturating_add(MAX_CLOCK_SKEW_MS) {
            events.warn("dropped a packet with a clock from the future");
            return Ok(events);
        }
        if packet.ttl > MAX_RELAY_TTL {
            events.warn("dropped a packet with an impossible TTL");
            return Ok(events);
        }
        if packet.header.crypto != CryptoMode::SignedCleartext && packet.payload.len() < 16 {
            events.warn("dropped a packet with truncated encrypted payload");
            return Ok(events);
        }

        {
            let bloom = self.bloom.lock();
            if bloom.contains(&packet.header.packet_id) {
                return Ok(events);
            }
        }
        if self.db.is_seen(&packet.header.packet_id)? {
            self.bloom.lock().insert(&packet.header.packet_id);
            return Ok(events);
        }

        // Verify signature and structural invariants BEFORE touching relay_pool.
        if let Err(error) = verify_packet_signature(&packet) {
            events.warn(error.to_string());
            return Ok(events);
        }
        if packet.header.sender_id != hex::encode(packet.header.sender_ed25519) {
            events.warn("dropped a packet whose sender id does not match its key");
            return Ok(events);
        }

        let me = match self.require_identity() {
            Ok(me) => me,
            Err(_) => {
                events.warn("packet dropped because no local identity exists");
                return Ok(events);
            }
        };
        if packet.header.sender_id == me.user_id() {
            return Ok(events);
        }

        if !self.allow_packet(&packet.header.sender_id) {
            events.warn("rate limit exceeded; packet dropped");
            return Ok(events);
        }

        let addressed = self.is_addressed_to_me(&packet, &me)?;
        let required_pow = if addressed {
            self.pow_difficulty.load(Ordering::Relaxed)
        } else {
            self.transit_pow_difficulty.load(Ordering::Relaxed)
        };
        if packet.header.kind != WireKind::Ack && !verify_pow(&packet, required_pow) {
            events.warn(format!(
                "dropped a packet with insufficient proof-of-work (required {required_pow} bits)"
            ));
            return Ok(events);
        }
        let revocation_broadcast = packet.header.kind == WireKind::KeyRevocation
            && packet.header.recipient_tag == BROADCAST_TAG;
        let broadcast = (packet.header.kind == WireKind::Broadcast
            && packet.header.recipient_tag == BROADCAST_TAG)
            || revocation_broadcast;

        if !addressed {
            if packet.ttl > 0 {
                if let Err(error) = self.store_relay(&packet, packet.ttl.saturating_sub(1)) {
                    events.warn(format!("relay pool rejected a packet: {error}"));
                }
                self.remember_seen(&packet.header.packet_id);
            }
            return Ok(events);
        }

        self.remember_seen(&packet.header.packet_id);
        let _ = self.db.record_peer_ack_or_progress(link_peer_id);

        if packet.header.kind == WireKind::GroupMessage {
            if packet.header.crypto != CryptoMode::GroupKey {
                events.warn("group message packet did not use GroupKey crypto mode");
                return Ok(events);
            }
            match self.handle_group_message_packet(&packet) {
                Ok(mut delivered) => events.merge(std::mem::take(&mut delivered)),
                Err(error) => events.warn(error.to_string()),
            }
            if packet.ttl > 0 {
                if let Err(error) = self.store_relay(&packet, packet.ttl.saturating_sub(1)) {
                    events.warn(format!("could not relay a group message: {error}"));
                }
            }
            return Ok(events);
        }

        if packet.header.crypto == CryptoMode::GroupKey {
            events.warn("GroupKey crypto mode used for a non-group packet");
            return Ok(events);
        }

        if broadcast
            && ((packet.header.kind != WireKind::Broadcast
                && packet.header.kind != WireKind::KeyRevocation)
                || packet.header.crypto != CryptoMode::SignedCleartext)
        {
            events.warn("broadcast tag was used by a non-broadcast packet");
            return Ok(events);
        }
        if packet.header.crypto == CryptoMode::SignedCleartext && !broadcast {
            events.warn("unsigned broadcast mode used for a unicast packet");
            return Ok(events);
        }

        let envelope = match self.decrypt_envelope(&packet, &me) {
            Ok(envelope) => envelope,
            Err(error) => {
                if packet.header.crypto == CryptoMode::Noise {
                    self.recover_noise_session(&packet);
                }
                events.warn(error.to_string());
                return Ok(events);
            }
        };
        if envelope.sender_id != packet.header.sender_id {
            events.warn("envelope sender does not match signed packet sender");
            return Ok(events);
        }

        let result = self.dispatch_envelope(&packet, &envelope, &me);
        match result {
            Ok(mut delivered) => events.merge(std::mem::take(&mut delivered)),
            Err(error) => events.warn(error.to_string()),
        }

        // Nearby broadcasts travel up to two radio hops (revocations travel up to TTL).
        if broadcast && packet.ttl > 0 {
            if let Err(error) = self.store_relay(&packet, packet.ttl.saturating_sub(1)) {
                events.warn(format!("could not relay a broadcast: {error}"));
            }
        }
        Ok(events)
    }

    fn is_addressed_to_me(&self, packet: &MeshPacket, me: &Identity) -> Result<bool> {
        if packet.header.kind == WireKind::GroupMessage {
            let group_id = hex::encode(packet.header.recipient_tag);
            return Ok(self.db.group_key(&group_id)?.is_some());
        }
        if (packet.header.kind == WireKind::Broadcast
            || packet.header.kind == WireKind::KeyRevocation)
            && packet.header.recipient_tag == BROADCAST_TAG
        {
            return Ok(true);
        }
        let ephemeral = PublicKey::from(packet.header.ephemeral_x25519);
        let shared = me.x25519_diffie_hellman(&ephemeral)?;
        Ok(routing_tag(&shared) == packet.header.recipient_tag)
    }

    fn decrypt_envelope(&self, packet: &MeshPacket, me: &Identity) -> Result<Envelope> {
        let padded = match packet.header.crypto {
            CryptoMode::SignedCleartext => Zeroizing::new(packet.payload.clone()),
            CryptoMode::Noise => Zeroizing::new(self.noise_decrypt(
                &packet.header.sender_id,
                &packet.header.nonce,
                &packet.payload,
            )?),
            CryptoMode::Bootstrap => {
                let sender_x = PublicKey::from(packet.header.sender_x25519);
                let key =
                    me.with_x25519_secret(|xs| Ok(derive_bootstrap_key(xs, &sender_x)))?;
                let aad = bincode::serialize(&packet.header)?;
                Zeroizing::new(crypto::aead_decrypt(
                    &key,
                    &packet.header.nonce,
                    &aad,
                    &packet.payload,
                )?)
            }
            CryptoMode::GroupKey => {
                return Err(RelayError::protocol(
                    "GroupKey payload must be decoded as GroupMessageEnvelope",
                ));
            }
        };
        let unpadded = Zeroizing::new(crypto::unpad_iso7816_4(&padded)?);
        Envelope::decode(&unpadded)
    }

    fn remember_seen(&self, packet_id: &[u8; 16]) {
        {
            let mut bloom = self.bloom.lock();
            bloom.insert(packet_id);
        }
        if let Err(error) = self.db.mark_seen(packet_id, now_ms()) {
            log::warn!("failed to persist replay marker: {error}");
        }
    }

    fn allow_link_bytes(&self, link_peer_id: &str) -> bool {
        let key = if link_peer_id.trim().is_empty() {
            "unknown-link"
        } else {
            link_peer_id
        };
        let now = std::time::Instant::now();
        let mut windows = self.link_rate.lock();
        if windows.len() > 2048 {
            windows.retain(|_, window| now.duration_since(window.last).as_secs() < 300);
        }
        let window = windows.entry(key.to_string()).or_insert(RateWindow {
            tokens: LINK_RATE_CAPACITY,
            last: now,
        });
        let elapsed = now.duration_since(window.last).as_secs_f64();
        window.tokens = (window.tokens + elapsed * LINK_RATE_PER_SECOND).min(LINK_RATE_CAPACITY);
        window.last = now;
        if window.tokens >= 1.0 {
            window.tokens -= 1.0;
            true
        } else {
            false
        }
    }

    fn record_inbound_traffic_and_update_pow(&self) {
        let now = std::time::Instant::now();
        let mut ts = self.inbound_timestamps.lock();
        ts.push_back(now);
        while let Some(front) = ts.front() {
            if now.duration_since(*front).as_secs() > POW_WINDOW_SECS {
                ts.pop_front();
            } else {
                break;
            }
        }
        let count = ts.len();
        let target = if count >= POW_FLOOD_THRESHOLD {
            POW_FLOOD_DIFFICULTY_BITS
        } else if count >= POW_ELEVATED_THRESHOLD {
            POW_ELEVATED_DIFFICULTY_BITS
        } else {
            POW_BASE_DIFFICULTY_BITS
        };
        self.transit_pow_difficulty.store(target, Ordering::Relaxed);
    }

    fn allow_packet(&self, sender: &str) -> bool {
        let now = std::time::Instant::now();
        let mut windows = self.rate.lock();
        if windows.len() > 2048 {
            windows.retain(|_, window| now.duration_since(window.last).as_secs() < 300);
        }
        let window = windows.entry(sender.to_string()).or_insert(RateWindow {
            tokens: RATE_CAPACITY,
            last: now,
        });
        let elapsed = now.duration_since(window.last).as_secs_f64();
        window.tokens = (window.tokens + elapsed * RATE_PER_SECOND).min(RATE_CAPACITY);
        window.last = now;
        if window.tokens >= 1.0 {
            window.tokens -= 1.0;
            true
        } else {
            false
        }
    }

    fn store_relay(&self, packet: &MeshPacket, ttl: u8) -> Result<()> {
        if !self.relay_enabled.load(Ordering::Relaxed) {
            return Ok(());
        }
        let mut relayed = packet.clone();
        relayed.ttl = ttl;
        let bytes = relayed.encode()?;
        let expires = packet
            .header
            .expires_at_ms
            .min(now_ms() + RELAY_RETENTION_MS);
        self.db.store_relay_packet(
            &packet.header.packet_id,
            &bytes,
            packet.header.kind.as_str(),
            ttl,
            crate::db::RELAY_POOL_QUOTA_BYTES,
            expires,
        )?;
        Ok(())
    }

    fn dispatch_envelope(
        &self,
        packet: &MeshPacket,
        envelope: &Envelope,
        me: &Identity,
    ) -> Result<EngineEvents> {
        if envelope.message_id.len() > 80 || envelope.chat_id.len() > 200 {
            return Err(RelayError::protocol("envelope identifiers are malformed"));
        }
        match (&envelope.body, packet.header.kind) {
            (EnvelopeBody::Ack { ack_for_message_id }, WireKind::Ack) => {
                if ack_for_message_id.len() > 80 {
                    return Err(RelayError::protocol("ACK id is malformed"));
                }
                self.handle_ack(&envelope.sender_id, ack_for_message_id)
            }
            (EnvelopeBody::Text { text, reply_to }, WireKind::Text) => {
                if text.len() > MAX_TEXT_BYTES {
                    return Err(RelayError::protocol("incoming text exceeds 16 KiB"));
                }
                self.handle_text(packet, envelope, text, reply_to, me)
            }
            (
                EnvelopeBody::MediaManifest {
                    manifest,
                    caption,
                    reply_to,
                },
                WireKind::MediaManifest,
            ) => self.handle_media_manifest(packet, envelope, manifest, caption, reply_to, me),
            (
                EnvelopeBody::MediaChunk {
                    media_id,
                    index,
                    total,
                    data,
                },
                WireKind::MediaChunk,
            ) => self.handle_media_chunk(packet, envelope, media_id, *index, *total, data, me),
            (EnvelopeBody::Noise { step, data }, WireKind::NoiseHandshake) => {
                self.handle_noise(packet, envelope, *step, data)
            }
            (
                EnvelopeBody::SenderKey {
                    chat_id,
                    title,
                    epoch,
                    key,
                    members,
                },
                WireKind::SenderKey,
            ) => self.handle_sender_key(packet, envelope, chat_id, title, *epoch, key, members, me),
            (
                EnvelopeBody::GroupText {
                    chat_id,
                    nonce,
                    ciphertext,
                },
                WireKind::GroupText,
            ) => self.handle_group_text(packet, envelope, chat_id, nonce, ciphertext, me),
            (EnvelopeBody::Broadcast { text, reply_to }, WireKind::Broadcast) => {
                if text.len() > MAX_TEXT_BYTES {
                    return Err(RelayError::protocol("broadcast text exceeds 16 KiB"));
                }
                self.handle_broadcast(packet, envelope, text, reply_to)
            }
            (EnvelopeBody::DeleteChat { chat_id }, WireKind::DeleteChat) => {
                self.handle_delete_chat(envelope, chat_id, me)
            }
            (EnvelopeBody::KeyRotation { cert, chain }, WireKind::KeyRotation) => {
                self.handle_key_rotation(packet, envelope, cert, chain, me)
            }
            (EnvelopeBody::KeyRevocation { cert }, WireKind::KeyRevocation) => {
                self.handle_key_revocation(packet, envelope, cert, me)
            }
            (
                EnvelopeBody::GroupSenderChain {
                    chat_id,
                    epoch,
                    chain_index,
                    chain_key,
                },
                WireKind::SenderKey,
            ) => self.handle_group_sender_chain(
                packet,
                envelope,
                chat_id,
                *epoch,
                *chain_index,
                chain_key,
            ),
            _ => Err(RelayError::protocol(
                "envelope body does not match the packet kind",
            )),
        }
    }

    fn publish_incoming(&self, message: &Message) -> Result<EngineEvents> {
        let mut events = EngineEvents::default();
        if self
            .db
            .insert_message(message, message.media.as_ref().map(|m| m.id.as_str()))?
        {
            if let Some(stored) = self.db.get_message(&message.id)? {
                events.messages.push(stored);
            }
        }
        Ok(events)
    }

    fn handle_ack(&self, sender: &str, ack_for: &str) -> Result<EngineEvents> {
        let mut events = EngineEvents::default();
        if ack_for.starts_with("noise:") {
            self.db.clear_noise_outbox(sender)?;
        }
        self.db.acknowledge_message(ack_for, sender)?;
        if let Some(message) = self.db.get_message(ack_for)? {
            events.receipts.push(DeliveryReceipt {
                message_id: message.id.clone(),
                chat_id: message.chat_id.clone(),
                status: MessageStatus::Delivered,
                timestamp_ms: now_ms(),
            });
        }
        Ok(events)
    }

    fn handle_text(
        &self,
        packet: &MeshPacket,
        envelope: &Envelope,
        text: &str,
        reply_to: &Option<String>,
        me: &Identity,
    ) -> Result<EngineEvents> {
        let contact = self.ensure_incoming_contact(packet, &envelope.sender_name)?;
        let chat_id = direct_chat_id(&me.user_id(), &contact.user_id);
        self.db.ensure_direct_chat(&chat_id, &contact.nickname)?;
        if let Some(reply) = reply_to {
            if reply.len() > 80 {
                return Err(RelayError::protocol("reply id is malformed"));
            }
        }
        let message = Message {
            id: envelope.message_id.clone(),
            chat_id: chat_id.clone(),
            sender_id: contact.user_id.clone(),
            sender_name: envelope.sender_name.clone(),
            kind: MessageKind::Text,
            text: text.to_string(),
            media: None,
            reply_to_id: reply_to.clone(),
            status: MessageStatus::Received,
            is_outgoing: false,
            timestamp_ms: envelope.timestamp_ms,
            delivered_at_ms: None,
            packet_id: Some(packet.packet_id_hex()),
        };
        let mut events = self.publish_incoming(&message)?;
        self.send_ack(&contact, &chat_id, &envelope.message_id)?;
        self.db.touch_contact(&contact.user_id, now_ms())?;
        Ok(std::mem::take(&mut events))
    }

    fn handle_broadcast(
        &self,
        packet: &MeshPacket,
        envelope: &Envelope,
        text: &str,
        reply_to: &Option<String>,
    ) -> Result<EngineEvents> {
        let message = Message {
            id: envelope.message_id.clone(),
            chat_id: BROADCAST_CHAT_ID.to_string(),
            sender_id: envelope.sender_id.clone(),
            sender_name: envelope.sender_name.clone(),
            kind: MessageKind::Broadcast,
            text: text.to_string(),
            media: None,
            reply_to_id: reply_to.clone(),
            status: MessageStatus::Received,
            is_outgoing: false,
            timestamp_ms: envelope.timestamp_ms,
            delivered_at_ms: None,
            packet_id: Some(packet.packet_id_hex()),
        };
        self.publish_incoming(&message)
    }

    fn handle_media_manifest(
        &self,
        packet: &MeshPacket,
        envelope: &Envelope,
        manifest: &MediaManifest,
        caption: &str,
        reply_to: &Option<String>,
        me: &Identity,
    ) -> Result<EngineEvents> {
        validate_manifest(manifest)?;
        let contact = self.ensure_incoming_contact(packet, &envelope.sender_name)?;
        let chat_id = direct_chat_id(&me.user_id(), &contact.user_id);
        self.db.ensure_direct_chat(&chat_id, &contact.nickname)?;
        let kind = MessageKind::from_media(manifest.media_type);
        let message = Message {
            id: envelope.message_id.clone(),
            chat_id: chat_id.clone(),
            sender_id: contact.user_id.clone(),
            sender_name: envelope.sender_name.clone(),
            kind,
            text: caption.chars().take(1024).collect(),
            media: None,
            reply_to_id: reply_to.clone(),
            status: MessageStatus::Received,
            is_outgoing: false,
            timestamp_ms: envelope.timestamp_ms,
            delivered_at_ms: None,
            packet_id: Some(packet.packet_id_hex()),
        };
        let inserted = self.db.insert_message(&message, Some(&manifest.media_id))?;
        self.db
            .insert_media(manifest, &envelope.message_id, &chat_id, None, false)?;
        let mut events = EngineEvents::default();
        if inserted {
            if let Some(stored) = self.db.get_message(&envelope.message_id)? {
                events.messages.push(stored);
            }
            events.media_progress.push(MediaProgress {
                message_id: envelope.message_id.clone(),
                media_id: manifest.media_id.clone(),
                received_chunks: 0,
                total_chunks: manifest.total_chunks,
                complete: false,
            });
        }
        Ok(events)
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_media_chunk(
        &self,
        _packet: &MeshPacket,
        _envelope: &Envelope,
        media_id: &str,
        index: u32,
        total: u32,
        data: &[u8],
        _me: &Identity,
    ) -> Result<EngineEvents> {
        let media = self
            .db
            .media(media_id)?
            .ok_or_else(|| RelayError::protocol("chunk arrived before its manifest"))?;
        if index >= total || total != media.total_chunks {
            return Err(RelayError::protocol("media chunk geometry is invalid"));
        }
        if data.len() > media.chunk_size as usize + 64 || data.len() > MAX_FRAME_BYTES as usize {
            return Err(RelayError::protocol("media chunk is too large"));
        }
        let message_id = self
            .db
            .media_message_id(media_id)?
            .ok_or_else(|| RelayError::storage("media row lost its message"))?;
        let owner = self
            .db
            .get_message(&message_id)?
            .ok_or_else(|| RelayError::storage("media row lost its message"))?
            .sender_id;
        if owner != _envelope.sender_id {
            return Err(RelayError::protocol(
                "media chunk author does not own this attachment",
            ));
        }
        let (received, total, complete) = self.db.store_media_chunk(media_id, index, data)?;
        let mut events = EngineEvents::default();
        events.media_progress.push(MediaProgress {
            message_id: message_id.clone(),
            media_id: media_id.to_string(),
            received_chunks: received,
            total_chunks: total,
            complete,
        });
        if complete {
            match self.assemble_media(media_id) {
                Ok(Some(message)) => {
                    events.messages.push(message.clone());
                    if let Some(contact) = self
                        .db
                        .get_contact(&message.sender_id)?
                        .or_else(|| self.db.contact_for_chat(&message.chat_id).ok().flatten())
                    {
                        if let Err(error) = self.send_ack(&contact, &message.chat_id, &message_id) {
                            events.warn(format!("could not queue media ACK: {error}"));
                        }
                    }
                }
                Ok(None) => {}
                Err(error) => events.warn(format!("media reassembly failed: {error}")),
            }
        }
        Ok(events)
    }

    fn assemble_media(&self, media_id: &str) -> Result<Option<Message>> {
        let media = self
            .db
            .media(media_id)?
            .ok_or_else(|| RelayError::storage("media row disappeared"))?;
        let chunks = self.db.media_chunks(media_id)?;
        if chunks.len() != media.total_chunks as usize {
            return Ok(None);
        }
        let mut joined = Vec::with_capacity(media.size_bytes as usize);
        for (expected, (index, chunk)) in chunks.iter().enumerate() {
            if *index != expected as u32 {
                return Err(RelayError::protocol("media chunk sequence has a hole"));
            }
            joined.extend_from_slice(chunk);
        }
        if joined.len() as u64 != media.size_bytes {
            return Err(RelayError::protocol("assembled media has the wrong size"));
        }
        if crypto::sha256_hex(&joined) != media.sha256_hex {
            return Err(RelayError::crypto("assembled media SHA-256 mismatch"));
        }
        let name = safe_file_name(&media.file_name);
        let output = self
            .media_dir
            .join(format!("{}_{}", media.id.replace(':', "_"), name));
        let temp = output.with_extension("part");
        std::fs::write(&temp, &joined)?;
        std::fs::rename(&temp, &output)?;
        self.db
            .complete_media(media_id, &output.to_string_lossy())?;
        if let Err(error) = self.db.delete_media_chunks(media_id) {
            log::warn!("assembled media chunks could not be released: {error}");
        }
        let message_id = self
            .db
            .media_message_id(media_id)?
            .ok_or_else(|| RelayError::storage("media row lost its message"))?;
        self.db.get_message(&message_id)
    }

    fn ensure_incoming_contact(
        &self,
        packet: &MeshPacket,
        claimed_nickname: &str,
    ) -> Result<Contact> {
        let user_id = packet.header.sender_id.clone();
        if let Some(existing) = self.db.get_contact(&user_id)? {
            self.db.touch_contact(&user_id, now_ms())?;
            return Ok(existing);
        }
        let me = self.require_identity()?;
        let nickname = if claimed_nickname.trim().is_empty() {
            format!("Узел {}", &user_id[..user_id.len().min(6)])
        } else {
            normalize_nickname(claimed_nickname).unwrap_or_else(|_| "Неизвестный узел".into())
        };
        let contact = Contact {
            id: user_id.clone(),
            nickname,
            user_id: user_id.clone(),
            ed25519_public_key: packet.header.sender_ed25519.to_vec(),
            x25519_public_key: packet.header.sender_x25519.to_vec(),
            revocation_public_key: None,
            direct_chat_id: direct_chat_id(&me.user_id(), &user_id),
            verified: false,
            key_changed_warning: false,
            revoked: false,
            rotation_seq: 0,
            added_at_ms: now_ms(),
            last_seen_ms: Some(now_ms()),
        };
        self.db.upsert_contact(&contact)?;
        Ok(contact)
    }

    fn send_ack(&self, contact: &Contact, chat_id: &str, message_id: &str) -> Result<()> {
        if !self.ack_enabled.load(Ordering::Relaxed) {
            return Ok(());
        }
        self.send_ack_with(contact, chat_id, message_id)
    }

    #[allow(clippy::too_many_arguments)]
    fn send_ack_with(&self, contact: &Contact, chat_id: &str, message_id: &str) -> Result<()> {
        self.send_ack_mode(contact, chat_id, message_id, false)
    }

    fn send_ack_bootstrap(&self, contact: &Contact, chat_id: &str, message_id: &str) -> Result<()> {
        if !self.ack_enabled.load(Ordering::Relaxed) {
            return Ok(());
        }
        self.send_ack_mode(contact, chat_id, message_id, true)
    }

    fn send_ack_mode(
        &self,
        contact: &Contact,
        chat_id: &str,
        message_id: &str,
        force_bootstrap: bool,
    ) -> Result<()> {
        let body = EnvelopeBody::Ack {
            ack_for_message_id: message_id.to_string(),
        };
        self.queue_direct_envelope(
            contact,
            chat_id,
            &format!("ack:{message_id}"),
            now_ms(),
            WireKind::Ack,
            body,
            7,
            force_bootstrap,
        )?;
        Ok(())
    }

    // ------------------------------------------------------------------
    // Internal: group sender keys and Noise handshakes
    // ------------------------------------------------------------------

    #[allow(clippy::too_many_arguments)]
    fn handle_sender_key(
        &self,
        packet: &MeshPacket,
        envelope: &Envelope,
        chat_id: &str,
        title: &str,
        epoch: u64,
        key: &[u8; 32],
        members: &[MemberDescriptor],
        me: &Identity,
    ) -> Result<EngineEvents> {
        if !chat_id.starts_with("group:") || members.is_empty() || members.len() > 65 {
            return Err(RelayError::protocol(
                "invalid group sender-key distribution",
            ));
        }
        if !members
            .iter()
            .any(|member| member.user_id == envelope.sender_id)
        {
            return Err(RelayError::protocol(
                "sender-key distributor is not a group member",
            ));
        }
        let title = normalize_nickname(title)?;
        let existing = self.db.chat_members(chat_id)?;
        if !existing.is_empty() {
            if !existing
                .iter()
                .any(|member| member.user_id == envelope.sender_id)
            {
                return Err(RelayError::protocol(
                    "sender-key distributor is not a current member",
                ));
            }
            if existing
                .iter()
                .any(|current| !members.iter().any(|m| m.user_id == current.user_id))
            {
                return Err(RelayError::protocol(
                    "sender-key distribution cannot evict existing members",
                ));
            }
        }
        self.db.ensure_group_chat(chat_id, &title, key, epoch)?;
        self.db.replace_group_members(chat_id, members)?;
        let mut events = EngineEvents::default();
        if !members.iter().any(|m| m.user_id == me.user_id()) {
            return Err(RelayError::protocol(
                "sender-key distribution omitted the local identity",
            ));
        }
        let system_id = format!("syskey:{chat_id}:{epoch}");
        let system = Message {
            id: system_id,
            chat_id: chat_id.to_string(),
            sender_id: envelope.sender_id.clone(),
            sender_name: envelope.sender_name.clone(),
            kind: MessageKind::System,
            text: format!("Групповой ключ обновлён · эпоха {epoch}"),
            media: None,
            reply_to_id: None,
            status: MessageStatus::Received,
            is_outgoing: false,
            timestamp_ms: envelope.timestamp_ms,
            delivered_at_ms: None,
            packet_id: Some(packet.packet_id_hex()),
        };
        if self.db.insert_message(&system, None)? {
            if let Some(stored) = self.db.get_message(&system.id)? {
                events.messages.push(stored);
            }
        }
        if let Some(contact) = self.db.get_contact(&envelope.sender_id)? {
            if let Err(error) = self.send_ack(&contact, chat_id, &envelope.message_id) {
                events.warn(format!("could not queue sender-key ACK: {error}"));
            }
        }
        Ok(events)
    }

    #[allow(clippy::too_many_arguments)]
    fn queue_group_message_content(
        &self,
        group_id: &str,
        group_id_bytes: [u8; 16],
        group_key: &[u8; 32],
        message_id: &str,
        timestamp_ms: i64,
        reply_to_id: Option<String>,
        content: GroupMessageContent,
        priority: u8,
        outbox_message_id: Option<&str>,
    ) -> Result<[u8; 16]> {
        let me = self.require_identity()?;
        let (_, epoch) = self.db.group_key(group_id)?.unwrap_or_else(|| {
            (Zeroizing::new(*group_key), 1)
        });
        let (chain_index, chain_key) = match self.db.load_sender_chain(group_id, &me.user_id(), epoch)? {
            Some((idx, ck)) => (idx, ck),
            None => (0u32, crypto::secure_random_zeroizing::<32>()),
        };
        let message_key = blake3_kdf(&chain_key, b"msg");
        let next_chain_key = blake3_kdf(&chain_key, b"chain");
        self.db
            .save_sender_chain(group_id, &me.user_id(), epoch, chain_index + 1, &next_chain_key)?;

        let mut env = GroupMessageEnvelope {
            version: PROTOCOL_VERSION,
            group_id: group_id.to_string(),
            message_id: message_id.to_string(),
            sender_pubkey: me.ed25519_public(),
            sender_nickname: me.nickname.clone(),
            timestamp_ms,
            reply_to_id,
            content,
            signature: [0u8; 64],
        };
        let sign_bytes = env.signing_bytes()?;
        env.signature = me.sign_bytes(&sign_bytes)?;
        let plaintext = Zeroizing::new(env.encode()?);
        let nonce = crypto::random_nonce();

        // Ephemeral ECDH wraps of current ChainKey for known group members.
        let eph_bytes = crypto::secure_random_zeroizing::<32>();
        let eph_secret = StaticSecret::from(*eph_bytes);
        let eph_public = PublicKey::from(&eph_secret);
        let members = self.db.chat_members(group_id)?;
        let mut member_wraps = Vec::new();
        let chain_dist_payload = Zeroizing::new(bincode::serialize(&(chain_index, *chain_key))?);
        for member in &members {
            if member.user_id == me.user_id() {
                continue;
            }
            let member_pub = PublicKey::from(member.x25519_public_key);
            let shared = eph_secret.diffie_hellman(&member_pub);
            let tag = routing_tag(&shared);
            let wrap_key = derive_ecdh_wrap_key(&shared, b"relay-group-chain-wrap-v1");
            let wrap_nonce = crypto::random_nonce();
            let ct = crypto::aead_encrypt(&wrap_key, &wrap_nonce, &tag, &chain_dist_payload)?;
            member_wraps.push(WrappedChainKey {
                recipient_tag: tag,
                nonce: wrap_nonce,
                ciphertext: ct,
            });
        }
        // In epoch 1 before any member X25519 keys are known, attach a QR-bootstrap wrap
        // so QR joiners who haven't sent Presence yet can initialize the ratchet.
        let qr_bootstrap_wrap = if epoch == 1 && member_wraps.is_empty() {
            let boot_key = blake3_kdf(group_key, b"relay-qr-bootstrap-v1");
            let boot_aad = format!("qrboot:{group_id}:{epoch}:{chain_index}");
            Some(crypto::aead_encrypt(
                &boot_key,
                &nonce,
                boot_aad.as_bytes(),
                &chain_dist_payload,
            )?)
        } else {
            None
        };
        drop(chain_dist_payload);
        drop(chain_key);

        let mut wire_payload = GroupCipherPayload {
            version: 2,
            epoch,
            chain_index,
            ephemeral_x25519: eph_public.to_bytes(),
            member_wraps,
            qr_bootstrap_wrap,
            ciphertext: Vec::new(),
        };
        let empty_overhead = wire_payload.encode()?.len();
        let needed_wire = empty_overhead + plaintext.len() + 1 + 16;
        let target_wire = crypto::bucket_for_wire_len(needed_wire);
        let target_plain = target_wire
            .checked_sub(empty_overhead + 16)
            .ok_or_else(|| RelayError::protocol("group payload bucket underflow"))?;

        let mut padded_plain = Zeroizing::new(Vec::with_capacity(target_plain));
        padded_plain.extend_from_slice(&plaintext);
        padded_plain.push(0x80);
        padded_plain.resize(target_plain, 0x00);

        let header = PacketHeader {
            version: PROTOCOL_VERSION,
            kind: WireKind::GroupMessage,
            packet_id: new_packet_id(),
            sender_id: me.user_id(),
            sender_ed25519: me.ed25519_public(),
            sender_x25519: me.x25519_public(),
            ephemeral_x25519: [0u8; 32],
            recipient_tag: group_id_bytes,
            created_at_ms: now_ms(),
            expires_at_ms: now_ms() + RELAY_RETENTION_MS,
            crypto: CryptoMode::GroupKey,
            nonce,
            payload_len: target_wire as u32,
        };
        let aad = bincode::serialize(&header)?;
        let ciphertext = crypto::aead_encrypt(&message_key, &nonce, &aad, &padded_plain)?;
        drop(message_key);
        wire_payload.ciphertext = ciphertext;
        let final_payload = wire_payload.encode()?;
        if final_payload.len() != target_wire {
            return Err(RelayError::crypto("unexpected group padded payload length"));
        }
        let mut packet = me.with_signing_key(|sk| crypto::sign_packet(header, final_payload, sk))?;
        packet.ttl = 5;
        crypto::mine_pow(&mut packet, self.pow_difficulty.load(Ordering::Relaxed));
        let bytes = packet.encode()?;
        self.db.enqueue_packet(
            &packet.header.packet_id,
            "*",
            &bytes,
            WireKind::GroupMessage.as_str(),
            priority,
            outbox_message_id,
        )?;
        Ok(packet.header.packet_id)
    }

    fn queue_group_presence(&self, group_id: &str) -> Result<()> {
        let group_id_bytes = decode_group_id_hex(group_id)?;
        let Some((group_key, _)) = self.db.group_key(group_id)? else {
            return Ok(());
        };
        let msg_id = format!("presence:{}:{}", group_id, uuid::Uuid::new_v4());
        self.queue_group_message_content(
            group_id,
            group_id_bytes,
            &group_key,
            &msg_id,
            now_ms(),
            None,
            GroupMessageContent::Presence,
            OUTBOX_PRIORITY_TEXT,
            Some(&msg_id),
        )?;
        Ok(())
    }

    fn rotate_group_keys_internal(&self, group_id: &str, reason: &str) -> Result<()> {
        let me = self.require_identity()?;
        let Some((_, current_epoch)) = self.db.group_key(group_id)? else {
            return Ok(());
        };
        let new_epoch = current_epoch.saturating_add(1);
        let new_group_key = crypto::secure_random_zeroizing::<32>();
        self.db
            .rotate_group_epoch(group_id, &new_group_key, new_epoch)?;
        let fresh_chain = crypto::secure_random_zeroizing::<32>();
        self.db
            .save_sender_chain(group_id, &me.user_id(), new_epoch, 0, &fresh_chain)?;

        for member in self.db.chat_members(group_id)? {
            if member.user_id == me.user_id() {
                continue;
            }
            let contact = match self.db.get_contact(&member.user_id)? {
                Some(c) => c,
                None => Contact {
                    id: member.user_id.clone(),
                    nickname: member.nickname.clone(),
                    user_id: member.user_id.clone(),
                    ed25519_public_key: member.ed25519_public_key.to_vec(),
                    x25519_public_key: member.x25519_public_key.to_vec(),
                    revocation_public_key: None,
                    direct_chat_id: direct_chat_id(&me.user_id(), &member.user_id),
                    verified: false,
                    key_changed_warning: false,
                    revoked: false,
                    rotation_seq: 0,
                    added_at_ms: now_ms(),
                    last_seen_ms: None,
                },
            };
            let _ = self.queue_direct_envelope(
                &contact,
                group_id,
                &format!("gchain:{group_id}:{new_epoch}:{}", uuid::Uuid::new_v4()),
                now_ms(),
                WireKind::SenderKey,
                EnvelopeBody::GroupSenderChain {
                    chat_id: group_id.to_string(),
                    epoch: new_epoch,
                    chain_index: 0,
                    chain_key: *fresh_chain,
                },
                7,
                false,
            );
        }

        if let Ok(group_id_bytes) = decode_group_id_hex(group_id) {
            let msg_id = format!("epochrot:{group_id}:{new_epoch}:{}", uuid::Uuid::new_v4());
            let _ = self.queue_group_message_content(
                group_id,
                group_id_bytes,
                &new_group_key,
                &msg_id,
                now_ms(),
                None,
                GroupMessageContent::EpochRotate {
                    new_epoch,
                    reason: reason.to_string(),
                },
                OUTBOX_PRIORITY_ACK,
                Some(&msg_id),
            );
        }
        Ok(())
    }

    fn resolve_group_message_key(
        &self,
        group_id: &str,
        sender_id: &str,
        group_key: &[u8; 32],
        packet: &MeshPacket,
        payload: &GroupCipherPayload,
        me: &Identity,
    ) -> Result<Zeroizing<[u8; 32]>> {
        if let Some(mk) =
            self.db
                .take_skipped_message_key(group_id, sender_id, payload.epoch, payload.chain_index)?
        {
            return Ok(mk);
        }

        let (mut r_idx, mut ck) = match self.db.load_sender_chain(group_id, sender_id, payload.epoch)? {
            Some((idx, key)) => (idx, key),
            None => {
                // Try per-member ephemeral ECDH wrap first.
                let eph_pub = PublicKey::from(payload.ephemeral_x25519);
                let shared = me.x25519_diffie_hellman(&eph_pub)?;
                let my_tag = routing_tag(&shared);
                let mut unwrapped: Option<(u32, Zeroizing<[u8; 32]>)> = None;
                for wrap in &payload.member_wraps {
                    if wrap.recipient_tag == my_tag {
                        let wrap_key =
                            derive_ecdh_wrap_key(&shared, b"relay-group-chain-wrap-v1");
                        if let Ok(pt) =
                            crypto::aead_decrypt(&wrap_key, &wrap.nonce, &my_tag, &wrap.ciphertext)
                        {
                            if let Ok((idx, key_bytes)) = bincode::deserialize::<(u32, [u8; 32])>(&pt) {
                                unwrapped = Some((idx, Zeroizing::new(key_bytes)));
                                break;
                            }
                        }
                    }
                }
                if unwrapped.is_none() && payload.epoch == 1 {
                    if let Some(boot_ct) = &payload.qr_bootstrap_wrap {
                        let boot_key = blake3_kdf(group_key, b"relay-qr-bootstrap-v1");
                        let boot_aad = format!("qrboot:{group_id}:{}:{}", payload.epoch, payload.chain_index);
                        if let Ok(pt) = crypto::aead_decrypt(
                            &boot_key,
                            &packet.header.nonce,
                            boot_aad.as_bytes(),
                            boot_ct,
                        ) {
                            if let Ok((idx, key_bytes)) = bincode::deserialize::<(u32, [u8; 32])>(&pt) {
                                unwrapped = Some((idx, Zeroizing::new(key_bytes)));
                            }
                        }
                    }
                }
                unwrapped.ok_or_else(|| {
                    RelayError::protocol("group sender chain key is unavailable for this epoch")
                })?
            }
        };

        if payload.chain_index < r_idx {
            return Err(RelayError::protocol(
                "replayed or stale group ratchet message index",
            ));
        }
        if payload.chain_index - r_idx > MAX_RATCHET_SKIP {
            return Err(RelayError::protocol("group ratchet skip limit exceeded"));
        }
        while r_idx < payload.chain_index {
            let skipped_mk = blake3_kdf(&ck, b"msg");
            self.db.store_skipped_message_key(
                group_id,
                sender_id,
                payload.epoch,
                r_idx,
                &skipped_mk,
            )?;
            ck = blake3_kdf(&ck, b"chain");
            r_idx += 1;
        }
        let mk = blake3_kdf(&ck, b"msg");
        let next_ck = blake3_kdf(&ck, b"chain");
        self.db.save_sender_chain(
            group_id,
            sender_id,
            payload.epoch,
            payload.chain_index + 1,
            &next_ck,
        )?;
        Ok(mk)
    }

    fn handle_group_message_packet(&self, packet: &MeshPacket) -> Result<EngineEvents> {
        let me = self.require_identity()?;
        let group_id = hex::encode(packet.header.recipient_tag);
        let (group_key, current_epoch) = self
            .db
            .group_key(&group_id)?
            .ok_or_else(|| RelayError::protocol("group key is not available"))?;
        let aad = bincode::serialize(&packet.header)?;

        let padded_plaintext = if let Ok(wire_payload) = GroupCipherPayload::decode(&packet.payload) {
            if wire_payload.epoch < current_epoch {
                return Err(RelayError::protocol(
                    "dropped group message from superseded epoch",
                ));
            }
            let mk = self.resolve_group_message_key(
                &group_id,
                &packet.header.sender_id,
                &group_key,
                packet,
                &wire_payload,
                &me,
            )?;
            let dec = crypto::aead_decrypt(&mk, &packet.header.nonce, &aad, &wire_payload.ciphertext)?;
            crypto::unpad_iso7816_4(&dec)?
        } else {
            // Fallback for legacy unratcheted tests if constructed directly
            crypto::aead_decrypt(&group_key, &packet.header.nonce, &aad, &packet.payload)?
        };

        let env = GroupMessageEnvelope::decode(&padded_plaintext)?;

        if env.group_id != group_id {
            return Err(RelayError::protocol("group_id mismatch inside envelope"));
        }
        if env.sender_pubkey != packet.header.sender_ed25519 {
            return Err(RelayError::protocol(
                "group sender_pubkey does not match packet sender",
            ));
        }
        if env.message_id.len() > 80 {
            return Err(RelayError::protocol("group message_id is malformed"));
        }
        if let Some(reply) = &env.reply_to_id {
            if reply.len() > 80 {
                return Err(RelayError::protocol("group reply_to_id is malformed"));
            }
        }
        let vk = VerifyingKey::from_bytes(&env.sender_pubkey)
            .map_err(|_| RelayError::crypto("invalid Ed25519 sender key in group envelope"))?;
        let sig = Signature::from_bytes(&env.signature);
        let sign_bytes = env.signing_bytes()?;
        vk.verify_strict(&sign_bytes, &sig)
            .map_err(|_| RelayError::crypto("group envelope Ed25519 signature invalid"))?;

        let sender_id = hex::encode(env.sender_pubkey);
        let sender_nick = if env.sender_nickname.trim().is_empty() {
            format!("Узел {}", &sender_id[..sender_id.len().min(6)])
        } else {
            normalize_nickname(&env.sender_nickname).unwrap_or_else(|_| "Участник".into())
        };
        let now = now_ms();
        if !matches!(
            env.content,
            GroupMessageContent::MemberLeft | GroupMessageContent::GroupDeleted
        ) {
            self.db.upsert_group_member_seen(
                &group_id,
                &sender_id,
                &sender_nick,
                &env.sender_pubkey,
                &packet.header.sender_x25519,
                now,
            )?;
        }

        let mut events = EngineEvents::default();
        match env.content {
            GroupMessageContent::Text { text } => {
                if text.len() > MAX_TEXT_BYTES {
                    return Err(RelayError::protocol("incoming group text exceeds 16 KiB"));
                }
                let message = Message {
                    id: env.message_id,
                    chat_id: group_id,
                    sender_id,
                    sender_name: sender_nick,
                    kind: MessageKind::Text,
                    text,
                    media: None,
                    reply_to_id: env.reply_to_id,
                    status: MessageStatus::Received,
                    is_outgoing: false,
                    timestamp_ms: env.timestamp_ms,
                    delivered_at_ms: None,
                    packet_id: Some(packet.packet_id_hex()),
                };
                events.merge(self.publish_incoming(&message)?);
            }
            GroupMessageContent::MediaManifest { manifest, caption } => {
                validate_manifest(&manifest)?;
                let kind = MessageKind::from_media(manifest.media_type);
                let message = Message {
                    id: env.message_id.clone(),
                    chat_id: group_id.clone(),
                    sender_id,
                    sender_name: sender_nick,
                    kind,
                    text: caption.chars().take(1024).collect(),
                    media: None,
                    reply_to_id: env.reply_to_id,
                    status: MessageStatus::Received,
                    is_outgoing: false,
                    timestamp_ms: env.timestamp_ms,
                    delivered_at_ms: None,
                    packet_id: Some(packet.packet_id_hex()),
                };
                let inserted = self.db.insert_message(&message, Some(&manifest.media_id))?;
                self.db
                    .insert_media(&manifest, &env.message_id, &group_id, None, false)?;
                if inserted {
                    if let Some(stored) = self.db.get_message(&env.message_id)? {
                        events.messages.push(stored);
                    }
                    events.media_progress.push(MediaProgress {
                        message_id: env.message_id,
                        media_id: manifest.media_id,
                        received_chunks: 0,
                        total_chunks: manifest.total_chunks,
                        complete: false,
                    });
                }
            }
            GroupMessageContent::MediaChunk {
                media_id,
                index,
                total,
                data,
            } => {
                let media = self
                    .db
                    .media(&media_id)?
                    .ok_or_else(|| RelayError::protocol("group chunk arrived before its manifest"))?;
                if index >= total || total != media.total_chunks {
                    return Err(RelayError::protocol("group media chunk geometry is invalid"));
                }
                if data.len() > media.chunk_size as usize + 64
                    || data.len() > MAX_FRAME_BYTES as usize
                {
                    return Err(RelayError::protocol("group media chunk is too large"));
                }
                let message_id = self
                    .db
                    .media_message_id(&media_id)?
                    .ok_or_else(|| RelayError::storage("media row lost its message"))?;
                let msg_row = self
                    .db
                    .get_message(&message_id)?
                    .ok_or_else(|| RelayError::storage("media row lost its message"))?;
                if msg_row.chat_id != group_id || msg_row.sender_id != sender_id {
                    return Err(RelayError::protocol(
                        "group media chunk author or chat mismatch",
                    ));
                }
                let (received, total, complete) =
                    self.db.store_media_chunk(&media_id, index, &data)?;
                events.media_progress.push(MediaProgress {
                    message_id,
                    media_id: media_id.clone(),
                    received_chunks: received,
                    total_chunks: total,
                    complete,
                });
                if complete {
                    match self.assemble_media(&media_id) {
                        Ok(Some(message)) => {
                            events.messages.push(message);
                        }
                        Ok(None) => {}
                        Err(error) => events.warn(format!("group media reassembly failed: {error}")),
                    }
                }
            }
            GroupMessageContent::Presence => {
                events.peers.push(PeerObservation {
                    peer_id: sender_id,
                    nickname: sender_nick,
                    rssi_dbm: 0,
                    last_seen_ms: now,
                });
            }
            GroupMessageContent::MemberLeft => {
                let remaining = self.db.remove_group_member(&group_id, &sender_id)?;
                if remaining == 0 {
                    self.purge_chat_local(&group_id)?;
                    events.deleted_chat_ids.push(group_id);
                } else {
                    let sys = Message {
                        id: env.message_id,
                        chat_id: group_id.clone(),
                        sender_id: sender_id.clone(),
                        sender_name: sender_nick.clone(),
                        kind: MessageKind::System,
                        text: format!("{sender_nick} вышел из группы"),
                        media: None,
                        reply_to_id: None,
                        status: MessageStatus::Received,
                        is_outgoing: false,
                        timestamp_ms: env.timestamp_ms,
                        delivered_at_ms: None,
                        packet_id: Some(packet.packet_id_hex()),
                    };
                    events.merge(self.publish_incoming(&sys)?);
                    events.peers.push(PeerObservation {
                        peer_id: sender_id,
                        nickname: sender_nick,
                        rssi_dbm: 0,
                        last_seen_ms: now,
                    });
                    // Post-compromise / Forward Secrecy: start a fresh epoch with new ChainKeys.
                    let _ = self.rotate_group_keys_internal(&group_id, "выход участника");
                }
            }
            GroupMessageContent::GroupDeleted => {
                let expected_creator = self.db.group_creator(&group_id)?;
                if expected_creator.as_deref() != Some(sender_id.as_str()) {
                    return Err(RelayError::protocol(
                        "only the group creator can delete the group",
                    ));
                }
                self.purge_chat_local(&group_id)?;
                events.deleted_chat_ids.push(group_id);
            }
            GroupMessageContent::KeyRotation { cert } => {
                verify_rotation_cert(&cert)?;
                let old_id = hex::encode(cert.old_ed25519);
                let new_id = hex::encode(cert.new_ed25519);
                if old_id != sender_id && new_id != sender_id {
                    return Err(RelayError::protocol(
                        "group KeyRotationCert does not match packet sender",
                    ));
                }
                let _ = self.db.update_group_member_key(
                    &old_id,
                    &new_id,
                    &cert.nickname,
                    &cert.new_ed25519,
                    &cert.new_x25519,
                )?;
                let sys = Message {
                    id: env.message_id,
                    chat_id: group_id,
                    sender_id: new_id,
                    sender_name: cert.nickname.clone(),
                    kind: MessageKind::System,
                    text: format!(
                        "{} обновил ключи шифрования (Cross-Signing)",
                        cert.nickname
                    ),
                    media: None,
                    reply_to_id: None,
                    status: MessageStatus::Received,
                    is_outgoing: false,
                    timestamp_ms: cert.rotated_at_ms,
                    delivered_at_ms: None,
                    packet_id: Some(packet.packet_id_hex()),
                };
                events.merge(self.publish_incoming(&sys)?);
            }
            GroupMessageContent::KeyRevocation { cert } => {
                verify_revocation_cert(&cert)?;
                let revoked_id = hex::encode(cert.revoked_ed25519);
                let sys = Message {
                    id: env.message_id,
                    chat_id: group_id,
                    sender_id: revoked_id,
                    sender_name: sender_nick.clone(),
                    kind: MessageKind::System,
                    text: format!(
                        "⚠️ Ключ участника {sender_nick} отозван владельцем: {}",
                        cert.reason
                    ),
                    media: None,
                    reply_to_id: None,
                    status: MessageStatus::Received,
                    is_outgoing: false,
                    timestamp_ms: cert.revoked_at_ms,
                    delivered_at_ms: None,
                    packet_id: Some(packet.packet_id_hex()),
                };
                events.merge(self.publish_incoming(&sys)?);
            }
            GroupMessageContent::EpochRotate { new_epoch, reason } => {
                let sys = Message {
                    id: env.message_id,
                    chat_id: group_id,
                    sender_id,
                    sender_name: sender_nick,
                    kind: MessageKind::System,
                    text: format!("Групповые ключи обновлены · эпоха {new_epoch} ({reason})"),
                    media: None,
                    reply_to_id: None,
                    status: MessageStatus::Received,
                    is_outgoing: false,
                    timestamp_ms: env.timestamp_ms,
                    delivered_at_ms: None,
                    packet_id: Some(packet.packet_id_hex()),
                };
                events.merge(self.publish_incoming(&sys)?);
            }
        }
        Ok(events)
    }

    fn handle_key_rotation(
        &self,
        packet: &MeshPacket,
        envelope: &Envelope,
        cert: &KeyRotationCert,
        chain: &[KeyRotationCert],
        me: &Identity,
    ) -> Result<EngineEvents> {
        verify_rotation_cert(cert)?;
        for link in chain {
            verify_rotation_cert(link)?;
        }
        if cert.new_ed25519 != packet.header.sender_ed25519 {
            return Err(RelayError::protocol(
                "KeyRotationCert new_ed25519 does not match packet sender",
            ));
        }

        // Find existing contact by direct old_ed25519 or by walking the rotation chain.
        let mut target_contact = self.db.get_contact(&hex::encode(cert.old_ed25519))?;
        if target_contact.is_none() {
            for link in chain.iter().rev() {
                let candidate_id = hex::encode(link.old_ed25519);
                if let Some(found) = self.db.get_contact(&candidate_id)? {
                    target_contact = Some(found);
                    break;
                }
            }
        }
        let Some(existing) = target_contact else {
            return Err(RelayError::UnknownPeer {
                peer_id: hex::encode(cert.old_ed25519),
            });
        };

        // Verify contiguous chain from `existing.ed25519_public_key` -> `cert.new_ed25519`.
        let mut expected_old = [0u8; 32];
        if existing.ed25519_public_key.len() != 32 {
            return Err(RelayError::storage("existing contact Ed25519 key malformed"));
        }
        expected_old.copy_from_slice(&existing.ed25519_public_key);
        if expected_old != cert.old_ed25519 {
            let mut cursor = expected_old;
            let mut linked = false;
            for link in chain {
                if link.old_ed25519 == cursor {
                    cursor = link.new_ed25519;
                    if cursor == cert.new_ed25519 {
                        linked = true;
                        break;
                    }
                }
            }
            if !linked {
                return Err(RelayError::crypto(
                    "KeyRotationCert chain does not link back to trusted contact key",
                ));
            }
        }
        if cert.seq <= existing.rotation_seq && existing.rotation_seq > 0 {
            return Ok(EngineEvents::default());
        }

        let new_user_id = hex::encode(cert.new_ed25519);
        let new_chat_id = direct_chat_id(&me.user_id(), &new_user_id);
        let (old_chat_id, new_chat_id) = self.db.migrate_contact_key(
            &existing.user_id,
            &new_user_id,
            &cert.nickname,
            &cert.new_ed25519,
            &cert.new_x25519,
            None,
            &new_chat_id,
            cert.seq,
            existing.verified,
            false,
            false,
        )?;
        self.sessions.lock().remove(&existing.user_id);
        self.pending_handshakes.lock().remove(&existing.user_id);
        self.noise_recovery_at.lock().remove(&existing.user_id);

        let mut events = EngineEvents::default();
        if old_chat_id != new_chat_id {
            events.migrated_chats.push(ChatMigration {
                old_chat_id,
                new_chat_id: new_chat_id.clone(),
            });
        }
        let sys = Message {
            id: format!("sysrot:{}:{}", cert.seq, new_user_id),
            chat_id: new_chat_id.clone(),
            sender_id: new_user_id.clone(),
            sender_name: cert.nickname.clone(),
            kind: MessageKind::System,
            text: format!(
                "Собеседник обновил ключи шифрования (#{}) · подпись подтверждена прежним ключом (Cross-Signing)",
                cert.seq
            ),
            media: None,
            reply_to_id: None,
            status: MessageStatus::Received,
            is_outgoing: false,
            timestamp_ms: cert.rotated_at_ms,
            delivered_at_ms: None,
            packet_id: Some(packet.packet_id_hex()),
        };
        events.merge(self.publish_incoming(&sys)?);

        if let Some(updated_contact) = self.db.get_contact(&new_user_id)? {
            let _ = self.send_ack(&updated_contact, &new_chat_id, &envelope.message_id);
            let _ = self.start_noise_session(&updated_contact);
        }
        Ok(events)
    }

    fn handle_key_revocation(
        &self,
        packet: &MeshPacket,
        envelope: &Envelope,
        cert: &KeyRevocationCert,
        me: &Identity,
    ) -> Result<EngineEvents> {
        verify_revocation_cert(cert)?;
        let revoked_user_id = hex::encode(cert.revoked_ed25519);
        let contact = self
            .db
            .get_contact(&revoked_user_id)?
            .or(self.db.find_contact_by_revocation_key(&cert.revocation_public)?);
        let Some(existing) = contact else {
            return Ok(EngineEvents::default());
        };
        if let Some(expected_rev) = &existing.revocation_public_key {
            if expected_rev.as_slice() != cert.revocation_public.as_slice() {
                return Err(RelayError::crypto(
                    "KeyRevocationCert key does not match contact revocation key",
                ));
            }
        } else {
            return Err(RelayError::crypto(
                "contact has no pinned revocation public key",
            ));
        }

        let mut events = EngineEvents::default();
        self.sessions.lock().remove(&existing.user_id);
        self.pending_handshakes.lock().remove(&existing.user_id);

        let target_chat_id = if let (Some(rep_ed), Some(rep_x)) =
            (cert.replacement_ed25519, cert.replacement_x25519)
        {
            let new_user_id = hex::encode(rep_ed);
            let new_chat_id = direct_chat_id(&me.user_id(), &new_user_id);
            let (old_chat_id, new_chat_id) = self.db.migrate_contact_key(
                &existing.user_id,
                &new_user_id,
                &existing.nickname,
                &rep_ed,
                &rep_x,
                Some(&cert.revocation_public),
                &new_chat_id,
                existing.rotation_seq.saturating_add(1),
                false,
                true,
                true,
            )?;
            if old_chat_id != new_chat_id {
                events.migrated_chats.push(ChatMigration {
                    old_chat_id,
                    new_chat_id: new_chat_id.clone(),
                });
            }
            new_chat_id
        } else {
            self.db.mark_contact_revoked(&existing.user_id)?;
            existing.direct_chat_id.clone()
        };

        let sys = Message {
            id: format!("sysrev:{}:{}", cert.revoked_at_ms, revoked_user_id),
            chat_id: target_chat_id,
            sender_id: existing.user_id.clone(),
            sender_name: existing.nickname.clone(),
            kind: MessageKind::System,
            text: format!(
                "⚠️ ВНИМАНИЕ: ключ собеседника отозван владельцем ({}). Требуется повторная ручная верификация по QR.",
                cert.reason
            ),
            media: None,
            reply_to_id: None,
            status: MessageStatus::Received,
            is_outgoing: false,
            timestamp_ms: cert.revoked_at_ms,
            delivered_at_ms: None,
            packet_id: Some(packet.packet_id_hex()),
        };
        events.merge(self.publish_incoming(&sys)?);
        let _ = envelope;
        Ok(events)
    }

    fn handle_group_sender_chain(
        &self,
        _packet: &MeshPacket,
        envelope: &Envelope,
        chat_id: &str,
        epoch: u64,
        chain_index: u32,
        chain_key: &[u8; 32],
    ) -> Result<EngineEvents> {
        let Some((_, current_epoch)) = self.db.group_key(chat_id)? else {
            return Err(RelayError::protocol("group does not exist locally"));
        };
        if epoch > current_epoch {
            let new_group_key = crypto::secure_random_zeroizing::<32>();
            self.db.rotate_group_epoch(chat_id, &new_group_key, epoch)?;
        }
        self.db.save_sender_chain(
            chat_id,
            &envelope.sender_id,
            epoch,
            chain_index,
            chain_key,
        )?;
        if let Some(contact) = self.db.get_contact(&envelope.sender_id)? {
            let _ = self.send_ack(&contact, chat_id, &envelope.message_id);
        }
        Ok(EngineEvents::default())
    }

    fn handle_delete_chat(
        &self,
        envelope: &Envelope,
        chat_id: &str,
        me: &Identity,
    ) -> Result<EngineEvents> {
        let expected_chat_id = direct_chat_id(&me.user_id(), &envelope.sender_id);
        if chat_id != expected_chat_id {
            return Err(RelayError::protocol(
                "delete_chat target does not match sender direct chat",
            ));
        }
        self.purge_chat_local(chat_id)?;
        let mut events = EngineEvents::default();
        events.deleted_chat_ids.push(chat_id.to_string());
        if let Some(contact) = self.db.get_contact(&envelope.sender_id)? {
            if let Err(error) = self.send_ack(&contact, chat_id, &envelope.message_id) {
                events.warn(format!("could not queue delete-chat ACK: {error}"));
            }
        }
        Ok(events)
    }

    fn purge_chat_local(&self, chat_id: &str) -> Result<()> {
        let paths = self.db.delete_chat_local(chat_id)?;
        for raw_path in paths {
            let p = Path::new(&raw_path);
            if p.starts_with(&self.media_dir) {
                let _ = std::fs::remove_file(p);
            }
        }
        Ok(())
    }

    fn handle_group_text(
        &self,
        packet: &MeshPacket,
        envelope: &Envelope,
        chat_id: &str,
        nonce: &[u8; 12],
        ciphertext: &[u8],
        me: &Identity,
    ) -> Result<EngineEvents> {
        let (key, _) = self
            .db
            .group_key(chat_id)?
            .ok_or_else(|| RelayError::protocol("group key is not available"))?;
        let plaintext = crypto::aead_decrypt(&key, nonce, chat_id.as_bytes(), ciphertext)?;
        let inner: GroupPlaintext = bincode::deserialize(&plaintext)
            .map_err(|_| RelayError::protocol("group plaintext is malformed"))?;
        if inner.sender_id != envelope.sender_id || inner.chat_id != chat_id {
            return Err(RelayError::protocol(
                "group plaintext sender or chat mismatch",
            ));
        }
        if inner.text.len() > MAX_TEXT_BYTES {
            return Err(RelayError::protocol("group text exceeds 16 KiB"));
        }
        if !self
            .db
            .chat_member_ids(chat_id)?
            .iter()
            .any(|id| id == &inner.sender_id)
        {
            return Err(RelayError::protocol("group message author is not a member"));
        }
        let message = Message {
            id: inner.message_id.clone(),
            chat_id: chat_id.to_string(),
            sender_id: inner.sender_id.clone(),
            sender_name: inner.sender_name.clone(),
            kind: MessageKind::Text,
            text: inner.text,
            media: None,
            reply_to_id: inner.reply_to.clone(),
            status: MessageStatus::Received,
            is_outgoing: false,
            timestamp_ms: inner.timestamp_ms,
            delivered_at_ms: None,
            packet_id: Some(packet.packet_id_hex()),
        };
        let mut events = self.publish_incoming(&message)?;
        let _ = me;
        if let Some(contact) = self.db.get_contact(&envelope.sender_id)? {
            if let Err(error) = self.send_ack(&contact, chat_id, &envelope.message_id) {
                events.warn(format!("could not queue group ACK: {error}"));
            }
        }
        Ok(events)
    }

    fn recover_noise_session(&self, packet: &MeshPacket) {
        let peer_id = &packet.header.sender_id;
        if self.pending_handshakes.lock().contains_key(peer_id) {
            return;
        }
        self.sessions.lock().remove(peer_id);
        let should_restart = {
            let mut guard = self.noise_recovery_at.lock();
            let now = std::time::Instant::now();
            match guard.get(peer_id) {
                Some(last) if now.duration_since(*last).as_secs() < NOISE_RECOVERY_COOLDOWN_SECS => {
                    false
                }
                _ => {
                    guard.insert(peer_id.clone(), now);
                    true
                }
            }
        };
        if !should_restart {
            return;
        }
        if let Ok(contact) = self.ensure_incoming_contact(packet, "") {
            let _ = self.start_noise_session(&contact);
        }
    }

    fn start_noise_session(&self, contact: &Contact) -> Result<()> {
        if self.sessions.lock().contains_key(&contact.user_id) {
            return Ok(());
        }
        let me = self.require_identity()?;
        let params: snow::params::NoiseParams = crypto::NOISE_PARAMS
            .parse()
            .map_err(|_| RelayError::crypto("invalid Noise parameters"))?;
        let local_x = me.secret_x25519()?;
        let mut handshake = snow::Builder::new(params)
            .local_private_key(&*local_x)
            .build_initiator()
            .map_err(|_| RelayError::crypto("could not initialize Noise_XX initiator"))?;
        drop(local_x);
        let mut message = vec![0u8; 4096];
        let len = handshake
            .write_message(&[], &mut message)
            .map_err(|_| RelayError::crypto("could not write Noise handshake 1"))?;
        message.truncate(len);
        let packet = self.build_direct_packet(
            &me,
            contact,
            Envelope {
                version: PROTOCOL_VERSION,
                sender_id: me.user_id(),
                sender_name: me.nickname.clone(),
                message_id: format!("noise:{}:1", uuid::Uuid::new_v4()),
                chat_id: contact.direct_chat_id.clone(),
                timestamp_ms: now_ms(),
                body: EnvelopeBody::Noise {
                    step: 1,
                    data: message,
                },
            },
            WireKind::NoiseHandshake,
            7,
            true,
        )?;
        let bytes = packet.encode()?;
        self.db.enqueue_packet(
            &packet.header.packet_id,
            &contact.user_id,
            &bytes,
            WireKind::NoiseHandshake.as_str(),
            OUTBOX_PRIORITY_ACK,
            None,
        )?;
        // Keep the initiator HandshakeState needed for message 2. The
        // transport slot is populated when message 2 is processed.
        self.pending_handshakes.lock().insert(
            contact.user_id.clone(),
            PendingHandshake {
                state: HandshakeStateHolder::Initiator(handshake),
            },
        );
        Ok(())
    }

    fn handle_noise(
        &self,
        packet: &MeshPacket,
        envelope: &Envelope,
        step: u8,
        data: &[u8],
    ) -> Result<EngineEvents> {
        if data.len() > 8192 {
            return Err(RelayError::protocol("Noise message is too large"));
        }
        if data.is_empty() {
            return Err(RelayError::protocol("empty Noise handshake message"));
        }
        let peer_id = envelope.sender_id.clone();
        let contact = self.ensure_incoming_contact(packet, &envelope.sender_name)?;
        let me = self.require_identity()?;
        let mut events = EngineEvents::default();
        match step {
            1 => {
                {
                    let pending = self.pending_handshakes.lock();
                    if let Some(existing) = pending.get(&peer_id) {
                        match existing.state {
                            HandshakeStateHolder::Initiator(_) => {
                                // Break simultaneous-initiation ties deterministically:
                                // the lexicographically smaller user_id stays Initiator;
                                // the larger user_id yields and acts as Responder.
                                if me.user_id() < peer_id {
                                    return Ok(events);
                                }
                            }
                            HandshakeStateHolder::Responder(_) => {
                                // Peer resent step 1 (e.g. lost step 2 or restarted);
                                // rebuild responder state below.
                            }
                        }
                    }
                }
                // Drop any stale established session so we safely use Bootstrap
                // AEAD until the fresh Noise_XX handshake completes.
                self.sessions.lock().remove(&peer_id);
                let params: snow::params::NoiseParams = crypto::NOISE_PARAMS
                    .parse()
                    .map_err(|_| RelayError::crypto("invalid Noise parameters"))?;
                let local_x = me.secret_x25519()?;
                let mut handshake = snow::Builder::new(params)
                    .local_private_key(&*local_x)
                    .build_responder()
                    .map_err(|_| RelayError::crypto("could not initialize Noise_XX responder"))?;
                drop(local_x);
                let mut payload = vec![0u8; 8192];
                handshake
                    .read_message(data, &mut payload)
                    .map_err(|_| RelayError::crypto("Noise handshake 1 authentication failed"))?;
                let mut reply = vec![0u8; 8192];
                let len = handshake
                    .write_message(&[], &mut reply)
                    .map_err(|_| RelayError::crypto("could not write Noise handshake 2"))?;
                reply.truncate(len);
                self.pending_handshakes.lock().insert(
                    peer_id.clone(),
                    PendingHandshake {
                        state: HandshakeStateHolder::Responder(handshake),
                    },
                );
                self.enqueue_noise_message(&me, &contact, &peer_id, 2, reply)?;
            }
            2 => {
                let mut pending = self.pending_handshakes.lock();
                let entry = pending
                    .remove(&peer_id)
                    .ok_or_else(|| RelayError::protocol("unexpected Noise handshake 2"))?;
                let HandshakeStateHolder::Initiator(mut handshake) = entry.state else {
                    return Err(RelayError::protocol("Noise role mismatch at step 2"));
                };
                let mut payload = vec![0u8; 8192];
                handshake
                    .read_message(data, &mut payload)
                    .map_err(|_| RelayError::crypto("Noise handshake 2 authentication failed"))?;
                let mut reply = vec![0u8; 8192];
                let len = handshake
                    .write_message(&[], &mut reply)
                    .map_err(|_| RelayError::crypto("could not write Noise handshake 3"))?;
                reply.truncate(len);
                let transport = handshake
                    .into_stateless_transport_mode()
                    .map_err(|_| RelayError::crypto("could not enter Noise transport mode"))?;
                drop(pending);
                self.sessions.lock().insert(
                    peer_id.clone(),
                    NoiseSession {
                        transport: Some(transport),
                    },
                );
                if let Err(error) = self.reencrypt_pending_direct_texts(&contact) {
                    events.warn(format!("could not re-encrypt queued texts: {error}"));
                }
                self.enqueue_noise_message(&me, &contact, &peer_id, 3, reply)?;
                if let Err(error) =
                    self.send_ack_bootstrap(&contact, &contact.direct_chat_id, &envelope.message_id)
                {
                    events.warn(format!("could not ACK Noise handshake 2: {error}"));
                }
                events.warn("Noise_XX session established");
            }
            3 => {
                let mut pending = self.pending_handshakes.lock();
                let entry = pending
                    .remove(&peer_id)
                    .ok_or_else(|| RelayError::protocol("unexpected Noise handshake 3"))?;
                let HandshakeStateHolder::Responder(mut handshake) = entry.state else {
                    return Err(RelayError::protocol("Noise role mismatch at step 3"));
                };
                let mut payload = vec![0u8; 8192];
                handshake
                    .read_message(data, &mut payload)
                    .map_err(|_| RelayError::crypto("Noise handshake 3 authentication failed"))?;
                let transport = handshake
                    .into_stateless_transport_mode()
                    .map_err(|_| RelayError::crypto("could not enter Noise transport mode"))?;
                drop(pending);
                self.sessions.lock().insert(
                    peer_id,
                    NoiseSession {
                        transport: Some(transport),
                    },
                );
                if let Err(error) = self.reencrypt_pending_direct_texts(&contact) {
                    events.warn(format!("could not re-encrypt queued texts: {error}"));
                }
                if let Err(error) =
                    self.send_ack_bootstrap(&contact, &contact.direct_chat_id, &envelope.message_id)
                {
                    events.warn(format!("could not ACK Noise handshake 3: {error}"));
                }
                events.warn("Noise_XX session established");
            }
            _ => {
                return Err(RelayError::protocol("unknown Noise handshake step"));
            }
        }
        let _ = packet;
        Ok(events)
    }

    fn reencrypt_pending_direct_texts(&self, contact: &Contact) -> Result<()> {
        let pending = self.db.pending_text_outbox_for_peer(&contact.user_id)?;
        for (old_packet_id, message_id) in pending {
            let Some(msg) = self.db.get_message(&message_id)? else {
                continue;
            };
            if !msg.is_outgoing
                || msg.status == MessageStatus::Delivered
                || msg.kind != MessageKind::Text
            {
                continue;
            }
            self.db.delete_outbox_packet(&old_packet_id)?;
            self.pending_frames
                .lock()
                .retain(|item| item.stored.packet_id != old_packet_id);
            let new_packet_id = self.queue_direct_envelope(
                contact,
                &msg.chat_id,
                &msg.id,
                msg.timestamp_ms,
                WireKind::Text,
                EnvelopeBody::Text {
                    text: msg.text,
                    reply_to: msg.reply_to_id,
                },
                7,
                false,
            )?;
            self.db
                .set_message_packet_id(&msg.id, &hex::encode(new_packet_id))?;
        }
        Ok(())
    }

    fn enqueue_noise_message(
        &self,
        me: &Identity,
        contact: &Contact,
        peer_id: &str,
        step: u8,
        data: Vec<u8>,
    ) -> Result<()> {
        let _ = peer_id;
        let packet = self.build_direct_packet(
            me,
            contact,
            Envelope {
                version: PROTOCOL_VERSION,
                sender_id: me.user_id(),
                sender_name: me.nickname.clone(),
                message_id: format!("noise:{}:{step}", uuid::Uuid::new_v4()),
                chat_id: contact.direct_chat_id.clone(),
                timestamp_ms: now_ms(),
                body: EnvelopeBody::Noise { step, data },
            },
            WireKind::NoiseHandshake,
            7,
            true,
        )?;
        let bytes = packet.encode()?;
        self.db.enqueue_packet(
            &packet.header.packet_id,
            &contact.user_id,
            &bytes,
            WireKind::NoiseHandshake.as_str(),
            OUTBOX_PRIORITY_ACK,
            None,
        )?;
        Ok(())
    }
}

enum HandshakeStateHolder {
    Initiator(HandshakeState),
    Responder(HandshakeState),
}

struct PendingHandshake {
    state: HandshakeStateHolder,
}

fn validate_manifest(manifest: &MediaManifest) -> Result<()> {
    if manifest.media_id.is_empty() || manifest.media_id.len() > 80 {
        return Err(RelayError::protocol("media id is malformed"));
    }
    if manifest.file_name.is_empty() || manifest.file_name.len() > 200 {
        return Err(RelayError::protocol("media file name is malformed"));
    }
    if manifest.total_chunks == 0
        || manifest.total_chunks > MAX_CHUNK_COUNT
        || manifest.chunk_size < 1024
        || manifest.chunk_size > 65_536
        || manifest.size_bytes == 0
        || manifest.size_bytes > MAX_MEDIA_BYTES
    {
        return Err(RelayError::protocol("media manifest geometry is invalid"));
    }
    if manifest.sha256_hex.len() != 64 || hex::decode(&manifest.sha256_hex).is_err() {
        return Err(RelayError::protocol("media manifest hash is invalid"));
    }
    let expected_chunks = manifest.size_bytes.div_ceil(manifest.chunk_size as u64) as u32;
    if expected_chunks != manifest.total_chunks {
        return Err(RelayError::protocol(
            "media manifest chunk count is inconsistent",
        ));
    }
    Ok(())
}

fn safe_file_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("media.bin");
    let cleaned: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let cleaned = cleaned.trim_matches(['.', ' ']).to_string();
    if cleaned.is_empty() {
        "media.bin".to_string()
    } else {
        cleaned.chars().take(96).collect()
    }
}

fn mime_for(media_type: MediaType, file_name: &str) -> &'static str {
    let lower = file_name.to_ascii_lowercase();
    if lower.ends_with(".m4a") || lower.ends_with(".aac") {
        return "audio/mp4";
    }
    if lower.ends_with(".opus") || lower.ends_with(".ogg") {
        return "audio/ogg";
    }
    if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        return "image/jpeg";
    }
    if lower.ends_with(".png") {
        return "image/png";
    }
    if lower.ends_with(".webp") {
        return "image/webp";
    }
    media_type.mime_hint()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    fn test_kek_for(db_path: &str) -> Vec<u8> {
        blake3::hash(format!("relay-test-kek:{db_path}").as_bytes())
            .as_bytes()
            .to_vec()
    }

    fn open_test_paths(db: String, media: String) -> Arc<RelayEngine> {
        let kek = test_kek_for(&db);
        RelayEngine::new(db, media, kek).unwrap()
    }

    fn open_test_engine(dir: &TempDir) -> Arc<RelayEngine> {
        open_test_paths(
            dir.path().join("relay.sqlite").to_string_lossy().into_owned(),
            dir.path().join("media").to_string_lossy().into_owned(),
        )
    }

    fn engine_pair() -> (Arc<RelayEngine>, Arc<RelayEngine>, TempDir, TempDir) {
        let alice_dir = tempfile::tempdir().unwrap();
        let bob_dir = tempfile::tempdir().unwrap();
        let alice = open_test_engine(&alice_dir);
        let bob = open_test_engine(&bob_dir);
        alice.init_identity("Alice".into()).unwrap();
        bob.init_identity("Bob".into()).unwrap();
        (alice, bob, alice_dir, bob_dir)
    }

    fn flush(from: &Arc<RelayEngine>, to: &Arc<RelayEngine>) -> usize {
        let mut sent = 0;
        loop {
            let frames = from.pop_outbound_packets(4096, 512).unwrap();
            if frames.is_empty() {
                break;
            }
            for frame in frames {
                let events = to
                    .on_bytes_received("simulated-link".into(), frame.bytes)
                    .unwrap();
                for warning in &events.warnings {
                    eprintln!("transport warning: {warning}");
                }
                sent += 1;
            }
        }
        sent
    }

    fn exchange(a: &Arc<RelayEngine>, b: &Arc<RelayEngine>) {
        for _ in 0..64 {
            let forward = flush(a, b);
            let backward = flush(b, a);
            if forward == 0 && backward == 0 {
                break;
            }
        }
    }

    #[test]
    fn text_delivery_goes_through_noise_and_ack() {
        let (alice, bob, _alice_dir, _bob_dir) = engine_pair();
        let bob_info = bob.get_identity().unwrap().unwrap();
        let contact = alice
            .add_contact_from_qr(bob.qr_payload().unwrap())
            .unwrap();
        assert_eq!(contact.nickname, "Bob");
        exchange(&alice, &bob);
        assert_eq!(alice.get_stats().unwrap().active_sessions, 1);
        assert_eq!(bob.get_stats().unwrap().active_sessions, 1);

        let sent = alice
            .send_text_message(
                contact.direct_chat_id.clone(),
                "привет из эфира".into(),
                None,
            )
            .unwrap();
        assert_eq!(sent.status, MessageStatus::Queued);
        exchange(&alice, &bob);

        let bob_chats = bob.list_chats().unwrap();
        assert!(
            bob_chats
                .iter()
                .any(|chat| chat.id == contact.direct_chat_id && chat.title == "Alice"),
            "a direct chat must appear on the scanned side as soon as the first message arrives"
        );

        let bob_messages = bob
            .get_messages(contact.direct_chat_id.clone(), 50, None)
            .unwrap();
        let incoming = bob_messages
            .iter()
            .find(|message| message.text == "привет из эфира")
            .expect("Bob must receive the text message");
        assert_eq!(
            incoming.sender_id,
            alice.get_identity().unwrap().unwrap().user_id
        );
        assert!(!incoming.is_outgoing);

        let alice_messages = alice
            .get_messages(contact.direct_chat_id.clone(), 50, None)
            .unwrap();
        assert_eq!(alice_messages[0].status, MessageStatus::Delivered);
        assert!(alice_messages[0].delivered_at_ms.is_some());
        let _ = bob_info;
    }

    #[test]
    fn broadcast_reaches_nearby_without_contact() {
        let (alice, bob, _alice_dir, _bob_dir) = engine_pair();
        alice
            .send_text_message(BROADCAST_CHAT_ID.into(), "всем привет".into(), None)
            .unwrap();
        exchange(&alice, &bob);
        let nearby = bob
            .get_messages(BROADCAST_CHAT_ID.into(), 50, None)
            .unwrap();
        assert!(
            nearby
                .iter()
                .any(|message| message.text == "всем привет"
                    && message.kind == MessageKind::Broadcast)
        );
    }

    #[test]
    fn media_chunks_reassemble_and_verify_hash() {
        let (alice, bob, _alice_dir, _bob_dir) = engine_pair();
        let contact = alice
            .add_contact_from_qr(bob.qr_payload().unwrap())
            .unwrap();
        exchange(&alice, &bob);

        let work = tempfile::tempdir().unwrap();
        let original = work.path().join("photo.webp");
        let payload: Vec<u8> = (0..12_345u32)
            .map(|n| (n.wrapping_mul(31) % 251) as u8)
            .collect();
        std::fs::write(&original, &payload).unwrap();

        alice
            .send_media_message(
                contact.direct_chat_id.clone(),
                original.to_string_lossy().into_owned(),
                MediaType::Image,
            )
            .unwrap();
        exchange(&alice, &bob);

        let messages = bob
            .get_messages(contact.direct_chat_id.clone(), 50, None)
            .unwrap();
        let media_message = messages
            .iter()
            .find(|message| message.media.is_some())
            .expect("Bob must receive the media manifest");
        let media = media_message.media.as_ref().unwrap();
        assert!(media.complete, "media must be fully assembled");
        assert_eq!(media.size_bytes, payload.len() as u64);
        assert_eq!(media.received_chunks, media.total_chunks);
        let received = std::fs::read(media.file_path.as_ref().unwrap()).unwrap();
        assert_eq!(received, payload);
    }

    #[test]
    fn relay_node_forwards_without_reading() {
        let (alice, bob, _a, _b) = engine_pair();
        let carol_dir = tempfile::tempdir().unwrap();
        let carol = open_test_engine(&carol_dir);
        carol.init_identity("Carol".into()).unwrap();
        let contact = alice
            .add_contact_from_qr(bob.qr_payload().unwrap())
            .unwrap();
        exchange(&alice, &bob);

        let frames = {
            alice
                .send_text_message(contact.direct_chat_id.clone(), "через Кэрол".into(), None)
                .unwrap();
            alice.pop_outbound_packets(4096, 512).unwrap()
        };
        for frame in frames {
            carol
                .on_bytes_received("link-carol".into(), frame.bytes)
                .unwrap();
        }
        assert!(carol
            .get_messages(contact.direct_chat_id.clone(), 10, None)
            .unwrap()
            .is_empty());
        let forwarded = flush(&carol, &bob);
        assert!(forwarded > 0);
        let messages = bob.get_messages(contact.direct_chat_id, 50, None).unwrap();
        assert!(messages.iter().any(|m| m.text == "через Кэрол"));
    }

    #[test]
    fn qr_group_create_export_join_and_encrypted_delivery() {
        let (alice, bob, _alice_dir, _bob_dir) = engine_pair();
        let group = alice.create_group("Экипаж #1".into()).unwrap();
        assert_eq!(group.group_id.len(), 32);
        assert_eq!(group.group_key.len(), 32);
        assert_eq!(group.name, "Экипаж #1");

        let qr = alice.export_group_qr(group.group_id.clone()).unwrap();
        assert!(qr.starts_with("relay://group?id="));

        // Bob joins purely from QR without ever adding Alice as a direct contact.
        let joined = bob.join_group_from_qr(qr).unwrap();
        assert_eq!(joined.group_id, group.group_id);
        assert_eq!(joined.group_key, group.group_key);
        assert_eq!(joined.name, "Экипаж #1");

        // Bob's join presence reaches Alice, updating nearby_member_count.
        exchange(&alice, &bob);
        let alice_group = alice
            .list_chats()
            .unwrap()
            .into_iter()
            .find(|c| c.id == group.group_id)
            .expect("Alice has group");
        assert_eq!(alice_group.kind, ChatKind::Group);
        assert_eq!(alice_group.nearby_member_count, 1);

        let sent = alice
            .send_text_message(group.group_id.clone(), "групповой ключ работает".into(), None)
            .unwrap();
        exchange(&alice, &bob);

        let bob_messages = bob.get_messages(group.group_id.clone(), 50, None).unwrap();
        let incoming = bob_messages
            .iter()
            .find(|m| m.text == "групповой ключ работает")
            .expect("Bob receives encrypted group text");
        assert_eq!(incoming.sender_name, "Alice");
        assert_eq!(incoming.sender_id, alice.get_identity().unwrap().unwrap().user_id);

        // Bob replies with reply_to_id.
        bob.send_text_message(
            group.group_id.clone(),
            "принято!".into(),
            Some(sent.id.clone()),
        )
        .unwrap();
        exchange(&alice, &bob);
        let alice_messages = alice.get_messages(group.group_id.clone(), 50, None).unwrap();
        let reply = alice_messages
            .iter()
            .find(|m| m.text == "принято!")
            .expect("Alice receives reply");
        assert_eq!(reply.reply_to_id.as_deref(), Some(sent.id.as_str()));
        assert_eq!(reply.sender_name, "Bob");
    }

    #[test]
    fn qr_group_transit_node_relays_without_reading_or_learning_members() {
        let (alice, bob, _a, _b) = engine_pair();
        let carol_dir = tempfile::tempdir().unwrap();
        let carol = open_test_engine(&carol_dir);
        carol.init_identity("Carol".into()).unwrap();

        let group = alice.create_group("Тайный чат".into()).unwrap();
        let qr = alice.export_group_qr(group.group_id.clone()).unwrap();
        bob.join_group_from_qr(qr).unwrap();
        // Drain Bob's initial presence before testing transit.
        let _ = bob.pop_outbound_packets(4096, 64).unwrap();

        alice
            .send_text_message(group.group_id.clone(), "секрет через Кэрол".into(), None)
            .unwrap();
        let frames = alice.pop_outbound_packets(4096, 512).unwrap();
        for frame in frames {
            let events = carol.on_bytes_received("link".into(), frame.bytes).unwrap();
            assert!(events.messages.is_empty());
        }
        // Carol does not have the group or any messages in it.
        assert!(carol
            .list_chats()
            .unwrap()
            .iter()
            .all(|c| c.id != group.group_id));
        assert!(carol
            .get_messages(group.group_id.clone(), 20, None)
            .unwrap()
            .is_empty());
        assert!(carol.get_stats().unwrap().relay_pool_packets >= 1);

        // Carol forwards to Bob.
        let forwarded = flush(&carol, &bob);
        assert!(forwarded > 0);
        let bob_messages = bob.get_messages(group.group_id, 50, None).unwrap();
        assert!(bob_messages.iter().any(|m| m.text == "секрет через Кэрол"));
    }

    #[test]
    fn qr_group_media_chunks_reassemble_without_contacts() {
        let (alice, bob, _a, _b) = engine_pair();
        let group = alice.create_group("Медиа группа".into()).unwrap();
        let qr = alice.export_group_qr(group.group_id.clone()).unwrap();
        bob.join_group_from_qr(qr).unwrap();
        exchange(&alice, &bob);

        let work = tempfile::tempdir().unwrap();
        let original = work.path().join("voice.m4a");
        let payload: Vec<u8> = (0..9_500u32).map(|n| ((n * 17) % 253) as u8).collect();
        std::fs::write(&original, &payload).unwrap();

        alice
            .send_media_message(
                group.group_id.clone(),
                original.to_string_lossy().into_owned(),
                MediaType::Voice,
            )
            .unwrap();
        exchange(&alice, &bob);

        let bob_msgs = bob.get_messages(group.group_id, 50, None).unwrap();
        let media_msg = bob_msgs
            .iter()
            .find(|m| m.media.is_some())
            .expect("Bob must receive group voice message");
        let media = media_msg.media.as_ref().unwrap();
        assert!(media.complete);
        assert_eq!(media.media_type, MediaType::Voice);
        assert_eq!(std::fs::read(media.file_path.as_ref().unwrap()).unwrap(), payload);
    }

    #[test]
    fn qr_group_rejects_forged_inner_signature() {
        let (alice, bob, _a, _b) = engine_pair();
        let group = alice.create_group("Защита".into()).unwrap();
        let qr = alice.export_group_qr(group.group_id.clone()).unwrap();
        bob.join_group_from_qr(qr).unwrap();

        // Forge a packet where outer packet signature is by Alice, but inner
        // GroupMessageEnvelope claims a tampered sender_pubkey or invalid inner signature.
        let me = alice.require_identity().unwrap();
        let group_id_bytes = decode_group_id_hex(&group.group_id).unwrap();
        let key: [u8; 32] = group.group_key.try_into().unwrap();
        let env = GroupMessageEnvelope {
            version: PROTOCOL_VERSION,
            group_id: group.group_id.clone(),
            message_id: new_message_id(),
            sender_pubkey: me.ed25519_public(),
            sender_nickname: "Alice".into(),
            timestamp_ms: now_ms(),
            reply_to_id: None,
            content: GroupMessageContent::Text {
                text: "подделка".into(),
            },
            signature: [0x55; 64],
        };
        let plaintext = env.encode().unwrap();
        let nonce = crypto::random_nonce();
        let header = PacketHeader {
            version: PROTOCOL_VERSION,
            kind: WireKind::GroupMessage,
            packet_id: new_packet_id(),
            sender_id: me.user_id(),
            sender_ed25519: me.ed25519_public(),
            sender_x25519: me.x25519_public(),
            ephemeral_x25519: [0u8; 32],
            recipient_tag: group_id_bytes,
            created_at_ms: now_ms(),
            expires_at_ms: now_ms() + RELAY_RETENTION_MS,
            crypto: CryptoMode::GroupKey,
            nonce,
            payload_len: (plaintext.len() + 16) as u32,
        };
        let aad = bincode::serialize(&header).unwrap();
        let ciphertext = crypto::aead_encrypt(&key, &nonce, &aad, &plaintext).unwrap();
        let mut packet = me
            .with_signing_key(|sk| crypto::sign_packet(header, ciphertext, sk))
            .unwrap();
        packet.ttl = 5;
        crypto::mine_pow(&mut packet, alice.pow_difficulty.load(Ordering::Relaxed));

        let events = bob.on_bytes_received("ble".into(), packet.encode().unwrap()).unwrap();
        assert!(!events.warnings.is_empty());
        assert!(bob
            .get_messages(group.group_id, 20, None)
            .unwrap()
            .iter()
            .all(|m| m.text != "подделка"));
    }

    #[test]
    fn fragments_survive_a_tiny_ble_mtu() {
        let (alice, bob, _alice_dir, _bob_dir) = engine_pair();
        let contact = alice
            .add_contact_from_qr(bob.qr_payload().unwrap())
            .unwrap();
        for _ in 0..64 {
            let forward = {
                let mut n = 0;
                loop {
                    let frames = alice.pop_outbound_packets(64, 512).unwrap();
                    if frames.is_empty() {
                        break;
                    }
                    for frame in frames {
                        bob.on_bytes_received("ble".into(), frame.bytes).unwrap();
                        n += 1;
                    }
                }
                n
            };
            let backward = {
                let mut n = 0;
                loop {
                    let frames = bob.pop_outbound_packets(64, 512).unwrap();
                    if frames.is_empty() {
                        break;
                    }
                    for frame in frames {
                        alice.on_bytes_received("ble".into(), frame.bytes).unwrap();
                        n += 1;
                    }
                }
                n
            };
            if forward == 0 && backward == 0 {
                break;
            }
        }
        alice
            .send_text_message(contact.direct_chat_id.clone(), "мтu 64".into(), None)
            .unwrap();
        for _ in 0..64 {
            let f = alice.pop_outbound_packets(64, 512).unwrap();
            if f.is_empty()
                && bob
                    .get_messages(contact.direct_chat_id.clone(), 20, None)
                    .unwrap()
                    .iter()
                    .any(|m| m.text == "мтu 64")
            {
                break;
            }
            for frame in f {
                bob.on_bytes_received("ble".into(), frame.bytes).unwrap();
            }
            let b = bob.pop_outbound_packets(64, 512).unwrap();
            for frame in b {
                alice.on_bytes_received("ble".into(), frame.bytes).unwrap();
            }
        }
        let messages = bob.get_messages(contact.direct_chat_id, 50, None).unwrap();
        assert!(messages.iter().any(|m| m.text == "мтu 64"));
    }

    #[test]
    fn broadcast_is_relayed_for_two_hops() {
        let (alice, bob, _alice_dir, _bob_dir) = engine_pair();
        let carol_dir = tempfile::tempdir().unwrap();
        let carol = open_test_engine(&carol_dir);
        carol.init_identity("Carol".into()).unwrap();
        alice
            .send_text_message(BROADCAST_CHAT_ID.into(), "два прыжка".into(), None)
            .unwrap();
        // Alice -> Bob.
        exchange(&alice, &bob);
        assert!(bob
            .get_messages(BROADCAST_CHAT_ID.into(), 20, None)
            .unwrap()
            .iter()
            .any(|m| m.text == "два прыжка"));
        // Bob's store-carry-forward queue must reach Carol when a new link
        // opens.
        bob.on_link_up("carol-link".into()).unwrap();
        exchange(&bob, &carol);
        assert!(carol
            .get_messages(BROADCAST_CHAT_ID.into(), 20, None)
            .unwrap()
            .iter()
            .any(|m| m.text == "два прыжка"));
    }

    #[test]
    fn nearby_chat_is_visible_before_keys_exist() {
        let dir = tempfile::tempdir().unwrap();
        let engine = open_test_engine(&dir);
        assert!(engine.get_identity().unwrap().is_none());
        let chats = engine.list_chats().unwrap();
        assert!(chats.iter().any(|chat| chat.id == BROADCAST_CHAT_ID));
    }

    #[test]
    fn identity_survives_reopen() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir
            .path()
            .join("relay.sqlite")
            .to_string_lossy()
            .into_owned();
        let media = dir.path().join("media").to_string_lossy().into_owned();
        let first = open_test_paths(db.clone(), media.clone());
        let info = first.init_identity("Mira".into()).unwrap();
        drop(first);
        let second = open_test_paths(db, media);
        let restored = second.get_identity().unwrap().unwrap();
        assert_eq!(restored.user_id, info.user_id);
        assert_eq!(restored.nickname, "Mira");
    }

    #[test]
    fn packets_survive_offline_clock_skew() {
        let (alice, bob, _alice_dir, _bob_dir) = engine_pair();
        let me = alice.require_identity().unwrap();
        let future_ms = now_ms() + 15 * 60 * 1000;
        let envelope = Envelope {
            version: PROTOCOL_VERSION,
            sender_id: me.user_id(),
            sender_name: me.nickname.clone(),
            message_id: new_message_id(),
            chat_id: BROADCAST_CHAT_ID.to_string(),
            timestamp_ms: future_ms,
            body: EnvelopeBody::Broadcast {
                text: "часы спешат на 15 минут".into(),
                reply_to: None,
            },
        };
        let plaintext = crypto::pad_iso7816_4(&envelope.encode().unwrap(), 0).unwrap();
        let header = PacketHeader {
            version: PROTOCOL_VERSION,
            kind: WireKind::Broadcast,
            packet_id: new_packet_id(),
            sender_id: me.user_id(),
            sender_ed25519: me.ed25519_public(),
            sender_x25519: me.x25519_public(),
            ephemeral_x25519: crypto::secure_random::<32>(),
            recipient_tag: BROADCAST_TAG,
            created_at_ms: future_ms,
            expires_at_ms: future_ms + 24 * 60 * 60 * 1000,
            crypto: CryptoMode::SignedCleartext,
            nonce: [0u8; 12],
            payload_len: plaintext.len() as u32,
        };
        let mut packet = me
            .with_signing_key(|sk| crypto::sign_packet(header, plaintext.to_vec(), sk))
            .unwrap();
        packet.ttl = 2;
        crypto::mine_pow(&mut packet, alice.pow_difficulty.load(Ordering::Relaxed));
        let wire = packet.encode().unwrap();

        let events = bob.on_bytes_received("ble".into(), wire).unwrap();
        assert!(events.warnings.is_empty(), "unexpected warnings: {:?}", events.warnings);
        let nearby = bob
            .get_messages(BROADCAST_CHAT_ID.into(), 50, None)
            .unwrap();
        assert!(nearby.iter().any(|m| m.text == "часы спешат на 15 минут"));
    }

    #[test]
    fn simultaneous_qr_scan_converges_noise_handshake() {
        let (alice, bob, _alice_dir, _bob_dir) = engine_pair();
        let bob_contact = alice
            .add_contact_from_qr(bob.qr_payload().unwrap())
            .unwrap();
        let alice_contact = bob
            .add_contact_from_qr(alice.qr_payload().unwrap())
            .unwrap();
        exchange(&alice, &bob);
        assert_eq!(alice.get_stats().unwrap().active_sessions, 1);
        assert_eq!(bob.get_stats().unwrap().active_sessions, 1);

        alice
            .send_text_message(bob_contact.direct_chat_id.clone(), "от Алисы".into(), None)
            .unwrap();
        bob.send_text_message(alice_contact.direct_chat_id.clone(), "от Боба".into(), None)
            .unwrap();
        exchange(&alice, &bob);

        let bob_msgs = bob
            .get_messages(alice_contact.direct_chat_id.clone(), 50, None)
            .unwrap();
        let alice_msgs = alice
            .get_messages(bob_contact.direct_chat_id.clone(), 50, None)
            .unwrap();
        assert!(bob_msgs.iter().any(|m| m.text == "от Алисы"));
        assert!(alice_msgs.iter().any(|m| m.text == "от Боба"));
    }

    #[test]
    fn noise_session_recovers_after_peer_restart() {
        let (alice, bob, _alice_dir, bob_dir) = engine_pair();
        let contact = alice
            .add_contact_from_qr(bob.qr_payload().unwrap())
            .unwrap();
        exchange(&alice, &bob);
        assert_eq!(alice.get_stats().unwrap().active_sessions, 1);
        assert_eq!(bob.get_stats().unwrap().active_sessions, 1);

        // Simulate Bob restarting the app and losing in-memory Noise sessions.
        drop(bob);
        let bob = open_test_engine(&bob_dir);
        assert_eq!(bob.get_stats().unwrap().active_sessions, 0);

        // Alice still has her old Noise session; her first packet triggers
        // automatic Noise recovery on Bob.
        alice
            .send_text_message(contact.direct_chat_id.clone(), "первое".into(), None)
            .unwrap();
        exchange(&alice, &bob);
        assert_eq!(alice.get_stats().unwrap().active_sessions, 1);
        assert_eq!(bob.get_stats().unwrap().active_sessions, 1);

        // Subsequent direct messages flow seamlessly in both directions, and the
        // pre-recovery message queued during restart is also re-encrypted and delivered.
        alice
            .send_text_message(contact.direct_chat_id.clone(), "после рестарта".into(), None)
            .unwrap();
        exchange(&alice, &bob);
        let bob_msgs = bob
            .get_messages(contact.direct_chat_id, 50, None)
            .unwrap();
        assert!(bob_msgs.iter().any(|m| m.text == "первое"));
        assert!(bob_msgs.iter().any(|m| m.text == "после рестарта"));
    }

    #[test]
    fn ack_and_broadcast_do_not_clog_outbox_forever() {
        let (alice, bob, _alice_dir, _bob_dir) = engine_pair();
        let contact = alice
            .add_contact_from_qr(bob.qr_payload().unwrap())
            .unwrap();
        exchange(&alice, &bob);
        alice
            .send_text_message(BROADCAST_CHAT_ID.into(), "эфир".into(), None)
            .unwrap();
        alice
            .send_text_message(contact.direct_chat_id.clone(), "личное".into(), None)
            .unwrap();
        exchange(&alice, &bob);
        // Simulate a retry cycle 31s later for any remaining broadcast attempt.
        let _ = alice.pop_outbound_packets(4096, 64).unwrap();
        let alice_stats = alice.get_stats().unwrap();
        let bob_stats = bob.get_stats().unwrap();
        assert_eq!(bob_stats.outbox_packets, 0);
        assert!(alice_stats.outbox_packets <= 1);
    }

    #[test]
    fn qr_group_delete_allowed_only_for_creator() {
        let (alice, bob, _a, _b) = engine_pair();
        let group = alice.create_group("Только создатель".into()).unwrap();
        let qr = alice.export_group_qr(group.group_id.clone()).unwrap();
        bob.join_group_from_qr(qr).unwrap();
        exchange(&alice, &bob);

        let alice_summary = alice
            .list_chats()
            .unwrap()
            .into_iter()
            .find(|c| c.id == group.group_id)
            .unwrap();
        let bob_summary = bob
            .list_chats()
            .unwrap()
            .into_iter()
            .find(|c| c.id == group.group_id)
            .unwrap();
        assert!(alice_summary.can_delete);
        assert!(!bob_summary.can_delete);

        // Non-creator cannot delete the group.
        assert!(bob.delete_chat(group.group_id.clone(), false).is_err());
        assert!(bob.delete_chat(group.group_id.clone(), true).is_err());
        assert!(bob
            .list_chats()
            .unwrap()
            .iter()
            .any(|c| c.id == group.group_id));

        // Creator deletes the group for everyone.
        alice.delete_chat(group.group_id.clone(), true).unwrap();
        assert!(alice
            .list_chats()
            .unwrap()
            .iter()
            .all(|c| c.id != group.group_id));

        exchange(&alice, &bob);
        assert!(bob
            .list_chats()
            .unwrap()
            .iter()
            .all(|c| c.id != group.group_id));
    }

    #[test]
    fn direct_chat_delete_for_self_and_for_both() {
        let (alice, bob, _a, _b) = engine_pair();
        let bob_contact = alice
            .add_contact_from_qr(bob.qr_payload().unwrap())
            .unwrap();
        exchange(&alice, &bob);
        let chat_id = bob_contact.direct_chat_id;

        alice
            .send_text_message(chat_id.clone(), "сообщение 1".into(), None)
            .unwrap();
        exchange(&alice, &bob);

        // Bob deletes only for himself.
        bob.delete_chat(chat_id.clone(), false).unwrap();
        assert!(bob.list_chats().unwrap().iter().all(|c| c.id != chat_id));
        assert!(alice.list_chats().unwrap().iter().any(|c| c.id == chat_id));

        // Alice sends another message, which recreates the direct chat on Bob.
        alice
            .send_text_message(chat_id.clone(), "сообщение 2".into(), None)
            .unwrap();
        exchange(&alice, &bob);
        assert!(bob.list_chats().unwrap().iter().any(|c| c.id == chat_id));

        // Bob deletes for both participants.
        bob.delete_chat(chat_id.clone(), true).unwrap();
        assert!(bob.list_chats().unwrap().iter().all(|c| c.id != chat_id));
        exchange(&bob, &alice);
        assert!(alice.list_chats().unwrap().iter().all(|c| c.id != chat_id));
    }

    #[test]
    fn qr_group_any_member_can_leave_and_zero_members_auto_deletes() {
        let (alice, bob, _a, _b) = engine_pair();
        let group = alice.create_group("Отряд".into()).unwrap();
        let qr = alice.export_group_qr(group.group_id.clone()).unwrap();
        bob.join_group_from_qr(qr).unwrap();
        exchange(&alice, &bob);

        // Bob (regular member) leaves the group.
        bob.leave_group(group.group_id.clone()).unwrap();
        assert!(bob
            .list_chats()
            .unwrap()
            .iter()
            .all(|c| c.id != group.group_id));

        // Alice receives Bob's leave notification; group still exists for Alice.
        exchange(&bob, &alice);
        let alice_msgs = alice.get_messages(group.group_id.clone(), 50, None).unwrap();
        assert!(alice_msgs
            .iter()
            .any(|m| m.kind == MessageKind::System && m.text.contains("Bob")));
        let alice_group = alice
            .list_chats()
            .unwrap()
            .into_iter()
            .find(|c| c.id == group.group_id)
            .unwrap();
        assert_eq!(alice_group.member_count, 1);

        // Alice (creator) also leaves -> now 0 members remain -> group is deleted everywhere.
        alice.leave_group(group.group_id.clone()).unwrap();
        assert!(alice
            .list_chats()
            .unwrap()
            .iter()
            .all(|c| c.id != group.group_id));

        // Also verify automatic deletion when chat_members drops to 0 on a node.
        let (carol_a, carol_b, _ca, _cb) = engine_pair();
        let g2 = carol_a.create_group("Пустая".into()).unwrap();
        let qr2 = carol_a.export_group_qr(g2.group_id.clone()).unwrap();
        carol_b.join_group_from_qr(qr2).unwrap();
        exchange(&carol_a, &carol_b);
        // Simulate carol_b's local membership row removed while carol_a leaves.
        let _ = carol_b
            .db
            .remove_group_member(&g2.group_id, &carol_b.require_identity().unwrap().user_id())
            .unwrap();
        carol_a.leave_group(g2.group_id.clone()).unwrap();
        exchange(&carol_a, &carol_b);
        assert!(carol_b
            .list_chats()
            .unwrap()
            .iter()
            .all(|c| c.id != g2.group_id));
    }

    #[test]
    fn sqlite_keys_are_encrypted_with_kek_and_session_can_seal() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join("relay.sqlite");
        let engine = open_test_engine(&dir);
        engine.init_identity("Vault".into()).unwrap();
        let me = engine.require_identity().unwrap();
        let ed_sec = me.secret_ed25519().unwrap();
        let x_sec = me.secret_x25519().unwrap();
        drop(me);

        // Raw secret keys must NEVER appear in plaintext inside the SQLite file.
        let sqlite_bytes = std::fs::read(&db_path).unwrap();
        assert!(!sqlite_bytes.windows(32).any(|w| w == *ed_sec));
        assert!(!sqlite_bytes.windows(32).any(|w| w == *x_sec));

        // Wrong KEK cannot open the database.
        let wrong_kek = vec![0x99u8; 32];
        assert!(RelayEngine::new(
            db_path.to_string_lossy().into_owned(),
            dir.path().join("media").to_string_lossy().into_owned(),
            wrong_kek,
        )
        .is_err());

        // Sealing wipes session identity; unlocking restores it.
        engine.seal_session();
        assert!(engine.get_identity().unwrap().is_none());
        let right_kek = test_kek_for(&db_path.to_string_lossy());
        engine.unlock_session(right_kek).unwrap();
        assert_eq!(engine.get_identity().unwrap().unwrap().nickname, "Vault");
    }

    #[test]
    fn key_rotation_cross_signing_preserves_trust_and_continues_chat() {
        let (alice, bob, _a, _b) = engine_pair();
        let bob_contact = alice
            .add_contact_from_qr(bob.qr_payload().unwrap())
            .unwrap();
        let alice_contact = bob
            .add_contact_from_qr(alice.qr_payload().unwrap())
            .unwrap();
        assert!(alice_contact.verified);
        exchange(&alice, &bob);
        alice
            .send_text_message(bob_contact.direct_chat_id.clone(), "до ротации".into(), None)
            .unwrap();
        exchange(&alice, &bob);

        let old_alice_id = alice.get_identity().unwrap().unwrap().user_id;
        // One-tap fast rotation!
        let rotated = alice.rotate_identity(None).unwrap();
        assert_ne!(rotated.user_id, old_alice_id);
        assert_eq!(rotated.rotation_seq, 1);

        // Deliver KeyRotationCert to Bob.
        exchange(&alice, &bob);
        let bob_contacts = bob.list_contacts().unwrap();
        let alice_on_bob = bob_contacts
            .iter()
            .find(|c| c.user_id == rotated.user_id)
            .expect("Bob must seamlessly update Alice's key via Cross-Signing");
        assert!(alice_on_bob.verified, "trust must be preserved without losing verified status");
        assert!(!alice_on_bob.key_changed_warning);

        let bob_msgs = bob
            .get_messages(alice_on_bob.direct_chat_id.clone(), 50, None)
            .unwrap();
        assert!(bob_msgs.iter().any(|m| m.text == "до ротации"));
        assert!(bob_msgs
            .iter()
            .any(|m| m.kind == MessageKind::System && m.text.contains("Cross-Signing")));

        // Subsequent message with new key works seamlessly.
        alice
            .send_text_message(
                alice
                    .list_contacts()
                    .unwrap()
                    .into_iter()
                    .find(|c| c.nickname == "Bob")
                    .unwrap()
                    .direct_chat_id,
                "после ротации".into(),
                None,
            )
            .unwrap();
        exchange(&alice, &bob);
        let bob_msgs_after = bob
            .get_messages(alice_on_bob.direct_chat_id.clone(), 50, None)
            .unwrap();
        assert!(bob_msgs_after.iter().any(|m| m.text == "после ротации"));
    }

    #[test]
    fn emergency_revocation_and_manual_qr_reverification() {
        let (alice, bob, _a, _b) = engine_pair();
        let contact_on_alice = alice
            .add_contact_from_qr(bob.qr_payload().unwrap())
            .unwrap();
        let contact_on_bob = bob
            .add_contact_from_qr(alice.qr_payload().unwrap())
            .unwrap();
        assert!(contact_on_bob.verified);
        exchange(&alice, &bob);

        // Alice saved her offline Revocation Key at profile creation.
        let revoke_bundle = alice.export_revocation_key().unwrap();
        // Device stolen -> Alice revokes with offline bundle on a new identity.
        let new_alice = alice
            .revoke_identity_with_key(revoke_bundle, "Телефон украден".into())
            .unwrap();
        assert_ne!(new_alice.user_id, contact_on_bob.user_id);
        let _ = contact_on_alice;

        exchange(&alice, &bob);
        let bob_contacts = bob.list_contacts().unwrap();
        let flagged = bob_contacts
            .iter()
            .find(|c| c.user_id == new_alice.user_id)
            .expect("Bob must see replacement key flagged as revoked/unverified");
        assert!(!flagged.verified);
        assert!(flagged.key_changed_warning);
        assert!(flagged.revoked);

        // Inspecting new QR warns about revoked key.
        let inspection = bob.inspect_qr_payload(alice.qr_payload().unwrap()).unwrap();
        assert_eq!(inspection.status, QrContactStatus::KeyRevoked);

        // Manual QR re-verification clears warning and restores trust.
        let verified = bob
            .verify_contact_qr(flagged.user_id.clone(), alice.qr_payload().unwrap(), true)
            .unwrap();
        assert!(verified.verified);
        assert!(!verified.key_changed_warning);
        assert!(!verified.revoked);
    }

    #[test]
    fn group_hash_ratchet_forward_secrecy_and_out_of_order_delivery() {
        let (alice, bob, _a, _b) = engine_pair();
        let group = alice.create_group("Храповик".into()).unwrap();
        let qr = alice.export_group_qr(group.group_id.clone()).unwrap();
        bob.join_group_from_qr(qr).unwrap();
        exchange(&alice, &bob);

        // Deliver msg-0 first so Bob initializes Alice's receiving chain at index 1.
        alice
            .send_text_message(group.group_id.clone(), "msg-0".into(), None)
            .unwrap();
        let frames_0 = alice.pop_outbound_packets(65536, 64).unwrap();
        let (_, raw_pkt_0) = decode_frame(&frames_0[0].bytes).unwrap();
        let pkt_0 = MeshPacket::decode(raw_pkt_0).unwrap();
        for f in frames_0 {
            bob.on_bytes_received("ble".into(), f.bytes).unwrap();
        }

        // Now send msg-1, msg-2, msg-3 and deliver msg-3 BEFORE msg-1 and msg-2!
        alice
            .send_text_message(group.group_id.clone(), "msg-1".into(), None)
            .unwrap();
        let frames_1 = alice.pop_outbound_packets(65536, 64).unwrap();
        alice
            .send_text_message(group.group_id.clone(), "msg-2".into(), None)
            .unwrap();
        let frames_2 = alice.pop_outbound_packets(65536, 64).unwrap();
        alice
            .send_text_message(group.group_id.clone(), "msg-3".into(), None)
            .unwrap();
        let frames_3 = alice.pop_outbound_packets(65536, 64).unwrap();

        for f in frames_3 {
            bob.on_bytes_received("ble".into(), f.bytes).unwrap();
        }
        for f in frames_1 {
            bob.on_bytes_received("ble".into(), f.bytes).unwrap();
        }
        for f in frames_2 {
            bob.on_bytes_received("ble".into(), f.bytes).unwrap();
        }

        let msgs = bob.get_messages(group.group_id.clone(), 50, None).unwrap();
        assert!(msgs.iter().any(|m| m.text == "msg-0"));
        assert!(msgs.iter().any(|m| m.text == "msg-1"));
        assert!(msgs.iter().any(|m| m.text == "msg-2"));
        assert!(msgs.iter().any(|m| m.text == "msg-3"));

        // Verify Alice's ChainKey advanced to >= 4 and leaked ChainKey_4 cannot decrypt msg-0!
        let alice_id = alice.get_identity().unwrap().unwrap().user_id;
        let (idx, ck4) = alice
            .db
            .load_sender_chain(&group.group_id, &alice_id, 1)
            .unwrap()
            .unwrap();
        assert!(idx >= 4);
        let mk4 = blake3_kdf(&ck4, b"msg");
        let payload_0 = GroupCipherPayload::decode(&pkt_0.payload).unwrap();
        let aad_0 = bincode::serialize(&pkt_0.header).unwrap();
        assert!(crypto::aead_decrypt(&mk4, &pkt_0.header.nonce, &aad_0, &payload_0.ciphertext).is_err());
        // Verify skipped keys for 1 and 2 were consumed and erased from DB.
        assert!(bob
            .db
            .take_skipped_message_key(&group.group_id, &alice_id, 1, 1)
            .unwrap()
            .is_none());
        assert!(bob
            .db
            .take_skipped_message_key(&group.group_id, &alice_id, 1, 2)
            .unwrap()
            .is_none());
    }

    #[test]
    fn padding_buckets_and_jitter_mask_traffic_metadata() {
        let (alice, bob, _a, _b) = engine_pair();
        let contact = alice
            .add_contact_from_qr(bob.qr_payload().unwrap())
            .unwrap();
        exchange(&alice, &bob);

        alice
            .send_text_message(contact.direct_chat_id.clone(), "ок".into(), None)
            .unwrap();
        let ok_frames = alice.pop_outbound_packets(65536, 16).unwrap();
        assert!(!ok_frames.is_empty());
        assert!(
            (50..=400).contains(&ok_frames[0].jitter_delay_ms),
            "jitter must be in 50..=400ms, got {}",
            ok_frames[0].jitter_delay_ms
        );
        let (_, raw_ok) = decode_frame(&ok_frames[0].bytes).unwrap();
        let pkt_ok = MeshPacket::decode(raw_ok).unwrap();
        assert!(
            crypto::PADDING_BUCKETS.contains(&pkt_ok.payload.len()),
            "padded payload size {} must be a fixed bucket",
            pkt_ok.payload.len()
        );
    }

    #[test]
    fn adaptive_pow_and_spray_reputation_work() {
        let (alice, bob, _a, _b) = engine_pair();
        assert_eq!(alice.get_stats().unwrap().pow_difficulty_bits, 14);
        assert_eq!(alice.get_stats().unwrap().transit_pow_difficulty_bits, 14);

        // Simulate flood on Bob to trigger adaptive PoW escalation.
        for i in 0..45 {
            let _ = bob.on_bytes_received(format!("flooder-{i}"), b"bad".to_vec());
            bob.record_inbound_traffic_and_update_pow();
        }
        assert!(bob.get_stats().unwrap().transit_pow_difficulty_bits >= 18);

        // Verify K-disjoint spray (K=3) picks top-3 highest reputation neighbors.
        let contact = alice
            .add_contact_from_qr(bob.qr_payload().unwrap())
            .unwrap();
        alice.db.record_peer_ack_or_progress("peer-good-1").unwrap();
        alice.db.record_peer_ack_or_progress("peer-good-2").unwrap();
        alice.db.record_peer_ack_or_progress("peer-good-3").unwrap();
        alice.db.record_peer_drop("peer-blackhole").unwrap();
        alice.db.record_peer_drop("peer-blackhole").unwrap();

        alice
            .send_text_message(contact.direct_chat_id, "spray".into(), None)
            .unwrap();
        let peers = vec![
            "peer-blackhole".into(),
            "peer-good-1".into(),
            "peer-good-2".into(),
            "peer-good-3".into(),
        ];
        let out = alice.pop_outbound_for_peers(4096, 64, peers).unwrap();
        let first_text = out.iter().find(|p| p.kind == "TEXT").unwrap();
        assert_eq!(first_text.target_peers.len(), 3);
        assert!(!first_text.target_peers.contains(&"peer-blackhole".to_string()));
    }

    #[test]
    fn rotate_identity_handles_deleted_direct_chat_without_fk_error() {
        let (alice, bob, _a, _b) = engine_pair();
        let bob_contact = alice
            .add_contact_from_qr(bob.qr_payload().unwrap())
            .unwrap();
        // User deletes the direct chat locally, leaving the contact row intact.
        alice.delete_chat(bob_contact.direct_chat_id, false).unwrap();
        // Fast 1-tap rotation must still succeed without FOREIGN KEY error!
        let rotated = alice.rotate_identity(None).unwrap();
        assert_eq!(rotated.rotation_seq, 1);
    }
}
