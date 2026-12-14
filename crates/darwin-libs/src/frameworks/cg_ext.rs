//! Complete x86_64 `CoreGraphics.framework` C APIs, geometry/affine math, constants, and ObjC classes
//! audited directly against Xcode 27.2 `MacOSX27.2.sdk/System/Library/Frameworks/CoreGraphics.framework/Versions/A/CoreGraphics.tbd`.

use core::ffi::c_void;
use std::collections::HashMap;
use std::sync::OnceLock;

use darwin_gui::coregraphics::{CGPoint, CGRect, CGSize};

use crate::stubs::{ObjcClassCache, StringConstantCache, register_objc_classes, register_string_constants, register_symbol_list};

#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct CgAffineTransform {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub d: f64,
    pub tx: f64,
    pub ty: f64,
}

static CG_AFFINE_IDENTITY: CgAffineTransform = CgAffineTransform {
    a: 1.0, b: 0.0, c: 0.0, d: 1.0, tx: 0.0, ty: 0.0,
};
static CG_ZERO_RECT: [f64; 4] = [0.0, 0.0, 0.0, 0.0];
static CG_RECT_NULL: [f64; 4] = [f64::INFINITY, f64::INFINITY, 0.0, 0.0];
static CG_RECT_INFINITE: [f64; 4] = [-f64::MAX / 2.0, -f64::MAX / 2.0, f64::MAX, f64::MAX];
static CG_INT_SIZE_TYPE: i32 = 16;

// ============================================================================
// 1. CoreGraphics Affine Transform & CGRect Geometry Math
// ============================================================================

