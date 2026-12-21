//! Pure-userspace Darwin kernel emulation (BSD syscalls, Mach traps, MDEP calls).

pub mod linux;
pub mod mach;
pub mod mounts;
pub mod os_version;
pub mod security;
pub mod sysctl;
pub mod vfs;

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use darwin_abi::errno::{
    DARWIN_EFAULT, DARWIN_EINVAL, DARWIN_ENOSYS, DARWIN_EROFS, linux_to_darwin_errno,
};
use darwin_abi::flags::{
    DARWIN_F_DUPFD, DARWIN_F_DUPFD_CLOEXEC, DARWIN_F_FULLFSYNC, DARWIN_F_GETFD, DARWIN_F_GETFL,
    DARWIN_F_GETLK, DARWIN_F_GETPATH, DARWIN_F_GLOBAL_NOCACHE, DARWIN_F_NOCACHE,
    DARWIN_F_OFD_GETLK, DARWIN_F_OFD_SETLK, DARWIN_F_OFD_SETLKW, DARWIN_F_RDADVISE,
    DARWIN_F_RDAHEAD, DARWIN_F_SETFD, DARWIN_F_SETFL, DARWIN_F_SETLK, DARWIN_F_SETLKW,
    DarwinFlock, LinuxFlock, darwin_to_linux_at_fd, darwin_to_linux_flock_type,
    darwin_to_linux_ioctl, darwin_to_linux_mmap_flags, darwin_to_linux_open_flags,
    darwin_to_linux_signal, linux_to_darwin_flock_type, linux_to_darwin_open_flags,
};
use darwin_abi::stat::{DarwinStat64, LinuxStatX86_64};
use darwin_abi::syscalls::{DarwinSyscall, bsd, mdep};

use crate::linux::*;

static TRACE_SYSCALLS: AtomicBool = AtomicBool::new(false);
static FD_DUP_HOOK: OnceLock<fn(i32, i32)> = OnceLock::new();
static FD_CLOSE_HOOK: OnceLock<fn(i32)> = OnceLock::new();

pub fn set_fd_lifecycle_hooks(on_dup: fn(i32, i32), on_close: fn(i32)) {
    let _ = FD_DUP_HOOK.set(on_dup);
    let _ = FD_CLOSE_HOOK.set(on_close);
}

pub fn set_syscall_tracing(enabled: bool) {
    TRACE_SYSCALLS.store(enabled, Ordering::Relaxed);
}

pub fn syscall_tracing_enabled() -> bool {
    TRACE_SYSCALLS.load(Ordering::Relaxed)
}

#[derive(Debug, Clone, Copy)]
pub enum SyscallResult {
    /// BSD syscall succeeded: CF=0, RAX=rax, optional RDX=rdx.
    BsdOk { rax: u64, rdx: Option<u64> },
    /// BSD syscall failed: CF=1, RAX=positive Darwin errno.
    BsdErr(i32),
    /// Mach trap / MDEP call: CF unchanged, RAX=raw return value.
    Raw(i64),
}

fn from_linux(ret: i64) -> SyscallResult {
    match decode_linux_ret(ret) {
        Ok(v) => SyscallResult::BsdOk { rax: v, rdx: None },
        Err(linux_err) => SyscallResult::BsdErr(linux_to_darwin_errno(linux_err)),
    }
}

/// Dispatch a decoded Darwin syscall (architecture-neutral).
pub fn dispatch_darwin_syscall(call: DarwinSyscall, args: [u64; 6]) -> SyscallResult {
    let res = match call {
        DarwinSyscall::Unix(num) => dispatch_bsd(num, args),
        DarwinSyscall::Mach(trap) => SyscallResult::Raw(mach::dispatch_mach_trap(trap, args)),
        DarwinSyscall::Mdep(num) => dispatch_mdep(num, args),
        DarwinSyscall::Diag(_) => SyscallResult::Raw(0),
        DarwinSyscall::Unknown(_) => SyscallResult::BsdErr(DARWIN_ENOSYS),
    };

    if syscall_tracing_enabled() {
        // Use direct stderr write so tracing stays async-signal-safe.
        let mut line = [0u8; 160];
        let n = format_trace(&mut line, call, args, res);
        unsafe {
            raw_syscall3(NR_WRITE, 2, line.as_ptr() as u64, n as u64);
        }
    }

    res
}

fn dispatch_mdep(num: u32, args: [u64; 6]) -> SyscallResult {
    match num {
        mdep::THREAD_SET_TSD_BASE => {
            // Set x86_64 GS base via Linux arch_prctl(ARCH_SET_GS, addr).
            // Note: on Linux x86_64 glibc uses FS for its own TLS, so GS is completely free for Darwin TSD!
            let ret = unsafe { raw_syscall2(NR_ARCH_PRCTL, ARCH_SET_GS, args[0]) };
            match decode_linux_ret(ret) {
                Ok(_) => SyscallResult::Raw(0),
                Err(e) => SyscallResult::Raw(-(linux_to_darwin_errno(e) as i64)),
            }
        }
        _ => SyscallResult::Raw(0),
    }
}

#[inline]
fn darwin_open_wants_write(oflag: i32) -> bool {
    const DARWIN_O_APPEND: i32 = 0x0008;
    const DARWIN_O_CREAT: i32 = 0x0200;
    const DARWIN_O_TRUNC: i32 = 0x0400;
    (oflag & 0x3) != 0 || (oflag & (DARWIN_O_APPEND | DARWIN_O_CREAT | DARWIN_O_TRUNC)) != 0
}

