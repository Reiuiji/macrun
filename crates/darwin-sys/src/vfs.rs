//! Prefix-aware Darwin -> Linux virtual filesystem path translation,
//! Wine-style user directory abstraction, `/Volumes/<Name>` host mounts,
//! and async-signal-safe read-only (`EROFS`) enforcement.

use std::sync::RwLock;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::linux::{
    NR_CLOSE, NR_GETCWD, NR_GETDENTS64, NR_LSTAT, NR_OPENAT, NR_READLINK, raw_syscall1,
    raw_syscall2, raw_syscall3, raw_syscall4,
};
use crate::mounts::{MacFilesystemSettings, UserDirsMode};

const AT_FDCWD: u64 = (-100i64) as u64;
#[cfg(target_arch = "aarch64")]
const O_RDONLY_DIR_CLOEXEC: u64 = 0o2040000;
#[cfg(not(target_arch = "aarch64"))]
const O_RDONLY_DIR_CLOEXEC: u64 = 0o2200000;

static PREFIX_MACOS_ROOT: RwLock<Option<Vec<u8>>> = RwLock::new(None);
static ACTIVE_MOUNTS: RwLock<VfsMountState> = RwLock::new(VfsMountState::empty());
static HAS_RO_MOUNTS: AtomicBool = AtomicBool::new(false);

#[derive(Clone)]
struct ResolvedMountRule {
    virtual_prefix: Vec<u8>,
    host_prefix: Vec<u8>,
    read_only: bool,
}

#[derive(Clone)]
struct HostRoRule {
    host_prefix: Vec<u8>,
    read_only: bool,
}

#[derive(Clone)]
struct VfsMountState {
    volume_mounts: Vec<ResolvedMountRule>,
    user_dir_mounts: Vec<ResolvedMountRule>,
    host_ro_rules: Vec<HostRoRule>,
}

impl VfsMountState {
    const fn empty() -> Self {
        Self {
            volume_mounts: Vec::new(),
            user_dir_mounts: Vec::new(),
            host_ro_rules: Vec::new(),
        }
    }
}

const PREFIX_VIRTUAL_ROOTS: &[&[u8]] = &[
    b"/Applications",
    b"/Library",
    b"/System",
    b"/Users",
    b"/Volumes",
    b"/private/tmp",
    b"/private/var",
];

#[inline]
fn matches_tree(path: &[u8], root: &[u8]) -> bool {
    if root == b"/" {
        return path.starts_with(b"/");
    }
    path.starts_with(root) && (path.len() == root.len() || path[root.len()] == b'/')
}

#[inline]
fn is_prefix_usr_dylib(path: &[u8]) -> bool {
    path == b"/usr/lib"
        || matches_tree(path, b"/usr/lib/system")
        || (matches_tree(path, b"/usr/lib") && path.ends_with(b".dylib"))
}

#[inline]
fn is_prefix_macos_tree(path: &[u8]) -> bool {
    PREFIX_VIRTUAL_ROOTS.iter().any(|r| matches_tree(path, r)) || is_prefix_usr_dylib(path)
}

#[inline]
fn strip_private_etc(path: &[u8]) -> Option<&[u8]> {
    if matches_tree(path, b"/private/etc") {
        Some(&path[b"/private/etc".len()..])
    } else {
        None
    }
}

/// Configure the active bottle/prefix macOS root directory (e.g. `<prefix>/macos`).
pub fn set_prefix_macos_root(path: Option<&str>) {
    if let Ok(mut guard) = PREFIX_MACOS_ROOT.write() {
        *guard = path
            .filter(|p| !p.is_empty())
            .map(|p| p.trim_end_matches('/').as_bytes().to_vec());
    }
}

pub fn get_prefix_macos_root() -> Option<String> {
    PREFIX_MACOS_ROOT
        .read()
        .ok()
        .and_then(|g| g.as_ref().map(|b| String::from_utf8_lossy(b).into_owned()))
}

