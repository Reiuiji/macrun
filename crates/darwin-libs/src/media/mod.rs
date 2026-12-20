//! `CoreMedia`, `CoreVideo`, and `VideoToolbox` native ABI thunks.

use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_void};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use darwin_gui::coregraphics::{
    CGPoint, CGRect, CGSize, io_surface_get_base_addr, io_surface_get_bpr, io_surface_get_height,
    io_surface_get_pixel_format, io_surface_get_width,
};

use crate::cf;

const K_CM_BLOCK_BUFFER_MAGIC: u64 = 0x434d_424c_4b42_5546; // CMBLKBUF
const K_CM_FORMAT_DESC_MAGIC: u64 = 0x434d_464d_5444_4553; // CMFMTDES
const K_CM_SAMPLE_BUFFER_MAGIC: u64 = 0x434d_534d_5042_5546; // CMSMPBUF
const K_CV_PIXEL_BUFFER_MAGIC: u64 = 0x4356_5058_4255_465f; // CVPXBUF_
const K_CV_PIXEL_POOL_MAGIC: u64 = 0x4356_5058_504f_4f4c; // CVPXPOOL
const K_CV_GL_TEXTURE_CACHE_MAGIC: u64 = 0x4356_474c_4341_4348; // CVGLCACH
const K_CV_GL_TEXTURE_MAGIC: u64 = 0x4356_474c_5445_585f; // CVGLTEX_
const K_VT_SESSION_MAGIC: u64 = 0x5654_5345_5353_494f; // VTSESSIO

pub const CV_PIXEL_BUFFER_TYPE_ID: u64 = 101;
const CM_BLOCK_BUFFER_TYPE_ID: u64 = 103;
const CM_FORMAT_DESC_TYPE_ID: u64 = 104;
const CM_SAMPLE_BUFFER_TYPE_ID: u64 = 105;
const CV_PIXEL_POOL_TYPE_ID: u64 = 106;
const VT_SESSION_TYPE_ID: u64 = 107;
const CV_GL_TEXTURE_CACHE_TYPE_ID: u64 = 108;
const CV_GL_TEXTURE_TYPE_ID: u64 = 109;

const K_VT_PROPERTY_NOT_SUPPORTED_ERR: c_int = -12900;
const K_VT_COULD_NOT_FIND_VIDEO_DECODER_ERR: c_int = -12906;
const K_VT_COULD_NOT_FIND_VIDEO_ENCODER_ERR: c_int = -12908;

#[repr(C)]
struct MediaObjHeader {
    magic: u64,
    refcount: AtomicUsize,
}

#[inline]
fn is_valid_heap_ptr(ptr: *const c_void) -> bool {
    let addr = ptr as usize;
    addr >= 0x10000 && addr < 0x0000_7fff_ffff_ffff && (addr & 7) == 0
}

#[inline]
fn is_media_magic(m: u64) -> bool {
    matches!(
        m,
        K_CM_BLOCK_BUFFER_MAGIC
            | K_CM_FORMAT_DESC_MAGIC
            | K_CM_SAMPLE_BUFFER_MAGIC
            | K_CV_PIXEL_BUFFER_MAGIC
            | K_CV_PIXEL_POOL_MAGIC
            | K_CV_GL_TEXTURE_CACHE_MAGIC
            | K_CV_GL_TEXTURE_MAGIC
            | K_VT_SESSION_MAGIC
    )
}

pub(crate) fn try_cf_retain(ptr: *mut c_void) -> bool {
    if !is_valid_heap_ptr(ptr) {
        return false;
    }
    let hdr = unsafe { &*(ptr as *const MediaObjHeader) };
    if !is_media_magic(hdr.magic) {
        return false;
    }
    hdr.refcount.fetch_add(1, Ordering::Relaxed);
    true
}

pub(crate) fn try_cf_release(ptr: *mut c_void) -> bool {
    if !is_valid_heap_ptr(ptr) {
        return false;
    }
    let hdr = unsafe { &*(ptr as *const MediaObjHeader) };
    if !is_media_magic(hdr.magic) {
        return false;
    }
    let magic = hdr.magic;
    if hdr
        .refcount
        .try_update(Ordering::AcqRel, Ordering::Acquire, |cur| cur.checked_sub(1))
        == Ok(1)
    {
        unsafe {
            core::ptr::write_volatile(&raw mut (*(ptr as *mut MediaObjHeader)).magic, 0);
            match magic {
                K_CM_BLOCK_BUFFER_MAGIC => drop(Box::from_raw(ptr as *mut CmBlockBufferObj)),
                K_CM_FORMAT_DESC_MAGIC => drop(Box::from_raw(ptr as *mut CmFormatDescObj)),
                K_CM_SAMPLE_BUFFER_MAGIC => {
                    let sb = Box::from_raw(ptr as *mut CmSampleBufferObj);
                    if !sb.data_buffer.is_null() {
                        cf::cf_release(sb.data_buffer);
                    }
                    if !sb.image_buffer.is_null() {
                        cf::cf_release(sb.image_buffer);
                    }
                    if !sb.format_desc.is_null() {
                        cf::cf_release(sb.format_desc);
                    }
                    if !sb.attachments_array.is_null() {
                        cf::cf_release(sb.attachments_array);
                    }
                }
                K_CV_PIXEL_BUFFER_MAGIC => {
                    let mut pb = Box::from_raw(ptr as *mut CvPixelBufferObj);
                    if !pb.io_surface.is_null() {
                        cf::cf_release(pb.io_surface);
                    }
                    let pixels = core::mem::take(&mut pb.pixels);
                    corevideo::recycle_pixel_vec(pixels);
                }
                K_CV_PIXEL_POOL_MAGIC => drop(Box::from_raw(ptr as *mut CvPixelBufferPoolObj)),
                K_CV_GL_TEXTURE_CACHE_MAGIC => {
                    let cache = Box::from_raw(ptr as *mut CvOpenGLTextureCacheObj);
                    if let Ok(mut pool) = cache.recycled_textures.lock() {
                        for (tex_name, _, _, _) in pool.drain(..) {
                            delete_gl_texture_if_current(tex_name);
                        }
                    }
                    if let Ok(mut pbo) = cache.pbo_state.lock() {
                        corevideo::delete_gl_buffers_if_current(&pbo.pbos);
                        pbo.pbos.fill(0);
                        pbo.sizes.fill(0);
                        pbo.mapped_addr.fill(0);
                        pbo.persistent.fill(false);
                    }
                    if let Ok(mut nv12) = cache.nv12_gpu.lock() {
                        corevideo::destroy_nv12_gpu_if_current(&mut nv12);
                    }
                }
                K_CV_GL_TEXTURE_MAGIC => {
                    let tex = Box::from_raw(ptr as *mut CvOpenGLTextureObj);
                    if tex.gl_owned && tex.tex_name != 0 {
                        corevideo::recycle_or_delete_gl_texture(
                            tex.cache,
                            tex.tex_name,
                            tex.width,
                            tex.height,
                            tex.internal_fmt,
                        );
                    }
                    if !tex.source_image.is_null() {
                        cf::cf_release(tex.source_image);
                    }
                    if !tex.cache.is_null() {
                        cf::cf_release(tex.cache);
                    }
                }
                K_VT_SESSION_MAGIC => drop(Box::from_raw(ptr as *mut VtSessionObj)),
                _ => {}
            }
        }
    }
    true
}

