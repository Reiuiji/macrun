//! Stateful `NSBezierPath` vector path builder and `NSImage` `lockFocus`/`unlockFocus`,
//! `TIFFRepresentation`, and SF Symbols fallback helpers.

use super::*;

#[derive(Clone, Copy)]
pub(in crate::objc) enum BezierOp {
    MoveTo(f64, f64),
    LineTo(f64, f64),
    CurveTo(f64, f64, f64, f64, f64, f64),
    ClosePath,
    Oval(darwin_gui::coregraphics::CGRect),
    Arc {
        cx: f64,
        cy: f64,
        r: f64,
        start_deg: f64,
        end_deg: f64,
        clockwise: bool,
    },
}

#[derive(Clone)]
pub(in crate::objc) struct BezierPathState {
    pub(in crate::objc) ops: Vec<BezierOp>,
    pub(in crate::objc) line_width: f64,
}

impl Default for BezierPathState {
    fn default() -> Self {
        Self {
            ops: Vec::new(),
            line_width: 1.0,
        }
    }
}

pub(in crate::objc) static BEZIER_PATHS: crate::StateMap<usize, BezierPathState> =
    crate::StateMap::new();

struct ImageFocusFrame {
    img_ptr: usize,
    cg_ctx: usize,
    prev_ns_gctx: usize,
    ns_gctx_box: usize,
    _pixels: Vec<u8>,
}

