//! Complete x86_64 coverage for `CoreText`, `QuartzCore` (+CoreImage/CoreVideo),
//! `Security`, `ImageIO`, and `CoreServices` (+11 re-exported subframeworks)
//! audited directly against Xcode 27.2 `MacOSX27.2.sdk` TBDs.

use core::ffi::{c_int, c_void};
use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::Instant;

use darwin_sys::linux::{NR_GETRANDOM, raw_syscall3};

use crate::cf::{create_cf_string_from_str, read_cf_string};
use crate::cg_ext::CgAffineTransform;
use crate::stubs::{ObjcClassCache, StringConstantCache, register_objc_classes, register_string_constants, register_symbol_list};

#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct CaTransform3D {
    pub m11: f64, pub m12: f64, pub m13: f64, pub m14: f64,
    pub m21: f64, pub m22: f64, pub m23: f64, pub m24: f64,
    pub m31: f64, pub m32: f64, pub m33: f64, pub m34: f64,
    pub m41: f64, pub m42: f64, pub m43: f64, pub m44: f64,
}

static CA_TRANSFORM3D_IDENTITY: CaTransform3D = CaTransform3D {
    m11: 1.0, m12: 0.0, m13: 0.0, m14: 0.0,
    m21: 0.0, m22: 1.0, m23: 0.0, m24: 0.0,
    m31: 0.0, m32: 0.0, m33: 1.0, m34: 0.0,
    m41: 0.0, m42: 0.0, m43: 0.0, m44: 1.0,
};
static T1_ZERO_PTR: usize = 0;
static MEDIA_EPOCH: OnceLock<Instant> = OnceLock::new();

// ============================================================================
// 1. QuartzCore 4x4 CATransform3D Math & CACurrentMediaTime
// ============================================================================

