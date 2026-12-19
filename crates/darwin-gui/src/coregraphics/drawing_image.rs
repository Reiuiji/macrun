use super::*;

pub extern "C" fn cg_context_add_lines(ctx: *mut c_void, points: *const CGPoint, count: usize) {
    let Some(c) = (unsafe { as_bitmap_ctx(ctx) }) else {
        return;
    };
    if points.is_null() || count == 0 {
        return;
    }
    let slice = unsafe { core::slice::from_raw_parts(points, count.min(65536)) };
    c.path_elems.push((0, [slice[0], CG_POINT_ZERO, CG_POINT_ZERO]));
    for &pt in &slice[1..] {
        c.path_elems.push((1, [pt, CG_POINT_ZERO, CG_POINT_ZERO]));
    }
    c.path_cur_pt = slice.last().copied();
}

pub extern "C" fn cg_context_add_curve_to_point(
    ctx: *mut c_void,
    cp1x: f64,
    cp1y: f64,
    cp2x: f64,
    cp2y: f64,
    x: f64,
    y: f64,
) {
    if let Some(c) = unsafe { as_bitmap_ctx(ctx) } {
        let p1 = CGPoint { x: cp1x, y: cp1y };
        let p2 = CGPoint { x: cp2x, y: cp2y };
        let end = CGPoint { x, y };
        c.path_elems.push((3, [p1, p2, end]));
        c.path_cur_pt = Some(end);
    }
}

pub extern "C" fn cg_context_add_quad_curve_to_point(
    ctx: *mut c_void,
    cpx: f64,
    cpy: f64,
    x: f64,
    y: f64,
) {
    let p0 = unsafe { as_bitmap_ctx(ctx) }
        .and_then(|c| c.path_cur_pt)
        .unwrap_or(CGPoint { x: cpx, y: cpy });
    let cp1x = p0.x + (2.0 / 3.0) * (cpx - p0.x);
    let cp1y = p0.y + (2.0 / 3.0) * (cpy - p0.y);
    let cp2x = x + (2.0 / 3.0) * (cpx - x);
    let cp2y = y + (2.0 / 3.0) * (cpy - y);
    cg_context_add_curve_to_point(ctx, cp1x, cp1y, cp2x, cp2y, x, y);
}

pub extern "C" fn cg_context_fill_rects(ctx: *mut c_void, rects: *const CGRect, count: usize) {
    if rects.is_null() || count == 0 {
        return;
    }
    let n = count.min(65536);
    for i in 0..n {
        cg_context_fill_rect(ctx, unsafe { *rects.add(i) });
    }
}

pub extern "C" fn cg_context_draw_tiled_image(ctx: *mut c_void, rect: CGRect, image: *const c_void) {
    if rect.size.width <= 0.5 || rect.size.height <= 0.5 || image.is_null() {
        return;
    }
    let clip = cg_context_get_clip_bounding_box(ctx);
    let tw = rect.size.width;
    let th = rect.size.height;
    let start_x = rect.origin.x + ((clip.origin.x - rect.origin.x) / tw).floor() * tw;
    let start_y = rect.origin.y + ((clip.origin.y - rect.origin.y) / th).floor() * th;
    let end_x = clip.origin.x + clip.size.width;
    let end_y = clip.origin.y + clip.size.height;
    let mut drawn = 0usize;
    let mut y = start_y;
    while y < end_y && drawn < 256 {
        let mut x = start_x;
        while x < end_x && drawn < 256 {
            cg_context_draw_image(
                ctx,
                CGRect {
                    origin: CGPoint { x, y },
                    size: CGSize { width: tw, height: th },
                },
                image,
            );
            drawn += 1;
            x += tw;
        }
        y += th;
    }
}

pub extern "C" fn cg_context_show_glyphs_at_positions(
    ctx: *mut c_void,
    glyphs: *const u16,
    positions: *const CGPoint,
    count: usize,
) {
    if glyphs.is_null() || positions.is_null() || count == 0 {
        return;
    }
    let Some(c) = (unsafe { as_bitmap_ctx(ctx) }) else {
        return;
    };
    let cg_font = c.cg_font;
    let font_size = c.font_size;
    crate::coretext::ct_font_draw_glyphs_from_cg(cg_font, font_size, glyphs, positions, count, ctx);
}

pub extern "C" fn cg_context_add_arc(
    ctx: *mut c_void,
    x: f64,
    y: f64,
    radius: f64,
    start_angle: f64,
    end_angle: f64,
    clockwise: c_int,
) {
    let Some(c) = (unsafe { as_bitmap_ctx(ctx) }) else {
        return;
    };
    if radius <= 0.0 || !radius.is_finite() {
        return;
    }
    let mut sweep = end_angle - start_angle;
    let tau = core::f64::consts::TAU;
    if clockwise != 0 {
        while sweep > 0.0 {
            sweep -= tau;
        }
        if sweep < -tau {
            sweep = -tau;
        }
    } else {
        while sweep < 0.0 {
            sweep += tau;
        }
        if sweep > tau {
            sweep = tau;
        }
    }
    let steps = ((sweep.abs() / (core::f64::consts::PI / 16.0)).ceil() as usize).clamp(4, 64);
    let sx = x + radius * start_angle.cos();
    let sy = y + radius * start_angle.sin();
    let start_pt = CGPoint { x: sx, y: sy };
    if c.path_cur_pt.is_none() {
        c.path_elems.push((0, [start_pt, CG_POINT_ZERO, CG_POINT_ZERO]));
    } else {
        c.path_elems.push((1, [start_pt, CG_POINT_ZERO, CG_POINT_ZERO]));
    }
    let mut last_pt = start_pt;
    for i in 1..=steps {
        let ang = start_angle + sweep * (i as f64 / steps as f64);
        last_pt = CGPoint {
            x: x + radius * ang.cos(),
            y: y + radius * ang.sin(),
        };
        c.path_elems.push((1, [last_pt, CG_POINT_ZERO, CG_POINT_ZERO]));
    }
    c.path_cur_pt = Some(last_pt);
}

pub extern "C" fn cg_context_add_arc_to_point(
    ctx: *mut c_void,
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
    radius: f64,
) {
    let Some(c) = (unsafe { as_bitmap_ctx(ctx) }) else {
        return;
    };
    let p0 = c.path_cur_pt.unwrap_or(CGPoint { x: x1, y: y1 });
    let v1x = p0.x - x1;
    let v1y = p0.y - y1;
    let v2x = x2 - x1;
    let v2y = y2 - y1;
    let len1 = (v1x * v1x + v1y * v1y).sqrt();
    let len2 = (v2x * v2x + v2y * v2y).sqrt();
    if radius <= 1e-6 || len1 <= 1e-6 || len2 <= 1e-6 {
        let p1 = CGPoint { x: x1, y: y1 };
        c.path_elems.push((1, [p1, CG_POINT_ZERO, CG_POINT_ZERO]));
        c.path_cur_pt = Some(p1);
        return;
    }
    let u1x = v1x / len1;
    let u1y = v1y / len1;
    let u2x = v2x / len2;
    let u2y = v2y / len2;
    let cross = u1x * u2y - u1y * u2x;
    let dot = (u1x * u2x + u1y * u2y).clamp(-1.0, 1.0);
    if cross.abs() <= 1e-6 {
        let p1 = CGPoint { x: x1, y: y1 };
        c.path_elems.push((1, [p1, CG_POINT_ZERO, CG_POINT_ZERO]));
        c.path_cur_pt = Some(p1);
        return;
    }
    let half_angle = dot.acos() * 0.5;
    let tan_dist = radius / half_angle.tan().max(1e-6);
    let t1 = CGPoint { x: x1 + u1x * tan_dist, y: y1 + u1y * tan_dist };
    let t2 = CGPoint { x: x1 + u2x * tan_dist, y: y1 + u2y * tan_dist };
    let bx = u1x + u2x;
    let by = u1y + u2y;
    let blen = (bx * bx + by * by).sqrt().max(1e-6);
    let cdist = radius / half_angle.sin().max(1e-6);
    let cx = x1 + (bx / blen) * cdist;
    let cy = y1 + (by / blen) * cdist;
    let a1 = (t1.y - cy).atan2(t1.x - cx);
    let a2 = (t2.y - cy).atan2(t2.x - cx);
    let clockwise = if cross > 0.0 { 1 } else { 0 };
    cg_context_add_arc(ctx, cx, cy, radius, a1, a2, clockwise);
}

pub extern "C" fn cg_context_close_path(ctx: *mut c_void) {
    if let Some(c) = unsafe { as_bitmap_ctx(ctx) } {
        c.path_elems.push((4, [CG_POINT_ZERO; 3]));
    }
}

pub extern "C" fn cg_context_draw_path(ctx: *mut c_void, mode: i32) {
    let Some(c) = (unsafe { as_bitmap_ctx(ctx) }) else {
        return;
    };
    if c.data_ptr.is_null() || c.path_elems.is_empty() {
        c.path_elems.clear();
        c.path_cur_pt = None;
        return;
    }
    let subpaths = flatten_path_elems(&c.path_elems, Some(c.ctm), Some(c.height as f64));
    c.path_elems.clear();
    c.path_cur_pt = None;
    match mode {
        0 => fill_subpaths_to_ctx(c, &subpaths, false),
        1 => fill_subpaths_to_ctx(c, &subpaths, true),
        2 => stroke_subpaths_to_ctx(c, &subpaths),
        3 => {
            fill_subpaths_to_ctx(c, &subpaths, false);
            stroke_subpaths_to_ctx(c, &subpaths);
        }
        4 => {
            fill_subpaths_to_ctx(c, &subpaths, true);
            stroke_subpaths_to_ctx(c, &subpaths);
        }
        _ => {}
    }
}

