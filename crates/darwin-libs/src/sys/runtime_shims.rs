use super::*;

// ============================================================================
// Math strets, availability checks, Mach semaphores & remaining ABI shims
// ============================================================================

#[repr(C)]
pub(crate) struct DarwinDouble2 {
    pub(crate) sinval: f64,
    pub(crate) cosval: f64,
}

#[repr(C)]
pub(crate) struct DarwinFloat2 {
    pub(crate) sinval: f32,
    pub(crate) cosval: f32,
}

pub(crate) extern "C" fn darwin_sincos_stret(x: f64) -> DarwinDouble2 {
    unsafe {
        DarwinDouble2 {
            sinval: sin(x),
            cosval: cos(x),
        }
    }
}

pub(crate) extern "C" fn darwin_sincosf_stret(x: f32) -> DarwinFloat2 {
    unsafe {
        DarwinFloat2 {
            sinval: sinf(x),
            cosval: cosf(x),
        }
    }
}

pub(crate) extern "C" fn darwin_availability_version_check(count: u32, versions: *const u32) -> u8 {
    if count == 0 || versions.is_null() {
        return 1;
    }
    let os_packed = darwin_sys::os_version::active_os_strings().packed_version;
    let v = unsafe { *versions };
    if v <= os_packed { 1 } else { 0 }
}

pub(crate) type MachSemEntry = Arc<(Mutex<i32>, Condvar)>;
pub(crate) static MACH_SEMS: OnceLock<Mutex<HashMap<u32, MachSemEntry>>> = OnceLock::new();
pub(crate) static NEXT_MACH_SEM_PORT: AtomicU32 = AtomicU32::new(0x1000);

pub(crate) fn mach_sem_table() -> &'static Mutex<HashMap<u32, MachSemEntry>> {
    MACH_SEMS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(crate) extern "C" fn darwin_semaphore_create(
    _task: u32,
    semaphore: *mut u32,
    _policy: c_int,
    value: c_int,
) -> c_int {
    if semaphore.is_null() || value < 0 {
        return 4; // KERN_INVALID_ARGUMENT
    }
    let port = NEXT_MACH_SEM_PORT.fetch_add(1, Ordering::Relaxed);
    let entry = Arc::new((Mutex::new(value), Condvar::new()));
    mach_sem_table().lock().unwrap().insert(port, entry);
    unsafe { *semaphore = port };
    0
}

pub(crate) extern "C" fn darwin_semaphore_destroy(_task: u32, semaphore: u32) -> c_int {
    if mach_sem_table().lock().unwrap().remove(&semaphore).is_some() {
        0
    } else {
        4
    }
}

pub(crate) extern "C" fn darwin_semaphore_signal(semaphore: u32) -> c_int {
    let entry = mach_sem_table().lock().unwrap().get(&semaphore).cloned();
    let Some(entry) = entry else {
        return 4;
    };
    let mut count = entry.0.lock().unwrap();
    *count += 1;
    entry.1.notify_one();
    0
}

pub(crate) extern "C" fn darwin_semaphore_wait(semaphore: u32) -> c_int {
    let entry = mach_sem_table().lock().unwrap().get(&semaphore).cloned();
    let Some(entry) = entry else {
        return 4;
    };
    let mut count = entry.0.lock().unwrap();
    while *count <= 0 {
        count = entry.1.wait(count).unwrap();
    }
    *count -= 1;
    0
}

pub(crate) extern "C" fn darwin_semaphore_timedwait(semaphore: u32, wait_time_packed: u64) -> c_int {
    let entry = mach_sem_table().lock().unwrap().get(&semaphore).cloned();
    let Some(entry) = entry else {
        return 4;
    };
    let tv_sec = (wait_time_packed & 0xffff_ffff) as u32 as u64;
    let tv_nsec = ((wait_time_packed >> 32) & 0xffff_ffff) as i32;
    let nanos = (tv_sec.saturating_mul(1_000_000_000)).saturating_add(tv_nsec.max(0) as u64);
    let dur = Duration::from_nanos(nanos);

    let mut count = entry.0.lock().unwrap();
    if *count > 0 {
        *count -= 1;
        return 0;
    }
    let deadline = std::time::Instant::now() + dur;
    while *count <= 0 {
        let Some(rem) = deadline.checked_duration_since(std::time::Instant::now()) else {
            return 49; // KERN_OPERATION_TIMED_OUT
        };
        let (g, res) = entry.1.wait_timeout(count, rem).unwrap();
        count = g;
        if *count > 0 {
            *count -= 1;
            return 0;
        }
        if res.timed_out() {
            return 49;
        }
    }
    *count -= 1;
    0
}

