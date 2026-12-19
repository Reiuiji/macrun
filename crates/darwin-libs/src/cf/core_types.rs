use super::*;

// Seconds between Unix epoch (1970-01-01) and CoreFoundation epoch (2001-01-01)
pub(super) const CF_EPOCH_DELTA: f64 = 978_307_200.0;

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
pub(super) struct CfConstantString {
    pub(super) isa: *const c_void,
    pub(super) flags: usize,
    pub(super) data: *const c_char,
    pub(super) len: usize,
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

pub(super) static RUNLOOP_COMMON_STR: CfConstantString = CfConstantString {
    isa: (&raw const CF_CONSTANT_STRING_CLASS_REF) as *const c_void,
    flags: 0x07c8,
    data: c"kCFRunLoopCommonModes".as_ptr(),
    len: 21,
};

pub(super) static RUNLOOP_DEFAULT_STR: CfConstantString = CfConstantString {
    isa: (&raw const CF_CONSTANT_STRING_CLASS_REF) as *const c_void,
    flags: 0x07c8,
    data: c"kCFRunLoopDefaultMode".as_ptr(),
    len: 21,
};

#[repr(transparent)]
pub struct SyncPtr(pub *const c_void);
unsafe impl Sync for SyncPtr {}

pub(super) static BUNDLE_NAME_KEY: CfConstantString = CfConstantString {
    isa: (&raw const CF_CONSTANT_STRING_CLASS_REF) as *const c_void,
    flags: 0x07c8,
    data: c"CFBundleName".as_ptr(),
    len: 12,
};

pub(super) static BUNDLE_ID_KEY: CfConstantString = CfConstantString {
    isa: (&raw const CF_CONSTANT_STRING_CLASS_REF) as *const c_void,
    flags: 0x07c8,
    data: c"CFBundleIdentifier".as_ptr(),
    len: 18,
};

pub(super) static BUNDLE_EXE_KEY: CfConstantString = CfConstantString {
    isa: (&raw const CF_CONSTANT_STRING_CLASS_REF) as *const c_void,
    flags: 0x07c8,
    data: c"CFBundleExecutable".as_ptr(),
    len: 18,
};

pub(super) static BUNDLE_VER_KEY: CfConstantString = CfConstantString {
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
pub(super) enum CfKind {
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

pub(super) enum CfPayload {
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
pub(super) struct CfObject {
    pub(super) isa: *const crate::objc::ObjcClass,
    pub(super) magic: u64,
    pub(super) kind: CfKind,
    pub(super) refcount: AtomicUsize,
    pub(super) payload: CfPayload,
}

unsafe impl Sync for CfObject {}

pub(super) const CF_HEAP_MAGIC: u64 = 0x4346_4f42_4a31_5f5f;

pub(super) fn alloc_cf(kind: CfKind, payload: CfPayload) -> *mut c_void {
    let isa = match kind {
        CfKind::Null => &raw const crate::objc::OBJC_CLASS_NSNULL,
        CfKind::String => &raw const crate::objc::OBJC_CLASS_NSSTRING,
        CfKind::Array => &raw const crate::objc::OBJC_CLASS_NSARRAY,
        CfKind::Dictionary => &raw const crate::objc::OBJC_CLASS_NSDICTIONARY,
        CfKind::Data => &raw const crate::objc::OBJC_CLASS_NSDATA,
        CfKind::Number | CfKind::Boolean => &raw const crate::objc::OBJC_CLASS_NSNUMBER,
        CfKind::Set => &raw const crate::objc_extra::OBJC_CLASS_NSSET,
        CfKind::Url => &raw const crate::objc::OBJC_CLASS_NSURL,
        CfKind::Date => &raw const crate::objc::OBJC_CLASS_NSDATE,
        CfKind::Error => &raw const crate::objc_extra::OBJC_CLASS_NSERROR,
        CfKind::AttributedString => &raw const crate::objc::OBJC_CLASS_NSATTRIBUTEDSTRING,
        _ => &raw const crate::objc::OBJC_CLASS_NSOBJECT,
    };
    let obj = Box::new(CfObject {
        isa,
        magic: CF_HEAP_MAGIC,
        kind,
        refcount: AtomicUsize::new(1),
        payload,
    });
    Box::into_raw(obj) as *mut c_void
}

#[inline]
pub(super) fn is_valid_cf_ptr(ptr: *const c_void) -> bool {
    let addr = ptr as usize;
    addr >= 0x10000 && addr < 0x0000_7fff_ffff_ffff && (addr & 7) == 0
}

pub(super) unsafe fn as_cf_obj<'a>(ptr: *const c_void) -> Option<&'a mut CfObject> {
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
    let _ = darwin_gui::coregraphics::retain_cg_object_if_valid(cf);
    cf
}

pub extern "C" fn cf_release(cf: *mut c_void) {
    if let Some(obj) = unsafe { as_cf_obj(cf) } {
        if obj
            .refcount
            .try_update(Ordering::AcqRel, Ordering::Acquire, |cur| cur.checked_sub(1))
            == Ok(1)
        {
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
                let ptr = cf as *mut CfObject;
                core::ptr::write_volatile(&raw mut (*ptr).magic, 0);
                drop(Box::from_raw(ptr));
            }
        }
        return;
    }
    if crate::media::try_cf_release(cf) {
        return;
    }
    let _ = darwin_gui::coregraphics::release_cg_object_if_valid(cf);
}

pub extern "C" fn cf_get_retain_count(cf: *const c_void) -> isize {
    if cf.is_null() {
        return 0;
    }
    if let Some(obj) = unsafe { as_cf_obj(cf) } {
        return obj.refcount.load(Ordering::Relaxed) as isize;
    }
    1
}

pub extern "C" fn cf_get_type_id(cf: *const c_void) -> u64 {
    if let Some(obj) = unsafe { as_cf_obj(cf) } {
        return obj.kind as u64;
    }
    if is_valid_cf_ptr(cf) {
        let isa = unsafe { *(cf as *const usize) };
        if isa == (&raw const crate::objc_extra::OBJC_CLASS_NSCONSTANTDICTIONARY) as usize {
            return CfKind::Dictionary as u64;
        }
        if isa == (&raw const crate::objc::OBJC_CLASS_NSCONSTANTARRAY) as usize {
            return CfKind::Array as u64;
        }
        if isa == (&raw const crate::objc::OBJC_CLASS_NSCONSTANTINTNUM) as usize
            || isa == (&raw const crate::objc_extra::OBJC_CLASS_NSCONSTANTDOUBLENUMBER) as usize
            || isa == (&raw const crate::objc_extra::OBJC_CLASS_NSCONSTANTFLOATNUMBER) as usize
        {
            return CfKind::Number as u64;
        }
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
