mod abi_io;
mod abi_pthread;
mod asl;
pub mod compression;
pub mod kqueue;
pub mod launchd;
pub mod libcxx_fs;
pub mod libcxx_sync;
pub mod libsystem_ext;
mod locale_jmp;
pub mod lzfse;
mod posix_spawn;
mod runtime_shims;
mod vfs_stat;
pub mod xpc_notify;

pub(crate) use abi_io::*;
pub(crate) use abi_pthread::*;
pub use abi_pthread::{darwin_pread, darwin_pwrite, darwin_read, darwin_write, init_thread_tsd};
pub(crate) use asl::*;
pub(crate) use locale_jmp::*;
pub(crate) use posix_spawn::*;
pub(crate) use runtime_shims::*;
pub use runtime_shims::set_darwin_argc_argv;
pub(crate) use vfs_stat::*;

pub(crate) use crate::{cf, mach};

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
use darwin_sys::linux::{
    NR_CLOCK_GETTIME, NR_FSTAT, NR_GETRANDOM, NR_LSTAT, NR_MMAP, NR_OPEN, NR_STAT,
    decode_linux_ret, raw_syscall2, raw_syscall3, raw_syscall6,
};
use darwin_sys::{SyscallResult, dispatch_darwin_syscall, sysctl, vfs};

thread_local! {
    pub(crate) static DARWIN_ERRNO: Cell<i32> = const { Cell::new(0) };
}

pub(crate) static EXECUTABLE_PATH: RwLock<String> = RwLock::new(String::new());
pub(crate) static MAIN_IMAGE_HEADER: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