/// Configure active `/Volumes/<Name>` mounts and Wine-style `/Users/user/*` mappings.
pub fn set_filesystem_settings(settings: &MacFilesystemSettings) {
    let mut state = VfsMountState::empty();
    let mut any_ro = false;

    for m in &settings.mounts {
        let virt = m.virtual_path();
        if m.read_only {
            any_ro = true;
        }
        state.volume_mounts.push(ResolvedMountRule {
            virtual_prefix: virt.into_bytes(),
            host_prefix: m.host_path.as_bytes().to_vec(),
            read_only: m.read_only,
        });
        state.host_ro_rules.push(HostRoRule {
            host_prefix: m.host_path.as_bytes().to_vec(),
            read_only: m.read_only,
        });
    }

    for (kind, mode, host_path_opt) in settings.resolved_user_dirs() {
        if mode == UserDirsMode::Isolated {
            continue;
        }
        let Some(hdir) = host_path_opt else {
            continue;
        };
        let ro = mode == UserDirsMode::HostRo;
        if ro {
            any_ro = true;
        }
        let hb = hdir.into_bytes();
        state.user_dir_mounts.push(ResolvedMountRule {
            virtual_prefix: kind.virtual_path().as_bytes().to_vec(),
            host_prefix: hb.clone(),
            read_only: ro,
        });
        state.host_ro_rules.push(HostRoRule {
            host_prefix: hb,
            read_only: ro,
        });
    }

    // Longest prefix first so nested overrides take precedence cleanly.
    state
        .volume_mounts
        .sort_by(|a, b| b.virtual_prefix.len().cmp(&a.virtual_prefix.len()));
    state
        .user_dir_mounts
        .sort_by(|a, b| b.virtual_prefix.len().cmp(&a.virtual_prefix.len()));
    state
        .host_ro_rules
        .sort_by(|a, b| b.host_prefix.len().cmp(&a.host_prefix.len()));

    if let Ok(mut guard) = ACTIVE_MOUNTS.write() {
        *guard = state;
    }
    HAS_RO_MOUNTS.store(any_ro, Ordering::Release);
}

/// Return virtual `/Volumes/...` paths for all active mounted volumes.
pub fn get_mounted_volume_paths() -> Vec<String> {
    let mut out = vec!["/Volumes/Macintosh HD".to_string()];
    if let Ok(guard) = ACTIVE_MOUNTS.read() {
        for m in &guard.volume_mounts {
            let p = String::from_utf8_lossy(&m.virtual_prefix).into_owned();
            if !out.contains(&p) {
                out.push(p);
            }
        }
    }
    out
}

fn join_host_str(host: &str, rest: &str) -> String {
    if host == "/" {
        if rest.is_empty() {
            "/".to_string()
        } else {
            rest.to_string()
        }
    } else if rest.is_empty() {
        host.to_string()
    } else {
        format!("{host}{rest}")
    }
}

/// Translate a Rust path string (used by `darwin-dyld` and higher-level helpers).
pub fn translate_path_str(darwin_path: &str) -> String {
    let translated = translate_path_str_raw(darwin_path);
    let tb = translated.as_bytes();
    if tb.is_empty() || tb.len() >= 4095 {
        return translated;
    }
    let mut check_buf = [0u8; 4096];
    check_buf[..tb.len()].copy_from_slice(tb);
    check_buf[tb.len()] = 0;
    if path_exists_cstr(check_buf.as_ptr()) {
        return translated;
    }
    let mut res_buf = [0u8; 4096];
    if let Some(len) = resolve_case_insensitive_slow(tb, &mut res_buf) {
        return String::from_utf8_lossy(&res_buf[..len]).into_owned();
    }
    translated
}

fn translate_path_str_raw(darwin_path: &str) -> String {
    let bytes = darwin_path.as_bytes();
    if let Some(rest) = strip_private_etc(bytes) {
        let rest_str = unsafe { std::str::from_utf8_unchecked(rest) };
        return format!("/etc{rest_str}");
    }

    if let Ok(guard) = ACTIVE_MOUNTS.read() {
        for rule in &guard.volume_mounts {
            if matches_tree(bytes, &rule.virtual_prefix) {
                let rest = &bytes[rule.virtual_prefix.len()..];
                let host = String::from_utf8_lossy(&rule.host_prefix);
                let rest_str = String::from_utf8_lossy(rest);
                return join_host_str(&host, &rest_str);
            }
        }
        for rule in &guard.user_dir_mounts {
            if matches_tree(bytes, &rule.virtual_prefix) {
                let rest = &bytes[rule.virtual_prefix.len()..];
                let host = String::from_utf8_lossy(&rule.host_prefix);
                let rest_str = String::from_utf8_lossy(rest);
                return join_host_str(&host, &rest_str);
            }
        }
    }

    if let Some(root) = get_prefix_macos_root() {
        if !matches_tree(bytes, root.as_bytes()) && is_prefix_macos_tree(bytes) {
            return format!("{root}{darwin_path}");
        }
    } else {
        if let Some(rest) = darwin_path.strip_prefix("/private/tmp") {
            if rest.is_empty() || rest.starts_with('/') {
                return format!("/tmp{rest}");
            }
        }
        if let Some(rest) = darwin_path.strip_prefix("/private/var") {
            if rest.is_empty() || rest.starts_with('/') {
                return format!("/var{rest}");
            }
        }
    }

    darwin_path.to_string()
}

