use super::*;

// ============================================================================
// CGColorSpace & CGBitmapContext
// ============================================================================

pub(super) static SRGB_COLORSPACE_TAG: usize = 0x5352_4742;
pub(super) static GRAY_COLORSPACE_TAG: usize = 0x4752_4159;

pub extern "C" fn cg_color_space_create_rgb() -> *mut c_void {
    (&raw const SRGB_COLORSPACE_TAG) as *mut c_void
}

pub extern "C" fn cg_color_space_create_gray() -> *mut c_void {
    (&raw const GRAY_COLORSPACE_TAG) as *mut c_void
}

pub extern "C" fn cg_color_space_retain(cs: *mut c_void) -> *mut c_void {
    cs
}

pub extern "C" fn cg_color_space_release(_cs: *mut c_void) {}

pub(super) const CG_COLOR_MAGIC: u64 = 0x4347_434f_4c4f_525f;

#[repr(C)]
pub(super) struct CGColorObj {
    pub(super) magic: u64,
    pub(super) rgba: [f64; 4],
}

pub(super) static WHITE_CG_COLOR: CGColorObj = CGColorObj {
    magic: CG_COLOR_MAGIC,
    rgba: [1.0, 1.0, 1.0, 1.0],
};
pub(super) static BLACK_CG_COLOR: CGColorObj = CGColorObj {
    magic: CG_COLOR_MAGIC,
    rgba: [0.0, 0.0, 0.0, 1.0],
};
pub(super) static CLEAR_CG_COLOR: CGColorObj = CGColorObj {
    magic: CG_COLOR_MAGIC,
    rgba: [0.0, 0.0, 0.0, 0.0],
};

#[inline]
pub(super) fn is_valid_ptr_addr(ptr: *const c_void) -> bool {
    let a = ptr as usize;
    a >= 0x10000 && a < 0x0000_7fff_ffff_ffff && (a & 7) == 0
}

pub(super) unsafe fn as_cg_color<'a>(c: *const c_void) -> Option<&'a CGColorObj> {
    if !is_valid_ptr_addr(c) {
        return None;
    }
    let obj = unsafe { &*(c as *const CGColorObj) };
    if obj.magic == CG_COLOR_MAGIC {
        Some(obj)
    } else {
        None
    }
}

pub fn read_cg_color_rgba(c: *const c_void) -> Option<[f64; 4]> {
    unsafe { as_cg_color(c) }.map(|col| col.rgba)
}

pub extern "C" fn cg_color_create(space: *const c_void, components: *const f64) -> *mut c_void {
    let rgba = if components.is_null() {
        [0.0, 0.0, 0.0, 1.0]
    } else if space as usize == (&raw const GRAY_COLORSPACE_TAG) as usize {
        let g = unsafe { *components };
        let a = unsafe { *components.add(1) };
        [g, g, g, a]
    } else {
        unsafe {
            [
                *components,
                *components.add(1),
                *components.add(2),
                *components.add(3),
            ]
        }
    };
    Box::into_raw(Box::new(CGColorObj {
        magic: CG_COLOR_MAGIC,
        rgba,
    })) as *mut c_void
}

pub extern "C" fn cg_color_create_generic_rgb(r: f64, g: f64, b: f64, a: f64) -> *mut c_void {
    Box::into_raw(Box::new(CGColorObj {
        magic: CG_COLOR_MAGIC,
        rgba: [r, g, b, a],
    })) as *mut c_void
}

pub extern "C" fn cg_color_get_constant_color(name: *const c_void) -> *mut c_void {
    if name as usize == (&raw const K_IOSURFACE_KEYS[9]) as usize {
        return (&raw const WHITE_CG_COLOR) as *mut c_void;
    }
    if name as usize == (&raw const K_IOSURFACE_KEYS[8]) as usize {
        return (&raw const BLACK_CG_COLOR) as *mut c_void;
    }
    if let Some(b) = cf_bridge() {
        if let Some(s) = (b.read_cf_string)(name) {
            if s.contains("White") {
                return (&raw const WHITE_CG_COLOR) as *mut c_void;
            }
            if s.contains("Clear") {
                return (&raw const CLEAR_CG_COLOR) as *mut c_void;
            }
        }
    }
    (&raw const BLACK_CG_COLOR) as *mut c_void
}

