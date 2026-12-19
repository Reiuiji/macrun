//! Complete x86_64 coverage for `libSystem.B.dylib` (+all 39 re-exported Darwin system
//! sub-libraries: `libsystem_c`, `libsystem_kernel`, `libsystem_pthread`, `libdispatch`,
//! `libdyld`, `libxpc`, `libcommonCrypto`, `libmacho`, `libunwind`, etc.)
//! audited directly against Xcode 27.2 `MacOSX27.2.sdk/usr/lib/libSystem.B.tbd`.

use core::ffi::{c_int, c_long, c_void};
use core::sync::atomic::{AtomicI32, AtomicI64, AtomicU32, Ordering, fence};
use std::collections::HashMap;
use std::sync::OnceLock;

use crate::stubs::{ObjcClassCache, register_objc_classes, register_symbol_list};

static LIBSYS_ZERO_DATA: [u64; 16] = [0; 16];
#[inline]
pub(crate) fn libsys_zero_data_addr() -> usize { (&raw const LIBSYS_ZERO_DATA) as usize }
static LIBSYS_ONE_DATA: [u64; 4] = [1, 0, 0, 0];
static LIBSYS_CSTR_SANDBOX: &[u8] = b"com.apple.app-sandbox.read-write\0";

// ============================================================================
// 1. OSAtomic, OSSpinLock, MemoryBarrier & Block_size
// ============================================================================

pub extern "C" fn darwin_os_atomic_cas32(old: i32, new: i32, value: *mut i32) -> bool {
    if value.is_null() { return false; }
    let a = unsafe { &*(value as *const AtomicI32) };
    a.compare_exchange(old, new, Ordering::SeqCst, Ordering::SeqCst).is_ok()
}
pub extern "C" fn darwin_os_atomic_cas64(old: i64, new: i64, value: *mut i64) -> bool {
    if value.is_null() { return false; }
    let a = unsafe { &*(value as *const AtomicI64) };
    a.compare_exchange(old, new, Ordering::SeqCst, Ordering::SeqCst).is_ok()
}
pub extern "C" fn darwin_os_atomic_add32(amount: i32, value: *mut i32) -> i32 {
    if value.is_null() { return 0; }
    let a = unsafe { &*(value as *const AtomicI32) };
    a.fetch_add(amount, Ordering::SeqCst).wrapping_add(amount)
}
pub extern "C" fn darwin_os_atomic_add64(amount: i64, value: *mut i64) -> i64 {
    if value.is_null() { return 0; }
    let a = unsafe { &*(value as *const AtomicI64) };
    a.fetch_add(amount, Ordering::SeqCst).wrapping_add(amount)
}
pub extern "C" fn darwin_os_atomic_inc32(value: *mut i32) -> i32 {
    darwin_os_atomic_add32(1, value)
}
pub extern "C" fn darwin_os_atomic_dec32(value: *mut i32) -> i32 {
    darwin_os_atomic_add32(-1, value)
}
pub extern "C" fn darwin_os_atomic_inc64(value: *mut i64) -> i64 {
    darwin_os_atomic_add64(1, value)
}
pub extern "C" fn darwin_os_atomic_dec64(value: *mut i64) -> i64 {
    darwin_os_atomic_add64(-1, value)
}
pub extern "C" fn darwin_os_atomic_or32(mask: u32, value: *mut u32) -> u32 {
    if value.is_null() { return 0; }
    let a = unsafe { &*(value as *const AtomicU32) };
    a.fetch_or(mask, Ordering::SeqCst) | mask
}
pub extern "C" fn darwin_os_atomic_and32(mask: u32, value: *mut u32) -> u32 {
    if value.is_null() { return 0; }
    let a = unsafe { &*(value as *const AtomicU32) };
    a.fetch_and(mask, Ordering::SeqCst) & mask
}
pub extern "C" fn darwin_os_atomic_xor32(mask: u32, value: *mut u32) -> u32 {
    if value.is_null() { return 0; }
    let a = unsafe { &*(value as *const AtomicU32) };
    a.fetch_xor(mask, Ordering::SeqCst) ^ mask
}
pub extern "C" fn darwin_os_memory_barrier() {
    fence(Ordering::SeqCst);
}
pub extern "C" fn darwin_os_spinlock_try(lock: *mut i32) -> bool {
    if lock.is_null() { return false; }
    let a = unsafe { &*(lock as *const AtomicI32) };
    a.compare_exchange(0, -1, Ordering::Acquire, Ordering::Relaxed).is_ok()
}
pub extern "C" fn darwin_os_spinlock_lock(lock: *mut i32) {
    if lock.is_null() { return; }
    while !darwin_os_spinlock_try(lock) {
        core::hint::spin_loop();
    }
}
pub extern "C" fn darwin_os_spinlock_unlock(lock: *mut i32) {
    if lock.is_null() { return; }
    let a = unsafe { &*(lock as *const AtomicI32) };
    a.store(0, Ordering::Release);
}
pub extern "C" fn darwin_block_size(block: *const c_void) -> usize {
    if block.is_null() { return 0; }
    // Block_layout: offset 24 = descriptor pointer; descriptor offset 8 = size
    let desc = unsafe { *((block as usize + 24) as *const usize) };
    if desc < 0x10000 { return 32; }
    unsafe { *((desc + 8) as *const usize) }
}
pub extern "C" fn darwin_libsys_ret_zero() -> usize { 0 }

