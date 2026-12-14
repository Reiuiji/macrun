use super::*;

// ============================================================================
// Apple System Log (`<asl.h>`)
// ============================================================================

pub(crate) struct AslObj {
    pub(crate) kv: HashMap<String, CString>,
}

pub(crate) extern "C" fn darwin_asl_open(
    _ident: *const c_char,
    _facility: *const c_char,
    _opts: u32,
) -> *mut c_void {
    Box::into_raw(Box::new(AslObj { kv: HashMap::new() })) as *mut c_void
}

pub(crate) extern "C" fn darwin_asl_new(_kind: u32) -> *mut c_void {
    Box::into_raw(Box::new(AslObj { kv: HashMap::new() })) as *mut c_void
}

pub(crate) extern "C" fn darwin_asl_free(obj: *mut c_void) {
    if !obj.is_null() {
        unsafe { drop(Box::from_raw(obj as *mut AslObj)) };
    }
}

pub(crate) extern "C" fn darwin_asl_set(
    obj: *mut c_void,
    key: *const c_char,
    val: *const c_char,
) -> c_int {
    if obj.is_null() || key.is_null() {
        return -1;
    }
    let k = unsafe { CStr::from_ptr(key) }.to_string_lossy().into_owned();
    let o = unsafe { &mut *(obj as *mut AslObj) };
    if val.is_null() {
        o.kv.remove(&k);
    } else if let Ok(v) = CString::new(unsafe { CStr::from_ptr(val) }.to_bytes()) {
        o.kv.insert(k, v);
    }
    0
}

pub(crate) extern "C" fn darwin_asl_get(obj: *const c_void, key: *const c_char) -> *const c_char {
    if obj.is_null() || key.is_null() {
        return core::ptr::null();
    }
    let k = unsafe { CStr::from_ptr(key) }.to_string_lossy();
    let o = unsafe { &*(obj as *const AslObj) };
    o.kv.get(k.as_ref())
        .map(|v| v.as_ptr())
        .unwrap_or(core::ptr::null())
}

pub(crate) extern "C" fn darwin_asl_unset(obj: *mut c_void, key: *const c_char) -> c_int {
    if obj.is_null() || key.is_null() {
        return -1;
    }
    let k = unsafe { CStr::from_ptr(key) }.to_string_lossy();
    let o = unsafe { &mut *(obj as *mut AslObj) };
    o.kv.remove(k.as_ref());
    0
}

pub(crate) extern "C" fn darwin_asl_set_query(
    _msg: *mut c_void,
    _key: *const c_char,
    _val: *const c_char,
    _op: u32,
) -> c_int {
    0
}

pub(crate) extern "C" fn darwin_asl_search(_asl: *mut c_void, _msg: *mut c_void) -> *mut c_void {
    core::ptr::null_mut()
}

pub(crate) extern "C" fn darwin_asl_next(_obj: *mut c_void) -> *mut c_void {
    core::ptr::null_mut()
}

pub(crate) extern "C" fn darwin_asl_send(_asl: *mut c_void, _msg: *mut c_void) -> c_int {
    0
}

pub(crate) extern "C" fn darwin_asl_log(
    _asl: *mut c_void,
    _msg: *mut c_void,
    _level: c_int,
    _fmt: *const c_char,
) -> c_int {
    0
}

pub(crate) extern "C" fn darwin_asl_set_filter(_asl: *mut c_void, _filter: c_int) -> c_int {
    0
}

pub(crate) extern "C" fn darwin_asl_file_op(_asl: *mut c_void, _fd: c_int) -> c_int {
    0
}