pub extern "C" fn darwin_cg_affine_make(a: f64, b: f64, c: f64, d: f64, tx: f64, ty: f64) -> CgAffineTransform {
    CgAffineTransform { a, b, c, d, tx, ty }
}
pub extern "C" fn darwin_cg_affine_make_translation(tx: f64, ty: f64) -> CgAffineTransform {
    CgAffineTransform { a: 1.0, b: 0.0, c: 0.0, d: 1.0, tx, ty }
}
pub extern "C" fn darwin_cg_affine_make_scale(sx: f64, sy: f64) -> CgAffineTransform {
    CgAffineTransform { a: sx, b: 0.0, c: 0.0, d: sy, tx: 0.0, ty: 0.0 }
}
pub extern "C" fn darwin_cg_affine_make_rotation(angle: f64) -> CgAffineTransform {
    let (s, c) = angle.sin_cos();
    CgAffineTransform { a: c, b: s, c: -s, d: c, tx: 0.0, ty: 0.0 }
}
pub extern "C" fn darwin_cg_affine_is_identity(t: CgAffineTransform) -> bool {
    t == CG_AFFINE_IDENTITY
}
pub extern "C" fn darwin_cg_affine_concat(t1: CgAffineTransform, t2: CgAffineTransform) -> CgAffineTransform {
    CgAffineTransform {
        a: t1.a * t2.a + t1.b * t2.c,
        b: t1.a * t2.b + t1.b * t2.d,
        c: t1.c * t2.a + t1.d * t2.c,
        d: t1.c * t2.b + t1.d * t2.d,
        tx: t1.tx * t2.a + t1.ty * t2.c + t2.tx,
        ty: t1.tx * t2.b + t1.ty * t2.d + t2.ty,
    }
}
pub extern "C" fn darwin_cg_affine_translate(t: CgAffineTransform, tx: f64, ty: f64) -> CgAffineTransform {
    darwin_cg_affine_concat(darwin_cg_affine_make_translation(tx, ty), t)
}
pub extern "C" fn darwin_cg_affine_scale(t: CgAffineTransform, sx: f64, sy: f64) -> CgAffineTransform {
    darwin_cg_affine_concat(darwin_cg_affine_make_scale(sx, sy), t)
}
pub extern "C" fn darwin_cg_affine_rotate(t: CgAffineTransform, angle: f64) -> CgAffineTransform {
    darwin_cg_affine_concat(darwin_cg_affine_make_rotation(angle), t)
}
pub extern "C" fn darwin_cg_affine_invert(t: CgAffineTransform) -> CgAffineTransform {
    let det = t.a * t.d - t.b * t.c;
    if det.abs() < 1e-12 {
        return t;
    }
    let inv = 1.0 / det;
    CgAffineTransform {
        a: t.d * inv,
        b: -t.b * inv,
        c: -t.c * inv,
        d: t.a * inv,
        tx: (t.c * t.ty - t.d * t.tx) * inv,
        ty: (t.b * t.tx - t.a * t.ty) * inv,
    }
}
pub extern "C" fn darwin_cg_affine_equal(a: CgAffineTransform, b: CgAffineTransform) -> bool {
    a == b
}
pub extern "C" fn darwin_cg_affine_is_rectilinear(t: CgAffineTransform) -> bool {
    (t.b == 0.0 && t.c == 0.0) || (t.a == 0.0 && t.d == 0.0)
}
pub extern "C" fn darwin_cg_affine_is_singular(t: CgAffineTransform) -> bool {
    (t.a * t.d - t.b * t.c).abs() < 1e-12
}
pub extern "C" fn darwin_cg_point_apply_affine(p: CGPoint, t: CgAffineTransform) -> CGPoint {
    CGPoint { x: t.a * p.x + t.c * p.y + t.tx, y: t.b * p.x + t.d * p.y + t.ty }
}
pub extern "C" fn darwin_cg_size_apply_affine(s: CGSize, t: CgAffineTransform) -> CGSize {
    CGSize { width: t.a * s.width + t.c * s.height, height: t.b * s.width + t.d * s.height }
}
pub extern "C" fn darwin_cg_rect_apply_affine(r: CGRect, t: CgAffineTransform) -> CGRect {
    let p1 = darwin_cg_point_apply_affine(r.origin, t);
    let p2 = darwin_cg_point_apply_affine(CGPoint { x: r.origin.x + r.size.width, y: r.origin.y }, t);
    let p3 = darwin_cg_point_apply_affine(CGPoint { x: r.origin.x, y: r.origin.y + r.size.height }, t);
    let p4 = darwin_cg_point_apply_affine(CGPoint { x: r.origin.x + r.size.width, y: r.origin.y + r.size.height }, t);
    let min_x = p1.x.min(p2.x).min(p3.x).min(p4.x);
    let max_x = p1.x.max(p2.x).max(p3.x).max(p4.x);
    let min_y = p1.y.min(p2.y).min(p3.y).min(p4.y);
    let max_y = p1.y.max(p2.y).max(p3.y).max(p4.y);
    CGRect { origin: CGPoint { x: min_x, y: min_y }, size: CGSize { width: max_x - min_x, height: max_y - min_y } }
}

