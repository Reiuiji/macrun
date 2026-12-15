//! Userspace Mach-O loader, recursive transitive dylib linker, and chained fixups binder.

use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::CString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use darwin_macho::{
    BIND_TYPE_POINTER, DYLD_CHAINED_PTR_64, DYLD_CHAINED_PTR_64_OFFSET,
    EXPORT_SYMBOL_FLAGS_KIND_ABSOLUTE, EXPORT_SYMBOL_FLAGS_KIND_MASK, EntryPoint,
    INDIRECT_SYMBOL_ABS, INDIRECT_SYMBOL_LOCAL, MachO, N_ABS, N_EXT, N_SECT, N_STAB, N_TYPE,
    REBASE_TYPE_POINTER, S_INIT_FUNC_OFFSETS, S_LAZY_SYMBOL_POINTERS, S_MOD_INIT_FUNC_POINTERS,
    S_NON_LAZY_SYMBOL_POINTERS, S_THREAD_LOCAL_REGULAR, S_THREAD_LOCAL_VARIABLES,
    S_THREAD_LOCAL_ZEROFILL, VM_PROT_EXECUTE, VM_PROT_READ, VM_PROT_WRITE,
};

unsafe extern "C" {
    fn pthread_key_create(key: *mut u32, destructor: Option<extern "C" fn(*mut core::ffi::c_void)>) -> i32;
    fn pthread_getspecific(key: u32) -> *mut core::ffi::c_void;
    fn pthread_setspecific(key: u32, value: *const core::ffi::c_void) -> i32;
    fn calloc(nmemb: usize, size: usize) -> *mut core::ffi::c_void;
    fn free(ptr: *mut core::ffi::c_void);
    fn mmap(
        addr: *mut core::ffi::c_void,
        length: usize,
        prot: i32,
        flags: i32,
        fd: i32,
        offset: i64,
    ) -> *mut core::ffi::c_void;
    fn munmap(addr: *mut core::ffi::c_void, length: usize) -> i32;
    fn mprotect(addr: *mut core::ffi::c_void, len: usize, prot: i32) -> i32;
}

const PROT_NONE: i32 = 0x0;
const PROT_READ: i32 = 0x1;
const PROT_WRITE: i32 = 0x2;
const PROT_EXEC: i32 = 0x4;
const MAP_PRIVATE: i32 = 0x02;
const MAP_ANONYMOUS: i32 = 0x20;
const MAP_FAILED: usize = usize::MAX;
const PAGE_SIZE: u64 = 4096;

/// Trait implemented by `darwin-libs` to provide native ABI thunks for system dylibs.
pub trait SymbolResolver {
    fn resolve(&self, dylib_hint: Option<&str>, symbol: &str) -> Option<usize>;
}

#[derive(Debug, Clone)]
pub struct ExecRange {
    pub start: usize,
    pub end: usize,
}

#[derive(Debug)]
pub struct MappedImage {
    pub path: PathBuf,
    pub base_addr: usize,
    pub map_size: usize,
    pub preferred_base: u64,
    pub slide: i64,
    pub entry_addr: Option<usize>,
    pub stack_size: u64,
    pub exec_ranges: Vec<ExecRange>,
    pub init_funcs: Vec<usize>,
    pub objc_categories: Vec<usize>,
    pub exports: HashMap<String, usize>,
    pub unresolved_symbols: Vec<String>,
    pub eh_frame_buf: Option<Box<[u8]>>,
}

impl Drop for MappedImage {
    fn drop(&mut self) {
        if let Some(ref buf) = self.eh_frame_buf {
            crate::unwind::deregister_eh_frame(buf);
        }
        if self.base_addr != 0 && self.map_size > 0 {
            unsafe {
                munmap(self.base_addr as *mut core::ffi::c_void, self.map_size);
            }
        }
    }
}

#[derive(Debug)]
pub struct LoadedProcess {
    pub main_image: MappedImage,
    pub dylibs: Vec<MappedImage>,
    pub all_exec_ranges: Vec<ExecRange>,
    pub all_init_funcs: Vec<usize>,
    pub all_objc_categories: Vec<usize>,
}

#[derive(Debug)]
pub struct TransitiveAudit {
    pub bundled_dylibs: Vec<PathBuf>,
    pub missing_dylibs: Vec<String>,
    pub total_imports: usize,
    pub resolved_by_bundled: usize,
    pub resolved_by_thunks: usize,
    pub unresolved_by_dylib: HashMap<String, Vec<String>>,
}

#[repr(C)]
pub struct TlvDescriptor {
    thunk: usize,
    key: usize,
    offset: usize,
}

#[derive(Clone, Copy)]
struct TlvTemplate {
    init_addr: usize,
    init_size: usize,
    total_size: usize,
}

static TLV_TEMPLATES: Mutex<Option<HashMap<u32, TlvTemplate>>> = Mutex::new(None);

extern "C" fn tlv_free_destructor(ptr: *mut core::ffi::c_void) {
    if !ptr.is_null() {
        unsafe { free(ptr) };
    }
}

extern "C" fn darwin_tlv_get_addr_inner(desc: *mut TlvDescriptor) -> *mut core::ffi::c_void {
    if desc.is_null() {
        return core::ptr::null_mut();
    }
    let key = unsafe { (*desc).key } as u32;
    let offset = unsafe { (*desc).offset };
    let mut base = unsafe { pthread_getspecific(key) };
    if base.is_null() {
        let tmpl = {
            let guard = TLV_TEMPLATES.lock().unwrap();
            guard
                .as_ref()
                .and_then(|m| m.get(&key).copied())
                .unwrap_or(TlvTemplate {
                    init_addr: 0,
                    init_size: 0,
                    total_size: 4096,
                })
        };
        let alloc_size = tmpl.total_size.max(offset + 64).max(64);
        base = unsafe { calloc(1, alloc_size) };
        if !base.is_null() && tmpl.init_addr != 0 && tmpl.init_size > 0 {
            unsafe {
                core::ptr::copy_nonoverlapping(
                    tmpl.init_addr as *const u8,
                    base as *mut u8,
                    tmpl.init_size.min(alloc_size),
                );
            }
        }
        unsafe { pthread_setspecific(key, base) };
    }
    unsafe { (base as *mut u8).add(offset) as *mut core::ffi::c_void }
}

