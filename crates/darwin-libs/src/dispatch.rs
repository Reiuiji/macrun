//! `libdispatch` (GCD), `CommonCrypto` RNG, and Itanium C++ ABI runtime helpers.

use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_void};
use std::sync::{Condvar, Mutex};
use std::sync::atomic::{AtomicIsize, Ordering};
use std::time::Duration;

unsafe extern "C" {
    fn malloc(size: usize) -> *mut c_void;
    fn calloc(nmemb: usize, size: usize) -> *mut c_void;
    fn free(ptr: *mut c_void);
    fn aligned_alloc(alignment: usize, size: usize) -> *mut c_void;
}

// ============================================================================
// libdispatch (Grand Central Dispatch) essentials
// ============================================================================

#[repr(C)]
struct BlockDescriptor {
    reserved: usize,
    size: usize,
}

#[repr(C)]
struct BlockLiteral {
    isa: *const c_void,
    flags: i32,
    reserved: i32,
    invoke: extern "C" fn(*mut c_void),
    descriptor: *const BlockDescriptor,
}

pub extern "C" fn dispatch_once_f(
    predicate: *mut AtomicIsize,
    context: *mut c_void,
    func: extern "C" fn(*mut c_void),
) {
    if predicate.is_null() {
        return;
    }
    let pred = unsafe { &*predicate };
    if pred.load(Ordering::Acquire) == -1 {
        return;
    }
    if pred
        .compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
    {
        func(context);
        pred.store(-1, Ordering::Release);
    } else {
        while pred.load(Ordering::Acquire) != -1 {
            std::hint::spin_loop();
        }
    }
}

pub extern "C" fn dispatch_once(predicate: *mut AtomicIsize, block: *mut c_void) {
    extern "C" fn invoke_block(ctx: *mut c_void) {
        if !ctx.is_null() {
            let b = unsafe { &*(ctx as *const BlockLiteral) };
            (b.invoke)(ctx);
        }
    }
    dispatch_once_f(predicate, block, invoke_block);
}

#[unsafe(no_mangle)]
pub static DISPATCH_MAIN_Q: [u64; 8] = [0; 8];
#[unsafe(no_mangle)]
pub static DISPATCH_QUEUE_ATTR_CONCURRENT: [u64; 4] = [0; 4];
#[unsafe(no_mangle)]
pub static DISPATCH_SOURCE_TYPE_TIMER: [u64; 4] = [0; 4];
#[unsafe(no_mangle)]
pub static DISPATCH_SOURCE_TYPE_READ: [u64; 4] = [0; 4];
#[unsafe(no_mangle)]
pub static DISPATCH_SOURCE_TYPE_WRITE: [u64; 4] = [0; 4];
#[unsafe(no_mangle)]
pub static DISPATCH_SOURCE_TYPE_VNODE: [u64; 4] = [0; 4];
#[unsafe(no_mangle)]
pub static DISPATCH_SOURCE_TYPE_SIGNAL: [u64; 4] = [0; 4];
#[unsafe(no_mangle)]
pub static DISPATCH_SOURCE_TYPE_DATA_ADD: [u64; 4] = [0; 4];
#[unsafe(no_mangle)]
pub static DISPATCH_SOURCE_TYPE_MACH_RECV: [u64; 4] = [0; 4];
#[unsafe(no_mangle)]
pub static DISPATCH_SOURCE_TYPE_MEMORYPRESSURE: [u64; 4] = [0; 4];
#[unsafe(no_mangle)]
pub static DISPATCH_SOURCE_TYPE_PROC: [u64; 4] = [0; 4];
#[unsafe(no_mangle)]
pub static OS_ACTIVITY_CURRENT: [u64; 4] = [0; 4];

struct DispatchQueue {
    label: String,
    ctx: usize,
}

struct DispatchSemaphore {
    count: Mutex<isize>,
    cvar: Condvar,
}

pub extern "C" fn dispatch_get_global_queue(_ident: isize, _flags: usize) -> *const c_void {
    (&raw const DISPATCH_MAIN_Q) as *const c_void
}

pub extern "C" fn dispatch_queue_create(
    label: *const c_char,
    _attr: *const c_void,
) -> *mut c_void {
    let name = if label.is_null() {
        "com.macrun.queue".to_string()
    } else {
        unsafe { std::ffi::CStr::from_ptr(label) }
            .to_string_lossy()
            .into_owned()
    };
    Box::into_raw(Box::new(DispatchQueue { label: name, ctx: 0 })) as *mut c_void
}

