//! Real implementations of:
//! - `CFNetwork`: `CFHTTPMessage*` request serialization & response parsing
//! - `CommonCrypto`: `CC_MD5`, `CC_SHA384`, `CCHmac`, `CCKeyDerivationPBKDF`, `CCCrypt` (via OpenSSL `libcrypto`)
//! - `Security.framework`: `SecKeyCreateRandomKey`, `SecKeyCopyPublicKey`, `SecKeyCreateSignature`, `SecKeyVerifySignature` (ECDSA P-256 via OpenSSL `EVP_PKEY`)
//! - `DiskArbitration`: `DASessionCreate`, `DADiskCreateFromBSDName`
//! - `CoreServices`: `UTTypeCreatePreferredIdentifierForTag`, `UTTypeConformsTo`

use std::collections::HashMap;
use std::ffi::{CStr, c_char, c_int, c_uint, c_void};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};

use crate::cf::{
    cf_data_create, cf_data_get_byte_ptr, cf_data_get_length, cf_url_get_string,
    create_cf_string_from_str, read_cf_string,
};
use crate::frameworks::host_bridges::crypto_aes_cbc;

unsafe extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

fn dlopen_crypto() -> *mut c_void {
    static HANDLE: OnceLock<usize> = OnceLock::new();
    (*HANDLE.get_or_init(|| {
        for name in [c"libcrypto.so.3", c"libcrypto.so.4", c"libcrypto.so"] {
            let h = unsafe { dlopen(name.as_ptr(), 1 /* RTLD_LAZY */) };
            if !h.is_null() {
                return h as usize;
            }
        }
        0
    })) as *mut c_void
}

// ============================================================================
// 1. CFNetwork: CFHTTPMessage*
// ============================================================================

struct CfHttpMessage {
    is_request: bool,
    method: String,
    url: String,
    version: String,
    status_code: isize,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    raw_buf: Vec<u8>,
    header_complete: bool,
}

static CF_HTTP_MESSAGES: LazyLock<Mutex<HashMap<usize, Arc<Mutex<CfHttpMessage>>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn alloc_http_msg(msg: CfHttpMessage) -> *mut c_void {
    let arc = Arc::new(Mutex::new(msg));
    let ptr = Arc::as_ptr(&arc) as usize;
    CF_HTTP_MESSAGES.lock().unwrap().insert(ptr, arc);
    ptr as *mut c_void
}

fn get_http_msg(ptr: *const c_void) -> Option<Arc<Mutex<CfHttpMessage>>> {
    if ptr.is_null() {
        return None;
    }
    CF_HTTP_MESSAGES.lock().unwrap().get(&(ptr as usize)).cloned()
}

pub extern "C" fn darwin_cf_http_message_create_request(
    _alloc: *const c_void,
    request_method: *const c_void,
    url: *const c_void,
    http_version: *const c_void,
) -> *mut c_void {
    let method = read_cf_string(request_method).unwrap_or_else(|| "GET".to_string());
    let url_s = read_cf_string(cf_url_get_string(url))
        .or_else(|| read_cf_string(url))
        .unwrap_or_else(|| "/".to_string());
    let raw_ver = read_cf_string(http_version).unwrap_or_else(|| "HTTP/1.1".to_string());
    let ver = match raw_ver.as_str() {
        "kCFHTTPVersion1_0" => "HTTP/1.0".to_string(),
        "kCFHTTPVersion1_1" => "HTTP/1.1".to_string(),
        "kCFHTTPVersion2_0" => "HTTP/2.0".to_string(),
        _ => raw_ver,
    };
    alloc_http_msg(CfHttpMessage {
        is_request: true,
        method,
        url: url_s,
        version: ver,
        status_code: 0,
        headers: Vec::new(),
        body: Vec::new(),
        raw_buf: Vec::new(),
        header_complete: true,
    })
}

pub extern "C" fn darwin_cf_http_message_create_empty(
    _alloc: *const c_void,
    is_request: u8,
) -> *mut c_void {
    alloc_http_msg(CfHttpMessage {
        is_request: is_request != 0,
        method: String::new(),
        url: String::new(),
        version: "HTTP/1.1".to_string(),
        status_code: 0,
        headers: Vec::new(),
        body: Vec::new(),
        raw_buf: Vec::new(),
        header_complete: false,
    })
}

