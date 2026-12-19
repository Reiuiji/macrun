use super::*;

#[test]
fn affine_transform_scale_translate_invert() {
    let t = cg_affine_translate(cg_affine_make_scale(2.0, 4.0), 10.0, -5.0);
    let inv = cg_affine_invert(t);
    let id = cg_affine_concat(t, inv);
    assert!((id.a - 1.0).abs() < 1e-9);
    assert!((id.d - 1.0).abs() < 1e-9);
    assert!(id.b.abs() < 1e-9 && id.c.abs() < 1e-9);
    assert!(id.tx.abs() < 1e-9 && id.ty.abs() < 1e-9);

    let r = CGRect {
        origin: CGPoint { x: 2.0, y: 3.0 },
        size: CGSize { width: 10.0, height: 20.0 },
    };
    let tr = cg_rect_apply_affine_transform(r, cg_affine_make_scale(2.0, 3.0));
    assert!((tr.origin.x - 4.0).abs() < 1e-9);
    assert!((tr.size.width - 20.0).abs() < 1e-9);
    assert!((tr.size.height - 60.0).abs() < 1e-9);
}

#[test]
fn bitmap_context_and_iosurface_allocate_backing_pixels() {
    let ctx = cg_bitmap_context_create(core::ptr::null_mut(), 64, 32, 8, 0, core::ptr::null(), 0);
    assert!(!ctx.is_null());
    assert_eq!(cg_bitmap_context_get_width(ctx), 64);
    assert_eq!(cg_bitmap_context_get_height(ctx), 32);
    assert_eq!(cg_bitmap_context_get_bpr(ctx), 256);
    assert!(!cg_bitmap_context_get_data(ctx).is_null());
    cg_context_release(ctx);

    let surf = io_surface_create(core::ptr::null());
    assert!(!surf.is_null());
    assert!(io_surface_get_id(surf) >= 1);
    assert_eq!(io_surface_get_width(surf), 1280);
    assert_eq!(io_surface_get_height(surf), 800);
    assert!(!io_surface_get_base_addr(surf).is_null());
    assert!(io_surface_get_alloc_size(surf) >= 1280 * 800 * 4);
}

#[test]
fn cg_image_create_and_draw_image_scales_bgra_pixels() {
    // 2x2 BGRA image (bitmapInfo = 0x2006: 32Little | NoneSkipFirst => bytes [B, G, R, A]):
    // row 0 (top):    Red,   Green
    // row 1 (bottom): Blue,  White
    let src: [u8; 16] = [
        0, 0, 255, 255, 0, 255, 0, 255, // top-left Red, top-right Green
        255, 0, 0, 255, 255, 255, 255, 255, // bottom-left Blue, bottom-right White
    ];
    let dp = cg_data_provider_create_with_data(
        core::ptr::null_mut(),
        src.as_ptr(),
        src.len(),
        core::ptr::null(),
    );
    let img = cg_image_create(
        2,
        2,
        8,
        32,
        8,
        core::ptr::null(),
        0x2006,
        dp,
        core::ptr::null(),
        true,
        0,
    );
    assert!(!img.is_null());
    assert_eq!(cg_image_get_width(img), 2);
    assert_eq!(cg_image_get_height(img), 2);

    let mut dst = [0u8; 4 * 4 * 4];
    let ctx = cg_bitmap_context_create(
        dst.as_mut_ptr() as *mut c_void,
        4,
        4,
        8,
        16,
        core::ptr::null(),
        0x2006,
    );
    assert!(!ctx.is_null());
    cg_context_set_blend_mode(ctx, 17);
    cg_context_draw_image(
        ctx,
        CGRect {
            origin: CGPoint { x: 0.0, y: 0.0 },
            size: CGSize {
                width: 4.0,
                height: 4.0,
            },
        },
        img,
    );

    // Top-left (0,0) = Red [0, 0, 255, 255]
    assert_eq!(&dst[0..4], &[0, 0, 255, 255]);
    // Top-right (3,0) = Green [0, 255, 0, 255]
    assert_eq!(&dst[12..16], &[0, 255, 0, 255]);
    // Bottom-left (0,3) = Blue [255, 0, 0, 255]
    assert_eq!(&dst[3 * 16..3 * 16 + 4], &[255, 0, 0, 255]);
    // Bottom-right (3,3) = White [255, 255, 255, 255]
    assert_eq!(&dst[3 * 16 + 12..3 * 16 + 16], &[255, 255, 255, 255]);

    cg_context_release(ctx);
    cg_image_release(img);
    cg_data_provider_release(dp);
}