// ============================================================================
// CGPath (mutable & immutable element list)
// ============================================================================

pub(super) const CG_PATH_MAGIC: u64 = 0x4347_5041_5448_315f;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CGPathElement {
    pub ty: i32,
    pub points: *mut CGPoint,
}

#[repr(C)]
pub(super) struct CGPathObj {
    pub(super) magic: u64,
    pub(super) refcount: AtomicUsize,
    pub(super) elems: Vec<(i32, [CGPoint; 3])>,
}

pub fn cg_path_from_elements(elems: Vec<(i32, [CGPoint; 3])>) -> *mut c_void {
    Box::into_raw(Box::new(CGPathObj {
        magic: CG_PATH_MAGIC,
        refcount: AtomicUsize::new(1),
        elems,
    })) as *mut c_void
}

pub(super) unsafe fn as_cg_path<'a>(p: *const c_void) -> Option<&'a CGPathObj> {
    if !is_valid_ptr_addr(p) {
        return None;
    }
    let obj = unsafe { &*(p as *const CGPathObj) };
    if obj.magic == CG_PATH_MAGIC {
        Some(obj)
    } else {
        None
    }
}

pub(super) unsafe fn as_cg_path_mut<'a>(p: *mut c_void) -> Option<&'a mut CGPathObj> {
    if !is_valid_ptr_addr(p) {
        return None;
    }
    let obj = unsafe { &mut *(p as *mut CGPathObj) };
    if obj.magic == CG_PATH_MAGIC {
        Some(obj)
    } else {
        None
    }
}

#[inline]
pub(super) fn apply_opt_transform(m: *const CGAffineTransform, x: f64, y: f64) -> CGPoint {
    if is_valid_ptr_addr(m as *const c_void) {
        let t = unsafe { *m };
        CGPoint {
            x: x * t.a + y * t.c + t.tx,
            y: x * t.b + y * t.d + t.ty,
        }
    } else {
        CGPoint { x, y }
    }
}

pub(super) fn push_rect_elems(elems: &mut Vec<(i32, [CGPoint; 3])>, m: *const CGAffineTransform, rect: CGRect) {
    let x0 = rect.origin.x;
    let y0 = rect.origin.y;
    let x1 = x0 + rect.size.width;
    let y1 = y0 + rect.size.height;
    let p0 = apply_opt_transform(m, x0, y0);
    let p1 = apply_opt_transform(m, x1, y0);
    let p2 = apply_opt_transform(m, x1, y1);
    let p3 = apply_opt_transform(m, x0, y1);
    elems.push((0, [p0, CG_POINT_ZERO, CG_POINT_ZERO]));
    elems.push((1, [p1, CG_POINT_ZERO, CG_POINT_ZERO]));
    elems.push((1, [p2, CG_POINT_ZERO, CG_POINT_ZERO]));
    elems.push((1, [p3, CG_POINT_ZERO, CG_POINT_ZERO]));
    elems.push((4, [CG_POINT_ZERO; 3]));
}

