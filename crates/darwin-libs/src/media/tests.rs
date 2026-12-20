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

#[test]
fn cv_opengl_texture_cache_lifecycle_from_pixel_buffer() {
    let mut pb = core::ptr::null_mut();
    assert_eq!(
        cv_pixel_buffer_create(
            core::ptr::null(),
            8,
            4,
            u32::from_be_bytes(*b"BGRA"),
            core::ptr::null(),
            &raw mut pb,
        ),
        0
    );
    assert!(!pb.is_null());

    let mut cache = core::ptr::null_mut();
    assert_eq!(
        cv_opengl_texture_cache_create(
            core::ptr::null(),
            core::ptr::null(),
            core::ptr::null_mut(),
            core::ptr::null_mut(),
            core::ptr::null(),
            &raw mut cache,
        ),
        0
    );
    assert!(!cache.is_null());

    let mut tex = core::ptr::null_mut();
    assert_eq!(
        cv_opengl_texture_cache_create_texture_from_image(
            core::ptr::null(),
            cache,
            pb,
            core::ptr::null(),
            &raw mut tex,
        ),
        0
    );
    assert!(!tex.is_null());
    assert_ne!(cv_opengl_texture_get_name(tex), 0);
    assert_eq!(cv_opengl_texture_get_target(tex), 0x0DE1); // GL_TEXTURE_2D
    assert_eq!(cv_opengl_texture_is_flipped(tex), 1);

    let mut ll = [0.0f32; 2];
    let mut lr = [0.0f32; 2];
    let mut ur = [0.0f32; 2];
    let mut ul = [0.0f32; 2];
    cv_opengl_texture_get_clean_tex_coords(
        tex,
        ll.as_mut_ptr(),
        lr.as_mut_ptr(),
        ur.as_mut_ptr(),
        ul.as_mut_ptr(),
    );
    assert_eq!(ll, [0.0, 1.0]);
    assert_eq!(lr, [1.0, 1.0]);
    assert_eq!(ur, [1.0, 0.0]);
    assert_eq!(ul, [0.0, 0.0]);

    cv_opengl_texture_cache_flush(cache, 0);
    cv_opengl_texture_release(tex);
    cv_opengl_texture_cache_release(cache);
    cv_pixel_buffer_release(pb);
}

#[test]
fn cm_format_desc_extensions_report_format_name_and_depth() {
    let k_name = cf::create_cf_string_from_str("FormatName");
    let k_depth = cf::create_cf_string_from_str("Depth");

    for (fourcc, expected_name, expected_depth) in [
        (*b"avc1", "H.264", 24i64),
        (*b"hvc1", "HEVC", 24i64),
        (*b"BGRA", "BGRA", 32i64),
    ] {
        let mut fd: *mut c_void = core::ptr::null_mut();
        assert_eq!(
            cm_video_format_description_create(
                core::ptr::null(),
                u32::from_be_bytes(fourcc),
                1280,
                720,
                core::ptr::null(),
                &raw mut fd,
            ),
            0
        );
        let name_cf = cm_format_description_get_extension(fd, k_name);
        assert_eq!(cf::read_cf_string(name_cf).as_deref(), Some(expected_name));
        let depth_cf = cm_format_description_get_extension(fd, k_depth);
        let mut depth: i64 = 0;
        assert_ne!(
            cf::cf_number_get_value(depth_cf, 4, (&raw mut depth) as *mut c_void),
            0
        );
        assert_eq!(depth, expected_depth);
        cf::cf_release(fd);
    }

    cf::cf_release(k_name);
    cf::cf_release(k_depth);
}

#[test]
fn cv_pixel_buffer_recycles_backing_vec_zero_copy() {
    let w = 256usize;
    let h = 128usize;
    let len = w * h * 4;
    let src = vec![0x5Au8; len];
    let src_ptr = src.as_ptr() as usize;

    let pb = super::corevideo::cv_pixel_buffer_create_from_vec(
        w,
        h,
        u32::from_be_bytes(*b"BGRA"),
        src,
    );
    assert!(!pb.is_null());
    assert_eq!(cv_pixel_buffer_get_bytes_per_row(pb), w * 4);
    assert_eq!(cv_pixel_buffer_get_base_address(pb) as usize, src_ptr);
    cv_pixel_buffer_release(pb);

    let reused = super::corevideo::try_pop_pooled_pixel_vec(len)
        .expect("expected released pixel buffer vec to return to pool");
    assert_eq!(reused.len(), len);
    assert_eq!(reused.as_ptr() as usize, src_ptr);
}

#[test]
fn nv12_plane_cache_caches_multiple_resolutions_and_evicts_lru() {
    let mut state = super::corevideo::Nv12GpuState::default();
    let max = super::corevideo::NV12_PLANE_CACHE_MAX;

    // Alternating 1920x1080 and 1280x720 must hit cache without reallocating.
    let (p1080, alloc1, ev1) = state.insert_plane_pair(1920, 1080, 10, 11);
    assert_eq!((p1080, alloc1, ev1), ((10, 11), true, None));
    let (p720, alloc2, ev2) = state.insert_plane_pair(1280, 720, 20, 21);
    assert_eq!((p720, alloc2, ev2), ((20, 21), true, None));
    assert_eq!(state.lookup_plane_pair(1920, 1080), Some((10, 11)));
    assert_eq!(state.lookup_plane_pair(1280, 720), Some((20, 21)));

    // Duplicate insert returns existing pair and hands back newly allocated pair for deletion.
    let (dup_pair, dup_alloc, dup_ev) = state.insert_plane_pair(1920, 1080, 99, 100);
    assert_eq!((dup_pair, dup_alloc, dup_ev), ((10, 11), false, Some((99, 100))));

    // Fill cache to capacity; 1280x720 is now LRU (since 1920x1080 was just promoted above).
    for i in 2..max {
        let tex_base = (i as u32 + 1) * 100;
        let (_, alloc, ev) = state.insert_plane_pair(640 + i, 360, tex_base, tex_base + 1);
        assert!(alloc);
        assert!(ev.is_none());
    }
    assert_eq!(state.plane_cache.len(), max);

    // One more distinct resolution must evict the LRU pair (1280x720 -> (20, 21)).
    let (_, alloc_extra, ev_extra) = state.insert_plane_pair(3840, 2160, 9000, 9001);
    assert!(alloc_extra);
    assert_eq!(ev_extra, Some((20, 21)));
    assert_eq!(state.lookup_plane_pair(1280, 720), None);
    assert_eq!(state.lookup_plane_pair(1920, 1080), Some((10, 11)));
    assert_eq!(state.lookup_plane_pair(3840, 2160), Some((9000, 9001)));
}
