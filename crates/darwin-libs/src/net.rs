//! Darwin <-> Linux networking ABI translation (`addrinfo`, `sockaddr`, sockets, `select`).

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::ffi::{CStr, c_char, c_int, c_ulong, c_void};
use std::sync::{Mutex, OnceLock};

use darwin_abi::errno::linux_to_darwin_errno;

const DARWIN_AF_UNSPEC: c_int = 0;
const DARWIN_AF_UNIX: c_int = 1;
const DARWIN_AF_INET: c_int = 2;
const DARWIN_AF_LINK: u8 = 18;
const DARWIN_AF_INET6: c_int = 30;

const LINUX_AF_UNSPEC: c_int = 0;
const LINUX_AF_UNIX: c_int = 1;
const LINUX_AF_INET: c_int = 2;
const LINUX_AF_INET6: c_int = 10;
const LINUX_AF_PACKET: u16 = 17;

pub const DARWIN_IFF_UP: u32 = 0x1;
pub const DARWIN_IFF_BROADCAST: u32 = 0x2;
pub const DARWIN_IFF_DEBUG: u32 = 0x4;
pub const DARWIN_IFF_LOOPBACK: u32 = 0x8;
pub const DARWIN_IFF_POINTOPOINT: u32 = 0x10;
pub const DARWIN_IFF_RUNNING: u32 = 0x40;
pub const DARWIN_IFF_NOARP: u32 = 0x80;
pub const DARWIN_IFF_PROMISC: u32 = 0x100;
pub const DARWIN_IFF_ALLMULTI: u32 = 0x200;
pub const DARWIN_IFF_MULTICAST: u32 = 0x8000;

const DARWIN_SOL_SOCKET: c_int = 0xffff;
const LINUX_SOL_SOCKET: c_int = 1;

const DARWIN_IPPROTO_IP: c_int = 0;
const DARWIN_IPPROTO_TCP: c_int = 6;
const DARWIN_IPPROTO_IPV6: c_int = 41;

const DARWIN_SO_NOSIGPIPE: c_int = 0x1022;
const DARWIN_SO_ERROR: c_int = 0x1007;
const DARWIN_SO_SNDTIMEO: c_int = 0x1005;
const DARWIN_SO_RCVTIMEO: c_int = 0x1006;

const DARWIN_AI_CANONNAME: c_int = 0x0002;
const DARWIN_AI_NUMERICHOST: c_int = 0x0004;
const DARWIN_AI_ALL: c_int = 0x0100;
const DARWIN_AI_V4MAPPED: c_int = 0x0800;
const DARWIN_AI_NUMERICSERV: c_int = 0x1000;

const DARWIN_NI_NOFQDN: c_int = 0x01;
const DARWIN_NI_NUMERICHOST: c_int = 0x02;
const DARWIN_NI_NAMEREQD: c_int = 0x04;
const DARWIN_NI_NUMERICSERV: c_int = 0x08;
const DARWIN_NI_DGRAM: c_int = 0x10;

