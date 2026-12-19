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

fn host_cpu_freq_hz() -> u64 {
    if let Ok(khz) = std::fs::read_to_string("/sys/devices/system/cpu/cpu0/cpufreq/cpuinfo_max_freq") {
        if let Ok(v) = khz.trim().parse::<u64>() {
            if v > 0 {
                return v.saturating_mul(1000);
            }
        }
    }
    if let Ok(text) = std::fs::read_to_string("/proc/cpuinfo") {
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("cpu MHz") {
                if let Some(val) = rest.split(':').nth(1).and_then(|s| s.trim().parse::<f64>().ok()) {
                    if val > 0.0 && val.is_finite() {
                        return (val * 1_000_000.0).round() as u64;
                    }
                }
            }
        }
    }
    3_500_000_000
}

fn host_cpu_brand_string() -> Vec<u8> {
    if let Ok(text) = std::fs::read_to_string("/proc/cpuinfo") {
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("model name") {
                if let Some(name) = rest.split(':').nth(1).map(|s| s.trim()).filter(|s| !s.is_empty()) {
                    let mut out = name.as_bytes().to_vec();
                    out.push(0);
                    return out;
                }
            }
        }
    }
    b"AMD64 Processor\0".to_vec()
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
        (CTL_HW, 15 /* HW_CPU_FREQ */) => {
            let freq = host_cpu_freq_hz();
            if !oldlenp.is_null() && unsafe { *oldlenp } == 4 {
                let f32_hz = freq.min(u32::MAX as u64) as u32;
                write_out(oldp, oldlenp, &f32_hz.to_ne_bytes())
            } else {
                write_out(oldp, oldlenp, &freq.to_ne_bytes())
            }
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
        "hw.packages" => write_out(oldp, oldlenp, &1i32.to_ne_bytes()),
        "hw.cpufamily" => write_out(oldp, oldlenp, &0x37fc219fu32.to_ne_bytes()), // CPUFAMILY_INTEL_SKYLAKE
        "hw.cpufrequency" | "hw.cpufrequency_max" | "hw.cpufrequency_min" => {
            let freq = host_cpu_freq_hz();
            write_out(oldp, oldlenp, &freq.to_ne_bytes())
        }
        "hw.busfrequency" => write_out(oldp, oldlenp, &100_000_000u64.to_ne_bytes()),
        "hw.cputype" => write_out(oldp, oldlenp, &0x0100_0007i32.to_ne_bytes()),
        "hw.cpusubtype" => write_out(oldp, oldlenp, &8i32.to_ne_bytes()),
        "machdep.cpu.core_count" | "machdep.cpu.thread_count" => {
            let n = host_ncpu() as i32;
            write_out(oldp, oldlenp, &n.to_ne_bytes())
        }
        "machdep.cpu.brand_string" => {
            let brand = host_cpu_brand_string();
            write_out(oldp, oldlenp, &brand)
        }
        "hw.cacheconfig" => {
            let n = host_ncpu() as u64;
            let cfg: [u64; 4] = [n, 1, 1, n];
            let bytes = unsafe {
                core::slice::from_raw_parts(cfg.as_ptr() as *const u8, core::mem::size_of_val(&cfg))
            };
            write_out(oldp, oldlenp, bytes)
        }
        "hw.cachesize" => {
            let sizes: [u64; 4] = [host_memsize(), 32 * 1024, 256 * 1024, 16 * 1024 * 1024];
            let bytes = unsafe {
                core::slice::from_raw_parts(
                    sizes.as_ptr() as *const u8,
                    core::mem::size_of_val(&sizes),
                )
            };
            write_out(oldp, oldlenp, bytes)
        }
        "hw.cachelinesize" => write_out(oldp, oldlenp, &64u64.to_ne_bytes()),
        "hw.l1icachesize" | "hw.l1dcachesize" => {
            write_out(oldp, oldlenp, &(32u64 * 1024).to_ne_bytes())
        }
        "hw.l2cachesize" => write_out(oldp, oldlenp, &(256u64 * 1024).to_ne_bytes()),
        "hw.l3cachesize" => write_out(oldp, oldlenp, &(16u64 * 1024 * 1024).to_ne_bytes()),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sysctlbyname_cpuinfo_and_cache_keys() {
        let mut pkg = 0i32;
        let mut len = core::mem::size_of_val(&pkg);
        handle_sysctlbyname("hw.packages", (&raw mut pkg) as *mut u8, &raw mut len).unwrap();
        assert_eq!(pkg, 1);

        let mut family = 0u32;
        len = core::mem::size_of_val(&family);
        handle_sysctlbyname("hw.cpufamily", (&raw mut family) as *mut u8, &raw mut len).unwrap();
        assert_eq!(family, 0x37fc219f);

        // Size probe then read for hw.cacheconfig
        let mut probe_len = 0usize;
        handle_sysctlbyname("hw.cacheconfig", core::ptr::null_mut(), &raw mut probe_len).unwrap();
        assert_eq!(probe_len, 32);
        let mut cfg = [0u64; 4];
        handle_sysctlbyname(
            "hw.cacheconfig",
            cfg.as_mut_ptr() as *mut u8,
            &raw mut probe_len,
        )
        .unwrap();
        assert_eq!(cfg[0], host_ncpu() as u64);
        assert_eq!(cfg[1], 1);
        assert_eq!(cfg[2], 1);
        assert_eq!(cfg[3], host_ncpu() as u64);

        let mut l1d = 0u64;
        len = core::mem::size_of_val(&l1d);
        handle_sysctlbyname("hw.l1dcachesize", (&raw mut l1d) as *mut u8, &raw mut len).unwrap();
        assert_eq!(l1d, 32 * 1024);

        let mut freq = 0u64;
        len = core::mem::size_of_val(&freq);
        handle_sysctlbyname("hw.cpufrequency", (&raw mut freq) as *mut u8, &raw mut len).unwrap();
        assert!(freq >= 500_000_000, "unexpected cpu freq: {freq}");

        let mut brand_len = 0usize;
        handle_sysctlbyname("machdep.cpu.brand_string", core::ptr::null_mut(), &raw mut brand_len).unwrap();
        assert!(brand_len > 1);
        let mut brand = vec![0u8; brand_len];
        handle_sysctlbyname("machdep.cpu.brand_string", brand.as_mut_ptr(), &raw mut brand_len).unwrap();
        assert_eq!(brand.last(), Some(&0));

        let mut freq_mib = 0u64;
        let mut mib_len = core::mem::size_of_val(&freq_mib);
        handle_sysctl(&[CTL_HW, 15], (&raw mut freq_mib) as *mut u8, &raw mut mib_len).unwrap();
        assert_eq!(freq_mib, freq);
    }
}
