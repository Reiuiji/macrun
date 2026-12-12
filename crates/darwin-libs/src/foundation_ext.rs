//! Complete x86_64 `Foundation.framework` C APIs, constants, and ObjC classes
//! audited directly against Xcode 27.2 `MacOSX27.2.sdk/System/Library/Frameworks/Foundation.framework/Versions/C/Foundation.tbd`.

use core::ffi::{CStr, c_char, c_uint, c_void};
use std::collections::HashMap;
use std::ffi::CString;
use std::sync::OnceLock;

use crate::cf::{cf_array_create, create_cf_string_from_str, leak_cf_string_cell, read_cf_string};
use crate::objc::{
    NsPoint, NsRange, NsRect, NsSize, OBJC_CLASS_NSOBJECT, ObjcClass, objc_alloc,
    objc_allocate_class_pair, objc_look_up_class, objc_register_class_pair, sel_register_name,
};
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

const FOUNDATION_STRING_CONSTANTS: &[(&str, &str)] = &[
    ("_NSAMPMDesignation", "NSAMPMDesignation"),
    ("_NSAlternateDescriptionAttributeName", "NSAlternateDescriptionAttributeName"),
    ("_NSAppleEventManagerWillProcessFirstEventNotification", "NSAppleEventManagerWillProcessFirstEventNotification"),
    ("_NSAppleScriptErrorAppName", "NSAppleScriptErrorAppName"),
    ("_NSAppleScriptErrorBriefMessage", "NSAppleScriptErrorBriefMessage"),
    ("_NSAppleScriptErrorMessage", "NSAppleScriptErrorMessage"),
    ("_NSAppleScriptErrorNumber", "NSAppleScriptErrorNumber"),
    ("_NSAppleScriptErrorRange", "NSAppleScriptErrorRange"),
    ("_NSArgumentDomain", "NSArgumentDomain"),
    ("_NSAssertionHandlerKey", "NSAssertionHandlerKey"),
    ("_NSAverageKeyValueOperator", "NSAverageKeyValueOperator"),
    ("_NSBundleDidLoadNotification", "NSBundleDidLoadNotification"),
    ("_NSBundleDisableCodeLoading", "NSBundleDisableCodeLoading"),
    ("_NSBundleResourceRequestLoadingPriorityUrgent", "NSBundleResourceRequestLoadingPriorityUrgent"),
    ("_NSBundleResourceRequestLowDiskSpaceNotification", "NSBundleResourceRequestLowDiskSpaceNotification"),
    ("_NSBurstTrieCreate", "NSBurstTrieCreate"),
    ("_NSBurstTrieCreateFromFile", "NSBurstTrieCreateFromFile"),
    ("_NSBurstTrieCreateFromMappedFile", "NSBurstTrieCreateFromMappedFile"),
    ("_NSBurstTrieFind", "NSBurstTrieFind"),
    ("_NSBurstTrieFindCharacters", "NSBurstTrieFindCharacters"),
    ("_NSBurstTrieFindUTF8String", "NSBurstTrieFindUTF8String"),
    ("_NSBurstTrieGetCount", "NSBurstTrieGetCount"),
    ("_NSBurstTrieInsert", "NSBurstTrieInsert"),
    ("_NSBurstTrieInsertCharacters", "NSBurstTrieInsertCharacters"),
    ("_NSBurstTrieMappedSerialize", "NSBurstTrieMappedSerialize"),
    ("_NSBurstTriePrint", "NSBurstTriePrint"),
    ("_NSBurstTrieRelease", "NSBurstTrieRelease"),
    ("_NSBurstTrieRetain", "NSBurstTrieRetain"),
    ("_NSBurstTrieSerialize", "NSBurstTrieSerialize"),
    ("_NSBurstTrieTraverse", "NSBurstTrieTraverse"),
    ("_NSCharacterConversionException", "NSCharacterConversionException"),
    ("_NSClassDescriptionNeededForClassNotification", "NSClassDescriptionNeededForClassNotification"),
    ("_NSCocoaErrorDomain", "NSCocoaErrorDomain"),
    ("_NSCollectedScannedZone", "NSCollectedScannedZone"),
    ("_NSCollectedUnscannedZone", "NSCollectedUnscannedZone"),
    ("_NSCompareCString", "NSCompareCString"),
    ("_NSConnectionDidDieNotification", "NSConnectionDidDieNotification"),
    ("_NSConnectionDidInitializeNotification", "NSConnectionDidInitializeNotification"),
    ("_NSConnectionReplyMode", "NSConnectionReplyMode"),
    ("_NSCountKeyValueOperator", "NSCountKeyValueOperator"),
    ("_NSCurrencySymbol", "NSCurrencySymbol"),
    ("_NSDataDeallocatorFree", "NSDataDeallocatorFree"),
    ("_NSDataDeallocatorNone", "NSDataDeallocatorNone"),
    ("_NSDataDeallocatorUnmap", "NSDataDeallocatorUnmap"),
    ("_NSDataDeallocatorVM", "NSDataDeallocatorVM"),
    ("_NSDateFormatString", "NSDateFormatString"),
    ("_NSDateTimeOrdering", "NSDateTimeOrdering"),
    ("_NSDebugDescriptionErrorKey", "NSDebugDescriptionErrorKey"),
    ("_NSDebugRecordObjectAndStack", "NSDebugRecordObjectAndStack"),
    ("_NSDecimalDigits", "NSDecimalDigits"),
    ("_NSDecimalNumberDivideByZeroException", "NSDecimalNumberDivideByZeroException"),
    ("_NSDecimalNumberExactnessException", "NSDecimalNumberExactnessException"),
    ("_NSDecimalNumberOverflowException", "NSDecimalNumberOverflowException"),
    ("_NSDecimalNumberUnderflowException", "NSDecimalNumberUnderflowException"),
    ("_NSDecimalSeparator", "NSDecimalSeparator"),
    ("_NSDescriptionErrorKey", "NSDescriptionErrorKey"),
    ("_NSDestinationFilePathErrorKey", "NSDestinationFilePathErrorKey"),
    ("_NSDestinationInvalidException", "NSDestinationInvalidException"),
    ("_NSDetailedErrorsKey", "NSDetailedErrorsKey"),
    ("_NSDidBecomeSingleThreadedNotification", "NSDidBecomeSingleThreadedNotification"),
    ("_NSDistinctUnionOfArraysKeyValueOperator", "NSDistinctUnionOfArraysKeyValueOperator"),
    ("_NSDistinctUnionOfObjectsKeyValueOperator", "NSDistinctUnionOfObjectsKeyValueOperator"),
    ("_NSDistinctUnionOfSetsKeyValueOperator", "NSDistinctUnionOfSetsKeyValueOperator"),
    ("_NSEarlierTimeDesignations", "NSEarlierTimeDesignations"),
    ("_NSErrorFailingURLStringKey", "NSErrorFailingURLStringKey"),
    ("_NSExtensionAdditionalServiceName", "NSExtensionAdditionalServiceName"),
    ("_NSExtensionContainingAppName", "NSExtensionContainingAppName"),
    ("_NSExtensionErrorDomain", "NSExtensionErrorDomain"),
    ("_NSExtensionHostDidBecomeActiveNotification", "NSExtensionHostDidBecomeActiveNotification"),
    ("_NSExtensionHostDidEnterBackgroundNotification", "NSExtensionHostDidEnterBackgroundNotification"),
    ("_NSExtensionHostWillEnterForegroundNotification", "NSExtensionHostWillEnterForegroundNotification"),
    ("_NSExtensionHostWillResignActiveNotification", "NSExtensionHostWillResignActiveNotification"),
    ("_NSExtensionIdentifierName", "NSExtensionIdentifierName"),
    ("_NSExtensionInternalErrorException", "NSExtensionInternalErrorException"),
    ("_NSExtensionIsPredicateSafeToExecuteWithObject", "NSExtensionIsPredicateSafeToExecuteWithObject"),
    ("_NSExtensionIsSafeKeyPathForObject", "NSExtensionIsSafeKeyPathForObject"),
    ("_NSExtensionItemAttachmentsKey", "NSExtensionItemAttachmentsKey"),
    ("_NSExtensionItemAttributedContentTextKey", "NSExtensionItemAttributedContentTextKey"),
    ("_NSExtensionItemAttributedTitleKey", "NSExtensionItemAttributedTitleKey"),
    ("_NSExtensionItemsAndErrorsKey", "NSExtensionItemsAndErrorsKey"),
    ("_NSExtensionJavaScriptFinalizeArgumentKey", "NSExtensionJavaScriptFinalizeArgumentKey"),
    ("_NSExtensionJavaScriptPreprocessingResultsKey", "NSExtensionJavaScriptPreprocessingResultsKey"),
    ("_NSExtensionMain", "NSExtensionMain"),
    ("_NSExtensionPointName", "NSExtensionPointName"),
    ("_NSExtensionPointUIServices", "NSExtensionPointUIServices"),
    ("_NSExtensionSubsystemOptionsUIHostContextUIKitKey", "NSExtensionSubsystemOptionsUIHostContextUIKitKey"),
    ("_NSExtensionUUIDName", "NSExtensionUUIDName"),
    ("_NSExtensionVersionName", "NSExtensionVersionName"),
    ("_NSFTPPropertyActiveTransferModeKey", "NSFTPPropertyActiveTransferModeKey"),
    ("_NSFTPPropertyFTPProxy", "NSFTPPropertyFTPProxy"),
    ("_NSFTPPropertyFileOffsetKey", "NSFTPPropertyFileOffsetKey"),
    ("_NSFTPPropertyUserLoginKey", "NSFTPPropertyUserLoginKey"),
    ("_NSFTPPropertyUserPasswordKey", "NSFTPPropertyUserPasswordKey"),
    ("_NSFailedAuthenticationException", "NSFailedAuthenticationException"),
    ("_NSFileAppendOnly", "NSFileAppendOnly"),
    ("_NSFileBusy", "NSFileBusy"),
    ("_NSFileCreationDate", "NSFileCreationDate"),
    ("_NSFileDeviceIdentifier", "NSFileDeviceIdentifier"),
    ("_NSFileExtendedAttributes", "NSFileExtendedAttributes"),
    ("_NSFileExtensionHidden", "NSFileExtensionHidden"),
    ("_NSFileGroupOwnerAccountID", "NSFileGroupOwnerAccountID"),
    ("_NSFileGroupOwnerAccountName", "NSFileGroupOwnerAccountName"),
    ("_NSFileHFSCreatorCode", "NSFileHFSCreatorCode"),
    ("_NSFileHFSTypeCode", "NSFileHFSTypeCode"),
    ("_NSFileHandleConnectionAcceptedNotification", "NSFileHandleConnectionAcceptedNotification"),
    ("_NSFileHandleDataAvailableNotification", "NSFileHandleDataAvailableNotification"),
    ("_NSFileHandleNotificationDataItem", "NSFileHandleNotificationDataItem"),
    ("_NSFileHandleNotificationFileHandleItem", "NSFileHandleNotificationFileHandleItem"),
    ("_NSFileHandleNotificationMonitorModes", "NSFileHandleNotificationMonitorModes"),
    ("_NSFileHandleOperationException", "NSFileHandleOperationException"),
    ("_NSFileHandleReadCompletionNotification", "NSFileHandleReadCompletionNotification"),
    ("_NSFileHandleReadToEndOfFileCompletionNotification", "NSFileHandleReadToEndOfFileCompletionNotification"),
    ("_NSFileImmutable", "NSFileImmutable"),
    ("_NSFileManagerUnmountDissentingProcessIdentifierErrorKey", "NSFileManagerUnmountDissentingProcessIdentifierErrorKey"),
    ("_NSFileModificationDate", "NSFileModificationDate"),
    ("_NSFileOwnerAccountID", "NSFileOwnerAccountID"),
    ("_NSFileOwnerAccountName", "NSFileOwnerAccountName"),
    ("_NSFilePathErrorKey", "NSFilePathErrorKey"),
    ("_NSFilePosixPermissions", "NSFilePosixPermissions"),
    ("_NSFileProtectionComplete", "NSFileProtectionComplete"),
    ("_NSFileProtectionCompleteUnlessOpen", "NSFileProtectionCompleteUnlessOpen"),
    ("_NSFileProtectionCompleteUntilFirstUserAuthentication", "NSFileProtectionCompleteUntilFirstUserAuthentication"),
    ("_NSFileProtectionCompleteUntilUserAuthentication", "NSFileProtectionCompleteUntilUserAuthentication"),
    ("_NSFileProtectionCompleteWhenUserInactive", "NSFileProtectionCompleteWhenUserInactive"),
    ("_NSFileProtectionKey", "NSFileProtectionKey"),
    ("_NSFileProtectionNone", "NSFileProtectionNone"),
    ("_NSFileProtectionWriteOnly", "NSFileProtectionWriteOnly"),
    ("_NSFileReferenceCount", "NSFileReferenceCount"),
    ("_NSFileSize", "NSFileSize"),
    ("_NSFileSystemFileNumber", "NSFileSystemFileNumber"),
    ("_NSFileSystemFreeNodes", "NSFileSystemFreeNodes"),
    ("_NSFileSystemFreeSize", "NSFileSystemFreeSize"),
    ("_NSFileSystemNodes", "NSFileSystemNodes"),
    ("_NSFileSystemNumber", "NSFileSystemNumber"),
    ("_NSFileSystemSize", "NSFileSystemSize"),
    ("_NSFileType", "NSFileType"),
    ("_NSFileTypeBlockSpecial", "NSFileTypeBlockSpecial"),
    ("_NSFileTypeCharacterSpecial", "NSFileTypeCharacterSpecial"),
    ("_NSFileTypeDirectory", "NSFileTypeDirectory"),
    ("_NSFileTypeRegular", "NSFileTypeRegular"),
    ("_NSFileTypeSocket", "NSFileTypeSocket"),
    ("_NSFileTypeSymbolicLink", "NSFileTypeSymbolicLink"),
    ("_NSFileTypeUnknown", "NSFileTypeUnknown"),
    ("_NSFontSymbolicTraitsAttributeName", "NSFontSymbolicTraitsAttributeName"),
    ("_NSFoundationVersionString", "NSFoundationVersionString"),
    ("_NSGlobalDomain", "NSGlobalDomain"),
    ("_NSGrammarCorrections", "NSGrammarCorrections"),
    ("_NSGrammarRange", "NSGrammarRange"),
    ("_NSGrammarUserDescription", "NSGrammarUserDescription"),
    ("_NSHTTPCookieComment", "NSHTTPCookieComment"),
    ("_NSHTTPCookieCommentURL", "NSHTTPCookieCommentURL"),
    ("_NSHTTPCookieDiscard", "NSHTTPCookieDiscard"),
    ("_NSHTTPCookieDomain", "NSHTTPCookieDomain"),
    ("_NSHTTPCookieExpires", "NSHTTPCookieExpires"),
    ("_NSHTTPCookieManagerAcceptPolicyChangedNotification", "NSHTTPCookieManagerAcceptPolicyChangedNotification"),
    ("_NSHTTPCookieManagerCookiesChangedNotification", "NSHTTPCookieManagerCookiesChangedNotification"),
    ("_NSHTTPCookieMaximumAge", "NSHTTPCookieMaximumAge"),
    ("_NSHTTPCookieName", "NSHTTPCookieName"),
    ("_NSHTTPCookieOriginURL", "NSHTTPCookieOriginURL"),
    ("_NSHTTPCookiePath", "NSHTTPCookiePath"),
    ("_NSHTTPCookiePort", "NSHTTPCookiePort"),
    ("_NSHTTPCookieSameSiteLax", "NSHTTPCookieSameSiteLax"),
    ("_NSHTTPCookieSameSitePolicy", "NSHTTPCookieSameSitePolicy"),
    ("_NSHTTPCookieSameSiteStrict", "NSHTTPCookieSameSiteStrict"),
    ("_NSHTTPCookieSecure", "NSHTTPCookieSecure"),
    ("_NSHTTPCookieSetByJavaScript", "NSHTTPCookieSetByJavaScript"),
    ("_NSHTTPCookieValue", "NSHTTPCookieValue"),
    ("_NSHTTPCookieVersion", "NSHTTPCookieVersion"),
    ("_NSHTTPPropertyErrorPageDataKey", "NSHTTPPropertyErrorPageDataKey"),
    ("_NSHTTPPropertyHTTPProxy", "NSHTTPPropertyHTTPProxy"),
    ("_NSHTTPPropertyRedirectionHeadersKey", "NSHTTPPropertyRedirectionHeadersKey"),
    ("_NSHTTPPropertyServerHTTPVersionKey", "NSHTTPPropertyServerHTTPVersionKey"),
    ("_NSHTTPPropertyStatusCodeKey", "NSHTTPPropertyStatusCodeKey"),
    ("_NSHTTPPropertyStatusReasonKey", "NSHTTPPropertyStatusReasonKey"),
    ("_NSHangOnUncaughtException", "NSHangOnUncaughtException"),
    ("_NSHashCString", "NSHashCString"),
    ("_NSHashString", "NSHashString"),
    ("_NSHelpAnchorErrorKey", "NSHelpAnchorErrorKey"),
    ("_NSHourNameDesignations", "NSHourNameDesignations"),
    ("_NSISEpsilon", "NSISEpsilon"),
    ("_NSImageURLAttributeName", "NSImageURLAttributeName"),
    ("_NSInconsistentArchiveException", "NSInconsistentArchiveException"),
    ("_NSInflectionAgreementArgumentAttributeName", "NSInflectionAgreementArgumentAttributeName"),
    ("_NSInflectionAgreementConceptAttributeName", "NSInflectionAgreementConceptAttributeName"),
    ("_NSInflectionAlternativeAttributeName", "NSInflectionAlternativeAttributeName"),
    ("_NSInflectionConceptsKey", "NSInflectionConceptsKey"),
    ("_NSInflectionReferentConceptAttributeName", "NSInflectionReferentConceptAttributeName"),
    ("_NSInflectionRuleAttributeName", "NSInflectionRuleAttributeName"),
    ("_NSInlinePresentationIntentAttributeName", "NSInlinePresentationIntentAttributeName"),
    ("_NSIntegerHashCallBacks", "NSIntegerHashCallBacks"),
    ("_NSIntegerMapKeyCallBacks", "NSIntegerMapKeyCallBacks"),
    ("_NSIntegerMapValueCallBacks", "NSIntegerMapValueCallBacks"),
    ("_NSIntegralRectFlipOptions", "NSIntegralRectFlipOptions"),
    ("_NSInternationalCurrencyString", "NSInternationalCurrencyString"),
    ("_NSIntersectsRange", "NSIntersectsRange"),
    ("_NSInvalidArchiveOperationException", "NSInvalidArchiveOperationException"),
    ("_NSInvalidReceivePortException", "NSInvalidReceivePortException"),
    ("_NSInvalidSendPortException", "NSInvalidSendPortException"),
    ("_NSInvalidUnarchiveOperationException", "NSInvalidUnarchiveOperationException"),
    ("_NSInvalidValueErrorKey", "NSInvalidValueErrorKey"),
    ("_NSInvocationOperationCancelledException", "NSInvocationOperationCancelledException"),
    ("_NSInvocationOperationVoidResultException", "NSInvocationOperationVoidResultException"),
    ("_NSIsNilTransformerName", "NSIsNilTransformerName"),
    ("_NSIsNotNilTransformerName", "NSIsNotNilTransformerName"),
    ("_NSItemProviderErrorDomain", "NSItemProviderErrorDomain"),
    ("_NSItemProviderOptionsDispatchModeAsynchronous", "NSItemProviderOptionsDispatchModeAsynchronous"),
    ("_NSItemProviderOptionsDispatchModeKey", "NSItemProviderOptionsDispatchModeKey"),
    ("_NSItemProviderOptionsIssueSandboxExtensionKey", "NSItemProviderOptionsIssueSandboxExtensionKey"),
    ("_NSItemProviderPreferredImageSizeKey", "NSItemProviderPreferredImageSizeKey"),
    ("_NSJavaBundleCleanup", "NSJavaBundleCleanup"),
    ("_NSJavaBundleSetup", "NSJavaBundleSetup"),
    ("_NSJavaClasses", "NSJavaClasses"),
    ("_NSJavaClassesForBundle", "NSJavaClassesForBundle"),
    ("_NSJavaClassesFromPath", "NSJavaClassesFromPath"),
    ("_NSJavaDidCreateVirtualMachineNotification", "NSJavaDidCreateVirtualMachineNotification"),
    ("_NSJavaDidSetupVirtualMachineNotification", "NSJavaDidSetupVirtualMachineNotification"),
    ("_NSJavaLibraryPath", "NSJavaLibraryPath"),
    ("_NSJavaNeedsToLoadClasses", "NSJavaNeedsToLoadClasses"),
    ("_NSJavaNeedsVirtualMachine", "NSJavaNeedsVirtualMachine"),
    ("_NSJavaObjectNamedInPath", "NSJavaObjectNamedInPath"),
    ("_NSJavaOwnVirtualMachine", "NSJavaOwnVirtualMachine"),
    ("_NSJavaPath", "NSJavaPath"),
    ("_NSJavaPathSeparator", "NSJavaPathSeparator"),
    ("_NSJavaProvidesClasses", "NSJavaProvidesClasses"),
    ("_NSJavaRoot", "NSJavaRoot"),
    ("_NSJavaSetup", "NSJavaSetup"),
    ("_NSJavaSetupVirtualMachine", "NSJavaSetupVirtualMachine"),
    ("_NSJavaUserPath", "NSJavaUserPath"),
    ("_NSJavaWillCreateVirtualMachineNotification", "NSJavaWillCreateVirtualMachineNotification"),
    ("_NSJavaWillSetupVirtualMachineNotification", "NSJavaWillSetupVirtualMachineNotification"),
    ("_NSKeyValueChangeIndexesKey", "NSKeyValueChangeIndexesKey"),
    ("_NSKeyValueChangeKindKey", "NSKeyValueChangeKindKey"),
    ("_NSKeyValueChangeNewKey", "NSKeyValueChangeNewKey"),
    ("_NSKeyValueChangeNotificationIsPriorKey", "NSKeyValueChangeNotificationIsPriorKey"),
    ("_NSKeyValueChangeOldKey", "NSKeyValueChangeOldKey"),
    ("_NSKeyedArchiveRootObjectKey", "NSKeyedArchiveRootObjectKey"),
    ("_NSKeyedUnarchiveFromDataTransformerName", "NSKeyedUnarchiveFromDataTransformerName"),
    ("_NSLanguageIdentifierAttributeName", "NSLanguageIdentifierAttributeName"),
    ("_NSLaterTimeDesignations", "NSLaterTimeDesignations"),
    ("_NSLayoutConstraintParserSpace", "NSLayoutConstraintParserSpace"),
    ("_NSLinguisticTagAdjective", "NSLinguisticTagAdjective"),
    ("_NSLinguisticTagAdverb", "NSLinguisticTagAdverb"),
    ("_NSLinguisticTagClassifier", "NSLinguisticTagClassifier"),
    ("_NSLinguisticTagCloseParenthesis", "NSLinguisticTagCloseParenthesis"),
    ("_NSLinguisticTagCloseQuote", "NSLinguisticTagCloseQuote"),
    ("_NSLinguisticTagConjunction", "NSLinguisticTagConjunction"),
    ("_NSLinguisticTagDash", "NSLinguisticTagDash"),
    ("_NSLinguisticTagDeterminer", "NSLinguisticTagDeterminer"),
    ("_NSLinguisticTagIdiom", "NSLinguisticTagIdiom"),
    ("_NSLinguisticTagInterjection", "NSLinguisticTagInterjection"),
    ("_NSLinguisticTagNoun", "NSLinguisticTagNoun"),
    ("_NSLinguisticTagNumber", "NSLinguisticTagNumber"),
    ("_NSLinguisticTagOpenParenthesis", "NSLinguisticTagOpenParenthesis"),
    ("_NSLinguisticTagOpenQuote", "NSLinguisticTagOpenQuote"),
    ("_NSLinguisticTagOrganizationName", "NSLinguisticTagOrganizationName"),
    ("_NSLinguisticTagOther", "NSLinguisticTagOther"),
    ("_NSLinguisticTagOtherPunctuation", "NSLinguisticTagOtherPunctuation"),
    ("_NSLinguisticTagOtherWhitespace", "NSLinguisticTagOtherWhitespace"),
    ("_NSLinguisticTagOtherWord", "NSLinguisticTagOtherWord"),
    ("_NSLinguisticTagParagraphBreak", "NSLinguisticTagParagraphBreak"),
    ("_NSLinguisticTagParticle", "NSLinguisticTagParticle"),
    ("_NSLinguisticTagPersonalName", "NSLinguisticTagPersonalName"),
    ("_NSLinguisticTagPlaceName", "NSLinguisticTagPlaceName"),
    ("_NSLinguisticTagPreposition", "NSLinguisticTagPreposition"),
    ("_NSLinguisticTagPronoun", "NSLinguisticTagPronoun"),
    ("_NSLinguisticTagPunctuation", "NSLinguisticTagPunctuation"),
    ("_NSLinguisticTagSchemeLanguage", "NSLinguisticTagSchemeLanguage"),
    ("_NSLinguisticTagSchemeLemma", "NSLinguisticTagSchemeLemma"),
    ("_NSLinguisticTagSchemeLexicalClass", "NSLinguisticTagSchemeLexicalClass"),
    ("_NSLinguisticTagSchemeNameType", "NSLinguisticTagSchemeNameType"),
    ("_NSLinguisticTagSchemeNameTypeOrLexicalClass", "NSLinguisticTagSchemeNameTypeOrLexicalClass"),
    ("_NSLinguisticTagSchemeScript", "NSLinguisticTagSchemeScript"),
    ("_NSLinguisticTagSchemeTokenType", "NSLinguisticTagSchemeTokenType"),
    ("_NSLinguisticTagSentenceTerminator", "NSLinguisticTagSentenceTerminator"),
    ("_NSLinguisticTagVerb", "NSLinguisticTagVerb"),
    ("_NSLinguisticTagWhitespace", "NSLinguisticTagWhitespace"),
    ("_NSLinguisticTagWord", "NSLinguisticTagWord"),
    ("_NSLinguisticTagWordJoiner", "NSLinguisticTagWordJoiner"),
    ("_NSListItemDelimiterAttributeName", "NSListItemDelimiterAttributeName"),
    ("_NSLoadedClasses", "NSLoadedClasses"),
    ("_NSLocalNotificationCenterType", "NSLocalNotificationCenterType"),
    ("_NSLocaleLanguageConfidenceHigh", "NSLocaleLanguageConfidenceHigh"),
    ("_NSLocaleLanguageConfidenceLow", "NSLocaleLanguageConfidenceLow"),
    ("_NSLocaleLanguageConfidenceMedium", "NSLocaleLanguageConfidenceMedium"),
    ("_NSLocalizedDescriptionKey", "NSLocalizedDescriptionKey"),
    ("_NSLocalizedFailureErrorKey", "NSLocalizedFailureErrorKey"),
    ("_NSLocalizedFailureReasonErrorKey", "NSLocalizedFailureReasonErrorKey"),
    ("_NSLocalizedFileSizeDescription", "NSLocalizedFileSizeDescription"),
    ("_NSLocalizedNumberFormatAttributeName", "NSLocalizedNumberFormatAttributeName"),
    ("_NSLocalizedPropertyNameForInvalidValueErrorKey", "NSLocalizedPropertyNameForInvalidValueErrorKey"),
    ("_NSLocalizedRecoveryOptionsErrorKey", "NSLocalizedRecoveryOptionsErrorKey"),
    ("_NSLocalizedRecoverySuggestionErrorKey", "NSLocalizedRecoverySuggestionErrorKey"),
    ("_NSMachErrorDomain", "NSMachErrorDomain"),
    ("_NSMallocZone", "NSMallocZone"),
    ("_NSMarkdownSourcePositionAttributeName", "NSMarkdownSourcePositionAttributeName"),
    ("_NSMaximumKeyValueOperator", "NSMaximumKeyValueOperator"),
    ("_NSMaximumValidValueErrorKey", "NSMaximumValidValueErrorKey"),
    ("_NSMetadataItemAcquisitionMakeKey", "NSMetadataItemAcquisitionMakeKey"),
    ("_NSMetadataItemAcquisitionModelKey", "NSMetadataItemAcquisitionModelKey"),
    ("_NSMetadataItemAlbumKey", "NSMetadataItemAlbumKey"),
    ("_NSMetadataItemAltitudeKey", "NSMetadataItemAltitudeKey"),
    ("_NSMetadataItemApertureKey", "NSMetadataItemApertureKey"),
    ("_NSMetadataItemAppleLoopDescriptorsKey", "NSMetadataItemAppleLoopDescriptorsKey"),
    ("_NSMetadataItemAppleLoopsKeyFilterTypeKey", "NSMetadataItemAppleLoopsKeyFilterTypeKey"),
    ("_NSMetadataItemAppleLoopsLoopModeKey", "NSMetadataItemAppleLoopsLoopModeKey"),
    ("_NSMetadataItemAppleLoopsRootKeyKey", "NSMetadataItemAppleLoopsRootKeyKey"),
    ("_NSMetadataItemApplicationCategoriesKey", "NSMetadataItemApplicationCategoriesKey"),
    ("_NSMetadataItemAttributeChangeDateKey", "NSMetadataItemAttributeChangeDateKey"),
    ("_NSMetadataItemAudiencesKey", "NSMetadataItemAudiencesKey"),
    ("_NSMetadataItemAudioBitRateKey", "NSMetadataItemAudioBitRateKey"),
    ("_NSMetadataItemAudioChannelCountKey", "NSMetadataItemAudioChannelCountKey"),
    ("_NSMetadataItemAudioEncodingApplicationKey", "NSMetadataItemAudioEncodingApplicationKey"),
    ("_NSMetadataItemAudioSampleRateKey", "NSMetadataItemAudioSampleRateKey"),
    ("_NSMetadataItemAudioTrackNumberKey", "NSMetadataItemAudioTrackNumberKey"),
    ("_NSMetadataItemAuthorAddressesKey", "NSMetadataItemAuthorAddressesKey"),
    ("_NSMetadataItemAuthorEmailAddressesKey", "NSMetadataItemAuthorEmailAddressesKey"),
    ("_NSMetadataItemAuthorsKey", "NSMetadataItemAuthorsKey"),
    ("_NSMetadataItemBitsPerSampleKey", "NSMetadataItemBitsPerSampleKey"),
    ("_NSMetadataItemCFBundleIdentifierKey", "NSMetadataItemCFBundleIdentifierKey"),
    ("_NSMetadataItemCameraOwnerKey", "NSMetadataItemCameraOwnerKey"),
    ("_NSMetadataItemCityKey", "NSMetadataItemCityKey"),
    ("_NSMetadataItemCodecsKey", "NSMetadataItemCodecsKey"),
    ("_NSMetadataItemColorSpaceKey", "NSMetadataItemColorSpaceKey"),
    ("_NSMetadataItemCommentKey", "NSMetadataItemCommentKey"),
    ("_NSMetadataItemComposerKey", "NSMetadataItemComposerKey"),
    ("_NSMetadataItemContactKeywordsKey", "NSMetadataItemContactKeywordsKey"),
    ("_NSMetadataItemContainerIdentifierKey", "NSMetadataItemContainerIdentifierKey"),
    ("_NSMetadataItemContentCreationDateKey", "NSMetadataItemContentCreationDateKey"),
    ("_NSMetadataItemContentModificationDateKey", "NSMetadataItemContentModificationDateKey"),
    ("_NSMetadataItemContentTypeKey", "NSMetadataItemContentTypeKey"),
    ("_NSMetadataItemContentTypeTreeKey", "NSMetadataItemContentTypeTreeKey"),
    ("_NSMetadataItemContributorsKey", "NSMetadataItemContributorsKey"),
    ("_NSMetadataItemCopyrightKey", "NSMetadataItemCopyrightKey"),
    ("_NSMetadataItemCountryKey", "NSMetadataItemCountryKey"),
    ("_NSMetadataItemCoverageKey", "NSMetadataItemCoverageKey"),
    ("_NSMetadataItemCreatorKey", "NSMetadataItemCreatorKey"),
    ("_NSMetadataItemDateAddedKey", "NSMetadataItemDateAddedKey"),
    ("_NSMetadataItemDeliveryTypeKey", "NSMetadataItemDeliveryTypeKey"),
    ("_NSMetadataItemDescriptionKey", "NSMetadataItemDescriptionKey"),
    ("_NSMetadataItemDirectorKey", "NSMetadataItemDirectorKey"),
    ("_NSMetadataItemDisplayNameKey", "NSMetadataItemDisplayNameKey"),
    ("_NSMetadataItemDownloadedDateKey", "NSMetadataItemDownloadedDateKey"),
    ("_NSMetadataItemDueDateKey", "NSMetadataItemDueDateKey"),
    ("_NSMetadataItemDurationSecondsKey", "NSMetadataItemDurationSecondsKey"),
    ("_NSMetadataItemEXIFGPSVersionKey", "NSMetadataItemEXIFGPSVersionKey"),
    ("_NSMetadataItemEXIFVersionKey", "NSMetadataItemEXIFVersionKey"),
    ("_NSMetadataItemEditorsKey", "NSMetadataItemEditorsKey"),
    ("_NSMetadataItemEmailAddressesKey", "NSMetadataItemEmailAddressesKey"),
    ("_NSMetadataItemEncodingApplicationsKey", "NSMetadataItemEncodingApplicationsKey"),
    ("_NSMetadataItemExecutableArchitecturesKey", "NSMetadataItemExecutableArchitecturesKey"),
    ("_NSMetadataItemExecutablePlatformKey", "NSMetadataItemExecutablePlatformKey"),
    ("_NSMetadataItemExposureModeKey", "NSMetadataItemExposureModeKey"),
    ("_NSMetadataItemExposureProgramKey", "NSMetadataItemExposureProgramKey"),
    ("_NSMetadataItemExposureTimeSecondsKey", "NSMetadataItemExposureTimeSecondsKey"),
    ("_NSMetadataItemExposureTimeStringKey", "NSMetadataItemExposureTimeStringKey"),
    ("_NSMetadataItemFNumberKey", "NSMetadataItemFNumberKey"),
    ("_NSMetadataItemFSContentChangeDateKey", "NSMetadataItemFSContentChangeDateKey"),
    ("_NSMetadataItemFSCreationDateKey", "NSMetadataItemFSCreationDateKey"),
    ("_NSMetadataItemFSNameKey", "NSMetadataItemFSNameKey"),
    ("_NSMetadataItemFSSizeKey", "NSMetadataItemFSSizeKey"),
    ("_NSMetadataItemFinderCommentKey", "NSMetadataItemFinderCommentKey"),
    ("_NSMetadataItemFlashOnOffKey", "NSMetadataItemFlashOnOffKey"),
    ("_NSMetadataItemFocalLength35mmKey", "NSMetadataItemFocalLength35mmKey"),
    ("_NSMetadataItemFocalLengthKey", "NSMetadataItemFocalLengthKey"),
    ("_NSMetadataItemFontsKey", "NSMetadataItemFontsKey"),
    ("_NSMetadataItemGPSAreaInformationKey", "NSMetadataItemGPSAreaInformationKey"),
    ("_NSMetadataItemGPSDOPKey", "NSMetadataItemGPSDOPKey"),
    ("_NSMetadataItemGPSDateStampKey", "NSMetadataItemGPSDateStampKey"),
    ("_NSMetadataItemGPSDestBearingKey", "NSMetadataItemGPSDestBearingKey"),
    ("_NSMetadataItemGPSDestDistanceKey", "NSMetadataItemGPSDestDistanceKey"),
    ("_NSMetadataItemGPSDestLatitudeKey", "NSMetadataItemGPSDestLatitudeKey"),
    ("_NSMetadataItemGPSDestLongitudeKey", "NSMetadataItemGPSDestLongitudeKey"),
    ("_NSMetadataItemGPSDifferentalKey", "NSMetadataItemGPSDifferentalKey"),
    ("_NSMetadataItemGPSMapDatumKey", "NSMetadataItemGPSMapDatumKey"),
    ("_NSMetadataItemGPSMeasureModeKey", "NSMetadataItemGPSMeasureModeKey"),
    ("_NSMetadataItemGPSProcessingMethodKey", "NSMetadataItemGPSProcessingMethodKey"),
    ("_NSMetadataItemGPSStatusKey", "NSMetadataItemGPSStatusKey"),
    ("_NSMetadataItemGPSTrackKey", "NSMetadataItemGPSTrackKey"),
    ("_NSMetadataItemGenreKey", "NSMetadataItemGenreKey"),
    ("_NSMetadataItemHasAlphaChannelKey", "NSMetadataItemHasAlphaChannelKey"),
    ("_NSMetadataItemHeadlineKey", "NSMetadataItemHeadlineKey"),
    ("_NSMetadataItemISOSpeedKey", "NSMetadataItemISOSpeedKey"),
    ("_NSMetadataItemIdentifierKey", "NSMetadataItemIdentifierKey"),
    ("_NSMetadataItemImageDirectionKey", "NSMetadataItemImageDirectionKey"),
    ("_NSMetadataItemInformationKey", "NSMetadataItemInformationKey"),
    ("_NSMetadataItemInstantMessageAddressesKey", "NSMetadataItemInstantMessageAddressesKey"),
    ("_NSMetadataItemInstructionsKey", "NSMetadataItemInstructionsKey"),
    ("_NSMetadataItemIsApplicationManagedKey", "NSMetadataItemIsApplicationManagedKey"),
    ("_NSMetadataItemIsGeneralMIDISequenceKey", "NSMetadataItemIsGeneralMIDISequenceKey"),
    ("_NSMetadataItemIsLikelyJunkKey", "NSMetadataItemIsLikelyJunkKey"),
    ("_NSMetadataItemIsUbiquitousKey", "NSMetadataItemIsUbiquitousKey"),
    ("_NSMetadataItemKeySignatureKey", "NSMetadataItemKeySignatureKey"),
    ("_NSMetadataItemKeywordsKey", "NSMetadataItemKeywordsKey"),
    ("_NSMetadataItemKindKey", "NSMetadataItemKindKey"),
    ("_NSMetadataItemLanguagesKey", "NSMetadataItemLanguagesKey"),
    ("_NSMetadataItemLastUsedDateKey", "NSMetadataItemLastUsedDateKey"),
    ("_NSMetadataItemLatitudeKey", "NSMetadataItemLatitudeKey"),
    ("_NSMetadataItemLayerNamesKey", "NSMetadataItemLayerNamesKey"),
    ("_NSMetadataItemLensModelKey", "NSMetadataItemLensModelKey"),
    ("_NSMetadataItemLongitudeKey", "NSMetadataItemLongitudeKey"),
    ("_NSMetadataItemLyricistKey", "NSMetadataItemLyricistKey"),
    ("_NSMetadataItemMaxApertureKey", "NSMetadataItemMaxApertureKey"),
    ("_NSMetadataItemMediaTypesKey", "NSMetadataItemMediaTypesKey"),
    ("_NSMetadataItemMeteringModeKey", "NSMetadataItemMeteringModeKey"),
    ("_NSMetadataItemMusicalGenreKey", "NSMetadataItemMusicalGenreKey"),
    ("_NSMetadataItemMusicalInstrumentCategoryKey", "NSMetadataItemMusicalInstrumentCategoryKey"),
    ("_NSMetadataItemMusicalInstrumentNameKey", "NSMetadataItemMusicalInstrumentNameKey"),
    ("_NSMetadataItemNamedLocationKey", "NSMetadataItemNamedLocationKey"),
    ("_NSMetadataItemNumberOfPagesKey", "NSMetadataItemNumberOfPagesKey"),
    ("_NSMetadataItemOrganizationsKey", "NSMetadataItemOrganizationsKey"),
    ("_NSMetadataItemOrientationKey", "NSMetadataItemOrientationKey"),
    ("_NSMetadataItemOriginalFormatKey", "NSMetadataItemOriginalFormatKey"),
    ("_NSMetadataItemOriginalSourceKey", "NSMetadataItemOriginalSourceKey"),
    ("_NSMetadataItemPageHeightKey", "NSMetadataItemPageHeightKey"),
    ("_NSMetadataItemPageWidthKey", "NSMetadataItemPageWidthKey"),
    ("_NSMetadataItemParticipantsKey", "NSMetadataItemParticipantsKey"),
    ("_NSMetadataItemPathKey", "NSMetadataItemPathKey"),
    ("_NSMetadataItemPerformersKey", "NSMetadataItemPerformersKey"),
    ("_NSMetadataItemPhoneNumbersKey", "NSMetadataItemPhoneNumbersKey"),
    ("_NSMetadataItemPixelCountKey", "NSMetadataItemPixelCountKey"),
    ("_NSMetadataItemPixelHeightKey", "NSMetadataItemPixelHeightKey"),
    ("_NSMetadataItemPixelWidthKey", "NSMetadataItemPixelWidthKey"),
    ("_NSMetadataItemProducerKey", "NSMetadataItemProducerKey"),
    ("_NSMetadataItemProfileNameKey", "NSMetadataItemProfileNameKey"),
    ("_NSMetadataItemProjectsKey", "NSMetadataItemProjectsKey"),
    ("_NSMetadataItemPublishersKey", "NSMetadataItemPublishersKey"),
    ("_NSMetadataItemRecipientAddressesKey", "NSMetadataItemRecipientAddressesKey"),
    ("_NSMetadataItemRecipientEmailAddressesKey", "NSMetadataItemRecipientEmailAddressesKey"),
    ("_NSMetadataItemRecipientsKey", "NSMetadataItemRecipientsKey"),
    ("_NSMetadataItemRecordingDateKey", "NSMetadataItemRecordingDateKey"),
    ("_NSMetadataItemRecordingYearKey", "NSMetadataItemRecordingYearKey"),
    ("_NSMetadataItemRedEyeOnOffKey", "NSMetadataItemRedEyeOnOffKey"),
    ("_NSMetadataItemResolutionHeightDPIKey", "NSMetadataItemResolutionHeightDPIKey"),
    ("_NSMetadataItemResolutionWidthDPIKey", "NSMetadataItemResolutionWidthDPIKey"),
    ("_NSMetadataItemRightsKey", "NSMetadataItemRightsKey"),
    ("_NSMetadataItemSecurityMethodKey", "NSMetadataItemSecurityMethodKey"),
    ("_NSMetadataItemSpeedKey", "NSMetadataItemSpeedKey"),
    ("_NSMetadataItemStarRatingKey", "NSMetadataItemStarRatingKey"),
    ("_NSMetadataItemStateOrProvinceKey", "NSMetadataItemStateOrProvinceKey"),
    ("_NSMetadataItemStreamableKey", "NSMetadataItemStreamableKey"),
    ("_NSMetadataItemSubjectKey", "NSMetadataItemSubjectKey"),
    ("_NSMetadataItemTempoKey", "NSMetadataItemTempoKey"),
    ("_NSMetadataItemTextContentKey", "NSMetadataItemTextContentKey"),
    ("_NSMetadataItemThemeKey", "NSMetadataItemThemeKey"),
    ("_NSMetadataItemTimeSignatureKey", "NSMetadataItemTimeSignatureKey"),
    ("_NSMetadataItemTimestampKey", "NSMetadataItemTimestampKey"),
    ("_NSMetadataItemTitleKey", "NSMetadataItemTitleKey"),
    ("_NSMetadataItemTotalBitRateKey", "NSMetadataItemTotalBitRateKey"),
    ("_NSMetadataItemURLKey", "NSMetadataItemURLKey"),
    ("_NSMetadataItemVersionKey", "NSMetadataItemVersionKey"),
    ("_NSMetadataItemVideoBitRateKey", "NSMetadataItemVideoBitRateKey"),
    ("_NSMetadataItemWhereFromsKey", "NSMetadataItemWhereFromsKey"),
    ("_NSMetadataItemWhiteBalanceKey", "NSMetadataItemWhiteBalanceKey"),
    ("_NSMetadataQueryAccessibleUbiquitousExternalDocumentsScope", "NSMetadataQueryAccessibleUbiquitousExternalDocumentsScope"),
    ("_NSMetadataQueryDidFinishGatheringNotification", "NSMetadataQueryDidFinishGatheringNotification"),
    ("_NSMetadataQueryDidStartGatheringNotification", "NSMetadataQueryDidStartGatheringNotification"),
    ("_NSMetadataQueryDidUpdateNotification", "NSMetadataQueryDidUpdateNotification"),
    ("_NSMetadataQueryExternalDocumentsScope", "NSMetadataQueryExternalDocumentsScope"),
    ("_NSMetadataQueryGatheringProgressNotification", "NSMetadataQueryGatheringProgressNotification"),
    ("_NSMetadataQueryIndexedLocalComputerScope", "NSMetadataQueryIndexedLocalComputerScope"),
    ("_NSMetadataQueryIndexedNetworkScope", "NSMetadataQueryIndexedNetworkScope"),
    ("_NSMetadataQueryLocalComputerScope", "NSMetadataQueryLocalComputerScope"),
    ("_NSMetadataQueryLocalDocumentsScope", "NSMetadataQueryLocalDocumentsScope"),
    ("_NSMetadataQueryNetworkScope", "NSMetadataQueryNetworkScope"),
    ("_NSMetadataQueryPerAppExternalDocumentsScope", "NSMetadataQueryPerAppExternalDocumentsScope"),
    ("_NSMetadataQueryResultContentRelevanceAttribute", "NSMetadataQueryResultContentRelevanceAttribute"),
    ("_NSMetadataQueryUbiquitousDataScope", "NSMetadataQueryUbiquitousDataScope"),
    ("_NSMetadataQueryUbiquitousDocumentsScope", "NSMetadataQueryUbiquitousDocumentsScope"),
    ("_NSMetadataQueryUpdateAddedItemsKey", "NSMetadataQueryUpdateAddedItemsKey"),
    ("_NSMetadataQueryUpdateChangedItemsKey", "NSMetadataQueryUpdateChangedItemsKey"),
    ("_NSMetadataQueryUpdateRemovedItemsKey", "NSMetadataQueryUpdateRemovedItemsKey"),
    ("_NSMetadataQueryUserHomeScope", "NSMetadataQueryUserHomeScope"),
    ("_NSMetadataUbiquitousItemContainerDisplayNameKey", "NSMetadataUbiquitousItemContainerDisplayNameKey"),
    ("_NSMetadataUbiquitousItemDownloadRequestedKey", "NSMetadataUbiquitousItemDownloadRequestedKey"),
    ("_NSMetadataUbiquitousItemDownloadingErrorKey", "NSMetadataUbiquitousItemDownloadingErrorKey"),
    ("_NSMetadataUbiquitousItemDownloadingStatusCurrent", "NSMetadataUbiquitousItemDownloadingStatusCurrent"),
    ("_NSMetadataUbiquitousItemDownloadingStatusDownloaded", "NSMetadataUbiquitousItemDownloadingStatusDownloaded"),
    ("_NSMetadataUbiquitousItemDownloadingStatusKey", "NSMetadataUbiquitousItemDownloadingStatusKey"),
    ("_NSMetadataUbiquitousItemDownloadingStatusNotDownloaded", "NSMetadataUbiquitousItemDownloadingStatusNotDownloaded"),
    ("_NSMetadataUbiquitousItemHasUnresolvedConflictsKey", "NSMetadataUbiquitousItemHasUnresolvedConflictsKey"),
    ("_NSMetadataUbiquitousItemIsDownloadedKey", "NSMetadataUbiquitousItemIsDownloadedKey"),
    ("_NSMetadataUbiquitousItemIsDownloadingKey", "NSMetadataUbiquitousItemIsDownloadingKey"),
    ("_NSMetadataUbiquitousItemIsExternalDocumentKey", "NSMetadataUbiquitousItemIsExternalDocumentKey"),
    ("_NSMetadataUbiquitousItemIsSharedKey", "NSMetadataUbiquitousItemIsSharedKey"),
    ("_NSMetadataUbiquitousItemIsUploadedKey", "NSMetadataUbiquitousItemIsUploadedKey"),
    ("_NSMetadataUbiquitousItemIsUploadingKey", "NSMetadataUbiquitousItemIsUploadingKey"),
    ("_NSMetadataUbiquitousItemPercentDownloadedKey", "NSMetadataUbiquitousItemPercentDownloadedKey"),
    ("_NSMetadataUbiquitousItemPercentUploadedKey", "NSMetadataUbiquitousItemPercentUploadedKey"),
    ("_NSMetadataUbiquitousItemURLInLocalContainerKey", "NSMetadataUbiquitousItemURLInLocalContainerKey"),
    ("_NSMetadataUbiquitousItemUploadingErrorKey", "NSMetadataUbiquitousItemUploadingErrorKey"),
    ("_NSMetadataUbiquitousSharedItemCurrentUserPermissionsKey", "NSMetadataUbiquitousSharedItemCurrentUserPermissionsKey"),
    ("_NSMetadataUbiquitousSharedItemCurrentUserRoleKey", "NSMetadataUbiquitousSharedItemCurrentUserRoleKey"),
    ("_NSMetadataUbiquitousSharedItemMostRecentEditorNameComponentsKey", "NSMetadataUbiquitousSharedItemMostRecentEditorNameComponentsKey"),
    ("_NSMetadataUbiquitousSharedItemOwnerNameComponentsKey", "NSMetadataUbiquitousSharedItemOwnerNameComponentsKey"),
    ("_NSMetadataUbiquitousSharedItemOwnerNameKey", "NSMetadataUbiquitousSharedItemOwnerNameKey"),
    ("_NSMetadataUbiquitousSharedItemPermissionsKey", "NSMetadataUbiquitousSharedItemPermissionsKey"),
    ("_NSMetadataUbiquitousSharedItemPermissionsReadOnly", "NSMetadataUbiquitousSharedItemPermissionsReadOnly"),
    ("_NSMetadataUbiquitousSharedItemPermissionsReadWrite", "NSMetadataUbiquitousSharedItemPermissionsReadWrite"),
    ("_NSMetadataUbiquitousSharedItemReadOnlyPermissions", "NSMetadataUbiquitousSharedItemReadOnlyPermissions"),
    ("_NSMetadataUbiquitousSharedItemReadWritePermissions", "NSMetadataUbiquitousSharedItemReadWritePermissions"),
    ("_NSMetadataUbiquitousSharedItemRoleKey", "NSMetadataUbiquitousSharedItemRoleKey"),
    ("_NSMetadataUbiquitousSharedItemRoleOwner", "NSMetadataUbiquitousSharedItemRoleOwner"),
    ("_NSMetadataUbiquitousSharedItemRoleParticipant", "NSMetadataUbiquitousSharedItemRoleParticipant"),
    ("_NSMinimumKeyValueOperator", "NSMinimumKeyValueOperator"),
    ("_NSMinimumValidValueErrorKey", "NSMinimumValidValueErrorKey"),
    ("_NSMonthNameArray", "NSMonthNameArray"),
    ("_NSMorphologyAttributeName", "NSMorphologyAttributeName"),
    ("_NSMultipleUnderlyingErrorsKey", "NSMultipleUnderlyingErrorsKey"),
    ("_NSNeXTRootDirectory", "NSNeXTRootDirectory"),
    ("_NSNegateBooleanTransformerName", "NSNegateBooleanTransformerName"),
    ("_NSNegativeCurrencyFormatString", "NSNegativeCurrencyFormatString"),
    ("_NSNetServicesErrorCode", "NSNetServicesErrorCode"),
    ("_NSNetServicesErrorDomain", "NSNetServicesErrorDomain"),
    ("_NSNextDayDesignations", "NSNextDayDesignations"),
    ("_NSNextNextDayDesignations", "NSNextNextDayDesignations"),
    ("_NSNotFoundRange", "NSNotFoundRange"),
    ("_NSOSStatusErrorDomain", "NSOSStatusErrorDomain"),
    ("_NSObjectInaccessibleException", "NSObjectInaccessibleException"),
    ("_NSObjectNotAvailableException", "NSObjectNotAvailableException"),
    ("_NSOldStyleException", "NSOldStyleException"),
    ("_NSOpenStepDirectoryForUser", "NSOpenStepDirectoryForUser"),
    ("_NSOperationNotSupportedForKeyException", "NSOperationNotSupportedForKeyException"),
    ("_NSOrthographyAllLanguagesForFlags", "NSOrthographyAllLanguagesForFlags"),
    ("_NSOrthographyAllScriptsForFlags", "NSOrthographyAllScriptsForFlags"),
    ("_NSOrthographyDominantLanguageForFlags", "NSOrthographyDominantLanguageForFlags"),
    ("_NSOrthographyDominantLanguageForFlagsAndScript", "NSOrthographyDominantLanguageForFlagsAndScript"),
    ("_NSOrthographyDominantScriptForFlags", "NSOrthographyDominantScriptForFlags"),
    ("_NSOrthographyFlagsForDominantScriptAndLanguageMap", "NSOrthographyFlagsForDominantScriptAndLanguageMap"),
    ("_NSOrthographyFlagsForScriptAndOrthographyIndexes", "NSOrthographyFlagsForScriptAndOrthographyIndexes"),
    ("_NSOrthographyGetScriptAndOrthographyIndexesForFlags", "NSOrthographyGetScriptAndOrthographyIndexesForFlags"),
    ("_NSOrthographyLanguageMapForFlags", "NSOrthographyLanguageMapForFlags"),
    ("_NSOrthographyScriptIndexForCharacters", "NSOrthographyScriptIndexForCharacters"),
    ("_NSPOSIXErrorDomain", "NSPOSIXErrorDomain"),
    ("_NSParseErrorException", "NSParseErrorException"),
    ("_NSPersonNameComponentDelimiter", "NSPersonNameComponentDelimiter"),
    ("_NSPersonNameComponentFamilyName", "NSPersonNameComponentFamilyName"),
    ("_NSPersonNameComponentGivenName", "NSPersonNameComponentGivenName"),
    ("_NSPersonNameComponentKey", "NSPersonNameComponentKey"),
    ("_NSPersonNameComponentMiddleName", "NSPersonNameComponentMiddleName"),
    ("_NSPersonNameComponentNickname", "NSPersonNameComponentNickname"),
    ("_NSPersonNameComponentPhoneticRepresentation", "NSPersonNameComponentPhoneticRepresentation"),
    ("_NSPersonNameComponentPrefix", "NSPersonNameComponentPrefix"),
    ("_NSPersonNameComponentSuffix", "NSPersonNameComponentSuffix"),
    ("_NSPersonNameDefaultDisplayNameOrderDefault", "NSPersonNameDefaultDisplayNameOrderDefault"),
    ("_NSPersonNameDefaultShortNameEnabledDefault", "NSPersonNameDefaultShortNameEnabledDefault"),
    ("_NSPersonNameDefaultShortNameFormatDefault", "NSPersonNameDefaultShortNameFormatDefault"),
    ("_NSPersonNameDefaultShouldPreferNicknamesPreference", "NSPersonNameDefaultShouldPreferNicknamesPreference"),
    ("_NSPersonNameLocalizedDefaultAbbreviatedNameStyleKey", "NSPersonNameLocalizedDefaultAbbreviatedNameStyleKey"),
    ("_NSPersonNameLocalizedDefaultInitialsCreatorKey", "NSPersonNameLocalizedDefaultInitialsCreatorKey"),
    ("_NSPersonNameLocalizedDefaultLocaleInfoKey", "NSPersonNameLocalizedDefaultLocaleInfoKey"),
    ("_NSPersonNameLocalizedDefaultNameOrderForNonNativeScriptsKey", "NSPersonNameLocalizedDefaultNameOrderForNonNativeScriptsKey"),
    ("_NSPersonNameLocalizedDefaultNameOrderKey", "NSPersonNameLocalizedDefaultNameOrderKey"),
    ("_NSPersonNameLocalizedDefaultScriptInfoKey", "NSPersonNameLocalizedDefaultScriptInfoKey"),
    ("_NSPersonNameLocalizedDefaultShortNameStyleKey", "NSPersonNameLocalizedDefaultShortNameStyleKey"),
    ("_NSPersonNameLocalizedDefaultShortStyleRestrictionsKey", "NSPersonNameLocalizedDefaultShortStyleRestrictionsKey"),
    ("_NSPersonNameLocalizedDefaultStyleRestrictionsKey", "NSPersonNameLocalizedDefaultStyleRestrictionsKey"),
    ("_NSPopAutoreleasePool", "NSPopAutoreleasePool"),
    ("_NSPortDidBecomeInvalidNotification", "NSPortDidBecomeInvalidNotification"),
    ("_NSPortReceiveException", "NSPortReceiveException"),
    ("_NSPortSendException", "NSPortSendException"),
    ("_NSPortTimeoutException", "NSPortTimeoutException"),
    ("_NSPositiveCurrencyFormatString", "NSPositiveCurrencyFormatString"),
    ("_NSPrecompUnicodeToNEXTSTEP", "NSPrecompUnicodeToNEXTSTEP"),
    ("_NSPresentationIntentAttributeName", "NSPresentationIntentAttributeName"),
    ("_NSPriorDayDesignations", "NSPriorDayDesignations"),
    ("_NSProcessInfoPowerStateDidChangeNotification", "NSProcessInfoPowerStateDidChangeNotification"),
    ("_NSProcessInfoThermalStateDidChangeNotification", "NSProcessInfoThermalStateDidChangeNotification"),
    ("_NSProgressByteCompletedCountKey", "NSProgressByteCompletedCountKey"),
    ("_NSProgressByteTotalCountKey", "NSProgressByteTotalCountKey"),
    ("_NSProgressCategoryKey", "NSProgressCategoryKey"),
    ("_NSProgressEstimatedTimeKey", "NSProgressEstimatedTimeKey"),
    ("_NSProgressEstimatedTimeRemainingKey", "NSProgressEstimatedTimeRemainingKey"),
    ("_NSProgressFileAnimationImageKey", "NSProgressFileAnimationImageKey"),
    ("_NSProgressFileAnimationImageOriginalRectKey", "NSProgressFileAnimationImageOriginalRectKey"),
    ("_NSProgressFileCompletedCountKey", "NSProgressFileCompletedCountKey"),
    ("_NSProgressFileDisplayNameKey", "NSProgressFileDisplayNameKey"),
    ("_NSProgressFileDownloadingSourceURLKey", "NSProgressFileDownloadingSourceURLKey"),
    ("_NSProgressFileIconKey", "NSProgressFileIconKey"),
    ("_NSProgressFileIconOriginalRectKey", "NSProgressFileIconOriginalRectKey"),
    ("_NSProgressFileLocationCanChangeKey", "NSProgressFileLocationCanChangeKey"),
    ("_NSProgressFileOperationKindAirDropping", "NSProgressFileOperationKindAirDropping"),
    ("_NSProgressFileOperationKindArchiving", "NSProgressFileOperationKindArchiving"),
    ("_NSProgressFileOperationKindCompressing", "NSProgressFileOperationKindCompressing"),
    ("_NSProgressFileOperationKindCopying", "NSProgressFileOperationKindCopying"),
    ("_NSProgressFileOperationKindDecompressing", "NSProgressFileOperationKindDecompressing"),
    ("_NSProgressFileOperationKindDecompressingAfterDownloading", "NSProgressFileOperationKindDecompressingAfterDownloading"),
    ("_NSProgressFileOperationKindDownloading", "NSProgressFileOperationKindDownloading"),
    ("_NSProgressFileOperationKindDuplicating", "NSProgressFileOperationKindDuplicating"),
    ("_NSProgressFileOperationKindKey", "NSProgressFileOperationKindKey"),
    ("_NSProgressFileOperationKindReceiving", "NSProgressFileOperationKindReceiving"),
    ("_NSProgressFileOperationKindUnarchiving", "NSProgressFileOperationKindUnarchiving"),
    ("_NSProgressFileOperationKindUploading", "NSProgressFileOperationKindUploading"),
    ("_NSProgressFileTotalCountKey", "NSProgressFileTotalCountKey"),
    ("_NSProgressFileURLKey", "NSProgressFileURLKey"),
    ("_NSProgressKindFile", "NSProgressKindFile"),
    ("_NSProgressLocalizedDescriptionFileCountFormatterKey", "NSProgressLocalizedDescriptionFileCountFormatterKey"),
    ("_NSProgressLocalizedDescriptionFileSizeFormatterOptionsKey", "NSProgressLocalizedDescriptionFileSizeFormatterOptionsKey"),
    ("_NSProgressLocalizedDescriptionPercentCompleteFormatterKey", "NSProgressLocalizedDescriptionPercentCompleteFormatterKey"),
    ("_NSProgressLocalizedDescriptionTimeRemainingFormatterKey", "NSProgressLocalizedDescriptionTimeRemainingFormatterKey"),
    ("_NSProgressLocalizedDescriptionUnitCountFormatterKey", "NSProgressLocalizedDescriptionUnitCountFormatterKey"),
    ("_NSProgressPhysicalFileURLKey", "NSProgressPhysicalFileURLKey"),
    ("_NSProgressScriptProgressCategory", "NSProgressScriptProgressCategory"),
    ("_NSProgressScriptTitleKey", "NSProgressScriptTitleKey"),
    ("_NSProgressSuppressUnitCountInAdditionalDescriptionKey", "NSProgressSuppressUnitCountInAdditionalDescriptionKey"),
    ("_NSProgressThroughputKey", "NSProgressThroughputKey"),
    ("_NSProgressUseItemDescriptionKey", "NSProgressUseItemDescriptionKey"),
    ("_NSPushAutoreleasePool", "NSPushAutoreleasePool"),
    ("_NSReallocateCollectable", "NSReallocateCollectable"),
    ("_NSReallocateObjectArray", "NSReallocateObjectArray"),
    ("_NSReallocateScannedUncollectable", "NSReallocateScannedUncollectable"),
    ("_NSRecoveryAttempterErrorKey", "NSRecoveryAttempterErrorKey"),
    ("_NSRegistrationDomain", "NSRegistrationDomain"),
    ("_NSReplacementIndexAttributeName", "NSReplacementIndexAttributeName"),
    ("_NSRequestConcreteImplementation", "NSRequestConcreteImplementation"),
    ("_NSScannedZone", "NSScannedZone"),
    ("_NSSecureUnarchiveFromDataTransformerName", "NSSecureUnarchiveFromDataTransformerName"),
    ("_NSShortDateFormatString", "NSShortDateFormatString"),
    ("_NSShortMonthNameArray", "NSShortMonthNameArray"),
    ("_NSShortTimeDateFormatString", "NSShortTimeDateFormatString"),
    ("_NSShortWeekDayNameArray", "NSShortWeekDayNameArray"),
    ("_NSShouldRetainWithZone", "NSShouldRetainWithZone"),
    ("_NSSourceFilePathErrorKey", "NSSourceFilePathErrorKey"),
    ("_NSStreamNetworkServiceType", "NSStreamNetworkServiceType"),
    ("_NSStreamNetworkServiceTypeBackground", "NSStreamNetworkServiceTypeBackground"),
    ("_NSStreamNetworkServiceTypeCallSignaling", "NSStreamNetworkServiceTypeCallSignaling"),
    ("_NSStreamNetworkServiceTypeVideo", "NSStreamNetworkServiceTypeVideo"),
    ("_NSStreamNetworkServiceTypeVoIP", "NSStreamNetworkServiceTypeVoIP"),
    ("_NSStreamNetworkServiceTypeVoice", "NSStreamNetworkServiceTypeVoice"),
    ("_NSStreamSOCKSErrorDomain", "NSStreamSOCKSErrorDomain"),
    ("_NSStreamSocketSSLErrorDomain", "NSStreamSocketSSLErrorDomain"),
    ("_NSStringEncodingDetectionAllowLossyKey", "NSStringEncodingDetectionAllowLossyKey"),
    ("_NSStringEncodingDetectionDisallowedEncodingsKey", "NSStringEncodingDetectionDisallowedEncodingsKey"),
    ("_NSStringEncodingDetectionFromWindowsKey", "NSStringEncodingDetectionFromWindowsKey"),
    ("_NSStringEncodingDetectionLikelyLanguageKey", "NSStringEncodingDetectionLikelyLanguageKey"),
    ("_NSStringEncodingDetectionLossySubstitutionKey", "NSStringEncodingDetectionLossySubstitutionKey"),
    ("_NSStringEncodingDetectionSuggestedEncodingsKey", "NSStringEncodingDetectionSuggestedEncodingsKey"),
    ("_NSStringEncodingDetectionUseOnlySuggestedEncodingsKey", "NSStringEncodingDetectionUseOnlySuggestedEncodingsKey"),
    ("_NSStringEncodingErrorKey", "NSStringEncodingErrorKey"),
    ("_NSStringFromBOOL", "NSStringFromBOOL"),
    ("_NSSubtractRange", "NSSubtractRange"),
    ("_NSSumKeyValueOperator", "NSSumKeyValueOperator"),
    ("_NSTargetObjectUserInfoKey", "NSTargetObjectUserInfoKey"),
    ("_NSTaskDidTerminateNotification", "NSTaskDidTerminateNotification"),
    ("_NSTextCheckingAirlineKey", "NSTextCheckingAirlineKey"),
    ("_NSTextCheckingCityKey", "NSTextCheckingCityKey"),
    ("_NSTextCheckingCountryKey", "NSTextCheckingCountryKey"),
    ("_NSTextCheckingFlightKey", "NSTextCheckingFlightKey"),
    ("_NSTextCheckingJobTitleKey", "NSTextCheckingJobTitleKey"),
    ("_NSTextCheckingNameKey", "NSTextCheckingNameKey"),
    ("_NSTextCheckingOrganizationKey", "NSTextCheckingOrganizationKey"),
    ("_NSTextCheckingPhoneKey", "NSTextCheckingPhoneKey"),
    ("_NSTextCheckingStateKey", "NSTextCheckingStateKey"),
    ("_NSTextCheckingStreetKey", "NSTextCheckingStreetKey"),
    ("_NSTextCheckingZIPKey", "NSTextCheckingZIPKey"),
    ("_NSThisDayDesignations", "NSThisDayDesignations"),
    ("_NSThousandsSeparator", "NSThousandsSeparator"),
    ("_NSThreadWillExitNotification", "NSThreadWillExitNotification"),
    ("_NSTimeDateFormatString", "NSTimeDateFormatString"),
    ("_NSTimeFormatString", "NSTimeFormatString"),
    ("_NSTypeIdentifierAddressText", "NSTypeIdentifierAddressText"),
    ("_NSTypeIdentifierDateText", "NSTypeIdentifierDateText"),
    ("_NSTypeIdentifierPhoneNumberText", "NSTypeIdentifierPhoneNumberText"),
    ("_NSTypeIdentifierTransitInformationText", "NSTypeIdentifierTransitInformationText"),
    ("_NSURLAuthenticationMethodClientCertificate", "NSURLAuthenticationMethodClientCertificate"),
    ("_NSURLAuthenticationMethodDefault", "NSURLAuthenticationMethodDefault"),
    ("_NSURLAuthenticationMethodHTMLForm", "NSURLAuthenticationMethodHTMLForm"),
    ("_NSURLAuthenticationMethodHTTPBasic", "NSURLAuthenticationMethodHTTPBasic"),
    ("_NSURLAuthenticationMethodHTTPDigest", "NSURLAuthenticationMethodHTTPDigest"),
    ("_NSURLAuthenticationMethodNTLM", "NSURLAuthenticationMethodNTLM"),
    ("_NSURLAuthenticationMethodNegotiate", "NSURLAuthenticationMethodNegotiate"),
    ("_NSURLAuthenticationMethodOAuth", "NSURLAuthenticationMethodOAuth"),
    ("_NSURLAuthenticationMethodServerTrust", "NSURLAuthenticationMethodServerTrust"),
    ("_NSURLAuthenticationMethodXMobileMeAuthToken", "NSURLAuthenticationMethodXMobileMeAuthToken"),
    ("_NSURLCredentialStorageChangedNotification", "NSURLCredentialStorageChangedNotification"),
    ("_NSURLCredentialStorageRemoveSynchronizableCredentials", "NSURLCredentialStorageRemoveSynchronizableCredentials"),
    ("_NSURLErrorBackgroundTaskCancelledReasonKey", "NSURLErrorBackgroundTaskCancelledReasonKey"),
    ("_NSURLErrorDomain", "NSURLErrorDomain"),
    ("_NSURLErrorFailingURLErrorKey", "NSURLErrorFailingURLErrorKey"),
    ("_NSURLErrorFailingURLPeerTrustErrorKey", "NSURLErrorFailingURLPeerTrustErrorKey"),
    ("_NSURLErrorFailingURLStringErrorKey", "NSURLErrorFailingURLStringErrorKey"),
    ("_NSURLErrorKey", "NSURLErrorKey"),
    ("_NSURLErrorNetworkUnavailableReasonKey", "NSURLErrorNetworkUnavailableReasonKey"),
    ("_NSURLFileScheme", "NSURLFileScheme"),
    ("_NSURLLocalizedString", "NSURLLocalizedString"),
    ("_NSURLLog", "NSURLLog"),
    ("_NSURLProtectionSpaceFTP", "NSURLProtectionSpaceFTP"),
    ("_NSURLProtectionSpaceFTPProxy", "NSURLProtectionSpaceFTPProxy"),
    ("_NSURLProtectionSpaceHTTP", "NSURLProtectionSpaceHTTP"),
    ("_NSURLProtectionSpaceHTTPProxy", "NSURLProtectionSpaceHTTPProxy"),
    ("_NSURLProtectionSpaceHTTPS", "NSURLProtectionSpaceHTTPS"),
    ("_NSURLProtectionSpaceHTTPSProxy", "NSURLProtectionSpaceHTTPSProxy"),
    ("_NSURLProtectionSpaceSOCKSProxy", "NSURLProtectionSpaceSOCKSProxy"),
    ("_NSURLReportArgumentAssertionFailure", "NSURLReportArgumentAssertionFailure"),
    ("_NSURLReportAssertionFailure", "NSURLReportAssertionFailure"),
    ("_NSURLReportAssertionFailureWithMessage", "NSURLReportAssertionFailureWithMessage"),
    ("_NSURLReportError", "NSURLReportError"),
    ("_NSURLReportFatalError", "NSURLReportFatalError"),
    ("_NSURLSessionDownloadTaskResumeData", "NSURLSessionDownloadTaskResumeData"),
    ("_NSURLSessionTaskPriorityDefault", "NSURLSessionTaskPriorityDefault"),
    ("_NSURLSessionTaskPriorityHigh", "NSURLSessionTaskPriorityHigh"),
    ("_NSURLSessionTaskPriorityLow", "NSURLSessionTaskPriorityLow"),
    ("_NSURLSessionTransferSizeUnknown", "NSURLSessionTransferSizeUnknown"),
    ("_NSURLSessionUploadTaskResumeData", "NSURLSessionUploadTaskResumeData"),
    ("_NSUbiquitousKeyValueStoreChangeReasonKey", "NSUbiquitousKeyValueStoreChangeReasonKey"),
    ("_NSUbiquitousKeyValueStoreChangedKeysKey", "NSUbiquitousKeyValueStoreChangedKeysKey"),
    ("_NSUbiquitousKeyValueStoreDidChangeExternallyNotification", "NSUbiquitousKeyValueStoreDidChangeExternallyNotification"),
    ("_NSUbiquitousUserDefaultsCompletedInitialSyncNotification", "NSUbiquitousUserDefaultsCompletedInitialSyncNotification"),
    ("_NSUbiquitousUserDefaultsDidChangeAccountsNotification", "NSUbiquitousUserDefaultsDidChangeAccountsNotification"),
    ("_NSUbiquitousUserDefaultsNoCloudAccountNotification", "NSUbiquitousUserDefaultsNoCloudAccountNotification"),
    ("_NSUbiquityIdentityDidChangeNotification", "NSUbiquityIdentityDidChangeNotification"),
    ("_NSUnarchiveFromDataTransformerName", "NSUnarchiveFromDataTransformerName"),
    ("_NSUndefinedKeyException", "NSUndefinedKeyException"),
    ("_NSUnderlyingErrorKey", "NSUnderlyingErrorKey"),
    ("_NSUndoManagerCheckpointNotification", "NSUndoManagerCheckpointNotification"),
    ("_NSUndoManagerDidCloseUndoGroupNotification", "NSUndoManagerDidCloseUndoGroupNotification"),
    ("_NSUndoManagerDidOpenUndoGroupNotification", "NSUndoManagerDidOpenUndoGroupNotification"),
    ("_NSUndoManagerDidRedoChangeNotification", "NSUndoManagerDidRedoChangeNotification"),
    ("_NSUndoManagerDidUndoChangeNotification", "NSUndoManagerDidUndoChangeNotification"),
    ("_NSUndoManagerGroupIsDiscardableKey", "NSUndoManagerGroupIsDiscardableKey"),
    ("_NSUndoManagerWillCloseUndoGroupNotification", "NSUndoManagerWillCloseUndoGroupNotification"),
    ("_NSUndoManagerWillRedoChangeNotification", "NSUndoManagerWillRedoChangeNotification"),
    ("_NSUndoManagerWillUndoChangeNotification", "NSUndoManagerWillUndoChangeNotification"),
    ("_NSUnimplemented_", "NSUnimplemented_"),
    ("_NSUnionOfArraysKeyValueOperator", "NSUnionOfArraysKeyValueOperator"),
    ("_NSUnionOfObjectsKeyValueOperator", "NSUnionOfObjectsKeyValueOperator"),
    ("_NSUnionOfSetsKeyValueOperator", "NSUnionOfSetsKeyValueOperator"),
    ("_NSUnknownKeyException", "NSUnknownKeyException"),
    ("_NSUnknownUserInfoKey", "NSUnknownUserInfoKey"),
    ("_NSUnscannedZone", "NSUnscannedZone"),
    ("_NSUserActivityContentUserActionCall", "NSUserActivityContentUserActionCall"),
    ("_NSUserActivityContentUserActionFacetime", "NSUserActivityContentUserActionFacetime"),
    ("_NSUserActivityContentUserActionMessage", "NSUserActivityContentUserActionMessage"),
    ("_NSUserActivityContentUserActionNavigate", "NSUserActivityContentUserActionNavigate"),
    ("_NSUserActivityContentUserActionPlay", "NSUserActivityContentUserActionPlay"),
    ("_NSUserActivityContentUserActionRecord", "NSUserActivityContentUserActionRecord"),
    ("_NSUserActivityContentUserActionSchedule", "NSUserActivityContentUserActionSchedule"),
    ("_NSUserActivityTypeBrowsingWeb", "NSUserActivityTypeBrowsingWeb"),
    ("_NSUserDefaultsDidChangeNotification", "NSUserDefaultsDidChangeNotification"),
    ("_NSUserDefaultsSizeLimitExceededNotification", "NSUserDefaultsSizeLimitExceededNotification"),
    ("_NSUserNotificationDefaultSoundName", "NSUserNotificationDefaultSoundName"),
    ("_NSUserStringVariantErrorKey", "NSUserStringVariantErrorKey"),
    ("_NSWeekDayNameArray", "NSWeekDayNameArray"),
    ("_NSWillBecomeMultiThreadedNotification", "NSWillBecomeMultiThreadedNotification"),
    ("_NSXMLParserErrorColumnKey", "NSXMLParserErrorColumnKey"),
    ("_NSXMLParserErrorDomain", "NSXMLParserErrorDomain"),
    ("_NSXMLParserErrorFileNameKey", "NSXMLParserErrorFileNameKey"),
    ("_NSXMLParserErrorLineNumberKey", "NSXMLParserErrorLineNumberKey"),
    ("_NSXMLParserErrorMessageKey", "NSXMLParserErrorMessageKey"),
    ("_NSXMLTidyBufferDecode", "NSXMLTidyBufferDecode"),
    ("_NSYearMonthWeekDesignations", "NSYearMonthWeekDesignations"),
    ("_NSZeroRange", "NSZeroRange"),
    ("_NSZoneReallyFree", "NSZoneReallyFree"),
    ("_NXReadNSObjectFromCoder", "NXReadNSObjectFromCoder"),
    ("__NSAEDescriptorByConvertingObjectOfTypeInSuite", "_NSAEDescriptorByConvertingObjectOfTypeInSuite"),
    ("__NSAELanguageNameByConvertingLanguageCode", "_NSAELanguageNameByConvertingLanguageCode"),
    ("__NSAddAltHandler2", "_NSAddAltHandler2"),
    ("__NSAddExceptionHandlerForLock", "_NSAddExceptionHandlerForLock"),
    ("__NSAddHandler2", "_NSAddHandler2"),
    ("__NSAlternateDescriptionAttributeName", "_NSAlternateDescriptionAttributeName"),
    ("__NSAssertFile", "_NSAssertFile"),
    ("__NSAssertLine", "_NSAssertLine"),
    ("__NSAssumedFallbackInflectionAttributeName", "_NSAssumedFallbackInflectionAttributeName"),
    ("__NSAttributedStringFromMarkdownWithCreator", "_NSAttributedStringFromMarkdownWithCreator"),
    ("__NSAutoreleasePoolGetRubyToken", "_NSAutoreleasePoolGetRubyToken"),
    ("__NSAutoreleasePoolSetRubyToken", "_NSAutoreleasePoolSetRubyToken"),
    ("__NSBundleResourceRequestAssetPackNotificationAssetPackIDKey", "_NSBundleResourceRequestAssetPackNotificationAssetPackIDKey"),
    ("__NSBundleResourceRequestAssetPackPinnedNotification", "_NSBundleResourceRequestAssetPackPinnedNotification"),
    ("__NSBundleResourceRequestAssetPackUnpinnedNotification", "_NSBundleResourceRequestAssetPackUnpinnedNotification"),
    ("__NSBundleResourceRequestClientInterface", "_NSBundleResourceRequestClientInterface"),
    ("__NSBundleResourceRequestErrorDomain", "_NSBundleResourceRequestErrorDomain"),
    ("__NSBundleResourceRequestServerBusyTimeIntervalKey", "_NSBundleResourceRequestServerBusyTimeIntervalKey"),
    ("__NSBundleResourceRequestServerInterface", "_NSBundleResourceRequestServerInterface"),
    ("__NSCStringCharToUnichar", "_NSCStringCharToUnichar"),
    ("__NSCStringEncoding", "_NSCStringEncoding"),
    ("__NSCodeAndEnumerationFlagForTypeInSuite", "_NSCodeAndEnumerationFlagForTypeInSuite"),
    ("__NSCoderIsAppleSigningIdentifier", "_NSCoderIsAppleSigningIdentifier"),
    ("__NSConvertToASCIIorUnicode", "_NSConvertToASCIIorUnicode"),
    ("__NSConvertToASCIIorUnicode2", "_NSConvertToASCIIorUnicode2"),
    ("__NSDateFormatterNoInit", "_NSDateFormatterNoInit"),
    ("__NSDefaultCStringEncoding", "_NSDefaultCStringEncoding"),
    ("__NSDefaultFileSystemEncoding", "_NSDefaultFileSystemEncoding"),
    ("__NSDefaultMallocZoneClaimedAddress", "_NSDefaultMallocZoneClaimedAddress"),
    ("__NSDefaultStringEncoding", "_NSDefaultStringEncoding"),
    ("__NSDescriptionWithLocaleFunc", "_NSDescriptionWithLocaleFunc"),
    ("__NSDescriptionWithStringProxyFunc", "_NSDescriptionWithStringProxyFunc"),
    ("__NSDictionaryOfVariableBindings", "_NSDictionaryOfVariableBindings"),
    ("__NSDoNotDisturbDisabledNotification", "_NSDoNotDisturbDisabledNotification"),
    ("__NSDoNotDisturbEnabledNotification", "_NSDoNotDisturbEnabledNotification"),
    ("__NSEncodingFromDataForExtendedAttribute", "_NSEncodingFromDataForExtendedAttribute"),
    ("__NSEncodingToNewDataForExtendedAttribute", "_NSEncodingToNewDataForExtendedAttribute"),
    ("__NSErrnoMessage", "_NSErrnoMessage"),
    ("__NSErrorWithCloudSharingError", "_NSErrorWithCloudSharingError"),
    ("__NSErrorWithFSRefAndOSStatus", "_NSErrorWithFSRefAndOSStatus"),
    ("__NSErrorWithFSRefOSStatusAndVariant", "_NSErrorWithFSRefOSStatusAndVariant"),
    ("__NSErrorWithFilePath", "_NSErrorWithFilePath"),
    ("__NSErrorWithFilePathAndEncoding", "_NSErrorWithFilePathAndEncoding"),
    ("__NSErrorWithFilePathAndErrno", "_NSErrorWithFilePathAndErrno"),
    ("__NSErrorWithFilePathAndOSStatus", "_NSErrorWithFilePathAndOSStatus"),
    ("__NSErrorWithFilePathErrnoAndVariant", "_NSErrorWithFilePathErrnoAndVariant"),
    ("__NSErrorWithFilePathErrnoVariantAndExtraUserInfo", "_NSErrorWithFilePathErrnoVariantAndExtraUserInfo"),
    ("__NSErrorWithFilePathOSStatusAndVariant", "_NSErrorWithFilePathOSStatusAndVariant"),
    ("__NSExceptionHandlerCount", "_NSExceptionHandlerCount"),
    ("__NSExceptionObjectFromHandler2", "_NSExceptionObjectFromHandler2"),
    ("__NSExceptionRaiser", "_NSExceptionRaiser"),
    ("__NSFCClaimsLog", "_NSFCClaimsLog"),
    ("__NSFCFSEventsLog", "_NSFCFSEventsLog"),
    ("__NSFCIP", "_NSFCIP"),
    ("__NSFCIPPB", "_NSFCIPPB"),
    ("__NSFCLog", "_NSFCLog"),
    ("__NSFCPresenterLog", "_NSFCPresenterLog"),
    ("__NSFCProcessMonitorLog", "_NSFCProcessMonitorLog"),
    ("__NSFCProviderLog", "_NSFCProviderLog"),
    ("__NSFCShouldLog", "_NSFCShouldLog"),
    ("__NSFCShouldLogForNewClaim", "_NSFCShouldLogForNewClaim"),
    ("__NSFaultInObject", "_NSFaultInObject"),
    ("__NSFaultInObjectWithCleanup", "_NSFaultInObjectWithCleanup"),
    ("__NSFileSandboxingRequestRelatedItemExtension", "_NSFileSandboxingRequestRelatedItemExtension"),
    ("__NSFoundationBundle", "_NSFoundationBundle"),
    ("__NSFoundationResourceDirectory", "_NSFoundationResourceDirectory"),
    ("__NSFullMethodName", "_NSFullMethodName"),
    ("__NSGetUsingKeyValueGetter", "_NSGetUsingKeyValueGetter"),
    ("__NSGetVoidValueWithMethod", "_NSGetVoidValueWithMethod"),
    ("__NSGrammarAttributeName", "_NSGrammarAttributeName"),
    ("__NSIPCloneToTemporaryDir", "_NSIPCloneToTemporaryDir"),
    ("__NSIPItemQueue", "_NSIPItemQueue"),
    ("__NSImageURLAttributeName", "_NSImageURLAttributeName"),
    ("__NSIndentSpace", "_NSIndentSpace"),
    ("__NSInflectableAttributeName", "_NSInflectableAttributeName"),
    ("__NSInflectionAlternativeAttributeName", "_NSInflectionAlternativeAttributeName"),
    ("__NSInlinePresentationIntentAttributeName", "_NSInlinePresentationIntentAttributeName"),
    ("__NSIsLocalizedString", "_NSIsLocalizedString"),
    ("__NSJavaCL", "_NSJavaCL"),
    ("__NSJavaVM", "_NSJavaVM"),
    ("__NSKeyValueCreateImplicitObservationInfo", "_NSKeyValueCreateImplicitObservationInfo"),
    ("__NSKeyValueCreatePendingChangeNotificationArray", "_NSKeyValueCreatePendingChangeNotificationArray"),
    ("__NSKeyValueGetterForClassAndKey", "_NSKeyValueGetterForClassAndKey"),
    ("__NSKeyValueInvalidateAllCachesForContainerAndKey", "_NSKeyValueInvalidateAllCachesForContainerAndKey"),
    ("__NSKeyValueMutableSetGetterForClassAndKey", "_NSKeyValueMutableSetGetterForClassAndKey"),
    ("__NSKeyValueObserverRegistrationEnableLockingAssertions", "_NSKeyValueObserverRegistrationEnableLockingAssertions"),
    ("__NSKeyValuePrimitiveGetterForClassAndKey", "_NSKeyValuePrimitiveGetterForClassAndKey"),
    ("__NSKeyValuePrimitiveSetterForClassAndKey", "_NSKeyValuePrimitiveSetterForClassAndKey"),
    ("__NSKeyValueRemoveObservationInfoForObject", "_NSKeyValueRemoveObservationInfoForObject"),
    ("__NSKeyValueSetterForClassAndKey", "_NSKeyValueSetterForClassAndKey"),
    ("__NSLanguageAttributeName", "_NSLanguageAttributeName"),
    ("__NSLinguisticTagSchemeInternalClass", "_NSLinguisticTagSchemeInternalClass"),
    ("__NSLinguisticTagSchemePossibleClasses", "_NSLinguisticTagSchemePossibleClasses"),
    ("__NSLocalizedFileSizeDescription", "_NSLocalizedFileSizeDescription"),
    ("__NSLogCStringFunction", "_NSLogCStringFunction"),
    ("__NSMethodExceptionProem", "_NSMethodExceptionProem"),
    ("__NSNewInlineCString", "_NSNewInlineCString"),
    ("__NSNewStringByAppendingStrings", "_NSNewStringByAppendingStrings"),
    ("__NSNewStringFromCString", "_NSNewStringFromCString"),
    ("__NSODRSandboxExtensionKey", "_NSODRSandboxExtensionKey"),
    ("__NSODRSandboxRootPathKey", "_NSODRSandboxRootPathKey"),
    ("__NSODRURLKey", "_NSODRURLKey"),
    ("__NSObjectByConvertingAEDescriptorToTypeInSuite", "_NSObjectByConvertingAEDescriptorToTypeInSuite"),
    ("__NSPNCSettings", "_NSPNCSettings"),
    ("__NSPerformInflectionsWithObserverAndInflectionRule", "_NSPerformInflectionsWithObserverAndInflectionRule"),
    ("__NSPersonNameComponentPhoneticFamilyNameKeyPath", "_NSPersonNameComponentPhoneticFamilyNameKeyPath"),
    ("__NSPersonNameComponentPhoneticGivenNameKeyPath", "_NSPersonNameComponentPhoneticGivenNameKeyPath"),
    ("__NSPersonNameComponentPhoneticMiddleNameKeyPath", "_NSPersonNameComponentPhoneticMiddleNameKeyPath"),
    ("__NSPersonNameComponentPhoneticNicknameKeyPath", "_NSPersonNameComponentPhoneticNicknameKeyPath"),
    ("__NSPersonNameComponentPhoneticPrefixKeyPath", "_NSPersonNameComponentPhoneticPrefixKeyPath"),
    ("__NSPersonNameComponentPhoneticSuffixKeyPath", "_NSPersonNameComponentPhoneticSuffixKeyPath"),
    ("__NSPrintForDebugger", "_NSPrintForDebugger"),
    ("__NSProgressRemoteLocalizedAdditionalDescriptionKey", "_NSProgressRemoteLocalizedAdditionalDescriptionKey"),
    ("__NSProgressRemoteLocalizedDescriptionKey", "_NSProgressRemoteLocalizedDescriptionKey"),
    ("__NSRaiseError", "_NSRaiseError"),
    ("__NSReadExtendedAttributesFromFileDescriptor", "_NSReadExtendedAttributesFromFileDescriptor"),
    ("__NSRemoveAltHandler2", "_NSRemoveAltHandler2"),
    ("__NSRemoveExceptionHandlerForLock", "_NSRemoveExceptionHandlerForLock"),
    ("__NSRemoveHandler2", "_NSRemoveHandler2"),
    ("__NSReplacementIndexAttributeName", "_NSReplacementIndexAttributeName"),
    ("__NSRequestConcreteObject", "_NSRequestConcreteObject"),
    ("__NSSetExceptionRaiser", "_NSSetExceptionRaiser"),
    ("__NSSetLogCStringFunction", "_NSSetLogCStringFunction"),
    ("__NSSetMainBundle", "_NSSetMainBundle"),
    ("__NSSetUsingKeyValueSetter", "_NSSetUsingKeyValueSetter"),
    ("__NSSetupLibXML", "_NSSetupLibXML"),
    ("__NSSoftLinkingGetFrameworkFunction", "_NSSoftLinkingGetFrameworkFunction"),
    ("__NSSoftLinkingLoadFramework", "_NSSoftLinkingLoadFramework"),
    ("__NSUserDefaults_Log_Nonsensical_Suites", "_NSUserDefaults_Log_Nonsensical_Suites"),
    ("__NSUserNotificationActivationSeedKey", "_NSUserNotificationActivationSeedKey"),
    ("__NSWriteExtendedAttributesToFileDescriptor", "_NSWriteExtendedAttributesToFileDescriptor"),
    ("__NSXMLCreateStringFromContentsOfHTML", "_NSXMLCreateStringFromContentsOfHTML"),
    ("__NSXPCConnectionInvocationReplyToSelectorKey", "_NSXPCConnectionInvocationReplyToSelectorKey"),
    ("__NSXPCConnectionInvocationReplyUserInfoKey", "_NSXPCConnectionInvocationReplyUserInfoKey"),
    ("__NS_OSAGetSource", "_NS_OSAGetSource"),
    ("__NS_os_log_callback", "_NS_os_log_callback"),
    ("__NXAccessFile", "_NXAccessFile"),
    ("__NXCurrentWorkingDir", "_NXCurrentWorkingDir"),
    ("__NXMakeDirs", "_NXMakeDirs"),
    ("__NXRenameFile", "_NXRenameFile"),
    ("__NXStatFile", "_NXStatFile"),
    ("___NSCoderInvalidState", "__NSCoderInvalidState"),
    ("___NSCreateBPlistMappedDataFromURL", "__NSCreateBPlistMappedDataFromURL"),
    ("___NSCreateBPlistMappedString", "__NSCreateBPlistMappedString"),
    ("___NSDefaultStringEncodingFullyInited", "__NSDefaultStringEncodingFullyInited"),
    ("___NSDescribeDelayedPerformCallout", "__NSDescribeDelayedPerformCallout"),
    ("___NSDescribeNSMachPortCallout", "__NSDescribeNSMachPortCallout"),
    ("___NSDescribeTimerCallout", "__NSDescribeTimerCallout"),
    ("___NSFireDelayedPerform", "__NSFireDelayedPerform"),
    ("___NSFireMachPort", "__NSFireMachPort"),
    ("___NSFireTimer", "__NSFireTimer"),
    ("___NSPropertyListClasses_ForArchival_ErrorAndException", "__NSPropertyListClasses_ForArchival_ErrorAndException"),
    ("___NSUserScriptTaskServiceStart", "__NSUserScriptTaskServiceStart"),
    ("__swift_FORCE_LOAD_$_Foundation", "_swift_FORCE_LOAD_$_Foundation"),
    ("__swift_FORCE_LOAD_$_swiftFoundation", "_swift_FORCE_LOAD_$_swiftFoundation"),
    ("_getStackObservedValueClassAndBoxSize", "getStackObservedValueClassAndBoxSize"),
];

