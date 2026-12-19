use std::collections::HashMap;
use std::path::Path;

use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use rand::RngCore;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

const KEYRING_APP: &str = "dev.relay.desktop";
const KEYRING_KEY: &str = "sqlcipher_master_key_v1";
const FALLBACK_FILE: &str = ".master.key.enc";
const FALLBACK_SALT: &str = ".master.salt";

pub struct MasterKeyResult {
    pub key: Zeroizing<Vec<u8>>,
    pub backend_label: String,
}

/// Loads or creates the 32-byte SQLCipher master key using Linux Secret Service
/// (GNOME Keyring / KDE Wallet via pure-Rust D-Bus `oo7`). Falls back to a
/// ChaCha20-Poly1305 sealed keyfile in `~/.local/share/relay/` (mode 0600) if no
/// Secret Service daemon is available (e.g. minimal window manager / headless).
pub async fn load_or_create_master_key(data_dir: &Path) -> Result<MasterKeyResult, String> {
    std::fs::create_dir_all(data_dir)
        .map_err(|e| format!("failed to create data directory: {e}"))?;

    match try_secret_service().await {
        Ok(key) => Ok(MasterKeyResult {
            key,
            backend_label: "GNOME Keyring (Secret Service)".to_string(),
        }),
        Err(err) => {
            log::warn!("Secret Service unavailable ({err}); using encrypted local fallback");
            let key = load_or_create_fallback_key(data_dir)?;
            Ok(MasterKeyResult {
                key,
                backend_label: "Локальный зашифрованный ключ (0600)".to_string(),
            })
        }
    }
}

/// Rotates the master key (used after panic wipe).
pub async fn rotate_master_key(data_dir: &Path) -> Result<MasterKeyResult, String> {
    let mut raw = Zeroizing::new(vec![0u8; 32]);
    rand::rngs::OsRng.fill_bytes(&mut raw);

    if save_to_secret_service(&raw).await.is_ok() {
        return Ok(MasterKeyResult {
            key: raw,
            backend_label: "GNOME Keyring (Secret Service)".to_string(),
        });
    }
    seal_fallback_key(data_dir, &raw)?;
    Ok(MasterKeyResult {
        key: raw,
        backend_label: "Локальный зашифрованный ключ (0600)".to_string(),
    })
}

async fn try_secret_service() -> Result<Zeroizing<Vec<u8>>, String> {
    let keyring = oo7::Keyring::new()
        .await
        .map_err(|e| format!("open keyring: {e}"))?;
    keyring.unlock().await.map_err(|e| format!("unlock: {e}"))?;

    let attrs = HashMap::from([("app", KEYRING_APP), ("key", KEYRING_KEY)]);
    let items = keyring
        .search_items(&attrs)
        .await
        .map_err(|e| format!("search: {e}"))?;

    if let Some(item) = items.into_iter().next() {
        let secret = item
            .secret()
            .await
            .map_err(|e| format!("read secret: {e}"))?;
        let raw_bytes = secret.to_vec();
        if let Ok(text) = std::str::from_utf8(&raw_bytes) {
            if let Ok(decoded) = hex::decode(text.trim()) {
                if decoded.len() == 32 {
                    return Ok(Zeroizing::new(decoded));
                }
            }
        }
        if raw_bytes.len() == 32 {
            return Ok(Zeroizing::new(raw_bytes));
        }
        return Err("stored master key has unexpected length".to_string());
    }

    let mut fresh = Zeroizing::new(vec![0u8; 32]);
    rand::rngs::OsRng.fill_bytes(&mut fresh);
    let encoded = Zeroizing::new(hex::encode(&*fresh));
    keyring
        .create_item(
            "Relay Mesh Master Key",
            &attrs,
            encoded.as_bytes(),
            true,
        )
        .await
        .map_err(|e| format!("create item: {e}"))?;
    Ok(fresh)
}

