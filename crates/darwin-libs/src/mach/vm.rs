use super::*;

// ============================================================================
// Mach VM API (`vm_*`, `mach_vm_*`, `mach_make_memory_entry_64`)
// ============================================================================

pub(super) fn alloc_vm_bytes(size: usize) -> *mut u8 {
    let mapped = unsafe {
        raw_syscall6(
            NR_MMAP,
            0,
            size.max(4096) as u64,
            0x3,
            (LINUX_MAP_PRIVATE | LINUX_MAP_ANONYMOUS) as u64,
            (-1i64) as u64,
            0,
        )
    };
    match decode_linux_ret(mapped) {
        Ok(addr) => addr as *mut u8,
        Err(_) => core::ptr::null_mut(),
    }
}

pub(super) static VM_OP_LOCK: Mutex<()> = Mutex::new(());
pub(super) static VM_MAX_PROTS: Mutex<Vec<(u64, u64, u32)>> = Mutex::new(Vec::new());

#[derive(Clone)]
pub(super) struct VmMemfdRegion {
    pub(super) start: u64,
    pub(super) end: u64,
    pub(super) fd: c_int,
    pub(super) mem_offset: u64,
    pub(super) max_prot: u32,
}

pub(super) static VM_MEMFD_BACKINGS: Mutex<Vec<VmMemfdRegion>> = Mutex::new(Vec::new());

pub(super) fn clear_vm_memfd_backings_locked(
    regions: &mut Vec<VmMemfdRegion>,
    page_start: u64,
    page_end: u64,
    fds_to_close: &mut Vec<c_int>,
) {
    let mut next = Vec::with_capacity(regions.len() + 2);
    for r in regions.drain(..) {
        if r.end <= page_start || r.start >= page_end {
            next.push(r);
        } else if r.start >= page_start && r.end <= page_end {
            fds_to_close.push(r.fd);
        } else if r.start < page_start && r.end > page_end {
            next.push(VmMemfdRegion {
                start: r.start,
                end: page_start,
                fd: r.fd,
                mem_offset: r.mem_offset,
                max_prot: r.max_prot,
            });
            if let Ok(right_fd) = dup_cloexec(r.fd) {
                next.push(VmMemfdRegion {
                    start: page_end,
                    end: r.end,
                    fd: right_fd,
                    mem_offset: r.mem_offset.saturating_add(page_end - r.start),
                    max_prot: r.max_prot,
                });
            }
        } else if r.start < page_start {
            next.push(VmMemfdRegion {
                start: r.start,
                end: page_start,
                fd: r.fd,
                mem_offset: r.mem_offset,
                max_prot: r.max_prot,
            });
        } else {
            next.push(VmMemfdRegion {
                start: page_end,
                end: r.end,
                fd: r.fd,
                mem_offset: r.mem_offset.saturating_add(page_end - r.start),
                max_prot: r.max_prot,
            });
        }
    }
    *regions = next;
}

pub(super) fn clear_vm_memfd_backings_collect(start: u64, size: u64) -> Vec<c_int> {
    if size == 0 {
        return Vec::new();
    }
    let page_start = start & !4095;
    let page_end = start.saturating_add(size).saturating_add(4095) & !4095;
    if page_end <= page_start {
        return Vec::new();
    }
    let mut fds_to_close = Vec::new();
    let mut regions = VM_MEMFD_BACKINGS.lock().unwrap();
    clear_vm_memfd_backings_locked(&mut regions, page_start, page_end, &mut fds_to_close);
    fds_to_close
}