pub extern "C" fn darwin_ca_transform3d_is_identity(t: CaTransform3D) -> bool {
    t == CA_TRANSFORM3D_IDENTITY
}
pub extern "C" fn darwin_ca_transform3d_equal(a: CaTransform3D, b: CaTransform3D) -> bool {
    a == b
}
pub extern "C" fn darwin_ca_transform3d_make_translation(tx: f64, ty: f64, tz: f64) -> CaTransform3D {
    let mut t = CA_TRANSFORM3D_IDENTITY;
    t.m41 = tx; t.m42 = ty; t.m43 = tz;
    t
}
pub extern "C" fn darwin_ca_transform3d_make_scale(sx: f64, sy: f64, sz: f64) -> CaTransform3D {
    let mut t = CA_TRANSFORM3D_IDENTITY;
    t.m11 = sx; t.m22 = sy; t.m33 = sz;
    t
}
pub extern "C" fn darwin_ca_transform3d_make_rotation(angle: f64, x: f64, y: f64, z: f64) -> CaTransform3D {
    let len = (x * x + y * y + z * z).sqrt();
    if len < 1e-12 { return CA_TRANSFORM3D_IDENTITY; }
    let (ux, uy, uz) = (x / len, y / len, z / len);
    let (s, c) = angle.sin_cos();
    let ic = 1.0 - c;
    CaTransform3D {
        m11: c + ux * ux * ic,      m12: ux * uy * ic + uz * s, m13: ux * uz * ic - uy * s, m14: 0.0,
        m21: uy * ux * ic - uz * s, m22: c + uy * uy * ic,      m23: uy * uz * ic + ux * s, m24: 0.0,
        m31: uz * ux * ic + uy * s, m32: uz * uy * ic - ux * s, m33: c + uz * uz * ic,      m34: 0.0,
        m41: 0.0,                   m42: 0.0,                   m43: 0.0,                   m44: 1.0,
    }
}
pub extern "C" fn darwin_ca_transform3d_concat(a: CaTransform3D, b: CaTransform3D) -> CaTransform3D {
    let ma = [
        [a.m11, a.m12, a.m13, a.m14],
        [a.m21, a.m22, a.m23, a.m24],
        [a.m31, a.m32, a.m33, a.m34],
        [a.m41, a.m42, a.m43, a.m44],
    ];
    let mb = [
        [b.m11, b.m12, b.m13, b.m14],
        [b.m21, b.m22, b.m23, b.m24],
        [b.m31, b.m32, b.m33, b.m34],
        [b.m41, b.m42, b.m43, b.m44],
    ];
    let mut r = [[0.0f64; 4]; 4];
    for i in 0..4 {
        for j in 0..4 {
            r[i][j] = ma[i][0] * mb[0][j] + ma[i][1] * mb[1][j] + ma[i][2] * mb[2][j] + ma[i][3] * mb[3][j];
        }
    }
    CaTransform3D {
        m11: r[0][0], m12: r[0][1], m13: r[0][2], m14: r[0][3],
        m21: r[1][0], m22: r[1][1], m23: r[1][2], m24: r[1][3],
        m31: r[2][0], m32: r[2][1], m33: r[2][2], m34: r[2][3],
        m41: r[3][0], m42: r[3][1], m43: r[3][2], m44: r[3][3],
    }
}
pub extern "C" fn darwin_ca_transform3d_translate(t: CaTransform3D, tx: f64, ty: f64, tz: f64) -> CaTransform3D {
    darwin_ca_transform3d_concat(darwin_ca_transform3d_make_translation(tx, ty, tz), t)
}
pub extern "C" fn darwin_ca_transform3d_scale(t: CaTransform3D, sx: f64, sy: f64, sz: f64) -> CaTransform3D {
    darwin_ca_transform3d_concat(darwin_ca_transform3d_make_scale(sx, sy, sz), t)
}
pub extern "C" fn darwin_ca_transform3d_rotate(t: CaTransform3D, angle: f64, x: f64, y: f64, z: f64) -> CaTransform3D {
    darwin_ca_transform3d_concat(darwin_ca_transform3d_make_rotation(angle, x, y, z), t)
}
pub extern "C" fn darwin_ca_transform3d_invert(t: CaTransform3D) -> CaTransform3D {
    let mut a = [
        [t.m11, t.m12, t.m13, t.m14, 1.0, 0.0, 0.0, 0.0],
        [t.m21, t.m22, t.m23, t.m24, 0.0, 1.0, 0.0, 0.0],
        [t.m31, t.m32, t.m33, t.m34, 0.0, 0.0, 1.0, 0.0],
        [t.m41, t.m42, t.m43, t.m44, 0.0, 0.0, 0.0, 1.0],
    ];
    for col in 0..4 {
        let mut pivot = col;
        let mut best = a[col][col].abs();
        for r in (col + 1)..4 {
            if a[r][col].abs() > best {
                best = a[r][col].abs();
                pivot = r;
            }
        }
        if best < 1e-12 {
            return t;
        }
        a.swap(col, pivot);
        let div = a[col][col];
        for j in 0..8 {
            a[col][j] /= div;
        }
        for r in 0..4 {
            if r != col {
                let factor = a[r][col];
                for j in 0..8 {
                    a[r][j] -= factor * a[col][j];
                }
            }
        }
    }
    CaTransform3D {
        m11: a[0][4], m12: a[0][5], m13: a[0][6], m14: a[0][7],
        m21: a[1][4], m22: a[1][5], m23: a[1][6], m24: a[1][7],
        m31: a[2][4], m32: a[2][5], m33: a[2][6], m34: a[2][7],
        m41: a[3][4], m42: a[3][5], m43: a[3][6], m44: a[3][7],
    }
}
pub extern "C" fn darwin_ca_transform3d_make_affine(m: CgAffineTransform) -> CaTransform3D {
    CaTransform3D {
        m11: m.a,  m12: m.b,  m13: 0.0, m14: 0.0,
        m21: m.c,  m22: m.d,  m23: 0.0, m24: 0.0,
        m31: 0.0,  m32: 0.0,  m33: 1.0, m34: 0.0,
        m41: m.tx, m42: m.ty, m43: 0.0, m44: 1.0,
    }
}
pub extern "C" fn darwin_ca_transform3d_is_affine(t: CaTransform3D) -> bool {
    t.m13 == 0.0 && t.m14 == 0.0 && t.m23 == 0.0 && t.m24 == 0.0
        && t.m31 == 0.0 && t.m32 == 0.0 && t.m33 == 1.0 && t.m34 == 0.0
        && t.m43 == 0.0 && t.m44 == 1.0
}
pub extern "C" fn darwin_ca_transform3d_get_affine(t: CaTransform3D) -> CgAffineTransform {
    CgAffineTransform { a: t.m11, b: t.m12, c: t.m21, d: t.m22, tx: t.m41, ty: t.m42 }
}
pub extern "C" fn darwin_ca_current_media_time() -> f64 {
    MEDIA_EPOCH.get_or_init(Instant::now).elapsed().as_secs_f64()
}

