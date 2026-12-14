//! Real-time Linux Video Stage & Synchronized Audio Playback engine for macOS apps (QLab Video/Audio/Fade cues).
//!
//! Uses host `ffmpeg` to decode any container/codec (AV1/VP9 `.webm`, H.264/HEVC `.mp4`/`.mov`,
//! ProRes, MKV, still images, and audio-only files) into raw BGRA video frames composited with
//! live 2D affine geometry (translation, scale, rotation) and opacity onto a dedicated Wayland/X11
//! stage window (with real multi-monitor fullscreen targeting via `xdg_toplevel::set_fullscreen`),
//! alongside synchronized PipeWire (`pw-play --target <sink>`) / ALSA (`aplay`) audio output with
//! live per-sample gain ramping for smooth Fade cues and Panic fade-outs.

use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::io::{Read, Write};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use crate::host_bridges;

// Direct PipeWire-Pulse / PulseAudio simple playback API via dlopen("libpulse-simple.so.0").
// Avoids depending on external CLI tools (`pw-play`/`aplay`) that may be absent inside containers
// such as Arch distrobox (`archeon`) while connecting straight to `$XDG_RUNTIME_DIR/pulse/native`.
#[repr(C)]
struct PaSampleSpec {
    format: c_int, // PA_SAMPLE_FLOAT32LE = 5
    rate: u32,
    channels: u8,
}

type PaSimpleNewFn = unsafe extern "C" fn(
    server: *const c_char,
    name: *const c_char,
    dir: c_int, // PA_STREAM_PLAYBACK = 1
    dev: *const c_char,
    stream_name: *const c_char,
    ss: *const PaSampleSpec,
    map: *const c_void,
    attr: *const c_void,
    error: *mut c_int,
) -> *mut c_void;

type PaSimpleWriteFn = unsafe extern "C" fn(
    s: *mut c_void,
    data: *const c_void,
    bytes: usize,
    error: *mut c_int,
) -> c_int;

type PaSimpleFreeFn = unsafe extern "C" fn(s: *mut c_void);

struct PaSimpleFns {
    new: PaSimpleNewFn,
    write: PaSimpleWriteFn,
    free: PaSimpleFreeFn,
}

unsafe extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

fn load_pa_simple() -> Option<&'static PaSimpleFns> {
    static PA: OnceLock<Option<PaSimpleFns>> = OnceLock::new();
    PA.get_or_init(|| unsafe {
        let candidates: [&CStr; 3] = [
            c"libpulse-simple.so.0",
            c"libpulse-simple.so",
            c"/usr/lib/libpulse-simple.so.0",
        ];
        for lib in candidates {
            let h = dlopen(lib.as_ptr(), 1 /* RTLD_LAZY */);
            if h.is_null() {
                continue;
            }
            let p_new = dlsym(h, c"pa_simple_new".as_ptr());
            let p_write = dlsym(h, c"pa_simple_write".as_ptr());
            let p_free = dlsym(h, c"pa_simple_free".as_ptr());
            if !p_new.is_null() && !p_write.is_null() && !p_free.is_null() {
                return Some(PaSimpleFns {
                    new: core::mem::transmute(p_new),
                    write: core::mem::transmute(p_write),
                    free: core::mem::transmute(p_free),
                });
            }
        }
        None
    })
    .as_ref()
}

enum AudioSinkWriter {
    PulseSimple {
        fns: &'static PaSimpleFns,
        handle: *mut c_void,
    },
    ChildPipe(ChildStdin),
}

impl AudioSinkWriter {
    fn write_pcm(&mut self, bytes: &[u8]) -> bool {
        match self {
            AudioSinkWriter::PulseSimple { fns, handle } => {
                let mut err: c_int = 0;
                unsafe { (fns.write)(*handle, bytes.as_ptr() as *const c_void, bytes.len(), &raw mut err) == 0 }
            }
            AudioSinkWriter::ChildPipe(stdin) => stdin.write_all(bytes).is_ok(),
        }
    }
}

impl Drop for AudioSinkWriter {
    fn drop(&mut self) {
        if let AudioSinkWriter::PulseSimple { fns, handle } = self {
            if !handle.is_null() {
                unsafe { (fns.free)(*handle) };
                *handle = core::ptr::null_mut();
            }
        }
    }
}