#[unsafe(no_mangle)]
pub(crate) static DARWIN_STACK_CHK_GUARD: u64 = 0x000d_0a00_5a5a_cafe;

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
    pub(crate) fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    pub(crate) fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;

    pub(crate) static mut stdin: *mut c_void;
    pub(crate) static mut stdout: *mut c_void;
    pub(crate) static mut stderr: *mut c_void;
    pub(crate) static mut environ: *mut *mut c_char;

    pub(crate) fn __errno_location() -> *mut c_int;

    // Stdio
    pub(crate) fn printf(fmt: *const c_char, ...) -> c_int;
    pub(crate) fn fprintf(stream: *mut c_void, fmt: *const c_char, ...) -> c_int;
    pub(crate) fn sprintf(s: *mut c_char, fmt: *const c_char, ...) -> c_int;
    pub(crate) fn snprintf(s: *mut c_char, n: usize, fmt: *const c_char, ...) -> c_int;
    pub(crate) fn vprintf(fmt: *const c_char, ap: *mut c_void) -> c_int;
    pub(crate) fn vfprintf(stream: *mut c_void, fmt: *const c_char, ap: *mut c_void) -> c_int;
    pub(crate) fn vsprintf(s: *mut c_char, fmt: *const c_char, ap: *mut c_void) -> c_int;
    pub(crate) fn vsnprintf(s: *mut c_char, n: usize, fmt: *const c_char, ap: *mut c_void) -> c_int;
    pub(crate) fn __snprintf_chk(
        s: *mut c_char,
        maxlen: usize,
        flag: c_int,
        slen: usize,
        fmt: *const c_char,
        ...
    ) -> c_int;
    pub(crate) fn __sprintf_chk(
        s: *mut c_char,
        flag: c_int,
        slen: usize,
        fmt: *const c_char,
        ...
    ) -> c_int;
    pub(crate) fn __vsnprintf_chk(
        s: *mut c_char,
        maxlen: usize,
        flag: c_int,
        slen: usize,
        fmt: *const c_char,
        ap: *mut c_void,
    ) -> c_int;
    pub(crate) fn __vsprintf_chk(
        s: *mut c_char,
        flag: c_int,
        slen: usize,
        fmt: *const c_char,
        ap: *mut c_void,
    ) -> c_int;
    pub(crate) fn puts(s: *const c_char) -> c_int;
    pub(crate) fn fputs(s: *const c_char, stream: *mut c_void) -> c_int;
    pub(crate) fn putchar(c: c_int) -> c_int;
    pub(crate) fn fputc(c: c_int, stream: *mut c_void) -> c_int;
    pub(crate) fn getchar() -> c_int;
    pub(crate) fn fgetc(stream: *mut c_void) -> c_int;
    pub(crate) fn fgets(s: *mut c_char, n: c_int, stream: *mut c_void) -> *mut c_char;
    pub(crate) fn getline(lineptr: *mut *mut c_char, n: *mut usize, stream: *mut c_void) -> isize;
    pub(crate) fn fopen(path: *const c_char, mode: *const c_char) -> *mut c_void;
    pub(crate) fn fdopen(fd: c_int, mode: *const c_char) -> *mut c_void;
    pub(crate) fn fclose(stream: *mut c_void) -> c_int;
    pub(crate) fn fread(ptr: *mut c_void, size: usize, nmemb: usize, stream: *mut c_void) -> usize;
    pub(crate) fn fwrite(ptr: *const c_void, size: usize, nmemb: usize, stream: *mut c_void) -> usize;
    pub(crate) fn fflush(stream: *mut c_void) -> c_int;
    pub(crate) fn fseek(stream: *mut c_void, offset: c_long, whence: c_int) -> c_int;
    pub(crate) fn ftell(stream: *mut c_void) -> c_long;
    pub(crate) fn rewind(stream: *mut c_void);
    pub(crate) fn feof(stream: *mut c_void) -> c_int;
    pub(crate) fn ferror(stream: *mut c_void) -> c_int;
    pub(crate) fn clearerr(stream: *mut c_void);
    pub(crate) fn fileno(stream: *mut c_void) -> c_int;
    pub(crate) fn setvbuf(stream: *mut c_void, buf: *mut c_char, mode: c_int, size: usize) -> c_int;
    pub(crate) fn perror(s: *const c_char);

    // Allocators
    pub(crate) fn malloc(size: usize) -> *mut c_void;
    pub(crate) fn calloc(nmemb: usize, size: usize) -> *mut c_void;
    pub(crate) fn realloc(ptr: *mut c_void, size: usize) -> *mut c_void;
    pub(crate) fn free(ptr: *mut c_void);
    pub(crate) fn posix_memalign(memptr: *mut *mut c_void, alignment: usize, size: usize) -> c_int;
    pub(crate) fn aligned_alloc(alignment: usize, size: usize) -> *mut c_void;
    pub(crate) fn malloc_usable_size(ptr: *mut c_void) -> usize;

    // Memory & strings
    pub(crate) fn memcpy(dst: *mut c_void, src: *const c_void, n: usize) -> *mut c_void;
    pub(crate) fn memmove(dst: *mut c_void, src: *const c_void, n: usize) -> *mut c_void;
    pub(crate) fn memset(s: *mut c_void, c: c_int, n: usize) -> *mut c_void;
    pub(crate) fn memcmp(s1: *const c_void, s2: *const c_void, n: usize) -> c_int;
    pub(crate) fn memchr(s: *const c_void, c: c_int, n: usize) -> *mut c_void;
    pub(crate) fn __memcpy_chk(dst: *mut c_void, src: *const c_void, n: usize, dstlen: usize) -> *mut c_void;
    pub(crate) fn __memmove_chk(dst: *mut c_void, src: *const c_void, n: usize, dstlen: usize)
    -> *mut c_void;
    pub(crate) fn __memset_chk(s: *mut c_void, c: c_int, n: usize, dstlen: usize) -> *mut c_void;
    pub(crate) fn __strcpy_chk(dst: *mut c_char, src: *const c_char, dstlen: usize) -> *mut c_char;
    pub(crate) fn __strncpy_chk(
        dst: *mut c_char,
        src: *const c_char,
        n: usize,
        dstlen: usize,
    ) -> *mut c_char;
    pub(crate) fn __strcat_chk(dst: *mut c_char, src: *const c_char, dstlen: usize) -> *mut c_char;

    pub(crate) fn strlen(s: *const c_char) -> usize;
    pub(crate) fn strnlen(s: *const c_char, maxlen: usize) -> usize;
    pub(crate) fn strcmp(s1: *const c_char, s2: *const c_char) -> c_int;
    pub(crate) fn strncmp(s1: *const c_char, s2: *const c_char, n: usize) -> c_int;
    pub(crate) fn strcasecmp(s1: *const c_char, s2: *const c_char) -> c_int;
    pub(crate) fn strncasecmp(s1: *const c_char, s2: *const c_char, n: usize) -> c_int;
    pub(crate) fn strcpy(dst: *mut c_char, src: *const c_char) -> *mut c_char;
    pub(crate) fn strncpy(dst: *mut c_char, src: *const c_char, n: usize) -> *mut c_char;
    pub(crate) fn strcat(dst: *mut c_char, src: *const c_char) -> *mut c_char;
    pub(crate) fn strncat(dst: *mut c_char, src: *const c_char, n: usize) -> *mut c_char;
    pub(crate) fn strchr(s: *const c_char, c: c_int) -> *mut c_char;
    pub(crate) fn strrchr(s: *const c_char, c: c_int) -> *mut c_char;
    pub(crate) fn strstr(haystack: *const c_char, needle: *const c_char) -> *mut c_char;
    pub(crate) fn strdup(s: *const c_char) -> *mut c_char;
    pub(crate) fn strndup(s: *const c_char, n: usize) -> *mut c_char;
    pub(crate) fn strtok(s: *mut c_char, delim: *const c_char) -> *mut c_char;
    pub(crate) fn strtok_r(s: *mut c_char, delim: *const c_char, saveptr: *mut *mut c_char) -> *mut c_char;
    pub(crate) fn strerror(errnum: c_int) -> *mut c_char;

    // Stdlib / conversions
    pub(crate) fn atoi(s: *const c_char) -> c_int;
    pub(crate) fn atol(s: *const c_char) -> c_long;
    pub(crate) fn atoll(s: *const c_char) -> i64;
    pub(crate) fn atof(s: *const c_char) -> f64;
    pub(crate) fn strtol(s: *const c_char, end: *mut *mut c_char, base: c_int) -> c_long;
    pub(crate) fn strtoll(s: *const c_char, end: *mut *mut c_char, base: c_int) -> i64;
    pub(crate) fn strtoul(s: *const c_char, end: *mut *mut c_char, base: c_int) -> c_ulong;
    pub(crate) fn strtoull(s: *const c_char, end: *mut *mut c_char, base: c_int) -> u64;
    pub(crate) fn strtod(s: *const c_char, end: *mut *mut c_char) -> f64;
    pub(crate) fn strtof(s: *const c_char, end: *mut *mut c_char) -> f32;
    pub(crate) fn qsort(
        base: *mut c_void,
        nmemb: usize,
        size: usize,
        compar: extern "C" fn(*const c_void, *const c_void) -> c_int,
    );
    pub(crate) fn bsearch(
        key: *const c_void,
        base: *const c_void,
        nmemb: usize,
        size: usize,
        compar: extern "C" fn(*const c_void, *const c_void) -> c_int,
    ) -> *mut c_void;
    pub(crate) fn abs(j: c_int) -> c_int;
    pub(crate) fn labs(j: c_long) -> c_long;
    pub(crate) fn rand() -> c_int;
    pub(crate) fn srand(seed: c_uint);
    pub(crate) fn srandom(seed: c_uint);

    // Process / env / POSIX
    pub(crate) fn exit(status: c_int) -> !;
    pub(crate) fn _exit(status: c_int) -> !;
    pub(crate) fn abort() -> !;
    pub(crate) fn atexit(func: extern "C" fn()) -> c_int;
    pub(crate) fn signal(signum: c_int, handler: usize) -> usize;
    pub(crate) fn sigaltstack(ss: *const LinuxStackT, oss: *mut LinuxStackT) -> c_int;
    pub(crate) fn getenv(name: *const c_char) -> *mut c_char;
    pub(crate) fn setenv(name: *const c_char, value: *const c_char, overwrite: c_int) -> c_int;
    pub(crate) fn unsetenv(name: *const c_char) -> c_int;
    pub(crate) fn getcwd(buf: *mut c_char, size: usize) -> *mut c_char;
    pub(crate) fn chdir(path: *const c_char) -> c_int;
    pub(crate) fn getpid() -> c_int;
    pub(crate) fn getppid() -> c_int;
    pub(crate) fn getuid() -> c_uint;
    pub(crate) fn geteuid() -> c_uint;
    pub(crate) fn getgid() -> c_uint;
    pub(crate) fn getegid() -> c_uint;
    pub(crate) fn isatty(fd: c_int) -> c_int;
    pub(crate) fn fork() -> c_int;
    pub(crate) fn execve(
        path: *const c_char,
        argv: *const *const c_char,
        envp: *const *const c_char,
    ) -> c_int;
    pub(crate) fn execvp(file: *const c_char, argv: *const *const c_char) -> c_int;
    pub(crate) fn setpgid(pid: c_int, pgid: c_int) -> c_int;
    pub(crate) fn waitpid(pid: c_int, status: *mut c_int, options: c_int) -> c_int;
    pub(crate) fn kill(pid: c_int, sig: c_int) -> c_int;
    pub(crate) fn open(path: *const c_char, oflag: c_int, ...) -> c_int;
    pub(crate) fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
    pub(crate) fn close(fd: c_int) -> c_int;
    pub(crate) fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;
    pub(crate) fn write(fd: c_int, buf: *const c_void, count: usize) -> isize;
    pub(crate) fn pread(fd: c_int, buf: *mut c_void, count: usize, offset: i64) -> isize;
    pub(crate) fn pwrite(fd: c_int, buf: *const c_void, count: usize, offset: i64) -> isize;
    pub(crate) fn lseek(fd: c_int, offset: i64, whence: c_int) -> i64;
    pub(crate) fn unlink(path: *const c_char) -> c_int;
    pub(crate) fn rename(old: *const c_char, new: *const c_char) -> c_int;
    pub(crate) fn mkdir(path: *const c_char, mode: c_uint) -> c_int;
    pub(crate) fn rmdir(path: *const c_char) -> c_int;
    pub(crate) fn access(path: *const c_char, mode: c_int) -> c_int;
    pub(crate) fn chmod(path: *const c_char, mode: c_uint) -> c_int;
    pub(crate) fn readlink(path: *const c_char, buf: *mut c_char, bufsiz: usize) -> isize;
    pub(crate) fn symlink(target: *const c_char, linkpath: *const c_char) -> c_int;
    pub(crate) fn link(oldpath: *const c_char, newpath: *const c_char) -> c_int;
    pub(crate) fn dup(oldfd: c_int) -> c_int;
    pub(crate) fn dup2(oldfd: c_int, newfd: c_int) -> c_int;
    pub(crate) fn pipe(fds: *mut c_int) -> c_int;
    pub(crate) fn fsync(fd: c_int) -> c_int;
    pub(crate) fn truncate(path: *const c_char, length: i64) -> c_int;
    pub(crate) fn ftruncate(fd: c_int, length: i64) -> c_int;
    pub(crate) fn munmap(addr: *mut c_void, length: usize) -> c_int;
    pub(crate) fn mprotect(addr: *mut c_void, len: usize, prot: c_int) -> c_int;
    pub(crate) fn opendir(name: *const c_char) -> *mut c_void;
    pub(crate) fn fdopendir(fd: c_int) -> *mut c_void;
    pub(crate) fn readdir(dirp: *mut c_void) -> *mut LinuxDirent;
    pub(crate) fn rewinddir(dirp: *mut c_void);
    pub(crate) fn closedir(dirp: *mut c_void) -> c_int;
    pub(crate) fn setlocale(category: c_int, locale: *const c_char) -> *mut c_char;
    pub(crate) fn sem_open(name: *const c_char, oflag: c_int, ...) -> *mut c_void;
    pub(crate) fn sem_close(sem: *mut c_void) -> c_int;
    pub(crate) fn sem_unlink(name: *const c_char) -> c_int;
    pub(crate) fn sem_wait(sem: *mut c_void) -> c_int;
    pub(crate) fn sem_trywait(sem: *mut c_void) -> c_int;
    pub(crate) fn sem_post(sem: *mut c_void) -> c_int;
    pub(crate) fn shm_open(name: *const c_char, oflag: c_int, mode: c_uint) -> c_int;
    pub(crate) fn shm_unlink(name: *const c_char) -> c_int;

    // Time
    pub(crate) fn time(tloc: *mut i64) -> i64;
    pub(crate) fn usleep(usec: c_uint) -> c_int;
    pub(crate) fn sleep(sec: c_uint) -> c_uint;
    pub(crate) fn nanosleep(req: *const Timespec, rem: *mut Timespec) -> c_int;

    // Pthreads
    pub(crate) fn pthread_self() -> c_ulong;
    pub(crate) fn pthread_create(
        thread: *mut c_ulong,
        attr: *const c_void,
        start_routine: extern "C" fn(*mut c_void) -> *mut c_void,
        arg: *mut c_void,
    ) -> c_int;
    pub(crate) fn pthread_join(thread: c_ulong, retval: *mut *mut c_void) -> c_int;
    pub(crate) fn pthread_detach(thread: c_ulong) -> c_int;
    pub(crate) fn pthread_mutex_init(mutex: *mut c_void, attr: *const c_void) -> c_int;
    pub(crate) fn pthread_mutex_lock(mutex: *mut c_void) -> c_int;
    pub(crate) fn pthread_mutex_trylock(mutex: *mut c_void) -> c_int;
    pub(crate) fn pthread_mutex_unlock(mutex: *mut c_void) -> c_int;
    pub(crate) fn pthread_mutex_destroy(mutex: *mut c_void) -> c_int;
    pub(crate) fn pthread_mutexattr_init(attr: *mut c_void) -> c_int;
    pub(crate) fn pthread_mutexattr_destroy(attr: *mut c_void) -> c_int;
    pub(crate) fn pthread_mutexattr_settype(attr: *mut c_void, kind: c_int) -> c_int;
    pub(crate) fn pthread_cond_init(cond: *mut c_void, attr: *const c_void) -> c_int;
    pub(crate) fn pthread_cond_destroy(cond: *mut c_void) -> c_int;
    pub(crate) fn pthread_cond_wait(cond: *mut c_void, mutex: *mut c_void) -> c_int;
    pub(crate) fn pthread_cond_timedwait(
        cond: *mut c_void,
        mutex: *mut c_void,
        abstime: *const Timespec,
    ) -> c_int;
    pub(crate) fn pthread_cond_signal(cond: *mut c_void) -> c_int;
    pub(crate) fn pthread_cond_broadcast(cond: *mut c_void) -> c_int;
    pub(crate) fn pthread_condattr_init(attr: *mut c_void) -> c_int;
    pub(crate) fn pthread_condattr_destroy(attr: *mut c_void) -> c_int;
    pub(crate) fn pthread_rwlock_init(rwlock: *mut c_void, attr: *const c_void) -> c_int;
    pub(crate) fn pthread_rwlock_destroy(rwlock: *mut c_void) -> c_int;
    pub(crate) fn pthread_rwlock_rdlock(rwlock: *mut c_void) -> c_int;
    pub(crate) fn pthread_rwlock_tryrdlock(rwlock: *mut c_void) -> c_int;
    pub(crate) fn pthread_rwlock_wrlock(rwlock: *mut c_void) -> c_int;
    pub(crate) fn pthread_rwlock_trywrlock(rwlock: *mut c_void) -> c_int;
    pub(crate) fn pthread_rwlock_unlock(rwlock: *mut c_void) -> c_int;
    pub(crate) fn pthread_equal(t1: c_ulong, t2: c_ulong) -> c_int;
    pub(crate) fn pthread_key_create(key: *mut c_uint, destructor: *const c_void) -> c_int;
    pub(crate) fn pthread_setspecific(key: c_uint, value: *const c_void) -> c_int;
    pub(crate) fn pthread_getattr_np(thread: c_ulong, attr: *mut c_void) -> c_int;
    pub(crate) fn pthread_attr_getstack(
        attr: *const c_void,
        stackaddr: *mut *mut c_void,
        stacksize: *mut usize,
    ) -> c_int;
    pub(crate) fn pthread_attr_destroy(attr: *mut c_void) -> c_int;
    pub(crate) fn pthread_getname_np(thread: c_ulong, name: *mut c_char, len: usize) -> c_int;
    pub(crate) fn sched_yield() -> c_int;
    pub(crate) fn gethostname(name: *mut c_char, len: usize) -> c_int;
    pub(crate) fn realpath(path: *const c_char, resolved: *mut c_char) -> *mut c_char;
    pub(crate) fn mkstemp(template: *mut c_char) -> c_int;
    pub(crate) fn gmtime_r(timep: *const i64, result: *mut c_void) -> *mut c_void;
    pub(crate) fn localtime_r(timep: *const i64, result: *mut c_void) -> *mut c_void;
    pub(crate) fn mktime(tm: *mut c_void) -> i64;
    pub(crate) fn strftime(s: *mut c_char, max: usize, fmt: *const c_char, tm: *const c_void) -> usize;
    pub(crate) fn wcsftime(s: *mut c_int, max: usize, fmt: *const c_int, tm: *const c_void) -> usize;
    pub(crate) fn vswprintf(s: *mut c_int, n: usize, fmt: *const c_int, ap: *mut c_void) -> c_int;
    pub(crate) fn asprintf(strp: *mut *mut c_char, fmt: *const c_char, ...) -> c_int;
    pub(crate) fn vasprintf(strp: *mut *mut c_char, fmt: *const c_char, ap: *mut c_void) -> c_int;
    pub(crate) fn dprintf(fd: c_int, fmt: *const c_char, ...) -> c_int;
    pub(crate) fn mbrtowc(pwc: *mut c_int, s: *const c_char, n: usize, ps: *mut c_void) -> usize;
    pub(crate) fn iswprint(wc: c_uint) -> c_int;
    pub(crate) fn isascii(c: c_int) -> c_int;
    pub(crate) fn memmem(haystack: *const c_void, hlen: usize, needle: *const c_void, nlen: usize) -> *mut c_void;
    pub(crate) fn strcasestr(haystack: *const c_char, needle: *const c_char) -> *mut c_char;
    pub(crate) fn asctime_r(tm: *const c_void, buf: *mut c_char) -> *mut c_char;
    pub(crate) fn ctime_r(timep: *const i64, buf: *mut c_char) -> *mut c_char;
    pub(crate) fn random() -> c_long;
    pub(crate) fn umask(mask: c_uint) -> c_uint;
    pub(crate) fn putenv(string: *mut c_char) -> c_int;
    pub(crate) fn shmdt(shmaddr: *const c_void) -> c_int;
    pub(crate) fn utimes(filename: *const c_char, times: *const c_void) -> c_int;
    pub(crate) fn futimes(fd: c_int, tv: *const c_void) -> c_int;
    pub(crate) fn fchown(fd: c_int, owner: c_uint, group: c_uint) -> c_int;
    pub(crate) fn __xpg_strerror_r(errnum: c_int, buf: *mut c_char, buflen: usize) -> c_int;
    pub(crate) fn syscall(num: c_long, ...) -> c_long;
    pub(crate) fn strcspn(s: *const c_char, reject: *const c_char) -> usize;
    pub(crate) fn strspn(s: *const c_char, accept: *const c_char) -> usize;
    pub(crate) fn strpbrk(s: *const c_char, accept: *const c_char) -> *mut c_char;
    pub(crate) fn wcslen(s: *const c_int) -> usize;
    pub(crate) fn wcscmp(s1: *const c_int, s2: *const c_int) -> c_int;
    pub(crate) fn wcsncmp(s1: *const c_int, s2: *const c_int, n: usize) -> c_int;
    pub(crate) fn wcscpy(dst: *mut c_int, src: *const c_int) -> *mut c_int;
    pub(crate) fn wcsncpy(dst: *mut c_int, src: *const c_int, n: usize) -> *mut c_int;
    pub(crate) fn wcschr(s: *const c_int, c: c_int) -> *const c_int;
    pub(crate) fn wcsrchr(s: *const c_int, c: c_int) -> *const c_int;
    pub(crate) fn wcscat(dst: *mut c_int, src: *const c_int) -> *mut c_int;
    pub(crate) fn wcsncat(dst: *mut c_int, src: *const c_int, n: usize) -> *mut c_int;
    pub(crate) fn wcsstr(haystack: *const c_int, needle: *const c_int) -> *const c_int;
    pub(crate) fn wcscspn(s: *const c_int, reject: *const c_int) -> usize;
    pub(crate) fn wcsspn(s: *const c_int, accept: *const c_int) -> usize;
    pub(crate) fn wcspbrk(s: *const c_int, accept: *const c_int) -> *const c_int;
    pub(crate) fn wcsdup(s: *const c_int) -> *mut c_int;
    pub(crate) fn wmemchr(s: *const c_int, c: c_int, n: usize) -> *const c_int;
    pub(crate) fn wmemcmp(s1: *const c_int, s2: *const c_int, n: usize) -> c_int;
    pub(crate) fn wmemcpy(dst: *mut c_int, src: *const c_int, n: usize) -> *mut c_int;
    pub(crate) fn wmemmove(dst: *mut c_int, src: *const c_int, n: usize) -> *mut c_int;
    pub(crate) fn wmemset(s: *mut c_int, c: c_int, n: usize) -> *mut c_int;

    // Stdio / scanf / file locking / seeking
    pub(crate) fn sscanf(s: *const c_char, fmt: *const c_char, ...) -> c_int;
    pub(crate) fn vsscanf(s: *const c_char, fmt: *const c_char, ap: *mut c_void) -> c_int;
    pub(crate) fn fseeko(stream: *mut c_void, offset: i64, whence: c_int) -> c_int;
    pub(crate) fn ftello(stream: *mut c_void) -> i64;
    pub(crate) fn flockfile(stream: *mut c_void);
    pub(crate) fn funlockfile(stream: *mut c_void);
    pub(crate) fn ftrylockfile(stream: *mut c_void) -> c_int;
    pub(crate) fn setbuf(stream: *mut c_void, buf: *mut c_char);
    pub(crate) fn setlinebuf(stream: *mut c_void);

    // Time / timezone
    pub(crate) fn gmtime(timep: *const i64) -> *mut c_void;
    pub(crate) fn localtime(timep: *const i64) -> *mut c_void;
    pub(crate) fn asctime(tm: *const c_void) -> *mut c_char;
    pub(crate) fn ctime(timep: *const i64) -> *mut c_char;
    pub(crate) fn difftime(t1: i64, t0: i64) -> f64;
    pub(crate) fn timegm(tm: *mut c_void) -> i64;
    pub(crate) fn tzset();
    pub(crate) static mut tzname: [*mut c_char; 2];
    pub(crate) static mut timezone: c_long;
    pub(crate) static mut daylight: c_int;

    // Misc POSIX / pthreads / memory / backtrace
    pub(crate) fn fchdir(fd: c_int) -> c_int;
    pub(crate) fn fchmod(fd: c_int, mode: c_uint) -> c_int;
    pub(crate) fn flock(fd: c_int, op: c_int) -> c_int;
    pub(crate) fn futimens(fd: c_int, times: *const Timespec) -> c_int;
    pub(crate) fn madvise(addr: *mut c_void, len: usize, advice: c_int) -> c_int;
    pub(crate) fn posix_madvise(addr: *mut c_void, len: usize, advice: c_int) -> c_int;
    pub(crate) fn mlock(addr: *const c_void, len: usize) -> c_int;
    pub(crate) fn munlock(addr: *const c_void, len: usize) -> c_int;
    pub(crate) fn setsid() -> c_int;
    pub(crate) fn raise(sig: c_int) -> c_int;
    pub(crate) fn localeconv() -> *mut c_void;
    pub(crate) fn backtrace(buffer: *mut *mut c_void, size: c_int) -> c_int;
    pub(crate) fn backtrace_symbols(buffer: *const *mut c_void, size: c_int) -> *mut *mut c_char;
    pub(crate) fn pthread_exit(retval: *mut c_void) -> !;
    pub(crate) fn pthread_cancel(thread: c_ulong) -> c_int;
    pub(crate) fn pthread_setcancelstate(state: c_int, oldstate: *mut c_int) -> c_int;
    pub(crate) fn pthread_testcancel();
    pub(crate) fn sched_get_priority_max(policy: c_int) -> c_int;
    pub(crate) fn sched_get_priority_min(policy: c_int) -> c_int;

    // Ctype
    pub(crate) fn isalpha(c: c_int) -> c_int;
    pub(crate) fn isdigit(c: c_int) -> c_int;
    pub(crate) fn isalnum(c: c_int) -> c_int;
    pub(crate) fn isspace(c: c_int) -> c_int;
    pub(crate) fn isupper(c: c_int) -> c_int;
    pub(crate) fn islower(c: c_int) -> c_int;
    pub(crate) fn isprint(c: c_int) -> c_int;
    pub(crate) fn isxdigit(c: c_int) -> c_int;
    pub(crate) fn toupper(c: c_int) -> c_int;
    pub(crate) fn tolower(c: c_int) -> c_int;

    // Math
    pub(crate) fn sin(x: f64) -> f64;
    pub(crate) fn cos(x: f64) -> f64;
    pub(crate) fn tan(x: f64) -> f64;
    pub(crate) fn asin(x: f64) -> f64;
    pub(crate) fn acos(x: f64) -> f64;
    pub(crate) fn atan(x: f64) -> f64;
    pub(crate) fn atan2(y: f64, x: f64) -> f64;
    pub(crate) fn sqrt(x: f64) -> f64;
    pub(crate) fn pow(x: f64, y: f64) -> f64;
    pub(crate) fn exp(x: f64) -> f64;
    pub(crate) fn log(x: f64) -> f64;
    pub(crate) fn log10(x: f64) -> f64;
    pub(crate) fn floor(x: f64) -> f64;
    pub(crate) fn ceil(x: f64) -> f64;
    pub(crate) fn round(x: f64) -> f64;
    pub(crate) fn fabs(x: f64) -> f64;
    pub(crate) fn fmod(x: f64, y: f64) -> f64;
    pub(crate) fn sinf(x: f32) -> f32;
    pub(crate) fn cosf(x: f32) -> f32;
    pub(crate) fn ilogb(x: f64) -> c_int;
    pub(crate) fn ilogbf(x: f32) -> c_int;

    // Filesystem / user / limits helpers for Darwin ABI translation
    pub(crate) fn statvfs(path: *const c_char, buf: *mut LinuxStatvfs) -> c_int;
    pub(crate) fn fstatvfs(fd: c_int, buf: *mut LinuxStatvfs) -> c_int;
    pub(crate) fn getrlimit(resource: c_int, rlim: *mut LinuxRlimit) -> c_int;
    pub(crate) fn chown(path: *const c_char, owner: c_uint, group: c_uint) -> c_int;
    pub(crate) fn utime(filename: *const c_char, times: *const c_void) -> c_int;
    pub(crate) fn ftok(pathname: *const c_char, proj_id: c_int) -> c_long;
    pub(crate) fn pathconf(path: *const c_char, name: c_int) -> c_long;
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct LinuxStatvfs {
    pub(crate) f_bsize: c_ulong,
    pub(crate) f_frsize: c_ulong,
    pub(crate) f_blocks: u64,
    pub(crate) f_bfree: u64,
    pub(crate) f_bavail: u64,
    pub(crate) f_files: u64,
    pub(crate) f_ffree: u64,
    pub(crate) f_favail: u64,
    pub(crate) f_fsid: c_ulong,
    pub(crate) f_flag: c_ulong,
    pub(crate) f_namemax: c_ulong,
    pub(crate) __f_spare: [c_int; 6],
}

#[repr(C)]
#[derive(Default)]
pub(crate) struct LinuxRlimit {
    pub(crate) rlim_cur: u64,
    pub(crate) rlim_max: u64,
}
