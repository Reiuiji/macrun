use super::*;

// ============================================================================
// Darwin ABI `posix_spawn*` (heap-backed so caller stack slots are 8-byte ptrs)
// ============================================================================

pub(crate) const DARWIN_POSIX_SPAWN_SETPGROUP: i16 = 0x0002;
pub(crate) const DARWIN_POSIX_SPAWN_CLOEXEC_DEFAULT: i16 = 0x4000;
pub(crate) const LINUX_F_SETFD: c_int = 2;
pub(crate) const LINUX_FD_CLOEXEC: c_int = 1;

pub(crate) fn parse_ascii_fd(bytes: &[u8]) -> Option<c_int> {
    if bytes.is_empty() {
        return None;
    }
    let mut val: i64 = 0;
    for &b in bytes {
        if !b.is_ascii_digit() {
            return None;
        }
        val = val.checked_mul(10)?.checked_add((b - b'0') as i64)?;
        if val > c_int::MAX as i64 {
            return None;
        }
    }
    Some(val as c_int)
}

/// Async-signal-safe FD_CLOEXEC sweep for `POSIX_SPAWN_CLOEXEC_DEFAULT` in the `fork()` child.
pub(crate) unsafe fn set_cloexec_default_child() {
    #[cfg(target_arch = "aarch64")]
    const O_DIR_FLAG: c_int = 0o0040000;
    #[cfg(not(target_arch = "aarch64"))]
    const O_DIR_FLAG: c_int = darwin_abi::flags::LINUX_O_DIRECTORY;

    let dirfd = unsafe {
        open(
            c"/proc/self/fd".as_ptr(),
            O_DIR_FLAG | darwin_abi::flags::LINUX_O_CLOEXEC,
            0,
        )
    };
    if dirfd >= 0 {
        let mut buf = [0u8; 4096];
        loop {
            let nread = unsafe {
                raw_syscall3(
                    darwin_sys::linux::NR_GETDENTS64,
                    dirfd as u64,
                    buf.as_mut_ptr() as u64,
                    buf.len() as u64,
                )
            };
            if nread <= 0 {
                break;
            }
            let n = nread as usize;
            let mut pos = 0usize;
            while pos + 19 <= n {
                let reclen = u16::from_ne_bytes([buf[pos + 16], buf[pos + 17]]) as usize;
                if reclen < 19 || pos + reclen > n {
                    break;
                }
                let name_slice = &buf[pos + 19..pos + reclen];
                let name_len = name_slice
                    .iter()
                    .position(|&b| b == 0)
                    .unwrap_or(name_slice.len());
                if let Some(fd) = parse_ascii_fd(&name_slice[..name_len]) {
                    if fd >= 3 && fd != dirfd {
                        unsafe {
                            let _ = fcntl(fd, LINUX_F_SETFD, LINUX_FD_CLOEXEC);
                        }
                    }
                }
                pos += reclen;
            }
        }
        unsafe {
            let _ = close(dirfd);
        }
    } else {
        for fd in 3..1024 {
            unsafe {
                let _ = fcntl(fd, LINUX_F_SETFD, LINUX_FD_CLOEXEC);
            }
        }
    }
}

pub(crate) struct DarwinSpawnAttr {
    pub(crate) flags: i16,
    pub(crate) pgroup: c_int,
}

pub(crate) enum SpawnFileAction {
    Close(c_int),
    Dup2(c_int, c_int),
    Open {
        fd: c_int,
        path: CString,
        linux_oflag: c_int,
        mode: c_uint,
    },
    Chdir(CString),
    Inherit(c_int),
}

pub(crate) struct DarwinSpawnFileActions {
    pub(crate) actions: Vec<SpawnFileAction>,
}

pub(crate) extern "C" fn darwin_posix_spawnattr_init(attr: *mut *mut c_void) -> c_int {
    if attr.is_null() {
        return DARWIN_EINVAL;
    }
    let boxed = Box::new(DarwinSpawnAttr {
        flags: 0,
        pgroup: 0,
    });
    unsafe {
        *attr = Box::into_raw(boxed) as *mut c_void;
    }
    0
}

pub(crate) extern "C" fn darwin_posix_spawnattr_destroy(attr: *mut *mut c_void) -> c_int {
    if attr.is_null() {
        return DARWIN_EINVAL;
    }
    let ptr = unsafe { *attr };
    if !ptr.is_null() {
        unsafe {
            drop(Box::from_raw(ptr as *mut DarwinSpawnAttr));
            *attr = core::ptr::null_mut();
        }
    }
    0
}

