//! Darwin-layout `libc++` composite synchronization thunks (`__shared_mutex_base`,
//! `shared_timed_mutex`, `timed_mutex`, and `recursive_timed_mutex`).
//!
//! On Darwin, `sizeof(pthread_mutex_t) = 64` bytes and `sizeof(pthread_cond_t) = 48` bytes,
//! whereas on x86_64 Linux glibc `sizeof(pthread_mutex_t) = 40` bytes. Darwin binaries inline
//! destructors and field accesses at Darwin offsets, so routing composite `libc++` sync methods
//! to host `libc++.so.1` leaves tail bytes uninitialized and corrupts adjacent fields.
//! These thunks execute directly against Darwin offsets using `darwin-libs`'s `pthread_mutex`
//! and `pthread_cond` primitives.

use std::collections::HashMap;
use std::ffi::{c_char, c_ulong, c_void};
use std::sync::LazyLock;
use std::sync::atomic::{AtomicI64, AtomicUsize, Ordering};

use crate::sys::locale_jmp::DEFAULT_RUNE_LOCALE;
use crate::{
    current_pthread_id, darwin_pthread_cond_broadcast, darwin_pthread_cond_destroy,
    darwin_pthread_cond_init, darwin_pthread_cond_signal, darwin_pthread_cond_wait,
    darwin_pthread_mutex_destroy, darwin_pthread_mutex_init, darwin_pthread_mutex_lock,
    darwin_pthread_mutex_unlock,
};

const WRITE_ENTERED: u32 = 0x8000_0000;
const N_READERS_MASK: u32 = 0x7fff_ffff;

/// Darwin `std::__1::__shared_mutex_base` / `std::__1::shared_timed_mutex` layout (`168 = 0xa8` bytes).
#[repr(C, align(8))]
pub struct DarwinSharedMutexBase {
    pub mut_: [u8; 64],
    pub gate1: [u8; 48],
    pub gate2: [u8; 48],
    pub state: u32,
    pub _pad: u32,
}

/// Darwin `std::__1::timed_mutex` layout (`120 = 0x78` bytes).
#[repr(C, align(8))]
pub struct DarwinTimedMutex {
    pub mut_: [u8; 64],
    pub cv_: [u8; 48],
    pub locked_: u8,
}

/// Darwin `std::__1::recursive_timed_mutex` layout (`128 = 0x80` bytes).
#[repr(C, align(8))]
pub struct DarwinRecursiveTimedMutex {
    pub mut_: [u8; 64],
    pub cv_: [u8; 48],
    pub count_: usize,
    pub id_: c_ulong,
}

const _: () = {
    assert!(core::mem::size_of::<DarwinSharedMutexBase>() == 168);
    assert!(core::mem::offset_of!(DarwinSharedMutexBase, mut_) == 0x00);
    assert!(core::mem::offset_of!(DarwinSharedMutexBase, gate1) == 0x40);
    assert!(core::mem::offset_of!(DarwinSharedMutexBase, gate2) == 0x70);
    assert!(core::mem::offset_of!(DarwinSharedMutexBase, state) == 0xa0);
    assert!(core::mem::offset_of!(DarwinSharedMutexBase, _pad) == 0xa4);

    assert!(core::mem::size_of::<DarwinTimedMutex>() == 120);
    assert!(core::mem::offset_of!(DarwinTimedMutex, mut_) == 0x00);
    assert!(core::mem::offset_of!(DarwinTimedMutex, cv_) == 0x40);
    assert!(core::mem::offset_of!(DarwinTimedMutex, locked_) == 0x70);

    assert!(core::mem::size_of::<DarwinRecursiveTimedMutex>() == 128);
    assert!(core::mem::offset_of!(DarwinRecursiveTimedMutex, mut_) == 0x00);
    assert!(core::mem::offset_of!(DarwinRecursiveTimedMutex, cv_) == 0x40);
    assert!(core::mem::offset_of!(DarwinRecursiveTimedMutex, count_) == 0x70);
    assert!(core::mem::offset_of!(DarwinRecursiveTimedMutex, id_) == 0x78);
};

#[inline]
unsafe fn shared_ptrs(this: *mut DarwinSharedMutexBase) -> (*mut c_void, *mut c_void, *mut c_void) {
    unsafe {
        (
            (*this).mut_.as_mut_ptr() as *mut c_void,
            (*this).gate1.as_mut_ptr() as *mut c_void,
            (*this).gate2.as_mut_ptr() as *mut c_void,
        )
    }
}

pub extern "C" fn darwin_cpp_shared_mutex_init(this: *mut DarwinSharedMutexBase) {
    if this.is_null() {
        return;
    }
    unsafe {
        core::ptr::write_bytes(
            this as *mut u8,
            0,
            core::mem::size_of::<DarwinSharedMutexBase>(),
        );
        let (mut_ptr, gate1_ptr, gate2_ptr) = shared_ptrs(this);
        let _ = darwin_pthread_mutex_init(mut_ptr, core::ptr::null());
        let _ = darwin_pthread_cond_init(gate1_ptr, core::ptr::null());
        let _ = darwin_pthread_cond_init(gate2_ptr, core::ptr::null());
        (*this).state = 0;
    }
}

pub extern "C" fn darwin_cpp_shared_mutex_lock(this: *mut DarwinSharedMutexBase) {
    if this.is_null() {
        return;
    }
    unsafe {
        let (mut_ptr, gate1_ptr, gate2_ptr) = shared_ptrs(this);
        if darwin_pthread_mutex_lock(mut_ptr) != 0 {
            return;
        }
        while ((*this).state & WRITE_ENTERED) != 0 {
            if darwin_pthread_cond_wait(gate1_ptr, mut_ptr) != 0 {
                let _ = darwin_pthread_mutex_unlock(mut_ptr);
                return;
            }
        }
        (*this).state |= WRITE_ENTERED;
        while ((*this).state & N_READERS_MASK) != 0 {
            if darwin_pthread_cond_wait(gate2_ptr, mut_ptr) != 0 {
                let _ = darwin_pthread_mutex_unlock(mut_ptr);
                return;
            }
        }
        let _ = darwin_pthread_mutex_unlock(mut_ptr);
    }
}

pub extern "C" fn darwin_cpp_shared_mutex_try_lock(this: *mut DarwinSharedMutexBase) -> bool {
    if this.is_null() {
        return false;
    }
    unsafe {
        let (mut_ptr, _, _) = shared_ptrs(this);
        if darwin_pthread_mutex_lock(mut_ptr) != 0 {
            return false;
        }
        let entered = if (*this).state == 0 {
            (*this).state = WRITE_ENTERED;
            true
        } else {
            false
        };
        let _ = darwin_pthread_mutex_unlock(mut_ptr);
        entered
    }
}

pub extern "C" fn darwin_cpp_shared_mutex_unlock(this: *mut DarwinSharedMutexBase) {
    if this.is_null() {
        return;
    }
    unsafe {
        let (mut_ptr, gate1_ptr, _) = shared_ptrs(this);
        if darwin_pthread_mutex_lock(mut_ptr) != 0 {
            return;
        }
        (*this).state = 0;
        let _ = darwin_pthread_cond_broadcast(gate1_ptr);
        let _ = darwin_pthread_mutex_unlock(mut_ptr);
    }
}

pub extern "C" fn darwin_cpp_shared_mutex_lock_shared(this: *mut DarwinSharedMutexBase) {
    if this.is_null() {
        return;
    }
    unsafe {
        let (mut_ptr, gate1_ptr, _) = shared_ptrs(this);
        if darwin_pthread_mutex_lock(mut_ptr) != 0 {
            return;
        }
        while (*this).state >= N_READERS_MASK {
            if darwin_pthread_cond_wait(gate1_ptr, mut_ptr) != 0 {
                let _ = darwin_pthread_mutex_unlock(mut_ptr);
                return;
            }
        }
        (*this).state += 1;
        let _ = darwin_pthread_mutex_unlock(mut_ptr);
    }
}

