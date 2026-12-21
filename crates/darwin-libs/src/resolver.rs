use std::collections::HashMap;
use std::ffi::{CStr, CString, c_int, c_void};

use darwin_dyld::SymbolResolver;

use crate::sys::*;
use crate::{
    appkit_ext, audio, cf, cf_ext, cg_ext, dispatch, foundation_ext, framework_keys,
    frameworks_tier1_ext, frameworks_tier2_ext, host_bridges, kqueue, launchd, libcxx_fs,
    libcxx_sync, libsystem_ext, mach, mdns, media, net, objc, objc_extra, objc_runtime_ext, swift,
    vdsp,
};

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

pub(crate) fn try_dlopen_flags(name: &CStr, flags: c_int) -> usize {
    let h = unsafe { dlopen(name.as_ptr(), flags) };
    h as usize
}

pub(crate) fn try_dlopen(name: &CStr) -> usize {
    const RTLD_LAZY: c_int = 1;
    try_dlopen_flags(name, RTLD_LAZY)
}

/// Search bundled runner/workspace `lib64` directories first, then fall back to system library name.
pub(crate) fn try_dlopen_bundled_or_system(filename: &str, global: bool) -> usize {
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

pub(crate) fn try_dlsym(handle: usize, macho_symbol: &str) -> Option<usize> {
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
        reg!("_fseeko", fseeko);
        reg!("_ftell", ftell);
        reg!("_ftello", ftello);
        reg!("_flockfile", flockfile);
        reg!("_funlockfile", funlockfile);
        reg!("_ftrylockfile", ftrylockfile);
        reg!("_sscanf", sscanf);
        reg!("_vsscanf", vsscanf);
        reg!("_rewind", rewind);
        reg!("_feof", feof);
        reg!("_ferror", ferror);
        reg!("_clearerr", clearerr);
        reg!("_fileno", fileno);
        reg!("_setbuf", setbuf);
        reg!("_setlinebuf", setlinebuf);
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
        reg!("_raise", darwin_raise);
        reg!("_sigaction", darwin_sigaction);
        reg!("_pthread_kill", darwin_pthread_kill);
        reg!("_sigprocmask", darwin_sigprocmask);
        reg!("_pthread_sigmask", darwin_sigprocmask);
        reg!("_sigaltstack", darwin_sigaltstack);
        reg!("_getenv", darwin_getenv);
        reg!("_setenv", setenv);
        reg!("_unsetenv", unsetenv);
        reg!("_getcwd", getcwd);
        reg!("_chdir", darwin_chdir);
        reg!("_fchdir", fchdir);
        reg!("_setsid", setsid);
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
        reg!("_fchmod", fchmod);
        reg!("_flock", flock);
        reg!("_futimens", darwin_futimens);
        reg!("_readlink", darwin_readlink);
        reg!("_symlink", darwin_symlink);
        reg!("_link", darwin_link);
        reg!("_realpath", darwin_realpath);
        reg!("_realpath$DARWIN_EXTSN", darwin_realpath);
        reg!("_dup", darwin_dup);
        reg!("_dup2", darwin_dup2);
        reg!("_pipe", pipe);
        reg!("_fsync", fsync);
        reg!("_truncate", darwin_truncate);
        reg!("_ftruncate", ftruncate);
        reg!("_fcntl", darwin_fcntl);
        reg!("_ioctl", darwin_ioctl);
        reg!("_mmap", darwin_mmap);
        reg!("_munmap", munmap);
        reg!("_mprotect", mprotect);
        reg!("_madvise", darwin_madvise);
        reg!("_posix_madvise", darwin_posix_madvise);
        reg!("_mlock", mlock);
        reg!("_munlock", munlock);
        reg!("_backtrace", backtrace);
        reg!("_backtrace_symbols", backtrace_symbols);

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
        reg!("_pthread_exit", pthread_exit);
        reg!("_pthread_cancel", pthread_cancel);
        reg!("_pthread_setcancelstate", darwin_pthread_setcancelstate);
        reg!("_pthread_testcancel", pthread_testcancel);
        reg!("_sched_get_priority_max", sched_get_priority_max);
        reg!("_sched_get_priority_min", sched_get_priority_min);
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
        reg!("_gmtime", gmtime);
        reg!("_gmtime_r", gmtime_r);
        reg!("_localtime", localtime);
        reg!("_localtime_r", localtime_r);
        reg!("_asctime", asctime);
        reg!("_ctime", ctime);
        reg!("_difftime", difftime);
        reg!("_timegm", timegm);
        reg!("_tzset", tzset);
        reg!("_tzname", &raw mut tzname);
        reg!("_timezone", &raw mut timezone);
        reg!("_daylight", &raw mut daylight);
        reg!("_localeconv", darwin_localeconv);
        reg!("_mktime", mktime);
        reg!("_strftime", strftime);
        reg!("_strftime_l", darwin_strftime_l);
        reg!("_wcsftime", wcsftime);
        reg!("_wcsftime_l", darwin_wcsftime_l);
        reg!("_vswprintf", vswprintf);
        reg!("_asprintf", asprintf);
        reg!("_vasprintf", vasprintf);
        reg!("_dprintf", dprintf);
        reg!("_getline", getline);
        reg!("_mbrtowc", mbrtowc);
        reg!("_iswprint", iswprint);
        reg!("_isascii", isascii);
        reg!("_memmem", memmem);
        reg!("_strcasestr", strcasestr);
        reg!("_asctime_r", asctime_r);
        reg!("_ctime_r", ctime_r);
        reg!("_random", random);
        reg!("_umask", umask);
        reg!("_putenv", putenv);
        reg!("_shmdt", shmdt);
        reg!("_utimes", darwin_utimes);
        reg!("_futimes", futimes);
        reg!("_fchown", fchown);
        reg!("_strerror_r", darwin_strerror_r);
        reg!("_ilogb", ilogb);
        reg!("_ilogbf", ilogbf);
        reg!("_strcspn", strcspn);
        reg!("_strspn", strspn);
        reg!("_strpbrk", strpbrk);
        reg!("_wcslen", wcslen);
        reg!("_wcscmp", wcscmp);
        reg!("_wcsncmp", wcsncmp);
        reg!("_wcscpy", wcscpy);
        reg!("_wcsncpy", wcsncpy);
        reg!("_wcschr", wcschr);
        reg!("_wcsrchr", wcsrchr);
        reg!("_wcscat", wcscat);
        reg!("_wcsncat", wcsncat);
        reg!("_wcsstr", wcsstr);
        reg!("_wcscspn", wcscspn);
        reg!("_wcsspn", wcsspn);
        reg!("_wcspbrk", wcspbrk);
        reg!("_wcsdup", wcsdup);
        reg!("_wmemchr", wmemchr);
        reg!("_wmemcmp", wmemcmp);
        reg!("_wmemcpy", wmemcpy);
        reg!("_wmemmove", wmemmove);
        reg!("_wmemset", wmemset);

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
        reg!("_execve", darwin_execve);
        reg!("_execv", darwin_execv);
        reg!("_execvp", darwin_execvp);
        reg!("_execvP", darwin_execv_p);
        reg!("_waitpid", darwin_waitpid);
        reg!("_waitpid$NOCANCEL", darwin_waitpid);
        reg!("_wait", darwin_wait);
        reg!("_wait$NOCANCEL", darwin_wait);
        reg!("_kill", darwin_kill);
        reg!("_fork", fork);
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
        reg!("_getpwnam", darwin_getpwnam);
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
        launchd::register_symbols(&mut s);
        vdsp::register_symbols(&mut s);
        media::register_symbols(&mut s);
        audio::register_symbols(&mut s);
        swift::register_symbols(&mut s);
        dispatch::register_symbols(&mut s);
        mdns::register_symbols(&mut s);
        host_bridges::register_symbols(&mut s);
        crate::sys::compression::register_symbols(&mut s);
        crate::sys::xpc_notify::register_symbols(&mut s);
        net::register_symbols(&mut s);
        libcxx_sync::register_symbols(&mut s);
        darwin_gui::register_symbols(&mut s);
        // Register only explicit hand-written ABI shims at startup; bulk ~65K SDK
        // stub manifests resolve lazily on demand via `stubs::resolve_lazy_sdk_symbol`.
        foundation_ext::register_explicit_shims(&mut s);
        appkit_ext::register_explicit_shims(&mut s);
        cf_ext::register_explicit_shims(&mut s);
        cg_ext::register_explicit_shims(&mut s);
        frameworks_tier1_ext::register_explicit_shims(&mut s);
        frameworks_tier2_ext::register_explicit_shims(&mut s);
        crate::frameworks::net_sec_real::register_symbols(&mut s);
        libsystem_ext::register_explicit_shims(&mut s);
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
        darwin_sys::set_fd_lifecycle_hooks(kqueue::on_fd_duped, kqueue::on_fd_closed);
        darwin_gui::iokit::set_guest_thread_init_hook(|| {
            crate::init_thread_tsd();
        });
        darwin_gui::iokit::set_iokit_cf_bridge(darwin_gui::iokit::IoKitCfBridge {
            create_matching_dict: |name| {
                let dict = cf::cf_dictionary_create_mutable(
                    core::ptr::null(),
                    1,
                    core::ptr::null(),
                    core::ptr::null(),
                );
                if !dict.is_null() {
                    let k = cf::create_cf_string_from_str("IOProviderClass");
                    let v = cf::create_cf_string_from_str(name);
                    if !k.is_null() && !v.is_null() {
                        cf::cf_dictionary_set_value(dict, k, v);
                    }
                }
                dict
            },
            create_entry_id_dict: |entry_id| {
                let dict = cf::cf_dictionary_create_mutable(
                    core::ptr::null(),
                    1,
                    core::ptr::null(),
                    core::ptr::null(),
                );
                if !dict.is_null() {
                    let k = cf::create_cf_string_from_str("IORegistryEntryID");
                    let id_i64 = entry_id as i64;
                    let v = cf::cf_number_create(
                        core::ptr::null(),
                        4,
                        (&raw const id_i64) as *const c_void,
                    );
                    if !k.is_null() && !v.is_null() {
                        cf::cf_dictionary_set_value(dict, k, v);
                    }
                }
                dict
            },
        });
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
        libcxx_sync::init_host_libcxx_locale(host_libcxx);
        libcxx_fs::init_host_libcxx_fs(host_libcxx);
        libcxx_fs::register_symbols(&mut s);
        let host_libgcc_s = try_dlopen(c"libgcc_s.so.1");
        let host_libc = try_dlopen(c"libc.so.6");
        // Forward x87 long double routines directly to host libm/libc to preserve exact 80-bit ABI.
        if let Some(addr) = try_dlsym(host_libm, "_floorl") {
            s.insert("_floorl", addr);
        }
        if let Some(addr) = try_dlsym(host_libm, "_fmodl") {
            s.insert("_fmodl", addr);
        }
        if let Some(addr) = try_dlsym(host_libc, "_strtold") {
            s.insert("_strtold", addr);
        }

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
        // Bridge Darwin libunwind & compiler-rt exports (often imported under libSystem.B.dylib)
        // to host libgcc_s.so.1 BEFORE falling back to SDK zero-stubs.
        if symbol.starts_with("__Unwind_") || symbol.starts_with("___") {
            if let Some(addr) = try_dlsym(self.host_libgcc_s, symbol) {
                return Some(addr);
            }
        }
        // Dynamic host library bridging for explicit non-libc dylibs (zlib, LLVM libc++, OpenGL)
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
            } else if hint.contains("OpenGL") || hint.contains("AGL") {
                if let Some(addr) = darwin_gui::opengl::resolve_gl_proc(symbol) {
                    return Some(addr);
                }
            }
        } else if symbol.starts_with("_gl") || symbol.starts_with("gl") {
            if let Some(addr) = darwin_gui::opengl::resolve_gl_proc(symbol) {
                return Some(addr);
            }
        }
        // Lazy on-demand SDK manifests (functions, classes, string keys, UTTypes, XPC types)
        if let Some(addr) = crate::stubs::resolve_lazy_sdk_symbol(symbol) {
            return Some(addr);
        }
        if let Some((base, _suffix)) = symbol.split_once('$') {
            if let Some(addr) = crate::stubs::resolve_lazy_sdk_symbol(base) {
                return Some(addr);
            }
        }
        // Remaining host libm / flat lookup fallback for symbols not in Darwin SDK manifests
        if let Some(hint) = dylib_hint.filter(|h| *h != "<flat>") {
            if hint.contains("libSystem")
                || hint.contains("libsystem_m")
                || hint.contains("CoreServices")
                || hint.contains("Accelerate")
                || hint.contains("vecLib")
            {
                if let Some(addr) = try_dlsym(self.host_libm, symbol) {
                    return Some(addr);
                }
            }
        } else if let Some(addr) = try_dlsym(self.host_libz, symbol)
            .or_else(|| try_dlsym(self.host_libm, symbol))
            .or_else(|| try_dlsym(self.host_libcxx, symbol))
            .or_else(|| try_dlsym(self.host_libcxxabi, symbol))
        {
            return Some(addr);
        }
        None
    }
}

