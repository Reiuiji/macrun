//! BSD `kqueue` / `kevent` / `kevent64` / `kevent_qos` emulation backed by Linux `epoll` + `eventfd`
//! and integrated with `mach.rs` (`EVFILT_MACHPORT`), `EVFILT_TIMER`, and `EVFILT_USER`.

use std::collections::HashMap;
use std::ffi::{c_int, c_void};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use darwin_abi::errno::{DARWIN_EBADF, DARWIN_EINVAL, DARWIN_ENOENT, linux_to_darwin_errno};
use darwin_abi::stat::Timespec;

use crate::mach;

// ============================================================================
// Darwin ABI Constants & Structs
// ============================================================================

pub const EVFILT_READ: i16 = -1;
pub const EVFILT_WRITE: i16 = -2;
pub const EVFILT_VNODE: i16 = -4;
pub const EVFILT_PROC: i16 = -5;
pub const EVFILT_SIGNAL: i16 = -6;
pub const EVFILT_TIMER: i16 = -7;
pub const EVFILT_MACHPORT: i16 = -8;
pub const EVFILT_USER: i16 = -10;

pub const EV_ADD: u16 = 0x0001;
pub const EV_DELETE: u16 = 0x0002;
pub const EV_ENABLE: u16 = 0x0004;
pub const EV_DISABLE: u16 = 0x0008;
pub const EV_ONESHOT: u16 = 0x0010;
pub const EV_CLEAR: u16 = 0x0020;
pub const EV_RECEIPT: u16 = 0x0040;
pub const EV_DISPATCH: u16 = 0x0080;
pub const EV_EOF: u16 = 0x8000;
pub const EV_ERROR: u16 = 0x4000;

// EVFILT_TIMER fflags
pub const NOTE_SECONDS: u32 = 0x0000_0001;
pub const NOTE_USECONDS: u32 = 0x0000_0002;
pub const NOTE_NSECONDS: u32 = 0x0000_0004;
pub const NOTE_ABSOLUTE: u32 = 0x0000_0008;

// EVFILT_USER fflags
pub const NOTE_FFNOP: u32 = 0x0000_0000;
pub const NOTE_FFAND: u32 = 0x4000_0000;
pub const NOTE_FFOR: u32 = 0x8000_0000;
pub const NOTE_FFCOPY: u32 = 0xc000_0000;
pub const NOTE_FFCTRLMASK: u32 = 0xc000_0000;
pub const NOTE_FFLAGSMASK: u32 = 0x00ff_ffff;
pub const NOTE_TRIGGER: u32 = 0x0100_0000;

