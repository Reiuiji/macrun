//! `NSError`, `NSDocument` file I/O, and `NSPasteboard` (Wayland/X11 clipboard) helpers.

use super::*;

#[derive(Clone)]
pub(crate) struct NsErrorState {
    pub(crate) domain: String,
    pub(crate) code: isize,
    pub(crate) user_info: usize,
}

#[derive(Clone, Default)]
pub(in crate::objc) struct NsDocumentState {
    pub(in crate::objc) file_url: usize,
    pub(in crate::objc) file_type: String,
    pub(in crate::objc) change_count: isize,
    pub(in crate::objc) raw_data: Vec<u8>,
}

pub(crate) static NS_ERRORS: crate::StateMap<usize, NsErrorState> =
    crate::StateMap::new();
pub(in crate::objc) static NS_DOCUMENTS: crate::StateMap<usize, NsDocumentState> =
    crate::StateMap::new();

pub(in crate::objc) fn create_ns_error(
    self_obj: *mut c_void,
    is_class_factory: bool,
    domain: *const c_void,
    code: isize,
    user_info: *const c_void,
) -> *mut c_void {
    let obj = if is_class_factory || is_objc_class(self_obj) || self_obj.is_null() {
        objc_alloc((&raw const crate::objc_extra::OBJC_CLASS_NSERROR) as *mut c_void)
    } else {
        self_obj
    };
    if !obj.is_null() {
        let dom = cf::read_cf_string(domain).unwrap_or_else(|| "NSCocoaErrorDomain".to_string());
        NS_ERRORS.lock().insert(
            obj as usize,
            NsErrorState {
                domain: dom,
                code,
                user_info: user_info as usize,
            },
        );
    }
    obj
}

pub(in crate::objc) fn ns_error_localized_description(err_ptr: usize) -> String {
    let Some(st) = NS_ERRORS.lock().get(&err_ptr).cloned() else {
        return String::new();
    };
    if st.user_info != 0 {
        let key = cf::create_cf_string_from_str("NSLocalizedDescription");
        let val = cf::cf_dictionary_get_value(st.user_info as *const c_void, key);
        if !val.is_null() {
            if let Some(s) = cf::read_cf_string(val) {
                if !s.is_empty() {
                    return s;
                }
            }
        }
    }
    format!("{} error {}", st.domain, st.code)
}

pub(in crate::objc) fn url_to_host_path(url_obj: *const c_void) -> Option<String> {
    if url_obj.is_null() {
        return None;
    }
    let path_cf = cf::cf_url_copy_file_system_path(url_obj, 0);
    if !path_cf.is_null() {
        if let Some(s) = cf::read_cf_string(path_cf) {
            if !s.is_empty() {
                return Some(darwin_sys::vfs::translate_path_str(&s));
            }
        }
    }
    let s = cf::read_cf_string(url_obj)?;
    if let Some(stripped) = s.strip_prefix("file://") {
        Some(darwin_sys::vfs::translate_path_str(stripped))
    } else if s.starts_with('/') {
        Some(darwin_sys::vfs::translate_path_str(&s))
    } else {
        None
    }
}

pub(in crate::objc) fn write_out_error(out_err: usize, domain: &str, code: isize, msg: &str) {
    if out_err == 0 || !is_valid_ptr(out_err) {
        return;
    }
    let dict = cf::cf_dictionary_create_mutable(
        core::ptr::null(),
        0,
        core::ptr::null(),
        core::ptr::null(),
    );
    if !dict.is_null() {
        let k = cf::create_cf_string_from_str("NSLocalizedDescription");
        let v = cf::create_cf_string_from_str(msg);
        cf::cf_dictionary_set_value(dict, k, v);
    }
    let err = create_ns_error(
        core::ptr::null_mut(),
        true,
        cf::create_cf_string_from_str(domain),
        code,
        dict,
    );
    unsafe {
        *(out_err as *mut *mut c_void) = err;
    }
}

