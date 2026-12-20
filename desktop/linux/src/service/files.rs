use std::path::{Path, PathBuf};

use relay_core::MediaType;

/// Maximum media attachment size enforced by `relay-core` (64 MiB).
pub const MAX_MEDIA_BYTES: u64 = 64 * 1024 * 1024;

/// Match Android's 4 KiB chunk size so media transfers cleanly over both BLE
/// (180 B frames) and LAN without losing huge chunks on a transient radio drop.
pub const DESKTOP_CHUNK_SIZE: u32 = 4_096;

pub async fn pick_file_dialog() -> Option<PathBuf> {
    let file = rfd::AsyncFileDialog::new()
        .set_title("Отправить файл через Relay")
        .pick_file()
        .await?;
    Some(file.path().to_path_buf())
}

pub fn detect_media_type(path: &Path) -> MediaType {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" => MediaType::Image,
        "ogg" | "opus" | "m4a" | "mp3" | "wav" | "aac" => MediaType::Voice,
        _ => MediaType::File,
    }
}

pub fn validate_file_for_send(path: &Path) -> Result<u64, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("Не удалось открыть файл: {e}"))?;
    if !meta.is_file() {
        return Err("Выбранный путь не является файлом".to_string());
    }
    if meta.len() == 0 {
        return Err("Нельзя отправить пустой файл".to_string());
    }
    if meta.len() > MAX_MEDIA_BYTES {
        return Err("Размер файла превышает лимит 64 МБ".to_string());
    }
    Ok(meta.len())
}

pub fn open_media_file(path: &str) {
    if let Err(err) = open::that_detached(path) {
        log::warn!("Failed to open media path '{path}': {err}");
    }
}
