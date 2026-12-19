//! Flag translations between Darwin (macOS) and Linux (x86_64).

// Darwin open(2) flags
pub const DARWIN_O_RDONLY: i32 = 0x0000;
pub const DARWIN_O_WRONLY: i32 = 0x0001;
pub const DARWIN_O_RDWR: i32 = 0x0002;
pub const DARWIN_O_ACCMODE: i32 = 0x0003;
pub const DARWIN_O_NONBLOCK: i32 = 0x0004;
pub const DARWIN_O_APPEND: i32 = 0x0008;
pub const DARWIN_O_NOFOLLOW: i32 = 0x0100;
pub const DARWIN_O_CREAT: i32 = 0x0200;
pub const DARWIN_O_TRUNC: i32 = 0x0400;
pub const DARWIN_O_EXCL: i32 = 0x0800;
pub const DARWIN_O_NOCTTY: i32 = 0x20000;
pub const DARWIN_O_DIRECTORY: i32 = 0x100000;
pub const DARWIN_O_SYMLINK: i32 = 0x200000;
pub const DARWIN_O_CLOEXEC: i32 = 0x1000000;

// Linux x86_64 open(2) flags
pub const LINUX_O_CREAT: i32 = 0o0000100;
pub const LINUX_O_EXCL: i32 = 0o0000200;
pub const LINUX_O_NOCTTY: i32 = 0o0000400;
pub const LINUX_O_TRUNC: i32 = 0o0001000;
pub const LINUX_O_APPEND: i32 = 0o0002000;
pub const LINUX_O_NONBLOCK: i32 = 0o0004000;
pub const LINUX_O_DIRECTORY: i32 = 0o0200000;
pub const LINUX_O_NOFOLLOW: i32 = 0o0400000;
pub const LINUX_O_CLOEXEC: i32 = 0o2000000;

pub fn darwin_to_linux_open_flags(dflags: i32) -> i32 {
    let mut lflags = dflags & DARWIN_O_ACCMODE;
    if (dflags & DARWIN_O_NONBLOCK) != 0 {
        lflags |= LINUX_O_NONBLOCK;
    }
    if (dflags & DARWIN_O_APPEND) != 0 {
        lflags |= LINUX_O_APPEND;
    }
    if (dflags & DARWIN_O_NOFOLLOW) != 0 {
        lflags |= LINUX_O_NOFOLLOW;
    }
    if (dflags & DARWIN_O_CREAT) != 0 {
        lflags |= LINUX_O_CREAT;
    }
    if (dflags & DARWIN_O_TRUNC) != 0 {
        lflags |= LINUX_O_TRUNC;
    }
    if (dflags & DARWIN_O_EXCL) != 0 {
        lflags |= LINUX_O_EXCL;
    }
    if (dflags & DARWIN_O_NOCTTY) != 0 {
        lflags |= LINUX_O_NOCTTY;
    }
    if (dflags & DARWIN_O_DIRECTORY) != 0 {
        lflags |= LINUX_O_DIRECTORY;
    }
    if (dflags & DARWIN_O_CLOEXEC) != 0 {
        lflags |= LINUX_O_CLOEXEC;
    }
    lflags
}

pub fn linux_to_darwin_open_flags(lflags: i32) -> i32 {
    let mut dflags = lflags & DARWIN_O_ACCMODE;
    if (lflags & LINUX_O_NONBLOCK) != 0 {
        dflags |= DARWIN_O_NONBLOCK;
    }
    if (lflags & LINUX_O_APPEND) != 0 {
        dflags |= DARWIN_O_APPEND;
    }
    if (lflags & LINUX_O_NOFOLLOW) != 0 {
        dflags |= DARWIN_O_NOFOLLOW;
    }
    if (lflags & LINUX_O_CREAT) != 0 {
        dflags |= DARWIN_O_CREAT;
    }
    if (lflags & LINUX_O_TRUNC) != 0 {
        dflags |= DARWIN_O_TRUNC;
    }
    if (lflags & LINUX_O_EXCL) != 0 {
        dflags |= DARWIN_O_EXCL;
    }
    if (lflags & LINUX_O_NOCTTY) != 0 {
        dflags |= DARWIN_O_NOCTTY;
    }
    if (lflags & LINUX_O_DIRECTORY) != 0 {
        dflags |= DARWIN_O_DIRECTORY;
    }
    if (lflags & LINUX_O_CLOEXEC) != 0 {
        dflags |= DARWIN_O_CLOEXEC;
    }
    dflags
}

