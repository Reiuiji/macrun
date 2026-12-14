use super::*;

// ============================================================================
// In-Process Mach Port Space
// ============================================================================

#[derive(Debug, Clone)]
pub(super) enum PortKind {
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
pub(super) enum StoredOol {
    Empty { desc_index: usize },
    Bytes { desc_index: usize, data: Vec<u8> },
    Ports { desc_index: usize, ports: Vec<u32> },
}

#[derive(Debug, Clone)]
pub(super) struct StoredMachMsg {
    pub(super) bytes: Vec<u8>,
    pub(super) ools: Vec<StoredOol>,
    pub(super) seqno: u32,
    pub(super) sender_remote_disp: u32,
    pub(super) sender_local_disp: u32,
    pub(super) sender_reply_port: u32,
    pub(super) dest_port: u32,
    pub(super) sender_pid: u32,
    pub(super) sender_uid: u32,
    pub(super) sender_euid: u32,
    pub(super) sender_gid: u32,
    pub(super) sender_egid: u32,
}

#[derive(Debug, Clone)]
pub(super) struct MachPortEntry {
    pub(super) kind: PortKind,
    pub(super) urefs_receive: u32,
    pub(super) urefs_send: u32,
    pub(super) urefs_send_once: u32,
    pub(super) urefs_dead_name: u32,
    pub(super) remote_recv_fds: usize,
    pub(super) forwarding_queued: bool,
    pub(super) qlimit: u32,
    pub(super) context: u64,
    pub(super) guarded: bool,
    pub(super) queue: VecDeque<StoredMachMsg>,
    pub(super) seqno: u32,
    pub(super) dead_name_notify: Option<u32>,
    pub(super) no_senders_notify: Option<u32>,
    pub(super) member_of_sets: Vec<u32>,
    pub(super) wake_fds: Vec<c_int>,
}

impl MachPortEntry {
    pub(super) fn new(kind: PortKind) -> Self {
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

    pub(super) fn has_any_right(&self) -> bool {
        self.urefs_receive > 0
            || self.urefs_send > 0
            || self.urefs_send_once > 0
            || self.urefs_dead_name > 0
            || self.remote_recv_fds > 0
            || matches!(self.kind, PortKind::PortSet(_))
    }

    pub(super) fn type_mask(&self) -> u32 {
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

pub(super) struct MachPortSpace {
    pub(super) next_port: u32,
    pub(super) ports: HashMap<u32, MachPortEntry>,
    pub(super) bootstrap_services: HashMap<String, u32>,
    pub(super) service_sockets: HashMap<u32, String>,
    pub(super) thread_ports: HashMap<usize, u32>,
}

impl MachPortSpace {
    pub(super) fn new() -> Self {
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

    pub(super) fn alloc_name(&mut self) -> u32 {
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

    pub(super) fn cleanup_if_empty(&mut self, name: u32) -> (bool, Option<String>) {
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

    pub(super) fn wake_port_waiters(&self, port: u32) {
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

    pub(super) fn find_ready_port(&self, port: u32) -> Option<u32> {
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

pub(super) struct MachGlobal {
    pub(super) space: Mutex<MachPortSpace>,
    pub(super) cvar: Condvar,
}

pub(super) static MACH_GLOBAL: OnceLock<MachGlobal> = OnceLock::new();

pub(super) fn mach_global() -> &'static MachGlobal {
    MACH_GLOBAL.get_or_init(|| MachGlobal {
        space: Mutex::new(MachPortSpace::new()),
        cvar: Condvar::new(),
    })
}

thread_local! {
    pub(super) static THREAD_MIG_REPLY_PORT: std::cell::Cell<u32> = const { std::cell::Cell::new(MACH_PORT_NULL) };
    pub(super) static THREAD_MACH_SELF: std::cell::Cell<u32> = const { std::cell::Cell::new(MACH_PORT_NULL) };
}

pub(super) fn current_pthread_id() -> usize {
    unsafe { crate::pthread_self() as usize }
}
