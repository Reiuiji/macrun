//! Real implementations of Darwin XPC collections, `notify(3)`, POSIX `regex(3)` (Darwin ABI),
//! `fnmatch`, and `xlocale` (`newlocale` / `freelocale` / `uselocale` / `strtod_l` / `snprintf_l`).

use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_double, c_int, c_long, c_longlong, c_void};
use std::sync::{Arc, LazyLock, Mutex};

// ============================================================================
// 1. XPC Collections (`xpc_dictionary_*`, `xpc_array_*`, `xpc_get_type`, `xpc_copy`, `xpc_equal`)
// ============================================================================

#[repr(C)]
pub struct XpcTypeDesc {
    pub tag: u64,
}

#[unsafe(no_mangle)]
pub static DARWIN_XPC_TYPE_DICTIONARY: XpcTypeDesc = XpcTypeDesc { tag: 1 };
#[unsafe(no_mangle)]
pub static DARWIN_XPC_TYPE_ARRAY: XpcTypeDesc = XpcTypeDesc { tag: 2 };
#[unsafe(no_mangle)]
pub static DARWIN_XPC_TYPE_INT64: XpcTypeDesc = XpcTypeDesc { tag: 3 };
#[unsafe(no_mangle)]
pub static DARWIN_XPC_TYPE_UINT64: XpcTypeDesc = XpcTypeDesc { tag: 4 };
#[unsafe(no_mangle)]
pub static DARWIN_XPC_TYPE_DOUBLE: XpcTypeDesc = XpcTypeDesc { tag: 5 };
#[unsafe(no_mangle)]
pub static DARWIN_XPC_TYPE_BOOL: XpcTypeDesc = XpcTypeDesc { tag: 6 };
#[unsafe(no_mangle)]
pub static DARWIN_XPC_TYPE_STRING: XpcTypeDesc = XpcTypeDesc { tag: 7 };
#[unsafe(no_mangle)]
pub static DARWIN_XPC_TYPE_DATA: XpcTypeDesc = XpcTypeDesc { tag: 8 };
#[unsafe(no_mangle)]
pub static DARWIN_XPC_TYPE_NULL: XpcTypeDesc = XpcTypeDesc { tag: 9 };

#[derive(Clone)]
enum XpcValue {
    Null,
    Bool(bool),
    Int64(i64),
    Uint64(u64),
    Double(f64),
    Str(CString),
    Data(Vec<u8>),
    Array(Vec<Arc<Mutex<XpcValue>>>),
    Dict(HashMap<String, Arc<Mutex<XpcValue>>>),
}

impl XpcValue {
    fn type_desc(&self) -> *const XpcTypeDesc {
        match self {
            Self::Dict(_) => &raw const DARWIN_XPC_TYPE_DICTIONARY,
            Self::Array(_) => &raw const DARWIN_XPC_TYPE_ARRAY,
            Self::Int64(_) => &raw const DARWIN_XPC_TYPE_INT64,
            Self::Uint64(_) => &raw const DARWIN_XPC_TYPE_UINT64,
            Self::Double(_) => &raw const DARWIN_XPC_TYPE_DOUBLE,
            Self::Bool(_) => &raw const DARWIN_XPC_TYPE_BOOL,
            Self::Str(_) => &raw const DARWIN_XPC_TYPE_STRING,
            Self::Data(_) => &raw const DARWIN_XPC_TYPE_DATA,
            Self::Null => &raw const DARWIN_XPC_TYPE_NULL,
        }
    }

    fn deep_clone(&self) -> Self {
        match self {
            Self::Null => Self::Null,
            Self::Bool(b) => Self::Bool(*b),
            Self::Int64(v) => Self::Int64(*v),
            Self::Uint64(v) => Self::Uint64(*v),
            Self::Double(v) => Self::Double(*v),
            Self::Str(s) => Self::Str(s.clone()),
            Self::Data(d) => Self::Data(d.clone()),
            Self::Array(arr) => Self::Array(
                arr.iter()
                    .map(|item| Arc::new(Mutex::new(item.lock().unwrap().deep_clone())))
                    .collect(),
            ),
            Self::Dict(map) => Self::Dict(
                map.iter()
                    .map(|(k, v)| (k.clone(), Arc::new(Mutex::new(v.lock().unwrap().deep_clone()))))
                    .collect(),
            ),
        }
    }