/// Translate common macOS path prefixes into a stack buffer for async-signal-safe syscalls.
pub fn translate_c_path(path_ptr: *const u8, buf: &mut [u8; 4096]) -> *const u8 {
    let translated = translate_c_path_raw(path_ptr, buf);
    resolve_case_insensitive_cpath(translated, buf)
}

fn translate_c_path_raw(path_ptr: *const u8, buf: &mut [u8; 4096]) -> *const u8 {
    if path_ptr.is_null() {
        return path_ptr;
    }
    let slice = unsafe { c_bytes(path_ptr) };

    if let Some(rest) = strip_private_etc(slice) {
        return write_host_prefixed(b"/etc", rest, buf, path_ptr);
    }

    if let Ok(guard) = ACTIVE_MOUNTS.try_read() {
        for rule in &guard.volume_mounts {
            if matches_tree(slice, &rule.virtual_prefix) {
                let rest = &slice[rule.virtual_prefix.len()..];
                return write_host_prefixed(&rule.host_prefix, rest, buf, path_ptr);
            }
        }
        for rule in &guard.user_dir_mounts {
            if matches_tree(slice, &rule.virtual_prefix) {
                let rest = &slice[rule.virtual_prefix.len()..];
                return write_host_prefixed(&rule.host_prefix, rest, buf, path_ptr);
            }
        }
    }

    if is_prefix_macos_tree(slice) {
        if let Ok(guard) = PREFIX_MACOS_ROOT.try_read() {
            if let Some(ref root) = *guard {
                if !matches_tree(slice, root) {
                    return write_host_prefixed(root, slice, buf, path_ptr);
                }
                return path_ptr;
            }
        }
        if matches_tree(slice, b"/private/tmp") {
            return write_host_prefixed(b"/tmp", &slice[b"/private/tmp".len()..], buf, path_ptr);
        }
        if matches_tree(slice, b"/private/var") {
            return write_host_prefixed(b"/var", &slice[b"/private/var".len()..], buf, path_ptr);
        }
    }

    path_ptr
}

#[inline]
fn path_exists_cstr(cpath: *const u8) -> bool {
    let mut st = [0u8; 160];
    unsafe { raw_syscall2(NR_LSTAT, cpath as u64, st.as_mut_ptr() as u64) == 0 }
}

fn resolve_case_insensitive_cpath(translated_ptr: *const u8, buf: &mut [u8; 4096]) -> *const u8 {
    if translated_ptr.is_null() || path_exists_cstr(translated_ptr) {
        return translated_ptr;
    }
    let slice = unsafe { c_bytes(translated_ptr) };
    let mut res_buf = [0u8; 4096];
    if let Some(len) = resolve_case_insensitive_slow(slice, &mut res_buf) {
        buf[..=len].copy_from_slice(&res_buf[..=len]);
        buf.as_ptr()
    } else {
        translated_ptr
    }
}