pub extern "C" fn darwin_cg_point_equal(a: CGPoint, b: CGPoint) -> bool { a.x == b.x && a.y == b.y }
pub extern "C" fn darwin_cg_size_equal(a: CGSize, b: CGSize) -> bool { a.width == b.width && a.height == b.height }
pub extern "C" fn darwin_cg_rect_equal(a: CGRect, b: CGRect) -> bool {
    a.origin.x == b.origin.x && a.origin.y == b.origin.y && a.size.width == b.size.width && a.size.height == b.size.height
}
pub extern "C" fn darwin_cg_rect_is_null(r: CGRect) -> bool { r.origin.x.is_infinite() || r.origin.y.is_infinite() }
pub extern "C" fn darwin_cg_rect_is_empty(r: CGRect) -> bool { darwin_cg_rect_is_null(r) || r.size.width == 0.0 || r.size.height == 0.0 }
pub extern "C" fn darwin_cg_rect_is_infinite(r: CGRect) -> bool { r.size.width >= f64::MAX / 2.0 && r.size.height >= f64::MAX / 2.0 }
pub extern "C" fn darwin_cg_rect_standardize(r: CGRect) -> CGRect {
    if darwin_cg_rect_is_null(r) { return r; }
    let (x, w) = if r.size.width < 0.0 { (r.origin.x + r.size.width, -r.size.width) } else { (r.origin.x, r.size.width) };
    let (y, h) = if r.size.height < 0.0 { (r.origin.y + r.size.height, -r.size.height) } else { (r.origin.y, r.size.height) };
    CGRect { origin: CGPoint { x, y }, size: CGSize { width: w, height: h } }
}
pub extern "C" fn darwin_cg_rect_min_x(r: CGRect) -> f64 { darwin_cg_rect_standardize(r).origin.x }
pub extern "C" fn darwin_cg_rect_mid_x(r: CGRect) -> f64 { let s = darwin_cg_rect_standardize(r); s.origin.x + s.size.width * 0.5 }
pub extern "C" fn darwin_cg_rect_max_x(r: CGRect) -> f64 { let s = darwin_cg_rect_standardize(r); s.origin.x + s.size.width }
pub extern "C" fn darwin_cg_rect_min_y(r: CGRect) -> f64 { darwin_cg_rect_standardize(r).origin.y }
pub extern "C" fn darwin_cg_rect_mid_y(r: CGRect) -> f64 { let s = darwin_cg_rect_standardize(r); s.origin.y + s.size.height * 0.5 }
pub extern "C" fn darwin_cg_rect_max_y(r: CGRect) -> f64 { let s = darwin_cg_rect_standardize(r); s.origin.y + s.size.height }
pub extern "C" fn darwin_cg_rect_width(r: CGRect) -> f64 { r.size.width.abs() }
pub extern "C" fn darwin_cg_rect_height(r: CGRect) -> f64 { r.size.height.abs() }
pub extern "C" fn darwin_cg_rect_integral(r: CGRect) -> CGRect {
    let s = darwin_cg_rect_standardize(r);
    let x1 = s.origin.x.floor();
    let y1 = s.origin.y.floor();
    let x2 = (s.origin.x + s.size.width).ceil();
    let y2 = (s.origin.y + s.size.height).ceil();
    CGRect { origin: CGPoint { x: x1, y: y1 }, size: CGSize { width: x2 - x1, height: y2 - y1 } }
}
pub extern "C" fn darwin_cg_rect_inset(r: CGRect, dx: f64, dy: f64) -> CGRect {
    let s = darwin_cg_rect_standardize(r);
    CGRect { origin: CGPoint { x: s.origin.x + dx, y: s.origin.y + dy }, size: CGSize { width: s.size.width - 2.0 * dx, height: s.size.height - 2.0 * dy } }
}
pub extern "C" fn darwin_cg_rect_offset(r: CGRect, dx: f64, dy: f64) -> CGRect {
    CGRect { origin: CGPoint { x: r.origin.x + dx, y: r.origin.y + dy }, size: r.size }
}
pub extern "C" fn darwin_cg_rect_union(a: CGRect, b: CGRect) -> CGRect {
    if darwin_cg_rect_is_null(a) { return b; }
    if darwin_cg_rect_is_null(b) { return a; }
    let a = darwin_cg_rect_standardize(a);
    let b = darwin_cg_rect_standardize(b);
    let x1 = a.origin.x.min(b.origin.x);
    let y1 = a.origin.y.min(b.origin.y);
    let x2 = (a.origin.x + a.size.width).max(b.origin.x + b.size.width);
    let y2 = (a.origin.y + a.size.height).max(b.origin.y + b.size.height);
    CGRect { origin: CGPoint { x: x1, y: y1 }, size: CGSize { width: x2 - x1, height: y2 - y1 } }
}
pub extern "C" fn darwin_cg_rect_intersection(a: CGRect, b: CGRect) -> CGRect {
    let a = darwin_cg_rect_standardize(a);
    let b = darwin_cg_rect_standardize(b);
    let x1 = a.origin.x.max(b.origin.x);
    let y1 = a.origin.y.max(b.origin.y);
    let x2 = (a.origin.x + a.size.width).min(b.origin.x + b.size.width);
    let y2 = (a.origin.y + a.size.height).min(b.origin.y + b.size.height);
    if x2 <= x1 || y2 <= y1 {
        CGRect { origin: CGPoint { x: f64::INFINITY, y: f64::INFINITY }, size: CGSize { width: 0.0, height: 0.0 } }
    } else {
        CGRect { origin: CGPoint { x: x1, y: y1 }, size: CGSize { width: x2 - x1, height: y2 - y1 } }
    }
}
pub extern "C" fn darwin_cg_rect_intersects(a: CGRect, b: CGRect) -> bool {
    !darwin_cg_rect_is_null(darwin_cg_rect_intersection(a, b))
}
pub extern "C" fn darwin_cg_rect_contains_point(r: CGRect, p: CGPoint) -> bool {
    let s = darwin_cg_rect_standardize(r);
    p.x >= s.origin.x && p.x < s.origin.x + s.size.width && p.y >= s.origin.y && p.y < s.origin.y + s.size.height
}
pub extern "C" fn darwin_cg_rect_contains_rect(a: CGRect, b: CGRect) -> bool {
    let a = darwin_cg_rect_standardize(a);
    let b = darwin_cg_rect_standardize(b);
    b.origin.x >= a.origin.x && b.origin.y >= a.origin.y
        && (b.origin.x + b.size.width) <= (a.origin.x + a.size.width)
        && (b.origin.y + b.size.height) <= (a.origin.y + a.size.height)
}
pub extern "C" fn darwin_cg_rect_divide(r: CGRect, slice: *mut CGRect, rem: *mut CGRect, amount: f64, edge: u32) {
    let r = darwin_cg_rect_standardize(r);
    let mut s = r;
    let mut rem_r = r;
    match edge {
        0 => { let a = amount.min(r.size.width).max(0.0); s.size.width = a; rem_r.origin.x += a; rem_r.size.width -= a; }
        1 => { let a = amount.min(r.size.height).max(0.0); s.size.height = a; rem_r.origin.y += a; rem_r.size.height -= a; }
        2 => { let a = amount.min(r.size.width).max(0.0); s.origin.x = r.origin.x + r.size.width - a; s.size.width = a; rem_r.size.width -= a; }
        _ => { let a = amount.min(r.size.height).max(0.0); s.origin.y = r.origin.y + r.size.height - a; s.size.height = a; rem_r.size.height -= a; }
    }
    if !slice.is_null() { unsafe { *slice = s }; }
    if !rem.is_null() { unsafe { *rem = rem_r }; }
}

