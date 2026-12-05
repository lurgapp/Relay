use std::io::{Read, Write};
use std::path::Path;

use argon2::{Algorithm, Argon2, Params, Version};
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use crate::crypto;
use crate::error::{RelayError, Result};
use crate::models::{
    BackupMetadata, ChatKind, KeyRotationCert, MediaType, MemberDescriptor, MessageKind,
    MessageStatus,
};

pub const BACKUP_MAGIC: &[u8; 8] = b"RELAYBKP";
pub const BACKUP_FORMAT_VERSION: u8 = 0x01;
pub const BACKUP_SALT_LEN: usize = 16;
pub const BACKUP_NONCE_LEN: usize = 12;
pub const BACKUP_ARGON2_LEN: usize = 12;
pub const BACKUP_HEADER_LEN: usize =
    BACKUP_MAGIC.len() + 1 + BACKUP_SALT_LEN + BACKUP_NONCE_LEN + BACKUP_ARGON2_LEN; // 49 bytes
pub const AEAD_TAG_LEN: usize = 16;

/// Mobile-safe Argon2id parameters: 32 MiB RAM, 3 iterations, 2 lanes.
pub const DEFAULT_ARGON2_M_COST: u32 = 32_768;
pub const DEFAULT_ARGON2_T_COST: u32 = 3;
pub const DEFAULT_ARGON2_P_COST: u32 = 2;

const MIN_ARGON2_M_COST: u32 = 1_024;
const MAX_ARGON2_M_COST: u32 = 524_288;
const MAX_ARGON2_T_COST: u32 = 32;
const MAX_ARGON2_P_COST: u32 = 16;
const MAX_BACKUP_DECOMPRESSED_BYTES: usize = 128 * 1024 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, ZeroizeOnDrop)]
pub struct BackupIdentity {
    #[zeroize(skip)]
    pub nickname: String,
    #[zeroize(skip)]
    pub created_at_ms: i64,
    #[zeroize(skip)]
    pub rotation_seq: u64,
    pub ed25519_secret: [u8; 32],
    pub x25519_secret: [u8; 32],
    #[zeroize(skip)]
    pub ed25519_public: [u8; 32],
    #[zeroize(skip)]
    pub x25519_public: [u8; 32],
    #[zeroize(skip)]
    pub revocation_public: Option<[u8; 32]>,
    pub revocation_secret: Option<[u8; 32]>,
    #[zeroize(skip)]
    pub rotation_certs: Vec<KeyRotationCert>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupContact {
    pub id: String,
    pub nickname: String,
    pub user_id: String,
    pub ed25519_public_key: Vec<u8>,
    pub x25519_public_key: Vec<u8>,
    pub revocation_public_key: Option<Vec<u8>>,
    pub direct_chat_id: String,
    pub verified: bool,
    pub key_changed_warning: bool,
    pub revoked: bool,
    pub rotation_seq: u64,
    pub added_at_ms: i64,
    pub last_seen_ms: Option<i64>,
    #[serde(default)]
    pub capabilities: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, ZeroizeOnDrop)]
pub struct BackupChat {
    #[zeroize(skip)]
    pub id: String,
    #[zeroize(skip)]
    pub kind: ChatKind,
    #[zeroize(skip)]
    pub title: String,
    #[zeroize(skip)]
    pub ttl: u8,
    pub sender_key: Option<[u8; 32]>,
    #[zeroize(skip)]
    pub sender_key_epoch: u64,
    #[zeroize(skip)]
    pub creator_id: Option<String>,
    #[zeroize(skip)]
    pub created_at_ms: i64,
    #[zeroize(skip)]
    pub last_message_at_ms: i64,
    #[zeroize(skip)]
    pub last_message_preview: String,
    #[zeroize(skip)]
    pub unread: u32,
    #[zeroize(skip)]
    pub auto_delete_sec: Option<u32>,
    #[zeroize(skip)]
    #[serde(default)]
    pub capabilities: u32,
    #[zeroize(skip)]
    pub members: Vec<MemberDescriptor>,
}

