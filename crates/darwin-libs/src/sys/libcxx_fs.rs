//! Darwin VFS translation wrappers for `libc++.so.1` `std::__1::__fs::filesystem::*`.
//!
//! `macrun` bridges macOS `libc++.1.dylib` to the bundled Linux `runtime/lib64/libc++.so.1`.
//! Without these wrappers, `std::filesystem` invokes Linux glibc `mkdir`/`stat`/`lstat`/`openat`
//! directly on untranslated macOS virtual paths such as `/Users/user/...`, failing with `EACCES`.

use std::collections::HashMap;
use std::ffi::{CString, c_char, c_void};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use darwin_sys::vfs;

#[repr(C)]
struct LibcxxLongString {
    cap: usize,
    size: usize,
    data: *const u8,
}

#[repr(C)]
#[derive(Copy, Clone, Default)]
struct Ret128(u64, u64);

/// Read a `libc++` ABI v1 24-byte `std::__1::string` / `std::__1::__fs::filesystem::path`.
pub(crate) fn read_libcxx_path(path_ptr: *const c_void) -> Option<String> {
    if path_ptr.is_null() {
        return None;
    }
    let b0 = unsafe { *(path_ptr as *const u8) };
    let slice = if (b0 & 1) == 0 {
        let len = (b0 >> 1) as usize;
        if len > 22 {
            return None;
        }
        unsafe { core::slice::from_raw_parts((path_ptr as *const u8).add(1), len) }
    } else {
        let size = unsafe { *((path_ptr as *const usize).add(1)) };
        let data = unsafe { *((path_ptr as *const *const u8).add(2)) };
        if data.is_null() || size > 1_048_576 {
            return None;
        }
        unsafe { core::slice::from_raw_parts(data, size) }
    };
    Some(String::from_utf8_lossy(slice).into_owned())
}

fn with_translated_path<R>(path_ptr: *const c_void, f: impl FnOnce(*const c_void) -> R) -> R {
    let Some(raw) = read_libcxx_path(path_ptr) else {
        return f(path_ptr);
    };
    let host = vfs::translate_path_str(&raw);
    if host == raw {
        return f(path_ptr);
    }
    let Ok(cstr) = CString::new(host) else {
        return f(path_ptr);
    };
    let bytes = cstr.as_bytes();
    let tmp = LibcxxLongString {
        cap: (bytes.len() + 1) | 1,
        size: bytes.len(),
        data: cstr.as_ptr() as *const u8,
    };
    f((&raw const tmp) as *const c_void)
}

fn is_path_ro(path_ptr: *const c_void) -> bool {
    read_libcxx_path(path_ptr)
        .map(|p| vfs::is_path_read_only(&p))
        .unwrap_or(false)
}

static GENERIC_CATEGORY_FN: AtomicUsize = AtomicUsize::new(0);

fn set_erofs_if_ec(ec: *mut c_void) {
    if ec.is_null() {
        return;
    }
    let cat_fn = GENERIC_CATEGORY_FN.load(Ordering::Acquire);
    let cat = if cat_fn != 0 {
        let f: extern "C" fn() -> usize = unsafe { core::mem::transmute(cat_fn) };
        f()
    } else {
        0
    };
    unsafe {
        *(ec as *mut i32) = 30; // Linux EROFS
        *((ec as *mut usize).add(1)) = cat;
    }
}

struct FsSyms {
    status: usize,
    symlink_status: usize,
    absolute: usize,
    canonical: usize,
    weakly_canonical: usize,
    read_symlink: usize,
    space: usize,
    file_size: usize,
    is_empty: usize,
    hard_link_count: usize,
    create_directory_1: usize,
    create_directories: usize,
    remove: usize,
    remove_all: usize,
    current_path_set: usize,
    last_write_time_get: usize,
    last_write_time_set: usize,
    permissions: usize,
    resize_file: usize,
    create_directory_2: usize,
    rename: usize,
    equivalent: usize,
    copy: usize,
    copy_file: usize,
    create_hard_link: usize,
    create_symlink: usize,
    create_directory_symlink: usize,
    copy_symlink: usize,
    dir_iter_c1: usize,
    dir_iter_c2: usize,
    rec_dir_iter_c1: usize,
    rec_dir_iter_c2: usize,
    filebuf_open_cstr: usize,
    ifstream_open_cstr: usize,
    ifstream_open_str: usize,
    ofstream_open_cstr: usize,
    ofstream_open_str: usize,
}

static FS_SYMS: OnceLock<FsSyms> = OnceLock::new();

fn resolve_sym(handle: usize, elf_name: &std::ffi::CStr) -> usize {
    if handle == 0 {
        return 0;
    }
    unsafe { super::dlsym(handle as *mut c_void, elf_name.as_ptr()) as usize }
}

