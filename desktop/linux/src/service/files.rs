use std::path::{Path, PathBuf};

use relay_core::MediaType;

/// Maximum media attachment size enforced by `relay-core` (64 MiB).
pub const MAX_MEDIA_BYTES: u64 = 64 * 1024 * 1024;

/// 15 KiB chunks fit inside the 16 KiB ISO padding bucket (<5% wire overhead),
/// avoiding the 2x bloat of 4 KiB chunks while keeping BLE fragment reassembly fast.
pub const DESKTOP_CHUNK_SIZE: u32 = 15_360;

pub fn file_ext_lower(path: &Path) -> String {
    path.extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default()
}

pub fn is_image_path(path: &Path) -> bool {
    matches!(
        file_ext_lower(path).as_str(),
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp"
    )
}

pub fn is_video_path(path: &Path) -> bool {
    matches!(
        file_ext_lower(path).as_str(),
        "mp4" | "mkv" | "mov" | "webm" | "avi" | "3gp" | "m4v"
    )
}

pub fn is_audio_path(path: &Path) -> bool {
    matches!(
        file_ext_lower(path).as_str(),
        "ogg" | "opus" | "m4a" | "mp3" | "wav" | "aac"
    )
}

pub async fn pick_file_dialog() -> Option<PathBuf> {
    let file = rfd::AsyncFileDialog::new()
        .set_title("Отправить файл через Relay")
        .pick_file()
        .await?;
    Some(file.path().to_path_buf())
}

pub async fn save_file_as_dialog(src: &Path, suggested_name: &str) -> Result<Option<PathBuf>, String> {
    if !src.is_file() {
        return Err("Файл не найден на диске".to_string());
    }
    let clean = suggested_name
        .trim()
        .replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "_");
    let fallback_name = src
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("relay_file")
        .to_string();
    let target_name = if clean.is_empty() { fallback_name } else { clean };
    let mut dialog = rfd::AsyncFileDialog::new()
        .set_title("Сохранить файл")
        .set_file_name(&target_name);
    if let Some(dir) = dirs::download_dir().or_else(dirs::home_dir) {
        dialog = dialog.set_directory(dir);
    }
    let Some(handle) = dialog.save_file().await else {
        return Ok(None);
    };
    let dest = handle.path().to_path_buf();
    let src_owned = src.to_path_buf();
    let dest_owned = dest.clone();
    tokio::task::spawn_blocking(move || std::fs::copy(&src_owned, &dest_owned))
        .await
        .map_err(|_| "Сбой копирования файла".to_string())?
        .map_err(|e| format!("Не удалось сохранить файл: {e}"))?;
    Ok(Some(dest))
}

#[derive(Clone)]
pub struct DecodedFrame {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl DecodedFrame {
    pub fn into_slint_image(self) -> slint::Image {
        let buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
            &self.rgba,
            self.width,
            self.height,
        );
        slint::Image::from_rgba8(buf)
    }
}

pub fn load_rgba_image(path: &Path, max_side: u32) -> Option<DecodedFrame> {
    let img = image::open(path).ok()?;
    let (w, h) = (img.width(), img.height());
    let resized = if w.max(h) > max_side {
        img.resize(max_side, max_side, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let rgba = resized.to_rgba8();
    Some(DecodedFrame {
        width: rgba.width(),
        height: rgba.height(),
        rgba: rgba.into_raw(),
    })
}

pub fn detect_media_type(path: &Path) -> MediaType {
    if is_image_path(path) {
        MediaType::Image
    } else if is_audio_path(path) {
        MediaType::Voice
    } else {
        MediaType::File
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

pub fn open_external_video_player(path: &str) {
    for bin in ["mpv", "vlc"] {
        if let Ok(status) = std::process::Command::new("which")
            .arg(bin)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
        {
            if status.success() && std::process::Command::new(bin).arg(path).spawn().is_ok() {
                return;
            }
        }
    }
    open_media_file(path);
}
