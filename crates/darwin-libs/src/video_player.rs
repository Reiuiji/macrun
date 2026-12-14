//! Real-time Linux Video Stage & Synchronized Audio Playback engine for macOS apps (QLab Video/Audio cues).
//!
//! Uses host `ffmpeg` to decode any container/codec (AV1/VP9 `.webm`, H.264/HEVC `.mp4`/`.mov`,
//! ProRes, MKV, still images, and audio-only files) into raw BGRA video frames presented directly
//! to a dedicated Wayland/X11 stage window via `darwin_gui::x11_backend`, alongside synchronized
//! PipeWire (`pw-play`) / ALSA (`aplay`) audio output.

use std::collections::HashMap;
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::host_bridges;

static SELECTED_DISPLAY_ID: AtomicU32 = AtomicU32::new(0);

/// Record the display ID selected in QLab Video Settings (`setSimpleStage:` / `"display:N"`).
pub fn set_selected_display_id(display_id: u32) {
    SELECTED_DISPLAY_ID.store(display_id, Ordering::Release);
    eprintln!("[macrun-video] selected video output display_id={display_id}");
}

pub fn selected_display_id() -> u32 {
    SELECTED_DISPLAY_ID.load(Ordering::Acquire)
}

struct ActivePlayback {
    cue_ptr: usize,
    path: String,
    stage_win_id: Option<u64>,
    duration_secs: f64,
    start_instant: Instant,
    paused_accum: Duration,
    pause_started: Option<Instant>,
    stop_flag: Arc<AtomicBool>,
    pause_flag: Arc<AtomicBool>,
    video_child: Arc<Mutex<Option<Child>>>,
    audio_ffmpeg: Arc<Mutex<Option<Child>>>,
    audio_sink: Arc<Mutex<Option<Child>>>,
}

static ACTIVE_PLAYBACKS: Mutex<Option<HashMap<usize, ActivePlayback>>> = Mutex::new(None);
static STAGE_WIN_ID: Mutex<Option<u64>> = Mutex::new(None);
static PROBED_DURATIONS: Mutex<Option<HashMap<String, f64>>> = Mutex::new(None);

/// Cached `ffprobe` media duration lookup (fast on repeat CueList redraws).
pub fn cached_media_duration(path: &str) -> f64 {
    if path.is_empty() || !std::path::Path::new(path).exists() {
        return 0.0;
    }
    if let Some(d) = PROBED_DURATIONS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(path).copied())
    {
        return d;
    }
    let dur = host_bridges::probe_media_streams(path)
        .map(|d| d.duration_secs)
        .filter(|&d| d.is_finite() && d > 0.0)
        .or_else(|| host_bridges::probe_media_file(path).map(|p| p.duration_secs))
        .unwrap_or(0.0);
    PROBED_DURATIONS
        .lock()
        .unwrap()
        .get_or_insert_with(HashMap::new)
        .insert(path.to_string(), dur);
    dur
}

fn kill_child(slot: &Arc<Mutex<Option<Child>>>) {
    if let Some(mut ch) = slot.lock().unwrap().take() {
        let _ = ch.kill();
        let _ = ch.wait();
    }
}

fn ensure_stage_window(w: u32, h: u32, title: &str, fullscreen_display_id: Option<u32>) -> u64 {
    let mut g = STAGE_WIN_ID.lock().unwrap();
    let wid = if let Some(wid) = *g {
        darwin_gui::x11_backend::resize_window(wid, w, h);
        darwin_gui::x11_backend::set_window_title(wid, title);
        darwin_gui::x11_backend::show_window(wid);
        wid
    } else {
        let wid = darwin_gui::x11_backend::create_window_ex(80, 60, w, h, title, false, 0);
        darwin_gui::x11_backend::show_window(wid);
        *g = Some(wid);
        wid
    };
    if let Some(did) = fullscreen_display_id {
        darwin_gui::x11_backend::set_window_fullscreen_on_display(wid, did);
    } else {
        darwin_gui::x11_backend::unset_window_fullscreen(wid);
    }
    wid
}

fn hide_stage_window_if_idle() {
    let still_video = ACTIVE_PLAYBACKS
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|m| m.values().any(|p| p.stage_win_id.is_some() && !p.stop_flag.load(Ordering::Acquire)));
    if !still_video {
        if let Some(wid) = *STAGE_WIN_ID.lock().unwrap() {
            darwin_gui::x11_backend::hide_window(wid);
        }
    }
}

fn is_still_image_path(path: &str) -> bool {
    let ext = std::path::Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "bmp" | "webp" | "tif" | "tiff" | "heic")
}

