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
const K_VT_SESSION_MAGIC: u64 = 0x5654_5345_5353_494f; // VTSESSIO

pub const CV_PIXEL_BUFFER_TYPE_ID: u64 = 101;
const CM_BLOCK_BUFFER_TYPE_ID: u64 = 103;
const CM_FORMAT_DESC_TYPE_ID: u64 = 104;
const CM_SAMPLE_BUFFER_TYPE_ID: u64 = 105;
const CV_PIXEL_POOL_TYPE_ID: u64 = 106;
const VT_SESSION_TYPE_ID: u64 = 107;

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
    if hdr.refcount.fetch_sub(1, Ordering::AcqRel) == 1 {
        unsafe {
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
                    let pb = Box::from_raw(ptr as *mut CvPixelBufferObj);
                    if !pb.io_surface.is_null() {
                        cf::cf_release(pb.io_surface);
                    }
                }
                K_CV_PIXEL_POOL_MAGIC => drop(Box::from_raw(ptr as *mut CvPixelBufferPoolObj)),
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
        K_VT_SESSION_MAGIC => Some(VT_SESSION_TYPE_ID),
        _ => None,
    }
}

// ============================================================================
// CoreMedia Types & CMTime
// ============================================================================

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct CMTime {
    pub value: i64,
    pub timescale: i32,
    pub flags: u32,
    pub epoch: i64,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct CMVideoDimensions {
    pub width: i32,
    pub height: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct CMSampleTimingInfo {
    pub duration: CMTime,
    pub presentation_time_stamp: CMTime,
    pub decode_time_stamp: CMTime,
}

#[unsafe(no_mangle)]
static K_CM_TIME_INVALID: CMTime = CMTime {
    value: 0,
    timescale: 0,
    flags: 0,
    epoch: 0,
};

#[unsafe(no_mangle)]
static K_CM_TIME_ZERO: CMTime = CMTime {
    value: 0,
    timescale: 1,
    flags: 1,
    epoch: 0,
};

pub extern "C" fn cm_time_make(value: i64, timescale: i32) -> CMTime {
    CMTime {
        value,
        timescale,
        flags: 1, // kCMTimeFlags_Valid
        epoch: 0,
    }
}

pub extern "C" fn cm_time_get_seconds(time: CMTime) -> f64 {
    if (time.flags & 1) == 0 || time.timescale == 0 {
        f64::NAN
    } else {
        (time.value as f64) / (time.timescale as f64)
    }
}

// ============================================================================
// CMBlockBuffer
// ============================================================================

#[repr(C)]
struct CmBlockBufferObj {
    magic: u64,
    refcount: AtomicUsize,
    data: Mutex<Vec<u8>>,
}

unsafe fn as_block_buf<'a>(ptr: *const c_void) -> Option<&'a CmBlockBufferObj> {
    if !is_valid_heap_ptr(ptr) {
        return None;
    }
    let obj = unsafe { &*(ptr as *const CmBlockBufferObj) };
    if obj.magic == K_CM_BLOCK_BUFFER_MAGIC {
        Some(obj)
    } else {
        None
    }
}

pub extern "C" fn cm_block_buffer_create_with_memory_block(
    _alloc: *const c_void,
    memory_block: *mut c_void,
    block_length: usize,
    _block_allocator: *const c_void,
    _custom_block_source: *const c_void,
    offset_to_data: usize,
    data_length: usize,
    _flags: u32,
    block_buffer_out: *mut *mut c_void,
) -> c_int {
    if block_buffer_out.is_null() {
        return -12700;
    }
    let len = data_length.max(block_length.saturating_sub(offset_to_data));
    let mut vec = vec![0u8; len];
    if !memory_block.is_null() && data_length > 0 {
        let copy_len = data_length.min(vec.len());
        unsafe {
            core::ptr::copy_nonoverlapping(
                (memory_block as *const u8).add(offset_to_data),
                vec.as_mut_ptr(),
                copy_len,
            );
        }
    }
    let ptr = Box::into_raw(Box::new(CmBlockBufferObj {
        magic: K_CM_BLOCK_BUFFER_MAGIC,
        refcount: AtomicUsize::new(1),
        data: Mutex::new(vec),
    })) as *mut c_void;
    unsafe { *block_buffer_out = ptr };
    0
}

pub extern "C" fn cm_block_buffer_create_contiguous(
    _alloc: *const c_void,
    source_buffer: *const c_void,
    _block_allocator: *const c_void,
    _custom_block_source: *const c_void,
    offset_to_data: usize,
    data_length: usize,
    _flags: u32,
    block_buffer_out: *mut *mut c_void,
) -> c_int {
    if block_buffer_out.is_null() {
        return -12700;
    }
    let copied = if let Some(src) = unsafe { as_block_buf(source_buffer) } {
        let guard = src.data.lock().unwrap();
        let start = offset_to_data.min(guard.len());
        let end = if data_length == 0 {
            guard.len()
        } else {
            start.saturating_add(data_length).min(guard.len())
        };
        guard[start..end].to_vec()
    } else {
        vec![0u8; data_length]
    };
    let ptr = Box::into_raw(Box::new(CmBlockBufferObj {
        magic: K_CM_BLOCK_BUFFER_MAGIC,
        refcount: AtomicUsize::new(1),
        data: Mutex::new(copied),
    })) as *mut c_void;
    unsafe { *block_buffer_out = ptr };
    0
}

pub extern "C" fn cm_block_buffer_assure_block_memory(the_buffer: *mut c_void) -> c_int {
    if unsafe { as_block_buf(the_buffer) }.is_some() {
        0
    } else {
        -12700
    }
}

pub extern "C" fn cm_block_buffer_get_data_length(the_buffer: *const c_void) -> usize {
    unsafe { as_block_buf(the_buffer) }
        .map(|b| b.data.lock().unwrap().len())
        .unwrap_or(0)
}

pub extern "C" fn cm_block_buffer_get_data_pointer(
    the_buffer: *mut c_void,
    offset: usize,
    length_at_offset_out: *mut usize,
    total_length_out: *mut usize,
    data_pointer_out: *mut *mut c_char,
) -> c_int {
    let Some(b) = (unsafe { as_block_buf(the_buffer) }) else {
        return -12700;
    };
    let mut guard = b.data.lock().unwrap();
    let total = guard.len();
    if offset > total {
        return -12701;
    }
    let avail = total - offset;
    if !length_at_offset_out.is_null() {
        unsafe { *length_at_offset_out = avail };
    }
    if !total_length_out.is_null() {
        unsafe { *total_length_out = total };
    }
    if !data_pointer_out.is_null() {
        let p = if avail == 0 {
            guard.as_mut_ptr() as *mut c_char
        } else {
            unsafe { guard.as_mut_ptr().add(offset) as *mut c_char }
        };
        unsafe { *data_pointer_out = p };
    }
    0
}

pub extern "C" fn cm_block_buffer_is_range_contiguous(
    the_buffer: *const c_void,
    offset: usize,
    length: usize,
) -> u8 {
    let Some(b) = (unsafe { as_block_buf(the_buffer) }) else {
        return 0;
    };
    let total = b.data.lock().unwrap().len();
    u8::from(offset.saturating_add(length) <= total)
}

pub extern "C" fn cm_block_buffer_replace_data_bytes(
    source_bytes: *const c_void,
    destination_buffer: *mut c_void,
    offset_into_destination: usize,
    data_length: usize,
) -> c_int {
    if source_bytes.is_null() {
        return -12700;
    }
    let Some(b) = (unsafe { as_block_buf(destination_buffer) }) else {
        return -12700;
    };
    let mut guard = b.data.lock().unwrap();
    let needed = offset_into_destination.saturating_add(data_length);
    if needed > guard.len() {
        guard.resize(needed, 0);
    }
    unsafe {
        core::ptr::copy_nonoverlapping(
            source_bytes as *const u8,
            guard.as_mut_ptr().add(offset_into_destination),
            data_length,
        );
    }
    0
}

// ============================================================================
// CMFormatDescription
// ============================================================================

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct AudioStreamBasicDesc {
    pub sample_rate: f64,
    pub format_id: u32,
    pub format_flags: u32,
    pub bytes_per_packet: u32,
    pub frames_per_packet: u32,
    pub bytes_per_frame: u32,
    pub channels_per_frame: u32,
    pub bits_per_channel: u32,
    pub reserved: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct AudioChannelLayoutHeader {
    pub channel_layout_tag: u32,
    pub channel_bitmap: u32,
    pub number_channel_descriptions: u32,
}

#[repr(C)]
struct CmFormatDescObj {
    magic: u64,
    refcount: AtomicUsize,
    codec_type: u32,
    width: i32,
    height: i32,
    nal_unit_header_length: c_int,
    param_sets: Vec<Vec<u8>>,
    extensions: Mutex<HashMap<usize, usize>>,
    audio_asbd: Option<AudioStreamBasicDesc>,
    channel_layout: AudioChannelLayoutHeader,
}

unsafe fn as_format_desc<'a>(ptr: *const c_void) -> Option<&'a CmFormatDescObj> {
    if !is_valid_heap_ptr(ptr) {
        return None;
    }
    let obj = unsafe { &*(ptr as *const CmFormatDescObj) };
    if obj.magic == K_CM_FORMAT_DESC_MAGIC {
        Some(obj)
    } else {
        None
    }
}

struct BitReader<'a> {
    data: &'a [u8],
    bit_pos: usize,
}

impl<'a> BitReader<'a> {
    fn read_bit(&mut self) -> Option<u32> {
        let byte_idx = self.bit_pos / 8;
        if byte_idx >= self.data.len() {
            return None;
        }
        let bit_idx = 7 - (self.bit_pos % 8);
        self.bit_pos += 1;
        Some(((self.data[byte_idx] >> bit_idx) & 1) as u32)
    }

    fn read_bits(&mut self, n: usize) -> Option<u32> {
        let mut val = 0u32;
        for _ in 0..n {
            val = (val << 1) | self.read_bit()?;
        }
        Some(val)
    }

    fn read_ue(&mut self) -> Option<u32> {
        let mut zeros = 0usize;
        while self.read_bit()? == 0 {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        if zeros == 0 {
            return Some(0);
        }
        let suffix = self.read_bits(zeros)?;
        Some(((1u32 << zeros) - 1) + suffix)
    }

    fn read_se(&mut self) -> Option<i32> {
        let code = self.read_ue()?;
        let val = ((code + 1) / 2) as i32;
        if (code & 1) == 0 {
            Some(-val)
        } else {
            Some(val)
        }
    }
}

fn strip_emulation_prevention(nal: &[u8]) -> Vec<u8> {
    let mut rbsp = Vec::with_capacity(nal.len());
    let mut zeros = 0u32;
    for &b in nal {
        if zeros == 2 && b == 0x03 {
            zeros = 0;
            continue;
        }
        if b == 0 {
            zeros += 1;
        } else {
            zeros = 0;
        }
        rbsp.push(b);
    }
    rbsp
}

fn parse_h264_sps_dimensions(sps_nal: &[u8]) -> Option<(i32, i32)> {
    let rbsp = strip_emulation_prevention(sps_nal);
    if rbsp.len() < 4 {
        return None;
    }
    // Skip NAL header byte (0x67) if present
    let start = if (rbsp[0] & 0x1f) == 7 { 1 } else { 0 };
    if rbsp.len() <= start + 3 {
        return None;
    }
    let profile_idc = rbsp[start];
    let mut br = BitReader {
        data: &rbsp[start + 3..],
        bit_pos: 0,
    };
    let _seq_param_set_id = br.read_ue()?;
    if matches!(
        profile_idc,
        100 | 110 | 122 | 244 | 44 | 83 | 86 | 118 | 128 | 138 | 139 | 134
    ) {
        let chroma_format_idc = br.read_ue()?;
        if chroma_format_idc == 3 {
            let _ = br.read_bit()?;
        }
        let _ = br.read_ue()?;
        let _ = br.read_ue()?;
        let _ = br.read_bit()?;
        let seq_scaling_matrix_present = br.read_bit()?;
        if seq_scaling_matrix_present != 0 {
            let count = if chroma_format_idc != 3 { 8 } else { 12 };
            for i in 0..count {
                if br.read_bit()? != 0 {
                    let size = if i < 6 { 16 } else { 64 };
                    let mut last_scale = 8i32;
                    let mut next_scale = 8i32;
                    for _ in 0..size {
                        if next_scale != 0 {
                            let delta = br.read_se()?;
                            next_scale = (last_scale + delta + 256) % 256;
                        }
                        last_scale = if next_scale == 0 {
                            last_scale
                        } else {
                            next_scale
                        };
                    }
                }
            }
        }
    }
    let _log2_max_frame_num = br.read_ue()?;
    let pic_order_cnt_type = br.read_ue()?;
    if pic_order_cnt_type == 0 {
        let _ = br.read_ue()?;
    } else if pic_order_cnt_type == 1 {
        let _ = br.read_bit()?;
        let _ = br.read_se()?;
        let _ = br.read_se()?;
        let n = br.read_ue()?;
        for _ in 0..n.min(256) {
            let _ = br.read_se()?;
        }
    }
    let _max_num_ref_frames = br.read_ue()?;
    let _gaps = br.read_bit()?;
    let pic_width_in_mbs_minus1 = br.read_ue()? as i32;
    let pic_height_in_map_units_minus1 = br.read_ue()? as i32;
    let frame_mbs_only_flag = br.read_bit()? as i32;
    if frame_mbs_only_flag == 0 {
        let _ = br.read_bit()?;
    }
    let _direct_8x8 = br.read_bit()?;
    let frame_cropping_flag = br.read_bit()?;
    let (mut crop_l, mut crop_r, mut crop_t, mut crop_b) = (0i32, 0i32, 0i32, 0i32);
    if frame_cropping_flag != 0 {
        crop_l = br.read_ue()? as i32;
        crop_r = br.read_ue()? as i32;
        crop_t = br.read_ue()? as i32;
        crop_b = br.read_ue()? as i32;
    }
    let width = (pic_width_in_mbs_minus1 + 1) * 16 - (crop_l + crop_r) * 2;
    let height = (2 - frame_mbs_only_flag) * (pic_height_in_map_units_minus1 + 1) * 16
        - (crop_t + crop_b) * 2;
    if width > 0 && height > 0 && width <= 16384 && height <= 16384 {
        Some((width, height))
    } else {
        None
    }
}

pub extern "C" fn cm_video_format_description_create(
    _alloc: *const c_void,
    codec_type: u32,
    width: i32,
    height: i32,
    _extensions: *const c_void,
    format_desc_out: *mut *mut c_void,
) -> c_int {
    if format_desc_out.is_null() {
        return -12710;
    }
    let ptr = Box::into_raw(Box::new(CmFormatDescObj {
        magic: K_CM_FORMAT_DESC_MAGIC,
        refcount: AtomicUsize::new(1),
        codec_type,
        width,
        height,
        nal_unit_header_length: 4,
        param_sets: Vec::new(),
        extensions: Mutex::new(HashMap::new()),
        audio_asbd: None,
        channel_layout: AudioChannelLayoutHeader::default(),
    })) as *mut c_void;
    unsafe { *format_desc_out = ptr };
    0
}

pub extern "C" fn cm_audio_format_description_create_simple(
    sample_rate: f64,
    channels: u32,
    bits_per_channel: u32,
    is_float: bool,
    is_non_interleaved: bool,
) -> *mut c_void {
    let ch = channels.max(1);
    let bpc = if bits_per_channel == 0 { 32 } else { bits_per_channel };
    let mut flags = 0u32;
    if is_float {
        flags |= 1 << 0; // kAudioFormatFlagIsFloat
    } else {
        flags |= 1 << 2; // kAudioFormatFlagIsSignedInteger
    }
    flags |= 1 << 3; // kAudioFormatFlagIsPacked
    if is_non_interleaved {
        flags |= 1 << 5; // kAudioFormatFlagIsNonInterleaved
    }
    let bpf = if is_non_interleaved { bpc / 8 } else { (bpc / 8) * ch };
    let asbd = AudioStreamBasicDesc {
        sample_rate: if sample_rate > 0.0 { sample_rate } else { 44100.0 },
        format_id: u32::from_be_bytes(*b"lpcm"),
        format_flags: flags,
        bytes_per_packet: bpf,
        frames_per_packet: 1,
        bytes_per_frame: bpf,
        channels_per_frame: ch,
        bits_per_channel: bpc,
        reserved: 0,
    };
    let tag = match ch {
        1 => (100u32 << 16) | 1, // kAudioChannelLayoutTag_Mono
        2 => (101u32 << 16) | 2, // kAudioChannelLayoutTag_Stereo
        _ => (147u32 << 16) | ch, // kAudioChannelLayoutTag_DiscreteInOrder | ch
    };
    Box::into_raw(Box::new(CmFormatDescObj {
        magic: K_CM_FORMAT_DESC_MAGIC,
        refcount: AtomicUsize::new(1),
        codec_type: u32::from_be_bytes(*b"lpcm"),
        width: 0,
        height: 0,
        nal_unit_header_length: 0,
        param_sets: Vec::new(),
        extensions: Mutex::new(HashMap::new()),
        audio_asbd: Some(asbd),
        channel_layout: AudioChannelLayoutHeader {
            channel_layout_tag: tag,
            channel_bitmap: 0,
            number_channel_descriptions: 0,
        },
    })) as *mut c_void
}

pub extern "C" fn cm_video_format_description_create_for_image_buffer(
    alloc: *const c_void,
    image_buffer: *const c_void,
    format_desc_out: *mut *mut c_void,
) -> c_int {
    let w = cv_pixel_buffer_get_width(image_buffer) as i32;
    let h = cv_pixel_buffer_get_height(image_buffer) as i32;
    let fmt = cv_pixel_buffer_get_pixel_format_type(image_buffer);
    cm_video_format_description_create(alloc, fmt, w, h, core::ptr::null(), format_desc_out)
}

pub extern "C" fn cm_video_format_description_create_from_h264_parameter_sets(
    _alloc: *const c_void,
    parameter_set_count: usize,
    parameter_set_pointers: *const *const u8,
    parameter_set_sizes: *const usize,
    nal_unit_header_length: c_int,
    format_desc_out: *mut *mut c_void,
) -> c_int {
    if format_desc_out.is_null() || parameter_set_count == 0 {
        return -12710;
    }
    let mut param_sets = Vec::with_capacity(parameter_set_count);
    let mut dims = None;
    for i in 0..parameter_set_count {
        let ptr = unsafe { *parameter_set_pointers.add(i) };
        let sz = unsafe { *parameter_set_sizes.add(i) };
        if ptr.is_null() || sz == 0 {
            param_sets.push(Vec::new());
            continue;
        }
        let slice = unsafe { core::slice::from_raw_parts(ptr, sz) };
        if dims.is_none() && (slice[0] & 0x1f) == 7 {
            dims = parse_h264_sps_dimensions(slice);
        }
        param_sets.push(slice.to_vec());
    }
    let (width, height) = dims.unwrap_or((1920, 1080));
    let ptr = Box::into_raw(Box::new(CmFormatDescObj {
        magic: K_CM_FORMAT_DESC_MAGIC,
        refcount: AtomicUsize::new(1),
        codec_type: u32::from_be_bytes(*b"avc1"),
        width,
        height,
        nal_unit_header_length,
        param_sets,
        extensions: Mutex::new(HashMap::new()),
        audio_asbd: None,
        channel_layout: AudioChannelLayoutHeader::default(),
    })) as *mut c_void;
    unsafe { *format_desc_out = ptr };
    0
}

pub extern "C" fn cm_video_format_description_create_from_hevc_parameter_sets(
    _alloc: *const c_void,
    parameter_set_count: usize,
    parameter_set_pointers: *const *const u8,
    parameter_set_sizes: *const usize,
    nal_unit_header_length: c_int,
    _extensions: *const c_void,
    format_desc_out: *mut *mut c_void,
) -> c_int {
    if format_desc_out.is_null() || parameter_set_count == 0 {
        return -12710;
    }
    let mut param_sets = Vec::with_capacity(parameter_set_count);
    for i in 0..parameter_set_count {
        let ptr = unsafe { *parameter_set_pointers.add(i) };
        let sz = unsafe { *parameter_set_sizes.add(i) };
        if ptr.is_null() || sz == 0 {
            param_sets.push(Vec::new());
        } else {
            param_sets.push(unsafe { core::slice::from_raw_parts(ptr, sz) }.to_vec());
        }
    }
    let ptr = Box::into_raw(Box::new(CmFormatDescObj {
        magic: K_CM_FORMAT_DESC_MAGIC,
        refcount: AtomicUsize::new(1),
        codec_type: u32::from_be_bytes(*b"hvc1"),
        width: 1920,
        height: 1080,
        nal_unit_header_length,
        param_sets,
        extensions: Mutex::new(HashMap::new()),
        audio_asbd: None,
        channel_layout: AudioChannelLayoutHeader::default(),
    })) as *mut c_void;
    unsafe { *format_desc_out = ptr };
    0
}

pub extern "C" fn cm_video_format_description_get_h264_parameter_set_at_index(
    video_desc: *const c_void,
    parameter_set_index: usize,
    parameter_set_pointer_out: *mut *const u8,
    parameter_set_size_out: *mut usize,
    parameter_set_count_out: *mut usize,
    nal_unit_header_length_out: *mut c_int,
) -> c_int {
    let Some(fd) = (unsafe { as_format_desc(video_desc) }) else {
        return -12710;
    };
    if !parameter_set_count_out.is_null() {
        unsafe { *parameter_set_count_out = fd.param_sets.len() };
    }
    if !nal_unit_header_length_out.is_null() {
        unsafe { *nal_unit_header_length_out = fd.nal_unit_header_length };
    }
    let Some(ps) = fd.param_sets.get(parameter_set_index) else {
        return -12712;
    };
    if !parameter_set_pointer_out.is_null() {
        unsafe { *parameter_set_pointer_out = ps.as_ptr() };
    }
    if !parameter_set_size_out.is_null() {
        unsafe { *parameter_set_size_out = ps.len() };
    }
    0
}

pub extern "C" fn cm_video_format_description_get_dimensions(
    video_desc: *const c_void,
) -> CMVideoDimensions {
    unsafe { as_format_desc(video_desc) }
        .map(|fd| CMVideoDimensions {
            width: fd.width,
            height: fd.height,
        })
        .unwrap_or_default()
}

pub extern "C" fn cm_video_format_description_get_clean_aperture(
    video_desc: *const c_void,
    _origin_is_at_top_left: u8,
) -> CGRect {
    let dims = cm_video_format_description_get_dimensions(video_desc);
    CGRect {
        origin: CGPoint { x: 0.0, y: 0.0 },
        size: CGSize {
            width: dims.width as f64,
            height: dims.height as f64,
        },
    }
}

pub extern "C" fn cm_format_description_get_media_subtype(desc: *const c_void) -> u32 {
    unsafe { as_format_desc(desc) }
        .map(|fd| fd.codec_type)
        .unwrap_or(0)
}

pub extern "C" fn cm_format_description_get_extension(
    desc: *const c_void,
    extension_key: *const c_void,
) -> *const c_void {
    let Some(fd) = (unsafe { as_format_desc(desc) }) else {
        return core::ptr::null();
    };
    fd.extensions
        .lock()
        .unwrap()
        .get(&(extension_key as usize))
        .copied()
        .unwrap_or(0) as *const c_void
}

pub extern "C" fn cm_copy_dictionary_of_attachments(
    _alloc: *const c_void,
    _target: *const c_void,
    _attachment_mode: u32,
) -> *mut c_void {
    cf::cf_dictionary_create(
        core::ptr::null(),
        core::ptr::null(),
        core::ptr::null(),
        0,
        core::ptr::null(),
        core::ptr::null(),
    )
}

// ============================================================================
// CMSampleBuffer
// ============================================================================

#[repr(C)]
struct CmSampleBufferObj {
    magic: u64,
    refcount: AtomicUsize,
    data_buffer: *mut c_void,
    image_buffer: *mut c_void,
    format_desc: *mut c_void,
    pts: CMTime,
    duration: CMTime,
    num_samples: isize,
    attachments_array: *mut c_void,
}

unsafe fn as_sample_buf<'a>(ptr: *const c_void) -> Option<&'a mut CmSampleBufferObj> {
    if !is_valid_heap_ptr(ptr) {
        return None;
    }
    let obj = unsafe { &mut *(ptr as *mut CmSampleBufferObj) };
    if obj.magic == K_CM_SAMPLE_BUFFER_MAGIC {
        Some(obj)
    } else {
        None
    }
}

pub extern "C" fn cm_sample_buffer_create(
    _alloc: *const c_void,
    data_buffer: *mut c_void,
    _data_ready: u8,
    _make_data_ready_cb: *const c_void,
    _make_data_ready_refcon: *mut c_void,
    format_desc: *mut c_void,
    _num_samples: isize,
    num_sample_timing_entries: isize,
    sample_timing_array: *const CMSampleTimingInfo,
    _num_sample_size_entries: isize,
    _sample_size_array: *const usize,
    sample_buffer_out: *mut *mut c_void,
) -> c_int {
    if sample_buffer_out.is_null() {
        return -12730;
    }
    if !data_buffer.is_null() {
        cf::cf_retain(data_buffer);
    }
    if !format_desc.is_null() {
        cf::cf_retain(format_desc);
    }
    let pts = if num_sample_timing_entries > 0 && !sample_timing_array.is_null() {
        unsafe { (*sample_timing_array).presentation_time_stamp }
    } else {
        K_CM_TIME_INVALID
    };
    let ptr = Box::into_raw(Box::new(CmSampleBufferObj {
        magic: K_CM_SAMPLE_BUFFER_MAGIC,
        refcount: AtomicUsize::new(1),
        data_buffer,
        image_buffer: core::ptr::null_mut(),
        format_desc,
        pts,
        duration: if num_sample_timing_entries > 0 && !sample_timing_array.is_null() {
            unsafe { (*sample_timing_array).duration }
        } else {
            K_CM_TIME_INVALID
        },
        num_samples: _num_samples.max(0),
        attachments_array: core::ptr::null_mut(),
    })) as *mut c_void;
    unsafe { *sample_buffer_out = ptr };
    0
}

pub extern "C" fn cm_sample_buffer_create_ready(
    alloc: *const c_void,
    data_buffer: *mut c_void,
    format_desc: *mut c_void,
    num_samples: isize,
    num_sample_timing_entries: isize,
    sample_timing_array: *const CMSampleTimingInfo,
    num_sample_size_entries: isize,
    sample_size_array: *const usize,
    sample_buffer_out: *mut *mut c_void,
) -> c_int {
    cm_sample_buffer_create(
        alloc,
        data_buffer,
        1,
        core::ptr::null(),
        core::ptr::null_mut(),
        format_desc,
        num_samples,
        num_sample_timing_entries,
        sample_timing_array,
        num_sample_size_entries,
        sample_size_array,
        sample_buffer_out,
    )
}

pub extern "C" fn cm_sample_buffer_create_for_image_buffer(
    _alloc: *const c_void,
    image_buffer: *mut c_void,
    _data_ready: u8,
    _make_data_ready_cb: *const c_void,
    _make_data_ready_refcon: *mut c_void,
    format_desc: *mut c_void,
    sample_timing: *const CMSampleTimingInfo,
    sample_buffer_out: *mut *mut c_void,
) -> c_int {
    if sample_buffer_out.is_null() {
        return -12730;
    }
    if !image_buffer.is_null() {
        cf::cf_retain(image_buffer);
    }
    if !format_desc.is_null() {
        cf::cf_retain(format_desc);
    }
    let pts = if !sample_timing.is_null() {
        unsafe { (*sample_timing).presentation_time_stamp }
    } else {
        K_CM_TIME_INVALID
    };
    let ptr = Box::into_raw(Box::new(CmSampleBufferObj {
        magic: K_CM_SAMPLE_BUFFER_MAGIC,
        refcount: AtomicUsize::new(1),
        data_buffer: core::ptr::null_mut(),
        image_buffer,
        format_desc,
        pts,
        duration: if !sample_timing.is_null() {
            unsafe { (*sample_timing).duration }
        } else {
            K_CM_TIME_INVALID
        },
        num_samples: 1,
        attachments_array: core::ptr::null_mut(),
    })) as *mut c_void;
    unsafe { *sample_buffer_out = ptr };
    0
}

pub extern "C" fn cm_sample_buffer_get_data_buffer(sbuf: *const c_void) -> *mut c_void {
    unsafe { as_sample_buf(sbuf) }
        .map(|s| s.data_buffer)
        .unwrap_or(core::ptr::null_mut())
}

pub extern "C" fn cm_sample_buffer_get_image_buffer(sbuf: *const c_void) -> *mut c_void {
    unsafe { as_sample_buf(sbuf) }
        .map(|s| s.image_buffer)
        .unwrap_or(core::ptr::null_mut())
}

pub extern "C" fn cm_sample_buffer_get_format_description(sbuf: *const c_void) -> *mut c_void {
    unsafe { as_sample_buf(sbuf) }
        .map(|s| s.format_desc)
        .unwrap_or(core::ptr::null_mut())
}

pub extern "C" fn cm_sample_buffer_get_presentation_time_stamp(sbuf: *const c_void) -> CMTime {
    unsafe { as_sample_buf(sbuf) }
        .map(|s| s.pts)
        .unwrap_or(K_CM_TIME_INVALID)
}

pub extern "C" fn cm_sample_buffer_get_sample_attachments_array(
    sbuf: *mut c_void,
    create_if_necessary: u8,
) -> *mut c_void {
    let Some(sb) = (unsafe { as_sample_buf(sbuf) }) else {
        return core::ptr::null_mut();
    };
    if sb.attachments_array.is_null() && create_if_necessary != 0 {
        let dict = cf::cf_dictionary_create(
            core::ptr::null(),
            core::ptr::null(),
            core::ptr::null(),
            0,
            core::ptr::null(),
            core::ptr::null(),
        );
        let item = dict as *const c_void;
        sb.attachments_array =
            cf::cf_array_create(core::ptr::null(), &raw const item, 1, core::ptr::null());
        cf::cf_release(dict);
    }
    sb.attachments_array
}

// ============================================================================
// CoreVideo (`CVDisplayLink`, `CVBuffer`, `CVPixelBuffer`, `CVPixelBufferPool`)
// ============================================================================

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct CVTime {
    pub time_value: i64,
    pub time_scale: i32,
    pub flags: i32,
}

pub extern "C" fn cv_display_link_get_nominal_refresh_period(_dl: *const c_void) -> CVTime {
    CVTime {
        time_value: 1000,
        time_scale: 60000,
        flags: 0,
    }
}

pub extern "C" fn cv_display_link_retain(dl: *mut c_void) -> *mut c_void {
    dl
}

#[derive(Clone)]
struct PlaneInfo {
    width: usize,
    height: usize,
    bytes_per_row: usize,
    offset: usize,
}

#[repr(C)]
struct CvPixelBufferObj {
    magic: u64,
    refcount: AtomicUsize,
    width: usize,
    height: usize,
    pixel_format: u32,
    bytes_per_row: usize,
    pixels: Vec<u8>,
    ext_base_addr: *mut c_void,
    io_surface: *mut c_void,
    planes: Vec<PlaneInfo>,
    attachments: Mutex<HashMap<usize, usize>>,
}

unsafe fn as_pixel_buf<'a>(ptr: *const c_void) -> Option<&'a mut CvPixelBufferObj> {
    if !is_valid_heap_ptr(ptr) {
        return None;
    }
    let obj = unsafe { &mut *(ptr as *mut CvPixelBufferObj) };
    if obj.magic == K_CV_PIXEL_BUFFER_MAGIC {
        Some(obj)
    } else {
        None
    }
}

fn default_planes_for_format(width: usize, height: usize, pixel_format: u32) -> (usize, Vec<PlaneInfo>, usize) {
    // '420v' (0x34323076) or '420f' (0x34323066): NV12 bi-planar
    if pixel_format == 0x3432_3076 || pixel_format == 0x3432_3066 {
        let y_bpr = (width + 63) & !63;
        let y_size = y_bpr * height;
        let uv_h = (height + 1) / 2;
        let uv_bpr = (width + 63) & !63;
        let uv_size = uv_bpr * uv_h;
        let planes = vec![
            PlaneInfo {
                width,
                height,
                bytes_per_row: y_bpr,
                offset: 0,
            },
            PlaneInfo {
                width: (width + 1) / 2,
                height: uv_h,
                bytes_per_row: uv_bpr,
                offset: y_size,
            },
        ];
        (y_bpr, planes, y_size + uv_size)
    } else {
        let bpr = (width * 4 + 63) & !63;
        (bpr, Vec::new(), bpr * height)
    }
}

pub extern "C" fn cv_pixel_buffer_get_type_id() -> u64 {
    CV_PIXEL_BUFFER_TYPE_ID
}

pub extern "C" fn cv_pixel_buffer_create(
    _alloc: *const c_void,
    width: usize,
    height: usize,
    pixel_format: u32,
    _attrs: *const c_void,
    pixel_buffer_out: *mut *mut c_void,
) -> c_int {
    if pixel_buffer_out.is_null() || width == 0 || height == 0 {
        return -6661; // kCVReturnInvalidArgument
    }
    let (bpr, planes, total_bytes) = default_planes_for_format(width, height, pixel_format);
    let ptr = Box::into_raw(Box::new(CvPixelBufferObj {
        magic: K_CV_PIXEL_BUFFER_MAGIC,
        refcount: AtomicUsize::new(1),
        width,
        height,
        pixel_format,
        bytes_per_row: bpr,
        pixels: vec![0u8; total_bytes.max(4)],
        ext_base_addr: core::ptr::null_mut(),
        io_surface: core::ptr::null_mut(),
        planes,
        attachments: Mutex::new(HashMap::new()),
    })) as *mut c_void;
    unsafe { *pixel_buffer_out = ptr };
    0
}

pub extern "C" fn cv_pixel_buffer_create_with_iosurface(
    _alloc: *const c_void,
    surface: *mut c_void,
    _attrs: *const c_void,
    pixel_buffer_out: *mut *mut c_void,
) -> c_int {
    if pixel_buffer_out.is_null() || surface.is_null() {
        return -6661;
    }
    let w = io_surface_get_width(surface).max(1);
    let h = io_surface_get_height(surface).max(1);
    let bpr = io_surface_get_bpr(surface).max(w * 4);
    let fmt = io_surface_get_pixel_format(surface);
    let base = io_surface_get_base_addr(surface);
    cf::cf_retain(surface);
    let ptr = Box::into_raw(Box::new(CvPixelBufferObj {
        magic: K_CV_PIXEL_BUFFER_MAGIC,
        refcount: AtomicUsize::new(1),
        width: w,
        height: h,
        pixel_format: fmt,
        bytes_per_row: bpr,
        pixels: Vec::new(),
        ext_base_addr: base,
        io_surface: surface,
        planes: Vec::new(),
        attachments: Mutex::new(HashMap::new()),
    })) as *mut c_void;
    unsafe { *pixel_buffer_out = ptr };
    0
}

pub extern "C" fn cv_pixel_buffer_create_with_planar_bytes(
    _alloc: *const c_void,
    width: usize,
    height: usize,
    pixel_format: u32,
    data_ptr: *mut c_void,
    data_size: usize,
    number_of_planes: usize,
    plane_base_address: *const *mut c_void,
    plane_width: *const usize,
    plane_height: *const usize,
    plane_bytes_per_row: *const usize,
    _release_cb: *const c_void,
    _release_refcon: *mut c_void,
    _attrs: *const c_void,
    pixel_buffer_out: *mut *mut c_void,
) -> c_int {
    if pixel_buffer_out.is_null() {
        return -6661;
    }
    let mut planes = Vec::new();
    let mut total = 0usize;
    if number_of_planes > 0
        && !plane_width.is_null()
        && !plane_height.is_null()
        && !plane_bytes_per_row.is_null()
    {
        for i in 0..number_of_planes {
            let pw = unsafe { *plane_width.add(i) };
            let ph = unsafe { *plane_height.add(i) };
            let pbpr = unsafe { *plane_bytes_per_row.add(i) };
            planes.push(PlaneInfo {
                width: pw,
                height: ph,
                bytes_per_row: pbpr,
                offset: total,
            });
            total += pbpr * ph;
        }
    }
    let mut buf = vec![0u8; total.max(data_size).max(4)];
    if !data_ptr.is_null() && data_size > 0 {
        let copy_len = data_size.min(buf.len());
        unsafe { core::ptr::copy_nonoverlapping(data_ptr as *const u8, buf.as_mut_ptr(), copy_len) };
    } else if number_of_planes > 0 && !plane_base_address.is_null() {
        for (i, pl) in planes.iter().enumerate() {
            let src = unsafe { *plane_base_address.add(i) };
            if !src.is_null() {
                let sz = pl.bytes_per_row * pl.height;
                if pl.offset + sz <= buf.len() {
                    unsafe {
                        core::ptr::copy_nonoverlapping(
                            src as *const u8,
                            buf.as_mut_ptr().add(pl.offset),
                            sz,
                        );
                    }
                }
            }
        }
    }
    let bpr = planes
        .first()
        .map(|p| p.bytes_per_row)
        .unwrap_or((width * 4 + 63) & !63);
    let ptr = Box::into_raw(Box::new(CvPixelBufferObj {
        magic: K_CV_PIXEL_BUFFER_MAGIC,
        refcount: AtomicUsize::new(1),
        width,
        height,
        pixel_format,
        bytes_per_row: bpr,
        pixels: buf,
        ext_base_addr: core::ptr::null_mut(),
        io_surface: core::ptr::null_mut(),
        planes,
        attachments: Mutex::new(HashMap::new()),
    })) as *mut c_void;
    unsafe { *pixel_buffer_out = ptr };
    0
}

pub extern "C" fn cv_pixel_buffer_get_width(pb: *const c_void) -> usize {
    unsafe { as_pixel_buf(pb) }.map(|p| p.width).unwrap_or(0)
}

pub extern "C" fn cv_pixel_buffer_get_height(pb: *const c_void) -> usize {
    unsafe { as_pixel_buf(pb) }.map(|p| p.height).unwrap_or(0)
}

pub extern "C" fn cv_pixel_buffer_get_pixel_format_type(pb: *const c_void) -> u32 {
    unsafe { as_pixel_buf(pb) }
        .map(|p| p.pixel_format)
        .unwrap_or(0)
}

pub extern "C" fn cv_pixel_buffer_get_bytes_per_row(pb: *const c_void) -> usize {
    unsafe { as_pixel_buf(pb) }
        .map(|p| p.bytes_per_row)
        .unwrap_or(0)
}

pub extern "C" fn cv_pixel_buffer_get_base_address(pb: *mut c_void) -> *mut c_void {
    let Some(p) = (unsafe { as_pixel_buf(pb) }) else {
        return core::ptr::null_mut();
    };
    if !p.ext_base_addr.is_null() {
        p.ext_base_addr
    } else {
        p.pixels.as_mut_ptr() as *mut c_void
    }
}

pub extern "C" fn cv_pixel_buffer_get_data_size(pb: *const c_void) -> usize {
    let Some(p) = (unsafe { as_pixel_buf(pb) }) else {
        return 0;
    };
    if !p.pixels.is_empty() {
        p.pixels.len()
    } else {
        p.bytes_per_row * p.height
    }
}

pub extern "C" fn cv_pixel_buffer_get_iosurface(pb: *const c_void) -> *mut c_void {
    unsafe { as_pixel_buf(pb) }
        .map(|p| p.io_surface)
        .unwrap_or(core::ptr::null_mut())
}

pub extern "C" fn cv_pixel_buffer_is_planar(pb: *const c_void) -> u8 {
    unsafe { as_pixel_buf(pb) }
        .map(|p| u8::from(!p.planes.is_empty()))
        .unwrap_or(0)
}

pub extern "C" fn cv_pixel_buffer_get_plane_count(pb: *const c_void) -> usize {
    unsafe { as_pixel_buf(pb) }
        .map(|p| p.planes.len())
        .unwrap_or(0)
}

pub extern "C" fn cv_pixel_buffer_get_width_of_plane(pb: *const c_void, idx: usize) -> usize {
    unsafe { as_pixel_buf(pb) }
        .and_then(|p| p.planes.get(idx).map(|pl| pl.width))
        .unwrap_or(0)
}

pub extern "C" fn cv_pixel_buffer_get_height_of_plane(pb: *const c_void, idx: usize) -> usize {
    unsafe { as_pixel_buf(pb) }
        .and_then(|p| p.planes.get(idx).map(|pl| pl.height))
        .unwrap_or(0)
}

pub extern "C" fn cv_pixel_buffer_get_bytes_per_row_of_plane(pb: *const c_void, idx: usize) -> usize {
    unsafe { as_pixel_buf(pb) }
        .and_then(|p| p.planes.get(idx).map(|pl| pl.bytes_per_row))
        .unwrap_or(0)
}

pub extern "C" fn cv_pixel_buffer_get_base_address_of_plane(
    pb: *mut c_void,
    idx: usize,
) -> *mut c_void {
    let Some(p) = (unsafe { as_pixel_buf(pb) }) else {
        return core::ptr::null_mut();
    };
    let Some(pl) = p.planes.get(idx) else {
        return core::ptr::null_mut();
    };
    if !p.ext_base_addr.is_null() {
        unsafe { (p.ext_base_addr as *mut u8).add(pl.offset) as *mut c_void }
    } else if pl.offset < p.pixels.len() {
        unsafe { p.pixels.as_mut_ptr().add(pl.offset) as *mut c_void }
    } else {
        core::ptr::null_mut()
    }
}

pub extern "C" fn cv_pixel_buffer_lock_base_address(_pb: *mut c_void, _flags: u64) -> c_int {
    0
}

pub extern "C" fn cv_pixel_buffer_unlock_base_address(_pb: *mut c_void, _flags: u64) -> c_int {
    0
}

pub extern "C" fn cv_pixel_buffer_retain(pb: *mut c_void) -> *mut c_void {
    cf::cf_retain(pb)
}

pub extern "C" fn cv_pixel_buffer_release(pb: *mut c_void) {
    cf::cf_release(pb)
}

pub extern "C" fn cv_image_buffer_get_encoded_size(pb: *const c_void) -> CGSize {
    CGSize {
        width: cv_pixel_buffer_get_width(pb) as f64,
        height: cv_pixel_buffer_get_height(pb) as f64,
    }
}

pub extern "C" fn cv_image_buffer_get_display_size(pb: *const c_void) -> CGSize {
    cv_image_buffer_get_encoded_size(pb)
}

pub extern "C" fn cv_image_buffer_get_clean_rect(pb: *const c_void) -> CGRect {
    CGRect {
        origin: CGPoint { x: 0.0, y: 0.0 },
        size: cv_image_buffer_get_encoded_size(pb),
    }
}

pub extern "C" fn cv_buffer_set_attachment(
    buf: *mut c_void,
    key: *const c_void,
    value: *const c_void,
    _mode: u32,
) {
    if let Some(p) = unsafe { as_pixel_buf(buf) } {
        p.attachments
            .lock()
            .unwrap()
            .insert(key as usize, value as usize);
    }
}

pub extern "C" fn cv_buffer_get_attachment(
    buf: *const c_void,
    key: *const c_void,
    attachment_mode: *mut u32,
) -> *const c_void {
    if !attachment_mode.is_null() {
        unsafe { *attachment_mode = 1 };
    }
    let Some(p) = (unsafe { as_pixel_buf(buf) }) else {
        return core::ptr::null();
    };
    p.attachments
        .lock()
        .unwrap()
        .get(&(key as usize))
        .copied()
        .unwrap_or(0) as *const c_void
}

// ============================================================================
// CVPixelBufferPool
// ============================================================================

#[repr(C)]
struct CvPixelBufferPoolObj {
    magic: u64,
    refcount: AtomicUsize,
    width: usize,
    height: usize,
    pixel_format: u32,
}

unsafe fn as_pixel_pool<'a>(ptr: *const c_void) -> Option<&'a CvPixelBufferPoolObj> {
    if !is_valid_heap_ptr(ptr) {
        return None;
    }
    let obj = unsafe { &*(ptr as *const CvPixelBufferPoolObj) };
    if obj.magic == K_CV_PIXEL_POOL_MAGIC {
        Some(obj)
    } else {
        None
    }
}

fn read_cf_dict_usize(dict: *const c_void, key_cell_sym: &str) -> Option<usize> {
    let _ = (dict, key_cell_sym);
    None
}

pub extern "C" fn cv_pixel_buffer_pool_create(
    _alloc: *const c_void,
    _pool_attrs: *const c_void,
    pixel_buffer_attrs: *const c_void,
    pool_out: *mut *mut c_void,
) -> c_int {
    if pool_out.is_null() {
        return -6661;
    }
    let mut w = 1280usize;
    let mut h = 720usize;
    let mut fmt = 0x4247_5241u32; // 'BGRA'
    if !pixel_buffer_attrs.is_null() {
        for (sym, target) in [
            ("Width", &raw mut w),
            ("Height", &raw mut h),
            ("PixelFormatType", core::ptr::null_mut()),
        ] {
            let key = cf::create_cf_string_from_str(sym);
            let val = cf::cf_dictionary_get_value(pixel_buffer_attrs, key);
            cf::cf_release(key);
            if !val.is_null() {
                let mut num: i64 = 0;
                if cf::cf_number_get_value(val, 4, (&raw mut num) as *mut c_void) != 0 && num > 0 {
                    if target.is_null() {
                        fmt = num as u32;
                    } else {
                        unsafe { *target = num as usize };
                    }
                }
            }
        }
    }
    let _ = read_cf_dict_usize(pixel_buffer_attrs, "");
    let ptr = Box::into_raw(Box::new(CvPixelBufferPoolObj {
        magic: K_CV_PIXEL_POOL_MAGIC,
        refcount: AtomicUsize::new(1),
        width: w,
        height: h,
        pixel_format: fmt,
    })) as *mut c_void;
    unsafe { *pool_out = ptr };
    0
}

pub extern "C" fn cv_pixel_buffer_pool_create_pixel_buffer(
    alloc: *const c_void,
    pool: *const c_void,
    pixel_buffer_out: *mut *mut c_void,
) -> c_int {
    let Some(p) = (unsafe { as_pixel_pool(pool) }) else {
        return -6661;
    };
    cv_pixel_buffer_create(
        alloc,
        p.width,
        p.height,
        p.pixel_format,
        core::ptr::null(),
        pixel_buffer_out,
    )
}

pub extern "C" fn cv_pixel_buffer_pool_create_pixel_buffer_with_aux(
    alloc: *const c_void,
    pool: *const c_void,
    _aux_attrs: *const c_void,
    pixel_buffer_out: *mut *mut c_void,
) -> c_int {
    cv_pixel_buffer_pool_create_pixel_buffer(alloc, pool, pixel_buffer_out)
}

pub extern "C" fn cv_pixel_buffer_pool_flush(_pool: *mut c_void, _options: u64) {}

pub extern "C" fn cv_pixel_buffer_pool_release(pool: *mut c_void) {
    cf::cf_release(pool);
}

// ============================================================================
// VideoToolbox (`VT*`)
// ============================================================================

#[repr(C)]
struct VtSessionObj {
    magic: u64,
    refcount: AtomicUsize,
}

pub extern "C" fn vt_is_hardware_decode_supported(_codec_type: u32) -> u8 {
    0
}

pub extern "C" fn vt_register_supplemental_video_decoder(_codec_type: u32) {}

pub extern "C" fn vt_decompression_session_create(
    _alloc: *const c_void,
    _video_format_desc: *const c_void,
    _video_decoder_spec: *const c_void,
    _dest_image_buffer_attrs: *const c_void,
    output_callback: *const c_void,
    session_out: *mut *mut c_void,
) -> c_int {
    if session_out.is_null() {
        return -12902;
    }
    let ptr = Box::into_raw(Box::new(VtSessionObj {
        magic: K_VT_SESSION_MAGIC,
        refcount: AtomicUsize::new(1),
    })) as *mut c_void;
    if !output_callback.is_null() {
        #[repr(C)]
        struct VtCbRecord {
            cb: usize,
            refcon: usize,
        }
        let rec = unsafe { &*(output_callback as *const VtCbRecord) };
        if rec.cb != 0 {
            VT_DECOMP_CALLBACKS
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(ptr as usize, (rec.cb, rec.refcon));
        }
    }
    unsafe { *session_out = ptr };
    0
}

static VT_DECOMP_CALLBACKS: Mutex<Option<HashMap<usize, (usize, usize)>>> = Mutex::new(None);

pub extern "C" fn vt_decompression_session_decode_frame(
    session: *mut c_void,
    sample_buffer: *const c_void,
    _decode_flags: u32,
    source_frame_refcon: *mut c_void,
    info_flags_out: *mut u32,
) -> c_int {
    if !info_flags_out.is_null() {
        unsafe { *info_flags_out = 0 };
    }
    let img_buf = cm_sample_buffer_get_image_buffer(sample_buffer);
    if img_buf.is_null() {
        return K_VT_COULD_NOT_FIND_VIDEO_DECODER_ERR;
    }
    let pts = cm_sample_buffer_get_presentation_time_stamp(sample_buffer);
    let dur = cm_sample_buffer_get_duration(sample_buffer);
    if let Some((cb, refcon)) = VT_DECOMP_CALLBACKS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&(session as usize)).copied())
    {
        let f: extern "C" fn(*mut c_void, *mut c_void, i32, u32, *mut c_void, CMTime, CMTime) =
            unsafe { core::mem::transmute(cb) };
        f(refcon as *mut c_void, source_frame_refcon, 0, 0, img_buf, pts, dur);
    }
    0
}

pub extern "C" fn vt_compression_session_create(
    _alloc: *const c_void,
    _width: i32,
    _height: i32,
    _codec_type: u32,
    _encoder_spec: *const c_void,
    _source_image_buffer_attrs: *const c_void,
    _compressed_data_alloc: *const c_void,
    _output_callback: *const c_void,
    _output_callback_refcon: *mut c_void,
    session_out: *mut *mut c_void,
) -> c_int {
    if !session_out.is_null() {
        unsafe { *session_out = core::ptr::null_mut() };
    }
    K_VT_COULD_NOT_FIND_VIDEO_ENCODER_ERR
}

pub extern "C" fn vt_compression_session_encode_frame(
    _session: *mut c_void,
    _image_buffer: *const c_void,
    _pts: CMTime,
    _duration: CMTime,
    _frame_props: *const c_void,
    _source_frame_refcon: *mut c_void,
    _info_flags_out: *mut u32,
) -> c_int {
    K_VT_COULD_NOT_FIND_VIDEO_ENCODER_ERR
}

pub extern "C" fn vt_compression_session_complete_frames(
    _session: *mut c_void,
    _complete_until_pts: CMTime,
) -> c_int {
    0
}

pub extern "C" fn vt_pixel_transfer_session_create(
    _alloc: *const c_void,
    session_out: *mut *mut c_void,
) -> c_int {
    if session_out.is_null() {
        return -12902;
    }
    let ptr = Box::into_raw(Box::new(VtSessionObj {
        magic: K_VT_SESSION_MAGIC,
        refcount: AtomicUsize::new(1),
    })) as *mut c_void;
    unsafe { *session_out = ptr };
    0
}

pub extern "C" fn vt_pixel_transfer_session_transfer_image(
    _session: *mut c_void,
    src_buf: *mut c_void,
    dst_buf: *mut c_void,
) -> c_int {
    let src_addr = cv_pixel_buffer_get_base_address(src_buf) as *const u8;
    let dst_addr = cv_pixel_buffer_get_base_address(dst_buf) as *mut u8;
    if !src_addr.is_null() && !dst_addr.is_null() {
        let src_sz = cv_pixel_buffer_get_data_size(src_buf);
        let dst_sz = cv_pixel_buffer_get_data_size(dst_buf);
        let copy_len = src_sz.min(dst_sz);
        if copy_len > 0 {
            unsafe { core::ptr::copy_nonoverlapping(src_addr, dst_addr, copy_len) };
        }
    }
    0
}

pub extern "C" fn vt_session_ok() -> c_int {
    0
}

pub extern "C" fn vt_session_noop(_session: *mut c_void) {}

pub extern "C" fn vt_session_copy_property(
    _session: *mut c_void,
    _property_key: *const c_void,
    _allocator: *const c_void,
    property_value_out: *mut *const c_void,
) -> c_int {
    if !property_value_out.is_null() {
        unsafe { *property_value_out = core::ptr::null() };
    }
    K_VT_PROPERTY_NOT_SUPPORTED_ERR
}

pub extern "C" fn vt_session_copy_supported_property_dict(
    _session: *mut c_void,
    dict_out: *mut *mut c_void,
) -> c_int {
    if !dict_out.is_null() {
        unsafe {
            *dict_out = cf::cf_dictionary_create(
                core::ptr::null(),
                core::ptr::null(),
                core::ptr::null(),
                0,
                core::ptr::null(),
                core::ptr::null(),
            );
        }
    }
    0
}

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

pub extern "C" fn cm_time_add(lhs: CMTime, rhs: CMTime) -> CMTime {
    let ts = if lhs.timescale > 0 { lhs.timescale } else if rhs.timescale > 0 { rhs.timescale } else { 600 };
    cm_time_make_with_seconds(cm_time_to_secs(lhs) + cm_time_to_secs(rhs), ts)
}

pub extern "C" fn cm_time_subtract(lhs: CMTime, rhs: CMTime) -> CMTime {
    let ts = if lhs.timescale > 0 { lhs.timescale } else if rhs.timescale > 0 { rhs.timescale } else { 600 };
    cm_time_make_with_seconds(cm_time_to_secs(lhs) - cm_time_to_secs(rhs), ts)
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

static CV_METAL_TEXTURES: Mutex<Option<HashMap<usize, usize>>> = Mutex::new(None);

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
    CV_METAL_TEXTURES
        .lock()
        .unwrap()
        .get_or_insert_with(HashMap::new)
        .insert(cv_tex as usize, mtl_tex as usize);
    unsafe { *out_tex = cv_tex };
    0
}

pub extern "C" fn cv_metal_texture_get_texture(cv_tex: *const c_void) -> *mut c_void {
    if cv_tex.is_null() {
        return core::ptr::null_mut();
    }
    CV_METAL_TEXTURES
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&(cv_tex as usize)).copied())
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

    // CoreVideo
    reg!(
        "_CVDisplayLinkGetNominalOutputVideoRefreshPeriod",
        cv_display_link_get_nominal_refresh_period
    );
    reg!("_CVDisplayLinkRetain", cv_display_link_retain);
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
    reg!("_CMTimeCompare", cm_time_compare);
    reg!("_CMTimeMakeWithSeconds", cm_time_make_with_seconds);
    reg!("_CMTimeMultiply", cm_time_multiply);
    reg!("_CMTimeMultiplyByFloat64", cm_time_multiply_by_float64);
    reg!("_CMTimeRangeMake", cm_time_range_make);
    reg!("_CMTimeRangeGetEnd", cm_time_range_get_end);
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

