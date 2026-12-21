use super::*;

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

pub extern "C" fn cf_data_set_length(data: *mut c_void, new_len: isize) {
    if new_len < 0 {
        return;
    }
    if let Some(obj) = unsafe { as_cf_obj(data) } {
        if let CfPayload::Data(ref mut v) = obj.payload {
            v.resize(new_len as usize, 0);
        }
    }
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

pub extern "C" fn cf_data_replace_bytes(
    data: *mut c_void,
    loc: isize,
    len: isize,
    new_bytes: *const u8,
    new_len: isize,
) {
    if loc < 0 || len < 0 || new_len < 0 {
        return;
    }
    if let Some(obj) = unsafe { as_cf_obj(data) } {
        if let CfPayload::Data(ref mut v) = obj.payload {
            let start = (loc as usize).min(v.len());
            let end = start.saturating_add(len as usize).min(v.len());
            let replacement = if !new_bytes.is_null() && new_len > 0 {
                unsafe { core::slice::from_raw_parts(new_bytes, new_len as usize) }
            } else {
                &[]
            };
            v.splice(start..end, replacement.iter().copied());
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

/// Decode a clang-emitted compile-time `NSConstantDictionary` (`@{ ... }` with constant keys/values).
/// Layout on x86_64: `[isa: 8, options: 8, count: 8, keys: *const *const c_void, objs: *const *const c_void]`.
pub(crate) unsafe fn as_constant_dict<'a>(
    ptr: *const c_void,
) -> Option<(&'a [*const c_void], &'a [*const c_void])> {
    if !is_valid_cf_ptr(ptr) {
        return None;
    }
    let isa = unsafe { *(ptr as *const usize) };
    if isa != (&raw const crate::objc_extra::OBJC_CLASS_NSCONSTANTDICTIONARY) as usize {
        return None;
    }
    let count = unsafe { *((ptr as usize + 16) as *const usize) }.min(4096);
    let keys_ptr = unsafe { *((ptr as usize + 24) as *const *const *const c_void) };
    let objs_ptr = unsafe { *((ptr as usize + 32) as *const *const *const c_void) };
    if count == 0 {
        return Some((&[], &[]));
    }
    if keys_ptr.is_null() || objs_ptr.is_null() {
        return None;
    }
    unsafe {
        Some((
            core::slice::from_raw_parts(keys_ptr, count),
            core::slice::from_raw_parts(objs_ptr, count),
        ))
    }
}

/// Decode a clang-emitted compile-time `NSConstantArray` (`@[ ... ]` with constant elements).
/// Layout on x86_64: `[isa: 8, count: 8, objs: *const *const c_void]`.
pub(crate) unsafe fn as_constant_array<'a>(ptr: *const c_void) -> Option<&'a [*const c_void]> {
    if !is_valid_cf_ptr(ptr) {
        return None;
    }
    let isa = unsafe { *(ptr as *const usize) };
    if isa != (&raw const crate::objc::OBJC_CLASS_NSCONSTANTARRAY) as usize {
        return None;
    }
    let count = unsafe { *((ptr as usize + 8) as *const usize) }.min(4096);
    let objs_ptr = unsafe { *((ptr as usize + 16) as *const *const *const c_void) };
    if count == 0 {
        return Some(&[]);
    }
    if objs_ptr.is_null() {
        return None;
    }
    unsafe { Some(core::slice::from_raw_parts(objs_ptr, count)) }
}

pub extern "C" fn cf_array_get_count(arr: *const c_void) -> isize {
    if let Some(obj) = unsafe { as_cf_obj(arr) } {
        if let CfPayload::Array(ref v) = obj.payload {
            return v.len() as isize;
        }
    }
    if let Some(items) = unsafe { as_constant_array(arr) } {
        return items.len() as isize;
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
    if let Some(items) = unsafe { as_constant_array(arr) } {
        return items.get(idx as usize).copied().unwrap_or(core::ptr::null());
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
                if as_cf_obj(v).is_some() {
                    let _ = cf_retain(v as *mut c_void);
                }
                m.insert(k as usize, v as usize);
            }
        }
    }
    alloc_cf(CfKind::Dictionary, CfPayload::Dictionary(m))
}

pub(super) fn dict_find_key_addr(m: &HashMap<usize, usize>, key: *const c_void) -> Option<usize> {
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

pub(super) fn dict_find_value(m: &HashMap<usize, usize>, key: *const c_void) -> Option<usize> {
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
    if let Some((keys, _)) = unsafe { as_constant_dict(dict) } {
        return u8::from(keys.iter().any(|&k| k == key || cf_equal(k, key) != 0));
    }
    0
}

pub extern "C" fn cf_dictionary_get_count(dict: *const c_void) -> isize {
    if let Some(obj) = unsafe { as_cf_obj(dict) } {
        if let CfPayload::Dictionary(ref m) = obj.payload {
            return m.len() as isize;
        }
    }
    if let Some((keys, _)) = unsafe { as_constant_dict(dict) } {
        return keys.len() as isize;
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
            if unsafe { as_cf_obj(val) }.is_some() {
                let _ = cf_retain(val as *mut c_void);
            }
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
                if unsafe { as_cf_obj(val) }.is_some() {
                    let _ = cf_retain(val as *mut c_void);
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
            return;
        }
    }
    if let Some((ks, vs)) = unsafe { as_constant_dict(dict) } {
        for (i, (&k, &v)) in ks.iter().zip(vs.iter()).enumerate() {
            if !keys.is_null() {
                unsafe { *keys.add(i) = k };
            }
            if !values.is_null() {
                unsafe { *values.add(i) = v };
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
    if let Some((keys, vals)) = unsafe { as_constant_dict(dict) } {
        for (&k, &v) in keys.iter().zip(vals.iter()) {
            if k == key || cf_equal(k, key) != 0 {
                return v;
            }
        }
    }
    core::ptr::null()
}

pub extern "C" fn cf_dictionary_apply_function(
    dict: *const c_void,
    applier: Option<extern "C" fn(*const c_void, *const c_void, *mut c_void)>,
    context: *mut c_void,
) {
    let Some(applier) = applier else {
        return;
    };
    let entries: Vec<(usize, usize)> = if let Some(obj) = unsafe { as_cf_obj(dict) } {
        if let CfPayload::Dictionary(ref m) = obj.payload {
            m.iter().map(|(&k, &v)| (k, v)).collect()
        } else {
            return;
        }
    } else if let Some((keys, vals)) = unsafe { as_constant_dict(dict) } {
        keys.iter()
            .zip(vals.iter())
            .map(|(&k, &v)| (k as usize, v as usize))
            .collect()
    } else {
        return;
    };
    for (k, v) in entries {
        applier(k as *const c_void, v as *const c_void, context);
    }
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

/// Range-based attribute runs for mutable `CFAttributedString` / `NSAttributedString`.
/// Maps `a_str_ptr -> Vec<(start_utf16, end_utf16, attr_name, val_ptr)>`.
static CF_ATTR_RUNS: crate::StateMap<usize, Vec<(usize, usize, String, usize)>> =
    crate::StateMap::new();

pub extern "C" fn cf_attributed_string_create_mutable(
    _alloc: *const c_void,
    _max_length: isize,
) -> *mut c_void {
    let string_ref = create_cf_string_from_str("") as usize;
    alloc_cf(
        CfKind::AttributedString,
        CfPayload::AttributedString {
            text: String::new(),
            string_ref,
            attrs: HashMap::new(),
        },
    )
}

pub extern "C" fn cf_attributed_string_replace_string(
    a_str: *mut c_void,
    range: CfRange,
    replacement: *const c_void,
) {
    let repl = read_cf_string(replacement).unwrap_or_default();
    let Some(obj) = (unsafe { as_cf_obj(a_str) }) else {
        return;
    };
    if let CfPayload::AttributedString {
        ref mut text,
        ref mut string_ref,
        ..
    } = obj.payload
    {
        let u16s: Vec<u16> = text.encode_utf16().collect();
        let start = (range.location.max(0) as usize).min(u16s.len());
        let end = start.saturating_add(range.length.max(0) as usize).min(u16s.len());
        let mut new_u16 = Vec::with_capacity(u16s.len() - (end - start) + repl.len());
        new_u16.extend_from_slice(&u16s[..start]);
        new_u16.extend(repl.encode_utf16());
        new_u16.extend_from_slice(&u16s[end..]);
        *text = String::from_utf16_lossy(&new_u16);
        *string_ref = create_cf_string_from_str(text) as usize;
    }
}

pub extern "C" fn cf_attributed_string_set_attribute(
    a_str: *mut c_void,
    range: CfRange,
    attr_name: *const c_void,
    value: *const c_void,
) {
    let Some(kname) = read_cf_string(attr_name) else {
        return;
    };
    let start = range.location.max(0) as usize;
    let end = start.saturating_add(range.length.max(0) as usize);
    if let Some(obj) = unsafe { as_cf_obj(a_str) } {
        if let CfPayload::AttributedString { ref mut attrs, .. } = obj.payload {
            attrs.insert(kname.clone(), value as usize);
        }
    }
    let mut runs = CF_ATTR_RUNS.lock();
    let list = runs.entry(a_str as usize).or_default();
    list.push((start, end, kname, value as usize));
}

pub fn cf_attributed_string_attributes_at_index(
    a_str: *const c_void,
    index: usize,
) -> (*mut c_void, usize, usize) {
    let total_len = cf_attributed_string_get_length(a_str).max(0) as usize;
    let dict = alloc_cf(CfKind::Dictionary, CfPayload::Dictionary(HashMap::new()));
    let mut eff_start = 0usize;
    let mut eff_end = total_len;
    if let Some(list) = CF_ATTR_RUNS.lock().get(&(a_str as usize)).cloned() {
        let mut matched_any = false;
        for (s, e, k, v) in &list {
            if index >= *s && index < *e {
                let kcf = create_cf_string_from_str(k);
                cf_dictionary_set_value(dict, kcf, *v as *const c_void);
                if !matched_any {
                    eff_start = *s;
                    eff_end = *e;
                    matched_any = true;
                } else {
                    eff_start = eff_start.max(*s);
                    eff_end = eff_end.min(*e);
                }
            } else if *e <= index {
                eff_start = eff_start.max(*e);
            } else if *s > index {
                eff_end = eff_end.min(*s);
            }
        }
    } else if let Some(obj) = unsafe { as_cf_obj(a_str) } {
        if let CfPayload::AttributedString { ref attrs, .. } = obj.payload {
            for (k, &v) in attrs {
                let kcf = create_cf_string_from_str(k);
                cf_dictionary_set_value(dict, kcf, v as *const c_void);
            }
        }
    }
    (dict, eff_start, eff_end.saturating_sub(eff_start))
}

pub extern "C" fn cf_string_replace_all(the_string: *mut c_void, replacement: *const c_void) {
    let repl = read_cf_string(replacement).unwrap_or_default();
    if let Some(obj) = unsafe { as_cf_obj(the_string) } {
        if let CfPayload::String(ref mut s) = obj.payload {
            *s = repl;
        }
    }
}

pub fn cf_string_append_str(the_string: *mut c_void, extra: &str) -> bool {
    if let Some(obj) = unsafe { as_cf_obj(the_string) } {
        if let CfPayload::String(ref mut s) = obj.payload {
            s.push_str(extra);
            return true;
        }
    }
    false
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
            .and_then(|p| {
                darwin_gui::coregraphics::read_cg_color_rgba(p as *const c_void)
                    .or_else(|| crate::objc::read_nscolor_rgba(p as *const c_void))
            });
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
    let (iv, fv) = if let Some(obj) = unsafe { as_cf_obj(num) } {
        match obj.payload {
            CfPayload::NumberI64(v) => (v, v as f64),
            CfPayload::NumberF64(v) => (v as i64, v),
            CfPayload::Boolean(b) => (if b { 1 } else { 0 }, if b { 1.0 } else { 0.0 }),
            _ => return 0,
        }
    } else if !num.is_null() && (num as usize) >= 0x10000 && (num as usize) < 0x0000_7fff_ffff_ffff {
        // Also decode clang-emitted static NSConstantIntegerNumber / NSConstantDoubleNumber / NSConstantFloatNumber literals
        let isa = unsafe { *(num as *const usize) };
        if isa == (&raw const crate::objc::OBJC_CLASS_NSCONSTANTINTNUM) as usize {
            let v = unsafe { *((num as *const u8).add(16) as *const i64) };
            (v, v as f64)
        } else if isa == (&raw const crate::objc_extra::OBJC_CLASS_NSCONSTANTDOUBLENUMBER) as usize {
            let v = unsafe { *((num as *const u8).add(8) as *const f64) };
            (v as i64, v)
        } else if isa == (&raw const crate::objc_extra::OBJC_CLASS_NSCONSTANTFLOATNUMBER) as usize {
            let v = unsafe { *((num as *const u8).add(8) as *const f32) } as f64;
            (v as i64, v)
        } else {
            return 0;
        }
    } else {
        return 0;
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

pub(super) static LOCALE_VALUES: std::sync::Mutex<Option<std::collections::HashMap<&'static str, usize>>> =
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

pub(super) static CF_NOTIF_CENTER_OBJ: CfObject = CfObject {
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
            if !v.iter().any(|&x| x == p || cf_equal(x as *const c_void, value) != 0) {
                v.push(p);
            }
        }
    }
}

pub extern "C" fn cf_set_contains_value(set: *const c_void, value: *const c_void) -> u8 {
    if let Some(obj) = unsafe { as_cf_obj(set) } {
        if let CfPayload::Array(ref v) = obj.payload {
            let p = value as usize;
            return u8::from(v.iter().any(|&x| x == p || cf_equal(x as *const c_void, value) != 0));
        }
    }
    0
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

pub extern "C" fn cf_error_create(
    _alloc: *const c_void,
    domain: *const c_void,
    code: isize,
    user_info: *const c_void,
) -> *mut c_void {
    let dom = read_cf_string(domain).unwrap_or_else(|| "NSCocoaErrorDomain".to_string());
    if !user_info.is_null() && unsafe { as_cf_obj(user_info) }.is_some() {
        let _ = cf_retain(user_info as *mut c_void);
    }
    let ptr = alloc_cf(CfKind::Error, CfPayload::RunLoop);
    crate::objc::NS_ERRORS.lock().insert(
        ptr as usize,
        crate::objc::NsErrorState {
            domain: dom,
            code,
            user_info: user_info as usize,
        },
    );
    ptr
}

pub extern "C" fn cf_error_get_code(err: *const c_void) -> isize {
    crate::objc::NS_ERRORS
        .lock()
        .get(&(err as usize))
        .map(|st| st.code)
        .unwrap_or(0)
}

pub extern "C" fn cf_error_get_domain(err: *const c_void) -> *mut c_void {
    let dom = crate::objc::NS_ERRORS
        .lock()
        .get(&(err as usize))
        .map(|st| st.domain.clone())
        .unwrap_or_else(|| "NSCocoaErrorDomain".to_string());
    create_cf_string_from_str(&dom)
}

pub extern "C" fn cf_error_copy_description(err: *const c_void) -> *mut c_void {
    if let Some(st) = crate::objc::NS_ERRORS.lock().get(&(err as usize)).cloned() {
        if st.user_info != 0 {
            let key = create_cf_string_from_str("NSLocalizedDescription");
            let val = cf_dictionary_get_value(st.user_info as *const c_void, key);
            cf_release(key);
            if !val.is_null() {
                if let Some(s) = read_cf_string(val) {
                    if !s.is_empty() {
                        return create_cf_string_from_str(&s);
                    }
                }
            }
        }
        return create_cf_string_from_str(&format!("{} error {}", st.domain, st.code));
    }
    create_cf_string_from_str("Error")
}

pub extern "C" fn cf_error_copy_user_info(err: *const c_void) -> *mut c_void {
    if let Some(st) = crate::objc::NS_ERRORS.lock().get(&(err as usize)).cloned() {
        if st.user_info != 0 {
            let ptr = st.user_info as *mut c_void;
            if unsafe { as_cf_obj(ptr) }.is_some() {
                let _ = cf_retain(ptr);
            }
            return ptr;
        }
    }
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
    let id_val = bundle_info_value(bundle, "CFBundleIdentifier");
    if let Some(id) = read_cf_string(id_val) {
        if !id.is_empty() {
            return create_cf_string_from_str(&id);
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

pub fn parse_url_parts(raw: &str) -> (Option<String>, Option<String>, Option<i32>, String, Option<String>, Option<String>) {
    // Strip fragment (#...)
    let (before_frag, frag) = match raw.find('#') {
        Some(i) => (&raw[..i], Some(raw[i + 1..].to_string())),
        None => (raw, None),
    };
    // Strip query (?...)
    let (before_query, query) = match before_frag.find('?') {
        Some(i) => (&before_frag[..i], Some(before_frag[i + 1..].to_string())),
        None => (before_frag, None),
    };
    if let Some(pos) = before_query.find("://") {
        let scheme = before_query[..pos].to_string();
        let rest = &before_query[pos + 3..];
        if scheme.eq_ignore_ascii_case("file") {
            let path = if rest.starts_with('/') {
                rest.to_string()
            } else if let Some(s) = rest.find('/') {
                rest[s..].to_string()
            } else {
                format!("/{rest}")
            };
            return (Some(scheme), None, None, path, query, frag);
        }
        let (authority, path) = match rest.find('/') {
            Some(s) => (&rest[..s], rest[s..].to_string()),
            None => (rest, String::new()),
        };
        let host_port = authority.rsplit('@').next().unwrap_or(authority);
        let (host, port) = if let Some(colon) = host_port.rfind(':') {
            if let Ok(p) = host_port[colon + 1..].parse::<i32>() {
                (Some(host_port[..colon].to_string()), Some(p))
            } else {
                (Some(host_port.to_string()), None)
            }
        } else if !host_port.is_empty() {
            (Some(host_port.to_string()), None)
        } else {
            (None, None)
        };
        (Some(scheme), host, port, path, query, frag)
    } else {
        (Some("file".to_string()), None, None, before_query.to_string(), query, frag)
    }
}

pub extern "C" fn cf_url_create_with_string(
    _alloc: *const c_void,
    url_string: *const c_void,
    base_url: *const c_void,
) -> *mut c_void {
    let Some(s) = read_cf_string(url_string) else {
        return core::ptr::null_mut();
    };
    if s.is_empty() {
        return core::ptr::null_mut();
    }
    let full = if s.contains("://") || base_url.is_null() {
        s
    } else if let Some(base) = read_cf_url_path(base_url) {
        if base.ends_with('/') {
            format!("{base}{}", s.trim_start_matches('/'))
        } else {
            format!("{base}/{}", s.trim_start_matches('/'))
        }
    } else {
        s
    };
    alloc_cf(CfKind::Url, CfPayload::Url(full))
}

pub extern "C" fn cf_url_get_string(url: *const c_void) -> *mut c_void {
    if let Some(obj) = unsafe { as_cf_obj(url) } {
        if let CfPayload::Url(ref path) = obj.payload {
            if path.contains("://") {
                return create_cf_string_from_str(path);
            }
            return create_cf_string_from_str(&format!("file://{path}"));
        }
    }
    create_cf_string_from_str("")
}

pub extern "C" fn cf_url_copy_scheme(url: *const c_void) -> *mut c_void {
    if let Some(obj) = unsafe { as_cf_obj(url) } {
        if let CfPayload::Url(ref raw) = obj.payload {
            if let Some(s) = parse_url_parts(raw).0 {
                return create_cf_string_from_str(&s);
            }
        }
    }
    core::ptr::null_mut()
}

pub extern "C" fn cf_url_copy_host_name(url: *const c_void) -> *mut c_void {
    if let Some(obj) = unsafe { as_cf_obj(url) } {
        if let CfPayload::Url(ref raw) = obj.payload {
            if let Some(h) = parse_url_parts(raw).1 {
                return create_cf_string_from_str(&h);
            }
        }
    }
    core::ptr::null_mut()
}

pub extern "C" fn cf_url_get_port_number(url: *const c_void) -> i32 {
    if let Some(obj) = unsafe { as_cf_obj(url) } {
        if let CfPayload::Url(ref raw) = obj.payload {
            if let Some(p) = parse_url_parts(raw).2 {
                return p;
            }
        }
    }
    -1
}

pub extern "C" fn cf_url_copy_path(url: *const c_void) -> *mut c_void {
    if let Some(obj) = unsafe { as_cf_obj(url) } {
        if let CfPayload::Url(ref raw) = obj.payload {
            return create_cf_string_from_str(&parse_url_parts(raw).3);
        }
    }
    core::ptr::null_mut()
}

pub extern "C" fn cf_url_copy_query_string(url: *const c_void, _chars_to_leave: *const c_void) -> *mut c_void {
    if let Some(obj) = unsafe { as_cf_obj(url) } {
        if let CfPayload::Url(ref raw) = obj.payload {
            if let Some(q) = parse_url_parts(raw).4 {
                return create_cf_string_from_str(&q);
            }
        }
    }
    core::ptr::null_mut()
}

pub extern "C" fn cf_url_copy_fragment(url: *const c_void, _chars_to_leave: *const c_void) -> *mut c_void {
    if let Some(obj) = unsafe { as_cf_obj(url) } {
        if let CfPayload::Url(ref raw) = obj.payload {
            if let Some(f) = parse_url_parts(raw).5 {
                return create_cf_string_from_str(&f);
            }
        }
    }
    core::ptr::null_mut()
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