pub(crate) fn try_cf_type_id(ptr: *const c_void) -> Option<u64> {
    if !is_valid_heap_ptr(ptr) {
        return None;
    }
    let hdr = unsafe { &*(ptr as *const MediaObjHeader) };
    match hdr.magic {
        K_CM_BLOCK_BUFFER_MAGIC => Some(CM_BLOCK_BUFFER_TYPE_ID),
        K_CM_FORMAT_DESC_MAGIC => Some(CM_FORMAT_DESC_TYPE_ID),
        K_CM_SAMPLE_BUFFER_MAGIC => Some(CM_SAMPLE_BUFFER_TYPE_ID),
        K_CV_PIXEL_BUFFER_MAGIC => Some(CV_PIXEL_BUFFER_TYPE_ID),
        K_CV_PIXEL_POOL_MAGIC => Some(CV_PIXEL_POOL_TYPE_ID),
        K_CV_GL_TEXTURE_CACHE_MAGIC => Some(CV_GL_TEXTURE_CACHE_TYPE_ID),
        K_CV_GL_TEXTURE_MAGIC => Some(CV_GL_TEXTURE_TYPE_ID),
        K_VT_SESSION_MAGIC => Some(VT_SESSION_TYPE_ID),
        _ => None,
    }
}


pub mod avfoundation;
mod coremedia;
mod corevideo;
pub mod video_player;
mod videotoolbox;

#[cfg(test)]
mod tests;

pub use coremedia::*;
pub use corevideo::*;
pub use videotoolbox::*;

// ============================================================================
// Symbol Registration
// ============================================================================

static K_CM_TIME_POSITIVE_INFINITY: CMTime = CMTime {
    value: 0,
    timescale: 0,
    flags: 0x5, // kCMTimeFlags_Valid | kCMTimeFlags_PositiveInfinity
    epoch: 0,
};

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CMTimeRange {
    pub start: CMTime,
    pub duration: CMTime,
}

fn cm_time_to_secs(t: CMTime) -> f64 {
    if (t.flags & 1) == 0 || t.timescale == 0 {
        0.0
    } else {
        (t.value as f64) / (t.timescale as f64)
    }
}

pub extern "C" fn cm_time_make_with_seconds(seconds: f64, preferred_timescale: i32) -> CMTime {
    let ts = if preferred_timescale <= 0 { 600 } else { preferred_timescale };
    CMTime {
        value: (seconds * (ts as f64)).round() as i64,
        timescale: ts,
        flags: 1,
        epoch: 0,
    }
}

fn gcd_i64(mut a: i64, mut b: i64) -> i64 {
    a = a.abs();
    b = b.abs();
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a.max(1)
}

fn lcm_timescale(a: i32, b: i32) -> i32 {
    if a <= 0 && b <= 0 {
        return 600;
    }
    if a <= 0 {
        return b;
    }
    if b <= 0 {
        return a;
    }
    let g = gcd_i64(a as i64, b as i64);
    let l = (a as i64 / g).saturating_mul(b as i64);
    l.min(i32::MAX as i64) as i32
}

pub extern "C" fn cm_time_add(lhs: CMTime, rhs: CMTime) -> CMTime {
    let ts = lcm_timescale(lhs.timescale, rhs.timescale);
    cm_time_make_with_seconds(cm_time_to_secs(lhs) + cm_time_to_secs(rhs), ts)
}

pub extern "C" fn cm_time_subtract(lhs: CMTime, rhs: CMTime) -> CMTime {
    let ts = lcm_timescale(lhs.timescale, rhs.timescale);
    cm_time_make_with_seconds(cm_time_to_secs(lhs) - cm_time_to_secs(rhs), ts)
}

pub extern "C" fn cm_time_convert_scale(
    time: CMTime,
    new_timescale: i32,
    _method: u32,
) -> CMTime {
    if (time.flags & 1) == 0 || time.timescale == 0 || new_timescale <= 0 {
        return K_CM_TIME_INVALID;
    }
    let val = ((time.value as i128) * (new_timescale as i128)) / (time.timescale as i128);
    CMTime {
        value: val as i64,
        timescale: new_timescale,
        flags: time.flags,
        epoch: time.epoch,
    }
}

