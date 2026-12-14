//! Minimal `CoreFoundation.framework` object runtime (CFString, CFData, CFArray, CFDictionary, CFNumber, CFUUID, CFAbsoluteTime).

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::ffi::{CStr, c_char, c_int, c_ulong, c_void};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread::ThreadId;
use std::time::{Duration, Instant};

// Seconds between Unix epoch (1970-01-01) and CoreFoundation epoch (2001-01-01)
const CF_EPOCH_DELTA: f64 = 978_307_200.0;

#[unsafe(no_mangle)]
pub static K_CF_ABSOLUTE_TIME_INTERVAL_SINCE_1970: f64 = CF_EPOCH_DELTA;

pub extern "C" fn cf_allocator_allocate(
    _allocator: *const c_void,
    size: isize,
    _hint: usize,
) -> *mut c_void {
    unsafe extern "C" {
        fn calloc(nmemb: usize, size: usize) -> *mut c_void;
    }
    let sz = if size <= 0 { 1 } else { size as usize };
    unsafe { calloc(1, sz) }
}

pub extern "C" fn cf_allocator_deallocate(_allocator: *const c_void, ptr: *mut c_void) {
    unsafe extern "C" {
        fn free(ptr: *mut c_void);
    }
    if !ptr.is_null() {
        unsafe { free(ptr) };
    }
}

pub extern "C" fn cf_array_exchange_values_at_indices(
    arr: *mut c_void,
    idx1: isize,
    idx2: isize,
) {
    if arr.is_null() || idx1 < 0 || idx2 < 0 || idx1 == idx2 {
        return;
    }
    let obj = unsafe { &mut *(arr as *mut CfObject) };
    if let CfPayload::Array(ref mut v) = obj.payload {
        let (i, j) = (idx1 as usize, idx2 as usize);
        if i < v.len() && j < v.len() {
            v.swap(i, j);
        }
    }
}

pub extern "C" fn cf_uuid_create_string(_alloc: *const c_void, uuid: *const c_void) -> *mut c_void {
    let b = cf_uuid_get_uuid_bytes(uuid).bytes;
    let s = format!(
        "{:02X}{:02X}{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}",
        b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]
    );
    create_cf_string_from_str(&s)
}

pub extern "C" fn cf_string_create_with_format(
    _alloc: *const c_void,
    _opts: *const c_void,
    fmt: *const c_void,
) -> *mut c_void {
    let s = read_cf_string(fmt).unwrap_or_default();
    create_cf_string_from_str(&s)
}

pub extern "C" fn cf_message_port_send_request(
    _remote: *const c_void,
    _msgid: i32,
    _data: *const c_void,
    _send_timeout: f64,
    _rcv_timeout: f64,
    _reply_mode: *const c_void,
    return_data: *mut *mut c_void,
) -> i32 {
    if !return_data.is_null() {
        unsafe { *return_data = core::ptr::null_mut() };
    }
    -2 // kCFMessagePortReceiveTimeout
}

pub extern "C" fn ut_create_string_for_ostype(ostype: u32) -> *mut c_void {
    let b = ostype.to_be_bytes();
    let s: String = b.iter().map(|&c| if c.is_ascii_graphic() { c as char } else { '?' }).collect();
    create_cf_string_from_str(&s)
}

pub extern "C" fn ssl_create_context(_alloc: *const c_void, _side: i32, _type: i32) -> *mut c_void {
    cf_run_loop_create_obj()
}

pub extern "C" fn ssl_copy_peer_trust(_ctx: *const c_void, out_trust: *mut *mut c_void) -> i32 {
    if !out_trust.is_null() {
        unsafe { *out_trust = core::ptr::null_mut() };
    }
    -9800 // errSSLProtocol
}

pub extern "C" fn ssl_get_buffered_read_size(_ctx: *const c_void, out_len: *mut usize) -> i32 {
    if !out_len.is_null() {
        unsafe { *out_len = 0 };
    }
    0
}

pub extern "C" fn ssl_read_write(
    _ctx: *const c_void,
    _data: *mut c_void,
    _data_len: usize,
    processed: *mut usize,
) -> i32 {
    if !processed.is_null() {
        unsafe { *processed = 0 };
    }
    -9806 // errSSLClosedAbort
}

pub extern "C" fn sec_out_ptr_arg3_err(
    _a0: *const c_void,
    _a1: u32,
    out_ptr: *mut *mut c_void,
) -> i32 {
    if !out_ptr.is_null() {
        unsafe { *out_ptr = core::ptr::null_mut() };
    }
    -67062 // errSecCSUnsigned
}

pub extern "C" fn sec_item_import(
    _imported_data: *const c_void,
    _file_name_or_ext: *const c_void,
    _input_format: *mut u32,
    _item_type: *mut u32,
    _flags: u32,
    _key_params: *const c_void,
    _import_keychain: *const c_void,
    out_items: *mut *mut c_void,
) -> i32 {
    if !out_items.is_null() {
        unsafe { *out_items = core::ptr::null_mut() };
    }
    -25299 // errSecItemNotFound / unsupported
}

pub extern "C" fn sec_key_create_decrypted_data(
    _key: *const c_void,
    _alg: *const c_void,
    _ciphertext: *const c_void,
    out_err: *mut *mut c_void,
) -> *mut c_void {
    if !out_err.is_null() {
        unsafe { *out_err = core::ptr::null_mut() };
    }
    core::ptr::null_mut()
}

pub extern "C" fn auth_right_get(_right_name: *const c_char, out_dict: *mut *mut c_void) -> i32 {
    if !out_dict.is_null() {
        unsafe { *out_dict = core::ptr::null_mut() };
    }
    -60003 // errAuthorizationDenied
}

pub extern "C" fn sm_job_noop() -> u8 {
    0
}

pub extern "C" fn fs_events_get_current_event_id() -> u64 {
    1
}

pub extern "C" fn sc_network_reachability_get_flags(_target: *const c_void, flags: *mut u32) -> u8 {
    if !flags.is_null() {
        unsafe { *flags = 2 }; // kSCNetworkReachabilityFlagsReachable
    }
    1
}

pub extern "C" fn sc_dynamic_store_copy_console_user(
    _store: *const c_void,
    uid: *mut u32,
    gid: *mut u32,
) -> *const c_void {
    unsafe extern "C" {
        fn getuid() -> u32;
        fn getgid() -> u32;
    }
    if !uid.is_null() {
        unsafe { *uid = getuid() };
    }
    if !gid.is_null() {
        unsafe { *gid = getgid() };
    }
    let user = std::env::var("USER").unwrap_or_else(|_| "user".to_string());
    create_cf_string_from_str(&user)
}

pub extern "C" fn sc_dynamic_store_copy_computer_name(
    _store: *const c_void,
    name_encoding: *mut u32,
) -> *const c_void {
    unsafe extern "C" {
        fn gethostname(name: *mut c_char, len: usize) -> c_int;
    }
    if !name_encoding.is_null() {
        unsafe { *name_encoding = 0x0800_0100 }; // kCFStringEncodingUTF8
    }
    let mut buf = [0u8; 256];
    let host = if unsafe { gethostname(buf.as_mut_ptr() as *mut c_char, buf.len()) } == 0 {
        let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
        let s = String::from_utf8_lossy(&buf[..end]).trim().to_string();
        if s.is_empty() { "Mac".to_string() } else { s }
    } else {
        "Mac".to_string()
    };
    create_cf_string_from_str(&host)
}

#[inline]
pub(crate) fn leak_cf_string_cell(val: &str) -> usize {
    let cf_ref = create_cf_string_from_str(val) as usize;
    let cell = Box::leak(Box::new(cf_ref));
    (cell as *const usize) as usize
}

#[repr(C)]
struct CfConstantString {
    isa: *const c_void,
    flags: usize,
    data: *const c_char,
    len: usize,
}

unsafe impl Sync for CfConstantString {}

#[unsafe(no_mangle)]
pub static CF_CONSTANT_STRING_CLASS_REF: [usize; 8] = [0; 8];
#[unsafe(no_mangle)]
pub static K_CF_ALLOCATOR_DEFAULT: usize = 0;
#[unsafe(no_mangle)]
pub static K_CF_ALLOCATOR_SYSTEM_DEFAULT: usize = 0;
#[unsafe(no_mangle)]
pub static K_CF_ALLOCATOR_NULL: usize = 1;
#[unsafe(no_mangle)]
pub static K_CF_ALLOCATOR_MALLOC: usize = 0;
#[unsafe(no_mangle)]
pub static K_CF_ALLOCATOR_MALLOC_ZONE: usize = 0;

static RUNLOOP_COMMON_STR: CfConstantString = CfConstantString {
    isa: (&raw const CF_CONSTANT_STRING_CLASS_REF) as *const c_void,
    flags: 0x07c8,
    data: c"kCFRunLoopCommonModes".as_ptr(),
    len: 21,
};

static RUNLOOP_DEFAULT_STR: CfConstantString = CfConstantString {
    isa: (&raw const CF_CONSTANT_STRING_CLASS_REF) as *const c_void,
    flags: 0x07c8,
    data: c"kCFRunLoopDefaultMode".as_ptr(),
    len: 21,
};

#[repr(transparent)]
pub struct SyncPtr(pub *const c_void);
unsafe impl Sync for SyncPtr {}

static BUNDLE_NAME_KEY: CfConstantString = CfConstantString {
    isa: (&raw const CF_CONSTANT_STRING_CLASS_REF) as *const c_void,
    flags: 0x07c8,
    data: c"CFBundleName".as_ptr(),
    len: 12,
};

static BUNDLE_ID_KEY: CfConstantString = CfConstantString {
    isa: (&raw const CF_CONSTANT_STRING_CLASS_REF) as *const c_void,
    flags: 0x07c8,
    data: c"CFBundleIdentifier".as_ptr(),
    len: 18,
};

static BUNDLE_EXE_KEY: CfConstantString = CfConstantString {
    isa: (&raw const CF_CONSTANT_STRING_CLASS_REF) as *const c_void,
    flags: 0x07c8,
    data: c"CFBundleExecutable".as_ptr(),
    len: 18,
};

static BUNDLE_VER_KEY: CfConstantString = CfConstantString {
    isa: (&raw const CF_CONSTANT_STRING_CLASS_REF) as *const c_void,
    flags: 0x07c8,
    data: c"CFBundleVersion".as_ptr(),
    len: 15,
};

#[unsafe(no_mangle)]
pub static K_CF_RUN_LOOP_COMMON_MODES: SyncPtr =
    SyncPtr((&raw const RUNLOOP_COMMON_STR) as *const c_void);
#[unsafe(no_mangle)]
pub static K_CF_RUN_LOOP_DEFAULT_MODE: SyncPtr =
    SyncPtr((&raw const RUNLOOP_DEFAULT_STR) as *const c_void);
#[unsafe(no_mangle)]
pub static K_CF_BUNDLE_NAME_KEY: SyncPtr =
    SyncPtr((&raw const BUNDLE_NAME_KEY) as *const c_void);
#[unsafe(no_mangle)]
pub static K_CF_BUNDLE_IDENTIFIER_KEY: SyncPtr =
    SyncPtr((&raw const BUNDLE_ID_KEY) as *const c_void);
#[unsafe(no_mangle)]
pub static K_CF_BUNDLE_EXECUTABLE_KEY: SyncPtr =
    SyncPtr((&raw const BUNDLE_EXE_KEY) as *const c_void);
#[unsafe(no_mangle)]
pub static K_CF_BUNDLE_VERSION_KEY: SyncPtr =
    SyncPtr((&raw const BUNDLE_VER_KEY) as *const c_void);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u64)]
enum CfKind {
    Null = 1,
    String = 7,
    Set = 16,
    Data = 19,
    Array = 18,
    Dictionary = 17,
    Boolean = 21,
    Number = 22,
    Uuid = 24,
    Url = 29,
    Bundle = 30,
    RunLoop = 31,
    Date = 32,
    Error = 33,
    Bag = 35,
    AttributedString = 36,
}

enum CfPayload {
    String(String),
    Data(Vec<u8>),
    Array(Vec<usize>),
    Dictionary(HashMap<usize, usize>),
    Boolean(bool),
    NumberI64(i64),
    NumberF64(f64),
    Uuid([u8; 16]),
    Url(String),
    Bundle { path: String, handle: usize },
    RunLoop,
    Date(f64),
    RunLoopSource {
        info: usize,
        perform: usize,
        order: isize,
        owner_rl: AtomicUsize,
        signaled: AtomicBool,
        valid: AtomicBool,
    },
    RunLoopTimer {
        info: usize,
        callout: usize,
        next_fire: Mutex<f64>,
        interval: f64,
        owner_rl: AtomicUsize,
        valid: AtomicBool,
    },
    RunLoopObserver {
        activities: usize,
        repeats: bool,
        order: isize,
        callout: usize,
        info: usize,
        release_fn: usize,
        info_released: AtomicBool,
        owner_rl: AtomicUsize,
        valid: AtomicBool,
    },
    Socket {
        fd: c_int,
        cb_types: AtomicUsize,
        flags: AtomicUsize,
        callout: usize,
        info: usize,
        owner_rl: AtomicUsize,
        valid: AtomicBool,
    },
    SocketSource {
        socket: usize,
    },
    UrlEnumerator {
        urls: Vec<String>,
        idx: AtomicUsize,
    },
    AttributedString {
        text: String,
        string_ref: usize,
        attrs: HashMap<String, usize>,
    },
}

#[repr(C)]
struct CfObject {
    isa: *const crate::objc::ObjcClass,
    magic: u64,
    kind: CfKind,
    refcount: AtomicUsize,
    payload: CfPayload,
}

unsafe impl Sync for CfObject {}

const CF_HEAP_MAGIC: u64 = 0x4346_4f42_4a31_5f5f;

fn alloc_cf(kind: CfKind, payload: CfPayload) -> *mut c_void {
    let obj = Box::new(CfObject {
        isa: &raw const crate::objc::OBJC_CLASS_NSOBJECT,
        magic: CF_HEAP_MAGIC,
        kind,
        refcount: AtomicUsize::new(1),
        payload,
    });
    Box::into_raw(obj) as *mut c_void
}

#[inline]
fn is_valid_cf_ptr(ptr: *const c_void) -> bool {
    let addr = ptr as usize;
    addr >= 0x10000 && addr < 0x0000_7fff_ffff_ffff && (addr & 7) == 0
}

unsafe fn as_cf_obj<'a>(ptr: *const c_void) -> Option<&'a mut CfObject> {
    if !is_valid_cf_ptr(ptr) {
        return None;
    }
    let candidate = ptr as *mut CfObject;
    if unsafe { (*candidate).magic } == CF_HEAP_MAGIC {
        Some(unsafe { &mut *candidate })
    } else {
        None
    }
}

pub fn read_cf_string(ptr: *const c_void) -> Option<String> {
    if !is_valid_cf_ptr(ptr) {
        return None;
    }
    if let Some(obj) = unsafe { as_cf_obj(ptr) } {
        if let CfPayload::String(ref s) = obj.payload {
            return Some(s.clone());
        }
        return None;
    }
    // Check if it's a compiler-emitted CFSTR constant string (`___CFConstantStringClassReference`)
    let cs = unsafe { &*(ptr as *const CfConstantString) };
    let expected_isa = (&raw const CF_CONSTANT_STRING_CLASS_REF) as *const c_void;
    if cs.isa == expected_isa
        && (cs.data as usize) >= 0x10000
        && (cs.data as usize) < 0x0000_7fff_ffff_ffff
        && cs.len < (1 << 20)
    {
        if (cs.flags & 0x10) != 0 {
            let units = unsafe { core::slice::from_raw_parts(cs.data as *const u16, cs.len) };
            return Some(String::from_utf16_lossy(units));
        }
        let bytes = unsafe { core::slice::from_raw_parts(cs.data as *const u8, cs.len) };
        return Some(String::from_utf8_lossy(bytes).into_owned());
    }
    None
}

pub fn read_cf_url_path(url: *const c_void) -> Option<String> {
    if let Some(obj) = unsafe { as_cf_obj(url) } {
        if let CfPayload::Url(ref path) = obj.payload {
            return Some(path.clone());
        }
        if let CfPayload::String(ref s) = obj.payload {
            return Some(s.clone());
        }
    }
    None
}

pub fn read_cf_data_bytes(data: *const c_void) -> Option<Vec<u8>> {
    if let Some(obj) = unsafe { as_cf_obj(data) } {
        if let CfPayload::Data(ref bytes) = obj.payload {
            return Some(bytes.clone());
        }
    }
    None
}

pub extern "C" fn cf_retain(cf: *mut c_void) -> *mut c_void {
    if let Some(obj) = unsafe { as_cf_obj(cf) } {
        obj.refcount.fetch_add(1, Ordering::Relaxed);
        return cf;
    }
    if crate::media::try_cf_retain(cf) {
        return cf;
    }
    if darwin_gui::coregraphics::retain_cg_path_if_valid(cf) {
        return cf;
    }
    let _ = darwin_gui::coregraphics::retain_iosurface_if_valid(cf);
    cf
}

pub extern "C" fn cf_release(cf: *mut c_void) {
    if let Some(obj) = unsafe { as_cf_obj(cf) } {
        if obj.refcount.fetch_sub(1, Ordering::AcqRel) == 1 {
            match obj.payload {
                CfPayload::RunLoop => {
                    remove_runloop_state(cf as usize);
                }
                CfPayload::RunLoopSource { .. } => {
                    RUNLOOP_SOURCES.lock().unwrap().retain(|&p| p != cf as usize);
                }
                CfPayload::RunLoopTimer { .. } => {
                    RUNLOOP_TIMERS.lock().unwrap().retain(|&p| p != cf as usize);
                }
                CfPayload::RunLoopObserver {
                    info,
                    release_fn,
                    ref info_released,
                    ..
                } => {
                    RUNLOOP_OBSERVERS.lock().unwrap().retain(|&p| p != cf as usize);
                    if release_fn != 0
                        && info != 0
                        && !info_released.swap(true, Ordering::AcqRel)
                    {
                        let rel: extern "C" fn(*const c_void) =
                            unsafe { core::mem::transmute(release_fn) };
                        rel(info as *const c_void);
                    }
                }
                CfPayload::Socket { .. } => {
                    RUNLOOP_SOCKETS.lock().unwrap().retain(|&p| p != cf as usize);
                }
                CfPayload::AttributedString { string_ref, .. } => {
                    if string_ref != 0 {
                        cf_release(string_ref as *mut c_void);
                    }
                }
                _ => {}
            }
            unsafe {
                drop(Box::from_raw(cf as *mut CfObject));
            }
        }
        return;
    }
    if crate::media::try_cf_release(cf) {
        return;
    }
    if darwin_gui::coregraphics::release_cg_path_if_valid(cf) {
        return;
    }
    let _ = darwin_gui::coregraphics::release_iosurface_if_valid(cf);
}

pub extern "C" fn cf_get_type_id(cf: *const c_void) -> u64 {
    if let Some(obj) = unsafe { as_cf_obj(cf) } {
        return obj.kind as u64;
    }
    if let Some(tid) = crate::media::try_cf_type_id(cf) {
        return tid;
    }
    if !cf.is_null() {
        return CfKind::String as u64;
    }
    0
}

pub extern "C" fn cf_absolute_time_get_current() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64() - CF_EPOCH_DELTA)
        .unwrap_or(0.0)
}

pub extern "C" fn cf_string_create_with_cstring(
    _alloc: *const c_void,
    cstr: *const c_char,
    _encoding: u32,
) -> *mut c_void {
    if cstr.is_null() {
        return alloc_cf(CfKind::String, CfPayload::String(String::new()));
    }
    let s = unsafe { CStr::from_ptr(cstr) }.to_string_lossy().into_owned();
    alloc_cf(CfKind::String, CfPayload::String(s))
}

pub extern "C" fn cf_string_create_copy(_alloc: *const c_void, s: *const c_void) -> *mut c_void {
    let text = read_cf_string(s).unwrap_or_default();
    alloc_cf(CfKind::String, CfPayload::String(text))
}

pub extern "C" fn cf_string_get_length(s: *const c_void) -> isize {
    read_cf_string(s)
        .map(|st| st.encode_utf16().count() as isize)
        .unwrap_or(0)
}

pub extern "C" fn cf_string_get_maximum_size_for_encoding(length: isize, _enc: u32) -> isize {
    length.saturating_mul(4).saturating_add(1)
}

pub extern "C" fn cf_string_get_cstring(
    s: *const c_void,
    buf: *mut c_char,
    buf_size: isize,
    _encoding: u32,
) -> u8 {
    if buf.is_null() || buf_size <= 0 {
        return 0;
    }
    let Some(text) = read_cf_string(s) else {
        return 0;
    };
    let bytes = text.as_bytes();
    if bytes.len() + 1 > buf_size as usize {
        return 0;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(bytes.as_ptr(), buf as *mut u8, bytes.len());
        *buf.add(bytes.len()) = 0;
    }
    1
}

pub extern "C" fn cf_data_create(_alloc: *const c_void, bytes: *const u8, len: isize) -> *mut c_void {
    let v = if !bytes.is_null() && len > 0 {
        unsafe { core::slice::from_raw_parts(bytes, len as usize) }.to_vec()
    } else {
        Vec::new()
    };
    alloc_cf(CfKind::Data, CfPayload::Data(v))
}

pub extern "C" fn cf_data_create_with_bytes_nocopy(
    _alloc: *const c_void,
    bytes: *const u8,
    len: isize,
    _bytes_dealloc: *const c_void,
) -> *mut c_void {
    cf_data_create(core::ptr::null(), bytes, len)
}

pub extern "C" fn cf_data_create_mutable(_alloc: *const c_void, _cap: isize) -> *mut c_void {
    alloc_cf(CfKind::Data, CfPayload::Data(Vec::new()))
}

pub extern "C" fn cf_data_append_bytes(data: *mut c_void, bytes: *const u8, len: isize) {
    if bytes.is_null() || len <= 0 {
        return;
    }
    if let Some(obj) = unsafe { as_cf_obj(data) } {
        if let CfPayload::Data(ref mut v) = obj.payload {
            let slice = unsafe { core::slice::from_raw_parts(bytes, len as usize) };
            v.extend_from_slice(slice);
        }
    }
}

pub extern "C" fn cf_data_get_mutable_byte_ptr(data: *mut c_void) -> *mut u8 {
    if let Some(obj) = unsafe { as_cf_obj(data) } {
        if let CfPayload::Data(ref mut v) = obj.payload {
            return v.as_mut_ptr();
        }
    }
    core::ptr::null_mut()
}

pub extern "C" fn cf_data_get_length(data: *const c_void) -> isize {
    if let Some(obj) = unsafe { as_cf_obj(data) } {
        if let CfPayload::Data(ref v) = obj.payload {
            return v.len() as isize;
        }
    }
    0
}

pub extern "C" fn cf_data_get_byte_ptr(data: *const c_void) -> *const u8 {
    if let Some(obj) = unsafe { as_cf_obj(data) } {
        if let CfPayload::Data(ref v) = obj.payload {
            return v.as_ptr();
        }
    }
    core::ptr::null()
}

pub extern "C" fn cf_data_get_bytes(data: *const c_void, range: CfRange, buffer: *mut u8) {
    if buffer.is_null() || range.length <= 0 {
        return;
    }
    if let Some(obj) = unsafe { as_cf_obj(data) } {
        if let CfPayload::Data(ref v) = obj.payload {
            let start = range.location.max(0) as usize;
            let len = range.length.max(0) as usize;
            if start < v.len() {
                let take = len.min(v.len() - start);
                unsafe { core::ptr::copy_nonoverlapping(v.as_ptr().add(start), buffer, take) };
            }
        }
    }
}

pub extern "C" fn cf_array_contains_value(
    arr: *const c_void,
    range: CfRange,
    value: *const c_void,
) -> u8 {
    if range.length <= 0 {
        return 0;
    }
    if let Some(obj) = unsafe { as_cf_obj(arr) } {
        if let CfPayload::Array(ref v) = obj.payload {
            let start = (range.location.max(0) as usize).min(v.len());
            let end = (start + range.length.max(0) as usize).min(v.len());
            for &item in &v[start..end] {
                if item == value as usize || cf_equal(item as *const c_void, value) != 0 {
                    return 1;
                }
            }
        }
    }
    0
}

pub extern "C" fn cf_array_append_array(
    arr: *mut c_void,
    other: *const c_void,
    other_range: CfRange,
) {
    if other_range.length <= 0 {
        return;
    }
    let items: Vec<usize> = if let Some(src) = unsafe { as_cf_obj(other) } {
        if let CfPayload::Array(ref v) = src.payload {
            let start = (other_range.location.max(0) as usize).min(v.len());
            let end = (start + other_range.length.max(0) as usize).min(v.len());
            v[start..end].to_vec()
        } else {
            return;
        }
    } else {
        return;
    };
    if let Some(dst) = unsafe { as_cf_obj(arr) } {
        if let CfPayload::Array(ref mut v) = dst.payload {
            v.extend(items);
        }
    }
}

pub extern "C" fn cf_array_create(
    _alloc: *const c_void,
    values: *const *const c_void,
    num_values: isize,
    _callbacks: *const c_void,
) -> *mut c_void {
    let mut vec = Vec::new();
    if !values.is_null() && num_values > 0 {
        for i in 0..num_values as usize {
            vec.push(unsafe { *values.add(i) } as usize);
        }
    }
    alloc_cf(CfKind::Array, CfPayload::Array(vec))
}

pub extern "C" fn cf_array_get_count(arr: *const c_void) -> isize {
    if let Some(obj) = unsafe { as_cf_obj(arr) } {
        if let CfPayload::Array(ref v) = obj.payload {
            return v.len() as isize;
        }
    }
    0
}

pub extern "C" fn cf_array_get_value_at_index(arr: *const c_void, idx: isize) -> *const c_void {
    if let Some(obj) = unsafe { as_cf_obj(arr) } {
        if let CfPayload::Array(ref v) = obj.payload {
            return v
                .get(idx as usize)
                .copied()
                .map(|p| p as *const c_void)
                .unwrap_or(core::ptr::null());
        }
    }
    core::ptr::null()
}

pub extern "C" fn cf_array_append_value(arr: *mut c_void, val: *const c_void) {
    if let Some(obj) = unsafe { as_cf_obj(arr) } {
        if let CfPayload::Array(ref mut v) = obj.payload {
            v.push(val as usize);
        }
    }
}

pub extern "C" fn cf_dictionary_create(
    _alloc: *const c_void,
    keys: *const *const c_void,
    values: *const *const c_void,
    num_values: isize,
    _kcb: *const c_void,
    _vcb: *const c_void,
) -> *mut c_void {
    let mut m = HashMap::new();
    if !keys.is_null() && !values.is_null() && num_values > 0 {
        for i in 0..num_values as usize {
            unsafe {
                let k = *keys.add(i);
                let v = *values.add(i);
                if as_cf_obj(k).is_some() {
                    let _ = cf_retain(k as *mut c_void);
                }
                m.insert(k as usize, v as usize);
            }
        }
    }
    alloc_cf(CfKind::Dictionary, CfPayload::Dictionary(m))
}

fn dict_find_key_addr(m: &HashMap<usize, usize>, key: *const c_void) -> Option<usize> {
    if m.contains_key(&(key as usize)) {
        return Some(key as usize);
    }
    let target = read_cf_string(key)?;
    for &k in m.keys() {
        if read_cf_string(k as *const c_void).as_deref() == Some(target.as_str()) {
            return Some(k);
        }
    }
    None
}

fn dict_find_value(m: &HashMap<usize, usize>, key: *const c_void) -> Option<usize> {
    if let Some(&v) = m.get(&(key as usize)) {
        return Some(v);
    }
    let target = read_cf_string(key)?;
    for (&k, &v) in m {
        if read_cf_string(k as *const c_void).as_deref() == Some(target.as_str()) {
            return Some(v);
        }
    }
    None
}

pub extern "C" fn cf_dictionary_contains_key(dict: *const c_void, key: *const c_void) -> u8 {
    if let Some(obj) = unsafe { as_cf_obj(dict) } {
        if let CfPayload::Dictionary(ref m) = obj.payload {
            return if dict_find_value(m, key).is_some() { 1 } else { 0 };
        }
    }
    0
}

pub extern "C" fn cf_dictionary_get_count(dict: *const c_void) -> isize {
    if let Some(obj) = unsafe { as_cf_obj(dict) } {
        if let CfPayload::Dictionary(ref m) = obj.payload {
            return m.len() as isize;
        }
    }
    0
}

pub extern "C" fn cf_dictionary_remove_value(dict: *mut c_void, key: *const c_void) {
    if let Some(obj) = unsafe { as_cf_obj(dict) } {
        if let CfPayload::Dictionary(ref mut m) = obj.payload {
            if let Some(existing_k) = dict_find_key_addr(m, key) {
                m.remove(&existing_k);
            }
        }
    }
}

pub extern "C" fn cf_dictionary_get_value_if_present(
    dict: *const c_void,
    key: *const c_void,
    out_val: *mut *const c_void,
) -> u8 {
    if let Some(obj) = unsafe { as_cf_obj(dict) } {
        if let CfPayload::Dictionary(ref m) = obj.payload {
            if let Some(v) = dict_find_value(m, key) {
                if !out_val.is_null() {
                    unsafe { *out_val = v as *const c_void };
                }
                return 1;
            }
        }
    }
    0
}

#[unsafe(no_mangle)]
pub static K_CF_TYPE_DICT_KEY_CBS: [usize; 6] = [0; 6];
#[unsafe(no_mangle)]
pub static K_CF_TYPE_DICT_VAL_CBS: [usize; 5] = [0; 5];
#[unsafe(no_mangle)]
pub static K_CF_TYPE_ARRAY_CBS: [usize; 5] = [0; 5];

pub extern "C" fn cf_dictionary_create_mutable(
    _alloc: *const c_void,
    _cap: isize,
    _kcb: *const c_void,
    _vcb: *const c_void,
) -> *mut c_void {
    alloc_cf(CfKind::Dictionary, CfPayload::Dictionary(HashMap::new()))
}

pub extern "C" fn cf_dictionary_set_value(
    dict: *mut c_void,
    key: *const c_void,
    val: *const c_void,
) {
    if let Some(obj) = unsafe { as_cf_obj(dict) } {
        if let CfPayload::Dictionary(ref mut m) = obj.payload {
            if let Some(existing_k) = dict_find_key_addr(m, key) {
                m.insert(existing_k, val as usize);
            } else {
                if unsafe { as_cf_obj(key) }.is_some() {
                    let _ = cf_retain(key as *mut c_void);
                }
                m.insert(key as usize, val as usize);
            }
        }
    }
}

pub extern "C" fn cf_dictionary_add_value(
    dict: *mut c_void,
    key: *const c_void,
    val: *const c_void,
) {
    if let Some(obj) = unsafe { as_cf_obj(dict) } {
        if let CfPayload::Dictionary(ref mut m) = obj.payload {
            if dict_find_value(m, key).is_none() {
                if unsafe { as_cf_obj(key) }.is_some() {
                    let _ = cf_retain(key as *mut c_void);
                }
                m.insert(key as usize, val as usize);
            }
        }
    }
}

pub extern "C" fn cf_dictionary_get_keys_and_values(
    dict: *const c_void,
    keys: *mut *const c_void,
    values: *mut *const c_void,
) {
    if let Some(obj) = unsafe { as_cf_obj(dict) } {
        if let CfPayload::Dictionary(ref m) = obj.payload {
            for (i, (&k, &v)) in m.iter().enumerate() {
                if !keys.is_null() {
                    unsafe { *keys.add(i) = k as *const c_void };
                }
                if !values.is_null() {
                    unsafe { *values.add(i) = v as *const c_void };
                }
            }
        }
    }
}

pub extern "C" fn cf_dictionary_get_value(dict: *const c_void, key: *const c_void) -> *const c_void {
    if let Some(obj) = unsafe { as_cf_obj(dict) } {
        if let CfPayload::Dictionary(ref m) = obj.payload {
            return dict_find_value(m, key)
                .map(|p| p as *const c_void)
                .unwrap_or(core::ptr::null());
        }
    }
    core::ptr::null()
}

pub extern "C" fn cf_number_is_float_type(num: *const c_void) -> u8 {
    if let Some(obj) = unsafe { as_cf_obj(num) } {
        if matches!(obj.payload, CfPayload::NumberF64(_)) {
            return 1;
        }
    }
    0
}

