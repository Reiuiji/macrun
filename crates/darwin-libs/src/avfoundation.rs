//! `AVFoundation` Objective-C subsystem (`AVURLAsset`, `AVAssetTrack`, `AVAssetReader`,
//! `AVAssetReaderTrackOutput`, `AVAssetImageGenerator`, `AVPlayer`, `AVPlayerItemVideoOutput`)
//! backed by `host_bridges` (`ffprobe` / `ffmpeg`) and `media` (`CMTime`, `CMFormatDescription`,
//! `CMBlockBuffer`, `CMSampleBuffer`, `CVPixelBuffer`).

use std::collections::HashMap;
use std::ffi::{c_char, c_void};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::Mutex;

use darwin_gui::coregraphics::CGSize;

use crate::cf;
use crate::host_bridges::{self, HostMediaStreamInfo};
use crate::media::{
    self, CMSampleTimingInfo, CMTime, CMTimeRange, cm_audio_format_description_create_simple,
    cm_block_buffer_create_with_memory_block, cm_sample_buffer_create_for_image_buffer,
    cm_sample_buffer_create_ready, cm_time_make_with_seconds, cm_video_format_description_create,
    cv_pixel_buffer_create, cv_pixel_buffer_get_base_address, cv_pixel_buffer_get_data_size,
    cv_pixel_buffer_lock_base_address, cv_pixel_buffer_unlock_base_address,
};

#[derive(Clone)]
struct AvAssetRecord {
    path: String,
    url_ptr: usize,
    duration_secs: f64,
    tracks: Vec<usize>,
}

#[derive(Clone)]
struct AvTrackRecord {
    asset_ptr: usize,
    path: String,
    info: HostMediaStreamInfo,
    duration_secs: f64,
    format_desc: usize,
}

#[derive(Clone)]
struct AvReaderRecord {
    asset_ptr: usize,
    outputs: Vec<usize>,
    status: isize, // 0=Unknown, 1=Reading, 2=Completed, 3=Failed, 4=Cancelled
    start_secs: f64,
    duration_secs: Option<f64>,
}

struct AvTrackOutputRecord {
    track_ptr: usize,
    path: String,
    is_audio: bool,
    sample_rate: u32,
    channels: u32,
    width: u32,
    height: u32,
    fps: f64,
    total_duration_secs: f64,
    start_secs: f64,
    end_secs: f64,
    always_copies: bool,
    settings_ptr: usize,
    started: bool,
    // Decoded audio PCM chunks (f32 interleaved) & cursor in frames
    audio_pcm: Vec<f32>,
    audio_cursor_frame: usize,
    // Video frame stepping state
    video_frame_idx: usize,
}

static AV_ASSETS: Mutex<Option<HashMap<usize, AvAssetRecord>>> = Mutex::new(None);
static AV_TRACKS: Mutex<Option<HashMap<usize, AvTrackRecord>>> = Mutex::new(None);
static AV_READERS: Mutex<Option<HashMap<usize, AvReaderRecord>>> = Mutex::new(None);
static AV_OUTPUTS: Mutex<Option<HashMap<usize, AvTrackOutputRecord>>> = Mutex::new(None);
static AV_IMAGE_GENS: Mutex<Option<HashMap<usize, usize>>> = Mutex::new(None);
static AV_PLAYERS: Mutex<Option<HashMap<usize, usize>>> = Mutex::new(None);
static AV_PLAYER_PLAYING: Mutex<Option<HashMap<usize, bool>>> = Mutex::new(None);
static AV_VIDEO_OUTPUTS: Mutex<Option<HashMap<usize, (u32, u32)>>> = Mutex::new(None);
static NEXT_TRACK_ID: AtomicI32 = AtomicI32::new(1);

fn alloc_class_or_nsobject(name: &std::ffi::CStr) -> *mut c_void {
    let cls = crate::objc::objc_look_up_class(name.as_ptr());
    let target = if cls.is_null() {
        (&raw const crate::objc::OBJC_CLASS_NSOBJECT) as *mut c_void
    } else {
        cls as *mut c_void
    };
    crate::objc::objc_alloc(target)
}

fn resolve_url_path(url: *const c_void) -> Option<String> {
    if url.is_null() {
        return None;
    }
    let fs_cf = cf::cf_url_copy_file_system_path(url, 0);
    let raw = cf::read_cf_string(fs_cf).or_else(|| cf::read_cf_url_path(url))?;
    if !fs_cf.is_null() {
        cf::cf_release(fs_cf);
    }
    if raw.is_empty() {
        return None;
    }
    let host = darwin_sys::vfs::translate_path_str(&raw);
    if std::path::Path::new(&host).exists() {
        Some(host)
    } else if std::path::Path::new(&raw).exists() {
        Some(raw)
    } else {
        Some(host)
    }
}

