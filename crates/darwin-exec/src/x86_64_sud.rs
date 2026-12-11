//! Native x86_64 Mach-O execution backend using Linux Syscall User Dispatch (SUD).
//!
//! How it works (zero kernel module, zero ptrace overhead):
//! 1. At startup we locate host `libc.so.6`'s executable (`r-xp`) mapping via `/proc/self/maps`
//!    and pass that range as the SUD `always_allowed_region` (the same technique Wine uses).
//!    This ensures ALL host `libc` syscalls — including `clone3`/`pthread_create`, `futex`,
//!    `__restore_rt` (`rt_sigreturn`), `printf`, `malloc`, and `libc++.so.1` internals — execute
//!    at native speed without trapping into `SIGSYS`.
//! 2. We install a `SIGSYS` handler via glibc `sigaction` (whose `sa_restorer` lives in `libc.so.6`).
//! 3. Any `syscall` instruction inside mapped Mach-O guest code is outside `libc.so.6`, triggers
//!    `SIGSYS`, is decoded as a Darwin BSD/Mach/MDEP call via `darwin_sys::dispatch_darwin_syscall`,
//!    and returns with Darwin's Carry Flag (`CF`) convention.

use core::arch::{asm, naked_asm};
use std::ffi::{CString, c_char, c_int, c_void};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};

use darwin_abi::syscalls::DarwinSyscall;
use darwin_dyld::ExecRange;
use darwin_macho::CPU_TYPE_X86_64;
use darwin_sys::linux::{raw_syscall4, raw_syscall6};
use darwin_sys::{SyscallResult, dispatch_darwin_syscall};

use crate::{ExecutionBackend, LaunchPlan};

// Linux x86_64 constants verified against host kernel headers
const NR_RT_SIGACTION: u64 = 13;
const NR_PRCTL: u64 = 157;

const SIGILL: u64 = 4;
const SIGTRAP: u64 = 5;
const SIGBUS: u64 = 7;
const SIGSEGV: u64 = 11;
const SIGSYS: u64 = 31;
const SYS_USER_DISPATCH: i32 = 2;
const SA_SIGINFO: u64 = 0x4;
const SA_RESTORER: u64 = 0x0400_0000;
const SA_NODEFER: u64 = 0x4000_0000;

const PR_SET_SYSCALL_USER_DISPATCH: u64 = 59;
const PR_SYS_DISPATCH_OFF: u64 = 0;
const PR_SYS_DISPATCH_ON: u64 = 1;
const SYSCALL_DISPATCH_FILTER_ALLOW: u8 = 0;
const SYSCALL_DISPATCH_FILTER_BLOCK: u8 = 1;

// ucontext_t -> uc_mcontext.gregs offsets on Linux x86_64
const UCONTEXT_GREGS_OFFSET: usize = 40;
const REG_R8: usize = 0;
const REG_R9: usize = 1;
const REG_R10: usize = 2;
const REG_RDI: usize = 8;
const REG_RSI: usize = 9;
const REG_RBP: usize = 10;
const REG_RDX: usize = 12;
const REG_RAX: usize = 13;
const REG_RIP: usize = 16;
const REG_EFL: usize = 17;

#[repr(C)]
struct KernelSigaction {
    sa_handler: usize,
    sa_flags: u64,
    sa_restorer: usize,
    sa_mask: u64,
}

#[repr(C)]
struct GlibcSigaction {
    sa_handler: usize,
    sa_mask: [u64; 16],
    sa_flags: c_int,
    sa_restorer: usize,
}

#[link(name = "c")]
unsafe extern "C" {
    #[link_name = "sigaction"]
    fn glibc_sigaction(
        signum: c_int,
        act: *const GlibcSigaction,
        oldact: *mut GlibcSigaction,
    ) -> c_int;
}

// Fixed lock-free table of mapped Mach-O executable ranges (async-signal-safe readers!).
const MAX_GUEST_RANGES: usize = 1024;
static GUEST_RANGE_COUNT: AtomicUsize = AtomicUsize::new(0);
static GUEST_RANGE_WRITE_LOCK: Mutex<()> = Mutex::new(());
static mut GUEST_RANGES: [(usize, usize); MAX_GUEST_RANGES] = [(0, 0); MAX_GUEST_RANGES];