pub(crate) fn init_host_libcxx_fs(host_libcxx: usize) {
    if host_libcxx == 0 {
        return;
    }
    let gcat = resolve_sym(host_libcxx, c"_ZNSt3__116generic_categoryEv");
    GENERIC_CATEGORY_FN.store(gcat, Ordering::Release);
    let _ = FS_SYMS.get_or_init(|| FsSyms {
        status: resolve_sym(
            host_libcxx,
            c"_ZNSt3__14__fs10filesystem8__statusERKNS1_4pathEPNS_10error_codeE",
        ),
        symlink_status: resolve_sym(
            host_libcxx,
            c"_ZNSt3__14__fs10filesystem16__symlink_statusERKNS1_4pathEPNS_10error_codeE",
        ),
        absolute: resolve_sym(
            host_libcxx,
            c"_ZNSt3__14__fs10filesystem10__absoluteERKNS1_4pathEPNS_10error_codeE",
        ),
        canonical: resolve_sym(
            host_libcxx,
            c"_ZNSt3__14__fs10filesystem11__canonicalERKNS1_4pathEPNS_10error_codeE",
        ),
        weakly_canonical: resolve_sym(
            host_libcxx,
            c"_ZNSt3__14__fs10filesystem18__weakly_canonicalERKNS1_4pathEPNS_10error_codeE",
        ),
        read_symlink: resolve_sym(
            host_libcxx,
            c"_ZNSt3__14__fs10filesystem14__read_symlinkERKNS1_4pathEPNS_10error_codeE",
        ),
        space: resolve_sym(
            host_libcxx,
            c"_ZNSt3__14__fs10filesystem7__spaceERKNS1_4pathEPNS_10error_codeE",
        ),
        file_size: resolve_sym(
            host_libcxx,
            c"_ZNSt3__14__fs10filesystem11__file_sizeERKNS1_4pathEPNS_10error_codeE",
        ),
        is_empty: resolve_sym(
            host_libcxx,
            c"_ZNSt3__14__fs10filesystem13__fs_is_emptyERKNS1_4pathEPNS_10error_codeE",
        ),
        hard_link_count: resolve_sym(
            host_libcxx,
            c"_ZNSt3__14__fs10filesystem17__hard_link_countERKNS1_4pathEPNS_10error_codeE",
        ),
        create_directory_1: resolve_sym(
            host_libcxx,
            c"_ZNSt3__14__fs10filesystem18__create_directoryERKNS1_4pathEPNS_10error_codeE",
        ),
        create_directories: resolve_sym(
            host_libcxx,
            c"_ZNSt3__14__fs10filesystem20__create_directoriesERKNS1_4pathEPNS_10error_codeE",
        ),
        remove: resolve_sym(
            host_libcxx,
            c"_ZNSt3__14__fs10filesystem8__removeERKNS1_4pathEPNS_10error_codeE",
        ),
        remove_all: resolve_sym(
            host_libcxx,
            c"_ZNSt3__14__fs10filesystem12__remove_allERKNS1_4pathEPNS_10error_codeE",
        ),
        current_path_set: resolve_sym(
            host_libcxx,
            c"_ZNSt3__14__fs10filesystem14__current_pathERKNS1_4pathEPNS_10error_codeE",
        ),
        last_write_time_get: resolve_sym(
            host_libcxx,
            c"_ZNSt3__14__fs10filesystem17__last_write_timeERKNS1_4pathEPNS_10error_codeE",
        ),
        last_write_time_set: resolve_sym(
            host_libcxx,
            c"_ZNSt3__14__fs10filesystem17__last_write_timeERKNS1_4pathENS_6chrono10time_pointINS1_16_FilesystemClockENS5_8durationInNS_5ratioILl1ELl1000000000EEEEEEEPNS_10error_codeE",
        ),
        permissions: resolve_sym(
            host_libcxx,
            c"_ZNSt3__14__fs10filesystem13__permissionsERKNS1_4pathENS1_5permsENS1_12perm_optionsEPNS_10error_codeE",
        ),
        resize_file: resolve_sym(
            host_libcxx,
            c"_ZNSt3__14__fs10filesystem13__resize_fileERKNS1_4pathEmPNS_10error_codeE",
        ),
        create_directory_2: resolve_sym(
            host_libcxx,
            c"_ZNSt3__14__fs10filesystem18__create_directoryERKNS1_4pathES4_PNS_10error_codeE",
        ),
        rename: resolve_sym(
            host_libcxx,
            c"_ZNSt3__14__fs10filesystem8__renameERKNS1_4pathES4_PNS_10error_codeE",
        ),
        equivalent: resolve_sym(
            host_libcxx,
            c"_ZNSt3__14__fs10filesystem12__equivalentERKNS1_4pathES4_PNS_10error_codeE",
        ),
        copy: resolve_sym(
            host_libcxx,
            c"_ZNSt3__14__fs10filesystem6__copyERKNS1_4pathES4_NS1_12copy_optionsEPNS_10error_codeE",
        ),
        copy_file: resolve_sym(
            host_libcxx,
            c"_ZNSt3__14__fs10filesystem11__copy_fileERKNS1_4pathES4_NS1_12copy_optionsEPNS_10error_codeE",
        ),
        create_hard_link: resolve_sym(
            host_libcxx,
            c"_ZNSt3__14__fs10filesystem18__create_hard_linkERKNS1_4pathES4_PNS_10error_codeE",
        ),
        create_symlink: resolve_sym(
            host_libcxx,
            c"_ZNSt3__14__fs10filesystem16__create_symlinkERKNS1_4pathES4_PNS_10error_codeE",
        ),
        create_directory_symlink: resolve_sym(
            host_libcxx,
            c"_ZNSt3__14__fs10filesystem26__create_directory_symlinkERKNS1_4pathES4_PNS_10error_codeE",
        ),
        copy_symlink: resolve_sym(
            host_libcxx,
            c"_ZNSt3__14__fs10filesystem14__copy_symlinkERKNS1_4pathES4_PNS_10error_codeE",
        ),
        dir_iter_c1: resolve_sym(
            host_libcxx,
            c"_ZNSt3__14__fs10filesystem18directory_iteratorC1ERKNS1_4pathEPNS_10error_codeENS1_17directory_optionsE",
        ),
        dir_iter_c2: resolve_sym(
            host_libcxx,
            c"_ZNSt3__14__fs10filesystem18directory_iteratorC2ERKNS1_4pathEPNS_10error_codeENS1_17directory_optionsE",
        ),
        rec_dir_iter_c1: resolve_sym(
            host_libcxx,
            c"_ZNSt3__14__fs10filesystem28recursive_directory_iteratorC1ERKNS1_4pathENS1_17directory_optionsEPNS_10error_codeE",
        ),
        rec_dir_iter_c2: resolve_sym(
            host_libcxx,
            c"_ZNSt3__14__fs10filesystem28recursive_directory_iteratorC2ERKNS1_4pathENS1_17directory_optionsEPNS_10error_codeE",
        ),
        filebuf_open_cstr: resolve_sym(
            host_libcxx,
            c"_ZNSt3__113basic_filebufIcNS_11char_traitsIcEEE4openEPKcj",
        ),
        ifstream_open_cstr: resolve_sym(
            host_libcxx,
            c"_ZNSt3__114basic_ifstreamIcNS_11char_traitsIcEEE4openEPKcj",
        ),
        ifstream_open_str: resolve_sym(
            host_libcxx,
            c"_ZNSt3__114basic_ifstreamIcNS_11char_traitsIcEEE4openERKNS_12basic_stringIcS2_NS_9allocatorIcEEEEj",
        ),
        ofstream_open_cstr: resolve_sym(
            host_libcxx,
            c"_ZNSt3__114basic_ofstreamIcNS_11char_traitsIcEEE4openEPKcj",
        ),
        ofstream_open_str: resolve_sym(
            host_libcxx,
            c"_ZNSt3__114basic_ofstreamIcNS_11char_traitsIcEEE4openERKNS_12basic_stringIcS2_NS_9allocatorIcEEEEj",
        ),
    });
}

