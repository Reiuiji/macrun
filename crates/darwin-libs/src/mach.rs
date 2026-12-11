//! In-process Mach subsystem: port space, IPC (`mach_msg`), VM, task/thread/host, bootstrap, and fileports.

use std::collections::{HashMap, VecDeque};
use std::ffi::{CStr, c_char, c_int, c_void};
use std::sync::{Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use darwin_abi::flags::{LINUX_MAP_ANONYMOUS, LINUX_MAP_FIXED, LINUX_MAP_PRIVATE};
use darwin_sys::linux::{
    NR_CLOCK_GETTIME, NR_FCNTL, NR_FTRUNCATE, NR_GETEGID, NR_GETEUID, NR_GETGID, NR_GETPID,
    NR_GETUID, NR_MMAP, NR_MPROTECT, NR_MUNMAP, decode_linux_ret, raw_syscall0, raw_syscall1,
    raw_syscall2, raw_syscall3, raw_syscall6,
};
use darwin_sys::mach::{
    MACH_HOST_SELF_PORT, MACH_PORT_NULL, MACH_TASK_SELF_PORT, MACH_THREAD_SELF_PORT,
    MachTimebaseInfo, mach_absolute_time_ns,
};

// Linux x86_64/aarch64 syscalls not in darwin_sys::linux
const NR_MEMFD_CREATE: u64 = 319;
const MFD_CLOEXEC: u64 = 1;
const LINUX_MAP_SHARED: u64 = 0x01;
const NR_CLOSE: u64 = 3;
const NR_SCHED_YIELD: u64 = 24;
const LINUX_F_DUPFD_CLOEXEC: u64 = 1030;

// Linux socket / epoll / eventfd FFI & constants for cross-process Mach IPC
const AF_UNIX: c_int = 1;
const SOCK_STREAM_OR_SEQPACKET: c_int = 5; // SOCK_SEQPACKET
const SOCK_NONBLOCK: c_int = 0o4000;
const SOCK_CLOEXEC: c_int = 0o2000000;
const SOL_SOCKET: c_int = 1;
const SCM_RIGHTS: c_int = 1;
const MSG_PEEK: c_int = 0x2;
const MSG_TRUNC: c_int = 0x20;
const MSG_DONTWAIT: c_int = 0x40;
const MSG_NOSIGNAL: c_int = 0x4000;
const MSG_CMSG_CLOEXEC: c_int = 0x4000_0000;

const EPOLLIN: u32 = 0x001;
const EPOLLERR: u32 = 0x008;
const EPOLLHUP: u32 = 0x010;
const EPOLL_CTL_ADD: c_int = 1;
const EPOLL_CTL_DEL: c_int = 2;
const EPOLL_CLOEXEC: c_int = 0o2000000;
const EFD_CLOEXEC: c_int = 0o2000000;
const EFD_NONBLOCK: c_int = 0o4000;

const LINUX_EINTR: c_int = 4;
const LINUX_EAGAIN: c_int = 11;
const LINUX_EPIPE: c_int = 32;
const LINUX_ECONNRESET: c_int = 104;
const LINUX_ENOTCONN: c_int = 107;
const POLLOUT: i16 = 0x004;

// Complex mach_msg descriptor constants (#pragma pack(4))
pub const MACH_MSGH_BITS_COMPLEX: u32 = 0x8000_0000;
const MACH_MSG_PORT_DESCRIPTOR: u8 = 0;
const MACH_MSG_OOL_DESCRIPTOR: u8 = 1;
const MACH_MSG_OOL_PORTS_DESCRIPTOR: u8 = 2;
const MACH_MSG_OOL_VOLATILE_DESCRIPTOR: u8 = 3;

const WIRE_MAGIC: u32 = 0x4d41_4348; // "MACH"
const WIRE_VERSION: u16 = 1;
const WIRE_INLINE_OOL_LIMIT: usize = 32 * 1024;

const TRANSFER_KIND_SEND: u8 = 0;
const TRANSFER_KIND_RECEIVE: u8 = 1;
const TRANSFER_KIND_MEMORY_ENTRY: u8 = 2;
const TRANSFER_KIND_FILE_PORT: u8 = 3;
const TRANSFER_KIND_NULL_OR_DEAD: u8 = 4;

#[repr(C)]
struct SockAddrUn {
    sun_family: u16,
    sun_path: [u8; 108],
}

#[repr(C)]
struct Iovec {
    iov_base: *mut c_void,
    iov_len: usize,
}

#[repr(C)]
struct Msghdr {
    msg_name: *mut c_void,
    msg_namelen: u32,
    msg_iov: *mut Iovec,
    msg_iovlen: usize,
    msg_control: *mut c_void,
    msg_controllen: usize,
    msg_flags: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct Cmsghdr {
    cmsg_len: usize,
    cmsg_level: c_int,
    cmsg_type: c_int,
}

#[repr(C)]
struct PollFd {
    fd: c_int,
    events: i16,
    revents: i16,
}

#[cfg_attr(target_arch = "x86_64", repr(C, packed))]
#[cfg_attr(not(target_arch = "x86_64"), repr(C))]
#[derive(Clone, Copy, Default)]
struct EpollEvent {
    events: u32,
    data: u64,
}

#[link(name = "c")]
unsafe extern "C" {
    fn socket(domain: c_int, ty: c_int, protocol: c_int) -> c_int;
    fn socketpair(domain: c_int, ty: c_int, protocol: c_int, sv: *mut c_int) -> c_int;
    fn bind(sockfd: c_int, addr: *const u8, addrlen: u32) -> c_int;
    fn listen(sockfd: c_int, backlog: c_int) -> c_int;
    fn accept4(sockfd: c_int, addr: *mut c_void, addrlen: *mut u32, flags: c_int) -> c_int;
    fn connect(sockfd: c_int, addr: *const u8, addrlen: u32) -> c_int;
    fn sendmsg(sockfd: c_int, msg: *const Msghdr, flags: c_int) -> isize;
    fn recvmsg(sockfd: c_int, msg: *mut Msghdr, flags: c_int) -> isize;
    fn poll(fds: *mut c_void, nfds: std::ffi::c_ulong, timeout: c_int) -> c_int;
    fn epoll_create1(flags: c_int) -> c_int;
    fn epoll_ctl(epfd: c_int, op: c_int, fd: c_int, event: *mut EpollEvent) -> c_int;
    fn epoll_wait(epfd: c_int, events: *mut EpollEvent, maxevents: c_int, timeout: c_int) -> c_int;
    fn eventfd(initval: u32, flags: c_int) -> c_int;
    fn getenv(name: *const c_char) -> *mut c_char;
    fn setenv(name: *const c_char, value: *const c_char, overwrite: c_int) -> c_int;
    fn chmod(pathname: *const c_char, mode: u32) -> c_int;
    fn unlink(pathname: *const c_char) -> c_int;
    fn __errno_location() -> *mut c_int;
}

// ============================================================================
// Mach Constants & Static Symbols
// ============================================================================

pub const MACH_PORT_DEAD: u32 = 0xffff_ffff;
pub const MACH_BOOTSTRAP_PORT: u32 = 0x0403;
pub const MACH_CLOCK_SYSTEM_PORT: u32 = 0x0503;

pub const KERN_SUCCESS: c_int = 0;
pub const KERN_INVALID_ADDRESS: c_int = 1;
pub const KERN_PROTECTION_FAILURE: c_int = 2;
pub const KERN_NO_SPACE: c_int = 3;
pub const KERN_INVALID_ARGUMENT: c_int = 4;
pub const KERN_FAILURE: c_int = 5;
pub const KERN_ALREADY_IN_SET: c_int = 11;
pub const KERN_NOT_IN_SET: c_int = 12;
pub const KERN_NAME_EXISTS: c_int = 13;
pub const KERN_INVALID_NAME: c_int = 15;
pub const KERN_INVALID_TASK: c_int = 16;
pub const KERN_INVALID_RIGHT: c_int = 17;
pub const KERN_INVALID_VALUE: c_int = 18;
pub const KERN_UREFS_OVERFLOW: c_int = 19;
pub const KERN_INVALID_CAPABILITY: c_int = 20;
pub const KERN_RIGHT_EXISTS: c_int = 21;
pub const KERN_NOT_SUPPORTED: c_int = 46;

// mach_port_right_t
pub const MACH_PORT_RIGHT_SEND: u32 = 0;
pub const MACH_PORT_RIGHT_RECEIVE: u32 = 1;
pub const MACH_PORT_RIGHT_SEND_ONCE: u32 = 2;
pub const MACH_PORT_RIGHT_PORT_SET: u32 = 3;
pub const MACH_PORT_RIGHT_DEAD_NAME: u32 = 4;
pub const MACH_PORT_RIGHT_LABELH: u32 = 5;

// mach_port_type_t masks
pub const MACH_PORT_TYPE_SEND: u32 = 1 << 16;
pub const MACH_PORT_TYPE_RECEIVE: u32 = 1 << 17;
pub const MACH_PORT_TYPE_SEND_ONCE: u32 = 1 << 18;
pub const MACH_PORT_TYPE_PORT_SET: u32 = 1 << 19;
pub const MACH_PORT_TYPE_DEAD_NAME: u32 = 1 << 20;
pub const MACH_PORT_TYPE_DNREQUEST: u32 = 0x8000_0000;

// mach_msg_type_name_t
pub const MACH_MSG_TYPE_MOVE_RECEIVE: u32 = 16;
pub const MACH_MSG_TYPE_MOVE_SEND: u32 = 17;
pub const MACH_MSG_TYPE_MOVE_SEND_ONCE: u32 = 18;
pub const MACH_MSG_TYPE_COPY_SEND: u32 = 19;
pub const MACH_MSG_TYPE_MAKE_SEND: u32 = 20;
pub const MACH_MSG_TYPE_MAKE_SEND_ONCE: u32 = 21;
pub const MACH_MSG_TYPE_COPY_RECEIVE: u32 = 22;

// mach_port_options_t flags
pub const MPO_CONTEXT_AS_GUARD: u32 = 0x01;
pub const MPO_QLIMIT: u32 = 0x02;
pub const MPO_TEMPOWNER: u32 = 0x04;
pub const MPO_INSERT_SEND_RIGHT: u32 = 0x10;

// mach_port_attributes flavors
pub const MACH_PORT_LIMITS_INFO: c_int = 1;
pub const MACH_PORT_RECEIVE_STATUS: c_int = 2;
pub const MACH_PORT_DNREQUESTS_SIZE: c_int = 3;
pub const MACH_PORT_TEMPOWNER: c_int = 4;
pub const MACH_PORT_INFO_EXT: c_int = 7;

// mach_msg options & returns
pub const MACH_SEND_MSG: u32 = 0x0000_0001;
pub const MACH_RCV_MSG: u32 = 0x0000_0002;
pub const MACH_RCV_LARGE: u32 = 0x0000_0004;
pub const MACH_RCV_LARGE_IDENTITY: u32 = 0x0000_0008;
pub const MACH_SEND_TIMEOUT: u32 = 0x0000_0010;
pub const MACH_RCV_TIMEOUT: u32 = 0x0000_0100;
pub const MACH_RCV_TRAILER_MASK: u32 = 0x0f00_0000;

pub const MACH_MSG_SUCCESS: c_int = 0;
pub const MACH_SEND_INVALID_DATA: c_int = 0x1000_0002;
pub const MACH_SEND_INVALID_DEST: c_int = 0x1000_0003;
pub const MACH_SEND_TIMED_OUT: c_int = 0x1000_0004;
pub const MACH_SEND_INVALID_HEADER: c_int = 0x1000_0010;
pub const MACH_RCV_INVALID_NAME: c_int = 0x1000_4002;
pub const MACH_RCV_TIMED_OUT: c_int = 0x1000_4003;
pub const MACH_RCV_TOO_LARGE: c_int = 0x1000_4004;
pub const MACH_RCV_PORT_DIED: c_int = 0x1000_4008;
pub const MACH_RCV_INVALID_DATA: c_int = 0x1000_4000;

// Bootstrap error codes
pub const BOOTSTRAP_SUCCESS: c_int = 0;
pub const BOOTSTRAP_NOT_PRIVILEGED: c_int = 1100;
pub const BOOTSTRAP_NAME_IN_USE: c_int = 1101;
pub const BOOTSTRAP_UNKNOWN_SERVICE: c_int = 1102;
pub const BOOTSTRAP_SERVICE_ACTIVE: c_int = 1103;
pub const BOOTSTRAP_BAD_COUNT: c_int = 1104;
pub const BOOTSTRAP_NO_MEMORY: c_int = 1105;
pub const BOOTSTRAP_NO_CHILDREN: c_int = 1106;

// VM flags
const VM_FLAGS_FIXED: i32 = 0x0000;
const VM_FLAGS_ANYWHERE: i32 = 0x0001;
const VM_FLAGS_OVERWRITE: i32 = 0x4000;
const MAP_MEM_NAMED_CREATE: u32 = 0x0002_0000;
const MAP_MEM_VM_COPY: u32 = 0x0004_0000;

#[unsafe(no_mangle)]
static mut DARWIN_MACH_TASK_SELF: u32 = MACH_TASK_SELF_PORT;

#[unsafe(no_mangle)]
static mut BOOTSTRAP_PORT: u32 = MACH_BOOTSTRAP_PORT;

#[unsafe(no_mangle)]
static NDR_RECORD: [u8; 8] = [0, 0, 0, 0, 1, 0, 0, 0];

#[unsafe(no_mangle)]
static VM_PAGE_SIZE: usize = 4096;

#[unsafe(no_mangle)]
static VM_PAGE_MASK: usize = 4095;

#[unsafe(no_mangle)]
static VM_PAGE_SHIFT: c_int = 12;

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct MachPortOptions {
    pub flags: u32,
    pub mpl_qlimit: u32,
    pub reserved: [u64; 2],
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct MachMsgHeader {
    pub msgh_bits: u32,
    pub msgh_size: u32,
    pub msgh_remote_port: u32,
    pub msgh_local_port: u32,
    pub msgh_voucher_port: u32,
    pub msgh_id: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct AuditToken {
    pub val: [u32; 8],
}

// ============================================================================
// In-Process Mach Port Space
// ============================================================================

#[derive(Debug, Clone)]
enum PortKind {
    Normal,
    PortSet(Vec<u32>),
    MemoryEntry {
        fd: c_int,
        max_prot: u32,
        base_offset: u64,
    },
    FilePort(c_int),
    ThreadPort(usize),
    RemoteSend { send_fd: c_int },
}

#[derive(Debug, Clone)]
enum StoredOol {
    Empty { desc_index: usize },
    Bytes { desc_index: usize, data: Vec<u8> },
    Ports { desc_index: usize, ports: Vec<u32> },
}

#[derive(Debug, Clone)]
struct StoredMachMsg {
    bytes: Vec<u8>,
    ools: Vec<StoredOol>,
    seqno: u32,
    sender_remote_disp: u32,
    sender_local_disp: u32,
    sender_reply_port: u32,
    dest_port: u32,
    sender_pid: u32,
    sender_uid: u32,
    sender_euid: u32,
    sender_gid: u32,
    sender_egid: u32,
}

#[derive(Debug, Clone)]
struct MachPortEntry {
    kind: PortKind,
    urefs_receive: u32,
    urefs_send: u32,
    urefs_send_once: u32,
    urefs_dead_name: u32,
    remote_recv_fds: usize,
    forwarding_queued: bool,
    qlimit: u32,
    context: u64,
    guarded: bool,
    queue: VecDeque<StoredMachMsg>,
    seqno: u32,
    dead_name_notify: Option<u32>,
    no_senders_notify: Option<u32>,
    member_of_sets: Vec<u32>,
    wake_fds: Vec<c_int>,
}

impl MachPortEntry {
    fn new(kind: PortKind) -> Self {
        Self {
            kind,
            urefs_receive: 0,
            urefs_send: 0,
            urefs_send_once: 0,
            urefs_dead_name: 0,
            remote_recv_fds: 0,
            forwarding_queued: false,
            qlimit: 5,
            context: 0,
            guarded: false,
            queue: VecDeque::new(),
            seqno: 0,
            dead_name_notify: None,
            no_senders_notify: None,
            member_of_sets: Vec::new(),
            wake_fds: Vec::new(),
        }
    }

    fn has_any_right(&self) -> bool {
        self.urefs_receive > 0
            || self.urefs_send > 0
            || self.urefs_send_once > 0
            || self.urefs_dead_name > 0
            || self.remote_recv_fds > 0
            || matches!(self.kind, PortKind::PortSet(_))
    }

    fn type_mask(&self) -> u32 {
        let mut mask = 0u32;
        if self.urefs_send > 0 {
            mask |= MACH_PORT_TYPE_SEND;
        }
        if self.urefs_receive > 0 {
            mask |= MACH_PORT_TYPE_RECEIVE;
        }
        if self.urefs_send_once > 0 {
            mask |= MACH_PORT_TYPE_SEND_ONCE;
        }
        if matches!(self.kind, PortKind::PortSet(_)) {
            mask |= MACH_PORT_TYPE_PORT_SET;
        }
        if self.urefs_dead_name > 0 {
            mask |= MACH_PORT_TYPE_DEAD_NAME;
        }
        if self.dead_name_notify.is_some() {
            mask |= MACH_PORT_TYPE_DNREQUEST;
        }
        mask
    }
}

struct MachPortSpace {
    next_port: u32,
    ports: HashMap<u32, MachPortEntry>,
    bootstrap_services: HashMap<String, u32>,
    service_sockets: HashMap<u32, String>,
    thread_ports: HashMap<usize, u32>,
}

impl MachPortSpace {
    fn new() -> Self {
        let mut ports = HashMap::new();
        for special in [
            MACH_TASK_SELF_PORT,
            MACH_HOST_SELF_PORT,
            MACH_THREAD_SELF_PORT,
            MACH_BOOTSTRAP_PORT,
            MACH_CLOCK_SYSTEM_PORT,
        ] {
            let mut e = MachPortEntry::new(PortKind::Normal);
            e.urefs_send = 1;
            ports.insert(special, e);
        }
        Self {
            next_port: 0x0603,
            ports,
            bootstrap_services: HashMap::new(),
            service_sockets: HashMap::new(),
            thread_ports: HashMap::new(),
        }
    }

    fn alloc_name(&mut self) -> u32 {
        loop {
            let name = self.next_port;
            self.next_port = self.next_port.wrapping_add(0x100);
            if name >= 0x0603 && name != MACH_PORT_DEAD && !self.ports.contains_key(&name) {
                return name;
            }
            if self.next_port < 0x0603 {
                self.next_port = 0x0603;
            }
        }
    }

    fn cleanup_if_empty(&mut self, name: u32) -> (bool, Option<String>) {
        if matches!(
            name,
            MACH_PORT_NULL
                | MACH_TASK_SELF_PORT
                | MACH_HOST_SELF_PORT
                | MACH_THREAD_SELF_PORT
                | MACH_BOOTSTRAP_PORT
                | MACH_CLOCK_SYSTEM_PORT
        ) {
            return (false, None);
        }
        let has_listener = self.service_sockets.contains_key(&name);
        let remove = self
            .ports
            .get(&name)
            .is_some_and(|e| !e.has_any_right() && !has_listener);
        if remove {
            if let Some(entry) = self.ports.remove(&name) {
                self.bootstrap_services.retain(|_, &mut p| p != name);
                let sock_path = self.service_sockets.remove(&name);
                for set_name in &entry.member_of_sets {
                    if let Some(set_entry) = self.ports.get_mut(set_name) {
                        if let PortKind::PortSet(ref mut members) = set_entry.kind {
                            members.retain(|&m| m != name);
                        }
                    }
                }
                match entry.kind {
                    PortKind::MemoryEntry { fd, .. }
                    | PortKind::FilePort(fd)
                    | PortKind::RemoteSend { send_fd: fd }
                        if fd >= 0 =>
                    {
                        unsafe {
                            raw_syscall1(NR_CLOSE, fd as u64);
                        }
                    }
                    PortKind::ThreadPort(tid) => {
                        self.thread_ports.remove(&tid);
                    }
                    _ => {}
                }
                return (true, sock_path);
            }
        }
        (false, None)
    }

    fn wake_port_waiters(&self, port: u32) {
        let val: u64 = 1;
        if let Some(entry) = self.ports.get(&port) {
            for &fd in &entry.wake_fds {
                unsafe {
                    darwin_sys::linux::raw_syscall3(
                        darwin_sys::linux::NR_WRITE,
                        fd as u64,
                        (&raw const val) as u64,
                        8,
                    );
                }
            }
            for &set_port in &entry.member_of_sets {
                if let Some(set_entry) = self.ports.get(&set_port) {
                    for &fd in &set_entry.wake_fds {
                        unsafe {
                            darwin_sys::linux::raw_syscall3(
                                darwin_sys::linux::NR_WRITE,
                                fd as u64,
                                (&raw const val) as u64,
                                8,
                            );
                        }
                    }
                }
            }
        }
    }

    fn find_ready_port(&self, port: u32) -> Option<u32> {
        let entry = self.ports.get(&port)?;
        match &entry.kind {
            PortKind::PortSet(members) => {
                for &m in members {
                    if let Some(me) = self.ports.get(&m) {
                        if !me.queue.is_empty() {
                            return Some(m);
                        }
                    }
                }
                None
            }
            _ => {
                if !entry.queue.is_empty() {
                    Some(port)
                } else {
                    None
                }
            }
        }
    }
}

struct MachGlobal {
    space: Mutex<MachPortSpace>,
    cvar: Condvar,
}

static MACH_GLOBAL: OnceLock<MachGlobal> = OnceLock::new();

fn mach_global() -> &'static MachGlobal {
    MACH_GLOBAL.get_or_init(|| MachGlobal {
        space: Mutex::new(MachPortSpace::new()),
        cvar: Condvar::new(),
    })
}

thread_local! {
    static THREAD_MIG_REPLY_PORT: std::cell::Cell<u32> = const { std::cell::Cell::new(MACH_PORT_NULL) };
    static THREAD_MACH_SELF: std::cell::Cell<u32> = const { std::cell::Cell::new(MACH_PORT_NULL) };
}

fn current_pthread_id() -> usize {
    unsafe { crate::pthread_self() as usize }
}

// ============================================================================
// Cross-Process Mach Directory, Bounded `sun_path`, Reactor & Wire Protocol
// ============================================================================

static MACH_DIR_LOCK: Mutex<()> = Mutex::new(());

fn read_env_nonempty(name: &CStr) -> Option<String> {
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

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

fn service_socket_path(mach_dir: &str, service_name: &str) -> Result<String, c_int> {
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

fn make_sockaddr_un(path: &str) -> Result<(SockAddrUn, u32), c_int> {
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

fn close_fd(fd: c_int) {
    if fd >= 0 {
        unsafe { raw_syscall1(NR_CLOSE, fd as u64) };
    }
}

fn dup_cloexec(fd: c_int) -> Result<c_int, c_int> {
    let ret = unsafe { raw_syscall3(NR_FCNTL, fd as u64, LINUX_F_DUPFD_CLOEXEC, 0) };
    decode_linux_ret(ret).map(|f| f as c_int)
}

fn write_all_fd(fd: c_int, mut data: &[u8]) -> Result<(), c_int> {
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

fn read_exact_fd(fd: c_int, mut buf: &mut [u8]) -> Result<(), c_int> {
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

fn create_memfd_with_bytes(data: &[u8]) -> Result<c_int, c_int> {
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

const fn cmsg_align(len: usize) -> usize {
    (len + 7) & !7
}

const fn cmsg_space(len: usize) -> usize {
    cmsg_align(len) + cmsg_align(core::mem::size_of::<Cmsghdr>())
}

const fn cmsg_len(len: usize) -> usize {
    cmsg_align(core::mem::size_of::<Cmsghdr>()) + len
}

fn send_seqpacket_with_fds(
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

struct ReactorState {
    epfd: c_int,
    wake_fd: c_int,
    listeners: HashMap<c_int, u32>,
    recv_fds: HashMap<c_int, u32>,
    retired_fds: Vec<c_int>,
}

struct ReactorHandle {
    state: Mutex<ReactorState>,
}

static REACTOR: OnceLock<ReactorHandle> = OnceLock::new();

fn wake_reactor(wake_fd: c_int) {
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

fn mach_reactor() -> &'static ReactorHandle {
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

fn reactor_register_listener(lfd: c_int, port: u32) {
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

fn reactor_register_recv_fd(rfd: c_int, port: u32) {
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

fn reactor_unregister_port(port: u32) {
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

fn reactor_retire_fd(fd: c_int, is_listener: bool) {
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

fn reactor_thread_loop(epfd: c_int, wake_fd: c_int) {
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
struct WirePortTransfer {
    desc_index: u32,
    ool_port_index: u32,
    kind: u8,
    disposition: u8,
    max_prot: u32,
    fd_index: i32,
    mem_offset: u64,
}

enum OutgoingOol {
    Inline { desc_index: u32, bytes: Vec<u8> },
}

struct PreparedWireMsg {
    sender_pid: u32,
    sender_uid: u32,
    sender_euid: u32,
    sender_gid: u32,
    sender_egid: u32,
    remote_disp: u32,
    local_disp: u32,
    has_reply_port: u8,
    reply_port_disp: u8,
    msg_bytes: Vec<u8>,
    port_transfers: Vec<WirePortTransfer>,
    ools: Vec<OutgoingOol>,
    fds_to_send: Vec<c_int>,
    dealloc_ranges: Vec<(u64, u64)>,
    new_recv_fds: Vec<(c_int, u32)>,
    pending_forwards: Vec<(c_int, u32, Vec<StoredMachMsg>)>,
}

fn descriptor_byte_size(desc_type: u8) -> Result<usize, c_int> {
    match desc_type {
        MACH_MSG_PORT_DESCRIPTOR => Ok(12),
        MACH_MSG_OOL_DESCRIPTOR
        | MACH_MSG_OOL_PORTS_DESCRIPTOR
        | MACH_MSG_OOL_VOLATILE_DESCRIPTOR => Ok(16),
        _ => Err(MACH_SEND_INVALID_DATA),
    }
}

fn compute_descriptor_offsets(bytes: &[u8]) -> Result<Vec<usize>, c_int> {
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
enum SimPortKind {
    Normal,
    MemoryEntryOrFile,
    RemoteSend,
}

#[derive(Clone, Copy)]
struct SimPortState {
    kind: SimPortKind,
    send: u32,
    send_once: u32,
    receive: u32,
}

fn validate_port_transfer_step(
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

enum ExportSlot {
    ReplyPort,
    PortDesc { desc_index: u32 },
    OolPort { desc_index: u32, ool_port_index: u32 },
}

enum StagedPortMutation {
    DecrementSend { port: u32 },
    DecrementSendOnce { port: u32 },
    AddRemoteRecvFd { port: u32 },
    MoveReceiveNormal {
        port: u32,
        send_fd: c_int,
        dup_fwd_fd: Option<c_int>,
    },
}

fn prepare_wire_msg_from_raw(
    space: &mut MachPortSpace,
    msg_bytes: Vec<u8>,
    remote_disp: u32,
    local_disp: u32,
    reply_port: u32,
    sender_pid: u32,
    sender_uid: u32,
    sender_euid: u32,
    sender_gid: u32,
    sender_egid: u32,
    pre_ools: Option<&[StoredOol]>,
    dest_check: Option<(u32, u32)>,
) -> Result<PreparedWireMsg, c_int> {
    if msg_bytes.len() < core::mem::size_of::<MachMsgHeader>() {
        return Err(MACH_SEND_INVALID_HEADER);
    }

    let is_forwarding = pre_ools.is_some();
    let hdr = unsafe { core::ptr::read_unaligned(msg_bytes.as_ptr() as *const MachMsgHeader) };

    let mut ools = Vec::new();
    let mut dealloc_ranges = Vec::new();
    let mut export_requests: Vec<(ExportSlot, u32, u32, u32)> = Vec::new();

    if reply_port != MACH_PORT_NULL && local_disp != 0 {
        let export_disp = if is_forwarding {
            translate_sent_right_to_received(local_disp)
        } else {
            local_disp
        };
        export_requests.push((ExportSlot::ReplyPort, reply_port, export_disp, local_disp));
    }

    // Phase 1: Validate descriptor offsets, types, and non-null OOL pointers, and copy OOL data
    // BEFORE mutating any port rights or allocating any FDs.
    if (hdr.msgh_bits & MACH_MSGH_BITS_COMPLEX) != 0 {
        let desc_offsets = compute_descriptor_offsets(&msg_bytes)?;
        for (desc_index, &off) in desc_offsets.iter().enumerate() {
            let desc_type = msg_bytes[off + 11];
            match desc_type {
                MACH_MSG_PORT_DESCRIPTOR => {
                    let pname = u32::from_le_bytes(msg_bytes[off..off + 4].try_into().unwrap());
                    let disp = msg_bytes[off + 10] as u32;
                    let export_disp = if is_forwarding {
                        translate_sent_right_to_received(disp)
                    } else {
                        disp
                    };
                    export_requests.push((
                        ExportSlot::PortDesc {
                            desc_index: desc_index as u32,
                        },
                        pname,
                        export_disp,
                        disp,
                    ));
                }
                MACH_MSG_OOL_DESCRIPTOR | MACH_MSG_OOL_VOLATILE_DESCRIPTOR => {
                    let bytes = if let Some(stored) = pre_ools {
                        stored
                            .iter()
                            .find_map(|o| match o {
                                StoredOol::Bytes {
                                    desc_index: idx,
                                    data,
                                } if *idx == desc_index => Some(data.clone()),
                                StoredOol::Empty { desc_index: idx } if *idx == desc_index => {
                                    Some(Vec::new())
                                }
                                _ => None,
                            })
                            .unwrap_or_default()
                    } else {
                        let addr = unsafe {
                            core::ptr::read_unaligned(msg_bytes.as_ptr().add(off) as *const u64)
                        };
                        let deallocate = msg_bytes[off + 8];
                        let size = u32::from_le_bytes(
                            msg_bytes[off + 12..off + 16].try_into().unwrap(),
                        ) as usize;
                        if size > 0 && addr == 0 {
                            return Err(MACH_SEND_INVALID_DATA);
                        }
                        let mut v = vec![0u8; size];
                        if size > 0 {
                            unsafe {
                                core::ptr::copy_nonoverlapping(
                                    addr as *const u8,
                                    v.as_mut_ptr(),
                                    size,
                                );
                            }
                            if deallocate != 0 {
                                dealloc_ranges.push((addr, size as u64));
                            }
                        }
                        v
                    };
                    ools.push(OutgoingOol::Inline {
                        desc_index: desc_index as u32,
                        bytes,
                    });
                }
                MACH_MSG_OOL_PORTS_DESCRIPTOR => {
                    let disp = msg_bytes[off + 10] as u32;
                    let export_disp = if is_forwarding {
                        translate_sent_right_to_received(disp)
                    } else {
                        disp
                    };
                    let ports_vec = if let Some(stored) = pre_ools {
                        stored
                            .iter()
                            .find_map(|o| match o {
                                StoredOol::Ports {
                                    desc_index: idx,
                                    ports,
                                } if *idx == desc_index => Some(ports.clone()),
                                StoredOol::Empty { desc_index: idx } if *idx == desc_index => {
                                    Some(Vec::new())
                                }
                                _ => None,
                            })
                            .unwrap_or_default()
                    } else {
                        let addr = unsafe {
                            core::ptr::read_unaligned(msg_bytes.as_ptr().add(off) as *const u64)
                        };
                        let deallocate = msg_bytes[off + 8];
                        let count = u32::from_le_bytes(
                            msg_bytes[off + 12..off + 16].try_into().unwrap(),
                        ) as usize;
                        if count > 0 && addr == 0 {
                            return Err(MACH_SEND_INVALID_DATA);
                        }
                        let mut pv = Vec::with_capacity(count);
                        for i in 0..count {
                            let p = unsafe {
                                core::ptr::read_unaligned((addr as *const u32).add(i))
                            };
                            pv.push(p);
                        }
                        if count > 0 && deallocate != 0 {
                            dealloc_ranges.push((addr, (count as u64) * 4));
                        }
                        pv
                    };

                    for (ool_idx, pname) in ports_vec.into_iter().enumerate() {
                        export_requests.push((
                            ExportSlot::OolPort {
                                desc_index: desc_index as u32,
                                ool_port_index: ool_idx as u32,
                            },
                            pname,
                            export_disp,
                            disp,
                        ));
                    }
                }
                _ => return Err(MACH_SEND_INVALID_DATA),
            }
        }
    }

    // Phase 2: Cumulative port-right availability check (when not forwarding already-queued msgs).
    if !is_forwarding {
        let mut sim: HashMap<u32, SimPortState> = HashMap::new();
        if let Some((dest_port, dest_disp)) = dest_check {
            validate_port_transfer_step(space, &mut sim, dest_port, dest_disp, false)?;
        }
        for &(_, port, export_disp, _) in &export_requests {
            validate_port_transfer_step(space, &mut sim, port, export_disp, false)?;
        }
    }

    // Phase 3: Allocate all needed FDs (dup_cloexec / socketpair) WITHOUT mutating `space.ports`.
    // If any FD allocation fails, close all newly created FDs and return Err cleanly.
    let mut created_fds: Vec<c_int> = Vec::new();
    let mut fds_to_send: Vec<c_int> = Vec::new();
    let mut new_recv_fds: Vec<(c_int, u32)> = Vec::new();
    let mut port_transfers: Vec<WirePortTransfer> = Vec::new();
    let mut staged_mutations: Vec<StagedPortMutation> = Vec::new();
    let mut staged_move_recv_send_fds: HashMap<u32, c_int> = HashMap::new();
    let mut staged_send_dec: HashMap<u32, u32> = HashMap::new();
    let mut staged_send_once_dec: HashMap<u32, u32> = HashMap::new();
    let mut staged_extra_recv_fds: HashMap<u32, usize> = HashMap::new();

    let mut has_reply_port = 0u8;
    let mut reply_port_disp = 0u8;

    let close_created = |fds: Vec<c_int>| {
        for fd in fds {
            close_fd(fd);
        }
    };

    for (slot, port, disp, orig_disp) in export_requests {
        let translated = translate_sent_right_to_received(disp) as u8;
        let export_res: Result<(u8, u8, u32, i32, u64), c_int> = if port == MACH_PORT_NULL {
            Ok((TRANSFER_KIND_NULL_OR_DEAD, translated, 0, -1, 0))
        } else if port == MACH_PORT_DEAD {
            Ok((TRANSFER_KIND_NULL_OR_DEAD, translated, u32::MAX, -1, 0))
        } else if let Some(&staged_sfd) = staged_move_recv_send_fds.get(&port) {
            let entry = space.ports.get(&port);
            let avail_send = entry
                .map(|e| e.urefs_send.saturating_sub(*staged_send_dec.get(&port).unwrap_or(&0)))
                .unwrap_or(0);
            let avail_so = entry
                .map(|e| {
                    e.urefs_send_once
                        .saturating_sub(*staged_send_once_dec.get(&port).unwrap_or(&0))
                })
                .unwrap_or(0);
            let ok = match disp {
                MACH_MSG_TYPE_COPY_SEND | MACH_MSG_TYPE_MOVE_SEND => avail_send > 0,
                MACH_MSG_TYPE_MOVE_SEND_ONCE => avail_so > 0,
                _ => false,
            };
            if !ok {
                Err(MACH_SEND_INVALID_DATA)
            } else if let Ok(dup_fd) = dup_cloexec(staged_sfd) {
                created_fds.push(dup_fd);
                let idx = fds_to_send.len() as i32;
                fds_to_send.push(dup_fd);
                if disp == MACH_MSG_TYPE_MOVE_SEND {
                    *staged_send_dec.entry(port).or_insert(0) += 1;
                    staged_mutations.push(StagedPortMutation::DecrementSend { port });
                } else if disp == MACH_MSG_TYPE_MOVE_SEND_ONCE {
                    *staged_send_once_dec.entry(port).or_insert(0) += 1;
                    staged_mutations.push(StagedPortMutation::DecrementSendOnce { port });
                }
                Ok((TRANSFER_KIND_SEND, translated, 0, idx, 0))
            } else {
                Err(MACH_SEND_INVALID_DATA)
            }
        } else if let Some(entry) = space.ports.get(&port) {
            let has_listener = space.service_sockets.contains_key(&port);
            let avail_send = entry
                .urefs_send
                .saturating_sub(*staged_send_dec.get(&port).unwrap_or(&0));
            let avail_so = entry
                .urefs_send_once
                .saturating_sub(*staged_send_once_dec.get(&port).unwrap_or(&0));
            match entry.kind {
                PortKind::MemoryEntry {
                    fd,
                    max_prot,
                    base_offset,
                } => {
                    let ok = match disp {
                        MACH_MSG_TYPE_COPY_SEND | MACH_MSG_TYPE_MOVE_SEND | MACH_MSG_TYPE_MAKE_SEND => {
                            avail_send > 0
                        }
                        _ => false,
                    };
                    if !ok {
                        Err(MACH_SEND_INVALID_DATA)
                    } else if let Ok(dup_fd) = dup_cloexec(fd) {
                        created_fds.push(dup_fd);
                        let idx = fds_to_send.len() as i32;
                        fds_to_send.push(dup_fd);
                        if disp == MACH_MSG_TYPE_MOVE_SEND {
                            *staged_send_dec.entry(port).or_insert(0) += 1;
                            staged_mutations.push(StagedPortMutation::DecrementSend { port });
                        }
                        Ok((
                            TRANSFER_KIND_MEMORY_ENTRY,
                            translated,
                            max_prot,
                            idx,
                            base_offset,
                        ))
                    } else {
                        Err(MACH_SEND_INVALID_DATA)
                    }
                }
                PortKind::FilePort(fd) => {
                    let ok = match disp {
                        MACH_MSG_TYPE_COPY_SEND | MACH_MSG_TYPE_MOVE_SEND | MACH_MSG_TYPE_MAKE_SEND => {
                            avail_send > 0
                        }
                        _ => false,
                    };
                    if !ok {
                        Err(MACH_SEND_INVALID_DATA)
                    } else if let Ok(dup_fd) = dup_cloexec(fd) {
                        created_fds.push(dup_fd);
                        let idx = fds_to_send.len() as i32;
                        fds_to_send.push(dup_fd);
                        if disp == MACH_MSG_TYPE_MOVE_SEND {
                            *staged_send_dec.entry(port).or_insert(0) += 1;
                            staged_mutations.push(StagedPortMutation::DecrementSend { port });
                        }
                        Ok((TRANSFER_KIND_FILE_PORT, translated, 0, idx, 0))
                    } else {
                        Err(MACH_SEND_INVALID_DATA)
                    }
                }
                PortKind::RemoteSend { send_fd } => {
                    let ok = match disp {
                        MACH_MSG_TYPE_COPY_SEND | MACH_MSG_TYPE_MOVE_SEND => avail_send > 0,
                        MACH_MSG_TYPE_MOVE_SEND_ONCE => avail_so > 0,
                        _ => false,
                    };
                    if !ok {
                        Err(MACH_SEND_INVALID_DATA)
                    } else if let Ok(dup_fd) = dup_cloexec(send_fd) {
                        created_fds.push(dup_fd);
                        let idx = fds_to_send.len() as i32;
                        fds_to_send.push(dup_fd);
                        if disp == MACH_MSG_TYPE_MOVE_SEND {
                            *staged_send_dec.entry(port).or_insert(0) += 1;
                            staged_mutations.push(StagedPortMutation::DecrementSend { port });
                        } else if disp == MACH_MSG_TYPE_MOVE_SEND_ONCE {
                            *staged_send_once_dec.entry(port).or_insert(0) += 1;
                            staged_mutations.push(StagedPortMutation::DecrementSendOnce { port });
                        }
                        Ok((TRANSFER_KIND_SEND, translated, 0, idx, 0))
                    } else {
                        Err(MACH_SEND_INVALID_DATA)
                    }
                }
                PortKind::Normal => {
                    if disp == MACH_MSG_TYPE_MOVE_RECEIVE {
                        if entry.urefs_receive == 0 {
                            Err(MACH_SEND_INVALID_DATA)
                        } else {
                            let mut sv = [-1i32; 2];
                            if unsafe {
                                socketpair(
                                    AF_UNIX,
                                    SOCK_STREAM_OR_SEQPACKET | SOCK_CLOEXEC,
                                    0,
                                    sv.as_mut_ptr(),
                                )
                            } != 0
                            {
                                Err(MACH_SEND_INVALID_DATA)
                            } else {
                                let (send_fd, recv_fd) = (sv[0], sv[1]);
                                created_fds.push(send_fd);
                                created_fds.push(recv_fd);
                                staged_move_recv_send_fds.insert(port, send_fd);

                                let extra_rfds = *staged_extra_recv_fds.get(&port).unwrap_or(&0);
                                let keep_remote = avail_send > 0
                                    || avail_so > 0
                                    || entry.remote_recv_fds + extra_rfds > 0
                                    || has_listener;
                                let dup_fwd_fd = if keep_remote && !entry.queue.is_empty() {
                                    dup_cloexec(send_fd).ok().inspect(|&dfd| created_fds.push(dfd))
                                } else {
                                    None
                                };
                                staged_mutations.push(StagedPortMutation::MoveReceiveNormal {
                                    port,
                                    send_fd,
                                    dup_fwd_fd,
                                });
                                let idx = fds_to_send.len() as i32;
                                fds_to_send.push(recv_fd);
                                Ok((TRANSFER_KIND_RECEIVE, translated, 0, idx, 0))
                            }
                        }
                    } else {
                        let ok = match disp {
                            MACH_MSG_TYPE_MAKE_SEND | MACH_MSG_TYPE_MAKE_SEND_ONCE => {
                                entry.urefs_receive > 0
                            }
                            MACH_MSG_TYPE_COPY_SEND | MACH_MSG_TYPE_MOVE_SEND => avail_send > 0,
                            MACH_MSG_TYPE_MOVE_SEND_ONCE => avail_so > 0,
                            _ => false,
                        };
                        if !ok {
                            Err(MACH_SEND_INVALID_DATA)
                        } else {
                            let mut sv = [-1i32; 2];
                            if unsafe {
                                socketpair(
                                    AF_UNIX,
                                    SOCK_STREAM_OR_SEQPACKET | SOCK_CLOEXEC,
                                    0,
                                    sv.as_mut_ptr(),
                                )
                            } != 0
                            {
                                Err(MACH_SEND_INVALID_DATA)
                            } else {
                                let (send_fd, recv_fd) = (sv[0], sv[1]);
                                created_fds.push(send_fd);
                                created_fds.push(recv_fd);
                                *staged_extra_recv_fds.entry(port).or_insert(0) += 1;
                                new_recv_fds.push((recv_fd, port));
                                let idx = fds_to_send.len() as i32;
                                fds_to_send.push(send_fd);
                                staged_mutations.push(StagedPortMutation::AddRemoteRecvFd { port });
                                if disp == MACH_MSG_TYPE_MOVE_SEND {
                                    *staged_send_dec.entry(port).or_insert(0) += 1;
                                    staged_mutations.push(StagedPortMutation::DecrementSend { port });
                                } else if disp == MACH_MSG_TYPE_MOVE_SEND_ONCE {
                                    *staged_send_once_dec.entry(port).or_insert(0) += 1;
                                    staged_mutations
                                        .push(StagedPortMutation::DecrementSendOnce { port });
                                }
                                Ok((TRANSFER_KIND_SEND, translated, 0, idx, 0))
                            }
                        }
                    }
                }
                PortKind::PortSet(_) | PortKind::ThreadPort(_) => Err(MACH_SEND_INVALID_DATA),
            }
        } else {
            Err(MACH_SEND_INVALID_DATA)
        };

        let (kind, tdisp, max_prot, fd_index, mem_offset) = match export_res {
            Ok(v) => v,
            Err(_) if is_forwarding => (
                TRANSFER_KIND_NULL_OR_DEAD,
                translate_sent_right_to_received(orig_disp) as u8,
                u32::MAX,
                -1,
                0,
            ),
            Err(e) => {
                close_created(created_fds);
                return Err(e);
            }
        };

        match slot {
            ExportSlot::ReplyPort => {
                if kind == TRANSFER_KIND_NULL_OR_DEAD {
                    has_reply_port = 2;
                    reply_port_disp = tdisp;
                } else {
                    has_reply_port = 1;
                    reply_port_disp = tdisp;
                }
            }
            ExportSlot::PortDesc { desc_index } => {
                port_transfers.push(WirePortTransfer {
                    desc_index,
                    ool_port_index: u32::MAX,
                    kind,
                    disposition: tdisp,
                    max_prot,
                    fd_index,
                    mem_offset,
                });
            }
            ExportSlot::OolPort {
                desc_index,
                ool_port_index,
            } => {
                port_transfers.push(WirePortTransfer {
                    desc_index,
                    ool_port_index,
                    kind,
                    disposition: tdisp,
                    max_prot,
                    fd_index,
                    mem_offset,
                });
            }
        }
    }

    // Phase 4: Commit all staged `space.ports` mutations (now 100% infallible).
    let mut pending_forwards: Vec<(c_int, u32, Vec<StoredMachMsg>)> = Vec::new();
    for m in staged_mutations {
        match m {
            StagedPortMutation::AddRemoteRecvFd { port } => {
                if let Some(entry) = space.ports.get_mut(&port) {
                    entry.remote_recv_fds += 1;
                }
            }
            StagedPortMutation::DecrementSend { port } => {
                if let Some(entry) = space.ports.get_mut(&port) {
                    if entry.urefs_send > 0 {
                        entry.urefs_send -= 1;
                    }
                    let _ = space.cleanup_if_empty(port);
                }
            }
            StagedPortMutation::DecrementSendOnce { port } => {
                if let Some(entry) = space.ports.get_mut(&port) {
                    if entry.urefs_send_once > 0 {
                        entry.urefs_send_once -= 1;
                    }
                    let _ = space.cleanup_if_empty(port);
                }
            }
            StagedPortMutation::MoveReceiveNormal {
                port,
                send_fd,
                dup_fwd_fd,
            } => {
                let has_listener = space.service_sockets.contains_key(&port);
                if let Some(entry) = space.ports.get_mut(&port) {
                    let queued: Vec<StoredMachMsg> = entry.queue.drain(..).collect();
                    entry.urefs_receive = 0;
                    let keep_remote = entry.urefs_send > 0
                        || entry.urefs_send_once > 0
                        || entry.remote_recv_fds > 0
                        || has_listener;
                    if keep_remote {
                        if !queued.is_empty() {
                            if let Some(dup_fwd) = dup_fwd_fd {
                                entry.forwarding_queued = true;
                                pending_forwards.push((dup_fwd, port, queued));
                            }
                        }
                        entry.kind = PortKind::RemoteSend { send_fd };
                    } else {
                        if let Some(dfd) = dup_fwd_fd {
                            close_fd(dfd);
                        }
                        if !queued.is_empty() {
                            pending_forwards.push((send_fd, 0, queued));
                        } else {
                            close_fd(send_fd);
                        }
                        let _ = space.cleanup_if_empty(port);
                    }
                } else {
                    if let Some(dfd) = dup_fwd_fd {
                        close_fd(dfd);
                    }
                    close_fd(send_fd);
                }
            }
        }
    }

    Ok(PreparedWireMsg {
        sender_pid,
        sender_uid,
        sender_euid,
        sender_gid,
        sender_egid,
        remote_disp,
        local_disp,
        has_reply_port,
        reply_port_disp,
        msg_bytes,
        port_transfers,
        ools,
        fds_to_send,
        dealloc_ranges,
        new_recv_fds,
        pending_forwards,
    })
}

fn dispatch_prepared_wire_msg(
    target_fd: c_int,
    mut prep: PreparedWireMsg,
    timeout_ms: Option<u32>,
) -> Result<(), c_int> {
    // Register any new receive FDs created for reply/descriptor ports before sending
    for (rfd, port) in core::mem::take(&mut prep.new_recv_fds) {
        reactor_register_recv_fd(rfd, port);
    }

    // Forward any queued messages drained during MOVE_RECEIVE onto the new socketpair
    let forwards = core::mem::take(&mut prep.pending_forwards);
    for (fwd_fd, fwd_port, msgs) in forwards {
        for m in msgs {
            let fwd_prep = {
                let g = mach_global();
                let mut space = g.space.lock().unwrap();
                prepare_wire_msg_from_raw(
                    &mut space,
                    m.bytes,
                    m.sender_remote_disp,
                    m.sender_local_disp,
                    m.sender_reply_port,
                    m.sender_pid,
                    m.sender_uid,
                    m.sender_euid,
                    m.sender_gid,
                    m.sender_egid,
                    Some(&m.ools),
                    None,
                )
            };
            if let Ok(fp) = fwd_prep {
                let _ = dispatch_prepared_wire_msg(fwd_fd, fp, None);
            }
        }
        close_fd(fwd_fd);
        if fwd_port != 0 {
            let g = mach_global();
            let mut space = g.space.lock().unwrap();
            if let Some(entry) = space.ports.get_mut(&fwd_port) {
                entry.forwarding_queued = false;
            }
            g.cvar.notify_all();
        }
    }

    // Estimate serialized frame size; offload OOL payloads > 32 KiB total to memfd
    let inline_ool_total: usize = prep
        .ools
        .iter()
        .map(|o| match o {
            OutgoingOol::Inline { bytes, .. } => bytes.len(),
        })
        .sum();
    let base_len = 64 + prep.msg_bytes.len() + prep.port_transfers.len() * 26 + prep.ools.len() * 13;
    let use_memfd = base_len + inline_ool_total > WIRE_INLINE_OOL_LIMIT;

    let mut frame = Vec::with_capacity(base_len + if use_memfd { 0 } else { inline_ool_total });
    frame.extend_from_slice(&WIRE_MAGIC.to_le_bytes());
    frame.extend_from_slice(&WIRE_VERSION.to_le_bytes());
    frame.extend_from_slice(&0u16.to_le_bytes());
    frame.extend_from_slice(&prep.sender_pid.to_le_bytes());
    frame.extend_from_slice(&prep.sender_uid.to_le_bytes());
    frame.extend_from_slice(&prep.sender_euid.to_le_bytes());
    frame.extend_from_slice(&prep.sender_gid.to_le_bytes());
    frame.extend_from_slice(&prep.sender_egid.to_le_bytes());
    frame.extend_from_slice(&prep.remote_disp.to_le_bytes());
    frame.extend_from_slice(&prep.local_disp.to_le_bytes());
    frame.push(prep.has_reply_port);
    frame.push(prep.reply_port_disp);
    frame.extend_from_slice(&(prep.msg_bytes.len() as u32).to_le_bytes());
    frame.extend_from_slice(&prep.msg_bytes);
    frame.extend_from_slice(&(prep.port_transfers.len() as u32).to_le_bytes());
    for pt in &prep.port_transfers {
        frame.extend_from_slice(&pt.desc_index.to_le_bytes());
        frame.extend_from_slice(&pt.ool_port_index.to_le_bytes());
        frame.push(pt.kind);
        frame.push(pt.disposition);
        frame.extend_from_slice(&pt.max_prot.to_le_bytes());
        frame.extend_from_slice(&pt.fd_index.to_le_bytes());
        frame.extend_from_slice(&pt.mem_offset.to_le_bytes());
    }
    frame.extend_from_slice(&(prep.ools.len() as u32).to_le_bytes());
    for ool in &prep.ools {
        let OutgoingOol::Inline { desc_index, bytes } = ool;
        frame.extend_from_slice(&desc_index.to_le_bytes());
        frame.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        if use_memfd && !bytes.is_empty() {
            match create_memfd_with_bytes(bytes) {
                Ok(mfd) => {
                    let idx = prep.fds_to_send.len() as i32;
                    prep.fds_to_send.push(mfd);
                    frame.push(1u8);
                    frame.extend_from_slice(&idx.to_le_bytes());
                }
                Err(_) => {
                    frame.push(0u8);
                    frame.extend_from_slice(&(-1i32).to_le_bytes());
                    frame.extend_from_slice(bytes);
                }
            }
        } else {
            frame.push(0u8);
            frame.extend_from_slice(&(-1i32).to_le_bytes());
            frame.extend_from_slice(bytes);
        }
    }

    let send_res = send_seqpacket_with_fds(target_fd, &frame, &prep.fds_to_send, timeout_ms);
    for fd in prep.fds_to_send.drain(..) {
        close_fd(fd);
    }
    if send_res.is_ok() {
        for (addr, size) in prep.dealloc_ranges.drain(..) {
            darwin_mach_vm_deallocate(MACH_TASK_SELF_PORT, addr, size);
        }
    }
    send_res
}

struct WireReader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> WireReader<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }
    fn read_u8(&mut self) -> Option<u8> {
        let b = *self.buf.get(self.pos)?;
        self.pos += 1;
        Some(b)
    }
    fn read_u16(&mut self) -> Option<u16> {
        let s = self.buf.get(self.pos..self.pos + 2)?;
        self.pos += 2;
        Some(u16::from_le_bytes(s.try_into().unwrap()))
    }
    fn read_u32(&mut self) -> Option<u32> {
        let s = self.buf.get(self.pos..self.pos + 4)?;
        self.pos += 4;
        Some(u32::from_le_bytes(s.try_into().unwrap()))
    }
    fn read_i32(&mut self) -> Option<i32> {
        let s = self.buf.get(self.pos..self.pos + 4)?;
        self.pos += 4;
        Some(i32::from_le_bytes(s.try_into().unwrap()))
    }
    fn read_u64(&mut self) -> Option<u64> {
        let s = self.buf.get(self.pos..self.pos + 8)?;
        self.pos += 8;
        Some(u64::from_le_bytes(s.try_into().unwrap()))
    }
    fn read_bytes(&mut self, len: usize) -> Option<&'a [u8]> {
        let end = self.pos.checked_add(len)?;
        let s = self.buf.get(self.pos..end)?;
        self.pos = end;
        Some(s)
    }
}

fn deliver_wire_frame(target_port: u32, frame_bytes: &[u8], scm_fds: &[c_int]) {
    let close_all = |taken: &[bool]| {
        for (i, &fd) in scm_fds.iter().enumerate() {
            if !taken.get(i).copied().unwrap_or(false) {
                close_fd(fd);
            }
        }
    };

    let mut r = WireReader::new(frame_bytes);
    let Some(magic) = r.read_u32() else {
        close_all(&[]);
        return;
    };
    let Some(version) = r.read_u16() else {
        close_all(&[]);
        return;
    };
    let Some(_flags) = r.read_u16() else {
        close_all(&[]);
        return;
    };
    if magic != WIRE_MAGIC || version != WIRE_VERSION {
        close_all(&[]);
        return;
    }

    let (Some(sender_pid), Some(sender_uid), Some(sender_euid), Some(sender_gid), Some(sender_egid)) =
        (r.read_u32(), r.read_u32(), r.read_u32(), r.read_u32(), r.read_u32())
    else {
        close_all(&[]);
        return;
    };
    let (Some(remote_disp), Some(local_disp)) = (r.read_u32(), r.read_u32()) else {
        close_all(&[]);
        return;
    };
    let (Some(has_reply_port), Some(reply_port_disp)) = (r.read_u8(), r.read_u8()) else {
        close_all(&[]);
        return;
    };
    let Some(msg_len) = r.read_u32() else {
        close_all(&[]);
        return;
    };
    let Some(msg_slice) = r.read_bytes(msg_len as usize) else {
        close_all(&[]);
        return;
    };
    let mut msg_bytes = msg_slice.to_vec();

    let Some(num_transfers) = r.read_u32() else {
        close_all(&[]);
        return;
    };
    let mut port_transfers = Vec::with_capacity((num_transfers as usize).min(4096));
    for _ in 0..num_transfers {
        let (
            Some(desc_index),
            Some(ool_port_index),
            Some(kind),
            Some(disposition),
            Some(max_prot),
            Some(fd_index),
            Some(mem_offset),
        ) = (
            r.read_u32(),
            r.read_u32(),
            r.read_u8(),
            r.read_u8(),
            r.read_u32(),
            r.read_i32(),
            r.read_u64(),
        )
        else {
            close_all(&[]);
            return;
        };
        port_transfers.push(WirePortTransfer {
            desc_index,
            ool_port_index,
            kind,
            disposition,
            max_prot,
            fd_index,
            mem_offset,
        });
    }

    let Some(num_ools) = r.read_u32() else {
        close_all(&[]);
        return;
    };
    let mut raw_ools: Vec<(u32, u32, u8, i32, Vec<u8>)> =
        Vec::with_capacity((num_ools as usize).min(4096));
    for _ in 0..num_ools {
        let (Some(desc_index), Some(size), Some(inline_or_memfd), Some(fd_index)) =
            (r.read_u32(), r.read_u32(), r.read_u8(), r.read_i32())
        else {
            close_all(&[]);
            return;
        };
        let bytes = if inline_or_memfd == 0 {
            let Some(s) = r.read_bytes(size as usize) else {
                close_all(&[]);
                return;
            };
            s.to_vec()
        } else {
            Vec::new()
        };
        raw_ools.push((desc_index, size, inline_or_memfd, fd_index, bytes));
    }

    // Check if target_port was converted to RemoteSend via MOVE_RECEIVE while frame was in-flight
    let fwd_fd = {
        let g = mach_global();
        let mut space = g.space.lock().unwrap();
        loop {
            match space.ports.get(&target_port) {
                Some(e) => match e.kind {
                    PortKind::RemoteSend { send_fd: _ } if e.forwarding_queued => {
                        space = g.cvar.wait(space).unwrap();
                    }
                    PortKind::RemoteSend { send_fd } => {
                        break dup_cloexec(send_fd).ok();
                    }
                    PortKind::Normal if e.urefs_receive > 0 => break None,
                    _ => {
                        drop(space);
                        close_all(&[]);
                        return;
                    }
                },
                None => {
                    drop(space);
                    close_all(&[]);
                    return;
                }
            }
        }
    };

    if let Some(target_fwd) = fwd_fd {
        let _ = send_seqpacket_with_fds(target_fwd, frame_bytes, scm_fds, None);
        close_fd(target_fwd);
        close_all(&[]);
        return;
    }

    // Read any memfd OOL payloads outside the `space` lock
    let mut ools: Vec<StoredOol> = Vec::with_capacity(raw_ools.len());
    for (desc_index, size, inline_or_memfd, fd_index, inline_bytes) in raw_ools {
        if size == 0 {
            ools.push(StoredOol::Empty {
                desc_index: desc_index as usize,
            });
        } else if inline_or_memfd == 0 {
            ools.push(StoredOol::Bytes {
                desc_index: desc_index as usize,
                data: inline_bytes,
            });
        } else if let Some(&mfd) = scm_fds.get(fd_index as usize) {
            let mut buf = vec![0u8; size as usize];
            if read_exact_fd(mfd, &mut buf).is_err() {
                close_all(&[]);
                return;
            }
            ools.push(StoredOol::Bytes {
                desc_index: desc_index as usize,
                data: buf,
            });
        } else {
            close_all(&[]);
            return;
        }
    }

    let mut fd_taken = vec![false; scm_fds.len()];
    let mut new_recv_fds: Vec<(c_int, u32)> = Vec::new();

    {
        let g = mach_global();
        let mut space = g.space.lock().unwrap();
        if !space
            .ports
            .get(&target_port)
            .is_some_and(|e| matches!(e.kind, PortKind::Normal) && e.urefs_receive > 0)
        {
            drop(space);
            close_all(&fd_taken);
            return;
        }

        let mut import_fd = |fd_index: i32, disp: u8, kind: u8, max_prot: u32, mem_offset: u64| -> u32 {
            if kind == TRANSFER_KIND_NULL_OR_DEAD {
                return if max_prot == u32::MAX {
                    MACH_PORT_DEAD
                } else {
                    MACH_PORT_NULL
                };
            }
            let Ok(idx) = usize::try_from(fd_index) else {
                return MACH_PORT_NULL;
            };
            let Some(&raw_fd) = scm_fds.get(idx) else {
                return MACH_PORT_NULL;
            };
            if raw_fd < 0 {
                return MACH_PORT_NULL;
            }
            let fd = if fd_taken[idx] {
                match dup_cloexec(raw_fd) {
                    Ok(d) => d,
                    Err(_) => return MACH_PORT_NULL,
                }
            } else {
                fd_taken[idx] = true;
                raw_fd
            };

            let p = space.alloc_name();
            match kind {
                TRANSFER_KIND_SEND => {
                    let mut entry = MachPortEntry::new(PortKind::RemoteSend { send_fd: fd });
                    if disp as u32 == MACH_MSG_TYPE_MOVE_SEND_ONCE {
                        entry.urefs_send_once = 1;
                    } else {
                        entry.urefs_send = 1;
                    }
                    space.ports.insert(p, entry);
                }
                TRANSFER_KIND_RECEIVE => {
                    let mut entry = MachPortEntry::new(PortKind::Normal);
                    entry.urefs_receive = 1;
                    space.ports.insert(p, entry);
                    new_recv_fds.push((fd, p));
                }
                TRANSFER_KIND_MEMORY_ENTRY => {
                    let mut entry = MachPortEntry::new(PortKind::MemoryEntry {
                        fd,
                        max_prot,
                        base_offset: mem_offset,
                    });
                    entry.urefs_send = 1;
                    space.ports.insert(p, entry);
                }
                TRANSFER_KIND_FILE_PORT => {
                    let mut entry = MachPortEntry::new(PortKind::FilePort(fd));
                    entry.urefs_send = 1;
                    space.ports.insert(p, entry);
                }
                _ => {
                    close_fd(fd);
                    return MACH_PORT_NULL;
                }
            }
            p
        };

        let desc_offsets = if msg_bytes.len() >= core::mem::size_of::<MachMsgHeader>() {
            let hdr =
                unsafe { core::ptr::read_unaligned(msg_bytes.as_ptr() as *const MachMsgHeader) };
            if (hdr.msgh_bits & MACH_MSGH_BITS_COMPLEX) != 0 {
                match compute_descriptor_offsets(&msg_bytes) {
                    Ok(offs) => offs,
                    Err(_) => {
                        drop(space);
                        close_all(&fd_taken);
                        return;
                    }
                }
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };

        let reply_local = if has_reply_port == 1 {
            import_fd(0, reply_port_disp, TRANSFER_KIND_SEND, 0, 0)
        } else if has_reply_port == 2 {
            MACH_PORT_DEAD
        } else {
            MACH_PORT_NULL
        };

        let mut ool_port_groups: HashMap<usize, Vec<(u32, u32)>> = HashMap::new();
        for pt in &port_transfers {
            let local_p = import_fd(
                pt.fd_index,
                pt.disposition,
                pt.kind,
                pt.max_prot,
                pt.mem_offset,
            );
            let d_idx = pt.desc_index as usize;
            if let Some(&off) = desc_offsets.get(d_idx) {
                if pt.ool_port_index == u32::MAX {
                    if off + 12 <= msg_bytes.len() {
                        msg_bytes[off..off + 4].copy_from_slice(&local_p.to_le_bytes());
                        msg_bytes[off + 10] = pt.disposition;
                    }
                } else {
                    if off + 16 <= msg_bytes.len() {
                        msg_bytes[off + 10] = pt.disposition;
                    }
                    ool_port_groups
                        .entry(d_idx)
                        .or_default()
                        .push((pt.ool_port_index, local_p));
                }
            }
        }

        // Also handle OOL_PORTS_DESCRIPTORs with count == 0 and translate disposition
        for (d_idx, &off) in desc_offsets.iter().enumerate() {
            if off + 16 <= msg_bytes.len()
                && msg_bytes[off + 11] == MACH_MSG_OOL_PORTS_DESCRIPTOR
            {
                let count = u32::from_le_bytes(msg_bytes[off + 12..off + 16].try_into().unwrap());
                let orig_disp = msg_bytes[off + 10] as u32;
                msg_bytes[off + 10] = translate_sent_right_to_received(orig_disp) as u8;
                if count == 0 {
                    ools.push(StoredOol::Empty { desc_index: d_idx });
                }
            }
        }

        for (d_idx, mut pairs) in ool_port_groups {
            pairs.sort_by_key(|&(idx, _)| idx);
            let ports = pairs.into_iter().map(|(_, p)| p).collect();
            ools.push(StoredOol::Ports {
                desc_index: d_idx,
                ports,
            });
        }

        if let Some(entry) = space.ports.get_mut(&target_port) {
            let seqno = entry.seqno;
            entry.seqno = entry.seqno.wrapping_add(1);
            entry.queue.push_back(StoredMachMsg {
                bytes: msg_bytes,
                ools,
                seqno,
                sender_remote_disp: remote_disp,
                sender_local_disp: local_disp,
                sender_reply_port: reply_local,
                dest_port: target_port,
                sender_pid,
                sender_uid,
                sender_euid,
                sender_gid,
                sender_egid,
            });
            space.wake_port_waiters(target_port);
            g.cvar.notify_all();
        }
    }

    close_all(&fd_taken);
    for (rfd, new_port) in new_recv_fds {
        reactor_register_recv_fd(rfd, new_port);
    }
}

// ============================================================================
// Helpers for `kqueue.rs` & `dispatch.rs` EVFILT_MACHPORT / MACH_RECV
// ============================================================================

#[allow(dead_code)]
pub(crate) fn is_port_alive(port: u32) -> bool {
    let g = mach_global();
    let space = g.space.lock().unwrap();
    space
        .ports
        .get(&port)
        .is_some_and(|e| e.urefs_receive > 0 || matches!(e.kind, PortKind::PortSet(_)))
}

pub(crate) fn register_port_wake_fd(port: u32, wake_fd: c_int) -> bool {
    let g = mach_global();
    let mut space = g.space.lock().unwrap();
    let Some(entry) = space.ports.get_mut(&port) else {
        return false;
    };
    if !entry.wake_fds.contains(&wake_fd) {
        entry.wake_fds.push(wake_fd);
    }
    true
}

pub(crate) fn unregister_port_wake_fd(port: u32, wake_fd: c_int) {
    let g = mach_global();
    let mut space = g.space.lock().unwrap();
    if let Some(entry) = space.ports.get_mut(&port) {
        entry.wake_fds.retain(|&fd| fd != wake_fd);
    }
}

pub(crate) fn port_has_pending_msg(port: u32) -> bool {
    let g = mach_global();
    let space = g.space.lock().unwrap();
    space.find_ready_port(port).is_some()
}

// ============================================================================
// `mach_port_*` API
// ============================================================================

pub extern "C" fn darwin_mach_port_allocate(
    _task: u32,
    right: u32,
    name_out: *mut u32,
) -> c_int {
    if name_out.is_null() {
        return KERN_INVALID_ARGUMENT;
    }
    let g = mach_global();
    let mut space = g.space.lock().unwrap();
    let name = space.alloc_name();
    let entry = match right {
        MACH_PORT_RIGHT_RECEIVE => {
            let mut e = MachPortEntry::new(PortKind::Normal);
            e.urefs_receive = 1;
            e
        }
        MACH_PORT_RIGHT_PORT_SET => MachPortEntry::new(PortKind::PortSet(Vec::new())),
        MACH_PORT_RIGHT_DEAD_NAME => {
            let mut e = MachPortEntry::new(PortKind::Normal);
            e.urefs_dead_name = 1;
            e
        }
        _ => return KERN_INVALID_VALUE,
    };
    space.ports.insert(name, entry);
    unsafe { *name_out = name };
    KERN_SUCCESS
}

pub extern "C" fn darwin_mach_port_construct(
    _task: u32,
    options: *const MachPortOptions,
    context: u64,
    name_out: *mut u32,
) -> c_int {
    if name_out.is_null() {
        return KERN_INVALID_ARGUMENT;
    }
    let opts = if options.is_null() {
        MachPortOptions::default()
    } else {
        unsafe { *options }
    };
    let g = mach_global();
    let mut space = g.space.lock().unwrap();
    let name = space.alloc_name();
    let mut entry = MachPortEntry::new(PortKind::Normal);
    entry.urefs_receive = 1;
    entry.context = context;
    if (opts.flags & MPO_QLIMIT) != 0 {
        entry.qlimit = opts.mpl_qlimit.max(1);
    }
    if (opts.flags & MPO_CONTEXT_AS_GUARD) != 0 {
        entry.guarded = true;
    }
    if (opts.flags & MPO_INSERT_SEND_RIGHT) != 0 {
        entry.urefs_send = 1;
    }
    space.ports.insert(name, entry);
    unsafe { *name_out = name };
    KERN_SUCCESS
}

pub extern "C" fn darwin_mach_port_destruct(
    _task: u32,
    name: u32,
    srdelta: i32,
    guard: u64,
) -> c_int {
    if name == MACH_PORT_NULL || name == MACH_PORT_DEAD {
        return KERN_INVALID_NAME;
    }
    let g = mach_global();
    let mut space = g.space.lock().unwrap();
    let Some(entry) = space.ports.get_mut(&name) else {
        return KERN_INVALID_NAME;
    };
    if entry.urefs_receive == 0 {
        return KERN_INVALID_RIGHT;
    }
    if entry.guarded && entry.context != guard {
        return KERN_INVALID_ARGUMENT;
    }
    if srdelta < 0 {
        let sub = (-srdelta) as u32;
        if entry.urefs_send < sub {
            return KERN_INVALID_VALUE;
        }
        entry.urefs_send -= sub;
    } else {
        entry.urefs_send = entry.urefs_send.saturating_add(srdelta as u32);
    }
    entry.urefs_receive = 0;
    entry.guarded = false;
    entry.remote_recv_fds = 0;
    entry.forwarding_queued = false;
    let listener_sock = space.service_sockets.remove(&name);
    let (_, cleaned_sock) = space.cleanup_if_empty(name);
    let sock_path = listener_sock.or(cleaned_sock);
    g.cvar.notify_all();
    drop(space);
    reactor_unregister_port(name);
    if let Some(p) = sock_path {
        if let Ok(cp) = std::ffi::CString::new(p) {
            unsafe { unlink(cp.as_ptr()) };
        }
    }
    KERN_SUCCESS
}

pub extern "C" fn darwin_mach_port_deallocate(_task: u32, name: u32) -> c_int {
    if name == MACH_PORT_NULL || name == MACH_PORT_DEAD {
        return KERN_SUCCESS;
    }
    let g = mach_global();
    let mut space = g.space.lock().unwrap();
    let Some(entry) = space.ports.get_mut(&name) else {
        return KERN_INVALID_NAME;
    };
    if entry.urefs_send > 0 {
        entry.urefs_send -= 1;
    } else if entry.urefs_send_once > 0 {
        entry.urefs_send_once -= 1;
    } else if entry.urefs_dead_name > 0 {
        entry.urefs_dead_name -= 1;
    }
    let (removed, sock_path) = space.cleanup_if_empty(name);
    drop(space);
    if removed {
        reactor_unregister_port(name);
        if let Some(p) = sock_path {
            if let Ok(cp) = std::ffi::CString::new(p) {
                unsafe { unlink(cp.as_ptr()) };
            }
        }
    }
    KERN_SUCCESS
}

pub extern "C" fn darwin_mach_port_destroy(_task: u32, name: u32) -> c_int {
    if name == MACH_PORT_NULL || name == MACH_PORT_DEAD {
        return KERN_SUCCESS;
    }
    let g = mach_global();
    let mut space = g.space.lock().unwrap();
    if let Some(entry) = space.ports.get_mut(&name) {
        entry.urefs_receive = 0;
        entry.urefs_send = 0;
        entry.urefs_send_once = 0;
        entry.urefs_dead_name = 0;
        entry.remote_recv_fds = 0;
        entry.forwarding_queued = false;
        if let PortKind::PortSet(ref mut members) = entry.kind {
            members.clear();
        }
        let listener_sock = space.service_sockets.remove(&name);
        let (_, cleaned_sock) = space.cleanup_if_empty(name);
        let sock_path = listener_sock.or(cleaned_sock);
        g.cvar.notify_all();
        drop(space);
        reactor_unregister_port(name);
        if let Some(p) = sock_path {
            if let Ok(cp) = std::ffi::CString::new(p) {
                unsafe { unlink(cp.as_ptr()) };
            }
        }
        KERN_SUCCESS
    } else {
        KERN_INVALID_NAME
    }
}

pub extern "C" fn darwin_mach_port_mod_refs(
    _task: u32,
    name: u32,
    right: u32,
    delta: i32,
) -> c_int {
    if name == MACH_PORT_NULL || name == MACH_PORT_DEAD {
        return KERN_INVALID_NAME;
    }
    let g = mach_global();
    let mut space = g.space.lock().unwrap();
    let Some(entry) = space.ports.get_mut(&name) else {
        return KERN_INVALID_NAME;
    };

    let apply = |urefs: &mut u32| -> c_int {
        if delta < 0 {
            let sub = (-delta) as u32;
            if *urefs < sub {
                return KERN_INVALID_VALUE;
            }
            *urefs -= sub;
        } else {
            *urefs = urefs.saturating_add(delta as u32);
        }
        KERN_SUCCESS
    };

    let rc = match right {
        MACH_PORT_RIGHT_SEND => apply(&mut entry.urefs_send),
        MACH_PORT_RIGHT_RECEIVE => apply(&mut entry.urefs_receive),
        MACH_PORT_RIGHT_SEND_ONCE => apply(&mut entry.urefs_send_once),
        MACH_PORT_RIGHT_DEAD_NAME => apply(&mut entry.urefs_dead_name),
        MACH_PORT_RIGHT_PORT_SET => {
            if !matches!(entry.kind, PortKind::PortSet(_)) {
                return KERN_INVALID_RIGHT;
            }
            if delta < 0 {
                entry.kind = PortKind::Normal;
            }
            KERN_SUCCESS
        }
        _ => KERN_INVALID_VALUE,
    };
    let lost_recv = right == MACH_PORT_RIGHT_RECEIVE
        && space.ports.get(&name).is_some_and(|e| e.urefs_receive == 0);
    if rc == KERN_SUCCESS {
        let listener_sock = if lost_recv {
            if let Some(e) = space.ports.get_mut(&name) {
                e.remote_recv_fds = 0;
                e.forwarding_queued = false;
            }
            space.service_sockets.remove(&name)
        } else {
            None
        };
        let (removed, cleaned_sock) = space.cleanup_if_empty(name);
        let sock_path = listener_sock.or(cleaned_sock);
        g.cvar.notify_all();
        drop(space);
        if removed || lost_recv {
            reactor_unregister_port(name);
            if let Some(p) = sock_path {
                if let Ok(cp) = std::ffi::CString::new(p) {
                    unsafe { unlink(cp.as_ptr()) };
                }
            }
        }
    }
    rc
}

pub extern "C" fn darwin_mach_port_get_refs(
    _task: u32,
    name: u32,
    right: u32,
    refs_out: *mut u32,
) -> c_int {
    if refs_out.is_null() {
        return KERN_INVALID_ARGUMENT;
    }
    let g = mach_global();
    let space = g.space.lock().unwrap();
    let Some(entry) = space.ports.get(&name) else {
        return KERN_INVALID_NAME;
    };
    let val = match right {
        MACH_PORT_RIGHT_SEND => entry.urefs_send,
        MACH_PORT_RIGHT_RECEIVE => entry.urefs_receive,
        MACH_PORT_RIGHT_SEND_ONCE => entry.urefs_send_once,
        MACH_PORT_RIGHT_DEAD_NAME => entry.urefs_dead_name,
        MACH_PORT_RIGHT_PORT_SET => {
            if matches!(entry.kind, PortKind::PortSet(_)) {
                1
            } else {
                0
            }
        }
        _ => return KERN_INVALID_VALUE,
    };
    unsafe { *refs_out = val };
    KERN_SUCCESS
}

pub extern "C" fn darwin_mach_port_type(
    _task: u32,
    name: u32,
    ptype_out: *mut u32,
) -> c_int {
    if ptype_out.is_null() {
        return KERN_INVALID_ARGUMENT;
    }
    let g = mach_global();
    let space = g.space.lock().unwrap();
    let Some(entry) = space.ports.get(&name) else {
        return KERN_INVALID_NAME;
    };
    unsafe { *ptype_out = entry.type_mask() };
    KERN_SUCCESS
}

pub extern "C" fn darwin_mach_port_insert_right(
    _task: u32,
    name: u32,
    poly: u32,
    poly_poly: u32,
) -> c_int {
    if name == MACH_PORT_NULL || poly == MACH_PORT_NULL {
        return KERN_INVALID_NAME;
    }
    let g = mach_global();
    let mut space = g.space.lock().unwrap();
    let Some(src) = space.ports.get(&poly).cloned() else {
        return KERN_INVALID_NAME;
    };
    let entry = space
        .ports
        .entry(name)
        .or_insert_with(|| MachPortEntry::new(src.kind));
    match poly_poly {
        MACH_MSG_TYPE_MAKE_SEND | MACH_MSG_TYPE_COPY_SEND | MACH_MSG_TYPE_MOVE_SEND => {
            entry.urefs_send = entry.urefs_send.saturating_add(1);
        }
        MACH_MSG_TYPE_MAKE_SEND_ONCE | MACH_MSG_TYPE_MOVE_SEND_ONCE => {
            entry.urefs_send_once = entry.urefs_send_once.saturating_add(1);
        }
        MACH_MSG_TYPE_MOVE_RECEIVE | MACH_MSG_TYPE_COPY_RECEIVE => {
            entry.urefs_receive = 1;
        }
        _ => return KERN_INVALID_VALUE,
    }
    KERN_SUCCESS
}

pub extern "C" fn darwin_mach_port_extract_right(
    _task: u32,
    name: u32,
    msgt_name: u32,
    poly_out: *mut u32,
    poly_type_out: *mut u32,
) -> c_int {
    if poly_out.is_null() || poly_type_out.is_null() {
        return KERN_INVALID_ARGUMENT;
    }
    let g = mach_global();
    let mut space = g.space.lock().unwrap();
    let Some(entry) = space.ports.get_mut(&name) else {
        return KERN_INVALID_NAME;
    };
    let out_type = match msgt_name {
        MACH_MSG_TYPE_MAKE_SEND | MACH_MSG_TYPE_COPY_SEND => {
            if msgt_name == MACH_MSG_TYPE_MAKE_SEND && entry.urefs_receive == 0 {
                return KERN_INVALID_RIGHT;
            }
            if msgt_name == MACH_MSG_TYPE_COPY_SEND && entry.urefs_send == 0 {
                return KERN_INVALID_RIGHT;
            }
            entry.urefs_send = entry.urefs_send.saturating_add(1);
            MACH_MSG_TYPE_MOVE_SEND
        }
        MACH_MSG_TYPE_MOVE_SEND => {
            if entry.urefs_send == 0 {
                return KERN_INVALID_RIGHT;
            }
            MACH_MSG_TYPE_MOVE_SEND
        }
        MACH_MSG_TYPE_MAKE_SEND_ONCE => {
            if entry.urefs_receive == 0 {
                return KERN_INVALID_RIGHT;
            }
            entry.urefs_send_once = entry.urefs_send_once.saturating_add(1);
            MACH_MSG_TYPE_MOVE_SEND_ONCE
        }
        MACH_MSG_TYPE_MOVE_SEND_ONCE => {
            if entry.urefs_send_once == 0 {
                return KERN_INVALID_RIGHT;
            }
            MACH_MSG_TYPE_MOVE_SEND_ONCE
        }
        MACH_MSG_TYPE_MOVE_RECEIVE => {
            if entry.urefs_receive == 0 {
                return KERN_INVALID_RIGHT;
            }
            MACH_MSG_TYPE_MOVE_RECEIVE
        }
        _ => return KERN_INVALID_VALUE,
    };
    unsafe {
        *poly_out = name;
        *poly_type_out = out_type;
    }
    KERN_SUCCESS
}

pub extern "C" fn darwin_mach_port_insert_member(_task: u32, name: u32, pset: u32) -> c_int {
    let g = mach_global();
    let mut space = g.space.lock().unwrap();
    if !space.ports.contains_key(&name) {
        return KERN_INVALID_NAME;
    }
    let Some(set_entry) = space.ports.get_mut(&pset) else {
        return KERN_INVALID_NAME;
    };
    let PortKind::PortSet(ref mut members) = set_entry.kind else {
        return KERN_INVALID_RIGHT;
    };
    if members.contains(&name) {
        return KERN_ALREADY_IN_SET;
    }
    members.push(name);
    let set_wake_fds = set_entry.wake_fds.clone();
    let has_msgs = space
        .ports
        .get(&name)
        .is_some_and(|e| !e.queue.is_empty());
    if let Some(member) = space.ports.get_mut(&name) {
        if !member.member_of_sets.contains(&pset) {
            member.member_of_sets.push(pset);
        }
    }
    if has_msgs {
        let val: u64 = 1;
        for fd in set_wake_fds {
            unsafe {
                darwin_sys::linux::raw_syscall3(
                    darwin_sys::linux::NR_WRITE,
                    fd as u64,
                    (&raw const val) as u64,
                    8,
                );
            }
        }
    }
    KERN_SUCCESS
}

pub extern "C" fn darwin_mach_port_extract_member(_task: u32, name: u32, pset: u32) -> c_int {
    let g = mach_global();
    let mut space = g.space.lock().unwrap();
    let Some(set_entry) = space.ports.get_mut(&pset) else {
        return KERN_INVALID_NAME;
    };
    let PortKind::PortSet(ref mut members) = set_entry.kind else {
        return KERN_INVALID_RIGHT;
    };
    let before = members.len();
    members.retain(|&m| m != name);
    if members.len() == before {
        return KERN_NOT_IN_SET;
    }
    if let Some(member) = space.ports.get_mut(&name) {
        member.member_of_sets.retain(|&s| s != pset);
    }
    KERN_SUCCESS
}

pub extern "C" fn darwin_mach_port_move_member(_task: u32, member: u32, after: u32) -> c_int {
    let g = mach_global();
    let mut space = g.space.lock().unwrap();
    let old_sets = match space.ports.get_mut(&member) {
        Some(e) => core::mem::take(&mut e.member_of_sets),
        None => return KERN_INVALID_NAME,
    };
    for s in old_sets {
        if let Some(se) = space.ports.get_mut(&s) {
            if let PortKind::PortSet(ref mut members) = se.kind {
                members.retain(|&m| m != member);
            }
        }
    }
    if after == MACH_PORT_NULL {
        return KERN_SUCCESS;
    }
    let Some(set_entry) = space.ports.get_mut(&after) else {
        return KERN_INVALID_NAME;
    };
    let PortKind::PortSet(ref mut members) = set_entry.kind else {
        return KERN_INVALID_RIGHT;
    };
    if !members.contains(&member) {
        members.push(member);
    }
    if let Some(me) = space.ports.get_mut(&member) {
        me.member_of_sets.push(after);
    }
    KERN_SUCCESS
}

pub extern "C" fn darwin_mach_port_get_attributes(
    _task: u32,
    name: u32,
    flavor: c_int,
    info: *mut c_void,
    count: *mut u32,
) -> c_int {
    if info.is_null() || count.is_null() {
        return KERN_INVALID_ARGUMENT;
    }
    let g = mach_global();
    let space = g.space.lock().unwrap();
    let Some(entry) = space.ports.get(&name) else {
        return KERN_INVALID_NAME;
    };
    let avail = unsafe { *count };
    match flavor {
        MACH_PORT_LIMITS_INFO => {
            if avail < 1 {
                return KERN_INVALID_ARGUMENT;
            }
            unsafe {
                *(info as *mut u32) = entry.qlimit;
                *count = 1;
            }
            KERN_SUCCESS
        }
        MACH_PORT_RECEIVE_STATUS => {
            // mach_port_status_t: 10 x u32 = 40 bytes
            if avail < 10 {
                return KERN_INVALID_ARGUMENT;
            }
            let out = info as *mut u32;
            unsafe {
                core::ptr::write_bytes(out, 0, 10);
                *out.add(0) = entry.member_of_sets.first().copied().unwrap_or(0); // mps_pset
                *out.add(1) = entry.seqno; // mps_seqno
                *out.add(2) = entry.qlimit; // mps_qlimit
                *out.add(3) = entry.queue.len() as u32; // mps_msgcount
                *out.add(4) = if entry.urefs_send > 0 { 1 } else { 0 }; // mps_sorights / srights
                *out.add(5) = if entry.urefs_send > 0 { 1 } else { 0 }; // mps_srights
                *count = 10;
            }
            KERN_SUCCESS
        }
        MACH_PORT_DNREQUESTS_SIZE => {
            if avail < 1 {
                return KERN_INVALID_ARGUMENT;
            }
            unsafe {
                *(info as *mut u32) = if entry.dead_name_notify.is_some() { 1 } else { 0 };
                *count = 1;
            }
            KERN_SUCCESS
        }
        MACH_PORT_INFO_EXT => {
            if avail < 17 {
                return KERN_INVALID_ARGUMENT;
            }
            let out = info as *mut u32;
            unsafe {
                core::ptr::write_bytes(out, 0, 17);
                *out.add(2) = entry.qlimit;
                *out.add(3) = entry.queue.len() as u32;
                *count = 17;
            }
            KERN_SUCCESS
        }
        _ => KERN_INVALID_ARGUMENT,
    }
}

pub extern "C" fn darwin_mach_port_set_attributes(
    _task: u32,
    name: u32,
    flavor: c_int,
    info: *const c_void,
    count: u32,
) -> c_int {
    let g = mach_global();
    let mut space = g.space.lock().unwrap();
    let Some(entry) = space.ports.get_mut(&name) else {
        return KERN_INVALID_NAME;
    };
    match flavor {
        MACH_PORT_LIMITS_INFO => {
            if info.is_null() || count < 1 {
                return KERN_INVALID_ARGUMENT;
            }
            let qlimit = unsafe { *(info as *const u32) };
            entry.qlimit = qlimit.max(1);
            KERN_SUCCESS
        }
        MACH_PORT_DNREQUESTS_SIZE | MACH_PORT_TEMPOWNER => KERN_SUCCESS,
        _ => KERN_INVALID_ARGUMENT,
    }
}

pub extern "C" fn darwin_mach_port_get_context(
    _task: u32,
    name: u32,
    context_out: *mut u64,
) -> c_int {
    if context_out.is_null() {
        return KERN_INVALID_ARGUMENT;
    }
    let g = mach_global();
    let space = g.space.lock().unwrap();
    let Some(entry) = space.ports.get(&name) else {
        return KERN_INVALID_NAME;
    };
    unsafe { *context_out = entry.context };
    KERN_SUCCESS
}

pub extern "C" fn darwin_mach_port_set_context(_task: u32, name: u32, context: u64) -> c_int {
    let g = mach_global();
    let mut space = g.space.lock().unwrap();
    let Some(entry) = space.ports.get_mut(&name) else {
        return KERN_INVALID_NAME;
    };
    if entry.guarded {
        return KERN_INVALID_ARGUMENT;
    }
    entry.context = context;
    KERN_SUCCESS
}

pub extern "C" fn darwin_mach_port_guard(
    _task: u32,
    name: u32,
    guard: u64,
    _strict: c_int,
) -> c_int {
    let g = mach_global();
    let mut space = g.space.lock().unwrap();
    let Some(entry) = space.ports.get_mut(&name) else {
        return KERN_INVALID_NAME;
    };
    if entry.guarded {
        return KERN_INVALID_ARGUMENT;
    }
    entry.context = guard;
    entry.guarded = true;
    KERN_SUCCESS
}

pub extern "C" fn darwin_mach_port_unguard(_task: u32, name: u32, guard: u64) -> c_int {
    let g = mach_global();
    let mut space = g.space.lock().unwrap();
    let Some(entry) = space.ports.get_mut(&name) else {
        return KERN_INVALID_NAME;
    };
    if !entry.guarded || entry.context != guard {
        return KERN_INVALID_ARGUMENT;
    }
    entry.guarded = false;
    KERN_SUCCESS
}

pub extern "C" fn darwin_mach_port_request_notification(
    _task: u32,
    name: u32,
    msgid: c_int,
    _sync: u32,
    notify: u32,
    _notify_poly: u32,
    previous_out: *mut u32,
) -> c_int {
    let g = mach_global();
    let mut space = g.space.lock().unwrap();
    let Some(entry) = space.ports.get_mut(&name) else {
        return KERN_INVALID_NAME;
    };
    // MACH_NOTIFY_NO_SENDERS = 70, MACH_NOTIFY_DEAD_NAME = 72
    let prev = match msgid {
        70 => {
            let p = entry.no_senders_notify.unwrap_or(MACH_PORT_NULL);
            entry.no_senders_notify = if notify == MACH_PORT_NULL {
                None
            } else {
                Some(notify)
            };
            p
        }
        72 => {
            let p = entry.dead_name_notify.unwrap_or(MACH_PORT_NULL);
            entry.dead_name_notify = if notify == MACH_PORT_NULL {
                None
            } else {
                Some(notify)
            };
            p
        }
        _ => MACH_PORT_NULL,
    };
    if !previous_out.is_null() {
        unsafe { *previous_out = prev };
    }
    KERN_SUCCESS
}

pub extern "C" fn darwin_mach_port_peek(
    _task: u32,
    name: u32,
    trailer_type: u32,
    request_seqno: *mut u32,
    msg_size_out: *mut u32,
    msg_id_out: *mut i32,
    trailer_info: *mut u8,
    trailer_size_io: *mut u32,
) -> c_int {
    let g = mach_global();
    let space = g.space.lock().unwrap();
    let Some(entry) = space.ports.get(&name) else {
        return KERN_INVALID_NAME;
    };
    let req_seq = if request_seqno.is_null() {
        0
    } else {
        unsafe { *request_seqno }
    };
    let msg = entry.queue.iter().find(|m| m.seqno >= req_seq);
    let Some(m) = msg else {
        return KERN_FAILURE;
    };
    if !request_seqno.is_null() {
        unsafe { *request_seqno = m.seqno };
    }
    if !msg_size_out.is_null() {
        unsafe { *msg_size_out = m.bytes.len() as u32 };
    }
    if !msg_id_out.is_null() && m.bytes.len() >= core::mem::size_of::<MachMsgHeader>() {
        let hdr = unsafe { core::ptr::read_unaligned(m.bytes.as_ptr() as *const MachMsgHeader) };
        unsafe { *msg_id_out = hdr.msgh_id };
    }
    if !trailer_info.is_null() && !trailer_size_io.is_null() {
        let t_kind = (trailer_type >> 24) & 0xf;
        let t_bytes = build_trailer(t_kind, m, entry.context);
        let avail = unsafe { *trailer_size_io } as usize;
        let copy_len = t_bytes.len().min(avail);
        unsafe {
            core::ptr::copy_nonoverlapping(t_bytes.as_ptr(), trailer_info, copy_len);
            *trailer_size_io = t_bytes.len() as u32;
        }
    }
    KERN_SUCCESS
}

pub extern "C" fn darwin_mach_port_names(
    _task: u32,
    names_out: *mut *mut u32,
    names_cnt: *mut u32,
    types_out: *mut *mut u32,
    types_cnt: *mut u32,
) -> c_int {
    if names_out.is_null() || names_cnt.is_null() || types_out.is_null() || types_cnt.is_null() {
        return KERN_INVALID_ARGUMENT;
    }
    let g = mach_global();
    let space = g.space.lock().unwrap();
    let count = space.ports.len();
    let byte_len = (count * 4).max(4096);
    let n_ptr = alloc_vm_bytes(byte_len) as *mut u32;
    let t_ptr = alloc_vm_bytes(byte_len) as *mut u32;
    if n_ptr.is_null() || t_ptr.is_null() {
        return KERN_NO_SPACE;
    }
    for (i, (&name, entry)) in space.ports.iter().enumerate() {
        unsafe {
            *n_ptr.add(i) = name;
            *t_ptr.add(i) = entry.type_mask();
        }
    }
    unsafe {
        *names_out = n_ptr;
        *names_cnt = count as u32;
        *types_out = t_ptr;
        *types_cnt = count as u32;
    }
    KERN_SUCCESS
}

pub extern "C" fn darwin_mach_port_space_info(
    _task: u32,
    info_out: *mut u32,
    table_out: *mut *mut c_void,
    table_cnt: *mut u32,
    tree_out: *mut *mut c_void,
    tree_cnt: *mut u32,
) -> c_int {
    if !info_out.is_null() {
        let g = mach_global();
        let space = g.space.lock().unwrap();
        unsafe {
            *info_out.add(0) = 1024;
            *info_out.add(1) = space.ports.len() as u32;
        }
    }
    if !table_out.is_null() {
        unsafe { *table_out = core::ptr::null_mut() };
    }
    if !table_cnt.is_null() {
        unsafe { *table_cnt = 0 };
    }
    if !tree_out.is_null() {
        unsafe { *tree_out = core::ptr::null_mut() };
    }
    if !tree_cnt.is_null() {
        unsafe { *tree_cnt = 0 };
    }
    KERN_SUCCESS
}

// ============================================================================
// `mach_msg*`, MIG, Vouchers, Audit, Error Strings
// ============================================================================

fn build_trailer(trailer_type: u32, msg: &StoredMachMsg, context: u64) -> Vec<u8> {
    let mut buf = Vec::with_capacity(60);
    // mach_msg_trailer_type_t = 0 (FORMAT_0)
    buf.extend_from_slice(&0u32.to_ne_bytes());
    let size = match trailer_type {
        0 => 8u32,
        1 => 12u32,
        2 => 20u32,
        3 => 52u32,
        _ => 60u32,
    };
    buf.extend_from_slice(&size.to_ne_bytes());
    if trailer_type >= 1 {
        buf.extend_from_slice(&msg.seqno.to_ne_bytes());
    }
    if trailer_type >= 2 {
        // security_token_t: [uid, gid]
        buf.extend_from_slice(&msg.sender_euid.to_ne_bytes());
        buf.extend_from_slice(&msg.sender_egid.to_ne_bytes());
    }
    if trailer_type >= 3 {
        // audit_token_t: [auid, euid, egid, ruid, rgid, pid, asid, pidversion]
        let token = [
            msg.sender_uid,
            msg.sender_euid,
            msg.sender_egid,
            msg.sender_uid,
            msg.sender_gid,
            msg.sender_pid,
            0,
            1,
        ];
        for w in token {
            buf.extend_from_slice(&w.to_ne_bytes());
        }
    }
    if trailer_type >= 4 {
        buf.extend_from_slice(&context.to_ne_bytes());
    }
    buf
}

fn translate_sent_right_to_received(disp: u32) -> u32 {
    match disp {
        MACH_MSG_TYPE_MAKE_SEND | MACH_MSG_TYPE_COPY_SEND | MACH_MSG_TYPE_MOVE_SEND => {
            MACH_MSG_TYPE_MOVE_SEND
        }
        MACH_MSG_TYPE_MAKE_SEND_ONCE | MACH_MSG_TYPE_MOVE_SEND_ONCE => {
            MACH_MSG_TYPE_MOVE_SEND_ONCE
        }
        MACH_MSG_TYPE_COPY_RECEIVE | MACH_MSG_TYPE_MOVE_RECEIVE => MACH_MSG_TYPE_MOVE_RECEIVE,
        other => other,
    }
}

pub extern "C" fn darwin_mach_msg(
    msg: *mut c_void,
    option: u32,
    send_size: u32,
    rcv_size: u32,
    rcv_name: u32,
    timeout_ms: u32,
    _notify: u32,
) -> c_int {
    if msg.is_null() {
        return if (option & MACH_SEND_MSG) != 0 {
            MACH_SEND_INVALID_DATA
        } else {
            MACH_RCV_INVALID_DATA
        };
    }

    let g = mach_global();

    // ---- SEND PHASE ----
    if (option & MACH_SEND_MSG) != 0 {
        let hdr_size = core::mem::size_of::<MachMsgHeader>();
        if (send_size as usize) < hdr_size {
            return MACH_SEND_INVALID_HEADER;
        }
        let hdr = unsafe { core::ptr::read_unaligned(msg as *const MachMsgHeader) };
        let dest = hdr.msgh_remote_port;
        if dest == MACH_PORT_NULL || dest == MACH_PORT_DEAD {
            return MACH_SEND_INVALID_DEST;
        }
        let mut payload = vec![0u8; send_size as usize];
        unsafe {
            core::ptr::copy_nonoverlapping(msg as *const u8, payload.as_mut_ptr(), send_size as usize);
        }

        let pid = unsafe { raw_syscall0(NR_GETPID) } as u32;
        let uid = unsafe { raw_syscall0(NR_GETUID) } as u32;
        let euid = unsafe { raw_syscall0(NR_GETEUID) } as u32;
        let gid = unsafe { raw_syscall0(NR_GETGID) } as u32;
        let egid = unsafe { raw_syscall0(NR_GETEGID) } as u32;

        let remote_disp = hdr.msgh_bits & 0x1f;
        let local_disp = (hdr.msgh_bits >> 8) & 0x1f;
        let send_timeout_ms = if (option & MACH_SEND_TIMEOUT) != 0 {
            Some(timeout_ms)
        } else {
            None
        };
        let deadline = send_timeout_ms.map(|ms| Instant::now() + Duration::from_millis(ms as u64));

        let mut space = g.space.lock().unwrap();
        let is_remote = match space.ports.get(&dest) {
            None => return MACH_SEND_INVALID_DEST,
            Some(entry) => matches!(entry.kind, PortKind::RemoteSend { .. }),
        };

        if is_remote {
            let target_fd = {
                let Some(entry) = space.ports.get(&dest) else {
                    return MACH_SEND_INVALID_DEST;
                };
                let PortKind::RemoteSend { send_fd } = entry.kind else {
                    return MACH_SEND_INVALID_DEST;
                };
                let valid = match remote_disp {
                    MACH_MSG_TYPE_MOVE_SEND_ONCE => entry.urefs_send_once > 0,
                    MACH_MSG_TYPE_COPY_SEND | MACH_MSG_TYPE_MOVE_SEND => entry.urefs_send > 0,
                    _ => false,
                };
                if !valid {
                    return MACH_SEND_INVALID_DEST;
                }
                match dup_cloexec(send_fd) {
                    Ok(d) => d,
                    Err(_) => return MACH_SEND_INVALID_DEST,
                }
            };

            let prep = match prepare_wire_msg_from_raw(
                &mut space,
                payload,
                remote_disp,
                local_disp,
                hdr.msgh_local_port,
                pid,
                uid,
                euid,
                gid,
                egid,
                None,
                Some((dest, remote_disp)),
            ) {
                Ok(p) => p,
                Err(e) => {
                    close_fd(target_fd);
                    return e;
                }
            };

            if let Some(entry) = space.ports.get_mut(&dest) {
                if remote_disp == MACH_MSG_TYPE_MOVE_SEND_ONCE && entry.urefs_send_once > 0 {
                    entry.urefs_send_once -= 1;
                } else if remote_disp == MACH_MSG_TYPE_MOVE_SEND && entry.urefs_send > 0 {
                    entry.urefs_send -= 1;
                }
                let _ = space.cleanup_if_empty(dest);
            }
            drop(space);

            let res = dispatch_prepared_wire_msg(target_fd, prep, send_timeout_ms);
            close_fd(target_fd);
            if let Err(e) = res {
                return e;
            }
        } else {
            loop {
                let can_send = match space.ports.get(&dest) {
                    None => return MACH_SEND_INVALID_DEST,
                    Some(entry) => {
                        if entry.urefs_send == 0
                            && entry.urefs_send_once == 0
                            && entry.urefs_receive == 0
                        {
                            return MACH_SEND_INVALID_DEST;
                        }
                        entry.queue.len() < entry.qlimit.max(1) as usize
                    }
                };
                if can_send {
                    break;
                }
                if let Some(dl) = deadline {
                    let now = Instant::now();
                    if now >= dl {
                        return MACH_SEND_TIMED_OUT;
                    }
                    let (ng, res) = g.cvar.wait_timeout(space, dl - now).unwrap();
                    space = ng;
                    if res.timed_out() {
                        return MACH_SEND_TIMED_OUT;
                    }
                } else {
                    space = g.cvar.wait(space).unwrap();
                }
            }

            // Phase 1: Validate complex descriptors, read OOL data/port arrays, and check
            // cumulative port right availability BEFORE mutating `space.ports` or `payload`.
            let mut ools = Vec::new();
            let mut dealloc_ranges: Vec<(u64, u64)> = Vec::new();
            let mut port_desc_updates: Vec<(usize, u32, u32)> = Vec::new();
            let mut ool_port_desc_updates: Vec<(usize, u32)> = Vec::new();
            let mut ool_ports_to_apply: Vec<(u32, u32)> = Vec::new();

            if (hdr.msgh_bits & MACH_MSGH_BITS_COMPLEX) != 0 {
                let desc_offsets = match compute_descriptor_offsets(&payload) {
                    Ok(offs) => offs,
                    Err(e) => return e,
                };
                for (desc_index, &off) in desc_offsets.iter().enumerate() {
                    let desc_type = payload[off + 11];
                    match desc_type {
                        MACH_MSG_PORT_DESCRIPTOR => {
                            let pname =
                                u32::from_le_bytes(payload[off..off + 4].try_into().unwrap());
                            let disp = payload[off + 10] as u32;
                            port_desc_updates.push((off, pname, disp));
                        }
                        MACH_MSG_OOL_DESCRIPTOR | MACH_MSG_OOL_VOLATILE_DESCRIPTOR => {
                            let addr = unsafe {
                                core::ptr::read_unaligned(payload.as_ptr().add(off) as *const u64)
                            };
                            let deallocate = payload[off + 8];
                            let size = u32::from_le_bytes(
                                payload[off + 12..off + 16].try_into().unwrap(),
                            ) as usize;
                            if size == 0 {
                                ools.push(StoredOol::Empty { desc_index });
                            } else {
                                if addr == 0 {
                                    return MACH_SEND_INVALID_DATA;
                                }
                                let mut data = vec![0u8; size];
                                unsafe {
                                    core::ptr::copy_nonoverlapping(
                                        addr as *const u8,
                                        data.as_mut_ptr(),
                                        size,
                                    );
                                }
                                ools.push(StoredOol::Bytes { desc_index, data });
                                if deallocate != 0 {
                                    dealloc_ranges.push((addr, size as u64));
                                }
                            }
                        }
                        MACH_MSG_OOL_PORTS_DESCRIPTOR => {
                            let addr = unsafe {
                                core::ptr::read_unaligned(payload.as_ptr().add(off) as *const u64)
                            };
                            let deallocate = payload[off + 8];
                            let disp = payload[off + 10] as u32;
                            let count = u32::from_le_bytes(
                                payload[off + 12..off + 16].try_into().unwrap(),
                            ) as usize;
                            ool_port_desc_updates.push((off, disp));
                            if count == 0 {
                                ools.push(StoredOol::Empty { desc_index });
                            } else {
                                if addr == 0 {
                                    return MACH_SEND_INVALID_DATA;
                                }
                                let mut ports = Vec::with_capacity(count);
                                for i in 0..count {
                                    let p = unsafe {
                                        core::ptr::read_unaligned((addr as *const u32).add(i))
                                    };
                                    ool_ports_to_apply.push((p, disp));
                                    ports.push(p);
                                }
                                ools.push(StoredOol::Ports { desc_index, ports });
                                if deallocate != 0 {
                                    dealloc_ranges.push((addr, (count as u64) * 4));
                                }
                            }
                        }
                        _ => return MACH_SEND_INVALID_DATA,
                    }
                }
            }

            // Cumulative port-right availability validation before any mutations
            let mut sim: HashMap<u32, SimPortState> = HashMap::new();
            if let Err(e) = validate_port_transfer_step(&space, &mut sim, dest, remote_disp, true) {
                return e;
            }
            if hdr.msgh_local_port != MACH_PORT_NULL
                && hdr.msgh_local_port != MACH_PORT_DEAD
                && local_disp != 0
            {
                if let Err(e) = validate_port_transfer_step(
                    &space,
                    &mut sim,
                    hdr.msgh_local_port,
                    local_disp,
                    false,
                ) {
                    return e;
                }
            }
            for &(_, pname, disp) in &port_desc_updates {
                if let Err(e) = validate_port_transfer_step(&space, &mut sim, pname, disp, false) {
                    return e;
                }
            }
            for &(p, disp) in &ool_ports_to_apply {
                if let Err(e) = validate_port_transfer_step(&space, &mut sim, p, disp, false) {
                    return e;
                }
            }

            // Phase 2: Commit all payload & `space.ports` updates (now infallible).
            if hdr.msgh_local_port != MACH_PORT_NULL
                && hdr.msgh_local_port != MACH_PORT_DEAD
                && local_disp != 0
            {
                if let Some(rp) = space.ports.get_mut(&hdr.msgh_local_port) {
                    match local_disp {
                        MACH_MSG_TYPE_MAKE_SEND | MACH_MSG_TYPE_COPY_SEND => {
                            rp.urefs_send = rp.urefs_send.saturating_add(1);
                        }
                        MACH_MSG_TYPE_MAKE_SEND_ONCE => {
                            rp.urefs_send_once = rp.urefs_send_once.saturating_add(1);
                        }
                        _ => {}
                    }
                }
            }

            for (off, pname, disp) in port_desc_updates {
                payload[off + 10] = translate_sent_right_to_received(disp) as u8;
                if pname != MACH_PORT_NULL && pname != MACH_PORT_DEAD {
                    if let Some(pe) = space.ports.get_mut(&pname) {
                        match disp {
                            MACH_MSG_TYPE_MAKE_SEND | MACH_MSG_TYPE_COPY_SEND => {
                                pe.urefs_send = pe.urefs_send.saturating_add(1);
                            }
                            MACH_MSG_TYPE_MAKE_SEND_ONCE => {
                                pe.urefs_send_once = pe.urefs_send_once.saturating_add(1);
                            }
                            _ => {}
                        }
                    }
                }
            }
            for (off, disp) in ool_port_desc_updates {
                payload[off + 10] = translate_sent_right_to_received(disp) as u8;
            }
            for (p, disp) in ool_ports_to_apply {
                if p != MACH_PORT_NULL && p != MACH_PORT_DEAD {
                    if let Some(pe) = space.ports.get_mut(&p) {
                        match disp {
                            MACH_MSG_TYPE_MAKE_SEND | MACH_MSG_TYPE_COPY_SEND => {
                                pe.urefs_send = pe.urefs_send.saturating_add(1);
                            }
                            MACH_MSG_TYPE_MAKE_SEND_ONCE => {
                                pe.urefs_send_once = pe.urefs_send_once.saturating_add(1);
                            }
                            _ => {}
                        }
                    }
                }
            }

            if let Some(entry) = space.ports.get_mut(&dest) {
                if remote_disp == MACH_MSG_TYPE_MOVE_SEND_ONCE && entry.urefs_send_once > 0 {
                    entry.urefs_send_once -= 1;
                } else if remote_disp == MACH_MSG_TYPE_MOVE_SEND && entry.urefs_send > 0 {
                    entry.urefs_send -= 1;
                }
                let seqno = entry.seqno;
                entry.seqno = entry.seqno.wrapping_add(1);
                entry.queue.push_back(StoredMachMsg {
                    bytes: payload,
                    ools,
                    seqno,
                    sender_remote_disp: remote_disp,
                    sender_local_disp: local_disp,
                    sender_reply_port: hdr.msgh_local_port,
                    dest_port: dest,
                    sender_pid: pid,
                    sender_uid: uid,
                    sender_euid: euid,
                    sender_gid: gid,
                    sender_egid: egid,
                });
                space.wake_port_waiters(dest);
                g.cvar.notify_all();
            } else {
                return MACH_SEND_INVALID_DEST;
            }
            drop(space);
            for (addr, size) in dealloc_ranges {
                darwin_mach_vm_deallocate(MACH_TASK_SELF_PORT, addr, size);
            }
        }
    }

    // ---- RECEIVE PHASE ----
    if (option & MACH_RCV_MSG) != 0 {
        if rcv_name == MACH_PORT_NULL || rcv_name == MACH_PORT_DEAD {
            return MACH_RCV_INVALID_NAME;
        }
        let trailer_kind = (option & MACH_RCV_TRAILER_MASK) >> 24;
        let deadline = if (option & MACH_RCV_TIMEOUT) != 0 {
            Some(Instant::now() + Duration::from_millis(timeout_ms as u64))
        } else {
            None
        };

        let mut space = g.space.lock().unwrap();
        let ready_port = loop {
            match space.ports.get(&rcv_name) {
                None => return MACH_RCV_INVALID_NAME,
                Some(entry) => {
                    if entry.urefs_receive == 0 && !matches!(entry.kind, PortKind::PortSet(_)) {
                        return MACH_RCV_INVALID_NAME;
                    }
                }
            }
            if let Some(p) = space.find_ready_port(rcv_name) {
                break p;
            }
            if let Some(dl) = deadline {
                let now = Instant::now();
                if now >= dl {
                    return MACH_RCV_TIMED_OUT;
                }
                let (ng, res) = g.cvar.wait_timeout(space, dl - now).unwrap();
                space = ng;
                let still_alive = space.ports.get(&rcv_name).is_some_and(|e| {
                    e.urefs_receive > 0 || matches!(e.kind, PortKind::PortSet(_))
                });
                if !still_alive {
                    return MACH_RCV_PORT_DIED;
                }
                if space.find_ready_port(rcv_name).is_none() && res.timed_out() {
                    return MACH_RCV_TIMED_OUT;
                }
            } else {
                space = g.cvar.wait(space).unwrap();
                let still_alive = space.ports.get(&rcv_name).is_some_and(|e| {
                    e.urefs_receive > 0 || matches!(e.kind, PortKind::PortSet(_))
                });
                if !still_alive {
                    return MACH_RCV_PORT_DIED;
                }
            }
        };

        let context = space
            .ports
            .get(&ready_port)
            .map(|e| e.context)
            .unwrap_or(0);
        let front = space
            .ports
            .get(&ready_port)
            .and_then(|e| e.queue.front())
            .cloned()
            .unwrap();
        let trailer = build_trailer(trailer_kind, &front, context);
        let total_needed = front.bytes.len() + trailer.len();

        if (rcv_size as usize) < total_needed {
            if (option & MACH_RCV_LARGE) != 0 {
                // Leave message in queue, write header with needed size
                let hdr_len = core::mem::size_of::<MachMsgHeader>();
                if (rcv_size as usize) >= hdr_len {
                    let mut hdr = unsafe {
                        core::ptr::read_unaligned(front.bytes.as_ptr() as *const MachMsgHeader)
                    };
                    hdr.msgh_size = front.bytes.len() as u32;
                    hdr.msgh_local_port = front.dest_port;
                    if (option & MACH_RCV_LARGE_IDENTITY) != 0 {
                        hdr.msgh_remote_port = front.sender_reply_port;
                    }
                    unsafe {
                        core::ptr::write_unaligned(msg as *mut MachMsgHeader, hdr);
                    }
                }
                return MACH_RCV_TOO_LARGE;
            } else {
                // Pop and discard when MACH_RCV_LARGE is not set
                if let Some(e) = space.ports.get_mut(&ready_port) {
                    e.queue.pop_front();
                }
                g.cvar.notify_all();
                return MACH_RCV_TOO_LARGE;
            }
        }

        let stored = space
            .ports
            .get_mut(&ready_port)
            .and_then(|e| e.queue.pop_front())
            .unwrap();
        g.cvar.notify_all();
        drop(space);

        let dst = msg as *mut u8;
        unsafe {
            core::ptr::copy_nonoverlapping(stored.bytes.as_ptr(), dst, stored.bytes.len());
            core::ptr::copy_nonoverlapping(
                trailer.as_ptr(),
                dst.add(stored.bytes.len()),
                trailer.len(),
            );
            let mut hdr = core::ptr::read_unaligned(dst as *const MachMsgHeader);
            let new_remote_bits = translate_sent_right_to_received(stored.sender_local_disp);
            let new_local_bits = translate_sent_right_to_received(stored.sender_remote_disp);
            let complex_bit = hdr.msgh_bits & MACH_MSGH_BITS_COMPLEX;
            hdr.msgh_bits = complex_bit | (new_local_bits << 8) | new_remote_bits;
            hdr.msgh_size = stored.bytes.len() as u32;
            hdr.msgh_remote_port = stored.sender_reply_port;
            hdr.msgh_local_port = stored.dest_port;
            core::ptr::write_unaligned(dst as *mut MachMsgHeader, hdr);

            let desc_offsets = if (hdr.msgh_bits & MACH_MSGH_BITS_COMPLEX) != 0 {
                compute_descriptor_offsets(&stored.bytes).unwrap_or_default()
            } else {
                Vec::new()
            };

            for ool in stored.ools {
                match ool {
                    StoredOol::Empty { desc_index } => {
                        let Some(&off) = desc_offsets.get(desc_index) else {
                            continue;
                        };
                        if off + 16 <= stored.bytes.len() {
                            core::ptr::write_unaligned(dst.add(off) as *mut u64, 0u64);
                            *dst.add(off + 8) = 0;
                        }
                    }
                    StoredOol::Bytes { desc_index, data } => {
                        let Some(&off) = desc_offsets.get(desc_index) else {
                            continue;
                        };
                        if off + 16 <= stored.bytes.len() {
                            if data.is_empty() {
                                core::ptr::write_unaligned(dst.add(off) as *mut u64, 0u64);
                                *dst.add(off + 8) = 0;
                            } else {
                                let ptr = alloc_vm_bytes(data.len());
                                if !ptr.is_null() {
                                    core::ptr::copy_nonoverlapping(data.as_ptr(), ptr, data.len());
                                    core::ptr::write_unaligned(
                                        dst.add(off) as *mut u64,
                                        ptr as u64,
                                    );
                                    *dst.add(off + 8) = 1;
                                } else {
                                    core::ptr::write_unaligned(dst.add(off) as *mut u64, 0u64);
                                    *dst.add(off + 8) = 0;
                                }
                            }
                        }
                    }
                    StoredOol::Ports { desc_index, ports } => {
                        let Some(&off) = desc_offsets.get(desc_index) else {
                            continue;
                        };
                        if off + 16 <= stored.bytes.len() {
                            if ports.is_empty() {
                                core::ptr::write_unaligned(dst.add(off) as *mut u64, 0u64);
                                *dst.add(off + 8) = 0;
                            } else {
                                let ptr = alloc_vm_bytes(ports.len() * 4) as *mut u32;
                                if !ptr.is_null() {
                                    for (i, p) in ports.into_iter().enumerate() {
                                        core::ptr::write_unaligned(ptr.add(i), p);
                                    }
                                    core::ptr::write_unaligned(
                                        dst.add(off) as *mut u64,
                                        ptr as u64,
                                    );
                                    *dst.add(off + 8) = 1;
                                } else {
                                    core::ptr::write_unaligned(dst.add(off) as *mut u64, 0u64);
                                    *dst.add(off + 8) = 0;
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    MACH_MSG_SUCCESS
}

pub extern "C" fn darwin_mach_msg_overwrite(
    msg: *mut c_void,
    option: u32,
    send_size: u32,
    rcv_size: u32,
    rcv_name: u32,
    timeout: u32,
    notify: u32,
    _rcv_msg: *mut c_void,
    _rcv_limit: u32,
) -> c_int {
    darwin_mach_msg(msg, option, send_size, rcv_size, rcv_name, timeout, notify)
}

pub extern "C" fn darwin_mach_msg_send(msg: *mut MachMsgHeader) -> c_int {
    if msg.is_null() {
        return MACH_SEND_INVALID_DATA;
    }
    let size = unsafe { (*msg).msgh_size };
    darwin_mach_msg(
        msg as *mut c_void,
        MACH_SEND_MSG,
        size,
        0,
        MACH_PORT_NULL,
        0,
        MACH_PORT_NULL,
    )
}

pub extern "C" fn darwin_mach_msg_receive(msg: *mut MachMsgHeader) -> c_int {
    if msg.is_null() {
        return MACH_RCV_INVALID_DATA;
    }
    let (size, port) = unsafe { ((*msg).msgh_size, (*msg).msgh_local_port) };
    darwin_mach_msg(
        msg as *mut c_void,
        MACH_RCV_MSG,
        0,
        size,
        port,
        0,
        MACH_PORT_NULL,
    )
}

fn destroy_port_by_disp(port: u32, disp: u32) {
    if port == MACH_PORT_NULL || port == MACH_PORT_DEAD {
        return;
    }
    match disp {
        MACH_MSG_TYPE_MOVE_SEND => {
            darwin_mach_port_deallocate(MACH_TASK_SELF_PORT, port);
        }
        MACH_MSG_TYPE_MOVE_SEND_ONCE => {
            darwin_mach_port_mod_refs(MACH_TASK_SELF_PORT, port, MACH_PORT_RIGHT_SEND_ONCE, -1);
        }
        MACH_MSG_TYPE_MOVE_RECEIVE => {
            darwin_mach_port_mod_refs(MACH_TASK_SELF_PORT, port, MACH_PORT_RIGHT_RECEIVE, -1);
        }
        _ => {}
    }
}

pub extern "C" fn darwin_mach_msg_destroy(msg: *mut MachMsgHeader) {
    if msg.is_null() {
        return;
    }
    let hdr = unsafe { core::ptr::read_unaligned(msg) };
    let remote_disp = hdr.msgh_bits & 0x1f;
    let local_disp = (hdr.msgh_bits >> 8) & 0x1f;
    let voucher_disp = (hdr.msgh_bits >> 16) & 0x1f;
    destroy_port_by_disp(hdr.msgh_remote_port, remote_disp);
    destroy_port_by_disp(hdr.msgh_local_port, local_disp);
    if hdr.msgh_voucher_port != MACH_PORT_NULL {
        destroy_port_by_disp(hdr.msgh_voucher_port, voucher_disp);
    }

    if (hdr.msgh_bits & MACH_MSGH_BITS_COMPLEX) != 0 {
        let msg_len = hdr.msgh_size as usize;
        if msg_len >= 28 {
            let bytes = unsafe { core::slice::from_raw_parts(msg as *const u8, msg_len) };
            if let Ok(offsets) = compute_descriptor_offsets(bytes) {
                for off in offsets {
                    match bytes[off + 11] {
                        MACH_MSG_PORT_DESCRIPTOR => {
                            let pname = u32::from_le_bytes(bytes[off..off + 4].try_into().unwrap());
                            let disp = bytes[off + 10] as u32;
                            destroy_port_by_disp(pname, disp);
                        }
                        MACH_MSG_OOL_DESCRIPTOR | MACH_MSG_OOL_VOLATILE_DESCRIPTOR => {
                            let addr = unsafe {
                                core::ptr::read_unaligned(bytes.as_ptr().add(off) as *const u64)
                            };
                            let deallocate = bytes[off + 8];
                            let size =
                                u32::from_le_bytes(bytes[off + 12..off + 16].try_into().unwrap())
                                    as u64;
                            if deallocate != 0 && addr != 0 && size > 0 {
                                darwin_mach_vm_deallocate(MACH_TASK_SELF_PORT, addr, size);
                            }
                        }
                        MACH_MSG_OOL_PORTS_DESCRIPTOR => {
                            let addr = unsafe {
                                core::ptr::read_unaligned(bytes.as_ptr().add(off) as *const u64)
                            };
                            let deallocate = bytes[off + 8];
                            let disp = bytes[off + 10] as u32;
                            let count =
                                u32::from_le_bytes(bytes[off + 12..off + 16].try_into().unwrap())
                                    as usize;
                            if addr != 0 && count > 0 {
                                for i in 0..count {
                                    let p = unsafe {
                                        core::ptr::read_unaligned((addr as *const u32).add(i))
                                    };
                                    destroy_port_by_disp(p, disp);
                                }
                                if deallocate != 0 {
                                    darwin_mach_vm_deallocate(
                                        MACH_TASK_SELF_PORT,
                                        addr,
                                        (count as u64) * 4,
                                    );
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }
}

pub extern "C" fn darwin_voucher_mach_msg_set(_msg: *mut c_void) -> c_int {
    0
}

pub extern "C" fn darwin_mach_reply_port() -> u32 {
    let mut name = MACH_PORT_NULL;
    darwin_mach_port_allocate(MACH_TASK_SELF_PORT, MACH_PORT_RIGHT_RECEIVE, &raw mut name);
    name
}

pub extern "C" fn darwin_mig_get_reply_port() -> u32 {
    THREAD_MIG_REPLY_PORT.with(|cell| {
        let p = cell.get();
        if p != MACH_PORT_NULL {
            p
        } else {
            let np = darwin_mach_reply_port();
            cell.set(np);
            np
        }
    })
}

pub extern "C" fn darwin_mig_dealloc_reply_port(reply_port: u32) {
    THREAD_MIG_REPLY_PORT.with(|cell| {
        if cell.get() == reply_port {
            cell.set(MACH_PORT_NULL);
        }
    });
    if reply_port != MACH_PORT_NULL {
        darwin_mach_port_destroy(MACH_TASK_SELF_PORT, reply_port);
    }
}

pub extern "C" fn darwin_mig_put_reply_port(reply_port: u32) {
    THREAD_MIG_REPLY_PORT.with(|cell| {
        if cell.get() == MACH_PORT_NULL {
            cell.set(reply_port);
        }
    });
}

pub extern "C" fn darwin_mach_error_string(err: c_int) -> *const c_char {
    match err {
        KERN_SUCCESS => c"success".as_ptr(),
        KERN_INVALID_ADDRESS => c"(os/kern) invalid address".as_ptr(),
        KERN_PROTECTION_FAILURE => c"(os/kern) protection failure".as_ptr(),
        KERN_NO_SPACE => c"(os/kern) no space available".as_ptr(),
        KERN_INVALID_ARGUMENT => c"(os/kern) invalid argument".as_ptr(),
        KERN_FAILURE => c"(os/kern) failure".as_ptr(),
        KERN_INVALID_NAME => c"(os/kern) invalid name".as_ptr(),
        KERN_INVALID_RIGHT => c"(os/kern) invalid right".as_ptr(),
        KERN_INVALID_VALUE => c"(os/kern) invalid value".as_ptr(),
        KERN_RIGHT_EXISTS => c"(os/kern) right exists".as_ptr(),
        MACH_SEND_TIMED_OUT => c"(ipc/send) timed out".as_ptr(),
        MACH_SEND_INVALID_DEST => c"(ipc/send) invalid destination port".as_ptr(),
        MACH_RCV_TIMED_OUT => c"(ipc/rcv) timed out".as_ptr(),
        MACH_RCV_TOO_LARGE => c"(ipc/rcv) msg too large".as_ptr(),
        MACH_RCV_INVALID_NAME => c"(ipc/rcv) invalid name".as_ptr(),
        _ => c"(os/kern) unknown error".as_ptr(),
    }
}

pub extern "C" fn darwin_mach_error(_str_prefix: *const c_char, _err: c_int) {}

pub extern "C" fn darwin_audit_token_to_pid(atoken: AuditToken) -> c_int {
    atoken.val[5] as c_int
}

// ============================================================================
// Mach VM API (`vm_*`, `mach_vm_*`, `mach_make_memory_entry_64`)
// ============================================================================

fn alloc_vm_bytes(size: usize) -> *mut u8 {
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

static VM_OP_LOCK: Mutex<()> = Mutex::new(());
static VM_MAX_PROTS: Mutex<Vec<(u64, u64, u32)>> = Mutex::new(Vec::new());

#[derive(Clone)]
struct VmMemfdRegion {
    start: u64,
    end: u64,
    fd: c_int,
    mem_offset: u64,
    max_prot: u32,
}

static VM_MEMFD_BACKINGS: Mutex<Vec<VmMemfdRegion>> = Mutex::new(Vec::new());

fn clear_vm_memfd_backings_locked(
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

fn clear_vm_memfd_backings_collect(start: u64, size: u64) -> Vec<c_int> {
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

fn record_vm_memfd_backing_collect(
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

fn clamp_vm_memfd_max_prot(start: u64, size: u64, req_prot: u32) {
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

fn lookup_and_dup_memfd_backing(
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

fn clear_vm_max_prot_locked(ranges: &mut Vec<(u64, u64, u32)>, start: u64, end: u64) {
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

fn record_vm_max_prot(start: u64, size: u64, max_prot: u32) {
    if size == 0 {
        return;
    }
    let page_start = start & !4095;
    let page_end = start.saturating_add(size).saturating_add(4095) & !4095;
    let mut ranges = VM_MAX_PROTS.lock().unwrap();
    clear_vm_max_prot_locked(&mut ranges, page_start, page_end);
    ranges.push((page_start, page_end, max_prot & 0x7));
}

fn clear_vm_max_prot(start: u64, size: u64) {
    if size == 0 {
        return;
    }
    let page_start = start & !4095;
    let page_end = start.saturating_add(size).saturating_add(4095) & !4095;
    let mut ranges = VM_MAX_PROTS.lock().unwrap();
    clear_vm_max_prot_locked(&mut ranges, page_start, page_end);
}

fn lookup_vm_max_prot(addr: u64) -> Option<u32> {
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

fn find_maps_region(addr: u64) -> Option<(u64, u64, u32, bool, u64, String)> {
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

fn read_proc_statm_bytes() -> (u64, u64) {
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

fn read_linux_mem_kb() -> (u64, u64, u64) {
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

fn bind_bootstrap_listener(sock_path: &str) -> Result<c_int, c_int> {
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

// ============================================================================
// Symbol Registration
// ============================================================================

pub fn register_symbols(s: &mut HashMap<&'static str, usize>) {
    macro_rules! reg {
        ($name:expr, $ptr:expr) => {
            s.insert($name, $ptr as *const () as usize);
        };
    }

    // Globals
    reg!("_mach_task_self_", &raw mut DARWIN_MACH_TASK_SELF);
    reg!("_bootstrap_port", &raw mut BOOTSTRAP_PORT);
    reg!("_NDR_record", &raw const NDR_RECORD);
    reg!("_vm_page_size", &raw const VM_PAGE_SIZE);
    reg!("_vm_page_mask", &raw const VM_PAGE_MASK);
    reg!("_vm_page_shift", &raw const VM_PAGE_SHIFT);
    reg!("_vm_kernel_page_size", &raw const VM_PAGE_SIZE);
    reg!("_vm_kernel_page_mask", &raw const VM_PAGE_MASK);
    reg!("_vm_kernel_page_shift", &raw const VM_PAGE_SHIFT);

    // mach_port_*
    reg!("_mach_port_allocate", darwin_mach_port_allocate);
    reg!("_mach_port_construct", darwin_mach_port_construct);
    reg!("_mach_port_destruct", darwin_mach_port_destruct);
    reg!("_mach_port_deallocate", darwin_mach_port_deallocate);
    reg!("_mach_port_destroy", darwin_mach_port_destroy);
    reg!("_mach_port_mod_refs", darwin_mach_port_mod_refs);
    reg!("_mach_port_get_refs", darwin_mach_port_get_refs);
    reg!("_mach_port_type", darwin_mach_port_type);
    reg!("_mach_port_insert_right", darwin_mach_port_insert_right);
    reg!("_mach_port_extract_right", darwin_mach_port_extract_right);
    reg!("_mach_port_insert_member", darwin_mach_port_insert_member);
    reg!("_mach_port_extract_member", darwin_mach_port_extract_member);
    reg!("_mach_port_move_member", darwin_mach_port_move_member);
    reg!("_mach_port_get_attributes", darwin_mach_port_get_attributes);
    reg!("_mach_port_set_attributes", darwin_mach_port_set_attributes);
    reg!("_mach_port_get_context", darwin_mach_port_get_context);
    reg!("_mach_port_set_context", darwin_mach_port_set_context);
    reg!("_mach_port_guard", darwin_mach_port_guard);
    reg!("_mach_port_unguard", darwin_mach_port_unguard);
    reg!(
        "_mach_port_request_notification",
        darwin_mach_port_request_notification
    );
    reg!("_mach_port_peek", darwin_mach_port_peek);
    reg!("_mach_port_names", darwin_mach_port_names);
    reg!("_mach_port_space_info", darwin_mach_port_space_info);

    // mach_msg* & MIG & voucher & audit & error
    reg!("_mach_msg", darwin_mach_msg);
    reg!("_mach_msg_overwrite", darwin_mach_msg_overwrite);
    reg!("_mach_msg_send", darwin_mach_msg_send);
    reg!("_mach_msg_receive", darwin_mach_msg_receive);
    reg!("_mach_msg_destroy", darwin_mach_msg_destroy);
    reg!("_voucher_mach_msg_set", darwin_voucher_mach_msg_set);
    reg!("_mach_reply_port", darwin_mach_reply_port);
    reg!("_mig_get_reply_port", darwin_mig_get_reply_port);
    reg!("_mig_dealloc_reply_port", darwin_mig_dealloc_reply_port);
    reg!("_mig_put_reply_port", darwin_mig_put_reply_port);
    reg!("_mach_error_string", darwin_mach_error_string);
    reg!("_mach_error", darwin_mach_error);
    reg!("_audit_token_to_pid", darwin_audit_token_to_pid);

    // VM
    reg!("_mach_vm_allocate", darwin_mach_vm_allocate);
    reg!("_vm_allocate", darwin_mach_vm_allocate);
    reg!("_mach_vm_deallocate", darwin_mach_vm_deallocate);
    reg!("_vm_deallocate", darwin_mach_vm_deallocate);
    reg!("_mach_vm_protect", darwin_mach_vm_protect);
    reg!("_vm_protect", darwin_mach_vm_protect);
    reg!(
        "_mach_make_memory_entry_64",
        darwin_mach_make_memory_entry_64
    );
    reg!("_mach_vm_map", darwin_mach_vm_map);
    reg!("_vm_map", darwin_mach_vm_map);
    reg!("_mach_vm_remap", darwin_mach_vm_remap);
    reg!("_vm_remap", darwin_mach_vm_remap);
    reg!("_mach_vm_read", darwin_mach_vm_read);
    reg!("_vm_read", darwin_mach_vm_read);
    reg!("_mach_vm_read_overwrite", darwin_mach_vm_read_overwrite);
    reg!("_mach_vm_region", darwin_mach_vm_region);
    reg!("_vm_region_64", darwin_vm_region_64);

    // Task
    reg!("_task_self_trap", darwin_task_self_trap);
    reg!("_pid_for_task", darwin_pid_for_task);
    reg!("_task_for_pid", darwin_task_for_pid);
    reg!("_task_info", darwin_task_info);
    reg!("_task_policy_get", darwin_task_policy_get);
    reg!("_task_policy_set", darwin_task_policy_set);
    reg!("_task_suspend", darwin_task_noop_ok);
    reg!("_task_resume", darwin_task_noop_ok);
    reg!(
        "_task_get_exception_ports",
        darwin_task_get_exception_ports
    );
    reg!("_task_set_exception_ports", darwin_task_noop_ok);
    reg!(
        "_task_swap_exception_ports",
        darwin_task_get_exception_ports
    );
    reg!("_task_threads", darwin_task_threads);

    // Thread
    reg!("_mach_thread_self", darwin_mach_thread_self);
    reg!("_pthread_mach_thread_np", darwin_pthread_mach_thread_np);
    reg!(
        "_pthread_from_mach_thread_np",
        darwin_pthread_from_mach_thread_np
    );
    reg!("_thread_info", darwin_thread_info);
    reg!("_thread_policy_set", darwin_task_noop_ok);
    reg!("_thread_policy_get", darwin_task_policy_get);
    reg!("_thread_suspend", darwin_task_noop_ok);
    reg!("_thread_resume", darwin_task_noop_ok);
    reg!("_thread_switch", darwin_thread_switch);
    reg!("_thread_get_state", darwin_thread_fail);
    reg!("_thread_set_state", darwin_thread_fail);
    reg!(
        "_thread_get_exception_ports",
        darwin_task_get_exception_ports
    );
    reg!("_thread_set_exception_ports", darwin_task_noop_ok);
    reg!(
        "_thread_swap_exception_ports",
        darwin_task_get_exception_ports
    );

    // Host & Clock
    reg!("_mach_host_self", darwin_mach_host_self);
    reg!("_mach_absolute_time", darwin_mach_absolute_time);
    reg!("_mach_timebase_info", darwin_mach_timebase_info);
    reg!("_host_info", darwin_host_info);
    reg!("_host_statistics", darwin_host_statistics64);
    reg!("_host_statistics64", darwin_host_statistics64);
    reg!("_host_processor_info", darwin_host_processor_info);
    reg!("_host_get_clock_service", darwin_host_get_clock_service);
    reg!("_clock_get_time", darwin_clock_get_time);
    reg!("_host_page_size", darwin_host_page_size);
    reg!(
        "_host_get_exception_ports",
        darwin_task_get_exception_ports
    );
    reg!("_host_set_exception_ports", darwin_task_noop_ok);
    reg!(
        "_host_swap_exception_ports",
        darwin_task_get_exception_ports
    );

    // Bootstrap
    reg!("_bootstrap_check_in", darwin_bootstrap_check_in);
    reg!("_bootstrap_look_up", darwin_bootstrap_look_up);
    reg!("_bootstrap_register", darwin_bootstrap_register);
    reg!("_bootstrap_register2", darwin_bootstrap_register2);
    reg!("_bootstrap_strerror", darwin_bootstrap_strerror);

    // Fileport
    reg!("_fileport_makeport", darwin_fileport_makeport);
    reg!("_fileport_makefd", darwin_fileport_makefd);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mach_port_lifecycle_and_attributes() {
        let mut p1 = 0u32;
        let opts = MachPortOptions {
            flags: MPO_QLIMIT | MPO_CONTEXT_AS_GUARD | MPO_INSERT_SEND_RIGHT,
            mpl_qlimit: 12,
            reserved: [0; 2],
        };
        assert_eq!(
            darwin_mach_port_construct(MACH_TASK_SELF_PORT, &raw const opts, 0xcafe_babe, &raw mut p1),
            KERN_SUCCESS
        );
        assert_ne!(p1, MACH_PORT_NULL);

        let mut ptype = 0u32;
        assert_eq!(
            darwin_mach_port_type(MACH_TASK_SELF_PORT, p1, &raw mut ptype),
            KERN_SUCCESS
        );
        assert_ne!(ptype & MACH_PORT_TYPE_RECEIVE, 0);
        assert_ne!(ptype & MACH_PORT_TYPE_SEND, 0);

        let mut qlimit = 0u32;
        let mut cnt = 1u32;
        assert_eq!(
            darwin_mach_port_get_attributes(
                MACH_TASK_SELF_PORT,
                p1,
                MACH_PORT_LIMITS_INFO,
                (&raw mut qlimit) as *mut c_void,
                &raw mut cnt
            ),
            KERN_SUCCESS
        );
        assert_eq!(qlimit, 12);

        let new_limit = 20u32;
        assert_eq!(
            darwin_mach_port_set_attributes(
                MACH_TASK_SELF_PORT,
                p1,
                MACH_PORT_LIMITS_INFO,
                (&raw const new_limit) as *const c_void,
                1
            ),
            KERN_SUCCESS
        );
        assert_eq!(
            darwin_mach_port_get_attributes(
                MACH_TASK_SELF_PORT,
                p1,
                MACH_PORT_LIMITS_INFO,
                (&raw mut qlimit) as *mut c_void,
                &raw mut cnt
            ),
            KERN_SUCCESS
        );
        assert_eq!(qlimit, 20);

        let mut poly = 0u32;
        let mut poly_type = 0u32;
        assert_eq!(
            darwin_mach_port_extract_right(
                MACH_TASK_SELF_PORT,
                p1,
                MACH_MSG_TYPE_COPY_SEND,
                &raw mut poly,
                &raw mut poly_type
            ),
            KERN_SUCCESS
        );
        assert_eq!(poly, p1);
        assert_eq!(poly_type, MACH_MSG_TYPE_MOVE_SEND);

        // Wrong guard fails destruct; right guard succeeds
        assert_eq!(
            darwin_mach_port_destruct(MACH_TASK_SELF_PORT, p1, -2, 0x1234),
            KERN_INVALID_ARGUMENT
        );
        assert_eq!(
            darwin_mach_port_destruct(MACH_TASK_SELF_PORT, p1, -2, 0xcafe_babe),
            KERN_SUCCESS
        );

        let mut p2 = 0u32;
        assert_eq!(
            darwin_mach_port_allocate(MACH_TASK_SELF_PORT, MACH_PORT_RIGHT_RECEIVE, &raw mut p2),
            KERN_SUCCESS
        );
        assert_eq!(
            darwin_mach_port_mod_refs(MACH_TASK_SELF_PORT, p2, MACH_PORT_RIGHT_RECEIVE, -1),
            KERN_SUCCESS
        );
    }

    #[test]
    fn mach_msg_send_recv_peek_large_audit_and_port_set() {
        let mut recv_port = 0u32;
        let mut reply_port = 0u32;
        let mut pset = 0u32;
        assert_eq!(
            darwin_mach_port_allocate(MACH_TASK_SELF_PORT, MACH_PORT_RIGHT_RECEIVE, &raw mut recv_port),
            KERN_SUCCESS
        );
        assert_eq!(
            darwin_mach_port_allocate(MACH_TASK_SELF_PORT, MACH_PORT_RIGHT_RECEIVE, &raw mut reply_port),
            KERN_SUCCESS
        );
        assert_eq!(
            darwin_mach_port_allocate(MACH_TASK_SELF_PORT, MACH_PORT_RIGHT_PORT_SET, &raw mut pset),
            KERN_SUCCESS
        );
        assert_eq!(
            darwin_mach_port_insert_member(MACH_TASK_SELF_PORT, recv_port, pset),
            KERN_SUCCESS
        );

        #[repr(C)]
        struct TestMsg {
            hdr: MachMsgHeader,
            payload: u64,
        }

        let mut send_buf = TestMsg {
            hdr: MachMsgHeader {
                msgh_bits: (MACH_MSG_TYPE_MAKE_SEND << 8) | MACH_MSG_TYPE_MAKE_SEND,
                msgh_size: core::mem::size_of::<TestMsg>() as u32,
                msgh_remote_port: recv_port,
                msgh_local_port: reply_port,
                msgh_voucher_port: 0,
                msgh_id: 4242,
            },
            payload: 0xdead_beef_cafe_1234,
        };

        assert_eq!(
            darwin_mach_msg(
                (&raw mut send_buf) as *mut c_void,
                MACH_SEND_MSG,
                send_buf.hdr.msgh_size,
                0,
                MACH_PORT_NULL,
                0,
                MACH_PORT_NULL
            ),
            MACH_MSG_SUCCESS
        );

        // Peek
        let mut seq = 0u32;
        let mut msize = 0u32;
        let mut mid = 0i32;
        assert_eq!(
            darwin_mach_port_peek(
                MACH_TASK_SELF_PORT,
                recv_port,
                0,
                &raw mut seq,
                &raw mut msize,
                &raw mut mid,
                core::ptr::null_mut(),
                core::ptr::null_mut()
            ),
            KERN_SUCCESS
        );
        assert_eq!(mid, 4242);
        assert_eq!(msize as usize, core::mem::size_of::<TestMsg>());

        // Receive with too-small buffer + MACH_RCV_LARGE preserves message
        let mut small_hdr = MachMsgHeader::default();
        assert_eq!(
            darwin_mach_msg(
                (&raw mut small_hdr) as *mut c_void,
                MACH_RCV_MSG | MACH_RCV_LARGE,
                0,
                core::mem::size_of::<MachMsgHeader>() as u32,
                pset,
                0,
                MACH_PORT_NULL
            ),
            MACH_RCV_TOO_LARGE
        );
        assert_eq!(small_hdr.msgh_id, 4242);

        // Receive with MACH_RCV_TRAILER_AUDIT (3 << 24)
        let mut rcv_buf = [0u8; 128];
        let opts = MACH_RCV_MSG | (3 << 24);
        assert_eq!(
            darwin_mach_msg(
                rcv_buf.as_mut_ptr() as *mut c_void,
                opts,
                0,
                rcv_buf.len() as u32,
                pset,
                0,
                MACH_PORT_NULL
            ),
            MACH_MSG_SUCCESS
        );
        let rcv_hdr = unsafe { core::ptr::read_unaligned(rcv_buf.as_ptr() as *const MachMsgHeader) };
        assert_eq!(rcv_hdr.msgh_local_port, recv_port);
        assert_eq!(rcv_hdr.msgh_remote_port, reply_port);
        assert_eq!(rcv_hdr.msgh_id, 4242);

        // Audit trailer starts at msgh_size (32 bytes); audit_token starts at trailer + 20
        let audit_offset = rcv_hdr.msgh_size as usize + 20;
        let token = unsafe {
            core::ptr::read_unaligned(rcv_buf.as_ptr().add(audit_offset) as *const AuditToken)
        };
        assert_eq!(
            darwin_audit_token_to_pid(token),
            unsafe { raw_syscall0(NR_GETPID) } as c_int
        );

        // Empty receive times out
        assert_eq!(
            darwin_mach_msg(
                rcv_buf.as_mut_ptr() as *mut c_void,
                MACH_RCV_MSG | MACH_RCV_TIMEOUT,
                0,
                rcv_buf.len() as u32,
                pset,
                1,
                MACH_PORT_NULL
            ),
            MACH_RCV_TIMED_OUT
        );

        darwin_mach_port_destroy(MACH_TASK_SELF_PORT, pset);
        darwin_mach_port_destroy(MACH_TASK_SELF_PORT, recv_port);
        darwin_mach_port_destroy(MACH_TASK_SELF_PORT, reply_port);
    }

    #[test]
    fn mach_vm_shared_memory_entry_and_region() {
        let mut size = 4096u64;
        let mut mem_port = 0u32;
        assert_eq!(
            darwin_mach_make_memory_entry_64(
                MACH_TASK_SELF_PORT,
                &raw mut size,
                0,
                MAP_MEM_NAMED_CREATE | 0x3,
                &raw mut mem_port,
                MACH_PORT_NULL
            ),
            KERN_SUCCESS
        );
        assert_ne!(mem_port, MACH_PORT_NULL);

        let mut addr1 = 0u64;
        let mut addr2 = 0u64;
        assert_eq!(
            darwin_mach_vm_map(
                MACH_TASK_SELF_PORT,
                &raw mut addr1,
                4096,
                0,
                VM_FLAGS_ANYWHERE,
                mem_port,
                0,
                0,
                0x3,
                0x7,
                1
            ),
            KERN_SUCCESS
        );
        assert_eq!(
            darwin_mach_vm_map(
                MACH_TASK_SELF_PORT,
                &raw mut addr2,
                4096,
                0,
                VM_FLAGS_ANYWHERE,
                mem_port,
                0,
                0,
                0x3,
                0x7,
                1
            ),
            KERN_SUCCESS
        );
        assert_ne!(addr1, addr2);
        unsafe {
            *(addr1 as *mut u64) = 0x1122_3344_5566_7788;
            assert_eq!(*(addr2 as *const u64), 0x1122_3344_5566_7788);
        }

        let mut reg_addr = addr1;
        let mut reg_size = 0u64;
        let mut info = [0u32; 9];
        let mut info_cnt = 9u32;
        let mut obj = 0u32;
        assert_eq!(
            darwin_mach_vm_region(
                MACH_TASK_SELF_PORT,
                &raw mut reg_addr,
                &raw mut reg_size,
                9,
                info.as_mut_ptr() as *mut c_void,
                &raw mut info_cnt,
                &raw mut obj
            ),
            KERN_SUCCESS
        );
        assert!(reg_addr <= addr1 && reg_addr + reg_size >= addr1 + 4096);
        assert_eq!(info_cnt, 9);

        assert_eq!(
            darwin_mach_vm_deallocate(MACH_TASK_SELF_PORT, addr1, 4096),
            KERN_SUCCESS
        );
        assert_eq!(
            darwin_mach_vm_deallocate(MACH_TASK_SELF_PORT, addr2, 4096),
            KERN_SUCCESS
        );
        assert_eq!(
            darwin_mach_port_deallocate(MACH_TASK_SELF_PORT, mem_port),
            KERN_SUCCESS
        );
    }

    #[test]
    fn mach_bootstrap_fileport_task_host_clock() {
        let mut missing = 0u32;
        assert_eq!(
            darwin_bootstrap_look_up(
                MACH_BOOTSTRAP_PORT,
                c"org.macrun.nonexistent".as_ptr(),
                &raw mut missing
            ),
            BOOTSTRAP_UNKNOWN_SERVICE
        );

        let mut sp = 0u32;
        assert_eq!(
            darwin_bootstrap_check_in(MACH_BOOTSTRAP_PORT, c"org.macrun.test".as_ptr(), &raw mut sp),
            BOOTSTRAP_SUCCESS
        );
        let mut looked = 0u32;
        assert_eq!(
            darwin_bootstrap_look_up(
                MACH_BOOTSTRAP_PORT,
                c"org.macrun.test".as_ptr(),
                &raw mut looked
            ),
            BOOTSTRAP_SUCCESS
        );
        assert_eq!(sp, looked);

        let mut fds = [-1i32; 2];
        assert_eq!(unsafe { crate::pipe(fds.as_mut_ptr()) }, 0);
        let mut fport = 0u32;
        assert_eq!(darwin_fileport_makeport(fds[0], &raw mut fport), KERN_SUCCESS);
        let new_fd = darwin_fileport_makefd(fport);
        assert!(new_fd >= 0);
        unsafe {
            crate::close(new_fd);
            crate::close(fds[0]);
            crate::close(fds[1]);
        }
        darwin_mach_port_deallocate(MACH_TASK_SELF_PORT, fport);

        let mut tinfo = [0u32; 12];
        let mut tcnt = 12u32;
        assert_eq!(
            darwin_task_info(
                MACH_TASK_SELF_PORT,
                20,
                tinfo.as_mut_ptr() as *mut c_void,
                &raw mut tcnt
            ),
            KERN_SUCCESS
        );

        let mut hinfo = [0u32; 12];
        let mut hcnt = 12u32;
        assert_eq!(
            darwin_host_info(
                MACH_HOST_SELF_PORT,
                1,
                hinfo.as_mut_ptr() as *mut c_void,
                &raw mut hcnt
            ),
            KERN_SUCCESS
        );
        assert!(hinfo[0] >= 1);

        let mut vmstat = [0u32; 38];
        let mut vmcnt = 38u32;
        assert_eq!(
            darwin_host_statistics64(
                MACH_HOST_SELF_PORT,
                4,
                vmstat.as_mut_ptr() as *mut c_void,
                &raw mut vmcnt
            ),
            KERN_SUCCESS
        );

        let mut clk = 0u32;
        assert_eq!(
            darwin_host_get_clock_service(MACH_HOST_SELF_PORT, 0, &raw mut clk),
            KERN_SUCCESS
        );
        let mut ts = MachTimespec::default();
        assert_eq!(darwin_clock_get_time(clk, &raw mut ts), KERN_SUCCESS);
        assert!(ts.tv_sec > 0);
    }

    #[test]
    fn mach_vm_readonly_memory_entry_and_max_protection() {
        let mut size = 4096u64;
        let mut rw_port = 0u32;
        assert_eq!(
            darwin_mach_make_memory_entry_64(
                MACH_TASK_SELF_PORT,
                &raw mut size,
                0,
                MAP_MEM_NAMED_CREATE | 0x3,
                &raw mut rw_port,
                MACH_PORT_NULL,
            ),
            KERN_SUCCESS
        );
        assert_ne!(rw_port, MACH_PORT_NULL);

        let mut rw_addr = 0u64;
        assert_eq!(
            darwin_mach_vm_map(
                MACH_TASK_SELF_PORT,
                &raw mut rw_addr,
                size,
                0,
                VM_FLAGS_ANYWHERE,
                rw_port,
                0,
                0,
                0x3,
                0x3,
                0,
            ),
            KERN_SUCCESS
        );
        unsafe { *(rw_addr as *mut u8) = 0x42 };

        let mut ro_size = size;
        let mut ro_port = 0u32;
        assert_eq!(
            darwin_mach_make_memory_entry_64(
                MACH_TASK_SELF_PORT,
                &raw mut ro_size,
                0,
                0x1,
                &raw mut ro_port,
                rw_port,
            ),
            KERN_SUCCESS
        );
        assert_ne!(ro_port, MACH_PORT_NULL);

        let mut bad_addr = 0u64;
        assert_eq!(
            darwin_mach_vm_map(
                MACH_TASK_SELF_PORT,
                &raw mut bad_addr,
                ro_size,
                0,
                VM_FLAGS_ANYWHERE,
                ro_port,
                0,
                0,
                0x3,
                0x3,
                0,
            ),
            KERN_INVALID_RIGHT
        );

        let mut ro_addr = 0u64;
        assert_eq!(
            darwin_mach_vm_map(
                MACH_TASK_SELF_PORT,
                &raw mut ro_addr,
                ro_size,
                0,
                VM_FLAGS_ANYWHERE,
                ro_port,
                0,
                0,
                0x1,
                0x3,
                0,
            ),
            KERN_SUCCESS
        );
        assert_eq!(unsafe { *(ro_addr as *const u8) }, 0x42);

        let mut qaddr = ro_addr;
        let mut qsize = 0u64;
        let mut info = [0u32; 9];
        let mut info_cnt = 9u32;
        let mut obj_name = 0u32;
        assert_eq!(
            darwin_mach_vm_region(
                MACH_TASK_SELF_PORT,
                &raw mut qaddr,
                &raw mut qsize,
                9,
                info.as_mut_ptr() as *mut c_void,
                &raw mut info_cnt,
                &raw mut obj_name,
            ),
            KERN_SUCCESS
        );
        assert_eq!(info[0], 0x1);
        assert_eq!(info[1], 0x1);

        assert_eq!(
            darwin_mach_vm_protect(MACH_TASK_SELF_PORT, rw_addr, size, 1, 0x1),
            KERN_SUCCESS
        );
        qaddr = rw_addr;
        qsize = 0;
        info = [0u32; 9];
        info_cnt = 9;
        assert_eq!(
            darwin_mach_vm_region(
                MACH_TASK_SELF_PORT,
                &raw mut qaddr,
                &raw mut qsize,
                9,
                info.as_mut_ptr() as *mut c_void,
                &raw mut info_cnt,
                &raw mut obj_name,
            ),
            KERN_SUCCESS
        );
        assert_eq!(info[0], 0x1);
        assert_eq!(info[1], 0x1);
        assert_eq!(
            darwin_mach_vm_protect(MACH_TASK_SELF_PORT, rw_addr, size, 0, 0x3),
            KERN_PROTECTION_FAILURE
        );

        assert_eq!(darwin_mach_vm_deallocate(MACH_TASK_SELF_PORT, ro_addr, ro_size), KERN_SUCCESS);
        assert_eq!(darwin_mach_vm_deallocate(MACH_TASK_SELF_PORT, rw_addr, size), KERN_SUCCESS);
        assert_eq!(darwin_mach_port_deallocate(MACH_TASK_SELF_PORT, ro_port), KERN_SUCCESS);
        assert_eq!(darwin_mach_port_deallocate(MACH_TASK_SELF_PORT, rw_port), KERN_SUCCESS);
    }
}