fn open_audio_sink(
    sink_node: Option<&str>,
    audio_sink_slot: &Arc<Mutex<Option<Child>>>,
) -> Option<AudioSinkWriter> {
    let target = sink_node.filter(|n| !n.is_empty() && *n != "macrun-default-audio-device");

    // 1. Direct libpulse-simple.so.0 (PipeWire-Pulse / PulseAudio): works on host & containers.
    if let Some(fns) = load_pa_simple() {
        let ss = PaSampleSpec {
            format: 5, // PA_SAMPLE_FLOAT32LE
            rate: 48000,
            channels: 2,
        };
        let dev_c = target.and_then(|s| CString::new(s).ok());
        let mut err: c_int = 0;
        let mut handle = unsafe {
            (fns.new)(
                core::ptr::null(),
                c"QLab".as_ptr(),
                1, // PA_STREAM_PLAYBACK
                dev_c.as_ref().map_or(core::ptr::null(), |c| c.as_ptr()),
                c"Playback".as_ptr(),
                &raw const ss,
                core::ptr::null(),
                core::ptr::null(),
                &raw mut err,
            )
        };
        if handle.is_null() && dev_c.is_some() {
            // Retry with system default sink if the saved sink name is unavailable
            handle = unsafe {
                (fns.new)(
                    core::ptr::null(),
                    c"QLab".as_ptr(),
                    1,
                    core::ptr::null(),
                    c"Playback".as_ptr(),
                    &raw const ss,
                    core::ptr::null(),
                    core::ptr::null(),
                    &raw mut err,
                )
            };
        }
        if !handle.is_null() {
            return Some(AudioSinkWriter::PulseSimple { fns, handle });
        }
    }

    // 2. Fallback subprocess sinks: pw-play --raw, pw-cat -p --raw, paplay --raw, aplay, ffmpeg -f pulse
    let mut pw_args: Vec<String> = vec!["--raw".into()];
    if let Some(node) = target {
        pw_args.push("--target".into());
        pw_args.push(node.to_string());
    }
    pw_args.extend([
        "--format".into(),
        "f32".into(),
        "--rate".into(),
        "48000".into(),
        "--channels".into(),
        "2".into(),
        "-".into(),
    ]);
    let mut pwcat_args: Vec<String> = vec!["-p".into()];
    pwcat_args.extend(pw_args.iter().cloned());

    let mut pa_args: Vec<String> = vec![
        "--raw".into(),
        "--format=float32le".into(),
        "--rate=48000".into(),
        "--channels=2".into(),
    ];
    if let Some(node) = target {
        pa_args.push(format!("--device={node}"));
    }

    let ff_pulse_out = target.unwrap_or("default").to_string();
    let spawn_pipe = |prog: &str, args: &[&str]| -> Option<Child> {
        Command::new(prog)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .ok()
    };

    let pw_refs: Vec<&str> = pw_args.iter().map(|s| s.as_str()).collect();
    let pwcat_refs: Vec<&str> = pwcat_args.iter().map(|s| s.as_str()).collect();
    let pa_refs: Vec<&str> = pa_args.iter().map(|s| s.as_str()).collect();

    let mut sink_child = spawn_pipe("pw-play", &pw_refs)
        .or_else(|| spawn_pipe("pw-cat", &pwcat_refs))
        .or_else(|| spawn_pipe("paplay", &pa_refs))
        .or_else(|| {
            spawn_pipe(
                "aplay",
                &["-q", "-t", "raw", "-f", "FLOAT_LE", "-r", "48000", "-c", "2", "-"],
            )
        })
        .or_else(|| {
            spawn_pipe(
                "ffmpeg",
                &[
                    "-hide_banner",
                    "-loglevel",
                    "error",
                    "-f",
                    "f32le",
                    "-ar",
                    "48000",
                    "-ac",
                    "2",
                    "-i",
                    "pipe:0",
                    "-f",
                    "pulse",
                    &ff_pulse_out,
                ],
            )
        })?;
    let Some(sink_in) = sink_child.stdin.take() else {
        let _ = sink_child.kill();
        let _ = sink_child.wait();
        return None;
    };
    *audio_sink_slot.lock().unwrap() = Some(sink_child);
    Some(AudioSinkWriter::ChildPipe(sink_in))
}

static SELECTED_DISPLAY_ID: AtomicU32 = AtomicU32::new(0);
static SELECTED_AUDIO_SINK: Mutex<Option<String>> = Mutex::new(None);
static NEXT_PLAYBACK_ID: AtomicU64 = AtomicU64::new(1);