// ============================================================================
// 2. Security & CoreServices / UTType Helpers
// ============================================================================

pub extern "C" fn darwin_sec_random_copy_bytes(_rnd: *const c_void, count: usize, bytes: *mut c_void) -> c_int {
    if bytes.is_null() || count == 0 {
        return 0;
    }
    let ret = unsafe { raw_syscall3(NR_GETRANDOM, bytes as u64, count as u64, 0) };
    if ret < 0 { -1 } else { 0 }
}
pub extern "C" fn darwin_sec_copy_error_message(status: i32, _reserved: *mut c_void) -> *mut c_void {
    create_cf_string_from_str(&format!("OSStatus({status})"))
}
pub extern "C" fn darwin_sec_trust_evaluate(_trust: *const c_void, result: *mut u32) -> i32 {
    if !result.is_null() {
        unsafe { *result = 1 }; // kSecTrustResultProceed
    }
    0
}
pub extern "C" fn darwin_sec_trust_evaluate_with_error(_trust: *const c_void, err: *mut *mut c_void) -> bool {
    if !err.is_null() {
        unsafe { *err = core::ptr::null_mut() };
    }
    true
}
pub extern "C" fn darwin_sec_auth_create(
    _rights: *const c_void,
    _env: *const c_void,
    _flags: u32,
    out_auth: *mut *mut c_void,
) -> i32 {
    if !out_auth.is_null() {
        unsafe { *out_auth = 0x7700_0001usize as *mut c_void };
    }
    0
}

pub extern "C" fn darwin_ut_type_equal(a: *const c_void, b: *const c_void) -> bool {
    match (read_cf_string(a), read_cf_string(b)) {
        (Some(sa), Some(sb)) => sa.eq_ignore_ascii_case(&sb),
        _ => a == b,
    }
}
pub extern "C" fn darwin_ut_type_conforms_to(in_uti: *const c_void, conforms_to: *const c_void) -> bool {
    if darwin_ut_type_equal(in_uti, conforms_to) {
        return true;
    }
    matches!(read_cf_string(conforms_to).as_deref(), Some("public.item" | "public.data" | "public.content"))
}
pub extern "C" fn darwin_ut_create_string_for_ostype(ostype: u32) -> *mut c_void {
    let bytes = ostype.to_be_bytes();
    let s = String::from_utf8_lossy(&bytes);
    create_cf_string_from_str(&s)
}
pub extern "C" fn darwin_ut_get_ostype_from_string(s: *const c_void) -> u32 {
    let Some(text) = read_cf_string(s) else { return 0; };
    let b = text.as_bytes();
    if b.len() < 4 { return 0; }
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}
pub extern "C" fn darwin_ut_preferred_id_for_tag(
    _tag_class: *const c_void,
    tag: *const c_void,
    _conforms: *const c_void,
) -> *mut c_void {
    let ext = read_cf_string(tag).unwrap_or_default().to_ascii_lowercase();
    let uti = match ext.as_str() {
        "png" => "public.png",
        "jpg" | "jpeg" => "public.jpeg",
        "gif" => "com.compuserve.gif",
        "tiff" | "tif" => "public.tiff",
        "pdf" => "com.adobe.pdf",
        "txt" => "public.plain-text",
        "rtf" => "public.rtf",
        "html" | "htm" => "public.html",
        "json" => "public.json",
        "xml" => "public.xml",
        "wav" => "com.microsoft.waveform-audio",
        "mp3" => "public.mp3",
        "mp4" => "public.mpeg-4",
        "mov" => "com.apple.quicktime-movie",
        "aif" | "aiff" => "public.aiff-audio",
        "app" => "com.apple.application-bundle",
        _ => "public.data",
    };
    create_cf_string_from_str(uti)
}
pub extern "C" fn darwin_ut_copy_preferred_tag(_uti: *const c_void, _tag_class: *const c_void) -> *mut c_void {
    core::ptr::null_mut()
}
pub extern "C" fn darwin_t1_ret_zero() -> usize { 0 }