pub extern "C" fn dispatch_queue_get_label(queue: *const c_void) -> *const c_char {
    if queue.is_null() || queue == (&raw const DISPATCH_MAIN_Q) as *const c_void {
        return c"com.apple.main-thread".as_ptr();
    }
    let q = unsafe { &*(queue as *const DispatchQueue) };
    if q.label.is_empty() {
        c"com.macrun.queue".as_ptr()
    } else {
        std::ffi::CString::new(q.label.as_str())
            .map(|c| c.into_raw() as *const c_char)
            .unwrap_or(c"com.macrun.queue".as_ptr())
    }
}

pub extern "C" fn dispatch_queue_attr_make(_attr: *const c_void) -> *const c_void {
    core::ptr::null()
}

pub extern "C" fn dispatch_sync_f(
    _queue: *mut c_void,
    context: *mut c_void,
    func: extern "C" fn(*mut c_void),
) {
    func(context);
}

pub extern "C" fn dispatch_sync(_queue: *mut c_void, block: *mut c_void) {
    if !block.is_null() {
        let b = unsafe { &*(block as *const BlockLiteral) };
        (b.invoke)(block);
    }
}

pub extern "C" fn dispatch_async_f(
    _queue: *mut c_void,
    context: *mut c_void,
    func: extern "C" fn(*mut c_void),
) {
    // Execute inline to preserve caller thread %gs TSD and avoid dangling stack captures.
    func(context);
}

pub extern "C" fn dispatch_async(_queue: *mut c_void, block: *mut c_void) {
    if !block.is_null() {
        let b = unsafe { &*(block as *const BlockLiteral) };
        (b.invoke)(block);
    }
}

pub extern "C" fn dispatch_after_noop() {}

pub extern "C" fn dispatch_time(when: u64, delta: i64) -> u64 {
    if when == u64::MAX {
        return u64::MAX;
    }
    if delta >= 0 {
        when.saturating_add(delta as u64)
    } else {
        when.saturating_sub(delta.unsigned_abs())
    }
}

pub extern "C" fn dispatch_semaphore_create(value: isize) -> *mut c_void {
    if value < 0 {
        return core::ptr::null_mut();
    }
    Box::into_raw(Box::new(DispatchSemaphore {
        count: Mutex::new(value),
        cvar: Condvar::new(),
    })) as *mut c_void
}

pub extern "C" fn dispatch_semaphore_wait(dsema: *mut c_void, timeout: u64) -> isize {
    if dsema.is_null() {
        return 0;
    }
    let sem = unsafe { &*(dsema as *const DispatchSemaphore) };
    let mut guard = sem.count.lock().unwrap();
    if *guard > 0 {
        *guard -= 1;
        return 0;
    }
    if timeout == 0 {
        return 1; // timed out
    }
    if timeout == u64::MAX {
        while *guard <= 0 {
            guard = sem.cvar.wait(guard).unwrap();
        }
        *guard -= 1;
        return 0;
    }
    let wait_dur = Duration::from_nanos(timeout.min(1_000_000_000));
    let (mut g, res) = sem.cvar.wait_timeout(guard, wait_dur).unwrap();
    if *g > 0 {
        *g -= 1;
        0
    } else if res.timed_out() {
        1
    } else {
        1
    }
}

pub extern "C" fn dispatch_semaphore_signal(dsema: *mut c_void) -> isize {
    if dsema.is_null() {
        return 0;
    }
    let sem = unsafe { &*(dsema as *const DispatchSemaphore) };
    let mut guard = sem.count.lock().unwrap();
    *guard += 1;
    sem.cvar.notify_one();
    1
}

pub extern "C" fn dispatch_group_create() -> *mut c_void {
    Box::into_raw(Box::new(DispatchQueue {
        label: "group".to_string(),
        ctx: 0,
    })) as *mut c_void
}

pub extern "C" fn dispatch_group_wait(_group: *mut c_void, _timeout: u64) -> isize {
    0
}

pub extern "C" fn dispatch_source_create() -> *mut c_void {
    Box::into_raw(Box::new(DispatchQueue {
        label: "source".to_string(),
        ctx: 0,
    })) as *mut c_void
}

pub extern "C" fn dispatch_source_merge_data(_source: *mut c_void, _value: usize) {}

pub extern "C" fn dispatch_data_create(
    _buffer: *const c_void,
    _size: usize,
    _queue: *mut c_void,
    _destructor: *const c_void,
) -> *mut c_void {
    Box::into_raw(Box::new(DispatchQueue {
        label: "data".to_string(),
        ctx: 0,
    })) as *mut c_void
}

pub extern "C" fn dispatch_set_context(obj: *mut c_void, ctx: *mut c_void) {
    if !obj.is_null() && obj != (&raw const DISPATCH_MAIN_Q) as *mut c_void {
        let q = unsafe { &mut *(obj as *mut DispatchQueue) };
        q.ctx = ctx as usize;
    }
}

