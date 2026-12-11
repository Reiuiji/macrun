//! Async-signal-safe in-process crash capture, diagnostic ring buffer, and crash report writer.

use core::cell::UnsafeCell;
use core::ffi::{CStr, c_char, c_int, c_long, c_void};
use core::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, AtomicUsize, Ordering};
use std::path::{Path, PathBuf};

use crate::runtime::{DarwinDlInfo, try_rt_dladdr_with_slide};

#[repr(C)]
struct Timespec {
    tv_sec: i64,
    tv_nsec: i64,
}

unsafe extern "C" {
    fn open(pathname: *const c_char, flags: c_int, ...) -> c_int;
    fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;
    fn write(fd: c_int, buf: *const c_void, count: usize) -> isize;
    fn close(fd: c_int) -> c_int;
    fn pipe2(pipefd: *mut c_int, flags: c_int) -> c_int;
    fn getpid() -> c_int;
    fn syscall(number: c_long, ...) -> c_long;
    fn nanosleep(req: *const Timespec, rem: *mut Timespec) -> c_int;
    fn _exit(status: c_int) -> !;
}

const STDERR_FILENO: c_int = 2;
const O_WRONLY: c_int = 1;
const O_CREAT: c_int = 0o100;
const O_TRUNC: c_int = 0o1000;
const O_CLOEXEC: c_int = 0o2000000;
const EINTR: c_int = 4;
const MAX_BACKTRACE_FRAMES: usize = 32;

#[cfg(target_arch = "x86_64")]
const SYS_GETTID: c_long = 186;
#[cfg(target_arch = "aarch64")]
const SYS_GETTID: c_long = 178;
#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
const SYS_GETTID: c_long = 186;

const DIAG_SLOTS: usize = 64;
const DIAG_ENTRY_LEN: usize = 192;

#[derive(Debug, Clone, Copy, Default)]
pub struct CrashRegs {
    pub rip: usize,
    pub rsp: usize,
    pub rbp: usize,
    pub rax: usize,
    pub rbx: usize,
    pub rcx: usize,
    pub rdx: usize,
    pub rsi: usize,
    pub rdi: usize,
    pub r8: usize,
    pub r9: usize,
    pub r10: usize,
    pub r11: usize,
    pub r12: usize,
    pub r13: usize,
    pub r14: usize,
    pub r15: usize,
    pub eflags: usize,
}

struct StaticText<const N: usize> {
    lock: AtomicBool,
    len: AtomicUsize,
    buf: UnsafeCell<[u8; N]>,
}

unsafe impl<const N: usize> Sync for StaticText<N> {}

impl<const N: usize> StaticText<N> {
    const fn new() -> Self {
        Self {
            lock: AtomicBool::new(false),
            len: AtomicUsize::new(0),
            buf: UnsafeCell::new([0u8; N]),
        }
    }

    fn set(&self, text: &str) {
        for _ in 0..1024 {
            if self
                .lock
                .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
                .is_ok()
            {
                let bytes = text.as_bytes();
                let copy_len = bytes.len().min(N.saturating_sub(1));
                self.len.store(0, Ordering::Release);
                unsafe {
                    let dst = &mut *self.buf.get();
                    dst[..copy_len].copy_from_slice(&bytes[..copy_len]);
                    dst[copy_len] = 0;
                }
                self.len.store(copy_len, Ordering::Release);
                self.lock.store(false, Ordering::Release);
                return;
            }
            core::hint::spin_loop();
        }
    }

    fn copy_to(&self, out: &mut [u8]) -> usize {
        if self.lock.load(Ordering::Acquire) {
            return 0;
        }
        let len = self.len.load(Ordering::Acquire);
        if len == 0 {
            return 0;
        }
        let n = len.min(out.len());
        unsafe {
            let src = &*self.buf.get();
            out[..n].copy_from_slice(&src[..n]);
        }
        if self.lock.load(Ordering::Acquire) {
            return 0;
        }
        n
    }
}

static CRASH_DIR: StaticText<4096> = StaticText::new();
static EXE_PATH: StaticText<4096> = StaticText::new();
static PREFIX_INFO: StaticText<1024> = StaticText::new();
static ARGS_TEXT: StaticText<2048> = StaticText::new();
static ABORT_REASON: StaticText<512> = StaticText::new();