pub const KEVENT_FLAG_IMMEDIATE: u32 = 0x0001;

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct DarwinKevent {
    pub ident: u64,
    pub filter: i16,
    pub flags: u16,
    pub fflags: u32,
    pub data: i64,
    pub udata: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct DarwinKevent64 {
    pub ident: u64,
    pub filter: i16,
    pub flags: u16,
    pub fflags: u32,
    pub data: i64,
    pub udata: u64,
    pub ext: [u64; 2],
}

impl From<DarwinKevent> for DarwinKevent64 {
    fn from(k: DarwinKevent) -> Self {
        Self {
            ident: k.ident,
            filter: k.filter,
            flags: k.flags,
            fflags: k.fflags,
            data: k.data,
            udata: k.udata,
            ext: [0, 0],
        }
    }
}

impl From<DarwinKevent64> for DarwinKevent {
    fn from(k: DarwinKevent64) -> Self {
        Self {
            ident: k.ident,
            filter: k.filter,
            flags: k.flags,
            fflags: k.fflags,
            data: k.data,
            udata: k.udata,
        }
    }
}

// ============================================================================
// Linux epoll / eventfd FFI
// ============================================================================

const EPOLLIN: u32 = 0x001;
const EPOLLOUT: u32 = 0x004;
const EPOLLERR: u32 = 0x008;
const EPOLLHUP: u32 = 0x010;
const EPOLLRDHUP: u32 = 0x2000;
const EPOLLET: u32 = 1 << 31;
const EPOLL_CTL_ADD: c_int = 1;
const EPOLL_CTL_DEL: c_int = 2;
const EPOLL_CTL_MOD: c_int = 3;
const EPOLL_CLOEXEC: c_int = 0o2000000;
const EFD_CLOEXEC: c_int = 0o2000000;
const EFD_NONBLOCK: c_int = 0o4000;

#[cfg_attr(target_arch = "x86_64", repr(C, packed))]
#[cfg_attr(not(target_arch = "x86_64"), repr(C))]
#[derive(Clone, Copy, Default)]
struct EpollEvent {
    events: u32,
    data: u64,
}

#[link(name = "c")]
unsafe extern "C" {
    fn epoll_create1(flags: c_int) -> c_int;
    fn epoll_ctl(epfd: c_int, op: c_int, fd: c_int, event: *mut EpollEvent) -> c_int;
    fn epoll_wait(epfd: c_int, events: *mut EpollEvent, maxevents: c_int, timeout: c_int) -> c_int;
    fn eventfd(initval: u32, flags: c_int) -> c_int;
    fn __errno_location() -> *mut c_int;
}

// ============================================================================
// Kqueue State
// ============================================================================

#[derive(Clone, Debug)]
struct FdRegistration {
    read: Option<DarwinKevent64>,
    write: Option<DarwinKevent64>,
    read_enabled: bool,
    write_enabled: bool,
    in_epoll: bool,
}

#[derive(Clone, Debug)]
struct TimerEntry {
    kev: DarwinKevent64,
    enabled: bool,
    period: Duration,
    next_fire: Instant,
}

#[derive(Clone, Debug)]
struct UserEntry {
    kev: DarwinKevent64,
    enabled: bool,
    triggered: bool,
}

#[derive(Clone, Debug)]
struct MachPortEntry {
    kev: DarwinKevent64,
    enabled: bool,
}

#[derive(Clone, Debug)]
struct VnodeEntry {
    kev: DarwinKevent64,
    inotify_fd: c_int,
    enabled: bool,
}

const VNODE_EPOLL_TAG: u64 = 1u64 << 62;
const NOTE_DELETE: u32 = 0x0000_0001;
const NOTE_WRITE: u32 = 0x0000_0002;
const NOTE_ATTRIB: u32 = 0x0000_0008;
const NOTE_RENAME: u32 = 0x0000_0020;

const IN_NONBLOCK: c_int = 0x800;
const IN_CLOEXEC: c_int = 0x80000;
const IN_MODIFY: u32 = 0x0000_0002;
const IN_ATTRIB: u32 = 0x0000_0004;
const IN_CLOSE_WRITE: u32 = 0x0000_0008;
const IN_DELETE_SELF: u32 = 0x0000_0400;
const IN_MOVE_SELF: u32 = 0x0000_0800;

#[repr(C)]
#[derive(Clone, Copy)]
struct InotifyEvent {
    wd: c_int,
    mask: u32,
    cookie: u32,
    len: u32,
}

unsafe extern "C" {
    fn inotify_init1(flags: c_int) -> c_int;
    fn inotify_add_watch(fd: c_int, pathname: *const std::ffi::c_char, mask: u32) -> c_int;
}

struct KqueueInner {
    epfd: c_int,
    wake_fd: c_int,
    fds: HashMap<c_int, FdRegistration>,
    timers: HashMap<u64, TimerEntry>,
    users: HashMap<u64, UserEntry>,
    mach_ports: HashMap<u32, MachPortEntry>,
    vnodes: HashMap<u64, VnodeEntry>,
}

impl KqueueInner {
    fn sync_epoll_fd(&mut self, fd: c_int) -> Result<(), i32> {
        let Some(reg) = self.fds.get_mut(&fd) else {
            return Ok(());
        };
        let mut mask = 0u32;
        if reg.read.is_some() && reg.read_enabled {
            mask |= EPOLLIN | EPOLLRDHUP;
            if let Some(ref k) = reg.read {
                if (k.flags & EV_CLEAR) != 0 {
                    mask |= EPOLLET;
                }
            }
        }
        if reg.write.is_some() && reg.write_enabled {
            mask |= EPOLLOUT;
            if let Some(ref k) = reg.write {
                if (k.flags & EV_CLEAR) != 0 {
                    mask |= EPOLLET;
                }
            }
        }

        if mask == 0 {
            if reg.in_epoll {
                let _ = unsafe { epoll_ctl(self.epfd, EPOLL_CTL_DEL, fd, core::ptr::null_mut()) };
                reg.in_epoll = false;
            }
            if reg.read.is_none() && reg.write.is_none() {
                self.fds.remove(&fd);
            }
            return Ok(());
        }

        let mut ev = EpollEvent {
            events: mask,
            data: fd as u64,
        };
        let op = if reg.in_epoll {
            EPOLL_CTL_MOD
        } else {
            EPOLL_CTL_ADD
        };
        let rc = unsafe { epoll_ctl(self.epfd, op, fd, &raw mut ev) };
        if rc == 0 {
            reg.in_epoll = true;
            Ok(())
        } else {
            let err = unsafe { *__errno_location() };
            Err(linux_to_darwin_errno(err))
        }
    }

    fn signal_wake(&self) {
        let val: u64 = 1;
        unsafe {
            crate::write(self.wake_fd, (&raw const val) as *const c_void, 8);
        }
    }

    fn drain_wake(&self) {
        let mut buf: u64 = 0;
        unsafe {
            crate::read(self.wake_fd, (&raw mut buf) as *mut c_void, 8);
        }
    }

    fn apply_change(&mut self, ch: DarwinKevent64) -> Result<(), i32> {
        let add = (ch.flags & EV_ADD) != 0;
        let del = (ch.flags & EV_DELETE) != 0;
        let enable = (ch.flags & EV_ENABLE) != 0;
        let disable = (ch.flags & EV_DISABLE) != 0;

        match ch.filter {
            EVFILT_READ | EVFILT_WRITE => {
                let fd = ch.ident as c_int;
                let is_read = ch.filter == EVFILT_READ;
                if del {
                    if let Some(reg) = self.fds.get_mut(&fd) {
                        if is_read {
                            reg.read = None;
                            reg.read_enabled = false;
                        } else {
                            reg.write = None;
                            reg.write_enabled = false;
                        }
                        self.sync_epoll_fd(fd)?;
                        return Ok(());
                    }
                    return Err(DARWIN_ENOENT);
                }

                let reg = self.fds.entry(fd).or_insert_with(|| FdRegistration {
                    read: None,
                    write: None,
                    read_enabled: false,
                    write_enabled: false,
                    in_epoll: false,
                });
                if add {
                    if is_read {
                        reg.read = Some(ch);
                        reg.read_enabled = !disable;
                    } else {
                        reg.write = Some(ch);
                        reg.write_enabled = !disable;
                    }
                } else {
                    if is_read {
                        if reg.read.is_none() {
                            return Err(DARWIN_ENOENT);
                        }
                        if enable {
                            reg.read_enabled = true;
                        } else if disable {
                            reg.read_enabled = false;
                        }
                    } else {
                        if reg.write.is_none() {
                            return Err(DARWIN_ENOENT);
                        }
                        if enable {
                            reg.write_enabled = true;
                        } else if disable {
                            reg.write_enabled = false;
                        }
                    }
                }
                self.sync_epoll_fd(fd)
            }
            EVFILT_TIMER => {
                if del {
                    if self.timers.remove(&ch.ident).is_some() {
                        return Ok(());
                    }
                    return Err(DARWIN_ENOENT);
                }
                if add {
                    let dur = timer_duration(ch.data, ch.fflags);
                    let next_fire = if (ch.fflags & NOTE_ABSOLUTE) != 0 {
                        Instant::now()
                    } else {
                        Instant::now() + dur
                    };
                    self.timers.insert(
                        ch.ident,
                        TimerEntry {
                            kev: ch,
                            enabled: !disable,
                            period: dur,
                            next_fire,
                        },
                    );
                } else if let Some(t) = self.timers.get_mut(&ch.ident) {
                    if enable {
                        t.enabled = true;
                    } else if disable {
                        t.enabled = false;
                    }
                } else {
                    return Err(DARWIN_ENOENT);
                }
                Ok(())
            }
            EVFILT_MACHPORT => {
                let port = ch.ident as u32;
                if del {
                    if self.mach_ports.remove(&port).is_some() {
                        mach::unregister_port_wake_fd(port, self.wake_fd);
                        return Ok(());
                    }
                    return Err(DARWIN_ENOENT);
                }
                if add {
                    if !mach::register_port_wake_fd(port, self.wake_fd) {
                        return Err(DARWIN_ENOENT);
                    }
                    self.mach_ports.insert(
                        port,
                        MachPortEntry {
                            kev: ch,
                            enabled: !disable,
                        },
                    );
                    if !disable && mach::port_has_pending_msg(port) {
                        self.signal_wake();
                    }
                } else if let Some(mp) = self.mach_ports.get_mut(&port) {
                    if enable {
                        mp.enabled = true;
                        if mach::port_has_pending_msg(port) {
                            self.signal_wake();
                        }
                    } else if disable {
                        mp.enabled = false;
                    }
                } else {
                    return Err(DARWIN_ENOENT);
                }
                Ok(())
            }
            EVFILT_USER => {
                if del {
                    if self.users.remove(&ch.ident).is_some() {
                        return Ok(());
                    }
                    return Err(DARWIN_ENOENT);
                }
                if add {
                    self.users.entry(ch.ident).or_insert_with(|| UserEntry {
                        kev: DarwinKevent64 {
                            fflags: 0,
                            ..ch
                        },
                        enabled: !disable,
                        triggered: false,
                    });
                }
                if let Some(u) = self.users.get_mut(&ch.ident) {
                    if enable {
                        u.enabled = true;
                    } else if disable {
                        u.enabled = false;
                    }
                    let ctrl = ch.fflags & NOTE_FFCTRLMASK;
                    let in_flags = ch.fflags & NOTE_FFLAGSMASK;
                    match ctrl {
                        NOTE_FFAND => u.kev.fflags &= in_flags,
                        NOTE_FFOR => u.kev.fflags |= in_flags,
                        NOTE_FFCOPY => u.kev.fflags = in_flags,
                        _ => {}
                    }
                    if (ch.fflags & NOTE_TRIGGER) != 0 {
                        u.triggered = true;
                        self.signal_wake();
                    }
                    Ok(())
                } else {
                    Err(DARWIN_ENOENT)
                }
            }
            EVFILT_VNODE => {
                if (ch.flags & EV_DELETE) != 0 {
                    if let Some(v) = self.vnodes.remove(&ch.ident) {
                        if v.inotify_fd >= 0 {
                            let _ = unsafe {
                                epoll_ctl(self.epfd, EPOLL_CTL_DEL, v.inotify_fd, core::ptr::null_mut())
                            };
                            unsafe { crate::close(v.inotify_fd) };
                        }
                        Ok(())
                    } else {
                        Err(DARWIN_ENOENT)
                    }
                } else if add {
                    if let Some(old) = self.vnodes.remove(&ch.ident) {
                        if old.inotify_fd >= 0 {
                            let _ = unsafe {
                                epoll_ctl(self.epfd, EPOLL_CTL_DEL, old.inotify_fd, core::ptr::null_mut())
                            };
                            unsafe { crate::close(old.inotify_fd) };
                        }
                    }
                    let link_path = format!("/proc/self/fd/{}", ch.ident);
                    let mut ino_fd: c_int = -1;
                    if let Ok(target) = std::fs::read_link(&link_path) {
                        if let Some(s) = target.to_str() {
                            if let Ok(cpath) = std::ffi::CString::new(s) {
                                let fd = unsafe {
                                    inotify_init1(IN_NONBLOCK | IN_CLOEXEC)
                                };
                                if fd >= 0 {
                                    let mask = IN_MODIFY
                                        | IN_ATTRIB
                                        | IN_DELETE_SELF
                                        | IN_MOVE_SELF
                                        | IN_CLOSE_WRITE;
                                    let wd = unsafe { inotify_add_watch(fd, cpath.as_ptr(), mask) };
                                    if wd >= 0 {
                                        let mut ev = EpollEvent {
                                            events: EPOLLIN,
                                            data: VNODE_EPOLL_TAG | (ch.ident & 0x3FFF_FFFF_FFFF_FFFF),
                                        };
                                        let _ = unsafe { epoll_ctl(self.epfd, EPOLL_CTL_ADD, fd, &raw mut ev) };
                                        ino_fd = fd;
                                    } else {
                                        unsafe { crate::close(fd) };
                                    }
                                }
                            }
                        }
                    }
                    self.vnodes.insert(
                        ch.ident,
                        VnodeEntry {
                            kev: ch,
                            inotify_fd: ino_fd,
                            enabled: !disable,
                        },
                    );
                    Ok(())
                } else if let Some(v) = self.vnodes.get_mut(&ch.ident) {
                    if enable {
                        v.enabled = true;
                    }
                    if disable {
                        v.enabled = false;
                    }
                    Ok(())
                } else {
                    Err(DARWIN_ENOENT)
                }
            }
            EVFILT_PROC | EVFILT_SIGNAL => {
                // Accept registration gracefully as no-op
                Ok(())
            }
            _ => Err(DARWIN_EINVAL),
        }
    }
}

fn timer_duration(data: i64, fflags: u32) -> Duration {
    let val = data.max(0) as u64;
    if (fflags & NOTE_SECONDS) != 0 {
        Duration::from_secs(val)
    } else if (fflags & NOTE_USECONDS) != 0 {
        Duration::from_micros(val)
    } else if (fflags & NOTE_NSECONDS) != 0 {
        Duration::from_nanos(val)
    } else {
        Duration::from_millis(val)
    }
}

static KQUEUES: OnceLock<Mutex<HashMap<c_int, Arc<Mutex<KqueueInner>>>>> = OnceLock::new();

fn kqueues() -> &'static Mutex<HashMap<c_int, Arc<Mutex<KqueueInner>>>> {
    KQUEUES.get_or_init(|| Mutex::new(HashMap::new()))
}

