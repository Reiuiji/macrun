use super::*;

// ============================================================================
// Task, Thread, Host, Clock, Bootstrap, Fileport APIs
// ============================================================================

pub extern "C" fn darwin_task_self_trap() -> u32 {
    MACH_TASK_SELF_PORT
}

pub extern "C" fn darwin_pid_for_task(task: u32, pid_out: *mut c_int) -> c_int {
    if pid_out.is_null() {
        return KERN_INVALID_ARGUMENT;
    }
    if task == MACH_TASK_SELF_PORT {
        unsafe { *pid_out = raw_syscall0(NR_GETPID) as c_int };
        KERN_SUCCESS
    } else {
        KERN_FAILURE
    }
}

pub extern "C" fn darwin_task_for_pid(
    _target_tport: u32,
    pid: c_int,
    task_out: *mut u32,
) -> c_int {
    if task_out.is_null() {
        return KERN_INVALID_ARGUMENT;
    }
    let self_pid = unsafe { raw_syscall0(NR_GETPID) } as c_int;
    if pid == self_pid {
        unsafe { *task_out = MACH_TASK_SELF_PORT };
        KERN_SUCCESS
    } else {
        KERN_FAILURE
    }
}

pub(super) fn read_proc_statm_bytes() -> (u64, u64) {
    if let Ok(s) = std::fs::read_to_string("/proc/self/statm") {
        let mut it = s.split_whitespace();
        let vsize_pages = it.next().and_then(|v| v.parse::<u64>().ok()).unwrap_or(1024);
        let rss_pages = it.next().and_then(|v| v.parse::<u64>().ok()).unwrap_or(512);
        return (vsize_pages * 4096, rss_pages * 4096);
    }
    (4 * 1024 * 1024, 2 * 1024 * 1024)
}

pub extern "C" fn darwin_task_info(
    task: u32,
    flavor: c_int,
    task_info_out: *mut c_void,
    task_info_count: *mut u32,
) -> c_int {
    if task_info_out.is_null() || task_info_count.is_null() {
        return KERN_INVALID_ARGUMENT;
    }
    if task != MACH_TASK_SELF_PORT {
        return KERN_INVALID_TASK;
    }
    let avail = unsafe { *task_info_count };
    let dst = task_info_out as *mut u8;
    let (vsize, rss) = read_proc_statm_bytes();

    match flavor {
        // TASK_BASIC_INFO_64 = 5 (40 bytes = 10 ints, #pragma pack(4))
        5 => {
            if avail < 10 {
                return KERN_INVALID_ARGUMENT;
            }
            unsafe {
                core::ptr::write_bytes(dst, 0, 40);
                core::ptr::write_unaligned(dst.add(4) as *mut u64, vsize);
                core::ptr::write_unaligned(dst.add(12) as *mut u64, rss);
                *task_info_count = 10;
            }
            KERN_SUCCESS
        }
        // MACH_TASK_BASIC_INFO = 20 (48 bytes = 12 ints, #pragma pack(4))
        20 => {
            if avail < 12 {
                return KERN_INVALID_ARGUMENT;
            }
            unsafe {
                core::ptr::write_bytes(dst, 0, 48);
                core::ptr::write_unaligned(dst.add(0) as *mut u64, vsize);
                core::ptr::write_unaligned(dst.add(8) as *mut u64, rss);
                core::ptr::write_unaligned(dst.add(16) as *mut u64, rss);
                *task_info_count = 12;
            }
            KERN_SUCCESS
        }
        // TASK_VM_INFO = 22
        22 => {
            let count = avail.min(87);
            unsafe {
                core::ptr::write_bytes(dst, 0, (count as usize) * 4);
                if count >= 4 {
                    core::ptr::write_unaligned(dst.add(0) as *mut u64, vsize);
                    core::ptr::write_unaligned(dst.add(8) as *mut i32, 1); // region_count
                    core::ptr::write_unaligned(dst.add(12) as *mut i32, 4096); // page_size
                }
                if count >= 6 {
                    core::ptr::write_unaligned(dst.add(16) as *mut u64, rss);
                }
                if count >= 8 {
                    core::ptr::write_unaligned(dst.add(24) as *mut u64, rss);
                }
                *task_info_count = count;
            }
            KERN_SUCCESS
        }
        // TASK_AUDIT_TOKEN = 15 (8 ints)
        15 => {
            if avail < 8 {
                return KERN_INVALID_ARGUMENT;
            }
            let pid = unsafe { raw_syscall0(NR_GETPID) } as u32;
            let uid = unsafe { raw_syscall0(NR_GETUID) } as u32;
            let euid = unsafe { raw_syscall0(NR_GETEUID) } as u32;
            let gid = unsafe { raw_syscall0(NR_GETGID) } as u32;
            let egid = unsafe { raw_syscall0(NR_GETEGID) } as u32;
            let tok = AuditToken {
                val: [uid, euid, egid, uid, gid, pid, 0, 1],
            };
            unsafe {
                core::ptr::write_unaligned(dst as *mut AuditToken, tok);
                *task_info_count = 8;
            }
            KERN_SUCCESS
        }
        // TASK_THREAD_TIMES_INFO = 3 (4 ints)
        3 => {
            if avail < 4 {
                return KERN_INVALID_ARGUMENT;
            }
            unsafe {
                core::ptr::write_bytes(dst, 0, 16);
                *task_info_count = 4;
            }
            KERN_SUCCESS
        }
        _ => KERN_INVALID_ARGUMENT,
    }
}