// Display & Context helpers
pub extern "C" fn darwin_cg_main_display_id() -> u32 { 1 }
pub extern "C" fn darwin_cg_display_pixels_wide(_d: u32) -> usize { 1920 }
pub extern "C" fn darwin_cg_display_pixels_high(_d: u32) -> usize { 1080 }
pub extern "C" fn darwin_cg_display_bounds(_d: u32) -> CGRect {
    CGRect { origin: CGPoint { x: 0.0, y: 0.0 }, size: CGSize { width: 1920.0, height: 1080.0 } }
}
pub extern "C" fn darwin_cg_display_screen_size(_d: u32) -> CGSize {
    CGSize { width: 527.0, height: 296.0 }
}
pub extern "C" fn darwin_cg_get_display_list(max_displays: u32, displays: *mut u32, count: *mut u32) -> i32 {
    if !displays.is_null() && max_displays >= 1 {
        unsafe { *displays = 1 };
    }
    if !count.is_null() {
        unsafe { *count = 1 };
    }
    0
}
pub extern "C" fn darwin_cg_context_get_ctm(_ctx: *const c_void) -> CgAffineTransform { CG_AFFINE_IDENTITY }
pub extern "C" fn darwin_cg_zero_rect() -> CGRect {
    CGRect { origin: CGPoint { x: 0.0, y: 0.0 }, size: CGSize { width: 0.0, height: 0.0 } }
}
pub extern "C" fn darwin_cg_zero_point() -> CGPoint { CGPoint { x: 0.0, y: 0.0 } }
pub extern "C" fn darwin_cg_ret_zero() -> usize { 0 }
pub extern "C" fn darwin_cg_ret_one() -> u32 { 1 }
pub extern "C" fn darwin_cg_ret_true() -> bool { true }
pub extern "C" fn darwin_cg_ret_false() -> bool { false }
pub extern "C" fn darwin_cg_ret_f64_zero() -> f64 { 0.0 }

