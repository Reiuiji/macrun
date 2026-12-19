use super::*;

// ============================================================================
// CGGradient
// ============================================================================

pub(super) const CG_GRADIENT_MAGIC: u64 = 0x4347_4752_4144_315f;

#[repr(C)]
pub(super) struct CGGradientObj {
    pub(super) magic: u64,
    pub(super) refcount: AtomicUsize,
    pub(super) stops: Vec<(f64, [f64; 4])>,
}

pub(super) unsafe fn as_cg_gradient<'a>(g: *const c_void) -> Option<&'a CGGradientObj> {
    if !is_valid_ptr_addr(g) {
        return None;
    }
    let obj = unsafe { &*(g as *const CGGradientObj) };
    if obj.magic == CG_GRADIENT_MAGIC {
        Some(obj)
    } else {
        None
    }
}

pub extern "C" fn cg_gradient_create_with_color_components(
    space: *const c_void,
    components: *const f64,
    locations: *const f64,
    count: usize,
) -> *mut c_void {
    if components.is_null() || count == 0 || count > 1024 {
        return core::ptr::null_mut();
    }
    let is_gray = space as usize == (&raw const GRAY_COLORSPACE_TAG) as usize;
    let stride = if is_gray { 2 } else { 4 };
    let mut stops = Vec::with_capacity(count);
    for i in 0..count {
        let loc = if !locations.is_null() {
            unsafe { *locations.add(i) }
        } else if count == 1 {
            0.0
        } else {
            i as f64 / (count - 1) as f64
        };
        let rgba = unsafe {
            if is_gray {
                let g = *components.add(i * stride);
                let a = *components.add(i * stride + 1);
                [g, g, g, a]
            } else {
                [
                    *components.add(i * stride),
                    *components.add(i * stride + 1),
                    *components.add(i * stride + 2),
                    *components.add(i * stride + 3),
                ]
            }
        };
        stops.push((loc.clamp(0.0, 1.0), rgba));
    }
    stops.sort_by(|a, b| a.0.total_cmp(&b.0));
    Box::into_raw(Box::new(CGGradientObj {
        magic: CG_GRADIENT_MAGIC,
        refcount: AtomicUsize::new(1),
        stops,
    })) as *mut c_void
}

pub extern "C" fn cg_gradient_retain(gradient: *mut c_void) -> *mut c_void {
    if let Some(obj) = unsafe { as_cg_gradient(gradient) } {
        obj.refcount.fetch_add(1, Ordering::Relaxed);
        gradient
    } else {
        core::ptr::null_mut()
    }
}

#[inline]
pub(super) fn dec_ref_and_should_free(rc: &AtomicUsize) -> bool {
    rc.try_update(Ordering::AcqRel, Ordering::Acquire, |cur| cur.checked_sub(1)) == Ok(1)
}

pub extern "C" fn cg_gradient_release(gradient: *mut c_void) {
    let should_free = unsafe { as_cg_gradient(gradient) }
        .is_some_and(|obj| dec_ref_and_should_free(&obj.refcount));
    if should_free {
        unsafe {
            let ptr = gradient as *mut CGGradientObj;
            core::ptr::write_volatile(&raw mut (*ptr).magic, 0);
            drop(Box::from_raw(ptr));
        }
    }
}

pub(super) fn sample_gradient(stops: &[(f64, [f64; 4])], t: f64) -> [f64; 4] {
    if stops.is_empty() {
        return [0.0, 0.0, 0.0, 0.0];
    }
    if t <= stops[0].0 || stops.len() == 1 {
        return stops[0].1;
    }
    let last = stops[stops.len() - 1];
    if t >= last.0 {
        return last.1;
    }
    for w in stops.windows(2) {
        let (t0, c0) = w[0];
        let (t1, c1) = w[1];
        if t >= t0 && t <= t1 {
            let f = if (t1 - t0).abs() < 1e-9 {
                0.0
            } else {
                (t - t0) / (t1 - t0)
            };
            return [
                c0[0] + (c1[0] - c0[0]) * f,
                c0[1] + (c1[1] - c0[1]) * f,
                c0[2] + (c1[2] - c0[2]) * f,
                c0[3] + (c1[3] - c0[3]) * f,
            ];
        }
    }
    last.1
}

pub type CGPathApplierFunction = extern "C" fn(*mut c_void, *const CGPathElement);

pub extern "C" fn cg_path_apply(
    path: *const c_void,
    info: *mut c_void,
    func: Option<CGPathApplierFunction>,
) {
    let (Some(p), Some(f)) = (unsafe { as_cg_path(path) }, func) else {
        return;
    };
    for (ty, pts) in &p.elems {
        let mut local = *pts;
        let el = CGPathElement {
            ty: *ty,
            points: local.as_mut_ptr(),
        };
        f(info, &el);
    }
}

pub extern "C" fn cg_path_is_empty(path: *const c_void) -> u8 {
    match unsafe { as_cg_path(path) } {
        Some(p) if !p.elems.is_empty() => 0,
        _ => 1,
    }
}

pub fn retain_cg_path_if_valid(p: *mut c_void) -> bool {
    match unsafe { as_cg_path(p) } {
        Some(obj) => {
            obj.refcount.fetch_add(1, Ordering::Relaxed);
            true
        }
        None => false,
    }
}

pub fn release_cg_path_if_valid(p: *mut c_void) -> bool {
    let Some(obj) = (unsafe { as_cg_path(p) }) else {
        return false;
    };
    if dec_ref_and_should_free(&obj.refcount) {
        unsafe {
            let ptr = p as *mut CGPathObj;
            core::ptr::write_volatile(&raw mut (*ptr).magic, 0);
            drop(Box::from_raw(ptr));
        }
    }
    true
}

pub extern "C" fn cg_path_retain(path: *mut c_void) -> *mut c_void {
    retain_cg_path_if_valid(path);
    path
}

pub extern "C" fn cg_path_release(path: *mut c_void) {
    release_cg_path_if_valid(path);
}

pub(super) const CG_DP_MAGIC: u64 = 0x4347_4450_524f_5631;

#[repr(C)]
pub(super) struct CGDataProviderObj {
    pub(super) magic: u64,
    pub(super) refcount: AtomicUsize,
    pub(super) bytes: Vec<u8>,
}

#[inline]
pub(super) unsafe fn as_cg_data_provider<'a>(provider: *const c_void) -> Option<&'a CGDataProviderObj> {
    if !is_valid_ptr_addr(provider) {
        return None;
    }
    let obj = unsafe { &*(provider as *const CGDataProviderObj) };
    if obj.magic == CG_DP_MAGIC {
        Some(obj)
    } else {
        None
    }
}

pub fn data_provider_bytes(provider: *const c_void) -> Option<Vec<u8>> {
    unsafe { as_cg_data_provider(provider) }.map(|obj| obj.bytes.clone())
}

pub extern "C" fn cg_data_provider_create_with_cfdata(data: *const c_void) -> *mut c_void {
    let bytes = cf_bridge()
        .and_then(|b| (b.read_cf_data)(data))
        .unwrap_or_default();
    Box::into_raw(Box::new(CGDataProviderObj {
        magic: CG_DP_MAGIC,
        refcount: AtomicUsize::new(1),
        bytes,
    })) as *mut c_void
}