pub extern "C" fn darwin_task_policy_get(
    _task: u32,
    _flavor: c_int,
    policy_info: *mut c_void,
    count: *mut u32,
    get_default: *mut c_int,
) -> c_int {
    if !policy_info.is_null() && !count.is_null() {
        let c = unsafe { *count } as usize;
        unsafe { core::ptr::write_bytes(policy_info as *mut u8, 0, c * 4) };
    }
    if !get_default.is_null() {
        unsafe { *get_default = 1 };
    }
    KERN_SUCCESS
}

pub extern "C" fn darwin_task_policy_set(
    _task: u32,
    _flavor: c_int,
    _policy_info: *const c_void,
    _count: u32,
) -> c_int {
    KERN_SUCCESS
}

pub extern "C" fn darwin_task_noop_ok() -> c_int {
    KERN_SUCCESS
}

pub extern "C" fn darwin_task_get_exception_ports(
    _task: u32,
    _mask: u32,
    _masks: *mut u32,
    masks_cnt: *mut u32,
    _ports: *mut u32,
    _behaviors: *mut c_int,
    _flavors: *mut c_int,
) -> c_int {
    if !masks_cnt.is_null() {
        unsafe { *masks_cnt = 0 };
    }
    KERN_SUCCESS
}

pub extern "C" fn darwin_task_threads(
    _task: u32,
    act_list: *mut *mut u32,
    act_list_cnt: *mut u32,
) -> c_int {
    if act_list.is_null() || act_list_cnt.is_null() {
        return KERN_INVALID_ARGUMENT;
    }
    let ptr = alloc_vm_bytes(4096) as *mut u32;
    if ptr.is_null() {
        return KERN_NO_SPACE;
    }
    let self_port = darwin_mach_thread_self();
    unsafe {
        *ptr = self_port;
        *act_list = ptr;
        *act_list_cnt = 1;
    }
    KERN_SUCCESS
}

pub extern "C" fn darwin_mach_thread_self() -> u32 {
    THREAD_MACH_SELF.with(|cell| {
        let existing = cell.get();
        if existing != MACH_PORT_NULL {
            return existing;
        }
        let tid = current_pthread_id();
        let g = mach_global();
        let mut space = g.space.lock().unwrap();
        if let Some(&port) = space.thread_ports.get(&tid) {
            cell.set(port);
            return port;
        }
        let port = space.alloc_name();
        let mut entry = MachPortEntry::new(PortKind::ThreadPort(tid));
        entry.urefs_send = 1;
        space.ports.insert(port, entry);
        space.thread_ports.insert(tid, port);
        cell.set(port);
        port
    })
}

pub extern "C" fn darwin_pthread_mach_thread_np(thread: usize) -> u32 {
    if thread == current_pthread_id() {
        return darwin_mach_thread_self();
    }
    let g = mach_global();
    let mut space = g.space.lock().unwrap();
    if let Some(&port) = space.thread_ports.get(&thread) {
        return port;
    }
    let port = space.alloc_name();
    let mut entry = MachPortEntry::new(PortKind::ThreadPort(thread));
    entry.urefs_send = 1;
    space.ports.insert(port, entry);
    space.thread_ports.insert(thread, port);
    port
}

