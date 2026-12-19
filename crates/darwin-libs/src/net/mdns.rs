//! Pure-Rust multicast mDNS (RFC 6762) backing Apple Bonjour `DNSService*` APIs.

use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::net::{Ipv4Addr, SocketAddrV4, UdpSocket};
use std::os::fd::{AsRawFd, FromRawFd};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

const MDNS_ADDR: Ipv4Addr = Ipv4Addr::new(224, 0, 0, 251);
const MDNS_PORT: u16 = 5353;
const MDNS_MAX_RETRIES: u8 = 5;
const MDNS_RETRY_INTERVAL: Duration = Duration::from_millis(500);

const RR_TYPE_A: u16 = 1;
const RR_TYPE_PTR: u16 = 12;
const RR_TYPE_TXT: u16 = 16;
const RR_TYPE_AAAA: u16 = 28;
const RR_TYPE_SRV: u16 = 33;

const K_DNS_SERVICE_ERR_NO_ERROR: c_int = 0;
const K_DNS_SERVICE_ERR_UNKNOWN: c_int = -65537;
const K_DNS_SERVICE_ERR_BAD_PARAM: c_int = -65540;
const K_DNS_SERVICE_FLAGS_ADD: u32 = 0x2;
const K_DNS_SERVICE_FLAGS_SHARE_CONNECTION: u32 = 0x4000;
const K_DNS_SERVICE_PROTOCOL_IPV4: u32 = 0x01;
const K_DNS_SERVICE_PROTOCOL_IPV6: u32 = 0x02;

#[repr(C)]
struct DarwinSockAddrIn {
    sin_len: u8,
    sin_family: u8,
    sin_port: u16,
    sin_addr: [u8; 4],
    sin_zero: [u8; 8],
}

#[repr(C)]
struct DarwinSockAddrIn6 {
    sin6_len: u8,
    sin6_family: u8,
    sin6_port: u16,
    sin6_flowinfo: u32,
    sin6_addr: [u8; 16],
    sin6_scope_id: u32,
}

#[repr(C)]
struct LinuxIfAddrs {
    ifa_next: *mut LinuxIfAddrs,
    ifa_name: *mut c_char,
    ifa_flags: u32,
    _pad0: u32,
    ifa_addr: *mut u8,
    ifa_netmask: *mut u8,
    ifa_ifu: *mut u8,
    ifa_data: *mut c_void,
}

#[repr(C)]
struct LinuxSockAddrIn {
    sin_family: u16,
    sin_port: u16,
    sin_addr: u32,
    sin_zero: [u8; 8],
}

unsafe extern "C" {
    fn socket(domain: c_int, sock_type: c_int, protocol: c_int) -> c_int;
    fn bind(sockfd: c_int, addr: *const u8, addrlen: u32) -> c_int;
    fn setsockopt(
        sockfd: c_int,
        level: c_int,
        optname: c_int,
        optval: *const c_void,
        optlen: u32,
    ) -> c_int;
    fn pipe(fds: *mut c_int) -> c_int;
    fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
    fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;
    fn write(fd: c_int, buf: *const c_void, count: usize) -> isize;
    fn close(fd: c_int) -> c_int;
    #[link_name = "getifaddrs"]
    fn host_getifaddrs(ifap: *mut *mut LinuxIfAddrs) -> c_int;
    #[link_name = "freeifaddrs"]
    fn host_freeifaddrs(ifa: *mut LinuxIfAddrs);
}

#[derive(Clone)]
struct CachedPtr {
    service_name: String,
    regtype_dot: String,
    domain_dot: String,
    fullname_key: String,
}

#[derive(Clone)]
struct CachedSrv {
    fullname: String,
    hosttarget_dot: String,
    port: u16,
}

#[derive(Clone)]
struct CachedTxt {
    data: Vec<u8>,
}

#[derive(Clone)]
struct CachedAddr {
    rdata: Vec<u8>,
    ttl: u32,
}

#[derive(Default)]
struct MdnsCache {
    /// Key: lowercase canonical `<regtype>.<domain>` (without trailing dot)
    ptrs: HashMap<String, Vec<CachedPtr>>,
    /// Key: lowercase unescaped service instance fullname (without trailing dot)
    srvs: HashMap<String, CachedSrv>,
    /// Key: lowercase unescaped service instance fullname (without trailing dot)
    txts: HashMap<String, CachedTxt>,
    /// Key: lowercase hostname (without trailing dot)
    addrs_v4: HashMap<String, Vec<CachedAddr>>,
    /// Key: lowercase hostname (without trailing dot)
    addrs_v6: HashMap<String, Vec<CachedAddr>>,
}

#[derive(Clone)]
enum PendingEvent {
    Browse {
        service_name: String,
        regtype: String,
        domain: String,
    },
    Resolve {
        fullname: String,
        hosttarget: String,
        port: u16,
        txt: Vec<u8>,
    },
    Query {
        fullname: String,
        rrtype: u16,
        rdata: Vec<u8>,
        ttl: u32,
    },
    AddrInfo {
        hostname: String,
        v4: Option<[u8; 4]>,
        v6: Option<[u8; 16]>,
        ttl: u32,
    },
}

enum HandleKind {
    SharedConn {
        children: Mutex<Vec<(usize, Arc<ServiceHandle>)>>,
    },
    Browse {
        regtype_key: String,
        query_name: String,
        cb: usize,
        ctx: usize,
    },
    Resolve {
        fullname_key: String,
        service_name: String,
        regtype_dot: String,
        domain_dot: String,
        cb: usize,
        ctx: usize,
    },
    Query {
        host_key: String,
        query_name: String,
        rrtype: u16,
        cb: usize,
        ctx: usize,
    },
    AddrInfo {
        host_key: String,
        query_name: String,
        protocol: u32,
        cb: usize,
        ctx: usize,
    },
    Noop,
}

struct ServiceHandle {
    read_fd: c_int,
    write_fd: c_int,
    parent: Option<Arc<ServiceHandle>>,
    closed: AtomicBool,
    kind: HandleKind,
    queue: Mutex<VecDeque<PendingEvent>>,
    reported: Mutex<HashSet<String>>,
    retry_state: Mutex<(u8, Instant)>,
    resolved_with_txt: AtomicBool,
}

impl Drop for ServiceHandle {
    fn drop(&mut self) {
        if self.read_fd >= 0 {
            unsafe { close(self.read_fd) };
        }
        if self.write_fd >= 0 && self.write_fd != self.read_fd {
            unsafe { close(self.write_fd) };
        }
    }
}

impl ServiceHandle {
    fn wake(&self) {
        if self.closed.load(Ordering::Acquire) {
            return;
        }
        if let Some(ref p) = self.parent {
            p.wake();
            return;
        }
        if self.write_fd >= 0 {
            let b = 1u8;
            unsafe {
                let _ = write(self.write_fd, (&raw const b) as *const c_void, 1);
            }
        }
    }

    fn push_event(&self, key: String, ev: PendingEvent) {
        if self.closed.load(Ordering::Acquire) {
            return;
        }
        {
            let mut rep = self.reported.lock().unwrap();
            if !rep.insert(key) {
                return;
            }
        }
        {
            let mut q = self.queue.lock().unwrap();
            q.push_back(ev);
        }
        self.wake();
    }
}

/// Raw pointer wrapper boxed on C heap and returned as `DNSServiceRef`.
struct ServiceRefBox {
    handle: Arc<ServiceHandle>,
}

struct MdnsEngine {
    sock: Option<UdpSocket>,
    cache: Mutex<MdnsCache>,
    handles: Mutex<Vec<Arc<ServiceHandle>>>,
    send_lock: Mutex<()>,
}

static ENGINE: OnceLock<Arc<MdnsEngine>> = OnceLock::new();

fn create_nonblocking_pipe() -> Option<(c_int, c_int)> {
    const F_GETFL: c_int = 3;
    const F_SETFL: c_int = 4;
    const O_NONBLOCK: c_int = 0x800;
    let mut fds = [-1i32; 2];
    if unsafe { pipe(fds.as_mut_ptr()) } != 0 {
        return None;
    }
    for &fd in &fds {
        let fl = unsafe { fcntl(fd, F_GETFL) };
        if fl >= 0 {
            unsafe { fcntl(fd, F_SETFL, fl | O_NONBLOCK) };
        }
    }
    Some((fds[0], fds[1]))
}

fn enumerate_multicast_ipv4_addrs() -> Vec<Ipv4Addr> {
    const IFF_UP: u32 = 0x1;
    const IFF_LOOPBACK: u32 = 0x8;
    const IFF_MULTICAST: u32 = 0x1000;
    const AF_INET: u16 = 2;

    let mut head: *mut LinuxIfAddrs = core::ptr::null_mut();
    if unsafe { host_getifaddrs(&mut head) } != 0 || head.is_null() {
        return Vec::new();
    }

    let mut addrs = Vec::new();
    let mut cur = head;
    while !cur.is_null() {
        let node = unsafe { &*cur };
        cur = node.ifa_next;

        if node.ifa_addr.is_null() {
            continue;
        }
        if (node.ifa_flags & IFF_UP) == 0
            || (node.ifa_flags & IFF_LOOPBACK) != 0
            || (node.ifa_flags & IFF_MULTICAST) == 0
        {
            continue;
        }

        let sa_family = unsafe { u16::from_ne_bytes([*node.ifa_addr, *node.ifa_addr.add(1)]) };
        if sa_family != AF_INET {
            continue;
        }

        let sin = unsafe { &*(node.ifa_addr as *const LinuxSockAddrIn) };
        let ip = Ipv4Addr::from(sin.sin_addr.to_ne_bytes());
        if ip.is_unspecified() || ip.is_loopback() {
            continue;
        }
        if !addrs.contains(&ip) {
            addrs.push(ip);
        }
    }

    unsafe { host_freeifaddrs(head) };
    addrs
}