pub extern "C" fn cm_time_compare(t1: CMTime, t2: CMTime) -> i32 {
    let a = cm_time_to_secs(t1);
    let b = cm_time_to_secs(t2);
    if a < b { -1 } else if a > b { 1 } else { 0 }
}

pub extern "C" fn cm_time_multiply(t: CMTime, multiplier: i32) -> CMTime {
    CMTime {
        value: t.value.saturating_mul(multiplier as i64),
        timescale: t.timescale,
        flags: t.flags,
        epoch: t.epoch,
    }
}

pub extern "C" fn cm_time_multiply_by_float64(t: CMTime, multiplier: f64) -> CMTime {
    let ts = if t.timescale > 0 { t.timescale } else { 600 };
    cm_time_make_with_seconds(cm_time_to_secs(t) * multiplier, ts)
}

pub extern "C" fn cm_time_range_make(start: CMTime, duration: CMTime) -> CMTimeRange {
    CMTimeRange { start, duration }
}

pub extern "C" fn cm_time_range_get_end(range: CMTimeRange) -> CMTime {
    cm_time_add(range.start, range.duration)
}

pub extern "C" fn cm_time_range_get_intersection(r1: CMTimeRange, r2: CMTimeRange) -> CMTimeRange {
    let s1 = cm_time_to_secs(r1.start);
    let e1 = cm_time_to_secs(cm_time_range_get_end(r1));
    let s2 = cm_time_to_secs(r2.start);
    let e2 = cm_time_to_secs(cm_time_range_get_end(r2));
    let start = if s1 >= s2 { r1.start } else { r2.start };
    let end_secs = e1.min(e2);
    let start_secs = s1.max(s2);
    if end_secs <= start_secs {
        CMTimeRange {
            start: K_CM_TIME_ZERO,
            duration: K_CM_TIME_ZERO,
        }
    } else {
        let ts = lcm_timescale(r1.duration.timescale, r2.duration.timescale);
        CMTimeRange {
            start,
            duration: cm_time_make_with_seconds(end_secs - start_secs, ts),
        }
    }
}

pub extern "C" fn cm_time_range_contains_time(range: CMTimeRange, time: CMTime) -> u8 {
    let s = cm_time_to_secs(range.start);
    let e = cm_time_to_secs(cm_time_range_get_end(range));
    let t = cm_time_to_secs(time);
    if t >= s && t < e { 1 } else { 0 }
}

pub extern "C" fn cm_time_copy_description(_alloc: *const c_void, t: CMTime) -> *mut c_void {
    let s = format!("{{value: {}, timescale: {}}}", t.value, t.timescale);
    crate::cf::create_cf_string_from_str(&s)
}

pub extern "C" fn cm_return_null() -> *mut c_void {
    core::ptr::null_mut()
}

pub extern "C" fn cm_return_zero_isize() -> isize {
    0
}

pub extern "C" fn cm_return_one_u8() -> u8 {
    1
}

pub extern "C" fn cm_sample_buffer_get_duration(sbuf: *const c_void) -> CMTime {
    unsafe { as_sample_buf(sbuf) }
        .map(|s| s.duration)
        .unwrap_or(CMTime { value: 0, timescale: 600, flags: 1, epoch: 0 })
}

pub extern "C" fn cm_sample_buffer_get_num_samples(sbuf: *const c_void) -> isize {
    unsafe { as_sample_buf(sbuf) }
        .map(|s| s.num_samples)
        .unwrap_or(0)
}

pub extern "C" fn cm_audio_format_description_get_stream_basic_description(
    desc: *const c_void,
) -> *const AudioStreamBasicDesc {
    let Some(fd) = (unsafe { as_format_desc(desc) }) else {
        return core::ptr::null();
    };
    match fd.audio_asbd {
        Some(ref asbd) => asbd as *const AudioStreamBasicDesc,
        None => core::ptr::null(),
    }
}

pub extern "C" fn cm_audio_format_description_get_channel_layout(
    desc: *const c_void,
    size_out: *mut usize,
) -> *const AudioChannelLayoutHeader {
    let Some(fd) = (unsafe { as_format_desc(desc) }) else {
        if !size_out.is_null() {
            unsafe { *size_out = 0 };
        }
        return core::ptr::null();
    };
    if fd.audio_asbd.is_none() {
        if !size_out.is_null() {
            unsafe { *size_out = 0 };
        }
        return core::ptr::null();
    }
    if !size_out.is_null() {
        unsafe { *size_out = core::mem::size_of::<AudioChannelLayoutHeader>() };
    }
    &fd.channel_layout as *const AudioChannelLayoutHeader
}

pub extern "C" fn cm_format_description_get_extensions(desc: *const c_void) -> *mut c_void {
    let Some(fd) = (unsafe { as_format_desc(desc) }) else {
        return core::ptr::null_mut();
    };
    let map = fd.extensions.lock().unwrap();
    let keys: Vec<*const c_void> = map.keys().map(|&k| k as *const c_void).collect();
    let vals: Vec<*const c_void> = map.values().map(|&v| v as *const c_void).collect();
    cf::cf_dictionary_create(
        core::ptr::null(),
        keys.as_ptr(),
        vals.as_ptr(),
        keys.len() as isize,
        core::ptr::null(),
        core::ptr::null(),
    )
}

#[repr(C)]
struct AudioBufferC {
    m_number_channels: u32,
    m_data_byte_size: u32,
    m_data: *mut c_void,
}