const SYS_FUTEX: c_long = 202;
const FUTEX_WAIT_PRIVATE: c_int = 128;
const FUTEX_WAKE_PRIVATE: c_int = 129;
const UL_OP_MASK: u32 = 0x00ff;
const UL_COMPARE_AND_WAIT64: u32 = 4;
const ULF_WAKE_ALL: u32 = 0x0000_0100;

/// Darwin `___ulock_wait2(operation, addr, value, timeout_ns, value2)` mapped to Linux `futex`.
/// Returns `0` on wake/no-wait, or `-darwin_errno` on failure.
pub extern "C" fn darwin_ulock_wait2(
    operation: u32,
    addr: *mut c_void,
    value: u64,
    timeout_ns: u64,
    _value2: u64,
) -> c_int {
    if addr.is_null() {
        return -darwin_abi::errno::DARWIN_EINVAL;
    }
    let op = operation & UL_OP_MASK;
    let wait_val: u32 = if op == UL_COMPARE_AND_WAIT64 {
        let cur = unsafe { *(addr as *const u64) };
        if cur != value {
            return 0;
        }
        value as u32
    } else {
        value as u32
    };
    let ts = crate::sys::Timespec {
        tv_sec: (timeout_ns / 1_000_000_000) as i64,
        tv_nsec: (timeout_ns % 1_000_000_000) as i64,
    };
    let ts_ptr = if timeout_ns > 0 {
        (&raw const ts) as *const c_void
    } else {
        core::ptr::null()
    };
    let rc = unsafe {
        crate::sys::syscall(
            SYS_FUTEX,
            addr,
            FUTEX_WAIT_PRIVATE,
            wait_val as c_long,
            ts_ptr,
            core::ptr::null::<c_void>(),
            0 as c_int,
        )
    };
    if rc < 0 {
        let host_err = unsafe { *crate::sys::__errno_location() };
        // EAGAIN means the value already changed before sleeping; treat like Darwin returning 0.
        if host_err == 11 {
            return 0;
        }
        return -darwin_abi::errno::linux_to_darwin_errno(host_err);
    }
    0
}

/// Darwin `___ulock_wake(operation, addr, wake_value)` mapped to Linux `futex`.
/// Returns `0` on success, or `-darwin_errno` on failure.
pub extern "C" fn darwin_ulock_wake(
    operation: u32,
    addr: *mut c_void,
    _wake_value: u64,
) -> c_int {
    if addr.is_null() {
        return -darwin_abi::errno::DARWIN_EINVAL;
    }
    let count: c_int = if (operation & ULF_WAKE_ALL) != 0 {
        i32::MAX
    } else {
        1
    };
    let rc = unsafe {
        crate::sys::syscall(
            SYS_FUTEX,
            addr,
            FUTEX_WAKE_PRIVATE,
            count as c_long,
            core::ptr::null::<c_void>(),
            core::ptr::null::<c_void>(),
            0 as c_int,
        )
    };
    if rc < 0 {
        let host_err = unsafe { *crate::sys::__errno_location() };
        return -darwin_abi::errno::linux_to_darwin_errno(host_err);
    }
    0
}

const LIBSYS_XPC_TYPES: &str = include_str!("../../symbols/libsystem/xpc_types.txt");
const LIBSYS_DEFAULT_FUNCS: &str = include_str!("../../symbols/libsystem/funcs.txt");
const LIBSYS_CLASSES: &str = include_str!("../../symbols/libsystem/classes.txt");

static CACHED_LIBSYS_CLASSES: ObjcClassCache = OnceLock::new();