fn open_mdns_udp_socket() -> Option<UdpSocket> {
    const AF_INET: c_int = 2;
    const SOCK_DGRAM: c_int = 2;
    const SOL_SOCKET: c_int = 1;
    const SO_REUSEADDR: c_int = 2;
    const SO_REUSEPORT: c_int = 15;

    let fd = unsafe { socket(AF_INET, SOCK_DGRAM, 0) };
    if fd < 0 {
        return None;
    }
    let one: c_int = 1;
    unsafe {
        setsockopt(
            fd,
            SOL_SOCKET,
            SO_REUSEADDR,
            (&raw const one) as *const c_void,
            4,
        );
        setsockopt(
            fd,
            SOL_SOCKET,
            SO_REUSEPORT,
            (&raw const one) as *const c_void,
            4,
        );
    }

    let mut sa = LinuxSockAddrIn {
        sin_family: AF_INET as u16,
        sin_port: MDNS_PORT.to_be(),
        sin_addr: 0,
        sin_zero: [0; 8],
    };
    let mut bound = unsafe {
        bind(
            fd,
            (&raw const sa) as *const u8,
            core::mem::size_of::<LinuxSockAddrIn>() as u32,
        )
    } == 0;
    if !bound {
        sa.sin_port = 0;
        bound = unsafe {
            bind(
                fd,
                (&raw const sa) as *const u8,
                core::mem::size_of::<LinuxSockAddrIn>() as u32,
            )
        } == 0;
    }
    if !bound {
        unsafe { close(fd) };
        return None;
    }

    let sock = unsafe { UdpSocket::from_raw_fd(fd) };
    let ifaces = enumerate_multicast_ipv4_addrs();
    if ifaces.is_empty() {
        let _ = sock.join_multicast_v4(&MDNS_ADDR, &Ipv4Addr::UNSPECIFIED);
    } else {
        for iface_ip in ifaces {
            let _ = sock.join_multicast_v4(&MDNS_ADDR, &iface_ip);
        }
    }
    let _ = sock.set_multicast_loop_v4(true);
    let _ = sock.set_read_timeout(Some(Duration::from_millis(120)));
    Some(sock)
}

fn engine() -> &'static Arc<MdnsEngine> {
    ENGINE.get_or_init(|| {
        let sock = open_mdns_udp_socket();
        let eng = Arc::new(MdnsEngine {
            sock,
            cache: Mutex::new(MdnsCache::default()),
            handles: Mutex::new(Vec::new()),
            send_lock: Mutex::new(()),
        });
        let bg = Arc::clone(&eng);
        let _ = std::thread::Builder::new()
            .name("macrun-mdns".to_string())
            .spawn(move || mdns_recv_loop(bg));
        eng
    })
}

fn mdns_recv_loop(eng: Arc<MdnsEngine>) {
    let Some(ref sock) = eng.sock else {
        return;
    };
    let mut buf = [0u8; 4096];
    loop {
        if let Ok((n, _src)) = sock.recv_from(&mut buf) {
            if n >= 12 {
                process_mdns_packet(&eng, &buf[..n]);
            }
        }
        requery_pending_handles(&eng);
    }
}

fn requery_pending_handles(eng: &MdnsEngine) {
    let now = Instant::now();
    let queries: Vec<(String, u16)> = {
        let handles = eng.handles.lock().unwrap();
        let mut out = Vec::new();
        for h in handles.iter() {
            if h.closed.load(Ordering::Acquire) {
                continue;
            }
            match &h.kind {
                HandleKind::Noop | HandleKind::SharedConn { .. } => continue,
                HandleKind::Resolve { .. } if h.resolved_with_txt.load(Ordering::Acquire) => {
                    continue;
                }
                _ => {}
            }
            {
                let mut rs = h.retry_state.lock().unwrap();
                if rs.0 >= MDNS_MAX_RETRIES
                    || now.saturating_duration_since(rs.1) < MDNS_RETRY_INTERVAL
                {
                    continue;
                }
                rs.0 = rs.0.saturating_add(1);
                rs.1 = now;
            }
            match &h.kind {
                HandleKind::Browse { query_name, .. } => out.push((query_name.clone(), RR_TYPE_PTR)),
                HandleKind::Resolve {
                    service_name,
                    regtype_dot,
                    domain_dot,
                    ..
                } => {
                    let full = format!("{service_name}.{regtype_dot}{domain_dot}");
                    out.push((full.clone(), RR_TYPE_SRV));
                    out.push((full, RR_TYPE_TXT));
                }
                HandleKind::Query {
                    query_name, rrtype, ..
                } => out.push((query_name.clone(), *rrtype)),
                HandleKind::AddrInfo {
                    query_name,
                    protocol,
                    ..
                } => {
                    if *protocol == 0 || (*protocol & K_DNS_SERVICE_PROTOCOL_IPV4) != 0 {
                        out.push((query_name.clone(), RR_TYPE_A));
                    }
                    if *protocol == 0 || (*protocol & K_DNS_SERVICE_PROTOCOL_IPV6) != 0 {
                        out.push((query_name.clone(), RR_TYPE_AAAA));
                    }
                }
                HandleKind::Noop | HandleKind::SharedConn { .. } => {}
            }
        }
        out
    };
    for (qname, qtype) in queries {
        send_mdns_query(eng, &qname, qtype);
    }
}

fn trim_dot_lower(s: &str) -> String {
    unescape_dns_str(s).trim_end_matches('.').to_ascii_lowercase()
}

fn ensure_trailing_dot(s: &str) -> String {
    if s.is_empty() {
        String::new()
    } else if s.ends_with('.') {
        s.to_string()
    } else {
        format!("{s}.")
    }
}

