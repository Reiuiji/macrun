use super::*;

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
    darwin_dyld::crash::set_abort_reason("pure virtual method called (__cxa_pure_virtual)");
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

pub extern "C" fn os_log_impl(
    _dso: *const c_void,
    _log: *const c_void,
    log_type: u8,
    format: *const c_char,
    _buf: *const u8,
    size: u32,
) {
    static TRACE_OSLOG: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let enabled = *TRACE_OSLOG.get_or_init(|| std::env::var_os("MACRUN_TRACE_OSLOG").is_some());
    if !enabled || format.is_null() {
        return;
    }
    let fmt = unsafe { CStr::from_ptr(format) }.to_string_lossy();
    let level = match log_type {
        0x00 => "DEFAULT",
        0x01 => "INFO",
        0x02 => "DEBUG",
        0x10 => "ERROR",
        0x11 => "FAULT",
        _ => "LOG",
    };
    eprintln!("[macrun-oslog][{level}][bytes={size}] {fmt}");
}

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
