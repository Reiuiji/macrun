//! Direct async-signal-safe raw Linux x86_64 syscall wrappers.

use core::arch::asm;

// Linux x86_64 syscall numbers
pub const NR_READ: u64 = 0;
pub const NR_WRITE: u64 = 1;
pub const NR_OPEN: u64 = 2;
pub const NR_CLOSE: u64 = 3;
pub const NR_STAT: u64 = 4;
pub const NR_FSTAT: u64 = 5;
pub const NR_LSTAT: u64 = 6;
pub const NR_LSEEK: u64 = 8;
pub const NR_MMAP: u64 = 9;
pub const NR_MPROTECT: u64 = 10;
pub const NR_MUNMAP: u64 = 11;
pub const NR_IOCTL: u64 = 16;
pub const NR_PREAD64: u64 = 17;
pub const NR_PWRITE64: u64 = 18;
pub const NR_READV: u64 = 19;
pub const NR_WRITEV: u64 = 20;
pub const NR_ACCESS: u64 = 21;
pub const NR_PIPE: u64 = 22;
pub const NR_MADVISE: u64 = 28;
pub const NR_DUP: u64 = 32;
pub const NR_DUP2: u64 = 33;
pub const NR_GETPID: u64 = 39;
pub const NR_EXIT: u64 = 60;
pub const NR_KILL: u64 = 62;
pub const NR_FCNTL: u64 = 72;
pub const NR_FSYNC: u64 = 74;
pub const NR_TRUNCATE: u64 = 76;
pub const NR_FTRUNCATE: u64 = 77;
pub const NR_GETCWD: u64 = 79;
pub const NR_CHDIR: u64 = 80;
pub const NR_FCHDIR: u64 = 81;
pub const NR_RENAME: u64 = 82;
pub const NR_MKDIR: u64 = 83;
pub const NR_RMDIR: u64 = 84;
pub const NR_LINK: u64 = 86;
pub const NR_UNLINK: u64 = 87;
pub const NR_SYMLINK: u64 = 88;
pub const NR_READLINK: u64 = 89;
pub const NR_CHMOD: u64 = 90;
pub const NR_UMASK: u64 = 95;
pub const NR_GETTIMEOFDAY: u64 = 96;
pub const NR_GETUID: u64 = 102;
pub const NR_GETGID: u64 = 104;
pub const NR_GETEUID: u64 = 107;
pub const NR_GETEGID: u64 = 108;
pub const NR_GETPPID: u64 = 110;
pub const NR_ARCH_PRCTL: u64 = 158;
pub const NR_GETTID: u64 = 186;
pub const NR_GETDENTS64: u64 = 217;
pub const NR_CLOCK_GETTIME: u64 = 228;
pub const NR_EXIT_GROUP: u64 = 231;
pub const NR_OPENAT: u64 = 257;
pub const NR_MKDIRAT: u64 = 258;
pub const NR_NEWFSTATAT: u64 = 262;
pub const NR_UNLINKAT: u64 = 263;
pub const NR_READLINKAT: u64 = 267;
pub const NR_FACCESSAT: u64 = 269;
pub const NR_GETRANDOM: u64 = 318;

pub const ARCH_SET_GS: u64 = 0x1001;
pub const ARCH_SET_FS: u64 = 0x1002;
pub const ARCH_GET_FS: u64 = 0x1003;
pub const ARCH_GET_GS: u64 = 0x1004;

/// Perform a raw 6-argument Linux x86_64 syscall.
#[inline(never)]
pub unsafe fn raw_syscall6(
    nr: u64,
    a0: u64,
    a1: u64,
    a2: u64,
    a3: u64,
    a4: u64,
    a5: u64,
) -> i64 {
    let ret: i64;
    unsafe {
        asm!(
            "syscall",
            inlateout("rax") nr as i64 => ret,
            in("rdi") a0,
            in("rsi") a1,
            in("rdx") a2,
            in("r10") a3,
            in("r8") a4,
            in("r9") a5,
            lateout("rcx") _,
            lateout("r11") _,
            options(nostack)
        );
    }
    ret
}

#[inline]
pub unsafe fn raw_syscall0(nr: u64) -> i64 {
    unsafe { raw_syscall6(nr, 0, 0, 0, 0, 0, 0) }
}

#[inline]
pub unsafe fn raw_syscall1(nr: u64, a0: u64) -> i64 {
    unsafe { raw_syscall6(nr, a0, 0, 0, 0, 0, 0) }
}

#[inline]
pub unsafe fn raw_syscall2(nr: u64, a0: u64, a1: u64) -> i64 {
    unsafe { raw_syscall6(nr, a0, a1, 0, 0, 0, 0) }
}

#[inline]
pub unsafe fn raw_syscall3(nr: u64, a0: u64, a1: u64, a2: u64) -> i64 {
    unsafe { raw_syscall6(nr, a0, a1, a2, 0, 0, 0) }
}

#[inline]
pub unsafe fn raw_syscall4(nr: u64, a0: u64, a1: u64, a2: u64, a3: u64) -> i64 {
    unsafe { raw_syscall6(nr, a0, a1, a2, a3, 0, 0) }
}

/// Convert raw Linux syscall return (`-4095..=-1` -> `Err(positive_linux_errno)`) to `Result<u64, i32>`.
#[inline]
pub fn decode_linux_ret(ret: i64) -> Result<u64, i32> {
    if (-4095..0).contains(&ret) {
        Err((-ret) as i32)
    } else {
        Ok(ret as u64)
    }
}