/// Unescape Bonjour `\ddd` / `\.` / `\\` escapes inside labels or fullnames.
fn unescape_dns_str(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            if i + 3 < bytes.len()
                && bytes[i + 1].is_ascii_digit()
                && bytes[i + 2].is_ascii_digit()
                && bytes[i + 3].is_ascii_digit()
            {
                if let Ok(val) = core::str::from_utf8(&bytes[i + 1..i + 4]).unwrap_or("").parse::<u8>() {
                    out.push(val);
                    i += 4;
                    continue;
                }
            }
            out.push(bytes[i + 1]);
            i += 2;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn build_mdns_query(name: &str, rrtype: u16, unicast_reply: bool) -> Vec<u8> {
    let mut pkt = Vec::with_capacity(64);
    pkt.extend_from_slice(&[0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0]);
    for label in name.trim_end_matches('.').split('.').filter(|l| !l.is_empty()) {
        let lb = label.as_bytes();
        let l = lb.len().min(63);
        pkt.push(l as u8);
        pkt.extend_from_slice(&lb[..l]);
    }
    pkt.push(0);
    pkt.extend_from_slice(&rrtype.to_be_bytes());
    let qclass: u16 = if unicast_reply { 0x8001 } else { 0x0001 };
    pkt.extend_from_slice(&qclass.to_be_bytes());
    pkt
}

fn send_mdns_query(eng: &MdnsEngine, name: &str, rrtype: u16) {
    const IPPROTO_IP: c_int = 0;
    const IP_MULTICAST_IF: c_int = 32;

    let Some(ref sock) = eng.sock else {
        return;
    };
    let target = SocketAddrV4::new(MDNS_ADDR, MDNS_PORT);
    let qu = build_mdns_query(name, rrtype, true);
    let qm = build_mdns_query(name, rrtype, false);
    let ifaces = enumerate_multicast_ipv4_addrs();

    let _guard = eng.send_lock.lock().unwrap();
    if ifaces.is_empty() {
        let _ = sock.send_to(&qu, target);
        let _ = sock.send_to(&qm, target);
        return;
    }

    let fd = sock.as_raw_fd();
    for iface_ip in ifaces {
        let in_addr_be = u32::from(iface_ip).to_be();
        unsafe {
            setsockopt(
                fd,
                IPPROTO_IP,
                IP_MULTICAST_IF,
                (&raw const in_addr_be) as *const c_void,
                4,
            );
        }
        let _ = sock.send_to(&qu, target);
        let _ = sock.send_to(&qm, target);
    }
    let zero: u32 = 0;
    unsafe {
        setsockopt(
            fd,
            IPPROTO_IP,
            IP_MULTICAST_IF,
            (&raw const zero) as *const c_void,
            4,
        );
    }
}

/// Parse a DNS wire name starting at `offset`, returning `(labels, next_offset)`.
fn parse_dns_name(pkt: &[u8], offset: usize) -> Option<(Vec<String>, usize)> {
    let mut labels = Vec::new();
    let mut cur = offset;
    let mut next_after_name = None;
    let mut jumps = 0usize;

    loop {
        if cur >= pkt.len() || jumps > 32 {
            return None;
        }
        let len_byte = pkt[cur];
        if len_byte == 0 {
            if next_after_name.is_none() {
                next_after_name = Some(cur + 1);
            }
            break;
        }
        if (len_byte & 0xc0) == 0xc0 {
            if cur + 1 >= pkt.len() {
                return None;
            }
            let ptr = (((len_byte & 0x3f) as usize) << 8) | (pkt[cur + 1] as usize);
            if next_after_name.is_none() {
                next_after_name = Some(cur + 2);
            }
            cur = ptr;
            jumps += 1;
            continue;
        }
        let llen = (len_byte & 0x3f) as usize;
        cur += 1;
        if cur + llen > pkt.len() {
            return None;
        }
        labels.push(String::from_utf8_lossy(&pkt[cur..cur + llen]).into_owned());
        cur += llen;
    }

    Some((labels, next_after_name?))
}

fn split_service_labels(labels: &[String]) -> Option<(String, String, String)> {
    if labels.len() < 3 {
        return None;
    }
    let service_name = labels[0].clone();
    // Standard Bonjour names end in a domain label like `local` (or multi-label domain)
    // after `_service._proto`, so split at the first `_`-prefixed proto sequence when possible.
    let domain_start = if labels.len() >= 4 && labels[1].starts_with('_') && labels[2].starts_with('_') {
        3
    } else {
        labels.len() - 1
    };
    let regtype_dot = format!("{}.", labels[1..domain_start].join("."));
    let domain_dot = format!("{}.", labels[domain_start..].join("."));
    Some((service_name, regtype_dot, domain_dot))
}

#[allow(clippy::too_many_arguments)]
fn parse_mdns_records(
    pkt: &[u8],
    out_ptrs: &mut Vec<(String, CachedPtr)>,
    out_srvs: &mut Vec<(String, CachedSrv)>,
    out_txts: &mut Vec<(String, CachedTxt)>,
    out_v4: &mut Vec<(String, CachedAddr)>,
    out_v6: &mut Vec<(String, CachedAddr)>,
) -> bool {
    if pkt.len() < 12 {
        return false;
    }
    let flags = u16::from_be_bytes([pkt[2], pkt[3]]);
    if (flags & 0x8000) == 0 {
        return false; // Ignore DNS queries
    }
    let qdcount = u16::from_be_bytes([pkt[4], pkt[5]]) as usize;
    let ancount = u16::from_be_bytes([pkt[6], pkt[7]]) as usize;
    let nscount = u16::from_be_bytes([pkt[8], pkt[9]]) as usize;
    let arcount = u16::from_be_bytes([pkt[10], pkt[11]]) as usize;

    let mut pos = 12usize;
    for _ in 0..qdcount {
        let Some((_qlabels, next)) = parse_dns_name(pkt, pos) else {
            return false;
        };
        if next + 4 > pkt.len() {
            return false;
        }
        pos = next + 4;
    }

    let total_rr = ancount.saturating_add(nscount).saturating_add(arcount);
    for _ in 0..total_rr {
        if pos >= pkt.len() {
            break;
        }
        let Some((owner_labels, next)) = parse_dns_name(pkt, pos) else {
            break;
        };
        if next + 10 > pkt.len() {
            break;
        }
        let rrtype = u16::from_be_bytes([pkt[next], pkt[next + 1]]);
        let rrclass = u16::from_be_bytes([pkt[next + 2], pkt[next + 3]]) & 0x7fff;
        let ttl = u32::from_be_bytes([pkt[next + 4], pkt[next + 5], pkt[next + 6], pkt[next + 7]]);
        let rdlen = u16::from_be_bytes([pkt[next + 8], pkt[next + 9]]) as usize;
        let rdata_off = next + 10;
        if rdata_off + rdlen > pkt.len() {
            break;
        }
        let rdata = &pkt[rdata_off..rdata_off + rdlen];
        let owner_key = owner_labels.join(".").to_ascii_lowercase();

        if rrclass == 1 {
            match rrtype {
                RR_TYPE_PTR => {
                    if let Some((target_labels, _)) = parse_dns_name(pkt, rdata_off) {
                        if let Some((service_name, regtype_dot, domain_dot)) =
                            split_service_labels(&target_labels)
                        {
                            let fullname = format!("{service_name}.{regtype_dot}{domain_dot}");
                            let fullname_key = fullname.trim_end_matches('.').to_ascii_lowercase();
                            out_ptrs.push((
                                owner_key,
                                CachedPtr {
                                    service_name,
                                    regtype_dot,
                                    domain_dot,
                                    fullname_key,
                                },
                            ));
                        }
                    }
                }
                RR_TYPE_SRV if rdlen >= 6 => {
                    let port = u16::from_be_bytes([rdata[4], rdata[5]]);
                    if let Some((host_labels, _)) = parse_dns_name(pkt, rdata_off + 6) {
                        let hosttarget_dot = format!("{}.", host_labels.join("."));
                        let fullname = format!("{}.", owner_labels.join("."));
                        out_srvs.push((
                            owner_key,
                            CachedSrv {
                                fullname,
                                hosttarget_dot,
                                port,
                            },
                        ));
                    }
                }
                RR_TYPE_TXT => {
                    out_txts.push((
                        owner_key,
                        CachedTxt {
                            data: rdata.to_vec(),
                        },
                    ));
                }
                RR_TYPE_A if rdlen == 4 => {
                    out_v4.push((
                        owner_key,
                        CachedAddr {
                            rdata: rdata.to_vec(),
                            ttl: ttl.max(120),
                        },
                    ));
                }
                RR_TYPE_AAAA if rdlen == 16 => {
                    out_v6.push((
                        owner_key,
                        CachedAddr {
                            rdata: rdata.to_vec(),
                            ttl: ttl.max(120),
                        },
                    ));
                }
                _ => {}
            }
        }
        pos = rdata_off + rdlen;
    }
    true
}

fn process_mdns_packet(eng: &MdnsEngine, pkt: &[u8]) {
    let mut ptrs = Vec::new();
    let mut srvs = Vec::new();
    let mut txts = Vec::new();
    let mut v4s = Vec::new();
    let mut v6s = Vec::new();
    if !parse_mdns_records(pkt, &mut ptrs, &mut srvs, &mut txts, &mut v4s, &mut v6s) {
        return;
    }

    {
        let mut cache = eng.cache.lock().unwrap();
        for (k, p) in ptrs {
            let list = cache.ptrs.entry(k).or_default();
            if !list.iter().any(|e| e.fullname_key == p.fullname_key) {
                list.push(p);
            }
        }
        for (k, s) in srvs {
            cache.srvs.insert(k, s);
        }
        for (k, t) in txts {
            cache.txts.insert(k, t);
        }
        for (k, a) in v4s {
            let list = cache.addrs_v4.entry(k).or_default();
            if !list.iter().any(|e| e.rdata == a.rdata) {
                list.push(a);
            }
        }
        for (k, a) in v6s {
            let list = cache.addrs_v6.entry(k).or_default();
            if !list.iter().any(|e| e.rdata == a.rdata) {
                list.push(a);
            }
        }
    }

    let handles_snapshot: Vec<Arc<ServiceHandle>> = eng.handles.lock().unwrap().clone();
    let cache = eng.cache.lock().unwrap();
    for h in handles_snapshot {
        dispatch_cache_for_handle(&h, &cache);
    }
}

fn dispatch_cache_for_handle(h: &ServiceHandle, cache: &MdnsCache) {
    if h.closed.load(Ordering::Acquire) {
        return;
    }
    match &h.kind {
        HandleKind::Browse { regtype_key, .. } => {
            if let Some(items) = cache.ptrs.get(regtype_key) {
                for p in items {
                    h.push_event(
                        p.fullname_key.clone(),
                        PendingEvent::Browse {
                            service_name: p.service_name.clone(),
                            regtype: p.regtype_dot.clone(),
                            domain: p.domain_dot.clone(),
                        },
                    );
                }
            }
        }
        HandleKind::Resolve {
            fullname_key, ..
        } => {
            if let Some(s) = cache.srvs.get(fullname_key) {
                let txt = cache
                    .txts
                    .get(fullname_key)
                    .map(|t| t.data.clone())
                    .unwrap_or_default();
                if !txt.is_empty() {
                    h.resolved_with_txt.store(true, Ordering::Release);
                }
                h.push_event(
                    format!("{fullname_key}:{}:{}:{:?}", s.hosttarget_dot, s.port, txt),
                    PendingEvent::Resolve {
                        fullname: s.fullname.clone(),
                        hosttarget: s.hosttarget_dot.clone(),
                        port: s.port,
                        txt,
                    },
                );
            }
        }
        HandleKind::Query {
            host_key, rrtype, ..
        } => {
            if *rrtype == RR_TYPE_A {
                if let Some(addrs) = cache.addrs_v4.get(host_key) {
                    for a in addrs {
                        let dedup = format!("A:{host_key}:{:?}", a.rdata);
                        h.push_event(
                            dedup,
                            PendingEvent::Query {
                                fullname: ensure_trailing_dot(host_key),
                                rrtype: RR_TYPE_A,
                                rdata: a.rdata.clone(),
                                ttl: a.ttl,
                            },
                        );
                    }
                }
            } else if *rrtype == RR_TYPE_AAAA {
                if let Some(addrs) = cache.addrs_v6.get(host_key) {
                    for a in addrs {
                        let dedup = format!("AAAA:{host_key}:{:?}", a.rdata);
                        h.push_event(
                            dedup,
                            PendingEvent::Query {
                                fullname: ensure_trailing_dot(host_key),
                                rrtype: RR_TYPE_AAAA,
                                rdata: a.rdata.clone(),
                                ttl: a.ttl,
                            },
                        );
                    }
                }
            } else if *rrtype == RR_TYPE_TXT {
                if let Some(txt) = cache.txts.get(host_key) {
                    let dedup = format!("TXT:{host_key}:{}", txt.data.len());
                    h.push_event(
                        dedup,
                        PendingEvent::Query {
                            fullname: ensure_trailing_dot(host_key),
                            rrtype: RR_TYPE_TXT,
                            rdata: txt.data.clone(),
                            ttl: 120,
                        },
                    );
                }
            } else if *rrtype == RR_TYPE_SRV {
                if let Some(s) = cache.srvs.get(host_key) {
                    let mut rdata = Vec::new();
                    rdata.extend_from_slice(&0u16.to_be_bytes());
                    rdata.extend_from_slice(&0u16.to_be_bytes());
                    rdata.extend_from_slice(&s.port.to_be_bytes());
                    for label in s.hosttarget_dot.trim_end_matches('.').split('.').filter(|l| !l.is_empty()) {
                        let lb = label.as_bytes();
                        let l = lb.len().min(63);
                        rdata.push(l as u8);
                        rdata.extend_from_slice(&lb[..l]);
                    }
                    rdata.push(0);
                    let dedup = format!("SRV:{host_key}:{}", s.port);
                    h.push_event(
                        dedup,
                        PendingEvent::Query {
                            fullname: ensure_trailing_dot(host_key),
                            rrtype: RR_TYPE_SRV,
                            rdata,
                            ttl: 120,
                        },
                    );
                }
            }
        }
        HandleKind::AddrInfo {
            host_key,
            protocol,
            ..
        } => {
            let want_v4 = *protocol == 0 || (*protocol & K_DNS_SERVICE_PROTOCOL_IPV4) != 0;
            let want_v6 = *protocol == 0 || (*protocol & K_DNS_SERVICE_PROTOCOL_IPV6) != 0;
            if want_v4 {
                if let Some(addrs) = cache.addrs_v4.get(host_key) {
                    for a in addrs {
                        if let Ok(ip) = <[u8; 4]>::try_from(a.rdata.as_slice()) {
                            h.push_event(
                                format!("AddrV4:{host_key}:{ip:?}"),
                                PendingEvent::AddrInfo {
                                    hostname: ensure_trailing_dot(host_key),
                                    v4: Some(ip),
                                    v6: None,
                                    ttl: a.ttl,
                                },
                            );
                        }
                    }
                }
            }
            if want_v6 {
                if let Some(addrs) = cache.addrs_v6.get(host_key) {
                    for a in addrs {
                        if let Ok(ip) = <[u8; 16]>::try_from(a.rdata.as_slice()) {
                            h.push_event(
                                format!("AddrV6:{host_key}:{ip:?}"),
                                PendingEvent::AddrInfo {
                                    hostname: ensure_trailing_dot(host_key),
                                    v4: None,
                                    v6: Some(ip),
                                    ttl: a.ttl,
                                },
                            );
                        }
                    }
                }
            }
        }
        HandleKind::Noop | HandleKind::SharedConn { .. } => {}
    }
}

fn cstr_opt(p: *const c_char) -> Option<String> {
    if p.is_null() {
        None
    } else {
        Some(unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned())
    }
}

fn install_service_ref(
    sd_ref: *mut *mut c_void,
    flags: u32,
    kind: HandleKind,
) -> Result<Arc<ServiceHandle>, c_int> {
    if sd_ref.is_null() {
        return Err(K_DNS_SERVICE_ERR_BAD_PARAM);
    }
    let initial_queries = if matches!(kind, HandleKind::Noop | HandleKind::SharedConn { .. }) {
        u8::MAX
    } else {
        1
    };
    if (flags & K_DNS_SERVICE_FLAGS_SHARE_CONNECTION) != 0 {
        let parent_ptr = unsafe { *sd_ref };
        if parent_ptr.is_null() {
            return Err(K_DNS_SERVICE_ERR_BAD_PARAM);
        }
        let parent = Arc::clone(&unsafe { &*(parent_ptr as *const ServiceRefBox) }.handle);
        if !matches!(parent.kind, HandleKind::SharedConn { .. }) {
            return Err(K_DNS_SERVICE_ERR_BAD_PARAM);
        }
        let child = Arc::new(ServiceHandle {
            read_fd: -1,
            write_fd: -1,
            parent: Some(Arc::clone(&parent)),
            closed: AtomicBool::new(false),
            kind,
            queue: Mutex::new(VecDeque::new()),
            reported: Mutex::new(HashSet::new()),
            retry_state: Mutex::new((initial_queries, Instant::now())),
            resolved_with_txt: AtomicBool::new(false),
        });
        let boxed = Box::new(ServiceRefBox {
            handle: Arc::clone(&child),
        });
        let child_ptr = Box::into_raw(boxed) as *mut c_void;
        if let HandleKind::SharedConn { ref children } = parent.kind {
            children.lock().unwrap().push((child_ptr as usize, Arc::clone(&child)));
        }
        unsafe { *sd_ref = child_ptr };
        return Ok(child);
    }
    let Some((read_fd, write_fd)) = create_nonblocking_pipe() else {
        return Err(K_DNS_SERVICE_ERR_UNKNOWN);
    };
    let handle = Arc::new(ServiceHandle {
        read_fd,
        write_fd,
        parent: None,
        closed: AtomicBool::new(false),
        kind,
        queue: Mutex::new(VecDeque::new()),
        reported: Mutex::new(HashSet::new()),
        retry_state: Mutex::new((initial_queries, Instant::now())),
        resolved_with_txt: AtomicBool::new(false),
    });
    let boxed = Box::new(ServiceRefBox {
        handle: Arc::clone(&handle),
    });
    unsafe { *sd_ref = Box::into_raw(boxed) as *mut c_void };
    Ok(handle)
}

pub extern "C" fn dns_service_create_connection(sd_ref: *mut *mut c_void) -> c_int {
    match install_service_ref(
        sd_ref,
        0,
        HandleKind::SharedConn {
            children: Mutex::new(Vec::new()),
        },
    ) {
        Ok(_) => K_DNS_SERVICE_ERR_NO_ERROR,
        Err(rc) => rc,
    }
}

pub extern "C" fn dns_service_browse(
    sd_ref: *mut *mut c_void,
    flags: u32,
    _interface_index: u32,
    regtype: *const c_char,
    domain: *const c_char,
    callback: *const c_void,
    context: *mut c_void,
) -> c_int {
    let Some(regtype_raw) = cstr_opt(regtype) else {
        return K_DNS_SERVICE_ERR_BAD_PARAM;
    };
    let domain_raw = cstr_opt(domain)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "local.".to_string());
    let regtype_trim = regtype_raw.trim_end_matches('.');
    let domain_trim = domain_raw.trim_end_matches('.');
    let query_name = format!("{regtype_trim}.{domain_trim}.");
    let regtype_key = query_name.trim_end_matches('.').to_ascii_lowercase();

    let handle = match install_service_ref(
        sd_ref,
        flags,
        HandleKind::Browse {
            regtype_key,
            query_name: query_name.clone(),
            cb: callback as usize,
            ctx: context as usize,
        },
    ) {
        Ok(h) => h,
        Err(rc) => return rc,
    };

    let eng = engine();
    eng.handles.lock().unwrap().push(Arc::clone(&handle));
    {
        let cache = eng.cache.lock().unwrap();
        dispatch_cache_for_handle(&handle, &cache);
    }
    send_mdns_query(eng, &query_name, RR_TYPE_PTR);
    K_DNS_SERVICE_ERR_NO_ERROR
}