static PROCESS_PID: AtomicI32 = AtomicI32::new(0);
static CRASH_STDOUT_ENABLED: AtomicBool = AtomicBool::new(false);
static MONITOR_ENABLED: AtomicBool = AtomicBool::new(false);

static CRASHING_TID: AtomicI64 = AtomicI64::new(0);
static CRASH_REPORT_DONE: AtomicI32 = AtomicI32::new(0);

struct DiagRing {
    lock: AtomicBool,
    seq: AtomicUsize,
    entries: UnsafeCell<[[u8; DIAG_ENTRY_LEN]; DIAG_SLOTS]>,
    lens: UnsafeCell<[usize; DIAG_SLOTS]>,
}

unsafe impl Sync for DiagRing {}

static DIAG_RING: DiagRing = DiagRing {
    lock: AtomicBool::new(false),
    seq: AtomicUsize::new(0),
    entries: UnsafeCell::new([[0u8; DIAG_ENTRY_LEN]; DIAG_SLOTS]),
    lens: UnsafeCell::new([0usize; DIAG_SLOTS]),
};

/// Canonical default crash directory helper shared across `darwin-dyld` and `macrun`.
pub fn default_crash_dir(prefix_root: Option<&Path>) -> PathBuf {
    if let Some(root) = prefix_root {
        return root.join("crashes");
    }
    if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
        if !xdg.is_empty() {
            return PathBuf::from(xdg).join("macrun").join("crashes");
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        if !home.is_empty() {
            return PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("macrun")
                .join("crashes");
        }
    }
    PathBuf::from("/tmp/macrun/crashes")
}

/// Initialize fixed-size static crash metadata buffers from process env and launch arguments.
/// Must be called before arming signal handlers or running guest code.
pub fn init_from_env(app_path: &str, prefix_info: Option<&str>, args: &[String]) {
    let existing_dir = std::env::var("MACRUN_CRASH_DIR")
        .ok()
        .filter(|s| !s.trim().is_empty());

    let crash_dir = if let Some(ref d) = existing_dir {
        PathBuf::from(d)
    } else {
        let prefix_path = prefix_info
            .filter(|p| !p.is_empty() && (p.starts_with('/') || p.contains('/')))
            .map(Path::new);
        default_crash_dir(prefix_path)
    };

    if !crash_dir.as_os_str().is_empty() {
        let _ = std::fs::create_dir_all(&crash_dir);
        if existing_dir.is_none() {
            unsafe {
                std::env::set_var("MACRUN_CRASH_DIR", crash_dir.as_os_str());
            }
        }
        CRASH_DIR.set(&crash_dir.to_string_lossy());
    }

    let monitor = std::env::var("MACRUN_MONITOR").ok().as_deref() == Some("1");
    let crash_stdout =
        monitor || std::env::var("MACRUN_CRASH_STDOUT").ok().as_deref() == Some("1");
    MONITOR_ENABLED.store(monitor, Ordering::Release);
    CRASH_STDOUT_ENABLED.store(crash_stdout, Ordering::Release);

    EXE_PATH.set(app_path);
    PREFIX_INFO.set(prefix_info.unwrap_or(""));

    let mut joined = String::new();
    for (idx, a) in args.iter().enumerate() {
        if idx > 0 {
            joined.push(' ');
        }
        joined.push_str(a);
        if joined.len() >= 2000 {
            break;
        }
    }
    ARGS_TEXT.set(&joined);

    PROCESS_PID.store(unsafe { getpid() }, Ordering::Release);
}

/// Record a diagnostic event into the lock-free/try-lock bounded ring buffer.
pub fn record_diag(category: &str, message: &str) {
    let mut acquired = false;
    for _ in 0..64 {
        if DIAG_RING
            .lock
            .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_ok()
        {
            acquired = true;
            break;
        }
        core::hint::spin_loop();
    }
    if !acquired {
        return;
    }

    let seq = DIAG_RING.seq.load(Ordering::Relaxed);
    let slot = seq % DIAG_SLOTS;

    let mut local_entry = [0u8; DIAG_ENTRY_LEN];
    let mut pos = 0usize;

    let mut push_clean = |bytes: &[u8]| {
        for &b in bytes {
            if pos >= DIAG_ENTRY_LEN {
                break;
            }
            local_entry[pos] = if b == b'\n' || b == b'\r' || b == 0 {
                b' '
            } else {
                b
            };
            pos += 1;
        }
    };

    push_clean(b"[");
    push_clean(category.as_bytes());
    push_clean(b"] ");
    push_clean(message.as_bytes());

    unsafe {
        let slot_ptr = (*DIAG_RING.entries.get()).as_mut_ptr().add(slot) as *mut u8;
        core::ptr::copy_nonoverlapping(local_entry.as_ptr(), slot_ptr, pos);
        *(*DIAG_RING.lens.get()).as_mut_ptr().add(slot) = pos;
    }

    DIAG_RING.seq.store(seq.wrapping_add(1), Ordering::Release);
    DIAG_RING.lock.store(false, Ordering::Release);
}