#[inline(never)]
fn resolve_case_insensitive_slow(src: &[u8], out: &mut [u8; 4096]) -> Option<usize> {
    if src.is_empty() || src.len() >= 4095 {
        return None;
    }
    if matches_tree(src, b"/proc") || matches_tree(src, b"/sys") || matches_tree(src, b"/dev") {
        return None;
    }

    let is_abs = src[0] == b'/';
    let had_trailing_slash = src.len() > 1 && src.ends_with(b"/");

    let (mut out_len, rest): (usize, &[u8]) = if is_abs {
        let mut work = [0u8; 4096];
        work[..src.len()].copy_from_slice(src);
        let mut anc_len = src.len();
        while anc_len > 1 && work[anc_len - 1] == b'/' {
            anc_len -= 1;
        }
        loop {
            work[anc_len] = 0;
            if path_exists_cstr(work.as_ptr()) || anc_len == 1 {
                break;
            }
            while anc_len > 1 && work[anc_len - 1] != b'/' {
                anc_len -= 1;
            }
            while anc_len > 1 && work[anc_len - 1] == b'/' {
                anc_len -= 1;
            }
        }
        out[..anc_len].copy_from_slice(&work[..anc_len]);
        out[anc_len] = 0;
        (anc_len, &src[anc_len..])
    } else {
        if !path_exists_cstr(b".\0".as_ptr()) {
            return None;
        }
        out[0] = 0;
        (0, src)
    };

    let mut pos = 0usize;
    let mut changed = false;

    while pos < rest.len() {
        while pos < rest.len() && rest[pos] == b'/' {
            pos += 1;
        }
        if pos >= rest.len() {
            break;
        }
        let comp_start = pos;
        while pos < rest.len() && rest[pos] != b'/' {
            pos += 1;
        }
        let comp = &rest[comp_start..pos];
        if comp == b"." {
            continue;
        }

        let need_sep = out_len > 0 && out[out_len - 1] != b'/';
        let sep_len = usize::from(need_sep);

        if comp == b".." {
            if out_len + sep_len + 2 >= 4095 {
                return None;
            }
            if need_sep {
                out[out_len] = b'/';
                out_len += 1;
            }
            out[out_len..out_len + 2].copy_from_slice(b"..");
            out_len += 2;
            out[out_len] = 0;
            continue;
        }

        let prev_len = out_len;
        if prev_len + sep_len + comp.len() >= 4095 {
            return None;
        }
        if need_sep {
            out[out_len] = b'/';
            out_len += 1;
        }
        out[out_len..out_len + comp.len()].copy_from_slice(comp);
        out_len += comp.len();
        out[out_len] = 0;

        if path_exists_cstr(out.as_ptr()) {
            continue;
        }

        out_len = prev_len;
        out[out_len] = 0;

        let dir_ptr = if prev_len == 0 {
            if is_abs {
                b"/\0".as_ptr()
            } else {
                b".\0".as_ptr()
            }
        } else {
            out.as_ptr()
        };

        let fd = unsafe {
            raw_syscall4(NR_OPENAT, AT_FDCWD, dir_ptr as u64, O_RDONLY_DIR_CLOEXEC, 0)
        };
        if fd < 0 {
            let tail = &rest[comp_start..];
            if out_len + sep_len + tail.len() >= 4095 {
                return None;
            }
            if need_sep {
                out[out_len] = b'/';
                out_len += 1;
            }
            out[out_len..out_len + tail.len()].copy_from_slice(tail);
            out_len += tail.len();
            break;
        }

        let mut dent_buf = [0u8; 2048];
        let mut matched = false;
        'scan: loop {
            let n = unsafe {
                raw_syscall3(
                    NR_GETDENTS64,
                    fd as u64,
                    dent_buf.as_mut_ptr() as u64,
                    dent_buf.len() as u64,
                )
            };
            if n <= 0 {
                break;
            }
            let n = n as usize;
            let mut off = 0usize;
            while off + 19 < n {
                let reclen = u16::from_ne_bytes([dent_buf[off + 16], dent_buf[off + 17]]) as usize;
                if reclen < 20 || off + reclen > n {
                    break 'scan;
                }
                let name_start = off + 19;
                let name_end = off + reclen;
                let mut end = name_start;
                while end < name_end && dent_buf[end] != 0 {
                    end += 1;
                }
                let d_name = &dent_buf[name_start..end];
                if d_name.len() == comp.len() && d_name.eq_ignore_ascii_case(comp) {
                    if out_len + sep_len + d_name.len() >= 4095 {
                        break 'scan;
                    }
                    if need_sep {
                        out[out_len] = b'/';
                        out_len += 1;
                    }
                    out[out_len..out_len + d_name.len()].copy_from_slice(d_name);
                    out_len += d_name.len();
                    out[out_len] = 0;
                    matched = true;
                    changed = true;
                    break 'scan;
                }
                off += reclen;
            }
        }
        unsafe { raw_syscall1(NR_CLOSE, fd as u64) };

        if !matched {
            let tail = &rest[comp_start..];
            if out_len + sep_len + tail.len() >= 4095 {
                return None;
            }
            if need_sep {
                out[out_len] = b'/';
                out_len += 1;
            }
            out[out_len..out_len + tail.len()].copy_from_slice(tail);
            out_len += tail.len();
            break;
        }
    }

    if had_trailing_slash && out_len > 1 && out[out_len - 1] != b'/' && out_len + 1 < 4095 {
        out[out_len] = b'/';
        out_len += 1;
    }

    if changed {
        out[out_len] = 0;
        Some(out_len)
    } else {
        None
    }
}