fn dispatch_bsd(num: u32, args: [u64; 6]) -> SyscallResult {
    let mut path_buf = [0u8; 4096];
    let mut path_buf2 = [0u8; 4096];

    match num {
        bsd::SYS_EXIT => {
            unsafe { raw_syscall1(NR_EXIT_GROUP, args[0]) };
            unreachable!()
        }
        bsd::SYS_READ | bsd::SYS_READ_NOCANCEL => {
            from_linux(unsafe { raw_syscall3(NR_READ, args[0], args[1], args[2]) })
        }
        bsd::SYS_WRITE | bsd::SYS_WRITE_NOCANCEL => {
            from_linux(unsafe { raw_syscall3(NR_WRITE, args[0], args[1], args[2]) })
        }
        bsd::SYS_OPEN | bsd::SYS_OPEN_NOCANCEL => {
            if darwin_open_wants_write(args[1] as i32)
                && vfs::is_c_path_read_only(args[0] as *const u8)
            {
                return SyscallResult::BsdErr(DARWIN_EROFS);
            }
            let p = vfs::translate_c_path(args[0] as *const u8, &mut path_buf);
            let lflags = darwin_to_linux_open_flags(args[1] as i32);
            from_linux(unsafe { raw_syscall3(NR_OPEN, p as u64, lflags as u64, args[2]) })
        }
        bsd::SYS_OPENAT | bsd::SYS_OPENAT_NOCANCEL => {
            if darwin_open_wants_write(args[2] as i32)
                && vfs::is_c_path_read_only_at(args[0] as i32, args[1] as *const u8)
            {
                return SyscallResult::BsdErr(DARWIN_EROFS);
            }
            let dirfd = darwin_to_linux_at_fd(args[0] as i32);
            let p = vfs::translate_c_path(args[1] as *const u8, &mut path_buf);
            let lflags = darwin_to_linux_open_flags(args[2] as i32);
            from_linux(unsafe {
                raw_syscall4(NR_OPENAT, dirfd as i64 as u64, p as u64, lflags as u64, args[3])
            })
        }
        bsd::SYS_CLOSE | bsd::SYS_CLOSE_NOCANCEL => {
            if let Some(hook) = FD_CLOSE_HOOK.get() {
                hook(args[0] as i32);
            }
            from_linux(unsafe { raw_syscall1(NR_CLOSE, args[0]) })
        }
        bsd::SYS_UNLINK => {
            if vfs::is_c_path_read_only(args[0] as *const u8) {
                return SyscallResult::BsdErr(DARWIN_EROFS);
            }
            let p = vfs::translate_c_path(args[0] as *const u8, &mut path_buf);
            from_linux(unsafe { raw_syscall1(NR_UNLINK, p as u64) })
        }
        bsd::SYS_UNLINKAT => {
            if vfs::is_c_path_read_only_at(args[0] as i32, args[1] as *const u8) {
                return SyscallResult::BsdErr(DARWIN_EROFS);
            }
            let dirfd = darwin_to_linux_at_fd(args[0] as i32);
            let p = vfs::translate_c_path(args[1] as *const u8, &mut path_buf);
            // Darwin AT_REMOVEDIR == 0x80; Linux AT_REMOVEDIR == 0x200
            let lflags = if (args[2] & 0x80) != 0 { 0x200 } else { 0 };
            from_linux(unsafe {
                raw_syscall3(NR_UNLINKAT, dirfd as i64 as u64, p as u64, lflags)
            })
        }
        bsd::SYS_LINK => {
            if vfs::is_c_path_read_only(args[1] as *const u8) {
                return SyscallResult::BsdErr(DARWIN_EROFS);
            }
            let p1 = vfs::translate_c_path(args[0] as *const u8, &mut path_buf);
            let p2 = vfs::translate_c_path(args[1] as *const u8, &mut path_buf2);
            from_linux(unsafe { raw_syscall2(NR_LINK, p1 as u64, p2 as u64) })
        }
        bsd::SYS_SYMLINK => {
            if vfs::is_c_path_read_only(args[1] as *const u8) {
                return SyscallResult::BsdErr(DARWIN_EROFS);
            }
            let p1 = vfs::translate_c_path(args[0] as *const u8, &mut path_buf);
            let p2 = vfs::translate_c_path(args[1] as *const u8, &mut path_buf2);
            from_linux(unsafe { raw_syscall2(NR_SYMLINK, p1 as u64, p2 as u64) })
        }
        bsd::SYS_READLINK => {
            let p = vfs::translate_c_path(args[0] as *const u8, &mut path_buf);
            from_linux(unsafe { raw_syscall3(NR_READLINK, p as u64, args[1], args[2]) })
        }
        bsd::SYS_READLINKAT => {
            let dirfd = darwin_to_linux_at_fd(args[0] as i32);
            let p = vfs::translate_c_path(args[1] as *const u8, &mut path_buf);
            from_linux(unsafe {
                raw_syscall4(NR_READLINKAT, dirfd as i64 as u64, p as u64, args[2], args[3])
            })
        }
        bsd::SYS_CHDIR => {
            let p = vfs::translate_c_path(args[0] as *const u8, &mut path_buf);
            from_linux(unsafe { raw_syscall1(NR_CHDIR, p as u64) })
        }
        bsd::SYS_FCHDIR => from_linux(unsafe { raw_syscall1(NR_FCHDIR, args[0]) }),
        bsd::SYS_CHMOD => {
            if vfs::is_c_path_read_only(args[0] as *const u8) {
                return SyscallResult::BsdErr(DARWIN_EROFS);
            }
            let p = vfs::translate_c_path(args[0] as *const u8, &mut path_buf);
            from_linux(unsafe { raw_syscall2(NR_CHMOD, p as u64, args[1]) })
        }
        bsd::SYS_RENAME => {
            if vfs::is_c_path_read_only(args[0] as *const u8)
                || vfs::is_c_path_read_only(args[1] as *const u8)
            {
                return SyscallResult::BsdErr(DARWIN_EROFS);
            }
            let p1 = vfs::translate_c_path(args[0] as *const u8, &mut path_buf);
            let p2 = vfs::translate_c_path(args[1] as *const u8, &mut path_buf2);
            from_linux(unsafe { raw_syscall2(NR_RENAME, p1 as u64, p2 as u64) })
        }
        bsd::SYS_MKDIR => {
            if vfs::is_c_path_read_only(args[0] as *const u8) {
                return SyscallResult::BsdErr(DARWIN_EROFS);
            }
            let p = vfs::translate_c_path(args[0] as *const u8, &mut path_buf);
            from_linux(unsafe { raw_syscall2(NR_MKDIR, p as u64, args[1]) })
        }
        bsd::SYS_MKDIRAT => {
            if vfs::is_c_path_read_only_at(args[0] as i32, args[1] as *const u8) {
                return SyscallResult::BsdErr(DARWIN_EROFS);
            }
            let dirfd = darwin_to_linux_at_fd(args[0] as i32);
            let p = vfs::translate_c_path(args[1] as *const u8, &mut path_buf);
            from_linux(unsafe {
                raw_syscall3(NR_MKDIRAT, dirfd as i64 as u64, p as u64, args[2])
            })
        }
        bsd::SYS_RMDIR => {
            if vfs::is_c_path_read_only(args[0] as *const u8) {
                return SyscallResult::BsdErr(DARWIN_EROFS);
            }
            let p = vfs::translate_c_path(args[0] as *const u8, &mut path_buf);
            from_linux(unsafe { raw_syscall1(NR_RMDIR, p as u64) })
        }
        bsd::SYS_ACCESS => {
            if (args[1] & 2) != 0 && vfs::is_c_path_read_only(args[0] as *const u8) {
                return SyscallResult::BsdErr(DARWIN_EROFS);
            }
            let p = vfs::translate_c_path(args[0] as *const u8, &mut path_buf);
            from_linux(unsafe { raw_syscall2(NR_ACCESS, p as u64, args[1]) })
        }
        bsd::SYS_FACCESSAT => {
            if (args[2] & 2) != 0
                && vfs::is_c_path_read_only_at(args[0] as i32, args[1] as *const u8)
            {
                return SyscallResult::BsdErr(DARWIN_EROFS);
            }
            let dirfd = darwin_to_linux_at_fd(args[0] as i32);
            let p = vfs::translate_c_path(args[1] as *const u8, &mut path_buf);
            from_linux(unsafe {
                raw_syscall4(NR_FACCESSAT, dirfd as i64 as u64, p as u64, args[2], 0)
            })
        }
        bsd::SYS_GETPID => from_linux(unsafe { raw_syscall0(NR_GETPID) }),
        bsd::SYS_GETPPID => from_linux(unsafe { raw_syscall0(NR_GETPPID) }),
        bsd::SYS_GETUID => from_linux(unsafe { raw_syscall0(NR_GETUID) }),
        bsd::SYS_GETEUID => from_linux(unsafe { raw_syscall0(NR_GETEUID) }),
        bsd::SYS_GETGID => from_linux(unsafe { raw_syscall0(NR_GETGID) }),
        bsd::SYS_GETEGID => from_linux(unsafe { raw_syscall0(NR_GETEGID) }),
        bsd::SYS_THREAD_SELFID => from_linux(unsafe { raw_syscall0(NR_GETTID) }),
        bsd::SYS_ISSETUGID => SyscallResult::BsdOk { rax: 0, rdx: None },
        bsd::SYS_UMASK => from_linux(unsafe { raw_syscall1(NR_UMASK, args[0]) }),
        bsd::SYS_DUP => {
            let res = from_linux(unsafe { raw_syscall1(NR_DUP, args[0]) });
            if let SyscallResult::BsdOk { rax, .. } = res {
                if let Some(hook) = FD_DUP_HOOK.get() {
                    hook(args[0] as i32, rax as i32);
                }
            }
            res
        }
        bsd::SYS_DUP2 => {
            let res = from_linux(unsafe { raw_syscall2(NR_DUP2, args[0], args[1]) });
            if let SyscallResult::BsdOk { rax, .. } = res {
                if let Some(hook) = FD_DUP_HOOK.get() {
                    hook(args[0] as i32, rax as i32);
                }
            }
            res
        }
        bsd::SYS_PIPE => {
            // Darwin pipe(2) returns fds in RAX (read fd) and RDX (write fd)!
            let mut fds = [0i32; 2];
            let ret = unsafe { raw_syscall1(NR_PIPE, fds.as_mut_ptr() as u64) };
            match decode_linux_ret(ret) {
                Ok(_) => SyscallResult::BsdOk {
                    rax: fds[0] as u64,
                    rdx: Some(fds[1] as u64),
                },
                Err(e) => SyscallResult::BsdErr(linux_to_darwin_errno(e)),
            }
        }
        bsd::SYS_KILL => {
            let lsig = darwin_to_linux_signal(args[1] as i32);
            from_linux(unsafe { raw_syscall2(NR_KILL, args[0], lsig as u64) })
        }
        bsd::SYS_LSEEK => {
            from_linux(unsafe { raw_syscall3(NR_LSEEK, args[0], args[1], args[2]) })
        }
        bsd::SYS_TRUNCATE => {
            if vfs::is_c_path_read_only(args[0] as *const u8) {
                return SyscallResult::BsdErr(DARWIN_EROFS);
            }
            let p = vfs::translate_c_path(args[0] as *const u8, &mut path_buf);
            from_linux(unsafe { raw_syscall2(NR_TRUNCATE, p as u64, args[1]) })
        }
        bsd::SYS_FTRUNCATE => {
            from_linux(unsafe { raw_syscall2(NR_FTRUNCATE, args[0], args[1]) })
        }
        bsd::SYS_FSYNC => from_linux(unsafe { raw_syscall1(NR_FSYNC, args[0]) }),
        bsd::SYS_PREAD | bsd::SYS_PREAD_NOCANCEL => {
            from_linux(unsafe { raw_syscall4(NR_PREAD64, args[0], args[1], args[2], args[3]) })
        }
        bsd::SYS_PWRITE | bsd::SYS_PWRITE_NOCANCEL => {
            from_linux(unsafe { raw_syscall4(NR_PWRITE64, args[0], args[1], args[2], args[3]) })
        }
        bsd::SYS_READV => {
            from_linux(unsafe { raw_syscall3(NR_READV, args[0], args[1], args[2]) })
        }
        bsd::SYS_WRITEV => {
            from_linux(unsafe { raw_syscall3(NR_WRITEV, args[0], args[1], args[2]) })
        }
        bsd::SYS_MMAP => {
            let lflags = darwin_to_linux_mmap_flags(args[3] as i32);
            from_linux(unsafe {
                raw_syscall6(
                    NR_MMAP,
                    args[0],
                    args[1],
                    args[2],
                    lflags as u64,
                    args[4],
                    args[5],
                )
            })
        }
        bsd::SYS_MUNMAP => from_linux(unsafe { raw_syscall2(NR_MUNMAP, args[0], args[1]) }),
        bsd::SYS_MPROTECT => {
            from_linux(unsafe { raw_syscall3(NR_MPROTECT, args[0], args[1], args[2]) })
        }
        bsd::SYS_MADVISE => {
            // MADV_NORMAL=0..MADV_DONTNEED=4 match Linux
            let advice = if args[2] <= 4 { args[2] } else { 0 };
            from_linux(unsafe { raw_syscall3(NR_MADVISE, args[0], args[1], advice) })
        }
        bsd::SYS_FCNTL | bsd::SYS_FCNTL_NOCANCEL => {
            let fd = args[0];
            let cmd = args[1] as i32;
            let arg = args[2];
            match cmd {
                DARWIN_F_DUPFD => {
                    let res = from_linux(unsafe { raw_syscall3(NR_FCNTL, fd, cmd as u64, arg) });
                    if let SyscallResult::BsdOk { rax, .. } = res {
                        if let Some(hook) = FD_DUP_HOOK.get() {
                            hook(fd as i32, rax as i32);
                        }
                    }
                    res
                }
                DARWIN_F_GETFD | DARWIN_F_SETFD => {
                    from_linux(unsafe { raw_syscall3(NR_FCNTL, fd, cmd as u64, arg) })
                }
                DARWIN_F_GETFL => {
                    let ret = unsafe { raw_syscall3(NR_FCNTL, fd, 3, 0) };
                    match decode_linux_ret(ret) {
                        Ok(lflags) => SyscallResult::BsdOk {
                            rax: linux_to_darwin_open_flags(lflags as i32) as u64,
                            rdx: None,
                        },
                        Err(e) => SyscallResult::BsdErr(linux_to_darwin_errno(e)),
                    }
                }
                DARWIN_F_SETFL => {
                    let lflags = darwin_to_linux_open_flags(arg as i32);
                    from_linux(unsafe { raw_syscall3(NR_FCNTL, fd, 4, lflags as u64) })
                }
                DARWIN_F_DUPFD_CLOEXEC => {
                    // Linux F_DUPFD_CLOEXEC == 1030
                    let res = from_linux(unsafe { raw_syscall3(NR_FCNTL, fd, 1030, arg) });
                    if let SyscallResult::BsdOk { rax, .. } = res {
                        if let Some(hook) = FD_DUP_HOOK.get() {
                            hook(fd as i32, rax as i32);
                        }
                    }
                    res
                }
                DARWIN_F_GETLK
                | DARWIN_F_SETLK
                | DARWIN_F_SETLKW
                | DARWIN_F_OFD_GETLK
                | DARWIN_F_OFD_SETLK
                | DARWIN_F_OFD_SETLKW => {
                    if arg == 0 {
                        return SyscallResult::BsdErr(DARWIN_EFAULT);
                    }
                    let dfl = unsafe { *(arg as *const DarwinFlock) };
                    let Some(l_type) = darwin_to_linux_flock_type(dfl.l_type) else {
                        return SyscallResult::BsdErr(DARWIN_EINVAL);
                    };
                    let is_ofd = matches!(
                        cmd,
                        DARWIN_F_OFD_GETLK | DARWIN_F_OFD_SETLK | DARWIN_F_OFD_SETLKW
                    );
                    let mut lfl = LinuxFlock {
                        l_type,
                        l_whence: dfl.l_whence,
                        l_start: dfl.l_start,
                        l_len: dfl.l_len,
                        l_pid: if is_ofd { 0 } else { dfl.l_pid },
                    };
                    let lcmd: u64 = match cmd {
                        DARWIN_F_GETLK => 5,
                        DARWIN_F_SETLK => 6,
                        DARWIN_F_SETLKW => 7,
                        DARWIN_F_OFD_GETLK => 36,
                        DARWIN_F_OFD_SETLK => 37,
                        DARWIN_F_OFD_SETLKW => 38,
                        _ => unreachable!(),
                    };
                    let ret = unsafe { raw_syscall3(NR_FCNTL, fd, lcmd, (&raw mut lfl) as u64) };
                    match decode_linux_ret(ret) {
                        Ok(v) => {
                            if cmd == DARWIN_F_GETLK || cmd == DARWIN_F_OFD_GETLK {
                                unsafe {
                                    *(arg as *mut DarwinFlock) = DarwinFlock {
                                        l_start: lfl.l_start,
                                        l_len: lfl.l_len,
                                        l_pid: lfl.l_pid,
                                        l_type: linux_to_darwin_flock_type(lfl.l_type),
                                        l_whence: lfl.l_whence,
                                    };
                                }
                            }
                            SyscallResult::BsdOk { rax: v, rdx: None }
                        }
                        Err(e) => SyscallResult::BsdErr(linux_to_darwin_errno(e)),
                    }
                }
                DARWIN_F_NOCACHE | DARWIN_F_GLOBAL_NOCACHE | DARWIN_F_RDAHEAD | DARWIN_F_RDADVISE => {
                    SyscallResult::BsdOk { rax: 0, rdx: None }
                }
                DARWIN_F_FULLFSYNC => from_linux(unsafe { raw_syscall1(NR_FSYNC, fd) }),
                DARWIN_F_GETPATH => {
                    // Read /proc/self/fd/<fd> into arg (MAXPATHLEN = 1024)
                    let dst = arg as *mut u8;
                    if dst.is_null() {
                        return SyscallResult::BsdErr(DARWIN_EFAULT);
                    }
                    let mut proc_path = [0u8; 64];
                    let prefix = b"/proc/self/fd/";
                    proc_path[..prefix.len()].copy_from_slice(prefix);
                    let digits_len = format_u64(fd, &mut proc_path[prefix.len()..]);
                    proc_path[prefix.len() + digits_len] = 0;
                    let n = unsafe {
                        raw_syscall3(NR_READLINK, proc_path.as_ptr() as u64, dst as u64, 1023)
                    };
                    match decode_linux_ret(n) {
                        Ok(len) => {
                            unsafe { *dst.add(len as usize) = 0 };
                            SyscallResult::BsdOk { rax: 0, rdx: None }
                        }
                        Err(e) => SyscallResult::BsdErr(linux_to_darwin_errno(e)),
                    }
                }
                _ => SyscallResult::BsdErr(DARWIN_EINVAL),
            }
        }
        bsd::SYS_GETTIMEOFDAY => {
            // Darwin struct timeval is (i64 tv_sec, i32 tv_usec, i32 pad);
            // Linux x86_64 struct timeval is (i64 tv_sec, i64 tv_usec).
            let tv_out = args[0] as *mut [u8; 16];
            if tv_out.is_null() {
                return SyscallResult::BsdOk { rax: 0, rdx: None };
            }
            let mut ltv = [0i64; 2];
            let ret = unsafe { raw_syscall2(NR_GETTIMEOFDAY, ltv.as_mut_ptr() as u64, args[1]) };
            match decode_linux_ret(ret) {
                Ok(_) => {
                    unsafe {
                        let ptr = tv_out as *mut u8;
                        core::ptr::copy_nonoverlapping(ltv[0].to_ne_bytes().as_ptr(), ptr, 8);
                        core::ptr::copy_nonoverlapping(
                            (ltv[1] as i32).to_ne_bytes().as_ptr(),
                            ptr.add(8),
                            4,
                        );
                        core::ptr::write_bytes(ptr.add(12), 0, 4);
                    }
                    SyscallResult::BsdOk { rax: 0, rdx: None }
                }
                Err(e) => SyscallResult::BsdErr(linux_to_darwin_errno(e)),
            }
        }
        bsd::SYS_STAT64 => {
            let p = vfs::translate_c_path(args[0] as *const u8, &mut path_buf);
            let dst = args[1] as *mut DarwinStat64;
            if dst.is_null() {
                return SyscallResult::BsdErr(DARWIN_EFAULT);
            }
            let mut lstat = LinuxStatX86_64::default();
            let ret = unsafe { raw_syscall2(NR_STAT, p as u64, &mut lstat as *mut _ as u64) };
            match decode_linux_ret(ret) {
                Ok(_) => {
                    unsafe { *dst = DarwinStat64::from_linux(&lstat) };
                    SyscallResult::BsdOk { rax: 0, rdx: None }
                }
                Err(e) => SyscallResult::BsdErr(linux_to_darwin_errno(e)),
            }
        }
        bsd::SYS_LSTAT64 => {
            let p = vfs::translate_c_path(args[0] as *const u8, &mut path_buf);
            let dst = args[1] as *mut DarwinStat64;
            if dst.is_null() {
                return SyscallResult::BsdErr(DARWIN_EFAULT);
            }
            let mut lstat = LinuxStatX86_64::default();
            let ret = unsafe { raw_syscall2(NR_LSTAT, p as u64, &mut lstat as *mut _ as u64) };
            match decode_linux_ret(ret) {
                Ok(_) => {
                    unsafe { *dst = DarwinStat64::from_linux(&lstat) };
                    SyscallResult::BsdOk { rax: 0, rdx: None }
                }
                Err(e) => SyscallResult::BsdErr(linux_to_darwin_errno(e)),
            }
        }
        bsd::SYS_FSTAT64 => {
            let dst = args[1] as *mut DarwinStat64;
            if dst.is_null() {
                return SyscallResult::BsdErr(DARWIN_EFAULT);
            }
            let mut lstat = LinuxStatX86_64::default();
            let ret = unsafe { raw_syscall2(NR_FSTAT, args[0], &mut lstat as *mut _ as u64) };
            match decode_linux_ret(ret) {
                Ok(_) => {
                    unsafe { *dst = DarwinStat64::from_linux(&lstat) };
                    SyscallResult::BsdOk { rax: 0, rdx: None }
                }
                Err(e) => SyscallResult::BsdErr(linux_to_darwin_errno(e)),
            }
        }
        bsd::SYS_FSTATAT64 => {
            let dirfd = darwin_to_linux_at_fd(args[0] as i32);
            let p = vfs::translate_c_path(args[1] as *const u8, &mut path_buf);
            let dst = args[2] as *mut DarwinStat64;
            if dst.is_null() {
                return SyscallResult::BsdErr(DARWIN_EFAULT);
            }
            // Darwin AT_SYMLINK_NOFOLLOW == 0x20 -> Linux 0x100
            let lflags = if (args[3] & 0x20) != 0 { 0x100 } else { 0 };
            let mut lstat = LinuxStatX86_64::default();
            let ret = unsafe {
                raw_syscall4(
                    NR_NEWFSTATAT,
                    dirfd as i64 as u64,
                    p as u64,
                    &mut lstat as *mut _ as u64,
                    lflags,
                )
            };
            match decode_linux_ret(ret) {
                Ok(_) => {
                    unsafe { *dst = DarwinStat64::from_linux(&lstat) };
                    SyscallResult::BsdOk { rax: 0, rdx: None }
                }
                Err(e) => SyscallResult::BsdErr(linux_to_darwin_errno(e)),
            }
        }
        bsd::SYS_SYSCTL => {
            let name_ptr = args[0] as *const i32;
            let namelen = args[1] as usize;
            let oldp = args[2] as *mut u8;
            let oldlenp = args[3] as *mut usize;
            if name_ptr.is_null() || namelen > 32 {
                return SyscallResult::BsdErr(DARWIN_EINVAL);
            }
            let mib = unsafe { core::slice::from_raw_parts(name_ptr, namelen) };
            match sysctl::handle_sysctl(mib, oldp, oldlenp) {
                Ok(()) => SyscallResult::BsdOk { rax: 0, rdx: None },
                Err(e) => SyscallResult::BsdErr(e),
            }
        }
        bsd::SYS_SYSCTLBYNAME => {
            let name_ptr = args[0] as *const u8;
            let namelen = args[1] as usize;
            let oldp = args[2] as *mut u8;
            let oldlenp = args[3] as *mut usize;
            if name_ptr.is_null() || namelen > 256 {
                return SyscallResult::BsdErr(DARWIN_EINVAL);
            }
            let raw = unsafe { core::slice::from_raw_parts(name_ptr, namelen) };
            let trimmed = raw.strip_suffix(b"\0").unwrap_or(raw);
            let Ok(name) = core::str::from_utf8(trimmed) else {
                return SyscallResult::BsdErr(DARWIN_EINVAL);
            };
            match sysctl::handle_sysctlbyname(name, oldp, oldlenp) {
                Ok(()) => SyscallResult::BsdOk { rax: 0, rdx: None },
                Err(e) => SyscallResult::BsdErr(e),
            }
        }
        bsd::SYS_GETENTROPY => {
            let buf = args[0];
            let len = args[1];
            if len > 256 {
                return SyscallResult::BsdErr(DARWIN_EINVAL);
            }
            let ret = unsafe { raw_syscall3(NR_GETRANDOM, buf, len, 0) };
            match decode_linux_ret(ret) {
                Ok(_) => SyscallResult::BsdOk { rax: 0, rdx: None },
                Err(e) => SyscallResult::BsdErr(linux_to_darwin_errno(e)),
            }
        }
        bsd::SYS_CSOPS => {
            // Code-signing status: report CS_VALID (0x1) if status op (0)
            let op = args[1];
            let dst = args[2] as *mut u32;
            let len = args[3];
            if op == 0 && !dst.is_null() && len >= 4 {
                unsafe { *dst = 0x1 };
                SyscallResult::BsdOk { rax: 0, rdx: None }
            } else {
                SyscallResult::BsdOk { rax: 0, rdx: None }
            }
        }
        bsd::SYS_IOCTL => {
            let req = (args[1] & 0xffff_ffff) as u32;
            if let Some(res) = handle_darwin_net_ioctl(args[0], req, args[2]) {
                res
            } else {
                let lreq = darwin_to_linux_ioctl(args[1]);
                from_linux(unsafe { raw_syscall3(NR_IOCTL, args[0], lreq, args[2]) })
            }
        }
        bsd::SYS_BSDTHREAD_REGISTER => SyscallResult::BsdOk { rax: 0, rdx: None },
        _ => SyscallResult::BsdErr(DARWIN_ENOSYS),
    }
}

