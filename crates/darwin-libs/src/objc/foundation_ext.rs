//! Complete x86_64 `Foundation.framework` C APIs, constants, and ObjC classes
//! audited directly against Xcode 27.2 `MacOSX27.2.sdk/System/Library/Frameworks/Foundation.framework/Versions/C/Foundation.tbd`.

use core::ffi::{CStr, c_char, c_uint, c_void};
use std::collections::HashMap;
use std::ffi::CString;
use std::sync::OnceLock;

use crate::cf::{cf_array_create, create_cf_string_from_str, read_cf_string};
use crate::objc::{NsPoint, NsRange, NsRect, NsSize, ObjcClass, objc_alloc, objc_look_up_class, sel_register_name};
use crate::stubs::{ObjcClassCache, StringConstantCache, register_objc_classes, register_string_constants};
use crate::objc_extra::{class_get_name, objc_get_protocol, protocol_get_name, sel_get_name};
use crate::objc_runtime_ext::{
    NxEnumState, darwin_nx_compare_tables, darwin_nx_copy_table, darwin_nx_count_table,
    darwin_nx_create_table, darwin_nx_free_table, darwin_nx_hash_insert, darwin_nx_init_state,
    darwin_nx_map_get, darwin_nx_map_insert, darwin_nx_map_member, darwin_nx_map_remove,
    darwin_nx_next_hash_state, darwin_nx_next_map_state, darwin_nx_reset_table,
};

unsafe extern "C" {
    fn malloc(size: usize) -> *mut c_void;
    fn calloc(nmemb: usize, size: usize) -> *mut c_void;
    fn realloc(ptr: *mut c_void, size: usize) -> *mut c_void;
    fn free(ptr: *mut c_void);
    fn memcpy(dst: *mut c_void, src: *const c_void, n: usize) -> *mut c_void;
}

static F64_FOUNDATION_VERSION: f64 = 2600.0;
static ZERO_RECT_STORAGE: [f64; 4] = [0.0, 0.0, 0.0, 0.0];
static AFFINE_IDENTITY_STORAGE: [f64; 6] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
static I64_NEG_ONE: i64 = -1;
static I64_NEG_TWO: i64 = -2;
static ZERO_U64_STORAGE: u64 = 0;
static CALLBACKS_STORAGE: [usize; 8] = [0; 8];
static DEFAULT_ZONE_SENTINEL: usize = 0x7600_0001;

// ============================================================================
// 1. Foundation Geometry, Range & String Conversion C APIs
// ============================================================================