#[cfg(test)]
mod tests {
    use super::*;
    use darwin_gui::coregraphics::io_surface_create;

    #[test]
    fn cmtime_and_block_buffer_roundtrip() {
        assert_eq!(core::mem::size_of::<CMTime>(), 24);
        assert_eq!(core::mem::size_of::<CVTime>(), 16);
        let t = cm_time_make(9000, 3000);
        assert!((cm_time_get_seconds(t) - 3.0).abs() < 1e-9);
        assert!(cm_time_get_seconds(K_CM_TIME_INVALID).is_nan());

        let src = b"HelloCoreMedia";
        let mut bb = core::ptr::null_mut();
        assert_eq!(
            cm_block_buffer_create_with_memory_block(
                core::ptr::null(),
                src.as_ptr() as *mut c_void,
                src.len(),
                core::ptr::null(),
                core::ptr::null(),
                0,
                src.len(),
                0,
                &raw mut bb
            ),
            0
        );
        assert_eq!(cm_block_buffer_get_data_length(bb), src.len());
        assert_eq!(cm_block_buffer_is_range_contiguous(bb, 0, src.len()), 1);

        let mut ptr: *mut c_char = core::ptr::null_mut();
        let mut avail = 0usize;
        let mut total = 0usize;
        assert_eq!(
            cm_block_buffer_get_data_pointer(
                bb,
                5,
                &raw mut avail,
                &raw mut total,
                &raw mut ptr
            ),
            0
        );
        assert_eq!(total, src.len());
        assert_eq!(avail, src.len() - 5);
        assert_eq!(
            unsafe { core::slice::from_raw_parts(ptr as *const u8, avail) },
            b"CoreMedia"
        );
        cf::cf_release(bb);
    }

