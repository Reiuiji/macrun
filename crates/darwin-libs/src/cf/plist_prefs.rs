use super::*;

pub(super) static CF_PREFS: crate::StateMap<String, HashMap<String, usize>> = crate::StateMap::new();
pub(super) static CF_PREFS_LOADED: crate::StateSet<String> = crate::StateSet::new();

pub(super) fn sanitize_pref_domain(raw: &str) -> String {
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

pub(super) fn normalize_pref_app_id(app_id: *const c_void) -> String {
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

pub(super) fn pref_plist_path(domain: &str) -> std::path::PathBuf {
    let dir = if darwin_sys::vfs::get_prefix_macos_root().is_some() {
        darwin_sys::vfs::translate_path_str("/Users/user/Library/Preferences")
    } else {
        "/tmp/macrun_macos/Users/user/Library/Preferences".to_string()
    };
    std::path::Path::new(&dir).join(format!("{domain}.plist"))
}

pub(super) fn xml_escape(s: &str) -> String {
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

pub(super) fn xml_unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

pub(super) fn base64_encode(data: &[u8]) -> String {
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

pub(super) fn base64_decode(s: &str) -> Vec<u8> {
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

pub(super) fn write_plist_value(ptr: *const c_void, indent: usize, out: &mut String) {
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
    } else if let Some((ks, vs)) = unsafe { super::collections::as_constant_dict(ptr) } {
        let mut pairs: Vec<(String, *const c_void)> = ks
            .iter()
            .zip(vs.iter())
            .filter_map(|(&k, &v)| read_cf_string(k).map(|ks| (ks, v)))
            .collect();
        pairs.sort_by(|a, b| a.0.cmp(&b.0));
        if pairs.is_empty() {
            out.push_str(&format!("{pad}<dict/>\n"));
        } else {
            out.push_str(&format!("{pad}<dict>\n"));
            let ip = " ".repeat(indent + 2);
            for (k, v) in pairs {
                out.push_str(&format!("{ip}<key>{}</key>\n", xml_escape(&k)));
                write_plist_value(v, indent + 2, out);
            }
            out.push_str(&format!("{pad}</dict>\n"));
        }
    } else if let Some(items) = unsafe { super::collections::as_constant_array(ptr) } {
        if items.is_empty() {
            out.push_str(&format!("{pad}<array/>\n"));
        } else {
            out.push_str(&format!("{pad}<array>\n"));
            for &item in items {
                write_plist_value(item, indent + 2, out);
            }
            out.push_str(&format!("{pad}</array>\n"));
        }
    } else {
        let mut n: i64 = 0;
        let mut f: f64 = 0.0;
        if cf_number_get_value(ptr, 4, (&raw mut n) as *mut c_void) != 0 {
            if cf_number_get_value(ptr, 6, (&raw mut f) as *mut c_void) != 0 && (f - (n as f64)).abs() > 1e-12 {
                out.push_str(&format!("{pad}<real>{f}</real>\n"));
            } else {
                out.push_str(&format!("{pad}<integer>{n}</integer>\n"));
            }
        } else {
            out.push_str(&format!("{pad}<string></string>\n"));
        }
    }
}

pub extern "C" fn cf_property_list_create_data(
    _alloc: *const c_void,
    plist: *const c_void,
    _format: isize,
    _options: usize,
    out_error: *mut *mut c_void,
) -> *mut c_void {
    if !out_error.is_null() {
        unsafe { *out_error = core::ptr::null_mut() };
    }
    if plist.is_null() {
        return core::ptr::null_mut();
    }
    let mut xml = String::from(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n",
    );
    write_plist_value(plist, 0, &mut xml);
    xml.push_str("</plist>\n");
    let bytes = xml.as_bytes();
    cf_data_create(core::ptr::null(), bytes.as_ptr(), bytes.len() as isize)
}

pub extern "C" fn cf_property_list_create_with_data(
    _alloc: *const c_void,
    data: *const c_void,
    _options: usize,
    out_format: *mut isize,
    out_error: *mut *mut c_void,
) -> *mut c_void {
    if !out_error.is_null() {
        unsafe { *out_error = core::ptr::null_mut() };
    }
    if !out_format.is_null() {
        unsafe { *out_format = 100 }; // kCFPropertyListXMLFormat_v1_0
    }
    let Some(bytes) = read_cf_data_bytes(data) else {
        return core::ptr::null_mut();
    };
    let Ok(s) = core::str::from_utf8(&bytes) else {
        return core::ptr::null_mut();
    };
    let body = if let Some(pos) = s.find("<plist") {
        if let Some(gt) = s[pos..].find('>') {
            &s[pos + gt + 1..]
        } else {
            s
        }
    } else {
        s
    };
    parse_plist_value(body, 0)
        .map(|(v, _)| v)
        .unwrap_or(core::ptr::null_mut())
}

pub(super) fn serialize_prefs_plist(map: &HashMap<String, usize>) -> String {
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

pub(super) fn parse_plist_tag_text<'a>(src: &'a str, close_tag: &str) -> Option<(&'a str, &'a str)> {
    let end = src.find(close_tag)?;
    Some((&src[..end], &src[end + close_tag.len()..]))
}

pub(super) fn parse_plist_value(mut s: &str, depth: usize) -> Option<(*mut c_void, &str)> {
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

pub(super) fn parse_prefs_plist(xml: &str) -> HashMap<String, usize> {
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

pub(super) fn ensure_pref_domain_loaded_locked(
    domain: &str,
    prefs: &mut HashMap<String, HashMap<String, usize>>,
) {
    let should_load = {
        let mut loaded = CF_PREFS_LOADED.lock();
        loaded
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
    let mut guard = CF_PREFS.lock();
    let prefs = &mut *guard;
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
    let mut guard = CF_PREFS.lock();
    let prefs = &mut *guard;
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

pub(super) static REGISTERED_DEFAULTS: crate::StateMap<String, usize> = crate::StateMap::new();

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
    let mut guard = REGISTERED_DEFAULTS.lock();
    let map = &mut *guard;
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
        let mut guard = CF_PREFS.lock();
        let prefs = &mut *guard;
        ensure_pref_domain_loaded_locked(&domain, prefs);
        if let Some(val) = prefs.get(&domain).and_then(|dom| dom.get(&kstr).copied()) {
            return cf_retain(val as *mut c_void);
        }
    }
    if let Some(val) = REGISTERED_DEFAULTS.lock().get(&kstr).copied()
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

pub extern "C" fn cf_preferences_set_app_value(
    key: *const c_void,
    value: *const c_void,
    app_id: *const c_void,
) {
    cf_preferences_set_value(key, value, app_id, core::ptr::null(), core::ptr::null());
}

pub extern "C" fn cf_preferences_app_synchronize(app_id: *const c_void) -> u8 {
    cf_preferences_synchronize(app_id, core::ptr::null(), core::ptr::null())
}

pub extern "C" fn cf_preferences_get_app_integer_value(
    key: *const c_void,
    app_id: *const c_void,
    key_exists_and_has_valid_format: *mut u8,
) -> isize {
    let val = cf_preferences_copy_app_value(key, app_id);
    if val.is_null() {
        if !key_exists_and_has_valid_format.is_null() {
            unsafe { *key_exists_and_has_valid_format = 0 };
        }
        return 0;
    }
    let mut out: i64 = 0;
    let ok = cf_number_get_value(val, 4, (&raw mut out) as *mut c_void) != 0;
    cf_release(val);
    if !key_exists_and_has_valid_format.is_null() {
        unsafe { *key_exists_and_has_valid_format = u8::from(ok) };
    }
    if ok { out as isize } else { 0 }
}

pub extern "C" fn cf_preferences_get_app_boolean_value(
    key: *const c_void,
    app_id: *const c_void,
    key_exists_and_has_valid_format: *mut u8,
) -> u8 {
    let val = cf_preferences_copy_app_value(key, app_id);
    if val.is_null() {
        if !key_exists_and_has_valid_format.is_null() {
            unsafe { *key_exists_and_has_valid_format = 0 };
        }
        return 0;
    }
    let mut out: i64 = 0;
    let ok = cf_number_get_value(val, 4, (&raw mut out) as *mut c_void) != 0;
    cf_release(val);
    if !key_exists_and_has_valid_format.is_null() {
        unsafe { *key_exists_and_has_valid_format = u8::from(ok) };
    }
    if ok && out != 0 { 1 } else { 0 }
}

pub fn cf_preferences_remove_domain(app_id: *const c_void) {
    let domain = normalize_pref_app_id(app_id);
    CF_PREFS.lock().remove(&domain);
    let path = pref_plist_path(&domain);
    let _ = std::fs::remove_file(path);
}

pub extern "C" fn cf_preferences_copy_key_list(
    app_id: *const c_void,
    _user: *const c_void,
    _host: *const c_void,
) -> *mut c_void {
    let domain = normalize_pref_app_id(app_id);
    let mut guard = CF_PREFS.lock();
    let prefs = &mut *guard;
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
        let mut guard = CF_PREFS.lock();
        let prefs = &mut *guard;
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