fn teardown_kqueue(kq: Arc<Mutex<KqueueInner>>) {
    let mut inner = kq.lock().unwrap();
    let ports: Vec<u32> = inner.mach_ports.keys().copied().collect();
    for p in ports {
        mach::unregister_port_wake_fd(p, inner.wake_fd);
    }
    inner.mach_ports.clear();
    for (_, v) in inner.vnodes.drain() {
        if v.inotify_fd >= 0 {
            unsafe { crate::close(v.inotify_fd) };
        }
    }
    unsafe {
        crate::close(inner.wake_fd);
    }
}

pub(crate) fn on_fd_duped(old_fd: c_int, new_fd: c_int) {
    if old_fd == new_fd || new_fd < 0 {
        return;
    }
    let (replaced_to_teardown, new_primary) = {
        let mut map = kqueues().lock().unwrap();
        let src = map.get(&old_fd).cloned();
        let prev = map.remove(&new_fd);
        if let Some(state) = src {
            map.insert(new_fd, state);
        }
        match prev {
            Some(p) => {
                if let Some((&live_fd, _)) = map.iter().find(|(_, other)| Arc::ptr_eq(other, &p)) {
                    (None, Some((p, live_fd)))
                } else {
                    (Some(p), None)
                }
            }
            None => (None, None),
        }
    };
    if let Some((kq, live_fd)) = new_primary {
        let mut inner = kq.lock().unwrap();
        if inner.epfd == new_fd {
            inner.epfd = live_fd;
        }
    } else if let Some(prev) = replaced_to_teardown {
        teardown_kqueue(prev);
    }
}