#[repr(C)]
struct AudioBufferListC {
    m_number_buffers: u32,
    m_buffers: [AudioBufferC; 1],
}

pub extern "C" fn cm_sample_buffer_get_audio_buffer_list(
    sbuf: *const c_void,
    out_size_needed: *mut usize,
    buf_list: *mut c_void,
    buf_list_size: usize,
    _struct_alloc: *const c_void,
    _block_alloc: *const c_void,
    _flags: u32,
    out_block_buf: *mut *mut c_void,
) -> i32 {
    if !out_block_buf.is_null() {
        unsafe { *out_block_buf = core::ptr::null_mut() };
    }
    let Some(sb) = (unsafe { as_sample_buf(sbuf) }) else {
        if !out_size_needed.is_null() {
            unsafe { *out_size_needed = 0 };
        }
        return -12731;
    };
    let bb = sb.data_buffer;
    if bb.is_null() {
        if !out_size_needed.is_null() {
            unsafe { *out_size_needed = 0 };
        }
        return -12731;
    }
    let asbd = unsafe { as_format_desc(sb.format_desc) }.and_then(|fd| fd.audio_asbd);
    let ch = asbd.map(|a| a.channels_per_frame.max(1)).unwrap_or(2);
    let non_interleaved = asbd.is_some_and(|a| (a.format_flags & (1 << 5)) != 0);
    let nbufs = if non_interleaved { ch as usize } else { 1 };
    let needed = 8 + nbufs * core::mem::size_of::<AudioBufferC>();
    if !out_size_needed.is_null() {
        unsafe { *out_size_needed = needed };
    }
    if buf_list.is_null() || buf_list_size < needed {
        return if buf_list.is_null() { 0 } else { -12736 }; // kCMSampleBufferError_BufferHasNoSampleSizes / size query
    }
    let mut ptr_out: *mut c_char = core::ptr::null_mut();
    let mut total_len: usize = 0;
    if cm_block_buffer_get_data_pointer(bb, 0, core::ptr::null_mut(), &raw mut total_len, &raw mut ptr_out) != 0
        || ptr_out.is_null()
    {
        return -12731;
    }
    unsafe {
        let abl = buf_list as *mut AudioBufferListC;
        (*abl).m_number_buffers = nbufs as u32;
        let bufs_ptr = &raw mut (*abl).m_buffers as *mut AudioBufferC;
        if non_interleaved && nbufs > 1 {
            let per_ch = total_len / nbufs;
            for i in 0..nbufs {
                *bufs_ptr.add(i) = AudioBufferC {
                    m_number_channels: 1,
                    m_data_byte_size: per_ch as u32,
                    m_data: (ptr_out as *mut u8).add(i * per_ch) as *mut c_void,
                };
            }
        } else {
            *bufs_ptr = AudioBufferC {
                m_number_channels: ch,
                m_data_byte_size: total_len as u32,
                m_data: ptr_out as *mut c_void,
            };
        }
    }
    if !out_block_buf.is_null() {
        cf::cf_retain(bb);
        unsafe { *out_block_buf = bb };
    }
    0
}

pub extern "C" fn cm_video_format_get_presentation_dims(
    desc: *const c_void,
    _use_par: u8,
    _use_clean: u8,
) -> darwin_gui::coregraphics::CGSize {
    let dims = cm_video_format_description_get_dimensions(desc);
    darwin_gui::coregraphics::CGSize {
        width: dims.width as f64,
        height: dims.height as f64,
    }
}

static CV_METAL_TEXTURES: crate::StateMap<usize, usize> = crate::StateMap::new();

pub extern "C" fn cv_metal_texture_cache_create(
    _alloc: *const c_void,
    _cache_attrs: *const c_void,
    _metal_dev: *const c_void,
    _tex_attrs: *const c_void,
    out_cache: *mut *mut c_void,
) -> i32 {
    if out_cache.is_null() {
        return -6661;
    }
    let ptr = Box::into_raw(Box::new(VtSessionObj {
        magic: K_VT_SESSION_MAGIC,
        refcount: AtomicUsize::new(1),
    })) as *mut c_void;
    unsafe { *out_cache = ptr };
    0
}

pub extern "C" fn cv_metal_texture_cache_create_tex(
    _alloc: *const c_void,
    _cache: *const c_void,
    src_img: *const c_void,
    _tex_attrs: *const c_void,
    _pixel_fmt: usize,
    _w: usize,
    _h: usize,
    _plane: usize,
    out_tex: *mut *mut c_void,
) -> i32 {
    if out_tex.is_null() {
        return -6661;
    }
    let cv_tex = Box::into_raw(Box::new(VtSessionObj {
        magic: K_VT_SESSION_MAGIC,
        refcount: AtomicUsize::new(1),
    })) as *mut c_void;
    let mtl_tex = crate::objc::objc_alloc((&raw const crate::objc::OBJC_CLASS_NSOBJECT) as *mut c_void);
    let _ = src_img;
    CV_METAL_TEXTURES.lock()
        .insert(cv_tex as usize, mtl_tex as usize);
    unsafe { *out_tex = cv_tex };
    0
}

pub extern "C" fn cv_metal_texture_get_texture(cv_tex: *const c_void) -> *mut c_void {
    if cv_tex.is_null() {
        return core::ptr::null_mut();
    }
    CV_METAL_TEXTURES.lock().get(&(cv_tex as usize)).copied()
        .unwrap_or(0) as *mut c_void
}

pub extern "C" fn cv_metal_texture_cache_flush(_cache: *const c_void, _opts: u64) {}