pub extern "C" fn darwin_cpp_shared_mutex_try_lock_shared(this: *mut DarwinSharedMutexBase) -> bool {
    if this.is_null() {
        return false;
    }
    unsafe {
        let (mut_ptr, _, _) = shared_ptrs(this);
        if darwin_pthread_mutex_lock(mut_ptr) != 0 {
            return false;
        }
        let acquired = if (*this).state < N_READERS_MASK {
            (*this).state += 1;
            true
        } else {
            false
        };
        let _ = darwin_pthread_mutex_unlock(mut_ptr);
        acquired
    }
}

pub extern "C" fn darwin_cpp_shared_mutex_unlock_shared(this: *mut DarwinSharedMutexBase) {
    if this.is_null() {
        return;
    }
    unsafe {
        let (mut_ptr, gate1_ptr, gate2_ptr) = shared_ptrs(this);
        if darwin_pthread_mutex_lock(mut_ptr) != 0 {
            return;
        }
        let prev = (*this).state;
        let num_readers = (prev & N_READERS_MASK).saturating_sub(1);
        (*this).state = (prev & WRITE_ENTERED) | num_readers;
        if (prev & WRITE_ENTERED) != 0 && num_readers == 0 {
            let _ = darwin_pthread_cond_signal(gate2_ptr);
        } else if (prev & WRITE_ENTERED) == 0 && num_readers == N_READERS_MASK - 1 {
            let _ = darwin_pthread_cond_signal(gate1_ptr);
        }
        let _ = darwin_pthread_mutex_unlock(mut_ptr);
    }
}

pub extern "C" fn darwin_cpp_timed_mutex_init(this: *mut DarwinTimedMutex) {
    if this.is_null() {
        return;
    }
    unsafe {
        core::ptr::write_bytes(this as *mut u8, 0, core::mem::size_of::<DarwinTimedMutex>());
        let mut_ptr = (*this).mut_.as_mut_ptr() as *mut c_void;
        let cv_ptr = (*this).cv_.as_mut_ptr() as *mut c_void;
        let _ = darwin_pthread_mutex_init(mut_ptr, core::ptr::null());
        let _ = darwin_pthread_cond_init(cv_ptr, core::ptr::null());
        (*this).locked_ = 0;
    }
}

pub extern "C" fn darwin_cpp_timed_mutex_destroy(this: *mut DarwinTimedMutex) {
    if this.is_null() {
        return;
    }
    unsafe {
        let mut_ptr = (*this).mut_.as_mut_ptr() as *mut c_void;
        let cv_ptr = (*this).cv_.as_mut_ptr() as *mut c_void;
        if darwin_pthread_mutex_lock(mut_ptr) == 0 {
            let _ = darwin_pthread_mutex_unlock(mut_ptr);
        }
        let _ = darwin_pthread_cond_destroy(cv_ptr);
        let _ = darwin_pthread_mutex_destroy(mut_ptr);
    }
}

pub extern "C" fn darwin_cpp_timed_mutex_lock(this: *mut DarwinTimedMutex) {
    if this.is_null() {
        return;
    }
    unsafe {
        let mut_ptr = (*this).mut_.as_mut_ptr() as *mut c_void;
        let cv_ptr = (*this).cv_.as_mut_ptr() as *mut c_void;
        if darwin_pthread_mutex_lock(mut_ptr) != 0 {
            return;
        }
        while (*this).locked_ != 0 {
            if darwin_pthread_cond_wait(cv_ptr, mut_ptr) != 0 {
                let _ = darwin_pthread_mutex_unlock(mut_ptr);
                return;
            }
        }
        (*this).locked_ = 1;
        let _ = darwin_pthread_mutex_unlock(mut_ptr);
    }
}

pub extern "C" fn darwin_cpp_timed_mutex_try_lock(this: *mut DarwinTimedMutex) -> bool {
    if this.is_null() {
        return false;
    }
    unsafe {
        let mut_ptr = (*this).mut_.as_mut_ptr() as *mut c_void;
        if darwin_pthread_mutex_lock(mut_ptr) != 0 {
            return false;
        }
        let acquired = if (*this).locked_ == 0 {
            (*this).locked_ = 1;
            true
        } else {
            false
        };
        let _ = darwin_pthread_mutex_unlock(mut_ptr);
        acquired
    }
}

pub extern "C" fn darwin_cpp_timed_mutex_unlock(this: *mut DarwinTimedMutex) {
    if this.is_null() {
        return;
    }
    unsafe {
        let mut_ptr = (*this).mut_.as_mut_ptr() as *mut c_void;
        let cv_ptr = (*this).cv_.as_mut_ptr() as *mut c_void;
        if darwin_pthread_mutex_lock(mut_ptr) != 0 {
            return;
        }
        (*this).locked_ = 0;
        let _ = darwin_pthread_cond_broadcast(cv_ptr);
        let _ = darwin_pthread_mutex_unlock(mut_ptr);
    }
}

pub extern "C" fn darwin_cpp_recursive_timed_mutex_init(this: *mut DarwinRecursiveTimedMutex) {
    if this.is_null() {
        return;
    }
    unsafe {
        core::ptr::write_bytes(
            this as *mut u8,
            0,
            core::mem::size_of::<DarwinRecursiveTimedMutex>(),
        );
        let mut_ptr = (*this).mut_.as_mut_ptr() as *mut c_void;
        let cv_ptr = (*this).cv_.as_mut_ptr() as *mut c_void;
        let _ = darwin_pthread_mutex_init(mut_ptr, core::ptr::null());
        let _ = darwin_pthread_cond_init(cv_ptr, core::ptr::null());
        (*this).count_ = 0;
        (*this).id_ = 0;
    }
}

pub extern "C" fn darwin_cpp_recursive_timed_mutex_destroy(this: *mut DarwinRecursiveTimedMutex) {
    if this.is_null() {
        return;
    }
    unsafe {
        let mut_ptr = (*this).mut_.as_mut_ptr() as *mut c_void;
        let cv_ptr = (*this).cv_.as_mut_ptr() as *mut c_void;
        if darwin_pthread_mutex_lock(mut_ptr) == 0 {
            let _ = darwin_pthread_mutex_unlock(mut_ptr);
        }
        let _ = darwin_pthread_cond_destroy(cv_ptr);
        let _ = darwin_pthread_mutex_destroy(mut_ptr);
    }
}

pub extern "C" fn darwin_cpp_recursive_timed_mutex_lock(this: *mut DarwinRecursiveTimedMutex) {
    if this.is_null() {
        return;
    }
    let self_id = current_pthread_id();
    unsafe {
        let mut_ptr = (*this).mut_.as_mut_ptr() as *mut c_void;
        let cv_ptr = (*this).cv_.as_mut_ptr() as *mut c_void;
        if darwin_pthread_mutex_lock(mut_ptr) != 0 {
            return;
        }
        if (*this).count_ > 0 && (*this).id_ == self_id {
            (*this).count_ += 1;
        } else {
            while (*this).count_ != 0 {
                if darwin_pthread_cond_wait(cv_ptr, mut_ptr) != 0 {
                    let _ = darwin_pthread_mutex_unlock(mut_ptr);
                    return;
                }
            }
            (*this).count_ = 1;
            (*this).id_ = self_id;
        }
        let _ = darwin_pthread_mutex_unlock(mut_ptr);
    }
}

pub extern "C" fn darwin_cpp_recursive_timed_mutex_try_lock(
    this: *mut DarwinRecursiveTimedMutex,
) -> bool {
    if this.is_null() {
        return false;
    }
    let self_id = current_pthread_id();
    unsafe {
        let mut_ptr = (*this).mut_.as_mut_ptr() as *mut c_void;
        if darwin_pthread_mutex_lock(mut_ptr) != 0 {
            return false;
        }
        let acquired = if (*this).count_ == 0 {
            (*this).count_ = 1;
            (*this).id_ = self_id;
            true
        } else if (*this).id_ == self_id {
            (*this).count_ += 1;
            true
        } else {
            false
        };
        let _ = darwin_pthread_mutex_unlock(mut_ptr);
        acquired
    }
}