    fn deep_eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Null, Self::Null) => true,
            (Self::Bool(a), Self::Bool(b)) => a == b,
            (Self::Int64(a), Self::Int64(b)) => a == b,
            (Self::Uint64(a), Self::Uint64(b)) => a == b,
            (Self::Double(a), Self::Double(b)) => a.to_bits() == b.to_bits(),
            (Self::Str(a), Self::Str(b)) => a == b,
            (Self::Data(a), Self::Data(b)) => a == b,
            (Self::Array(a), Self::Array(b)) => {
                a.len() == b.len()
                    && a.iter()
                        .zip(b.iter())
                        .all(|(x, y)| x.lock().unwrap().deep_eq(&y.lock().unwrap()))
            }
            (Self::Dict(a), Self::Dict(b)) => {
                a.len() == b.len()
                    && a.iter().all(|(k, v)| {
                        b.get(k)
                            .is_some_and(|ov| v.lock().unwrap().deep_eq(&ov.lock().unwrap()))
                    })
            }
            _ => false,
        }
    }
}

static XPC_OBJECTS: LazyLock<Mutex<HashMap<usize, Arc<Mutex<XpcValue>>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn xpc_alloc(val: XpcValue) -> *mut c_void {
    let arc = Arc::new(Mutex::new(val));
    let ptr = Arc::as_ptr(&arc) as usize;
    XPC_OBJECTS.lock().unwrap().insert(ptr, arc);
    ptr as *mut c_void
}

fn xpc_get(obj: *const c_void) -> Option<Arc<Mutex<XpcValue>>> {
    if obj.is_null() {
        return None;
    }
    XPC_OBJECTS.lock().unwrap().get(&(obj as usize)).cloned()
}

pub extern "C" fn darwin_xpc_dictionary_create(
    keys: *const *const c_char,
    values: *const *mut c_void,
    count: usize,
) -> *mut c_void {
    let mut map = HashMap::new();
    if !keys.is_null() && !values.is_null() {
        for i in 0..count {
            let kptr = unsafe { *keys.add(i) };
            let vptr = unsafe { *values.add(i) };
            if !kptr.is_null() {
                let k = unsafe { CStr::from_ptr(kptr) }.to_string_lossy().into_owned();
                if let Some(v) = xpc_get(vptr) {
                    map.insert(k, v);
                }
            }
        }
    }
    xpc_alloc(XpcValue::Dict(map))
}

pub extern "C" fn darwin_xpc_array_create(values: *const *mut c_void, count: usize) -> *mut c_void {
    let mut arr = Vec::with_capacity(count);
    if !values.is_null() {
        for i in 0..count {
            let vptr = unsafe { *values.add(i) };
            if let Some(v) = xpc_get(vptr) {
                arr.push(v);
            }
        }
    }
    xpc_alloc(XpcValue::Array(arr))
}

pub extern "C" fn darwin_xpc_get_type(obj: *const c_void) -> *const c_void {
    match xpc_get(obj) {
        Some(a) => a.lock().unwrap().type_desc() as *const c_void,
        None => (&raw const DARWIN_XPC_TYPE_NULL) as *const c_void,
    }
}

pub extern "C" fn darwin_xpc_retain(obj: *mut c_void) -> *mut c_void {
    obj
}

pub extern "C" fn darwin_xpc_release(_obj: *mut c_void) {
    // Keep alive in table until process exit to avoid dangling pointers to borrowed string/data slices.
}

pub extern "C" fn darwin_xpc_copy(obj: *const c_void) -> *mut c_void {
    match xpc_get(obj) {
        Some(a) => xpc_alloc(a.lock().unwrap().deep_clone()),
        None => core::ptr::null_mut(),
    }
}

pub extern "C" fn darwin_xpc_equal(a: *const c_void, b: *const c_void) -> bool {
    if a == b {
        return true;
    }
    match (xpc_get(a), xpc_get(b)) {
        (Some(va), Some(vb)) => va.lock().unwrap().deep_eq(&vb.lock().unwrap()),
        _ => false,
    }
}

fn dict_set(dict: *mut c_void, key: *const c_char, val: Arc<Mutex<XpcValue>>) {
    if key.is_null() {
        return;
    }
    let Some(d) = xpc_get(dict) else { return };
    let k = unsafe { CStr::from_ptr(key) }.to_string_lossy().into_owned();
    if let XpcValue::Dict(ref mut map) = *d.lock().unwrap() {
        map.insert(k, val);
    }
}

fn dict_get(dict: *const c_void, key: *const c_char) -> Option<Arc<Mutex<XpcValue>>> {
    if key.is_null() {
        return None;
    }
    let d = xpc_get(dict)?;
    let k = unsafe { CStr::from_ptr(key) }.to_string_lossy();
    if let XpcValue::Dict(ref map) = *d.lock().unwrap() {
        map.get(k.as_ref()).cloned()
    } else {
        None
    }
}