fn translate_cstr_path(path: *const c_char) -> Option<CString> {
    if path.is_null() {
        return None;
    }
    let raw = unsafe { std::ffi::CStr::from_ptr(path) }.to_str().ok()?;
    let translated = vfs::translate_path_str(raw);
    CString::new(translated).ok()
}

extern "C" fn libcxx_filebuf_open_cstr(
    this: *mut c_void,
    path: *const c_char,
    mode: u32,
) -> *mut c_void {
    let Some(sym) = FS_SYMS.get().map(|s| s.filebuf_open_cstr).filter(|&p| p != 0) else {
        return core::ptr::null_mut();
    };
    let f: extern "C" fn(*mut c_void, *const c_char, u32) -> *mut c_void =
        unsafe { core::mem::transmute(sym) };
    if let Some(tp) = translate_cstr_path(path) {
        f(this, tp.as_ptr(), mode)
    } else {
        f(this, path, mode)
    }
}

extern "C" fn libcxx_ifstream_open_cstr(this: *mut c_void, path: *const c_char, mode: u32) {
    let Some(sym) = FS_SYMS.get().map(|s| s.ifstream_open_cstr).filter(|&p| p != 0) else {
        return;
    };
    let f: extern "C" fn(*mut c_void, *const c_char, u32) =
        unsafe { core::mem::transmute(sym) };
    if let Some(tp) = translate_cstr_path(path) {
        f(this, tp.as_ptr(), mode);
    } else {
        f(this, path, mode);
    }
}

extern "C" fn libcxx_ifstream_open_str(this: *mut c_void, path_str: *const c_void, mode: u32) {
    let Some(sym) = FS_SYMS.get().map(|s| s.ifstream_open_str).filter(|&p| p != 0) else {
        return;
    };
    let f: extern "C" fn(*mut c_void, *const c_void, u32) =
        unsafe { core::mem::transmute(sym) };
    with_translated_path(path_str, |tp| f(this, tp, mode));
}

extern "C" fn libcxx_ofstream_open_cstr(this: *mut c_void, path: *const c_char, mode: u32) {
    let Some(sym) = FS_SYMS.get().map(|s| s.ofstream_open_cstr).filter(|&p| p != 0) else {
        return;
    };
    let f: extern "C" fn(*mut c_void, *const c_char, u32) =
        unsafe { core::mem::transmute(sym) };
    if let Some(tp) = translate_cstr_path(path) {
        f(this, tp.as_ptr(), mode);
    } else {
        f(this, path, mode);
    }
}

extern "C" fn libcxx_ofstream_open_str(this: *mut c_void, path_str: *const c_void, mode: u32) {
    let Some(sym) = FS_SYMS.get().map(|s| s.ofstream_open_str).filter(|&p| p != 0) else {
        return;
    };
    let f: extern "C" fn(*mut c_void, *const c_void, u32) =
        unsafe { core::mem::transmute(sym) };
    with_translated_path(path_str, |tp| f(this, tp, mode));
}

macro_rules! wrap_sret_1p {
    ($fn_name:ident, $field:ident) => {
        extern "C" fn $fn_name(
            sret: *mut c_void,
            path: *const c_void,
            ec: *mut c_void,
        ) -> *mut c_void {
            let Some(sym) = FS_SYMS.get().map(|s| s.$field).filter(|&p| p != 0) else {
                return sret;
            };
            let f: extern "C" fn(*mut c_void, *const c_void, *mut c_void) -> *mut c_void =
                unsafe { core::mem::transmute(sym) };
            with_translated_path(path, |tp| f(sret, tp, ec))
        }
    };
}