pub extern "C" fn dns_service_resolve(
    sd_ref: *mut *mut c_void,
    flags: u32,
    _interface_index: u32,
    name: *const c_char,
    regtype: *const c_char,
    domain: *const c_char,
    callback: *const c_void,
    context: *mut c_void,
) -> c_int {
    let (Some(name_raw), Some(regtype_raw), Some(domain_raw)) =
        (cstr_opt(name), cstr_opt(regtype), cstr_opt(domain))
    else {
        return K_DNS_SERVICE_ERR_BAD_PARAM;
    };
    let service_name = unescape_dns_str(&name_raw);
    let regtype_dot = ensure_trailing_dot(&unescape_dns_str(&regtype_raw));
    let domain_dot = ensure_trailing_dot(&unescape_dns_str(&domain_raw));
    let query_name = format!("{service_name}.{regtype_dot}{domain_dot}");
    let fullname_key = query_name.trim_end_matches('.').to_ascii_lowercase();

    let handle = match install_service_ref(
        sd_ref,
        flags,
        HandleKind::Resolve {
            fullname_key,
            service_name,
            regtype_dot,
            domain_dot,
            cb: callback as usize,
            ctx: context as usize,
        },
    ) {
        Ok(h) => h,
        Err(rc) => return rc,
    };

    let eng = engine();
    eng.handles.lock().unwrap().push(Arc::clone(&handle));
    {
        let cache = eng.cache.lock().unwrap();
        dispatch_cache_for_handle(&handle, &cache);
    }
    send_mdns_query(eng, &query_name, RR_TYPE_SRV);
    send_mdns_query(eng, &query_name, RR_TYPE_TXT);
    K_DNS_SERVICE_ERR_NO_ERROR
}

pub extern "C" fn dns_service_query_record(
    sd_ref: *mut *mut c_void,
    flags: u32,
    _interface_index: u32,
    fullname: *const c_char,
    rrtype: u16,
    _rrclass: u16,
    callback: *const c_void,
    context: *mut c_void,
) -> c_int {
    let Some(full_raw) = cstr_opt(fullname) else {
        return K_DNS_SERVICE_ERR_BAD_PARAM;
    };
    let query_name = ensure_trailing_dot(&unescape_dns_str(&full_raw));
    let host_key = trim_dot_lower(&full_raw);

    let handle = match install_service_ref(
        sd_ref,
        flags,
        HandleKind::Query {
            host_key,
            query_name: query_name.clone(),
            rrtype,
            cb: callback as usize,
            ctx: context as usize,
        },
    ) {
        Ok(h) => h,
        Err(rc) => return rc,
    };

    let eng = engine();
    eng.handles.lock().unwrap().push(Arc::clone(&handle));
    {
        let cache = eng.cache.lock().unwrap();
        dispatch_cache_for_handle(&handle, &cache);
    }
    send_mdns_query(eng, &query_name, rrtype);
    K_DNS_SERVICE_ERR_NO_ERROR
}

pub extern "C" fn dns_service_get_addr_info(
    sd_ref: *mut *mut c_void,
    flags: u32,
    _interface_index: u32,
    protocol: u32,
    hostname: *const c_char,
    callback: *const c_void,
    context: *mut c_void,
) -> c_int {
    let Some(host_raw) = cstr_opt(hostname) else {
        return K_DNS_SERVICE_ERR_BAD_PARAM;
    };
    let query_name = ensure_trailing_dot(&unescape_dns_str(&host_raw));
    let host_key = trim_dot_lower(&host_raw);

    let handle = match install_service_ref(
        sd_ref,
        flags,
        HandleKind::AddrInfo {
            host_key,
            query_name: query_name.clone(),
            protocol,
            cb: callback as usize,
            ctx: context as usize,
        },
    ) {
        Ok(h) => h,
        Err(rc) => return rc,
    };

    let eng = engine();
    eng.handles.lock().unwrap().push(Arc::clone(&handle));
    {
        let cache = eng.cache.lock().unwrap();
        dispatch_cache_for_handle(&handle, &cache);
    }
    if protocol == 0 || (protocol & K_DNS_SERVICE_PROTOCOL_IPV4) != 0 {
        send_mdns_query(eng, &query_name, RR_TYPE_A);
    }
    if protocol == 0 || (protocol & K_DNS_SERVICE_PROTOCOL_IPV6) != 0 {
        send_mdns_query(eng, &query_name, RR_TYPE_AAAA);
    }
    K_DNS_SERVICE_ERR_NO_ERROR
}

