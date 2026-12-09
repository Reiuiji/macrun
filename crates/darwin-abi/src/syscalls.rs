//! Darwin syscall class encoding, BSD syscall numbers, Mach traps, and MDEP calls.
//!
//! Architecture note:
//! - On x86_64 macOS, `rax` encodes `(class << 24) | number`:
//!   - class 1 (`0x0100_0000`): Mach traps
//!   - class 2 (`0x0200_0000`): BSD/Unix syscalls
//!   - class 3 (`0x0300_0000`): Machine-dependent (MDEP) calls (e.g. TSD base)
//! - On arm64 macOS, `x16` holds a signed syscall number:
//!   - positive `n`: BSD syscall `n`
//!   - negative `-n`: Mach trap `n`
//!   - `0x8000_0000 + n`: MDEP calls
//!
//! Both decode cleanly into `DarwinSyscall` so `darwin-sys` is 100% arch-independent!

pub const SYSCALL_CLASS_SHIFT: u32 = 24;
pub const SYSCALL_CLASS_MASK: u64 = 0xff << SYSCALL_CLASS_SHIFT;
pub const SYSCALL_NUMBER_MASK: u64 = 0x00ff_ffff;

pub const SYSCALL_CLASS_NONE: u32 = 0;
pub const SYSCALL_CLASS_MACH: u32 = 1;
pub const SYSCALL_CLASS_UNIX: u32 = 2;
pub const SYSCALL_CLASS_MDEP: u32 = 3;
pub const SYSCALL_CLASS_DIAG: u32 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DarwinSyscall {
    Unix(u32),
    Mach(u32),
    Mdep(u32),
    Diag(u32),
    Unknown(u64),
}

impl DarwinSyscall {
    /// Decode x86_64 macOS `rax` syscall number.
    pub fn from_x86_64(rax: u64) -> Self {
        let class = ((rax & SYSCALL_CLASS_MASK) >> SYSCALL_CLASS_SHIFT) as u32;
        let num = (rax & SYSCALL_NUMBER_MASK) as u32;
        match class {
            SYSCALL_CLASS_MACH => DarwinSyscall::Mach(num),
            SYSCALL_CLASS_UNIX => DarwinSyscall::Unix(num),
            SYSCALL_CLASS_MDEP => DarwinSyscall::Mdep(num),
            SYSCALL_CLASS_DIAG => DarwinSyscall::Diag(num),
            _ => DarwinSyscall::Unknown(rax),
        }
    }

    /// Decode arm64 macOS `x16` syscall number.
    pub fn from_arm64(x16: i64) -> Self {
        if x16 < 0 {
            DarwinSyscall::Mach((-x16) as u32)
        } else if (x16 as u64) >= 0x8000_0000 {
            DarwinSyscall::Mdep(((x16 as u64) - 0x8000_0000) as u32)
        } else {
            DarwinSyscall::Unix(x16 as u32)
        }
    }
}