pub extern "C" fn dispatch_get_context(obj: *const c_void) -> *mut c_void {
    if !obj.is_null() && obj != (&raw const DISPATCH_MAIN_Q) as *const c_void {
        let q = unsafe { &*(obj as *const DispatchQueue) };
        return q.ctx as *mut c_void;
    }
    core::ptr::null_mut()
}

pub extern "C" fn atexit_b(_block: *const c_void) -> c_int {
    0
}

pub extern "C" fn block_copy(block: *mut c_void) -> *mut c_void {
    if block.is_null() {
        return core::ptr::null_mut();
    }
    const BLOCK_NEEDS_FREE: i32 = 1 << 24;
    const BLOCK_HAS_COPY_DISPOSE: i32 = 1 << 25;
    const BLOCK_IS_GLOBAL: i32 = 1 << 28;
    const BLOCK_IS_NOESCAPE: i32 = 1 << 23;

    let blk = unsafe { &*(block as *const BlockLiteral) };
    if (blk.flags & BLOCK_IS_GLOBAL) != 0 {
        return block;
    }
    if blk.descriptor.is_null() {
        return block;
    }
    let desc = unsafe { &*blk.descriptor };
    let size = desc.size;
    if !(32..=65536).contains(&size) {
        return block;
    }
    let heap = unsafe { calloc(1, size) };
    if heap.is_null() {
        return core::ptr::null_mut();
    }
    unsafe {
        core::ptr::copy_nonoverlapping(block as *const u8, heap as *mut u8, size);
        let hblk = &mut *(heap as *mut BlockLiteral);
        hblk.flags = (hblk.flags & !BLOCK_IS_NOESCAPE) | BLOCK_NEEDS_FREE;
    }
    if (blk.flags & BLOCK_HAS_COPY_DISPOSE) != 0 {
        let copy_helper = unsafe { *((blk.descriptor as *const usize).add(2)) };
        if copy_helper != 0 {
            let f: extern "C" fn(*mut c_void, *const c_void) =
                unsafe { core::mem::transmute(copy_helper) };
            f(heap, block);
        }
    }
    heap
}

pub extern "C" fn block_release(_block: *mut c_void) {}

pub extern "C" fn dispatch_release(_obj: *mut c_void) {}
pub extern "C" fn dispatch_retain(_obj: *mut c_void) {}

// CommonCrypto RNG (`CCRandomGenerateBytes`)
pub extern "C" fn cc_random_generate_bytes(buf: *mut c_void, count: usize) -> c_int {
    if buf.is_null() || count == 0 {
        return 0;
    }
    let mut off = 0usize;
    while off < count {
        let ret = unsafe {
            darwin_sys::linux::raw_syscall3(
                darwin_sys::linux::NR_GETRANDOM,
                (buf as usize + off) as u64,
                (count - off) as u64,
                0,
            )
        };
        if ret <= 0 {
            return -1;
        }
        off += ret as usize;
    }
    0
}

// ============================================================================
// Itanium C++ ABI runtime helpers (`libc++.1.dylib` / `libc++abi.dylib`)
// ============================================================================

pub extern "C" fn cpp_new(size: usize) -> *mut c_void {
    unsafe { malloc(size.max(1)) }
}

pub extern "C" fn cpp_new_aligned(size: usize, align: usize) -> *mut c_void {
    let a = align.max(8);
    let rounded = (size.max(1) + a - 1) & !(a - 1);
    unsafe { aligned_alloc(a, rounded) }
}

pub extern "C" fn cpp_delete(ptr: *mut c_void) {
    if !ptr.is_null() {
        unsafe { free(ptr) };
    }
}

pub extern "C" fn cpp_delete_sized(ptr: *mut c_void, _size: usize) {
    cpp_delete(ptr);
}

pub extern "C" fn cpp_delete_aligned(ptr: *mut c_void, _align: usize) {
    cpp_delete(ptr);
}

pub extern "C" fn cpp_delete_sized_aligned(ptr: *mut c_void, _size: usize, _align: usize) {
    cpp_delete(ptr);
}

pub extern "C" fn cxa_guard_acquire(guard: *mut u64) -> c_int {
    if guard.is_null() {
        return 0;
    }
    let first_byte = unsafe { &*(guard as *const std::sync::atomic::AtomicU8) };
    if first_byte.load(Ordering::Acquire) != 0 {
        return 0;
    }
    1
}

pub extern "C" fn cxa_guard_release(guard: *mut u64) {
    if !guard.is_null() {
        let first_byte = unsafe { &*(guard as *const std::sync::atomic::AtomicU8) };
        first_byte.store(1, Ordering::Release);
    }
}