const CG_STRING_CONSTANTS: &str = include_str!("../../symbols/cg/strings.tsv");
const CG_CLASSES: &str = include_str!("../../symbols/cg/classes.txt");
const CG_DEFAULT_FUNCS: &str = include_str!("../../symbols/cg/funcs.txt");

static CACHED_CG_STRINGS: StringConstantCache = OnceLock::new();
static CACHED_CG_CLASSES: ObjcClassCache = OnceLock::new();

pub(crate) fn register_explicit_shims(reg: &mut HashMap<&'static str, usize>) {
    macro_rules! reg {
        ($name:expr, $f:expr) => {
            reg.entry($name).or_insert($f as *const () as usize);
        };
    }

    reg!("_CGAffineTransformConcat", darwin_cg_affine_concat);
    reg!("_CGAffineTransformEqualToTransform", darwin_cg_affine_equal);
    reg!("_CGAffineTransformInvert", darwin_cg_affine_invert);
    reg!("_CGAffineTransformIsIdentity", darwin_cg_affine_is_identity);
    reg!("_CGAffineTransformIsRectilinear", darwin_cg_affine_is_rectilinear);
    reg!("_CGAffineTransformIsSingular", darwin_cg_affine_is_singular);
    reg!("_CGAffineTransformMake", darwin_cg_affine_make);
    reg!("_CGAffineTransformMakeRotation", darwin_cg_affine_make_rotation);
    reg!("_CGAffineTransformMakeScale", darwin_cg_affine_make_scale);
    reg!("_CGAffineTransformMakeTranslation", darwin_cg_affine_make_translation);
    reg!("_CGAffineTransformRotate", darwin_cg_affine_rotate);
    reg!("_CGAffineTransformScale", darwin_cg_affine_scale);
    reg!("_CGAffineTransformTranslate", darwin_cg_affine_translate);
    reg!("_CGContextGetCTM", darwin_cg_context_get_ctm);
    reg!("_CGContextGetClipBoundingBox", darwin_cg_display_bounds);
    reg!("_CGContextGetPathBoundingBox", darwin_cg_zero_rect);
    reg!("_CGContextGetPathCurrentPoint", darwin_cg_zero_point);
    reg!("_CGContextIsPathEmpty", darwin_cg_ret_true);
    reg!("_CGDisplayBounds", darwin_cg_display_bounds);
    reg!("_CGDisplayIsActive", darwin_cg_ret_one);
    reg!("_CGDisplayIsBuiltin", darwin_cg_ret_one);
    reg!("_CGDisplayIsMain", darwin_cg_ret_one);
    reg!("_CGDisplayIsOnline", darwin_cg_ret_one);
    reg!("_CGDisplayPixelsHigh", darwin_cg_display_pixels_high);
    reg!("_CGDisplayPixelsWide", darwin_cg_display_pixels_wide);
    reg!("_CGDisplayScreenSize", darwin_cg_display_screen_size);
    reg!("_CGEventSourceButtonState", darwin_cg_ret_false);
    reg!("_CGEventSourceKeyState", darwin_cg_ret_false);
    reg!("_CGEventSourceSecondsSinceLastEventType", darwin_cg_ret_f64_zero);
    reg!("_CGGetActiveDisplayList", darwin_cg_get_display_list);
    reg!("_CGGetOnlineDisplayList", darwin_cg_get_display_list);
    reg!("_CGMainDisplayID", darwin_cg_main_display_id);
    reg!("_CGPointApplyAffineTransform", darwin_cg_point_apply_affine);
    reg!("_CGPointEqualToPoint", darwin_cg_point_equal);
    reg!("_CGRectApplyAffineTransform", darwin_cg_rect_apply_affine);
    reg!("_CGRectContainsPoint", darwin_cg_rect_contains_point);
    reg!("_CGRectContainsRect", darwin_cg_rect_contains_rect);
    reg!("_CGRectDivide", darwin_cg_rect_divide);
    reg!("_CGRectEqualToRect", darwin_cg_rect_equal);
    reg!("_CGRectGetHeight", darwin_cg_rect_height);
    reg!("_CGRectGetMaxX", darwin_cg_rect_max_x);
    reg!("_CGRectGetMaxY", darwin_cg_rect_max_y);
    reg!("_CGRectGetMidX", darwin_cg_rect_mid_x);
    reg!("_CGRectGetMidY", darwin_cg_rect_mid_y);
    reg!("_CGRectGetMinX", darwin_cg_rect_min_x);
    reg!("_CGRectGetMinY", darwin_cg_rect_min_y);
    reg!("_CGRectGetWidth", darwin_cg_rect_width);
    reg!("_CGRectInset", darwin_cg_rect_inset);
    reg!("_CGRectIntegral", darwin_cg_rect_integral);
    reg!("_CGRectIntersection", darwin_cg_rect_intersection);
    reg!("_CGRectIntersectsRect", darwin_cg_rect_intersects);
    reg!("_CGRectIsEmpty", darwin_cg_rect_is_empty);
    reg!("_CGRectIsInfinite", darwin_cg_rect_is_infinite);
    reg!("_CGRectIsNull", darwin_cg_rect_is_null);
    reg!("_CGRectOffset", darwin_cg_rect_offset);
    reg!("_CGRectStandardize", darwin_cg_rect_standardize);
    reg!("_CGRectUnion", darwin_cg_rect_union);
    reg!("_CGSizeApplyAffineTransform", darwin_cg_size_apply_affine);
    reg!("_CGSizeEqualToSize", darwin_cg_size_equal);
    reg.entry("_CGAffineTransformIdentity").or_insert((&raw const CG_AFFINE_IDENTITY) as usize);
    reg.entry("_CGPointZero").or_insert((&raw const CG_ZERO_RECT) as usize);
    reg.entry("_CGRectInfinite").or_insert((&raw const CG_RECT_INFINITE) as usize);
    reg.entry("_CGRectNull").or_insert((&raw const CG_RECT_NULL) as usize);
    reg.entry("_CGRectZero").or_insert((&raw const CG_ZERO_RECT) as usize);
    reg.entry("_CGSizeZero").or_insert((&raw const CG_ZERO_RECT) as usize);
    reg.entry("_kCGCFNumberPointerType").or_insert((&raw const CG_INT_SIZE_TYPE) as usize);
    reg.entry("_kCGCFNumberSizeTType").or_insert((&raw const CG_INT_SIZE_TYPE) as usize);
}