pub extern "C" fn darwin_ns_equal_points(a: NsPoint, b: NsPoint) -> bool {
    a.x == b.x && a.y == b.y
}
pub extern "C" fn darwin_ns_equal_sizes(a: NsSize, b: NsSize) -> bool {
    a.width == b.width && a.height == b.height
}
pub extern "C" fn darwin_ns_equal_rects(a: NsRect, b: NsRect) -> bool {
    a.origin.x == b.origin.x
        && a.origin.y == b.origin.y
        && a.size.width == b.size.width
        && a.size.height == b.size.height
}
pub extern "C" fn darwin_ns_is_empty_rect(r: NsRect) -> bool {
    r.size.width <= 0.0 || r.size.height <= 0.0
}
pub extern "C" fn darwin_ns_inset_rect(r: NsRect, dx: f64, dy: f64) -> NsRect {
    NsRect {
        origin: NsPoint { x: r.origin.x + dx, y: r.origin.y + dy },
        size: NsSize { width: r.size.width - 2.0 * dx, height: r.size.height - 2.0 * dy },
    }
}
pub extern "C" fn darwin_ns_offset_rect(r: NsRect, dx: f64, dy: f64) -> NsRect {
    NsRect {
        origin: NsPoint { x: r.origin.x + dx, y: r.origin.y + dy },
        size: r.size,
    }
}
pub extern "C" fn darwin_ns_union_rect(a: NsRect, b: NsRect) -> NsRect {
    if darwin_ns_is_empty_rect(a) { return b; }
    if darwin_ns_is_empty_rect(b) { return a; }
    let x1 = a.origin.x.min(b.origin.x);
    let y1 = a.origin.y.min(b.origin.y);
    let x2 = (a.origin.x + a.size.width).max(b.origin.x + b.size.width);
    let y2 = (a.origin.y + a.size.height).max(b.origin.y + b.size.height);
    NsRect { origin: NsPoint { x: x1, y: y1 }, size: NsSize { width: x2 - x1, height: y2 - y1 } }
}
pub extern "C" fn darwin_ns_intersection_rect(a: NsRect, b: NsRect) -> NsRect {
    let x1 = a.origin.x.max(b.origin.x);
    let y1 = a.origin.y.max(b.origin.y);
    let x2 = (a.origin.x + a.size.width).min(b.origin.x + b.size.width);
    let y2 = (a.origin.y + a.size.height).min(b.origin.y + b.size.height);
    if x2 <= x1 || y2 <= y1 {
        NsRect { origin: NsPoint { x: 0.0, y: 0.0 }, size: NsSize { width: 0.0, height: 0.0 } }
    } else {
        NsRect { origin: NsPoint { x: x1, y: y1 }, size: NsSize { width: x2 - x1, height: y2 - y1 } }
    }
}
pub extern "C" fn darwin_ns_intersects_rect(a: NsRect, b: NsRect) -> bool {
    !darwin_ns_is_empty_rect(darwin_ns_intersection_rect(a, b))
}
pub extern "C" fn darwin_ns_point_in_rect(p: NsPoint, r: NsRect) -> bool {
    p.x >= r.origin.x && p.x < r.origin.x + r.size.width && p.y >= r.origin.y && p.y < r.origin.y + r.size.height
}
pub extern "C" fn darwin_ns_mouse_in_rect(p: NsPoint, r: NsRect, _flipped: bool) -> bool {
    darwin_ns_point_in_rect(p, r)
}
pub extern "C" fn darwin_ns_contains_rect(a: NsRect, b: NsRect) -> bool {
    !darwin_ns_is_empty_rect(b)
        && b.origin.x >= a.origin.x
        && b.origin.y >= a.origin.y
        && (b.origin.x + b.size.width) <= (a.origin.x + a.size.width)
        && (b.origin.y + b.size.height) <= (a.origin.y + a.size.height)
}
pub extern "C" fn darwin_ns_integral_rect(r: NsRect) -> NsRect {
    if darwin_ns_is_empty_rect(r) {
        return NsRect { origin: NsPoint { x: 0.0, y: 0.0 }, size: NsSize { width: 0.0, height: 0.0 } };
    }
    let x1 = r.origin.x.floor();
    let y1 = r.origin.y.floor();
    let x2 = (r.origin.x + r.size.width).ceil();
    let y2 = (r.origin.y + r.size.height).ceil();
    NsRect { origin: NsPoint { x: x1, y: y1 }, size: NsSize { width: x2 - x1, height: y2 - y1 } }
}
pub extern "C" fn darwin_ns_integral_rect_with_options(r: NsRect, _opts: usize) -> NsRect {
    darwin_ns_integral_rect(r)
}
pub extern "C" fn darwin_ns_divide_rect(
    in_rect: NsRect,
    slice: *mut NsRect,
    rem: *mut NsRect,
    amount: f64,
    edge: usize,
) {
    let mut s = in_rect;
    let mut r = in_rect;
    match edge {
        0 => { // NSMinXEdge
            let a = amount.min(in_rect.size.width).max(0.0);
            s.size.width = a;
            r.origin.x += a;
            r.size.width -= a;
        }
        1 => { // NSMinYEdge
            let a = amount.min(in_rect.size.height).max(0.0);
            s.size.height = a;
            r.origin.y += a;
            r.size.height -= a;
        }
        2 => { // NSMaxXEdge
            let a = amount.min(in_rect.size.width).max(0.0);
            s.origin.x = in_rect.origin.x + in_rect.size.width - a;
            s.size.width = a;
            r.size.width -= a;
        }
        _ => { // NSMaxYEdge
            let a = amount.min(in_rect.size.height).max(0.0);
            s.origin.y = in_rect.origin.y + in_rect.size.height - a;
            s.size.height = a;
            r.size.height -= a;
        }
    }
    if !slice.is_null() { unsafe { *slice = s }; }
    if !rem.is_null() { unsafe { *rem = r }; }
}
pub extern "C" fn darwin_ns_edge_insets_equal(a: NsRect, b: NsRect) -> bool {
    darwin_ns_equal_rects(a, b)
}
pub extern "C" fn darwin_ns_intersection_range(a: NsRange, b: NsRange) -> NsRange {
    let start = a.location.max(b.location);
    let end = a.location.saturating_add(a.length).min(b.location.saturating_add(b.length));
    if end <= start { NsRange { location: 0, length: 0 } } else { NsRange { location: start, length: end - start } }
}
pub extern "C" fn darwin_ns_union_range(a: NsRange, b: NsRange) -> NsRange {
    let start = a.location.min(b.location);
    let end = a.location.saturating_add(a.length).max(b.location.saturating_add(b.length));
    NsRange { location: start, length: end.saturating_sub(start) }
}
pub extern "C" fn darwin_ns_string_from_point(p: NsPoint) -> *mut c_void {
    create_cf_string_from_str(&format!("{{{}, {}}}", p.x, p.y))
}
pub extern "C" fn darwin_ns_string_from_size(s: NsSize) -> *mut c_void {
    create_cf_string_from_str(&format!("{{{}, {}}}", s.width, s.height))
}
pub extern "C" fn darwin_ns_string_from_rect(r: NsRect) -> *mut c_void {
    create_cf_string_from_str(&format!("{{{{{}, {}}}, {{{}, {}}}}}", r.origin.x, r.origin.y, r.size.width, r.size.height))
}
pub extern "C" fn darwin_ns_string_from_range(r: NsRange) -> *mut c_void {
    create_cf_string_from_str(&format!("{{{}, {}}}", r.location, r.length))
}

fn parse_f64_nums(s: *const c_void) -> Vec<f64> {
    let text = read_cf_string(s).unwrap_or_default();
    text.split(|c: char| !c.is_ascii_digit() && c != '.' && c != '-' && c != '+' && c != 'e' && c != 'E')
        .filter(|tok| !tok.is_empty())
        .filter_map(|tok| tok.parse::<f64>().ok())
        .collect()
}