/// Record a structured fatal abort reason before aborting or exiting.
pub fn set_abort_reason(reason: &str) {
    ABORT_REASON.set(reason);
}

#[inline]
fn current_tid() -> i64 {
    let tid = unsafe { syscall(SYS_GETTID) as i64 };
    if tid <= 0 {
        unsafe { getpid() as i64 }
    } else {
        tid
    }
}

fn write_all_raw(fd: c_int, mut buf: &[u8]) {
    if fd < 0 {
        return;
    }
    while !buf.is_empty() {
        let n = unsafe { write(fd, buf.as_ptr() as *const c_void, buf.len()) };
        if n < 0 {
            // Best-effort EINTR retry without touching errno TLS if not needed;
            // retry a bounded number of times on negative return? No, write only fails
            // transiently on EINTR; break on EBADF/EPIPE/ENOSPC to avoid spinning forever.
            break;
        }
        if n == 0 {
            break;
        }
        buf = &buf[n as usize..];
    }
}

fn write_all_retry_eintr(fd: c_int, mut buf: &[u8]) {
    if fd < 0 {
        return;
    }
    let mut eintr_retries = 0u32;
    while !buf.is_empty() {
        let n = unsafe { write(fd, buf.as_ptr() as *const c_void, buf.len()) };
        if n < 0 {
            eintr_retries += 1;
            if eintr_retries < 8 {
                let ts = Timespec {
                    tv_sec: 0,
                    tv_nsec: 100_000,
                };
                unsafe { nanosleep(&ts, core::ptr::null_mut()) };
                continue;
            }
            break;
        }
        if n == 0 {
            break;
        }
        let written = n as usize;
        buf = &buf[written..];
        let _ = EINTR;
    }
}

struct CrashWriter {
    file_fd: c_int,
    stderr_full: bool,
    buf: [u8; 1024],
    pos: usize,
}

impl CrashWriter {
    fn new(file_fd: c_int, stderr_full: bool) -> Self {
        Self {
            file_fd,
            stderr_full,
            buf: [0u8; 1024],
            pos: 0,
        }
    }

    fn flush(&mut self) {
        if self.pos == 0 {
            return;
        }
        let slice = &self.buf[..self.pos];
        if self.file_fd >= 0 {
            write_all_retry_eintr(self.file_fd, slice);
        }
        if self.stderr_full {
            write_all_raw(STDERR_FILENO, slice);
        }
        self.pos = 0;
    }

    fn push_bytes(&mut self, bytes: &[u8]) {
        let mut rem = bytes;
        while !rem.is_empty() {
            let space = self.buf.len() - self.pos;
            if space == 0 {
                self.flush();
            }
            let take = rem.len().min(self.buf.len() - self.pos);
            self.buf[self.pos..self.pos + take].copy_from_slice(&rem[..take]);
            self.pos += take;
            rem = &rem[take..];
        }
    }

    fn push_str(&mut self, s: &str) {
        self.push_bytes(s.as_bytes());
    }

    fn push_u64(&mut self, mut v: u64) {
        let mut tmp = [0u8; 24];
        let mut idx = tmp.len();
        if v == 0 {
            self.push_bytes(b"0");
            return;
        }
        while v > 0 {
            idx -= 1;
            tmp[idx] = b'0' + (v % 10) as u8;
            v /= 10;
        }
        self.push_bytes(&tmp[idx..]);
    }

    fn push_i64(&mut self, v: i64) {
        if v < 0 {
            self.push_bytes(b"-");
            self.push_u64(v.wrapping_neg() as u64);
        } else {
            self.push_u64(v as u64);
        }
    }

