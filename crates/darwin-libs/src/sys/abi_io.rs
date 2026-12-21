use super::*;

// ============================================================================
// Darwin ABI-translated thunks
// ============================================================================

pub(crate) extern "C" fn darwin_error() -> *mut c_int {
    DARWIN_ERRNO.with(|cell| cell.as_ptr())
}

#[cfg(target_arch = "x86_64")]
#[unsafe(naked)]
pub(crate) unsafe extern "C" fn darwin_chkstk() {
    core::arch::naked_asm!("ret");
}

#[cfg(not(target_arch = "x86_64"))]
pub(crate) extern "C" fn darwin_chkstk() {}

pub(crate) extern "C" fn darwin_stack_chk_fail() -> ! {
    darwin_dyld::crash::set_abort_reason("stack smashing detected (__stack_chk_fail)");
    eprintln!("[macrun] fatal: stack smashing detected (__stack_chk_fail)");
    std::process::abort();
}

pub(crate) extern "C" fn darwin_abort() -> ! {
    darwin_dyld::crash::set_abort_reason("abort() called");
    unsafe { abort() }
}

pub(crate) extern "C" fn darwin_bzero(s: *mut c_void, n: usize) {
    if !s.is_null() && n > 0 {
        unsafe {
            core::ptr::write_bytes(s as *mut u8, 0, n);
        }
    }
}

pub(crate) extern "C" fn darwin_memset_pattern4(b: *mut c_void, pat: *const c_void, len: usize) {
    if b.is_null() || pat.is_null() || len == 0 {
        return;
    }
    let p = unsafe { core::slice::from_raw_parts(pat as *const u8, 4) };
    let dst = unsafe { core::slice::from_raw_parts_mut(b as *mut u8, len) };
    for (i, byte) in dst.iter_mut().enumerate() {
        *byte = p[i & 3];
    }
}

pub(crate) extern "C" fn darwin_memset_pattern8(b: *mut c_void, pat: *const c_void, len: usize) {
    if b.is_null() || pat.is_null() || len == 0 {
        return;
    }
    let p = unsafe { core::slice::from_raw_parts(pat as *const u8, 8) };
    let dst = unsafe { core::slice::from_raw_parts_mut(b as *mut u8, len) };
    for (i, byte) in dst.iter_mut().enumerate() {
        *byte = p[i & 7];
    }
}

pub(crate) extern "C" fn darwin_memset_pattern16(b: *mut c_void, pat: *const c_void, len: usize) {
    if b.is_null() || pat.is_null() || len == 0 {
        return;
    }
    let p = unsafe { core::slice::from_raw_parts(pat as *const u8, 16) };
    let dst = unsafe { core::slice::from_raw_parts_mut(b as *mut u8, len) };
    for (i, byte) in dst.iter_mut().enumerate() {
        *byte = p[i & 15];
    }
}