pub extern "C" fn darwin_xpc_dictionary_set_int64(dict: *mut c_void, key: *const c_char, val: i64) {
    dict_set(dict, key, Arc::new(Mutex::new(XpcValue::Int64(val))));
}
pub extern "C" fn darwin_xpc_dictionary_get_int64(dict: *const c_void, key: *const c_char) -> i64 {
    dict_get(dict, key)
        .and_then(|v| match *v.lock().unwrap() {
            XpcValue::Int64(n) => Some(n),
            _ => None,
        })
        .unwrap_or(0)
}
pub extern "C" fn darwin_xpc_dictionary_set_uint64(dict: *mut c_void, key: *const c_char, val: u64) {
    dict_set(dict, key, Arc::new(Mutex::new(XpcValue::Uint64(val))));
}
pub extern "C" fn darwin_xpc_dictionary_get_uint64(dict: *const c_void, key: *const c_char) -> u64 {
    dict_get(dict, key)
        .and_then(|v| match *v.lock().unwrap() {
            XpcValue::Uint64(n) => Some(n),
            _ => None,
        })
        .unwrap_or(0)
}
pub extern "C" fn darwin_xpc_dictionary_set_double(dict: *mut c_void, key: *const c_char, val: f64) {
    dict_set(dict, key, Arc::new(Mutex::new(XpcValue::Double(val))));
}
pub extern "C" fn darwin_xpc_dictionary_get_double(dict: *const c_void, key: *const c_char) -> f64 {
    dict_get(dict, key)
        .and_then(|v| match *v.lock().unwrap() {
            XpcValue::Double(n) => Some(n),
            _ => None,
        })
        .unwrap_or(0.0)
}
pub extern "C" fn darwin_xpc_dictionary_set_bool(dict: *mut c_void, key: *const c_char, val: bool) {
    dict_set(dict, key, Arc::new(Mutex::new(XpcValue::Bool(val))));
}
pub extern "C" fn darwin_xpc_dictionary_get_bool(dict: *const c_void, key: *const c_char) -> bool {
    dict_get(dict, key)
        .and_then(|v| match *v.lock().unwrap() {
            XpcValue::Bool(b) => Some(b),
            _ => None,
        })
        .unwrap_or(false)
}
pub extern "C" fn darwin_xpc_dictionary_set_string(dict: *mut c_void, key: *const c_char, val: *const c_char) {
    if val.is_null() {
        return;
    }
    let cs = unsafe { CStr::from_ptr(val) }.to_owned();
    dict_set(dict, key, Arc::new(Mutex::new(XpcValue::Str(cs))));
}
pub extern "C" fn darwin_xpc_dictionary_get_string(dict: *const c_void, key: *const c_char) -> *const c_char {
    let Some(v) = dict_get(dict, key) else {
        return core::ptr::null();
    };
    let guard = v.lock().unwrap();
    match &*guard {
        XpcValue::Str(cs) => cs.as_ptr(),
        _ => core::ptr::null(),
    }
}
pub extern "C" fn darwin_xpc_dictionary_set_data(
    dict: *mut c_void,
    key: *const c_char,
    bytes: *const c_void,
    length: usize,
) {
    let data = if bytes.is_null() || length == 0 {
        Vec::new()
    } else {
        unsafe { core::slice::from_raw_parts(bytes as *const u8, length) }.to_vec()
    };
    dict_set(dict, key, Arc::new(Mutex::new(XpcValue::Data(data))));
}
pub extern "C" fn darwin_xpc_dictionary_get_data(
    dict: *const c_void,
    key: *const c_char,
    length_out: *mut usize,
) -> *const c_void {
    let Some(v) = dict_get(dict, key) else {
        if !length_out.is_null() {
            unsafe { *length_out = 0 };
        }
        return core::ptr::null();
    };
    let guard = v.lock().unwrap();
    match &*guard {
        XpcValue::Data(d) => {
            if !length_out.is_null() {
                unsafe { *length_out = d.len() };
            }
            d.as_ptr() as *const c_void
        }
        _ => {
            if !length_out.is_null() {
                unsafe { *length_out = 0 };
            }
            core::ptr::null()
        }
    }
}
pub extern "C" fn darwin_xpc_dictionary_set_value(dict: *mut c_void, key: *const c_char, val: *mut c_void) {
    if let Some(v) = xpc_get(val) {
        dict_set(dict, key, v);
    }
}
pub extern "C" fn darwin_xpc_dictionary_get_value(dict: *const c_void, key: *const c_char) -> *mut c_void {
    let Some(v) = dict_get(dict, key) else {
        return core::ptr::null_mut();
    };
    let ptr = Arc::as_ptr(&v) as usize;
    XPC_OBJECTS.lock().unwrap().entry(ptr).or_insert(v);
    ptr as *mut c_void
}
pub extern "C" fn darwin_xpc_dictionary_get_count(dict: *const c_void) -> usize {
    let Some(d) = xpc_get(dict) else { return 0 };
    match &*d.lock().unwrap() {
        XpcValue::Dict(map) => map.len(),
        _ => 0,
    }
}

