//! Runtime dynamic loader registry powering macOS `dlopen`, `dlsym`, `dlclose`, `dlerror`,
//! `dladdr`, and `_dyld_*` image introspection APIs.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::{CString, c_char, c_int, c_void};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use darwin_macho::MachO;

use crate::loader::{
    ExecRange, LoadedProcess, MappedImage, SymbolResolver, apply_fixups_and_protect_pub,
    is_system_dylib, map_segments_rw_pub, resolve_dylib_path_pub, resolve_prefix_system_macho,
};

// Handle tag namespaces so Mach-O handles, virtual system-dylib handles, and RTLD_* pseudo-handles never collide.
const MACHO_HANDLE_TAG: usize = 0x4d41_4300_0000_0000; // "MAC\0"
const SYSDYLIB_HANDLE_TAG: usize = 0x5359_5300_0000_0000; // "SYS\0"
const HANDLE_MASK: usize = 0xffff_ff00_0000_0000;
const INDEX_MASK: usize = 0x0000_00ff_ffff_ffff;

// macOS Darwin RTLD special handles
pub const DARWIN_RTLD_NEXT: usize = (-1isize) as usize;
pub const DARWIN_RTLD_DEFAULT: usize = (-2isize) as usize;
pub const DARWIN_RTLD_SELF: usize = (-3isize) as usize;
pub const DARWIN_RTLD_MAIN_ONLY: usize = (-5isize) as usize;

pub const DARWIN_RTLD_LOCAL: c_int = 0x4;
pub const DARWIN_RTLD_GLOBAL: c_int = 0x8;

#[repr(C)]
pub struct DarwinDlInfo {
    pub dli_fname: *const c_char,
    pub dli_fbase: *mut c_void,
    pub dli_sname: *const c_char,
    pub dli_saddr: *mut c_void,
}

struct RegisteredImage {
    image: MappedImage,
    c_path: CString,
    /// Sorted (addr, name_cstr) for fast `dladdr` symbol lookup
    sorted_exports: Vec<(usize, CString)>,
}

struct DyldRuntime {
    cpu_type: u32,
    exe_dir: PathBuf,
    prefix_root: Option<PathBuf>,
    rpaths: Vec<String>,
    resolver: Option<Arc<dyn SymbolResolver + Send + Sync>>,
    on_exec_ranges_added: Option<fn(&[ExecRange])>,
    on_objc_categories: Option<fn(&[usize])>,
    images: Vec<RegisteredImage>,
    path_to_index: HashMap<PathBuf, usize>,
    global_exports: HashMap<String, usize>,
    sys_dylib_handles: Vec<String>,
}

static RUNTIME: Mutex<Option<DyldRuntime>> = Mutex::new(None);

thread_local! {
    static LAST_DLERROR: RefCell<Option<CString>> = const { RefCell::new(None) };
}

fn set_dlerror(msg: impl Into<String>) {
    let s = msg.into();
    crate::crash::record_diag("dyld", &s);
    let c = CString::new(s).unwrap_or_else(|_| CString::new("dlopen error").unwrap());
    LAST_DLERROR.with(|slot| *slot.borrow_mut() = Some(c));
}

fn clear_dlerror() {
    LAST_DLERROR.with(|slot| *slot.borrow_mut() = None);
}

fn make_registered_image(image: MappedImage) -> RegisteredImage {
    let c_path = CString::new(image.path.to_string_lossy().as_bytes())
        .unwrap_or_else(|_| CString::new("").unwrap());
    let mut sorted_exports: Vec<(usize, CString)> = image
        .exports
        .iter()
        .filter_map(|(name, &addr)| {
            let stripped = name.strip_prefix('_').unwrap_or(name);
            CString::new(stripped).ok().map(|cs| (addr, cs))
        })
        .collect();
    sorted_exports.sort_by_key(|(addr, _)| *addr);
    RegisteredImage {
        image,
        c_path,
        sorted_exports,
    }
}