pub(crate) extern "C" fn darwin_pthread_threadid_np(thread: usize, thread_id: *mut u64) -> c_int {
    if thread_id.is_null() {
        return DARWIN_EINVAL;
    }
    let tid = if thread == 0 {
        unsafe { pthread_self() as u64 }
    } else {
        thread as u64
    };
    unsafe { *thread_id = tid };
    0
}

pub(crate) extern "C" fn darwin_memset_s(s: *mut c_void, smax: usize, c: c_int, n: usize) -> c_int {
    if s.is_null() {
        return DARWIN_EINVAL;
    }
    if n > smax {
        unsafe { core::ptr::write_bytes(s as *mut u8, c as u8, smax) };
        core::hint::black_box(s);
        return DARWIN_EINVAL;
    }
    if n > 0 {
        unsafe { core::ptr::write_bytes(s as *mut u8, c as u8, n) };
        core::hint::black_box(s);
    }
    0
}

pub(crate) extern "C" fn darwin_swbuf(c: c_int, fp: *mut c_void) -> c_int {
    unsafe { fputc(c, fp) }
}

pub(crate) extern "C" fn darwin_proc_name(pid: c_int, buffer: *mut c_char, buffersize: u32) -> c_int {
    if buffer.is_null() || buffersize == 0 {
        return 0;
    }
    let name = if pid <= 0 || pid == unsafe { getpid() } {
        let exe = get_executable_path();
        std::path::Path::new(&exe)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("macrun")
            .to_string()
    } else {
        std::fs::read_to_string(format!("/proc/{pid}/comm"))
            .map(|s| s.trim_end().to_string())
            .unwrap_or_default()
    };
    if name.is_empty() {
        return 0;
    }
    let bytes = name.as_bytes();
    let copy_len = bytes.len().min((buffersize as usize).saturating_sub(1));
    unsafe {
        core::ptr::copy_nonoverlapping(bytes.as_ptr(), buffer as *mut u8, copy_len);
        *buffer.add(copy_len) = 0;
    }
    copy_len as c_int
}

pub(crate) extern "C" fn darwin_proc_pidpath(pid: c_int, buffer: *mut c_void, buffersize: u32) -> c_int {
    if buffer.is_null() {
        set_darwin_errno(darwin_abi::errno::DARWIN_EFAULT);
        return 0;
    }
    if buffersize == 0 {
        set_darwin_errno(darwin_abi::errno::DARWIN_ENOMEM);
        return 0;
    }
    if pid <= 0 {
        set_darwin_errno(darwin_abi::errno::DARWIN_ESRCH);
        return 0;
    }

    let path = if pid == unsafe { getpid() } {
        let exe = get_executable_path();
        if !exe.is_empty() {
            exe
        } else {
            match std::fs::read_link("/proc/self/exe") {
                Ok(p) => p.to_string_lossy().into_owned(),
                Err(e) => {
                    set_darwin_errno(linux_to_darwin_errno(e.raw_os_error().unwrap_or(5)));
                    return 0;
                }
            }
        }
    } else {
        match std::fs::read_link(format!("/proc/{pid}/exe")) {
            Ok(p) => p.to_string_lossy().into_owned(),
            Err(e) => {
                if !std::path::Path::new(&format!("/proc/{pid}")).exists() {
                    set_darwin_errno(darwin_abi::errno::DARWIN_ESRCH);
                } else {
                    set_darwin_errno(linux_to_darwin_errno(e.raw_os_error().unwrap_or(5)));
                }
                return 0;
            }
        }
    };

    let bytes = path.as_bytes();
    if bytes.len() + 1 > buffersize as usize {
        set_darwin_errno(darwin_abi::errno::DARWIN_ENOMEM);
        return 0;
    }

    let dst = buffer as *mut u8;
    unsafe {
        core::ptr::copy_nonoverlapping(bytes.as_ptr(), dst, bytes.len());
        *dst.add(bytes.len()) = 0;
    }
    bytes.len() as c_int
}