fn linux_family_to_darwin(fam: u16) -> u8 {
    match fam {
        2 => 2,   // AF_INET
        10 => 30, // AF_INET6
        1 => 1,   // AF_UNIX
        other => other as u8,
    }
}

fn linux_iff_to_darwin_u16(flags: u16) -> u16 {
    let mut out = flags & (0x1 | 0x2 | 0x4 | 0x8 | 0x10 | 0x40 | 0x80 | 0x100 | 0x200);
    if flags & 0x1000 != 0 {
        out |= 0x8000; // IFF_MULTICAST
    }
    out
}

fn handle_darwin_net_ioctl(fd: u64, req: u32, arg: u64) -> Option<SyscallResult> {
    #[repr(C)]
    struct LinuxIfConf {
        ifc_len: i32,
        _pad: i32,
        ifc_buf: *mut u8,
    }

    match req {
        // SIOCGIFCONF: Darwin x86_64 uses packed 12-byte ifconf (0xc00c_6924) or 16-byte (0xc010_6924)
        0xc00c_6924 | 0xc010_6924 => {
            if arg == 0 {
                return Some(SyscallResult::BsdErr(DARWIN_EFAULT));
            }
            let buf_off = if req == 0xc00c_6924 { 4 } else { 8 };
            let ptr = arg as *mut u8;
            let cap_i32 = unsafe { core::ptr::read_unaligned(ptr as *const i32) };
            let ifc_buf = unsafe { core::ptr::read_unaligned(ptr.add(buf_off) as *const *mut u8) };
            let scratch_len = 4096usize.max((cap_i32.max(0) as usize / 32 + 16) * 40);
            let mut scratch = vec![0u8; scratch_len];
            let mut linux_ifc = LinuxIfConf {
                ifc_len: scratch.len() as i32,
                _pad: 0,
                ifc_buf: scratch.as_mut_ptr(),
            };
            let ret = unsafe { raw_syscall3(NR_IOCTL, fd, 0x8912, (&raw mut linux_ifc) as u64) };
            if ret < 0 {
                return Some(from_linux(ret));
            }
            let count = (linux_ifc.ifc_len.max(0) as usize) / 40;
            if ifc_buf.is_null() {
                unsafe { core::ptr::write_unaligned(ptr as *mut i32, (count * 32) as i32) };
                return Some(SyscallResult::BsdOk { rax: 0, rdx: None });
            }
            let cap = cap_i32.max(0) as usize;
            let mut written = 0usize;
            for i in 0..count {
                if written + 32 > cap {
                    break;
                }
                let src = &scratch[i * 40..i * 40 + 40];
                let dst = unsafe { core::slice::from_raw_parts_mut(ifc_buf.add(written), 32) };
                if &src[0..3] == b"lo\0" {
                    dst[0..4].copy_from_slice(b"lo0\0");
                    dst[4..16].fill(0);
                } else {
                    dst[0..16].copy_from_slice(&src[0..16]);
                }
                dst[16] = 16; // sa_len
                let fam = u16::from_ne_bytes([src[16], src[17]]);
                dst[17] = linux_family_to_darwin(fam);
                dst[18..32].copy_from_slice(&src[18..32]);
                written += 32;
            }
            unsafe { core::ptr::write_unaligned(ptr as *mut i32, written as i32) };
            Some(SyscallResult::BsdOk { rax: 0, rdx: None })
        }
        // SIOCGIFFLAGS, SIOCGIFADDR, SIOCGIFDSTADDR, SIOCGIFBRDADDR, SIOCGIFNETMASK, SIOCGIFMTU
        0xc020_6911 | 0xc020_6921 | 0xc020_6922 | 0xc020_6923 | 0xc020_6925 | 0xc020_6933 => {
            if arg == 0 {
                return Some(SyscallResult::BsdErr(DARWIN_EFAULT));
            }
            let linux_req = match req {
                0xc020_6911 => 0x8913u64, // SIOCGIFFLAGS
                0xc020_6921 => 0x8915u64, // SIOCGIFADDR
                0xc020_6922 => 0x8917u64, // SIOCGIFDSTADDR
                0xc020_6923 => 0x8919u64, // SIOCGIFBRDADDR
                0xc020_6925 => 0x891bu64, // SIOCGIFNETMASK
                0xc020_6933 => 0x8921u64, // SIOCGIFMTU
                _ => unreachable!(),
            };
            let darwin_ifr = unsafe { core::slice::from_raw_parts_mut(arg as *mut u8, 32) };
            let mut linux_ifr = [0u8; 40];
            linux_ifr[0..16].copy_from_slice(&darwin_ifr[0..16]);
            let mut ret =
                unsafe { raw_syscall3(NR_IOCTL, fd, linux_req, linux_ifr.as_mut_ptr() as u64) };
            if ret == -19 && &linux_ifr[0..4] == b"lo0\0" {
                linux_ifr[0..4].copy_from_slice(b"lo\0\0");
                ret = unsafe {
                    raw_syscall3(NR_IOCTL, fd, linux_req, linux_ifr.as_mut_ptr() as u64)
                };
            }
            if ret < 0 {
                return Some(from_linux(ret));
            }
            match req {
                0xc020_6911 => {
                    let flags = u16::from_ne_bytes([linux_ifr[16], linux_ifr[17]]);
                    darwin_ifr[16..18].copy_from_slice(&linux_iff_to_darwin_u16(flags).to_ne_bytes());
                }
                0xc020_6921 | 0xc020_6922 | 0xc020_6923 | 0xc020_6925 => {
                    darwin_ifr[16] = 16; // sa_len
                    let fam = u16::from_ne_bytes([linux_ifr[16], linux_ifr[17]]);
                    darwin_ifr[17] = linux_family_to_darwin(fam);
                    darwin_ifr[18..32].copy_from_slice(&linux_ifr[18..32]);
                }
                0xc020_6933 => {
                    darwin_ifr[16..20].copy_from_slice(&linux_ifr[16..20]);
                }
                _ => unreachable!(),
            }
            Some(SyscallResult::BsdOk { rax: 0, rdx: None })
        }
        _ => None,
    }
}

