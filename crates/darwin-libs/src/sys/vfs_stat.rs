use super::*;

// ============================================================================
// Darwin `statfs$INODE64`, `passwd`, `getrlimit`, `xattr`, `getifaddrs`, VFS paths
// ============================================================================

pub(crate) fn fill_darwin_statfs64(buf: *mut u8, lvfs: Option<&LinuxStatvfs>) {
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

pub(crate) extern "C" fn darwin_statfs_inode64(path: *const c_char, buf: *mut u8) -> c_int {
    let mut lvfs = LinuxStatvfs::default();
    let rc = with_vfs_path(path, |p| unsafe { statvfs(p, &raw mut lvfs) });
    if rc < 0 {
        sync_errno_from_host();
        return -1;
    }
    fill_darwin_statfs64(buf, Some(&lvfs));
    0
}

pub(crate) extern "C" fn darwin_fstatfs_inode64(fd: c_int, buf: *mut u8) -> c_int {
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
pub(crate) struct DarwinPasswd {
    pub(crate) pw_name: *const c_char,
    pub(crate) pw_passwd: *const c_char,
    pub(crate) pw_uid: c_uint,
    pub(crate) pw_gid: c_uint,
    pub(crate) pw_change: i64,
    pub(crate) pw_class: *const c_char,
    pub(crate) pw_gecos: *const c_char,
    pub(crate) pw_dir: *const c_char,
    pub(crate) pw_shell: *const c_char,
    pub(crate) pw_expire: i64,
}

pub(crate) fn fill_darwin_passwd(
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

pub(crate) extern "C" fn darwin_getpwuid_r(
    uid: c_uint,
    pwd: *mut DarwinPasswd,
    buf: *mut c_char,
    bufsize: usize,
    result: *mut *mut DarwinPasswd,
) -> c_int {
    fill_darwin_passwd(uid, pwd, buf, bufsize, result)
}

pub(crate) extern "C" fn darwin_getpwnam_r(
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

pub(crate) extern "C" fn darwin_getpwnam(name: *const c_char) -> *mut DarwinPasswd {
    thread_local! {
        static PW_STATE: std::cell::RefCell<(DarwinPasswd, [u8; 512])> = std::cell::RefCell::new((
            DarwinPasswd {
                pw_name: core::ptr::null(),
                pw_passwd: core::ptr::null(),
                pw_uid: 0,
                pw_gid: 0,
                pw_change: 0,
                pw_class: core::ptr::null(),
                pw_gecos: core::ptr::null(),
                pw_dir: core::ptr::null(),
                pw_shell: core::ptr::null(),
                pw_expire: 0,
            },
            [0u8; 512],
        ));
    }
    if name.is_null() {
        return core::ptr::null_mut();
    }
    PW_STATE.with(|cell| {
        let mut st = cell.borrow_mut();
        let (pwd, buf) = &mut *st;
        let mut res: *mut DarwinPasswd = core::ptr::null_mut();
        let rc = darwin_getpwnam_r(
            name,
            pwd as *mut DarwinPasswd,
            buf.as_mut_ptr() as *mut c_char,
            buf.len(),
            &raw mut res,
        );
        if rc == 0 && !res.is_null() {
            res
        } else {
            core::ptr::null_mut()
        }
    })
}

pub(crate) extern "C" fn darwin_getgrgid_r(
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

pub(crate) extern "C" fn darwin_getrlimit(resource: c_int, rlp: *mut LinuxRlimit) -> c_int {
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

pub(crate) extern "C" fn darwin_xattr_not_supported() -> isize {
    set_darwin_errno(93); // Darwin ENOATTR
    -1
}

pub(crate) extern "C" fn darwin_remove(path: *const c_char) -> c_int {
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

pub(crate) extern "C" fn darwin_chown(path: *const c_char, owner: c_uint, group: c_uint) -> c_int {
    if reject_if_ro(path) {
        return -1;
    }
    check_host_rc(with_vfs_path(path, |p| unsafe { chown(p, owner, group) }))
}

pub(crate) extern "C" fn darwin_utimes(path: *const c_char, times: *const c_void) -> c_int {
    if reject_if_ro(path) {
        return -1;
    }
    check_host_rc(with_vfs_path(path, |p| unsafe { utimes(p, times) }))
}

pub(crate) extern "C" fn darwin_utime(path: *const c_char, times: *const c_void) -> c_int {
    if reject_if_ro(path) {
        return -1;
    }
    check_host_rc(with_vfs_path(path, |p| unsafe { utime(p, times) }))
}

pub(crate) extern "C" fn darwin_ftok(path: *const c_char, id: c_int) -> c_long {
    let rc = with_vfs_path(path, |p| unsafe { ftok(p, id) });
    if rc < 0 {
        sync_errno_from_host();
    }
    rc
}

pub(crate) extern "C" fn darwin_pathconf(path: *const c_char, name: c_int) -> c_long {
    let rc = with_vfs_path(path, |p| unsafe { pathconf(p, name) });
    if rc < 0 {
        sync_errno_from_host();
    }
    rc
}

pub(crate) extern "C" fn darwin_renamex_np(old: *const c_char, new: *const c_char, _flags: c_uint) -> c_int {
    darwin_rename(old, new)
}

pub(crate) extern "C" fn darwin_renameatx_np(
    _oldfd: c_int,
    old: *const c_char,
    _newfd: c_int,
    new: *const c_char,
    _flags: c_uint,
) -> c_int {
    darwin_rename(old, new)
}

#[inline]
pub(crate) fn set_io_errno(err: &std::io::Error) {
    set_darwin_errno(linux_to_darwin_errno(err.raw_os_error().unwrap_or(5)));
}

#[inline]
pub(crate) fn c_path_to_path<'a>(p: *const c_char) -> &'a std::path::Path {
    use std::os::unix::ffi::OsStrExt;
    let bytes = unsafe { CStr::from_ptr(p) }.to_bytes();
    std::path::Path::new(std::ffi::OsStr::from_bytes(bytes))
}

#[inline]
pub(crate) fn is_at_fdcwd(dirfd: c_int) -> bool {
    dirfd == -2 || dirfd == -100
}

pub(crate) fn write_all_fd(fd: c_int, mut buf: &[u8]) -> c_int {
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

pub(crate) fn copy_fd_contents(from_fd: c_int, to_fd: c_int) -> c_int {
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

pub(crate) extern "C" fn darwin_clonefile(src: *const c_char, dst: *const c_char, flags: u32) -> c_int {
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

pub(crate) extern "C" fn darwin_clonefileat(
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

pub(crate) extern "C" fn darwin_fclonefileat(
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

pub(crate) extern "C" fn darwin_fcopyfile(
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

pub(crate) extern "C" fn darwin_copyfile(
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

pub(crate) extern "C" fn darwin_copyfile_state_alloc() -> *mut c_void {
    Box::into_raw(Box::new([0u64; 8])) as *mut c_void
}

pub(crate) extern "C" fn darwin_copyfile_state_free(state: *mut c_void) -> c_int {
    if !state.is_null() {
        unsafe { drop(Box::from_raw(state as *mut [u64; 8])) };
    }
    0
}

pub(crate) static ATOMIC_FALLBACK_LOCK: Mutex<()> = Mutex::new(());

pub(crate) extern "C" fn darwin_atomic_load(size: usize, src: *const u8, dest: *mut u8, _model: c_int) {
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

pub(crate) extern "C" fn darwin_atomic_store(size: usize, dest: *mut u8, src: *const u8, _model: c_int) {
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

pub(crate) extern "C" fn darwin_uuid_generate(out: *mut u8) {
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

pub(crate) extern "C" fn darwin_devname(_dev: i32, _ftype: u16) -> *const c_char {
    c"null".as_ptr()
}

thread_local! {
    pub(crate) static FGETLN_BUF: Cell<(*mut c_char, usize)> = const { Cell::new((core::ptr::null_mut(), 0)) };
}

pub(crate) extern "C" fn darwin_fgetln(stream: *mut c_void, len: *mut usize) -> *mut c_char {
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

pub(crate) extern "C" fn darwin_fsctl(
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
pub(crate) struct MachLoadCommand {
    pub(crate) cmd: u32,
    pub(crate) cmdsize: u32,
}

#[repr(C)]
pub(crate) struct MachSegmentCommand64 {
    pub(crate) cmd: u32,
    pub(crate) cmdsize: u32,
    pub(crate) segname: [u8; 16],
    pub(crate) vmaddr: u64,
    pub(crate) vmsize: u64,
    pub(crate) fileoff: u64,
    pub(crate) filesize: u64,
    pub(crate) maxprot: i32,
    pub(crate) initprot: i32,
    pub(crate) nsects: u32,
    pub(crate) flags: u32,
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

pub(crate) fn fixed_name_eq(field: &[u8; 16], target: *const c_char) -> bool {
    if target.is_null() {
        return false;
    }
    let rhs = unsafe { CStr::from_ptr(target) }.to_bytes();
    let end = field.iter().position(|&b| b == 0).unwrap_or(16);
    let lhs = &field[..end];
    lhs == rhs || (rhs.len() > 16 && lhs == &rhs[..16])
}

pub(crate) unsafe fn find_sect_64(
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

pub(crate) extern "C" fn darwin_getsectbynamefromheader_64(
    mhp: *const MachHeader64,
    segname: *const c_char,
    sectname: *const c_char,
) -> *const MachSection64 {
    unsafe { find_sect_64(mhp, segname, sectname) }
        .map(|(s, _)| s)
        .unwrap_or(core::ptr::null())
}

pub(crate) extern "C" fn darwin_getsectiondata(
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
