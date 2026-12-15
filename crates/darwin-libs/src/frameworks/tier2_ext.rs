//! Complete x86_64 coverage for Media, Audio, GPU, Networking & Hardware frameworks:
//! `AVFoundation`, `CoreAudio`, `AudioToolbox`, `CoreMIDI`, `CoreMedia`, `VideoToolbox`,
//! `Metal`, `MetalKit`, `IOKit`, `IOSurface`, `SystemConfiguration`, `CFNetwork`,
//! `DiskArbitration`, `UniformTypeIdentifiers`, `Accelerate`, `GLKit`, `OSLog`, `ServiceManagement`
//! audited directly against Xcode 27.2 `MacOSX27.2.sdk` TBDs.

use core::ffi::c_void;
use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::Instant;

use crate::cf::create_cf_string_from_str;
use crate::stubs::{ObjcClassCache, StringConstantCache, register_objc_classes, register_string_constants, register_symbol_list};
use crate::objc_extra::UTTYPE_APPLICATION_CELL;

#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct CmTime {
    pub value: i64,
    pub timescale: i32,
    pub flags: u32,
    pub epoch: i64,
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct GlkQuaternion {
    pub q: [f32; 4],
}

#[repr(C)]
#[derive(Copy, Clone, Debug)]
pub struct GlkMatrix4 {
    pub m: [f32; 16],
}

static GLK_MAT4_IDENTITY: GlkMatrix4 = GlkMatrix4 {
    m: [
        1.0, 0.0, 0.0, 0.0,
        0.0, 1.0, 0.0, 0.0,
        0.0, 0.0, 1.0, 0.0,
        0.0, 0.0, 0.0, 1.0,
    ],
};
static GLK_MAT3_IDENTITY: [f32; 9] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0];
static GLK_QUAT_IDENTITY: GlkQuaternion = GlkQuaternion { q: [0.0, 0.0, 0.0, 1.0] };
static CM_TIME_ZERO: CmTime = CmTime { value: 0, timescale: 1, flags: 1, epoch: 0 };
static CM_TIME_INVALID: CmTime = CmTime { value: 0, timescale: 0, flags: 0, epoch: 0 };
static CM_TIME_POS_INF: CmTime = CmTime { value: 0, timescale: 0, flags: 5, epoch: 0 };
static CM_TIME_NEG_INF: CmTime = CmTime { value: 0, timescale: 0, flags: 9, epoch: 0 };
static CM_TIME_INDEFINITE: CmTime = CmTime { value: 0, timescale: 0, flags: 17, epoch: 0 };
static HOST_TIME_EPOCH: OnceLock<Instant> = OnceLock::new();

// ============================================================================
// 1. CoreAudio / CoreVideo / CoreMedia / GLKit / IOKit / SystemConfiguration
// ============================================================================

pub extern "C" fn darwin_t2_identity_u64(v: u64) -> u64 { v }
pub extern "C" fn darwin_t2_identity_ptr(p: *mut c_void) -> *mut c_void { p }
pub extern "C" fn darwin_t2_noop1(_p: *mut c_void) {}
pub extern "C" fn darwin_t2_ret_zero() -> usize { 0 }
pub extern "C" fn darwin_t2_u32_eq(a: u32, b: u32) -> u32 { if a == b { 1 } else { 0 } }
pub extern "C" fn darwin_t2_host_time_ns() -> u64 {
    HOST_TIME_EPOCH.get_or_init(Instant::now).elapsed().as_nanos() as u64
}
pub extern "C" fn darwin_t2_host_clock_freq() -> f64 { 1_000_000_000.0 }

pub extern "C" fn darwin_cm_time_make(value: i64, timescale: i32) -> CmTime {
    CmTime { value, timescale, flags: 1, epoch: 0 }
}
pub extern "C" fn darwin_cm_time_make_with_seconds(seconds: f64, preferred_timescale: i32) -> CmTime {
    let ts = if preferred_timescale <= 0 { 600 } else { preferred_timescale };
    CmTime { value: (seconds * ts as f64).round() as i64, timescale: ts, flags: 1, epoch: 0 }
}
pub extern "C" fn darwin_cm_time_get_seconds(t: CmTime) -> f64 {
    if (t.flags & 1) == 0 || t.timescale == 0 {
        f64::NAN
    } else {
        t.value as f64 / t.timescale as f64
    }
}
pub extern "C" fn darwin_cm_time_compare(a: CmTime, b: CmTime) -> i32 {
    let sa = darwin_cm_time_get_seconds(a);
    let sb = darwin_cm_time_get_seconds(b);
    if sa < sb { -1 } else if sa > sb { 1 } else { 0 }
}
pub extern "C" fn darwin_cm_time_add(a: CmTime, b: CmTime) -> CmTime {
    let ts = a.timescale.max(b.timescale).max(1);
    let secs = darwin_cm_time_get_seconds(a) + darwin_cm_time_get_seconds(b);
    darwin_cm_time_make_with_seconds(secs, ts)
}
pub extern "C" fn darwin_cm_time_subtract(a: CmTime, b: CmTime) -> CmTime {
    let ts = a.timescale.max(b.timescale).max(1);
    let secs = darwin_cm_time_get_seconds(a) - darwin_cm_time_get_seconds(b);
    darwin_cm_time_make_with_seconds(secs, ts)
}