pub extern "C" fn darwin_pthread_from_mach_thread_np(port: u32) -> usize {
    if port == MACH_THREAD_SELF_PORT {
        return current_pthread_id();
    }
    let g = mach_global();
    let space = g.space.lock().unwrap();
    if let Some(entry) = space.ports.get(&port) {
        if let PortKind::ThreadPort(tid) = entry.kind {
            return tid;
        }
    }
    0
}

pub extern "C" fn darwin_thread_info(
    _target_act: u32,
    flavor: c_int,
    thread_info_out: *mut c_void,
    thread_info_count: *mut u32,
) -> c_int {
    if thread_info_out.is_null() || thread_info_count.is_null() {
        return KERN_INVALID_ARGUMENT;
    }
    let avail = unsafe { *thread_info_count };
    let dst = thread_info_out as *mut u8;
    match flavor {
        // THREAD_BASIC_INFO = 3 (10 ints = 40 bytes)
        3 => {
            if avail < 10 {
                return KERN_INVALID_ARGUMENT;
            }
            unsafe {
                core::ptr::write_bytes(dst, 0, 40);
                core::ptr::write_unaligned(dst.add(20) as *mut i32, 1); // TH_STATE_RUNNING
                *thread_info_count = 10;
            }
            KERN_SUCCESS
        }
        // THREAD_IDENTIFIER_INFO = 4 (6 ints = 24 bytes: thread_id: u64, thread_handle: u64, dispatch_qaddr: u64)
        4 => {
            if avail < 6 {
                return KERN_INVALID_ARGUMENT;
            }
            let tid = unsafe { raw_syscall0(darwin_sys::linux::NR_GETTID) } as u64;
            unsafe {
                core::ptr::write_bytes(dst, 0, 24);
                core::ptr::write_unaligned(dst.add(0) as *mut u64, tid);
                core::ptr::write_unaligned(dst.add(8) as *mut u64, tid);
                *thread_info_count = 6;
            }
            KERN_SUCCESS
        }
        _ => KERN_INVALID_ARGUMENT,
    }
}

pub extern "C" fn darwin_thread_switch(_new_thread: u32, _option: c_int, _time: u32) -> c_int {
    unsafe { raw_syscall0(NR_SCHED_YIELD) };
    KERN_SUCCESS
}

pub extern "C" fn darwin_thread_fail() -> c_int {
    KERN_FAILURE
}

pub extern "C" fn darwin_mach_host_self() -> u32 {
    MACH_HOST_SELF_PORT
}

pub extern "C" fn darwin_mach_absolute_time() -> u64 {
    mach_absolute_time_ns()
}

pub extern "C" fn darwin_mach_timebase_info(info: *mut MachTimebaseInfo) -> c_int {
    if !info.is_null() {
        unsafe {
            (*info).numer = 1;
            (*info).denom = 1;
        }
        KERN_SUCCESS
    } else {
        KERN_INVALID_ARGUMENT
    }
}

pub(super) fn read_linux_mem_kb() -> (u64, u64, u64) {
    let mut total_kb = 8 * 1024 * 1024u64;
    let mut free_kb = 4 * 1024 * 1024u64;
    let mut avail_kb = 4 * 1024 * 1024u64;
    if let Ok(s) = std::fs::read_to_string("/proc/meminfo") {
        for line in s.lines() {
            let mut parts = line.split_whitespace();
            let key = parts.next().unwrap_or("");
            let val = parts.next().and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
            match key {
                "MemTotal:" => total_kb = val,
                "MemFree:" => free_kb = val,
                "MemAvailable:" => avail_kb = val,
                _ => {}
            }
        }
    }
    (total_kb, free_kb, avail_kb)
}