pub(crate) fn fill_proc_bsdinfo(pid: c_int, dst: *mut u8) {
    unsafe { core::ptr::write_bytes(dst, 0, 136) };
    let self_pid = unsafe { getpid() };
    let ppid = if pid == self_pid {
        unsafe { getppid() }
    } else {
        1
    };
    let uid = unsafe { getuid() };
    let gid = unsafe { getgid() };
    let comm = if pid == self_pid {
        let exe = get_executable_path();
        std::path::Path::new(&exe)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("macrun")
            .to_string()
    } else {
        std::fs::read_to_string(format!("/proc/{pid}/comm"))
            .map(|s| s.trim_end().to_string())
            .unwrap_or_default()
    };
    unsafe {
        core::ptr::write_unaligned(dst.add(4) as *mut u32, 2); // SRUN
        core::ptr::write_unaligned(dst.add(12) as *mut u32, pid as u32);
        core::ptr::write_unaligned(dst.add(16) as *mut u32, ppid as u32);
        core::ptr::write_unaligned(dst.add(20) as *mut u32, uid);
        core::ptr::write_unaligned(dst.add(24) as *mut u32, gid);
        core::ptr::write_unaligned(dst.add(28) as *mut u32, uid);
        core::ptr::write_unaligned(dst.add(32) as *mut u32, gid);
        core::ptr::write_unaligned(dst.add(36) as *mut u32, uid);
        core::ptr::write_unaligned(dst.add(40) as *mut u32, gid);
        let cb = comm.as_bytes();
        let c16 = cb.len().min(15);
        core::ptr::copy_nonoverlapping(cb.as_ptr(), dst.add(48), c16);
        let c32 = cb.len().min(31);
        core::ptr::copy_nonoverlapping(cb.as_ptr(), dst.add(64), c32);
    }
}

pub(crate) fn fill_proc_taskinfo(dst: *mut u8) {
    unsafe { core::ptr::write_bytes(dst, 0, 96) };
    if let Ok(s) = std::fs::read_to_string("/proc/self/statm") {
        let mut it = s.split_whitespace();
        let vsize = it.next().and_then(|v| v.parse::<u64>().ok()).unwrap_or(1024) * 4096;
        let rss = it.next().and_then(|v| v.parse::<u64>().ok()).unwrap_or(512) * 4096;
        unsafe {
            core::ptr::write_unaligned(dst.add(0) as *mut u64, vsize);
            core::ptr::write_unaligned(dst.add(8) as *mut u64, rss);
        }
    }
}

