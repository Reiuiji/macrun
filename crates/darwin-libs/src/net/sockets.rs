use super::*;

pub extern "C" fn darwin_socket(domain: c_int, sock_type: c_int, protocol: c_int) -> c_int {
    let rc = unsafe { host_socket(darwin_af_to_linux(domain), sock_type, protocol) };
    if rc < 0 {
        crate::sync_errno_from_host();
    }
    rc
}

pub extern "C" fn darwin_bind(sockfd: c_int, addr: *const u8, addrlen: u32) -> c_int {
    let mut lbuf = [0u8; 128];
    let llen = darwin_sockaddr_to_linux(addr, addrlen, &mut lbuf);
    let rc = if llen > 0 {
        unsafe { host_bind(sockfd, lbuf.as_ptr(), llen) }
    } else {
        unsafe { host_bind(sockfd, addr, addrlen) }
    };
    if rc < 0 {
        crate::sync_errno_from_host();
    }
    rc
}

pub extern "C" fn darwin_connect(sockfd: c_int, addr: *const u8, addrlen: u32) -> c_int {
    let mut lbuf = [0u8; 128];
    let llen = darwin_sockaddr_to_linux(addr, addrlen, &mut lbuf);
    let rc = if llen > 0 {
        unsafe { host_connect(sockfd, lbuf.as_ptr(), llen) }
    } else {
        unsafe { host_connect(sockfd, addr, addrlen) }
    };
    if rc < 0 {
        crate::sync_errno_from_host();
    }
    rc
}

pub(super) fn fill_darwin_addr_out(
    lbuf: &[u8; 128],
    llen: u32,
    addr: *mut u8,
    addrlen: *mut u32,
) {
    if !addr.is_null() && !addrlen.is_null() {
        let cap = unsafe { *addrlen } as usize;
        let full_len = linux_sockaddr_to_darwin(lbuf.as_ptr(), llen, addr, cap);
        unsafe { *addrlen = full_len };
    } else if !addrlen.is_null() {
        unsafe { *addrlen = llen };
    }
}

pub extern "C" fn darwin_accept(sockfd: c_int, addr: *mut u8, addrlen: *mut u32) -> c_int {
    let mut lbuf = [0u8; 128];
    let mut llen: u32 = lbuf.len() as u32;
    let (aptr, lenptr) = if !addr.is_null() && !addrlen.is_null() {
        (lbuf.as_mut_ptr(), &raw mut llen)
    } else {
        (core::ptr::null_mut(), core::ptr::null_mut())
    };
    let rc = unsafe { host_accept(sockfd, aptr, lenptr) };
    if rc < 0 {
        crate::sync_errno_from_host();
        return rc;
    }
    if !aptr.is_null() {
        fill_darwin_addr_out(&lbuf, llen, addr, addrlen);
    }
    rc
}

pub extern "C" fn darwin_getsockname(sockfd: c_int, addr: *mut u8, addrlen: *mut u32) -> c_int {
    let mut lbuf = [0u8; 128];
    let mut llen: u32 = lbuf.len() as u32;
    let rc = unsafe { host_getsockname(sockfd, lbuf.as_mut_ptr(), &raw mut llen) };
    if rc < 0 {
        crate::sync_errno_from_host();
        return rc;
    }
    fill_darwin_addr_out(&lbuf, llen, addr, addrlen);
    rc
}

pub extern "C" fn darwin_getpeername(sockfd: c_int, addr: *mut u8, addrlen: *mut u32) -> c_int {
    let mut lbuf = [0u8; 128];
    let mut llen: u32 = lbuf.len() as u32;
    let rc = unsafe { host_getpeername(sockfd, lbuf.as_mut_ptr(), &raw mut llen) };
    if rc < 0 {
        crate::sync_errno_from_host();
        return rc;
    }
    fill_darwin_addr_out(&lbuf, llen, addr, addrlen);
    rc
}