/// Real macOS Mach-O Thread-Local Variable (TLV) accessor (`tlv_get_addr`).
/// Apple's x86_64 TLV ABI requires preserving ALL caller-saved GPRs and XMM registers
/// (except `rax` return value), unlike standard System V `extern "C"`.
#[cfg(target_arch = "x86_64")]
#[unsafe(naked)]
pub unsafe extern "C" fn darwin_tlv_get_addr(_desc: *mut TlvDescriptor) -> *mut core::ffi::c_void {
    core::arch::naked_asm!(
        "push rbp",
        "mov rbp, rsp",
        "push rdi",
        "push rsi",
        "push rdx",
        "push rcx",
        "push r8",
        "push r9",
        "push r10",
        "push r11",
        "sub rsp, 128",
        "movdqu [rsp + 0],   xmm0",
        "movdqu [rsp + 16],  xmm1",
        "movdqu [rsp + 32],  xmm2",
        "movdqu [rsp + 48],  xmm3",
        "movdqu [rsp + 64],  xmm4",
        "movdqu [rsp + 80],  xmm5",
        "movdqu [rsp + 96],  xmm6",
        "movdqu [rsp + 112], xmm7",
        "call {inner}",
        "movdqu xmm0, [rsp + 0]",
        "movdqu xmm1, [rsp + 16]",
        "movdqu xmm2, [rsp + 32]",
        "movdqu xmm3, [rsp + 48]",
        "movdqu xmm4, [rsp + 64]",
        "movdqu xmm5, [rsp + 80]",
        "movdqu xmm6, [rsp + 96]",
        "movdqu xmm7, [rsp + 112]",
        "add rsp, 128",
        "pop r11",
        "pop r10",
        "pop r9",
        "pop r8",
        "pop rcx",
        "pop rdx",
        "pop rsi",
        "pop rdi",
        "pop rbp",
        "ret",
        inner = sym darwin_tlv_get_addr_inner,
    );
}

#[cfg(not(target_arch = "x86_64"))]
pub extern "C" fn darwin_tlv_get_addr(desc: *mut TlvDescriptor) -> *mut core::ffi::c_void {
    darwin_tlv_get_addr_inner(desc)
}

fn initialize_image_tlvs(macho: &MachO<'_>, slide: i64) {
    let mut init_start = u64::MAX;
    let mut init_end = 0u64;
    let mut bss_end = 0u64;
    let mut tlv_var_sections: Vec<(u64, u64)> = Vec::new();

    for seg in &macho.segments {
        if seg.segname == "__PAGEZERO" {
            continue;
        }
        for sec in &seg.sections {
            match sec.section_type() {
                S_THREAD_LOCAL_REGULAR => {
                    init_start = init_start.min(sec.addr);
                    init_end = init_end.max(sec.addr + sec.size);
                    bss_end = bss_end.max(sec.addr + sec.size);
                }
                S_THREAD_LOCAL_ZEROFILL => {
                    init_start = init_start.min(sec.addr);
                    bss_end = bss_end.max(sec.addr + sec.size);
                }
                S_THREAD_LOCAL_VARIABLES => {
                    tlv_var_sections.push((sec.addr, sec.size));
                }
                _ => {}
            }
        }
    }

    if tlv_var_sections.is_empty() {
        return;
    }

    let mut key: u32 = 0;
    let rc = unsafe { pthread_key_create(&mut key, Some(tlv_free_destructor)) };
    if rc != 0 {
        return;
    }

    let (init_addr, init_size, total_size) = if init_start != u64::MAX && bss_end >= init_start {
        let i_addr = init_start.wrapping_add(slide as u64) as usize;
        let i_size = init_end.saturating_sub(init_start) as usize;
        let t_size = (bss_end - init_start) as usize;
        (i_addr, i_size, t_size)
    } else {
        (0, 0, 4096)
    };

    {
        let mut guard = TLV_TEMPLATES.lock().unwrap();
        guard.get_or_insert_with(HashMap::new).insert(
            key,
            TlvTemplate {
                init_addr,
                init_size,
                total_size,
            },
        );
    }

    let thunk_addr = darwin_tlv_get_addr as *const () as usize;
    for (sec_addr, sec_size) in tlv_var_sections {
        let count = (sec_size / 24) as usize;
        for i in 0..count {
            let desc_addr = (sec_addr + (i as u64) * 24).wrapping_add(slide as u64) as *mut TlvDescriptor;
            unsafe {
                (*desc_addr).thunk = thunk_addr;
                (*desc_addr).key = key as usize;
            }
        }
    }
}

/// Global storage for dynamically generated x86_64 unresolved-symbol trampolines so
/// calling a missing macOS API prints the exact symbol name instead of segfaulting.
struct StubArena {
    stubs: HashMap<String, usize>,
    _names: Vec<CString>,
    _pages: Vec<usize>,
    cursor: usize,
    page_end: usize,
}

static STUB_ARENA: Mutex<Option<StubArena>> = Mutex::new(None);

extern "C" fn report_unresolved_symbol_inner(
    name_ptr: *const core::ffi::c_char,
    caller_rip: usize,
    caller_rsp: usize,
    caller_rbp: usize,
) -> ! {
    crate::crash::record_unresolved_symbol_crash(name_ptr, caller_rip, caller_rsp, caller_rbp)
}

#[cfg(target_arch = "x86_64")]
#[unsafe(naked)]
unsafe extern "C" fn report_unresolved_symbol(_name_ptr: *const core::ffi::c_char) -> ! {
    core::arch::naked_asm!(
        "mov rsi, [rsp]",
        "lea rdx, [rsp + 8]",
        "mov rcx, rbp",
        "and rsp, -16",
        "call {inner}",
        "ud2",
        inner = sym report_unresolved_symbol_inner,
    );
}

#[cfg(not(target_arch = "x86_64"))]
extern "C" fn report_unresolved_symbol(name_ptr: *const core::ffi::c_char) -> ! {
    report_unresolved_symbol_inner(name_ptr, 0, 0, 0)
}

