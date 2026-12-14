//! Native ABI thunks for macOS `libSystem.B.dylib` and umbrella libraries.
//!
//! On x86_64, macOS and Linux share the System V AMD64 calling convention.
//! Functions whose C ABI matches identically (e.g. `printf`, `malloc`, `strlen`, `memcpy`)
//! bind directly to host libc/libm symbols, while functions with Darwin-specific flags,
//! structs, errno values, or semantics route through thin ABI translation thunks here.

pub mod appkit_ext;
pub mod audio;
pub mod avfoundation;
pub mod car;
pub mod cf;
pub mod cf_ext;
pub mod cg_ext;
pub mod dispatch;
pub mod foundation_ext;
pub mod framework_keys;
pub mod frameworks_tier1_ext;
pub mod frameworks_tier2_ext;
pub mod host_bridges;
pub mod kqueue;
pub mod launchd;
pub mod layout;
pub mod lzfse;
pub mod libcxx_sync;
pub mod libsystem_ext;
pub mod mach;
pub mod mdns;
pub mod media;
pub(crate) mod menubar;
pub mod net;
pub mod nib;
pub mod objc;
pub mod objc_extra;
pub mod objc_runtime_ext;
pub mod swift;
pub mod vdsp;
pub mod video_player;

use std::cell::Cell;
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_int, c_long, c_uint, c_ulong, c_void};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, LazyLock, Mutex, OnceLock, RwLock};
use std::time::Duration;

use darwin_abi::errno::{DARWIN_EAGAIN, DARWIN_EINVAL, linux_to_darwin_errno};
use darwin_abi::flags::{
    darwin_to_linux_clock_id, darwin_to_linux_mmap_flags, darwin_to_linux_open_flags,
    darwin_to_linux_signal,
};
use darwin_abi::stat::{DarwinStat64, LinuxStatX86_64, Timespec};
use darwin_abi::syscalls::DarwinSyscall;
use darwin_dyld::SymbolResolver;
use darwin_sys::linux::{
    NR_CLOCK_GETTIME, NR_FSTAT, NR_GETRANDOM, NR_LSTAT, NR_MMAP, NR_OPEN, NR_STAT,
    decode_linux_ret, raw_syscall2, raw_syscall3, raw_syscall6,
};
use darwin_sys::{SyscallResult, dispatch_darwin_syscall, sysctl, vfs};

thread_local! {
    static DARWIN_ERRNO: Cell<i32> = const { Cell::new(0) };
}

static EXECUTABLE_PATH: RwLock<String> = RwLock::new(String::new());
static MAIN_IMAGE_HEADER: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

#[unsafe(no_mangle)]
static DARWIN_STACK_CHK_GUARD: u64 = 0x000d_0a00_5a5a_cafe;

pub fn get_executable_path() -> String {
    EXECUTABLE_PATH
        .read()
        .map(|g| g.clone())
        .unwrap_or_default()
}

pub fn set_process_metadata(exe_path: &str, main_header_addr: usize) {
    if let Ok(mut guard) = EXECUTABLE_PATH.write() {
        *guard = exe_path.to_string();
    }
    MAIN_IMAGE_HEADER.store(main_header_addr, std::sync::atomic::Ordering::Relaxed);
}

#[inline]
pub(crate) fn set_darwin_errno(err: i32) {
    DARWIN_ERRNO.with(|e| e.set(err));
}

#[inline]
pub(crate) fn sync_errno_from_host() {
    let host_err = unsafe { *__errno_location() };
    set_darwin_errno(linux_to_darwin_errno(host_err));
}

// Host glibc / libm imports
#[link(name = "c")]
#[link(name = "m")]
#[link(name = "dl")]
unsafe extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;

    static mut stdin: *mut c_void;
    static mut stdout: *mut c_void;
    static mut stderr: *mut c_void;
    static mut environ: *mut *mut c_char;

    fn __errno_location() -> *mut c_int;

    // Stdio
    fn printf(fmt: *const c_char, ...) -> c_int;
    fn fprintf(stream: *mut c_void, fmt: *const c_char, ...) -> c_int;
    fn sprintf(s: *mut c_char, fmt: *const c_char, ...) -> c_int;
    fn snprintf(s: *mut c_char, n: usize, fmt: *const c_char, ...) -> c_int;
    fn vprintf(fmt: *const c_char, ap: *mut c_void) -> c_int;
    fn vfprintf(stream: *mut c_void, fmt: *const c_char, ap: *mut c_void) -> c_int;
    fn vsprintf(s: *mut c_char, fmt: *const c_char, ap: *mut c_void) -> c_int;
    fn vsnprintf(s: *mut c_char, n: usize, fmt: *const c_char, ap: *mut c_void) -> c_int;
    fn __snprintf_chk(
        s: *mut c_char,
        maxlen: usize,
        flag: c_int,
        slen: usize,
        fmt: *const c_char,
        ...
    ) -> c_int;
    fn __sprintf_chk(
        s: *mut c_char,
        flag: c_int,
        slen: usize,
        fmt: *const c_char,
        ...
    ) -> c_int;
    fn __vsnprintf_chk(
        s: *mut c_char,
        maxlen: usize,
        flag: c_int,
        slen: usize,
        fmt: *const c_char,
        ap: *mut c_void,
    ) -> c_int;
    fn __vsprintf_chk(
        s: *mut c_char,
        flag: c_int,
        slen: usize,
        fmt: *const c_char,
        ap: *mut c_void,
    ) -> c_int;
    fn puts(s: *const c_char) -> c_int;
    fn fputs(s: *const c_char, stream: *mut c_void) -> c_int;
    fn putchar(c: c_int) -> c_int;
    fn fputc(c: c_int, stream: *mut c_void) -> c_int;
    fn getchar() -> c_int;
    fn fgetc(stream: *mut c_void) -> c_int;
    fn fgets(s: *mut c_char, n: c_int, stream: *mut c_void) -> *mut c_char;
    fn getline(lineptr: *mut *mut c_char, n: *mut usize, stream: *mut c_void) -> isize;
    fn fopen(path: *const c_char, mode: *const c_char) -> *mut c_void;
    fn fdopen(fd: c_int, mode: *const c_char) -> *mut c_void;
    fn fclose(stream: *mut c_void) -> c_int;
    fn fread(ptr: *mut c_void, size: usize, nmemb: usize, stream: *mut c_void) -> usize;
    fn fwrite(ptr: *const c_void, size: usize, nmemb: usize, stream: *mut c_void) -> usize;
    fn fflush(stream: *mut c_void) -> c_int;
    fn fseek(stream: *mut c_void, offset: c_long, whence: c_int) -> c_int;
    fn ftell(stream: *mut c_void) -> c_long;
    fn rewind(stream: *mut c_void);
    fn feof(stream: *mut c_void) -> c_int;
    fn ferror(stream: *mut c_void) -> c_int;
    fn clearerr(stream: *mut c_void);
    fn fileno(stream: *mut c_void) -> c_int;
    fn setvbuf(stream: *mut c_void, buf: *mut c_char, mode: c_int, size: usize) -> c_int;
    fn perror(s: *const c_char);

    // Allocators
    fn malloc(size: usize) -> *mut c_void;
    fn calloc(nmemb: usize, size: usize) -> *mut c_void;
    fn realloc(ptr: *mut c_void, size: usize) -> *mut c_void;
    fn free(ptr: *mut c_void);
    fn posix_memalign(memptr: *mut *mut c_void, alignment: usize, size: usize) -> c_int;
    fn aligned_alloc(alignment: usize, size: usize) -> *mut c_void;
    fn malloc_usable_size(ptr: *mut c_void) -> usize;

    // Memory & strings
    fn memcpy(dst: *mut c_void, src: *const c_void, n: usize) -> *mut c_void;
    fn memmove(dst: *mut c_void, src: *const c_void, n: usize) -> *mut c_void;
    fn memset(s: *mut c_void, c: c_int, n: usize) -> *mut c_void;
    fn memcmp(s1: *const c_void, s2: *const c_void, n: usize) -> c_int;
    fn memchr(s: *const c_void, c: c_int, n: usize) -> *mut c_void;
    fn __memcpy_chk(dst: *mut c_void, src: *const c_void, n: usize, dstlen: usize) -> *mut c_void;
    fn __memmove_chk(dst: *mut c_void, src: *const c_void, n: usize, dstlen: usize)
    -> *mut c_void;
    fn __memset_chk(s: *mut c_void, c: c_int, n: usize, dstlen: usize) -> *mut c_void;
    fn __strcpy_chk(dst: *mut c_char, src: *const c_char, dstlen: usize) -> *mut c_char;
    fn __strncpy_chk(
        dst: *mut c_char,
        src: *const c_char,
        n: usize,
        dstlen: usize,
    ) -> *mut c_char;
    fn __strcat_chk(dst: *mut c_char, src: *const c_char, dstlen: usize) -> *mut c_char;

    fn strlen(s: *const c_char) -> usize;
    fn strnlen(s: *const c_char, maxlen: usize) -> usize;
    fn strcmp(s1: *const c_char, s2: *const c_char) -> c_int;
    fn strncmp(s1: *const c_char, s2: *const c_char, n: usize) -> c_int;
    fn strcasecmp(s1: *const c_char, s2: *const c_char) -> c_int;
    fn strncasecmp(s1: *const c_char, s2: *const c_char, n: usize) -> c_int;
    fn strcpy(dst: *mut c_char, src: *const c_char) -> *mut c_char;
    fn strncpy(dst: *mut c_char, src: *const c_char, n: usize) -> *mut c_char;
    fn strcat(dst: *mut c_char, src: *const c_char) -> *mut c_char;
    fn strncat(dst: *mut c_char, src: *const c_char, n: usize) -> *mut c_char;
    fn strchr(s: *const c_char, c: c_int) -> *mut c_char;
    fn strrchr(s: *const c_char, c: c_int) -> *mut c_char;
    fn strstr(haystack: *const c_char, needle: *const c_char) -> *mut c_char;
    fn strdup(s: *const c_char) -> *mut c_char;
    fn strndup(s: *const c_char, n: usize) -> *mut c_char;
    fn strtok(s: *mut c_char, delim: *const c_char) -> *mut c_char;
    fn strtok_r(s: *mut c_char, delim: *const c_char, saveptr: *mut *mut c_char) -> *mut c_char;
    fn strerror(errnum: c_int) -> *mut c_char;

    // Stdlib / conversions
    fn atoi(s: *const c_char) -> c_int;
    fn atol(s: *const c_char) -> c_long;
    fn atoll(s: *const c_char) -> i64;
    fn atof(s: *const c_char) -> f64;
    fn strtol(s: *const c_char, end: *mut *mut c_char, base: c_int) -> c_long;
    fn strtoll(s: *const c_char, end: *mut *mut c_char, base: c_int) -> i64;
    fn strtoul(s: *const c_char, end: *mut *mut c_char, base: c_int) -> c_ulong;
    fn strtoull(s: *const c_char, end: *mut *mut c_char, base: c_int) -> u64;
    fn strtod(s: *const c_char, end: *mut *mut c_char) -> f64;
    fn strtof(s: *const c_char, end: *mut *mut c_char) -> f32;
    fn qsort(
        base: *mut c_void,
        nmemb: usize,
        size: usize,
        compar: extern "C" fn(*const c_void, *const c_void) -> c_int,
    );
    fn bsearch(
        key: *const c_void,
        base: *const c_void,
        nmemb: usize,
        size: usize,
        compar: extern "C" fn(*const c_void, *const c_void) -> c_int,
    ) -> *mut c_void;
    fn abs(j: c_int) -> c_int;
    fn labs(j: c_long) -> c_long;
    fn rand() -> c_int;
    fn srand(seed: c_uint);
    fn srandom(seed: c_uint);

    // Process / env / POSIX
    fn exit(status: c_int) -> !;
    fn _exit(status: c_int) -> !;
    fn abort() -> !;
    fn atexit(func: extern "C" fn()) -> c_int;
    fn signal(signum: c_int, handler: usize) -> usize;
    fn sigaltstack(ss: *const LinuxStackT, oss: *mut LinuxStackT) -> c_int;
    fn getenv(name: *const c_char) -> *mut c_char;
    fn setenv(name: *const c_char, value: *const c_char, overwrite: c_int) -> c_int;
    fn unsetenv(name: *const c_char) -> c_int;
    fn getcwd(buf: *mut c_char, size: usize) -> *mut c_char;
    fn chdir(path: *const c_char) -> c_int;
    fn getpid() -> c_int;
    fn getppid() -> c_int;
    fn getuid() -> c_uint;
    fn geteuid() -> c_uint;
    fn getgid() -> c_uint;
    fn getegid() -> c_uint;
    fn isatty(fd: c_int) -> c_int;
    fn fork() -> c_int;
    fn execve(
        path: *const c_char,
        argv: *const *const c_char,
        envp: *const *const c_char,
    ) -> c_int;
    fn execvp(file: *const c_char, argv: *const *const c_char) -> c_int;
    fn setpgid(pid: c_int, pgid: c_int) -> c_int;
    fn open(path: *const c_char, oflag: c_int, ...) -> c_int;
    fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
    fn close(fd: c_int) -> c_int;
    fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;
    fn write(fd: c_int, buf: *const c_void, count: usize) -> isize;
    fn pread(fd: c_int, buf: *mut c_void, count: usize, offset: i64) -> isize;
    fn pwrite(fd: c_int, buf: *const c_void, count: usize, offset: i64) -> isize;
    fn lseek(fd: c_int, offset: i64, whence: c_int) -> i64;
    fn unlink(path: *const c_char) -> c_int;
    fn rename(old: *const c_char, new: *const c_char) -> c_int;
    fn mkdir(path: *const c_char, mode: c_uint) -> c_int;
    fn rmdir(path: *const c_char) -> c_int;
    fn access(path: *const c_char, mode: c_int) -> c_int;
    fn chmod(path: *const c_char, mode: c_uint) -> c_int;
    fn readlink(path: *const c_char, buf: *mut c_char, bufsiz: usize) -> isize;
    fn symlink(target: *const c_char, linkpath: *const c_char) -> c_int;
    fn link(oldpath: *const c_char, newpath: *const c_char) -> c_int;
    fn dup(oldfd: c_int) -> c_int;
    fn dup2(oldfd: c_int, newfd: c_int) -> c_int;
    fn pipe(fds: *mut c_int) -> c_int;
    fn fsync(fd: c_int) -> c_int;
    fn truncate(path: *const c_char, length: i64) -> c_int;
    fn ftruncate(fd: c_int, length: i64) -> c_int;
    fn munmap(addr: *mut c_void, length: usize) -> c_int;
    fn mprotect(addr: *mut c_void, len: usize, prot: c_int) -> c_int;
    fn opendir(name: *const c_char) -> *mut c_void;
    fn fdopendir(fd: c_int) -> *mut c_void;
    fn readdir(dirp: *mut c_void) -> *mut LinuxDirent;
    fn rewinddir(dirp: *mut c_void);
    fn closedir(dirp: *mut c_void) -> c_int;
    fn setlocale(category: c_int, locale: *const c_char) -> *mut c_char;
    fn sem_open(name: *const c_char, oflag: c_int, ...) -> *mut c_void;
    fn sem_close(sem: *mut c_void) -> c_int;
    fn sem_unlink(name: *const c_char) -> c_int;
    fn sem_wait(sem: *mut c_void) -> c_int;
    fn sem_trywait(sem: *mut c_void) -> c_int;
    fn sem_post(sem: *mut c_void) -> c_int;
    fn shm_open(name: *const c_char, oflag: c_int, mode: c_uint) -> c_int;
    fn shm_unlink(name: *const c_char) -> c_int;

    // Time
    fn time(tloc: *mut i64) -> i64;
    fn usleep(usec: c_uint) -> c_int;
    fn sleep(sec: c_uint) -> c_uint;
    fn nanosleep(req: *const Timespec, rem: *mut Timespec) -> c_int;

    // Pthreads
    fn pthread_self() -> c_ulong;
    fn pthread_create(
        thread: *mut c_ulong,
        attr: *const c_void,
        start_routine: extern "C" fn(*mut c_void) -> *mut c_void,
        arg: *mut c_void,
    ) -> c_int;
    fn pthread_join(thread: c_ulong, retval: *mut *mut c_void) -> c_int;
    fn pthread_detach(thread: c_ulong) -> c_int;
    fn pthread_mutex_init(mutex: *mut c_void, attr: *const c_void) -> c_int;
    fn pthread_mutex_lock(mutex: *mut c_void) -> c_int;
    fn pthread_mutex_trylock(mutex: *mut c_void) -> c_int;
    fn pthread_mutex_unlock(mutex: *mut c_void) -> c_int;
    fn pthread_mutex_destroy(mutex: *mut c_void) -> c_int;
    fn pthread_mutexattr_init(attr: *mut c_void) -> c_int;
    fn pthread_mutexattr_destroy(attr: *mut c_void) -> c_int;
    fn pthread_mutexattr_settype(attr: *mut c_void, kind: c_int) -> c_int;
    fn pthread_cond_init(cond: *mut c_void, attr: *const c_void) -> c_int;
    fn pthread_cond_destroy(cond: *mut c_void) -> c_int;
    fn pthread_cond_wait(cond: *mut c_void, mutex: *mut c_void) -> c_int;
    fn pthread_cond_timedwait(
        cond: *mut c_void,
        mutex: *mut c_void,
        abstime: *const Timespec,
    ) -> c_int;
    fn pthread_cond_signal(cond: *mut c_void) -> c_int;
    fn pthread_cond_broadcast(cond: *mut c_void) -> c_int;
    fn pthread_condattr_init(attr: *mut c_void) -> c_int;
    fn pthread_condattr_destroy(attr: *mut c_void) -> c_int;
    fn pthread_rwlock_init(rwlock: *mut c_void, attr: *const c_void) -> c_int;
    fn pthread_rwlock_destroy(rwlock: *mut c_void) -> c_int;
    fn pthread_rwlock_rdlock(rwlock: *mut c_void) -> c_int;
    fn pthread_rwlock_tryrdlock(rwlock: *mut c_void) -> c_int;
    fn pthread_rwlock_wrlock(rwlock: *mut c_void) -> c_int;
    fn pthread_rwlock_trywrlock(rwlock: *mut c_void) -> c_int;
    fn pthread_rwlock_unlock(rwlock: *mut c_void) -> c_int;
    fn pthread_equal(t1: c_ulong, t2: c_ulong) -> c_int;
    fn pthread_key_create(key: *mut c_uint, destructor: *const c_void) -> c_int;
    fn pthread_setspecific(key: c_uint, value: *const c_void) -> c_int;
    fn pthread_getattr_np(thread: c_ulong, attr: *mut c_void) -> c_int;
    fn pthread_attr_getstack(
        attr: *const c_void,
        stackaddr: *mut *mut c_void,
        stacksize: *mut usize,
    ) -> c_int;
    fn pthread_attr_destroy(attr: *mut c_void) -> c_int;
    fn pthread_getname_np(thread: c_ulong, name: *mut c_char, len: usize) -> c_int;
    fn sched_yield() -> c_int;
    fn gethostname(name: *mut c_char, len: usize) -> c_int;
    fn realpath(path: *const c_char, resolved: *mut c_char) -> *mut c_char;
    fn mkstemp(template: *mut c_char) -> c_int;
    fn gmtime_r(timep: *const i64, result: *mut c_void) -> *mut c_void;
    fn localtime_r(timep: *const i64, result: *mut c_void) -> *mut c_void;
    fn mktime(tm: *mut c_void) -> i64;
    fn strftime(s: *mut c_char, max: usize, fmt: *const c_char, tm: *const c_void) -> usize;
    fn strcspn(s: *const c_char, reject: *const c_char) -> usize;
    fn strspn(s: *const c_char, accept: *const c_char) -> usize;
    fn strpbrk(s: *const c_char, accept: *const c_char) -> *mut c_char;
    fn wcslen(s: *const c_int) -> usize;
    fn wcscmp(s1: *const c_int, s2: *const c_int) -> c_int;

    // Ctype
    fn isalpha(c: c_int) -> c_int;
    fn isdigit(c: c_int) -> c_int;
    fn isalnum(c: c_int) -> c_int;
    fn isspace(c: c_int) -> c_int;
    fn isupper(c: c_int) -> c_int;
    fn islower(c: c_int) -> c_int;
    fn isprint(c: c_int) -> c_int;
    fn isxdigit(c: c_int) -> c_int;
    fn toupper(c: c_int) -> c_int;
    fn tolower(c: c_int) -> c_int;

    // Math
    fn sin(x: f64) -> f64;
    fn cos(x: f64) -> f64;
    fn tan(x: f64) -> f64;
    fn asin(x: f64) -> f64;
    fn acos(x: f64) -> f64;
    fn atan(x: f64) -> f64;
    fn atan2(y: f64, x: f64) -> f64;
    fn sqrt(x: f64) -> f64;
    fn pow(x: f64, y: f64) -> f64;
    fn exp(x: f64) -> f64;
    fn log(x: f64) -> f64;
    fn log10(x: f64) -> f64;
    fn floor(x: f64) -> f64;
    fn ceil(x: f64) -> f64;
    fn round(x: f64) -> f64;
    fn fabs(x: f64) -> f64;
    fn fmod(x: f64, y: f64) -> f64;
    fn sinf(x: f32) -> f32;
    fn cosf(x: f32) -> f32;

    // Filesystem / user / limits helpers for Darwin ABI translation
    fn statvfs(path: *const c_char, buf: *mut LinuxStatvfs) -> c_int;
    fn fstatvfs(fd: c_int, buf: *mut LinuxStatvfs) -> c_int;
    fn getrlimit(resource: c_int, rlim: *mut LinuxRlimit) -> c_int;
    fn chown(path: *const c_char, owner: c_uint, group: c_uint) -> c_int;
    fn utime(filename: *const c_char, times: *const c_void) -> c_int;
    fn ftok(pathname: *const c_char, proj_id: c_int) -> c_long;
    fn pathconf(path: *const c_char, name: c_int) -> c_long;
}

#[repr(C)]
#[derive(Default)]
struct LinuxStatvfs {
    f_bsize: c_ulong,
    f_frsize: c_ulong,
    f_blocks: u64,
    f_bfree: u64,
    f_bavail: u64,
    f_files: u64,
    f_ffree: u64,
    f_favail: u64,
    f_fsid: c_ulong,
    f_flag: c_ulong,
    f_namemax: c_ulong,
    __f_spare: [c_int; 6],
}

#[repr(C)]
#[derive(Default)]
struct LinuxRlimit {
    rlim_cur: u64,
    rlim_max: u64,
}

// ============================================================================
// Darwin ABI-translated thunks
// ============================================================================

extern "C" fn darwin_error() -> *mut c_int {
    DARWIN_ERRNO.with(|cell| cell.as_ptr())
}

#[cfg(target_arch = "x86_64")]
#[unsafe(naked)]
unsafe extern "C" fn darwin_chkstk() {
    core::arch::naked_asm!("ret");
}

#[cfg(not(target_arch = "x86_64"))]
extern "C" fn darwin_chkstk() {}

extern "C" fn darwin_stack_chk_fail() -> ! {
    darwin_dyld::crash::set_abort_reason("stack smashing detected (__stack_chk_fail)");
    eprintln!("[macrun] fatal: stack smashing detected (__stack_chk_fail)");
    std::process::abort();
}

extern "C" fn darwin_abort() -> ! {
    darwin_dyld::crash::set_abort_reason("abort() called");
    unsafe { abort() }
}

extern "C" fn darwin_bzero(s: *mut c_void, n: usize) {
    if !s.is_null() && n > 0 {
        unsafe {
            core::ptr::write_bytes(s as *mut u8, 0, n);
        }
    }
}

extern "C" fn darwin_memset_pattern4(b: *mut c_void, pat: *const c_void, len: usize) {
    if b.is_null() || pat.is_null() || len == 0 {
        return;
    }
    let p = unsafe { core::slice::from_raw_parts(pat as *const u8, 4) };
    let dst = unsafe { core::slice::from_raw_parts_mut(b as *mut u8, len) };
    for (i, byte) in dst.iter_mut().enumerate() {
        *byte = p[i & 3];
    }
}

extern "C" fn darwin_memset_pattern8(b: *mut c_void, pat: *const c_void, len: usize) {
    if b.is_null() || pat.is_null() || len == 0 {
        return;
    }
    let p = unsafe { core::slice::from_raw_parts(pat as *const u8, 8) };
    let dst = unsafe { core::slice::from_raw_parts_mut(b as *mut u8, len) };
    for (i, byte) in dst.iter_mut().enumerate() {
        *byte = p[i & 7];
    }
}

extern "C" fn darwin_memset_pattern16(b: *mut c_void, pat: *const c_void, len: usize) {
    if b.is_null() || pat.is_null() || len == 0 {
        return;
    }
    let p = unsafe { core::slice::from_raw_parts(pat as *const u8, 16) };
    let dst = unsafe { core::slice::from_raw_parts_mut(b as *mut u8, len) };
    for (i, byte) in dst.iter_mut().enumerate() {
        *byte = p[i & 15];
    }
}

extern "C" fn darwin_strlcpy(dst: *mut c_char, src: *const c_char, size: usize) -> usize {
    if src.is_null() {
        return 0;
    }
    let src_len = unsafe { strlen(src) };
    if size > 0 && !dst.is_null() {
        let copy_len = src_len.min(size - 1);
        unsafe {
            core::ptr::copy_nonoverlapping(src as *const u8, dst as *mut u8, copy_len);
            *dst.add(copy_len) = 0;
        }
    }
    src_len
}

extern "C" fn darwin_strlcat(dst: *mut c_char, src: *const c_char, size: usize) -> usize {
    if dst.is_null() || src.is_null() {
        return 0;
    }
    let dst_len = unsafe { strnlen(dst, size) };
    let src_len = unsafe { strlen(src) };
    if dst_len == size {
        return size + src_len;
    }
    let copy_len = src_len.min(size - dst_len - 1);
    unsafe {
        core::ptr::copy_nonoverlapping(src as *const u8, dst.add(dst_len) as *mut u8, copy_len);
        *dst.add(dst_len + copy_len) = 0;
    }
    dst_len + src_len
}

#[repr(C)]
struct LinuxDirent {
    d_ino: u64,
    d_off: i64,
    d_reclen: u16,
    d_type: u8,
    d_name: [u8; 256],
}

#[repr(C)]
struct DarwinDirent64 {
    d_ino: u64,
    d_seekoff: u64,
    d_reclen: u16,
    d_namlen: u16,
    d_type: u8,
    d_name: [u8; 1024],
}

struct DarwinDir {
    host_dir: *mut c_void,
    entry: DarwinDirent64,
}

fn fill_darwin_dirent(dst: &mut DarwinDirent64, src: &LinuxDirent) {
    dst.d_ino = src.d_ino;
    dst.d_seekoff = src.d_off as u64;
    dst.d_type = src.d_type;
    let mut len = 0usize;
    while len < 255 && src.d_name[len] != 0 {
        dst.d_name[len] = src.d_name[len];
        len += 1;
    }
    dst.d_name[len] = 0;
    dst.d_namlen = len as u16;
    dst.d_reclen = ((21 + len + 1 + 7) & !7) as u16;
}

extern "C" fn darwin_opendir(path: *const c_char) -> *mut c_void {
    if path.is_null() {
        return core::ptr::null_mut();
    }
    let mut buf = [0u8; 4096];
    let p = vfs::translate_c_path(path as *const u8, &mut buf);
    let host_dir = unsafe { opendir(p as *const c_char) };
    if host_dir.is_null() {
        sync_errno_from_host();
        return core::ptr::null_mut();
    }
    let wrapped = Box::new(DarwinDir {
        host_dir,
        entry: DarwinDirent64 {
            d_ino: 0,
            d_seekoff: 0,
            d_reclen: 0,
            d_namlen: 0,
            d_type: 0,
            d_name: [0; 1024],
        },
    });
    Box::into_raw(wrapped) as *mut c_void
}

