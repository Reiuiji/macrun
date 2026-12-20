use super::*;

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
pub(super) static K_CM_TIME_INVALID: CMTime = CMTime {
    value: 0,
    timescale: 0,
    flags: 0,
    epoch: 0,
};

#[unsafe(no_mangle)]
pub(super) static K_CM_TIME_ZERO: CMTime = CMTime {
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
pub(super) struct CmBlockBufferObj {
    pub(super) magic: u64,
    pub(super) refcount: AtomicUsize,
    pub(super) data: Mutex<Vec<u8>>,
}

pub(super) unsafe fn as_block_buf<'a>(ptr: *const c_void) -> Option<&'a CmBlockBufferObj> {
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

pub extern "C" fn cm_block_buffer_create_empty(
    _alloc: *const c_void,
    _sub_block_capacity: u32,
    _flags: u32,
    block_buffer_out: *mut *mut c_void,
) -> c_int {
    if block_buffer_out.is_null() {
        return -12700;
    }
    let ptr = Box::into_raw(Box::new(CmBlockBufferObj {
        magic: K_CM_BLOCK_BUFFER_MAGIC,
        refcount: AtomicUsize::new(1),
        data: Mutex::new(Vec::new()),
    })) as *mut c_void;
    unsafe { *block_buffer_out = ptr };
    0
}

pub extern "C" fn cm_block_buffer_append_memory_block(
    the_buffer: *mut c_void,
    memory_block: *mut c_void,
    block_length: usize,
    _block_allocator: *const c_void,
    _custom_block_source: *const c_void,
    offset_to_data: usize,
    data_length: usize,
    _flags: u32,
) -> c_int {
    let Some(b) = (unsafe { as_block_buf(the_buffer) }) else {
        return -12700;
    };
    let len = data_length.max(block_length.saturating_sub(offset_to_data));
    let mut guard = b.data.lock().unwrap();
    let old_len = guard.len();
    guard.resize(old_len + len, 0);
    if !memory_block.is_null() && data_length > 0 {
        let copy_len = data_length.min(len);
        unsafe {
            core::ptr::copy_nonoverlapping(
                (memory_block as *const u8).add(offset_to_data),
                guard.as_mut_ptr().add(old_len),
                copy_len,
            );
        }
    }
    0
}

pub extern "C" fn cm_block_buffer_copy_data_bytes(
    the_source_buffer: *const c_void,
    offset_to_data: usize,
    data_length: usize,
    destination: *mut c_void,
) -> c_int {
    if destination.is_null() {
        return -12700;
    }
    let Some(b) = (unsafe { as_block_buf(the_source_buffer) }) else {
        return -12700;
    };
    let guard = b.data.lock().unwrap();
    if offset_to_data.saturating_add(data_length) > guard.len() {
        return -12701;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(
            guard.as_ptr().add(offset_to_data),
            destination as *mut u8,
            data_length,
        );
    }
    0
}

pub extern "C" fn cm_audio_sample_buffer_create_with_packet_descriptions(
    allocator: *const c_void,
    data_buffer: *mut c_void,
    _data_ready: u8,
    _make_data_ready_cb: *const c_void,
    _make_data_ready_refcon: *mut c_void,
    format_description: *mut c_void,
    num_samples: isize,
    sbuf_pts: CMTime,
    _packet_descs: *const c_void,
    sbuf_out: *mut *mut c_void,
) -> c_int {
    let timing = CMSampleTimingInfo {
        duration: CMTime { value: 1, timescale: 48000, flags: 1, epoch: 0 },
        presentation_time_stamp: sbuf_pts,
        decode_time_stamp: K_CM_TIME_INVALID,
    };
    cm_sample_buffer_create_ready(
        allocator,
        data_buffer,
        format_description,
        num_samples,
        1,
        &raw const timing,
        0,
        core::ptr::null(),
        sbuf_out,
    )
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
pub(super) struct CmFormatDescObj {
    pub(super) magic: u64,
    pub(super) refcount: AtomicUsize,
    pub(super) codec_type: u32,
    pub(super) width: i32,
    pub(super) height: i32,
    pub(super) nal_unit_header_length: c_int,
    pub(super) param_sets: Vec<Vec<u8>>,
    pub(super) extensions: Mutex<HashMap<usize, usize>>,
    pub(super) audio_asbd: Option<AudioStreamBasicDesc>,
    pub(super) channel_layout: AudioChannelLayoutHeader,
}

pub(super) unsafe fn as_format_desc<'a>(ptr: *const c_void) -> Option<&'a CmFormatDescObj> {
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

pub(super) struct BitReader<'a> {
    pub(super) data: &'a [u8],
    pub(super) bit_pos: usize,
}

impl<'a> BitReader<'a> {
    pub(super) fn read_bit(&mut self) -> Option<u32> {
        let byte_idx = self.bit_pos / 8;
        if byte_idx >= self.data.len() {
            return None;
        }
        let bit_idx = 7 - (self.bit_pos % 8);
        self.bit_pos += 1;
        Some(((self.data[byte_idx] >> bit_idx) & 1) as u32)
    }

    pub(super) fn read_bits(&mut self, n: usize) -> Option<u32> {
        let mut val = 0u32;
        for _ in 0..n {
            val = (val << 1) | self.read_bit()?;
        }
        Some(val)
    }

    pub(super) fn read_ue(&mut self) -> Option<u32> {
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

    pub(super) fn read_se(&mut self) -> Option<i32> {
        let code = self.read_ue()?;
        let val = ((code + 1) / 2) as i32;
        if (code & 1) == 0 {
            Some(-val)
        } else {
            Some(val)
        }
    }
}

pub(super) fn strip_emulation_prevention(nal: &[u8]) -> Vec<u8> {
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

pub(super) fn parse_h264_sps_dimensions(sps_nal: &[u8]) -> Option<(i32, i32)> {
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

pub extern "C" fn cm_format_description_get_media_type(desc: *const c_void) -> u32 {
    let Some(fd) = (unsafe { as_format_desc(desc) }) else {
        return 0;
    };
    if fd.audio_asbd.is_some() {
        u32::from_be_bytes(*b"soun")
    } else {
        u32::from_be_bytes(*b"vide")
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
    if let Some(&val) = fd.extensions.lock().unwrap().get(&(extension_key as usize)) {
        if val != 0 {
            return val as *const c_void;
        }
    }
    if fd.audio_asbd.is_some() || extension_key.is_null() {
        return core::ptr::null();
    }
    let Some(key_name) = cf::read_cf_string(extension_key) else {
        return core::ptr::null();
    };
    match key_name.as_str() {
        "FormatName" => {
            static FORMAT_NAME_CACHE: std::sync::LazyLock<Mutex<HashMap<u32, usize>>> =
                std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));
            let mut cache = FORMAT_NAME_CACHE.lock().unwrap();
            if let Some(&cached) = cache.get(&fd.codec_type) {
                return cached as *const c_void;
            }
            let bytes = fd.codec_type.to_be_bytes();
            let owned_fallback;
            let name = match &bytes {
                b"avc1" => "H.264",
                b"hvc1" | b"hev1" => "HEVC",
                b"av01" => "AV1",
                b"vp09" => "VP9",
                b"vp08" => "VP8",
                b"mp4v" => "MPEG-4 Video",
                b"apch" => "Apple ProRes 422 HQ",
                b"ap4h" => "Apple ProRes 4444",
                b"Hap1" => "HAP",
                b"Hap5" => "HAP Alpha",
                b"BGRA" => "BGRA",
                b"RGBA" => "RGBA",
                _ if fd.codec_type != 0 && bytes.iter().all(|b| b.is_ascii_graphic() || *b == b' ') => {
                    owned_fallback = std::str::from_utf8(&bytes).unwrap_or("").trim().to_string();
                    if owned_fallback.is_empty() {
                        return core::ptr::null();
                    }
                    &owned_fallback
                }
                _ => return core::ptr::null(),
            };
            let cf_name = cf::create_cf_string_from_str(name);
            cache.insert(fd.codec_type, cf_name as usize);
            cf_name as *const c_void
        }
        "Depth" => {
            let bytes = fd.codec_type.to_be_bytes();
            let has_alpha = matches!(&bytes, b"BGRA" | b"RGBA" | b"ap4h" | b"Hap5");
            if has_alpha {
                static DEPTH_32: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
                let ptr = *DEPTH_32.get_or_init(|| {
                    let v: i64 = 32;
                    cf::cf_number_create(core::ptr::null(), 4, (&raw const v) as *const c_void) as usize
                });
                ptr as *const c_void
            } else {
                static DEPTH_24: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
                let ptr = *DEPTH_24.get_or_init(|| {
                    let v: i64 = 24;
                    cf::cf_number_create(core::ptr::null(), 4, (&raw const v) as *const c_void) as usize
                });
                ptr as *const c_void
            }
        }
        _ => core::ptr::null(),
    }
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
pub(super) struct CmSampleBufferObj {
    pub(super) magic: u64,
    pub(super) refcount: AtomicUsize,
    pub(super) data_buffer: *mut c_void,
    pub(super) image_buffer: *mut c_void,
    pub(super) format_desc: *mut c_void,
    pub(super) pts: CMTime,
    pub(super) duration: CMTime,
    pub(super) num_samples: isize,
    pub(super) attachments_array: *mut c_void,
}

pub(super) unsafe fn as_sample_buf<'a>(ptr: *const c_void) -> Option<&'a mut CmSampleBufferObj> {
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