#[test]
fn cg_geometry_ctm_and_iosurface_mach_port() {
    let r = CGRect {
        origin: CGPoint { x: 10.0, y: 20.0 },
        size: CGSize {
            width: 100.0,
            height: 50.0,
        },
    };
    assert_eq!(cg_rect_equal_to_rect(r, r), 1);
    assert_eq!(cg_rect_get_max_x(r), 110.0);
    assert_eq!(cg_rect_get_mid_x(r), 60.0);
    assert_eq!(cg_rect_get_mid_y(r), 45.0);
    let ins = cg_rect_inset(r, 5.0, 10.0);
    assert_eq!(ins.origin.x, 15.0);
    assert_eq!(ins.size.width, 90.0);
    assert_eq!(ins.size.height, 30.0);

    let ctx = cg_bitmap_context_create(core::ptr::null_mut(), 32, 32, 8, 0, core::ptr::null(), 0);
    cg_context_rotate_ctm(ctx, core::f64::consts::FRAC_PI_2);
    let ctm = cg_context_get_ctm(ctx);
    assert!(ctm.a.abs() < 1e-9);
    assert!((ctm.b - 1.0).abs() < 1e-9);
    cg_context_release(ctx);

    let surf = io_surface_create(core::ptr::null());
    assert_eq!(io_surface_get_pixel_format(surf), 0x4247_5241);
    assert_eq!(io_surface_get_bytes_per_element(surf), 4);
    let port = io_surface_create_mach_port(surf);
    assert_ne!(port, 0);
    let looked = io_surface_lookup_from_mach_port(port);
    assert_eq!(looked, surf);
    assert!(release_iosurface_if_valid(looked));
    assert!(release_iosurface_if_valid(surf));
}

#[test]
fn cg_path_stroke_fill_and_linear_gradient() {
    let mut buf = vec![0u8; 32 * 32 * 4];
    let ctx = cg_bitmap_context_create(
        buf.as_mut_ptr() as *mut c_void,
        32,
        32,
        8,
        32 * 4,
        core::ptr::null(),
        0x2002,
    );
    assert!(!ctx.is_null());

    // Rounded rect path hit-test + fill
    let rr = cg_path_create_with_rounded_rect(
        CGRect {
            origin: CGPoint { x: 4.0, y: 4.0 },
            size: CGSize { width: 24.0, height: 24.0 },
        },
        4.0,
        4.0,
        core::ptr::null(),
    );
    assert!(!rr.is_null());
    assert_eq!(cg_path_is_empty(rr), 0);
    assert_eq!(cg_path_contains_point(rr, core::ptr::null(), CGPoint { x: 16.0, y: 16.0 }, 0), 1);
    assert_eq!(cg_path_contains_point(rr, core::ptr::null(), CGPoint { x: 1.0, y: 1.0 }, 0), 0);

    cg_context_set_rgb_fill_color(ctx, 1.0, 0.0, 0.0, 1.0);
    cg_context_add_path(ctx, rr);
    cg_context_fill_path(ctx);
    // Center pixel (16, 16) should be red in BGRA: [0, 0, 255, 255]
    let mid = (16 * 32 + 16) * 4;
    assert_eq!(&buf[mid..mid + 4], &[0, 0, 255, 255]);
    // Corner pixel (0, 0) should remain transparent
    assert_eq!(&buf[0..4], &[0, 0, 0, 0]);
    cg_path_release(rr);

    // Stroke line segment in green
    cg_context_set_rgb_stroke_color(ctx, 0.0, 1.0, 0.0, 1.0);
    cg_context_set_line_width(ctx, 2.0);
    let segs = [CGPoint { x: 2.0, y: 16.0 }, CGPoint { x: 30.0, y: 16.0 }];
    cg_context_stroke_line_segments(ctx, segs.as_ptr(), 2);
    assert!(buf[mid + 1] > 200);

    // Linear gradient from blue (y=0) to white (y=32) clipped to top half
    cg_context_save_gstate(ctx);
    cg_context_clip_to_rect(
        ctx,
        CGRect {
            origin: CGPoint { x: 0.0, y: 16.0 },
            size: CGSize { width: 32.0, height: 16.0 },
        },
    );
    let comps: [f64; 8] = [0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0, 1.0];
    let locs: [f64; 2] = [0.0, 1.0];
    let grad = cg_gradient_create_with_color_components(
        core::ptr::null(),
        comps.as_ptr(),
        locs.as_ptr(),
        2,
    );
    assert!(!grad.is_null());
    cg_context_draw_linear_gradient(
        ctx,
        grad,
        CGPoint { x: 0.0, y: 16.0 },
        CGPoint { x: 0.0, y: 32.0 },
        3,
    );
    cg_gradient_release(grad);
    cg_context_restore_gstate(ctx);
    // Top row (mem y=0, CG y=31.5) should be near white
    assert!(buf[0] > 230 && buf[1] > 230 && buf[2] > 230);

    cg_context_release(ctx);
}