fn format_u64(mut v: u64, out: &mut [u8]) -> usize {
    if v == 0 {
        if !out.is_empty() {
            out[0] = b'0';
            return 1;
        }
        return 0;
    }
    let mut tmp = [0u8; 20];
    let mut i = 0;
    while v > 0 {
        tmp[i] = b'0' + (v % 10) as u8;
        v /= 10;
        i += 1;
    }
    let n = i.min(out.len());
    for j in 0..n {
        out[j] = tmp[i - 1 - j];
    }
    n
}

fn format_trace(buf: &mut [u8; 160], call: DarwinSyscall, _args: [u64; 6], res: SyscallResult) -> usize {
    let mut pos = 0usize;
    let mut push = |s: &[u8]| {
        let take = s.len().min(buf.len().saturating_sub(pos));
        buf[pos..pos + take].copy_from_slice(&s[..take]);
        pos += take;
    };
    push(b"[macrun-sys] ");
    let mut num_buf = [0u8; 24];
    match call {
        DarwinSyscall::Unix(n) => {
            push(b"BSD#");
            let l = format_u64(n as u64, &mut num_buf);
            push(&num_buf[..l]);
        }
        DarwinSyscall::Mach(n) => {
            push(b"MACH#");
            let l = format_u64(n as u64, &mut num_buf);
            push(&num_buf[..l]);
        }
        DarwinSyscall::Mdep(n) => {
            push(b"MDEP#");
            let l = format_u64(n as u64, &mut num_buf);
            push(&num_buf[..l]);
        }
        DarwinSyscall::Diag(n) => {
            push(b"DIAG#");
            let l = format_u64(n as u64, &mut num_buf);
            push(&num_buf[..l]);
        }
        DarwinSyscall::Unknown(n) => {
            push(b"UNK#");
            let l = format_u64(n, &mut num_buf);
            push(&num_buf[..l]);
        }
    }
    match res {
        SyscallResult::BsdOk { rax, .. } => {
            push(b" -> OK(");
            let l = format_u64(rax, &mut num_buf);
            push(&num_buf[..l]);
            push(b")\n");
        }
        SyscallResult::BsdErr(e) => {
            push(b" -> ERR(");
            let l = format_u64(e as u64, &mut num_buf);
            push(&num_buf[..l]);
            push(b")\n");
        }
        SyscallResult::Raw(r) => {
            push(b" -> RAW(");
            if r < 0 {
                push(b"-");
                let l = format_u64(r.unsigned_abs(), &mut num_buf);
                push(&num_buf[..l]);
            } else {
                let l = format_u64(r as u64, &mut num_buf);
                push(&num_buf[..l]);
            }
            push(b")\n");
        }
    }
    pos
}