/// Register the loaded process (main image + startup dylibs) into the global dyld runtime
/// so runtime `dlopen`, `dlsym`, `dladdr`, and `_dyld_*` APIs can operate on live images.
///
/// Note: Ownership of the `MappedImage`s transfers into the global runtime so their mappings
/// remain valid for the entire lifetime of the process (including across `dlopen`/`dladdr`).
pub fn init_runtime(
    loaded: LoadedProcess,
    cpu_type: u32,
    rpaths: Vec<String>,
    prefix_root: Option<PathBuf>,
    resolver: Arc<dyn SymbolResolver + Send + Sync>,
    on_exec_ranges_added: Option<fn(&[ExecRange])>,
    on_objc_categories: Option<fn(&[usize])>,
) -> (usize, Vec<ExecRange>, Vec<usize>, Option<usize>, PathBuf) {
    let main_base = loaded.main_image.base_addr;
    let main_entry = loaded.main_image.entry_addr;
    let main_path = loaded.main_image.path.clone();
    let exe_dir = main_path
        .parent()
        .unwrap_or_else(|| Path::new("."))
        .to_path_buf();
    let all_exec_ranges = loaded.all_exec_ranges.clone();
    let all_init_funcs = loaded.all_init_funcs.clone();
    let all_objc_categories = loaded.all_objc_categories.clone();

    let mut images = Vec::new();
    let mut path_to_index = HashMap::new();
    let mut global_exports = HashMap::new();

    let mut add_img = |img: MappedImage| {
        let idx = images.len();
        let canon = img
            .path
            .canonicalize()
            .unwrap_or_else(|_| img.path.clone());
        for (k, &v) in &img.exports {
            global_exports.entry(k.clone()).or_insert(v);
        }
        path_to_index.insert(canon, idx);
        images.push(make_registered_image(img));
    };

    add_img(loaded.main_image);
    for d in loaded.dylibs {
        add_img(d);
    }

    let mut guard = RUNTIME.lock().unwrap();
    *guard = Some(DyldRuntime {
        cpu_type,
        exe_dir,
        prefix_root,
        rpaths,
        resolver: Some(resolver),
        on_exec_ranges_added,
        on_objc_categories,
        images,
        path_to_index,
        global_exports,
        sys_dylib_handles: Vec::new(),
    });
    drop(guard);

    if let Some(cb) = on_objc_categories {
        if !all_objc_categories.is_empty() {
            cb(&all_objc_categories);
        }
    }

    (
        main_base,
        all_exec_ranges,
        all_init_funcs,
        main_entry,
        main_path,
    )
}

