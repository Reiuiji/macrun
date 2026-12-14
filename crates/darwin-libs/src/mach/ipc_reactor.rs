use super::*;

// ============================================================================
// Cross-Process Mach Directory, Bounded `sun_path`, Reactor & Wire Protocol
// ============================================================================

pub(super) static MACH_DIR_LOCK: Mutex<()> = Mutex::new(());

pub(super) fn read_env_nonempty(name: &CStr) -> Option<String> {
    let ptr = unsafe { getenv(name.as_ptr()) };
    if ptr.is_null() {
        return None;
    }
    let s = unsafe { CStr::from_ptr(ptr) }.to_string_lossy().into_owned();
    if s.is_empty() { None } else { Some(s) }
}

pub fn ensure_mach_dir() -> String {
    let _guard = MACH_DIR_LOCK.lock().unwrap();
    if let Some(existing) = read_env_nonempty(c"MACRUN_MACH_DIR") {
        let _ = std::fs::create_dir_all(&existing);
        return existing;
    }
    let pid = unsafe { raw_syscall0(NR_GETPID) } as u32;
    let uid = unsafe { raw_syscall0(NR_GETUID) } as u32;

    let mut chosen = None;
    if let Some(xdg) = read_env_nonempty(c"XDG_RUNTIME_DIR") {
        let cand = format!("{}/macrun-mach-{}", xdg.trim_end_matches('/'), pid);
        if cand.len() <= 59 && std::fs::create_dir_all(&cand).is_ok() {
            if let Ok(c_cand) = std::ffi::CString::new(cand.as_str()) {
                unsafe { chmod(c_cand.as_ptr(), 0o700) };
                chosen = Some(cand);
            }
        }
    }

    let dir = chosen.unwrap_or_else(|| {
        let fallback = format!("/tmp/macrun-mach-{}-{}", uid, pid);
        let _ = std::fs::create_dir_all(&fallback);
        if let Ok(c_fb) = std::ffi::CString::new(fallback.as_str()) {
            unsafe { chmod(c_fb.as_ptr(), 0o700) };
        }
        fallback
    });

    if let Ok(c_dir) = std::ffi::CString::new(dir.as_str()) {
        unsafe { setenv(c"MACRUN_MACH_DIR".as_ptr(), c_dir.as_ptr(), 1) };
    }
    dir
}

pub(super) fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

pub(super) fn service_socket_path(mach_dir: &str, service_name: &str) -> Result<String, c_int> {
    let mut prefix = String::with_capacity(24);
    for b in service_name.bytes() {
        if prefix.len() >= 24 {
            break;
        }
        let ch = match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => b as char,
            _ => '_',
        };
        if (prefix.is_empty() && ch == '.') || (ch == '.' && prefix.ends_with('.')) {
            prefix.push('_');
        } else {
            prefix.push(ch);
        }
    }
    if prefix.is_empty() {
        prefix.push_str("svc");
    }
    let hash = fnv1a_64(service_name.as_bytes());
    let fname = format!("{prefix}_{hash:016x}.sock");
    let base = mach_dir.trim_end_matches('/');
    let full = if base.is_empty() {
        format!("/{fname}")
    } else {
        format!("{base}/{fname}")
    };
    if full.len() >= 107 {
        return Err(BOOTSTRAP_NO_MEMORY);
    }
    Ok(full)
}

pub(super) fn make_sockaddr_un(path: &str) -> Result<(SockAddrUn, u32), c_int> {
    let bytes = path.as_bytes();
    if bytes.is_empty() || bytes.len() >= 107 {
        return Err(BOOTSTRAP_NO_MEMORY);
    }
    let mut addr = SockAddrUn {
        sun_family: AF_UNIX as u16,
        sun_path: [0u8; 108],
    };
    addr.sun_path[..bytes.len()].copy_from_slice(bytes);
    let len = (2 + bytes.len() + 1) as u32;
    Ok((addr, len))
}

pub(super) fn close_fd(fd: c_int) {
    if fd >= 0 {
        unsafe { raw_syscall1(NR_CLOSE, fd as u64) };
    }
}

pub(super) fn dup_cloexec(fd: c_int) -> Result<c_int, c_int> {
    let ret = unsafe { raw_syscall3(NR_FCNTL, fd as u64, LINUX_F_DUPFD_CLOEXEC, 0) };
    decode_linux_ret(ret).map(|f| f as c_int)
}

