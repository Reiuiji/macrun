//! macOS `sysctl` and `sysctlbyname` emulation.

use darwin_abi::errno::{DARWIN_EINVAL, DARWIN_ENOENT, DARWIN_ENOMEM};
use darwin_abi::syscalls::sysctl::*;

use crate::os_version::active_os_strings;

const DARWIN_OSTYPE: &[u8] = b"Darwin\0";
const DARWIN_HW_MACHINE: &[u8] = b"x86_64\0";
const DARWIN_HW_MODEL: &[u8] = b"MacPro7,1\0";

fn write_out(oldp: *mut u8, oldlenp: *mut usize, bytes: &[u8]) -> Result<(), i32> {
    if oldlenp.is_null() {
        return Err(DARWIN_EINVAL);
    }
    if oldp.is_null() {
        unsafe { *oldlenp = bytes.len() };
        return Ok(());
    }
    let avail = unsafe { *oldlenp };
    unsafe { *oldlenp = bytes.len() };
    if avail < bytes.len() {
        unsafe {
            core::ptr::copy_nonoverlapping(bytes.as_ptr(), oldp, avail);
        }
        return Err(DARWIN_ENOMEM);
    }
    unsafe {
        core::ptr::copy_nonoverlapping(bytes.as_ptr(), oldp, bytes.len());
    }
    Ok(())
}

fn host_ncpu() -> u32 {
    std::thread::available_parallelism()
        .map(|n| n.get() as u32)
        .unwrap_or(4)
}

fn host_memsize() -> u64 {
    // Default 16 GiB fallback if /proc/meminfo is unavailable
    if let Ok(text) = std::fs::read_to_string("/proc/meminfo") {
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("MemTotal:") {
                if let Some(kb) = rest.split_whitespace().next().and_then(|s| s.parse::<u64>().ok()) {
                    return kb * 1024;
                }
            }
        }
    }
    16u64 * 1024 * 1024 * 1024
}

pub fn handle_sysctl(
    mib: &[i32],
    oldp: *mut u8,
    oldlenp: *mut usize,
) -> Result<(), i32> {
    if mib.len() < 2 {
        return Err(DARWIN_ENOENT);
    }
    let os = active_os_strings();
    match (mib[0], mib[1]) {
        (CTL_KERN, KERN_OSTYPE) => write_out(oldp, oldlenp, DARWIN_OSTYPE),
        (CTL_KERN, KERN_OSRELEASE) => write_out(oldp, oldlenp, os.darwin_release_cbytes()),
        (CTL_KERN, KERN_OSVERSION) => write_out(oldp, oldlenp, os.build_version_cbytes()),
        (CTL_KERN, KERN_VERSION) => write_out(oldp, oldlenp, os.kernel_version_cbytes()),
        (CTL_KERN, KERN_OSREV) => write_out(oldp, oldlenp, &199506i32.to_ne_bytes()),
        (CTL_KERN, KERN_ARGMAX) => write_out(oldp, oldlenp, &(1024i32 * 1024).to_ne_bytes()),
        (CTL_KERN, KERN_HOSTNAME) => write_out(oldp, oldlenp, b"macrun-linux\0"),
        (CTL_HW, HW_MACHINE) => write_out(oldp, oldlenp, DARWIN_HW_MACHINE),
        (CTL_HW, HW_MODEL) => write_out(oldp, oldlenp, DARWIN_HW_MODEL),
        (CTL_HW, HW_NCPU) | (CTL_HW, HW_AVAILCPU) => {
            let n = host_ncpu() as i32;
            write_out(oldp, oldlenp, &n.to_ne_bytes())
        }
        (CTL_HW, HW_BYTEORDER) => write_out(oldp, oldlenp, &1234i32.to_ne_bytes()),
        (CTL_HW, HW_PAGESIZE) => write_out(oldp, oldlenp, &4096i32.to_ne_bytes()),
        (CTL_HW, HW_PHYSMEM) => {
            let mem = host_memsize().min(u32::MAX as u64) as u32;
            write_out(oldp, oldlenp, &mem.to_ne_bytes())
        }
        (CTL_HW, HW_MEMSIZE) => {
            let mem = host_memsize();
            write_out(oldp, oldlenp, &mem.to_ne_bytes())
        }
        _ => Err(DARWIN_ENOENT),
    }
}

pub fn handle_sysctlbyname(
    name: &str,
    oldp: *mut u8,
    oldlenp: *mut usize,
) -> Result<(), i32> {
    let os = active_os_strings();
    match name {
        "kern.ostype" => write_out(oldp, oldlenp, DARWIN_OSTYPE),
        "kern.osrelease" => write_out(oldp, oldlenp, os.darwin_release_cbytes()),
        "kern.osversion" => write_out(oldp, oldlenp, os.build_version_cbytes()),
        "kern.version" => write_out(oldp, oldlenp, os.kernel_version_cbytes()),
        "kern.osproductversion" => write_out(oldp, oldlenp, os.product_version_cbytes()),
        "kern.argmax" => write_out(oldp, oldlenp, &(1024i32 * 1024).to_ne_bytes()),
        "kern.hostname" => write_out(oldp, oldlenp, b"macrun-linux\0"),
        "hw.machine" => write_out(oldp, oldlenp, DARWIN_HW_MACHINE),
        "hw.model" => write_out(oldp, oldlenp, DARWIN_HW_MODEL),
        "hw.ncpu" | "hw.activecpu" | "hw.logicalcpu" | "hw.logicalcpu_max" | "hw.physicalcpu"
        | "hw.physicalcpu_max" => {
            let n = host_ncpu() as i32;
            write_out(oldp, oldlenp, &n.to_ne_bytes())
        }
        "hw.pagesize" | "vm.pagesize" => write_out(oldp, oldlenp, &4096i32.to_ne_bytes()),
        "hw.byteorder" => write_out(oldp, oldlenp, &1234i32.to_ne_bytes()),
        "hw.memsize" => {
            let mem = host_memsize();
            write_out(oldp, oldlenp, &mem.to_ne_bytes())
        }
        "hw.optional.x86_64" | "hw.cpu64bit_capable" => {
            write_out(oldp, oldlenp, &1i32.to_ne_bytes())
        }
        "sysctl.proc_translated" => write_out(oldp, oldlenp, &0i32.to_ne_bytes()),
        _ => Err(DARWIN_ENOENT),
    }
}