pub extern "C" fn darwin_cpp_recursive_timed_mutex_unlock(this: *mut DarwinRecursiveTimedMutex) {
    if this.is_null() {
        return;
    }
    unsafe {
        let mut_ptr = (*this).mut_.as_mut_ptr() as *mut c_void;
        let cv_ptr = (*this).cv_.as_mut_ptr() as *mut c_void;
        if darwin_pthread_mutex_lock(mut_ptr) != 0 {
            return;
        }
        if (*this).count_ > 0 {
            (*this).count_ -= 1;
            if (*this).count_ == 0 {
                (*this).id_ = 0;
                let _ = darwin_pthread_cond_broadcast(cv_ptr);
            }
        }
        let _ = darwin_pthread_mutex_unlock(mut_ptr);
    }
}

pub fn register_symbols(s: &mut HashMap<&'static str, usize>) {
    macro_rules! reg {
        ($name:expr, $ptr:expr) => {
            s.insert($name, $ptr as *const () as usize);
        };
    }

    // std::__1::__shared_mutex_base (8)
    reg!("__ZNSt3__119__shared_mutex_baseC1Ev", darwin_cpp_shared_mutex_init);
    reg!("__ZNSt3__119__shared_mutex_baseC2Ev", darwin_cpp_shared_mutex_init);
    reg!("__ZNSt3__119__shared_mutex_base4lockEv", darwin_cpp_shared_mutex_lock);
    reg!("__ZNSt3__119__shared_mutex_base8try_lockEv", darwin_cpp_shared_mutex_try_lock);
    reg!("__ZNSt3__119__shared_mutex_base6unlockEv", darwin_cpp_shared_mutex_unlock);
    reg!("__ZNSt3__119__shared_mutex_base11lock_sharedEv", darwin_cpp_shared_mutex_lock_shared);
    reg!("__ZNSt3__119__shared_mutex_base15try_lock_sharedEv", darwin_cpp_shared_mutex_try_lock_shared);
    reg!("__ZNSt3__119__shared_mutex_base13unlock_sharedEv", darwin_cpp_shared_mutex_unlock_shared);

    // std::__1::shared_timed_mutex (8)
    reg!("__ZNSt3__118shared_timed_mutexC1Ev", darwin_cpp_shared_mutex_init);
    reg!("__ZNSt3__118shared_timed_mutexC2Ev", darwin_cpp_shared_mutex_init);
    reg!("__ZNSt3__118shared_timed_mutex4lockEv", darwin_cpp_shared_mutex_lock);
    reg!("__ZNSt3__118shared_timed_mutex8try_lockEv", darwin_cpp_shared_mutex_try_lock);
    reg!("__ZNSt3__118shared_timed_mutex6unlockEv", darwin_cpp_shared_mutex_unlock);
    reg!("__ZNSt3__118shared_timed_mutex11lock_sharedEv", darwin_cpp_shared_mutex_lock_shared);
    reg!("__ZNSt3__118shared_timed_mutex15try_lock_sharedEv", darwin_cpp_shared_mutex_try_lock_shared);
    reg!("__ZNSt3__118shared_timed_mutex13unlock_sharedEv", darwin_cpp_shared_mutex_unlock_shared);

    // std::__1::timed_mutex (7)
    reg!("__ZNSt3__111timed_mutexC1Ev", darwin_cpp_timed_mutex_init);
    reg!("__ZNSt3__111timed_mutexC2Ev", darwin_cpp_timed_mutex_init);
    reg!("__ZNSt3__111timed_mutexD1Ev", darwin_cpp_timed_mutex_destroy);
    reg!("__ZNSt3__111timed_mutexD2Ev", darwin_cpp_timed_mutex_destroy);
    reg!("__ZNSt3__111timed_mutex4lockEv", darwin_cpp_timed_mutex_lock);
    reg!("__ZNSt3__111timed_mutex8try_lockEv", darwin_cpp_timed_mutex_try_lock);
    reg!("__ZNSt3__111timed_mutex6unlockEv", darwin_cpp_timed_mutex_unlock);

    // std::__1::recursive_timed_mutex (7)
    reg!("__ZNSt3__121recursive_timed_mutexC1Ev", darwin_cpp_recursive_timed_mutex_init);
    reg!("__ZNSt3__121recursive_timed_mutexC2Ev", darwin_cpp_recursive_timed_mutex_init);
    reg!("__ZNSt3__121recursive_timed_mutexD1Ev", darwin_cpp_recursive_timed_mutex_destroy);
    reg!("__ZNSt3__121recursive_timed_mutexD2Ev", darwin_cpp_recursive_timed_mutex_destroy);
    reg!("__ZNSt3__121recursive_timed_mutex4lockEv", darwin_cpp_recursive_timed_mutex_lock);
    reg!("__ZNSt3__121recursive_timed_mutex8try_lockEv", darwin_cpp_recursive_timed_mutex_try_lock);
    reg!("__ZNSt3__121recursive_timed_mutex6unlockEv", darwin_cpp_recursive_timed_mutex_unlock);

    // std::__1::__assoc_sub_state (10)
    reg!("__ZNSt3__117__assoc_sub_state10__sub_waitERNS_11unique_lockINS_5mutexEEE", darwin_cpp_assoc_sub_wait);
    reg!("__ZNSt3__117__assoc_sub_state4waitEv", darwin_cpp_assoc_wait);
    reg!("__ZNSt3__117__assoc_sub_state4copyEv", darwin_cpp_assoc_copy);
    reg!("__ZNSt3__117__assoc_sub_state9set_valueEv", darwin_cpp_assoc_set_value);
    reg!("__ZNSt3__117__assoc_sub_state12__make_readyEv", darwin_cpp_assoc_make_ready);
    reg!("__ZNSt3__117__assoc_sub_state13set_exceptionESt13exception_ptr", darwin_cpp_assoc_set_exception);
    reg!("__ZNSt3__117__assoc_sub_state16__on_zero_sharedEv", darwin_cpp_assoc_on_zero_shared);
    reg!("__ZNSt3__117__assoc_sub_state9__executeEv", darwin_cpp_assoc_execute);
    reg!("__ZNSt3__117__assoc_sub_state24set_value_at_thread_exitEv", darwin_cpp_assoc_set_value);
    reg!("__ZNSt3__117__assoc_sub_state28set_exception_at_thread_exitESt13exception_ptr", darwin_cpp_assoc_set_exception);

    // std::__1::future<void> (5)
    reg!("__ZNSt3__16futureIvEC1EPNS_17__assoc_sub_stateE", darwin_cpp_future_void_ctor);
    reg!("__ZNSt3__16futureIvEC2EPNS_17__assoc_sub_stateE", darwin_cpp_future_void_ctor);
    reg!("__ZNSt3__16futureIvED1Ev", darwin_cpp_future_void_dtor);
    reg!("__ZNSt3__16futureIvED2Ev", darwin_cpp_future_void_dtor);
    reg!("__ZNSt3__16futureIvE3getEv", darwin_cpp_future_void_get);

    // std::__1::promise<void> (9)
    reg!("__ZNSt3__17promiseIvEC1Ev", darwin_cpp_promise_void_ctor);
    reg!("__ZNSt3__17promiseIvEC2Ev", darwin_cpp_promise_void_ctor);
    reg!("__ZNSt3__17promiseIvED1Ev", darwin_cpp_promise_void_dtor);
    reg!("__ZNSt3__17promiseIvED2Ev", darwin_cpp_promise_void_dtor);
    reg!("__ZNSt3__17promiseIvE10get_futureEv", darwin_cpp_promise_void_get_future);
    reg!("__ZNSt3__17promiseIvE9set_valueEv", darwin_cpp_promise_void_set_value);
    reg!("__ZNSt3__17promiseIvE13set_exceptionESt13exception_ptr", darwin_cpp_promise_void_set_exception);
    reg!("__ZNSt3__17promiseIvE24set_value_at_thread_exitEv", darwin_cpp_promise_void_set_value);
    reg!("__ZNSt3__17promiseIvE28set_exception_at_thread_exitESt13exception_ptr", darwin_cpp_promise_void_set_exception);

    // std::__1::shared_future<void> (3)
    reg!("__ZNSt3__113shared_futureIvED1Ev", darwin_cpp_shared_future_void_dtor);
    reg!("__ZNSt3__113shared_futureIvED2Ev", darwin_cpp_shared_future_void_dtor);
    reg!("__ZNSt3__113shared_futureIvEaSERKS1_", darwin_cpp_shared_future_void_assign);

    // std::__1::locale::use_facet & Darwin-ABI std::__1::ctype<char> (4)
    reg!("__ZNKSt3__16locale9use_facetERNS0_2idE", darwin_locale_use_facet);
    reg!("__ZNSt3__15ctypeIcE13classic_tableEv", darwin_ctype_char_classic_table);
    reg!("__ZNSt3__15ctypeIcEC1EPKjbm", darwin_ctype_char_ctor);
    reg!("__ZNSt3__15ctypeIcEC2EPKjbm", darwin_ctype_char_ctor);
}