pub(crate) extern "C" fn darwin_proc_pidinfo(
    pid: c_int,
    flavor: c_int,
    _arg: u64,
    buffer: *mut c_void,
    buffersize: c_int,
) -> c_int {
    if buffer.is_null() || buffersize <= 0 {
        set_darwin_errno(darwin_abi::errno::DARWIN_EINVAL);
        return 0;
    }
    let self_pid = unsafe { getpid() };
    let effective_pid = if pid <= 0 { self_pid } else { pid };
    if effective_pid != self_pid && !std::path::Path::new(&format!("/proc/{effective_pid}")).exists()
    {
        set_darwin_errno(darwin_abi::errno::DARWIN_ESRCH);
        return 0;
    }

    let dst = buffer as *mut u8;
    match flavor {
        // PROC_PIDLISTFDS = 1
        1 => 0,
        // PROC_PIDTASKALLINFO = 2 (232 bytes)
        2 => {
            if buffersize < 232 {
                set_darwin_errno(darwin_abi::errno::DARWIN_ENOMEM);
                return 0;
            }
            fill_proc_bsdinfo(effective_pid, dst);
            fill_proc_taskinfo(unsafe { dst.add(136) });
            232
        }
        // PROC_PIDTBSDINFO = 3 (136 bytes)
        3 => {
            if buffersize < 136 {
                set_darwin_errno(darwin_abi::errno::DARWIN_ENOMEM);
                return 0;
            }
            fill_proc_bsdinfo(effective_pid, dst);
            136
        }
        // PROC_PIDTASKINFO = 4 (96 bytes)
        4 => {
            if buffersize < 96 {
                set_darwin_errno(darwin_abi::errno::DARWIN_ENOMEM);
                return 0;
            }
            fill_proc_taskinfo(dst);
            96
        }
        // PROC_PIDTHREADINFO = 5 (104 bytes)
        5 => {
            if buffersize < 104 {
                set_darwin_errno(darwin_abi::errno::DARWIN_ENOMEM);
                return 0;
            }
            unsafe {
                core::ptr::write_bytes(dst, 0, 104);
                core::ptr::write_unaligned(dst.add(40) as *mut i32, 31); // pth_curpri
                core::ptr::write_unaligned(dst.add(52) as *mut i32, 1); // TH_STATE_RUNNING
            }
            104
        }
        // PROC_PIDVNODEPATHINFO = 9 (2352 bytes)
        9 => {
            if buffersize < 2352 {
                set_darwin_errno(darwin_abi::errno::DARWIN_ENOMEM);
                return 0;
            }
            unsafe { core::ptr::write_bytes(dst, 0, 2352) };
            let cwd = std::env::current_dir()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|_| "/".to_string());
            let cwd_b = cwd.as_bytes();
            let cpy = cwd_b.len().min(1023);
            unsafe {
                core::ptr::copy_nonoverlapping(cwd_b.as_ptr(), dst.add(152), cpy);
                *dst.add(1176 + 152) = b'/';
            }
            2352
        }
        _ => {
            set_darwin_errno(darwin_abi::errno::DARWIN_EINVAL);
            0
        }
    }
}

pub(crate) extern "C" fn darwin_proc_regionfilename(
    pid: c_int,
    address: u64,
    buffer: *mut c_void,
    buffersize: u32,
) -> c_int {
    if buffer.is_null() || buffersize == 0 {
        return 0;
    }
    let self_pid = unsafe { getpid() };
    let path = if pid <= 0 || pid == self_pid {
        mach::region_path_for_address(address)
    } else {
        std::fs::read_to_string(format!("/proc/{pid}/maps"))
            .ok()
            .and_then(|maps| {
                for line in maps.lines() {
                    let mut parts = line.split_whitespace();
                    let range = parts.next()?;
                    let _perms = parts.next()?;
                    let _off = parts.next()?;
                    let _dev = parts.next();
                    let _inode = parts.next();
                    let p = parts.collect::<Vec<_>>().join(" ");
                    let (s, e) = range.split_once('-')?;
                    let start = u64::from_str_radix(s, 16).ok()?;
                    let end = u64::from_str_radix(e, 16).ok()?;
                    if address >= start && address < end && !p.is_empty() && !p.starts_with('[') {
                        return Some(p);
                    }
                }
                None
            })
    };
    let Some(p) = path else {
        return 0;
    };
    let bytes = p.as_bytes();
    let copy_len = bytes.len().min((buffersize as usize).saturating_sub(1));
    let dst = buffer as *mut u8;
    unsafe {
        core::ptr::copy_nonoverlapping(bytes.as_ptr(), dst, copy_len);
        *dst.add(copy_len) = 0;
    }
    copy_len as c_int
}

pub(crate) extern "C" fn darwin_proc_listpids(
    _proc_type: u32,
    _typeinfo: u32,
    buffer: *mut c_void,
    buffersize: c_int,
) -> c_int {
    if !buffer.is_null() && buffersize >= 4 {
        unsafe { *(buffer as *mut c_int) = getpid() };
    }
    4
}

pub(crate) extern "C" fn darwin_proc_get_wakemon_params(
    _pid: c_int,
    rate_hz: *mut c_int,
    flags: *mut c_int,
) -> c_int {
    if !rate_hz.is_null() {
        unsafe { *rate_hz = -1 };
    }
    if !flags.is_null() {
        unsafe { *flags = 0 };
    }
    0
}

pub(crate) extern "C" fn darwin_proc_rlimit_control(
    _pid: c_int,
    _flavor: c_int,
    _arg: *mut c_void,
) -> c_int {
    0
}