pub extern "C" fn cg_data_provider_create_with_data(
    info: *mut c_void,
    data: *const u8,
    size: usize,
    release_cb: *const c_void,
) -> *mut c_void {
    let bytes = if !data.is_null() && size > 0 && size <= 128 * 1024 * 1024 {
        unsafe { core::slice::from_raw_parts(data, size) }.to_vec()
    } else {
        Vec::new()
    };
    if !release_cb.is_null() {
        let cb: extern "C" fn(*mut c_void, *const u8, usize) =
            unsafe { core::mem::transmute(release_cb) };
        cb(info, data, size);
    }
    Box::into_raw(Box::new(CGDataProviderObj {
        magic: CG_DP_MAGIC,
        refcount: AtomicUsize::new(1),
        bytes,
    })) as *mut c_void
}

pub extern "C" fn cg_data_provider_copy_data(provider: *const c_void) -> *mut c_void {
    let bytes = data_provider_bytes(provider).unwrap_or_default();
    cf_bridge()
        .map(|b| (b.create_cf_data)(&bytes))
        .unwrap_or(core::ptr::null_mut())
}

pub extern "C" fn cg_data_provider_retain(provider: *mut c_void) -> *mut c_void {
    if let Some(obj) = unsafe { as_cg_data_provider(provider) } {
        obj.refcount.fetch_add(1, Ordering::Relaxed);
    }
    provider
}

pub extern "C" fn cg_data_provider_release(provider: *mut c_void) {
    let should_free = unsafe { as_cg_data_provider(provider) }
        .is_some_and(|obj| dec_ref_and_should_free(&obj.refcount));
    if should_free {
        unsafe {
            let ptr = provider as *mut CGDataProviderObj;
            core::ptr::write_volatile(&raw mut (*ptr).magic, 0);
            drop(Box::from_raw(ptr));
        }
    }
}

pub(super) const CG_CTX_MAGIC: u64 = 0x4347_4354_5831_5f5f;

#[derive(Clone)]
pub(super) struct CGPatternTile {
    pub(super) width: usize,
    pub(super) height: usize,
    pub(super) x_step: f64,
    pub(super) y_step: f64,
    pub(super) rgba: Vec<u8>, // top-down RGBA8888 (premultiplied or straight)
    pub(super) alpha: f64,
}

#[repr(C)]
pub struct CGPatternCallbacks {
    pub version: u32,
    pub draw_pattern: Option<extern "C" fn(*mut c_void, *mut c_void)>,
    pub release_info: Option<extern "C" fn(*mut c_void)>,
}

const CG_PATTERN_MAGIC: u64 = 0x4347_5041_5454_4552; // "CGPATTER"

#[repr(C)]
struct CGPatternObj {
    magic: u64,
    refcount: AtomicUsize,
    tile: CGPatternTile,
    info: *mut c_void,
    release_info: Option<extern "C" fn(*mut c_void)>,
}

pub extern "C" fn cg_color_space_create_pattern(_base: *const c_void) -> *mut c_void {
    cg_color_space_create_rgb()
}

pub extern "C" fn cg_pattern_create(
    info: *mut c_void,
    bounds: CGRect,
    _matrix: CGAffineTransform,
    x_step: f64,
    y_step: f64,
    _tiling: i32,
    _is_colored: bool,
    callbacks: *const CGPatternCallbacks,
) -> *mut c_void {
    let w = (bounds.size.width.ceil().max(1.0) as usize).min(1024);
    let h = (bounds.size.height.ceil().max(1.0) as usize).min(1024);
    let mut rgba = vec![0u8; w * h * 4];
    let tile_ctx = cg_bitmap_context_create(
        rgba.as_mut_ptr() as *mut c_void,
        w,
        h,
        8,
        w * 4,
        core::ptr::null(),
        1 | (1 << 12), // kCGImageAlphaPremultipliedLast | kCGBitmapByteOrder32Big (RGBA)
    );
    let mut release_info = None;
    if !tile_ctx.is_null() && !callbacks.is_null() {
        let cb = unsafe { &*callbacks };
        release_info = cb.release_info;
        if let Some(draw_fn) = cb.draw_pattern {
            if bounds.origin.x != 0.0 || bounds.origin.y != 0.0 {
                cg_context_translate_ctm(tile_ctx, -bounds.origin.x, -bounds.origin.y);
            }
            draw_fn(info, tile_ctx);
        }
        cg_context_release(tile_ctx);
    }
    let xs = if x_step.is_finite() && x_step.abs() > 0.5 { x_step.abs() } else { w as f64 };
    let ys = if y_step.is_finite() && y_step.abs() > 0.5 { y_step.abs() } else { h as f64 };
    Box::into_raw(Box::new(CGPatternObj {
        magic: CG_PATTERN_MAGIC,
        refcount: AtomicUsize::new(1),
        tile: CGPatternTile {
            width: w,
            height: h,
            x_step: xs,
            y_step: ys,
            rgba,
            alpha: 1.0,
        },
        info,
        release_info,
    })) as *mut c_void
}

pub extern "C" fn cg_pattern_retain(pattern: *mut c_void) -> *mut c_void {
    if is_valid_ptr_addr(pattern) {
        let obj = unsafe { &*(pattern as *const CGPatternObj) };
        if obj.magic == CG_PATTERN_MAGIC {
            obj.refcount.fetch_add(1, Ordering::Relaxed);
        }
    }
    pattern
}

pub extern "C" fn cg_pattern_release(pattern: *mut c_void) {
    if !is_valid_ptr_addr(pattern) {
        return;
    }
    let should_free = {
        let obj = unsafe { &*(pattern as *const CGPatternObj) };
        obj.magic == CG_PATTERN_MAGIC && dec_ref_and_should_free(&obj.refcount)
    };
    if should_free {
        unsafe {
            let ptr = pattern as *mut CGPatternObj;
            core::ptr::write_volatile(&raw mut (*ptr).magic, 0);
            let boxed = Box::from_raw(ptr);
            if let Some(rel) = boxed.release_info {
                rel(boxed.info);
            }
        }
    }
}

pub extern "C" fn cg_context_set_fill_pattern(
    ctx: *mut c_void,
    pattern: *const c_void,
    components: *const f64,
) {
    let Some(c) = (unsafe { as_bitmap_ctx(ctx) }) else {
        return;
    };
    if !is_valid_ptr_addr(pattern) {
        c.fill_pattern = None;
        return;
    }
    let obj = unsafe { &*(pattern as *const CGPatternObj) };
    if obj.magic != CG_PATTERN_MAGIC {
        c.fill_pattern = None;
        return;
    }
    let mut tile = obj.tile.clone();
    if !components.is_null() {
        let a = unsafe { *components };
        if a.is_finite() {
            tile.alpha = a.clamp(0.0, 1.0);
        }
    }
    c.fill_pattern = Some(tile);
}

#[derive(Clone)]
pub(super) struct CGGState {
    pub(super) ctm: CGAffineTransform,
    pub(super) fill_rgba: [f64; 4],
    pub(super) stroke_rgba: [f64; 4],
    pub(super) line_width: f64,
    pub(super) line_cap: i32,
    pub(super) line_join: i32,
    pub(super) dash_phase: f64,
    pub(super) dash_lengths: Vec<f64>,
    pub(super) blend_mode: i32,
    pub(super) shadow_offset: CGSize,
    pub(super) shadow_blur: f64,
    pub(super) shadow_rgba: Option<[f64; 4]>,
    pub(super) clip_mem_rect: Option<[usize; 4]>, // [x0, y0, x1, y1] in memory pixel space
    pub(super) clip_mask: Option<Vec<u8>>,
    pub(super) global_alpha: f64,
    pub(super) fill_pattern: Option<CGPatternTile>,
    pub(super) cg_font: *mut c_void,
    pub(super) font_size: f64,
}