pub extern "C" fn cf_number_get_type(num: *const c_void) -> isize {
    if let Some(obj) = unsafe { as_cf_obj(num) } {
        return match obj.payload {
            CfPayload::NumberF64(_) => 6, // kCFNumberFloat64Type
            CfPayload::NumberI64(_) => 4, // kCFNumberSInt64Type
            _ => 0,
        };
    }
    0
}

pub extern "C" fn cf_date_get_type_id() -> u64 {
    CfKind::Date as u64
}

pub extern "C" fn cf_date_create(_alloc: *const c_void, at: f64) -> *mut c_void {
    alloc_cf(CfKind::Date, CfPayload::Date(at))
}

pub extern "C" fn cf_date_get_absolute_time(date: *const c_void) -> f64 {
    if let Some(obj) = unsafe { as_cf_obj(date) } {
        if let CfPayload::Date(t) = obj.payload {
            return t;
        }
    }
    cf_absolute_time_get_current()
}

pub extern "C" fn cf_copy_type_id_description(type_id: u64) -> *mut c_void {
    let name = match type_id {
        7 => "CFString",
        17 => "CFDictionary",
        18 => "CFArray",
        19 => "CFData",
        21 => "CFBoolean",
        22 => "CFNumber",
        24 => "CFUUID",
        29 => "CFURL",
        30 => "CFBundle",
        31 => "CFRunLoop",
        32 => "CFDate",
        36 => "CFAttributedString",
        _ => "CFType",
    };
    create_cf_string_from_str(name)
}

pub extern "C" fn cf_copy_description(cf: *const c_void) -> *mut c_void {
    if let Some(s) = read_cf_string(cf) {
        return create_cf_string_from_str(&s);
    }
    if let Some(obj) = unsafe { as_cf_obj(cf) } {
        let desc = match obj.payload {
            CfPayload::NumberI64(v) => format!("{v}"),
            CfPayload::NumberF64(v) => format!("{v}"),
            CfPayload::Boolean(b) => (if b { "true" } else { "false" }).to_string(),
            CfPayload::Url(ref p) => format!("file://{p}"),
            CfPayload::Array(ref v) => format!("<CFArray len={}>", v.len()),
            CfPayload::Dictionary(ref m) => format!("<CFDictionary len={}>", m.len()),
            CfPayload::Data(ref d) => format!("<CFData len={}>", d.len()),
            CfPayload::Date(t) => format!("<CFDate {t}>"),
            CfPayload::AttributedString { ref text, .. } => {
                format!("<CFAttributedString {:?}>", text)
            }
            _ => "<CFObject>".to_string(),
        };
        return create_cf_string_from_str(&desc);
    }
    create_cf_string_from_str("<CFNull>")
}

pub extern "C" fn cf_show(obj: *const c_void) {
    if obj.is_null() {
        eprintln!("[CFShow] (null)");
        return;
    }
    if let Some(s) = read_cf_string(obj) {
        eprintln!("[CFShow] {s}");
        return;
    }
    let desc = cf_copy_description(obj);
    let text = read_cf_string(desc).unwrap_or_else(|| format!("{obj:p}"));
    cf_release(desc);
    eprintln!("[CFShow] {text}");
}

pub extern "C" fn cf_attributed_string_get_type_id() -> u64 {
    CfKind::AttributedString as u64
}

pub extern "C" fn cf_attributed_string_create(
    _alloc: *const c_void,
    str_ref: *const c_void,
    attributes: *const c_void,
) -> *mut c_void {
    let text = read_cf_string(str_ref).unwrap_or_default();
    let string_ref = create_cf_string_from_str(&text) as usize;
    let mut attrs = HashMap::new();
    if let Some(dict_obj) = unsafe { as_cf_obj(attributes) } {
        if let CfPayload::Dictionary(ref map) = dict_obj.payload {
            for (&k, &v) in map {
                if let Some(kname) = read_cf_string(k as *const c_void) {
                    attrs.insert(kname, v);
                }
            }
        }
    }
    alloc_cf(
        CfKind::AttributedString,
        CfPayload::AttributedString {
            text,
            string_ref,
            attrs,
        },
    )
}

pub extern "C" fn cf_attributed_string_get_string(a_str: *const c_void) -> *mut c_void {
    if let Some(obj) = unsafe { as_cf_obj(a_str) } {
        if let CfPayload::AttributedString { string_ref, .. } = obj.payload {
            return string_ref as *mut c_void;
        }
        if matches!(obj.payload, CfPayload::String(_)) {
            return a_str as *mut c_void;
        }
    }
    if read_cf_string(a_str).is_some() {
        return a_str as *mut c_void;
    }
    core::ptr::null_mut()
}

pub extern "C" fn cf_attributed_string_get_length(a_str: *const c_void) -> isize {
    if let Some(obj) = unsafe { as_cf_obj(a_str) } {
        if let CfPayload::AttributedString { ref text, .. } = obj.payload {
            return text.encode_utf16().count() as isize;
        }
    }
    cf_string_get_length(a_str)
}

pub(crate) fn read_cf_attributed_string_for_coretext(
    ptr: *const c_void,
) -> Option<(Option<String>, Option<*const c_void>, Option<[f64; 4]>)> {
    if !is_valid_cf_ptr(ptr) {
        return None;
    }
    if let Some(obj) = unsafe { as_cf_obj(ptr) } {
        if let CfPayload::AttributedString {
            ref text,
            ref attrs,
            ..
        } = obj.payload
        {
            let font_ptr = ["NSFont", "kCTFontAttributeName", "NSFontAttributeName"]
                .iter()
                .find_map(|k| attrs.get(*k).copied())
                .filter(|&p| p != 0)
                .map(|p| p as *const c_void);
            let fg_rgba = [
                "CTForegroundColor",
                "NSColor",
                "kCTForegroundColorAttributeName",
                "NSForegroundColorAttributeName",
            ]
            .iter()
            .find_map(|k| attrs.get(*k).copied())
            .filter(|&p| p != 0)
            .and_then(|p| darwin_gui::coregraphics::read_cg_color_rgba(p as *const c_void));
            return Some((Some(text.clone()), font_ptr, fg_rgba));
        }
    }
    read_cf_string(ptr).map(|s| (Some(s), None, None))
}

pub extern "C" fn cf_string_create_mutable(_alloc: *const c_void, _max_len: isize) -> *mut c_void {
    create_cf_string_from_str("")
}

pub extern "C" fn cf_string_append(the_str: *mut c_void, appended: *const c_void) {
    let Some(extra) = read_cf_string(appended) else {
        return;
    };
    if let Some(obj) = unsafe { as_cf_obj(the_str) } {
        if let CfPayload::String(ref mut s) = obj.payload {
            s.push_str(&extra);
        }
    }
}

pub extern "C" fn cf_string_insert(the_str: *mut c_void, idx: isize, inserted: *const c_void) {
    let Some(ins) = read_cf_string(inserted) else {
        return;
    };
    if let Some(obj) = unsafe { as_cf_obj(the_str) } {
        if let CfPayload::String(ref mut s) = obj.payload {
            let mut u16_units: Vec<u16> = s.encode_utf16().collect();
            let pos = (idx.max(0) as usize).min(u16_units.len());
            let ins_units: Vec<u16> = ins.encode_utf16().collect();
            u16_units.splice(pos..pos, ins_units);
            *s = String::from_utf16_lossy(&u16_units);
        }
    }
}

pub extern "C" fn cf_string_compare_with_options(
    s1: *const c_void,
    s2: *const c_void,
    range: CfRange,
    options: usize,
) -> isize {
    let a_full = read_cf_string(s1).unwrap_or_default();
    let b = read_cf_string(s2).unwrap_or_default();
    let a_u16: Vec<u16> = a_full.encode_utf16().collect();
    let start = (range.location.max(0) as usize).min(a_u16.len());
    let end = (start.saturating_add(range.length.max(0) as usize)).min(a_u16.len());
    let a = String::from_utf16_lossy(&a_u16[start..end]);
    let case_insensitive = (options & 1) != 0;
    let ord = if case_insensitive {
        a.to_lowercase().cmp(&b.to_lowercase())
    } else {
        a.cmp(&b)
    };
    match ord {
        core::cmp::Ordering::Less => -1,
        core::cmp::Ordering::Equal => 0,
        core::cmp::Ordering::Greater => 1,
    }
}

pub extern "C" fn cf_string_compare(s1: *const c_void, s2: *const c_void, options: usize) -> isize {
    let a = read_cf_string(s1).unwrap_or_default();
    let b = read_cf_string(s2).unwrap_or_default();
    let ord = if (options & 1) != 0 {
        a.to_lowercase().cmp(&b.to_lowercase())
    } else {
        a.cmp(&b)
    };
    match ord {
        core::cmp::Ordering::Less => -1,
        core::cmp::Ordering::Equal => 0,
        core::cmp::Ordering::Greater => 1,
    }
}

pub extern "C" fn cf_string_has_suffix(s: *const c_void, suffix: *const c_void) -> u8 {
    let Some(a) = read_cf_string(s) else {
        return 0;
    };
    let Some(b) = read_cf_string(suffix) else {
        return 0;
    };
    if a.ends_with(&b) { 1 } else { 0 }
}

pub extern "C" fn cf_string_get_system_encoding() -> u32 {
    0x0800_0100 // kCFStringEncodingUTF8
}

pub extern "C" fn cf_number_create(
    _alloc: *const c_void,
    num_type: c_int,
    val_ptr: *const c_void,
) -> *mut c_void {
    if val_ptr.is_null() {
        return alloc_cf(CfKind::Number, CfPayload::NumberI64(0));
    }
    let payload = match num_type {
        1 => CfPayload::NumberI64(unsafe { *(val_ptr as *const i8) } as i64),
        2 => CfPayload::NumberI64(unsafe { *(val_ptr as *const i16) } as i64),
        3 | 9 => CfPayload::NumberI64(unsafe { *(val_ptr as *const i32) } as i64),
        4 | 10 | 11 | 15 => CfPayload::NumberI64(unsafe { *(val_ptr as *const i64) }),
        5 | 12 => CfPayload::NumberF64(unsafe { *(val_ptr as *const f32) } as f64),
        6 | 13 | 16 => CfPayload::NumberF64(unsafe { *(val_ptr as *const f64) }),
        _ => CfPayload::NumberI64(unsafe { *(val_ptr as *const i64) }),
    };
    alloc_cf(CfKind::Number, payload)
}

pub extern "C" fn cf_number_get_value(
    num: *const c_void,
    num_type: c_int,
    out_ptr: *mut c_void,
) -> u8 {
    if out_ptr.is_null() {
        return 0;
    }
    let Some(obj) = (unsafe { as_cf_obj(num) }) else {
        return 0;
    };
    let (iv, fv) = match obj.payload {
        CfPayload::NumberI64(v) => (v, v as f64),
        CfPayload::NumberF64(v) => (v as i64, v),
        CfPayload::Boolean(b) => (if b { 1 } else { 0 }, if b { 1.0 } else { 0.0 }),
        _ => return 0,
    };
    unsafe {
        match num_type {
            1 => *(out_ptr as *mut i8) = iv as i8,
            2 => *(out_ptr as *mut i16) = iv as i16,
            3 | 9 => *(out_ptr as *mut i32) = iv as i32,
            4 | 10 | 11 | 15 => *(out_ptr as *mut i64) = iv,
            5 | 12 => *(out_ptr as *mut f32) = fv as f32,
            6 | 13 | 16 => *(out_ptr as *mut f64) = fv,
            _ => *(out_ptr as *mut i64) = iv,
        }
    }
    1
}

pub extern "C" fn cf_uuid_create(_alloc: *const c_void) -> *mut c_void {
    let mut bytes = [0u8; 16];
    let _ = unsafe {
        darwin_sys::linux::raw_syscall3(
            darwin_sys::linux::NR_GETRANDOM,
            bytes.as_mut_ptr() as u64,
            16,
            0,
        )
    };
    alloc_cf(CfKind::Uuid, CfPayload::Uuid(bytes))
}

#[repr(C)]
pub struct CfUuidBytes {
    pub bytes: [u8; 16],
}

pub extern "C" fn cf_uuid_get_uuid_bytes(uuid: *const c_void) -> CfUuidBytes {
    if let Some(obj) = unsafe { as_cf_obj(uuid) } {
        if let CfPayload::Uuid(b) = obj.payload {
            return CfUuidBytes { bytes: b };
        }
    }
    CfUuidBytes { bytes: [0; 16] }
}

pub fn create_cf_string_from_str(s: &str) -> *mut c_void {
    alloc_cf(CfKind::String, CfPayload::String(s.to_string()))
}

fn bundle_root_from_exe() -> String {
    let exe = crate::get_executable_path();
    // `<bundle>.app/Contents/MacOS/<exe>` -> `<bundle>.app`
    if let Some(idx) = exe.rfind("/Contents/MacOS/") {
        return exe[..idx].to_string();
    }
    std::path::Path::new(&exe)
        .parent()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| "/".to_string())
}

fn app_name_from_exe() -> String {
    let exe = crate::get_executable_path();
    std::path::Path::new(&exe)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("MacApp")
        .to_string()
}

fn bundle_path_of(bundle: *const c_void) -> String {
    if let Some(obj) = unsafe { as_cf_obj(bundle) } {
        if let CfPayload::Bundle { ref path, .. } = obj.payload {
            if !path.is_empty() {
                return path.clone();
            }
        }
    }
    bundle_root_from_exe()
}

pub extern "C" fn cf_bundle_get_main_bundle() -> *mut c_void {
    alloc_cf(
        CfKind::Bundle,
        CfPayload::Bundle {
            path: bundle_root_from_exe(),
            handle: 0,
        },
    )
}

pub extern "C" fn cf_bundle_create(_alloc: *const c_void, bundle_url: *const c_void) -> *mut c_void {
    let raw_path = if let Some(obj) = unsafe { as_cf_obj(bundle_url) } {
        if let CfPayload::Url(ref p) = obj.payload {
            p.clone()
        } else {
            return core::ptr::null_mut();
        }
    } else {
        return core::ptr::null_mut();
    };
    let host_path = darwin_sys::vfs::translate_path_str(&raw_path);
    if !std::path::Path::new(&host_path).exists() {
        return core::ptr::null_mut();
    }
    alloc_cf(
        CfKind::Bundle,
        CfPayload::Bundle {
            path: host_path,
            handle: 0,
        },
    )
}

pub extern "C" fn cf_bundle_load_executable(bundle: *mut c_void) -> u8 {
    let Some(obj) = (unsafe { as_cf_obj(bundle) }) else {
        return 0;
    };
    let (bundle_path, existing) = match obj.payload {
        CfPayload::Bundle { ref path, handle } => (path.clone(), handle),
        _ => return 0,
    };
    if existing != 0 {
        return 1;
    }
    let exe_path = match darwin_dyld::bundle::resolve_app_bundle(std::path::Path::new(&bundle_path)) {
        Ok(Some(info)) => info.executable_path.to_string_lossy().into_owned(),
        _ => return 0,
    };
    let handle = darwin_dyld::runtime::rt_dlopen(Some(&exe_path), darwin_dyld::runtime::DARWIN_RTLD_GLOBAL);
    if handle == 0 {
        return 0;
    }
    if let CfPayload::Bundle { handle: ref mut h, .. } = obj.payload {
        *h = handle;
    }
    1
}

pub extern "C" fn cf_bundle_is_executable_loaded(bundle: *const c_void) -> u8 {
    if let Some(obj) = unsafe { as_cf_obj(bundle) } {
        if let CfPayload::Bundle { handle, .. } = obj.payload {
            return if handle != 0 { 1 } else { 0 };
        }
    }
    0
}

pub extern "C" fn cf_bundle_get_function_pointer_for_name(
    bundle: *mut c_void,
    func_name: *const c_void,
) -> *mut c_void {
    let Some(name) = read_cf_string(func_name) else {
        return core::ptr::null_mut();
    };
    let Some(obj) = (unsafe { as_cf_obj(bundle) }) else {
        return core::ptr::null_mut();
    };
    let handle = match obj.payload {
        CfPayload::Bundle { handle, .. } => handle,
        _ => return core::ptr::null_mut(),
    };
    let handle = if handle == 0 {
        if cf_bundle_load_executable(bundle) == 0 {
            // Fall back to main executable global namespace
            darwin_dyld::runtime::DARWIN_RTLD_DEFAULT
        } else if let CfPayload::Bundle { handle, .. } = obj.payload {
            handle
        } else {
            return core::ptr::null_mut();
        }
    } else {
        handle
    };
    darwin_dyld::runtime::rt_dlsym(handle, &name) as *mut c_void
}

pub extern "C" fn cf_bundle_copy_bundle_url(bundle: *const c_void) -> *mut c_void {
    alloc_cf(CfKind::Url, CfPayload::Url(bundle_path_of(bundle)))
}

pub extern "C" fn cf_bundle_copy_executable_url(bundle: *const c_void) -> *mut c_void {
    let bp = bundle_path_of(bundle);
    if let Ok(Some(info)) = darwin_dyld::bundle::resolve_app_bundle(std::path::Path::new(&bp)) {
        return alloc_cf(
            CfKind::Url,
            CfPayload::Url(info.executable_path.to_string_lossy().into_owned()),
        );
    }
    alloc_cf(CfKind::Url, CfPayload::Url(crate::get_executable_path()))
}

pub extern "C" fn cf_bundle_copy_resources_url(bundle: *const c_void) -> *mut c_void {
    let root = bundle_path_of(bundle);
    alloc_cf(CfKind::Url, CfPayload::Url(format!("{root}/Contents/Resources")))
}

pub extern "C" fn cf_bundle_copy_info_dictionary_in_directory(
    bundle_url: *const c_void,
) -> *mut c_void {
    let Some(raw) = read_cf_url_path(bundle_url) else {
        return core::ptr::null_mut();
    };
    let mut dir = std::path::PathBuf::from(&raw);
    if !dir.exists() {
        dir = std::path::PathBuf::from(darwin_sys::vfs::translate_path_str(&raw));
    }
    let candidates = [
        dir.join("Contents").join("Info.plist"),
        dir.join("Resources").join("Info.plist"),
        dir.join("Versions").join("Current").join("Resources").join("Info.plist"),
        dir.join("Info.plist"),
    ];
    let Some(xml) = candidates
        .iter()
        .find_map(|p| std::fs::read_to_string(p).ok())
    else {
        return core::ptr::null_mut();
    };
    let parsed = parse_prefs_plist(&xml);
    let mut m = HashMap::with_capacity(parsed.len());
    for (k, v) in parsed {
        let cf_k = create_cf_string_from_str(&k) as usize;
        m.insert(cf_k, v);
    }
    alloc_cf(CfKind::Dictionary, CfPayload::Dictionary(m))
}

pub extern "C" fn cf_bundle_get_value_for_info_key(
    _bundle: *const c_void,
    key: *const c_void,
) -> *const c_void {
    let key_str = read_cf_string(key).unwrap_or_default();
    match key_str.as_str() {
        "CFBundleName" | "CFBundleDisplayName" | "CFBundleExecutable" => {
            create_cf_string_from_str(&app_name_from_exe()) as *const c_void
        }
        "CFBundleVersion" | "CFBundleShortVersionString" => {
            create_cf_string_from_str("1.0") as *const c_void
        }
        "CFBundleIdentifier" => {
            create_cf_string_from_str("dev.macrun.app") as *const c_void
        }
        _ => core::ptr::null(),
    }
}

pub extern "C" fn cf_url_copy_file_system_path(url: *const c_void, _style: isize) -> *mut c_void {
    if let Some(obj) = unsafe { as_cf_obj(url) } {
        if let CfPayload::Url(ref path) = obj.payload {
            return create_cf_string_from_str(path);
        }
    }
    create_cf_string_from_str("")
}

pub extern "C" fn cf_url_get_file_system_representation(
    url: *const c_void,
    _resolve_base: u8,
    buf: *mut u8,
    max_len: isize,
) -> u8 {
    if buf.is_null() || max_len <= 0 {
        return 0;
    }
    if let Some(obj) = unsafe { as_cf_obj(url) } {
        if let CfPayload::Url(ref path) = obj.payload {
            let bytes = path.as_bytes();
            if bytes.len() + 1 <= max_len as usize {
                unsafe {
                    core::ptr::copy_nonoverlapping(bytes.as_ptr(), buf, bytes.len());
                    *buf.add(bytes.len()) = 0;
                }
                return 1;
            }
        }
    }
    0
}

pub extern "C" fn cf_string_get_cstring_ptr(s: *const c_void, _encoding: u32) -> *const c_char {
    if s.is_null() {
        return core::ptr::null();
    }
    if let Some(obj) = unsafe { as_cf_obj(s) } {
        if let CfPayload::String(ref text) = obj.payload {
            if let Ok(cs) = std::ffi::CString::new(text.as_str()) {
                return cs.into_raw();
            }
        }
        return core::ptr::null();
    }
    let cs = unsafe { &*(s as *const CfConstantString) };
    cs.data
}

static CF_BOOLEAN_TRUE_OBJ: CfObject = CfObject {
    isa: &raw const crate::objc::OBJC_CLASS_NSOBJECT,
    magic: CF_HEAP_MAGIC,
    kind: CfKind::Boolean,
    refcount: AtomicUsize::new(1 << 30),
    payload: CfPayload::Boolean(true),
};
static CF_BOOLEAN_FALSE_OBJ: CfObject = CfObject {
    isa: &raw const crate::objc::OBJC_CLASS_NSOBJECT,
    magic: CF_HEAP_MAGIC,
    kind: CfKind::Boolean,
    refcount: AtomicUsize::new(1 << 30),
    payload: CfPayload::Boolean(false),
};
static CF_MAIN_RUNLOOP_OBJ: CfObject = CfObject {
    isa: &raw const crate::objc::OBJC_CLASS_NSOBJECT,
    magic: CF_HEAP_MAGIC,
    kind: CfKind::RunLoop,
    refcount: AtomicUsize::new(1 << 30),
    payload: CfPayload::RunLoop,
};

#[unsafe(no_mangle)]
pub static K_CF_BOOLEAN_TRUE: SyncPtr =
    SyncPtr((&raw const CF_BOOLEAN_TRUE_OBJ) as *const c_void);
#[unsafe(no_mangle)]
pub static K_CF_BOOLEAN_FALSE: SyncPtr =
    SyncPtr((&raw const CF_BOOLEAN_FALSE_OBJ) as *const c_void);

static UUID_INTERN: Mutex<Option<HashMap<[u8; 16], usize>>> = Mutex::new(None);

pub extern "C" fn cf_uuid_get_constant_uuid_with_bytes(
    _alloc: *const c_void,
    b0: u8,
    b1: u8,
    b2: u8,
    b3: u8,
    b4: u8,
    b5: u8,
    b6: u8,
    b7: u8,
    b8: u8,
    b9: u8,
    b10: u8,
    b11: u8,
    b12: u8,
    b13: u8,
    b14: u8,
    b15: u8,
) -> *mut c_void {
    let bytes = [b0, b1, b2, b3, b4, b5, b6, b7, b8, b9, b10, b11, b12, b13, b14, b15];
    let mut guard = UUID_INTERN.lock().unwrap();
    let map = guard.get_or_insert_with(HashMap::new);
    if let Some(&ptr) = map.get(&bytes) {
        return ptr as *mut c_void;
    }
    let obj = Box::new(CfObject {
        isa: &raw const crate::objc::OBJC_CLASS_NSOBJECT,
        magic: CF_HEAP_MAGIC,
        kind: CfKind::Uuid,
        refcount: AtomicUsize::new(1 << 30),
        payload: CfPayload::Uuid(bytes),
    });
    let ptr = Box::into_raw(obj) as usize;
    map.insert(bytes, ptr);
    ptr as *mut c_void
}

pub extern "C" fn cf_uuid_create_from_uuid_bytes(
    _alloc: *const c_void,
    bytes: CfUuidBytes,
) -> *mut c_void {
    alloc_cf(CfKind::Uuid, CfPayload::Uuid(bytes.bytes))
}

pub extern "C" fn cf_boolean_get_value(b: *const c_void) -> u8 {
    if let Some(obj) = unsafe { as_cf_obj(b) } {
        if let CfPayload::Boolean(v) = obj.payload {
            return if v { 1 } else { 0 };
        }
    }
    0
}

pub extern "C" fn cf_equal(a: *const c_void, b: *const c_void) -> u8 {
    if a == b {
        return 1;
    }
    if a.is_null() || b.is_null() {
        return 0;
    }
    if let (Some(sa), Some(sb)) = (read_cf_string(a), read_cf_string(b)) {
        return u8::from(sa == sb);
    }
    if let (Some(da), Some(db)) = (read_cf_data_bytes(a), read_cf_data_bytes(b)) {
        return u8::from(da == db);
    }
    if let (Some(ua), Some(ub)) = (read_cf_url_path(a), read_cf_url_path(b)) {
        return u8::from(ua == ub);
    }
    if cf_get_type_id(a) == cf_number_get_type_id() && cf_get_type_id(b) == cf_number_get_type_id() {
        let mut fa: f64 = 0.0;
        let mut fb: f64 = 0.0;
        if cf_number_get_value(a, 6, (&raw mut fa) as *mut c_void) != 0
            && cf_number_get_value(b, 6, (&raw mut fb) as *mut c_void) != 0
        {
            return u8::from(fa == fb);
        }
    }
    0
}

pub extern "C" fn cf_string_get_type_id() -> u64 { CfKind::String as u64 }
pub extern "C" fn cf_data_get_type_id() -> u64 { CfKind::Data as u64 }
pub extern "C" fn cf_array_get_type_id() -> u64 { CfKind::Array as u64 }
pub extern "C" fn cf_dictionary_get_type_id() -> u64 { CfKind::Dictionary as u64 }
pub extern "C" fn cf_boolean_get_type_id() -> u64 { CfKind::Boolean as u64 }
pub extern "C" fn cf_number_get_type_id() -> u64 { CfKind::Number as u64 }
pub extern "C" fn cf_uuid_get_type_id() -> u64 { CfKind::Uuid as u64 }
pub extern "C" fn cf_url_get_type_id() -> u64 { CfKind::Url as u64 }

static MAIN_THREAD_ID: OnceLock<ThreadId> = OnceLock::new();

pub fn set_main_thread() {
    let _ = MAIN_THREAD_ID.set(std::thread::current().id());
}

#[inline]
pub fn is_main_thread() -> bool {
    MAIN_THREAD_ID
        .get()
        .map_or(true, |&id| id == std::thread::current().id())
}

thread_local! {
    static THREAD_RUNLOOP: Cell<usize> = const { Cell::new(0) };
}

pub extern "C" fn cf_run_loop_get_main() -> *mut c_void {
    (&raw const CF_MAIN_RUNLOOP_OBJ) as *mut c_void
}

pub extern "C" fn cf_run_loop_get_current() -> *mut c_void {
    if is_main_thread() {
        return cf_run_loop_get_main();
    }
    THREAD_RUNLOOP.with(|slot| {
        let existing = slot.get();
        if existing != 0 {
            return existing as *mut c_void;
        }
        let obj = Box::new(CfObject {
            isa: &raw const crate::objc::OBJC_CLASS_NSOBJECT,
            magic: CF_HEAP_MAGIC,
            kind: CfKind::RunLoop,
            refcount: AtomicUsize::new(1 << 30),
            payload: CfPayload::RunLoop,
        });
        let ptr = Box::into_raw(obj) as usize;
        slot.set(ptr);
        ptr as *mut c_void
    })
}

pub extern "C" fn cf_run_loop_noop() {}

pub extern "C" fn cf_run_loop_create_obj() -> *mut c_void {
    alloc_cf(CfKind::RunLoop, CfPayload::RunLoop)
}

#[repr(C)]
pub struct CfRunLoopSourceContext {
    version: isize,
    info: *mut c_void,
    retain: *const c_void,
    release: *const c_void,
    copy_description: *const c_void,
    equal: *const c_void,
    hash: *const c_void,
    schedule: *const c_void,
    cancel: *const c_void,
    perform: Option<extern "C" fn(*mut c_void)>,
}

#[repr(C)]
pub struct CfRunLoopTimerContext {
    pub version: isize,
    pub info: *mut c_void,
    pub retain: *const c_void,
    pub release: *const c_void,
    pub copy_description: *const c_void,
}

#[repr(C)]
pub struct CfRunLoopObserverContext {
    pub version: isize,
    pub info: *mut c_void,
    pub retain: *const c_void,
    pub release: *const c_void,
    pub copy_description: *const c_void,
}

const K_CF_RUN_LOOP_ENTRY: usize = 1 << 0;
const K_CF_RUN_LOOP_BEFORE_TIMERS: usize = 1 << 1;
const K_CF_RUN_LOOP_BEFORE_SOURCES: usize = 1 << 2;
const K_CF_RUN_LOOP_BEFORE_WAITING: usize = 1 << 5;
const K_CF_RUN_LOOP_AFTER_WAITING: usize = 1 << 6;
const K_CF_RUN_LOOP_EXIT: usize = 1 << 7;

static RUNLOOP_SOURCES: Mutex<Vec<usize>> = Mutex::new(Vec::new());
static RUNLOOP_TIMERS: Mutex<Vec<usize>> = Mutex::new(Vec::new());
static RUNLOOP_OBSERVERS: Mutex<Vec<usize>> = Mutex::new(Vec::new());
static RUNLOOP_SOCKETS: Mutex<Vec<usize>> = Mutex::new(Vec::new());

#[repr(C)]
#[derive(Clone, Copy)]
struct LinuxPollFd {
    fd: c_int,
    events: i16,
    revents: i16,
}

#[repr(C)]
pub struct CfSocketContext {
    pub version: isize,
    pub info: *mut c_void,
    pub retain: *const c_void,
    pub release: *const c_void,
    pub copy_description: *const c_void,
}

unsafe extern "C" {
    fn poll(fds: *mut c_void, nfds: c_ulong, timeout: c_int) -> c_int;
}

pub extern "C" fn cf_run_loop_source_create(
    _alloc: *const c_void,
    order: isize,
    ctx: *const CfRunLoopSourceContext,
) -> *mut c_void {
    let (info, perform) = if !ctx.is_null() {
        let c = unsafe { &*ctx };
        if c.version == 0 {
            (
                c.info as usize,
                c.perform.map(|f| f as usize).unwrap_or(0),
            )
        } else {
            (0, 0)
        }
    } else {
        (0, 0)
    };
    let ptr = alloc_cf(
        CfKind::RunLoop,
        CfPayload::RunLoopSource {
            info,
            perform,
            order,
            owner_rl: AtomicUsize::new(0),
            signaled: AtomicBool::new(false),
            valid: AtomicBool::new(true),
        },
    );
    if perform != 0 {
        RUNLOOP_SOURCES.lock().unwrap().push(ptr as usize);
    }
    ptr
}

pub extern "C" fn cf_run_loop_add_source(rl: *mut c_void, src: *mut c_void, _mode: *const c_void) {
    if rl.is_null() {
        return;
    }
    let mut should_wake = false;
    if let Some(obj) = unsafe { as_cf_obj(src) } {
        match obj.payload {
            CfPayload::RunLoopSource { ref owner_rl, .. } => {
                owner_rl.store(rl as usize, Ordering::Release);
                should_wake = true;
            }
            CfPayload::SocketSource { socket } => {
                if let Some(sobj) = unsafe { as_cf_obj(socket as *const c_void) } {
                    if let CfPayload::Socket { ref owner_rl, .. } = sobj.payload {
                        owner_rl.store(rl as usize, Ordering::Release);
                        should_wake = true;
                    }
                }
            }
            _ => {}
        }
    }
    if should_wake {
        cf_run_loop_wake_up(rl);
    }
}

pub extern "C" fn cf_run_loop_remove_source(rl: *mut c_void, src: *mut c_void, _mode: *const c_void) {
    if let Some(obj) = unsafe { as_cf_obj(src) } {
        match obj.payload {
            CfPayload::RunLoopSource { ref owner_rl, .. } => {
                let _ = owner_rl.compare_exchange(
                    rl as usize,
                    0,
                    Ordering::AcqRel,
                    Ordering::Relaxed,
                );
            }
            CfPayload::SocketSource { socket } => {
                if let Some(sobj) = unsafe { as_cf_obj(socket as *const c_void) } {
                    if let CfPayload::Socket { ref owner_rl, .. } = sobj.payload {
                        let _ = owner_rl.compare_exchange(
                            rl as usize,
                            0,
                            Ordering::AcqRel,
                            Ordering::Relaxed,
                        );
                    }
                }
            }
            _ => {}
        }
    }
}