pub(crate) extern "C" fn darwin_ns_get_environ() -> *mut *mut *mut c_char {
    &raw mut environ
}

pub(crate) extern "C" fn darwin_getpagesize() -> c_int {
    4096
}

#[repr(transparent)]
pub(crate) struct SyncCStr(pub(crate) *const c_char);
unsafe impl Sync for SyncCStr {}

pub(crate) static APP_SANDBOX_READ: SyncCStr = SyncCStr(c"com.apple.app-sandbox.read".as_ptr());
pub(crate) static APP_SANDBOX_READ_WRITE: SyncCStr = SyncCStr(c"com.apple.app-sandbox.read-write".as_ptr());
pub(crate) static K_SBX_PROFILE_PURE_COMP: SyncCStr = SyncCStr(c"pure-computation".as_ptr());

pub(crate) static SANDBOX_ACTIVE: AtomicBool = AtomicBool::new(false);

pub(crate) extern "C" fn darwin_sandbox_init(
    _profile: *const c_char,
    _flags: u64,
    errorbuf: *mut *mut c_char,
) -> c_int {
    if !errorbuf.is_null() {
        unsafe { *errorbuf = core::ptr::null_mut() };
    }
    SANDBOX_ACTIVE.store(true, Ordering::Release);
    0
}

pub(crate) extern "C" fn darwin_sandbox_init_with_parameters(
    _profile: *const c_char,
    _flags: u64,
    _params: *const *const c_char,
    errorbuf: *mut *mut c_char,
) -> c_int {
    if !errorbuf.is_null() {
        unsafe { *errorbuf = core::ptr::null_mut() };
    }
    SANDBOX_ACTIVE.store(true, Ordering::Release);
    0
}

pub(crate) extern "C" fn darwin_sandbox_check(_pid: c_int, op: *const c_char, _stype: c_int) -> c_int {
    if op.is_null() {
        if SANDBOX_ACTIVE.load(Ordering::Acquire) {
            1
        } else {
            0
        }
    } else {
        0
    }
}

pub(crate) extern "C" fn darwin_sandbox_free_error(_errorbuf: *mut c_char) {}

pub(crate) extern "C" fn darwin_sandbox_extension_consume(_token: *const c_char) -> i64 {
    1
}

pub(crate) extern "C" fn darwin_sandbox_extension_release(_handle: i64) -> c_int {
    0
}

pub(crate) extern "C" fn darwin_sandbox_extension_issue_file(
    _ext_class: *const c_char,
    _path: *const c_char,
    _flags: u32,
) -> *mut c_char {
    unsafe { strdup(c"macrun-sandbox-token".as_ptr()) }
}

pub(crate) extern "C" fn darwin_sandbox_ms(_policy: *const c_char, _call: c_int) -> c_int {
    0
}

#[repr(C)]
pub(crate) struct DarwinSandboxParams {
    pub(crate) _reserved: usize,
}

#[repr(C)]
pub(crate) struct DarwinSandboxProfile {
    pub(crate) builtin: *const c_char,
    pub(crate) data: *const u8,
    pub(crate) size: usize,
}

pub(crate) extern "C" fn darwin_sandbox_create_params() -> *mut c_void {
    Box::into_raw(Box::new(DarwinSandboxParams { _reserved: 0 })) as *mut c_void
}

pub(crate) extern "C" fn darwin_sandbox_set_param(
    _params: *mut c_void,
    _key: *const c_char,
    _value: *const c_char,
) -> c_int {
    0
}

pub(crate) extern "C" fn darwin_sandbox_free_params(params: *mut c_void) {
    if !params.is_null() {
        unsafe {
            drop(Box::from_raw(params as *mut DarwinSandboxParams));
        }
    }
}

pub(crate) extern "C" fn darwin_sandbox_compile_string(
    _data: *const c_char,
    _params: *mut c_void,
    errorbuf: *mut *mut c_char,
) -> *mut c_void {
    if !errorbuf.is_null() {
        unsafe { *errorbuf = core::ptr::null_mut() };
    }
    Box::into_raw(Box::new(DarwinSandboxProfile {
        builtin: core::ptr::null(),
        data: b"macrun-sandbox\0".as_ptr(),
        size: 14,
    })) as *mut c_void
}

