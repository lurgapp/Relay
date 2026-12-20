use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex};

use relay_core::{Message, MessageKind};
use tokio::sync::mpsc::UnboundedSender;

use crate::service::files::{is_image_path, is_video_path, load_rgba_image, DecodedFrame};
use crate::service::video_player::{extract_video_frame, has_ffmpeg_tools};

const THUMB_MAX_SIDE: u32 = 360;
const MAX_CACHE_ENTRIES: usize = 80;

pub struct ThumbnailCache {
    entries: Arc<Mutex<HashMap<String, Option<DecodedFrame>>>>,
    in_flight: Arc<Mutex<HashSet<String>>>,
    has_ffmpeg: bool,
}

impl Default for ThumbnailCache {
    fn default() -> Self {
        Self {
            entries: Arc::new(Mutex::new(HashMap::new())),
            in_flight: Arc::new(Mutex::new(HashSet::new())),
            has_ffmpeg: has_ffmpeg_tools(),
        }
    }
}

impl ThumbnailCache {
    /// Returns cached `(msg_index, frame)` pairs for completed media messages
    /// and schedules background decoding for any missing thumbnails.
    pub fn collect_and_schedule(
        &self,
        messages: &[Message],
        refresh_tx: &UnboundedSender<()>,
    ) -> Vec<(usize, DecodedFrame)> {
        let mut ready = Vec::new();
        let mut missing: Vec<(String, bool)> = Vec::new();

        let cache = match self.entries.lock() {
            Ok(g) => g,
            Err(_) => return ready,
        };
        let mut inflight = match self.in_flight.lock() {
            Ok(g) => g,
            Err(_) => return ready,
        };

        for (idx, msg) in messages.iter().enumerate() {
            let Some(media) = &msg.media else { continue };
            let Some(path) = &media.file_path else { continue };
            if !media.complete || path.is_empty() {
                continue;
            }
            let p = Path::new(path);
            let name_p = Path::new(&media.file_name);
            let is_vid = is_video_path(p) || is_video_path(name_p);
            let is_img = !is_vid
                && (msg.kind == MessageKind::Image || is_image_path(p) || is_image_path(name_p));
            if !is_img && !(is_vid && self.has_ffmpeg) {
                continue;
            }
            if let Some(cached) = cache.get(path) {
                if let Some(frame) = cached {
                    ready.push((idx, frame.clone()));
                }
            } else if inflight.insert(path.clone()) {
                missing.push((path.clone(), is_vid));
            }
        }
        drop(inflight);
        drop(cache);

        if !missing.is_empty() {
            let entries = Arc::clone(&self.entries);
            let in_flight = Arc::clone(&self.in_flight);
            let refresh = refresh_tx.clone();
            tokio::task::spawn_blocking(move || {
                let mut decoded_any = false;
                for (path_str, is_vid) in missing {
                    let path = Path::new(&path_str);
                    let frame = if path.is_file() {
                        if is_vid {
                            extract_video_frame(path, 0.25)
                        } else {
                            load_rgba_image(path, THUMB_MAX_SIDE)
                        }
                    } else {
                        None
                    };
                    if frame.is_some() {
                        decoded_any = true;
                    }
                    if let Ok(mut guard) = entries.lock() {
                        if guard.len() >= MAX_CACHE_ENTRIES {
                            if let Some(old_key) = guard.keys().next().cloned() {
                                guard.remove(&old_key);
                            }
                        }
                        guard.insert(path_str.clone(), frame);
                    }
                    if let Ok(mut inf) = in_flight.lock() {
                        inf.remove(&path_str);
                    }
                }
                if decoded_any {
                    let _ = refresh.send(());
                }
            });
        }

        ready
    }
}