pub extern "C" fn cf_run_loop_source_signal(src: *mut c_void) {
    let mut owner = 0usize;
    if let Some(obj) = unsafe { as_cf_obj(src) } {
        if let CfPayload::RunLoopSource {
            ref signaled,
            ref owner_rl,
            ..
        } = obj.payload
        {
            signaled.store(true, Ordering::Release);
            owner = owner_rl.load(Ordering::Acquire);
        }
    }
    if owner != 0 {
        cf_run_loop_wake_up(owner as *mut c_void);
    }
}

pub extern "C" fn cf_run_loop_source_invalidate(src: *mut c_void) {
    if let Some(obj) = unsafe { as_cf_obj(src) } {
        if let CfPayload::RunLoopSource { ref valid, .. } = obj.payload {
            valid.store(false, Ordering::Release);
        }
    }
}

pub extern "C" fn cf_run_loop_timer_create(
    _alloc: *const c_void,
    fire_date: f64,
    interval: f64,
    _flags: usize,
    _order: isize,
    callout: Option<extern "C" fn(*mut c_void, *mut c_void)>,
    ctx: *const CfRunLoopTimerContext,
) -> *mut c_void {
    let info = if !ctx.is_null() {
        let c = unsafe { &*ctx };
        if c.version == 0 { c.info as usize } else { 0 }
    } else {
        0
    };
    let callout_addr = callout.map(|f| f as usize).unwrap_or(0);
    let ptr = alloc_cf(
        CfKind::RunLoop,
        CfPayload::RunLoopTimer {
            info,
            callout: callout_addr,
            next_fire: Mutex::new(fire_date),
            interval,
            owner_rl: AtomicUsize::new(0),
            valid: AtomicBool::new(true),
        },
    );
    if callout_addr != 0 {
        RUNLOOP_TIMERS.lock().unwrap().push(ptr as usize);
    }
    ptr
}

pub extern "C" fn cf_run_loop_add_timer(rl: *mut c_void, timer: *mut c_void, _mode: *const c_void) {
    if rl.is_null() {
        return;
    }
    if let Some(obj) = unsafe { as_cf_obj(timer) } {
        if let CfPayload::RunLoopTimer { ref owner_rl, .. } = obj.payload {
            owner_rl.store(rl as usize, Ordering::Release);
        }
    }
    cf_run_loop_wake_up(rl);
}

pub extern "C" fn cf_run_loop_remove_timer(
    rl: *mut c_void,
    timer: *mut c_void,
    _mode: *const c_void,
) {
    if let Some(obj) = unsafe { as_cf_obj(timer) } {
        if let CfPayload::RunLoopTimer { ref owner_rl, .. } = obj.payload {
            let _ = owner_rl.compare_exchange(
                rl as usize,
                0,
                Ordering::AcqRel,
                Ordering::Relaxed,
            );
        }
    }
}

pub extern "C" fn cf_run_loop_timer_set_next_fire_date(timer: *mut c_void, fire_date: f64) {
    if let Some(obj) = unsafe { as_cf_obj(timer) } {
        if let CfPayload::RunLoopTimer { ref next_fire, .. } = obj.payload {
            *next_fire.lock().unwrap() = fire_date;
        }
    }
}

pub extern "C" fn cf_run_loop_timer_invalidate(timer: *mut c_void) {
    if let Some(obj) = unsafe { as_cf_obj(timer) } {
        if let CfPayload::RunLoopTimer { ref valid, .. } = obj.payload {
            valid.store(false, Ordering::Release);
        }
    }
}

pub extern "C" fn cf_run_loop_timer_get_interval(timer: *const c_void) -> f64 {
    if let Some(obj) = unsafe { as_cf_obj(timer) } {
        if let CfPayload::RunLoopTimer { interval, .. } = obj.payload {
            return interval;
        }
    }
    0.016
}

pub extern "C" fn cf_run_loop_observer_create(
    _alloc: *const c_void,
    activities: usize,
    repeats: u8,
    order: isize,
    callout: usize,
    context: *const CfRunLoopObserverContext,
) -> *mut c_void {
    let (info, release_fn) = if !context.is_null() {
        let c = unsafe { &*context };
        if c.version == 0 {
            let mut info_val = c.info as usize;
            if !c.retain.is_null() && info_val != 0 {
                let retain_fn: extern "C" fn(*const c_void) -> *const c_void =
                    unsafe { core::mem::transmute(c.retain) };
                info_val = retain_fn(c.info as *const c_void) as usize;
            }
            (info_val, c.release as usize)
        } else {
            (0, 0)
        }
    } else {
        (0, 0)
    };
    let ptr = alloc_cf(
        CfKind::RunLoop,
        CfPayload::RunLoopObserver {
            activities,
            repeats: repeats != 0,
            order,
            callout,
            info,
            release_fn,
            info_released: AtomicBool::new(false),
            owner_rl: AtomicUsize::new(0),
            valid: AtomicBool::new(true),
        },
    );
    RUNLOOP_OBSERVERS.lock().unwrap().push(ptr as usize);
    ptr
}

pub extern "C" fn cf_run_loop_add_observer(
    rl: *mut c_void,
    observer: *mut c_void,
    _mode: *const c_void,
) {
    if rl.is_null() {
        return;
    }
    if let Some(obj) = unsafe { as_cf_obj(observer) } {
        if let CfPayload::RunLoopObserver {
            ref owner_rl,
            ref valid,
            ..
        } = obj.payload
        {
            if valid.load(Ordering::Acquire) {
                owner_rl.store(rl as usize, Ordering::Release);
            }
        }
    }
}

pub extern "C" fn cf_run_loop_remove_observer(
    rl: *mut c_void,
    observer: *mut c_void,
    _mode: *const c_void,
) {
    if let Some(obj) = unsafe { as_cf_obj(observer) } {
        if let CfPayload::RunLoopObserver { ref owner_rl, .. } = obj.payload {
            let _ = owner_rl.compare_exchange(
                rl as usize,
                0,
                Ordering::AcqRel,
                Ordering::Relaxed,
            );
        }
    }
}

pub extern "C" fn cf_run_loop_contains_observer(
    rl: *const c_void,
    observer: *const c_void,
    _mode: *const c_void,
) -> u8 {
    if rl.is_null() {
        return 0;
    }
    if let Some(obj) = unsafe { as_cf_obj(observer) } {
        if let CfPayload::RunLoopObserver {
            ref owner_rl,
            ref valid,
            ..
        } = obj.payload
        {
            if valid.load(Ordering::Acquire) && owner_rl.load(Ordering::Acquire) == rl as usize {
                return 1;
            }
        }
    }
    0
}

pub extern "C" fn cf_run_loop_observer_invalidate(observer: *mut c_void) {
    let mut rel_pair: Option<(usize, usize)> = None;
    if let Some(obj) = unsafe { as_cf_obj(observer) } {
        if let CfPayload::RunLoopObserver {
            ref valid,
            ref owner_rl,
            info,
            release_fn,
            ref info_released,
            ..
        } = obj.payload
        {
            valid.store(false, Ordering::Release);
            owner_rl.store(0, Ordering::Release);
            if release_fn != 0 && info != 0 && !info_released.swap(true, Ordering::AcqRel) {
                rel_pair = Some((release_fn, info));
            }
        }
    }
    RUNLOOP_OBSERVERS
        .lock()
        .unwrap()
        .retain(|&p| p != observer as usize);
    if let Some((release_fn, info)) = rel_pair {
        let rel: extern "C" fn(*const c_void) = unsafe { core::mem::transmute(release_fn) };
        rel(info as *const c_void);
    }
}

pub extern "C" fn cf_run_loop_observer_is_valid(observer: *const c_void) -> u8 {
    if let Some(obj) = unsafe { as_cf_obj(observer) } {
        if let CfPayload::RunLoopObserver { ref valid, .. } = obj.payload {
            return if valid.load(Ordering::Acquire) { 1 } else { 0 };
        }
    }
    0
}

pub extern "C" fn cf_run_loop_observer_get_activities(observer: *const c_void) -> usize {
    if let Some(obj) = unsafe { as_cf_obj(observer) } {
        if let CfPayload::RunLoopObserver { activities, .. } = obj.payload {
            return activities;
        }
    }
    0
}

pub extern "C" fn cf_run_loop_observer_get_order(observer: *const c_void) -> isize {
    if let Some(obj) = unsafe { as_cf_obj(observer) } {
        if let CfPayload::RunLoopObserver { order, .. } = obj.payload {
            return order;
        }
    }
    0
}

pub extern "C" fn cf_run_loop_observer_does_repeat(observer: *const c_void) -> u8 {
    if let Some(obj) = unsafe { as_cf_obj(observer) } {
        if let CfPayload::RunLoopObserver { repeats, .. } = obj.payload {
            return if repeats { 1 } else { 0 };
        }
    }
    0
}

fn fire_runloop_observers(rl: usize, activity: usize) {
    let mut snapshot: Vec<(usize, isize)> = {
        let guard = RUNLOOP_OBSERVERS.lock().unwrap();
        let mut out = Vec::new();
        for &ptr in guard.iter() {
            if let Some(obj) = unsafe { as_cf_obj(ptr as *const c_void) } {
                if let CfPayload::RunLoopObserver {
                    activities,
                    order,
                    callout,
                    ref owner_rl,
                    ref valid,
                    ..
                } = obj.payload
                {
                    if valid.load(Ordering::Acquire)
                        && callout != 0
                        && owner_rl.load(Ordering::Acquire) == rl
                        && (activities & activity) != 0
                    {
                        cf_retain(ptr as *mut c_void);
                        out.push((ptr, order));
                    }
                }
            }
        }
        out
    };
    if snapshot.is_empty() {
        return;
    }
    snapshot.sort_by_key(|&(_, order)| order);
    for (ptr, _) in snapshot {
        let invoke_pair = if let Some(obj) = unsafe { as_cf_obj(ptr as *const c_void) } {
            if let CfPayload::RunLoopObserver {
                activities,
                repeats,
                callout,
                info,
                ref owner_rl,
                ref valid,
                ..
            } = obj.payload
            {
                if valid.load(Ordering::Acquire)
                    && callout != 0
                    && owner_rl.load(Ordering::Acquire) == rl
                    && (activities & activity) != 0
                {
                    if !repeats {
                        valid.store(false, Ordering::Release);
                    }
                    Some((callout, info))
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };
        if let Some((callout, info)) = invoke_pair {
            let f: extern "C" fn(*mut c_void, usize, *mut c_void) =
                unsafe { core::mem::transmute(callout) };
            f(ptr as *mut c_void, activity, info as *mut c_void);
        }
        cf_release(ptr as *mut c_void);
    }
}

/// Fire `BeforeTimers`/`BeforeSources` observers, signaled `CFRunLoopSource`s, due `CFRunLoopTimer`s, and ready `CFSocket`s owned by `rl`.
pub fn pump_runloop_for(rl: usize) -> usize {
    fire_runloop_observers(rl, K_CF_RUN_LOOP_BEFORE_TIMERS);
    fire_runloop_observers(rl, K_CF_RUN_LOOP_BEFORE_SOURCES);
    pump_runloop_inner(rl)
}

static MAIN_THREAD_DRAIN_HOOK: OnceLock<fn() -> usize> = OnceLock::new();

pub fn register_main_thread_drain_hook(hook: fn() -> usize) {
    let _ = MAIN_THREAD_DRAIN_HOOK.set(hook);
}

pub fn wake_main_runloop() {
    cf_run_loop_wake_up(cf_run_loop_get_main());
}

/// Fire signaled `CFRunLoopSource`s, due `CFRunLoopTimer`s, and ready `CFSocket`s owned by `rl` without firing observers.
fn pump_runloop_inner(rl: usize) -> usize {
    let mut fired = 0usize;

    if rl == cf_run_loop_get_main() as usize {
        if let Some(hook) = MAIN_THREAD_DRAIN_HOOK.get() {
            fired += hook();
        }
        fired += crate::dispatch::drain_main_queue();
    }

    let mut src_snapshot: Vec<(usize, isize)> = {
        let guard = RUNLOOP_SOURCES.lock().unwrap();
        let mut out = Vec::new();
        for &ptr in guard.iter() {
            if let Some(obj) = unsafe { as_cf_obj(ptr as *const c_void) } {
                if let CfPayload::RunLoopSource {
                    perform,
                    order,
                    ref owner_rl,
                    ref valid,
                    ..
                } = obj.payload
                {
                    if valid.load(Ordering::Acquire)
                        && perform != 0
                        && owner_rl.load(Ordering::Acquire) == rl
                    {
                        cf_retain(ptr as *mut c_void);
                        out.push((ptr, order));
                    }
                }
            }
        }
        out
    };
    src_snapshot.sort_by_key(|&(_, order)| order);
    for (ptr, _) in src_snapshot {
        if let Some(obj) = unsafe { as_cf_obj(ptr as *const c_void) } {
            if let CfPayload::RunLoopSource {
                info,
                perform,
                ref owner_rl,
                ref signaled,
                ref valid,
                ..
            } = obj.payload
            {
                if valid.load(Ordering::Acquire)
                    && perform != 0
                    && owner_rl.load(Ordering::Acquire) == rl
                    && signaled.swap(false, Ordering::AcqRel)
                {
                    let f: extern "C" fn(*mut c_void) = unsafe { core::mem::transmute(perform) };
                    f(info as *mut c_void);
                    fired += 1;
                }
            }
        }
        cf_release(ptr as *mut c_void);
    }

    let timer_snapshot: Vec<usize> = RUNLOOP_TIMERS.lock().unwrap().clone();
    let now = cf_absolute_time_get_current();
    for ptr in timer_snapshot {
        if let Some(obj) = unsafe { as_cf_obj(ptr as *const c_void) } {
            if let CfPayload::RunLoopTimer {
                info,
                callout,
                ref next_fire,
                interval,
                ref owner_rl,
                ref valid,
            } = obj.payload
            {
                if valid.load(Ordering::Acquire)
                    && callout != 0
                    && owner_rl.load(Ordering::Acquire) == rl
                {
                    let due = {
                        let mut nf = next_fire.lock().unwrap();
                        if now >= *nf {
                            *nf = if interval > 0.0 {
                                now + interval
                            } else {
                                f64::INFINITY
                            };
                            true
                        } else {
                            false
                        }
                    };
                    if due {
                        let f: extern "C" fn(*mut c_void, *mut c_void) =
                            unsafe { core::mem::transmute(callout) };
                        f(ptr as *mut c_void, info as *mut c_void);
                        fired += 1;
                    }
                }
            }
        }
    }

    {
        const POLLIN: i16 = 0x0001;
        const POLLOUT: i16 = 0x0004;
        const POLLERR: i16 = 0x0008;
        const POLLHUP: i16 = 0x0010;
        let (active, mut pollfds): (Vec<usize>, Vec<LinuxPollFd>) = {
            let guard = RUNLOOP_SOCKETS.lock().unwrap();
            let mut active = Vec::new();
            let mut pollfds = Vec::new();
            for &ptr in guard.iter() {
                if let Some(obj) = unsafe { as_cf_obj(ptr as *const c_void) } {
                    if let CfPayload::Socket {
                        fd,
                        ref cb_types,
                        callout,
                        ref owner_rl,
                        ref valid,
                        ..
                    } = obj.payload
                    {
                        if fd >= 0
                            && valid.load(Ordering::Acquire)
                            && callout != 0
                            && owner_rl.load(Ordering::Acquire) == rl
                        {
                            let mask = cb_types.load(Ordering::Acquire);
                            let mut ev: i16 = 0;
                            if (mask & 1) != 0 {
                                ev |= POLLIN;
                            }
                            if (mask & 8) != 0 {
                                ev |= POLLOUT;
                            }
                            if ev != 0 {
                                cf_retain(ptr as *mut c_void);
                                active.push(ptr);
                                pollfds.push(LinuxPollFd {
                                    fd,
                                    events: ev,
                                    revents: 0,
                                });
                            }
                        }
                    }
                }
            }
            (active, pollfds)
        };
        if !pollfds.is_empty() {
            let ready =
                unsafe { poll(pollfds.as_mut_ptr() as *mut c_void, pollfds.len() as c_ulong, 0) };
            if ready > 0 {
                for (idx, pfd) in pollfds.iter().enumerate() {
                    if pfd.revents == 0 {
                        continue;
                    }
                    let sock_ptr = active[idx] as *mut c_void;
                    let (callout, info, valid_and_ready) =
                        if let Some(obj) = unsafe { as_cf_obj(sock_ptr) } {
                            if let CfPayload::Socket {
                                callout,
                                info,
                                ref owner_rl,
                                ref valid,
                                ..
                            } = obj.payload
                            {
                                (
                                    callout,
                                    info,
                                    valid.load(Ordering::Acquire)
                                        && owner_rl.load(Ordering::Acquire) == rl
                                        && callout != 0,
                                )
                            } else {
                                (0, 0, false)
                            }
                        } else {
                            (0, 0, false)
                        };
                    if !valid_and_ready {
                        continue;
                    }
                    let f: extern "C" fn(
                        *mut c_void,
                        usize,
                        *const c_void,
                        *const c_void,
                        *mut c_void,
                    ) = unsafe { core::mem::transmute(callout) };

                    let do_read = if let Some(obj) = unsafe { as_cf_obj(sock_ptr) } {
                        if let CfPayload::Socket {
                            ref cb_types,
                            ref flags,
                            ref owner_rl,
                            ref valid,
                            ..
                        } = obj.payload
                        {
                            if valid.load(Ordering::Acquire)
                                && owner_rl.load(Ordering::Acquire) == rl
                                && (pfd.revents & (POLLIN | POLLHUP | POLLERR)) != 0
                                && (cb_types.load(Ordering::Acquire) & 1) != 0
                            {
                                if (flags.load(Ordering::Acquire) & 1) == 0 {
                                    cb_types.fetch_and(!1, Ordering::AcqRel);
                                }
                                true
                            } else {
                                false
                            }
                        } else {
                            false
                        }
                    } else {
                        false
                    };
                    if do_read {
                        f(
                            sock_ptr,
                            1, // kCFSocketReadCallBack
                            core::ptr::null(),
                            core::ptr::null(),
                            info as *mut c_void,
                        );
                        fired += 1;
                    }

                    let do_write = if let Some(obj) = unsafe { as_cf_obj(sock_ptr) } {
                        if let CfPayload::Socket {
                            ref cb_types,
                            ref flags,
                            ref owner_rl,
                            ref valid,
                            ..
                        } = obj.payload
                        {
                            if valid.load(Ordering::Acquire)
                                && owner_rl.load(Ordering::Acquire) == rl
                                && (pfd.revents & (POLLOUT | POLLHUP | POLLERR)) != 0
                                && (cb_types.load(Ordering::Acquire) & 8) != 0
                            {
                                if (flags.load(Ordering::Acquire) & 8) == 0 {
                                    cb_types.fetch_and(!8, Ordering::AcqRel);
                                }
                                true
                            } else {
                                false
                            }
                        } else {
                            false
                        }
                    } else {
                        false
                    };
                    if do_write {
                        f(
                            sock_ptr,
                            8, // kCFSocketWriteCallBack
                            core::ptr::null(),
                            core::ptr::null(),
                            info as *mut c_void,
                        );
                        fired += 1;
                    }
                }
            }
        }
        for ptr in active {
            cf_release(ptr as *mut c_void);
        }
    }

    fired
}

pub fn pump_main_runloop() -> usize {
    pump_runloop_for(cf_run_loop_get_main() as usize)
}

pub(crate) fn wait_main_runloop(timeout_secs: f64) {
    let main_rl = cf_run_loop_get_main() as usize;
    let state = get_runloop_state(main_rl);
    let clamped = if timeout_secs.is_nan() {
        0.0
    } else {
        timeout_secs.clamp(0.0, 0.020)
    };
    let wait_dur = Duration::from_secs_f64(clamped).min(next_timer_wait_for(main_rl));
    if wait_dur.is_zero() || state.stop_requested.load(Ordering::Acquire) {
        return;
    }

    let skip_wait = {
        let mut g = state.wake_flag.lock().unwrap();
        if *g {
            *g = false;
            true
        } else {
            !state.pending_blocks.lock().unwrap().is_empty()
        }
    };
    if skip_wait {
        return;
    }

    fire_runloop_observers(main_rl, K_CF_RUN_LOOP_BEFORE_WAITING);
    if state.stop_requested.load(Ordering::Acquire) {
        return;
    }
    {
        let mut g = state.wake_flag.lock().unwrap();
        if *g {
            *g = false;
        } else if state.stop_requested.load(Ordering::Acquire) {
            return;
        } else if !state.pending_blocks.lock().unwrap().is_empty() {
            // Drain pending blocks immediately without sleeping.
        } else {
            let (mut ng, _) = state.wake_cv.wait_timeout(g, wait_dur).unwrap();
            *ng = false;
        }
    }
    fire_runloop_observers(main_rl, K_CF_RUN_LOOP_AFTER_WAITING);
}

struct RunLoopState {
    stop_requested: AtomicBool,
    wake_flag: Mutex<bool>,
    wake_cv: Condvar,
    pending_blocks: Mutex<Vec<usize>>,
}

static RUNLOOP_STATES: Mutex<Option<HashMap<usize, Arc<RunLoopState>>>> = Mutex::new(None);

fn get_runloop_state(rl: usize) -> Arc<RunLoopState> {
    let mut guard = RUNLOOP_STATES.lock().unwrap();
    let map = guard.get_or_insert_with(HashMap::new);
    Arc::clone(map.entry(rl).or_insert_with(|| {
        Arc::new(RunLoopState {
            stop_requested: AtomicBool::new(false),
            wake_flag: Mutex::new(false),
            wake_cv: Condvar::new(),
            pending_blocks: Mutex::new(Vec::new()),
        })
    }))
}

fn remove_runloop_state(rl: usize) {
    let removed = {
        let mut guard = RUNLOOP_STATES.lock().unwrap();
        guard.as_mut().and_then(|map| map.remove(&rl))
    };
    if let Some(state) = removed {
        let blocks = core::mem::take(&mut *state.pending_blocks.lock().unwrap());
        for blk_ptr in blocks {
            if blk_ptr != 0 {
                crate::dispatch::block_release(blk_ptr as *mut c_void);
            }
        }
    }
}

fn invoke_and_release_cf_block(blk_ptr: usize) {
    #[repr(C)]
    struct CfBlockLiteral {
        isa: *const c_void,
        flags: i32,
        reserved: i32,
        invoke: extern "C" fn(*mut c_void),
    }
    if blk_ptr == 0 {
        return;
    }
    let b = unsafe { &*(blk_ptr as *const CfBlockLiteral) };
    (b.invoke)(blk_ptr as *mut c_void);
    crate::dispatch::block_release(blk_ptr as *mut c_void);
}

fn drain_pending_blocks(state: &RunLoopState) -> usize {
    let blocks: Vec<usize> = {
        let mut pb = state.pending_blocks.lock().unwrap();
        if pb.is_empty() {
            return 0;
        }
        core::mem::take(&mut *pb)
    };
    let count = blocks.len();
    for blk_ptr in blocks {
        invoke_and_release_cf_block(blk_ptr);
    }
    count
}

fn next_timer_wait_for(rl: usize) -> Duration {
    let timer_snapshot: Vec<usize> = RUNLOOP_TIMERS.lock().unwrap().clone();
    if timer_snapshot.is_empty() {
        return Duration::from_millis(16);
    }
    let now = cf_absolute_time_get_current();
    let mut min_delta = 0.016_f64;
    for ptr in timer_snapshot {
        if let Some(obj) = unsafe { as_cf_obj(ptr as *const c_void) } {
            if let CfPayload::RunLoopTimer {
                ref next_fire,
                ref owner_rl,
                ref valid,
                ..
            } = obj.payload
            {
                if valid.load(Ordering::Acquire) && owner_rl.load(Ordering::Acquire) == rl {
                    let nf = *next_fire.lock().unwrap();
                    if nf.is_finite() {
                        let delta = (nf - now).max(0.0);
                        if delta < min_delta {
                            min_delta = delta;
                        }
                    }
                }
            }
        }
    }
    Duration::from_secs_f64(min_delta.clamp(0.0, 0.016))
}

pub extern "C" fn cf_run_loop_stop(rl: *mut c_void) {
    if rl.is_null() {
        return;
    }
    let state = get_runloop_state(rl as usize);
    state.stop_requested.store(true, Ordering::Release);
    let mut g = state.wake_flag.lock().unwrap();
    *g = true;
    state.wake_cv.notify_all();
}

pub extern "C" fn cf_run_loop_wake_up(rl: *mut c_void) {
    if rl.is_null() {
        return;
    }
    let state = get_runloop_state(rl as usize);
    let mut g = state.wake_flag.lock().unwrap();
    *g = true;
    state.wake_cv.notify_all();
}

pub extern "C" fn cf_run_loop_perform_block(
    rl: *mut c_void,
    _mode: *const c_void,
    block: *mut c_void,
) {
    if rl.is_null() || block.is_null() {
        return;
    }
    let copied = crate::dispatch::block_copy(block);
    if copied.is_null() {
        return;
    }
    let state = get_runloop_state(rl as usize);
    state.pending_blocks.lock().unwrap().push(copied as usize);
    cf_run_loop_wake_up(rl);
}

pub extern "C" fn cf_run_loop_run_in_mode_abi(
    _mode: *const c_void,
    seconds: f64,
    return_after_source_handled: u8,
) -> c_int {
    const K_CF_RUN_LOOP_RUN_STOPPED: c_int = 2;
    const K_CF_RUN_LOOP_RUN_TIMED_OUT: c_int = 3;
    const K_CF_RUN_LOOP_RUN_HANDLED_SOURCE: c_int = 4;

    let cur_rl = cf_run_loop_get_current() as usize;
    let is_main = cur_rl == cf_run_loop_get_main() as usize;
    let state = get_runloop_state(cur_rl);
    state.stop_requested.store(false, Ordering::Release);

    let dur = if seconds.is_nan() || seconds <= 0.0 {
        Duration::ZERO
    } else {
        Duration::from_secs_f64(seconds.min(86_400.0 * 365.0))
    };
    let deadline = Instant::now()
        .checked_add(dur)
        .unwrap_or_else(Instant::now);

    struct RunLoopExitGuard {
        rl: usize,
    }
    impl Drop for RunLoopExitGuard {
        fn drop(&mut self) {
            fire_runloop_observers(self.rl, K_CF_RUN_LOOP_EXIT);
        }
    }

    fire_runloop_observers(cur_rl, K_CF_RUN_LOOP_ENTRY);
    let _exit_guard = RunLoopExitGuard { rl: cur_rl };
    if state.stop_requested.load(Ordering::Acquire) {
        return K_CF_RUN_LOOP_RUN_STOPPED;
    }

    loop {
        fire_runloop_observers(cur_rl, K_CF_RUN_LOOP_BEFORE_TIMERS);
        fire_runloop_observers(cur_rl, K_CF_RUN_LOOP_BEFORE_SOURCES);

        let blocks_ran = drain_pending_blocks(&state);
        let xcnt = if is_main {
            crate::objc::pump_x11_events()
        } else {
            0
        };
        let fired = pump_runloop_inner(cur_rl);
        if is_main {
            crate::objc::flush_dirty_layers();
        }

        if state.stop_requested.load(Ordering::Acquire) {
            return K_CF_RUN_LOOP_RUN_STOPPED;
        }
        if return_after_source_handled != 0 && (fired > 0 || xcnt > 0 || blocks_ran > 0) {
            return K_CF_RUN_LOOP_RUN_HANDLED_SOURCE;
        }
        let now = Instant::now();
        if now >= deadline {
            return K_CF_RUN_LOOP_RUN_TIMED_OUT;
        }

        let remaining = deadline.saturating_duration_since(now);
        let next_timer_delta = next_timer_wait_for(cur_rl);
        let wait_dur = remaining
            .min(next_timer_delta)
            .min(Duration::from_millis(16));

        let skip_wait = {
            let mut g = state.wake_flag.lock().unwrap();
            if *g {
                *g = false;
                true
            } else {
                !state.pending_blocks.lock().unwrap().is_empty()
            }
        };

        if !skip_wait && !wait_dur.is_zero() {
            fire_runloop_observers(cur_rl, K_CF_RUN_LOOP_BEFORE_WAITING);
            if state.stop_requested.load(Ordering::Acquire) {
                return K_CF_RUN_LOOP_RUN_STOPPED;
            }
            {
                let mut g = state.wake_flag.lock().unwrap();
                if *g {
                    *g = false;
                } else if state.stop_requested.load(Ordering::Acquire) {
                    return K_CF_RUN_LOOP_RUN_STOPPED;
                } else if !state.pending_blocks.lock().unwrap().is_empty() {
                    // Drain pending blocks immediately without sleeping.
                } else {
                    let (mut ng, _) = state.wake_cv.wait_timeout(g, wait_dur).unwrap();
                    *ng = false;
                }
            }
            fire_runloop_observers(cur_rl, K_CF_RUN_LOOP_AFTER_WAITING);
        }

        if state.stop_requested.load(Ordering::Acquire) {
            return K_CF_RUN_LOOP_RUN_STOPPED;
        }
    }
}

pub extern "C" fn cf_run_loop_run() {
    loop {
        let res = cf_run_loop_run_in_mode_abi(core::ptr::null(), 1e10, 0);
        if res == 1 || res == 2 {
            break;
        }
    }
}

pub extern "C" fn cf_run_loop_run_in_mode() -> c_int {
    let cur_rl = cf_run_loop_get_current() as usize;
    let is_main = cur_rl == cf_run_loop_get_main() as usize;
    let state = get_runloop_state(cur_rl);
    let blocks_ran = drain_pending_blocks(&state);
    let xcnt = if is_main {
        crate::objc::pump_x11_events()
    } else {
        0
    };
    let fired = pump_runloop_for(cur_rl);
    if is_main {
        crate::objc::flush_dirty_layers();
    }
    if xcnt == 0 && fired == 0 && blocks_ran == 0 {
        std::thread::sleep(std::time::Duration::from_millis(8));
    }
    2 // kCFRunLoopRunStopped
}

pub extern "C" fn cf_socket_create_with_native(
    _alloc: *const c_void,
    sock: c_int,
    cb_types: usize,
    cb: *const c_void,
    ctx: *const CfSocketContext,
) -> *mut c_void {
    if sock < 0 {
        return core::ptr::null_mut();
    }
    let info = if !ctx.is_null() {
        let c = unsafe { &*ctx };
        if c.version == 0 { c.info as usize } else { 0 }
    } else {
        0
    };
    let ptr = alloc_cf(
        CfKind::RunLoop,
        CfPayload::Socket {
            fd: sock,
            cb_types: AtomicUsize::new(cb_types),
            flags: AtomicUsize::new(0x87), // Auto-reenable Read|Accept|Data + CloseOnInvalidate
            callout: cb as usize,
            info,
            owner_rl: AtomicUsize::new(0),
            valid: AtomicBool::new(true),
        },
    );
    RUNLOOP_SOCKETS.lock().unwrap().push(ptr as usize);
    ptr
}

pub extern "C" fn cf_socket_create_run_loop_source(
    _alloc: *const c_void,
    s: *const c_void,
    _order: isize,
) -> *mut c_void {
    if s.is_null() {
        return core::ptr::null_mut();
    }
    alloc_cf(
        CfKind::RunLoop,
        CfPayload::SocketSource { socket: s as usize },
    )
}

pub extern "C" fn cf_socket_get_native(s: *const c_void) -> c_int {
    if let Some(obj) = unsafe { as_cf_obj(s) } {
        if let CfPayload::Socket { fd, .. } = obj.payload {
            return fd;
        }
        if let CfPayload::NumberI64(fd) = obj.payload {
            return fd as c_int;
        }
    }
    -1
}

pub extern "C" fn cf_socket_enable_callbacks(s: *mut c_void, cb_types: usize) {
    let mut wake_rl = 0usize;
    if let Some(obj) = unsafe { as_cf_obj(s) } {
        if let CfPayload::Socket {
            cb_types: ref cur,
            ref owner_rl,
            ..
        } = obj.payload
        {
            cur.fetch_or(cb_types, Ordering::AcqRel);
            wake_rl = owner_rl.load(Ordering::Acquire);
        }
    }
    if wake_rl != 0 {
        cf_run_loop_wake_up(wake_rl as *mut c_void);
    }
}

pub extern "C" fn cf_socket_disable_callbacks(s: *mut c_void, cb_types: usize) {
    if let Some(obj) = unsafe { as_cf_obj(s) } {
        if let CfPayload::Socket {
            cb_types: ref cur, ..
        } = obj.payload
        {
            cur.fetch_and(!cb_types, Ordering::AcqRel);
        }
    }
}

pub extern "C" fn cf_socket_get_socket_flags(s: *const c_void) -> usize {
    if let Some(obj) = unsafe { as_cf_obj(s) } {
        if let CfPayload::Socket { ref flags, .. } = obj.payload {
            return flags.load(Ordering::Acquire);
        }
    }
    0
}

pub extern "C" fn cf_socket_set_socket_flags(s: *mut c_void, new_flags: usize) {
    if let Some(obj) = unsafe { as_cf_obj(s) } {
        if let CfPayload::Socket { ref flags, .. } = obj.payload {
            flags.store(new_flags, Ordering::Release);
        }
    }
}

pub extern "C" fn cf_socket_invalidate(s: *mut c_void) {
    if let Some(obj) = unsafe { as_cf_obj(s) } {
        if let CfPayload::Socket { ref valid, .. } = obj.payload {
            valid.store(false, Ordering::Release);
        }
    }
    RUNLOOP_SOCKETS
        .lock()
        .unwrap()
        .retain(|&ptr| ptr != s as usize);
}

pub extern "C" fn cf_socket_is_valid(s: *const c_void) -> u8 {
    if let Some(obj) = unsafe { as_cf_obj(s) } {
        if let CfPayload::Socket { ref valid, .. } = obj.payload {
            return if valid.load(Ordering::Acquire) { 1 } else { 0 };
        }
    }
    0
}

pub extern "C" fn cf_timer_get_interval() -> f64 {
    0.016
}

pub extern "C" fn cf_url_create_with_file_system_path(
    _alloc: *const c_void,
    file_path: *const c_void,
    _path_style: isize,
    _is_dir: u8,
) -> *mut c_void {
    let p = read_cf_string(file_path).unwrap_or_default();
    alloc_cf(CfKind::Url, CfPayload::Url(p))
}

static CF_PREFS: Mutex<Option<HashMap<String, HashMap<String, usize>>>> = Mutex::new(None);
static CF_PREFS_LOADED: Mutex<Option<HashSet<String>>> = Mutex::new(None);

fn sanitize_pref_domain(raw: &str) -> String {
    let clean: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if clean.is_empty() {
        "default".to_string()
    } else {
        clean
    }
}

fn normalize_pref_app_id(app_id: *const c_void) -> String {
    let raw = read_cf_string(app_id);
    match raw.as_deref() {
        None | Some("") | Some("kCFPreferencesCurrentApplication") | Some("kCFPreferencesAnyApplication") => {
            let exe = crate::get_executable_path();
            let base = std::path::Path::new(&exe)
                .file_name()
                .and_then(|s| s.to_str())
                .filter(|s| !s.is_empty())
                .unwrap_or("default");
            sanitize_pref_domain(base)
        }
        Some(s) => sanitize_pref_domain(s),
    }
}

fn pref_plist_path(domain: &str) -> std::path::PathBuf {
    let dir = if darwin_sys::vfs::get_prefix_macos_root().is_some() {
        darwin_sys::vfs::translate_path_str("/Users/user/Library/Preferences")
    } else {
        "/tmp/macrun_macos/Users/user/Library/Preferences".to_string()
    };
    std::path::Path::new(&dir).join(format!("{domain}.plist"))
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

fn xml_unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

fn base64_encode(data: &[u8]) -> String {
    const TBL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as usize;
        let b1 = if chunk.len() > 1 { chunk[1] as usize } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as usize } else { 0 };
        out.push(TBL[b0 >> 2] as char);
        out.push(TBL[((b0 & 3) << 4) | (b1 >> 4)] as char);
        out.push(if chunk.len() > 1 { TBL[((b1 & 0xf) << 2) | (b2 >> 6)] as char } else { '=' });
        out.push(if chunk.len() > 2 { TBL[b2 & 0x3f] as char } else { '=' });
    }
    out
}

fn base64_decode(s: &str) -> Vec<u8> {
    let mut vals = Vec::with_capacity(s.len());
    for b in s.bytes() {
        let v = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => continue,
        };
        vals.push(v);
    }
    let mut out = Vec::with_capacity(vals.len() * 3 / 4);
    for c in vals.chunks(4) {
        if c.len() >= 2 {
            out.push((c[0] << 2) | (c[1] >> 4));
        }
        if c.len() >= 3 {
            out.push((c[1] << 4) | (c[2] >> 2));
        }
        if c.len() >= 4 {
            out.push((c[2] << 6) | c[3]);
        }
    }
    out
}