pub(super) fn record_vm_memfd_backing_collect(
    start: u64,
    size: u64,
    fd: c_int,
    mem_offset: u64,
    max_prot: u32,
) -> Vec<c_int> {
    if size == 0 || fd < 0 {
        return Vec::new();
    }
    let page_start = start & !4095;
    let page_end = start.saturating_add(size).saturating_add(4095) & !4095;
    if page_end <= page_start {
        return Vec::new();
    }
    let Ok(dup_fd) = dup_cloexec(fd) else {
        return clear_vm_memfd_backings_collect(start, size);
    };
    let mut fds_to_close = Vec::new();
    let mut regions = VM_MEMFD_BACKINGS.lock().unwrap();
    clear_vm_memfd_backings_locked(&mut regions, page_start, page_end, &mut fds_to_close);
    regions.push(VmMemfdRegion {
        start: page_start,
        end: page_end,
        fd: dup_fd,
        mem_offset,
        max_prot: max_prot & 0x7,
    });
    fds_to_close
}

pub(super) fn clamp_vm_memfd_max_prot(start: u64, size: u64, req_prot: u32) {
    if size == 0 {
        return;
    }
    let page_start = start & !4095;
    let page_end = start.saturating_add(size).saturating_add(4095) & !4095;
    if page_end <= page_start {
        return;
    }
    let clamp = req_prot & 0x7;
    let mut regions = VM_MEMFD_BACKINGS.lock().unwrap();
    let mut next = Vec::with_capacity(regions.len() + 2);
    for mut r in regions.drain(..) {
        if r.end <= page_start || r.start >= page_end {
            next.push(r);
        } else if r.start >= page_start && r.end <= page_end {
            r.max_prot &= clamp;
            next.push(r);
        } else {
            let ov_start = r.start.max(page_start);
            let ov_end = r.end.min(page_end);
            let mut own_original_fd = true;
            if r.start < ov_start {
                next.push(VmMemfdRegion {
                    start: r.start,
                    end: ov_start,
                    fd: r.fd,
                    mem_offset: r.mem_offset,
                    max_prot: r.max_prot,
                });
                own_original_fd = false;
            }
            let mid_fd = if own_original_fd {
                own_original_fd = false;
                Some(r.fd)
            } else {
                dup_cloexec(r.fd).ok()
            };
            if let Some(mfd) = mid_fd {
                next.push(VmMemfdRegion {
                    start: ov_start,
                    end: ov_end,
                    fd: mfd,
                    mem_offset: r.mem_offset.saturating_add(ov_start - r.start),
                    max_prot: r.max_prot & clamp,
                });
            }
            if r.end > ov_end {
                let right_fd = if own_original_fd {
                    Some(r.fd)
                } else {
                    dup_cloexec(r.fd).ok()
                };
                if let Some(rfd) = right_fd {
                    next.push(VmMemfdRegion {
                        start: ov_end,
                        end: r.end,
                        fd: rfd,
                        mem_offset: r.mem_offset.saturating_add(ov_end - r.start),
                        max_prot: r.max_prot,
                    });
                }
            }
        }
    }
    *regions = next;
}

pub(super) fn lookup_and_dup_memfd_backing(
    offset: u64,
    aligned_size: u64,
    req_prot: u32,
) -> Result<Option<(c_int, u32, u64)>, c_int> {
    let _vm_op = VM_OP_LOCK.lock().unwrap();
    let regions = VM_MEMFD_BACKINGS.lock().unwrap();
    let Some(r) = regions.iter().find(|r| r.start <= offset && offset < r.end) else {
        return Ok(None);
    };
    let sub_off = r.mem_offset.saturating_add(offset - r.start);
    if (sub_off & 4095) != 0 || aligned_size > r.end - offset {
        return Ok(None);
    }
    let clamped_prot = req_prot & r.max_prot;
    if clamped_prot == 0 {
        return Err(KERN_PROTECTION_FAILURE);
    }
    match dup_cloexec(r.fd) {
        Ok(dup_fd) => Ok(Some((dup_fd, clamped_prot, sub_off))),
        Err(_) => Err(KERN_NO_SPACE),
    }
}