pub extern "C" fn cxa_guard_abort(_guard: *mut u64) {}

pub extern "C" fn cxa_pure_virtual() -> ! {
    eprintln!("[macrun] fatal: pure virtual method called (__cxa_pure_virtual)");
    std::process::abort();
}

#[unsafe(no_mangle)]
pub static OS_LOG_DEFAULT: [u64; 4] = [0; 4];

pub extern "C" fn os_log_create(_sub: *const c_void, _cat: *const c_void) -> *const c_void {
    (&raw const OS_LOG_DEFAULT) as *const c_void
}

pub extern "C" fn os_log_type_enabled(_oslog: *const c_void, _log_type: u8) -> u8 {
    0
}

pub extern "C" fn os_log_noop() {}

pub extern "C" fn os_activity_create(
    _description: *const c_char,
    _parent: *mut c_void,
    _flags: u32,
) -> *mut c_void {
    (&raw const OS_ACTIVITY_CURRENT) as *mut c_void
}

pub extern "C" fn os_activity_scope_enter(_activity: *mut c_void, _state: *mut c_void) {}

pub extern "C" fn os_activity_scope_leave(_state: *mut c_void) {}

pub extern "C" fn os_signpost_enabled(_log: *const c_void) -> u8 {
    0
}

pub extern "C" fn os_signpost_emit_with_name_impl() {}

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
    reg!("_dispatch_get_global_queue", dispatch_get_global_queue);
    reg!("_dispatch_get_current_queue", dispatch_get_global_queue);
    reg!("_dispatch_queue_create", dispatch_queue_create);
    reg!("_dispatch_queue_get_label", dispatch_queue_get_label);
    reg!("_dispatch_queue_attr_make_with_qos_class", dispatch_queue_attr_make);
    reg!("_dispatch_queue_attr_make_with_autorelease_frequency", dispatch_queue_attr_make);
    reg!("_dispatch_sync", dispatch_sync);
    reg!("_dispatch_sync_f", dispatch_sync_f);
    reg!("_dispatch_async", dispatch_async);
    reg!("_dispatch_async_f", dispatch_async_f);
    reg!("_dispatch_after", dispatch_after_noop);
    reg!("_dispatch_after_f", dispatch_after_noop);
    reg!("_dispatch_time", dispatch_time);
    reg!("_dispatch_walltime", dispatch_time);
    reg!("_dispatch_semaphore_create", dispatch_semaphore_create);
    reg!("_dispatch_semaphore_wait", dispatch_semaphore_wait);
    reg!("_dispatch_semaphore_signal", dispatch_semaphore_signal);
    reg!("_dispatch_group_create", dispatch_group_create);
    reg!("_dispatch_group_enter", dispatch_release);
    reg!("_dispatch_group_leave", dispatch_release);
    reg!("_dispatch_group_wait", dispatch_group_wait);
    reg!("_dispatch_group_async", dispatch_after_noop);
    reg!("_dispatch_group_notify", dispatch_after_noop);
    reg!("_dispatch_source_create", dispatch_source_create);
    reg!("_dispatch_source_merge_data", dispatch_source_merge_data);
    reg!("_dispatch_data_create", dispatch_data_create);
    reg!("_dispatch_source_set_event_handler", dispatch_after_noop);
    reg!("_dispatch_source_set_event_handler_f", dispatch_after_noop);
    reg!("_dispatch_source_set_cancel_handler", dispatch_after_noop);
    reg!("_dispatch_source_set_cancel_handler_f", dispatch_after_noop);
    reg!("_dispatch_source_set_timer", dispatch_after_noop);
    reg!("_dispatch_source_cancel", dispatch_release);
    reg!("_dispatch_resume", dispatch_release);
    reg!("_dispatch_suspend", dispatch_release);
    reg!("_dispatch_set_context", dispatch_set_context);
    reg!("_dispatch_get_context", dispatch_get_context);
    reg!("_dispatch_set_finalizer_f", dispatch_after_noop);
    reg!("_dispatch_release", dispatch_release);
    reg!("_dispatch_retain", dispatch_retain);
    reg!("_atexit_b", atexit_b);
    reg!("__Block_copy", block_copy);
    reg!("__Block_release", block_release);
    reg!("_CCRandomGenerateBytes", cc_random_generate_bytes);
    reg!("__os_log_default", &raw const OS_LOG_DEFAULT);
    reg!("_os_log_create", os_log_create);
    reg!("_os_log_type_enabled", os_log_type_enabled);
    reg!("__os_log_impl", os_log_noop);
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
