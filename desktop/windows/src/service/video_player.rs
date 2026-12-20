use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use slint::Weak;

use crate::MainWindow;

const TARGET_FPS: f64 = 24.0;
const MAX_VIDEO_WIDTH: u32 = 960;
const MAX_VIDEO_HEIGHT: u32 = 640;

#[derive(Debug, Clone, Copy)]
pub struct VideoMeta {
    pub width: u32,
    pub height: u32,
    pub duration_sec: f64,
}

fn configure_hidden(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

pub fn has_ffmpeg_tools() -> bool {
    command_exists("ffmpeg") && command_exists("ffprobe")
}

pub fn command_exists(name: &str) -> bool {
    let checker = if cfg!(windows) { "where" } else { "which" };
    let mut cmd = Command::new(checker);
    configure_hidden(&mut cmd)
        .arg(name)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

pub fn format_duration(sec: f64) -> String {
    let total = sec.max(0.0).round() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

pub fn probe_video(path: &Path) -> Option<VideoMeta> {
    let mut cmd = Command::new("ffprobe");
    let out = configure_hidden(&mut cmd)
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height:format=duration",
            "-of",
            "default=noprint_wrappers=1",
        ])
        .arg(path)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let mut width = 0u32;
    let mut height = 0u32;
    let mut duration_sec = 0.0f64;
    for line in text.lines() {
        if let Some(v) = line.strip_prefix("width=") {
            width = v.trim().parse().unwrap_or(0);
        } else if let Some(v) = line.strip_prefix("height=") {
            height = v.trim().parse().unwrap_or(0);
        } else if let Some(v) = line.strip_prefix("duration=") {
            duration_sec = v.trim().parse().unwrap_or(0.0);
        }
    }
    if width == 0 || height == 0 {
        return None;
    }
    Some(VideoMeta {
        width,
        height,
        duration_sec: duration_sec.max(0.0),
    })
}

pub fn scaled_even_dims(w: u32, h: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    let sw = max_w as f64 / w.max(1) as f64;
    let sh = max_h as f64 / h.max(1) as f64;
    let scale = sw.min(sh).min(1.0);
    let nw = ((w as f64 * scale).round() as u32).max(2) & !1;
    let nh = ((h as f64 * scale).round() as u32).max(2) & !1;
    (nw, nh)
}

pub fn extract_video_frame(path: &Path, pos_sec: f64) -> Option<crate::service::files::DecodedFrame> {
    let mut cmd = Command::new("ffmpeg");
    let out = configure_hidden(&mut cmd)
        .args(["-hide_banner", "-loglevel", "error", "-ss"])
        .arg(format!("{:.3}", pos_sec.max(0.0)))
        .arg("-i")
        .arg(path)
        .args([
            "-frames:v",
            "1",
            "-vf",
            "scale=w=960:h=640:force_original_aspect_ratio=decrease",
            "-f",
            "image2pipe",
            "-vcodec",
            "png",
            "-",
        ])
        .output()
        .ok()?;
    if !out.status.success() || out.stdout.is_empty() {
        return None;
    }
    let img = image::load_from_memory(&out.stdout).ok()?.to_rgba8();
    Some(crate::service::files::DecodedFrame {
        width: img.width(),
        height: img.height(),
        rgba: img.into_raw(),
    })
}

struct ActiveChildren {
    video: Option<Child>,
    audio_ffmpeg: Option<Child>,
    audio_player: Option<Child>,
}

impl ActiveChildren {
    fn kill_all(&mut self) {
        for c in [&mut self.video, &mut self.audio_ffmpeg, &mut self.audio_player] {
            if let Some(mut child) = c.take() {
                let _ = child.kill();
                let _ = child.wait();
            }
        }
    }
}

impl Drop for ActiveChildren {
    fn drop(&mut self) {
        self.kill_all();
    }
}

pub struct VideoPlayerHandle {
    cancel: Arc<AtomicBool>,
    children: Arc<Mutex<ActiveChildren>>,
}

impl VideoPlayerHandle {
    pub fn stop(&self) {
        self.cancel.store(true, Ordering::SeqCst);
        if let Ok(mut guard) = self.children.lock() {
            guard.kill_all();
        }
    }
}

impl Drop for VideoPlayerHandle {
    fn drop(&mut self) {
        self.stop();
    }
}

#[allow(clippy::too_many_arguments)]
pub fn spawn_video_playback(
    path: PathBuf,
    meta: VideoMeta,
    start_pos_sec: f64,
    muted: bool,
    gen: u64,
    current_gen: Arc<AtomicU64>,
    position_slot: Arc<Mutex<f64>>,
    weak: Weak<MainWindow>,
) -> VideoPlayerHandle {
    let cancel = Arc::new(AtomicBool::new(false));
    let children = Arc::new(Mutex::new(ActiveChildren {
        video: None,
        audio_ffmpeg: None,
        audio_player: None,
    }));

    let (tw, th) = scaled_even_dims(meta.width, meta.height, MAX_VIDEO_WIDTH, MAX_VIDEO_HEIGHT);
    let cancel_thread = Arc::clone(&cancel);
    let children_thread = Arc::clone(&children);

    std::thread::spawn(move || {
        let mut video_cmd = Command::new("ffmpeg");
        configure_hidden(&mut video_cmd)
            .args(["-hide_banner", "-loglevel", "error", "-ss"])
            .arg(format!("{:.3}", start_pos_sec.max(0.0)))
            .arg("-i")
            .arg(&path)
            .args([
                "-vf",
                &format!("scale={tw}:{th}"),
                "-r",
                &format!("{TARGET_FPS:.0}"),
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgba",
                "-",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null());

        let mut video_child = match video_cmd.spawn() {
            Ok(c) => c,
            Err(err) => {
                log::warn!("ffmpeg video spawn failed: {err}");
                let gen_check = Arc::clone(&current_gen);
                let _ = weak.upgrade_in_event_loop(move |ui| {
                    if gen_check.load(Ordering::SeqCst) == gen {
                        ui.set_viewer_is_playing(false);
                    }
                });
                return;
            }
        };
        let Some(mut stdout) = video_child.stdout.take() else {
            let _ = video_child.kill();
            let gen_check = Arc::clone(&current_gen);
            let _ = weak.upgrade_in_event_loop(move |ui| {
                if gen_check.load(Ordering::SeqCst) == gen {
                    ui.set_viewer_is_playing(false);
                }
            });
            return;
        };

        let (audio_ffmpeg, audio_player) = if !muted {
            spawn_audio_pipe(&path, start_pos_sec)
        } else {
            (None, None)
        };

        if let Ok(mut guard) = children_thread.lock() {
            if cancel_thread.load(Ordering::SeqCst) {
                let _ = video_child.kill();
                let _ = video_child.wait();
                if let Some(mut a) = audio_ffmpeg {
                    let _ = a.kill();
                }
                if let Some(mut p) = audio_player {
                    let _ = p.kill();
                }
                return;
            }
            guard.video = Some(video_child);
            guard.audio_ffmpeg = audio_ffmpeg;
            guard.audio_player = audio_player;
        }

        let frame_bytes = (tw as usize) * (th as usize) * 4;
        let mut buf = vec![0u8; frame_bytes];
        let frame_dur = Duration::from_secs_f64(1.0 / TARGET_FPS);
        let started = Instant::now();
        let mut frame_idx: u64 = 0;

        loop {
            if cancel_thread.load(Ordering::SeqCst) || current_gen.load(Ordering::SeqCst) != gen {
                break;
            }
            if stdout.read_exact(&mut buf).is_err() {
                break;
            }
            let pos = (start_pos_sec + frame_idx as f64 / TARGET_FPS)
                .min(meta.duration_sec.max(start_pos_sec));
            if let Ok(mut slot) = position_slot.lock() {
                *slot = pos;
            }
            let frame_copy = buf.clone();
            let frac = if meta.duration_sec > 0.05 {
                (pos / meta.duration_sec).clamp(0.0, 1.0) as f32
            } else {
                0.0
            };
            let time_label = format_duration(pos);
            let update_clock = frame_idx % 4 == 0;
            let current_gen_check = Arc::clone(&current_gen);
            let _ = weak.upgrade_in_event_loop(move |ui| {
                if current_gen_check.load(Ordering::SeqCst) != gen {
                    return;
                }
                let pix = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(
                    &frame_copy,
                    tw,
                    th,
                );
                ui.set_viewer_image(slint::Image::from_rgba8(pix));
                ui.set_viewer_has_image(true);
                if update_clock {
                    ui.set_viewer_progress(frac);
                    ui.set_viewer_pos_label(time_label.into());
                }
            });

            frame_idx += 1;
            let target_time = frame_dur.mul_f64(frame_idx as f64);
            let elapsed = started.elapsed();
            if target_time > elapsed {
                let mut remain = target_time - elapsed;
                while remain > Duration::ZERO && !cancel_thread.load(Ordering::SeqCst) {
                    let step = remain.min(Duration::from_millis(12));
                    std::thread::sleep(step);
                    remain = remain.saturating_sub(step);
                }
            }
        }

        if let Ok(mut guard) = children_thread.lock() {
            guard.kill_all();
        }
        if !cancel_thread.load(Ordering::SeqCst) && current_gen.load(Ordering::SeqCst) == gen {
            let gen_check = Arc::clone(&current_gen);
            let _ = weak.upgrade_in_event_loop(move |ui| {
                if gen_check.load(Ordering::SeqCst) == gen {
                    ui.set_viewer_is_playing(false);
                }
            });
        }
    });

    VideoPlayerHandle { cancel, children }
}

fn spawn_audio_pipe(path: &Path, start_pos_sec: f64) -> (Option<Child>, Option<Child>) {
    // On Windows, `ffplay` ships alongside `ffmpeg` and plays audio without needing PulseAudio/PipeWire.
    if cfg!(windows) {
        if command_exists("ffplay") {
            let mut cmd = Command::new("ffplay");
            let child = configure_hidden(&mut cmd)
                .args(["-nodisp", "-autoexit", "-vn", "-loglevel", "quiet", "-ss"])
                .arg(format!("{:.3}", start_pos_sec.max(0.0)))
                .arg(path)
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .ok();
            return (None, child);
        }
        return (None, None);
    }

    let sink_bin = if command_exists("pw-play") {
        ("pw-play", vec!["-"])
    } else if command_exists("aplay") {
        ("aplay", vec!["-q", "-"])
    } else {
        return (None, None);
    };

    let mut ff = match Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-ss"])
        .arg(format!("{:.3}", start_pos_sec.max(0.0)))
        .arg("-i")
        .arg(path)
        .args(["-vn", "-ac", "2", "-ar", "48000", "-f", "wav", "-"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(c) => c,
        Err(_) => return (None, None),
    };
    let Some(audio_out) = ff.stdout.take() else {
        let _ = ff.kill();
        return (None, None);
    };
    let sink = match Command::new(sink_bin.0)
        .args(&sink_bin.1)
        .stdin(Stdio::from(audio_out))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(c) => c,
        Err(_) => {
            let _ = ff.kill();
            return (None, None);
        }
    };
    (Some(ff), Some(sink))
}