pub extern "C" fn dns_service_register(
    sd_ref: *mut *mut c_void,
    flags: u32,
    _interface_index: u32,
    _name: *const c_char,
    _regtype: *const c_char,
    _domain: *const c_char,
    _host: *const c_char,
    _port: u16,
    _txt_len: u16,
    _txt_record: *const c_void,
    _callback: *const c_void,
    _context: *mut c_void,
) -> c_int {
    if let Err(rc) = install_service_ref(sd_ref, flags, HandleKind::Noop) {
        return rc;
    }
    K_DNS_SERVICE_ERR_NO_ERROR
}

pub extern "C" fn dns_service_construct_full_name(
    full_name: *mut c_char,
    service: *const c_char,
    regtype: *const c_char,
    domain: *const c_char,
) -> c_int {
    if full_name.is_null() || regtype.is_null() || domain.is_null() {
        return K_DNS_SERVICE_ERR_BAD_PARAM;
    }
    let reg = cstr_opt(regtype).unwrap_or_default();
    let dom = cstr_opt(domain).unwrap_or_default();
    let mut out = String::new();
    if let Some(svc) = cstr_opt(service) {
        if !svc.is_empty() {
            for ch in svc.chars() {
                if ch == '.' || ch == '\\' {
                    out.push('\\');
                }
                out.push(ch);
            }
            out.push('.');
        }
    }
    out.push_str(&ensure_trailing_dot(&reg));
    out.push_str(&ensure_trailing_dot(&dom));
    let bytes = out.as_bytes();
    if bytes.len() >= 1009 {
        return K_DNS_SERVICE_ERR_BAD_PARAM;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(bytes.as_ptr(), full_name as *mut u8, bytes.len());
        *full_name.add(bytes.len()) = 0;
    }
    K_DNS_SERVICE_ERR_NO_ERROR
}

pub extern "C" fn dns_service_ref_sockfd(sd_ref: *mut c_void) -> c_int {
    if sd_ref.is_null() {
        return -1;
    }
    let box_ref = unsafe { &*(sd_ref as *const ServiceRefBox) };
    box_ref.handle.read_fd
}

fn process_handle_events(sd_ref: *mut c_void, handle: &Arc<ServiceHandle>) {
    let events: Vec<PendingEvent> = {
        let mut q = handle.queue.lock().unwrap();
        q.drain(..).collect()
    };

    for ev in events {
        if handle.closed.load(Ordering::Acquire) {
            break;
        }
        match (&handle.kind, ev) {
            (
                HandleKind::Browse { cb, ctx, .. },
                PendingEvent::Browse {
                    service_name,
                    regtype,
                    domain,
                },
            ) if *cb != 0 => {
                if let (Ok(cs), Ok(cr), Ok(cd)) = (
                    CString::new(service_name),
                    CString::new(regtype),
                    CString::new(domain),
                ) {
                    let f: extern "C" fn(
                        *mut c_void,
                        u32,
                        u32,
                        c_int,
                        *const c_char,
                        *const c_char,
                        *const c_char,
                        *mut c_void,
                    ) = unsafe { core::mem::transmute(*cb) };
                    f(
                        sd_ref,
                        K_DNS_SERVICE_FLAGS_ADD,
                        0,
                        K_DNS_SERVICE_ERR_NO_ERROR,
                        cs.as_ptr(),
                        cr.as_ptr(),
                        cd.as_ptr(),
                        *ctx as *mut c_void,
                    );
                }
            }
            (
                HandleKind::Resolve { cb, ctx, .. },
                PendingEvent::Resolve {
                    fullname,
                    hosttarget,
                    port,
                    txt,
                },
            ) if *cb != 0 => {
                if let (Ok(cf), Ok(ch)) = (CString::new(fullname), CString::new(hosttarget)) {
                    let empty_txt = [0u8; 1];
                    let (txt_len, txt_ptr): (u16, *const u8) = if txt.is_empty() {
                        (1, empty_txt.as_ptr())
                    } else {
                        (txt.len().min(u16::MAX as usize) as u16, txt.as_ptr())
                    };
                    let f: extern "C" fn(
                        *mut c_void,
                        u32,
                        u32,
                        c_int,
                        *const c_char,
                        *const c_char,
                        u16,
                        u16,
                        *const u8,
                        *mut c_void,
                    ) = unsafe { core::mem::transmute(*cb) };
                    f(
                        sd_ref,
                        0,
                        0,
                        K_DNS_SERVICE_ERR_NO_ERROR,
                        cf.as_ptr(),
                        ch.as_ptr(),
                        port.to_be(),
                        txt_len,
                        txt_ptr,
                        *ctx as *mut c_void,
                    );
                }
            }
            (
                HandleKind::Query { cb, ctx, .. },
                PendingEvent::Query {
                    fullname,
                    rrtype,
                    rdata,
                    ttl,
                },
            ) if *cb != 0 => {
                if let Ok(cf) = CString::new(fullname) {
                    let f: extern "C" fn(
                        *mut c_void,
                        u32,
                        u32,
                        c_int,
                        *const c_char,
                        u16,
                        u16,
                        u16,
                        *const c_void,
                        u32,
                        *mut c_void,
                    ) = unsafe { core::mem::transmute(*cb) };
                    f(
                        sd_ref,
                        K_DNS_SERVICE_FLAGS_ADD,
                        0,
                        K_DNS_SERVICE_ERR_NO_ERROR,
                        cf.as_ptr(),
                        rrtype,
                        1, // kDNSServiceClass_IN
                        rdata.len().min(u16::MAX as usize) as u16,
                        rdata.as_ptr() as *const c_void,
                        ttl,
                        *ctx as *mut c_void,
                    );
                }
            }
            (
                HandleKind::AddrInfo { cb, ctx, .. },
                PendingEvent::AddrInfo {
                    hostname,
                    v4,
                    v6,
                    ttl,
                },
            ) if *cb != 0 => {
                if let Ok(ch) = CString::new(hostname) {
                    let f: extern "C" fn(
                        *mut c_void,
                        u32,
                        u32,
                        c_int,
                        *const c_char,
                        *const c_void,
                        u32,
                        *mut c_void,
                    ) = unsafe { core::mem::transmute(*cb) };
                    if let Some(ip4) = v4 {
                        let sa = DarwinSockAddrIn {
                            sin_len: 16,
                            sin_family: 2, // Darwin AF_INET
                            sin_port: 0,
                            sin_addr: ip4,
                            sin_zero: [0; 8],
                        };
                        f(
                            sd_ref,
                            K_DNS_SERVICE_FLAGS_ADD,
                            0,
                            K_DNS_SERVICE_ERR_NO_ERROR,
                            ch.as_ptr(),
                            (&raw const sa) as *const c_void,
                            ttl,
                            *ctx as *mut c_void,
                        );
                    } else if let Some(ip6) = v6 {
                        let sa6 = DarwinSockAddrIn6 {
                            sin6_len: 28,
                            sin6_family: 30, // Darwin AF_INET6
                            sin6_port: 0,
                            sin6_flowinfo: 0,
                            sin6_addr: ip6,
                            sin6_scope_id: 0,
                        };
                        f(
                            sd_ref,
                            K_DNS_SERVICE_FLAGS_ADD,
                            0,
                            K_DNS_SERVICE_ERR_NO_ERROR,
                            ch.as_ptr(),
                            (&raw const sa6) as *const c_void,
                            ttl,
                            *ctx as *mut c_void,
                        );
                    }
                }
            }
            _ => {}
        }
    }
}

pub extern "C" fn dns_service_process_result(sd_ref: *mut c_void) -> c_int {
    if sd_ref.is_null() {
        return K_DNS_SERVICE_ERR_BAD_PARAM;
    }
    let handle = Arc::clone(&unsafe { &*(sd_ref as *const ServiceRefBox) }.handle);
    if handle.closed.load(Ordering::Acquire) {
        return K_DNS_SERVICE_ERR_BAD_PARAM;
    }

    if handle.read_fd >= 0 {
        let mut drain = [0u8; 64];
        while unsafe { read(handle.read_fd, drain.as_mut_ptr() as *mut c_void, drain.len()) } > 0 {}
    }

    if let HandleKind::SharedConn { ref children } = handle.kind {
        let live: Vec<(usize, Arc<ServiceHandle>)> = {
            let mut list = children.lock().unwrap();
            list.retain(|(_, h)| !h.closed.load(Ordering::Acquire));
            list.clone()
        };
        for (child_ptr, child) in live {
            if handle.closed.load(Ordering::Acquire) {
                break;
            }
            process_handle_events(child_ptr as *mut c_void, &child);
        }
    } else {
        process_handle_events(sd_ref, &handle);
    }

    K_DNS_SERVICE_ERR_NO_ERROR
}

pub extern "C" fn dns_service_ref_deallocate(sd_ref: *mut c_void) {
    if sd_ref.is_null() {
        return;
    }
    let boxed = unsafe { Box::from_raw(sd_ref as *mut ServiceRefBox) };
    boxed.handle.closed.store(true, Ordering::Release);
    if let Some(ref parent) = boxed.handle.parent {
        if let HandleKind::SharedConn { ref children } = parent.kind {
            children
                .lock()
                .unwrap()
                .retain(|(_, h)| !Arc::ptr_eq(h, &boxed.handle));
        }
    }
    if let HandleKind::SharedConn { ref children } = boxed.handle.kind {
        let child_list: Vec<Arc<ServiceHandle>> = children
            .lock()
            .unwrap()
            .drain(..)
            .map(|(_, h)| h)
            .collect();
        for ch in &child_list {
            ch.closed.store(true, Ordering::Release);
        }
        if let Some(eng) = ENGINE.get() {
            let mut list = eng.handles.lock().unwrap();
            list.retain(|h| {
                !Arc::ptr_eq(h, &boxed.handle)
                    && !child_list.iter().any(|ch| Arc::ptr_eq(h, ch))
            });
        }
        return;
    }
    if let Some(eng) = ENGINE.get() {
        let mut list = eng.handles.lock().unwrap();
        list.retain(|h| !Arc::ptr_eq(h, &boxed.handle));
    }
}

