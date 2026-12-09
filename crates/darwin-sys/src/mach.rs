//! Pure-userspace Mach subsystem (ports, timebase, VM traps).

use std::sync::atomic::{AtomicU32, Ordering};

use darwin_abi::flags::{LINUX_MAP_ANONYMOUS, LINUX_MAP_FIXED, LINUX_MAP_PRIVATE};
use darwin_abi::stat::Timespec;
use darwin_abi::syscalls::mach::*;

use crate::linux::*;

pub const MACH_PORT_NULL: u32 = 0;
pub const MACH_TASK_SELF_PORT: u32 = 0x0103;
pub const MACH_HOST_SELF_PORT: u32 = 0x0203;
pub const MACH_THREAD_SELF_PORT: u32 = 0x0303;

static NEXT_PORT: AtomicU32 = AtomicU32::new(0x0403);

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct MachTimebaseInfo {
    pub numer: u32,
    pub denom: u32,
}

pub fn allocate_reply_port() -> u32 {
    NEXT_PORT.fetch_add(0x100, Ordering::Relaxed)
}

pub fn mach_absolute_time_ns() -> u64 {
    let mut ts = Timespec::default();
    let ret = unsafe { raw_syscall2(NR_CLOCK_GETTIME, 1 /* CLOCK_MONOTONIC */, &mut ts as *mut _ as u64) };
    if ret == 0 {
        (ts.tv_sec as u64)
            .saturating_mul(1_000_000_000)
            .saturating_add(ts.tv_nsec as u64)
    } else {
        0
    }
}

pub fn dispatch_mach_trap(trap: u32, args: [u64; 6]) -> i64 {
    match trap {
        TRAP_TASK_SELF => MACH_TASK_SELF_PORT as i64,
        TRAP_HOST_SELF => MACH_HOST_SELF_PORT as i64,
        TRAP_THREAD_SELF => MACH_THREAD_SELF_PORT as i64,
        TRAP_MACH_REPLY_PORT => allocate_reply_port() as i64,
        TRAP_MACH_TIMEBASE_INFO => {
            let ptr = args[0] as *mut MachTimebaseInfo;
            if ptr.is_null() {
                return KERN_INVALID_ARGUMENT as i64;
            }
            unsafe {
                (*ptr).numer = 1;
                (*ptr).denom = 1;
            }
            KERN_SUCCESS as i64
        }
        TRAP_VM_ALLOCATE => {
            // kern_return_t _kernelrpc_mach_vm_allocate_trap(target, addr_ptr, size, flags)
            let addr_ptr = args[1] as *mut u64;
            let size = args[2];
            let vm_flags = args[3];
            if addr_ptr.is_null() || size == 0 {
                return KERN_INVALID_ARGUMENT as i64;
            }
            let req_addr = unsafe { *addr_ptr };
            let mut lflags = LINUX_MAP_PRIVATE | LINUX_MAP_ANONYMOUS;
            // VM_FLAGS_ANYWHERE == 1; if 0, caller requested fixed address
            if (vm_flags & 1) == 0 && req_addr != 0 {
                lflags |= LINUX_MAP_FIXED;
            }
            let mapped = unsafe {
                raw_syscall6(
                    NR_MMAP,
                    if (vm_flags & 1) != 0 { 0 } else { req_addr },
                    size,
                    0x3, // PROT_READ | PROT_WRITE
                    lflags as u64,
                    (-1i64) as u64,
                    0,
                )
            };
            match decode_linux_ret(mapped) {
                Ok(ptr) => {
                    unsafe { *addr_ptr = ptr };
                    KERN_SUCCESS as i64
                }
                Err(_) => KERN_NO_SPACE as i64,
            }
        }
        TRAP_VM_DEALLOCATE => {
            let addr = args[1];
            let size = args[2];
            let ret = unsafe { raw_syscall2(NR_MUNMAP, addr, size) };
            match decode_linux_ret(ret) {
                Ok(_) => KERN_SUCCESS as i64,
                Err(_) => KERN_INVALID_ADDRESS as i64,
            }
        }
        TRAP_VM_PROTECT => {
            let addr = args[1];
            let size = args[2];
            let _set_max = args[3];
            let new_prot = args[4] & 0x7;
            let ret = unsafe { raw_syscall3(NR_MPROTECT, addr, size, new_prot) };
            match decode_linux_ret(ret) {
                Ok(_) => KERN_SUCCESS as i64,
                Err(_) => KERN_PROTECTION_FAILURE as i64,
            }
        }
        TRAP_PID_FOR_TASK => {
            let task = args[0] as u32;
            let pid_out = args[1] as *mut i32;
            if pid_out.is_null() {
                return KERN_INVALID_ARGUMENT as i64;
            }
            if task == MACH_TASK_SELF_PORT {
                let pid = unsafe { raw_syscall0(NR_GETPID) } as i32;
                unsafe { *pid_out = pid };
                KERN_SUCCESS as i64
            } else {
                KERN_FAILURE as i64
            }
        }
        _ => KERN_FAILURE as i64,
    }
}