pub extern "C" fn cg_context_fill_path(ctx: *mut c_void) {
    cg_context_draw_path(ctx, 0);
}

pub extern "C" fn cg_context_eo_fill_path(ctx: *mut c_void) {
    cg_context_draw_path(ctx, 1);
}

pub extern "C" fn cg_context_stroke_path(ctx: *mut c_void) {
    cg_context_draw_path(ctx, 2);
}

pub extern "C" fn cg_context_stroke_line_segments(
    ctx: *mut c_void,
    points: *const CGPoint,
    count: usize,
) {
    let Some(c) = (unsafe { as_bitmap_ctx(ctx) }) else {
        return;
    };
    if c.data_ptr.is_null() || points.is_null() || count < 2 {
        return;
    }
    let pairs = (count / 2).min(32768);
    let scale = ((c.ctm.a * c.ctm.a + c.ctm.b * c.ctm.b).sqrt()
        + (c.ctm.c * c.ctm.c + c.ctm.d * c.ctm.d).sqrt())
        * 0.5;
    let half_w = (c.line_width * scale.max(0.5) * 0.5).max(0.5);
    let h = c.height as f64;
    for i in 0..pairs {
        let p0 = unsafe { *points.add(i * 2) };
        let p1 = unsafe { *points.add(i * 2 + 1) };
        let x0 = p0.x * c.ctm.a + p0.y * c.ctm.c + c.ctm.tx;
        let y0 = h - (p0.x * c.ctm.b + p0.y * c.ctm.d + c.ctm.ty);
        let x1 = p1.x * c.ctm.a + p1.y * c.ctm.c + c.ctm.tx;
        let y1 = h - (p1.x * c.ctm.b + p1.y * c.ctm.d + c.ctm.ty);
        stroke_mem_segment(c, x0, y0, x1, y1, half_w);
    }
}

pub extern "C" fn cg_context_draw_linear_gradient(
    ctx: *mut c_void,
    gradient: *const c_void,
    start_point: CGPoint,
    end_point: CGPoint,
    options: u32,
) {
    let (Some(c), Some(grad)) = (unsafe { as_bitmap_ctx(ctx) }, unsafe { as_cg_gradient(gradient) }) else {
        return;
    };
    if c.data_ptr.is_null() || grad.stops.is_empty() {
        return;
    }
    let h = c.height as f64;
    let sx = start_point.x * c.ctm.a + start_point.y * c.ctm.c + c.ctm.tx;
    let sy = h - (start_point.x * c.ctm.b + start_point.y * c.ctm.d + c.ctm.ty);
    let ex = end_point.x * c.ctm.a + end_point.y * c.ctm.c + c.ctm.tx;
    let ey = h - (end_point.x * c.ctm.b + end_point.y * c.ctm.d + c.ctm.ty);
    let dx = ex - sx;
    let dy = ey - sy;
    let len2 = dx * dx + dy * dy;
    if len2 <= 1e-9 {
        return;
    }
    let draw_before = (options & 1) != 0;
    let draw_after = (options & 2) != 0;
    let [x0, y0, x1, y1] = c.clip_mem_rect.unwrap_or([0, 0, c.width, c.height]);
    for py in y0..y1.min(c.height) {
        let cy = py as f64 + 0.5;
        for px in x0..x1.min(c.width) {
            let cx = px as f64 + 0.5;
            let t = ((cx - sx) * dx + (cy - sy) * dy) / len2;
            if (t < 0.0 && !draw_before) || (t > 1.0 && !draw_after) {
                continue;
            }
            let rgba = sample_gradient(&grad.stops, t.clamp(0.0, 1.0));
            blend_ctx_pixel_rgba(c, px, py, rgba, 255);
        }
    }
}

pub extern "C" fn cg_context_draw_radial_gradient(
    ctx: *mut c_void,
    gradient: *const c_void,
    start_center: CGPoint,
    start_radius: f64,
    end_center: CGPoint,
    end_radius: f64,
    options: u32,
) {
    let (Some(c), Some(grad)) = (unsafe { as_bitmap_ctx(ctx) }, unsafe { as_cg_gradient(gradient) }) else {
        return;
    };
    if c.data_ptr.is_null() || grad.stops.is_empty() {
        return;
    }
    let h = c.height as f64;
    let sx = start_center.x * c.ctm.a + start_center.y * c.ctm.c + c.ctm.tx;
    let sy = h - (start_center.x * c.ctm.b + start_center.y * c.ctm.d + c.ctm.ty);
    let ex = end_center.x * c.ctm.a + end_center.y * c.ctm.c + c.ctm.tx;
    let ey = h - (end_center.x * c.ctm.b + end_center.y * c.ctm.d + c.ctm.ty);
    let scale = (c.ctm.a.hypot(c.ctm.b) + c.ctm.c.hypot(c.ctm.d)) * 0.5;
    let sr = (start_radius * scale).max(0.0);
    let er = (end_radius * scale).max(0.0);
    let draw_before = (options & 1) != 0;
    let draw_after = (options & 2) != 0;
    let [x0, y0, x1, y1] = c.clip_mem_rect.unwrap_or([0, 0, c.width, c.height]);
    let cdx = ex - sx;
    let cdy = ey - sy;
    let dr = er - sr;
    let a_coeff = cdx * cdx + cdy * cdy - dr * dr;

    for py in y0..y1.min(c.height) {
        let pyf = py as f64 + 0.5;
        for px in x0..x1.min(c.width) {
            let pxf = px as f64 + 0.5;
            let t_opt: Option<f64> = if cdx.abs() < 1e-6 && cdy.abs() < 1e-6 {
                let d = (pxf - sx).hypot(pyf - sy);
                if dr.abs() < 1e-6 {
                    None
                } else {
                    Some((d - sr) / dr)
                }
            } else {
                let pdx = pxf - sx;
                let pdy = pyf - sy;
                let b_coeff = -2.0 * (pdx * cdx + pdy * cdy + sr * dr);
                let c_coeff = pdx * pdx + pdy * pdy - sr * sr;
                if a_coeff.abs() < 1e-9 {
                    if b_coeff.abs() < 1e-9 {
                        None
                    } else {
                        Some(-c_coeff / b_coeff)
                    }
                } else {
                    let disc = b_coeff * b_coeff - 4.0 * a_coeff * c_coeff;
                    if disc < 0.0 {
                        None
                    } else {
                        let sdisc = disc.sqrt();
                        let t1 = (-b_coeff + sdisc) / (2.0 * a_coeff);
                        let t2 = (-b_coeff - sdisc) / (2.0 * a_coeff);
                        let valid = |t: f64| sr + t * dr >= 0.0;
                        if valid(t1) && valid(t2) {
                            Some(t1.max(t2))
                        } else if valid(t1) {
                            Some(t1)
                        } else if valid(t2) {
                            Some(t2)
                        } else {
                            None
                        }
                    }
                }
            };
            let Some(t) = t_opt else {
                continue;
            };
            if (t < 0.0 && !draw_before) || (t > 1.0 && !draw_after) {
                continue;
            }
            let rgba = sample_gradient(&grad.stops, t.clamp(0.0, 1.0));
            blend_ctx_pixel_rgba(c, px, py, rgba, 255);
        }
    }
}

pub(super) const CG_LAYER_MAGIC: u64 = 0x4347_4c41_5952_3031;

#[repr(C)]
struct CgLayerObj {
    magic: u64,
    refs: std::sync::atomic::AtomicUsize,
    size: CGSize,
    ctx: *mut c_void,
}

unsafe fn as_cg_layer<'a>(p: *const c_void) -> Option<&'a CgLayerObj> {
    if p.is_null() || (p as usize) < 0x10000 {
        return None;
    }
    let l = unsafe { &*(p as *const CgLayerObj) };
    if l.magic == CG_LAYER_MAGIC {
        Some(l)
    } else {
        None
    }
}

pub extern "C" fn cg_layer_create_with_context(
    _ctx: *mut c_void,
    size: CGSize,
    _aux: *const c_void,
) -> *mut c_void {
    let w = (size.width.round() as usize).clamp(1, 4096);
    let h = (size.height.round() as usize).clamp(1, 4096);
    let offscreen = cg_bitmap_context_create(
        core::ptr::null_mut(),
        w,
        h,
        8,
        w * 4,
        core::ptr::null(),
        0x2006,
    );
    if offscreen.is_null() {
        return core::ptr::null_mut();
    }
    Box::into_raw(Box::new(CgLayerObj {
        magic: CG_LAYER_MAGIC,
        refs: std::sync::atomic::AtomicUsize::new(1),
        size: CGSize {
            width: w as f64,
            height: h as f64,
        },
        ctx: offscreen,
    })) as *mut c_void
}

pub extern "C" fn cg_layer_get_size(layer: *const c_void) -> CGSize {
    unsafe { as_cg_layer(layer) }
        .map(|l| l.size)
        .unwrap_or_default()
}

pub extern "C" fn cg_layer_get_context(layer: *const c_void) -> *mut c_void {
    unsafe { as_cg_layer(layer) }
        .map(|l| l.ctx)
        .unwrap_or(core::ptr::null_mut())
}

pub(super) fn retain_cg_layer_if_valid(layer: *mut c_void) -> bool {
    if let Some(l) = unsafe { as_cg_layer(layer) } {
        l.refs.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        true
    } else {
        false
    }
}

pub(super) fn release_cg_layer_if_valid(layer: *mut c_void) -> bool {
    let Some(l) = (unsafe { as_cg_layer(layer) }) else {
        return false;
    };
    if dec_ref_and_should_free(&l.refs) {
        let ctx = l.ctx;
        unsafe {
            let ptr = layer as *mut CgLayerObj;
            core::ptr::write_volatile(&raw mut (*ptr).magic, 0);
            let _ = Box::from_raw(ptr);
        }
        cg_context_release(ctx);
    }
    true
}