// SUD selector byte (0 = ALLOW, 1 = BLOCK).
static SUD_SELECTOR: AtomicU8 = AtomicU8::new(SYSCALL_DISPATCH_FILTER_ALLOW);

/// Fallback `rt_sigreturn` trampoline used only if `libc.so.6` mapping cannot be read.
#[unsafe(naked)]
unsafe extern "C" fn sud_rt_sigreturn() {
    naked_asm!("mov eax, 15", "syscall", "ud2",);
}

/// Find the host `libc.so.6` executable (`r-xp`) mapping from `/proc/self/maps`.
fn find_libc_exec_range() -> Option<(u64, u64)> {
    let maps = std::fs::read_to_string("/proc/self/maps").ok()?;
    for line in maps.lines() {
        let mut parts = line.split_whitespace();
        let range = parts.next()?;
        let perms = parts.next()?;
        if !perms.contains('x') {
            continue;
        }
        let path = parts.nth(3).unwrap_or("");
        if path.contains("libc.so") || path.contains("libc-") {
            let (start_s, end_s) = range.split_once('-')?;
            let start = u64::from_str_radix(start_s, 16).ok()?;
            let end = u64::from_str_radix(end_s, 16).ok()?;
            if end > start {
                return Some((start, end - start));
            }
        }
    }
    None
}

#[inline]
fn register_guest_ranges(ranges: &[ExecRange]) {
    let _lock = GUEST_RANGE_WRITE_LOCK.lock().unwrap();
    let count = ranges.len().min(MAX_GUEST_RANGES);
    unsafe {
        for (i, r) in ranges.iter().take(count).enumerate() {
            GUEST_RANGES[i] = (r.start, r.end);
        }
    }
    GUEST_RANGE_COUNT.store(count, Ordering::Release);
}

/// Append newly `dlopen`'d Mach-O executable segments to the lock-free SUD range table.
pub fn append_guest_ranges(ranges: &[ExecRange]) {
    let _lock = GUEST_RANGE_WRITE_LOCK.lock().unwrap();
    let mut count = GUEST_RANGE_COUNT.load(Ordering::Acquire);
    unsafe {
        for r in ranges {
            if count >= MAX_GUEST_RANGES {
                break;
            }
            GUEST_RANGES[count] = (r.start, r.end);
            count += 1;
        }
    }
    GUEST_RANGE_COUNT.store(count, Ordering::Release);
}

#[inline]
fn is_guest_address(addr: usize) -> bool {
    let count = GUEST_RANGE_COUNT.load(Ordering::Acquire);
    unsafe {
        for i in 0..count {
            let (start, end) = GUEST_RANGES[i];
            if addr >= start && addr < end {
                return true;
            }
        }
    }
    false
}

unsafe extern "C" fn sigsegv_diagnostic_handler(
    sig: c_int,
    info: *const u8,
    ucontext: *mut u8,
) {
    SUD_SELECTOR.store(SYSCALL_DISPATCH_FILTER_ALLOW, Ordering::SeqCst);
    let sig_name = match sig as u64 {
        SIGILL => "SIGILL",
        SIGTRAP => "SIGTRAP",
        SIGBUS => "SIGBUS",
        SIGSEGV => "SIGSEGV",
        _ => "SIG",
    };
    let fault_addr = if !info.is_null() {
        unsafe { *(info.add(16) as *const usize) }
    } else {
        0
    };
    if !ucontext.is_null() {
        let gregs = unsafe { ucontext.add(UCONTEXT_GREGS_OFFSET) as *const usize };
        let rip = unsafe { *gregs.add(REG_RIP) };
        let mut rbp = unsafe { *gregs.add(REG_RBP) };
        let rdi = unsafe { *gregs.add(REG_RDI) };
        let rsi = unsafe { *gregs.add(REG_RSI) };
        let rax = unsafe { *gregs.add(REG_RAX) };
        eprintln!(
            "\n[macrun-crash] {sig_name}({sig}) at fault_addr=0x{fault_addr:x} rip=0x{rip:x} rax=0x{rax:x} rdi=0x{rdi:x} rsi=0x{rsi:x}"
        );
        print_macho_frame(0, rip);
        for depth in 1..=12 {
            if rbp == 0 || (rbp & 0x7) != 0 || rbp < 0x10000 {
                break;
            }
            let next_rbp = unsafe { *(rbp as *const usize) };
            let ret_rip = unsafe { *((rbp + 8) as *const usize) };
            if ret_rip == 0 {
                break;
            }
            print_macho_frame(depth, ret_rip);
            if next_rbp <= rbp {
                break;
            }
            rbp = next_rbp;
        }
    }
    unsafe { darwin_sys::linux::raw_syscall1(darwin_sys::linux::NR_EXIT_GROUP, 128 + sig as u64) };
}