/// Dynamically load a Mach-O `.dylib`, `.bundle`, or `.so` into the active process.
pub fn rt_dlopen(path: Option<&str>, mode: c_int) -> usize {
    if std::env::var("MACRUN_TRACE_DLOPEN").is_ok() {
        eprintln!("[macrun-dlopen] dlopen({path:?}, 0x{mode:x})");
    }
    clear_dlerror();

    let Some(raw_path) = path else {
        // dlopen(NULL, ...) returns a handle to the main process global namespace.
        return DARWIN_RTLD_DEFAULT;
    };

    if raw_path.is_empty() {
        return DARWIN_RTLD_DEFAULT;
    }

    // Virtual system dylibs (e.g. /usr/lib/libSystem.B.dylib, /System/Library/Frameworks/...)
    // If a real third-party Mach-O override is installed in the prefix (e.g. `/usr/lib/swift/libswiftCore.dylib`),
    // load it natively instead of returning a virtual thunk handle.
    if is_system_dylib(raw_path) {
        let has_prefix_macho = {
            let guard = RUNTIME.lock().unwrap();
            guard
                .as_ref()
                .and_then(|rt| resolve_prefix_system_macho(raw_path, rt.prefix_root.as_deref()))
                .is_some()
        };
        if !has_prefix_macho {
            let mut guard = RUNTIME.lock().unwrap();
            if let Some(ref mut rt) = *guard {
                if let Some(pos) = rt.sys_dylib_handles.iter().position(|p| p == raw_path) {
                    return SYSDYLIB_HANDLE_TAG | pos;
                }
                let idx = rt.sys_dylib_handles.len();
                rt.sys_dylib_handles.push(raw_path.to_string());
                return SYSDYLIB_HANDLE_TAG | idx;
            }
            return SYSDYLIB_HANDLE_TAG;
        }
    }

    // Resolve path on disk (prefix-aware, @rpath / @executable_path / @loader_path)
    let (
        resolved_path,
        cpu_type,
        exe_dir,
        prefix_root,
        rpaths,
        resolver,
        on_exec_ranges_added,
        on_objc_categories,
    ) = {
        let guard = RUNTIME.lock().unwrap();
        let Some(ref rt) = *guard else {
            set_dlerror("macrun dyld runtime not initialized");
            return 0;
        };

        let resolved = if is_system_dylib(raw_path) {
            resolve_prefix_system_macho(raw_path, rt.prefix_root.as_deref())
        } else {
            resolve_dylib_path_pub(
                raw_path,
                &rt.exe_dir,
                &rt.exe_dir,
                &rt.rpaths,
                rt.prefix_root.as_deref(),
            )
        };
        let Some(p) = resolved else {
            set_dlerror(format!("dlopen({raw_path}): image not found"));
            return 0;
        };

        // Already loaded? Return existing handle immediately.
        if let Some(&idx) = rt.path_to_index.get(&p) {
            return MACHO_HANDLE_TAG | idx;
        }

        let Some(ref res) = rt.resolver else {
            set_dlerror("no symbol resolver registered");
            return 0;
        };

        (
            p,
            rt.cpu_type,
            rt.exe_dir.clone(),
            rt.prefix_root.clone(),
            rt.rpaths.clone(),
            Arc::clone(res),
            rt.on_exec_ranges_added,
            rt.on_objc_categories,
        )
    };

    // Collect this image + any not-yet-loaded transitive non-system Mach-O dependencies.
    let already_loaded: HashSet<PathBuf> = {
        let guard = RUNTIME.lock().unwrap();
        guard
            .as_ref()
            .map(|rt| rt.path_to_index.keys().cloned().collect())
            .unwrap_or_default()
    };

    let mut visited = already_loaded;
    let mut owned_batch: Vec<(PathBuf, Vec<u8>)> = Vec::new();
    let mut queue: VecDeque<PathBuf> = VecDeque::new();
    visited.insert(resolved_path.clone());
    queue.push_back(resolved_path.clone());

    let mut local_rpaths = rpaths;

    while let Some(cur_path) = queue.pop_front() {
        let raw = match fs::read(&cur_path) {
            Ok(b) => b,
            Err(e) => {
                set_dlerror(format!("dlopen: failed reading {}: {e}", cur_path.display()));
                return 0;
            }
        };
        let macho = match MachO::parse_for_cpu(&raw, cpu_type) {
            Ok(m) => m,
            Err(e) => {
                set_dlerror(format!(
                    "dlopen: {} is not a valid Mach-O: {e}",
                    cur_path.display()
                ));
                return 0;
            }
        };
        for rp in &macho.rpaths {
            if !local_rpaths.contains(rp) {
                local_rpaths.push(rp.clone());
            }
        }
        let loader_dir = cur_path.parent().unwrap_or(&exe_dir).to_path_buf();
        for dep in &macho.dylibs {
            let dp_opt = if is_system_dylib(&dep.name) {
                resolve_prefix_system_macho(&dep.name, prefix_root.as_deref())
            } else {
                resolve_dylib_path_pub(
                    &dep.name,
                    &exe_dir,
                    &loader_dir,
                    &local_rpaths,
                    prefix_root.as_deref(),
                )
            };
            if let Some(dp) = dp_opt {
                if visited.insert(dp.clone()) {
                    queue.push_back(dp);
                }
            }
        }
        owned_batch.push((cur_path, raw));
    }

    // Phase 1: Map all new images RW and gather combined export map
    let mut combined_exports: HashMap<String, usize> = {
        let guard = RUNTIME.lock().unwrap();
        guard
            .as_ref()
            .map(|rt| rt.global_exports.clone())
            .unwrap_or_default()
    };

    let mut mapped_batch: Vec<MappedImage> = Vec::with_capacity(owned_batch.len());
    for (p, raw) in &owned_batch {
        let macho = match MachO::parse_for_cpu(raw, cpu_type) {
            Ok(m) => m,
            Err(e) => {
                set_dlerror(format!("dlopen parse failed for {}: {e}", p.display()));
                return 0;
            }
        };
        match map_segments_rw_pub(p, &macho) {
            Ok(img) => {
                for (k, &v) in &img.exports {
                    combined_exports.entry(k.clone()).or_insert(v);
                }
                mapped_batch.push(img);
            }
            Err(e) => {
                set_dlerror(format!("dlopen mmap failed for {}: {e}", p.display()));
                return 0;
            }
        }
    }

    // Phase 2: Apply fixups, TLVs, and mprotect
    for (idx, (_, raw)) in owned_batch.iter().enumerate() {
        let macho = match MachO::parse_for_cpu(raw, cpu_type) {
            Ok(m) => m,
            Err(e) => {
                set_dlerror(e.to_string());
                return 0;
            }
        };
        if let Err(e) = apply_fixups_and_protect_pub(
            &macho,
            &mut mapped_batch[idx],
            resolver.as_ref(),
            &combined_exports,
        ) {
            set_dlerror(format!("dlopen fixup failed: {e}"));
            return 0;
        }
    }

    // Collect newly mapped exec ranges, init funcs, and ObjC categories (dependencies before root)
    let mut new_exec_ranges = Vec::new();
    let mut new_init_funcs = Vec::new();
    let mut new_objc_categories = Vec::new();
    for img in mapped_batch.iter().rev() {
        new_exec_ranges.extend(img.exec_ranges.iter().cloned());
        new_init_funcs.extend(img.init_funcs.iter().copied());
        new_objc_categories.extend(img.objc_categories.iter().copied());
    }

    // Register new exec ranges with the SUD backend BEFORE running any initializers!
    if let Some(cb) = on_exec_ranges_added {
        cb(&new_exec_ranges);
    }

    if let Some(cb) = on_objc_categories {
        if !new_objc_categories.is_empty() {
            cb(&new_objc_categories);
        }
    }

    // Commit images into global runtime (release lock before running initializers to avoid deadlock!)
    let root_handle = {
        let mut guard = RUNTIME.lock().unwrap();
        let Some(ref mut rt) = *guard else {
            return 0;
        };
        let is_global = (mode & DARWIN_RTLD_GLOBAL) != 0 || mode == 0;
        let first_idx = rt.images.len();
        for img in mapped_batch {
            let idx = rt.images.len();
            let canon = img.path.canonicalize().unwrap_or_else(|_| img.path.clone());
            if is_global {
                for (k, &v) in &img.exports {
                    rt.global_exports.entry(k.clone()).or_insert(v);
                }
            }
            rt.path_to_index.insert(canon, idx);
            rt.images.push(make_registered_image(img));
        }
        MACHO_HANDLE_TAG | first_idx
    };

    // Phase 3: Run module initializers (`__mod_init_func`) for the newly loaded images
    for init_addr in new_init_funcs {
        let init_fn: extern "C" fn(
            c_int,
            *const *const c_char,
            *const *const c_char,
            *const *const c_char,
            *const c_void,
        ) = unsafe { core::mem::transmute(init_addr) };
        init_fn(
            0,
            core::ptr::null(),
            core::ptr::null(),
            core::ptr::null(),
            core::ptr::null(),
        );
    }

    root_handle
}