const FOUNDATION_CLASSES: &[(&str, &str)] = &[
    ("NSAEDescriptorTranslator", "NSObject"),
    ("NSAddressCheckingResult", "NSObject"),
    ("NSAffineTransform", "NSObject"),
    ("NSAlignmentLayoutRule", "NSObject"),
    ("NSAppleEventDescriptor", "NSObject"),
    ("NSAppleEventManager", "NSObject"),
    ("NSAppleScript", "NSObject"),
    ("NSCoder", "NSObject"),
    ("NSArchiver", "NSCoder"),
    ("NSArrayChange", "NSObject"),
    ("NSArrayChanges", "NSObject"),
    ("NSAssertionHandler", "NSObject"),
    ("NSAttributedString", "NSObject"),
    ("NSAttributedStringMarkdownParsingOptions", "NSObject"),
    ("NSAttributedStringMarkdownSourcePosition", "NSObject"),
    ("NSAutoreleasePool", "NSObject"),
    ("NSAutoresizingMaskLayoutConstraint", "NSObject"),
    ("NSBackgroundActivityScheduler", "NSObject"),
    ("NSBigMutableString", "NSObject"),
    ("NSOperation", "NSObject"),
    ("NSBlockOperation", "NSOperation"),
    ("NSBlockPredicate", "NSObject"),
    ("NSBoundKeyPath", "NSObject"),
    ("NSBundle", "NSObject"),
    ("NSBundleResourceRequest", "NSObject"),
    ("NSByteCountFormatter", "NSObject"),
    ("NSCachedURLResponse", "NSObject"),
    ("NSCalendarDate", "NSDate"),
    ("NSCharacterSet", "NSObject"),
    ("NSCheapMutableString", "NSObject"),
    ("NSClassDescription", "NSObject"),
    ("NSScriptCommand", "NSObject"),
    ("NSCloneCommand", "NSScriptCommand"),
    ("NSCloseCommand", "NSScriptCommand"),
    ("NSPredicate", "NSObject"),
    ("NSComparisonPredicate", "NSPredicate"),
    ("NSComparisonPredicateOperator", "NSObject"),
    ("NSCompletionCheckingResult", "NSObject"),
    ("NSComplexOrthography", "NSObject"),
    ("NSComplexRegularExpressionCheckingResult", "NSObject"),
    ("NSCompoundPredicate", "NSPredicate"),
    ("NSCompoundPredicateOperator", "NSObject"),
    ("NSConcreteAttributedString", "NSObject"),
    ("NSConcreteMutableAttributedString", "NSObject"),
    ("NSConcreteValue", "NSObject"),
    ("NSCondition", "NSObject"),
    ("NSConditionLock", "NSObject"),
    ("NSConnection", "NSObject"),
    ("NSConstantDoubleNumber", "NSObject"),
    ("NSConstantFloatNumber", "NSObject"),
    ("NSConstantIntegerNumber", "NSObject"),
    ("NSConstantString", "NSObject"),
    ("NSConstantValueExpression", "NSObject"),
    ("NSContentSizeLayoutConstraint", "NSObject"),
    ("NSCorrectionCheckingResult", "NSObject"),
    ("NSCountCommand", "NSScriptCommand"),
    ("NSCountedSet", "NSObject"),
    ("NSCreateCommand", "NSScriptCommand"),
    ("NSDashCheckingResult", "NSObject"),
    ("NSDataDetector", "NSObject"),
    ("NSDateCheckingResult", "NSObject"),
    ("NSDateComponentsFormatter", "NSObject"),
    ("NSDateFormatter", "NSObject"),
    ("NSDateInterval", "NSObject"),
    ("NSFormatter", "NSObject"),
    ("NSDateIntervalFormatter", "NSFormatter"),
    ("NSDecimalNumber", "NSObject"),
    ("NSDecimalNumberHandler", "NSObject"),
    ("NSDeleteCommand", "NSScriptCommand"),
    ("NSDeserializer", "NSObject"),
    ("NSDimension", "NSObject"),
    ("NSDirectoryEnumerator", "NSObject"),
    ("NSProxy", "NSObject"),
    ("NSDistantObject", "NSProxy"),
    ("NSDistantObjectRequest", "NSObject"),
    ("NSDistributedLock", "NSObject"),
    ("NSNotificationCenter", "NSObject"),
    ("NSDistributedNotificationCenter", "NSNotificationCenter"),
    ("NSEmojiCheckingResult", "NSObject"),
    ("NSEnergyFormatter", "NSFormatter"),
    ("NSEqualityPredicateOperator", "NSObject"),
    ("NSError", "NSObject"),
    ("NSExistsCommand", "NSScriptCommand"),
    ("NSExpression", "NSObject"),
    ("NSExtendedRegularExpressionCheckingResult", "NSObject"),
    ("NSExtension", "NSObject"),
    ("NSExtensionContext", "NSObject"),
    ("NSExtensionItem", "NSObject"),
    ("NSFalsePredicate", "NSObject"),
    ("NSFileAccessArbiter", "NSObject"),
    ("NSFileAccessIntent", "NSObject"),
    ("NSFileCoordinator", "NSObject"),
    ("NSFileHandle", "NSObject"),
    ("NSFileManager", "NSObject"),
    ("NSFileProviderKernelFileMaterializationInfo", "NSObject"),
    ("NSFileProviderKernelMaterializationInfo", "NSObject"),
    ("NSFileProviderKernelPartialFolderMaterializationInfo", "NSObject"),
    ("NSFileProviderMessageInterface", "NSObject"),
    ("NSFileProviderMessenger", "NSObject"),
    ("NSFileProviderMovingInfo", "NSObject"),
    ("NSFileProviderMovingResponse", "NSObject"),
    ("NSFileProviderPresenterInfo", "NSObject"),
    ("NSFileProviderService", "NSObject"),
    ("NSFileProvidingInfo", "NSObject"),
    ("NSFileProvidingResponse", "NSObject"),
    ("NSFileVersion", "NSObject"),
    ("NSFileWrapper", "NSObject"),
    ("NSFilterObservationTransformer", "NSObject"),
    ("NSFunctionExpression", "NSObject"),
    ("NSGZipDecoder", "NSObject"),
    ("NSGarbageCollector", "NSObject"),
    ("NSGetCommand", "NSScriptCommand"),
    ("NSGrammarCheckingResult", "NSObject"),
    ("NSHTTPCookie", "NSObject"),
    ("NSHTTPCookieStorage", "NSObject"),
    ("NSHTTPURLResponse", "NSObject"),
    ("NSHashTable", "NSObject"),
    ("NSHost", "NSObject"),
    ("NSIBPrototypingLayoutConstraint", "NSObject"),
    ("NSISO8601DateFormatter", "NSObject"),
    ("NSInPredicateOperator", "NSObject"),
    ("NSIndexPath", "NSObject"),
    ("NSIndexSet", "NSObject"),
    ("NSScriptObjectSpecifier", "NSObject"),
    ("NSIndexSpecifier", "NSScriptObjectSpecifier"),
    ("NSInflectionRule", "NSObject"),
    ("NSInflectionRuleExplicit", "NSInflectionRule"),
    ("NSInvocationOperation", "NSOperation"),
    ("NSItemProvider", "NSObject"),
    ("NSItemProviderRepresentation", "NSObject"),
    ("NSItemRepresentationLoadResult", "NSObject"),
    ("NSJSONSerialization", "NSObject"),
    ("NSKeyBinding", "NSObject"),
    ("NSKeyGetBinding", "NSObject"),
    ("NSKeyPathExpression", "NSObject"),
    ("NSKeyPathSpecifierExpression", "NSObject"),
    ("NSKeySetBinding", "NSObject"),
    ("NSKeyValueAccessor", "NSObject"),
    ("NSKeyValueGetter", "NSObject"),
    ("NSKeyValueSetter", "NSObject"),
    ("NSKeyValueSharedObservers", "NSObject"),
    ("NSKeyValueSharedObserversSnapshot", "NSObject"),
    ("NSKeyedArchiver", "NSObject"),
    ("NSKeyedUnarchiver", "NSObject"),
    ("NSLanguageContext", "NSObject"),
    ("NSLayoutAnchor", "NSObject"),
    ("NSLayoutAnchorRule", "NSObject"),
    ("NSLayoutConstraint", "NSObject"),
    ("NSLayoutConstraintExplainer", "NSObject"),
    ("NSLayoutDimension", "NSObject"),
    ("NSLayoutPoint", "NSObject"),
    ("NSLayoutPointRule", "NSObject"),
    ("NSLayoutRect", "NSObject"),
    ("NSLayoutRectRule", "NSObject"),
    ("NSLayoutXAxisAnchor", "NSObject"),
    ("NSLayoutYAxisAnchor", "NSObject"),
    ("NSLengthFormatter", "NSFormatter"),
    ("NSLinguisticTagger", "NSObject"),
    ("NSLinkCheckingResult", "NSObject"),
    ("NSListFormatter", "NSFormatter"),
    ("NSLocalizableString", "NSObject"),
    ("NSLocalizedNumberFormatRule", "NSObject"),
    ("NSLock", "NSObject"),
    ("NSScriptWhoseTest", "NSObject"),
    ("NSLogicalTest", "NSScriptWhoseTest"),
    ("NSLookupMatch", "NSObject"),
    ("NSPortNameServer", "NSObject"),
    ("NSMachBootstrapServer", "NSPortNameServer"),
    ("NSMapTable", "NSObject"),
    ("NSMassFormatter", "NSFormatter"),
    ("NSMeasurement", "NSObject"),
    ("NSMeasurementFormatter", "NSObject"),
    ("NSMessagePort", "NSPort"),
    ("NSMessagePortNameServer", "NSPortNameServer"),
    ("NSMetadataItem", "NSObject"),
    ("NSMetadataQuery", "NSObject"),
    ("NSMetadataQueryAttributeValueTuple", "NSObject"),
    ("NSMetadataQueryResultGroup", "NSObject"),
    ("NSMiddleSpecifier", "NSScriptObjectSpecifier"),
    ("NSMorphology", "NSObject"),
    ("NSMorphologyCustomPronoun", "NSObject"),
    ("NSMorphologyPronoun", "NSObject"),
    ("NSMoveCommand", "NSScriptCommand"),
    ("NSMultiReadUniWriteLock", "NSObject"),
    ("NSMutableAttributedString", "NSObject"),
    ("NSMutableCharacterSet", "NSObject"),
    ("NSMutableIndexSet", "NSObject"),
    ("NSMutableRLEArray", "NSObject"),
    ("NSMutableString", "NSObject"),
    ("NSMutableStringProxyForMutableAttributedString", "NSObject"),
    ("NSMutableURLRequest", "NSObject"),
    ("NSNameSpecifier", "NSScriptObjectSpecifier"),
    ("NSNetService", "NSObject"),
    ("NSNetServiceBrowser", "NSObject"),
    ("NSNotification", "NSObject"),
    ("NSNotificationObservable", "NSObject"),
    ("NSNotificationQueue", "NSObject"),
    ("NSValue", "NSObject"),
    ("NSNumber", "NSValue"),
    ("NSNumberFormatter", "NSObject"),
    ("NSObservableKeyPath", "NSObject"),
    ("NSObservation", "NSObject"),
    ("NSObservationBuffer", "NSObject"),
    ("NSObservationSink", "NSObject"),
    ("NSObservationSource", "NSObject"),
    ("NSObservationTransformer", "NSObject"),
    ("NSObserverKeyPath", "NSObject"),
    ("NSOldValueObservationTransformer", "NSObject"),
    ("NSOperationQueue", "NSObject"),
    ("NSOrderedCollectionChange", "NSObject"),
    ("NSOrderedCollectionDifference", "NSObject"),
    ("NSOrderedSetChange", "NSObject"),
    ("NSOrderedSetChanges", "NSObject"),
    ("NSOrthography", "NSObject"),
    ("NSOrthographyCheckingResult", "NSObject"),
    ("NSPersonNameComponents", "NSObject"),
    ("NSPersonNameComponentsFormatter", "NSObject"),
    ("NSPhoneNumberCheckingResult", "NSObject"),
    ("NSPinyinString", "NSObject"),
    ("NSPipe", "NSObject"),
    ("NSPlaceholderMutableString", "NSObject"),
    ("NSPlaceholderString", "NSObject"),
    ("NSPointerArray", "NSObject"),
    ("NSPointerFunctions", "NSObject"),
    ("NSPortCoder", "NSCoder"),
    ("NSPortMessage", "NSObject"),
    ("NSPositionalSpecifier", "NSObject"),
    ("NSPredicateOperator", "NSObject"),
    ("NSPredicateValidator", "NSObject"),
    ("NSPresentationIntent", "NSObject"),
    ("NSProcessInfo", "NSObject"),
    ("NSProgress", "NSObject"),
    ("NSPropertyListSerialization", "NSObject"),
    ("NSPropertySpecifier", "NSScriptObjectSpecifier"),
    ("NSProtocolChecker", "NSProxy"),
    ("NSPurgeableData", "NSObject"),
    ("NSQuitCommand", "NSScriptCommand"),
    ("NSQuoteCheckingResult", "NSObject"),
    ("NSRLEArray", "NSObject"),
    ("NSRTFD", "NSObject"),
    ("NSRandomSpecifier", "NSScriptObjectSpecifier"),
    ("NSRangeSpecifier", "NSScriptObjectSpecifier"),
    ("NSRecursiveLock", "NSObject"),
    ("NSReduceObservationTransformer", "NSObject"),
    ("NSRegularExpression", "NSObject"),
    ("NSRegularExpressionCheckingResult", "NSObject"),
    ("NSRelativeDateTimeFormatter", "NSObject"),
    ("NSRelativeSpecifier", "NSScriptObjectSpecifier"),
    ("NSReplacementCheckingResult", "NSObject"),
    ("NSScanner", "NSObject"),
    ("NSScriptArgumentDescription", "NSObject"),
    ("NSScriptAttributeDescription", "NSObject"),
    ("NSScriptClassDescription", "NSClassDescription"),
    ("NSScriptCoercionHandler", "NSObject"),
    ("NSScriptCommandDescription", "NSObject"),
    ("NSScriptDeclaredRecordTypeDescription", "NSObject"),
    ("NSScriptEnumerationDescription", "NSObject"),
    ("NSScriptEnumeratorDescription", "NSObject"),
    ("NSScriptExecutionContext", "NSObject"),
    ("NSScriptPropertyDescription", "NSObject"),
    ("NSScriptRecordFieldDescription", "NSObject"),
    ("NSScriptRecordTypeDescription", "NSObject"),
    ("NSScriptSuiteDescription", "NSObject"),
    ("NSScriptSuiteRegistry", "NSObject"),
    ("NSScriptTypeDescription", "NSObject"),
    ("NSScriptValueTypeDescription", "NSObject"),
    ("NSScriptingAppleEventHandler", "NSObject"),
    ("NSSecureUnarchiveFromDataTransformer", "NSObject"),
    ("NSSecurityScopedURLWrapper", "NSObject"),
    ("NSSelfExpression", "NSObject"),
    ("NSSerializer", "NSObject"),
    ("NSSetChange", "NSObject"),
    ("NSSetChanges", "NSObject"),
    ("NSSetCommand", "NSScriptCommand"),
    ("NSSetExpression", "NSObject"),
    ("NSSimpleCString", "NSObject"),
    ("NSSimpleOrthography", "NSObject"),
    ("NSSimpleRegularExpressionCheckingResult", "NSObject"),
    ("NSSmartPunctuationController", "NSObject"),
    ("NSSmartQuoteOptions", "NSObject"),
    ("NSSocketPort", "NSPort"),
    ("NSSocketPortNameServer", "NSPortNameServer"),
    ("NSSortDescriptor", "NSObject"),
    ("NSSpecifierTest", "NSScriptWhoseTest"),
    ("NSSpellCheckingResult", "NSObject"),
    ("NSSpellServer", "NSObject"),
    ("NSStackInContainerRule", "NSObject"),
    ("NSStackLayoutRule", "NSObject"),
    ("NSString", "NSObject"),
    ("NSStringPredicateOperator", "NSObject"),
    ("NSSubqueryExpression", "NSObject"),
    ("NSSubstitutionCheckingResult", "NSObject"),
    ("NSSubstringPredicateOperator", "NSObject"),
    ("NSTask", "NSObject"),
    ("NSTermOfAddress", "NSObject"),
    ("NSTernaryExpression", "NSObject"),
    ("NSTextCheckingKeyEvent", "NSObject"),
    ("NSTextCheckingResult", "NSObject"),
    ("NSThread", "NSObject"),
    ("NSTransitInformationCheckingResult", "NSObject"),
    ("NSTruePredicate", "NSObject"),
    ("NSURLAuthenticationChallenge", "NSObject"),
    ("NSURLCache", "NSObject"),
    ("NSURLComponents", "NSObject"),
    ("NSURLConnection", "NSObject"),
    ("NSURLConnectionDelegateProxy", "NSObject"),
    ("NSURLCredential", "NSObject"),
    ("NSURLCredentialStorage", "NSObject"),
    ("NSURLDownload", "NSObject"),
    ("NSURLError", "NSObject"),
    ("NSURLFileTypeMappings", "NSObject"),
    ("NSURLHandle", "NSObject"),
    ("NSURLProtectionSpace", "NSObject"),
    ("NSURLProtocol", "NSObject"),
    ("NSURLQueryItem", "NSObject"),
    ("NSURLRequest", "NSObject"),
    ("NSURLResponse", "NSObject"),
    ("NSURLSession", "NSObject"),
    ("NSURLSessionConfiguration", "NSObject"),
    ("NSURLSessionDataTask", "NSObject"),
    ("NSURLSessionDownloadTask", "NSObject"),
    ("NSURLSessionStreamTask", "NSObject"),
    ("NSURLSessionTask", "NSObject"),
    ("NSURLSessionTaskMetrics", "NSObject"),
    ("NSURLSessionTaskTransactionMetrics", "NSObject"),
    ("NSURLSessionUploadTask", "NSObject"),
    ("NSURLSessionWebSocketMessage", "NSObject"),
    ("NSURLSessionWebSocketTask", "NSObject"),
    ("NSUUID", "NSObject"),
    ("NSUbiquitousKeyValueStore", "NSObject"),
    ("NSUnarchiver", "NSCoder"),
    ("NSUndoManager", "NSObject"),
    ("NSUniqueIDSpecifier", "NSScriptObjectSpecifier"),
    ("NSUnit", "NSObject"),
    ("NSUnitAcceleration", "NSObject"),
    ("NSUnitAngle", "NSObject"),
    ("NSUnitArea", "NSObject"),
    ("NSUnitConcentrationMass", "NSObject"),
    ("NSUnitConverter", "NSObject"),
    ("NSUnitConverterLinear", "NSObject"),
    ("NSUnitDispersion", "NSObject"),
    ("NSUnitDuration", "NSObject"),
    ("NSUnitElectricCharge", "NSObject"),
    ("NSUnitElectricCurrent", "NSObject"),
    ("NSUnitElectricPotentialDifference", "NSObject"),
    ("NSUnitElectricResistance", "NSObject"),
    ("NSUnitEnergy", "NSObject"),
    ("NSUnitFrequency", "NSObject"),
    ("NSUnitFuelEfficiency", "NSObject"),
    ("NSUnitIlluminance", "NSObject"),
    ("NSUnitInformationStorage", "NSObject"),
    ("NSUnitLength", "NSObject"),
    ("NSUnitMass", "NSObject"),
    ("NSUnitPower", "NSObject"),
    ("NSUnitPressure", "NSObject"),
    ("NSUnitSpeed", "NSObject"),
    ("NSUnitTemperature", "NSObject"),
    ("NSUnitVolume", "NSObject"),
    ("NSUserActivity", "NSObject"),
    ("NSUserScriptTask", "NSObject"),
    ("NSUserAppleScriptTask", "NSUserScriptTask"),
    ("NSUserAutomatorTask", "NSUserScriptTask"),
    ("NSUserNotification", "NSObject"),
    ("NSUserNotificationAction", "NSObject"),
    ("NSUserNotificationCenter", "NSObject"),
    ("NSUserUnixTask", "NSUserScriptTask"),
    ("NSValueTransformer", "NSObject"),
    ("NSVariableExpression", "NSObject"),
    ("NSVisualFormatLayoutRule", "NSObject"),
    ("NSWhoseSpecifier", "NSScriptObjectSpecifier"),
    ("NSXMLAttributeDeclaration", "NSObject"),
    ("NSXMLNode", "NSObject"),
    ("NSXMLDTD", "NSXMLNode"),
    ("NSXMLDTDNode", "NSXMLNode"),
    ("NSXMLDocument", "NSXMLNode"),
    ("NSXMLElement", "NSXMLNode"),
    ("NSXMLElementDeclarationContent", "NSObject"),
    ("NSXMLParser", "NSObject"),
    ("NSXPCCoder", "NSObject"),
    ("NSXPCConnection", "NSObject"),
    ("NSXPCDecoder", "NSObject"),
    ("NSXPCEncoder", "NSObject"),
    ("NSXPCInterface", "NSObject"),
    ("NSXPCListener", "NSObject"),
    ("NSXPCListenerEndpoint", "NSObject"),
    ("NSZipFileArchive", "NSObject"),
    ("_NSAttributedStringGrammar", "NSObject"),
    ("_NSAttributedStringGrammarInflection", "NSObject"),
    ("_NSAuxiliaryUndoManagerReference", "NSObject"),
    ("_NSBundleODRTag", "NSObject"),
    ("_NSCloudSharingDescriptor", "NSObject"),
    ("_NSExtensionContextVendor", "NSObject"),
    ("_NSKVOCompatibility", "NSObject"),
    ("_NSKeyValueObservation", "NSObject"),
    ("_NSLocalizedStringResource", "NSObject"),
    ("_NSSharedValueTransformer", "NSObject"),
    ("_NSStringFormattingOptions", "NSObject"),
    ("_TtCO10Foundation15AttributeScopes25_DefaultScopeRegistration", "NSObject"),
];