#[test]
fn juce_cg_device_space_fill_rects_quad_curve_mask_and_gradient_retain() {
    let mut buf = vec![0u8; 32 * 32 * 4];
    let ctx = cg_bitmap_context_create(buf.as_mut_ptr() as *mut c_void, 32, 32, 8, 32 * 4, core::ptr::null(), 0x2002);
    assert!(!ctx.is_null());

    // Identity device-space conversion
    let sz0 = cg_context_convert_size_to_device_space(ctx, CGSize { width: 1.0, height: 1.0 });
    assert_eq!(sz0.width, 1.0);
    assert_eq!(sz0.height, 1.0);

    // Flipped + translated CTM
    cg_context_save_gstate(ctx);
    cg_context_translate_ctm(ctx, 4.0, 32.0);
    cg_context_scale_ctm(ctx, 1.0, -1.0);
    let sz1 = cg_context_convert_size_to_device_space(ctx, CGSize { width: 1.0, height: 1.0 });
    assert!((sz1.width - 1.0).abs() < 1e-6);
    assert!((sz1.height - (-1.0)).abs() < 1e-6);
    let t = cg_context_get_user_space_to_device_space_transform(ctx);
    assert!((t.tx - 4.0).abs() < 1e-6);
    assert!((t.ty - 32.0).abs() < 1e-6);
    assert!((t.d - (-1.0)).abs() < 1e-6);

    // Clip bbox transforms back to user space
    let bb = cg_context_get_clip_bounding_box(ctx);
    assert!((bb.origin.x - (-4.0)).abs() < 1e-6);
    assert!((bb.size.width - 32.0).abs() < 1e-6);
    assert!((bb.size.height - 32.0).abs() < 1e-6);
    cg_context_restore_gstate(ctx);

    // CGContextFillRects
    cg_context_set_rgb_fill_color(ctx, 1.0, 0.0, 0.0, 1.0);
    let rects = [
        CGRect { origin: CGPoint { x: 2.0, y: 2.0 }, size: CGSize { width: 4.0, height: 4.0 } },
        CGRect { origin: CGPoint { x: 10.0, y: 10.0 }, size: CGSize { width: 4.0, height: 4.0 } },
    ];
    cg_context_fill_rects(ctx, rects.as_ptr(), rects.len());
    // Pixel (3, 3) in CG coords -> mem y = 31 - 3 = 28, x = 3
    let idx = (28 * 32 + 3) * 4;
    assert_eq!(buf[idx + 2], 255); // R in BGRA
    assert_eq!(buf[idx + 3], 255); // A

    // Quad curve converts cleanly to cubic and fills
    cg_context_begin_path(ctx);
    cg_context_move_to_point(ctx, 16.0, 16.0);
    cg_context_add_quad_curve_to_point(ctx, 20.0, 28.0, 28.0, 16.0);
    cg_context_close_path(ctx);
    cg_context_fill_path(ctx);

    // CGGradientRetain keeps gradient alive across extra release
    let comps: [f64; 8] = [0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0, 1.0];
    let grad = cg_gradient_create_with_color_components(core::ptr::null(), comps.as_ptr(), core::ptr::null(), 2);
    assert_eq!(cg_gradient_retain(grad), grad);
    cg_gradient_release(grad);
    cg_gradient_release(grad);

    // CGContextClipToMask modulates fill alpha
    let mask_bytes = [0u8, 255u8];
    let dp = cg_data_provider_create_with_data(core::ptr::null_mut(), mask_bytes.as_ptr(), mask_bytes.len(), core::ptr::null());
    let mask_img = cg_image_create(2, 1, 8, 8, 2, core::ptr::null(), 0, dp, core::ptr::null(), false, 0);
    cg_data_provider_release(dp);
    cg_context_save_gstate(ctx);
    let mut masked_buf = vec![0u8; 4 * 4 * 4];
    let mctx = cg_bitmap_context_create(masked_buf.as_mut_ptr() as *mut c_void, 4, 4, 8, 16, core::ptr::null(), 0x2002);
    cg_context_clip_to_mask(mctx, CGRect { origin: CGPoint { x: 0.0, y: 0.0 }, size: CGSize { width: 4.0, height: 4.0 } }, mask_img);
    cg_context_set_rgb_fill_color(mctx, 0.0, 1.0, 0.0, 1.0);
    cg_context_fill_rect(mctx, CGRect { origin: CGPoint { x: 0.0, y: 0.0 }, size: CGSize { width: 4.0, height: 4.0 } });
    // Left half masked out, right half painted green
    assert_eq!(masked_buf[3], 0);
    assert_eq!(masked_buf[3 * 4 + 1], 255);
    cg_context_release(mctx);
    cg_image_release(mask_img);
    cg_context_restore_gstate(ctx);

    cg_context_release(ctx);
}