#[inline]
unsafe fn c_bytes<'a>(path_ptr: *const u8) -> &'a [u8] {
    let mut len = 0usize;
    while len < 4095 {
        if unsafe { *path_ptr.add(len) } == 0 {
            break;
        }
        len += 1;
    }
    unsafe { core::slice::from_raw_parts(path_ptr, len) }
}

fn write_host_prefixed(
    prefix: &[u8],
    rest: &[u8],
    buf: &mut [u8; 4096],
    fallback: *const u8,
) -> *const u8 {
    if prefix == b"/" {
        if rest.is_empty() {
            buf[0] = b'/';
            buf[1] = 0;
            return buf.as_ptr();
        }
        if rest.len() < buf.len() {
            buf[..rest.len()].copy_from_slice(rest);
            buf[rest.len()] = 0;
            return buf.as_ptr();
        }
        return fallback;
    }
    if prefix.len() + rest.len() + 1 <= buf.len() {
        buf[..prefix.len()].copy_from_slice(prefix);
        buf[prefix.len()..prefix.len() + rest.len()].copy_from_slice(rest);
        buf[prefix.len() + rest.len()] = 0;
        buf.as_ptr()
    } else {
        fallback
    }
}

/// Normalize an absolute path slice (resolving `.` and `..` and collapsing duplicate `/`)
/// into `out`, returning the normalized subslice without allocating.
fn normalize_abs_bytes<'a>(raw: &[u8], out: &'a mut [u8; 4096]) -> &'a [u8] {
    let mut stack_starts = [0usize; 256];
    let mut depth = 0usize;
    let mut len = 1usize;
    out[0] = b'/';

    for seg in raw.split(|&b| b == b'/') {
        if seg.is_empty() || seg == b"." {
            continue;
        }
        if seg == b".." {
            if depth > 0 {
                depth -= 1;
                len = stack_starts[depth];
                if len == 0 {
                    out[0] = b'/';
                    len = 1;
                }
            }
            continue;
        }
        let prev_len = if len == 1 && out[0] == b'/' { 0 } else { len };
        let needed = (if len > 1 { 1 } else { 0 }) + seg.len();
        if len + needed >= out.len() || depth >= stack_starts.len() {
            break;
        }
        stack_starts[depth] = prev_len;
        depth += 1;
        if len > 1 {
            out[len] = b'/';
            len += 1;
        }
        out[len..len + seg.len()].copy_from_slice(seg);
        len += seg.len();
    }
    &out[..len]
}

fn is_prefix_managed_writable(norm: &[u8]) -> bool {
    if let Ok(guard) = PREFIX_MACOS_ROOT.try_read() {
        if let Some(ref root) = *guard {
            if matches_tree(norm, root) {
                return true;
            }
        }
    }
    if matches_tree(norm, b"/tmp")
        || matches_tree(norm, b"/dev/shm")
        || matches_tree(norm, b"/private/tmp")
        || matches_tree(norm, b"/private/var")
        || matches_tree(norm, b"/Applications")
        || matches_tree(norm, b"/Library")
        || matches_tree(norm, b"/System")
        || matches_tree(norm, b"/Users")
        || matches_tree(norm, b"/Volumes")
    {
        return true;
    }
    false
}

fn is_normalized_path_read_only(norm: &[u8]) -> bool {
    let Ok(guard) = ACTIVE_MOUNTS.try_read() else {
        return false;
    };

    for rule in &guard.volume_mounts {
        if matches_tree(norm, &rule.virtual_prefix) {
            return rule.read_only;
        }
    }
    for rule in &guard.user_dir_mounts {
        if matches_tree(norm, &rule.virtual_prefix) {
            return rule.read_only;
        }
    }

    if is_prefix_managed_writable(norm) {
        return false;
    }

    let check_target = if strip_private_etc(norm).is_some() {
        norm
    } else {
        norm
    };
    for rule in &guard.host_ro_rules {
        if matches_tree(check_target, &rule.host_prefix) {
            return rule.read_only;
        }
    }

    false
}