pub(crate) fn on_fd_closed(fd: c_int) {
    let (to_teardown, new_primary) = {
        let mut map = kqueues().lock().unwrap();
        let Some(kq) = map.remove(&fd) else {
            return;
        };
        if let Some((&live_fd, _)) = map.iter().find(|(_, other)| Arc::ptr_eq(other, &kq)) {
            (None, Some((kq, live_fd)))
        } else {
            (Some(kq), None)
        }
    };
    if let Some((kq, live_fd)) = new_primary {
        let mut inner = kq.lock().unwrap();
        if inner.epfd == fd {
            inner.epfd = live_fd;
        }
    } else if let Some(kq) = to_teardown {
        teardown_kqueue(kq);
    }
}

// ============================================================================
// Public Darwin `kqueue` / `kevent` / `kevent64` / `kevent_qos` API
// ============================================================================

pub extern "C" fn darwin_kqueue() -> c_int {
    let epfd = unsafe { epoll_create1(EPOLL_CLOEXEC) };
    if epfd < 0 {
        crate::sync_errno_from_host();
        return -1;
    }
    let wake_fd = unsafe { eventfd(0, EFD_NONBLOCK | EFD_CLOEXEC) };
    if wake_fd < 0 {
        let err = unsafe { *__errno_location() };
        unsafe { crate::close(epfd) };
        crate::set_darwin_errno(linux_to_darwin_errno(err));
        return -1;
    }
    let mut ev = EpollEvent {
        events: EPOLLIN,
        data: u64::MAX,
    };
    if unsafe { epoll_ctl(epfd, EPOLL_CTL_ADD, wake_fd, &raw mut ev) } < 0 {
        let err = unsafe { *__errno_location() };
        unsafe {
            crate::close(wake_fd);
            crate::close(epfd);
        }
        crate::set_darwin_errno(linux_to_darwin_errno(err));
        return -1;
    }
    let state = Arc::new(Mutex::new(KqueueInner {
        epfd,
        wake_fd,
        fds: HashMap::new(),
        timers: HashMap::new(),
        users: HashMap::new(),
        mach_ports: HashMap::new(),
        vnodes: HashMap::new(),
    }));
    kqueues().lock().unwrap().insert(epfd, state);
    epfd
}

