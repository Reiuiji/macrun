//! Darwin/macOS ABI definitions and Linux <-> Darwin translation helpers.

pub mod errno;
pub mod flags;
pub mod stat;
pub mod syscalls;

pub use errno::{darwin_to_linux_errno, linux_to_darwin_errno};
pub use flags::{
    darwin_to_linux_at_fd, darwin_to_linux_clock_id, darwin_to_linux_mmap_flags,
    darwin_to_linux_open_flags, darwin_to_linux_signal, linux_to_darwin_open_flags,
};
pub use stat::{DarwinStat64, LinuxStatX86_64, Timespec};
pub use syscalls::DarwinSyscall;