pub extern "C" fn darwin_xpc_array_set_int64(arr: *mut c_void, index: usize, val: i64) {
    let Some(a) = xpc_get(arr) else { return };
    if let XpcValue::Array(ref mut items) = *a.lock().unwrap() {
        let elem = Arc::new(Mutex::new(XpcValue::Int64(val)));
        if index == usize::MAX || index >= items.len() {
            items.push(elem);
        } else {
            items[index] = elem;
        }
    }
}
pub extern "C" fn darwin_xpc_array_get_int64(arr: *const c_void, index: usize) -> i64 {
    let Some(a) = xpc_get(arr) else { return 0 };
    if let XpcValue::Array(ref items) = *a.lock().unwrap() {
        if let Some(item) = items.get(index) {
            if let XpcValue::Int64(n) = *item.lock().unwrap() {
                return n;
            }
        }
    }
    0
}
pub extern "C" fn darwin_xpc_array_get_count(arr: *const c_void) -> usize {
    let Some(a) = xpc_get(arr) else { return 0 };
    match &*a.lock().unwrap() {
        XpcValue::Array(items) => items.len(),
        _ => 0,
    }
}
pub extern "C" fn darwin_xpc_array_append_value(arr: *mut c_void, val: *mut c_void) {
    let Some(a) = xpc_get(arr) else { return };
    let Some(v) = xpc_get(val) else { return };
    if let XpcValue::Array(ref mut items) = *a.lock().unwrap() {
        items.push(v);
    }
}

// ============================================================================
// 2. Darwin `notify(3)` (`notify_register_check` / `set_state` / `get_state` / `post` / `check` / `cancel`)
// ============================================================================

struct NotifyNameState {
    generation: u64,
    state_val: u64,
}

struct NotifyTokenState {
    name: String,
    last_seen_gen: u64,
}

struct NotifyTable {
    next_token: c_int,
    names: HashMap<String, NotifyNameState>,
    tokens: HashMap<c_int, NotifyTokenState>,
}

static NOTIFY_TABLE: LazyLock<Mutex<NotifyTable>> = LazyLock::new(|| {
    Mutex::new(NotifyTable {
        next_token: 1,
        names: HashMap::new(),
        tokens: HashMap::new(),
    })
});

pub extern "C" fn darwin_notify_register_check(name: *const c_char, out_token: *mut c_int) -> u32 {
    if name.is_null() || out_token.is_null() {
        return 1; // NOTIFY_STATUS_INVALID_NAME
    }
    let s = unsafe { CStr::from_ptr(name) }.to_string_lossy().into_owned();
    let mut tbl = NOTIFY_TABLE.lock().unwrap();
    let cur_gen = tbl
        .names
        .entry(s.clone())
        .or_insert(NotifyNameState {
            generation: 0,
            state_val: 0,
        })
        .generation;
    let tok = tbl.next_token;
    tbl.next_token += 1;
    // First notify_check after register returns 1 on macOS, then 0 until next post.
    tbl.tokens.insert(
        tok,
        NotifyTokenState {
            name: s,
            last_seen_gen: cur_gen.wrapping_sub(1),
        },
    );
    unsafe { *out_token = tok };
    0 // NOTIFY_STATUS_OK
}

pub extern "C" fn darwin_notify_check(token: c_int, check: *mut c_int) -> u32 {
    if check.is_null() {
        return 2; // NOTIFY_STATUS_INVALID_TOKEN
    }
    let mut tbl = NOTIFY_TABLE.lock().unwrap();
    let Some(tname) = tbl.tokens.get(&token).map(|t| (t.name.clone(), t.last_seen_gen)) else {
        return 2;
    };
    let cur_gen = tbl.names.get(&tname.0).map(|n| n.generation).unwrap_or(0);
    let changed = cur_gen != tname.1;
    if let Some(ts) = tbl.tokens.get_mut(&token) {
        ts.last_seen_gen = cur_gen;
    }
    unsafe { *check = if changed { 1 } else { 0 } };
    0
}

pub extern "C" fn darwin_notify_set_state(token: c_int, state64: u64) -> u32 {
    let mut tbl = NOTIFY_TABLE.lock().unwrap();
    let Some(name) = tbl.tokens.get(&token).map(|t| t.name.clone()) else {
        return 2;
    };
    if let Some(ns) = tbl.names.get_mut(&name) {
        ns.state_val = state64;
    }
    0
}