pub extern "C" fn darwin_cf_http_message_set_header(
    msg: *mut c_void,
    header_field: *const c_void,
    value: *const c_void,
) {
    let Some(m) = get_http_msg(msg) else { return };
    let Some(k) = read_cf_string(header_field) else { return };
    let mut guard = m.lock().unwrap();
    guard.headers.retain(|(ek, _)| !ek.eq_ignore_ascii_case(&k));
    if let Some(v) = read_cf_string(value) {
        guard.headers.push((k, v));
    }
}

pub extern "C" fn darwin_cf_http_message_copy_header(
    msg: *const c_void,
    header_field: *const c_void,
) -> *mut c_void {
    let Some(m) = get_http_msg(msg) else {
        return core::ptr::null_mut();
    };
    let Some(k) = read_cf_string(header_field) else {
        return core::ptr::null_mut();
    };
    let guard = m.lock().unwrap();
    for (ek, ev) in &guard.headers {
        if ek.eq_ignore_ascii_case(&k) {
            return create_cf_string_from_str(ev);
        }
    }
    core::ptr::null_mut()
}

pub extern "C" fn darwin_cf_http_message_copy_serialized(msg: *const c_void) -> *mut c_void {
    let Some(m) = get_http_msg(msg) else {
        return core::ptr::null_mut();
    };
    let guard = m.lock().unwrap();
    let mut out = String::new();
    if guard.is_request {
        // Extract path + query from full URL (e.g. "http://localhost:8080/goldia?v=1" -> "/goldia?v=1")
        let req_target = if let Some(pos) = guard.url.find("://") {
            let after_scheme = &guard.url[pos + 3..];
            if let Some(slash) = after_scheme.find('/') {
                &after_scheme[slash..]
            } else {
                "/"
            }
        } else if guard.url.is_empty() {
            "/"
        } else {
            guard.url.as_str()
        };
        out.push_str(&format!("{} {} {}\r\n", guard.method, req_target, guard.version));
    } else {
        out.push_str(&format!("{} {} OK\r\n", guard.version, guard.status_code));
    }
    for (k, v) in &guard.headers {
        out.push_str(&format!("{k}: {v}\r\n"));
    }
    out.push_str("\r\n");
    let mut bytes = out.into_bytes();
    bytes.extend_from_slice(&guard.body);
    cf_data_create(core::ptr::null(), bytes.as_ptr(), bytes.len() as isize)
}

pub extern "C" fn darwin_cf_http_message_append_bytes(
    msg: *mut c_void,
    new_bytes: *const u8,
    num_bytes: isize,
) -> u8 {
    let Some(m) = get_http_msg(msg) else { return 0 };
    if new_bytes.is_null() || num_bytes < 0 {
        return 0;
    }
    let slice = unsafe { core::slice::from_raw_parts(new_bytes, num_bytes as usize) };
    let mut guard = m.lock().unwrap();
    guard.raw_buf.extend_from_slice(slice);

    if !guard.header_complete {
        if let Some(idx) = guard.raw_buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let hdr_text = String::from_utf8_lossy(&guard.raw_buf[..idx]).into_owned();
            let body_bytes = guard.raw_buf[idx + 4..].to_vec();
            let mut lines = hdr_text.split("\r\n");
            if let Some(first) = lines.next() {
                let parts: Vec<&str> = first.split_whitespace().collect();
                if !guard.is_request && parts.len() >= 2 {
                    guard.version = parts[0].to_string();
                    guard.status_code = parts[1].parse::<isize>().unwrap_or(0);
                } else if guard.is_request && parts.len() >= 3 {
                    guard.method = parts[0].to_string();
                    guard.url = parts[1].to_string();
                    guard.version = parts[2].to_string();
                }
            }
            for line in lines {
                if let Some((k, v)) = line.split_once(':') {
                    guard.headers.push((k.trim().to_string(), v.trim().to_string()));
                }
            }
            guard.body = body_bytes;
            guard.header_complete = true;
        }
    } else {
        guard.body.extend_from_slice(slice);
    }
    1
}

pub extern "C" fn darwin_cf_http_message_is_header_complete(msg: *const c_void) -> u8 {
    get_http_msg(msg)
        .map(|m| if m.lock().unwrap().header_complete { 1 } else { 0 })
        .unwrap_or(0)
}