#[derive(Debug, Clone, Serialize, Deserialize, ZeroizeOnDrop)]
pub struct BackupSenderChain {
    #[zeroize(skip)]
    pub chat_id: String,
    #[zeroize(skip)]
    pub sender_id: String,
    #[zeroize(skip)]
    pub epoch: u64,
    #[zeroize(skip)]
    pub chain_index: u32,
    pub chain_key: [u8; 32],
}

#[derive(Debug, Clone, Serialize, Deserialize, ZeroizeOnDrop)]
pub struct BackupSkippedKey {
    #[zeroize(skip)]
    pub chat_id: String,
    #[zeroize(skip)]
    pub sender_id: String,
    #[zeroize(skip)]
    pub epoch: u64,
    #[zeroize(skip)]
    pub msg_index: u32,
    pub message_key: [u8; 32],
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupMessage {
    pub id: String,
    pub chat_id: String,
    pub sender_id: String,
    pub sender_name: String,
    pub kind: MessageKind,
    pub text: String,
    pub reply_to_id: Option<String>,
    pub status: MessageStatus,
    pub is_outgoing: bool,
    pub timestamp_ms: i64,
    pub delivered_at_ms: Option<i64>,
    pub packet_id: Option<String>,
    pub media_id: Option<String>,
    pub ttl_after_read_sec: Option<u32>,
    pub delete_at_ms: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupMedia {
    pub id: String,
    pub message_id: String,
    pub chat_id: String,
    pub media_type: MediaType,
    pub mime_type: String,
    pub file_name: String,
    pub size_bytes: u64,
    pub duration_ms: Option<u32>,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub chunk_size: u32,
    pub total_chunks: u32,
    pub sha256_hex: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, ZeroizeOnDrop)]
pub struct BackupPayload {
    #[zeroize(skip)]
    pub version: u8,
    #[zeroize(skip)]
    pub created_at_ms: i64,
    #[zeroize(skip)]
    pub include_history: bool,
    pub identity: BackupIdentity,
    #[zeroize(skip)]
    pub contacts: Vec<BackupContact>,
    pub chats: Vec<BackupChat>,
    pub sender_chains: Vec<BackupSenderChain>,
    pub skipped_keys: Vec<BackupSkippedKey>,
    #[zeroize(skip)]
    pub messages: Vec<BackupMessage>,
    #[zeroize(skip)]
    pub media: Vec<BackupMedia>,
}

struct ParsedHeader {
    metadata: BackupMetadata,
    salt: [u8; BACKUP_SALT_LEN],
    nonce: [u8; BACKUP_NONCE_LEN],
    raw_header: [u8; BACKUP_HEADER_LEN],
}

fn validate_argon2_params(m_cost: u32, t_cost: u32, p_cost: u32) -> Result<()> {
    if !(MIN_ARGON2_M_COST..=MAX_ARGON2_M_COST).contains(&m_cost) {
        return Err(RelayError::protocol(
            "backup Argon2 m_cost is out of safe bounds",
        ));
    }
    if !(1..=MAX_ARGON2_T_COST).contains(&t_cost) {
        return Err(RelayError::protocol(
            "backup Argon2 t_cost is out of safe bounds",
        ));
    }
    if !(1..=MAX_ARGON2_P_COST).contains(&p_cost) {
        return Err(RelayError::protocol(
            "backup Argon2 p_cost is out of safe bounds",
        ));
    }
    if m_cost < p_cost.saturating_mul(8) {
        return Err(RelayError::protocol(
            "backup Argon2 m_cost too small for p_cost",
        ));
    }
    Ok(())
}

fn parse_header_bytes(header: &[u8], file_size_bytes: u64) -> Result<ParsedHeader> {
    if header.len() < BACKUP_HEADER_LEN {
        return Err(RelayError::protocol("backup file header is truncated"));
    }
    if file_size_bytes < (BACKUP_HEADER_LEN + AEAD_TAG_LEN) as u64 {
        return Err(RelayError::protocol(
            "backup file is too short to contain valid ciphertext",
        ));
    }
    if &header[0..8] != BACKUP_MAGIC {
        return Err(RelayError::protocol(
            "not a valid .relaybackup file (bad magic)",
        ));
    }
    let version = header[8];
    if version != BACKUP_FORMAT_VERSION {
        return Err(RelayError::protocol(format!(
            "unsupported .relaybackup version {version}"
        )));
    }
    let mut salt = [0u8; BACKUP_SALT_LEN];
    salt.copy_from_slice(&header[9..25]);
    let mut nonce = [0u8; BACKUP_NONCE_LEN];
    nonce.copy_from_slice(&header[25..37]);

    let m_cost = u32::from_le_bytes([header[37], header[38], header[39], header[40]]);
    let t_cost = u32::from_le_bytes([header[41], header[42], header[43], header[44]]);
    let p_cost = u32::from_le_bytes([header[45], header[46], header[47], header[48]]);
    validate_argon2_params(m_cost, t_cost, p_cost)?;

    let mut raw_header = [0u8; BACKUP_HEADER_LEN];
    raw_header.copy_from_slice(&header[..BACKUP_HEADER_LEN]);

    Ok(ParsedHeader {
        metadata: BackupMetadata {
            format_version: version,
            m_cost,
            t_cost,
            p_cost,
            file_size_bytes,
        },
        salt,
        nonce,
        raw_header,
    })
}

fn derive_backup_key(
    password: &Zeroizing<Vec<u8>>,
    salt: &[u8; BACKUP_SALT_LEN],
    m_cost: u32,
    t_cost: u32,
    p_cost: u32,
) -> Result<Zeroizing<Vec<u8>>> {
    validate_argon2_params(m_cost, t_cost, p_cost)?;
    let params = Params::new(m_cost, t_cost, p_cost, Some(32))
        .map_err(|e| RelayError::crypto(format!("invalid Argon2id params: {e}")))?;
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut key = Zeroizing::new(vec![0u8; 32]);
    argon2
        .hash_password_into(password.as_slice(), salt, &mut key)
        .map_err(|e| RelayError::crypto(format!("Argon2id key derivation failed: {e}")))?;
    Ok(key)
}

pub fn inspect_backup_header(src_path: &Path) -> Result<BackupMetadata> {
    let mut file = std::fs::File::open(src_path)?;
    let meta = file.metadata()?;
    if !meta.is_file() {
        return Err(RelayError::invalid("backup path is not a file"));
    }
    let file_size = meta.len();
    if file_size < (BACKUP_HEADER_LEN + AEAD_TAG_LEN) as u64 {
        return Err(RelayError::protocol("backup file is truncated or empty"));
    }
    let mut header = [0u8; BACKUP_HEADER_LEN];
    file.read_exact(&mut header)?;
    Ok(parse_header_bytes(&header, file_size)?.metadata)
}

pub fn write_encrypted_backup(
    dest_path: &Path,
    password: Zeroizing<Vec<u8>>,
    payload: &BackupPayload,
) -> Result<u64> {
    if password.is_empty() {
        return Err(RelayError::invalid("backup password must not be empty"));
    }
    if let Some(parent) = dest_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }

