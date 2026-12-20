//! Dynamic Linux host library bridges (`dlopen`) backing macOS Tier 0–4 frameworks
//! without adding hard compile-time link dependencies:
//! - **Tier 0**: OpenSSL (`libcrypto.so` / `libssl.so`) for `Security.framework` / `CommonCrypto` / `CryptoKit`,
//!   and `libcurl.so.4` for `CFNetwork.framework` / `NSURLSession`.
//! - **Tier 1**: `ImageIO` PNG/JPEG/BMP/ICNS decoding (pure-Rust + `libpng`/`libjpeg` / `ffmpeg` fallback).
//! - **Tier 4**: `libvulkan.so.1` for `Metal.framework` GPU enumeration, `libasound.so.2` for `CoreAudio`/`CoreMIDI`,
//!   `libavformat.so`/`libavcodec.so` for `AVFoundation`/`VideoToolbox`, and pure-Rust SIMD/BLAS for `Accelerate.framework`.

use core::ffi::{CStr, c_char, c_int, c_long, c_uint, c_void};
use std::collections::HashMap;
use std::sync::OnceLock;

unsafe extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

const RTLD_LAZY: c_int = 1;
const RTLD_LOCAL: c_int = 0;

fn dlopen_any(names: &[&CStr]) -> *mut c_void {
    for name in names {
        let h = unsafe { dlopen(name.as_ptr(), RTLD_LAZY | RTLD_LOCAL) };
        if !h.is_null() {
            return h;
        }
    }
    core::ptr::null_mut()
}

unsafe fn load_sym<T>(handle: *mut c_void, sym: &CStr) -> Option<T> {
    if handle.is_null() {
        return None;
    }
    let p = unsafe { dlsym(handle, sym.as_ptr()) };
    if p.is_null() {
        None
    } else {
        Some(unsafe { core::mem::transmute_copy::<*mut c_void, T>(&p) })
    }
}

// ============================================================================
// Tier 0: OpenSSL (`libcrypto.so` / `libssl.so`) — Security, CommonCrypto, CryptoKit
// ============================================================================

struct OpenSslApi {
    rand_bytes: unsafe extern "C" fn(*mut u8, c_int) -> c_int,
    evp_sha1: unsafe extern "C" fn() -> *const c_void,
    evp_sha256: unsafe extern "C" fn() -> *const c_void,
    evp_sha512: unsafe extern "C" fn() -> *const c_void,
    evp_digest: unsafe extern "C" fn(*const c_void, usize, *mut u8, *mut c_uint, *const c_void, *mut c_void) -> c_int,
    evp_cipher_ctx_new: unsafe extern "C" fn() -> *mut c_void,
    evp_cipher_ctx_free: unsafe extern "C" fn(*mut c_void),
    evp_chacha20_poly1305: Option<unsafe extern "C" fn() -> *const c_void>,
    evp_aes_256_gcm: Option<unsafe extern "C" fn() -> *const c_void>,
    evp_aes_128_cbc: Option<unsafe extern "C" fn() -> *const c_void>,
    evp_aes_256_cbc: Option<unsafe extern "C" fn() -> *const c_void>,
    evp_encrypt_init_ex: unsafe extern "C" fn(*mut c_void, *const c_void, *mut c_void, *const u8, *const u8) -> c_int,
    evp_encrypt_update: unsafe extern "C" fn(*mut c_void, *mut u8, *mut c_int, *const u8, c_int) -> c_int,
    evp_encrypt_final_ex: unsafe extern "C" fn(*mut c_void, *mut u8, *mut c_int) -> c_int,
    evp_decrypt_init_ex: unsafe extern "C" fn(*mut c_void, *const c_void, *mut c_void, *const u8, *const u8) -> c_int,
    evp_decrypt_update: unsafe extern "C" fn(*mut c_void, *mut u8, *mut c_int, *const u8, c_int) -> c_int,
    evp_decrypt_final_ex: unsafe extern "C" fn(*mut c_void, *mut u8, *mut c_int) -> c_int,
    evp_cipher_ctx_ctrl: unsafe extern "C" fn(*mut c_void, c_int, c_int, *mut c_void) -> c_int,
}

unsafe impl Send for OpenSslApi {}
unsafe impl Sync for OpenSslApi {}

fn openssl_api() -> Option<&'static OpenSslApi> {
    static API: OnceLock<Option<OpenSslApi>> = OnceLock::new();
    API.get_or_init(|| {
        let h = dlopen_any(&[c"libcrypto.so.4", c"libcrypto.so.3", c"libcrypto.so"]);
        if h.is_null() {
            return None;
        }
        unsafe {
            Some(OpenSslApi {
                rand_bytes: load_sym(h, c"RAND_bytes")?,
                evp_sha1: load_sym(h, c"EVP_sha1")?,
                evp_sha256: load_sym(h, c"EVP_sha256")?,
                evp_sha512: load_sym(h, c"EVP_sha512")?,
                evp_digest: load_sym(h, c"EVP_Digest")?,
                evp_cipher_ctx_new: load_sym(h, c"EVP_CIPHER_CTX_new")?,
                evp_cipher_ctx_free: load_sym(h, c"EVP_CIPHER_CTX_free")?,
                evp_chacha20_poly1305: load_sym(h, c"EVP_chacha20_poly1305"),
                evp_aes_256_gcm: load_sym(h, c"EVP_aes_256_gcm"),
                evp_aes_128_cbc: load_sym(h, c"EVP_aes_128_cbc"),
                evp_aes_256_cbc: load_sym(h, c"EVP_aes_256_cbc"),
                evp_encrypt_init_ex: load_sym(h, c"EVP_EncryptInit_ex")?,
                evp_encrypt_update: load_sym(h, c"EVP_EncryptUpdate")?,
                evp_encrypt_final_ex: load_sym(h, c"EVP_EncryptFinal_ex")?,
                evp_decrypt_init_ex: load_sym(h, c"EVP_DecryptInit_ex")?,
                evp_decrypt_update: load_sym(h, c"EVP_DecryptUpdate")?,
                evp_decrypt_final_ex: load_sym(h, c"EVP_DecryptFinal_ex")?,
                evp_cipher_ctx_ctrl: load_sym(h, c"EVP_CIPHER_CTX_ctrl")?,
            })
        }
    })
    .as_ref()
}

pub fn openssl_available() -> bool {
    openssl_api().is_some()
}

pub fn crypto_random_bytes(buf: &mut [u8]) -> bool {
    if buf.is_empty() {
        return true;
    }
    if let Some(api) = openssl_api() {
        if unsafe { (api.rand_bytes)(buf.as_mut_ptr(), buf.len() as c_int) } == 1 {
            return true;
        }
    }
    // Fallback to /dev/urandom
    if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
        use std::io::Read;
        return f.read_exact(buf).is_ok();
    }
    false
}

pub fn crypto_sha256(data: &[u8]) -> Option<[u8; 32]> {
    let api = openssl_api()?;
    let mut out = [0u8; 32];
    let mut out_len: c_uint = 0;
    let md = unsafe { (api.evp_sha256)() };
    if unsafe { (api.evp_digest)(data.as_ptr() as *const c_void, data.len(), out.as_mut_ptr(), &raw mut out_len, md, core::ptr::null_mut()) } == 1 {
        Some(out)
    } else {
        None
    }
}

pub fn crypto_sha1(data: &[u8]) -> Option<[u8; 20]> {
    let api = openssl_api()?;
    let mut out = [0u8; 20];
    let mut out_len: c_uint = 0;
    let md = unsafe { (api.evp_sha1)() };
    if unsafe { (api.evp_digest)(data.as_ptr() as *const c_void, data.len(), out.as_mut_ptr(), &raw mut out_len, md, core::ptr::null_mut()) } == 1 {
        Some(out)
    } else {
        None
    }
}

pub fn crypto_sha512(data: &[u8]) -> Option<[u8; 64]> {
    let api = openssl_api()?;
    let mut out = [0u8; 64];
    let mut out_len: c_uint = 0;
    let md = unsafe { (api.evp_sha512)() };
    if unsafe { (api.evp_digest)(data.as_ptr() as *const c_void, data.len(), out.as_mut_ptr(), &raw mut out_len, md, core::ptr::null_mut()) } == 1 {
        Some(out)
    } else {
        None
    }
}

/// Real ChaCha20-Poly1305 AEAD seal (`CryptoKit.ChaChaPoly.seal`). Returns `(ciphertext, tag16)`.
pub fn crypto_chachapoly_seal(key: &[u8; 32], nonce: &[u8; 12], plaintext: &[u8], aad: &[u8]) -> Option<(Vec<u8>, [u8; 16])> {
    let api = openssl_api()?;
    let cipher_fn = api.evp_chacha20_poly1305?;
    let ctx = unsafe { (api.evp_cipher_ctx_new)() };
    if ctx.is_null() {
        return None;
    }
    let res = (|| -> Option<(Vec<u8>, [u8; 16])> {
        let cipher = unsafe { cipher_fn() };
        if unsafe { (api.evp_encrypt_init_ex)(ctx, cipher, core::ptr::null_mut(), key.as_ptr(), nonce.as_ptr()) } != 1 {
            return None;
        }
        let mut len: c_int = 0;
        if !aad.is_empty() {
            if unsafe { (api.evp_encrypt_update)(ctx, core::ptr::null_mut(), &raw mut len, aad.as_ptr(), aad.len() as c_int) } != 1 {
                return None;
            }
        }
        let mut ct = vec![0u8; plaintext.len() + 16];
        let mut total = 0usize;
        if !plaintext.is_empty() {
            if unsafe { (api.evp_encrypt_update)(ctx, ct.as_mut_ptr(), &raw mut len, plaintext.as_ptr(), plaintext.len() as c_int) } != 1 {
                return None;
            }
            total += len.max(0) as usize;
        }
        if unsafe { (api.evp_encrypt_final_ex)(ctx, ct.as_mut_ptr().add(total), &raw mut len) } != 1 {
            return None;
        }
        total += len.max(0) as usize;
        ct.truncate(total);
        let mut tag = [0u8; 16];
        const EVP_CTRL_AEAD_GET_TAG: c_int = 0x10;
        if unsafe { (api.evp_cipher_ctx_ctrl)(ctx, EVP_CTRL_AEAD_GET_TAG, 16, tag.as_mut_ptr() as *mut c_void) } != 1 {
            return None;
        }
        Some((ct, tag))
    })();
    unsafe { (api.evp_cipher_ctx_free)(ctx) };
    res
}

/// Real ChaCha20-Poly1305 AEAD open (`CryptoKit.ChaChaPoly.open`).
pub fn crypto_chachapoly_open(key: &[u8; 32], nonce: &[u8; 12], ciphertext: &[u8], tag: &[u8; 16], aad: &[u8]) -> Option<Vec<u8>> {
    let api = openssl_api()?;
    let cipher_fn = api.evp_chacha20_poly1305?;
    let ctx = unsafe { (api.evp_cipher_ctx_new)() };
    if ctx.is_null() {
        return None;
    }
    let res = (|| -> Option<Vec<u8>> {
        let cipher = unsafe { cipher_fn() };
        if unsafe { (api.evp_decrypt_init_ex)(ctx, cipher, core::ptr::null_mut(), key.as_ptr(), nonce.as_ptr()) } != 1 {
            return None;
        }
        let mut len: c_int = 0;
        if !aad.is_empty() {
            if unsafe { (api.evp_decrypt_update)(ctx, core::ptr::null_mut(), &raw mut len, aad.as_ptr(), aad.len() as c_int) } != 1 {
                return None;
            }
        }
        let mut pt = vec![0u8; ciphertext.len() + 16];
        let mut total = 0usize;
        if !ciphertext.is_empty() {
            if unsafe { (api.evp_decrypt_update)(ctx, pt.as_mut_ptr(), &raw mut len, ciphertext.as_ptr(), ciphertext.len() as c_int) } != 1 {
                return None;
            }
            total += len.max(0) as usize;
        }
        const EVP_CTRL_AEAD_SET_TAG: c_int = 0x11;
        let mut tag_copy = *tag;
        if unsafe { (api.evp_cipher_ctx_ctrl)(ctx, EVP_CTRL_AEAD_SET_TAG, 16, tag_copy.as_mut_ptr() as *mut c_void) } != 1 {
            return None;
        }
        if unsafe { (api.evp_decrypt_final_ex)(ctx, pt.as_mut_ptr().add(total), &raw mut len) } != 1 {
            return None;
        }
        total += len.max(0) as usize;
        pt.truncate(total);
        Some(pt)
    })();
    unsafe { (api.evp_cipher_ctx_free)(ctx) };
    res
}

/// Real AES-256-GCM AEAD seal (`CryptoKit.AES.GCM.seal`). Returns `(ciphertext, tag16)`.
pub fn crypto_aes_256_gcm_seal(key: &[u8; 32], nonce: &[u8; 12], plaintext: &[u8], aad: &[u8]) -> Option<(Vec<u8>, [u8; 16])> {
    let api = openssl_api()?;
    let cipher_fn = api.evp_aes_256_gcm?;
    let ctx = unsafe { (api.evp_cipher_ctx_new)() };
    if ctx.is_null() {
        return None;
    }
    let res = (|| -> Option<(Vec<u8>, [u8; 16])> {
        let cipher = unsafe { cipher_fn() };
        if unsafe { (api.evp_encrypt_init_ex)(ctx, cipher, core::ptr::null_mut(), key.as_ptr(), nonce.as_ptr()) } != 1 {
            return None;
        }
        let mut len: c_int = 0;
        if !aad.is_empty() && unsafe { (api.evp_encrypt_update)(ctx, core::ptr::null_mut(), &raw mut len, aad.as_ptr(), aad.len() as c_int) } != 1 {
            return None;
        }
        let mut ct = vec![0u8; plaintext.len() + 16];
        let mut total = 0usize;
        if !plaintext.is_empty() {
            if unsafe { (api.evp_encrypt_update)(ctx, ct.as_mut_ptr(), &raw mut len, plaintext.as_ptr(), plaintext.len() as c_int) } != 1 {
                return None;
            }
            total += len.max(0) as usize;
        }
        if unsafe { (api.evp_encrypt_final_ex)(ctx, ct.as_mut_ptr().add(total), &raw mut len) } != 1 {
            return None;
        }
        total += len.max(0) as usize;
        ct.truncate(total);
        let mut tag = [0u8; 16];
        if unsafe { (api.evp_cipher_ctx_ctrl)(ctx, 0x10, 16, tag.as_mut_ptr() as *mut c_void) } != 1 {
            return None;
        }
        Some((ct, tag))
    })();
    unsafe { (api.evp_cipher_ctx_free)(ctx) };
    res
}

/// Real AES-256-GCM AEAD open (`CryptoKit.AES.GCM.open`).
pub fn crypto_aes_256_gcm_open(key: &[u8; 32], nonce: &[u8; 12], ciphertext: &[u8], tag: &[u8; 16], aad: &[u8]) -> Option<Vec<u8>> {
    let api = openssl_api()?;
    let cipher_fn = api.evp_aes_256_gcm?;
    let ctx = unsafe { (api.evp_cipher_ctx_new)() };
    if ctx.is_null() {
        return None;
    }
    let res = (|| -> Option<Vec<u8>> {
        let cipher = unsafe { cipher_fn() };
        if unsafe { (api.evp_decrypt_init_ex)(ctx, cipher, core::ptr::null_mut(), key.as_ptr(), nonce.as_ptr()) } != 1 {
            return None;
        }
        let mut len: c_int = 0;
        if !aad.is_empty() && unsafe { (api.evp_decrypt_update)(ctx, core::ptr::null_mut(), &raw mut len, aad.as_ptr(), aad.len() as c_int) } != 1 {
            return None;
        }
        let mut pt = vec![0u8; ciphertext.len() + 16];
        let mut total = 0usize;
        if !ciphertext.is_empty() {
            if unsafe { (api.evp_decrypt_update)(ctx, pt.as_mut_ptr(), &raw mut len, ciphertext.as_ptr(), ciphertext.len() as c_int) } != 1 {
                return None;
            }
            total += len.max(0) as usize;
        }
        let mut tag_copy = *tag;
        if unsafe { (api.evp_cipher_ctx_ctrl)(ctx, 0x11, 16, tag_copy.as_mut_ptr() as *mut c_void) } != 1 {
            return None;
        }
        if unsafe { (api.evp_decrypt_final_ex)(ctx, pt.as_mut_ptr().add(total), &raw mut len) } != 1 {
            return None;
        }
        total += len.max(0) as usize;
        pt.truncate(total);
        Some(pt)
    })();
    unsafe { (api.evp_cipher_ctx_free)(ctx) };
    res
}

