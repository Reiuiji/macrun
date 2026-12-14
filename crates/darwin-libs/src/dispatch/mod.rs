//! `libdispatch` (GCD), `CommonCrypto` RNG, and Itanium C++ ABI runtime helpers.

use std::cell::Cell;
use std::collections::{HashMap, VecDeque};
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use darwin_abi::stat::Timespec;
use darwin_sys::linux::{
    NR_KILL, NR_WRITE, decode_linux_ret, raw_syscall2, raw_syscall3,
};

#[link(name = "c")]
unsafe extern "C" {
    fn malloc(size: usize) -> *mut c_void;
    fn calloc(nmemb: usize, size: usize) -> *mut c_void;
    fn free(ptr: *mut c_void);
    fn aligned_alloc(alignment: usize, size: usize) -> *mut c_void;

    fn epoll_create1(flags: c_int) -> c_int;
    fn epoll_ctl(epfd: c_int, op: c_int, fd: c_int, event: *mut EpollEvent) -> c_int;
    fn epoll_wait(epfd: c_int, events: *mut EpollEvent, maxevents: c_int, timeout: c_int) -> c_int;
    fn eventfd(initval: u32, flags: c_int) -> c_int;
    fn timerfd_create(clockid: c_int, flags: c_int) -> c_int;
    fn timerfd_settime(
        fd: c_int,
        flags: c_int,
        new_value: *const ITimerSpec,
        old_value: *mut ITimerSpec,
    ) -> c_int;
    fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;
    fn close(fd: c_int) -> c_int;
    fn ioctl(fd: c_int, request: usize, ...) -> c_int;
    fn clock_gettime(clk_id: c_int, tp: *mut Timespec) -> c_int;
}

const EPOLLIN: u32 = 0x001;
const EPOLLOUT: u32 = 0x004;
const EPOLLERR: u32 = 0x008;
const EPOLLHUP: u32 = 0x010;
const EPOLLONESHOT: u32 = 1 << 30;
const EPOLL_CTL_ADD: c_int = 1;
const EPOLL_CTL_DEL: c_int = 2;
const EPOLL_CTL_MOD: c_int = 3;
const EPOLL_CLOEXEC: c_int = 0o2000000;
const EFD_CLOEXEC: c_int = 0o2000000;
const EFD_NONBLOCK: c_int = 0o4000;
const TFD_NONBLOCK: c_int = 0o4000;
const TFD_CLOEXEC: c_int = 0o2000000;
const CLOCK_REALTIME: c_int = 0;
const CLOCK_MONOTONIC: c_int = 1;
const NR_PIDFD_OPEN: u64 = 434;
const LINUX_ESRCH: i32 = 3;
const FIONREAD: usize = 0x541b;
const DISPATCH_PROC_EXIT: usize = 0x8000_0000;
const WALLTIME_THRESHOLD_NS: u64 = 1_000_000_000_000_000_000;