#[cfg(target_arch = "x86_64")]
fn get_or_create_unresolved_stub(symbol: &str) -> usize {
    let mut guard = STUB_ARENA.lock().unwrap();
    let arena = guard.get_or_insert_with(|| StubArena {
        stubs: HashMap::new(),
        _names: Vec::new(),
        _pages: Vec::new(),
        cursor: 0,
        page_end: 0,
    });
    if let Some(&addr) = arena.stubs.get(symbol) {
        return addr;
    }

    const STUB_LEN: usize = 24;
    if arena.cursor + STUB_LEN > arena.page_end {
        let page = unsafe {
            mmap(
                core::ptr::null_mut(),
                PAGE_SIZE as usize,
                PROT_READ | PROT_WRITE | PROT_EXEC,
                MAP_PRIVATE | MAP_ANONYMOUS,
                -1,
                0,
            )
        };
        assert_ne!(page as usize, MAP_FAILED, "failed to allocate stub page");
        arena._pages.push(page as usize);
        arena.cursor = page as usize;
        arena.page_end = page as usize + PAGE_SIZE as usize;
    }

    let cstr = CString::new(symbol).unwrap_or_else(|_| CString::new("?").unwrap());
    let name_ptr = cstr.as_ptr() as u64;
    arena._names.push(cstr);

    let handler_ptr = report_unresolved_symbol as *const () as u64;
    let stub_addr = arena.cursor;
    arena.cursor += STUB_LEN;

    let mut code = [0x90u8; STUB_LEN];
    code[0] = 0x48;
    code[1] = 0xbf;
    code[2..10].copy_from_slice(&name_ptr.to_le_bytes());
    code[10] = 0x48;
    code[11] = 0xb8;
    code[12..20].copy_from_slice(&handler_ptr.to_le_bytes());
    code[20] = 0xff;
    code[21] = 0xe0;

    unsafe {
        core::ptr::copy_nonoverlapping(code.as_ptr(), stub_addr as *mut u8, STUB_LEN);
    }

    arena.stubs.insert(symbol.to_string(), stub_addr);
    stub_addr
}

#[cfg(not(target_arch = "x86_64"))]
fn get_or_create_unresolved_stub(_symbol: &str) -> usize {
    report_unresolved_symbol as *const () as usize
}

fn page_align_down(v: u64) -> u64 {
    v & !(PAGE_SIZE - 1)
}

fn page_align_up(v: u64) -> u64 {
    (v + PAGE_SIZE - 1) & !(PAGE_SIZE - 1)
}

fn vm_prot_to_linux(prot: u32) -> i32 {
    let mut p = PROT_NONE;
    if (prot & VM_PROT_READ) != 0 {
        p |= PROT_READ;
    }
    if (prot & VM_PROT_WRITE) != 0 {
        p |= PROT_WRITE;
    }
    if (prot & VM_PROT_EXECUTE) != 0 {
        p |= PROT_EXEC;
    }
    p
}

/// Check if a dylib install name is a macOS system library handled by our native thunks.
pub fn is_system_dylib(name: &str) -> bool {
    name.starts_with("/usr/lib/")
        || name.starts_with("/System/Library/")
        || name == "libSystem.B.dylib"
}

/// Core Darwin syscall / ObjC / dyld boundary libraries that must stay on native `macrun` thunks
/// unless `MACRUN_OVERRIDE_CORE_SYSTEM=1` is explicitly set.
fn is_core_boundary_dylib(name: &str) -> bool {
    name == "libSystem.B.dylib"
        || name == "/usr/lib/libSystem.B.dylib"
        || name.starts_with("/usr/lib/system/")
        || name == "/usr/lib/libobjc.A.dylib"
        || name == "/usr/lib/libdyld.dylib"
}

/// Returns true if `path` starts with a 64-bit Mach-O or Universal/Fat Mach-O magic number.
/// Used to distinguish real installed Mach-O dylibs (e.g. `/usr/lib/swift/libswiftCore.dylib`)
/// from abstract text marker files created by `macrun version create`.
pub fn is_macho_file(path: &Path) -> bool {
    use std::io::Read;
    let Ok(mut f) = fs::File::open(path) else {
        return false;
    };
    let mut magic = [0u8; 4];
    if f.read_exact(&mut magic).is_err() {
        return false;
    }
    matches!(
        magic,
        [0xcf, 0xfa, 0xed, 0xfe] // MH_MAGIC_64 (LE)
            | [0xfe, 0xed, 0xfa, 0xcf] // MH_CIGAM_64 (BE)
            | [0xca, 0xfe, 0xba, 0xbe] // FAT_MAGIC
            | [0xbe, 0xba, 0xfe, 0xca] // FAT_CIGAM
            | [0xca, 0xfe, 0xba, 0xbf] // FAT_MAGIC_64
            | [0xbf, 0xba, 0xfe, 0xca] // FAT_CIGAM_64
    )
}

/// Explicit per-library override mode for swapping between Rust native thunks (`Native`)
/// and real Apple/open-source Mach-O binaries installed in a prefix (`Macho`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LibOverrideMode {
    /// Force macrun's Rust native thunk / Linux host bridge even if a prefix Mach-O exists.
    Native,
    /// Force loading the real Mach-O binary from the prefix (including core boundary libs).
    Macho,
}

fn match_lib_override_entry(install_name: &str, base: &str, key: &str) -> bool {
    let k = key.trim();
    if k.is_empty() {
        return false;
    }
    let base_no_ext = base.strip_suffix(".dylib").unwrap_or(base);
    install_name.eq_ignore_ascii_case(k)
        || base.eq_ignore_ascii_case(k)
        || base_no_ext.eq_ignore_ascii_case(k)
        || install_name.contains(&format!("/{k}.framework/"))
}

/// Resolve an explicit override for `install_name` from `MACRUN_LIB_OVERRIDES`
/// (e.g. `libswiftCore=native,Foundation=macho`) or `<prefix>/macrun_lib_overrides.conf`.
pub fn lookup_lib_override(install_name: &str, prefix_root: Option<&Path>) -> Option<LibOverrideMode> {
    let base = Path::new(install_name)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(install_name);

    let parse_mode = |val: &str| match val.trim().to_ascii_lowercase().as_str() {
        "native" | "rust" | "builtin" | "thunk" => Some(LibOverrideMode::Native),
        "macho" | "apple" | "prefix" | "external" => Some(LibOverrideMode::Macho),
        _ => None,
    };

    // 1. Environment variable takes precedence: MACRUN_LIB_OVERRIDES="libA=native,libB=macho"
    if let Ok(env_val) = std::env::var("MACRUN_LIB_OVERRIDES") {
        for entry in env_val.split(',') {
            if let Some((k, v)) = entry.split_once('=') {
                if match_lib_override_entry(install_name, base, k) {
                    if let Some(m) = parse_mode(v) {
                        return Some(m);
                    }
                }
            }
        }
    }

    // 2. Prefix-persistent config: <prefix>/macrun_lib_overrides.conf
    if let Some(root) = prefix_root {
        let cfg = root.join("macrun_lib_overrides.conf");
        if let Ok(text) = std::fs::read_to_string(&cfg) {
            for line in text.lines() {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                if let Some((k, v)) = line.split_once('=') {
                    if match_lib_override_entry(install_name, base, k) {
                        if let Some(m) = parse_mode(v) {
                            return Some(m);
                        }
                    }
                }
            }
        }
    }
    None
}