thread_local! {
    static IMAGE_FOCUS_STACK: std::cell::RefCell<Vec<ImageFocusFrame>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

pub(in crate::objc) fn cleanup_drawing_ext(ptr: usize) {
    BEZIER_PATHS.lock().remove(&ptr);
}

fn append_oval_to_cg(ctx: *mut c_void, rect: darwin_gui::coregraphics::CGRect) {
    let cx = rect.origin.x + rect.size.width * 0.5;
    let cy = rect.origin.y + rect.size.height * 0.5;
    let rx = (rect.size.width * 0.5).abs();
    let ry = (rect.size.height * 0.5).abs();
    if rx <= 0.0 || ry <= 0.0 {
        return;
    }
    let steps = 32usize;
    for i in 0..=steps {
        let theta = (i as f64) * core::f64::consts::TAU / (steps as f64);
        let px = cx + rx * theta.cos();
        let py = cy + ry * theta.sin();
        if i == 0 {
            darwin_gui::coregraphics::cg_context_move_to_point(ctx, px, py);
        } else {
            darwin_gui::coregraphics::cg_context_add_line_to_point(ctx, px, py);
        }
    }
    darwin_gui::coregraphics::cg_context_close_path(ctx);
}

fn append_arc_to_cg(
    ctx: *mut c_void,
    cx: f64,
    cy: f64,
    r: f64,
    start_deg: f64,
    end_deg: f64,
    clockwise: bool,
) {
    if r <= 0.0 {
        return;
    }
    let s = start_deg.to_radians();
    let mut e = end_deg.to_radians();
    if clockwise {
        while e > s {
            e -= core::f64::consts::TAU;
        }
    } else {
        while e < s {
            e += core::f64::consts::TAU;
        }
    }
    let steps = 24usize;
    for i in 0..=steps {
        let t = (i as f64) / (steps as f64);
        let a = s + (e - s) * t;
        let px = cx + r * a.cos();
        let py = cy + r * a.sin();
        if i == 0 {
            darwin_gui::coregraphics::cg_context_move_to_point(ctx, px, py);
        } else {
            darwin_gui::coregraphics::cg_context_add_line_to_point(ctx, px, py);
        }
    }
}

pub(in crate::objc) fn replay_bezier_path_to_cg(path_ptr: usize, ctx: *mut c_void) -> Option<f64> {
    let st = BEZIER_PATHS.lock().get(&path_ptr).cloned()?;
    if st.ops.is_empty() {
        return None;
    }
    darwin_gui::coregraphics::cg_context_begin_path(ctx);
    for op in st.ops {
        match op {
            BezierOp::MoveTo(x, y) => darwin_gui::coregraphics::cg_context_move_to_point(ctx, x, y),
            BezierOp::LineTo(x, y) => darwin_gui::coregraphics::cg_context_add_line_to_point(ctx, x, y),
            BezierOp::CurveTo(x, y, c1x, c1y, c2x, c2y) => {
                darwin_gui::coregraphics::cg_context_add_curve_to_point(ctx, c1x, c1y, c2x, c2y, x, y);
            }
            BezierOp::ClosePath => darwin_gui::coregraphics::cg_context_close_path(ctx),
            BezierOp::Oval(r) => append_oval_to_cg(ctx, r),
            BezierOp::Arc {
                cx,
                cy,
                r,
                start_deg,
                end_deg,
                clockwise,
            } => append_arc_to_cg(ctx, cx, cy, r, start_deg, end_deg, clockwise),
        }
    }
    Some(st.line_width)
}

pub(in crate::objc) extern "C" fn objc_bezier_move_to(
    self_obj: *mut c_void,
    _sel: *const c_char,
    pt: darwin_gui::coregraphics::CGPoint,
) {
    if !self_obj.is_null() {
        BEZIER_PATHS
            .lock()
            .entry(self_obj as usize)
            .or_default()
            .ops
            .push(BezierOp::MoveTo(pt.x, pt.y));
    }
}

pub(in crate::objc) extern "C" fn objc_bezier_line_to(
    self_obj: *mut c_void,
    _sel: *const c_char,
    pt: darwin_gui::coregraphics::CGPoint,
) {
    if !self_obj.is_null() {
        BEZIER_PATHS
            .lock()
            .entry(self_obj as usize)
            .or_default()
            .ops
            .push(BezierOp::LineTo(pt.x, pt.y));
    }
}

pub(in crate::objc) extern "C" fn objc_bezier_curve_to(
    self_obj: *mut c_void,
    _sel: *const c_char,
    end_pt: darwin_gui::coregraphics::CGPoint,
    cp1: darwin_gui::coregraphics::CGPoint,
    cp2: darwin_gui::coregraphics::CGPoint,
) {
    if !self_obj.is_null() {
        BEZIER_PATHS
            .lock()
            .entry(self_obj as usize)
            .or_default()
            .ops
            .push(BezierOp::CurveTo(end_pt.x, end_pt.y, cp1.x, cp1.y, cp2.x, cp2.y));
    }
}

pub(in crate::objc) extern "C" fn objc_bezier_append_oval(
    self_obj: *mut c_void,
    _sel: *const c_char,
    rect: darwin_gui::coregraphics::CGRect,
) {
    if !self_obj.is_null() {
        BEZIER_PATHS
            .lock()
            .entry(self_obj as usize)
            .or_default()
            .ops
            .push(BezierOp::Oval(rect));
    }
}

pub(in crate::objc) extern "C" fn objc_bezier_append_arc(
    self_obj: *mut c_void,
    _sel: *const c_char,
    center: darwin_gui::coregraphics::CGPoint,
    radius: f64,
    start_angle: f64,
    end_angle: f64,
) {
    if !self_obj.is_null() {
        BEZIER_PATHS
            .lock()
            .entry(self_obj as usize)
            .or_default()
            .ops
            .push(BezierOp::Arc {
                cx: center.x,
                cy: center.y,
                r: radius,
                start_deg: start_angle,
                end_deg: end_angle,
                clockwise: false,
            });
    }
}

pub(in crate::objc) fn ns_image_lock_focus(img_obj: *mut c_void) {
    if img_obj.is_null() {
        return;
    }
    let sz = IMAGE_SIZES
        .lock()
        .get(&(img_obj as usize))
        .copied()
        .unwrap_or(darwin_gui::coregraphics::CGSize {
            width: 32.0,
            height: 32.0,
        });
    let w = (sz.width.round() as usize).clamp(1, 2048);
    let h = (sz.height.round() as usize).clamp(1, 2048);
    let mut pixels = vec![0u8; w * h * 4];
    let cg_ctx = darwin_gui::coregraphics::cg_bitmap_context_create(
        pixels.as_mut_ptr() as *mut c_void,
        w,
        h,
        8,
        w * 4,
        core::ptr::null(),
        0x2006,
    );
    if cg_ctx.is_null() {
        return;
    }
    if let Some(existing_cg) = NSIMAGE_CGIMAGES.lock().get(&(img_obj as usize)).copied().filter(|&p| p != 0) {
        darwin_gui::coregraphics::cg_context_draw_image(
            cg_ctx,
            darwin_gui::coregraphics::CGRect {
                origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                size: darwin_gui::coregraphics::CGSize { width: w as f64, height: h as f64 },
            },
            existing_cg as *const c_void,
        );
    }
    let ns_gctx = Box::into_raw(Box::new(NsGraphicsContextObj {
        isa: &raw const OBJC_CLASS_NSGRAPHICSCONTEXT,
        cg_ctx,
        flipped: false,
    })) as usize;
    let prev = CURRENT_NS_GRAPHICS_CTX.with(|c| {
        let p = c.get();
        c.set(ns_gctx);
        p
    });
    IMAGE_FOCUS_STACK.with(|s| {
        s.borrow_mut().push(ImageFocusFrame {
            img_ptr: img_obj as usize,
            cg_ctx: cg_ctx as usize,
            prev_ns_gctx: prev,
            ns_gctx_box: ns_gctx,
            _pixels: pixels,
        });
    });
}

pub(in crate::objc) fn ns_image_unlock_focus() {
    let frame_opt = IMAGE_FOCUS_STACK.with(|s| s.borrow_mut().pop());
    let Some(frame) = frame_opt else {
        return;
    };
    let cg_img = darwin_gui::coregraphics::cg_bitmap_context_create_image(frame.cg_ctx as *mut c_void);
    if !cg_img.is_null() {
        NSIMAGE_CGIMAGES
            .lock()
            .insert(frame.img_ptr, cg_img as usize);
    }
    CURRENT_NS_GRAPHICS_CTX.with(|c| c.set(frame.prev_ns_gctx));
    darwin_gui::coregraphics::cg_context_release(frame.cg_ctx as *mut c_void);
    unsafe {
        let _ = Box::from_raw(frame.ns_gctx_box as *mut NsGraphicsContextObj);
    }
}

pub(in crate::objc) fn ns_image_tiff_representation(img_obj: *mut c_void) -> *mut c_void {
    if img_obj.is_null() {
        return core::ptr::null_mut();
    }
    let cg_img = NSIMAGE_CGIMAGES
        .lock()
        .get(&(img_obj as usize))
        .copied()
        .unwrap_or(0) as *const c_void;
    let (w, h, rgba) = if !cg_img.is_null() {
        let w = darwin_gui::coregraphics::cg_image_get_width(cg_img).clamp(1, 2048);
        let h = darwin_gui::coregraphics::cg_image_get_height(cg_img).clamp(1, 2048);
        let mut bgra = vec![0u8; w * h * 4];
        let ctx = darwin_gui::coregraphics::cg_bitmap_context_create(
            bgra.as_mut_ptr() as *mut c_void,
            w,
            h,
            8,
            w * 4,
            core::ptr::null(),
            0x2006,
        );
        if !ctx.is_null() {
            darwin_gui::coregraphics::cg_context_draw_image(
                ctx,
                darwin_gui::coregraphics::CGRect {
                    origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                    size: darwin_gui::coregraphics::CGSize { width: w as f64, height: h as f64 },
                },
                cg_img,
            );
            darwin_gui::coregraphics::cg_context_release(ctx);
        }
        let mut rgba = vec![0u8; w * h * 4];
        for (src, dst) in bgra.chunks_exact(4).zip(rgba.chunks_exact_mut(4)) {
            dst[0] = src[2];
            dst[1] = src[1];
            dst[2] = src[0];
            dst[3] = src[3];
        }
        (w as u32, h as u32, rgba)
    } else {
        (16u32, 16u32, vec![0u8; 16 * 16 * 4])
    };
    let bytes = encode_rgba_tiff_v6(w, h, &rgba);
    cf::cf_data_create(core::ptr::null(), bytes.as_ptr(), bytes.len() as isize)
}

/// Minimal standard little-endian uncompressed RGBA TIFF 6.0 encoder (zero external deps).
fn encode_rgba_tiff_v6(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
    let pixel_bytes = rgba.len() as u32;
    let ifd_offset: u32 = 8;
    let num_entries: u16 = 11;
    // IFD: 2 (count) + 11 * 12 (entries) + 4 (next_ifd=0) = 138 bytes
    let bps_offset: u32 = ifd_offset + 2 + (num_entries as u32) * 12 + 4; // 146 (8 bytes: 4x u16)
    let strip_offset: u32 = bps_offset + 8; // 154

    let mut out = Vec::with_capacity(strip_offset as usize + rgba.len());
    // Header: "II", 42, IFD offset
    out.extend_from_slice(b"II");
    out.extend_from_slice(&42u16.to_le_bytes());
    out.extend_from_slice(&ifd_offset.to_le_bytes());
    out.extend_from_slice(&num_entries.to_le_bytes());
    let mut push_tag = |tag: u16, ty: u16, count: u32, val: u32| {
        out.extend_from_slice(&tag.to_le_bytes());
        out.extend_from_slice(&ty.to_le_bytes());
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(&val.to_le_bytes());
    };
    push_tag(256, 4, 1, w);             // ImageWidth (LONG)
    push_tag(257, 4, 1, h);             // ImageLength (LONG)
    push_tag(258, 3, 4, bps_offset);    // BitsPerSample (4x SHORT -> 8,8,8,8)
    push_tag(259, 3, 1, 1);             // Compression = None
    push_tag(262, 3, 1, 2);             // PhotometricInterpretation = RGB
    push_tag(273, 4, 1, strip_offset);  // StripOffsets
    push_tag(277, 3, 1, 4);             // SamplesPerPixel = 4 (RGBA)
    push_tag(278, 4, 1, h);             // RowsPerStrip
    push_tag(279, 4, 1, pixel_bytes);   // StripByteCounts
    push_tag(284, 3, 1, 1);             // PlanarConfiguration = Chunky
    push_tag(338, 3, 1, 2);             // ExtraSamples = Unassociated Alpha
    out.extend_from_slice(&0u32.to_le_bytes()); // Next IFD = 0
    for _ in 0..4 {
        out.extend_from_slice(&8u16.to_le_bytes());
    }
    out.extend_from_slice(rgba);
    out
}

pub(in crate::objc) fn ns_image_system_symbol(name_cf: *const c_void) -> *mut c_void {
    let name = cf::read_cf_string(name_cf).unwrap_or_default();
    let img = objc_alloc((&raw const OBJC_CLASS_NSIMAGE) as *mut c_void);
    if img.is_null() {
        return core::ptr::null_mut();
    }
    IMAGE_SIZES.lock().insert(
        img as usize,
        darwin_gui::coregraphics::CGSize { width: 18.0, height: 18.0 },
    );
    if !name.is_empty() {
        NSIMAGE_NAMES.lock().insert(img as usize, name.clone());
    }
    // Render a crisp 18x18 monochrome vector fallback glyph so SF Symbols are visibly non-empty.
    let w = 18usize;
    let h = 18usize;
    let mut pixels = vec![0u8; w * h * 4];
    let ctx = darwin_gui::coregraphics::cg_bitmap_context_create(
        pixels.as_mut_ptr() as *mut c_void,
        w,
        h,
        8,
        w * 4,
        core::ptr::null(),
        0x2006,
    );
    if !ctx.is_null() {
        darwin_gui::coregraphics::cg_context_set_rgb_stroke_color(ctx, 0.9, 0.9, 0.92, 1.0);
        darwin_gui::coregraphics::cg_context_set_line_width(ctx, 1.5);
        darwin_gui::coregraphics::cg_context_stroke_rect(
            ctx,
            darwin_gui::coregraphics::CGRect {
                origin: darwin_gui::coregraphics::CGPoint { x: 3.0, y: 3.0 },
                size: darwin_gui::coregraphics::CGSize { width: 12.0, height: 12.0 },
            },
        );
        let cg_img = darwin_gui::coregraphics::cg_bitmap_context_create_image(ctx);
        if !cg_img.is_null() {
            NSIMAGE_CGIMAGES.lock().insert(img as usize, cg_img as usize);
        }
        darwin_gui::coregraphics::cg_context_release(ctx);
    }
    img
}
