//! CoreGraphics & IOSurface implementation backed by real host display metrics and pixel buffers.

use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_void};
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use crate::x11_backend;

/// Host CoreFoundation bridge callbacks supplied by `darwin-libs` so `darwin-gui`
/// can construct/inspect real CFString, CFData, CFArray, CFDictionary, CFNumber, and CFURL
/// without circular crate dependencies.
pub struct CfBridge {
    pub read_cf_string: fn(*const c_void) -> Option<String>,
    pub create_cf_string: fn(&str) -> *mut c_void,
    pub read_cf_data: fn(*const c_void) -> Option<Vec<u8>>,
    pub create_cf_data: fn(&[u8]) -> *mut c_void,
    pub create_cf_array: fn(&[*const c_void]) -> *mut c_void,
    pub create_cf_dict: fn(&[(*const c_void, *const c_void)]) -> *mut c_void,
    pub read_cf_dict_value: fn(*const c_void, *const c_void) -> *const c_void,
    pub create_cf_number_i64: fn(i64) -> *mut c_void,
    pub create_cf_number_f64: fn(f64) -> *mut c_void,
    pub read_cf_url_path: fn(*const c_void) -> Option<String>,
}

static CF_BRIDGE: OnceLock<CfBridge> = OnceLock::new();

pub fn set_cf_bridge(bridge: CfBridge) {
    let _ = CF_BRIDGE.set(bridge);
}

#[inline]
pub(crate) fn cf_bridge() -> Option<&'static CfBridge> {
    CF_BRIDGE.get()
}

/// Host CoreFoundation attributed-string bridge callback supplied by `darwin-libs`
/// so `coretext` can inspect `CFAttributedStringRef` text, font, and foreground color
/// without circular crate dependencies.
pub struct CfAttrBridge {
    pub read_attr_string:
        fn(*const c_void) -> Option<(Option<String>, Option<*const c_void>, Option<[f64; 4]>)>,
}

static CF_ATTR_BRIDGE: OnceLock<CfAttrBridge> = OnceLock::new();

pub fn set_cf_attr_bridge(bridge: CfAttrBridge) {
    let _ = CF_ATTR_BRIDGE.set(bridge);
}

