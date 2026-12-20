use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use relay_core::{MessageKind, RelayEngine};
use slint::Weak;

use crate::format::format_bytes;
use crate::service::files::{
    is_image_path, is_video_path, load_rgba_image, open_external_video_player, save_file_as_dialog,
};
use crate::service::video_player::{
    extract_video_frame, format_duration, has_ffmpeg_tools, probe_video, spawn_video_playback,
    VideoMeta, VideoPlayerHandle,
};
use crate::MainWindow;

use super::AppState;

#[derive(Debug, Clone)]
pub struct ViewerMediaEntry {
    pub path: String,
    pub name: String,
    pub size_label: String,
    pub is_video: bool,
    pub is_image: bool,
}

pub struct MediaViewerState {
    entries: Vec<ViewerMediaEntry>,
    index: usize,
    active_video_meta: Option<VideoMeta>,
    player: Option<VideoPlayerHandle>,
    position_sec: Arc<Mutex<f64>>,
    gen: Arc<AtomicU64>,
    is_playing: bool,
    muted: bool,
    has_ffmpeg: bool,
}

impl Default for MediaViewerState {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
            index: 0,
            active_video_meta: None,
            player: None,
            position_sec: Arc::new(Mutex::new(0.0)),
            gen: Arc::new(AtomicU64::new(0)),
            is_playing: false,
            muted: false,
            has_ffmpeg: has_ffmpeg_tools(),
        }
    }
}

impl MediaViewerState {
    fn bump_gen(&mut self) -> u64 {
        self.stop_player();
        self.gen.fetch_add(1, Ordering::SeqCst) + 1
    }

    pub fn stop_player(&mut self) {
        if let Some(handle) = self.player.take() {
            handle.stop();
        }
        self.is_playing = false;
    }

    fn current(&self) -> Option<&ViewerMediaEntry> {
        self.entries.get(self.index)
    }

    fn set_pos(&self, pos: f64) {
        if let Ok(mut guard) = self.position_sec.lock() {
            *guard = pos.max(0.0);
        }
    }

    fn get_pos(&self) -> f64 {
        self.position_sec.lock().map(|g| *g).unwrap_or(0.0)
    }

    pub async fn open_path(
        &mut self,
        engine: Arc<RelayEngine>,
        chat_id: Option<String>,
        target_path: String,
        weak: Weak<MainWindow>,
    ) {
        let entries = tokio::task::spawn_blocking(move || build_gallery(&engine, chat_id, &target_path))
            .await
            .unwrap_or_default();
        if entries.0.is_empty() {
            return;
        }
        self.entries = entries.0;
        self.index = entries.1;
        self.load_current(weak, true).await;
    }

    pub fn close(&mut self, weak: Weak<MainWindow>) {
        self.bump_gen();
        self.active_video_meta = None;
        self.set_pos(0.0);
        let _ = weak.upgrade_in_event_loop(|ui| {
            ui.set_viewer_open(false);
            ui.set_viewer_has_image(false);
            ui.set_viewer_is_playing(false);
        });
    }

    pub async fn prev(&mut self, weak: Weak<MainWindow>) {
        if self.index > 0 {
            self.index -= 1;
            self.load_current(weak, true).await;
        }
    }

    pub async fn next(&mut self, weak: Weak<MainWindow>) {
        if self.index + 1 < self.entries.len() {
            self.index += 1;
            self.load_current(weak, true).await;
        }
    }