// Darwin BSD (Unix) syscall numbers (shared across x86_64 and arm64)
pub mod bsd {
    pub const SYS_EXIT: u32 = 1;
    pub const SYS_FORK: u32 = 2;
    pub const SYS_READ: u32 = 3;
    pub const SYS_WRITE: u32 = 4;
    pub const SYS_OPEN: u32 = 5;
    pub const SYS_CLOSE: u32 = 6;
    pub const SYS_WAIT4: u32 = 7;
    pub const SYS_LINK: u32 = 9;
    pub const SYS_UNLINK: u32 = 10;
    pub const SYS_CHDIR: u32 = 12;
    pub const SYS_FCHDIR: u32 = 13;
    pub const SYS_CHMOD: u32 = 15;
    pub const SYS_GETPID: u32 = 20;
    pub const SYS_GETUID: u32 = 24;
    pub const SYS_GETEUID: u32 = 25;
    pub const SYS_ACCESS: u32 = 33;
    pub const SYS_KILL: u32 = 37;
    pub const SYS_GETPPID: u32 = 39;
    pub const SYS_DUP: u32 = 41;
    pub const SYS_PIPE: u32 = 42;
    pub const SYS_GETEGID: u32 = 43;
    pub const SYS_SIGACTION: u32 = 46;
    pub const SYS_GETGID: u32 = 47;
    pub const SYS_SIGPROCMASK: u32 = 48;
    pub const SYS_IOCTL: u32 = 54;
    pub const SYS_SYMLINK: u32 = 57;
    pub const SYS_READLINK: u32 = 58;
    pub const SYS_UMASK: u32 = 60;
    pub const SYS_MUNMAP: u32 = 73;
    pub const SYS_MPROTECT: u32 = 74;
    pub const SYS_MADVISE: u32 = 75;
    pub const SYS_DUP2: u32 = 90;
    pub const SYS_FCNTL: u32 = 92;
    pub const SYS_FSYNC: u32 = 95;
    pub const SYS_GETTIMEOFDAY: u32 = 116;
    pub const SYS_READV: u32 = 120;
    pub const SYS_WRITEV: u32 = 121;
    pub const SYS_RENAME: u32 = 128;
    pub const SYS_MKDIR: u32 = 136;
    pub const SYS_RMDIR: u32 = 137;
    pub const SYS_PREAD: u32 = 153;
    pub const SYS_PWRITE: u32 = 154;
    pub const SYS_CSOPS: u32 = 169;
    pub const SYS_MMAP: u32 = 197;
    pub const SYS_LSEEK: u32 = 199;
    pub const SYS_TRUNCATE: u32 = 200;
    pub const SYS_FTRUNCATE: u32 = 201;
    pub const SYS_SYSCTL: u32 = 202;
    pub const SYS_SYSCTLBYNAME: u32 = 274;
    pub const SYS_ISSETUGID: u32 = 327;
    pub const SYS_PROC_INFO: u32 = 336;
    pub const SYS_STAT64: u32 = 338;
    pub const SYS_FSTAT64: u32 = 339;
    pub const SYS_LSTAT64: u32 = 340;
    pub const SYS_BSDTHREAD_REGISTER: u32 = 366;
    pub const SYS_THREAD_SELFID: u32 = 372;
    pub const SYS_READ_NOCANCEL: u32 = 396;
    pub const SYS_WRITE_NOCANCEL: u32 = 397;
    pub const SYS_OPEN_NOCANCEL: u32 = 398;
    pub const SYS_CLOSE_NOCANCEL: u32 = 399;
    pub const SYS_FCNTL_NOCANCEL: u32 = 406;
    pub const SYS_PREAD_NOCANCEL: u32 = 414;
    pub const SYS_PWRITE_NOCANCEL: u32 = 415;
    pub const SYS_OPENAT: u32 = 463;
    pub const SYS_OPENAT_NOCANCEL: u32 = 464;
    pub const SYS_FACCESSAT: u32 = 466;
    pub const SYS_FSTATAT64: u32 = 470;
    pub const SYS_UNLINKAT: u32 = 472;
    pub const SYS_READLINKAT: u32 = 473;
    pub const SYS_MKDIRAT: u32 = 475;
    pub const SYS_GETENTROPY: u32 = 500;
}

// Darwin Mach trap numbers
pub mod mach {
    pub const TRAP_VM_ALLOCATE: u32 = 10;
    pub const TRAP_VM_DEALLOCATE: u32 = 12;
    pub const TRAP_VM_PROTECT: u32 = 14;
    pub const TRAP_MACH_REPLY_PORT: u32 = 26;
    pub const TRAP_THREAD_SELF: u32 = 27;
    pub const TRAP_TASK_SELF: u32 = 28;
    pub const TRAP_HOST_SELF: u32 = 29;
    pub const TRAP_MACH_MSG: u32 = 31;
    pub const TRAP_MACH_MSG_OVERWRITE: u32 = 32;
    pub const TRAP_SEMAPHORE_SIGNAL: u32 = 33;
    pub const TRAP_SEMAPHORE_WAIT: u32 = 36;
    pub const TRAP_PID_FOR_TASK: u32 = 45;
    pub const TRAP_MACH_TIMEBASE_INFO: u32 = 89;
    pub const TRAP_MACH_WAIT_UNTIL: u32 = 90;

    pub const KERN_SUCCESS: i32 = 0;
    pub const KERN_INVALID_ADDRESS: i32 = 1;
    pub const KERN_PROTECTION_FAILURE: i32 = 2;
    pub const KERN_NO_SPACE: i32 = 3;
    pub const KERN_INVALID_ARGUMENT: i32 = 4;
    pub const KERN_FAILURE: i32 = 5;
}

// Machine-dependent (MDEP) calls
pub mod mdep {
    pub const THREAD_SET_TSD_BASE: u32 = 3;
}

// sysctl MIB top-level constants
pub mod sysctl {
    pub const CTL_KERN: i32 = 1;
    pub const CTL_VM: i32 = 2;
    pub const CTL_HW: i32 = 6;
    pub const CTL_MACHDEP: i32 = 7;

    pub const KERN_OSTYPE: i32 = 1;
    pub const KERN_OSRELEASE: i32 = 2;
    pub const KERN_OSREV: i32 = 3;
    pub const KERN_VERSION: i32 = 4;
    pub const KERN_ARGMAX: i32 = 8;
    pub const KERN_HOSTNAME: i32 = 10;
    pub const KERN_OSVERSION: i32 = 65;

    pub const HW_MACHINE: i32 = 1;
    pub const HW_MODEL: i32 = 2;
    pub const HW_NCPU: i32 = 3;
    pub const HW_BYTEORDER: i32 = 4;
    pub const HW_PHYSMEM: i32 = 5;
    pub const HW_PAGESIZE: i32 = 7;
    pub const HW_MEMSIZE: i32 = 24;
    pub const HW_AVAILCPU: i32 = 25;
}