fn kevent64_internal(
    kq: c_int,
    changes: &[DarwinKevent64],
    eventlist: *mut DarwinKevent64,
    nevents: c_int,
    flags: u32,
    timeout: *const Timespec,
) -> c_int {
    let Some(state) = kqueues().lock().unwrap().get(&kq).cloned() else {
        crate::set_darwin_errno(DARWIN_EBADF);
        return -1;
    };

    let max_out = nevents.max(0) as usize;
    let mut emitted = 0usize;

    {
        let mut inner = state.lock().unwrap();
        inner.epfd = kq;
        for &ch in changes {
            let res = inner.apply_change(ch);
            let want_receipt = (ch.flags & EV_RECEIPT) != 0;
            if let Err(errno) = res {
                if emitted < max_out && !eventlist.is_null() {
                    let receipt = DarwinKevent64 {
                        ident: ch.ident,
                        filter: ch.filter,
                        flags: ch.flags | EV_ERROR,
                        fflags: ch.fflags,
                        data: errno as i64,
                        udata: ch.udata,
                        ext: ch.ext,
                    };
                    unsafe { *eventlist.add(emitted) = receipt };
                    emitted += 1;
                }
            } else if want_receipt && emitted < max_out && !eventlist.is_null() {
                let receipt = DarwinKevent64 {
                    ident: ch.ident,
                    filter: ch.filter,
                    flags: ch.flags | EV_ERROR,
                    fflags: ch.fflags,
                    data: 0,
                    udata: ch.udata,
                    ext: ch.ext,
                };
                unsafe { *eventlist.add(emitted) = receipt };
                emitted += 1;
            }
        }
    }

    if emitted > 0 || max_out == 0 || eventlist.is_null() {
        return emitted as c_int;
    }

    let deadline = if (flags & KEVENT_FLAG_IMMEDIATE) != 0 {
        Some(Instant::now())
    } else if !timeout.is_null() {
        let ts = unsafe { *timeout };
        if ts.tv_sec < 0 || ts.tv_nsec < 0 {
            crate::set_darwin_errno(DARWIN_EINVAL);
            return -1;
        }
        Some(
            Instant::now()
                + Duration::from_secs(ts.tv_sec as u64)
                + Duration::from_nanos(ts.tv_nsec as u64),
        )
    } else {
        None
    };

    let mut ep_events = vec![EpollEvent::default(); max_out.min(64).max(1)];

    loop {
        // 1. Collect immediate in-process events (EVFILT_USER, expired EVFILT_TIMER, pending EVFILT_MACHPORT)
        let mut pending_mach: Vec<(u32, DarwinKevent64)> = Vec::new();
        let (epfd, next_timer_wait_ms) = {
            let mut inner = state.lock().unwrap();
            inner.drain_wake();

            let mut user_remove = Vec::new();
            for (&ident, u) in &mut inner.users {
                if emitted >= max_out {
                    break;
                }
                if u.enabled && u.triggered {
                    let mut out = u.kev;
                    out.flags &= !(EV_ADD | EV_ENABLE | EV_DISABLE);
                    unsafe { *eventlist.add(emitted) = out };
                    emitted += 1;
                    if (u.kev.flags & EV_CLEAR) != 0 {
                        u.kev.fflags = 0;
                    }
                    u.triggered = false;
                    if (u.kev.flags & EV_ONESHOT) != 0 {
                        user_remove.push(ident);
                    } else if (u.kev.flags & EV_DISPATCH) != 0 {
                        u.enabled = false;
                    }
                }
            }
            for id in user_remove {
                inner.users.remove(&id);
            }

            let mut vnode_remove = Vec::new();
            let mut ino_buf = [0u8; 1024];
            for (&ident, v) in &mut inner.vnodes {
                if emitted >= max_out {
                    break;
                }
                if !v.enabled || v.inotify_fd < 0 {
                    continue;
                }
                let n = unsafe {
                    crate::read(
                        v.inotify_fd,
                        ino_buf.as_mut_ptr() as *mut c_void,
                        ino_buf.len(),
                    )
                };
                if n <= 0 {
                    continue;
                }
                let n = n as usize;
                let mut notes = 0u32;
                let mut off = 0usize;
                let hdr_sz = core::mem::size_of::<InotifyEvent>();
                while off + hdr_sz <= n {
                    let ev = unsafe { *(ino_buf.as_ptr().add(off) as *const InotifyEvent) };
                    if (ev.mask & (IN_MODIFY | IN_CLOSE_WRITE)) != 0 {
                        notes |= NOTE_WRITE;
                    }
                    if (ev.mask & IN_DELETE_SELF) != 0 {
                        notes |= NOTE_DELETE;
                    }
                    if (ev.mask & IN_MOVE_SELF) != 0 {
                        notes |= NOTE_RENAME;
                    }
                    if (ev.mask & IN_ATTRIB) != 0 {
                        notes |= NOTE_ATTRIB;
                        // On Linux, unlinking an open file drops st_nlink to 0 and emits IN_ATTRIB
                        // (IN_DELETE_SELF only fires once the last open fd is closed).
                        let mut st: darwin_abi::stat::LinuxStatX86_64 = unsafe { core::mem::zeroed() };
                        if unsafe {
                            darwin_sys::linux::raw_syscall2(
                                darwin_sys::linux::NR_FSTAT,
                                ident as u64,
                                (&raw mut st) as u64,
                            )
                        } == 0 && st.st_nlink == 0 {
                            notes |= NOTE_DELETE;
                        }
                    }
                    off = (off + hdr_sz + ev.len as usize).min(n);
                }
                let matched = if v.kev.fflags != 0 {
                    notes & v.kev.fflags
                } else {
                    notes
                };
                if matched != 0 {
                    let mut out = v.kev;
                    out.flags &= !(EV_ADD | EV_ENABLE | EV_DISABLE);
                    out.fflags = matched;
                    unsafe { *eventlist.add(emitted) = out };
                    emitted += 1;
                    if (v.kev.flags & EV_ONESHOT) != 0 {
                        vnode_remove.push(ident);
                    } else if (v.kev.flags & EV_DISPATCH) != 0 {
                        v.enabled = false;
                    }
                }
            }
            for id in vnode_remove {
                if let Some(v) = inner.vnodes.remove(&id) {
                    if v.inotify_fd >= 0 {
                        let _ = unsafe {
                            epoll_ctl(inner.epfd, EPOLL_CTL_DEL, v.inotify_fd, core::ptr::null_mut())
                        };
                        unsafe { crate::close(v.inotify_fd) };
                    }
                }
            }

            let now = Instant::now();
            let mut timer_remove = Vec::new();
            let mut earliest_timer: Option<Instant> = None;
            for (&ident, t) in &mut inner.timers {
                if !t.enabled {
                    continue;
                }
                if now >= t.next_fire {
                    if emitted < max_out {
                        let mut out = t.kev;
                        out.data = 1;
                        unsafe { *eventlist.add(emitted) = out };
                        emitted += 1;
                        if (t.kev.flags & EV_ONESHOT) != 0 {
                            timer_remove.push(ident);
                        } else if (t.kev.flags & EV_DISPATCH) != 0 {
                            t.enabled = false;
                        } else if t.period.is_zero() {
                            timer_remove.push(ident);
                        } else {
                            t.next_fire = now + t.period;
                        }
                    }
                }
                if !timer_remove.contains(&ident) && t.enabled {
                    earliest_timer = Some(match earliest_timer {
                        Some(prev) => prev.min(t.next_fire),
                        None => t.next_fire,
                    });
                }
            }
            for id in timer_remove {
                inner.timers.remove(&id);
            }

            // Snapshot enabled mach ports that have pending messages
            let mut mp_remove = Vec::new();
            for (&port, mp) in &mut inner.mach_ports {
                if pending_mach.len() + emitted >= max_out {
                    break;
                }
                if mp.enabled && mach::port_has_pending_msg(port) {
                    pending_mach.push((port, mp.kev));
                    if (mp.kev.flags & EV_ONESHOT) != 0 {
                        mp_remove.push(port);
                    } else if (mp.kev.flags & EV_DISPATCH) != 0 {
                        mp.enabled = false;
                    }
                }
            }
            for p in mp_remove {
                mach::unregister_port_wake_fd(p, inner.wake_fd);
                inner.mach_ports.remove(&p);
            }

            let timer_ms = earliest_timer.map(|et| {
                let d = et.saturating_duration_since(now);
                d.as_millis().min(i32::MAX as u128) as c_int
            });
            (inner.epfd, timer_ms)
        };

        // Deliver Mach port events outside `inner` lock (and outside `mach` lock)
        for (port, kev) in pending_mach {
            if emitted >= max_out {
                break;
            }
            let mut out = kev;
            if (kev.fflags & mach::MACH_RCV_MSG) != 0 && kev.ext[0] != 0 && kev.ext[1] != 0 {
                let rc = mach::darwin_mach_msg(
                    kev.ext[0] as *mut c_void,
                    kev.fflags,
                    0,
                    kev.ext[1] as u32,
                    port,
                    0,
                    0,
                );
                out.fflags = rc as u32;
                if rc == mach::MACH_RCV_TOO_LARGE {
                    let hdr = unsafe {
                        core::ptr::read_unaligned(kev.ext[0] as *const mach::MachMsgHeader)
                    };
                    out.data = hdr.msgh_size as i64;
                    out.ext[1] = hdr.msgh_size as u64;
                } else {
                    out.data = 0;
                }
            } else {
                out.fflags = 0;
                out.data = 0;
            }
            unsafe { *eventlist.add(emitted) = out };
            emitted += 1;
        }

        if emitted > 0 {
            return emitted as c_int;
        }

        // Compute epoll_wait timeout
        let wait_ms = match (deadline, next_timer_wait_ms) {
            (Some(dl), Some(tm)) => {
                let rem = dl.saturating_duration_since(Instant::now());
                (rem.as_millis().min(i32::MAX as u128) as c_int).min(tm)
            }
            (Some(dl), None) => {
                let rem = dl.saturating_duration_since(Instant::now());
                rem.as_millis().min(i32::MAX as u128) as c_int
            }
            (None, Some(tm)) => tm,
            (None, None) => -1,
        };

        if let Some(dl) = deadline {
            if Instant::now() >= dl && wait_ms == 0 {
                // One non-blocking poll before returning 0
                let n = unsafe { epoll_wait(epfd, ep_events.as_mut_ptr(), ep_events.len() as c_int, 0) };
                if n <= 0 {
                    return 0;
                }
                emitted = process_epoll_events(&state, &ep_events[..n as usize], eventlist, max_out);
                return emitted as c_int;
            }
        }

        let n = unsafe {
            epoll_wait(
                epfd,
                ep_events.as_mut_ptr(),
                ep_events.len() as c_int,
                wait_ms,
            )
        };
        if n < 0 {
            let err = unsafe { *__errno_location() };
            if err == 4 {
                // EINTR: loop and re-check
                continue;
            }
            crate::set_darwin_errno(linux_to_darwin_errno(err));
            return -1;
        }
        if n == 0 {
            if let Some(dl) = deadline {
                if Instant::now() >= dl {
                    return 0;
                }
            }
            continue;
        }

        emitted = process_epoll_events(&state, &ep_events[..n as usize], eventlist, max_out);
        if emitted > 0 {
            return emitted as c_int;
        }
        // Only wake_fd fired (for machport/user); loop back to step 1 to emit them!
    }
}