fn populate_asset_from_url(obj: *mut c_void, url: *const c_void) {
    let path = resolve_url_path(url).unwrap_or_default();
    let detail = if !path.is_empty() {
        host_bridges::probe_media_streams(&path)
    } else {
        None
    };
    let duration_secs = detail
        .as_ref()
        .map(|d| d.duration_secs)
        .filter(|&d| d > 0.0)
        .or_else(|| host_bridges::probe_media_file(&path).map(|p| p.duration_secs))
        .unwrap_or(0.0);

    let mut tracks = Vec::new();
    if let Some(ref det) = detail {
        for s in &det.streams {
            if s.codec_type != "audio" && s.codec_type != "video" {
                continue;
            }
            let trk_obj = alloc_class_or_nsobject(c"AVAssetTrack");
            let dur = if s.duration_secs > 0.0 {
                s.duration_secs
            } else {
                duration_secs
            };
            let fmt_desc = if s.codec_type == "audio" {
                cm_audio_format_description_create_simple(
                    s.sample_rate.max(8000) as f64,
                    s.channels.clamp(1, 32),
                    32,
                    true,
                    false,
                )
            } else {
                let mut out_fd: *mut c_void = core::ptr::null_mut();
                let fourcc = match s.codec_name.as_str() {
                    "h264" => u32::from_be_bytes(*b"avc1"),
                    "hevc" | "h265" => u32::from_be_bytes(*b"hvc1"),
                    "av1" => u32::from_be_bytes(*b"av01"),
                    "vp9" => u32::from_be_bytes(*b"vp09"),
                    "vp8" => u32::from_be_bytes(*b"vp08"),
                    "mpeg4" => u32::from_be_bytes(*b"mp4v"),
                    "prores" => u32::from_be_bytes(*b"apch"),
                    "hap" => u32::from_be_bytes(*b"Hap1"),
                    _ => u32::from_be_bytes(*b"BGRA"),
                };
                let _ = cm_video_format_description_create(
                    core::ptr::null(),
                    fourcc,
                    s.width.max(1) as i32,
                    s.height.max(1) as i32,
                    core::ptr::null(),
                    &raw mut out_fd,
                );
                out_fd
            };
            let _ = NEXT_TRACK_ID.fetch_add(1, Ordering::Relaxed);
            AV_TRACKS
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(
                    trk_obj as usize,
                    AvTrackRecord {
                        asset_ptr: obj as usize,
                        path: path.clone(),
                        info: s.clone(),
                        duration_secs: dur,
                        format_desc: fmt_desc as usize,
                    },
                );
            tracks.push(trk_obj as usize);
        }
    }

    if !url.is_null() {
        cf::cf_retain(url as *mut c_void);
    }
    AV_ASSETS
        .lock()
        .unwrap()
        .get_or_insert_with(HashMap::new)
        .insert(
            obj as usize,
            AvAssetRecord {
                path,
                url_ptr: url as usize,
                duration_secs,
                tracks,
            },
        );
}

fn read_dict_u32(dict: *const c_void, key_name: &str) -> Option<u32> {
    if dict.is_null() {
        return None;
    }
    let key = cf::create_cf_string_from_str(key_name);
    let val = cf::cf_dictionary_get_value(dict, key);
    cf::cf_release(key);
    if val.is_null() {
        return None;
    }
    let mut num: i64 = 0;
    if cf::cf_number_get_value(val, 4, (&raw mut num) as *mut c_void) != 0 {
        return Some(num.max(0) as u32);
    }
    let mut fnum: f64 = 0.0;
    if cf::cf_number_get_value(val, 6, (&raw mut fnum) as *mut c_void) != 0 && fnum.is_finite() {
        return Some(fnum.max(0.0).round() as u32);
    }
    None
}

fn read_dict_bool(dict: *const c_void, key_name: &str) -> Option<bool> {
    if dict.is_null() {
        return None;
    }
    let key = cf::create_cf_string_from_str(key_name);
    let val = cf::cf_dictionary_get_value(dict, key);
    cf::cf_release(key);
    if val.is_null() {
        return None;
    }
    let mut num: i64 = 0;
    if cf::cf_number_get_value(val, 4, (&raw mut num) as *mut c_void) != 0 {
        return Some(num != 0);
    }
    None
}

pub fn is_av_asset(obj: usize) -> bool {
    AV_ASSETS
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|m| m.contains_key(&obj))
}

pub fn is_av_track(obj: usize) -> bool {
    AV_TRACKS
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|m| m.contains_key(&obj))
}

pub fn is_av_reader(obj: usize) -> bool {
    AV_READERS
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|m| m.contains_key(&obj))
}