pub extern "C" fn darwin_glk_quat_slerp(q0: GlkQuaternion, q1: GlkQuaternion, t: f32) -> GlkQuaternion {
    let mut dot = q0.q[0] * q1.q[0] + q0.q[1] * q1.q[1] + q0.q[2] * q1.q[2] + q0.q[3] * q1.q[3];
    let mut q1_adj = q1.q;
    if dot < 0.0 {
        dot = -dot;
        for c in &mut q1_adj { *c = -*c; }
    }
    let out = if dot > 0.9995 {
        [
            q0.q[0] + t * (q1_adj[0] - q0.q[0]),
            q0.q[1] + t * (q1_adj[1] - q0.q[1]),
            q0.q[2] + t * (q1_adj[2] - q0.q[2]),
            q0.q[3] + t * (q1_adj[3] - q0.q[3]),
        ]
    } else {
        let theta = dot.clamp(-1.0, 1.0).acos();
        let sin_t = theta.sin();
        let w0 = ((1.0 - t) * theta).sin() / sin_t;
        let w1 = (t * theta).sin() / sin_t;
        [
            w0 * q0.q[0] + w1 * q1_adj[0],
            w0 * q0.q[1] + w1 * q1_adj[1],
            w0 * q0.q[2] + w1 * q1_adj[2],
            w0 * q0.q[3] + w1 * q1_adj[3],
        ]
    };
    let len = (out[0] * out[0] + out[1] * out[1] + out[2] * out[2] + out[3] * out[3]).sqrt().max(1e-6);
    GlkQuaternion { q: [out[0] / len, out[1] / len, out[2] / len, out[3] / len] }
}

pub extern "C" fn darwin_glk_mat4_invert(m: GlkMatrix4, is_invertible: *mut bool) -> GlkMatrix4 {
    let mut a = [[0.0f64; 8]; 4];
    for r in 0..4 {
        for c in 0..4 {
            a[r][c] = m.m[c * 4 + r] as f64;
        }
        a[r][4 + r] = 1.0;
    }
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
            if !is_invertible.is_null() {
                unsafe { *is_invertible = false };
            }
            return GLK_MAT4_IDENTITY;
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
    if !is_invertible.is_null() {
        unsafe { *is_invertible = true };
    }
    let mut out = [0.0f32; 16];
    for r in 0..4 {
        for c in 0..4 {
            out[c * 4 + r] = a[r][4 + c] as f32;
        }
    }
    GlkMatrix4 { m: out }
}

pub extern "C" fn darwin_glk_mat4_mul(a: GlkMatrix4, b: GlkMatrix4) -> GlkMatrix4 {
    let mut m = [0.0f32; 16];
    for col in 0..4 {
        for row in 0..4 {
            let mut sum = 0.0f32;
            for k in 0..4 {
                sum += a.m[k * 4 + row] * b.m[col * 4 + k];
            }
            m[col * 4 + row] = sum;
        }
    }
    GlkMatrix4 { m }
}

pub extern "C" fn darwin_io_pm_assertion_create(
    _type: *const c_void,
    _name: *const c_void,
    _details: *const c_void,
    _human: *const c_void,
    _loc: *const c_void,
    _timeout: f64,
    _timeout_action: *const c_void,
    out_id: *mut u32,
) -> i32 {
    if !out_id.is_null() {
        unsafe { *out_id = 1 };
    }
    0
}

pub extern "C" fn darwin_sc_copy_computer_name(_store: *const c_void, _enc: *mut u32) -> *mut c_void {
    let host = std::env::var("HOSTNAME").unwrap_or_else(|_| "macrun-linux".to_string());
    create_cf_string_from_str(&host)
}
pub extern "C" fn darwin_sc_copy_console_user(_store: *const c_void, uid: *mut u32, gid: *mut u32) -> *mut c_void {
    if !uid.is_null() { unsafe { *uid = 1000 }; }
    if !gid.is_null() { unsafe { *gid = 1000 }; }
    let user = std::env::var("USER").unwrap_or_else(|_| "user".to_string());
    create_cf_string_from_str(&user)
}

const TIER2_DEFAULT_FUNCS: &str = include_str!("../../symbols/tier2/funcs.txt");
const TIER2_UTTYPE_SINGLETONS: &str = include_str!("../../symbols/tier2/uttypes.txt");
const TIER2_STRING_CONSTANTS: &str = include_str!("../../symbols/tier2/strings.tsv");
const TIER2_CLASSES: &str = include_str!("../../symbols/tier2/classes.txt");

