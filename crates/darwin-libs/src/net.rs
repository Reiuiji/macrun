//! Darwin <-> Linux networking ABI translation (`addrinfo`, `sockaddr`, sockets, `select`).

use std::collections::{HashMap, HashSet};
use std::ffi::{c_char, c_int, c_void};
use std::sync::{Mutex, OnceLock};

use darwin_abi::errno::linux_to_darwin_errno;

const DARWIN_AF_UNSPEC: c_int = 0;
const DARWIN_AF_UNIX: c_int = 1;
const DARWIN_AF_INET: c_int = 2;
const DARWIN_AF_INET6: c_int = 30;

const LINUX_AF_UNSPEC: c_int = 0;
const LINUX_AF_UNIX: c_int = 1;
const LINUX_AF_INET: c_int = 2;
const LINUX_AF_INET6: c_int = 10;

const DARWIN_SOL_SOCKET: c_int = 0xffff;
const LINUX_SOL_SOCKET: c_int = 1;

const DARWIN_IPPROTO_IP: c_int = 0;
const DARWIN_IPPROTO_IPV6: c_int = 41;

const DARWIN_SO_NOSIGPIPE: c_int = 0x1022;
const DARWIN_SO_ERROR: c_int = 0x1007;
const DARWIN_SO_SNDTIMEO: c_int = 0x1005;
const DARWIN_SO_RCVTIMEO: c_int = 0x1006;

#[repr(C)]
pub struct DarwinAddrInfo {
    pub ai_flags: c_int,
    pub ai_family: c_int,
    pub ai_socktype: c_int,
    pub ai_protocol: c_int,
    pub ai_addrlen: u32,
    pub ai_canonname: *mut c_char,
    pub ai_addr: *mut u8,
    pub ai_next: *mut DarwinAddrInfo,
}