fn write_plist_value(ptr: *const c_void, indent: usize, out: &mut String) {
    let pad = " ".repeat(indent);
    if let Some(s) = read_cf_string(ptr) {
        out.push_str(&format!("{pad}<string>{}</string>\n", xml_escape(&s)));
        return;
    }
    if let Some(obj) = unsafe { as_cf_obj(ptr) } {
        match obj.payload {
            CfPayload::Boolean(true) => out.push_str(&format!("{pad}<true/>\n")),
            CfPayload::Boolean(false) => out.push_str(&format!("{pad}<false/>\n")),
            CfPayload::NumberI64(n) => out.push_str(&format!("{pad}<integer>{n}</integer>\n")),
            CfPayload::NumberF64(x) => out.push_str(&format!("{pad}<real>{x}</real>\n")),
            CfPayload::Data(ref bytes) => {
                out.push_str(&format!("{pad}<data>{}</data>\n", base64_encode(bytes)));
            }
            CfPayload::Array(ref items) => {
                if items.is_empty() {
                    out.push_str(&format!("{pad}<array/>\n"));
                } else {
                    out.push_str(&format!("{pad}<array>\n"));
                    for &item in items {
                        write_plist_value(item as *const c_void, indent + 2, out);
                    }
                    out.push_str(&format!("{pad}</array>\n"));
                }
            }
            CfPayload::Dictionary(ref map) => {
                let mut pairs: Vec<(String, usize)> = map
                    .iter()
                    .filter_map(|(&k, &v)| {
                        read_cf_string(k as *const c_void).map(|ks| (ks, v))
                    })
                    .collect();
                pairs.sort_by(|a, b| a.0.cmp(&b.0));
                if pairs.is_empty() {
                    out.push_str(&format!("{pad}<dict/>\n"));
                } else {
                    out.push_str(&format!("{pad}<dict>\n"));
                    let ip = " ".repeat(indent + 2);
                    for (k, v) in pairs {
                        out.push_str(&format!("{ip}<key>{}</key>\n", xml_escape(&k)));
                        write_plist_value(v as *const c_void, indent + 2, out);
                    }
                    out.push_str(&format!("{pad}</dict>\n"));
                }
            }
            _ => out.push_str(&format!("{pad}<string></string>\n")),
        }
    } else {
        out.push_str(&format!("{pad}<string></string>\n"));
    }
}

fn serialize_prefs_plist(map: &HashMap<String, usize>) -> String {
    let mut out = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n\
         <dict>\n",
    );
    let mut keys: Vec<&String> = map.keys().collect();
    keys.sort();
    for k in keys {
        if let Some(&v) = map.get(k) {
            out.push_str(&format!("  <key>{}</key>\n", xml_escape(k)));
            write_plist_value(v as *const c_void, 2, &mut out);
        }
    }
    out.push_str("</dict>\n</plist>\n");
    out
}

fn parse_plist_tag_text<'a>(src: &'a str, close_tag: &str) -> Option<(&'a str, &'a str)> {
    let end = src.find(close_tag)?;
    Some((&src[..end], &src[end + close_tag.len()..]))
}

fn parse_plist_value(mut s: &str, depth: usize) -> Option<(*mut c_void, &str)> {
    if depth > 32 {
        return None;
    }
    loop {
        s = s.trim_start();
        if let Some(after) = s.strip_prefix("<!--") {
            let end = after.find("-->")?;
            s = &after[end + 3..];
            continue;
        }
        break;
    }
    if let Some(rest) = s.strip_prefix("<true/>") {
        return Some((K_CF_BOOLEAN_TRUE.0 as *mut c_void, rest));
    }
    if let Some(rest) = s.strip_prefix("<false/>") {
        return Some((K_CF_BOOLEAN_FALSE.0 as *mut c_void, rest));
    }
    if let Some(rest) = s.strip_prefix("<string/>") {
        return Some((create_cf_string_from_str(""), rest));
    }
    if let Some(rest) = s.strip_prefix("<string>") {
        let (body, after) = parse_plist_tag_text(rest, "</string>")?;
        return Some((create_cf_string_from_str(&xml_unescape(body)), after));
    }
    if let Some(rest) = s.strip_prefix("<integer>") {
        let (body, after) = parse_plist_tag_text(rest, "</integer>")?;
        let val = body.trim().parse::<i64>().unwrap_or(0);
        return Some((
            cf_number_create(core::ptr::null(), 4, (&raw const val) as *const c_void),
            after,
        ));
    }
    if let Some(rest) = s.strip_prefix("<real>") {
        let (body, after) = parse_plist_tag_text(rest, "</real>")?;
        let val = body.trim().parse::<f64>().unwrap_or(0.0);
        return Some((
            cf_number_create(core::ptr::null(), 6, (&raw const val) as *const c_void),
            after,
        ));
    }
    if let Some(rest) = s.strip_prefix("<data/>") {
        return Some((cf_data_create(core::ptr::null(), core::ptr::null(), 0), rest));
    }
    if let Some(rest) = s.strip_prefix("<data>") {
        let (body, after) = parse_plist_tag_text(rest, "</data>")?;
        let bytes = base64_decode(body);
        return Some((
            cf_data_create(core::ptr::null(), bytes.as_ptr(), bytes.len() as isize),
            after,
        ));
    }
    if let Some(rest) = s.strip_prefix("<array/>") {
        return Some((
            cf_array_create(core::ptr::null(), core::ptr::null(), 0, core::ptr::null()),
            rest,
        ));
    }
    if let Some(mut rest) = s.strip_prefix("<array>") {
        let arr = cf_array_create_mutable(core::ptr::null(), 0, core::ptr::null());
        loop {
            rest = rest.trim_start();
            if let Some(after) = rest.strip_prefix("</array>") {
                return Some((arr, after));
            }
            let (item, after) = parse_plist_value(rest, depth + 1)?;
            cf_array_append_value(arr, item);
            rest = after;
        }
    }
    if let Some(rest) = s.strip_prefix("<dict/>") {
        return Some((
            cf_dictionary_create_mutable(core::ptr::null(), 0, core::ptr::null(), core::ptr::null()),
            rest,
        ));
    }
    if let Some(mut rest) = s.strip_prefix("<dict>") {
        let dict = cf_dictionary_create_mutable(
            core::ptr::null(),
            0,
            core::ptr::null(),
            core::ptr::null(),
        );
        loop {
            rest = rest.trim_start();
            if let Some(after) = rest.strip_prefix("</dict>") {
                return Some((dict, after));
            }
            let after_key_open = rest.strip_prefix("<key>")?;
            let (kbody, after_k) = parse_plist_tag_text(after_key_open, "</key>")?;
            let (val, after_v) = parse_plist_value(after_k, depth + 1)?;
            let cf_k = create_cf_string_from_str(&xml_unescape(kbody));
            cf_dictionary_set_value(dict, cf_k, val);
            rest = after_v;
        }
    }
    None
}

fn parse_prefs_plist(xml: &str) -> HashMap<String, usize> {
    let mut out = HashMap::new();
    let Some(plist_pos) = xml.find("<plist") else {
        return out;
    };
    let Some(gt) = xml[plist_pos..].find('>') else {
        return out;
    };
    let rest = xml[plist_pos + gt + 1..].trim_start();
    if let Some(after) = rest.strip_prefix("<dict/>") {
        let _ = after;
        return out;
    }
    let Some(mut cur) = rest.strip_prefix("<dict>") else {
        return out;
    };
    loop {
        cur = cur.trim_start();
        if cur.starts_with("</dict>") || cur.is_empty() {
            break;
        }
        let Some(after_ko) = cur.strip_prefix("<key>") else {
            break;
        };
        let Some((kbody, after_k)) = parse_plist_tag_text(after_ko, "</key>") else {
            break;
        };
        let Some((val, after_v)) = parse_plist_value(after_k, 0) else {
            break;
        };
        out.insert(xml_unescape(kbody), val as usize);
        cur = after_v;
    }
    out
}

fn ensure_pref_domain_loaded_locked(
    domain: &str,
    prefs: &mut HashMap<String, HashMap<String, usize>>,
) {
    let should_load = {
        let mut loaded = CF_PREFS_LOADED.lock().unwrap();
        loaded
            .get_or_insert_with(HashSet::new)
            .insert(domain.to_string())
    };
    if !should_load {
        return;
    }
    let path = pref_plist_path(domain);
    if let Ok(xml) = std::fs::read_to_string(path) {
        let parsed = parse_prefs_plist(&xml);
        if !parsed.is_empty() {
            let dom = prefs.entry(domain.to_string()).or_default();
            for (k, v) in parsed {
                dom.entry(k).or_insert(v);
            }
        }
    }
}

pub extern "C" fn cf_preferences_set_value(
    key: *const c_void,
    value: *const c_void,
    app_id: *const c_void,
    _user: *const c_void,
    _host: *const c_void,
) {
    let Some(kstr) = read_cf_string(key) else {
        return;
    };
    let domain = normalize_pref_app_id(app_id);
    let mut guard = CF_PREFS.lock().unwrap();
    let prefs = guard.get_or_insert_with(HashMap::new);
    ensure_pref_domain_loaded_locked(&domain, prefs);
    let dom = prefs.entry(domain).or_default();
    if value.is_null() {
        dom.remove(&kstr);
    } else {
        cf_retain(value as *mut c_void);
        dom.insert(kstr, value as usize);
    }
}

pub extern "C" fn cf_preferences_set_multiple(
    keys_to_set: *const c_void,
    keys_to_remove: *const c_void,
    app_id: *const c_void,
    _user: *const c_void,
    _host: *const c_void,
) {
    let domain = normalize_pref_app_id(app_id);
    let mut guard = CF_PREFS.lock().unwrap();
    let prefs = guard.get_or_insert_with(HashMap::new);
    ensure_pref_domain_loaded_locked(&domain, prefs);
    let dom = prefs.entry(domain).or_default();

    if !keys_to_set.is_null() {
        if let Some(obj) = unsafe { as_cf_obj(keys_to_set) } {
            if let CfPayload::Dictionary(ref map) = obj.payload {
                for (&k, &v) in map {
                    if let Some(kstr) = read_cf_string(k as *const c_void) {
                        if v == 0 {
                            dom.remove(&kstr);
                        } else {
                            cf_retain(v as *mut c_void);
                            dom.insert(kstr, v);
                        }
                    }
                }
            }
        }
    }
    if !keys_to_remove.is_null() {
        if let Some(obj) = unsafe { as_cf_obj(keys_to_remove) } {
            if let CfPayload::Array(ref arr) = obj.payload {
                for &k in arr {
                    if let Some(kstr) = read_cf_string(k as *const c_void) {
                        dom.remove(&kstr);
                    }
                }
            }
        }
    }
}

static REGISTERED_DEFAULTS: Mutex<Option<HashMap<String, usize>>> = Mutex::new(None);

/// `-[NSUserDefaults registerDefaults:]` — stores fallback values in the registration domain
/// without overwriting persisted user preferences.
pub fn register_user_defaults(dict: *const c_void) {
    if dict.is_null() {
        return;
    }
    let count = cf_dictionary_get_count(dict);
    if count <= 0 || count > 4096 {
        return;
    }
    let n = count as usize;
    let mut keys = vec![core::ptr::null::<c_void>(); n];
    let mut vals = vec![core::ptr::null::<c_void>(); n];
    cf_dictionary_get_keys_and_values(dict, keys.as_mut_ptr(), vals.as_mut_ptr());
    let mut guard = REGISTERED_DEFAULTS.lock().unwrap();
    let map = guard.get_or_insert_with(HashMap::new);
    for i in 0..n {
        if let Some(kstr) = read_cf_string(keys[i]) {
            let v = vals[i];
            if !v.is_null() {
                cf_retain(v as *mut c_void);
                map.insert(kstr, v as usize);
            }
        }
    }
}

pub extern "C" fn cf_preferences_copy_value(
    key: *const c_void,
    app_id: *const c_void,
    _user: *const c_void,
    _host: *const c_void,
) -> *mut c_void {
    let Some(kstr) = read_cf_string(key) else {
        return core::ptr::null_mut();
    };
    let domain = normalize_pref_app_id(app_id);
    {
        let mut guard = CF_PREFS.lock().unwrap();
        let prefs = guard.get_or_insert_with(HashMap::new);
        ensure_pref_domain_loaded_locked(&domain, prefs);
        if let Some(val) = prefs.get(&domain).and_then(|dom| dom.get(&kstr).copied()) {
            return cf_retain(val as *mut c_void);
        }
    }
    if let Some(val) = REGISTERED_DEFAULTS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|reg| reg.get(&kstr).copied())
    {
        return cf_retain(val as *mut c_void);
    }
    core::ptr::null_mut()
}

pub extern "C" fn cf_preferences_copy_app_value(
    key: *const c_void,
    app_id: *const c_void,
) -> *mut c_void {
    cf_preferences_copy_value(key, app_id, core::ptr::null(), core::ptr::null())
}

pub extern "C" fn cf_preferences_copy_key_list(
    app_id: *const c_void,
    _user: *const c_void,
    _host: *const c_void,
) -> *mut c_void {
    let domain = normalize_pref_app_id(app_id);
    let mut guard = CF_PREFS.lock().unwrap();
    let prefs = guard.get_or_insert_with(HashMap::new);
    ensure_pref_domain_loaded_locked(&domain, prefs);
    let keys: Vec<usize> = prefs
        .get(&domain)
        .map(|dom| {
            let mut ks: Vec<&String> = dom.keys().collect();
            ks.sort();
            ks.into_iter()
                .map(|k| create_cf_string_from_str(k) as usize)
                .collect()
        })
        .unwrap_or_default();
    alloc_cf(CfKind::Array, CfPayload::Array(keys))
}

pub extern "C" fn cf_preferences_synchronize(
    app_id: *const c_void,
    _user: *const c_void,
    _host: *const c_void,
) -> u8 {
    let domain = normalize_pref_app_id(app_id);
    let xml = {
        let mut guard = CF_PREFS.lock().unwrap();
        let prefs = guard.get_or_insert_with(HashMap::new);
        ensure_pref_domain_loaded_locked(&domain, prefs);
        prefs.get(&domain).map(serialize_prefs_plist)
    };
    if let Some(content) = xml {
        let path = pref_plist_path(&domain);
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(path, content);
    }
    1
}