fn print_macho_frame(depth: usize, addr: usize) {
    let mut dl = darwin_dyld::DarwinDlInfo {
        dli_fname: core::ptr::null(),
        dli_fbase: core::ptr::null_mut(),
        dli_sname: core::ptr::null(),
        dli_saddr: core::ptr::null_mut(),
    };
    if darwin_dyld::rt_dladdr(addr, &mut dl) != 0 {
        let fname = if !dl.dli_fname.is_null() {
            unsafe { core::ffi::CStr::from_ptr(dl.dli_fname) }
                .to_str()
                .unwrap_or("?")
                .rsplit('/')
                .next()
                .unwrap_or("?")
        } else {
            "?"
        };
        let sname = if !dl.dli_sname.is_null() {
            unsafe { core::ffi::CStr::from_ptr(dl.dli_sname) }
                .to_str()
                .unwrap_or("?")
        } else {
            "<unknown>"
        };
        let off = addr.saturating_sub(dl.dli_saddr as usize);
        let img_off = addr.saturating_sub(dl.dli_fbase as usize);
        eprintln!(
            "  #{depth} 0x{addr:012x}  {fname} (+0x{img_off:x})  {sname} + 0x{off:x}"
        );
    } else {
        eprintln!("  #{depth} 0x{addr:012x}  <host/unknown>");
    }
}

unsafe extern "C" fn sigsys_handler(_sig: c_int, info: *const u8, ucontext: *mut u8) {
    SUD_SELECTOR.store(SYSCALL_DISPATCH_FILTER_ALLOW, Ordering::SeqCst);

    if info.is_null() || ucontext.is_null() {
        SUD_SELECTOR.store(SYSCALL_DISPATCH_FILTER_BLOCK, Ordering::SeqCst);
        return;
    }

    let si_code = unsafe { *(info.add(8) as *const i32) };
    if si_code != SYS_USER_DISPATCH {
        SUD_SELECTOR.store(SYSCALL_DISPATCH_FILTER_BLOCK, Ordering::SeqCst);
        return;
    }

    let gregs = unsafe { ucontext.add(UCONTEXT_GREGS_OFFSET) as *mut i64 };
    let rip = unsafe { *gregs.add(REG_RIP) } as usize;
    let rax = unsafe { *gregs.add(REG_RAX) } as u64;
    let rdi = unsafe { *gregs.add(REG_RDI) } as u64;
    let rsi = unsafe { *gregs.add(REG_RSI) } as u64;
    let rdx = unsafe { *gregs.add(REG_RDX) } as u64;
    let r10 = unsafe { *gregs.add(REG_R10) } as u64;
    let r8 = unsafe { *gregs.add(REG_R8) } as u64;
    let r9 = unsafe { *gregs.add(REG_R9) } as u64;

    if is_guest_address(rip.wrapping_sub(2)) {
        let call = DarwinSyscall::from_x86_64(rax);
        let result = dispatch_darwin_syscall(call, [rdi, rsi, rdx, r10, r8, r9]);
        unsafe {
            match result {
                SyscallResult::BsdOk { rax: rv, rdx: rv2 } => {
                    *gregs.add(REG_RAX) = rv as i64;
                    if let Some(d) = rv2 {
                        *gregs.add(REG_RDX) = d as i64;
                    }
                    *gregs.add(REG_EFL) &= !1;
                }
                SyscallResult::BsdErr(darwin_errno) => {
                    *gregs.add(REG_RAX) = darwin_errno as i64;
                    *gregs.add(REG_EFL) |= 1;
                }
                SyscallResult::Raw(rv) => {
                    *gregs.add(REG_RAX) = rv;
                }
            }
        }
    } else {
        // Non-libc host syscall (e.g. direct raw_syscall inside darwin-libs)
        let ret = unsafe { raw_syscall6(rax, rdi, rsi, rdx, r10, r8, r9) };
        unsafe {
            *gregs.add(REG_RAX) = ret;
        }
    }

    SUD_SELECTOR.store(SYSCALL_DISPATCH_FILTER_BLOCK, Ordering::SeqCst);
}