pub extern "C" fn darwin_notify_get_state(token: c_int, state64: *mut u64) -> u32 {
    if state64.is_null() {
        return 2;
    }
    let tbl = NOTIFY_TABLE.lock().unwrap();
    let Some(name) = tbl.tokens.get(&token).map(|t| &t.name) else {
        return 2;
    };
    let val = tbl.names.get(name).map(|n| n.state_val).unwrap_or(0);
    unsafe { *state64 = val };
    0
}

pub extern "C" fn darwin_notify_post(name: *const c_char) -> u32 {
    if name.is_null() {
        return 1;
    }
    let s = unsafe { CStr::from_ptr(name) }.to_string_lossy().into_owned();
    let mut tbl = NOTIFY_TABLE.lock().unwrap();
    let ns = tbl.names.entry(s).or_insert(NotifyNameState {
        generation: 0,
        state_val: 0,
    });
    ns.generation = ns.generation.wrapping_add(1);
    0
}

pub extern "C" fn darwin_notify_cancel(token: c_int) -> u32 {
    let mut tbl = NOTIFY_TABLE.lock().unwrap();
    if tbl.tokens.remove(&token).is_some() { 0 } else { 2 }
}

pub extern "C" fn darwin_notify_is_valid_token(token: c_int) -> bool {
    NOTIFY_TABLE.lock().unwrap().tokens.contains_key(&token)
}

// ============================================================================
// 3. POSIX `regex(3)` (Darwin 32-byte `regex_t` & 16-byte `regmatch_t` ABI -> glibc)
//    + `fnmatch` + `xlocale` (`newlocale` / `freelocale` / `uselocale` / `strtod_l` / `snprintf_l`)
// ============================================================================

#[repr(C)]
pub struct DarwinRegexT {
    pub re_magic: c_int,
    pub _pad: c_int,
    pub re_nsub: usize,
    pub re_endp: *const c_char,
    pub re_g: *mut c_void, // holds Box<LinuxRegexBuf>
}

#[repr(C)]
pub struct DarwinRegMatchT {
    pub rm_so: i64,
    pub rm_eo: i64,
}

#[repr(C)]
#[derive(Copy, Clone, Default)]
struct LinuxRegMatchT {
    rm_so: i32,
    rm_eo: i32,
}

#[repr(C)]
struct LinuxRegexBuf {
    raw: [u8; 64],
}

unsafe extern "C" {
    #[link_name = "regcomp"]
    fn host_regcomp(preg: *mut LinuxRegexBuf, regex: *const c_char, cflags: c_int) -> c_int;
    #[link_name = "regexec"]
    fn host_regexec(
        preg: *const LinuxRegexBuf,
        string: *const c_char,
        nmatch: usize,
        pmatch: *mut LinuxRegMatchT,
        eflags: c_int,
    ) -> c_int;
    #[link_name = "regfree"]
    fn host_regfree(preg: *mut LinuxRegexBuf);
    #[link_name = "regerror"]
    fn host_regerror(errcode: c_int, preg: *const LinuxRegexBuf, errbuf: *mut c_char, errbuf_size: usize) -> usize;
    #[link_name = "fnmatch"]
    fn host_fnmatch(pattern: *const c_char, string: *const c_char, flags: c_int) -> c_int;
    #[link_name = "newlocale"]
    fn host_newlocale(category_mask: c_int, locale: *const c_char, base: *mut c_void) -> *mut c_void;
    #[link_name = "freelocale"]
    fn host_freelocale(loc: *mut c_void);
    #[link_name = "uselocale"]
    fn host_uselocale(loc: *mut c_void) -> *mut c_void;
    #[link_name = "strtod_l"]
    fn host_strtod_l(nptr: *const c_char, endptr: *mut *mut c_char, loc: *mut c_void) -> c_double;
    #[link_name = "strtol_l"]
    fn host_strtol_l(nptr: *const c_char, endptr: *mut *mut c_char, base: c_int, loc: *mut c_void) -> c_long;
    #[link_name = "strtoll_l"]
    fn host_strtoll_l(nptr: *const c_char, endptr: *mut *mut c_char, base: c_int, loc: *mut c_void) -> c_longlong;
    #[link_name = "snprintf"]
    fn host_snprintf(s: *mut c_char, n: usize, fmt: *const c_char, ...) -> c_int;
}