pub(super) fn write_all_fd(fd: c_int, mut data: &[u8]) -> Result<(), c_int> {
    while !data.is_empty() {
        let ret = unsafe {
            darwin_sys::linux::raw_syscall3(
                darwin_sys::linux::NR_WRITE,
                fd as u64,
                data.as_ptr() as u64,
                data.len() as u64,
            )
        };
        match decode_linux_ret(ret) {
            Ok(0) => return Err(LINUX_EPIPE),
            Ok(n) => data = &data[n as usize..],
            Err(e) if e == LINUX_EINTR => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

pub(super) fn read_exact_fd(fd: c_int, mut buf: &mut [u8]) -> Result<(), c_int> {
    while !buf.is_empty() {
        let ret = unsafe {
            darwin_sys::linux::raw_syscall3(
                darwin_sys::linux::NR_READ,
                fd as u64,
                buf.as_mut_ptr() as u64,
                buf.len() as u64,
            )
        };
        match decode_linux_ret(ret) {
            Ok(0) => return Err(LINUX_ECONNRESET),
            Ok(n) => buf = &mut buf[n as usize..],
            Err(e) if e == LINUX_EINTR => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(())
}

pub(super) fn create_memfd_with_bytes(data: &[u8]) -> Result<c_int, c_int> {
    let fd_ret =
        unsafe { raw_syscall2(NR_MEMFD_CREATE, c"mach_ool".as_ptr() as u64, MFD_CLOEXEC) };
    let fd = decode_linux_ret(fd_ret)? as c_int;
    let trunc = unsafe { raw_syscall2(NR_FTRUNCATE, fd as u64, data.len() as u64) };
    if let Err(e) = decode_linux_ret(trunc) {
        close_fd(fd);
        return Err(e);
    }
    if let Err(e) = write_all_fd(fd, data) {
        close_fd(fd);
        return Err(e);
    }
    unsafe { raw_syscall3(darwin_sys::linux::NR_LSEEK, fd as u64, 0, 0) };
    Ok(fd)
}

pub(super) const fn cmsg_align(len: usize) -> usize {
    (len + 7) & !7
}

pub(super) const fn cmsg_space(len: usize) -> usize {
    cmsg_align(len) + cmsg_align(core::mem::size_of::<Cmsghdr>())
}

pub(super) const fn cmsg_len(len: usize) -> usize {
    cmsg_align(core::mem::size_of::<Cmsghdr>()) + len
}

pub(super) fn send_seqpacket_with_fds(
    fd: c_int,
    data: &[u8],
    fds: &[c_int],
    timeout_ms: Option<u32>,
) -> Result<(), c_int> {
    let mut iov = Iovec {
        iov_base: data.as_ptr() as *mut c_void,
        iov_len: data.len(),
    };
    let mut ctrl_buf: Vec<usize> = Vec::new();
    let (ctrl_ptr, ctrl_len) = if fds.is_empty() {
        (core::ptr::null_mut(), 0)
    } else {
        let data_bytes = fds.len() * core::mem::size_of::<c_int>();
        let space = cmsg_space(data_bytes);
        ctrl_buf.resize(space.div_ceil(core::mem::size_of::<usize>()), 0);
        let base = ctrl_buf.as_mut_ptr() as *mut u8;
        let hdr = Cmsghdr {
            cmsg_len: cmsg_len(data_bytes),
            cmsg_level: SOL_SOCKET,
            cmsg_type: SCM_RIGHTS,
        };
        unsafe {
            core::ptr::write_unaligned(base as *mut Cmsghdr, hdr);
            let data_ptr = base.add(cmsg_align(core::mem::size_of::<Cmsghdr>()));
            core::ptr::copy_nonoverlapping(fds.as_ptr() as *const u8, data_ptr, data_bytes);
        }
        (base as *mut c_void, space)
    };

    let msg = Msghdr {
        msg_name: core::ptr::null_mut(),
        msg_namelen: 0,
        msg_iov: &raw mut iov,
        msg_iovlen: 1,
        msg_control: ctrl_ptr,
        msg_controllen: ctrl_len,
        msg_flags: 0,
    };

    let deadline = timeout_ms.map(|ms| Instant::now() + Duration::from_millis(ms as u64));
    let flags = if timeout_ms.is_some() {
        MSG_NOSIGNAL | MSG_DONTWAIT
    } else {
        MSG_NOSIGNAL
    };

    loop {
        let ret = unsafe { sendmsg(fd, &raw const msg, flags) };
        if ret >= 0 {
            return Ok(());
        }
        let err = unsafe { *__errno_location() };
        if err == LINUX_EINTR {
            continue;
        }
        if err == LINUX_EAGAIN {
            if let Some(dl) = deadline {
                let now = Instant::now();
                if now >= dl {
                    return Err(MACH_SEND_TIMED_OUT);
                }
                let rem_ms = dl.duration_since(now).as_millis().min(i32::MAX as u128) as c_int;
                let mut pfd = PollFd {
                    fd,
                    events: POLLOUT,
                    revents: 0,
                };
                let _ = unsafe { poll((&raw mut pfd) as *mut c_void, 1, rem_ms) };
                continue;
            }
        }
        if matches!(err, LINUX_EPIPE | LINUX_ECONNRESET | LINUX_ENOTCONN) {
            return Err(MACH_SEND_INVALID_DEST);
        }
        return Err(MACH_SEND_INVALID_DEST);
    }
}

pub(super) struct ReactorState {
    pub(super) epfd: c_int,
    pub(super) wake_fd: c_int,
    pub(super) listeners: HashMap<c_int, u32>,
    pub(super) recv_fds: HashMap<c_int, u32>,
    pub(super) retired_fds: Vec<c_int>,
}

pub(super) struct ReactorHandle {
    pub(super) state: Mutex<ReactorState>,
}

pub(super) static REACTOR: OnceLock<ReactorHandle> = OnceLock::new();

pub(super) fn wake_reactor(wake_fd: c_int) {
    let val: u64 = 1;
    unsafe {
        darwin_sys::linux::raw_syscall3(
            darwin_sys::linux::NR_WRITE,
            wake_fd as u64,
            (&raw const val) as u64,
            8,
        );
    }
}

pub(super) fn mach_reactor() -> &'static ReactorHandle {
    REACTOR.get_or_init(|| {
        let epfd = unsafe { epoll_create1(EPOLL_CLOEXEC) };
        let wake_fd = unsafe { eventfd(0, EFD_NONBLOCK | EFD_CLOEXEC) };
        assert!(epfd >= 0 && wake_fd >= 0, "failed to create Mach IPC epoll/eventfd");
        let mut ev = EpollEvent {
            events: EPOLLIN,
            data: wake_fd as u64,
        };
        let rc = unsafe { epoll_ctl(epfd, EPOLL_CTL_ADD, wake_fd, &raw mut ev) };
        assert_eq!(rc, 0, "failed to add wake_fd to Mach IPC epoll");

        let _ = std::thread::Builder::new()
            .name("macrun-mach-ipc".to_string())
            .spawn(move || reactor_thread_loop(epfd, wake_fd));

        ReactorHandle {
            state: Mutex::new(ReactorState {
                epfd,
                wake_fd,
                listeners: HashMap::new(),
                recv_fds: HashMap::new(),
                retired_fds: Vec::new(),
            }),
        }
    })
}

pub(super) fn reactor_register_listener(lfd: c_int, port: u32) {
    let r = mach_reactor();
    let mut st = r.state.lock().unwrap();
    let mut ev = EpollEvent {
        events: EPOLLIN,
        data: lfd as u64,
    };
    if unsafe { epoll_ctl(st.epfd, EPOLL_CTL_ADD, lfd, &raw mut ev) } == 0 {
        st.listeners.insert(lfd, port);
        wake_reactor(st.wake_fd);
    } else {
        close_fd(lfd);
    }
}

pub(super) fn reactor_register_recv_fd(rfd: c_int, port: u32) {
    let r = mach_reactor();
    let mut st = r.state.lock().unwrap();
    let mut ev = EpollEvent {
        events: EPOLLIN | EPOLLHUP,
        data: rfd as u64,
    };
    if unsafe { epoll_ctl(st.epfd, EPOLL_CTL_ADD, rfd, &raw mut ev) } == 0 {
        st.recv_fds.insert(rfd, port);
        wake_reactor(st.wake_fd);
    } else {
        close_fd(rfd);
    }
}

pub(super) fn reactor_unregister_port(port: u32) {
    let Some(r) = REACTOR.get() else {
        return;
    };
    let mut st = r.state.lock().unwrap();
    let epfd = st.epfd;
    let lfds: Vec<c_int> = st
        .listeners
        .iter()
        .filter_map(|(&fd, &p)| if p == port { Some(fd) } else { None })
        .collect();
    for fd in lfds {
        st.listeners.remove(&fd);
        unsafe { epoll_ctl(epfd, EPOLL_CTL_DEL, fd, core::ptr::null_mut()) };
        st.retired_fds.push(fd);
    }
    let rfds: Vec<c_int> = st
        .recv_fds
        .iter()
        .filter_map(|(&fd, &p)| if p == port { Some(fd) } else { None })
        .collect();
    for fd in rfds {
        st.recv_fds.remove(&fd);
        unsafe { epoll_ctl(epfd, EPOLL_CTL_DEL, fd, core::ptr::null_mut()) };
        st.retired_fds.push(fd);
    }
    wake_reactor(st.wake_fd);
}

pub(super) fn reactor_retire_fd(fd: c_int, is_listener: bool) {
    let retired_recv_port = {
        let r = mach_reactor();
        let mut st = r.state.lock().unwrap();
        if is_listener {
            if st.listeners.remove(&fd).is_some() {
                unsafe { epoll_ctl(st.epfd, EPOLL_CTL_DEL, fd, core::ptr::null_mut()) };
                close_fd(fd);
            }
            None
        } else if let Some(port) = st.recv_fds.remove(&fd) {
            unsafe { epoll_ctl(st.epfd, EPOLL_CTL_DEL, fd, core::ptr::null_mut()) };
            close_fd(fd);
            Some(port)
        } else {
            None
        }
    };
    if let Some(port) = retired_recv_port {
        let g = mach_global();
        let mut space = g.space.lock().unwrap();
        if let Some(entry) = space.ports.get_mut(&port) {
            entry.remote_recv_fds = entry.remote_recv_fds.saturating_sub(1);
            let _ = space.cleanup_if_empty(port);
            g.cvar.notify_all();
        }
    }
}

pub(super) fn reactor_thread_loop(epfd: c_int, wake_fd: c_int) {
    let mut events = [EpollEvent::default(); 64];
    let mut ctrl_buf = [0usize; cmsg_space(256 * 4) / core::mem::size_of::<usize>() + 4];
    let mut data_buf = vec![0u8; 64 * 1024];

    loop {
        let n = unsafe { epoll_wait(epfd, events.as_mut_ptr(), events.len() as c_int, -1) };
        if n < 0 {
            let err = unsafe { *__errno_location() };
            if err == LINUX_EINTR {
                continue;
            }
            break;
        }

        for ev in &events[..n as usize] {
            let fd = ev.data as c_int;
            let ev_flags = ev.events;
            if fd == wake_fd {
                let mut sink = [0u8; 64];
                loop {
                    let r = unsafe {
                        darwin_sys::linux::raw_syscall3(
                            darwin_sys::linux::NR_READ,
                            wake_fd as u64,
                            sink.as_mut_ptr() as u64,
                            sink.len() as u64,
                        )
                    };
                    if r <= 0 {
                        break;
                    }
                }
                continue;
            }

            let (listener_port, recv_port) = {
                let r = mach_reactor();
                let st = r.state.lock().unwrap();
                (st.listeners.get(&fd).copied(), st.recv_fds.get(&fd).copied())
            };

            if let Some(port) = listener_port {
                loop {
                    let conn = unsafe {
                        accept4(
                            fd,
                            core::ptr::null_mut(),
                            core::ptr::null_mut(),
                            SOCK_NONBLOCK | SOCK_CLOEXEC,
                        )
                    };
                    if conn < 0 {
                        let err = unsafe { *__errno_location() };
                        if err == LINUX_EINTR {
                            continue;
                        }
                        break;
                    }
                    let accepted = {
                        let g = mach_global();
                        let mut space = g.space.lock().unwrap();
                        if let Some(entry) = space.ports.get_mut(&port) {
                            entry.remote_recv_fds += 1;
                            true
                        } else {
                            false
                        }
                    };
                    if accepted {
                        reactor_register_recv_fd(conn, port);
                    } else {
                        close_fd(conn);
                    }
                }
                if (ev_flags & (EPOLLERR | EPOLLHUP)) != 0 {
                    reactor_retire_fd(fd, true);
                }
                continue;
            }

            if let Some(port) = recv_port {
                let mut eof = false;
                loop {
                    // Peek packet size so large inline messages never truncate
                    let mut peek_byte = [0u8; 1];
                    let mut peek_iov = Iovec {
                        iov_base: peek_byte.as_mut_ptr() as *mut c_void,
                        iov_len: peek_byte.len(),
                    };
                    let mut peek_hdr = Msghdr {
                        msg_name: core::ptr::null_mut(),
                        msg_namelen: 0,
                        msg_iov: &raw mut peek_iov,
                        msg_iovlen: 1,
                        msg_control: core::ptr::null_mut(),
                        msg_controllen: 0,
                        msg_flags: 0,
                    };
                    let peek_len = unsafe {
                        recvmsg(fd, &raw mut peek_hdr, MSG_PEEK | MSG_TRUNC | MSG_DONTWAIT)
                    };
                    if peek_len < 0 {
                        let err = unsafe { *__errno_location() };
                        if err == LINUX_EINTR {
                            continue;
                        }
                        if err == LINUX_EAGAIN {
                            break;
                        }
                        eof = true;
                        break;
                    }
                    if peek_len == 0 {
                        eof = true;
                        break;
                    }
                    let need = peek_len as usize;
                    if need > data_buf.len() {
                        data_buf.resize(need, 0);
                    }

                    let mut iov = Iovec {
                        iov_base: data_buf.as_mut_ptr() as *mut c_void,
                        iov_len: data_buf.len(),
                    };
                    let mut msg = Msghdr {
                        msg_name: core::ptr::null_mut(),
                        msg_namelen: 0,
                        msg_iov: &raw mut iov,
                        msg_iovlen: 1,
                        msg_control: ctrl_buf.as_mut_ptr() as *mut c_void,
                        msg_controllen: ctrl_buf.len() * core::mem::size_of::<usize>(),
                        msg_flags: 0,
                    };
                    let ret = unsafe { recvmsg(fd, &raw mut msg, MSG_DONTWAIT | MSG_CMSG_CLOEXEC) };
                    if ret < 0 {
                        let err = unsafe { *__errno_location() };
                        if err == LINUX_EINTR {
                            continue;
                        }
                        if err == LINUX_EAGAIN {
                            break;
                        }
                        eof = true;
                        break;
                    }
                    if ret == 0 {
                        eof = true;
                        break;
                    }

                    let mut scm_fds = Vec::new();
                    let ctrl_base = ctrl_buf.as_ptr() as *const u8;
                    let mut off = 0usize;
                    let c_hdr_size = cmsg_align(core::mem::size_of::<Cmsghdr>());
                    while off + c_hdr_size <= msg.msg_controllen {
                        let chdr =
                            unsafe { core::ptr::read_unaligned(ctrl_base.add(off) as *const Cmsghdr) };
                        if chdr.cmsg_len < c_hdr_size || off + chdr.cmsg_len > msg.msg_controllen {
                            break;
                        }
                        if chdr.cmsg_level == SOL_SOCKET && chdr.cmsg_type == SCM_RIGHTS {
                            let n_fds = (chdr.cmsg_len - c_hdr_size) / core::mem::size_of::<c_int>();
                            let data_ptr = unsafe { ctrl_base.add(off + c_hdr_size) };
                            for i in 0..n_fds {
                                let rfd = unsafe {
                                    core::ptr::read_unaligned(data_ptr.add(i * 4) as *const c_int)
                                };
                                scm_fds.push(rfd);
                            }
                        }
                        off += cmsg_align(chdr.cmsg_len);
                    }

                    deliver_wire_frame(port, &data_buf[..ret as usize], &scm_fds);
                }

                if eof || (ev_flags & (EPOLLHUP | EPOLLERR)) != 0 {
                    reactor_retire_fd(fd, false);
                }
            }
        }

        // Safely close any FDs retired by unregister_port once outside recvmsg/accept4
        let to_close = {
            let r = mach_reactor();
            let mut st = r.state.lock().unwrap();
            core::mem::take(&mut st.retired_fds)
        };
        for fd in to_close {
            close_fd(fd);
        }
    }
}

#[derive(Clone)]
pub(super) struct WirePortTransfer {
    pub(super) desc_index: u32,
    pub(super) ool_port_index: u32,
    pub(super) kind: u8,
    pub(super) disposition: u8,
    pub(super) max_prot: u32,
    pub(super) fd_index: i32,
    pub(super) mem_offset: u64,
}

pub(super) enum OutgoingOol {
    Inline { desc_index: u32, bytes: Vec<u8> },
}

pub(super) struct PreparedWireMsg {
    pub(super) sender_pid: u32,
    pub(super) sender_uid: u32,
    pub(super) sender_euid: u32,
    pub(super) sender_gid: u32,
    pub(super) sender_egid: u32,
    pub(super) remote_disp: u32,
    pub(super) local_disp: u32,
    pub(super) has_reply_port: u8,
    pub(super) reply_port_disp: u8,
    pub(super) msg_bytes: Vec<u8>,
    pub(super) port_transfers: Vec<WirePortTransfer>,
    pub(super) ools: Vec<OutgoingOol>,
    pub(super) fds_to_send: Vec<c_int>,
    pub(super) dealloc_ranges: Vec<(u64, u64)>,
    pub(super) new_recv_fds: Vec<(c_int, u32)>,
    pub(super) pending_forwards: Vec<(c_int, u32, Vec<StoredMachMsg>)>,
}

pub(super) fn descriptor_byte_size(desc_type: u8) -> Result<usize, c_int> {
    match desc_type {
        MACH_MSG_PORT_DESCRIPTOR => Ok(12),
        MACH_MSG_OOL_DESCRIPTOR
        | MACH_MSG_OOL_PORTS_DESCRIPTOR
        | MACH_MSG_OOL_VOLATILE_DESCRIPTOR => Ok(16),
        _ => Err(MACH_SEND_INVALID_DATA),
    }
}

pub(super) fn compute_descriptor_offsets(bytes: &[u8]) -> Result<Vec<usize>, c_int> {
    if bytes.len() < 28 {
        return Err(MACH_SEND_INVALID_DATA);
    }
    let desc_count = u32::from_le_bytes(bytes[24..28].try_into().unwrap()) as usize;
    if desc_count > (bytes.len() - 28) / 12 {
        return Err(MACH_SEND_INVALID_DATA);
    }
    let mut offsets = Vec::with_capacity(desc_count);
    let mut off = 28usize;
    for _ in 0..desc_count {
        if off.checked_add(12).is_none_or(|end| end > bytes.len()) {
            return Err(MACH_SEND_INVALID_DATA);
        }
        let desc_type = bytes[off + 11];
        let dlen = descriptor_byte_size(desc_type)?;
        if off.checked_add(dlen).is_none_or(|end| end > bytes.len()) {
            return Err(MACH_SEND_INVALID_DATA);
        }
        offsets.push(off);
        off += dlen;
    }
    Ok(offsets)
}

#[derive(Clone, Copy)]
pub(super) enum SimPortKind {
    Normal,
    MemoryEntryOrFile,
    RemoteSend,
}

#[derive(Clone, Copy)]
pub(super) struct SimPortState {
    pub(super) kind: SimPortKind,
    pub(super) send: u32,
    pub(super) send_once: u32,
    pub(super) receive: u32,
}

pub(super) fn validate_port_transfer_step(
    space: &MachPortSpace,
    sim: &mut HashMap<u32, SimPortState>,
    port: u32,
    disp: u32,
    allow_inproc_dest_copy_on_recv: bool,
) -> Result<(), c_int> {
    if port == MACH_PORT_NULL || port == MACH_PORT_DEAD {
        return Ok(());
    }
    let st = if let Some(existing) = sim.get_mut(&port) {
        existing
    } else {
        let Some(entry) = space.ports.get(&port) else {
            return Err(MACH_SEND_INVALID_DATA);
        };
        let kind = match entry.kind {
            PortKind::Normal => SimPortKind::Normal,
            PortKind::MemoryEntry { .. } | PortKind::FilePort(_) => SimPortKind::MemoryEntryOrFile,
            PortKind::RemoteSend { .. } => SimPortKind::RemoteSend,
            PortKind::PortSet(_) | PortKind::ThreadPort(_) => return Err(MACH_SEND_INVALID_DATA),
        };
        sim.insert(
            port,
            SimPortState {
                kind,
                send: entry.urefs_send,
                send_once: entry.urefs_send_once,
                receive: entry.urefs_receive,
            },
        );
        sim.get_mut(&port).unwrap()
    };

    if allow_inproc_dest_copy_on_recv {
        match disp {
            MACH_MSG_TYPE_MOVE_SEND => {
                if st.send == 0 {
                    return Err(MACH_SEND_INVALID_DEST);
                }
                st.send -= 1;
                return Ok(());
            }
            MACH_MSG_TYPE_MOVE_SEND_ONCE => {
                if st.send_once == 0 {
                    return Err(MACH_SEND_INVALID_DEST);
                }
                st.send_once -= 1;
                return Ok(());
            }
            _ => {
                if st.send == 0 && st.send_once == 0 && st.receive == 0 {
                    return Err(MACH_SEND_INVALID_DEST);
                }
                return Ok(());
            }
        }
    }

    match st.kind {
        SimPortKind::MemoryEntryOrFile => match disp {
            MACH_MSG_TYPE_COPY_SEND | MACH_MSG_TYPE_MAKE_SEND => {
                if st.send == 0 {
                    return Err(MACH_SEND_INVALID_DATA);
                }
            }
            MACH_MSG_TYPE_MOVE_SEND => {
                if st.send == 0 {
                    return Err(MACH_SEND_INVALID_DATA);
                }
                st.send -= 1;
            }
            _ => return Err(MACH_SEND_INVALID_DATA),
        },
        SimPortKind::RemoteSend => match disp {
            MACH_MSG_TYPE_COPY_SEND => {
                if st.send == 0 {
                    return Err(MACH_SEND_INVALID_DATA);
                }
            }
            MACH_MSG_TYPE_MOVE_SEND => {
                if st.send == 0 {
                    return Err(MACH_SEND_INVALID_DATA);
                }
                st.send -= 1;
            }
            MACH_MSG_TYPE_MOVE_SEND_ONCE => {
                if st.send_once == 0 {
                    return Err(MACH_SEND_INVALID_DATA);
                }
                st.send_once -= 1;
            }
            _ => return Err(MACH_SEND_INVALID_DATA),
        },
        SimPortKind::Normal => match disp {
            MACH_MSG_TYPE_MOVE_RECEIVE => {
                if st.receive == 0 {
                    return Err(MACH_SEND_INVALID_DATA);
                }
                st.receive -= 1;
                st.kind = SimPortKind::RemoteSend;
            }
            MACH_MSG_TYPE_MAKE_SEND | MACH_MSG_TYPE_MAKE_SEND_ONCE => {
                if st.receive == 0 {
                    return Err(MACH_SEND_INVALID_DATA);
                }
            }
            MACH_MSG_TYPE_COPY_SEND => {
                if st.send == 0 {
                    return Err(MACH_SEND_INVALID_DATA);
                }
            }
            MACH_MSG_TYPE_MOVE_SEND => {
                if st.send == 0 {
                    return Err(MACH_SEND_INVALID_DATA);
                }
                st.send -= 1;
            }
            MACH_MSG_TYPE_MOVE_SEND_ONCE => {
                if st.send_once == 0 {
                    return Err(MACH_SEND_INVALID_DATA);
                }
                st.send_once -= 1;
            }
            _ => return Err(MACH_SEND_INVALID_DATA),
        },
    }
    Ok(())
}

pub(super) enum ExportSlot {
    ReplyPort,
    PortDesc { desc_index: u32 },
    OolPort { desc_index: u32, ool_port_index: u32 },
}

pub(super) enum StagedPortMutation {
    DecrementSend { port: u32 },
    DecrementSendOnce { port: u32 },
    AddRemoteRecvFd { port: u32 },
    MoveReceiveNormal {
        port: u32,
        send_fd: c_int,
        dup_fwd_fd: Option<c_int>,
    },
}