/// Compute target output stage dimensions preserving aspect ratio, capped to `1280x720`
/// (even numbers for fast ffmpeg scaling + smooth 24/30/60fps CPU decode of 4K AV1/HEVC).
pub fn compute_stage_size(src_w: u32, src_h: u32) -> (u32, u32) {
    if src_w == 0 || src_h == 0 {
        return (1280, 720);
    }
    let max_w = 1280.0_f64;
    let max_h = 720.0_f64;
    let scale = (max_w / src_w as f64).min(max_h / src_h as f64).min(1.0);
    let w = (((src_w as f64 * scale).round() as u32) & !1).clamp(320, 1280);
    let h = (((src_h as f64 * scale).round() as u32) & !1).clamp(180, 720);
    (w, h)
}

fn spawn_audio_pipeline(
    path: &str,
    start_secs: f64,
    audio_ffmpeg: Arc<Mutex<Option<Child>>>,
    audio_sink: Arc<Mutex<Option<Child>>>,
) {
    let mut ff_args: Vec<String> = vec![
        "-hide_banner".into(),
        "-loglevel".into(),
        "error".into(),
    ];
    if start_secs > 0.01 {
        ff_args.push("-ss".into());
        ff_args.push(format!("{start_secs:.3}"));
    }
    ff_args.extend([
        "-i".into(),
        path.to_string(),
        "-vn".into(),
        "-f".into(),
        "f32le".into(),
        "-ac".into(),
        "2".into(),
        "-ar".into(),
        "48000".into(),
        "-".into(),
    ]);
    let Ok(mut dec) = Command::new("ffmpeg")
        .args(&ff_args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return;
    };
    let Some(dec_stdout) = dec.stdout.take() else {
        let _ = dec.kill();
        return;
    };
    let sink = Command::new("pw-play")
        .args(["--format", "f32", "--rate", "48000", "--channels", "2", "-"])
        .stdin(Stdio::from(dec_stdout))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .or_else(|_| {
            // Re-spawn decoder for aplay fallback since dec_stdout was moved.
            let _ = dec.kill();
            let _ = dec.wait();
            let mut dec2 = Command::new("ffmpeg")
                .args(&ff_args)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()?;
            let s2 = dec2.stdout.take().ok_or_else(|| std::io::Error::other("no stdout"))?;
            dec = dec2;
            Command::new("aplay")
                .args(["-q", "-t", "raw", "-f", "FLOAT_LE", "-r", "48000", "-c", "2", "-"])
                .stdin(Stdio::from(s2))
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
        });
    match sink {
        Ok(sink_child) => {
            *audio_ffmpeg.lock().unwrap() = Some(dec);
            *audio_sink.lock().unwrap() = Some(sink_child);
        }
        Err(_) => {
            let _ = dec.kill();
            let _ = dec.wait();
        }
    }
}

