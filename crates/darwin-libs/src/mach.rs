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
    MemoryEntry { fd: c_int, max_prot: u32 },
    FilePort(c_int),
    ThreadPort(usize),
}

#[derive(Debug, Clone)]
struct StoredMachMsg {
    bytes: Vec<u8>,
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

    fn cleanup_if_empty(&mut self, name: u32) {
        if matches!(
            name,
            MACH_PORT_NULL
                | MACH_TASK_SELF_PORT
                | MACH_HOST_SELF_PORT
                | MACH_THREAD_SELF_PORT
                | MACH_BOOTSTRAP_PORT
                | MACH_CLOCK_SYSTEM_PORT
        ) {
            return;
        }
        let remove = self
            .ports
            .get(&name)
            .is_some_and(|e| !e.has_any_right());
        if remove {
            if let Some(entry) = self.ports.remove(&name) {
                for set_name in &entry.member_of_sets {
                    if let Some(set_entry) = self.ports.get_mut(set_name) {
                        if let PortKind::PortSet(ref mut members) = set_entry.kind {
                            members.retain(|&m| m != name);
                        }
                    }
                }
                match entry.kind {
                    PortKind::MemoryEntry { fd, .. } | PortKind::FilePort(fd) if fd >= 0 => unsafe {
                        raw_syscall1(NR_CLOSE, fd as u64);
                    },
                    PortKind::ThreadPort(tid) => {
                        self.thread_ports.remove(&tid);
                    }
                    _ => {}
                }
            }
        }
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
// Helpers for `kqueue.rs` EVFILT_MACHPORT integration
// ============================================================================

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
    space.cleanup_if_empty(name);
    g.cvar.notify_all();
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
    space.cleanup_if_empty(name);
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
        if let PortKind::PortSet(ref mut members) = entry.kind {
            members.clear();
        }
        space.cleanup_if_empty(name);
        g.cvar.notify_all();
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
    if rc == KERN_SUCCESS {
        space.cleanup_if_empty(name);
        g.cvar.notify_all();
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

        let deadline = if (option & MACH_SEND_TIMEOUT) != 0 {
            Some(Instant::now() + Duration::from_millis(timeout_ms as u64))
        } else {
            None
        };

        let mut space = g.space.lock().unwrap();
        loop {
            let can_send = match space.ports.get(&dest) {
                None => return MACH_SEND_INVALID_DEST,
                Some(entry) => {
                    if entry.urefs_send == 0 && entry.urefs_send_once == 0 && entry.urefs_receive == 0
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

        let remote_disp = hdr.msgh_bits & 0x1f;
        let local_disp = (hdr.msgh_bits >> 8) & 0x1f;

        if let Some(entry) = space.ports.get_mut(&dest) {
            if remote_disp == MACH_MSG_TYPE_MOVE_SEND_ONCE && entry.urefs_send_once > 0 {
                entry.urefs_send_once -= 1;
            }
            let seqno = entry.seqno;
            entry.seqno = entry.seqno.wrapping_add(1);
            entry.queue.push_back(StoredMachMsg {
                bytes: payload,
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
                if !space.ports.contains_key(&rcv_name) {
                    return MACH_RCV_PORT_DIED;
                }
                if space.find_ready_port(rcv_name).is_none() && res.timed_out() {
                    return MACH_RCV_TIMED_OUT;
                }
            } else {
                space = g.cvar.wait(space).unwrap();
                if !space.ports.contains_key(&rcv_name) {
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
            let complex_bit = hdr.msgh_bits & 0x8000_0000;
            hdr.msgh_bits = complex_bit | (new_local_bits << 8) | new_remote_bits;
            hdr.msgh_size = stored.bytes.len() as u32;
            hdr.msgh_remote_port = stored.sender_reply_port;
            hdr.msgh_local_port = stored.dest_port;
            core::ptr::write_unaligned(dst as *mut MachMsgHeader, hdr);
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

pub extern "C" fn darwin_mach_msg_destroy(msg: *mut MachMsgHeader) {
    if msg.is_null() {
        return;
    }
    let hdr = unsafe { *msg };
    if hdr.msgh_remote_port != MACH_PORT_NULL {
        darwin_mach_port_deallocate(MACH_TASK_SELF_PORT, hdr.msgh_remote_port);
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

static VM_MAX_PROTS: Mutex<Vec<(u64, u64, u32)>> = Mutex::new(Vec::new());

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
            unsafe { *address = ptr };
            KERN_SUCCESS
        }
        Err(_) => KERN_NO_SPACE,
    }
}

pub extern "C" fn darwin_mach_vm_deallocate(_target: u32, address: u64, size: u64) -> c_int {
    if size == 0 {
        return KERN_SUCCESS;
    }
    let ret = unsafe { raw_syscall2(NR_MUNMAP, address, size) };
    match decode_linux_ret(ret) {
        Ok(_) => {
            clear_vm_max_prot(address, size);
            KERN_SUCCESS
        }
        Err(_) => KERN_INVALID_ADDRESS,
    }
}

pub extern "C" fn darwin_mach_vm_protect(
    _target: u32,
    address: u64,
    size: u64,
    set_maximum: c_int,
    new_protection: u32,
) -> c_int {
    let req_prot = new_protection & 0x7;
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

    let (fd, entry_max_prot) = if parent_handle != MACH_PORT_NULL {
        let (parent_fd, parent_max) = {
            let g = mach_global();
            let space = g.space.lock().unwrap();
            match space.ports.get(&parent_handle) {
                Some(e) => match e.kind {
                    PortKind::MemoryEntry { fd, max_prot } => (fd, max_prot),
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
        (fd, req_prot & parent_max)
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
        (fd, req_prot)
    };

    let g = mach_global();
    let mut space = g.space.lock().unwrap();
    let port = space.alloc_name();
    let mut entry = MachPortEntry::new(PortKind::MemoryEntry {
        fd,
        max_prot: entry_max_prot,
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

    let (fd, mem_offset, effective_max) = if object == MACH_PORT_NULL {
        if req_max != 0 && (req_cur & !req_max) != 0 {
            return KERN_PROTECTION_FAILURE;
        }
        let eff_max = if req_max == 0 && req_cur != 0 {
            0x7
        } else {
            req_max
        };
        (-1i64, 0u64, eff_max)
    } else {
        let g = mach_global();
        let space = g.space.lock().unwrap();
        match space.ports.get(&object) {
            Some(e) => match e.kind {
                PortKind::MemoryEntry { fd, max_prot } => {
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
                    (fd as i64, offset, eff_max)
                }
                PortKind::FilePort(fd) => {
                    let eff_max = if req_max == 0 && req_cur != 0 {
                        0x7
                    } else {
                        req_max
                    };
                    (fd as i64, offset, eff_max)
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
                return match decode_linux_ret(ret) {
                    Ok(ptr) => {
                        record_vm_max_prot(ptr, size, effective_max);
                        unsafe { *address = ptr };
                        KERN_SUCCESS
                    }
                    Err(_) => {
                        unsafe { raw_syscall2(NR_MUNMAP, aligned, size) };
                        KERN_NO_SPACE
                    }
                };
            }
        }
    }

    let hint = if anywhere { 0 } else { req_addr };
    let mapped = unsafe { raw_syscall6(NR_MMAP, hint, size, prot, lflags, fd as u64, mem_offset) };
    match decode_linux_ret(mapped) {
        Ok(ptr) => {
            record_vm_max_prot(ptr, size, effective_max);
            unsafe { *address = ptr };
            KERN_SUCCESS
        }
        Err(_) => KERN_NO_SPACE,
    }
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
    let mut space = g.space.lock().unwrap();
    let port = if let Some(&existing) = space.bootstrap_services.get(&name) {
        existing
    } else {
        let p = space.alloc_name();
        let mut entry = MachPortEntry::new(PortKind::Normal);
        entry.urefs_receive = 1;
        entry.urefs_send = 1;
        space.ports.insert(p, entry);
        space.bootstrap_services.insert(name, p);
        p
    };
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
    let mut space = g.space.lock().unwrap();
    if let Some(&port) = space.bootstrap_services.get(&name) {
        if let Some(entry) = space.ports.get_mut(&port) {
            entry.urefs_send = entry.urefs_send.saturating_add(1);
        }
        unsafe { *sp_out = port };
        BOOTSTRAP_SUCCESS
    } else {
        unsafe { *sp_out = MACH_PORT_NULL };
        BOOTSTRAP_UNKNOWN_SERVICE
    }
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
    let mut space = g.space.lock().unwrap();
    space.bootstrap_services.insert(name, sp);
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