fn resolve_dirfd_bytes(dirfd: i32, out: &mut [u8; 4096]) -> usize {
    if dirfd == -2 || dirfd == -100 {
        let rc = unsafe { raw_syscall2(NR_GETCWD, out.as_mut_ptr() as u64, (out.len() - 1) as u64) };
        if rc > 0 {
            let max = (rc as usize).min(out.len());
            let nul = out[..max].iter().position(|&b| b == 0).unwrap_or(max);
            return nul;
        }
        return 0;
    }
    if dirfd >= 0 {
        let mut proc_path = [0u8; 48];
        let prefix = b"/proc/self/fd/";
        proc_path[..prefix.len()].copy_from_slice(prefix);
        let mut n = prefix.len();
        let mut num_buf = [0u8; 16];
        let mut v = dirfd as u32;
        let mut k = 0usize;
        if v == 0 {
            num_buf[0] = b'0';
            k = 1;
        } else {
            while v > 0 && k < num_buf.len() {
                num_buf[k] = b'0' + (v % 10) as u8;
                v /= 10;
                k += 1;
            }
        }
        while k > 0 {
            k -= 1;
            proc_path[n] = num_buf[k];
            n += 1;
        }
        proc_path[n] = 0;
        let rc = unsafe {
            raw_syscall3(
                NR_READLINK,
                proc_path.as_ptr() as u64,
                out.as_mut_ptr() as u64,
                (out.len() - 1) as u64,
            )
        };
        if rc > 0 {
            return (rc as usize).min(out.len() - 1);
        }
    }
    0
}

pub fn is_path_read_only(path: &str) -> bool {
    if !HAS_RO_MOUNTS.load(Ordering::Acquire) {
        return false;
    }
    is_bytes_read_only_at(-2, path.as_bytes())
}

pub fn is_c_path_read_only(path_ptr: *const u8) -> bool {
    if !HAS_RO_MOUNTS.load(Ordering::Acquire) || path_ptr.is_null() {
        return false;
    }
    let slice = unsafe { c_bytes(path_ptr) };
    is_bytes_read_only_at(-2, slice)
}

pub fn is_c_path_read_only_at(dirfd: i32, path_ptr: *const u8) -> bool {
    if !HAS_RO_MOUNTS.load(Ordering::Acquire) || path_ptr.is_null() {
        return false;
    }
    let slice = unsafe { c_bytes(path_ptr) };
    is_bytes_read_only_at(dirfd, slice)
}