/// Real AES-CBC encrypt/decrypt (`CommonCrypto CCCrypt`).
pub fn crypto_aes_cbc(encrypt: bool, key: &[u8], iv: &[u8; 16], data: &[u8]) -> Option<Vec<u8>> {
    let api = openssl_api()?;
    let cipher_fn = match key.len() {
        16 => api.evp_aes_128_cbc?,
        32 => api.evp_aes_256_cbc?,
        _ => return None,
    };
    let ctx = unsafe { (api.evp_cipher_ctx_new)() };
    if ctx.is_null() {
        return None;
    }
    let res = (|| -> Option<Vec<u8>> {
        let cipher = unsafe { cipher_fn() };
        let mut out = vec![0u8; data.len() + 32];
        let mut len: c_int = 0;
        let mut total = 0usize;
        if encrypt {
            if unsafe { (api.evp_encrypt_init_ex)(ctx, cipher, core::ptr::null_mut(), key.as_ptr(), iv.as_ptr()) } != 1 {
                return None;
            }
            if unsafe { (api.evp_encrypt_update)(ctx, out.as_mut_ptr(), &raw mut len, data.as_ptr(), data.len() as c_int) } != 1 {
                return None;
            }
            total += len.max(0) as usize;
            if unsafe { (api.evp_encrypt_final_ex)(ctx, out.as_mut_ptr().add(total), &raw mut len) } != 1 {
                return None;
            }
            total += len.max(0) as usize;
        } else {
            if unsafe { (api.evp_decrypt_init_ex)(ctx, cipher, core::ptr::null_mut(), key.as_ptr(), iv.as_ptr()) } != 1 {
                return None;
            }
            if unsafe { (api.evp_decrypt_update)(ctx, out.as_mut_ptr(), &raw mut len, data.as_ptr(), data.len() as c_int) } != 1 {
                return None;
            }
            total += len.max(0) as usize;
            if unsafe { (api.evp_decrypt_final_ex)(ctx, out.as_mut_ptr().add(total), &raw mut len) } != 1 {
                return None;
            }
            total += len.max(0) as usize;
        }
        out.truncate(total);
        Some(out)
    })();
    unsafe { (api.evp_cipher_ctx_free)(ctx) };
    res
}

// ============================================================================
// Tier 0: Keychain store (`SecItemAdd` / `SecItemCopyMatching` / `SecItemDelete`)
// ============================================================================

static KEYCHAIN_STORE: crate::StateMap<(String, String), Vec<u8>> = crate::StateMap::new();

pub fn keychain_set(service: &str, account: &str, secret: Vec<u8>) {
    KEYCHAIN_STORE.lock()
        .insert((service.to_string(), account.to_string()), secret);
}

pub fn keychain_get(service: &str, account: &str) -> Option<Vec<u8>> {
    KEYCHAIN_STORE.lock().get(&(service.to_string(), account.to_string())).cloned()
}

pub fn keychain_delete(service: &str, account: &str) -> bool {
    KEYCHAIN_STORE.lock().remove(&(service.to_string(), account.to_string()))
        .is_some()
}

// ============================================================================
// Tier 0: libcurl (`libcurl.so.4`) — CFNetwork / NSURLSession HTTP(S)
// ============================================================================

#[derive(Debug, Clone)]
pub struct HostHttpRequest {
    pub url: String,
    pub method: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub timeout_secs: i64,
    pub follow_redirects: bool,
}

#[derive(Debug, Clone)]
pub struct HostHttpResponse {
    pub status_code: i64,
    pub final_url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

struct LibCurlApi {
    easy_init: unsafe extern "C" fn() -> *mut c_void,
    easy_cleanup: unsafe extern "C" fn(*mut c_void),
    easy_setopt_ptr: unsafe extern "C" fn(*mut c_void, c_int, *const c_void) -> c_int,
    easy_setopt_long: unsafe extern "C" fn(*mut c_void, c_int, c_long) -> c_int,
    easy_setopt_off: unsafe extern "C" fn(*mut c_void, c_int, i64) -> c_int,
    easy_perform: unsafe extern "C" fn(*mut c_void) -> c_int,
    easy_getinfo_long: unsafe extern "C" fn(*mut c_void, c_int, *mut c_long) -> c_int,
    easy_getinfo_ptr: unsafe extern "C" fn(*mut c_void, c_int, *mut *const c_char) -> c_int,
    easy_strerror: unsafe extern "C" fn(c_int) -> *const c_char,
    slist_append: unsafe extern "C" fn(*mut c_void, *const c_char) -> *mut c_void,
    slist_free_all: unsafe extern "C" fn(*mut c_void),
}

unsafe impl Send for LibCurlApi {}
unsafe impl Sync for LibCurlApi {}

fn libcurl_api() -> Option<&'static LibCurlApi> {
    static API: OnceLock<Option<LibCurlApi>> = OnceLock::new();
    API.get_or_init(|| {
        let h = dlopen_any(&[c"libcurl.so.4", c"libcurl.so"]);
        if h.is_null() {
            return None;
        }
        unsafe {
            Some(LibCurlApi {
                easy_init: load_sym(h, c"curl_easy_init")?,
                easy_cleanup: load_sym(h, c"curl_easy_cleanup")?,
                easy_setopt_ptr: load_sym(h, c"curl_easy_setopt")?,
                easy_setopt_long: load_sym(h, c"curl_easy_setopt")?,
                easy_setopt_off: load_sym(h, c"curl_easy_setopt")?,
                easy_perform: load_sym(h, c"curl_easy_perform")?,
                easy_getinfo_long: load_sym(h, c"curl_easy_getinfo")?,
                easy_getinfo_ptr: load_sym(h, c"curl_easy_getinfo")?,
                easy_strerror: load_sym(h, c"curl_easy_strerror")?,
                slist_append: load_sym(h, c"curl_slist_append")?,
                slist_free_all: load_sym(h, c"curl_slist_free_all")?,
            })
        }
    })
    .as_ref()
}

pub fn libcurl_available() -> bool {
    libcurl_api().is_some()
}

fn trace_http_enabled() -> bool {
    static TRACE: OnceLock<bool> = OnceLock::new();
    *TRACE.get_or_init(|| std::env::var_os("MACRUN_TRACE_HTTP").is_some())
}

extern "C" fn curl_write_cb(ptr: *const u8, size: usize, nmemb: usize, userdata: *mut c_void) -> usize {
    let total = size.saturating_mul(nmemb);
    if !ptr.is_null() && !userdata.is_null() && total > 0 {
        let buf = unsafe { &mut *(userdata as *mut Vec<u8>) };
        let slice = unsafe { core::slice::from_raw_parts(ptr, total) };
        buf.extend_from_slice(slice);
    }
    total
}

extern "C" fn curl_header_cb(ptr: *const u8, size: usize, nmemb: usize, userdata: *mut c_void) -> usize {
    let total = size.saturating_mul(nmemb);
    if !ptr.is_null() && !userdata.is_null() && total > 0 {
        let headers = unsafe { &mut *(userdata as *mut Vec<(String, String)>) };
        let slice = unsafe { core::slice::from_raw_parts(ptr, total) };
        let line = String::from_utf8_lossy(slice);
        let trimmed = line.trim_end_matches(&['\r', '\n'][..]);
        if trimmed.starts_with("HTTP/") {
            headers.clear();
        } else if let Some((k, v)) = trimmed.split_once(':') {
            let key = k.trim();
            if !key.is_empty() {
                headers.push((key.to_string(), v.trim().to_string()));
            }
        }
    }
    total
}

/// Perform a real HTTP/HTTPS request via host `libcurl.so.4`.
pub fn host_http_request(req: &HostHttpRequest) -> Result<HostHttpResponse, (i32, String)> {
    let Some(api) = libcurl_api() else {
        return Err((-1, "libcurl.so.4 not available".to_string()));
    };
    let c_url = std::ffi::CString::new(req.url.as_str())
        .map_err(|_| (-1, "invalid URL (contains NUL byte)".to_string()))?;
    let easy = unsafe { (api.easy_init)() };
    if easy.is_null() {
        return Err((-1, "curl_easy_init failed".to_string()));
    }

    let method = if req.method.is_empty() {
        "GET".to_string()
    } else {
        req.method.to_ascii_uppercase()
    };
    let c_method = std::ffi::CString::new(method.as_str()).ok();

    let mut body = Vec::<u8>::new();
    let mut resp_headers = Vec::<(String, String)>::new();
    let mut slist: *mut c_void = core::ptr::null_mut();

    const CURLOPT_URL: c_int = 10002;
    const CURLOPT_WRITEDATA: c_int = 10001;
    const CURLOPT_WRITEFUNCTION: c_int = 20011;
    const CURLOPT_HEADERDATA: c_int = 10029;
    const CURLOPT_HEADERFUNCTION: c_int = 20079;
    const CURLOPT_HTTPHEADER: c_int = 10023;
    const CURLOPT_POSTFIELDS: c_int = 10015;
    const CURLOPT_CUSTOMREQUEST: c_int = 10036;
    const CURLOPT_TIMEOUT: c_int = 13;
    const CURLOPT_NOBODY: c_int = 44;
    const CURLOPT_POST: c_int = 47;
    const CURLOPT_FOLLOWLOCATION: c_int = 52;
    const CURLOPT_MAXREDIRS: c_int = 68;
    const CURLOPT_NOSIGNAL: c_int = 99;
    const CURLOPT_POSTFIELDSIZE_LARGE: c_int = 30120;
    const CURLINFO_EFFECTIVE_URL: c_int = 0x100001;
    const CURLINFO_RESPONSE_CODE: c_int = 0x200002;

    let result = unsafe {
        (api.easy_setopt_ptr)(easy, CURLOPT_URL, c_url.as_ptr() as *const c_void);
        (api.easy_setopt_ptr)(easy, CURLOPT_WRITEFUNCTION, curl_write_cb as *const c_void);
        (api.easy_setopt_ptr)(easy, CURLOPT_WRITEDATA, (&raw mut body) as *const c_void);
        (api.easy_setopt_ptr)(easy, CURLOPT_HEADERFUNCTION, curl_header_cb as *const c_void);
        (api.easy_setopt_ptr)(easy, CURLOPT_HEADERDATA, (&raw mut resp_headers) as *const c_void);
        (api.easy_setopt_long)(easy, CURLOPT_FOLLOWLOCATION, if req.follow_redirects { 1 } else { 0 });
        (api.easy_setopt_long)(easy, CURLOPT_MAXREDIRS, 10);
        (api.easy_setopt_long)(easy, CURLOPT_NOSIGNAL, 1);
        if req.timeout_secs > 0 {
            (api.easy_setopt_long)(easy, CURLOPT_TIMEOUT, req.timeout_secs as c_long);
        }

        if method == "HEAD" {
            (api.easy_setopt_long)(easy, CURLOPT_NOBODY, 1);
        } else if method == "POST" {
            (api.easy_setopt_long)(easy, CURLOPT_POST, 1);
            (api.easy_setopt_off)(easy, CURLOPT_POSTFIELDSIZE_LARGE, req.body.len() as i64);
            let data_ptr = if req.body.is_empty() {
                b"\0".as_ptr()
            } else {
                req.body.as_ptr()
            };
            (api.easy_setopt_ptr)(easy, CURLOPT_POSTFIELDS, data_ptr as *const c_void);
        } else if method != "GET" {
            if let Some(ref cm) = c_method {
                (api.easy_setopt_ptr)(easy, CURLOPT_CUSTOMREQUEST, cm.as_ptr() as *const c_void);
            }
            if !req.body.is_empty() {
                (api.easy_setopt_off)(easy, CURLOPT_POSTFIELDSIZE_LARGE, req.body.len() as i64);
                (api.easy_setopt_ptr)(easy, CURLOPT_POSTFIELDS, req.body.as_ptr() as *const c_void);
            }
        }

        for (k, v) in &req.headers {
            if k.is_empty() {
                continue;
            }
            let line = format!("{k}: {v}");
            if let Ok(c_line) = std::ffi::CString::new(line) {
                let next = (api.slist_append)(slist, c_line.as_ptr());
                if !next.is_null() {
                    slist = next;
                }
            }
        }
        if !slist.is_null() {
            (api.easy_setopt_ptr)(easy, CURLOPT_HTTPHEADER, slist as *const c_void);
        }

        let rc = (api.easy_perform)(easy);
        let res = if rc == 0 {
            let mut status: c_long = 0;
            (api.easy_getinfo_long)(easy, CURLINFO_RESPONSE_CODE, &raw mut status);
            let mut eff_ptr: *const c_char = core::ptr::null();
            (api.easy_getinfo_ptr)(easy, CURLINFO_EFFECTIVE_URL, &raw mut eff_ptr);
            let final_url = if !eff_ptr.is_null() {
                CStr::from_ptr(eff_ptr).to_string_lossy().into_owned()
            } else {
                req.url.clone()
            };
            Ok(HostHttpResponse {
                status_code: status as i64,
                final_url,
                headers: resp_headers,
                body,
            })
        } else {
            let msg_ptr = (api.easy_strerror)(rc);
            let msg = if !msg_ptr.is_null() {
                CStr::from_ptr(msg_ptr).to_string_lossy().into_owned()
            } else {
                format!("curl error {rc}")
            };
            Err((rc, msg))
        };

        if !slist.is_null() {
            (api.slist_free_all)(slist);
        }
        (api.easy_cleanup)(easy);
        res
    };

    if trace_http_enabled() {
        match &result {
            Ok(r) => eprintln!(
                "[macrun-http] {method} {} -> {} ({} bytes)",
                req.url,
                r.status_code,
                r.body.len()
            ),
            Err((rc, msg)) => eprintln!("[macrun-http] {method} {} -> ERR({rc}): {msg}", req.url),
        }
    }
    result
}

/// Perform a real HTTP/HTTPS GET via host `libcurl.so.4`.
pub fn host_http_get(url: &str, timeout_secs: i64) -> Option<(i64, Vec<u8>)> {
    let req = HostHttpRequest {
        url: url.to_string(),
        method: "GET".to_string(),
        headers: Vec::new(),
        body: Vec::new(),
        timeout_secs,
        follow_redirects: true,
    };
    host_http_request(&req).ok().map(|r| (r.status_code, r.body))
}

// ============================================================================
// Tier 4: Vulkan (`libvulkan.so.1`) — Metal GPU Device Enumeration
// ============================================================================

#[derive(Debug, Clone)]
pub struct HostGpuInfo {
    pub name: String,
    pub vendor_id: u32,
    pub device_id: u32,
    pub api_version: u32,
}

#[repr(C)]
struct VkApplicationInfo {
    s_type: u32,
    p_next: *const c_void,
    p_application_name: *const c_char,
    application_version: u32,
    p_engine_name: *const c_char,
    engine_version: u32,
    api_version: u32,
}

#[repr(C)]
struct VkInstanceCreateInfo {
    s_type: u32,
    p_next: *const c_void,
    flags: u32,
    p_application_info: *const VkApplicationInfo,
    enabled_layer_count: u32,
    pp_enabled_layer_names: *const *const c_char,
    enabled_extension_count: u32,
    pp_enabled_extension_names: *const *const c_char,
}

