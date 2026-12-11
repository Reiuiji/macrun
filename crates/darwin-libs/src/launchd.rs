//! Minimal `launchd` (`launch_data_*` / `launch_msg`) ABI shims for macOS libraries.

use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_int, c_void};

pub const LAUNCH_DATA_DICTIONARY: c_int = 1;
pub const LAUNCH_DATA_ARRAY: c_int = 2;
pub const LAUNCH_DATA_FD: c_int = 3;
pub const LAUNCH_DATA_INTEGER: c_int = 4;
pub const LAUNCH_DATA_REAL: c_int = 5;
pub const LAUNCH_DATA_BOOL: c_int = 6;
pub const LAUNCH_DATA_STRING: c_int = 7;
pub const LAUNCH_DATA_OPAQUE: c_int = 8;
pub const LAUNCH_DATA_ERRNO: c_int = 9;

pub enum LaunchData {
    Dictionary(Vec<(CString, Box<LaunchData>)>),
    Array(Vec<Box<LaunchData>>),
    Fd(c_int),
    Integer(i64),
    Real(f64),
    Bool(bool),
    String(CString),
    Opaque(Vec<u8>),
    Errno(c_int),
}

impl LaunchData {
    fn kind(&self) -> c_int {
        match self {
            LaunchData::Dictionary(_) => LAUNCH_DATA_DICTIONARY,
            LaunchData::Array(_) => LAUNCH_DATA_ARRAY,
            LaunchData::Fd(_) => LAUNCH_DATA_FD,
            LaunchData::Integer(_) => LAUNCH_DATA_INTEGER,
            LaunchData::Real(_) => LAUNCH_DATA_REAL,
            LaunchData::Bool(_) => LAUNCH_DATA_BOOL,
            LaunchData::String(_) => LAUNCH_DATA_STRING,
            LaunchData::Opaque(_) => LAUNCH_DATA_OPAQUE,
            LaunchData::Errno(_) => LAUNCH_DATA_ERRNO,
        }
    }
}

pub extern "C" fn launch_data_alloc(kind: c_int) -> *mut LaunchData {
    let val = match kind {
        LAUNCH_DATA_DICTIONARY => LaunchData::Dictionary(Vec::new()),
        LAUNCH_DATA_ARRAY => LaunchData::Array(Vec::new()),
        LAUNCH_DATA_FD => LaunchData::Fd(-1),
        LAUNCH_DATA_INTEGER => LaunchData::Integer(0),
        LAUNCH_DATA_REAL => LaunchData::Real(0.0),
        LAUNCH_DATA_BOOL => LaunchData::Bool(false),
        LAUNCH_DATA_STRING => LaunchData::String(CString::default()),
        LAUNCH_DATA_OPAQUE => LaunchData::Opaque(Vec::new()),
        LAUNCH_DATA_ERRNO => LaunchData::Errno(0),
        _ => return core::ptr::null_mut(),
    };
    Box::into_raw(Box::new(val))
}

pub extern "C" fn launch_data_new_bool(val: bool) -> *mut LaunchData {
    Box::into_raw(Box::new(LaunchData::Bool(val)))
}

pub extern "C" fn launch_data_new_integer(val: i64) -> *mut LaunchData {
    Box::into_raw(Box::new(LaunchData::Integer(val)))
}

pub extern "C" fn launch_data_new_real(val: f64) -> *mut LaunchData {
    Box::into_raw(Box::new(LaunchData::Real(val)))
}

pub extern "C" fn launch_data_new_string(val: *const c_char) -> *mut LaunchData {
    let s = if val.is_null() {
        CString::default()
    } else {
        unsafe { CStr::from_ptr(val) }.to_owned()
    };
    Box::into_raw(Box::new(LaunchData::String(s)))
}

pub extern "C" fn launch_data_new_opaque(data: *const c_void, size: usize) -> *mut LaunchData {
    let bytes = if data.is_null() || size == 0 {
        Vec::new()
    } else {
        unsafe { core::slice::from_raw_parts(data as *const u8, size) }.to_vec()
    };
    Box::into_raw(Box::new(LaunchData::Opaque(bytes)))
}

pub extern "C" fn launch_data_free(ld: *mut LaunchData) {
    if !ld.is_null() {
        unsafe { drop(Box::from_raw(ld)) };
    }
}

pub extern "C" fn launch_data_get_type(ld: *const LaunchData) -> c_int {
    if ld.is_null() {
        0
    } else {
        unsafe { &*ld }.kind()
    }
}

pub extern "C" fn launch_data_get_integer(ld: *const LaunchData) -> i64 {
    if ld.is_null() {
        return 0;
    }
    match unsafe { &*ld } {
        LaunchData::Integer(v) => *v,
        _ => 0,
    }
}

pub extern "C" fn launch_data_get_errno(ld: *const LaunchData) -> c_int {
    if ld.is_null() {
        return 0;
    }
    match unsafe { &*ld } {
        LaunchData::Errno(e) => *e,
        _ => 0,
    }
}

pub extern "C" fn launch_data_dict_insert(
    dict: *mut LaunchData,
    val: *mut LaunchData,
    key: *const c_char,
) -> bool {
    if dict.is_null() || val.is_null() || key.is_null() {
        return false;
    }
    let key_c = unsafe { CStr::from_ptr(key) }.to_owned();
    let boxed_val = unsafe { Box::from_raw(val) };
    match unsafe { &mut *dict } {
        LaunchData::Dictionary(entries) => {
            if let Some((_, slot)) = entries.iter_mut().find(|(k, _)| k == &key_c) {
                *slot = boxed_val;
            } else {
                entries.push((key_c, boxed_val));
            }
            true
        }
        _ => {
            drop(boxed_val);
            false
        }
    }
}