#[repr(C)]
pub(super) struct CGBitmapCtx {
    pub(super) magic: u64,
    pub(super) refcount: AtomicUsize,
    pub(super) width: usize,
    pub(super) height: usize,
    pub(super) bytes_per_row: usize,
    pub(super) bytes_per_pixel: usize,
    pub(super) bitmap_info: u32,
    pub(super) blend_mode: i32,
    pub(super) _owned_buf: Option<Vec<u8>>,
    pub(super) data_ptr: *mut u8,
    pub(super) ctm: CGAffineTransform,
    pub(super) fill_rgba: [f64; 4],
    pub(super) stroke_rgba: [f64; 4],
    pub(super) line_width: f64,
    pub(super) line_cap: i32,
    pub(super) line_join: i32,
    pub(super) dash_phase: f64,
    pub(super) dash_lengths: Vec<f64>,
    pub(super) shadow_offset: CGSize,
    pub(super) shadow_blur: f64,
    pub(super) shadow_rgba: Option<[f64; 4]>,
    pub(super) clip_mem_rect: Option<[usize; 4]>,
    pub(super) clip_mask: Option<Vec<u8>>,
    pub(super) global_alpha: f64,
    pub(super) fill_pattern: Option<CGPatternTile>,
    pub(super) cg_font: *mut c_void,
    pub(super) font_size: f64,
    pub(super) path_elems: Vec<(i32, [CGPoint; 3])>,
    pub(super) path_cur_pt: Option<CGPoint>,
    pub(super) text_matrix: CGAffineTransform,
    pub(super) text_pos: CGPoint,
    pub(super) gstate_stack: Vec<CGGState>,
}

#[inline]
pub(super) unsafe fn as_bitmap_ctx<'a>(ctx: *mut c_void) -> Option<&'a mut CGBitmapCtx> {
    if !is_valid_ptr_addr(ctx) {
        return None;
    }
    let c = unsafe { &mut *(ctx as *mut CGBitmapCtx) };
    if c.magic == CG_CTX_MAGIC {
        Some(c)
    } else {
        None
    }
}

pub(crate) fn is_valid_bitmap_ctx(ctx: *const c_void) -> bool {
    unsafe { as_bitmap_ctx(ctx as *mut c_void) }.is_some_and(|c| !c.data_ptr.is_null() && c.width > 0 && c.height > 0)
}

pub(crate) fn advance_text_position(ctx: *mut c_void, dx: f64) {
    if let Some(c) = unsafe { as_bitmap_ctx(ctx) } {
        c.text_matrix.tx += dx;
        c.text_pos.x += dx;
    }
}

pub extern "C" fn cg_bitmap_context_create(
    data: *mut c_void,
    width: usize,
    height: usize,
    bits_per_component: usize,
    bytes_per_row: usize,
    space: *const c_void,
    bitmap_info: u32,
) -> *mut c_void {
    let alpha_info = bitmap_info & 0x1f;
    let is_alpha_or_gray = alpha_info == 7
        || space as usize == (&raw const GRAY_COLORSPACE_TAG) as usize
        || (bits_per_component == 8 && bytes_per_row > 0 && width > 0 && bytes_per_row < width * 4);
    let bytes_per_pixel = if is_alpha_or_gray { 1 } else { 4 };
    let bpr = if bytes_per_row == 0 {
        width.saturating_mul(bytes_per_pixel)
    } else {
        bytes_per_row
    };
    let (owned_buf, data_ptr) = if data.is_null() {
        let mut v = vec![0u8; bpr.saturating_mul(height).max(4)];
        let ptr = v.as_mut_ptr();
        (Some(v), ptr)
    } else {
        (None, data as *mut u8)
    };
    Box::into_raw(Box::new(CGBitmapCtx {
        magic: CG_CTX_MAGIC,
        refcount: AtomicUsize::new(1),
        width,
        height,
        bytes_per_row: bpr,
        bytes_per_pixel,
        bitmap_info,
        blend_mode: 0,
        _owned_buf: owned_buf,
        data_ptr,
        ctm: CG_AFFINE_TRANSFORM_IDENTITY,
        fill_rgba: [0.0, 0.0, 0.0, 1.0],
        stroke_rgba: [0.0, 0.0, 0.0, 1.0],
        line_width: 1.0,
        line_cap: 0,
        line_join: 0,
        dash_phase: 0.0,
        dash_lengths: Vec::new(),
        shadow_offset: CG_SIZE_ZERO,
        shadow_blur: 0.0,
        shadow_rgba: None,
        clip_mem_rect: None,
        clip_mask: None,
        global_alpha: 1.0,
        fill_pattern: None,
        cg_font: core::ptr::null_mut(),
        font_size: 12.0,
        path_elems: Vec::new(),
        path_cur_pt: None,
        text_matrix: CG_AFFINE_TRANSFORM_IDENTITY,
        text_pos: CGPoint { x: 0.0, y: 0.0 },
        gstate_stack: Vec::new(),
    })) as *mut c_void
}

pub extern "C" fn cg_bitmap_context_get_data(ctx: *const c_void) -> *mut c_void {
    unsafe { as_bitmap_ctx(ctx as *mut c_void) }
        .map(|c| c.data_ptr as *mut c_void)
        .unwrap_or(core::ptr::null_mut())
}

pub extern "C" fn cg_bitmap_context_get_width(ctx: *const c_void) -> usize {
    unsafe { as_bitmap_ctx(ctx as *mut c_void) }
        .map(|c| c.width)
        .unwrap_or(0)
}

pub extern "C" fn cg_bitmap_context_get_height(ctx: *const c_void) -> usize {
    unsafe { as_bitmap_ctx(ctx as *mut c_void) }
        .map(|c| c.height)
        .unwrap_or(0)
}

pub extern "C" fn cg_bitmap_context_get_bpr(ctx: *const c_void) -> usize {
    unsafe { as_bitmap_ctx(ctx as *mut c_void) }
        .map(|c| c.bytes_per_row)
        .unwrap_or(0)
}

pub extern "C" fn cg_context_retain(ctx: *mut c_void) -> *mut c_void {
    if let Some(c) = unsafe { as_bitmap_ctx(ctx) } {
        c.refcount.fetch_add(1, Ordering::Relaxed);
    }
    ctx
}

pub extern "C" fn cg_context_release(ctx: *mut c_void) {
    let should_free = unsafe { as_bitmap_ctx(ctx) }
        .is_some_and(|c| dec_ref_and_should_free(&c.refcount));
    if should_free {
        unsafe {
            let ptr = ctx as *mut CGBitmapCtx;
            core::ptr::write_volatile(&raw mut (*ptr).magic, 0);
            drop(Box::from_raw(ptr));
        }
    }
}