/// Probe real Vulkan GPUs via `libvulkan.so.1` for `MTLCreateSystemDefaultDevice` / `MTLCopyAllDevices`.
pub fn enumerate_vulkan_gpus() -> Vec<HostGpuInfo> {
    static GPUS: OnceLock<Vec<HostGpuInfo>> = OnceLock::new();
    GPUS.get_or_init(|| {
        let h = dlopen_any(&[c"libvulkan.so.1", c"libvulkan.so"]);
        if h.is_null() {
            return Vec::new();
        }
        unsafe {
            let Some(vk_create_instance): Option<
                unsafe extern "C" fn(*const VkInstanceCreateInfo, *const c_void, *mut *mut c_void) -> c_int,
            > = load_sym(h, c"vkCreateInstance") else {
                return Vec::new();
            };
            let Some(vk_destroy_instance): Option<unsafe extern "C" fn(*mut c_void, *const c_void)> =
                load_sym(h, c"vkDestroyInstance")
            else {
                return Vec::new();
            };
            let Some(vk_enum_phys): Option<
                unsafe extern "C" fn(*mut c_void, *mut u32, *mut *mut c_void) -> c_int,
            > = load_sym(h, c"vkEnumeratePhysicalDevices")
            else {
                return Vec::new();
            };
            let Some(vk_get_props): Option<unsafe extern "C" fn(*mut c_void, *mut u8)> =
                load_sym(h, c"vkGetPhysicalDeviceProperties")
            else {
                return Vec::new();
            };

            let app_info = VkApplicationInfo {
                s_type: 0, // VK_STRUCTURE_TYPE_APPLICATION_INFO
                p_next: core::ptr::null(),
                p_application_name: c"macrun".as_ptr(),
                application_version: 1,
                p_engine_name: c"macrun".as_ptr(),
                engine_version: 1,
                api_version: (1 << 22), // Vulkan 1.0
            };
            let ci = VkInstanceCreateInfo {
                s_type: 1, // VK_STRUCTURE_TYPE_INSTANCE_CREATE_INFO
                p_next: core::ptr::null(),
                flags: 0,
                p_application_info: &raw const app_info,
                enabled_layer_count: 0,
                pp_enabled_layer_names: core::ptr::null(),
                enabled_extension_count: 0,
                pp_enabled_extension_names: core::ptr::null(),
            };
            let mut inst: *mut c_void = core::ptr::null_mut();
            if vk_create_instance(&raw const ci, core::ptr::null(), &raw mut inst) != 0 || inst.is_null() {
                return Vec::new();
            }
            let mut count: u32 = 0;
            let mut out = Vec::new();
            if vk_enum_phys(inst, &raw mut count, core::ptr::null_mut()) == 0 && count > 0 {
                let mut devs = vec![core::ptr::null_mut::<c_void>(); count as usize];
                if vk_enum_phys(inst, &raw mut count, devs.as_mut_ptr()) == 0 {
                    // VkPhysicalDeviceProperties layout:
                    // offset 0: u32 apiVersion, 4: u32 driverVersion, 8: u32 vendorID,
                    // 12: u32 deviceID, 16: u32 deviceType, 20: [c_char; 256] deviceName
                    let mut props = vec![0u8; 1024];
                    for dev in devs.into_iter().take(count as usize) {
                        vk_get_props(dev, props.as_mut_ptr());
                        let api_version = u32::from_ne_bytes(props[0..4].try_into().unwrap());
                        let vendor_id = u32::from_ne_bytes(props[8..12].try_into().unwrap());
                        let device_id = u32::from_ne_bytes(props[12..16].try_into().unwrap());
                        let name_bytes = &props[20..276];
                        let nul = name_bytes.iter().position(|&b| b == 0).unwrap_or(256);
                        let name = String::from_utf8_lossy(&name_bytes[..nul]).to_string();
                        out.push(HostGpuInfo {
                            name,
                            vendor_id,
                            device_id,
                            api_version,
                        });
                    }
                }
            }
            vk_destroy_instance(inst, core::ptr::null());
            out
        }
    })
    .clone()
}

// ============================================================================
// Tier 4: FFmpeg (`libavformat.so` / `libavcodec.so`) — AVFoundation / VideoToolbox
// ============================================================================

#[derive(Debug, Clone)]
pub struct HostMediaProbe {
    pub duration_secs: f64,
    pub nb_streams: u32,
}

pub fn ffmpeg_available() -> bool {
    static AVAIL: OnceLock<bool> = OnceLock::new();
    *AVAIL.get_or_init(|| {
        let hf = dlopen_any(&[c"libavformat.so.63", c"libavformat.so.61", c"libavformat.so.60", c"libavformat.so"]);
        let hc = dlopen_any(&[c"libavcodec.so.63", c"libavcodec.so.61", c"libavcodec.so.60", c"libavcodec.so"]);
        !hf.is_null() && !hc.is_null()
    })
}

#[derive(Debug, Clone)]
pub struct HostMediaStreamInfo {
    pub index: i32,
    pub codec_type: String,
    pub codec_name: String,
    pub sample_rate: u32,
    pub channels: u32,
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub nb_frames: Option<i64>,
    pub is_vfr: bool,
    pub duration_secs: f64,
    pub is_attached_pic: bool,
}

#[derive(Debug, Clone)]
pub struct HostMediaDetail {
    pub duration_secs: f64,
    pub streams: Vec<HostMediaStreamInfo>,
}

fn parse_ffprobe_rate(s: &str) -> f64 {
    let t = s.trim();
    if let Some((num, den)) = t.split_once('/') {
        let n = num.parse::<f64>().unwrap_or(0.0);
        let d = den.parse::<f64>().unwrap_or(1.0);
        if d > 0.0 { n / d } else { 0.0 }
    } else {
        t.parse::<f64>().unwrap_or(0.0)
    }
}

/// Probe full stream metadata (audio sample rate/channels, video dimensions/fps, duration) via `ffprobe`.
pub fn probe_media_streams(path: &str) -> Option<HostMediaDetail> {
    if path.is_empty() || !std::path::Path::new(path).exists() {
        return None;
    }
    let out = std::process::Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration:stream=index,codec_type,codec_name,sample_rate,channels,width,height,avg_frame_rate,r_frame_rate,nb_frames,duration:stream_disposition=attached_pic",
            "-of",
            "default=noprint_wrappers=0",
            path,
        ])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let txt = String::from_utf8_lossy(&out.stdout);
    let mut fmt_duration = 0.0_f64;
    let mut streams: Vec<HostMediaStreamInfo> = Vec::new();
    let mut cur: Option<HostMediaStreamInfo> = None;
    let mut cur_avg_fps: Option<f64> = None;
    let mut cur_r_fps: Option<f64> = None;

    let finalize_stream = |mut s: HostMediaStreamInfo,
                           avg_fps: Option<f64>,
                           r_fps: Option<f64>,
                           out: &mut Vec<HostMediaStreamInfo>| {
        s.fps = avg_fps.or(r_fps).unwrap_or(30.0);
        s.is_vfr = match (avg_fps, r_fps) {
            (Some(a), Some(r)) => (a - r).abs() > 0.5,
            _ => false,
        };
        out.push(s);
    };

    for line in txt.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if line == "[/STREAM]" || line == "[FORMAT]" {
            if let Some(prev) = cur.take() {
                finalize_stream(prev, cur_avg_fps.take(), cur_r_fps.take(), &mut streams);
            }
            continue;
        }
        if line == "[STREAM]" || line == "[/FORMAT]" {
            continue;
        }
        if let Some(v) = line.strip_prefix("index=") {
            if let Some(prev) = cur.take() {
                finalize_stream(prev, cur_avg_fps.take(), cur_r_fps.take(), &mut streams);
            }
            cur_avg_fps = None;
            cur_r_fps = None;
            cur = Some(HostMediaStreamInfo {
                index: v.trim().parse::<i32>().unwrap_or(streams.len() as i32),
                codec_type: String::new(),
                codec_name: String::new(),
                sample_rate: 44100,
                channels: 2,
                width: 0,
                height: 0,
                fps: 30.0,
                nb_frames: None,
                is_vfr: false,
                duration_secs: 0.0,
                is_attached_pic: false,
            });
        } else if let Some(s) = cur.as_mut() {
            if let Some(v) = line.strip_prefix("codec_type=") {
                s.codec_type = v.trim().to_string();
            } else if let Some(v) = line.strip_prefix("codec_name=") {
                s.codec_name = v.trim().to_string();
            } else if let Some(v) = line.strip_prefix("DISPOSITION:attached_pic=") {
                if v.trim() == "1" {
                    s.is_attached_pic = true;
                }
            } else if let Some(v) = line.strip_prefix("sample_rate=") {
                if let Ok(sr) = v.trim().parse::<u32>() {
                    if sr > 0 {
                        s.sample_rate = sr;
                    }
                }
            } else if let Some(v) = line.strip_prefix("channels=") {
                if let Ok(ch) = v.trim().parse::<u32>() {
                    if ch > 0 {
                        s.channels = ch;
                    }
                }
            } else if let Some(v) = line.strip_prefix("width=") {
                s.width = v.trim().parse::<u32>().unwrap_or(0);
            } else if let Some(v) = line.strip_prefix("height=") {
                s.height = v.trim().parse::<u32>().unwrap_or(0);
            } else if let Some(v) = line.strip_prefix("avg_frame_rate=") {
                let r = parse_ffprobe_rate(v);
                if r.is_finite() && (0.5..=240.0).contains(&r) {
                    cur_avg_fps = Some(r);
                }
            } else if let Some(v) = line.strip_prefix("r_frame_rate=") {
                let r = parse_ffprobe_rate(v);
                if r.is_finite() && (0.5..=240.0).contains(&r) {
                    cur_r_fps = Some(r);
                }
            } else if let Some(v) = line.strip_prefix("nb_frames=") {
                if let Ok(n) = v.trim().parse::<i64>() {
                    if n > 1 {
                        s.nb_frames = Some(n);
                    }
                }
            } else if let Some(v) = line.strip_prefix("duration=") {
                let d = v.trim().parse::<f64>().unwrap_or(0.0);
                if d.is_finite() && d > 0.0 {
                    s.duration_secs = d;
                }
            }
        } else if let Some(v) = line.strip_prefix("duration=") {
            let d = v.trim().parse::<f64>().unwrap_or(0.0);
            if d.is_finite() && d > 0.0 {
                fmt_duration = d;
            }
        }
    }
    if let Some(last) = cur.take() {
        finalize_stream(last, cur_avg_fps.take(), cur_r_fps.take(), &mut streams);
    }
    if fmt_duration <= 0.0 {
        fmt_duration = streams
            .iter()
            .map(|s| s.duration_secs)
            .fold(0.0_f64, f64::max);
    }
    Some(HostMediaDetail {
        duration_secs: fmt_duration,
        streams,
    })
}

/// Decode audio from any media file into interleaved IEEE `f32` PCM via `ffmpeg`.
pub fn decode_audio_pcm_f32(
    path: &str,
    sample_rate: u32,
    channels: u32,
    start_secs: f64,
    max_secs: Option<f64>,
) -> Option<Vec<f32>> {
    if path.is_empty() || sample_rate == 0 || channels == 0 {
        return None;
    }
    let mut args = vec!["-v".to_string(), "error".to_string()];
    if start_secs > 0.001 && start_secs.is_finite() {
        args.push("-ss".to_string());
        args.push(format!("{start_secs:.3}"));
    }
    if let Some(dur) = max_secs {
        if dur > 0.0 && dur.is_finite() {
            args.push("-t".to_string());
            args.push(format!("{dur:.3}"));
        }
    }
    args.extend([
        "-i".to_string(),
        path.to_string(),
        "-vn".to_string(),
        "-f".to_string(),
        "f32le".to_string(),
        "-acodec".to_string(),
        "pcm_f32le".to_string(),
        "-ar".to_string(),
        sample_rate.to_string(),
        "-ac".to_string(),
        channels.to_string(),
        "pipe:1".to_string(),
    ]);
    let out = std::process::Command::new("ffmpeg").args(&args).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let n = out.stdout.len() / 4;
    let mut samples = Vec::with_capacity(n);
    for chunk in out.stdout.chunks_exact(4) {
        samples.push(f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
    }
    Some(samples)
}

/// Spawn a live host audio output sink (`pw-play` -> `pw-cat` -> `paplay` -> `aplay`) accepting raw `f32le` PCM on stdin.
/// When `target_node` is provided (and not the placeholder default name), route directly to that PipeWire/PulseAudio sink.
pub fn spawn_host_audio_sink_for_target(
    sample_rate: u32,
    channels: u32,
    target_node: Option<&str>,
) -> Option<std::process::Child> {
    if cfg!(test) || std::env::var_os("MACRUN_NO_AUDIO_SINK").is_some() {
        return None;
    }
    let sr_s = sample_rate.max(8000).to_string();
    let ch_s = channels.clamp(1, 32).to_string();
    let target = target_node.filter(|t| !t.is_empty() && *t != "macrun-default-audio-device");

    let mut pw_play = std::process::Command::new("pw-play");
    pw_play.args(["--raw", "--rate", &sr_s, "--channels", &ch_s, "--format", "f32"]);
    if let Some(t) = target {
        pw_play.args(["--target", t]);
    }
    pw_play.arg("-");
    if let Ok(child) = pw_play
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        return Some(child);
    }

    let mut pw_cat = std::process::Command::new("pw-cat");
    pw_cat.args(["--playback", "--raw", "--rate", &sr_s, "--channels", &ch_s, "--format", "f32"]);
    if let Some(t) = target {
        pw_cat.args(["--target", t]);
    }
    pw_cat.arg("-");
    if let Ok(child) = pw_cat
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        return Some(child);
    }

    let mut paplay = std::process::Command::new("paplay");
    paplay.args([
        "--raw",
        "--format=float32le",
        &format!("--rate={sr_s}"),
        &format!("--channels={ch_s}"),
    ]);
    if let Some(t) = target {
        paplay.arg(format!("--device={t}"));
    }
    if let Ok(child) = paplay
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        return Some(child);
    }

    std::process::Command::new("aplay")
        .args(["-q", "-t", "raw", "-f", "FLOAT_LE", "-r", &sr_s, "-c", &ch_s, "-"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()
}

/// Spawn a live host audio output sink targeting the default output device.
pub fn spawn_host_audio_sink(sample_rate: u32, channels: u32) -> Option<std::process::Child> {
    spawn_host_audio_sink_for_target(sample_rate, channels, None)
}

/// Spawn a live host audio input source (`pw-record` -> `pw-cat --record` -> `parec` -> `arecord`)
/// emitting raw `f32le` PCM on stdout.
pub fn spawn_host_audio_source_for_target(
    sample_rate: u32,
    channels: u32,
    target_node: Option<&str>,
) -> Option<std::process::Child> {
    if cfg!(test)
        || std::env::var_os("MACRUN_NO_AUDIO_SOURCE").is_some()
        || std::env::var_os("MACRUN_NO_AUDIO_SINK").is_some()
    {
        return None;
    }
    let sr_s = sample_rate.max(8000).to_string();
    let ch_s = channels.clamp(1, 32).to_string();
    let target = target_node.filter(|t| !t.is_empty() && *t != "macrun-default-audio-device");

    let mut pw_rec = std::process::Command::new("pw-record");
    pw_rec.args(["--raw", "--rate", &sr_s, "--channels", &ch_s, "--format", "f32"]);
    if let Some(t) = target {
        pw_rec.args(["--target", t]);
    }
    pw_rec.arg("-");
    if let Ok(child) = pw_rec
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        return Some(child);
    }

    let mut pw_cat = std::process::Command::new("pw-cat");
    pw_cat.args(["--record", "--raw", "--rate", &sr_s, "--channels", &ch_s, "--format", "f32"]);
    if let Some(t) = target {
        pw_cat.args(["--target", t]);
    }
    pw_cat.arg("-");
    if let Ok(child) = pw_cat
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        return Some(child);
    }

    let mut parec = std::process::Command::new("parec");
    parec.args([
        "--raw",
        "--format=float32le",
        &format!("--rate={sr_s}"),
        &format!("--channels={ch_s}"),
    ]);
    if let Some(t) = target {
        parec.arg(format!("--device={t}"));
    }
    if let Ok(child) = parec
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
    {
        return Some(child);
    }

    std::process::Command::new("arecord")
        .args(["-q", "-t", "raw", "-f", "FLOAT_LE", "-r", &sr_s, "-c", &ch_s, "-"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()
}

/// Probe media duration/streams using host `ffprobe` / `ffmpeg` (reliable across libavformat ABI versions).
pub fn probe_media_file(path: &str) -> Option<HostMediaProbe> {
    let out = std::process::Command::new("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration,nb_streams",
            "-of",
            "default=noprint_wrappers=1",
            path,
        ])
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let txt = String::from_utf8_lossy(&out.stdout);
    let mut duration_secs = 0.0;
    let mut nb_streams = 0u32;
    for line in txt.lines() {
        if let Some(v) = line.strip_prefix("duration=") {
            duration_secs = v.trim().parse::<f64>().unwrap_or(0.0);
        } else if let Some(v) = line.strip_prefix("nb_streams=") {
            nb_streams = v.trim().parse::<u32>().unwrap_or(0);
        }
    }
    Some(HostMediaProbe {
        duration_secs,
        nb_streams,
    })
}

// ============================================================================
// Tier 4: ALSA (`libasound.so.2`) — CoreAudio / CoreMIDI Host Probe
// ============================================================================

pub fn alsa_available() -> bool {
    static AVAIL: OnceLock<bool> = OnceLock::new();
    *AVAIL.get_or_init(|| !dlopen_any(&[c"libasound.so.2", c"libasound.so"]).is_null())
}

pub fn pipewire_available() -> bool {
    static AVAIL: OnceLock<bool> = OnceLock::new();
    *AVAIL.get_or_init(|| !dlopen_any(&[c"libpipewire-0.3.so.0", c"libpipewire-0.3.so"]).is_null())
}

/// Decode a single video frame at `time_secs` into BGRA8888 pixels via host `ffmpeg`.
pub fn decode_video_frame_bgra(path: &str, time_secs: f64, width: u32, height: u32) -> Option<Vec<u8>> {
    if width == 0 || height == 0 {
        return None;
    }
    let expected = (width as usize).checked_mul(height as usize)?.checked_mul(4)?;
    let out = std::process::Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-ss",
            &format!("{:.3}", time_secs.max(0.0)),
            "-i",
            path,
            "-frames:v",
            "1",
            "-vf",
            &format!("scale={width}:{height}"),
            "-f",
            "rawvideo",
            "-pix_fmt",
            "bgra",
            "pipe:1",
        ])
        .output()
        .ok()?;
    if !out.status.success() || out.stdout.len() < expected {
        return None;
    }
    Some(out.stdout[..expected].to_vec())
}