// ============================================================================
// Darwin-ABI `std::__1::ctype<char>` & `std::__1::ctype<wchar_t>` facets
// ============================================================================
//
// Darwin libc++ uses 4-byte `uint32_t` `_CTYPE_*` rune masks in
// `ctype<char>::__tab_` (at offset `+0x10`) and `ctype<wchar_t>::do_is`,
// whereas Linux glibc/libc++ uses 2-byte `uint16_t` masks with different bit
// positions. Darwin-compiled inline `std::regex` indexes `[tab + ch*4 + 1]`,
// which misreads Linux's 2-byte table and throws `std::regex_error`.

static HOST_USE_FACET: AtomicUsize = AtomicUsize::new(0);
static HOST_CTYPE_CHAR_ID: AtomicUsize = AtomicUsize::new(0);
static HOST_CTYPE_WCHAR_ID: AtomicUsize = AtomicUsize::new(0);
static HOST_CTYPE_CHAR_TI: AtomicUsize = AtomicUsize::new(0);
static HOST_CTYPE_WCHAR_TI: AtomicUsize = AtomicUsize::new(0);

pub(crate) fn init_host_libcxx_locale(host_libcxx: usize) {
    use crate::resolver::try_dlsym;
    if host_libcxx == 0 {
        return;
    }
    if let Some(p) = try_dlsym(host_libcxx, "__ZNKSt3__16locale9use_facetERNS0_2idE") {
        HOST_USE_FACET.store(p, Ordering::Release);
    }
    if let Some(p) = try_dlsym(host_libcxx, "__ZNSt3__15ctypeIcE2idE") {
        HOST_CTYPE_CHAR_ID.store(p, Ordering::Release);
    }
    if let Some(p) = try_dlsym(host_libcxx, "__ZNSt3__15ctypeIwE2idE") {
        HOST_CTYPE_WCHAR_ID.store(p, Ordering::Release);
    }
    if let Some(p) = try_dlsym(host_libcxx, "__ZTINSt3__15ctypeIcEE") {
        HOST_CTYPE_CHAR_TI.store(p, Ordering::Release);
    }
    if let Some(p) = try_dlsym(host_libcxx, "__ZTINSt3__15ctypeIwEE") {
        HOST_CTYPE_WCHAR_TI.store(p, Ordering::Release);
    }
}

#[repr(C)]
pub struct DarwinCtypeChar {
    pub vptr: *const usize,
    pub shared_owners: isize,
    pub tab: *const u32,
    pub del: bool,
}

#[repr(C)]
pub struct DarwinCtypeWchar {
    pub vptr: *const usize,
    pub shared_owners: isize,
}

const _: () = {
    assert!(core::mem::offset_of!(DarwinCtypeChar, vptr) == 0x00);
    assert!(core::mem::offset_of!(DarwinCtypeChar, shared_owners) == 0x08);
    assert!(core::mem::offset_of!(DarwinCtypeChar, tab) == 0x10);
    assert!(core::mem::offset_of!(DarwinCtypeChar, del) == 0x18);
    assert!(core::mem::offset_of!(DarwinCtypeWchar, vptr) == 0x00);
    assert!(core::mem::offset_of!(DarwinCtypeWchar, shared_owners) == 0x08);
};

extern "C" fn ctype_noop_dtor(_this: *mut c_void) {}

extern "C" fn ctype_char_do_toupper_1(_this: *const DarwinCtypeChar, c: c_char) -> c_char {
    DEFAULT_RUNE_LOCALE.mapupper[c as u8 as usize] as u8 as c_char
}

extern "C" fn ctype_char_do_toupper_range(
    _this: *const DarwinCtypeChar,
    mut low: *mut c_char,
    high: *const c_char,
) -> *const c_char {
    if low.is_null() || high.is_null() {
        return high;
    }
    unsafe {
        while (low as *const c_char) < high {
            let b = *low as u8 as usize;
            *low = DEFAULT_RUNE_LOCALE.mapupper[b] as u8 as c_char;
            low = low.add(1);
        }
    }
    high
}

extern "C" fn ctype_char_do_tolower_1(_this: *const DarwinCtypeChar, c: c_char) -> c_char {
    DEFAULT_RUNE_LOCALE.maplower[c as u8 as usize] as u8 as c_char
}

extern "C" fn ctype_char_do_tolower_range(
    _this: *const DarwinCtypeChar,
    mut low: *mut c_char,
    high: *const c_char,
) -> *const c_char {
    if low.is_null() || high.is_null() {
        return high;
    }
    unsafe {
        while (low as *const c_char) < high {
            let b = *low as u8 as usize;
            *low = DEFAULT_RUNE_LOCALE.maplower[b] as u8 as c_char;
            low = low.add(1);
        }
    }
    high
}

extern "C" fn ctype_char_do_widen_1(_this: *const DarwinCtypeChar, c: c_char) -> c_char {
    c
}

extern "C" fn ctype_char_do_widen_range(
    _this: *const DarwinCtypeChar,
    low: *const c_char,
    high: *const c_char,
    to: *mut c_char,
) -> *const c_char {
    if !low.is_null() && !high.is_null() && !to.is_null() && low < high {
        unsafe {
            let len = high.offset_from(low) as usize;
            core::ptr::copy(low, to, len);
        }
    }
    high
}

extern "C" fn ctype_char_do_narrow_1(
    _this: *const DarwinCtypeChar,
    c: c_char,
    _dfault: c_char,
) -> c_char {
    c
}

extern "C" fn ctype_char_do_narrow_range(
    _this: *const DarwinCtypeChar,
    low: *const c_char,
    high: *const c_char,
    _dfault: c_char,
    to: *mut c_char,
) -> *const c_char {
    if !low.is_null() && !high.is_null() && !to.is_null() && low < high {
        unsafe {
            let len = high.offset_from(low) as usize;
            core::ptr::copy(low, to, len);
        }
    }
    high
}

extern "C" fn ctype_wchar_do_is_1(_this: *const DarwinCtypeWchar, m: u32, c: i32) -> bool {
    (c as u32) < 256 && (DEFAULT_RUNE_LOCALE.runetype[c as usize] & m) != 0
}

extern "C" fn ctype_wchar_do_is_range(
    _this: *const DarwinCtypeWchar,
    mut low: *const i32,
    high: *const i32,
    mut vec: *mut u32,
) -> *const i32 {
    if low.is_null() || high.is_null() || vec.is_null() {
        return high;
    }
    unsafe {
        while low < high {
            let ch = *low;
            *vec = if (ch as u32) < 256 {
                DEFAULT_RUNE_LOCALE.runetype[ch as usize]
            } else {
                0
            };
            low = low.add(1);
            vec = vec.add(1);
        }
    }
    high
}

extern "C" fn ctype_wchar_do_scan_is(
    _this: *const DarwinCtypeWchar,
    m: u32,
    mut low: *const i32,
    high: *const i32,
) -> *const i32 {
    if low.is_null() || high.is_null() {
        return high;
    }
    unsafe {
        while low < high {
            let ch = *low;
            if (ch as u32) < 256 && (DEFAULT_RUNE_LOCALE.runetype[ch as usize] & m) != 0 {
                return low;
            }
            low = low.add(1);
        }
    }
    high
}

