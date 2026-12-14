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


mod ipc_reactor;
mod ipc_wire;
mod msg;
mod port_api;
mod port_space;
mod task_bootstrap;
mod vm;

#[cfg(test)]
mod tests;

pub(crate) use ipc_reactor::*;
pub use ipc_reactor::ensure_mach_dir;
pub(crate) use ipc_wire::*;
pub use msg::*;
pub use port_api::*;
use port_space::*;
pub use task_bootstrap::*;
pub use vm::*;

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