#[inline]
pub(crate) fn cf_attr_bridge() -> Option<&'static CfAttrBridge> {
    CF_ATTR_BRIDGE.get()
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct CGPoint {
    pub x: f64,
    pub y: f64,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct CGSize {
    pub width: f64,
    pub height: f64,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct CGRect {
    pub origin: CGPoint,
    pub size: CGSize,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct CGAffineTransform {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub d: f64,
    pub tx: f64,
    pub ty: f64,
}

#[unsafe(no_mangle)]
pub static CG_AFFINE_TRANSFORM_IDENTITY: CGAffineTransform = CGAffineTransform {
    a: 1.0,
    b: 0.0,
    c: 0.0,
    d: 1.0,
    tx: 0.0,
    ty: 0.0,
};

#[unsafe(no_mangle)]
pub static CG_RECT_ZERO: CGRect = CGRect {
    origin: CGPoint { x: 0.0, y: 0.0 },
    size: CGSize {
        width: 0.0,
        height: 0.0,
    },
};

#[unsafe(no_mangle)]
pub static CG_POINT_ZERO: CGPoint = CGPoint { x: 0.0, y: 0.0 };
#[unsafe(no_mangle)]
pub static CG_SIZE_ZERO: CGSize = CGSize {
    width: 0.0,
    height: 0.0,
};

// ============================================================================
// CGAffineTransform (real 2D matrix math)
// ============================================================================

pub extern "C" fn cg_affine_make_scale(sx: f64, sy: f64) -> CGAffineTransform {
    CGAffineTransform {
        a: sx,
        b: 0.0,
        c: 0.0,
        d: sy,
        tx: 0.0,
        ty: 0.0,
    }
}

pub extern "C" fn cg_affine_make_translation(tx: f64, ty: f64) -> CGAffineTransform {
    CGAffineTransform {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        tx,
        ty,
    }
}

pub extern "C" fn cg_affine_make_rotation(angle: f64) -> CGAffineTransform {
    let (s, c) = angle.sin_cos();
    CGAffineTransform {
        a: c,
        b: s,
        c: -s,
        d: c,
        tx: 0.0,
        ty: 0.0,
    }
}

pub extern "C" fn cg_affine_concat(
    t1: CGAffineTransform,
    t2: CGAffineTransform,
) -> CGAffineTransform {
    CGAffineTransform {
        a: t1.a * t2.a + t1.b * t2.c,
        b: t1.a * t2.b + t1.b * t2.d,
        c: t1.c * t2.a + t1.d * t2.c,
        d: t1.c * t2.b + t1.d * t2.d,
        tx: t1.tx * t2.a + t1.ty * t2.c + t2.tx,
        ty: t1.tx * t2.b + t1.ty * t2.d + t2.ty,
    }
}

pub extern "C" fn cg_affine_scale(
    t: CGAffineTransform,
    sx: f64,
    sy: f64,
) -> CGAffineTransform {
    cg_affine_concat(cg_affine_make_scale(sx, sy), t)
}

pub extern "C" fn cg_affine_translate(
    t: CGAffineTransform,
    tx: f64,
    ty: f64,
) -> CGAffineTransform {
    cg_affine_concat(cg_affine_make_translation(tx, ty), t)
}

pub extern "C" fn cg_affine_rotate(t: CGAffineTransform, angle: f64) -> CGAffineTransform {
    cg_affine_concat(cg_affine_make_rotation(angle), t)
}

pub extern "C" fn cg_affine_invert(t: CGAffineTransform) -> CGAffineTransform {
    let det = t.a * t.d - t.b * t.c;
    if det.abs() < 1e-12 {
        return t;
    }
    let inv = 1.0 / det;
    CGAffineTransform {
        a: t.d * inv,
        b: -t.b * inv,
        c: -t.c * inv,
        d: t.a * inv,
        tx: (t.c * t.ty - t.d * t.tx) * inv,
        ty: (t.b * t.tx - t.a * t.ty) * inv,
    }
}

pub extern "C" fn cg_affine_is_identity(t: CGAffineTransform) -> u8 {
    if t.a == 1.0 && t.b == 0.0 && t.c == 0.0 && t.d == 1.0 && t.tx == 0.0 && t.ty == 0.0 {
        1
    } else {
        0
    }
}

// ============================================================================
// CGDisplay (backed by real Linux X11/XWayland screen size)
// ============================================================================

const MAIN_DISPLAY_ID: u32 = 1;

pub extern "C" fn cg_main_display_id() -> u32 {
    MAIN_DISPLAY_ID
}

pub extern "C" fn cg_get_online_display_list(
    max_displays: u32,
    online_displays: *mut u32,
    display_count: *mut u32,
) -> c_int {
    if !online_displays.is_null() && max_displays >= 1 {
        unsafe { *online_displays = MAIN_DISPLAY_ID };
    }
    if !display_count.is_null() {
        unsafe { *display_count = 1 };
    }
    0 // kCGErrorSuccess
}

pub extern "C" fn cg_display_bounds(_display: u32) -> CGRect {
    let (w, h) = x11_backend::screen_dimensions();
    CGRect {
        origin: CGPoint { x: 0.0, y: 0.0 },
        size: CGSize {
            width: w,
            height: h,
        },
    }
}

pub extern "C" fn cg_display_screen_size(_display: u32) -> CGSize {
    // Physical size in millimeters (~96 DPI)
    let (w, h) = x11_backend::screen_dimensions();
    CGSize {
        width: w * 25.4 / 96.0,
        height: h * 25.4 / 96.0,
    }
}

pub extern "C" fn cg_display_pixels_wide(_display: u32) -> usize {
    let (w, _) = x11_backend::screen_dimensions();
    w as usize
}

pub extern "C" fn cg_display_pixels_high(_display: u32) -> usize {
    let (_, h) = x11_backend::screen_dimensions();
    h as usize
}

pub extern "C" fn cg_display_serial_number(display: u32) -> u32 {
    if display == 0 { 1 } else { display }
}

pub extern "C" fn cg_display_vendor_number(_display: u32) -> u32 {
    0x0610 // Apple display vendor ID
}

pub extern "C" fn cg_display_model_number(_display: u32) -> u32 {
    0xA001
}

pub extern "C" fn cg_display_unit_number(_display: u32) -> u32 {
    0
}

pub extern "C" fn cg_display_primary_display(display: u32) -> u32 {
    if display == 0 { MAIN_DISPLAY_ID } else { display }
}

struct CGDisplayModeObj {
    width: usize,
    height: usize,
    refresh_rate: f64,
}

pub extern "C" fn cg_display_copy_display_mode(_display: u32) -> *mut c_void {
    let (w, h) = x11_backend::screen_dimensions();
    Box::into_raw(Box::new(CGDisplayModeObj {
        width: w as usize,
        height: h as usize,
        refresh_rate: 60.0,
    })) as *mut c_void
}

pub extern "C" fn cg_display_mode_get_width(mode: *const c_void) -> usize {
    if mode.is_null() {
        return 1920;
    }
    unsafe { (*(mode as *const CGDisplayModeObj)).width }
}

pub extern "C" fn cg_display_mode_get_height(mode: *const c_void) -> usize {
    if mode.is_null() {
        return 1080;
    }
    unsafe { (*(mode as *const CGDisplayModeObj)).height }
}

pub extern "C" fn cg_display_mode_get_refresh_rate(mode: *const c_void) -> f64 {
    if mode.is_null() {
        return 60.0;
    }
    unsafe { (*(mode as *const CGDisplayModeObj)).refresh_rate }
}

pub extern "C" fn cg_display_mode_release(mode: *mut c_void) {
    if !mode.is_null() {
        unsafe { drop(Box::from_raw(mode as *mut CGDisplayModeObj)) };
    }
}

pub extern "C" fn cg_display_reconfig_noop() -> c_int {
    0
}

pub extern "C" fn cg_display_mirrors_display(_display: u32) -> u32 {
    0 // kCGNullDirectDisplay (not mirroring)
}

pub extern "C" fn cg_display_is_main(display: u32) -> u32 {
    if display == MAIN_DISPLAY_ID { 1 } else { 0 }
}

pub extern "C" fn cg_display_is_online(_display: u32) -> u32 {
    1
}

pub extern "C" fn cg_display_is_asleep(_display: u32) -> u32 {
    0
}

pub extern "C" fn cg_display_id_to_opengl_mask(_display: u32) -> u32 {
    1
}

pub extern "C" fn cg_return_null() -> *mut c_void {
    core::ptr::null_mut()
}

// ============================================================================
// CGColorSpace & CGBitmapContext
// ============================================================================

static SRGB_COLORSPACE_TAG: usize = 0x5352_4742;
static GRAY_COLORSPACE_TAG: usize = 0x4752_4159;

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

const CG_COLOR_MAGIC: u64 = 0x4347_434f_4c4f_525f;

#[repr(C)]
struct CGColorObj {
    magic: u64,
    rgba: [f64; 4],
}

static WHITE_CG_COLOR: CGColorObj = CGColorObj {
    magic: CG_COLOR_MAGIC,
    rgba: [1.0, 1.0, 1.0, 1.0],
};
static BLACK_CG_COLOR: CGColorObj = CGColorObj {
    magic: CG_COLOR_MAGIC,
    rgba: [0.0, 0.0, 0.0, 1.0],
};
static CLEAR_CG_COLOR: CGColorObj = CGColorObj {
    magic: CG_COLOR_MAGIC,
    rgba: [0.0, 0.0, 0.0, 0.0],
};

#[inline]
fn is_valid_ptr_addr(ptr: *const c_void) -> bool {
    let a = ptr as usize;
    a >= 0x10000 && a < 0x0000_7fff_ffff_ffff && (a & 7) == 0
}

unsafe fn as_cg_color<'a>(c: *const c_void) -> Option<&'a CGColorObj> {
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
// CGPath (immutable element list, produced by CTFontCreatePathForGlyph)
// ============================================================================

const CG_PATH_MAGIC: u64 = 0x4347_5041_5448_315f;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CGPathElement {
    pub ty: i32,
    pub points: *mut CGPoint,
}

#[repr(C)]
struct CGPathObj {
    magic: u64,
    refcount: AtomicUsize,
    elems: Vec<(i32, [CGPoint; 3])>,
}

pub fn cg_path_from_elements(elems: Vec<(i32, [CGPoint; 3])>) -> *mut c_void {
    Box::into_raw(Box::new(CGPathObj {
        magic: CG_PATH_MAGIC,
        refcount: AtomicUsize::new(1),
        elems,
    })) as *mut c_void
}

unsafe fn as_cg_path<'a>(p: *const c_void) -> Option<&'a CGPathObj> {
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
    match unsafe { as_cg_path(p) } {
        Some(obj) => {
            if obj.refcount.fetch_sub(1, Ordering::Release) == 1 {
                core::sync::atomic::fence(Ordering::Acquire);
                unsafe { drop(Box::from_raw(p as *mut CGPathObj)) };
            }
            true
        }
        None => false,
    }
}

pub extern "C" fn cg_path_retain(path: *mut c_void) -> *mut c_void {
    retain_cg_path_if_valid(path);
    path
}

pub extern "C" fn cg_path_release(path: *mut c_void) {
    release_cg_path_if_valid(path);
}

const CG_DP_MAGIC: u64 = 0x4347_4450_524f_5631;

#[repr(C)]
struct CGDataProviderObj {
    magic: u64,
    bytes: Vec<u8>,
}

pub(crate) fn data_provider_bytes(provider: *const c_void) -> Option<Vec<u8>> {
    if !is_valid_ptr_addr(provider) {
        return None;
    }
    let obj = unsafe { &*(provider as *const CGDataProviderObj) };
    if obj.magic == CG_DP_MAGIC {
        Some(obj.bytes.clone())
    } else {
        None
    }
}

pub extern "C" fn cg_data_provider_create_with_cfdata(data: *const c_void) -> *mut c_void {
    let bytes = cf_bridge()
        .and_then(|b| (b.read_cf_data)(data))
        .unwrap_or_default();
    Box::into_raw(Box::new(CGDataProviderObj {
        magic: CG_DP_MAGIC,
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
        bytes,
    })) as *mut c_void
}

pub extern "C" fn cg_data_provider_copy_data(provider: *const c_void) -> *mut c_void {
    let bytes = data_provider_bytes(provider).unwrap_or_default();
    cf_bridge()
        .map(|b| (b.create_cf_data)(&bytes))
        .unwrap_or(core::ptr::null_mut())
}

pub extern "C" fn cg_data_provider_release(provider: *mut c_void) {
    if is_valid_ptr_addr(provider) {
        let obj = unsafe { &*(provider as *const CGDataProviderObj) };
        if obj.magic == CG_DP_MAGIC {
            unsafe { drop(Box::from_raw(provider as *mut CGDataProviderObj)) };
        }
    }
}

const CG_CTX_MAGIC: u64 = 0x4347_4354_5831_5f5f;

#[repr(C)]
struct CGBitmapCtx {
    magic: u64,
    width: usize,
    height: usize,
    bytes_per_row: usize,
    bytes_per_pixel: usize,
    bitmap_info: u32,
    blend_mode: i32,
    _owned_buf: Option<Vec<u8>>,
    data_ptr: *mut u8,
    ctm: CGAffineTransform,
    fill_rgba: [f64; 4],
    text_matrix: CGAffineTransform,
    text_pos: CGPoint,
    gstate_stack: Vec<(CGAffineTransform, [f64; 4], i32)>,
}

#[inline]
unsafe fn as_bitmap_ctx<'a>(ctx: *mut c_void) -> Option<&'a mut CGBitmapCtx> {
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

pub extern "C" fn cg_context_release(ctx: *mut c_void) {
    if unsafe { as_bitmap_ctx(ctx) }.is_some() {
        unsafe { drop(Box::from_raw(ctx as *mut CGBitmapCtx)) };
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
        c.fill_rgba[3] = alpha.clamp(0.0, 1.0);
    }
}

pub extern "C" fn cg_context_clip_to_rects(_ctx: *mut c_void, _rects: *const CGRect, _count: usize) {}

pub extern "C" fn cg_context_clip_to_rect(_ctx: *mut c_void, _rect: CGRect) {}

pub extern "C" fn cg_context_begin_transparency_layer_with_rect(
    _ctx: *mut c_void,
    _rect: CGRect,
    _aux_info: *const c_void,
) {
}

pub extern "C" fn cg_context_set_bool_opt(_ctx: *mut c_void, _v: u8) {}

pub extern "C" fn cg_context_save_gstate(ctx: *mut c_void) {
    if let Some(c) = unsafe { as_bitmap_ctx(ctx) } {
        c.gstate_stack.push((c.ctm, c.fill_rgba, c.blend_mode));
    }
}

pub extern "C" fn cg_context_restore_gstate(ctx: *mut c_void) {
    if let Some(c) = unsafe { as_bitmap_ctx(ctx) } {
        if let Some((ctm, rgba, blend_mode)) = c.gstate_stack.pop() {
            c.ctm = ctm;
            c.fill_rgba = rgba;
            c.blend_mode = blend_mode;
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
fn blend_ctx_pixel(c: &CGBitmapCtx, mx: usize, my: usize, cov_u8: u8) {
    if cov_u8 == 0 || c.data_ptr.is_null() || mx >= c.width || my >= c.height {
        return;
    }
    let off = my * c.bytes_per_row + mx * c.bytes_per_pixel;
    let alpha = ((cov_u8 as f64 / 255.0) * c.fill_rgba[3]).clamp(0.0, 1.0);
    if alpha <= 0.0 {
        return;
    }
    if c.bytes_per_pixel == 1 {
        let old = unsafe { *c.data_ptr.add(off) } as f64 / 255.0;
        let out = (alpha + old * (1.0 - alpha)).clamp(0.0, 1.0);
        unsafe { *c.data_ptr.add(off) = (out * 255.0 + 0.5) as u8 };
    } else if c.bytes_per_pixel == 4 {
        let p = unsafe { c.data_ptr.add(off) };
        let sr = c.fill_rgba[0].clamp(0.0, 1.0) * alpha;
        let sg = c.fill_rgba[1].clamp(0.0, 1.0) * alpha;
        let sb = c.fill_rgba[2].clamp(0.0, 1.0) * alpha;
        let inv = 1.0 - alpha;
        unsafe {
            let db = *p as f64 / 255.0;
            let dg = *p.add(1) as f64 / 255.0;
            let dr = *p.add(2) as f64 / 255.0;
            let da = *p.add(3) as f64 / 255.0;
            *p = ((sb + db * inv).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            *p.add(1) = ((sg + dg * inv).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            *p.add(2) = ((sr + dr * inv).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            *p.add(3) = ((alpha + da * inv).clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
        }
    }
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
    for y in mem_y0..mem_y1 {
        let row_off = y * c.bytes_per_row;
        for x in x0..x1 {
            unsafe {
                core::ptr::write_bytes(c.data_ptr.add(row_off + x * c.bytes_per_pixel), 0, c.bytes_per_pixel);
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
    for y in mem_y0..mem_y1 {
        for x in x0..x1 {
            blend_ctx_pixel(c, x, y, 255);
        }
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
        blend_ctx_pixel(c, x, y0, 255);
        blend_ctx_pixel(c, x, y1 - 1, 255);
    }
    for y in y0..y1 {
        blend_ctx_pixel(c, x0, y, 255);
        blend_ctx_pixel(c, x1 - 1, y, 255);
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
                blend_ctx_pixel(c, x, y, 255);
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

    for row in 0..rows as isize {
        let my = dst_y0 + row;
        if my < 0 || my >= c.height as isize {
            continue;
        }
        let src_row_off = if pitch >= 0 {
            row * pitch as isize
        } else {
            (rows as isize - 1 - row) * (-pitch as isize)
        };
        let src_row = unsafe { bitmap_buf.offset(src_row_off) };
        for col in 0..width as isize {
            let mx = dst_x0 + col;
            if mx < 0 || mx >= c.width as isize {
                continue;
            }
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

static DEFAULT_COLOR_COMPONENTS: [f64; 4] = [0.0, 0.0, 0.0, 1.0];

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

pub extern "C" fn cg_context_get_text_matrix(ctx: *const c_void) -> CGAffineTransform {
    unsafe { as_bitmap_ctx(ctx as *mut c_void) }
        .map(|c| c.text_matrix)
        .unwrap_or(CG_AFFINE_TRANSFORM_IDENTITY)
}

const CG_IMG_MAGIC: u64 = 0x4347_494d_4731_5f5f;

#[repr(C)]
struct CGImageObj {
    magic: u64,
    refcount: AtomicUsize,
    width: usize,
    height: usize,
    bits_per_component: usize,
    bits_per_pixel: usize,
    bytes_per_row: usize,
    bitmap_info: u32,
    pixels: Vec<u8>,
}

#[inline]
unsafe fn as_cg_image<'a>(img: *const c_void) -> Option<&'a CGImageObj> {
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
fn channel_layout(bitmap_info: u32) -> (u32, bool) {
    let alpha_info = bitmap_info & 0x1f;
    let byte_order = bitmap_info & 0x7000;
    let little = byte_order == 0x2000;
    (alpha_info, little)
}

#[inline]
fn unpack_pixel_premul(px: &[u8], bpp: usize, bitmap_info: u32) -> [f64; 4] {
    if bpp == 1 {
        let v = px[0] as f64 / 255.0;
        let alpha_info = bitmap_info & 0x1f;
        return if alpha_info == 7 {
            [0.0, 0.0, 0.0, v]
        } else {
            [v, v, v, 1.0]
        };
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
fn pack_pixel_from_premul(rgba: [f64; 4], bpp: usize, bitmap_info: u32) -> [u8; 4] {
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
fn sample_cg_image_bilinear(img: &CGImageObj, sx: f64, sy: f64) -> [f64; 4] {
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

pub extern "C" fn cg_image_retain(image: *mut c_void) -> *mut c_void {
    if let Some(img) = unsafe { as_cg_image(image) } {
        img.refcount.fetch_add(1, Ordering::Relaxed);
    }
    image
}

pub extern "C" fn cg_image_release(image: *mut c_void) {
    if let Some(img) = unsafe { as_cg_image(image) } {
        if img.refcount.fetch_sub(1, Ordering::Release) == 1 {
            core::sync::atomic::fence(Ordering::Acquire);
            unsafe { drop(Box::from_raw(image as *mut CGImageObj)) };
        }
    }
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

    let flip_x = c.ctm.a < 0.0;
    let flip_y = c.ctm.d < 0.0;
    let is_copy = c.blend_mode == 17; // kCGBlendModeCopy
    let src_w_f = img.width as f64;
    let src_h_f = img.height as f64;

    for y in y0..y1 {
        let mut v = ((y as f64 + 0.5) - dst_mem_y0_f) / dst_h_f;
        if !(0.0..1.0).contains(&v) {
            v = v.clamp(0.0, 1.0 - f64::EPSILON);
        }
        if flip_y {
            v = 1.0 - v;
        }
        let sy = v * src_h_f - 0.5;
        let row_off = y * c.bytes_per_row;

        for x in x0..x1 {
            let mut u = ((x as f64 + 0.5) - dst_x0_f) / dst_w_f;
            if !(0.0..1.0).contains(&u) {
                u = u.clamp(0.0, 1.0 - f64::EPSILON);
            }
            if flip_x {
                u = 1.0 - u;
            }
            let sx = u * src_w_f - 0.5;
            let src_rgba = sample_cg_image_bilinear(img, sx, sy);

            let dst_off = row_off + x * c.bytes_per_pixel;
            let dst_px = unsafe { core::slice::from_raw_parts_mut(c.data_ptr.add(dst_off), c.bytes_per_pixel) };

            let out_rgba = if is_copy || src_rgba[3] >= 0.9999 {
                src_rgba
            } else {
                let dst_rgba = unpack_pixel_premul(dst_px, c.bytes_per_pixel, c.bitmap_info);
                let inv = (1.0 - src_rgba[3]).clamp(0.0, 1.0);
                [
                    src_rgba[0] + dst_rgba[0] * inv,
                    src_rgba[1] + dst_rgba[1] * inv,
                    src_rgba[2] + dst_rgba[2] * inv,
                    src_rgba[3] + dst_rgba[3] * inv,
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
    let x1 = rect.origin.x * t.a + rect.origin.y * t.c + t.tx;
    let y1 = rect.origin.x * t.b + rect.origin.y * t.d + t.ty;
    let x2 = (rect.origin.x + rect.size.width) * t.a + (rect.origin.y + rect.size.height) * t.c + t.tx;
    let y2 = (rect.origin.x + rect.size.width) * t.b + (rect.origin.y + rect.size.height) * t.d + t.ty;
    let min_x = x1.min(x2);
    let min_y = y1.min(y2);
    CGRect {
        origin: CGPoint { x: min_x, y: min_y },
        size: CGSize {
            width: (x1.max(x2) - min_x).abs(),
            height: (y1.max(y2) - min_y).abs(),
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

static K_IOSURFACE_KEYS: [usize; 10] = [101, 102, 103, 104, 105, 106, 107, 108, 109, 110];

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

type CfDictIntLookupFn = fn(*const c_void, *const c_void) -> Option<usize>;
static CF_DICT_INT_LOOKUP: std::sync::RwLock<Option<CfDictIntLookupFn>> = std::sync::RwLock::new(None);

pub fn set_cf_dict_int_lookup(f: CfDictIntLookupFn) {
    if let Ok(mut g) = CF_DICT_INT_LOOKUP.write() {
        *g = Some(f);
    }
}

pub extern "C" fn io_surface_is_in_use(_s: *const c_void) -> u8 {
    0
}

// ============================================================================
// IOSurface (real heap-backed pixel surface for Qt6 backing stores)
// ============================================================================

const IOSURFACE_MAGIC: u64 = 0x494f_5355_5246_315f;
static NEXT_SURFACE_ID: AtomicU32 = AtomicU32::new(1);
static NEXT_SURFACE_PORT: AtomicU32 = AtomicU32::new(0x5000_0003);
static IOSURFACE_PORTS: OnceLock<Mutex<HashMap<u32, usize>>> = OnceLock::new();

fn iosurface_ports() -> &'static Mutex<HashMap<u32, usize>> {
    IOSURFACE_PORTS.get_or_init(|| Mutex::new(HashMap::new()))
}

#[repr(C)]
struct IoSurfaceObjcClass {
    isa: *const IoSurfaceObjcClass,
    superclass: *const IoSurfaceObjcClass,
    cache: *const c_void,
    vtable: *const c_void,
    name: *const c_char,
}
unsafe impl Sync for IoSurfaceObjcClass {}

static IOSURFACE_OBJC_CLASS: IoSurfaceObjcClass = IoSurfaceObjcClass {
    isa: &raw const IOSURFACE_OBJC_CLASS,
    superclass: core::ptr::null(),
    cache: core::ptr::null(),
    vtable: 0x4d41_4352_4f43_4c53usize as *const c_void,
    name: c"IOSurface".as_ptr(),
};

#[repr(C)]
struct IoSurfaceObj {
    isa: *const IoSurfaceObjcClass,
    magic: u64,
    refcount: AtomicUsize,
    id: u32,
    width: usize,
    height: usize,
    bytes_per_row: usize,
    pixel_format: u32,
    bytes_per_element: usize,
    pixels: Vec<u8>,
}

#[inline]
unsafe fn as_iosurface<'a>(s: *const c_void) -> Option<&'a IoSurfaceObj> {
    if !is_valid_ptr_addr(s) {
        return None;
    }
    let obj = unsafe { &*(s as *const IoSurfaceObj) };
    if obj.magic == IOSURFACE_MAGIC {
        Some(obj)
    } else {
        None
    }
}

pub fn retain_iosurface_if_valid(s: *mut c_void) -> bool {
    if let Some(obj) = unsafe { as_iosurface(s) } {
        obj.refcount.fetch_add(1, Ordering::Relaxed);
        true
    } else {
        false
    }
}

pub fn release_iosurface_if_valid(s: *mut c_void) -> bool {
    if let Some(obj) = unsafe { as_iosurface(s) } {
        if obj.refcount.fetch_sub(1, Ordering::AcqRel) == 1 {
            unsafe { drop(Box::from_raw(s as *mut IoSurfaceObj)) };
        }
        true
    } else {
        false
    }
}

pub extern "C" fn io_surface_create(props: *const c_void) -> *mut c_void {
    let mut w = 1280usize;
    let mut h = 800usize;
    let mut bpr = 0usize;
    let mut fmt = 0x4247_5241u32; // 'BGRA'
    let mut bpe = 4usize;
    if !props.is_null() {
        if let Ok(g) = CF_DICT_INT_LOOKUP.read() {
            if let Some(lookup) = *g {
                if let Some(vw) = lookup(props, K_IOSURFACE_KEY_PTRS[5].0) {
                    w = vw.clamp(1, 7680);
                }
                if let Some(vh) = lookup(props, K_IOSURFACE_KEY_PTRS[3].0) {
                    h = vh.clamp(1, 4320);
                }
                if let Some(vb) = lookup(props, K_IOSURFACE_KEY_PTRS[2].0) {
                    bpr = vb;
                }
                if let Some(vf) = lookup(props, K_IOSURFACE_KEY_PTRS[4].0) {
                    fmt = vf as u32;
                }
                if let Some(ve) = lookup(props, K_IOSURFACE_KEY_PTRS[1].0) {
                    bpe = ve.clamp(1, 16);
                }
            }
        }
    }
    if bpr < w * bpe {
        bpr = (w * bpe + 63) & !63;
    }
    Box::into_raw(Box::new(IoSurfaceObj {
        isa: &raw const IOSURFACE_OBJC_CLASS,
        magic: IOSURFACE_MAGIC,
        refcount: AtomicUsize::new(1),
        id: NEXT_SURFACE_ID.fetch_add(1, Ordering::Relaxed),
        width: w,
        height: h,
        bytes_per_row: bpr,
        pixel_format: fmt,
        bytes_per_element: bpe,
        pixels: vec![0u8; bpr.saturating_mul(h).max(4)],
    })) as *mut c_void
}

/// If `surface` is a valid `IoSurfaceObj`, present its 32-bit BGRA pixels directly to `win_id`.
pub fn present_iosurface_to_window(surface: *mut c_void, win_id: u64) -> bool {
    let addr = surface as usize;
    if addr < 0x10000 || addr >= 0x0000_7fff_ffff_ffff || (addr & 7) != 0 || win_id == 0 {
        return false;
    }
    let obj = unsafe { &mut *(surface as *mut IoSurfaceObj) };
    if obj.magic != IOSURFACE_MAGIC {
        return false;
    }
    crate::x11_backend::present_bgra(
        win_id,
        obj.width as u32,
        obj.height as u32,
        obj.bytes_per_row as u32,
        obj.pixels.as_mut_ptr(),
    );
    true
}

pub extern "C" fn io_surface_get_id(s: *const c_void) -> u32 {
    if s.is_null() { 0 } else { unsafe { (*(s as *const IoSurfaceObj)).id } }
}

pub extern "C" fn io_surface_get_width(s: *const c_void) -> usize {
    if s.is_null() { 0 } else { unsafe { (*(s as *const IoSurfaceObj)).width } }
}

pub extern "C" fn io_surface_get_height(s: *const c_void) -> usize {
    if s.is_null() { 0 } else { unsafe { (*(s as *const IoSurfaceObj)).height } }
}

pub extern "C" fn io_surface_get_bpr(s: *const c_void) -> usize {
    if s.is_null() { 0 } else { unsafe { (*(s as *const IoSurfaceObj)).bytes_per_row } }
}

pub extern "C" fn io_surface_get_base_addr(s: *mut c_void) -> *mut c_void {
    if s.is_null() {
        core::ptr::null_mut()
    } else {
        unsafe { (*(s as *mut IoSurfaceObj)).pixels.as_mut_ptr() as *mut c_void }
    }
}

pub extern "C" fn io_surface_get_alloc_size(s: *const c_void) -> usize {
    if s.is_null() { 0 } else { unsafe { (*(s as *const IoSurfaceObj)).pixels.len() } }
}

pub extern "C" fn io_surface_align_property(_prop: *const c_void, value: usize) -> usize {
    (value + 63) & !63
}

pub extern "C" fn io_surface_ok() -> c_int {
    0
}

pub extern "C" fn io_surface_get_pixel_format(s: *const c_void) -> u32 {
    unsafe { as_iosurface(s) }
        .map(|o| o.pixel_format)
        .unwrap_or(0)
}

pub extern "C" fn io_surface_get_bytes_per_element(s: *const c_void) -> usize {
    unsafe { as_iosurface(s) }
        .map(|o| o.bytes_per_element)
        .unwrap_or(0)
}

pub extern "C" fn io_surface_get_plane_count(_s: *const c_void) -> usize {
    0
}

pub extern "C" fn io_surface_get_width_of_plane(s: *const c_void, plane: usize) -> usize {
    if plane == 0 {
        io_surface_get_width(s)
    } else {
        0
    }
}

pub extern "C" fn io_surface_get_height_of_plane(s: *const c_void, plane: usize) -> usize {
    if plane == 0 {
        io_surface_get_height(s)
    } else {
        0
    }
}

pub extern "C" fn io_surface_get_bpr_of_plane(s: *const c_void, plane: usize) -> usize {
    if plane == 0 {
        io_surface_get_bpr(s)
    } else {
        0
    }
}

pub extern "C" fn io_surface_get_bpe_of_plane(s: *const c_void, plane: usize) -> usize {
    if plane == 0 {
        io_surface_get_bytes_per_element(s)
    } else {
        0
    }
}

pub extern "C" fn io_surface_get_base_addr_of_plane(
    s: *mut c_void,
    plane: usize,
) -> *mut c_void {
    if plane == 0 {
        io_surface_get_base_addr(s)
    } else {
        core::ptr::null_mut()
    }
}

pub extern "C" fn io_surface_set_purgeable(
    _s: *mut c_void,
    _new_state: u32,
    old_state: *mut u32,
) -> c_int {
    if !old_state.is_null() {
        unsafe { *old_state = 0 };
    }
    0
}

pub extern "C" fn io_surface_create_mach_port(s: *mut c_void) -> u32 {
    if unsafe { as_iosurface(s) }.is_none() {
        return 0;
    }
    retain_iosurface_if_valid(s);
    let port = NEXT_SURFACE_PORT.fetch_add(0x100, Ordering::Relaxed);
    iosurface_ports().lock().unwrap().insert(port, s as usize);
    port
}

pub extern "C" fn io_surface_lookup_from_mach_port(port: u32) -> *mut c_void {
    let ptr = iosurface_ports()
        .lock()
        .unwrap()
        .get(&port)
        .copied()
        .unwrap_or(0) as *mut c_void;
    if !ptr.is_null() {
        retain_iosurface_if_valid(ptr);
    }
    ptr
}

pub fn register_symbols(s: &mut HashMap<&'static str, usize>) {
    macro_rules! reg {
        ($name:expr, $ptr:expr) => {
            s.insert($name, $ptr as *const () as usize);
        };
    }

    reg!("_CGAffineTransformIdentity", &raw const CG_AFFINE_TRANSFORM_IDENTITY);
    reg!("_CGRectZero", &raw const CG_RECT_ZERO);
    reg!("_CGPointZero", &raw const CG_POINT_ZERO);
    reg!("_CGSizeZero", &raw const CG_SIZE_ZERO);

    reg!("_CGAffineTransformMakeScale", cg_affine_make_scale);
    reg!("_CGAffineTransformMakeTranslation", cg_affine_make_translation);
    reg!("_CGAffineTransformMakeRotation", cg_affine_make_rotation);
    reg!("_CGAffineTransformConcat", cg_affine_concat);
    reg!("_CGAffineTransformScale", cg_affine_scale);
    reg!("_CGAffineTransformTranslate", cg_affine_translate);
    reg!("_CGAffineTransformRotate", cg_affine_rotate);
    reg!("_CGAffineTransformInvert", cg_affine_invert);
    reg!("_CGAffineTransformIsIdentity", cg_affine_is_identity);

    reg!("_CGMainDisplayID", cg_main_display_id);
    reg!("_CGGetOnlineDisplayList", cg_get_online_display_list);
    reg!("_CGGetActiveDisplayList", cg_get_online_display_list);
    reg!("_CGDisplayBounds", cg_display_bounds);
    reg!("_CGDisplayScreenSize", cg_display_screen_size);
    reg!("_CGDisplayCopyDisplayMode", cg_display_copy_display_mode);
    reg!("_CGDisplayModeGetWidth", cg_display_mode_get_width);
    reg!("_CGDisplayModeGetHeight", cg_display_mode_get_height);
    reg!("_CGDisplayModeGetPixelWidth", cg_display_mode_get_width);
    reg!("_CGDisplayModeGetPixelHeight", cg_display_mode_get_height);
    reg!("_CGDisplayModeGetRefreshRate", cg_display_mode_get_refresh_rate);
    reg!("_CGDisplayModeRelease", cg_display_mode_release);
    reg!("_CGDisplayCopyColorSpace", cg_color_space_create_rgb);
    reg!("_CGDisplayRegisterReconfigurationCallback", cg_display_reconfig_noop);
    reg!("_CGDisplayRemoveReconfigurationCallback", cg_display_reconfig_noop);
    reg!("_CGDisplayMirrorsDisplay", cg_display_mirrors_display);
    reg!("_CGDisplayIsMain", cg_display_is_main);
    reg!("_CGDisplayIsOnline", cg_display_is_online);
    reg!("_CGDisplayIsAsleep", cg_display_is_asleep);
    reg!("_CGDisplayIDToOpenGLDisplayMask", cg_display_id_to_opengl_mask);
    reg!("_CGDisplayCreateUUIDFromDisplayID", cg_return_null);
    reg!("_CGDisplayCreateImage", cg_return_null);
    reg!("_CGDisplayCreateImageForRect", cg_return_null);
    reg!("_CGDisplayIsBuiltin", cg_return_one_i32);
    reg!("_CGDisplayIsActive", cg_display_is_online);
    reg!("_CGDisplayIsInMirrorSet", cg_return_zero_i32);
    reg!("_CGDisplayIsAlwaysInMirrorSet", cg_return_zero_i32);
    reg!("_CGDisplayIsInHWMirrorSet", cg_return_zero_i32);
    reg!("_CGDisplayIsStereo", cg_return_zero_i32);
    reg!("_CGDisplayIsCaptured", cg_return_zero_i32);
    reg!("_CGDisplayCapture", cg_return_zero_i32);
    reg!("_CGDisplayRelease", cg_return_zero_i32);
    reg!("_CGDisplayHideCursor", cg_return_zero_i32);
    reg!("_CGDisplayShowCursor", cg_return_zero_i32);
    reg!("_CGDisplayMoveCursorToPoint", cg_return_zero_i32);
    reg!("_CGAssociateMouseAndMouseCursorPosition", cg_return_zero_i32);
    reg!("_CGDisplaySerialNumber", cg_display_serial_number);
    reg!("_CGDisplayVendorNumber", cg_display_vendor_number);
    reg!("_CGDisplayModelNumber", cg_display_model_number);
    reg!("_CGDisplayUnitNumber", cg_display_unit_number);
    reg!("_CGDisplayPrimaryDisplay", cg_display_primary_display);
    reg!("_CGDisplayPixelsWide", cg_display_pixels_wide);
    reg!("_CGDisplayPixelsHigh", cg_display_pixels_high);
    reg!("_CGDisplayIOServicePort", cg_return_zero_u32);
    reg!("_CGDisplayUsesOpenGLAcceleration", cg_return_one_i32);
    reg!("_CGDisplayCopyAllDisplayModes", cg_return_null);
    reg!("_CGDisplaySetDisplayMode", cg_return_zero_i32);
    reg!("_CGDisplayRotation", cg_display_rotation);
    reg!("_CGDisplayUsesForceToGray", cg_return_zero_u8);
    reg!("_CGDisplayStreamCreate", cg_return_null);
    reg!("_CGDisplayStreamGetRunLoopSource", cg_return_null);
    reg!("_CGDisplayStreamStart", cg_return_neg_one_i32);
    reg!("_CGDisplayStreamStop", cg_return_zero_i32);
    reg!("_CGDisplayStreamUpdateGetRects", cg_return_null);
    reg!("_CGColorSpaceCopyPropertyList", cg_return_null);
    reg!("_CGColorSpaceCopyICCData", cg_return_null);
    reg!("_CGEventCreate", cg_return_null);
    reg!("_CGEventCreateData", cg_return_null);
    reg!("_CGEventCreateFromData", cg_return_null);
    reg!("_CGEventCreateMouseEvent", cg_return_null);
    reg!("_CGEventGetIntegerValueField", cg_return_zero_i64);
    reg!("_CGEventGetLocation", cg_event_get_location);
    reg!("_CGEventSourceCounterForEventType", cg_return_zero_u32);
    reg!("_CGEventSourceSecondsSinceLastEventType", cg_event_source_seconds_since_last);
    reg!("_CGEventPost", cg_noop_void);
    reg!("_CGEventTapCreate", cg_return_null);
    reg!("_CGEventTapCreateForPid", cg_return_null);
    reg!("_CGEventTapEnable", cg_noop_void);
    reg!("_CGPreflightScreenCaptureAccess", cg_return_one_u8);
    reg!("_CGRequestScreenCaptureAccess", cg_return_one_u8);
    reg!("_CGSMainConnectionID", cg_return_one_i32);
    reg!("__CGSDefaultConnection", cg_return_one_i32);
    reg!("_CGSSetDenyWindowServerConnections", cg_return_zero_i32);
    reg!("_CGSSetWindowAlpha", cg_return_zero_i32);
    reg!("_CGSSetWindowTransform", cg_return_zero_i32);
    reg!("_CGSSetWindowWarp", cg_return_zero_i32);
    reg!("_CGWindowListCopyWindowInfo", cg_window_list_empty_array);
    reg!("_CGWindowListCreateDescriptionFromArray", cg_window_list_empty_array);
    reg!("_CGWindowListCreateImage", cg_return_null);
    reg!("_CGWindowListCreateImageFromArray", cg_return_null);

    reg!("_CGColorSpaceCreateDeviceRGB", cg_color_space_create_rgb);
    reg!("_CGColorSpaceCreateWithName", cg_color_space_create_rgb);
    reg!("_CGColorSpaceCreateDeviceGray", cg_color_space_create_gray);
    reg!("_CGColorSpaceRetain", cg_color_space_retain);
    reg!("_CGColorSpaceRelease", cg_color_space_release);

    reg!("_CGBitmapContextCreate", cg_bitmap_context_create);
    reg!("_CGBitmapContextGetData", cg_bitmap_context_get_data);
    reg!("_CGBitmapContextGetWidth", cg_bitmap_context_get_width);
    reg!("_CGBitmapContextGetHeight", cg_bitmap_context_get_height);
    reg!("_CGBitmapContextGetBytesPerRow", cg_bitmap_context_get_bpr);
    reg!("_CGBitmapContextGetColorSpace", cg_color_space_create_rgb);
    reg!("_CGContextRetain", cg_color_space_retain);
    reg!("_CGContextRelease", cg_context_release);
    reg!("_CGContextGetCTM", cg_context_get_ctm);
    reg!("_CGContextScaleCTM", cg_context_scale_ctm);
    reg!("_CGContextTranslateCTM", cg_context_translate_ctm);
    reg!("_CGContextRotateCTM", cg_context_rotate_ctm);
    reg!("_CGContextConcatCTM", cg_context_concat_ctm);
    reg!("_CGContextSaveGState", cg_context_save_gstate);
    reg!("_CGContextRestoreGState", cg_context_restore_gstate);
    reg!("_CGContextFlush", cg_noop_void);
    reg!("_CGContextSynchronize", cg_noop_void);
    reg!("_CGContextFillRect", cg_context_fill_rect);
    reg!("_CGContextClearRect", cg_context_clear_rect);
    reg!("_CGContextDrawImage", cg_context_draw_image);
    reg!("_CGBitmapContextCreateImage", cg_bitmap_context_create_image);
    reg!("_CGContextAddRect", cg_noop_void);
    reg!("_CGContextAddPath", cg_noop_void);
    reg!("_CGContextBeginPath", cg_noop_void);
    reg!("_CGContextFillPath", cg_noop_void);
    reg!("_CGContextClip", cg_noop_void);
    reg!("_CGContextClipToRect", cg_context_clip_to_rect);
    reg!("_CGContextClipToRects", cg_context_clip_to_rects);
    reg!("_CGContextBeginTransparencyLayerWithRect", cg_context_begin_transparency_layer_with_rect);
    reg!("_CGContextEndTransparencyLayer", cg_noop_void);
    reg!("_CGContextSetAlpha", cg_context_set_alpha);
    reg!("_CGContextSetAllowsFontSubpixelPositioning", cg_context_set_bool_opt);
    reg!("_CGContextSetAllowsFontSubpixelQuantization", cg_context_set_bool_opt);
    reg!("_CGContextSetShouldSubpixelPositionFonts", cg_context_set_bool_opt);
    reg!("_CGContextSetShouldSubpixelQuantizeFonts", cg_context_set_bool_opt);
    reg!("_CGContextGetTextMatrix", cg_context_get_text_matrix);
    reg!("_CGContextSetTextMatrix", cg_context_set_text_matrix);
    reg!("_CGContextSetTextPosition", cg_context_set_text_position);
    reg!("_CGContextSetTextDrawingMode", cg_noop_void);
    reg!("_CGContextSetFontSize", cg_noop_void);
    reg!("_CGContextSetFillColorWithColor", cg_context_set_fill_color_with_color);
    reg!("_CGContextSetGrayFillColor", cg_context_set_gray_fill_color);
    reg!("_CGContextSetRGBFillColor", cg_context_set_rgb_fill_color);
    reg!("_CGContextSetShouldAntialias", cg_noop_void);
    reg!("_CGContextSetShouldSmoothFonts", cg_noop_void);
    reg!("_CGContextSetBlendMode", cg_context_set_blend_mode);
    reg!("_CGContextSetInterpolationQuality", cg_noop_void);
    reg!("_CGColorCreate", cg_color_create);
    reg!("_CGColorCreateGenericRGB", cg_color_create_generic_rgb);
    reg!("_CGColorCreateSRGB", cg_color_create_generic_rgb);
    reg!("_CGColorRelease", cg_noop_void);
    reg!("_CGColorGetTypeID", cg_color_get_type_id);
    reg!("_CGColorGetNumberOfComponents", cg_color_get_number_of_components);
    reg!("_CGColorCreateCopyByMatchingToColorSpace", cg_color_create_copy_by_matching);
    reg!("_CGColorGetColorSpace", cg_color_space_create_rgb);
    reg!("_CGColorGetComponents", cg_color_get_components);
    reg!("_CGColorGetConstantColor", cg_color_get_constant_color);
    reg!("_CGColorSpaceGetModel", cg_color_space_get_model);
    reg!("_CGDataProviderCreateWithCFData", cg_data_provider_create_with_cfdata);
    reg!("_CGDataProviderCreateWithData", cg_data_provider_create_with_data);
    reg!("_CGDataProviderCopyData", cg_data_provider_copy_data);
    reg!("_CGDataProviderRelease", cg_data_provider_release);
    reg!("_CGImageCreate", cg_image_create);
    reg!("_CGImageMaskCreate", cg_return_null);
    reg!("_CGImageCreateCopyWithColorSpace", cg_image_create_copy_with_color_space);
    reg!("_CGImageRetain", cg_image_retain);
    reg!("_CGImageRelease", cg_image_release);
    reg!("_CGRectGetMaxY", cg_rect_get_max_y);
    reg!("_CGRectGetMaxX", cg_rect_get_max_x);
    reg!("_CGRectGetMidX", cg_rect_get_mid_x);
    reg!("_CGRectGetMidY", cg_rect_get_mid_y);
    reg!("_CGRectGetWidth", cg_rect_get_width);
    reg!("_CGRectGetHeight", cg_rect_get_height);
    reg!("_CGRectEqualToRect", cg_rect_equal_to_rect);
    reg!("_CGRectInset", cg_rect_inset);
    reg!("_CGRectMakeWithDictionaryRepresentation", cg_rect_make_with_dictionary_rep);
    reg!("_CGRectNull", &raw const CG_RECT_NULL);
    reg!("_CGRectApplyAffineTransform", cg_rect_apply_affine_transform);
    reg!("_CGGetDisplaysWithRect", cg_get_displays_with_rect);
    reg!("_CGRectInfinite", &raw const CG_RECT_INFINITE);
    reg!("_kCGColorBlack", &raw const K_IOSURFACE_KEY_PTRS[8]);
    reg!("_kCGColorWhite", &raw const K_IOSURFACE_KEY_PTRS[9]);
    reg!("_CGImageGetColorSpace", cg_color_space_create_rgb);
    reg!("_CGImageGetDataProvider", cg_image_get_data_provider);
    reg!("_CGFontCopyTableForTag", cg_return_null);
    reg!("_CGFontGetUnitsPerEm", cg_font_get_units_per_em);
    reg!("_CGFontRenderingGetFontSmoothingDisabled", cg_return_zero_u8);
    reg!("_CGImageGetWidth", cg_image_get_width);
    reg!("_CGImageGetHeight", cg_image_get_height);
    reg!("_CGImageGetBitsPerComponent", cg_image_get_bits_per_component);
    reg!("_CGImageGetBitsPerPixel", cg_image_get_bits_per_pixel);
    reg!("_CGImageGetBytesPerRow", cg_image_get_bytes_per_row);
    reg!("_CGImageGetBitmapInfo", cg_image_get_bitmap_info);
    reg!("_CGImageGetAlphaInfo", cg_image_get_alpha_info);
    reg!("_CGImageDestinationAddImage", cg_noop_void);
    reg!("_CGImageDestinationAddImageFromSource", cg_noop_void);
    reg!("_CGImageDestinationCreateWithData", cg_return_null);
    reg!("_CGImageDestinationCreateWithURL", cg_return_null);
    reg!("_CGImageDestinationFinalize", cg_return_one_u8);
    reg!("_CGImageSourceCreateImageAtIndex", cg_return_null);
    reg!("_CGImageSourceCreateWithData", cg_return_null);
    reg!("_CGImageSourceCreateWithURL", cg_return_null);
    reg!("_CGImageSourceCopyPropertiesAtIndex", cg_return_null);
    reg!("_CGImageSourceGetCount", cg_return_zero_usize);
    // Additional CoreGraphics geometry, context drawing, paths & gradients
    reg!("_CGRectContainsPoint", cg_rect_contains_point);
    reg!("_CGRectIntegral", cg_rect_integral);
    reg!("_CGRectIntersection", cg_rect_intersection);
    reg!("_CGRectIntersectsRect", cg_rect_intersects_rect);
    reg!("_CGRectIsEmpty", cg_rect_is_empty);
    reg!("_CGRectUnion", cg_rect_union);
    reg!("_CGWarpMouseCursorPosition", cg_warp_mouse_cursor_position);
    reg!("_CGDirectDisplayCopyCurrentMetalDevice", cg_return_null);
    reg!("_CGGradientCreateWithColorComponents", cg_return_null);
    reg!("_CGGradientRelease", cg_noop_void);
    reg!("_CGContextAddArc", cg_noop_void);
    reg!("_CGContextAddArcToPoint", cg_noop_void);
    reg!("_CGContextAddCurveToPoint", cg_noop_void);
    reg!("_CGContextAddLineToPoint", cg_noop_void);
    reg!("_CGContextAddLines", cg_noop_void);
    reg!("_CGContextClosePath", cg_noop_void);
    reg!("_CGContextDrawLinearGradient", cg_noop_void);
    reg!("_CGContextDrawPath", cg_noop_void);
    reg!("_CGContextEOFillPath", cg_noop_void);
    reg!("_CGContextFillEllipseInRect", cg_context_fill_ellipse_in_rect);
    reg!("_CGContextGetClipBoundingBox", cg_context_get_clip_bounding_box);
    reg!("_CGContextMoveToPoint", cg_noop_void);
    reg!("_CGContextSetGrayStrokeColor", cg_noop_void);
    reg!("_CGContextSetLineCap", cg_noop_void);
    reg!("_CGContextSetLineDash", cg_noop_void);
    reg!("_CGContextSetLineJoin", cg_noop_void);
    reg!("_CGContextSetLineWidth", cg_noop_void);
    reg!("_CGContextSetRGBStrokeColor", cg_noop_void);
    reg!("_CGContextSetShadowWithColor", cg_noop_void);
    reg!("_CGContextSetStrokeColorWithColor", cg_noop_void);
    reg!("_CGContextStrokeEllipseInRect", cg_context_stroke_ellipse_in_rect);
    reg!("_CGContextStrokeLineSegments", cg_noop_void);
    reg!("_CGContextStrokePath", cg_noop_void);
    reg!("_CGContextStrokeRect", cg_context_stroke_rect);
    reg!("_CGPathCreateMutable", cg_return_null);
    reg!("_CGPathCreateCopy", cg_return_null);
    reg!("_CGPathCreateWithEllipseInRect", cg_return_null);
    reg!("_CGPathCreateWithRect", cg_return_null);
    reg!("_CGPathCreateWithRoundedRect", cg_return_null);
    reg!("_CGPathIsEmpty", cg_path_is_empty);
    reg!("_CGPathContainsPoint", cg_return_zero_u8);
    reg!("_CGPathMoveToPoint", cg_noop_void);
    reg!("_CGPathAddLineToPoint", cg_noop_void);
    reg!("_CGPathAddCurveToPoint", cg_noop_void);
    reg!("_CGPathAddEllipseInRect", cg_noop_void);
    reg!("_CGPathAddRoundedRect", cg_noop_void);
    reg!("_CGPathAddRect", cg_noop_void);
    reg!("_CGPathCloseSubpath", cg_noop_void);
    reg!("_CGPathApply", cg_path_apply);
    reg!("_CGPathRetain", cg_path_retain);
    reg!("_CGPathRelease", cg_path_release);
    // QuartzCore 3D transform math
    reg!("_CATransform3DConcat", ca_transform3d_concat);
    reg!("_CATransform3DRotate", ca_transform3d_rotate);
    reg!("_CATransform3DScale", ca_transform3d_scale);
    reg!("_CATransform3DTranslate", ca_transform3d_translate);
    // GLKit identity globals & quaternion slerp
    reg!("_GLKMatrix4Identity", &raw const GLK_MATRIX4_IDENTITY);
    reg!("_GLKQuaternionIdentity", &raw const GLK_QUATERNION_IDENTITY);
    reg!("_GLKQuaternionSlerp", glk_quaternion_slerp);

    // IOSurface
    reg!("_IOSurfaceCreate", io_surface_create);
    reg!("_IOSurfaceGetID", io_surface_get_id);
    reg!("_IOSurfaceGetSeed", cg_return_one_i32);
    reg!("_IOSurfaceLookup", cg_return_null);
    reg!("_IOSurfaceGetWidth", io_surface_get_width);
    reg!("_IOSurfaceGetHeight", io_surface_get_height);
    reg!("_IOSurfaceGetBytesPerRow", io_surface_get_bpr);
    reg!("_IOSurfaceGetBaseAddress", io_surface_get_base_addr);
    reg!("_IOSurfaceGetAllocSize", io_surface_get_alloc_size);
    reg!("_IOSurfaceGetPixelFormat", io_surface_get_pixel_format);
    reg!("_IOSurfaceGetBytesPerElement", io_surface_get_bytes_per_element);
    reg!("_IOSurfaceGetPlaneCount", io_surface_get_plane_count);
    reg!("_IOSurfaceGetWidthOfPlane", io_surface_get_width_of_plane);
    reg!("_IOSurfaceGetHeightOfPlane", io_surface_get_height_of_plane);
    reg!("_IOSurfaceGetBytesPerRowOfPlane", io_surface_get_bpr_of_plane);
    reg!("_IOSurfaceGetBytesPerElementOfPlane", io_surface_get_bpe_of_plane);
    reg!("_IOSurfaceGetBaseAddressOfPlane", io_surface_get_base_addr_of_plane);
    reg!("_IOSurfaceSetPurgeable", io_surface_set_purgeable);
    reg!("_IOSurfaceCreateMachPort", io_surface_create_mach_port);
    reg!("_IOSurfaceLookupFromMachPort", io_surface_lookup_from_mach_port);
    reg!("_IOSurfaceAlignProperty", io_surface_align_property);
    reg!("_IOSurfaceLock", io_surface_ok);
    reg!("_IOSurfaceUnlock", io_surface_ok);
    reg!("_IOSurfaceIncrementUseCount", cg_noop_void);
    reg!("_IOSurfaceDecrementUseCount", cg_noop_void);
    reg!("_IOSurfaceIsInUse", io_surface_is_in_use);
    reg!("_IOSurfaceSetValue", cg_noop_void);
    reg!("_IOSurfaceRemoveValue", cg_noop_void);
    reg!("_kIOSurfaceAllocSize", &raw const K_IOSURFACE_KEY_PTRS[0]);
    reg!("_kIOSurfaceBytesPerElement", &raw const K_IOSURFACE_KEY_PTRS[1]);
    reg!("_kIOSurfaceBytesPerRow", &raw const K_IOSURFACE_KEY_PTRS[2]);
    reg!("_kIOSurfaceHeight", &raw const K_IOSURFACE_KEY_PTRS[3]);
    reg!("_kIOSurfacePixelFormat", &raw const K_IOSURFACE_KEY_PTRS[4]);
    reg!("_kIOSurfaceWidth", &raw const K_IOSURFACE_KEY_PTRS[5]);
    reg!("_kIOSurfaceColorSpace", &raw const K_IOSURFACE_KEY_PTRS[6]);
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CATransform3D {
    pub m11: f64, pub m12: f64, pub m13: f64, pub m14: f64,
    pub m21: f64, pub m22: f64, pub m23: f64, pub m24: f64,
    pub m31: f64, pub m32: f64, pub m33: f64, pub m34: f64,
    pub m41: f64, pub m42: f64, pub m43: f64, pub m44: f64,
}

impl CATransform3D {
    const IDENTITY: Self = Self {
        m11: 1.0, m12: 0.0, m13: 0.0, m14: 0.0,
        m21: 0.0, m22: 1.0, m23: 0.0, m24: 0.0,
        m31: 0.0, m32: 0.0, m33: 1.0, m34: 0.0,
        m41: 0.0, m42: 0.0, m43: 0.0, m44: 1.0,
    };
    fn to_arr(self) -> [[f64; 4]; 4] {
        [
            [self.m11, self.m12, self.m13, self.m14],
            [self.m21, self.m22, self.m23, self.m24],
            [self.m31, self.m32, self.m33, self.m34],
            [self.m41, self.m42, self.m43, self.m44],
        ]
    }
    fn from_arr(a: [[f64; 4]; 4]) -> Self {
        Self {
            m11: a[0][0], m12: a[0][1], m13: a[0][2], m14: a[0][3],
            m21: a[1][0], m22: a[1][1], m23: a[1][2], m24: a[1][3],
            m31: a[2][0], m32: a[2][1], m33: a[2][2], m34: a[2][3],
            m41: a[3][0], m42: a[3][1], m43: a[3][2], m44: a[3][3],
        }
    }
}

pub extern "C" fn ca_transform3d_concat(a: CATransform3D, b: CATransform3D) -> CATransform3D {
    let ma = a.to_arr();
    let mb = b.to_arr();
    let mut out = [[0.0f64; 4]; 4];
    for i in 0..4 {
        for j in 0..4 {
            out[i][j] = ma[i][0] * mb[0][j]
                + ma[i][1] * mb[1][j]
                + ma[i][2] * mb[2][j]
                + ma[i][3] * mb[3][j];
        }
    }
    CATransform3D::from_arr(out)
}

pub extern "C" fn ca_transform3d_translate(
    t: CATransform3D,
    tx: f64,
    ty: f64,
    tz: f64,
) -> CATransform3D {
    let mut tr = CATransform3D::IDENTITY;
    tr.m41 = tx;
    tr.m42 = ty;
    tr.m43 = tz;
    ca_transform3d_concat(tr, t)
}

pub extern "C" fn ca_transform3d_scale(
    t: CATransform3D,
    sx: f64,
    sy: f64,
    sz: f64,
) -> CATransform3D {
    let mut sc = CATransform3D::IDENTITY;
    sc.m11 = sx;
    sc.m22 = sy;
    sc.m33 = sz;
    ca_transform3d_concat(sc, t)
}

pub extern "C" fn ca_transform3d_rotate(
    t: CATransform3D,
    angle: f64,
    x: f64,
    y: f64,
    z: f64,
) -> CATransform3D {
    let len = (x * x + y * y + z * z).sqrt();
    if len < 1e-12 {
        return t;
    }
    let (ux, uy, uz) = (x / len, y / len, z / len);
    let c = angle.cos();
    let s = angle.sin();
    let omc = 1.0 - c;
    let rot = CATransform3D {
        m11: c + ux * ux * omc,
        m12: ux * uy * omc + uz * s,
        m13: ux * uz * omc - uy * s,
        m14: 0.0,
        m21: uy * ux * omc - uz * s,
        m22: c + uy * uy * omc,
        m23: uy * uz * omc + ux * s,
        m24: 0.0,
        m31: uz * ux * omc + uy * s,
        m32: uz * uy * omc - ux * s,
        m33: c + uz * uz * omc,
        m34: 0.0,
        m41: 0.0,
        m42: 0.0,
        m43: 0.0,
        m44: 1.0,
    };
    ca_transform3d_concat(rot, t)
}

#[repr(C, align(16))]
struct AlignedMatrix4([f32; 16]);

#[repr(C, align(16))]
struct AlignedQuat([f32; 4]);

static GLK_MATRIX4_IDENTITY: AlignedMatrix4 = AlignedMatrix4([
    1.0, 0.0, 0.0, 0.0,
    0.0, 1.0, 0.0, 0.0,
    0.0, 0.0, 1.0, 0.0,
    0.0, 0.0, 0.0, 1.0,
]);
static GLK_QUATERNION_IDENTITY: AlignedQuat = AlignedQuat([0.0, 0.0, 0.0, 1.0]);

#[repr(C)]
#[derive(Clone, Copy)]
pub struct GLKQuaternion {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}

pub extern "C" fn glk_quaternion_slerp(
    q0: GLKQuaternion,
    mut q1: GLKQuaternion,
    t: f32,
) -> GLKQuaternion {
    let mut dot = q0.x * q1.x + q0.y * q1.y + q0.z * q1.z + q0.w * q1.w;
    if dot < 0.0 {
        dot = -dot;
        q1.x = -q1.x;
        q1.y = -q1.y;
        q1.z = -q1.z;
        q1.w = -q1.w;
    }
    if dot > 0.9995 {
        let x = q0.x + t * (q1.x - q0.x);
        let y = q0.y + t * (q1.y - q0.y);
        let z = q0.z + t * (q1.z - q0.z);
        let w = q0.w + t * (q1.w - q0.w);
        let inv = 1.0 / (x * x + y * y + z * z + w * w).sqrt().max(1e-12);
        return GLKQuaternion { x: x * inv, y: y * inv, z: z * inv, w: w * inv };
    }
    let theta0 = dot.clamp(-1.0, 1.0).acos();
    let theta = theta0 * t;
    let sin_t0 = theta0.sin();
    let s0 = (theta0 - theta).sin() / sin_t0;
    let s1 = theta.sin() / sin_t0;
    GLKQuaternion {
        x: s0 * q0.x + s1 * q1.x,
        y: s0 * q0.y + s1 * q1.y,
        z: s0 * q0.z + s1 * q1.z,
        w: s0 * q0.w + s1 * q1.w,
    }
}

pub extern "C" fn cg_rect_is_empty(rect: CGRect) -> u8 {
    u8::from(rect.size.width <= 0.0 || rect.size.height <= 0.0)
}

pub extern "C" fn cg_rect_contains_point(rect: CGRect, pt: CGPoint) -> u8 {
    if cg_rect_is_empty(rect) != 0 {
        return 0;
    }
    u8::from(
        pt.x >= rect.origin.x
            && pt.x < rect.origin.x + rect.size.width
            && pt.y >= rect.origin.y
            && pt.y < rect.origin.y + rect.size.height,
    )
}

pub extern "C" fn cg_rect_integral(rect: CGRect) -> CGRect {
    if cg_rect_is_empty(rect) != 0 {
        return CG_RECT_NULL;
    }
    let min_x = rect.origin.x.floor();
    let min_y = rect.origin.y.floor();
    let max_x = (rect.origin.x + rect.size.width).ceil();
    let max_y = (rect.origin.y + rect.size.height).ceil();
    CGRect {
        origin: CGPoint { x: min_x, y: min_y },
        size: CGSize { width: max_x - min_x, height: max_y - min_y },
    }
}

pub extern "C" fn cg_rect_intersection(a: CGRect, b: CGRect) -> CGRect {
    if cg_rect_is_empty(a) != 0 || cg_rect_is_empty(b) != 0 {
        return CG_RECT_NULL;
    }
    let min_x = a.origin.x.max(b.origin.x);
    let min_y = a.origin.y.max(b.origin.y);
    let max_x = (a.origin.x + a.size.width).min(b.origin.x + b.size.width);
    let max_y = (a.origin.y + a.size.height).min(b.origin.y + b.size.height);
    if max_x <= min_x || max_y <= min_y {
        CG_RECT_NULL
    } else {
        CGRect {
            origin: CGPoint { x: min_x, y: min_y },
            size: CGSize { width: max_x - min_x, height: max_y - min_y },
        }
    }
}

pub extern "C" fn cg_rect_intersects_rect(a: CGRect, b: CGRect) -> u8 {
    u8::from(cg_rect_is_empty(cg_rect_intersection(a, b)) == 0)
}

pub extern "C" fn cg_rect_union(a: CGRect, b: CGRect) -> CGRect {
    if cg_rect_is_empty(a) != 0 {
        return b;
    }
    if cg_rect_is_empty(b) != 0 {
        return a;
    }
    let min_x = a.origin.x.min(b.origin.x);
    let min_y = a.origin.y.min(b.origin.y);
    let max_x = (a.origin.x + a.size.width).max(b.origin.x + b.size.width);
    let max_y = (a.origin.y + a.size.height).max(b.origin.y + b.size.height);
    CGRect {
        origin: CGPoint { x: min_x, y: min_y },
        size: CGSize { width: max_x - min_x, height: max_y - min_y },
    }
}

pub extern "C" fn cg_context_get_clip_bounding_box(ctx: *const c_void) -> CGRect {
    if ctx.is_null() {
        return CGRect {
            origin: CGPoint { x: 0.0, y: 0.0 },
            size: CGSize { width: 1024.0, height: 768.0 },
        };
    }
    let (w, h) = (
        cg_bitmap_context_get_width(ctx) as f64,
        cg_bitmap_context_get_height(ctx) as f64,
    );
    CGRect {
        origin: CGPoint { x: 0.0, y: 0.0 },
        size: CGSize {
            width: if w > 0.0 { w } else { 1024.0 },
            height: if h > 0.0 { h } else { 768.0 },
        },
    }
}

pub extern "C" fn cg_return_zero_usize() -> usize {
    0
}

pub extern "C" fn cg_warp_mouse_cursor_position(_pt: CGPoint) -> c_int {
    0
}

/// Draw UTF-8 text into a `CGBitmapContext` at user-space `(x, y)` using its active CTM.
pub fn cg_context_draw_text(
    ctx: *mut c_void,
    x: f64,
    y: f64,
    font_size: f64,
    rgba: [f64; 4],
    text: &str,
) {
    let Some(c) = (unsafe { as_bitmap_ctx(ctx) }) else {
        return;
    };
    if c.data_ptr.is_null() || text.is_empty() || c.width == 0 || c.height == 0 {
        return;
    }
    let pt = CGPoint {
        x: c.ctm.a * x + c.ctm.c * y + c.ctm.tx,
        y: c.ctm.b * x + c.ctm.d * y + c.ctm.ty,
    };
    let px = pt.x.round() as i32;
    let baseline_y = (c.height as f64 - pt.y).round() as i32;
    let bgra = [
        (rgba[2].clamp(0.0, 1.0) * 255.0).round() as u8,
        (rgba[1].clamp(0.0, 1.0) * 255.0).round() as u8,
        (rgba[0].clamp(0.0, 1.0) * 255.0).round() as u8,
        (rgba[3].clamp(0.0, 1.0) * 255.0).round() as u8,
    ];
    let buf = unsafe { core::slice::from_raw_parts_mut(c.data_ptr, c.bytes_per_row * c.height) };
    crate::coretext::draw_text_bgra(
        buf,
        c.width,
        c.height,
        px,
        baseline_y,
        font_size.clamp(8.0, 72.0),
        bgra,
        text,
    );
}

#[repr(C)]
struct PngImage {
    opaque: *mut c_void,
    version: u32,
    width: u32,
    height: u32,
    format: u32,
    flags: u32,
    colormap_entries: u32,
    warning_or_error: u32,
    message: [u8; 64],
}

type PngBeginReadMemFn = unsafe extern "C" fn(*mut PngImage, *const c_void, usize) -> c_int;
type PngFinishReadFn = unsafe extern "C" fn(*mut PngImage, *const c_void, *mut c_void, i32, *mut c_void) -> c_int;
type PngFreeFn = unsafe extern "C" fn(*mut PngImage);

struct LibPngFns {
    begin_read_mem: PngBeginReadMemFn,
    finish_read: PngFinishReadFn,
    free: PngFreeFn,
}

fn load_libpng() -> Option<&'static LibPngFns> {
    static LIBPNG: std::sync::OnceLock<Option<LibPngFns>> = std::sync::OnceLock::new();
    LIBPNG
        .get_or_init(|| unsafe {
            unsafe extern "C" {
                fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
                fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
            }
            let h = dlopen(c"libpng16.so.16".as_ptr(), 1);
            let h = if h.is_null() {
                dlopen(c"libpng16.so".as_ptr(), 1)
            } else {
                h
            };
            if h.is_null() {
                return None;
            }
            let s1 = dlsym(h, c"png_image_begin_read_from_memory".as_ptr());
            let s2 = dlsym(h, c"png_image_finish_read".as_ptr());
            let s3 = dlsym(h, c"png_image_free".as_ptr());
            if s1.is_null() || s2.is_null() || s3.is_null() {
                return None;
            }
            Some(LibPngFns {
                begin_read_mem: core::mem::transmute(s1),
                finish_read: core::mem::transmute(s2),
                free: core::mem::transmute(s3),
            })
        })
        .as_ref()
}

/// Create a `CGImageRef` directly from decoded BGRA8888 pixel bytes.
pub fn cg_image_create_from_bgra(width: u32, height: u32, bgra: &[u8]) -> *mut c_void {
    if width == 0 || height == 0 || bgra.len() < (width as usize) * (height as usize) * 4 {
        return core::ptr::null_mut();
    }
    let prov = cg_data_provider_create_with_data(
        core::ptr::null_mut(),
        bgra.as_ptr(),
        bgra.len(),
        core::ptr::null(),
    );
    let img = cg_image_create(
        width as usize,
        height as usize,
        8,
        32,
        (width as usize) * 4,
        core::ptr::null(),
        0x2002, // kCGBitmapByteOrder32Little | kCGImageAlphaPremultipliedFirst (BGRA)
        prov,
        core::ptr::null(),
        true,
        0,
    );
    cg_data_provider_release(prov);
    img
}

/// Decode a PNG image from memory into `(width, height, bgra_pixels)` using host `libpng16`.
pub fn decode_png_bgra(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    if bytes.len() < 8 || &bytes[0..8] != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    let fns = load_libpng()?;
    let mut img = PngImage {
        opaque: core::ptr::null_mut(),
        version: 1, // PNG_IMAGE_VERSION
        width: 0,
        height: 0,
        format: 0,
        flags: 0,
        colormap_entries: 0,
        warning_or_error: 0,
        message: [0u8; 64],
    };
    let ok = unsafe { (fns.begin_read_mem)(&raw mut img, bytes.as_ptr() as *const c_void, bytes.len()) };
    if ok == 0 || img.width == 0 || img.height == 0 || img.width > 4096 || img.height > 4096 {
        unsafe { (fns.free)(&raw mut img) };
        return None;
    }
    img.format = 19; // PNG_FORMAT_BGRA
    let mut out = vec![0u8; (img.width as usize) * (img.height as usize) * 4];
    let ok2 = unsafe {
        (fns.finish_read)(
            &raw mut img,
            core::ptr::null(),
            out.as_mut_ptr() as *mut c_void,
            0,
            core::ptr::null_mut(),
        )
    };
    if ok2 == 0 {
        unsafe { (fns.free)(&raw mut img) };
        return None;
    }
    Some((img.width, img.height, out))
}

/// Extract and decode the largest embedded PNG chunk from a macOS `.icns` file into BGRA pixels.
pub fn decode_icns_bgra(data: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    if data.len() < 16 || &data[0..4] != b"icns" {
        return None;
    }
    let mut off = 8usize;
    let mut best_png: Option<&[u8]> = None;
    while off + 8 <= data.len() {
        let sz = u32::from_be_bytes([data[off + 4], data[off + 5], data[off + 6], data[off + 7]])
            as usize;
        if sz < 8 || off + sz > data.len() {
            break;
        }
        let payload = &data[off + 8..off + sz];
        if payload.len() >= 8 && &payload[0..8] == b"\x89PNG\r\n\x1a\n" {
            if best_png.map_or(true, |b| payload.len() > b.len()) {
                best_png = Some(payload);
            }
        }
        off += sz;
    }
    decode_png_bgra(best_png?)
}

/// Bilinear-scaled alpha-blended BGRA blit into a destination BGRA framebuffer.
#[allow(clippy::too_many_arguments)]
pub fn blit_bgra_scaled_alpha(
    dst: &mut [u8],
    dst_w: usize,
    dst_h: usize,
    dx: i32,
    dy: i32,
    dw: i32,
    dh: i32,
    src: &[u8],
    src_w: u32,
    src_h: u32,
) {
    if dw <= 0 || dh <= 0 || src_w == 0 || src_h == 0 || src.len() < (src_w as usize) * (src_h as usize) * 4 {
        return;
    }
    let x0 = dx.max(0);
    let y0 = dy.max(0);
    let x1 = (dx + dw).min(dst_w as i32);
    let y1 = (dy + dh).min(dst_h as i32);
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let sw = src_w as f64;
    let sh = src_h as f64;
    for y in y0..y1 {
        let sy = (((y - dy) as f64 + 0.5) * sh / (dh as f64) - 0.5).clamp(0.0, sh - 1.0);
        let sy0 = sy.floor() as usize;
        let sy1 = (sy0 + 1).min(src_h as usize - 1);
        let fy = sy - (sy0 as f64);
        for x in x0..x1 {
            let sx = (((x - dx) as f64 + 0.5) * sw / (dw as f64) - 0.5).clamp(0.0, sw - 1.0);
            let sx0 = sx.floor() as usize;
            let sx1 = (sx0 + 1).min(src_w as usize - 1);
            let fx = sx - (sx0 as f64);
            let sample = |ix: usize, iy: usize| -> [f64; 4] {
                let i = (iy * (src_w as usize) + ix) * 4;
                [src[i] as f64, src[i + 1] as f64, src[i + 2] as f64, src[i + 3] as f64]
            };
            let c00 = sample(sx0, sy0);
            let c10 = sample(sx1, sy0);
            let c01 = sample(sx0, sy1);
            let c11 = sample(sx1, sy1);
            let w00 = (1.0 - fx) * (1.0 - fy);
            let w10 = fx * (1.0 - fy);
            let w01 = (1.0 - fx) * fy;
            let w11 = fx * fy;
            let sb = c00[0] * w00 + c10[0] * w10 + c01[0] * w01 + c11[0] * w11;
            let sg = c00[1] * w00 + c10[1] * w10 + c01[1] * w01 + c11[1] * w11;
            let sr = c00[2] * w00 + c10[2] * w10 + c01[2] * w01 + c11[2] * w11;
            let sa = (c00[3] * w00 + c10[3] * w10 + c01[3] * w01 + c11[3] * w11) / 255.0;
            if sa <= 0.002 {
                continue;
            }
            let di = ((y as usize) * dst_w + (x as usize)) * 4;
            let inv = 1.0 - sa;
            dst[di] = (sb * sa + (dst[di] as f64) * inv).clamp(0.0, 255.0) as u8;
            dst[di + 1] = (sg * sa + (dst[di + 1] as f64) * inv).clamp(0.0, 255.0) as u8;
            dst[di + 2] = (sr * sa + (dst[di + 2] as f64) * inv).clamp(0.0, 255.0) as u8;
            dst[di + 3] = 255;
        }
    }
}

#[cfg(test)]
mod tests {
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
}
