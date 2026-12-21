use super::*;

pub(crate) const DARWIN_MUTEX_SIG: i64 = 0x32aa_aba7;
pub(crate) static PTHREAD_STATIC_INIT_LOCK: Mutex<()> = Mutex::new(());
pub(crate) static PTHREAD_STATIC_INIT_IN_PROGRESS: AtomicUsize = AtomicUsize::new(0);

#[inline]
pub(crate) fn ensure_linux_static_init(
    ptr: *mut c_void,
    darwin_sig: i64,
    zero_len: usize,
    init_fn: unsafe extern "C" fn(*mut c_void, *const c_void) -> c_int,
) {
    if ptr.is_null() {
        return;
    }
    let atom = unsafe { &*(ptr as *const AtomicI64) };
    if atom.load(Ordering::Acquire) == darwin_sig {
        PTHREAD_STATIC_INIT_IN_PROGRESS.fetch_add(1, Ordering::SeqCst);
        let _guard = PTHREAD_STATIC_INIT_LOCK.lock().unwrap();
        if atom.load(Ordering::Acquire) == darwin_sig {
            unsafe {
                core::ptr::write_bytes(ptr as *mut u8, 0, zero_len);
                init_fn(ptr, core::ptr::null());
            }
        }
        std::sync::atomic::fence(Ordering::Release);
        PTHREAD_STATIC_INIT_IN_PROGRESS.fetch_sub(1, Ordering::SeqCst);
    } else if PTHREAD_STATIC_INIT_IN_PROGRESS.load(Ordering::Acquire) != 0 {
        let _guard = PTHREAD_STATIC_INIT_LOCK.lock().unwrap();
    }
}

pub(crate) fn ensure_linux_mutex_init(m: *mut c_void) {
    ensure_linux_static_init(m, DARWIN_MUTEX_SIG, 64, pthread_mutex_init);
}

pub(crate) struct GuestThreadStart {
    pub(crate) func: extern "C" fn(*mut c_void) -> *mut c_void,
    pub(crate) arg: *mut c_void,
}

/// Slots `0..255` are reserved for Darwin static TSD (`%gs:0x0` = `pthread_self()`);
/// dynamic `pthread_key_create` keys start at `256` (within Darwin `PTHREAD_KEYS_MAX = 512`).
pub(crate) const DARWIN_TSD_USER_BASE: usize = 256;
pub(crate) const DARWIN_TSD_SLOTS: usize = 1280;
pub(crate) const DARWIN_PTHREAD_DESTRUCTOR_ITERATIONS: usize = 4;

#[derive(Clone, Copy)]
pub(crate) struct DarwinKeySlot {
    pub(crate) in_use: bool,
    pub(crate) destructor: Option<extern "C" fn(*mut c_void)>,
}

pub(crate) static DARWIN_KEY_IN_USE: [AtomicBool; DARWIN_TSD_SLOTS] =
    [const { AtomicBool::new(false) }; DARWIN_TSD_SLOTS];

pub(crate) static DARWIN_TSD_KEYS: LazyLock<Mutex<Vec<DarwinKeySlot>>> = LazyLock::new(|| {
    Mutex::new(vec![
        DarwinKeySlot {
            in_use: false,
            destructor: None,
        };
        DARWIN_TSD_SLOTS
    ])
});

pub(crate) static TSD_EXIT_KEY: LazyLock<c_uint> = LazyLock::new(|| {
    let mut k: c_uint = 0;
    let rc = unsafe { pthread_key_create(&raw mut k, darwin_tsd_thread_exit as *const c_void) };
    assert_eq!(rc, 0, "pthread_key_create for TSD_EXIT_KEY failed");
    k
});

thread_local! {
    /// Raw pointer to this thread's heap-allocated `[u64; DARWIN_TSD_SLOTS]` page installed in `%gs`.
    /// Stored as a raw pointer so Rust TLS teardown does not free it before glibc runs `darwin_tsd_thread_exit`.
    pub(crate) static THREAD_TSD_PTR: Cell<*mut u64> = const { Cell::new(core::ptr::null_mut()) };
}

#[inline]
pub(crate) fn current_thread_tsd_if_init() -> *mut u64 {
    THREAD_TSD_PTR
        .try_with(|c| c.get())
        .unwrap_or(core::ptr::null_mut())
}

/// Initialize (idempotently) the current thread's `%gs`-indexed Darwin TSD page and arm
/// thread-exit destructor cleanup via glibc's `TSD_EXIT_KEY`.
pub fn init_thread_tsd() -> *mut u64 {
    let existing = current_thread_tsd_if_init();
    if !existing.is_null() {
        return existing;
    }

    let mut page = Box::new([0u64; DARWIN_TSD_SLOTS]);
    page[0] = unsafe { pthread_self() } as u64;
    let ptr = Box::into_raw(page) as *mut u64;

    unsafe {
        let _ = raw_syscall2(
            darwin_sys::linux::NR_ARCH_PRCTL,
            darwin_sys::linux::ARCH_SET_GS,
            ptr as u64,
        );
    }
    let _ = THREAD_TSD_PTR.try_with(|c| c.set(ptr));
    let exit_key = *TSD_EXIT_KEY;
    unsafe {
        let _ = pthread_setspecific(exit_key, ptr as *const c_void);
    }
    ptr
}