pub(crate) extern "C" fn darwin_sandbox_apply(_profile: *mut c_void) -> c_int {
    SANDBOX_ACTIVE.store(true, Ordering::Release);
    0
}

pub(crate) extern "C" fn darwin_sandbox_free_profile(profile: *mut c_void) {
    if !profile.is_null() {
        unsafe {
            drop(Box::from_raw(profile as *mut DarwinSandboxProfile));
        }
    }
}


// ============================================================================
// Low-level Darwin runtime hooks used by `libswiftCore.dylib`
// ============================================================================

pub(crate) static mut DARWIN_ARGC_CELL: c_int = 1;
pub(crate) static DARWIN_ARGV0: &CStr = c"macrun";
pub(crate) static mut DARWIN_ARGV_STORAGE: [*const c_char; 2] = [DARWIN_ARGV0.as_ptr(), core::ptr::null()];
pub(crate) static mut DARWIN_ARGV_PTR: *mut *const c_char = &raw mut DARWIN_ARGV_STORAGE as *mut *const c_char;

/// Populate `_NSGetArgc()` / `_NSGetArgv()` with the guest executable's real `argc`/`argv`
/// before entering `LC_MAIN` (required by Rust `std::env::args()` and Swift `CommandLine.arguments`).
pub fn set_darwin_argc_argv(argc: c_int, argv: *mut *const c_char) {
    unsafe {
        DARWIN_ARGC_CELL = argc;
        if !argv.is_null() {
            DARWIN_ARGV_PTR = argv;
        }
    }
}

pub(crate) extern "C" fn darwin_ns_get_argc() -> *mut c_int {
    &raw mut DARWIN_ARGC_CELL
}

pub(crate) extern "C" fn darwin_ns_get_argv() -> *mut *mut *const c_char {
    &raw mut DARWIN_ARGV_PTR
}

pub(crate) extern "C" fn darwin_ns_get_mach_execute_header() -> *const c_void {
    MAIN_IMAGE_HEADER.load(std::sync::atomic::Ordering::Relaxed) as *const c_void
}

pub(crate) extern "C" fn darwin_dyld_is_objc_constant(_ptr: *const c_void) -> u8 {
    0
}

pub(crate) extern "C" fn darwin_csops(
    _pid: c_int,
    ops: u32,
    useraddr: *mut c_void,
    usersize: usize,
) -> c_int {
    // CS_OPS_STATUS = 0: report CS_VALID (1)
    if ops == 0 && !useraddr.is_null() && usersize >= 4 {
        unsafe { *(useraddr as *mut u32) = 1 };
        return 0;
    }
    -1
}

pub(crate) extern "C" fn darwin_issetugid() -> c_int {
    0
}

pub(crate) extern "C" fn darwin_malloc_good_size(size: usize) -> usize {
    if size <= 16 {
        16
    } else {
        (size + 15) & !15
    }
}

pub(crate) extern "C" fn darwin_malloc_zone_from_ptr(_ptr: *const c_void) -> *const c_void {
    (&raw mut DARWIN_DEFAULT_MALLOC_ZONE) as *const c_void
}

