//! `AVFoundation` Objective-C subsystem (`AVURLAsset`, `AVAssetTrack`, `AVAssetResourceLoader`,
//! `AVAssetReader`, `AVAssetReaderTrackOutput`, `AVAssetImageGenerator`, `AVPlayerItem`,
//! `AVPlayer`, `AVPlayerItemVideoOutput`) backed by `host_bridges` (`ffprobe` / `ffmpeg`) and
//! `media` (`CMTime`, `CMFormatDescription`, `CMBlockBuffer`, `CMSampleBuffer`, `CVPixelBuffer`).

use std::ffi::{CStr, c_char, c_void};
use std::path::PathBuf;
use std::sync::atomic::{AtomicI32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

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

const MAX_RESOURCE_LOADER_BYTES: i64 = 256 * 1024 * 1024;
const RESOURCE_LOADER_CHUNK_BYTES: isize = 4 * 1024 * 1024;

type AvTempKey = (i64, &'static str, u64, u64);

#[derive(Clone)]
struct AvAssetRecord {
    path: String,
    url_ptr: usize,
    duration_secs: f64,
    tracks: Vec<usize>,
    loader_ptr: usize,
    temp_file: Option<PathBuf>,
    temp_key: Option<AvTempKey>,
}

#[derive(Clone)]
struct AvResourceLoaderRecord {
    delegate: usize,
    queue: usize,
    loaded: bool,
}

#[derive(Clone)]
struct AvLoadingRequestRecord {
    content_info_ptr: usize,
    data_req_ptr: usize,
    finished: bool,
}

#[derive(Clone, Default)]
struct AvContentInfoRecord {
    content_type: String,
    content_length: i64,
    byte_range_supported: bool,
}

#[derive(Clone, Default)]
struct AvDataRequestRecord {
    requested_offset: i64,
    requested_length: isize,
    current_offset: i64,
    data: Vec<u8>,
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
    audio_pcm: Vec<f32>,
    audio_cursor_frame: usize,
    video_frame_idx: usize,
}

#[derive(Clone)]
struct AvPlayerItemRecord {
    asset_ptr: usize,
    outputs: Vec<usize>,
}

#[derive(Clone)]
struct AvPlayerRecord {
    item_ptr: usize,
    rate: f32,
    base_time_secs: f64,
    anchor: Instant,
    muted: bool,
}

#[derive(Clone)]
struct AvVideoOutputRecord {
    width: u32,
    height: u32,
    item_ptr: usize,
    last_frame_key: Option<(u64, i64)>,
    explicit_seek: bool,
}

static AV_ASSETS: crate::StateMap<usize, AvAssetRecord> = crate::StateMap::new();
static AV_LOADERS: crate::StateMap<usize, AvResourceLoaderRecord> = crate::StateMap::new();
static AV_LOADING_REQS: crate::StateMap<usize, AvLoadingRequestRecord> = crate::StateMap::new();
static AV_CONTENT_INFOS: crate::StateMap<usize, AvContentInfoRecord> = crate::StateMap::new();
static AV_DATA_REQS: crate::StateMap<usize, AvDataRequestRecord> = crate::StateMap::new();
static AV_TRACKS: crate::StateMap<usize, AvTrackRecord> = crate::StateMap::new();
static AV_READERS: crate::StateMap<usize, AvReaderRecord> = crate::StateMap::new();
static AV_OUTPUTS: crate::StateMap<usize, AvTrackOutputRecord> = crate::StateMap::new();
static AV_IMAGE_GENS: crate::StateMap<usize, usize> = crate::StateMap::new();
static AV_PLAYER_ITEMS: crate::StateMap<usize, AvPlayerItemRecord> = crate::StateMap::new();
static AV_PLAYERS: crate::StateMap<usize, AvPlayerRecord> = crate::StateMap::new();
static AV_VIDEO_OUTPUTS: crate::StateMap<usize, AvVideoOutputRecord> = crate::StateMap::new();
static AV_VIDEO_DECODERS: crate::StateMap<
    usize,
    std::sync::Arc<std::sync::Mutex<Option<host_bridges::StreamingVideoDecoder>>>,
> = crate::StateMap::new();
static NEXT_TRACK_ID: AtomicI32 = AtomicI32::new(1);
static NEXT_TEMP_SEQ: AtomicU64 = AtomicU64::new(1);
static AV_TEMP_CACHE: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<AvTempKey, (PathBuf, usize)>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));
static AV_LIVE_TEMP_FILES: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashSet<PathBuf>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashSet::new()));
static AV_PROBE_CACHE: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<(String, u64), host_bridges::HostMediaDetail>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));
static ATEXIT_REGISTERED: std::sync::OnceLock<()> = std::sync::OnceLock::new();

unsafe extern "C" {
    fn atexit(cb: extern "C" fn()) -> std::ffi::c_int;
}

extern "C" fn cleanup_all_avf_temp_files() {
    if let Ok(mut live) = AV_LIVE_TEMP_FILES.lock() {
        for p in live.drain() {
            let _ = std::fs::remove_file(p);
        }
    }
    if let Ok(mut cache) = AV_TEMP_CACHE.lock() {
        cache.clear();
    }
}