pub extern "C" fn cv_pixel_buffer_create_with_bytes(
    alloc: *const c_void,
    width: usize,
    height: usize,
    pixel_format_type: u32,
    _base_addr: *mut c_void,
    _bytes_per_row: usize,
    _release_cb: *const c_void,
    _release_refcon: *mut c_void,
    pixel_buffer_attrs: *const c_void,
    out_pb: *mut *mut c_void,
) -> i32 {
    cv_pixel_buffer_create(alloc, width, height, pixel_format_type, pixel_buffer_attrs, out_pb)
}

pub extern "C" fn vt_decompression_decode_with_handler(
    _session: *const c_void,
    sample_buf: *const c_void,
    _decode_flags: u32,
    info_flags_out: *mut u32,
    output_handler: *const c_void,
) -> i32 {
    if !info_flags_out.is_null() {
        unsafe { *info_flags_out = 0 };
    }
    let img_buf = cm_sample_buffer_get_image_buffer(sample_buf);
    if img_buf.is_null() {
        return -12909; // kVTVideoDecoderBadDataErr
    }
    if !output_handler.is_null() && is_valid_heap_ptr(output_handler) {
        let invoke = unsafe { *((output_handler as usize + 16) as *const usize) };
        if invoke != 0 {
            let pts = cm_sample_buffer_get_presentation_time_stamp(sample_buf);
            let dur = cm_sample_buffer_get_duration(sample_buf);
            let f: extern "C" fn(*const c_void, i32, u32, *mut c_void, CMTime, CMTime) =
                unsafe { core::mem::transmute(invoke) };
            f(output_handler, 0, 0, img_buf, pts, dur);
        }
    }
    0
}