pub(crate) extern "C" fn darwin_os_signpost_id_generate(_log: *const c_void) -> u64 {
    pub(crate) static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

#[repr(C)]
pub(crate) struct OsSystemVersion {
    pub(crate) major: u32,
    pub(crate) minor: u32,
    pub(crate) patch: u32,
}

pub(crate) extern "C" fn darwin_os_system_version_get_current_version(out: *mut OsSystemVersion) -> c_int {
    if out.is_null() {
        return -1;
    }
    let ver = darwin_sys::os_version::active_os_strings().os_version_str();
    let mut parts = ver.split('.').filter_map(|p| p.parse::<u32>().ok());
    let major = parts.next().unwrap_or(14);
    let minor = parts.next().unwrap_or(6);
    let patch = parts.next().unwrap_or(1);
    unsafe {
        (*out) = OsSystemVersion { major, minor, patch };
    }
    0
}

pub(crate) extern "C" fn darwin_pthread_key_init_np(
    _key: usize,
    _destructor: *const c_void,
) -> c_int {
    0
}

// Pure-Rust RFC 1321 MD5 for CommonCrypto `_CC_MD5`
pub(crate) extern "C" fn darwin_cc_md5(data: *const u8, len: u32, md: *mut u8) -> *mut u8 {
    pub(crate) static FALLBACK_MD: std::sync::Mutex<[u8; 16]> = std::sync::Mutex::new([0u8; 16]);
    let input = if data.is_null() || len == 0 {
        &[][..]
    } else {
        unsafe { core::slice::from_raw_parts(data, len as usize) }
    };
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22,
        5,  9, 14, 20, 5,  9, 14, 20, 5,  9, 14, 20, 5,  9, 14, 20,
        4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23,
        6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    const K: [u32; 64] = [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613, 0xfd469501,
        0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193, 0xa679438e, 0x49b40821,
        0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d, 0x02441453, 0xd8a1e681, 0xe7d3fbc8,
        0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed, 0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a,
        0xfffa3942, 0x8771f681, 0x6d9d6122, 0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70,
        0x289b7ec6, 0xeaa127fa, 0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665,
        0xf4292244, 0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
        0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb, 0xeb86d391,
    ];
    let mut msg = input.to_vec();
    let bit_len = (msg.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_le_bytes());

    let (mut a0, mut b0, mut c0, mut d0): (u32, u32, u32, u32) =
        (0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476);
    for chunk in msg.chunks_exact(64) {
        let mut m = [0u32; 16];
        for i in 0..16 {
            m[i] = u32::from_le_bytes(chunk[4 * i..4 * i + 4].try_into().unwrap());
        }
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i {
                0..=15 => ((b & c) | ((!b) & d), i),
                16..=31 => ((d & b) | ((!d) & c), (5 * i + 1) % 16),
                32..=47 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | (!d)), (7 * i) % 16),
            };
            let f = f.wrapping_add(a).wrapping_add(K[i]).wrapping_add(m[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(f.rotate_left(S[i]));
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }
    let mut out = [0u8; 16];
    out[0..4].copy_from_slice(&a0.to_le_bytes());
    out[4..8].copy_from_slice(&b0.to_le_bytes());
    out[8..12].copy_from_slice(&c0.to_le_bytes());
    out[12..16].copy_from_slice(&d0.to_le_bytes());
    if !md.is_null() {
        unsafe { core::ptr::copy_nonoverlapping(out.as_ptr(), md, 16) };
        md
    } else {
        let mut g = FALLBACK_MD.lock().unwrap();
        *g = out;
        g.as_mut_ptr()
    }
}

pub(crate) extern "C" fn darwin_os_atomic_cas32(old_val: i32, new_val: i32, the_value: *mut i32) -> u8 {
    if the_value.is_null() { return 0; }
    let a = unsafe { &*(the_value as *const std::sync::atomic::AtomicI32) };
    u8::from(a.compare_exchange(old_val, new_val, std::sync::atomic::Ordering::SeqCst, std::sync::atomic::Ordering::SeqCst).is_ok())
}

pub(crate) extern "C" fn darwin_os_atomic_cas_ptr(old_val: *mut c_void, new_val: *mut c_void, the_value: *mut *mut c_void) -> u8 {
    if the_value.is_null() { return 0; }
    let a = unsafe { &*(the_value as *const std::sync::atomic::AtomicUsize) };
    u8::from(a.compare_exchange(old_val as usize, new_val as usize, std::sync::atomic::Ordering::SeqCst, std::sync::atomic::Ordering::SeqCst).is_ok())
}

pub(crate) extern "C" fn darwin_os_atomic_enqueue(list: *mut usize, new_elem: *mut u8, offset: usize) {
    if list.is_null() || new_elem.is_null() { return; }
    let head = unsafe { &*(list as *const std::sync::atomic::AtomicUsize) };
    loop {
        let cur = head.load(std::sync::atomic::Ordering::Acquire);
        unsafe { *(new_elem.add(offset) as *mut usize) = cur };
        if head.compare_exchange_weak(cur, new_elem as usize, std::sync::atomic::Ordering::AcqRel, std::sync::atomic::Ordering::Acquire).is_ok() {
            break;
        }
    }
}

pub(crate) extern "C" fn darwin_os_atomic_dequeue(list: *mut usize, offset: usize) -> *mut u8 {
    if list.is_null() { return core::ptr::null_mut(); }
    let head = unsafe { &*(list as *const std::sync::atomic::AtomicUsize) };
    loop {
        let cur = head.load(std::sync::atomic::Ordering::Acquire);
        if cur == 0 { return core::ptr::null_mut(); }
        let next = unsafe { *((cur as *const u8).add(offset) as *const usize) };
        if head.compare_exchange_weak(cur, next, std::sync::atomic::Ordering::AcqRel, std::sync::atomic::Ordering::Acquire).is_ok() {
            return cur as *mut u8;
        }
    }
}

pub(crate) extern "C" fn darwin_os_atomic_test_and_set(n: u32, addr: *mut u8) -> u8 {
    if addr.is_null() { return 0; }
    let byte_idx = (n / 8) as usize;
    let mask = 0x80u8 >> (n % 8);
    let a = unsafe { &*(addr.add(byte_idx) as *const std::sync::atomic::AtomicU8) };
    let prev = a.fetch_or(mask, std::sync::atomic::Ordering::SeqCst);
    u8::from((prev & mask) != 0)
}

pub(crate) extern "C" fn darwin_os_atomic_test_and_clear(n: u32, addr: *mut u8) -> u8 {
    if addr.is_null() { return 0; }
    let byte_idx = (n / 8) as usize;
    let mask = 0x80u8 >> (n % 8);
    let a = unsafe { &*(addr.add(byte_idx) as *const std::sync::atomic::AtomicU8) };
    let prev = a.fetch_and(!mask, std::sync::atomic::Ordering::SeqCst);
    u8::from((prev & mask) != 0)
}

pub(crate) extern "C" fn darwin_os_spin_lock_lock(lock: *mut i32) {
    if lock.is_null() { return; }
    let a = unsafe { &*(lock as *const std::sync::atomic::AtomicI32) };
    while a.compare_exchange_weak(0, 1, std::sync::atomic::Ordering::Acquire, std::sync::atomic::Ordering::Relaxed).is_err() {
        std::hint::spin_loop();
    }
}

pub(crate) extern "C" fn darwin_os_spin_lock_unlock(lock: *mut i32) {
    if lock.is_null() { return; }
    let a = unsafe { &*(lock as *const std::sync::atomic::AtomicI32) };
    a.store(0, std::sync::atomic::Ordering::Release);
}

pub(crate) extern "C" fn darwin_reallocf(ptr: *mut c_void, size: usize) -> *mut c_void {
    unsafe extern "C" {
        fn realloc(ptr: *mut c_void, size: usize) -> *mut c_void;
        fn free(ptr: *mut c_void);
    }
    let res = unsafe { realloc(ptr, size) };
    if res.is_null() && !ptr.is_null() {
        unsafe { free(ptr) };
    }
    res
}

pub(crate) extern "C" fn darwin_getmntinfo_r_np(mntbufp: *mut *mut c_void, _flags: c_int) -> c_int {
    if !mntbufp.is_null() {
        unsafe { *mntbufp = core::ptr::null_mut() };
    }
    0
}

pub(crate) extern "C" fn darwin_mach_wait_until(deadline: u64) -> c_int {
    let now = crate::mach::darwin_mach_absolute_time();
    if deadline > now {
        let diff = (deadline - now).min(5_000_000_000);
        std::thread::sleep(std::time::Duration::from_nanos(diff));
    }
    0
}

pub(crate) extern "C" fn darwin_voucher_adopt(_voucher: *mut c_void) -> *mut c_void {
    core::ptr::null_mut()
}

#[repr(C, align(16))]
pub(crate) struct AlignedFloat4x4([f32; 16]);

pub(crate) static MATRIX_IDENTITY_FLOAT4X4: AlignedFloat4x4 = AlignedFloat4x4([
    1.0, 0.0, 0.0, 0.0,
    0.0, 1.0, 0.0, 0.0,
    0.0, 0.0, 1.0, 0.0,
    0.0, 0.0, 0.0, 1.0,
]);