#[test]
fn cg_clipped_fill_clear_path_and_fast_1to1_draw_image() {
    let w = 8usize;
    let h = 8usize;
    let mut buf = vec![0x10u8; w * h * 4];
    for px in buf.chunks_exact_mut(4) {
        px.copy_from_slice(&[0x10, 0x20, 0x30, 0xFF]); // B=16 G=32 R=48 A=255
    }
    let ctx = cg_bitmap_context_create(buf.as_mut_ptr() as *mut c_void, w, h, 8, w * 4, core::ptr::null(), 0x2002);

    // Clip to bottom-up (2, 2, 4, 4) => top-down rows 2..6, cols 2..6
    cg_context_save_gstate(ctx);
    cg_context_clip_to_rect(ctx, CGRect { origin: CGPoint { x: 2.0, y: 2.0 }, size: CGSize { width: 4.0, height: 4.0 } });

    // 1. Opaque fill covers full canvas, clipped to 2..6 x 2..6
    cg_context_set_rgb_fill_color(ctx, 1.0, 0.0, 0.0, 1.0); // Red -> BGRA [0,0,255,255]
    cg_context_fill_rect(ctx, CGRect { origin: CGPoint { x: 0.0, y: 0.0 }, size: CGSize { width: 8.0, height: 8.0 } });
    assert_eq!(&buf[0..4], &[0x10, 0x20, 0x30, 0xFF]); // outside clip untouched
    assert_eq!(&buf[(2 * w + 2) * 4..(2 * w + 2) * 4 + 4], &[0, 0, 255, 255]); // inside clip red

    // 2. Translucent SourceOver blue (a=0.5 -> sa_u=128, inv_a=127) over red -> BGRA [128, 0, 127, 255]
    cg_context_set_rgb_fill_color(ctx, 0.0, 0.0, 1.0, 0.5);
    cg_context_fill_rect(ctx, CGRect { origin: CGPoint { x: 0.0, y: 0.0 }, size: CGSize { width: 8.0, height: 8.0 } });
    let p = &buf[(3 * w + 3) * 4..(3 * w + 3) * 4 + 4];
    assert_eq!(p[0], 128);
    assert_eq!(p[1], 0);
    assert_eq!(p[2], 127);
    assert_eq!(p[3], 255);

    // 3. Clipped clear_rect zeroes inside clip, leaves outside intact
    cg_context_clear_rect(ctx, CGRect { origin: CGPoint { x: 0.0, y: 0.0 }, size: CGSize { width: 8.0, height: 8.0 } });
    assert_eq!(&buf[0..4], &[0x10, 0x20, 0x30, 0xFF]);
    assert_eq!(&buf[(4 * w + 4) * 4..(4 * w + 4) * 4 + 4], &[0, 0, 0, 0]);

    // 4. Clipped path fill (green)
    cg_context_set_rgb_fill_color(ctx, 0.0, 1.0, 0.0, 1.0);
    cg_context_begin_path(ctx);
    cg_context_add_rect(ctx, CGRect { origin: CGPoint { x: 0.0, y: 0.0 }, size: CGSize { width: 8.0, height: 8.0 } });
    cg_context_fill_path(ctx);
    assert_eq!(&buf[0..4], &[0x10, 0x20, 0x30, 0xFF]);
    assert_eq!(&buf[(5 * w + 5) * 4..(5 * w + 5) * 4 + 4], &[0, 255, 0, 255]);

    // 5a. Fast 1:1 opaque BGRA (0x2006) draw_image -> forces A=0xFF on 0x2002 dst
    let src_opaque: Vec<u8> = [200u8, 100, 50, 0].repeat(w * h);
    let dp1 = cg_data_provider_create_with_data(core::ptr::null_mut(), src_opaque.as_ptr(), src_opaque.len(), core::ptr::null());
    let img_opaque = cg_image_create(w, h, 8, 32, w * 4, core::ptr::null(), 0x2006, dp1, core::ptr::null(), false, 0);
    cg_data_provider_release(dp1);
    cg_context_draw_image(ctx, CGRect { origin: CGPoint { x: 0.0, y: 0.0 }, size: CGSize { width: 8.0, height: 8.0 } }, img_opaque);
    assert_eq!(&buf[0..4], &[0x10, 0x20, 0x30, 0xFF]);
    assert_eq!(&buf[(2 * w + 2) * 4..(2 * w + 2) * 4 + 4], &[200, 100, 50, 0xFF]);
    cg_image_release(img_opaque);

    // 5b. Fast 1:1 premul BGRA (0x2002) draw_image -> blends cleanly
    let src_pm: Vec<u8> = [0u8, 128, 0, 128].repeat(w * h); // 50% green premul over [200,100,50,255]
    let dp2 = cg_data_provider_create_with_data(core::ptr::null_mut(), src_pm.as_ptr(), src_pm.len(), core::ptr::null());
    let img_pm = cg_image_create(w, h, 8, 32, w * 4, core::ptr::null(), 0x2002, dp2, core::ptr::null(), false, 0);
    cg_data_provider_release(dp2);
    cg_context_draw_image(ctx, CGRect { origin: CGPoint { x: 0.0, y: 0.0 }, size: CGSize { width: 8.0, height: 8.0 } }, img_pm);
    assert_eq!(&buf[0..4], &[0x10, 0x20, 0x30, 0xFF]);
    let p2 = &buf[(2 * w + 2) * 4..(2 * w + 2) * 4 + 4];
    assert_eq!(p2[0], 100); // (200 * 127 + 127) / 255 = 100
    assert_eq!(p2[1], 178); // 128 + (100 * 127 + 127) / 255 = 178
    assert_eq!(p2[2], 25);  // (50 * 127 + 127) / 255 = 25
    assert_eq!(p2[3], 255);
    cg_image_release(img_pm);

    cg_context_restore_gstate(ctx);
    cg_context_release(ctx);
}