pub(super) fn clear_vm_max_prot_locked(ranges: &mut Vec<(u64, u64, u32)>, start: u64, end: u64) {
    let mut next = Vec::with_capacity(ranges.len() + 2);
    for &(s, e, p) in ranges.iter() {
        if e <= start || s >= end {
            next.push((s, e, p));
        } else {
            if s < start {
                next.push((s, start, p));
            }
            if e > end {
                next.push((end, e, p));
            }
        }
    }
    *ranges = next;
}

pub(super) fn record_vm_max_prot(start: u64, size: u64, max_prot: u32) {
    if size == 0 {
        return;
    }
    let page_start = start & !4095;
    let page_end = start.saturating_add(size).saturating_add(4095) & !4095;
    let mut ranges = VM_MAX_PROTS.lock().unwrap();
    clear_vm_max_prot_locked(&mut ranges, page_start, page_end);
    ranges.push((page_start, page_end, max_prot & 0x7));
}

pub(super) fn clear_vm_max_prot(start: u64, size: u64) {
    if size == 0 {
        return;
    }
    let page_start = start & !4095;
    let page_end = start.saturating_add(size).saturating_add(4095) & !4095;
    let mut ranges = VM_MAX_PROTS.lock().unwrap();
    clear_vm_max_prot_locked(&mut ranges, page_start, page_end);
}

pub(super) fn lookup_vm_max_prot(addr: u64) -> Option<u32> {
    let ranges = VM_MAX_PROTS.lock().unwrap();
    ranges
        .iter()
        .find(|&&(s, e, _)| s <= addr && addr < e)
        .map(|&(_, _, p)| p)
}

pub extern "C" fn darwin_mach_vm_allocate(
    _target: u32,
    address: *mut u64,
    size: u64,
    flags: i32,
) -> c_int {
    if address.is_null() || size == 0 {
        return KERN_INVALID_ARGUMENT;
    }
    let req_addr = unsafe { *address };
    let mut lflags = LINUX_MAP_PRIVATE | LINUX_MAP_ANONYMOUS;
    if (flags & VM_FLAGS_ANYWHERE) == 0 && req_addr != 0 {
        lflags |= LINUX_MAP_FIXED;
    }
    let (rc, fds_to_close) = {
        let _vm_op = VM_OP_LOCK.lock().unwrap();
        let mapped = unsafe {
            raw_syscall6(
                NR_MMAP,
                if (flags & VM_FLAGS_ANYWHERE) != 0 {
                    0
                } else {
                    req_addr
                },
                size,
                0x3,
                lflags as u64,
                (-1i64) as u64,
                0,
            )
        };
        match decode_linux_ret(mapped) {
            Ok(ptr) => {
                record_vm_max_prot(ptr, size, 0x7);
                let fds = clear_vm_memfd_backings_collect(ptr, size);
                unsafe { *address = ptr };
                (KERN_SUCCESS, fds)
            }
            Err(_) => (KERN_NO_SPACE, Vec::new()),
        }
    };
    for fd in fds_to_close {
        close_fd(fd);
    }
    rc
}

pub extern "C" fn darwin_mach_vm_deallocate(_target: u32, address: u64, size: u64) -> c_int {
    if size == 0 {
        return KERN_SUCCESS;
    }
    let (rc, fds_to_close) = {
        let _vm_op = VM_OP_LOCK.lock().unwrap();
        let ret = unsafe { raw_syscall2(NR_MUNMAP, address, size) };
        match decode_linux_ret(ret) {
            Ok(_) => {
                clear_vm_max_prot(address, size);
                let fds = clear_vm_memfd_backings_collect(address, size);
                (KERN_SUCCESS, fds)
            }
            Err(_) => (KERN_INVALID_ADDRESS, Vec::new()),
        }
    };
    for fd in fds_to_close {
        close_fd(fd);
    }
    rc
}

