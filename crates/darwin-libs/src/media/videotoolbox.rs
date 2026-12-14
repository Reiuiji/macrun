use super::*;

// ============================================================================
// VideoToolbox (`VT*`)
// ============================================================================

#[repr(C)]
pub(super) struct VtSessionObj {
    pub(super) magic: u64,
    pub(super) refcount: AtomicUsize,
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
            VT_DECOMP_CALLBACKS.lock()
                .insert(ptr as usize, (rec.cb, rec.refcon));
        }
    }
    unsafe { *session_out = ptr };
    0
}

pub(super) static VT_DECOMP_CALLBACKS: crate::StateMap<usize, (usize, usize)> = crate::StateMap::new();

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
    if let Some((cb, refcon)) = VT_DECOMP_CALLBACKS.lock().get(&(session as usize)).copied()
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