#[cfg(test)]
mod resolver_audit {
    use super::*;

    #[test]
    fn primary_modules_do_not_silently_clobber_each_other() {
        let primary_modules: &[(&str, fn(&mut HashMap<&'static str, usize>))] = &[
            ("mach", mach::register_symbols),
            ("kqueue", kqueue::register_symbols),
            ("objc", objc::register_symbols),
            ("objc_extra", objc_extra::register_symbols),
            ("objc_runtime_ext", objc_runtime_ext::register_symbols),
            ("cf", cf::register_symbols),
            ("framework_keys", framework_keys::register_symbols),
            ("launchd", launchd::register_symbols),
            ("vdsp", vdsp::register_symbols),
            ("media", media::register_symbols),
            ("audio", audio::register_symbols),
            ("swift", swift::register_symbols),
            ("dispatch", dispatch::register_symbols),
            ("mdns", mdns::register_symbols),
            ("host_bridges", host_bridges::register_symbols),
            ("net_sec_real", crate::frameworks::net_sec_real::register_symbols),
            ("compression", crate::sys::compression::register_symbols),
            ("xpc_notify", crate::sys::xpc_notify::register_symbols),
            ("net", net::register_symbols),
            ("libcxx_sync", libcxx_sync::register_symbols),
            ("darwin_gui::coregraphics", darwin_gui::coregraphics::register_symbols),
            ("darwin_gui::coretext", darwin_gui::coretext::register_symbols),
            ("darwin_gui::opengl", darwin_gui::opengl::register_symbols),
            ("darwin_gui::pasteboard", darwin_gui::pasteboard::register_symbols),
            ("darwin_gui::iokit", darwin_gui::iokit::register_symbols),
            ("darwin_gui::coremidi", darwin_gui::coremidi::register_symbols),
            ("darwin_gui::audio_hw", darwin_gui::audio_hw::register_symbols),
        ];

        let mut owner: HashMap<&'static str, (&'static str, usize)> = HashMap::new();
        let mut clobbers = Vec::new();
        for &(mod_name, reg_fn) in primary_modules {
            let mut probe = HashMap::new();
            // Seed existing symbols only for modules that intentionally use `.or_insert`
            // so we only flag unconditional `.insert()` overwrites to a DIFFERENT address!
            for (&sym, &(_, addr)) in &owner {
                probe.insert(sym, addr);
            }
            reg_fn(&mut probe);
            for (sym, addr) in probe {
                if let Some(&(prev_mod, prev_addr)) = owner.get(sym) {
                    if prev_addr != addr {
                        clobbers.push(format!(
                            "{sym}: {prev_mod} (0x{prev_addr:x}) overwritten by {mod_name} (0x{addr:x})"
                        ));
                    }
                } else {
                    owner.insert(sym, (mod_name, addr));
                }
            }
        }
        assert!(
            clobbers.is_empty(),
            "primary symbol clobbers detected:\n{}",
            clobbers.join("\n")
        );
    }

    #[test]
    fn mtl_create_system_default_device_resolves_to_host_bridges_vulkan_shim() {
        let resolver = LibSystemResolver::new();
        let resolved = resolver
            .resolve(None, "_MTLCreateSystemDefaultDevice")
            .expect("_MTLCreateSystemDefaultDevice must resolve");
        assert_eq!(
            resolved,
            host_bridges::darwin_mtl_create_system_default_device as *const () as usize
        );
    }

    #[test]
    fn lazy_sdk_stubs_keep_startup_table_lean_and_resolve_all_categories() {
        let resolver = LibSystemResolver::new();
        assert!(
            resolver.symbols.len() < 6000,
            "expected startup symbol map <6000 entries (lazy stubs, down from ~72K), got {}",
            resolver.symbols.len()
        );

        // Functions across Tier1, Tier2, CG, CF, libSystem manifests
        for sym in [
            "_AEBuildAppleEvent",
            "_AUGraphOpen",
            "_CGColorConversionInfoCreate",
            "_CFPlugInCreate",
            "_sandbox_init_with_parameters",
        ] {
            assert!(
                resolver.resolve(None, sym).unwrap_or(0) != 0,
                "lazy func {sym} failed to resolve"
            );
        }

        // String constant cells, UTType singletons, XPC types
        for sym in [
            "_NSAboutPanelOptionApplicationIcon",
            "_NSLocaleQuotationBeginDelimiterKey",
            "_UTTypeAudiovisualContent",
            "__xpc_type_connection",
        ] {
            let ptr = resolver.resolve(None, sym).unwrap_or(0);
            assert!(ptr != 0, "lazy data symbol {sym} failed to resolve");
        }

        // Multi-level ObjC SDK class hierarchy materialized lazily out-of-order:
        // NSArrayController -> NSObjectController -> NSController -> NSObject
        let arr_ctrl = resolver
            .resolve(None, "_OBJC_CLASS_$_NSArrayController")
            .expect("NSArrayController class");
        let meta = resolver
            .resolve(None, "_OBJC_METACLASS_$_NSArrayController")
            .expect("NSArrayController metaclass");
        assert_ne!(arr_ctrl, meta);
        let inst = objc::objc_alloc(arr_ctrl as *mut c_void);
        let obj_ctrl = objc::objc_look_up_class(c"NSObjectController".as_ptr());
        let base_ctrl = objc::objc_look_up_class(c"NSController".as_ptr());
        assert!(!obj_ctrl.is_null() && !base_ctrl.is_null());
        assert_eq!(objc::objc_opt_is_kind_of_class(inst, obj_ctrl), 1);
        assert_eq!(objc::objc_opt_is_kind_of_class(inst, base_ctrl), 1);
        assert_eq!(
            objc::objc_opt_is_kind_of_class(
                inst,
                (&raw const objc::OBJC_CLASS_NSOBJECT) as *const c_void
            ),
            1
        );

        // Pure lazy-materialized SDK class chain: NSPathCell -> NSActionCell -> NSCell -> NSObject
        let path_cell_cls = resolver
            .resolve(None, "_OBJC_CLASS_$_NSPathCell")
            .expect("lazy NSPathCell class");
        let path_cell = objc::objc_alloc(path_cell_cls as *mut c_void);
        let action_cell_cls = objc::objc_look_up_class(c"NSActionCell".as_ptr());
        assert_eq!(objc::objc_opt_is_kind_of_class(path_cell, action_cell_cls), 1);
    }

    #[test]
    fn standard_libc_wide_and_posix_symbols_are_not_zero_stubs() {
        let resolver = LibSystemResolver::new();
        let zero_stub = libsystem_ext::darwin_libsys_ret_zero as *const () as usize;
        for sym in [
            "_wmemchr",
            "_wmemcmp",
            "_wmemcpy",
            "_wmemmove",
            "_wmemset",
            "_sscanf",
            "_gmtime",
            "_localeconv",
            "_gai_strerror",
        ] {
            let addr = resolver.resolve(None, sym).unwrap_or(0);
            assert_ne!(addr, 0, "{sym} failed to resolve");
            assert_ne!(addr, zero_stub, "{sym} resolved to zero stub");
        }

        // Verify wmemchr actually finds elements in an i32 array (QtPrivate::argToQString relies on this).
        let wmemchr_addr = resolver.resolve(None, "_wmemchr").unwrap();
        let wmemchr_fn: extern "C" fn(*const i32, i32, usize) -> *const i32 =
            unsafe { core::mem::transmute(wmemchr_addr) };
        let haystack = [1i32, 2i32, 3i32];
        let found = wmemchr_fn(haystack.as_ptr(), 2, haystack.len());
        assert_eq!(found, unsafe { haystack.as_ptr().add(1) });
        assert!(wmemchr_fn(haystack.as_ptr(), 9, haystack.len()).is_null());

        // Verify darwin_localeconv returns a valid DarwinLconv pointer with a decimal point string.
        let lc_ptr = darwin_localeconv() as *const DarwinLconv;
        assert!(!lc_ptr.is_null());
        unsafe {
            assert!(!(*lc_ptr).decimal_point.is_null());
        }
    }
}