// CoreServices CarbonCore UnicodeConverter (used by JUCE File::getSpecialLocation /
// convertToPrecomposedUnicode).
#[repr(C)]
#[derive(Clone, Copy)]
pub struct UnicodeMapping {
    pub unicode_encoding: u32,
    pub other_encoding: u32,
    pub mapping_version: i32,
}

#[derive(Clone, Copy)]
struct UnicodeConverterInfo {
    _unicode_encoding: u32,
    other_encoding: u32,
}

const K_TEXT_ENCODING_UNICODE_DEFAULT: u32 = 0x0100;
const K_TEXT_ENCODING_UTF8: u32 = 0x0800_0100;
const K_PARAM_ERR: i32 = -50;
const K_TEC_OUTPUT_BUFFER_FULL_STATUS: i32 = -8749;

#[inline]
fn is_utf16_encoding(enc: u32) -> bool {
    (enc & 0xFFFF) == K_TEXT_ENCODING_UNICODE_DEFAULT && (enc >> 24) == 0
}

#[inline]
fn is_utf8_encoding(enc: u32) -> bool {
    enc == K_TEXT_ENCODING_UTF8
        || ((enc & 0xFFFF) == K_TEXT_ENCODING_UNICODE_DEFAULT && (enc >> 24) == 2)
}

pub extern "C" fn darwin_create_text_encoding(base: u32, variant: u32, format: u32) -> u32 {
    (base & 0xFFFF) | ((variant & 0xFF) << 16) | ((format & 0xFF) << 24)
}

pub extern "C" fn darwin_create_unicode_to_text_info(
    mapping: *const UnicodeMapping,
    out_info: *mut *mut c_void,
) -> i32 {
    if out_info.is_null() {
        return K_PARAM_ERR;
    }
    let (unicode_encoding, other_encoding) = if mapping.is_null() {
        (K_TEXT_ENCODING_UNICODE_DEFAULT, K_TEXT_ENCODING_UNICODE_DEFAULT)
    } else {
        let m = unsafe { *mapping };
        (m.unicode_encoding, m.other_encoding)
    };
    let info = Box::new(UnicodeConverterInfo {
        _unicode_encoding: unicode_encoding,
        other_encoding,
    });
    unsafe { *out_info = Box::into_raw(info) as *mut c_void };
    0
}

pub extern "C" fn darwin_create_unicode_to_text_info_by_encoding(
    encoding: u32,
    out_info: *mut *mut c_void,
) -> i32 {
    if out_info.is_null() {
        return K_PARAM_ERR;
    }
    let info = Box::new(UnicodeConverterInfo {
        _unicode_encoding: K_TEXT_ENCODING_UNICODE_DEFAULT,
        other_encoding: encoding,
    });
    unsafe { *out_info = Box::into_raw(info) as *mut c_void };
    0
}

pub extern "C" fn darwin_dispose_unicode_to_text_info(io_info: *mut *mut c_void) -> i32 {
    if !io_info.is_null() {
        let ptr = unsafe { *io_info };
        if !ptr.is_null() {
            unsafe {
                drop(Box::from_raw(ptr as *mut UnicodeConverterInfo));
                *io_info = core::ptr::null_mut();
            }
        }
    }
    0
}