/// Start real-time playback of a QLab Video or Audio cue on Linux.
/// Returns `true` if media playback started.
pub fn start_media_cue(cue_ptr: usize, path: &str, cue_title: &str, start_secs: f64) -> bool {
    if path.is_empty() || !std::path::Path::new(path).exists() {
        eprintln!("[macrun-video] file not found: {path:?}");
        return false;
    }
    // Stop any previous playback for this same cue so re-triggering GO restarts cleanly.
    stop_cue(cue_ptr);

    let detail = host_bridges::probe_media_streams(path);
    let duration_secs = detail
        .as_ref()
        .map(|d| d.duration_secs)
        .filter(|&d| d.is_finite() && d > 0.0)
        .unwrap_or_else(|| cached_media_duration(path));

    let vstream = detail
        .as_ref()
        .and_then(|d| d.streams.iter().find(|s| s.codec_type == "video"))
        .cloned();
    let has_audio = detail
        .as_ref()
        .is_some_and(|d| d.streams.iter().any(|s| s.codec_type == "audio"));
    let is_still = is_still_image_path(path);

    if vstream.is_none() && !has_audio && !is_still {
        eprintln!("[macrun-video] no playable audio/video streams in {path:?}");
        return false;
    }

    let stop_flag = Arc::new(AtomicBool::new(false));
    let pause_flag = Arc::new(AtomicBool::new(false));
    let video_child = Arc::new(Mutex::new(None));
    let audio_ffmpeg = Arc::new(Mutex::new(None));
    let audio_sink = Arc::new(Mutex::new(None));

    let stage_win_id = if let Some(ref vs) = vstream {
        let displays = darwin_gui::x11_backend::list_displays();
        let wanted_id = selected_display_id();
        let target_disp = displays
            .iter()
            .find(|d| wanted_id != 0 && d.display_id == wanted_id)
            .or_else(|| displays.first())
            .cloned();
        let force_fs = std::env::var_os("MACRUN_VIDEO_FULLSCREEN").is_some();
        let fullscreen_did = target_disp
            .as_ref()
            .filter(|d| !d.is_main || force_fs)
            .map(|d| d.display_id);
        let (sw, sh) = if let (Some(_), Some(d)) = (fullscreen_did, target_disp.as_ref()) {
            // Fit target display aspect ratio capped at 1920x1080 for smooth real-time decode
            let cap_w = d.width.min(1920) & !1;
            let cap_h = d.height.min(1080) & !1;
            (cap_w.max(640), cap_h.max(360))
        } else {
            compute_stage_size(vs.width, vs.height)
        };
        let disp_tag = target_disp
            .as_ref()
            .map(|d| d.name.as_str())
            .unwrap_or("Display");
        let title = if cue_title.is_empty() {
            format!("QLab Video Output [{disp_tag}]")
        } else {
            format!("QLab Video Output [{disp_tag}] — {cue_title}")
        };
        let wid = ensure_stage_window(sw, sh, &title, fullscreen_did);
        let fps = if vs.fps.is_finite() && vs.fps >= 1.0 && vs.fps <= 120.0 {
            vs.fps
        } else {
            24.0
        };
        eprintln!(
            "[macrun-video] playing {:?} ({}x{} -> {}x{} @ {:.2}fps, dur={:.2}s, audio={}, display={} fs={:?}) on win_id={}",
            path, vs.width, vs.height, sw, sh, fps, duration_secs, has_audio, disp_tag, fullscreen_did, wid
        );

        let path_owned = path.to_string();
        let sf = Arc::clone(&stop_flag);
        let pf = Arc::clone(&pause_flag);
        let vc = Arc::clone(&video_child);
        let af = Arc::clone(&audio_ffmpeg);
        let asink = Arc::clone(&audio_sink);

        std::thread::spawn(move || {
            if is_still {
                if let Some(mut bgra) = host_bridges::decode_video_frame_bgra(&path_owned, 0.0, sw, sh) {
                    darwin_gui::x11_backend::present_bgra(wid, sw, sh, sw * 4, bgra.as_mut_ptr());
                }
                while !sf.load(Ordering::Acquire) {
                    std::thread::sleep(Duration::from_millis(50));
                }
                return;
            }

            let vf = format!(
                "scale={sw}:{sh}:force_original_aspect_ratio=decrease,pad={sw}:{sh}:(ow-iw)/2:(oh-ih)/2"
            );
            let mut args: Vec<String> = vec![
                "-hide_banner".into(),
                "-loglevel".into(),
                "error".into(),
            ];
            if start_secs > 0.01 {
                args.push("-ss".into());
                args.push(format!("{start_secs:.3}"));
            }
            args.extend([
                "-i".into(),
                path_owned.clone(),
                "-an".into(),
                "-vf".into(),
                vf,
                "-pix_fmt".into(),
                "bgra".into(),
                "-f".into(),
                "rawvideo".into(),
                "-".into(),
            ]);

            let Ok(mut child) = Command::new("ffmpeg")
                .args(&args)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
            else {
                sf.store(true, Ordering::Release);
                return;
            };
            let Some(mut stdout) = child.stdout.take() else {
                let _ = child.kill();
                sf.store(true, Ordering::Release);
                return;
            };
            *vc.lock().unwrap() = Some(child);

            let frame_bytes = (sw as usize) * (sh as usize) * 4;
            let mut buf = vec![0u8; frame_bytes];
            let frame_dur = Duration::from_secs_f64(1.0 / fps);
            let mut next_frame_at = Instant::now();
            let mut frames_shown = 0u64;

            while !sf.load(Ordering::Acquire) {
                while pf.load(Ordering::Acquire) && !sf.load(Ordering::Acquire) {
                    std::thread::sleep(Duration::from_millis(25));
                    next_frame_at = Instant::now();
                }
                if sf.load(Ordering::Acquire) {
                    break;
                }
                if stdout.read_exact(&mut buf).is_err() {
                    break;
                }
                let now = Instant::now();
                if next_frame_at > now {
                    std::thread::sleep(next_frame_at - now);
                } else if now.duration_since(next_frame_at) > frame_dur * 3 {
                    // Resync if decoder lagged slightly on a 4K keyframe
                    next_frame_at = now;
                }
                if sf.load(Ordering::Acquire) {
                    break;
                }
                darwin_gui::x11_backend::present_bgra(wid, sw, sh, sw * 4, buf.as_mut_ptr());
                frames_shown += 1;
                next_frame_at += frame_dur;
            }

            eprintln!("[macrun-video] finished cue=0x{cue_ptr:x} after {frames_shown} frames");
            sf.store(true, Ordering::Release);
            kill_child(&vc);
            kill_child(&af);
            kill_child(&asink);
            if let Some(m) = ACTIVE_PLAYBACKS.lock().unwrap().as_mut() {
                m.remove(&cue_ptr);
            }
            hide_stage_window_if_idle();
        });
        Some(wid)
    } else {
        eprintln!(
            "[macrun-video] playing audio-only {:?} (dur={:.2}s)",
            path, duration_secs
        );
        None
    };

    if has_audio {
        spawn_audio_pipeline(
            path,
            start_secs,
            Arc::clone(&audio_ffmpeg),
            Arc::clone(&audio_sink),
        );
    }

    ACTIVE_PLAYBACKS
        .lock()
        .unwrap()
        .get_or_insert_with(HashMap::new)
        .insert(
            cue_ptr,
            ActivePlayback {
                cue_ptr,
                path: path.to_string(),
                stage_win_id,
                duration_secs,
                start_instant: Instant::now(),
                paused_accum: Duration::ZERO,
                pause_started: None,
                stop_flag,
                pause_flag,
                video_child,
                audio_ffmpeg,
                audio_sink,
            },
        );
    true
}