extern "C" fn darwin_fdopendir(fd: c_int) -> *mut c_void {
    let host_dir = unsafe { fdopendir(fd) };
    if host_dir.is_null() {
        sync_errno_from_host();
        return core::ptr::null_mut();
    }
    let wrapped = Box::new(DarwinDir {
        host_dir,
        entry: DarwinDirent64 {
            d_ino: 0,
            d_seekoff: 0,
            d_reclen: 0,
            d_namlen: 0,
            d_type: 0,
            d_name: [0; 1024],
        },
    });
    Box::into_raw(wrapped) as *mut c_void
}

extern "C" fn darwin_readdir(dirp: *mut c_void) -> *mut DarwinDirent64 {
    if dirp.is_null() {
        return core::ptr::null_mut();
    }
    let d = unsafe { &mut *(dirp as *mut DarwinDir) };
    let ent = unsafe { readdir(d.host_dir) };
    if ent.is_null() {
        return core::ptr::null_mut();
    }
    fill_darwin_dirent(&mut d.entry, unsafe { &*ent });
    &mut d.entry as *mut DarwinDirent64
}

extern "C" fn darwin_readdir_r(
    dirp: *mut c_void,
    entry: *mut DarwinDirent64,
    result: *mut *mut DarwinDirent64,
) -> c_int {
    if dirp.is_null() || entry.is_null() || result.is_null() {
        return DARWIN_EINVAL;
    }
    let d = unsafe { &mut *(dirp as *mut DarwinDir) };
    let ent = unsafe { readdir(d.host_dir) };
    if ent.is_null() {
        unsafe { *result = core::ptr::null_mut() };
        return 0;
    }
    fill_darwin_dirent(unsafe { &mut *entry }, unsafe { &*ent });
    unsafe { *result = entry };
    0
}

extern "C" fn darwin_rewinddir(dirp: *mut c_void) {
    if !dirp.is_null() {
        let d = unsafe { &mut *(dirp as *mut DarwinDir) };
        unsafe { rewinddir(d.host_dir) };
    }
}

extern "C" fn darwin_closedir(dirp: *mut c_void) -> c_int {
    if dirp.is_null() {
        return -1;
    }
    let boxed = unsafe { Box::from_raw(dirp as *mut DarwinDir) };
    unsafe { closedir(boxed.host_dir) }
}

extern "C" fn darwin_nl_langinfo(item: c_int) -> *const c_char {
    match item {
        0 => c"UTF-8".as_ptr(), // Darwin CODESET == 0
        _ => c"".as_ptr(),
    }
}