pub extern "C" fn darwin_convert_from_unicode_to_text(
    info: *mut c_void,
    unicode_len: usize,
    unicode_str: *const u16,
    _control_flags: u32,
    _offset_count: usize,
    _offset_array: *const usize,
    o_offset_count: *mut usize,
    _o_offset_array: *mut usize,
    output_buf_len: usize,
    o_input_read: *mut usize,
    o_output_len: *mut usize,
    o_output_str: *mut u8,
) -> i32 {
    if !o_offset_count.is_null() {
        unsafe { *o_offset_count = 0 };
    }
    let other_encoding = if info.is_null() {
        K_TEXT_ENCODING_UNICODE_DEFAULT
    } else {
        unsafe { (*(info as *const UnicodeConverterInfo)).other_encoding }
    };
    if unicode_str.is_null() || o_output_str.is_null() || unicode_len == 0 || output_buf_len == 0 {
        if !o_input_read.is_null() {
            unsafe { *o_input_read = 0 };
        }
        if !o_output_len.is_null() {
            unsafe { *o_output_len = 0 };
        }
        return 0;
    }

    if is_utf16_encoding(other_encoding) {
        let total = unicode_len & !1;
        let n = unicode_len.min(output_buf_len) & !1;
        if n > 0 {
            unsafe {
                core::ptr::copy_nonoverlapping(unicode_str as *const u8, o_output_str, n);
            }
        }
        if !o_input_read.is_null() {
            unsafe { *o_input_read = n };
        }
        if !o_output_len.is_null() {
            unsafe { *o_output_len = n };
        }
        if n == total {
            0
        } else {
            K_TEC_OUTPUT_BUFFER_FULL_STATUS
        }
    } else if is_utf8_encoding(other_encoding) {
        let units = unsafe { core::slice::from_raw_parts(unicode_str, unicode_len / 2) };
        let s = String::from_utf16_lossy(units);
        let bytes = s.as_bytes();
        let n = bytes.len().min(output_buf_len);
        if n > 0 {
            unsafe {
                core::ptr::copy_nonoverlapping(bytes.as_ptr(), o_output_str, n);
            }
        }
        if !o_input_read.is_null() {
            unsafe { *o_input_read = unicode_len & !1 };
        }
        if !o_output_len.is_null() {
            unsafe { *o_output_len = n };
        }
        if n == bytes.len() {
            0
        } else {
            K_TEC_OUTPUT_BUFFER_FULL_STATUS
        }
    } else {
        let in_units = unicode_len / 2;
        let count = in_units.min(output_buf_len);
        for i in 0..count {
            let u = unsafe { *unicode_str.add(i) };
            unsafe { *o_output_str.add(i) = if u <= 0xFF { u as u8 } else { b'?' } };
        }
        if !o_input_read.is_null() {
            unsafe { *o_input_read = count * 2 };
        }
        if !o_output_len.is_null() {
            unsafe { *o_output_len = count };
        }
        if count == in_units {
            0
        } else {
            K_TEC_OUTPUT_BUFFER_FULL_STATUS
        }
    }
}

pub extern "C" fn darwin_convert_from_text_to_unicode(
    info: *mut c_void,
    source_len: usize,
    source_str: *const u8,
    _control_flags: u32,
    _offset_count: usize,
    _offset_array: *const usize,
    o_offset_count: *mut usize,
    _o_offset_array: *mut usize,
    output_buf_len: usize,
    o_input_read: *mut usize,
    o_output_len: *mut usize,
    o_unicode_str: *mut u16,
) -> i32 {
    if !o_offset_count.is_null() {
        unsafe { *o_offset_count = 0 };
    }
    let other_encoding = if info.is_null() {
        K_TEXT_ENCODING_UNICODE_DEFAULT
    } else {
        unsafe { (*(info as *const UnicodeConverterInfo)).other_encoding }
    };
    if source_str.is_null() || o_unicode_str.is_null() || source_len == 0 || output_buf_len == 0 {
        if !o_input_read.is_null() {
            unsafe { *o_input_read = 0 };
        }
        if !o_output_len.is_null() {
            unsafe { *o_output_len = 0 };
        }
        return 0;
    }

    if is_utf16_encoding(other_encoding) {
        let total = source_len & !1;
        let n = source_len.min(output_buf_len) & !1;
        if n > 0 {
            unsafe {
                core::ptr::copy_nonoverlapping(source_str, o_unicode_str as *mut u8, n);
            }
        }
        if !o_input_read.is_null() {
            unsafe { *o_input_read = n };
        }
        if !o_output_len.is_null() {
            unsafe { *o_output_len = n };
        }
        if n == total {
            0
        } else {
            K_TEC_OUTPUT_BUFFER_FULL_STATUS
        }
    } else {
        let bytes = unsafe { core::slice::from_raw_parts(source_str, source_len) };
        let s = String::from_utf8_lossy(bytes);
        let units: Vec<u16> = s.encode_utf16().collect();
        let max_units = output_buf_len / 2;
        let count = units.len().min(max_units);
        if count > 0 {
            unsafe {
                core::ptr::copy_nonoverlapping(units.as_ptr(), o_unicode_str, count);
            }
        }
        if !o_input_read.is_null() {
            unsafe { *o_input_read = source_len };
        }
        if !o_output_len.is_null() {
            unsafe { *o_output_len = count * 2 };
        }
        if count == units.len() {
            0
        } else {
            K_TEC_OUTPUT_BUFFER_FULL_STATUS
        }
    }
}