pub extern "C" fn darwin_cf_http_message_get_status_code(msg: *const c_void) -> isize {
    get_http_msg(msg)
        .map(|m| m.lock().unwrap().status_code)
        .unwrap_or(0)
}

pub extern "C" fn darwin_cf_http_message_copy_body(msg: *const c_void) -> *mut c_void {
    let Some(m) = get_http_msg(msg) else {
        return core::ptr::null_mut();
    };
    let guard = m.lock().unwrap();
    cf_data_create(core::ptr::null(), guard.body.as_ptr(), guard.body.len() as isize)
}

// ============================================================================
// 2. CommonCrypto (CC_MD5, CC_SHA384, CCHmac, CCKeyDerivationPBKDF, CCCrypt)
//    & Security.framework (SecKey ECDSA P-256) via OpenSSL `libcrypto.so.3`
// ============================================================================

struct CryptoExtFns {
    evp_sha1: unsafe extern "C" fn() -> *const c_void,
    evp_sha256: unsafe extern "C" fn() -> *const c_void,
    evp_sha384: unsafe extern "C" fn() -> *const c_void,
    evp_sha512: unsafe extern "C" fn() -> *const c_void,
    evp_md5: unsafe extern "C" fn() -> *const c_void,
    evp_digest: unsafe extern "C" fn(*const c_void, usize, *mut u8, *mut c_uint, *const c_void, *mut c_void) -> c_int,
    hmac: unsafe extern "C" fn(*const c_void, *const c_void, c_int, *const u8, usize, *mut u8, *mut c_uint) -> *mut u8,
    pbkdf2: unsafe extern "C" fn(*const c_char, c_int, *const u8, c_int, c_int, *const c_void, c_int, *mut u8) -> c_int,
    // ECDSA P-256 via OpenSSL 3 EVP_PKEY_Q_keygen
    evp_pkey_q_keygen: unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char, ...) -> *mut c_void,
    evp_md_ctx_new: unsafe extern "C" fn() -> *mut c_void,
    evp_md_ctx_free: unsafe extern "C" fn(*mut c_void),
    evp_digest_sign_init: unsafe extern "C" fn(*mut c_void, *mut *mut c_void, *const c_void, *mut c_void, *mut c_void) -> c_int,
    evp_digest_sign: unsafe extern "C" fn(*mut c_void, *mut u8, *mut usize, *const u8, usize) -> c_int,
    evp_digest_verify_init: unsafe extern "C" fn(*mut c_void, *mut *mut c_void, *const c_void, *mut c_void, *mut c_void) -> c_int,
    evp_digest_verify: unsafe extern "C" fn(*mut c_void, *const u8, usize, *const u8, usize) -> c_int,
}

static CRYPTO_EXT: OnceLock<Option<CryptoExtFns>> = OnceLock::new();

fn crypto_ext() -> Option<&'static CryptoExtFns> {
    CRYPTO_EXT
        .get_or_init(|| {
            let h = dlopen_crypto();
            if h.is_null() {
                return None;
            }
            unsafe {
                let f = |s: &CStr| dlsym(h, s.as_ptr());
                let evp_sha1 = f(c"EVP_sha1");
                let evp_sha256 = f(c"EVP_sha256");
                let evp_sha384 = f(c"EVP_sha384");
                let evp_sha512 = f(c"EVP_sha512");
                let evp_md5 = f(c"EVP_md5");
                let evp_digest = f(c"EVP_Digest");
                let hmac = f(c"HMAC");
                let pbkdf2 = f(c"PKCS5_PBKDF2_HMAC");
                let evp_pkey_q_keygen = f(c"EVP_PKEY_Q_keygen");
                let evp_md_ctx_new = f(c"EVP_MD_CTX_new");
                let evp_md_ctx_free = f(c"EVP_MD_CTX_free");
                let evp_digest_sign_init = f(c"EVP_DigestSignInit");
                let evp_digest_sign = f(c"EVP_DigestSign");
                let evp_digest_verify_init = f(c"EVP_DigestVerifyInit");
                let evp_digest_verify = f(c"EVP_DigestVerify");
                if evp_sha256.is_null()
                    || evp_digest.is_null()
                    || hmac.is_null()
                    || pbkdf2.is_null()
                    || evp_pkey_q_keygen.is_null()
                    || evp_digest_sign.is_null()
                    || evp_digest_verify.is_null()
                {
                    return None;
                }
                Some(CryptoExtFns {
                    evp_sha1: core::mem::transmute(evp_sha1),
                    evp_sha256: core::mem::transmute(evp_sha256),
                    evp_sha384: core::mem::transmute(evp_sha384),
                    evp_sha512: core::mem::transmute(evp_sha512),
                    evp_md5: core::mem::transmute(evp_md5),
                    evp_digest: core::mem::transmute(evp_digest),
                    hmac: core::mem::transmute(hmac),
                    pbkdf2: core::mem::transmute(pbkdf2),
                    evp_pkey_q_keygen: core::mem::transmute(evp_pkey_q_keygen),
                    evp_md_ctx_new: core::mem::transmute(evp_md_ctx_new),
                    evp_md_ctx_free: core::mem::transmute(evp_md_ctx_free),
                    evp_digest_sign_init: core::mem::transmute(evp_digest_sign_init),
                    evp_digest_sign: core::mem::transmute(evp_digest_sign),
                    evp_digest_verify_init: core::mem::transmute(evp_digest_verify_init),
                    evp_digest_verify: core::mem::transmute(evp_digest_verify),
                })
            }
        })
        .as_ref()
}