    async fn load_current(&mut self, weak: Weak<MainWindow>, autoplay_video: bool) {
        let gen = self.bump_gen();
        self.set_pos(0.0);
        self.active_video_meta = None;

        let Some(entry) = self.current().cloned() else {
            return;
        };
        let total = self.entries.len();
        let idx = self.index;
        let can_prev = idx > 0;
        let can_next = idx + 1 < total;
        let counter = if total > 1 {
            format!("{} / {}", idx + 1, total)
        } else {
            String::new()
        };
        let has_ffmpeg = self.has_ffmpeg;
        let muted = self.muted;
        let name = entry.name.clone();
        let size = entry.size_label.clone();
        let is_video = entry.is_video;

        let _ = weak.upgrade_in_event_loop(move |ui| {
            ui.set_viewer_open(true);
            ui.set_viewer_name(name.into());
            ui.set_viewer_size(size.into());
            ui.set_viewer_counter(counter.into());
            ui.set_viewer_can_prev(can_prev);
            ui.set_viewer_can_next(can_next);
            ui.set_viewer_is_video(is_video);
            ui.set_viewer_is_playing(false);
            ui.set_viewer_has_image(false);
            ui.set_viewer_muted(muted);
            ui.set_viewer_has_ffmpeg(has_ffmpeg);
            ui.set_viewer_progress(0.0);
            ui.set_viewer_pos_label("0:00".into());
            ui.set_viewer_dur_label("0:00".into());
        });

        let path = PathBuf::from(&entry.path);
        if entry.is_image {
            let gen_ref = Arc::clone(&self.gen);
            let weak_img = weak.clone();
            let _ = tokio::task::spawn_blocking(move || {
                if let Some(frame) = load_rgba_image(&path, 1920) {
                    let _ = weak_img.upgrade_in_event_loop(move |ui| {
                        if gen_ref.load(Ordering::SeqCst) == gen {
                            ui.set_viewer_image(frame.into_slint_image());
                            ui.set_viewer_has_image(true);
                        }
                    });
                }
            })
            .await;
            return;
        }

        if entry.is_video && self.has_ffmpeg {
            let path_probe = path.clone();
            let meta = tokio::task::spawn_blocking(move || probe_video(&path_probe))
                .await
                .ok()
                .flatten();
            if self.gen.load(Ordering::SeqCst) != gen {
                return;
            }
            if let Some(m) = meta {
                self.active_video_meta = Some(m);
                let dur_label = format_duration(m.duration_sec);
                let _ = weak.upgrade_in_event_loop(move |ui| {
                    ui.set_viewer_dur_label(dur_label.into());
                });
                if autoplay_video {
                    self.start_video_at(0.0, weak);
                } else {
                    let path_thumb = path.clone();
                    let gen_ref = Arc::clone(&self.gen);
                    let _ = tokio::task::spawn_blocking(move || {
                        if let Some(frame) = extract_video_frame(&path_thumb, 0.2) {
                            let _ = weak.upgrade_in_event_loop(move |ui| {
                                if gen_ref.load(Ordering::SeqCst) == gen {
                                    ui.set_viewer_image(frame.into_slint_image());
                                    ui.set_viewer_has_image(true);
                                }
                            });
                        }
                    })
                    .await;
                }
            }
        }
    }