/// Resolve a C symbol name (automatically checking Mach-O leading-underscore `_name`) from a handle.
pub fn rt_dlsym(handle: usize, symbol: &str) -> usize {
    if std::env::var("MACRUN_TRACE_DLOPEN").is_ok() {
        eprintln!("[macrun-dlopen] dlsym(0x{handle:x}, \"{symbol}\")");
    }
    clear_dlerror();
    let underscored = if symbol.starts_with('_') {
        symbol.to_string()
    } else {
        format!("_{symbol}")
    };

    let guard = RUNTIME.lock().unwrap();
    let Some(ref rt) = *guard else {
        set_dlerror("macrun dyld runtime not initialized");
        return 0;
    };

    // 1. Specific Mach-O image handle
    if (handle & HANDLE_MASK) == MACHO_HANDLE_TAG {
        let idx = handle & INDEX_MASK;
        if let Some(reg) = rt.images.get(idx) {
            if let Some(&addr) = reg
                .image
                .exports
                .get(&underscored)
                .or_else(|| reg.image.exports.get(symbol))
            {
                return addr;
            }
        }
        // Fallback to global exports / resolver (for re-exported symbols)
        if let Some(&addr) = rt
            .global_exports
            .get(&underscored)
            .or_else(|| rt.global_exports.get(symbol))
        {
            return addr;
        }
        if let Some(ref res) = rt.resolver {
            if let Some(addr) = res
                .resolve(None, &underscored)
                .or_else(|| res.resolve(None, symbol))
            {
                return addr;
            }
        }
        set_dlerror(format!("dlsym: symbol '{symbol}' not found"));
        return 0;
    }

    // 2. Virtual system dylib handle
    if (handle & HANDLE_MASK) == SYSDYLIB_HANDLE_TAG {
        let idx = handle & INDEX_MASK;
        let hint = rt.sys_dylib_handles.get(idx).map(|s| s.as_str());
        if let Some(ref res) = rt.resolver {
            if let Some(addr) = res
                .resolve(hint, &underscored)
                .or_else(|| res.resolve(hint, symbol))
            {
                return addr;
            }
        }
        set_dlerror(format!(
            "dlsym: symbol '{symbol}' not found in {}",
            hint.unwrap_or("system dylib")
        ));
        return 0;
    }

    // 3. Special Darwin pseudo-handles (RTLD_DEFAULT, RTLD_SELF, RTLD_NEXT, RTLD_MAIN_ONLY, NULL)
    if handle == 0
        || handle == DARWIN_RTLD_DEFAULT
        || handle == DARWIN_RTLD_SELF
        || handle == DARWIN_RTLD_NEXT
    {
        if let Some(&addr) = rt
            .global_exports
            .get(&underscored)
            .or_else(|| rt.global_exports.get(symbol))
        {
            return addr;
        }
        if let Some(ref res) = rt.resolver {
            if let Some(addr) = res
                .resolve(None, &underscored)
                .or_else(|| res.resolve(None, symbol))
            {
                return addr;
            }
        }
        set_dlerror(format!("dlsym(RTLD_DEFAULT): symbol '{symbol}' not found"));
        return 0;
    }

    if handle == DARWIN_RTLD_MAIN_ONLY {
        if let Some(main_reg) = rt.images.first() {
            if let Some(&addr) = main_reg
                .image
                .exports
                .get(&underscored)
                .or_else(|| main_reg.image.exports.get(symbol))
            {
                return addr;
            }
        }
        set_dlerror(format!("dlsym(RTLD_MAIN_ONLY): symbol '{symbol}' not found"));
        return 0;
    }

    set_dlerror(format!("dlsym: unknown handle 0x{handle:x}"));
    0
}