fn scope_ipc_name(name: *const c_char) -> Option<CString> {
    if name.is_null() {
        return None;
    }
    let raw = unsafe { CStr::from_ptr(name) }.to_bytes();
    let Some(root) = vfs::get_prefix_macos_root() else {
        return CString::new(raw).ok();
    };
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in root.as_bytes() {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    let hash24 = (hash ^ (hash >> 24)) as u32 & 0x00ff_ffff;
    let tail = raw.strip_prefix(b"/").unwrap_or(raw);
    let prefix = format!("/{hash24:06x}_");
    let mut out = Vec::with_capacity(30);
    out.extend_from_slice(prefix.as_bytes());
    let avail = 30usize.saturating_sub(out.len());
    let take = tail.len().min(avail);
    out.extend_from_slice(&tail[..take]);
    CString::new(out).ok()
}

extern "C" fn darwin_sem_open(
    name: *const c_char,
    oflag: c_int,
    mode: c_uint,
    value: c_uint,
) -> *mut c_void {
    let Some(scoped) = scope_ipc_name(name) else {
        set_darwin_errno(DARWIN_EINVAL);
        return usize::MAX as *mut c_void;
    };
    let lflags = darwin_to_linux_open_flags(oflag);
    let sem = unsafe {
        if (oflag & darwin_abi::flags::DARWIN_O_CREAT) != 0 {
            sem_open(scoped.as_ptr(), lflags, mode, value)
        } else {
            sem_open(scoped.as_ptr(), lflags)
        }
    };
    if sem.is_null() || sem as usize == usize::MAX {
        sync_errno_from_host();
        // Darwin SEM_FAILED is (sem_t*)-1
        usize::MAX as *mut c_void
    } else {
        sem
    }
}

extern "C" fn darwin_sem_unlink(name: *const c_char) -> c_int {
    let Some(scoped) = scope_ipc_name(name) else {
        set_darwin_errno(DARWIN_EINVAL);
        return -1;
    };
    let rc = unsafe { sem_unlink(scoped.as_ptr()) };
    if rc < 0 {
        sync_errno_from_host();
    }
    rc
}

extern "C" fn darwin_sem_wait(sem: *mut c_void) -> c_int {
    if sem.is_null() || sem as usize == usize::MAX {
        return -1;
    }
    let rc = unsafe { sem_wait(sem) };
    if rc < 0 {
        sync_errno_from_host();
    }
    rc
}

extern "C" fn darwin_sem_trywait(sem: *mut c_void) -> c_int {
    if sem.is_null() || sem as usize == usize::MAX {
        return -1;
    }
    let rc = unsafe { sem_trywait(sem) };
    if rc < 0 {
        sync_errno_from_host();
    }
    rc
}

extern "C" fn darwin_sem_post(sem: *mut c_void) -> c_int {
    if sem.is_null() || sem as usize == usize::MAX {
        return -1;
    }
    let rc = unsafe { sem_post(sem) };
    if rc < 0 {
        sync_errno_from_host();
    }
    rc
}

extern "C" fn darwin_sem_close(sem: *mut c_void) -> c_int {
    if sem.is_null() || sem as usize == usize::MAX {
        return 0;
    }
    unsafe { sem_close(sem) }
}

extern "C" fn darwin_shm_open(name: *const c_char, oflag: c_int, mode: c_uint) -> c_int {
    let Some(scoped) = scope_ipc_name(name) else {
        set_darwin_errno(DARWIN_EINVAL);
        return -1;
    };
    let lflags = darwin_to_linux_open_flags(oflag);
    let fd = unsafe { shm_open(scoped.as_ptr(), lflags, mode) };
    if fd < 0 {
        sync_errno_from_host();
    }
    fd
}

extern "C" fn darwin_shm_unlink(name: *const c_char) -> c_int {
    let Some(scoped) = scope_ipc_name(name) else {
        set_darwin_errno(DARWIN_EINVAL);
        return -1;
    };
    let rc = unsafe { shm_unlink(scoped.as_ptr()) };
    if rc < 0 {
        sync_errno_from_host();
    }
    rc
}

#[inline]
fn reject_if_ro(path: *const c_char) -> bool {
    if !path.is_null() && vfs::is_c_path_read_only(path as *const u8) {
        set_darwin_errno(darwin_abi::errno::DARWIN_EROFS);
        return true;
    }
    false
}

#[inline]
fn darwin_open_wants_write(oflag: c_int) -> bool {
    (oflag & 0x3) != 0 || (oflag & (0x0008 | 0x0200 | 0x0400)) != 0
}

extern "C" fn darwin_open(path: *const c_char, oflag: c_int, mode: c_uint) -> c_int {
    if darwin_open_wants_write(oflag) && reject_if_ro(path) {
        return -1;
    }
    let mut path_buf = [0u8; 4096];
    let p = vfs::translate_c_path(path as *const u8, &mut path_buf);
    let lflags = darwin_to_linux_open_flags(oflag);
    let ret = unsafe { raw_syscall3(NR_OPEN, p as u64, lflags as u64, mode as u64) };
    match decode_linux_ret(ret) {
        Ok(fd) => fd as c_int,
        Err(e) => {
            set_darwin_errno(linux_to_darwin_errno(e));
            -1
        }
    }
}

extern "C" fn darwin_mmap(
    addr: *mut c_void,
    len: usize,
    prot: c_int,
    flags: c_int,
    fd: c_int,
    offset: i64,
) -> *mut c_void {
    let lflags = darwin_to_linux_mmap_flags(flags);
    let ret = unsafe {
        raw_syscall6(
            NR_MMAP,
            addr as u64,
            len as u64,
            prot as u64,
            lflags as u64,
            fd as i64 as u64,
            offset as u64,
        )
    };
    match decode_linux_ret(ret) {
        Ok(ptr) => ptr as *mut c_void,
        Err(e) => {
            set_darwin_errno(linux_to_darwin_errno(e));
            usize::MAX as *mut c_void // MAP_FAILED
        }
    }
}

extern "C" fn darwin_stat64(path: *const c_char, buf: *mut DarwinStat64) -> c_int {
    let mut path_buf = [0u8; 4096];
    let p = vfs::translate_c_path(path as *const u8, &mut path_buf);
    let mut lstat = LinuxStatX86_64::default();
    let ret = unsafe { raw_syscall2(NR_STAT, p as u64, &mut lstat as *mut _ as u64) };
    match decode_linux_ret(ret) {
        Ok(_) => {
            if !buf.is_null() {
                unsafe { *buf = DarwinStat64::from_linux(&lstat) };
            }
            0
        }
        Err(e) => {
            set_darwin_errno(linux_to_darwin_errno(e));
            -1
        }
    }
}

extern "C" fn darwin_lstat64(path: *const c_char, buf: *mut DarwinStat64) -> c_int {
    let mut path_buf = [0u8; 4096];
    let p = vfs::translate_c_path(path as *const u8, &mut path_buf);
    let mut lstat = LinuxStatX86_64::default();
    let ret = unsafe { raw_syscall2(NR_LSTAT, p as u64, &mut lstat as *mut _ as u64) };
    match decode_linux_ret(ret) {
        Ok(_) => {
            if !buf.is_null() {
                unsafe { *buf = DarwinStat64::from_linux(&lstat) };
            }
            0
        }
        Err(e) => {
            set_darwin_errno(linux_to_darwin_errno(e));
            -1
        }
    }
}

extern "C" fn darwin_fstat64(fd: c_int, buf: *mut DarwinStat64) -> c_int {
    let mut lstat = LinuxStatX86_64::default();
    let ret = unsafe { raw_syscall2(NR_FSTAT, fd as u64, &mut lstat as *mut _ as u64) };
    match decode_linux_ret(ret) {
        Ok(_) => {
            if !buf.is_null() {
                unsafe { *buf = DarwinStat64::from_linux(&lstat) };
            }
            0
        }
        Err(e) => {
            set_darwin_errno(linux_to_darwin_errno(e));
            -1
        }
    }
}

extern "C" fn darwin_fcntl(fd: c_int, cmd: c_int, arg: u64) -> c_int {
    match dispatch_darwin_syscall(
        DarwinSyscall::Unix(darwin_abi::syscalls::bsd::SYS_FCNTL),
        [fd as u64, cmd as u64, arg, 0, 0, 0],
    ) {
        SyscallResult::BsdOk { rax, .. } => rax as c_int,
        SyscallResult::BsdErr(e) => {
            set_darwin_errno(e);
            -1
        }
        SyscallResult::Raw(r) => r as c_int,
    }
}

extern "C" fn darwin_ioctl(fd: c_int, request: c_ulong, arg: usize) -> c_int {
    match dispatch_darwin_syscall(
        DarwinSyscall::Unix(darwin_abi::syscalls::bsd::SYS_IOCTL),
        [fd as u64, request as u64, arg as u64, 0, 0, 0],
    ) {
        SyscallResult::BsdOk { rax, .. } => rax as c_int,
        SyscallResult::BsdErr(e) => {
            set_darwin_errno(e);
            -1
        }
        SyscallResult::Raw(r) => r as c_int,
    }
}

extern "C" fn darwin_gettimeofday(tv: *mut u8, tz: *mut c_void) -> c_int {
    match dispatch_darwin_syscall(
        DarwinSyscall::Unix(darwin_abi::syscalls::bsd::SYS_GETTIMEOFDAY),
        [tv as u64, tz as u64, 0, 0, 0, 0],
    ) {
        SyscallResult::BsdOk { .. } => 0,
        SyscallResult::BsdErr(e) => {
            set_darwin_errno(e);
            -1
        }
        _ => -1,
    }
}

extern "C" fn darwin_clock_gettime(clk_id: c_int, tp: *mut Timespec) -> c_int {
    let lclk = darwin_to_linux_clock_id(clk_id);
    let ret = unsafe { raw_syscall2(NR_CLOCK_GETTIME, lclk as u64, tp as u64) };
    match decode_linux_ret(ret) {
        Ok(_) => 0,
        Err(e) => {
            set_darwin_errno(linux_to_darwin_errno(e));
            -1
        }
    }
}

extern "C" fn darwin_sysctl(
    name: *const c_int,
    namelen: c_uint,
    oldp: *mut u8,
    oldlenp: *mut usize,
    _newp: *const c_void,
    _newlen: usize,
) -> c_int {
    if name.is_null() || namelen > 32 {
        set_darwin_errno(DARWIN_EINVAL);
        return -1;
    }
    let mib = unsafe { core::slice::from_raw_parts(name, namelen as usize) };
    match sysctl::handle_sysctl(mib, oldp, oldlenp) {
        Ok(()) => 0,
        Err(e) => {
            set_darwin_errno(e);
            -1
        }
    }
}

extern "C" fn darwin_sysctlbyname(
    name: *const c_char,
    oldp: *mut u8,
    oldlenp: *mut usize,
    _newp: *const c_void,
    _newlen: usize,
) -> c_int {
    if name.is_null() {
        set_darwin_errno(DARWIN_EINVAL);
        return -1;
    }
    let Ok(s) = unsafe { CStr::from_ptr(name) }.to_str() else {
        set_darwin_errno(DARWIN_EINVAL);
        return -1;
    };
    match sysctl::handle_sysctlbyname(s, oldp, oldlenp) {
        Ok(()) => 0,
        Err(e) => {
            set_darwin_errno(e);
            -1
        }
    }
}

extern "C" fn darwin_close(fd: c_int) -> c_int {
    kqueue::on_fd_closed(fd);
    unsafe { close(fd) }
}

extern "C" fn darwin_arc4random_buf(buf: *mut c_void, nbytes: usize) {
    if buf.is_null() || nbytes == 0 {
        return;
    }
    let mut off = 0usize;
    while off < nbytes {
        let ret = unsafe {
            raw_syscall3(
                NR_GETRANDOM,
                (buf as usize + off) as u64,
                (nbytes - off) as u64,
                0,
            )
        };
        if ret <= 0 {
            break;
        }
        off += ret as usize;
    }
}

extern "C" fn darwin_arc4random() -> u32 {
    let mut val = 0u32;
    darwin_arc4random_buf(&mut val as *mut u32 as *mut c_void, 4);
    val
}

extern "C" fn darwin_arc4random_uniform(upper_bound: u32) -> u32 {
    if upper_bound < 2 {
        return 0;
    }
    darwin_arc4random() % upper_bound
}

extern "C" fn darwin_getentropy(buf: *mut c_void, buflen: usize) -> c_int {
    if buflen > 256 {
        set_darwin_errno(darwin_abi::errno::DARWIN_EIO);
        return -1;
    }
    darwin_arc4random_buf(buf, buflen);
    0
}

extern "C" fn darwin_ns_get_executable_path(buf: *mut c_char, bufsize: *mut u32) -> c_int {
    if bufsize.is_null() {
        return -1;
    }
    let path = EXECUTABLE_PATH
        .read()
        .map(|g| g.clone())
        .unwrap_or_default();
    let needed = (path.len() + 1) as u32;
    let avail = unsafe { *bufsize };
    if avail < needed || buf.is_null() {
        unsafe { *bufsize = needed };
        return -1;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(path.as_ptr(), buf as *mut u8, path.len());
        *buf.add(path.len()) = 0;
    }
    0
}

extern "C" fn darwin_dyld_get_image_header(image_index: u32) -> *const c_void {
    let p = darwin_dyld::rt_dyld_get_image_header(image_index);
    if !p.is_null() {
        p
    } else if image_index == 0 {
        MAIN_IMAGE_HEADER.load(std::sync::atomic::Ordering::Relaxed) as *const c_void
    } else {
        core::ptr::null()
    }
}

extern "C" fn darwin_dyld_image_count() -> u32 {
    let n = darwin_dyld::rt_dyld_image_count();
    if n > 0 { n } else { 1 }
}

extern "C" fn darwin_dyld_get_image_name(image_index: u32) -> *const c_char {
    darwin_dyld::rt_dyld_get_image_name(image_index)
}

extern "C" fn darwin_dyld_get_image_vmaddr_slide(image_index: u32) -> isize {
    darwin_dyld::rt_dyld_get_image_vmaddr_slide(image_index)
}

extern "C" fn darwin_dlopen(path: *const c_char, mode: c_int) -> *mut c_void {
    let opt = if path.is_null() {
        None
    } else {
        unsafe { CStr::from_ptr(path) }.to_str().ok()
    };
    darwin_dyld::rt_dlopen(opt, mode) as *mut c_void
}

extern "C" fn darwin_dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void {
    if symbol.is_null() {
        return core::ptr::null_mut();
    }
    let Ok(sym) = unsafe { CStr::from_ptr(symbol) }.to_str() else {
        return core::ptr::null_mut();
    };
    darwin_dyld::rt_dlsym(handle as usize, sym) as *mut c_void
}

extern "C" fn darwin_dlclose(handle: *mut c_void) -> c_int {
    darwin_dyld::rt_dlclose(handle as usize)
}

extern "C" fn darwin_dlerror() -> *const c_char {
    darwin_dyld::rt_dlerror()
}

extern "C" fn darwin_dladdr(addr: *const c_void, info: *mut darwin_dyld::DarwinDlInfo) -> c_int {
    darwin_dyld::rt_dladdr(addr as usize, info)
}

extern "C" fn darwin_cxa_atexit(
    _func: *const c_void,
    _arg: *mut c_void,
    _dso_handle: *mut c_void,
) -> c_int {
    0
}

// Darwin `struct utsname` has five 256-byte fields (1280 bytes total).
#[repr(C)]
struct DarwinUtsname {
    sysname: [u8; 256],
    nodename: [u8; 256],
    release: [u8; 256],
    version: [u8; 256],
    machine: [u8; 256],
}

extern "C" fn darwin_uname(buf: *mut DarwinUtsname) -> c_int {
    if buf.is_null() {
        set_darwin_errno(darwin_abi::errno::DARWIN_EFAULT);
        return -1;
    }
    fn write_field(dst: &mut [u8; 256], val: &[u8]) {
        dst.fill(0);
        let n = val.len().min(255);
        dst[..n].copy_from_slice(&val[..n]);
    }
    let os = darwin_sys::os_version::active_os_strings();
    unsafe {
        write_field(&mut (*buf).sysname, b"Darwin");
        write_field(&mut (*buf).nodename, b"macrun-linux");
        write_field(&mut (*buf).release, os.darwin_release_bytes());
        write_field(&mut (*buf).version, os.kernel_version_bytes());
        write_field(&mut (*buf).machine, b"x86_64");
    }
    0
}

extern "C" fn darwin_sysconf(name: c_int) -> c_long {
    match name {
        29 => 4096, // _SC_PAGESIZE on Darwin
        58 | 57 => std::thread::available_parallelism()
            .map(|n| n.get() as c_long)
            .unwrap_or(4), // _SC_NPROCESSORS_ONLN / _SC_NPROCESSORS_CONF
        1 => 1024 * 1024, // _SC_ARG_MAX
        5 => 10240,       // _SC_OPEN_MAX
        _ => -1,
    }
}

// Darwin `pthread_mutex_t`/`pthread_cond_t`/`pthread_rwlock_t` static initializers
const DARWIN_MUTEX_SIG: i64 = 0x32aa_aba7;
static PTHREAD_STATIC_INIT_LOCK: Mutex<()> = Mutex::new(());
static PTHREAD_STATIC_INIT_IN_PROGRESS: AtomicUsize = AtomicUsize::new(0);

#[inline]
fn ensure_linux_static_init(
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

fn ensure_linux_mutex_init(m: *mut c_void) {
    ensure_linux_static_init(m, DARWIN_MUTEX_SIG, 64, pthread_mutex_init);
}

struct GuestThreadStart {
    func: extern "C" fn(*mut c_void) -> *mut c_void,
    arg: *mut c_void,
}

/// Slots `0..255` are reserved for Darwin static TSD (`%gs:0x0` = `pthread_self()`);
/// dynamic `pthread_key_create` keys start at `256` (within Darwin `PTHREAD_KEYS_MAX = 512`).
const DARWIN_TSD_USER_BASE: usize = 256;
const DARWIN_TSD_SLOTS: usize = 1280;
const DARWIN_PTHREAD_DESTRUCTOR_ITERATIONS: usize = 4;

#[derive(Clone, Copy)]
struct DarwinKeySlot {
    in_use: bool,
    destructor: Option<extern "C" fn(*mut c_void)>,
}

static DARWIN_KEY_IN_USE: [AtomicBool; DARWIN_TSD_SLOTS] =
    [const { AtomicBool::new(false) }; DARWIN_TSD_SLOTS];

static DARWIN_TSD_KEYS: LazyLock<Mutex<Vec<DarwinKeySlot>>> = LazyLock::new(|| {
    Mutex::new(vec![
        DarwinKeySlot {
            in_use: false,
            destructor: None,
        };
        DARWIN_TSD_SLOTS
    ])
});

static TSD_EXIT_KEY: LazyLock<c_uint> = LazyLock::new(|| {
    let mut k: c_uint = 0;
    let rc = unsafe { pthread_key_create(&raw mut k, darwin_tsd_thread_exit as *const c_void) };
    assert_eq!(rc, 0, "pthread_key_create for TSD_EXIT_KEY failed");
    k
});

thread_local! {
    /// Raw pointer to this thread's heap-allocated `[u64; DARWIN_TSD_SLOTS]` page installed in `%gs`.
    /// Stored as a raw pointer so Rust TLS teardown does not free it before glibc runs `darwin_tsd_thread_exit`.
    static THREAD_TSD_PTR: Cell<*mut u64> = const { Cell::new(core::ptr::null_mut()) };
}

#[inline]
fn current_thread_tsd_if_init() -> *mut u64 {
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

extern "C" fn darwin_tsd_thread_exit(raw: *mut c_void) {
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
struct LinuxStackT {
    ss_sp: *mut c_void,
    ss_flags: c_int,
    ss_size: usize,
}

const LINUX_SS_DISABLE: c_int = 2;
const GUEST_ALT_STACK_SIZE: usize = 64 * 1024;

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

extern "C" fn guest_thread_trampoline(raw: *mut c_void) -> *mut c_void {
    let start = unsafe { Box::from_raw(raw as *mut GuestThreadStart) };
    let _alt_stack = GuestAltStackGuard::install_if_needed();
    let _ = init_thread_tsd();
    (start.func)(start.arg)
}

extern "C" fn darwin_pthread_create(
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

extern "C" fn darwin_pthread_mutexattr_init(attr: *mut c_void) -> c_int {
    if attr.is_null() {
        return DARWIN_EINVAL;
    }
    unsafe {
        core::ptr::write_bytes(attr as *mut u8, 0, 16);
        pthread_mutexattr_init(attr)
    }
}

extern "C" fn darwin_pthread_mutexattr_settype(attr: *mut c_void, darwin_type: c_int) -> c_int {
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

const DARWIN_COND_SIG: i64 = 0x3cb0_b1bb;
const DARWIN_RWLOCK_SIG: i64 = 0x2da8_b3b4;

fn ensure_linux_cond_init(c: *mut c_void) {
    ensure_linux_static_init(c, DARWIN_COND_SIG, 48, pthread_cond_init);
}

fn ensure_linux_rwlock_init(rw: *mut c_void) {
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

extern "C" fn darwin_pthread_cond_timedwait(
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

extern "C" fn darwin_pthread_cond_timedwait_relative_np(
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

extern "C" fn darwin_pthread_rwlock_init(rw: *mut c_void, _attr: *const c_void) -> c_int {
    if rw.is_null() {
        return DARWIN_EINVAL;
    }
    unsafe {
        core::ptr::write_bytes(rw as *mut u8, 0, 200);
        pthread_rwlock_init(rw, core::ptr::null())
    }
}

extern "C" fn darwin_pthread_rwlock_destroy(rw: *mut c_void) -> c_int {
    ensure_linux_rwlock_init(rw);
    unsafe { pthread_rwlock_destroy(rw) }
}

extern "C" fn darwin_pthread_rwlock_rdlock(rw: *mut c_void) -> c_int {
    ensure_linux_rwlock_init(rw);
    unsafe { pthread_rwlock_rdlock(rw) }
}

extern "C" fn darwin_pthread_rwlock_tryrdlock(rw: *mut c_void) -> c_int {
    ensure_linux_rwlock_init(rw);
    let rc = unsafe { pthread_rwlock_tryrdlock(rw) };
    if rc == 0 { 0 } else { linux_to_darwin_errno(rc) }
}

extern "C" fn darwin_pthread_rwlock_wrlock(rw: *mut c_void) -> c_int {
    ensure_linux_rwlock_init(rw);
    unsafe { pthread_rwlock_wrlock(rw) }
}

extern "C" fn darwin_pthread_rwlock_trywrlock(rw: *mut c_void) -> c_int {
    ensure_linux_rwlock_init(rw);
    let rc = unsafe { pthread_rwlock_trywrlock(rw) };
    if rc == 0 { 0 } else { linux_to_darwin_errno(rc) }
}

extern "C" fn darwin_pthread_rwlock_unlock(rw: *mut c_void) -> c_int {
    ensure_linux_rwlock_init(rw);
    unsafe { pthread_rwlock_unlock(rw) }
}

extern "C" fn darwin_pthread_noop_ok() -> c_int {
    0
}

static MAIN_PTHREAD_ID: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

extern "C" fn darwin_pthread_main_np() -> c_int {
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

extern "C" fn darwin_cpp_mutex_lock(m: *mut c_void) {
    let _ = darwin_pthread_mutex_lock(m);
}

extern "C" fn darwin_cpp_mutex_try_lock(m: *mut c_void) -> bool {
    darwin_pthread_mutex_trylock(m) == 0
}

extern "C" fn darwin_cpp_mutex_unlock(m: *mut c_void) {
    let _ = darwin_pthread_mutex_unlock(m);
}

extern "C" fn darwin_cpp_mutex_destroy(m: *mut c_void) {
    let _ = darwin_pthread_mutex_destroy(m);
}

extern "C" fn darwin_cpp_cv_notify_one(cv: *mut c_void) {
    let _ = darwin_pthread_cond_signal(cv);
}

extern "C" fn darwin_cpp_cv_notify_all(cv: *mut c_void) {
    let _ = darwin_pthread_cond_broadcast(cv);
}

extern "C" fn darwin_cpp_cv_destroy(cv: *mut c_void) {
    let _ = darwin_pthread_cond_destroy(cv);
}

/// `std::__1::condition_variable::wait(unique_lock<mutex>& lk)` where `lk` stores `mutex*` at offset 0.
extern "C" fn darwin_cpp_cv_wait(cv: *mut c_void, unique_lock: *mut *mut c_void) {
    if unique_lock.is_null() {
        return;
    }
    let m = unsafe { *unique_lock };
    let _ = darwin_pthread_cond_wait(cv, m);
}

/// `std::__1::condition_variable::__do_timed_wait(unique_lock<mutex>& lk, time_point<system_clock, nanoseconds>)`
extern "C" fn darwin_cpp_cv_do_timed_wait(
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

extern "C" fn darwin_os_unfair_lock_lock(lock: *mut std::sync::atomic::AtomicU32) {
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

extern "C" fn darwin_os_unfair_lock_trylock(lock: *mut std::sync::atomic::AtomicU32) -> bool {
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

extern "C" fn darwin_os_unfair_lock_unlock(lock: *mut std::sync::atomic::AtomicU32) {
    if lock.is_null() {
        return;
    }
    let l = unsafe { &*lock };
    l.store(0, std::sync::atomic::Ordering::Release);
}

extern "C" fn darwin_dyld_stub_binder() -> ! {
    eprintln!("[macrun] fatal: dyld_stub_binder invoked directly (all lazy binds should be pre-bound)");
    std::process::exit(127);
}

extern "C" fn darwin_strerror(errnum: c_int) -> *mut c_char {
    let lerr = darwin_abi::darwin_to_linux_errno(errnum);
    unsafe { strerror(lerr) }
}

extern "C" fn darwin_perror(s: *const c_char) {
    let derr = DARWIN_ERRNO.with(|e| e.get());
    unsafe {
        *__errno_location() = darwin_abi::darwin_to_linux_errno(derr);
        perror(s);
    }
}

#[inline]
fn with_vfs_path<R>(path: *const c_char, f: impl FnOnce(*const c_char) -> R) -> R {
    let mut path_buf = [0u8; 4096];
    let p = vfs::translate_c_path(path as *const u8, &mut path_buf);
    f(p as *const c_char)
}

#[inline]
fn with_vfs_paths2<R>(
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
fn check_host_rc(rc: c_int) -> c_int {
    if rc < 0 {
        sync_errno_from_host();
    }
    rc
}

#[inline]
fn check_isize_host_rc(rc: isize) -> isize {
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

extern "C" fn darwin_fopen(path: *const c_char, mode: *const c_char) -> *mut c_void {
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

extern "C" fn darwin_chdir(path: *const c_char) -> c_int {
    check_host_rc(with_vfs_path(path, |p| unsafe { chdir(p) }))
}

extern "C" fn darwin_unlink(path: *const c_char) -> c_int {
    if reject_if_ro(path) {
        return -1;
    }
    check_host_rc(with_vfs_path(path, |p| unsafe { unlink(p) }))
}

extern "C" fn darwin_rename(old: *const c_char, new: *const c_char) -> c_int {
    if reject_if_ro(old) || reject_if_ro(new) {
        return -1;
    }
    check_host_rc(with_vfs_paths2(old, new, |o, n| unsafe { rename(o, n) }))
}

extern "C" fn darwin_mkdir(path: *const c_char, mode: c_uint) -> c_int {
    if reject_if_ro(path) {
        return -1;
    }
    check_host_rc(with_vfs_path(path, |p| unsafe { mkdir(p, mode) }))
}

extern "C" fn darwin_rmdir(path: *const c_char) -> c_int {
    if reject_if_ro(path) {
        return -1;
    }
    check_host_rc(with_vfs_path(path, |p| unsafe { rmdir(p) }))
}

extern "C" fn darwin_access(path: *const c_char, mode: c_int) -> c_int {
    if (mode & 2) != 0 && reject_if_ro(path) {
        return -1;
    }
    check_host_rc(with_vfs_path(path, |p| unsafe { access(p, mode) }))
}

extern "C" fn darwin_chmod(path: *const c_char, mode: c_uint) -> c_int {
    if reject_if_ro(path) {
        return -1;
    }
    check_host_rc(with_vfs_path(path, |p| unsafe { chmod(p, mode) }))
}

extern "C" fn darwin_truncate(path: *const c_char, length: i64) -> c_int {
    if reject_if_ro(path) {
        return -1;
    }
    check_host_rc(with_vfs_path(path, |p| unsafe { truncate(p, length) }))
}

extern "C" fn darwin_readlink(path: *const c_char, buf: *mut c_char, bufsiz: usize) -> isize {
    let rc = with_vfs_path(path, |p| unsafe { readlink(p, buf, bufsiz) });
    if rc < 0 {
        sync_errno_from_host();
    }
    rc
}

extern "C" fn darwin_symlink(target: *const c_char, linkpath: *const c_char) -> c_int {
    if reject_if_ro(linkpath) {
        return -1;
    }
    check_host_rc(with_vfs_paths2(target, linkpath, |t, l| unsafe {
        symlink(t, l)
    }))
}

extern "C" fn darwin_link(oldpath: *const c_char, newpath: *const c_char) -> c_int {
    if reject_if_ro(newpath) {
        return -1;
    }
    check_host_rc(with_vfs_paths2(oldpath, newpath, |o, n| unsafe {
        link(o, n)
    }))
}

extern "C" fn darwin_realpath(path: *const c_char, resolved_path: *mut c_char) -> *mut c_char {
    let res = with_vfs_path(path, |p| unsafe { realpath(p, resolved_path) });
    if res.is_null() {
        sync_errno_from_host();
    }
    res
}

extern "C" fn darwin_getenv(name: *const c_char) -> *mut c_char {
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

extern "C" fn darwin_exit(status: c_int) -> ! {
    if std::env::var_os("MACRUN_TRACE_GUI").is_some() {
        eprintln!("[macrun-life] exit({status})");
    }
    unsafe { exit(status) }
}

extern "C" fn darwin_raw_exit(status: c_int) -> ! {
    if std::env::var_os("MACRUN_TRACE_GUI").is_some() {
        eprintln!("[macrun-life] _exit({status})");
    }
    unsafe { _exit(status) }
}

#[repr(C)]
struct DarwinSigaction {
    sa_handler: usize,
    sa_mask: u32,
    sa_flags: i32,
}

#[inline]
fn is_protected_host_signal(lsig: c_int) -> bool {
    // Never overwrite SIGILL (4), SIGTRAP (5), SIGABRT (6), SIGBUS (7), SIGFPE (8), SIGSEGV (11), or SIGSYS (31, required by Linux SUD)
    matches!(lsig, 4 | 5 | 6 | 7 | 8 | 11 | 31)
}

extern "C" fn darwin_signal(sig: c_int, handler: usize) -> usize {
    let lsig = darwin_to_linux_signal(sig);
    if is_protected_host_signal(lsig) {
        return 0;
    }
    if (1..=31).contains(&lsig) {
        return unsafe { signal(lsig, handler) };
    }
    0
}

extern "C" fn darwin_sigaction(
    sig: c_int,
    act: *const DarwinSigaction,
    oact: *mut DarwinSigaction,
) -> c_int {
    if !oact.is_null() {
        unsafe {
            *oact = DarwinSigaction {
                sa_handler: 0,
                sa_mask: 0,
                sa_flags: 0,
            };
        }
    }
    let lsig = darwin_to_linux_signal(sig);
    if lsig <= 0 || lsig > 64 {
        set_darwin_errno(DARWIN_EINVAL);
        return -1;
    }
    if is_protected_host_signal(lsig) {
        return 0;
    }
    if !act.is_null() {
        let a = unsafe { &*act };
        // SA_SIGINFO = 0x40 on Darwin: skip forwarding extended handlers (incompatible siginfo/ucontext)
        if (a.sa_flags & 0x40) == 0 && (a.sa_handler <= 1 || lsig == 13) {
            unsafe { signal(lsig, a.sa_handler) };
        }
    }
    0
}

extern "C" fn darwin_sigprocmask(_how: c_int, _set: *const u32, oset: *mut u32) -> c_int {
    if !oset.is_null() {
        unsafe { *oset = 0 };
    }
    0
}

extern "C" fn darwin_sigaltstack(_ss: *const c_void, oss: *mut c_void) -> c_int {
    if !oss.is_null() {
        unsafe { core::ptr::write_bytes(oss as *mut u8, 0, 24) };
    }
    0
}

const DARWIN_ONCE_RUNNING: i64 = 0x30b1_b055;
const DARWIN_ONCE_DONE: i64 = 0x30b1_d04e;

extern "C" fn darwin_pthread_once(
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

extern "C" fn darwin_pthread_key_create(key: *mut usize, destructor: *const c_void) -> c_int {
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

extern "C" fn darwin_pthread_key_delete(key: usize) -> c_int {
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

extern "C" fn darwin_pthread_getspecific(key: usize) -> *mut c_void {
    if key >= DARWIN_TSD_SLOTS {
        return core::ptr::null_mut();
    }
    let ptr = init_thread_tsd();
    unsafe { (*ptr.add(key)) as *mut c_void }
}

extern "C" fn darwin_pthread_setspecific(key: usize, val: *const c_void) -> c_int {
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

extern "C" fn darwin_os_atomic_inc32(val: *mut i32) -> i32 {
    if val.is_null() {
        return 0;
    }
    let a = unsafe { &*(val as *const std::sync::atomic::AtomicI32) };
    a.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1
}

extern "C" fn darwin_os_atomic_dec32(val: *mut i32) -> i32 {
    if val.is_null() {
        return 0;
    }
    let a = unsafe { &*(val as *const std::sync::atomic::AtomicI32) };
    a.fetch_sub(1, std::sync::atomic::Ordering::SeqCst) - 1
}

extern "C" fn darwin_check_fd_set_overflow(_fd: c_int, _addr: *const c_void, _is_set: c_int) -> c_int {
    1
}

extern "C" fn darwin_exp10(x: f64) -> f64 {
    10.0_f64.powf(x)
}

extern "C" fn darwin_exp10f(x: f32) -> f32 {
    10.0_f32.powf(x)
}

extern "C" fn darwin_strlcpy_chk(
    dst: *mut c_char,
    src: *const c_char,
    len: usize,
    _dstlen: usize,
) -> usize {
    darwin_strlcpy(dst, src, len)
}

extern "C" fn darwin_strlcat_chk(
    dst: *mut c_char,
    src: *const c_char,
    len: usize,
    _dstlen: usize,
) -> usize {
    darwin_strlcat(dst, src, len)
}

extern "C" fn darwin_strncat_chk(
    dst: *mut c_char,
    src: *const c_char,
    len: usize,
    _dstlen: usize,
) -> *mut c_char {
    unsafe { strncat(dst, src, len) }
}

extern "C" fn darwin_srandomdev() {
    let mut seed: u32 = 0x5eed_cafe;
    let _ = unsafe { raw_syscall3(NR_GETRANDOM, (&raw mut seed) as u64, 4, 0) };
    unsafe { srandom(seed) };
}

extern "C" fn darwin_assert_rtn(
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

extern "C" fn darwin_abort_report_np(fmt: *const c_char) -> ! {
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
    static THREAD_QOS: Cell<(c_uint, c_int)> = const { Cell::new((0x15, 0)) };
}

extern "C" fn darwin_pthread_set_qos_class_self_np(qos: c_uint, relprio: c_int) -> c_int {
    THREAD_QOS.with(|c| c.set((qos, relprio)));
    0
}

extern "C" fn darwin_pthread_get_qos_class_np(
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

static DUMMY_QOS_OVERRIDE: usize = 0;

extern "C" fn darwin_pthread_override_qos_class_start_np(
    _thread: c_ulong,
    _qos: c_uint,
    _relprio: c_int,
) -> *mut c_void {
    (&raw const DUMMY_QOS_OVERRIDE) as *mut c_void
}

extern "C" fn darwin_pthread_attr_getstacksize(
    _attr: *const c_void,
    stacksize: *mut usize,
) -> c_int {
    if !stacksize.is_null() {
        unsafe { *stacksize = 8 * 1024 * 1024 };
    }
    0
}

extern "C" fn darwin_pthread_attr_getschedpolicy(
    _attr: *const c_void,
    policy: *mut c_int,
) -> c_int {
    if !policy.is_null() {
        unsafe { *policy = 0 };
    }
    0
}

fn linux_pthread_stack_bounds(thread: c_ulong) -> (*mut u8, usize) {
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

extern "C" fn darwin_pthread_get_stackaddr_np(thread: c_ulong) -> *mut c_void {
    linux_pthread_stack_bounds(thread).0 as *mut c_void
}

extern "C" fn darwin_pthread_get_stacksize_np(thread: c_ulong) -> usize {
    linux_pthread_stack_bounds(thread).1
}

extern "C" fn darwin_pthread_stack_frame_decode_np(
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
struct DarwinMallocZone {
    reserved1: *const c_void,
    reserved2: *const c_void,
    size: extern "C" fn(*const DarwinMallocZone, *const c_void) -> usize,
    malloc: extern "C" fn(*const DarwinMallocZone, usize) -> *mut c_void,
    calloc: extern "C" fn(*const DarwinMallocZone, usize, usize) -> *mut c_void,
    valloc: extern "C" fn(*const DarwinMallocZone, usize) -> *mut c_void,
    free: extern "C" fn(*const DarwinMallocZone, *mut c_void),
    realloc: extern "C" fn(*const DarwinMallocZone, *mut c_void, usize) -> *mut c_void,
    destroy: extern "C" fn(*const DarwinMallocZone),
    zone_name: *const c_char,
    batch_malloc: extern "C" fn(*const DarwinMallocZone, usize, *mut *mut c_void, u32) -> u32,
    batch_free: extern "C" fn(*const DarwinMallocZone, *mut *mut c_void, u32),
    introspect: *const c_void,
    version: u32,
    memalign: extern "C" fn(*const DarwinMallocZone, usize, usize) -> *mut c_void,
    free_definite_size: extern "C" fn(*const DarwinMallocZone, *mut c_void, usize),
    pressure_relief: extern "C" fn(*const DarwinMallocZone, usize) -> usize,
}

unsafe impl Sync for DarwinMallocZone {}

extern "C" fn zone_cb_size(_zone: *const DarwinMallocZone, ptr: *const c_void) -> usize {
    darwin_malloc_size(ptr)
}

extern "C" fn zone_cb_malloc(_zone: *const DarwinMallocZone, size: usize) -> *mut c_void {
    unsafe { malloc(size.max(1)) }
}

extern "C" fn zone_cb_calloc(
    _zone: *const DarwinMallocZone,
    nmemb: usize,
    size: usize,
) -> *mut c_void {
    unsafe { calloc(nmemb.max(1), size.max(1)) }
}

extern "C" fn zone_cb_valloc(_zone: *const DarwinMallocZone, size: usize) -> *mut c_void {
    darwin_malloc_zone_valloc(core::ptr::null(), size)
}

extern "C" fn zone_cb_free(_zone: *const DarwinMallocZone, ptr: *mut c_void) {
    unsafe { free(ptr) };
}

extern "C" fn zone_cb_realloc(
    _zone: *const DarwinMallocZone,
    ptr: *mut c_void,
    size: usize,
) -> *mut c_void {
    unsafe { realloc(ptr, size.max(1)) }
}

extern "C" fn zone_cb_destroy(_zone: *const DarwinMallocZone) {}

extern "C" fn zone_cb_batch_malloc(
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

extern "C" fn zone_cb_batch_free(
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

extern "C" fn zone_cb_memalign(
    _zone: *const DarwinMallocZone,
    alignment: usize,
    size: usize,
) -> *mut c_void {
    darwin_malloc_zone_memalign(core::ptr::null(), alignment, size)
}

extern "C" fn zone_cb_free_definite_size(
    _zone: *const DarwinMallocZone,
    ptr: *mut c_void,
    _size: usize,
) {
    unsafe { free(ptr) };
}

extern "C" fn zone_cb_pressure_relief(_zone: *const DarwinMallocZone, _goal: usize) -> usize {
    0
}

static DARWIN_DEFAULT_ZONE_NAME: SyncCStr = SyncCStr(c"DefaultMallocZone".as_ptr());

static mut DARWIN_DEFAULT_MALLOC_ZONE: DarwinMallocZone = DarwinMallocZone {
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

extern "C" fn darwin_malloc_default_zone() -> *mut c_void {
    (&raw mut DARWIN_DEFAULT_MALLOC_ZONE) as *mut c_void
}

extern "C" fn darwin_malloc_create_zone(_start_size: usize, _flags: u32) -> *mut c_void {
    darwin_malloc_default_zone()
}

extern "C" fn darwin_malloc_set_zone_name(_zone: *mut c_void, _name: *const c_char) {}

extern "C" fn darwin_malloc_size(ptr: *const c_void) -> usize {
    if ptr.is_null() {
        0
    } else {
        unsafe { malloc_usable_size(ptr as *mut c_void) }
    }
}

extern "C" fn darwin_malloc_zone_malloc(_zone: *const c_void, size: usize) -> *mut c_void {
    unsafe { malloc(size.max(1)) }
}

extern "C" fn darwin_malloc_zone_calloc(
    _zone: *const c_void,
    nmemb: usize,
    size: usize,
) -> *mut c_void {
    unsafe { calloc(nmemb.max(1), size.max(1)) }
}

extern "C" fn darwin_malloc_zone_valloc(_zone: *const c_void, size: usize) -> *mut c_void {
    let mut out: *mut c_void = core::ptr::null_mut();
    let rc = unsafe { posix_memalign(&raw mut out, 4096, size.max(1)) };
    if rc == 0 { out } else { core::ptr::null_mut() }
}

extern "C" fn darwin_malloc_zone_realloc(
    _zone: *const c_void,
    ptr: *mut c_void,
    size: usize,
) -> *mut c_void {
    unsafe { realloc(ptr, size.max(1)) }
}

extern "C" fn darwin_malloc_zone_free(_zone: *const c_void, ptr: *mut c_void) {
    unsafe { free(ptr) };
}

extern "C" fn darwin_malloc_zone_memalign(
    _zone: *const c_void,
    alignment: usize,
    size: usize,
) -> *mut c_void {
    let align = alignment.max(core::mem::size_of::<usize>()).next_power_of_two();
    let mut out: *mut c_void = core::ptr::null_mut();
    let rc = unsafe { posix_memalign(&raw mut out, align, size.max(1)) };
    if rc == 0 { out } else { core::ptr::null_mut() }
}

extern "C" fn darwin_malloc_zone_statistics(_zone: *const c_void, stats: *mut c_void) {
    if !stats.is_null() {
        unsafe { core::ptr::write_bytes(stats as *mut u8, 0, 32) };
    }
}

static mut DARWIN_ZONE_ADDRS: [usize; 1] = [0];

extern "C" fn darwin_malloc_get_all_zones(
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

static NEXT_NOTIFY_TOKEN: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(1);

extern "C" fn darwin_notify_register_dispatch(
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

extern "C" fn darwin_notify_register_fd(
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

extern "C" fn darwin_notify_register_check(_name: *const c_char, out_token: *mut c_int) -> u32 {
    if !out_token.is_null() {
        unsafe { *out_token = NEXT_NOTIFY_TOKEN.fetch_add(1, Ordering::Relaxed) };
    }
    0
}

extern "C" fn darwin_notify_check(_token: c_int, check: *mut c_int) -> u32 {
    if !check.is_null() {
        unsafe { *check = 0 };
    }
    0
}

extern "C" fn darwin_notify_get_state(_token: c_int, state: *mut u64) -> u32 {
    if !state.is_null() {
        unsafe { *state = 0 };
    }
    0
}

extern "C" fn darwin_notify_ok_u32() -> u32 {
    0
}

extern "C" fn darwin_change_fdguard_np(
    _fd: c_int,
    _guard: *const u64,
    _guardflags: u32,
    _nguard: *const u64,
    _nguardflags: u32,
    _fdflagsp: *mut c_int,
) -> c_int {
    0
}

extern "C" fn darwin_guarded_close_np(fd: c_int, _guard: *const u64) -> c_int {
    unsafe { close(fd) }
}

extern "C" fn darwin_csr_get_active_config(config: *mut u32) -> c_int {
    if !config.is_null() {
        unsafe { *config = 0 };
    }
    0
}

extern "C" fn darwin_gethostuuid(uuid: *mut u8, _wait: *const Timespec) -> c_int {
    if !uuid.is_null() {
        const HOST_UUID: [u8; 16] = [
            0x4d, 0x41, 0x43, 0x52, 0x55, 0x4e, 0x40, 0x00, 0x80, 0x00, 0x01, 0x02, 0x03, 0x04,
            0x05, 0x06,
        ];
        unsafe { core::ptr::copy_nonoverlapping(HOST_UUID.as_ptr(), uuid, 16) };
    }
    0
}

extern "C" fn darwin_getpeereid(_fd: c_int, euid: *mut u32, egid: *mut u32) -> c_int {
    if !euid.is_null() {
        unsafe { *euid = geteuid() };
    }
    if !egid.is_null() {
        unsafe { *egid = getegid() };
    }
    0
}

extern "C" fn darwin_responsibility_get_pid_responsible_for_pid(pid: c_int) -> c_int {
    pid
}

// ============================================================================
// Darwin ABI `posix_spawn*` (heap-backed so caller stack slots are 8-byte ptrs)
// ============================================================================

const DARWIN_POSIX_SPAWN_SETPGROUP: i16 = 0x0002;
const DARWIN_POSIX_SPAWN_CLOEXEC_DEFAULT: i16 = 0x4000;
const LINUX_F_SETFD: c_int = 2;
const LINUX_FD_CLOEXEC: c_int = 1;

fn parse_ascii_fd(bytes: &[u8]) -> Option<c_int> {
    if bytes.is_empty() {
        return None;
    }
    let mut val: i64 = 0;
    for &b in bytes {
        if !b.is_ascii_digit() {
            return None;
        }
        val = val.checked_mul(10)?.checked_add((b - b'0') as i64)?;
        if val > c_int::MAX as i64 {
            return None;
        }
    }
    Some(val as c_int)
}

/// Async-signal-safe FD_CLOEXEC sweep for `POSIX_SPAWN_CLOEXEC_DEFAULT` in the `fork()` child.
unsafe fn set_cloexec_default_child() {
    #[cfg(target_arch = "aarch64")]
    const O_DIR_FLAG: c_int = 0o0040000;
    #[cfg(not(target_arch = "aarch64"))]
    const O_DIR_FLAG: c_int = darwin_abi::flags::LINUX_O_DIRECTORY;

    let dirfd = unsafe {
        open(
            c"/proc/self/fd".as_ptr(),
            O_DIR_FLAG | darwin_abi::flags::LINUX_O_CLOEXEC,
            0,
        )
    };
    if dirfd >= 0 {
        let mut buf = [0u8; 4096];
        loop {
            let nread = unsafe {
                raw_syscall3(
                    darwin_sys::linux::NR_GETDENTS64,
                    dirfd as u64,
                    buf.as_mut_ptr() as u64,
                    buf.len() as u64,
                )
            };
            if nread <= 0 {
                break;
            }
            let n = nread as usize;
            let mut pos = 0usize;
            while pos + 19 <= n {
                let reclen = u16::from_ne_bytes([buf[pos + 16], buf[pos + 17]]) as usize;
                if reclen < 19 || pos + reclen > n {
                    break;
                }
                let name_slice = &buf[pos + 19..pos + reclen];
                let name_len = name_slice
                    .iter()
                    .position(|&b| b == 0)
                    .unwrap_or(name_slice.len());
                if let Some(fd) = parse_ascii_fd(&name_slice[..name_len]) {
                    if fd >= 3 && fd != dirfd {
                        unsafe {
                            let _ = fcntl(fd, LINUX_F_SETFD, LINUX_FD_CLOEXEC);
                        }
                    }
                }
                pos += reclen;
            }
        }
        unsafe {
            let _ = close(dirfd);
        }
    } else {
        for fd in 3..1024 {
            unsafe {
                let _ = fcntl(fd, LINUX_F_SETFD, LINUX_FD_CLOEXEC);
            }
        }
    }
}

struct DarwinSpawnAttr {
    flags: i16,
    pgroup: c_int,
}

enum SpawnFileAction {
    Close(c_int),
    Dup2(c_int, c_int),
    Open {
        fd: c_int,
        path: CString,
        linux_oflag: c_int,
        mode: c_uint,
    },
    Chdir(CString),
    Inherit(c_int),
}

struct DarwinSpawnFileActions {
    actions: Vec<SpawnFileAction>,
}

extern "C" fn darwin_posix_spawnattr_init(attr: *mut *mut c_void) -> c_int {
    if attr.is_null() {
        return DARWIN_EINVAL;
    }
    let boxed = Box::new(DarwinSpawnAttr {
        flags: 0,
        pgroup: 0,
    });
    unsafe {
        *attr = Box::into_raw(boxed) as *mut c_void;
    }
    0
}

extern "C" fn darwin_posix_spawnattr_destroy(attr: *mut *mut c_void) -> c_int {
    if attr.is_null() {
        return DARWIN_EINVAL;
    }
    let ptr = unsafe { *attr };
    if !ptr.is_null() {
        unsafe {
            drop(Box::from_raw(ptr as *mut DarwinSpawnAttr));
            *attr = core::ptr::null_mut();
        }
    }
    0
}

extern "C" fn darwin_posix_spawnattr_setflags(attr: *const *mut c_void, flags: i16) -> c_int {
    if attr.is_null() {
        return DARWIN_EINVAL;
    }
    let ptr = unsafe { *attr } as *mut DarwinSpawnAttr;
    if ptr.is_null() {
        return DARWIN_EINVAL;
    }
    unsafe { (*ptr).flags = flags };
    0
}

extern "C" fn darwin_posix_spawnattr_getflags(
    attr: *const *mut c_void,
    flags: *mut i16,
) -> c_int {
    if attr.is_null() || flags.is_null() {
        return DARWIN_EINVAL;
    }
    let ptr = unsafe { *attr } as *const DarwinSpawnAttr;
    if ptr.is_null() {
        return DARWIN_EINVAL;
    }
    unsafe { *flags = (*ptr).flags };
    0
}

extern "C" fn darwin_posix_spawnattr_setpgroup(attr: *const *mut c_void, pgroup: c_int) -> c_int {
    if attr.is_null() {
        return DARWIN_EINVAL;
    }
    let ptr = unsafe { *attr } as *mut DarwinSpawnAttr;
    if ptr.is_null() {
        return DARWIN_EINVAL;
    }
    unsafe { (*ptr).pgroup = pgroup };
    0
}

extern "C" fn darwin_posix_spawnattr_getpgroup(
    attr: *const *mut c_void,
    pgroup: *mut c_int,
) -> c_int {
    if attr.is_null() || pgroup.is_null() {
        return DARWIN_EINVAL;
    }
    let ptr = unsafe { *attr } as *const DarwinSpawnAttr;
    if ptr.is_null() {
        return DARWIN_EINVAL;
    }
    unsafe { *pgroup = (*ptr).pgroup };
    0
}

extern "C" fn darwin_posix_spawn_file_actions_init(fa: *mut *mut c_void) -> c_int {
    if fa.is_null() {
        return DARWIN_EINVAL;
    }
    let boxed = Box::new(DarwinSpawnFileActions {
        actions: Vec::new(),
    });
    unsafe {
        *fa = Box::into_raw(boxed) as *mut c_void;
    }
    0
}

extern "C" fn darwin_posix_spawn_file_actions_destroy(fa: *mut *mut c_void) -> c_int {
    if fa.is_null() {
        return DARWIN_EINVAL;
    }
    let ptr = unsafe { *fa };
    if !ptr.is_null() {
        unsafe {
            drop(Box::from_raw(ptr as *mut DarwinSpawnFileActions));
            *fa = core::ptr::null_mut();
        }
    }
    0
}

extern "C" fn darwin_posix_spawn_file_actions_addclose(
    fa: *mut *mut c_void,
    fd: c_int,
) -> c_int {
    if fa.is_null() {
        return DARWIN_EINVAL;
    }
    let ptr = unsafe { *fa } as *mut DarwinSpawnFileActions;
    if ptr.is_null() {
        return DARWIN_EINVAL;
    }
    unsafe { (*ptr).actions.push(SpawnFileAction::Close(fd)) };
    0
}

extern "C" fn darwin_posix_spawn_file_actions_adddup2(
    fa: *mut *mut c_void,
    fd: c_int,
    newfd: c_int,
) -> c_int {
    if fa.is_null() {
        return DARWIN_EINVAL;
    }
    let ptr = unsafe { *fa } as *mut DarwinSpawnFileActions;
    if ptr.is_null() {
        return DARWIN_EINVAL;
    }
    unsafe { (*ptr).actions.push(SpawnFileAction::Dup2(fd, newfd)) };
    0
}

extern "C" fn darwin_posix_spawn_file_actions_addopen(
    fa: *mut *mut c_void,
    fd: c_int,
    path: *const c_char,
    darwin_oflag: c_int,
    mode: c_uint,
) -> c_int {
    if fa.is_null() || path.is_null() {
        return DARWIN_EINVAL;
    }
    let ptr = unsafe { *fa } as *mut DarwinSpawnFileActions;
    if ptr.is_null() {
        return DARWIN_EINVAL;
    }
    let raw_path = unsafe { CStr::from_ptr(path) }.to_string_lossy();
    let host_path = vfs::translate_path_str(&raw_path);
    let Ok(c_path) = CString::new(host_path.as_str()) else {
        return DARWIN_EINVAL;
    };
    let linux_oflag = darwin_to_linux_open_flags(darwin_oflag);
    unsafe {
        (*ptr).actions.push(SpawnFileAction::Open {
            fd,
            path: c_path,
            linux_oflag,
            mode,
        });
    }
    0
}

extern "C" fn darwin_posix_spawn_file_actions_addchdir_np(
    fa: *mut *mut c_void,
    path: *const c_char,
) -> c_int {
    if fa.is_null() || path.is_null() {
        return DARWIN_EINVAL;
    }
    let ptr = unsafe { *fa } as *mut DarwinSpawnFileActions;
    if ptr.is_null() {
        return DARWIN_EINVAL;
    }
    let raw_path = unsafe { CStr::from_ptr(path) }.to_string_lossy();
    let host_path = vfs::translate_path_str(&raw_path);
    let Ok(c_path) = CString::new(host_path.as_str()) else {
        return DARWIN_EINVAL;
    };
    unsafe { (*ptr).actions.push(SpawnFileAction::Chdir(c_path)) };
    0
}

extern "C" fn darwin_posix_spawn_file_actions_addinherit_np(
    fa: *mut *mut c_void,
    fd: c_int,
) -> c_int {
    if fa.is_null() {
        return DARWIN_EINVAL;
    }
    let ptr = unsafe { *fa } as *mut DarwinSpawnFileActions;
    if ptr.is_null() {
        return DARWIN_EINVAL;
    }
    unsafe { (*ptr).actions.push(SpawnFileAction::Inherit(fd)) };
    0
}

fn is_macho_file(path: &str) -> bool {
    use std::io::Read;
    let Ok(mut f) = std::fs::File::open(path) else {
        return false;
    };
    let mut magic = [0u8; 4];
    if f.read_exact(&mut magic).is_err() {
        return false;
    }
    matches!(
        magic,
        [0xfe, 0xed, 0xfa, 0xce]
            | [0xfe, 0xed, 0xfa, 0xcf]
            | [0xce, 0xfa, 0xed, 0xfe]
            | [0xcf, 0xfa, 0xed, 0xfe]
            | [0xca, 0xfe, 0xba, 0xbe]
            | [0xca, 0xfe, 0xba, 0xbf]
    )
}

fn darwin_posix_spawn_common(
    pid_out: *mut c_int,
    path: *const c_char,
    file_actions: *const *mut c_void,
    attrp: *const *mut c_void,
    argv: *const *const c_char,
    envp: *const *const c_char,
    search_path: bool,
) -> c_int {
    if path.is_null() || argv.is_null() {
        return DARWIN_EINVAL;
    }

    let raw_path = unsafe { CStr::from_ptr(path) }.to_string_lossy().into_owned();
    let mut resolved_host = vfs::translate_path_str(&raw_path);
    let mut use_execvp = false;
    if search_path && !raw_path.contains('/') && !std::path::Path::new(&resolved_host).exists() {
        let found_in_path = std::env::var_os("PATH").and_then(|paths| {
            std::env::split_paths(&paths)
                .map(|dir| dir.join(&raw_path))
                .find(|p| p.is_file())
        });
        if let Some(p) = found_in_path {
            resolved_host = p.to_string_lossy().into_owned();
        } else {
            use_execvp = true;
        }
    }

    let is_macho = !use_execvp && is_macho_file(&resolved_host);

    // Pre-allocate all CStrings and pointer vectors BEFORE fork() so child is async-signal-safe.
    let mut owned_cstrings: Vec<CString> = Vec::new();
    let mut exec_argv_ptrs: Vec<*const c_char> = Vec::new();

    let exec_path_c: CString;
    if is_macho {
        let Ok(macrun_exe) = std::env::current_exe() else {
            return DARWIN_EINVAL;
        };
        let Ok(c_exe) = CString::new(macrun_exe.to_string_lossy().as_bytes()) else {
            return DARWIN_EINVAL;
        };
        exec_path_c = c_exe.clone();
        owned_cstrings.push(c_exe);
        owned_cstrings.push(CString::new("run").unwrap());
        if let Some(macos_root) = vfs::get_prefix_macos_root() {
            let prefix_root = macos_root
                .strip_suffix("/macos")
                .unwrap_or(&macos_root)
                .to_string();
            owned_cstrings.push(CString::new("--prefix").unwrap());
            owned_cstrings.push(CString::new(prefix_root).unwrap());
        }
        owned_cstrings.push(CString::new("--").unwrap());
        let Ok(c_target) = CString::new(resolved_host.as_str()) else {
            return DARWIN_EINVAL;
        };
        owned_cstrings.push(c_target);
        for s in &owned_cstrings {
            exec_argv_ptrs.push(s.as_ptr());
        }
        // Append guest argv[1..]
        let mut idx = 0usize;
        loop {
            let arg = unsafe { *argv.add(idx) };
            if arg.is_null() {
                break;
            }
            if idx > 0 {
                exec_argv_ptrs.push(arg);
            }
            idx += 1;
        }
        exec_argv_ptrs.push(core::ptr::null());
    } else {
        let target_str = if use_execvp {
            raw_path.as_str()
        } else {
            resolved_host.as_str()
        };
        let Ok(c_target) = CString::new(target_str) else {
            return DARWIN_EINVAL;
        };
        exec_path_c = c_target;
        let mut idx = 0usize;
        loop {
            let arg = unsafe { *argv.add(idx) };
            exec_argv_ptrs.push(arg);
            if arg.is_null() {
                break;
            }
            idx += 1;
        }
    }

    let mach_dir = mach::ensure_mach_dir();
    let mut extra_envs: Vec<CString> = Vec::new();
    let mut env_ptrs: Vec<*const c_char> = Vec::new();
    let exec_envp: *const *const c_char = if envp.is_null() {
        unsafe { environ as *const *const c_char }
    } else {
        let mut has_mach_dir = false;
        let mut has_crash_dir = false;
        let mut has_crash_stdout = false;
        let mut has_monitor = false;
        let mut idx = 0usize;
        loop {
            let ev = unsafe { *envp.add(idx) };
            if ev.is_null() {
                break;
            }
            let bytes = unsafe { CStr::from_ptr(ev) }.to_bytes();
            if bytes.starts_with(b"MACRUN_MACH_DIR=") {
                has_mach_dir = true;
            } else if bytes.starts_with(b"MACRUN_CRASH_DIR=") {
                has_crash_dir = true;
            } else if bytes.starts_with(b"MACRUN_CRASH_STDOUT=") {
                has_crash_stdout = true;
            } else if bytes.starts_with(b"MACRUN_MONITOR=") {
                has_monitor = true;
            }
            env_ptrs.push(ev);
            idx += 1;
        }
        if !has_mach_dir {
            if let Ok(c_env) = CString::new(format!("MACRUN_MACH_DIR={mach_dir}")) {
                env_ptrs.push(c_env.as_ptr());
                extra_envs.push(c_env);
            }
        }
        for (present, key) in [
            (has_crash_dir, "MACRUN_CRASH_DIR"),
            (has_crash_stdout, "MACRUN_CRASH_STDOUT"),
            (has_monitor, "MACRUN_MONITOR"),
        ] {
            if !present {
                if let Ok(val) = std::env::var(key) {
                    if !val.is_empty() {
                        if let Ok(c_env) = CString::new(format!("{key}={val}")) {
                            env_ptrs.push(c_env.as_ptr());
                            extra_envs.push(c_env);
                        }
                    }
                }
            }
        }
        env_ptrs.push(core::ptr::null());
        env_ptrs.as_ptr()
    };

    let attr_ref: Option<&DarwinSpawnAttr> = if attrp.is_null() {
        None
    } else {
        let ptr = unsafe { *attrp } as *const DarwinSpawnAttr;
        if ptr.is_null() {
            None
        } else {
            Some(unsafe { &*ptr })
        }
    };

    let actions_ref: Option<&[SpawnFileAction]> = if file_actions.is_null() {
        None
    } else {
        let ptr = unsafe { *file_actions } as *const DarwinSpawnFileActions;
        if ptr.is_null() {
            None
        } else {
            Some(unsafe { &(*ptr).actions })
        }
    };

    let child = unsafe { fork() };
    if child < 0 {
        return linux_to_darwin_errno(unsafe { *__errno_location() });
    }
    if child == 0 {
        if let Some(attr) = attr_ref {
            if (attr.flags & DARWIN_POSIX_SPAWN_SETPGROUP) != 0 {
                unsafe {
                    let _ = setpgid(0, attr.pgroup);
                }
            }
            if (attr.flags & DARWIN_POSIX_SPAWN_CLOEXEC_DEFAULT) != 0 {
                unsafe {
                    set_cloexec_default_child();
                }
            }
        }
        if let Some(actions) = actions_ref {
            for act in actions {
                match act {
                    SpawnFileAction::Close(fd) => unsafe {
                        let _ = close(*fd);
                    },
                    SpawnFileAction::Dup2(fd, newfd) => unsafe {
                        if *fd == *newfd {
                            let _ = fcntl(*fd, LINUX_F_SETFD, 0);
                        } else {
                            let _ = dup2(*fd, *newfd);
                        }
                    },
                    SpawnFileAction::Open {
                        fd,
                        path,
                        linux_oflag,
                        mode,
                    } => unsafe {
                        let nfd = open(path.as_ptr(), *linux_oflag, *mode);
                        if nfd >= 0 && nfd != *fd {
                            let _ = dup2(nfd, *fd);
                            let _ = close(nfd);
                        }
                    },
                    SpawnFileAction::Chdir(path) => unsafe {
                        let _ = chdir(path.as_ptr());
                    },
                    SpawnFileAction::Inherit(fd) => unsafe {
                        let _ = fcntl(*fd, LINUX_F_SETFD, 0);
                    },
                }
            }
        }
        unsafe {
            if use_execvp {
                execvp(exec_path_c.as_ptr(), exec_argv_ptrs.as_ptr());
            } else {
                execve(exec_path_c.as_ptr(), exec_argv_ptrs.as_ptr(), exec_envp);
            }
            _exit(127);
        }
    }

    drop(extra_envs);
    drop(env_ptrs);

    if !pid_out.is_null() {
        unsafe { *pid_out = child };
    }
    0
}

extern "C" fn darwin_posix_spawn(
    pid: *mut c_int,
    path: *const c_char,
    file_actions: *const *mut c_void,
    attrp: *const *mut c_void,
    argv: *const *const c_char,
    envp: *const *const c_char,
) -> c_int {
    darwin_posix_spawn_common(pid, path, file_actions, attrp, argv, envp, false)
}

extern "C" fn darwin_posix_spawnp(
    pid: *mut c_int,
    file: *const c_char,
    file_actions: *const *mut c_void,
    attrp: *const *mut c_void,
    argv: *const *const c_char,
    envp: *const *const c_char,
) -> c_int {
    darwin_posix_spawn_common(pid, file, file_actions, attrp, argv, envp, true)
}

extern "C" fn darwin_cc_sha256(data: *const u8, len: u32, md: *mut u8) -> *mut u8 {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let input: &[u8] = if data.is_null() || len == 0 {
        &[]
    } else {
        unsafe { core::slice::from_raw_parts(data, len as usize) }
    };
    let bit_len = (input.len() as u64) * 8;
    let rem = (input.len() + 1) % 64;
    let pad_zeros = if rem <= 56 { 56 - rem } else { 64 - rem + 56 };
    let total_len = input.len() + 1 + pad_zeros + 8;

    let mut padded = Vec::with_capacity(total_len);
    padded.extend_from_slice(input);
    padded.push(0x80);
    padded.resize(input.len() + 1 + pad_zeros, 0);
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    static mut FALLBACK_SHA256: [u8; 32] = [0u8; 32];
    let out = if md.is_null() {
        (&raw mut FALLBACK_SHA256) as *mut u8
    } else {
        md
    };
    for (i, word) in h.iter().enumerate() {
        let bytes = word.to_be_bytes();
        unsafe {
            core::ptr::copy_nonoverlapping(bytes.as_ptr(), out.add(i * 4), 4);
        }
    }
    out
}

extern "C" fn darwin_sec_static_code_create(
    _path: *const c_void,
    _flags: u32,
    out_code: *mut *mut c_void,
) -> c_int {
    if !out_code.is_null() {
        unsafe { *out_code = cf::create_cf_string_from_str("SecStaticCode") };
    }
    0
}

extern "C" fn darwin_sec_requirement_create(
    _text: *const c_void,
    _flags: u32,
    out_req: *mut *mut c_void,
) -> c_int {
    if !out_req.is_null() {
        unsafe { *out_req = cf::create_cf_string_from_str("SecRequirement") };
    }
    0
}

pub(crate) extern "C" fn darwin_sec_check_validity(
    _code: *const c_void,
    _flags: u32,
    _req: *const c_void,
    _errors: *mut *mut c_void,
) -> c_int {
    if darwin_sys::security::active_security_settings().code_signing
        == darwin_sys::security::CodeSigningMode::Strict
    {
        return -67062; // errSecCSUnsigned
    }
    0
}

// ============================================================================
// Darwin <runetype.h> locale table (`__DefaultRuneLocale`, `___maskrune`)
// ============================================================================

const DARWIN_CTYPE_A: u32 = 0x0000_0100;
const DARWIN_CTYPE_C: u32 = 0x0000_0200;
const DARWIN_CTYPE_D: u32 = 0x0000_0400;
const DARWIN_CTYPE_G: u32 = 0x0000_0800;
const DARWIN_CTYPE_L: u32 = 0x0000_1000;
const DARWIN_CTYPE_P: u32 = 0x0000_2000;
const DARWIN_CTYPE_S: u32 = 0x0000_4000;
const DARWIN_CTYPE_U: u32 = 0x0000_8000;
const DARWIN_CTYPE_X: u32 = 0x0001_0000;
const DARWIN_CTYPE_B: u32 = 0x0002_0000;
const DARWIN_CTYPE_R: u32 = 0x0004_0000;

#[repr(C)]
struct DarwinRuneLocale {
    magic: [u8; 8],
    encoding: [u8; 32],
    sgetrune: usize,
    sputrune: usize,
    invalid_rune: i32,
    runetype: [u32; 256],
    maplower: [i32; 256],
    mapupper: [i32; 256],
    trailing: [u32; 256],
}

const fn build_default_rune_locale() -> DarwinRuneLocale {
    let mut loc = DarwinRuneLocale {
        magic: *b"RuneMagA",
        encoding: [0u8; 32],
        sgetrune: 0,
        sputrune: 0,
        invalid_rune: -3,
        runetype: [0u32; 256],
        maplower: [0i32; 256],
        mapupper: [0i32; 256],
        trailing: [0u32; 256],
    };
    loc.encoding[0] = b'N';
    loc.encoding[1] = b'O';
    loc.encoding[2] = b'N';
    loc.encoding[3] = b'E';

    let mut i = 0usize;
    while i < 256 {
        loc.maplower[i] = i as i32;
        loc.mapupper[i] = i as i32;
        if i < 128 {
            let b = i as u8;
            let mut flags = 0u32;
            if b < 0x20 || b == 0x7f {
                flags |= DARWIN_CTYPE_C;
            }
            if (b >= 0x09 && b <= 0x0d) || b == b' ' {
                flags |= DARWIN_CTYPE_S;
            }
            if b == b'\t' || b == b' ' {
                flags |= DARWIN_CTYPE_B;
            }
            if b >= 0x20 && b <= 0x7e {
                flags |= DARWIN_CTYPE_R;
            }
            if b >= b'0' && b <= b'9' {
                flags |= DARWIN_CTYPE_D | DARWIN_CTYPE_G | DARWIN_CTYPE_X | ((b - b'0') as u32);
            } else if b >= b'A' && b <= b'Z' {
                flags |= DARWIN_CTYPE_A | DARWIN_CTYPE_G | DARWIN_CTYPE_U;
                if b <= b'F' {
                    flags |= DARWIN_CTYPE_X | ((b - b'A' + 10) as u32);
                }
                loc.maplower[i] = (b + 32) as i32;
            } else if b >= b'a' && b <= b'z' {
                flags |= DARWIN_CTYPE_A | DARWIN_CTYPE_G | DARWIN_CTYPE_L;
                if b <= b'f' {
                    flags |= DARWIN_CTYPE_X | ((b - b'a' + 10) as u32);
                }
                loc.mapupper[i] = (b - 32) as i32;
            } else if b > 0x20 && b <= 0x7e {
                flags |= DARWIN_CTYPE_G | DARWIN_CTYPE_P;
            }
            loc.runetype[i] = flags;
        }
        i += 1;
    }
    loc
}

static DEFAULT_RUNE_LOCALE: DarwinRuneLocale = build_default_rune_locale();

extern "C" fn darwin_maskrune(c: c_int, f: c_ulong) -> c_int {
    if (c as u32) >= 256 {
        return 0;
    }
    let bits = DEFAULT_RUNE_LOCALE.runetype[c as usize] as u64 & f;
    bits as c_int
}

extern "C" fn darwin_tolower(c: c_int) -> c_int {
    if (c as u32) < 256 {
        DEFAULT_RUNE_LOCALE.maplower[c as usize]
    } else {
        c
    }
}

extern "C" fn darwin_toupper(c: c_int) -> c_int {
    if (c as u32) < 256 {
        DEFAULT_RUNE_LOCALE.mapupper[c as usize]
    } else {
        c
    }
}

// ============================================================================
// Darwin-sized naked x86_64 `setjmp` / `longjmp` (<= 148-byte `jmp_buf`)
// ============================================================================

#[cfg(target_arch = "x86_64")]
#[unsafe(naked)]
unsafe extern "C" fn darwin_setjmp(_env: *mut u64) -> c_int {
    core::arch::naked_asm!(
        "mov [rdi + 0], rbx",
        "mov [rdi + 8], rbp",
        "mov [rdi + 16], r12",
        "mov [rdi + 24], r13",
        "mov [rdi + 32], r14",
        "mov [rdi + 40], r15",
        "lea rax, [rsp + 8]",
        "mov [rdi + 48], rax",
        "mov rax, [rsp]",
        "mov [rdi + 56], rax",
        "xor eax, eax",
        "ret",
    );
}

#[cfg(target_arch = "x86_64")]
#[unsafe(naked)]
unsafe extern "C" fn darwin_longjmp(_env: *const u64, _val: c_int) -> ! {
    core::arch::naked_asm!(
        "mov eax, esi",
        "test eax, eax",
        "jnz 2f",
        "mov eax, 1",
        "2:",
        "mov rbx, [rdi + 0]",
        "mov rbp, [rdi + 8]",
        "mov r12, [rdi + 16]",
        "mov r13, [rdi + 24]",
        "mov r14, [rdi + 32]",
        "mov r15, [rdi + 40]",
        "mov rsp, [rdi + 48]",
        "jmp qword ptr [rdi + 56]",
    );
}

// ============================================================================
// Math strets, availability checks, Mach semaphores & remaining ABI shims
// ============================================================================

#[repr(C)]
struct DarwinDouble2 {
    sinval: f64,
    cosval: f64,
}

#[repr(C)]
struct DarwinFloat2 {
    sinval: f32,
    cosval: f32,
}

extern "C" fn darwin_sincos_stret(x: f64) -> DarwinDouble2 {
    unsafe {
        DarwinDouble2 {
            sinval: sin(x),
            cosval: cos(x),
        }
    }
}

extern "C" fn darwin_sincosf_stret(x: f32) -> DarwinFloat2 {
    unsafe {
        DarwinFloat2 {
            sinval: sinf(x),
            cosval: cosf(x),
        }
    }
}

extern "C" fn darwin_availability_version_check(count: u32, versions: *const u32) -> u8 {
    if count == 0 || versions.is_null() {
        return 1;
    }
    let os_packed = darwin_sys::os_version::active_os_strings().packed_version;
    let v = unsafe { *versions };
    if v <= os_packed { 1 } else { 0 }
}

type MachSemEntry = Arc<(Mutex<i32>, Condvar)>;
static MACH_SEMS: OnceLock<Mutex<HashMap<u32, MachSemEntry>>> = OnceLock::new();
static NEXT_MACH_SEM_PORT: AtomicU32 = AtomicU32::new(0x1000);

fn mach_sem_table() -> &'static Mutex<HashMap<u32, MachSemEntry>> {
    MACH_SEMS.get_or_init(|| Mutex::new(HashMap::new()))
}

extern "C" fn darwin_semaphore_create(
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

extern "C" fn darwin_semaphore_destroy(_task: u32, semaphore: u32) -> c_int {
    if mach_sem_table().lock().unwrap().remove(&semaphore).is_some() {
        0
    } else {
        4
    }
}

extern "C" fn darwin_semaphore_signal(semaphore: u32) -> c_int {
    let entry = mach_sem_table().lock().unwrap().get(&semaphore).cloned();
    let Some(entry) = entry else {
        return 4;
    };
    let mut count = entry.0.lock().unwrap();
    *count += 1;
    entry.1.notify_one();
    0
}

extern "C" fn darwin_semaphore_wait(semaphore: u32) -> c_int {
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

extern "C" fn darwin_semaphore_timedwait(semaphore: u32, wait_time_packed: u64) -> c_int {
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

extern "C" fn darwin_pthread_threadid_np(thread: usize, thread_id: *mut u64) -> c_int {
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

extern "C" fn darwin_memset_s(s: *mut c_void, smax: usize, c: c_int, n: usize) -> c_int {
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

extern "C" fn darwin_swbuf(c: c_int, fp: *mut c_void) -> c_int {
    unsafe { fputc(c, fp) }
}

extern "C" fn darwin_proc_name(pid: c_int, buffer: *mut c_char, buffersize: u32) -> c_int {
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

extern "C" fn darwin_proc_pidpath(pid: c_int, buffer: *mut c_void, buffersize: u32) -> c_int {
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

fn fill_proc_bsdinfo(pid: c_int, dst: *mut u8) {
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

fn fill_proc_taskinfo(dst: *mut u8) {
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

extern "C" fn darwin_proc_pidinfo(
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

extern "C" fn darwin_proc_regionfilename(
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

extern "C" fn darwin_proc_listpids(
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

extern "C" fn darwin_proc_get_wakemon_params(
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

extern "C" fn darwin_proc_rlimit_control(
    _pid: c_int,
    _flavor: c_int,
    _arg: *mut c_void,
) -> c_int {
    0
}

extern "C" fn darwin_ns_get_environ() -> *mut *mut *mut c_char {
    &raw mut environ
}

extern "C" fn darwin_getpagesize() -> c_int {
    4096
}

#[repr(transparent)]
struct SyncCStr(*const c_char);
unsafe impl Sync for SyncCStr {}

static APP_SANDBOX_READ: SyncCStr = SyncCStr(c"com.apple.app-sandbox.read".as_ptr());
static APP_SANDBOX_READ_WRITE: SyncCStr = SyncCStr(c"com.apple.app-sandbox.read-write".as_ptr());
static K_SBX_PROFILE_PURE_COMP: SyncCStr = SyncCStr(c"pure-computation".as_ptr());

static SANDBOX_ACTIVE: AtomicBool = AtomicBool::new(false);

extern "C" fn darwin_sandbox_init(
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

extern "C" fn darwin_sandbox_init_with_parameters(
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

extern "C" fn darwin_sandbox_check(_pid: c_int, op: *const c_char, _stype: c_int) -> c_int {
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

extern "C" fn darwin_sandbox_free_error(_errorbuf: *mut c_char) {}

extern "C" fn darwin_sandbox_extension_consume(_token: *const c_char) -> i64 {
    1
}

extern "C" fn darwin_sandbox_extension_release(_handle: i64) -> c_int {
    0
}

extern "C" fn darwin_sandbox_extension_issue_file(
    _ext_class: *const c_char,
    _path: *const c_char,
    _flags: u32,
) -> *mut c_char {
    unsafe { strdup(c"macrun-sandbox-token".as_ptr()) }
}

extern "C" fn darwin_sandbox_ms(_policy: *const c_char, _call: c_int) -> c_int {
    0
}

#[repr(C)]
struct DarwinSandboxParams {
    _reserved: usize,
}

#[repr(C)]
struct DarwinSandboxProfile {
    builtin: *const c_char,
    data: *const u8,
    size: usize,
}

extern "C" fn darwin_sandbox_create_params() -> *mut c_void {
    Box::into_raw(Box::new(DarwinSandboxParams { _reserved: 0 })) as *mut c_void
}

extern "C" fn darwin_sandbox_set_param(
    _params: *mut c_void,
    _key: *const c_char,
    _value: *const c_char,
) -> c_int {
    0
}

extern "C" fn darwin_sandbox_free_params(params: *mut c_void) {
    if !params.is_null() {
        unsafe {
            drop(Box::from_raw(params as *mut DarwinSandboxParams));
        }
    }
}

extern "C" fn darwin_sandbox_compile_string(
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

extern "C" fn darwin_sandbox_apply(_profile: *mut c_void) -> c_int {
    SANDBOX_ACTIVE.store(true, Ordering::Release);
    0
}

extern "C" fn darwin_sandbox_free_profile(profile: *mut c_void) {
    if !profile.is_null() {
        unsafe {
            drop(Box::from_raw(profile as *mut DarwinSandboxProfile));
        }
    }
}

// ============================================================================
// Darwin `statfs$INODE64`, `passwd`, `getrlimit`, `xattr`, `getifaddrs`, VFS paths
// ============================================================================

fn fill_darwin_statfs64(buf: *mut u8, lvfs: Option<&LinuxStatvfs>) {
    if buf.is_null() {
        return;
    }
    // Darwin `struct statfs` (64-bit inode) is 2168 bytes.
    const STATFS_SIZE: usize = 2168;
    unsafe { core::ptr::write_bytes(buf, 0, STATFS_SIZE) };
    let write_u32 = |off: usize, val: u32| unsafe {
        core::ptr::copy_nonoverlapping(&val.to_ne_bytes() as *const u8, buf.add(off), 4);
    };
    let write_u64 = |off: usize, val: u64| unsafe {
        core::ptr::copy_nonoverlapping(&val.to_ne_bytes() as *const u8, buf.add(off), 8);
    };
    let (bsize, iosize, blocks, bfree, bavail, files, ffree) = if let Some(s) = lvfs {
        let blk = (s.f_frsize.max(s.f_bsize).max(4096) / 4096).max(1) as u64;
        (
            4096u32,
            4096u32,
            s.f_blocks.saturating_mul(blk),
            s.f_bfree.saturating_mul(blk),
            s.f_bavail.saturating_mul(blk),
            s.f_files,
            s.f_ffree,
        )
    } else {
        (4096, 4096, 1_000_000, 500_000, 500_000, 100_000, 50_000)
    };
    write_u32(0, bsize);
    write_u32(4, iosize);
    write_u64(8, blocks);
    write_u64(16, bfree);
    write_u64(24, bavail);
    write_u64(32, files);
    write_u64(40, ffree);
    write_u32(48, 1); // f_fsid.val[0]
    write_u32(52, 1); // f_fsid.val[1]
    write_u32(64, 0x1000); // MNT_LOCAL
    unsafe {
        core::ptr::copy_nonoverlapping(b"apfs\0".as_ptr(), buf.add(72), 5);
        core::ptr::copy_nonoverlapping(b"/\0".as_ptr(), buf.add(88), 2);
        core::ptr::copy_nonoverlapping(b"/dev/disk1s1\0".as_ptr(), buf.add(1112), 13);
    }
}

extern "C" fn darwin_statfs_inode64(path: *const c_char, buf: *mut u8) -> c_int {
    let mut lvfs = LinuxStatvfs::default();
    let rc = with_vfs_path(path, |p| unsafe { statvfs(p, &raw mut lvfs) });
    if rc < 0 {
        sync_errno_from_host();
        return -1;
    }
    fill_darwin_statfs64(buf, Some(&lvfs));
    0
}

extern "C" fn darwin_fstatfs_inode64(fd: c_int, buf: *mut u8) -> c_int {
    let mut lvfs = LinuxStatvfs::default();
    let rc = unsafe { fstatvfs(fd, &raw mut lvfs) };
    if rc < 0 {
        sync_errno_from_host();
        return -1;
    }
    fill_darwin_statfs64(buf, Some(&lvfs));
    0
}

#[repr(C)]
struct DarwinPasswd {
    pw_name: *const c_char,
    pw_passwd: *const c_char,
    pw_uid: c_uint,
    pw_gid: c_uint,
    pw_change: i64,
    pw_class: *const c_char,
    pw_gecos: *const c_char,
    pw_dir: *const c_char,
    pw_shell: *const c_char,
    pw_expire: i64,
}

fn fill_darwin_passwd(
    uid: c_uint,
    pwd: *mut DarwinPasswd,
    buf: *mut c_char,
    bufsize: usize,
    result: *mut *mut DarwinPasswd,
) -> c_int {
    if !result.is_null() {
        unsafe { *result = core::ptr::null_mut() };
    }
    if pwd.is_null() || buf.is_null() {
        return DARWIN_EINVAL;
    }
    let parts: [&[u8]; 6] = [b"user\0", b"*\0", b"\0", b"User\0", b"/Users/user\0", b"/bin/zsh\0"];
    let needed: usize = parts.iter().map(|p| p.len()).sum();
    if bufsize < needed {
        return darwin_abi::errno::DARWIN_ERANGE;
    }
    let mut ptrs = [core::ptr::null::<c_char>(); 6];
    let mut off = 0usize;
    for (i, part) in parts.iter().enumerate() {
        unsafe {
            let dst = buf.add(off);
            core::ptr::copy_nonoverlapping(part.as_ptr(), dst as *mut u8, part.len());
            ptrs[i] = dst;
        }
        off += part.len();
    }
    unsafe {
        *pwd = DarwinPasswd {
            pw_name: ptrs[0],
            pw_passwd: ptrs[1],
            pw_uid: uid,
            pw_gid: getgid(),
            pw_change: 0,
            pw_class: ptrs[2],
            pw_gecos: ptrs[3],
            pw_dir: ptrs[4],
            pw_shell: ptrs[5],
            pw_expire: 0,
        };
        if !result.is_null() {
            *result = pwd;
        }
    }
    0
}

extern "C" fn darwin_getpwuid_r(
    uid: c_uint,
    pwd: *mut DarwinPasswd,
    buf: *mut c_char,
    bufsize: usize,
    result: *mut *mut DarwinPasswd,
) -> c_int {
    fill_darwin_passwd(uid, pwd, buf, bufsize, result)
}

extern "C" fn darwin_getpwnam_r(
    name: *const c_char,
    pwd: *mut DarwinPasswd,
    buf: *mut c_char,
    bufsize: usize,
    result: *mut *mut DarwinPasswd,
) -> c_int {
    if !result.is_null() {
        unsafe { *result = core::ptr::null_mut() };
    }
    if name.is_null() {
        return 0;
    }
    let s = unsafe { CStr::from_ptr(name) }.to_str().unwrap_or("");
    if s == "user" || s == std::env::var("USER").unwrap_or_default() {
        return fill_darwin_passwd(unsafe { getuid() }, pwd, buf, bufsize, result);
    }
    0
}

extern "C" fn darwin_getgrgid_r(
    _gid: c_uint,
    _grp: *mut c_void,
    _buf: *mut c_char,
    _bufsize: usize,
    result: *mut *mut c_void,
) -> c_int {
    if !result.is_null() {
        unsafe { *result = core::ptr::null_mut() };
    }
    0
}

extern "C" fn darwin_getrlimit(resource: c_int, rlp: *mut LinuxRlimit) -> c_int {
    if rlp.is_null() {
        set_darwin_errno(darwin_abi::errno::DARWIN_EFAULT);
        return -1;
    }
    // Translate Darwin RLIMIT_* -> Linux RLIMIT_*
    let lres = match resource & 0xfff {
        0 => 0, // RLIMIT_CPU
        1 => 1, // RLIMIT_FSIZE
        2 => 2, // RLIMIT_DATA
        3 => 3, // RLIMIT_STACK
        4 => 4, // RLIMIT_CORE
        5 => 9, // RLIMIT_AS -> Linux 9
        7 => 6, // RLIMIT_NPROC -> Linux 6
        8 => 7, // RLIMIT_NOFILE -> Linux 7
        _ => {
            set_darwin_errno(DARWIN_EINVAL);
            return -1;
        }
    };
    let rc = unsafe { getrlimit(lres, rlp) };
    if rc < 0 {
        sync_errno_from_host();
        return -1;
    }
    0
}

extern "C" fn darwin_xattr_not_supported() -> isize {
    set_darwin_errno(93); // Darwin ENOATTR
    -1
}

extern "C" fn darwin_remove(path: *const c_char) -> c_int {
    if reject_if_ro(path) {
        return -1;
    }
    let mut path_buf = [0u8; 4096];
    let p = vfs::translate_c_path(path as *const u8, &mut path_buf) as *const c_char;
    let rc = unsafe { unlink(p) };
    if rc == 0 {
        return 0;
    }
    let rc2 = unsafe { rmdir(p) };
    check_host_rc(rc2)
}

extern "C" fn darwin_chown(path: *const c_char, owner: c_uint, group: c_uint) -> c_int {
    if reject_if_ro(path) {
        return -1;
    }
    check_host_rc(with_vfs_path(path, |p| unsafe { chown(p, owner, group) }))
}

extern "C" fn darwin_utime(path: *const c_char, times: *const c_void) -> c_int {
    if reject_if_ro(path) {
        return -1;
    }
    check_host_rc(with_vfs_path(path, |p| unsafe { utime(p, times) }))
}

extern "C" fn darwin_ftok(path: *const c_char, id: c_int) -> c_long {
    let rc = with_vfs_path(path, |p| unsafe { ftok(p, id) });
    if rc < 0 {
        sync_errno_from_host();
    }
    rc
}

extern "C" fn darwin_pathconf(path: *const c_char, name: c_int) -> c_long {
    let rc = with_vfs_path(path, |p| unsafe { pathconf(p, name) });
    if rc < 0 {
        sync_errno_from_host();
    }
    rc
}

extern "C" fn darwin_renamex_np(old: *const c_char, new: *const c_char, _flags: c_uint) -> c_int {
    darwin_rename(old, new)
}

extern "C" fn darwin_renameatx_np(
    _oldfd: c_int,
    old: *const c_char,
    _newfd: c_int,
    new: *const c_char,
    _flags: c_uint,
) -> c_int {
    darwin_rename(old, new)
}

#[inline]
fn set_io_errno(err: &std::io::Error) {
    set_darwin_errno(linux_to_darwin_errno(err.raw_os_error().unwrap_or(5)));
}

#[inline]
fn c_path_to_path<'a>(p: *const c_char) -> &'a std::path::Path {
    use std::os::unix::ffi::OsStrExt;
    let bytes = unsafe { CStr::from_ptr(p) }.to_bytes();
    std::path::Path::new(std::ffi::OsStr::from_bytes(bytes))
}

#[inline]
fn is_at_fdcwd(dirfd: c_int) -> bool {
    dirfd == -2 || dirfd == -100
}

fn write_all_fd(fd: c_int, mut buf: &[u8]) -> c_int {
    while !buf.is_empty() {
        let w = unsafe { write(fd, buf.as_ptr() as *const c_void, buf.len()) };
        if w < 0 {
            if unsafe { *__errno_location() } == 4 {
                continue;
            }
            sync_errno_from_host();
            return -1;
        }
        buf = &buf[w as usize..];
    }
    0
}

fn copy_fd_contents(from_fd: c_int, to_fd: c_int) -> c_int {
    let mut buf = [0u8; 65536];
    loop {
        let r = unsafe { read(from_fd, buf.as_mut_ptr() as *mut c_void, buf.len()) };
        if r == 0 {
            return 0;
        }
        if r < 0 {
            if unsafe { *__errno_location() } == 4 {
                continue;
            }
            sync_errno_from_host();
            return -1;
        }
        if write_all_fd(to_fd, &buf[..r as usize]) < 0 {
            return -1;
        }
    }
}

extern "C" fn darwin_clonefile(src: *const c_char, dst: *const c_char, flags: u32) -> c_int {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

    if src.is_null() || dst.is_null() {
        set_darwin_errno(darwin_abi::errno::DARWIN_EFAULT);
        return -1;
    }
    if reject_if_ro(dst) {
        return -1;
    }
    const CLONE_NOFOLLOW: u32 = 0x0001;
    const DARWIN_EEXIST: i32 = 17;
    const DARWIN_ENOTSUP: i32 = 45;

    with_vfs_paths2(src, dst, |tsrc, tdst| {
        let src_path = c_path_to_path(tsrc);
        let dst_path = c_path_to_path(tdst);

        if std::fs::symlink_metadata(dst_path).is_ok() {
            set_darwin_errno(DARWIN_EEXIST);
            return -1;
        }

        let meta = if (flags & CLONE_NOFOLLOW) != 0 {
            std::fs::symlink_metadata(src_path)
        } else {
            std::fs::metadata(src_path)
        };
        let meta = match meta {
            Ok(m) => m,
            Err(e) => {
                set_io_errno(&e);
                return -1;
            }
        };

        let ft = meta.file_type();
        if ft.is_symlink() {
            match std::fs::read_link(src_path) {
                Ok(target) => match std::os::unix::fs::symlink(&target, dst_path) {
                    Ok(()) => 0,
                    Err(e) => {
                        set_io_errno(&e);
                        -1
                    }
                },
                Err(e) => {
                    set_io_errno(&e);
                    -1
                }
            }
        } else if ft.is_file() {
            let mut src_file = match std::fs::File::open(src_path) {
                Ok(f) => f,
                Err(e) => {
                    set_io_errno(&e);
                    return -1;
                }
            };
            let mode = meta.permissions().mode() & 0o7777;
            let mut dst_file = match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(mode)
                .open(dst_path)
            {
                Ok(f) => f,
                Err(e) => {
                    set_io_errno(&e);
                    return -1;
                }
            };
            if let Err(e) = std::io::copy(&mut src_file, &mut dst_file) {
                let _ = std::fs::remove_file(dst_path);
                set_io_errno(&e);
                return -1;
            }
            0
        } else {
            set_darwin_errno(DARWIN_ENOTSUP);
            -1
        }
    })
}

extern "C" fn darwin_clonefileat(
    src_dirfd: c_int,
    src: *const c_char,
    dst_dirfd: c_int,
    dst: *const c_char,
    flags: u32,
) -> c_int {
    if is_at_fdcwd(src_dirfd) && is_at_fdcwd(dst_dirfd) {
        return darwin_clonefile(src, dst, flags);
    }
    set_darwin_errno(45); // ENOTSUP
    -1
}

extern "C" fn darwin_fclonefileat(
    srcfd: c_int,
    dst_dirfd: c_int,
    dst: *const c_char,
    _flags: u32,
) -> c_int {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    use std::os::unix::io::{AsRawFd, FromRawFd};

    if srcfd < 0 {
        set_darwin_errno(9); // EBADF
        return -1;
    }
    if dst.is_null() {
        set_darwin_errno(darwin_abi::errno::DARWIN_EFAULT);
        return -1;
    }
    if !is_at_fdcwd(dst_dirfd) {
        set_darwin_errno(45); // ENOTSUP
        return -1;
    }
    if reject_if_ro(dst) {
        return -1;
    }

    let src_file = std::mem::ManuallyDrop::new(unsafe { std::fs::File::from_raw_fd(srcfd) });
    let mode = src_file
        .metadata()
        .map(|m| m.permissions().mode() & 0o7777)
        .unwrap_or(0o644);

    with_vfs_path(dst, |tdst| {
        let dst_path = c_path_to_path(tdst);
        if std::fs::symlink_metadata(dst_path).is_ok() {
            set_darwin_errno(17); // EEXIST
            return -1;
        }
        let dst_file = match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode)
            .open(dst_path)
        {
            Ok(f) => f,
            Err(e) => {
                set_io_errno(&e);
                return -1;
            }
        };
        let to_fd = dst_file.as_raw_fd();
        let mut buf = [0u8; 65536];
        let mut off: i64 = 0;
        loop {
            let r = unsafe { pread(srcfd, buf.as_mut_ptr() as *mut c_void, buf.len(), off) };
            if r == 0 {
                return 0;
            }
            if r < 0 {
                if unsafe { *__errno_location() } == 4 {
                    continue;
                }
                let _ = std::fs::remove_file(dst_path);
                sync_errno_from_host();
                return -1;
            }
            if write_all_fd(to_fd, &buf[..r as usize]) < 0 {
                drop(dst_file);
                let _ = std::fs::remove_file(dst_path);
                return -1;
            }
            off += r as i64;
        }
    })
}

extern "C" fn darwin_fcopyfile(
    from_fd: c_int,
    to_fd: c_int,
    _state: *mut c_void,
    flags: u32,
) -> c_int {
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::io::FromRawFd;

    const COPYFILE_STAT: u32 = 1 << 1;
    const COPYFILE_DATA: u32 = 1 << 3;
    const COPYFILE_CHECK: u32 = 1 << 16;

    if (flags & COPYFILE_CHECK) != 0 {
        return 0;
    }
    if from_fd < 0 || to_fd < 0 {
        set_darwin_errno(9); // EBADF
        return -1;
    }
    if ((flags & COPYFILE_DATA) != 0 || flags == 0) && copy_fd_contents(from_fd, to_fd) < 0 {
        return -1;
    }
    if (flags & COPYFILE_STAT) != 0 {
        let src = std::mem::ManuallyDrop::new(unsafe { std::fs::File::from_raw_fd(from_fd) });
        let dst = std::mem::ManuallyDrop::new(unsafe { std::fs::File::from_raw_fd(to_fd) });
        if let Ok(meta) = src.metadata() {
            let _ = dst.set_permissions(std::fs::Permissions::from_mode(
                meta.permissions().mode() & 0o7777,
            ));
        }
    }
    0
}

extern "C" fn darwin_copyfile(
    from: *const c_char,
    to: *const c_char,
    state: *mut c_void,
    flags: u32,
) -> c_int {
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
    use std::os::unix::io::AsRawFd;

    const COPYFILE_CHECK: u32 = 1 << 16;
    const COPYFILE_EXCL: u32 = 1 << 17;

    if (flags & COPYFILE_CHECK) != 0 {
        return 0;
    }
    if from.is_null() || to.is_null() {
        set_darwin_errno(darwin_abi::errno::DARWIN_EFAULT);
        return -1;
    }
    if reject_if_ro(to) {
        return -1;
    }

    with_vfs_paths2(from, to, |tfrom, tto| {
        let from_path = c_path_to_path(tfrom);
        let to_path = c_path_to_path(tto);

        let src_file = match std::fs::File::open(from_path) {
            Ok(f) => f,
            Err(e) => {
                set_io_errno(&e);
                return -1;
            }
        };
        let mode = src_file
            .metadata()
            .map(|m| m.permissions().mode() & 0o7777)
            .unwrap_or(0o644);
        let excl = (flags & COPYFILE_EXCL) != 0;
        let mut opts = std::fs::OpenOptions::new();
        opts.write(true).mode(mode);
        if excl {
            opts.create_new(true);
        } else {
            opts.create(true).truncate(true);
        }
        let dst_file = match opts.open(to_path) {
            Ok(f) => f,
            Err(e) => {
                set_io_errno(&e);
                return -1;
            }
        };
        darwin_fcopyfile(src_file.as_raw_fd(), dst_file.as_raw_fd(), state, flags)
    })
}

extern "C" fn darwin_copyfile_state_alloc() -> *mut c_void {
    Box::into_raw(Box::new([0u64; 8])) as *mut c_void
}

extern "C" fn darwin_copyfile_state_free(state: *mut c_void) -> c_int {
    if !state.is_null() {
        unsafe { drop(Box::from_raw(state as *mut [u64; 8])) };
    }
    0
}

static ATOMIC_FALLBACK_LOCK: Mutex<()> = Mutex::new(());

extern "C" fn darwin_atomic_load(size: usize, src: *const u8, dest: *mut u8, _model: c_int) {
    if src.is_null() || dest.is_null() || size == 0 {
        return;
    }
    let addr = src as usize;
    unsafe {
        match size {
            1 => {
                let v = (&*(src as *const std::sync::atomic::AtomicU8)).load(Ordering::SeqCst);
                *dest = v;
                return;
            }
            2 if (addr & 1) == 0 => {
                let v = (&*(src as *const std::sync::atomic::AtomicU16)).load(Ordering::SeqCst);
                core::ptr::write_unaligned(dest as *mut u16, v);
                return;
            }
            4 if (addr & 3) == 0 => {
                let v = (&*(src as *const AtomicU32)).load(Ordering::SeqCst);
                core::ptr::write_unaligned(dest as *mut u32, v);
                return;
            }
            8 if (addr & 7) == 0 => {
                let v = (&*(src as *const std::sync::atomic::AtomicU64)).load(Ordering::SeqCst);
                core::ptr::write_unaligned(dest as *mut u64, v);
                return;
            }
            _ => {}
        }
        let _guard = ATOMIC_FALLBACK_LOCK.lock().unwrap();
        core::ptr::copy_nonoverlapping(src, dest, size);
    }
}

extern "C" fn darwin_atomic_store(size: usize, dest: *mut u8, src: *const u8, _model: c_int) {
    if src.is_null() || dest.is_null() || size == 0 {
        return;
    }
    let addr = dest as usize;
    unsafe {
        match size {
            1 => {
                let v = *src;
                (&*(dest as *const std::sync::atomic::AtomicU8)).store(v, Ordering::SeqCst);
                return;
            }
            2 if (addr & 1) == 0 => {
                let v = core::ptr::read_unaligned(src as *const u16);
                (&*(dest as *const std::sync::atomic::AtomicU16)).store(v, Ordering::SeqCst);
                return;
            }
            4 if (addr & 3) == 0 => {
                let v = core::ptr::read_unaligned(src as *const u32);
                (&*(dest as *const AtomicU32)).store(v, Ordering::SeqCst);
                return;
            }
            8 if (addr & 7) == 0 => {
                let v = core::ptr::read_unaligned(src as *const u64);
                (&*(dest as *const std::sync::atomic::AtomicU64)).store(v, Ordering::SeqCst);
                return;
            }
            _ => {}
        }
        let _guard = ATOMIC_FALLBACK_LOCK.lock().unwrap();
        core::ptr::copy_nonoverlapping(src, dest, size);
    }
}

extern "C" fn darwin_uuid_generate(out: *mut u8) {
    if out.is_null() {
        return;
    }
    let mut bytes = [0u8; 16];
    let n = unsafe { raw_syscall3(NR_GETRANDOM, bytes.as_mut_ptr() as u64, 16, 0) };
    if decode_linux_ret(n).is_err() {
        static FALLBACK_UUID_CTR: std::sync::atomic::AtomicU64 =
            std::sync::atomic::AtomicU64::new(1);
        let ctr = FALLBACK_UUID_CTR.fetch_add(1, Ordering::Relaxed);
        bytes[0..8].copy_from_slice(&ctr.to_le_bytes());
        bytes[8..16].copy_from_slice(&(ctr.wrapping_mul(0x9e37_79b9_7f4a_7c15)).to_le_bytes());
    }
    // RFC 4122 version 4 & variant 1
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    unsafe { core::ptr::copy_nonoverlapping(bytes.as_ptr(), out, 16) };
}

extern "C" fn darwin_devname(_dev: i32, _ftype: u16) -> *const c_char {
    c"null".as_ptr()
}

thread_local! {
    static FGETLN_BUF: Cell<(*mut c_char, usize)> = const { Cell::new((core::ptr::null_mut(), 0)) };
}

extern "C" fn darwin_fgetln(stream: *mut c_void, len: *mut usize) -> *mut c_char {
    if stream.is_null() {
        if !len.is_null() {
            unsafe { *len = 0 };
        }
        return core::ptr::null_mut();
    }
    FGETLN_BUF.with(|cell| {
        let (mut buf, mut cap) = cell.get();
        let nread = unsafe { getline(&raw mut buf, &raw mut cap, stream) };
        cell.set((buf, cap));
        if nread < 0 {
            if !len.is_null() {
                unsafe { *len = 0 };
            }
            return core::ptr::null_mut();
        }
        if !len.is_null() {
            unsafe { *len = nread as usize };
        }
        buf
    })
}

extern "C" fn darwin_fsctl(
    _path: *const c_char,
    _request: c_ulong,
    _data: *mut c_void,
    _options: c_uint,
) -> c_int {
    set_darwin_errno(darwin_abi::errno::DARWIN_ENOTSUP);
    -1
}

#[repr(C)]
pub struct MachHeader64 {
    pub magic: u32,
    pub cputype: i32,
    pub cpusubtype: i32,
    pub filetype: u32,
    pub ncmds: u32,
    pub sizeofcmds: u32,
    pub flags: u32,
    pub reserved: u32,
}

#[repr(C)]
struct MachLoadCommand {
    cmd: u32,
    cmdsize: u32,
}

#[repr(C)]
struct MachSegmentCommand64 {
    cmd: u32,
    cmdsize: u32,
    segname: [u8; 16],
    vmaddr: u64,
    vmsize: u64,
    fileoff: u64,
    filesize: u64,
    maxprot: i32,
    initprot: i32,
    nsects: u32,
    flags: u32,
}

#[repr(C)]
pub struct MachSection64 {
    pub sectname: [u8; 16],
    pub segname: [u8; 16],
    pub addr: u64,
    pub size: u64,
    pub offset: u32,
    pub align: u32,
    pub reloff: u32,
    pub nreloc: u32,
    pub flags: u32,
    pub reserved1: u32,
    pub reserved2: u32,
    pub reserved3: u32,
}

fn fixed_name_eq(field: &[u8; 16], target: *const c_char) -> bool {
    if target.is_null() {
        return false;
    }
    let rhs = unsafe { CStr::from_ptr(target) }.to_bytes();
    let end = field.iter().position(|&b| b == 0).unwrap_or(16);
    let lhs = &field[..end];
    lhs == rhs || (rhs.len() > 16 && lhs == &rhs[..16])
}

unsafe fn find_sect_64(
    mhp: *const MachHeader64,
    segname: *const c_char,
    sectname: *const c_char,
) -> Option<(*const MachSection64, isize)> {
    const MH_MAGIC_64: u32 = 0xfeed_facf;
    const LC_SEGMENT_64: u32 = 0x19;

    if mhp.is_null() || segname.is_null() || sectname.is_null() {
        return None;
    }
    let hdr = unsafe { &*mhp };
    if hdr.magic != MH_MAGIC_64 {
        return None;
    }
    let mut cmd_ptr = unsafe { (mhp as *const u8).add(core::mem::size_of::<MachHeader64>()) };
    let mut slide: isize = 0;
    let mut have_slide = false;
    let mut found: *const MachSection64 = core::ptr::null();

    for _ in 0..hdr.ncmds {
        let lc = unsafe { &*(cmd_ptr as *const MachLoadCommand) };
        if lc.cmdsize < core::mem::size_of::<MachLoadCommand>() as u32 {
            break;
        }
        if lc.cmd == LC_SEGMENT_64 && lc.cmdsize as usize >= core::mem::size_of::<MachSegmentCommand64>() {
            let seg = unsafe { &*(cmd_ptr as *const MachSegmentCommand64) };
            if !have_slide && seg.fileoff == 0 && seg.filesize > 0 {
                slide = (mhp as isize).wrapping_sub(seg.vmaddr as isize);
                have_slide = true;
            }
            if found.is_null() && fixed_name_eq(&seg.segname, segname) {
                let sects_ptr = unsafe { cmd_ptr.add(core::mem::size_of::<MachSegmentCommand64>()) }
                    as *const MachSection64;
                for i in 0..seg.nsects as usize {
                    let sect = unsafe { &*sects_ptr.add(i) };
                    if fixed_name_eq(&sect.sectname, sectname) {
                        found = sect as *const MachSection64;
                        break;
                    }
                }
            }
        }
        cmd_ptr = unsafe { cmd_ptr.add(lc.cmdsize as usize) };
    }
    if found.is_null() {
        None
    } else {
        Some((found, slide))
    }
}

extern "C" fn darwin_getsectbynamefromheader_64(
    mhp: *const MachHeader64,
    segname: *const c_char,
    sectname: *const c_char,
) -> *const MachSection64 {
    unsafe { find_sect_64(mhp, segname, sectname) }
        .map(|(s, _)| s)
        .unwrap_or(core::ptr::null())
}

extern "C" fn darwin_getsectiondata(
    mhp: *const MachHeader64,
    segname: *const c_char,
    sectname: *const c_char,
    size: *mut usize,
) -> *const u8 {
    if let Some((sect_ptr, slide)) = unsafe { find_sect_64(mhp, segname, sectname) } {
        let sect = unsafe { &*sect_ptr };
        if !size.is_null() {
            unsafe { *size = sect.size as usize };
        }
        (sect.addr as isize).wrapping_add(slide) as *const u8
    } else {
        if !size.is_null() {
            unsafe { *size = 0 };
        }
        core::ptr::null()
    }
}

// ============================================================================
// Apple System Log (`<asl.h>`)
// ============================================================================

struct AslObj {
    kv: HashMap<String, CString>,
}

extern "C" fn darwin_asl_open(
    _ident: *const c_char,
    _facility: *const c_char,
    _opts: u32,
) -> *mut c_void {
    Box::into_raw(Box::new(AslObj { kv: HashMap::new() })) as *mut c_void
}

extern "C" fn darwin_asl_new(_kind: u32) -> *mut c_void {
    Box::into_raw(Box::new(AslObj { kv: HashMap::new() })) as *mut c_void
}

extern "C" fn darwin_asl_free(obj: *mut c_void) {
    if !obj.is_null() {
        unsafe { drop(Box::from_raw(obj as *mut AslObj)) };
    }
}

extern "C" fn darwin_asl_set(
    obj: *mut c_void,
    key: *const c_char,
    val: *const c_char,
) -> c_int {
    if obj.is_null() || key.is_null() {
        return -1;
    }
    let k = unsafe { CStr::from_ptr(key) }.to_string_lossy().into_owned();
    let o = unsafe { &mut *(obj as *mut AslObj) };
    if val.is_null() {
        o.kv.remove(&k);
    } else if let Ok(v) = CString::new(unsafe { CStr::from_ptr(val) }.to_bytes()) {
        o.kv.insert(k, v);
    }
    0
}

extern "C" fn darwin_asl_get(obj: *const c_void, key: *const c_char) -> *const c_char {
    if obj.is_null() || key.is_null() {
        return core::ptr::null();
    }
    let k = unsafe { CStr::from_ptr(key) }.to_string_lossy();
    let o = unsafe { &*(obj as *const AslObj) };
    o.kv.get(k.as_ref())
        .map(|v| v.as_ptr())
        .unwrap_or(core::ptr::null())
}

extern "C" fn darwin_asl_unset(obj: *mut c_void, key: *const c_char) -> c_int {
    if obj.is_null() || key.is_null() {
        return -1;
    }
    let k = unsafe { CStr::from_ptr(key) }.to_string_lossy();
    let o = unsafe { &mut *(obj as *mut AslObj) };
    o.kv.remove(k.as_ref());
    0
}

extern "C" fn darwin_asl_set_query(
    _msg: *mut c_void,
    _key: *const c_char,
    _val: *const c_char,
    _op: u32,
) -> c_int {
    0
}

extern "C" fn darwin_asl_search(_asl: *mut c_void, _msg: *mut c_void) -> *mut c_void {
    core::ptr::null_mut()
}

extern "C" fn darwin_asl_next(_obj: *mut c_void) -> *mut c_void {
    core::ptr::null_mut()
}

extern "C" fn darwin_asl_send(_asl: *mut c_void, _msg: *mut c_void) -> c_int {
    0
}

extern "C" fn darwin_asl_log(
    _asl: *mut c_void,
    _msg: *mut c_void,
    _level: c_int,
    _fmt: *const c_char,
) -> c_int {
    0
}

extern "C" fn darwin_asl_set_filter(_asl: *mut c_void, _filter: c_int) -> c_int {
    0
}

extern "C" fn darwin_asl_file_op(_asl: *mut c_void, _fd: c_int) -> c_int {
    0
}

// ============================================================================
// Low-level Darwin runtime hooks used by `libswiftCore.dylib`
// ============================================================================

static mut DARWIN_ARGC_CELL: c_int = 1;
static DARWIN_ARGV0: &CStr = c"macrun";
static mut DARWIN_ARGV_STORAGE: [*const c_char; 2] = [DARWIN_ARGV0.as_ptr(), core::ptr::null()];
static mut DARWIN_ARGV_PTR: *mut *const c_char = &raw mut DARWIN_ARGV_STORAGE as *mut *const c_char;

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

extern "C" fn darwin_ns_get_argc() -> *mut c_int {
    &raw mut DARWIN_ARGC_CELL
}

extern "C" fn darwin_ns_get_argv() -> *mut *mut *const c_char {
    &raw mut DARWIN_ARGV_PTR
}

extern "C" fn darwin_ns_get_mach_execute_header() -> *const c_void {
    MAIN_IMAGE_HEADER.load(std::sync::atomic::Ordering::Relaxed) as *const c_void
}

extern "C" fn darwin_dyld_is_objc_constant(_ptr: *const c_void) -> u8 {
    0
}

extern "C" fn darwin_csops(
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

extern "C" fn darwin_issetugid() -> c_int {
    0
}

extern "C" fn darwin_malloc_good_size(size: usize) -> usize {
    if size <= 16 {
        16
    } else {
        (size + 15) & !15
    }
}

extern "C" fn darwin_malloc_zone_from_ptr(_ptr: *const c_void) -> *const c_void {
    (&raw mut DARWIN_DEFAULT_MALLOC_ZONE) as *const c_void
}

extern "C" fn darwin_os_signpost_id_generate(_log: *const c_void) -> u64 {
    static NEXT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

#[repr(C)]
struct OsSystemVersion {
    major: u32,
    minor: u32,
    patch: u32,
}

extern "C" fn darwin_os_system_version_get_current_version(out: *mut OsSystemVersion) -> c_int {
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

extern "C" fn darwin_pthread_key_init_np(
    _key: usize,
    _destructor: *const c_void,
) -> c_int {
    0
}

// Pure-Rust RFC 1321 MD5 for CommonCrypto `_CC_MD5`
extern "C" fn darwin_cc_md5(data: *const u8, len: u32, md: *mut u8) -> *mut u8 {
    static FALLBACK_MD: std::sync::Mutex<[u8; 16]> = std::sync::Mutex::new([0u8; 16]);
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

extern "C" fn darwin_os_atomic_cas32(old_val: i32, new_val: i32, the_value: *mut i32) -> u8 {
    if the_value.is_null() { return 0; }
    let a = unsafe { &*(the_value as *const std::sync::atomic::AtomicI32) };
    u8::from(a.compare_exchange(old_val, new_val, std::sync::atomic::Ordering::SeqCst, std::sync::atomic::Ordering::SeqCst).is_ok())
}

extern "C" fn darwin_os_atomic_cas_ptr(old_val: *mut c_void, new_val: *mut c_void, the_value: *mut *mut c_void) -> u8 {
    if the_value.is_null() { return 0; }
    let a = unsafe { &*(the_value as *const std::sync::atomic::AtomicUsize) };
    u8::from(a.compare_exchange(old_val as usize, new_val as usize, std::sync::atomic::Ordering::SeqCst, std::sync::atomic::Ordering::SeqCst).is_ok())
}

extern "C" fn darwin_os_atomic_enqueue(list: *mut usize, new_elem: *mut u8, offset: usize) {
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

extern "C" fn darwin_os_atomic_dequeue(list: *mut usize, offset: usize) -> *mut u8 {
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

extern "C" fn darwin_os_atomic_test_and_set(n: u32, addr: *mut u8) -> u8 {
    if addr.is_null() { return 0; }
    let byte_idx = (n / 8) as usize;
    let mask = 0x80u8 >> (n % 8);
    let a = unsafe { &*(addr.add(byte_idx) as *const std::sync::atomic::AtomicU8) };
    let prev = a.fetch_or(mask, std::sync::atomic::Ordering::SeqCst);
    u8::from((prev & mask) != 0)
}

extern "C" fn darwin_os_atomic_test_and_clear(n: u32, addr: *mut u8) -> u8 {
    if addr.is_null() { return 0; }
    let byte_idx = (n / 8) as usize;
    let mask = 0x80u8 >> (n % 8);
    let a = unsafe { &*(addr.add(byte_idx) as *const std::sync::atomic::AtomicU8) };
    let prev = a.fetch_and(!mask, std::sync::atomic::Ordering::SeqCst);
    u8::from((prev & mask) != 0)
}

extern "C" fn darwin_os_spin_lock_lock(lock: *mut i32) {
    if lock.is_null() { return; }
    let a = unsafe { &*(lock as *const std::sync::atomic::AtomicI32) };
    while a.compare_exchange_weak(0, 1, std::sync::atomic::Ordering::Acquire, std::sync::atomic::Ordering::Relaxed).is_err() {
        std::hint::spin_loop();
    }
}

extern "C" fn darwin_os_spin_lock_unlock(lock: *mut i32) {
    if lock.is_null() { return; }
    let a = unsafe { &*(lock as *const std::sync::atomic::AtomicI32) };
    a.store(0, std::sync::atomic::Ordering::Release);
}

extern "C" fn darwin_reallocf(ptr: *mut c_void, size: usize) -> *mut c_void {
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

extern "C" fn darwin_getmntinfo_r_np(mntbufp: *mut *mut c_void, _flags: c_int) -> c_int {
    if !mntbufp.is_null() {
        unsafe { *mntbufp = core::ptr::null_mut() };
    }
    0
}

extern "C" fn darwin_mach_wait_until(deadline: u64) -> c_int {
    let now = crate::mach::darwin_mach_absolute_time();
    if deadline > now {
        let diff = (deadline - now).min(5_000_000_000);
        std::thread::sleep(std::time::Duration::from_nanos(diff));
    }
    0
}

extern "C" fn darwin_voucher_adopt(_voucher: *mut c_void) -> *mut c_void {
    core::ptr::null_mut()
}

#[repr(C, align(16))]
struct AlignedFloat4x4([f32; 16]);

static MATRIX_IDENTITY_FLOAT4X4: AlignedFloat4x4 = AlignedFloat4x4([
    1.0, 0.0, 0.0, 0.0,
    0.0, 1.0, 0.0, 0.0,
    0.0, 0.0, 1.0, 0.0,
    0.0, 0.0, 0.0, 1.0,
]);

// ============================================================================
// Symbol Resolver Table
// ============================================================================

pub struct LibSystemResolver {
    symbols: HashMap<&'static str, usize>,
    host_libz: usize,
    host_libm: usize,
    host_libcxx: usize,
    host_libcxxabi: usize,
    host_libgcc_s: usize,
}

impl Default for LibSystemResolver {
    fn default() -> Self {
        Self::new()
    }
}

fn try_dlopen_flags(name: &CStr, flags: c_int) -> usize {
    let h = unsafe { dlopen(name.as_ptr(), flags) };
    h as usize
}

fn try_dlopen(name: &CStr) -> usize {
    const RTLD_LAZY: c_int = 1;
    try_dlopen_flags(name, RTLD_LAZY)
}

/// Search bundled runner/workspace `lib64` directories first, then fall back to system library name.
fn try_dlopen_bundled_or_system(filename: &str, global: bool) -> usize {
    const RTLD_LAZY: c_int = 1;
    const RTLD_GLOBAL: c_int = 0x100;
    let flags = if global { RTLD_LAZY | RTLD_GLOBAL } else { RTLD_LAZY };

    let mut search_dirs: Vec<std::path::PathBuf> = Vec::new();
    if let Ok(custom) = std::env::var("MACRUN_RUNTIME_LIB") {
        search_dirs.push(std::path::PathBuf::from(custom));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(bin_dir) = exe.parent() {
            // Installed runner layout: <runner>/bin/macrun-bin -> <runner>/lib64/
            search_dirs.push(bin_dir.join("../lib64"));
            // Cargo build layout: target/{debug,release}/macrun -> runtime/lib64/
            search_dirs.push(bin_dir.join("../../runtime/lib64"));
            // Cargo test layout: target/debug/deps/integration -> runtime/lib64/
            search_dirs.push(bin_dir.join("../../../runtime/lib64"));
        }
    }
    search_dirs.push(std::path::PathBuf::from("runtime/lib64"));

    for dir in search_dirs {
        let candidate = dir.join(filename);
        if candidate.exists() {
            if let Ok(cpath) = CString::new(candidate.to_string_lossy().as_bytes()) {
                let h = try_dlopen_flags(&cpath, flags);
                if h != 0 {
                    return h;
                }
            }
        }
    }

    if let Ok(cname) = CString::new(filename) {
        try_dlopen_flags(&cname, flags)
    } else {
        0
    }
}

fn try_dlsym(handle: usize, macho_symbol: &str) -> Option<usize> {
    if handle == 0 {
        return None;
    }
    let stripped = macho_symbol.strip_prefix('_').unwrap_or(macho_symbol);
    let c_sym = CString::new(stripped).ok()?;
    let ptr = unsafe { dlsym(handle as *mut c_void, c_sym.as_ptr()) };
    if ptr.is_null() {
        None
    } else {
        Some(ptr as usize)
    }
}

impl LibSystemResolver {
    pub fn new() -> Self {
        MAIN_PTHREAD_ID.store(
            unsafe { pthread_self() } as usize,
            std::sync::atomic::Ordering::Relaxed,
        );
        cf::set_main_thread();
        let _ = mach::ensure_mach_dir();

        let mut s: HashMap<&'static str, usize> = HashMap::new();

        macro_rules! reg {
            ($name:expr, $ptr:expr) => {
                s.insert($name, $ptr as *const () as usize);
            };
        }

        // Stdio & globals
        reg!("___stdinp", &raw mut stdin);
        reg!("___stdoutp", &raw mut stdout);
        reg!("___stderrp", &raw mut stderr);
        reg!("___stack_chk_guard", &raw const DARWIN_STACK_CHK_GUARD);
        reg!("___stack_chk_fail", darwin_stack_chk_fail);
        reg!("____chkstk_darwin", darwin_chkstk);
        reg!("___error", darwin_error);
        reg!("dyld_stub_binder", darwin_dyld_stub_binder);

        reg!("_printf", printf);
        reg!("_fprintf", fprintf);
        reg!("_sprintf", sprintf);
        reg!("_snprintf", snprintf);
        reg!("_vprintf", vprintf);
        reg!("_vfprintf", vfprintf);
        reg!("_vsprintf", vsprintf);
        reg!("_vsnprintf", vsnprintf);
        reg!("___snprintf_chk", __snprintf_chk);
        reg!("___sprintf_chk", __sprintf_chk);
        reg!("___vsnprintf_chk", __vsnprintf_chk);
        reg!("___vsprintf_chk", __vsprintf_chk);
        reg!("_puts", puts);
        reg!("_fputs", fputs);
        reg!("_putchar", putchar);
        reg!("_fputc", fputc);
        reg!("_putc", fputc);
        reg!("_getchar", getchar);
        reg!("_fgetc", fgetc);
        reg!("_getc", fgetc);
        reg!("_fgets", fgets);
        reg!("_fopen", darwin_fopen);
        reg!("_fdopen", fdopen);
        reg!("_fclose", fclose);
        reg!("_fread", fread);
        reg!("_fwrite", fwrite);
        reg!("_fflush", fflush);
        reg!("_fseek", fseek);
        reg!("_ftell", ftell);
        reg!("_rewind", rewind);
        reg!("_feof", feof);
        reg!("_ferror", ferror);
        reg!("_clearerr", clearerr);
        reg!("_fileno", fileno);
        reg!("_setvbuf", setvbuf);
        reg!("_perror", darwin_perror);

        // Allocators
        reg!("_malloc", malloc);
        reg!("_calloc", calloc);
        reg!("_realloc", realloc);
        reg!("_free", free);
        reg!("_posix_memalign", posix_memalign);
        reg!("_aligned_alloc", aligned_alloc);

        // Memory & string ops
        reg!("_memcpy", memcpy);
        reg!("_memmove", memmove);
        reg!("_memset", memset);
        reg!("_memcmp", memcmp);
        reg!("_memchr", memchr);
        reg!("_bzero", darwin_bzero);
        reg!("___bzero", darwin_bzero);
        reg!("_memset_pattern4", darwin_memset_pattern4);
        reg!("_memset_pattern8", darwin_memset_pattern8);
        reg!("_memset_pattern16", darwin_memset_pattern16);
        reg!("___memcpy_chk", __memcpy_chk);
        reg!("___memmove_chk", __memmove_chk);
        reg!("___memset_chk", __memset_chk);
        reg!("___strcpy_chk", __strcpy_chk);
        reg!("___strncpy_chk", __strncpy_chk);
        reg!("___strcat_chk", __strcat_chk);
        reg!("_strlen", strlen);
        reg!("_strnlen", strnlen);
        reg!("_strcmp", strcmp);
        reg!("_strncmp", strncmp);
        reg!("_strcasecmp", strcasecmp);
        reg!("_strncasecmp", strncasecmp);
        reg!("_strcpy", strcpy);
        reg!("_strncpy", strncpy);
        reg!("_strlcpy", darwin_strlcpy);
        reg!("_strcat", strcat);
        reg!("_strncat", strncat);
        reg!("_strlcat", darwin_strlcat);
        reg!("_strchr", strchr);
        reg!("_strrchr", strrchr);
        reg!("_strstr", strstr);
        reg!("_strdup", strdup);
        reg!("_strndup", strndup);
        reg!("_strtok", strtok);
        reg!("_strtok_r", strtok_r);
        reg!("_strerror", darwin_strerror);

        // Conversions & algorithms
        reg!("_atoi", atoi);
        reg!("_atol", atol);
        reg!("_atoll", atoll);
        reg!("_atof", atof);
        reg!("_strtol", strtol);
        reg!("_strtoll", strtoll);
        reg!("_strtoul", strtoul);
        reg!("_strtoull", strtoull);
        reg!("_strtod", strtod);
        reg!("_strtof", strtof);
        reg!("_qsort", qsort);
        reg!("_bsearch", bsearch);
        reg!("_abs", abs);
        reg!("_labs", labs);
        reg!("_llabs", labs);
        reg!("_rand", rand);
        reg!("_srand", srand);
        reg!("_arc4random", darwin_arc4random);
        reg!("_arc4random_buf", darwin_arc4random_buf);
        reg!("_arc4random_uniform", darwin_arc4random_uniform);
        reg!("_getentropy", darwin_getentropy);

        // Process & environment
        reg!("_exit", darwin_exit);
        reg!("__exit", darwin_raw_exit);
        reg!("_abort", darwin_abort);
        reg!("_atexit", atexit);
        reg!("___cxa_atexit", darwin_cxa_atexit);
        reg!("_signal", darwin_signal);
        reg!("_sigaction", darwin_sigaction);
        reg!("_sigprocmask", darwin_sigprocmask);
        reg!("_pthread_sigmask", darwin_sigprocmask);
        reg!("_sigaltstack", darwin_sigaltstack);
        reg!("_getenv", darwin_getenv);
        reg!("_setenv", setenv);
        reg!("_unsetenv", unsetenv);
        reg!("_getcwd", getcwd);
        reg!("_chdir", darwin_chdir);
        reg!("_getpid", getpid);
        reg!("_getppid", getppid);
        reg!("_getuid", getuid);
        reg!("_geteuid", geteuid);
        reg!("_getgid", getgid);
        reg!("_getegid", getegid);
        reg!("_isatty", isatty);
        reg!("_sysconf", darwin_sysconf);
        reg!("_uname", darwin_uname);

        // POSIX IO & VM
        reg!("_open", darwin_open);
        reg!("_close", darwin_close);
        reg!("_read", darwin_read);
        reg!("_write", darwin_write);
        reg!("_pread", darwin_pread);
        reg!("_pwrite", darwin_pwrite);
        reg!("_lseek", lseek);
        reg!("_unlink", darwin_unlink);
        reg!("_rename", darwin_rename);
        reg!("_mkdir", darwin_mkdir);
        reg!("_rmdir", darwin_rmdir);
        reg!("_access", darwin_access);
        reg!("_chmod", darwin_chmod);
        reg!("_readlink", darwin_readlink);
        reg!("_symlink", darwin_symlink);
        reg!("_link", darwin_link);
        reg!("_realpath", darwin_realpath);
        reg!("_realpath$DARWIN_EXTSN", darwin_realpath);
        reg!("_dup", dup);
        reg!("_dup2", dup2);
        reg!("_pipe", pipe);
        reg!("_fsync", fsync);
        reg!("_truncate", darwin_truncate);
        reg!("_ftruncate", ftruncate);
        reg!("_fcntl", darwin_fcntl);
        reg!("_ioctl", darwin_ioctl);
        reg!("_mmap", darwin_mmap);
        reg!("_munmap", munmap);
        reg!("_mprotect", mprotect);

        // Stat (INODE64 + plain)
        reg!("_stat$INODE64", darwin_stat64);
        reg!("_lstat$INODE64", darwin_lstat64);
        reg!("_fstat$INODE64", darwin_fstat64);
        reg!("_stat", darwin_stat64);
        reg!("_lstat", darwin_lstat64);
        reg!("_fstat", darwin_fstat64);
        reg!("_opendir$INODE64", darwin_opendir);
        reg!("_opendir", darwin_opendir);
        reg!("_fdopendir$INODE64", darwin_fdopendir);
        reg!("_fdopendir", darwin_fdopendir);
        reg!("_readdir$INODE64", darwin_readdir);
        reg!("_readdir", darwin_readdir);
        reg!("_readdir_r$INODE64", darwin_readdir_r);
        reg!("_readdir_r", darwin_readdir_r);
        reg!("_rewinddir$INODE64", darwin_rewinddir);
        reg!("_rewinddir", darwin_rewinddir);
        reg!("_closedir", darwin_closedir);
        reg!("_nl_langinfo", darwin_nl_langinfo);
        reg!("_setlocale", setlocale);
        reg!("_sem_open", darwin_sem_open);
        reg!("_sem_wait", darwin_sem_wait);
        reg!("_sem_trywait", darwin_sem_trywait);
        reg!("_sem_post", darwin_sem_post);
        reg!("_sem_close", darwin_sem_close);
        reg!("_sem_unlink", darwin_sem_unlink);
        reg!("_shm_open", darwin_shm_open);
        reg!("_shm_unlink", darwin_shm_unlink);

        // Time
        reg!("_time", time);
        reg!("_gettimeofday", darwin_gettimeofday);
        reg!("_clock_gettime", darwin_clock_gettime);
        reg!("_usleep", usleep);
        reg!("_sleep", sleep);
        reg!("_nanosleep", nanosleep);

        // Darwin / Mach / dyld
        reg!("_sysctl", darwin_sysctl);
        reg!("_sysctlbyname", darwin_sysctlbyname);
        reg!("__NSGetExecutablePath", darwin_ns_get_executable_path);
        reg!("__NSGetEnviron", darwin_ns_get_environ);
        reg!("_environ", &raw mut environ);
        reg!("_getpagesize", darwin_getpagesize);
        reg!("__dyld_get_image_header", darwin_dyld_get_image_header);
        reg!("__dyld_image_count", darwin_dyld_image_count);
        reg!("__dyld_get_image_name", darwin_dyld_get_image_name);
        reg!("__dyld_get_image_vmaddr_slide", darwin_dyld_get_image_vmaddr_slide);
        reg!("__tlv_bootstrap", darwin_dyld::darwin_tlv_get_addr);
        reg!("__tlv_atexit", darwin_pthread_noop_ok);

        // Pthreads & unfair locks
        reg!("_pthread_self", pthread_self);
        reg!("_pthread_create", darwin_pthread_create);
        reg!("_pthread_join", pthread_join);
        reg!("_pthread_detach", pthread_detach);
        reg!("_pthread_mutex_init", darwin_pthread_mutex_init);
        reg!("_pthread_mutex_lock", darwin_pthread_mutex_lock);
        reg!("_pthread_mutex_trylock", darwin_pthread_mutex_trylock);
        reg!("_pthread_mutex_unlock", darwin_pthread_mutex_unlock);
        reg!("_pthread_mutex_destroy", darwin_pthread_mutex_destroy);
        reg!("_pthread_mutexattr_init", darwin_pthread_mutexattr_init);
        reg!("_pthread_mutexattr_destroy", pthread_mutexattr_destroy);
        reg!("_pthread_mutexattr_settype", darwin_pthread_mutexattr_settype);
        reg!("_pthread_cond_init", darwin_pthread_cond_init);
        reg!("_pthread_cond_destroy", darwin_pthread_cond_destroy);
        reg!("_pthread_cond_wait", darwin_pthread_cond_wait);
        reg!("_pthread_cond_timedwait", darwin_pthread_cond_timedwait);
        reg!("_pthread_cond_timedwait_relative_np", darwin_pthread_cond_timedwait_relative_np);
        reg!("_pthread_cond_signal", darwin_pthread_cond_signal);
        reg!("_pthread_cond_broadcast", darwin_pthread_cond_broadcast);
        reg!("_pthread_condattr_init", pthread_condattr_init);
        reg!("_pthread_condattr_destroy", pthread_condattr_destroy);
        reg!("_pthread_rwlock_init", darwin_pthread_rwlock_init);
        reg!("_pthread_rwlock_destroy", darwin_pthread_rwlock_destroy);
        reg!("_pthread_rwlock_rdlock", darwin_pthread_rwlock_rdlock);
        reg!("_pthread_rwlock_tryrdlock", darwin_pthread_rwlock_tryrdlock);
        reg!("_pthread_rwlock_wrlock", darwin_pthread_rwlock_wrlock);
        reg!("_pthread_rwlock_trywrlock", darwin_pthread_rwlock_trywrlock);
        reg!("_pthread_rwlock_unlock", darwin_pthread_rwlock_unlock);
        reg!("_pthread_equal", pthread_equal);
        reg!("_pthread_attr_init", darwin_pthread_noop_ok);
        reg!("_pthread_attr_destroy", darwin_pthread_noop_ok);
        reg!("_pthread_attr_setdetachstate", darwin_pthread_noop_ok);
        reg!("_pthread_attr_setstacksize", darwin_pthread_noop_ok);
        reg!("_pthread_attr_setinheritsched", darwin_pthread_noop_ok);
        reg!("_pthread_attr_setschedpolicy", darwin_pthread_noop_ok);
        reg!("_pthread_attr_setschedparam", darwin_pthread_noop_ok);
        reg!("_pthread_setname_np", darwin_pthread_noop_ok);
        reg!("_pthread_main_np", darwin_pthread_main_np);
        // Intercept libc++ std::__1::mutex / condition_variable so Darwin static
        // PTHREAD_MUTEX_INITIALIZER (0x32AAABA7) & PTHREAD_COND_INITIALIZER (0x3CB0B1BB)
        // are converted to Linux glibc layout instead of deadlocking in libc++.so.1!
        reg!("__ZNSt3__15mutex4lockEv", darwin_cpp_mutex_lock);
        reg!("__ZNSt3__15mutex8try_lockEv", darwin_cpp_mutex_try_lock);
        reg!("__ZNSt3__15mutex6unlockEv", darwin_cpp_mutex_unlock);
        reg!("__ZNSt3__15mutexD1Ev", darwin_cpp_mutex_destroy);
        reg!("__ZNSt3__15mutexD2Ev", darwin_cpp_mutex_destroy);
        reg!("__ZNSt3__118condition_variable10notify_oneEv", darwin_cpp_cv_notify_one);
        reg!("__ZNSt3__118condition_variable10notify_allEv", darwin_cpp_cv_notify_all);
        reg!("__ZNSt3__118condition_variableD1Ev", darwin_cpp_cv_destroy);
        reg!("__ZNSt3__118condition_variableD2Ev", darwin_cpp_cv_destroy);
        reg!(
            "__ZNSt3__118condition_variable4waitERNS_11unique_lockINS_5mutexEEE",
            darwin_cpp_cv_wait
        );
        reg!(
            "__ZNSt3__118condition_variable15__do_timed_waitERNS_11unique_lockINS_5mutexEEENS_6chrono10time_pointINS5_12system_clockENS5_8durationIxNS_5ratioILl1ELl1000000000EEEEEEE",
            darwin_cpp_cv_do_timed_wait
        );
        reg!("_os_unfair_lock_lock", darwin_os_unfair_lock_lock);
        reg!("_os_unfair_lock_trylock", darwin_os_unfair_lock_trylock);
        reg!("_os_unfair_lock_unlock", darwin_os_unfair_lock_unlock);

        // Ctype & Darwin runetype locale
        reg!("__DefaultRuneLocale", &raw const DEFAULT_RUNE_LOCALE);
        reg!("___maskrune", darwin_maskrune);
        reg!("___tolower", darwin_tolower);
        reg!("___toupper", darwin_toupper);
        reg!("_isalpha", isalpha);
        reg!("_isdigit", isdigit);
        reg!("_isalnum", isalnum);
        reg!("_isspace", isspace);
        reg!("_isupper", isupper);
        reg!("_islower", islower);
        reg!("_isprint", isprint);
        reg!("_isxdigit", isxdigit);
        reg!("_toupper", toupper);
        reg!("_tolower", tolower);

        // Math
        reg!("_sin", sin);
        reg!("_cos", cos);
        reg!("___sincos_stret", darwin_sincos_stret);
        reg!("___sincosf_stret", darwin_sincosf_stret);
        reg!("_tan", tan);
        reg!("_asin", asin);
        reg!("_acos", acos);
        reg!("_atan", atan);
        reg!("_atan2", atan2);
        reg!("_sqrt", sqrt);
        reg!("_pow", pow);
        reg!("_exp", exp);
        reg!("_log", log);
        reg!("_log10", log10);
        reg!("_floor", floor);
        reg!("_ceil", ceil);
        reg!("_round", round);
        reg!("_fabs", fabs);
        reg!("_fmod", fmod);

        // Mach-O dynamic loading (`dlopen`, `dlsym`, `dlclose`, `dlerror`, `dladdr`)
        reg!("_dlopen", darwin_dlopen);
        reg!("_dlsym", darwin_dlsym);
        reg!("_dlclose", darwin_dlclose);
        reg!("_dlerror", darwin_dlerror);
        reg!("_dladdr", darwin_dladdr);
        reg!("_pthread_key_create", darwin_pthread_key_create);
        reg!("_pthread_key_delete", darwin_pthread_key_delete);
        reg!("_pthread_getspecific", darwin_pthread_getspecific);
        reg!("_pthread_setspecific", darwin_pthread_setspecific);
        reg!("_pthread_once", darwin_pthread_once);
        reg!("_sched_yield", sched_yield);
        reg!("_gethostname", gethostname);
        reg!("_mkstemp", mkstemp);
        reg!("_gmtime_r", gmtime_r);
        reg!("_localtime_r", localtime_r);
        reg!("_mktime", mktime);
        reg!("_strftime", strftime);
        reg!("_strcspn", strcspn);
        reg!("_strspn", strspn);
        reg!("_strpbrk", strpbrk);
        reg!("_wcslen", wcslen);
        reg!("_wcscmp", wcscmp);

        // Darwin setjmp / longjmp, availability, Mach semaphores, statfs, passwd, rlimit, xattr & VFS
        #[cfg(target_arch = "x86_64")]
        {
            reg!("_setjmp", darwin_setjmp);
            reg!("__setjmp", darwin_setjmp);
            reg!("_sigsetjmp", darwin_setjmp);
            reg!("_longjmp", darwin_longjmp);
            reg!("__longjmp", darwin_longjmp);
            reg!("_siglongjmp", darwin_longjmp);
        }
        reg!("__availability_version_check", darwin_availability_version_check);
        reg!("_availability_version_check", darwin_availability_version_check);
        // Apple System Log (`<asl.h>`)
        reg!("_asl_open", darwin_asl_open);
        reg!("_asl_close", darwin_asl_free);
        reg!("_asl_new", darwin_asl_new);
        reg!("_asl_free", darwin_asl_free);
        reg!("_asl_release", darwin_asl_free);
        reg!("_asl_set", darwin_asl_set);
        reg!("_asl_get", darwin_asl_get);
        reg!("_asl_unset", darwin_asl_unset);
        reg!("_asl_set_query", darwin_asl_set_query);
        reg!("_asl_search", darwin_asl_search);
        reg!("_asl_next", darwin_asl_next);
        reg!("_asl_object_next", darwin_asl_next);
        reg!("_asl_send", darwin_asl_send);
        reg!("_asl_log", darwin_asl_log);
        reg!("_asl_vlog", darwin_asl_log);
        reg!("_asl_set_filter", darwin_asl_set_filter);
        reg!("_asl_add_log_file", darwin_asl_file_op);
        reg!("_asl_remove_log_file", darwin_asl_file_op);
        // Low-level Darwin runtime hooks for `libswiftCore.dylib`
        reg!("__NSGetArgc", darwin_ns_get_argc);
        reg!("__NSGetArgv", darwin_ns_get_argv);
        reg!("__NSGetMachExecuteHeader", darwin_ns_get_mach_execute_header);
        reg!("__dyld_is_objc_constant", darwin_dyld_is_objc_constant);
        reg!("_csops", darwin_csops);
        reg!("_issetugid", darwin_issetugid);
        reg!("_malloc_good_size", darwin_malloc_good_size);
        reg!("_malloc_zone_from_ptr", darwin_malloc_zone_from_ptr);
        reg!("_os_signpost_id_generate", darwin_os_signpost_id_generate);
        reg!("_os_system_version_get_current_version", darwin_os_system_version_get_current_version);
        reg!("_pthread_key_init_np", darwin_pthread_key_init_np);
        reg!("_CC_MD5", darwin_cc_md5);
        reg!("_OSAtomicCompareAndSwap32", darwin_os_atomic_cas32);
        reg!("_OSAtomicCompareAndSwap32Barrier", darwin_os_atomic_cas32);
        reg!("_OSAtomicCompareAndSwapPtrBarrier", darwin_os_atomic_cas_ptr);
        reg!("_OSAtomicEnqueue", darwin_os_atomic_enqueue);
        reg!("_OSAtomicDequeue", darwin_os_atomic_dequeue);
        reg!("_OSAtomicTestAndSetBarrier", darwin_os_atomic_test_and_set);
        reg!("_OSAtomicTestAndClearBarrier", darwin_os_atomic_test_and_clear);
        reg!("_OSSpinLockLock", darwin_os_spin_lock_lock);
        reg!("_OSSpinLockUnlock", darwin_os_spin_lock_unlock);
        reg!("_getmntinfo_r_np$INODE64", darwin_getmntinfo_r_np);
        reg!("_mach_wait_until", darwin_mach_wait_until);
        reg!("_matrix_identity_float4x4", &raw const MATRIX_IDENTITY_FLOAT4X4);
        reg!("_reallocf", darwin_reallocf);
        reg!("_voucher_adopt", darwin_voucher_adopt);
        reg!("_semaphore_create", darwin_semaphore_create);
        reg!("_semaphore_destroy", darwin_semaphore_destroy);
        reg!("_semaphore_signal", darwin_semaphore_signal);
        reg!("_semaphore_wait", darwin_semaphore_wait);
        reg!("_semaphore_timedwait", darwin_semaphore_timedwait);
        reg!("_pthread_threadid_np", darwin_pthread_threadid_np);
        reg!("_memset_s", darwin_memset_s);
        reg!("___swbuf", darwin_swbuf);
        reg!("_proc_name", darwin_proc_name);
        reg!("_proc_pidpath", darwin_proc_pidpath);
        reg!("_proc_pidinfo", darwin_proc_pidinfo);
        reg!("_proc_regionfilename", darwin_proc_regionfilename);
        reg!("_proc_listpids", darwin_proc_listpids);
        reg!("_proc_get_wakemon_params", darwin_proc_get_wakemon_params);
        reg!("_proc_rlimit_control", darwin_proc_rlimit_control);
        reg!("_APP_SANDBOX_READ", &raw const APP_SANDBOX_READ);
        reg!("_APP_SANDBOX_READ_WRITE", &raw const APP_SANDBOX_READ_WRITE);
        reg!("_kSBXProfilePureComputation", &raw const K_SBX_PROFILE_PURE_COMP);
        reg!("_sandbox_init", darwin_sandbox_init);
        reg!("_sandbox_init_with_parameters", darwin_sandbox_init_with_parameters);
        reg!("_sandbox_check", darwin_sandbox_check);
        reg!("_sandbox_free_error", darwin_sandbox_free_error);
        reg!("_sandbox_extension_consume", darwin_sandbox_extension_consume);
        reg!("_sandbox_extension_release", darwin_sandbox_extension_release);
        reg!("_sandbox_extension_issue_file", darwin_sandbox_extension_issue_file);
        reg!("___sandbox_ms", darwin_sandbox_ms);
        reg!("_sandbox_create_params", darwin_sandbox_create_params);
        reg!("_sandbox_set_param", darwin_sandbox_set_param);
        reg!("_sandbox_free_params", darwin_sandbox_free_params);
        reg!("_sandbox_compile_string", darwin_sandbox_compile_string);
        reg!("_sandbox_apply", darwin_sandbox_apply);
        reg!("_sandbox_free_profile", darwin_sandbox_free_profile);
        reg!("_pthread_set_qos_class_self_np", darwin_pthread_set_qos_class_self_np);
        reg!("_pthread_get_qos_class_np", darwin_pthread_get_qos_class_np);
        reg!("_pthread_attr_set_qos_class_np", darwin_pthread_noop_ok);
        reg!("_pthread_attr_get_qos_class_np", darwin_pthread_get_qos_class_np);
        reg!("_pthread_override_qos_class_start_np", darwin_pthread_override_qos_class_start_np);
        reg!("_pthread_override_qos_class_end_np", darwin_pthread_noop_ok);
        reg!("_pthread_mutexattr_setpolicy_np", darwin_pthread_noop_ok);
        reg!("_pthread_mutexattr_setprotocol", darwin_pthread_noop_ok);
        reg!("_pthread_attr_getstacksize", darwin_pthread_attr_getstacksize);
        reg!("_pthread_attr_getschedpolicy", darwin_pthread_attr_getschedpolicy);
        reg!("_pthread_get_stackaddr_np", darwin_pthread_get_stackaddr_np);
        reg!("_pthread_get_stacksize_np", darwin_pthread_get_stacksize_np);
        reg!("_pthread_stack_frame_decode_np", darwin_pthread_stack_frame_decode_np);
        reg!("_pthread_getname_np", pthread_getname_np);
        reg!("_malloc_default_zone", darwin_malloc_default_zone);
        reg!("_malloc_default_purgeable_zone", darwin_malloc_default_zone);
        reg!("_malloc_create_zone", darwin_malloc_create_zone);
        reg!("_malloc_set_zone_name", darwin_malloc_set_zone_name);
        reg!("_malloc_size", darwin_malloc_size);
        reg!("_malloc_zone_malloc", darwin_malloc_zone_malloc);
        reg!("_malloc_zone_calloc", darwin_malloc_zone_calloc);
        reg!("_malloc_zone_valloc", darwin_malloc_zone_valloc);
        reg!("_malloc_zone_realloc", darwin_malloc_zone_realloc);
        reg!("_malloc_zone_free", darwin_malloc_zone_free);
        reg!("_malloc_zone_memalign", darwin_malloc_zone_memalign);
        reg!("_malloc_zone_statistics", darwin_malloc_zone_statistics);
        reg!("_malloc_get_all_zones", darwin_malloc_get_all_zones);
        reg!("_notify_register_dispatch", darwin_notify_register_dispatch);
        reg!("_notify_register_file_descriptor", darwin_notify_register_fd);
        reg!("_notify_register_check", darwin_notify_register_check);
        reg!("_notify_check", darwin_notify_check);
        reg!("_notify_get_state", darwin_notify_get_state);
        reg!("_notify_set_state", darwin_notify_ok_u32);
        reg!("_notify_post", darwin_notify_ok_u32);
        reg!("_notify_cancel", darwin_notify_ok_u32);
        reg!("_change_fdguard_np", darwin_change_fdguard_np);
        reg!("_guarded_close_np", darwin_guarded_close_np);
        reg!("_csr_get_active_config", darwin_csr_get_active_config);
        reg!("_gethostuuid", darwin_gethostuuid);
        reg!("_getpeereid", darwin_getpeereid);
        reg!("_responsibility_get_pid_responsible_for_pid", darwin_responsibility_get_pid_responsible_for_pid);
        reg!("_responsibility_spawnattrs_setdisclaim", darwin_pthread_noop_ok);
        reg!("_posix_spawn", darwin_posix_spawn);
        reg!("_posix_spawnp", darwin_posix_spawnp);
        reg!("_posix_spawnattr_init", darwin_posix_spawnattr_init);
        reg!("_posix_spawnattr_destroy", darwin_posix_spawnattr_destroy);
        reg!("_posix_spawnattr_setflags", darwin_posix_spawnattr_setflags);
        reg!("_posix_spawnattr_getflags", darwin_posix_spawnattr_getflags);
        reg!("_posix_spawnattr_setpgroup", darwin_posix_spawnattr_setpgroup);
        reg!("_posix_spawnattr_getpgroup", darwin_posix_spawnattr_getpgroup);
        reg!("_posix_spawnattr_setsigdefault", darwin_pthread_noop_ok);
        reg!("_posix_spawnattr_setsigmask", darwin_pthread_noop_ok);
        reg!("_posix_spawnattr_setbinpref_np", darwin_pthread_noop_ok);
        reg!("_posix_spawnattr_setspecialport_np", darwin_pthread_noop_ok);
        reg!("_posix_spawnattr_setexceptionports_np", darwin_pthread_noop_ok);
        reg!("_posix_spawnattr_set_csm_np", darwin_pthread_noop_ok);
        reg!("_posix_spawn_file_actions_init", darwin_posix_spawn_file_actions_init);
        reg!("_posix_spawn_file_actions_destroy", darwin_posix_spawn_file_actions_destroy);
        reg!("_posix_spawn_file_actions_addclose", darwin_posix_spawn_file_actions_addclose);
        reg!("_posix_spawn_file_actions_adddup2", darwin_posix_spawn_file_actions_adddup2);
        reg!("_posix_spawn_file_actions_addopen", darwin_posix_spawn_file_actions_addopen);
        reg!("_posix_spawn_file_actions_addchdir_np", darwin_posix_spawn_file_actions_addchdir_np);
        reg!("_posix_spawn_file_actions_addinherit_np", darwin_posix_spawn_file_actions_addinherit_np);
        reg!("_close$NOCANCEL", close);
        reg!("_fopen$DARWIN_EXTSN", darwin_fopen);
        reg!("_fdopen$DARWIN_EXTSN", fdopen);
        reg!("_select$1050", net::darwin_select);
        reg!("___strlcpy_chk", darwin_strlcpy_chk);
        reg!("___strlcat_chk", darwin_strlcat_chk);
        reg!("___strncat_chk", darwin_strncat_chk);
        reg!("___exp10f", darwin_exp10f);
        reg!("_srandomdev", darwin_srandomdev);
        reg!("___assert_rtn", darwin_assert_rtn);
        reg!("_abort_report_np", darwin_abort_report_np);
        reg!("_CC_SHA256", darwin_cc_sha256);
        reg!("_statfs$INODE64", darwin_statfs_inode64);
        reg!("_statfs", darwin_statfs_inode64);
        reg!("_fstatfs$INODE64", darwin_fstatfs_inode64);
        reg!("_fstatfs", darwin_fstatfs_inode64);
        reg!("_getpwuid_r", darwin_getpwuid_r);
        reg!("_getpwnam_r", darwin_getpwnam_r);
        reg!("_getgrgid_r", darwin_getgrgid_r);
        reg!("_getrlimit", darwin_getrlimit);
        reg!("_getxattr", darwin_xattr_not_supported);
        reg!("_fgetxattr", darwin_xattr_not_supported);
        reg!("_setxattr", darwin_xattr_not_supported);
        reg!("_fsetxattr", darwin_xattr_not_supported);
        reg!("_listxattr", darwin_xattr_not_supported);
        reg!("_flistxattr", darwin_xattr_not_supported);
        reg!("_removexattr", darwin_xattr_not_supported);
        reg!("_fremovexattr", darwin_xattr_not_supported);
        reg!("_getifaddrs", net::darwin_getifaddrs);
        reg!("_freeifaddrs", net::darwin_freeifaddrs);
        reg!("_if_nametoindex", net::darwin_if_nametoindex);
        reg!("_if_indextoname", net::darwin_if_indextoname);
        reg!("_gethostbyname", net::darwin_gethostbyname);
        reg!("_inet_addr", net::darwin_inet_addr);
        reg!("_inet_ntoa", net::darwin_inet_ntoa);
        reg!("_remove", darwin_remove);
        reg!("_chown", darwin_chown);
        reg!("_utime", darwin_utime);
        reg!("_ftok", darwin_ftok);
        reg!("_pathconf", darwin_pathconf);
        reg!("_renamex_np", darwin_renamex_np);
        reg!("_renameatx_np", darwin_renameatx_np);
        reg!("_clonefile", darwin_clonefile);
        reg!("_clonefileat", darwin_clonefileat);
        reg!("_fclonefileat", darwin_fclonefileat);
        reg!("_fcopyfile", darwin_fcopyfile);
        reg!("_copyfile", darwin_copyfile);
        reg!("_copyfile_state_alloc", darwin_copyfile_state_alloc);
        reg!("_copyfile_state_free", darwin_copyfile_state_free);
        reg!("___atomic_load", darwin_atomic_load);
        reg!("___atomic_store", darwin_atomic_store);
        reg!("_uuid_generate", darwin_uuid_generate);
        reg!("_devname", darwin_devname);
        reg!("_fgetln", darwin_fgetln);
        reg!("_fsctl", darwin_fsctl);
        reg!("_getsectbynamefromheader_64", darwin_getsectbynamefromheader_64);
        reg!("_getsectiondata", darwin_getsectiondata);

        // Security.framework, OSAtomic, & Accelerate.framework stubs
        reg!("_OSAtomicIncrement32", darwin_os_atomic_inc32);
        reg!("_OSAtomicIncrement32Barrier", darwin_os_atomic_inc32);
        reg!("_OSAtomicDecrement32", darwin_os_atomic_dec32);
        reg!("_OSAtomicDecrement32Barrier", darwin_os_atomic_dec32);
        reg!("___darwin_check_fd_set_overflow", darwin_check_fd_set_overflow);
        reg!("___exp10", darwin_exp10);
        reg!("_SecStaticCodeCreateWithPath", darwin_sec_static_code_create);
        reg!("_SecRequirementCreateWithString", darwin_sec_requirement_create);
        reg!("_SecStaticCodeCheckValidity", darwin_sec_check_validity);
        reg!("_SecStaticCodeCheckValidityWithErrors", darwin_sec_check_validity);
        reg!("_vImageConvert_ARGBToYpCbCr_GenerateConversion", darwin_pthread_noop_ok);
        reg!("_vImageConvert_ARGB8888To422CbYpCrYp8", darwin_pthread_noop_ok);
        reg!("_vImageConvert_ARGB8888To422CrYpCbYpCbYpCbYpCrYpCrYp10", darwin_pthread_noop_ok);
        reg!("_vImageConvert_ARGB8888ToRGBA1010102", darwin_pthread_noop_ok);

        // Register Mach, kqueue, ObjC, CoreFoundation, libdispatch, Bonjour mDNS, networking, CommonCrypto, C++ ABI, and GUI shims
        mach::register_symbols(&mut s);
        kqueue::register_symbols(&mut s);
        objc::register_symbols(&mut s);
        objc_extra::register_symbols(&mut s);
        objc_runtime_ext::register_symbols(&mut s);
        cf::register_symbols(&mut s);
        framework_keys::register_symbols(&mut s);
        foundation_ext::register_symbols(&mut s);
        appkit_ext::register_symbols(&mut s);
        launchd::register_symbols(&mut s);
        vdsp::register_symbols(&mut s);
        media::register_symbols(&mut s);
        audio::register_symbols(&mut s);
        swift::register_symbols(&mut s);
        dispatch::register_symbols(&mut s);
        mdns::register_symbols(&mut s);
        host_bridges::register_symbols(&mut s);
        net::register_symbols(&mut s);
        libcxx_sync::register_symbols(&mut s);
        darwin_gui::register_symbols(&mut s);
        cf_ext::register_symbols(&mut s);
        cg_ext::register_symbols(&mut s);
        frameworks_tier1_ext::register_symbols(&mut s);
        frameworks_tier2_ext::register_symbols(&mut s);
        libsystem_ext::register_symbols(&mut s);
        darwin_gui::coregraphics::set_cf_bridge(darwin_gui::coregraphics::CfBridge {
            read_cf_string: cf::read_cf_string,
            create_cf_string: cf::create_cf_string_from_str,
            read_cf_data: cf::read_cf_data_bytes,
            create_cf_data: |bytes| {
                cf::cf_data_create(core::ptr::null(), bytes.as_ptr(), bytes.len() as isize)
            },
            create_cf_array: |items| {
                cf::cf_array_create(
                    core::ptr::null(),
                    items.as_ptr(),
                    items.len() as isize,
                    core::ptr::null(),
                )
            },
            create_cf_dict: |pairs| {
                let keys: Vec<*const c_void> = pairs.iter().map(|&(k, _)| k).collect();
                let vals: Vec<*const c_void> = pairs.iter().map(|&(_, v)| v).collect();
                cf::cf_dictionary_create(
                    core::ptr::null(),
                    keys.as_ptr(),
                    vals.as_ptr(),
                    pairs.len() as isize,
                    core::ptr::null(),
                    core::ptr::null(),
                )
            },
            read_cf_dict_value: |d, k| cf::cf_dictionary_get_value(d, k),
            create_cf_number_i64: |v| {
                cf::cf_number_create(core::ptr::null(), 4, (&raw const v) as *const c_void)
            },
            create_cf_number_f64: |v| {
                cf::cf_number_create(core::ptr::null(), 6, (&raw const v) as *const c_void)
            },
            read_cf_url_path: cf::read_cf_url_path,
        });
        darwin_gui::coretext::init_ct_keys();
        darwin_gui::coregraphics::set_cf_dict_int_lookup(|dict, key| {
            let val = cf::cf_dictionary_get_value(dict, key);
            if val.is_null() {
                return None;
            }
            let mut out: i64 = 0;
            if cf::cf_number_get_value(val, 4, (&raw mut out) as *mut c_void) != 0 && out > 0 {
                Some(out as usize)
            } else {
                None
            }
        });

        let host_libz = try_dlopen(c"libz.so.1");
        let host_libm = try_dlopen(c"libm.so.6");
        // Load libc++abi globally FIRST so libc++.so.1 resolves its dependency automatically.
        let host_libcxxabi = try_dlopen_bundled_or_system("libc++abi.so.1", true);
        let host_libcxx = try_dlopen_bundled_or_system("libc++.so.1", true);
        let host_libgcc_s = try_dlopen(c"libgcc_s.so.1");

        Self {
            symbols: s,
            host_libz,
            host_libm,
            host_libcxx,
            host_libcxxabi,
            host_libgcc_s,
        }
    }

    pub fn symbol_count(&self) -> usize {
        self.symbols.len()
    }

    pub fn has_host_libz(&self) -> bool {
        self.host_libz != 0
    }

    pub fn has_host_libcxx(&self) -> bool {
        self.host_libcxx != 0
    }
}

impl SymbolResolver for LibSystemResolver {
    fn resolve(&self, dylib_hint: Option<&str>, symbol: &str) -> Option<usize> {
        if let Some(&addr) = self.symbols.get(symbol) {
            return Some(addr);
        }
        // Strip macOS ABI suffixes like `$UNIX2003`, `$NOCANCEL`, `$DARWIN_EXTSN`, `$VARIANT$...`
        if let Some((base, _suffix)) = symbol.split_once('$') {
            if let Some(&addr) = self.symbols.get(base) {
                return Some(addr);
            }
        }
        // Bridge Darwin libunwind & compiler-rt exports (often imported under libSystem.B.dylib) to host libgcc_s.so.1
        if symbol.starts_with("__Unwind_") || symbol.starts_with("___") {
            if let Some(addr) = try_dlsym(self.host_libgcc_s, symbol) {
                return Some(addr);
            }
        }
        // Dynamic host library bridging for ABI-compatible libraries (zlib, libm, LLVM libc++)
        if let Some(hint) = dylib_hint.filter(|h| *h != "<flat>") {
            if hint.contains("libz.") {
                if let Some(addr) = try_dlsym(self.host_libz, symbol) {
                    return Some(addr);
                }
            } else if hint.contains("libc++") {
                if let Some(addr) = try_dlsym(self.host_libcxx, symbol)
                    .or_else(|| try_dlsym(self.host_libcxxabi, symbol))
                {
                    return Some(addr);
                }
            } else if hint.contains("libSystem")
                || hint.contains("libsystem_m")
                || hint.contains("CoreServices")
                || hint.contains("Accelerate")
                || hint.contains("vecLib")
            {
                if let Some(addr) = try_dlsym(self.host_libm, symbol) {
                    return Some(addr);
                }
            } else if hint.contains("OpenGL") || hint.contains("AGL") {
                if let Some(addr) = darwin_gui::opengl::resolve_gl_proc(symbol) {
                    return Some(addr);
                }
            }
        } else {
            if symbol.starts_with("_gl") || symbol.starts_with("gl") {
                if let Some(addr) = darwin_gui::opengl::resolve_gl_proc(symbol) {
                    return Some(addr);
                }
            }
            // Flat lookup fallback into zlib / libm / libc++
            if let Some(addr) = try_dlsym(self.host_libz, symbol)
                .or_else(|| try_dlsym(self.host_libm, symbol))
                .or_else(|| try_dlsym(self.host_libcxx, symbol))
                .or_else(|| try_dlsym(self.host_libcxxabi, symbol))
            {
                return Some(addr);
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signal_abi_structs_do_not_overflow_darwin_stack_slots() {
        assert_eq!(core::mem::size_of::<DarwinSigaction>(), 16);

        // Verify sigprocmask writes only 4 bytes (not Linux's 128-byte sigset_t)
        let mut set_guard = [0xdead_beef_u32; 4];
        set_guard[1] = 0x1234_5678;
        assert_eq!(darwin_sigprocmask(1, core::ptr::null(), &raw mut set_guard[1]), 0);
        assert_eq!(set_guard, [0xdead_beef, 0, 0xdead_beef, 0xdead_beef]);

        // Verify sigaction writes only 16 bytes and protects SIGSEGV / SIGSYS / SIGBUS
        let mut sa_buf = [0x55aa_55aa_55aa_55aa_u64; 4];
        let oact = (&raw mut sa_buf[1]) as *mut DarwinSigaction;
        let act = DarwinSigaction {
            sa_handler: 0x1234,
            sa_mask: 0,
            sa_flags: 0,
        };
        assert_eq!(darwin_sigaction(11, &raw const act, oact), 0); // SIGSEGV
        assert_eq!(darwin_sigaction(12, &raw const act, oact), 0); // Darwin SIGSYS -> Linux 31
        assert_eq!(darwin_sigaction(10, &raw const act, oact), 0); // Darwin SIGBUS -> Linux 7
        assert_eq!(sa_buf[0], 0x55aa_55aa_55aa_55aa);
        assert_eq!(sa_buf[1], 0);
        assert_eq!(sa_buf[2], 0);
        assert_eq!(sa_buf[3], 0x55aa_55aa_55aa_55aa);
    }

    #[test]
    fn darwin_pthread_once_and_64bit_key_create() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        static OUTER_COUNT: AtomicUsize = AtomicUsize::new(0);
        static INNER_COUNT: AtomicUsize = AtomicUsize::new(0);
        // Darwin PTHREAD_ONCE_INIT signature = 0x30B1BCBA
        static mut OUTER_ONCE: i64 = 0x30b1_bcba;
        static mut INNER_ONCE: i64 = 0x30b1_bcba;

        extern "C" fn inner_init() {
            INNER_COUNT.fetch_add(1, Ordering::SeqCst);
        }

        extern "C" fn outer_init() {
            OUTER_COUNT.fetch_add(1, Ordering::SeqCst);
            let rc = darwin_pthread_once(&raw mut INNER_ONCE, Some(inner_init));
            assert_eq!(rc, 0);
        }

        assert_eq!(darwin_pthread_once(&raw mut OUTER_ONCE, Some(outer_init)), 0);
        assert_eq!(darwin_pthread_once(&raw mut OUTER_ONCE, Some(outer_init)), 0);
        assert_eq!(OUTER_COUNT.load(Ordering::SeqCst), 1);
        assert_eq!(INNER_COUNT.load(Ordering::SeqCst), 1);

        let mut key: usize = 0xdead_beef_dead_beef;
        assert_eq!(darwin_pthread_key_create(&raw mut key, core::ptr::null()), 0);
        assert_eq!(key >> 32, 0);
        assert_eq!(darwin_pthread_setspecific(key, 0x1234usize as *const c_void), 0);
        assert_eq!(darwin_pthread_getspecific(key) as usize, 0x1234);
        assert_eq!(darwin_pthread_key_delete(key), 0);
    }

    #[test]
    fn darwin_rune_locale_layout_and_maskrune() {
        assert_eq!(core::mem::offset_of!(DarwinRuneLocale, runetype), 0x3c);
        assert_eq!(core::mem::offset_of!(DarwinRuneLocale, maplower), 0x43c);
        assert_eq!(core::mem::offset_of!(DarwinRuneLocale, mapupper), 0x83c);
        assert_ne!(darwin_maskrune(b' ' as c_int, DARWIN_CTYPE_S as u64), 0);
        assert_ne!(darwin_maskrune(b'\n' as c_int, DARWIN_CTYPE_S as u64), 0);
        assert_eq!(darwin_maskrune(b'<' as c_int, DARWIN_CTYPE_S as u64), 0);
        assert_ne!(darwin_maskrune(b'7' as c_int, DARWIN_CTYPE_D as u64), 0);
        assert_ne!(darwin_maskrune(b'Z' as c_int, DARWIN_CTYPE_A as u64), 0);
        assert_eq!(darwin_tolower(b'Q' as c_int), b'q' as c_int);
        assert_eq!(darwin_toupper(b'q' as c_int), b'Q' as c_int);
        assert_eq!(darwin_maskrune(-1, DARWIN_CTYPE_S as u64), 0);
    }

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn darwin_setjmp_longjmp_stays_within_darwin_jmpbuf() {
        // Darwin x86_64 jmp_buf is 148 bytes (37 ints); fill sentinel tail to verify no overflow.
        let mut env = [0xdead_beef_cafe_babe_u64; 25];
        let v = unsafe { darwin_setjmp(env.as_mut_ptr()) };
        if v == 0 {
            // Bytes beyond offset 64 (indices 8..25) must remain untouched.
            assert!(env[8..].iter().all(|&x| x == 0xdead_beef_cafe_babe));
            unsafe { darwin_longjmp(env.as_ptr(), 42) };
        }
        assert_eq!(v, 42);
    }

    #[test]
    fn darwin_sincos_stret_and_mach_semaphore() {
        let sc = darwin_sincos_stret(0.5);
        assert!((sc.sinval - 0.5_f64.sin()).abs() < 1e-12);
        assert!((sc.cosval - 0.5_f64.cos()).abs() < 1e-12);

        let scf = darwin_sincosf_stret(0.5_f32);
        assert!((scf.sinval - 0.5_f32.sin()).abs() < 1e-6);
        assert!((scf.cosval - 0.5_f32.cos()).abs() < 1e-6);

        let mut sem: u32 = 0;
        assert_eq!(darwin_semaphore_create(0, &raw mut sem, 0, 0), 0);
        assert_ne!(sem, 0);
        // Immediate timeout (0s, 1ms) should return KERN_OPERATION_TIMED_OUT (49)
        let wait_1ms: u64 = 1_000_000u64 << 32;
        assert_eq!(darwin_semaphore_timedwait(sem, wait_1ms), 49);
        assert_eq!(darwin_semaphore_signal(sem), 0);
        assert_eq!(darwin_semaphore_wait(sem), 0);
        assert_eq!(darwin_semaphore_destroy(0, sem), 0);
    }

    #[test]
    fn darwin_clonefile_and_fcopyfile_copy_files_with_darwin_semantics() {
        use std::os::unix::fs::PermissionsExt;
        use std::os::unix::io::AsRawFd;

        let dir = std::env::temp_dir().join(format!("macrun_clonefile_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let src_p = dir.join("src.bin");
        let dst_p = dir.join("dst.bin");
        let copy_p = dir.join("fcopy.bin");
        let payload = b"hello macOS clonefile & fcopyfile\0\x01\x02";
        std::fs::write(&src_p, payload).unwrap();
        std::fs::set_permissions(&src_p, std::fs::Permissions::from_mode(0o750)).unwrap();

        let src_c = CString::new(src_p.to_string_lossy().as_bytes()).unwrap();
        let dst_c = CString::new(dst_p.to_string_lossy().as_bytes()).unwrap();

        assert_eq!(darwin_clonefile(src_c.as_ptr(), dst_c.as_ptr(), 0), 0);
        assert_eq!(std::fs::read(&dst_p).unwrap(), payload);
        assert_eq!(std::fs::metadata(&dst_p).unwrap().permissions().mode() & 0o777, 0o750);

        // Existing destination must fail with -1 and Darwin EEXIST (17)
        set_darwin_errno(0);
        assert_eq!(darwin_clonefile(src_c.as_ptr(), dst_c.as_ptr(), 0), -1);
        assert_eq!(DARWIN_ERRNO.with(|e| e.get()), 17);

        let f_in = std::fs::File::open(&src_p).unwrap();
        let f_out = std::fs::File::create(&copy_p).unwrap();
        let st = darwin_copyfile_state_alloc();
        assert!(!st.is_null());
        assert_eq!(darwin_fcopyfile(f_in.as_raw_fd(), f_out.as_raw_fd(), st, 1 << 3), 0);
        assert_eq!(darwin_copyfile_state_free(st), 0);
        drop(f_out);
        drop(f_in);
        assert_eq!(std::fs::read(&copy_p).unwrap(), payload);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn readonly_mount_blocks_writes_with_erofs_and_allows_reads() {
        use darwin_sys::mounts::{MacFilesystemSettings, MountEntry, UserDirsMode};

        let dir = std::env::temp_dir().join(format!("macrun_ro_mount_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let existing = dir.join("readonly.txt");
        std::fs::write(&existing, b"safe-read").unwrap();

        let mut cfg = MacFilesystemSettings {
            user_dirs: UserDirsMode::Isolated,
            host_home: None,
            mounts: Vec::new(),
        };
        cfg.upsert_mount(MountEntry {
            name: "ReadOnlyBox".to_string(),
            host_path: dir.to_string_lossy().into_owned(),
            read_only: true,
        })
        .unwrap();
        vfs::set_filesystem_settings(&cfg);

        let ro_virt = CString::new("/Volumes/ReadOnlyBox/readonly.txt").unwrap();
        let ro_new = CString::new("/Volumes/ReadOnlyBox/new.txt").unwrap();
        let ro_dir = CString::new("/Volumes/ReadOnlyBox/subdir").unwrap();

        // Reading succeeds
        let rfd = darwin_open(ro_virt.as_ptr(), 0, 0);
        assert!(rfd >= 0);
        unsafe { close(rfd) };
        let fp = darwin_fopen(ro_virt.as_ptr(), c"r".as_ptr());
        assert!(!fp.is_null());
        unsafe { fclose(fp) };

        // All mutating calls return -1/null with DARWIN_EROFS (30)
        set_darwin_errno(0);
        assert_eq!(darwin_open(ro_virt.as_ptr(), 1, 0), -1); // O_WRONLY
        assert_eq!(DARWIN_ERRNO.with(|e| e.get()), 30);

        set_darwin_errno(0);
        assert_eq!(darwin_open(ro_new.as_ptr(), 0x0201, 0o644), -1); // O_WRONLY | O_CREAT
        assert_eq!(DARWIN_ERRNO.with(|e| e.get()), 30);

        set_darwin_errno(0);
        assert!(darwin_fopen(ro_new.as_ptr(), c"w".as_ptr()).is_null());
        assert_eq!(DARWIN_ERRNO.with(|e| e.get()), 30);

        set_darwin_errno(0);
        assert_eq!(darwin_unlink(ro_virt.as_ptr()), -1);
        assert_eq!(DARWIN_ERRNO.with(|e| e.get()), 30);

        set_darwin_errno(0);
        assert_eq!(darwin_mkdir(ro_dir.as_ptr(), 0o755), -1);
        assert_eq!(DARWIN_ERRNO.with(|e| e.get()), 30);

        set_darwin_errno(0);
        assert_eq!(darwin_access(ro_virt.as_ptr(), 2), -1); // W_OK
        assert_eq!(DARWIN_ERRNO.with(|e| e.get()), 30);

        set_darwin_errno(0);
        assert_eq!(darwin_clonefile(ro_virt.as_ptr(), ro_new.as_ptr(), 0), -1);
        assert_eq!(DARWIN_ERRNO.with(|e| e.get()), 30);

        assert!(existing.exists());
        assert!(!dir.join("new.txt").exists());

        vfs::set_filesystem_settings(&MacFilesystemSettings::default());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn darwin_ioctl_translates_fionread_and_fionbio() {
        let mut fds = [-1i32; 2];
        assert_eq!(unsafe { pipe(fds.as_mut_ptr()) }, 0);
        let msg = b"hello";
        assert_eq!(
            unsafe { write(fds[1], msg.as_ptr() as *const c_void, msg.len()) },
            msg.len() as isize
        );

        let mut avail: c_int = 0;
        let rc = darwin_ioctl(
            fds[0],
            0x4004_667f, // Darwin FIONREAD
            (&raw mut avail) as usize,
        );
        assert_eq!(rc, 0);
        assert_eq!(avail, 5);

        // Drain pipe, enable non-blocking via Darwin FIONBIO, verify EAGAIN
        let mut sink = [0u8; 8];
        assert_eq!(
            unsafe { read(fds[0], sink.as_mut_ptr() as *mut c_void, sink.len()) },
            5
        );
        let mut one: c_int = 1;
        assert_eq!(
            darwin_ioctl(
                fds[0],
                0x8004_667e, // Darwin FIONBIO
                (&raw mut one) as usize,
            ),
            0
        );
        let r = unsafe { read(fds[0], sink.as_mut_ptr() as *mut c_void, sink.len()) };
        assert_eq!(r, -1);
        assert_eq!(unsafe { *__errno_location() }, 11); // Linux EAGAIN

        unsafe {
            close(fds[0]);
            close(fds[1]);
        }
    }

    #[test]
    fn darwin_proc_pidpath_returns_exe_path_and_errors() {
        let prev_path = get_executable_path();
        let prev_header = MAIN_IMAGE_HEADER.load(Ordering::Relaxed);
        let sample = "/Applications/Test.app/Contents/MacOS/Test";
        set_process_metadata(sample, 0);

        let pid = unsafe { getpid() };
        let mut buf = [0u8; 256];
        let len = darwin_proc_pidpath(pid, buf.as_mut_ptr() as *mut c_void, buf.len() as u32);
        assert_eq!(len, sample.len() as c_int);
        assert_eq!(&buf[..sample.len()], sample.as_bytes());
        assert_eq!(buf[sample.len()], 0);

        set_darwin_errno(0);
        assert_eq!(darwin_proc_pidpath(pid, core::ptr::null_mut(), 256), 0);
        assert_eq!(
            DARWIN_ERRNO.with(|e| e.get()),
            darwin_abi::errno::DARWIN_EFAULT
        );

        set_darwin_errno(0);
        assert_eq!(
            darwin_proc_pidpath(pid, buf.as_mut_ptr() as *mut c_void, 0),
            0
        );
        assert_eq!(
            DARWIN_ERRNO.with(|e| e.get()),
            darwin_abi::errno::DARWIN_ENOMEM
        );

        set_darwin_errno(0);
        assert_eq!(
            darwin_proc_pidpath(pid, buf.as_mut_ptr() as *mut c_void, 4),
            0
        );
        assert_eq!(
            DARWIN_ERRNO.with(|e| e.get()),
            darwin_abi::errno::DARWIN_ENOMEM
        );

        set_darwin_errno(0);
        assert_eq!(
            darwin_proc_pidpath(0, buf.as_mut_ptr() as *mut c_void, buf.len() as u32),
            0
        );
        assert_eq!(
            DARWIN_ERRNO.with(|e| e.get()),
            darwin_abi::errno::DARWIN_ESRCH
        );

        set_darwin_errno(0);
        assert_eq!(
            darwin_proc_pidpath(-1, buf.as_mut_ptr() as *mut c_void, buf.len() as u32),
            0
        );
        assert_eq!(
            DARWIN_ERRNO.with(|e| e.get()),
            darwin_abi::errno::DARWIN_ESRCH
        );

        set_darwin_errno(0);
        assert_eq!(
            darwin_proc_pidpath(i32::MAX, buf.as_mut_ptr() as *mut c_void, buf.len() as u32),
            0
        );
        assert_eq!(
            DARWIN_ERRNO.with(|e| e.get()),
            darwin_abi::errno::DARWIN_ESRCH
        );

        assert!(LibSystemResolver::new().resolve(None, "_proc_pidpath").is_some());

        set_process_metadata(&prev_path, prev_header);
    }

    #[cfg(target_arch = "x86_64")]
    #[test]
    fn darwin_pthread_tsd_gs_sync_and_destructor() {
        use std::sync::atomic::AtomicU64;

        let mut key: usize = 0;
        assert_eq!(darwin_pthread_key_create(&raw mut key, core::ptr::null()), 0);
        assert!(
            (DARWIN_TSD_USER_BASE..512).contains(&key),
            "expected dynamic key in 256..512, got {key}"
        );

        let sentinel: usize = 0x1122_3344_5566_7788;
        assert_eq!(
            darwin_pthread_setspecific(key, sentinel as *const c_void),
            0
        );
        assert_eq!(darwin_pthread_getspecific(key) as usize, sentinel);

        let gs_slot: u64;
        let gs_self: u64;
        unsafe {
            core::arch::asm!(
                "mov {slot}, gs:[{k}*8]",
                "mov {self_slot}, gs:[0]",
                slot = out(reg) gs_slot,
                self_slot = out(reg) gs_self,
                k = in(reg) key,
            );
        }
        assert_eq!(gs_slot as usize, sentinel);
        assert_eq!(gs_self, unsafe { pthread_self() } as u64);
        assert_eq!(darwin_pthread_key_delete(key), 0);

        struct DtorCheck {
            key: usize,
            called: AtomicBool,
            received: AtomicUsize,
            gs_during_dtor: AtomicU64,
        }

        extern "C" fn tsd_dtor(raw: *mut c_void) {
            let chk = unsafe { Arc::from_raw(raw as *const DtorCheck) };
            chk.received.store(raw as usize, Ordering::SeqCst);
            let slot_now: u64;
            unsafe {
                core::arch::asm!(
                    "mov {slot}, gs:[{k}*8]",
                    slot = out(reg) slot_now,
                    k = in(reg) chk.key,
                );
            }
            chk.gs_during_dtor.store(slot_now, Ordering::SeqCst);
            chk.called.store(true, Ordering::SeqCst);
        }

        let mut dtor_key: usize = 0;
        assert_eq!(
            darwin_pthread_key_create(&raw mut dtor_key, tsd_dtor as *const c_void),
            0
        );
        let check = Arc::new(DtorCheck {
            key: dtor_key,
            called: AtomicBool::new(false),
            received: AtomicUsize::new(0),
            gs_during_dtor: AtomicU64::new(u64::MAX),
        });
        let raw_ptr = Arc::into_raw(Arc::clone(&check)) as usize;

        let handle = std::thread::spawn(move || {
            assert_eq!(
                darwin_pthread_setspecific(dtor_key, raw_ptr as *const c_void),
                0
            );
            assert_eq!(darwin_pthread_getspecific(dtor_key) as usize, raw_ptr);
        });
        handle.join().unwrap();

        assert!(check.called.load(Ordering::SeqCst));
        assert_eq!(check.received.load(Ordering::SeqCst), raw_ptr);
        assert_eq!(check.gs_during_dtor.load(Ordering::SeqCst), 0);
        assert_eq!(darwin_pthread_key_delete(dtor_key), 0);
    }

    #[test]
    fn darwin_qos_stack_malloc_zone_and_sha256() {
        assert_eq!(darwin_pthread_set_qos_class_self_np(0x21, -2), 0);
        let mut qos: c_uint = 0;
        let mut relprio: c_int = 0;
        assert_eq!(
            darwin_pthread_get_qos_class_np(0, &raw mut qos, &raw mut relprio),
            0
        );
        assert_eq!(qos, 0x21);
        assert_eq!(relprio, -2);

        let self_tid = unsafe { pthread_self() };
        let stack_top = darwin_pthread_get_stackaddr_np(self_tid);
        let stack_sz = darwin_pthread_get_stacksize_np(self_tid);
        assert!(!stack_top.is_null());
        assert!(stack_sz >= 64 * 1024);

        let zone = darwin_malloc_default_zone();
        assert!(!zone.is_null());
        let ptr = darwin_malloc_zone_malloc(zone, 128);
        assert!(!ptr.is_null());
        assert!(darwin_malloc_size(ptr) >= 128);
        darwin_malloc_zone_free(zone, ptr);

        let mut digest = [0u8; 32];
        let ret = darwin_cc_sha256(b"abc".as_ptr(), 3, digest.as_mut_ptr());
        assert_eq!(ret, digest.as_mut_ptr());
        let expected: [u8; 32] = [
            0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea, 0x41, 0x41, 0x40, 0xde, 0x5d, 0xae,
            0x22, 0x23, 0xb0, 0x03, 0x61, 0xa3, 0x96, 0x17, 0x7a, 0x9c, 0xb4, 0x10, 0xff, 0x61,
            0xf2, 0x00, 0x15, 0xad,
        ];
        assert_eq!(digest, expected);

        let resolver = LibSystemResolver::new();
        assert!(
            resolver
                .resolve(
                    Some("/System/Library/Frameworks/CoreServices.framework/Versions/A/CoreServices"),
                    "_exp2"
                )
                .is_some()
        );
        assert!(
            resolver
                .resolve(
                    Some("/System/Library/Frameworks/CoreServices.framework/Versions/A/CoreServices"),
                    "_log2"
                )
                .is_some()
        );

        let sb_params = darwin_sandbox_create_params();
        assert!(!sb_params.is_null());
        let mut sb_err: *mut c_char = 1usize as *mut c_char;
        let sb_prof = darwin_sandbox_compile_string(c"(version 1)".as_ptr(), sb_params, &raw mut sb_err);
        assert!(sb_err.is_null());
        assert!(!sb_prof.is_null());
        unsafe {
            let prof = &*(sb_prof as *const DarwinSandboxProfile);
            assert!(!prof.data.is_null());
            assert_eq!(prof.size, 14);
        }
        assert_eq!(darwin_sandbox_apply(sb_prof), 0);
        darwin_sandbox_free_profile(sb_prof);
        darwin_sandbox_free_params(sb_params);
    }

    #[test]
    fn darwin_posix_spawn_structs_fit_8_bytes_and_spawn_child() {
        #[link(name = "c")]
        unsafe extern "C" {
            fn waitpid(pid: c_int, status: *mut c_int, options: c_int) -> c_int;
        }

        // Surround 8-byte Darwin posix_spawnattr_t and posix_spawn_file_actions_t slots
        // with stack sentinels to guarantee zero stack overflow.
        let mut attr_slots = [0xdead_beef_cafe_babe_u64; 3];
        let mut fa_slots = [0xdead_beef_cafe_babe_u64; 3];
        let attr_ptr = (&raw mut attr_slots[1]) as *mut *mut c_void;
        let fa_ptr = (&raw mut fa_slots[1]) as *mut *mut c_void;

        assert_eq!(darwin_posix_spawnattr_init(attr_ptr), 0);
        assert_eq!(attr_slots[0], 0xdead_beef_cafe_babe);
        assert_eq!(attr_slots[2], 0xdead_beef_cafe_babe);
        assert_eq!(darwin_posix_spawnattr_setflags(attr_ptr, 0x0040), 0);
        let mut got_flags: i16 = 0;
        assert_eq!(darwin_posix_spawnattr_getflags(attr_ptr, &raw mut got_flags), 0);
        assert_eq!(got_flags, 0x0040);

        assert_eq!(darwin_posix_spawn_file_actions_init(fa_ptr), 0);
        assert_eq!(fa_slots[0], 0xdead_beef_cafe_babe);
        assert_eq!(fa_slots[2], 0xdead_beef_cafe_babe);
        assert_eq!(darwin_posix_spawn_file_actions_adddup2(fa_ptr, 1, 1), 0);
        assert_eq!(
            darwin_posix_spawn_file_actions_addopen(fa_ptr, 2, c"/dev/null".as_ptr(), 2, 0),
            0
        );

        let mut pid: c_int = 0;
        let argv = [c"/bin/true".as_ptr(), core::ptr::null()];
        let envp = [core::ptr::null()];
        let rc = darwin_posix_spawn(
            &raw mut pid,
            c"/bin/true".as_ptr(),
            fa_ptr,
            attr_ptr,
            argv.as_ptr(),
            envp.as_ptr(),
        );
        assert_eq!(rc, 0);
        assert!(pid > 0);

        let mut status: c_int = -1;
        assert_eq!(unsafe { waitpid(pid, &raw mut status, 0) }, pid);
        assert_eq!(status, 0);

        assert_eq!(darwin_posix_spawn_file_actions_destroy(fa_ptr), 0);
        assert_eq!(darwin_posix_spawnattr_destroy(attr_ptr), 0);
        assert_eq!(attr_slots, [0xdead_beef_cafe_babe, 0, 0xdead_beef_cafe_babe]);
        assert_eq!(fa_slots, [0xdead_beef_cafe_babe, 0, 0xdead_beef_cafe_babe]);
    }

    #[test]
    fn darwin_rewinddir_gss_and_atem_symbols_resolve() {
        let dir = darwin_opendir(c"/tmp".as_ptr());
        assert!(!dir.is_null());
        let first = darwin_readdir(dir);
        assert!(!first.is_null());
        darwin_rewinddir(dir);
        let after_rewind = darwin_readdir(dir);
        assert!(!after_rewind.is_null());
        assert_eq!(darwin_closedir(dir), 0);

        let mut minor = 1u32;
        let mut msg_ctx = 1u32;
        let mut buf = net::GssBufferDesc {
            length: 0,
            value: core::ptr::null_mut(),
        };
        assert_eq!(
            net::darwin_gss_display_status(
                &raw mut minor,
                0,
                1,
                core::ptr::null(),
                &raw mut msg_ctx,
                &raw mut buf,
            ),
            net::GSS_S_COMPLETE
        );
        assert_eq!(minor, 0);
        assert_eq!(msg_ctx, 0);
        assert!(buf.length > 0 && !buf.value.is_null());
        assert_eq!(
            net::darwin_gss_release_buffer(&raw mut minor, &raw mut buf),
            net::GSS_S_COMPLETE
        );
        assert_eq!(buf.length, 0);
        assert!(buf.value.is_null());

        let resolver = LibSystemResolver::new();
        for sym in [
            "_rewinddir$INODE64",
            "_rewinddir",
            "__res",
            "_NSFontWeightRegular",
            "_NSAppearanceNameAqua",
            "_OBJC_CLASS_$_NSData",
            "_OBJC_CLASS_$_MTLCaptureManager",
            "_IOPMAssertionDeclareUserActivity",
            "_MIDIPacketListInit",
            "_kMIDIPropertyName",
            "_gss_init_sec_context",
            "___gss_c_nt_hostbased_service_oid_desc",
        ] {
            let addr = resolver.resolve(None, sym).unwrap_or_else(|| panic!("missing {sym}"));
            assert_ne!(addr, 0);
        }

        let oid_ptr = resolver
            .resolve(None, "___gss_c_nt_hostbased_service_oid_desc")
            .unwrap() as *const net::GssOidDesc;
        unsafe {
            assert_eq!((*oid_ptr).length, 10);
            assert!(!(*oid_ptr).elements.is_null());
        }
    }

    #[test]
    fn darwin_atomic_uuid_fgetln_and_getsectiondata() {
        let src: u64 = 0x1122_3344_5566_7788;
        let mut dst: u64 = 0;
        darwin_atomic_load(8, (&raw const src) as *const u8, (&raw mut dst) as *mut u8, 5);
        assert_eq!(dst, src);
        let new_val: u64 = 0x8877_6655_4433_2211;
        darwin_atomic_store(8, (&raw mut dst) as *mut u8, (&raw const new_val) as *const u8, 5);
        assert_eq!(dst, new_val);

        let mut u = [0u8; 16];
        darwin_uuid_generate(u.as_mut_ptr());
        assert_eq!(u[6] & 0xf0, 0x40);
        assert_eq!(u[8] & 0xc0, 0x80);

        assert_eq!(darwin_fsctl(core::ptr::null(), 0, core::ptr::null_mut(), 0), -1);
        assert_ne!(unsafe { CStr::from_ptr(darwin_devname(0, 0)) }.to_bytes().len(), 0);

        // fgetln over a real temp file
        let tmp_path = format!("/tmp/macrun_fgetln_test_{}.txt", std::process::id());
        std::fs::write(&tmp_path, b"alpha\nbeta").unwrap();
        let c_path = CString::new(tmp_path.as_str()).unwrap();
        let fp = darwin_fopen(c_path.as_ptr(), c"r".as_ptr());
        assert!(!fp.is_null());
        let mut line_len = 0usize;
        let l1 = darwin_fgetln(fp, &raw mut line_len);
        assert!(!l1.is_null());
        assert_eq!(unsafe { core::slice::from_raw_parts(l1 as *const u8, line_len) }, b"alpha\n");
        let l2 = darwin_fgetln(fp, &raw mut line_len);
        assert!(!l2.is_null());
        assert_eq!(unsafe { core::slice::from_raw_parts(l2 as *const u8, line_len) }, b"beta");
        assert!(darwin_fgetln(fp, &raw mut line_len).is_null());
        assert_eq!(line_len, 0);
        unsafe { fclose(fp) };
        let _ = std::fs::remove_file(&tmp_path);

        // Mach-O 64 section lookup & slide resolution
        #[repr(C)]
        struct SyntheticMachO {
            hdr: MachHeader64,
            seg: MachSegmentCommand64,
            sect: MachSection64,
            payload: [u8; 4],
        }
        let mut img = SyntheticMachO {
            hdr: MachHeader64 {
                magic: 0xfeed_facf,
                cputype: 0x0100_0007,
                cpusubtype: 3,
                filetype: 6,
                ncmds: 1,
                sizeofcmds: (core::mem::size_of::<MachSegmentCommand64>()
                    + core::mem::size_of::<MachSection64>()) as u32,
                flags: 0,
                reserved: 0,
            },
            seg: MachSegmentCommand64 {
                cmd: 0x19,
                cmdsize: (core::mem::size_of::<MachSegmentCommand64>()
                    + core::mem::size_of::<MachSection64>()) as u32,
                segname: *b"__TEXT\0\0\0\0\0\0\0\0\0\0",
                vmaddr: 0x1000,
                vmsize: 0x1000,
                fileoff: 0,
                filesize: core::mem::size_of::<SyntheticMachO>() as u64,
                maxprot: 5,
                initprot: 5,
                nsects: 1,
                flags: 0,
            },
            sect: MachSection64 {
                sectname: *b"__custom\0\0\0\0\0\0\0\0",
                segname: *b"__TEXT\0\0\0\0\0\0\0\0\0\0",
                addr: 0x1000 + core::mem::offset_of!(SyntheticMachO, payload) as u64,
                size: 4,
                offset: core::mem::offset_of!(SyntheticMachO, payload) as u32,
                align: 0,
                reloff: 0,
                nreloc: 0,
                flags: 0,
                reserved1: 0,
                reserved2: 0,
                reserved3: 0,
            },
            payload: [0xde, 0xad, 0xbe, 0xef],
        };
        let sref = darwin_getsectbynamefromheader_64(
            &raw const img.hdr,
            c"__TEXT".as_ptr(),
            c"__custom".as_ptr(),
        );
        assert_eq!(sref as usize, (&raw const img.sect) as usize);
        let mut sec_sz = 0usize;
        let data = darwin_getsectiondata(
            &raw const img.hdr,
            c"__TEXT".as_ptr(),
            c"__custom".as_ptr(),
            &raw mut sec_sz,
        );
        assert_eq!(sec_sz, 4);
        assert_eq!(unsafe { core::slice::from_raw_parts(data, 4) }, &[0xde, 0xad, 0xbe, 0xef]);
        let _ = &mut img;
    }
}