    #[test]
    fn cm_format_desc_h264_and_sample_buffer() {
        // Baseline 640x480 SPS + PPS
        let sps: &[u8] = &[0x67, 0x42, 0xe0, 0x1e, 0x9a, 0x74, 0x05, 0x01, 0xed, 0x80];
        let pps: &[u8] = &[0x68, 0xce, 0x3c, 0x80];
        let ptrs = [sps.as_ptr(), pps.as_ptr()];
        let sizes = [sps.len(), pps.len()];

        let mut fd = core::ptr::null_mut();
        assert_eq!(
            cm_video_format_description_create_from_h264_parameter_sets(
                core::ptr::null(),
                2,
                ptrs.as_ptr(),
                sizes.as_ptr(),
                4,
                &raw mut fd
            ),
            0
        );
        let dims = cm_video_format_description_get_dimensions(fd);
        assert_eq!(dims.width, 640);
        assert_eq!(dims.height, 480);

        let mut out_ptr = core::ptr::null();
        let mut out_sz = 0usize;
        let mut out_cnt = 0usize;
        let mut out_nal = 0i32;
        assert_eq!(
            cm_video_format_description_get_h264_parameter_set_at_index(
                fd,
                1,
                &raw mut out_ptr,
                &raw mut out_sz,
                &raw mut out_cnt,
                &raw mut out_nal
            ),
            0
        );
        assert_eq!(out_cnt, 2);
        assert_eq!(out_nal, 4);
        assert_eq!(out_sz, pps.len());
        assert_eq!(unsafe { core::slice::from_raw_parts(out_ptr, out_sz) }, pps);

        let mut bb = core::ptr::null_mut();
        assert_eq!(
            cm_block_buffer_create_with_memory_block(
                core::ptr::null(),
                core::ptr::null_mut(),
                16,
                core::ptr::null(),
                core::ptr::null(),
                0,
                16,
                0,
                &raw mut bb
            ),
            0
        );
        let timing = CMSampleTimingInfo {
            duration: cm_time_make(1, 30),
            presentation_time_stamp: cm_time_make(10, 30),
            decode_time_stamp: K_CM_TIME_INVALID,
        };
        let mut sb = core::ptr::null_mut();
        assert_eq!(
            cm_sample_buffer_create_ready(
                core::ptr::null(),
                bb,
                fd,
                1,
                1,
                &raw const timing,
                0,
                core::ptr::null(),
                &raw mut sb
            ),
            0
        );
        assert_eq!(cm_sample_buffer_get_data_buffer(sb), bb);
        assert_eq!(cm_sample_buffer_get_format_description(sb), fd);
        assert_eq!(
            cm_sample_buffer_get_presentation_time_stamp(sb),
            timing.presentation_time_stamp
        );
        let atts = cm_sample_buffer_get_sample_attachments_array(sb, 1);
        assert!(!atts.is_null());

        cf::cf_release(sb);
        cf::cf_release(bb);
        cf::cf_release(fd);
    }