pub extern "C" fn cg_layer_retain(layer: *mut c_void) -> *mut c_void {
    let _ = retain_cg_layer_if_valid(layer);
    layer
}

pub extern "C" fn cg_layer_release(layer: *mut c_void) {
    let _ = release_cg_layer_if_valid(layer);
}

pub extern "C" fn cg_context_draw_layer_in_rect(
    ctx: *mut c_void,
    rect: CGRect,
    layer: *const c_void,
) {
    let Some(l) = (unsafe { as_cg_layer(layer) }) else {
        return;
    };
    let img = cg_bitmap_context_create_image(l.ctx);
    if !img.is_null() {
        cg_context_draw_image(ctx, rect, img);
        cg_image_release(img);
    }
}

pub extern "C" fn cg_context_draw_layer_at_point(
    ctx: *mut c_void,
    point: CGPoint,
    layer: *const c_void,
) {
    let Some(l) = (unsafe { as_cg_layer(layer) }) else {
        return;
    };
    cg_context_draw_layer_in_rect(
        ctx,
        CGRect {
            origin: point,
            size: l.size,
        },
        layer,
    );
}

pub extern "C" fn cg_context_clear_rect(ctx: *mut c_void, rect: CGRect) {
    let Some(c) = (unsafe { as_bitmap_ctx(ctx) }) else {
        return;
    };
    if c.data_ptr.is_null() {
        return;
    }
    let tr = cg_rect_apply_affine_transform(rect, c.ctm);
    let x0 = (tr.origin.x.floor() as isize).max(0) as usize;
    let x1 = ((tr.origin.x + tr.size.width).ceil() as isize).min(c.width as isize).max(0) as usize;
    let mem_y0 = ((c.height as f64 - (tr.origin.y + tr.size.height)).floor() as isize).max(0) as usize;
    let mem_y1 = ((c.height as f64 - tr.origin.y).ceil() as isize).min(c.height as isize).max(0) as usize;
    let (x0, mem_y0, x1, mem_y1) = clip_bounds(c, x0, mem_y0, x1, mem_y1);
    if x0 >= x1 || mem_y0 >= mem_y1 {
        return;
    }
    if let Some(ref mask) = c.clip_mask {
        for y in mem_y0..mem_y1 {
            let row_off = y * c.bytes_per_row;
            for x in x0..x1 {
                let idx = y * c.width + x;
                if idx < mask.len() && mask[idx] == 0 {
                    continue;
                }
                unsafe {
                    core::ptr::write_bytes(c.data_ptr.add(row_off + x * c.bytes_per_pixel), 0, c.bytes_per_pixel);
                }
            }
        }
    } else {
        let span_bytes = (x1 - x0) * c.bytes_per_pixel;
        let x_off = x0 * c.bytes_per_pixel;
        for y in mem_y0..mem_y1 {
            let row_off = y * c.bytes_per_row;
            unsafe {
                core::ptr::write_bytes(c.data_ptr.add(row_off + x_off), 0, span_bytes);
            }
        }
    }
}

pub extern "C" fn cg_context_fill_rect(ctx: *mut c_void, rect: CGRect) {
    let Some(c) = (unsafe { as_bitmap_ctx(ctx) }) else {
        return;
    };
    if c.data_ptr.is_null() {
        return;
    }
    let tr = cg_rect_apply_affine_transform(rect, c.ctm);
    let x0 = (tr.origin.x.floor() as isize).max(0) as usize;
    let x1 = ((tr.origin.x + tr.size.width).ceil() as isize).min(c.width as isize).max(0) as usize;
    let mem_y0 = ((c.height as f64 - (tr.origin.y + tr.size.height)).floor() as isize).max(0) as usize;
    let mem_y1 = ((c.height as f64 - tr.origin.y).ceil() as isize).min(c.height as isize).max(0) as usize;
    let (x0, mem_y0, x1, mem_y1) = clip_bounds(c, x0, mem_y0, x1, mem_y1);
    if x0 >= x1 || mem_y0 >= mem_y1 {
        return;
    }
    if let Some(ref pat) = c.fill_pattern {
        let pw = pat.width.max(1);
        let ph = pat.height.max(1);
        for y in mem_y0..mem_y1 {
            let cg_y = c.height as f64 - 1.0 - y as f64;
            let ty_cg = cg_y.rem_euclid(pat.y_step);
            let py = ((ph as f64 - 1.0 - ty_cg).round() as isize).clamp(0, (ph - 1) as isize) as usize;
            for x in x0..x1 {
                let tx_cg = (x as f64).rem_euclid(pat.x_step);
                let px = (tx_cg.floor() as isize).clamp(0, (pw - 1) as isize) as usize;
                let off = (py * pw + px) * 4;
                if off + 3 < pat.rgba.len() {
                    let pa = (pat.rgba[off + 3] as f64 / 255.0) * pat.alpha * c.global_alpha;
                    if pa > 0.0 {
                        let a_src = pat.rgba[off + 3] as f64 / 255.0;
                        let r = if a_src > 0.001 { (pat.rgba[off] as f64 / 255.0) / a_src } else { 0.0 };
                        let g = if a_src > 0.001 { (pat.rgba[off + 1] as f64 / 255.0) / a_src } else { 0.0 };
                        let b = if a_src > 0.001 { (pat.rgba[off + 2] as f64 / 255.0) / a_src } else { 0.0 };
                        blend_ctx_pixel_rgba(c, x, y, [r.min(1.0), g.min(1.0), b.min(1.0), pa.min(1.0)], 255);
                    }
                }
            }
        }
        return;
    }
    for y in mem_y0..mem_y1 {
        fill_span_rgba(c, y, x0, x1, c.fill_rgba);
    }
}

pub extern "C" fn cg_context_stroke_rect(ctx: *mut c_void, rect: CGRect) {
    let Some(c) = (unsafe { as_bitmap_ctx(ctx) }) else {
        return;
    };
    if c.data_ptr.is_null() {
        return;
    }
    let tr = cg_rect_apply_affine_transform(rect, c.ctm);
    let x0 = (tr.origin.x.floor() as isize).max(0) as usize;
    let x1 = ((tr.origin.x + tr.size.width).ceil() as isize).min(c.width as isize).max(0) as usize;
    let y0 = ((c.height as f64 - (tr.origin.y + tr.size.height)).floor() as isize).max(0) as usize;
    let y1 = ((c.height as f64 - tr.origin.y).ceil() as isize).min(c.height as isize).max(0) as usize;
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    for x in x0..x1 {
        blend_ctx_pixel_rgba(c, x, y0, c.stroke_rgba, 255);
        blend_ctx_pixel_rgba(c, x, y1 - 1, c.stroke_rgba, 255);
    }
    for y in y0..y1 {
        blend_ctx_pixel_rgba(c, x0, y, c.stroke_rgba, 255);
        blend_ctx_pixel_rgba(c, x1 - 1, y, c.stroke_rgba, 255);
    }
}

pub extern "C" fn cg_context_fill_ellipse_in_rect(ctx: *mut c_void, rect: CGRect) {
    let Some(c) = (unsafe { as_bitmap_ctx(ctx) }) else {
        return;
    };
    if c.data_ptr.is_null() {
        return;
    }
    let tr = cg_rect_apply_affine_transform(rect, c.ctm);
    let rx = tr.size.width * 0.5;
    let ry = tr.size.height * 0.5;
    if rx <= 0.5 || ry <= 0.5 {
        return;
    }
    let cx = tr.origin.x + rx;
    let cy = (c.height as f64 - (tr.origin.y + tr.size.height)) + ry;
    let x0 = (tr.origin.x.floor() as isize).max(0) as usize;
    let x1 = ((tr.origin.x + tr.size.width).ceil() as isize).min(c.width as isize).max(0) as usize;
    let y0 = ((c.height as f64 - (tr.origin.y + tr.size.height)).floor() as isize).max(0) as usize;
    let y1 = ((c.height as f64 - tr.origin.y).ceil() as isize).min(c.height as isize).max(0) as usize;
    for y in y0..y1 {
        let dy = ((y as f64 + 0.5) - cy) / ry;
        for x in x0..x1 {
            let dx = ((x as f64 + 0.5) - cx) / rx;
            if dx * dx + dy * dy <= 1.0 {
                blend_ctx_pixel(c, x, y, 255);
            }
        }
    }
}

pub extern "C" fn cg_context_stroke_ellipse_in_rect(ctx: *mut c_void, rect: CGRect) {
    let Some(c) = (unsafe { as_bitmap_ctx(ctx) }) else {
        return;
    };
    if c.data_ptr.is_null() {
        return;
    }
    let tr = cg_rect_apply_affine_transform(rect, c.ctm);
    let rx = tr.size.width * 0.5;
    let ry = tr.size.height * 0.5;
    if rx <= 0.5 || ry <= 0.5 {
        return;
    }
    let cx = tr.origin.x + rx;
    let cy = (c.height as f64 - (tr.origin.y + tr.size.height)) + ry;
    let x0 = (tr.origin.x.floor() as isize).max(0) as usize;
    let x1 = ((tr.origin.x + tr.size.width).ceil() as isize).min(c.width as isize).max(0) as usize;
    let y0 = ((c.height as f64 - (tr.origin.y + tr.size.height)).floor() as isize).max(0) as usize;
    let y1 = ((c.height as f64 - tr.origin.y).ceil() as isize).min(c.height as isize).max(0) as usize;
    let tol = (1.5 / rx.min(ry)).clamp(0.05, 0.35);
    for y in y0..y1 {
        let dy = ((y as f64 + 0.5) - cy) / ry;
        for x in x0..x1 {
            let dx = ((x as f64 + 0.5) - cx) / rx;
            let d = dx * dx + dy * dy;
            if d <= 1.0 && d >= (1.0 - tol) * (1.0 - tol) {
                blend_ctx_pixel_rgba(c, x, y, c.stroke_rgba, 255);
            }
        }
    }
}

