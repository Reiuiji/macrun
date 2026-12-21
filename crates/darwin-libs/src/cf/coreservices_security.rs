use super::*;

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

pub(super) const ERR_SEC_SUCCESS: i32 = 0;
pub(super) const ERR_SEC_NO_TRUST_SETTINGS: i32 = -25263;
pub(super) const ERR_SEC_DUPLICATE_ITEM: i32 = -25299;
pub(super) const ERR_SEC_ITEM_NOT_FOUND: i32 = -25300;
pub(super) const ERR_SEC_INTERACTION_NOT_ALLOWED: i32 = -25308;

pub(super) static CA_BUNDLE_CACHE: Mutex<Option<(String, Vec<Vec<u8>>)>> = Mutex::new(None);
pub(super) static KEYCHAIN_STORE: Mutex<Option<(Option<String>, HashMap<String, Vec<u8>>)>> = Mutex::new(None);

pub(super) fn decode_base64(input: &str) -> Option<Vec<u8>> {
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

pub(super) fn parse_pem_certificates(text: &str) -> Vec<Vec<u8>> {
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

pub(super) fn load_der_certs_from_file(path: &std::path::Path) -> Vec<Vec<u8>> {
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

pub(super) fn load_cached_ca_bundle(path: &std::path::Path) -> Vec<Vec<u8>> {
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

pub(super) fn load_der_certs_from_dir(dir: &std::path::Path) -> Vec<Vec<u8>> {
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

pub(super) fn dict_str_by_name(m: &HashMap<usize, usize>, names: &[&str]) -> Option<String> {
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

pub(super) fn dict_bool_by_name(m: &HashMap<usize, usize>, name: &str) -> bool {
    for (&k, &v) in m {
        if read_cf_string(k as *const c_void).as_deref() == Some(name) {
            return cf_boolean_get_value(v as *const c_void) != 0;
        }
    }
    false
}

pub(super) fn dict_data_by_name(m: &HashMap<usize, usize>, name: &str) -> Option<Vec<u8>> {
    for (&k, &v) in m {
        if read_cf_string(k as *const c_void).as_deref() == Some(name) {
            return read_cf_data_bytes(v as *const c_void);
        }
    }
    None
}

pub(super) struct ParsedKeychainQuery {
    pub(super) composite_key: String,
    pub(super) class: String,
    pub(super) target: String,
    pub(super) account: String,
    pub(super) value_data: Option<Vec<u8>>,
    pub(super) return_data: bool,
    pub(super) return_attrs: bool,
    pub(super) return_ref: bool,
}

pub(super) fn parse_keychain_query(query: *const c_void) -> Option<ParsedKeychainQuery> {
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
        return_ref: dict_bool_by_name(m, "r_Ref"),
    })
}

pub(super) fn encode_hex(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

pub(super) fn decode_hex(s: &str) -> Option<Vec<u8>> {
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

pub(super) fn active_keychain_file_path(mode: darwin_sys::security::KeychainMode) -> Option<String> {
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

pub(super) fn load_keychain_store_locked(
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

pub(super) fn save_keychain_store_locked(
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

pub(super) fn build_keychain_attrs_dict(q: &ParsedKeychainQuery, data: &[u8]) -> *mut c_void {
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
        } else if q.return_ref && !q.return_data {
            create_cf_string_from_str(&q.composite_key)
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
pub(super) struct CssmData {
    pub(super) length: usize,
    pub(super) data: *const u8,
}

unsafe impl Sync for CssmData {}

pub(super) static CSSM_OID_STUB: CssmData = CssmData {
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

fn read_c_bytes(ptr: *const c_char, len: u32) -> String {
    if ptr.is_null() || len == 0 {
        return String::new();
    }
    let slice = unsafe { core::slice::from_raw_parts(ptr as *const u8, len as usize) };
    String::from_utf8_lossy(slice).into_owned()
}

pub extern "C" fn sec_keychain_copy_default(out_kc: *mut *mut c_void) -> i32 {
    if !out_kc.is_null() {
        unsafe { *out_kc = cf_run_loop_create_obj() };
    }
    ERR_SEC_SUCCESS
}

pub extern "C" fn sec_keychain_copy_domain_default(
    _domain: i32,
    out_kc: *mut *mut c_void,
) -> i32 {
    if !out_kc.is_null() {
        unsafe { *out_kc = cf_run_loop_create_obj() };
    }
    ERR_SEC_SUCCESS
}

pub extern "C" fn sec_keychain_get_type_id() -> u64 {
    44
}

pub extern "C" fn sec_keychain_item_get_type_id() -> u64 {
    45
}

pub extern "C" fn sec_keychain_find_generic_password(
    _keychain_or_array: *const c_void,
    service_name_length: u32,
    service_name: *const c_char,
    account_name_length: u32,
    account_name: *const c_char,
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
    let sec = darwin_sys::security::active_security_settings();
    if sec.keychain == darwin_sys::security::KeychainMode::Disabled {
        return ERR_SEC_ITEM_NOT_FOUND;
    }
    let service = read_c_bytes(service_name, service_name_length);
    let account = read_c_bytes(account_name, account_name_length);
    let composite_key = format!("genp\x1f{service}\x1f{account}");
    let file_path = active_keychain_file_path(sec.keychain);
    let mut guard = KEYCHAIN_STORE.lock().unwrap();
    load_keychain_store_locked(&mut guard, &file_path);
    let Some((_, ref map)) = *guard else {
        return ERR_SEC_ITEM_NOT_FOUND;
    };
    let Some(bytes) = map.get(&composite_key) else {
        return ERR_SEC_ITEM_NOT_FOUND;
    };
    if !password_length.is_null() {
        unsafe { *password_length = bytes.len() as u32 };
    }
    if !password_data.is_null() {
        let buf = unsafe { crate::malloc(bytes.len().max(1)) };
        if !buf.is_null() && !bytes.is_empty() {
            unsafe {
                core::ptr::copy_nonoverlapping(bytes.as_ptr(), buf as *mut u8, bytes.len());
            }
        }
        unsafe { *password_data = buf };
    }
    if !item_ref.is_null() {
        unsafe { *item_ref = create_cf_string_from_str(&composite_key) };
    }
    ERR_SEC_SUCCESS
}

#[allow(clippy::too_many_arguments)]
pub extern "C" fn sec_keychain_add_generic_password(
    _keychain: *const c_void,
    service_name_length: u32,
    service_name: *const c_char,
    account_name_length: u32,
    account_name: *const c_char,
    password_length: u32,
    password_data: *const c_void,
    item_ref: *mut *mut c_void,
) -> i32 {
    if !item_ref.is_null() {
        unsafe { *item_ref = core::ptr::null_mut() };
    }
    let sec = darwin_sys::security::active_security_settings();
    if sec.keychain == darwin_sys::security::KeychainMode::Disabled {
        return ERR_SEC_INTERACTION_NOT_ALLOWED;
    }
    let service = read_c_bytes(service_name, service_name_length);
    let account = read_c_bytes(account_name, account_name_length);
    let composite_key = format!("genp\x1f{service}\x1f{account}");
    let pw_bytes = if !password_data.is_null() && password_length > 0 {
        unsafe { core::slice::from_raw_parts(password_data as *const u8, password_length as usize) }
            .to_vec()
    } else {
        Vec::new()
    };
    let file_path = active_keychain_file_path(sec.keychain);
    let mut guard = KEYCHAIN_STORE.lock().unwrap();
    load_keychain_store_locked(&mut guard, &file_path);
    let Some((_, ref mut map)) = *guard else {
        return ERR_SEC_INTERACTION_NOT_ALLOWED;
    };
    if map.contains_key(&composite_key) {
        return ERR_SEC_DUPLICATE_ITEM;
    }
    map.insert(composite_key.clone(), pw_bytes);
    save_keychain_store_locked(&file_path, map);
    if !item_ref.is_null() {
        unsafe { *item_ref = create_cf_string_from_str(&composite_key) };
    }
    ERR_SEC_SUCCESS
}

pub extern "C" fn sec_keychain_item_modify_attributes_and_data(
    item_ref: *const c_void,
    _attr_list: *const c_void,
    length: u32,
    data: *const c_void,
) -> i32 {
    let sec = darwin_sys::security::active_security_settings();
    if sec.keychain == darwin_sys::security::KeychainMode::Disabled {
        return ERR_SEC_INTERACTION_NOT_ALLOWED;
    }
    let Some(composite_key) = read_cf_string(item_ref) else {
        return ERR_SEC_ITEM_NOT_FOUND;
    };
    let new_bytes = if !data.is_null() && length > 0 {
        unsafe { core::slice::from_raw_parts(data as *const u8, length as usize) }.to_vec()
    } else {
        Vec::new()
    };
    let file_path = active_keychain_file_path(sec.keychain);
    let mut guard = KEYCHAIN_STORE.lock().unwrap();
    load_keychain_store_locked(&mut guard, &file_path);
    let Some((_, ref mut map)) = *guard else {
        return ERR_SEC_INTERACTION_NOT_ALLOWED;
    };
    map.insert(composite_key, new_bytes);
    save_keychain_store_locked(&file_path, map);
    ERR_SEC_SUCCESS
}

pub extern "C" fn sec_keychain_item_delete(item_ref: *const c_void) -> i32 {
    let sec = darwin_sys::security::active_security_settings();
    if sec.keychain == darwin_sys::security::KeychainMode::Disabled {
        return ERR_SEC_ITEM_NOT_FOUND;
    }
    let Some(composite_key) = read_cf_string(item_ref) else {
        return ERR_SEC_ITEM_NOT_FOUND;
    };
    let file_path = active_keychain_file_path(sec.keychain);
    let mut guard = KEYCHAIN_STORE.lock().unwrap();
    load_keychain_store_locked(&mut guard, &file_path);
    let Some((_, ref mut map)) = *guard else {
        return ERR_SEC_ITEM_NOT_FOUND;
    };
    if map.remove(&composite_key).is_some() {
        save_keychain_store_locked(&file_path, map);
        ERR_SEC_SUCCESS
    } else {
        ERR_SEC_ITEM_NOT_FOUND
    }
}

pub extern "C" fn sec_keychain_item_free_content(
    _attr_list: *mut c_void,
    data: *mut c_void,
) -> i32 {
    if !data.is_null() {
        unsafe { crate::free(data) };
    }
    ERR_SEC_SUCCESS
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