pub extern "C" fn cf_array_create_mutable(
    _alloc: *const c_void,
    _cap: isize,
    _callbacks: *const c_void,
) -> *mut c_void {
    alloc_cf(CfKind::Array, CfPayload::Array(Vec::new()))
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct CfRange {
    pub location: isize,
    pub length: isize,
}

pub extern "C" fn cf_string_create_with_characters(
    _alloc: *const c_void,
    chars: *const u16,
    num_chars: isize,
) -> *mut c_void {
    if chars.is_null() || num_chars <= 0 {
        return create_cf_string_from_str("");
    }
    let slice = unsafe { core::slice::from_raw_parts(chars, num_chars as usize) };
    let s = String::from_utf16_lossy(slice);
    create_cf_string_from_str(&s)
}

pub extern "C" fn cf_string_get_characters(s: *const c_void, range: CfRange, buf: *mut u16) {
    if buf.is_null() || range.length <= 0 {
        return;
    }
    let text = read_cf_string(s).unwrap_or_default();
    let utf16: Vec<u16> = text.encode_utf16().collect();
    let start = range.location.max(0) as usize;
    let len = range.length.max(0) as usize;
    for i in 0..len {
        let ch = utf16.get(start + i).copied().unwrap_or(0);
        unsafe { *buf.add(i) = ch };
    }
}

pub extern "C" fn cf_string_get_characters_ptr(_s: *const c_void) -> *const u16 {
    core::ptr::null()
}

pub extern "C" fn cf_locale_copy_current() -> *mut c_void {
    create_cf_string_from_str("en_US")
}

pub extern "C" fn cf_locale_get_identifier(_locale: *const c_void) -> *mut c_void {
    create_cf_string_from_str("en_US")
}

static LOCALE_VALUES: std::sync::Mutex<Option<std::collections::HashMap<&'static str, usize>>> =
    std::sync::Mutex::new(None);

pub extern "C" fn cf_locale_get_value(_locale: *const c_void, key: *const c_void) -> *const c_void {
    let Some(key_str) = read_cf_string(key) else {
        return core::ptr::null();
    };
    let (canonical_key, val_str): (&'static str, &'static str) = match key_str.as_str() {
        "kCFLocaleDecimalSeparatorKey" | "kCFLocaleDecimalSeparator" => {
            ("kCFLocaleDecimalSeparatorKey", ".")
        }
        "kCFLocaleGroupingSeparatorKey" | "kCFLocaleGroupingSeparator" => {
            ("kCFLocaleGroupingSeparatorKey", ",")
        }
        "kCFLocaleLanguageCodeKey" | "kCFLocaleLanguageCode" => ("kCFLocaleLanguageCodeKey", "en"),
        "kCFLocaleCountryCodeKey" | "kCFLocaleCountryCode" => ("kCFLocaleCountryCodeKey", "US"),
        "kCFLocaleCurrencySymbolKey" | "kCFLocaleCurrencySymbol" => {
            ("kCFLocaleCurrencySymbolKey", "$")
        }
        "kCFLocaleCurrencyCodeKey" | "kCFLocaleCurrencyCode" => {
            ("kCFLocaleCurrencyCodeKey", "USD")
        }
        "kCFLocaleMeasurementSystemKey" | "kCFLocaleMeasurementSystem" => {
            ("kCFLocaleMeasurementSystemKey", "U.S.")
        }
        "kCFLocaleQuotationBeginDelimiterKey" => {
            ("kCFLocaleQuotationBeginDelimiterKey", "\u{201c}")
        }
        "kCFLocaleQuotationEndDelimiterKey" => ("kCFLocaleQuotationEndDelimiterKey", "\u{201d}"),
        "kCFLocaleAlternateQuotationBeginDelimiterKey" => {
            ("kCFLocaleAlternateQuotationBeginDelimiterKey", "\u{2018}")
        }
        "kCFLocaleAlternateQuotationEndDelimiterKey" => {
            ("kCFLocaleAlternateQuotationEndDelimiterKey", "\u{2019}")
        }
        "kCFLocaleIdentifier" | "kCFLocaleIdentifierKey" => ("kCFLocaleIdentifierKey", "en_US"),
        _ => return core::ptr::null(),
    };
    let mut guard = LOCALE_VALUES.lock().unwrap();
    let map = guard.get_or_insert_with(std::collections::HashMap::new);
    if let Some(&ptr) = map.get(canonical_key) {
        return ptr as *const c_void;
    }
    let cf = create_cf_string_from_str(val_str) as usize;
    map.insert(canonical_key, cf);
    cf as *const c_void
}

pub extern "C" fn cf_locale_copy_preferred_languages() -> *mut c_void {
    let en = create_cf_string_from_str("en-US") as usize;
    alloc_cf(CfKind::Array, CfPayload::Array(vec![en]))
}

pub extern "C" fn cf_timezone_copy_system() -> *mut c_void {
    create_cf_string_from_str("UTC")
}

pub extern "C" fn cf_timezone_get_name(_tz: *const c_void) -> *mut c_void {
    create_cf_string_from_str("UTC")
}

pub extern "C" fn cf_return_null() -> *mut c_void {
    core::ptr::null_mut()
}

pub extern "C" fn cf_return_zero_u8() -> u8 {
    0
}

pub extern "C" fn cf_return_one_isize() -> isize {
    1
}

pub extern "C" fn cf_return_zero_isize() -> isize {
    0
}

pub extern "C" fn cf_return_neg_one_isize() -> isize {
    -1
}

pub extern "C" fn cf_return_param_err() -> c_int {
    -50
}

pub extern "C" fn cf_copy_system_version_dictionary() -> *mut c_void {
    let profile = darwin_sys::os_version::active_os_version();
    let k_name = create_cf_string_from_str("ProductName");
    let v_name = create_cf_string_from_str("macOS");
    let k_ver = create_cf_string_from_str("ProductVersion");
    let v_ver = create_cf_string_from_str(&profile.product_version());
    let k_user_ver = create_cf_string_from_str("ProductUserVisibleVersion");
    let v_user_ver = create_cf_string_from_str(&profile.product_version());
    let k_build = create_cf_string_from_str("ProductBuildVersion");
    let v_build = create_cf_string_from_str(&profile.build_version);
    let keys = [
        k_name as *const c_void,
        k_ver as *const c_void,
        k_user_ver as *const c_void,
        k_build as *const c_void,
    ];
    let vals = [
        v_name as *const c_void,
        v_ver as *const c_void,
        v_user_ver as *const c_void,
        v_build as *const c_void,
    ];
    cf_dictionary_create(
        core::ptr::null(),
        keys.as_ptr(),
        vals.as_ptr(),
        keys.len() as isize,
        core::ptr::null(),
        core::ptr::null(),
    )
}

pub extern "C" fn sc_dynamic_store_key_create_network_global_entity() -> *mut c_void {
    create_cf_string_from_str("State:/Network/Global/IPv4")
}

pub extern "C" fn sc_dynamic_store_key_create_proxies() -> *mut c_void {
    create_cf_string_from_str("State:/Network/Global/Proxies")
}

pub extern "C" fn sc_error_string(_status: c_int) -> *const c_char {
    c"Success".as_ptr()
}

static CF_NOTIF_CENTER_OBJ: CfObject = CfObject {
    isa: &raw const crate::objc::OBJC_CLASS_NSOBJECT,
    magic: CF_HEAP_MAGIC,
    kind: CfKind::RunLoop,
    refcount: AtomicUsize::new(1 << 30),
    payload: CfPayload::RunLoop,
};

pub extern "C" fn cf_notification_center_get() -> *mut c_void {
    (&raw const CF_NOTIF_CENTER_OBJ) as *mut c_void
}

pub extern "C" fn cf_run_loop_copy_current_mode(_rl: *const c_void) -> *mut c_void {
    create_cf_string_from_str("kCFRunLoopDefaultMode")
}

pub extern "C" fn cf_array_create_copy(_alloc: *const c_void, the_array: *const c_void) -> *mut c_void {
    let cloned = unsafe { as_cf_obj(the_array) }
        .and_then(|obj| match obj.payload {
            CfPayload::Array(ref v) => Some(v.clone()),
            _ => None,
        })
        .unwrap_or_default();
    alloc_cf(CfKind::Array, CfPayload::Array(cloned))
}

pub extern "C" fn cf_array_create_mutable_copy(
    alloc: *const c_void,
    _cap: isize,
    the_array: *const c_void,
) -> *mut c_void {
    cf_array_create_copy(alloc, the_array)
}

pub extern "C" fn cf_array_insert_value_at_index(
    arr: *mut c_void,
    idx: isize,
    val: *const c_void,
) {
    if let Some(obj) = unsafe { as_cf_obj(arr) } {
        if let CfPayload::Array(ref mut v) = obj.payload {
            if idx >= 0 && (idx as usize) <= v.len() {
                v.insert(idx as usize, val as usize);
            }
        }
    }
}

pub extern "C" fn cf_array_remove_value_at_index(arr: *mut c_void, idx: isize) {
    if let Some(obj) = unsafe { as_cf_obj(arr) } {
        if let CfPayload::Array(ref mut v) = obj.payload {
            if idx >= 0 && (idx as usize) < v.len() {
                v.remove(idx as usize);
            }
        }
    }
}

pub extern "C" fn cf_array_remove_all_values(arr: *mut c_void) {
    if let Some(obj) = unsafe { as_cf_obj(arr) } {
        if let CfPayload::Array(ref mut v) = obj.payload {
            v.clear();
        }
    }
}

pub extern "C" fn cf_array_replace_values(
    arr: *mut c_void,
    range: CfRange,
    new_values: *const *const c_void,
    new_count: isize,
) {
    if let Some(obj) = unsafe { as_cf_obj(arr) } {
        if let CfPayload::Array(ref mut v) = obj.payload {
            let start = (range.location.max(0) as usize).min(v.len());
            let end = start.saturating_add(range.length.max(0) as usize).min(v.len());
            let mut items = Vec::new();
            if !new_values.is_null() && new_count > 0 {
                for i in 0..new_count as usize {
                    items.push(unsafe { *new_values.add(i) } as usize);
                }
            }
            v.splice(start..end, items);
        }
    }
}

pub extern "C" fn cf_array_apply_function(
    arr: *const c_void,
    range: CfRange,
    applier: Option<extern "C" fn(*const c_void, *mut c_void)>,
    context: *mut c_void,
) {
    let Some(cb) = applier else {
        return;
    };
    let snapshot: Vec<usize> = unsafe { as_cf_obj(arr) }
        .and_then(|obj| match obj.payload {
            CfPayload::Array(ref v) => {
                let start = (range.location.max(0) as usize).min(v.len());
                let end = start.saturating_add(range.length.max(0) as usize).min(v.len());
                Some(v[start..end].to_vec())
            }
            _ => None,
        })
        .unwrap_or_default();
    for item in snapshot {
        cb(item as *const c_void, context);
    }
}

pub static K_CF_TYPE_SET_CBS: [usize; 6] = [0; 6];

pub extern "C" fn cf_set_get_type_id() -> u64 {
    CfKind::Set as u64
}

pub extern "C" fn cf_set_create(
    _alloc: *const c_void,
    values: *const *const c_void,
    num_values: isize,
    _callbacks: *const c_void,
) -> *mut c_void {
    let mut vec = Vec::new();
    if !values.is_null() && num_values > 0 {
        for i in 0..num_values as usize {
            let p = unsafe { *values.add(i) } as usize;
            if !vec.contains(&p) {
                vec.push(p);
            }
        }
    }
    alloc_cf(CfKind::Set, CfPayload::Array(vec))
}

pub extern "C" fn cf_set_create_mutable(
    _alloc: *const c_void,
    _cap: isize,
    _callbacks: *const c_void,
) -> *mut c_void {
    alloc_cf(CfKind::Set, CfPayload::Array(Vec::new()))
}

pub extern "C" fn cf_set_add_value(set: *mut c_void, value: *const c_void) {
    if let Some(obj) = unsafe { as_cf_obj(set) } {
        if let CfPayload::Array(ref mut v) = obj.payload {
            let p = value as usize;
            if !v.contains(&p) {
                v.push(p);
            }
        }
    }
}

pub extern "C" fn cf_set_get_count(set: *const c_void) -> isize {
    cf_array_get_count(set)
}

pub extern "C" fn cf_set_get_values(set: *const c_void, values: *mut *const c_void) {
    if values.is_null() {
        return;
    }
    if let Some(obj) = unsafe { as_cf_obj(set) } {
        if let CfPayload::Array(ref v) = obj.payload {
            for (i, &p) in v.iter().enumerate() {
                unsafe { *values.add(i) = p as *const c_void };
            }
        }
    }
}

pub extern "C" fn cf_error_get_type_id() -> u64 {
    CfKind::Error as u64
}

pub extern "C" fn cf_null_get_type_id() -> u64 {
    CfKind::Null as u64
}

pub extern "C" fn cf_bag_get_type_id() -> u64 {
    CfKind::Bag as u64
}

pub extern "C" fn cf_error_get_domain(_err: *const c_void) -> *mut c_void {
    create_cf_string_from_str("NSCocoaErrorDomain")
}

pub extern "C" fn cf_error_copy_description(_err: *const c_void) -> *mut c_void {
    create_cf_string_from_str("Error")
}

pub extern "C" fn cf_error_copy_user_info(_err: *const c_void) -> *mut c_void {
    alloc_cf(CfKind::Dictionary, CfPayload::Dictionary(HashMap::new()))
}

pub extern "C" fn cf_string_get_character_at_index(s: *const c_void, idx: isize) -> u16 {
    if idx < 0 {
        return 0;
    }
    let text = read_cf_string(s).unwrap_or_default();
    text.encode_utf16().nth(idx as usize).unwrap_or(0)
}

pub extern "C" fn cf_string_get_max_fs_rep_size(s: *const c_void) -> isize {
    cf_string_get_length(s).max(0).saturating_mul(4).saturating_add(1)
}

pub extern "C" fn cf_string_find_with_options(
    s: *const c_void,
    sub: *const c_void,
    range: CfRange,
    options: usize,
    result: *mut CfRange,
) -> u8 {
    let hay_u16: Vec<u16> = read_cf_string(s).unwrap_or_default().encode_utf16().collect();
    let needle_u16: Vec<u16> = read_cf_string(sub).unwrap_or_default().encode_utf16().collect();
    let start = (range.location.max(0) as usize).min(hay_u16.len());
    let end = start
        .saturating_add(range.length.max(0) as usize)
        .min(hay_u16.len());
    if needle_u16.is_empty() {
        if !result.is_null() {
            unsafe {
                *result = CfRange {
                    location: start as isize,
                    length: 0,
                };
            }
        }
        return 1;
    }
    if end.saturating_sub(start) < needle_u16.len() {
        return 0;
    }
    let case_insensitive = (options & 1) != 0;
    let fold = |u: u16| -> u16 {
        if case_insensitive && u < 128 {
            (u as u8).to_ascii_lowercase() as u16
        } else {
            u
        }
    };
    for pos in start..=end - needle_u16.len() {
        let matched = (0..needle_u16.len())
            .all(|j| fold(hay_u16[pos + j]) == fold(needle_u16[j]));
        if matched {
            if !result.is_null() {
                unsafe {
                    *result = CfRange {
                        location: pos as isize,
                        length: needle_u16.len() as isize,
                    };
                }
            }
            return 1;
        }
    }
    0
}

pub extern "C" fn cf_url_create_with_bytes(
    _alloc: *const c_void,
    url_bytes: *const u8,
    length: isize,
    _encoding: u32,
    _base_url: *const c_void,
) -> *mut c_void {
    if url_bytes.is_null() || length <= 0 {
        return alloc_cf(CfKind::Url, CfPayload::Url(String::new()));
    }
    let slice = unsafe { core::slice::from_raw_parts(url_bytes, length as usize) };
    let raw = String::from_utf8_lossy(slice).into_owned();
    let path = raw.strip_prefix("file://").unwrap_or(&raw).to_string();
    alloc_cf(CfKind::Url, CfPayload::Url(path))
}

pub extern "C" fn cf_bundle_get_package_info(
    _bundle: *const c_void,
    package_type: *mut u32,
    package_creator: *mut u32,
) {
    if !package_type.is_null() {
        unsafe { *package_type = 0x4150_504c }; // 'APPL'
    }
    if !package_creator.is_null() {
        unsafe { *package_creator = 0x3f3f_3f3f }; // '????'
    }
}

pub extern "C" fn cf_locale_create(_alloc: *const c_void, _ident: *const c_void) -> *mut c_void {
    cf_locale_copy_current()
}

pub extern "C" fn cf_bundle_copy_builtin_plugins_url(bundle: *const c_void) -> *mut c_void {
    let root = bundle_path_of(bundle);
    alloc_cf(CfKind::Url, CfPayload::Url(format!("{root}/Contents/PlugIns")))
}

pub extern "C" fn cf_bundle_get_bundle_with_identifier(bundle_id: *const c_void) -> *mut c_void {
    let Some(id) = read_cf_string(bundle_id) else {
        return core::ptr::null_mut();
    };
    if id == "com.apple.opengl" {
        let handle = darwin_dyld::runtime::rt_dlopen(
            Some("/System/Library/Frameworks/OpenGL.framework/OpenGL"),
            0,
        );
        return alloc_cf(
            CfKind::Bundle,
            CfPayload::Bundle {
                path: "/System/Library/Frameworks/OpenGL.framework".to_string(),
                handle,
            },
        );
    }
    core::ptr::null_mut()
}

pub extern "C" fn cf_bundle_get_identifier(bundle: *const c_void) -> *mut c_void {
    if let Some(obj) = unsafe { as_cf_obj(bundle) } {
        if let CfPayload::Bundle { ref path, .. } = obj.payload {
            if path == "/System/Library/Frameworks/OpenGL.framework" {
                return create_cf_string_from_str("com.apple.opengl");
            }
        }
    }
    create_cf_string_from_str("com.blackmagic-design.switchers.softwarecontrol")
}

pub extern "C" fn cf_url_create_from_fs_rep(
    _alloc: *const c_void,
    buf: *const u8,
    len: isize,
    _is_dir: u8,
) -> *mut c_void {
    if buf.is_null() || len <= 0 {
        return alloc_cf(CfKind::Url, CfPayload::Url(String::new()));
    }
    let slice = unsafe { core::slice::from_raw_parts(buf, len as usize) };
    let path = String::from_utf8_lossy(slice).into_owned();
    alloc_cf(CfKind::Url, CfPayload::Url(path))
}

pub extern "C" fn cf_url_copy_absolute_url(url: *const c_void) -> *mut c_void {
    if let Some(obj) = unsafe { as_cf_obj(url) } {
        if let CfPayload::Url(ref path) = obj.payload {
            return alloc_cf(CfKind::Url, CfPayload::Url(path.clone()));
        }
    }
    alloc_cf(CfKind::Url, CfPayload::Url(String::new()))
}

pub extern "C" fn cf_url_get_string(url: *const c_void) -> *mut c_void {
    if let Some(obj) = unsafe { as_cf_obj(url) } {
        if let CfPayload::Url(ref path) = obj.payload {
            return create_cf_string_from_str(&format!("file://{path}"));
        }
    }
    create_cf_string_from_str("")
}

pub extern "C" fn cf_url_enumerator_create_for_mounted_volumes(
    _alloc: *const c_void,
    _properties: *const c_void,
    _options: usize,
) -> *mut c_void {
    let urls = darwin_sys::vfs::get_mounted_volume_paths();
    alloc_cf(
        CfKind::Array,
        CfPayload::UrlEnumerator {
            urls,
            idx: AtomicUsize::new(0),
        },
    )
}

pub extern "C" fn cf_url_enumerator_get_next_url(
    enumerator: *mut c_void,
    out_url: *mut *mut c_void,
    out_error: *mut *mut c_void,
) -> isize {
    if !out_error.is_null() {
        unsafe { *out_error = core::ptr::null_mut() };
    }
    if let Some(obj) = unsafe { as_cf_obj(enumerator) } {
        if let CfPayload::UrlEnumerator { ref urls, ref idx } = obj.payload {
            let i = idx.fetch_add(1, Ordering::AcqRel);
            if let Some(path) = urls.get(i) {
                if !out_url.is_null() {
                    unsafe {
                        *out_url = alloc_cf(CfKind::Url, CfPayload::Url(path.clone()));
                    }
                }
                return 1; // kCFURLEnumeratorSuccess
            }
            if !out_url.is_null() {
                unsafe { *out_url = core::ptr::null_mut() };
            }
            return 2; // kCFURLEnumeratorEnd
        }
    }
    if !out_url.is_null() {
        unsafe { *out_url = core::ptr::null_mut() };
    }
    2
}

pub extern "C" fn cf_number_formatter_create_string_with_value(
    _alloc: *const c_void,
    _fmt: *const c_void,
    num_type: c_int,
    val_ptr: *const c_void,
) -> *mut c_void {
    if val_ptr.is_null() {
        return create_cf_string_from_str("0");
    }
    let s = match num_type {
        3 | 9 => format!("{}", unsafe { *(val_ptr as *const i32) }),
        4 | 10 | 11 | 15 => format!("{}", unsafe { *(val_ptr as *const i64) }),
        5 | 12 => format!("{}", unsafe { *(val_ptr as *const f32) }),
        6 | 13 | 16 => format!("{}", unsafe { *(val_ptr as *const f64) }),
        _ => "0".to_string(),
    };
    create_cf_string_from_str(&s)
}

pub extern "C" fn cf_string_create_with_fs_rep(
    _alloc: *const c_void,
    buf: *const c_char,
) -> *mut c_void {
    cf_string_create_with_cstring(core::ptr::null(), buf, 0x0800_0100)
}

pub extern "C" fn cf_string_get_fs_rep(
    s: *const c_void,
    buf: *mut c_char,
    max_buf_size: isize,
) -> u8 {
    cf_string_get_cstring(s, buf, max_buf_size, 0x0800_0100)
}

pub extern "C" fn cf_string_create_mutable_copy(
    _alloc: *const c_void,
    _max_len: isize,
    s: *const c_void,
) -> *mut c_void {
    cf_string_create_copy(core::ptr::null(), s)
}

pub extern "C" fn cf_string_normalize(_s: *mut c_void, _form: isize) {}

pub extern "C" fn cf_empty_string() -> *mut c_void {
    create_cf_string_from_str("")
}

// ============================================================================
// CoreServices UnicodeUtilities / Locale / FSEvents & Bonjour DNSService
// ============================================================================

pub extern "C" fn locale_ref_from_locale_string(
    _locale_str: *const c_char,
    out_locale: *mut *mut c_void,
) -> c_int {
    if !out_locale.is_null() {
        unsafe { *out_locale = 0x1 as *mut c_void };
    }
    0 // noErr
}

pub extern "C" fn uc_create_collator(
    _locale: *const c_void,
    _op_variant: u32,
    _options: u32,
    out_collator: *mut *mut c_void,
) -> c_int {
    if !out_collator.is_null() {
        unsafe { *out_collator = 0x1 as *mut c_void };
    }
    0
}

pub extern "C" fn uc_compare_text(
    _collator: *const c_void,
    text1: *const u16,
    len1: usize,
    text2: *const u16,
    len2: usize,
    out_equiv: *mut u8,
    out_order: *mut i32,
) -> c_int {
    let s1 = if text1.is_null() {
        &[][..]
    } else {
        unsafe { core::slice::from_raw_parts(text1, len1) }
    };
    let s2 = if text2.is_null() {
        &[][..]
    } else {
        unsafe { core::slice::from_raw_parts(text2, len2) }
    };
    let ord = s1.cmp(s2);
    if !out_equiv.is_null() {
        unsafe { *out_equiv = if ord == std::cmp::Ordering::Equal { 1 } else { 0 } };
    }
    if !out_order.is_null() {
        unsafe {
            *out_order = match ord {
                std::cmp::Ordering::Less => -1,
                std::cmp::Ordering::Equal => 0,
                std::cmp::Ordering::Greater => 1,
            };
        }
    }
    0
}

pub extern "C" fn uc_dispose_collator(_collator: *mut *mut c_void) -> c_int {
    0
}

pub extern "C" fn uc_key_translate(
    _layout: *const c_void,
    _vk: u16,
    _action: u16,
    _mods: u32,
    _kbd_type: u32,
    _opts: u32,
    _dead_state: *mut u32,
    _max_len: usize,
    out_len: *mut usize,
    _out_str: *mut u16,
) -> c_int {
    if !out_len.is_null() {
        unsafe { *out_len = 0 };
    }
    0
}

pub extern "C" fn cf_plugin_get_bundle(plugin: *mut c_void) -> *mut c_void {
    plugin
}

pub extern "C" fn cf_plugin_find_factories() -> *mut c_void {
    alloc_cf(CfKind::Array, CfPayload::Array(Vec::new()))
}

pub extern "C" fn cf_string_create_with_bytes(
    _alloc: *const c_void,
    bytes: *const u8,
    num_bytes: isize,
    _encoding: u32,
    _is_ext: u8,
) -> *mut c_void {
    if bytes.is_null() || num_bytes <= 0 {
        return create_cf_string_from_str("");
    }
    let slice = unsafe { core::slice::from_raw_parts(bytes, num_bytes as usize) };
    create_cf_string_from_str(&String::from_utf8_lossy(slice))
}

pub extern "C" fn cf_string_get_bytes(
    s: *const c_void,
    range: CfRange,
    _encoding: u32,
    _loss_byte: u8,
    _is_ext: u8,
    buf: *mut u8,
    max_buf_len: isize,
    used_buf_len: *mut isize,
) -> isize {
    let text = read_cf_string(s).unwrap_or_default();
    let bytes = text.as_bytes();
    let start = range.location.max(0) as usize;
    let take = (range.length.max(0) as usize).min(bytes.len().saturating_sub(start));
    let src = &bytes[start..start + take];
    let copy_len = if buf.is_null() || max_buf_len <= 0 {
        src.len()
    } else {
        let n = src.len().min(max_buf_len as usize);
        unsafe { core::ptr::copy_nonoverlapping(src.as_ptr(), buf, n) };
        n
    };
    if !used_buf_len.is_null() {
        unsafe { *used_buf_len = copy_len as isize };
    }
    copy_len as isize
}

// ============================================================================
// Security.framework shims (TrustSettings / Keychain / Certificate / Policy)
// ============================================================================

const ERR_SEC_SUCCESS: i32 = 0;
const ERR_SEC_NO_TRUST_SETTINGS: i32 = -25263;
const ERR_SEC_DUPLICATE_ITEM: i32 = -25299;
const ERR_SEC_ITEM_NOT_FOUND: i32 = -25300;
const ERR_SEC_INTERACTION_NOT_ALLOWED: i32 = -25308;

static CA_BUNDLE_CACHE: Mutex<Option<(String, Vec<Vec<u8>>)>> = Mutex::new(None);
static KEYCHAIN_STORE: Mutex<Option<(Option<String>, HashMap<String, Vec<u8>>)>> = Mutex::new(None);

fn decode_base64(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(input.len() * 3 / 4);
    let mut buf: u32 = 0;
    let mut bits: u32 = 0;
    for b in input.bytes() {
        let val = match b {
            b'A'..=b'Z' => b - b'A',
            b'a'..=b'z' => b - b'a' + 26,
            b'0'..=b'9' => b - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' | b'\r' | b'\n' | b' ' | b'\t' => continue,
            _ => return None,
        };
        buf = (buf << 6) | (val as u32);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buf >> bits) as u8);
            buf &= (1 << bits) - 1;
        }
    }
    Some(out)
}

fn parse_pem_certificates(text: &str) -> Vec<Vec<u8>> {
    const BEGIN: &str = "-----BEGIN CERTIFICATE-----";
    const END: &str = "-----END CERTIFICATE-----";
    let mut certs = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find(BEGIN) {
        let after_begin = &rest[start + BEGIN.len()..];
        let Some(end) = after_begin.find(END) else {
            break;
        };
        if let Some(der) = decode_base64(&after_begin[..end]) {
            if !der.is_empty() {
                certs.push(der);
            }
        }
        rest = &after_begin[end + END.len()..];
    }
    certs
}

fn load_der_certs_from_file(path: &std::path::Path) -> Vec<Vec<u8>> {
    let Ok(bytes) = std::fs::read(path) else {
        return Vec::new();
    };
    if let Ok(text) = std::str::from_utf8(&bytes) {
        if text.contains("-----BEGIN CERTIFICATE-----") {
            return parse_pem_certificates(text);
        }
    }
    let is_der = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("der") || e.eq_ignore_ascii_case("cer"));
    if is_der && !bytes.is_empty() {
        return vec![bytes];
    }
    Vec::new()
}

fn load_cached_ca_bundle(path: &std::path::Path) -> Vec<Vec<u8>> {
    let key = path.to_string_lossy().into_owned();
    if let Ok(g) = CA_BUNDLE_CACHE.lock() {
        if let Some((ref cached_path, ref certs)) = *g {
            if cached_path == &key {
                return certs.clone();
            }
        }
    }
    let certs = load_der_certs_from_file(path);
    if let Ok(mut g) = CA_BUNDLE_CACHE.lock() {
        *g = Some((key, certs.clone()));
    }
    certs
}

fn load_der_certs_from_dir(dir: &std::path::Path) -> Vec<Vec<u8>> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<std::path::PathBuf> = rd
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                    matches!(
                        e.to_ascii_lowercase().as_str(),
                        "pem" | "crt" | "cer" | "der"
                    )
                })
        })
        .collect();
    files.sort();
    let mut out = Vec::new();
    for f in files {
        out.extend(load_der_certs_from_file(&f));
    }
    out
}

pub extern "C" fn sec_trust_settings_copy_certificates(
    domain: u32,
    cert_array: *mut *mut c_void,
) -> i32 {
    if !cert_array.is_null() {
        unsafe { *cert_array = core::ptr::null_mut() };
    }
    let sec = darwin_sys::security::active_security_settings();
    if sec.trust_certs == darwin_sys::security::TrustCertsMode::None {
        return ERR_SEC_NO_TRUST_SETTINGS;
    }

    let der_certs = match domain {
        // kSecTrustSettingsDomainSystem (2)
        2 => match sec.trust_certs {
            darwin_sys::security::TrustCertsMode::System => sec
                .effective_ca_bundle_path()
                .map(|p| load_cached_ca_bundle(&p))
                .unwrap_or_default(),
            darwin_sys::security::TrustCertsMode::Prefix => sec
                .ca_bundle
                .as_ref()
                .map(|p| load_cached_ca_bundle(std::path::Path::new(p)))
                .unwrap_or_default(),
            darwin_sys::security::TrustCertsMode::None => Vec::new(),
        },
        // kSecTrustSettingsDomainAdmin (1): custom certs inside <prefix>/macos/Library/Keychains/certs
        1 => darwin_sys::vfs::get_prefix_macos_root()
            .map(|root| {
                let dir = std::path::PathBuf::from(root)
                    .join("Library")
                    .join("Keychains")
                    .join("certs");
                load_der_certs_from_dir(&dir)
            })
            .unwrap_or_default(),
        // kSecTrustSettingsDomainUser (0): avoid duplicating DomainAdmin certs
        _ => Vec::new(),
    };

    if der_certs.is_empty() {
        return ERR_SEC_NO_TRUST_SETTINGS;
    }

    let mut refs: Vec<usize> = Vec::with_capacity(der_certs.len());
    for der in &der_certs {
        let cert_obj = cf_data_create(core::ptr::null(), der.as_ptr(), der.len() as isize);
        refs.push(cert_obj as usize);
    }
    let arr = alloc_cf(CfKind::Array, CfPayload::Array(refs));
    if !cert_array.is_null() {
        unsafe { *cert_array = arr };
    } else {
        cf_release(arr);
    }
    ERR_SEC_SUCCESS
}

pub extern "C" fn sec_trust_settings_copy_trust_settings(
    cert_ref: *const c_void,
    _domain: u32,
    trust_settings: *mut *mut c_void,
) -> i32 {
    let sec = darwin_sys::security::active_security_settings();
    if sec.trust_certs == darwin_sys::security::TrustCertsMode::None || cert_ref.is_null() {
        if !trust_settings.is_null() {
            unsafe { *trust_settings = core::ptr::null_mut() };
        }
        return ERR_SEC_NO_TRUST_SETTINGS;
    }
    if !trust_settings.is_null() {
        // Apple spec: empty trust settings array means certificate is unconditionally trusted
        unsafe { *trust_settings = alloc_cf(CfKind::Array, CfPayload::Array(Vec::new())) };
    }
    ERR_SEC_SUCCESS
}

fn dict_str_by_name(m: &HashMap<usize, usize>, names: &[&str]) -> Option<String> {
    for (&k, &v) in m {
        if let Some(ks) = read_cf_string(k as *const c_void) {
            if names.iter().any(|&n| n == ks) {
                if let Some(vs) = read_cf_string(v as *const c_void) {
                    return Some(vs);
                }
            }
        }
    }
    None
}

fn dict_bool_by_name(m: &HashMap<usize, usize>, name: &str) -> bool {
    for (&k, &v) in m {
        if read_cf_string(k as *const c_void).as_deref() == Some(name) {
            return cf_boolean_get_value(v as *const c_void) != 0;
        }
    }
    false
}

fn dict_data_by_name(m: &HashMap<usize, usize>, name: &str) -> Option<Vec<u8>> {
    for (&k, &v) in m {
        if read_cf_string(k as *const c_void).as_deref() == Some(name) {
            return read_cf_data_bytes(v as *const c_void);
        }
    }
    None
}

struct ParsedKeychainQuery {
    composite_key: String,
    class: String,
    target: String,
    account: String,
    value_data: Option<Vec<u8>>,
    return_data: bool,
    return_attrs: bool,
}

fn parse_keychain_query(query: *const c_void) -> Option<ParsedKeychainQuery> {
    let obj = unsafe { as_cf_obj(query)? };
    let CfPayload::Dictionary(ref m) = obj.payload else {
        return None;
    };
    let class = dict_str_by_name(m, &["class"]).unwrap_or_else(|| "genp".to_string());
    let target = dict_str_by_name(m, &["srvr", "svce"]).unwrap_or_default();
    let account = dict_str_by_name(m, &["acct"]).unwrap_or_default();
    let composite_key = format!("{class}\x1f{target}\x1f{account}");
    Some(ParsedKeychainQuery {
        composite_key,
        class,
        target,
        account,
        value_data: dict_data_by_name(m, "v_Data"),
        return_data: dict_bool_by_name(m, "r_Data"),
        return_attrs: dict_bool_by_name(m, "r_Attributes"),
    })
}

fn encode_hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

fn decode_hex(s: &str) -> Option<Vec<u8>> {
    let b = s.as_bytes();
    if b.len() % 2 != 0 {
        return None;
    }
    let mut out = Vec::with_capacity(b.len() / 2);
    for pair in b.chunks_exact(2) {
        let hi = (pair[0] as char).to_digit(16)? as u8;
        let lo = (pair[1] as char).to_digit(16)? as u8;
        out.push((hi << 4) | lo);
    }
    Some(out)
}

fn active_keychain_file_path(mode: darwin_sys::security::KeychainMode) -> Option<String> {
    if mode != darwin_sys::security::KeychainMode::Prefix {
        return None;
    }
    darwin_sys::vfs::get_prefix_macos_root().map(|root| {
        std::path::PathBuf::from(root)
            .join("Users")
            .join("user")
            .join("Library")
            .join("Keychains")
            .join("login.keychain.tsv")
            .to_string_lossy()
            .into_owned()
    })
}

fn load_keychain_store_locked(
    guard: &mut Option<(Option<String>, HashMap<String, Vec<u8>>)>,
    file_path: &Option<String>,
) {
    let needs_reload = match guard {
        Some((prev_path, _)) => prev_path != file_path,
        None => true,
    };
    if !needs_reload {
        return;
    }
    let mut map = HashMap::new();
    if let Some(p) = file_path {
        if let Ok(content) = std::fs::read_to_string(p) {
            for line in content.lines() {
                let Some((k_hex, v_hex)) = line.split_once('\t') else {
                    continue;
                };
                if let (Some(k_bytes), Some(v_bytes)) = (decode_hex(k_hex), decode_hex(v_hex)) {
                    if let Ok(k_str) = String::from_utf8(k_bytes) {
                        map.insert(k_str, v_bytes);
                    }
                }
            }
        }
    }
    *guard = Some((file_path.clone(), map));
}

fn save_keychain_store_locked(
    file_path: &Option<String>,
    map: &HashMap<String, Vec<u8>>,
) {
    let Some(p) = file_path else {
        return;
    };
    let path = std::path::Path::new(p);
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let mut lines: Vec<String> = map
        .iter()
        .map(|(k, v)| format!("{}\t{}\n", encode_hex(k.as_bytes()), encode_hex(v)))
        .collect();
    lines.sort();
    let _ = std::fs::write(path, lines.concat());
}

fn build_keychain_attrs_dict(q: &ParsedKeychainQuery, data: &[u8]) -> *mut c_void {
    let dict = cf_dictionary_create_mutable(
        core::ptr::null(),
        0,
        core::ptr::null(),
        core::ptr::null(),
    );
    let k_class = create_cf_string_from_str("class");
    let v_class = create_cf_string_from_str(&q.class);
    cf_dictionary_set_value(dict, k_class, v_class);

    if !q.target.is_empty() {
        let tkey = if q.class == "inet" { "srvr" } else { "svce" };
        cf_dictionary_set_value(
            dict,
            create_cf_string_from_str(tkey),
            create_cf_string_from_str(&q.target),
        );
    }
    if !q.account.is_empty() {
        cf_dictionary_set_value(
            dict,
            create_cf_string_from_str("acct"),
            create_cf_string_from_str(&q.account),
        );
    }
    if q.return_data {
        let cf_bytes = cf_data_create(core::ptr::null(), data.as_ptr(), data.len() as isize);
        cf_dictionary_set_value(dict, create_cf_string_from_str("v_Data"), cf_bytes);
    }
    dict
}

pub extern "C" fn sec_item_copy_matching(
    query: *const c_void,
    result: *mut *mut c_void,
) -> i32 {
    if !result.is_null() {
        unsafe { *result = core::ptr::null_mut() };
    }
    let sec = darwin_sys::security::active_security_settings();
    if sec.keychain == darwin_sys::security::KeychainMode::Disabled {
        return ERR_SEC_ITEM_NOT_FOUND;
    }
    let Some(q) = parse_keychain_query(query) else {
        return ERR_SEC_ITEM_NOT_FOUND;
    };
    let file_path = active_keychain_file_path(sec.keychain);
    let mut guard = KEYCHAIN_STORE.lock().unwrap();
    load_keychain_store_locked(&mut guard, &file_path);
    let Some((_, ref map)) = *guard else {
        return ERR_SEC_ITEM_NOT_FOUND;
    };
    let Some(bytes) = map.get(&q.composite_key) else {
        return ERR_SEC_ITEM_NOT_FOUND;
    };
    if !result.is_null() {
        let out_obj = if q.return_attrs {
            build_keychain_attrs_dict(&q, bytes)
        } else {
            cf_data_create(core::ptr::null(), bytes.as_ptr(), bytes.len() as isize)
        };
        unsafe { *result = out_obj };
    }
    ERR_SEC_SUCCESS
}

pub extern "C" fn sec_item_add(
    attributes: *const c_void,
    result: *mut *mut c_void,
) -> i32 {
    if !result.is_null() {
        unsafe { *result = core::ptr::null_mut() };
    }
    let sec = darwin_sys::security::active_security_settings();
    if sec.keychain == darwin_sys::security::KeychainMode::Disabled {
        return ERR_SEC_INTERACTION_NOT_ALLOWED;
    }
    let Some(q) = parse_keychain_query(attributes) else {
        return ERR_SEC_INTERACTION_NOT_ALLOWED;
    };
    let data = q.value_data.clone().unwrap_or_default();
    let file_path = active_keychain_file_path(sec.keychain);
    let mut guard = KEYCHAIN_STORE.lock().unwrap();
    load_keychain_store_locked(&mut guard, &file_path);
    let Some((_, ref mut map)) = *guard else {
        return ERR_SEC_INTERACTION_NOT_ALLOWED;
    };
    if map.contains_key(&q.composite_key) {
        return ERR_SEC_DUPLICATE_ITEM;
    }
    map.insert(q.composite_key.clone(), data.clone());
    save_keychain_store_locked(&file_path, map);
    if !result.is_null() && q.return_data {
        unsafe {
            *result = cf_data_create(core::ptr::null(), data.as_ptr(), data.len() as isize);
        }
    }
    ERR_SEC_SUCCESS
}

pub extern "C" fn sec_item_delete(query: *const c_void) -> i32 {
    let sec = darwin_sys::security::active_security_settings();
    if sec.keychain == darwin_sys::security::KeychainMode::Disabled {
        return ERR_SEC_ITEM_NOT_FOUND;
    }
    let Some(q) = parse_keychain_query(query) else {
        return ERR_SEC_ITEM_NOT_FOUND;
    };
    let file_path = active_keychain_file_path(sec.keychain);
    let mut guard = KEYCHAIN_STORE.lock().unwrap();
    load_keychain_store_locked(&mut guard, &file_path);
    let Some((_, ref mut map)) = *guard else {
        return ERR_SEC_ITEM_NOT_FOUND;
    };
    if map.remove(&q.composite_key).is_some() {
        save_keychain_store_locked(&file_path, map);
        ERR_SEC_SUCCESS
    } else {
        ERR_SEC_ITEM_NOT_FOUND
    }
}

pub extern "C" fn sec_certificate_create_with_data(
    _alloc: *const c_void,
    data: *const c_void,
) -> *mut c_void {
    if data.is_null() {
        return core::ptr::null_mut();
    }
    cf_retain(data as *mut c_void)
}

pub extern "C" fn sec_certificate_copy_data(cert: *const c_void) -> *mut c_void {
    if let Some(obj) = unsafe { as_cf_obj(cert) } {
        if matches!(obj.payload, CfPayload::Data(_)) {
            return cf_retain(cert as *mut c_void);
        }
    }
    cf_data_create(core::ptr::null(), core::ptr::null(), 0)
}

pub extern "C" fn sec_policy_copy_properties(_policy: *const c_void) -> *mut c_void {
    cf_dictionary_create_mutable(
        core::ptr::null(),
        0,
        core::ptr::null(),
        core::ptr::null(),
    )
}

#[repr(C)]
struct CssmData {
    length: usize,
    data: *const u8,
}

unsafe impl Sync for CssmData {}

static CSSM_OID_STUB: CssmData = CssmData {
    length: 0,
    data: core::ptr::null(),
};

pub extern "C" fn sec_return_success() -> i32 {
    ERR_SEC_SUCCESS
}

pub extern "C" fn sec_return_item_not_found() -> i32 {
    ERR_SEC_ITEM_NOT_FOUND
}

pub extern "C" fn sec_keychain_get_user_interaction_allowed(state: *mut u8) -> i32 {
    if !state.is_null() {
        unsafe { *state = 0 };
    }
    ERR_SEC_SUCCESS
}

pub extern "C" fn sec_keychain_copy_search_list(list: *mut *mut c_void) -> i32 {
    if !list.is_null() {
        unsafe { *list = alloc_cf(CfKind::Array, CfPayload::Array(Vec::new())) };
    }
    ERR_SEC_SUCCESS
}

pub extern "C" fn sec_keychain_open(
    _path: *const c_char,
    out_kc: *mut *mut c_void,
) -> i32 {
    if !out_kc.is_null() {
        unsafe { *out_kc = cf_run_loop_create_obj() };
    }
    ERR_SEC_SUCCESS
}

pub extern "C" fn sec_keychain_find_generic_password(
    _keychain_or_array: *const c_void,
    _service_name_length: u32,
    _service_name: *const c_char,
    _account_name_length: u32,
    _account_name: *const c_char,
    password_length: *mut u32,
    password_data: *mut *mut c_void,
    item_ref: *mut *mut c_void,
) -> i32 {
    if !password_length.is_null() {
        unsafe { *password_length = 0 };
    }
    if !password_data.is_null() {
        unsafe { *password_data = core::ptr::null_mut() };
    }
    if !item_ref.is_null() {
        unsafe { *item_ref = core::ptr::null_mut() };
    }
    ERR_SEC_ITEM_NOT_FOUND
}

pub extern "C" fn sec_policy_get_type_id() -> u64 {
    40
}

pub extern "C" fn sec_certificate_get_type_id() -> u64 {
    41
}

pub extern "C" fn sec_access_control_get_type_id() -> u64 {
    42
}

pub extern "C" fn sec_key_get_type_id() -> u64 {
    43
}

pub extern "C" fn sec_trust_create_with_certificates(
    certs: *const c_void,
    _policies: *const c_void,
    out_trust: *mut *mut c_void,
) -> i32 {
    let items = if let Some(obj) = unsafe { as_cf_obj(certs) } {
        if let CfPayload::Array(ref v) = obj.payload {
            v.clone()
        } else {
            vec![certs as usize]
        }
    } else if !certs.is_null() {
        vec![certs as usize]
    } else {
        Vec::new()
    };
    let trust = alloc_cf(CfKind::Array, CfPayload::Array(items));
    if !out_trust.is_null() {
        unsafe { *out_trust = trust };
    } else {
        cf_release(trust);
    }
    ERR_SEC_SUCCESS
}

pub extern "C" fn sec_trust_evaluate(_trust: *const c_void, result: *mut u32) -> i32 {
    if !result.is_null() {
        unsafe { *result = 1 }; // kSecTrustResultProceed
    }
    ERR_SEC_SUCCESS
}

pub extern "C" fn sec_trust_evaluate_with_error(
    _trust: *const c_void,
    err: *mut *mut c_void,
) -> u8 {
    if !err.is_null() {
        unsafe { *err = core::ptr::null_mut() };
    }
    1
}

pub extern "C" fn sec_trust_get_result(
    _trust: *const c_void,
    result: *mut u32,
    cert_chain: *mut *mut c_void,
    status_chain: *mut *mut c_void,
) -> i32 {
    if !result.is_null() {
        unsafe { *result = 1 };
    }
    if !cert_chain.is_null() {
        unsafe { *cert_chain = core::ptr::null_mut() };
    }
    if !status_chain.is_null() {
        unsafe { *status_chain = core::ptr::null_mut() };
    }
    ERR_SEC_SUCCESS
}