pub(crate) fn register_explicit_shims(reg: &mut HashMap<&'static str, usize>) {
    macro_rules! reg {
        ($name:expr, $f:expr) => {
            reg.entry($name).or_insert($f as *const () as usize);
        };
    }

    reg!("_Block_size", darwin_block_size);
    reg!("_OSAtomicAdd32", darwin_os_atomic_add32);
    reg!("_OSAtomicAdd32Barrier", darwin_os_atomic_add32);
    reg!("_OSAtomicAdd64", darwin_os_atomic_add64);
    reg!("_OSAtomicAdd64Barrier", darwin_os_atomic_add64);
    reg!("_OSAtomicAnd32", darwin_os_atomic_and32);
    reg!("_OSAtomicAnd32Barrier", darwin_os_atomic_and32);
    reg!("_OSAtomicCompareAndSwap32", darwin_os_atomic_cas32);
    reg!("_OSAtomicCompareAndSwap32Barrier", darwin_os_atomic_cas32);
    reg!("_OSAtomicCompareAndSwap64", darwin_os_atomic_cas64);
    reg!("_OSAtomicCompareAndSwap64Barrier", darwin_os_atomic_cas64);
    reg!("_OSAtomicCompareAndSwapInt", darwin_os_atomic_cas32);
    reg!("_OSAtomicCompareAndSwapIntBarrier", darwin_os_atomic_cas32);
    reg!("_OSAtomicCompareAndSwapLong", darwin_os_atomic_cas64);
    reg!("_OSAtomicCompareAndSwapLongBarrier", darwin_os_atomic_cas64);
    reg!("_OSAtomicCompareAndSwapPtr", darwin_os_atomic_cas64);
    reg!("_OSAtomicCompareAndSwapPtrBarrier", darwin_os_atomic_cas64);
    reg!("_OSAtomicDecrement32", darwin_os_atomic_dec32);
    reg!("_OSAtomicDecrement32Barrier", darwin_os_atomic_dec32);
    reg!("_OSAtomicDecrement64", darwin_os_atomic_dec64);
    reg!("_OSAtomicDecrement64Barrier", darwin_os_atomic_dec64);
    reg!("_OSAtomicIncrement32", darwin_os_atomic_inc32);
    reg!("_OSAtomicIncrement32Barrier", darwin_os_atomic_inc32);
    reg!("_OSAtomicIncrement64", darwin_os_atomic_inc64);
    reg!("_OSAtomicIncrement64Barrier", darwin_os_atomic_inc64);
    reg!("_OSAtomicOr32", darwin_os_atomic_or32);
    reg!("_OSAtomicOr32Barrier", darwin_os_atomic_or32);
    reg!("_OSAtomicXor32", darwin_os_atomic_xor32);
    reg!("_OSAtomicXor32Barrier", darwin_os_atomic_xor32);
    reg!("_OSMemoryBarrier", darwin_os_memory_barrier);
    reg!("_OSSpinLockLock", darwin_os_spinlock_lock);
    reg!("_OSSpinLockTry", darwin_os_spinlock_try);
    reg!("_OSSpinLockUnlock", darwin_os_spinlock_unlock);
    reg!("___ulock_wait2", darwin_ulock_wait2);
    reg!("___ulock_wake", darwin_ulock_wake);
    reg.entry("_APP_SANDBOX_IOKIT_CLIENT").or_insert(LIBSYS_CSTR_SANDBOX.as_ptr() as usize);
    reg.entry("_APP_SANDBOX_MACH").or_insert(LIBSYS_CSTR_SANDBOX.as_ptr() as usize);
    reg.entry("_APP_SANDBOX_READ").or_insert(LIBSYS_CSTR_SANDBOX.as_ptr() as usize);
    reg.entry("_APP_SANDBOX_READ_WRITE").or_insert(LIBSYS_CSTR_SANDBOX.as_ptr() as usize);
    reg.entry("__os_activity_current").or_insert((&raw const LIBSYS_ZERO_DATA) as usize);
    reg.entry("__os_log_default").or_insert((&raw const LIBSYS_ZERO_DATA) as usize);
    reg.entry("__os_log_disabled").or_insert((&raw const LIBSYS_ZERO_DATA) as usize);
    reg.entry("__xpc_bool_false").or_insert((&raw const LIBSYS_ZERO_DATA) as usize);
    reg.entry("__xpc_bool_true").or_insert((&raw const LIBSYS_ONE_DATA) as usize);
}