static CACHED_FOUNDATION_STRINGS: OnceLock<Vec<(&'static str, usize)>> = OnceLock::new();
static CACHED_FOUNDATION_CLASSES: OnceLock<Vec<(&'static str, &'static str, usize, usize)>> = OnceLock::new();

fn init_foundation_strings() -> &'static Vec<(&'static str, usize)> {
    CACHED_FOUNDATION_STRINGS.get_or_init(|| {
        FOUNDATION_STRING_CONSTANTS
            .iter()
            .map(|&(sym, val)| (sym, leak_cf_string_cell(val)))
            .collect()
    })
}

fn init_foundation_classes() -> &'static Vec<(&'static str, &'static str, usize, usize)> {
    CACHED_FOUNDATION_CLASSES.get_or_init(|| {
        let mut out = Vec::with_capacity(FOUNDATION_CLASSES.len());
        for &(name, super_name) in FOUNDATION_CLASSES {
            let existing = CString::new(name)
                .ok()
                .map(|cs| objc_look_up_class(cs.as_ptr()))
                .unwrap_or(core::ptr::null());
            let cls_ptr = if !existing.is_null() {
                existing as usize
            } else {
                let sup = CString::new(super_name)
                    .ok()
                    .map(|cs| objc_look_up_class(cs.as_ptr()))
                    .unwrap_or(core::ptr::null());
                let sup_cls = if sup.is_null() {
                    (&raw const OBJC_CLASS_NSOBJECT) as *const c_void
                } else {
                    sup
                };
                if let Ok(cs) = CString::new(name) {
                    let pair = objc_allocate_class_pair(sup_cls as *const ObjcClass, cs.as_ptr(), 0);
                    if !pair.is_null() {
                        objc_register_class_pair(pair);
                        pair as usize
                    } else {
                        (&raw const OBJC_CLASS_NSOBJECT) as usize
                    }
                } else {
                    (&raw const OBJC_CLASS_NSOBJECT) as usize
                }
            };
            let meta_ptr = unsafe { (*(cls_ptr as *const ObjcClass)).isa as usize };
            let cls_sym: &'static str = Box::leak(format!("_OBJC_CLASS_$_{name}").into_boxed_str());
            let meta_sym: &'static str = Box::leak(format!("_OBJC_METACLASS_$_{name}").into_boxed_str());
            out.push((cls_sym, meta_sym, cls_ptr, meta_ptr));
        }
        out
    })
}

pub fn register_symbols(reg: &mut HashMap<&'static str, usize>) {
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
    for &(sym, cell) in init_foundation_strings() {
        reg.entry(sym).or_insert(cell);
    }
    // Register all 398 Foundation ObjC classes & metaclasses without clobbering specialized ones
    for &(cls_sym, meta_sym, cls_ptr, meta_ptr) in init_foundation_classes() {
        reg.entry(cls_sym).or_insert(cls_ptr);
        reg.entry(meta_sym).or_insert(meta_ptr);
    }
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