pub extern "C" fn darwin_sendto(
    sockfd: c_int,
    buf: *const c_void,
    len: usize,
    flags: c_int,
    dest_addr: *const u8,
    addrlen: u32,
) -> isize {
    let lflags = darwin_msg_flags_to_linux(flags);
    let mut lbuf = [0u8; 128];
    let rc = if !dest_addr.is_null() && addrlen > 0 {
        let llen = darwin_sockaddr_to_linux(dest_addr, addrlen, &mut lbuf);
        unsafe { host_sendto(sockfd, buf, len, lflags, lbuf.as_ptr(), llen) }
    } else {
        unsafe { host_sendto(sockfd, buf, len, lflags, dest_addr, addrlen) }
    };
    if rc < 0 {
        crate::sync_errno_from_host();
    }
    rc
}

pub extern "C" fn darwin_recvfrom(
    sockfd: c_int,
    buf: *mut c_void,
    len: usize,
    flags: c_int,
    src_addr: *mut u8,
    addrlen: *mut u32,
) -> isize {
    let lflags = darwin_msg_flags_to_linux(flags);
    let mut lbuf = [0u8; 128];
    let mut llen: u32 = lbuf.len() as u32;
    let (aptr, lenptr) = if !src_addr.is_null() && !addrlen.is_null() {
        (lbuf.as_mut_ptr(), &raw mut llen)
    } else {
        (core::ptr::null_mut(), core::ptr::null_mut())
    };
    let rc = unsafe { host_recvfrom(sockfd, buf, len, lflags, aptr, lenptr) };
    if rc < 0 {
        crate::sync_errno_from_host();
        return rc;
    }
    if !aptr.is_null() {
        fill_darwin_addr_out(&lbuf, llen, src_addr, addrlen);
    }
    rc
}

pub extern "C" fn darwin_send(
    sockfd: c_int,
    buf: *const c_void,
    len: usize,
    flags: c_int,
) -> isize {
    darwin_sendto(sockfd, buf, len, flags, core::ptr::null(), 0)
}

pub extern "C" fn darwin_recv(
    sockfd: c_int,
    buf: *mut c_void,
    len: usize,
    flags: c_int,
) -> isize {
    darwin_recvfrom(
        sockfd,
        buf,
        len,
        flags,
        core::ptr::null_mut(),
        core::ptr::null_mut(),
    )
}

pub extern "C" fn darwin_listen(sockfd: c_int, backlog: c_int) -> c_int {
    let rc = unsafe { host_listen(sockfd, backlog) };
    if rc < 0 {
        crate::sync_errno_from_host();
    }
    rc
}

pub extern "C" fn darwin_shutdown(sockfd: c_int, how: c_int) -> c_int {
    let rc = unsafe { host_shutdown(sockfd, how) };
    if rc < 0 {
        crate::sync_errno_from_host();
    }
    rc
}

#[inline]
pub(super) fn darwin_poll_events_to_linux(d: i16) -> i16 {
    let mut out = d & 0x00ff;
    if (d & 0x0100) != 0 {
        out |= 0x0200; // Darwin POLLWRBAND (0x0100) -> Linux POLLWRBAND (0x0200)
    }
    if (d & 0x0004) != 0 {
        out |= 0x0100; // Darwin POLLOUT/POLLWRNORM (0x0004) -> also Linux POLLWRNORM (0x0100)
    }
    out
}

#[inline]
pub(super) fn linux_poll_revents_to_darwin(l: i16) -> i16 {
    let mut out = l & 0x00ff;
    if (l & 0x0100) != 0 {
        out |= 0x0004; // Linux POLLWRNORM (0x0100) -> Darwin POLLOUT/POLLWRNORM (0x0004)
    }
    if (l & 0x0200) != 0 {
        out |= 0x0100; // Linux POLLWRBAND (0x0200) -> Darwin POLLWRBAND (0x0100)
    }
    out
}

