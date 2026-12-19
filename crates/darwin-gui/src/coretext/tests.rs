use super::*;
use crate::coregraphics::{
    CG_POINT_ZERO, K_IOSURFACE_KEY_PTRS, cg_bitmap_context_create,
    cg_bitmap_context_get_data, cg_color_get_components, cg_color_get_constant_color,
    cg_context_release, cg_context_set_fill_color_with_color,
    cg_context_set_rgb_fill_color, cg_context_set_text_position,
};

#[test]
fn ct_font_create_path_for_glyph_yields_outline_for_qt_addtext() {
    use crate::coregraphics::{
        CGAffineTransform, CGPathElement, cg_path_apply, cg_path_is_empty, cg_path_release,
    };
    assert_eq!(cg_path_is_empty(core::ptr::null()), 1);
    cg_path_apply(core::ptr::null(), core::ptr::null_mut(), None);

    extern "C" fn collect(info: *mut c_void, el: *const CGPathElement) {
        let v = unsafe { &mut *(info as *mut Vec<(i32, CGPoint)>) };
        let e = unsafe { &*el };
        let p = if e.ty == 4 {
            CGPoint::default()
        } else {
            let n = match e.ty {
                2 => 1,
                3 => 2,
                _ => 0,
            };
            unsafe { *e.points.add(n) }
        };
        v.push((e.ty, p));
    }

    let font = ct_font_create_with_name(core::ptr::null(), 18.0, core::ptr::null());
    let chars: [u16; 1] = [b'A' as u16];
    let mut glyphs: [u16; 1] = [0];
    let _ = ct_font_get_glyphs_for_chars(font, chars.as_ptr(), glyphs.as_mut_ptr(), 1);
    if !ft_api().is_some_and(|f| f.outline_decompose.is_some()) || glyphs[0] == 0 {
        return;
    }

    let path = ct_font_create_path_for_glyph(font, glyphs[0], core::ptr::null());
    assert!(!path.is_null());
    assert_eq!(cg_path_is_empty(path), 0);
    let mut els: Vec<(i32, CGPoint)> = Vec::new();
    cg_path_apply(path, (&raw mut els) as *mut c_void, Some(collect));
    assert_eq!(els[0].0, 0);
    assert!(els.iter().any(|e| e.0 == 4));
    assert!(els.len() > 3);
    for (_, p) in &els {
        assert!(p.x >= -1.0 && p.x <= 19.0, "x out of range: {}", p.x);
        assert!(p.y >= -6.0 && p.y <= 19.0, "y out of range: {}", p.y);
    }
    let max_y = els.iter().map(|e| e.1.y).fold(f64::NEG_INFINITY, f64::max);
    assert!(max_y > 5.0, "expected y-up outline, max_y={max_y}");
    cg_path_release(path);

    let flip = CGAffineTransform {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: -1.0,
        tx: 0.0,
        ty: 0.0,
    };
    let path2 = ct_font_create_path_for_glyph(font, glyphs[0], &raw const flip);
    let mut els2: Vec<(i32, CGPoint)> = Vec::new();
    cg_path_apply(path2, (&raw mut els2) as *mut c_void, Some(collect));
    let max_y2 = els2.iter().map(|e| e.1.y).fold(f64::NEG_INFINITY, f64::max);
    assert!(max_y2 < 1.0, "expected flipped outline, max_y={max_y2}");
    cg_path_release(path2);
}