pub(super) fn push_rounded_rect_elems(
    elems: &mut Vec<(i32, [CGPoint; 3])>,
    m: *const CGAffineTransform,
    rect: CGRect,
    corner_w: f64,
    corner_h: f64,
) {
    let w = rect.size.width;
    let h = rect.size.height;
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    let rx = corner_w.clamp(0.0, w * 0.5);
    let ry = corner_h.clamp(0.0, h * 0.5);
    if rx < 1e-6 || ry < 1e-6 {
        push_rect_elems(elems, m, rect);
        return;
    }
    const K: f64 = 0.552_284_749_830_793_6;
    let x0 = rect.origin.x;
    let y0 = rect.origin.y;
    let x1 = x0 + w;
    let y1 = y0 + h;
    let kx = rx * K;
    let ky = ry * K;
    let pt = |x: f64, y: f64| apply_opt_transform(m, x, y);

    elems.push((0, [pt(x0 + rx, y0), CG_POINT_ZERO, CG_POINT_ZERO]));
    elems.push((1, [pt(x1 - rx, y0), CG_POINT_ZERO, CG_POINT_ZERO]));
    elems.push((3, [pt(x1 - rx + kx, y0), pt(x1, y0 + ry - ky), pt(x1, y0 + ry)]));
    elems.push((1, [pt(x1, y1 - ry), CG_POINT_ZERO, CG_POINT_ZERO]));
    elems.push((3, [pt(x1, y1 - ry + ky), pt(x1 - rx + kx, y1), pt(x1 - rx, y1)]));
    elems.push((1, [pt(x0 + rx, y1), CG_POINT_ZERO, CG_POINT_ZERO]));
    elems.push((3, [pt(x0 + rx - kx, y1), pt(x0, y1 - ry + ky), pt(x0, y1 - ry)]));
    elems.push((1, [pt(x0, y0 + ry), CG_POINT_ZERO, CG_POINT_ZERO]));
    elems.push((3, [pt(x0, y0 + ry - ky), pt(x0 + rx - kx, y0), pt(x0 + rx, y0)]));
    elems.push((4, [CG_POINT_ZERO; 3]));
}

pub(super) fn push_ellipse_elems(elems: &mut Vec<(i32, [CGPoint; 3])>, m: *const CGAffineTransform, rect: CGRect) {
    let rx = rect.size.width * 0.5;
    let ry = rect.size.height * 0.5;
    if rx <= 0.0 || ry <= 0.0 {
        return;
    }
    push_rounded_rect_elems(elems, m, rect, rx, ry);
}

pub(super) fn flatten_path_elems(
    elems: &[(i32, [CGPoint; 3])],
    ctm: Option<CGAffineTransform>,
    ctx_h: Option<f64>,
) -> Vec<(Vec<(f64, f64)>, bool)> {
    let xform = |p: CGPoint| -> (f64, f64) {
        let (gx, gy) = if let Some(t) = ctm {
            (p.x * t.a + p.y * t.c + t.tx, p.x * t.b + p.y * t.d + t.ty)
        } else {
            (p.x, p.y)
        };
        if let Some(h) = ctx_h {
            (gx, h - gy)
        } else {
            (gx, gy)
        }
    };
    let mut subpaths: Vec<(Vec<(f64, f64)>, bool)> = Vec::new();
    let mut cur: Vec<(f64, f64)> = Vec::new();
    let mut cur_pt = (0.0f64, 0.0f64);
    for &(ty, pts) in elems {
        match ty {
            0 => {
                if !cur.is_empty() {
                    subpaths.push((core::mem::take(&mut cur), false));
                }
                cur_pt = xform(pts[0]);
                cur.push(cur_pt);
            }
            1 => {
                let p = xform(pts[0]);
                if cur.is_empty() {
                    cur.push(cur_pt);
                }
                cur.push(p);
                cur_pt = p;
            }
            2 => {
                let p0 = cur_pt;
                let p1 = xform(pts[0]);
                let p2 = xform(pts[1]);
                if cur.is_empty() {
                    cur.push(p0);
                }
                let steps = 12usize;
                for i in 1..=steps {
                    let t = i as f64 / steps as f64;
                    let mt = 1.0 - t;
                    let x = mt * mt * p0.0 + 2.0 * mt * t * p1.0 + t * t * p2.0;
                    let y = mt * mt * p0.1 + 2.0 * mt * t * p1.1 + t * t * p2.1;
                    cur.push((x, y));
                }
                cur_pt = p2;
            }
            3 => {
                let p0 = cur_pt;
                let p1 = xform(pts[0]);
                let p2 = xform(pts[1]);
                let p3 = xform(pts[2]);
                if cur.is_empty() {
                    cur.push(p0);
                }
                let steps = 16usize;
                for i in 1..=steps {
                    let t = i as f64 / steps as f64;
                    let mt = 1.0 - t;
                    let mt2 = mt * mt;
                    let t2 = t * t;
                    let x = mt2 * mt * p0.0
                        + 3.0 * mt2 * t * p1.0
                        + 3.0 * mt * t2 * p2.0
                        + t2 * t * p3.0;
                    let y = mt2 * mt * p0.1
                        + 3.0 * mt2 * t * p1.1
                        + 3.0 * mt * t2 * p2.1
                        + t2 * t * p3.1;
                    cur.push((x, y));
                }
                cur_pt = p3;
            }
            4 => {
                if !cur.is_empty() {
                    let first = cur[0];
                    if (cur_pt.0 - first.0).abs() > 1e-6 || (cur_pt.1 - first.1).abs() > 1e-6 {
                        cur.push(first);
                    }
                    cur_pt = first;
                    subpaths.push((core::mem::take(&mut cur), true));
                }
            }
            _ => {}
        }
    }
    if !cur.is_empty() {
        subpaths.push((cur, false));
    }
    subpaths
}