pub extern "C" fn darwin_poll(fds: *mut DarwinPollFd, nfds: u32, timeout: c_int) -> c_int {
    if nfds == 0 {
        let rc = unsafe { host_poll(core::ptr::null_mut(), 0, timeout) };
        if rc < 0 {
            crate::sync_errno_from_host();
        }
        return rc;
    }
    let mut rlim = crate::LinuxRlimit::default();
    let rlim_cur = if unsafe { crate::getrlimit(7, &raw mut rlim) } == 0 {
        rlim.rlim_cur
    } else {
        1_048_576
    };
    let max_nfds = rlim_cur.min(1_048_576);
    if (nfds as u64) > max_nfds {
        crate::set_darwin_errno(darwin_abi::errno::DARWIN_EINVAL);
        return -1;
    }
    if fds.is_null() {
        crate::set_darwin_errno(darwin_abi::errno::DARWIN_EFAULT);
        return -1;
    }

    let count = nfds as usize;
    let caller_fds = unsafe { core::slice::from_raw_parts_mut(fds, count) };
    let mut scratch: Vec<LinuxPollFd> = Vec::with_capacity(count);
    for f in caller_fds.iter() {
        scratch.push(LinuxPollFd {
            fd: f.fd,
            events: darwin_poll_events_to_linux(f.events),
            revents: 0,
        });
    }

    let rc = unsafe {
        host_poll(
            scratch.as_mut_ptr() as *mut c_void,
            nfds as c_ulong,
            timeout,
        )
    };
    if rc < 0 {
        crate::sync_errno_from_host();
        return rc;
    }
    for (dst, src) in caller_fds.iter_mut().zip(scratch.iter()) {
        dst.revents = linux_poll_revents_to_darwin(src.revents);
    }
    rc
}

pub extern "C" fn darwin_setsockopt(
    sockfd: c_int,
    level: c_int,
    optname: c_int,
    optval: *const c_void,
    optlen: u32,
) -> c_int {
    if level == DARWIN_SOL_SOCKET && optname == DARWIN_SO_NOSIGPIPE {
        return 0;
    }
    let (llevel, lopt) = translate_sockopt(level, optname);
    if level == DARWIN_SOL_SOCKET
        && (optname == DARWIN_SO_SNDTIMEO || optname == DARWIN_SO_RCVTIMEO)
        && !optval.is_null()
        && optlen as usize >= core::mem::size_of::<DarwinTimeval>()
    {
        let dtv = unsafe { *(optval as *const DarwinTimeval) };
        let ltv = LinuxTimeval {
            tv_sec: dtv.tv_sec,
            tv_usec: dtv.tv_usec as i64,
        };
        let rc = unsafe {
            host_setsockopt(
                sockfd,
                llevel,
                lopt,
                (&raw const ltv) as *const c_void,
                core::mem::size_of::<LinuxTimeval>() as u32,
            )
        };
        if rc < 0 {
            crate::sync_errno_from_host();
        }
        return rc;
    }
    let rc = unsafe { host_setsockopt(sockfd, llevel, lopt, optval, optlen) };
    if rc < 0 {
        crate::sync_errno_from_host();
    }
    rc
}