wrap_sret_1p!(fs_status, status);
wrap_sret_1p!(fs_symlink_status, symlink_status);
wrap_sret_1p!(fs_absolute, absolute);
wrap_sret_1p!(fs_canonical, canonical);
wrap_sret_1p!(fs_weakly_canonical, weakly_canonical);
wrap_sret_1p!(fs_read_symlink, read_symlink);
wrap_sret_1p!(fs_space, space);

extern "C" fn fs_file_size(path: *const c_void, ec: *mut c_void) -> usize {
    let Some(sym) = FS_SYMS.get().map(|s| s.file_size).filter(|&p| p != 0) else {
        return usize::MAX;
    };
    let f: extern "C" fn(*const c_void, *mut c_void) -> usize =
        unsafe { core::mem::transmute(sym) };
    with_translated_path(path, |tp| f(tp, ec))
}

extern "C" fn fs_is_empty(path: *const c_void, ec: *mut c_void) -> u8 {
    let Some(sym) = FS_SYMS.get().map(|s| s.is_empty).filter(|&p| p != 0) else {
        return 0;
    };
    let f: extern "C" fn(*const c_void, *mut c_void) -> u8 = unsafe { core::mem::transmute(sym) };
    with_translated_path(path, |tp| f(tp, ec))
}

extern "C" fn fs_hard_link_count(path: *const c_void, ec: *mut c_void) -> usize {
    let Some(sym) = FS_SYMS.get().map(|s| s.hard_link_count).filter(|&p| p != 0) else {
        return usize::MAX;
    };
    let f: extern "C" fn(*const c_void, *mut c_void) -> usize =
        unsafe { core::mem::transmute(sym) };
    with_translated_path(path, |tp| f(tp, ec))
}

extern "C" fn fs_create_directory_1(path: *const c_void, ec: *mut c_void) -> u8 {
    if is_path_ro(path) {
        set_erofs_if_ec(ec);
        return 0;
    }
    let Some(sym) = FS_SYMS.get().map(|s| s.create_directory_1).filter(|&p| p != 0) else {
        return 0;
    };
    let f: extern "C" fn(*const c_void, *mut c_void) -> u8 = unsafe { core::mem::transmute(sym) };
    with_translated_path(path, |tp| f(tp, ec))
}

extern "C" fn fs_create_directories(path: *const c_void, ec: *mut c_void) -> u8 {
    if is_path_ro(path) {
        set_erofs_if_ec(ec);
        return 0;
    }
    let Some(sym) = FS_SYMS.get().map(|s| s.create_directories).filter(|&p| p != 0) else {
        return 0;
    };
    let f: extern "C" fn(*const c_void, *mut c_void) -> u8 = unsafe { core::mem::transmute(sym) };
    with_translated_path(path, |tp| f(tp, ec))
}

extern "C" fn fs_remove(path: *const c_void, ec: *mut c_void) -> u8 {
    if is_path_ro(path) {
        set_erofs_if_ec(ec);
        return 0;
    }
    let Some(sym) = FS_SYMS.get().map(|s| s.remove).filter(|&p| p != 0) else {
        return 0;
    };
    let f: extern "C" fn(*const c_void, *mut c_void) -> u8 = unsafe { core::mem::transmute(sym) };
    with_translated_path(path, |tp| f(tp, ec))
}

extern "C" fn fs_remove_all(path: *const c_void, ec: *mut c_void) -> usize {
    if is_path_ro(path) {
        set_erofs_if_ec(ec);
        return usize::MAX;
    }
    let Some(sym) = FS_SYMS.get().map(|s| s.remove_all).filter(|&p| p != 0) else {
        return usize::MAX;
    };
    let f: extern "C" fn(*const c_void, *mut c_void) -> usize =
        unsafe { core::mem::transmute(sym) };
    with_translated_path(path, |tp| f(tp, ec))
}

extern "C" fn fs_current_path_set(path: *const c_void, ec: *mut c_void) {
    let Some(sym) = FS_SYMS.get().map(|s| s.current_path_set).filter(|&p| p != 0) else {
        return;
    };
    let f: extern "C" fn(*const c_void, *mut c_void) = unsafe { core::mem::transmute(sym) };
    with_translated_path(path, |tp| f(tp, ec));
}

extern "C" fn fs_last_write_time_get(path: *const c_void, ec: *mut c_void) -> Ret128 {
    let Some(sym) = FS_SYMS.get().map(|s| s.last_write_time_get).filter(|&p| p != 0) else {
        return Ret128::default();
    };
    let f: extern "C" fn(*const c_void, *mut c_void) -> Ret128 =
        unsafe { core::mem::transmute(sym) };
    with_translated_path(path, |tp| f(tp, ec))
}

extern "C" fn fs_last_write_time_set(path: *const c_void, tp_lo: u64, tp_hi: u64, ec: *mut c_void) {
    if is_path_ro(path) {
        set_erofs_if_ec(ec);
        return;
    }
    let Some(sym) = FS_SYMS.get().map(|s| s.last_write_time_set).filter(|&p| p != 0) else {
        return;
    };
    let f: extern "C" fn(*const c_void, u64, u64, *mut c_void) =
        unsafe { core::mem::transmute(sym) };
    with_translated_path(path, |tp| f(tp, tp_lo, tp_hi, ec));
}