pub fn rt_dlclose(_handle: usize) -> c_int {
    // Keep loaded Mach-O images mapped (matches macOS dyld behavior for dylibs with static state/TLVs)
    0
}

pub fn rt_dlerror() -> *const c_char {
    LAST_DLERROR.with(|slot| {
        // Keep the most recent CString alive until the next dlerror/dlopen call
        // Wait: POSIX allows dlerror() to return NULL on second consecutive call.
        match slot.borrow_mut().take() {
            Some(c) => {
                // Leak small diagnostic error string? Better: store in a secondary "returned" TLS slot!
                LAST_RETURNED_DLERROR.with(|ret_slot| {
                    *ret_slot.borrow_mut() = Some(c);
                    ret_slot
                        .borrow()
                        .as_ref()
                        .map(|s| s.as_ptr())
                        .unwrap_or(core::ptr::null())
                })
            }
            None => core::ptr::null(),
        }
    })
}

thread_local! {
    static LAST_RETURNED_DLERROR: RefCell<Option<CString>> = const { RefCell::new(None) };
}

fn dladdr_lookup_in_runtime(
    rt: &DyldRuntime,
    addr: usize,
    info: *mut DarwinDlInfo,
    slide_out: *mut isize,
) -> c_int {
    for reg in &rt.images {
        let start = reg.image.base_addr;
        let end = start + reg.image.map_size;
        if addr >= start && addr < end {
            // Find greatest exported symbol with saddr <= addr
            let (sname, saddr) = match reg.sorted_exports.binary_search_by_key(&addr, |(a, _)| *a) {
                Ok(i) => (reg.sorted_exports[i].1.as_ptr(), reg.sorted_exports[i].0),
                Err(i) if i > 0 => (
                    reg.sorted_exports[i - 1].1.as_ptr(),
                    reg.sorted_exports[i - 1].0,
                ),
                _ => (core::ptr::null(), 0),
            };
            unsafe {
                (*info).dli_fname = reg.c_path.as_ptr();
                (*info).dli_fbase = start as *mut c_void;
                (*info).dli_sname = sname;
                (*info).dli_saddr = saddr as *mut c_void;
                if !slide_out.is_null() {
                    *slide_out = reg.image.slide as isize;
                }
            }
            return 1;
        }
    }
    0
}