pub fn is_av_output(obj: usize) -> bool {
    AV_OUTPUTS
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|m| m.contains_key(&obj))
}

pub fn av_duration_cmtime(obj: usize) -> Option<CMTime> {
    if let Some(a) = AV_ASSETS.lock().unwrap().as_ref().and_then(|m| m.get(&obj)) {
        return Some(cm_time_make_with_seconds(a.duration_secs, 600));
    }
    if let Some(t) = AV_TRACKS.lock().unwrap().as_ref().and_then(|m| m.get(&obj)) {
        let ts = if t.info.codec_type == "audio" {
            t.info.sample_rate.max(600) as i32
        } else {
            600
        };
        return Some(cm_time_make_with_seconds(t.duration_secs, ts));
    }
    None
}

pub fn av_time_range(obj: usize) -> Option<CMTimeRange> {
    if let Some(r) = AV_READERS.lock().unwrap().as_ref().and_then(|m| m.get(&obj)) {
        let dur = r.duration_secs.unwrap_or_else(|| {
            AV_ASSETS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&r.asset_ptr))
                .map(|a| a.duration_secs)
                .unwrap_or(0.0)
        });
        return Some(CMTimeRange {
            start: cm_time_make_with_seconds(r.start_secs, 600),
            duration: cm_time_make_with_seconds(dur, 600),
        });
    }
    if let Some(t) = AV_TRACKS.lock().unwrap().as_ref().and_then(|m| m.get(&obj)) {
        return Some(CMTimeRange {
            start: cm_time_make_with_seconds(0.0, 600),
            duration: cm_time_make_with_seconds(t.duration_secs, 600),
        });
    }
    None
}

pub fn av_set_time_range(obj: usize, range: CMTimeRange) {
    let start_s = if (range.start.flags & 1) != 0 && range.start.timescale > 0 {
        (range.start.value as f64) / (range.start.timescale as f64)
    } else {
        0.0
    };
    let dur_s = if (range.duration.flags & 0x4) != 0 {
        None // PositiveInfinity
    } else if (range.duration.flags & 1) != 0 && range.duration.timescale > 0 {
        Some(((range.duration.value as f64) / (range.duration.timescale as f64)).max(0.0))
    } else {
        None
    };
    if let Some(r) = AV_READERS.lock().unwrap().as_mut().and_then(|m| m.get_mut(&obj)) {
        r.start_secs = start_s.max(0.0);
        r.duration_secs = dur_s;
    }
}

pub extern "C" fn av_track_natural_size(self_obj: *mut c_void, _sel: *const c_char) -> CGSize {
    AV_TRACKS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&(self_obj as usize)))
        .map(|t| CGSize {
            width: t.info.width as f64,
            height: t.info.height as f64,
        })
        .unwrap_or(CGSize {
            width: 0.0,
            height: 0.0,
        })
}

pub extern "C" fn av_track_nominal_frame_rate(self_obj: *mut c_void, _sel: *const c_char) -> f32 {
    AV_TRACKS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&(self_obj as usize)))
        .map(|t| t.info.fps as f32)
        .unwrap_or(0.0)
}