/// Probe whether the running Linux kernel supports `PR_SET_SYSCALL_USER_DISPATCH`.
pub fn check_sud_support() -> Result<(), String> {
    let mut dummy_sel: u8 = SYSCALL_DISPATCH_FILTER_ALLOW;
    let (region_start, region_len) =
        find_libc_exec_range().unwrap_or((sud_rt_sigreturn as *const () as u64, 16));
    let ret = unsafe {
        raw_syscall6(
            NR_PRCTL,
            PR_SET_SYSCALL_USER_DISPATCH,
            PR_SYS_DISPATCH_ON,
            region_start,
            region_len,
            &mut dummy_sel as *mut u8 as u64,
            0,
        )
    };
    if ret != 0 {
        return Err(format!(
            "PR_SET_SYSCALL_USER_DISPATCH failed with kernel return {ret} (requires Linux 5.11+)"
        ));
    }
    let _ = unsafe {
        raw_syscall6(
            NR_PRCTL,
            PR_SET_SYSCALL_USER_DISPATCH,
            PR_SYS_DISPATCH_OFF,
            0,
            0,
            0,
            0,
        )
    };
    Ok(())
}

struct SudGuard;

impl SudGuard {
    fn activate(ranges: &[ExecRange]) -> Result<Self, String> {
        register_guest_ranges(ranges);
        SUD_SELECTOR.store(SYSCALL_DISPATCH_FILTER_ALLOW, Ordering::SeqCst);

        let (region_start, region_len) = if let Some((start, len)) = find_libc_exec_range() {
            // Use glibc's sigaction so sa_restorer (__restore_rt) resides inside libc.so.6!
            let sa = GlibcSigaction {
                sa_handler: sigsys_handler as *const () as usize,
                sa_mask: [0; 16],
                sa_flags: (SA_SIGINFO | SA_NODEFER) as c_int,
                sa_restorer: 0,
            };
            let rc = unsafe { glibc_sigaction(SIGSYS as c_int, &sa, core::ptr::null_mut()) };
            if rc != 0 {
                return Err(format!("sigaction(SIGSYS) failed: {rc}"));
            }
            let sa_segv = GlibcSigaction {
                sa_handler: sigsegv_diagnostic_handler as *const () as usize,
                sa_mask: [0; 16],
                sa_flags: SA_SIGINFO as c_int,
                sa_restorer: 0,
            };
            let _ = unsafe { glibc_sigaction(SIGSEGV as c_int, &sa_segv, core::ptr::null_mut()) };
            let _ = unsafe { glibc_sigaction(SIGTRAP as c_int, &sa_segv, core::ptr::null_mut()) };
            let _ = unsafe { glibc_sigaction(SIGILL as c_int, &sa_segv, core::ptr::null_mut()) };
            let _ = unsafe { glibc_sigaction(SIGBUS as c_int, &sa_segv, core::ptr::null_mut()) };
            (start, len)
        } else {
            let sa = KernelSigaction {
                sa_handler: sigsys_handler as *const () as usize,
                sa_flags: SA_SIGINFO | SA_RESTORER | SA_NODEFER,
                sa_restorer: sud_rt_sigreturn as *const () as usize,
                sa_mask: 0,
            };
            let ret = unsafe {
                raw_syscall4(
                    NR_RT_SIGACTION,
                    SIGSYS,
                    &sa as *const KernelSigaction as u64,
                    0,
                    8,
                )
            };
            if ret != 0 {
                return Err(format!("rt_sigaction(SIGSYS) failed: {ret}"));
            }
            (sud_rt_sigreturn as *const () as u64, 16)
        };

        let ret = unsafe {
            raw_syscall6(
                NR_PRCTL,
                PR_SET_SYSCALL_USER_DISPATCH,
                PR_SYS_DISPATCH_ON,
                region_start,
                region_len,
                (&SUD_SELECTOR as *const AtomicU8) as u64,
                0,
            )
        };
        if ret != 0 {
            return Err(format!(
                "prctl(PR_SET_SYSCALL_USER_DISPATCH) failed: {ret}"
            ));
        }

        Ok(SudGuard)
    }