    let salt = crypto::secure_random::<BACKUP_SALT_LEN>();
    let nonce = crypto::random_nonce();
    let m_cost = DEFAULT_ARGON2_M_COST;
    let t_cost = DEFAULT_ARGON2_T_COST;
    let p_cost = DEFAULT_ARGON2_P_COST;

    let mut header = [0u8; BACKUP_HEADER_LEN];
    header[0..8].copy_from_slice(BACKUP_MAGIC);
    header[8] = BACKUP_FORMAT_VERSION;
    header[9..25].copy_from_slice(&salt);
    header[25..37].copy_from_slice(&nonce);
    header[37..41].copy_from_slice(&m_cost.to_le_bytes());
    header[41..45].copy_from_slice(&t_cost.to_le_bytes());
    header[45..49].copy_from_slice(&p_cost.to_le_bytes());

    let serialized = Zeroizing::new(crate::codec::backup_codec::encode_backup_payload(payload));
    let compressed = Zeroizing::new(
        zstd::bulk::compress(&serialized, 3)
            .map_err(|e| RelayError::storage(format!("zstd compression failed: {e}")))?,
    );
    drop(serialized);

    let derived_key = derive_backup_key(&password, &salt, m_cost, t_cost, p_cost)?;
    drop(password);

    let mut key_arr = Zeroizing::new([0u8; 32]);
    key_arr.copy_from_slice(&derived_key);
    drop(derived_key);

