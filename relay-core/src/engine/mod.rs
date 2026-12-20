use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;

use parking_lot::{Mutex, RwLock};
use probabilistic_collections::bloom::BloomFilter;
use snow::StatelessTransportState;
use zeroize::Zeroizing;

use crate::crypto::{POW_BASE_DIFFICULTY_BITS, POW_DIFFICULTY_BITS};
use crate::db::{Database, StoredPacket};
use crate::error::{RelayError, Result};
use crate::identity::Identity;
use crate::models::{now_ms, EngineEvents, LOCAL_CAPABILITIES};

mod backup_ops;
mod chats_ops;
mod contacts_ops;
mod ephemeral;
mod group_inbound;
mod group_ratchet;
mod groups;
mod handlers;
mod identity_ops;
mod inbound;
mod key_events;
mod noise;
mod outbound;
mod radio_io;
mod rate_limit;
mod revoke;
mod send;
mod send_media;

use noise::PendingHandshake;
use send::{safe_file_name, validate_manifest};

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
const RATE_CAPACITY: f64 = 1024.0;
const RATE_PER_SECOND: f64 = 240.0;
const LINK_RATE_CAPACITY: f64 = 2048.0;
const LINK_RATE_PER_SECOND: f64 = 600.0;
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
    pending_key_rotations: Mutex<HashSet<String>>,
    pending_key_revocations: Mutex<HashMap<String, crate::models::KeyRevocationCert>>,
    event_queue: Mutex<EngineEvents>,
    pow_difficulty: AtomicU32,
    transit_pow_difficulty: AtomicU32,
    local_capabilities: AtomicU32,
    relay_enabled: AtomicBool,
    ack_enabled: AtomicBool,
    broadcast_visible: AtomicBool,
    shutdown: Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>,
}

#[uniffi::export]
impl RelayEngine {
    /// Open or create the SQLCipher-encrypted SQLite store protected by the
    /// 32-byte hardware-backed KEK from Android Keystore (StrongBox / TEE).
    #[uniffi::constructor]
    pub fn new(db_path: String, media_dir: String, master_key: Vec<u8>) -> Result<Arc<Self>> {
        Self::open(db_path, media_dir, Zeroizing::new(master_key))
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
        let master_key = Zeroizing::new(master_key);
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

    /// Re-encrypt the SQLCipher database and KEK session with a freshly rotated
    /// 32-byte hardware master key (e.g. after panic wipe).
    pub fn rekey_database(&self, new_master_key: Vec<u8>) -> Result<()> {
        let new_master_key = Zeroizing::new(new_master_key);
        if new_master_key.len() != 32 {
            return Err(RelayError::crypto("hardware master key must be 32 bytes"));
        }
        let mut kek = Zeroizing::new([0u8; 32]);
        kek.copy_from_slice(&new_master_key);
        self.db.rekey_with_kek(*kek)?;
        let identity = self.db.load_identity()?.map(Arc::new);
        *self.identity.write() = identity;
        Ok(())
    }
}

// Private implementation details are deliberately kept out of the UniFFI
// export block. UniFFI treats every method in an exported impl as FFI surface.
impl RelayEngine {
    /// Open or create the encrypted SQLCipher store using a zeroizing master key.
    pub fn open(
        db_path: String,
        media_dir: String,
        master_key: Zeroizing<Vec<u8>>,
    ) -> Result<Arc<Self>> {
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
            pending_key_rotations: Mutex::new(HashSet::new()),
            pending_key_revocations: Mutex::new(HashMap::new()),
            event_queue: Mutex::new(EngineEvents::default()),
            pow_difficulty: AtomicU32::new(POW_DIFFICULTY_BITS),
            transit_pow_difficulty: AtomicU32::new(POW_BASE_DIFFICULTY_BITS),
            local_capabilities: AtomicU32::new(LOCAL_CAPABILITIES),
            relay_enabled: AtomicBool::new(true),
            ack_enabled: AtomicBool::new(true),
            broadcast_visible: AtomicBool::new(true),
            shutdown: Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new())),
        });
        engine.db.cleanup(now_ms(), SEEN_RETENTION_MS)?;
        let _ = engine.purge_expired_messages();
        let weak = Arc::downgrade(&engine);
        let shutdown = Arc::clone(&engine.shutdown);
        let _ = std::thread::Builder::new()
            .name("relay-expiry-worker".into())
            .spawn(move || {
                let (lock, cvar) = &*shutdown;
                let Ok(mut stopped) = lock.lock() else {
                    return;
                };
                while !*stopped {
                    let Ok((next_guard, _)) =
                        cvar.wait_timeout(stopped, std::time::Duration::from_secs(5))
                    else {
                        break;
                    };
                    stopped = next_guard;
                    if *stopped {
                        break;
                    }
                    if let Some(eng) = weak.upgrade() {
                        let _ = eng.purge_expired_messages();
                    } else {
                        break;
                    }
                }
            });
        Ok(engine)
    }
    // ------------------------------------------------------------------
    // Internal: identity and packet construction
    // ------------------------------------------------------------------

    fn require_identity(&self) -> Result<Arc<Identity>> {
        self.identity
            .read()
            .clone()
            .ok_or(RelayError::IdentityMissing)
    }

    pub(super) fn local_capabilities(&self) -> u32 {
        self.local_capabilities.load(Ordering::Relaxed)
    }

    #[cfg(test)]
    pub(super) fn set_local_capabilities_for_test(&self, caps: u32) {
        self.local_capabilities.store(caps, Ordering::Relaxed);
    }
}

impl Drop for RelayEngine {
    fn drop(&mut self) {
        let (lock, cvar) = &*self.shutdown;
        if let Ok(mut stopped) = lock.lock() {
            *stopped = true;
            cvar.notify_all();
        }
    }
}

#[cfg(test)]
mod tests;