fn process_epoll_events(
    state: &Arc<Mutex<KqueueInner>>,
    ep_events: &[EpollEvent],
    eventlist: *mut DarwinKevent64,
    max_out: usize,
) -> usize {
    let mut inner = state.lock().unwrap();
    let mut emitted = 0usize;
    let mut sync_fds = Vec::new();

    for ev in ep_events {
        if ev.data == u64::MAX {
            inner.drain_wake();
            continue;
        }
        if (ev.data & VNODE_EPOLL_TAG) != 0 {
            continue;
        }
        let fd = ev.data as c_int;
        let ev_flags = ev.events;
        let mut eof_flag = 0u16;
        if (ev_flags & (EPOLLHUP | EPOLLRDHUP | EPOLLERR)) != 0 {
            eof_flag = EV_EOF;
        }

        if let Some(reg) = inner.fds.get_mut(&fd) {
            if (ev_flags & (EPOLLIN | EPOLLHUP | EPOLLRDHUP | EPOLLERR)) != 0 {
                if let Some(k) = reg.read {
                    if reg.read_enabled && emitted < max_out {
                        let mut out = k;
                        out.flags |= eof_flag;
                        let mut avail: c_int = 0;
                        const FIONREAD: u64 = 0x541B;
                        let ioctl_rc = unsafe {
                            darwin_sys::linux::raw_syscall3(
                                16, // SYS_ioctl on Linux x86_64
                                fd as u64,
                                FIONREAD,
                                (&raw mut avail) as u64,
                            )
                        };
                        out.data = if ioctl_rc == 0 && avail > 0 {
                            avail as i64
                        } else if eof_flag != 0 {
                            0
                        } else {
                            1
                        };
                        unsafe { *eventlist.add(emitted) = out };
                        emitted += 1;
                        if (k.flags & EV_ONESHOT) != 0 {
                            reg.read = None;
                            reg.read_enabled = false;
                            sync_fds.push(fd);
                        } else if (k.flags & EV_DISPATCH) != 0 {
                            reg.read_enabled = false;
                            sync_fds.push(fd);
                        }
                    }
                }
            }
            if (ev_flags & (EPOLLOUT | EPOLLERR)) != 0 {
                if let Some(k) = reg.write {
                    if reg.write_enabled && emitted < max_out {
                        let mut out = k;
                        out.flags |= eof_flag;
                        out.data = 4096;
                        unsafe { *eventlist.add(emitted) = out };
                        emitted += 1;
                        if (k.flags & EV_ONESHOT) != 0 {
                            reg.write = None;
                            reg.write_enabled = false;
                            sync_fds.push(fd);
                        } else if (k.flags & EV_DISPATCH) != 0 {
                            reg.write_enabled = false;
                            sync_fds.push(fd);
                        }
                    }
                }
            }
        }
    }

    for fd in sync_fds {
        let _ = inner.sync_epoll_fd(fd);
    }
    emitted
}