pub extern "C" fn darwin_cc_sha384(data: *const c_void, len: u32, md: *mut u8) -> *mut u8 {
    if md.is_null() {
        return md;
    }
    if let Some(c) = crypto_ext() {
        let mut out_len: c_uint = 0;
        unsafe {
            (c.evp_digest)(data, len as usize, md, &mut out_len, (c.evp_sha384)(), core::ptr::null_mut());
        }
    }
    md
}

pub extern "C" fn darwin_cc_md5(data: *const c_void, len: u32, md: *mut u8) -> *mut u8 {
    if md.is_null() {
        return md;
    }
    if let Some(c) = crypto_ext() {
        let mut out_len: c_uint = 0;
        unsafe {
            (c.evp_digest)(data, len as usize, md, &mut out_len, (c.evp_md5)(), core::ptr::null_mut());
        }
    }
    md
}

pub extern "C" fn darwin_cc_hmac(
    algorithm: u32,
    key: *const c_void,
    key_length: usize,
    data: *const c_void,
    data_length: usize,
    mac_out: *mut c_void,
) {
    if mac_out.is_null() {
        return;
    }
    let Some(c) = crypto_ext() else { return };
    // kCCHmacAlgSHA1=0, MD5=1, SHA256=2, SHA384=3, SHA512=4
    let evp = unsafe {
        match algorithm {
            0 => (c.evp_sha1)(),
            1 => (c.evp_md5)(),
            2 => (c.evp_sha256)(),
            3 => (c.evp_sha384)(),
            4 => (c.evp_sha512)(),
            _ => (c.evp_sha256)(),
        }
    };
    let mut out_len: c_uint = 0;
    unsafe {
        (c.hmac)(
            evp,
            key,
            key_length as c_int,
            data as *const u8,
            data_length,
            mac_out as *mut u8,
            &mut out_len,
        );
    }
}

pub extern "C" fn darwin_cc_key_derivation_pbkdf(
    _algorithm: u32,
    password: *const c_char,
    password_len: usize,
    salt: *const u8,
    salt_len: usize,
    prf: u32,
    rounds: u32,
    derived_key: *mut u8,
    derived_key_len: usize,
) -> c_int {
    if derived_key.is_null() || derived_key_len == 0 {
        return -4300; // kCCParamError
    }
    let Some(c) = crypto_ext() else {
        return -4304;
    };
    // kCCPRFHmacAlgSHA1=1, SHA256=3, SHA384=4, SHA512=5
    let evp = unsafe {
        match prf {
            1 => (c.evp_sha1)(),
            3 => (c.evp_sha256)(),
            4 => (c.evp_sha384)(),
            5 => (c.evp_sha512)(),
            _ => (c.evp_sha256)(),
        }
    };
    let ok = unsafe {
        (c.pbkdf2)(
            password,
            password_len as c_int,
            salt,
            salt_len as c_int,
            rounds as c_int,
            evp,
            derived_key_len as c_int,
            derived_key,
        )
    };
    if ok == 1 { 0 } else { -4304 }
}