/// Draw a rendered FreeType glyph bitmap into a `CGBitmapCtx` at CoreGraphics text-space `pos`.
pub(crate) fn draw_glyph_bitmap_to_ctx(
    ctx: *mut c_void,
    pos: CGPoint,
    bitmap_buf: *const u8,
    width: u32,
    rows: u32,
    pitch: i32,
    pixel_mode: u8,
    bitmap_left: i32,
    bitmap_top: i32,
) {
    if bitmap_buf.is_null() || width == 0 || rows == 0 {
        return;
    }
    let Some(c) = (unsafe { as_bitmap_ctx(ctx) }) else {
        return;
    };
    if c.data_ptr.is_null() {
        return;
    }

    let gx = pos.x * c.text_matrix.a + pos.y * c.text_matrix.c + c.text_matrix.tx;
    let gy = pos.x * c.text_matrix.b + pos.y * c.text_matrix.d + c.text_matrix.ty;
    let cg_x = gx * c.ctm.a + gy * c.ctm.c + c.ctm.tx;
    let cg_y = gx * c.ctm.b + gy * c.ctm.d + c.ctm.ty;

    let mem_base_y = (c.height as f64) - cg_y;
    let dst_x0 = cg_x.round() as isize + bitmap_left as isize;
    let dst_y0 = mem_base_y.round() as isize - bitmap_top as isize;
    let dst_x1 = dst_x0 + width as isize;
    let dst_y1 = dst_y0 + rows as isize;
    let (cx0, cy0, cx1, cy1) = clip_bounds(
        c,
        dst_x0.max(0) as usize,
        dst_y0.max(0) as usize,
        dst_x1.max(0) as usize,
        dst_y1.max(0) as usize,
    );
    if cx0 >= cx1 || cy0 >= cy1 {
        return;
    }
    let row_start = cy0 as isize - dst_y0;
    let row_end = cy1 as isize - dst_y0;
    let col_start = cx0 as isize - dst_x0;
    let col_end = cx1 as isize - dst_x0;

    // Fast path: unmasked 32Little BGRA SourceOver 8-bit glyph coverage
    if c.clip_mask.is_none() && c.bytes_per_pixel == 4 && c.blend_mode == 0 && pixel_mode != 1 {
        let (alpha_info, little) = channel_layout(c.bitmap_info);
        if little && matches!(alpha_info, 2 | 6) {
            let sr = (c.fill_rgba[0].clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
            let sg = (c.fill_rgba[1].clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
            let sb = (c.fill_rgba[2].clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
            let sa_u = (c.fill_rgba[3].clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
            if sa_u == 0 {
                return;
            }
            let is_opaque_dst = alpha_info == 6;
            for row in row_start..row_end {
                let my = (dst_y0 + row) as usize;
                let src_row_off = if pitch >= 0 {
                    row * pitch as isize
                } else {
                    (rows as isize - 1 - row) * (-pitch as isize)
                };
                let src_row = unsafe { bitmap_buf.offset(src_row_off) };
                let dst_row_off = my * c.bytes_per_row;
                for col in col_start..col_end {
                    let cov = unsafe { *src_row.offset(col) } as u32;
                    if cov == 0 {
                        continue;
                    }
                    let eff_a = if sa_u == 255 {
                        cov
                    } else {
                        (sa_u * cov + 127) / 255
                    };
                    let mx = (dst_x0 + col) as usize;
                    let p = unsafe {
                        core::slice::from_raw_parts_mut(c.data_ptr.add(dst_row_off + mx * 4), 4)
                    };
                    if eff_a == 255 {
                        p[0] = sb as u8;
                        p[1] = sg as u8;
                        p[2] = sr as u8;
                        p[3] = 0xFF;
                    } else if eff_a > 0 {
                        let inv_a = 255 - eff_a;
                        p[0] = ((sb * eff_a + p[0] as u32 * inv_a + 127) / 255).min(255) as u8;
                        p[1] = ((sg * eff_a + p[1] as u32 * inv_a + 127) / 255).min(255) as u8;
                        p[2] = ((sr * eff_a + p[2] as u32 * inv_a + 127) / 255).min(255) as u8;
                        p[3] = if is_opaque_dst {
                            0xFF
                        } else {
                            (eff_a + (p[3] as u32 * inv_a + 127) / 255).min(255) as u8
                        };
                    }
                }
            }
            return;
        }
    }

    for row in row_start..row_end {
        let my = dst_y0 + row;
        let src_row_off = if pitch >= 0 {
            row * pitch as isize
        } else {
            (rows as isize - 1 - row) * (-pitch as isize)
        };
        let src_row = unsafe { bitmap_buf.offset(src_row_off) };
        for col in col_start..col_end {
            let mx = dst_x0 + col;
            let cov = match pixel_mode {
                1 => {
                    // FT_PIXEL_MODE_MONO
                    let b = unsafe { *src_row.offset(col >> 3) };
                    if (b & (0x80 >> (col & 7))) != 0 {
                        255u8
                    } else {
                        0u8
                    }
                }
                _ => unsafe { *src_row.offset(col) },
            };
            if cov > 0 {
                blend_ctx_pixel(c, mx as usize, my as usize, cov);
            }
        }
    }
}

pub extern "C" fn cg_noop_void() {}

pub(super) static DEFAULT_COLOR_COMPONENTS: [f64; 4] = [0.0, 0.0, 0.0, 1.0];

pub extern "C" fn cg_color_get_components(c: *const c_void) -> *const f64 {
    if let Some(col) = unsafe { as_cg_color(c) } {
        return col.rgba.as_ptr();
    }
    DEFAULT_COLOR_COMPONENTS.as_ptr()
}

pub extern "C" fn cg_color_space_get_model(cs: *const c_void) -> c_int {
    if cs as usize == (&raw const GRAY_COLORSPACE_TAG) as usize {
        0 // kCGColorSpaceModelMonochrome
    } else {
        1 // kCGColorSpaceModelRGB
    }
}

pub extern "C" fn cg_color_space_get_number_of_components(cs: *const c_void) -> usize {
    if cs.is_null() {
        0
    } else if cs as usize == (&raw const GRAY_COLORSPACE_TAG) as usize {
        1
    } else {
        3
    }
}

/// Build and cache a valid, 4-byte-aligned ICC v4.3 IEC 61966-2.1 sRGB display profile.
pub fn srgb_icc_profile() -> &'static [u8] {
    static PROFILE: OnceLock<Vec<u8>> = OnceLock::new();
    PROFILE.get_or_init(|| {
        fn s15_fixed16(v: f64) -> i32 {
            (v * 65536.0).round() as i32
        }
        fn build_mluc(text: &str) -> Vec<u8> {
            let utf16: Vec<u16> = text.encode_utf16().collect();
            let str_len = (utf16.len() * 2) as u32;
            let mut out = Vec::with_capacity(28 + str_len as usize);
            out.extend_from_slice(b"mluc");
            out.extend_from_slice(&0u32.to_be_bytes()); // reserved
            out.extend_from_slice(&1u32.to_be_bytes()); // record count
            out.extend_from_slice(&12u32.to_be_bytes()); // record size
            out.extend_from_slice(b"enUS"); // language + country
            out.extend_from_slice(&str_len.to_be_bytes());
            out.extend_from_slice(&28u32.to_be_bytes()); // string offset
            for cu in utf16 {
                out.extend_from_slice(&cu.to_be_bytes());
            }
            out
        }
        fn build_xyz(x: f64, y: f64, z: f64) -> Vec<u8> {
            let mut out = Vec::with_capacity(20);
            out.extend_from_slice(b"XYZ ");
            out.extend_from_slice(&0u32.to_be_bytes());
            out.extend_from_slice(&s15_fixed16(x).to_be_bytes());
            out.extend_from_slice(&s15_fixed16(y).to_be_bytes());
            out.extend_from_slice(&s15_fixed16(z).to_be_bytes());
            out
        }
        fn build_srgb_para() -> Vec<u8> {
            // ICC v4 parametricCurveType functionType 3:
            //   y = (a*x + b)^g  for x >= d
            //   y = c*x          for x < d
            let mut out = Vec::with_capacity(32);
            out.extend_from_slice(b"para");
            out.extend_from_slice(&0u32.to_be_bytes()); // reserved
            out.extend_from_slice(&3u16.to_be_bytes()); // functionType 3
            out.extend_from_slice(&0u16.to_be_bytes()); // reserved
            out.extend_from_slice(&s15_fixed16(2.4).to_be_bytes());
            out.extend_from_slice(&s15_fixed16(1.0 / 1.055).to_be_bytes());
            out.extend_from_slice(&s15_fixed16(0.055 / 1.055).to_be_bytes());
            out.extend_from_slice(&s15_fixed16(1.0 / 12.92).to_be_bytes());
            out.extend_from_slice(&s15_fixed16(0.04045).to_be_bytes());
            out
        }

        let desc = build_mluc("sRGB IEC61966-2.1");
        let cprt = build_mluc("Public Domain");
        let wtpt = build_xyz(0.96420, 1.00000, 0.82491);
        let r_xyz = build_xyz(0.43607, 0.22249, 0.01392);
        let g_xyz = build_xyz(0.38515, 0.71687, 0.09708);
        let b_xyz = build_xyz(0.14307, 0.06061, 0.71410);
        let trc = build_srgb_para();

        let tag_count: u32 = 9;
        let data_start = 128 + 4 + (tag_count as usize) * 12;
        let mut body = Vec::new();
        let mut push_tag = |data: &[u8]| -> (u32, u32) {
            while body.len() % 4 != 0 {
                body.push(0);
            }
            let off = (data_start + body.len()) as u32;
            let len = data.len() as u32;
            body.extend_from_slice(data);
            (off, len)
        };

        let (desc_off, desc_len) = push_tag(&desc);
        let (cprt_off, cprt_len) = push_tag(&cprt);
        let (wtpt_off, wtpt_len) = push_tag(&wtpt);
        let (r_off, r_len) = push_tag(&r_xyz);
        let (g_off, g_len) = push_tag(&g_xyz);
        let (b_off, b_len) = push_tag(&b_xyz);
        let (trc_off, trc_len) = push_tag(&trc);
        while body.len() % 4 != 0 {
            body.push(0);
        }

        let total_size = (data_start + body.len()) as u32;
        let mut icc = vec![0u8; 128];
        icc[0..4].copy_from_slice(&total_size.to_be_bytes());
        icc[8..12].copy_from_slice(&[0x04, 0x30, 0x00, 0x00]); // version 4.3.0
        icc[12..16].copy_from_slice(b"mntr"); // Display device class
        icc[16..20].copy_from_slice(b"RGB "); // Data colour space
        icc[20..24].copy_from_slice(b"XYZ "); // PCS
        icc[36..40].copy_from_slice(b"acsp"); // Profile signature
        icc[40..44].copy_from_slice(b"APPL"); // Primary platform
        // D50 PCS illuminant
        icc[68..72].copy_from_slice(&0x0000_F6D6u32.to_be_bytes());
        icc[72..76].copy_from_slice(&0x0001_0000u32.to_be_bytes());
        icc[76..80].copy_from_slice(&0x0000_D32Du32.to_be_bytes());

        icc.extend_from_slice(&tag_count.to_be_bytes());
        let tags: [(&[u8; 4], u32, u32); 9] = [
            (b"desc", desc_off, desc_len),
            (b"cprt", cprt_off, cprt_len),
            (b"wtpt", wtpt_off, wtpt_len),
            (b"rXYZ", r_off, r_len),
            (b"gXYZ", g_off, g_len),
            (b"bXYZ", b_off, b_len),
            (b"rTRC", trc_off, trc_len),
            (b"gTRC", trc_off, trc_len),
            (b"bTRC", trc_off, trc_len),
        ];
        for (sig, off, len) in tags {
            icc.extend_from_slice(sig);
            icc.extend_from_slice(&off.to_be_bytes());
            icc.extend_from_slice(&len.to_be_bytes());
        }
        icc.extend_from_slice(&body);
        debug_assert_eq!(icc.len(), total_size as usize);
        icc
    })
    .as_slice()
}

pub extern "C" fn cg_color_space_copy_icc_data(_cs: *const c_void) -> *mut c_void {
    cf_bridge()
        .map(|b| (b.create_cf_data)(srgb_icc_profile()))
        .unwrap_or(core::ptr::null_mut())
}

/// Extract tightly packed RGBA8 pixels `(width, height, rgba)` from a `CGImageRef`.
pub fn cg_image_copy_rgba_pixels(img: *const c_void) -> Option<(u32, u32, Vec<u8>)> {
    let obj = unsafe { as_cg_image(img)? };
    let w = obj.width;
    let h = obj.height;
    if w == 0 || h == 0 {
        return None;
    }
    let (alpha_info, little) = channel_layout(obj.bitmap_info);
    let bpp = (obj.bits_per_pixel / 8).max(4);
    let mut rgba = vec![0u8; w * h * 4];
    for y in 0..h {
        let row_off = y * obj.bytes_per_row;
        for x in 0..w {
            let src = row_off + x * bpp;
            if src + 4 > obj.pixels.len() {
                continue;
            }
            let (b0, b1, b2, b3) = (
                obj.pixels[src],
                obj.pixels[src + 1],
                obj.pixels[src + 2],
                obj.pixels[src + 3],
            );
            // alpha_info: 1=PremultLast, 2=PremultFirst, 3=Last, 4=First, 5=NoneSkipLast, 6=NoneSkipFirst
            let (r, g, b, a) = if little {
                // 32Little: memory order is [B, G, R, A] for First/NoneSkipFirst, or [A, B, G, R] for Last
                match alpha_info {
                    2 | 4 | 6 => (b2, b1, b0, if alpha_info == 6 { 255 } else { b3 }),
                    _ => (b3, b2, b1, if alpha_info == 5 { 255 } else { b0 }),
                }
            } else {
                // 32Big: memory order is [R, G, B, A] for Last/NoneSkipLast, or [A, R, G, B] for First
                match alpha_info {
                    2 | 4 | 6 => (b1, b2, b3, if alpha_info == 6 { 255 } else { b0 }),
                    _ => (b0, b1, b2, if alpha_info == 5 { 255 } else { b3 }),
                }
            };
            let dst = (y * w + x) * 4;
            rgba[dst] = r;
            rgba[dst + 1] = g;
            rgba[dst + 2] = b;
            rgba[dst + 3] = a;
        }
    }
    Some((w as u32, h as u32, rgba))
}

pub extern "C" fn cg_context_get_text_matrix(ctx: *const c_void) -> CGAffineTransform {
    unsafe { as_bitmap_ctx(ctx as *mut c_void) }
        .map(|c| c.text_matrix)
        .unwrap_or(CG_AFFINE_TRANSFORM_IDENTITY)
}

pub(super) const CG_IMG_MAGIC: u64 = 0x4347_494d_4731_5f5f;

#[repr(C)]
pub(super) struct CGImageObj {
    pub(super) magic: u64,
    pub(super) refcount: AtomicUsize,
    pub(super) width: usize,
    pub(super) height: usize,
    pub(super) bits_per_component: usize,
    pub(super) bits_per_pixel: usize,
    pub(super) bytes_per_row: usize,
    pub(super) bitmap_info: u32,
    pub(super) pixels: Vec<u8>,
}

#[inline]
pub(super) unsafe fn as_cg_image<'a>(img: *const c_void) -> Option<&'a CGImageObj> {
    if !is_valid_ptr_addr(img) {
        return None;
    }
    let obj = unsafe { &*(img as *const CGImageObj) };
    if obj.magic == CG_IMG_MAGIC {
        Some(obj)
    } else {
        None
    }
}

#[inline]
pub(super) fn channel_layout(bitmap_info: u32) -> (u32, bool) {
    let alpha_info = bitmap_info & 0x1f;
    let byte_order = bitmap_info & 0x7000;
    let little = byte_order == 0x2000;
    (alpha_info, little)
}

#[inline]
pub(super) fn unpack_pixel_premul(px: &[u8], bpp: usize, bitmap_info: u32) -> [f64; 4] {
    if bpp == 1 {
        let v = px[0] as f64 / 255.0;
        let alpha_info = bitmap_info & 0x1f;
        return if alpha_info == 7 {
            [0.0, 0.0, 0.0, v]
        } else {
            [v, v, v, 1.0]
        };
    }
    if bpp == 3 && px.len() >= 3 {
        let (_, little) = channel_layout(bitmap_info);
        let (r_u, g_u, b_u) = if little {
            (px[2], px[1], px[0])
        } else {
            (px[0], px[1], px[2])
        };
        return [
            r_u as f64 / 255.0,
            g_u as f64 / 255.0,
            b_u as f64 / 255.0,
            1.0,
        ];
    }
    if px.len() < 4 {
        return [0.0, 0.0, 0.0, 0.0];
    }
    let (alpha_info, little) = channel_layout(bitmap_info);
    // Word layout order -> bytes in memory:
    // - Big / Default: First => [A, R, G, B], Last => [R, G, B, A]
    // - 32Little:      First => [B, G, R, A], Last => [A, B, G, R]
    let (r_u, g_u, b_u, a_u) = match (little, alpha_info) {
        (true, 2 | 4 | 6) => (px[2], px[1], px[0], px[3]), // BGRA (32Little + First/NoneSkipFirst)
        (true, _) => (px[3], px[2], px[1], px[0]),         // ABGR (32Little + Last)
        (false, 2 | 4 | 6) => (px[1], px[2], px[3], px[0]), // ARGB (Big + First)
        (false, _) => (px[0], px[1], px[2], px[3]),         // RGBA (Big + Last)
    };
    let r = r_u as f64 / 255.0;
    let g = g_u as f64 / 255.0;
    let b = b_u as f64 / 255.0;
    match alpha_info {
        0 | 5 | 6 => [r, g, b, 1.0], // None / NoneSkipLast / NoneSkipFirst
        3 | 4 => {
            let a = a_u as f64 / 255.0;
            [r * a, g * a, b * a, a] // Straight alpha -> premultiply
        }
        _ => {
            let a = a_u as f64 / 255.0;
            [r, g, b, a] // PremultipliedFirst (2) / PremultipliedLast (1)
        }
    }
}

#[inline]
pub(super) fn pack_pixel_from_premul(rgba: [f64; 4], bpp: usize, bitmap_info: u32) -> [u8; 4] {
    let a = rgba[3].clamp(0.0, 1.0);
    if bpp == 1 {
        let alpha_info = bitmap_info & 0x1f;
        let v = if alpha_info == 7 {
            a
        } else {
            0.299 * rgba[0] + 0.587 * rgba[1] + 0.114 * rgba[2]
        };
        return [(v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8, 0, 0, 0];
    }
    let (alpha_info, little) = channel_layout(bitmap_info);
    let (r_f, g_f, b_f, a_f) = match alpha_info {
        0 | 5 | 6 => (rgba[0], rgba[1], rgba[2], 1.0), // NoneSkip preserves opaque alpha
        3 | 4 => {
            if a > 1e-6 {
                (rgba[0] / a, rgba[1] / a, rgba[2] / a, a)
            } else {
                (0.0, 0.0, 0.0, 0.0)
            }
        }
        _ => (rgba[0], rgba[1], rgba[2], a),
    };
    let ru = (r_f.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    let gu = (g_f.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    let bu = (b_f.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    let au = (a_f.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    match (little, alpha_info) {
        (true, 2 | 4 | 6) => [bu, gu, ru, au],
        (true, _) => [au, bu, gu, ru],
        (false, 2 | 4 | 6) => [au, ru, gu, bu],
        (false, _) => [ru, gu, bu, au],
    }
}

#[inline]
pub(super) fn sample_cg_image_bilinear(img: &CGImageObj, sx: f64, sy: f64) -> [f64; 4] {
    let bpp = (img.bits_per_pixel / 8).max(1);
    let w_max = (img.width - 1) as isize;
    let h_max = (img.height - 1) as isize;
    let x0f = sx.floor();
    let y0f = sy.floor();
    let fx = (sx - x0f).clamp(0.0, 1.0);
    let fy = (sy - y0f).clamp(0.0, 1.0);
    let x0 = (x0f as isize).clamp(0, w_max) as usize;
    let x1 = ((x0f as isize) + 1).clamp(0, w_max) as usize;
    let y0 = (y0f as isize).clamp(0, h_max) as usize;
    let y1 = ((y0f as isize) + 1).clamp(0, h_max) as usize;

    let read_px = |px_x: usize, px_y: usize| -> [f64; 4] {
        let off = px_y
            .saturating_mul(img.bytes_per_row)
            .saturating_add(px_x.saturating_mul(bpp));
        if off + bpp <= img.pixels.len() {
            unpack_pixel_premul(&img.pixels[off..off + bpp], bpp, img.bitmap_info)
        } else {
            [0.0, 0.0, 0.0, 0.0]
        }
    };

    let c00 = read_px(x0, y0);
    let c10 = read_px(x1, y0);
    let c01 = read_px(x0, y1);
    let c11 = read_px(x1, y1);
    let w00 = (1.0 - fx) * (1.0 - fy);
    let w10 = fx * (1.0 - fy);
    let w01 = (1.0 - fx) * fy;
    let w11 = fx * fy;
    [
        c00[0] * w00 + c10[0] * w10 + c01[0] * w01 + c11[0] * w11,
        c00[1] * w00 + c10[1] * w10 + c01[1] * w01 + c11[1] * w11,
        c00[2] * w00 + c10[2] * w10 + c01[2] * w01 + c11[2] * w11,
        c00[3] * w00 + c10[3] * w10 + c01[3] * w01 + c11[3] * w11,
    ]
}

pub extern "C" fn cg_image_create(
    width: usize,
    height: usize,
    bits_per_component: usize,
    bits_per_pixel: usize,
    bytes_per_row: usize,
    _space: *const c_void,
    bitmap_info: u32,
    provider: *const c_void,
    _decode: *const f64,
    _should_interpolate: bool,
    _intent: c_int,
) -> *mut c_void {
    if width == 0 || height == 0 || width > 16384 || height > 16384 {
        return core::ptr::null_mut();
    }
    let bpc = if bits_per_component == 0 { 8 } else { bits_per_component };
    let bpp_bits = if bits_per_pixel == 0 { 32 } else { bits_per_pixel };
    let bpp = (bpp_bits / 8).max(1);
    let bpr = if bytes_per_row == 0 {
        width.saturating_mul(bpp)
    } else {
        bytes_per_row
    };
    let needed = bpr.saturating_mul(height);
    let mut pixels = data_provider_bytes(provider).unwrap_or_default();
    if pixels.len() < needed {
        pixels.resize(needed, 0);
    }
    Box::into_raw(Box::new(CGImageObj {
        magic: CG_IMG_MAGIC,
        refcount: AtomicUsize::new(1),
        width,
        height,
        bits_per_component: bpc,
        bits_per_pixel: bpp * 8,
        bytes_per_row: bpr,
        bitmap_info,
        pixels,
    })) as *mut c_void
}

pub extern "C" fn cg_image_create_copy_with_color_space(
    image: *const c_void,
    _space: *const c_void,
) -> *mut c_void {
    let Some(img) = (unsafe { as_cg_image(image) }) else {
        return core::ptr::null_mut();
    };
    Box::into_raw(Box::new(CGImageObj {
        magic: CG_IMG_MAGIC,
        refcount: AtomicUsize::new(1),
        width: img.width,
        height: img.height,
        bits_per_component: img.bits_per_component,
        bits_per_pixel: img.bits_per_pixel,
        bytes_per_row: img.bytes_per_row,
        bitmap_info: img.bitmap_info,
        pixels: img.pixels.clone(),
    })) as *mut c_void
}

pub extern "C" fn cg_bitmap_context_create_image(ctx: *const c_void) -> *mut c_void {
    let Some(c) = (unsafe { as_bitmap_ctx(ctx as *mut c_void) }) else {
        return core::ptr::null_mut();
    };
    if c.data_ptr.is_null() || c.width == 0 || c.height == 0 {
        return core::ptr::null_mut();
    }
    let total = c.bytes_per_row.saturating_mul(c.height);
    let pixels = unsafe { core::slice::from_raw_parts(c.data_ptr, total) }.to_vec();
    Box::into_raw(Box::new(CGImageObj {
        magic: CG_IMG_MAGIC,
        refcount: AtomicUsize::new(1),
        width: c.width,
        height: c.height,
        bits_per_component: 8,
        bits_per_pixel: c.bytes_per_pixel.max(1) * 8,
        bytes_per_row: c.bytes_per_row,
        bitmap_info: c.bitmap_info,
        pixels,
    })) as *mut c_void
}

pub(super) fn retain_cg_image_if_valid(image: *mut c_void) -> bool {
    if let Some(img) = unsafe { as_cg_image(image) } {
        img.refcount.fetch_add(1, Ordering::Relaxed);
        true
    } else {
        false
    }
}

pub(super) fn release_cg_image_if_valid(image: *mut c_void) -> bool {
    let Some(img) = (unsafe { as_cg_image(image) }) else {
        return false;
    };
    if dec_ref_and_should_free(&img.refcount) {
        unsafe {
            let ptr = image as *mut CGImageObj;
            core::ptr::write_volatile(&raw mut (*ptr).magic, 0);
            drop(Box::from_raw(ptr));
        }
    }
    true
}

pub extern "C" fn cg_image_retain(image: *mut c_void) -> *mut c_void {
    let _ = retain_cg_image_if_valid(image);
    image
}

pub extern "C" fn cg_image_release(image: *mut c_void) {
    let _ = release_cg_image_if_valid(image);
}

pub extern "C" fn cg_image_get_width(img: *const c_void) -> usize {
    unsafe { as_cg_image(img) }.map(|i| i.width).unwrap_or(0)
}

pub extern "C" fn cg_image_get_height(img: *const c_void) -> usize {
    unsafe { as_cg_image(img) }.map(|i| i.height).unwrap_or(0)
}

pub extern "C" fn cg_image_get_bits_per_component(img: *const c_void) -> usize {
    unsafe { as_cg_image(img) }
        .map(|i| i.bits_per_component)
        .unwrap_or(0)
}

pub extern "C" fn cg_image_get_bits_per_pixel(img: *const c_void) -> usize {
    unsafe { as_cg_image(img) }
        .map(|i| i.bits_per_pixel)
        .unwrap_or(0)
}

pub extern "C" fn cg_image_get_bytes_per_row(img: *const c_void) -> usize {
    unsafe { as_cg_image(img) }
        .map(|i| i.bytes_per_row)
        .unwrap_or(0)
}

pub extern "C" fn cg_image_get_bitmap_info(img: *const c_void) -> u32 {
    unsafe { as_cg_image(img) }
        .map(|i| i.bitmap_info)
        .unwrap_or(0)
}

pub extern "C" fn cg_image_get_alpha_info(img: *const c_void) -> u32 {
    cg_image_get_bitmap_info(img) & 0x1f
}

pub extern "C" fn cg_context_draw_image(ctx: *mut c_void, rect: CGRect, image: *const c_void) {
    let Some(c) = (unsafe { as_bitmap_ctx(ctx) }) else {
        return;
    };
    let Some(img) = (unsafe { as_cg_image(image) }) else {
        return;
    };
    if c.data_ptr.is_null()
        || img.width == 0
        || img.height == 0
        || rect.size.width <= 0.0
        || rect.size.height <= 0.0
    {
        return;
    }

    let tr = cg_rect_apply_affine_transform(rect, c.ctm);
    if tr.size.width <= 0.0 || tr.size.height <= 0.0 {
        return;
    }

    let dst_x0_f = tr.origin.x;
    let dst_w_f = tr.size.width;
    let dst_mem_y0_f = c.height as f64 - (tr.origin.y + tr.size.height);
    let dst_h_f = tr.size.height;

    let x0 = (dst_x0_f.floor() as isize).max(0) as usize;
    let x1 = ((dst_x0_f + dst_w_f).ceil() as isize)
        .min(c.width as isize)
        .max(0) as usize;
    let y0 = (dst_mem_y0_f.floor() as isize).max(0) as usize;
    let y1 = ((dst_mem_y0_f + dst_h_f).ceil() as isize)
        .min(c.height as isize)
        .max(0) as usize;
    let (x0, y0, x1, y1) = clip_bounds(c, x0, y0, x1, y1);
    if x0 >= x1 || y0 >= y1 {
        return;
    }

    let is_rotated = c.ctm.b.abs() > 1e-6 || c.ctm.c.abs() > 1e-6;
    let det = c.ctm.a * c.ctm.d - c.ctm.b * c.ctm.c;
    let inv = if is_rotated && det.abs() > 1e-12 {
        Some(CGAffineTransform {
            a: c.ctm.d / det,
            b: -c.ctm.b / det,
            c: -c.ctm.c / det,
            d: c.ctm.a / det,
            tx: (c.ctm.c * c.ctm.ty - c.ctm.d * c.ctm.tx) / det,
            ty: (c.ctm.b * c.ctm.tx - c.ctm.a * c.ctm.ty) / det,
        })
    } else {
        None
    };

    let flip_x = c.ctm.a < 0.0;
    let flip_y = c.ctm.d < 0.0;
    let is_copy = c.blend_mode == 17; // kCGBlendModeCopy
    let g_alpha = c.global_alpha.clamp(0.0, 1.0);
    let src_w_f = img.width as f64;
    let src_h_f = img.height as f64;

    // Fast path: 1:1 unrotated unscaled integer-aligned 32Little BGRA blit (opaque or translucent)
    if !is_rotated
        && !flip_x
        && !flip_y
        && c.clip_mask.is_none()
        && c.bytes_per_pixel == 4
        && (img.bits_per_pixel / 8) == 4
        && (dst_w_f - src_w_f).abs() < 1e-3
        && (dst_h_f - src_h_f).abs() < 1e-3
        && (dst_x0_f - dst_x0_f.round()).abs() < 1e-3
        && (dst_mem_y0_f - dst_mem_y0_f.round()).abs() < 1e-3
    {
        let (src_ai, src_little) = channel_layout(img.bitmap_info);
        let (dst_ai, dst_little) = channel_layout(c.bitmap_info);
        if src_little && dst_little && matches!(src_ai, 2 | 6) && matches!(dst_ai, 2 | 6) {
            let ga_u = (g_alpha * 255.0 + 0.5) as u32;
            if ga_u == 0 && !is_copy {
                return;
            }
            let dst_ox = dst_x0_f.round() as isize;
            let dst_oy = dst_mem_y0_f.round() as isize;
            let count = x1 - x0;
            let row_bytes = count * 4;
            let is_opaque_src = src_ai == 6;
            let is_opaque_dst = dst_ai == 6;
            if is_copy || (is_opaque_src && ga_u >= 255) {
                for y in y0..y1 {
                    let sy_i = y as isize - dst_oy;
                    let sx0_i = x0 as isize - dst_ox;
                    if sy_i < 0 || sx0_i < 0 {
                        continue;
                    }
                    let sy = sy_i as usize;
                    let sx0 = sx0_i as usize;
                    if sy >= img.height || sx0 + count > img.width {
                        continue;
                    }
                    let src_off = sy * img.bytes_per_row + sx0 * 4;
                    if src_off + row_bytes > img.pixels.len() {
                        continue;
                    }
                    let dst_off = y * c.bytes_per_row + x0 * 4;
                    unsafe {
                        core::ptr::copy_nonoverlapping(
                            img.pixels.as_ptr().add(src_off),
                            c.data_ptr.add(dst_off),
                            row_bytes,
                        );
                        if is_opaque_src && !is_opaque_dst {
                            let dst_slice = core::slice::from_raw_parts_mut(
                                c.data_ptr.add(dst_off),
                                row_bytes,
                            );
                            for px in dst_slice.chunks_exact_mut(4) {
                                px[3] = 0xFF;
                            }
                        }
                    }
                }
                return;
            } else if c.blend_mode == 0 && is_opaque_src && ga_u < 255 {
                let inv_a = 255 - ga_u;
                for y in y0..y1 {
                    let sy_i = y as isize - dst_oy;
                    let sx0_i = x0 as isize - dst_ox;
                    if sy_i < 0 || sx0_i < 0 {
                        continue;
                    }
                    let sy = sy_i as usize;
                    let sx0 = sx0_i as usize;
                    if sy >= img.height || sx0 + count > img.width {
                        continue;
                    }
                    let src_off = sy * img.bytes_per_row + sx0 * 4;
                    if src_off + row_bytes > img.pixels.len() {
                        continue;
                    }
                    let dst_off = y * c.bytes_per_row + x0 * 4;
                    let src_slice = &img.pixels[src_off..src_off + row_bytes];
                    let dst_slice = unsafe {
                        core::slice::from_raw_parts_mut(c.data_ptr.add(dst_off), row_bytes)
                    };
                    for (s, d) in src_slice
                        .chunks_exact(4)
                        .zip(dst_slice.chunks_exact_mut(4))
                    {
                        d[0] = ((s[0] as u32 * ga_u + d[0] as u32 * inv_a + 127) / 255).min(255) as u8;
                        d[1] = ((s[1] as u32 * ga_u + d[1] as u32 * inv_a + 127) / 255).min(255) as u8;
                        d[2] = ((s[2] as u32 * ga_u + d[2] as u32 * inv_a + 127) / 255).min(255) as u8;
                        d[3] = if is_opaque_dst {
                            0xFF
                        } else {
                            (ga_u + (d[3] as u32 * inv_a + 127) / 255).min(255) as u8
                        };
                    }
                }
                return;
            } else if c.blend_mode == 0 && src_ai == 2 {
                for y in y0..y1 {
                    let sy_i = y as isize - dst_oy;
                    let sx0_i = x0 as isize - dst_ox;
                    if sy_i < 0 || sx0_i < 0 {
                        continue;
                    }
                    let sy = sy_i as usize;
                    let sx0 = sx0_i as usize;
                    if sy >= img.height || sx0 + count > img.width {
                        continue;
                    }
                    let src_off = sy * img.bytes_per_row + sx0 * 4;
                    if src_off + row_bytes > img.pixels.len() {
                        continue;
                    }
                    let dst_off = y * c.bytes_per_row + x0 * 4;
                    let src_slice = &img.pixels[src_off..src_off + row_bytes];
                    let dst_slice = unsafe {
                        core::slice::from_raw_parts_mut(c.data_ptr.add(dst_off), row_bytes)
                    };
                    if ga_u >= 255 {
                        for (s, d) in src_slice
                            .chunks_exact(4)
                            .zip(dst_slice.chunks_exact_mut(4))
                        {
                            let sa = s[3] as u32;
                            if sa == 0 {
                                continue;
                            } else if sa == 255 {
                                d[0] = s[0];
                                d[1] = s[1];
                                d[2] = s[2];
                                d[3] = 0xFF;
                            } else {
                                let inv_a = 255 - sa;
                                d[0] = (s[0] as u32 + (d[0] as u32 * inv_a + 127) / 255).min(255) as u8;
                                d[1] = (s[1] as u32 + (d[1] as u32 * inv_a + 127) / 255).min(255) as u8;
                                d[2] = (s[2] as u32 + (d[2] as u32 * inv_a + 127) / 255).min(255) as u8;
                                d[3] = if is_opaque_dst {
                                    0xFF
                                } else {
                                    (sa + (d[3] as u32 * inv_a + 127) / 255).min(255) as u8
                                };
                            }
                        }
                    } else {
                        for (s, d) in src_slice
                            .chunks_exact(4)
                            .zip(dst_slice.chunks_exact_mut(4))
                        {
                            let sa = s[3] as u32;
                            if sa == 0 {
                                continue;
                            }
                            let eff_a = (sa * ga_u + 127) / 255;
                            let inv_a = 255 - eff_a;
                            let sb = (s[0] as u32 * ga_u + 127) / 255;
                            let sg = (s[1] as u32 * ga_u + 127) / 255;
                            let sr = (s[2] as u32 * ga_u + 127) / 255;
                            d[0] = (sb + (d[0] as u32 * inv_a + 127) / 255).min(255) as u8;
                            d[1] = (sg + (d[1] as u32 * inv_a + 127) / 255).min(255) as u8;
                            d[2] = (sr + (d[2] as u32 * inv_a + 127) / 255).min(255) as u8;
                            d[3] = if is_opaque_dst {
                                0xFF
                            } else {
                                (eff_a + (d[3] as u32 * inv_a + 127) / 255).min(255) as u8
                            };
                        }
                    }
                }
                return;
            }
        }
    }

    for y in y0..y1 {
        let row_off = y * c.bytes_per_row;
        for x in x0..x1 {
            let mut mask_scale = 1.0f64;
            if let Some(ref mask) = c.clip_mask {
                let idx = y * c.width + x;
                if idx < mask.len() {
                    let m = mask[idx];
                    if m == 0 {
                        continue;
                    }
                    if m < 255 {
                        mask_scale = m as f64 / 255.0;
                    }
                }
            }
            let (u, v) = if let Some(inv_t) = inv {
                let dev_x = x as f64 + 0.5;
                let dev_y = c.height as f64 - (y as f64 + 0.5);
                let ux = dev_x * inv_t.a + dev_y * inv_t.c + inv_t.tx;
                let uy = dev_x * inv_t.b + dev_y * inv_t.d + inv_t.ty;
                let uu = (ux - rect.origin.x) / rect.size.width;
                let vv = 1.0 - (uy - rect.origin.y) / rect.size.height;
                if !(0.0..1.0).contains(&uu) || !(0.0..1.0).contains(&vv) {
                    continue;
                }
                (uu, vv)
            } else {
                let mut uu = ((x as f64 + 0.5) - dst_x0_f) / dst_w_f;
                let mut vv = ((y as f64 + 0.5) - dst_mem_y0_f) / dst_h_f;
                if !(0.0..1.0).contains(&uu) {
                    uu = uu.clamp(0.0, 1.0 - f64::EPSILON);
                }
                if !(0.0..1.0).contains(&vv) {
                    vv = vv.clamp(0.0, 1.0 - f64::EPSILON);
                }
                if flip_x { uu = 1.0 - uu; }
                if flip_y { vv = 1.0 - vv; }
                (uu, vv)
            };
            let sx = u * src_w_f - 0.5;
            let sy = v * src_h_f - 0.5;
            let mut src_rgba = sample_cg_image_bilinear(img, sx, sy);
            let eff_alpha = g_alpha * mask_scale;
            if eff_alpha < 0.9999 {
                src_rgba[0] *= eff_alpha;
                src_rgba[1] *= eff_alpha;
                src_rgba[2] *= eff_alpha;
                src_rgba[3] *= eff_alpha;
            }

            let dst_off = row_off + x * c.bytes_per_pixel;
            let dst_px = unsafe { core::slice::from_raw_parts_mut(c.data_ptr.add(dst_off), c.bytes_per_pixel) };

            let out_rgba = if is_copy || src_rgba[3] >= 0.9999 {
                src_rgba
            } else {
                let dst_rgba = unpack_pixel_premul(dst_px, c.bytes_per_pixel, c.bitmap_info);
                let inv_a = (1.0 - src_rgba[3]).clamp(0.0, 1.0);
                [
                    src_rgba[0] + dst_rgba[0] * inv_a,
                    src_rgba[1] + dst_rgba[1] * inv_a,
                    src_rgba[2] + dst_rgba[2] * inv_a,
                    src_rgba[3] + dst_rgba[3] * inv_a,
                ]
            };

            let packed = pack_pixel_from_premul(out_rgba, c.bytes_per_pixel, c.bitmap_info);
            dst_px.copy_from_slice(&packed[..c.bytes_per_pixel]);
        }
    }
}

pub extern "C" fn cg_return_one_u8() -> u8 {
    1
}

pub extern "C" fn cg_rect_get_max_y(rect: CGRect) -> f64 {
    rect.origin.y + rect.size.height
}

pub extern "C" fn cg_rect_apply_affine_transform(rect: CGRect, t: CGAffineTransform) -> CGRect {
    let corners = [
        (rect.origin.x, rect.origin.y),
        (rect.origin.x + rect.size.width, rect.origin.y),
        (rect.origin.x, rect.origin.y + rect.size.height),
        (rect.origin.x + rect.size.width, rect.origin.y + rect.size.height),
    ];
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for (cx, cy) in corners {
        let tx = cx * t.a + cy * t.c + t.tx;
        let ty = cx * t.b + cy * t.d + t.ty;
        min_x = min_x.min(tx);
        min_y = min_y.min(ty);
        max_x = max_x.max(tx);
        max_y = max_y.max(ty);
    }
    CGRect {
        origin: CGPoint { x: min_x, y: min_y },
        size: CGSize {
            width: (max_x - min_x).abs(),
            height: (max_y - min_y).abs(),
        },
    }
}

pub extern "C" fn cg_get_displays_with_rect(
    _rect: CGRect,
    max_displays: u32,
    displays: *mut u32,
    matching_count: *mut u32,
) -> c_int {
    if !displays.is_null() && max_displays >= 1 {
        unsafe { *displays = 1 };
    }
    if !matching_count.is_null() {
        unsafe { *matching_count = 1 };
    }
    0
}

#[unsafe(no_mangle)]
pub static CG_RECT_INFINITE: CGRect = CGRect {
    origin: CGPoint {
        x: f64::NEG_INFINITY,
        y: f64::NEG_INFINITY,
    },
    size: CGSize {
        width: f64::INFINITY,
        height: f64::INFINITY,
    },
};

#[unsafe(no_mangle)]
pub static CG_RECT_NULL: CGRect = CGRect {
    origin: CGPoint {
        x: f64::INFINITY,
        y: f64::INFINITY,
    },
    size: CGSize {
        width: 0.0,
        height: 0.0,
    },
};

pub extern "C" fn cg_rect_equal_to_rect(r1: CGRect, r2: CGRect) -> u8 {
    u8::from(
        r1.origin.x == r2.origin.x
            && r1.origin.y == r2.origin.y
            && r1.size.width == r2.size.width
            && r1.size.height == r2.size.height,
    )
}

pub extern "C" fn cg_rect_get_width(r: CGRect) -> f64 {
    r.size.width.abs()
}

pub extern "C" fn cg_rect_get_height(r: CGRect) -> f64 {
    r.size.height.abs()
}

pub extern "C" fn cg_rect_get_max_x(r: CGRect) -> f64 {
    r.origin.x + r.size.width.abs()
}

pub extern "C" fn cg_rect_get_mid_x(r: CGRect) -> f64 {
    r.origin.x + r.size.width.abs() * 0.5
}

pub extern "C" fn cg_rect_get_mid_y(r: CGRect) -> f64 {
    r.origin.y + r.size.height.abs() * 0.5
}

pub extern "C" fn cg_rect_inset(r: CGRect, dx: f64, dy: f64) -> CGRect {
    CGRect {
        origin: CGPoint {
            x: r.origin.x + dx,
            y: r.origin.y + dy,
        },
        size: CGSize {
            width: (r.size.width - 2.0 * dx).max(0.0),
            height: (r.size.height - 2.0 * dy).max(0.0),
        },
    }
}

pub extern "C" fn cg_rect_make_with_dictionary_rep(
    _dict: *const c_void,
    rect: *mut CGRect,
) -> u8 {
    if !rect.is_null() {
        unsafe { *rect = CG_RECT_ZERO };
    }
    0
}

pub extern "C" fn cg_color_get_type_id() -> u64 {
    102
}

pub extern "C" fn cg_color_get_number_of_components(_color: *const c_void) -> usize {
    4
}

pub extern "C" fn cg_color_get_alpha(c: *const c_void) -> f64 {
    unsafe { as_cg_color(c) }.map(|col| col.rgba[3]).unwrap_or(1.0)
}

pub extern "C" fn cg_color_create_copy_by_matching(
    _space: *const c_void,
    _intent: i32,
    color: *const c_void,
    _options: *const c_void,
) -> *mut c_void {
    if let Some(col) = unsafe { as_cg_color(color) } {
        Box::into_raw(Box::new(CGColorObj {
            magic: CG_COLOR_MAGIC,
            rgba: col.rgba,
        })) as *mut c_void
    } else {
        cg_color_create_generic_rgb(0.0, 0.0, 0.0, 1.0)
    }
}

pub extern "C" fn cg_image_get_data_provider(image: *const c_void) -> *mut c_void {
    let Some(img) = (unsafe { as_cg_image(image) }) else {
        return core::ptr::null_mut();
    };
    cg_data_provider_create_with_data(
        core::ptr::null_mut(),
        img.pixels.as_ptr(),
        img.pixels.len(),
        core::ptr::null(),
    )
}

pub extern "C" fn cg_font_get_units_per_em(_font: *const c_void) -> c_int {
    1000
}

pub extern "C" fn cg_display_rotation(_display: u32) -> f64 {
    0.0
}

pub extern "C" fn cg_event_get_location(_event: *const c_void) -> CGPoint {
    CG_POINT_ZERO
}

pub extern "C" fn cg_event_source_seconds_since_last(_state_id: i32, _event_type: u32) -> f64 {
    0.0
}

pub extern "C" fn cg_return_zero_u32() -> u32 {
    0
}

pub extern "C" fn cg_return_zero_i32() -> c_int {
    0
}

pub extern "C" fn cg_return_zero_i64() -> i64 {
    0
}

pub extern "C" fn cg_return_one_i32() -> c_int {
    1
}

pub extern "C" fn cg_return_zero_u8() -> u8 {
    0
}

pub extern "C" fn cg_return_neg_one_i32() -> c_int {
    -1
}

pub extern "C" fn cg_window_list_empty_array() -> *mut c_void {
    if let Some(b) = cf_bridge() {
        return (b.create_cf_array)(&[]);
    }
    core::ptr::null_mut()
}

#[repr(transparent)]
pub(crate) struct SyncPtr(pub(crate) *const c_void);
unsafe impl Sync for SyncPtr {}

pub(super) static K_IOSURFACE_KEYS: [usize; 10] = [101, 102, 103, 104, 105, 106, 107, 108, 109, 110];

// Note: macOS kIOSurface*/kCGColor* constants are CFStringRef pointers (pointer-to-CFStringRef symbol in Mach-O).
// Each `K_IOSURFACE_KEY_PTRS[i]` holds the address of its unique token so `*(const void**)sym`
// is a stable, unique pointer key in CFDictionary / CGColorGetConstantColor!
pub(crate) static K_IOSURFACE_KEY_PTRS: [SyncPtr; 10] = [
    SyncPtr((&raw const K_IOSURFACE_KEYS[0]) as *const c_void),
    SyncPtr((&raw const K_IOSURFACE_KEYS[1]) as *const c_void),
    SyncPtr((&raw const K_IOSURFACE_KEYS[2]) as *const c_void),
    SyncPtr((&raw const K_IOSURFACE_KEYS[3]) as *const c_void),
    SyncPtr((&raw const K_IOSURFACE_KEYS[4]) as *const c_void),
    SyncPtr((&raw const K_IOSURFACE_KEYS[5]) as *const c_void),
    SyncPtr((&raw const K_IOSURFACE_KEYS[6]) as *const c_void),
    SyncPtr((&raw const K_IOSURFACE_KEYS[7]) as *const c_void),
    SyncPtr((&raw const K_IOSURFACE_KEYS[8]) as *const c_void),
    SyncPtr((&raw const K_IOSURFACE_KEYS[9]) as *const c_void),
];

pub(super) type CfDictIntLookupFn = fn(*const c_void, *const c_void) -> Option<usize>;
pub(super) static CF_DICT_INT_LOOKUP: std::sync::RwLock<Option<CfDictIntLookupFn>> = std::sync::RwLock::new(None);

pub fn set_cf_dict_int_lookup(f: CfDictIntLookupFn) {
    if let Ok(mut g) = CF_DICT_INT_LOOKUP.write() {
        *g = Some(f);
    }
}

pub extern "C" fn io_surface_is_in_use(_s: *const c_void) -> u8 {
    0
}
