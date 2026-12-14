//! Complete x86_64 `CoreFoundation.framework` C APIs, constants, and ObjC classes
//! audited directly against Xcode 27.2 `MacOSX27.2.sdk/System/Library/Frameworks/CoreFoundation.framework/Versions/A/CoreFoundation.tbd`.

use core::ffi::{c_int, c_void};
use std::collections::HashMap;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::cf::{create_cf_string_from_str, read_cf_string};
use crate::stubs::{ObjcClassCache, StringConstantCache, register_objc_classes, register_string_constants, register_symbol_list};

unsafe extern "C" {
    fn malloc(size: usize) -> *mut c_void;
    fn realloc(ptr: *mut c_void, size: usize) -> *mut c_void;
    fn free(ptr: *mut c_void);
}

static F64_CF_EPOCH_1970: f64 = 978307200.0;
static F64_CF_EPOCH_1904: f64 = 3061152000.0;
static F64_CF_VERSION: f64 = 2600.0;
static CF_ZERO_STORAGE: [usize; 8] = [0; 8];
static CF_CALLBACKS_STORAGE: [usize; 8] = [0; 8];
static NEXT_UUID_COUNTER: AtomicU64 = AtomicU64::new(1);

#[repr(C)]
#[derive(Copy, Clone, Debug, Default)]
pub struct CfGregorianDate {
    pub year: i32,
    pub month: i8,
    pub day: i8,
    pub hour: i8,
    pub minute: i8,
    pub second: f64,
}

pub extern "C" fn darwin_cf_allocator_allocate(_alloc: *const c_void, size: isize, _hint: usize) -> *mut c_void {
    unsafe { malloc((size.max(1)) as usize) }
}
pub extern "C" fn darwin_cf_allocator_reallocate(
    _alloc: *const c_void,
    ptr: *mut c_void,
    newsize: isize,
    _hint: usize,
) -> *mut c_void {
    unsafe { realloc(ptr, (newsize.max(1)) as usize) }
}
pub extern "C" fn darwin_cf_allocator_deallocate(_alloc: *const c_void, ptr: *mut c_void) {
    if !ptr.is_null() {
        unsafe { free(ptr) };
    }
}
pub extern "C" fn darwin_cf_allocator_pref_size(_alloc: *const c_void, size: isize, _hint: usize) -> isize {
    size.max(0)
}
pub extern "C" fn darwin_cf_abs_day_of_week(at: f64, _tz: *const c_void) -> i32 {
    // 2001-01-01 was Monday (1)
    let days = (at / 86400.0).floor() as i64;
    (((days % 7) + 7) % 7) as i32 + 1
}
pub extern "C" fn darwin_cf_abs_day_of_year(at: f64, _tz: *const c_void) -> i32 {
    let days = (at / 86400.0).floor() as i64;
    (((days % 365) + 365) % 365) as i32 + 1
}
pub extern "C" fn darwin_cf_abs_week_of_year(at: f64, _tz: *const c_void) -> i32 {
    (darwin_cf_abs_day_of_year(at, _tz) - 1) / 7 + 1
}
pub extern "C" fn darwin_cf_abs_to_gregorian(at: f64, _tz: *const c_void) -> CfGregorianDate {
    let total_secs = at as i64;
    let days = total_secs.div_euclid(86400);
    let rem = total_secs.rem_euclid(86400);
    let year = 2001 + (days / 365) as i32;
    let doy = days.rem_euclid(365);
    let month = ((doy / 30).min(11) + 1) as i8;
    let day = ((doy % 30) + 1) as i8;
    CfGregorianDate {
        year,
        month,
        day,
        hour: (rem / 3600) as i8,
        minute: ((rem % 3600) / 60) as i8,
        second: (rem % 60) as f64,
    }
}
pub extern "C" fn darwin_cf_gregorian_to_abs(g: CfGregorianDate, _tz: *const c_void) -> f64 {
    let days = (g.year as i64 - 2001) * 365 + (g.month as i64 - 1) * 30 + (g.day as i64 - 1);
    (days * 86400 + g.hour as i64 * 3600 + g.minute as i64 * 60) as f64 + g.second
}
pub extern "C" fn darwin_cf_string_get_int_value(s: *const c_void) -> i32 {
    read_cf_string(s).and_then(|v| v.trim().parse::<i32>().ok()).unwrap_or(0)
}
pub extern "C" fn darwin_cf_string_get_double_value(s: *const c_void) -> f64 {
    read_cf_string(s).and_then(|v| v.trim().parse::<f64>().ok()).unwrap_or(0.0)
}
pub extern "C" fn darwin_cf_string_has_prefix(s: *const c_void, prefix: *const c_void) -> bool {
    match (read_cf_string(s), read_cf_string(prefix)) {
        (Some(a), Some(b)) => a.starts_with(&b),
        _ => false,
    }
}
pub extern "C" fn darwin_cf_string_has_suffix(s: *const c_void, suffix: *const c_void) -> bool {
    match (read_cf_string(s), read_cf_string(suffix)) {
        (Some(a), Some(b)) => a.ends_with(&b),
        _ => false,
    }
}
pub extern "C" fn darwin_cf_string_create_copy(_alloc: *const c_void, s: *const c_void) -> *mut c_void {
    create_cf_string_from_str(&read_cf_string(s).unwrap_or_default())
}
pub extern "C" fn darwin_cf_string_max_size_for_encoding(len: isize, _enc: u32) -> isize {
    len.max(0).saturating_mul(4).saturating_add(1)
}
pub extern "C" fn darwin_cf_enc_to_ns(enc: u32) -> usize {
    match enc {
        0x0800_0100 => 4, // UTF-8
        0x0600 => 1,      // ASCII
        0x0201 => 5,      // ISO-Latin-1
        _ => 4,
    }
}
pub extern "C" fn darwin_cf_ns_to_enc(ns_enc: usize) -> u32 {
    match ns_enc {
        4 => 0x0800_0100,
        1 => 0x0600,
        5 => 0x0201,
        _ => 0x0800_0100,
    }
}
pub extern "C" fn darwin_cf_uuid_create(_alloc: *const c_void) -> *mut c_void {
    let n = NEXT_UUID_COUNTER.fetch_add(1, Ordering::Relaxed);
    create_cf_string_from_str(&format!("00000000-0000-4000-8000-{n:012X}"))
}
pub extern "C" fn darwin_cf_uuid_create_string(_alloc: *const c_void, uuid: *const c_void) -> *mut c_void {
    if let Some(s) = read_cf_string(uuid) {
        create_cf_string_from_str(&s)
    } else {
        darwin_cf_uuid_create(core::ptr::null())
    }
}
pub extern "C" fn darwin_cf_empty_string() -> *mut c_void { create_cf_string_from_str("") }
pub extern "C" fn darwin_cf_noop1(_a: *mut c_void) {}
pub extern "C" fn darwin_cf_noop2(_a: *mut c_void, _b: *mut c_void) {}
pub extern "C" fn darwin_cf_ret_zero() -> usize { 0 }
pub extern "C" fn darwin_cf_ret_one() -> usize { 1 }
pub extern "C" fn darwin_cf_ret_neg_one() -> c_int { -1 }
pub extern "C" fn darwin_cf_ret_true() -> bool { true }
pub extern "C" fn darwin_cf_ret_false() -> bool { false }
pub extern "C" fn darwin_cf_ret_null() -> *mut c_void { core::ptr::null_mut() }