fn register_avf_atexit() {
    ATEXIT_REGISTERED.get_or_init(|| {
        unsafe { atexit(cleanup_all_avf_temp_files) };
    });
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

fn release_asset_temp_file(temp_key: Option<AvTempKey>, temp_file: Option<PathBuf>) {
    if let Some(key) = temp_key {
        let remove_path = {
            let mut cache = AV_TEMP_CACHE.lock().unwrap();
            if let Some((path, refs)) = cache.get_mut(&key) {
                if *refs <= 1 {
                    let p = path.clone();
                    cache.remove(&key);
                    Some(p)
                } else {
                    *refs -= 1;
                    None
                }
            } else {
                temp_file
            }
        };
        if let Some(p) = remove_path {
            AV_LIVE_TEMP_FILES.lock().unwrap().remove(&p);
            let _ = std::fs::remove_file(p);
        }
    } else if let Some(p) = temp_file {
        AV_LIVE_TEMP_FILES.lock().unwrap().remove(&p);
        let _ = std::fs::remove_file(p);
    }
}

fn alloc_class_or_nsobject(name: &CStr) -> *mut c_void {
    let cls = crate::objc::objc_look_up_class(name.as_ptr());
    let target = if cls.is_null() {
        (&raw const crate::objc::OBJC_CLASS_NSOBJECT) as *mut c_void
    } else {
        cls as *mut c_void
    };
    crate::objc::objc_alloc(target)
}

fn is_valid_ptr(addr: usize) -> bool {
    addr >= 0x10000 && addr < 0x0000_7fff_ffff_ffff
}

fn cmtime_to_secs(t: CMTime) -> Option<f64> {
    if (t.flags & 1) == 0 || t.timescale <= 0 {
        return None;
    }
    Some((t.value as f64) / (t.timescale as f64))
}

fn resolve_url_path(url: *const c_void) -> Option<String> {
    if url.is_null() {
        return None;
    }
    let scheme_cf = cf::cf_url_copy_scheme(url);
    let scheme = cf::read_cf_string(scheme_cf);
    if !scheme_cf.is_null() {
        cf::cf_release(scheme_cf);
    }
    if let Some(ref s) = scheme {
        if !s.is_empty() && !s.eq_ignore_ascii_case("file") {
            return None;
        }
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

fn uti_to_ext(uti: &str) -> &'static str {
    let low = uti.to_ascii_lowercase();
    if low.contains("quicktime") || low == "mov" {
        "mov"
    } else if low.contains("avi") {
        "avi"
    } else if low.contains("webm") {
        "webm"
    } else if low.contains("matroska") || low == "mkv" {
        "mkv"
    } else {
        "mp4"
    }
}

fn populate_asset_from_host_path(
    obj: *mut c_void,
    path: String,
    url: *const c_void,
    temp_file: Option<PathBuf>,
    temp_key: Option<AvTempKey>,
) {
    let detail = if !path.is_empty() {
        let file_len = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        let pkey = (path.clone(), file_len);
        let cached = AV_PROBE_CACHE.lock().unwrap().get(&pkey).cloned();
        if let Some(d) = cached {
            Some(d)
        } else if let Some(d) = host_bridges::probe_media_streams(&path) {
            let mut pc = AV_PROBE_CACHE.lock().unwrap();
            if pc.len() >= 64 {
                pc.clear();
            }
            pc.insert(pkey, d.clone());
            Some(d)
        } else {
            None
        }
    } else {
        None
    };
    let duration_secs = detail
        .as_ref()
        .map(|d| d.duration_secs)
        .filter(|&d| d > 0.0)
        .or_else(|| {
            if !path.is_empty() {
                host_bridges::probe_media_file(&path).map(|p| p.duration_secs)
            } else {
                None
            }
        })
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
            AV_TRACKS.lock().insert(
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

    let (prev_loader, prev_url, prev_tmp, prev_key) = AV_ASSETS
        .lock()
        .get(&(obj as usize))
        .map(|a| (a.loader_ptr, a.url_ptr, a.temp_file.clone(), a.temp_key))
        .unwrap_or((0, 0, None, None));
    if prev_tmp != temp_file || prev_key != temp_key {
        release_asset_temp_file(prev_key, prev_tmp);
    }
    let final_url = if !url.is_null() {
        if url as usize != prev_url {
            cf::cf_retain(url as *mut c_void);
        }
        url as usize
    } else {
        prev_url
    };
    AV_ASSETS.lock().insert(
        obj as usize,
        AvAssetRecord {
            path,
            url_ptr: final_url,
            duration_secs,
            tracks,
            loader_ptr: prev_loader,
            temp_file,
            temp_key,
        },
    );
}

fn populate_asset_from_url(obj: *mut c_void, url: *const c_void) {
    let path = resolve_url_path(url).unwrap_or_default();
    populate_asset_from_host_path(obj, path, url, None, None);
}

fn invoke_resource_loader_request(
    loader_ptr: usize,
    delegate: usize,
    offset: i64,
    length: isize,
    want_content_info: bool,
) -> (AvContentInfoRecord, Vec<u8>) {
    let ci_ptr = if want_content_info {
        let obj = alloc_class_or_nsobject(c"AVAssetResourceLoadingContentInformationRequest");
        AV_CONTENT_INFOS
            .lock()
            .insert(obj as usize, AvContentInfoRecord::default());
        obj as usize
    } else {
        0
    };
    let dr_obj = alloc_class_or_nsobject(c"AVAssetResourceLoadingDataRequest");
    AV_DATA_REQS.lock().insert(
        dr_obj as usize,
        AvDataRequestRecord {
            requested_offset: offset,
            requested_length: length,
            current_offset: offset,
            data: Vec::new(),
        },
    );
    let req_obj = alloc_class_or_nsobject(c"AVAssetResourceLoadingRequest");
    AV_LOADING_REQS.lock().insert(
        req_obj as usize,
        AvLoadingRequestRecord {
            content_info_ptr: ci_ptr,
            data_req_ptr: dr_obj as usize,
            finished: false,
        },
    );

    let sel = crate::objc::sel_register_name(
        c"resourceLoader:shouldWaitForLoadingOfRequestedResource:".as_ptr(),
    );
    let send_fn: extern "C" fn(*mut c_void, *const c_char, *mut c_void, *mut c_void) -> u8 =
        unsafe { core::mem::transmute(crate::objc::objc_msg_send as *const ()) };
    let handled = send_fn(
        delegate as *mut c_void,
        sel,
        loader_ptr as *mut c_void,
        req_obj,
    );

    if handled != 0 {
        let deadline = Instant::now() + Duration::from_millis(2000);
        while Instant::now() < deadline {
            let done = AV_LOADING_REQS
                .lock()
                .get(&(req_obj as usize))
                .is_none_or(|r| r.finished);
            if done {
                break;
            }
            if cf::is_main_thread() {
                let _ = crate::dispatch::drain_main_queue();
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    let ci = if ci_ptr != 0 {
        AV_CONTENT_INFOS.lock().remove(&ci_ptr).unwrap_or_default()
    } else {
        AvContentInfoRecord::default()
    };
    let data = AV_DATA_REQS
        .lock()
        .remove(&(dr_obj as usize))
        .map(|d| d.data)
        .unwrap_or_default();
    AV_LOADING_REQS.lock().remove(&(req_obj as usize));
    (ci, data)
}

fn ensure_asset_loaded(asset_u: usize) {
    let (already_loaded, loader_ptr, url_ptr) = {
        let g = AV_ASSETS.lock();
        let Some(a) = g.get(&asset_u) else {
            return;
        };
        (!a.path.is_empty() || !a.tracks.is_empty(), a.loader_ptr, a.url_ptr)
    };
    if already_loaded || loader_ptr == 0 {
        return;
    }
    let delegate = {
        let mut g = AV_LOADERS.lock();
        let Some(ld) = g.get_mut(&loader_ptr) else {
            return;
        };
        if ld.loaded || ld.delegate == 0 {
            return;
        }
        ld.loaded = true;
        ld.delegate
    };

    // Probe content length and UTI via initial 2-byte request.
    let (ci, probe_bytes) = invoke_resource_loader_request(loader_ptr, delegate, 0, 2, true);
    let total_len = ci.content_length;
    if total_len <= 0 || total_len > MAX_RESOURCE_LOADER_BYTES {
        return;
    }

    let ext = uti_to_ext(&ci.content_type);
    const HEAD_FP_BYTES: i64 = 65_536;
    const TAIL_FP_BYTES: i64 = 4_096;

    // Build a cheap head+tail fingerprint before streaming the full resource.
    let head_target = total_len.min(HEAD_FP_BYTES) as usize;
    let mut head = Vec::with_capacity(head_target);
    if !probe_bytes.is_empty() {
        let take = probe_bytes.len().min(head_target);
        head.extend_from_slice(&probe_bytes[..take]);
    }
    while head.len() < head_target {
        let need = (head_target - head.len()) as isize;
        let (_, chunk) =
            invoke_resource_loader_request(loader_ptr, delegate, head.len() as i64, need, false);
        if chunk.is_empty() {
            break;
        }
        let take = chunk.len().min(head_target - head.len());
        head.extend_from_slice(&chunk[..take]);
    }
    let tail = if ci.byte_range_supported && total_len > HEAD_FP_BYTES {
        let tail_off = total_len - TAIL_FP_BYTES;
        let (_, t) =
            invoke_resource_loader_request(loader_ptr, delegate, tail_off, TAIL_FP_BYTES as isize, false);
        t
    } else {
        Vec::new()
    };
    let temp_key: AvTempKey = (total_len, ext, fnv1a_64(&head), fnv1a_64(&tail));

    let cached_hit = {
        let mut cache = AV_TEMP_CACHE.lock().unwrap();
        if let Some((path, refs)) = cache.get_mut(&temp_key) {
            if path.exists() {
                *refs += 1;
                Some(path.clone())
            } else {
                cache.remove(&temp_key);
                None
            }
        } else {
            None
        }
    };
    if let Some(cached_path) = cached_hit {
        let path_str = cached_path.to_string_lossy().into_owned();
        populate_asset_from_host_path(
            asset_u as *mut c_void,
            path_str,
            url_ptr as *const c_void,
            Some(cached_path),
            Some(temp_key),
        );
        return;
    }

    let seq = NEXT_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_path = std::env::temp_dir().join(format!(
        "macrun_avf_{}_{}.{}",
        std::process::id(),
        seq,
        ext
    ));

    let Ok(mut file) = std::fs::File::create(&tmp_path) else {
        return;
    };
    use std::io::Write;
    let mut offset: i64 = 0;
    if !head.is_empty() {
        let take = (head.len() as i64).min(total_len) as usize;
        if file.write_all(&head[..take]).is_err() {
            let _ = std::fs::remove_file(&tmp_path);
            return;
        }
        offset += take as i64;
    }
    while offset < total_len {
        let remaining = (total_len - offset) as isize;
        let chunk_len = remaining.min(RESOURCE_LOADER_CHUNK_BYTES);
        let (_, chunk) = invoke_resource_loader_request(loader_ptr, delegate, offset, chunk_len, false);
        if chunk.is_empty() {
            break;
        }
        let take = (chunk.len() as i64).min(total_len - offset) as usize;
        if file.write_all(&chunk[..take]).is_err() {
            let _ = std::fs::remove_file(&tmp_path);
            return;
        }
        offset += take as i64;
    }
    drop(file);

    if offset == 0 {
        let _ = std::fs::remove_file(&tmp_path);
        return;
    }
    register_avf_atexit();
    AV_LIVE_TEMP_FILES.lock().unwrap().insert(tmp_path.clone());
    AV_TEMP_CACHE
        .lock()
        .unwrap()
        .insert(temp_key, (tmp_path.clone(), 1));
    let tmp_str = tmp_path.to_string_lossy().into_owned();
    populate_asset_from_host_path(
        asset_u as *mut c_void,
        tmp_str,
        url_ptr as *const c_void,
        Some(tmp_path),
        Some(temp_key),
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

fn is_image_generator_receiver(obj: *mut c_void) -> bool {
    if obj.is_null() {
        return false;
    }
    let cls = crate::objc::objc_look_up_class(c"AVAssetImageGenerator".as_ptr());
    if cls.is_null() {
        return false;
    }
    obj as *const c_void == cls
        || crate::objc::objc_opt_is_kind_of_class(obj as *const c_void, cls) != 0
}

fn find_video_track_for_item(
    item_u: usize,
) -> Option<(String, u32, u32, f64, f64, String, Option<i64>, bool)> {
    let asset_u = AV_PLAYER_ITEMS.lock().get(&item_u).map(|it| it.asset_ptr)?;
    ensure_asset_loaded(asset_u);
    let trks = AV_ASSETS.lock().get(&asset_u)?.tracks.clone();
    let tg = AV_TRACKS.lock();
    trks.into_iter().find_map(|tid| {
        let t = tg.get(&tid)?;
        if t.info.codec_type == "video" {
            Some((
                t.path.clone(),
                t.info.width.max(1),
                t.info.height.max(1),
                t.info.fps.max(1.0),
                t.duration_secs.max(0.0),
                t.info.codec_name.clone(),
                t.info.nb_frames,
                t.info.is_vfr,
            ))
        } else {
            None
        }
    })
}

fn player_current_secs(p: &AvPlayerRecord) -> f64 {
    let raw = if p.rate != 0.0 {
        p.base_time_secs + p.anchor.elapsed().as_secs_f64() * (p.rate as f64)
    } else {
        p.base_time_secs
    };
    raw.max(0.0)
}

pub fn is_av_asset(obj: usize) -> bool {
    AV_ASSETS.with(|m| m.contains_key(&obj))
}

pub fn is_av_track(obj: usize) -> bool {
    AV_TRACKS.with(|m| m.contains_key(&obj))
}

pub fn is_av_reader(obj: usize) -> bool {
    AV_READERS.with(|m| m.contains_key(&obj))
}

pub fn is_av_output(obj: usize) -> bool {
    AV_OUTPUTS.with(|m| m.contains_key(&obj))
}

pub fn av_duration_cmtime(obj: usize) -> Option<CMTime> {
    if is_av_asset(obj) {
        ensure_asset_loaded(obj);
        if let Some(a) = AV_ASSETS.lock().get(&obj) {
            return Some(cm_time_make_with_seconds(a.duration_secs, 600));
        }
    }
    if let Some(item) = AV_PLAYER_ITEMS.lock().get(&obj).cloned() {
        ensure_asset_loaded(item.asset_ptr);
        if let Some(a) = AV_ASSETS.lock().get(&item.asset_ptr) {
            return Some(cm_time_make_with_seconds(a.duration_secs, 600));
        }
    }
    if let Some(t) = AV_TRACKS.lock().get(&obj) {
        let ts = if t.info.codec_type == "audio" {
            t.info.sample_rate.max(600) as i32
        } else {
            600
        };
        return Some(cm_time_make_with_seconds(t.duration_secs, ts));
    }
    None
}

pub fn av_player_current_cmtime(obj: usize) -> Option<CMTime> {
    if let Some(p) = AV_PLAYERS.lock().get(&obj) {
        return Some(cm_time_make_with_seconds(player_current_secs(p), 600));
    }
    let item_u = if AV_PLAYER_ITEMS.with(|m| m.contains_key(&obj)) {
        obj
    } else if let Some(vo) = AV_VIDEO_OUTPUTS.lock().get(&obj) {
        vo.item_ptr
    } else {
        return None;
    };
    if item_u == 0 {
        return Some(cm_time_make_with_seconds(0.0, 600));
    }
    let secs = AV_PLAYERS
        .lock()
        .values()
        .find(|p| p.item_ptr == item_u)
        .map(player_current_secs)
        .unwrap_or(0.0);
    Some(cm_time_make_with_seconds(secs, 600))
}

pub fn av_time_range(obj: usize) -> Option<CMTimeRange> {
    if let Some(r) = AV_READERS.lock().get(&obj) {
        ensure_asset_loaded(r.asset_ptr);
        let dur = r.duration_secs.unwrap_or_else(|| {
            AV_ASSETS
                .lock()
                .get(&r.asset_ptr)
                .map(|a| a.duration_secs)
                .unwrap_or(0.0)
        });
        return Some(CMTimeRange {
            start: cm_time_make_with_seconds(r.start_secs, 600),
            duration: cm_time_make_with_seconds(dur, 600),
        });
    }
    if let Some(t) = AV_TRACKS.lock().get(&obj) {
        return Some(CMTimeRange {
            start: cm_time_make_with_seconds(0.0, 600),
            duration: cm_time_make_with_seconds(t.duration_secs, 600),
        });
    }
    None
}

pub fn av_set_time_range(obj: usize, range: CMTimeRange) {
    let start_s = cmtime_to_secs(range.start).unwrap_or(0.0);
    let dur_s = if (range.duration.flags & 0x4) != 0 {
        None
    } else {
        cmtime_to_secs(range.duration).map(|v| v.max(0.0))
    };
    if let Some(r) = AV_READERS.lock().get_mut(&obj) {
        r.start_secs = start_s.max(0.0);
        r.duration_secs = dur_s;
    }
}

pub extern "C" fn av_track_natural_size(self_obj: *mut c_void, _sel: *const c_char) -> CGSize {
    AV_TRACKS
        .lock()
        .get(&(self_obj as usize))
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
        .get(&(self_obj as usize))
        .map(|t| t.info.fps as f32)
        .unwrap_or(0.0)
}

pub extern "C" fn av_player_rate(self_obj: *mut c_void, _sel: *const c_char) -> f32 {
    AV_PLAYERS
        .lock()
        .get(&(self_obj as usize))
        .map(|p| p.rate)
        .unwrap_or(0.0)
}

pub extern "C" fn av_player_set_rate(self_obj: *mut c_void, _sel: *const c_char, rate: f32) {
    if let Some(p) = AV_PLAYERS.lock().get_mut(&(self_obj as usize)) {
        p.base_time_secs = player_current_secs(p);
        p.anchor = Instant::now();
        p.rate = rate;
    }
}

fn reset_video_outputs_for_item(item_ptr: usize, _seek_secs: f64) {
    if item_ptr == 0 {
        return;
    }
    let mut g = AV_VIDEO_OUTPUTS.lock();
    for vo in g.values_mut() {
        if vo.item_ptr == item_ptr {
            vo.last_frame_key = None;
            vo.explicit_seek = true;
        }
    }
}

pub extern "C" fn av_player_seek_to_time(
    self_obj: *mut c_void,
    _sel: *const c_char,
    time: CMTime,
) {
    let seek_secs = cmtime_to_secs(time).unwrap_or(0.0).max(0.0);
    let item_ptr = if let Some(p) = AV_PLAYERS.lock().get_mut(&(self_obj as usize)) {
        p.base_time_secs = seek_secs;
        p.anchor = Instant::now();
        p.item_ptr
    } else {
        0
    };
    reset_video_outputs_for_item(item_ptr, seek_secs);
}

/// System V x86-64 ABI: `rdi=self, rsi=sel`, three 24-byte `CMTime` structs on stack.
pub extern "C" fn av_player_seek_to_time_tolerance(
    self_obj: *mut c_void,
    _sel: *const c_char,
    time: CMTime,
    _tol_before: CMTime,
    _tol_after: CMTime,
) {
    let seek_secs = cmtime_to_secs(time).unwrap_or(0.0).max(0.0);
    let item_ptr = if let Some(p) = AV_PLAYERS.lock().get_mut(&(self_obj as usize)) {
        p.base_time_secs = seek_secs;
        p.anchor = Instant::now();
        p.item_ptr
    } else {
        0
    };
    reset_video_outputs_for_item(item_ptr, seek_secs);
}

/// System V x86-64 ABI: `rdi=self, rsi=sel, rdx=completion`, three 24-byte `CMTime` structs on stack.
pub extern "C" fn av_player_seek_to_time_tolerance_completion(
    self_obj: *mut c_void,
    _sel: *const c_char,
    completion: *mut c_void,
    time: CMTime,
    _tol_before: CMTime,
    _tol_after: CMTime,
) {
    let seek_secs = cmtime_to_secs(time).unwrap_or(0.0).max(0.0);
    let item_ptr = if let Some(p) = AV_PLAYERS.lock().get_mut(&(self_obj as usize)) {
        p.base_time_secs = seek_secs;
        p.anchor = Instant::now();
        p.item_ptr
    } else {
        0
    };
    reset_video_outputs_for_item(item_ptr, seek_secs);
    let blk = completion as usize;
    if is_valid_ptr(blk) {
        let invoke = unsafe { *((blk + 16) as *const usize) };
        if invoke != 0 {
            let f: extern "C" fn(*mut c_void, u8) = unsafe { core::mem::transmute(invoke) };
            f(completion, 1);
        }
    }
}

fn video_frame_index_and_total(
    req_secs: f64,
    fps: f64,
    dur: f64,
    nb_frames: Option<i64>,
    is_vfr: bool,
) -> (f64, i64, Option<i64>) {
    let req = req_secs.max(0.0);
    let clamped = if dur > 0.0 { req.min(dur) } else { req };
    let total_frames = if !is_vfr {
        nb_frames
            .filter(|&n| n > 1 && fps > 0.0 && (dur <= 0.0 || ((n as f64 / fps) - dur).abs() < 1.0))
            .or_else(|| {
                (dur > 0.0 && fps > 0.0)
                    .then(|| (dur * fps).round() as i64)
                    .filter(|&n| n > 1)
            })
    } else {
        (dur > 0.0 && fps > 0.0)
            .then(|| (dur * fps).round() as i64)
            .filter(|&n| n > 1)
    };
    let mut frame_idx = (clamped * fps).floor() as i64;
    if let Some(n) = total_frames {
        if frame_idx >= n {
            frame_idx = n - 1;
        }
    }
    (clamped, frame_idx, total_frames)
}

/// System V x86-64 ABI: `rdi=self, rsi=sel`, 24-byte `CMTime` on stack.
pub extern "C" fn av_video_output_has_new_pixel_buffer(
    self_obj: *mut c_void,
    _sel: *const c_char,
    item_time: CMTime,
) -> u8 {
    let self_u = self_obj as usize;
    let Some(vo) = AV_VIDEO_OUTPUTS.lock().get(&self_u).cloned() else {
        return 0;
    };
    if vo.item_ptr == 0 {
        return 0;
    }
    let Some((path, trk_w, trk_h, fps, dur, _codec_name, nb_frames, is_vfr)) =
        find_video_track_for_item(vo.item_ptr)
    else {
        return 0;
    };
    let req_secs = cmtime_to_secs(item_time).unwrap_or(0.0);
    let (_clamped, frame_idx, _total_frames) =
        video_frame_index_and_total(req_secs, fps, dur, nb_frames, is_vfr);
    if vo.last_frame_key == Some((vo.item_ptr as u64, frame_idx)) {
        return 0;
    }
    let w = if vo.width > 0 { vo.width } else { trk_w };
    let h = if vo.height > 0 { vo.height } else { trk_h };
    let dec_arc = AV_VIDEO_DECODERS.lock().get(&self_u).cloned();
    if let Some(arc) = dec_arc {
        if let Ok(slot) = arc.try_lock() {
            if let Some(d) = slot.as_ref().filter(|d| d.matches(&path, w, h)) {
                let non_seeking_loop = d.is_looping() && !vo.explicit_seek;
                if (non_seeking_loop || d.is_within_forward_window(frame_idx))
                    && !d.has_ready_frame(frame_idx)
                {
                    return 0;
                }
            }
        }
    }
    1
}

fn record_av_copy_pb_trace(t0: Instant, produced_frame: bool, not_ready: bool) {
    struct CopyPbStats {
        calls: u64,
        frames: u64,
        not_ready: u64,
        sum_us: u64,
        max_us: u64,
        last_report: Option<Instant>,
    }
    static STATS: std::sync::Mutex<CopyPbStats> = std::sync::Mutex::new(CopyPbStats {
        calls: 0,
        frames: 0,
        not_ready: 0,
        sum_us: 0,
        max_us: 0,
        last_report: None,
    });
    let us = t0.elapsed().as_micros() as u64;
    if let Ok(mut st) = STATS.lock() {
        st.calls += 1;
        if produced_frame {
            st.frames += 1;
        }
        if not_ready {
            st.not_ready += 1;
        }
        st.sum_us += us;
        if us > st.max_us {
            st.max_us = us;
        }
        let now = Instant::now();
        let last = *st.last_report.get_or_insert(now);
        if now.duration_since(last) >= std::time::Duration::from_secs(2) {
            let avg_us = st.sum_us / st.calls.max(1);
            eprintln!(
                "[macrun-cv-upload] av_copy_pb calls={} frames={} not_ready={} avg_us={} max_us={}",
                st.calls, st.frames, st.not_ready, avg_us, st.max_us
            );
            st.calls = 0;
            st.frames = 0;
            st.not_ready = 0;
            st.sum_us = 0;
            st.max_us = 0;
            st.last_report = Some(now);
        }
    }
}

/// System V x86-64 ABI: `rdi=self, rsi=sel, rdx=out_item_time`, 24-byte `CMTime` on stack.
pub extern "C" fn av_video_output_copy_pixel_buffer(
    self_obj: *mut c_void,
    _sel: *const c_char,
    out_item_time: *mut CMTime,
    item_time: CMTime,
) -> *mut c_void {
    let trace_t0 = super::corevideo::trace_cv_upload_enabled().then(Instant::now);
    let self_u = self_obj as usize;
    let Some(vo) = AV_VIDEO_OUTPUTS.lock().get(&self_u).cloned() else {
        return core::ptr::null_mut();
    };
    let Some((path, trk_w, trk_h, fps, dur, codec_name, nb_frames, is_vfr)) =
        find_video_track_for_item(vo.item_ptr)
    else {
        return core::ptr::null_mut();
    };
    let req_secs = cmtime_to_secs(item_time).unwrap_or(0.0);
    let (clamped, frame_idx, total_frames) =
        video_frame_index_and_total(req_secs, fps, dur, nb_frames, is_vfr);
    let w = if vo.width > 0 { vo.width } else { trk_w };
    let h = if vo.height > 0 { vo.height } else { trk_h };

    let decoder_arc = AV_VIDEO_DECODERS
        .lock()
        .entry(self_u)
        .or_insert_with(|| std::sync::Arc::new(std::sync::Mutex::new(None)))
        .clone();

    let explicit_seek = vo.explicit_seek;
    if explicit_seek {
        if let Some(vo_mut) = AV_VIDEO_OUTPUTS.lock().get_mut(&self_u) {
            vo_mut.explicit_seek = false;
        }
    }

    let mut frame_vec: Option<Vec<u8>> = None;
    let mut frame_is_nv12 = false;
    let mut decoder_spawned = false;
    {
        let mut slot = decoder_arc.lock().unwrap();
        if let Some(d) = slot.as_mut().filter(|d| d.matches(&path, w, h)) {
            decoder_spawned = true;
            match d.take_frame_buf(frame_idx, explicit_seek) {
                host_bridges::FrameTakeResult::Frame(v) => {
                    frame_is_nv12 = d.is_nv12();
                    frame_vec = Some(v);
                }
                host_bridges::FrameTakeResult::NotReady => {
                    if let Some(t0) = trace_t0 {
                        record_av_copy_pb_trace(t0, false, true);
                    }
                    return core::ptr::null_mut();
                }
                host_bridges::FrameTakeResult::NeedReopen => {
                    if d.reopen(clamped, frame_idx, Some((trk_w, trk_h)), explicit_seek) {
                        if let host_bridges::FrameTakeResult::Frame(v) =
                            d.take_frame_buf(frame_idx, false)
                        {
                            frame_is_nv12 = d.is_nv12();
                            frame_vec = Some(v);
                        } else {
                            if let Some(t0) = trace_t0 {
                                record_av_copy_pb_trace(t0, false, true);
                            }
                            return core::ptr::null_mut();
                        }
                    } else {
                        if let Some(t0) = trace_t0 {
                            record_av_copy_pb_trace(t0, false, false);
                        }
                        return core::ptr::null_mut();
                    }
                }
            }
        } else {
            *slot = None;
            let opened = host_bridges::StreamingVideoDecoder::open(
                &path,
                clamped,
                frame_idx,
                w,
                h,
                Some((trk_w, trk_h)),
                total_frames,
                Some(&codec_name),
                fps,
                is_vfr,
                explicit_seek,
            );
            *slot = opened;
            if let Some(d) = slot.as_mut() {
                decoder_spawned = true;
                match d.take_frame_buf(frame_idx, explicit_seek) {
                    host_bridges::FrameTakeResult::Frame(v) => {
                        frame_is_nv12 = d.is_nv12();
                        frame_vec = Some(v);
                    }
                    host_bridges::FrameTakeResult::NotReady => {
                        if let Some(t0) = trace_t0 {
                            record_av_copy_pb_trace(t0, false, true);
                        }
                        return core::ptr::null_mut();
                    }
                    host_bridges::FrameTakeResult::NeedReopen => {
                        if d.reopen(clamped, frame_idx, Some((trk_w, trk_h)), explicit_seek) {
                            if let host_bridges::FrameTakeResult::Frame(v) =
                                d.take_frame_buf(frame_idx, false)
                            {
                                frame_is_nv12 = d.is_nv12();
                                frame_vec = Some(v);
                            } else {
                                if let Some(t0) = trace_t0 {
                                    record_av_copy_pb_trace(t0, false, true);
                                }
                                return core::ptr::null_mut();
                            }
                        } else {
                            if let Some(t0) = trace_t0 {
                                record_av_copy_pb_trace(t0, false, false);
                            }
                            return core::ptr::null_mut();
                        }
                    }
                }
            }
        }
    }

    let pb = if let Some(vec) = frame_vec {
        if frame_is_nv12 {
            super::corevideo::cv_pixel_buffer_create_from_nv12_vec(w as usize, h as usize, vec)
        } else {
            super::corevideo::cv_pixel_buffer_create_from_vec(
                w as usize,
                h as usize,
                u32::from_be_bytes(*b"BGRA"),
                vec,
            )
        }
    } else if !decoder_spawned {
        let Some(bgra) = host_bridges::decode_video_frame_bgra(&path, clamped, w, h) else {
            if let Some(t0) = trace_t0 {
                record_av_copy_pb_trace(t0, false, false);
            }
            return core::ptr::null_mut();
        };
        super::corevideo::cv_pixel_buffer_create_from_vec(
            w as usize,
            h as usize,
            u32::from_be_bytes(*b"BGRA"),
            bgra,
        )
    } else {
        if let Some(t0) = trace_t0 {
            record_av_copy_pb_trace(t0, false, false);
        }
        return core::ptr::null_mut();
    };
    if pb.is_null() {
        if let Some(t0) = trace_t0 {
            record_av_copy_pb_trace(t0, false, false);
        }
        return core::ptr::null_mut();
    }

    if !out_item_time.is_null() {
        unsafe { *out_item_time = item_time };
    }
    if let Some(vo_mut) = AV_VIDEO_OUTPUTS.lock().get_mut(&self_u) {
        vo_mut.last_frame_key = Some((vo.item_ptr as u64, frame_idx));
    }
    if let Some(t0) = trace_t0 {
        record_av_copy_pb_trace(t0, true, false);
    }
    pb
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
        "resourceLoader" if is_av_asset(self_u) => {
            let existing = AV_ASSETS
                .lock()
                .get(&self_u)
                .map(|a| a.loader_ptr)
                .unwrap_or(0);
            if existing != 0 {
                return Some(existing as *mut c_void);
            }
            let loader = alloc_class_or_nsobject(c"AVAssetResourceLoader");
            AV_LOADERS.lock().insert(
                loader as usize,
                AvResourceLoaderRecord {
                    delegate: 0,
                    queue: 0,
                    loaded: false,
                },
            );
            if let Some(a) = AV_ASSETS.lock().get_mut(&self_u) {
                a.loader_ptr = loader as usize;
            }
            Some(loader)
        }
        "setDelegate:queue:" if AV_LOADERS.with(|m| m.contains_key(&self_u)) => {
            if let Some(ld) = AV_LOADERS.lock().get_mut(&self_u) {
                ld.delegate = a1 as usize;
                ld.queue = a2;
                ld.loaded = false;
            }
            Some(core::ptr::null_mut())
        }
        "contentInformationRequest" if AV_LOADING_REQS.with(|m| m.contains_key(&self_u)) => {
            let p = AV_LOADING_REQS
                .lock()
                .get(&self_u)
                .map(|r| r.content_info_ptr)
                .unwrap_or(0);
            Some(p as *mut c_void)
        }
        "dataRequest" if AV_LOADING_REQS.with(|m| m.contains_key(&self_u)) => {
            let p = AV_LOADING_REQS
                .lock()
                .get(&self_u)
                .map(|r| r.data_req_ptr)
                .unwrap_or(0);
            Some(p as *mut c_void)
        }
        "request" | "isCancelled" if AV_LOADING_REQS.with(|m| m.contains_key(&self_u)) => {
            Some(core::ptr::null_mut())
        }
        "finishLoading" | "finishLoadingWithError:"
            if AV_LOADING_REQS.with(|m| m.contains_key(&self_u)) =>
        {
            if let Some(r) = AV_LOADING_REQS.lock().get_mut(&self_u) {
                r.finished = true;
            }
            Some(core::ptr::null_mut())
        }
        "setContentType:" if AV_CONTENT_INFOS.with(|m| m.contains_key(&self_u)) => {
            let s = cf::read_cf_string(a1).unwrap_or_default();
            if let Some(ci) = AV_CONTENT_INFOS.lock().get_mut(&self_u) {
                ci.content_type = s;
            }
            Some(core::ptr::null_mut())
        }
        "contentType" if AV_CONTENT_INFOS.with(|m| m.contains_key(&self_u)) => {
            let s = AV_CONTENT_INFOS
                .lock()
                .get(&self_u)
                .map(|ci| ci.content_type.clone())
                .unwrap_or_default();
            Some(cf::create_cf_string_from_str(&s))
        }
        "setContentLength:" if AV_CONTENT_INFOS.with(|m| m.contains_key(&self_u)) => {
            if let Some(ci) = AV_CONTENT_INFOS.lock().get_mut(&self_u) {
                ci.content_length = a1 as isize as i64;
            }
            Some(core::ptr::null_mut())
        }
        "contentLength" if AV_CONTENT_INFOS.with(|m| m.contains_key(&self_u)) => {
            let len = AV_CONTENT_INFOS
                .lock()
                .get(&self_u)
                .map(|ci| ci.content_length)
                .unwrap_or(0);
            Some(len as isize as usize as *mut c_void)
        }
        "setByteRangeAccessSupported:" if AV_CONTENT_INFOS.with(|m| m.contains_key(&self_u)) => {
            if let Some(ci) = AV_CONTENT_INFOS.lock().get_mut(&self_u) {
                ci.byte_range_supported = (a1 as usize & 0xff) != 0;
            }
            Some(core::ptr::null_mut())
        }
        "isByteRangeAccessSupported" if AV_CONTENT_INFOS.with(|m| m.contains_key(&self_u)) => {
            let v = AV_CONTENT_INFOS
                .lock()
                .get(&self_u)
                .is_some_and(|ci| ci.byte_range_supported);
            Some(usize::from(v) as *mut c_void)
        }
        "requestedOffset" if AV_DATA_REQS.with(|m| m.contains_key(&self_u)) => {
            let v = AV_DATA_REQS
                .lock()
                .get(&self_u)
                .map(|d| d.requested_offset)
                .unwrap_or(0);
            Some(v as isize as usize as *mut c_void)
        }
        "requestedLength" if AV_DATA_REQS.with(|m| m.contains_key(&self_u)) => {
            let v = AV_DATA_REQS
                .lock()
                .get(&self_u)
                .map(|d| d.requested_length)
                .unwrap_or(0);
            Some(v as usize as *mut c_void)
        }
        "currentOffset" if AV_DATA_REQS.with(|m| m.contains_key(&self_u)) => {
            let v = AV_DATA_REQS
                .lock()
                .get(&self_u)
                .map(|d| d.current_offset)
                .unwrap_or(0);
            Some(v as isize as usize as *mut c_void)
        }
        "requestsAllDataToEndOfResource" if AV_DATA_REQS.with(|m| m.contains_key(&self_u)) => {
            Some(core::ptr::null_mut())
        }
        "respondWithData:" if AV_DATA_REQS.with(|m| m.contains_key(&self_u)) => {
            if !a1.is_null() {
                let len = cf::cf_data_get_length(a1).max(0) as usize;
                let ptr = cf::cf_data_get_byte_ptr(a1);
                if !ptr.is_null() && len > 0 {
                    let slice = unsafe { core::slice::from_raw_parts(ptr, len) };
                    if let Some(d) = AV_DATA_REQS.lock().get_mut(&self_u) {
                        d.data.extend_from_slice(slice);
                        d.current_offset += len as i64;
                    }
                }
            }
            Some(core::ptr::null_mut())
        }
        "URL" if is_av_asset(self_u) => {
            let u = AV_ASSETS.lock().get(&self_u).map(|a| a.url_ptr).unwrap_or(0);
            Some(u as *mut c_void)
        }
        "hasProtectedContent" if is_av_asset(self_u) => Some(core::ptr::null_mut()),
        "isPlayable" | "isReadable" if is_av_asset(self_u) => {
            ensure_asset_loaded(self_u);
            let ok = AV_ASSETS
                .lock()
                .get(&self_u)
                .is_some_and(|a| !a.tracks.is_empty());
            Some(usize::from(ok) as *mut c_void)
        }
        "cancelLoading" if is_av_asset(self_u) => {
            let released = AV_ASSETS
                .lock()
                .get_mut(&self_u)
                .map(|a| (a.temp_key.take(), a.temp_file.take()));
            if let Some((tk, tf)) = released {
                release_asset_temp_file(tk, tf);
            }
            Some(core::ptr::null_mut())
        }
        "commonMetadata" | "metadata" if is_av_asset(self_u) => Some(cf::cf_array_create(
            core::ptr::null(),
            core::ptr::null(),
            0,
            core::ptr::null(),
        )),
        "tracks" if is_av_asset(self_u) => {
            ensure_asset_loaded(self_u);
            let trks = AV_ASSETS
                .lock()
                .get(&self_u)
                .map(|a| a.tracks.clone())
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
            ensure_asset_loaded(self_u);
            let req = cf::read_cf_string(a1).unwrap_or_default();
            let want_audio = req == "soun" || req.eq_ignore_ascii_case("audio");
            let want_video = req == "vide" || req.eq_ignore_ascii_case("video");
            let all_trks = AV_ASSETS
                .lock()
                .get(&self_u)
                .map(|a| a.tracks.clone())
                .unwrap_or_default();
            let tracks_guard = AV_TRACKS.lock();
            let ptrs: Vec<*const c_void> = all_trks
                .into_iter()
                .filter(|id| {
                    tracks_guard.get(id).is_some_and(|t| {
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
            ensure_asset_loaded(self_u);
            if is_valid_ptr(a2) {
                let invoke = unsafe { *((a2 + 16) as *const usize) };
                if invoke != 0 {
                    let f: extern "C" fn(*mut c_void) = unsafe { core::mem::transmute(invoke) };
                    f(a2 as *mut c_void);
                }
            }
            Some(core::ptr::null_mut())
        }
        "statusOfValueForKey:error:" if is_av_asset(self_u) => {
            ensure_asset_loaded(self_u);
            Some(2usize as *mut c_void) // AVKeyValueStatusLoaded
        }

        // AVAssetTrack
        "trackID" if is_av_track(self_u) => {
            let id = AV_TRACKS
                .lock()
                .get(&self_u)
                .map(|t| (t.info.index + 1).max(1) as usize)
                .unwrap_or(1);
            Some(id as *mut c_void)
        }
        "mediaType" if is_av_track(self_u) => {
            let mt = AV_TRACKS
                .lock()
                .get(&self_u)
                .map(|t| {
                    if t.info.codec_type == "audio" {
                        "soun"
                    } else {
                        "vide"
                    }
                })
                .unwrap_or("vide");
            Some(cf::create_cf_string_from_str(mt))
        }
        "naturalTimeScale" if is_av_track(self_u) => {
            let ts = AV_TRACKS
                .lock()
                .get(&self_u)
                .map(|t| {
                    if t.info.codec_type == "audio" {
                        t.info.sample_rate.max(600) as usize
                    } else {
                        600
                    }
                })
                .unwrap_or(600);
            Some(ts as *mut c_void)
        }
        "formatDescriptions" if is_av_track(self_u) => {
            let fd = AV_TRACKS
                .lock()
                .get(&self_u)
                .map(|t| t.format_desc)
                .unwrap_or(0);
            if fd != 0 {
                let item = fd as *const c_void;
                Some(cf::cf_array_create(
                    core::ptr::null(),
                    &raw const item,
                    1,
                    core::ptr::null(),
                ))
            } else {
                Some(cf::cf_array_create(
                    core::ptr::null(),
                    core::ptr::null(),
                    0,
                    core::ptr::null(),
                ))
            }
        }
        "isEnabled" | "isPlayable" | "isReadable" if is_av_track(self_u) => {
            Some(1usize as *mut c_void)
        }
        "asset" if is_av_track(self_u) => {
            let ap = AV_TRACKS
                .lock()
                .get(&self_u)
                .map(|t| t.asset_ptr)
                .unwrap_or(0);
            Some(ap as *mut c_void)
        }

        // AVAssetReader
        "assetReaderWithAsset:error:" | "initWithAsset:error:" => {
            if is_valid_ptr(a2) {
                unsafe { *(a2 as *mut *mut c_void) = core::ptr::null_mut() };
            }
            if a1.is_null() || !is_av_asset(a1 as usize) {
                return Some(core::ptr::null_mut());
            }
            ensure_asset_loaded(a1 as usize);
            let rdr = if sname == "initWithAsset:error:" && !crate::objc::is_objc_class(self_obj) {
                self_obj
            } else {
                alloc_class_or_nsobject(c"AVAssetReader")
            };
            AV_READERS.lock().insert(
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
                if let Some(r) = AV_READERS.lock().get_mut(&self_u) {
                    if !r.outputs.contains(&(a1 as usize)) {
                        r.outputs.push(a1 as usize);
                    }
                }
            }
            Some(core::ptr::null_mut())
        }
        "startReading" if is_av_reader(self_u) => {
            let (outputs, start_secs, dur_opt, asset_dur) = {
                let mut g = AV_READERS.lock();
                let Some(r) = g.get_mut(&self_u) else {
                    return Some(core::ptr::null_mut());
                };
                r.status = 1; // Reading
                let ad = AV_ASSETS
                    .lock()
                    .get(&r.asset_ptr)
                    .map(|a| a.duration_secs)
                    .unwrap_or(0.0);
                (r.outputs.clone(), r.start_secs, r.duration_secs, ad)
            };
            let end_secs = dur_opt
                .map(|d| start_secs + d)
                .unwrap_or(asset_dur)
                .max(start_secs);
            let mut out_map = AV_OUTPUTS.lock();
            {
                let m = &mut *out_map;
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
            if let Some(r) = AV_READERS.lock().get_mut(&self_u) {
                r.status = 4;
            }
            Some(core::ptr::null_mut())
        }
        "status" if is_av_reader(self_u) => {
            let st = AV_READERS
                .lock()
                .get(&self_u)
                .map(|r| r.status)
                .unwrap_or(0);
            Some(st as usize as *mut c_void)
        }
        "error" if is_av_reader(self_u) => Some(core::ptr::null_mut()),

        // AVAssetReaderTrackOutput
        "assetReaderTrackOutputWithTrack:outputSettings:" | "initWithTrack:outputSettings:" => {
            let trk = AV_TRACKS.lock().get(&(a1 as usize)).cloned();
            let Some(t) = trk else {
                return Some(core::ptr::null_mut());
            };
            let out_obj = if sname == "initWithTrack:outputSettings:"
                && !crate::objc::is_objc_class(self_obj)
            {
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
            AV_OUTPUTS.lock().insert(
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
                .get(&self_u)
                .map(|o| o.track_ptr)
                .unwrap_or(0);
            Some(t as *mut c_void)
        }
        "outputSettings" if is_av_output(self_u) => {
            let s = AV_OUTPUTS
                .lock()
                .get(&self_u)
                .map(|o| o.settings_ptr)
                .unwrap_or(0);
            Some(s as *mut c_void)
        }
        "alwaysCopiesSampleData" if is_av_output(self_u) => {
            let v = AV_OUTPUTS
                .lock()
                .get(&self_u)
                .is_some_and(|o| o.always_copies);
            Some(usize::from(v) as *mut c_void)
        }
        "setAlwaysCopiesSampleData:" if is_av_output(self_u) => {
            if let Some(o) = AV_OUTPUTS.lock().get_mut(&self_u) {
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
                AV_IMAGE_GENS.lock().insert(img_gen as usize, a1 as usize);
            }
            Some(img_gen)
        }
        "initWithAsset:" if is_image_generator_receiver(self_obj) => {
            if !a1.is_null() {
                AV_IMAGE_GENS.lock().insert(self_u, a1 as usize);
            }
            Some(self_obj)
        }
        "setAppliesPreferredTrackTransform:" if AV_IMAGE_GENS.with(|m| m.contains_key(&self_u)) => {
            Some(core::ptr::null_mut())
        }
        "copyCGImageAtTime:actualTime:error:" => {
            let asset_ptr = AV_IMAGE_GENS.lock().get(&self_u).copied();
            if let Some(ap) = asset_ptr {
                ensure_asset_loaded(ap);
            }
            let path = asset_ptr.and_then(|ap| AV_ASSETS.lock().get(&ap).map(|a| a.path.clone()));
            if let Some(path) = path {
                Some(host_bridges::decode_video_frame_to_cgimage(&path, 0.0, 320, 180))
            } else {
                Some(core::ptr::null_mut())
            }
        }

        // AVPlayerItem
        "playerItemWithURL:" => {
            let asset = alloc_class_or_nsobject(c"AVURLAsset");
            populate_asset_from_url(asset, a1);
            let item = alloc_class_or_nsobject(c"AVPlayerItem");
            AV_PLAYER_ITEMS.lock().insert(
                item as usize,
                AvPlayerItemRecord {
                    asset_ptr: asset as usize,
                    outputs: Vec::new(),
                },
            );
            Some(item)
        }
        "playerItemWithAsset:" | "initWithAsset:" => {
            let item = if sname == "initWithAsset:" && !crate::objc::is_objc_class(self_obj) {
                self_obj
            } else {
                alloc_class_or_nsobject(c"AVPlayerItem")
            };
            if !a1.is_null() {
                ensure_asset_loaded(a1 as usize);
            }
            AV_PLAYER_ITEMS.lock().insert(
                item as usize,
                AvPlayerItemRecord {
                    asset_ptr: a1 as usize,
                    outputs: Vec::new(),
                },
            );
            Some(item)
        }
        "asset" if AV_PLAYER_ITEMS.with(|m| m.contains_key(&self_u)) => {
            let ap = AV_PLAYER_ITEMS
                .lock()
                .get(&self_u)
                .map(|it| it.asset_ptr)
                .unwrap_or(0);
            Some(ap as *mut c_void)
        }
        "status" if AV_PLAYER_ITEMS.with(|m| m.contains_key(&self_u)) => {
            Some(1usize as *mut c_void) // AVPlayerItemStatusReadyToPlay
        }
        "addOutput:" if AV_PLAYER_ITEMS.with(|m| m.contains_key(&self_u)) => {
            let out_u = a1 as usize;
            if out_u != 0 {
                if let Some(it) = AV_PLAYER_ITEMS.lock().get_mut(&self_u) {
                    if !it.outputs.contains(&out_u) {
                        it.outputs.push(out_u);
                    }
                }
                if let Some(vo) = AV_VIDEO_OUTPUTS.lock().get_mut(&out_u) {
                    vo.item_ptr = self_u;
                }
            }
            Some(core::ptr::null_mut())
        }
        "removeOutput:" if AV_PLAYER_ITEMS.with(|m| m.contains_key(&self_u)) => {
            let out_u = a1 as usize;
            if let Some(it) = AV_PLAYER_ITEMS.lock().get_mut(&self_u) {
                it.outputs.retain(|&o| o != out_u);
            }
            if let Some(vo) = AV_VIDEO_OUTPUTS.lock().get_mut(&out_u) {
                if vo.item_ptr == self_u {
                    vo.item_ptr = 0;
                }
            }
            AV_VIDEO_DECODERS.lock().remove(&out_u);
            Some(core::ptr::null_mut())
        }
        "canPlayReverse" | "canStepForward" | "canPlayFastForward"
            if AV_PLAYER_ITEMS.with(|m| m.contains_key(&self_u)) =>
        {
            Some(1usize as *mut c_void)
        }

        // AVPlayer
        "playerWithURL:" | "playerWithPlayerItem:" => {
            let player = alloc_class_or_nsobject(c"AVPlayer");
            let item_ptr = if sname == "playerWithURL:" && !a1.is_null() {
                let asset = alloc_class_or_nsobject(c"AVURLAsset");
                populate_asset_from_url(asset, a1);
                let item = alloc_class_or_nsobject(c"AVPlayerItem");
                AV_PLAYER_ITEMS.lock().insert(
                    item as usize,
                    AvPlayerItemRecord {
                        asset_ptr: asset as usize,
                        outputs: Vec::new(),
                    },
                );
                item as usize
            } else {
                a1 as usize
            };
            AV_PLAYERS.lock().insert(
                player as usize,
                AvPlayerRecord {
                    item_ptr,
                    rate: 0.0,
                    base_time_secs: 0.0,
                    anchor: Instant::now(),
                    muted: false,
                },
            );
            Some(player)
        }
        "currentItem" if AV_PLAYERS.with(|m| m.contains_key(&self_u)) => {
            let item = AV_PLAYERS
                .lock()
                .get(&self_u)
                .map(|p| p.item_ptr)
                .unwrap_or(0);
            Some(item as *mut c_void)
        }
        "status" if AV_PLAYERS.with(|m| m.contains_key(&self_u)) => {
            Some(1usize as *mut c_void) // AVPlayerStatusReadyToPlay
        }
        "play" if AV_PLAYERS.with(|m| m.contains_key(&self_u)) => {
            if let Some(p) = AV_PLAYERS.lock().get_mut(&self_u) {
                p.base_time_secs = player_current_secs(p);
                p.anchor = Instant::now();
                p.rate = 1.0;
            }
            Some(core::ptr::null_mut())
        }
        "pause" if AV_PLAYERS.with(|m| m.contains_key(&self_u)) => {
            if let Some(p) = AV_PLAYERS.lock().get_mut(&self_u) {
                p.base_time_secs = player_current_secs(p);
                p.anchor = Instant::now();
                p.rate = 0.0;
            }
            Some(core::ptr::null_mut())
        }
        "setActionAtItemEnd:" | "cancelPendingPrerolls"
            if AV_PLAYERS.with(|m| m.contains_key(&self_u)) =>
        {
            Some(core::ptr::null_mut())
        }
        "setMuted:" if AV_PLAYERS.with(|m| m.contains_key(&self_u)) => {
            if let Some(p) = AV_PLAYERS.lock().get_mut(&self_u) {
                p.muted = (a1 as usize & 0xff) != 0;
            }
            Some(core::ptr::null_mut())
        }

        // AVPlayerItemVideoOutput
        "initWithPixelBufferAttributes:" => {
            let w = read_dict_u32(a1 as *const c_void, "Width").unwrap_or(0);
            let h = read_dict_u32(a1 as *const c_void, "Height").unwrap_or(0);
            if super::corevideo::trace_cv_upload_enabled() {
                let fmt = read_dict_u32(a1 as *const c_void, "PixelFormatType").unwrap_or(0);
                let fourcc_bytes = fmt.to_be_bytes();
                let fourcc = std::str::from_utf8(&fourcc_bytes).unwrap_or("????");
                eprintln!(
                    "[macrun-cv-upload] initWithPixelBufferAttributes w={w} h={h} fmt=0x{fmt:08x} ({fourcc})"
                );
            }
            AV_VIDEO_OUTPUTS.lock().insert(
                self_u,
                AvVideoOutputRecord {
                    width: w,
                    height: h,
                    item_ptr: 0,
                    last_frame_key: None,
                    explicit_seek: false,
                },
            );
            Some(self_obj)
        }
        "setSuppressesPlayerRendering:" if AV_VIDEO_OUTPUTS.with(|m| m.contains_key(&self_u)) => {
            Some(core::ptr::null_mut())
        }
        _ => None,
    }
}

fn copy_next_sample_buffer_for_output(output_ptr: usize) -> *mut c_void {
    let mut guard = AV_OUTPUTS.lock();
    let Some(o) = guard.get_mut(&output_ptr) else {
        return core::ptr::null_mut();
    };
    if !o.started {
        o.started = true;
        if o.is_audio && o.audio_pcm.is_empty() {
            o.audio_pcm = host_bridges::decode_audio_pcm_f32(
                &o.path,
                o.sample_rate,
                o.channels,
                o.start_secs,
                None,
            )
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
        let non_interleaved =
            read_dict_bool(o.settings_ptr as *const c_void, "AVLinearPCMIsNonInterleaved")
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
        let pts_secs =
            o.start_secs + (o.audio_cursor_frame as f64) / (o.sample_rate.max(1) as f64);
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
        if rc == 0 {
            sbuf
        } else {
            core::ptr::null_mut()
        }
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
        if rc == 0 {
            sbuf
        } else {
            core::ptr::null_mut()
        }
    }
}

/// Optional duration override for `AVURLAsset` / `AVAssetTrack` used by `objc_msg_send_fpret`.
pub fn asset_duration_secs(obj: usize) -> Option<f64> {
    AV_ASSETS.lock().get(&obj).map(|a| a.duration_secs)
}

pub fn is_player_playing(player: usize) -> Option<bool> {
    AV_PLAYERS.lock().get(&player).map(|p| p.rate != 0.0)
}

pub fn cleanup_objc_object(obj: usize) {
    if let Some(asset) = AV_ASSETS.lock().remove(&obj) {
        release_asset_temp_file(asset.temp_key, asset.temp_file);
    }
    AV_LOADERS.lock().remove(&obj);
    AV_LOADING_REQS.lock().remove(&obj);
    AV_CONTENT_INFOS.lock().remove(&obj);
    AV_DATA_REQS.lock().remove(&obj);
    AV_TRACKS.lock().remove(&obj);
    AV_READERS.lock().remove(&obj);
    AV_OUTPUTS.lock().remove(&obj);
    AV_IMAGE_GENS.lock().remove(&obj);
    AV_PLAYER_ITEMS.lock().remove(&obj);
    AV_PLAYERS.lock().remove(&obj);
    AV_VIDEO_OUTPUTS.lock().remove(&obj);
    AV_VIDEO_DECODERS.lock().remove(&obj);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::objc::{objc_msg_send, objc_msg_send_stret, sel_register_name};

    #[test]
    fn avurlasset_and_reader_probe_and_decode_generated_wav() {
        let wav_path = std::env::temp_dir().join("macrun_avfoundation_test.wav");
        let _ = std::fs::remove_file(&wav_path);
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
        let out_cls =
            crate::objc::objc_look_up_class(c"AVAssetReaderTrackOutput".as_ptr()) as *mut c_void;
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

    #[test]
    fn resource_loader_and_video_output_decode_generated_mp4_and_init_with_utf8() {
        let f0: extern "C" fn(*mut c_void, *const c_char) -> *mut c_void =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        let f1: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> *mut c_void =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        let f2: extern "C" fn(*mut c_void, *const c_char, *mut c_void, *mut c_void) -> *mut c_void =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };

        // 1. -[NSString initWithUTF8String:]
        let nsstr_raw = crate::objc::objc_alloc((&raw const crate::objc::OBJC_CLASS_NSSTRING) as *mut c_void);
        let nsstr = f1(
            nsstr_raw,
            sel_register_name(c"initWithUTF8String:".as_ptr()),
            c"hello-avf".as_ptr() as *mut c_void,
        );
        assert_eq!(cf::read_cf_string(nsstr).as_deref(), Some("hello-avf"));

        // 2. Generate a tiny 0.5s 320x180 H.264 MP4
        let mp4_path = std::env::temp_dir().join(format!("macrun_avf_rl_test_{}.mp4", std::process::id()));
        let _ = std::fs::remove_file(&mp4_path);
        let ok = std::process::Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc=size=320x180:rate=25",
                "-t",
                "0.5",
                "-c:v",
                "libx264",
                "-pix_fmt",
                "yuv420p",
                mp4_path.to_str().unwrap(),
            ])
            .status()
            .is_ok_and(|s| s.success());
        if !ok {
            return;
        }
        static MP4_BYTES: std::sync::Mutex<Vec<u8>> = std::sync::Mutex::new(Vec::new());
        *MP4_BYTES.lock().unwrap() = std::fs::read(&mp4_path).unwrap();

        extern "C" fn mock_should_wait(
            _self: *mut c_void,
            _sel: *const c_char,
            _loader: *mut c_void,
            req: *mut c_void,
        ) -> u8 {
            let f0: extern "C" fn(*mut c_void, *const c_char) -> *mut c_void =
                unsafe { core::mem::transmute(objc_msg_send as *const ()) };
            let f1: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> *mut c_void =
                unsafe { core::mem::transmute(objc_msg_send as *const ()) };
            let bytes = MP4_BYTES.lock().unwrap();
            let ci = f0(req, sel_register_name(c"contentInformationRequest".as_ptr()));
            if !ci.is_null() {
                let uti = cf::create_cf_string_from_str("public.mpeg-4");
                f1(ci, sel_register_name(c"setContentType:".as_ptr()), uti);
                f1(
                    ci,
                    sel_register_name(c"setContentLength:".as_ptr()),
                    bytes.len() as *mut c_void,
                );
                f1(
                    ci,
                    sel_register_name(c"setByteRangeAccessSupported:".as_ptr()),
                    1usize as *mut c_void,
                );
            }
            let dr = f0(req, sel_register_name(c"dataRequest".as_ptr()));
            if !dr.is_null() {
                let off = f0(dr, sel_register_name(c"requestedOffset".as_ptr())) as usize;
                let len = f0(dr, sel_register_name(c"requestedLength".as_ptr())) as usize;
                if off < bytes.len() {
                    let end = off.saturating_add(len).min(bytes.len());
                    let data = cf::cf_data_create(
                        core::ptr::null(),
                        bytes[off..end].as_ptr(),
                        (end - off) as isize,
                    );
                    f1(dr, sel_register_name(c"respondWithData:".as_ptr()), data);
                    cf::cf_release(data);
                }
            }
            f0(req, sel_register_name(c"finishLoading".as_ptr()));
            1
        }

        let del_cls = crate::objc::objc_allocate_class_pair(
            &raw const crate::objc::OBJC_CLASS_NSOBJECT,
            c"MockAvfResourceLoaderDelegate".as_ptr(),
            0,
        );
        crate::objc::objc_class_add_method(
            del_cls,
            sel_register_name(c"resourceLoader:shouldWaitForLoadingOfRequestedResource:".as_ptr()),
            mock_should_wait as *const () as *const c_void,
            c"B@:@@".as_ptr(),
        );
        crate::objc::objc_register_class_pair(del_cls);
        let delegate = crate::objc::objc_alloc(del_cls);

        let nsurl_cls = (&raw const crate::objc::OBJC_CLASS_NSURL) as *mut c_void;
        let stream_url = f1(
            nsurl_cls,
            sel_register_name(c"URLWithString:".as_ptr()),
            cf::create_cf_string_from_str("stream://localhost/"),
        );
        let av_cls = crate::objc::objc_look_up_class(c"AVURLAsset".as_ptr()) as *mut c_void;
        let asset = f1(av_cls, sel_register_name(c"assetWithURL:".as_ptr()), stream_url);
        let loader = f0(asset, sel_register_name(c"resourceLoader".as_ptr()));
        assert!(!loader.is_null());
        f2(
            loader,
            sel_register_name(c"setDelegate:queue:".as_ptr()),
            delegate,
            core::ptr::null_mut(),
        );

        let vide = cf::create_cf_string_from_str("vide");
        let vtracks = f1(asset, sel_register_name(c"tracksWithMediaType:".as_ptr()), vide);
        assert_eq!(cf::cf_array_get_count(vtracks), 1);
        assert_eq!(f0(asset, sel_register_name(c"isPlayable".as_ptr())) as usize, 1);
        assert_eq!(f0(asset, sel_register_name(c"isReadable".as_ptr())) as usize, 1);

        // Verify -[AVURLAsset duration] through objc_msg_send_stret_abi (must NOT collide with CAAnimation.duration)
        let mut dur_cm = CMTime { value: -1, timescale: 0, flags: 0, epoch: 0 };
        let zero_rect = darwin_gui::coregraphics::CGRect::default();
        crate::objc::objc_msg_send_stret_abi(
            (&raw mut dur_cm) as *mut c_void,
            asset,
            sel_register_name(c"duration".as_ptr()),
            0,
            0,
            0,
            0.0,
            0.0,
            0.0,
            0.0,
            zero_rect,
        );
        let dur_secs = cmtime_to_secs(dur_cm).expect("valid duration CMTime");
        assert!(
            (0.3..=0.7).contains(&dur_secs),
            "expected ~0.5s duration via stret_abi, got {dur_secs} ({dur_cm:?})"
        );

        let trk = cf::cf_array_get_value_at_index(vtracks, 0) as *mut c_void;
        let fds = f0(trk, sel_register_name(c"formatDescriptions".as_ptr()));
        assert_eq!(cf::cf_array_get_count(fds), 1);
        let fd = cf::cf_array_get_value_at_index(fds, 0);
        assert_eq!(
            media::cm_format_description_get_media_type(fd),
            u32::from_be_bytes(*b"vide")
        );
        assert_eq!(
            media::cm_format_description_get_media_subtype(fd),
            u32::from_be_bytes(*b"avc1")
        );

        // Verify -[NSMutableData dataWithLength:] and -[NSMutableData setLength:]
        let mdata_cls = crate::objc::objc_look_up_class(c"NSMutableData".as_ptr()) as *mut c_void;
        let mdata = f1(
            mdata_cls,
            sel_register_name(c"dataWithLength:".as_ptr()),
            16usize as *mut c_void,
        );
        assert!(!mdata.is_null());
        assert_eq!(cf::cf_data_get_length(mdata), 16);
        f1(
            mdata,
            sel_register_name(c"setLength:".as_ptr()),
            32usize as *mut c_void,
        );
        assert_eq!(cf::cf_data_get_length(mdata), 32);
        cf::cf_release(mdata);

        let get_size: extern "C" fn(*mut c_void, *const c_char) -> CGSize =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        let sz = get_size(trk, sel_register_name(c"naturalSize".as_ptr()));
        assert_eq!((sz.width as u32, sz.height as u32), (320, 180));

        let mut xform = [0.0f64; 6];
        objc_msg_send_stret(
            xform.as_mut_ptr() as *mut c_void,
            trk,
            sel_register_name(c"preferredTransform".as_ptr()),
            0,
            0,
            0,
            zero_rect,
        );
        assert_eq!(xform, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

        // Player item, player rate/seek, and video output copyPixelBuffer
        let item = f1(
            (&raw const crate::objc::OBJC_CLASS_NSOBJECT) as *mut c_void,
            sel_register_name(c"playerItemWithAsset:".as_ptr()),
            asset,
        );
        let player = f1(
            (&raw const crate::objc::OBJC_CLASS_NSOBJECT) as *mut c_void,
            sel_register_name(c"playerWithPlayerItem:".as_ptr()),
            item,
        );
        let set_rate: extern "C" fn(*mut c_void, *const c_char, f32) =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        let get_rate: extern "C" fn(*mut c_void, *const c_char) -> f32 =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        set_rate(player, sel_register_name(c"setRate:".as_ptr()), 1.0);
        assert!((get_rate(player, sel_register_name(c"rate".as_ptr())) - 1.0).abs() < 1e-6);
        assert_eq!(is_player_playing(player as usize), Some(true));

        let seek_fn: extern "C" fn(*mut c_void, *const c_char, CMTime) =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        let t_target = cm_time_make_with_seconds(0.1, 600);
        seek_fn(player, sel_register_name(c"seekToTime:".as_ptr()), t_target);

        let seek_tol_fn: extern "C" fn(*mut c_void, *const c_char, CMTime, CMTime, CMTime) =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        let zero_t = cm_time_make_with_seconds(0.0, 600);
        seek_tol_fn(
            player,
            sel_register_name(c"seekToTime:toleranceBefore:toleranceAfter:".as_ptr()),
            t_target,
            zero_t,
            zero_t,
        );
        let cur_secs = av_player_current_cmtime(player as usize)
            .and_then(cmtime_to_secs)
            .expect("player currentTime after seek");
        assert!(cur_secs >= 0.09, "expected currentTime >= 0.09, got {cur_secs}");

        let vo_raw = crate::objc::objc_alloc((&raw const crate::objc::OBJC_CLASS_NSOBJECT) as *mut c_void);
        let vo = f1(
            vo_raw,
            sel_register_name(c"initWithPixelBufferAttributes:".as_ptr()),
            core::ptr::null_mut(),
        );
        f1(item, sel_register_name(c"addOutput:".as_ptr()), vo);

        let has_new: extern "C" fn(*mut c_void, *const c_char, CMTime) -> u8 =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        assert_eq!(
            has_new(
                vo,
                sel_register_name(c"hasNewPixelBufferForItemTime:".as_ptr()),
                t_target
            ),
            1
        );

        let copy_pb: extern "C" fn(*mut c_void, *const c_char, *mut CMTime, CMTime) -> *mut c_void =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        let wait_copy_pb = |time: CMTime, out_t: *mut CMTime| -> *mut c_void {
            for _ in 0..100 {
                let p = copy_pb(
                    vo,
                    sel_register_name(c"copyPixelBufferForItemTime:itemTimeForDisplay:".as_ptr()),
                    out_t,
                    time,
                );
                if !p.is_null() {
                    return p;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            core::ptr::null_mut()
        };
        let mut display_time = CMTime { value: 0, timescale: 0, flags: 0, epoch: 0 };
        let pb = wait_copy_pb(t_target, &raw mut display_time);
        assert!(!pb.is_null(), "expected decoded CVPixelBuffer from resourceLoader mp4");
        assert_eq!(media::cv_pixel_buffer_get_width(pb), 320);
        assert_eq!(media::cv_pixel_buffer_get_height(pb), 180);
        cf::cf_release(pb);

        assert_eq!(
            has_new(
                vo,
                sel_register_name(c"hasNewPixelBufferForItemTime:".as_ptr()),
                t_target
            ),
            0,
            "expected hasNewPixelBufferForItemTime: == 0 immediately after copying same frame"
        );
        seek_tol_fn(
            player,
            sel_register_name(c"seekToTime:toleranceBefore:toleranceAfter:".as_ptr()),
            t_target,
            zero_t,
            zero_t,
        );
        let mut got_new_after_seek = false;
        for _ in 0..100 {
            if has_new(
                vo,
                sel_register_name(c"hasNewPixelBufferForItemTime:".as_ptr()),
                t_target,
            ) == 1
            {
                got_new_after_seek = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(
            got_new_after_seek,
            "expected hasNewPixelBufferForItemTime: == 1 after seek"
        );

        // Decode 3 sequential frames via streaming decoder + backward seek + release via cv_pixel_buffer_release
        for t_s in [0.04, 0.08, 0.12] {
            let t_seq = cm_time_make_with_seconds(t_s, 600);
            let pb_seq = wait_copy_pb(t_seq, &raw mut display_time);
            assert!(!pb_seq.is_null(), "expected sequential CVPixelBuffer at {t_s}s");
            assert_eq!(media::cv_pixel_buffer_get_width(pb_seq), 320);
            assert_eq!(media::cv_pixel_buffer_get_height(pb_seq), 180);
            media::cv_pixel_buffer_release(pb_seq);
        }
        let pb_back = wait_copy_pb(cm_time_make_with_seconds(0.0, 600), &raw mut display_time);
        assert!(!pb_back.is_null(), "expected backward-seek CVPixelBuffer at 0.0s");
        media::cv_pixel_buffer_release(pb_back);
        assert!(AV_VIDEO_DECODERS.lock().contains_key(&(vo as usize)));
        cleanup_objc_object(vo as usize);
        assert!(
            !AV_VIDEO_DECODERS.lock().contains_key(&(vo as usize)),
            "cleanup_objc_object should remove streaming video decoder"
        );

        // Verify resourceLoader deduplicates temp files across assets and refcounts cleanup
        let asset2 = f1(av_cls, sel_register_name(c"assetWithURL:".as_ptr()), stream_url);
        let loader2 = f0(asset2, sel_register_name(c"resourceLoader".as_ptr()));
        f2(
            loader2,
            sel_register_name(c"setDelegate:queue:".as_ptr()),
            delegate,
            core::ptr::null_mut(),
        );
        let vtracks2 = f1(asset2, sel_register_name(c"tracksWithMediaType:".as_ptr()), vide);
        assert_eq!(cf::cf_array_get_count(vtracks2), 1);

        let tmp_file = AV_ASSETS
            .lock()
            .get(&(asset as usize))
            .and_then(|a| a.temp_file.clone())
            .expect("resourceLoader should have created a temp file");
        let tmp_file2 = AV_ASSETS
            .lock()
            .get(&(asset2 as usize))
            .and_then(|a| a.temp_file.clone())
            .expect("second asset should share temp file");
        assert_eq!(tmp_file, tmp_file2, "expected deduplicated temp file path");
        assert!(tmp_file.exists());
        cleanup_objc_object(asset as usize);
        assert!(
            tmp_file.exists(),
            "shared temp file must remain alive while asset2 holds a ref"
        );
        cleanup_objc_object(asset2 as usize);
        assert!(
            !tmp_file.exists(),
            "cleanup_objc_object on last asset should remove temp file"
        );
        let _ = std::fs::remove_file(&mp4_path);
    }

    #[test]
    fn video_frame_index_clamps_end_of_clip_to_last_frame() {
        assert_eq!(video_frame_index_and_total(0.0, 30.0, 3.0, None, false), (0.0, 0, Some(90)));
        assert_eq!(video_frame_index_and_total(2.99, 30.0, 3.0, None, false), (2.99, 89, Some(90)));
        assert_eq!(video_frame_index_and_total(3.0, 30.0, 3.0, None, false), (3.0, 89, Some(90)));
        assert_eq!(video_frame_index_and_total(3.5, 30.0, 3.0, None, false), (3.0, 89, Some(90)));
        assert_eq!(video_frame_index_and_total(-0.5, 30.0, 3.0, None, false), (0.0, 0, Some(90)));
        assert_eq!(video_frame_index_and_total(1.0, 30.0, 0.0, None, false), (1.0, 30, None));
        // Audio-padded MP4: prefer exact nb_frames over duration * fps when close.
        assert_eq!(video_frame_index_and_total(0.0, 30.0, 4.3, Some(120), false), (0.0, 0, Some(120)));
        // VFR clip falls back to duration * fps.
        assert_eq!(video_frame_index_and_total(0.0, 24.0, 4.0, Some(80), true), (0.0, 0, Some(96)));
    }
}