fn lookup_cached_addrs(cache: &MdnsCache, key: &str) -> (Vec<[u8; 4]>, Vec<[u8; 16]>) {
    let mut v4 = Vec::new();
    if let Some(list) = cache.addrs_v4.get(key) {
        for a in list {
            if let Ok(ip) = <[u8; 4]>::try_from(a.rdata.as_slice()) {
                if !v4.contains(&ip) {
                    v4.push(ip);
                }
            }
        }
    }
    let mut v6 = Vec::new();
    if let Some(list) = cache.addrs_v6.get(key) {
        for a in list {
            if let Ok(ip) = <[u8; 16]>::try_from(a.rdata.as_slice()) {
                if !v6.contains(&ip) {
                    v6.push(ip);
                }
            }
        }
    }
    (v4, v6)
}

/// Resolve a `.local` hostname via the mDNS cache, issuing short-lived `A`/`AAAA` queries if uncached.
pub fn resolve_local_hostname(hostname: &str, timeout_ms: u64) -> (Vec<[u8; 4]>, Vec<[u8; 16]>) {
    let key = trim_dot_lower(hostname.trim());
    if !key.ends_with(".local") || key.len() <= ".local".len() {
        return (Vec::new(), Vec::new());
    }

    let eng = engine();
    {
        let cache = eng.cache.lock().unwrap();
        let (v4, v6) = lookup_cached_addrs(&cache, &key);
        if !v4.is_empty() || !v6.is_empty() {
            return (v4, v6);
        }
    }

    if timeout_ms == 0 || eng.sock.is_none() {
        return (Vec::new(), Vec::new());
    }

    let qname = ensure_trailing_dot(&key);
    send_mdns_query(eng, &qname, RR_TYPE_A);
    send_mdns_query(eng, &qname, RR_TYPE_AAAA);

    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    let mut retried = false;
    loop {
        std::thread::sleep(Duration::from_millis(15));
        {
            let cache = eng.cache.lock().unwrap();
            let (v4, v6) = lookup_cached_addrs(&cache, &key);
            if !v4.is_empty() || !v6.is_empty() {
                return (v4, v6);
            }
        }
        let now = Instant::now();
        if now >= deadline {
            return (Vec::new(), Vec::new());
        }
        if !retried && deadline.saturating_duration_since(now) <= Duration::from_millis(timeout_ms / 2) {
            retried = true;
            send_mdns_query(eng, &qname, RR_TYPE_A);
            send_mdns_query(eng, &qname, RR_TYPE_AAAA);
        }
    }
}

/// Look up a cached `.local` hostname for an IP address discovered via mDNS.
pub fn reverse_lookup_local_ip(ip: std::net::IpAddr) -> Option<String> {
    let eng = ENGINE.get()?;
    let cache = eng.cache.lock().unwrap();
    match ip {
        std::net::IpAddr::V4(v4) => {
            let octets = v4.octets();
            for (host, addrs) in &cache.addrs_v4 {
                if addrs.iter().any(|a| a.rdata.as_slice() == octets) {
                    return Some(host.clone());
                }
            }
        }
        std::net::IpAddr::V6(v6) => {
            let octets = v6.octets();
            for (host, addrs) in &cache.addrs_v6 {
                if addrs.iter().any(|a| a.rdata.as_slice() == octets) {
                    return Some(host.clone());
                }
            }
        }
    }
    None
}

// ============================================================================
// Real DNS-SD `TXTRecord*` API (`<dns_sd.h>`, RFC 6763 length-prefixed TXT)
// ============================================================================

#[repr(C)]
pub struct TxtRecordRef {
    pub private_data: [u8; 16],
}

static TXT_RECORDS: std::sync::LazyLock<Mutex<HashMap<usize, Vec<u8>>>> =
    std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));

fn txt_record_key(r: *const TxtRecordRef) -> usize {
    r as usize
}

fn parse_txt_entries(raw: &[u8]) -> Vec<(String, Option<Vec<u8>>)> {
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < raw.len() {
        let len = raw[i] as usize;
        i += 1;
        if i + len > raw.len() {
            break;
        }
        let entry = &raw[i..i + len];
        i += len;
        if let Some(eq) = entry.iter().position(|&b| b == b'=') {
            let k = String::from_utf8_lossy(&entry[..eq]).into_owned();
            let v = entry[eq + 1..].to_vec();
            out.push((k, Some(v)));
        } else {
            let k = String::from_utf8_lossy(entry).into_owned();
            out.push((k, None));
        }
    }
    out
}

fn encode_txt_entries(entries: &[(String, Option<Vec<u8>>)]) -> Vec<u8> {
    let mut raw = Vec::new();
    for (k, v) in entries {
        let mut item = k.as_bytes().to_vec();
        if let Some(val) = v {
            item.push(b'=');
            item.extend_from_slice(val);
        }
        if item.len() <= 255 {
            raw.push(item.len() as u8);
            raw.extend_from_slice(&item);
        }
    }
    raw
}

pub extern "C" fn darwin_txt_record_create(
    txt_record: *mut TxtRecordRef,
    _buffer_len: u16,
    _buffer: *mut c_void,
) {
    if txt_record.is_null() {
        return;
    }
    unsafe { core::ptr::write_bytes(txt_record as *mut u8, 0, core::mem::size_of::<TxtRecordRef>()) };
    TXT_RECORDS.lock().unwrap().insert(txt_record_key(txt_record), Vec::new());
}

pub extern "C" fn darwin_txt_record_deallocate(txt_record: *mut TxtRecordRef) {
    if txt_record.is_null() {
        return;
    }
    TXT_RECORDS.lock().unwrap().remove(&txt_record_key(txt_record));
}

pub extern "C" fn darwin_txt_record_set_value(
    txt_record: *mut TxtRecordRef,
    key: *const c_char,
    value_size: u8,
    value: *const c_void,
) -> i32 {
    if txt_record.is_null() || key.is_null() {
        return -65540; // kDNSServiceErr_BadParam
    }
    let k = unsafe { CStr::from_ptr(key) }.to_string_lossy().into_owned();
    let v = if value.is_null() {
        None
    } else {
        Some(unsafe { core::slice::from_raw_parts(value as *const u8, value_size as usize) }.to_vec())
    };
    let mut map = TXT_RECORDS.lock().unwrap();
    let buf = map.entry(txt_record_key(txt_record)).or_default();
    let mut entries = parse_txt_entries(buf);
    entries.retain(|(ek, _)| !ek.eq_ignore_ascii_case(&k));
    entries.push((k, v));
    *buf = encode_txt_entries(&entries);
    0 // kDNSServiceErr_NoError
}

pub extern "C" fn darwin_txt_record_remove_value(
    txt_record: *mut TxtRecordRef,
    key: *const c_char,
) -> i32 {
    if txt_record.is_null() || key.is_null() {
        return -65540;
    }
    let k = unsafe { CStr::from_ptr(key) }.to_string_lossy().into_owned();
    let mut map = TXT_RECORDS.lock().unwrap();
    if let Some(buf) = map.get_mut(&txt_record_key(txt_record)) {
        let mut entries = parse_txt_entries(buf.as_slice());
        let before = entries.len();
        entries.retain(|(ek, _)| !ek.eq_ignore_ascii_case(&k));
        *buf = encode_txt_entries(&entries);
        if entries.len() < before {
            return 0;
        }
    }
    -65548 // kDNSServiceErr_NoSuchKey
}

pub extern "C" fn darwin_txt_record_get_length(txt_record: *const TxtRecordRef) -> u16 {
    if txt_record.is_null() {
        return 0;
    }
    TXT_RECORDS
        .lock()
        .unwrap()
        .get(&txt_record_key(txt_record))
        .map(|v| v.len().min(u16::MAX as usize) as u16)
        .unwrap_or(0)
}

pub extern "C" fn darwin_txt_record_get_bytes_ptr(txt_record: *const TxtRecordRef) -> *const c_void {
    if txt_record.is_null() {
        return core::ptr::null();
    }
    TXT_RECORDS
        .lock()
        .unwrap()
        .get(&txt_record_key(txt_record))
        .map(|v| v.as_ptr() as *const c_void)
        .unwrap_or(core::ptr::null())
}

pub extern "C" fn darwin_txt_record_get_count(txt_len: u16, txt_record: *const c_void) -> u16 {
    if txt_record.is_null() || txt_len == 0 {
        return 0;
    }
    let raw = unsafe { core::slice::from_raw_parts(txt_record as *const u8, txt_len as usize) };
    parse_txt_entries(raw).len() as u16
}

pub extern "C" fn darwin_txt_record_contains_key(
    txt_len: u16,
    txt_record: *const c_void,
    key: *const c_char,
) -> c_int {
    if txt_record.is_null() || txt_len == 0 || key.is_null() {
        return 0;
    }
    let k = unsafe { CStr::from_ptr(key) }.to_string_lossy();
    let raw = unsafe { core::slice::from_raw_parts(txt_record as *const u8, txt_len as usize) };
    if parse_txt_entries(raw)
        .iter()
        .any(|(ek, _)| ek.eq_ignore_ascii_case(k.as_ref()))
    {
        1
    } else {
        0
    }
}

pub extern "C" fn darwin_txt_record_get_value_ptr(
    txt_len: u16,
    txt_record: *const c_void,
    key: *const c_char,
    value_len: *mut u8,
) -> *const c_void {
    if !value_len.is_null() {
        unsafe { *value_len = 0 };
    }
    if txt_record.is_null() || txt_len == 0 || key.is_null() {
        return core::ptr::null();
    }
    let k = unsafe { CStr::from_ptr(key) }.to_string_lossy();
    let raw = unsafe { core::slice::from_raw_parts(txt_record as *const u8, txt_len as usize) };
    let mut i = 0usize;
    while i < raw.len() {
        let len = raw[i] as usize;
        i += 1;
        if i + len > raw.len() {
            break;
        }
        let entry = &raw[i..i + len];
        if let Some(eq) = entry.iter().position(|&b| b == b'=') {
            let ek = String::from_utf8_lossy(&entry[..eq]);
            if ek.eq_ignore_ascii_case(k.as_ref()) {
                let v = &entry[eq + 1..];
                if !value_len.is_null() {
                    unsafe { *value_len = v.len() as u8 };
                }
                return v.as_ptr() as *const c_void;
            }
        }
        i += len;
    }
    core::ptr::null()
}