pub extern "C" fn darwin_mach_vm_protect(
    _target: u32,
    address: u64,
    size: u64,
    set_maximum: c_int,
    new_protection: u32,
) -> c_int {
    let req_prot = new_protection & 0x7;
    let _vm_op = VM_OP_LOCK.lock().unwrap();
    if set_maximum != 0 {
        let base_max = lookup_vm_max_prot(address).unwrap_or(0x7);
        let new_max = base_max & req_prot;
        if let Some((_, _, cur_prot, _, _, _)) = find_maps_region(address) {
            if (cur_prot & !new_max) != 0 {
                let clamped = (cur_prot & new_max) as u64;
                let ret = unsafe { raw_syscall3(NR_MPROTECT, address, size, clamped) };
                if decode_linux_ret(ret).is_err() {
                    return KERN_PROTECTION_FAILURE;
                }
            }
        }
        record_vm_max_prot(address, size, new_max);
        clamp_vm_memfd_max_prot(address, size, req_prot);
        return KERN_SUCCESS;
    }
    if let Some(max_p) = lookup_vm_max_prot(address) {
        if (req_prot & !max_p) != 0 {
            return KERN_PROTECTION_FAILURE;
        }
    }
    let ret = unsafe { raw_syscall3(NR_MPROTECT, address, size, req_prot as u64) };
    match decode_linux_ret(ret) {
        Ok(_) => KERN_SUCCESS,
        Err(_) => KERN_PROTECTION_FAILURE,
    }
}

pub extern "C" fn darwin_mach_make_memory_entry_64(
    _target_task: u32,
    size_io: *mut u64,
    offset: u64,
    permission: u32,
    object_handle_out: *mut u32,
    parent_handle: u32,
) -> c_int {
    if size_io.is_null() || object_handle_out.is_null() {
        return KERN_INVALID_ARGUMENT;
    }
    let req_size = unsafe { *size_io };
    if req_size == 0 {
        return KERN_INVALID_ARGUMENT;
    }
    let aligned_size = (req_size + 4095) & !4095;
    let req_prot = if (permission & 0x7) == 0 {
        0x3
    } else {
        permission & 0x7
    };

    let (fd, entry_max_prot, base_offset) = if parent_handle != MACH_PORT_NULL {
        let (parent_fd, parent_max, parent_base_offset) = {
            let g = mach_global();
            let space = g.space.lock().unwrap();
            match space.ports.get(&parent_handle) {
                Some(e) => match e.kind {
                    PortKind::MemoryEntry {
                        fd,
                        max_prot,
                        base_offset,
                    } => (fd, max_prot, base_offset),
                    _ => return KERN_INVALID_ARGUMENT,
                },
                None => return KERN_INVALID_NAME,
            }
        };
        let dup_ret = unsafe {
            raw_syscall3(NR_FCNTL, parent_fd as u64, LINUX_F_DUPFD_CLOEXEC, 0)
        };
        let fd = match decode_linux_ret(dup_ret) {
            Ok(f) => f as c_int,
            Err(_) => return KERN_NO_SPACE,
        };
        (fd, req_prot & parent_max, parent_base_offset.saturating_add(offset))
    } else {
        let aliased = if (permission & MAP_MEM_NAMED_CREATE) == 0
            && (permission & MAP_MEM_VM_COPY) == 0
            && offset != 0
        {
            match lookup_and_dup_memfd_backing(offset, aligned_size, req_prot) {
                Ok(found) => found,
                Err(rc) => return rc,
            }
        } else {
            None
        };

        if let Some((dup_fd, clamped_prot, sub_off)) = aliased {
            (dup_fd, clamped_prot, sub_off)
        } else {
            let fd_ret =
                unsafe { raw_syscall2(NR_MEMFD_CREATE, c"mach_mem".as_ptr() as u64, MFD_CLOEXEC) };
            let fd = match decode_linux_ret(fd_ret) {
                Ok(f) => f as c_int,
                Err(_) => return KERN_NO_SPACE,
            };
            let trunc_ret = unsafe { raw_syscall2(NR_FTRUNCATE, fd as u64, aligned_size) };
            if decode_linux_ret(trunc_ret).is_err() {
                unsafe { raw_syscall1(NR_CLOSE, fd as u64) };
                return KERN_NO_SPACE;
            }

            // If wrapping an existing virtual memory range (MAP_MEM_NAMED_CREATE not set and offset != 0),
            // copy bytes into the memfd.
            if (permission & MAP_MEM_NAMED_CREATE) == 0 && offset != 0 {
                let mut written = 0usize;
                let total = req_size as usize;
                let src = offset as *const u8;
                while written < total {
                    let chunk = (total - written).min(65536);
                    let w = unsafe {
                        darwin_sys::linux::raw_syscall3(
                            darwin_sys::linux::NR_WRITE,
                            fd as u64,
                            src.add(written) as u64,
                            chunk as u64,
                        )
                    };
                    if w <= 0 {
                        break;
                    }
                    written += w as usize;
                }
            }
            (fd, req_prot, 0)
        }
    };

    let g = mach_global();
    let mut space = g.space.lock().unwrap();
    let port = space.alloc_name();
    let mut entry = MachPortEntry::new(PortKind::MemoryEntry {
        fd,
        max_prot: entry_max_prot,
        base_offset,
    });
    entry.urefs_send = 1;
    space.ports.insert(port, entry);

    unsafe {
        *size_io = aligned_size;
        *object_handle_out = port;
    }
    KERN_SUCCESS
}