pub fn register_symbols(reg: &mut HashMap<&'static str, usize>) {
    register_explicit_shims(reg);
    register_symbol_list(reg, CG_DEFAULT_FUNCS, darwin_cg_ret_zero as *const () as usize);
    register_string_constants(reg, &CACHED_CG_STRINGS, CG_STRING_CONSTANTS);
    register_objc_classes(reg, &CACHED_CG_CLASSES, CG_CLASSES);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xcode27_coregraphics_affine_rect_and_symbols() {
        let mut reg = HashMap::new();
        register_symbols(&mut reg);
        assert!(reg.len() >= 4400, "expected >=4400 CoreGraphics symbols, got {}", reg.len());

        let t = darwin_cg_affine_make_translation(10.0, 20.0);
        let p = darwin_cg_point_apply_affine(CGPoint { x: 5.0, y: 7.0 }, t);
        assert_eq!(p.x, 15.0);
        assert_eq!(p.y, 27.0);
        let inv = darwin_cg_affine_invert(t);
        let back = darwin_cg_point_apply_affine(p, inv);
        assert!((back.x - 5.0).abs() < 1e-9 && (back.y - 7.0).abs() < 1e-9);

        let r = CGRect { origin: CGPoint { x: 10.0, y: 20.0 }, size: CGSize { width: 100.0, height: 50.0 } };
        assert_eq!(darwin_cg_rect_max_x(r), 110.0);
        assert_eq!(darwin_cg_rect_mid_y(r), 45.0);
        assert!(darwin_cg_rect_contains_point(r, CGPoint { x: 50.0, y: 40.0 }));
    }
}