pub(super) fn point_in_subpaths(subpaths: &[(Vec<(f64, f64)>, bool)], px: f64, py: f64, eo_fill: bool) -> bool {
    let mut winding = 0i32;
    let mut crossings = 0i32;
    for (pts, _) in subpaths {
        if pts.len() < 2 {
            continue;
        }
        let n = pts.len();
        for i in 0..n {
            let (x0, y0) = pts[i];
            let (x1, y1) = pts[(i + 1) % n];
            if (y0 <= py && y1 > py) || (y1 <= py && y0 > py) {
                let t = (py - y0) / (y1 - y0);
                let ix = x0 + t * (x1 - x0);
                if px < ix {
                    crossings += 1;
                    if y1 > y0 {
                        winding += 1;
                    } else {
                        winding -= 1;
                    }
                }
            }
        }
    }
    if eo_fill {
        (crossings & 1) != 0
    } else {
        winding != 0
    }
}

pub extern "C" fn cg_path_create_mutable() -> *mut c_void {
    cg_path_from_elements(Vec::new())
}

pub extern "C" fn cg_path_create_copy(path: *const c_void) -> *mut c_void {
    match unsafe { as_cg_path(path) } {
        Some(p) => cg_path_from_elements(p.elems.clone()),
        None => core::ptr::null_mut(),
    }
}

pub extern "C" fn cg_path_create_with_rect(rect: CGRect, transform: *const CGAffineTransform) -> *mut c_void {
    let mut elems = Vec::with_capacity(5);
    push_rect_elems(&mut elems, transform, rect);
    cg_path_from_elements(elems)
}

pub extern "C" fn cg_path_create_with_rounded_rect(
    rect: CGRect,
    corner_width: f64,
    corner_height: f64,
    transform: *const CGAffineTransform,
) -> *mut c_void {
    let mut elems = Vec::with_capacity(10);
    push_rounded_rect_elems(&mut elems, transform, rect, corner_width, corner_height);
    cg_path_from_elements(elems)
}

pub extern "C" fn cg_path_create_with_ellipse_in_rect(
    rect: CGRect,
    transform: *const CGAffineTransform,
) -> *mut c_void {
    let mut elems = Vec::with_capacity(10);
    push_ellipse_elems(&mut elems, transform, rect);
    cg_path_from_elements(elems)
}

pub extern "C" fn cg_path_move_to_point(
    path: *mut c_void,
    m: *const CGAffineTransform,
    x: f64,
    y: f64,
) {
    if let Some(p) = unsafe { as_cg_path_mut(path) } {
        let pt = apply_opt_transform(m, x, y);
        p.elems.push((0, [pt, CG_POINT_ZERO, CG_POINT_ZERO]));
    }
}

pub extern "C" fn cg_path_add_line_to_point(
    path: *mut c_void,
    m: *const CGAffineTransform,
    x: f64,
    y: f64,
) {
    if let Some(p) = unsafe { as_cg_path_mut(path) } {
        let pt = apply_opt_transform(m, x, y);
        p.elems.push((1, [pt, CG_POINT_ZERO, CG_POINT_ZERO]));
    }
}