pub fn register_symbols(s: &mut HashMap<&'static str, usize>) {
    macro_rules! reg {
        ($name:expr, $ptr:expr) => {
            s.insert($name, $ptr as *const () as usize);
        };
    }

    // CoreMedia
    reg!("_kCMTimeInvalid", &raw const K_CM_TIME_INVALID);
    reg!("_kCMTimeZero", &raw const K_CM_TIME_ZERO);
    reg!("_CMTimeMake", cm_time_make);
    reg!("_CMTimeGetSeconds", cm_time_get_seconds);
    reg!("_CMBlockBufferCreateWithMemoryBlock", cm_block_buffer_create_with_memory_block);
    reg!("_CMBlockBufferCreateContiguous", cm_block_buffer_create_contiguous);
    reg!("_CMBlockBufferAssureBlockMemory", cm_block_buffer_assure_block_memory);
    reg!("_CMBlockBufferGetDataLength", cm_block_buffer_get_data_length);
    reg!("_CMBlockBufferGetDataPointer", cm_block_buffer_get_data_pointer);
    reg!("_CMBlockBufferIsRangeContiguous", cm_block_buffer_is_range_contiguous);
    reg!("_CMBlockBufferReplaceDataBytes", cm_block_buffer_replace_data_bytes);
    reg!("_CMVideoFormatDescriptionCreate", cm_video_format_description_create);
    reg!(
        "_CMVideoFormatDescriptionCreateForImageBuffer",
        cm_video_format_description_create_for_image_buffer
    );
    reg!(
        "_CMVideoFormatDescriptionCreateFromH264ParameterSets",
        cm_video_format_description_create_from_h264_parameter_sets
    );
    reg!(
        "_CMVideoFormatDescriptionCreateFromHEVCParameterSets",
        cm_video_format_description_create_from_hevc_parameter_sets
    );
    reg!(
        "_CMVideoFormatDescriptionGetH264ParameterSetAtIndex",
        cm_video_format_description_get_h264_parameter_set_at_index
    );
    reg!(
        "_CMVideoFormatDescriptionGetDimensions",
        cm_video_format_description_get_dimensions
    );
    reg!(
        "_CMVideoFormatDescriptionGetCleanAperture",
        cm_video_format_description_get_clean_aperture
    );
    reg!(
        "_CMFormatDescriptionGetMediaType",
        cm_format_description_get_media_type
    );
    reg!(
        "_CMFormatDescriptionGetMediaSubType",
        cm_format_description_get_media_subtype
    );
    reg!(
        "_CMFormatDescriptionGetExtension",
        cm_format_description_get_extension
    );
    reg!(
        "_CMCopyDictionaryOfAttachments",
        cm_copy_dictionary_of_attachments
    );
    reg!("_CMSampleBufferCreate", cm_sample_buffer_create);
    reg!("_CMSampleBufferCreateReady", cm_sample_buffer_create_ready);
    reg!(
        "_CMSampleBufferCreateForImageBuffer",
        cm_sample_buffer_create_for_image_buffer
    );
    reg!(
        "_CMSampleBufferGetDataBuffer",
        cm_sample_buffer_get_data_buffer
    );
    reg!(
        "_CMSampleBufferGetImageBuffer",
        cm_sample_buffer_get_image_buffer
    );
    reg!(
        "_CMSampleBufferGetFormatDescription",
        cm_sample_buffer_get_format_description
    );
    reg!(
        "_CMSampleBufferGetPresentationTimeStamp",
        cm_sample_buffer_get_presentation_time_stamp
    );
    reg!(
        "_CMSampleBufferGetSampleAttachmentsArray",
        cm_sample_buffer_get_sample_attachments_array
    );
    reg!("_CMBlockBufferCreateEmpty", cm_block_buffer_create_empty);
    reg!(
        "_CMBlockBufferAppendMemoryBlock",
        cm_block_buffer_append_memory_block
    );
    reg!(
        "_CMBlockBufferCopyDataBytes",
        cm_block_buffer_copy_data_bytes
    );
    reg!(
        "_CMAudioSampleBufferCreateWithPacketDescriptions",
        cm_audio_sample_buffer_create_with_packet_descriptions
    );

    // CoreVideo (CVDisplayLink symbols are registered in darwin_gui::iokit)
    reg!("_CVPixelBufferGetTypeID", cv_pixel_buffer_get_type_id);
    reg!("_CVPixelBufferCreate", cv_pixel_buffer_create);
    reg!(
        "_CVPixelBufferCreateWithIOSurface",
        cv_pixel_buffer_create_with_iosurface
    );
    reg!(
        "_CVPixelBufferCreateWithPlanarBytes",
        cv_pixel_buffer_create_with_planar_bytes
    );
    reg!("_CVPixelBufferGetWidth", cv_pixel_buffer_get_width);
    reg!("_CVPixelBufferGetHeight", cv_pixel_buffer_get_height);
    reg!(
        "_CVPixelBufferGetPixelFormatType",
        cv_pixel_buffer_get_pixel_format_type
    );
    reg!(
        "_CVPixelBufferGetBytesPerRow",
        cv_pixel_buffer_get_bytes_per_row
    );
    reg!(
        "_CVPixelBufferGetBaseAddress",
        cv_pixel_buffer_get_base_address
    );
    reg!("_CVPixelBufferGetDataSize", cv_pixel_buffer_get_data_size);
    reg!(
        "_CVPixelBufferGetIOSurface",
        cv_pixel_buffer_get_iosurface
    );
    reg!("_CVPixelBufferIsPlanar", cv_pixel_buffer_is_planar);
    reg!(
        "_CVPixelBufferGetPlaneCount",
        cv_pixel_buffer_get_plane_count
    );
    reg!(
        "_CVPixelBufferGetWidthOfPlane",
        cv_pixel_buffer_get_width_of_plane
    );
    reg!(
        "_CVPixelBufferGetHeightOfPlane",
        cv_pixel_buffer_get_height_of_plane
    );
    reg!(
        "_CVPixelBufferGetBytesPerRowOfPlane",
        cv_pixel_buffer_get_bytes_per_row_of_plane
    );
    reg!(
        "_CVPixelBufferGetBaseAddressOfPlane",
        cv_pixel_buffer_get_base_address_of_plane
    );
    reg!(
        "_CVPixelBufferLockBaseAddress",
        cv_pixel_buffer_lock_base_address
    );
    reg!(
        "_CVPixelBufferUnlockBaseAddress",
        cv_pixel_buffer_unlock_base_address
    );
    reg!("_CVPixelBufferRetain", cv_pixel_buffer_retain);
    reg!("_CVPixelBufferRelease", cv_pixel_buffer_release);
    reg!("_CVBufferRetain", cv_pixel_buffer_retain);
    reg!("_CVBufferRelease", cv_pixel_buffer_release);
    reg!("_CVPixelBufferPoolRetain", cv_pixel_buffer_retain);
    reg!("_CVOpenGLTextureCacheRetain", cv_pixel_buffer_retain);
    reg!("_CVOpenGLTextureRetain", cv_pixel_buffer_retain);
    reg!(
        "_CVImageBufferGetEncodedSize",
        cv_image_buffer_get_encoded_size
    );
    reg!(
        "_CVImageBufferGetDisplaySize",
        cv_image_buffer_get_display_size
    );
    reg!(
        "_CVImageBufferGetCleanRect",
        cv_image_buffer_get_clean_rect
    );
    reg!("_CVBufferSetAttachment", cv_buffer_set_attachment);
    reg!("_CVBufferGetAttachment", cv_buffer_get_attachment);
    reg!("_CVPixelBufferPoolCreate", cv_pixel_buffer_pool_create);
    reg!(
        "_CVPixelBufferPoolCreatePixelBuffer",
        cv_pixel_buffer_pool_create_pixel_buffer
    );
    reg!(
        "_CVPixelBufferPoolCreatePixelBufferWithAuxAttributes",
        cv_pixel_buffer_pool_create_pixel_buffer_with_aux
    );
    reg!("_CVPixelBufferPoolFlush", cv_pixel_buffer_pool_flush);
    reg!("_CVPixelBufferPoolRelease", cv_pixel_buffer_pool_release);
    reg!("_CVOpenGLTextureCacheCreate", cv_opengl_texture_cache_create);
    reg!(
        "_CVOpenGLTextureCacheCreateTextureFromImage",
        cv_opengl_texture_cache_create_texture_from_image
    );
    reg!("_CVOpenGLTextureCacheFlush", cv_opengl_texture_cache_flush);
    reg!("_CVOpenGLTextureCacheRelease", cv_opengl_texture_cache_release);
    reg!("_CVOpenGLTextureGetName", cv_opengl_texture_get_name);
    reg!("_CVOpenGLTextureGetTarget", cv_opengl_texture_get_target);
    reg!(
        "_CVOpenGLTextureGetCleanTexCoords",
        cv_opengl_texture_get_clean_tex_coords
    );
    reg!("_CVOpenGLTextureIsFlipped", cv_opengl_texture_is_flipped);
    reg!("_CVOpenGLTextureRelease", cv_opengl_texture_release);

    // VideoToolbox
    reg!(
        "_VTIsHardwareDecodeSupported",
        vt_is_hardware_decode_supported
    );
    reg!(
        "_VTRegisterSupplementalVideoDecoderIfAvailable",
        vt_register_supplemental_video_decoder
    );
    reg!(
        "_VTDecompressionSessionCreate",
        vt_decompression_session_create
    );
    reg!("_VTDecompressionSessionDecodeFrame", vt_decompression_session_decode_frame);
    reg!("_VTDecompressionSessionDecodeFrameWithOutputHandler", vt_decompression_decode_with_handler);
    // Additional CoreMedia & CoreVideo
    reg!("_kCMTimePositiveInfinity", &raw const K_CM_TIME_POSITIVE_INFINITY);
    reg!("_CMTimeAdd", cm_time_add);
    reg!("_CMTimeSubtract", cm_time_subtract);
    reg!("_CMTimeConvertScale", cm_time_convert_scale);
    reg!("_CMTimeCompare", cm_time_compare);
    reg!("_CMTimeMakeWithSeconds", cm_time_make_with_seconds);
    reg!("_CMTimeMultiply", cm_time_multiply);
    reg!("_CMTimeMultiplyByFloat64", cm_time_multiply_by_float64);
    reg!("_CMTimeRangeMake", cm_time_range_make);
    reg!("_CMTimeRangeGetEnd", cm_time_range_get_end);
    reg!("_CMTimeRangeGetIntersection", cm_time_range_get_intersection);
    reg!("_CMTimeRangeContainsTime", cm_time_range_contains_time);
    reg!("_CMTimeCopyDescription", cm_time_copy_description);
    reg!("_CMAudioFormatDescriptionGetChannelLayout", cm_audio_format_description_get_channel_layout);
    reg!("_CMAudioFormatDescriptionGetStreamBasicDescription", cm_audio_format_description_get_stream_basic_description);
    reg!("_CMFormatDescriptionGetExtensions", cm_format_description_get_extensions);
    reg!("_CMSampleBufferCallForEachSample", cm_return_zero_isize);
    reg!("_CMSampleBufferGetAudioBufferListWithRetainedBlockBuffer", cm_sample_buffer_get_audio_buffer_list);
    reg!("_CMSampleBufferGetDuration", cm_sample_buffer_get_duration);
    reg!("_CMSampleBufferGetNumSamples", cm_sample_buffer_get_num_samples);
    reg!("_CMSampleBufferIsValid", cm_return_one_u8);
    reg!("_CMVideoFormatDescriptionGetPresentationDimensions", cm_video_format_get_presentation_dims);
    reg!("_CVMetalTextureCacheCreate", cv_metal_texture_cache_create);
    reg!("_CVMetalTextureCacheCreateTextureFromImage", cv_metal_texture_cache_create_tex);
    reg!("_CVMetalTextureCacheFlush", cv_metal_texture_cache_flush);
    reg!("_CVMetalTextureGetTexture", cv_metal_texture_get_texture);
    reg!("_CVPixelBufferCreateWithBytes", cv_pixel_buffer_create_with_bytes);
    reg!(
        "_VTDecompressionSessionWaitForAsynchronousFrames",
        vt_session_ok
    );
    reg!("_VTDecompressionSessionInvalidate", vt_session_noop);
    reg!(
        "_VTCompressionSessionCreate",
        vt_compression_session_create
    );
    reg!(
        "_VTCompressionSessionEncodeFrame",
        vt_compression_session_encode_frame
    );
    reg!(
        "_VTCompressionSessionCompleteFrames",
        vt_compression_session_complete_frames
    );
    reg!("_VTCompressionSessionInvalidate", vt_session_noop);
    reg!(
        "_VTPixelTransferSessionCreate",
        vt_pixel_transfer_session_create
    );
    reg!(
        "_VTPixelTransferSessionTransferImage",
        vt_pixel_transfer_session_transfer_image
    );
    reg!("_VTPixelTransferSessionInvalidate", vt_session_noop);
    reg!("_VTSessionSetProperty", vt_session_ok);
    reg!("_VTSessionCopyProperty", vt_session_copy_property);
    reg!(
        "_VTSessionCopySupportedPropertyDictionary",
        vt_session_copy_supported_property_dict
    );

    const MEDIA_CF_STRING_KEYS: &[(&str, &str)] = &[
        // CoreMedia constants
        ("_kCMFormatDescriptionColorPrimaries_DCI_P3", "DCI_P3"),
        ("_kCMFormatDescriptionColorPrimaries_ITU_R_2020", "ITU_R_2020"),
        ("_kCMFormatDescriptionColorPrimaries_P3_D65", "P3_D65"),
        ("_kCMFormatDescriptionExtension_ContentLightLevelInfo", "ContentLightLevelInfo"),
        ("_kCMFormatDescriptionExtension_Depth", "Depth"),
        ("_kCMFormatDescriptionExtension_FormatName", "FormatName"),
        ("_kCMFormatDescriptionExtension_FullRangeVideo", "FullRangeVideo"),
        (
            "_kCMFormatDescriptionExtension_MasteringDisplayColorVolume",
            "MasteringDisplayColorVolume",
        ),
        (
            "_kCMFormatDescriptionExtension_SampleDescriptionExtensionAtoms",
            "SampleDescriptionExtensionAtoms",
        ),
        ("_kCMFormatDescriptionTransferFunction_ITU_R_2020", "ITU_R_2020"),
        ("_kCMFormatDescriptionTransferFunction_ITU_R_2100_HLG", "ITU_R_2100_HLG"),
        ("_kCMFormatDescriptionTransferFunction_Linear", "Linear"),
        ("_kCMFormatDescriptionTransferFunction_SMPTE_ST_2084_PQ", "SMPTE_ST_2084_PQ"),
        ("_kCMFormatDescriptionTransferFunction_SMPTE_ST_428_1", "SMPTE_ST_428_1"),
        ("_kCMFormatDescriptionTransferFunction_sRGB", "sRGB"),
        ("_kCMFormatDescriptionYCbCrMatrix_ITU_R_2020", "ITU_R_2020"),
        ("_kCMSampleAttachmentKey_DisplayImmediately", "DisplayImmediately"),
        ("_kCMSampleAttachmentKey_IsDependedOnByOthers", "IsDependedOnByOthers"),
        ("_kCMSampleAttachmentKey_NotSync", "NotSync"),
        // CoreVideo constants
        ("_kCVImageBufferColorPrimariesKey", "CVImageBufferColorPrimaries"),
        ("_kCVImageBufferColorPrimaries_EBU_3213", "EBU_3213"),
        ("_kCVImageBufferColorPrimaries_ITU_R_2020", "ITU_R_2020"),
        ("_kCVImageBufferColorPrimaries_ITU_R_709_2", "ITU_R_709_2"),
        ("_kCVImageBufferColorPrimaries_SMPTE_C", "SMPTE_C"),
        ("_kCVImageBufferContentLightLevelInfoKey", "ContentLightLevelInfo"),
        ("_kCVImageBufferGammaLevelKey", "CVImageBufferGammaLevel"),
        (
            "_kCVImageBufferMasteringDisplayColorVolumeKey",
            "MasteringDisplayColorVolume",
        ),
        ("_kCVImageBufferTransferFunctionKey", "CVImageBufferTransferFunction"),
        ("_kCVImageBufferTransferFunction_ITU_R_2020", "ITU_R_2020"),
        ("_kCVImageBufferTransferFunction_ITU_R_2100_HLG", "ITU_R_2100_HLG"),
        ("_kCVImageBufferTransferFunction_ITU_R_709_2", "ITU_R_709_2"),
        ("_kCVImageBufferTransferFunction_Linear", "Linear"),
        ("_kCVImageBufferTransferFunction_SMPTE_240M_1995", "SMPTE_240M_1995"),
        ("_kCVImageBufferTransferFunction_SMPTE_ST_2084_PQ", "SMPTE_ST_2084_PQ"),
        ("_kCVImageBufferTransferFunction_SMPTE_ST_428_1", "SMPTE_ST_428_1"),
        ("_kCVImageBufferTransferFunction_UseGamma", "UseGamma"),
        ("_kCVImageBufferTransferFunction_sRGB", "sRGB"),
        ("_kCVImageBufferYCbCrMatrixKey", "CVImageBufferYCbCrMatrix"),
        ("_kCVImageBufferYCbCrMatrix_ITU_R_2020", "ITU_R_2020"),
        ("_kCVImageBufferYCbCrMatrix_ITU_R_601_4", "ITU_R_601_4"),
        ("_kCVImageBufferYCbCrMatrix_ITU_R_709_2", "ITU_R_709_2"),
        ("_kCVImageBufferYCbCrMatrix_SMPTE_240M_1995", "SMPTE_240M_1995"),
        ("_kCVPixelBufferHeightKey", "Height"),
        ("_kCVPixelBufferIOSurfacePropertiesKey", "IOSurfaceProperties"),
        ("_kCVPixelBufferPixelFormatTypeKey", "PixelFormatType"),
        ("_kCVPixelBufferPoolAllocationThresholdKey", "AllocationThreshold"),
        ("_kCVPixelBufferWidthKey", "Width"),
        // VideoToolbox constants
        ("_kVTCompressionPropertyKey_AllowFrameReordering", "AllowFrameReordering"),
        ("_kVTCompressionPropertyKey_AverageBitRate", "AverageBitRate"),
        (
            "_kVTCompressionPropertyKey_BaseLayerFrameRateFraction",
            "BaseLayerFrameRateFraction",
        ),
        ("_kVTCompressionPropertyKey_DataRateLimits", "DataRateLimits"),
        ("_kVTCompressionPropertyKey_ExpectedFrameRate", "ExpectedFrameRate"),
        ("_kVTCompressionPropertyKey_MaxFrameDelayCount", "MaxFrameDelayCount"),
        ("_kVTCompressionPropertyKey_MaxKeyFrameInterval", "MaxKeyFrameInterval"),
        (
            "_kVTCompressionPropertyKey_MaxKeyFrameIntervalDuration",
            "MaxKeyFrameIntervalDuration",
        ),
        ("_kVTCompressionPropertyKey_ProfileLevel", "ProfileLevel"),
        ("_kVTCompressionPropertyKey_RealTime", "RealTime"),
        (
            "_kVTCompressionPropertyKey_UsingHardwareAcceleratedVideoEncoder",
            "UsingHardwareAcceleratedVideoEncoder",
        ),
        ("_kVTEncodeFrameOptionKey_ForceKeyFrame", "ForceKeyFrame"),
        ("_kVTProfileLevel_H264_Baseline_AutoLevel", "H264_Baseline_AutoLevel"),
        ("_kVTProfileLevel_H264_High_AutoLevel", "H264_High_AutoLevel"),
        ("_kVTProfileLevel_H264_Main_AutoLevel", "H264_Main_AutoLevel"),
        (
            "_kVTVideoDecoderSpecification_EnableHardwareAcceleratedVideoDecoder",
            "EnableHardwareAcceleratedVideoDecoder",
        ),
        (
            "_kVTVideoDecoderSpecification_RequireHardwareAcceleratedVideoDecoder",
            "RequireHardwareAcceleratedVideoDecoder",
        ),
        (
            "_kVTVideoEncoderSpecification_EnableHardwareAcceleratedVideoEncoder",
            "EnableHardwareAcceleratedVideoEncoder",
        ),
        (
            "_kVTVideoEncoderSpecification_EnableLowLatencyRateControl",
            "EnableLowLatencyRateControl",
        ),
        (
            "_kVTVideoEncoderSpecification_RequireHardwareAcceleratedVideoEncoder",
            "RequireHardwareAcceleratedVideoEncoder",
        ),
    ];

    for &(sym, val) in MEDIA_CF_STRING_KEYS {
        s.insert(sym, cf::leak_cf_string_cell(val));
    }
}