pub extern "C" fn darwin_host_info(
    _host: u32,
    flavor: c_int,
    host_info_out: *mut c_void,
    host_info_count: *mut u32,
) -> c_int {
    if host_info_out.is_null() || host_info_count.is_null() {
        return KERN_INVALID_ARGUMENT;
    }
    let avail = unsafe { *host_info_count };
    let ncpus = std::thread::available_parallelism()
        .map(|n| n.get() as i32)
        .unwrap_or(4);
    let (total_kb, _, _) = read_linux_mem_kb();
    let total_bytes = total_kb * 1024;
    let dst = host_info_out as *mut u8;

    match flavor {
        // HOST_BASIC_INFO = 1 (12 ints = 48 bytes)
        1 => {
            if avail < 12 {
                return KERN_INVALID_ARGUMENT;
            }
            unsafe {
                core::ptr::write_bytes(dst, 0, 48);
                core::ptr::write_unaligned(dst.add(0) as *mut i32, ncpus); // max_cpus
                core::ptr::write_unaligned(dst.add(4) as *mut i32, ncpus); // avail_cpus
                core::ptr::write_unaligned(
                    dst.add(8) as *mut u32,
                    total_bytes.min(u32::MAX as u64) as u32,
                ); // memory_size
                core::ptr::write_unaligned(dst.add(12) as *mut i32, 0x0100_0007); // CPU_TYPE_X86_64
                core::ptr::write_unaligned(dst.add(16) as *mut i32, 8); // CPU_SUBTYPE_X86_64_ALL/HASWELL
                core::ptr::write_unaligned(dst.add(20) as *mut u64, total_bytes); // max_mem
                core::ptr::write_unaligned(dst.add(28) as *mut i32, ncpus); // physical_cpu
                core::ptr::write_unaligned(dst.add(32) as *mut i32, ncpus); // physical_cpu_max
                core::ptr::write_unaligned(dst.add(36) as *mut i32, ncpus); // logical_cpu
                core::ptr::write_unaligned(dst.add(40) as *mut i32, ncpus); // logical_cpu_max
                core::ptr::write_unaligned(dst.add(44) as *mut u32, total_bytes.min(u32::MAX as u64) as u32);
                *host_info_count = 12;
            }
            KERN_SUCCESS
        }
        // HOST_SCHED_INFO = 3 (2 ints)
        3 => {
            if avail < 2 {
                return KERN_INVALID_ARGUMENT;
            }
            unsafe {
                core::ptr::write_unaligned(dst.add(0) as *mut i32, 10);
                core::ptr::write_unaligned(dst.add(4) as *mut i32, 10);
                *host_info_count = 2;
            }
            KERN_SUCCESS
        }
        // HOST_PRIORITY_INFO = 5 (8 ints)
        5 => {
            if avail < 8 {
                return KERN_INVALID_ARGUMENT;
            }
            unsafe {
                core::ptr::write_bytes(dst, 0, 32);
                *host_info_count = 8;
            }
            KERN_SUCCESS
        }
        _ => KERN_INVALID_ARGUMENT,
    }
}

pub extern "C" fn darwin_host_statistics64(
    _host: u32,
    flavor: c_int,
    host_info_out: *mut c_void,
    host_info_count: *mut u32,
) -> c_int {
    if host_info_out.is_null() || host_info_count.is_null() {
        return KERN_INVALID_ARGUMENT;
    }
    let avail = unsafe { *host_info_count };
    let dst = host_info_out as *mut u8;
    let (total_kb, free_kb, avail_kb) = read_linux_mem_kb();
    let free_pages = (free_kb * 1024 / 4096) as u32;
    let active_pages = ((total_kb.saturating_sub(avail_kb)) * 1024 / 4096) as u32;
    let inactive_pages = ((avail_kb.saturating_sub(free_kb)) * 1024 / 4096) as u32;

    match flavor {
        // HOST_VM_INFO = 2 (15 ints)
        2 => {
            let cnt = avail.min(15);
            unsafe {
                core::ptr::write_bytes(dst, 0, (cnt as usize) * 4);
                let u = dst as *mut u32;
                if cnt >= 1 {
                    *u.add(0) = free_pages;
                }
                if cnt >= 2 {
                    *u.add(1) = active_pages;
                }
                if cnt >= 3 {
                    *u.add(2) = inactive_pages;
                }
                *host_info_count = cnt;
            }
            KERN_SUCCESS
        }
        // HOST_VM_INFO64 = 4 (38 ints)
        4 => {
            let cnt = avail.min(38);
            unsafe {
                core::ptr::write_bytes(dst, 0, (cnt as usize) * 4);
                let u = dst as *mut u32;
                if cnt >= 1 {
                    *u.add(0) = free_pages;
                }
                if cnt >= 2 {
                    *u.add(1) = active_pages;
                }
                if cnt >= 3 {
                    *u.add(2) = inactive_pages;
                }
                *host_info_count = cnt;
            }
            KERN_SUCCESS
        }
        // HOST_CPU_LOAD_INFO = 3 (4 ints: user, system, idle, nice)
        3 => {
            if avail < 4 {
                return KERN_INVALID_ARGUMENT;
            }
            unsafe {
                let u = dst as *mut u32;
                *u.add(0) = 100;
                *u.add(1) = 50;
                *u.add(2) = 1000;
                *u.add(3) = 0;
                *host_info_count = 4;
            }
            KERN_SUCCESS
        }
        _ => KERN_INVALID_ARGUMENT,
    }
}