    fn arm(&self) {
        SUD_SELECTOR.store(SYSCALL_DISPATCH_FILTER_BLOCK, Ordering::SeqCst);
    }

    fn disarm(&self) {
        SUD_SELECTOR.store(SYSCALL_DISPATCH_FILTER_ALLOW, Ordering::SeqCst);
    }
}

impl Drop for SudGuard {
    fn drop(&mut self) {
        SUD_SELECTOR.store(SYSCALL_DISPATCH_FILTER_ALLOW, Ordering::SeqCst);
        unsafe {
            let _ = raw_syscall6(
                NR_PRCTL,
                PR_SET_SYSCALL_USER_DISPATCH,
                PR_SYS_DISPATCH_OFF,
                0,
                0,
                0,
                0,
            );
        }
    }
}

/// Map and populate the XNU x86_64 `COMM_PAGE` at `0x00007fffffe00000` so macOS binaries
/// that read CPU capabilities, core count, cache line size, or memory size directly from
/// the comm page work cleanly under full Linux ASLR.
fn setup_darwin_comm_page() {
    const COMM_PAGE_BASE: u64 = 0x0000_7fff_ffe0_0000;
    const PAGE_LEN: u64 = 4096;
    const PROT_READ: u64 = 0x1;
    const PROT_WRITE: u64 = 0x2;
    const MAP_PRIVATE: u64 = 0x02;
    const MAP_ANONYMOUS: u64 = 0x20;
    const MAP_FIXED_NOREPLACE: u64 = 0x100000;

    let mapped = unsafe {
        raw_syscall6(
            darwin_sys::linux::NR_MMAP,
            COMM_PAGE_BASE,
            PAGE_LEN,
            PROT_READ | PROT_WRITE,
            MAP_PRIVATE | MAP_ANONYMOUS | MAP_FIXED_NOREPLACE,
            (-1i64) as u64,
            0,
        )
    };
    if mapped != COMM_PAGE_BASE as i64 {
        return;
    }

    let base = COMM_PAGE_BASE as *mut u8;
    let ncpus = std::thread::available_parallelism()
        .map(|n| n.get().min(255) as u8)
        .unwrap_or(4);
    let memsize: u64 = 16u64 * 1024 * 1024 * 1024;
    // Standard x86_64 baseline capabilities (MMX, SSE, SSE2, SSE3, SSSE3, SSE4.1, SSE4.2, 64-bit, POPCNT, AES, AVX)
    let caps64: u64 = 0x0000_0000_0000_7fff | ((ncpus as u64) << 16);

    unsafe {
        // Signature at +0x0000: "commpage 64-bit"
        let sig = b"commpage 64-bit\0";
        core::ptr::copy_nonoverlapping(sig.as_ptr(), base, sig.len());
        // +0x0010: _COMM_PAGE_CPU_CAPABILITIES64 (u64)
        core::ptr::write_unaligned(base.add(0x10) as *mut u64, caps64);
        // +0x001e: _COMM_PAGE_VERSION (u16)
        core::ptr::write_unaligned(base.add(0x1e) as *mut u16, 14);
        // +0x0020: _COMM_PAGE_CPU_CAPABILITIES (u32)
        core::ptr::write_unaligned(base.add(0x20) as *mut u32, caps64 as u32);
        // +0x0022: _COMM_PAGE_NCPUS (u8)
        *base.add(0x22) = ncpus;
        // +0x0026: _COMM_PAGE_CACHE_LINESIZE (u16)
        core::ptr::write_unaligned(base.add(0x26) as *mut u16, 64);
        // +0x0034: ACTIVE_CPUS, +0x35: PHYSICAL_CPUS, +0x36: LOGICAL_CPUS
        *base.add(0x34) = ncpus;
        *base.add(0x35) = ncpus;
        *base.add(0x36) = ncpus;
        // +0x0038: _COMM_PAGE_MEMORY_SIZE (u64)
        core::ptr::write_unaligned(base.add(0x38) as *mut u64, memsize);

        // Lock comm page read-only like XNU
        let _ = raw_syscall6(
            darwin_sys::linux::NR_MPROTECT,
            COMM_PAGE_BASE,
            PAGE_LEN,
            PROT_READ,
            0,
            0,
            0,
        );
    }
}

pub struct X86_64NativeBackend;