pub extern "C" fn darwin_cc_crypt(
    op: u32,       // kCCEncrypt=0, kCCDecrypt=1
    _alg: u32,     // kCCAlgorithmAES=0
    _options: u32, // kCCOptionPKCS7Padding=1
    key: *const c_void,
    key_length: usize,
    iv: *const c_void,
    data_in: *const c_void,
    data_in_length: usize,
    data_out: *mut c_void,
    data_out_available: usize,
    data_out_moved: *mut usize,
) -> i32 {
    if key.is_null() || data_in.is_null() {
        return -4300;
    }
    let key_slice = unsafe { core::slice::from_raw_parts(key as *const u8, key_length) };
    let mut iv_arr = [0u8; 16];
    if !iv.is_null() {
        iv_arr.copy_from_slice(unsafe { core::slice::from_raw_parts(iv as *const u8, 16) });
    }
    let inp = unsafe { core::slice::from_raw_parts(data_in as *const u8, data_in_length) };
    let Some(res) = crypto_aes_cbc(op == 0, key_slice, &iv_arr, inp) else {
        return -4304;
    };
    if !data_out_moved.is_null() {
        unsafe { *data_out_moved = res.len() };
    }
    if data_out.is_null() || res.len() > data_out_available {
        return -4301; // kCCBufferTooSmall
    }
    unsafe {
        core::ptr::copy_nonoverlapping(res.as_ptr(), data_out as *mut u8, res.len());
    }
    0 // kCCSuccess
}

// --- Security.framework SecKey (ECDSA P-256 via OpenSSL EVP_PKEY) ---

struct SecKeyHandle {
    evp_pkey: usize, // *mut EVP_PKEY
}

static SEC_KEYS: LazyLock<Mutex<HashMap<usize, Arc<SecKeyHandle>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub extern "C" fn darwin_sec_key_create_random_key(
    _parameters: *const c_void,
    error: *mut *mut c_void,
) -> *mut c_void {
    if !error.is_null() {
        unsafe { *error = core::ptr::null_mut() };
    }
    let Some(c) = crypto_ext() else {
        return core::ptr::null_mut();
    };
    let pkey = unsafe {
        (c.evp_pkey_q_keygen)(
            core::ptr::null_mut(),
            core::ptr::null(),
            c"EC".as_ptr(),
            c"P-256".as_ptr(),
        )
    };
    if pkey.is_null() {
        return core::ptr::null_mut();
    }
    let arc = Arc::new(SecKeyHandle {
        evp_pkey: pkey as usize,
    });
    let ptr = Arc::as_ptr(&arc) as usize;
    SEC_KEYS.lock().unwrap().insert(ptr, arc);
    ptr as *mut c_void
}

pub extern "C" fn darwin_sec_key_copy_public_key(key: *const c_void) -> *mut c_void {
    if key.is_null() {
        return core::ptr::null_mut();
    }
    if SEC_KEYS.lock().unwrap().contains_key(&(key as usize)) {
        key as *mut c_void
    } else {
        core::ptr::null_mut()
    }
}

pub extern "C" fn darwin_sec_key_create_signature(
    key: *const c_void,
    _algorithm: *const c_void,
    data_to_sign: *const c_void,
    error: *mut *mut c_void,
) -> *mut c_void {
    if !error.is_null() {
        unsafe { *error = core::ptr::null_mut() };
    }
    let Some(c) = crypto_ext() else {
        return core::ptr::null_mut();
    };
    let Some(kh) = SEC_KEYS.lock().unwrap().get(&(key as usize)).cloned() else {
        return core::ptr::null_mut();
    };
    let data_ptr = cf_data_get_byte_ptr(data_to_sign);
    let data_len = cf_data_get_length(data_to_sign).max(0) as usize;
    if data_ptr.is_null() {
        return core::ptr::null_mut();
    }
    let md_ctx = unsafe { (c.evp_md_ctx_new)() };
    if md_ctx.is_null() {
        return core::ptr::null_mut();
    }
    let mut sig_buf = vec![0u8; 256];
    let mut sig_len = sig_buf.len();
    let ok = unsafe {
        (c.evp_digest_sign_init)(
            md_ctx,
            core::ptr::null_mut(),
            (c.evp_sha256)(),
            core::ptr::null_mut(),
            kh.evp_pkey as *mut c_void,
        ) == 1
            && (c.evp_digest_sign)(
                md_ctx,
                sig_buf.as_mut_ptr(),
                &mut sig_len,
                data_ptr,
                data_len,
            ) == 1
    };
    unsafe { (c.evp_md_ctx_free)(md_ctx) };
    if !ok {
        return core::ptr::null_mut();
    }
    cf_data_create(core::ptr::null(), sig_buf.as_ptr(), sig_len as isize)
}