/// Handle AVFoundation selectors routed from `objc_msg_send_builtin`.
/// Returns `Some(ptr)` when handled, or `None` to continue standard dispatch.
pub fn try_dispatch_selector(
    self_obj: *mut c_void,
    sname: &str,
    a1: *mut c_void,
    a2: usize,
    _a3: usize,
) -> Option<*mut c_void> {
    let self_u = self_obj as usize;
    match sname {
        "URLAssetWithURL:options:" | "assetWithURL:" | "initWithURL:options:" => {
            let obj = if sname == "initWithURL:options:" && !crate::objc::is_objc_class(self_obj) {
                self_obj
            } else {
                alloc_class_or_nsobject(c"AVURLAsset")
            };
            populate_asset_from_url(obj, a1);
            Some(obj)
        }
        "URL" if is_av_asset(self_u) => {
            let u = AV_ASSETS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&self_u))
                .map(|a| a.url_ptr)
                .unwrap_or(0);
            Some(u as *mut c_void)
        }
        "hasProtectedContent" if is_av_asset(self_u) => Some(core::ptr::null_mut()),
        "commonMetadata" | "metadata" if is_av_asset(self_u) => {
            Some(cf::cf_array_create(core::ptr::null(), core::ptr::null(), 0, core::ptr::null()))
        }
        "tracks" if is_av_asset(self_u) => {
            let trks = AV_ASSETS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&self_u).map(|a| a.tracks.clone()))
                .unwrap_or_default();
            let ptrs: Vec<*const c_void> = trks.into_iter().map(|p| p as *const c_void).collect();
            Some(cf::cf_array_create(
                core::ptr::null(),
                ptrs.as_ptr(),
                ptrs.len() as isize,
                core::ptr::null(),
            ))
        }
        "tracksWithMediaType:" if is_av_asset(self_u) => {
            let req = cf::read_cf_string(a1).unwrap_or_default();
            let want_audio = req == "soun" || req.eq_ignore_ascii_case("audio");
            let want_video = req == "vide" || req.eq_ignore_ascii_case("video");
            let all_trks = AV_ASSETS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&self_u).map(|a| a.tracks.clone()))
                .unwrap_or_default();
            let tracks_guard = AV_TRACKS.lock().unwrap();
            let ptrs: Vec<*const c_void> = all_trks
                .into_iter()
                .filter(|id| {
                    tracks_guard.as_ref().and_then(|m| m.get(id)).is_some_and(|t| {
                        (want_audio && t.info.codec_type == "audio")
                            || (want_video && t.info.codec_type == "video")
                    })
                })
                .map(|p| p as *const c_void)
                .collect();
            Some(cf::cf_array_create(
                core::ptr::null(),
                ptrs.as_ptr(),
                ptrs.len() as isize,
                core::ptr::null(),
            ))
        }
        "loadValuesAsynchronouslyForKeys:completionHandler:" if is_av_asset(self_u) => {
            if a2 != 0 && a2 >= 0x10000 && a2 < 0x0000_7fff_ffff_ffff {
                let invoke = unsafe { *((a2 + 16) as *const usize) };
                if invoke != 0 {
                    let f: extern "C" fn(*mut c_void) = unsafe { core::mem::transmute(invoke) };
                    f(a2 as *mut c_void);
                }
            }
            Some(core::ptr::null_mut())
        }
        "statusOfValueForKey:error:" if is_av_asset(self_u) => Some(2usize as *mut c_void), // AVKeyValueStatusLoaded

        // AVAssetTrack
        "trackID" if is_av_track(self_u) => {
            let id = AV_TRACKS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&self_u))
                .map(|t| (t.info.index + 1).max(1) as usize)
                .unwrap_or(1);
            Some(id as *mut c_void)
        }
        "mediaType" if is_av_track(self_u) => {
            let mt = AV_TRACKS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&self_u))
                .map(|t| if t.info.codec_type == "audio" { "soun" } else { "vide" })
                .unwrap_or("vide");
            Some(cf::create_cf_string_from_str(mt))
        }
        "naturalTimeScale" if is_av_track(self_u) => {
            let ts = AV_TRACKS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&self_u))
                .map(|t| if t.info.codec_type == "audio" { t.info.sample_rate.max(600) as usize } else { 600 })
                .unwrap_or(600);
            Some(ts as *mut c_void)
        }
        "formatDescriptions" if is_av_track(self_u) => {
            let fd = AV_TRACKS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&self_u))
                .map(|t| t.format_desc)
                .unwrap_or(0);
            if fd != 0 {
                let item = fd as *const c_void;
                Some(cf::cf_array_create(core::ptr::null(), &raw const item, 1, core::ptr::null()))
            } else {
                Some(cf::cf_array_create(core::ptr::null(), core::ptr::null(), 0, core::ptr::null()))
            }
        }
        "isEnabled" | "isPlayable" if is_av_track(self_u) => Some(1usize as *mut c_void),
        "asset" if is_av_track(self_u) => {
            let ap = AV_TRACKS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&self_u))
                .map(|t| t.asset_ptr)
                .unwrap_or(0);
            Some(ap as *mut c_void)
        }

        // AVAssetReader
        "assetReaderWithAsset:error:" | "initWithAsset:error:" => {
            if a2 >= 0x10000 && a2 < 0x0000_7fff_ffff_ffff {
                unsafe { *(a2 as *mut *mut c_void) = core::ptr::null_mut() };
            }
            if a1.is_null() || !is_av_asset(a1 as usize) {
                return Some(core::ptr::null_mut());
            }
            let rdr = if sname == "initWithAsset:error:" && !crate::objc::is_objc_class(self_obj) {
                self_obj
            } else {
                alloc_class_or_nsobject(c"AVAssetReader")
            };
            AV_READERS
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(
                    rdr as usize,
                    AvReaderRecord {
                        asset_ptr: a1 as usize,
                        outputs: Vec::new(),
                        status: 0,
                        start_secs: 0.0,
                        duration_secs: None,
                    },
                );
            Some(rdr)
        }
        "canAddOutput:" if is_av_reader(self_u) => Some(usize::from(!a1.is_null()) as *mut c_void),
        "addOutput:" if is_av_reader(self_u) => {
            if !a1.is_null() {
                if let Some(r) = AV_READERS.lock().unwrap().as_mut().and_then(|m| m.get_mut(&self_u)) {
                    if !r.outputs.contains(&(a1 as usize)) {
                        r.outputs.push(a1 as usize);
                    }
                }
            }
            Some(core::ptr::null_mut())
        }
        "startReading" if is_av_reader(self_u) => {
            let (outputs, start_secs, dur_opt, asset_dur) = {
                let mut g = AV_READERS.lock().unwrap();
                let Some(r) = g.as_mut().and_then(|m| m.get_mut(&self_u)) else {
                    return Some(core::ptr::null_mut());
                };
                r.status = 1; // Reading
                let ad = AV_ASSETS
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&r.asset_ptr))
                    .map(|a| a.duration_secs)
                    .unwrap_or(0.0);
                (r.outputs.clone(), r.start_secs, r.duration_secs, ad)
            };
            let end_secs = dur_opt
                .map(|d| start_secs + d)
                .unwrap_or(asset_dur)
                .max(start_secs);
            let mut out_map = AV_OUTPUTS.lock().unwrap();
            if let Some(m) = out_map.as_mut() {
                for oid in outputs {
                    if let Some(o) = m.get_mut(&oid) {
                        o.start_secs = start_secs;
                        o.end_secs = if end_secs > start_secs {
                            end_secs
                        } else {
                            o.total_duration_secs
                        };
                        o.started = true;
                        o.audio_cursor_frame = 0;
                        o.video_frame_idx = 0;
                        if o.is_audio && o.audio_pcm.is_empty() {
                            let max_dur = (o.end_secs - o.start_secs).max(0.0);
                            let dur_arg = if max_dur > 0.0 && max_dur < o.total_duration_secs {
                                Some(max_dur)
                            } else {
                                None
                            };
                            o.audio_pcm = host_bridges::decode_audio_pcm_f32(
                                &o.path,
                                o.sample_rate,
                                o.channels,
                                o.start_secs,
                                dur_arg,
                            )
                            .unwrap_or_default();
                        }
                    }
                }
            }
            Some(1usize as *mut c_void)
        }
        "cancelReading" if is_av_reader(self_u) => {
            if let Some(r) = AV_READERS.lock().unwrap().as_mut().and_then(|m| m.get_mut(&self_u)) {
                r.status = 4;
            }
            Some(core::ptr::null_mut())
        }
        "status" if is_av_reader(self_u) => {
            let st = AV_READERS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&self_u))
                .map(|r| r.status)
                .unwrap_or(0);
            Some(st as usize as *mut c_void)
        }
        "error" if is_av_reader(self_u) => Some(core::ptr::null_mut()),

        // AVAssetReaderTrackOutput
        "assetReaderTrackOutputWithTrack:outputSettings:" | "initWithTrack:outputSettings:" => {
            let trk = AV_TRACKS.lock().unwrap().as_ref().and_then(|m| m.get(&(a1 as usize)).cloned());
            let Some(t) = trk else {
                return Some(core::ptr::null_mut());
            };
            let out_obj = if sname == "initWithTrack:outputSettings:" && !crate::objc::is_objc_class(self_obj) {
                self_obj
            } else {
                alloc_class_or_nsobject(c"AVAssetReaderTrackOutput")
            };
            let settings_ptr = a2;
            let is_audio = t.info.codec_type == "audio";
            let sr = read_dict_u32(settings_ptr as *const c_void, "AVSampleRateKey")
                .filter(|&v| v > 0)
                .unwrap_or_else(|| t.info.sample_rate.max(44100));
            let ch = read_dict_u32(settings_ptr as *const c_void, "AVNumberOfChannelsKey")
                .filter(|&v| v > 0)
                .unwrap_or_else(|| t.info.channels.clamp(1, 32));
            let w = read_dict_u32(settings_ptr as *const c_void, "Width")
                .filter(|&v| v > 0)
                .unwrap_or_else(|| t.info.width.max(320));
            let h = read_dict_u32(settings_ptr as *const c_void, "Height")
                .filter(|&v| v > 0)
                .unwrap_or_else(|| t.info.height.max(180));
            AV_OUTPUTS
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(
                    out_obj as usize,
                    AvTrackOutputRecord {
                        track_ptr: a1 as usize,
                        path: t.path,
                        is_audio,
                        sample_rate: sr,
                        channels: ch,
                        width: w,
                        height: h,
                        fps: t.info.fps.max(1.0),
                        total_duration_secs: t.duration_secs,
                        start_secs: 0.0,
                        end_secs: t.duration_secs,
                        always_copies: true,
                        settings_ptr,
                        started: false,
                        audio_pcm: Vec::new(),
                        audio_cursor_frame: 0,
                        video_frame_idx: 0,
                    },
                );
            Some(out_obj)
        }
        "track" if is_av_output(self_u) => {
            let t = AV_OUTPUTS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&self_u))
                .map(|o| o.track_ptr)
                .unwrap_or(0);
            Some(t as *mut c_void)
        }
        "outputSettings" if is_av_output(self_u) => {
            let s = AV_OUTPUTS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&self_u))
                .map(|o| o.settings_ptr)
                .unwrap_or(0);
            Some(s as *mut c_void)
        }
        "alwaysCopiesSampleData" if is_av_output(self_u) => {
            let v = AV_OUTPUTS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&self_u))
                .is_some_and(|o| o.always_copies);
            Some(usize::from(v) as *mut c_void)
        }
        "setAlwaysCopiesSampleData:" if is_av_output(self_u) => {
            if let Some(o) = AV_OUTPUTS.lock().unwrap().as_mut().and_then(|m| m.get_mut(&self_u)) {
                o.always_copies = (a1 as usize & 0xff) != 0;
            }
            Some(core::ptr::null_mut())
        }
        "copyNextSampleBuffer" if is_av_output(self_u) => {
            Some(copy_next_sample_buffer_for_output(self_u))
        }

        // AVAssetImageGenerator
        "assetImageGeneratorWithAsset:" => {
            let img_gen = alloc_class_or_nsobject(c"AVAssetImageGenerator");
            if !a1.is_null() {
                AV_IMAGE_GENS
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(img_gen as usize, a1 as usize);
            }
            Some(img_gen)
        }
        "copyCGImageAtTime:actualTime:error:" => {
            let asset_ptr = AV_IMAGE_GENS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&self_u).copied());
            let path = asset_ptr.and_then(|ap| {
                AV_ASSETS
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&ap).map(|a| a.path.clone()))
            });
            if let Some(path) = path {
                Some(host_bridges::decode_video_frame_to_cgimage(&path, 0.0, 320, 180))
            } else {
                Some(core::ptr::null_mut())
            }
        }

        // AVPlayer / AVPlayerItem / AVPlayerItemVideoOutput
        "playerItemWithURL:" => {
            let item = crate::objc::objc_alloc((&raw const crate::objc::OBJC_CLASS_NSOBJECT) as *mut c_void);
            populate_asset_from_url(item, a1);
            Some(item)
        }
        "playerWithURL:" | "playerWithPlayerItem:" => {
            let player = crate::objc::objc_alloc((&raw const crate::objc::OBJC_CLASS_NSOBJECT) as *mut c_void);
            let item = if sname == "playerWithURL:" && !a1.is_null() {
                let it = crate::objc::objc_alloc((&raw const crate::objc::OBJC_CLASS_NSOBJECT) as *mut c_void);
                populate_asset_from_url(it, a1);
                it as usize
            } else {
                a1 as usize
            };
            AV_PLAYERS
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(player as usize, item);
            Some(player)
        }
        "currentItem" => {
            let item = AV_PLAYERS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&self_u).copied())
                .unwrap_or(0);
            Some(item as *mut c_void)
        }
        "play" if AV_PLAYERS.lock().unwrap().as_ref().is_some_and(|m| m.contains_key(&self_u)) => {
            AV_PLAYER_PLAYING
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(self_u, true);
            Some(core::ptr::null_mut())
        }
        "pause" if AV_PLAYERS.lock().unwrap().as_ref().is_some_and(|m| m.contains_key(&self_u)) => {
            AV_PLAYER_PLAYING
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(self_u, false);
            Some(core::ptr::null_mut())
        }
        "initWithPixelBufferAttributes:" => {
            let w = read_dict_u32(a1 as *const c_void, "Width").unwrap_or(1280);
            let h = read_dict_u32(a1 as *const c_void, "Height").unwrap_or(720);
            AV_VIDEO_OUTPUTS
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(self_u, (w, h));
            Some(self_obj)
        }
        "hasNewPixelBufferForItemTime:" if AV_VIDEO_OUTPUTS.lock().unwrap().as_ref().is_some_and(|m| m.contains_key(&self_u)) => {
            Some(1usize as *mut c_void)
        }
        _ => None,
    }
}

