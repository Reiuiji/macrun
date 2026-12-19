//! Darwin <-> Linux networking ABI translation (`addrinfo`, `sockaddr`, sockets, `select`).

pub mod network_fw;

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
    #[link_name = "gai_strerror"]
    fn host_gai_strerror(errcode: c_int) -> *const c_char;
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
    #[link_name = "socketpair"]
    fn host_socketpair(domain: c_int, sock_type: c_int, protocol: c_int, sv: *mut c_int) -> c_int;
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
    #[allow(clashing_extern_declarations)]
    #[link_name = "sendmsg"]
    fn host_sendmsg(sockfd: c_int, msg: *const LinuxMsghdr, flags: c_int) -> isize;
    #[allow(clashing_extern_declarations)]
    #[link_name = "recvmsg"]
    fn host_recvmsg(sockfd: c_int, msg: *mut LinuxMsghdr, flags: c_int) -> isize;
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

#[repr(C)]
#[derive(Clone, Copy)]
pub struct DarwinMsghdr {
    pub msg_name: *mut c_void,
    pub msg_namelen: u32,
    pub _pad0: u32,
    pub msg_iov: *mut c_void,
    pub msg_iovlen: c_int,
    pub _pad1: u32,
    pub msg_control: *mut c_void,
    pub msg_controllen: u32,
    pub msg_flags: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct LinuxMsghdr {
    pub msg_name: *mut c_void,
    pub msg_namelen: u32,
    pub _pad0: u32,
    pub msg_iov: *mut c_void,
    pub msg_iovlen: usize,
    pub msg_control: *mut c_void,
    pub msg_controllen: usize,
    pub msg_flags: c_int,
    pub _pad1: u32,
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

/// Translated Linux `sockaddr` that keeps an optional parent directory FD alive for
/// `AF_UNIX` socket paths exceeding Linux's 108-byte `sun_path` limit via
/// `/proc/self/fd/<dirfd>/<basename>`.
pub(super) struct TranslatedSockaddr {
    buf: [u8; 128],
    len: u32,
    _parent_dir: Option<std::fs::File>,
    pub(super) is_ro_unix: bool,
}

impl TranslatedSockaddr {
    pub(super) fn from_darwin(src: *const u8, addrlen: u32) -> Self {
        let mut out = Self {
            buf: [0u8; 128],
            len: 0,
            _parent_dir: None,
            is_ro_unix: false,
        };
        if src.is_null() || addrlen < 2 {
            return out;
        }
        let darwin_af = unsafe { *src.add(1) } as c_int;
        if darwin_af == DARWIN_AF_UNIX && addrlen > 2 {
            let max_raw = (addrlen as usize - 2).min(108);
            let raw_slice = unsafe { core::slice::from_raw_parts(src.add(2), max_raw) };
            let nul_pos = raw_slice.iter().position(|&b| b == 0).unwrap_or(raw_slice.len());
            if nul_pos > 0 {
                if let Ok(raw_path) = core::str::from_utf8(&raw_slice[..nul_pos]) {
                    out.is_ro_unix = darwin_sys::vfs::is_path_read_only(raw_path);
                    let host_path = darwin_sys::vfs::translate_path_str(raw_path);
                    let linux_af = LINUX_AF_UNIX as u16;
                    out.buf[0..2].copy_from_slice(&linux_af.to_ne_bytes());
                    let hb = host_path.as_bytes();
                    if hb.len() < 108 {
                        out.buf[2..2 + hb.len()].copy_from_slice(hb);
                        out.buf[2 + hb.len()] = 0;
                        out.len = (2 + hb.len() + 1) as u32;
                        return out;
                    }
                    let hp = std::path::Path::new(&host_path);
                    if let (Some(parent), Some(fname)) =
                        (hp.parent(), hp.file_name().and_then(|n| n.to_str()))
                    {
                        if let Ok(dir) = std::fs::File::open(parent) {
                            use std::os::unix::io::AsRawFd;
                            let short_path = format!("/proc/self/fd/{}/{fname}", dir.as_raw_fd());
                            let sb = short_path.as_bytes();
                            if sb.len() < 108 {
                                out.buf[2..2 + sb.len()].copy_from_slice(sb);
                                out.buf[2 + sb.len()] = 0;
                                out.len = (2 + sb.len() + 1) as u32;
                                out._parent_dir = Some(dir);
                                return out;
                            }
                        }
                    }
                    let copy_n = hb.len().min(107);
                    out.buf[2..2 + copy_n].copy_from_slice(&hb[..copy_n]);
                    out.buf[2 + copy_n] = 0;
                    out.len = (2 + copy_n + 1) as u32;
                    return out;
                }
            }
        }
        out.len = darwin_sockaddr_to_linux(src, addrlen, &mut out.buf);
        out
    }

    #[inline]
    pub(super) fn as_ptr(&self) -> *const u8 {
        self.buf.as_ptr()
    }

    #[inline]
    pub(super) fn len(&self) -> u32 {
        self.len
    }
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

mod addrinfo;
mod gss;
mod ifaddrs_host;
pub mod mdns;
mod sockets;

#[cfg(test)]
mod tests;

pub use addrinfo::*;
pub use sockets::*;
pub use ifaddrs_host::*;
pub use gss::*;

pub fn register_symbols(s: &mut HashMap<&'static str, usize>) {
    macro_rules! reg {
        ($name:expr, $ptr:expr) => {
            s.insert($name, $ptr as *const () as usize);
        };
    }
    reg!("_getaddrinfo", darwin_getaddrinfo);
    reg!("_freeaddrinfo", darwin_freeaddrinfo);
    reg!("_gai_strerror", host_gai_strerror);
    reg!("_getnameinfo", darwin_getnameinfo);
    reg!("_socket", darwin_socket);
    reg!("_bind", darwin_bind);
    reg!("_connect", darwin_connect);
    reg!("_accept", darwin_accept);
    reg!("_sendto", darwin_sendto);
    reg!("_recvfrom", darwin_recvfrom);
    reg!("_sendmsg", darwin_sendmsg);
    reg!("_sendmsg$NOCANCEL", darwin_sendmsg);
    reg!("___sendmsg", darwin_sendmsg);
    reg!("___sendmsg_nocancel", darwin_sendmsg);
    reg!("_recvmsg", darwin_recvmsg);
    reg!("_recvmsg$NOCANCEL", darwin_recvmsg);
    reg!("___recvmsg", darwin_recvmsg);
    reg!("___recvmsg_nocancel", darwin_recvmsg);
    reg!("_send", darwin_send);
    reg!("_recv", darwin_recv);
    reg!("_listen", darwin_listen);
    reg!("_shutdown", darwin_shutdown);
    reg!("_poll", darwin_poll);
    reg!("_socketpair", darwin_socketpair);
    reg!("___socketpair", darwin_socketpair);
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
    reg!("_gss_compare_name", darwin_gss_compare_name);
    reg!("_gss_indicate_mechs", darwin_gss_indicate_mechs);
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