pub(crate) extern "C" fn darwin_posix_spawnattr_setflags(attr: *const *mut c_void, flags: i16) -> c_int {
    if attr.is_null() {
        return DARWIN_EINVAL;
    }
    let ptr = unsafe { *attr } as *mut DarwinSpawnAttr;
    if ptr.is_null() {
        return DARWIN_EINVAL;
    }
    unsafe { (*ptr).flags = flags };
    0
}

pub(crate) extern "C" fn darwin_posix_spawnattr_getflags(
    attr: *const *mut c_void,
    flags: *mut i16,
) -> c_int {
    if attr.is_null() || flags.is_null() {
        return DARWIN_EINVAL;
    }
    let ptr = unsafe { *attr } as *const DarwinSpawnAttr;
    if ptr.is_null() {
        return DARWIN_EINVAL;
    }
    unsafe { *flags = (*ptr).flags };
    0
}

pub(crate) extern "C" fn darwin_posix_spawnattr_setpgroup(attr: *const *mut c_void, pgroup: c_int) -> c_int {
    if attr.is_null() {
        return DARWIN_EINVAL;
    }
    let ptr = unsafe { *attr } as *mut DarwinSpawnAttr;
    if ptr.is_null() {
        return DARWIN_EINVAL;
    }
    unsafe { (*ptr).pgroup = pgroup };
    0
}

pub(crate) extern "C" fn darwin_posix_spawnattr_getpgroup(
    attr: *const *mut c_void,
    pgroup: *mut c_int,
) -> c_int {
    if attr.is_null() || pgroup.is_null() {
        return DARWIN_EINVAL;
    }
    let ptr = unsafe { *attr } as *const DarwinSpawnAttr;
    if ptr.is_null() {
        return DARWIN_EINVAL;
    }
    unsafe { *pgroup = (*ptr).pgroup };
    0
}

pub(crate) extern "C" fn darwin_posix_spawn_file_actions_init(fa: *mut *mut c_void) -> c_int {
    if fa.is_null() {
        return DARWIN_EINVAL;
    }
    let boxed = Box::new(DarwinSpawnFileActions {
        actions: Vec::new(),
    });
    unsafe {
        *fa = Box::into_raw(boxed) as *mut c_void;
    }
    0
}

pub(crate) extern "C" fn darwin_posix_spawn_file_actions_destroy(fa: *mut *mut c_void) -> c_int {
    if fa.is_null() {
        return DARWIN_EINVAL;
    }
    let ptr = unsafe { *fa };
    if !ptr.is_null() {
        unsafe {
            drop(Box::from_raw(ptr as *mut DarwinSpawnFileActions));
            *fa = core::ptr::null_mut();
        }
    }
    0
}

pub(crate) extern "C" fn darwin_posix_spawn_file_actions_addclose(
    fa: *mut *mut c_void,
    fd: c_int,
) -> c_int {
    if fa.is_null() {
        return DARWIN_EINVAL;
    }
    let ptr = unsafe { *fa } as *mut DarwinSpawnFileActions;
    if ptr.is_null() {
        return DARWIN_EINVAL;
    }
    unsafe { (*ptr).actions.push(SpawnFileAction::Close(fd)) };
    0
}

pub(crate) extern "C" fn darwin_posix_spawn_file_actions_adddup2(
    fa: *mut *mut c_void,
    fd: c_int,
    newfd: c_int,
) -> c_int {
    if fa.is_null() {
        return DARWIN_EINVAL;
    }
    let ptr = unsafe { *fa } as *mut DarwinSpawnFileActions;
    if ptr.is_null() {
        return DARWIN_EINVAL;
    }
    unsafe { (*ptr).actions.push(SpawnFileAction::Dup2(fd, newfd)) };
    0
}

pub(crate) extern "C" fn darwin_posix_spawn_file_actions_addopen(
    fa: *mut *mut c_void,
    fd: c_int,
    path: *const c_char,
    darwin_oflag: c_int,
    mode: c_uint,
) -> c_int {
    if fa.is_null() || path.is_null() {
        return DARWIN_EINVAL;
    }
    let ptr = unsafe { *fa } as *mut DarwinSpawnFileActions;
    if ptr.is_null() {
        return DARWIN_EINVAL;
    }
    let raw_path = unsafe { CStr::from_ptr(path) }.to_string_lossy();
    let host_path = vfs::translate_path_str(&raw_path);
    let Ok(c_path) = CString::new(host_path.as_str()) else {
        return DARWIN_EINVAL;
    };
    let linux_oflag = darwin_to_linux_open_flags(darwin_oflag);
    unsafe {
        (*ptr).actions.push(SpawnFileAction::Open {
            fd,
            path: c_path,
            linux_oflag,
            mode,
        });
    }
    0
}