pub extern "C" fn darwin_mach_vm_map(
    _target_task: u32,
    address: *mut u64,
    size: u64,
    mask: u64,
    flags: i32,
    object: u32,
    offset: u64,
    copy: c_int,
    cur_protection: u32,
    max_protection: u32,
    _inheritance: u32,
) -> c_int {
    if address.is_null() || size == 0 {
        return KERN_INVALID_ARGUMENT;
    }
    let req_addr = unsafe { *address };
    let anywhere = (flags & VM_FLAGS_ANYWHERE) != 0;
    let fixed = !anywhere && (req_addr != 0 || flags == VM_FLAGS_FIXED);
    let overwrite = (flags & VM_FLAGS_OVERWRITE) != 0;
    let req_cur = cur_protection & 0x7;
    let req_max = max_protection & 0x7;
    let prot = req_cur as u64;

    let (owned_fd, fd, mem_offset, effective_max) = if object == MACH_PORT_NULL {
        if req_max != 0 && (req_cur & !req_max) != 0 {
            return KERN_PROTECTION_FAILURE;
        }
        let eff_max = if req_max == 0 && req_cur != 0 {
            0x7
        } else {
            req_max
        };
        (None, -1i64, 0u64, eff_max)
    } else {
        let g = mach_global();
        let space = g.space.lock().unwrap();
        match space.ports.get(&object) {
            Some(e) => match e.kind {
                PortKind::MemoryEntry {
                    fd,
                    max_prot,
                    base_offset,
                } => {
                    if (req_cur & !max_prot) != 0 {
                        return KERN_INVALID_RIGHT;
                    }
                    let eff_max = if req_max == 0 {
                        if req_cur == 0 { 0 } else { max_prot }
                    } else {
                        max_prot & req_max
                    };
                    if (req_cur & !eff_max) != 0 {
                        return KERN_INVALID_RIGHT;
                    }
                    let total_offset = base_offset.saturating_add(offset);
                    if fd >= 0 && (total_offset & 4095) != 0 {
                        return KERN_INVALID_ARGUMENT;
                    }
                    let dup = if fd >= 0 {
                        match dup_cloexec(fd) {
                            Ok(d) => Some(d),
                            Err(_) => return KERN_NO_SPACE,
                        }
                    } else {
                        None
                    };
                    (dup, dup.map(|d| d as i64).unwrap_or(-1), total_offset, eff_max)
                }
                PortKind::FilePort(fd) => {
                    let eff_max = if req_max == 0 && req_cur != 0 {
                        0x7
                    } else {
                        req_max
                    };
                    let dup = if fd >= 0 {
                        match dup_cloexec(fd) {
                            Ok(d) => Some(d),
                            Err(_) => return KERN_NO_SPACE,
                        }
                    } else {
                        None
                    };
                    (dup, dup.map(|d| d as i64).unwrap_or(-1), offset, eff_max)
                }
                _ => return KERN_INVALID_ARGUMENT,
            },
            None => return KERN_INVALID_NAME,
        }
    };

    let mut lflags: u64 = if fd < 0 {
        (LINUX_MAP_PRIVATE | LINUX_MAP_ANONYMOUS) as u64
    } else if copy != 0 {
        LINUX_MAP_PRIVATE as u64
    } else {
        LINUX_MAP_SHARED
    };
    if fixed || overwrite {
        lflags |= LINUX_MAP_FIXED as u64;
    }

    let (rc, fds_to_close) = {
        let _vm_op = VM_OP_LOCK.lock().unwrap();
        let mut aligned_res: Option<(c_int, Vec<c_int>)> = None;

        // Handle alignment mask if anywhere and mask != 0
        if anywhere && mask > 4095 {
            let align = mask + 1;
            if align.is_power_of_two() {
                let probe = unsafe {
                    raw_syscall6(
                        NR_MMAP,
                        0,
                        size + align,
                        0,
                        (LINUX_MAP_PRIVATE | LINUX_MAP_ANONYMOUS) as u64,
                        (-1i64) as u64,
                        0,
                    )
                };
                if let Ok(base) = decode_linux_ret(probe) {
                    let aligned = (base + mask) & !mask;
                    if aligned > base {
                        unsafe { raw_syscall2(NR_MUNMAP, base, aligned - base) };
                    }
                    let tail = (base + size + align) - (aligned + size);
                    if tail > 0 {
                        unsafe { raw_syscall2(NR_MUNMAP, aligned + size, tail) };
                    }
                    let ret = unsafe {
                        raw_syscall6(
                            NR_MMAP,
                            aligned,
                            size,
                            prot,
                            lflags | LINUX_MAP_FIXED as u64,
                            fd as u64,
                            mem_offset,
                        )
                    };
                    aligned_res = Some(match decode_linux_ret(ret) {
                        Ok(ptr) => {
                            record_vm_max_prot(ptr, size, effective_max);
                            let fds = if fd >= 0 && copy == 0 {
                                record_vm_memfd_backing_collect(
                                    ptr,
                                    size,
                                    fd as c_int,
                                    mem_offset,
                                    effective_max,
                                )
                            } else {
                                clear_vm_memfd_backings_collect(ptr, size)
                            };
                            unsafe { *address = ptr };
                            (KERN_SUCCESS, fds)
                        }
                        Err(_) => {
                            unsafe { raw_syscall2(NR_MUNMAP, aligned, size) };
                            (KERN_NO_SPACE, Vec::new())
                        }
                    });
                }
            }
        }

        if let Some(res) = aligned_res {
            res
        } else {
            let hint = if anywhere { 0 } else { req_addr };
            let mapped =
                unsafe { raw_syscall6(NR_MMAP, hint, size, prot, lflags, fd as u64, mem_offset) };
            match decode_linux_ret(mapped) {
                Ok(ptr) => {
                    record_vm_max_prot(ptr, size, effective_max);
                    let fds = if fd >= 0 && copy == 0 {
                        record_vm_memfd_backing_collect(
                            ptr,
                            size,
                            fd as c_int,
                            mem_offset,
                            effective_max,
                        )
                    } else {
                        clear_vm_memfd_backings_collect(ptr, size)
                    };
                    unsafe { *address = ptr };
                    (KERN_SUCCESS, fds)
                }
                Err(_) => (KERN_NO_SPACE, Vec::new()),
            }
        }
    };

    if let Some(d) = owned_fd {
        close_fd(d);
    }
    for old_fd in fds_to_close {
        close_fd(old_fd);
    }
    rc
}