pub extern "C" fn sec_trust_get_cssm_result_code(_trust: *const c_void, code: *mut i32) -> i32 {
    if !code.is_null() {
        unsafe { *code = 0 };
    }
    ERR_SEC_SUCCESS
}

pub extern "C" fn sec_trust_copy_certificate_chain(trust: *const c_void) -> *mut c_void {
    let items = unsafe { as_cf_obj(trust) }
        .and_then(|obj| match obj.payload {
            CfPayload::Array(ref v) => Some(v.clone()),
            _ => None,
        })
        .unwrap_or_default();
    alloc_cf(CfKind::Array, CfPayload::Array(items))
}

pub extern "C" fn sec_certificate_copy_normalized_issuer_sequence(_cert: *const c_void) -> *mut c_void {
    cf_data_create(core::ptr::null(), core::ptr::null(), 0)
}

pub extern "C" fn sec_certificate_get_data(cert: *const c_void, data_out: *mut c_void) -> i32 {
    if !data_out.is_null() {
        let out = data_out as *mut CssmData;
        if let Some(obj) = unsafe { as_cf_obj(cert) } {
            if let CfPayload::Data(ref bytes) = obj.payload {
                unsafe {
                    (*out).length = bytes.len();
                    (*out).data = bytes.as_ptr();
                }
                return ERR_SEC_SUCCESS;
            }
        }
        unsafe {
            (*out).length = 0;
            (*out).data = core::ptr::null();
        }
    }
    ERR_SEC_SUCCESS
}

pub extern "C" fn sec_task_copy_signing_identifier(
    _task: *const c_void,
    err: *mut *mut c_void,
) -> *mut c_void {
    if !err.is_null() {
        unsafe { *err = core::ptr::null_mut() };
    }
    create_cf_string_from_str("com.macrun.app")
}

pub extern "C" fn sec_clear_err_return_null_3(
    _a: *const c_void,
    _b: *const c_void,
    err: *mut *mut c_void,
) -> *mut c_void {
    if !err.is_null() {
        unsafe { *err = core::ptr::null_mut() };
    }
    core::ptr::null_mut()
}

pub extern "C" fn sec_clear_err_return_null_2(_a: *const c_void, err: *mut *mut c_void) -> *mut c_void {
    if !err.is_null() {
        unsafe { *err = core::ptr::null_mut() };
    }
    core::ptr::null_mut()
}

pub extern "C" fn sec_key_create_signature(
    _key: *const c_void,
    _alg: *const c_void,
    _data: *const c_void,
    err: *mut *mut c_void,
) -> *mut c_void {
    if !err.is_null() {
        unsafe { *err = core::ptr::null_mut() };
    }
    core::ptr::null_mut()
}

pub extern "C" fn sec_authorization_denied() -> i32 {
    -60005 // errAuthorizationDenied
}

pub extern "C" fn cssm_cl_fail() -> i32 {
    -2147415774_i32 // CSSMERR_CL_INVALID_DATA_ABORT / non-zero failure
}

pub extern "C" fn cf_network_copy_system_proxy_settings() -> *mut c_void {
    cf_dictionary_create_mutable(
        core::ptr::null(),
        0,
        core::ptr::null(),
        core::ptr::null(),
    )
}

pub fn register_symbols(s: &mut HashMap<&'static str, usize>) {
    macro_rules! reg {
        ($name:expr, $ptr:expr) => {
            s.insert($name, $ptr as *const () as usize);
        };
    }
    reg!("___CFConstantStringClassReference", &raw const CF_CONSTANT_STRING_CLASS_REF);
    reg!("_kCFAllocatorDefault", &raw const K_CF_ALLOCATOR_DEFAULT);
    reg!("_kCFAllocatorSystemDefault", &raw const K_CF_ALLOCATOR_SYSTEM_DEFAULT);
    reg!("_kCFAllocatorNull", &raw const K_CF_ALLOCATOR_NULL);
    reg!("_kCFAllocatorMalloc", &raw const K_CF_ALLOCATOR_MALLOC);
    reg!("_kCFAllocatorMallocZone", &raw const K_CF_ALLOCATOR_MALLOC_ZONE);
    reg!("_CFAllocatorCreate", cf_return_null);
    reg!("__CFIsObjC", cf_return_zero_isize);
    reg!("__CFCopySystemVersionDictionary", cf_copy_system_version_dictionary);
    reg!("__CFCopyServerVersionDictionary", cf_copy_system_version_dictionary);
    reg!("_kCFRunLoopCommonModes", &raw const K_CF_RUN_LOOP_COMMON_MODES);
    reg!("_kCFRunLoopDefaultMode", &raw const K_CF_RUN_LOOP_DEFAULT_MODE);
    reg!("_kCFBundleNameKey", &raw const K_CF_BUNDLE_NAME_KEY);
    reg!("_kCFBundleIdentifierKey", &raw const K_CF_BUNDLE_IDENTIFIER_KEY);
    reg!("_kCFBundleExecutableKey", &raw const K_CF_BUNDLE_EXECUTABLE_KEY);
    reg!("_kCFBundleVersionKey", &raw const K_CF_BUNDLE_VERSION_KEY);
    reg!("_kCFBooleanTrue", &raw const K_CF_BOOLEAN_TRUE);
    reg!("_kCFBooleanFalse", &raw const K_CF_BOOLEAN_FALSE);
    reg!("___kCFBooleanTrue", &raw const CF_BOOLEAN_TRUE_OBJ);
    reg!("___kCFBooleanFalse", &raw const CF_BOOLEAN_FALSE_OBJ);

    reg!("_CFRetain", cf_retain);
    reg!("_CFRelease", cf_release);
    reg!("_CFEqual", cf_equal);
    reg!("_CFGetTypeID", cf_get_type_id);
    reg!("_CFStringGetTypeID", cf_string_get_type_id);
    reg!("_CFDataGetTypeID", cf_data_get_type_id);
    reg!("_CFArrayGetTypeID", cf_array_get_type_id);
    reg!("_CFDictionaryGetTypeID", cf_dictionary_get_type_id);
    reg!("_CFBooleanGetTypeID", cf_boolean_get_type_id);
    reg!("_CFBooleanGetValue", cf_boolean_get_value);
    reg!("_CFNumberGetTypeID", cf_number_get_type_id);
    reg!("_CFUUIDGetTypeID", cf_uuid_get_type_id);
    reg!("_CFURLGetTypeID", cf_url_get_type_id);
    reg!("_CFUUIDGetConstantUUIDWithBytes", cf_uuid_get_constant_uuid_with_bytes);
    reg!("_CFUUIDCreateFromUUIDBytes", cf_uuid_create_from_uuid_bytes);
    reg!("_CFRunLoopGetCurrent", cf_run_loop_get_current);
    reg!("_CFRunLoopGetMain", cf_run_loop_get_main);
    reg!("_CFRunLoopAddCommonMode", cf_run_loop_noop);
    reg!("_CFRunLoopAddObserver", cf_run_loop_add_observer);
    reg!("_CFRunLoopAddSource", cf_run_loop_add_source);
    reg!("_CFRunLoopAddTimer", cf_run_loop_add_timer);
    reg!("_CFRunLoopRemoveTimer", cf_run_loop_remove_timer);
    reg!("_CFRunLoopContainsObserver", cf_run_loop_contains_observer);
    reg!("_CFRunLoopObserverCreate", cf_run_loop_observer_create);
    reg!("_CFRunLoopObserverInvalidate", cf_run_loop_observer_invalidate);
    reg!("_CFRunLoopObserverIsValid", cf_run_loop_observer_is_valid);
    reg!("_CFRunLoopObserverGetActivities", cf_run_loop_observer_get_activities);
    reg!("_CFRunLoopObserverGetOrder", cf_run_loop_observer_get_order);
    reg!("_CFRunLoopObserverDoesRepeat", cf_run_loop_observer_does_repeat);
    reg!("_CFRunLoopPerformBlock", cf_run_loop_perform_block);
    reg!("_CFRunLoopRemoveSource", cf_run_loop_remove_source);
    reg!("_CFRunLoopRun", cf_run_loop_run);
    reg!("_CFRunLoopRunInMode", cf_run_loop_run_in_mode_abi);
    reg!("_CFRunLoopSourceCreate", cf_run_loop_source_create);
    reg!("_CFRunLoopSourceInvalidate", cf_run_loop_source_invalidate);
    reg!("_CFRunLoopSourceSignal", cf_run_loop_source_signal);
    reg!("_CFRunLoopStop", cf_run_loop_stop);
    reg!("_CFRunLoopTimerCreate", cf_run_loop_timer_create);
    reg!("_CFRunLoopTimerCreateWithHandler", cf_run_loop_create_obj);
    reg!("_CFRunLoopTimerGetInterval", cf_run_loop_timer_get_interval);
    reg!("_CFRunLoopTimerInvalidate", cf_run_loop_timer_invalidate);
    reg!("_CFRunLoopTimerSetNextFireDate", cf_run_loop_timer_set_next_fire_date);
    reg!("_CFRunLoopWakeUp", cf_run_loop_wake_up);
    reg!("_CFSocketCreateRunLoopSource", cf_socket_create_run_loop_source);
    reg!("_CFSocketCreateWithNative", cf_socket_create_with_native);
    reg!("_CFSocketDisableCallBacks", cf_socket_disable_callbacks);
    reg!("_CFSocketEnableCallBacks", cf_socket_enable_callbacks);
    reg!("_CFSocketGetNative", cf_socket_get_native);
    reg!("_CFSocketGetSocketFlags", cf_socket_get_socket_flags);
    reg!("_CFSocketInvalidate", cf_socket_invalidate);
    reg!("_CFSocketIsValid", cf_socket_is_valid);
    reg!("_CFSocketSetSocketFlags", cf_socket_set_socket_flags);
    reg!("_CFURLCreateWithFileSystemPath", cf_url_create_with_file_system_path);
    reg!("_CFPreferencesCopyAppValue", cf_preferences_copy_app_value);
    reg!("_CFPreferencesCopyValue", cf_preferences_copy_value);
    reg!("_CFPreferencesCopyKeyList", cf_preferences_copy_key_list);
    reg!("_CFPreferencesSetValue", cf_preferences_set_value);
    reg!("_CFPreferencesSetMultiple", cf_preferences_set_multiple);
    reg!("_CFPreferencesSynchronize", cf_preferences_synchronize);
    reg!("_CFLocaleCopyDisplayNameForPropertyValue", cf_return_null);
    reg!("_CFArrayCreateMutable", cf_array_create_mutable);
    reg!("_CFAbsoluteTimeGetCurrent", cf_absolute_time_get_current);
    reg!("_CFStringCreateWithCString", cf_string_create_with_cstring);
    reg!("_CFStringCreateWithCStringNoCopy", cf_string_create_with_cstring);
    reg!("_CFStringCreateCopy", cf_string_create_copy);
    reg!("_CFStringGetLength", cf_string_get_length);
    reg!("_CFStringGetMaximumSizeForEncoding", cf_string_get_maximum_size_for_encoding);
    reg!("_CFStringGetCString", cf_string_get_cstring);
    reg!("_CFStringGetCStringPtr", cf_string_get_cstring_ptr);
    reg!("_CFStringCreateWithCharacters", cf_string_create_with_characters);
    reg!("_CFStringCreateWithCharactersNoCopy", cf_string_create_with_characters);
    reg!("_CFStringGetCharacters", cf_string_get_characters);
    reg!("_CFStringGetCharactersPtr", cf_string_get_characters_ptr);
    reg!("_CFStringCreateWithBytes", cf_string_create_with_bytes);
    reg!("_CFStringCreateWithBytesNoCopy", cf_string_create_with_bytes);
    reg!("_CFStringGetBytes", cf_string_get_bytes);
    reg!("_CFStringCreateWithFileSystemRepresentation", cf_string_create_with_fs_rep);
    reg!("_CFStringGetFileSystemRepresentation", cf_string_get_fs_rep);
    reg!("_CFStringCreateMutable", cf_string_create_mutable);
    reg!("_CFStringCreateMutableCopy", cf_string_create_mutable_copy);
    reg!("_CFStringAppend", cf_string_append);
    reg!("_CFStringInsert", cf_string_insert);
    reg!("_CFStringCompare", cf_string_compare);
    reg!("_CFStringCompareWithOptions", cf_string_compare_with_options);
    reg!("_CFStringHasSuffix", cf_string_has_suffix);
    reg!("_CFStringGetSystemEncoding", cf_string_get_system_encoding);
    reg!("_CFStringNormalize", cf_string_normalize);
    reg!("_CFCopyDescription", cf_copy_description);
    reg!("_CFCopyTypeIDDescription", cf_copy_type_id_description);
    reg!("_CFDateGetTypeID", cf_date_get_type_id);
    reg!("_CFDateCreate", cf_date_create);
    reg!("_CFDateGetAbsoluteTime", cf_date_get_absolute_time);
    reg!("_CFNotificationCenterGetLocalCenter", cf_notification_center_get);
    reg!("_CFNotificationCenterGetDistributedCenter", cf_notification_center_get);
    reg!("_CFNotificationCenterAddObserver", cf_run_loop_noop);
    reg!("_CFNotificationCenterRemoveEveryObserver", cf_run_loop_noop);
    reg!("_CFRunLoopCopyCurrentMode", cf_run_loop_copy_current_mode);
    reg!("_CFRunLoopRemoveObserver", cf_run_loop_remove_observer);
    reg!("_CFRunLoopTimerSetTolerance", cf_run_loop_noop);
    reg!("_CFMachPortInvalidate", cf_run_loop_noop);
    reg!("_CFMachPortCreateRunLoopSource", cf_run_loop_create_obj);
    reg!("_CFPropertyListCreateData", cf_return_null);
    reg!("_CFPropertyListCreateWithData", cf_return_null);
    reg!("_CFPropertyListCreateFromXMLData", cf_return_null);
    reg!("_CFLocaleCopyCurrent", cf_locale_copy_current);
    reg!("_CFLocaleGetSystem", cf_locale_copy_current);
    reg!("_CFLocaleGetIdentifier", cf_locale_get_identifier);
    reg!("_CFLocaleGetValue", cf_locale_get_value);
    reg!("_CFLocaleCopyPreferredLanguages", cf_locale_copy_preferred_languages);
    reg!("_CFTimeZoneCopySystem", cf_timezone_copy_system);
    reg!("_CFTimeZoneCopyDefault", cf_timezone_copy_system);
    reg!("_CFTimeZoneGetName", cf_timezone_get_name);
    reg!("_CFNumberFormatterCreate", cf_return_null);
    reg!("_CFNumberFormatterCopyProperty", cf_return_null);
    reg!("_CFNumberFormatterSetProperty", cf_run_loop_noop);
    reg!("_CFNumberFormatterGetFormat", cf_return_null);
    reg!("_CFNumberFormatterCreateStringWithValue", cf_number_formatter_create_string_with_value);
    reg!("_CFNumberFormatterCreateStringWithNumber", cf_empty_string);
    reg!("_CFDateFormatterCreate", cf_return_null);
    reg!("_CFDateFormatterGetFormat", cf_return_null);
    reg!("_CFDateFormatterCopyProperty", cf_return_null);
    reg!("_CFDateFormatterCreateStringWithDate", cf_empty_string);
    reg!("_CFCalendarCreateWithIdentifier", cf_return_null);
    reg!("_CFCalendarCopyCurrent", cf_return_null);
    reg!("_CFCalendarGetFirstWeekday", cf_return_one_isize);
    reg!("_CFBundleGetMainBundle", cf_bundle_get_main_bundle);
    reg!("_CFBundleCreate", cf_bundle_create);
    reg!("_CFBundleLoadExecutable", cf_bundle_load_executable);
    reg!("_CFBundleIsExecutableLoaded", cf_bundle_is_executable_loaded);
    reg!("_CFBundleUnloadExecutable", cf_run_loop_noop);
    reg!("_CFBundleGetFunctionPointerForName", cf_bundle_get_function_pointer_for_name);
    reg!("_CFBundleGetDataPointerForName", cf_bundle_get_function_pointer_for_name);
    reg!("_CFBundleGetBundleWithIdentifier", cf_bundle_get_bundle_with_identifier);
    reg!("_CFBundleGetIdentifier", cf_bundle_get_identifier);
    reg!("_CFBundleGetPlugIn", cf_plugin_get_bundle);
    reg!("_CFPlugInCreate", cf_bundle_create);
    reg!("_CFPlugInGetBundle", cf_plugin_get_bundle);
    reg!("_CFPlugInFindFactoriesForPlugInTypeInPlugIn", cf_plugin_find_factories);
    reg!("_CFPlugInInstanceCreate", cf_return_null);

    // CoreServices UnicodeUtilities / FSEvents / DNSService
    reg!("_LocaleRefFromLocaleString", locale_ref_from_locale_string);
    reg!("_UCCreateCollator", uc_create_collator);
    reg!("_UCCompareText", uc_compare_text);
    reg!("_UCCompareTextDefault", uc_compare_text);
    reg!("_UCDisposeCollator", uc_dispose_collator);
    reg!("_UCKeyTranslate", uc_key_translate);
    reg!("_FSEventStreamCreate", cf_return_null);
    reg!("_FSEventStreamScheduleWithRunLoop", cf_run_loop_noop);
    reg!("_FSEventStreamSetDispatchQueue", cf_run_loop_noop);
    reg!("_FSEventStreamStart", cf_return_zero_u8);
    reg!("_FSEventStreamStop", cf_run_loop_noop);
    reg!("_FSEventStreamInvalidate", cf_run_loop_noop);
    reg!("_FSEventStreamRelease", cf_run_loop_noop);
    reg!("_FSEventStreamFlushSync", cf_run_loop_noop);
    reg!("_CFBundleCopyBundleURL", cf_bundle_copy_bundle_url);
    reg!("_CFBundleCopyBuiltInPlugInsURL", cf_bundle_copy_builtin_plugins_url);
    reg!("_CFBundleCopyExecutableURL", cf_bundle_copy_executable_url);
    reg!("_CFBundleCopyResourcesDirectoryURL", cf_bundle_copy_resources_url);
    reg!("_CFBundleCopyResourceURL", cf_return_null);
    reg!("_CFBundleCopyInfoDictionaryForURL", cf_bundle_copy_info_dictionary_in_directory);
    reg!("_CFBundleCopyInfoDictionaryInDirectory", cf_bundle_copy_info_dictionary_in_directory);
    reg!("_CFBundleGetPackageInfoInDirectory", cf_return_zero_u8);
    reg!("_CFBundleGetValueForInfoDictionaryKey", cf_bundle_get_value_for_info_key);
    reg!("_CFURLCopyAbsoluteURL", cf_url_copy_absolute_url);
    reg!("_CFURLCopyFileSystemPath", cf_url_copy_file_system_path);
    reg!("_CFURLGetFileSystemRepresentation", cf_url_get_file_system_representation);
    reg!("_CFURLCreateFromFileSystemRepresentation", cf_url_create_from_fs_rep);
    reg!("_CFURLCreateWithString", cf_return_null);
    reg!("_CFURLGetString", cf_url_get_string);
    reg!("_CFURLCopyResourcePropertiesForKeys", cf_return_null);
    reg!("_CFURLCopyResourcePropertyForKey", cf_return_zero_u8);
    reg!("_CFURLCreateBookmarkDataFromFile", cf_return_null);
    reg!("_CFURLCreateByResolvingBookmarkData", cf_return_null);
    reg!("_CFURLEnumeratorCreateForMountedVolumes", cf_url_enumerator_create_for_mounted_volumes);
    reg!("_CFURLEnumeratorGetNextURL", cf_url_enumerator_get_next_url);
    reg!("_CFDataCreate", cf_data_create);
    reg!("_CFDataCreateWithBytesNoCopy", cf_data_create_with_bytes_nocopy);
    reg!("_CFDataCreateMutable", cf_data_create_mutable);
    reg!("_CFDataAppendBytes", cf_data_append_bytes);
    reg!("_CFDataGetLength", cf_data_get_length);
    reg!("_CFDataGetBytePtr", cf_data_get_byte_ptr);
    reg!("_CFDataGetBytes", cf_data_get_bytes);
    reg!("_CFDataGetMutableBytePtr", cf_data_get_mutable_byte_ptr);
    reg!("_CFArrayCreate", cf_array_create);
    reg!("_CFArrayGetCount", cf_array_get_count);
    reg!("_CFArrayGetValueAtIndex", cf_array_get_value_at_index);
    reg!("_CFArrayAppendValue", cf_array_append_value);
    reg!("_CFArrayAppendArray", cf_array_append_array);
    reg!("_CFArrayContainsValue", cf_array_contains_value);
    reg!("_CFDictionaryCreate", cf_dictionary_create);
    reg!("_CFDictionaryCreateMutable", cf_dictionary_create_mutable);
    reg!("_CFDictionarySetValue", cf_dictionary_set_value);
    reg!("_CFDictionaryAddValue", cf_dictionary_add_value);
    reg!("_CFDictionaryGetKeysAndValues", cf_dictionary_get_keys_and_values);
    reg!("_CFDictionaryGetValue", cf_dictionary_get_value);
    reg!("_CFDictionaryContainsKey", cf_dictionary_contains_key);
    reg!("_CFDictionaryGetCount", cf_dictionary_get_count);
    reg!("_CFDictionaryRemoveValue", cf_dictionary_remove_value);
    reg!("_CFDictionaryGetValueIfPresent", cf_dictionary_get_value_if_present);
    reg!("_kCFTypeDictionaryKeyCallBacks", &raw const K_CF_TYPE_DICT_KEY_CBS);
    reg!("_kCFTypeDictionaryValueCallBacks", &raw const K_CF_TYPE_DICT_VAL_CBS);
    reg!("_kCFTypeArrayCallBacks", &raw const K_CF_TYPE_ARRAY_CBS);
    reg!("_CFNumberCreate", cf_number_create);
    reg!("_CFNumberGetValue", cf_number_get_value);
    reg!("_CFNumberIsFloatType", cf_number_is_float_type);
    reg!("_CFNumberGetType", cf_number_get_type);
    reg!("_CFUUIDCreate", cf_uuid_create);
    reg!("_CFUUIDGetUUIDBytes", cf_uuid_get_uuid_bytes);
    reg!("_CFUUIDCreateString", cf_uuid_create_string);
    reg!("_CFAllocatorAllocate", cf_allocator_allocate);
    reg!("_CFAllocatorDeallocate", cf_allocator_deallocate);
    reg!("_CFArrayExchangeValuesAtIndices", cf_array_exchange_values_at_indices);
    reg!("_CFStringCreateWithFormat", cf_string_create_with_format);
    reg!("_CFMessagePortCreateLocal", cf_run_loop_create_obj);
    reg!("_CFMessagePortCreateRemote", cf_return_null);
    reg!("_CFMessagePortInvalidate", cf_run_loop_noop);
    reg!("_CFMessagePortIsValid", cf_return_zero_isize);
    reg!("_CFMessagePortSendRequest", cf_message_port_send_request);
    reg!("_CFMessagePortSetDispatchQueue", cf_run_loop_noop);
    reg!("_LSCopyApplicationURLsForURL", cf_return_null);
    reg!("_UTCreateStringForOSType", ut_create_string_for_ostype);
    // Security (Authorization, SecureTransport SSL, SecCode/SecItem/SecKey)
    reg!("_AuthorizationRightGet", auth_right_get);
    reg!("_AuthorizationRightSet", cf_return_param_err);
    reg!("_SSLCreateContext", ssl_create_context);
    reg!("_SSLClose", cf_return_zero_isize);
    reg!("_SSLCopyPeerTrust", ssl_copy_peer_trust);
    reg!("_SSLGetBufferedReadSize", ssl_get_buffered_read_size);
    reg!("_SSLHandshake", cf_return_param_err);
    reg!("_SSLRead", ssl_read_write);
    reg!("_SSLWrite", ssl_read_write);
    reg!("_SSLSetALPNProtocols", cf_return_zero_isize);
    reg!("_SSLSetCertificate", cf_return_zero_isize);
    reg!("_SSLSetConnection", cf_return_zero_isize);
    reg!("_SSLSetDiffieHellmanParams", cf_return_zero_isize);
    reg!("_SSLSetEnabledCiphers", cf_return_zero_isize);
    reg!("_SSLSetIOFuncs", cf_return_zero_isize);
    reg!("_SSLSetPeerDomainName", cf_return_zero_isize);
    reg!("_SSLSetPeerID", cf_return_zero_isize);
    reg!("_SSLSetProtocolVersionMax", cf_return_zero_isize);
    reg!("_SSLSetProtocolVersionMin", cf_return_zero_isize);
    reg!("_SSLSetSessionOption", cf_return_zero_isize);
    reg!("_SecCodeCopyDesignatedRequirement", sec_out_ptr_arg3_err);
    reg!("_SecCodeCopySigningInformation", sec_out_ptr_arg3_err);
    reg!("_SecRequirementCopyString", sec_out_ptr_arg3_err);
    reg!("_SecItemImport", sec_item_import);
    reg!("_SecKeyCreateDecryptedData", sec_key_create_decrypted_data);
    // DiskArbitration
    reg!("_DAApprovalSessionCreate", cf_run_loop_create_obj);
    reg!("_DAApprovalSessionScheduleWithRunLoop", cf_run_loop_noop);
    reg!("_DAApprovalSessionUnscheduleFromRunLoop", cf_run_loop_noop);
    reg!("_DADiskCopyDescription", cf_return_null);
    reg!("_DADiskCopyWholeDisk", cf_return_null);
    reg!("_DADiskCreateFromVolumePath", cf_return_null);
    reg!("_DADissenterCreate", cf_run_loop_create_obj);
    reg!("_DARegisterDiskEjectApprovalCallback", cf_run_loop_noop);
    reg!("_DARegisterDiskUnmountApprovalCallback", cf_run_loop_noop);
    reg!("_DAUnregisterApprovalCallback", cf_run_loop_noop);
    // ServiceManagement
    reg!("_SMJobRemove", sm_job_noop);
    reg!("_SMJobSubmit", sm_job_noop);
    reg!("_kCFAbsoluteTimeIntervalSince1970", &raw const K_CF_ABSOLUTE_TIME_INTERVAL_SINCE_1970);

    // FSEvents, SystemConfiguration, CFNetwork, LaunchServices & UTType shims
    reg!("_FSEventsGetCurrentEventId", fs_events_get_current_event_id);
    reg!("_FSEventStreamGetLatestEventId", cf_return_zero_isize);
    reg!("__CSCheckFixDisable", cf_run_loop_noop);
    reg!("__LSSetApplicationLaunchServicesServerConnectionStatus", cf_return_zero_isize);
    reg!("_LSOpenFromURLSpec", cf_return_zero_isize);
    reg!("_LSSharedFileListCreate", cf_return_null);
    reg!("_LSSharedFileListCopySnapshot", cf_return_null);
    reg!("_LSSharedFileListInsertItemURL", cf_return_null);
    reg!("_LSSharedFileListItemCopyProperty", cf_return_null);
    reg!("_LSSharedFileListItemCopyResolvedURL", cf_return_param_err);
    reg!("_LSSharedFileListItemRemove", cf_return_zero_isize);
    reg!("_MDItemCreate", cf_return_null);
    reg!("_UCGetCollationKey", cf_return_zero_isize);
    reg!("_UCCompareCollationKeys", cf_return_zero_isize);
    reg!("_SCDynamicStoreCreate", cf_run_loop_create_obj);
    reg!("_SCDynamicStoreCreateRunLoopSource", cf_run_loop_create_obj);
    reg!("_SCDynamicStoreSetNotificationKeys", cf_return_one_isize);
    reg!("_SCDynamicStoreSetDispatchQueue", cf_return_one_isize);
    reg!("_SCDynamicStoreCopyConsoleUser", sc_dynamic_store_copy_console_user);
    reg!("_SCDynamicStoreCopyComputerName", sc_dynamic_store_copy_computer_name);
    reg!("_SCDynamicStoreCopyValue", cf_return_null);
    reg!("_SCDynamicStoreCopyProxies", cf_network_copy_system_proxy_settings);
    reg!("_SCDynamicStoreKeyCreateNetworkGlobalEntity", sc_dynamic_store_key_create_network_global_entity);
    reg!("_SCDynamicStoreKeyCreateProxies", sc_dynamic_store_key_create_proxies);
    reg!("_SCError", cf_return_zero_isize);
    reg!("_SCErrorString", sc_error_string);
    reg!("_SCNetworkReachabilityCreateWithAddress", cf_run_loop_create_obj);
    reg!("_SCNetworkReachabilityCreateWithAddressPair", cf_run_loop_create_obj);
    reg!("_SCNetworkReachabilityCreateWithName", cf_run_loop_create_obj);
    reg!("_SCNetworkReachabilityGetFlags", sc_network_reachability_get_flags);
    reg!("_SCNetworkReachabilitySetCallback", cf_return_one_isize);
    reg!("_SCNetworkReachabilitySetDispatchQueue", cf_return_one_isize);
    reg!("_SCNetworkReachabilityScheduleWithRunLoop", cf_return_one_isize);
    reg!("_SCNetworkReachabilityUnscheduleFromRunLoop", cf_return_one_isize);
    reg!("_CFArrayCreateCopy", cf_array_create_copy);
    reg!("_CFArrayCreateMutableCopy", cf_array_create_mutable_copy);
    reg!("_CFArrayInsertValueAtIndex", cf_array_insert_value_at_index);
    reg!("_CFArrayRemoveValueAtIndex", cf_array_remove_value_at_index);
    reg!("_CFArrayRemoveAllValues", cf_array_remove_all_values);
    reg!("_CFArrayReplaceValues", cf_array_replace_values);
    reg!("_CFArrayApplyFunction", cf_array_apply_function);
    reg!("_kCFTypeSetCallBacks", &raw const K_CF_TYPE_SET_CBS);
    reg!("_CFSetGetTypeID", cf_set_get_type_id);
    reg!("_CFSetCreate", cf_set_create);
    reg!("_CFSetCreateMutable", cf_set_create_mutable);
    reg!("_CFSetAddValue", cf_set_add_value);
    reg!("_CFSetGetCount", cf_set_get_count);
    reg!("_CFSetGetValues", cf_set_get_values);
    reg!("_CFErrorGetTypeID", cf_error_get_type_id);
    reg!("_CFNullGetTypeID", cf_null_get_type_id);
    reg!("_CFBagGetTypeID", cf_bag_get_type_id);
    reg!("_CFErrorGetCode", cf_return_zero_isize);
    reg!("_CFErrorGetDomain", cf_error_get_domain);
    reg!("_CFErrorCopyDescription", cf_error_copy_description);
    reg!("_CFErrorCopyUserInfo", cf_error_copy_user_info);
    reg!("_CFStringGetCharacterAtIndex", cf_string_get_character_at_index);
    reg!("_CFStringGetMaximumSizeOfFileSystemRepresentation", cf_string_get_max_fs_rep_size);
    reg!("_CFStringFindWithOptions", cf_string_find_with_options);
    reg!("_CFStringIsHyphenationAvailableForLocale", cf_return_zero_u8);
    reg!("_CFStringGetHyphenationLocationBeforeIndex", cf_return_neg_one_isize);
    reg!("_CFURLCreateWithBytes", cf_url_create_with_bytes);
    reg!("_CFBundleGetPackageInfo", cf_bundle_get_package_info);
    reg!("_CFLocaleCreate", cf_locale_create);
    reg!("_CFCharacterSetGetPredefined", cf_run_loop_create_obj);
    reg!("_CFCharacterSetCreateMutable", cf_run_loop_create_obj);
    reg!("_CFCharacterSetCreateBitmapRepresentation", cf_run_loop_create_obj);
    reg!("_CFCharacterSetAddCharactersInRange", cf_run_loop_noop);
    reg!("_CFCharacterSetAddCharactersInString", cf_run_loop_noop);
    reg!("_CFCharacterSetUnion", cf_run_loop_noop);
    reg!("_CFCharacterSetIsLongCharacterMember", cf_return_zero_u8);
    reg!("_CFNetworkCopySystemProxySettings", cf_network_copy_system_proxy_settings);
    reg!("_CFNetworkCopyProxiesForURL", cf_plugin_find_factories);
    reg!("_CFNetworkExecuteProxyAutoConfigurationURL", cf_return_null);
    reg!("_LSCopyDefaultApplicationURLForURL", cf_return_null);
    reg!("_UTTypeCreatePreferredIdentifierForTag", cf_return_null);
    reg!("_UTTypeConformsTo", cf_return_zero_u8);
    reg!("_SecTrustSettingsCopyCertificates", sec_trust_settings_copy_certificates);
    reg!("_SecTrustSettingsCopyTrustSettings", sec_trust_settings_copy_trust_settings);
    reg!("_SecItemCopyMatching", sec_item_copy_matching);
    reg!("_SecItemAdd", sec_item_add);
    reg!("_SecItemDelete", sec_item_delete);
    reg!("_SecCertificateCreateWithData", sec_certificate_create_with_data);
    reg!("_SecCertificateCopyData", sec_certificate_copy_data);
    reg!("_SecCertificateGetTypeID", sec_certificate_get_type_id);
    reg!("_SecCertificateGetCLHandle", cf_return_zero_isize);
    reg!(
        "_SecCertificateCopyNormalizedIssuerSequence",
        sec_certificate_copy_normalized_issuer_sequence
    );
    reg!("_SecCertificateGetData", sec_certificate_get_data);
    reg!("_SecPolicyCopyProperties", sec_policy_copy_properties);
    reg!("_SecPolicyGetTypeID", sec_policy_get_type_id);
    reg!("_SecPolicyCreateBasicX509", cf_run_loop_create_obj);
    reg!("_SecPolicyCreateSSL", cf_run_loop_create_obj);
    reg!("_SecPolicyCreateRevocation", cf_run_loop_create_obj);
    reg!("_SecTrustCreateWithCertificates", sec_trust_create_with_certificates);
    reg!("_SecTrustSetAnchorCertificates", sec_return_success);
    reg!("_SecTrustSetAnchorCertificatesOnly", sec_return_success);
    reg!("_SecTrustSetKeychains", sec_return_success);
    reg!("_SecTrustSetOCSPResponse", sec_return_success);
    reg!("_SecTrustSetParameters", sec_return_success);
    reg!("_SecTrustSetSignedCertificateTimestamps", sec_return_success);
    reg!("_SecTrustEvaluate", sec_trust_evaluate);
    reg!("_SecTrustEvaluateWithError", sec_trust_evaluate_with_error);
    reg!("_SecTrustGetResult", sec_trust_get_result);
    reg!("_SecTrustGetCssmResultCode", sec_trust_get_cssm_result_code);
    reg!("_SecTrustCopyCertificateChain", sec_trust_copy_certificate_chain);
    reg!("_SecKeychainAddCallback", sec_return_success);
    reg!("_SecKeychainRemoveCallback", sec_return_success);
    reg!("_SecKeychainSetUserInteractionAllowed", sec_return_success);
    reg!(
        "_SecKeychainGetUserInteractionAllowed",
        sec_keychain_get_user_interaction_allowed
    );
    reg!("_SecKeychainCopySearchList", sec_keychain_copy_search_list);
    reg!("_SecKeychainOpen", sec_keychain_open);
    reg!("_SecKeychainFindGenericPassword", sec_keychain_find_generic_password);
    reg!("_SecKeychainAddGenericPassword", sec_return_success);
    reg!("_SecKeychainItemDelete", sec_return_success);
    reg!("_SecKeychainItemFreeContent", cf_run_loop_noop);
    reg!("_SecItemUpdate", sec_return_success);
    reg!("_SecTaskCreateFromSelf", cf_run_loop_create_obj);
    reg!("_SecTaskCopySigningIdentifier", sec_task_copy_signing_identifier);
    reg!("_SecTaskCopyValueForEntitlement", sec_clear_err_return_null_3);
    reg!("_SecTaskGetCodeSignStatus", cf_return_zero_isize);
    reg!("_SecAccessControlGetTypeID", sec_access_control_get_type_id);
    reg!("_SecAccessControlCreateWithFlags", cf_run_loop_create_obj);
    reg!("_SecKeyGetTypeID", sec_key_get_type_id);
    reg!("_SecKeyIsAlgorithmSupported", cf_return_zero_u8);
    reg!("_SecKeyCreateRandomKey", sec_clear_err_return_null_3);
    reg!("_SecKeyCopyPublicKey", cf_return_null);
    reg!("_SecKeyCopyExternalRepresentation", sec_clear_err_return_null_2);
    reg!("_SecKeyCreateSignature", sec_key_create_signature);
    reg!("_SecIdentityCopyCertificate", sec_return_item_not_found);
    reg!("_SecIdentityCopyPrivateKey", sec_return_item_not_found);
    reg!("_SecIdentitySearchCreate", sec_return_item_not_found);
    reg!("_SecIdentitySearchCopyNext", sec_return_item_not_found);
    reg!("_SecIdentityCopyPreferred", cf_return_null);
    reg!("_AuthorizationCreate", sec_authorization_denied);
    reg!("_AuthorizationCopyRights", sec_authorization_denied);
    reg!("_AuthorizationExecuteWithPrivileges", sec_authorization_denied);
    reg!("_AuthorizationFree", sec_return_success);
    reg!("_CSSM_CL_CertCache", sec_return_success);
    reg!("_CSSM_CL_CertAbortCache", sec_return_success);
    reg!("_CSSM_CL_CertAbortQuery", sec_return_success);
    reg!("_CSSM_CL_CertGetFirstCachedFieldValue", cssm_cl_fail);
    reg!("_CSSM_CL_FreeFieldValue", sec_return_success);
    reg!("_CSSMOID_ECDSA_WithSHA1", &raw const CSSM_OID_STUB);
    reg!("_CSSMOID_MD2WithRSA", &raw const CSSM_OID_STUB);
    reg!("_CSSMOID_MD4WithRSA", &raw const CSSM_OID_STUB);
    reg!("_CSSMOID_MD5WithRSA", &raw const CSSM_OID_STUB);
    reg!("_CSSMOID_SHA1WithDSA", &raw const CSSM_OID_STUB);
    reg!("_CSSMOID_SHA1WithDSA_CMS", &raw const CSSM_OID_STUB);
    reg!("_CSSMOID_SHA1WithDSA_JDK", &raw const CSSM_OID_STUB);
    reg!("_CSSMOID_SHA1WithRSA", &raw const CSSM_OID_STUB);
    reg!("_CSSMOID_SHA1WithRSA_OIW", &raw const CSSM_OID_STUB);
    reg!("_CSSMOID_X509V1SerialNumber", &raw const CSSM_OID_STUB);
    reg!("_CSSMOID_X509V1SignatureAlgorithm", &raw const CSSM_OID_STUB);

    const CF_STRING_KEYS: &[(&str, &str)] = &[
        ("_kCGColorSpaceSRGB", "kCGColorSpaceSRGB"),
        ("_kCGColorSpaceExtendedLinearSRGB", "kCGColorSpaceExtendedLinearSRGB"),
        ("_kCTFontAttributeName", "NSFont"),
        ("_kCTForegroundColorAttributeName", "CTForegroundColor"),
        ("_kCFLocaleLanguageCode", "kCFLocaleLanguageCodeKey"),
        ("_kCFLocaleCountryCode", "kCFLocaleCountryCodeKey"),
        ("_kCFLocaleScriptCode", "kCFLocaleScriptCodeKey"),
        ("_kCFLocaleDecimalSeparator", "kCFLocaleDecimalSeparatorKey"),
        ("_kCFLocaleGroupingSeparator", "kCFLocaleGroupingSeparatorKey"),
        ("_kCFLocaleCurrencySymbol", "kCFLocaleCurrencySymbolKey"),
        ("_kCFLocaleCurrencyCode", "kCFLocaleCurrencyCodeKey"),
        ("_kCFLocaleMeasurementSystem", "kCFLocaleMeasurementSystemKey"),
        ("_kCFLocaleQuotationBeginDelimiterKey", "kCFLocaleQuotationBeginDelimiterKey"),
        ("_kCFLocaleQuotationEndDelimiterKey", "kCFLocaleQuotationEndDelimiterKey"),
        ("_kCFLocaleAlternateQuotationBeginDelimiterKey", "kCFLocaleAlternateQuotationBeginDelimiterKey"),
        ("_kCFLocaleAlternateQuotationEndDelimiterKey", "kCFLocaleAlternateQuotationEndDelimiterKey"),
        ("_kCFPreferencesAnyApplication", "kCFPreferencesAnyApplication"),
        ("_kCFPreferencesCurrentApplication", "kCFPreferencesCurrentApplication"),
        ("_kCFPreferencesAnyHost", "kCFPreferencesAnyHost"),
        ("_kCFPreferencesAnyUser", "kCFPreferencesAnyUser"),
        ("_kCFPreferencesCurrentHost", "kCFPreferencesCurrentHost"),
        ("_kCFPreferencesCurrentUser", "kCFPreferencesCurrentUser"),
        ("_kCFURLIsAliasFileKey", "NSURLIsAliasFileKey"),
        ("_kCFURLIsHiddenKey", "NSURLIsHiddenKey"),
        ("_kCFURLIsPackageKey", "NSURLIsPackageKey"),
        ("_kCFURLLocalizedNameKey", "NSURLLocalizedNameKey"),
        ("_kCFURLNameKey", "NSURLNameKey"),
        ("_kCFURLVolumeAvailableCapacityKey", "NSURLVolumeAvailableCapacityKey"),
        ("_kCFURLVolumeTotalCapacityKey", "NSURLVolumeTotalCapacityKey"),
        ("_kCFURLVolumeURLKey", "NSURLVolumeURLKey"),
        ("_kUTTagClassFilenameExtension", "public.filename-extension"),
        ("_kUTTypeBundle", "com.apple.bundle"),
        ("_kUTTypeFileURL", "public.file-url"),
        ("_kUTTypeInkText", "com.apple.ink.text"),
        ("_kUTTypeTIFF", "public.tiff"),
        ("_kUTTypeVCard", "public.vcard"),
        ("_NSPasteboardNameDrag", "Apple CFPasteboard drag"),
        ("_NSPasteboardNameGeneral", "Apple CFPasteboard general"),
        ("_NSDragPboard", "Apple CFPasteboard drag"),
        ("_NSGeneralPboard", "Apple CFPasteboard general"),
        ("_kCFDateFormatterAMSymbol", "AMSymbol"),
        ("_kCFDateFormatterPMSymbol", "PMSymbol"),
        ("_kCFDateFormatterMonthSymbols", "monthSymbols"),
        ("_kCFDateFormatterShortMonthSymbols", "shortMonthSymbols"),
        ("_kCFDateFormatterStandaloneMonthSymbols", "standaloneMonthSymbols"),
        ("_kCFDateFormatterShortStandaloneMonthSymbols", "shortStandaloneMonthSymbols"),
        ("_kCFDateFormatterVeryShortMonthSymbols", "veryShortMonthSymbols"),
        ("_kCFDateFormatterVeryShortStandaloneMonthSymbols", "veryShortStandaloneMonthSymbols"),
        ("_kCFDateFormatterWeekdaySymbols", "weekdaySymbols"),
        ("_kCFDateFormatterShortWeekdaySymbols", "shortWeekdaySymbols"),
        ("_kCFDateFormatterStandaloneWeekdaySymbols", "standaloneWeekdaySymbols"),
        ("_kCFDateFormatterShortStandaloneWeekdaySymbols", "shortStandaloneWeekdaySymbols"),
        ("_kCFDateFormatterVeryShortWeekdaySymbols", "veryShortWeekdaySymbols"),
        ("_kCFDateFormatterVeryShortStandaloneWeekdaySymbols", "veryShortStandaloneWeekdaySymbols"),
        ("_kCFNumberFormatterCurrencySymbol", "currencySymbol"),
        ("_kCFNetworkProxiesExceptionsList", "ExceptionsList"),
        ("_kCFNetworkProxiesExcludeSimpleHostnames", "ExcludeSimpleHostnames"),
        ("_kCFNetworkProxiesFTPEnable", "FTPEnable"),
        ("_kCFNetworkProxiesFTPPort", "FTPPort"),
        ("_kCFNetworkProxiesFTPProxy", "FTPProxy"),
        ("_kCFNetworkProxiesHTTPEnable", "HTTPEnable"),
        ("_kCFNetworkProxiesHTTPPort", "HTTPPort"),
        ("_kCFNetworkProxiesHTTPProxy", "HTTPProxy"),
        ("_kCFNetworkProxiesHTTPSEnable", "HTTPSEnable"),
        ("_kCFNetworkProxiesHTTPSPort", "HTTPSPort"),
        ("_kCFNetworkProxiesHTTPSProxy", "HTTPSProxy"),
        ("_kCFNetworkProxiesProxyAutoConfigEnable", "ProxyAutoConfigEnable"),
        ("_kCFNetworkProxiesProxyAutoConfigURLString", "ProxyAutoConfigURLString"),
        ("_kCFNetworkProxiesSOCKSEnable", "SOCKSEnable"),
        ("_kCFNetworkProxiesSOCKSPort", "SOCKSPort"),
        ("_kCFNetworkProxiesSOCKSProxy", "SOCKSProxy"),
        ("_kCFProxyHostNameKey", "kCFProxyHostNameKey"),
        ("_kCFProxyPasswordKey", "kCFProxyPasswordKey"),
        ("_kCFProxyPortNumberKey", "kCFProxyPortNumberKey"),
        ("_kCFProxyTypeFTP", "kCFProxyTypeFTP"),
        ("_kCFProxyTypeHTTP", "kCFProxyTypeHTTP"),
        ("_kCFProxyTypeHTTPS", "kCFProxyTypeHTTPS"),
        ("_kCFProxyTypeKey", "kCFProxyTypeKey"),
        ("_kCFProxyTypeNone", "kCFProxyTypeNone"),
        ("_kCFProxyTypeSOCKS", "kCFProxyTypeSOCKS"),
        ("_kCFProxyUsernameKey", "kCFProxyUsernameKey"),
        ("_NSWindowDidBecomeKeyNotification", "NSWindowDidBecomeKeyNotification"),
        ("_NSWindowDidResignKeyNotification", "NSWindowDidResignKeyNotification"),
        ("_NSWindowDidBecomeMainNotification", "NSWindowDidBecomeMainNotification"),
        ("_NSWindowDidResignMainNotification", "NSWindowDidResignMainNotification"),
        ("_NSWindowWillCloseNotification", "NSWindowWillCloseNotification"),
        ("_NSWindowDidResizeNotification", "NSWindowDidResizeNotification"),
        ("_NSWindowDidMoveNotification", "NSWindowDidMoveNotification"),
        ("_NSWindowDidChangeScreenNotification", "NSWindowDidChangeScreenNotification"),
        ("_NSWindowDidChangeBackingPropertiesNotification", "NSWindowDidChangeBackingPropertiesNotification"),
        ("_NSApplicationDidFinishLaunchingNotification", "NSApplicationDidFinishLaunchingNotification"),
        ("_NSApplicationWillBecomeActiveNotification", "NSApplicationWillBecomeActiveNotification"),
        ("_NSApplicationDidBecomeActiveNotification", "NSApplicationDidBecomeActiveNotification"),
        ("_NSApplicationWillResignActiveNotification", "NSApplicationWillResignActiveNotification"),
        ("_NSApplicationDidResignActiveNotification", "NSApplicationDidResignActiveNotification"),
        ("_NSViewFrameDidChangeNotification", "NSViewFrameDidChangeNotification"),
        ("_kSecAttrAccount", "acct"),
        ("_kSecAttrProtocol", "ptcl"),
        ("_kSecAttrProtocolFTPProxy", "ftpx"),
        ("_kSecAttrProtocolHTTPProxy", "htpx"),
        ("_kSecAttrProtocolHTTPSProxy", "htsx"),
        ("_kSecAttrServer", "srvr"),
        ("_kSecAttrService", "svce"),
        ("_kSecClass", "class"),
        ("_kSecClassInternetPassword", "inet"),
        ("_kSecPolicyAppleSSL", "1.2.840.113635.100.1.3"),
        ("_kSecPolicyClient", "client"),
        ("_kSecPolicyOid", "SecPolicyOid"),
        ("_kSecReturnAttributes", "r_Attributes"),
        ("_kSecReturnData", "r_Data"),
        ("_kSecValueData", "v_Data"),
        ("_kCAFilterLinear", "linear"),
        ("_kCAFilterNearest", "nearest"),
        ("_kCAGravityTopLeft", "topLeft"),
        ("_kCATransactionDisableActions", "disableActions"),
        ("_kIOSurfacePlaneBytesPerElement", "IOSurfacePlaneBytesPerElement"),
        ("_kIOSurfacePlaneBytesPerRow", "IOSurfacePlaneBytesPerRow"),
        ("_kIOSurfacePlaneHeight", "IOSurfacePlaneHeight"),
        ("_kIOSurfacePlaneInfo", "IOSurfacePlaneInfo"),
        ("_kIOSurfacePlaneOffset", "IOSurfacePlaneOffset"),
        ("_kIOSurfacePlaneSize", "IOSurfacePlaneSize"),
        ("_kIOSurfacePlaneWidth", "IOSurfacePlaneWidth"),
        ("_kCGColorSpaceDisplayP3", "kCGColorSpaceDisplayP3"),
        ("_kCGColorSpaceExtendedSRGB", "kCGColorSpaceExtendedSRGB"),
        ("_kCGColorSpaceGenericRGB", "kCGColorSpaceGenericRGB"),
        ("_kCGColorSpaceITUR_2100_HLG", "kCGColorSpaceITUR_2100_HLG"),
        ("_kCGColorSpaceITUR_2100_PQ", "kCGColorSpaceITUR_2100_PQ"),
        ("_kCGDisplayStreamShowCursor", "kCGDisplayStreamShowCursor"),
        ("_kCGWindowBounds", "kCGWindowBounds"),
        ("_kCGWindowIsOnscreen", "kCGWindowIsOnscreen"),
        ("_kCGWindowLayer", "kCGWindowLayer"),
        ("_kCGWindowName", "kCGWindowName"),
        ("_kCGWindowNumber", "kCGWindowNumber"),
        ("_kCGWindowOwnerName", "kCGWindowOwnerName"),
        ("_kCGWindowOwnerPID", "kCGWindowOwnerPID"),
        ("_kSCDynamicStoreDomainState", "State:"),
        ("_kSCEntNetIPv4", "IPv4"),
        ("_kSCEntNetIPv6", "IPv6"),
        ("_kSCEntNetInterface", "Interface"),
        ("_kSCPropNetProxiesExceptionsList", "ExceptionsList"),
        ("_kSCPropNetProxiesExcludeSimpleHostnames", "ExcludeSimpleHostnames"),
        ("_kSCPropNetProxiesFTPEnable", "FTPEnable"),
        ("_kSCPropNetProxiesFTPPort", "FTPPort"),
        ("_kSCPropNetProxiesFTPProxy", "FTPProxy"),
        ("_kSCPropNetProxiesHTTPEnable", "HTTPEnable"),
        ("_kSCPropNetProxiesHTTPPort", "HTTPPort"),
        ("_kSCPropNetProxiesHTTPProxy", "HTTPProxy"),
        ("_kSCPropNetProxiesHTTPSEnable", "HTTPSEnable"),
        ("_kSCPropNetProxiesHTTPSPort", "HTTPSPort"),
        ("_kSCPropNetProxiesHTTPSProxy", "HTTPSProxy"),
        ("_kSCPropNetProxiesProxyAutoConfigEnable", "ProxyAutoConfigEnable"),
        ("_kSCPropNetProxiesProxyAutoConfigURLString", "ProxyAutoConfigURLString"),
        ("_kSCPropNetProxiesProxyAutoDiscoveryEnable", "ProxyAutoDiscoveryEnable"),
        ("_kSCPropNetProxiesSOCKSEnable", "SOCKSEnable"),
        ("_kSCPropNetProxiesSOCKSPort", "SOCKSPort"),
        ("_kSCPropNetProxiesSOCKSProxy", "SOCKSProxy"),
        ("__kCFSystemVersionProductNameKey", "ProductName"),
        ("__kCFSystemVersionProductVersionKey", "ProductVersion"),
        ("__kCFSystemVersionBuildVersionKey", "ProductBuildVersion"),
        ("__kCFSystemVersionProductVersionExtraKey", "ProductVersionExtra"),
        ("_kCFErrorDescriptionKey", "NSLocalizedDescription"),
        ("_NSDefaultRunLoopMode", "kCFRunLoopDefaultMode"),
        ("_NSCalendarIdentifierGregorian", "gregorian"),
        ("_NSLocaleCountryCode", "kCFLocaleCountryCodeKey"),
        ("_NSLocaleLanguageCode", "kCFLocaleLanguageCodeKey"),
        ("_NSCurrentLocaleDidChangeNotification", "kCFLocaleCurrentLocaleDidChangeNotification"),
        ("_NSSystemTimeZoneDidChangeNotification", "NSSystemTimeZoneDidChangeNotification"),
        ("_NSURLContentTypeKey", "NSURLContentTypeKey"),
        ("_NSURLFileSizeKey", "NSURLFileSizeKey"),
        ("_NSURLHasHiddenExtensionKey", "NSURLHasHiddenExtensionKey"),
        ("_NSURLIsExcludedFromBackupKey", "NSURLIsExcludedFromBackupKey"),
        ("_NSURLLocalizedNameKey", "NSURLLocalizedNameKey"),
        ("_NSURLQuarantinePropertiesKey", "NSURLQuarantinePropertiesKey"),
        ("_NSArgumentDomain", "NSArgumentDomain"),
        ("_NSCocoaErrorDomain", "NSCocoaErrorDomain"),
        ("_NSOSStatusErrorDomain", "NSOSStatusErrorDomain"),
        ("_NSKeyValueChangeNewKey", "new"),
        ("_NSLocalizedDescriptionKey", "NSLocalizedDescription"),
        ("_NSProcessInfoThermalStateDidChangeNotification", "NSProcessInfoThermalStateDidChangeNotification"),
        ("_kLSQuarantineDataURLKey", "LSQuarantineDataURL"),
        ("_kLSQuarantineOriginURLKey", "LSQuarantineOriginURL"),
        ("_kLSQuarantineTypeKey", "LSQuarantineType"),
        ("_kLSQuarantineTypeOtherDownload", "LSQuarantineTypeOtherDownload"),
        ("_kLSQuarantineTypeWebDownload", "LSQuarantineTypeWebDownload"),
        ("_kMDItemWhereFroms", "kMDItemWhereFroms"),
        ("_kLSSharedFileListLoginItemHidden", "com.apple.LSSharedFileList.LoginItemHidden"),
        ("_kLSSharedFileListSessionLoginItems", "com.apple.LSSharedFileList.SessionLoginItems"),
        ("_kLSSharedFileListItemLast", "kLSSharedFileListItemLast"),
        ("_kTISPropertyInputSourceID", "TISPropertyInputSourceID"),
        (
            "_kMACaptionAppearanceSettingsChangedNotification",
            "MACaptionAppearanceSettingsChangedNotification",
        ),
        ("_kCTFontCollectionRemoveDuplicatesOption", "NSCTFontCollectionRemoveDuplicatesOption"),
        ("_kCTFontFamilyNameKey", "NSFontFamilyAttribute"),
        ("_kCTFontFormatAttribute", "NSCTFontFormatAttribute"),
        (
            "_kCTFontManagerRegisteredFontsChangedNotification",
            "CTFontManagerRegisteredFontsChangedNotification",
        ),
        ("_kCTFontVariationAttribute", "NSCTFontVariationAttribute"),
        ("_kCTFontVariationAxisDefaultValueKey", "NSCTFontVariationAxisDefaultValue"),
        ("_kCTFontVariationAxisIdentifierKey", "NSCTFontVariationAxisIdentifier"),
        ("_kCTFontVariationAxisMaximumValueKey", "NSCTFontVariationAxisMaximumValue"),
        ("_kCTFontVariationAxisMinimumValueKey", "NSCTFontVariationAxisMinimumValue"),
        ("_kCTFontWidthTrait", "NSCTFontWidthTrait"),
        ("_kSecAttrAccessControl", "accc"),
        ("_kSecAttrAccessGroup", "agrp"),
        ("_kSecAttrAccessibleWhenUnlockedThisDeviceOnly", "aku"),
        ("_kSecAttrApplicationLabel", "klbl"),
        ("_kSecAttrApplicationTag", "atag"),
        ("_kSecAttrCanSign", "sign"),
        ("_kSecAttrCreationDate", "cdat"),
        ("_kSecAttrIsPermanent", "perm"),
        ("_kSecAttrKeySizeInBits", "bsiz"),
        ("_kSecAttrKeyType", "type"),
        ("_kSecAttrKeyTypeECSECPrimeRandom", "73"),
        ("_kSecAttrLabel", "labl"),
        ("_kSecAttrSubject", "subj"),
        ("_kSecAttrSynchronizable", "sync"),
        ("_kSecAttrTokenID", "tkid"),
        ("_kSecAttrTokenIDSecureEnclave", "com.apple.setoken"),
        ("_kSecClassCertificate", "cert"),
        ("_kSecClassIdentity", "idnt"),
        ("_kSecClassKey", "keys"),
        ("_kSecKeyAlgorithmECDSASignatureDigestX962SHA1", "algid:sign:ECDSA:digest-X962:SHA1"),
        ("_kSecKeyAlgorithmECDSASignatureDigestX962SHA256", "algid:sign:ECDSA:digest-X962:SHA256"),
        ("_kSecKeyAlgorithmECDSASignatureDigestX962SHA384", "algid:sign:ECDSA:digest-X962:SHA384"),
        ("_kSecKeyAlgorithmECDSASignatureDigestX962SHA512", "algid:sign:ECDSA:digest-X962:SHA512"),
        ("_kSecKeyAlgorithmECDSASignatureMessageX962SHA256", "algid:sign:ECDSA:message-X962:SHA256"),
        ("_kSecKeyAlgorithmRSASignatureDigestPKCS1v15SHA1", "algid:sign:RSA:digest-PKCS1v15:SHA1"),
        ("_kSecKeyAlgorithmRSASignatureDigestPKCS1v15SHA256", "algid:sign:RSA:digest-PKCS1v15:SHA256"),
        ("_kSecKeyAlgorithmRSASignatureDigestPKCS1v15SHA384", "algid:sign:RSA:digest-PKCS1v15:SHA384"),
        ("_kSecKeyAlgorithmRSASignatureDigestPKCS1v15SHA512", "algid:sign:RSA:digest-PKCS1v15:SHA512"),
        ("_kSecKeyAlgorithmRSASignatureDigestPSSSHA256", "algid:sign:RSA:digest-PSS:SHA256"),
        ("_kSecKeyAlgorithmRSASignatureDigestPSSSHA384", "algid:sign:RSA:digest-PSS:SHA384"),
        ("_kSecKeyAlgorithmRSASignatureDigestPSSSHA512", "algid:sign:RSA:digest-PSS:SHA512"),
        ("_kSecKeyAlgorithmRSASignatureRaw", "algid:sign:RSA:raw"),
        ("_kSecMatchLimit", "m_Limit"),
        ("_kSecMatchLimitAll", "m_LimitAll"),
        ("_kSecMatchSearchList", "m_MatchSearchList"),
        ("_kSecPrivateKeyAttrs", "private"),
        ("_kSecReturnRef", "r_Ref"),
        ("_kSecUseAuthenticationContext", "u_AuthCtx"),
        ("_kSecValueRef", "v_Ref"),
        // AppKit & CoreMIDI keys/notifications
        ("_NSAppearanceNameAqua", "NSAppearanceNameAqua"),
        ("_NSAppearanceNameDarkAqua", "NSAppearanceNameDarkAqua"),
        ("_NSDocumentTypeDocumentAttribute", "DocumentType"),
        ("_NSFontSetChangedNotification", "NSFontSetChangedNotification"),
        ("_NSHTMLTextDocumentType", "NSHTML"),
        ("_NSRTFTextDocumentType", "NSRTF"),
        ("_NSWindowDidEndLiveResizeNotification", "NSWindowDidEndLiveResizeNotification"),
        ("_NSWindowWillEnterFullScreenNotification", "NSWindowWillEnterFullScreenNotification"),
        ("_NSWindowWillStartLiveResizeNotification", "NSWindowWillStartLiveResizeNotification"),
        ("_kMIDIPropertyConnectionUniqueID", "connectionUniqueID"),
        ("_kMIDIPropertyName", "name"),
    ];
    for &(sym, val) in CF_STRING_KEYS {
        s.insert(sym, leak_cf_string_cell(val));
    }

    reg!("_CFShow", cf_show);
    reg!("_CFAttributedStringGetTypeID", cf_attributed_string_get_type_id);
    reg!("_CFAttributedStringCreate", cf_attributed_string_create);
    reg!("_CFAttributedStringGetString", cf_attributed_string_get_string);
    reg!("_CFAttributedStringGetLength", cf_attributed_string_get_length);

    darwin_gui::coregraphics::set_cf_attr_bridge(darwin_gui::coregraphics::CfAttrBridge {
        read_attr_string: read_cf_attributed_string_for_coretext,
    });
}