/// Toll-free `CFRetain` dispatch for any heap-allocated CoreGraphics/IOSurface object.
pub fn retain_cg_object_if_valid(ptr: *mut c_void) -> bool {
    if !is_valid_ptr_addr(ptr) {
        return false;
    }
    // IoSurfaceObj stores `isa` at offset 0 and `magic` at offset 8, so check it first.
    if retain_iosurface_if_valid(ptr) {
        return true;
    }
    let magic = unsafe { *(ptr as *const u64) };
    match magic {
        CG_CTX_MAGIC => {
            let _ = cg_context_retain(ptr);
            true
        }
        CG_IMG_MAGIC => retain_cg_image_if_valid(ptr),
        CG_GRADIENT_MAGIC => {
            let _ = cg_gradient_retain(ptr);
            true
        }
        CG_PATH_MAGIC => retain_cg_path_if_valid(ptr),
        CG_DP_MAGIC => {
            let _ = cg_data_provider_retain(ptr);
            true
        }
        CG_PATTERN_MAGIC => {
            let _ = cg_pattern_retain(ptr);
            true
        }
        CG_LAYER_MAGIC => retain_cg_layer_if_valid(ptr),
        CG_DISPLAY_MODE_MAGIC => retain_cg_display_mode_if_valid(ptr),
        _ => false,
    }
}

/// Toll-free `CFRelease` dispatch for any heap-allocated CoreGraphics/IOSurface object.
pub fn release_cg_object_if_valid(ptr: *mut c_void) -> bool {
    if !is_valid_ptr_addr(ptr) {
        return false;
    }
    if release_iosurface_if_valid(ptr) {
        return true;
    }
    let magic = unsafe { *(ptr as *const u64) };
    match magic {
        CG_CTX_MAGIC => {
            cg_context_release(ptr);
            true
        }
        CG_IMG_MAGIC => release_cg_image_if_valid(ptr),
        CG_GRADIENT_MAGIC => {
            cg_gradient_release(ptr);
            true
        }
        CG_PATH_MAGIC => release_cg_path_if_valid(ptr),
        CG_DP_MAGIC => {
            cg_data_provider_release(ptr);
            true
        }
        CG_PATTERN_MAGIC => {
            cg_pattern_release(ptr);
            true
        }
        CG_LAYER_MAGIC => release_cg_layer_if_valid(ptr),
        CG_DISPLAY_MODE_MAGIC => release_cg_display_mode_if_valid(ptr),
        _ => false,
    }
}

pub extern "C" fn cg_context_get_ctm(ctx: *const c_void) -> CGAffineTransform {
    unsafe { as_bitmap_ctx(ctx as *mut c_void) }
        .map(|c| c.ctm)
        .unwrap_or(CG_AFFINE_TRANSFORM_IDENTITY)
}

pub extern "C" fn cg_context_scale_ctm(ctx: *mut c_void, sx: f64, sy: f64) {
    if let Some(c) = unsafe { as_bitmap_ctx(ctx) } {
        c.ctm = cg_affine_scale(c.ctm, sx, sy);
    }
}

pub extern "C" fn cg_context_translate_ctm(ctx: *mut c_void, tx: f64, ty: f64) {
    if let Some(c) = unsafe { as_bitmap_ctx(ctx) } {
        c.ctm = cg_affine_translate(c.ctm, tx, ty);
    }
}

pub extern "C" fn cg_context_concat_ctm(ctx: *mut c_void, t: CGAffineTransform) {
    if let Some(c) = unsafe { as_bitmap_ctx(ctx) } {
        c.ctm = cg_affine_concat(t, c.ctm);
    }
}

pub extern "C" fn cg_context_rotate_ctm(ctx: *mut c_void, angle: f64) {
    if let Some(c) = unsafe { as_bitmap_ctx(ctx) } {
        c.ctm = cg_affine_rotate(c.ctm, angle);
    }
}

pub extern "C" fn cg_context_set_alpha(ctx: *mut c_void, alpha: f64) {
    if let Some(c) = unsafe { as_bitmap_ctx(ctx) } {
        let a = alpha.clamp(0.0, 1.0);
        c.global_alpha = a;
        c.fill_rgba[3] = a;
        c.stroke_rgba[3] = a;
    }
}

pub(super) fn intersect_clip_mem(c: &mut CGBitmapCtx, rect: CGRect) {
    let tr = cg_rect_apply_affine_transform(rect, c.ctm);
    let nx0 = (tr.origin.x.floor() as isize).clamp(0, c.width as isize) as usize;
    let nx1 = ((tr.origin.x + tr.size.width).ceil() as isize).clamp(0, c.width as isize) as usize;
    let ny0 = ((c.height as f64 - (tr.origin.y + tr.size.height)).floor() as isize)
        .clamp(0, c.height as isize) as usize;
    let ny1 = ((c.height as f64 - tr.origin.y).ceil() as isize).clamp(0, c.height as isize) as usize;
    c.clip_mem_rect = match c.clip_mem_rect {
        Some([ox0, oy0, ox1, oy1]) => Some([ox0.max(nx0), oy0.max(ny0), ox1.min(nx1), oy1.min(ny1)]),
        None => Some([nx0, ny0, nx1, ny1]),
    };
}

pub extern "C" fn cg_context_clip_to_rects(ctx: *mut c_void, rects: *const CGRect, count: usize) {
    let Some(c) = (unsafe { as_bitmap_ctx(ctx) }) else {
        return;
    };
    if rects.is_null() || count == 0 {
        return;
    }
    let mut u = unsafe { *rects };
    for i in 1..count.min(1024) {
        u = cg_rect_union(u, unsafe { *rects.add(i) });
    }
    intersect_clip_mem(c, u);
}

pub extern "C" fn cg_context_clip_to_rect(ctx: *mut c_void, rect: CGRect) {
    if let Some(c) = unsafe { as_bitmap_ctx(ctx) } {
        intersect_clip_mem(c, rect);
    }
}

fn cg_context_clip_impl(ctx: *mut c_void, even_odd: bool) {
    let Some(c) = (unsafe { as_bitmap_ctx(ctx) }) else {
        return;
    };
    let subpaths = flatten_path_elems(&c.path_elems, Some(c.ctm), Some(c.height as f64));
    c.path_elems.clear();
    c.path_cur_pt = None;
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
    if min_x.is_finite() && max_x > min_x && max_y > min_y {
        let nx0 = (min_x.floor() as isize).clamp(0, c.width as isize) as usize;
        let nx1 = (max_x.ceil() as isize).clamp(0, c.width as isize) as usize;
        let ny0 = (min_y.floor() as isize).clamp(0, c.height as isize) as usize;
        let ny1 = (max_y.ceil() as isize).clamp(0, c.height as isize) as usize;
        c.clip_mem_rect = match c.clip_mem_rect {
            Some([ox0, oy0, ox1, oy1]) => Some([ox0.max(nx0), oy0.max(ny0), ox1.min(nx1), oy1.min(ny1)]),
            None => Some([nx0, ny0, nx1, ny1]),
        };
        let total = c.width.saturating_mul(c.height);
        if total > 0 && total <= 16_777_216 {
            let mut mask = vec![0u8; total];
            let mut xs: Vec<(f64, i32)> = Vec::new();
            for py in ny0..ny1 {
                let sy = py as f64 + 0.5;
                xs.clear();
                for (pts, _) in &subpaths {
                    if pts.len() < 2 {
                        continue;
                    }
                    let n = pts.len();
                    for i in 0..n {
                        let (ax, ay) = pts[i];
                        let (bx, by) = pts[(i + 1) % n];
                        if (ay <= sy && by > sy) || (by <= sy && ay > sy) {
                            let t = (sy - ay) / (by - ay);
                            let ix = ax + t * (bx - ax);
                            let dir = if by > ay { 1 } else { -1 };
                            xs.push((ix, dir));
                        }
                    }
                }
                if xs.is_empty() {
                    continue;
                }
                xs.sort_by(|a, b| a.0.total_cmp(&b.0));
                let mut wind = 0i32;
                let row_off = py * c.width;
                for i in 0..xs.len().saturating_sub(1) {
                    wind += xs[i].1;
                    let inside = if even_odd { (wind & 1) != 0 } else { wind != 0 };
                    if inside {
                        let sx0 = (xs[i].0.floor() as isize).clamp(nx0 as isize, nx1 as isize) as usize;
                        let sx1 = (xs[i + 1].0.ceil() as isize).clamp(nx0 as isize, nx1 as isize) as usize;
                        for px in sx0..sx1 {
                            mask[row_off + px] = 255;
                        }
                    }
                }
            }
            if let Some(ref mut prev) = c.clip_mask {
                if prev.len() == mask.len() {
                    for i in 0..prev.len() {
                        prev[i] &= mask[i];
                    }
                } else {
                    c.clip_mask = Some(mask);
                }
            } else {
                c.clip_mask = Some(mask);
            }
        }
    }
}