pub extern "C" fn darwin_kevent(
    kq: c_int,
    changelist: *const DarwinKevent,
    nchanges: c_int,
    eventlist: *mut DarwinKevent,
    nevents: c_int,
    timeout: *const Timespec,
) -> c_int {
    let changes: Vec<DarwinKevent64> = if !changelist.is_null() && nchanges > 0 {
        let slice = unsafe { core::slice::from_raw_parts(changelist, nchanges as usize) };
        slice.iter().copied().map(DarwinKevent64::from).collect()
    } else {
        Vec::new()
    };

    if eventlist.is_null() || nevents <= 0 {
        return kevent64_internal(kq, &changes, core::ptr::null_mut(), 0, 0, timeout);
    }

    let mut out64 = vec![DarwinKevent64::default(); nevents as usize];
    let rc = kevent64_internal(kq, &changes, out64.as_mut_ptr(), nevents, 0, timeout);
    if rc > 0 {
        for i in 0..(rc as usize) {
            unsafe { *eventlist.add(i) = DarwinKevent::from(out64[i]) };
        }
    }
    rc
}

pub extern "C" fn darwin_kevent64(
    kq: c_int,
    changelist: *const DarwinKevent64,
    nchanges: c_int,
    eventlist: *mut DarwinKevent64,
    nevents: c_int,
    flags: u32,
    timeout: *const Timespec,
) -> c_int {
    let changes = if !changelist.is_null() && nchanges > 0 {
        unsafe { core::slice::from_raw_parts(changelist, nchanges as usize) }
    } else {
        &[]
    };
    kevent64_internal(kq, changes, eventlist, nevents, flags, timeout)
}