impl ExecutionBackend for X86_64NativeBackend {
    fn cpu_type(&self) -> u32 {
        CPU_TYPE_X86_64
    }

    fn name(&self) -> &'static str {
        "x86_64-native (Linux Syscall User Dispatch)"
    }

    fn run(&self, plan: &LaunchPlan, args: &[String], env: &[String]) -> Result<i32, String> {
        let entry = plan
            .entry_addr
            .ok_or_else(|| "Mach-O image has no LC_MAIN or LC_UNIXTHREAD entry point".to_string())?;

        let c_args: Vec<CString> = args
            .iter()
            .map(|a| CString::new(a.as_str()).unwrap_or_else(|_| CString::new("").unwrap()))
            .collect();
        let mut argv_ptrs: Vec<*const c_char> = c_args.iter().map(|s| s.as_ptr()).collect();
        argv_ptrs.push(core::ptr::null());

        let c_env: Vec<CString> = env
            .iter()
            .map(|e| CString::new(e.as_str()).unwrap_or_else(|_| CString::new("").unwrap()))
            .collect();
        let mut envp_ptrs: Vec<*const c_char> = c_env.iter().map(|s| s.as_ptr()).collect();
        envp_ptrs.push(core::ptr::null());

        let exe_str = format!("executable_path={}", plan.main_path.display());
        let c_apple = vec![CString::new(exe_str).unwrap()];
        let mut apple_ptrs: Vec<*const c_char> = c_apple.iter().map(|s| s.as_ptr()).collect();
        apple_ptrs.push(core::ptr::null());

        setup_darwin_comm_page();

        let _ = darwin_libs::init_thread_tsd();

        darwin_libs::set_process_metadata(&plan.main_path.to_string_lossy(), plan.main_base);

        let sud = SudGuard::activate(&plan.exec_ranges)?;

        let argc = c_args.len() as c_int;
        let argv = argv_ptrs.as_ptr();
        let envp = envp_ptrs.as_ptr();
        let apple = apple_ptrs.as_ptr();

        // Run Mach-O module initializers (`__mod_init_func`) with SUD armed.
        let trace_life = std::env::var("MACRUN_TRACE_OBJC").is_ok();
        if !plan.init_funcs.is_empty() {
            if trace_life {
                eprintln!("[macrun-life] running {} module initializers...", plan.init_funcs.len());
            }
            sud.arm();
            for &init_addr in &plan.init_funcs {
                let init_fn: extern "C" fn(
                    c_int,
                    *const *const c_char,
                    *const *const c_char,
                    *const *const c_char,
                    *const c_void,
                ) = unsafe { core::mem::transmute(init_addr) };
                init_fn(argc, argv, envp, apple, core::ptr::null());
            }
            sud.disarm();
        }
        if trace_life {
            eprintln!("[macrun-life] entering main() at 0x{entry:x}");
        }

        if plan.is_unixthread {
            let mut stack_words: Vec<u64> = Vec::new();
            stack_words.push(c_args.len() as u64);
            for &p in &argv_ptrs {
                stack_words.push(p as u64);
            }
            for &p in &envp_ptrs {
                stack_words.push(p as u64);
            }
            for &p in &apple_ptrs {
                stack_words.push(p as u64);
            }

            let mut guest_stack = vec![0u64; 1024 * 64];
            let top = guest_stack.len();
            let start = (top - stack_words.len()) & !1;
            guest_stack[start..start + stack_words.len()].copy_from_slice(&stack_words);
            let new_rsp = unsafe { guest_stack.as_ptr().add(start) } as u64;

            sud.arm();
            unsafe {
                asm!(
                    "mov rsp, {sp}",
                    "xor rbp, rbp",
                    "jmp {entry}",
                    sp = in(reg) new_rsp,
                    entry = in(reg) entry,
                    options(noreturn)
                );
            }
        } else {
            let main_fn: extern "C" fn(
                c_int,
                *const *const c_char,
                *const *const c_char,
                *const *const c_char,
            ) -> c_int = unsafe { core::mem::transmute(entry) };

            sud.arm();
            let exit_code = main_fn(argc, argv, envp, apple);
            sud.disarm();
            if trace_life {
                eprintln!("[macrun-life] main() returned {exit_code}");
            }

            Ok(exit_code)
        }
    }
}