fn percent_decode_path(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = (bytes[i + 1] as char).to_digit(16);
            let lo = (bytes[i + 2] as char).to_digit(16);
            if let (Some(h), Some(l)) = (hi, lo) {
                out.push(((h << 4) | l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| input.to_string())
}

fn is_appledouble_sidecar(path: &std::path::Path) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    if let Ok(mut f) = std::fs::File::open(path) {
        let mut magic = [0u8; 4];
        if f.read_exact(&mut magic).is_ok() && magic == [0x00, 0x05, 0x16, 0x07] {
            return true;
        }
    }
    meta.len() <= 8192
}

/// Normalize a media file path coming from QLab / NSURL / Linux file dialogs into a real host path:
/// - Strips `file://localhost` or `file://` URL prefixes and percent-decodes UTF-8 escapes.
/// - Translates macOS virtual paths (`/Users/...`, `/Volumes/...`) via `darwin_sys::vfs`.
/// - Remaps macOS AppleDouble resource-fork sidecars (`._Foo.aif`, magic `00 05 16 07`) to the
///   real sibling media file (`Foo.aif`) when present in the same directory.
pub fn normalize_host_media_path(raw: &str) -> String {
    let trimmed = raw.trim().trim_matches('\0');
    if trimmed.is_empty() {
        return String::new();
    }
    let decoded = if let Some(rest) = trimmed.strip_prefix("file://localhost") {
        percent_decode_path(rest)
    } else if let Some(rest) = trimmed.strip_prefix("file://") {
        percent_decode_path(rest)
    } else {
        trimmed.to_string()
    };

    let mut host = if std::path::Path::new(&decoded).exists() {
        decoded
    } else {
        let translated = darwin_sys::vfs::translate_path_str(&decoded);
        if std::path::Path::new(&translated).exists() {
            translated
        } else {
            let pct = percent_decode_path(&decoded);
            if pct != decoded && std::path::Path::new(&pct).exists() {
                pct
            } else {
                let pct_tr = darwin_sys::vfs::translate_path_str(&pct);
                if std::path::Path::new(&pct_tr).exists() {
                    pct_tr
                } else {
                    translated
                }
            }
        }
    };

    let p = std::path::Path::new(&host);
    if let (Some(parent), Some(fname)) = (p.parent(), p.file_name().and_then(|s| s.to_str())) {
        if let Some(real_name) = fname.strip_prefix("._") {
            if !real_name.is_empty() {
                let sibling = parent.join(real_name);
                if sibling.is_file() && is_appledouble_sidecar(p) {
                    let remapped = sibling.to_string_lossy().into_owned();
                    eprintln!("[macrun-video] remapped AppleDouble sidecar {host:?} -> {remapped:?}");
                    host = remapped;
                }
            }
        }
    }
    host
}

/// Record the display ID selected in QLab Video Settings (`setSimpleStage:` / `"display:N"`).
pub fn set_selected_display_id(display_id: u32) {
    SELECTED_DISPLAY_ID.store(display_id, Ordering::Release);
    eprintln!("[macrun-video] selected video output display_id={display_id}");
}

pub fn selected_display_id() -> u32 {
    SELECTED_DISPLAY_ID.load(Ordering::Acquire)
}

/// Record the PipeWire sink node selected in QLab Audio Settings (`setPatchDevice:`).
pub fn set_selected_audio_sink(node_name: String) {
    if node_name.is_empty() {
        *SELECTED_AUDIO_SINK.lock().unwrap() = None;
        eprintln!("[macrun-video] reset audio output sink to system default");
    } else {
        eprintln!("[macrun-video] selected audio output sink={node_name:?}");
        *SELECTED_AUDIO_SINK.lock().unwrap() = Some(node_name);
    }
}

pub fn selected_audio_sink() -> Option<String> {
    SELECTED_AUDIO_SINK.lock().unwrap().clone()
}

/// Convert QLab audio level in decibels to linear gain (`<= -60 dB` is `-INF` / silence).
pub fn db_to_linear(db: f64) -> f32 {
    if !db.is_finite() || db <= -60.0 {
        return 0.0;
    }
    (10.0_f64.powf(db / 20.0) as f32).clamp(0.0, 4.0)
}

/// Per-cue playback configuration read from QLab's `VideoCue` / `AudioCue` properties.
#[derive(Clone, Debug)]
pub struct CuePlaybackSpec {
    pub start_secs: f64,
    pub end_secs: Option<f64>,
    pub play_count: u32,
    pub infinite_loop: bool,
    pub opacity: f32,
    pub translation_x: f32,
    pub translation_y: f32,
    pub scale_x: f32,
    pub scale_y: f32,
    pub rotation_deg: f32,
    pub volume_gain: f32,
    pub audio_sink: Option<String>,
    pub display_id: Option<u32>,
    pub audio_only: bool,
}

impl Default for CuePlaybackSpec {
    fn default() -> Self {
        Self {
            start_secs: 0.0,
            end_secs: None,
            play_count: 1,
            infinite_loop: false,
            opacity: 1.0,
            translation_x: 0.0,
            translation_y: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            rotation_deg: 0.0,
            volume_gain: 1.0,
            audio_sink: None,
            display_id: None,
            audio_only: false,
        }
    }
}

/// Target animation parameters triggered by a QLab `FadeCue`.
#[derive(Clone, Debug, Default)]
pub struct FadeCueSpec {
    pub duration_secs: f32,
    pub stop_target_when_done: bool,
    pub target_opacity: Option<f32>,
    pub target_tx: Option<f32>,
    pub target_ty: Option<f32>,
    pub target_sx: Option<f32>,
    pub target_sy: Option<f32>,
    pub target_rot_deg: Option<f32>,
    pub target_volume_gain: Option<f32>,
}

#[derive(Clone, Copy, Debug)]
struct LiveState {
    opacity: f32,
    tx: f32,
    ty: f32,
    sx: f32,
    sy: f32,
    rot_deg: f32,
    volume_gain: f32,
}

#[derive(Clone, Debug)]
struct ActiveFade {
    started_at: Instant,
    duration_secs: f32,
    stop_when_done: bool,
    from: LiveState,
    to: LiveState,
}

struct PlaybackParams {
    base: LiveState,
    fade: Option<ActiveFade>,
    panic_start: Option<Instant>,
    panic_dur_secs: f32,
}

impl PlaybackParams {
    fn from_spec(spec: &CuePlaybackSpec) -> Self {
        Self {
            base: LiveState {
                opacity: spec.opacity.clamp(0.0, 1.0),
                tx: if spec.translation_x.is_finite() { spec.translation_x } else { 0.0 },
                ty: if spec.translation_y.is_finite() { spec.translation_y } else { 0.0 },
                sx: if spec.scale_x.is_finite() && spec.scale_x.abs() > 1e-4 { spec.scale_x } else { 1.0 },
                sy: if spec.scale_y.is_finite() && spec.scale_y.abs() > 1e-4 { spec.scale_y } else { 1.0 },
                rot_deg: if spec.rotation_deg.is_finite() { spec.rotation_deg } else { 0.0 },
                volume_gain: spec.volume_gain.clamp(0.0, 4.0),
            },
            fade: None,
            panic_start: None,
            panic_dur_secs: 1.0,
        }
    }

    fn current_before_panic(&self, now: Instant) -> (LiveState, bool) {
        if let Some(ref f) = self.fade {
            let d = f.duration_secs.max(0.001);
            let t = (now.saturating_duration_since(f.started_at).as_secs_f32() / d).clamp(0.0, 1.0);
            let lerp = |a: f32, b: f32| a + (b - a) * t;
            let st = LiveState {
                opacity: lerp(f.from.opacity, f.to.opacity),
                tx: lerp(f.from.tx, f.to.tx),
                ty: lerp(f.from.ty, f.to.ty),
                sx: lerp(f.from.sx, f.to.sx),
                sy: lerp(f.from.sy, f.to.sy),
                rot_deg: lerp(f.from.rot_deg, f.to.rot_deg),
                volume_gain: lerp(f.from.volume_gain, f.to.volume_gain),
            };
            let fade_stop = f.stop_when_done && t >= 1.0;
            (st, fade_stop)
        } else {
            (self.base, false)
        }
    }

    fn sample(&mut self, now: Instant) -> (LiveState, bool) {
        let (mut st, fade_stop) = self.current_before_panic(now);
        if let Some(ref f) = self.fade {
            if now.saturating_duration_since(f.started_at).as_secs_f32() >= f.duration_secs.max(0.001) {
                self.base = f.to;
                self.fade = None;
            }
        }
        let mut panic_stop = false;
        if let Some(ps) = self.panic_start {
            let d = self.panic_dur_secs.max(0.05);
            let frac = (now.saturating_duration_since(ps).as_secs_f32() / d).clamp(0.0, 1.0);
            let factor = 1.0 - frac;
            st.opacity = (st.opacity * factor).clamp(0.0, 1.0);
            st.volume_gain = (st.volume_gain * factor).clamp(0.0, 4.0);
            if frac >= 1.0 {
                panic_stop = true;
            }
        }
        (st, fade_stop || panic_stop)
    }

    fn start_fade(&mut self, spec: &FadeCueSpec, now: Instant) {
        let (from, _) = self.current_before_panic(now);
        let to = LiveState {
            opacity: spec.target_opacity.unwrap_or(from.opacity).clamp(0.0, 1.0),
            tx: spec.target_tx.unwrap_or(from.tx),
            ty: spec.target_ty.unwrap_or(from.ty),
            sx: spec.target_sx.unwrap_or(from.sx),
            sy: spec.target_sy.unwrap_or(from.sy),
            rot_deg: spec.target_rot_deg.unwrap_or(from.rot_deg),
            volume_gain: spec.target_volume_gain.unwrap_or(from.volume_gain).clamp(0.0, 4.0),
        };
        self.base = from;
        self.fade = Some(ActiveFade {
            started_at: now,
            duration_secs: spec.duration_secs.max(0.01),
            stop_when_done: spec.stop_target_when_done,
            from,
            to,
        });
    }
}

struct ActivePlayback {
    playback_id: u64,
    cue_ptr: usize,
    path: String,
    stage_win_id: Option<u64>,
    duration_secs: f64,
    start_instant: Instant,
    paused_accum: Duration,
    pause_started: Option<Instant>,
    stop_flag: Arc<AtomicBool>,
    pause_flag: Arc<AtomicBool>,
    params: Arc<Mutex<PlaybackParams>>,
    video_child: Arc<Mutex<Option<Child>>>,
    audio_ffmpeg: Arc<Mutex<Option<Child>>>,
    audio_sink: Arc<Mutex<Option<Child>>>,
}

static ACTIVE_PLAYBACKS: Mutex<Option<HashMap<usize, ActivePlayback>>> = Mutex::new(None);
static STAGE_WIN_ID: Mutex<Option<u64>> = Mutex::new(None);
static PROBED_DURATIONS: Mutex<Option<HashMap<String, f64>>> = Mutex::new(None);

/// Remove `cue_ptr` from `ACTIVE_PLAYBACKS` only if it still belongs to `playback_id`
/// (prevents a finishing old thread from clobbering a restarted cue's entry/stage window).
fn remove_playback_if_matches(cue_ptr: usize, playback_id: u64) -> bool {
    let mut g = ACTIVE_PLAYBACKS.lock().unwrap();
    if let Some(m) = g.as_mut() {
        if m.get(&cue_ptr).is_some_and(|p| p.playback_id == playback_id) {
            m.remove(&cue_ptr);
            return true;
        }
    }
    false
}

/// Cached `ffprobe` media duration lookup (fast on repeat CueList redraws).
pub fn cached_media_duration(path: &str) -> f64 {
    let norm = normalize_host_media_path(path);
    if norm.is_empty() || !std::path::Path::new(&norm).exists() {
        return 0.0;
    }
    if let Some(d) = PROBED_DURATIONS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&norm).copied())
    {
        return d;
    }
    let dur = host_bridges::probe_media_streams(&norm)
        .map(|d| d.duration_secs)
        .filter(|&d| d.is_finite() && d > 0.0)
        .or_else(|| host_bridges::probe_media_file(&norm).map(|p| p.duration_secs))
        .unwrap_or(0.0);
    PROBED_DURATIONS
        .lock()
        .unwrap()
        .get_or_insert_with(HashMap::new)
        .insert(norm, dur);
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
        wid
    } else {
        let wid = darwin_gui::x11_backend::create_window_ex(80, 60, w, h, title, false, 0);
        *g = Some(wid);
        wid
    };
    if let Some(did) = fullscreen_display_id {
        darwin_gui::x11_backend::show_window_fullscreen_on_display(wid, did);
    } else {
        darwin_gui::x11_backend::unset_window_fullscreen(wid);
        darwin_gui::x11_backend::show_window(wid);
    }
    wid
}