/// Resolve a system/runtime library (such as `/usr/lib/swift/libswiftCore.dylib` or a third-party
/// open-source Darwin Mach-O library) if a real Mach-O binary is installed inside `prefix_root`.
/// Abstract text markers and missing files return `None` so execution falls back to native thunks.
pub fn resolve_prefix_system_macho(
    install_name: &str,
    prefix_root: Option<&Path>,
) -> Option<PathBuf> {
    if std::env::var_os("MACRUN_DISABLE_PREFIX_DYLIBS").is_some() {
        return None;
    }
    let root = prefix_root?;
    if !is_system_dylib(install_name) {
        return None;
    }
    let explicit_override = lookup_lib_override(install_name, Some(root));
    if explicit_override == Some(LibOverrideMode::Native) {
        return None;
    }
    if explicit_override != Some(LibOverrideMode::Macho) {
        if let Ok(filter) = std::env::var("MACRUN_OVERRIDE_DYLIBS") {
            let filter = filter.trim();
            if !filter.is_empty() {
                let base = Path::new(install_name)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or(install_name);
                let allowed = filter.split(',').any(|tok| {
                    let t = tok.trim();
                    !t.is_empty() && (install_name.contains(t) || base.eq_ignore_ascii_case(t))
                });
                if !allowed {
                    return None;
                }
            }
        }
        if is_core_boundary_dylib(install_name)
            && std::env::var_os("MACRUN_OVERRIDE_CORE_SYSTEM").is_none()
        {
            return None;
        }
    }
    if let Some(stripped) = install_name.strip_prefix('/') {
        let candidate = root.join(stripped);
        if candidate.is_file() && is_macho_file(&candidate) {
            return Some(candidate.canonicalize().unwrap_or(candidate));
        }
    }
    // Also allow dropping third-party Mach-O dylibs into `<prefix>/usr/local/lib/<basename>`
    if let Some(base) = Path::new(install_name).file_name() {
        let local_candidate = root.join("usr").join("local").join("lib").join(base);
        if local_candidate.is_file() && is_macho_file(&local_candidate) {
            return Some(local_candidate.canonicalize().unwrap_or(local_candidate));
        }
    }
    None
}

fn resolve_dylib_path(
    install_name: &str,
    exe_dir: &Path,
    loader_dir: &Path,
    rpaths: &[String],
    prefix_root: Option<&Path>,
) -> Option<PathBuf> {
    if let Some(rest) = install_name.strip_prefix("@executable_path/") {
        let p = exe_dir.join(rest);
        if p.is_file() {
            return Some(p.canonicalize().unwrap_or(p));
        }
    } else if let Some(rest) = install_name.strip_prefix("@loader_path/") {
        let p = loader_dir.join(rest);
        if p.is_file() {
            return Some(p.canonicalize().unwrap_or(p));
        }
    } else if let Some(rest) = install_name.strip_prefix("@rpath/") {
        for rp in rpaths {
            let expanded = if let Some(r) = rp.strip_prefix("@executable_path/") {
                exe_dir.join(r)
            } else if rp == "@executable_path" {
                exe_dir.to_path_buf()
            } else if let Some(r) = rp.strip_prefix("@loader_path/") {
                loader_dir.join(r)
            } else if rp == "@loader_path" {
                loader_dir.to_path_buf()
            } else {
                PathBuf::from(rp)
            };
            let candidate = expanded.join(rest);
            if candidate.is_file() {
                return Some(candidate.canonicalize().unwrap_or(candidate));
            }
        }
        // Standard `.app/Contents/Frameworks` fallback
        if let Some(contents) = exe_dir.parent() {
            let fw = contents.join("Frameworks").join(rest);
            if fw.is_file() {
                return Some(fw.canonicalize().unwrap_or(fw));
            }
        }
        let sibling = loader_dir.join(rest);
        if sibling.is_file() {
            return Some(sibling.canonicalize().unwrap_or(sibling));
        }
    } else {
        if let Some(root) = prefix_root {
            if let Some(stripped) = install_name.strip_prefix('/') {
                let candidate = root.join(stripped);
                if candidate.is_file() {
                    return Some(candidate.canonicalize().unwrap_or(candidate));
                }
            }
        }
        let p = PathBuf::from(install_name);
        if p.is_file() {
            return Some(p.canonicalize().unwrap_or(p));
        }
    }
    None
}

struct ParsedImageOwned {
    path: PathBuf,
    raw: Vec<u8>,
}