pub extern "C" fn cg_context_clip(ctx: *mut c_void) {
    cg_context_clip_impl(ctx, false);
}

pub extern "C" fn cg_context_eo_clip(ctx: *mut c_void) {
    cg_context_clip_impl(ctx, true);
}

pub extern "C" fn cg_context_begin_transparency_layer_with_rect(
    _ctx: *mut c_void,
    _rect: CGRect,
    _aux_info: *const c_void,
) {
}

pub extern "C" fn cg_context_begin_transparency_layer(
    _ctx: *mut c_void,
    _aux_info: *const c_void,
) {
}

pub extern "C" fn cg_context_set_font(ctx: *mut c_void, font: *mut c_void) {
    if let Some(c) = unsafe { as_bitmap_ctx(ctx) } {
        c.cg_font = font;
    }
}

pub extern "C" fn cg_context_set_font_size(ctx: *mut c_void, size: f64) {
    if let Some(c) = unsafe { as_bitmap_ctx(ctx) } {
        if size.is_finite() && size > 0.0 {
            c.font_size = size;
        }
    }
}

pub extern "C" fn cg_context_convert_size_to_device_space(
    ctx: *const c_void,
    size: CGSize,
) -> CGSize {
    if let Some(c) = unsafe { as_bitmap_ctx(ctx as *mut c_void) } {
        CGSize {
            width: size.width * c.ctm.a + size.height * c.ctm.c,
            height: size.width * c.ctm.b + size.height * c.ctm.d,
        }
    } else {
        size
    }
}

pub extern "C" fn cg_context_get_user_space_to_device_space_transform(
    ctx: *const c_void,
) -> CGAffineTransform {
    cg_context_get_ctm(ctx)
}

pub extern "C" fn cg_context_clip_to_mask(ctx: *mut c_void, rect: CGRect, mask: *const c_void) {
    let Some(c) = (unsafe { as_bitmap_ctx(ctx) }) else {
        return;
    };
    let Some(img) = (unsafe { as_cg_image(mask) }) else {
        return;
    };
    if c.width == 0 || c.height == 0 || img.width == 0 || img.height == 0 {
        return;
    }
    let tr = cg_rect_apply_affine_transform(rect, c.ctm);
    if tr.size.width <= 0.0 || tr.size.height <= 0.0 {
        c.clip_mem_rect = Some([0, 0, 0, 0]);
        return;
    }
    let dst_x0_f = tr.origin.x;
    let dst_w_f = tr.size.width;
    let dst_mem_y0_f = c.height as f64 - (tr.origin.y + tr.size.height);
    let dst_h_f = tr.size.height;
    let x0 = (dst_x0_f.floor() as isize).clamp(0, c.width as isize) as usize;
    let x1 = ((dst_x0_f + dst_w_f).ceil() as isize).clamp(0, c.width as isize) as usize;
    let y0 = (dst_mem_y0_f.floor() as isize).clamp(0, c.height as isize) as usize;
    let y1 = ((dst_mem_y0_f + dst_h_f).ceil() as isize).clamp(0, c.height as isize) as usize;
    let flip_x = c.ctm.a < 0.0;
    let flip_y = c.ctm.d < 0.0;
    let bpp = (img.bits_per_pixel / 8).max(1);
    let mut new_mask = vec![0u8; c.width * c.height];
    for y in y0..y1 {
        let mut vv = ((y as f64 + 0.5) - dst_mem_y0_f) / dst_h_f;
        vv = vv.clamp(0.0, 1.0 - f64::EPSILON);
        if flip_y {
            vv = 1.0 - vv;
        }
        let sy_f = vv * img.height as f64 - 0.5;
        let sy = (sy_f.round() as isize).clamp(0, img.height.saturating_sub(1) as isize) as usize;
        for x in x0..x1 {
            let mut uu = ((x as f64 + 0.5) - dst_x0_f) / dst_w_f;
            uu = uu.clamp(0.0, 1.0 - f64::EPSILON);
            if flip_x {
                uu = 1.0 - uu;
            }
            let sx_f = uu * img.width as f64 - 0.5;
            let val = if bpp == 1 {
                let sx = (sx_f.round() as isize).clamp(0, img.width.saturating_sub(1) as isize) as usize;
                let off = sy * img.bytes_per_row + sx;
                img.pixels.get(off).copied().unwrap_or(0)
            } else {
                let rgba = sample_cg_image_bilinear(img, sx_f, sy_f);
                (rgba[3].clamp(0.0, 1.0) * 255.0).round() as u8
            };
            new_mask[y * c.width + x] = val;
        }
    }
    if let Some(ref mut prev) = c.clip_mask {
        let n = prev.len().min(new_mask.len());
        for i in 0..n {
            prev[i] = ((prev[i] as u16 * new_mask[i] as u16) / 255) as u8;
        }
    } else {
        c.clip_mask = Some(new_mask);
    }
}

pub extern "C" fn cg_context_set_bool_opt(_ctx: *mut c_void, _v: u8) {}

pub extern "C" fn cg_context_save_gstate(ctx: *mut c_void) {
    if let Some(c) = unsafe { as_bitmap_ctx(ctx) } {
        c.gstate_stack.push(CGGState {
            ctm: c.ctm,
            fill_rgba: c.fill_rgba,
            stroke_rgba: c.stroke_rgba,
            line_width: c.line_width,
            line_cap: c.line_cap,
            line_join: c.line_join,
            dash_phase: c.dash_phase,
            dash_lengths: c.dash_lengths.clone(),
            blend_mode: c.blend_mode,
            shadow_offset: c.shadow_offset,
            shadow_blur: c.shadow_blur,
            shadow_rgba: c.shadow_rgba,
            clip_mem_rect: c.clip_mem_rect,
            clip_mask: c.clip_mask.clone(),
            global_alpha: c.global_alpha,
            fill_pattern: c.fill_pattern.clone(),
            cg_font: c.cg_font,
            font_size: c.font_size,
        });
    }
}