pub(crate) extern "C" fn darwin_posix_spawn_file_actions_addchdir_np(
    fa: *mut *mut c_void,
    path: *const c_char,
) -> c_int {
    if fa.is_null() || path.is_null() {
        return DARWIN_EINVAL;
    }
    let ptr = unsafe { *fa } as *mut DarwinSpawnFileActions;
    if ptr.is_null() {
        return DARWIN_EINVAL;
    }
    let raw_path = unsafe { CStr::from_ptr(path) }.to_string_lossy();
    let host_path = vfs::translate_path_str(&raw_path);
    let Ok(c_path) = CString::new(host_path.as_str()) else {
        return DARWIN_EINVAL;
    };
    unsafe { (*ptr).actions.push(SpawnFileAction::Chdir(c_path)) };
    0
}

pub(crate) extern "C" fn darwin_posix_spawn_file_actions_addinherit_np(
    fa: *mut *mut c_void,
    fd: c_int,
) -> c_int {
    if fa.is_null() {
        return DARWIN_EINVAL;
    }
    let ptr = unsafe { *fa } as *mut DarwinSpawnFileActions;
    if ptr.is_null() {
        return DARWIN_EINVAL;
    }
    unsafe { (*ptr).actions.push(SpawnFileAction::Inherit(fd)) };
    0
}

pub(crate) fn is_virtual_macos_open_cpath(path: *const c_char) -> bool {
    if path.is_null() {
        return false;
    }
    unsafe { CStr::from_ptr(path) }.to_bytes() == b"/usr/bin/open"
}

pub(crate) fn fill_virtual_macos_open_stat(buf: *mut DarwinStat64) {
    if buf.is_null() {
        return;
    }
    unsafe {
        *buf = DarwinStat64 {
            st_mode: 0o100755,
            st_nlink: 1,
            st_ino: 0x4f50_454e,
            st_size: 4096,
            st_blksize: 4096,
            st_blocks: 8,
            ..DarwinStat64::default()
        };
    }
}

pub(crate) fn is_macho_file(path: &str) -> bool {
    use std::io::Read;
    let Ok(mut f) = std::fs::File::open(path) else {
        return false;
    };
    let mut magic = [0u8; 4];
    if f.read_exact(&mut magic).is_err() {
        return false;
    }
    matches!(
        magic,
        [0xfe, 0xed, 0xfa, 0xce]
            | [0xfe, 0xed, 0xfa, 0xcf]
            | [0xce, 0xfa, 0xed, 0xfe]
            | [0xcf, 0xfa, 0xed, 0xfe]
            | [0xca, 0xfe, 0xba, 0xbe]
            | [0xca, 0xfe, 0xba, 0xbf]
    )
}

pub(crate) fn is_app_bundle_dir(path: &str) -> bool {
    let trimmed = path.trim_end_matches('/');
    if !trimmed.ends_with(".app") {
        return false;
    }
    let p = std::path::Path::new(trimmed);
    p.join("Contents/MacOS").is_dir() || p.join("Contents/Info.plist").is_file()
}

fn cached_macrun_exe() -> Option<String> {
    static EXE: OnceLock<Option<String>> = OnceLock::new();
    EXE.get_or_init(|| {
        std::env::current_exe()
            .ok()
            .and_then(|p| p.to_str().map(|s| s.to_string()))
    })
    .clone()
}

fn current_prefix_root() -> Option<String> {
    vfs::get_prefix_macos_root().map(|macos_root| {
        macos_root
            .strip_suffix("/macos")
            .unwrap_or(&macos_root)
            .to_string()
    })
}

fn find_in_host_path(cmd: &str) -> Option<String> {
    if cmd.is_empty() || cmd.contains('/') {
        return None;
    }
    std::env::var_os("PATH").and_then(|paths| {
        std::env::split_paths(&paths)
            .map(|dir| dir.join(cmd))
            .find(|p| p.is_file())
            .map(|p| p.to_string_lossy().into_owned())
    })
}