pub extern "C" fn darwin_getsockopt(
    sockfd: c_int,
    level: c_int,
    optname: c_int,
    optval: *mut c_void,
    optlen: *mut u32,
) -> c_int {
    if level == DARWIN_SOL_SOCKET && optname == DARWIN_SO_NOSIGPIPE {
        if !optval.is_null() && !optlen.is_null() && unsafe { *optlen } >= 4 {
            unsafe {
                *(optval as *mut c_int) = 1;
                *optlen = 4;
            }
        }
        return 0;
    }
    let (llevel, lopt) = translate_sockopt(level, optname);
    if level == DARWIN_SOL_SOCKET
        && (optname == DARWIN_SO_SNDTIMEO || optname == DARWIN_SO_RCVTIMEO)
        && !optval.is_null()
        && !optlen.is_null()
    {
        let mut ltv = LinuxTimeval {
            tv_sec: 0,
            tv_usec: 0,
        };
        let mut lsz = core::mem::size_of::<LinuxTimeval>() as u32;
        let rc = unsafe {
            host_getsockopt(
                sockfd,
                llevel,
                lopt,
                (&raw mut ltv) as *mut c_void,
                &raw mut lsz,
            )
        };
        if rc < 0 {
            crate::sync_errno_from_host();
            return rc;
        }
        if unsafe { *optlen } as usize >= core::mem::size_of::<DarwinTimeval>() {
            unsafe {
                *(optval as *mut DarwinTimeval) = DarwinTimeval {
                    tv_sec: ltv.tv_sec,
                    tv_usec: ltv.tv_usec as i32,
                };
                *optlen = core::mem::size_of::<DarwinTimeval>() as u32;
            }
        }
        return rc;
    }
    let rc = unsafe { host_getsockopt(sockfd, llevel, lopt, optval, optlen) };
    if rc < 0 {
        crate::sync_errno_from_host();
        return rc;
    }
    if level == DARWIN_SOL_SOCKET
        && optname == DARWIN_SO_ERROR
        && !optval.is_null()
        && !optlen.is_null()
        && unsafe { *optlen } >= 4
    {
        unsafe {
            let err = *(optval as *const c_int);
            if err != 0 {
                *(optval as *mut c_int) = linux_to_darwin_errno(err);
            }
        }
    }
    rc
}

pub extern "C" fn darwin_inet_ntop(
    af: c_int,
    src: *const c_void,
    dst: *mut c_char,
    size: u32,
) -> *const c_char {
    let p = unsafe { host_inet_ntop(darwin_af_to_linux(af), src, dst, size) };
    if p.is_null() {
        crate::sync_errno_from_host();
    }
    p
}

pub extern "C" fn darwin_inet_pton(af: c_int, src: *const c_char, dst: *mut c_void) -> c_int {
    let rc = unsafe { host_inet_pton(darwin_af_to_linux(af), src, dst) };
    if rc < 0 {
        crate::sync_errno_from_host();
    }
    rc
}

pub extern "C" fn darwin_select(
    nfds: c_int,
    readfds: *mut c_void,
    writefds: *mut c_void,
    exceptfds: *mut c_void,
    timeout: *mut DarwinTimeval,
) -> c_int {
    let mut ltv;
    let lptr = if !timeout.is_null() {
        let dtv = unsafe { *timeout };
        ltv = LinuxTimeval {
            tv_sec: dtv.tv_sec,
            tv_usec: dtv.tv_usec as i64,
        };
        &raw mut ltv
    } else {
        core::ptr::null_mut()
    };
    let rc = unsafe { host_select(nfds, readfds, writefds, exceptfds, lptr) };
    if rc < 0 {
        crate::sync_errno_from_host();
    }
    rc
}

#[inline]
pub fn linux_iff_to_darwin(flags: u32) -> u32 {
    let mut out = 0u32;
    if (flags & 0x1) != 0 {
        out |= DARWIN_IFF_UP;
    }
    if (flags & 0x2) != 0 {
        out |= DARWIN_IFF_BROADCAST;
    }
    if (flags & 0x4) != 0 {
        out |= DARWIN_IFF_DEBUG;
    }
    if (flags & 0x8) != 0 {
        out |= DARWIN_IFF_LOOPBACK;
    }
    if (flags & 0x10) != 0 {
        out |= DARWIN_IFF_POINTOPOINT;
    }
    if (flags & 0x40) != 0 {
        out |= DARWIN_IFF_RUNNING;
    }
    if (flags & 0x80) != 0 {
        out |= DARWIN_IFF_NOARP;
    }
    if (flags & 0x100) != 0 {
        out |= DARWIN_IFF_PROMISC;
    }
    if (flags & 0x200) != 0 {
        out |= DARWIN_IFF_ALLMULTI;
    }
    if (flags & 0x1000) != 0 {
        out |= DARWIN_IFF_MULTICAST;
    }
    out
}