pub fn stop_cue(cue_ptr: usize) {
    let pb = ACTIVE_PLAYBACKS
        .lock()
        .unwrap()
        .as_mut()
        .and_then(|m| m.remove(&cue_ptr));
    if let Some(p) = pb {
        p.stop_flag.store(true, Ordering::Release);
        kill_child(&p.video_child);
        kill_child(&p.audio_ffmpeg);
        kill_child(&p.audio_sink);
        hide_stage_window_if_idle();
    }
}

pub fn stop_all() {
    let all: Vec<ActivePlayback> = ACTIVE_PLAYBACKS
        .lock()
        .unwrap()
        .as_mut()
        .map(|m| m.drain().map(|(_, v)| v).collect())
        .unwrap_or_default();
    for p in all {
        p.stop_flag.store(true, Ordering::Release);
        kill_child(&p.video_child);
        kill_child(&p.audio_ffmpeg);
        kill_child(&p.audio_sink);
    }
    hide_stage_window_if_idle();
}

pub fn toggle_pause_all() {
    if let Some(m) = ACTIVE_PLAYBACKS.lock().unwrap().as_mut() {
        for p in m.values_mut() {
            let now_paused = !p.pause_flag.load(Ordering::Acquire);
            p.pause_flag.store(now_paused, Ordering::Release);
            if now_paused {
                p.pause_started = Some(Instant::now());
            } else if let Some(ps) = p.pause_started.take() {
                p.paused_accum += ps.elapsed();
            }
        }
    }
}

/// If `win_id` is our Video Stage window, stop playback, hide it, and return `true`.
pub fn handle_stage_window_close(win_id: u64) -> bool {
    let is_stage = STAGE_WIN_ID.lock().unwrap().is_some_and(|w| w == win_id);
    if is_stage {
        stop_all();
        true
    } else {
        false
    }
}

pub fn is_stage_window(win_id: u64) -> bool {
    STAGE_WIN_ID.lock().unwrap().is_some_and(|w| w == win_id)
}

/// Returns `(elapsed_secs, duration_secs, is_paused)` if `cue_ptr` is currently playing.
pub fn active_playback_info(cue_ptr: usize) -> Option<(f64, f64, bool)> {
    let g = ACTIVE_PLAYBACKS.lock().unwrap();
    let p = g.as_ref()?.get(&cue_ptr)?;
    if p.stop_flag.load(Ordering::Acquire) {
        return None;
    }
    let paused = p.pause_flag.load(Ordering::Acquire);
    let paused_extra = p.pause_started.map(|t| t.elapsed()).unwrap_or(Duration::ZERO);
    let elapsed = p
        .start_instant
        .elapsed()
        .saturating_sub(p.paused_accum + paused_extra)
        .as_secs_f64();
    let _ = (&p.cue_ptr, &p.path);
    Some((elapsed, p.duration_secs, paused))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compute_stage_size_preserves_aspect_and_caps_4k() {
        assert_eq!(compute_stage_size(3840, 2160), (1280, 720));
        assert_eq!(compute_stage_size(1920, 1080), (1280, 720));
        assert_eq!(compute_stage_size(640, 480), (640, 480));
        assert_eq!(compute_stage_size(0, 0), (1280, 720));
    }
}