extern "C" fn ctype_wchar_do_scan_not(
    _this: *const DarwinCtypeWchar,
    m: u32,
    mut low: *const i32,
    high: *const i32,
) -> *const i32 {
    if low.is_null() || high.is_null() {
        return high;
    }
    unsafe {
        while low < high {
            let ch = *low;
            if (ch as u32) >= 256 || (DEFAULT_RUNE_LOCALE.runetype[ch as usize] & m) == 0 {
                return low;
            }
            low = low.add(1);
        }
    }
    high
}

extern "C" fn ctype_wchar_do_toupper_1(_this: *const DarwinCtypeWchar, c: i32) -> i32 {
    if (c as u32) < 256 {
        DEFAULT_RUNE_LOCALE.mapupper[c as usize]
    } else {
        c
    }
}

extern "C" fn ctype_wchar_do_toupper_range(
    _this: *const DarwinCtypeWchar,
    mut low: *mut i32,
    high: *const i32,
) -> *const i32 {
    if low.is_null() || high.is_null() {
        return high;
    }
    unsafe {
        while (low as *const i32) < high {
            let ch = *low;
            if (ch as u32) < 256 {
                *low = DEFAULT_RUNE_LOCALE.mapupper[ch as usize];
            }
            low = low.add(1);
        }
    }
    high
}

extern "C" fn ctype_wchar_do_tolower_1(_this: *const DarwinCtypeWchar, c: i32) -> i32 {
    if (c as u32) < 256 {
        DEFAULT_RUNE_LOCALE.maplower[c as usize]
    } else {
        c
    }
}

extern "C" fn ctype_wchar_do_tolower_range(
    _this: *const DarwinCtypeWchar,
    mut low: *mut i32,
    high: *const i32,
) -> *const i32 {
    if low.is_null() || high.is_null() {
        return high;
    }
    unsafe {
        while (low as *const i32) < high {
            let ch = *low;
            if (ch as u32) < 256 {
                *low = DEFAULT_RUNE_LOCALE.maplower[ch as usize];
            }
            low = low.add(1);
        }
    }
    high
}

extern "C" fn ctype_wchar_do_widen_1(_this: *const DarwinCtypeWchar, c: c_char) -> i32 {
    c as u8 as i32
}

extern "C" fn ctype_wchar_do_widen_range(
    _this: *const DarwinCtypeWchar,
    mut low: *const c_char,
    high: *const c_char,
    mut to: *mut i32,
) -> *const c_char {
    if low.is_null() || high.is_null() || to.is_null() {
        return high;
    }
    unsafe {
        while low < high {
            *to = *low as u8 as i32;
            low = low.add(1);
            to = to.add(1);
        }
    }
    high
}

extern "C" fn ctype_wchar_do_narrow_1(
    _this: *const DarwinCtypeWchar,
    c: i32,
    dfault: c_char,
) -> c_char {
    if (c as u32) < 128 {
        c as u8 as c_char
    } else {
        dfault
    }
}

extern "C" fn ctype_wchar_do_narrow_range(
    _this: *const DarwinCtypeWchar,
    mut low: *const i32,
    high: *const i32,
    dfault: c_char,
    mut to: *mut c_char,
) -> *const i32 {
    if low.is_null() || high.is_null() || to.is_null() {
        return high;
    }
    unsafe {
        while low < high {
            let ch = *low;
            *to = if (ch as u32) < 128 {
                ch as u8 as c_char
            } else {
                dfault
            };
            low = low.add(1);
            to = to.add(1);
        }
    }
    high
}

static DARWIN_CTYPE_CHAR_VPTR: LazyLock<usize> = LazyLock::new(|| {
    let vt: Box<[usize; 13]> = Box::new([
        0,
        HOST_CTYPE_CHAR_TI.load(Ordering::Acquire),
        ctype_noop_dtor as *const () as usize,
        ctype_noop_dtor as *const () as usize,
        ctype_noop_dtor as *const () as usize,
        ctype_char_do_toupper_1 as *const () as usize,
        ctype_char_do_toupper_range as *const () as usize,
        ctype_char_do_tolower_1 as *const () as usize,
        ctype_char_do_tolower_range as *const () as usize,
        ctype_char_do_widen_1 as *const () as usize,
        ctype_char_do_widen_range as *const () as usize,
        ctype_char_do_narrow_1 as *const () as usize,
        ctype_char_do_narrow_range as *const () as usize,
    ]);
    let leaked: &'static [usize; 13] = Box::leak(vt);
    unsafe { leaked.as_ptr().add(2) as usize }
});

static DARWIN_CTYPE_WCHAR_VPTR: LazyLock<usize> = LazyLock::new(|| {
    let vt: Box<[usize; 17]> = Box::new([
        0,
        HOST_CTYPE_WCHAR_TI.load(Ordering::Acquire),
        ctype_noop_dtor as *const () as usize,
        ctype_noop_dtor as *const () as usize,
        ctype_noop_dtor as *const () as usize,
        ctype_wchar_do_is_1 as *const () as usize,
        ctype_wchar_do_is_range as *const () as usize,
        ctype_wchar_do_scan_is as *const () as usize,
        ctype_wchar_do_scan_not as *const () as usize,
        ctype_wchar_do_toupper_1 as *const () as usize,
        ctype_wchar_do_toupper_range as *const () as usize,
        ctype_wchar_do_tolower_1 as *const () as usize,
        ctype_wchar_do_tolower_range as *const () as usize,
        ctype_wchar_do_widen_1 as *const () as usize,
        ctype_wchar_do_widen_range as *const () as usize,
        ctype_wchar_do_narrow_1 as *const () as usize,
        ctype_wchar_do_narrow_range as *const () as usize,
    ]);
    let leaked: &'static [usize; 17] = Box::leak(vt);
    unsafe { leaked.as_ptr().add(2) as usize }
});

static DARWIN_CTYPE_CHAR_SINGLETON: LazyLock<usize> = LazyLock::new(|| {
    let facet = Box::new(DarwinCtypeChar {
        vptr: *DARWIN_CTYPE_CHAR_VPTR as *const usize,
        shared_owners: 1_000_000_000,
        tab: DEFAULT_RUNE_LOCALE.runetype.as_ptr(),
        del: false,
    });
    Box::into_raw(facet) as usize
});

static DARWIN_CTYPE_WCHAR_SINGLETON: LazyLock<usize> = LazyLock::new(|| {
    let facet = Box::new(DarwinCtypeWchar {
        vptr: *DARWIN_CTYPE_WCHAR_VPTR as *const usize,
        shared_owners: 1_000_000_000,
    });
    Box::into_raw(facet) as usize
});

pub extern "C" fn darwin_ctype_char_classic_table() -> *const u32 {
    DEFAULT_RUNE_LOCALE.runetype.as_ptr()
}

pub extern "C" fn darwin_ctype_char_ctor(
    this: *mut DarwinCtypeChar,
    tab: *const u32,
    del: bool,
    refs: usize,
) {
    if this.is_null() {
        return;
    }
    let has_custom = !tab.is_null();
    unsafe {
        (*this).vptr = *DARWIN_CTYPE_CHAR_VPTR as *const usize;
        (*this).shared_owners = refs.wrapping_sub(1) as isize;
        (*this).tab = if has_custom {
            tab
        } else {
            DEFAULT_RUNE_LOCALE.runetype.as_ptr()
        };
        (*this).del = del && has_custom;
    }
}

pub extern "C" fn darwin_locale_use_facet(loc: *const c_void, id: *mut c_void) -> *const c_void {
    let id_addr = id as usize;
    if id_addr != 0 {
        if id_addr == HOST_CTYPE_CHAR_ID.load(Ordering::Acquire) {
            return *DARWIN_CTYPE_CHAR_SINGLETON as *const c_void;
        }
        if id_addr == HOST_CTYPE_WCHAR_ID.load(Ordering::Acquire) {
            return *DARWIN_CTYPE_WCHAR_SINGLETON as *const c_void;
        }
    }
    let host_fn = HOST_USE_FACET.load(Ordering::Acquire);
    if host_fn != 0 {
        let f: extern "C" fn(*const c_void, *mut c_void) -> *const c_void =
            unsafe { core::mem::transmute(host_fn) };
        f(loc, id)
    } else {
        core::ptr::null()
    }
}