pub extern "C" fn cg_context_restore_gstate(ctx: *mut c_void) {
    if let Some(c) = unsafe { as_bitmap_ctx(ctx) } {
        if let Some(gs) = c.gstate_stack.pop() {
            c.ctm = gs.ctm;
            c.fill_rgba = gs.fill_rgba;
            c.stroke_rgba = gs.stroke_rgba;
            c.line_width = gs.line_width;
            c.line_cap = gs.line_cap;
            c.line_join = gs.line_join;
            c.dash_phase = gs.dash_phase;
            c.dash_lengths = gs.dash_lengths;
            c.blend_mode = gs.blend_mode;
            c.shadow_offset = gs.shadow_offset;
            c.shadow_blur = gs.shadow_blur;
            c.shadow_rgba = gs.shadow_rgba;
            c.clip_mem_rect = gs.clip_mem_rect;
            c.clip_mask = gs.clip_mask;
            c.global_alpha = gs.global_alpha;
            c.fill_pattern = gs.fill_pattern;
            c.cg_font = gs.cg_font;
            c.font_size = gs.font_size;
        }
    }
}

pub extern "C" fn cg_context_set_blend_mode(ctx: *mut c_void, mode: i32) {
    if let Some(c) = unsafe { as_bitmap_ctx(ctx) } {
        c.blend_mode = mode;
    }
}

pub extern "C" fn cg_context_set_rgb_fill_color(
    ctx: *mut c_void,
    r: f64,
    g: f64,
    b: f64,
    a: f64,
) {
    if let Some(c) = unsafe { as_bitmap_ctx(ctx) } {
        c.fill_rgba = [r, g, b, a];
    }
}

pub extern "C" fn cg_context_set_gray_fill_color(ctx: *mut c_void, gray: f64, alpha: f64) {
    if let Some(c) = unsafe { as_bitmap_ctx(ctx) } {
        c.fill_rgba = [gray, gray, gray, alpha];
    }
}

pub extern "C" fn cg_context_set_fill_color_with_color(ctx: *mut c_void, color: *const c_void) {
    if let (Some(c), Some(col)) = (unsafe { as_bitmap_ctx(ctx) }, unsafe { as_cg_color(color) }) {
        c.fill_rgba = col.rgba;
    }
}

pub extern "C" fn cg_context_set_rgb_stroke_color(
    ctx: *mut c_void,
    r: f64,
    g: f64,
    b: f64,
    a: f64,
) {
    if let Some(c) = unsafe { as_bitmap_ctx(ctx) } {
        c.stroke_rgba = [r, g, b, a];
    }
}

pub extern "C" fn cg_context_set_gray_stroke_color(ctx: *mut c_void, gray: f64, alpha: f64) {
    if let Some(c) = unsafe { as_bitmap_ctx(ctx) } {
        c.stroke_rgba = [gray, gray, gray, alpha];
    }
}

pub extern "C" fn cg_context_set_stroke_color_with_color(ctx: *mut c_void, color: *const c_void) {
    if let (Some(c), Some(col)) = (unsafe { as_bitmap_ctx(ctx) }, unsafe { as_cg_color(color) }) {
        c.stroke_rgba = col.rgba;
    }
}

pub extern "C" fn cg_context_set_line_width(ctx: *mut c_void, width: f64) {
    if let Some(c) = unsafe { as_bitmap_ctx(ctx) } {
        if width.is_finite() && width >= 0.0 {
            c.line_width = width;
        }
    }
}

pub extern "C" fn cg_context_set_line_cap(ctx: *mut c_void, cap: i32) {
    if let Some(c) = unsafe { as_bitmap_ctx(ctx) } {
        c.line_cap = cap;
    }
}

pub extern "C" fn cg_context_set_line_join(ctx: *mut c_void, join: i32) {
    if let Some(c) = unsafe { as_bitmap_ctx(ctx) } {
        c.line_join = join;
    }
}

pub extern "C" fn cg_context_set_line_dash(
    ctx: *mut c_void,
    phase: f64,
    lengths: *const f64,
    count: usize,
) {
    if let Some(c) = unsafe { as_bitmap_ctx(ctx) } {
        c.dash_phase = phase;
        c.dash_lengths.clear();
        if !lengths.is_null() && count > 0 && count <= 256 {
            let slice = unsafe { core::slice::from_raw_parts(lengths, count) };
            if slice.iter().all(|v| v.is_finite() && *v >= 0.0) && slice.iter().sum::<f64>() > 0.0 {
                c.dash_lengths.extend_from_slice(slice);
            }
        }
    }
}

pub extern "C" fn cg_context_set_shadow_with_color(
    ctx: *mut c_void,
    offset: CGSize,
    blur: f64,
    color: *const c_void,
) {
    if let Some(c) = unsafe { as_bitmap_ctx(ctx) } {
        c.shadow_offset = offset;
        c.shadow_blur = blur.max(0.0);
        c.shadow_rgba = unsafe { as_cg_color(color) }.map(|col| col.rgba);
    }
}

pub extern "C" fn cg_context_set_text_matrix(ctx: *mut c_void, t: CGAffineTransform) {
    if let Some(c) = unsafe { as_bitmap_ctx(ctx) } {
        c.text_matrix = t;
    }
}

pub extern "C" fn cg_context_set_text_position(ctx: *mut c_void, x: f64, y: f64) {
    if let Some(c) = unsafe { as_bitmap_ctx(ctx) } {
        c.text_matrix.tx = x;
        c.text_matrix.ty = y;
        c.text_pos = CGPoint { x, y };
    }
}

#[inline]
pub(super) fn blend_ctx_pixel_rgba(c: &CGBitmapCtx, mx: usize, my: usize, rgba: [f64; 4], cov_u8: u8) {
    if cov_u8 == 0 || c.data_ptr.is_null() || mx >= c.width || my >= c.height {
        return;
    }
    if let Some([cx0, cy0, cx1, cy1]) = c.clip_mem_rect {
        if mx < cx0 || mx >= cx1 || my < cy0 || my >= cy1 {
            return;
        }
    }
    let mut mask_scale = 1.0f64;
    if let Some(ref mask) = c.clip_mask {
        let idx = my * c.width + mx;
        if idx < mask.len() {
            let m = mask[idx];
            if m == 0 {
                return;
            }
            if m < 255 {
                mask_scale = m as f64 / 255.0;
            }
        }
    }
    let off = my * c.bytes_per_row + mx * c.bytes_per_pixel;
    let alpha = ((cov_u8 as f64 / 255.0) * rgba[3] * mask_scale).clamp(0.0, 1.0);
    if alpha <= 0.0 {
        return;
    }
    if c.bytes_per_pixel == 1 {
        let old = unsafe { *c.data_ptr.add(off) } as f64 / 255.0;
        let out = (alpha + old * (1.0 - alpha)).clamp(0.0, 1.0);
        unsafe { *c.data_ptr.add(off) = (out * 255.0 + 0.5) as u8 };
    } else if c.bytes_per_pixel == 4 {
        let p = unsafe { core::slice::from_raw_parts_mut(c.data_ptr.add(off), 4) };
        let sa = alpha;
        let sc = [
            rgba[0].clamp(0.0, 1.0),
            rgba[1].clamp(0.0, 1.0),
            rgba[2].clamp(0.0, 1.0),
        ];
        let sr = sc[0] * sa;
        let sg = sc[1] * sa;
        let sb = sc[2] * sa;
        let dst = unpack_pixel_premul(p, 4, c.bitmap_info);
        let da = dst[3].clamp(0.0, 1.0);
        let inv_sa = 1.0 - sa;
        let out = match c.blend_mode {
            16 => [0.0, 0.0, 0.0, 0.0], // kCGBlendModeClear
            17 => [sr, sg, sb, sa],      // kCGBlendModeCopy
            27 => [
                (sr + dst[0]).min(1.0),
                (sg + dst[1]).min(1.0),
                (sb + dst[2]).min(1.0),
                (sa + da).min(1.0),
            ], // kCGBlendModePlusLighter
            1 | 2 | 3 | 4 | 5 => {
                // Separable Porter-Duff blend modes:
                // out_c = (1 - da)*sc_pm + (1 - sa)*dc_pm + sa*da*B(dc_str, sc_str)
                let dc = if da > 1e-6 {
                    [dst[0] / da, dst[1] / da, dst[2] / da]
                } else {
                    [0.0, 0.0, 0.0]
                };
                let blend_ch = |cb: f64, cs: f64| -> f64 {
                    match c.blend_mode {
                        1 => cb * cs,                             // Multiply
                        2 => cb + cs - cb * cs,                   // Screen
                        3 => {
                            if cb <= 0.5 { 2.0 * cb * cs } else { 1.0 - 2.0 * (1.0 - cb) * (1.0 - cs) }
                        } // Overlay
                        4 => cb.min(cs),                          // Darken
                        5 => cb.max(cs),                          // Lighten
                        _ => cs,
                    }
                };
                let inv_da = 1.0 - da;
                let sda = sa * da;
                [
                    (inv_da * sr + inv_sa * dst[0] + sda * blend_ch(dc[0], sc[0])).clamp(0.0, 1.0),
                    (inv_da * sg + inv_sa * dst[1] + sda * blend_ch(dc[1], sc[1])).clamp(0.0, 1.0),
                    (inv_da * sb + inv_sa * dst[2] + sda * blend_ch(dc[2], sc[2])).clamp(0.0, 1.0),
                    (sa + da * inv_sa).clamp(0.0, 1.0),
                ]
            }
            _ => [
                (sr + dst[0] * inv_sa).clamp(0.0, 1.0),
                (sg + dst[1] * inv_sa).clamp(0.0, 1.0),
                (sb + dst[2] * inv_sa).clamp(0.0, 1.0),
                (sa + da * inv_sa).clamp(0.0, 1.0),
            ],
        };
        let packed = pack_pixel_from_premul(out, 4, c.bitmap_info);
        p.copy_from_slice(&packed);
    }
}