extern "C" fn fs_permissions(path: *const c_void, perms: u32, opts: u32, ec: *mut c_void) {
    if is_path_ro(path) {
        set_erofs_if_ec(ec);
        return;
    }
    let Some(sym) = FS_SYMS.get().map(|s| s.permissions).filter(|&p| p != 0) else {
        return;
    };
    let f: extern "C" fn(*const c_void, u32, u32, *mut c_void) =
        unsafe { core::mem::transmute(sym) };
    with_translated_path(path, |tp| f(tp, perms, opts, ec));
}

extern "C" fn fs_resize_file(path: *const c_void, sz: u64, ec: *mut c_void) {
    if is_path_ro(path) {
        set_erofs_if_ec(ec);
        return;
    }
    let Some(sym) = FS_SYMS.get().map(|s| s.resize_file).filter(|&p| p != 0) else {
        return;
    };
    let f: extern "C" fn(*const c_void, u64, *mut c_void) = unsafe { core::mem::transmute(sym) };
    with_translated_path(path, |tp| f(tp, sz, ec));
}

extern "C" fn fs_create_directory_2(
    p1: *const c_void,
    p2: *const c_void,
    ec: *mut c_void,
) -> u8 {
    if is_path_ro(p1) {
        set_erofs_if_ec(ec);
        return 0;
    }
    let Some(sym) = FS_SYMS.get().map(|s| s.create_directory_2).filter(|&p| p != 0) else {
        return 0;
    };
    let f: extern "C" fn(*const c_void, *const c_void, *mut c_void) -> u8 =
        unsafe { core::mem::transmute(sym) };
    with_translated_path(p1, |tp1| with_translated_path(p2, |tp2| f(tp1, tp2, ec)))
}

extern "C" fn fs_rename(p1: *const c_void, p2: *const c_void, ec: *mut c_void) {
    if is_path_ro(p1) || is_path_ro(p2) {
        set_erofs_if_ec(ec);
        return;
    }
    let Some(sym) = FS_SYMS.get().map(|s| s.rename).filter(|&p| p != 0) else {
        return;
    };
    let f: extern "C" fn(*const c_void, *const c_void, *mut c_void) =
        unsafe { core::mem::transmute(sym) };
    with_translated_path(p1, |tp1| with_translated_path(p2, |tp2| f(tp1, tp2, ec)));
    if !ec.is_null() && unsafe { *(ec as *const i32) } == 18 /* EXDEV */ {
        if let (Some(raw1), Some(raw2)) = (read_libcxx_path(p1), read_libcxx_path(p2)) {
            let h1 = vfs::translate_path_str(&raw1);
            let h2 = vfs::translate_path_str(&raw2);
            if std::fs::copy(&h1, &h2).is_ok() && std::fs::remove_file(&h1).is_ok() {
                unsafe {
                    *(ec as *mut i32) = 0;
                    *((ec as *mut usize).add(1)) = 0;
                }
            }
        }
    }
}

extern "C" fn fs_equivalent(p1: *const c_void, p2: *const c_void, ec: *mut c_void) -> u8 {
    let Some(sym) = FS_SYMS.get().map(|s| s.equivalent).filter(|&p| p != 0) else {
        return 0;
    };
    let f: extern "C" fn(*const c_void, *const c_void, *mut c_void) -> u8 =
        unsafe { core::mem::transmute(sym) };
    with_translated_path(p1, |tp1| with_translated_path(p2, |tp2| f(tp1, tp2, ec)))
}

extern "C" fn fs_copy(from: *const c_void, to: *const c_void, opts: u32, ec: *mut c_void) {
    if is_path_ro(to) {
        set_erofs_if_ec(ec);
        return;
    }
    let Some(sym) = FS_SYMS.get().map(|s| s.copy).filter(|&p| p != 0) else {
        return;
    };
    let f: extern "C" fn(*const c_void, *const c_void, u32, *mut c_void) =
        unsafe { core::mem::transmute(sym) };
    with_translated_path(from, |tf| with_translated_path(to, |tt| f(tf, tt, opts, ec)));
}

extern "C" fn fs_copy_file(from: *const c_void, to: *const c_void, opts: u32, ec: *mut c_void) -> u8 {
    if is_path_ro(to) {
        set_erofs_if_ec(ec);
        return 0;
    }
    let Some(sym) = FS_SYMS.get().map(|s| s.copy_file).filter(|&p| p != 0) else {
        return 0;
    };
    let f: extern "C" fn(*const c_void, *const c_void, u32, *mut c_void) -> u8 =
        unsafe { core::mem::transmute(sym) };
    with_translated_path(from, |tf| with_translated_path(to, |tt| f(tf, tt, opts, ec)))
}

extern "C" fn fs_create_hard_link(target: *const c_void, link: *const c_void, ec: *mut c_void) {
    if is_path_ro(link) {
        set_erofs_if_ec(ec);
        return;
    }
    let Some(sym) = FS_SYMS.get().map(|s| s.create_hard_link).filter(|&p| p != 0) else {
        return;
    };
    let f: extern "C" fn(*const c_void, *const c_void, *mut c_void) =
        unsafe { core::mem::transmute(sym) };
    with_translated_path(target, |tt| with_translated_path(link, |tl| f(tt, tl, ec)));
}