#[repr(C)]
struct LinuxAddrInfo {
    ai_flags: c_int,
    ai_family: c_int,
    ai_socktype: c_int,
    ai_protocol: c_int,
    ai_addrlen: u32,
    ai_addr: *mut u8,
    ai_canonname: *mut c_char,
    ai_next: *mut LinuxAddrInfo,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct DarwinTimeval {
    pub tv_sec: i64,
    pub tv_usec: i32,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct LinuxTimeval {
    tv_sec: i64,
    tv_usec: i64,
}

unsafe extern "C" {
    fn calloc(nmemb: usize, size: usize) -> *mut c_void;
    fn free(ptr: *mut c_void);
    fn strlen(s: *const c_char) -> usize;

    #[link_name = "getaddrinfo"]
    fn host_getaddrinfo(
        node: *const c_char,
        service: *const c_char,
        hints: *const LinuxAddrInfo,
        res: *mut *mut LinuxAddrInfo,
    ) -> c_int;
    #[link_name = "freeaddrinfo"]
    fn host_freeaddrinfo(res: *mut LinuxAddrInfo);
    #[link_name = "getnameinfo"]
    fn host_getnameinfo(
        addr: *const u8,
        addrlen: u32,
        host: *mut c_char,
        hostlen: u32,
        serv: *mut c_char,
        servlen: u32,
        flags: c_int,
    ) -> c_int;
    #[link_name = "socket"]
    fn host_socket(domain: c_int, sock_type: c_int, protocol: c_int) -> c_int;
    #[link_name = "bind"]
    fn host_bind(sockfd: c_int, addr: *const u8, addrlen: u32) -> c_int;
    #[link_name = "connect"]
    fn host_connect(sockfd: c_int, addr: *const u8, addrlen: u32) -> c_int;
    #[link_name = "accept"]
    fn host_accept(sockfd: c_int, addr: *mut u8, addrlen: *mut u32) -> c_int;
    #[link_name = "sendto"]
    fn host_sendto(
        sockfd: c_int,
        buf: *const c_void,
        len: usize,
        flags: c_int,
        dest_addr: *const u8,
        addrlen: u32,
    ) -> isize;
    #[link_name = "recvfrom"]
    fn host_recvfrom(
        sockfd: c_int,
        buf: *mut c_void,
        len: usize,
        flags: c_int,
        src_addr: *mut u8,
        addrlen: *mut u32,
    ) -> isize;
    #[link_name = "getsockname"]
    fn host_getsockname(sockfd: c_int, addr: *mut u8, addrlen: *mut u32) -> c_int;
    #[link_name = "getpeername"]
    fn host_getpeername(sockfd: c_int, addr: *mut u8, addrlen: *mut u32) -> c_int;
    #[link_name = "setsockopt"]
    fn host_setsockopt(
        sockfd: c_int,
        level: c_int,
        optname: c_int,
        optval: *const c_void,
        optlen: u32,
    ) -> c_int;
    #[link_name = "getsockopt"]
    fn host_getsockopt(
        sockfd: c_int,
        level: c_int,
        optname: c_int,
        optval: *mut c_void,
        optlen: *mut u32,
    ) -> c_int;
    #[link_name = "inet_ntop"]
    fn host_inet_ntop(
        af: c_int,
        src: *const c_void,
        dst: *mut c_char,
        size: u32,
    ) -> *const c_char;
    #[link_name = "inet_pton"]
    fn host_inet_pton(af: c_int, src: *const c_char, dst: *mut c_void) -> c_int;
    #[link_name = "select"]
    fn host_select(
        nfds: c_int,
        readfds: *mut c_void,
        writefds: *mut c_void,
        exceptfds: *mut c_void,
        timeout: *mut LinuxTimeval,
    ) -> c_int;
}

#[inline]
pub fn darwin_af_to_linux(af: c_int) -> c_int {
    match af {
        DARWIN_AF_UNSPEC => LINUX_AF_UNSPEC,
        DARWIN_AF_UNIX => LINUX_AF_UNIX,
        DARWIN_AF_INET => LINUX_AF_INET,
        DARWIN_AF_INET6 => LINUX_AF_INET6,
        _ => af,
    }
}

#[inline]
pub fn linux_af_to_darwin(af: c_int) -> c_int {
    match af {
        LINUX_AF_UNSPEC => DARWIN_AF_UNSPEC,
        LINUX_AF_UNIX => DARWIN_AF_UNIX,
        LINUX_AF_INET => DARWIN_AF_INET,
        LINUX_AF_INET6 => DARWIN_AF_INET6,
        _ => af,
    }
}

pub fn darwin_sockaddr_to_linux(src: *const u8, len: u32, dst: &mut [u8; 128]) -> u32 {
    if src.is_null() || len < 2 {
        return 0;
    }
    let n = (len as usize).min(dst.len());
    unsafe {
        core::ptr::copy_nonoverlapping(src, dst.as_mut_ptr(), n);
    }
    let darwin_af = dst[1] as c_int;
    let linux_af = darwin_af_to_linux(darwin_af) as u16;
    dst[0..2].copy_from_slice(&linux_af.to_ne_bytes());
    n as u32
}

pub fn linux_sockaddr_to_darwin(src: *const u8, len: u32, dst: *mut u8, dst_cap: usize) -> u32 {
    if src.is_null() || dst.is_null() || dst_cap == 0 {
        return 0;
    }
    let linux_af = if len >= 2 {
        unsafe { u16::from_ne_bytes([*src, *src.add(1)]) as c_int }
    } else {
        0
    };
    let copy_n = (len as usize).min(dst_cap);
    unsafe {
        core::ptr::copy_nonoverlapping(src, dst, copy_n);
        *dst = len.min(255) as u8;
        if copy_n >= 2 {
            *dst.add(1) = linux_af_to_darwin(linux_af) as u8;
        }
    }
    len
}

fn darwin_ai_flags_to_linux(flags: c_int) -> c_int {
    let mut out = flags & 0x0007; // AI_PASSIVE (1), AI_CANONNAME (2), AI_NUMERICHOST (4)
    if (flags & 0x0100) != 0 {
        out |= 0x0010; // AI_ALL
    }
    if (flags & 0x0400) != 0 {
        out |= 0x0020; // AI_ADDRCONFIG
    }
    if (flags & 0x0800) != 0 {
        out |= 0x0008; // AI_V4MAPPED
    }
    if (flags & 0x1000) != 0 {
        out |= 0x0400; // AI_NUMERICSERV
    }
    out
}

fn darwin_msg_flags_to_linux(flags: c_int) -> c_int {
    let mut out = flags & 0x0007; // MSG_OOB (1), MSG_PEEK (2), MSG_DONTROUTE (4)
    if (flags & 0x40) != 0 {
        out |= 0x0100; // MSG_WAITALL
    }
    if (flags & 0x80) != 0 {
        out |= 0x0040; // MSG_DONTWAIT
    }
    out
}

fn translate_sockopt(level: c_int, optname: c_int) -> (c_int, c_int) {
    if level == DARWIN_SOL_SOCKET {
        let lo = match optname {
            0x0001 => 1,  // SO_DEBUG
            0x0004 => 2,  // SO_REUSEADDR
            0x0008 => 9,  // SO_KEEPALIVE
            0x0010 => 5,  // SO_DONTROUTE
            0x0020 => 6,  // SO_BROADCAST
            0x0080 => 13, // SO_LINGER
            0x0100 => 10, // SO_OOBINLINE
            0x0200 => 15, // SO_REUSEPORT
            0x1001 => 7,  // SO_SNDBUF
            0x1002 => 8,  // SO_RCVBUF
            0x1003 => 19, // SO_SNDLOWAT
            0x1004 => 18, // SO_RCVLOWAT
            0x1005 => 21, // SO_SNDTIMEO
            0x1006 => 20, // SO_RCVTIMEO
            0x1007 => 4,  // SO_ERROR
            0x1008 => 3,  // SO_TYPE
            _ => optname,
        };
        return (LINUX_SOL_SOCKET, lo);
    }
    if level == DARWIN_IPPROTO_IP {
        let lo = match optname {
            1 => 4,   // IP_OPTIONS
            2 => 3,   // IP_HDRINCL
            3 => 1,   // IP_TOS
            4 => 2,   // IP_TTL
            9 => 32,  // IP_MULTICAST_IF
            10 => 33, // IP_MULTICAST_TTL
            11 => 34, // IP_MULTICAST_LOOP
            12 => 35, // IP_ADD_MEMBERSHIP
            13 => 36, // IP_DROP_MEMBERSHIP
            _ => optname,
        };
        return (level, lo);
    }
    if level == DARWIN_IPPROTO_IPV6 {
        let lo = match optname {
            9 => 17,  // IPV6_MULTICAST_IF
            10 => 18, // IPV6_MULTICAST_HOPS
            11 => 19, // IPV6_MULTICAST_LOOP
            12 => 20, // IPV6_JOIN_GROUP
            13 => 21, // IPV6_LEAVE_GROUP
            27 => 26, // IPV6_V6ONLY
            _ => optname,
        };
        return (level, lo);
    }
    (level, optname)
}

pub extern "C" fn darwin_getaddrinfo(
    node: *const c_char,
    service: *const c_char,
    hints: *const DarwinAddrInfo,
    res: *mut *mut DarwinAddrInfo,
) -> c_int {
    if res.is_null() {
        return -1;
    }
    unsafe { *res = core::ptr::null_mut() };

    let linux_hints_val;
    let linux_hints_ptr = if !hints.is_null() {
        let h = unsafe { &*hints };
        linux_hints_val = LinuxAddrInfo {
            ai_flags: darwin_ai_flags_to_linux(h.ai_flags),
            ai_family: darwin_af_to_linux(h.ai_family),
            ai_socktype: h.ai_socktype,
            ai_protocol: h.ai_protocol,
            ai_addrlen: 0,
            ai_addr: core::ptr::null_mut(),
            ai_canonname: core::ptr::null_mut(),
            ai_next: core::ptr::null_mut(),
        };
        (&raw const linux_hints_val)
    } else {
        core::ptr::null()
    };

    let mut host_res: *mut LinuxAddrInfo = core::ptr::null_mut();
    let rc = unsafe { host_getaddrinfo(node, service, linux_hints_ptr, &raw mut host_res) };
    if rc != 0 {
        return rc;
    }

    let mut head: *mut DarwinAddrInfo = core::ptr::null_mut();
    let mut tail_next: *mut *mut DarwinAddrInfo = &raw mut head;

    let mut cur = host_res;
    while !cur.is_null() {
        let l = unsafe { &*cur };
        let d_node = unsafe { calloc(1, core::mem::size_of::<DarwinAddrInfo>()) } as *mut DarwinAddrInfo;
        if d_node.is_null() {
            unsafe {
                host_freeaddrinfo(host_res);
                darwin_freeaddrinfo(head);
            }
            return -10; // EAI_MEMORY
        }

        let d_addr = if !l.ai_addr.is_null() && l.ai_addrlen > 0 {
            let cap = (l.ai_addrlen as usize).max(2);
            let buf = unsafe { calloc(1, cap) } as *mut u8;
            if !buf.is_null() {
                linux_sockaddr_to_darwin(l.ai_addr, l.ai_addrlen, buf, cap);
            }
            buf
        } else {
            core::ptr::null_mut()
        };

        let d_canon = if !l.ai_canonname.is_null() {
            let slen = unsafe { strlen(l.ai_canonname) };
            let buf = unsafe { calloc(1, slen + 1) } as *mut c_char;
            if !buf.is_null() {
                unsafe {
                    core::ptr::copy_nonoverlapping(l.ai_canonname as *const u8, buf as *mut u8, slen + 1);
                }
            }
            buf
        } else {
            core::ptr::null_mut()
        };

        unsafe {
            (*d_node).ai_flags = l.ai_flags;
            (*d_node).ai_family = linux_af_to_darwin(l.ai_family);
            (*d_node).ai_socktype = l.ai_socktype;
            (*d_node).ai_protocol = l.ai_protocol;
            (*d_node).ai_addrlen = l.ai_addrlen;
            (*d_node).ai_canonname = d_canon;
            (*d_node).ai_addr = d_addr;
            (*d_node).ai_next = core::ptr::null_mut();
            *tail_next = d_node;
            tail_next = &raw mut (*d_node).ai_next;
        }
        cur = l.ai_next;
    }

    if !host_res.is_null() {
        unsafe { host_freeaddrinfo(host_res) };
    }
    unsafe { *res = head };
    0
}

pub extern "C" fn darwin_freeaddrinfo(res: *mut DarwinAddrInfo) {
    let mut cur = res;
    while !cur.is_null() {
        unsafe {
            let next = (*cur).ai_next;
            if !(*cur).ai_addr.is_null() {
                free((*cur).ai_addr as *mut c_void);
            }
            if !(*cur).ai_canonname.is_null() {
                free((*cur).ai_canonname as *mut c_void);
            }
            free(cur as *mut c_void);
            cur = next;
        }
    }
}

pub extern "C" fn darwin_getnameinfo(
    sa: *const u8,
    salen: u32,
    host: *mut c_char,
    hostlen: u32,
    serv: *mut c_char,
    servlen: u32,
    flags: c_int,
) -> c_int {
    let mut lbuf = [0u8; 128];
    let llen = darwin_sockaddr_to_linux(sa, salen, &mut lbuf);
    let lptr = if llen > 0 { lbuf.as_ptr() } else { sa };
    unsafe { host_getnameinfo(lptr, llen, host, hostlen, serv, servlen, flags) }
}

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

fn fill_darwin_addr_out(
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

pub extern "C" fn darwin_res_9_ninit(_statp: *mut c_void) -> c_int {
    -1
}

pub extern "C" fn darwin_res_9_noop(_statp: *mut c_void) {}

pub extern "C" fn darwin_res_9_getservers(
    _statp: *mut c_void,
    _set: *mut c_void,
    _cnt: c_int,
) -> c_int {
    0
}

pub extern "C" fn darwin_res_9_setservers(
    _statp: *mut c_void,
    _set: *const c_void,
    _cnt: c_int,
) {
}

pub extern "C" fn darwin_res_9_fail() -> c_int {
    -1
}

static mut DARWIN_RES_STATE: [u8; 1024] = [0u8; 1024];

pub const GSS_S_COMPLETE: u32 = 0;
pub const GSS_S_FAILURE: u32 = 13 << 16;

#[repr(C)]
pub struct GssOidDesc {
    pub length: u32,
    pub elements: *const u8,
}

unsafe impl Sync for GssOidDesc {}

#[repr(C)]
pub struct GssBufferDesc {
    pub length: usize,
    pub value: *mut c_void,
}

static GSS_C_NT_HOSTBASED_SERVICE_OID_BYTES: [u8; 10] =
    [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x12, 0x01, 0x02, 0x01, 0x04];

static GSS_C_NT_HOSTBASED_SERVICE_OID_DESC: GssOidDesc = GssOidDesc {
    length: 10,
    elements: GSS_C_NT_HOSTBASED_SERVICE_OID_BYTES.as_ptr(),
};

fn gss_owned_buffers() -> &'static Mutex<HashSet<usize>> {
    static OWNED: OnceLock<Mutex<HashSet<usize>>> = OnceLock::new();
    OWNED.get_or_init(|| Mutex::new(HashSet::new()))
}

unsafe fn set_minor_zero(minor_status: *mut u32) {
    if !minor_status.is_null() {
        unsafe { *minor_status = 0 };
    }
}

pub extern "C" fn darwin_gss_import_name(
    minor_status: *mut u32,
    _input_name_buffer: *const GssBufferDesc,
    _input_name_type: *const GssOidDesc,
    output_name: *mut *mut c_void,
) -> u32 {
    unsafe { set_minor_zero(minor_status) };
    if !output_name.is_null() {
        unsafe { *output_name = core::ptr::null_mut() };
    }
    GSS_S_FAILURE
}

pub extern "C" fn darwin_gss_acquire_cred(
    minor_status: *mut u32,
    _desired_name: *const c_void,
    _time_req: u32,
    _desired_mechs: *const c_void,
    _cred_usage: c_int,
    output_cred_handle: *mut *mut c_void,
    actual_mechs: *mut *mut c_void,
    time_rec: *mut u32,
) -> u32 {
    unsafe { set_minor_zero(minor_status) };
    if !output_cred_handle.is_null() {
        unsafe { *output_cred_handle = core::ptr::null_mut() };
    }
    if !actual_mechs.is_null() {
        unsafe { *actual_mechs = core::ptr::null_mut() };
    }
    if !time_rec.is_null() {
        unsafe { *time_rec = 0 };
    }
    GSS_S_FAILURE
}

#[allow(clippy::too_many_arguments)]
pub extern "C" fn darwin_gss_init_sec_context(
    minor_status: *mut u32,
    _claimant_cred_handle: *const c_void,
    context_handle: *mut *mut c_void,
    _target_name: *const c_void,
    _mech_type: *const c_void,
    _req_flags: u32,
    _time_req: u32,
    _input_chan_bindings: *const c_void,
    _input_token: *const GssBufferDesc,
    actual_mech_type: *mut *mut c_void,
    output_token: *mut GssBufferDesc,
    ret_flags: *mut u32,
    time_rec: *mut u32,
) -> u32 {
    unsafe { set_minor_zero(minor_status) };
    if !context_handle.is_null() {
        unsafe { *context_handle = core::ptr::null_mut() };
    }
    if !actual_mech_type.is_null() {
        unsafe { *actual_mech_type = core::ptr::null_mut() };
    }
    if !output_token.is_null() {
        unsafe {
            (*output_token).length = 0;
            (*output_token).value = core::ptr::null_mut();
        }
    }
    if !ret_flags.is_null() {
        unsafe { *ret_flags = 0 };
    }
    if !time_rec.is_null() {
        unsafe { *time_rec = 0 };
    }
    GSS_S_FAILURE
}

pub extern "C" fn darwin_gss_delete_sec_context(
    minor_status: *mut u32,
    context_handle: *mut *mut c_void,
    output_token: *mut GssBufferDesc,
) -> u32 {
    unsafe { set_minor_zero(minor_status) };
    if !context_handle.is_null() {
        unsafe { *context_handle = core::ptr::null_mut() };
    }
    if !output_token.is_null() {
        unsafe {
            (*output_token).length = 0;
            (*output_token).value = core::ptr::null_mut();
        }
    }
    GSS_S_COMPLETE
}

pub extern "C" fn darwin_gss_display_status(
    minor_status: *mut u32,
    _status_value: u32,
    _status_type: c_int,
    _mech_type: *const c_void,
    message_context: *mut u32,
    status_string: *mut GssBufferDesc,
) -> u32 {
    unsafe { set_minor_zero(minor_status) };
    if !message_context.is_null() {
        unsafe { *message_context = 0 };
    }
    if !status_string.is_null() {
        let msg = b"GSS unavailable\0";
        let ptr = unsafe { crate::malloc(msg.len()) as *mut u8 };
        if ptr.is_null() {
            unsafe {
                (*status_string).length = 0;
                (*status_string).value = core::ptr::null_mut();
            }
        } else {
            unsafe {
                core::ptr::copy_nonoverlapping(msg.as_ptr(), ptr, msg.len());
                (*status_string).length = msg.len() - 1;
                (*status_string).value = ptr as *mut c_void;
            }
            gss_owned_buffers().lock().unwrap().insert(ptr as usize);
        }
    }
    GSS_S_COMPLETE
}

pub extern "C" fn darwin_gss_release_buffer(
    minor_status: *mut u32,
    buffer: *mut GssBufferDesc,
) -> u32 {
    unsafe { set_minor_zero(minor_status) };
    if !buffer.is_null() {
        let val = unsafe { (*buffer).value };
        if !val.is_null() && gss_owned_buffers().lock().unwrap().remove(&(val as usize)) {
            unsafe { crate::free(val) };
        }
        unsafe {
            (*buffer).length = 0;
            (*buffer).value = core::ptr::null_mut();
        }
    }
    GSS_S_COMPLETE
}

pub extern "C" fn darwin_gss_release_cred(
    minor_status: *mut u32,
    cred_handle: *mut *mut c_void,
) -> u32 {
    unsafe { set_minor_zero(minor_status) };
    if !cred_handle.is_null() {
        unsafe { *cred_handle = core::ptr::null_mut() };
    }
    GSS_S_COMPLETE
}

pub extern "C" fn darwin_gss_release_name(
    minor_status: *mut u32,
    input_name: *mut *mut c_void,
) -> u32 {
    unsafe { set_minor_zero(minor_status) };
    if !input_name.is_null() {
        unsafe { *input_name = core::ptr::null_mut() };
    }
    GSS_S_COMPLETE
}

pub fn register_symbols(s: &mut HashMap<&'static str, usize>) {
    macro_rules! reg {
        ($name:expr, $ptr:expr) => {
            s.insert($name, $ptr as *const () as usize);
        };
    }
    reg!("_getaddrinfo", darwin_getaddrinfo);
    reg!("_freeaddrinfo", darwin_freeaddrinfo);
    reg!("_getnameinfo", darwin_getnameinfo);
    reg!("_socket", darwin_socket);
    reg!("_bind", darwin_bind);
    reg!("_connect", darwin_connect);
    reg!("_accept", darwin_accept);
    reg!("_sendto", darwin_sendto);
    reg!("_recvfrom", darwin_recvfrom);
    reg!("_getsockname", darwin_getsockname);
    reg!("_getpeername", darwin_getpeername);
    reg!("_setsockopt", darwin_setsockopt);
    reg!("_getsockopt", darwin_getsockopt);
    reg!("_inet_ntop", darwin_inet_ntop);
    reg!("_inet_pton", darwin_inet_pton);
    reg!("_select", darwin_select);
    reg!("_res_9_ninit", darwin_res_9_ninit);
    reg!("_res_9_nclose", darwin_res_9_noop);
    reg!("_res_9_ndestroy", darwin_res_9_noop);
    reg!("_res_9_getservers", darwin_res_9_getservers);
    reg!("_res_9_setservers", darwin_res_9_setservers);
    reg!("_res_9_dn_expand", darwin_res_9_fail);
    reg!("_res_9_nmkquery", darwin_res_9_fail);
    reg!("_res_9_nsend", darwin_res_9_fail);
    reg!("__res", &raw mut DARWIN_RES_STATE);
    reg!(
        "___gss_c_nt_hostbased_service_oid_desc",
        &raw const GSS_C_NT_HOSTBASED_SERVICE_OID_DESC
    );
    reg!("_gss_acquire_cred", darwin_gss_acquire_cred);
    reg!("_gss_delete_sec_context", darwin_gss_delete_sec_context);
    reg!("_gss_display_status", darwin_gss_display_status);
    reg!("_gss_import_name", darwin_gss_import_name);
    reg!("_gss_init_sec_context", darwin_gss_init_sec_context);
    reg!("_gss_release_buffer", darwin_gss_release_buffer);
    reg!("_gss_release_cred", darwin_gss_release_cred);
    reg!("_gss_release_name", darwin_gss_release_name);
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::mem::offset_of;
    use std::ffi::CString;

    #[test]
    fn addrinfo_struct_field_offsets_match_darwin_and_linux() {
        assert_eq!(offset_of!(DarwinAddrInfo, ai_canonname), 0x18);
        assert_eq!(offset_of!(DarwinAddrInfo, ai_addr), 0x20);
        assert_eq!(offset_of!(DarwinAddrInfo, ai_next), 0x28);
        assert_eq!(offset_of!(LinuxAddrInfo, ai_addr), 0x18);
        assert_eq!(offset_of!(LinuxAddrInfo, ai_canonname), 0x20);
        assert_eq!(offset_of!(LinuxAddrInfo, ai_next), 0x28);
    }

    #[test]
    fn getaddrinfo_returns_darwin_layout_and_sockaddr() {
        let host = CString::new("127.0.0.1").unwrap();
        let hints = DarwinAddrInfo {
            ai_flags: 0x0004, // AI_NUMERICHOST
            ai_family: DARWIN_AF_INET,
            ai_socktype: 1,
            ai_protocol: 0,
            ai_addrlen: 0,
            ai_canonname: core::ptr::null_mut(),
            ai_addr: core::ptr::null_mut(),
            ai_next: core::ptr::null_mut(),
        };
        let mut res: *mut DarwinAddrInfo = core::ptr::null_mut();
        let rc = darwin_getaddrinfo(
            host.as_ptr(),
            core::ptr::null(),
            &raw const hints,
            &raw mut res,
        );
        assert_eq!(rc, 0);
        assert!(!res.is_null());

        let node = unsafe { &*res };
        // Verify ai_addr is at +0x20 and points to a valid Darwin sockaddr_in
        let ai_addr_at_20 = unsafe { *((res as *const u8).add(0x20) as *const *const u8) };
        assert_eq!(ai_addr_at_20, node.ai_addr);
        assert!(!node.ai_addr.is_null());
        assert_eq!(node.ai_addrlen, 16);
        let sa = unsafe { core::slice::from_raw_parts(node.ai_addr, 16) };
        assert_eq!(sa[0], 16); // sin_len
        assert_eq!(sa[1], DARWIN_AF_INET as u8); // sin_family
        assert_eq!(&sa[4..8], &[127, 0, 0, 1]);

        darwin_freeaddrinfo(res);
    }

    #[test]
    fn sockaddr_roundtrip_inet_and_inet6() {
        // AF_INET6: Darwin 30 <-> Linux 10
        let mut darwin_v6 = [0u8; 28];
        darwin_v6[0] = 28;
        darwin_v6[1] = DARWIN_AF_INET6 as u8;
        darwin_v6[2] = 0x26; // port high byte
        darwin_v6[3] = 0xb6; // port low byte
        darwin_v6[23] = 1; // ::1

        let mut linux_buf = [0u8; 128];
        let llen = darwin_sockaddr_to_linux(darwin_v6.as_ptr(), 28, &mut linux_buf);
        assert_eq!(llen, 28);
        assert_eq!(u16::from_ne_bytes([linux_buf[0], linux_buf[1]]) as c_int, LINUX_AF_INET6);
        assert_eq!(linux_buf[2], 0x26);
        assert_eq!(linux_buf[3], 0xb6);
        assert_eq!(linux_buf[23], 1);

        let mut back = [0u8; 28];
        let out_len = linux_sockaddr_to_darwin(linux_buf.as_ptr(), 28, back.as_mut_ptr(), 28);
        assert_eq!(out_len, 28);
        assert_eq!(back, darwin_v6);

        // AF_INET roundtrip
        let mut darwin_v4 = [0u8; 16];
        darwin_v4[0] = 16;
        darwin_v4[1] = DARWIN_AF_INET as u8;
        darwin_v4[4..8].copy_from_slice(&[192, 168, 10, 240]);
        let llen4 = darwin_sockaddr_to_linux(darwin_v4.as_ptr(), 16, &mut linux_buf);
        assert_eq!(llen4, 16);
        assert_eq!(u16::from_ne_bytes([linux_buf[0], linux_buf[1]]) as c_int, LINUX_AF_INET);
        let mut back4 = [0u8; 16];
        let out4 = linux_sockaddr_to_darwin(linux_buf.as_ptr(), 16, back4.as_mut_ptr(), 16);
        assert_eq!(out4, 16);
        assert_eq!(back4, darwin_v4);
    }
}