#[inline]
pub(super) fn blend_ctx_pixel(c: &CGBitmapCtx, mx: usize, my: usize, cov_u8: u8) {
    blend_ctx_pixel_rgba(c, mx, my, c.fill_rgba, cov_u8);
}

#[inline]
pub(super) fn clip_bounds(
    c: &CGBitmapCtx,
    x0: usize,
    y0: usize,
    x1: usize,
    y1: usize,
) -> (usize, usize, usize, usize) {
    let mut rx0 = x0;
    let mut ry0 = y0;
    let mut rx1 = x1.min(c.width);
    let mut ry1 = y1.min(c.height);
    if let Some([cx0, cy0, cx1, cy1]) = c.clip_mem_rect {
        rx0 = rx0.max(cx0);
        ry0 = ry0.max(cy0);
        rx1 = rx1.min(cx1);
        ry1 = ry1.min(cy1);
    }
    (rx0, ry0, rx1, ry1)
}

/// Fill an already-clipped horizontal span `[x0, x1)` on row `my` with straight RGBA color.
pub(super) fn fill_span_rgba(c: &CGBitmapCtx, my: usize, x0: usize, x1: usize, rgba: [f64; 4]) {
    if x0 >= x1 || my >= c.height || c.data_ptr.is_null() {
        return;
    }
    if c.clip_mask.is_some() || c.bytes_per_pixel != 4 {
        for mx in x0..x1 {
            blend_ctx_pixel_rgba(c, mx, my, rgba, 255);
        }
        return;
    }
    let sa = rgba[3].clamp(0.0, 1.0);
    if sa <= 0.0 && c.blend_mode != 16 && c.blend_mode != 17 {
        return;
    }
    let off = my * c.bytes_per_row + x0 * 4;
    let span = unsafe { core::slice::from_raw_parts_mut(c.data_ptr.add(off), (x1 - x0) * 4) };
    // Fast path A: solid overwrite (Clear, Copy, or opaque SourceOver)
    if c.blend_mode == 16 || c.blend_mode == 17 || (c.blend_mode == 0 && sa >= 0.9999) {
        let pm = if c.blend_mode == 16 {
            [0.0, 0.0, 0.0, 0.0]
        } else {
            [
                rgba[0].clamp(0.0, 1.0) * sa,
                rgba[1].clamp(0.0, 1.0) * sa,
                rgba[2].clamp(0.0, 1.0) * sa,
                sa,
            ]
        };
        let packed = pack_pixel_from_premul(pm, 4, c.bitmap_info);
        for px in span.chunks_exact_mut(4) {
            px.copy_from_slice(&packed);
        }
        return;
    }
    // Fast path B: translucent SourceOver on 32Little BGRA
    if c.blend_mode == 0 {
        let (alpha_info, little) = channel_layout(c.bitmap_info);
        if little && matches!(alpha_info, 2 | 6) {
            let sr = (rgba[0].clamp(0.0, 1.0) * sa * 255.0 + 0.5) as u32;
            let sg = (rgba[1].clamp(0.0, 1.0) * sa * 255.0 + 0.5) as u32;
            let sb = (rgba[2].clamp(0.0, 1.0) * sa * 255.0 + 0.5) as u32;
            let sa_u = (sa * 255.0 + 0.5) as u32;
            let inv_a = 255u32.saturating_sub(sa_u);
            let is_opaque_dst = alpha_info == 6;
            for px in span.chunks_exact_mut(4) {
                px[0] = (sb + (px[0] as u32 * inv_a + 127) / 255).min(255) as u8;
                px[1] = (sg + (px[1] as u32 * inv_a + 127) / 255).min(255) as u8;
                px[2] = (sr + (px[2] as u32 * inv_a + 127) / 255).min(255) as u8;
                px[3] = if is_opaque_dst {
                    0xFF
                } else {
                    (sa_u + (px[3] as u32 * inv_a + 127) / 255).min(255) as u8
                };
            }
            return;
        }
    }
    // Fallback for exotic blend modes / pixel formats
    for mx in x0..x1 {
        blend_ctx_pixel_rgba(c, mx, my, rgba, 255);
    }
}

pub(super) fn stroke_mem_segment(c: &CGBitmapCtx, x0: f64, y0: f64, x1: f64, y1: f64, half_w: f64) {
    let hw = half_w.max(0.5);
    let pad = hw + 1.0;
    let bx0 = ((x0.min(x1) - pad).floor() as isize).clamp(0, c.width as isize) as usize;
    let bx1 = ((x0.max(x1) + pad).ceil() as isize).clamp(0, c.width as isize) as usize;
    let by0 = ((y0.min(y1) - pad).floor() as isize).clamp(0, c.height as isize) as usize;
    let by1 = ((y0.max(y1) + pad).ceil() as isize).clamp(0, c.height as isize) as usize;
    let (bx0, by0, bx1, by1) = clip_bounds(c, bx0, by0, bx1, by1);
    if bx0 >= bx1 || by0 >= by1 {
        return;
    }
    let dx = x1 - x0;
    let dy = y1 - y0;
    let len2 = dx * dx + dy * dy;
    for py in by0..by1 {
        let cy = py as f64 + 0.5;
        for px in bx0..bx1 {
            let cx = px as f64 + 0.5;
            let t = if len2 > 1e-9 {
                ((cx - x0) * dx + (cy - y0) * dy) / len2
            } else {
                0.0
            };
            let tc = t.clamp(0.0, 1.0);
            let qx = x0 + tc * dx;
            let qy = y0 + tc * dy;
            let dist = ((cx - qx).powi(2) + (cy - qy).powi(2)).sqrt();
            let cov = (hw + 0.5 - dist).clamp(0.0, 1.0);
            if cov > 0.004 {
                blend_ctx_pixel_rgba(c, px, py, c.stroke_rgba, (cov * 255.0 + 0.5) as u8);
            }
        }
    }
}