#[test]
fn cg_fast_glyph_blit_and_translucent_1to1_draw_image() {
    let w = 8usize;
    let h = 8usize;
    let mut buf = vec![0u8; w * h * 4];
    for px in buf.chunks_exact_mut(4) {
        px.copy_from_slice(&[20, 40, 60, 0xFF]);
    }
    let ctx = cg_bitmap_context_create(buf.as_mut_ptr() as *mut c_void, w, h, 8, w * 4, core::ptr::null(), 0x2002);
    cg_context_save_gstate(ctx);
    // Clip to bottom-up (2, 2, 4, 4) => top-down rows 2..6, cols 2..6
    cg_context_clip_to_rect(ctx, CGRect { origin: CGPoint { x: 2.0, y: 2.0 }, size: CGSize { width: 4.0, height: 4.0 } });

    // 1. Clipped 8-bit glyph blit with solid white fill
    let glyph = [255u8, 128, 0, 255, 128, 0, 255, 128, 0, 255, 128, 0, 255, 128, 0, 255];
    cg_context_set_rgb_fill_color(ctx, 1.0, 1.0, 1.0, 1.0);
    draw_glyph_bitmap_to_ctx(ctx, CGPoint { x: 1.0, y: 6.0 }, glyph.as_ptr(), 4, 4, 4, 2, 0, 0);
    // (1, 2) is outside clip -> untouched
    assert_eq!(&buf[(2 * w + 1) * 4..(2 * w + 1) * 4 + 4], &[20, 40, 60, 0xFF]);
    // (2, 2) had cov=128 over [20, 40, 60, 255]
    let gp = &buf[(2 * w + 2) * 4..(2 * w + 2) * 4 + 4];
    assert_eq!(gp[0], 138); // (255*128 + 20*127 + 127)/255 = 138
    assert_eq!(gp[1], 148);
    assert_eq!(gp[2], 158);
    assert_eq!(gp[3], 255);

    // 2. Translucent 1:1 32Little BGRA opaque image with global alpha 0.5 (ga_u=128, inv_a=127)
    let src_opaque: Vec<u8> = [200u8, 100, 0, 0].repeat(w * h);
    let dp = cg_data_provider_create_with_data(core::ptr::null_mut(), src_opaque.as_ptr(), src_opaque.len(), core::ptr::null());
    let img = cg_image_create(w, h, 8, 32, w * 4, core::ptr::null(), 0x2006, dp, core::ptr::null(), false, 0);
    cg_data_provider_release(dp);
    cg_context_set_alpha(ctx, 0.5);
    cg_context_draw_image(ctx, CGRect { origin: CGPoint { x: 0.0, y: 0.0 }, size: CGSize { width: 8.0, height: 8.0 } }, img);
    // Outside clip untouched
    assert_eq!(&buf[0..4], &[20, 40, 60, 0xFF]);
    // (5, 5) is inside clip and was NOT touched by the glyph at x=1..5, y=2..6, so it was [20, 40, 60, 255]
    let ip = &buf[(5 * w + 5) * 4..(5 * w + 5) * 4 + 4];
    assert_eq!(ip[0], 110); // (200*128 + 20*127 + 127)/255
    assert_eq!(ip[1], 70);  // (100*128 + 40*127 + 127)/255
    assert_eq!(ip[2], 30);  // (0*128 + 60*127 + 127)/255
    assert_eq!(ip[3], 255);
    cg_image_release(img);

    cg_context_restore_gstate(ctx);
    cg_context_release(ctx);
}