    fn push_hex(&mut self, v: usize, min_width: usize) {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut tmp = [b'0'; 20];
        let mut idx = tmp.len();
        let mut x = v;
        if x == 0 {
            idx -= 1;
            tmp[idx] = b'0';
        } else {
            while x > 0 {
                idx -= 1;
                tmp[idx] = HEX[x & 0xf];
                x >>= 4;
            }
        }
        while tmp.len() - idx < min_width {
            idx -= 1;
            tmp[idx] = b'0';
        }
        self.push_bytes(b"0x");
        self.push_bytes(&tmp[idx..]);
    }

    fn push_signed_hex(&mut self, v: isize) {
        if v < 0 {
            self.push_bytes(b"-");
            self.push_hex(v.wrapping_neg() as usize, 1);
        } else {
            self.push_hex(v as usize, 1);
        }
    }

    fn push_cstr_lossy(&mut self, ptr: *const c_char, max_len: usize) {
        if ptr.is_null() {
            return;
        }
        let addr = ptr as usize;
        if addr < 0x10000 {
            return;
        }
        let mut len = 0usize;
        while len < max_len {
            let b = unsafe { *(ptr as *const u8).add(len) };
            if b == 0 {
                break;
            }
            len += 1;
        }
        let slice = unsafe { core::slice::from_raw_parts(ptr as *const u8, len) };
        self.push_bytes(slice);
    }

    fn push_cstr_basename(&mut self, ptr: *const c_char, max_len: usize) {
        if ptr.is_null() || (ptr as usize) < 0x10000 {
            self.push_str("?");
            return;
        }
        let mut len = 0usize;
        let mut last_slash = None;
        while len < max_len {
            let b = unsafe { *(ptr as *const u8).add(len) };
            if b == 0 {
                break;
            }
            if b == b'/' {
                last_slash = Some(len + 1);
            }
            len += 1;
        }
        let start = last_slash.unwrap_or(0);
        if start >= len {
            self.push_str("?");
        } else {
            let slice = unsafe { core::slice::from_raw_parts((ptr as *const u8).add(start), len - start) };
            self.push_bytes(slice);
        }
    }
}

fn safe_read_frame_pair(pipe_fds: [c_int; 2], rbp: usize) -> Option<[usize; 2]> {
    if pipe_fds[0] < 0 || pipe_fds[1] < 0 {
        return None;
    }
    if rbp < 0x10000 || (rbp & 0x7) != 0 || rbp > 0x0000_7fff_ffff_fff0 {
        return None;
    }
    let w = unsafe { write(pipe_fds[1], rbp as *const c_void, 16) };
    if w != 16 {
        return None;
    }
    let mut raw = [0u8; 16];
    let mut got = 0usize;
    while got < 16 {
        let r = unsafe {
            read(
                pipe_fds[0],
                raw.as_mut_ptr().add(got) as *mut c_void,
                16 - got,
            )
        };
        if r <= 0 {
            return None;
        }
        got += r as usize;
    }
    let next_rbp = usize::from_ne_bytes(raw[0..8].try_into().ok()?);
    let ret_rip = usize::from_ne_bytes(raw[8..16].try_into().ok()?);
    Some([next_rbp, ret_rip])
}

fn open_crash_file(pid: i32, path_out: &mut [u8; 1024]) -> (c_int, usize) {
    let cap_for_dir = path_out.len().saturating_sub(64);
    let dir_len = CRASH_DIR.copy_to(&mut path_out[..cap_for_dir]);
    if dir_len == 0 {
        return (-1, 0);
    }

    let mut pos = dir_len;

    if pos > 0 && path_out[pos - 1] != b'/' {
        path_out[pos] = b'/';
        pos += 1;
    }

    let prefix = b"crash_";
    path_out[pos..pos + prefix.len()].copy_from_slice(prefix);
    pos += prefix.len();

    let pid_val = if pid <= 0 { 0u64 } else { pid as u64 };
    let mut tmp = [0u8; 24];
    let mut idx = tmp.len();
    if pid_val == 0 {
        idx -= 1;
        tmp[idx] = b'0';
    } else {
        let mut x = pid_val;
        while x > 0 {
            idx -= 1;
            tmp[idx] = b'0' + (x % 10) as u8;
            x /= 10;
        }
    }
    let pid_bytes = &tmp[idx..];
    path_out[pos..pos + pid_bytes.len()].copy_from_slice(pid_bytes);
    pos += pid_bytes.len();

    let suffix = b".txt";
    path_out[pos..pos + suffix.len()].copy_from_slice(suffix);
    pos += suffix.len();
    path_out[pos] = 0;

    let fd = unsafe {
        open(
            path_out.as_ptr() as *const c_char,
            O_WRONLY | O_CREAT | O_TRUNC | O_CLOEXEC,
            0o644u32,
        )
    };
    (fd, pos)
}