    fn start_video_at(&mut self, pos_sec: f64, weak: Weak<MainWindow>) {
        let Some(entry) = self.current().cloned() else {
            return;
        };
        let Some(meta) = self.active_video_meta else {
            return;
        };
        if !entry.is_video || !self.has_ffmpeg {
            return;
        }
        let clamped = pos_sec.clamp(0.0, meta.duration_sec.max(0.0));
        let gen = self.bump_gen();
        self.set_pos(clamped);
        self.is_playing = true;

        let frac = if meta.duration_sec > 0.05 {
            (clamped / meta.duration_sec).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        let pos_label = format_duration(clamped);
        let weak_ui = weak.clone();
        let _ = weak_ui.upgrade_in_event_loop(move |ui| {
            ui.set_viewer_is_playing(true);
            ui.set_viewer_progress(frac);
            ui.set_viewer_pos_label(pos_label.into());
        });

        let handle = spawn_video_playback(
            PathBuf::from(entry.path),
            meta,
            clamped,
            self.muted,
            gen,
            Arc::clone(&self.gen),
            Arc::clone(&self.position_sec),
            weak,
        );
        self.player = Some(handle);
    }

    pub fn toggle_play(&mut self, weak: Weak<MainWindow>) {
        if self.is_playing {
            self.stop_player();
            let _ = weak.upgrade_in_event_loop(|ui| ui.set_viewer_is_playing(false));
        } else {
            let mut pos = self.get_pos();
            if let Some(meta) = self.active_video_meta {
                if meta.duration_sec > 0.5 && pos >= meta.duration_sec - 0.35 {
                    pos = 0.0;
                }
            }
            self.start_video_at(pos, weak);
        }
    }

    pub fn seek_fraction(&mut self, frac: f32, weak: Weak<MainWindow>) {
        let Some(meta) = self.active_video_meta else {
            return;
        };
        let target = (frac.clamp(0.0, 1.0) as f64) * meta.duration_sec;
        self.seek_to(target, weak);
    }

    pub fn seek_delta(&mut self, delta_sec: f64, weak: Weak<MainWindow>) {
        let target = self.get_pos() + delta_sec;
        self.seek_to(target, weak);
    }

    fn seek_to(&mut self, target_sec: f64, weak: Weak<MainWindow>) {
        let Some(meta) = self.active_video_meta else {
            return;
        };
        let clamped = target_sec.clamp(0.0, meta.duration_sec.max(0.0));
        if self.is_playing {
            self.start_video_at(clamped, weak);
            return;
        }
        self.set_pos(clamped);
        let gen = self.bump_gen();
        let frac = if meta.duration_sec > 0.05 {
            (clamped / meta.duration_sec).clamp(0.0, 1.0) as f32
        } else {
            0.0
        };
        let label = format_duration(clamped);
        let weak_ui = weak.clone();
        let _ = weak_ui.upgrade_in_event_loop(move |ui| {
            ui.set_viewer_progress(frac);
            ui.set_viewer_pos_label(label.into());
        });
        let Some(entry) = self.current().cloned() else {
            return;
        };
        let gen_ref = Arc::clone(&self.gen);
        tokio::task::spawn_blocking(move || {
            if let Some(frame) = extract_video_frame(Path::new(&entry.path), clamped) {
                let _ = weak.upgrade_in_event_loop(move |ui| {
                    if gen_ref.load(Ordering::SeqCst) == gen {
                        ui.set_viewer_image(frame.into_slint_image());
                        ui.set_viewer_has_image(true);
                    }
                });
            }
        });
    }

    pub fn toggle_mute(&mut self, weak: Weak<MainWindow>) {
        self.muted = !self.muted;
        let muted = self.muted;
        let _ = weak.upgrade_in_event_loop(move |ui| ui.set_viewer_muted(muted));
        if self.is_playing {
            let pos = self.get_pos();
            self.start_video_at(pos, weak);
        }
    }

    pub fn play_external(&mut self) {
        if let Some(entry) = self.current().cloned() {
            self.stop_player();
            open_external_video_player(&entry.path);
        }
    }

    pub async fn save_current(&self, state: &AppState, weak: Weak<MainWindow>) {
        let Some(entry) = self.current().cloned() else {
            return;
        };
        match save_file_as_dialog(Path::new(&entry.path), &entry.name).await {
            Ok(Some(dest)) => {
                let fname = dest
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(&entry.name);
                state.show_toast(weak, &format!("Сохранено: {fname}"));
            }
            Ok(None) => {}
            Err(err) => state.show_toast(weak, &err),
        }
    }
}

fn build_gallery(
    engine: &RelayEngine,
    chat_id: Option<String>,
    target_path: &str,
) -> (Vec<ViewerMediaEntry>, usize) {
    let mut entries = Vec::new();
    if let Some(cid) = chat_id {
        if let Ok(messages) = engine.get_messages(cid, 300, None) {
            for msg in messages {
                let Some(media) = msg.media else { continue };
                let Some(path) = media.file_path else { continue };
                if !media.complete || !Path::new(&path).is_file() {
                    continue;
                }
                let p = Path::new(&path);
                let is_img = msg.kind == MessageKind::Image || is_image_path(p) || is_image_path(Path::new(&media.file_name));
                let is_vid = is_video_path(p) || is_video_path(Path::new(&media.file_name));
                if is_img || is_vid || path == target_path {
                    entries.push(ViewerMediaEntry {
                        path,
                        name: media.file_name,
                        size_label: format_bytes(media.size_bytes),
                        is_video: is_vid,
                        is_image: is_img && !is_vid,
                    });
                }
            }
        }
    }
    if let Some(pos) = entries.iter().position(|e| e.path == target_path) {
        return (entries, pos);
    }
    let p = Path::new(target_path);
    if p.is_file() {
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("Файл").to_string();
        let size = std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
        let is_vid = is_video_path(p);
        let is_img = is_image_path(p) && !is_vid;
        entries.push(ViewerMediaEntry {
            path: target_path.to_string(),
            name,
            size_label: format_bytes(size),
            is_video: is_vid,
            is_image: is_img,
        });
        let idx = entries.len() - 1;
        return (entries, idx);
    }
    (Vec::new(), 0)
}