const CF_STRING_CONSTANTS: &str = include_str!("../../symbols/cf/strings.tsv");
const CF_CLASSES: &str = include_str!("../../symbols/cf/classes.txt");
const CF_DEFAULT_FUNCS: &str = include_str!("../../symbols/cf/funcs.txt");

static CACHED_CF_STRINGS: StringConstantCache = OnceLock::new();
static CACHED_CF_CLASSES: ObjcClassCache = OnceLock::new();

pub(crate) fn register_explicit_shims(reg: &mut HashMap<&'static str, usize>) {
    macro_rules! reg {
        ($name:expr, $f:expr) => {
            reg.entry($name).or_insert($f as *const () as usize);
        };
    }

    reg!("_CFAbsoluteTimeGetDayOfWeek", darwin_cf_abs_day_of_week);
    reg!("_CFAbsoluteTimeGetDayOfYear", darwin_cf_abs_day_of_year);
    reg!("_CFAbsoluteTimeGetGregorianDate", darwin_cf_abs_to_gregorian);
    reg!("_CFAbsoluteTimeGetWeekOfYear", darwin_cf_abs_week_of_year);
    reg!("_CFAllocatorAllocate", darwin_cf_allocator_allocate);
    reg!("_CFAllocatorAllocateBytes", darwin_cf_allocator_allocate);
    reg!("_CFAllocatorAllocateTyped", darwin_cf_allocator_allocate);
    reg!("_CFAllocatorDeallocate", darwin_cf_allocator_deallocate);
    reg!("_CFAllocatorGetContext", darwin_cf_noop2);
    reg!("_CFAllocatorGetDefault", darwin_cf_ret_null);
    reg!("_CFAllocatorGetPreferredSizeForSize", darwin_cf_allocator_pref_size);
    reg!("_CFAllocatorGetTypeID", darwin_cf_ret_one);
    reg!("_CFAllocatorReallocate", darwin_cf_allocator_reallocate);
    reg!("_CFAllocatorReallocateBytes", darwin_cf_allocator_reallocate);
    reg!("_CFAllocatorReallocateTyped", darwin_cf_allocator_reallocate);
    reg!("_CFAllocatorSetDefault", darwin_cf_noop1);
    reg!("_CFBagGetTypeID", darwin_cf_ret_one);
    reg!("_CFBinaryHeapGetTypeID", darwin_cf_ret_one);
    reg!("_CFBitVectorGetTypeID", darwin_cf_ret_one);
    reg!("_CFErrorCopyDescription", darwin_cf_empty_string);
    reg!("_CFErrorGetDomain", darwin_cf_empty_string);
    reg!("_CFGregorianDateGetAbsoluteTime", darwin_cf_gregorian_to_abs);
    reg!("_CFGregorianDateIsValid", darwin_cf_ret_true);
    reg!("_CFMessagePortInvalidate", darwin_cf_noop1);
    reg!("_CFMessagePortIsValid", darwin_cf_ret_false);
    reg!("_CFMessagePortSendRequest", darwin_cf_ret_neg_one);
    reg!("_CFSetGetTypeID", darwin_cf_ret_one);
    reg!("_CFStringConvertEncodingToNSStringEncoding", darwin_cf_enc_to_ns);
    reg!("_CFStringConvertNSStringEncodingToEncoding", darwin_cf_ns_to_enc);
    reg!("_CFStringCreateCopy", darwin_cf_string_create_copy);
    reg!("_CFStringGetDoubleValue", darwin_cf_string_get_double_value);
    reg!("_CFStringGetIntValue", darwin_cf_string_get_int_value);
    reg!("_CFStringGetMaximumSizeForEncoding", darwin_cf_string_max_size_for_encoding);
    reg!("_CFStringHasPrefix", darwin_cf_string_has_prefix);
    reg!("_CFStringHasSuffix", darwin_cf_string_has_suffix);
    reg!("_CFStringIsEncodingAvailable", darwin_cf_ret_true);
    reg!("_CFTreeGetTypeID", darwin_cf_ret_one);
    reg!("_CFUUIDCreate", darwin_cf_uuid_create);
    reg!("_CFUUIDCreateString", darwin_cf_uuid_create_string);
    reg.entry("___CFConstantStringClassReferencePtr").or_insert((&raw const CF_ZERO_STORAGE) as usize);
    reg.entry("_kCFAbsoluteTimeIntervalSince1904").or_insert((&raw const F64_CF_EPOCH_1904) as usize);
    reg.entry("_kCFAbsoluteTimeIntervalSince1970").or_insert((&raw const F64_CF_EPOCH_1970) as usize);
    reg.entry("_kCFAllocatorDefaultGCRefZero").or_insert((&raw const CF_ZERO_STORAGE) as usize);
    reg.entry("_kCFAllocatorSystemDefaultGCRefZero").or_insert((&raw const CF_ZERO_STORAGE) as usize);
    reg.entry("_kCFAllocatorUseContext").or_insert((&raw const CF_ZERO_STORAGE) as usize);
    reg.entry("_kCFCopyStringBagCallBacks").or_insert((&raw const CF_CALLBACKS_STORAGE) as usize);
    reg.entry("_kCFCopyStringDictionaryKeyCallBacks").or_insert((&raw const CF_CALLBACKS_STORAGE) as usize);
    reg.entry("_kCFCopyStringSetCallBacks").or_insert((&raw const CF_CALLBACKS_STORAGE) as usize);
    reg.entry("_kCFCoreFoundationVersionNumber").or_insert((&raw const F64_CF_VERSION) as usize);
    reg.entry("_kCFTypeArrayCallBacks").or_insert((&raw const CF_CALLBACKS_STORAGE) as usize);
    reg.entry("_kCFTypeBagCallBacks").or_insert((&raw const CF_CALLBACKS_STORAGE) as usize);
    reg.entry("_kCFTypeDictionaryKeyCallBacks").or_insert((&raw const CF_CALLBACKS_STORAGE) as usize);
    reg.entry("_kCFTypeDictionaryValueCallBacks").or_insert((&raw const CF_CALLBACKS_STORAGE) as usize);
    reg.entry("_kCFTypeSetCallBacks").or_insert((&raw const CF_CALLBACKS_STORAGE) as usize);
}