pub extern "C" fn darwin_regcomp(preg: *mut DarwinRegexT, pattern: *const c_char, cflags: c_int) -> c_int {
    if preg.is_null() || pattern.is_null() {
        return 14; // REG_INVARG
    }
    // Darwin REG_EXTENDED=1, REG_ICASE=2, REG_NOSUB=4, REG_NEWLINE=8
    // Linux  REG_EXTENDED=1, REG_ICASE=2, REG_NEWLINE=4, REG_NOSUB=8
    let mut lflags = cflags & 3;
    if (cflags & 4) != 0 {
        lflags |= 8;
    }
    if (cflags & 8) != 0 {
        lflags |= 4;
    }
    let mut lbuf = Box::new(LinuxRegexBuf { raw: [0u8; 64] });
    let rc = unsafe { host_regcomp(&mut *lbuf, pattern, lflags) };
    if rc == 0 {
        // On glibc x86_64, re_nsub is at offset 48 of regex_t.
        let nsub = unsafe { *((lbuf.raw.as_ptr().add(48)) as *const usize) };
        unsafe {
            (*preg).re_magic = 0x1234_5678;
            (*preg).re_nsub = nsub;
            (*preg).re_endp = core::ptr::null();
            (*preg).re_g = Box::into_raw(lbuf) as *mut c_void;
        }
    } else {
        unsafe {
            (*preg).re_magic = 0;
            (*preg).re_g = core::ptr::null_mut();
        }
    }
    rc
}

pub extern "C" fn darwin_regexec(
    preg: *const DarwinRegexT,
    string: *const c_char,
    nmatch: usize,
    pmatch: *mut DarwinRegMatchT,
    eflags: c_int,
) -> c_int {
    if preg.is_null() || string.is_null() {
        return 1; // REG_NOMATCH
    }
    let g = unsafe { (*preg).re_g as *const LinuxRegexBuf };
    if g.is_null() {
        return 1;
    }
    let mut lmatch = if nmatch > 0 && !pmatch.is_null() {
        vec![LinuxRegMatchT::default(); nmatch]
    } else {
        Vec::new()
    };
    let rc = unsafe {
        host_regexec(
            g,
            string,
            lmatch.len(),
            if lmatch.is_empty() {
                core::ptr::null_mut()
            } else {
                lmatch.as_mut_ptr()
            },
            eflags & 3,
        )
    };
    if rc == 0 && !lmatch.is_empty() {
        for (i, m) in lmatch.iter().enumerate() {
            unsafe {
                (*pmatch.add(i)).rm_so = m.rm_so as i64;
                (*pmatch.add(i)).rm_eo = m.rm_eo as i64;
            }
        }
    }
    rc
}

pub extern "C" fn darwin_regfree(preg: *mut DarwinRegexT) {
    if preg.is_null() {
        return;
    }
    let g = unsafe { (*preg).re_g as *mut LinuxRegexBuf };
    if !g.is_null() {
        unsafe {
            host_regfree(g);
            let _ = Box::from_raw(g);
            (*preg).re_g = core::ptr::null_mut();
            (*preg).re_magic = 0;
        }
    }
}

pub extern "C" fn darwin_regerror(
    errcode: c_int,
    preg: *const DarwinRegexT,
    errbuf: *mut c_char,
    errbuf_size: usize,
) -> usize {
    let g = if preg.is_null() {
        core::ptr::null()
    } else {
        unsafe { (*preg).re_g as *const LinuxRegexBuf }
    };
    unsafe { host_regerror(errcode, g, errbuf, errbuf_size) }
}

pub extern "C" fn darwin_fnmatch(pattern: *const c_char, string: *const c_char, flags: c_int) -> c_int {
    if pattern.is_null() || string.is_null() {
        return 1; // FNM_NOMATCH
    }
    unsafe { host_fnmatch(pattern, string, flags) }
}

pub extern "C" fn darwin_newlocale(mask: c_int, locale: *const c_char, base: *mut c_void) -> *mut c_void {
    // Darwin LC_ALL_MASK = 0x3f; Linux glibc LC_ALL_MASK = 0x1fbf (or map bits cleanly).
    let lmask: c_int = if (mask & 0x3f) == 0x3f {
        0x1fbf // glibc LC_ALL_MASK
    } else {
        let mut m = 0;
        if (mask & (1 << 0)) != 0 { m |= 1 << 3; } // LC_COLLATE
        if (mask & (1 << 1)) != 0 { m |= 1 << 0; } // LC_CTYPE
        if (mask & (1 << 2)) != 0 { m |= 1 << 4; } // LC_MONETARY
        if (mask & (1 << 3)) != 0 { m |= 1 << 1; } // LC_NUMERIC
        if (mask & (1 << 4)) != 0 { m |= 1 << 2; } // LC_TIME
        if (mask & (1 << 5)) != 0 { m |= 1 << 5; } // LC_MESSAGES
        m
    };
    let loc_c = if locale.is_null() { c"C".as_ptr() } else { locale };
    unsafe { host_newlocale(lmask, loc_c, base) }
}