    let ciphertext = crypto::aead_encrypt(&key_arr, &nonce, &header, &compressed)?;
    drop(key_arr);
    drop(compressed);

    let tmp_name = format!(
        ".{}.tmp",
        dest_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("relaybackup")
    );
    let tmp_path = dest_path.with_file_name(tmp_name);
    {
        let mut out = std::fs::File::create(&tmp_path)?;
        out.write_all(&header)?;
        out.write_all(&ciphertext)?;
        out.sync_all()?;
    }
    std::fs::rename(&tmp_path, dest_path)?;

    let total_len = (BACKUP_HEADER_LEN + ciphertext.len()) as u64;
    Ok(total_len)
}

pub fn read_encrypted_backup(
    src_path: &Path,
    password: Zeroizing<Vec<u8>>,
) -> Result<BackupPayload> {
    if password.is_empty() {
        return Err(RelayError::invalid("backup password must not be empty"));
    }
    let bytes = std::fs::read(src_path)?;
    let parsed = parse_header_bytes(&bytes, bytes.len() as u64)?;
    let ciphertext = &bytes[BACKUP_HEADER_LEN..];

    let derived_key = derive_backup_key(
        &password,
        &parsed.salt,
        parsed.metadata.m_cost,
        parsed.metadata.t_cost,
        parsed.metadata.p_cost,
    )?;
    drop(password);

    let mut key_arr = Zeroizing::new([0u8; 32]);
    key_arr.copy_from_slice(&derived_key);
    drop(derived_key);

    let compressed = Zeroizing::new(crypto::aead_decrypt(
        &key_arr,
        &parsed.nonce,
        &parsed.raw_header,
        ciphertext,
    )?);
    drop(key_arr);

    let mut decoder = zstd::stream::read::Decoder::new(compressed.as_slice())
        .map_err(|e| RelayError::protocol(format!("backup zstd stream invalid: {e}")))?;
    let mut decompressed = Zeroizing::new(Vec::new());
    let mut buf = [0u8; 16 * 1024];
    loop {
        let read = decoder
            .read(&mut buf)
            .map_err(|e| RelayError::protocol(format!("backup decompression failed: {e}")))?;
        if read == 0 {
            break;
        }
        if decompressed.len() + read > MAX_BACKUP_DECOMPRESSED_BYTES {
            buf.zeroize();
            return Err(RelayError::protocol(
                "decompressed backup exceeds safety limit",
            ));
        }
        decompressed.extend_from_slice(&buf[..read]);
    }
    buf.zeroize();
    drop(compressed);

    let payload: BackupPayload = crate::codec::backup_codec::decode_backup_payload(&decompressed)
        .map_err(|_| RelayError::protocol("malformed backup payload"))?;
    drop(decompressed);

    if payload.version != BACKUP_FORMAT_VERSION {
        return Err(RelayError::protocol("unsupported backup payload version"));
    }
    Ok(payload)
}