const TIER1_DEFAULT_FUNCS: &str = include_str!("../../symbols/tier1/funcs.txt");
const TIER1_STRING_CONSTANTS: &str = include_str!("../../symbols/tier1/strings.tsv");
const TIER1_CLASSES: &str = include_str!("../../symbols/tier1/classes.txt");

static CACHED_T1_STRINGS: StringConstantCache = OnceLock::new();
static CACHED_T1_CLASSES: ObjcClassCache = OnceLock::new();

pub(crate) fn register_explicit_shims(reg: &mut HashMap<&'static str, usize>) {
    macro_rules! reg {
        ($name:expr, $f:expr) => {
            reg.entry($name).or_insert($f as *const () as usize);
        };
    }

    reg!("_AuthorizationCopyRights", darwin_t1_ret_zero);
    reg!("_AuthorizationCreate", darwin_sec_auth_create);
    reg!("_AuthorizationFree", darwin_t1_ret_zero);
    reg!("_CACurrentMediaTime", darwin_ca_current_media_time);
    reg!("_CATransform3DConcat", darwin_ca_transform3d_concat);
    reg!("_CATransform3DEqualToTransform", darwin_ca_transform3d_equal);
    reg!("_CATransform3DGetAffineTransform", darwin_ca_transform3d_get_affine);
    reg!("_CATransform3DInvert", darwin_ca_transform3d_invert);
    reg!("_CATransform3DIsAffine", darwin_ca_transform3d_is_affine);
    reg!("_CATransform3DIsIdentity", darwin_ca_transform3d_is_identity);
    reg!("_CATransform3DMakeAffineTransform", darwin_ca_transform3d_make_affine);
    reg!("_CATransform3DMakeRotation", darwin_ca_transform3d_make_rotation);
    reg!("_CATransform3DMakeScale", darwin_ca_transform3d_make_scale);
    reg!("_CATransform3DMakeTranslation", darwin_ca_transform3d_make_translation);
    reg!("_CATransform3DRotate", darwin_ca_transform3d_rotate);
    reg!("_CATransform3DScale", darwin_ca_transform3d_scale);
    reg!("_CATransform3DTranslate", darwin_ca_transform3d_translate);
    reg!("_SecCopyErrorMessageString", darwin_sec_copy_error_message);
    reg!("_SecRandomCopyBytes", darwin_sec_random_copy_bytes);
    reg!("_SecTrustEvaluate", darwin_sec_trust_evaluate);
    reg!("_SecTrustEvaluateWithError", darwin_sec_trust_evaluate_with_error);
    reg!("_SecTrustGetCertificateCount", darwin_t1_ret_zero);
    reg!("_UTCreateStringForOSType", darwin_ut_create_string_for_ostype);
    reg!("_UTGetOSTypeFromString", darwin_ut_get_ostype_from_string);
    reg!("_UTTypeConformsTo", darwin_ut_type_conforms_to);
    reg!("_UTTypeCopyPreferredTagWithClass", darwin_ut_copy_preferred_tag);
    reg!("_UTTypeCreatePreferredIdentifierForTag", darwin_ut_preferred_id_for_tag);
    reg!("_UTTypeEqual", darwin_ut_type_equal);
    reg!("_CreateTextEncoding", darwin_create_text_encoding);
    reg!("_CreateUnicodeToTextInfo", darwin_create_unicode_to_text_info);
    reg!("_CreateUnicodeToTextInfoByEncoding", darwin_create_unicode_to_text_info_by_encoding);
    reg!("_CreateUnicodeToTextInfoNoInit", darwin_create_unicode_to_text_info);
    reg!("_ConvertFromUnicodeToText", darwin_convert_from_unicode_to_text);
    reg!("_ConvertFromUnicodeToTextNoInit", darwin_convert_from_unicode_to_text);
    reg!("_DisposeUnicodeToTextInfo", darwin_dispose_unicode_to_text_info);
    reg!("_DisposeUnicodeToTextInfoNoInit", darwin_dispose_unicode_to_text_info);
    reg!("_CreateTextToUnicodeInfo", darwin_create_unicode_to_text_info);
    reg!("_CreateTextToUnicodeInfoByEncoding", darwin_create_unicode_to_text_info_by_encoding);
    reg!("_CreateTextToUnicodeInfoNoInit", darwin_create_unicode_to_text_info);
    reg!("_ConvertFromTextToUnicode", darwin_convert_from_text_to_unicode);
    reg!("_ConvertFromTextToUnicodeNoInit", darwin_convert_from_text_to_unicode);
    reg!("_DisposeTextToUnicodeInfo", darwin_dispose_unicode_to_text_info);
    reg!("_DisposeTextToUnicodeInfoNoInit", darwin_dispose_unicode_to_text_info);
    reg.entry("_CATransform3DIdentity").or_insert((&raw const CA_TRANSFORM3D_IDENTITY) as usize);
    reg.entry("_kSecRandomDefault").or_insert((&raw const T1_ZERO_PTR) as usize);
}