// ============================================================================
// Darwin `std::__1::__assoc_sub_state`, `future<void>`, `promise<void>`, `shared_future<void>`
// ============================================================================

const ASSOC_CONSTRUCTED: u32 = 1;
const ASSOC_FUTURE_ATTACHED: u32 = 2;
const ASSOC_READY: u32 = 4;
const ASSOC_DEFERRED: u32 = 8;

/// Darwin `std::__1::__assoc_sub_state` layout (144 = `0x90` bytes).
#[repr(C, align(8))]
pub struct DarwinAssocSubState {
    pub vtable: *const usize,
    pub shared_owners: AtomicI64,
    pub exception: *mut c_void,
    pub mut_: [u8; 64],
    pub cv_: [u8; 48],
    pub state: u32,
    pub _pad: u32,
}

#[repr(C)]
pub struct DarwinUniqueLock {
    pub mutex: *mut c_void,
    pub owns: u8,
}

#[repr(C)]
pub struct DarwinFutureVoid {
    pub state: *mut DarwinAssocSubState,
}

const _: () = {
    assert!(core::mem::size_of::<DarwinAssocSubState>() == 0x90);
    assert!(core::mem::offset_of!(DarwinAssocSubState, vtable) == 0x00);
    assert!(core::mem::offset_of!(DarwinAssocSubState, shared_owners) == 0x08);
    assert!(core::mem::offset_of!(DarwinAssocSubState, exception) == 0x10);
    assert!(core::mem::offset_of!(DarwinAssocSubState, mut_) == 0x18);
    assert!(core::mem::offset_of!(DarwinAssocSubState, cv_) == 0x58);
    assert!(core::mem::offset_of!(DarwinAssocSubState, state) == 0x88);
};

#[inline]
unsafe fn assoc_ptrs(this: *mut DarwinAssocSubState) -> (*mut c_void, *mut c_void) {
    unsafe {
        (
            (*this).mut_.as_mut_ptr() as *mut c_void,
            (*this).cv_.as_mut_ptr() as *mut c_void,
        )
    }
}

#[inline]
unsafe fn assoc_add_shared(this: *mut DarwinAssocSubState) {
    unsafe {
        (*this).shared_owners.fetch_add(1, Ordering::Relaxed);
    }
}

#[inline]
unsafe fn assoc_release_shared(this: *mut DarwinAssocSubState) {
    if this.is_null() {
        return;
    }
    unsafe {
        if (*this).shared_owners.fetch_sub(1, Ordering::AcqRel) == 0 {
            let vt = (*this).vtable;
            if !vt.is_null() {
                let on_zero: extern "C" fn(*mut c_void) = core::mem::transmute(*vt.add(2));
                on_zero(this as *mut c_void);
            }
        }
    }
}

extern "C" fn darwin_assoc_vtable_d1(this: *mut DarwinAssocSubState) {
    if this.is_null() {
        return;
    }
    unsafe {
        let (mut_ptr, cv_ptr) = assoc_ptrs(this);
        let _ = darwin_pthread_cond_destroy(cv_ptr);
        let _ = darwin_pthread_mutex_destroy(mut_ptr);
    }
}

extern "C" fn darwin_assoc_vtable_d0(this: *mut DarwinAssocSubState) {
    if this.is_null() {
        return;
    }
    darwin_assoc_vtable_d1(this);
    unsafe {
        drop(Box::from_raw(this));
    }
}

struct SyncVtable([extern "C" fn(*mut DarwinAssocSubState); 4]);
unsafe impl Sync for SyncVtable {}

static DARWIN_ASSOC_VTABLE: SyncVtable = SyncVtable([
    darwin_assoc_vtable_d1,
    darwin_assoc_vtable_d0,
    darwin_cpp_assoc_on_zero_shared,
    darwin_cpp_assoc_execute,
]);

pub extern "C" fn darwin_cpp_assoc_on_zero_shared(this: *mut DarwinAssocSubState) {
    if this.is_null() {
        return;
    }
    unsafe {
        let vt = (*this).vtable;
        if !vt.is_null() {
            let del_dtor: extern "C" fn(*mut c_void) = core::mem::transmute(*vt.add(1));
            del_dtor(this as *mut c_void);
        }
    }
}

pub extern "C" fn darwin_cpp_assoc_execute(_this: *mut DarwinAssocSubState) {}

pub extern "C" fn darwin_cpp_assoc_sub_wait(
    this: *mut DarwinAssocSubState,
    lk: *mut DarwinUniqueLock,
) {
    if this.is_null() || lk.is_null() {
        return;
    }
    unsafe {
        let (_, cv_ptr) = assoc_ptrs(this);
        while ((*this).state & ASSOC_READY) == 0 {
            if ((*this).state & ASSOC_DEFERRED) != 0 {
                (*this).state &= !(ASSOC_READY | ASSOC_DEFERRED);
                if (*lk).owns != 0 {
                    let _ = darwin_pthread_mutex_unlock((*lk).mutex);
                    (*lk).owns = 0;
                }
                let vt = (*this).vtable;
                if !vt.is_null() {
                    let exec_fn: extern "C" fn(*mut c_void) = core::mem::transmute(*vt.add(3));
                    exec_fn(this as *mut c_void);
                }
                return;
            }
            if darwin_pthread_cond_wait(cv_ptr, (*lk).mutex) != 0 {
                return;
            }
        }
    }
}

pub extern "C" fn darwin_cpp_assoc_wait(this: *mut DarwinAssocSubState) {
    if this.is_null() {
        return;
    }
    unsafe {
        let (mut_ptr, _) = assoc_ptrs(this);
        if darwin_pthread_mutex_lock(mut_ptr) != 0 {
            return;
        }
        let mut lk = DarwinUniqueLock {
            mutex: mut_ptr,
            owns: 1,
        };
        darwin_cpp_assoc_sub_wait(this, &raw mut lk);
        if lk.owns != 0 {
            let _ = darwin_pthread_mutex_unlock(lk.mutex);
        }
    }
}

pub extern "C" fn darwin_cpp_assoc_copy(this: *mut DarwinAssocSubState) {
    if this.is_null() {
        return;
    }
    darwin_cpp_assoc_wait(this);
    unsafe {
        if !(*this).exception.is_null() {
            eprintln!("[macrun-libcxx] warning: __assoc_sub_state::copy observed non-null exception_ptr");
        }
    }
}

pub extern "C" fn darwin_cpp_assoc_set_value(this: *mut DarwinAssocSubState) {
    if this.is_null() {
        return;
    }
    unsafe {
        let (mut_ptr, cv_ptr) = assoc_ptrs(this);
        if darwin_pthread_mutex_lock(mut_ptr) != 0 {
            return;
        }
        (*this).state |= ASSOC_CONSTRUCTED | ASSOC_READY;
        let _ = darwin_pthread_cond_broadcast(cv_ptr);
        let _ = darwin_pthread_mutex_unlock(mut_ptr);
    }
}

pub extern "C" fn darwin_cpp_assoc_make_ready(this: *mut DarwinAssocSubState) {
    if this.is_null() {
        return;
    }
    unsafe {
        let (mut_ptr, cv_ptr) = assoc_ptrs(this);
        if darwin_pthread_mutex_lock(mut_ptr) != 0 {
            return;
        }
        (*this).state |= ASSOC_READY;
        let _ = darwin_pthread_cond_broadcast(cv_ptr);
        let _ = darwin_pthread_mutex_unlock(mut_ptr);
    }
}

pub extern "C" fn darwin_cpp_assoc_set_exception(
    this: *mut DarwinAssocSubState,
    exc: *mut c_void,
) {
    if this.is_null() {
        return;
    }
    unsafe {
        let (mut_ptr, cv_ptr) = assoc_ptrs(this);
        if darwin_pthread_mutex_lock(mut_ptr) != 0 {
            return;
        }
        (*this).exception = exc;
        (*this).state |= ASSOC_READY;
        let _ = darwin_pthread_cond_broadcast(cv_ptr);
        let _ = darwin_pthread_mutex_unlock(mut_ptr);
    }
}

