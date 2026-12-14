//! Complete x86_64 coverage for `libSystem.B.dylib` (+all 39 re-exported Darwin system
//! sub-libraries: `libsystem_c`, `libsystem_kernel`, `libsystem_pthread`, `libdispatch`,
//! `libdyld`, `libxpc`, `libcommonCrypto`, `libmacho`, `libunwind`, etc.)
//! audited directly against Xcode 27.2 `MacOSX27.2.sdk/usr/lib/libSystem.B.tbd`.

use core::ffi::c_void;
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
}