/// Populate `Dl_info` for an address inside any loaded Mach-O image. Returns 1 on match, 0 otherwise.
pub fn rt_dladdr(addr: usize, info: *mut DarwinDlInfo) -> c_int {
    if info.is_null() || addr == 0 {
        return 0;
    }
    let guard = RUNTIME.lock().unwrap();
    let Some(ref rt) = *guard else {
        return 0;
    };
    dladdr_lookup_in_runtime(rt, addr, info, core::ptr::null_mut())
}

/// Non-blocking `dladdr` safe for use inside signal handlers (`RUNTIME.try_lock()`).
/// Never panics or blocks on a contended mutex.
pub fn try_rt_dladdr(addr: usize, info: *mut DarwinDlInfo) -> c_int {
    try_rt_dladdr_with_slide(addr, info, core::ptr::null_mut())
}

/// Non-blocking `dladdr` plus image `slide` safe for use inside signal handlers.
pub fn try_rt_dladdr_with_slide(
    addr: usize,
    info: *mut DarwinDlInfo,
    slide_out: *mut isize,
) -> c_int {
    if info.is_null() || addr == 0 {
        return 0;
    }
    let Ok(guard) = RUNTIME.try_lock() else {
        return 0;
    };
    let Some(ref rt) = *guard else {
        return 0;
    };
    dladdr_lookup_in_runtime(rt, addr, info, slide_out)
}

// ============================================================================
// `_dyld_*` Image Introspection APIs
// ============================================================================

pub fn rt_dyld_image_count() -> u32 {
    let guard = RUNTIME.lock().unwrap();
    guard.as_ref().map(|rt| rt.images.len() as u32).unwrap_or(0)
}

pub fn rt_dyld_get_image_header(idx: u32) -> *const c_void {
    let guard = RUNTIME.lock().unwrap();
    guard
        .as_ref()
        .and_then(|rt| rt.images.get(idx as usize))
        .map(|reg| reg.image.base_addr as *const c_void)
        .unwrap_or(core::ptr::null())
}

pub fn rt_dyld_get_image_name(idx: u32) -> *const c_char {
    let guard = RUNTIME.lock().unwrap();
    guard
        .as_ref()
        .and_then(|rt| rt.images.get(idx as usize))
        .map(|reg| reg.c_path.as_ptr())
        .unwrap_or(core::ptr::null())
}

pub fn rt_dyld_get_image_vmaddr_slide(idx: u32) -> isize {
    let guard = RUNTIME.lock().unwrap();
    guard
        .as_ref()
        .and_then(|rt| rt.images.get(idx as usize))
        .map(|reg| reg.image.slide as isize)
        .unwrap_or(0)
}