#[cfg(test)]
mod tests {
    use super::*;
    use darwin_abi::flags::{DARWIN_F_UNLCK, DARWIN_F_WRLCK};
    use std::os::fd::AsRawFd;

    #[test]
    fn fcntl_flock_and_advisory_cmds() {
        let path = std::env::temp_dir().join(format!("macrun_flock_test_{}", std::process::id()));
        let file = std::fs::OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(true)
            .open(&path)
            .expect("open temp lock file");
        let fd = file.as_raw_fd() as u64;

        let mut fl = DarwinFlock {
            l_start: 0,
            l_len: 0,
            l_pid: 0,
            l_type: DARWIN_F_WRLCK,
            l_whence: 0, // SEEK_SET
        };
        let r = dispatch_bsd(
            bsd::SYS_FCNTL,
            [fd, DARWIN_F_SETLK as u64, (&raw mut fl) as u64, 0, 0, 0],
        );
        assert!(matches!(r, SyscallResult::BsdOk { rax: 0, .. }), "F_SETLK write failed: {r:?}");

        let mut q = DarwinFlock {
            l_start: 0,
            l_len: 0,
            l_pid: 0,
            l_type: DARWIN_F_WRLCK,
            l_whence: 0,
        };
        let r = dispatch_bsd(
            bsd::SYS_FCNTL,
            [fd, DARWIN_F_GETLK as u64, (&raw mut q) as u64, 0, 0, 0],
        );
        assert!(matches!(r, SyscallResult::BsdOk { rax: 0, .. }), "F_GETLK failed: {r:?}");
        assert_eq!(q.l_type, DARWIN_F_UNLCK);

        fl.l_type = DARWIN_F_UNLCK;
        let r = dispatch_bsd(
            bsd::SYS_FCNTL,
            [fd, DARWIN_F_SETLK as u64, (&raw mut fl) as u64, 0, 0, 0],
        );
        assert!(matches!(r, SyscallResult::BsdOk { rax: 0, .. }), "F_SETLK unlock failed: {r:?}");

        let r_nocache = dispatch_bsd(bsd::SYS_FCNTL, [fd, DARWIN_F_NOCACHE as u64, 1, 0, 0, 0]);
        assert!(matches!(r_nocache, SyscallResult::BsdOk { rax: 0, .. }));
        let r_fsync = dispatch_bsd(bsd::SYS_FCNTL, [fd, DARWIN_F_FULLFSYNC as u64, 0, 0, 0, 0]);
        assert!(matches!(r_fsync, SyscallResult::BsdOk { rax: 0, .. }));

        drop(file);
        let _ = std::fs::remove_file(&path);
    }
}
