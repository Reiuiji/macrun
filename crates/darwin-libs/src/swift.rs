//! Minimal Swift 5+ x86_64 runtime & Foundation bridging thunks (`libswiftCore`, `libswiftFoundation`).
//!
//! Implements:
//! - Swift 5 16-byte `String` ABI encoding/decoding (small inline UTF-8 `0xE0..0xEF`, immortal large
//!   UTF-8 `0x8000...` with `nativeBias = 32`, native heap `__StringStorage`, and bridged `NSString`)
//! - `String` <-> `NSString` Foundation bridging (`_unconditionallyBridgeFromObjectiveC`, `_bridgeToObjectiveC`, etc.)
//! - Core Swift runtime functions (`swift_allocObject`, `swift_retain`/`release`, `swift_bridgeObject*`,
//!   `swift_once`, `swift_beginAccess`/`endAccess`, `swift_getObjCClassMetadata`, `swift_dynamicCast*`,
//!   `swift_slowAlloc`/`Dealloc`, `swift_stdlib_random`, etc.)

use std::collections::HashMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::cf;

// ============================================================================
// Swift 5 x86_64 `String` ABI (16 bytes: rax = count_and_flags, rdx = object)
// ============================================================================

/// Native `__StringStorage` header size on 64-bit Swift 5 (`nativeBias`).
const SWIFT_STRING_NATIVE_BIAS: usize = 32;

/// Small UTF-8 discriminator nibble (`0xE0 | len` in byte 15).
const SMALL_UTF8_TAG_BYTE: u8 = 0xE0;

/// Immortal large string flag in `object` (bit 63 = isImmortal).
const LARGE_IMMORTAL_BIT: u64 = 0x8000_0000_0000_0000;

/// Flags in `count_and_flags` (bits 48..63) for large strings.
const FLAG_IS_ASCII: u64 = 1 << 63;
const FLAG_IS_NFC: u64 = 1 << 62;
const FLAG_IS_NATIVE: u64 = 1 << 60;

/// Swift 5 16-byte `String` value (returned in `rax:rdx` on x86_64 System V ABI).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SwiftString {
    pub count_and_flags: u64,
    pub object: u64,
}

/// Encode a Rust `&str` into a valid Swift 5 `String` (small inline for <= 15 bytes,
/// immortal UTF-8 buffer for > 15 bytes so Swift's `swift_bridgeObjectRetain`/`Release` are no-ops).
pub fn swift_string_from_str(s: &str) -> SwiftString {
    let bytes = s.as_bytes();
    if bytes.len() <= 15 {
        let mut raw = [0u8; 16];
        raw[..bytes.len()].copy_from_slice(bytes);
        raw[15] = SMALL_UTF8_TAG_BYTE | (bytes.len() as u8);
        return SwiftString {
            count_and_flags: u64::from_le_bytes(raw[0..8].try_into().unwrap()),
            object: u64::from_le_bytes(raw[8..16].try_into().unwrap()),
        };
    }

    // Allocate a null-terminated UTF-8 buffer prefixed by 32 bytes so `ptr + 32` is UTF-8 start.
    // For immortal large strings (`LARGE_IMMORTAL_BIT`), `FLAG_IS_NATIVE` (`isTailAllocated`) must
    // be 0 so real `libswiftCore.dylib` reads the length from `count_and_flags` rather than a
    // `__StringStorage` header at `base_ptr + 16`.
    let mut flags = FLAG_IS_NATIVE;
    if bytes.is_ascii() {
        flags |= FLAG_IS_ASCII | FLAG_IS_NFC;
    }
    let count_and_flags = ((bytes.len() as u64) & 0x0000_ffff_ffff_ffff) | flags;
    let mut buf = vec![0u8; SWIFT_STRING_NATIVE_BIAS + bytes.len() + 1];
    buf[16..24].copy_from_slice(&count_and_flags.to_le_bytes());
    buf[SWIFT_STRING_NATIVE_BIAS..SWIFT_STRING_NATIVE_BIAS + bytes.len()].copy_from_slice(bytes);
    let base_ptr = Box::into_raw(buf.into_boxed_slice()) as *const u8 as usize;
    let object = LARGE_IMMORTAL_BIT | (base_ptr as u64 & 0x00ff_ffff_ffff_ffff);
    SwiftString {
        count_and_flags,
        object,
    }
}

/// Decode a Swift 5 `String` into a Rust `String`.
pub fn read_swift_string(s: SwiftString) -> String {
    let top_byte = (s.object >> 56) as u8;
    let top_nibble = top_byte & 0xF0;

    // 1. Small string (`0xE0..0xFF`)
    if top_nibble == 0xE0 || top_nibble == 0xF0 {
        let len = (top_byte & 0x0F) as usize;
        let mut raw = [0u8; 16];
        raw[0..8].copy_from_slice(&s.count_and_flags.to_le_bytes());
        raw[8..16].copy_from_slice(&s.object.to_le_bytes());
        return String::from_utf8_lossy(&raw[..len.min(15)]).into_owned();
    }

    // 2. Bridged Cocoa NSString (`0x40..0x7F` or `0xC0..0xDF` where bit 62 = isBridged)
    let is_bridged = (s.object & (1u64 << 62)) != 0;
    let ptr = (s.object & 0x0000_ffff_ffff_ffff) as usize;
    if ptr < 0x10000 || ptr >= 0x0000_7fff_ffff_ffff {
        return String::new();
    }
    if is_bridged {
        return cf::read_cf_string(ptr as *const c_void).unwrap_or_default();
    }

    // 3. Large native or immortal contiguous UTF-8 string (`ptr + 32` is UTF-8 start)
    let len = (s.count_and_flags & 0x0000_ffff_ffff_ffff) as usize;
    if len == 0 || len > 16 * 1024 * 1024 {
        return String::new();
    }
    let utf8_ptr = (ptr + SWIFT_STRING_NATIVE_BIAS) as *const u8;
    let slice = unsafe { core::slice::from_raw_parts(utf8_ptr, len) };
    String::from_utf8_lossy(slice).into_owned()
}

// ============================================================================
// Foundation `String` <-> `NSString` bridging (`libswiftFoundation.dylib`)
// ============================================================================

/// `static String._unconditionallyBridgeFromObjectiveC(_ source: NSString?) -> String`
pub extern "C" fn swift_string_unconditionally_bridge_from_objc(
    ns_str: *const c_void,
) -> SwiftString {
    if ns_str.is_null() {
        return swift_string_from_str("");
    }
    let s = cf::read_cf_string(ns_str).unwrap_or_default();
    swift_string_from_str(&s)
}

/// `String._bridgeToObjectiveC() -> NSString`
pub extern "C" fn swift_string_bridge_to_objc(count_and_flags: u64, object: u64) -> *mut c_void {
    let s = read_swift_string(SwiftString {
        count_and_flags,
        object,
    });
    cf::create_cf_string_from_str(&s)
}

/// `Int._bridgeToObjectiveC() -> NSNumber` (`self: Int` is a 1-word value type passed in `rdi`)
pub extern "C" fn swift_int_bridge_to_objc(val: i64) -> *mut c_void {
    cf::cf_number_create(core::ptr::null(), 4, (&raw const val) as *const c_void)
}

/// `NSString.init(stringLiteral: StaticString)` (`rdi` = startPtr, `rsi` = utf8CodeUnitCount, `rdx` = flags)
pub extern "C" fn swift_nsstring_init_string_literal(
    start_ptr: *const u8,
    byte_len: usize,
    _flags: u8,
) -> *mut c_void {
    if start_ptr.is_null() || byte_len == 0 {
        return cf::create_cf_string_from_str("");
    }
    let slice = unsafe { core::slice::from_raw_parts(start_ptr, byte_len.min(1 << 20)) };
    let s = String::from_utf8_lossy(slice);
    cf::create_cf_string_from_str(&s)
}

/// `static String._conditionallyBridgeFromObjectiveC(_ source: NSString, result: inout String?) -> Bool`
pub extern "C" fn swift_string_conditionally_bridge_from_objc(
    ns_str: *const c_void,
    out_opt: *mut [u64; 2],
) -> u8 {
    if ns_str.is_null() || out_opt.is_null() {
        return 0;
    }
    let s = cf::read_cf_string(ns_str).unwrap_or_default();
    let sw = swift_string_from_str(&s);
    unsafe {
        *out_opt = [sw.count_and_flags, sw.object];
    }
    1
}

/// `static String._forceBridgeFromObjectiveC(_ source: NSString, result: inout String?)`
pub extern "C" fn swift_string_force_bridge_from_objc(
    ns_str: *const c_void,
    out_opt: *mut [u64; 2],
) {
    let _ = swift_string_conditionally_bridge_from_objc(ns_str, out_opt);
}

/// `String.count.getter -> Int`
/// `StaticString.description.getter -> String`
pub extern "C" fn swift_static_string_description(
    start_ptr: *const u8,
    byte_size: usize,
    _flags: u8,
) -> SwiftString {
    if start_ptr.is_null() || byte_size == 0 {
        return swift_string_from_str("");
    }
    let slice = unsafe { core::slice::from_raw_parts(start_ptr, byte_size.min(1 << 20)) };
    let s = String::from_utf8_lossy(slice);
    swift_string_from_str(&s)
}

pub extern "C" fn swift_string_count(count_and_flags: u64, object: u64) -> isize {
    let s = read_swift_string(SwiftString {
        count_and_flags,
        object,
    });
    s.chars().count() as isize
}

/// `String.UTF16View._nativeGetOffset(for: String.Index) -> Int`
pub extern "C" fn swift_string_utf16_native_offset(
    index_raw_bits: u64,
    count_and_flags: u64,
    object: u64,
) -> isize {
    let s = read_swift_string(SwiftString {
        count_and_flags,
        object,
    });
    let byte_off = ((index_raw_bits >> 16) as usize).min(s.len());
    let mut utf16 = 0usize;
    let mut b = 0usize;
    for ch in s.chars() {
        if b >= byte_off {
            break;
        }
        utf16 += ch.len_utf16();
        b += ch.len_utf8();
    }
    utf16 as isize
}

/// `String.UTF8View._foreignCount() -> Int`
pub extern "C" fn swift_string_utf8_foreign_count(count_and_flags: u64, object: u64) -> isize {
    let s = read_swift_string(SwiftString {
        count_and_flags,
        object,
    });
    s.len() as isize
}

/// `String.Encoding.utf8.getter -> UInt` (NSUTF8StringEncoding = 4)
pub extern "C" fn swift_string_encoding_utf8() -> usize {
    4
}

/// `String.append(_ other: String)` (`rdi` = other.cf, `rsi` = other.obj, `r13` = &mut self in Swift ABI;
/// we also provide a safe no-op/C-callable stub for non-swiftself callers).
pub extern "C" fn swift_string_append_noop(_cf: u64, _obj: u64) {}

/// `String.hashValue.getter -> Int`
pub extern "C" fn swift_string_hash_value(count_and_flags: u64, object: u64) -> isize {
    let s = read_swift_string(SwiftString {
        count_and_flags,
        object,
    });
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in s.as_bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h as isize
}