extern "C" fn fs_create_symlink(target: *const c_void, link: *const c_void, ec: *mut c_void) {
    if is_path_ro(link) {
        set_erofs_if_ec(ec);
        return;
    }
    let Some(sym) = FS_SYMS.get().map(|s| s.create_symlink).filter(|&p| p != 0) else {
        return;
    };
    let f: extern "C" fn(*const c_void, *const c_void, *mut c_void) =
        unsafe { core::mem::transmute(sym) };
    // Preserve symlink target verbatim; translate only link path.
    with_translated_path(link, |tl| f(target, tl, ec));
}

extern "C" fn fs_create_directory_symlink(
    target: *const c_void,
    link: *const c_void,
    ec: *mut c_void,
) {
    if is_path_ro(link) {
        set_erofs_if_ec(ec);
        return;
    }
    let Some(sym) = FS_SYMS.get().map(|s| s.create_directory_symlink).filter(|&p| p != 0) else {
        return;
    };
    let f: extern "C" fn(*const c_void, *const c_void, *mut c_void) =
        unsafe { core::mem::transmute(sym) };
    with_translated_path(link, |tl| f(target, tl, ec));
}

extern "C" fn fs_copy_symlink(from: *const c_void, to: *const c_void, ec: *mut c_void) {
    if is_path_ro(to) {
        set_erofs_if_ec(ec);
        return;
    }
    let Some(sym) = FS_SYMS.get().map(|s| s.copy_symlink).filter(|&p| p != 0) else {
        return;
    };
    let f: extern "C" fn(*const c_void, *const c_void, *mut c_void) =
        unsafe { core::mem::transmute(sym) };
    with_translated_path(from, |tf| with_translated_path(to, |tt| f(tf, tt, ec)));
}

extern "C" fn fs_dir_iter_c1(this: *mut c_void, path: *const c_void, ec: *mut c_void, opts: u32) {
    let Some(sym) = FS_SYMS.get().map(|s| s.dir_iter_c1).filter(|&p| p != 0) else {
        return;
    };
    let f: extern "C" fn(*mut c_void, *const c_void, *mut c_void, u32) =
        unsafe { core::mem::transmute(sym) };
    with_translated_path(path, |tp| f(this, tp, ec, opts));
}

extern "C" fn fs_dir_iter_c2(this: *mut c_void, path: *const c_void, ec: *mut c_void, opts: u32) {
    let Some(sym) = FS_SYMS.get().map(|s| s.dir_iter_c2).filter(|&p| p != 0) else {
        return;
    };
    let f: extern "C" fn(*mut c_void, *const c_void, *mut c_void, u32) =
        unsafe { core::mem::transmute(sym) };
    with_translated_path(path, |tp| f(this, tp, ec, opts));
}

extern "C" fn fs_rec_dir_iter_c1(
    this: *mut c_void,
    path: *const c_void,
    opts: u32,
    ec: *mut c_void,
) {
    let Some(sym) = FS_SYMS.get().map(|s| s.rec_dir_iter_c1).filter(|&p| p != 0) else {
        return;
    };
    let f: extern "C" fn(*mut c_void, *const c_void, u32, *mut c_void) =
        unsafe { core::mem::transmute(sym) };
    with_translated_path(path, |tp| f(this, tp, opts, ec));
}

extern "C" fn fs_rec_dir_iter_c2(
    this: *mut c_void,
    path: *const c_void,
    opts: u32,
    ec: *mut c_void,
) {
    let Some(sym) = FS_SYMS.get().map(|s| s.rec_dir_iter_c2).filter(|&p| p != 0) else {
        return;
    };
    let f: extern "C" fn(*mut c_void, *const c_void, u32, *mut c_void) =
        unsafe { core::mem::transmute(sym) };
    with_translated_path(path, |tp| f(this, tp, opts, ec));
}