// Darwin mmap flags
pub const DARWIN_MAP_SHARED: i32 = 0x0001;
pub const DARWIN_MAP_PRIVATE: i32 = 0x0002;
pub const DARWIN_MAP_FIXED: i32 = 0x0010;
pub const DARWIN_MAP_JIT: i32 = 0x0800;
pub const DARWIN_MAP_ANON: i32 = 0x1000;

// Linux mmap flags
pub const LINUX_MAP_SHARED: i32 = 0x01;
pub const LINUX_MAP_PRIVATE: i32 = 0x02;
pub const LINUX_MAP_FIXED: i32 = 0x10;
pub const LINUX_MAP_ANONYMOUS: i32 = 0x20;

pub fn darwin_to_linux_mmap_flags(dflags: i32) -> i32 {
    let mut lflags = 0;
    if (dflags & DARWIN_MAP_SHARED) != 0 {
        lflags |= LINUX_MAP_SHARED;
    }
    if (dflags & DARWIN_MAP_PRIVATE) != 0 {
        lflags |= LINUX_MAP_PRIVATE;
    }
    if (dflags & DARWIN_MAP_FIXED) != 0 {
        lflags |= LINUX_MAP_FIXED;
    }
    if (dflags & DARWIN_MAP_ANON) != 0 {
        lflags |= LINUX_MAP_ANONYMOUS;
    }
    lflags
}

// Darwin AT_FDCWD
pub const DARWIN_AT_FDCWD: i32 = -2;
pub const LINUX_AT_FDCWD: i32 = -100;

pub fn darwin_to_linux_at_fd(fd: i32) -> i32 {
    if fd == DARWIN_AT_FDCWD {
        LINUX_AT_FDCWD
    } else {
        fd
    }
}

// Darwin fcntl commands
pub const DARWIN_F_DUPFD: i32 = 0;
pub const DARWIN_F_GETFD: i32 = 1;
pub const DARWIN_F_SETFD: i32 = 2;
pub const DARWIN_F_GETFL: i32 = 3;
pub const DARWIN_F_SETFL: i32 = 4;
pub const DARWIN_F_GETLK: i32 = 7;
pub const DARWIN_F_SETLK: i32 = 8;
pub const DARWIN_F_SETLKW: i32 = 9;
pub const DARWIN_F_RDADVISE: i32 = 44;
pub const DARWIN_F_RDAHEAD: i32 = 45;
pub const DARWIN_F_NOCACHE: i32 = 48;
pub const DARWIN_F_GETPATH: i32 = 50;
pub const DARWIN_F_FULLFSYNC: i32 = 51;
pub const DARWIN_F_GLOBAL_NOCACHE: i32 = 55;
pub const DARWIN_F_DUPFD_CLOEXEC: i32 = 67;
pub const DARWIN_F_OFD_SETLK: i32 = 90;
pub const DARWIN_F_OFD_SETLKW: i32 = 91;
pub const DARWIN_F_OFD_GETLK: i32 = 92;

// Darwin / Linux flock lock types
pub const DARWIN_F_RDLCK: i16 = 1;
pub const DARWIN_F_UNLCK: i16 = 2;
pub const DARWIN_F_WRLCK: i16 = 3;
pub const LINUX_F_RDLCK: i16 = 0;
pub const LINUX_F_WRLCK: i16 = 1;
pub const LINUX_F_UNLCK: i16 = 2;

pub fn darwin_to_linux_flock_type(t: i16) -> Option<i16> {
    match t {
        DARWIN_F_RDLCK => Some(LINUX_F_RDLCK),
        DARWIN_F_UNLCK => Some(LINUX_F_UNLCK),
        DARWIN_F_WRLCK => Some(LINUX_F_WRLCK),
        _ => None,
    }
}

pub fn linux_to_darwin_flock_type(t: i16) -> i16 {
    match t {
        LINUX_F_RDLCK => DARWIN_F_RDLCK,
        LINUX_F_WRLCK => DARWIN_F_WRLCK,
        LINUX_F_UNLCK => DARWIN_F_UNLCK,
        other => other,
    }
}

/// Darwin `struct flock` (24 bytes on x86_64/arm64).
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct DarwinFlock {
    pub l_start: i64,
    pub l_len: i64,
    pub l_pid: i32,
    pub l_type: i16,
    pub l_whence: i16,
}

/// Linux x86_64 `struct flock` (32 bytes).
#[repr(C)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct LinuxFlock {
    pub l_type: i16,
    pub l_whence: i16,
    pub l_start: i64,
    pub l_len: i64,
    pub l_pid: i32,
}