/// `String.hash(into hasher: inout Hasher)`
/// On x86_64 Swift ABI: `rdi` = `inout Hasher` (`*mut [u64; 9]`), `rsi` = `count_and_flags`, `rdx` = `object`.
pub extern "C" fn swift_string_hash_into(
    hasher: *mut [u64; 9],
    count_and_flags: u64,
    object: u64,
) {
    if hasher.is_null() {
        return;
    }
    let s = read_swift_string(SwiftString {
        count_and_flags,
        object,
    });
    let st = unsafe { &mut *hasher };
    let mut h = st[0];
    if h == 0 {
        h = 0xcbf2_9ce4_8422_2325;
    }
    for &b in s.as_bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h ^= (s.len() as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    st[0] = h;
    st[1] = st[1].wrapping_add(1);
}

extern "C" fn swift_hasher_init_seed_impl(out: *mut [u64; 9], seed: u64) {
    if out.is_null() {
        return;
    }
    unsafe {
        (*out) = [0u64; 9];
        (*out)[0] = seed ^ 0xcbf2_9ce4_8422_2325;
        (*out)[1] = 1;
    }
}

#[unsafe(naked)]
pub unsafe extern "C" fn swift_hasher_init_seed() {
    core::arch::naked_asm!(
        "mov rsi, rdi",
        "mov rdi, rax",
        "jmp {inner}",
        inner = sym swift_hasher_init_seed_impl,
    );
}

extern "C" fn swift_hasher_combine_usize_impl(hasher: *mut [u64; 9], val: u64) {
    if hasher.is_null() {
        return;
    }
    let st = unsafe { &mut *hasher };
    let mut h = st[0];
    h ^= val.wrapping_mul(0x9e37_79b9_7f4a_7c15);
    h = h.rotate_left(27).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    st[0] = h;
    st[1] = st[1].wrapping_add(1);
}

#[unsafe(naked)]
pub unsafe extern "C" fn swift_hasher_combine_usize() {
    core::arch::naked_asm!(
        "mov rsi, rdi",
        "mov rdi, r13",
        "jmp {inner}",
        inner = sym swift_hasher_combine_usize_impl,
    );
}

extern "C" fn swift_hasher_finalize_impl(hasher: *mut [u64; 9]) -> isize {
    if hasher.is_null() {
        return 0;
    }
    let st = unsafe { &*hasher };
    let mut z = st[0] ^ st[1].wrapping_mul(0x94d0_49bb_1331_11eb);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    (z ^ (z >> 31)) as isize
}

#[unsafe(naked)]
pub unsafe extern "C" fn swift_hasher_finalize() -> isize {
    core::arch::naked_asm!(
        "mov rdi, r13",
        "jmp {inner}",
        inner = sym swift_hasher_finalize_impl,
    );
}

pub extern "C" fn swift_stdlib_is_os_version_at_least(
    major: usize,
    minor: usize,
    patch: usize,
) -> u8 {
    let os = darwin_sys::os_version::active_os_strings();
    let cur = (os.major as usize, os.minor as usize, os.patch as usize);
    let req = (major, minor, patch);
    u8::from(cur >= req)
}

#[repr(C)]
pub struct SwiftOperatingSystemVersion {
    pub major: isize,
    pub minor: isize,
    pub patch: isize,
}

pub extern "C" fn swift_stdlib_operating_system_version() -> SwiftOperatingSystemVersion {
    let os = darwin_sys::os_version::active_os_strings();
    SwiftOperatingSystemVersion {
        major: os.major as isize,
        minor: os.minor as isize,
        patch: os.patch as isize,
    }
}

pub extern "C" fn swift_noop_zero() -> usize {
    0
}

pub extern "C" fn swift_assertion_failure_noop() -> ! {
    // Do not abort host process on benign runtime checks unless truly unrecoverable; loop/exit cleanly.
    eprintln!("[macrun-swift] Swift assertionFailure intercepted");
    std::process::exit(1)
}

/// `_StringObject.sharedUTF8.getter -> UnsafeBufferPointer<UInt8>` (`{ ptr, count }`)
#[repr(C)]
pub struct SwiftBufferPtr {
    pub ptr: *const u8,
    pub count: usize,
}

pub extern "C" fn swift_string_object_shared_utf8(
    count_and_flags: u64,
    object: u64,
) -> SwiftBufferPtr {
    let s = read_swift_string(SwiftString {
        count_and_flags,
        object,
    });
    let bytes = s.into_bytes().into_boxed_slice();
    let len = bytes.len();
    let ptr = Box::into_raw(bytes) as *const u8;
    SwiftBufferPtr { ptr, count: len }
}

/// `_stringCompareInternal(_:_:_:_:expecting:) -> Bool`
pub extern "C" fn swift_string_compare_internal(
    lhs_cf: u64,
    lhs_obj: u64,
    _lhs_start: isize,
    _lhs_end: isize,
    rhs_cf: u64,
    rhs_obj: u64,
) -> u8 {
    let a = read_swift_string(SwiftString {
        count_and_flags: lhs_cf,
        object: lhs_obj,
    });
    let b = read_swift_string(SwiftString {
        count_and_flags: rhs_cf,
        object: rhs_obj,
    });
    u8::from(a == b)
}

// ============================================================================
// Swift Empty Collection Singletons & `Dictionary`/`Array` Foundation Bridging
// ============================================================================

#[repr(C)]
struct SwiftEmptyDictionaryStorage {
    isa: *const c_void,
    refcount: usize,
    count: isize,
    capacity: isize,
    scale_and_age: usize,
    seed: usize,
    raw_keys: *const c_void,
    raw_values: *const c_void,
    bitmap: usize,
}
unsafe impl Sync for SwiftEmptyDictionaryStorage {}

/// Immortal Swift 5/6 InlineRefCounts value (both `IsImmortal` bits set -> `swift_release` is a no-op).
const SWIFT_IMMORTAL_REFCOUNT: usize = usize::MAX;

static SWIFT_EMPTY_DICTIONARY_SINGLETON: SwiftEmptyDictionaryStorage =
    SwiftEmptyDictionaryStorage {
        isa: &raw const DUMMY_FULL_META.kind as *const c_void,
        refcount: SWIFT_IMMORTAL_REFCOUNT,
        count: 0,
        capacity: 0,
        scale_and_age: 0,
        seed: 0,
        raw_keys: core::ptr::null(),
        raw_values: core::ptr::null(),
        bitmap: 0,
    };

#[repr(C)]
struct SwiftEmptyArrayStorage {
    isa: *const c_void,
    refcount: usize,
    count: isize,
    capacity_and_flags: usize,
}
unsafe impl Sync for SwiftEmptyArrayStorage {}

static SWIFT_EMPTY_ARRAY_SINGLETON: SwiftEmptyArrayStorage = SwiftEmptyArrayStorage {
    isa: &raw const DUMMY_FULL_META.kind as *const c_void,
    refcount: SWIFT_IMMORTAL_REFCOUNT,
    count: 0,
    capacity_and_flags: 0,
};

fn live_swift_string_metadata() -> usize {
    let real = darwin_dyld::runtime::rt_dlsym(darwin_dyld::runtime::DARWIN_RTLD_DEFAULT, "_$sSSN");
    if real != 0 {
        real
    } else {
        (&raw const SWIFT_STRING_FULL_META.kind) as usize
    }
}

/// `static Dictionary._unconditionallyBridgeFromObjectiveC(_ source: NSDictionary?) -> [Key: Value]`
pub extern "C" fn swift_dict_bridge_from_objc(ns_dict: *const c_void) -> *const c_void {
    if !ns_dict.is_null() {
        // Populate a 1-bucket (`scale = 0`, mask = 0) native Swift `[String: Any]` storage
        // for `CFBundleName` if present so `Bundle.main.infoDictionary!["CFBundleName"] as! String`
        // (used by QLab's `QLog.defaultSubsystem`) succeeds without needing full hash-table layout.
        let key_cf = cf::create_cf_string_from_str("CFBundleName");
        let val_ptr = cf::cf_dictionary_get_value(ns_dict, key_cf);
        if let Some(val_str) = cf::read_cf_string(val_ptr) {
            let k_sw = swift_string_from_str("CFBundleName");
            let v_sw = swift_string_from_str(&val_str);
            let raw_key = Box::into_raw(Box::new(k_sw)) as *const c_void;
            let any_box: [u64; 4] = [
                v_sw.count_and_flags,
                v_sw.object,
                0,
                live_swift_string_metadata() as u64,
            ];
            let raw_val = Box::into_raw(Box::new(any_box)) as *const c_void;
            let storage = Box::new(SwiftEmptyDictionaryStorage {
                isa: &raw const DUMMY_FULL_META.kind as *const c_void,
                refcount: SWIFT_IMMORTAL_REFCOUNT,
                count: 1,
                capacity: 1,
                scale_and_age: 0, // scale = 0 -> bucketMask = 0 -> bucket 0
                seed: 0,
                raw_keys: raw_key,
                raw_values: raw_val,
                bitmap: 1, // bit 0 set -> bucket 0 occupied
            });
            return Box::into_raw(storage) as *const c_void;
        }
    }
    (&raw const SWIFT_EMPTY_DICTIONARY_SINGLETON) as *const c_void
}

/// `static Array._unconditionallyBridgeFromObjectiveC(_ source: NSArray?) -> [Element]`
pub extern "C" fn swift_array_bridge_from_objc(ns_arr: *const c_void) -> *const c_void {
    if ns_arr.is_null() {
        return (&raw const SWIFT_EMPTY_ARRAY_SINGLETON) as *const c_void;
    }
    // Tag with bit 62 (isCocoa) if it's a valid CF/NSArray, otherwise empty singleton
    let cnt = cf::cf_array_get_count(ns_arr);
    if cnt <= 0 {
        (&raw const SWIFT_EMPTY_ARRAY_SINGLETON) as *const c_void
    } else {
        ((ns_arr as usize) | (1usize << 62)) as *const c_void
    }
}

/// `Array._bridgeToObjectiveC() -> NSArray`
pub extern "C" fn swift_array_bridge_to_objc(arr_bits: usize) -> *mut c_void {
    if (arr_bits & (1usize << 62)) != 0 {
        return (arr_bits & 0x00ff_ffff_ffff_ffff) as *mut c_void;
    }
    cf::cf_array_create(core::ptr::null(), core::ptr::null(), 0, core::ptr::null())
}

/// `_CocoaArrayWrapper.endIndex.getter -> Int`
pub extern "C" fn swift_cocoa_array_end_index(ns_arr: *const c_void) -> isize {
    if ns_arr.is_null() {
        0
    } else {
        cf::cf_array_get_count(ns_arr)
    }
}

/// `_CocoaArrayWrapper.subscript.getter(_ i: Int) -> AnyObject`
pub extern "C" fn swift_cocoa_array_subscript(idx: isize, ns_arr: *const c_void) -> *const c_void {
    if ns_arr.is_null() || idx < 0 {
        core::ptr::null()
    } else {
        cf::cf_array_get_value_at_index(ns_arr, idx)
    }
}

// ============================================================================
// Foundation `URL`, `Data`, `Date`, `Locale`, `Error` Bridging
// ============================================================================

/// `URL` is stored as a single-word `CFURLRef` / `NSURL` pointer in our ABI.
pub extern "C" fn swift_url_bridge_from_objc(ns_url: *mut c_void) -> *mut c_void {
    if ns_url.is_null() {
        cf::cf_url_create_from_fs_rep(core::ptr::null(), c"/".as_ptr() as *const u8, 1, 1)
    } else {
        ns_url
    }
}

pub extern "C" fn swift_url_bridge_to_objc(url: *mut c_void) -> *mut c_void {
    url
}

pub extern "C" fn swift_url_path(url: *const c_void) -> SwiftString {
    let p = cf::read_cf_url_path(url).unwrap_or_default();
    swift_string_from_str(&p)
}

pub extern "C" fn swift_url_last_path_component(url: *const c_void) -> SwiftString {
    let p = cf::read_cf_url_path(url).unwrap_or_default();
    let last = std::path::Path::new(&p)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    swift_string_from_str(last)
}

pub extern "C" fn swift_url_deleting_last_path_component(url: *const c_void) -> *mut c_void {
    let p = cf::read_cf_url_path(url).unwrap_or_default();
    let parent = std::path::Path::new(&p)
        .parent()
        .map(|pp| pp.to_string_lossy().into_owned())
        .unwrap_or_else(|| "/".to_string());
    cf::cf_url_create_from_fs_rep(
        core::ptr::null(),
        parent.as_ptr(),
        parent.len() as isize,
        1,
    )
}

pub extern "C" fn swift_url_deleting_path_extension(url: *const c_void) -> *mut c_void {
    let p = cf::read_cf_url_path(url).unwrap_or_default();
    let mut pb = std::path::PathBuf::from(&p);
    pb.set_extension("");
    let s = pb.to_string_lossy().into_owned();
    cf::cf_url_create_from_fs_rep(core::ptr::null(), s.as_ptr(), s.len() as isize, 0)
}

pub extern "C" fn swift_url_appending_path_component(
    comp_cf: u64,
    comp_obj: u64,
    url: *const c_void,
) -> *mut c_void {
    let base = cf::read_cf_url_path(url).unwrap_or_default();
    let comp = read_swift_string(SwiftString {
        count_and_flags: comp_cf,
        object: comp_obj,
    });
    let joined = std::path::Path::new(&base)
        .join(&comp)
        .to_string_lossy()
        .into_owned();
    cf::cf_url_create_from_fs_rep(core::ptr::null(), joined.as_ptr(), joined.len() as isize, 0)
}

/// `Date` is a single `f64` (seconds since 2001-01-01, `CFAbsoluteTime`).
pub extern "C" fn swift_date_now() -> f64 {
    cf::cf_absolute_time_get_current()
}

pub extern "C" fn swift_date_bridge_from_objc(ns_date: *const c_void) -> f64 {
    if ns_date.is_null() {
        0.0
    } else {
        cf::cf_date_get_absolute_time(ns_date)
    }
}

pub extern "C" fn swift_date_bridge_to_objc(t: f64) -> *mut c_void {
    cf::cf_date_create(core::ptr::null(), t)
}

pub extern "C" fn swift_date_compare(other: f64, self_t: f64) -> isize {
    if self_t < other {
        -1
    } else if self_t > other {
        1
    } else {
        0
    }
}

/// `Locale` bridging
pub extern "C" fn swift_locale_autoupdating_current() -> *mut c_void {
    cf::cf_locale_copy_current()
}

pub extern "C" fn swift_locale_bridge_to_objc(loc: *mut c_void) -> *mut c_void {
    if loc.is_null() {
        cf::cf_locale_copy_current()
    } else {
        loc
    }
}

/// `Data` bridging (16-byte `SwiftString`-sized representation: `{ len, ptr }` or `CFDataRef`)
pub extern "C" fn swift_data_bridge_from_objc(ns_data: *const c_void) -> SwiftString {
    if ns_data.is_null() {
        return SwiftString {
            count_and_flags: 0,
            object: 0,
        };
    }
    let len = cf::cf_data_get_length(ns_data).max(0) as u64;
    SwiftString {
        count_and_flags: len,
        object: ns_data as u64,
    }
}

pub extern "C" fn swift_data_bridge_to_objc(len: u64, obj: u64) -> *mut c_void {
    let ptr = obj as *const c_void;
    if !ptr.is_null() && (obj as usize) >= 0x10000 && (obj as usize) < 0x0000_7fff_ffff_ffff {
        return ptr as *mut c_void;
    }
    cf::cf_data_create(core::ptr::null(), core::ptr::null(), len as isize)
}

pub extern "C" fn swift_data_append_noop(_cf: u64, _obj: u64) {}

/// `_convertErrorToNSError` / `_convertNSErrorToError`
pub extern "C" fn swift_convert_error_identity(err: *mut c_void) -> *mut c_void {
    err
}

// ============================================================================
// Core Swift runtime functions (`libswiftCore.dylib`)
// ============================================================================

#[repr(C)]
struct SwiftHeapObject {
    metadata: *const c_void,
    refcount: AtomicUsize,
}

unsafe extern "C" {
    fn calloc(nmemb: usize, size: usize) -> *mut c_void;
    fn malloc(size: usize) -> *mut c_void;
    fn free(ptr: *mut c_void);
}

pub extern "C" fn swift_alloc_object(
    metadata: *const c_void,
    required_size: usize,
    _required_alignment_mask: usize,
) -> *mut c_void {
    let sz = required_size.max(core::mem::size_of::<SwiftHeapObject>());
    let ptr = unsafe { calloc(1, sz) };
    if !ptr.is_null() {
        let obj = unsafe { &mut *(ptr as *mut SwiftHeapObject) };
        obj.metadata = metadata;
        // Swift strong refcount starts at 1 (bit 33 in real Swift, simple counter here).
        obj.refcount = AtomicUsize::new(1);
    }
    ptr
}

pub extern "C" fn swift_dealloc_object(
    obj: *mut c_void,
    _allocated_size: usize,
    _align_mask: usize,
) {
    if !obj.is_null() {
        unsafe { free(obj) };
    }
}

pub extern "C" fn swift_slow_alloc(size: usize, _align_mask: usize) -> *mut c_void {
    unsafe { malloc(size.max(1)) }
}

pub extern "C" fn swift_slow_dealloc(ptr: *mut c_void, _size: usize, _align_mask: usize) {
    if !ptr.is_null() {
        unsafe { free(ptr) };
    }
}

pub extern "C" fn swift_init_static_object(
    metadata: *const c_void,
    obj: *mut c_void,
) -> *mut c_void {
    if !obj.is_null() {
        unsafe {
            (*(obj as *mut SwiftHeapObject)).metadata = metadata;
        }
    }
    obj
}

pub extern "C" fn swift_retain(obj: *mut c_void) -> *mut c_void {
    obj
}

pub extern "C" fn swift_release(_obj: *mut c_void) {}

pub extern "C" fn swift_bridge_object_retain(obj: *mut c_void) -> *mut c_void {
    obj
}

pub extern "C" fn swift_bridge_object_retain_n(obj: *mut c_void, _n: u32) -> *mut c_void {
    obj
}

pub extern "C" fn swift_bridge_object_release(_obj: *mut c_void) {}

pub extern "C" fn swift_bridge_object_release_n(_obj: *mut c_void, _n: u32) {}

pub extern "C" fn swift_is_uniquely_referenced(_obj: *mut c_void) -> u8 {
    1
}

pub extern "C" fn swift_begin_access(
    _pointer: *mut c_void,
    _buffer: *mut c_void,
    _flags: usize,
    _pc: *mut c_void,
) {
}

pub extern "C" fn swift_end_access(_buffer: *mut c_void) {}

/// `swift_once(swift_once_t *predicate, void (*fn)(void *), void *context)`
pub extern "C" fn swift_once(
    predicate: *mut AtomicUsize,
    func: extern "C" fn(*mut c_void),
    context: *mut c_void,
) {
    if predicate.is_null() {
        return;
    }
    let pred = unsafe { &*predicate };
    if pred.load(Ordering::Acquire) == usize::MAX {
        return;
    }
    if pred
        .compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
    {
        func(context);
        pred.store(usize::MAX, Ordering::Release);
    } else {
        while pred.load(Ordering::Acquire) != usize::MAX {
            std::thread::yield_now();
        }
    }
}

pub extern "C" fn swift_get_objc_class_metadata(cls: *const c_void) -> *const c_void {
    cls
}

pub extern "C" fn swift_get_object_type(obj: *const c_void) -> *const c_void {
    if (obj as usize) < 0x10000 || (obj as usize) >= 0x0000_7fff_ffff_ffff {
        return core::ptr::null();
    }
    unsafe { *(obj as *const *const c_void) }
}

pub extern "C" fn swift_dynamic_cast_objc_class(
    obj: *mut c_void,
    target_cls: *const c_void,
) -> *mut c_void {
    if obj.is_null() || target_cls.is_null() {
        return core::ptr::null_mut();
    }
    if crate::objc::objc_opt_is_kind_of_class(obj, target_cls) != 0 {
        obj
    } else {
        core::ptr::null_mut()
    }
}

pub extern "C" fn swift_dynamic_cast(
    dest: *mut c_void,
    src: *mut c_void,
    src_type: *const c_void,
    target_type: *const c_void,
    _flags: usize,
) -> u8 {
    if dest.is_null() || src.is_null() {
        return 0;
    }
    let any_meta = (&raw const SWIFT_ANY_FULL_META.kind) as *const c_void;
    let str_meta = (&raw const SWIFT_STRING_FULL_META.kind) as *const c_void;
    if src_type == any_meta {
        let box4 = unsafe { *(src as *const [u64; 4]) };
        let inner_meta = box4[3] as usize as *const c_void;
        if inner_meta == target_type || target_type == str_meta {
            if target_type == str_meta {
                unsafe {
                    *(dest as *mut [u64; 2]) = [box4[0], box4[1]];
                }
            } else {
                unsafe {
                    *(dest as *mut u64) = box4[0];
                }
            }
            return 1;
        }
    }
    if src_type == target_type {
        if target_type == str_meta {
            unsafe {
                *(dest as *mut [u64; 2]) = *(src as *const [u64; 2]);
            }
        } else {
            unsafe {
                *(dest as *mut u64) = *(src as *const u64);
            }
        }
        return 1;
    }
    0
}

pub extern "C" fn swift_get_witness_table(
    _conformance: *const c_void,
    _type_metadata: *const c_void,
    _instantiation_args: *const *const c_void,
) -> *const c_void {
    static DUMMY_WT: [usize; 16] = [0; 16];
    (&raw const DUMMY_WT) as *const c_void
}

// ============================================================================
// Real Swift 5 Value Witness Table & Metadata (1-word / 8-byte POD layout)
// ============================================================================

extern "C" fn vwt_copy_word(
    dest: *mut c_void,
    src: *mut c_void,
    _self_meta: *const c_void,
) -> *mut c_void {
    if !dest.is_null() && !src.is_null() {
        unsafe { *(dest as *mut usize) = *(src as *const usize) };
    }
    dest
}

extern "C" fn vwt_copy_2words(
    dest: *mut c_void,
    src: *mut c_void,
    _self_meta: *const c_void,
) -> *mut c_void {
    if !dest.is_null() && !src.is_null() {
        unsafe {
            *(dest as *mut [usize; 2]) = *(src as *const [usize; 2]);
        }
    }
    dest
}

extern "C" fn vwt_copy_4words(
    dest: *mut c_void,
    src: *mut c_void,
    _self_meta: *const c_void,
) -> *mut c_void {
    if !dest.is_null() && !src.is_null() {
        unsafe {
            *(dest as *mut [usize; 4]) = *(src as *const [usize; 4]);
        }
    }
    dest
}

extern "C" fn vwt_destroy_noop(_obj: *mut c_void, _self_meta: *const c_void) {}

extern "C" fn vwt_get_enum_tag_single_payload(
    val: *const c_void,
    empty_cases: u32,
    _self_meta: *const c_void,
) -> u32 {
    if empty_cases == 0 || val.is_null() {
        return 0;
    }
    let w = unsafe { *(val as *const usize) };
    if w == 0 { 1 } else { 0 }
}

extern "C" fn vwt_store_enum_tag_single_payload(
    val: *mut c_void,
    which_case: u32,
    empty_cases: u32,
    _self_meta: *const c_void,
) {
    if empty_cases == 0 || val.is_null() {
        return;
    }
    if which_case != 0 {
        unsafe { *(val as *mut usize) = 0 };
    }
}

extern "C" fn vwt_get_enum_tag_full(val: *const c_void, _self_meta: *const c_void) -> u32 {
    if val.is_null() {
        return 0;
    }
    unsafe { *(val as *const u32) }
}

extern "C" fn vwt_destructive_project_enum_data(_val: *mut c_void, _self_meta: *const c_void) {}

extern "C" fn vwt_destructive_inject_enum_tag(
    val: *mut c_void,
    tag: u32,
    _self_meta: *const c_void,
) {
    if !val.is_null() {
        unsafe { *(val as *mut u32) = tag };
    }
}

#[repr(C)]
struct SwiftVwt {
    init_buf_with_copy: *const (),
    destroy: *const (),
    init_with_copy: *const (),
    assign_with_copy: *const (),
    init_with_take: *const (),
    assign_with_take: *const (),
    get_enum_tag: *const (),
    store_enum_tag: *const (),
    size: usize,
    stride: usize,
    flags_and_xi: usize,
    // EnumValueWitnessTable extension (offsets 0x58, 0x60, 0x68):
    get_enum_tag_full: *const (),
    destructive_project_enum_data: *const (),
    destructive_inject_enum_tag: *const (),
}
unsafe impl Sync for SwiftVwt {}

#[repr(C)]
struct SwiftStructDescriptor {
    flags: u32,
    parent: i32,
    name_rel: i32,
    access_fn_rel: std::sync::atomic::AtomicI32,
    fields_rel: i32,
    num_fields: u32,
    field_offset_vector_offset: u32,
    name_bytes: [u8; 16],
}

/// Valid non-generic Swift 5/6 `StructDescriptor` (`kind = Struct (0x11) | IsUnique (0x40) = 0x51`).
/// `name_rel = 20` points from field offset 8 (`name_rel`) to offset 28 (`name_bytes`).
/// `access_fn_rel` is initialized at runtime in `register_symbols` to the relative offset
/// to `swift_metadata_accessor_dummy` so real `libswiftCore.dylib` can instantiate generics
/// like `Array<OS_dispatch_queue.Attributes>` via `swift_getTypeByMangledNameInContext`.
static DUMMY_STRUCT_DESCRIPTOR: SwiftStructDescriptor = SwiftStructDescriptor {
    flags: 0x0000_0051,
    parent: 0,
    name_rel: 20,
    access_fn_rel: std::sync::atomic::AtomicI32::new(0),
    fields_rel: 0,
    num_fields: 0,
    field_offset_vector_offset: 0,
    name_bytes: *b"MacrunSwiftType\0",
};

#[repr(C)]
struct FullSwiftMetadata {
    vwt: *const SwiftVwt,
    kind: usize,
    desc: *const SwiftStructDescriptor,
    reserved: [usize; 6],
}
unsafe impl Sync for FullSwiftMetadata {}

static WORD_VWT: SwiftVwt = SwiftVwt {
    init_buf_with_copy: vwt_copy_word as *const (),
    destroy: vwt_destroy_noop as *const (),
    init_with_copy: vwt_copy_word as *const (),
    assign_with_copy: vwt_copy_word as *const (),
    init_with_take: vwt_copy_word as *const (),
    assign_with_take: vwt_copy_word as *const (),
    get_enum_tag: vwt_get_enum_tag_single_payload as *const (),
    store_enum_tag: vwt_store_enum_tag_single_payload as *const (),
    size: 8,
    stride: 8,
    flags_and_xi: (1usize << 32) | 7, // alignmentMask = 7 (8-byte align), extraInhabitantCount = 1
    get_enum_tag_full: vwt_get_enum_tag_full as *const (),
    destructive_project_enum_data: vwt_destructive_project_enum_data as *const (),
    destructive_inject_enum_tag: vwt_destructive_inject_enum_tag as *const (),
};

static TWO_WORD_VWT: SwiftVwt = SwiftVwt {
    init_buf_with_copy: vwt_copy_2words as *const (),
    destroy: vwt_destroy_noop as *const (),
    init_with_copy: vwt_copy_2words as *const (),
    assign_with_copy: vwt_copy_2words as *const (),
    init_with_take: vwt_copy_2words as *const (),
    assign_with_take: vwt_copy_2words as *const (),
    get_enum_tag: vwt_get_enum_tag_single_payload as *const (),
    store_enum_tag: vwt_store_enum_tag_single_payload as *const (),
    size: 16,
    stride: 16,
    flags_and_xi: 7,
    get_enum_tag_full: vwt_get_enum_tag_full as *const (),
    destructive_project_enum_data: vwt_destructive_project_enum_data as *const (),
    destructive_inject_enum_tag: vwt_destructive_inject_enum_tag as *const (),
};

static FOUR_WORD_VWT: SwiftVwt = SwiftVwt {
    init_buf_with_copy: vwt_copy_4words as *const (),
    destroy: vwt_destroy_noop as *const (),
    init_with_copy: vwt_copy_4words as *const (),
    assign_with_copy: vwt_copy_4words as *const (),
    init_with_take: vwt_copy_4words as *const (),
    assign_with_take: vwt_copy_4words as *const (),
    get_enum_tag: vwt_get_enum_tag_single_payload as *const (),
    store_enum_tag: vwt_store_enum_tag_single_payload as *const (),
    size: 32,
    stride: 32,
    flags_and_xi: 7,
    get_enum_tag_full: vwt_get_enum_tag_full as *const (),
    destructive_project_enum_data: vwt_destructive_project_enum_data as *const (),
    destructive_inject_enum_tag: vwt_destructive_inject_enum_tag as *const (),
};

static DUMMY_FULL_META: FullSwiftMetadata = FullSwiftMetadata {
    vwt: &raw const WORD_VWT,
    kind: 0x200, // MetadataKind::Struct
    desc: &raw const DUMMY_STRUCT_DESCRIPTOR,
    reserved: [0; 6],
};

static SWIFT_STRING_FULL_META: FullSwiftMetadata = FullSwiftMetadata {
    vwt: &raw const TWO_WORD_VWT,
    kind: 0x200,
    desc: &raw const DUMMY_STRUCT_DESCRIPTOR,
    reserved: [0; 6],
};

static SWIFT_ANY_FULL_META: FullSwiftMetadata = FullSwiftMetadata {
    vwt: &raw const FOUR_WORD_VWT,
    kind: 0x303, // MetadataKind::Existential
    desc: core::ptr::null(),
    reserved: [0; 6],
};

#[inline]
fn dummy_metadata_ptr() -> *const c_void {
    (&raw const DUMMY_FULL_META.kind) as *const c_void
}

/// Swift metadata response struct (`{ metadata, state }`, returned in `rax:rdx`).
#[repr(C)]
pub struct MetadataResponse {
    pub value: *const c_void,
    pub state: usize,
}

pub extern "C" fn swift_get_foreign_type_metadata(
    _request: usize,
    non_unique: *const c_void,
) -> MetadataResponse {
    MetadataResponse {
        value: if non_unique.is_null() {
            dummy_metadata_ptr()
        } else {
            non_unique
        },
        state: 0,
    }
}

pub extern "C" fn swift_get_singleton_metadata(
    _request: usize,
    _desc: *const c_void,
) -> MetadataResponse {
    MetadataResponse {
        value: dummy_metadata_ptr(),
        state: 0,
    }
}

pub extern "C" fn swift_get_type_by_mangled_name(
    _state: usize,
    _name: *const u8,
    _len: usize,
    _ctx: *const c_void,
    _args: *const c_void,
) -> *const c_void {
    dummy_metadata_ptr()
}

pub extern "C" fn swift_init_struct_metadata(
    _self_meta: *mut c_void,
    _flags: usize,
    _num_fields: usize,
    _field_types: *const *const c_void,
    _field_offsets: *mut u32,
) {
}

pub extern "C" fn swift_update_class_metadata2(
    _self_meta: *mut c_void,
    _flags: usize,
    _num_fields: usize,
    _field_types: *const *const c_void,
    _field_offsets: *mut usize,
) -> *const c_void {
    core::ptr::null()
}

pub extern "C" fn swift_array_destroy(
    _begin: *mut c_void,
    _count: usize,
    _self_meta: *const c_void,
) {
}

pub extern "C" fn swift_array_init_with_copy(
    _dest: *mut c_void,
    _src: *mut c_void,
    _count: usize,
    _self_meta: *const c_void,
) {
}

pub extern "C" fn swift_get_enum_tag_single_payload_generic(
    _value: *const c_void,
    _empty_cases: u32,
    _payload_type: *const c_void,
    _get_extra_tag: *const c_void,
) -> u32 {
    0
}

pub extern "C" fn swift_store_enum_tag_single_payload_generic(
    _value: *mut c_void,
    _which_case: u32,
    _empty_cases: u32,
    _payload_type: *const c_void,
    _store_extra_tag: *const c_void,
) {
}

#[repr(C)]
pub struct SwiftErrorBox {
    pub error: *mut c_void,
    pub value: *mut c_void,
}

pub extern "C" fn swift_alloc_error(
    type_meta: *const c_void,
    _conformance: *const c_void,
    _initial_value: *mut c_void,
    _is_take: u8,
) -> SwiftErrorBox {
    let mem = swift_alloc_object(type_meta, 64, 7);
    let val = if mem.is_null() {
        core::ptr::null_mut()
    } else {
        unsafe { (mem as *mut u8).add(32) as *mut c_void }
    };
    SwiftErrorBox {
        error: mem,
        value: val,
    }
}

pub extern "C" fn swift_get_error_value(
    error_obj: *const c_void,
    _scratch: *mut *mut c_void,
    out: *mut [usize; 3],
) {
    if !out.is_null() {
        let val = if error_obj.is_null() {
            0
        } else {
            (error_obj as usize) + 32
        };
        unsafe {
            *out = [val, dummy_metadata_ptr() as usize, 0];
        }
    }
}

pub extern "C" fn swift_will_throw() {}

pub extern "C" fn swift_deleted_method_error() {
    eprintln!("[macrun-swift] swift_deletedMethodError called");
    std::process::abort();
}

pub extern "C" fn swift_is_escaping_closure(
    _obj: *mut c_void,
    _file: *const u8,
    _file_len: usize,
    _file_ascii: u8,
    _line: u32,
    _col: u32,
) -> u8 {
    0
}

pub extern "C" fn swift_stdlib_random(buf: *mut u8, nbytes: usize) {
    if buf.is_null() || nbytes == 0 {
        return;
    }
    static SEED: AtomicUsize = AtomicUsize::new(0x9e37_79b9_7f4a_7c15);
    let mut x = SEED.fetch_add(0x517c_c1b7_2722_0a95, Ordering::Relaxed) as u64;
    for i in 0..nbytes {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        unsafe { *buf.add(i) = (x & 0xff) as u8 };
    }
}

// ============================================================================
// `libswiftos.dylib` (`os.Logger` and `OSLogType`)
// ============================================================================

static OS_LOG_DUMMY_OBJ: usize = 0;
static OS_LOGGER_DESCRIPTOR: [usize; 8] = [0; 8];

/// `os.Logger.init(subsystem:category:)` -> returns `OS_os_log` pointer
pub extern "C" fn swift_os_logger_init(
    _sub_cf: u64,
    _sub_obj: u64,
    _cat_cf: u64,
    _cat_obj: u64,
) -> *const c_void {
    (&raw const OS_LOG_DUMMY_OBJ) as *const c_void
}

/// `os.Logger.logObject.getter` -> returns `OS_os_log` pointer
pub extern "C" fn swift_os_logger_log_object(self_val: *const c_void) -> *const c_void {
    if self_val.is_null() {
        (&raw const OS_LOG_DUMMY_OBJ) as *const c_void
    } else {
        self_val
    }
}

/// `os.getNullTerminatedUTF8PointerImpl(_:storingStringOwnersIn:)`
pub extern "C" fn swift_os_get_utf8_ptr(
    count_and_flags: u64,
    object: u64,
    _storage: *mut c_void,
) -> *const u8 {
    let s = read_swift_string(SwiftString {
        count_and_flags,
        object,
    });
    if let Ok(cs) = std::ffi::CString::new(s) {
        cs.into_raw() as *const u8
    } else {
        c"".as_ptr() as *const u8
    }
}

pub extern "C" fn swift_os_log_type_default() -> u8 {
    0x00
}
pub extern "C" fn swift_os_log_type_info() -> u8 {
    0x01
}
pub extern "C" fn swift_os_log_type_debug() -> u8 {
    0x02
}
pub extern "C" fn swift_os_log_type_error() -> u8 {
    0x10
}
pub extern "C" fn swift_os_log_type_fault() -> u8 {
    0x11
}

// ============================================================================
// `CryptoKit` minimal resilient ABI thunks (P521, SharedSecret, SymmetricKey, ChaChaPoly, SHA512)
// ============================================================================

static CRYPTOKIT_DESCRIPTOR: [usize; 8] = [0; 8];
static CRYPTOKIT_WITNESS: [usize; 16] = [0; 16];

extern "C" fn swift_noop_witness() -> usize {
    0
}

/// Minimal Swift 5 `ProtocolConformanceDescriptor` + inline `WitnessTable` so real
/// `libswiftCore.dylib` `swift_getWitnessTable` returns a non-null witness table without crashing.
#[repr(C, align(8))]
struct SwiftDummyConformanceBundle {
    // offset 0: ProtocolConformanceDescriptor (16 bytes)
    protocol_rel: i32,              // 0 + 16 -> offset 16
    type_ref_rel: i32,              // 0
    witness_table_pattern_rel: i32, // 8 + 24 -> offset 32
    flags: u32,                     // 0 (non-generic, non-resilient)
    // offset 16: minimal ProtocolDescriptor (16 bytes)
    proto_flags: u32,
    proto_parent: i32,
    proto_name: i32,
    proto_num_reqs: u32,
    // offset 32: inline WitnessTable (64 entries — covers large stdlib protocols like SetAlgebra)
    witness_table: [*const (); 64],
}

unsafe impl Sync for SwiftDummyConformanceBundle {}

static SWIFT_DUMMY_CONFORMANCE: SwiftDummyConformanceBundle = SwiftDummyConformanceBundle {
    protocol_rel: 16,
    type_ref_rel: 0,
    witness_table_pattern_rel: 24,
    flags: 0,
    proto_flags: 0x3,
    proto_parent: 0,
    proto_name: 0,
    proto_num_reqs: 0,
    witness_table: [swift_noop_witness as *const (); 64],
};

#[repr(transparent)]
struct SyncWitnessTable([*const (); 32]);
unsafe impl Sync for SyncWitnessTable {}

/// Sub-protocol witness table (used for `Equatable` and `ExpressibleByArrayLiteral` base slots in `SetAlgebra`).
static SWIFT_SUB_WITNESS_TABLE: SyncWitnessTable =
    SyncWitnessTable([swift_noop_witness as *const (); 32]);

/// `SetAlgebra` conformance descriptor: slots `[1]` (`Equatable`) and `[2]` (`ExpressibleByArrayLiteral`)
/// hold pointers to `SWIFT_SUB_WITNESS_TABLE`; slots `[3..64]` hold `swift_noop_witness`.
static SWIFT_SET_ALGEBRA_CONFORMANCE: SwiftDummyConformanceBundle = {
    let mut wt = [swift_noop_witness as *const (); 64];
    wt[1] = (&raw const SWIFT_SUB_WITNESS_TABLE) as *const ();
    wt[2] = (&raw const SWIFT_SUB_WITNESS_TABLE) as *const ();
    SwiftDummyConformanceBundle {
        protocol_rel: 16,
        type_ref_rel: 0,
        witness_table_pattern_rel: 24,
        flags: 0,
        proto_flags: 0x3,
        proto_parent: 0,
        proto_name: 0,
        proto_num_reqs: 0,
        witness_table: wt,
    }
};

/// Resilient CryptoKit constructor / value stub (writes non-zero handle `1` to `rax`/`rdi` if valid).
pub extern "C" fn cryptokit_noop_init() -> usize {
    1
}

pub extern "C" fn cryptokit_raw_representation() -> SwiftString {
    // 66-byte dummy P521 raw key representation as CFData
    let buf = [0x42u8; 66];
    let cf_data = cf::cf_data_create(core::ptr::null(), buf.as_ptr(), buf.len() as isize);
    SwiftString {
        count_and_flags: buf.len() as u64,
        object: cf_data as u64,
    }
}

pub extern "C" fn cryptokit_witness_accessor() -> *const c_void {
    (&raw const CRYPTOKIT_WITNESS) as *const c_void
}

static DISPATCH_AUTORELEASE_INHERIT: usize = 0;

pub extern "C" fn swift_dispatch_qos_zero() -> SwiftString {
    SwiftString {
        count_and_flags: 0,
        object: 0,
    }
}

pub extern "C" fn swift_dispatch_queue_main() -> *const c_void {
    (&raw const crate::dispatch::DISPATCH_MAIN_Q) as *const c_void
}

pub extern "C" fn swift_dispatch_queue_init(
    label_lo: u64,
    label_hi: u64,
) -> *mut c_void {
    let label = read_swift_string(SwiftString {
        count_and_flags: label_lo,
        object: label_hi,
    });
    let c_label = std::ffi::CString::new(label).unwrap_or_else(|_| std::ffi::CString::new("swift.queue").unwrap());
    crate::dispatch::dispatch_queue_create(c_label.as_ptr(), core::ptr::null())
}

pub extern "C" fn swift_dispatch_queue_async(
    _group: *const c_void,
    _qos: *const c_void,
    _flags: *const c_void,
    block: *mut c_void,
) {
    // Dispatch block asynchronously on the main queue if valid, otherwise no-op safely.
    let addr = block as usize;
    if addr >= 0x10000 && addr < 0x0000_7fff_ffff_ffff && (addr & 7) == 0 {
        crate::dispatch::dispatch_async(
            (&raw const crate::dispatch::DISPATCH_MAIN_Q) as *mut c_void,
            block,
        );
    }
}

pub extern "C" fn swift_foundation_data_storage_init(
    bytes: *const u8,
    length: usize,
) -> *mut c_void {
    let buf = if bytes.is_null() || length == 0 {
        cf::cf_data_create(core::ptr::null(), core::ptr::null(), 0)
    } else {
        cf::cf_data_create(core::ptr::null(), bytes, length as isize)
    };
    buf
}

pub extern "C" fn swift_foundation_data_storage_bytes() -> *const u8 {
    core::ptr::null()
}

pub extern "C" fn swift_foundation_data_storage_zero() -> usize {
    0
}

pub extern "C" fn swift_string_init_from_data() -> SwiftString {
    swift_string_from_str("")
}

pub extern "C" fn swift_string_data_using_encoding() -> SwiftString {
    SwiftString {
        count_and_flags: 0,
        object: 0,
    }
}

pub extern "C" fn swift_string_contains() -> u8 {
    0
}

pub extern "C" fn swift_error_localized_description() -> SwiftString {
    swift_string_from_str("Error")
}

pub extern "C" fn swift_predicate_format() -> *mut c_void {
    core::ptr::null_mut()
}

pub extern "C" fn swift_oslog_get_entries() -> *mut c_void {
    core::ptr::null_mut()
}

// Placeholder Type Metadata globals
static SWIFT_INT_METADATA: [usize; 8] = [0; 8];
static SWIFT_BOOL_METADATA: [usize; 8] = [0; 8];
static SWIFT_DOUBLE_METADATA: [usize; 8] = [0; 8];
static SWIFT_FLOAT_METADATA: [usize; 8] = [0; 8];
static SWIFT_VOID_METADATA: [usize; 8] = [0; 8];
static SWIFT_ANYOBJECT_METADATA: [usize; 8] = [0; 8];

pub extern "C" fn swift_metadata_accessor_dummy(_req: usize) -> MetadataResponse {
    MetadataResponse {
        value: dummy_metadata_ptr(),
        state: 0,
    }
}

pub fn register_symbols(s: &mut HashMap<&'static str, usize>) {
    // Patch relative pointer from `DUMMY_STRUCT_DESCRIPTOR.access_fn_rel` to `swift_metadata_accessor_dummy`
    // so real `libswiftCore.dylib` can resolve metadata for stubbed nominal types in generic contexts.
    let field_addr = (&raw const DUMMY_STRUCT_DESCRIPTOR.access_fn_rel) as isize;
    let fn_addr = (swift_metadata_accessor_dummy as *const ()) as isize;
    if let Ok(rel) = i32::try_from(fn_addr.wrapping_sub(field_addr)) {
        DUMMY_STRUCT_DESCRIPTOR
            .access_fn_rel
            .store(rel, Ordering::Release);
    }

    macro_rules! reg {
        ($name:expr, $ptr:expr) => {
            s.insert($name, $ptr as *const () as usize);
        };
    }

    // Foundation String <-> NSString bridging
    reg!(
        "_$sSS10FoundationE36_unconditionallyBridgeFromObjectiveCySSSo8NSStringCSgFZ",
        swift_string_unconditionally_bridge_from_objc
    );
    reg!(
        "_$sSS10FoundationE19_bridgeToObjectiveCSo8NSStringCyF",
        swift_string_bridge_to_objc
    );
    reg!(
        "_$sSi10FoundationE19_bridgeToObjectiveCSo8NSNumberCyF",
        swift_int_bridge_to_objc
    );
    reg!(
        "_$sSo8NSStringC10FoundationE13stringLiteralABs12StaticStringV_tcfC",
        swift_nsstring_init_string_literal
    );
    reg!(
        "_$sSS10FoundationE34_conditionallyBridgeFromObjectiveC_6resultSbSo8NSStringC_SSSgztFZ",
        swift_string_conditionally_bridge_from_objc
    );
    reg!(
        "_$sSS10FoundationE26_forceBridgeFromObjectiveC_6resultySo8NSStringC_SSSgztFZ",
        swift_string_force_bridge_from_objc
    );
    reg!("_$sSS5countSivg", swift_string_count);
    reg!("_$ss12StaticStringV11descriptionSSvg", swift_static_string_description);
    reg!("_$sSS9UTF16ViewV16_nativeGetOffset3forSiSS5IndexV_tF", swift_string_utf16_native_offset);
    reg!("_$sSS8UTF8ViewV13_foreignCountSiyF", swift_string_utf8_foreign_count);
    reg!("_$sSS10FoundationE8EncodingV4utf8ACvgZ", swift_string_encoding_utf8);
    reg!("_$sSS10FoundationE8EncodingVMa", swift_metadata_accessor_dummy);
    reg!("_$sSS6appendyySSF", swift_string_append_noop);
    reg!("_$sSS9hashValueSivg", swift_string_hash_value);
    reg!("_$sSS4hash4intoys6HasherVz_tF", swift_string_hash_into);
    reg!("_$ss6HasherV5_seedABSi_tcfC", swift_hasher_init_seed);
    reg!("_$ss6HasherV8_combineyySuF", swift_hasher_combine_usize);
    reg!("_$ss6HasherV9_finalizeSiyF", swift_hasher_finalize);
    reg!(
        "_$ss042_stdlib_isOSVersionAtLeastOrVariantVersiondE0yBi1_Bw_BwBwBwBwBwtF",
        swift_stdlib_is_os_version_at_least
    );
    reg!("__swift_stdlib_operatingSystemVersion", swift_stdlib_operating_system_version);
    reg!(
        "_$ss27_stringCompareWithSmolCheck__9expectingSbs11_StringGutsV_ADs01_E16ComparisonResultOtF",
        swift_string_compare_internal
    );
    reg!(
        "_$ss27_stringCompareWithSmolCheck__9expectingSbs11_StringGutsV_ADs01_G16ComparisonResultOtF",
        swift_string_compare_internal
    );
    reg!("_$ss17_assertionFailure__5flagss5NeverOs12StaticStringV_SSs6UInt32VtF", swift_assertion_failure_noop);
    reg!("_$ss53KEY_TYPE_OF_DICTIONARY_VIOLATES_HASHABLE_REQUIREMENTSys5NeverOypXpF", swift_assertion_failure_noop);

    // Additional Swift stdlib descriptors, witness tables & runtime helpers for libswiftCore=native
    const SWIFT_CORE_DATA_SYMS: &[&str] = &[
        "_$s15_ObjectiveCTypes01_A11CBridgeablePTl",
        "_$s8RawValueSYTl",
        "_$sBoWV",
        "_$sSHMp",
        "_$sSHSQTb",
        "_$sSQMp",
        "_$sSSSHsWP",
        "_$sSSSysMc",
        "_$sSYMp",
        "_$sSayxGSKsMc",
        "_$sSayxGSTsMc",
        "_$sSis23CustomStringConvertiblesWP",
        "_$sSsN",
        "_$ss11AnyHashableVN",
        "_$ss11AnyHashableVSHsWP",
        "_$ss11_StringGutsVN",
        "_$ss18_DictionaryStorageCMn",
        "_$ss20_SwiftNewtypeWrapperMp",
        "_$ss20_SwiftNewtypeWrapperPSYTb",
        "_$ss20_SwiftNewtypeWrapperPs35_HasCustomAnyHashableRepresentationTb",
        "_$ss21_ObjectiveCBridgeableMp",
        "_$ss23_ContiguousArrayStorageCMn",
        "_$ss26DefaultStringInterpolationVN",
        "_$ss26DefaultStringInterpolationVs16TextOutputStreamsWP",
        "_$ss35_HasCustomAnyHashableRepresentationMp",
        "_$ss5ErrorMp",
        "_$ss5UInt8VMn",
        "_$ss6UInt32VMn",
        "_$ss6UInt64VMn",
        "_$ss7CVarArgMp",
        "__swift_FORCE_LOAD_$_swiftAVFoundation",
        "__swift_FORCE_LOAD_$_swiftCoreAudio",
        "__swift_FORCE_LOAD_$_swiftCoreFoundation",
        "__swift_FORCE_LOAD_$_swiftCoreImage",
        "__swift_FORCE_LOAD_$_swiftCoreMIDI",
        "__swift_FORCE_LOAD_$_swiftCoreMedia",
        "__swift_FORCE_LOAD_$_swiftDispatch",
        "__swift_FORCE_LOAD_$_swiftFoundation",
        "__swift_FORCE_LOAD_$_swiftIOKit",
        "__swift_FORCE_LOAD_$_swiftMetal",
        "__swift_FORCE_LOAD_$_swiftOSLog",
        "__swift_FORCE_LOAD_$_swiftObjectiveC",
        "__swift_FORCE_LOAD_$_swiftQuartzCore",
        "__swift_FORCE_LOAD_$_swiftSpatial",
        "__swift_FORCE_LOAD_$_swiftUniformTypeIdentifiers",
        "__swift_FORCE_LOAD_$_swiftXPC",
        "__swift_FORCE_LOAD_$_swift_Builtin_float",
        "__swift_FORCE_LOAD_$_swiftos",
        "__swift_FORCE_LOAD_$_swiftsimd",
    ];
    for sym in SWIFT_CORE_DATA_SYMS {
        s.entry(sym).or_insert((&raw const SWIFT_DUMMY_CONFORMANCE) as usize);
    }
    const SWIFT_CORE_FN_SYMS: &[&str] = &[
        "_$sSH13_rawHashValue4seedS2i_tFTq",
        "_$sSH4hash4intoys6HasherVz_tFTq",
        "_$sSH9hashValueSivgTq",
        "_$sSKsSS7ElementRtzrlE6joined9separatorS2S_tF",
        "_$sSQ2eeoiySbx_xtFZTq",
        "_$sSS5index5afterSS5IndexVAD_tF",
        "_$sSS6insert_2atySJ_SS5IndexVtF",
        "_$sSSySJSS5IndexVcig",
        "_$sSSySsSnySS5IndexVGcig",
        "_$sSY8rawValue03RawB0QzvgTq",
        "_$sSY8rawValuexSg03RawB0Qz_tcfCTq",
        "_$sSa28_allocateBufferUninitialized15minimumCapacitys06_ArrayB0VyxGSi_tFZ",
        "_$sSqMa",
        "_$ss10SetAlgebraPyxqd__ncSTRd__7ElementQyd__ACRtzlufCTj",
        "_$ss10_HashTableV12previousHole6beforeAB6BucketVAF_tF",
        "_$ss11AnyHashableV11descriptionSSvg",
        "_$ss11_StringGutsV4growyySiF",
        "_$ss11_StringGutsV8copyUTF84intoSiSgSrys5UInt8VG_tF",
        "_$ss12_ArrayBufferV18_typeCheckSlowPathyySiF",
        "_$ss15_AnySequenceBoxC13_makeIterators0aE0VyxGyFTj",
        "_$ss15_print_unlockedyyx_q_zts16TextOutputStreamR_r0_lF",
        "_$ss18_CocoaArrayWrapperV13_copyContents8subRange12initializingSpyyXlGSnySiG_AFtF",
        "_$ss18_DictionaryStorageC4copy8originalAByxq_Gs05__RawaB0C_tFZ",
        "_$ss18_DictionaryStorageC6resize8original8capacity4moveAByxq_Gs05__RawaB0C_SiSbtFZ",
        "_$ss18_DictionaryStorageC8allocate8capacityAByxq_GSi_tFZ",
        "_$ss19_AnyIteratorBoxBaseC4nextxSgyFTj",
        "_$ss20_SwiftNewtypeWrapperPsSHRzSH8RawValueSYRpzrlE20_toCustomAnyHashables0hI0VSgyF",
        "_$ss21_ObjectiveCBridgeableP016_forceBridgeFromA1C_6resulty01_A5CTypeQz_xSgztFZTq",
        "_$ss21_ObjectiveCBridgeableP024_conditionallyBridgeFromA1C_6resultSb01_A5CTypeQz_xSgztFZTq",
        "_$ss21_ObjectiveCBridgeableP026_unconditionallyBridgeFromA1Cyx01_A5CTypeQzSgFZTq",
        "_$ss21_ObjectiveCBridgeableP09_bridgeToA1C01_A5CTypeQzyFTq",
        "_$ss22_minimumMergeRunLengthyS2iF",
        "_$ss23CustomStringConvertibleP11descriptionSSvgTj",
        "_$ss35_HasCustomAnyHashableRepresentationP03_tobcD0s0cD0VSgyFTq",
        "_$ss5ErrorP19_getEmbeddedNSErroryXlSgyFTq",
        "_$ss5ErrorP5_codeSivgTq",
        "_$ss5ErrorP7_domainSSvgTq",
        "_$ss5ErrorP9_userInfoyXlSgvgTq",
        "_$ss5ErrorPsE19_getEmbeddedNSErroryXlSgyF",
        "_$ss5ErrorPsE5_codeSivg",
        "_$ss5ErrorPsE7_domainSSvg",
        "_$ss5ErrorPsE9_userInfoyXlSgvg",
        "_$ss9_typeName_9qualifiedSSypXp_SbtF",
    ];
    for sym in SWIFT_CORE_FN_SYMS {
        s.entry(sym).or_insert(swift_noop_zero as *const () as usize);
    }
    reg!("_$ss13_StringObjectV10sharedUTF8SRys5UInt8VGvg", swift_string_object_shared_utf8);
    reg!(
        "_$ss22_stringCompareInternal____9expectingSbs11_StringGutsV_SnySiGAdEs01_E16ComparisonResultOtF",
        swift_string_compare_internal
    );

    // Dictionary / Array / CocoaArrayWrapper Foundation bridging
    reg!(
        "_$sSD10FoundationE36_unconditionallyBridgeFromObjectiveCySDyxq_GSo12NSDictionaryCSgFZ",
        swift_dict_bridge_from_objc
    );
    reg!(
        "_$sSa10FoundationE36_unconditionallyBridgeFromObjectiveCySayxGSo7NSArrayCSgFZ",
        swift_array_bridge_from_objc
    );
    reg!(
        "_$sSa10FoundationE19_bridgeToObjectiveCSo7NSArrayCyF",
        swift_array_bridge_to_objc
    );
    reg!("_$ss18_CocoaArrayWrapperV8endIndexSivg", swift_cocoa_array_end_index);
    reg!("_$ss18_CocoaArrayWrapperVyyXlSicig", swift_cocoa_array_subscript);
    reg!("__swiftEmptyDictionarySingleton", &raw const SWIFT_EMPTY_DICTIONARY_SINGLETON);
    reg!("__swiftEmptyArrayStorage", &raw const SWIFT_EMPTY_ARRAY_SINGLETON);

    // Foundation URL / Data / Date / Locale / Error bridging
    reg!(
        "_$s10Foundation3URLV36_unconditionallyBridgeFromObjectiveCyACSo5NSURLCSgFZ",
        swift_url_bridge_from_objc
    );
    reg!("_$s10Foundation3URLV19_bridgeToObjectiveCSo5NSURLCyF", swift_url_bridge_to_objc);
    reg!("_$s10Foundation3URLV4pathSSvg", swift_url_path);
    reg!("_$s10Foundation3URLV17lastPathComponentSSvg", swift_url_last_path_component);
    reg!(
        "_$s10Foundation3URLV25deletingLastPathComponentACyF",
        swift_url_deleting_last_path_component
    );
    reg!(
        "_$s10Foundation3URLV21deletingPathExtensionACyF",
        swift_url_deleting_path_extension
    );
    reg!(
        "_$s10Foundation3URLV22appendingPathComponentyACSSF",
        swift_url_appending_path_component
    );
    reg!("_$s10Foundation3URLVMa", swift_metadata_accessor_dummy);
    reg!("_$s10Foundation3URLVMn", &raw const OS_LOGGER_DESCRIPTOR);
    reg!("_$s10Foundation4DateVACycfC", swift_date_now);
    reg!(
        "_$s10Foundation4DateV36_unconditionallyBridgeFromObjectiveCyACSo6NSDateCSgFZ",
        swift_date_bridge_from_objc
    );
    reg!("_$s10Foundation4DateV19_bridgeToObjectiveCSo6NSDateCyF", swift_date_bridge_to_objc);
    reg!("_$s10Foundation4DateV7compareySo18NSComparisonResultVACF", swift_date_compare);
    reg!("_$s10Foundation4DateVMa", swift_metadata_accessor_dummy);
    reg!("_$s10Foundation4DateVMn", &raw const OS_LOGGER_DESCRIPTOR);
    reg!("_$s10Foundation6LocaleV19autoupdatingCurrentACvgZ", swift_locale_autoupdating_current);
    reg!(
        "_$s10Foundation6LocaleV19_bridgeToObjectiveCSo8NSLocaleCyF",
        swift_locale_bridge_to_objc
    );
    reg!("_$s10Foundation6LocaleVMa", swift_metadata_accessor_dummy);
    reg!("_$s10Foundation6LocaleVMn", &raw const OS_LOGGER_DESCRIPTOR);
    reg!(
        "_$s10Foundation4DataV36_unconditionallyBridgeFromObjectiveCyACSo6NSDataCSgFZ",
        swift_data_bridge_from_objc
    );
    reg!("_$s10Foundation4DataV19_bridgeToObjectiveCSo6NSDataCyF", swift_data_bridge_to_objc);
    reg!("_$s10Foundation4DataV6appendyyACF", swift_data_append_noop);
    reg!("_$s10Foundation4DataVMn", &raw const OS_LOGGER_DESCRIPTOR);
    reg!("_$s10Foundation4DataVN", &raw const DUMMY_FULL_META.kind);
    reg!("_$s10Foundation22_convertErrorToNSErrorySo0E0Cs0C0_pF", swift_convert_error_identity);
    reg!("_$s10Foundation22_convertNSErrorToErrorys0E0_pSo0C0CSgF", swift_convert_error_identity);

    // Core Swift runtime functions
    reg!("_swift_allocObject", swift_alloc_object);
    reg!("_swift_deallocObject", swift_dealloc_object);
    reg!("_swift_deallocClassInstance", swift_dealloc_object);
    reg!("_swift_slowAlloc", swift_slow_alloc);
    reg!("_swift_slowDealloc", swift_slow_dealloc);
    reg!("_swift_initStaticObject", swift_init_static_object);
    reg!("_swift_retain", swift_retain);
    reg!("_swift_release", swift_release);
    reg!("_swift_unknownObjectRetain", swift_retain);
    reg!("_swift_unknownObjectRelease", swift_release);
    reg!("_swift_errorRetain", swift_retain);
    reg!("_swift_errorRelease", swift_release);
    reg!("_swift_bridgeObjectRetain", swift_bridge_object_retain);
    reg!("_swift_bridgeObjectRetain_n", swift_bridge_object_retain_n);
    reg!("_swift_bridgeObjectRelease", swift_bridge_object_release);
    reg!("_swift_bridgeObjectRelease_n", swift_bridge_object_release_n);
    reg!("_swift_isUniquelyReferenced_nonNull_native", swift_is_uniquely_referenced);
    reg!(
        "_swift_isUniquelyReferencedNonObjC_nonNull_bridgeObject",
        swift_is_uniquely_referenced
    );
    reg!("_swift_beginAccess", swift_begin_access);
    reg!("_swift_endAccess", swift_end_access);
    reg!("_swift_once", swift_once);
    reg!("_swift_getObjCClassMetadata", swift_get_objc_class_metadata);
    reg!("_swift_getObjectType", swift_get_object_type);
    reg!("_swift_dynamicCastObjCClass", swift_dynamic_cast_objc_class);
    reg!("_swift_dynamicCast", swift_dynamic_cast);
    reg!("_swift_getWitnessTable", swift_get_witness_table);
    reg!("_swift_getForeignTypeMetadata", swift_get_foreign_type_metadata);
    reg!("_swift_getSingletonMetadata", swift_get_singleton_metadata);
    reg!("_swift_getTypeByMangledNameInContext", swift_get_type_by_mangled_name);
    reg!(
        "_swift_getTypeByMangledNameInContextInMetadataState",
        swift_get_type_by_mangled_name
    );
    reg!("_swift_initStructMetadata", swift_init_struct_metadata);
    reg!("_swift_updateClassMetadata2", swift_update_class_metadata2);
    reg!("_swift_arrayDestroy", swift_array_destroy);
    reg!("_swift_arrayInitWithCopy", swift_array_init_with_copy);
    reg!("_swift_arrayInitWithTakeFrontToBack", swift_array_init_with_copy);
    reg!("_swift_arrayInitWithTakeBackToFront", swift_array_init_with_copy);
    reg!(
        "_swift_getEnumTagSinglePayloadGeneric",
        swift_get_enum_tag_single_payload_generic
    );
    reg!(
        "_swift_storeEnumTagSinglePayloadGeneric",
        swift_store_enum_tag_single_payload_generic
    );
    reg!("_swift_allocError", swift_alloc_error);
    reg!("_swift_getErrorValue", swift_get_error_value);
    reg!("_swift_willThrow", swift_will_throw);
    reg!("_swift_deletedMethodError", swift_deleted_method_error);
    reg!("_swift_isEscapingClosureAtFileLocation", swift_is_escaping_closure);
    reg!("_swift_stdlib_random", swift_stdlib_random);

    // libswiftos.dylib (`os.Logger`, `OSLogType`)
    reg!("_$s2os6LoggerVMa", swift_metadata_accessor_dummy);
    reg!("_$s2os6LoggerVMn", &raw const OS_LOGGER_DESCRIPTOR);
    reg!("_$s2os6LoggerV9subsystem8categoryACSS_SStcfC", swift_os_logger_init);
    reg!("_$s2os6LoggerV9logObjectSo03OS_a1_C0Cvg", swift_os_logger_log_object);
    reg!(
        "_$s2os32getNullTerminatedUTF8PointerImpl_21storingStringOwnersInSVSS_SpyypGSgztF",
        swift_os_get_utf8_ptr
    );
    reg!("_$sSo13os_log_type_ta0A0E7defaultABvgZ", swift_os_log_type_default);
    reg!("_$sSo13os_log_type_ta0A0E4infoABvgZ", swift_os_log_type_info);
    reg!("_$sSo13os_log_type_ta0A0E5debugABvgZ", swift_os_log_type_debug);
    reg!("_$sSo13os_log_type_ta0A0E5errorABvgZ", swift_os_log_type_error);
    reg!("_$sSo13os_log_type_ta0A0E5faultABvgZ", swift_os_log_type_fault);

    // CryptoKit (P521, SharedSecret, SymmetricKey, ChaChaPoly, SHA512, CryptoKitError)
    reg!("_$s9CryptoKit4P521O12KeyAgreementO07PrivateD0VMa", swift_metadata_accessor_dummy);
    reg!("_$s9CryptoKit4P521O12KeyAgreementO07PrivateD0VMn", &raw const CRYPTOKIT_DESCRIPTOR);
    reg!("_$s9CryptoKit4P521O12KeyAgreementO06PublicD0VMa", swift_metadata_accessor_dummy);
    reg!("_$s9CryptoKit4P521O12KeyAgreementO07PrivateD0V20compactRepresentableAGSb_tcfC", cryptokit_noop_init);
    reg!("_$s9CryptoKit4P521O12KeyAgreementO07PrivateD0V17rawRepresentationAGx_tKc10Foundation15ContiguousBytesRzlufC", cryptokit_noop_init);
    reg!("_$s9CryptoKit4P521O12KeyAgreementO07PrivateD0V17rawRepresentation10Foundation4DataVvg", cryptokit_raw_representation);
    reg!("_$s9CryptoKit4P521O12KeyAgreementO07PrivateD0V06publicD0AE06PublicD0Vvg", cryptokit_noop_init);
    reg!("_$s9CryptoKit4P521O12KeyAgreementO07PrivateD0V016sharedSecretFromdE04withAA06SharedH0VAE06PublicD0V_tKF", cryptokit_noop_init);
    reg!("_$s9CryptoKit4P521O12KeyAgreementO06PublicD0V17rawRepresentationAGx_tKc10Foundation15ContiguousBytesRzlufC", cryptokit_noop_init);
    reg!("_$s9CryptoKit4P521O12KeyAgreementO06PublicD0V17rawRepresentation10Foundation4DataVvg", cryptokit_raw_representation);
    reg!("_$s9CryptoKit12SharedSecretVMa", swift_metadata_accessor_dummy);
    reg!("_$s9CryptoKit12SharedSecretVMn", &raw const CRYPTOKIT_DESCRIPTOR);
    reg!("_$s9CryptoKit12SharedSecretV23hkdfDerivedSymmetricKey5using4salt10sharedInfo15outputByteCountAA0gH0Vxm_q_q0_SitAA12HashFunctionRz10Foundation12DataProtocolR_AlMR0_r1_lF", cryptokit_noop_init);
    reg!("_$s9CryptoKit12SymmetricKeyVMa", swift_metadata_accessor_dummy);
    reg!("_$s9CryptoKit12SymmetricKeyVMn", &raw const CRYPTOKIT_DESCRIPTOR);
    reg!("_$s9CryptoKit03ChaC4PolyO5NonceVMa", swift_metadata_accessor_dummy);
    reg!("_$s9CryptoKit03ChaC4PolyO5NonceVMn", &raw const CRYPTOKIT_DESCRIPTOR);
    reg!("_$s9CryptoKit03ChaC4PolyO9SealedBoxV8combinedAEx_tKc10Foundation12DataProtocolRzlufCAG0I0V_Tt0g5", cryptokit_noop_init);
    reg!("_$s9CryptoKit03ChaC4PolyO4seal_5using5nonceAC9SealedBoxVx_AA12SymmetricKeyVAC5NonceVSgtK10Foundation12DataProtocolRzlFZ", cryptokit_noop_init);
    reg!("_$s9CryptoKit03ChaC4PolyO4open_5using10Foundation4DataVAC9SealedBoxV_AA12SymmetricKeyVtKFZ", cryptokit_raw_representation);
    reg!("_$s9CryptoKit6SHA512VMa", swift_metadata_accessor_dummy);
    reg!("_$s9CryptoKit6SHA512VAA12HashFunctionAAMc", &raw const SWIFT_DUMMY_CONFORMANCE);
    reg!("_$s9CryptoKit0aB5ErrorOMa", swift_metadata_accessor_dummy);
    reg!("_$s9CryptoKit0aB5ErrorOs0C0AAMc", &raw const SWIFT_DUMMY_CONFORMANCE);
    reg!("_$s9CryptoKit0aB5ErrorO22incorrectParameterSizeyA2CmFWC", &raw const CRYPTOKIT_DESCRIPTOR);
    reg!("_$s9CryptoKit0aB5ErrorOACs0C0AAWL", cryptokit_witness_accessor);
    reg!("_$s9CryptoKit6SHA512VAcA12HashFunctionAAWL", cryptokit_witness_accessor);

    // libswiftDispatch.dylib (`DispatchQueue`, `DispatchQoS`, `DispatchWorkItemFlags`)
    reg!("_OBJC_CLASS_$_OS_dispatch_queue", &raw const crate::objc::OBJC_CLASS_NSOBJECT);
    reg!("_OBJC_CLASS_$__TtCs12_SwiftObject", &raw const crate::objc::OBJC_CLASS_NSOBJECT);
    reg!("_OBJC_METACLASS_$__TtCs12_SwiftObject", &raw const crate::objc::OBJC_CLASS_NSOBJECT);
    reg!("_$s8Dispatch0A13WorkItemFlagsVMa", swift_metadata_accessor_dummy);
    reg!("_$s8Dispatch0A13WorkItemFlagsVMn", &raw const DUMMY_STRUCT_DESCRIPTOR);
    reg!("_$s8Dispatch0A13WorkItemFlagsVs10SetAlgebraAAMc", &raw const SWIFT_SET_ALGEBRA_CONFORMANCE);
    reg!("_$s8Dispatch0A3QoSVMa", swift_metadata_accessor_dummy);
    reg!("_$s8Dispatch0A3QoSV10backgroundACvgZ", swift_dispatch_qos_zero);
    reg!("_$s8Dispatch0A3QoSV11unspecifiedACvgZ", swift_dispatch_qos_zero);
    reg!("_$sSo17OS_dispatch_queueC8DispatchE10AttributesVMa", swift_metadata_accessor_dummy);
    reg!("_$sSo17OS_dispatch_queueC8DispatchE10AttributesVMn", &raw const DUMMY_STRUCT_DESCRIPTOR);
    reg!("_$sSo17OS_dispatch_queueC8DispatchE10AttributesVs10SetAlgebraACMc", &raw const SWIFT_SET_ALGEBRA_CONFORMANCE);
    reg!("_$sSo17OS_dispatch_queueC8DispatchE20AutoreleaseFrequencyOMa", swift_metadata_accessor_dummy);
    reg!("_$sSo17OS_dispatch_queueC8DispatchE20AutoreleaseFrequencyO7inherityA2EmFWC", &raw const DISPATCH_AUTORELEASE_INHERIT);
    reg!("_$sSo17OS_dispatch_queueC8DispatchE4mainABvgZ", swift_dispatch_queue_main);
    reg!(
        "_$sSo17OS_dispatch_queueC8DispatchE5label3qos10attributes20autoreleaseFrequency6targetABSS_AC0D3QoSVAbCE10AttributesVAbCE011AutoreleaseI0OABSgtcfC",
        swift_dispatch_queue_init
    );
    reg!(
        "_$sSo17OS_dispatch_queueC8DispatchE5async5group3qos5flags7executeySo0a1_b1_F0CSg_AC0D3QoSVAC0D13WorkItemFlagsVyyXBtF",
        swift_dispatch_queue_async
    );

    // Additional libswiftFoundation.dylib & libswiftOSLog.dylib symbols
    reg!("_$s10Foundation13__DataStorageC5bytes6lengthACSVSg_Sitcfc", swift_foundation_data_storage_init);
    reg!("_$s10Foundation13__DataStorageC6_bytesSvSgvg", swift_foundation_data_storage_bytes);
    reg!("_$s10Foundation13__DataStorageC7_lengthSivg", swift_foundation_data_storage_zero);
    reg!("_$s10Foundation13__DataStorageC7_offsetSivg", swift_foundation_data_storage_zero);
    reg!("_$s10Foundation13__DataStorageCMa", swift_metadata_accessor_dummy);
    reg!("_$s10Foundation3URLVs23CustomStringConvertibleAAMc", &raw const SWIFT_DUMMY_CONFORMANCE);
    reg!("_$s10Foundation4DataV14RangeReferenceCMa", swift_metadata_accessor_dummy);
    reg!("_$s10Foundation4DataVAA0B8ProtocolAAMc", &raw const SWIFT_DUMMY_CONFORMANCE);
    reg!("_$s10Foundation4DataVAA15ContiguousBytesAAWP", &raw const SWIFT_SUB_WITNESS_TABLE);
    reg!("_$sSS10FoundationE4data8encodingSSSgAA4DataVh_SSAAE8EncodingVtcfC", swift_string_init_from_data);
    reg!("_$sSSs7CVarArg10FoundationMc", &raw const SWIFT_DUMMY_CONFORMANCE);
    reg!("_$sSo11NSPredicateC10FoundationE6format_ABSSh_s7CVarArg_pdtcfC", swift_predicate_format);
    reg!("_$sSo12NSFileHandleC10FoundationE4read9upToCountAC4DataVSgSi_tKF", swift_string_data_using_encoding);
    reg!("_$sSo12NSFileHandleC10FoundationE5write10contentsOfyx_tKAC12DataProtocolRzlF", swift_foundation_data_storage_zero);
    reg!("_$sSo12NSFileHandleC10FoundationE9seekToEnds6UInt64VyKF", swift_foundation_data_storage_zero);
    reg!("_$sSy10FoundationE4data5using20allowLossyConversionAA4DataVSgSSAAE8EncodingV_SbtF", swift_string_data_using_encoding);
    reg!("_$sSy10FoundationE8containsySbqd__SyRd__lF", swift_string_contains);
    reg!("_$ss5ErrorP10FoundationE20localizedDescriptionSSvg", swift_error_localized_description);
    reg!(
        "_$sSo10OSLogStoreC0A0E10getEntries4with2at8matchings11AnySequenceVySo0A5EntryCGSo0A17EnumeratorOptionsV_So0A8PositionCSgSo11NSPredicateCSgtKF",
        swift_oslog_get_entries
    );

    // Value witness tables & type metadata globals
    reg!("_$sBOWV", &raw const WORD_VWT);
    reg!("_$sBbWV", &raw const WORD_VWT);
    reg!("_$sBi64_WV", &raw const WORD_VWT);
    reg!("_$sSSN", &raw const SWIFT_STRING_FULL_META.kind);
    reg!("_$sSiN", &raw const SWIFT_INT_METADATA);
    reg!("_$sSbN", &raw const SWIFT_BOOL_METADATA);
    reg!("_$sSdN", &raw const SWIFT_DOUBLE_METADATA);
    reg!("_$sSfN", &raw const SWIFT_FLOAT_METADATA);
    reg!("_$sytN", &raw const SWIFT_VOID_METADATA);
    reg!("_$sypN", &raw const SWIFT_ANY_FULL_META.kind);
    reg!("_$syXlN", &raw const SWIFT_ANYOBJECT_METADATA);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swift_string_small_and_large_roundtrip() {
        let small = swift_string_from_str("Hello QLab");
        assert_eq!(small.object >> 56, (SMALL_UTF8_TAG_BYTE | 10) as u64);
        assert_eq!(read_swift_string(small), "Hello QLab");

        let empty = swift_string_from_str("");
        assert_eq!(empty.object, 0xE000_0000_0000_0000);
        assert_eq!(read_swift_string(empty), "");

        let long_text = "This is a longer Swift string exceeding 15 UTF-8 bytes!";
        let large = swift_string_from_str(long_text);
        assert_ne!(large.object & LARGE_IMMORTAL_BIT, 0);
        assert_eq!(read_swift_string(large), long_text);

        let cf_s = swift_string_bridge_to_objc(large.count_and_flags, large.object);
        assert_eq!(cf::read_cf_string(cf_s).as_deref(), Some(long_text));

        let back = swift_string_unconditionally_bridge_from_objc(cf_s);
        assert_eq!(read_swift_string(back), long_text);
    }

    #[test]
    fn swift_once_runs_exactly_once() {
        static PRED: AtomicUsize = AtomicUsize::new(0);
        static HITS: AtomicUsize = AtomicUsize::new(0);
        extern "C" fn init(_ctx: *mut c_void) {
            HITS.fetch_add(1, Ordering::SeqCst);
        }
        swift_once(&raw const PRED as *mut AtomicUsize, init, core::ptr::null_mut());
        swift_once(&raw const PRED as *mut AtomicUsize, init, core::ptr::null_mut());
        assert_eq!(HITS.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn swift_hasher_and_os_version_check() {
        let mut h1 = [0u64; 9];
        let mut h2 = [0u64; 9];
        swift_hasher_init_seed_impl(&raw mut h1, 0x1234_5678);
        swift_hasher_init_seed_impl(&raw mut h2, 0x1234_5678);
        let s1 = swift_string_from_str("QLab.MediaLogger");
        let s2 = swift_string_from_str("QLab.OtherLogger");
        swift_string_hash_into(&raw mut h1, s1.count_and_flags, s1.object);
        swift_string_hash_into(&raw mut h2, s2.count_and_flags, s2.object);
        swift_hasher_combine_usize_impl(&raw mut h1, 7);
        swift_hasher_combine_usize_impl(&raw mut h2, 7);
        let f1 = swift_hasher_finalize_impl(&raw mut h1);
        let f2 = swift_hasher_finalize_impl(&raw mut h2);
        assert_ne!(f1, 0);
        assert_ne!(f1, f2);
        assert_eq!(swift_stdlib_is_os_version_at_least(11, 0, 0), 1);
        assert_eq!(swift_stdlib_is_os_version_at_least(99, 0, 0), 0);
    }
}