pub extern "C" fn darwin_mach_vm_remap(
    _target_task: u32,
    target_address: *mut u64,
    size: u64,
    _mask: u64,
    flags: i32,
    _src_task: u32,
    src_address: u64,
    _copy: c_int,
    cur_protection: *mut u32,
    max_protection: *mut u32,
    _inheritance: u32,
) -> c_int {
    if target_address.is_null() || size == 0 {
        return KERN_INVALID_ARGUMENT;
    }
    let mut dst_addr = unsafe { *target_address };
    let rc = darwin_mach_vm_allocate(MACH_TASK_SELF_PORT, &raw mut dst_addr, size, flags);
    if rc != KERN_SUCCESS {
        return rc;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(src_address as *const u8, dst_addr as *mut u8, size as usize);
        *target_address = dst_addr;
        if !cur_protection.is_null() {
            *cur_protection = 0x3;
        }
        if !max_protection.is_null() {
            *max_protection = 0x7;
        }
    }
    KERN_SUCCESS
}

pub extern "C" fn darwin_mach_vm_read(
    _target_task: u32,
    address: u64,
    size: u64,
    data_out: *mut u64,
    data_cnt_out: *mut u32,
) -> c_int {
    if data_out.is_null() || data_cnt_out.is_null() || size == 0 {
        return KERN_INVALID_ARGUMENT;
    }
    let buf = alloc_vm_bytes(size as usize);
    if buf.is_null() {
        return KERN_NO_SPACE;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(address as *const u8, buf, size as usize);
        *data_out = buf as u64;
        *data_cnt_out = size as u32;
    }
    KERN_SUCCESS
}