/// Discover all transitive non-system Mach-O dylibs reachable from `main_path`.
fn collect_transitive_images(
    main_path: &Path,
    cpu_type: u32,
    prefix_root: Option<&Path>,
) -> Result<(Vec<ParsedImageOwned>, Vec<String>), String> {
    let exe_dir = main_path.parent().unwrap_or_else(|| Path::new("."));
    let main_canon = main_path
        .canonicalize()
        .unwrap_or_else(|_| main_path.to_path_buf());

    let main_raw =
        fs::read(&main_canon).map_err(|e| format!("failed to read {}: {e}", main_path.display()))?;
    let main_macho = MachO::parse_for_cpu(&main_raw, cpu_type)
        .map_err(|e| format!("failed to parse Mach-O {}: {e}", main_path.display()))?;

    let mut all_rpaths: Vec<String> = main_macho.rpaths.clone();
    let mut visited: HashSet<PathBuf> = HashSet::new();
    visited.insert(main_canon.clone());

    let mut queue: VecDeque<(PathBuf, Vec<String>, Vec<String>)> = VecDeque::new();
    queue.push_back((
        exe_dir.to_path_buf(),
        main_macho.rpaths.clone(),
        main_macho.dylibs.iter().map(|d| d.name.clone()).collect(),
    ));

    let mut images: Vec<ParsedImageOwned> = vec![ParsedImageOwned {
        path: main_canon,
        raw: main_raw,
    }];
    let mut missing_dylibs: Vec<String> = Vec::new();

    while let Some((loader_dir, local_rpaths, dylib_names)) = queue.pop_front() {
        let mut combined_rpaths = local_rpaths;
        for rp in &all_rpaths {
            if !combined_rpaths.contains(rp) {
                combined_rpaths.push(rp.clone());
            }
        }

        for dname in dylib_names {
            let is_sys = is_system_dylib(&dname);
            let resolved_path = if is_sys {
                match resolve_prefix_system_macho(&dname, prefix_root) {
                    Some(p) => Some(p),
                    None => continue,
                }
            } else {
                resolve_dylib_path(&dname, exe_dir, &loader_dir, &combined_rpaths, prefix_root)
            };
            if let Some(dpath) = resolved_path {
                if !visited.insert(dpath.clone()) {
                    continue;
                }
                let raw = fs::read(&dpath)
                    .map_err(|e| format!("failed to read dylib {}: {e}", dpath.display()))?;
                let dmacho = match MachO::parse_for_cpu(&raw, cpu_type) {
                    Ok(m) => m,
                    Err(e) if is_sys => {
                        eprintln!(
                            "[macrun-dyld] skipping incompatible prefix override {} ({e}); falling back to native thunks",
                            dpath.display()
                        );
                        continue;
                    }
                    Err(e) => {
                        return Err(format!("failed to parse dylib {}: {e}", dpath.display()));
                    }
                };
                for rp in &dmacho.rpaths {
                    if !all_rpaths.contains(rp) {
                        all_rpaths.push(rp.clone());
                    }
                }
                let next_loader_dir = dpath.parent().unwrap_or(exe_dir).to_path_buf();
                let next_rpaths = dmacho.rpaths.clone();
                let next_deps = dmacho.dylibs.iter().map(|d| d.name.clone()).collect();
                queue.push_back((next_loader_dir, next_rpaths, next_deps));
                images.push(ParsedImageOwned { path: dpath, raw });
            } else if !missing_dylibs.contains(&dname) {
                missing_dylibs.push(dname);
            }
        }
    }

    Ok((images, missing_dylibs))
}

/// Audit the full transitive symbol graph (main binary + all bundled `@rpath` dylibs)
/// without mapping executable memory.
pub fn audit_transitive_symbols(
    main_path: &Path,
    cpu_type: u32,
    resolver: &dyn SymbolResolver,
    prefix_root: Option<&Path>,
) -> Result<TransitiveAudit, String> {
    let (images, missing_dylibs) = collect_transitive_images(main_path, cpu_type, prefix_root)?;

    // Collect every symbol exported by any bundled image
    let mut bundled_exports: HashSet<String> = HashSet::new();
    for img in &images {
        let macho = MachO::parse_for_cpu(&img.raw, cpu_type).map_err(|e| e.to_string())?;
        for exp in &macho.exports {
            bundled_exports.insert(exp.name.clone());
        }
        for sym in &macho.symbols {
            if (sym.n_type & N_STAB) == 0
                && (sym.n_type & N_TYPE) == N_SECT
                && (sym.n_type & N_EXT) != 0
                && !sym.name.is_empty()
            {
                bundled_exports.insert(sym.name.clone());
            }
        }
    }

    // Collect unique imports across all images, tagged with their source dylib name
    let mut seen_imports: HashSet<String> = HashSet::new();
    let mut resolved_by_bundled = 0usize;
    let mut resolved_by_thunks = 0usize;
    let mut unresolved_by_dylib: HashMap<String, Vec<String>> = HashMap::new();

    for img in &images {
        let macho = MachO::parse_for_cpu(&img.raw, cpu_type).map_err(|e| e.to_string())?;
        let mut check_import = |ord: i64, name: &str| {
            if name.is_empty() || !seen_imports.insert(name.to_string()) {
                return;
            }
            if bundled_exports.contains(name) {
                resolved_by_bundled += 1;
                return;
            }
            let dylib_name = if ord > 0 {
                macho
                    .dylibs
                    .get((ord - 1) as usize)
                    .map(|d| d.name.as_str())
                    .unwrap_or("<unknown>")
            } else {
                "<flat>"
            };
            if resolver.resolve(Some(dylib_name), name).is_some() {
                resolved_by_thunks += 1;
                return;
            }
            unresolved_by_dylib
                .entry(dylib_name.to_string())
                .or_default()
                .push(name.to_string());
        };

        for b in macho
            .binds
            .iter()
            .chain(macho.weak_binds.iter())
            .chain(macho.lazy_binds.iter())
        {
            check_import(b.dylib_ordinal, &b.symbol_name);
        }
        if let Some(ref cf) = macho.chained_fixups {
            for imp in &cf.imports {
                check_import(imp.lib_ordinal, &imp.name);
            }
        }
    }

    for list in unresolved_by_dylib.values_mut() {
        list.sort();
    }

    Ok(TransitiveAudit {
        bundled_dylibs: images.iter().skip(1).map(|i| i.path.clone()).collect(),
        missing_dylibs,
        total_imports: seen_imports.len(),
        resolved_by_bundled,
        resolved_by_thunks,
        unresolved_by_dylib,
    })
}

/// Load a Mach-O executable and all transitive non-system `.dylib` dependencies into memory.
pub fn load_macho_process(
    path: &Path,
    cpu_type: u32,
    resolver: &dyn SymbolResolver,
) -> Result<LoadedProcess, String> {
    load_macho_process_with_prefix(path, cpu_type, resolver, None)
}