    #[test]
    fn cv_pixel_buffer_iosurface_pool_and_videotoolbox() {
        let mut pb = core::ptr::null_mut();
        assert_eq!(
            cv_pixel_buffer_create(core::ptr::null(), 320, 240, 0x4247_5241, core::ptr::null(), &raw mut pb),
            0
        );
        assert_eq!(cf::cf_get_type_id(pb), cv_pixel_buffer_get_type_id());
        assert_eq!(cv_pixel_buffer_get_width(pb), 320);
        assert_eq!(cv_pixel_buffer_get_height(pb), 240);
        assert!(!cv_pixel_buffer_get_base_address(pb).is_null());

        let surf = io_surface_create(core::ptr::null());
        let mut pb_surf = core::ptr::null_mut();
        assert_eq!(
            cv_pixel_buffer_create_with_iosurface(
                core::ptr::null(),
                surf,
                core::ptr::null(),
                &raw mut pb_surf
            ),
            0
        );
        assert_eq!(cv_pixel_buffer_get_iosurface(pb_surf), surf);
        assert_eq!(cv_pixel_buffer_get_width(pb_surf), io_surface_get_width(surf));

        let mut pool = core::ptr::null_mut();
        assert_eq!(
            cv_pixel_buffer_pool_create(
                core::ptr::null(),
                core::ptr::null(),
                core::ptr::null(),
                &raw mut pool
            ),
            0
        );
        let mut pb_pool = core::ptr::null_mut();
        assert_eq!(
            cv_pixel_buffer_pool_create_pixel_buffer(core::ptr::null(), pool, &raw mut pb_pool),
            0
        );
        assert!(!pb_pool.is_null());

        assert_eq!(vt_is_hardware_decode_supported(u32::from_be_bytes(*b"avc1")), 0);
        let mut xfer = core::ptr::null_mut();
        assert_eq!(vt_pixel_transfer_session_create(core::ptr::null(), &raw mut xfer), 0);
        assert!(!xfer.is_null());
        assert_eq!(vt_pixel_transfer_session_transfer_image(xfer, pb, pb_pool), 0);

        cf::cf_release(xfer);
        cv_pixel_buffer_pool_release(pool);
        cv_pixel_buffer_release(pb_pool);
        cv_pixel_buffer_release(pb_surf);
        cv_pixel_buffer_release(pb);
    }
}