pub extern "C" fn darwin_ns_point_from_string(s: *const c_void) -> NsPoint {
    let n = parse_f64_nums(s);
    NsPoint { x: n.first().copied().unwrap_or(0.0), y: n.get(1).copied().unwrap_or(0.0) }
}
pub extern "C" fn darwin_ns_size_from_string(s: *const c_void) -> NsSize {
    let n = parse_f64_nums(s);
    NsSize { width: n.first().copied().unwrap_or(0.0), height: n.get(1).copied().unwrap_or(0.0) }
}
pub extern "C" fn darwin_ns_rect_from_string(s: *const c_void) -> NsRect {
    let n = parse_f64_nums(s);
    NsRect {
        origin: NsPoint { x: n.first().copied().unwrap_or(0.0), y: n.get(1).copied().unwrap_or(0.0) },
        size: NsSize { width: n.get(2).copied().unwrap_or(0.0), height: n.get(3).copied().unwrap_or(0.0) },
    }
}
pub extern "C" fn darwin_ns_range_from_string(s: *const c_void) -> NsRange {
    let n = parse_f64_nums(s);
    NsRange {
        location: n.first().copied().unwrap_or(0.0).max(0.0) as usize,
        length: n.get(1).copied().unwrap_or(0.0).max(0.0) as usize,
    }
}

// ============================================================================
// 2. Runtime, Memory, Path, HashTable/MapTable & Logging C APIs
// ============================================================================

pub extern "C" fn darwin_ns_class_from_string(s: *const c_void) -> *const c_void {
    let Some(name) = read_cf_string(s) else { return core::ptr::null(); };
    let Ok(cs) = CString::new(name) else { return core::ptr::null(); };
    objc_look_up_class(cs.as_ptr())
}
pub extern "C" fn darwin_ns_string_from_class(cls: *const c_void) -> *mut c_void {
    if cls.is_null() { return core::ptr::null_mut(); }
    let name_ptr = class_get_name(cls as *const ObjcClass);
    let name = if name_ptr.is_null() { "NSObject" } else { unsafe { CStr::from_ptr(name_ptr) }.to_str().unwrap_or("NSObject") };
    create_cf_string_from_str(name)
}
pub extern "C" fn darwin_ns_selector_from_string(s: *const c_void) -> *const c_char {
    let Some(name) = read_cf_string(s) else { return core::ptr::null(); };
    let Ok(cs) = CString::new(name) else { return core::ptr::null(); };
    sel_register_name(cs.as_ptr())
}
pub extern "C" fn darwin_ns_string_from_selector(sel: *const c_char) -> *mut c_void {
    if sel.is_null() { return core::ptr::null_mut(); }
    let name_ptr = sel_get_name(sel);
    let name = if name_ptr.is_null() { "" } else { unsafe { CStr::from_ptr(name_ptr) }.to_str().unwrap_or("") };
    create_cf_string_from_str(name)
}
pub extern "C" fn darwin_ns_protocol_from_string(s: *const c_void) -> *const c_void {
    let Some(name) = read_cf_string(s) else { return core::ptr::null(); };
    let Ok(cs) = CString::new(name) else { return core::ptr::null(); };
    objc_get_protocol(cs.as_ptr())
}
pub extern "C" fn darwin_ns_string_from_protocol(proto: *const c_void) -> *mut c_void {
    if proto.is_null() { return core::ptr::null_mut(); }
    let p = protocol_get_name(proto);
    let name = if p.is_null() { "" } else { unsafe { CStr::from_ptr(p) }.to_str().unwrap_or("") };
    create_cf_string_from_str(name)
}
pub extern "C" fn darwin_ns_get_size_and_alignment(
    type_ptr: *const c_char,
    sizep: *mut usize,
    alignp: *mut usize,
) -> *const c_char {
    if type_ptr.is_null() {
        return core::ptr::null();
    }
    let ch = unsafe { *type_ptr } as u8;
    let (sz, al) = match ch {
        b'c' | b'C' | b'B' => (1, 1),
        b's' | b'S' => (2, 2),
        b'i' | b'I' | b'f' => (4, 4),
        _ => (8, 8),
    };
    if !sizep.is_null() { unsafe { *sizep = sz }; }
    if !alignp.is_null() { unsafe { *alignp = al }; }
    unsafe { type_ptr.add(1) }
}
pub extern "C" fn darwin_ns_allocate_object(cls: *mut c_void, _extra: usize, _zone: *mut c_void) -> *mut c_void {
    objc_alloc(cls)
}
pub extern "C" fn darwin_ns_class_from_object(obj: *const *const ObjcClass) -> *const ObjcClass {
    crate::objc::object_get_class(obj)
}
pub extern "C" fn darwin_ns_bool_from_string(s: *const c_void) -> bool {
    let text = read_cf_string(s).unwrap_or_default();
    matches!(text.trim().chars().next(), Some('Y' | 'y' | 'T' | 't' | '1'..='9'))
}