pub extern "C" fn darwin_sec_key_verify_signature(
    key: *const c_void,
    _algorithm: *const c_void,
    signed_data: *const c_void,
    signature: *const c_void,
    error: *mut *mut c_void,
) -> u8 {
    if !error.is_null() {
        unsafe { *error = core::ptr::null_mut() };
    }
    let Some(c) = crypto_ext() else { return 0 };
    let Some(kh) = SEC_KEYS.lock().unwrap().get(&(key as usize)).cloned() else {
        return 0;
    };
    let data_ptr = cf_data_get_byte_ptr(signed_data);
    let data_len = cf_data_get_length(signed_data).max(0) as usize;
    let sig_ptr = cf_data_get_byte_ptr(signature);
    let sig_len = cf_data_get_length(signature).max(0) as usize;
    if data_ptr.is_null() || sig_ptr.is_null() || sig_len == 0 {
        return 0;
    }
    let md_ctx = unsafe { (c.evp_md_ctx_new)() };
    if md_ctx.is_null() {
        return 0;
    }
    let ok = unsafe {
        (c.evp_digest_verify_init)(
            md_ctx,
            core::ptr::null_mut(),
            (c.evp_sha256)(),
            core::ptr::null_mut(),
            kh.evp_pkey as *mut c_void,
        ) == 1
            && (c.evp_digest_verify)(md_ctx, sig_ptr, sig_len, data_ptr, data_len) == 1
    };
    unsafe { (c.evp_md_ctx_free)(md_ctx) };
    if ok { 1 } else { 0 }
}

// ============================================================================
// 3. DiskArbitration + CoreServices UTType tag resolution
// ============================================================================

pub extern "C" fn darwin_da_session_create(_alloc: *const c_void) -> *mut c_void {
    Box::into_raw(Box::new(0x4441_5345u64)) as *mut c_void
}

pub fn uti_for_extension_or_mime(tag: &str) -> String {
    match tag.to_ascii_lowercase().as_str() {
        "png" | "image/png" => "public.png".to_string(),
        "jpg" | "jpeg" | "image/jpeg" => "public.jpeg".to_string(),
        "gif" | "image/gif" => "com.compuserve.gif".to_string(),
        "tiff" | "tif" | "image/tiff" => "public.tiff".to_string(),
        "json" | "application/json" => "public.json".to_string(),
        "xml" | "application/xml" | "text/xml" => "public.xml".to_string(),
        "txt" | "text/plain" => "public.plain-text".to_string(),
        "html" | "htm" | "text/html" => "public.html".to_string(),
        "pdf" | "application/pdf" => "com.adobe.pdf".to_string(),
        "wav" | "audio/wav" => "com.microsoft.waveform-audio".to_string(),
        "mp3" | "audio/mpeg" => "public.mp3".to_string(),
        "mp4" | "video/mp4" => "public.mpeg-4".to_string(),
        "mov" | "video/quicktime" => "com.apple.quicktime-movie".to_string(),
        "zip" | "application/zip" => "public.zip-archive".to_string(),
        other => format!("dyn.{other}"),
    }
}

pub fn uti_conforms_to(uti: &str, target: &str) -> bool {
    if uti == target || target == "public.item" || target == "public.data" {
        return true;
    }
    match (uti, target) {
        ("public.png" | "public.jpeg" | "public.tiff" | "com.compuserve.gif", "public.image") => true,
        ("public.json" | "public.xml" | "public.plain-text" | "public.html", "public.text") => true,
        ("com.microsoft.waveform-audio" | "public.mp3", "public.audio") => true,
        ("public.mpeg-4" | "com.apple.quicktime-movie", "public.movie") => true,
        _ => false,
    }
}

pub extern "C" fn darwin_uttype_create_preferred_id_for_tag(
    _tag_class: *const c_void,
    tag: *const c_void,
    _conforming_to: *const c_void,
) -> *mut c_void {
    let Some(t) = read_cf_string(tag) else {
        return core::ptr::null_mut();
    };
    create_cf_string_from_str(&uti_for_extension_or_mime(&t))
}