pub fn register_symbols(s: &mut HashMap<&'static str, usize>) {
    macro_rules! reg {
        ($name:expr, $ptr:expr) => {
            s.insert($name, $ptr as *const () as usize);
        };
    }
    reg!("_DNSServiceCreateConnection", dns_service_create_connection);
    reg!("_DNSServiceBrowse", dns_service_browse);
    reg!("_DNSServiceResolve", dns_service_resolve);
    reg!("_DNSServiceQueryRecord", dns_service_query_record);
    reg!("_DNSServiceGetAddrInfo", dns_service_get_addr_info);
    reg!("_DNSServiceRegister", dns_service_register);
    reg!("_DNSServiceProcessResult", dns_service_process_result);
    reg!("_DNSServiceConstructFullName", dns_service_construct_full_name);
    reg!("_DNSServiceRefSockFD", dns_service_ref_sockfd);
    reg!("_DNSServiceRefDeallocate", dns_service_ref_deallocate);
    reg!("_TXTRecordCreate", darwin_txt_record_create);
    reg!("_TXTRecordDeallocate", darwin_txt_record_deallocate);
    reg!("_TXTRecordSetValue", darwin_txt_record_set_value);
    reg!("_TXTRecordRemoveValue", darwin_txt_record_remove_value);
    reg!("_TXTRecordGetLength", darwin_txt_record_get_length);
    reg!("_TXTRecordGetBytesPtr", darwin_txt_record_get_bytes_ptr);
    reg!("_TXTRecordGetCount", darwin_txt_record_get_count);
    reg!("_TXTRecordContainsKey", darwin_txt_record_contains_key);
    reg!("_TXTRecordGetValuePtr", darwin_txt_record_get_value_ptr);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encode_labels(labels: &[&str]) -> Vec<u8> {
        let mut out = Vec::new();
        for l in labels {
            let b = l.as_bytes();
            out.push(b.len() as u8);
            out.extend_from_slice(b);
        }
        out.push(0);
        out
    }

    #[test]
    fn construct_full_name_escapes_dots_and_backslashes() {
        let mut buf = [0i8; 1009];
        let svc = CString::new(r"My.ATEM\Pro").unwrap();
        let reg = CString::new("_switcher_ctrl._udp").unwrap();
        let dom = CString::new("local").unwrap();
        let rc = dns_service_construct_full_name(
            buf.as_mut_ptr(),
            svc.as_ptr(),
            reg.as_ptr(),
            dom.as_ptr(),
        );
        assert_eq!(rc, K_DNS_SERVICE_ERR_NO_ERROR);
        let res = unsafe { CStr::from_ptr(buf.as_ptr()) }.to_str().unwrap();
        assert_eq!(res, r"My\.ATEM\\Pro._switcher_ctrl._udp.local.");
    }

    #[test]
    fn parses_compressed_mdns_ptr_srv_txt_and_a_packet() {
        let mut pkt = Vec::new();
        // Header: response flags=0x8400, qd=0, an=1, ns=0, ar=3
        pkt.extend_from_slice(&[0x00, 0x00, 0x84, 0x00, 0, 0, 0, 1, 0, 0, 0, 3]);

        // Answer 1: PTR _switcher_ctrl._udp.local -> ATEM Mini Pro._switcher_ctrl._udp.local
        let ptr_owner_off = pkt.len();
        pkt.extend_from_slice(&encode_labels(&["_switcher_ctrl", "_udp", "local"]));
        pkt.extend_from_slice(&RR_TYPE_PTR.to_be_bytes());
        pkt.extend_from_slice(&1u16.to_be_bytes());
        pkt.extend_from_slice(&120u32.to_be_bytes());
        let ptr_rdata_len_pos = pkt.len();
        pkt.extend_from_slice(&0u16.to_be_bytes());
        let svc_inst_off = pkt.len();
        let svc_label = b"ATEM Mini Pro";
        pkt.push(svc_label.len() as u8);
        pkt.extend_from_slice(svc_label);
        // Compression pointer back to _switcher_ctrl._udp.local
        pkt.extend_from_slice(&((0xc000u16 | ptr_owner_off as u16).to_be_bytes()));
        let ptr_rdata_len = (pkt.len() - (ptr_rdata_len_pos + 2)) as u16;
        pkt[ptr_rdata_len_pos..ptr_rdata_len_pos + 2].copy_from_slice(&ptr_rdata_len.to_be_bytes());

        // Additional 1: SRV for svc_inst_off -> ATEM-Mini-Pro.local:9910
        pkt.extend_from_slice(&((0xc000u16 | svc_inst_off as u16).to_be_bytes()));
        pkt.extend_from_slice(&RR_TYPE_SRV.to_be_bytes());
        pkt.extend_from_slice(&0x8001u16.to_be_bytes());
        pkt.extend_from_slice(&120u32.to_be_bytes());
        let target_wire = encode_labels(&["ATEM-Mini-Pro", "local"]);
        let srv_rdlen = (6 + target_wire.len()) as u16;
        pkt.extend_from_slice(&srv_rdlen.to_be_bytes());
        pkt.extend_from_slice(&0u16.to_be_bytes()); // priority
        pkt.extend_from_slice(&0u16.to_be_bytes()); // weight
        pkt.extend_from_slice(&9910u16.to_be_bytes());
        let host_off = pkt.len();
        pkt.extend_from_slice(&target_wire);

        // Additional 2: TXT for svc_inst_off
        pkt.extend_from_slice(&((0xc000u16 | svc_inst_off as u16).to_be_bytes()));
        pkt.extend_from_slice(&RR_TYPE_TXT.to_be_bytes());
        pkt.extend_from_slice(&0x8001u16.to_be_bytes());
        pkt.extend_from_slice(&120u32.to_be_bytes());
        let txt_entry = b"unique id=922a";
        let txt_rdlen = (1 + txt_entry.len()) as u16;
        pkt.extend_from_slice(&txt_rdlen.to_be_bytes());
        pkt.push(txt_entry.len() as u8);
        pkt.extend_from_slice(txt_entry);

        // Additional 3: A for host_off -> 10.165.13.244
        pkt.extend_from_slice(&((0xc000u16 | host_off as u16).to_be_bytes()));
        pkt.extend_from_slice(&RR_TYPE_A.to_be_bytes());
        pkt.extend_from_slice(&0x8001u16.to_be_bytes());
        pkt.extend_from_slice(&120u32.to_be_bytes());
        pkt.extend_from_slice(&4u16.to_be_bytes());
        pkt.extend_from_slice(&[10, 165, 13, 244]);

        let mut out_ptrs = Vec::new();
        let mut out_srvs = Vec::new();
        let mut out_txts = Vec::new();
        let mut out_v4 = Vec::new();
        let mut out_v6 = Vec::new();
        assert!(parse_mdns_records(
            &pkt,
            &mut out_ptrs,
            &mut out_srvs,
            &mut out_txts,
            &mut out_v4,
            &mut out_v6
        ));

        assert_eq!(out_ptrs.len(), 1);
        assert_eq!(out_ptrs[0].0, "_switcher_ctrl._udp.local");
        assert_eq!(out_ptrs[0].1.service_name, "ATEM Mini Pro");
        assert_eq!(out_ptrs[0].1.regtype_dot, "_switcher_ctrl._udp.");
        assert_eq!(out_ptrs[0].1.domain_dot, "local.");

        assert_eq!(out_srvs.len(), 1);
        assert_eq!(out_srvs[0].0, "atem mini pro._switcher_ctrl._udp.local");
        assert_eq!(out_srvs[0].1.hosttarget_dot, "ATEM-Mini-Pro.local.");
        assert_eq!(out_srvs[0].1.port, 9910);

        assert_eq!(out_txts.len(), 1);
        assert_eq!(out_txts[0].1.data[1..], *b"unique id=922a");

        assert_eq!(out_v4.len(), 1);
        assert_eq!(out_v4[0].0, "atem-mini-pro.local");
        assert_eq!(out_v4[0].1.rdata, vec![10, 165, 13, 244]);
    }

    #[test]
    fn requery_retries_browse_and_resolve_until_txt_arrives() {
        let aged = Instant::now() - Duration::from_secs(1);

        let browse_handle = Arc::new(ServiceHandle {
            read_fd: -1,
            write_fd: -1,
            parent: None,
            closed: AtomicBool::new(false),
            kind: HandleKind::Browse {
                regtype_key: "_http._tcp.local".to_string(),
                query_name: "_http._tcp.local.".to_string(),
                cb: 0,
                ctx: 0,
            },
            queue: Mutex::new(VecDeque::new()),
            reported: Mutex::new(HashSet::from(["existing._http._tcp.local".to_string()])),
            retry_state: Mutex::new((1, aged)),
            resolved_with_txt: AtomicBool::new(false),
        });

        let resolve_no_txt = Arc::new(ServiceHandle {
            read_fd: -1,
            write_fd: -1,
            parent: None,
            closed: AtomicBool::new(false),
            kind: HandleKind::Resolve {
                fullname_key: "webpresenter4k._http._tcp.local".to_string(),
                service_name: "WebPresenter4K".to_string(),
                regtype_dot: "_http._tcp.".to_string(),
                domain_dot: "local.".to_string(),
                cb: 0,
                ctx: 0,
            },
            queue: Mutex::new(VecDeque::new()),
            reported: Mutex::new(HashSet::from([
                "webpresenter4k._http._tcp.local:WebPresenter4K.local.:80:[]".to_string(),
            ])),
            retry_state: Mutex::new((1, aged)),
            resolved_with_txt: AtomicBool::new(false),
        });

        let resolve_with_txt = Arc::new(ServiceHandle {
            read_fd: -1,
            write_fd: -1,
            parent: None,
            closed: AtomicBool::new(false),
            kind: HandleKind::Resolve {
                fullname_key: "done._http._tcp.local".to_string(),
                service_name: "Done".to_string(),
                regtype_dot: "_http._tcp.".to_string(),
                domain_dot: "local.".to_string(),
                cb: 0,
                ctx: 0,
            },
            queue: Mutex::new(VecDeque::new()),
            reported: Mutex::new(HashSet::new()),
            retry_state: Mutex::new((1, aged)),
            resolved_with_txt: AtomicBool::new(true),
        });

        let eng = MdnsEngine {
            sock: None,
            cache: Mutex::new(MdnsCache::default()),
            handles: Mutex::new(vec![
                Arc::clone(&browse_handle),
                Arc::clone(&resolve_no_txt),
                Arc::clone(&resolve_with_txt),
            ]),
            send_lock: Mutex::new(()),
        };

        requery_pending_handles(&eng);

        assert_eq!(browse_handle.retry_state.lock().unwrap().0, 2);
        assert_eq!(resolve_no_txt.retry_state.lock().unwrap().0, 2);
        assert_eq!(resolve_with_txt.retry_state.lock().unwrap().0, 1);

        // Immediate call before MDNS_RETRY_INTERVAL elapses must throttle.
        requery_pending_handles(&eng);
        assert_eq!(browse_handle.retry_state.lock().unwrap().0, 2);
        assert_eq!(resolve_no_txt.retry_state.lock().unwrap().0, 2);

        // Advance until MDNS_MAX_RETRIES is reached and verify it caps at MDNS_MAX_RETRIES.
        for _ in 0..10 {
            browse_handle.retry_state.lock().unwrap().1 = Instant::now() - Duration::from_secs(1);
            requery_pending_handles(&eng);
        }
        assert_eq!(browse_handle.retry_state.lock().unwrap().0, MDNS_MAX_RETRIES);
    }

    #[test]
    fn resolve_dedup_emits_updated_txt_after_srv_only() {
        let fullname_key = "webpresenter4k._bmd_blockcfg._tcp.local".to_string();
        let handle = ServiceHandle {
            read_fd: -1,
            write_fd: -1,
            parent: None,
            closed: AtomicBool::new(false),
            kind: HandleKind::Resolve {
                fullname_key: fullname_key.clone(),
                service_name: "WebPresenter4K".to_string(),
                regtype_dot: "_bmd_blockcfg._tcp.".to_string(),
                domain_dot: "local.".to_string(),
                cb: 0,
                ctx: 0,
            },
            queue: Mutex::new(VecDeque::new()),
            reported: Mutex::new(HashSet::new()),
            retry_state: Mutex::new((1, Instant::now())),
            resolved_with_txt: AtomicBool::new(false),
        };

        let mut cache = MdnsCache::default();
        cache.srvs.insert(
            fullname_key.clone(),
            CachedSrv {
                fullname: "WebPresenter4K._bmd_blockcfg._tcp.local.".to_string(),
                hosttarget_dot: "WebPresenter4K.local.".to_string(),
                port: 9977,
            },
        );

        // 1. SRV arrives before TXT -> 1 event with empty TXT.
        dispatch_cache_for_handle(&handle, &cache);
        assert_eq!(handle.queue.lock().unwrap().len(), 1);
        assert!(!handle.resolved_with_txt.load(Ordering::Acquire));

        // 2. Companion TXT arrives -> 2nd event with populated TXT.
        let mut txt_bytes = Vec::new();
        for entry in [b"deprecated=1".as_slice(), b"product id=BE8B".as_slice()] {
            txt_bytes.push(entry.len() as u8);
            txt_bytes.extend_from_slice(entry);
        }
        cache
            .txts
            .insert(fullname_key, CachedTxt { data: txt_bytes.clone() });

        dispatch_cache_for_handle(&handle, &cache);
        {
            let q = handle.queue.lock().unwrap();
            assert_eq!(q.len(), 2);
            match &q[1] {
                PendingEvent::Resolve { txt, port, .. } => {
                    assert_eq!(*port, 9977);
                    assert_eq!(txt, &txt_bytes);
                }
                _ => panic!("expected Resolve event"),
            }
        }
        assert!(handle.resolved_with_txt.load(Ordering::Acquire));

        // 3. Repeating identical SRV + TXT emits 0 additional events.
        dispatch_cache_for_handle(&handle, &cache);
        assert_eq!(handle.queue.lock().unwrap().len(), 2);
    }

    #[test]
    fn enumerate_multicast_ipv4_addrs_excludes_loopback_and_unspecified() {
        let addrs = enumerate_multicast_ipv4_addrs();
        let mut seen = HashSet::new();
        for ip in addrs {
            assert!(!ip.is_loopback(), "loopback address {ip} must be excluded");
            assert!(
                !ip.is_unspecified(),
                "unspecified address {ip} must be excluded"
            );
            assert!(seen.insert(ip), "duplicate address {ip}");
        }
    }

    #[test]
    fn shared_connection_multiplexes_browse_and_addr_info_and_cleans_up() {
        use std::sync::atomic::AtomicUsize;

        static BROWSE_HITS: AtomicUsize = AtomicUsize::new(0);
        static LAST_BROWSE_REF: AtomicUsize = AtomicUsize::new(0);
        static ADDR_HITS: AtomicUsize = AtomicUsize::new(0);

        extern "C" fn on_browse(
            sd_ref: *mut c_void,
            _flags: u32,
            _iface: u32,
            err: c_int,
            name: *const c_char,
            _regtype: *const c_char,
            _domain: *const c_char,
            _ctx: *mut c_void,
        ) {
            assert_eq!(err, K_DNS_SERVICE_ERR_NO_ERROR);
            let s = unsafe { CStr::from_ptr(name) }.to_str().unwrap();
            assert_eq!(s, "TestNDI");
            BROWSE_HITS.fetch_add(1, Ordering::SeqCst);
            LAST_BROWSE_REF.store(sd_ref as usize, Ordering::SeqCst);
        }

        extern "C" fn on_addr(
            _sd_ref: *mut c_void,
            _flags: u32,
            _iface: u32,
            err: c_int,
            _host: *const c_char,
            sa_ptr: *const c_void,
            _ttl: u32,
            _ctx: *mut c_void,
        ) {
            assert_eq!(err, K_DNS_SERVICE_ERR_NO_ERROR);
            let sa = unsafe { &*(sa_ptr as *const DarwinSockAddrIn) };
            assert_eq!(sa.sin_len, 16);
            assert_eq!(sa.sin_family, 2);
            assert_eq!(sa.sin_addr, [192, 168, 1, 42]);
            ADDR_HITS.fetch_add(1, Ordering::SeqCst);
        }

        let mut main_ref: *mut c_void = core::ptr::null_mut();
        assert_eq!(dns_service_create_connection(&raw mut main_ref), 0);
        assert!(!main_ref.is_null());
        let sock_fd = dns_service_ref_sockfd(main_ref);
        assert!(sock_fd >= 0);

        let mut child_browse = main_ref;
        assert_eq!(
            dns_service_browse(
                &raw mut child_browse,
                K_DNS_SERVICE_FLAGS_SHARE_CONNECTION,
                0,
                c"_ndi._tcp".as_ptr(),
                c"local.".as_ptr(),
                on_browse as *const () as *const c_void,
                core::ptr::null_mut(),
            ),
            0
        );
        assert_ne!(child_browse, main_ref);

        let mut child_addr = main_ref;
        assert_eq!(
            dns_service_get_addr_info(
                &raw mut child_addr,
                K_DNS_SERVICE_FLAGS_SHARE_CONNECTION,
                0,
                K_DNS_SERVICE_PROTOCOL_IPV4,
                c"ndi-test.local.".as_ptr(),
                on_addr as *const () as *const c_void,
                core::ptr::null_mut(),
            ),
            0
        );
        assert_ne!(child_addr, main_ref);

        let browse_h = Arc::clone(&unsafe { &*(child_browse as *const ServiceRefBox) }.handle);
        browse_h.push_event(
            "test-browse".to_string(),
            PendingEvent::Browse {
                service_name: "TestNDI".to_string(),
                regtype: "_ndi._tcp.".to_string(),
                domain: "local.".to_string(),
            },
        );
        let addr_h = Arc::clone(&unsafe { &*(child_addr as *const ServiceRefBox) }.handle);
        addr_h.push_event(
            "test-addr".to_string(),
            PendingEvent::AddrInfo {
                hostname: "ndi-test.local.".to_string(),
                v4: Some([192, 168, 1, 42]),
                v6: None,
                ttl: 120,
            },
        );

        let mut pfd = crate::net::DarwinPollFd {
            fd: sock_fd,
            events: 0x0001, // POLLIN
            revents: 0,
        };
        assert_eq!(crate::net::darwin_poll(&raw mut pfd, 1, 100), 1);
        assert_eq!(pfd.revents & 0x0020, 0, "sock_fd must not return POLLNVAL");
        assert_ne!(pfd.revents & 0x0001, 0, "expected POLLIN from shared child wake");

        assert_eq!(dns_service_process_result(main_ref), 0);
        assert_eq!(BROWSE_HITS.load(Ordering::SeqCst), 1);
        assert_eq!(LAST_BROWSE_REF.load(Ordering::SeqCst), child_browse as usize);
        assert_eq!(ADDR_HITS.load(Ordering::SeqCst), 1);

        // Deallocating a child must leave main_ref open and pollable.
        dns_service_ref_deallocate(child_browse);
        pfd.revents = 0;
        assert_eq!(crate::net::darwin_poll(&raw mut pfd, 1, 0), 0);
        assert_eq!(pfd.revents & 0x0020, 0);

        dns_service_ref_deallocate(child_addr);
        dns_service_ref_deallocate(main_ref);
    }
}