fn percent_decode_str(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hi = (bytes[i + 1] as char).to_digit(16);
            let lo = (bytes[i + 2] as char).to_digit(16);
            if let (Some(h), Some(l)) = (hi, lo) {
                out.push(((h << 4) | l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn find_app_bundle_by_name(app_spec: &str) -> Option<String> {
    if app_spec.contains('/') || app_spec.ends_with(".app") {
        let translated = vfs::translate_path_str(app_spec);
        if is_app_bundle_dir(&translated) || is_macho_file(&translated) {
            return Some(translated);
        }
    }
    let macos_root = vfs::get_prefix_macos_root()?;
    let apps_dir = std::path::Path::new(&macos_root).join("Applications");
    let target_name = if app_spec.ends_with(".app") {
        app_spec.to_string()
    } else {
        format!("{app_spec}.app")
    };
    let target_lower = target_name.to_ascii_lowercase();

    let mut search_dirs = vec![apps_dir.clone()];
    if let Ok(rd) = std::fs::read_dir(&apps_dir) {
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_dir() && p.extension().and_then(|e| e.to_str()) != Some("app") {
                search_dirs.push(p);
            }
        }
    }
    for dir in &search_dirs {
        let exact = dir.join(&target_name);
        if let Some(s) = exact.to_str() {
            if is_app_bundle_dir(s) {
                return Some(s.to_string());
            }
        }
    }
    for dir in &search_dirs {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for entry in rd.flatten() {
                let fname = entry.file_name().to_string_lossy().into_owned();
                if fname.to_ascii_lowercase() == target_lower {
                    let p = entry.path();
                    if let Some(s) = p.to_str() {
                        if is_app_bundle_dir(s) {
                            return Some(s.to_string());
                        }
                    }
                }
            }
        }
    }
    None
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct MacosOpenCommand {
    pub(crate) app: Option<String>,
    pub(crate) targets: Vec<String>,
    pub(crate) forwarded_args: Vec<String>,
}

pub(crate) fn parse_macos_open_args(args: &[String]) -> MacosOpenCommand {
    let mut cmd = MacosOpenCommand::default();
    let mut i = 0usize;
    while i < args.len() {
        let arg = args[i].as_str();
        if arg == "--args" {
            cmd.forwarded_args.extend(args[i + 1..].iter().cloned());
            break;
        }
        match arg {
            "-a" => {
                if i + 1 < args.len() {
                    cmd.app = Some(args[i + 1].clone());
                    i += 2;
                } else {
                    i += 1;
                }
            }
            "-u" => {
                if i + 1 < args.len() {
                    cmd.targets.push(args[i + 1].clone());
                    i += 2;
                } else {
                    i += 1;
                }
            }
            "-n" | "-g" | "-W" | "-F" | "-R" | "-e" | "-t" | "-f" | "-j" | "-h"
            | "--new" | "--background" | "--wait-apps" | "--fresh" | "--reveal" | "--hide" => {
                i += 1;
            }
            "-b" | "-o" | "--env" | "--stdout" | "--stderr" | "--stdin" => {
                i += 2;
            }
            _ => {
                cmd.targets.push(args[i].clone());
                i += 1;
            }
        }
    }
    cmd
}

fn wrap_macrun_exec(
    macrun_exe: &str,
    prefix_root: Option<&str>,
    target: &str,
    extra_args: &[String],
) -> (String, Vec<String>, bool) {
    let mut argv = vec![macrun_exe.to_string(), "run".to_string()];
    if let Some(p) = prefix_root {
        argv.push("--prefix".to_string());
        argv.push(p.to_string());
    }
    argv.push("--".to_string());
    argv.push(target.to_string());
    argv.extend(extra_args.iter().cloned());
    (macrun_exe.to_string(), argv, false)
}

pub(crate) fn resolve_macos_open_exec(
    args: &[String],
    macrun_exe: &str,
    prefix_root: Option<&str>,
) -> Option<(String, Vec<String>, bool)> {
    let cmd = parse_macos_open_args(args);
    if let Some(ref app) = cmd.app {
        if let Some(found) = find_app_bundle_by_name(app) {
            let host_target = std::fs::canonicalize(&found)
                .ok()
                .and_then(|p| p.to_str().map(|s| s.to_string()))
                .unwrap_or(found);
            let mut forwarded = Vec::with_capacity(cmd.targets.len() + cmd.forwarded_args.len());
            forwarded.extend(cmd.targets.iter().cloned());
            forwarded.extend(cmd.forwarded_args.iter().cloned());
            return Some(wrap_macrun_exec(macrun_exe, prefix_root, &host_target, &forwarded));
        }
    }
    let first = cmd.targets.first()?;
    if first.starts_with("http://") || first.starts_with("https://") || first.starts_with("mailto:") {
        return Some((
            "xdg-open".to_string(),
            vec!["xdg-open".to_string(), first.clone()],
            true,
        ));
    }
    let raw_target = if let Some(rest) = first.strip_prefix("file://") {
        let path_part = rest.strip_prefix("localhost").unwrap_or(rest);
        percent_decode_str(path_part)
    } else {
        first.clone()
    };
    let translated = vfs::translate_path_str(&raw_target);
    let host_target = std::fs::canonicalize(&translated)
        .ok()
        .and_then(|p| p.to_str().map(|s| s.to_string()))
        .unwrap_or(translated);
    if is_app_bundle_dir(&host_target) || is_macho_file(&host_target) {
        Some(wrap_macrun_exec(
            macrun_exe,
            prefix_root,
            &host_target,
            &cmd.forwarded_args,
        ))
    } else {
        Some((
            "xdg-open".to_string(),
            vec!["xdg-open".to_string(), host_target],
            true,
        ))
    }
}

struct PreparedExec {
    exec_path: CString,
    argv_cstrings: Vec<CString>,
    argv_ptrs: Vec<*const c_char>,
    use_execvp: bool,
}

fn prepare_exec_command(
    path: *const c_char,
    argv: *const *const c_char,
    search_path: bool,
) -> Result<PreparedExec, c_int> {
    if path.is_null() || argv.is_null() {
        return Err(DARWIN_EINVAL);
    }
    let raw_path = unsafe { CStr::from_ptr(path) }.to_string_lossy().into_owned();
    let mut guest_args: Vec<String> = Vec::new();
    let mut idx = 0usize;
    loop {
        let arg = unsafe { *argv.add(idx) };
        if arg.is_null() {
            break;
        }
        guest_args.push(unsafe { CStr::from_ptr(arg) }.to_string_lossy().into_owned());
        idx += 1;
    }

    if raw_path == "open" || raw_path == "/usr/bin/open" {
        let macrun_exe = cached_macrun_exe().ok_or(DARWIN_EINVAL)?;
        let prefix_root = current_prefix_root();
        let open_args = if guest_args.len() > 1 {
            &guest_args[1..]
        } else {
            &[]
        };
        let (target_exe, out_argv, use_execvp) =
            resolve_macos_open_exec(open_args, &macrun_exe, prefix_root.as_deref())
                .ok_or(darwin_abi::errno::DARWIN_ENOENT)?;
        let exec_path = CString::new(target_exe).map_err(|_| DARWIN_EINVAL)?;
        let mut argv_cstrings = Vec::with_capacity(out_argv.len());
        for a in out_argv {
            argv_cstrings.push(CString::new(a).map_err(|_| DARWIN_EINVAL)?);
        }
        let mut argv_ptrs: Vec<*const c_char> = argv_cstrings.iter().map(|s| s.as_ptr()).collect();
        argv_ptrs.push(core::ptr::null());
        return Ok(PreparedExec {
            exec_path,
            argv_cstrings,
            argv_ptrs,
            use_execvp,
        });
    }

    let mut resolved_host = vfs::translate_path_str(&raw_path);
    let mut use_execvp = false;
    if search_path && !raw_path.contains('/') && !std::path::Path::new(&resolved_host).exists() {
        if let Some(p) = find_in_host_path(&raw_path) {
            resolved_host = p;
        } else {
            use_execvp = true;
        }
    }

    let is_macho_or_app =
        !use_execvp && (is_macho_file(&resolved_host) || is_app_bundle_dir(&resolved_host));
    if is_macho_or_app {
        let macrun_exe = cached_macrun_exe().ok_or(DARWIN_EINVAL)?;
        let prefix_root = current_prefix_root();
        let extra = if guest_args.len() > 1 {
            &guest_args[1..]
        } else {
            &[]
        };
        let (target_exe, out_argv, vp) =
            wrap_macrun_exec(&macrun_exe, prefix_root.as_deref(), &resolved_host, extra);
        let exec_path = CString::new(target_exe).map_err(|_| DARWIN_EINVAL)?;
        let mut argv_cstrings = Vec::with_capacity(out_argv.len());
        for a in out_argv {
            argv_cstrings.push(CString::new(a).map_err(|_| DARWIN_EINVAL)?);
        }
        let mut argv_ptrs: Vec<*const c_char> = argv_cstrings.iter().map(|s| s.as_ptr()).collect();
        argv_ptrs.push(core::ptr::null());
        Ok(PreparedExec {
            exec_path,
            argv_cstrings,
            argv_ptrs,
            use_execvp: vp,
        })
    } else {
        let target_str = if use_execvp {
            raw_path
        } else {
            resolved_host
        };
        let exec_path = CString::new(target_str).map_err(|_| DARWIN_EINVAL)?;
        let mut argv_cstrings = Vec::with_capacity(guest_args.len());
        for a in guest_args {
            argv_cstrings.push(CString::new(a).map_err(|_| DARWIN_EINVAL)?);
        }
        let mut argv_ptrs: Vec<*const c_char> = argv_cstrings.iter().map(|s| s.as_ptr()).collect();
        argv_ptrs.push(core::ptr::null());
        Ok(PreparedExec {
            exec_path,
            argv_cstrings,
            argv_ptrs,
            use_execvp,
        })
    }
}

struct PreparedEnv {
    _owned: Vec<CString>,
    ptrs: Vec<*const c_char>,
    use_environ: bool,
}

impl PreparedEnv {
    fn as_ptr(&self) -> *const *const c_char {
        if self.use_environ {
            unsafe { environ as *const *const c_char }
        } else {
            self.ptrs.as_ptr()
        }
    }
}

fn prepare_exec_env(envp: *const *const c_char) -> PreparedEnv {
    if envp.is_null() {
        return PreparedEnv {
            _owned: Vec::new(),
            ptrs: Vec::new(),
            use_environ: true,
        };
    }
    let mach_dir = mach::ensure_mach_dir();
    let mut owned: Vec<CString> = Vec::new();
    let mut ptrs: Vec<*const c_char> = Vec::new();
    let mut has_mach_dir = false;
    let mut has_crash_dir = false;
    let mut has_crash_stdout = false;
    let mut has_monitor = false;
    let mut idx = 0usize;
    loop {
        let ev = unsafe { *envp.add(idx) };
        if ev.is_null() {
            break;
        }
        let bytes = unsafe { CStr::from_ptr(ev) }.to_bytes();
        if bytes.starts_with(b"MACRUN_MACH_DIR=") {
            has_mach_dir = true;
        } else if bytes.starts_with(b"MACRUN_CRASH_DIR=") {
            has_crash_dir = true;
        } else if bytes.starts_with(b"MACRUN_CRASH_STDOUT=") {
            has_crash_stdout = true;
        } else if bytes.starts_with(b"MACRUN_MONITOR=") {
            has_monitor = true;
        }
        ptrs.push(ev);
        idx += 1;
    }
    if !has_mach_dir {
        if let Ok(c_env) = CString::new(format!("MACRUN_MACH_DIR={mach_dir}")) {
            ptrs.push(c_env.as_ptr());
            owned.push(c_env);
        }
    }
    for (present, key) in [
        (has_crash_dir, "MACRUN_CRASH_DIR"),
        (has_crash_stdout, "MACRUN_CRASH_STDOUT"),
        (has_monitor, "MACRUN_MONITOR"),
    ] {
        if !present {
            if let Ok(val) = std::env::var(key) {
                if !val.is_empty() {
                    if let Ok(c_env) = CString::new(format!("{key}={val}")) {
                        ptrs.push(c_env.as_ptr());
                        owned.push(c_env);
                    }
                }
            }
        }
    }
    ptrs.push(core::ptr::null());
    PreparedEnv {
        _owned: owned,
        ptrs,
        use_environ: false,
    }
}

pub(crate) fn darwin_posix_spawn_common(
    pid_out: *mut c_int,
    path: *const c_char,
    file_actions: *const *mut c_void,
    attrp: *const *mut c_void,
    argv: *const *const c_char,
    envp: *const *const c_char,
    search_path: bool,
) -> c_int {
    let prepared = match prepare_exec_command(path, argv, search_path) {
        Ok(p) => p,
        Err(e) => return e,
    };
    let prepared_env = prepare_exec_env(envp);
    let exec_envp = prepared_env.as_ptr();

    let attr_ref: Option<&DarwinSpawnAttr> = if attrp.is_null() {
        None
    } else {
        let ptr = unsafe { *attrp } as *const DarwinSpawnAttr;
        if ptr.is_null() {
            None
        } else {
            Some(unsafe { &*ptr })
        }
    };

    let actions_ref: Option<&[SpawnFileAction]> = if file_actions.is_null() {
        None
    } else {
        let ptr = unsafe { *file_actions } as *const DarwinSpawnFileActions;
        if ptr.is_null() {
            None
        } else {
            Some(unsafe { &(*ptr).actions })
        }
    };

    let child = unsafe { fork() };
    if child < 0 {
        return linux_to_darwin_errno(unsafe { *__errno_location() });
    }
    if child == 0 {
        if let Some(attr) = attr_ref {
            if (attr.flags & DARWIN_POSIX_SPAWN_SETPGROUP) != 0 {
                unsafe {
                    let _ = setpgid(0, attr.pgroup);
                }
            }
            if (attr.flags & DARWIN_POSIX_SPAWN_CLOEXEC_DEFAULT) != 0 {
                unsafe {
                    set_cloexec_default_child();
                }
            }
        }
        if let Some(actions) = actions_ref {
            for act in actions {
                match act {
                    SpawnFileAction::Close(fd) => unsafe {
                        let _ = close(*fd);
                    },
                    SpawnFileAction::Dup2(fd, newfd) => unsafe {
                        if *fd == *newfd {
                            let _ = fcntl(*fd, LINUX_F_SETFD, 0);
                        } else {
                            let _ = dup2(*fd, *newfd);
                        }
                    },
                    SpawnFileAction::Open {
                        fd,
                        path,
                        linux_oflag,
                        mode,
                    } => unsafe {
                        let nfd = open(path.as_ptr(), *linux_oflag, *mode);
                        if nfd >= 0 && nfd != *fd {
                            let _ = dup2(nfd, *fd);
                            let _ = close(nfd);
                        }
                    },
                    SpawnFileAction::Chdir(path) => unsafe {
                        let _ = chdir(path.as_ptr());
                    },
                    SpawnFileAction::Inherit(fd) => unsafe {
                        let _ = fcntl(*fd, LINUX_F_SETFD, 0);
                    },
                }
            }
        }
        unsafe {
            if prepared.use_execvp {
                execvp(prepared.exec_path.as_ptr(), prepared.argv_ptrs.as_ptr());
            } else {
                execve(
                    prepared.exec_path.as_ptr(),
                    prepared.argv_ptrs.as_ptr(),
                    exec_envp,
                );
            }
            _exit(127);
        }
    }

    drop(prepared_env);
    drop(prepared.argv_cstrings);

    if !pid_out.is_null() {
        unsafe { *pid_out = child };
    }
    0
}

fn darwin_exec_common(
    path: *const c_char,
    argv: *const *const c_char,
    envp: *const *const c_char,
    search_path: bool,
) -> c_int {
    let prepared = match prepare_exec_command(path, argv, search_path) {
        Ok(p) => p,
        Err(e) => {
            set_darwin_errno(e);
            return -1;
        }
    };
    let prepared_env = prepare_exec_env(envp);
    let exec_envp = prepared_env.as_ptr();
    let _keep = &prepared.argv_cstrings;
    unsafe {
        if prepared.use_execvp {
            if !prepared_env.use_environ {
                if let Ok(name) = prepared.exec_path.to_str() {
                    if let Some(found) = find_in_host_path(name) {
                        if let Ok(found_c) = CString::new(found) {
                            execve(found_c.as_ptr(), prepared.argv_ptrs.as_ptr(), exec_envp);
                            crate::sync_errno_from_host();
                            return -1;
                        }
                    }
                }
                set_darwin_errno(darwin_abi::errno::DARWIN_ENOENT);
                return -1;
            }
            execvp(prepared.exec_path.as_ptr(), prepared.argv_ptrs.as_ptr());
        } else {
            execve(
                prepared.exec_path.as_ptr(),
                prepared.argv_ptrs.as_ptr(),
                exec_envp,
            );
        }
    }
    crate::sync_errno_from_host();
    -1
}

pub(crate) extern "C" fn darwin_execve(
    path: *const c_char,
    argv: *const *const c_char,
    envp: *const *const c_char,
) -> c_int {
    darwin_exec_common(path, argv, envp, false)
}

pub(crate) extern "C" fn darwin_execv(
    path: *const c_char,
    argv: *const *const c_char,
) -> c_int {
    darwin_exec_common(path, argv, core::ptr::null(), false)
}

pub(crate) extern "C" fn darwin_execvp(
    file: *const c_char,
    argv: *const *const c_char,
) -> c_int {
    darwin_exec_common(file, argv, core::ptr::null(), true)
}

pub(crate) extern "C" fn darwin_execv_p(
    file: *const c_char,
    _search_path: *const c_char,
    argv: *const *const c_char,
) -> c_int {
    darwin_exec_common(file, argv, core::ptr::null(), true)
}

pub(crate) extern "C" fn darwin_posix_spawn(
    pid: *mut c_int,
    path: *const c_char,
    file_actions: *const *mut c_void,
    attrp: *const *mut c_void,
    argv: *const *const c_char,
    envp: *const *const c_char,
) -> c_int {
    darwin_posix_spawn_common(pid, path, file_actions, attrp, argv, envp, false)
}

pub(crate) extern "C" fn darwin_posix_spawnp(
    pid: *mut c_int,
    file: *const c_char,
    file_actions: *const *mut c_void,
    attrp: *const *mut c_void,
    argv: *const *const c_char,
    envp: *const *const c_char,
) -> c_int {
    darwin_posix_spawn_common(pid, file, file_actions, attrp, argv, envp, true)
}

pub(crate) extern "C" fn darwin_cc_sha256(data: *const u8, len: u32, md: *mut u8) -> *mut u8 {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let input: &[u8] = if data.is_null() || len == 0 {
        &[]
    } else {
        unsafe { core::slice::from_raw_parts(data, len as usize) }
    };
    let bit_len = (input.len() as u64) * 8;
    let rem = (input.len() + 1) % 64;
    let pad_zeros = if rem <= 56 { 56 - rem } else { 64 - rem + 56 };
    let total_len = input.len() + 1 + pad_zeros + 8;

    let mut padded = Vec::with_capacity(total_len);
    padded.extend_from_slice(input);
    padded.push(0x80);
    padded.resize(input.len() + 1 + pad_zeros, 0);
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }

        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }

        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    static mut FALLBACK_SHA256: [u8; 32] = [0u8; 32];
    let out = if md.is_null() {
        (&raw mut FALLBACK_SHA256) as *mut u8
    } else {
        md
    };
    for (i, word) in h.iter().enumerate() {
        let bytes = word.to_be_bytes();
        unsafe {
            core::ptr::copy_nonoverlapping(bytes.as_ptr(), out.add(i * 4), 4);
        }
    }
    out
}

pub(crate) extern "C" fn darwin_sec_static_code_create(
    _path: *const c_void,
    _flags: u32,
    out_code: *mut *mut c_void,
) -> c_int {
    if !out_code.is_null() {
        unsafe { *out_code = cf::create_cf_string_from_str("SecStaticCode") };
    }
    0
}

pub(crate) extern "C" fn darwin_sec_requirement_create(
    _text: *const c_void,
    _flags: u32,
    out_req: *mut *mut c_void,
) -> c_int {
    if !out_req.is_null() {
        unsafe { *out_req = cf::create_cf_string_from_str("SecRequirement") };
    }
    0
}

pub(crate) extern "C" fn darwin_sec_check_validity(
    _code: *const c_void,
    _flags: u32,
    _req: *const c_void,
    _errors: *mut *mut c_void,
) -> c_int {
    if darwin_sys::security::active_security_settings().code_signing
        == darwin_sys::security::CodeSigningMode::Strict
    {
        return -67062; // errSecCSUnsigned
    }
    0
}

pub(crate) extern "C" fn darwin_waitpid(pid: c_int, status: *mut c_int, darwin_opts: c_int) -> c_int {
    // WNOHANG (1) and WUNTRACED (2) match; Darwin WCONTINUED (0x10) -> Linux 8.
    let mut linux_opts = darwin_opts & 0x3;
    if (darwin_opts & 0x10) != 0 {
        linux_opts |= 0x8;
    }
    let ret = unsafe { waitpid(pid, status, linux_opts) };
    if ret < 0 {
        sync_errno_from_host();
    }
    ret
}

pub(crate) extern "C" fn darwin_wait(status: *mut c_int) -> c_int {
    darwin_waitpid(-1, status, 0)
}

pub(crate) extern "C" fn darwin_kill(pid: c_int, darwin_sig: c_int) -> c_int {
    let linux_sig = if darwin_sig == 0 {
        0
    } else {
        darwin_to_linux_signal(darwin_sig)
    };
    let ret = unsafe { kill(pid, linux_sig) };
    if ret < 0 {
        sync_errno_from_host();
    }
    ret
}