pub extern "C" fn cg_path_add_quad_curve_to_point(
    path: *mut c_void,
    m: *const CGAffineTransform,
    cpx: f64,
    cpy: f64,
    x: f64,
    y: f64,
) {
    if let Some(p) = unsafe { as_cg_path_mut(path) } {
        let cp = apply_opt_transform(m, cpx, cpy);
        let end = apply_opt_transform(m, x, y);
        p.elems.push((2, [cp, end, CG_POINT_ZERO]));
    }
}

pub extern "C" fn cg_path_add_curve_to_point(
    path: *mut c_void,
    m: *const CGAffineTransform,
    cp1x: f64,
    cp1y: f64,
    cp2x: f64,
    cp2y: f64,
    x: f64,
    y: f64,
) {
    if let Some(p) = unsafe { as_cg_path_mut(path) } {
        let c1 = apply_opt_transform(m, cp1x, cp1y);
        let c2 = apply_opt_transform(m, cp2x, cp2y);
        let end = apply_opt_transform(m, x, y);
        p.elems.push((3, [c1, c2, end]));
    }
}

pub extern "C" fn cg_path_add_rect(path: *mut c_void, m: *const CGAffineTransform, rect: CGRect) {
    if let Some(p) = unsafe { as_cg_path_mut(path) } {
        push_rect_elems(&mut p.elems, m, rect);
    }
}

pub extern "C" fn cg_path_add_rounded_rect(
    path: *mut c_void,
    m: *const CGAffineTransform,
    rect: CGRect,
    corner_width: f64,
    corner_height: f64,
) {
    if let Some(p) = unsafe { as_cg_path_mut(path) } {
        push_rounded_rect_elems(&mut p.elems, m, rect, corner_width, corner_height);
    }
}

pub extern "C" fn cg_context_add_ellipse_in_rect(ctx: *mut c_void, rect: CGRect) {
    let p = cg_path_create_mutable();
    if !p.is_null() {
        cg_path_add_ellipse_in_rect(p, core::ptr::null(), rect);
        cg_context_add_path(ctx, p);
        cg_path_release(p);
    }
}

pub extern "C" fn cg_path_add_ellipse_in_rect(
    path: *mut c_void,
    m: *const CGAffineTransform,
    rect: CGRect,
) {
    if let Some(p) = unsafe { as_cg_path_mut(path) } {
        push_ellipse_elems(&mut p.elems, m, rect);
    }
}

pub extern "C" fn cg_path_close_subpath(path: *mut c_void) {
    if let Some(p) = unsafe { as_cg_path_mut(path) } {
        p.elems.push((4, [CG_POINT_ZERO; 3]));
    }
}

pub extern "C" fn cg_path_contains_point(
    path: *const c_void,
    m: *const CGAffineTransform,
    point: CGPoint,
    eo_fill: u8,
) -> u8 {
    let Some(p) = (unsafe { as_cg_path(path) }) else {
        return 0;
    };
    let ctm = if is_valid_ptr_addr(m as *const c_void) {
        Some(unsafe { *m })
    } else {
        None
    };
    let subpaths = flatten_path_elems(&p.elems, ctm, None);
    u8::from(point_in_subpaths(&subpaths, point.x, point.y, eo_fill != 0))
}

pub fn cg_path_bounding_rect(path: *const c_void) -> Option<CGRect> {
    let p = unsafe { as_cg_path(path) }?;
    let subpaths = flatten_path_elems(&p.elems, None, None);
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for (pts, _) in &subpaths {
        for &(x, y) in pts {
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
        }
    }
    if min_x.is_finite() && min_y.is_finite() && max_x >= min_x && max_y >= min_y {
        Some(CGRect {
            origin: CGPoint { x: min_x, y: min_y },
            size: CGSize {
                width: max_x - min_x,
                height: max_y - min_y,
            },
        })
    } else {
        None
    }
}

pub extern "C" fn cg_path_get_bounding_box(path: *const c_void) -> CGRect {
    cg_path_bounding_rect(path).unwrap_or(CGRect {
        origin: CGPoint { x: f64::INFINITY, y: f64::INFINITY },
        size: CGSize { width: 0.0, height: 0.0 },
    })
}