#[test]
fn freetype_maps_and_rasterizes_glyph_into_bitmap_context() {
    let font = ct_font_create_with_name(core::ptr::null(), 18.0, core::ptr::null());
    assert!(!font.is_null());
    assert!(ct_font_get_ascent(font) > 5.0);
    assert!(ct_font_get_descent(font) >= 0.0);

    let chars: [u16; 1] = [b'A' as u16];
    let mut glyphs: [u16; 1] = [0];
    let ok = ct_font_get_glyphs_for_chars(font, chars.as_ptr(), glyphs.as_mut_ptr(), 1);
    if ft_api().is_some() {
        assert_eq!(ok, 1);
        assert_ne!(glyphs[0], 0);
    }

    let mut adv = CGSize::default();
    let total = ct_font_get_advances_for_glyphs(font, 0, glyphs.as_ptr(), &raw mut adv, 1);
    assert!(total > 3.0);

    // Verify CGColorGetConstantColor(*kCGColorWhite) -> [1, 1, 1, 1]
    let white = cg_color_get_constant_color(K_IOSURFACE_KEY_PTRS[9].0);
    let comps = unsafe { core::slice::from_raw_parts(cg_color_get_components(white), 4) };
    assert_eq!(comps, &[1.0, 1.0, 1.0, 1.0]);

    let ctx = cg_bitmap_context_create(core::ptr::null_mut(), 32, 32, 8, 0, core::ptr::null(), 0);
    cg_context_set_rgb_fill_color(ctx, 1.0, 1.0, 1.0, 1.0);
    let pos = CGPoint { x: 4.0, y: 8.0 };
    ct_font_draw_glyphs(font, glyphs.as_ptr(), &raw const pos, 1, ctx);
    let data = cg_bitmap_context_get_data(ctx) as *const u8;
    let slice = unsafe { core::slice::from_raw_parts(data, 32 * 32 * 4) };
    let non_zero = slice.iter().filter(|&&b| b != 0).count();
    if ft_api().is_some() {
        assert!(non_zero > 10, "expected rasterized pixels for 'A', got {non_zero}");
    }
    cg_context_release(ctx);

    // Verify Qt's exact QCoreTextFontEngine::imageForGlyph sequence:
    // CGContextSetFillColorWithColor(white) + CGContextSetTextPosition(ctx, x, y) + CTFontDrawGlyphs(&CGPointZero)
    let qt_ctx = cg_bitmap_context_create(core::ptr::null_mut(), 32, 32, 8, 0, core::ptr::null(), 0);
    cg_context_set_fill_color_with_color(qt_ctx, white);
    cg_context_set_text_position(qt_ctx, 4.0, 8.0);
    ct_font_draw_glyphs(font, glyphs.as_ptr(), &raw const CG_POINT_ZERO, 1, qt_ctx);
    let qdata = cg_bitmap_context_get_data(qt_ctx) as *const u8;
    let qslice = unsafe { core::slice::from_raw_parts(qdata, 32 * 32 * 4) };
    let qnon_zero = qslice.iter().filter(|&&b| b != 0).count();
    if ft_api().is_some() {
        assert_eq!(qnon_zero, non_zero, "text_position + kCGColorWhite must match explicit white + pos");
    }
    cg_context_release(qt_ctx);
}

#[test]
fn ct_line_metrics_and_draw_with_attr_bridge() {
    fn mock_attr_reader(
        ptr: *const c_void,
    ) -> Option<(Option<String>, Option<*const c_void>, Option<[f64; 4]>)> {
        if ptr.is_null() {
            None
        } else {
            Some((Some("Hi".to_string()), None, Some([1.0, 1.0, 1.0, 1.0])))
        }
    }
    crate::coregraphics::set_cf_attr_bridge(crate::coregraphics::CfAttrBridge {
        read_attr_string: mock_attr_reader,
    });

    let sentinel = 0x1000_0000usize as *const c_void;
    let line = ct_line_create_with_attributed_string(sentinel);
    assert!(!line.is_null());

    let mut asc = 0.0;
    let mut desc = 0.0;
    let mut lead = 0.0;
    let w = ct_line_get_typographic_bounds(line, &raw mut asc, &raw mut desc, &raw mut lead);
    assert!(w > 2.0);
    assert!(asc > 5.0);
    assert!(desc >= 0.0);

    let bounds = ct_line_get_bounds_with_options(line, 0);
    assert!((bounds.size.width - w).abs() < 1e-6);
    assert!(bounds.size.height > 5.0);

    let ctx = cg_bitmap_context_create(core::ptr::null_mut(), 48, 32, 8, 0, core::ptr::null(), 0);
    cg_context_set_text_position(ctx, 4.0, 10.0);
    ct_line_draw(line, ctx);
    let data = cg_bitmap_context_get_data(ctx) as *const u8;
    let slice = unsafe { core::slice::from_raw_parts(data, 48 * 32 * 4) };
    if ft_api().is_some() {
        assert!(slice.iter().filter(|&&b| b != 0).count() > 5);
    }
    cg_context_release(ctx);
}