pub(in crate::objc) fn ns_document_read_from_data(
    doc: usize,
    data_obj: *const c_void,
    of_type: *const c_void,
) -> bool {
    if data_obj.is_null() {
        return false;
    }
    let len = cf::cf_data_get_length(data_obj).max(0) as usize;
    let ptr = cf::cf_data_get_byte_ptr(data_obj);
    let bytes = if len > 0 && !ptr.is_null() {
        unsafe { core::slice::from_raw_parts(ptr, len) }.to_vec()
    } else {
        Vec::new()
    };
    let mut g = NS_DOCUMENTS.lock();
    let st = g.entry(doc).or_default();
    st.raw_data = bytes;
    if let Some(t) = cf::read_cf_string(of_type).filter(|s| !s.is_empty()) {
        st.file_type = t;
    }
    true
}

pub(in crate::objc) fn ns_document_read_from_url(
    doc_obj: *mut c_void,
    url_obj: *const c_void,
    of_type: *const c_void,
    out_err: usize,
) -> bool {
    let Some(path) = url_to_host_path(url_obj) else {
        write_out_error(out_err, "NSCocoaErrorDomain", 260, "Invalid file URL");
        return false;
    };
    match std::fs::read(&path) {
        Ok(bytes) => {
            let data = cf::cf_data_create(core::ptr::null(), bytes.as_ptr(), bytes.len() as isize);
            {
                let mut g = NS_DOCUMENTS.lock();
                let st = g.entry(doc_obj as usize).or_default();
                st.file_url = url_obj as usize;
                st.raw_data = bytes;
                if let Some(t) = cf::read_cf_string(of_type).filter(|s| !s.is_empty()) {
                    st.file_type = t;
                }
            }
            // If the guest subclass overrides `readFromData:ofType:error:`, invoke it.
            let sel = sel_register_name(c"readFromData:ofType:error:".as_ptr());
            let imp = resolve_macho_imp(doc_obj, sel);
            if imp != 0 {
                let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void, *mut c_void, usize) -> u8 =
                    unsafe { core::mem::transmute(imp) };
                return f(doc_obj, sel, data, of_type as *mut c_void, out_err) != 0;
            }
            true
        }
        Err(e) => {
            write_out_error(out_err, "NSPOSIXErrorDomain", e.raw_os_error().unwrap_or(2) as isize, &e.to_string());
            false
        }
    }
}

pub(in crate::objc) fn ns_document_write_to_url(
    doc_obj: *mut c_void,
    url_obj: *const c_void,
    of_type: *const c_void,
    out_err: usize,
) -> bool {
    let Some(path) = url_to_host_path(url_obj) else {
        write_out_error(out_err, "NSCocoaErrorDomain", 512, "Invalid destination URL");
        return false;
    };
    // Prefer guest `dataOfType:error:` override if implemented, else stored `raw_data`.
    let sel = sel_register_name(c"dataOfType:error:".as_ptr());
    let imp = resolve_macho_imp(doc_obj, sel);
    let bytes: Vec<u8> = if imp != 0 {
        let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void, usize) -> *mut c_void =
            unsafe { core::mem::transmute(imp) };
        let data = f(doc_obj, sel, of_type as *mut c_void, out_err);
        if data.is_null() {
            return false;
        }
        let len = cf::cf_data_get_length(data).max(0) as usize;
        let ptr = cf::cf_data_get_byte_ptr(data);
        if len > 0 && !ptr.is_null() {
            unsafe { core::slice::from_raw_parts(ptr, len) }.to_vec()
        } else {
            Vec::new()
        }
    } else {
        NS_DOCUMENTS
            .lock()
            .get(&(doc_obj as usize))
            .map(|s| s.raw_data.clone())
            .unwrap_or_default()
    };
    if let Some(parent) = std::path::Path::new(&path).parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    match std::fs::write(&path, &bytes) {
        Ok(()) => {
            let mut g = NS_DOCUMENTS.lock();
            let st = g.entry(doc_obj as usize).or_default();
            st.file_url = url_obj as usize;
            st.raw_data = bytes;
            st.change_count = 0;
            if let Some(t) = cf::read_cf_string(of_type).filter(|s| !s.is_empty()) {
                st.file_type = t;
            }
            true
        }
        Err(e) => {
            write_out_error(out_err, "NSPOSIXErrorDomain", e.raw_os_error().unwrap_or(5) as isize, &e.to_string());
            false
        }
    }
}

pub(in crate::objc) fn cleanup_doc_and_error(ptr: usize) {
    NS_ERRORS.lock().remove(&ptr);
    NS_DOCUMENTS.lock().remove(&ptr);
}