pub(crate) fn register_symbols(s: &mut HashMap<&'static str, usize>) {
    let Some(syms) = FS_SYMS.get() else {
        return;
    };
    macro_rules! reg {
        ($field:ident, $name:expr, $ptr:expr) => {
            if syms.$field != 0 {
                s.insert($name, $ptr as *const () as usize);
            }
        };
    }
    reg!(
        status,
        "__ZNSt3__14__fs10filesystem8__statusERKNS1_4pathEPNS_10error_codeE",
        fs_status
    );
    reg!(
        symlink_status,
        "__ZNSt3__14__fs10filesystem16__symlink_statusERKNS1_4pathEPNS_10error_codeE",
        fs_symlink_status
    );
    reg!(
        absolute,
        "__ZNSt3__14__fs10filesystem10__absoluteERKNS1_4pathEPNS_10error_codeE",
        fs_absolute
    );
    reg!(
        canonical,
        "__ZNSt3__14__fs10filesystem11__canonicalERKNS1_4pathEPNS_10error_codeE",
        fs_canonical
    );
    reg!(
        weakly_canonical,
        "__ZNSt3__14__fs10filesystem18__weakly_canonicalERKNS1_4pathEPNS_10error_codeE",
        fs_weakly_canonical
    );
    reg!(
        read_symlink,
        "__ZNSt3__14__fs10filesystem14__read_symlinkERKNS1_4pathEPNS_10error_codeE",
        fs_read_symlink
    );
    reg!(
        space,
        "__ZNSt3__14__fs10filesystem7__spaceERKNS1_4pathEPNS_10error_codeE",
        fs_space
    );
    reg!(
        file_size,
        "__ZNSt3__14__fs10filesystem11__file_sizeERKNS1_4pathEPNS_10error_codeE",
        fs_file_size
    );
    reg!(
        is_empty,
        "__ZNSt3__14__fs10filesystem13__fs_is_emptyERKNS1_4pathEPNS_10error_codeE",
        fs_is_empty
    );
    reg!(
        hard_link_count,
        "__ZNSt3__14__fs10filesystem17__hard_link_countERKNS1_4pathEPNS_10error_codeE",
        fs_hard_link_count
    );
    reg!(
        create_directory_1,
        "__ZNSt3__14__fs10filesystem18__create_directoryERKNS1_4pathEPNS_10error_codeE",
        fs_create_directory_1
    );
    reg!(
        create_directories,
        "__ZNSt3__14__fs10filesystem20__create_directoriesERKNS1_4pathEPNS_10error_codeE",
        fs_create_directories
    );
    reg!(
        remove,
        "__ZNSt3__14__fs10filesystem8__removeERKNS1_4pathEPNS_10error_codeE",
        fs_remove
    );
    reg!(
        remove_all,
        "__ZNSt3__14__fs10filesystem12__remove_allERKNS1_4pathEPNS_10error_codeE",
        fs_remove_all
    );
    reg!(
        current_path_set,
        "__ZNSt3__14__fs10filesystem14__current_pathERKNS1_4pathEPNS_10error_codeE",
        fs_current_path_set
    );
    reg!(
        last_write_time_get,
        "__ZNSt3__14__fs10filesystem17__last_write_timeERKNS1_4pathEPNS_10error_codeE",
        fs_last_write_time_get
    );
    reg!(
        last_write_time_set,
        "__ZNSt3__14__fs10filesystem17__last_write_timeERKNS1_4pathENS_6chrono10time_pointINS1_16_FilesystemClockENS5_8durationInNS_5ratioILl1ELl1000000000EEEEEEEPNS_10error_codeE",
        fs_last_write_time_set
    );
    reg!(
        permissions,
        "__ZNSt3__14__fs10filesystem13__permissionsERKNS1_4pathENS1_5permsENS1_12perm_optionsEPNS_10error_codeE",
        fs_permissions
    );
    reg!(
        resize_file,
        "__ZNSt3__14__fs10filesystem13__resize_fileERKNS1_4pathEmPNS_10error_codeE",
        fs_resize_file
    );
    reg!(
        create_directory_2,
        "__ZNSt3__14__fs10filesystem18__create_directoryERKNS1_4pathES4_PNS_10error_codeE",
        fs_create_directory_2
    );
    reg!(
        rename,
        "__ZNSt3__14__fs10filesystem8__renameERKNS1_4pathES4_PNS_10error_codeE",
        fs_rename
    );
    reg!(
        equivalent,
        "__ZNSt3__14__fs10filesystem12__equivalentERKNS1_4pathES4_PNS_10error_codeE",
        fs_equivalent
    );
    reg!(
        copy,
        "__ZNSt3__14__fs10filesystem6__copyERKNS1_4pathES4_NS1_12copy_optionsEPNS_10error_codeE",
        fs_copy
    );
    reg!(
        copy_file,
        "__ZNSt3__14__fs10filesystem11__copy_fileERKNS1_4pathES4_NS1_12copy_optionsEPNS_10error_codeE",
        fs_copy_file
    );
    reg!(
        create_hard_link,
        "__ZNSt3__14__fs10filesystem18__create_hard_linkERKNS1_4pathES4_PNS_10error_codeE",
        fs_create_hard_link
    );
    reg!(
        create_symlink,
        "__ZNSt3__14__fs10filesystem16__create_symlinkERKNS1_4pathES4_PNS_10error_codeE",
        fs_create_symlink
    );
    reg!(
        create_directory_symlink,
        "__ZNSt3__14__fs10filesystem26__create_directory_symlinkERKNS1_4pathES4_PNS_10error_codeE",
        fs_create_directory_symlink
    );
    reg!(
        copy_symlink,
        "__ZNSt3__14__fs10filesystem14__copy_symlinkERKNS1_4pathES4_PNS_10error_codeE",
        fs_copy_symlink
    );
    reg!(
        dir_iter_c1,
        "__ZNSt3__14__fs10filesystem18directory_iteratorC1ERKNS1_4pathEPNS_10error_codeENS1_17directory_optionsE",
        fs_dir_iter_c1
    );
    reg!(
        dir_iter_c2,
        "__ZNSt3__14__fs10filesystem18directory_iteratorC2ERKNS1_4pathEPNS_10error_codeENS1_17directory_optionsE",
        fs_dir_iter_c2
    );
    reg!(
        rec_dir_iter_c1,
        "__ZNSt3__14__fs10filesystem28recursive_directory_iteratorC1ERKNS1_4pathENS1_17directory_optionsEPNS_10error_codeE",
        fs_rec_dir_iter_c1
    );
    reg!(
        rec_dir_iter_c2,
        "__ZNSt3__14__fs10filesystem28recursive_directory_iteratorC2ERKNS1_4pathENS1_17directory_optionsEPNS_10error_codeE",
        fs_rec_dir_iter_c2
    );
    reg!(
        filebuf_open_cstr,
        "__ZNSt3__113basic_filebufIcNS_11char_traitsIcEEE4openEPKcj",
        libcxx_filebuf_open_cstr
    );
    reg!(
        ifstream_open_cstr,
        "__ZNSt3__114basic_ifstreamIcNS_11char_traitsIcEEE4openEPKcj",
        libcxx_ifstream_open_cstr
    );
    reg!(
        ifstream_open_str,
        "__ZNSt3__114basic_ifstreamIcNS_11char_traitsIcEEE4openERKNS_12basic_stringIcS2_NS_9allocatorIcEEEEj",
        libcxx_ifstream_open_str
    );
    reg!(
        ofstream_open_cstr,
        "__ZNSt3__114basic_ofstreamIcNS_11char_traitsIcEEE4openEPKcj",
        libcxx_ofstream_open_cstr
    );
    reg!(
        ofstream_open_str,
        "__ZNSt3__114basic_ofstreamIcNS_11char_traitsIcEEE4openERKNS_12basic_stringIcS2_NS_9allocatorIcEEEEj",
        libcxx_ofstream_open_str
    );
    let _ = core::mem::size_of::<c_char>();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_libcxx_path_handles_short_sso_and_long_heap_strings() {
        let mut sso = [0u8; 24];
        let short = b"/Users/user/a";
        sso[0] = (short.len() as u8) << 1;
        sso[1..1 + short.len()].copy_from_slice(short);
        assert_eq!(
            read_libcxx_path(sso.as_ptr() as *const c_void).as_deref(),
            Some("/Users/user/a")
        );

        let long_str = CString::new("/Users/user/Library/Application Support/Resolume Wire/project_meta_cache_v3.json").unwrap();
        let long = LibcxxLongString {
            cap: (long_str.as_bytes().len() + 1) | 1,
            size: long_str.as_bytes().len(),
            data: long_str.as_ptr() as *const u8,
        };
        assert_eq!(
            read_libcxx_path((&raw const long) as *const c_void).as_deref(),
            Some("/Users/user/Library/Application Support/Resolume Wire/project_meta_cache_v3.json")
        );
    }

    #[test]
    fn libcxx_fs_wrappers_translate_create_directories_and_status() {
        let h_abi = crate::resolver::try_dlopen_bundled_or_system("libc++abi.so.1", true);
        let h_cxx = crate::resolver::try_dlopen_bundled_or_system("libc++.so.1", true);
        assert_ne!(h_abi, 0, "libc++abi.so.1 must load for test");
        assert_ne!(h_cxx, 0, "libc++.so.1 must load for test");
        init_host_libcxx_fs(h_cxx);

        let base = std::env::temp_dir().join(format!("macrun_libcxx_fs_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();

        let prev_root = vfs::get_prefix_macos_root();
        vfs::set_prefix_macos_root(Some(base.to_str().unwrap()));

        let virt = CString::new("/Users/user/Library/Application Support/Resolume Wire").unwrap();
        let p = LibcxxLongString {
            cap: (virt.as_bytes().len() + 1) | 1,
            size: virt.as_bytes().len(),
            data: virt.as_ptr() as *const u8,
        };
        let mut ec = [0usize; 2];
        let created = fs_create_directories(
            (&raw const p) as *const c_void,
            ec.as_mut_ptr() as *mut c_void,
        );
        assert_eq!(created, 1, "expected directory creation under translated prefix");
        assert_eq!(ec[0] as i32, 0);
        let expected_dir = base.join("Users/user/Library/Application Support/Resolume Wire");
        assert!(expected_dir.is_dir());

        // file_status layout in libc++: { uint8_t type_; uint32_t perms_; } (directory == 2)
        #[repr(C)]
        struct FileStatus {
            ftype: u8,
            perms: u32,
        }
        let mut st = FileStatus { ftype: 0, perms: 0 };
        let mut ec2 = [0usize; 2];
        fs_status(
            (&raw mut st) as *mut c_void,
            (&raw const p) as *const c_void,
            ec2.as_mut_ptr() as *mut c_void,
        );
        assert_eq!(ec2[0] as i32, 0);
        assert_eq!(st.ftype, 2, "expected file_type::directory (2)");

        // Verify std::basic_filebuf::open translates virtual Darwin paths into the prefix.
        let fb_ctor = resolve_sym(h_cxx, c"_ZNSt3__113basic_filebufIcNS_11char_traitsIcEEEC1Ev");
        let fb_dtor = resolve_sym(h_cxx, c"_ZNSt3__113basic_filebufIcNS_11char_traitsIcEEED1Ev");
        assert_ne!(fb_ctor, 0);
        assert_ne!(fb_dtor, 0);
        let mut fb_buf = [0u64; 64]; // oversized storage for libc++ basic_filebuf<char>
        let fb_ptr = fb_buf.as_mut_ptr() as *mut c_void;
        let ctor_fn: extern "C" fn(*mut c_void) = unsafe { core::mem::transmute(fb_ctor) };
        let dtor_fn: extern "C" fn(*mut c_void) = unsafe { core::mem::transmute(fb_dtor) };
        ctor_fn(fb_ptr);
        let virt_file =
            CString::new("/Users/user/Library/Application Support/Resolume Wire/test_cache.json")
                .unwrap();
        let ret = libcxx_filebuf_open_cstr(fb_ptr, virt_file.as_ptr(), 0x10 /* ios::out */);
        assert!(!ret.is_null(), "expected basic_filebuf::open to succeed via VFS");
        dtor_fn(fb_ptr);
        assert!(expected_dir.join("test_cache.json").exists());

        vfs::set_prefix_macos_root(prev_root.as_deref());
        let _ = std::fs::remove_dir_all(&base);
    }
}
