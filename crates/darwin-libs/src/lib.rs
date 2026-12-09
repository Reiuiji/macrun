//! Native ABI thunks for macOS `libSystem.B.dylib` and umbrella libraries.
//!
//! On x86_64, macOS and Linux share the System V AMD64 calling convention.
//! Functions whose C ABI matches identically (e.g. `printf`, `malloc`, `strlen`, `memcpy`)
//! bind directly to host libc/libm symbols, while functions with Darwin-specific flags,
//! structs, errno values, or semantics route through thin ABI translation thunks here.

pub mod cf;
pub mod dispatch;
pub mod mdns;
pub(crate) mod menubar;
pub mod net;
pub mod objc;

use std::cell::Cell;
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_int, c_long, c_uint, c_ulong, c_void};
use std::sync::atomic::{AtomicI64, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock, RwLock};
use std::time::Duration;

use darwin_abi::errno::{DARWIN_EINVAL, linux_to_darwin_errno};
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
use darwin_sys::mach::{
    MACH_HOST_SELF_PORT, MACH_TASK_SELF_PORT, MACH_THREAD_SELF_PORT, MachTimebaseInfo,
    mach_absolute_time_ns,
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

#[unsafe(no_mangle)]
static mut DARWIN_MACH_TASK_SELF: u32 = MACH_TASK_SELF_PORT;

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
fn set_darwin_errno(err: i32) {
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

    // Process / env / POSIX
    fn exit(status: c_int) -> !;
    fn _exit(status: c_int) -> !;
    fn abort() -> !;
    fn atexit(func: extern "C" fn()) -> c_int;
    fn signal(signum: c_int, handler: usize) -> usize;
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
    fn readdir(dirp: *mut c_void) -> *mut LinuxDirent;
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
    fn pthread_key_delete(key: c_uint) -> c_int;
    fn pthread_getspecific(key: c_uint) -> *mut c_void;
    fn pthread_setspecific(key: c_uint, value: *const c_void) -> c_int;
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
    fn poll(fds: *mut c_void, nfds: c_ulong, timeout: c_int) -> c_int;
    fn shutdown(sockfd: c_int, how: c_int) -> c_int;
    fn listen(sockfd: c_int, backlog: c_int) -> c_int;
    fn send(sockfd: c_int, buf: *const c_void, len: usize, flags: c_int) -> isize;
    fn recv(sockfd: c_int, buf: *mut c_void, len: usize, flags: c_int) -> isize;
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
    eprintln!("[macrun] fatal: stack smashing detected (__stack_chk_fail)");
    std::process::abort();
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

extern "C" fn darwin_mach_absolute_time() -> u64 {
    mach_absolute_time_ns()
}

extern "C" fn darwin_mach_timebase_info(info: *mut MachTimebaseInfo) -> c_int {
    if !info.is_null() {
        unsafe {
            (*info).numer = 1;
            (*info).denom = 1;
        }
        0
    } else {
        4 // KERN_INVALID_ARGUMENT
    }
}

extern "C" fn darwin_mach_host_self() -> u32 {
    MACH_HOST_SELF_PORT
}

extern "C" fn darwin_mach_thread_self() -> u32 {
    MACH_THREAD_SELF_PORT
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

extern "C" fn guest_thread_trampoline(raw: *mut c_void) -> *mut c_void {
    let start = unsafe { Box::from_raw(raw as *mut GuestThreadStart) };
    let mut tsd_page = vec![0u64; 512];
    let tsd_base = tsd_page.as_mut_ptr() as u64;
    tsd_page[0] = unsafe { pthread_self() } as u64;
    unsafe {
        let _ = darwin_sys::linux::raw_syscall2(
            darwin_sys::linux::NR_ARCH_PRCTL,
            darwin_sys::linux::ARCH_SET_GS,
            tsd_base,
        );
    }
    let ret = (start.func)(start.arg);
    drop(tsd_page);
    ret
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

extern "C" fn darwin_pthread_mutex_init(m: *mut c_void, attr: *const c_void) -> c_int {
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

extern "C" fn darwin_pthread_cond_init(c: *mut c_void, _attr: *const c_void) -> c_int {
    if c.is_null() {
        return DARWIN_EINVAL;
    }
    unsafe {
        core::ptr::write_bytes(c as *mut u8, 0, 48);
        pthread_cond_init(c, core::ptr::null())
    }
}

extern "C" fn darwin_pthread_cond_destroy(c: *mut c_void) -> c_int {
    ensure_linux_cond_init(c);
    unsafe { pthread_cond_destroy(c) }
}

extern "C" fn darwin_pthread_cond_wait(c: *mut c_void, m: *mut c_void) -> c_int {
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

extern "C" fn darwin_pthread_cond_signal(c: *mut c_void) -> c_int {
    ensure_linux_cond_init(c);
    unsafe { pthread_cond_signal(c) }
}

extern "C" fn darwin_pthread_cond_broadcast(c: *mut c_void) -> c_int {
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

extern "C" fn darwin_pthread_mutex_lock(m: *mut c_void) -> c_int {
    ensure_linux_mutex_init(m);
    unsafe { pthread_mutex_lock(m) }
}

extern "C" fn darwin_pthread_mutex_trylock(m: *mut c_void) -> c_int {
    ensure_linux_mutex_init(m);
    let rc = unsafe { pthread_mutex_trylock(m) };
    if rc == 0 {
        0
    } else {
        linux_to_darwin_errno(rc)
    }
}

extern "C" fn darwin_pthread_mutex_unlock(m: *mut c_void) -> c_int {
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

extern "C" fn darwin_pthread_mutex_destroy(m: *mut c_void) -> c_int {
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
    // Never overwrite SIGBUS (7), SIGSEGV (11), or SIGSYS (31, required by Linux SUD)
    matches!(lsig, 7 | 11 | 31)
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
    let mut lk: c_uint = 0;
    let rc = unsafe { pthread_key_create(&raw mut lk, destructor) };
    if rc == 0 {
        unsafe { *key = lk as usize };
        0
    } else {
        linux_to_darwin_errno(rc)
    }
}

extern "C" fn darwin_pthread_key_delete(key: usize) -> c_int {
    let rc = unsafe { pthread_key_delete(key as c_uint) };
    if rc == 0 {
        0
    } else {
        linux_to_darwin_errno(rc)
    }
}

extern "C" fn darwin_pthread_getspecific(key: usize) -> *mut c_void {
    unsafe { pthread_getspecific(key as c_uint) }
}

extern "C" fn darwin_pthread_setspecific(key: usize, val: *const c_void) -> c_int {
    let rc = unsafe { pthread_setspecific(key as c_uint, val) };
    if rc == 0 {
        0
    } else {
        linux_to_darwin_errno(rc)
    }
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

extern "C" fn darwin_getifaddrs(ifap: *mut *mut c_void) -> c_int {
    if !ifap.is_null() {
        unsafe { *ifap = core::ptr::null_mut() };
    }
    0
}

extern "C" fn darwin_freeifaddrs(_ifa: *mut c_void) {}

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
        reg!("_mach_task_self_", &raw mut DARWIN_MACH_TASK_SELF);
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
        reg!("_abort", abort);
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
        reg!("_close", close);
        reg!("_read", read);
        reg!("_write", write);
        reg!("_pread", pread);
        reg!("_pwrite", pwrite);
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
        reg!("_readdir$INODE64", darwin_readdir);
        reg!("_readdir", darwin_readdir);
        reg!("_readdir_r$INODE64", darwin_readdir_r);
        reg!("_readdir_r", darwin_readdir_r);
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
        reg!("_mach_absolute_time", darwin_mach_absolute_time);
        reg!("_mach_timebase_info", darwin_mach_timebase_info);
        reg!("_mach_host_self", darwin_mach_host_self);
        reg!("_mach_thread_self", darwin_mach_thread_self);
        reg!("__NSGetExecutablePath", darwin_ns_get_executable_path);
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
        reg!("_poll", poll);
        reg!("_shutdown", shutdown);
        reg!("_listen", listen);
        reg!("_send", send);
        reg!("_recv", recv);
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
        reg!("_semaphore_create", darwin_semaphore_create);
        reg!("_semaphore_destroy", darwin_semaphore_destroy);
        reg!("_semaphore_signal", darwin_semaphore_signal);
        reg!("_semaphore_wait", darwin_semaphore_wait);
        reg!("_semaphore_timedwait", darwin_semaphore_timedwait);
        reg!("_pthread_threadid_np", darwin_pthread_threadid_np);
        reg!("_memset_s", darwin_memset_s);
        reg!("___swbuf", darwin_swbuf);
        reg!("_proc_name", darwin_proc_name);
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
        reg!("_getifaddrs", darwin_getifaddrs);
        reg!("_freeifaddrs", darwin_freeifaddrs);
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

        // Register ObjC, CoreFoundation, libdispatch, Bonjour mDNS, networking, CommonCrypto, C++ ABI, and GUI shims
        objc::register_symbols(&mut s);
        cf::register_symbols(&mut s);
        dispatch::register_symbols(&mut s);
        mdns::register_symbols(&mut s);
        net::register_symbols(&mut s);
        darwin_gui::register_symbols(&mut s);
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
        // Bridge Darwin libunwind exports (often imported under libSystem.B.dylib) to host libgcc_s.so.1
        if symbol.starts_with("__Unwind_") {
            if let Some(addr) = try_dlsym(self.host_libgcc_s, symbol) {
                return Some(addr);
            }
        }
        // Dynamic host library bridging for ABI-compatible libraries (zlib, libm, LLVM libc++)
        if let Some(hint) = dylib_hint {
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
            } else if hint.contains("libSystem") || hint.contains("libsystem_m") {
                if let Some(addr) = try_dlsym(self.host_libm, symbol) {
                    return Some(addr);
                }
            }
        } else {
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
}