pub extern "C" fn darwin_cpp_future_void_ctor(
    this: *mut DarwinFutureVoid,
    st: *mut DarwinAssocSubState,
) {
    if this.is_null() {
        return;
    }
    unsafe {
        (*this).state = st;
        if !st.is_null() {
            let (mut_ptr, _) = assoc_ptrs(st);
            if darwin_pthread_mutex_lock(mut_ptr) == 0 {
                (*st).state |= ASSOC_FUTURE_ATTACHED;
                assoc_add_shared(st);
                let _ = darwin_pthread_mutex_unlock(mut_ptr);
            }
        }
    }
}

pub extern "C" fn darwin_cpp_future_void_dtor(this: *mut DarwinFutureVoid) {
    if this.is_null() {
        return;
    }
    unsafe {
        let st = (*this).state;
        (*this).state = core::ptr::null_mut();
        assoc_release_shared(st);
    }
}

pub extern "C" fn darwin_cpp_future_void_get(this: *mut DarwinFutureVoid) {
    if this.is_null() {
        return;
    }
    unsafe {
        let st = (*this).state;
        (*this).state = core::ptr::null_mut();
        if !st.is_null() {
            darwin_cpp_assoc_copy(st);
            assoc_release_shared(st);
        }
    }
}

pub extern "C" fn darwin_cpp_promise_void_ctor(this: *mut DarwinFutureVoid) {
    if this.is_null() {
        return;
    }
    let st = Box::into_raw(Box::new(DarwinAssocSubState {
        vtable: DARWIN_ASSOC_VTABLE.0.as_ptr() as *const usize,
        shared_owners: AtomicI64::new(0),
        exception: core::ptr::null_mut(),
        mut_: [0u8; 64],
        cv_: [0u8; 48],
        state: 0,
        _pad: 0,
    }));
    unsafe {
        let (mut_ptr, cv_ptr) = assoc_ptrs(st);
        let _ = darwin_pthread_mutex_init(mut_ptr, core::ptr::null());
        let _ = darwin_pthread_cond_init(cv_ptr, core::ptr::null());
        (*this).state = st;
    }
}

pub extern "C" fn darwin_cpp_promise_void_dtor(this: *mut DarwinFutureVoid) {
    if this.is_null() {
        return;
    }
    unsafe {
        let st = (*this).state;
        (*this).state = core::ptr::null_mut();
        if !st.is_null() {
            let (mut_ptr, cv_ptr) = assoc_ptrs(st);
            if darwin_pthread_mutex_lock(mut_ptr) == 0 {
                if ((*st).state & ASSOC_READY) == 0 {
                    (*st).state |= ASSOC_READY;
                    let _ = darwin_pthread_cond_broadcast(cv_ptr);
                }
                let _ = darwin_pthread_mutex_unlock(mut_ptr);
            }
            assoc_release_shared(st);
        }
    }
}

pub extern "C" fn darwin_cpp_promise_void_get_future(
    this: *mut DarwinFutureVoid,
) -> *mut DarwinAssocSubState {
    if this.is_null() {
        return core::ptr::null_mut();
    }
    unsafe {
        let st = (*this).state;
        if !st.is_null() {
            let (mut_ptr, _) = assoc_ptrs(st);
            if darwin_pthread_mutex_lock(mut_ptr) == 0 {
                (*st).state |= ASSOC_FUTURE_ATTACHED;
                assoc_add_shared(st);
                let _ = darwin_pthread_mutex_unlock(mut_ptr);
            }
        }
        st
    }
}

pub extern "C" fn darwin_cpp_promise_void_set_value(this: *mut DarwinFutureVoid) {
    if this.is_null() {
        return;
    }
    unsafe {
        darwin_cpp_assoc_set_value((*this).state);
    }
}

pub extern "C" fn darwin_cpp_promise_void_set_exception(
    this: *mut DarwinFutureVoid,
    exc: *mut c_void,
) {
    if this.is_null() {
        return;
    }
    unsafe {
        darwin_cpp_assoc_set_exception((*this).state, exc);
    }
}

pub extern "C" fn darwin_cpp_shared_future_void_dtor(this: *mut DarwinFutureVoid) {
    darwin_cpp_future_void_dtor(this);
}