pub(crate) extern "C" fn darwin_strlcpy(dst: *mut c_char, src: *const c_char, size: usize) -> usize {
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

pub(crate) extern "C" fn darwin_strlcat(dst: *mut c_char, src: *const c_char, size: usize) -> usize {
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
pub(crate) struct LinuxDirent {
    pub(crate) d_ino: u64,
    pub(crate) d_off: i64,
    pub(crate) d_reclen: u16,
    pub(crate) d_type: u8,
    pub(crate) d_name: [u8; 256],
}

#[repr(C)]
pub(crate) struct DarwinDirent64 {
    pub(crate) d_ino: u64,
    pub(crate) d_seekoff: u64,
    pub(crate) d_reclen: u16,
    pub(crate) d_namlen: u16,
    pub(crate) d_type: u8,
    pub(crate) d_name: [u8; 1024],
}

pub(crate) struct DarwinDir {
    pub(crate) host_dir: *mut c_void,
    pub(crate) entry: DarwinDirent64,
}

pub(crate) fn fill_darwin_dirent(dst: &mut DarwinDirent64, src: &LinuxDirent) {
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

pub(crate) extern "C" fn darwin_opendir(path: *const c_char) -> *mut c_void {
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

pub(crate) extern "C" fn darwin_fdopendir(fd: c_int) -> *mut c_void {
    let host_dir = unsafe { fdopendir(fd) };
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

pub(crate) extern "C" fn darwin_readdir(dirp: *mut c_void) -> *mut DarwinDirent64 {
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

pub(crate) extern "C" fn darwin_readdir_r(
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

pub(crate) extern "C" fn darwin_rewinddir(dirp: *mut c_void) {
    if !dirp.is_null() {
        let d = unsafe { &mut *(dirp as *mut DarwinDir) };
        unsafe { rewinddir(d.host_dir) };
    }
}

pub(crate) extern "C" fn darwin_closedir(dirp: *mut c_void) -> c_int {
    if dirp.is_null() {
        return -1;
    }
    let boxed = unsafe { Box::from_raw(dirp as *mut DarwinDir) };
    unsafe { closedir(boxed.host_dir) }
}

pub(crate) extern "C" fn darwin_nl_langinfo(item: c_int) -> *const c_char {
    match item {
        0 => c"UTF-8".as_ptr(), // Darwin CODESET == 0
        _ => c"".as_ptr(),
    }
}

pub(crate) fn scope_ipc_name(name: *const c_char) -> Option<CString> {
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

pub(crate) extern "C" fn darwin_sem_open(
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

pub(crate) extern "C" fn darwin_sem_unlink(name: *const c_char) -> c_int {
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

pub(crate) extern "C" fn darwin_sem_wait(sem: *mut c_void) -> c_int {
    if sem.is_null() || sem as usize == usize::MAX {
        return -1;
    }
    let rc = unsafe { sem_wait(sem) };
    if rc < 0 {
        sync_errno_from_host();
    }
    rc
}

pub(crate) extern "C" fn darwin_sem_trywait(sem: *mut c_void) -> c_int {
    if sem.is_null() || sem as usize == usize::MAX {
        return -1;
    }
    let rc = unsafe { sem_trywait(sem) };
    if rc < 0 {
        sync_errno_from_host();
    }
    rc
}

pub(crate) extern "C" fn darwin_sem_post(sem: *mut c_void) -> c_int {
    if sem.is_null() || sem as usize == usize::MAX {
        return -1;
    }
    let rc = unsafe { sem_post(sem) };
    if rc < 0 {
        sync_errno_from_host();
    }
    rc
}

pub(crate) extern "C" fn darwin_sem_close(sem: *mut c_void) -> c_int {
    if sem.is_null() || sem as usize == usize::MAX {
        return 0;
    }
    unsafe { sem_close(sem) }
}

pub(crate) extern "C" fn darwin_shm_open(name: *const c_char, oflag: c_int, mode: c_uint) -> c_int {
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

pub(crate) extern "C" fn darwin_shm_unlink(name: *const c_char) -> c_int {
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
pub(crate) fn reject_if_ro(path: *const c_char) -> bool {
    if !path.is_null() && vfs::is_c_path_read_only(path as *const u8) {
        set_darwin_errno(darwin_abi::errno::DARWIN_EROFS);
        return true;
    }
    false
}

#[inline]
pub(crate) fn darwin_open_wants_write(oflag: c_int) -> bool {
    (oflag & 0x3) != 0 || (oflag & (0x0008 | 0x0200 | 0x0400)) != 0
}

pub(crate) extern "C" fn darwin_open(path: *const c_char, oflag: c_int, mode: c_uint) -> c_int {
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

pub(crate) extern "C" fn darwin_mmap(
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

pub(crate) extern "C" fn darwin_stat64(path: *const c_char, buf: *mut DarwinStat64) -> c_int {
    if is_virtual_macos_open_cpath(path) {
        fill_virtual_macos_open_stat(buf);
        return 0;
    }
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

pub(crate) extern "C" fn darwin_lstat64(path: *const c_char, buf: *mut DarwinStat64) -> c_int {
    if is_virtual_macos_open_cpath(path) {
        fill_virtual_macos_open_stat(buf);
        return 0;
    }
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

pub(crate) extern "C" fn darwin_fstat64(fd: c_int, buf: *mut DarwinStat64) -> c_int {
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

pub(crate) extern "C" fn darwin_fcntl(fd: c_int, cmd: c_int, arg: u64) -> c_int {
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

pub(crate) extern "C" fn darwin_ioctl(fd: c_int, request: c_ulong, arg: usize) -> c_int {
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

pub(crate) extern "C" fn darwin_gettimeofday(tv: *mut u8, tz: *mut c_void) -> c_int {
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

pub(crate) extern "C" fn darwin_clock_gettime(clk_id: c_int, tp: *mut Timespec) -> c_int {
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

pub(crate) extern "C" fn darwin_sysctl(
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

pub(crate) extern "C" fn darwin_sysctlbyname(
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

pub(crate) extern "C" fn darwin_dup(oldfd: c_int) -> c_int {
    match dispatch_darwin_syscall(
        DarwinSyscall::Unix(darwin_abi::syscalls::bsd::SYS_DUP),
        [oldfd as u64, 0, 0, 0, 0, 0],
    ) {
        SyscallResult::BsdOk { rax, .. } => rax as c_int,
        SyscallResult::BsdErr(e) => {
            set_darwin_errno(e);
            -1
        }
        SyscallResult::Raw(r) => r as c_int,
    }
}

pub(crate) extern "C" fn darwin_dup2(oldfd: c_int, newfd: c_int) -> c_int {
    match dispatch_darwin_syscall(
        DarwinSyscall::Unix(darwin_abi::syscalls::bsd::SYS_DUP2),
        [oldfd as u64, newfd as u64, 0, 0, 0, 0],
    ) {
        SyscallResult::BsdOk { rax, .. } => rax as c_int,
        SyscallResult::BsdErr(e) => {
            set_darwin_errno(e);
            -1
        }
        SyscallResult::Raw(r) => r as c_int,
    }
}

pub(crate) extern "C" fn darwin_close(fd: c_int) -> c_int {
    kqueue::on_fd_closed(fd);
    unsafe { close(fd) }
}

pub(crate) extern "C" fn darwin_arc4random_buf(buf: *mut c_void, nbytes: usize) {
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

pub(crate) extern "C" fn darwin_arc4random() -> u32 {
    let mut val = 0u32;
    darwin_arc4random_buf(&mut val as *mut u32 as *mut c_void, 4);
    val
}

pub(crate) extern "C" fn darwin_arc4random_uniform(upper_bound: u32) -> u32 {
    if upper_bound < 2 {
        return 0;
    }
    darwin_arc4random() % upper_bound
}

pub(crate) extern "C" fn darwin_getentropy(buf: *mut c_void, buflen: usize) -> c_int {
    if buflen > 256 {
        set_darwin_errno(darwin_abi::errno::DARWIN_EIO);
        return -1;
    }
    darwin_arc4random_buf(buf, buflen);
    0
}

pub(crate) extern "C" fn darwin_ns_get_executable_path(buf: *mut c_char, bufsize: *mut u32) -> c_int {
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

pub(crate) extern "C" fn darwin_dyld_get_image_header(image_index: u32) -> *const c_void {
    let p = darwin_dyld::rt_dyld_get_image_header(image_index);
    if !p.is_null() {
        p
    } else if image_index == 0 {
        MAIN_IMAGE_HEADER.load(std::sync::atomic::Ordering::Relaxed) as *const c_void
    } else {
        core::ptr::null()
    }
}

pub(crate) extern "C" fn darwin_dyld_image_count() -> u32 {
    let n = darwin_dyld::rt_dyld_image_count();
    if n > 0 { n } else { 1 }
}

pub(crate) extern "C" fn darwin_dyld_get_image_name(image_index: u32) -> *const c_char {
    darwin_dyld::rt_dyld_get_image_name(image_index)
}

pub(crate) extern "C" fn darwin_dyld_get_image_vmaddr_slide(image_index: u32) -> isize {
    darwin_dyld::rt_dyld_get_image_vmaddr_slide(image_index)
}

pub(crate) extern "C" fn darwin_dlopen(path: *const c_char, mode: c_int) -> *mut c_void {
    let opt = if path.is_null() {
        None
    } else {
        unsafe { CStr::from_ptr(path) }.to_str().ok()
    };
    darwin_dyld::rt_dlopen(opt, mode) as *mut c_void
}

pub(crate) extern "C" fn darwin_dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void {
    if symbol.is_null() {
        return core::ptr::null_mut();
    }
    let Ok(sym) = unsafe { CStr::from_ptr(symbol) }.to_str() else {
        return core::ptr::null_mut();
    };
    darwin_dyld::rt_dlsym(handle as usize, sym) as *mut c_void
}

pub(crate) extern "C" fn darwin_dlclose(handle: *mut c_void) -> c_int {
    darwin_dyld::rt_dlclose(handle as usize)
}

pub(crate) extern "C" fn darwin_dlerror() -> *const c_char {
    darwin_dyld::rt_dlerror()
}

pub(crate) extern "C" fn darwin_dladdr(addr: *const c_void, info: *mut darwin_dyld::DarwinDlInfo) -> c_int {
    darwin_dyld::rt_dladdr(addr as usize, info)
}

pub(crate) extern "C" fn darwin_cxa_atexit(
    _func: *const c_void,
    _arg: *mut c_void,
    _dso_handle: *mut c_void,
) -> c_int {
    0
}

// Darwin `struct utsname` has five 256-byte fields (1280 bytes total).
#[repr(C)]
pub(crate) struct DarwinUtsname {
    pub(crate) sysname: [u8; 256],
    pub(crate) nodename: [u8; 256],
    pub(crate) release: [u8; 256],
    pub(crate) version: [u8; 256],
    pub(crate) machine: [u8; 256],
}

pub(crate) extern "C" fn darwin_uname(buf: *mut DarwinUtsname) -> c_int {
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

pub(crate) extern "C" fn darwin_sysconf(name: c_int) -> c_long {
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