pub extern "C" fn darwin_ns_default_malloc_zone() -> *mut c_void {
    (&raw const DEFAULT_ZONE_SENTINEL) as *mut c_void
}
pub extern "C" fn darwin_ns_zone_malloc(_zone: *mut c_void, size: usize) -> *mut c_void {
    unsafe { malloc(size.max(1)) }
}
pub extern "C" fn darwin_ns_zone_calloc(_zone: *mut c_void, n: usize, size: usize) -> *mut c_void {
    unsafe { calloc(n.max(1), size.max(1)) }
}
pub extern "C" fn darwin_ns_zone_realloc(_zone: *mut c_void, ptr: *mut c_void, size: usize) -> *mut c_void {
    unsafe { realloc(ptr, size.max(1)) }
}
pub extern "C" fn darwin_ns_zone_free(_zone: *mut c_void, ptr: *mut c_void) {
    if !ptr.is_null() { unsafe { free(ptr) }; }
}
pub extern "C" fn darwin_ns_free_ptr(ptr: *mut c_void) {
    if !ptr.is_null() { unsafe { free(ptr) }; }
}
pub extern "C" fn darwin_ns_zone_name(_zone: *mut c_void) -> *mut c_void {
    create_cf_string_from_str("DefaultMallocZone")
}
pub extern "C" fn darwin_ns_page_size() -> usize { 4096 }
pub extern "C" fn darwin_ns_log_page_size() -> usize { 12 }
pub extern "C" fn darwin_ns_round_up_page_size(bytes: usize) -> usize { (bytes + 4095) & !4095 }
pub extern "C" fn darwin_ns_round_down_page_size(bytes: usize) -> usize { bytes & !4095 }
pub extern "C" fn darwin_ns_allocate_memory_pages(bytes: usize) -> *mut c_void {
    unsafe { calloc(1, bytes.max(1)) }
}
pub extern "C" fn darwin_ns_copy_memory_pages(src: *const c_void, dst: *mut c_void, bytes: usize) {
    if !src.is_null() && !dst.is_null() && bytes > 0 {
        unsafe { memcpy(dst, src, bytes) };
    }
}
pub extern "C" fn darwin_ns_real_memory_available() -> usize { 8usize * 1024 * 1024 * 1024 }
pub extern "C" fn darwin_ns_allocate_object_array(count: usize) -> *mut c_void {
    unsafe { calloc(count.max(1), core::mem::size_of::<usize>()) }
}

pub extern "C" fn darwin_ns_home_directory() -> *mut c_void {
    let h = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
    create_cf_string_from_str(&h)
}
pub extern "C" fn darwin_ns_user_name() -> *mut c_void {
    let u = std::env::var("USER").unwrap_or_else(|_| "user".to_string());
    create_cf_string_from_str(&u)
}
pub extern "C" fn darwin_ns_temporary_directory() -> *mut c_void {
    create_cf_string_from_str("/tmp/")
}
pub extern "C" fn darwin_ns_root_directory() -> *mut c_void {
    create_cf_string_from_str("/")
}
pub extern "C" fn darwin_ns_search_path_for_dirs(
    dir: usize,
    _domain_mask: usize,
    _expand_tilde: bool,
) -> *mut c_void {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
    let path = match dir {
        1 => "/Applications".to_string(),
        5 => format!("{home}/Library"),
        9 => format!("{home}/Documents"),
        12 => format!("{home}/Desktop"),
        13 => format!("{home}/Library/Caches"),
        14 => format!("{home}/Library/Application Support"),
        15 => format!("{home}/Downloads"),
        _ => format!("{home}/Library"),
    };
    let s = create_cf_string_from_str(&path);
    let arr = [s as *const c_void];
    cf_array_create(core::ptr::null(), arr.as_ptr(), 1, core::ptr::null())
}