const LINUX_EAI_NONAME: c_int = -2;
const LINUX_EAI_FAMILY: c_int = -6;
const LINUX_EAI_SERVICE: c_int = -8;
const LINUX_EAI_MEMORY: c_int = -10;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct DarwinPollFd {
    pub fd: c_int,
    pub events: i16,
    pub revents: i16,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct LinuxPollFd {
    fd: c_int,
    events: i16,
    revents: i16,
}

#[repr(C)]
struct LinuxServent {
    s_name: *mut c_char,
    s_aliases: *mut *mut c_char,
    s_port: c_int,
    s_proto: *mut c_char,
}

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

#[repr(C)]
pub struct LinuxIfAddrs {
    pub ifa_next: *mut LinuxIfAddrs,
    pub ifa_name: *mut c_char,
    pub ifa_flags: u32,
    pub _pad0: u32,
    pub ifa_addr: *mut u8,
    pub ifa_netmask: *mut u8,
    pub ifa_ifu: *mut u8,
    pub ifa_data: *mut c_void,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct LinuxSockaddrLl {
    pub sll_family: u16,
    pub sll_protocol: u16,
    pub sll_ifindex: c_int,
    pub sll_hatype: u16,
    pub sll_pkttype: u8,
    pub sll_halen: u8,
    pub sll_addr: [u8; 8],
}

#[repr(C)]
pub struct LinuxHostent {
    pub h_name: *mut c_char,
    pub h_aliases: *mut *mut c_char,
    pub h_addrtype: c_int,
    pub h_length: c_int,
    pub h_addr_list: *mut *mut c_char,
}

#[repr(C)]
pub struct DarwinIfAddrs {
    pub ifa_next: *mut DarwinIfAddrs,
    pub ifa_name: *mut c_char,
    pub ifa_flags: u32,
    pub _pad0: u32,
    pub ifa_addr: *mut u8,
    pub ifa_netmask: *mut u8,
    pub ifa_dstaddr: *mut u8,
    pub ifa_data: *mut c_void,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct DarwinSockaddrDl {
    pub sdl_len: u8,
    pub sdl_family: u8,
    pub sdl_index: u16,
    pub sdl_type: u8,
    pub sdl_nlen: u8,
    pub sdl_alen: u8,
    pub sdl_slen: u8,
    pub sdl_data: [u8; 46],
}

#[repr(C)]
pub struct DarwinHostent {
    pub h_name: *mut c_char,
    pub h_aliases: *mut *mut c_char,
    pub h_addrtype: c_int,
    pub h_length: c_int,
    pub h_addr_list: *mut *mut c_char,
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
    #[link_name = "getifaddrs"]
    fn host_getifaddrs(ifap: *mut *mut LinuxIfAddrs) -> c_int;
    #[link_name = "freeifaddrs"]
    fn host_freeifaddrs(ifa: *mut LinuxIfAddrs);
    #[link_name = "if_nametoindex"]
    fn host_if_nametoindex(ifname: *const c_char) -> u32;
    #[link_name = "if_indextoname"]
    fn host_if_indextoname(ifindex: u32, ifname: *mut c_char) -> *mut c_char;
    #[link_name = "gethostbyname_r"]
    fn host_gethostbyname_r(
        name: *const c_char,
        ret: *mut LinuxHostent,
        buf: *mut c_char,
        buflen: usize,
        result: *mut *mut LinuxHostent,
        h_errnop: *mut c_int,
    ) -> c_int;
    #[link_name = "inet_addr"]
    fn host_inet_addr(cp: *const c_char) -> u32;
    #[link_name = "listen"]
    fn host_listen(sockfd: c_int, backlog: c_int) -> c_int;
    #[link_name = "shutdown"]
    fn host_shutdown(sockfd: c_int, how: c_int) -> c_int;
    #[link_name = "poll"]
    fn host_poll(fds: *mut c_void, nfds: c_ulong, timeout: c_int) -> c_int;
    #[link_name = "getservbyname_r"]
    fn host_getservbyname_r(
        name: *const c_char,
        proto: *const c_char,
        result_buf: *mut LinuxServent,
        buf: *mut c_char,
        buflen: usize,
        result: *mut *mut LinuxServent,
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

pub fn darwin_msg_flags_to_linux(flags: c_int) -> c_int {
    let mut out = flags & 0x0007; // MSG_OOB (1), MSG_PEEK (2), MSG_DONTROUTE (4)
    if (flags & 0x0008) != 0 {
        out |= 0x0080; // MSG_EOR
    }
    if (flags & 0x0010) != 0 {
        out |= 0x0020; // MSG_TRUNC
    }
    if (flags & 0x0020) != 0 {
        out |= 0x0008; // MSG_CTRUNC
    }
    if (flags & 0x0040) != 0 {
        out |= 0x0100; // MSG_WAITALL
    }
    if (flags & 0x0080) != 0 {
        out |= 0x0040; // MSG_DONTWAIT
    }
    if (flags & 0x80000) != 0 {
        out |= 0x4000; // MSG_NOSIGNAL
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
    if level == DARWIN_IPPROTO_TCP {
        let lo = match optname {
            0x01 => 1,  // TCP_NODELAY
            0x10 => 4,  // Darwin TCP_KEEPALIVE -> Linux TCP_KEEPIDLE
            0x101 => 5, // Darwin TCP_KEEPINTVL -> Linux TCP_KEEPINTVL
            0x102 => 6, // Darwin TCP_KEEPCNT -> Linux TCP_KEEPCNT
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

fn is_mdns_local_host(node: &str) -> bool {
    let norm = node.trim().trim_end_matches('.').to_ascii_lowercase();
    norm.ends_with(".local") && norm.len() > ".local".len()
}

fn parse_service_port(
    service: *const c_char,
    ai_flags: c_int,
    socktype: c_int,
    protocol: c_int,
) -> Result<u16, c_int> {
    if service.is_null() {
        return Ok(0);
    }
    let Ok(svc_str) = unsafe { CStr::from_ptr(service) }.to_str() else {
        return Err(LINUX_EAI_NONAME);
    };
    if (ai_flags & DARWIN_AI_NUMERICSERV) != 0 {
        return svc_str.parse::<u16>().map_err(|_| LINUX_EAI_NONAME);
    }
    if svc_str.is_empty() {
        return Ok(0);
    }
    if let Ok(p) = svc_str.parse::<u16>() {
        return Ok(p);
    }
    match svc_str.to_ascii_lowercase().as_str() {
        "http" | "www" | "www-http" => return Ok(80),
        "https" => return Ok(443),
        "ws" => return Ok(80),
        "wss" => return Ok(443),
        "ftp" => return Ok(21),
        "ssh" => return Ok(22),
        "telnet" => return Ok(23),
        "smtp" => return Ok(25),
        "domain" => return Ok(53),
        "mdns" => return Ok(5353),
        _ => {}
    }
    let proto_ptr = if socktype == 1 || protocol == DARWIN_IPPROTO_TCP {
        c"tcp".as_ptr()
    } else if socktype == 2 || protocol == 17 {
        c"udp".as_ptr()
    } else {
        core::ptr::null()
    };
    let mut se = LinuxServent {
        s_name: core::ptr::null_mut(),
        s_aliases: core::ptr::null_mut(),
        s_port: 0,
        s_proto: core::ptr::null_mut(),
    };
    let mut scratch = [0u8; 512];
    let mut result: *mut LinuxServent = core::ptr::null_mut();
    let rc = unsafe {
        host_getservbyname_r(
            service,
            proto_ptr,
            &raw mut se,
            scratch.as_mut_ptr() as *mut c_char,
            scratch.len(),
            &raw mut result,
        )
    };
    if rc == 0 && !result.is_null() {
        let port_be = unsafe { (*result).s_port } as u16;
        return Ok(u16::from_be(port_be));
    }
    Err(LINUX_EAI_SERVICE)
}

#[allow(clippy::too_many_arguments)]
fn build_mdns_addrinfo_list(
    node_str: &str,
    ai_flags: c_int,
    req_socktype: c_int,
    req_protocol: c_int,
    port: u16,
    v4s: &[[u8; 4]],
    v6s: &[[u8; 16]],
    res: *mut *mut DarwinAddrInfo,
) -> c_int {
    let mut sock_protos: [(c_int, c_int); 2] = [(0, 0); 2];
    let sp_count = if req_socktype == 0 {
        if req_protocol == DARWIN_IPPROTO_TCP {
            sock_protos[0] = (1, DARWIN_IPPROTO_TCP);
            1
        } else if req_protocol == 17 {
            sock_protos[0] = (2, 17);
            1
        } else if req_protocol == 0 {
            sock_protos[0] = (1, DARWIN_IPPROTO_TCP);
            sock_protos[1] = (2, 17);
            2
        } else {
            sock_protos[0] = (1, req_protocol);
            1
        }
    } else {
        let proto = if req_protocol != 0 {
            req_protocol
        } else if req_socktype == 1 {
            DARWIN_IPPROTO_TCP
        } else if req_socktype == 2 {
            17
        } else {
            0
        };
        sock_protos[0] = (req_socktype, proto);
        1
    };

    let canon_name = if (ai_flags & DARWIN_AI_CANONNAME) != 0 {
        Some(node_str.trim().trim_end_matches('.').to_ascii_lowercase())
    } else {
        None
    };

    let mut head: *mut DarwinAddrInfo = core::ptr::null_mut();
    let mut tail_next: *mut *mut DarwinAddrInfo = &raw mut head;
    let port_be = port.to_be_bytes();

    let alloc_node = |family: c_int,
                      addrlen: u32,
                      socktype: c_int,
                      protocol: c_int,
                      write_sa: &dyn Fn(*mut u8),
                      canon: Option<&str>,
                      head_ptr: *mut DarwinAddrInfo|
     -> Result<*mut DarwinAddrInfo, c_int> {
        let d_node =
            unsafe { calloc(1, core::mem::size_of::<DarwinAddrInfo>()) } as *mut DarwinAddrInfo;
        if d_node.is_null() {
            darwin_freeaddrinfo(head_ptr);
            return Err(LINUX_EAI_MEMORY);
        }
        let d_addr = unsafe { calloc(1, addrlen as usize) } as *mut u8;
        if d_addr.is_null() {
            unsafe {
                free(d_node as *mut c_void);
                darwin_freeaddrinfo(head_ptr);
            }
            return Err(LINUX_EAI_MEMORY);
        }
        write_sa(d_addr);
        let d_canon = if let Some(cn) = canon {
            let b = cn.as_bytes();
            let buf = unsafe { calloc(1, b.len() + 1) } as *mut c_char;
            if buf.is_null() {
                unsafe {
                    free(d_addr as *mut c_void);
                    free(d_node as *mut c_void);
                    darwin_freeaddrinfo(head_ptr);
                }
                return Err(LINUX_EAI_MEMORY);
            }
            unsafe {
                core::ptr::copy_nonoverlapping(b.as_ptr(), buf as *mut u8, b.len());
            }
            buf
        } else {
            core::ptr::null_mut()
        };
        unsafe {
            (*d_node).ai_flags = ai_flags;
            (*d_node).ai_family = family;
            (*d_node).ai_socktype = socktype;
            (*d_node).ai_protocol = protocol;
            (*d_node).ai_addrlen = addrlen;
            (*d_node).ai_canonname = d_canon;
            (*d_node).ai_addr = d_addr;
            (*d_node).ai_next = core::ptr::null_mut();
        }
        Ok(d_node)
    };

    for &ip4 in v4s {
        for &(socktype, protocol) in &sock_protos[..sp_count] {
            let canon = if head.is_null() {
                canon_name.as_deref()
            } else {
                None
            };
            let d_node = match alloc_node(
                DARWIN_AF_INET,
                16,
                socktype,
                protocol,
                &|sa: *mut u8| unsafe {
                    *sa = 16;
                    *sa.add(1) = DARWIN_AF_INET as u8;
                    *sa.add(2) = port_be[0];
                    *sa.add(3) = port_be[1];
                    core::ptr::copy_nonoverlapping(ip4.as_ptr(), sa.add(4), 4);
                },
                canon,
                head,
            ) {
                Ok(n) => n,
                Err(e) => return e,
            };
            unsafe {
                *tail_next = d_node;
                tail_next = &raw mut (*d_node).ai_next;
            }
        }
    }

    for &ip6 in v6s {
        for &(socktype, protocol) in &sock_protos[..sp_count] {
            let canon = if head.is_null() {
                canon_name.as_deref()
            } else {
                None
            };
            let d_node = match alloc_node(
                DARWIN_AF_INET6,
                28,
                socktype,
                protocol,
                &|sa: *mut u8| unsafe {
                    *sa = 28;
                    *sa.add(1) = DARWIN_AF_INET6 as u8;
                    *sa.add(2) = port_be[0];
                    *sa.add(3) = port_be[1];
                    core::ptr::copy_nonoverlapping(ip6.as_ptr(), sa.add(8), 16);
                },
                canon,
                head,
            ) {
                Ok(n) => n,
                Err(e) => return e,
            };
            unsafe {
                *tail_next = d_node;
                tail_next = &raw mut (*d_node).ai_next;
            }
        }
    }

    unsafe { *res = head };
    0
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

    let (ai_flags, req_family, req_socktype, req_protocol) = if !hints.is_null() {
        let h = unsafe { &*hints };
        (h.ai_flags, h.ai_family, h.ai_socktype, h.ai_protocol)
    } else {
        (0, DARWIN_AF_UNSPEC, 0, 0)
    };

    if !node.is_null() && (ai_flags & DARWIN_AI_NUMERICHOST) == 0 {
        if let Ok(node_str) = unsafe { CStr::from_ptr(node) }.to_str() {
            if is_mdns_local_host(node_str) {
                let port = match parse_service_port(service, ai_flags, req_socktype, req_protocol) {
                    Ok(p) => p,
                    Err(eai_err) => return eai_err,
                };
                if req_family != DARWIN_AF_UNSPEC
                    && req_family != DARWIN_AF_INET
                    && req_family != DARWIN_AF_INET6
                {
                    return LINUX_EAI_FAMILY;
                }
                let (v4s, v6s) = crate::mdns::resolve_local_hostname(node_str, 300);
                let matched_v4: &[[u8; 4]] =
                    if req_family == DARWIN_AF_UNSPEC || req_family == DARWIN_AF_INET {
                        &v4s
                    } else {
                        &[]
                    };
                let mut synthesized_v6: Vec<[u8; 16]> = Vec::new();
                let matched_v6: &[[u8; 16]] = if req_family == DARWIN_AF_UNSPEC {
                    &v6s
                } else if req_family == DARWIN_AF_INET6 {
                    let include_v4_mapped = (ai_flags & DARWIN_AI_V4MAPPED) != 0
                        && !v4s.is_empty()
                        && (v6s.is_empty() || (ai_flags & DARWIN_AI_ALL) != 0);
                    if include_v4_mapped {
                        synthesized_v6.extend_from_slice(&v6s);
                        for &[a, b, c, d] in &v4s {
                            synthesized_v6
                                .push([0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xff, a, b, c, d]);
                        }
                        &synthesized_v6
                    } else {
                        &v6s
                    }
                } else {
                    &[]
                };
                if !matched_v4.is_empty() || !matched_v6.is_empty() {
                    return build_mdns_addrinfo_list(
                        node_str,
                        ai_flags,
                        req_socktype,
                        req_protocol,
                        port,
                        matched_v4,
                        matched_v6,
                        res,
                    );
                }
            }
        }
    }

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

fn darwin_ni_flags_to_linux(flags: c_int) -> c_int {
    let mut out = 0;
    if (flags & DARWIN_NI_NOFQDN) != 0 {
        out |= 0x04; // Linux NI_NOFQDN
    }
    if (flags & DARWIN_NI_NUMERICHOST) != 0 {
        out |= 0x01; // Linux NI_NUMERICHOST
    }
    if (flags & DARWIN_NI_NAMEREQD) != 0 {
        out |= 0x08; // Linux NI_NAMEREQD
    }
    if (flags & DARWIN_NI_NUMERICSERV) != 0 {
        out |= 0x02; // Linux NI_NUMERICSERV
    }
    if (flags & DARWIN_NI_DGRAM) != 0 {
        out |= 0x10; // Linux NI_DGRAM
    }
    out
}

fn extract_darwin_ip(sa: *const u8, salen: u32) -> Option<std::net::IpAddr> {
    if sa.is_null() || salen < 2 {
        return None;
    }
    let af = unsafe { *sa.add(1) } as c_int;
    if af == DARWIN_AF_INET && salen >= 8 {
        let octets = unsafe { [*sa.add(4), *sa.add(5), *sa.add(6), *sa.add(7)] };
        Some(std::net::IpAddr::V4(std::net::Ipv4Addr::from(octets)))
    } else if af == DARWIN_AF_INET6 && salen >= 24 {
        let mut octets = [0u8; 16];
        unsafe { core::ptr::copy_nonoverlapping(sa.add(8), octets.as_mut_ptr(), 16) };
        Some(std::net::IpAddr::V6(std::net::Ipv6Addr::from(octets)))
    } else {
        None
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
    let lflags = darwin_ni_flags_to_linux(flags);
    let rc = unsafe { host_getnameinfo(lptr, llen, host, hostlen, serv, servlen, lflags) };

    if !host.is_null() && hostlen > 0 && (flags & DARWIN_NI_NUMERICHOST) == 0 {
        let host_is_numeric = if rc == 0 {
            unsafe { CStr::from_ptr(host) }
                .to_str()
                .map(|s| s.parse::<std::net::IpAddr>().is_ok())
                .unwrap_or(false)
        } else {
            false
        };
        if rc != 0 || host_is_numeric {
            if let Some(ip) = extract_darwin_ip(sa, salen) {
                if let Some(mdns_host) = crate::mdns::reverse_lookup_local_ip(ip) {
                    let bytes = mdns_host.as_bytes();
                    if bytes.len() + 1 <= hostlen as usize {
                        unsafe {
                            core::ptr::copy_nonoverlapping(
                                bytes.as_ptr(),
                                host as *mut u8,
                                bytes.len(),
                            );
                            *host.add(bytes.len()) = 0;
                        }
                        if rc != 0 && !serv.is_null() && servlen > 0 {
                            let _ = unsafe {
                                host_getnameinfo(
                                    lptr,
                                    llen,
                                    core::ptr::null_mut(),
                                    0,
                                    serv,
                                    servlen,
                                    lflags,
                                )
                            };
                        }
                        return 0;
                    }
                }
            }
        }
    }

    rc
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
fn darwin_poll_events_to_linux(d: i16) -> i16 {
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
fn linux_poll_revents_to_darwin(l: i16) -> i16 {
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

enum IfAddrOwnedBlock {
    Node(*mut DarwinIfAddrs),
    Bytes(*mut [u8]),
    SockaddrDl(*mut DarwinSockaddrDl),
}

struct OwnedIfAddrsList(Vec<IfAddrOwnedBlock>);

unsafe impl Send for OwnedIfAddrsList {}

impl Drop for OwnedIfAddrsList {
    fn drop(&mut self) {
        for block in self.0.drain(..) {
            unsafe {
                match block {
                    IfAddrOwnedBlock::Node(p) => drop(Box::from_raw(p)),
                    IfAddrOwnedBlock::Bytes(p) => drop(Box::from_raw(p)),
                    IfAddrOwnedBlock::SockaddrDl(p) => drop(Box::from_raw(p)),
                }
            }
        }
    }
}

fn ifaddrs_owned() -> &'static Mutex<HashMap<usize, OwnedIfAddrsList>> {
    static OWNED: OnceLock<Mutex<HashMap<usize, OwnedIfAddrsList>>> = OnceLock::new();
    OWNED.get_or_init(|| Mutex::new(HashMap::new()))
}

fn alloc_owned_bytes(buf: Vec<u8>, blocks: &mut Vec<IfAddrOwnedBlock>) -> *mut u8 {
    let raw: *mut [u8] = Box::into_raw(buf.into_boxed_slice());
    blocks.push(IfAddrOwnedBlock::Bytes(raw));
    raw as *mut u8
}

pub extern "C" fn darwin_getifaddrs(ifap: *mut *mut DarwinIfAddrs) -> c_int {
    if ifap.is_null() {
        crate::set_darwin_errno(darwin_abi::errno::DARWIN_EINVAL);
        return -1;
    }
    unsafe { *ifap = core::ptr::null_mut() };

    let mut linux_head: *mut LinuxIfAddrs = core::ptr::null_mut();
    let rc = unsafe { host_getifaddrs(&raw mut linux_head) };
    if rc != 0 {
        crate::sync_errno_from_host();
        return -1;
    }

    let mut owned_blocks: Vec<IfAddrOwnedBlock> = Vec::new();
    let mut head: *mut DarwinIfAddrs = core::ptr::null_mut();
    let mut tail_next: *mut *mut DarwinIfAddrs = &raw mut head;

    let mut cur = linux_head;
    while !cur.is_null() {
        let node = unsafe { &*cur };
        cur = node.ifa_next;

        if node.ifa_name.is_null() || node.ifa_addr.is_null() {
            continue;
        }

        let name_bytes = unsafe { CStr::from_ptr(node.ifa_name) }.to_bytes();
        let linux_sa_family = unsafe { u16::from_ne_bytes([*node.ifa_addr, *node.ifa_addr.add(1)]) };
        let darwin_flags = linux_iff_to_darwin(node.ifa_flags);

        let (d_addr, d_netmask, d_dstaddr) = match linux_sa_family {
            LINUX_AF_PACKET => {
                let sll =
                    unsafe { core::ptr::read_unaligned(node.ifa_addr as *const LinuxSockaddrLl) };
                let halen = (sll.sll_halen as usize).min(8);
                let sdl_type: u8 = match sll.sll_hatype {
                    772 => 24, // ARPHRD_LOOPBACK -> IFT_LOOP
                    1 => 6,    // ARPHRD_ETHER -> IFT_ETHER
                    _ => 1,    // IFT_OTHER
                };
                let ifindex = if sll.sll_ifindex > 0 {
                    sll.sll_ifindex as u16
                } else {
                    unsafe { host_if_nametoindex(node.ifa_name) as u16 }
                };
                let nlen = name_bytes.len().min(32);
                let alen = halen.min(46 - nlen);
                let mut sdl = DarwinSockaddrDl {
                    sdl_len: (8 + nlen + alen) as u8,
                    sdl_family: DARWIN_AF_LINK,
                    sdl_index: ifindex,
                    sdl_type,
                    sdl_nlen: nlen as u8,
                    sdl_alen: alen as u8,
                    sdl_slen: 0,
                    sdl_data: [0u8; 46],
                };
                sdl.sdl_data[..nlen].copy_from_slice(&name_bytes[..nlen]);
                sdl.sdl_data[nlen..nlen + alen].copy_from_slice(&sll.sll_addr[..alen]);

                let sdl_ptr = Box::into_raw(Box::new(sdl));
                owned_blocks.push(IfAddrOwnedBlock::SockaddrDl(sdl_ptr));
                (
                    sdl_ptr as *mut u8,
                    core::ptr::null_mut(),
                    core::ptr::null_mut(),
                )
            }
            f if f == LINUX_AF_INET as u16 || f == LINUX_AF_INET6 as u16 => {
                let addr_size: usize = if f == LINUX_AF_INET as u16 { 16 } else { 28 };
                let addr_ptr = alloc_owned_bytes(vec![0u8; addr_size], &mut owned_blocks);
                linux_sockaddr_to_darwin(node.ifa_addr, addr_size as u32, addr_ptr, addr_size);

                let nm_ptr = if !node.ifa_netmask.is_null() {
                    let nm_fam = unsafe {
                        u16::from_ne_bytes([*node.ifa_netmask, *node.ifa_netmask.add(1)])
                    };
                    if nm_fam == LINUX_AF_INET as u16 || nm_fam == LINUX_AF_INET6 as u16 {
                        let nm_size: usize = if nm_fam == LINUX_AF_INET as u16 { 16 } else { 28 };
                        let buf = alloc_owned_bytes(vec![0u8; nm_size], &mut owned_blocks);
                        linux_sockaddr_to_darwin(
                            node.ifa_netmask,
                            nm_size as u32,
                            buf,
                            nm_size,
                        );
                        buf
                    } else if nm_fam == 0 {
                        // AF_UNSPEC netmask: copy raw mask bytes using parent address family.
                        if f == LINUX_AF_INET as u16 {
                            let buf = alloc_owned_bytes(vec![0u8; 16], &mut owned_blocks);
                            unsafe {
                                *buf = 16;
                                *buf.add(1) = DARWIN_AF_INET as u8;
                                core::ptr::copy_nonoverlapping(
                                    node.ifa_netmask.add(4),
                                    buf.add(4),
                                    4,
                                );
                            }
                            buf
                        } else {
                            let buf = alloc_owned_bytes(vec![0u8; 28], &mut owned_blocks);
                            unsafe {
                                *buf = 28;
                                *buf.add(1) = DARWIN_AF_INET6 as u8;
                                core::ptr::copy_nonoverlapping(
                                    node.ifa_netmask.add(8),
                                    buf.add(8),
                                    16,
                                );
                            }
                            buf
                        }
                    } else {
                        core::ptr::null_mut()
                    }
                } else {
                    core::ptr::null_mut()
                };

                let dst_ptr = if !node.ifa_ifu.is_null() && (node.ifa_flags & (0x2 | 0x10)) != 0 {
                    let ifu_fam =
                        unsafe { u16::from_ne_bytes([*node.ifa_ifu, *node.ifa_ifu.add(1)]) };
                    if ifu_fam == LINUX_AF_INET as u16 || ifu_fam == LINUX_AF_INET6 as u16 {
                        let dst_size: usize = if ifu_fam == LINUX_AF_INET as u16 {
                            16
                        } else {
                            28
                        };
                        let buf = alloc_owned_bytes(vec![0u8; dst_size], &mut owned_blocks);
                        linux_sockaddr_to_darwin(node.ifa_ifu, dst_size as u32, buf, dst_size);
                        buf
                    } else {
                        core::ptr::null_mut()
                    }
                } else {
                    core::ptr::null_mut()
                };

                (addr_ptr, nm_ptr, dst_ptr)
            }
            _ => continue,
        };

        let mut name_buf = Vec::with_capacity(name_bytes.len() + 1);
        name_buf.extend_from_slice(name_bytes);
        name_buf.push(0);
        let d_name = alloc_owned_bytes(name_buf, &mut owned_blocks) as *mut c_char;

        let d_node = Box::into_raw(Box::new(DarwinIfAddrs {
            ifa_next: core::ptr::null_mut(),
            ifa_name: d_name,
            ifa_flags: darwin_flags,
            _pad0: 0,
            ifa_addr: d_addr,
            ifa_netmask: d_netmask,
            ifa_dstaddr: d_dstaddr,
            ifa_data: core::ptr::null_mut(),
        }));
        owned_blocks.push(IfAddrOwnedBlock::Node(d_node));

        unsafe {
            *tail_next = d_node;
            tail_next = &raw mut (*d_node).ifa_next;
        }
    }

    if !linux_head.is_null() {
        unsafe { host_freeifaddrs(linux_head) };
    }

    if !head.is_null() {
        ifaddrs_owned()
            .lock()
            .unwrap()
            .insert(head as usize, OwnedIfAddrsList(owned_blocks));
    }

    unsafe { *ifap = head };
    0
}

pub extern "C" fn darwin_freeifaddrs(ifa: *mut DarwinIfAddrs) {
    if ifa.is_null() {
        return;
    }
    let removed = ifaddrs_owned().lock().unwrap().remove(&(ifa as usize));
    drop(removed);
}

pub extern "C" fn darwin_if_nametoindex(ifname: *const c_char) -> u32 {
    if ifname.is_null() {
        crate::set_darwin_errno(darwin_abi::errno::DARWIN_EINVAL);
        return 0;
    }
    let idx = unsafe { host_if_nametoindex(ifname) };
    if idx == 0 {
        crate::sync_errno_from_host();
    }
    idx
}

pub extern "C" fn darwin_if_indextoname(ifindex: u32, ifname: *mut c_char) -> *mut c_char {
    if ifname.is_null() {
        crate::set_darwin_errno(darwin_abi::errno::DARWIN_EINVAL);
        return core::ptr::null_mut();
    }
    let res = unsafe { host_if_indextoname(ifindex, ifname) };
    if res.is_null() {
        crate::sync_errno_from_host();
    }
    res
}

pub extern "C" fn darwin_inet_addr(cp: *const c_char) -> u32 {
    if cp.is_null() {
        return u32::MAX;
    }
    unsafe { host_inet_addr(cp) }
}

pub extern "C" fn darwin_inet_ntoa(in_addr: u32) -> *mut c_char {
    use std::cell::RefCell;
    thread_local! {
        static BUF: RefCell<[u8; 32]> = const { RefCell::new([0u8; 32]) };
    }
    let [a, b, c, d] = in_addr.to_ne_bytes();
    let s = format!("{a}.{b}.{c}.{d}\0");
    BUF.with(|cell| {
        let mut arr = cell.borrow_mut();
        let bytes = s.as_bytes();
        let len = bytes.len().min(arr.len());
        arr[..len].copy_from_slice(&bytes[..len]);
        arr.as_mut_ptr() as *mut c_char
    })
}

struct ThreadLocalHostent {
    hostent: *mut DarwinHostent,
    bytes: Vec<*mut [u8]>,
    ptr_arrays: Vec<*mut [*mut c_char]>,
}

impl Drop for ThreadLocalHostent {
    fn drop(&mut self) {
        unsafe {
            if !self.hostent.is_null() {
                drop(Box::from_raw(self.hostent));
            }
            for p in self.ptr_arrays.drain(..) {
                drop(Box::from_raw(p));
            }
            for b in self.bytes.drain(..) {
                drop(Box::from_raw(b));
            }
        }
    }
}

thread_local! {
    static HOSTENT_TLS: RefCell<Option<ThreadLocalHostent>> = const { RefCell::new(None) };
}

fn copy_cstr_owned(src: *const c_char, bytes_out: &mut Vec<*mut [u8]>) -> *mut c_char {
    if src.is_null() {
        return core::ptr::null_mut();
    }
    let slice = unsafe { CStr::from_ptr(src) }.to_bytes_with_nul();
    let raw: *mut [u8] = Box::into_raw(slice.to_vec().into_boxed_slice());
    bytes_out.push(raw);
    raw as *mut c_char
}

fn store_tls_hostent(
    name_bytes: &[u8],
    aliases: &[&[u8]],
    darwin_addrtype: c_int,
    addr_len: c_int,
    addrs: &[&[u8]],
) -> *mut DarwinHostent {
    let mut bytes_owned: Vec<*mut [u8]> = Vec::new();
    let mut ptr_arrays_owned: Vec<*mut [*mut c_char]> = Vec::new();

    let alloc_cbytes = |src: &[u8], owned: &mut Vec<*mut [u8]>| -> *mut c_char {
        let mut v = Vec::with_capacity(src.len() + 1);
        v.extend_from_slice(src);
        if !src.ends_with(&[0]) {
            v.push(0);
        }
        let raw: *mut [u8] = Box::into_raw(v.into_boxed_slice());
        owned.push(raw);
        raw as *mut c_char
    };

    let h_name = alloc_cbytes(name_bytes, &mut bytes_owned);

    let mut aliases_vec: Vec<*mut c_char> = Vec::with_capacity(aliases.len() + 1);
    for a in aliases {
        aliases_vec.push(alloc_cbytes(a, &mut bytes_owned));
    }
    aliases_vec.push(core::ptr::null_mut());
    let aliases_raw: *mut [*mut c_char] = Box::into_raw(aliases_vec.into_boxed_slice());
    ptr_arrays_owned.push(aliases_raw);
    let h_aliases = aliases_raw as *mut *mut c_char;

    let mut addrs_vec: Vec<*mut c_char> = Vec::with_capacity(addrs.len() + 1);
    for addr in addrs {
        let raw: *mut [u8] = Box::into_raw(addr.to_vec().into_boxed_slice());
        bytes_owned.push(raw);
        addrs_vec.push(raw as *mut c_char);
    }
    addrs_vec.push(core::ptr::null_mut());
    let addrs_raw: *mut [*mut c_char] = Box::into_raw(addrs_vec.into_boxed_slice());
    ptr_arrays_owned.push(addrs_raw);
    let h_addr_list = addrs_raw as *mut *mut c_char;

    let hostent_ptr = Box::into_raw(Box::new(DarwinHostent {
        h_name,
        h_aliases,
        h_addrtype: darwin_addrtype,
        h_length: addr_len,
        h_addr_list,
    }));

    HOSTENT_TLS.with(|cell| {
        *cell.borrow_mut() = Some(ThreadLocalHostent {
            hostent: hostent_ptr,
            bytes: bytes_owned,
            ptr_arrays: ptr_arrays_owned,
        });
    });

    hostent_ptr
}

pub extern "C" fn darwin_gethostbyname(name: *const c_char) -> *mut DarwinHostent {
    if name.is_null() {
        return core::ptr::null_mut();
    }

    if let Ok(name_str) = unsafe { CStr::from_ptr(name) }.to_str() {
        if is_mdns_local_host(name_str) {
            let (v4s, _v6s) = crate::mdns::resolve_local_hostname(name_str, 300);
            if !v4s.is_empty() {
                let canon = name_str.trim().trim_end_matches('.').to_ascii_lowercase();
                let addr_slices: Vec<&[u8]> = v4s.iter().map(|a| a.as_slice()).collect();
                return store_tls_hostent(canon.as_bytes(), &[], DARWIN_AF_INET, 4, &addr_slices);
            }
        }
    }

    const LINUX_ERANGE: c_int = 34;
    const MAX_HOSTENT_BUF: usize = 1024 * 1024;

    let mut ret = LinuxHostent {
        h_name: core::ptr::null_mut(),
        h_aliases: core::ptr::null_mut(),
        h_addrtype: 0,
        h_length: 0,
        h_addr_list: core::ptr::null_mut(),
    };
    let mut scratch = vec![0u8; 1024];
    let mut result: *mut LinuxHostent = core::ptr::null_mut();
    let mut h_err: c_int = 0;

    loop {
        let rc = unsafe {
            host_gethostbyname_r(
                name,
                &raw mut ret,
                scratch.as_mut_ptr() as *mut c_char,
                scratch.len(),
                &raw mut result,
                &raw mut h_err,
            )
        };
        if rc == LINUX_ERANGE {
            let next_len = scratch.len().saturating_mul(2);
            if next_len > MAX_HOSTENT_BUF {
                return core::ptr::null_mut();
            }
            scratch.resize(next_len, 0);
            result = core::ptr::null_mut();
            continue;
        }
        if rc != 0 || result.is_null() {
            return core::ptr::null_mut();
        }
        break;
    }

    let src = unsafe { &*result };
    let mut bytes_owned: Vec<*mut [u8]> = Vec::new();
    let mut ptr_arrays_owned: Vec<*mut [*mut c_char]> = Vec::new();

    let h_name = copy_cstr_owned(src.h_name, &mut bytes_owned);

    let mut aliases_vec: Vec<*mut c_char> = Vec::new();
    if !src.h_aliases.is_null() {
        let mut i = 0usize;
        loop {
            let p = unsafe { *src.h_aliases.add(i) };
            if p.is_null() {
                break;
            }
            aliases_vec.push(copy_cstr_owned(p, &mut bytes_owned));
            i += 1;
        }
    }
    aliases_vec.push(core::ptr::null_mut());
    let aliases_raw: *mut [*mut c_char] = Box::into_raw(aliases_vec.into_boxed_slice());
    ptr_arrays_owned.push(aliases_raw);
    let h_aliases = aliases_raw as *mut *mut c_char;

    let mut addrs_vec: Vec<*mut c_char> = Vec::new();
    if !src.h_addr_list.is_null() && src.h_length > 0 {
        let addr_len = src.h_length as usize;
        let mut i = 0usize;
        loop {
            let p = unsafe { *src.h_addr_list.add(i) };
            if p.is_null() {
                break;
            }
            let addr_slice = unsafe { core::slice::from_raw_parts(p as *const u8, addr_len) };
            let raw: *mut [u8] = Box::into_raw(addr_slice.to_vec().into_boxed_slice());
            bytes_owned.push(raw);
            addrs_vec.push(raw as *mut c_char);
            i += 1;
        }
    }
    addrs_vec.push(core::ptr::null_mut());
    let addrs_raw: *mut [*mut c_char] = Box::into_raw(addrs_vec.into_boxed_slice());
    ptr_arrays_owned.push(addrs_raw);
    let h_addr_list = addrs_raw as *mut *mut c_char;

    let hostent_ptr = Box::into_raw(Box::new(DarwinHostent {
        h_name,
        h_aliases,
        h_addrtype: linux_af_to_darwin(src.h_addrtype),
        h_length: src.h_length,
        h_addr_list,
    }));

    HOSTENT_TLS.with(|cell| {
        *cell.borrow_mut() = Some(ThreadLocalHostent {
            hostent: hostent_ptr,
            bytes: bytes_owned,
            ptr_arrays: ptr_arrays_owned,
        });
    });

    hostent_ptr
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
unsafe impl Send for GssOidDesc {}

#[repr(C)]
pub struct GssOidSetDesc {
    pub count: usize,
    pub elements: *mut GssOidDesc,
}

struct OwnedOidSet {
    oids: Vec<GssOidDesc>,
    bytes: Vec<Vec<u8>>,
}

fn gss_owned_oid_sets() -> &'static Mutex<HashMap<usize, OwnedOidSet>> {
    static SETS: OnceLock<Mutex<HashMap<usize, OwnedOidSet>>> = OnceLock::new();
    SETS.get_or_init(|| Mutex::new(HashMap::new()))
}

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

pub extern "C" fn darwin_gss_create_empty_oid_set(
    minor_status: *mut u32,
    oid_set: *mut *mut c_void,
) -> u32 {
    unsafe { set_minor_zero(minor_status) };
    if oid_set.is_null() {
        return GSS_S_FAILURE;
    }
    let set_ptr = Box::into_raw(Box::new(GssOidSetDesc {
        count: 0,
        elements: core::ptr::null_mut(),
    }));
    gss_owned_oid_sets().lock().unwrap().insert(
        set_ptr as usize,
        OwnedOidSet {
            oids: Vec::new(),
            bytes: Vec::new(),
        },
    );
    unsafe { *oid_set = set_ptr as *mut c_void };
    GSS_S_COMPLETE
}

pub extern "C" fn darwin_gss_add_oid_set_member(
    minor_status: *mut u32,
    member_oid: *const GssOidDesc,
    oid_set: *mut *mut c_void,
) -> u32 {
    unsafe { set_minor_zero(minor_status) };
    if member_oid.is_null() || oid_set.is_null() {
        return GSS_S_FAILURE;
    }
    let set_ptr = unsafe { *oid_set } as *mut GssOidSetDesc;
    if set_ptr.is_null() {
        return GSS_S_FAILURE;
    }
    let oid = unsafe { &*member_oid };
    let len = oid.length as usize;
    let copied_bytes = if !oid.elements.is_null() && len > 0 && len <= 4096 {
        unsafe { core::slice::from_raw_parts(oid.elements, len) }.to_vec()
    } else {
        Vec::new()
    };
    let mut guard = gss_owned_oid_sets().lock().unwrap();
    let Some(owned) = guard.get_mut(&(set_ptr as usize)) else {
        return GSS_S_FAILURE;
    };
    let elem_ptr = if copied_bytes.is_empty() {
        core::ptr::null()
    } else {
        copied_bytes.as_ptr()
    };
    let elem_len = copied_bytes.len() as u32;
    owned.bytes.push(copied_bytes);
    owned.oids.push(GssOidDesc {
        length: elem_len,
        elements: elem_ptr,
    });
    unsafe {
        (*set_ptr).count = owned.oids.len();
        (*set_ptr).elements = owned.oids.as_mut_ptr();
    }
    GSS_S_COMPLETE
}

pub extern "C" fn darwin_gss_release_oid_set(
    minor_status: *mut u32,
    set: *mut *mut c_void,
) -> u32 {
    unsafe { set_minor_zero(minor_status) };
    if !set.is_null() {
        let set_ptr = unsafe { *set } as *mut GssOidSetDesc;
        if !set_ptr.is_null() {
            if gss_owned_oid_sets()
                .lock()
                .unwrap()
                .remove(&(set_ptr as usize))
                .is_some()
            {
                unsafe { drop(Box::from_raw(set_ptr)) };
            }
            unsafe { *set = core::ptr::null_mut() };
        }
    }
    GSS_S_COMPLETE
}

pub extern "C" fn darwin_gss_inquire_cred(
    minor_status: *mut u32,
    _cred_handle: *const c_void,
    name: *mut *mut c_void,
    lifetime: *mut u32,
    cred_usage: *mut c_int,
    mechanisms: *mut *mut c_void,
) -> u32 {
    unsafe { set_minor_zero(minor_status) };
    if !name.is_null() {
        unsafe { *name = core::ptr::null_mut() };
    }
    if !lifetime.is_null() {
        unsafe { *lifetime = 0 };
    }
    if !cred_usage.is_null() {
        unsafe { *cred_usage = 0 };
    }
    if !mechanisms.is_null() {
        unsafe { *mechanisms = core::ptr::null_mut() };
    }
    GSS_S_FAILURE
}

pub extern "C" fn darwin_gss_display_name(
    minor_status: *mut u32,
    _input_name: *const c_void,
    output_name_buffer: *mut GssBufferDesc,
    output_name_type: *mut *mut c_void,
) -> u32 {
    unsafe { set_minor_zero(minor_status) };
    if !output_name_buffer.is_null() {
        unsafe {
            (*output_name_buffer).length = 0;
            (*output_name_buffer).value = core::ptr::null_mut();
        }
    }
    if !output_name_type.is_null() {
        unsafe { *output_name_type = core::ptr::null_mut() };
    }
    GSS_S_FAILURE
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
    reg!("_send", darwin_send);
    reg!("_recv", darwin_recv);
    reg!("_listen", darwin_listen);
    reg!("_shutdown", darwin_shutdown);
    reg!("_poll", darwin_poll);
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
    reg!("_gss_create_empty_oid_set", darwin_gss_create_empty_oid_set);
    reg!("_gss_add_oid_set_member", darwin_gss_add_oid_set_member);
    reg!("_gss_release_oid_set", darwin_gss_release_oid_set);
    reg!("_gss_inquire_cred", darwin_gss_inquire_cred);
    reg!("_gss_display_name", darwin_gss_display_name);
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

    #[test]
    fn iff_flag_translation_maps_multicast_and_preserves_common_bits() {
        assert_eq!(linux_iff_to_darwin(0x1000), DARWIN_IFF_MULTICAST);
        assert_eq!(linux_iff_to_darwin(0x1000) & 0x1000, 0);
        assert_eq!(
            linux_iff_to_darwin(0x1 | 0x2 | 0x40 | 0x1000),
            DARWIN_IFF_UP | DARWIN_IFF_BROADCAST | DARWIN_IFF_RUNNING | DARWIN_IFF_MULTICAST
        );
        assert_eq!(
            linux_iff_to_darwin(0x1 | 0x8 | 0x40),
            DARWIN_IFF_UP | DARWIN_IFF_LOOPBACK | DARWIN_IFF_RUNNING
        );
    }

    #[test]
    fn getifaddrs_returns_af_link_and_loopback_with_darwin_layout() {
        assert_eq!(core::mem::size_of::<DarwinIfAddrs>(), 56);
        assert_eq!(offset_of!(DarwinSockaddrDl, sdl_family), 1);
        assert_eq!(offset_of!(DarwinSockaddrDl, sdl_index), 2);
        assert_eq!(offset_of!(DarwinSockaddrDl, sdl_nlen), 5);
        assert_eq!(offset_of!(DarwinSockaddrDl, sdl_alen), 6);

        // Null pointer guard
        assert_eq!(darwin_getifaddrs(core::ptr::null_mut()), -1);

        // Inspect host list to know if any non-loopback UP interface carries Linux IFF_MULTICAST
        let mut host_multicast_ifaces: HashSet<String> = HashSet::new();
        let mut host_head: *mut LinuxIfAddrs = core::ptr::null_mut();
        assert_eq!(unsafe { host_getifaddrs(&raw mut host_head) }, 0);
        let mut hcur = host_head;
        while !hcur.is_null() {
            let hn = unsafe { &*hcur };
            if !hn.ifa_name.is_null()
                && (hn.ifa_flags & 0x1) != 0
                && (hn.ifa_flags & 0x8) == 0
                && (hn.ifa_flags & 0x1000) != 0
            {
                let name = unsafe { CStr::from_ptr(hn.ifa_name) }
                    .to_string_lossy()
                    .into_owned();
                host_multicast_ifaces.insert(name);
            }
            hcur = hn.ifa_next;
        }
        unsafe { host_freeifaddrs(host_head) };

        let mut head: *mut DarwinIfAddrs = core::ptr::null_mut();
        assert_eq!(darwin_getifaddrs(&raw mut head), 0);
        assert!(!head.is_null());

        let mut saw_af_link = false;
        let mut saw_lo_v4 = false;
        let mut cur = head;
        while !cur.is_null() {
            let n = unsafe { &*cur };
            assert!(!n.ifa_name.is_null());
            assert!(!n.ifa_addr.is_null());
            assert_eq!(n.ifa_flags & 0x1000, 0);

            let ifname_bytes = unsafe { CStr::from_ptr(n.ifa_name) }.to_bytes();
            let ifname_str = core::str::from_utf8(ifname_bytes).unwrap();
            if host_multicast_ifaces.contains(ifname_str) {
                assert_ne!(n.ifa_flags & DARWIN_IFF_MULTICAST, 0);
            }

            let sa_family = unsafe { *n.ifa_addr.add(1) };
            if sa_family == DARWIN_AF_LINK {
                saw_af_link = true;
                let sdl = unsafe { &*(n.ifa_addr as *const DarwinSockaddrDl) };
                assert_eq!(sdl.sdl_family, 18);
                assert_ne!(sdl.sdl_index, 0);
                assert!(sdl.sdl_nlen > 0);
                let nlen = sdl.sdl_nlen as usize;
                assert_eq!(&sdl.sdl_data[..nlen], &ifname_bytes[..nlen]);
                assert!(sdl.sdl_len >= 8 + sdl.sdl_nlen + sdl.sdl_alen);
            } else if sa_family == DARWIN_AF_INET as u8 {
                let sa = unsafe { core::slice::from_raw_parts(n.ifa_addr, 16) };
                assert_eq!(sa[0], 16);
                if &sa[4..8] == &[127, 0, 0, 1] {
                    saw_lo_v4 = true;
                    assert_ne!(n.ifa_flags & DARWIN_IFF_LOOPBACK, 0);
                    assert!(!n.ifa_netmask.is_null());
                    let nm = unsafe { core::slice::from_raw_parts(n.ifa_netmask, 16) };
                    assert_eq!(nm[0], 16);
                    assert_eq!(nm[1], DARWIN_AF_INET as u8);
                    assert_eq!(&nm[4..8], &[255, 0, 0, 0]);
                }
            }
            cur = n.ifa_next;
        }

        assert!(saw_af_link);
        assert!(saw_lo_v4);

        darwin_freeifaddrs(head);
        darwin_freeifaddrs(core::ptr::null_mut());
    }

    #[test]
    fn if_name_index_inet_addr_and_gethostbyname_work() {
        assert_eq!(darwin_if_nametoindex(core::ptr::null()), 0);
        assert!(darwin_if_indextoname(1, core::ptr::null_mut()).is_null());

        let lo_idx = darwin_if_nametoindex(c"lo".as_ptr());
        assert_ne!(lo_idx, 0);
        let mut name_buf = [0 as c_char; 64];
        let out_ptr = darwin_if_indextoname(lo_idx, name_buf.as_mut_ptr());
        assert_eq!(out_ptr, name_buf.as_mut_ptr());
        assert_eq!(unsafe { CStr::from_ptr(out_ptr) }.to_bytes(), b"lo");

        assert_eq!(darwin_inet_addr(core::ptr::null()), u32::MAX);
        assert_eq!(
            darwin_inet_addr(c"127.0.0.1".as_ptr()),
            0x7f00_0001u32.to_be()
        );

        assert!(darwin_gethostbyname(core::ptr::null()).is_null());
        let he = darwin_gethostbyname(c"127.0.0.1".as_ptr());
        assert!(!he.is_null());
        unsafe {
            assert_eq!((*he).h_addrtype, DARWIN_AF_INET);
            assert_eq!((*he).h_length, 4);
            assert!(!(*he).h_name.is_null());
            assert!(!(*he).h_aliases.is_null());
            assert!(!(*he).h_addr_list.is_null());
            let first_addr = *(*he).h_addr_list;
            assert!(!first_addr.is_null());
            assert_eq!(
                core::slice::from_raw_parts(first_addr as *const u8, 4),
                &[127, 0, 0, 1]
            );
        }
    }

    #[test]
    fn gethostbyname_is_thread_safe_and_tls_isolated() {
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(8));
        let mut handles = Vec::new();

        for tid in 0..8u8 {
            let b = barrier.clone();
            handles.push(std::thread::spawn(move || {
                let last_octet = tid + 1;
                let ip_str = format!("127.0.0.{last_octet}");
                let c_ip = CString::new(ip_str.as_str()).unwrap();
                let expected_addr = [127u8, 0, 0, last_octet];

                let first_he = darwin_gethostbyname(c_ip.as_ptr());
                assert!(!first_he.is_null());

                // Wait until all threads have populated their TLS hostent, then verify no cross-thread clobbering.
                b.wait();
                unsafe {
                    assert_eq!(
                        CStr::from_ptr((*first_he).h_name).to_bytes(),
                        ip_str.as_bytes()
                    );
                    let addr_ptr = *(*first_he).h_addr_list;
                    assert!(!addr_ptr.is_null());
                    assert_eq!(
                        core::slice::from_raw_parts(addr_ptr as *const u8, 4),
                        &expected_addr
                    );
                }

                for _ in 0..200 {
                    let he = darwin_gethostbyname(c_ip.as_ptr());
                    assert!(!he.is_null());
                    unsafe {
                        assert_eq!((*he).h_addrtype, DARWIN_AF_INET);
                        assert_eq!((*he).h_length, 4);
                        assert!(!(*he).h_name.is_null());
                        assert_eq!(
                            CStr::from_ptr((*he).h_name).to_bytes(),
                            ip_str.as_bytes()
                        );
                        assert!(!(*he).h_addr_list.is_null());
                        let addr_ptr = *(*he).h_addr_list;
                        assert!(!addr_ptr.is_null());
                        assert_eq!(
                            core::slice::from_raw_parts(addr_ptr as *const u8, 4),
                            &expected_addr
                        );
                    }
                }
            }));
        }

        for h in handles {
            h.join().unwrap();
        }
    }

    #[test]
    fn gss_oid_set_and_tcp_keepalive_sockopt_work() {
        let mut syms = HashMap::new();
        register_symbols(&mut syms);
        for sym in [
            "_gss_create_empty_oid_set",
            "_gss_add_oid_set_member",
            "_gss_release_oid_set",
            "_gss_inquire_cred",
            "_gss_display_name",
        ] {
            assert_ne!(syms.get(sym).copied().unwrap_or(0), 0, "missing {sym}");
        }

        let mut minor = 99u32;
        let mut set: *mut c_void = core::ptr::null_mut();
        assert_eq!(
            darwin_gss_create_empty_oid_set(&raw mut minor, &raw mut set),
            GSS_S_COMPLETE
        );
        assert_eq!(minor, 0);
        assert!(!set.is_null());

        assert_eq!(
            darwin_gss_add_oid_set_member(
                &raw mut minor,
                &raw const GSS_C_NT_HOSTBASED_SERVICE_OID_DESC,
                &raw mut set,
            ),
            GSS_S_COMPLETE
        );
        unsafe {
            let desc = &*(set as *const GssOidSetDesc);
            assert_eq!(desc.count, 1);
            assert!(!desc.elements.is_null());
            assert_eq!((*desc.elements).length, 10);
        }
        assert_eq!(
            darwin_gss_release_oid_set(&raw mut minor, &raw mut set),
            GSS_S_COMPLETE
        );
        assert!(set.is_null());

        assert_eq!(
            darwin_gss_inquire_cred(
                &raw mut minor,
                core::ptr::null(),
                core::ptr::null_mut(),
                core::ptr::null_mut(),
                core::ptr::null_mut(),
                core::ptr::null_mut(),
            ),
            GSS_S_FAILURE
        );
        assert_eq!(
            darwin_gss_display_name(
                &raw mut minor,
                core::ptr::null(),
                core::ptr::null_mut(),
                core::ptr::null_mut(),
            ),
            GSS_S_FAILURE
        );

        assert_eq!(translate_sockopt(DARWIN_IPPROTO_TCP, 0x10), (6, 4));
    }

    #[test]
    fn inet_ntoa_formats_ipv4_network_order() {
        let addr_loopback = u32::from_ne_bytes([127, 0, 0, 1]);
        let s1 = unsafe { CStr::from_ptr(darwin_inet_ntoa(addr_loopback)) }
            .to_str()
            .unwrap()
            .to_string();
        assert_eq!(s1, "127.0.0.1");

        let addr_lan = u32::from_ne_bytes([10, 165, 13, 117]);
        let s2 = unsafe { CStr::from_ptr(darwin_inet_ntoa(addr_lan)) }
            .to_str()
            .unwrap()
            .to_string();
        assert_eq!(s2, "10.165.13.117");
    }
}