#[cfg(test)]
pub(crate) static MAIN_RL_TEST_LOCK: Mutex<()> = Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runloop_sources_only_fire_on_owning_thread() {
        let _main_rl_guard = MAIN_RL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set_main_thread();
        let fired_tid: &'static Mutex<Option<ThreadId>> =
            Box::leak(Box::new(Mutex::new(None)));

        extern "C" fn on_perform(info: *mut c_void) {
            let slot = unsafe { &*(info as *const Mutex<Option<ThreadId>>) };
            *slot.lock().unwrap() = Some(std::thread::current().id());
        }

        let ctx = CfRunLoopSourceContext {
            version: 0,
            info: (fired_tid as *const Mutex<Option<ThreadId>>) as *mut c_void,
            retain: core::ptr::null(),
            release: core::ptr::null(),
            copy_description: core::ptr::null(),
            equal: core::ptr::null(),
            hash: core::ptr::null(),
            schedule: core::ptr::null(),
            cancel: core::ptr::null(),
            perform: Some(on_perform),
        };

        let main_rl = cf_run_loop_get_main();
        let src = cf_run_loop_source_create(core::ptr::null(), 0, &raw const ctx);
        cf_run_loop_add_source(main_rl, src, core::ptr::null());
        cf_run_loop_source_signal(src);

        // Worker thread calling CFRunLoopRunInMode must NOT steal the main runloop source.
        std::thread::spawn(|| {
            cf_run_loop_run_in_mode();
        })
        .join()
        .unwrap();
        assert!(fired_tid.lock().unwrap().is_none());

        // Main thread pumping the main runloop MUST fire the source.
        let count = pump_main_runloop();
        assert!(count >= 1);
        assert_eq!(*fired_tid.lock().unwrap(), Some(std::thread::current().id()));
    }

    #[test]
    fn cfsocket_pipe_read_callback_fires_on_owning_runloop() {
        unsafe extern "C" {
            fn pipe(fds: *mut c_int) -> c_int;
            fn write(fd: c_int, buf: *const c_void, count: usize) -> isize;
            fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;
            fn close(fd: c_int) -> c_int;
        }
        let mut fds = [-1i32; 2];
        assert_eq!(unsafe { pipe(fds.as_mut_ptr()) }, 0);

        let cb_hits: &'static AtomicUsize = Box::leak(Box::new(AtomicUsize::new(0)));
        extern "C" fn on_sock(
            _s: *mut c_void,
            cb_type: usize,
            _addr: *const c_void,
            _data: *const c_void,
            info: *mut c_void,
        ) {
            assert_eq!(cb_type, 1);
            let hits = unsafe { &*(info as *const AtomicUsize) };
            hits.fetch_add(1, Ordering::AcqRel);
        }

        let ctx = CfSocketContext {
            version: 0,
            info: (cb_hits as *const AtomicUsize) as *mut c_void,
            retain: core::ptr::null(),
            release: core::ptr::null(),
            copy_description: core::ptr::null(),
        };
        let sock = cf_socket_create_with_native(
            core::ptr::null(),
            fds[0],
            1, // kCFSocketReadCallBack
            on_sock as *const c_void,
            &raw const ctx,
        );
        assert!(!sock.is_null());
        assert_eq!(cf_socket_get_native(sock), fds[0]);
        assert_eq!(cf_socket_is_valid(sock), 1);

        let src = cf_socket_create_run_loop_source(core::ptr::null(), sock, 0);
        let test_rl = cf_run_loop_create_obj();
        cf_run_loop_add_source(test_rl, src, core::ptr::null());

        // Not readable yet -> callback must not fire
        let _ = pump_runloop_for(test_rl as usize);
        assert_eq!(cb_hits.load(Ordering::Acquire), 0);

        // Write 1 byte -> callback MUST fire
        let byte = 0x42u8;
        assert_eq!(unsafe { write(fds[1], (&raw const byte) as *const c_void, 1) }, 1);
        let fired = pump_runloop_for(test_rl as usize);
        assert!(fired >= 1);
        assert_eq!(cb_hits.load(Ordering::Acquire), 1);

        let mut sink = 0u8;
        unsafe {
            read(fds[0], (&raw mut sink) as *mut c_void, 1);
        }
        cf_socket_invalidate(sock);
        assert_eq!(cf_socket_is_valid(sock), 0);
        unsafe {
            close(fds[0]);
            close(fds[1]);
        }
    }

    #[test]
    fn preferences_set_copy_remove_and_plist_roundtrip() {
        let domain = create_cf_string_from_str("dev.macrun.test.prefs");
        let k_ip = create_cf_string_from_str("SwitcherIP");
        let v_ip = create_cf_string_from_str("10.165.13.244");
        let k_bool = create_cf_string_from_str("Remember");
        let k_int = create_cf_string_from_str("Port");
        let n_val = 9910i64;
        let v_int = cf_number_create(core::ptr::null(), 4, (&raw const n_val) as *const c_void);
        let k_real = create_cf_string_from_str("Scale");
        let r_val = 1.5f64;
        let v_real = cf_number_create(core::ptr::null(), 6, (&raw const r_val) as *const c_void);
        let k_arr = create_cf_string_from_str("Recent");
        let v_arr = cf_array_create(
            core::ptr::null(),
            [v_ip as *const c_void].as_ptr(),
            1,
            core::ptr::null(),
        );
        let k_dict = create_cf_string_from_str("Nested");
        let dict_k = create_cf_string_from_str("inner");
        let dict_v = create_cf_string_from_str("ATEM Mini Pro");
        let v_dict = cf_dictionary_create(
            core::ptr::null(),
            [dict_k as *const c_void].as_ptr(),
            [dict_v as *const c_void].as_ptr(),
            1,
            core::ptr::null(),
            core::ptr::null(),
        );
        let k_tmp = create_cf_string_from_str("TempRemove");
        let v_tmp = create_cf_string_from_str("bye");

        cf_preferences_set_value(k_ip, v_ip, domain, core::ptr::null(), core::ptr::null());
        let multi = cf_dictionary_create(
            core::ptr::null(),
            [
                k_bool as *const c_void,
                k_int as *const c_void,
                k_real as *const c_void,
                k_arr as *const c_void,
                k_dict as *const c_void,
                k_tmp as *const c_void,
            ]
            .as_ptr(),
            [
                K_CF_BOOLEAN_TRUE.0,
                v_int as *const c_void,
                v_real as *const c_void,
                v_arr as *const c_void,
                v_dict as *const c_void,
                v_tmp as *const c_void,
            ]
            .as_ptr(),
            6,
            core::ptr::null(),
            core::ptr::null(),
        );
        cf_preferences_set_multiple(multi, core::ptr::null(), domain, core::ptr::null(), core::ptr::null());

        let got_ip = cf_preferences_copy_app_value(k_ip, domain);
        assert_eq!(read_cf_string(got_ip).as_deref(), Some("10.165.13.244"));

        // Removal via null value + SetMultiple remove list
        cf_preferences_set_value(k_tmp, core::ptr::null(), domain, core::ptr::null(), core::ptr::null());
        assert!(cf_preferences_copy_value(k_tmp, domain, core::ptr::null(), core::ptr::null()).is_null());

        let key_list = cf_preferences_copy_key_list(domain, core::ptr::null(), core::ptr::null());
        assert_eq!(cf_array_get_count(key_list), 6);

        assert_eq!(cf_preferences_synchronize(domain, core::ptr::null(), core::ptr::null()), 1);

        // Clear in-memory cache for this test domain and reload directly from serialized .plist
        let dom_norm = normalize_pref_app_id(domain);
        let plist_file = pref_plist_path(&dom_norm);
        assert!(plist_file.exists());
        {
            let mut g = CF_PREFS.lock().unwrap();
            if let Some(m) = g.as_mut() {
                m.remove(&dom_norm);
            }
            let mut l = CF_PREFS_LOADED.lock().unwrap();
            if let Some(s) = l.as_mut() {
                s.remove(&dom_norm);
            }
        }

        assert_eq!(
            read_cf_string(cf_preferences_copy_value(k_ip, domain, core::ptr::null(), core::ptr::null())).as_deref(),
            Some("10.165.13.244")
        );
        assert_eq!(
            cf_boolean_get_value(cf_preferences_copy_value(k_bool, domain, core::ptr::null(), core::ptr::null())),
            1
        );
        let mut out_int: i64 = 0;
        assert_ne!(
            cf_number_get_value(
                cf_preferences_copy_value(k_int, domain, core::ptr::null(), core::ptr::null()),
                4,
                (&raw mut out_int) as *mut c_void
            ),
            0
        );
        assert_eq!(out_int, 9910);
        let mut out_real: f64 = 0.0;
        assert_ne!(
            cf_number_get_value(
                cf_preferences_copy_value(k_real, domain, core::ptr::null(), core::ptr::null()),
                6,
                (&raw mut out_real) as *mut c_void
            ),
            0
        );
        assert!((out_real - 1.5).abs() < 1e-9);
        let reloaded_arr = cf_preferences_copy_value(k_arr, domain, core::ptr::null(), core::ptr::null());
        assert_eq!(cf_array_get_count(reloaded_arr), 1);
        assert_eq!(
            read_cf_string(cf_array_get_value_at_index(reloaded_arr, 0)).as_deref(),
            Some("10.165.13.244")
        );
        let reloaded_dict = cf_preferences_copy_value(k_dict, domain, core::ptr::null(), core::ptr::null());
        assert_eq!(
            read_cf_string(cf_dictionary_get_value(reloaded_dict, dict_k)).as_deref(),
            Some("ATEM Mini Pro")
        );

        let _ = std::fs::remove_file(plist_file);
    }

    #[test]
    fn security_framework_shims_work() {
        use darwin_sys::security::{
            CodeSigningMode, KeychainMode, MacSecuritySettings, TrustCertsMode,
            set_active_security_settings,
        };

        // 1. TrustCertsMode::None disables trust settings
        set_active_security_settings(MacSecuritySettings {
            trust_certs: TrustCertsMode::None,
            ca_bundle: None,
            code_signing: CodeSigningMode::Allow,
            keychain: KeychainMode::Memory,
        });
        let sentinel = 0x1234usize as *mut c_void;
        let mut cert_array = sentinel;
        assert_eq!(sec_trust_settings_copy_certificates(2, &raw mut cert_array), -25263);
        assert!(cert_array.is_null());

        let mut trust_settings = sentinel;
        assert_eq!(
            sec_trust_settings_copy_trust_settings(sentinel, 2, &raw mut trust_settings),
            -25263
        );
        assert!(trust_settings.is_null());

        // 2. TrustCertsMode::Prefix with temp PEM CA bundle
        let pem_path = std::env::temp_dir().join(format!("macrun_test_ca_{}.pem", std::process::id()));
        // Base64("DER-CERT") = "REVSLUNFUlQ="
        std::fs::write(
            &pem_path,
            "-----BEGIN CERTIFICATE-----\nREVSLUNFUlQ=\n-----END CERTIFICATE-----\n",
        )
        .unwrap();
        set_active_security_settings(MacSecuritySettings {
            trust_certs: TrustCertsMode::Prefix,
            ca_bundle: Some(pem_path.to_string_lossy().into_owned()),
            code_signing: CodeSigningMode::Strict,
            keychain: KeychainMode::Memory,
        });

        // Strict code signing rejects unsigned binaries; Allow permits them
        assert_eq!(
            crate::darwin_sec_check_validity(core::ptr::null(), 0, core::ptr::null(), core::ptr::null_mut()),
            -67062
        );
        set_active_security_settings(MacSecuritySettings {
            trust_certs: TrustCertsMode::Prefix,
            ca_bundle: Some(pem_path.to_string_lossy().into_owned()),
            code_signing: CodeSigningMode::Allow,
            keychain: KeychainMode::Memory,
        });
        assert_eq!(
            crate::darwin_sec_check_validity(core::ptr::null(), 0, core::ptr::null(), core::ptr::null_mut()),
            0
        );

        let mut loaded_certs = core::ptr::null_mut();
        assert_eq!(sec_trust_settings_copy_certificates(2, &raw mut loaded_certs), 0);
        assert_eq!(cf_array_get_count(loaded_certs), 1);
        let first_cert = cf_array_get_value_at_index(loaded_certs, 0);
        let copied_der = sec_certificate_copy_data(first_cert);
        assert_eq!(read_cf_data_bytes(copied_der).as_deref(), Some(&b"DER-CERT"[..]));

        let mut out_trust = core::ptr::null_mut();
        assert_eq!(sec_trust_settings_copy_trust_settings(first_cert, 2, &raw mut out_trust), 0);
        assert_eq!(cf_array_get_count(out_trust), 0);
        cf_release(out_trust);
        cf_release(copied_der);
        cf_release(loaded_certs);
        let _ = std::fs::remove_file(&pem_path);

        // 3. KeychainMode::Memory add / copy_matching / delete + KeychainMode::Disabled
        let k_class = create_cf_string_from_str("class");
        let v_class = create_cf_string_from_str("inet");
        let k_srv = create_cf_string_from_str("srvr");
        let v_srv = create_cf_string_from_str("10.165.13.244");
        let k_acct = create_cf_string_from_str("acct");
        let v_acct = create_cf_string_from_str("atem");
        let k_val = create_cf_string_from_str("v_Data");
        let v_secret = cf_data_create(core::ptr::null(), b"s3cr3t".as_ptr(), 6);
        let k_ret_data = create_cf_string_from_str("r_Data");

        let add_q = cf_dictionary_create(
            core::ptr::null(),
            [k_class as *const c_void, k_srv as *const c_void, k_acct as *const c_void, k_val as *const c_void].as_ptr(),
            [v_class as *const c_void, v_srv as *const c_void, v_acct as *const c_void, v_secret as *const c_void].as_ptr(),
            4,
            core::ptr::null(),
            core::ptr::null(),
        );
        assert_eq!(sec_item_add(add_q, core::ptr::null_mut()), 0);
        assert_eq!(sec_item_add(add_q, core::ptr::null_mut()), -25299);

        let find_q = cf_dictionary_create(
            core::ptr::null(),
            [k_class as *const c_void, k_srv as *const c_void, k_acct as *const c_void, k_ret_data as *const c_void].as_ptr(),
            [v_class as *const c_void, v_srv as *const c_void, v_acct as *const c_void, K_CF_BOOLEAN_TRUE.0].as_ptr(),
            4,
            core::ptr::null(),
            core::ptr::null(),
        );
        let mut found = core::ptr::null_mut();
        assert_eq!(sec_item_copy_matching(find_q, &raw mut found), 0);
        assert_eq!(read_cf_data_bytes(found).as_deref(), Some(&b"s3cr3t"[..]));
        cf_release(found);

        assert_eq!(sec_item_delete(find_q), 0);
        let mut missing = sentinel;
        assert_eq!(sec_item_copy_matching(find_q, &raw mut missing), -25300);
        assert!(missing.is_null());

        set_active_security_settings(MacSecuritySettings {
            trust_certs: TrustCertsMode::None,
            ca_bundle: None,
            code_signing: CodeSigningMode::Allow,
            keychain: KeychainMode::Disabled,
        });
        assert_eq!(sec_item_add(add_q, core::ptr::null_mut()), -25308);
        assert_eq!(sec_item_copy_matching(find_q, &raw mut missing), -25300);

        // 4. Certificate / Policy helpers & restore defaults
        let raw = b"DER-CERT";
        let data = cf_data_create(core::ptr::null(), raw.as_ptr(), raw.len() as isize);
        let cert = sec_certificate_create_with_data(core::ptr::null(), data);
        assert!(!cert.is_null());
        let copied = sec_certificate_copy_data(cert);
        assert!(!copied.is_null());
        assert_eq!(read_cf_data_bytes(copied).as_deref(), Some(&raw[..]));
        cf_release(copied);
        cf_release(cert);
        cf_release(data);

        let props = sec_policy_copy_properties(core::ptr::null());
        assert!(!props.is_null());
        assert_eq!(cf_dictionary_get_count(props), 0);
        cf_release(props);

        set_active_security_settings(MacSecuritySettings::default());
    }

    #[test]
    fn locale_get_value_returns_decimal_and_grouping_separators() {
        let locale = cf_locale_copy_current();
        let cases = [
            ("kCFLocaleDecimalSeparatorKey", "."),
            ("kCFLocaleDecimalSeparator", "."),
            ("kCFLocaleGroupingSeparatorKey", ","),
            ("kCFLocaleLanguageCodeKey", "en"),
            ("kCFLocaleCountryCodeKey", "US"),
            ("kCFLocaleCurrencySymbolKey", "$"),
            ("kCFLocaleCurrencyCodeKey", "USD"),
        ];
        for (key_name, expected) in cases {
            let key = create_cf_string_from_str(key_name);
            let val = cf_locale_get_value(locale, key as *const c_void);
            assert!(!val.is_null(), "expected value for {key_name}");
            assert_eq!(read_cf_string(val).as_deref(), Some(expected));
            cf_release(key);
        }
        let script_key = create_cf_string_from_str("kCFLocaleScriptCodeKey");
        assert!(cf_locale_get_value(locale, script_key as *const c_void).is_null());
        cf_release(script_key);
        cf_release(locale);
    }

    #[test]
    fn pump_main_runloop_fires_before_sources_observer_and_einprogress_cfsocket() {
        let _main_rl_guard = MAIN_RL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        #[repr(C)]
        struct SockaddrIn {
            sin_family: u16,
            sin_port: u16,
            sin_addr: u32,
            sin_zero: [u8; 8],
        }
        unsafe extern "C" {
            fn socket(domain: c_int, ty: c_int, protocol: c_int) -> c_int;
            fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
            fn connect(fd: c_int, addr: *const u8, addrlen: u32) -> c_int;
            fn close(fd: c_int) -> c_int;
            fn __errno_location() -> *mut c_int;
        }
        const AF_INET: c_int = 2;
        const SOCK_STREAM: c_int = 1;
        const F_GETFL: c_int = 3;
        const F_SETFL: c_int = 4;
        const O_NONBLOCK: c_int = 0x800;
        const EINPROGRESS: c_int = 115;

        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();

        let fd = unsafe { socket(AF_INET, SOCK_STREAM, 0) };
        assert!(fd >= 0);
        let fl = unsafe { fcntl(fd, F_GETFL) };
        assert!(fl >= 0);
        assert_eq!(unsafe { fcntl(fd, F_SETFL, fl | O_NONBLOCK) }, 0);

        let sa = SockaddrIn {
            sin_family: AF_INET as u16,
            sin_port: port.to_be(),
            sin_addr: u32::from_ne_bytes([127, 0, 0, 1]),
            sin_zero: [0; 8],
        };
        let rc = unsafe {
            connect(
                fd,
                (&raw const sa) as *const u8,
                core::mem::size_of::<SockaddrIn>() as u32,
            )
        };
        if rc != 0 {
            let err = unsafe { *__errno_location() };
            assert_eq!(err, EINPROGRESS, "unexpected connect errno {err}");
        }

        struct ObserverState {
            sock: usize,
            rl: usize,
            src: AtomicUsize,
            before_sources_hits: AtomicUsize,
            write_cb_hits: AtomicUsize,
        }
        let state = Box::into_raw(Box::new(ObserverState {
            sock: 0,
            rl: cf_run_loop_get_main() as usize,
            src: AtomicUsize::new(0),
            before_sources_hits: AtomicUsize::new(0),
            write_cb_hits: AtomicUsize::new(0),
        }));

        extern "C" fn on_sock(
            _s: *mut c_void,
            cb_type: usize,
            _addr: *const c_void,
            _data: *const c_void,
            info: *mut c_void,
        ) {
            let st = unsafe { &*(info as *const ObserverState) };
            if cb_type == 8 {
                st.write_cb_hits.fetch_add(1, Ordering::AcqRel);
            }
        }

        extern "C" fn on_before_sources(
            _obs: *mut c_void,
            activity: usize,
            info: *mut c_void,
        ) {
            assert_eq!(activity, K_CF_RUN_LOOP_BEFORE_SOURCES);
            let st = unsafe { &*(info as *const ObserverState) };
            st.before_sources_hits.fetch_add(1, Ordering::AcqRel);
            if st.src.load(Ordering::Acquire) == 0 {
                let src = cf_socket_create_run_loop_source(
                    core::ptr::null(),
                    st.sock as *const c_void,
                    0,
                );
                assert!(!src.is_null());
                st.src.store(src as usize, Ordering::Release);
                cf_run_loop_add_source(st.rl as *mut c_void, src, core::ptr::null());
                cf_socket_enable_callbacks(st.sock as *mut c_void, 8);
            }
        }

        let sock_ctx = CfSocketContext {
            version: 0,
            info: state as *mut c_void,
            retain: core::ptr::null(),
            release: core::ptr::null(),
            copy_description: core::ptr::null(),
        };
        let sock = cf_socket_create_with_native(
            core::ptr::null(),
            fd,
            1 | 4 | 8,
            on_sock as *const c_void,
            &raw const sock_ctx,
        );
        assert!(!sock.is_null());
        unsafe { (*state).sock = sock as usize };
        let old_flags = cf_socket_get_socket_flags(sock);
        cf_socket_set_socket_flags(sock, old_flags & !0x89);

        let obs_ctx = CfRunLoopObserverContext {
            version: 0,
            info: state as *mut c_void,
            retain: core::ptr::null(),
            release: core::ptr::null(),
            copy_description: core::ptr::null(),
        };
        let obs = cf_run_loop_observer_create(
            core::ptr::null(),
            K_CF_RUN_LOOP_BEFORE_SOURCES,
            1,
            0,
            on_before_sources as *const () as usize,
            &raw const obs_ctx,
        );
        cf_run_loop_add_observer(cf_run_loop_get_main(), obs, core::ptr::null());

        for _ in 0..50 {
            let _ = pump_main_runloop();
            if unsafe { (*state).write_cb_hits.load(Ordering::Acquire) } > 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }

        let st_ref = unsafe { &*state };
        assert!(st_ref.before_sources_hits.load(Ordering::Acquire) >= 1);
        assert!(st_ref.write_cb_hits.load(Ordering::Acquire) >= 1);
        assert!(listener.accept().is_ok());

        let src_ptr = st_ref.src.load(Ordering::Acquire) as *mut c_void;
        if !src_ptr.is_null() {
            cf_run_loop_remove_source(cf_run_loop_get_main(), src_ptr, core::ptr::null());
            cf_run_loop_source_invalidate(src_ptr);
            cf_release(src_ptr);
        }
        cf_run_loop_remove_observer(cf_run_loop_get_main(), obs, core::ptr::null());
        cf_run_loop_observer_invalidate(obs);
        cf_release(obs);
        cf_socket_invalidate(sock);
        cf_release(sock);
        unsafe {
            close(fd);
            drop(Box::from_raw(state));
        }
    }

    #[test]
    fn cfsocket_self_invalidation_inside_callback_does_not_uaf_or_fire_second_callback() {
        unsafe extern "C" {
            fn socketpair(domain: c_int, ty: c_int, protocol: c_int, sv: *mut c_int) -> c_int;
            fn write(fd: c_int, buf: *const c_void, count: usize) -> isize;
            fn close(fd: c_int) -> c_int;
        }
        const AF_UNIX: c_int = 1;
        const SOCK_STREAM: c_int = 1;

        let mut fds = [-1i32; 2];
        assert_eq!(unsafe { socketpair(AF_UNIX, SOCK_STREAM, 0, fds.as_mut_ptr()) }, 0);
        let byte = 0x55u8;
        assert_eq!(unsafe { write(fds[1], (&raw const byte) as *const c_void, 1) }, 1);

        struct CallbackCtx {
            rl: usize,
            src: usize,
            hits: AtomicUsize,
            last_cb_type: AtomicUsize,
        }
        let ctx_box = Box::into_raw(Box::new(CallbackCtx {
            rl: 0,
            src: 0,
            hits: AtomicUsize::new(0),
            last_cb_type: AtomicUsize::new(0),
        }));

        extern "C" fn on_sock_self_invalidate(
            s: *mut c_void,
            cb_type: usize,
            _addr: *const c_void,
            _data: *const c_void,
            info: *mut c_void,
        ) {
            let ctx = unsafe { &*(info as *const CallbackCtx) };
            ctx.hits.fetch_add(1, Ordering::AcqRel);
            ctx.last_cb_type.store(cb_type, Ordering::Release);
            cf_run_loop_remove_source(ctx.rl as *mut c_void, ctx.src as *mut c_void, core::ptr::null());
            cf_run_loop_source_invalidate(ctx.src as *mut c_void);
            cf_release(ctx.src as *mut c_void);
            cf_socket_invalidate(s);
            cf_release(s);
        }

        let sock_ctx = CfSocketContext {
            version: 0,
            info: ctx_box as *mut c_void,
            retain: core::ptr::null(),
            release: core::ptr::null(),
            copy_description: core::ptr::null(),
        };
        let sock = cf_socket_create_with_native(
            core::ptr::null(),
            fds[0],
            1 | 8,
            on_sock_self_invalidate as *const c_void,
            &raw const sock_ctx,
        );
        assert!(!sock.is_null());
        let old_flags = cf_socket_get_socket_flags(sock);
        cf_socket_set_socket_flags(sock, old_flags & !0x89);

        let src = cf_socket_create_run_loop_source(core::ptr::null(), sock, 0);
        let test_rl = cf_run_loop_create_obj();
        unsafe {
            (*ctx_box).rl = test_rl as usize;
            (*ctx_box).src = src as usize;
        }
        cf_run_loop_add_source(test_rl, src, core::ptr::null());

        let fired = pump_runloop_for(test_rl as usize);
        assert_eq!(fired, 1);
        unsafe {
            assert_eq!((*ctx_box).hits.load(Ordering::Acquire), 1);
            assert_eq!((*ctx_box).last_cb_type.load(Ordering::Acquire), 1);
        }
        assert!(
            !RUNLOOP_SOCKETS
                .lock()
                .unwrap()
                .contains(&(sock as usize))
        );

        // Also verify cf_release removes CFSocket from RUNLOOP_SOCKETS even without cf_socket_invalidate.
        let sock2 = cf_socket_create_with_native(
            core::ptr::null(),
            fds[1],
            1,
            on_sock_self_invalidate as *const c_void,
            core::ptr::null(),
        );
        assert!(
            RUNLOOP_SOCKETS
                .lock()
                .unwrap()
                .contains(&(sock2 as usize))
        );
        cf_release(sock2);
        assert!(
            !RUNLOOP_SOCKETS
                .lock()
                .unwrap()
                .contains(&(sock2 as usize))
        );

        cf_release(test_rl);
        unsafe {
            close(fds[0]);
            close(fds[1]);
            drop(Box::from_raw(ctx_box));
        }
    }

    #[test]
    fn run_in_mode_abi_does_not_double_fire_observers_and_enable_wakes_runloop() {
        let _main_rl_guard = MAIN_RL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        set_main_thread();
        let obs_hits = Box::leak(Box::new(AtomicUsize::new(0)));
        extern "C" fn on_obs(_obs: *mut c_void, _act: usize, info: *mut c_void) {
            let hits = unsafe { &*(info as *const AtomicUsize) };
            hits.fetch_add(1, Ordering::AcqRel);
        }
        extern "C" fn on_src(_info: *mut c_void) {}

        let (res, hits) = std::thread::spawn(move || {
            let cur_rl = cf_run_loop_get_current();
            let obs_ctx = CfRunLoopObserverContext {
                version: 0,
                info: (obs_hits as *const AtomicUsize) as *mut c_void,
                retain: core::ptr::null(),
                release: core::ptr::null(),
                copy_description: core::ptr::null(),
            };
            let obs = cf_run_loop_observer_create(
                core::ptr::null(),
                K_CF_RUN_LOOP_BEFORE_SOURCES,
                1,
                0,
                on_obs as *const () as usize,
                &raw const obs_ctx,
            );
            cf_run_loop_add_observer(cur_rl, obs, core::ptr::null());

            let src_ctx = CfRunLoopSourceContext {
                version: 0,
                info: core::ptr::null_mut(),
                retain: core::ptr::null(),
                release: core::ptr::null(),
                copy_description: core::ptr::null(),
                equal: core::ptr::null(),
                hash: core::ptr::null(),
                schedule: core::ptr::null(),
                cancel: core::ptr::null(),
                perform: Some(on_src),
            };
            let src = cf_run_loop_source_create(core::ptr::null(), 0, &raw const src_ctx);
            cf_run_loop_add_source(cur_rl, src, core::ptr::null());
            cf_run_loop_source_signal(src);

            let res = cf_run_loop_run_in_mode_abi(core::ptr::null(), 0.5, 1);

            cf_run_loop_remove_source(cur_rl, src, core::ptr::null());
            cf_run_loop_source_invalidate(src);
            cf_release(src);
            cf_run_loop_remove_observer(cur_rl, obs, core::ptr::null());
            cf_run_loop_observer_invalidate(obs);
            cf_release(obs);

            (res, obs_hits.load(Ordering::Acquire))
        })
        .join()
        .unwrap();

        assert_eq!(res, 4);
        assert_eq!(hits, 1);

        // Verify cf_socket_enable_callbacks wakes its owner_rl.
        let test_rl = cf_run_loop_create_obj();
        let state = get_runloop_state(test_rl as usize);
        let sock = cf_socket_create_with_native(
            core::ptr::null(),
            0,
            0,
            core::ptr::null(),
            core::ptr::null(),
        );
        let src = cf_socket_create_run_loop_source(core::ptr::null(), sock, 0);
        cf_run_loop_add_source(test_rl, src, core::ptr::null());
        {
            let mut g = state.wake_flag.lock().unwrap();
            *g = false;
        }
        cf_socket_enable_callbacks(sock, 8);
        assert!(*state.wake_flag.lock().unwrap());
        cf_run_loop_remove_source(test_rl, src, core::ptr::null());
        cf_release(src);
        cf_socket_invalidate(sock);
        cf_release(sock);
        cf_release(test_rl);
    }

    #[test]
    fn cfsocket_batch_invalidation_of_peer_socket_does_not_uaf_or_fire_stale_revents() {
        unsafe extern "C" {
            fn socketpair(domain: c_int, ty: c_int, protocol: c_int, sv: *mut c_int) -> c_int;
            fn close(fd: c_int) -> c_int;
        }
        const AF_UNIX: c_int = 1;
        const SOCK_STREAM: c_int = 1;

        let mut fds_a = [-1i32; 2];
        let mut fds_b = [-1i32; 2];
        assert_eq!(unsafe { socketpair(AF_UNIX, SOCK_STREAM, 0, fds_a.as_mut_ptr()) }, 0);
        assert_eq!(unsafe { socketpair(AF_UNIX, SOCK_STREAM, 0, fds_b.as_mut_ptr()) }, 0);

        struct BatchCtx {
            rl: usize,
            target_sock: usize,
            target_src: usize,
            hits_a: AtomicUsize,
            hits_b: AtomicUsize,
        }
        let ctx_ptr = Box::into_raw(Box::new(BatchCtx {
            rl: 0,
            target_sock: 0,
            target_src: 0,
            hits_a: AtomicUsize::new(0),
            hits_b: AtomicUsize::new(0),
        }));

        extern "C" fn on_sock_a(
            _s: *mut c_void,
            cb_type: usize,
            _addr: *const c_void,
            _data: *const c_void,
            info: *mut c_void,
        ) {
            assert_eq!(cb_type, 8);
            let ctx = unsafe { &*(info as *const BatchCtx) };
            ctx.hits_a.fetch_add(1, Ordering::AcqRel);
            cf_run_loop_remove_source(
                ctx.rl as *mut c_void,
                ctx.target_src as *mut c_void,
                core::ptr::null(),
            );
            cf_run_loop_source_invalidate(ctx.target_src as *mut c_void);
            cf_release(ctx.target_src as *mut c_void);
            cf_socket_invalidate(ctx.target_sock as *mut c_void);
            cf_release(ctx.target_sock as *mut c_void);
        }

        extern "C" fn on_sock_b(
            _s: *mut c_void,
            _cb_type: usize,
            _addr: *const c_void,
            _data: *const c_void,
            info: *mut c_void,
        ) {
            let ctx = unsafe { &*(info as *const BatchCtx) };
            ctx.hits_b.fetch_add(1, Ordering::AcqRel);
        }

        let sock_ctx_a = CfSocketContext {
            version: 0,
            info: ctx_ptr as *mut c_void,
            retain: core::ptr::null(),
            release: core::ptr::null(),
            copy_description: core::ptr::null(),
        };
        let sock_a = cf_socket_create_with_native(
            core::ptr::null(),
            fds_a[0],
            8,
            on_sock_a as *const c_void,
            &raw const sock_ctx_a,
        );
        let sock_b = cf_socket_create_with_native(
            core::ptr::null(),
            fds_b[0],
            8,
            on_sock_b as *const c_void,
            &raw const sock_ctx_a,
        );
        let src_a = cf_socket_create_run_loop_source(core::ptr::null(), sock_a, 0);
        let src_b = cf_socket_create_run_loop_source(core::ptr::null(), sock_b, 0);
        let test_rl = cf_run_loop_create_obj();
        unsafe {
            (*ctx_ptr).rl = test_rl as usize;
            (*ctx_ptr).target_sock = sock_b as usize;
            (*ctx_ptr).target_src = src_b as usize;
        }
        cf_run_loop_add_source(test_rl, src_a, core::ptr::null());
        cf_run_loop_add_source(test_rl, src_b, core::ptr::null());

        let fired = pump_runloop_for(test_rl as usize);
        assert_eq!(fired, 1);
        unsafe {
            assert_eq!((*ctx_ptr).hits_a.load(Ordering::Acquire), 1);
            assert_eq!((*ctx_ptr).hits_b.load(Ordering::Acquire), 0);
        }
        assert!(!RUNLOOP_SOCKETS.lock().unwrap().contains(&(sock_b as usize)));

        cf_run_loop_remove_source(test_rl, src_a, core::ptr::null());
        cf_run_loop_source_invalidate(src_a);
        cf_release(src_a);
        cf_socket_invalidate(sock_a);
        cf_release(sock_a);
        cf_release(test_rl);
        unsafe {
            close(fds_a[0]);
            close(fds_a[1]);
            close(fds_b[0]);
            close(fds_b[1]);
            drop(Box::from_raw(ctx_ptr));
        }
    }

    #[test]
    fn cf_attributed_string_and_cf_show_work() {
        let txt = create_cf_string_from_str("Hello");
        let k_font = create_cf_string_from_str("NSFont");
        let v_font = darwin_gui::coretext::ct_font_create_with_name(
            core::ptr::null(),
            16.0,
            core::ptr::null(),
        );
        let k_col = create_cf_string_from_str("CTForegroundColor");
        let v_col = darwin_gui::coregraphics::cg_color_create_generic_rgb(1.0, 0.5, 0.25, 1.0);
        let attrs = cf_dictionary_create(
            core::ptr::null(),
            [k_font as *const c_void, k_col as *const c_void].as_ptr(),
            [v_font as *const c_void, v_col as *const c_void].as_ptr(),
            2,
            core::ptr::null(),
            core::ptr::null(),
        );
        let attr_str = cf_attributed_string_create(core::ptr::null(), txt, attrs);
        assert!(!attr_str.is_null());
        assert_eq!(cf_attributed_string_get_length(attr_str), 5);
        let inner = cf_attributed_string_get_string(attr_str);
        assert_eq!(read_cf_string(inner).as_deref(), Some("Hello"));

        let bridged = read_cf_attributed_string_for_coretext(attr_str).unwrap();
        assert_eq!(bridged.0.as_deref(), Some("Hello"));
        assert_eq!(bridged.1, Some(v_font as *const c_void));
        assert_eq!(bridged.2, Some([1.0, 0.5, 0.25, 1.0]));

        cf_show(attr_str);
        cf_show(core::ptr::null());

        cf_release(attr_str);
        cf_release(attrs);
        cf_release(k_font);
        cf_release(k_col);
        cf_release(txt);
    }
}