pub(crate) extern "C" fn darwin_tsd_thread_exit(raw: *mut c_void) {
    let ptr = raw as *mut u64;
    if ptr.is_null() {
        return;
    }

    for _pass in 0..DARWIN_PTHREAD_DESTRUCTOR_ITERATIONS {
        let mut called = false;
        for dk in DARWIN_TSD_USER_BASE..DARWIN_TSD_SLOTS {
            let val = unsafe { *ptr.add(dk) };
            if val == 0 {
                continue;
            }
            let dtor = {
                let slots = DARWIN_TSD_KEYS.lock().unwrap();
                let slot = slots[dk];
                if slot.in_use { slot.destructor } else { None }
            };
            unsafe {
                *ptr.add(dk) = 0;
            }
            if let Some(dtor) = dtor {
                dtor(val as *mut c_void);
                called = true;
            }
        }
        if !called {
            break;
        }
    }

    let _ = THREAD_TSD_PTR.try_with(|c| c.set(core::ptr::null_mut()));
    unsafe {
        let _ = raw_syscall2(
            darwin_sys::linux::NR_ARCH_PRCTL,
            darwin_sys::linux::ARCH_SET_GS,
            0,
        );
        drop(Box::from_raw(ptr as *mut [u64; DARWIN_TSD_SLOTS]));
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct LinuxStackT {
    pub(crate) ss_sp: *mut c_void,
    pub(crate) ss_flags: c_int,
    pub(crate) ss_size: usize,
}

pub(crate) const LINUX_SS_DISABLE: c_int = 2;
pub(crate) const GUEST_ALT_STACK_SIZE: usize = 64 * 1024;

pub(crate) struct GuestAltStackGuard {
    mapped_addr: Option<usize>,
    prev_stack: Option<LinuxStackT>,
}

impl GuestAltStackGuard {
    pub(crate) fn install_if_needed() -> Self {
        let mut old = LinuxStackT {
            ss_sp: core::ptr::null_mut(),
            ss_flags: 0,
            ss_size: 0,
        };
        let rc = unsafe { sigaltstack(core::ptr::null(), &raw mut old) };
        if rc != 0 {
            return Self {
                mapped_addr: None,
                prev_stack: None,
            };
        }
        let old_disabled = (old.ss_flags & LINUX_SS_DISABLE) != 0;
        if !old_disabled && old.ss_size >= GUEST_ALT_STACK_SIZE {
            return Self {
                mapped_addr: None,
                prev_stack: None,
            };
        }
        let ret = unsafe {
            raw_syscall6(
                NR_MMAP,
                0,
                GUEST_ALT_STACK_SIZE as u64,
                0x1 | 0x2,   // PROT_READ | PROT_WRITE
                0x02 | 0x20, // MAP_PRIVATE | MAP_ANONYMOUS
                (-1i64) as u64,
                0,
            )
        };
        let Ok(addr) = decode_linux_ret(ret) else {
            return Self {
                mapped_addr: None,
                prev_stack: None,
            };
        };
        if addr == 0 {
            return Self {
                mapped_addr: None,
                prev_stack: None,
            };
        }
        let ss = LinuxStackT {
            ss_sp: addr as *mut c_void,
            ss_flags: 0,
            ss_size: GUEST_ALT_STACK_SIZE,
        };
        if unsafe { sigaltstack(&raw const ss, core::ptr::null_mut()) } != 0 {
            unsafe {
                let _ = munmap(addr as *mut c_void, GUEST_ALT_STACK_SIZE);
            }
            return Self {
                mapped_addr: None,
                prev_stack: None,
            };
        }
        Self {
            mapped_addr: Some(addr as usize),
            prev_stack: if old_disabled { None } else { Some(old) },
        }
    }
}

impl Drop for GuestAltStackGuard {
    fn drop(&mut self) {
        if let Some(addr) = self.mapped_addr.take() {
            let restore = self.prev_stack.unwrap_or(LinuxStackT {
                ss_sp: core::ptr::null_mut(),
                ss_flags: LINUX_SS_DISABLE,
                ss_size: 0,
            });
            unsafe {
                let _ = sigaltstack(&raw const restore, core::ptr::null_mut());
                let _ = munmap(addr as *mut c_void, GUEST_ALT_STACK_SIZE);
            }
        }
    }
}

pub(crate) extern "C" fn guest_thread_trampoline(raw: *mut c_void) -> *mut c_void {
    let start = unsafe { Box::from_raw(raw as *mut GuestThreadStart) };
    let _alt_stack = GuestAltStackGuard::install_if_needed();
    let _ = init_thread_tsd();
    (start.func)(start.arg)
}

pub(crate) extern "C" fn darwin_pthread_create(
    thread: *mut c_ulong,
    _attr: *const c_void,
    start_routine: extern "C" fn(*mut c_void) -> *mut c_void,
    arg: *mut c_void,
) -> c_int {
    let boxed = Box::new(GuestThreadStart {
        func: start_routine,
        arg,
    });
    let raw = Box::into_raw(boxed) as *mut c_void;
    let rc = unsafe { pthread_create(thread, core::ptr::null(), guest_thread_trampoline, raw) };
    if rc != 0 {
        unsafe { drop(Box::from_raw(raw as *mut GuestThreadStart)) };
        return linux_to_darwin_errno(rc);
    }
    0
}

pub(crate) extern "C" fn darwin_pthread_mutex_init(m: *mut c_void, attr: *const c_void) -> c_int {
    if m.is_null() {
        return DARWIN_EINVAL;
    }
    unsafe {
        core::ptr::write_bytes(m as *mut u8, 0, 64);
        pthread_mutex_init(m, attr)
    }
}

pub(crate) extern "C" fn darwin_pthread_mutexattr_init(attr: *mut c_void) -> c_int {
    if attr.is_null() {
        return DARWIN_EINVAL;
    }
    unsafe {
        core::ptr::write_bytes(attr as *mut u8, 0, 16);
        pthread_mutexattr_init(attr)
    }
}

pub(crate) extern "C" fn darwin_pthread_mutexattr_settype(attr: *mut c_void, darwin_type: c_int) -> c_int {
    if attr.is_null() {
        return DARWIN_EINVAL;
    }
    // Darwin: NORMAL=0, ERRORCHECK=1, RECURSIVE=2 -> Linux: NORMAL=0, RECURSIVE=1, ERRORCHECK=2
    let linux_type = match darwin_type {
        0 => 0,
        1 => 2,
        2 => 1,
        _ => 0,
    };
    unsafe { pthread_mutexattr_settype(attr, linux_type) }
}

pub(crate) const DARWIN_COND_SIG: i64 = 0x3cb0_b1bb;
pub(crate) const DARWIN_RWLOCK_SIG: i64 = 0x2da8_b3b4;

pub(crate) fn ensure_linux_cond_init(c: *mut c_void) {
    ensure_linux_static_init(c, DARWIN_COND_SIG, 48, pthread_cond_init);
}

pub(crate) fn ensure_linux_rwlock_init(rw: *mut c_void) {
    ensure_linux_static_init(rw, DARWIN_RWLOCK_SIG, 200, pthread_rwlock_init);
}

pub(crate) extern "C" fn darwin_pthread_cond_init(c: *mut c_void, _attr: *const c_void) -> c_int {
    if c.is_null() {
        return DARWIN_EINVAL;
    }
    unsafe {
        core::ptr::write_bytes(c as *mut u8, 0, 48);
        pthread_cond_init(c, core::ptr::null())
    }
}

pub(crate) extern "C" fn darwin_pthread_cond_destroy(c: *mut c_void) -> c_int {
    ensure_linux_cond_init(c);
    unsafe { pthread_cond_destroy(c) }
}

pub(crate) extern "C" fn darwin_pthread_cond_wait(c: *mut c_void, m: *mut c_void) -> c_int {
    ensure_linux_cond_init(c);
    ensure_linux_mutex_init(m);
    unsafe { pthread_cond_wait(c, m) }
}

pub(crate) extern "C" fn darwin_pthread_cond_timedwait(
    c: *mut c_void,
    m: *mut c_void,
    abstime: *const Timespec,
) -> c_int {
    ensure_linux_cond_init(c);
    ensure_linux_mutex_init(m);
    let rc = unsafe { pthread_cond_timedwait(c, m, abstime) };
    if rc == 0 {
        0
    } else {
        linux_to_darwin_errno(rc)
    }
}

pub(crate) extern "C" fn darwin_pthread_cond_timedwait_relative_np(
    c: *mut c_void,
    m: *mut c_void,
    reltime: *const Timespec,
) -> c_int {
    if reltime.is_null() {
        return darwin_pthread_cond_wait(c, m);
    }
    let mut now = Timespec::default();
    unsafe {
        raw_syscall2(NR_CLOCK_GETTIME, 0 /* CLOCK_REALTIME */, &mut now as *mut _ as u64);
    }
    let rel = unsafe { *reltime };
    let mut abs = Timespec {
        tv_sec: now.tv_sec + rel.tv_sec,
        tv_nsec: now.tv_nsec + rel.tv_nsec,
    };
    if abs.tv_nsec >= 1_000_000_000 {
        abs.tv_sec += abs.tv_nsec / 1_000_000_000;
        abs.tv_nsec %= 1_000_000_000;
    }
    darwin_pthread_cond_timedwait(c, m, &abs)
}

pub(crate) extern "C" fn darwin_pthread_cond_signal(c: *mut c_void) -> c_int {
    ensure_linux_cond_init(c);
    unsafe { pthread_cond_signal(c) }
}

pub(crate) extern "C" fn darwin_pthread_cond_broadcast(c: *mut c_void) -> c_int {
    ensure_linux_cond_init(c);
    unsafe { pthread_cond_broadcast(c) }
}

pub(crate) extern "C" fn darwin_pthread_rwlock_init(rw: *mut c_void, _attr: *const c_void) -> c_int {
    if rw.is_null() {
        return DARWIN_EINVAL;
    }
    unsafe {
        core::ptr::write_bytes(rw as *mut u8, 0, 200);
        pthread_rwlock_init(rw, core::ptr::null())
    }
}

pub(crate) extern "C" fn darwin_pthread_rwlock_destroy(rw: *mut c_void) -> c_int {
    ensure_linux_rwlock_init(rw);
    unsafe { pthread_rwlock_destroy(rw) }
}

pub(crate) extern "C" fn darwin_pthread_rwlock_rdlock(rw: *mut c_void) -> c_int {
    ensure_linux_rwlock_init(rw);
    unsafe { pthread_rwlock_rdlock(rw) }
}

pub(crate) extern "C" fn darwin_pthread_rwlock_tryrdlock(rw: *mut c_void) -> c_int {
    ensure_linux_rwlock_init(rw);
    let rc = unsafe { pthread_rwlock_tryrdlock(rw) };
    if rc == 0 { 0 } else { linux_to_darwin_errno(rc) }
}

pub(crate) extern "C" fn darwin_pthread_rwlock_wrlock(rw: *mut c_void) -> c_int {
    ensure_linux_rwlock_init(rw);
    unsafe { pthread_rwlock_wrlock(rw) }
}

pub(crate) extern "C" fn darwin_pthread_rwlock_trywrlock(rw: *mut c_void) -> c_int {
    ensure_linux_rwlock_init(rw);
    let rc = unsafe { pthread_rwlock_trywrlock(rw) };
    if rc == 0 { 0 } else { linux_to_darwin_errno(rc) }
}

pub(crate) extern "C" fn darwin_pthread_rwlock_unlock(rw: *mut c_void) -> c_int {
    ensure_linux_rwlock_init(rw);
    unsafe { pthread_rwlock_unlock(rw) }
}

pub(crate) extern "C" fn darwin_pthread_noop_ok() -> c_int {
    0
}

pub(crate) static MAIN_PTHREAD_ID: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

pub(crate) extern "C" fn darwin_pthread_main_np() -> c_int {
    let main_id = MAIN_PTHREAD_ID.load(std::sync::atomic::Ordering::Relaxed);
    if main_id == 0 || (unsafe { pthread_self() } as usize) == main_id {
        1
    } else {
        0
    }
}

#[inline]
pub(crate) fn current_pthread_id() -> c_ulong {
    unsafe { pthread_self() }
}

pub(crate) extern "C" fn darwin_pthread_mutex_lock(m: *mut c_void) -> c_int {
    ensure_linux_mutex_init(m);
    unsafe { pthread_mutex_lock(m) }
}

pub(crate) extern "C" fn darwin_pthread_mutex_trylock(m: *mut c_void) -> c_int {
    ensure_linux_mutex_init(m);
    let rc = unsafe { pthread_mutex_trylock(m) };
    if rc == 0 {
        0
    } else {
        linux_to_darwin_errno(rc)
    }
}

pub(crate) extern "C" fn darwin_pthread_mutex_unlock(m: *mut c_void) -> c_int {
    ensure_linux_mutex_init(m);
    unsafe { pthread_mutex_unlock(m) }
}

pub(crate) extern "C" fn darwin_cpp_mutex_lock(m: *mut c_void) {
    let _ = darwin_pthread_mutex_lock(m);
}

pub(crate) extern "C" fn darwin_cpp_mutex_try_lock(m: *mut c_void) -> bool {
    darwin_pthread_mutex_trylock(m) == 0
}

pub(crate) extern "C" fn darwin_cpp_mutex_unlock(m: *mut c_void) {
    let _ = darwin_pthread_mutex_unlock(m);
}

pub(crate) extern "C" fn darwin_cpp_mutex_destroy(m: *mut c_void) {
    let _ = darwin_pthread_mutex_destroy(m);
}

pub(crate) extern "C" fn darwin_cpp_cv_notify_one(cv: *mut c_void) {
    let _ = darwin_pthread_cond_signal(cv);
}

pub(crate) extern "C" fn darwin_cpp_cv_notify_all(cv: *mut c_void) {
    let _ = darwin_pthread_cond_broadcast(cv);
}

pub(crate) extern "C" fn darwin_cpp_cv_destroy(cv: *mut c_void) {
    let _ = darwin_pthread_cond_destroy(cv);
}

/// `std::__1::condition_variable::wait(unique_lock<mutex>& lk)` where `lk` stores `mutex*` at offset 0.
pub(crate) extern "C" fn darwin_cpp_cv_wait(cv: *mut c_void, unique_lock: *mut *mut c_void) {
    if unique_lock.is_null() {
        return;
    }
    let m = unsafe { *unique_lock };
    let _ = darwin_pthread_cond_wait(cv, m);
}

/// `std::__1::condition_variable::__do_timed_wait(unique_lock<mutex>& lk, time_point<system_clock, nanoseconds>)`
pub(crate) extern "C" fn darwin_cpp_cv_do_timed_wait(
    cv: *mut c_void,
    unique_lock: *mut *mut c_void,
    ns_since_epoch: i64,
) {
    if unique_lock.is_null() {
        return;
    }
    let m = unsafe { *unique_lock };
    let ts = Timespec {
        tv_sec: ns_since_epoch / 1_000_000_000,
        tv_nsec: (ns_since_epoch % 1_000_000_000).max(0),
    };
    let _ = darwin_pthread_cond_timedwait(cv, m, &ts);
}

pub(crate) extern "C" fn darwin_pthread_mutex_destroy(m: *mut c_void) -> c_int {
    ensure_linux_mutex_init(m);
    unsafe { pthread_mutex_destroy(m) }
}

pub(crate) extern "C" fn darwin_os_unfair_lock_lock(lock: *mut std::sync::atomic::AtomicU32) {
    if lock.is_null() {
        return;
    }
    let l = unsafe { &*lock };
    while l
        .compare_exchange_weak(
            0,
            1,
            std::sync::atomic::Ordering::Acquire,
            std::sync::atomic::Ordering::Relaxed,
        )
        .is_err()
    {
        std::hint::spin_loop();
    }
}

pub(crate) extern "C" fn darwin_os_unfair_lock_trylock(lock: *mut std::sync::atomic::AtomicU32) -> bool {
    if lock.is_null() {
        return false;
    }
    let l = unsafe { &*lock };
    l.compare_exchange(
        0,
        1,
        std::sync::atomic::Ordering::Acquire,
        std::sync::atomic::Ordering::Relaxed,
    )
    .is_ok()
}

pub(crate) extern "C" fn darwin_os_unfair_lock_unlock(lock: *mut std::sync::atomic::AtomicU32) {
    if lock.is_null() {
        return;
    }
    let l = unsafe { &*lock };
    l.store(0, std::sync::atomic::Ordering::Release);
}

pub(crate) extern "C" fn darwin_dyld_stub_binder() -> ! {
    eprintln!("[macrun] fatal: dyld_stub_binder invoked directly (all lazy binds should be pre-bound)");
    std::process::exit(127);
}

pub(crate) extern "C" fn darwin_strerror(errnum: c_int) -> *mut c_char {
    let lerr = darwin_abi::darwin_to_linux_errno(errnum);
    unsafe { strerror(lerr) }
}

pub(crate) extern "C" fn darwin_strerror_r(
    errnum: c_int,
    buf: *mut c_char,
    buflen: usize,
) -> c_int {
    if buf.is_null() || buflen == 0 {
        return darwin_abi::errno::DARWIN_EINVAL;
    }
    let lerr = darwin_abi::darwin_to_linux_errno(errnum);
    let rc = unsafe { __xpg_strerror_r(lerr, buf, buflen) };
    if rc == 0 {
        0
    } else if rc < 0 {
        linux_to_darwin_errno(unsafe { *__errno_location() })
    } else {
        linux_to_darwin_errno(rc)
    }
}

pub(crate) extern "C" fn darwin_strftime_l(
    s: *mut c_char,
    max: usize,
    fmt: *const c_char,
    tm: *const c_void,
    _loc: *const c_void,
) -> usize {
    unsafe { strftime(s, max, fmt, tm) }
}

pub(crate) extern "C" fn darwin_wcsftime_l(
    s: *mut c_int,
    max: usize,
    fmt: *const c_int,
    tm: *const c_void,
    _loc: *const c_void,
) -> usize {
    unsafe { wcsftime(s, max, fmt, tm) }
}

pub(crate) extern "C" fn darwin_perror(s: *const c_char) {
    let derr = DARWIN_ERRNO.with(|e| e.get());
    unsafe {
        *__errno_location() = darwin_abi::darwin_to_linux_errno(derr);
        perror(s);
    }
}

#[inline]
pub(crate) fn with_vfs_path<R>(path: *const c_char, f: impl FnOnce(*const c_char) -> R) -> R {
    let mut path_buf = [0u8; 4096];
    let p = vfs::translate_c_path(path as *const u8, &mut path_buf);
    f(p as *const c_char)
}

#[inline]
pub(crate) fn with_vfs_paths2<R>(
    p1: *const c_char,
    p2: *const c_char,
    f: impl FnOnce(*const c_char, *const c_char) -> R,
) -> R {
    let mut buf1 = [0u8; 4096];
    let mut buf2 = [0u8; 4096];
    let tp1 = vfs::translate_c_path(p1 as *const u8, &mut buf1);
    let tp2 = vfs::translate_c_path(p2 as *const u8, &mut buf2);
    f(tp1 as *const c_char, tp2 as *const c_char)
}

#[inline]
pub(crate) fn check_host_rc(rc: c_int) -> c_int {
    if rc < 0 {
        sync_errno_from_host();
    }
    rc
}

#[inline]
pub(crate) fn check_isize_host_rc(rc: isize) -> isize {
    if rc < 0 {
        sync_errno_from_host();
    }
    rc
}

pub extern "C" fn darwin_read(fd: c_int, buf: *mut c_void, count: usize) -> isize {
    check_isize_host_rc(unsafe { read(fd, buf, count) })
}

pub extern "C" fn darwin_write(fd: c_int, buf: *const c_void, count: usize) -> isize {
    check_isize_host_rc(unsafe { write(fd, buf, count) })
}

pub extern "C" fn darwin_pread(fd: c_int, buf: *mut c_void, count: usize, offset: i64) -> isize {
    check_isize_host_rc(unsafe { pread(fd, buf, count, offset) })
}

pub extern "C" fn darwin_pwrite(fd: c_int, buf: *const c_void, count: usize, offset: i64) -> isize {
    check_isize_host_rc(unsafe { pwrite(fd, buf, count, offset) })
}

pub(crate) extern "C" fn darwin_fopen(path: *const c_char, mode: *const c_char) -> *mut c_void {
    if !mode.is_null() {
        let m = unsafe { CStr::from_ptr(mode) }.to_bytes();
        if m.iter().any(|&b| matches!(b, b'w' | b'a' | b'+')) && reject_if_ro(path) {
            return core::ptr::null_mut();
        }
    }
    let fp = with_vfs_path(path, |p| unsafe { fopen(p, mode) });
    if fp.is_null() {
        sync_errno_from_host();
    }
    fp
}

pub(crate) extern "C" fn darwin_chdir(path: *const c_char) -> c_int {
    check_host_rc(with_vfs_path(path, |p| unsafe { chdir(p) }))
}

pub(crate) extern "C" fn darwin_unlink(path: *const c_char) -> c_int {
    if reject_if_ro(path) {
        return -1;
    }
    check_host_rc(with_vfs_path(path, |p| unsafe { unlink(p) }))
}

pub(crate) extern "C" fn darwin_rename(old: *const c_char, new: *const c_char) -> c_int {
    if reject_if_ro(old) || reject_if_ro(new) {
        return -1;
    }
    check_host_rc(with_vfs_paths2(old, new, |o, n| unsafe { rename(o, n) }))
}

pub(crate) extern "C" fn darwin_mkdir(path: *const c_char, mode: c_uint) -> c_int {
    if reject_if_ro(path) {
        return -1;
    }
    check_host_rc(with_vfs_path(path, |p| unsafe { mkdir(p, mode) }))
}

pub(crate) extern "C" fn darwin_rmdir(path: *const c_char) -> c_int {
    if reject_if_ro(path) {
        return -1;
    }
    check_host_rc(with_vfs_path(path, |p| unsafe { rmdir(p) }))
}

pub(crate) extern "C" fn darwin_access(path: *const c_char, mode: c_int) -> c_int {
    if is_virtual_macos_open_cpath(path) {
        if (mode & 2) != 0 {
            set_darwin_errno(darwin_abi::errno::DARWIN_EACCES);
            return -1;
        }
        return 0;
    }
    if (mode & 2) != 0 && reject_if_ro(path) {
        return -1;
    }
    check_host_rc(with_vfs_path(path, |p| unsafe { access(p, mode) }))
}

pub(crate) extern "C" fn darwin_chmod(path: *const c_char, mode: c_uint) -> c_int {
    if reject_if_ro(path) {
        return -1;
    }
    check_host_rc(with_vfs_path(path, |p| unsafe { chmod(p, mode) }))
}

pub(crate) extern "C" fn darwin_truncate(path: *const c_char, length: i64) -> c_int {
    if reject_if_ro(path) {
        return -1;
    }
    check_host_rc(with_vfs_path(path, |p| unsafe { truncate(p, length) }))
}

pub(crate) extern "C" fn darwin_readlink(path: *const c_char, buf: *mut c_char, bufsiz: usize) -> isize {
    let rc = with_vfs_path(path, |p| unsafe { readlink(p, buf, bufsiz) });
    if rc < 0 {
        sync_errno_from_host();
    }
    rc
}

pub(crate) extern "C" fn darwin_symlink(target: *const c_char, linkpath: *const c_char) -> c_int {
    if reject_if_ro(linkpath) {
        return -1;
    }
    check_host_rc(with_vfs_paths2(target, linkpath, |t, l| unsafe {
        symlink(t, l)
    }))
}

pub(crate) extern "C" fn darwin_link(oldpath: *const c_char, newpath: *const c_char) -> c_int {
    if reject_if_ro(newpath) {
        return -1;
    }
    check_host_rc(with_vfs_paths2(oldpath, newpath, |o, n| unsafe {
        link(o, n)
    }))
}

pub(crate) extern "C" fn darwin_realpath(path: *const c_char, resolved_path: *mut c_char) -> *mut c_char {
    let res = with_vfs_path(path, |p| unsafe { realpath(p, resolved_path) });
    if res.is_null() {
        sync_errno_from_host();
    }
    res
}

pub(crate) extern "C" fn darwin_getenv(name: *const c_char) -> *mut c_char {
    if name.is_null() {
        return core::ptr::null_mut();
    }
    if vfs::get_prefix_macos_root().is_some() {
        if let Ok(key) = unsafe { CStr::from_ptr(name) }.to_str() {
            match key {
                "HOME" => return c"/Users/user".as_ptr() as *mut c_char,
                "TMPDIR" => return c"/private/tmp/".as_ptr() as *mut c_char,
                "USER" | "LOGNAME" => return c"user".as_ptr() as *mut c_char,
                _ => {}
            }
        }
    }
    unsafe { getenv(name) }
}

pub(crate) extern "C" fn darwin_exit(status: c_int) -> ! {
    if std::env::var_os("MACRUN_TRACE_GUI").is_some() {
        eprintln!("[macrun-life] exit({status})");
    }
    unsafe { exit(status) }
}

pub(crate) extern "C" fn darwin_raw_exit(status: c_int) -> ! {
    if std::env::var_os("MACRUN_TRACE_GUI").is_some() {
        eprintln!("[macrun-life] _exit({status})");
    }
    unsafe { _exit(status) }
}

#[repr(C)]
pub(crate) struct DarwinSigaction {
    pub(crate) sa_handler: usize,
    pub(crate) sa_mask: u32,
    pub(crate) sa_flags: i32,
}

#[inline]
pub(crate) fn is_protected_host_signal(lsig: c_int) -> bool {
    // Never overwrite SIGILL (4), SIGTRAP (5), SIGABRT (6), SIGBUS (7), SIGFPE (8), SIGSEGV (11), or SIGSYS (31, required by Linux SUD)
    matches!(lsig, 4 | 5 | 6 | 7 | 8 | 11 | 31)
}

pub(crate) extern "C" fn darwin_signal(sig: c_int, handler: usize) -> usize {
    let lsig = darwin_to_linux_signal(sig);
    if is_protected_host_signal(lsig) {
        return 0;
    }
    if (1..=31).contains(&lsig) {
        return unsafe { signal(lsig, handler) };
    }
    0
}

#[repr(C)]
struct LinuxSigaction {
    sa_sigaction: usize,
    sa_flags: c_ulong,
    sa_restorer: usize,
    sa_mask: [u64; 16],
}

#[repr(C)]
struct DarwinSiginfo {
    si_signo: c_int,
    si_errno: c_int,
    si_code: c_int,
    si_pid: c_int,
    si_uid: u32,
    si_status: c_int,
    si_addr: *mut c_void,
    si_value: usize,
    si_band: c_long,
    __pad: [c_ulong; 7],
}

unsafe extern "C" {
    #[link_name = "sigaction"]
    fn host_sigaction(signum: c_int, act: *const LinuxSigaction, oldact: *mut LinuxSigaction) -> c_int;
    #[link_name = "pthread_kill"]
    fn host_pthread_kill(thread: usize, sig: c_int) -> c_int;
}

static DARWIN_SIG_HANDLERS: [AtomicUsize; 65] = [const { AtomicUsize::new(0) }; 65];
static DARWIN_SIG_FLAGS: [AtomicUsize; 65] = [const { AtomicUsize::new(0) }; 65];
static DARWIN_SIG_NUMS: [AtomicUsize; 65] = [const { AtomicUsize::new(0) }; 65];

extern "C" fn darwin_signal_trampoline(lsig: c_int, _linfo: *const c_void, luctx: *mut c_void) {
    if lsig <= 0 || lsig >= 65 {
        return;
    }
    let idx = lsig as usize;
    let handler = DARWIN_SIG_HANDLERS[idx].load(Ordering::Acquire);
    if handler <= 1 {
        return;
    }
    let flags = DARWIN_SIG_FLAGS[idx].load(Ordering::Acquire);
    let dsig = DARWIN_SIG_NUMS[idx].load(Ordering::Acquire) as c_int;
    let dsig = if dsig > 0 { dsig } else { lsig };
    if (flags & 0x40) != 0 {
        // SA_SIGINFO on Darwin
        let mut dinfo = DarwinSiginfo {
            si_signo: dsig,
            si_errno: 0,
            si_code: 0,
            si_pid: 0,
            si_uid: 0,
            si_status: 0,
            si_addr: core::ptr::null_mut(),
            si_value: 0,
            si_band: 0,
            __pad: [0; 7],
        };
        let f: extern "C" fn(c_int, *mut DarwinSiginfo, *mut c_void) =
            unsafe { core::mem::transmute(handler) };
        f(dsig, &mut dinfo, luctx);
    } else {
        let f: extern "C" fn(c_int) = unsafe { core::mem::transmute(handler) };
        f(dsig);
    }
}

pub(crate) extern "C" fn darwin_sigaction(
    sig: c_int,
    act: *const DarwinSigaction,
    oact: *mut DarwinSigaction,
) -> c_int {
    let lsig = darwin_to_linux_signal(sig);
    if lsig <= 0 || lsig > 64 {
        set_darwin_errno(DARWIN_EINVAL);
        return -1;
    }
    let idx = lsig as usize;
    if !oact.is_null() {
        unsafe {
            *oact = DarwinSigaction {
                sa_handler: DARWIN_SIG_HANDLERS[idx].load(Ordering::Acquire),
                sa_mask: 0,
                sa_flags: DARWIN_SIG_FLAGS[idx].load(Ordering::Acquire) as c_int,
            };
        }
    }
    if is_protected_host_signal(lsig) {
        return 0;
    }
    if !act.is_null() {
        let a = unsafe { &*act };
        DARWIN_SIG_HANDLERS[idx].store(a.sa_handler, Ordering::Release);
        DARWIN_SIG_FLAGS[idx].store(a.sa_flags as usize, Ordering::Release);
        DARWIN_SIG_NUMS[idx].store(sig as usize, Ordering::Release);
        if a.sa_handler <= 1 {
            unsafe { signal(lsig, a.sa_handler) };
        } else {
            // SA_SIGINFO (0x04) | SA_RESTART (0x10000000) on Linux x86_64
            let mut lflags: c_ulong = 0x04;
            if (a.sa_flags & 0x02) != 0 {
                lflags |= 0x1000_0000; // SA_RESTART
            }
            let lact = LinuxSigaction {
                sa_sigaction: darwin_signal_trampoline as *const () as usize,
                sa_flags: lflags,
                sa_restorer: 0,
                sa_mask: [0; 16],
            };
            unsafe { host_sigaction(lsig, &lact, core::ptr::null_mut()) };
        }
    }
    0
}

pub(crate) extern "C" fn darwin_pthread_kill(thread: usize, sig: c_int) -> c_int {
    if sig == 0 {
        return unsafe { host_pthread_kill(thread, 0) };
    }
    let lsig = darwin_to_linux_signal(sig);
    if lsig <= 0 || lsig > 64 {
        return DARWIN_EINVAL;
    }
    let rc = unsafe { host_pthread_kill(thread, lsig) };
    if rc == 0 { 0 } else { linux_to_darwin_errno(rc) }
}

pub(crate) extern "C" fn darwin_sigprocmask(_how: c_int, _set: *const u32, oset: *mut u32) -> c_int {
    if !oset.is_null() {
        unsafe { *oset = 0 };
    }
    0
}

pub(crate) extern "C" fn darwin_sigaltstack(_ss: *const c_void, oss: *mut c_void) -> c_int {
    if !oss.is_null() {
        unsafe { core::ptr::write_bytes(oss as *mut u8, 0, 24) };
    }
    0
}

pub(crate) const DARWIN_ONCE_RUNNING: i64 = 0x30b1_b055;
pub(crate) const DARWIN_ONCE_DONE: i64 = 0x30b1_d04e;

pub(crate) extern "C" fn darwin_pthread_once(
    once_control: *mut i64,
    init_routine: Option<extern "C" fn()>,
) -> c_int {
    if once_control.is_null() {
        return DARWIN_EINVAL;
    }
    let atom = unsafe { &*(once_control as *const std::sync::atomic::AtomicI64) };
    loop {
        let cur = atom.load(std::sync::atomic::Ordering::Acquire);
        if cur == DARWIN_ONCE_DONE {
            return 0;
        }
        if cur == DARWIN_ONCE_RUNNING {
            std::thread::yield_now();
            continue;
        }
        if atom
            .compare_exchange(
                cur,
                DARWIN_ONCE_RUNNING,
                std::sync::atomic::Ordering::AcqRel,
                std::sync::atomic::Ordering::Acquire,
            )
            .is_ok()
        {
            if let Some(f) = init_routine {
                f();
            }
            atom.store(DARWIN_ONCE_DONE, std::sync::atomic::Ordering::Release);
            return 0;
        }
    }
}

pub(crate) extern "C" fn darwin_pthread_key_create(key: *mut usize, destructor: *const c_void) -> c_int {
    if key.is_null() {
        return DARWIN_EINVAL;
    }
    let dtor: Option<extern "C" fn(*mut c_void)> = if destructor.is_null() {
        None
    } else {
        Some(unsafe { core::mem::transmute::<*const c_void, extern "C" fn(*mut c_void)>(destructor) })
    };

    let allocated = {
        let mut slots = DARWIN_TSD_KEYS.lock().unwrap();
        let found = (DARWIN_TSD_USER_BASE..DARWIN_TSD_SLOTS).find(|&dk| !slots[dk].in_use);
        match found {
            Some(dk) => {
                slots[dk] = DarwinKeySlot {
                    in_use: true,
                    destructor: dtor,
                };
                DARWIN_KEY_IN_USE[dk].store(true, Ordering::Release);
                Some(dk)
            }
            None => None,
        }
    };

    let Some(dk) = allocated else {
        return DARWIN_EAGAIN;
    };

    let ptr = current_thread_tsd_if_init();
    if !ptr.is_null() {
        unsafe {
            *ptr.add(dk) = 0;
        }
    }
    unsafe {
        *key = dk;
    }
    0
}

pub(crate) extern "C" fn darwin_pthread_key_delete(key: usize) -> c_int {
    if key >= DARWIN_TSD_SLOTS {
        return DARWIN_EINVAL;
    }
    if key >= DARWIN_TSD_USER_BASE {
        let mut slots = DARWIN_TSD_KEYS.lock().unwrap();
        if !slots[key].in_use {
            return DARWIN_EINVAL;
        }
        slots[key] = DarwinKeySlot {
            in_use: false,
            destructor: None,
        };
        DARWIN_KEY_IN_USE[key].store(false, Ordering::Release);
    }
    let ptr = current_thread_tsd_if_init();
    if !ptr.is_null() {
        unsafe {
            *ptr.add(key) = 0;
        }
    }
    0
}

pub(crate) extern "C" fn darwin_pthread_getspecific(key: usize) -> *mut c_void {
    if key >= DARWIN_TSD_SLOTS {
        return core::ptr::null_mut();
    }
    let ptr = init_thread_tsd();
    unsafe { (*ptr.add(key)) as *mut c_void }
}

pub(crate) extern "C" fn darwin_pthread_setspecific(key: usize, val: *const c_void) -> c_int {
    if key >= DARWIN_TSD_SLOTS {
        return DARWIN_EINVAL;
    }
    if key >= DARWIN_TSD_USER_BASE && !DARWIN_KEY_IN_USE[key].load(Ordering::Acquire) {
        return DARWIN_EINVAL;
    }
    let ptr = init_thread_tsd();
    unsafe {
        *ptr.add(key) = val as u64;
    }
    0
}

pub(crate) extern "C" fn darwin_os_atomic_inc32(val: *mut i32) -> i32 {
    if val.is_null() {
        return 0;
    }
    let a = unsafe { &*(val as *const std::sync::atomic::AtomicI32) };
    a.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1
}

pub(crate) extern "C" fn darwin_os_atomic_dec32(val: *mut i32) -> i32 {
    if val.is_null() {
        return 0;
    }
    let a = unsafe { &*(val as *const std::sync::atomic::AtomicI32) };
    a.fetch_sub(1, std::sync::atomic::Ordering::SeqCst) - 1
}

pub(crate) extern "C" fn darwin_check_fd_set_overflow(_fd: c_int, _addr: *const c_void, _is_set: c_int) -> c_int {
    1
}

pub(crate) extern "C" fn darwin_exp10(x: f64) -> f64 {
    10.0_f64.powf(x)
}

pub(crate) extern "C" fn darwin_exp10f(x: f32) -> f32 {
    10.0_f32.powf(x)
}

pub(crate) extern "C" fn darwin_strlcpy_chk(
    dst: *mut c_char,
    src: *const c_char,
    len: usize,
    _dstlen: usize,
) -> usize {
    darwin_strlcpy(dst, src, len)
}

pub(crate) extern "C" fn darwin_strlcat_chk(
    dst: *mut c_char,
    src: *const c_char,
    len: usize,
    _dstlen: usize,
) -> usize {
    darwin_strlcat(dst, src, len)
}

pub(crate) extern "C" fn darwin_strncat_chk(
    dst: *mut c_char,
    src: *const c_char,
    len: usize,
    _dstlen: usize,
) -> *mut c_char {
    unsafe { strncat(dst, src, len) }
}

pub(crate) extern "C" fn darwin_srandomdev() {
    let mut seed: u32 = 0x5eed_cafe;
    let _ = unsafe { raw_syscall3(NR_GETRANDOM, (&raw mut seed) as u64, 4, 0) };
    unsafe { srandom(seed) };
}

pub(crate) extern "C" fn darwin_assert_rtn(
    func: *const c_char,
    file: *const c_char,
    line: c_int,
    expr: *const c_char,
) -> ! {
    let func_s = if func.is_null() {
        "<unknown>"
    } else {
        unsafe { CStr::from_ptr(func) }.to_str().unwrap_or("<utf8>")
    };
    let file_s = if file.is_null() {
        "<unknown>"
    } else {
        unsafe { CStr::from_ptr(file) }.to_str().unwrap_or("<utf8>")
    };
    let expr_s = if expr.is_null() {
        "<unknown>"
    } else {
        unsafe { CStr::from_ptr(expr) }.to_str().unwrap_or("<utf8>")
    };
    let reason = format!("Assertion failed: ({expr_s}), function {func_s}, file {file_s}, line {line}.");
    darwin_dyld::crash::set_abort_reason(&reason);
    eprintln!("{reason}");
    std::process::abort()
}

pub(crate) extern "C" fn darwin_abort_report_np(fmt: *const c_char) -> ! {
    let msg = if fmt.is_null() {
        "abort_report_np"
    } else {
        unsafe { CStr::from_ptr(fmt) }.to_str().unwrap_or("<utf8>")
    };
    darwin_dyld::crash::set_abort_reason(&format!("abort_report_np: {msg}"));
    eprintln!("[macrun] abort_report_np: {msg}");
    std::process::abort()
}

thread_local! {
    pub(crate) static THREAD_QOS: Cell<(c_uint, c_int)> = const { Cell::new((0x15, 0)) };
}

pub(crate) extern "C" fn darwin_pthread_set_qos_class_self_np(qos: c_uint, relprio: c_int) -> c_int {
    THREAD_QOS.with(|c| c.set((qos, relprio)));
    0
}

pub(crate) extern "C" fn darwin_pthread_get_qos_class_np(
    _thread: c_ulong,
    qos: *mut c_uint,
    relprio: *mut c_int,
) -> c_int {
    let (q, r) = THREAD_QOS.with(|c| c.get());
    if !qos.is_null() {
        unsafe { *qos = q };
    }
    if !relprio.is_null() {
        unsafe { *relprio = r };
    }
    0
}

pub(crate) static DUMMY_QOS_OVERRIDE: usize = 0;

pub(crate) extern "C" fn darwin_pthread_override_qos_class_start_np(
    _thread: c_ulong,
    _qos: c_uint,
    _relprio: c_int,
) -> *mut c_void {
    (&raw const DUMMY_QOS_OVERRIDE) as *mut c_void
}

pub(crate) extern "C" fn darwin_pthread_attr_getstacksize(
    _attr: *const c_void,
    stacksize: *mut usize,
) -> c_int {
    if !stacksize.is_null() {
        unsafe { *stacksize = 8 * 1024 * 1024 };
    }
    0
}

pub(crate) extern "C" fn darwin_pthread_attr_getschedpolicy(
    _attr: *const c_void,
    policy: *mut c_int,
) -> c_int {
    if !policy.is_null() {
        unsafe { *policy = 0 };
    }
    0
}

pub(crate) fn linux_pthread_stack_bounds(thread: c_ulong) -> (*mut u8, usize) {
    let target = if thread == 0 {
        unsafe { pthread_self() }
    } else {
        thread
    };
    // sizeof(pthread_attr_t) is 56 bytes on x86_64 glibc; use 64-byte aligned buffer.
    let mut attr = [0u64; 8];
    let rc = unsafe { pthread_getattr_np(target, attr.as_mut_ptr() as *mut c_void) };
    if rc != 0 {
        return (core::ptr::null_mut(), 8 * 1024 * 1024);
    }
    let mut addr: *mut c_void = core::ptr::null_mut();
    let mut size: usize = 0;
    let grc = unsafe { pthread_attr_getstack(attr.as_ptr() as *const c_void, &raw mut addr, &raw mut size) };
    unsafe {
        let _ = pthread_attr_destroy(attr.as_mut_ptr() as *mut c_void);
    }
    if grc == 0 && !addr.is_null() && size > 0 {
        // Darwin `pthread_get_stackaddr_np` returns the top (high end) of the stack.
        (unsafe { (addr as *mut u8).add(size) }, size)
    } else {
        (core::ptr::null_mut(), 8 * 1024 * 1024)
    }
}

pub(crate) extern "C" fn darwin_pthread_get_stackaddr_np(thread: c_ulong) -> *mut c_void {
    linux_pthread_stack_bounds(thread).0 as *mut c_void
}

pub(crate) extern "C" fn darwin_pthread_get_stacksize_np(thread: c_ulong) -> usize {
    linux_pthread_stack_bounds(thread).1
}

pub(crate) extern "C" fn darwin_pthread_stack_frame_decode_np(
    frame_addr: usize,
    ret_addr: *mut usize,
) -> usize {
    if frame_addr != 0 && !ret_addr.is_null() {
        unsafe {
            *ret_addr = *((frame_addr as *const usize).add(1));
        }
    }
    frame_addr
}

// Darwin `malloc_zone_t` layout (64-bit)
#[repr(C)]
pub(crate) struct DarwinMallocZone {
    pub(crate) reserved1: *const c_void,
    pub(crate) reserved2: *const c_void,
    pub(crate) size: extern "C" fn(*const DarwinMallocZone, *const c_void) -> usize,
    pub(crate) malloc: extern "C" fn(*const DarwinMallocZone, usize) -> *mut c_void,
    pub(crate) calloc: extern "C" fn(*const DarwinMallocZone, usize, usize) -> *mut c_void,
    pub(crate) valloc: extern "C" fn(*const DarwinMallocZone, usize) -> *mut c_void,
    pub(crate) free: extern "C" fn(*const DarwinMallocZone, *mut c_void),
    pub(crate) realloc: extern "C" fn(*const DarwinMallocZone, *mut c_void, usize) -> *mut c_void,
    pub(crate) destroy: extern "C" fn(*const DarwinMallocZone),
    pub(crate) zone_name: *const c_char,
    pub(crate) batch_malloc: extern "C" fn(*const DarwinMallocZone, usize, *mut *mut c_void, u32) -> u32,
    pub(crate) batch_free: extern "C" fn(*const DarwinMallocZone, *mut *mut c_void, u32),
    pub(crate) introspect: *const c_void,
    pub(crate) version: u32,
    pub(crate) memalign: extern "C" fn(*const DarwinMallocZone, usize, usize) -> *mut c_void,
    pub(crate) free_definite_size: extern "C" fn(*const DarwinMallocZone, *mut c_void, usize),
    pub(crate) pressure_relief: extern "C" fn(*const DarwinMallocZone, usize) -> usize,
}

unsafe impl Sync for DarwinMallocZone {}

pub(crate) extern "C" fn zone_cb_size(_zone: *const DarwinMallocZone, ptr: *const c_void) -> usize {
    darwin_malloc_size(ptr)
}

pub(crate) extern "C" fn zone_cb_malloc(_zone: *const DarwinMallocZone, size: usize) -> *mut c_void {
    unsafe { malloc(size.max(1)) }
}

pub(crate) extern "C" fn zone_cb_calloc(
    _zone: *const DarwinMallocZone,
    nmemb: usize,
    size: usize,
) -> *mut c_void {
    unsafe { calloc(nmemb.max(1), size.max(1)) }
}

pub(crate) extern "C" fn zone_cb_valloc(_zone: *const DarwinMallocZone, size: usize) -> *mut c_void {
    darwin_malloc_zone_valloc(core::ptr::null(), size)
}

pub(crate) extern "C" fn zone_cb_free(_zone: *const DarwinMallocZone, ptr: *mut c_void) {
    unsafe { free(ptr) };
}

pub(crate) extern "C" fn zone_cb_realloc(
    _zone: *const DarwinMallocZone,
    ptr: *mut c_void,
    size: usize,
) -> *mut c_void {
    unsafe { realloc(ptr, size.max(1)) }
}

pub(crate) extern "C" fn zone_cb_destroy(_zone: *const DarwinMallocZone) {}

pub(crate) extern "C" fn zone_cb_batch_malloc(
    _zone: *const DarwinMallocZone,
    size: usize,
    results: *mut *mut c_void,
    num_requested: u32,
) -> u32 {
    if results.is_null() {
        return 0;
    }
    let mut count = 0u32;
    for i in 0..num_requested as usize {
        let p = unsafe { malloc(size.max(1)) };
        if p.is_null() {
            break;
        }
        unsafe { *results.add(i) = p };
        count += 1;
    }
    count
}

pub(crate) extern "C" fn zone_cb_batch_free(
    _zone: *const DarwinMallocZone,
    to_be_freed: *mut *mut c_void,
    num_to_be_freed: u32,
) {
    if to_be_freed.is_null() {
        return;
    }
    for i in 0..num_to_be_freed as usize {
        unsafe { free(*to_be_freed.add(i)) };
    }
}

pub(crate) extern "C" fn zone_cb_memalign(
    _zone: *const DarwinMallocZone,
    alignment: usize,
    size: usize,
) -> *mut c_void {
    darwin_malloc_zone_memalign(core::ptr::null(), alignment, size)
}

pub(crate) extern "C" fn zone_cb_free_definite_size(
    _zone: *const DarwinMallocZone,
    ptr: *mut c_void,
    _size: usize,
) {
    unsafe { free(ptr) };
}

pub(crate) extern "C" fn zone_cb_pressure_relief(_zone: *const DarwinMallocZone, _goal: usize) -> usize {
    0
}

pub(crate) static DARWIN_DEFAULT_ZONE_NAME: SyncCStr = SyncCStr(c"DefaultMallocZone".as_ptr());

pub(crate) static mut DARWIN_DEFAULT_MALLOC_ZONE: DarwinMallocZone = DarwinMallocZone {
    reserved1: core::ptr::null(),
    reserved2: core::ptr::null(),
    size: zone_cb_size,
    malloc: zone_cb_malloc,
    calloc: zone_cb_calloc,
    valloc: zone_cb_valloc,
    free: zone_cb_free,
    realloc: zone_cb_realloc,
    destroy: zone_cb_destroy,
    zone_name: DARWIN_DEFAULT_ZONE_NAME.0,
    batch_malloc: zone_cb_batch_malloc,
    batch_free: zone_cb_batch_free,
    introspect: core::ptr::null(),
    version: 8,
    memalign: zone_cb_memalign,
    free_definite_size: zone_cb_free_definite_size,
    pressure_relief: zone_cb_pressure_relief,
};

pub(crate) extern "C" fn darwin_malloc_default_zone() -> *mut c_void {
    (&raw mut DARWIN_DEFAULT_MALLOC_ZONE) as *mut c_void
}

pub(crate) extern "C" fn darwin_malloc_create_zone(_start_size: usize, _flags: u32) -> *mut c_void {
    darwin_malloc_default_zone()
}

pub(crate) extern "C" fn darwin_malloc_set_zone_name(_zone: *mut c_void, _name: *const c_char) {}

pub(crate) extern "C" fn darwin_malloc_size(ptr: *const c_void) -> usize {
    if ptr.is_null() {
        0
    } else {
        unsafe { malloc_usable_size(ptr as *mut c_void) }
    }
}

pub(crate) extern "C" fn darwin_malloc_zone_malloc(_zone: *const c_void, size: usize) -> *mut c_void {
    unsafe { malloc(size.max(1)) }
}

pub(crate) extern "C" fn darwin_malloc_zone_calloc(
    _zone: *const c_void,
    nmemb: usize,
    size: usize,
) -> *mut c_void {
    unsafe { calloc(nmemb.max(1), size.max(1)) }
}

pub(crate) extern "C" fn darwin_malloc_zone_valloc(_zone: *const c_void, size: usize) -> *mut c_void {
    let mut out: *mut c_void = core::ptr::null_mut();
    let rc = unsafe { posix_memalign(&raw mut out, 4096, size.max(1)) };
    if rc == 0 { out } else { core::ptr::null_mut() }
}

pub(crate) extern "C" fn darwin_malloc_zone_realloc(
    _zone: *const c_void,
    ptr: *mut c_void,
    size: usize,
) -> *mut c_void {
    unsafe { realloc(ptr, size.max(1)) }
}

pub(crate) extern "C" fn darwin_malloc_zone_free(_zone: *const c_void, ptr: *mut c_void) {
    unsafe { free(ptr) };
}

pub(crate) extern "C" fn darwin_malloc_zone_memalign(
    _zone: *const c_void,
    alignment: usize,
    size: usize,
) -> *mut c_void {
    let align = alignment.max(core::mem::size_of::<usize>()).next_power_of_two();
    let mut out: *mut c_void = core::ptr::null_mut();
    let rc = unsafe { posix_memalign(&raw mut out, align, size.max(1)) };
    if rc == 0 { out } else { core::ptr::null_mut() }
}

pub(crate) extern "C" fn darwin_malloc_zone_statistics(_zone: *const c_void, stats: *mut c_void) {
    if !stats.is_null() {
        unsafe { core::ptr::write_bytes(stats as *mut u8, 0, 32) };
    }
}

pub(crate) static mut DARWIN_ZONE_ADDRS: [usize; 1] = [0];

pub(crate) extern "C" fn darwin_malloc_get_all_zones(
    _task: u32,
    _reader: *const c_void,
    addresses: *mut *mut usize,
    count: *mut u32,
) -> c_int {
    let z = darwin_malloc_default_zone() as usize;
    unsafe {
        DARWIN_ZONE_ADDRS[0] = z;
        if !addresses.is_null() {
            *addresses = (&raw mut DARWIN_ZONE_ADDRS) as *mut usize;
        }
        if !count.is_null() {
            *count = 1;
        }
    }
    0
}

pub(crate) static NEXT_NOTIFY_TOKEN: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(1);

pub(crate) extern "C" fn darwin_notify_register_dispatch(
    _name: *const c_char,
    out_token: *mut c_int,
    _queue: *const c_void,
    _handler: *const c_void,
) -> u32 {
    if !out_token.is_null() {
        unsafe { *out_token = NEXT_NOTIFY_TOKEN.fetch_add(1, Ordering::Relaxed) };
    }
    0
}

pub(crate) extern "C" fn darwin_notify_register_fd(
    _name: *const c_char,
    _notify_fd: *mut c_int,
    _flags: c_int,
    out_token: *mut c_int,
) -> u32 {
    if !out_token.is_null() {
        unsafe { *out_token = NEXT_NOTIFY_TOKEN.fetch_add(1, Ordering::Relaxed) };
    }
    0
}

pub(crate) extern "C" fn darwin_notify_register_check(_name: *const c_char, out_token: *mut c_int) -> u32 {
    if !out_token.is_null() {
        unsafe { *out_token = NEXT_NOTIFY_TOKEN.fetch_add(1, Ordering::Relaxed) };
    }
    0
}

pub(crate) extern "C" fn darwin_notify_check(_token: c_int, check: *mut c_int) -> u32 {
    if !check.is_null() {
        unsafe { *check = 0 };
    }
    0
}

pub(crate) extern "C" fn darwin_notify_get_state(_token: c_int, state: *mut u64) -> u32 {
    if !state.is_null() {
        unsafe { *state = 0 };
    }
    0
}

pub(crate) extern "C" fn darwin_notify_ok_u32() -> u32 {
    0
}

pub(crate) extern "C" fn darwin_change_fdguard_np(
    _fd: c_int,
    _guard: *const u64,
    _guardflags: u32,
    _nguard: *const u64,
    _nguardflags: u32,
    _fdflagsp: *mut c_int,
) -> c_int {
    0
}

pub(crate) extern "C" fn darwin_guarded_close_np(fd: c_int, _guard: *const u64) -> c_int {
    unsafe { close(fd) }
}

pub(crate) extern "C" fn darwin_csr_get_active_config(config: *mut u32) -> c_int {
    if !config.is_null() {
        unsafe { *config = 0 };
    }
    0
}

pub(crate) extern "C" fn darwin_gethostuuid(uuid: *mut u8, _wait: *const Timespec) -> c_int {
    if !uuid.is_null() {
        const HOST_UUID: [u8; 16] = [
            0x4d, 0x41, 0x43, 0x52, 0x55, 0x4e, 0x40, 0x00, 0x80, 0x00, 0x01, 0x02, 0x03, 0x04,
            0x05, 0x06,
        ];
        unsafe { core::ptr::copy_nonoverlapping(HOST_UUID.as_ptr(), uuid, 16) };
    }
    0
}

pub(crate) extern "C" fn darwin_getpeereid(_fd: c_int, euid: *mut u32, egid: *mut u32) -> c_int {
    if !euid.is_null() {
        unsafe { *euid = geteuid() };
    }
    if !egid.is_null() {
        unsafe { *egid = getegid() };
    }
    0
}

pub(crate) extern "C" fn darwin_responsibility_get_pid_responsible_for_pid(pid: c_int) -> c_int {
    pid
}

pub(crate) extern "C" fn darwin_raise(sig: c_int) -> c_int {
    let lsig = darwin_to_linux_signal(sig);
    let rc = unsafe { raise(lsig) };
    if rc != 0 {
        sync_errno_from_host();
    }
    rc
}

pub(crate) extern "C" fn darwin_futimens(fd: c_int, times: *const Timespec) -> c_int {
    if times.is_null() {
        let rc = unsafe { futimens(fd, core::ptr::null()) };
        if rc != 0 {
            sync_errno_from_host();
        }
        return rc;
    }
    const DARWIN_UTIME_NOW: i64 = -1;
    const DARWIN_UTIME_OMIT: i64 = -2;
    const LINUX_UTIME_NOW: i64 = 0x3fff_ffff;
    const LINUX_UTIME_OMIT: i64 = 0x3fff_fffe;
    let mut translated = [
        Timespec { tv_sec: 0, tv_nsec: 0 },
        Timespec { tv_sec: 0, tv_nsec: 0 },
    ];
    for i in 0..2 {
        let t = unsafe { *times.add(i) };
        let nsec = match t.tv_nsec {
            DARWIN_UTIME_NOW => LINUX_UTIME_NOW,
            DARWIN_UTIME_OMIT => LINUX_UTIME_OMIT,
            other => other,
        };
        translated[i] = Timespec {
            tv_sec: t.tv_sec,
            tv_nsec: nsec,
        };
    }
    let rc = unsafe { futimens(fd, translated.as_ptr()) };
    if rc != 0 {
        sync_errno_from_host();
    }
    rc
}

pub(crate) extern "C" fn darwin_madvise(addr: *mut c_void, len: usize, advice: c_int) -> c_int {
    let linux_advice = match advice {
        0 => 0, // MADV_NORMAL
        1 => 1, // MADV_RANDOM
        2 => 2, // MADV_SEQUENTIAL
        3 => 3, // MADV_WILLNEED
        4 => 4, // MADV_DONTNEED
        5 => 8, // MADV_FREE
        6 => return 0, // MADV_ZERO_WIRED_PAGES (no-op on Linux)
        7 => 8, // MADV_FREE_REUSABLE -> MADV_FREE
        8 => return 0, // MADV_FREE_REUSE (no-op on Linux)
        _ => return 0,
    };
    let rc = unsafe { madvise(addr, len, linux_advice) };
    if rc != 0 {
        if linux_advice == 8 {
            // Older kernels return EINVAL for MADV_FREE; treat as advisory no-op.
            return 0;
        }
        sync_errno_from_host();
    }
    rc
}

pub(crate) extern "C" fn darwin_posix_madvise(
    addr: *mut c_void,
    len: usize,
    advice: c_int,
) -> c_int {
    let rc = unsafe { posix_madvise(addr, len, advice) };
    if rc != 0 {
        linux_to_darwin_errno(rc)
    } else {
        0
    }
}

pub(crate) extern "C" fn darwin_pthread_setcancelstate(
    state: c_int,
    oldstate: *mut c_int,
) -> c_int {
    // Darwin: PTHREAD_CANCEL_ENABLE = 1, PTHREAD_CANCEL_DISABLE = 0
    // Linux:  PTHREAD_CANCEL_ENABLE = 0, PTHREAD_CANCEL_DISABLE = 1
    let linux_state = match state {
        1 => 0,
        0 => 1,
        _ => return DARWIN_EINVAL,
    };
    let mut linux_old: c_int = 0;
    let rc = unsafe { pthread_setcancelstate(linux_state, &raw mut linux_old) };
    if rc != 0 {
        return linux_to_darwin_errno(rc);
    }
    if !oldstate.is_null() {
        let darwin_old = match linux_old {
            0 => 1,
            1 => 0,
            other => other,
        };
        unsafe { *oldstate = darwin_old };
    }
    0
}

#[repr(C)]
struct LinuxLconv {
    decimal_point: *mut c_char,
    thousands_sep: *mut c_char,
    grouping: *mut c_char,
    int_curr_symbol: *mut c_char,
    currency_symbol: *mut c_char,
    mon_decimal_point: *mut c_char,
    mon_thousands_sep: *mut c_char,
    mon_grouping: *mut c_char,
    positive_sign: *mut c_char,
    negative_sign: *mut c_char,
    int_frac_digits: c_char,
    frac_digits: c_char,
    p_cs_precedes: c_char,
    p_sep_by_space: c_char,
    n_cs_precedes: c_char,
    n_sep_by_space: c_char,
    p_sign_posn: c_char,
    n_sign_posn: c_char,
    int_p_cs_precedes: c_char,
    int_p_sep_by_space: c_char,
    int_n_cs_precedes: c_char,
    int_n_sep_by_space: c_char,
    int_p_sign_posn: c_char,
    int_n_sign_posn: c_char,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct DarwinLconv {
    pub(crate) decimal_point: *mut c_char,
    pub(crate) thousands_sep: *mut c_char,
    pub(crate) grouping: *mut c_char,
    pub(crate) int_curr_symbol: *mut c_char,
    pub(crate) currency_symbol: *mut c_char,
    pub(crate) mon_decimal_point: *mut c_char,
    pub(crate) mon_thousands_sep: *mut c_char,
    pub(crate) mon_grouping: *mut c_char,
    pub(crate) positive_sign: *mut c_char,
    pub(crate) negative_sign: *mut c_char,
    pub(crate) int_frac_digits: c_char,
    pub(crate) frac_digits: c_char,
    pub(crate) p_cs_precedes: c_char,
    pub(crate) p_sep_by_space: c_char,
    pub(crate) n_cs_precedes: c_char,
    pub(crate) n_sep_by_space: c_char,
    pub(crate) p_sign_posn: c_char,
    pub(crate) n_sign_posn: c_char,
    pub(crate) int_p_cs_precedes: c_char,
    pub(crate) int_n_cs_precedes: c_char,
    pub(crate) int_p_sep_by_space: c_char,
    pub(crate) int_n_sep_by_space: c_char,
    pub(crate) int_p_sign_posn: c_char,
    pub(crate) int_n_sign_posn: c_char,
}

impl DarwinLconv {
    const fn zeroed() -> Self {
        Self {
            decimal_point: core::ptr::null_mut(),
            thousands_sep: core::ptr::null_mut(),
            grouping: core::ptr::null_mut(),
            int_curr_symbol: core::ptr::null_mut(),
            currency_symbol: core::ptr::null_mut(),
            mon_decimal_point: core::ptr::null_mut(),
            mon_thousands_sep: core::ptr::null_mut(),
            mon_grouping: core::ptr::null_mut(),
            positive_sign: core::ptr::null_mut(),
            negative_sign: core::ptr::null_mut(),
            int_frac_digits: 0,
            frac_digits: 0,
            p_cs_precedes: 0,
            p_sep_by_space: 0,
            n_cs_precedes: 0,
            n_sep_by_space: 0,
            p_sign_posn: 0,
            n_sign_posn: 0,
            int_p_cs_precedes: 0,
            int_n_cs_precedes: 0,
            int_p_sep_by_space: 0,
            int_n_sep_by_space: 0,
            int_p_sign_posn: 0,
            int_n_sign_posn: 0,
        }
    }
}

pub(crate) extern "C" fn darwin_localeconv() -> *mut c_void {
    thread_local! {
        static LCONV: std::cell::UnsafeCell<DarwinLconv> =
            const { std::cell::UnsafeCell::new(DarwinLconv::zeroed()) };
    }
    let src_ptr = unsafe { localeconv() } as *const LinuxLconv;
    if src_ptr.is_null() {
        return core::ptr::null_mut();
    }
    let src = unsafe { &*src_ptr };
    LCONV.with(|cell| {
        let dst = cell.get();
        unsafe {
            *dst = DarwinLconv {
                decimal_point: src.decimal_point,
                thousands_sep: src.thousands_sep,
                grouping: src.grouping,
                int_curr_symbol: src.int_curr_symbol,
                currency_symbol: src.currency_symbol,
                mon_decimal_point: src.mon_decimal_point,
                mon_thousands_sep: src.mon_thousands_sep,
                mon_grouping: src.mon_grouping,
                positive_sign: src.positive_sign,
                negative_sign: src.negative_sign,
                int_frac_digits: src.int_frac_digits,
                frac_digits: src.frac_digits,
                p_cs_precedes: src.p_cs_precedes,
                p_sep_by_space: src.p_sep_by_space,
                n_cs_precedes: src.n_cs_precedes,
                n_sep_by_space: src.n_sep_by_space,
                p_sign_posn: src.p_sign_posn,
                n_sign_posn: src.n_sign_posn,
                int_p_cs_precedes: src.int_p_cs_precedes,
                int_n_cs_precedes: src.int_n_cs_precedes,
                int_p_sep_by_space: src.int_p_sep_by_space,
                int_n_sep_by_space: src.int_n_sep_by_space,
                int_p_sign_posn: src.int_p_sign_posn,
                int_n_sign_posn: src.int_n_sign_posn,
            };
        }
        dst as *mut c_void
    })
}