pub(super) fn fill_subpaths_to_ctx(c: &CGBitmapCtx, subpaths: &[(Vec<(f64, f64)>, bool)], eo_fill: bool) {
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for (pts, _) in subpaths {
        for &(x, y) in pts {
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
        }
    }
    if !min_x.is_finite() || max_x <= min_x || max_y <= min_y {
        return;
    }
    let x0 = (min_x.floor() as isize).clamp(0, c.width as isize) as usize;
    let x1 = (max_x.ceil() as isize).clamp(0, c.width as isize) as usize;
    let y0 = (min_y.floor() as isize).clamp(0, c.height as isize) as usize;
    let y1 = (max_y.ceil() as isize).clamp(0, c.height as isize) as usize;
    let (x0, y0, x1, y1) = clip_bounds(c, x0, y0, x1, y1);
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let mut xs: Vec<(f64, i32)> = Vec::new();
    for py in y0..y1 {
        let sy = py as f64 + 0.5;
        xs.clear();
        for (pts, _) in subpaths {
            if pts.len() < 2 {
                continue;
            }
            let n = pts.len();
            for i in 0..n {
                let (ax, ay) = pts[i];
                let (bx, by) = pts[(i + 1) % n];
                if (ay <= sy && by > sy) || (by <= sy && ay > sy) {
                    let t = (sy - ay) / (by - ay);
                    let ix = ax + t * (bx - ax);
                    let dir = if by > ay { 1 } else { -1 };
                    xs.push((ix, dir));
                }
            }
        }
        if xs.is_empty() {
            continue;
        }
        xs.sort_by(|a, b| a.0.total_cmp(&b.0));
        if eo_fill {
            let mut idx = 0usize;
            while idx + 1 < xs.len() {
                let sx0 = (xs[idx].0.floor() as isize).clamp(x0 as isize, x1 as isize) as usize;
                let sx1 = (xs[idx + 1].0.ceil() as isize).clamp(x0 as isize, x1 as isize) as usize;
                fill_span_rgba(c, py, sx0, sx1, c.fill_rgba);
                idx += 2;
            }
        } else {
            let mut wind = 0i32;
            for i in 0..xs.len().saturating_sub(1) {
                wind += xs[i].1;
                if wind != 0 {
                    let sx0 = (xs[i].0.floor() as isize).clamp(x0 as isize, x1 as isize) as usize;
                    let sx1 = (xs[i + 1].0.ceil() as isize).clamp(x0 as isize, x1 as isize) as usize;
                    fill_span_rgba(c, py, sx0, sx1, c.fill_rgba);
                }
            }
        }
    }
}

pub(super) fn stroke_subpaths_to_ctx(c: &CGBitmapCtx, subpaths: &[(Vec<(f64, f64)>, bool)]) {
    let scale = ((c.ctm.a * c.ctm.a + c.ctm.b * c.ctm.b).sqrt()
        + (c.ctm.c * c.ctm.c + c.ctm.d * c.ctm.d).sqrt())
        * 0.5;
    let half_w = (c.line_width * scale.max(0.5) * 0.5).max(0.5);
    let dashed = !c.dash_lengths.is_empty();
    let dash_total: f64 = c.dash_lengths.iter().sum();
    for (pts, _) in subpaths {
        if pts.len() < 2 {
            continue;
        }
        let mut dist_acc = c.dash_phase.rem_euclid(dash_total.max(1.0));
        for w in pts.windows(2) {
            let (x0, y0) = w[0];
            let (x1, y1) = w[1];
            if !dashed || dash_total <= 1e-6 {
                stroke_mem_segment(c, x0, y0, x1, y1, half_w);
            } else {
                let seg_len = ((x1 - x0).powi(2) + (y1 - y0).powi(2)).sqrt();
                if seg_len <= 1e-6 {
                    continue;
                }
                let mut s = 0.0f64;
                while s < seg_len {
                    // Find current dash index and remaining length in this dash/gap
                    let mut rem_phase = dist_acc.rem_euclid(dash_total);
                    let mut dash_idx = 0usize;
                    while dash_idx + 1 < c.dash_lengths.len() && rem_phase >= c.dash_lengths[dash_idx] {
                        rem_phase -= c.dash_lengths[dash_idx];
                        dash_idx += 1;
                    }
                    let span = (c.dash_lengths[dash_idx] - rem_phase).max(0.5).min(seg_len - s);
                    if (dash_idx & 1) == 0 {
                        let t0 = s / seg_len;
                        let t1 = (s + span) / seg_len;
                        stroke_mem_segment(
                            c,
                            x0 + (x1 - x0) * t0,
                            y0 + (y1 - y0) * t0,
                            x0 + (x1 - x0) * t1,
                            y0 + (y1 - y0) * t1,
                            half_w,
                        );
                    }
                    s += span;
                    dist_acc += span;
                }
            }
        }
    }
}

pub extern "C" fn cg_context_begin_path(ctx: *mut c_void) {
    if let Some(c) = unsafe { as_bitmap_ctx(ctx) } {
        c.path_elems.clear();
        c.path_cur_pt = None;
    }
}

pub extern "C" fn cg_context_add_path(ctx: *mut c_void, path: *const c_void) {
    if let (Some(c), Some(p)) = (unsafe { as_bitmap_ctx(ctx) }, unsafe { as_cg_path(path) }) {
        c.path_elems.extend_from_slice(&p.elems);
        if let Some((ty, pts)) = p.elems.last() {
            c.path_cur_pt = match *ty {
                0 | 1 => Some(pts[0]),
                2 => Some(pts[1]),
                3 => Some(pts[2]),
                _ => c.path_cur_pt,
            };
        }
    }
}

pub extern "C" fn cg_context_add_rect(ctx: *mut c_void, rect: CGRect) {
    if let Some(c) = unsafe { as_bitmap_ctx(ctx) } {
        push_rect_elems(&mut c.path_elems, core::ptr::null(), rect);
        c.path_cur_pt = Some(rect.origin);
    }
}

pub extern "C" fn cg_context_move_to_point(ctx: *mut c_void, x: f64, y: f64) {
    if let Some(c) = unsafe { as_bitmap_ctx(ctx) } {
        let pt = CGPoint { x, y };
        c.path_elems.push((0, [pt, CG_POINT_ZERO, CG_POINT_ZERO]));
        c.path_cur_pt = Some(pt);
    }
}

pub extern "C" fn cg_context_add_line_to_point(ctx: *mut c_void, x: f64, y: f64) {
    if let Some(c) = unsafe { as_bitmap_ctx(ctx) } {
        let pt = CGPoint { x, y };
        c.path_elems.push((1, [pt, CG_POINT_ZERO, CG_POINT_ZERO]));
        c.path_cur_pt = Some(pt);
    }
}