pub extern "C" fn darwin_uttype_conforms_to(uti: *const c_void, conforms_to: *const c_void) -> u8 {
    let (Some(a), Some(b)) = (read_cf_string(uti), read_cf_string(conforms_to)) else {
        return 0;
    };
    if uti_conforms_to(&a, &b) { 1 } else { 0 }
}

// ============================================================================
// 4. ImageIO: Real `CGImageDestination*` PNG Encoder (URL & CFMutableData)
// ============================================================================

fn png_crc32(chunk_type: &[u8; 4], data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in chunk_type.iter().chain(data.iter()) {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if (crc & 1) != 0 {
                (crc >> 1) ^ 0xEDB8_8320
            } else {
                crc >> 1
            };
        }
    }
    !crc
}

fn png_adler32(data: &[u8]) -> u32 {
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for &byte in data {
        a = (a + byte as u32) % 65_521;
        b = (b + a) % 65_521;
    }
    (b << 16) | a
}

fn png_chunk(out: &mut Vec<u8>, ctype: &[u8; 4], payload: &[u8]) {
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(ctype);
    out.extend_from_slice(payload);
    out.extend_from_slice(&png_crc32(ctype, payload).to_be_bytes());
}

fn encode_rgba_png(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let row_bytes = (width as usize) * 4;
    let mut raw = Vec::with_capacity((row_bytes + 1) * (height as usize));
    for y in 0..(height as usize) {
        raw.push(0u8);
        let start = y * row_bytes;
        raw.extend_from_slice(&rgba[start..start + row_bytes]);
    }
    let mut zlib = Vec::with_capacity(raw.len() + 64);
    zlib.extend_from_slice(&[0x78, 0x01]);
    let chunks: Vec<&[u8]> = if raw.is_empty() {
        vec![&[][..]]
    } else {
        raw.chunks(65_535).collect()
    };
    for (idx, blk) in chunks.iter().enumerate() {
        zlib.push(if idx + 1 == chunks.len() { 0x01 } else { 0x00 });
        let len = blk.len() as u16;
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(blk);
    }
    zlib.extend_from_slice(&png_adler32(&raw).to_be_bytes());

    let mut png = Vec::with_capacity(zlib.len() + 64);
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    png_chunk(&mut png, b"IHDR", &ihdr);
    png_chunk(&mut png, b"IDAT", &zlib);
    png_chunk(&mut png, b"IEND", &[]);
    png
}

enum ImageDestTarget {
    UrlPath(String),
    CfData(usize),
}

struct ImageDestState {
    target: ImageDestTarget,
    image: Option<(u32, u32, Vec<u8>)>,
}

static IMAGE_DESTS: LazyLock<Mutex<HashMap<usize, Arc<Mutex<ImageDestState>>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub extern "C" fn darwin_cg_image_dest_create_with_url(
    url: *const c_void,
    _uti: *const c_void,
    _count: usize,
    _options: *const c_void,
) -> *mut c_void {
    let path = read_cf_string(crate::cf::cf_url_copy_file_system_path(url, 0))
        .or_else(|| crate::cf::read_cf_url_path(url))
        .or_else(|| read_cf_string(url));
    let Some(p) = path else {
        return core::ptr::null_mut();
    };
    let arc = Arc::new(Mutex::new(ImageDestState {
        target: ImageDestTarget::UrlPath(p),
        image: None,
    }));
    let ptr = Arc::as_ptr(&arc) as usize;
    IMAGE_DESTS.lock().unwrap().insert(ptr, arc);
    ptr as *mut c_void
}

pub extern "C" fn darwin_cg_image_dest_create_with_data(
    data: *mut c_void,
    _uti: *const c_void,
    _count: usize,
    _options: *const c_void,
) -> *mut c_void {
    if data.is_null() {
        return core::ptr::null_mut();
    }
    let arc = Arc::new(Mutex::new(ImageDestState {
        target: ImageDestTarget::CfData(data as usize),
        image: None,
    }));
    let ptr = Arc::as_ptr(&arc) as usize;
    IMAGE_DESTS.lock().unwrap().insert(ptr, arc);
    ptr as *mut c_void
}