const _: () = {
    assert!(core::mem::size_of::<DarwinFlock>() == 24);
    assert!(core::mem::size_of::<LinuxFlock>() == 32);
    assert!(core::mem::offset_of!(DarwinFlock, l_start) == 0);
    assert!(core::mem::offset_of!(DarwinFlock, l_len) == 8);
    assert!(core::mem::offset_of!(DarwinFlock, l_pid) == 16);
    assert!(core::mem::offset_of!(DarwinFlock, l_type) == 20);
    assert!(core::mem::offset_of!(DarwinFlock, l_whence) == 22);
    assert!(core::mem::offset_of!(LinuxFlock, l_type) == 0);
    assert!(core::mem::offset_of!(LinuxFlock, l_whence) == 2);
    assert!(core::mem::offset_of!(LinuxFlock, l_start) == 8);
    assert!(core::mem::offset_of!(LinuxFlock, l_len) == 16);
    assert!(core::mem::offset_of!(LinuxFlock, l_pid) == 24);
};

// Darwin signals -> Linux signals
pub fn darwin_to_linux_signal(dsig: i32) -> i32 {
    match dsig {
        1..=9 => dsig, // HUP, INT, QUIT, ILL, TRAP, ABRT, EMT->7, FPE, KILL
        10 => 7,       // SIGBUS
        11 => 11,      // SIGSEGV
        12 => 31,      // SIGSYS
        13 => 13,      // SIGPIPE
        14 => 14,      // SIGALRM
        15 => 15,      // SIGTERM
        16 => 23,      // SIGURG
        17 => 19,      // SIGSTOP
        18 => 20,      // SIGTSTP
        19 => 18,      // SIGCONT
        20 => 17,      // SIGCHLD
        21 => 21,      // SIGTTIN
        22 => 22,      // SIGTTOU
        23 => 29,      // SIGIO
        24 => 24,      // SIGXCPU
        25 => 25,      // SIGXFSZ
        26 => 26,      // SIGVTALRM
        27 => 27,      // SIGPROF
        28 => 28,      // SIGWINCH
        30 => 10,      // SIGUSR1
        31 => 12,      // SIGUSR2
        _ => dsig,
    }
}

// Darwin clock_gettime clock IDs
pub const DARWIN_CLOCK_REALTIME: i32 = 0;
pub const DARWIN_CLOCK_MONOTONIC_RAW: i32 = 4;
pub const DARWIN_CLOCK_MONOTONIC: i32 = 6;
pub const DARWIN_CLOCK_UPTIME_RAW: i32 = 8;
pub const DARWIN_CLOCK_PROCESS_CPUTIME_ID: i32 = 12;
pub const DARWIN_CLOCK_THREAD_CPUTIME_ID: i32 = 16;

pub fn darwin_to_linux_clock_id(dclk: i32) -> i32 {
    match dclk {
        DARWIN_CLOCK_REALTIME => 0,             // CLOCK_REALTIME
        DARWIN_CLOCK_MONOTONIC => 1,            // CLOCK_MONOTONIC
        DARWIN_CLOCK_MONOTONIC_RAW => 4,        // CLOCK_MONOTONIC_RAW
        DARWIN_CLOCK_UPTIME_RAW => 1,           // CLOCK_MONOTONIC
        DARWIN_CLOCK_PROCESS_CPUTIME_ID => 2,   // CLOCK_PROCESS_CPUTIME_ID
        DARWIN_CLOCK_THREAD_CPUTIME_ID => 3,    // CLOCK_THREAD_CPUTIME_ID
        _ => 0,
    }
}

/// Translate Darwin `_IOR`/`_IOW` `ioctl` request codes to Linux x86_64 request numbers.
pub fn darwin_to_linux_ioctl(req: u64) -> u64 {
    match (req & 0xffff_ffff) as u32 {
        0x4004_667f => 0x541B, // FIONREAD
        0x8004_667e => 0x5421, // FIONBIO
        0x8004_667d => 0x5452, // FIOASYNC
        0x2000_6601 => 0x5451, // FIOCLEX
        0x2000_6602 => 0x5450, // FIONCLEX
        0x4008_7468 => 0x5413, // TIOCGWINSZ
        0x8008_7467 => 0x5414, // TIOCSWINSZ
        0x4004_7477 => 0x540F, // TIOCGPGRP
        0x8004_7476 => 0x5410, // TIOCSPGRP
        0x4004_7473 => 0x5411, // TIOCOUTQ
        0x4004_7307 => 0x8905, // SIOCATMARK
        _ => req,
    }
}