pub extern "C" fn darwin_mach_vm_read_overwrite(
    _target_task: u32,
    address: u64,
    size: u64,
    data: u64,
    outsize: *mut u64,
) -> c_int {
    if data == 0 {
        return KERN_INVALID_ARGUMENT;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(address as *const u8, data as *mut u8, size as usize);
        if !outsize.is_null() {
            *outsize = size;
        }
    }
    KERN_SUCCESS
}

pub(super) fn find_maps_region(addr: u64) -> Option<(u64, u64, u32, bool, u64, String)> {
    let maps = std::fs::read_to_string("/proc/self/maps").ok()?;
    for line in maps.lines() {
        let mut parts = line.split_whitespace();
        let range = parts.next()?;
        let perms = parts.next()?;
        let offset_hex = parts.next()?;
        let _dev = parts.next();
        let _inode = parts.next();
        let path = parts.collect::<Vec<_>>().join(" ");

        let (start_s, end_s) = range.split_once('-')?;
        let start = u64::from_str_radix(start_s, 16).ok()?;
        let end = u64::from_str_radix(end_s, 16).ok()?;
        if end <= addr {
            continue;
        }
        let mut prot = 0u32;
        if perms.as_bytes().first() == Some(&b'r') {
            prot |= 1;
        }
        if perms.as_bytes().get(1) == Some(&b'w') {
            prot |= 2;
        }
        if perms.as_bytes().get(2) == Some(&b'x') {
            prot |= 4;
        }
        let shared = perms.as_bytes().get(3) == Some(&b's');
        let offset = u64::from_str_radix(offset_hex, 16).unwrap_or(0);
        return Some((start, end - start, prot, shared, offset, path));
    }
    None
}

pub(crate) fn region_path_for_address(addr: u64) -> Option<String> {
    let (_, _, _, _, _, path) = find_maps_region(addr)?;
    if path.is_empty() || path.starts_with('[') {
        None
    } else {
        Some(path)
    }
}