pub extern "C" fn darwin_cpp_shared_future_void_assign(
    this: *mut DarwinFutureVoid,
    other: *const DarwinFutureVoid,
) -> *mut DarwinFutureVoid {
    if this.is_null() || other.is_null() {
        return this;
    }
    unsafe {
        let new_st = (*other).state;
        if !new_st.is_null() {
            assoc_add_shared(new_st);
        }
        let old_st = (*this).state;
        (*this).state = new_st;
        assoc_release_shared(old_st);
    }
    this
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn null_pointers_are_safe() {
        darwin_cpp_shared_mutex_init(core::ptr::null_mut());
        darwin_cpp_shared_mutex_lock(core::ptr::null_mut());
        assert!(!darwin_cpp_shared_mutex_try_lock(core::ptr::null_mut()));
        darwin_cpp_shared_mutex_unlock(core::ptr::null_mut());
        darwin_cpp_shared_mutex_lock_shared(core::ptr::null_mut());
        assert!(!darwin_cpp_shared_mutex_try_lock_shared(core::ptr::null_mut()));
        darwin_cpp_shared_mutex_unlock_shared(core::ptr::null_mut());

        darwin_cpp_timed_mutex_init(core::ptr::null_mut());
        darwin_cpp_timed_mutex_lock(core::ptr::null_mut());
        assert!(!darwin_cpp_timed_mutex_try_lock(core::ptr::null_mut()));
        darwin_cpp_timed_mutex_unlock(core::ptr::null_mut());
        darwin_cpp_timed_mutex_destroy(core::ptr::null_mut());

        darwin_cpp_recursive_timed_mutex_init(core::ptr::null_mut());
        darwin_cpp_recursive_timed_mutex_lock(core::ptr::null_mut());
        assert!(!darwin_cpp_recursive_timed_mutex_try_lock(core::ptr::null_mut()));
        darwin_cpp_recursive_timed_mutex_unlock(core::ptr::null_mut());
        darwin_cpp_recursive_timed_mutex_destroy(core::ptr::null_mut());
    }

    #[test]
    fn shared_mutex_dirty_buffer_init_and_inline_destroy() {
        let mut raw = core::mem::MaybeUninit::<DarwinSharedMutexBase>::uninit();
        let ptr = raw.as_mut_ptr();
        unsafe {
            core::ptr::write_bytes(
                ptr as *mut u8,
                0xff,
                core::mem::size_of::<DarwinSharedMutexBase>(),
            );
        }
        darwin_cpp_shared_mutex_init(ptr);
        darwin_cpp_shared_mutex_lock_shared(ptr);
        assert!(!darwin_cpp_shared_mutex_try_lock(ptr));
        assert!(darwin_cpp_shared_mutex_try_lock_shared(ptr));
        darwin_cpp_shared_mutex_unlock_shared(ptr);
        darwin_cpp_shared_mutex_unlock_shared(ptr);
        assert!(darwin_cpp_shared_mutex_try_lock(ptr));
        darwin_cpp_shared_mutex_unlock(ptr);
        unsafe {
            assert_eq!(darwin_pthread_cond_destroy((*ptr).gate2.as_mut_ptr() as *mut c_void), 0);
            assert_eq!(darwin_pthread_cond_destroy((*ptr).gate1.as_mut_ptr() as *mut c_void), 0);
            assert_eq!(darwin_pthread_mutex_destroy((*ptr).mut_.as_mut_ptr() as *mut c_void), 0);
        }
    }

    #[test]
    fn timed_and_recursive_timed_mutex_smoke() {
        let mut tm = core::mem::MaybeUninit::<DarwinTimedMutex>::uninit();
        let tm_ptr = tm.as_mut_ptr();
        unsafe {
            core::ptr::write_bytes(tm_ptr as *mut u8, 0x55, core::mem::size_of::<DarwinTimedMutex>());
        }
        darwin_cpp_timed_mutex_init(tm_ptr);
        assert!(darwin_cpp_timed_mutex_try_lock(tm_ptr));
        assert!(!darwin_cpp_timed_mutex_try_lock(tm_ptr));
        darwin_cpp_timed_mutex_unlock(tm_ptr);
        darwin_cpp_timed_mutex_lock(tm_ptr);
        darwin_cpp_timed_mutex_unlock(tm_ptr);
        darwin_cpp_timed_mutex_destroy(tm_ptr);

        let mut rtm = core::mem::MaybeUninit::<DarwinRecursiveTimedMutex>::uninit();
        let rtm_ptr = rtm.as_mut_ptr();
        unsafe {
            core::ptr::write_bytes(
                rtm_ptr as *mut u8,
                0xaa,
                core::mem::size_of::<DarwinRecursiveTimedMutex>(),
            );
        }
        darwin_cpp_recursive_timed_mutex_init(rtm_ptr);
        darwin_cpp_recursive_timed_mutex_lock(rtm_ptr);
        assert!(darwin_cpp_recursive_timed_mutex_try_lock(rtm_ptr));
        darwin_cpp_recursive_timed_mutex_lock(rtm_ptr);
        unsafe {
            assert_eq!((*rtm_ptr).count_, 3);
        }
        darwin_cpp_recursive_timed_mutex_unlock(rtm_ptr);
        darwin_cpp_recursive_timed_mutex_unlock(rtm_ptr);
        darwin_cpp_recursive_timed_mutex_unlock(rtm_ptr);
        unsafe {
            assert_eq!((*rtm_ptr).count_, 0);
        }
        darwin_cpp_recursive_timed_mutex_destroy(rtm_ptr);
    }

    #[test]
    fn promise_future_void_and_darwin_offset_sub_wait() {
        // 1. promise<void> / future<void> cross-thread signaling & refcount cleanup
        let mut prom = DarwinFutureVoid {
            state: core::ptr::null_mut(),
        };
        darwin_cpp_promise_void_ctor(&raw mut prom);
        let fut_state = darwin_cpp_promise_void_get_future(&raw mut prom);
        assert!(!fut_state.is_null());
        let mut fut = DarwinFutureVoid { state: fut_state };

        let prom_addr = prom.state as usize;
        let producer = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(15));
            let mut p = DarwinFutureVoid {
                state: prom_addr as *mut DarwinAssocSubState,
            };
            darwin_cpp_promise_void_set_value(&raw mut p);
            darwin_cpp_promise_void_dtor(&raw mut p);
        });
        darwin_cpp_future_void_get(&raw mut fut);
        producer.join().unwrap();

        // 2. Direct Darwin-offset state mutation (+0x88 state, +0x58 cv_) wakes __sub_wait
        let raw = Box::into_raw(Box::new(DarwinAssocSubState {
            vtable: DARWIN_ASSOC_VTABLE.0.as_ptr() as *const usize,
            shared_owners: AtomicI64::new(0),
            exception: core::ptr::null_mut(),
            mut_: [0u8; 64],
            cv_: [0u8; 48],
            state: 0,
            _pad: 0,
        }));
        unsafe {
            let (mut_ptr, cv_ptr) = assoc_ptrs(raw);
            assert_eq!(darwin_pthread_mutex_init(mut_ptr, core::ptr::null()), 0);
            assert_eq!(darwin_pthread_cond_init(cv_ptr, core::ptr::null()), 0);
        }
        let raw_addr = raw as usize;
        let waker = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(15));
            let base = raw_addr as *mut u8;
            unsafe {
                let mut_ptr = base.add(0x18) as *mut c_void;
                let cv_ptr = base.add(0x58) as *mut c_void;
                let state_ptr = base.add(0x88) as *mut u32;
                assert_eq!(darwin_pthread_mutex_lock(mut_ptr), 0);
                *state_ptr |= ASSOC_CONSTRUCTED | ASSOC_READY;
                assert_eq!(darwin_pthread_cond_broadcast(cv_ptr), 0);
                assert_eq!(darwin_pthread_mutex_unlock(mut_ptr), 0);
            }
        });
        unsafe {
            let (mut_ptr, _) = assoc_ptrs(raw);
            assert_eq!(darwin_pthread_mutex_lock(mut_ptr), 0);
            let mut lk = DarwinUniqueLock {
                mutex: mut_ptr,
                owns: 1,
            };
            darwin_cpp_assoc_sub_wait(raw, &raw mut lk);
            if lk.owns != 0 {
                assert_eq!(darwin_pthread_mutex_unlock(lk.mutex), 0);
            }
            assert_ne!((*raw).state & ASSOC_READY, 0);
            assoc_release_shared(raw);
        }
        waker.join().unwrap();
    }

    #[test]
    fn darwin_ctype_char_and_wchar_facets_use_4byte_darwin_masks() {
        let _resolver = crate::resolver::LibSystemResolver::new();
        let char_id = HOST_CTYPE_CHAR_ID.load(Ordering::Acquire);
        let wchar_id = HOST_CTYPE_WCHAR_ID.load(Ordering::Acquire);
        assert_ne!(char_id, 0, "HOST_CTYPE_CHAR_ID should resolve from libc++.so.1");
        assert_ne!(wchar_id, 0, "HOST_CTYPE_WCHAR_ID should resolve from libc++.so.1");

        let cfacet = darwin_locale_use_facet(core::ptr::null(), char_id as *mut c_void)
            as *const DarwinCtypeChar;
        assert!(!cfacet.is_null());
        unsafe {
            let tab = (*cfacet).tab as *const u8;
            // Darwin inline regex checks `[tab + ch*4 + 1] & 0x05` (alpha | digit = 0x0500)
            assert_eq!(*tab.add(b'.' as usize * 4 + 1) & 0x05, 0);
            assert_eq!(*tab.add(b'+' as usize * 4 + 1) & 0x05, 0);
            assert_ne!(*tab.add(b'a' as usize * 4 + 1) & 0x05, 0);
            assert_ne!(*tab.add(b'0' as usize * 4 + 1) & 0x05, 0);
            assert_eq!(ctype_char_do_toupper_1(cfacet, b'z' as c_char), b'Z' as c_char);
            assert_eq!(ctype_char_do_tolower_1(cfacet, b'A' as c_char), b'a' as c_char);
            // High-bit byte (>= 0x80) must not panic / sign-extend
            let _ = ctype_char_do_toupper_1(cfacet, 0x80u8 as c_char);
            let _ = ctype_char_do_tolower_1(cfacet, 0xffu8 as c_char);
        }

        let wfacet = darwin_locale_use_facet(core::ptr::null(), wchar_id as *mut c_void)
            as *const DarwinCtypeWchar;
        assert!(!wfacet.is_null());
        let src: [i32; 3] = [b'.' as i32, b'0' as i32, b'A' as i32];
        let mut masks: [u32; 3] = [0xdead_beef; 3];
        let end = ctype_wchar_do_is_range(
            wfacet,
            src.as_ptr(),
            unsafe { src.as_ptr().add(3) },
            masks.as_mut_ptr(),
        );
        assert_eq!(end, unsafe { src.as_ptr().add(3) });
        assert_eq!(masks[0] & 0x0500, 0);
        assert_ne!(masks[1] & 0x0500, 0);
        assert_ne!(masks[2] & 0x0500, 0);
        assert_eq!(ctype_wchar_do_toupper_1(wfacet, b'm' as i32), b'M' as i32);
        assert_eq!(ctype_wchar_do_tolower_1(wfacet, b'M' as i32), b'm' as i32);

        // Verify classic_table and ctor
        assert_eq!(darwin_ctype_char_classic_table(), DEFAULT_RUNE_LOCALE.runetype.as_ptr());
        let mut custom = DarwinCtypeChar {
            vptr: core::ptr::null(),
            shared_owners: 0,
            tab: core::ptr::null(),
            del: true,
        };
        darwin_ctype_char_ctor(&raw mut custom, core::ptr::null(), true, 1);
        assert_eq!(custom.tab, DEFAULT_RUNE_LOCALE.runetype.as_ptr());
        assert!(!custom.del);
        assert_eq!(custom.shared_owners, 0);
    }
}