fn copy_next_sample_buffer_for_output(output_ptr: usize) -> *mut c_void {
    let mut guard = AV_OUTPUTS.lock().unwrap();
    let Some(o) = guard.as_mut().and_then(|m| m.get_mut(&output_ptr)) else {
        return core::ptr::null_mut();
    };
    if !o.started {
        o.started = true;
        if o.is_audio && o.audio_pcm.is_empty() {
            o.audio_pcm = host_bridges::decode_audio_pcm_f32(&o.path, o.sample_rate, o.channels, o.start_secs, None)
                .unwrap_or_default();
        }
    }
    if o.is_audio {
        let ch = o.channels.max(1) as usize;
        let total_frames = o.audio_pcm.len() / ch;
        if o.audio_cursor_frame >= total_frames {
            return core::ptr::null_mut();
        }
        const CHUNK_FRAMES: usize = 4096;
        let frames = (total_frames - o.audio_cursor_frame).min(CHUNK_FRAMES);
        let non_interleaved = read_dict_bool(o.settings_ptr as *const c_void, "AVLinearPCMIsNonInterleaved")
            .unwrap_or(false);
        let byte_len = frames * ch * 4;
        let mut raw_bytes = vec![0u8; byte_len];
        if non_interleaved && ch > 1 {
            for c in 0..ch {
                for f in 0..frames {
                    let s = o.audio_pcm[(o.audio_cursor_frame + f) * ch + c];
                    let off = (c * frames + f) * 4;
                    raw_bytes[off..off + 4].copy_from_slice(&s.to_le_bytes());
                }
            }
        } else {
            for i in 0..(frames * ch) {
                let s = o.audio_pcm[o.audio_cursor_frame * ch + i];
                let off = i * 4;
                raw_bytes[off..off + 4].copy_from_slice(&s.to_le_bytes());
            }
        }
        let pts_secs = o.start_secs + (o.audio_cursor_frame as f64) / (o.sample_rate.max(1) as f64);
        let dur_secs = (frames as f64) / (o.sample_rate.max(1) as f64);
        o.audio_cursor_frame += frames;

        let mut bb: *mut c_void = core::ptr::null_mut();
        let mem = raw_bytes.as_ptr() as *mut c_void;
        if cm_block_buffer_create_with_memory_block(
            core::ptr::null(),
            core::ptr::null_mut(),
            byte_len,
            core::ptr::null(),
            core::ptr::null(),
            0,
            byte_len,
            1, // kCMBlockBufferAssureMemoryNowFlag
            &raw mut bb,
        ) != 0
            || bb.is_null()
        {
            return core::ptr::null_mut();
        }
        let _ = media::cm_block_buffer_replace_data_bytes(mem, bb, 0, byte_len);

        let fd = cm_audio_format_description_create_simple(
            o.sample_rate as f64,
            o.channels,
            32,
            true,
            non_interleaved,
        );
        let timing = CMSampleTimingInfo {
            duration: cm_time_make_with_seconds(dur_secs, o.sample_rate as i32),
            presentation_time_stamp: cm_time_make_with_seconds(pts_secs, o.sample_rate as i32),
            decode_time_stamp: cm_time_make_with_seconds(pts_secs, o.sample_rate as i32),
        };
        let mut sbuf: *mut c_void = core::ptr::null_mut();
        let rc = cm_sample_buffer_create_ready(
            core::ptr::null(),
            bb,
            fd,
            frames as isize,
            1,
            &raw const timing,
            0,
            core::ptr::null(),
            &raw mut sbuf,
        );
        cf::cf_release(bb);
        cf::cf_release(fd);
        if rc == 0 { sbuf } else { core::ptr::null_mut() }
    } else {
        let fps = o.fps.max(1.0);
        let t_secs = o.start_secs + (o.video_frame_idx as f64) / fps;
        if o.end_secs > 0.0 && t_secs >= o.end_secs {
            return core::ptr::null_mut();
        }
        let path = o.path.clone();
        let w = o.width;
        let h = o.height;
        o.video_frame_idx += 1;
        drop(guard);

        let Some(bgra) = host_bridges::decode_video_frame_bgra(&path, t_secs, w, h) else {
            return core::ptr::null_mut();
        };
        let mut pb: *mut c_void = core::ptr::null_mut();
        if cv_pixel_buffer_create(
            core::ptr::null(),
            w as usize,
            h as usize,
            u32::from_be_bytes(*b"BGRA"),
            core::ptr::null(),
            &raw mut pb,
        ) != 0
            || pb.is_null()
        {
            return core::ptr::null_mut();
        }
        cv_pixel_buffer_lock_base_address(pb, 0);
        let dst = cv_pixel_buffer_get_base_address(pb) as *mut u8;
        let dst_sz = cv_pixel_buffer_get_data_size(pb);
        if !dst.is_null() && dst_sz > 0 {
            let copy_len = dst_sz.min(bgra.len());
            unsafe { core::ptr::copy_nonoverlapping(bgra.as_ptr(), dst, copy_len) };
        }
        cv_pixel_buffer_unlock_base_address(pb, 0);

        let mut fd: *mut c_void = core::ptr::null_mut();
        let _ = cm_video_format_description_create(
            core::ptr::null(),
            u32::from_be_bytes(*b"BGRA"),
            w as i32,
            h as i32,
            core::ptr::null(),
            &raw mut fd,
        );
        let timing = CMSampleTimingInfo {
            duration: cm_time_make_with_seconds(1.0 / fps, 600),
            presentation_time_stamp: cm_time_make_with_seconds(t_secs, 600),
            decode_time_stamp: cm_time_make_with_seconds(t_secs, 600),
        };
        let mut sbuf: *mut c_void = core::ptr::null_mut();
        let rc = cm_sample_buffer_create_for_image_buffer(
            core::ptr::null(),
            pb,
            1,
            core::ptr::null(),
            core::ptr::null_mut(),
            fd,
            &raw const timing,
            &raw mut sbuf,
        );
        cf::cf_release(pb);
        if !fd.is_null() {
            cf::cf_release(fd);
        }
        if rc == 0 { sbuf } else { core::ptr::null_mut() }
    }
}