#[test]
fn cg_context_clip_full_opacity_and_eo_clip_cutout() {
    let w = 16usize;
    let h = 16usize;
    let mut buf = vec![0u8; w * h * 4];
    let ctx = cg_bitmap_context_create(buf.as_mut_ptr() as *mut c_void, w, h, 8, w * 4, core::ptr::null(), 0x2002);

    // 1. Non-zero clip path should produce full-opacity (255) mask, not 1/255.
    cg_context_save_gstate(ctx);
    cg_context_begin_path(ctx);
    cg_context_add_rect(ctx, CGRect { origin: CGPoint { x: 2.0, y: 2.0 }, size: CGSize { width: 12.0, height: 12.0 } });
    cg_context_clip(ctx);
    cg_context_set_rgb_fill_color(ctx, 0.0, 0.8, 0.6, 1.0);
    cg_context_fill_rect(ctx, CGRect { origin: CGPoint { x: 0.0, y: 0.0 }, size: CGSize { width: 16.0, height: 16.0 } });
    // Center (8, 8) -> mem row 7, col 8
    let center = &buf[(7 * w + 8) * 4..(7 * w + 8) * 4 + 4];
    assert!(center[1] >= 200, "expected bright green channel under CGContextClip, got {center:?}");
    assert!(center[3] >= 250, "expected full alpha under CGContextClip, got {center:?}");
    // Outside corner (0, 0) untouched
    assert_eq!(&buf[0..4], &[0, 0, 0, 0]);
    cg_context_restore_gstate(ctx);

    // 2. Even-odd clip with concentric rects leaves inner hole unclipped
    buf.fill(0);
    cg_context_save_gstate(ctx);
    cg_context_begin_path(ctx);
    cg_context_add_rect(ctx, CGRect { origin: CGPoint { x: 1.0, y: 1.0 }, size: CGSize { width: 14.0, height: 14.0 } });
    cg_context_add_rect(ctx, CGRect { origin: CGPoint { x: 5.0, y: 5.0 }, size: CGSize { width: 6.0, height: 6.0 } });
    cg_context_eo_clip(ctx);
    cg_context_set_rgb_fill_color(ctx, 1.0, 1.0, 1.0, 1.0);
    cg_context_fill_rect(ctx, CGRect { origin: CGPoint { x: 0.0, y: 0.0 }, size: CGSize { width: 16.0, height: 16.0 } });
    let ring = &buf[(13 * w + 2) * 4..(13 * w + 2) * 4 + 4]; // CG (2, 2) inside outer, outside inner
    let hole = &buf[(7 * w + 8) * 4..(7 * w + 8) * 4 + 4];   // CG (8, 8) inside inner hole
    assert_eq!(ring, &[255, 255, 255, 255]);
    assert_eq!(hole, &[0, 0, 0, 0]);
    cg_context_restore_gstate(ctx);

    cg_context_release(ctx);
}