pub extern "C" fn launch_data_dict_lookup(
    dict: *const LaunchData,
    key: *const c_char,
) -> *mut LaunchData {
    if dict.is_null() || key.is_null() {
        return core::ptr::null_mut();
    }
    let key_c = unsafe { CStr::from_ptr(key) };
    match unsafe { &*dict } {
        LaunchData::Dictionary(entries) => entries
            .iter()
            .find(|(k, _)| k.as_c_str() == key_c)
            .map(|(_, v)| &**v as *const LaunchData as *mut LaunchData)
            .unwrap_or(core::ptr::null_mut()),
        _ => core::ptr::null_mut(),
    }
}

pub extern "C" fn launch_data_array_get_count(arr: *const LaunchData) -> usize {
    if arr.is_null() {
        return 0;
    }
    match unsafe { &*arr } {
        LaunchData::Array(items) => items.len(),
        _ => 0,
    }
}

pub extern "C" fn launch_data_array_get_index(
    arr: *const LaunchData,
    index: usize,
) -> *mut LaunchData {
    if arr.is_null() {
        return core::ptr::null_mut();
    }
    match unsafe { &*arr } {
        LaunchData::Array(items) => items
            .get(index)
            .map(|v| &**v as *const LaunchData as *mut LaunchData)
            .unwrap_or(core::ptr::null_mut()),
        _ => core::ptr::null_mut(),
    }
}

pub extern "C" fn launch_data_array_set_index(
    arr: *mut LaunchData,
    val: *mut LaunchData,
    index: usize,
) -> bool {
    if arr.is_null() || val.is_null() {
        return false;
    }
    let boxed_val = unsafe { Box::from_raw(val) };
    match unsafe { &mut *arr } {
        LaunchData::Array(items) => {
            if index == items.len() {
                items.push(boxed_val);
            } else if index < items.len() {
                items[index] = boxed_val;
            } else {
                items.resize_with(index + 1, || Box::new(LaunchData::Errno(0)));
                items[index] = boxed_val;
            }
            true
        }
        _ => {
            drop(boxed_val);
            false
        }
    }
}

pub extern "C" fn launch_msg(_request: *const LaunchData) -> *mut LaunchData {
    // Signal unsupported launchd IPC without returning null when callers check errno type
    Box::into_raw(Box::new(LaunchData::Errno(darwin_abi::errno::DARWIN_ENOTSUP)))
}

pub fn register_symbols(s: &mut HashMap<&'static str, usize>) {
    macro_rules! reg {
        ($name:expr, $ptr:expr) => {
            s.insert($name, $ptr as *const () as usize);
        };
    }
    reg!("_launch_data_alloc", launch_data_alloc);
    reg!("_launch_data_array_get_count", launch_data_array_get_count);
    reg!("_launch_data_array_get_index", launch_data_array_get_index);
    reg!("_launch_data_array_set_index", launch_data_array_set_index);
    reg!("_launch_data_dict_insert", launch_data_dict_insert);
    reg!("_launch_data_dict_lookup", launch_data_dict_lookup);
    reg!("_launch_data_free", launch_data_free);
    reg!("_launch_data_get_errno", launch_data_get_errno);
    reg!("_launch_data_get_integer", launch_data_get_integer);
    reg!("_launch_data_get_type", launch_data_get_type);
    reg!("_launch_data_new_bool", launch_data_new_bool);
    reg!("_launch_data_new_integer", launch_data_new_integer);
    reg!("_launch_data_new_opaque", launch_data_new_opaque);
    reg!("_launch_data_new_real", launch_data_new_real);
    reg!("_launch_data_new_string", launch_data_new_string);
    reg!("_launch_msg", launch_msg);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_data_dict_array_and_msg_roundtrip() {
        let dict = launch_data_alloc(LAUNCH_DATA_DICTIONARY);
        assert_eq!(launch_data_get_type(dict), LAUNCH_DATA_DICTIONARY);

        let num = launch_data_new_integer(42);
        assert!(launch_data_dict_insert(dict, num, c"Answer".as_ptr()));
        let looked = launch_data_dict_lookup(dict, c"Answer".as_ptr());
        assert_eq!(launch_data_get_type(looked), LAUNCH_DATA_INTEGER);
        assert_eq!(launch_data_get_integer(looked), 42);

        let arr = launch_data_alloc(LAUNCH_DATA_ARRAY);
        let b = launch_data_new_bool(true);
        let r = launch_data_new_real(3.5);
        let st = launch_data_new_string(c"hello".as_ptr());
        let op = launch_data_new_opaque(b"abc".as_ptr() as *const c_void, 3);
        assert!(launch_data_array_set_index(arr, b, 0));
        assert!(launch_data_array_set_index(arr, r, 1));
        assert!(launch_data_array_set_index(arr, st, 2));
        assert!(launch_data_array_set_index(arr, op, 3));
        assert_eq!(launch_data_array_get_count(arr), 4);
        assert_eq!(
            launch_data_get_type(launch_data_array_get_index(arr, 3)),
            LAUNCH_DATA_OPAQUE
        );
        assert!(launch_data_dict_insert(dict, arr, c"Items".as_ptr()));

        let resp = launch_msg(dict);
        assert_eq!(launch_data_get_type(resp), LAUNCH_DATA_ERRNO);
        assert_eq!(launch_data_get_errno(resp), darwin_abi::errno::DARWIN_ENOTSUP);
        launch_data_free(resp);
        launch_data_free(dict);
    }
}