/// Optional duration override for `AVURLAsset` / `AVAssetTrack` used by `objc_msg_send_fpret`.
pub fn asset_duration_secs(obj: usize) -> Option<f64> {
    AV_ASSETS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&obj))
        .map(|a| a.duration_secs)
}

pub fn is_player_playing(player: usize) -> Option<bool> {
    AV_PLAYER_PLAYING
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&player).copied())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::objc::{objc_msg_send, sel_register_name};

    #[test]
    fn avurlasset_and_reader_probe_and_decode_generated_wav() {
        let wav_path = std::env::temp_dir().join("macrun_avfoundation_test.wav");
        let _ = std::fs::remove_file(&wav_path);
        // Generate a 0.25s 440Hz stereo WAV using ffmpeg
        let ok = std::process::Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "sine=frequency=440:duration=0.25:sample_rate=44100",
                "-ac",
                "2",
                wav_path.to_str().unwrap(),
            ])
            .status()
            .is_ok_and(|s| s.success());
        if !ok {
            return;
        }
        let nsurl_cls = (&raw const crate::objc::OBJC_CLASS_NSURL) as *mut c_void;
        let p_cf = cf::create_cf_string_from_str(wav_path.to_str().unwrap());
        let f1: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> *mut c_void =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        let url = f1(nsurl_cls, sel_register_name(c"fileURLWithPath:".as_ptr()), p_cf);
        let av_cls = crate::objc::objc_look_up_class(c"AVURLAsset".as_ptr()) as *mut c_void;
        let f2: extern "C" fn(*mut c_void, *const c_char, *mut c_void, *mut c_void) -> *mut c_void =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        let asset = f2(
            av_cls,
            sel_register_name(c"URLAssetWithURL:options:".as_ptr()),
            url,
            core::ptr::null_mut(),
        );
        assert!(!asset.is_null());
        let dur = av_duration_cmtime(asset as usize).expect("duration");
        assert!(dur.value > 0);

        let soun = cf::create_cf_string_from_str("soun");
        let tracks = f1(asset, sel_register_name(c"tracksWithMediaType:".as_ptr()), soun);
        assert_eq!(cf::cf_array_get_count(tracks), 1);
        let trk = cf::cf_array_get_value_at_index(tracks, 0) as *mut c_void;
        let f0: extern "C" fn(*mut c_void, *const c_char) -> *mut c_void =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        let fds = f0(trk, sel_register_name(c"formatDescriptions".as_ptr()));
        assert_eq!(cf::cf_array_get_count(fds), 1);
        let fd = cf::cf_array_get_value_at_index(fds, 0);
        let asbd = media::cm_audio_format_description_get_stream_basic_description(fd);
        assert!(!asbd.is_null());
        assert_eq!(unsafe { (*asbd).channels_per_frame }, 2);

        let rdr_cls = crate::objc::objc_look_up_class(c"AVAssetReader".as_ptr()) as *mut c_void;
        let rdr = f2(
            rdr_cls,
            sel_register_name(c"assetReaderWithAsset:error:".as_ptr()),
            asset,
            core::ptr::null_mut(),
        );
        assert!(!rdr.is_null());
        let out_cls = crate::objc::objc_look_up_class(c"AVAssetReaderTrackOutput".as_ptr()) as *mut c_void;
        let out = f2(
            out_cls,
            sel_register_name(c"assetReaderTrackOutputWithTrack:outputSettings:".as_ptr()),
            trk,
            core::ptr::null_mut(),
        );
        assert!(!out.is_null());
        let _ = f1(rdr, sel_register_name(c"addOutput:".as_ptr()), out);
        assert_eq!(
            f0(rdr, sel_register_name(c"startReading".as_ptr())) as usize,
            1
        );
        let sbuf = f0(out, sel_register_name(c"copyNextSampleBuffer".as_ptr()));
        assert!(!sbuf.is_null());
        assert!(media::cm_sample_buffer_get_num_samples(sbuf) > 0);

        let _ = std::fs::remove_file(&wav_path);
    }
}