pub extern "C" fn darwin_kevent_qos(
    kq: c_int,
    changelist: *const DarwinKevent64,
    nchanges: c_int,
    eventlist: *mut DarwinKevent64,
    nevents: c_int,
    _data_out: *mut c_void,
    _data_available: *mut usize,
    flags: u32,
) -> c_int {
    darwin_kevent64(
        kq,
        changelist,
        nchanges,
        eventlist,
        nevents,
        flags,
        core::ptr::null(),
    )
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

    reg!("_kqueue", darwin_kqueue);
    reg!("_kevent", darwin_kevent);
    reg!("_kevent64", darwin_kevent64);
    reg!("_kevent_qos", darwin_kevent_qos);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kevent_struct_sizes_match_darwin_abi() {
        assert_eq!(core::mem::size_of::<DarwinKevent>(), 32);
        assert_eq!(core::mem::size_of::<DarwinKevent64>(), 48);
    }

    #[test]
    fn kqueue_evfilt_read_user_and_timer() {
        let kq = darwin_kqueue();
        assert!(kq >= 0);

        // EVFILT_READ on pipe
        let mut fds = [-1i32; 2];
        assert_eq!(unsafe { crate::pipe(fds.as_mut_ptr()) }, 0);
        let ch_read = DarwinKevent {
            ident: fds[0] as u64,
            filter: EVFILT_READ,
            flags: EV_ADD | EV_ENABLE,
            fflags: 0,
            data: 0,
            udata: 0x1111,
        };
        assert_eq!(
            darwin_kevent(kq, &raw const ch_read, 1, core::ptr::null_mut(), 0, core::ptr::null()),
            0
        );
        let msg = b"ping";
        assert_eq!(
            unsafe { crate::write(fds[1], msg.as_ptr() as *const c_void, msg.len()) },
            4
        );
        let mut out = DarwinKevent::default();
        let ts = Timespec {
            tv_sec: 1,
            tv_nsec: 0,
        };
        assert_eq!(
            darwin_kevent(kq, core::ptr::null(), 0, &raw mut out, 1, &raw const ts),
            1
        );
        assert_eq!(out.ident, fds[0] as u64);
        assert_eq!(out.filter, EVFILT_READ);
        assert_eq!(out.udata, 0x1111);

        let del_read = DarwinKevent {
            flags: EV_DELETE,
            ..ch_read
        };
        assert_eq!(
            darwin_kevent(kq, &raw const del_read, 1, core::ptr::null_mut(), 0, core::ptr::null()),
            0
        );
        unsafe {
            crate::close(fds[0]);
            crate::close(fds[1]);
        }

        // EVFILT_USER with NOTE_TRIGGER
        let user_add = DarwinKevent {
            ident: 77,
            filter: EVFILT_USER,
            flags: EV_ADD | EV_CLEAR,
            fflags: 0,
            data: 0,
            udata: 0x2222,
        };
        let user_trig = DarwinKevent {
            ident: 77,
            filter: EVFILT_USER,
            flags: 0,
            fflags: NOTE_TRIGGER | NOTE_FFCOPY | 0x42,
            data: 0,
            udata: 0x2222,
        };
        let changes = [user_add, user_trig];
        let mut uout = DarwinKevent::default();
        assert_eq!(
            darwin_kevent(kq, changes.as_ptr(), 2, &raw mut uout, 1, &raw const ts),
            1
        );
        assert_eq!(uout.filter, EVFILT_USER);
        assert_eq!(uout.ident, 77);
        assert_eq!(uout.fflags, 0x42);

        // EVFILT_TIMER
        let timer_add = DarwinKevent {
            ident: 99,
            filter: EVFILT_TIMER,
            flags: EV_ADD | EV_ONESHOT,
            fflags: 0,
            data: 10, // 10 ms
            udata: 0x3333,
        };
        let mut tout = DarwinKevent::default();
        assert_eq!(
            darwin_kevent(kq, &raw const timer_add, 1, &raw mut tout, 1, &raw const ts),
            1
        );
        assert_eq!(tout.filter, EVFILT_TIMER);
        assert_eq!(tout.ident, 99);
        assert_eq!(tout.udata, 0x3333);

        on_fd_closed(kq);
        unsafe { crate::close(kq) };
    }

    #[test]
    fn kqueue_evfilt_machport_wakes_and_receives_inline() {
        let kq = darwin_kqueue();
        assert!(kq >= 0);

        let mut port = 0u32;
        assert_eq!(
            mach::darwin_mach_port_allocate(
                darwin_sys::mach::MACH_TASK_SELF_PORT,
                mach::MACH_PORT_RIGHT_RECEIVE,
                &raw mut port
            ),
            mach::KERN_SUCCESS
        );

        let mut rcv_buf = [0u8; 128];
        let mp_ch = DarwinKevent64 {
            ident: port as u64,
            filter: EVFILT_MACHPORT,
            flags: EV_ADD | EV_ENABLE,
            fflags: mach::MACH_RCV_MSG,
            data: 0,
            udata: 0x4444,
            ext: [rcv_buf.as_mut_ptr() as u64, rcv_buf.len() as u64],
        };
        assert_eq!(
            darwin_kevent64(kq, &raw const mp_ch, 1, core::ptr::null_mut(), 0, 0, core::ptr::null()),
            0
        );

        // Send a Mach message from a background thread
        let sender = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(10));
            let mut hdr = mach::MachMsgHeader {
                msgh_bits: mach::MACH_MSG_TYPE_MAKE_SEND,
                msgh_size: core::mem::size_of::<mach::MachMsgHeader>() as u32,
                msgh_remote_port: port,
                msgh_local_port: 0,
                msgh_voucher_port: 0,
                msgh_id: 9876,
            };
            assert_eq!(
                mach::darwin_mach_msg(
                    (&raw mut hdr) as *mut c_void,
                    mach::MACH_SEND_MSG,
                    hdr.msgh_size,
                    0,
                    0,
                    0,
                    0
                ),
                mach::MACH_MSG_SUCCESS
            );
        });

        let mut out = DarwinKevent64::default();
        let ts = Timespec {
            tv_sec: 2,
            tv_nsec: 0,
        };
        assert_eq!(
            darwin_kevent64(kq, core::ptr::null(), 0, &raw mut out, 1, 0, &raw const ts),
            1
        );
        assert_eq!(out.filter, EVFILT_MACHPORT);
        assert_eq!(out.ident, port as u64);
        assert_eq!(out.fflags, 0);
        let received =
            unsafe { core::ptr::read_unaligned(rcv_buf.as_ptr() as *const mach::MachMsgHeader) };
        assert_eq!(received.msgh_id, 9876);

        sender.join().unwrap();
        on_fd_closed(kq);
        unsafe { crate::close(kq) };
        mach::darwin_mach_port_destroy(darwin_sys::mach::MACH_TASK_SELF_PORT, port);
    }

    #[test]
    fn kqueue_dup_and_fcntl_dupfd_cloexec_preserves_state_after_closing_original() {
        darwin_sys::set_fd_lifecycle_hooks(on_fd_duped, on_fd_closed);

        let kq = darwin_kqueue();
        assert!(kq >= 0);

        let user_add = DarwinKevent {
            ident: 101,
            filter: EVFILT_USER,
            flags: EV_ADD | EV_CLEAR,
            fflags: 0,
            data: 0,
            udata: 0x5555,
        };
        assert_eq!(
            darwin_kevent(
                kq,
                &raw const user_add,
                1,
                core::ptr::null_mut(),
                0,
                core::ptr::null()
            ),
            0
        );

        let dup_kq = crate::sys::darwin_fcntl(kq, darwin_abi::flags::DARWIN_F_DUPFD_CLOEXEC, 3);
        assert!(dup_kq >= 3 && dup_kq != kq);
        assert_eq!(crate::sys::darwin_close(kq), 0);

        // Trigger and receive EVFILT_USER on the duplicated fd after original was closed.
        let user_trig = DarwinKevent {
            ident: 101,
            filter: EVFILT_USER,
            flags: 0,
            fflags: NOTE_TRIGGER | NOTE_FFCOPY | 0x99,
            data: 0,
            udata: 0x5555,
        };
        let mut out = DarwinKevent::default();
        let ts = Timespec {
            tv_sec: 1,
            tv_nsec: 0,
        };
        assert_eq!(
            darwin_kevent(
                dup_kq,
                &raw const user_trig,
                1,
                &raw mut out,
                1,
                &raw const ts
            ),
            1
        );
        assert_eq!(out.filter, EVFILT_USER);
        assert_eq!(out.ident, 101);
        assert_eq!(out.fflags, 0x99);
        assert_eq!(out.udata, 0x5555);

        // Also check dup() and self-dup2()
        let dup_kq2 = crate::sys::darwin_dup(dup_kq);
        assert!(dup_kq2 >= 0 && dup_kq2 != dup_kq);
        assert_eq!(crate::sys::darwin_dup2(dup_kq2, dup_kq2), dup_kq2);
        assert_eq!(crate::sys::darwin_close(dup_kq), 0);
        assert_eq!(
            darwin_kevent(
                dup_kq2,
                &raw const user_trig,
                1,
                &raw mut out,
                1,
                &raw const ts
            ),
            1
        );
        assert_eq!(out.ident, 101);

        assert_eq!(crate::sys::darwin_close(dup_kq2), 0);
        assert_eq!(
            darwin_kevent(
                dup_kq2,
                core::ptr::null(),
                0,
                &raw mut out,
                1,
                &raw const ts
            ),
            -1
        );
    }
}