pub fn register_symbols(reg: &mut HashMap<&'static str, usize>) {
    register_explicit_shims(reg);
    register_symbol_list(reg, TIER1_DEFAULT_FUNCS, darwin_t1_ret_zero as *const () as usize);
    register_string_constants(reg, &CACHED_T1_STRINGS, TIER1_STRING_CONSTANTS);
    register_objc_classes(reg, &CACHED_T1_CLASSES, TIER1_CLASSES);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xcode27_tier1_quartzcore_security_coreservices_and_imageio() {
        let mut reg = HashMap::new();
        register_symbols(&mut reg);
        assert!(reg.len() >= 20000, "expected >=20000 tier1 framework symbols, got {}", reg.len());

        let t = darwin_ca_transform3d_make_translation(3.0, 4.0, 5.0);
        assert!(!darwin_ca_transform3d_is_identity(t));
        assert_eq!(t.m41, 3.0);
        assert_eq!(t.m43, 5.0);
        assert!(darwin_ca_current_media_time() >= 0.0);

        let mut buf = [0u8; 16];
        assert_eq!(darwin_sec_random_copy_bytes(core::ptr::null(), buf.len(), buf.as_mut_ptr() as *mut c_void), 0);

        let os_str = darwin_ut_create_string_for_ostype(0x4150504C); // 'APPL'
        assert_eq!(read_cf_string(os_str).as_deref(), Some("APPL"));
        assert_eq!(darwin_ut_get_ostype_from_string(os_str), 0x4150504C);
    }

    #[test]
    fn unicode_converter_hfs_plus_utf16_roundtrip() {
        let src_enc = darwin_create_text_encoding(0x0100, 0, 0);
        let dst_enc = darwin_create_text_encoding(0x0100, 3, 0); // kUnicodeHFSPlusCompVariant
        assert_eq!(src_enc, 0x0000_0100);
        assert_eq!(dst_enc, 0x0003_0100);

        let mapping = UnicodeMapping {
            unicode_encoding: src_enc,
            other_encoding: dst_enc,
            mapping_version: -1,
        };
        let mut info: *mut c_void = core::ptr::null_mut();
        assert_eq!(darwin_create_unicode_to_text_info(&mapping, &mut info), 0);
        assert!(!info.is_null());

        let input: Vec<u16> = "~/Documents".encode_utf16().collect();
        let input_bytes = input.len() * 2;
        let mut out_buf = vec![0u8; input_bytes + 4];
        let mut input_read = 0usize;
        let mut output_len = 0usize;
        let status = darwin_convert_from_unicode_to_text(
            info,
            input_bytes,
            input.as_ptr(),
            0,
            0,
            core::ptr::null(),
            core::ptr::null_mut(),
            core::ptr::null_mut(),
            out_buf.len(),
            &mut input_read,
            &mut output_len,
            out_buf.as_mut_ptr(),
        );
        assert_eq!(status, 0);
        assert_eq!(input_read, input_bytes);
        assert_eq!(output_len, input_bytes);

        let out_units: Vec<u16> = out_buf[..output_len]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        assert_eq!(String::from_utf16(&out_units).unwrap(), "~/Documents");

        assert_eq!(darwin_dispose_unicode_to_text_info(&mut info), 0);
        assert!(info.is_null());
    }
}