pub extern "C" fn darwin_mach_vm_region(
    _target_task: u32,
    address: *mut u64,
    size: *mut u64,
    flavor: c_int,
    info: *mut c_void,
    info_cnt: *mut u32,
    object_name: *mut u32,
) -> c_int {
    if address.is_null() || size.is_null() || info.is_null() || info_cnt.is_null() {
        return KERN_INVALID_ARGUMENT;
    }
    let query = unsafe { *address };
    let Some((start, len, prot, shared, offset, _)) = find_maps_region(query) else {
        return KERN_INVALID_ADDRESS;
    };
    unsafe {
        *address = start;
        *size = len;
        if !object_name.is_null() {
            *object_name = MACH_PORT_NULL;
        }
    }

    let avail = unsafe { *info_cnt };
    let dst = info as *mut u8;
    // VM_REGION_BASIC_INFO_64 = 9, VM_REGION_BASIC_INFO = 10 (or 8-word basic info)
    if flavor == 9 {
        // #pragma pack(4): 36 bytes = 9 x u32
        if avail < 9 {
            return KERN_INVALID_ARGUMENT;
        }
        let max_prot = lookup_vm_max_prot(query).unwrap_or(prot);
        unsafe {
            core::ptr::write_bytes(dst, 0, 36);
            core::ptr::write_unaligned(dst.add(0) as *mut u32, prot);
            core::ptr::write_unaligned(dst.add(4) as *mut u32, max_prot);
            core::ptr::write_unaligned(dst.add(8) as *mut u32, 1); // VM_INHERIT_COPY
            core::ptr::write_unaligned(dst.add(12) as *mut u32, u32::from(shared));
            core::ptr::write_unaligned(dst.add(16) as *mut u32, 0); // reserved
            core::ptr::write_unaligned(dst.add(20) as *mut u64, offset);
            core::ptr::write_unaligned(dst.add(28) as *mut u32, 0); // VM_BEHAVIOR_DEFAULT
            core::ptr::write_unaligned(dst.add(32) as *mut u16, 0); // user_wired_count
            *info_cnt = 9;
        }
        KERN_SUCCESS
    } else {
        if avail < 8 {
            return KERN_INVALID_ARGUMENT;
        }
        let max_prot = lookup_vm_max_prot(query).unwrap_or(prot);
        unsafe {
            core::ptr::write_bytes(dst, 0, 32);
            core::ptr::write_unaligned(dst.add(0) as *mut u32, prot);
            core::ptr::write_unaligned(dst.add(4) as *mut u32, max_prot);
            core::ptr::write_unaligned(dst.add(8) as *mut u32, 1);
            core::ptr::write_unaligned(dst.add(12) as *mut u32, u32::from(shared));
            core::ptr::write_unaligned(dst.add(16) as *mut u32, 0);
            core::ptr::write_unaligned(dst.add(20) as *mut u32, offset as u32);
            core::ptr::write_unaligned(dst.add(24) as *mut u32, 0);
            core::ptr::write_unaligned(dst.add(28) as *mut u16, 0);
            *info_cnt = 8;
        }
        KERN_SUCCESS
    }
}

pub extern "C" fn darwin_vm_region_64(
    target_task: u32,
    address: *mut usize,
    size: *mut usize,
    flavor: c_int,
    info: *mut c_void,
    info_cnt: *mut u32,
    object_name: *mut u32,
) -> c_int {
    if address.is_null() || size.is_null() {
        return KERN_INVALID_ARGUMENT;
    }
    let mut a64 = unsafe { *address as u64 };
    let mut s64 = unsafe { *size as u64 };
    let rc = darwin_mach_vm_region(
        target_task,
        &raw mut a64,
        &raw mut s64,
        flavor,
        info,
        info_cnt,
        object_name,
    );
    if rc == KERN_SUCCESS {
        unsafe {
            *address = a64 as usize;
            *size = s64 as usize;
        }
    }
    rc
}