fn signal_name(sig: i32) -> &'static str {
    match sig {
        4 => "SIGILL",
        5 => "SIGTRAP",
        6 => "SIGABRT",
        7 => "SIGBUS",
        8 => "SIGFPE",
        11 => "SIGSEGV",
        31 => "SIGSYS",
        _ => "SIG",
    }
}

fn write_frame(w: &mut CrashWriter, depth: usize, addr: usize) {
    let mut dl = DarwinDlInfo {
        dli_fname: core::ptr::null(),
        dli_fbase: core::ptr::null_mut(),
        dli_sname: core::ptr::null(),
        dli_saddr: core::ptr::null_mut(),
    };
    let mut slide: isize = 0;
    w.push_str("  #");
    if depth < 10 {
        w.push_str(" ");
    }
    w.push_u64(depth as u64);
    w.push_str(" ");
    w.push_hex(addr, 12);

    if try_rt_dladdr_with_slide(addr, &mut dl, &mut slide) != 0 {
        w.push_str("  ");
        w.push_cstr_basename(dl.dli_fname, 512);
        let img_off = addr.saturating_sub(dl.dli_fbase as usize);
        w.push_str(" (base=");
        w.push_hex(dl.dli_fbase as usize, 1);
        w.push_str(" slide=");
        w.push_signed_hex(slide);
        w.push_str(" +");
        w.push_hex(img_off, 1);
        w.push_str(")  ");
        if !dl.dli_sname.is_null() {
            w.push_cstr_lossy(dl.dli_sname, 256);
            let sym_off = addr.saturating_sub(dl.dli_saddr as usize);
            w.push_str(" + ");
            w.push_hex(sym_off, 1);
        } else {
            w.push_str("<unknown>");
        }
    } else {
        w.push_str("  <host/unknown>");
    }
    w.push_str("\n");
    w.flush();
}

fn write_backtrace(w: &mut CrashWriter, initial_rip: usize, mut rbp: usize) {
    w.push_str("Backtrace:\n");
    w.flush();
    if initial_rip != 0 {
        write_frame(w, 0, initial_rip);
    }
    let mut pipe_fds = [-1 as c_int; 2];
    if unsafe { pipe2(pipe_fds.as_mut_ptr(), O_CLOEXEC) } != 0 {
        return;
    }
    for depth in 1..MAX_BACKTRACE_FRAMES {
        let Some([next_rbp, ret_rip]) = safe_read_frame_pair(pipe_fds, rbp) else {
            break;
        };
        if ret_rip == 0 {
            break;
        }
        write_frame(w, depth, ret_rip);
        if next_rbp <= rbp {
            break;
        }
        rbp = next_rbp;
    }
    if pipe_fds[0] >= 0 {
        unsafe { close(pipe_fds[0]) };
    }
    if pipe_fds[1] >= 0 {
        unsafe { close(pipe_fds[1]) };
    }
}