#[test]
fn cg_unpack_pixel_premul_supports_24bit_rgb() {
    let px_big = [10u8, 20, 30];
    let c_big = unpack_pixel_premul(&px_big, 3, 0);
    assert!((c_big[0] - 10.0 / 255.0).abs() < 1e-6);
    assert!((c_big[1] - 20.0 / 255.0).abs() < 1e-6);
    assert!((c_big[2] - 30.0 / 255.0).abs() < 1e-6);
    assert_eq!(c_big[3], 1.0);

    let px_lit = [30u8, 20, 10];
    let c_lit = unpack_pixel_premul(&px_lit, 3, 0x2000);
    assert!((c_lit[0] - 10.0 / 255.0).abs() < 1e-6);
    assert!((c_lit[1] - 20.0 / 255.0).abs() < 1e-6);
    assert!((c_lit[2] - 30.0 / 255.0).abs() < 1e-6);
    assert_eq!(c_lit[3], 1.0);
}

#[test]
fn cg_objects_refcount_and_invalidate_magic_safely() {
    // CGContext retain/release
    let mut buf = vec![0u8; 4 * 4 * 4];
    let ctx = cg_bitmap_context_create(buf.as_mut_ptr() as *mut c_void, 4, 4, 8, 16, core::ptr::null(), 0x2002);
    assert!(!ctx.is_null());
    assert_eq!(cg_context_retain(ctx), ctx);
    cg_context_release(ctx);
    // Context must still be alive after first release.
    assert_eq!(cg_bitmap_context_get_width(ctx), 4);
    assert_eq!(cg_bitmap_context_get_height(ctx), 4);
    cg_context_release(ctx);

    // CGDataProvider retain/release
    let bytes = [1u8, 2, 3, 4];
    let dp = cg_data_provider_create_with_data(core::ptr::null_mut(), bytes.as_ptr(), bytes.len(), core::ptr::null());
    assert!(!dp.is_null());
    assert_eq!(cg_data_provider_retain(dp), dp);
    cg_data_provider_release(dp);
    assert_eq!(data_provider_bytes(dp), Some(bytes.to_vec()));
    cg_data_provider_release(dp);

    // CGPattern retain/release
    let cbs = CGPatternCallbacks { version: 0, draw_pattern: None, release_info: None };
    let pat = cg_pattern_create(
        core::ptr::null_mut(),
        CGRect { origin: CGPoint { x: 0.0, y: 0.0 }, size: CGSize { width: 4.0, height: 4.0 } },
        CG_AFFINE_TRANSFORM_IDENTITY,
        4.0,
        4.0,
        0,
        true,
        &raw const cbs,
    );
    assert!(!pat.is_null());
    assert_eq!(cg_pattern_retain(pat), pat);
    cg_pattern_release(pat);
    cg_pattern_release(pat);

    // CGDisplayMode retain/release
    let mode = cg_display_copy_display_mode(1);
    assert!(!mode.is_null());
    let w = cg_display_mode_get_width(mode);
    assert_eq!(cg_display_mode_retain(mode), mode);
    cg_display_mode_release(mode);
    assert_eq!(cg_display_mode_get_width(mode), w);
    cg_display_mode_release(mode);
}
