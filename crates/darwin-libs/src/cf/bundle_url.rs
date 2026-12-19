use super::*;

pub(super) fn bundle_root_from_exe() -> String {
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

pub(super) fn app_name_from_exe() -> String {
    let exe = crate::get_executable_path();
    std::path::Path::new(&exe)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("MacApp")
        .to_string()
}

pub(super) fn bundle_path_of(bundle: *const c_void) -> String {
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

pub(super) static BUNDLE_INFO_DICT_CACHE: crate::StateMap<String, usize> = crate::StateMap::new();

pub(super) fn read_info_plist_in_dir(raw: &str) -> Option<String> {
    let mut dir = std::path::PathBuf::from(raw);
    if !dir.exists() {
        dir = std::path::PathBuf::from(darwin_sys::vfs::translate_path_str(raw));
    }
    let candidates = [
        dir.join("Contents").join("Info.plist"),
        dir.join("Resources").join("Info.plist"),
        dir.join("Versions").join("Current").join("Resources").join("Info.plist"),
        dir.join("Info.plist"),
    ];
    candidates.iter().find_map(|p| std::fs::read_to_string(p).ok())
}

pub(super) fn bundle_info_dict_cached(bundle: *const c_void) -> *mut c_void {
    let path = bundle_path_of(bundle);
    if let Some(&ptr) = BUNDLE_INFO_DICT_CACHE.lock().get(&path) {
        return ptr as *mut c_void;
    }
    let dict_ptr = if let Some(xml) = read_info_plist_in_dir(&path) {
        let parsed = parse_prefs_plist(&xml);
        let mut m = HashMap::with_capacity(parsed.len());
        for (k, v) in parsed {
            let cf_k = create_cf_string_from_str(&k) as usize;
            m.insert(cf_k, v);
        }
        alloc_cf(CfKind::Dictionary, CfPayload::Dictionary(m)) as usize
    } else {
        0
    };
    BUNDLE_INFO_DICT_CACHE.lock().insert(path, dict_ptr);
    dict_ptr as *mut c_void
}

pub(super) fn bundle_info_value(bundle: *const c_void, key_str: &str) -> *const c_void {
    let dict = bundle_info_dict_cached(bundle);
    if dict.is_null() {
        return core::ptr::null();
    }
    let Some(obj) = (unsafe { as_cf_obj(dict) }) else {
        return core::ptr::null();
    };
    if let CfPayload::Dictionary(ref map) = obj.payload {
        for (&k, &v) in map {
            if read_cf_string(k as *const c_void).as_deref() == Some(key_str) {
                return v as *const c_void;
            }
        }
    }
    core::ptr::null()
}

pub extern "C" fn cf_bundle_get_info_dictionary(bundle: *const c_void) -> *mut c_void {
    let dict = bundle_info_dict_cached(bundle);
    if !dict.is_null() {
        return dict;
    }
    // Return an empty dictionary rather than NULL so callers expecting a non-null InfoDictionary work.
    alloc_cf(CfKind::Dictionary, CfPayload::Dictionary(HashMap::new()))
}

pub extern "C" fn cf_bundle_copy_info_dictionary_in_directory(
    bundle_url: *const c_void,
) -> *mut c_void {
    let Some(raw) = read_cf_url_path(bundle_url) else {
        return core::ptr::null_mut();
    };
    let Some(xml) = read_info_plist_in_dir(&raw) else {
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
    bundle: *const c_void,
    key: *const c_void,
) -> *const c_void {
    let key_str = read_cf_string(key).unwrap_or_default();
    if !key_str.is_empty() {
        let val = bundle_info_value(bundle, &key_str);
        if !val.is_null() {
            return val;
        }
    }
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
            if path.contains("://") {
                return create_cf_string_from_str(&super::parse_url_parts(path).3);
            }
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

pub(super) static CF_BOOLEAN_TRUE_OBJ: CfObject = CfObject {
    isa: &raw const crate::objc::OBJC_CLASS_NSOBJECT,
    magic: CF_HEAP_MAGIC,
    kind: CfKind::Boolean,
    refcount: AtomicUsize::new(1 << 30),
    payload: CfPayload::Boolean(true),
};
pub(super) static CF_BOOLEAN_FALSE_OBJ: CfObject = CfObject {
    isa: &raw const crate::objc::OBJC_CLASS_NSOBJECT,
    magic: CF_HEAP_MAGIC,
    kind: CfKind::Boolean,
    refcount: AtomicUsize::new(1 << 30),
    payload: CfPayload::Boolean(false),
};
pub(super) static CF_MAIN_RUNLOOP_OBJ: CfObject = CfObject {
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

pub(super) static UUID_INTERN: crate::StateMap<[u8; 16], usize> = crate::StateMap::new();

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
    let mut guard = UUID_INTERN.lock();
    let map = &mut *guard;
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
    let mut fa: f64 = 0.0;
    let mut fb: f64 = 0.0;
    if cf_number_get_value(a, 6, (&raw mut fa) as *mut c_void) != 0
        && cf_number_get_value(b, 6, (&raw mut fb) as *mut c_void) != 0
    {
        return u8::from(fa == fb);
    }
    if let (Some(oa), Some(ob)) = (unsafe { as_cf_obj(a) }, unsafe { as_cf_obj(b) }) {
        match (&oa.payload, &ob.payload) {
            (CfPayload::Dictionary(ma), CfPayload::Dictionary(mb)) => {
                if ma.len() != mb.len() {
                    return 0;
                }
                for (&ka, &va) in ma {
                    let Some(vb) = super::collections::dict_find_value(mb, ka as *const c_void) else {
                        return 0;
                    };
                    if cf_equal(va as *const c_void, vb as *const c_void) == 0 {
                        return 0;
                    }
                }
                return 1;
            }
            (CfPayload::Array(va), CfPayload::Array(vb)) => {
                if oa.kind != ob.kind || va.len() != vb.len() {
                    return 0;
                }
                if oa.kind == CfKind::Set {
                    for &xa in va {
                        if !vb.iter().any(|&xb| cf_equal(xa as *const c_void, xb as *const c_void) != 0) {
                            return 0;
                        }
                    }
                    return 1;
                }
                for (xa, xb) in va.iter().zip(vb.iter()) {
                    if cf_equal(*xa as *const c_void, *xb as *const c_void) == 0 {
                        return 0;
                    }
                }
                return 1;
            }
            _ => {}
        }
    }
    // Compare dictionary (CFDictionary or NSConstantDictionary) against dictionary
    let dict_entries = |p: *const c_void| -> Option<Vec<(*const c_void, *const c_void)>> {
        if let Some(o) = unsafe { as_cf_obj(p) } {
            if let CfPayload::Dictionary(ref m) = o.payload {
                return Some(m.iter().map(|(&k, &v)| (k as *const c_void, v as *const c_void)).collect());
            }
        }
        if let Some((ks, vs)) = unsafe { super::collections::as_constant_dict(p) } {
            return Some(ks.iter().copied().zip(vs.iter().copied()).collect());
        }
        None
    };
    if let (Some(da), Some(db)) = (dict_entries(a), dict_entries(b)) {
        if da.len() != db.len() {
            return 0;
        }
        for (ka, va) in da {
            let vb = cf_dictionary_get_value(b, ka);
            if cf_equal(va, vb) == 0 {
                return 0;
            }
        }
        return 1;
    }
    // Compare array (CFArray or NSConstantArray) against array
    let arr_entries = |p: *const c_void| -> Option<Vec<*const c_void>> {
        if let Some(o) = unsafe { as_cf_obj(p) } {
            if o.kind == CfKind::Array {
                if let CfPayload::Array(ref v) = o.payload {
                    return Some(v.iter().map(|&x| x as *const c_void).collect());
                }
            }
        }
        if let Some(items) = unsafe { super::collections::as_constant_array(p) } {
            return Some(items.to_vec());
        }
        None
    };
    if let (Some(aa), Some(ab)) = (arr_entries(a), arr_entries(b)) {
        if aa.len() != ab.len() {
            return 0;
        }
        for (xa, xb) in aa.iter().zip(ab.iter()) {
            if cf_equal(*xa, *xb) == 0 {
                return 0;
            }
        }
        return 1;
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