fn is_bytes_read_only_at(dirfd: i32, slice: &[u8]) -> bool {
    let mut joined = [0u8; 4096];
    let raw_abs: &[u8] = if slice.starts_with(b"/") {
        slice
    } else {
        let mut base = [0u8; 4096];
        let blen = resolve_dirfd_bytes(dirfd, &mut base);
        if blen == 0 {
            return false;
        }
        let mut pos = blen.min(joined.len() - 2);
        joined[..pos].copy_from_slice(&base[..pos]);
        if pos > 0 && joined[pos - 1] != b'/' {
            joined[pos] = b'/';
            pos += 1;
        }
        let take = slice.len().min(joined.len() - pos - 1);
        joined[pos..pos + take].copy_from_slice(&slice[..take]);
        &joined[..pos + take]
    };

    let mut norm_buf = [0u8; 4096];
    let norm = normalize_abs_bytes(raw_abs, &mut norm_buf);
    is_normalized_path_read_only(norm)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mounts::MountEntry;
    use std::ffi::{CStr, CString};
    use std::sync::Mutex;

    static TEST_LOCK: Mutex<()> = Mutex::new(());

    fn translate_c(input: &str) -> String {
        let cs = CString::new(input).unwrap();
        let mut buf = [0u8; 4096];
        let ptr = translate_c_path(cs.as_ptr() as *const u8, &mut buf);
        unsafe { CStr::from_ptr(ptr as *const std::ffi::c_char) }
            .to_string_lossy()
            .into_owned()
    }

    #[test]
    fn translates_virtual_macos_trees_into_prefix() {
        let _g = TEST_LOCK.lock().unwrap();
        set_filesystem_settings(&MacFilesystemSettings::default());
        set_prefix_macos_root(Some("/bottles/atem/macos"));

        let cases = [
            (
                "/Library/Frameworks/Foo.framework",
                "/bottles/atem/macos/Library/Frameworks/Foo.framework",
            ),
            (
                "/Applications/ATEM.app",
                "/bottles/atem/macos/Applications/ATEM.app",
            ),
            (
                "/System/Library/Frameworks/Cocoa.framework",
                "/bottles/atem/macos/System/Library/Frameworks/Cocoa.framework",
            ),
            (
                "/usr/lib/libSystem.B.dylib",
                "/bottles/atem/macos/usr/lib/libSystem.B.dylib",
            ),
            (
                "/usr/lib/system/libdispatch.dylib",
                "/bottles/atem/macos/usr/lib/system/libdispatch.dylib",
            ),
            ("/usr/lib/libc.so.6", "/usr/lib/libc.so.6"),
            (
                "/Users/user/Library/Preferences/com.test.plist",
                "/bottles/atem/macos/Users/user/Library/Preferences/com.test.plist",
            ),
            (
                "/Volumes/Macintosh HD/Library/Application Support",
                "/bottles/atem/macos/Volumes/Macintosh HD/Library/Application Support",
            ),
            (
                "/private/tmp/ipc.sock",
                "/bottles/atem/macos/private/tmp/ipc.sock",
            ),
            (
                "/private/var/folders/xx/cache",
                "/bottles/atem/macos/private/var/folders/xx/cache",
            ),
            ("/private/etc/hosts", "/etc/hosts"),
            ("/tmp/macrun_test_123", "/tmp/macrun_test_123"),
            (
                "/bottles/atem/macos/Library/AlreadyPrefixed",
                "/bottles/atem/macos/Library/AlreadyPrefixed",
            ),
        ];

        for (src, expected) in cases {
            assert_eq!(translate_path_str(src), expected, "str mismatch for {src}");
            assert_eq!(translate_c(src), expected, "c mismatch for {src}");
        }

        set_prefix_macos_root(None);
    }

    #[test]
    fn translates_without_prefix() {
        let _g = TEST_LOCK.lock().unwrap();
        set_filesystem_settings(&MacFilesystemSettings::default());
        set_prefix_macos_root(None);

        assert_eq!(translate_path_str("/private/tmp/foo"), "/tmp/foo");
        assert_eq!(translate_c("/private/var/run/x"), "/var/run/x");
        assert_eq!(translate_path_str("/private/etc/resolv.conf"), "/etc/resolv.conf");
        assert_eq!(translate_path_str("/Library/Preferences"), "/Library/Preferences");
        assert_eq!(translate_c("/tmp/host_only"), "/tmp/host_only");
    }

    #[test]
    fn volume_mounts_user_dirs_and_read_only_enforcement() {
        let _g = TEST_LOCK.lock().unwrap();
        set_prefix_macos_root(Some("/bottles/atem/macos"));

        let mut cfg = MacFilesystemSettings {
            user_dirs: UserDirsMode::HostRo,
            host_home: Some("/var/home/okuu".to_string()),
            ..Default::default()
        };
        cfg.upsert_mount(MountEntry {
            name: "Home".to_string(),
            host_path: "/var/home/okuu".to_string(),
            read_only: true,
        })
        .unwrap();
        cfg.upsert_mount(MountEntry {
            name: "Host".to_string(),
            host_path: "/".to_string(),
            read_only: true,
        })
        .unwrap();
        cfg.upsert_mount(MountEntry {
            name: "Shared".to_string(),
            host_path: "/var/home/okuu/shared".to_string(),
            read_only: false,
        })
        .unwrap();
        set_filesystem_settings(&cfg);

        // /Volumes/<Name> translations without double slash
        assert_eq!(translate_path_str("/Volumes/Host"), "/");
        assert_eq!(translate_path_str("/Volumes/Host/etc/hosts"), "/etc/hosts");
        assert_eq!(translate_c("/Volumes/Host/var/log"), "/var/log");
        assert_eq!(
            translate_path_str("/Volumes/Home/Documents/show.xml"),
            "/var/home/okuu/Documents/show.xml"
        );
        // Wine-style user dirs redirect while Library stays isolated in prefix
        assert_eq!(
            translate_c("/Users/user/Desktop/notes.txt"),
            "/var/home/okuu/Desktop/notes.txt"
        );
        assert_eq!(
            translate_path_str("/Users/user/Library/Preferences/com.bmd.plist"),
            "/bottles/atem/macos/Users/user/Library/Preferences/com.bmd.plist"
        );
        assert_eq!(
            translate_path_str("/Volumes/Macintosh HD/Applications"),
            "/bottles/atem/macos/Volumes/Macintosh HD/Applications"
        );

        // Read-only checks (virtual, dotdot traversal, host path, and writable exceptions)
        assert!(is_path_read_only("/Volumes/Home/Documents/show.xml"));
        assert!(is_path_read_only("/Volumes/Host/etc/passwd"));
        assert!(is_path_read_only("/tmp/../Volumes/Host/etc/passwd"));
        assert!(is_path_read_only("/Users/user/Documents/file.txt"));
        assert!(is_path_read_only("/Users/user/Desktop/../Documents/file.txt"));
        assert!(is_path_read_only("/var/home/okuu/Desktop/file.txt"));

        // Writable locations: rw mount, rw host override, prefix internals, /tmp
        assert!(!is_path_read_only("/Volumes/Shared/export.xml"));
        assert!(!is_path_read_only("/var/home/okuu/shared/export.xml"));
        assert!(!is_path_read_only("/Users/user/Library/Preferences/com.bmd.plist"));
        assert!(!is_path_read_only("/bottles/atem/macos/Users/user/Library/Preferences/p.plist"));
        assert!(!is_path_read_only("/private/tmp/scratch"));

        let vols = get_mounted_volume_paths();
        assert!(vols.contains(&"/Volumes/Macintosh HD".to_string()));
        assert!(vols.contains(&"/Volumes/Home".to_string()));
        assert!(vols.contains(&"/Volumes/Host".to_string()));

        set_filesystem_settings(&MacFilesystemSettings::default());
        set_prefix_macos_root(None);
    }

    #[test]
    fn per_directory_user_dir_override_allows_rw_documents_with_ro_desktop() {
        let _g = TEST_LOCK.lock().unwrap();
        use crate::mounts::{UserDirKind, UserDirOverride};
        set_prefix_macos_root(Some("/bottles/test/macos"));
        let mut cfg = MacFilesystemSettings {
            user_dirs: UserDirsMode::HostRo,
            host_home: Some("/var/home/okuu".to_string()),
            ..Default::default()
        };
        cfg.upsert_user_dir_override(UserDirOverride {
            dir: UserDirKind::Documents,
            mode: UserDirsMode::Host,
            host_path: Some("/tmp/active_docs".to_string()),
        })
        .unwrap();
        set_filesystem_settings(&cfg);

        assert_eq!(
            translate_path_str("/Users/user/Documents/Resolume Arena"),
            "/tmp/active_docs/Resolume Arena"
        );
        assert!(!is_path_read_only("/Users/user/Documents/Resolume Arena/a.avc"));
        assert!(is_path_read_only("/Users/user/Desktop/notes.txt"));

        set_filesystem_settings(&MacFilesystemSettings::default());
        set_prefix_macos_root(None);
    }

    #[test]
    fn case_insensitive_fallback_resolves_mismatched_components() {
        let _g = TEST_LOCK.lock().unwrap();
        set_filesystem_settings(&MacFilesystemSettings::default());
        set_prefix_macos_root(None);

        let root = std::env::temp_dir().join(format!("macrun_case_vfs_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let res_dir = root.join("Contents/Resources");
        let plugins_dir = root.join("Contents/PlugIns");
        std::fs::create_dir_all(&res_dir).unwrap();
        std::fs::create_dir_all(&plugins_dir).unwrap();
        let pak = res_dir.join("qtwebengine_resources.pak");
        std::fs::write(&pak, b"pak").unwrap();
        std::fs::write(plugins_dir.join("Test.dylib"), b"dylib").unwrap();

        let root_s = root.to_string_lossy().into_owned();
        let pak_s = pak.to_string_lossy().into_owned();
        let res_dir_s = res_dir.to_string_lossy().into_owned();

        let cases = [
            (
                format!("{root_s}/Contents/resources/qtwebengine_resources.pak"),
                pak_s.clone(),
            ),
            (
                format!("{root_s}/contents/RESOURCES/QTWEBENGINE_RESOURCES.PAK"),
                pak_s.clone(),
            ),
            (
                format!("{root_s}/Contents/resources"),
                res_dir_s.clone(),
            ),
            (
                format!("{root_s}/Contents/resources/"),
                format!("{res_dir_s}/"),
            ),
            (
                format!("{root_s}/Contents/resources/created_later.txt"),
                format!("{res_dir_s}/created_later.txt"),
            ),
            (
                format!("{root_s}/contents/plugins/test.dylib"),
                format!("{root_s}/Contents/PlugIns/Test.dylib"),
            ),
            (pak_s.clone(), pak_s),
            (
                format!("{root_s}/nonexistent/missing.txt"),
                format!("{root_s}/nonexistent/missing.txt"),
            ),
        ];

        for (src, expected) in cases {
            assert_eq!(translate_path_str(&src), expected, "str mismatch for {src}");
            assert_eq!(translate_c(&src), expected, "c mismatch for {src}");
        }

        let _ = std::fs::remove_dir_all(&root);
    }
}