fn hide_stage_window_if_idle() {
    let still_video = ACTIVE_PLAYBACKS.lock().unwrap().as_ref().is_some_and(|m| {
        m.values()
            .any(|p| p.stage_win_id.is_some() && !p.stop_flag.load(Ordering::Acquire))
    });
    if !still_video {
        if let Some(wid) = *STAGE_WIN_ID.lock().unwrap() {
            darwin_gui::x11_backend::unset_window_fullscreen(wid);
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
    matches!(
        ext.as_str(),
        "png" | "jpg" | "jpeg" | "bmp" | "webp" | "tif" | "tiff" | "heic"
    )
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

/// Apply scalar opacity in-place on a BGRA buffer (fast integer multiply for smooth fades).
pub fn apply_bgra_opacity(buf: &mut [u8], opacity: f32) {
    if opacity >= 0.996 {
        return;
    }
    if opacity <= 0.004 {
        for px in buf.chunks_exact_mut(4) {
            px[0] = 0;
            px[1] = 0;
            px[2] = 0;
            px[3] = 0xFF;
        }
        return;
    }
    let alpha = (opacity.clamp(0.0, 1.0) * 256.0).round() as u32;
    for px in buf.chunks_exact_mut(4) {
        px[0] = (((px[0] as u32) * alpha) >> 8) as u8;
        px[1] = (((px[1] as u32) * alpha) >> 8) as u8;
        px[2] = (((px[2] as u32) * alpha) >> 8) as u8;
    }
}

/// Composite `src` BGRA frame (`w x h`) into `dst` (`w x h`) applying QLab 2D geometry
/// (`tx`, `ty` in Cocoa Y-up pixels, `sx`, `sy` scale factors, `rot_deg` CCW rotation) and `opacity`.
pub fn composite_bgra_frame(
    src: &[u8],
    dst: &mut [u8],
    w: u32,
    h: u32,
    tx: f32,
    ty: f32,
    sx: f32,
    sy: f32,
    rot_deg: f32,
    opacity: f32,
) {
    let expected = (w as usize) * (h as usize) * 4;
    if src.len() < expected || dst.len() < expected || w == 0 || h == 0 {
        return;
    }
    let is_identity = tx.abs() < 0.5
        && ty.abs() < 0.5
        && (sx - 1.0).abs() < 1e-3
        && (sy - 1.0).abs() < 1e-3
        && rot_deg.abs() < 0.05;
    if is_identity {
        dst[..expected].copy_from_slice(&src[..expected]);
        apply_bgra_opacity(&mut dst[..expected], opacity);
        return;
    }

    // Clear stage to opaque black
    for px in dst[..expected].chunks_exact_mut(4) {
        px[0] = 0;
        px[1] = 0;
        px[2] = 0;
        px[3] = 0xFF;
    }
    if opacity <= 0.004 || sx.abs() < 1e-4 || sy.abs() < 1e-4 {
        return;
    }

    let alpha = (opacity.clamp(0.0, 1.0) * 256.0).round() as u32;
    let cx = (w as f32) * 0.5;
    let cy = (h as f32) * 0.5;
    // QLab translationY is Y-up while framebuffer Y is Y-down
    let dst_cx = cx + tx;
    let dst_cy = cy - ty;
    let rad = (-rot_deg).to_radians();
    let (sin_r, cos_r) = rad.sin_cos();
    let inv_sx = 1.0 / sx;
    let inv_sy = 1.0 / sy;
    let wi = w as i32;
    let hi = h as i32;

    for dy in 0..hi {
        let oy = dy as f32 - dst_cy;
        let row_base = (dy as usize) * (w as usize) * 4;
        for dx in 0..wi {
            let ox = dx as f32 - dst_cx;
            let rx = (ox * cos_r - oy * sin_r) * inv_sx + cx;
            let ry = (ox * sin_r + oy * cos_r) * inv_sy + cy;
            let sx_i = rx.round() as i32;
            let sy_i = ry.round() as i32;
            if sx_i >= 0 && sx_i < wi && sy_i >= 0 && sy_i < hi {
                let soff = ((sy_i as usize) * (w as usize) + (sx_i as usize)) * 4;
                let doff = row_base + (dx as usize) * 4;
                if alpha >= 255 {
                    dst[doff] = src[soff];
                    dst[doff + 1] = src[soff + 1];
                    dst[doff + 2] = src[soff + 2];
                    dst[doff + 3] = 0xFF;
                } else {
                    dst[doff] = (((src[soff] as u32) * alpha) >> 8) as u8;
                    dst[doff + 1] = (((src[soff + 1] as u32) * alpha) >> 8) as u8;
                    dst[doff + 2] = (((src[soff + 2] as u32) * alpha) >> 8) as u8;
                    dst[doff + 3] = 0xFF;
                }
            }
        }
    }
}

fn spawn_audio_pipeline(
    cue_ptr: usize,
    playback_id: u64,
    audio_only_cleanup: bool,
    path: String,
    start_secs: f64,
    end_secs: Option<f64>,
    play_count: u32,
    infinite_loop: bool,
    sink_node: Option<String>,
    stop_flag: Arc<AtomicBool>,
    pause_flag: Arc<AtomicBool>,
    params: Arc<Mutex<PlaybackParams>>,
    audio_ffmpeg: Arc<Mutex<Option<Child>>>,
    audio_sink: Arc<Mutex<Option<Child>>>,
) {
    std::thread::spawn(move || {
        let Some(mut sink_in) = open_audio_sink(sink_node.as_deref(), &audio_sink) else {
            eprintln!("[macrun-video] failed to open audio sink (libpulse-simple/pw-play/paplay/aplay/ffmpeg)");
            if audio_only_cleanup {
                stop_flag.store(true, Ordering::Release);
                let _ = remove_playback_if_matches(cue_ptr, playback_id);
            }
            return;
        };

        let trim_dur = end_secs.and_then(|e| {
            let d = e - start_secs.max(0.0);
            (d.is_finite() && d > 0.05).then_some(d)
        });
        let total_passes = if infinite_loop { u32::MAX } else { play_count.max(1) };
        let mut raw = vec![0u8; 1024 * 2 * 4];
        let mut cur_gain = params.lock().unwrap().sample(Instant::now()).0.volume_gain;

        'loops: for _pass in 0..total_passes {
            if stop_flag.load(Ordering::Acquire) {
                break;
            }
            let mut ff_args: Vec<String> = vec![
                "-hide_banner".into(),
                "-loglevel".into(),
                "error".into(),
            ];
            if start_secs > 0.01 {
                ff_args.push("-ss".into());
                ff_args.push(format!("{start_secs:.3}"));
            }
            ff_args.extend(["-i".into(), path.clone()]);
            if let Some(d) = trim_dur {
                ff_args.push("-t".into());
                ff_args.push(format!("{d:.3}"));
            }
            ff_args.extend([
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
                break;
            };
            let Some(mut dec_out) = dec.stdout.take() else {
                let _ = dec.kill();
                let _ = dec.wait();
                break;
            };
            *audio_ffmpeg.lock().unwrap() = Some(dec);

            while !stop_flag.load(Ordering::Acquire) {
                while pause_flag.load(Ordering::Acquire) && !stop_flag.load(Ordering::Acquire) {
                    std::thread::sleep(Duration::from_millis(20));
                }
                if stop_flag.load(Ordering::Acquire) {
                    break 'loops;
                }
                let Ok(n) = dec_out.read(&mut raw) else {
                    break;
                };
                if n == 0 {
                    break;
                }
                let valid = n & !3;
                let (st, should_stop) = params.lock().unwrap().sample(Instant::now());
                if should_stop {
                    stop_flag.store(true, Ordering::Release);
                    break 'loops;
                }
                let target_gain = st.volume_gain;
                let n_samples = valid / 4;
                if n_samples > 0 && ((cur_gain - 1.0).abs() > 0.001 || (target_gain - 1.0).abs() > 0.001) {
                    let step = (target_gain - cur_gain) / (n_samples as f32);
                    for ch in raw[..valid].chunks_exact_mut(4) {
                        let s = f32::from_le_bytes([ch[0], ch[1], ch[2], ch[3]]);
                        let scaled = (s * cur_gain).clamp(-1.0, 1.0);
                        ch.copy_from_slice(&scaled.to_le_bytes());
                        cur_gain += step;
                    }
                    cur_gain = target_gain;
                } else {
                    cur_gain = target_gain;
                }
                if !sink_in.write_pcm(&raw[..valid]) {
                    break 'loops;
                }
            }
            kill_child(&audio_ffmpeg);
        }
        drop(sink_in);
        kill_child(&audio_ffmpeg);
        kill_child(&audio_sink);
        if audio_only_cleanup {
            stop_flag.store(true, Ordering::Release);
            let _ = remove_playback_if_matches(cue_ptr, playback_id);
        }
    });
}

/// Start real-time playback of a QLab Video or Audio cue using default geometry/audio settings.
pub fn start_media_cue(cue_ptr: usize, path: &str, cue_title: &str, start_secs: f64) -> bool {
    let spec = CuePlaybackSpec {
        start_secs,
        ..CuePlaybackSpec::default()
    };
    start_media_cue_with_spec(cue_ptr, path, cue_title, spec)
}

/// Start real-time playback of a QLab Video or Audio cue with full QLab geometry, opacity, trim, loop,
/// display target, and PipeWire sink routing parameters.
pub fn start_media_cue_with_spec(
    cue_ptr: usize,
    path: &str,
    cue_title: &str,
    spec: CuePlaybackSpec,
) -> bool {
    let norm_path = normalize_host_media_path(path);
    let path = norm_path.as_str();
    if path.is_empty() || !std::path::Path::new(path).exists() {
        eprintln!("[macrun-video] file not found: {path:?}");
        return false;
    }
    stop_cue(cue_ptr);

    let detail = host_bridges::probe_media_streams(path);
    let probed_dur = detail
        .as_ref()
        .map(|d| d.duration_secs)
        .filter(|&d| d.is_finite() && d > 0.0)
        .unwrap_or_else(|| cached_media_duration(path));
    let duration_secs = match spec.end_secs {
        Some(e) if e > spec.start_secs + 0.05 => e - spec.start_secs.max(0.0),
        _ => (probed_dur - spec.start_secs.max(0.0)).max(0.0),
    };

    let has_audio = detail
        .as_ref()
        .is_some_and(|d| d.streams.iter().any(|s| s.codec_type == "audio"));
    let is_still = !spec.audio_only && is_still_image_path(path);
    let vstream = if spec.audio_only {
        None
    } else {
        detail
            .as_ref()
            .and_then(|d| {
                d.streams.iter().find(|s| {
                    if s.codec_type != "video" || s.is_attached_pic {
                        return false;
                    }
                    // Skip embedded album cover art streams in audio containers (e.g. PNG/MJPEG in AIFF/MP3/FLAC)
                    if has_audio
                        && matches!(s.codec_name.as_str(), "png" | "mjpeg" | "bmp" | "webp")
                        && (s.fps > 1000.0 || s.fps <= 0.0)
                    {
                        return false;
                    }
                    true
                })
            })
            .cloned()
    };

    if vstream.is_none() && !has_audio && !is_still {
        eprintln!("[macrun-video] no playable audio/video streams in {path:?}");
        return false;
    }

    let playback_id = NEXT_PLAYBACK_ID.fetch_add(1, Ordering::Relaxed);
    let stop_flag = Arc::new(AtomicBool::new(false));
    let pause_flag = Arc::new(AtomicBool::new(false));
    let params = Arc::new(Mutex::new(PlaybackParams::from_spec(&spec)));
    let video_child = Arc::new(Mutex::new(None));
    let audio_ffmpeg = Arc::new(Mutex::new(None));
    let audio_sink = Arc::new(Mutex::new(None));
    let effective_sink = spec.audio_sink.clone().or_else(selected_audio_sink);

    let video_setup = if let Some(ref vs) = vstream {
        let displays = darwin_gui::x11_backend::list_displays();
        let wanted_id = spec.display_id.unwrap_or_else(selected_display_id);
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
            "[macrun-video] playing {:?} ({}x{} -> {}x{} @ {:.2}fps, dur={:.2}s, start={:.2}s, end={:?}, loops={}/{}, op={:.2}, pos=({:.0},{:.0}), scale=({:.2},{:.2}), rot={:.1}°, audio={}, sink={:?}, display={} fs={:?}) on win_id={}",
            path, vs.width, vs.height, sw, sh, fps, duration_secs, spec.start_secs, spec.end_secs,
            spec.play_count, spec.infinite_loop, spec.opacity, spec.translation_x, spec.translation_y,
            spec.scale_x, spec.scale_y, spec.rotation_deg, has_audio, effective_sink, disp_tag, fullscreen_did, wid
        );
        Some((wid, sw, sh, fps))
    } else {
        eprintln!(
            "[macrun-video] playing audio-only {:?} (dur={:.2}s, start={:.2}s, end={:?}, sink={:?})",
            path, duration_secs, spec.start_secs, spec.end_secs, effective_sink
        );
        None
    };

    let stage_win_id = video_setup.map(|(wid, _, _, _)| wid);

    // Register ActivePlayback BEFORE spawning threads so a finishing old thread cannot race
    // `hide_stage_window_if_idle()` against this newly opened stage window.
    ACTIVE_PLAYBACKS
        .lock()
        .unwrap()
        .get_or_insert_with(HashMap::new)
        .insert(
            cue_ptr,
            ActivePlayback {
                playback_id,
                cue_ptr,
                path: path.to_string(),
                stage_win_id,
                duration_secs,
                start_instant: Instant::now(),
                paused_accum: Duration::ZERO,
                pause_started: None,
                stop_flag: Arc::clone(&stop_flag),
                pause_flag: Arc::clone(&pause_flag),
                params: Arc::clone(&params),
                video_child: Arc::clone(&video_child),
                audio_ffmpeg: Arc::clone(&audio_ffmpeg),
                audio_sink: Arc::clone(&audio_sink),
            },
        );

    if let Some((wid, sw, sh, fps)) = video_setup {
        let path_owned = path.to_string();
        let start_secs = spec.start_secs;
        let end_secs = spec.end_secs;
        let play_count = spec.play_count;
        let infinite_loop = spec.infinite_loop;
        let sf = Arc::clone(&stop_flag);
        let pf = Arc::clone(&pause_flag);
        let pm = Arc::clone(&params);
        let vc = Arc::clone(&video_child);
        let af = Arc::clone(&audio_ffmpeg);
        let asink = Arc::clone(&audio_sink);

        std::thread::spawn(move || {
            let frame_bytes = (sw as usize) * (sh as usize) * 4;
            let mut out_buf = vec![0u8; frame_bytes];
            if is_still {
                if let Some(base_bgra) = host_bridges::decode_video_frame_bgra(&path_owned, 0.0, sw, sh) {
                    while !sf.load(Ordering::Acquire) {
                        let (st, should_stop) = pm.lock().unwrap().sample(Instant::now());
                        if should_stop {
                            break;
                        }
                        composite_bgra_frame(
                            &base_bgra,
                            &mut out_buf,
                            sw,
                            sh,
                            st.tx,
                            st.ty,
                            st.sx,
                            st.sy,
                            st.rot_deg,
                            st.opacity,
                        );
                        darwin_gui::x11_backend::present_bgra_fit(wid, sw, sh, sw * 4, out_buf.as_mut_ptr());
                        std::thread::sleep(Duration::from_millis(33));
                    }
                }
                sf.store(true, Ordering::Release);
                if remove_playback_if_matches(cue_ptr, playback_id) {
                    hide_stage_window_if_idle();
                }
                return;
            }

            let trim_dur = end_secs.and_then(|e| {
                let d = e - start_secs.max(0.0);
                (d.is_finite() && d > 0.05).then_some(d)
            });
            let total_passes = if infinite_loop { u32::MAX } else { play_count.max(1) };
            let vf = format!(
                "scale={sw}:{sh}:force_original_aspect_ratio=decrease,pad={sw}:{sh}:(ow-iw)/2:(oh-ih)/2"
            );
            let mut src_buf = vec![0u8; frame_bytes];
            let frame_dur = Duration::from_secs_f64(1.0 / fps);
            let mut next_frame_at = Instant::now();
            let mut frames_shown = 0u64;

            'vloops: for _pass in 0..total_passes {
                if sf.load(Ordering::Acquire) {
                    break;
                }
                let mut args: Vec<String> = vec![
                    "-hide_banner".into(),
                    "-loglevel".into(),
                    "error".into(),
                ];
                if start_secs > 0.01 {
                    args.push("-ss".into());
                    args.push(format!("{start_secs:.3}"));
                }
                args.extend(["-i".into(), path_owned.clone()]);
                if let Some(d) = trim_dur {
                    args.push("-t".into());
                    args.push(format!("{d:.3}"));
                }
                args.extend([
                    "-an".into(),
                    "-vf".into(),
                    vf.clone(),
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
                    break;
                };
                let Some(mut stdout) = child.stdout.take() else {
                    let _ = child.kill();
                    break;
                };
                *vc.lock().unwrap() = Some(child);

                while !sf.load(Ordering::Acquire) {
                    while pf.load(Ordering::Acquire) && !sf.load(Ordering::Acquire) {
                        std::thread::sleep(Duration::from_millis(25));
                        next_frame_at = Instant::now();
                    }
                    if sf.load(Ordering::Acquire) {
                        break 'vloops;
                    }
                    if stdout.read_exact(&mut src_buf).is_err() {
                        break;
                    }
                    let (st, should_stop) = pm.lock().unwrap().sample(Instant::now());
                    if should_stop {
                        break 'vloops;
                    }
                    composite_bgra_frame(
                        &src_buf,
                        &mut out_buf,
                        sw,
                        sh,
                        st.tx,
                        st.ty,
                        st.sx,
                        st.sy,
                        st.rot_deg,
                        st.opacity,
                    );
                    let now = Instant::now();
                    if next_frame_at > now {
                        std::thread::sleep(next_frame_at - now);
                    } else if now.duration_since(next_frame_at) > frame_dur * 3 {
                        next_frame_at = now;
                    }
                    if sf.load(Ordering::Acquire) {
                        break 'vloops;
                    }
                    darwin_gui::x11_backend::present_bgra_fit(wid, sw, sh, sw * 4, out_buf.as_mut_ptr());
                    frames_shown += 1;
                    next_frame_at += frame_dur;
                }
                kill_child(&vc);
            }

            eprintln!("[macrun-video] finished cue=0x{cue_ptr:x} after {frames_shown} frames");
            sf.store(true, Ordering::Release);
            kill_child(&vc);
            kill_child(&af);
            kill_child(&asink);
            if remove_playback_if_matches(cue_ptr, playback_id) {
                hide_stage_window_if_idle();
            }
        });
    }

    if has_audio {
        spawn_audio_pipeline(
            cue_ptr,
            playback_id,
            stage_win_id.is_none(),
            path.to_string(),
            spec.start_secs,
            spec.end_secs,
            spec.play_count,
            spec.infinite_loop,
            effective_sink,
            Arc::clone(&stop_flag),
            Arc::clone(&pause_flag),
            Arc::clone(&params),
            Arc::clone(&audio_ffmpeg),
            Arc::clone(&audio_sink),
        );
    }
    true
}

/// Start a smooth live Fade animation on an actively playing target cue (from a QLab `FadeCue`).
/// Returns `true` if the target cue was active and accepted the fade.
pub fn start_fade_cue(target_cue_ptr: usize, fade: FadeCueSpec) -> bool {
    let g = ACTIVE_PLAYBACKS.lock().unwrap();
    let Some(map) = g.as_ref() else {
        return false;
    };
    let target = map.get(&target_cue_ptr).or_else(|| {
        if target_cue_ptr == 0 {
            map.values().find(|p| !p.stop_flag.load(Ordering::Acquire))
        } else {
            None
        }
    });
    let Some(pb) = target else {
        return false;
    };
    if pb.stop_flag.load(Ordering::Acquire) {
        return false;
    }
    eprintln!(
        "[macrun-video] FadeCue -> target=0x{:x} dur={:.2}s stop_when_done={} op={:?} gain={:?} pos=({:?},{:?}) scale=({:?},{:?}) rot={:?}",
        pb.cue_ptr,
        fade.duration_secs,
        fade.stop_target_when_done,
        fade.target_opacity,
        fade.target_volume_gain,
        fade.target_tx,
        fade.target_ty,
        fade.target_sx,
        fade.target_sy,
        fade.target_rot_deg,
    );
    pb.params.lock().unwrap().start_fade(&fade, Instant::now());
    true
}

/// QLab Escape behavior: first Escape starts a smooth Panic fade-out (video opacity + audio volume)
/// over `panic_dur_secs`; a second Escape while panicking immediately hard-stops everything.
pub fn panic_or_hard_stop(panic_dur_secs: f32) {
    let mut already_panicking = false;
    let mut has_any = false;
    if let Some(m) = ACTIVE_PLAYBACKS.lock().unwrap().as_ref() {
        for p in m.values() {
            if !p.stop_flag.load(Ordering::Acquire) {
                has_any = true;
                if p.params.lock().unwrap().panic_start.is_some() {
                    already_panicking = true;
                }
            }
        }
    }
    if !has_any {
        return;
    }
    if already_panicking || panic_dur_secs <= 0.05 {
        stop_all();
        return;
    }
    eprintln!("[macrun-video] Panic All: fading out over {panic_dur_secs:.2}s (press Escape again to Hard Stop)");
    if let Some(m) = ACTIVE_PLAYBACKS.lock().unwrap().as_ref() {
        for p in m.values() {
            let mut pm = p.params.lock().unwrap();
            pm.panic_start = Some(Instant::now());
            pm.panic_dur_secs = panic_dur_secs;
        }
    }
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

    #[test]
    fn apply_bgra_opacity_scales_rgb_smoothly() {
        let mut px = [200u8, 100, 50, 255];
        apply_bgra_opacity(&mut px, 0.5);
        assert_eq!(px, [100, 50, 25, 255]);
        apply_bgra_opacity(&mut px, 0.0);
        assert_eq!(px, [0, 0, 0, 255]);
    }

    #[test]
    fn db_to_linear_matches_qlab_scale() {
        assert!((db_to_linear(0.0) - 1.0).abs() < 1e-5);
        assert!((db_to_linear(-6.0) - 0.501187).abs() < 1e-3);
        assert!((db_to_linear(6.0) - 1.99526).abs() < 1e-3);
        assert_eq!(db_to_linear(-60.0), 0.0);
        assert_eq!(db_to_linear(-120.0), 0.0);
    }

    #[test]
    fn composite_bgra_frame_translates_and_fades() {
        // 4x4 image with a single bright pixel at (1, 1)
        let mut src = vec![0u8; 4 * 4 * 4];
        let off = (1 * 4 + 1) * 4;
        src[off..off + 4].copy_from_slice(&[200, 100, 50, 255]);
        let mut dst = vec![0u8; 4 * 4 * 4];
        // Translate +1px right, 50% opacity
        composite_bgra_frame(&src, &mut dst, 4, 4, 1.0, 0.0, 1.0, 1.0, 0.0, 0.5);
        let shifted = (1 * 4 + 2) * 4;
        assert_eq!(&dst[shifted..shifted + 4], &[100, 50, 25, 255]);
        assert_eq!(&dst[off..off + 4], &[0, 0, 0, 255]);
    }

    #[test]
    fn fade_cue_interpolates_and_stops_target_when_done() {
        let mut params = PlaybackParams::from_spec(&CuePlaybackSpec::default());
        let t0 = Instant::now();
        params.start_fade(
            &FadeCueSpec {
                duration_secs: 2.0,
                stop_target_when_done: true,
                target_opacity: Some(0.0),
                target_tx: Some(100.0),
                target_volume_gain: Some(0.0),
                ..FadeCueSpec::default()
            },
            t0,
        );
        let (mid, stop_mid) = params.sample(t0 + Duration::from_secs(1));
        assert!(!stop_mid);
        assert!((mid.opacity - 0.5).abs() < 0.02);
        assert!((mid.tx - 50.0).abs() < 1.0);
        assert!((mid.volume_gain - 0.5).abs() < 0.02);

        let (end, stop_end) = params.sample(t0 + Duration::from_secs(2));
        assert!(stop_end);
        assert!(end.opacity <= 0.01);
        assert!((end.tx - 100.0).abs() < 0.5);
    }

    #[test]
    fn normalize_host_media_path_decodes_file_urls_and_remaps_appledouble() {
        let dir = std::env::temp_dir().join(format!(
            "macrun_media_path_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let real_file = dir.join("01 Track [Live].aif");
        let appledouble = dir.join("._01 Track [Live].aif");
        std::fs::write(&real_file, b"FORM\x00\x00\x00\x10AIFF").unwrap();
        let mut ad = vec![0x00u8, 0x05, 0x16, 0x07];
        ad.resize(4096, 0);
        std::fs::write(&appledouble, &ad).unwrap();

        let remapped = normalize_host_media_path(appledouble.to_str().unwrap());
        assert_eq!(remapped, real_file.to_str().unwrap());

        let url = format!(
            "file://{}",
            real_file
                .to_str()
                .unwrap()
                .replace(' ', "%20")
                .replace('[', "%5B")
                .replace(']', "%5D")
        );
        assert_eq!(normalize_host_media_path(&url), real_file.to_str().unwrap());

        let _ = std::fs::remove_dir_all(&dir);
    }
}