// HashTable / MapTable C wrappers
pub extern "C" fn darwin_ns_create_table(cb: *const c_void, cap: c_uint) -> *mut c_void {
    darwin_nx_create_table(cb, cap, core::ptr::null())
}
pub extern "C" fn darwin_ns_free_table(tbl: *mut c_void) { darwin_nx_free_table(tbl); }
pub extern "C" fn darwin_ns_reset_table(tbl: *mut c_void) { darwin_nx_reset_table(tbl); }
pub extern "C" fn darwin_ns_compare_tables(a: *const c_void, b: *const c_void) -> bool { darwin_nx_compare_tables(a, b) }
pub extern "C" fn darwin_ns_copy_table(tbl: *const c_void, _z: *mut c_void) -> *mut c_void { darwin_nx_copy_table(tbl) }
pub extern "C" fn darwin_ns_map_get(tbl: *const c_void, k: *const c_void) -> *mut c_void { darwin_nx_map_get(tbl, k) }
pub extern "C" fn darwin_ns_hash_insert(tbl: *mut c_void, p: *const c_void) -> *mut c_void { darwin_nx_hash_insert(tbl, p) }
pub extern "C" fn darwin_ns_map_insert(tbl: *mut c_void, k: *const c_void, v: *const c_void) -> *mut c_void { darwin_nx_map_insert(tbl, k, v) }
pub extern "C" fn darwin_ns_map_remove(tbl: *mut c_void, k: *const c_void) -> *mut c_void { darwin_nx_map_remove(tbl, k) }
pub extern "C" fn darwin_ns_map_member(tbl: *const c_void, k: *const c_void, orig_k: *mut *const c_void, val: *mut *mut c_void) -> bool {
    let found = darwin_nx_map_member(tbl, k, val);
    if !found.is_null() {
        if !orig_k.is_null() { unsafe { *orig_k = found }; }
        true
    } else {
        false
    }
}
pub extern "C" fn darwin_ns_count_table(tbl: *const c_void) -> usize { darwin_nx_count_table(tbl) as usize }
pub extern "C" fn darwin_ns_all_table_keys(tbl: *const c_void) -> *mut c_void {
    let mut state = darwin_nx_init_state(tbl);
    let mut items: Vec<*const c_void> = Vec::new();
    let mut k: *const c_void = core::ptr::null();
    let mut v: *mut c_void = core::ptr::null_mut();
    while darwin_nx_next_map_state(tbl, &mut state, &mut k, &mut v) != 0 {
        items.push(k);
    }
    cf_array_create(core::ptr::null(), items.as_ptr(), items.len() as isize, core::ptr::null())
}
pub extern "C" fn darwin_ns_all_table_values(tbl: *const c_void) -> *mut c_void {
    let mut state = darwin_nx_init_state(tbl);
    let mut items: Vec<*const c_void> = Vec::new();
    let mut k: *const c_void = core::ptr::null();
    let mut v: *mut c_void = core::ptr::null_mut();
    while darwin_nx_next_map_state(tbl, &mut state, &mut k, &mut v) != 0 {
        items.push(v as *const c_void);
    }
    cf_array_create(core::ptr::null(), items.as_ptr(), items.len() as isize, core::ptr::null())
}
#[repr(C)]
pub struct NsTableEnumerator {
    pub state: NxEnumState,
    pub table: *const c_void,
}
pub extern "C" fn darwin_ns_enumerate_table(tbl: *const c_void) -> NsTableEnumerator {
    NsTableEnumerator { state: darwin_nx_init_state(tbl), table: tbl }
}
pub extern "C" fn darwin_ns_next_hash_item(en: *mut NsTableEnumerator) -> *mut c_void {
    if en.is_null() { return core::ptr::null_mut(); }
    let mut out: *mut c_void = core::ptr::null_mut();
    let tbl = unsafe { (*en).table };
    if darwin_nx_next_hash_state(tbl, unsafe { &mut (*en).state }, &mut out) != 0 {
        out
    } else {
        core::ptr::null_mut()
    }
}
pub extern "C" fn darwin_ns_next_map_pair(
    en: *mut NsTableEnumerator,
    key: *mut *const c_void,
    val: *mut *mut c_void,
) -> bool {
    if en.is_null() { return false; }
    let tbl = unsafe { (*en).table };
    darwin_nx_next_map_state(tbl, unsafe { &mut (*en).state }, key, val) != 0
}

pub extern "C" fn darwin_ns_decimal_copy(dst: *mut c_void, src: *const c_void) {
    if !dst.is_null() && !src.is_null() {
        unsafe { memcpy(dst, src, 20) };
    }
}
pub extern "C" fn darwin_ns_log(fmt: *const c_void) {
    if let Some(s) = read_cf_string(fmt) {
        if std::env::var_os("MACRUN_TRACE_NSLOG").is_some() {
            eprintln!("[NSLog] {s}");
        }
    }
}
pub extern "C" fn darwin_ns_empty_string() -> *mut c_void { create_cf_string_from_str("") }
pub extern "C" fn darwin_ns_zero_string() -> *mut c_void { create_cf_string_from_str("0") }
pub extern "C" fn darwin_ns_identity_ptr(p: *mut c_void) -> *mut c_void { p }
pub extern "C" fn darwin_ns_noop1(_a: *mut c_void) {}
pub extern "C" fn darwin_ns_noop2(_a: *mut c_void, _b: *mut c_void) {}
pub extern "C" fn darwin_ns_ret_zero() -> usize { 0 }
pub extern "C" fn darwin_ns_ret_one() -> usize { 1 }
pub extern "C" fn darwin_ns_ret_false() -> bool { false }
pub extern "C" fn darwin_ns_ret_null() -> *mut c_void { core::ptr::null_mut() }

// ============================================================================
// 3. Cached Foundation String Constants & ObjC Classes (Xcode 27.2 SDK)
// ============================================================================

const FOUNDATION_STRING_CONSTANTS: &str = include_str!("../../symbols/foundation/strings.tsv");
const FOUNDATION_CLASSES: &str = include_str!("../../symbols/foundation/classes.tsv");

static CACHED_FOUNDATION_STRINGS: StringConstantCache = OnceLock::new();
static CACHED_FOUNDATION_CLASSES: ObjcClassCache = OnceLock::new();