static CACHED_T2_STRINGS: StringConstantCache = OnceLock::new();
static CACHED_T2_CLASSES: ObjcClassCache = OnceLock::new();

pub(crate) fn register_explicit_shims(reg: &mut HashMap<&'static str, usize>) {
    macro_rules! reg {
        ($name:expr, $f:expr) => {
            reg.entry($name).or_insert($f as *const () as usize);
        };
    }

    reg!("_AudioConvertHostTimeToNanos", darwin_t2_identity_u64);
    reg!("_AudioConvertNanosToHostTime", darwin_t2_identity_u64);
    reg!("_AudioGetCurrentHostTime", darwin_t2_host_time_ns);
    reg!("_AudioGetHostClockFrequency", darwin_t2_host_clock_freq);
    reg!("_CMTimeAdd", darwin_cm_time_add);
    reg!("_CMTimeCompare", darwin_cm_time_compare);
    reg!("_CMTimeGetSeconds", darwin_cm_time_get_seconds);
    reg!("_CMTimeMake", darwin_cm_time_make);
    reg!("_CMTimeMakeWithSeconds", darwin_cm_time_make_with_seconds);
    reg!("_CMTimeSubtract", darwin_cm_time_subtract);
    reg!("_GLKQuaternionSlerp", darwin_glk_quat_slerp);
    reg!("_IOObjectIsEqualTo", darwin_t2_u32_eq);
    reg!("_IOObjectRelease", darwin_t2_ret_zero);
    reg!("_IOObjectRetain", darwin_t2_ret_zero);
    reg!("_IOPMAssertionCreateWithDescription", darwin_io_pm_assertion_create);
    reg!("_IOPMAssertionRelease", darwin_t2_ret_zero);
    reg!("_SCDynamicStoreCopyComputerName", darwin_sc_copy_computer_name);
    reg!("_SCDynamicStoreCopyConsoleUser", darwin_sc_copy_console_user);
    reg.entry("_GLKMatrix3Identity").or_insert((&raw const GLK_MAT3_IDENTITY) as usize);
    reg.entry("_GLKMatrix4Identity").or_insert((&raw const GLK_MAT4_IDENTITY) as usize);
    reg.entry("_GLKMatrix4Invert").or_insert(darwin_glk_mat4_invert as *const () as usize);
    reg.entry("_GLKQuaternionIdentity").or_insert((&raw const GLK_QUAT_IDENTITY) as usize);
    reg.entry("_kCMTimeIndefinite").or_insert((&raw const CM_TIME_INDEFINITE) as usize);
    reg.entry("_kCMTimeInvalid").or_insert((&raw const CM_TIME_INVALID) as usize);
    reg.entry("_kCMTimeNegativeInfinity").or_insert((&raw const CM_TIME_NEG_INF) as usize);
    reg.entry("_kCMTimePositiveInfinity").or_insert((&raw const CM_TIME_POS_INF) as usize);
    reg.entry("_kCMTimeZero").or_insert((&raw const CM_TIME_ZERO) as usize);
}

pub fn register_symbols(reg: &mut HashMap<&'static str, usize>) {
    register_explicit_shims(reg);
    register_symbol_list(reg, TIER2_UTTYPE_SINGLETONS, (&raw const UTTYPE_APPLICATION_CELL) as usize);
    register_symbol_list(reg, TIER2_DEFAULT_FUNCS, darwin_t2_ret_zero as *const () as usize);
    register_string_constants(reg, &CACHED_T2_STRINGS, TIER2_STRING_CONSTANTS);
    register_objc_classes(reg, &CACHED_T2_CLASSES, TIER2_CLASSES);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::objc::objc_look_up_class;

    #[test]
    fn xcode27_tier2_media_audio_gpu_and_hardware() {
        let mut reg = HashMap::new();
        register_symbols(&mut reg);
        assert!(reg.len() >= 19000, "expected >=19000 tier2 framework symbols+classes, got {}", reg.len());

        let t1 = darwin_cm_time_make(600, 600);
        let t2 = darwin_cm_time_make_with_seconds(2.5, 600);
        assert_eq!(darwin_cm_time_compare(t1, t2), -1);
        assert!((darwin_cm_time_get_seconds(darwin_cm_time_add(t1, t2)) - 3.5).abs() < 1e-6);

        let q = darwin_glk_quat_slerp(GLK_QUAT_IDENTITY, GLK_QUAT_IDENTITY, 0.5);
        assert!((q.q[3] - 1.0).abs() < 1e-5);
        assert!(!objc_look_up_class(c"AVCaptureSession".as_ptr()).is_null());
        assert!(!objc_look_up_class(c"MTKTextureLoader".as_ptr()).is_null());
    }
}
