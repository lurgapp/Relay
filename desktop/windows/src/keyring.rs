use std::path::Path;

use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use rand::RngCore;
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

#[cfg(windows)]
const KEYRING_SERVICE: &str = "dev.relay.desktop.windows";
#[cfg(windows)]
const KEYRING_USER: &str = "sqlcipher_master_key_v1";
const FALLBACK_FILE: &str = ".master.key.enc";
const FALLBACK_SALT: &str = ".master.salt";

pub struct MasterKeyResult {
    pub key: Zeroizing<Vec<u8>>,
    pub backend_label: String,
}

/// Loads or creates the 32-byte SQLCipher master key using Windows Credential
/// Manager (`keyring` crate with `windows-native`). Falls back to a
/// ChaCha20-Poly1305 sealed keyfile in `%LOCALAPPDATA%\Relay\` if Credential
/// Manager is unavailable (e.g. restricted session or headless environment).
pub async fn load_or_create_master_key(data_dir: &Path) -> Result<MasterKeyResult, String> {
    std::fs::create_dir_all(data_dir)
        .map_err(|e| format!("failed to create data directory: {e}"))?;

    match try_windows_credential_manager() {
        Ok(key) => Ok(MasterKeyResult {
            key,
            backend_label: "Windows Credential Manager".to_string(),
        }),
        Err(err) => {
            log::warn!("Windows Credential Manager unavailable ({err}); using encrypted local fallback");
            let key = load_or_create_fallback_key(data_dir)?;
            Ok(MasterKeyResult {
                key,
                backend_label: "Локальный зашифрованный ключ (ChaCha20-Poly1305)".to_string(),
            })
        }
    }
}

/// Rotates the master key (used after panic wipe).
pub async fn rotate_master_key(data_dir: &Path) -> Result<MasterKeyResult, String> {
    let mut raw = Zeroizing::new(vec![0u8; 32]);
    rand::rngs::OsRng.fill_bytes(&mut raw);

    if save_to_windows_credential_manager(&raw).is_ok() {
        return Ok(MasterKeyResult {
            key: raw,
            backend_label: "Windows Credential Manager".to_string(),
        });
    }
    seal_fallback_key(data_dir, &raw)?;
    Ok(MasterKeyResult {
        key: raw,
        backend_label: "Локальный зашифрованный ключ (ChaCha20-Poly1305)".to_string(),
    })
}

#[cfg(windows)]
fn try_windows_credential_manager() -> Result<Zeroizing<Vec<u8>>, String> {
    let entry = keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER)
        .map_err(|e| format!("open entry: {e}"))?;

    match entry.get_secret() {
        Ok(raw_bytes) => {
            if raw_bytes.len() == 32 {
                return Ok(Zeroizing::new(raw_bytes));
            }
            if let Ok(text) = std::str::from_utf8(&raw_bytes) {
                if let Ok(decoded) = hex::decode(text.trim()) {
                    if decoded.len() == 32 {
                        return Ok(Zeroizing::new(decoded));
                    }
                }
            }
            Err("stored master key has unexpected length".to_string())
        }
        Err(keyring::Error::NoEntry) => {
            let mut fresh = Zeroizing::new(vec![0u8; 32]);
            rand::rngs::OsRng.fill_bytes(&mut fresh);
            entry
                .set_secret(&fresh)
                .map_err(|e| format!("store secret: {e}"))?;
            Ok(fresh)
        }
        Err(err) => Err(format!("read secret: {err}")),
    }
}

#[cfg(not(windows))]
fn try_windows_credential_manager() -> Result<Zeroizing<Vec<u8>>, String> {
    Err("not running on Windows".to_string())
}

#[cfg(windows)]
fn save_to_windows_credential_manager(key: &[u8]) -> Result<(), String> {
    let entry = keyring::Entry::new(KEYRING_SERVICE, KEYRING_USER)
        .map_err(|e| format!("open entry: {e}"))?;
    entry
        .set_secret(key)
        .map_err(|e| format!("replace secret: {e}"))?;
    Ok(())
}

#[cfg(not(windows))]
fn save_to_windows_credential_manager(_key: &[u8]) -> Result<(), String> {
    Err("not running on Windows".to_string())
}

fn read_machine_binding() -> String {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let guid = std::process::Command::new("reg")
            .args([
                "query",
                r"HKLM\SOFTWARE\Microsoft\Cryptography",
                "/v",
                "MachineGuid",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .output()
            .ok()
            .filter(|o| o.status.success())
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .and_then(|s| {
                s.lines()
                    .find(|l| l.contains("MachineGuid"))
                    .and_then(|l| l.split_whitespace().last())
                    .map(|v| v.to_string())
            })
            .unwrap_or_default();
        let host = std::env::var("COMPUTERNAME").unwrap_or_default();
        let domain = std::env::var("USERDOMAIN").unwrap_or_default();
        let user = std::env::var("USERNAME").unwrap_or_default();
        format!("{guid}|{host}|{domain}|{user}")
    }
    #[cfg(not(windows))]
    {
        let machine_id = std::fs::read_to_string("/etc/machine-id")
            .unwrap_or_else(|_| "relay-desktop-local-node".to_string());
        let user = std::env::var("USER").unwrap_or_default();
        format!("{}|{user}", machine_id.trim())
    }
}

fn derive_fallback_wrapping_key(data_dir: &Path) -> Result<Zeroizing<[u8; 32]>, String> {
    let salt_path = data_dir.join(FALLBACK_SALT);
    let salt = if salt_path.exists() {
        std::fs::read(&salt_path).map_err(|e| format!("read salt: {e}"))?
    } else {
        let mut s = [0u8; 32];
        rand::rngs::OsRng.fill_bytes(&mut s);
        std::fs::write(&salt_path, s).map_err(|e| format!("write salt: {e}"))?;
        s.to_vec()
    };

    let binding = read_machine_binding();
    let mut hasher = Sha256::new();
    hasher.update(b"relay-desktop-windows-fallback-v1");
    hasher.update(&salt);
    hasher.update(binding.as_bytes());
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
    std::fs::write(data_dir.join(FALLBACK_FILE), &blob)
        .map_err(|e| format!("write fallback key: {e}"))
}