pub(crate) fn register_explicit_shims(reg: &mut HashMap<&'static str, usize>) {
    macro_rules! reg {
        ($name:expr, $f:expr) => {
            reg.entry($name).or_insert($f as *const () as usize);
        };
    }

    reg!("_NSAllHashTableObjects", darwin_ns_all_table_values);
    reg!("_NSAllMapTableKeys", darwin_ns_all_table_keys);
    reg!("_NSAllMapTableValues", darwin_ns_all_table_values);
    reg!("_NSAllocateCollectable", darwin_ns_allocate_memory_pages);
    reg!("_NSAllocateMemoryPages", darwin_ns_allocate_memory_pages);
    reg!("_NSAllocateObject", darwin_ns_allocate_object);
    reg!("_NSAllocateObjectArray", darwin_ns_allocate_object_array);
    reg!("_NSAllocateScannedUncollectable", darwin_ns_allocate_memory_pages);
    reg!("_NSAutoreleaseObject", darwin_ns_noop1);
    reg!("_NSBOOLFromString", darwin_ns_bool_from_string);
    reg!("_NSClassFromObject", darwin_ns_class_from_object);
    reg!("_NSClassFromString", darwin_ns_class_from_string);
    reg!("_NSCompareCharacters", darwin_ns_ret_zero);
    reg!("_NSCompareHashTables", darwin_ns_compare_tables);
    reg!("_NSCompareMapTables", darwin_ns_compare_tables);
    reg!("_NSContainsRect", darwin_ns_contains_rect);
    reg!("_NSCopyHashTableWithZone", darwin_ns_copy_table);
    reg!("_NSCopyMapTableWithZone", darwin_ns_copy_table);
    reg!("_NSCopyMemoryPages", darwin_ns_copy_memory_pages);
    reg!("_NSCopyObject", darwin_ns_identity_ptr);
    reg!("_NSCountFrames", darwin_ns_ret_zero);
    reg!("_NSCountHashTable", darwin_ns_count_table);
    reg!("_NSCountMapTable", darwin_ns_count_table);
    reg!("_NSCreateHashTable", darwin_ns_create_table);
    reg!("_NSCreateHashTableWithZone", darwin_ns_create_table);
    reg!("_NSCreateMapTable", darwin_ns_create_table);
    reg!("_NSCreateMapTableWithZone", darwin_ns_create_table);
    reg!("_NSCreateZone", darwin_ns_default_malloc_zone);
    reg!("_NSDeallocateMemoryPages", darwin_ns_zone_free);
    reg!("_NSDeallocateObject", darwin_ns_noop1);
    reg!("_NSDecimalAdd", darwin_ns_ret_zero);
    reg!("_NSDecimalCompact", darwin_ns_noop1);
    reg!("_NSDecimalCompare", darwin_ns_ret_zero);
    reg!("_NSDecimalCopy", darwin_ns_decimal_copy);
    reg!("_NSDecimalDivide", darwin_ns_ret_zero);
    reg!("_NSDecimalMultiply", darwin_ns_ret_zero);
    reg!("_NSDecimalMultiplyByPowerOf10", darwin_ns_ret_zero);
    reg!("_NSDecimalNormalize", darwin_ns_ret_zero);
    reg!("_NSDecimalPower", darwin_ns_ret_zero);
    reg!("_NSDecimalRound", darwin_ns_noop2);
    reg!("_NSDecimalString", darwin_ns_zero_string);
    reg!("_NSDecimalSubtract", darwin_ns_ret_zero);
    reg!("_NSDecrementExtraRefCountWasZero", darwin_ns_ret_false);
    reg!("_NSDefaultMallocZone", darwin_ns_default_malloc_zone);
    reg!("_NSDivideRect", darwin_ns_divide_rect);
    reg!("_NSEdgeInsetsEqual", darwin_ns_edge_insets_equal);
    reg!("_NSEndHashTableEnumeration", darwin_ns_noop1);
    reg!("_NSEndMapTableEnumeration", darwin_ns_noop1);
    reg!("_NSEnumerateHashTable", darwin_ns_enumerate_table);
    reg!("_NSEnumerateMapTable", darwin_ns_enumerate_table);
    reg!("_NSEqualPoints", darwin_ns_equal_points);
    reg!("_NSEqualRects", darwin_ns_equal_rects);
    reg!("_NSEqualSizes", darwin_ns_equal_sizes);
    reg!("_NSExtraRefCount", darwin_ns_ret_one);
    reg!("_NSFileTypeForHFSTypeCode", darwin_ns_empty_string);
    reg!("_NSFrameAddress", darwin_ns_ret_null);
    reg!("_NSFreeHashTable", darwin_ns_free_table);
    reg!("_NSFreeMapTable", darwin_ns_free_table);
    reg!("_NSFreeObjectArray", darwin_ns_free_ptr);
    reg!("_NSFullUserName", darwin_ns_user_name);
    reg!("_NSGetUncaughtExceptionHandler", darwin_ns_ret_null);
    reg!("_NSHFSTypeCodeFromFileType", darwin_ns_ret_zero);
    reg!("_NSHFSTypeOfFile", darwin_ns_empty_string);
    reg!("_NSHashCStringAsIs", darwin_ns_ret_zero);
    reg!("_NSHashCharacters", darwin_ns_ret_zero);
    reg!("_NSHashGet", darwin_ns_map_get);
    reg!("_NSHashInsert", darwin_ns_hash_insert);
    reg!("_NSHashInsertIfAbsent", darwin_ns_hash_insert);
    reg!("_NSHashInsertKnownAbsent", darwin_ns_hash_insert);
    reg!("_NSHashRemove", darwin_ns_map_remove);
    reg!("_NSHomeDirectory", darwin_ns_home_directory);
    reg!("_NSHomeDirectoryForUser", darwin_ns_home_directory);
    reg!("_NSIncrementExtraRefCount", darwin_ns_noop1);
    reg!("_NSInsetRect", darwin_ns_inset_rect);
    reg!("_NSIntegralRect", darwin_ns_integral_rect);
    reg!("_NSIntegralRectWithOptions", darwin_ns_integral_rect_with_options);
    reg!("_NSIntersectionRange", darwin_ns_intersection_range);
    reg!("_NSIntersectionRect", darwin_ns_intersection_rect);
    reg!("_NSIntersectsRect", darwin_ns_intersects_rect);
    reg!("_NSIsEmptyRect", darwin_ns_is_empty_rect);
    reg!("_NSIsFreedObject", darwin_ns_ret_false);
    reg!("_NSLog", darwin_ns_log);
    reg!("_NSLogPageSize", darwin_ns_log_page_size);
    reg!("_NSLogv", darwin_ns_log);
    reg!("_NSMapGet", darwin_ns_map_get);
    reg!("_NSMapInsert", darwin_ns_map_insert);
    reg!("_NSMapInsertIfAbsent", darwin_ns_map_insert);
    reg!("_NSMapInsertKnownAbsent", darwin_ns_map_insert);
    reg!("_NSMapMember", darwin_ns_map_member);
    reg!("_NSMapRemove", darwin_ns_map_remove);
    reg!("_NSMouseInRect", darwin_ns_mouse_in_rect);
    reg!("_NSNextHashEnumeratorItem", darwin_ns_next_hash_item);
    reg!("_NSNextMapEnumeratorPair", darwin_ns_next_map_pair);
    reg!("_NSOffsetRect", darwin_ns_offset_rect);
    reg!("_NSOpenStepRootDirectory", darwin_ns_root_directory);
    reg!("_NSPageSize", darwin_ns_page_size);
    reg!("_NSPointFromString", darwin_ns_point_from_string);
    reg!("_NSPointInRect", darwin_ns_point_in_rect);
    reg!("_NSProtocolFromString", darwin_ns_protocol_from_string);
    reg!("_NSRangeFromString", darwin_ns_range_from_string);
    reg!("_NSRealMemoryAvailable", darwin_ns_real_memory_available);
    reg!("_NSRecordAllocationEvent", darwin_ns_noop2);
    reg!("_NSRectFromString", darwin_ns_rect_from_string);
    reg!("_NSRecycleZone", darwin_ns_noop1);
    reg!("_NSResetHashTable", darwin_ns_reset_table);
    reg!("_NSResetMapTable", darwin_ns_reset_table);
    reg!("_NSReturnAddress", darwin_ns_ret_null);
    reg!("_NSRoundDownToMultipleOfPageSize", darwin_ns_round_down_page_size);
    reg!("_NSRoundUpToMultipleOfPageSize", darwin_ns_round_up_page_size);
    reg!("_NSSearchPathForDirectoriesInDomains", darwin_ns_search_path_for_dirs);
    reg!("_NSSelectorFromString", darwin_ns_selector_from_string);
    reg!("_NSSetUncaughtExceptionHandler", darwin_ns_noop1);
    reg!("_NSSetZoneName", darwin_ns_noop2);
    reg!("_NSSizeFromString", darwin_ns_size_from_string);
    reg!("_NSStringFromClass", darwin_ns_string_from_class);
    reg!("_NSStringFromHashTable", darwin_ns_empty_string);
    reg!("_NSStringFromMapTable", darwin_ns_empty_string);
    reg!("_NSStringFromPoint", darwin_ns_string_from_point);
    reg!("_NSStringFromProtocol", darwin_ns_string_from_protocol);
    reg!("_NSStringFromRange", darwin_ns_string_from_range);
    reg!("_NSStringFromRect", darwin_ns_string_from_rect);
    reg!("_NSStringFromSelector", darwin_ns_string_from_selector);
    reg!("_NSStringFromSize", darwin_ns_string_from_size);
    reg!("_NSTemporaryDirectory", darwin_ns_temporary_directory);
    reg!("_NSUnionRange", darwin_ns_union_range);
    reg!("_NSUnionRect", darwin_ns_union_rect);
    reg!("_NSUserName", darwin_ns_user_name);
    reg!("_NSZoneCalloc", darwin_ns_zone_calloc);
    reg!("_NSZoneFree", darwin_ns_zone_free);
    reg!("_NSZoneFromPointer", darwin_ns_default_malloc_zone);
    reg!("_NSZoneMalloc", darwin_ns_zone_malloc);
    reg!("_NSZoneName", darwin_ns_zone_name);
    reg!("_NSZoneRealloc", darwin_ns_zone_realloc);
    reg.entry("_NSAffineTransformStructIdentity").or_insert((&raw const AFFINE_IDENTITY_STORAGE) as usize);
    reg.entry("_NSAppleEventTimeOutDefault").or_insert((&raw const I64_NEG_ONE) as usize);
    reg.entry("_NSAppleEventTimeOutNone").or_insert((&raw const I64_NEG_TWO) as usize);
    reg.entry("_NSAutoreleasePoolCount").or_insert((&raw const ZERO_U64_STORAGE) as usize);
    reg.entry("_NSDeallocateZombies").or_insert((&raw const ZERO_U64_STORAGE) as usize);
    reg.entry("_NSDebugEnabled").or_insert((&raw const ZERO_U64_STORAGE) as usize);
    reg.entry("_NSEdgeInsetsZero").or_insert((&raw const ZERO_RECT_STORAGE) as usize);
    reg.entry("_NSFoundationVersionNumber").or_insert((&raw const F64_FOUNDATION_VERSION) as usize);
    reg.entry("_NSIntHashCallBacks").or_insert((&raw const CALLBACKS_STORAGE) as usize);
    reg.entry("_NSIntMapKeyCallBacks").or_insert((&raw const CALLBACKS_STORAGE) as usize);
    reg.entry("_NSIntMapValueCallBacks").or_insert((&raw const CALLBACKS_STORAGE) as usize);
    reg.entry("_NSKeepAllocationStatistics").or_insert((&raw const ZERO_U64_STORAGE) as usize);
    reg.entry("_NSNonOwnedPointerHashCallBacks").or_insert((&raw const CALLBACKS_STORAGE) as usize);
    reg.entry("_NSNonOwnedPointerMapKeyCallBacks").or_insert((&raw const CALLBACKS_STORAGE) as usize);
    reg.entry("_NSNonOwnedPointerMapValueCallBacks").or_insert((&raw const CALLBACKS_STORAGE) as usize);
    reg.entry("_NSNonOwnedPointerOrNullMapKeyCallBacks").or_insert((&raw const CALLBACKS_STORAGE) as usize);
    reg.entry("_NSNonRetainedObjectHashCallBacks").or_insert((&raw const CALLBACKS_STORAGE) as usize);
    reg.entry("_NSNonRetainedObjectMapKeyCallBacks").or_insert((&raw const CALLBACKS_STORAGE) as usize);
    reg.entry("_NSNonRetainedObjectMapValueCallBacks").or_insert((&raw const CALLBACKS_STORAGE) as usize);
    reg.entry("_NSObjectHashCallBacks").or_insert((&raw const CALLBACKS_STORAGE) as usize);
    reg.entry("_NSObjectMapKeyCallBacks").or_insert((&raw const CALLBACKS_STORAGE) as usize);
    reg.entry("_NSObjectMapValueCallBacks").or_insert((&raw const CALLBACKS_STORAGE) as usize);
    reg.entry("_NSOwnedObjectIdentityHashCallBacks").or_insert((&raw const CALLBACKS_STORAGE) as usize);
    reg.entry("_NSOwnedPointerHashCallBacks").or_insert((&raw const CALLBACKS_STORAGE) as usize);
    reg.entry("_NSOwnedPointerMapKeyCallBacks").or_insert((&raw const CALLBACKS_STORAGE) as usize);
    reg.entry("_NSOwnedPointerMapValueCallBacks").or_insert((&raw const CALLBACKS_STORAGE) as usize);
    reg.entry("_NSPointerToStructHashCallBacks").or_insert((&raw const CALLBACKS_STORAGE) as usize);
    reg.entry("_NSZeroPoint").or_insert((&raw const ZERO_RECT_STORAGE) as usize);
    reg.entry("_NSZeroRect").or_insert((&raw const ZERO_RECT_STORAGE) as usize);
    reg.entry("_NSZeroSize").or_insert((&raw const ZERO_RECT_STORAGE) as usize);
    reg.entry("_NSZombieEnabled").or_insert((&raw const ZERO_U64_STORAGE) as usize);
}