/// GPU hardware video decode backend selected for `StreamingVideoDecoder`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VideoHwAccel {
    Vulkan,
    Vaapi,
    Cpu,
}

fn codec_supports_hwaccel(codec_name: Option<&str>) -> bool {
    let Some(name) = codec_name else {
        return false;
    };
    let low = name.trim().to_ascii_lowercase();
    matches!(
        low.as_str(),
        "h264" | "avc1" | "hevc" | "h265" | "hvc1" | "hev1" | "vp9" | "av1" | "av01" | "mpeg2video" | "vc1"
    )
}

pub fn detect_video_hwaccel() -> VideoHwAccel {
    static HWACCEL: OnceLock<VideoHwAccel> = OnceLock::new();
    *HWACCEL.get_or_init(|| {
        if let Ok(v) = std::env::var("MACRUN_VIDEO_HWACCEL") {
            match v.trim().to_ascii_lowercase().as_str() {
                "vulkan" => return VideoHwAccel::Vulkan,
                "vaapi" => return VideoHwAccel::Vaapi,
                "cpu" | "none" | "sw" => return VideoHwAccel::Cpu,
                _ => {}
            }
        }
        if cfg!(test) {
            return VideoHwAccel::Cpu;
        }
        if !std::path::Path::new("/dev/dri/renderD128").exists() {
            return VideoHwAccel::Cpu;
        }
        let Ok(out) = std::process::Command::new("ffmpeg")
            .args(["-hide_banner", "-hwaccels"])
            .output()
        else {
            return VideoHwAccel::Cpu;
        };
        if !out.status.success() {
            return VideoHwAccel::Cpu;
        }
        let txt = String::from_utf8_lossy(&out.stdout);
        let has_vulkan = txt.lines().any(|l| l.trim() == "vulkan");
        let has_vaapi = txt.lines().any(|l| l.trim() == "vaapi");
        if has_vulkan && !enumerate_vulkan_gpus().is_empty() {
            VideoHwAccel::Vulkan
        } else if has_vaapi {
            VideoHwAccel::Vaapi
        } else {
            VideoHwAccel::Cpu
        }
    })
}