#[test]
fn ct_run_glyph_positions_advances_and_cg_show_glyphs() {
    let font = ct_font_create_with_name(core::ptr::null(), 14.0, core::ptr::null());
    let chars: [u16; 3] = [b'A' as u16, b'B' as u16, b'C' as u16];
    let mut glyphs = [0u16; 3];
    let _ = ct_font_get_glyphs_for_chars(font, chars.as_ptr(), glyphs.as_mut_ptr(), 3);
    let mut advs = [CGSize::default(); 3];
    let _ = ct_font_get_advances_for_glyphs(font, 0, glyphs.as_ptr(), advs.as_mut_ptr(), 3);
    let positions = [
        CGPoint { x: 0.0, y: 0.0 },
        CGPoint { x: advs[0].width, y: 0.0 },
        CGPoint { x: advs[0].width + advs[1].width, y: 0.0 },
    ];

    // Build a CtLineObj directly to verify CTRun* & CTLineGetStringRange
    let line = Box::into_raw(Box::new(CtLineObj {
        magic: CT_LINE_MAGIC,
        text: "ABC".to_string(),
        glyphs: glyphs.to_vec(),
        positions: positions.to_vec(),
        advances: advs.to_vec(),
        font,
        fg_rgba: None,
        fg_cg_color: core::ptr::null_mut(),
        width: advs.iter().map(|a| a.width).sum(),
        ascent: 11.0,
        descent: 3.0,
        leading: 0.0,
    })) as *mut c_void;

    let sr = ct_line_get_string_range(line);
    assert_eq!(sr.location, 0);
    assert_eq!(sr.length, 3);
    assert_eq!(ct_run_get_glyph_count(line), 3);
    assert!(!ct_run_get_glyphs_ptr(line).is_null());
    assert!(!ct_run_get_positions_ptr(line).is_null());
    assert!(!ct_run_get_advances_ptr(line).is_null());

    let mut out_g = [0u16; 3];
    ct_run_get_glyphs(line, CFRangeCt { location: 0, length: 0 }, out_g.as_mut_ptr());
    assert_eq!(out_g, glyphs);
    let mut out_p = [CGPoint::default(); 2];
    ct_run_get_positions(line, CFRangeCt { location: 1, length: 2 }, out_p.as_mut_ptr());
    assert!((out_p[0].x - positions[1].x).abs() < 1e-6);
    let mut out_a = [CGSize::default(); 3];
    ct_run_get_advances(line, CFRangeCt { location: 0, length: 3 }, out_a.as_mut_ptr());
    assert!((out_a[2].width - advs[2].width).abs() < 1e-6);

    // CGContextSetFont + CGContextSetFontSize + CGContextShowGlyphsAtPositions
    let cg_font = ct_font_copy_graphics_font(font, core::ptr::null());
    assert!(!cg_font.is_null());
    let ctx = cg_bitmap_context_create(core::ptr::null_mut(), 64, 32, 8, 0, core::ptr::null(), 0);
    crate::coregraphics::cg_context_set_font(ctx, cg_font);
    crate::coregraphics::cg_context_set_font_size(ctx, 14.0);
    cg_context_set_rgb_fill_color(ctx, 1.0, 1.0, 1.0, 1.0);
    cg_context_set_text_position(ctx, 4.0, 10.0);
    crate::coregraphics::cg_context_show_glyphs_at_positions(ctx, glyphs.as_ptr(), positions.as_ptr(), 3);
    let data = cg_bitmap_context_get_data(ctx) as *const u8;
    let slice = unsafe { core::slice::from_raw_parts(data, 64 * 32 * 4) };
    if ft_api().is_some() {
        assert!(slice.iter().filter(|&&b| b != 0).count() > 5);
    }
    cg_context_release(ctx);
}

#[test]
fn ct_font_glyph_cache_renders_repeated_glyphs() {
    if ft_api().is_none() {
        return;
    }
    let font = ct_font_create_with_name(core::ptr::null(), 14.0, core::ptr::null());
    let chars: [u16; 2] = [b'H' as u16, b'i' as u16];
    let mut glyphs = [0u16; 2];
    let _ = ct_font_get_glyphs_for_chars(font, chars.as_ptr(), glyphs.as_mut_ptr(), 2);
    let positions = [CGPoint { x: 0.0, y: 0.0 }, CGPoint { x: 10.0, y: 0.0 }];

    let mut buf1 = vec![0u8; 32 * 24 * 4];
    let ctx1 = cg_bitmap_context_create(buf1.as_mut_ptr() as *mut c_void, 32, 24, 8, 32 * 4, core::ptr::null(), 0x2002);
    cg_context_set_rgb_fill_color(ctx1, 1.0, 1.0, 1.0, 1.0);
    ct_font_draw_glyphs(font, glyphs.as_ptr(), positions.as_ptr(), 2, ctx1);
    cg_context_release(ctx1);

    let mut buf2 = vec![0u8; 32 * 24 * 4];
    let ctx2 = cg_bitmap_context_create(buf2.as_mut_ptr() as *mut c_void, 32, 24, 8, 32 * 4, core::ptr::null(), 0x2002);
    cg_context_set_rgb_fill_color(ctx2, 1.0, 1.0, 1.0, 1.0);
    ct_font_draw_glyphs(font, glyphs.as_ptr(), positions.as_ptr(), 2, ctx2);
    cg_context_release(ctx2);

    assert!(buf1.iter().any(|&b| b != 0));
    assert_eq!(buf1, buf2);
}