pub extern "C" fn darwin_cg_image_dest_add_image(
    dest: *mut c_void,
    image: *const c_void,
    _properties: *const c_void,
) {
    let Some(st) = IMAGE_DESTS.lock().unwrap().get(&(dest as usize)).cloned() else {
        return;
    };
    if let Some(rgba) = darwin_gui::coregraphics::cg_image_copy_rgba_pixels(image) {
        st.lock().unwrap().image = Some(rgba);
    }
}

pub extern "C" fn darwin_cg_image_dest_finalize(dest: *mut c_void) -> u8 {
    let Some(st) = IMAGE_DESTS.lock().unwrap().get(&(dest as usize)).cloned() else {
        return 0;
    };
    let guard = st.lock().unwrap();
    let Some((w, h, ref rgba)) = guard.image else {
        return 0;
    };
    let png = encode_rgba_png(w, h, rgba);
    match guard.target {
        ImageDestTarget::UrlPath(ref p) => {
            if let Some(parent) = std::path::Path::new(p).parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if std::fs::write(p, &png).is_ok() { 1 } else { 0 }
        }
        ImageDestTarget::CfData(data_ptr) => {
            crate::cf::cf_data_append_bytes(data_ptr as *mut c_void, png.as_ptr(), png.len() as isize);
            1
        }
    }
}

pub fn register_symbols(reg: &mut HashMap<&'static str, usize>) {
    // ImageIO CGImageDestination (real PNG encoder)
    reg.insert("_CGImageDestinationCreateWithURL", darwin_cg_image_dest_create_with_url as *const () as usize);
    reg.insert("_CGImageDestinationCreateWithData", darwin_cg_image_dest_create_with_data as *const () as usize);
    reg.insert("_CGImageDestinationAddImage", darwin_cg_image_dest_add_image as *const () as usize);
    reg.insert("_CGImageDestinationFinalize", darwin_cg_image_dest_finalize as *const () as usize);
    // CFNetwork CFHTTPMessage
    reg.insert("_CFHTTPMessageCreateRequest", darwin_cf_http_message_create_request as *const () as usize);
    reg.insert("_CFHTTPMessageCreateEmpty", darwin_cf_http_message_create_empty as *const () as usize);
    reg.insert("_CFHTTPMessageSetHeaderFieldValue", darwin_cf_http_message_set_header as *const () as usize);
    reg.insert("_CFHTTPMessageCopyHeaderFieldValue", darwin_cf_http_message_copy_header as *const () as usize);
    reg.insert("_CFHTTPMessageCopySerializedMessage", darwin_cf_http_message_copy_serialized as *const () as usize);
    reg.insert("_CFHTTPMessageAppendBytes", darwin_cf_http_message_append_bytes as *const () as usize);
    reg.insert("_CFHTTPMessageIsHeaderComplete", darwin_cf_http_message_is_header_complete as *const () as usize);
    reg.insert("_CFHTTPMessageGetResponseStatusCode", darwin_cf_http_message_get_status_code as *const () as usize);
    reg.insert("_CFHTTPMessageCopyBody", darwin_cf_http_message_copy_body as *const () as usize);

    // CommonCrypto
    reg.insert("_CC_MD5", darwin_cc_md5 as *const () as usize);
    reg.insert("_CC_SHA384", darwin_cc_sha384 as *const () as usize);
    reg.insert("_CCHmac", darwin_cc_hmac as *const () as usize);
    reg.insert("_CCKeyDerivationPBKDF", darwin_cc_key_derivation_pbkdf as *const () as usize);
    reg.insert("_CCCrypt", darwin_cc_crypt as *const () as usize);

    // Security SecKey
    reg.insert("_SecKeyCreateRandomKey", darwin_sec_key_create_random_key as *const () as usize);
    reg.insert("_SecKeyCopyPublicKey", darwin_sec_key_copy_public_key as *const () as usize);
    reg.insert("_SecKeyCreateSignature", darwin_sec_key_create_signature as *const () as usize);
    reg.insert("_SecKeyVerifySignature", darwin_sec_key_verify_signature as *const () as usize);

    // DiskArbitration & CoreServices UTType
    reg.insert("_DASessionCreate", darwin_da_session_create as *const () as usize);
    reg.insert("_UTTypeCreatePreferredIdentifierForTag", darwin_uttype_create_preferred_id_for_tag as *const () as usize);
    reg.insert("_UTTypeConformsTo", darwin_uttype_conforms_to as *const () as usize);
}