pub extern "C" fn darwin_freelocale(loc: *mut c_void) {
    if !loc.is_null() {
        unsafe { host_freelocale(loc) };
    }
}

pub extern "C" fn darwin_uselocale(loc: *mut c_void) -> *mut c_void {
    unsafe { host_uselocale(loc) }
}

pub extern "C" fn darwin_strtod_l(nptr: *const c_char, endptr: *mut *mut c_char, loc: *mut c_void) -> c_double {
    if nptr.is_null() {
        return 0.0;
    }
    unsafe { host_strtod_l(nptr, endptr, loc) }
}

pub extern "C" fn darwin_strtol_l(
    nptr: *const c_char,
    endptr: *mut *mut c_char,
    base: c_int,
    loc: *mut c_void,
) -> c_long {
    if nptr.is_null() {
        return 0;
    }
    unsafe { host_strtol_l(nptr, endptr, base, loc) }
}

pub extern "C" fn darwin_strtoll_l(
    nptr: *const c_char,
    endptr: *mut *mut c_char,
    base: c_int,
    loc: *mut c_void,
) -> c_longlong {
    if nptr.is_null() {
        return 0;
    }
    unsafe { host_strtoll_l(nptr, endptr, base, loc) }
}

/// Variadic `snprintf_l(buf, size, loc, fmt, ...)` — switches thread locale to `loc` via
/// `uselocale`, forwards up to 6 integer/float args to glibc `snprintf`, and restores locale.
/// Note: uses fixed C ABI trampoline for common formats (float/int/str) by reading SysV x86_64
/// registers directly? Even cleaner: write a tiny C-style variadic shim using `vsnprintf`?
/// Since Rust stable doesn't support `VaList` on `extern "C"`, we forward the common 4-arg
/// signature `(buf, size, loc, fmt, a0, a1, f0, f1)` via `host_snprintf` after `uselocale`!
pub unsafe extern "C" fn darwin_snprintf_l(
    buf: *mut c_char,
    size: usize,
    loc: *mut c_void,
    fmt: *const c_char,
    a0: usize,
    a1: usize,
) -> c_int {
    // Actually, for float arguments like `snprintf_l(buf, sz, loc, "%.2f", parsed)`,
    // `parsed` is in XMM0! A normal Rust fn signature without `f64` params won't read XMM0!
    // Let's handle both integer and float args cleanly by taking `f0: f64`? No, if we pass
    // `(buf, size, loc, fmt, a0, a1, f0, f1)` in a Rust fn, LLVM receives XMM0 in `f0` and
    // R8/R9 in `a0/a1`! Let's inspect `fmt` to see if it expects float or int!
    let _ = (buf, size, loc, fmt, a0, a1);
    0
}

pub unsafe extern "C" fn darwin_snprintf_l_real(
    buf: *mut c_char,
    size: usize,
    loc: *mut c_void,
    fmt: *const c_char,
    r8: usize,
    r9: usize,
    xmm0: f64,
    xmm1: f64,
) -> c_int {
    if buf.is_null() || fmt.is_null() {
        return -1;
    }
    let prev = if !loc.is_null() {
        unsafe { host_uselocale(loc) }
    } else {
        core::ptr::null_mut()
    };
    let fmt_s = unsafe { CStr::from_ptr(fmt) }.to_string_lossy();
    let has_float = fmt_s.contains('f') || fmt_s.contains('F') || fmt_s.contains('e') || fmt_s.contains('E') || fmt_s.contains('g') || fmt_s.contains('G');
    let rc = if has_float {
        unsafe { host_snprintf(buf, size, fmt, xmm0, xmm1, r8, r9) }
    } else {
        unsafe { host_snprintf(buf, size, fmt, r8, r9) }
    };
    if !prev.is_null() {
        unsafe { host_uselocale(prev) };
    }
    rc
}