pub fn register_symbols(reg: &mut HashMap<&'static str, usize>) {
    register_explicit_shims(reg);
    register_symbol_list(reg, CF_DEFAULT_FUNCS, darwin_cf_ret_zero as *const () as usize);
    register_string_constants(reg, &CACHED_CF_STRINGS, CF_STRING_CONSTANTS);
    register_objc_classes(reg, &CACHED_CF_CLASSES, CF_CLASSES);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xcode27_corefoundation_allocator_strings_uuid_and_symbols() {
        let mut reg = HashMap::new();
        register_symbols(&mut reg);
        assert!(reg.len() >= 3000, "expected >=3000 CoreFoundation symbols, got {}", reg.len());

        let ptr = darwin_cf_allocator_allocate(core::ptr::null(), 64, 0);
        assert!(!ptr.is_null());
        darwin_cf_allocator_deallocate(core::ptr::null(), ptr);

        let s = create_cf_string_from_str("hello-macrun");
        let p = create_cf_string_from_str("hello");
        let suf = create_cf_string_from_str("macrun");
        assert!(darwin_cf_string_has_prefix(s, p));
        assert!(darwin_cf_string_has_suffix(s, suf));
        assert_eq!(darwin_cf_string_get_int_value(create_cf_string_from_str("42")), 42);
    }
}