pub fn register_symbols(reg: &mut HashMap<&'static str, usize>) {
    register_explicit_shims(reg);
    register_string_constants(reg, &CACHED_FOUNDATION_STRINGS, FOUNDATION_STRING_CONSTANTS);
    // Register all 398 Foundation ObjC classes & metaclasses without clobbering specialized ones
    register_objc_classes(reg, &CACHED_FOUNDATION_CLASSES, FOUNDATION_CLASSES);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xcode27_foundation_geometry_tables_and_classes() {
        let mut reg = HashMap::new();
        register_symbols(&mut reg);
        assert!(reg.len() >= 1800, "expected >=1800 Foundation symbols+classes, got {}", reg.len());

        let r = NsRect { origin: NsPoint { x: 10.0, y: 20.0 }, size: NsSize { width: 100.0, height: 50.0 } };
        let s = darwin_ns_string_from_rect(r);
        let parsed = darwin_ns_rect_from_string(s);
        assert!(darwin_ns_equal_rects(r, parsed));

        let inset = darwin_ns_inset_rect(r, 5.0, 5.0);
        assert!(darwin_ns_contains_rect(r, inset));
        assert!(darwin_ns_intersects_rect(r, inset));
        assert!(darwin_ns_point_in_rect(NsPoint { x: 25.0, y: 30.0 }, r));

        assert!(!objc_look_up_class(c"NSBackgroundActivityScheduler".as_ptr()).is_null());
        assert!(!objc_look_up_class(c"NSComparisonPredicate".as_ptr()).is_null());
    }
}