#[cfg_attr(target_arch = "x86_64", repr(C, packed))]
#[cfg_attr(not(target_arch = "x86_64"), repr(C))]
#[derive(Clone, Copy, Default)]
struct EpollEvent {
    events: u32,
    data: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct ITimerSpec {
    it_interval: Timespec,
    it_value: Timespec,
}


mod blocks;
mod model;
mod queue_api;
mod source_reactor;
mod cxx_abi;

#[cfg(test)]
mod tests;

pub use blocks::*;
pub use model::*;
pub use queue_api::*;
pub use source_reactor::*;
pub use cxx_abi::*;

pub fn register_symbols(s: &mut HashMap<&'static str, usize>) {
    macro_rules! reg {
        ($name:expr, $ptr:expr) => {
            s.insert($name, $ptr as *const () as usize);
        };
    }

    // GCD / CommonCrypto
    reg!("__dispatch_main_q", &raw const DISPATCH_MAIN_Q);
    reg!("__dispatch_queue_attr_concurrent", &raw const DISPATCH_QUEUE_ATTR_CONCURRENT);
    reg!("__dispatch_source_type_timer", &raw const DISPATCH_SOURCE_TYPE_TIMER);
    reg!("__dispatch_source_type_read", &raw const DISPATCH_SOURCE_TYPE_READ);
    reg!("__dispatch_source_type_write", &raw const DISPATCH_SOURCE_TYPE_WRITE);
    reg!("__dispatch_source_type_vnode", &raw const DISPATCH_SOURCE_TYPE_VNODE);
    reg!("__dispatch_source_type_signal", &raw const DISPATCH_SOURCE_TYPE_SIGNAL);
    reg!("__dispatch_source_type_data_add", &raw const DISPATCH_SOURCE_TYPE_DATA_ADD);
    reg!("__dispatch_source_type_mach_recv", &raw const DISPATCH_SOURCE_TYPE_MACH_RECV);
    reg!("__dispatch_source_type_memorypressure", &raw const DISPATCH_SOURCE_TYPE_MEMORYPRESSURE);
    reg!("__dispatch_source_type_proc", &raw const DISPATCH_SOURCE_TYPE_PROC);
    reg!("_dispatch_once", dispatch_once);
    reg!("_dispatch_once_f", dispatch_once_f);
    reg!("_dispatch_main", dispatch_main);
    reg!("_dispatch_get_global_queue", dispatch_get_global_queue);
    reg!("_dispatch_get_current_queue", dispatch_get_current_queue);
    reg!("_dispatch_queue_create", dispatch_queue_create);
    reg!("_dispatch_queue_create_with_target", dispatch_queue_create_with_target);
    reg!("_dispatch_queue_get_label", dispatch_queue_get_label);
    reg!("_dispatch_queue_attr_make_with_qos_class", dispatch_queue_attr_make);
    reg!("_dispatch_queue_attr_make_with_autorelease_frequency", dispatch_queue_attr_make);
    reg!("_dispatch_set_target_queue", dispatch_set_target_queue);
    reg!("_dispatch_sync", dispatch_sync);
    reg!("_dispatch_sync_f", dispatch_sync_f);
    reg!("_dispatch_async", dispatch_async);
    reg!("_dispatch_async_f", dispatch_async_f);
    reg!("_dispatch_barrier_async", dispatch_async);
    reg!("_dispatch_barrier_async_f", dispatch_async_f);
    reg!("_dispatch_barrier_sync", dispatch_sync);
    reg!("_dispatch_barrier_sync_f", dispatch_sync_f);
    reg!("_dispatch_after", dispatch_after);
    reg!("_dispatch_after_f", dispatch_after_f);
    reg!("_dispatch_time", dispatch_time);
    reg!("_dispatch_walltime", dispatch_walltime);
    reg!("_dispatch_semaphore_create", dispatch_semaphore_create);
    reg!("_dispatch_semaphore_wait", dispatch_semaphore_wait);
    reg!("_dispatch_semaphore_signal", dispatch_semaphore_signal);
    reg!("_dispatch_group_create", dispatch_group_create);
    reg!("_dispatch_group_enter", dispatch_group_enter);
    reg!("_dispatch_group_leave", dispatch_group_leave);
    reg!("_dispatch_group_wait", dispatch_group_wait);
    reg!("_dispatch_group_async", dispatch_group_async);
    reg!("_dispatch_group_async_f", dispatch_group_async_f);
    reg!("_dispatch_group_notify", dispatch_group_notify);
    reg!("_dispatch_group_notify_f", dispatch_group_notify_f);
    reg!("_dispatch_source_create", dispatch_source_create);
    reg!("_dispatch_source_merge_data", dispatch_source_merge_data);
    reg!("_dispatch_data_create", dispatch_data_create);
    reg!("_dispatch_data_get_size", dispatch_data_get_size);
    reg!("_dispatch_data_create_concat", dispatch_data_create_concat);
    reg!("_dispatch_data_create_map", dispatch_data_create_map);
    reg!("_dispatch_queue_set_specific", dispatch_queue_set_specific);
    reg!("_dispatch_queue_get_specific", dispatch_queue_get_specific);
    reg!("_dispatch_get_specific", dispatch_get_specific);
    reg!("_dispatch_apply", dispatch_apply);
    reg!("_dispatch_io_create", dispatch_io_create);
    reg!("_dispatch_io_get_descriptor", dispatch_io_get_descriptor);
    reg!("_dispatch_io_read", dispatch_io_read);
    reg!("_dispatch_io_write", dispatch_io_write);
    reg!("_dispatch_io_close", dispatch_io_close);
    reg!("_dispatch_source_set_event_handler", dispatch_source_set_event_handler);
    reg!("_dispatch_source_set_event_handler_f", dispatch_source_set_event_handler_f);
    reg!("_dispatch_source_set_cancel_handler", dispatch_source_set_cancel_handler);
    reg!("_dispatch_source_set_cancel_handler_f", dispatch_source_set_cancel_handler_f);
    reg!("_dispatch_source_set_registration_handler", dispatch_source_set_registration_handler);
    reg!("_dispatch_source_set_registration_handler_f", dispatch_source_set_registration_handler_f);
    reg!("_dispatch_source_set_timer", dispatch_source_set_timer);
    reg!("_dispatch_source_cancel", dispatch_source_cancel);
    reg!("_dispatch_source_testcancel", dispatch_source_testcancel);
    reg!("_dispatch_source_get_handle", dispatch_source_get_handle);
    reg!("_dispatch_source_get_data", dispatch_source_get_data);
    reg!("_dispatch_source_get_mask", dispatch_source_get_mask);
    reg!("_dispatch_resume", dispatch_resume);
    reg!("_dispatch_suspend", dispatch_suspend);
    reg!("_dispatch_set_context", dispatch_set_context);
    reg!("_dispatch_get_context", dispatch_get_context);
    reg!("_dispatch_set_finalizer_f", dispatch_set_finalizer_f);
    reg!("_dispatch_release", dispatch_release);
    reg!("_dispatch_retain", dispatch_retain);
    reg!("_atexit_b", atexit_b);
    reg!("__Block_copy", block_copy);
    reg!("__Block_release", block_release);
    reg!("_CCRandomGenerateBytes", cc_random_generate_bytes);
    reg!("__os_log_default", &raw const OS_LOG_DEFAULT);
    reg!("_os_log_create", os_log_create);
    reg!("__os_log_create", os_log_create);
    reg!("_os_log_type_enabled", os_log_type_enabled);
    reg!("__os_log_impl", os_log_noop);
    reg!("__os_log_internal", os_log_noop);
    reg!("__os_log_error_impl", os_log_noop);
    reg!("__os_log_fault_impl", os_log_noop);
    reg!("__os_log_debug_impl", os_log_noop);
    reg!("_os_release", dispatch_release);
    reg!("__os_activity_current", &raw const OS_ACTIVITY_CURRENT);
    reg!("__os_activity_create", os_activity_create);
    reg!("_os_activity_scope_enter", os_activity_scope_enter);
    reg!("_os_activity_scope_leave", os_activity_scope_leave);
    reg!("_os_signpost_enabled", os_signpost_enabled);
    reg!("__os_signpost_emit_with_name_impl", os_signpost_emit_with_name_impl);

    // C++ new / delete & guards
    reg!("__Znwm", cpp_new);
    reg!("__Znam", cpp_new);
    reg!("__ZnwmRKSt9nothrow_t", cpp_new);
    reg!("__ZnamRKSt9nothrow_t", cpp_new);
    reg!("__ZnwmSt11align_val_t", cpp_new_aligned);
    reg!("__ZnamSt11align_val_t", cpp_new_aligned);
    reg!("__ZdlPv", cpp_delete);
    reg!("__ZdlPvRKSt9nothrow_t", cpp_delete);
    reg!("__ZdaPv", cpp_delete);
    reg!("__ZdlPvm", cpp_delete_sized);
    reg!("__ZdaPvm", cpp_delete_sized);
    reg!("__ZdlPvSt11align_val_t", cpp_delete_aligned);
    reg!("__ZdaPvSt11align_val_t", cpp_delete_aligned);
    reg!("__ZdlPvmSt11align_val_t", cpp_delete_sized_aligned);
    reg!("__ZdaPvmSt11align_val_t", cpp_delete_sized_aligned);
    reg!("___cxa_guard_acquire", cxa_guard_acquire);
    reg!("___cxa_guard_release", cxa_guard_release);
    reg!("___cxa_guard_abort", cxa_guard_abort);
    reg!("___cxa_pure_virtual", cxa_pure_virtual);
    reg!("___cxa_deleted_virtual", cxa_pure_virtual);
}