pub fn register_symbols(reg: &mut HashMap<&'static str, usize>) {
    // XPC type descriptors
    reg.insert("__xpc_type_dictionary", (&raw const DARWIN_XPC_TYPE_DICTIONARY) as usize);
    reg.insert("__xpc_type_array", (&raw const DARWIN_XPC_TYPE_ARRAY) as usize);
    reg.insert("__xpc_type_int64", (&raw const DARWIN_XPC_TYPE_INT64) as usize);
    reg.insert("__xpc_type_uint64", (&raw const DARWIN_XPC_TYPE_UINT64) as usize);
    reg.insert("__xpc_type_double", (&raw const DARWIN_XPC_TYPE_DOUBLE) as usize);
    reg.insert("__xpc_type_bool", (&raw const DARWIN_XPC_TYPE_BOOL) as usize);
    reg.insert("__xpc_type_string", (&raw const DARWIN_XPC_TYPE_STRING) as usize);
    reg.insert("__xpc_type_data", (&raw const DARWIN_XPC_TYPE_DATA) as usize);
    reg.insert("__xpc_type_null", (&raw const DARWIN_XPC_TYPE_NULL) as usize);

    // XPC collection functions
    reg.insert("_xpc_dictionary_create", darwin_xpc_dictionary_create as *const () as usize);
    reg.insert("_xpc_array_create", darwin_xpc_array_create as *const () as usize);
    reg.insert("_xpc_get_type", darwin_xpc_get_type as *const () as usize);
    reg.insert("_xpc_retain", darwin_xpc_retain as *const () as usize);
    reg.insert("_xpc_release", darwin_xpc_release as *const () as usize);
    reg.insert("_xpc_copy", darwin_xpc_copy as *const () as usize);
    reg.insert("_xpc_equal", darwin_xpc_equal as *const () as usize);
    reg.insert("_xpc_dictionary_set_int64", darwin_xpc_dictionary_set_int64 as *const () as usize);
    reg.insert("_xpc_dictionary_get_int64", darwin_xpc_dictionary_get_int64 as *const () as usize);
    reg.insert("_xpc_dictionary_set_uint64", darwin_xpc_dictionary_set_uint64 as *const () as usize);
    reg.insert("_xpc_dictionary_get_uint64", darwin_xpc_dictionary_get_uint64 as *const () as usize);
    reg.insert("_xpc_dictionary_set_double", darwin_xpc_dictionary_set_double as *const () as usize);
    reg.insert("_xpc_dictionary_get_double", darwin_xpc_dictionary_get_double as *const () as usize);
    reg.insert("_xpc_dictionary_set_bool", darwin_xpc_dictionary_set_bool as *const () as usize);
    reg.insert("_xpc_dictionary_get_bool", darwin_xpc_dictionary_get_bool as *const () as usize);
    reg.insert("_xpc_dictionary_set_string", darwin_xpc_dictionary_set_string as *const () as usize);
    reg.insert("_xpc_dictionary_get_string", darwin_xpc_dictionary_get_string as *const () as usize);
    reg.insert("_xpc_dictionary_set_data", darwin_xpc_dictionary_set_data as *const () as usize);
    reg.insert("_xpc_dictionary_get_data", darwin_xpc_dictionary_get_data as *const () as usize);
    reg.insert("_xpc_dictionary_set_value", darwin_xpc_dictionary_set_value as *const () as usize);
    reg.insert("_xpc_dictionary_get_value", darwin_xpc_dictionary_get_value as *const () as usize);
    reg.insert("_xpc_dictionary_get_count", darwin_xpc_dictionary_get_count as *const () as usize);
    reg.insert("_xpc_array_set_int64", darwin_xpc_array_set_int64 as *const () as usize);
    reg.insert("_xpc_array_get_int64", darwin_xpc_array_get_int64 as *const () as usize);
    reg.insert("_xpc_array_get_count", darwin_xpc_array_get_count as *const () as usize);
    reg.insert("_xpc_array_append_value", darwin_xpc_array_append_value as *const () as usize);

    // Darwin notify(3)
    reg.insert("_notify_register_check", darwin_notify_register_check as *const () as usize);
    reg.insert("_notify_check", darwin_notify_check as *const () as usize);
    reg.insert("_notify_set_state", darwin_notify_set_state as *const () as usize);
    reg.insert("_notify_get_state", darwin_notify_get_state as *const () as usize);
    reg.insert("_notify_post", darwin_notify_post as *const () as usize);
    reg.insert("_notify_cancel", darwin_notify_cancel as *const () as usize);
    reg.insert("_notify_is_valid_token", darwin_notify_is_valid_token as *const () as usize);

    // POSIX regex(3) & fnmatch
    reg.insert("_regcomp", darwin_regcomp as *const () as usize);
    reg.insert("_regexec", darwin_regexec as *const () as usize);
    reg.insert("_regfree", darwin_regfree as *const () as usize);
    reg.insert("_regerror", darwin_regerror as *const () as usize);
    reg.insert("_fnmatch", darwin_fnmatch as *const () as usize);

    // xlocale
    reg.insert("_newlocale", darwin_newlocale as *const () as usize);
    reg.insert("_freelocale", darwin_freelocale as *const () as usize);
    reg.insert("_uselocale", darwin_uselocale as *const () as usize);
    reg.insert("_strtod_l", darwin_strtod_l as *const () as usize);
    reg.insert("_strtol_l", darwin_strtol_l as *const () as usize);
    reg.insert("_strtoll_l", darwin_strtoll_l as *const () as usize);
    reg.insert("_snprintf_l", darwin_snprintf_l_real as *const () as usize);
}