pub fn load_macho_process_with_prefix(
    path: &Path,
    cpu_type: u32,
    resolver: &dyn SymbolResolver,
    prefix_root: Option<&Path>,
) -> Result<LoadedProcess, String> {
    let (owned_images, _missing) = collect_transitive_images(path, cpu_type, prefix_root)?;

    // Phase 1: Map every image's segments RW and collect all exported symbols into global table.
    let mut mapped: Vec<MappedImage> = Vec::with_capacity(owned_images.len());
    let mut global_exports: HashMap<String, usize> = HashMap::new();

    for owned in &owned_images {
        let macho = MachO::parse_for_cpu(&owned.raw, cpu_type)
            .map_err(|e| format!("failed to parse {}: {e}", owned.path.display()))?;
        let img = map_segments_rw(&owned.path, &macho)?;
        for (k, &v) in &img.exports {
            global_exports.entry(k.clone()).or_insert(v);
        }
        mapped.push(img);
    }

    // Phase 2: Apply rebases, binds, chained fixups, indirect pointers, and collect init funcs.
    for (idx, owned) in owned_images.iter().enumerate() {
        let macho = MachO::parse_for_cpu(&owned.raw, cpu_type).map_err(|e| e.to_string())?;
        apply_fixups_and_protect(&macho, &mut mapped[idx], resolver, &global_exports)?;
    }

    // Main image is index 0; dylibs are indices 1.. (run dylib initializers before main!).
    let mut iter = mapped.into_iter();
    let main_image = iter.next().ok_or("no main image loaded")?;
    let dylibs: Vec<MappedImage> = iter.collect();

    let mut all_exec_ranges = Vec::new();
    let mut all_init_funcs = Vec::new();
    let mut all_objc_categories = Vec::new();
    // Reverse BFS order approximates bottom-up dependency init order
    for d in dylibs.iter().rev() {
        all_exec_ranges.extend(d.exec_ranges.iter().cloned());
        all_init_funcs.extend(d.init_funcs.iter().copied());
        all_objc_categories.extend(d.objc_categories.iter().copied());
    }
    all_exec_ranges.extend(main_image.exec_ranges.iter().cloned());
    all_init_funcs.extend(main_image.init_funcs.iter().copied());
    all_objc_categories.extend(main_image.objc_categories.iter().copied());

    Ok(LoadedProcess {
        main_image,
        dylibs,
        all_exec_ranges,
        all_init_funcs,
        all_objc_categories,
    })
}

pub(crate) fn resolve_dylib_path_pub(
    install_name: &str,
    exe_dir: &Path,
    loader_dir: &Path,
    rpaths: &[String],
    prefix_root: Option<&Path>,
) -> Option<PathBuf> {
    resolve_dylib_path(install_name, exe_dir, loader_dir, rpaths, prefix_root)
}

pub(crate) fn map_segments_rw_pub(path: &Path, macho: &MachO<'_>) -> Result<MappedImage, String> {
    map_segments_rw(path, macho)
}

pub(crate) fn apply_fixups_and_protect_pub(
    macho: &MachO<'_>,
    img: &mut MappedImage,
    resolver: &dyn SymbolResolver,
    global_exports: &HashMap<String, usize>,
) -> Result<(), String> {
    apply_fixups_and_protect(macho, img, resolver, global_exports)
}

fn map_segments_rw(path: &Path, macho: &MachO<'_>) -> Result<MappedImage, String> {
    let loadable: Vec<_> = macho
        .segments
        .iter()
        .filter(|s| s.segname != "__PAGEZERO" && s.vmsize > 0)
        .collect();

    if loadable.is_empty() {
        return Err("Mach-O has no loadable segments".to_string());
    }

    let min_vmaddr = loadable
        .iter()
        .map(|s| page_align_down(s.vmaddr))
        .min()
        .unwrap();
    let max_vmaddr = loadable
        .iter()
        .map(|s| page_align_up(s.vmaddr + s.vmsize))
        .max()
        .unwrap();
    let map_size = (max_vmaddr - min_vmaddr) as usize;

    let mapped = unsafe {
        mmap(
            core::ptr::null_mut(),
            map_size,
            PROT_READ | PROT_WRITE,
            MAP_PRIVATE | MAP_ANONYMOUS,
            -1,
            0,
        )
    };
    if mapped as usize == MAP_FAILED {
        return Err(format!("mmap failed for {} ({map_size} bytes)", path.display()));
    }
    let base_addr = mapped as usize;
    let slide = (base_addr as i64).wrapping_sub(min_vmaddr as i64);

    for seg in &loadable {
        if seg.filesize > 0 {
            let src_start = seg.fileoff as usize;
            let src_end = src_start
                .checked_add(seg.filesize as usize)
                .ok_or("segment file range overflow")?;
            if src_end > macho.raw.len() {
                return Err(format!("segment {} extends past EOF", seg.segname));
            }
            let dst_off = (seg.vmaddr - min_vmaddr) as usize;
            unsafe {
                core::ptr::copy_nonoverlapping(
                    macho.raw[src_start..src_end].as_ptr(),
                    (base_addr + dst_off) as *mut u8,
                    seg.filesize as usize,
                );
            }
        }
    }

    // Collect exports (export trie + fallback defined external nlist symbols)
    let mut exports = HashMap::new();
    for exp in &macho.exports {
        if exp.reexport_dylib_ordinal.is_none() {
            let is_abs = (exp.flags & EXPORT_SYMBOL_FLAGS_KIND_MASK)
                == EXPORT_SYMBOL_FLAGS_KIND_ABSOLUTE;
            let addr = if is_abs {
                exp.address as usize
            } else {
                base_addr.wrapping_add(exp.address as usize)
            };
            exports.insert(exp.name.clone(), addr);
        }
    }
    for sym in &macho.symbols {
        let sym_kind = sym.n_type & N_TYPE;
        if (sym.n_type & N_STAB) == 0
            && (sym_kind == N_SECT || sym_kind == N_ABS)
            && (sym.n_type & N_EXT) != 0
            && !sym.name.is_empty()
        {
            let addr = if sym_kind == N_ABS {
                sym.n_value as usize
            } else {
                sym.n_value.wrapping_add(slide as u64) as usize
            };
            exports.entry(sym.name.clone()).or_insert(addr);
        }
    }

    let entry_addr = match macho.entry_point {
        Some(EntryPoint::Main { entryoff, .. }) => {
            let text_vmaddr = macho
                .text_segment()
                .map(|s| s.vmaddr)
                .unwrap_or(min_vmaddr);
            Some((text_vmaddr + entryoff).wrapping_add(slide as u64) as usize)
        }
        Some(EntryPoint::UnixThread { pc }) => Some(pc.wrapping_add(slide as u64) as usize),
        None => None,
    };

    let stack_size = match macho.entry_point {
        Some(EntryPoint::Main { stacksize, .. }) => stacksize,
        _ => 0,
    };

    Ok(MappedImage {
        path: path.to_path_buf(),
        base_addr,
        map_size,
        preferred_base: min_vmaddr,
        slide,
        entry_addr,
        stack_size,
        exec_ranges: Vec::new(),
        init_funcs: Vec::new(),
        objc_categories: Vec::new(),
        exports,
        unresolved_symbols: Vec::new(),
        eh_frame_buf: None,
    })
}

