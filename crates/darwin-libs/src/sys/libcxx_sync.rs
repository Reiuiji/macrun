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
use std::ffi::{c_ulong, c_void};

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
}