pub extern "C" fn darwin_host_processor_info(
    _host: u32,
    _flavor: c_int,
    out_processor_count: *mut u32,
    out_processor_info: *mut *mut c_int,
    out_processor_info_cnt: *mut u32,
) -> c_int {
    let ncpus = std::thread::available_parallelism()
        .map(|n| n.get() as u32)
        .unwrap_or(4);
    let cnt = ncpus * 4;
    let ptr = alloc_vm_bytes((cnt as usize * 4).max(4096)) as *mut c_int;
    if ptr.is_null() {
        return KERN_NO_SPACE;
    }
    for i in 0..(ncpus as usize) {
        unsafe {
            *ptr.add(i * 4 + 0) = 100;
            *ptr.add(i * 4 + 1) = 50;
            *ptr.add(i * 4 + 2) = 1000;
            *ptr.add(i * 4 + 3) = 0;
        }
    }
    if !out_processor_count.is_null() {
        unsafe { *out_processor_count = ncpus };
    }
    if !out_processor_info.is_null() {
        unsafe { *out_processor_info = ptr };
    }
    if !out_processor_info_cnt.is_null() {
        unsafe { *out_processor_info_cnt = cnt };
    }
    KERN_SUCCESS
}

pub extern "C" fn darwin_host_get_clock_service(
    _host: u32,
    _clock_id: c_int,
    clock_serv_out: *mut u32,
) -> c_int {
    if clock_serv_out.is_null() {
        return KERN_INVALID_ARGUMENT;
    }
    unsafe { *clock_serv_out = MACH_CLOCK_SYSTEM_PORT };
    KERN_SUCCESS
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct MachTimespec {
    pub tv_sec: u32,
    pub tv_nsec: i32,
}

pub extern "C" fn darwin_clock_get_time(
    _clock_serv: u32,
    cur_time: *mut MachTimespec,
) -> c_int {
    if cur_time.is_null() {
        return KERN_INVALID_ARGUMENT;
    }
    let mut ts = darwin_abi::stat::Timespec::default();
    let ret = unsafe { raw_syscall2(NR_CLOCK_GETTIME, 0 /* CLOCK_REALTIME */, (&raw mut ts) as u64) };
    if ret == 0 {
        unsafe {
            (*cur_time).tv_sec = ts.tv_sec as u32;
            (*cur_time).tv_nsec = ts.tv_nsec as i32;
        }
        KERN_SUCCESS
    } else {
        KERN_FAILURE
    }
}

pub extern "C" fn darwin_host_page_size(_host: u32, out_page_size: *mut usize) -> c_int {
    if out_page_size.is_null() {
        return KERN_INVALID_ARGUMENT;
    }
    unsafe { *out_page_size = 4096 };
    KERN_SUCCESS
}

// ---- Bootstrap ----

pub(super) fn bind_bootstrap_listener(sock_path: &str) -> Result<c_int, c_int> {
    let (addr, addr_len) = make_sockaddr_un(sock_path)?;
    let Ok(c_path) = std::ffi::CString::new(sock_path) else {
        return Err(BOOTSTRAP_NO_MEMORY);
    };
    let lfd = unsafe {
        socket(
            AF_UNIX,
            SOCK_STREAM_OR_SEQPACKET | SOCK_NONBLOCK | SOCK_CLOEXEC,
            0,
        )
    };
    if lfd < 0 {
        return Err(BOOTSTRAP_NO_MEMORY);
    }
    unsafe { unlink(c_path.as_ptr()) };
    if unsafe { bind(lfd, (&raw const addr) as *const u8, addr_len) } != 0 {
        close_fd(lfd);
        return Err(BOOTSTRAP_NO_MEMORY);
    }
    if unsafe { listen(lfd, 128) } != 0 {
        unsafe { unlink(c_path.as_ptr()) };
        close_fd(lfd);
        return Err(BOOTSTRAP_NO_MEMORY);
    }
    Ok(lfd)
}

pub extern "C" fn darwin_bootstrap_check_in(
    _bp: u32,
    service_name: *const c_char,
    sp_out: *mut u32,
) -> c_int {
    if service_name.is_null() || sp_out.is_null() {
        return BOOTSTRAP_BAD_COUNT;
    }
    let name = unsafe { CStr::from_ptr(service_name) }
        .to_string_lossy()
        .into_owned();
    let g = mach_global();

    {
        let space = g.space.lock().unwrap();
        if let Some(&existing) = space.bootstrap_services.get(&name) {
            if space.ports.contains_key(&existing) {
                unsafe { *sp_out = existing };
                return BOOTSTRAP_SUCCESS;
            }
        }
    }

    let mach_dir = ensure_mach_dir();
    let sock_path = match service_socket_path(&mach_dir, &name) {
        Ok(p) => p,
        Err(e) => return e,
    };
    let lfd = match bind_bootstrap_listener(&sock_path) {
        Ok(fd) => fd,
        Err(e) => return e,
    };

    let (port, used_new) = {
        let mut space = g.space.lock().unwrap();
        if let Some(&existing) = space.bootstrap_services.get(&name) {
            if space.ports.contains_key(&existing) {
                (existing, false)
            } else {
                let p = space.alloc_name();
                let mut entry = MachPortEntry::new(PortKind::Normal);
                entry.urefs_receive = 1;
                entry.urefs_send = 1;
                space.ports.insert(p, entry);
                space.bootstrap_services.insert(name, p);
                space.service_sockets.insert(p, sock_path);
                (p, true)
            }
        } else {
            let p = space.alloc_name();
            let mut entry = MachPortEntry::new(PortKind::Normal);
            entry.urefs_receive = 1;
            entry.urefs_send = 1;
            space.ports.insert(p, entry);
            space.bootstrap_services.insert(name, p);
            space.service_sockets.insert(p, sock_path);
            (p, true)
        }
    };

    if used_new {
        reactor_register_listener(lfd, port);
    } else {
        close_fd(lfd);
    }
    unsafe { *sp_out = port };
    BOOTSTRAP_SUCCESS
}

pub extern "C" fn darwin_bootstrap_look_up(
    _bp: u32,
    service_name: *const c_char,
    sp_out: *mut u32,
) -> c_int {
    if service_name.is_null() || sp_out.is_null() {
        return BOOTSTRAP_BAD_COUNT;
    }
    let name = unsafe { CStr::from_ptr(service_name) }
        .to_string_lossy()
        .into_owned();
    let g = mach_global();
    {
        let mut space = g.space.lock().unwrap();
        if let Some(&port) = space.bootstrap_services.get(&name) {
            if let Some(entry) = space.ports.get_mut(&port) {
                entry.urefs_send = entry.urefs_send.saturating_add(1);
                unsafe { *sp_out = port };
                return BOOTSTRAP_SUCCESS;
            }
        }
    }

    let mach_dir = ensure_mach_dir();
    let sock_path = match service_socket_path(&mach_dir, &name) {
        Ok(p) => p,
        Err(e) => {
            unsafe { *sp_out = MACH_PORT_NULL };
            return e;
        }
    };
    let Ok((addr, addr_len)) = make_sockaddr_un(&sock_path) else {
        unsafe { *sp_out = MACH_PORT_NULL };
        return BOOTSTRAP_NO_MEMORY;
    };

    let sfd = unsafe { socket(AF_UNIX, SOCK_STREAM_OR_SEQPACKET | SOCK_CLOEXEC, 0) };
    if sfd < 0 {
        unsafe { *sp_out = MACH_PORT_NULL };
        return BOOTSTRAP_UNKNOWN_SERVICE;
    }

    let connected = loop {
        let rc = unsafe { connect(sfd, (&raw const addr) as *const u8, addr_len) };
        if rc == 0 {
            break true;
        }
        let err = unsafe { *__errno_location() };
        if err == LINUX_EINTR {
            continue;
        }
        break false;
    };

    if !connected {
        close_fd(sfd);
        unsafe { *sp_out = MACH_PORT_NULL };
        return BOOTSTRAP_UNKNOWN_SERVICE;
    }

    let mut space = g.space.lock().unwrap();
    let port = space.alloc_name();
    let mut entry = MachPortEntry::new(PortKind::RemoteSend { send_fd: sfd });
    entry.urefs_send = 1;
    space.ports.insert(port, entry);
    unsafe { *sp_out = port };
    BOOTSTRAP_SUCCESS
}

pub extern "C" fn darwin_bootstrap_register(
    bp: u32,
    service_name: *const c_char,
    sp: u32,
) -> c_int {
    darwin_bootstrap_register2(bp, service_name, sp, 0)
}

pub extern "C" fn darwin_bootstrap_register2(
    _bp: u32,
    service_name: *const c_char,
    sp: u32,
    _flags: u64,
) -> c_int {
    if service_name.is_null() || sp == MACH_PORT_NULL {
        return BOOTSTRAP_BAD_COUNT;
    }
    let name = unsafe { CStr::from_ptr(service_name) }
        .to_string_lossy()
        .into_owned();
    let g = mach_global();
    let is_local_recv = {
        let mut space = g.space.lock().unwrap();
        space.bootstrap_services.insert(name.clone(), sp);
        space
            .ports
            .get(&sp)
            .is_some_and(|e| matches!(e.kind, PortKind::Normal) && e.urefs_receive > 0)
            && !space.service_sockets.contains_key(&sp)
    };

    if is_local_recv {
        let mach_dir = ensure_mach_dir();
        let sock_path = match service_socket_path(&mach_dir, &name) {
            Ok(p) => p,
            Err(e) => return e,
        };
        if let Ok(lfd) = bind_bootstrap_listener(&sock_path) {
            let register = {
                let mut space = g.space.lock().unwrap();
                if space
                    .ports
                    .get(&sp)
                    .is_some_and(|e| matches!(e.kind, PortKind::Normal) && e.urefs_receive > 0)
                    && !space.service_sockets.contains_key(&sp)
                {
                    space.service_sockets.insert(sp, sock_path);
                    true
                } else {
                    false
                }
            };
            if register {
                reactor_register_listener(lfd, sp);
            } else {
                close_fd(lfd);
            }
        }
    }
    BOOTSTRAP_SUCCESS
}

pub extern "C" fn darwin_bootstrap_strerror(r: c_int) -> *const c_char {
    match r {
        BOOTSTRAP_SUCCESS => c"Success".as_ptr(),
        BOOTSTRAP_NOT_PRIVILEGED => c"Permission denied".as_ptr(),
        BOOTSTRAP_NAME_IN_USE => c"Service name already exists".as_ptr(),
        BOOTSTRAP_UNKNOWN_SERVICE => c"Unknown service name".as_ptr(),
        BOOTSTRAP_SERVICE_ACTIVE => c"Service is active".as_ptr(),
        BOOTSTRAP_BAD_COUNT => c"Invalid argument".as_ptr(),
        BOOTSTRAP_NO_MEMORY => c"Out of memory".as_ptr(),
        BOOTSTRAP_NO_CHILDREN => c"No children".as_ptr(),
        _ => c"Unknown bootstrap error".as_ptr(),
    }
}

// ---- Fileports ----

pub extern "C" fn darwin_fileport_makeport(fd: c_int, port_out: *mut u32) -> c_int {
    if fd < 0 || port_out.is_null() {
        return KERN_INVALID_ARGUMENT;
    }
    let dup_fd = unsafe { raw_syscall1(darwin_sys::linux::NR_DUP, fd as u64) };
    let Ok(new_fd) = decode_linux_ret(dup_fd) else {
        return KERN_INVALID_ARGUMENT;
    };
    let g = mach_global();
    let mut space = g.space.lock().unwrap();
    let port = space.alloc_name();
    let mut entry = MachPortEntry::new(PortKind::FilePort(new_fd as c_int));
    entry.urefs_send = 1;
    space.ports.insert(port, entry);
    unsafe { *port_out = port };
    KERN_SUCCESS
}

pub extern "C" fn darwin_fileport_makefd(port: u32) -> c_int {
    let g = mach_global();
    let space = g.space.lock().unwrap();
    let Some(entry) = space.ports.get(&port) else {
        crate::set_darwin_errno(darwin_abi::errno::DARWIN_EINVAL);
        return -1;
    };
    let PortKind::FilePort(fd) = entry.kind else {
        crate::set_darwin_errno(darwin_abi::errno::DARWIN_EINVAL);
        return -1;
    };
    let dup_fd = unsafe { raw_syscall1(darwin_sys::linux::NR_DUP, fd as u64) };
    match decode_linux_ret(dup_fd) {
        Ok(f) => f as c_int,
        Err(e) => {
            crate::set_darwin_errno(darwin_abi::errno::linux_to_darwin_errno(e));
            -1
        }
    }
}