fn apply_fixups_and_protect(
    macho: &MachO<'_>,
    img: &mut MappedImage,
    resolver: &dyn SymbolResolver,
    global_exports: &HashMap<String, usize>,
) -> Result<(), String> {
    let base_addr = img.base_addr;
    let slide = img.slide;
    let mut unresolved_symbols = Vec::new();

    let mut resolve_sym = |dylib_ord: i64, name: &str, is_weak: bool| -> usize {
        if let Some(&addr) = global_exports.get(name) {
            return addr;
        }
        let dylib_hint = if dylib_ord > 0 {
            macho
                .dylibs
                .get((dylib_ord - 1) as usize)
                .map(|d| d.name.as_str())
        } else {
            None
        };
        if let Some(addr) = resolver.resolve(dylib_hint, name) {
            return addr;
        }
        if is_weak {
            return 0;
        }
        if !unresolved_symbols.iter().any(|s| s == name) {
            unresolved_symbols.push(name.to_string());
        }
        get_or_create_unresolved_stub(name)
    };

    // 1. Apply LC_DYLD_INFO rebases
    for r in &macho.rebases {
        let Some(seg) = macho.segments.get(r.segment_index) else {
            continue;
        };
        if seg.segname == "__PAGEZERO" {
            continue;
        }
        let target_addr = (seg.vmaddr + r.segment_offset).wrapping_add(slide as u64) as usize;
        if r.kind == REBASE_TYPE_POINTER {
            unsafe {
                let ptr = target_addr as *mut u64;
                let val = core::ptr::read_unaligned(ptr);
                core::ptr::write_unaligned(ptr, val.wrapping_add(slide as u64));
            }
        }
    }

    // 2. Apply LC_DYLD_INFO binds, weak_binds, and lazy_binds
    for b in macho
        .binds
        .iter()
        .chain(macho.weak_binds.iter())
        .chain(macho.lazy_binds.iter())
    {
        let Some(seg) = macho.segments.get(b.segment_index) else {
            continue;
        };
        if seg.segname == "__PAGEZERO" {
            continue;
        }
        let target_addr = (seg.vmaddr + b.segment_offset).wrapping_add(slide as u64) as usize;
        let resolved = resolve_sym(b.dylib_ordinal, &b.symbol_name, b.is_weak);
        let final_val = (resolved as i64).wrapping_add(b.addend) as u64;
        if b.bind_type == BIND_TYPE_POINTER {
            unsafe {
                core::ptr::write_unaligned(target_addr as *mut u64, final_val);
            }
        }
    }

    // 3. Apply LC_DYLD_CHAINED_FIXUPS (including DYLD_CHAINED_PTR_START_MULTI)
    if let Some(ref cf) = macho.chained_fixups {
        for seg_starts in &cf.segments {
            let page_size = seg_starts.page_size as u64;
            for (page_idx, starts_in_page) in seg_starts.page_starts.iter().enumerate() {
                for &page_start in starts_in_page {
                    let mut chain_off = seg_starts.segment_offset
                        + (page_idx as u64) * page_size
                        + (page_start as u64);
                    loop {
                        if chain_off as usize + 8 > img.map_size {
                            break;
                        }
                        let ptr = (base_addr + chain_off as usize) as *mut u64;
                        let raw = unsafe { core::ptr::read_unaligned(ptr) };

                        match seg_starts.pointer_format {
                            DYLD_CHAINED_PTR_64 | DYLD_CHAINED_PTR_64_OFFSET => {
                                let is_bind = (raw >> 63) != 0;
                                let next = ((raw >> 51) & 0xfff) as u64;
                                let new_val = if is_bind {
                                    let ordinal = (raw & 0x00ff_ffff) as usize;
                                    let inline_addend = ((raw >> 24) & 0xff) as u8 as i8 as i64;
                                    if let Some(imp) = cf.imports.get(ordinal) {
                                        let resolved = resolve_sym(
                                            imp.lib_ordinal,
                                            &imp.name,
                                            imp.weak_import,
                                        );
                                        (resolved as i64)
                                            .wrapping_add(imp.addend)
                                            .wrapping_add(inline_addend)
                                            as u64
                                    } else {
                                        0
                                    }
                                } else {
                                    let target = raw & 0x000f_ffff_ffff;
                                    let high8 = (raw >> 36) & 0xff;
                                    let base =
                                        if seg_starts.pointer_format == DYLD_CHAINED_PTR_64_OFFSET {
                                            (base_addr as u64).wrapping_add(target)
                                        } else {
                                            target.wrapping_add(slide as u64)
                                        };
                                    base | (high8 << 56)
                                };
                                unsafe { core::ptr::write_unaligned(ptr, new_val) };
                                if next == 0 {
                                    break;
                                }
                                chain_off += next * 4;
                            }
                            _ => break,
                        }
                    }
                }
            }
        }
    }

    // 4. Fallback: indirect symbol pointers
    let loadable: Vec<_> = macho
        .segments
        .iter()
        .filter(|s| s.segname != "__PAGEZERO" && s.vmsize > 0)
        .collect();

    if macho.binds.is_empty()
        && macho.lazy_binds.is_empty()
        && macho.chained_fixups.is_none()
        && !macho.indirect_symbols.is_empty()
    {
        for seg in &loadable {
            for sec in &seg.sections {
                let stype = sec.section_type();
                if stype != S_NON_LAZY_SYMBOL_POINTERS && stype != S_LAZY_SYMBOL_POINTERS {
                    continue;
                }
                let start_idx = sec.reserved1 as usize;
                let count = (sec.size / 8) as usize;
                for i in 0..count {
                    let Some(&sym_idx) = macho.indirect_symbols.get(start_idx + i) else {
                        break;
                    };
                    if (sym_idx & (INDIRECT_SYMBOL_LOCAL | INDIRECT_SYMBOL_ABS)) != 0 {
                        continue;
                    }
                    let Some(sym) = macho.symbols.get(sym_idx as usize) else {
                        continue;
                    };
                    let resolved = resolve_sym(0, &sym.name, false);
                    let slot = (sec.addr + (i as u64) * 8).wrapping_add(slide as u64) as usize;
                    unsafe {
                        core::ptr::write_unaligned(slot as *mut u64, resolved as u64);
                    }
                }
            }
        }
    }

    // 5. Initialize Mach-O Thread-Local Variables (`__thread_vars` / TLV descriptors)
    initialize_image_tlvs(macho, slide);

    // 6. Collect module initializers and ObjC category pointers
    let mut init_funcs = Vec::new();
    let mut objc_categories = Vec::new();
    for seg in &loadable {
        for sec in &seg.sections {
            if sec.sectname == "__objc_catlist" {
                let count = (sec.size / 8) as usize;
                for i in 0..count {
                    let ptr = (sec.addr + (i as u64) * 8).wrapping_add(slide as u64) as *const u64;
                    let cat_addr = unsafe { core::ptr::read_unaligned(ptr) } as usize;
                    if cat_addr != 0 {
                        objc_categories.push(cat_addr);
                    }
                }
            }
            match sec.section_type() {
                S_MOD_INIT_FUNC_POINTERS => {
                    let count = (sec.size / 8) as usize;
                    for i in 0..count {
                        let ptr =
                            (sec.addr + (i as u64) * 8).wrapping_add(slide as u64) as *const u64;
                        let func = unsafe { core::ptr::read_unaligned(ptr) } as usize;
                        if func != 0 {
                            init_funcs.push(func);
                        }
                    }
                }
                S_INIT_FUNC_OFFSETS => {
                    let count = (sec.size / 4) as usize;
                    for i in 0..count {
                        let ptr =
                            (sec.addr + (i as u64) * 4).wrapping_add(slide as u64) as *const u32;
                        let rel = unsafe { core::ptr::read_unaligned(ptr) } as usize;
                        if rel != 0 {
                            init_funcs.push(base_addr + rel);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    // 6. Apply final memory protections
    let mut exec_ranges = Vec::new();
    for seg in &loadable {
        let seg_start = page_align_down(seg.vmaddr);
        let seg_end = page_align_up(seg.vmaddr + seg.vmsize);
        let host_start = (seg_start.wrapping_add(slide as u64)) as usize;
        let host_len = (seg_end - seg_start) as usize;
        let prot = vm_prot_to_linux(seg.initprot);

        let rc = unsafe { mprotect(host_start as *mut core::ffi::c_void, host_len, prot) };
        if rc != 0 {
            return Err(format!(
                "mprotect failed for segment {} at 0x{:x} len 0x{:x}",
                seg.segname, host_start, host_len
            ));
        }
        if (seg.initprot & VM_PROT_EXECUTE) != 0 {
            exec_ranges.push(ExecRange {
                start: host_start,
                end: host_start + host_len,
            });
        }
    }

    img.exec_ranges = exec_ranges;
    img.init_funcs = init_funcs;
    img.objc_categories = objc_categories;
    img.unresolved_symbols = unresolved_symbols;
    if let Some(buf) = crate::unwind::build_eh_frame_from_macho(macho, base_addr, slide) {
        crate::unwind::register_eh_frame(&buf);
        img.eh_frame_buf = Some(buf);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefix_system_macho_loads_real_swift_and_ignores_markers_and_core_boundary() {
        let root = std::env::temp_dir().join(format!(
            "macrun_dyld_prefix_macho_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("usr/lib/swift")).unwrap();
        fs::create_dir_all(root.join("usr/local/lib")).unwrap();

        // 1. Real Mach-O 64-bit header in usr/lib/swift/libswiftCore.dylib -> resolved!
        let swift_core = root.join("usr/lib/swift/libswiftCore.dylib");
        fs::write(&swift_core, b"\xcf\xfa\xed\xfe\x07\x00\x00\x01").unwrap();
        assert!(is_macho_file(&swift_core));
        assert_eq!(
            resolve_prefix_system_macho("/usr/lib/swift/libswiftCore.dylib", Some(&root)),
            Some(swift_core.canonicalize().unwrap())
        );

        // 2. Abstract text marker file (as created by `macrun version create`) -> ignored!
        let marker = root.join("usr/lib/swift/libswiftFoundation.dylib");
        fs::write(&marker, b"dylib=/usr/lib/swift/libswiftFoundation.dylib\n").unwrap();
        assert!(!is_macho_file(&marker));
        assert_eq!(
            resolve_prefix_system_macho("/usr/lib/swift/libswiftFoundation.dylib", Some(&root)),
            None
        );

        // 3. Core boundary (libSystem.B.dylib) -> stays on native thunks even if Mach-O present!
        let core_sys = root.join("usr/lib/libSystem.B.dylib");
        fs::write(&core_sys, b"\xcf\xfa\xed\xfe\x07\x00\x00\x01").unwrap();
        assert_eq!(
            resolve_prefix_system_macho("/usr/lib/libSystem.B.dylib", Some(&root)),
            None
        );

        // 4. Third-party Mach-O dropped in usr/local/lib -> resolved!
        let local_lib = root.join("usr/local/lib/libswiftos.dylib");
        fs::write(&local_lib, b"\xca\xfe\xba\xbe\x00\x00\x00\x02").unwrap();
        assert!(is_macho_file(&local_lib));
        assert_eq!(
            resolve_prefix_system_macho("/usr/lib/swift/libswiftos.dylib", Some(&root)),
            Some(local_lib.canonicalize().unwrap())
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn lib_override_swaps_between_native_and_macho() {
        let root = std::env::temp_dir().join(format!(
            "macrun_lib_override_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("usr/lib/swift")).unwrap();

        let swift_core = root.join("usr/lib/swift/libswiftCore.dylib");
        fs::write(&swift_core, b"\xcf\xfa\xed\xfe\x07\x00\x00\x01").unwrap();
        let core_sys = root.join("usr/lib/libSystem.B.dylib");
        fs::write(&core_sys, b"\xcf\xfa\xed\xfe\x07\x00\x00\x01").unwrap();

        // Force libswiftCore -> native (Rust) and libSystem.B -> macho (Apple/prefix)
        fs::write(
            root.join("macrun_lib_overrides.conf"),
            "libswiftCore=native\nlibSystem.B=macho\n",
        )
        .unwrap();

        assert_eq!(
            lookup_lib_override("/usr/lib/swift/libswiftCore.dylib", Some(&root)),
            Some(LibOverrideMode::Native)
        );
        assert_eq!(
            resolve_prefix_system_macho("/usr/lib/swift/libswiftCore.dylib", Some(&root)),
            None
        );
        assert_eq!(
            lookup_lib_override("/usr/lib/libSystem.B.dylib", Some(&root)),
            Some(LibOverrideMode::Macho)
        );
        assert_eq!(
            resolve_prefix_system_macho("/usr/lib/libSystem.B.dylib", Some(&root)),
            Some(core_sys.canonicalize().unwrap())
        );

        let _ = fs::remove_dir_all(&root);
    }
}