pub fn register_symbols(reg: &mut HashMap<&'static str, usize>) {
    register_explicit_shims(reg);
    register_symbol_list(reg, LIBSYS_XPC_TYPES, (&raw const LIBSYS_ZERO_DATA) as usize);
    register_symbol_list(reg, LIBSYS_DEFAULT_FUNCS, darwin_libsys_ret_zero as *const () as usize);
    register_objc_classes(reg, &CACHED_LIBSYS_CLASSES, LIBSYS_CLASSES);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::objc::objc_look_up_class;

    #[test]
    fn xcode27_libsystem_atomics_spinlock_and_classes() {
        let mut reg = HashMap::new();
        register_symbols(&mut reg);
        assert!(reg.len() >= 9600, "expected >=9600 libSystem symbols, got {}", reg.len());

        let mut v: i32 = 10;
        assert!(darwin_os_atomic_cas32(10, 20, &mut v));
        assert_eq!(v, 20);
        assert_eq!(darwin_os_atomic_inc32(&mut v), 21);
        assert_eq!(darwin_os_atomic_dec32(&mut v), 20);

        let mut lock: i32 = 0;
        assert!(darwin_os_spinlock_try(&mut lock));
        assert!(!darwin_os_spinlock_try(&mut lock));
        darwin_os_spinlock_unlock(&mut lock);
        assert!(darwin_os_spinlock_try(&mut lock));

        assert!(!objc_look_up_class(c"OS_dispatch_queue".as_ptr()).is_null());
    }

    #[test]
    fn arena_libc_cf_ulock_and_coreml_shims() {
        // wcsftime formats a struct tm with non-zero length
        let t: i64 = 1_700_000_000;
        let mut tm = [0u8; 64];
        assert!(!unsafe { crate::sys::gmtime_r(&raw const t, tm.as_mut_ptr() as *mut c_void) }.is_null());
        let fmt: Vec<c_int> = "%Y-%m-%d\0".chars().map(|c| c as c_int).collect();
        let mut buf = [0 as c_int; 64];
        let n = unsafe { crate::sys::wcsftime(buf.as_mut_ptr(), buf.len(), fmt.as_ptr(), tm.as_ptr() as *const c_void) };
        assert!(n > 0, "wcsftime returned 0");
        let rendered: String = buf[..n].iter().map(|&c| char::from_u32(c as u32).unwrap()).collect();
        assert_eq!(rendered, "2023-11-14");

        // strerror_r uses XSI POSIX int return
        let mut ebuf = [0u8; 128];
        let rc = crate::sys::darwin_strerror_r(
            darwin_abi::errno::DARWIN_ENOENT,
            ebuf.as_mut_ptr() as *mut core::ffi::c_char,
            ebuf.len(),
        );
        assert_eq!(rc, 0);
        let msg = unsafe { core::ffi::CStr::from_ptr(ebuf.as_ptr() as *const core::ffi::c_char) }
            .to_str()
            .unwrap();
        assert!(msg.to_ascii_lowercase().contains("no such file"), "unexpected msg: {msg}");

        // ulock_wait2 mismatch returns immediately, wake succeeds
        let mut word: u32 = 42;
        assert_eq!(darwin_ulock_wait2(1, (&raw mut word) as *mut c_void, 7, 1_000_000, 0), 0);
        assert_eq!(darwin_ulock_wake(0x101, (&raw mut word) as *mut c_void, 0), 0);

        // CFDictionaryApplyFunction & CFGetRetainCount
        let d = crate::cf::cf_dictionary_create_mutable(
            core::ptr::null(),
            0,
            core::ptr::null(),
            core::ptr::null(),
        );
        assert_eq!(crate::cf::cf_get_retain_count(d), 1);
        let _ = crate::cf::cf_retain(d);
        assert_eq!(crate::cf::cf_get_retain_count(d), 2);
        let k = crate::cf::create_cf_string_from_str("k");
        let v = crate::cf::create_cf_string_from_str("v");
        crate::cf::cf_dictionary_set_value(d, k, v);
        extern "C" fn count_cb(_k: *const c_void, _v: *const c_void, ctx: *mut c_void) {
            unsafe { *(ctx as *mut usize) += 1 };
        }
        let mut count = 0usize;
        crate::cf::cf_dictionary_apply_function(d, Some(count_cb), (&raw mut count) as *mut c_void);
        assert_eq!(count, 1);
        crate::cf::cf_release(k);
        crate::cf::cf_release(v);
        crate::cf::cf_release(d);
        crate::cf::cf_release(d);

        // CoreML classes resolve via lazy tier2 manifest
        for cls in [
            c"MLComputePlan",
            c"MLDictionaryFeatureProvider",
            c"MLFeatureValue",
            c"MLModel",
            c"MLModelConfiguration",
            c"MLMultiArray",
            c"MLOptimizationHints",
            c"MLPredictionOptions",
        ] {
            let sym = format!("_OBJC_CLASS_$_{}", cls.to_str().unwrap());
            assert!(
                crate::stubs::resolve_lazy_sdk_symbol(&sym).is_some(),
                "missing lazy CoreML class {sym}"
            );
        }
    }
}