#[cfg(target_os = "linux")]
fn enlarge_pipe_buffer(stdout: &std::process::ChildStdout) {
    use std::os::unix::io::AsRawFd;
    unsafe extern "C" {
        fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
    }
    const F_SETPIPE_SZ: c_int = 1031;
    let fd = stdout.as_raw_fd();
    unsafe {
        if fcntl(fd, F_SETPIPE_SZ, 1024 * 1024 as c_int) < 0 {
            let _ = fcntl(fd, F_SETPIPE_SZ, 512 * 1024 as c_int);
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn enlarge_pipe_buffer(_stdout: &std::process::ChildStdout) {}

pub enum FrameTakeResult {
    Frame(Vec<u8>),
    NotReady,
    NeedReopen,
}

/// Persistent async-prefetching `ffmpeg` rawvideo BGRA decoder backed by a 4-frame ring buffer.
struct VideoRingState {
    ready: std::collections::VecDeque<(i64, Vec<u8>)>,
    free_bufs: Vec<Vec<u8>>,
    produced_count: u64,
    eof: bool,
    stopped: bool,
}

pub struct StreamingVideoDecoder {
    path: String,
    width: u32,
    height: u32,
    expected: usize,
    total_frames: Option<i64>,
    looping: bool,
    use_hwaccel: bool,
    use_nv12: bool,
    fps: f64,
    is_vfr: bool,
    delivered_any: bool,
    waited_initial: bool,
    last_delivered: i64,
    last_target: Option<i64>,
    shared: std::sync::Arc<(std::sync::Mutex<VideoRingState>, std::sync::Condvar)>,
    child: std::process::Child,
    reader_thread: Option<std::thread::JoinHandle<()>>,
}

fn should_use_nv12(width: u32, height: u32) -> bool {
    width >= 64
        && height >= 64
        && width % 2 == 0
        && height % 2 == 0
        && std::env::var("MACRUN_VIDEO_NV12").ok().as_deref() != Some("0")
}

fn loop_max_forward(total_frames: i64) -> i64 {
    (total_frames / 2).clamp(1, 30)
}

fn spawn_ffmpeg_and_reader(
    path: &str,
    start_secs: f64,
    start_frame_idx: i64,
    loop_frames: Option<i64>,
    width: u32,
    height: u32,
    src_size: Option<(u32, u32)>,
    use_hwaccel: bool,
    use_nv12: bool,
    cfr_fps: Option<f64>,
    expected: usize,
    shared: std::sync::Arc<(std::sync::Mutex<VideoRingState>, std::sync::Condvar)>,
) -> Option<(std::process::Child, std::thread::JoinHandle<()>)> {
    let mut cmd = std::process::Command::new("ffmpeg");
    cmd.args(["-v", "error"]);
    if use_hwaccel {
        match detect_video_hwaccel() {
            VideoHwAccel::Vulkan => {
                cmd.args(["-hwaccel", "vulkan", "-threads", "0"]);
            }
            VideoHwAccel::Vaapi => {
                cmd.args([
                    "-hwaccel",
                    "vaapi",
                    "-hwaccel_device",
                    "/dev/dri/renderD128",
                    "-threads",
                    "0",
                ]);
            }
            VideoHwAccel::Cpu => {
                cmd.args(["-threads", "0"]);
            }
        }
    } else {
        cmd.args(["-threads", "0"]);
    }
    let wrap_n = loop_frames.filter(|&n| n > 1);
    if wrap_n.is_some() {
        cmd.args(["-stream_loop", "-1"]);
    } else {
        cmd.args(["-ss", &format!("{:.6}", start_secs.max(0.0))]);
    }
    cmd.args(["-i", path]);
    if src_size != Some((width, height)) {
        cmd.args(["-vf", &format!("scale={width}:{height}")]);
    }
    if let Some(r) = cfr_fps.filter(|v| v.is_finite() && *v > 0.5) {
        cmd.args(["-fps_mode", "cfr", "-r", &format!("{r:.4}")]);
    }
    cmd.args([
        "-f",
        "rawvideo",
        "-pix_fmt",
        if use_nv12 { "nv12" } else { "bgra" },
        "pipe:1",
    ]);
    let mut child = cmd
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    let stdout = child.stdout.take()?;
    enlarge_pipe_buffer(&stdout);
    let mut reader = std::io::BufReader::with_capacity(expected.min(2 * 1024 * 1024), stdout);
    let reader_thread = std::thread::Builder::new()
        .name("macrun-avf-dec".to_string())
        .spawn(move || {
            let (lock, cv) = &*shared;
            let mut next_idx = if wrap_n.is_some() { 0 } else { start_frame_idx };
            loop {
                let maybe_buf = {
                    let mut st = lock.lock().unwrap();
                    while !st.stopped && st.ready.len() >= 4 {
                        st = cv.wait(st).unwrap();
                    }
                    if st.stopped {
                        break;
                    }
                    st.free_bufs.pop()
                };
                let mut buf = maybe_buf.unwrap_or_else(|| {
                    crate::media::try_pop_pooled_pixel_vec(expected)
                        .unwrap_or_else(|| vec![0u8; expected])
                });
                if std::io::Read::read_exact(&mut reader, &mut buf).is_err() {
                    let mut st = lock.lock().unwrap();
                    st.free_bufs.push(buf);
                    st.eof = true;
                    cv.notify_all();
                    break;
                }
                let mut st = lock.lock().unwrap();
                if st.stopped {
                    st.free_bufs.push(buf);
                    cv.notify_all();
                    break;
                }
                st.ready.push_back((next_idx, buf));
                st.produced_count = st.produced_count.saturating_add(1);
                if let Some(n) = wrap_n {
                    next_idx = (next_idx + 1) % n;
                } else {
                    next_idx += 1;
                }
                cv.notify_all();
            }
        })
        .ok();
    let Some(handle) = reader_thread else {
        let _ = child.kill();
        let _ = child.wait();
        return None;
    };
    Some((child, handle))
}

impl StreamingVideoDecoder {
    #[allow(clippy::too_many_arguments)]
    pub fn open(
        path: &str,
        start_secs: f64,
        start_frame_idx: i64,
        width: u32,
        height: u32,
        src_size: Option<(u32, u32)>,
        total_frames: Option<i64>,
        codec_name: Option<&str>,
        fps: f64,
        is_vfr: bool,
        _explicit_seek: bool,
    ) -> Option<Self> {
        if width == 0 || height == 0 {
            return None;
        }
        let use_nv12 = should_use_nv12(width, height);
        let expected = if use_nv12 {
            (width as usize).checked_mul(height as usize)?.checked_mul(3)? / 2
        } else {
            (width as usize).checked_mul(height as usize)?.checked_mul(4)?
        };
        let total_frames = total_frames.filter(|&n| n > 1);
        let loop_frames =
            total_frames.filter(|&n| start_frame_idx >= 0 && start_frame_idx <= loop_max_forward(n));
        let use_hwaccel =
            codec_supports_hwaccel(codec_name) && detect_video_hwaccel() != VideoHwAccel::Cpu;
        let free_bufs = (0..4)
            .map(|_| {
                crate::media::try_pop_pooled_pixel_vec(expected)
                    .unwrap_or_else(|| vec![0u8; expected])
            })
            .collect();
        let shared = std::sync::Arc::new((
            std::sync::Mutex::new(VideoRingState {
                ready: std::collections::VecDeque::with_capacity(4),
                free_bufs,
                produced_count: 0,
                eof: false,
                stopped: false,
            }),
            std::sync::Condvar::new(),
        ));
        let (child, reader_thread) = spawn_ffmpeg_and_reader(
            path,
            start_secs,
            start_frame_idx,
            loop_frames,
            width,
            height,
            src_size,
            use_hwaccel,
            use_nv12,
            is_vfr.then_some(fps),
            expected,
            std::sync::Arc::clone(&shared),
        )?;
        Some(Self {
            path: path.to_string(),
            width,
            height,
            expected,
            total_frames,
            looping: loop_frames.is_some(),
            use_hwaccel,
            use_nv12,
            fps,
            is_vfr,
            delivered_any: false,
            waited_initial: false,
            last_delivered: if loop_frames.is_some() { -1 } else { start_frame_idx - 1 },
            last_target: None,
            shared,
            child,
            reader_thread: Some(reader_thread),
        })
    }

    pub fn reopen(
        &mut self,
        start_secs: f64,
        start_frame_idx: i64,
        src_size: Option<(u32, u32)>,
        _explicit_seek: bool,
    ) -> bool {
        {
            let (lock, cv) = &*self.shared;
            let mut st = lock.lock().unwrap();
            st.stopped = true;
            cv.notify_all();
        }
        let _ = self.child.kill();
        if let Some(h) = self.reader_thread.take() {
            let _ = h.join();
        }
        let _ = self.child.wait();

        let expected = {
            let (lock, _cv) = &*self.shared;
            let mut st = lock.lock().unwrap();
            while let Some((_, buf)) = st.ready.pop_front() {
                st.free_bufs.push(buf);
            }
            if st.free_bufs.len() < 4 && self.expected > 0 {
                st.free_bufs.push(vec![0u8; self.expected]);
            }
            st.produced_count = 0;
            st.eof = false;
            st.stopped = false;
            self.expected
        };
        if expected == 0 {
            return false;
        }
        let loop_frames = self
            .total_frames
            .filter(|&n| start_frame_idx >= 0 && start_frame_idx <= loop_max_forward(n));
        let Some((child, reader_thread)) = spawn_ffmpeg_and_reader(
            &self.path,
            start_secs,
            start_frame_idx,
            loop_frames,
            self.width,
            self.height,
            src_size,
            self.use_hwaccel,
            self.use_nv12,
            self.is_vfr.then_some(self.fps),
            expected,
            std::sync::Arc::clone(&self.shared),
        ) else {
            return false;
        };
        self.child = child;
        self.reader_thread = Some(reader_thread);
        self.looping = loop_frames.is_some();
        self.delivered_any = false;
        self.waited_initial = false;
        self.last_delivered = if self.looping { -1 } else { start_frame_idx - 1 };
        self.last_target = None;
        true
    }

    pub fn is_looping(&self) -> bool {
        self.looping
    }

    pub fn is_nv12(&self) -> bool {
        self.use_nv12
    }

    pub fn matches(&self, path: &str, width: u32, height: u32) -> bool {
        self.width == width && self.height == height && self.path == path
    }

    pub fn child_id(&self) -> u32 {
        self.child.id()
    }

    pub fn expected_bytes(&self) -> usize {
        self.expected
    }

    pub fn is_within_forward_window(&self, target_idx: i64) -> bool {
        if let Some(n) = self.looping.then_some(self.total_frames).flatten() {
            if target_idx < 0 || target_idx >= n {
                return false;
            }
            let max_fwd = loop_max_forward(n);
            if self.last_delivered < 0 {
                (0..=max_fwd).contains(&target_idx)
            } else {
                let d = (target_idx - self.last_delivered).rem_euclid(n);
                (1..=max_fwd).contains(&d)
            }
        } else {
            target_idx > self.last_delivered && target_idx <= self.last_delivered + 30
        }
    }

    pub fn has_ready_frame(&self, target_idx: i64) -> bool {
        let st = self.shared.0.lock().unwrap();
        if st.eof || st.stopped {
            return true;
        }
        let Some(&(front_idx, _)) = st.ready.front() else {
            return false;
        };
        if self.looping {
            if let Some(n) = self.total_frames {
                let max_fwd = loop_max_forward(n);
                let ahead = (front_idx - target_idx).rem_euclid(n);
                if ahead > 0 && ahead <= max_fwd {
                    return false;
                }
            }
        } else if front_idx > target_idx && front_idx <= target_idx + 30 {
            return false;
        }
        true
    }

    /// Non-blocking zero-copy frame acquisition (waits up to 50ms once on initial open, 0ms thereafter).
    /// Frame-exact pacing: never pops frames ahead of `target_idx` and never discards unread frames
    /// beyond the target step budget, so clips always play at 1.0x speed.
    pub fn take_frame_buf(
        &mut self,
        target_idx: i64,
        explicit_seek: bool,
    ) -> FrameTakeResult {
        if explicit_seek && !self.is_within_forward_window(target_idx) {
            return FrameTakeResult::NeedReopen;
        }
        if !self.looping && !self.is_within_forward_window(target_idx) {
            return FrameTakeResult::NeedReopen;
        }
        let non_seeking_loop = self.looping && !explicit_seek;
        let loop_n = self.looping.then_some(self.total_frames).flatten();
        let step_budget: i64 = if non_seeking_loop {
            if let Some(n) = loop_n {
                if target_idx < 0 || target_idx >= n {
                    return FrameTakeResult::NeedReopen;
                }
                let max_fwd = loop_max_forward(n);
                if let Some(prev_t) = self.last_target {
                    let target_step = (target_idx - prev_t).rem_euclid(n);
                    if target_step > max_fwd {
                        return FrameTakeResult::NeedReopen;
                    }
                    target_step.clamp(1, max_fwd)
                } else {
                    1
                }
            } else {
                1
            }
        } else {
            1
        };
        let (lock, cv) = &*self.shared;
        let mut st = lock.lock().unwrap();
        loop {
            if non_seeking_loop {
                if let Some(n) = loop_n {
                    let max_fwd = loop_max_forward(n);
                    if let Some(&(first_idx, _)) = st.ready.front() {
                        let behind = (target_idx - first_idx).rem_euclid(n);
                        let ahead = (first_idx - target_idx).rem_euclid(n);
                        if behind <= max_fwd {
                            while st.ready.len() > 1 {
                                let Some(&(idx, _)) = st.ready.front() else {
                                    break;
                                };
                                let d = (target_idx - idx).rem_euclid(n);
                                if idx != target_idx && d <= max_fwd {
                                    if let Some((_, old_buf)) = st.ready.pop_front() {
                                        st.free_bufs.push(old_buf);
                                    }
                                    cv.notify_all();
                                } else {
                                    break;
                                }
                            }
                            if let Some(&(front_idx, _)) = st.ready.front() {
                                let d = (target_idx - front_idx).rem_euclid(n);
                                if front_idx == target_idx || d <= max_fwd {
                                    if let Some((idx, buf)) = st.ready.pop_front() {
                                        cv.notify_all();
                                        self.last_delivered = idx;
                                        self.last_target = Some(target_idx);
                                        self.delivered_any = true;
                                        self.waited_initial = true;
                                        return FrameTakeResult::Frame(buf);
                                    }
                                } else {
                                    self.last_target = Some(target_idx);
                                    return FrameTakeResult::NotReady;
                                }
                            }
                        } else if ahead > 0 && ahead <= max_fwd {
                            self.last_target = Some(target_idx);
                            return FrameTakeResult::NotReady;
                        } else {
                            // Decoder drifted > max_fwd behind during smooth forward playback:
                            // advance by at most step_budget frames so we never fast-forward.
                            let mut dropped = 0i64;
                            while st.ready.len() > 1 && dropped < step_budget - 1 {
                                if let Some((_, old_buf)) = st.ready.pop_front() {
                                    st.free_bufs.push(old_buf);
                                }
                                cv.notify_all();
                                dropped += 1;
                            }
                            if let Some((idx, buf)) = st.ready.pop_front() {
                                cv.notify_all();
                                self.last_delivered = idx;
                                self.last_target = Some(target_idx);
                                self.delivered_any = true;
                                self.waited_initial = true;
                                return FrameTakeResult::Frame(buf);
                            }
                        }
                    }
                }
            } else {
                while st.ready.len() > 1 {
                    let Some(&(idx, _)) = st.ready.front() else {
                        break;
                    };
                    if idx < target_idx {
                        if let Some((_, old_buf)) = st.ready.pop_front() {
                            st.free_bufs.push(old_buf);
                        }
                        cv.notify_all();
                    } else {
                        break;
                    }
                }
                if let Some(&(front_idx, _)) = st.ready.front() {
                    let can_deliver = if front_idx == target_idx {
                        true
                    } else if let Some(n) = loop_n {
                        let max_fwd = loop_max_forward(n);
                        let behind =
                            (1..=max_fwd).contains(&(target_idx - front_idx).rem_euclid(n));
                        behind && st.ready.len() == 1
                    } else {
                        front_idx < target_idx && st.ready.len() == 1
                    };
                    if can_deliver {
                        if let Some((idx, buf)) = st.ready.pop_front() {
                            cv.notify_all();
                            self.last_delivered = idx;
                            self.last_target = Some(target_idx);
                            self.delivered_any = true;
                            self.waited_initial = true;
                            return FrameTakeResult::Frame(buf);
                        }
                    } else if !self.delivered_any {
                        return FrameTakeResult::NeedReopen;
                    } else {
                        return FrameTakeResult::NotReady;
                    }
                }
            }
            if st.eof {
                if self.use_hwaccel && st.produced_count == 0 {
                    self.use_hwaccel = false;
                }
                return FrameTakeResult::NeedReopen;
            }
            if st.stopped {
                return FrameTakeResult::NeedReopen;
            }
            if self.delivered_any || self.waited_initial {
                return FrameTakeResult::NotReady;
            }
            self.waited_initial = true;
            let deadline = std::time::Instant::now() + std::time::Duration::from_millis(50);
            while st.ready.is_empty() && !st.eof && !st.stopped {
                let now = std::time::Instant::now();
                if now >= deadline {
                    return FrameTakeResult::NotReady;
                }
                let (guard, timed_out) = cv.wait_timeout(st, deadline - now).unwrap();
                st = guard;
                if timed_out.timed_out() && st.ready.is_empty() {
                    return FrameTakeResult::NotReady;
                }
            }
        }
    }

    pub fn copy_frame_into(&mut self, target_idx: i64, dst: &mut [u8]) -> bool {
        let loop_n = self.looping.then_some(self.total_frames).flatten();
        if !self.is_within_forward_window(target_idx) {
            return false;
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(400);
        let (lock, cv) = &*self.shared;
        let mut st = lock.lock().unwrap();
        loop {
            while let Some(&(idx, _)) = st.ready.front() {
                let is_behind = if let Some(n) = loop_n {
                    let max_fwd = loop_max_forward(n);
                    idx != target_idx && {
                        let d = (target_idx - idx).rem_euclid(n);
                        (1..=max_fwd).contains(&d)
                    }
                } else {
                    idx < target_idx
                };
                if is_behind {
                    if let Some((_, old_buf)) = st.ready.pop_front() {
                        st.free_bufs.push(old_buf);
                    }
                    cv.notify_all();
                } else {
                    break;
                }
            }
            if let Some(&(front_idx, _)) = st.ready.front() {
                if front_idx == target_idx {
                    if let Some((idx, buf)) = st.ready.pop_front() {
                        let copy_len = dst.len().min(buf.len());
                        dst[..copy_len].copy_from_slice(&buf[..copy_len]);
                        st.free_bufs.push(buf);
                        cv.notify_all();
                        self.last_delivered = idx;
                        self.delivered_any = true;
                        return true;
                    }
                } else {
                    return false;
                }
            }
            if st.eof || st.stopped {
                return false;
            }
            let now = std::time::Instant::now();
            if now >= deadline {
                return false;
            }
            let (guard, timed_out) = cv.wait_timeout(st, deadline - now).unwrap();
            st = guard;
            if timed_out.timed_out() && st.ready.is_empty() {
                return false;
            }
        }
    }
}

impl Drop for StreamingVideoDecoder {
    fn drop(&mut self) {
        {
            let (lock, cv) = &*self.shared;
            let mut st = lock.lock().unwrap();
            st.stopped = true;
            cv.notify_all();
        }
        let _ = self.child.kill();
        if let Some(h) = self.reader_thread.take() {
            let _ = h.join();
        }
        let _ = self.child.wait();
    }
}

/// Decode a video frame directly into a `CGImageRef` for `AVAssetImageGenerator` / video cue thumbnails.
pub fn decode_video_frame_to_cgimage(path: &str, time_secs: f64, width: u32, height: u32) -> *mut c_void {
    let Some(bgra) = decode_video_frame_bgra(path, time_secs, width, height) else {
        return core::ptr::null_mut();
    };
    darwin_gui::coregraphics::cg_image_create_from_bgra(width, height, &bgra)
}

#[derive(Clone, Debug)]
pub struct HostAudioDevice {
    pub device_id: u32,
    pub node_name: String,
    pub description: String,
    pub manufacturer: String,
    pub sample_rate: f64,
    pub output_channels: u32,
    pub input_channels: u32,
    pub is_default_output: bool,
    pub is_default_input: bool,
}

fn parse_pactl_sample_spec(spec: &str) -> (u32, f64) {
    let mut channels = 2u32;
    let mut rate = 48000.0f64;
    for tok in spec.split_whitespace() {
        if let Some(c) = tok.strip_suffix("ch") {
            if let Ok(v) = c.parse::<u32>() {
                if v > 0 && v <= 64 {
                    channels = v;
                }
            }
        } else if let Some(r) = tok.strip_suffix("Hz") {
            if let Ok(v) = r.parse::<f64>() {
                if v >= 8000.0 && v <= 384000.0 {
                    rate = v;
                }
            }
        }
    }
    (channels, rate)
}

fn parse_pactl_blocks(txt: &str, is_source: bool, default_name: &str, next_id: &mut u32) -> Vec<HostAudioDevice> {
    let mut out = Vec::new();
    let mut cur_name = String::new();
    let mut cur_desc = String::new();
    let mut cur_ch = 2u32;
    let mut cur_rate = 48000.0f64;
    let mut in_block = false;

    let flush = |out: &mut Vec<HostAudioDevice>,
                 name: &mut String,
                 desc: &mut String,
                 ch: u32,
                 rate: f64,
                 next_id: &mut u32| {
        if name.is_empty() {
            return;
        }
        if is_source && name.ends_with(".monitor") {
            name.clear();
            desc.clear();
            return;
        }
        let id = *next_id;
        *next_id += 1;
        let label = if desc.is_empty() { name.clone() } else { desc.clone() };
        let mfg = if name.contains("Solid_State_Logic") || label.contains("SSL") {
            "Solid State Logic"
        } else if name.contains("Sony") || label.contains("DualSense") {
            "Sony"
        } else if name.contains("hdmi") || label.contains("HDMI") {
            "HDMI / DisplayPort"
        } else {
            "PipeWire"
        };
        let is_def = !default_name.is_empty() && name == default_name;
        out.push(HostAudioDevice {
            device_id: id,
            node_name: name.clone(),
            description: label,
            manufacturer: mfg.to_string(),
            sample_rate: rate,
            output_channels: if is_source { 0 } else { ch },
            input_channels: if is_source { ch } else { 0 },
            is_default_output: !is_source && is_def,
            is_default_input: is_source && is_def,
        });
        name.clear();
        desc.clear();
    };

    for line in txt.lines() {
        if (!is_source && line.starts_with("Sink #")) || (is_source && line.starts_with("Source #")) {
            if in_block {
                flush(&mut out, &mut cur_name, &mut cur_desc, cur_ch, cur_rate, next_id);
            }
            in_block = true;
            cur_ch = 2;
            cur_rate = 48000.0;
            continue;
        }
        if !in_block {
            continue;
        }
        let t = line.trim();
        if let Some(v) = t.strip_prefix("Name:") {
            cur_name = v.trim().to_string();
        } else if let Some(v) = t.strip_prefix("Description:") {
            cur_desc = v.trim().to_string();
        } else if let Some(v) = t.strip_prefix("Sample Specification:") {
            let (ch, sr) = parse_pactl_sample_spec(v.trim());
            cur_ch = ch;
            cur_rate = sr;
        }
    }
    if in_block {
        flush(&mut out, &mut cur_name, &mut cur_desc, cur_ch, cur_rate, next_id);
    }
    out
}

/// Enumerate all real PipeWire/PulseAudio output sinks and input sources on Linux.
pub fn enumerate_host_audio_devices() -> Vec<HostAudioDevice> {
    static CACHE: OnceLock<Vec<HostAudioDevice>> = OnceLock::new();
    CACHE
        .get_or_init(|| {
            let def_sink = std::process::Command::new("pactl")
                .args(["get-default-sink"])
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                .unwrap_or_default();
            let def_source = std::process::Command::new("pactl")
                .args(["get-default-source"])
                .output()
                .ok()
                .filter(|o| o.status.success())
                .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
                .unwrap_or_default();

            let mut next_id = 100u32;
            let mut devs = Vec::new();
            if let Ok(out) = std::process::Command::new("pactl").args(["list", "sinks"]).output() {
                if out.status.success() {
                    let txt = String::from_utf8_lossy(&out.stdout);
                    devs.extend(parse_pactl_blocks(&txt, false, &def_sink, &mut next_id));
                }
            }
            if let Ok(out) = std::process::Command::new("pactl").args(["list", "sources"]).output() {
                if out.status.success() {
                    let txt = String::from_utf8_lossy(&out.stdout);
                    devs.extend(parse_pactl_blocks(&txt, true, &def_source, &mut next_id));
                }
            }
            if devs.is_empty() {
                devs.push(HostAudioDevice {
                    device_id: 100,
                    node_name: "macrun-default-audio-device".to_string(),
                    description: "PipeWire Default Audio Output".to_string(),
                    manufacturer: "macrun".to_string(),
                    sample_rate: 48000.0,
                    output_channels: 2,
                    input_channels: 0,
                    is_default_output: true,
                    is_default_input: false,
                });
            } else {
                // Ensure at least one default output & one default input if present
                if !devs.iter().any(|d| d.is_default_output) {
                    if let Some(d) = devs.iter_mut().find(|d| d.output_channels > 0) {
                        d.is_default_output = true;
                    }
                }
                if !devs.iter().any(|d| d.is_default_input) {
                    if let Some(d) = devs.iter_mut().find(|d| d.input_channels > 0) {
                        d.is_default_input = true;
                    }
                }
            }
            devs
        })
        .clone()
}

/// Enumerate Linux host audio output devices from PipeWire / `/proc/asound/cards`.
pub fn list_host_audio_devices() -> Vec<String> {
    let rich = enumerate_host_audio_devices();
    if !rich.is_empty() {
        return rich.into_iter().map(|d| d.description).collect();
    }
    let mut devs = Vec::new();
    if pipewire_available() {
        devs.push("PipeWire Default Audio Output".to_string());
    }
    if let Ok(cards) = std::fs::read_to_string("/proc/asound/cards") {
        for line in cards.lines() {
            let t = line.trim();
            if t.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                if let Some((_, rest)) = t.split_once("]: ") {
                    devs.push(rest.trim().to_string());
                }
            }
        }
    }
    devs
}

/// Enumerate Linux host ALSA sequencer MIDI ports from `/proc/asound/seq/clients`.
pub fn list_host_midi_ports() -> Vec<String> {
    let mut ports = Vec::new();
    if let Ok(text) = std::fs::read_to_string("/proc/asound/seq/clients") {
        for line in text.lines() {
            let t = line.trim();
            if let Some(rest) = t.strip_prefix("Port ") {
                if let Some(q1) = rest.find('"') {
                    if let Some(q2) = rest[q1 + 1..].find('"') {
                        ports.push(rest[q1 + 1..q1 + 1 + q2].to_string());
                    }
                }
            }
        }
    }
    ports
}

/// Returns true when opt-in Metal->Vulkan GPU bridging is enabled (`MACRUN_ENABLE_METAL_VULKAN=1`).
pub fn metal_vulkan_enabled() -> bool {
    std::env::var("MACRUN_ENABLE_METAL_VULKAN")
        .is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
}

/// Return the primary Vulkan GPU name for `-[MTLDevice name]` when Vulkan is available.
pub fn default_metal_gpu_name() -> Option<String> {
    enumerate_vulkan_gpus().into_iter().next().map(|g| g.name)
}

/// Return the cleaned primary hardware GPU name and PCI device ID for IOKit display properties.
pub fn primary_host_gpu_info() -> (String, u32) {
    static INFO: OnceLock<(String, u32)> = OnceLock::new();
    INFO.get_or_init(|| {
        let gpus = enumerate_vulkan_gpus();
        let chosen = gpus
            .iter()
            .find(|g| {
                let low = g.name.to_ascii_lowercase();
                !low.contains("llvmpipe") && !low.contains("lavapipe") && !low.contains("swiftshader")
            })
            .or_else(|| gpus.first());
        if let Some(gpu) = chosen {
            let mut name = gpu.name.trim().to_string();
            for tag in [" (RADV", " (ANV", " (NVK", " (INTEL", " (LLVMPIPE"] {
                if let Some(idx) = name.to_ascii_uppercase().find(tag) {
                    let prefix = name[..idx].trim();
                    if !prefix.is_empty() {
                        name = prefix.to_string();
                        break;
                    }
                }
            }
            if !name.is_empty() {
                return (name, gpu.device_id);
            }
        }
        ("macrun GPU".to_string(), 0)
    })
    .clone()
}

pub extern "C" fn darwin_io_display_create_info_dictionary(
    framebuffer: u32,
    _options: u32,
) -> *mut c_void {
    let display_id = if (framebuffer & 0xFFFF_0000) == darwin_gui::coregraphics::CG_DISPLAY_IO_SERVICE_BASE {
        (framebuffer & 0xFFFF).max(1)
    } else {
        1
    };
    let displays = darwin_gui::x11_backend::list_displays();
    let disp = displays
        .iter()
        .find(|d| d.display_id == display_id)
        .or_else(|| displays.first());
    let monitor_name = if let Some(d) = disp {
        let name = d.name.trim();
        let make = d.make.trim();
        if !make.is_empty() && !name.is_empty() && !name.to_ascii_lowercase().contains(&make.to_ascii_lowercase()) {
            format!("{make} {name}")
        } else if !name.is_empty() {
            name.to_string()
        } else if !d.model.trim().is_empty() {
            d.model.trim().to_string()
        } else {
            format!("Display {display_id}")
        }
    } else {
        format!("Display {display_id}")
    };

    let names_dict = crate::cf::cf_dictionary_create_mutable(
        core::ptr::null(),
        0,
        core::ptr::null(),
        core::ptr::null(),
    );
    let k_en = crate::cf::create_cf_string_from_str("en_US");
    let v_name = crate::cf::create_cf_string_from_str(&monitor_name);
    crate::cf::cf_dictionary_set_value(names_dict, k_en as *const c_void, v_name as *const c_void);

    let info_dict = crate::cf::cf_dictionary_create_mutable(
        core::ptr::null(),
        0,
        core::ptr::null(),
        core::ptr::null(),
    );
    let k_prod = crate::cf::create_cf_string_from_str("DisplayProductName");
    crate::cf::cf_dictionary_set_value(info_dict, k_prod as *const c_void, names_dict as *const c_void);
    info_dict
}

pub extern "C" fn darwin_io_registry_entry_search_cf_property(
    entry: u32,
    _plane: *const c_char,
    key: *const c_void,
    _allocator: *const c_void,
    _options: u32,
) -> *mut c_void {
    if entry == 0 || key.is_null() {
        return core::ptr::null_mut();
    }
    let Some(key_str) = crate::cf::read_cf_string(key) else {
        return core::ptr::null_mut();
    };
    let (gpu_name, device_id) = primary_host_gpu_info();
    match key_str.as_str() {
        "model" => crate::cf::cf_data_create(
            core::ptr::null(),
            gpu_name.as_ptr(),
            gpu_name.len() as isize,
        ),
        "device-id" if device_id != 0 => {
            let bytes = device_id.to_le_bytes();
            crate::cf::cf_data_create(core::ptr::null(), bytes.as_ptr(), bytes.len() as isize)
        }
        _ => core::ptr::null_mut(),
    }
}

/// Opt-in `_MTLCreateSystemDefaultDevice`: returns a Vulkan-backed `MTLDevice` when
/// `MACRUN_ENABLE_METAL_VULKAN=1`, or `NULL` by default so Qt/QLab stay on the raster path.
pub extern "C" fn darwin_mtl_create_system_default_device() -> *mut c_void {
    if !metal_vulkan_enabled() {
        return core::ptr::null_mut();
    }
    let name = default_metal_gpu_name().unwrap_or_else(|| "macrun Vulkan GPU".to_string());
    crate::objc::create_vulkan_mtl_device(&name)
}

// ============================================================================
// Tier 4: Accelerate BLAS / LAPACK (`cblas_dgemm`, `dgesv_`)
// ============================================================================

/// Pure-Rust IEEE-754 `cblas_dgemm` (RowMajor=101, ColMajor=102; NoTrans=111, Trans=112).
pub extern "C" fn darwin_cblas_dgemm(
    order: c_int,
    trans_a: c_int,
    trans_b: c_int,
    m: c_int,
    n: c_int,
    k: c_int,
    alpha: f64,
    a: *const f64,
    lda: c_int,
    b: *const f64,
    ldb: c_int,
    beta: f64,
    c: *mut f64,
    ldc: c_int,
) {
    if m <= 0 || n <= 0 || k < 0 || a.is_null() || b.is_null() || c.is_null() {
        return;
    }
    let (m, n, k) = (m as usize, n as usize, k as usize);
    let (lda, ldb, ldc) = (lda.max(1) as usize, ldb.max(1) as usize, ldc.max(1) as usize);
    let row_major = order == 101;
    let ta = trans_a == 112 || trans_a == 113;
    let tb = trans_b == 112 || trans_b == 113;

    let get_a = |i: usize, p: usize| -> f64 {
        let idx = if row_major {
            if !ta { i * lda + p } else { p * lda + i }
        } else if !ta {
            p * lda + i
        } else {
            i * lda + p
        };
        unsafe { *a.add(idx) }
    };
    let get_b = |p: usize, j: usize| -> f64 {
        let idx = if row_major {
            if !tb { p * ldb + j } else { j * ldb + p }
        } else if !tb {
            j * ldb + p
        } else {
            p * ldb + j
        };
        unsafe { *b.add(idx) }
    };
    for i in 0..m {
        for j in 0..n {
            let mut sum = 0.0f64;
            for p in 0..k {
                sum += get_a(i, p) * get_b(p, j);
            }
            let c_idx = if row_major { i * ldc + j } else { j * ldc + i };
            unsafe {
                let dst = c.add(c_idx);
                *dst = if beta == 0.0 {
                    alpha * sum
                } else {
                    alpha * sum + beta * (*dst)
                };
            }
        }
    }
}

/// Pure-Rust LAPACK `dgesv_` (solve `A * X = B` in column-major via Gaussian elimination with partial pivoting).
pub extern "C" fn darwin_dgesv(
    n_ptr: *const c_int,
    nrhs_ptr: *const c_int,
    a: *mut f64,
    lda_ptr: *const c_int,
    ipiv: *mut c_int,
    b: *mut f64,
    ldb_ptr: *const c_int,
    info: *mut c_int,
) -> c_int {
    if n_ptr.is_null() || nrhs_ptr.is_null() || a.is_null() || lda_ptr.is_null() || b.is_null() || ldb_ptr.is_null() {
        if !info.is_null() {
            unsafe { *info = -1 };
        }
        return -1;
    }
    let n = unsafe { *n_ptr }.max(0) as usize;
    let nrhs = unsafe { *nrhs_ptr }.max(0) as usize;
    let lda = unsafe { *lda_ptr }.max(1) as usize;
    let ldb = unsafe { *ldb_ptr }.max(1) as usize;

    // Copy column-major A and B into row-major working matrices for clean pivoting
    let mut mat = vec![0.0f64; n * n];
    let mut rhs = vec![0.0f64; n * nrhs];
    for r in 0..n {
        for c in 0..n {
            mat[r * n + c] = unsafe { *a.add(c * lda + r) };
        }
        for j in 0..nrhs {
            rhs[r * nrhs + j] = unsafe { *b.add(j * ldb + r) };
        }
    }
    for k in 0..n {
        let mut piv = k;
        let mut max_v = mat[k * n + k].abs();
        for r in (k + 1)..n {
            let v = mat[r * n + k].abs();
            if v > max_v {
                max_v = v;
                piv = r;
            }
        }
        if !ipiv.is_null() {
            unsafe { *ipiv.add(k) = (piv + 1) as c_int };
        }
        if max_v < 1e-15 {
            if !info.is_null() {
                unsafe { *info = (k + 1) as c_int };
            }
            return (k + 1) as c_int;
        }
        if piv != k {
            for c in k..n {
                mat.swap(k * n + c, piv * n + c);
            }
            for j in 0..nrhs {
                rhs.swap(k * nrhs + j, piv * nrhs + j);
            }
        }
        let diag = mat[k * n + k];
        for r in (k + 1)..n {
            let f = mat[r * n + k] / diag;
            mat[r * n + k] = f;
            for c in (k + 1)..n {
                mat[r * n + c] -= f * mat[k * n + c];
            }
            for j in 0..nrhs {
                rhs[r * nrhs + j] -= f * rhs[k * nrhs + j];
            }
        }
    }
    // Back substitution
    for k in (0..n).rev() {
        let diag = mat[k * n + k];
        for j in 0..nrhs {
            let mut s = rhs[k * nrhs + j];
            for c in (k + 1)..n {
                s -= mat[k * n + c] * rhs[c * nrhs + j];
            }
            rhs[k * nrhs + j] = s / diag;
        }
    }
    // Write solution back to column-major B
    for r in 0..n {
        for j in 0..nrhs {
            unsafe { *b.add(j * ldb + r) = rhs[r * nrhs + j] };
        }
    }
    if !info.is_null() {
        unsafe { *info = 0 };
    }
    0
}

pub extern "C" fn darwin_cc_sha1(data: *const c_void, len: u32, md: *mut u8) -> *mut u8 {
    if md.is_null() {
        return core::ptr::null_mut();
    }
    let slice = if data.is_null() || len == 0 {
        &[][..]
    } else {
        unsafe { core::slice::from_raw_parts(data as *const u8, len as usize) }
    };
    if let Some(digest) = crypto_sha1(slice) {
        unsafe { core::ptr::copy_nonoverlapping(digest.as_ptr(), md, 20) };
    }
    md
}

pub extern "C" fn darwin_cc_sha512(data: *const c_void, len: u32, md: *mut u8) -> *mut u8 {
    if md.is_null() {
        return core::ptr::null_mut();
    }
    let slice = if data.is_null() || len == 0 {
        &[][..]
    } else {
        unsafe { core::slice::from_raw_parts(data as *const u8, len as usize) }
    };
    if let Some(digest) = crypto_sha512(slice) {
        unsafe { core::ptr::copy_nonoverlapping(digest.as_ptr(), md, 64) };
    }
    md
}

pub extern "C" fn darwin_sec_random_copy_bytes(_rnd: *const c_void, count: usize, bytes: *mut u8) -> c_int {
    if bytes.is_null() && count > 0 {
        return -50; // errSecParam
    }
    if count == 0 {
        return 0;
    }
    let slice = unsafe { core::slice::from_raw_parts_mut(bytes, count) };
    if crypto_random_bytes(slice) { 0 } else { -1 }
}

// ============================================================================
// Tier 1: ImageIO (`CGImageSource*`) backed by host `libpng16` + ICNS decoder
// ============================================================================

struct ImageSourceObj {
    width: u32,
    height: u32,
    bgra: Vec<u8>,
}

static IMAGE_SOURCES: crate::StateMap<usize, ImageSourceObj> = crate::StateMap::new();

pub fn decode_image_bytes(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    if bytes.len() >= 8 && &bytes[0..8] == b"\x89PNG\r\n\x1a\n" {
        return darwin_gui::coregraphics::decode_png_bgra(bytes);
    }
    if (bytes.len() >= 12 && &bytes[0..12] == b"\x00\x00\x00\x0cjP  \r\n\x87\n")
        || (bytes.len() >= 4 && &bytes[0..4] == b"\xFF\x4F\xFF\x51")
    {
        return darwin_gui::coregraphics::decode_jp2_bgra(bytes);
    }
    if bytes.len() >= 8 && &bytes[0..4] == b"icns" {
        return darwin_gui::coregraphics::decode_icns_bgra(bytes);
    }
    None
}

pub extern "C" fn darwin_cg_image_source_create_with_data(
    data: *const c_void,
    _options: *const c_void,
) -> *mut c_void {
    if data.is_null() {
        return core::ptr::null_mut();
    }
    let len = crate::cf::cf_data_get_length(data).max(0) as usize;
    let ptr = crate::cf::cf_data_get_byte_ptr(data);
    if ptr.is_null() || len == 0 {
        return core::ptr::null_mut();
    }
    let bytes = unsafe { core::slice::from_raw_parts(ptr, len) };
    let Some((w, h, bgra)) = decode_image_bytes(bytes) else {
        return core::ptr::null_mut();
    };
    let id = Box::into_raw(Box::new([0u64; 4])) as usize;
    IMAGE_SOURCES.lock()
        .insert(id, ImageSourceObj { width: w, height: h, bgra });
    id as *mut c_void
}

pub extern "C" fn darwin_cg_image_source_create_with_data_provider(
    provider: *const c_void,
    _options: *const c_void,
) -> *mut c_void {
    if provider.is_null() {
        return core::ptr::null_mut();
    }
    let Some(bytes) = darwin_gui::coregraphics::data_provider_bytes(provider) else {
        return core::ptr::null_mut();
    };
    if bytes.is_empty() {
        return core::ptr::null_mut();
    }
    let Some((w, h, bgra)) = decode_image_bytes(&bytes) else {
        return core::ptr::null_mut();
    };
    let id = Box::into_raw(Box::new([0u64; 4])) as usize;
    IMAGE_SOURCES
        .lock()
        .insert(id, ImageSourceObj { width: w, height: h, bgra });
    id as *mut c_void
}

pub extern "C" fn darwin_cg_image_source_create_with_url(
    url: *const c_void,
    _options: *const c_void,
) -> *mut c_void {
    if url.is_null() {
        return core::ptr::null_mut();
    }
    let path_cf = crate::cf::cf_url_copy_file_system_path(url, 0);
    let path = crate::cf::read_cf_string(path_cf).unwrap_or_default();
    if path.is_empty() {
        return core::ptr::null_mut();
    }
    let Ok(bytes) = std::fs::read(&path) else {
        return core::ptr::null_mut();
    };
    let Some((w, h, bgra)) = decode_image_bytes(&bytes) else {
        return core::ptr::null_mut();
    };
    let id = Box::into_raw(Box::new([0u64; 4])) as usize;
    IMAGE_SOURCES.lock()
        .insert(id, ImageSourceObj { width: w, height: h, bgra });
    id as *mut c_void
}

pub extern "C" fn darwin_cg_image_source_get_count(src: *const c_void) -> usize {
    if src.is_null() {
        return 0;
    }
    if IMAGE_SOURCES.with(|m| m.contains_key(&(src as usize)))
    {
        1
    } else {
        0
    }
}

pub extern "C" fn darwin_cg_image_source_create_image_at_index(
    src: *const c_void,
    index: usize,
    _options: *const c_void,
) -> *mut c_void {
    if src.is_null() || index != 0 {
        return core::ptr::null_mut();
    }
    let g = IMAGE_SOURCES.lock();
    let Some(obj) = g.get(&(src as usize)) else {
        return core::ptr::null_mut();
    };
    darwin_gui::coregraphics::cg_image_create_from_bgra(obj.width, obj.height, &obj.bgra)
}

pub extern "C" fn darwin_cg_image_source_copy_properties_at_index(
    src: *const c_void,
    index: usize,
    _options: *const c_void,
) -> *mut c_void {
    if src.is_null() || index != 0 {
        return core::ptr::null_mut();
    }
    let dims = IMAGE_SOURCES.lock().get(&(src as usize)).map(|o| (o.width as i64, o.height as i64));
    let Some((w, h)) = dims else {
        return core::ptr::null_mut();
    };
    let d = crate::cf::cf_dictionary_create_mutable(core::ptr::null(), 0, core::ptr::null(), core::ptr::null());
    let kw = crate::cf::create_cf_string_from_str("PixelWidth");
    let kh = crate::cf::create_cf_string_from_str("PixelHeight");
    let nw = crate::cf::cf_number_create(core::ptr::null(), 4, (&raw const w) as *const c_void);
    let nh = crate::cf::cf_number_create(core::ptr::null(), 4, (&raw const h) as *const c_void);
    crate::cf::cf_dictionary_set_value(d, kw as *const c_void, nw as *const c_void);
    crate::cf::cf_dictionary_set_value(d, kh as *const c_void, nh as *const c_void);
    d
}

// ============================================================================
// Tier 0/1: Host C-ABI Library Forwarders (libsqlite3, libz, libxml2, libbz2, libiconv)
// ============================================================================

fn forward_host_c_library(
    reg: &mut HashMap<&'static str, usize>,
    so_names: &[&CStr],
    symbols: &[(&'static str, &CStr)],
) -> usize {
    let h = dlopen_any(so_names);
    if h.is_null() {
        return 0;
    }
    let mut count = 0usize;
    for &(darwin_name, linux_sym) in symbols {
        let p = unsafe { dlsym(h, linux_sym.as_ptr()) };
        if !p.is_null() {
            reg.insert(darwin_name, p as usize);
            count += 1;
        }
    }
    count
}

// ============================================================================
// Tier 0/4: Network.framework (re-exported from `crate::net::network_fw`)
// ============================================================================
#[allow(unused_imports)]
pub use crate::net::network_fw::{
    darwin_nw_connection_cancel, darwin_nw_connection_create, darwin_nw_connection_set_queue,
    darwin_nw_connection_set_state_changed_handler, darwin_nw_connection_start,
    darwin_nw_endpoint_create_host, darwin_nw_parameters_create_secure_tcp,
    darwin_nw_parameters_create_secure_udp, darwin_nw_path_get_status,
    darwin_nw_path_monitor_cancel, darwin_nw_path_monitor_create,
    darwin_nw_path_monitor_create_with_type, darwin_nw_path_monitor_set_queue,
    darwin_nw_path_monitor_set_update_handler, darwin_nw_path_monitor_start,
    darwin_nw_path_uses_interface_type, darwin_nw_release, darwin_nw_retain,
};

// ============================================================================
// Tier 0: Darwin libSystem math/locale helpers (`___isfinited`, `___fpclassifyd`, `___mb_cur_max`, `_getprogname`)
// ============================================================================

pub extern "C" fn darwin_isfinited(x: f64) -> c_int {
    if x.is_finite() { 1 } else { 0 }
}

pub extern "C" fn darwin_isfinitef(x: f32) -> c_int {
    if x.is_finite() { 1 } else { 0 }
}

pub extern "C" fn darwin_fpclassifyd(x: f64) -> c_int {
    use core::num::FpCategory;
    match x.classify() {
        FpCategory::Nan => 1,       // FP_NAN
        FpCategory::Infinite => 2,  // FP_INFINITE
        FpCategory::Zero => 3,      // FP_ZERO
        FpCategory::Normal => 4,    // FP_NORMAL
        FpCategory::Subnormal => 5, // FP_SUBNORMAL
    }
}

pub extern "C" fn darwin_fpclassifyf(x: f32) -> c_int {
    use core::num::FpCategory;
    match x.classify() {
        FpCategory::Nan => 1,
        FpCategory::Infinite => 2,
        FpCategory::Zero => 3,
        FpCategory::Normal => 4,
        FpCategory::Subnormal => 5,
    }
}

pub extern "C" fn darwin_mb_cur_max() -> c_int {
    4 // UTF-8 max multibyte length
}

pub extern "C" fn darwin_mb_cur_max_l(_loc: *const c_void) -> c_int {
    4
}

pub extern "C" fn darwin_getprogname() -> *const c_char {
    static PROG: OnceLock<std::ffi::CString> = OnceLock::new();
    PROG.get_or_init(|| {
        let name = std::env::args()
            .next()
            .and_then(|s| std::path::Path::new(&s).file_name().map(|f| f.to_string_lossy().into_owned()))
            .unwrap_or_else(|| "macrun".to_string());
        std::ffi::CString::new(name).unwrap_or_else(|_| std::ffi::CString::new("macrun").unwrap())
    })
    .as_ptr()
}

pub fn register_symbols(reg: &mut HashMap<&'static str, usize>) {
    reg.insert("_CC_SHA1", darwin_cc_sha1 as *const () as usize);
    reg.insert("_CC_SHA512", darwin_cc_sha512 as *const () as usize);
    reg.insert("_SecRandomCopyBytes", darwin_sec_random_copy_bytes as *const () as usize);
    reg.insert("___isfinited", darwin_isfinited as *const () as usize);
    reg.insert("___isfinitef", darwin_isfinitef as *const () as usize);
    reg.insert("___fpclassifyd", darwin_fpclassifyd as *const () as usize);
    reg.insert("___fpclassifyf", darwin_fpclassifyf as *const () as usize);
    reg.insert("___mb_cur_max", darwin_mb_cur_max as *const () as usize);
    reg.insert("____mb_cur_max_l", darwin_mb_cur_max_l as *const () as usize);
    reg.insert("_getprogname", darwin_getprogname as *const () as usize);
    reg.insert("_cblas_dgemm", darwin_cblas_dgemm as *const () as usize);
    reg.insert("_dgesv_", darwin_dgesv as *const () as usize);
    reg.insert("_CGImageSourceCreateWithData", darwin_cg_image_source_create_with_data as *const () as usize);
    reg.insert("_CGImageSourceCreateWithDataProvider", darwin_cg_image_source_create_with_data_provider as *const () as usize);
    reg.insert("_CGImageSourceCreateWithURL", darwin_cg_image_source_create_with_url as *const () as usize);
    reg.insert("_CGImageSourceGetCount", darwin_cg_image_source_get_count as *const () as usize);
    reg.insert("_CGImageSourceCreateImageAtIndex", darwin_cg_image_source_create_image_at_index as *const () as usize);
    reg.insert("_CGImageSourceCopyPropertiesAtIndex", darwin_cg_image_source_copy_properties_at_index as *const () as usize);
    reg.insert("_MTLCreateSystemDefaultDevice", darwin_mtl_create_system_default_device as *const () as usize);
    reg.insert("_IODisplayCreateInfoDictionary", darwin_io_display_create_info_dictionary as *const () as usize);
    reg.insert("_IORegistryEntrySearchCFProperty", darwin_io_registry_entry_search_cf_property as *const () as usize);

    // Network.framework (real TCP/path-monitor implementation in `crate::net::network_fw`)
    crate::net::network_fw::register_symbols(reg);

    // /usr/lib/libsqlite3.dylib -> host libsqlite3.so.0
    forward_host_c_library(
        reg,
        &[c"libsqlite3.so.0", c"libsqlite3.so"],
        &[
            ("_sqlite3_open", c"sqlite3_open"),
            ("_sqlite3_open_v2", c"sqlite3_open_v2"),
            ("_sqlite3_close", c"sqlite3_close"),
            ("_sqlite3_close_v2", c"sqlite3_close_v2"),
            ("_sqlite3_exec", c"sqlite3_exec"),
            ("_sqlite3_prepare_v2", c"sqlite3_prepare_v2"),
            ("_sqlite3_prepare_v3", c"sqlite3_prepare_v3"),
            ("_sqlite3_step", c"sqlite3_step"),
            ("_sqlite3_reset", c"sqlite3_reset"),
            ("_sqlite3_finalize", c"sqlite3_finalize"),
            ("_sqlite3_clear_bindings", c"sqlite3_clear_bindings"),
            ("_sqlite3_bind_int", c"sqlite3_bind_int"),
            ("_sqlite3_bind_int64", c"sqlite3_bind_int64"),
            ("_sqlite3_bind_double", c"sqlite3_bind_double"),
            ("_sqlite3_bind_text", c"sqlite3_bind_text"),
            ("_sqlite3_bind_blob", c"sqlite3_bind_blob"),
            ("_sqlite3_bind_null", c"sqlite3_bind_null"),
            ("_sqlite3_column_count", c"sqlite3_column_count"),
            ("_sqlite3_column_type", c"sqlite3_column_type"),
            ("_sqlite3_column_name", c"sqlite3_column_name"),
            ("_sqlite3_column_int", c"sqlite3_column_int"),
            ("_sqlite3_column_int64", c"sqlite3_column_int64"),
            ("_sqlite3_column_double", c"sqlite3_column_double"),
            ("_sqlite3_column_text", c"sqlite3_column_text"),
            ("_sqlite3_column_blob", c"sqlite3_column_blob"),
            ("_sqlite3_column_bytes", c"sqlite3_column_bytes"),
            ("_sqlite3_errmsg", c"sqlite3_errmsg"),
            ("_sqlite3_errcode", c"sqlite3_errcode"),
            ("_sqlite3_changes", c"sqlite3_changes"),
            ("_sqlite3_last_insert_rowid", c"sqlite3_last_insert_rowid"),
            ("_sqlite3_busy_timeout", c"sqlite3_busy_timeout"),
            ("_sqlite3_free", c"sqlite3_free"),
            ("_sqlite3_malloc", c"sqlite3_malloc"),
            ("_sqlite3_libversion", c"sqlite3_libversion"),
            ("_sqlite3_libversion_number", c"sqlite3_libversion_number"),
            ("_sqlite3_sourceid", c"sqlite3_sourceid"),
        ],
    );

    // /usr/lib/libz.1.dylib -> host libz.so.1
    forward_host_c_library(
        reg,
        &[c"libz.so.1", c"libz.so"],
        &[
            ("_deflateInit_", c"deflateInit_"),
            ("_deflateInit2_", c"deflateInit2_"),
            ("_deflate", c"deflate"),
            ("_deflateEnd", c"deflateEnd"),
            ("_deflateReset", c"deflateReset"),
            ("_inflateInit_", c"inflateInit_"),
            ("_inflateInit2_", c"inflateInit2_"),
            ("_inflate", c"inflate"),
            ("_inflateEnd", c"inflateEnd"),
            ("_inflateReset", c"inflateReset"),
            ("_compress", c"compress"),
            ("_compress2", c"compress2"),
            ("_compressBound", c"compressBound"),
            ("_uncompress", c"uncompress"),
            ("_crc32", c"crc32"),
            ("_adler32", c"adler32"),
            ("_gzopen", c"gzopen"),
            ("_gzread", c"gzread"),
            ("_gzwrite", c"gzwrite"),
            ("_gzclose", c"gzclose"),
            ("_gzeof", c"gzeof"),
            ("_zlibVersion", c"zlibVersion"),
        ],
    );

    // /usr/lib/libxml2.2.dylib -> host libxml2.so.16 / libxml2.so.2
    forward_host_c_library(
        reg,
        &[c"libxml2.so.16", c"libxml2.so.2", c"libxml2.so"],
        &[
            ("_xmlInitParser", c"xmlInitParser"),
            ("_xmlCleanupParser", c"xmlCleanupParser"),
            ("_xmlReadMemory", c"xmlReadMemory"),
            ("_xmlReadFile", c"xmlReadFile"),
            ("_xmlParseMemory", c"xmlParseMemory"),
            ("_xmlParseDoc", c"xmlParseDoc"),
            ("_xmlFreeDoc", c"xmlFreeDoc"),
            ("_xmlDocGetRootElement", c"xmlDocGetRootElement"),
            ("_xmlNodeGetContent", c"xmlNodeGetContent"),
            ("_xmlGetProp", c"xmlGetProp"),
            ("_xmlNewDoc", c"xmlNewDoc"),
            ("_xmlNewNode", c"xmlNewNode"),
            ("_xmlDocSetRootElement", c"xmlDocSetRootElement"),
            ("_xmlNewChild", c"xmlNewChild"),
            ("_xmlSetProp", c"xmlSetProp"),
            ("_xmlDocDumpMemory", c"xmlDocDumpMemory"),
            ("_xmlXPathNewContext", c"xmlXPathNewContext"),
            ("_xmlXPathEvalExpression", c"xmlXPathEvalExpression"),
            ("_xmlXPathFreeContext", c"xmlXPathFreeContext"),
            ("_xmlXPathFreeObject", c"xmlXPathFreeObject"),
            ("_xmlStrcmp", c"xmlStrcmp"),
            ("_xmlFree", c"xmlFree"),
        ],
    );

    // /usr/lib/libbz2.1.0.dylib -> host libbz2.so.1.0
    forward_host_c_library(
        reg,
        &[c"libbz2.so.1.0", c"libbz2.so.1", c"libbz2.so"],
        &[
            ("_BZ2_bzCompressInit", c"BZ2_bzCompressInit"),
            ("_BZ2_bzCompress", c"BZ2_bzCompress"),
            ("_BZ2_bzCompressEnd", c"BZ2_bzCompressEnd"),
            ("_BZ2_bzDecompressInit", c"BZ2_bzDecompressInit"),
            ("_BZ2_bzDecompress", c"BZ2_bzDecompress"),
            ("_BZ2_bzDecompressEnd", c"BZ2_bzDecompressEnd"),
            ("_BZ2_bzBuffToBuffCompress", c"BZ2_bzBuffToBuffCompress"),
            ("_BZ2_bzBuffToBuffDecompress", c"BZ2_bzBuffToBuffDecompress"),
            ("_BZ2_bzlibVersion", c"BZ2_bzlibVersion"),
        ],
    );

    // /usr/lib/libiconv.2.dylib -> host glibc iconv
    forward_host_c_library(
        reg,
        &[c"libc.so.6"],
        &[
            ("_iconv_open", c"iconv_open"),
            ("_iconv", c"iconv"),
            ("_iconv_close", c"iconv_close"),
            ("_libiconv_open", c"iconv_open"),
            ("_libiconv", c"iconv"),
            ("_libiconv_close", c"iconv_close"),
        ],
    );

    // libm math helpers (float32 + extended float64) -> host libm.so.6
    forward_host_c_library(
        reg,
        &[c"libm.so.6"],
        &[
            ("_llround", c"llround"),
            ("_llroundf", c"llroundf"),
            ("_lround", c"lround"),
            ("_lroundf", c"lroundf"),
            ("_llrint", c"llrint"),
            ("_llrintf", c"llrintf"),
            ("_lrint", c"lrint"),
            ("_lrintf", c"lrintf"),
            ("_sinf", c"sinf"),
            ("_cosf", c"cosf"),
            ("_tanf", c"tanf"),
            ("_asinf", c"asinf"),
            ("_acosf", c"acosf"),
            ("_atanf", c"atanf"),
            ("_atan2f", c"atan2f"),
            ("_sinhf", c"sinhf"),
            ("_coshf", c"coshf"),
            ("_tanhf", c"tanhf"),
            ("_sinh", c"sinh"),
            ("_cosh", c"cosh"),
            ("_tanh", c"tanh"),
            ("_asinh", c"asinh"),
            ("_acosh", c"acosh"),
            ("_atanh", c"atanh"),
            ("_asinhf", c"asinhf"),
            ("_acoshf", c"acoshf"),
            ("_atanhf", c"atanhf"),
            ("_expf", c"expf"),
            ("_exp2", c"exp2"),
            ("_exp2f", c"exp2f"),
            ("_expm1", c"expm1"),
            ("_expm1f", c"expm1f"),
            ("_logf", c"logf"),
            ("_log2", c"log2"),
            ("_log2f", c"log2f"),
            ("_log10f", c"log10f"),
            ("_log1p", c"log1p"),
            ("_log1pf", c"log1pf"),
            ("_powf", c"powf"),
            ("_sqrtf", c"sqrtf"),
            ("_cbrt", c"cbrt"),
            ("_cbrtf", c"cbrtf"),
            ("_hypot", c"hypot"),
            ("_hypotf", c"hypotf"),
            ("_fabsf", c"fabsf"),
            ("_fmodf", c"fmodf"),
            ("_floorf", c"floorf"),
            ("_ceilf", c"ceilf"),
            ("_roundf", c"roundf"),
            ("_trunc", c"trunc"),
            ("_truncf", c"truncf"),
            ("_rint", c"rint"),
            ("_rintf", c"rintf"),
            ("_nearbyint", c"nearbyint"),
            ("_nearbyintf", c"nearbyintf"),
            ("_remainder", c"remainder"),
            ("_remainderf", c"remainderf"),
            ("_fma", c"fma"),
            ("_fmaf", c"fmaf"),
            ("_fmin", c"fmin"),
            ("_fminf", c"fminf"),
            ("_fmax", c"fmax"),
            ("_fmaxf", c"fmaxf"),
            ("_copysign", c"copysign"),
            ("_copysignf", c"copysignf"),
            ("_ldexp", c"ldexp"),
            ("_ldexpf", c"ldexpf"),
            ("_frexp", c"frexp"),
            ("_frexpf", c"frexpf"),
            ("_modf", c"modf"),
            ("_modff", c"modff"),
            ("_scalbn", c"scalbn"),
            ("_scalbnf", c"scalbnf"),
            ("_nextafter", c"nextafter"),
            ("_nextafterf", c"nextafterf"),
            ("_erf", c"erf"),
            ("_erff", c"erff"),
            ("_erfc", c"erfc"),
            ("_erfcf", c"erfcf"),
            ("_lgamma", c"lgamma"),
            ("_lgammaf", c"lgammaf"),
            ("_tgamma", c"tgamma"),
            ("_tgammaf", c"tgammaf"),
        ],
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tier0_openssl_sha256_chachapoly_and_aes_cbc_roundtrip() {
        assert!(openssl_available(), "host libcrypto.so should be available");
        let digest = crypto_sha256(b"macrun").expect("sha256");
        assert_eq!(digest.len(), 32);
        let mut rnd = [0u8; 32];
        assert!(crypto_random_bytes(&mut rnd));
        assert!(rnd.iter().any(|&b| b != 0));

        // ChaCha20-Poly1305 AEAD seal/open
        let key = [0x42u8; 32];
        let nonce = [0x11u8; 12];
        let (ct, tag) = crypto_chachapoly_seal(&key, &nonce, b"hello qlab", b"aad").expect("seal");
        let pt = crypto_chachapoly_open(&key, &nonce, &ct, &tag, b"aad").expect("open");
        assert_eq!(pt, b"hello qlab");

        // AES-256-CBC encrypt/decrypt
        let iv = [0x22u8; 16];
        let enc = crypto_aes_cbc(true, &key, &iv, b"secret payload").expect("aes enc");
        let dec = crypto_aes_cbc(false, &key, &iv, &enc).expect("aes dec");
        assert_eq!(dec, b"secret payload");

        // AES-256-GCM AEAD seal/open
        let (gcm_ct, gcm_tag) = crypto_aes_256_gcm_seal(&key, &nonce, b"gcm payload", b"hdr").expect("gcm seal");
        let gcm_pt = crypto_aes_256_gcm_open(&key, &nonce, &gcm_ct, &gcm_tag, b"hdr").expect("gcm open");
        assert_eq!(gcm_pt, b"gcm payload");
    }

    #[test]
    fn tier1_imageio_cgimagesource_decodes_png() {
        // Minimal valid 1x1 RGBA PNG (red pixel)
        const PNG_1X1: &[u8] = &[
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A,
            0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
            0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01,
            0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
            0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41,
            0x54, 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0,
            0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99,
            0x3D, 0x1D, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
            0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
        ];
        let cf_data = crate::cf::cf_data_create(core::ptr::null(), PNG_1X1.as_ptr(), PNG_1X1.len() as isize);
        let src = darwin_cg_image_source_create_with_data(cf_data as *const c_void, core::ptr::null());
        assert!(!src.is_null(), "CGImageSourceCreateWithData should decode valid PNG");
        assert_eq!(darwin_cg_image_source_get_count(src), 1);
        let cg_img = darwin_cg_image_source_create_image_at_index(src, 0, core::ptr::null());
        assert!(!cg_img.is_null(), "CGImageSourceCreateImageAtIndex should return CGImageRef");
        assert_eq!(darwin_gui::coregraphics::cg_image_get_width(cg_img), 1);
        assert_eq!(darwin_gui::coregraphics::cg_image_get_height(cg_img), 1);
        let props = darwin_cg_image_source_copy_properties_at_index(src, 0, core::ptr::null());
        assert!(!props.is_null());

        let dp = darwin_gui::coregraphics::cg_data_provider_create_with_data(
            core::ptr::null_mut(),
            PNG_1X1.as_ptr(),
            PNG_1X1.len(),
            core::ptr::null(),
        );
        assert!(!dp.is_null());
        let src_dp = darwin_cg_image_source_create_with_data_provider(dp, core::ptr::null());
        assert!(!src_dp.is_null(), "CGImageSourceCreateWithDataProvider should decode valid PNG");
        assert_eq!(darwin_cg_image_source_get_count(src_dp), 1);
        let img_dp = darwin_cg_image_source_create_image_at_index(src_dp, 0, core::ptr::null());
        assert!(!img_dp.is_null(), "CGImageSourceCreateImageAtIndex from data provider should return CGImageRef");
        assert_eq!(darwin_gui::coregraphics::cg_image_get_width(img_dp), 1);
        assert_eq!(darwin_gui::coregraphics::cg_image_get_height(img_dp), 1);
        darwin_gui::coregraphics::cg_image_release(img_dp);
        darwin_gui::coregraphics::cg_data_provider_release(dp);
    }

    #[test]
    fn tier0_keychain_and_libcurl_availability() {
        keychain_set("com.figure53.QLab", "license", b"ok".to_vec());
        assert_eq!(keychain_get("com.figure53.QLab", "license"), Some(b"ok".to_vec()));
        assert!(keychain_delete("com.figure53.QLab", "license"));
        assert_eq!(keychain_get("com.figure53.QLab", "license"), None);
        assert!(libcurl_available(), "host libcurl.so.4 should be available");
    }

    #[test]
    fn tier4_accelerate_cblas_dgemm_and_dgesv() {
        // 2x2 RowMajor: [[1, 2], [3, 4]] * [[5, 6], [7, 8]] = [[19, 22], [43, 50]]
        let a = [1.0, 2.0, 3.0, 4.0];
        let b = [5.0, 6.0, 7.0, 8.0];
        let mut c = [0.0; 4];
        darwin_cblas_dgemm(101, 111, 111, 2, 2, 2, 1.0, a.as_ptr(), 2, b.as_ptr(), 2, 0.0, c.as_mut_ptr(), 2);
        assert_eq!(c, [19.0, 22.0, 43.0, 50.0]);

        // Solve [[2, 1], [1, 3]] * [x, y]^T = [5, 10]^T -> x = 1, y = 3 (column-major!)
        let mut mat = [2.0, 1.0, 1.0, 3.0];
        let mut rhs = [5.0, 10.0];
        let mut ipiv = [0; 2];
        let mut info = 0;
        let n = 2;
        let nrhs = 1;
        darwin_dgesv(&n, &nrhs, mat.as_mut_ptr(), &n, ipiv.as_mut_ptr(), rhs.as_mut_ptr(), &n, &mut info);
        assert_eq!(info, 0);
        assert!((rhs[0] - 1.0).abs() < 1e-9);
        assert!((rhs[1] - 3.0).abs() < 1e-9);
    }

    #[test]
    fn tier4_host_media_and_vulkan_probes() {
        assert!(alsa_available());
        assert!(pipewire_available());
        assert!(ffmpeg_available());
        let _gpus = enumerate_vulkan_gpus();
    }

    #[test]
    fn host_c_libraries_sqlite3_zlib_xml2_bz2_iconv_and_network_register() {
        let mut reg = HashMap::new();
        register_symbols(&mut reg);
        // Verify all key forwarded C-ABI symbols resolved from Linux host .so files
        for sym in [
            "_sqlite3_open",
            "_sqlite3_exec",
            "_sqlite3_close",
            "_compress",
            "_uncompress",
            "_crc32",
            "_xmlReadMemory",
            "_xmlFreeDoc",
            "_BZ2_bzBuffToBuffCompress",
            "_BZ2_bzBuffToBuffDecompress",
            "_iconv_open",
            "_iconv_close",
            "_nw_path_monitor_create",
            "_nw_path_get_status",
        ] {
            assert!(reg.contains_key(sym), "missing forwarded host symbol: {sym}");
        }

        // Live SQLite3 in-memory DB open/exec/close via forwarded host symbol
        let open_fn: unsafe extern "C" fn(*const c_char, *mut *mut c_void) -> c_int =
            unsafe { core::mem::transmute(reg["_sqlite3_open"]) };
        let close_fn: unsafe extern "C" fn(*mut c_void) -> c_int =
            unsafe { core::mem::transmute(reg["_sqlite3_close"]) };
        let mut db: *mut c_void = core::ptr::null_mut();
        assert_eq!(unsafe { open_fn(c":memory:".as_ptr(), &raw mut db) }, 0);
        assert!(!db.is_null());
        assert_eq!(unsafe { close_fn(db) }, 0);

        // Live Network.framework path monitor check
        let mon = darwin_nw_path_monitor_create();
        assert!(!mon.is_null());
        assert_eq!(darwin_nw_path_get_status(mon), 1);
    }

    #[test]
    fn next_wave_ffmpeg_video_frame_decode_and_audio_midi_discovery() {
        let tmp = std::env::temp_dir().join(format!("macrun_vid_test_{}.mp4", std::process::id()));
        let status = std::process::Command::new("ffmpeg")
            .args([
                "-y", "-v", "error",
                "-f", "lavfi", "-i", "color=c=blue:s=32x24:d=0.2",
                "-pix_fmt", "yuv420p",
                tmp.to_str().unwrap(),
            ])
            .status();
        if let Ok(st) = status {
            if st.success() {
                let probe = probe_media_file(tmp.to_str().unwrap()).expect("ffprobe duration");
                assert!(probe.duration_secs > 0.0);
                assert!(probe.nb_streams >= 1);
                let cg = decode_video_frame_to_cgimage(tmp.to_str().unwrap(), 0.0, 32, 24);
                assert!(!cg.is_null(), "FFmpeg frame should decode into CGImageRef");
                assert_eq!(darwin_gui::coregraphics::cg_image_get_width(cg), 32);
                assert_eq!(darwin_gui::coregraphics::cg_image_get_height(cg), 24);
            }
        }
        let _ = std::fs::remove_file(&tmp);

        let audio = list_host_audio_devices();
        assert!(!audio.is_empty(), "should discover at least PipeWire or ALSA audio device");
        let _midi = list_host_midi_ports();
    }

    #[test]
    fn streaming_video_decoder_loops_without_respawn() {
        let tmp = std::env::temp_dir().join(format!("macrun_loop_test_{}.mp4", std::process::id()));
        let status = std::process::Command::new("ffmpeg")
            .args([
                "-y", "-v", "error",
                "-f", "lavfi", "-i", "testsrc=s=32x24:r=30:d=0.2",
                "-pix_fmt", "yuv420p",
                tmp.to_str().unwrap(),
            ])
            .status();
        if let Ok(st) = status {
            if st.success() {
                let mut dec = StreamingVideoDecoder::open(
                    tmp.to_str().unwrap(),
                    0.0,
                    0,
                    32,
                    24,
                    Some((32, 24)),
                    Some(6),
                    Some("h264"),
                    30.0,
                    false,
                    false,
                )
                .expect("open looping StreamingVideoDecoder");
                let initial_pid = dec.child_id();
                let mut buf = vec![0u8; 32 * 24 * 4];
                for frame_idx in [0, 1, 2, 3, 4, 5, 0, 1, 2] {
                    assert!(
                        dec.copy_frame_into(frame_idx, &mut buf),
                        "expected looping frame {frame_idx} without reopen"
                    );
                }
                assert_eq!(dec.child_id(), initial_pid, "ffmpeg must not respawn on loop wrap");

                // Also verify opening slightly past frame 0 (<= loop_max_forward(6) == 3)
                // still uses clean `-stream_loop -1` without `-ss` and wraps without respawn.
                let mut dec2 = StreamingVideoDecoder::open(
                    tmp.to_str().unwrap(),
                    0.066,
                    2,
                    32,
                    24,
                    Some((32, 24)),
                    Some(6),
                    Some("h264"),
                    30.0,
                    false,
                    false,
                )
                .expect("open looping StreamingVideoDecoder at frame 2");
                let initial_pid2 = dec2.child_id();
                for frame_idx in [2, 3, 4, 5, 0, 1, 2] {
                    let mut got = None;
                    for _ in 0..100 {
                        match dec2.take_frame_buf(frame_idx, false) {
                            FrameTakeResult::Frame(f) => {
                                got = Some(f);
                                break;
                            }
                            FrameTakeResult::NotReady => {
                                std::thread::sleep(std::time::Duration::from_millis(5));
                            }
                            FrameTakeResult::NeedReopen => panic!("unexpected NeedReopen on frame {frame_idx}"),
                        }
                    }
                    let _ = got.expect("expected looping frame via take_frame_buf");
                }
                assert_eq!(
                    dec2.child_id(),
                    initial_pid2,
                    "ffmpeg must not respawn on loop wrap when opened near start"
                );

                // Verify 8 consecutive frames without manual recycling never starve/deadlock or respawn.
                for i in 0..8 {
                    let frame_idx = (3 + i) % 6;
                    let mut got = None;
                    for _ in 0..100 {
                        match dec2.take_frame_buf(frame_idx, false) {
                            FrameTakeResult::Frame(f) => {
                                got = Some(f);
                                break;
                            }
                            FrameTakeResult::NotReady => {
                                std::thread::sleep(std::time::Duration::from_millis(5));
                            }
                            FrameTakeResult::NeedReopen => panic!("unexpected NeedReopen on unrecycled frame {i}"),
                        }
                    }
                    assert!(got.is_some(), "expected unrecycled frame {i} without deadlock");
                }
                assert_eq!(
                    dec2.child_id(),
                    initial_pid2,
                    "ffmpeg must not respawn across 8 unrecycled frames"
                );

                // Frame-exact pacing: when the decoder ring is ahead of target_idx (e.g. re-requesting
                // frame 4 after frame 5 is already decoded), take_frame_buf MUST return NotReady
                // rather than racing ahead of wall-clock time.
                std::thread::sleep(std::time::Duration::from_millis(20));
                assert!(
                    matches!(dec2.take_frame_buf(4, false), FrameTakeResult::NotReady),
                    "must not pop frame ahead of target_idx"
                );
                assert!(
                    !dec2.has_ready_frame(4),
                    "has_ready_frame must return false when front frame is ahead of target_idx"
                );
                assert!(
                    matches!(dec2.take_frame_buf(100, false), FrameTakeResult::NeedReopen),
                    "large jump in target_idx must trigger NeedReopen"
                );
                assert!(
                    matches!(dec2.take_frame_buf(100, true), FrameTakeResult::NeedReopen),
                    "explicit_seek=true must return NeedReopen on out-of-window target_idx"
                );

                // Opening past loop_max_forward(6)==3 starts in exact-seek mode (`-ss`)
                // so mid-clip playback starts at the requested timestamp without fast-forwarding.
                let mut dec3 = StreamingVideoDecoder::open(
                    tmp.to_str().unwrap(),
                    0.166,
                    5,
                    32,
                    24,
                    Some((32, 24)),
                    Some(6),
                    Some("h264"),
                    30.0,
                    false,
                    false,
                )
                .expect("open StreamingVideoDecoder mid-clip at frame 5");
                assert!(!dec3.is_looping(), "mid-clip open past max_forward must use exact -ss seek");
                let mut got_late = false;
                for _ in 0..100 {
                    match dec3.take_frame_buf(5, false) {
                        FrameTakeResult::Frame(_) => {
                            got_late = true;
                            break;
                        }
                        FrameTakeResult::NotReady => {
                            std::thread::sleep(std::time::Duration::from_millis(5));
                        }
                        FrameTakeResult::NeedReopen => {
                            panic!("unexpected NeedReopen on mid-clip exact open");
                        }
                    }
                }
                assert!(got_late, "expected frame on mid-clip exact open");
                assert!(
                    matches!(dec3.take_frame_buf(100, false), FrameTakeResult::NeedReopen),
                    "exact-seek decoder must return NeedReopen on out-of-window target_idx"
                );
            }
        }
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn streaming_video_decoder_nv12_and_cpu_bgra_fallback() {
        let tmp = std::env::temp_dir().join(format!("macrun_nv12_test_{}.mp4", std::process::id()));
        let status = std::process::Command::new("ffmpeg")
            .args([
                "-y", "-v", "error",
                "-f", "lavfi", "-i", "testsrc=s=64x64:r=30:d=0.2",
                "-pix_fmt", "yuv420p",
                tmp.to_str().unwrap(),
            ])
            .status();
        if let Ok(st) = status {
            if st.success() {
                let mut dec = StreamingVideoDecoder::open(
                    tmp.to_str().unwrap(),
                    0.0,
                    0,
                    64,
                    64,
                    Some((64, 64)),
                    Some(6),
                    Some("h264"),
                    30.0,
                    false,
                    false,
                )
                .expect("open NV12 StreamingVideoDecoder");
                assert!(dec.is_nv12(), "64x64 decoder should select NV12");
                let mut nv12_frame = None;
                for _ in 0..100 {
                    match dec.take_frame_buf(0, false) {
                        FrameTakeResult::Frame(f) => {
                            nv12_frame = Some(f);
                            break;
                        }
                        FrameTakeResult::NotReady => {
                            std::thread::sleep(std::time::Duration::from_millis(5));
                        }
                        FrameTakeResult::NeedReopen => panic!("unexpected NeedReopen in NV12 test"),
                    }
                }
                let nv12 = nv12_frame.expect("expected decoded NV12 frame");
                assert_eq!(nv12.len(), 64 * 64 * 3 / 2);

                let pb = crate::media::cv_pixel_buffer_create_from_nv12_vec(64, 64, nv12);
                assert!(!pb.is_null(), "expected NV12-backed CVPixelBuffer");
                let base = crate::media::cv_pixel_buffer_get_base_address(pb);
                assert!(!base.is_null(), "CPU base address should lazily convert NV12->BGRA");
                assert_eq!(crate::media::cv_pixel_buffer_get_data_size(pb), 64 * 64 * 4);
                let alpha = unsafe { *(base as *const u8).add(3) };
                assert_eq!(alpha, 255, "converted BGRA pixel should be opaque");
                crate::media::cv_pixel_buffer_release(pb);
            }
        }
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn probe_media_streams_prefers_avg_fps_and_parses_nb_frames() {
        let tmp = std::env::temp_dir().join(format!("macrun_probe_av_{}.mp4", std::process::id()));
        let status = std::process::Command::new("ffmpeg")
            .args([
                "-y", "-v", "error",
                "-f", "lavfi", "-i", "testsrc=s=64x64:r=24:d=0.5",
                "-f", "lavfi", "-i", "sine=frequency=440:duration=0.8",
                "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p",
                "-c:a", "aac",
                tmp.to_str().unwrap(),
            ])
            .status();
        if let Ok(st) = status {
            if st.success() {
                let detail = probe_media_streams(tmp.to_str().unwrap()).expect("probe audio+video mp4");
                let v = detail
                    .streams
                    .iter()
                    .find(|s| s.codec_type == "video")
                    .expect("video stream");
                assert!((v.fps - 24.0).abs() < 0.1, "expected fps ~24, got {}", v.fps);
                assert_eq!(v.nb_frames, Some(12), "expected exact 12 video frames despite longer audio");
                assert!(!v.is_vfr, "constant 24fps stream should not be flagged VFR");
                assert!(detail.duration_secs >= 0.7, "container duration reflects longer audio");
            }
        }
        let _ = std::fs::remove_file(&tmp);
    }

    #[test]
    fn iokit_display_info_and_gpu_model_properties() {
        let port = darwin_gui::coregraphics::cg_display_io_service_port(1);
        assert_ne!(port, 0);
        assert_eq!(port & 0xFFFF_0000, darwin_gui::coregraphics::CG_DISPLAY_IO_SERVICE_BASE);

        let dict = darwin_io_display_create_info_dictionary(port, 0);
        assert!(!dict.is_null());
        let k_prod = crate::cf::create_cf_string_from_str("DisplayProductName");
        let names = crate::cf::cf_dictionary_get_value(dict, k_prod as *const c_void);
        assert!(!names.is_null());
        let k_en = crate::cf::create_cf_string_from_str("en_US");
        let v_name = crate::cf::cf_dictionary_get_value(names, k_en as *const c_void);
        let mon = crate::cf::read_cf_string(v_name).unwrap_or_default();
        assert!(!mon.is_empty(), "DisplayProductName en_US should be non-empty");

        let k_model = crate::cf::create_cf_string_from_str("model");
        let model_data = darwin_io_registry_entry_search_cf_property(
            port,
            c"IOService".as_ptr(),
            k_model as *const c_void,
            core::ptr::null(),
            3,
        );
        assert!(!model_data.is_null());
        let len = crate::cf::cf_data_get_length(model_data);
        let ptr = crate::cf::cf_data_get_byte_ptr(model_data);
        assert!(len > 0 && !ptr.is_null());
        let model_str = std::str::from_utf8(unsafe { core::slice::from_raw_parts(ptr, len as usize) })
            .expect("UTF-8 GPU model name");
        assert!(!model_str.is_empty());
    }
}