fn write_diag_ring(w: &mut CrashWriter) {
    w.push_str("RecentDiagnostics:\n");
    let mut acquired = false;
    for _ in 0..16 {
        if DIAG_RING
            .lock
            .compare_exchange_weak(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_ok()
        {
            acquired = true;
            break;
        }
        core::hint::spin_loop();
    }
    if !acquired {
        w.push_str("  (diagnostic ring busy)\n");
        return;
    }

    let total = DIAG_RING.seq.load(Ordering::Acquire);
    let count = total.min(DIAG_SLOTS);
    let start = total.saturating_sub(count);
    for seq in start..total {
        let slot = seq % DIAG_SLOTS;
        let mut local_entry = [0u8; DIAG_ENTRY_LEN];
        let len = unsafe {
            let l = (*(*DIAG_RING.lens.get()).as_ptr().add(slot)).min(DIAG_ENTRY_LEN);
            if l > 0 {
                let slot_ptr = (*DIAG_RING.entries.get()).as_ptr().add(slot) as *const u8;
                core::ptr::copy_nonoverlapping(slot_ptr, local_entry.as_mut_ptr(), l);
            }
            l
        };
        if len > 0 {
            w.push_str("  ");
            w.push_bytes(&local_entry[..len]);
            w.push_str("\n");
        }
    }
    if count == 0 {
        w.push_str("  (none)\n");
    }

    DIAG_RING.lock.store(false, Ordering::Release);
}

#[inline(never)]
fn write_static_field<const N: usize>(w: &mut CrashWriter, label: &str, st: &StaticText<N>) {
    let mut tmp = [0u8; 512];
    let n = st.copy_to(&mut tmp);
    if n > 0 {
        w.push_str(label);
        w.push_bytes(&tmp[..n]);
        w.push_str("\n");
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_crash_report(
    kind: &str,
    sig: Option<(i32, i32, usize)>,
    regs: &CrashRegs,
    pid: i32,
    tid: i64,
    always_stderr_full: bool,
) {
    let mut path_buf = [0u8; 1024];
    let (file_fd, path_len) = open_crash_file(pid, &mut path_buf);

    let stderr_full = always_stderr_full
        || CRASH_STDOUT_ENABLED.load(Ordering::Acquire)
        || MONITOR_ENABLED.load(Ordering::Acquire);

    let mut w = CrashWriter::new(file_fd, stderr_full);

    w.push_str("--- BEGIN MACRUN CRASH REPORT ---\n");
    w.push_str("Kind: ");
    w.push_str(kind);
    w.push_str("\nPID: ");
    w.push_i64(pid as i64);
    w.push_str("\nTID: ");
    w.push_i64(tid);
    w.push_str("\n");

    if let Some((signum, si_code, fault_addr)) = sig {
        w.push_str("Signal: ");
        w.push_str(signal_name(signum));
        w.push_str(" (");
        w.push_i64(signum as i64);
        w.push_str(") si_code=");
        w.push_i64(si_code as i64);
        w.push_str("\nFaultAddress: ");
        w.push_hex(fault_addr, 1);
        w.push_str("\n");
    }

    write_static_field(&mut w, "Executable: ", &EXE_PATH);
    write_static_field(&mut w, "Prefix: ", &PREFIX_INFO);
    write_static_field(&mut w, "Args: ", &ARGS_TEXT);
    write_static_field(&mut w, "Reason: ", &ABORT_REASON);

    w.push_str("Registers:\n");
    w.push_str("  rip=");
    w.push_hex(regs.rip, 16);
    w.push_str(" rsp=");
    w.push_hex(regs.rsp, 16);
    w.push_str(" rbp=");
    w.push_hex(regs.rbp, 16);
    w.push_str(" eflags=");
    w.push_hex(regs.eflags, 1);
    w.push_str("\n  rax=");
    w.push_hex(regs.rax, 16);
    w.push_str(" rbx=");
    w.push_hex(regs.rbx, 16);
    w.push_str(" rcx=");
    w.push_hex(regs.rcx, 16);
    w.push_str(" rdx=");
    w.push_hex(regs.rdx, 16);
    w.push_str("\n  rsi=");
    w.push_hex(regs.rsi, 16);
    w.push_str(" rdi=");
    w.push_hex(regs.rdi, 16);
    w.push_str(" r8 =");
    w.push_hex(regs.r8, 16);
    w.push_str(" r9 =");
    w.push_hex(regs.r9, 16);
    w.push_str("\n  r10=");
    w.push_hex(regs.r10, 16);
    w.push_str(" r11=");
    w.push_hex(regs.r11, 16);
    w.push_str(" r12=");
    w.push_hex(regs.r12, 16);
    w.push_str(" r13=");
    w.push_hex(regs.r13, 16);
    w.push_str("\n  r14=");
    w.push_hex(regs.r14, 16);
    w.push_str(" r15=");
    w.push_hex(regs.r15, 16);
    w.push_str("\n");

    // Flush header and registers immediately so a later bad stack frame cannot lose them.
    w.flush();

    write_backtrace(&mut w, regs.rip, regs.rbp);
    write_diag_ring(&mut w);

    w.push_str("--- END MACRUN CRASH REPORT ---\n");
    w.flush();

    if file_fd >= 0 {
        unsafe { close(file_fd) };
    }

    if !stderr_full {
        w.file_fd = STDERR_FILENO;
        w.stderr_full = false;
        w.pos = 0;
        w.push_str("\n[macrun-crash] ");
        if let Some((signum, _si_code, fault_addr)) = sig {
            w.push_str(signal_name(signum));
            w.push_str("(");
            w.push_i64(signum as i64);
            w.push_str(") fault_addr=");
            w.push_hex(fault_addr, 1);
            w.push_str(" rip=");
            w.push_hex(regs.rip, 1);
        } else {
            w.push_str(kind);
            w.push_str(" rip=");
            w.push_hex(regs.rip, 1);
        }
        if path_len > 0 {
            w.push_str(" (report: ");
            w.push_bytes(&path_buf[..path_len]);
            w.push_str(")");
        }
        w.push_str("\n");
        w.flush();
    }
}

fn acquire_crash_slot(exit_code_on_recursion: i32) -> (i32, i64) {
    let tid = current_tid();
    let pid = {
        let stored = PROCESS_PID.load(Ordering::Acquire);
        let actual = unsafe { getpid() };
        if actual > 0 {
            actual
        } else if stored > 0 {
            stored
        } else {
            0
        }
    };

    match CRASHING_TID.compare_exchange(0, tid, Ordering::SeqCst, Ordering::SeqCst) {
        Ok(_) => (pid, tid),
        Err(owner) => {
            if owner == tid {
                unsafe { _exit(exit_code_on_recursion) };
            }
            for _ in 0..40 {
                if CRASH_REPORT_DONE.load(Ordering::Acquire) != 0 {
                    break;
                }
                let ts = Timespec {
                    tv_sec: 0,
                    tv_nsec: 50_000_000,
                };
                unsafe { nanosleep(&ts, core::ptr::null_mut()) };
            }
            unsafe { _exit(exit_code_on_recursion) };
        }
    }
}

/// Async-signal-safe crash handler entry point for fatal signals (`SIGSEGV`, `SIGABRT`, etc.).
pub fn record_signal_crash(sig: i32, si_code: i32, fault_addr: usize, regs: &CrashRegs) {
    let (pid, tid) = acquire_crash_slot(128 + sig);
    emit_crash_report(
        "SIGNAL",
        Some((sig, si_code, fault_addr)),
        regs,
        pid,
        tid,
        false,
    );
    CRASH_REPORT_DONE.store(1, Ordering::Release);
}

/// Fatal handler for calling an unresolved/unimplemented macOS symbol stub.
pub fn record_unresolved_symbol_crash(
    symbol: *const c_char,
    caller_rip: usize,
    caller_rsp: usize,
    caller_rbp: usize,
) -> ! {
    let sym_str = if symbol.is_null() {
        "<null>"
    } else {
        unsafe { CStr::from_ptr(symbol) }
            .to_str()
            .unwrap_or("<non-utf8>")
    };

    let mut reason_buf = [0u8; 512];
    let prefix = b"called unimplemented macOS symbol '";
    let suffix = b"'";
    let mut pos = 0usize;
    let p_len = prefix.len().min(reason_buf.len());
    reason_buf[..p_len].copy_from_slice(&prefix[..p_len]);
    pos += p_len;
    let sym_bytes = sym_str.as_bytes();
    let s_len = sym_bytes
        .len()
        .min(reason_buf.len().saturating_sub(pos + suffix.len()));
    reason_buf[pos..pos + s_len].copy_from_slice(&sym_bytes[..s_len]);
    pos += s_len;
    let sf_len = suffix.len().min(reason_buf.len().saturating_sub(pos));
    reason_buf[pos..pos + sf_len].copy_from_slice(&suffix[..sf_len]);
    pos += sf_len;

    if let Ok(reason) = core::str::from_utf8(&reason_buf[..pos]) {
        set_abort_reason(reason);
    }

    let (pid, tid) = acquire_crash_slot(127);
    write_all_raw(STDERR_FILENO, b"[macrun] fatal: ");
    write_all_raw(STDERR_FILENO, &reason_buf[..pos]);
    write_all_raw(STDERR_FILENO, b"\n");

    let regs = CrashRegs {
        rip: caller_rip,
        rsp: caller_rsp,
        rbp: caller_rbp,
        ..CrashRegs::default()
    };
    emit_crash_report("UNRESOLVED_SYMBOL", None, &regs, pid, tid, true);
    CRASH_REPORT_DONE.store(1, Ordering::Release);
    unsafe { _exit(127) };
}
