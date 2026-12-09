//! Darwin struct stat64 (INODE64) and Linux x86_64 struct stat translations.

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct Timespec {
    pub tv_sec: i64,
    pub tv_nsec: i64,
}

/// macOS 64-bit `struct stat` (with `_DARWIN_FEATURE_64_BIT_INODE`, 144 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct DarwinStat64 {
    pub st_dev: i32,
    pub st_mode: u16,
    pub st_nlink: u16,
    pub st_ino: u64,
    pub st_uid: u32,
    pub st_gid: u32,
    pub st_rdev: i32,
    pub _pad0: i32,
    pub st_atimespec: Timespec,
    pub st_mtimespec: Timespec,
    pub st_ctimespec: Timespec,
    pub st_birthtimespec: Timespec,
    pub st_size: i64,
    pub st_blocks: i64,
    pub st_blksize: i32,
    pub st_flags: u32,
    pub st_gen: u32,
    pub st_lspare: i32,
    pub st_qspare: [i64; 2],
}

/// Linux x86_64 kernel `struct stat` (144 bytes).
#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct LinuxStatX86_64 {
    pub st_dev: u64,
    pub st_ino: u64,
    pub st_nlink: u64,
    pub st_mode: u32,
    pub st_uid: u32,
    pub st_gid: u32,
    pub _pad0: i32,
    pub st_rdev: u64,
    pub st_size: i64,
    pub st_blksize: i64,
    pub st_blocks: i64,
    pub st_atime: i64,
    pub st_atime_nsec: i64,
    pub st_mtime: i64,
    pub st_mtime_nsec: i64,
    pub st_ctime: i64,
    pub st_ctime_nsec: i64,
    pub _unused: [i64; 3],
}

impl DarwinStat64 {
    pub fn from_linux(l: &LinuxStatX86_64) -> Self {
        Self {
            st_dev: l.st_dev as i32,
            st_mode: l.st_mode as u16,
            st_nlink: l.st_nlink as u16,
            st_ino: l.st_ino,
            st_uid: l.st_uid,
            st_gid: l.st_gid,
            st_rdev: l.st_rdev as i32,
            _pad0: 0,
            st_atimespec: Timespec {
                tv_sec: l.st_atime,
                tv_nsec: l.st_atime_nsec,
            },
            st_mtimespec: Timespec {
                tv_sec: l.st_mtime,
                tv_nsec: l.st_mtime_nsec,
            },
            st_ctimespec: Timespec {
                tv_sec: l.st_ctime,
                tv_nsec: l.st_ctime_nsec,
            },
            st_birthtimespec: Timespec {
                tv_sec: l.st_ctime,
                tv_nsec: l.st_ctime_nsec,
            },
            st_size: l.st_size,
            st_blocks: l.st_blocks,
            st_blksize: l.st_blksize as i32,
            st_flags: 0,
            st_gen: 0,
            st_lspare: 0,
            st_qspare: [0, 0],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::mem::size_of;

    #[test]
    fn verify_stat_struct_sizes() {
        assert_eq!(size_of::<DarwinStat64>(), 144);
        assert_eq!(size_of::<LinuxStatX86_64>(), 144);
    }
}