async fn save_to_secret_service(key: &[u8]) -> Result<(), String> {
    let keyring = oo7::Keyring::new()
        .await
        .map_err(|e| format!("open keyring: {e}"))?;
    keyring.unlock().await.map_err(|e| format!("unlock: {e}"))?;
    let attrs = HashMap::from([("app", KEYRING_APP), ("key", KEYRING_KEY)]);
    let encoded = Zeroizing::new(hex::encode(key));
    keyring
        .create_item(
            "Relay Mesh Master Key",
            &attrs,
            encoded.as_bytes(),
            true,
        )
        .await
        .map_err(|e| format!("replace item: {e}"))?;
    Ok(())
}

fn derive_fallback_wrapping_key(data_dir: &Path) -> Result<Zeroizing<[u8; 32]>, String> {
    let salt_path = data_dir.join(FALLBACK_SALT);
    let salt = if salt_path.exists() {
        std::fs::read(&salt_path).map_err(|e| format!("read salt: {e}"))?
    } else {
        let mut s = [0u8; 32];
        rand::rngs::OsRng.fill_bytes(&mut s);
        write_private_file(&salt_path, &s)?;
        s.to_vec()
    };

    let machine_id = std::fs::read_to_string("/etc/machine-id")
        .or_else(|_| std::fs::read_to_string("/var/lib/dbus/machine-id"))
        .unwrap_or_else(|_| "relay-linux-local-node".to_string());
    let uid = std::env::var("UID")
        .or_else(|_| std::env::var("USER"))
        .unwrap_or_default();

    let mut hasher = Sha256::new();
    hasher.update(b"relay-desktop-fallback-v1");
    hasher.update(&salt);
    hasher.update(machine_id.trim().as_bytes());
    hasher.update(uid.as_bytes());
    let digest = hasher.finalize();
    let mut out = Zeroizing::new([0u8; 32]);
    out.copy_from_slice(&digest);
    Ok(out)
}

fn load_or_create_fallback_key(data_dir: &Path) -> Result<Zeroizing<Vec<u8>>, String> {
    let key_path = data_dir.join(FALLBACK_FILE);
    let wrapping = derive_fallback_wrapping_key(data_dir)?;
    let cipher = ChaCha20Poly1305::new((&*wrapping).into());

    if key_path.exists() {
        let blob = std::fs::read(&key_path).map_err(|e| format!("read fallback key: {e}"))?;
        if blob.len() < 12 + 32 + 16 {
            return Err("encrypted fallback key file is corrupted".to_string());
        }
        let nonce = Nonce::from_slice(&blob[..12]);
        let pt = cipher
            .decrypt(nonce, &blob[12..])
            .map_err(|_| "failed to decrypt local fallback key".to_string())?;
        if pt.len() != 32 {
            return Err("decrypted fallback key has invalid length".to_string());
        }
        return Ok(Zeroizing::new(pt));
    }

    let mut fresh = Zeroizing::new(vec![0u8; 32]);
    rand::rngs::OsRng.fill_bytes(&mut fresh);
    seal_fallback_key(data_dir, &fresh)?;
    Ok(fresh)
}

fn seal_fallback_key(data_dir: &Path, key: &[u8]) -> Result<(), String> {
    let wrapping = derive_fallback_wrapping_key(data_dir)?;
    let cipher = ChaCha20Poly1305::new((&*wrapping).into());
    let mut nonce_bytes = [0u8; 12];
    rand::rngs::OsRng.fill_bytes(&mut nonce_bytes);
    let ct = cipher
        .encrypt(Nonce::from_slice(&nonce_bytes), key)
        .map_err(|_| "failed to encrypt fallback key".to_string())?;
    let mut blob = Vec::with_capacity(12 + ct.len());
    blob.extend_from_slice(&nonce_bytes);
    blob.extend_from_slice(&ct);
    write_private_file(&data_dir.join(FALLBACK_FILE), &blob)
}

fn write_private_file(path: &Path, data: &[u8]) -> Result<(), String> {
    use std::io::Write;
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .truncate(true)
            .write(true)
            .mode(0o600)
            .open(path)
            .map_err(|e| format!("open private file: {e}"))?;
        f.write_all(data)
            .map_err(|e| format!("write private file: {e}"))?;
        return Ok(());
    }
    #[cfg(not(unix))]
    {
        std::fs::write(path, data).map_err(|e| format!("write file: {e}"))
    }
}
