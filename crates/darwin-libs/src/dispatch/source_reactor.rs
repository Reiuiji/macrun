use super::*;

// ============================================================================
// `dispatch_source_*` & Epoll Reactor
// ============================================================================

pub(super) struct Reactor {
    pub(super) epfd: c_int,
    pub(super) sources: Mutex<HashMap<c_int, usize>>,
}

pub(super) static REACTOR: OnceLock<Reactor> = OnceLock::new();

pub(super) fn get_reactor() -> &'static Reactor {
    REACTOR.get_or_init(|| {
        let epfd = unsafe { epoll_create1(EPOLL_CLOEXEC) };
        if epfd >= 0 {
            let _ = std::thread::Builder::new()
                .name("macrun-gcd-reactor".to_string())
                .spawn(reactor_loop);
        }
        Reactor {
            epfd,
            sources: Mutex::new(HashMap::new()),
        }
    })
}

pub(super) fn drain_fd_u64(fd: c_int) -> u64 {
    let mut val = 0u64;
    loop {
        let n = unsafe { read(fd, (&raw mut val) as *mut c_void, 8) };
        if n == 8 {
            return val;
        }
        break;
    }
    0
}

pub(super) fn reactor_loop() {
    let _alt_stack = crate::GuestAltStackGuard::install_if_needed();
    let reactor = get_reactor();
    let epfd = reactor.epfd;
    if epfd < 0 {
        return;
    }
    let mut events = [EpollEvent::default(); 64];
    loop {
        let n = unsafe { epoll_wait(epfd, events.as_mut_ptr(), 64, -1) };
        if n < 0 {
            continue;
        }
        for ev in &events[..n as usize] {
            let fd = ev.data as c_int;
            let src_ptr = {
                let map = reactor.sources.lock().unwrap();
                match map.get(&fd).copied() {
                    Some(ptr) => {
                        dispatch_retain(ptr as *mut c_void);
                        ptr
                    }
                    None => continue,
                }
            };

            let Some(src) = (unsafe { as_dispatch_source(src_ptr as *const c_void) }) else {
                dispatch_release(src_ptr as *mut c_void);
                continue;
            };

            let canceled = src.canceled.load(Ordering::Acquire);
            let suspended = src.suspend_count.load(Ordering::Acquire) > 0;

            match src.source_kind {
                SourceKind::MachRecv => {
                    let _ = drain_fd_u64(fd);
                    if !canceled
                        && !suspended
                        && !src.in_flight.swap(true, Ordering::SeqCst)
                    {
                        dispatch_retain(src_ptr as *mut c_void);
                        let tq = src.target_queue.load(Ordering::Acquire);
                        enqueue_task(tq, QueuedTask::SourceEvent { source: src_ptr });
                    }
                }
                SourceKind::DataAdd => {
                    let _ = drain_fd_u64(fd);
                    if !canceled
                        && !suspended
                        && src.data.load(Ordering::Acquire) != 0
                        && !src.in_flight.swap(true, Ordering::SeqCst)
                    {
                        dispatch_retain(src_ptr as *mut c_void);
                        let tq = src.target_queue.load(Ordering::Acquire);
                        enqueue_task(tq, QueuedTask::SourceEvent { source: src_ptr });
                    }
                }
                SourceKind::Timer => {
                    let exp = drain_fd_u64(fd);
                    if exp > 0 && !canceled && !suspended {
                        src.data.fetch_add(exp as usize, Ordering::AcqRel);
                        if !src.in_flight.swap(true, Ordering::SeqCst) {
                            dispatch_retain(src_ptr as *mut c_void);
                            let tq = src.target_queue.load(Ordering::Acquire);
                            enqueue_task(tq, QueuedTask::SourceEvent { source: src_ptr });
                        }
                    }
                }
                SourceKind::Proc => {
                    {
                        let mut map = reactor.sources.lock().unwrap();
                        map.remove(&fd);
                    }
                    unsafe {
                        let _ = epoll_ctl(epfd, EPOLL_CTL_DEL, fd, core::ptr::null_mut());
                    }
                    let old_fd = src.reactor_fd.swap(-1, Ordering::AcqRel);
                    if old_fd >= 0 {
                        unsafe {
                            let _ = close(old_fd);
                        }
                    }
                    if !canceled && !suspended {
                        let exit_flag = if (src.mask & DISPATCH_PROC_EXIT) != 0 {
                            src.mask & DISPATCH_PROC_EXIT
                        } else {
                            DISPATCH_PROC_EXIT
                        };
                        src.data.store(exit_flag, Ordering::Release);
                        if !src.in_flight.swap(true, Ordering::SeqCst) {
                            dispatch_retain(src_ptr as *mut c_void);
                            let tq = src.target_queue.load(Ordering::Acquire);
                            enqueue_task(tq, QueuedTask::SourceEvent { source: src_ptr });
                        }
                    }
                }
                SourceKind::Read | SourceKind::Write => {
                    if !canceled && !suspended {
                        let avail = if src.source_kind == SourceKind::Read {
                            let mut bytes: c_int = 0;
                            let rc = unsafe { ioctl(fd, FIONREAD, &raw mut bytes) };
                            if rc == 0 && bytes > 0 {
                                bytes as usize
                            } else if (ev.events & (EPOLLHUP | EPOLLERR)) != 0 {
                                1
                            } else {
                                1
                            }
                        } else {
                            4096
                        };
                        src.data.store(avail, Ordering::Release);
                        if !src.in_flight.swap(true, Ordering::SeqCst) {
                            dispatch_retain(src_ptr as *mut c_void);
                            let tq = src.target_queue.load(Ordering::Acquire);
                            enqueue_task(tq, QueuedTask::SourceEvent { source: src_ptr });
                        }
                    }
                }
                SourceKind::Signal | SourceKind::Vnode | SourceKind::MemoryPressure => {}
            }

            dispatch_release(src_ptr as *mut c_void);
        }
    }
}

pub(super) fn ns_to_timespec(ns: u64) -> Timespec {
    Timespec {
        tv_sec: (ns / 1_000_000_000) as i64,
        tv_nsec: (ns % 1_000_000_000) as i64,
    }
}

pub(super) fn apply_timerfd_config(tfd: c_int, cfg: TimerConfig) {
    if tfd < 0 || !cfg.configured {
        return;
    }
    let it_value = if cfg.start == u64::MAX {
        Timespec::default()
    } else if cfg.start == 0 {
        Timespec {
            tv_sec: 0,
            tv_nsec: 1,
        }
    } else if cfg.start >= WALLTIME_THRESHOLD_NS {
        let mut now_rt = Timespec::default();
        unsafe { clock_gettime(CLOCK_REALTIME, &raw mut now_rt) };
        let now_ns = (now_rt.tv_sec.max(0) as u64)
            .saturating_mul(1_000_000_000)
            .saturating_add(now_rt.tv_nsec.max(0) as u64);
        let rel = cfg.start.saturating_sub(now_ns).max(1);
        ns_to_timespec(rel)
    } else {
        ns_to_timespec(cfg.start.max(1))
    };

    let it_interval = if cfg.interval == 0 || cfg.interval == u64::MAX || cfg.start == u64::MAX {
        Timespec::default()
    } else {
        ns_to_timespec(cfg.interval.max(1))
    };

    let its = ITimerSpec {
        it_interval,
        it_value,
    };
    unsafe {
        let _ = timerfd_settime(tfd, 0, &raw const its, core::ptr::null_mut());
    }
}

pub(super) fn rearm_timer_or_notify(src: &DispatchSource) {
    let tq = src.target_queue.load(Ordering::Acquire);
    if !src.in_flight.swap(true, Ordering::SeqCst) {
        dispatch_retain((src as *const DispatchSource) as *mut c_void);
        enqueue_task(
            tq,
            QueuedTask::SourceEvent {
                source: (src as *const DispatchSource) as usize,
            },
        );
    }
}

pub(super) fn rearm_rw_source(src: &DispatchSource) {
    let reactor = get_reactor();
    if reactor.epfd < 0 {
        return;
    }
    let fd = src.handle as c_int;
    if fd < 0 {
        return;
    }
    let ev_mask = if src.source_kind == SourceKind::Read {
        EPOLLIN | EPOLLONESHOT
    } else {
        EPOLLOUT | EPOLLONESHOT
    };
    let mut ev = EpollEvent {
        events: ev_mask,
        data: fd as u64,
    };
    unsafe {
        let _ = epoll_ctl(reactor.epfd, EPOLL_CTL_MOD, fd, &raw mut ev);
    }
}

pub(super) fn activate_source(src_ptr: usize) {
    let Some(src) = (unsafe { as_dispatch_source(src_ptr as *const c_void) }) else {
        return;
    };
    if src.canceled.load(Ordering::Acquire) {
        return;
    }

    if !src.registration_fired.swap(true, Ordering::AcqRel) {
        let has_reg = src.handlers.lock().unwrap().registration != Handler::None;
        if has_reg {
            dispatch_retain(src_ptr as *mut c_void);
            let tq = src.target_queue.load(Ordering::Acquire);
            enqueue_task(tq, QueuedTask::SourceRegistration { source: src_ptr });
        }
    }

    if src.reactor_active.swap(true, Ordering::AcqRel) {
        match src.source_kind {
            SourceKind::MachRecv => {
                if !src.in_flight.load(Ordering::Acquire)
                    && crate::mach::port_has_pending_msg(src.handle as u32)
                {
                    wake_eventfd(src.reactor_fd.load(Ordering::Acquire));
                }
            }
            SourceKind::DataAdd => {
                if !src.in_flight.load(Ordering::Acquire) && src.data.load(Ordering::Acquire) != 0 {
                    wake_eventfd(src.reactor_fd.load(Ordering::Acquire));
                }
            }
            SourceKind::Read | SourceKind::Write => {
                if !src.in_flight.load(Ordering::Acquire) {
                    rearm_rw_source(src);
                }
            }
            _ => {}
        }
        return;
    }

    dispatch_retain(src_ptr as *mut c_void);
    let reactor = get_reactor();

    match src.source_kind {
        SourceKind::MachRecv => {
            let efd = unsafe { eventfd(0, EFD_NONBLOCK | EFD_CLOEXEC) };
            if efd >= 0 {
                src.reactor_fd.store(efd, Ordering::Release);
                if reactor.epfd >= 0 {
                    {
                        reactor.sources.lock().unwrap().insert(efd, src_ptr);
                    }
                    let mut ev = EpollEvent {
                        events: EPOLLIN,
                        data: efd as u64,
                    };
                    unsafe {
                        let _ = epoll_ctl(reactor.epfd, EPOLL_CTL_ADD, efd, &raw mut ev);
                    }
                }
                let port = src.handle as u32;
                let _ = crate::mach::register_port_wake_fd(port, efd);
                if crate::mach::port_has_pending_msg(port) {
                    wake_eventfd(efd);
                }
            }
        }
        SourceKind::Proc => {
            let pid = src.handle as c_int;
            if pid <= 0 {
                return;
            }
            let raw = unsafe { raw_syscall2(NR_PIDFD_OPEN, pid as u64, 0) };
            match decode_linux_ret(raw) {
                Ok(fd_u64) => {
                    let pidfd = fd_u64 as c_int;
                    src.reactor_fd.store(pidfd, Ordering::Release);
                    if reactor.epfd >= 0 {
                        {
                            reactor.sources.lock().unwrap().insert(pidfd, src_ptr);
                        }
                        let mut ev = EpollEvent {
                            events: EPOLLIN,
                            data: pidfd as u64,
                        };
                        unsafe {
                            let _ = epoll_ctl(reactor.epfd, EPOLL_CTL_ADD, pidfd, &raw mut ev);
                        }
                    }
                }
                Err(err) => {
                    let is_dead = err == LINUX_ESRCH
                        || matches!(
                            decode_linux_ret(unsafe { raw_syscall2(NR_KILL, pid as u64, 0) }),
                            Err(LINUX_ESRCH)
                        );
                    if is_dead {
                        src.data.store(DISPATCH_PROC_EXIT, Ordering::Release);
                        if !src.in_flight.swap(true, Ordering::SeqCst) {
                            dispatch_retain(src_ptr as *mut c_void);
                            let tq = src.target_queue.load(Ordering::Acquire);
                            enqueue_task(tq, QueuedTask::SourceEvent { source: src_ptr });
                        }
                    }
                }
            }
        }
        SourceKind::Read | SourceKind::Write => {
            let fd = src.handle as c_int;
            if fd >= 0 && reactor.epfd >= 0 {
                {
                    reactor.sources.lock().unwrap().insert(fd, src_ptr);
                }
                let ev_mask = if src.source_kind == SourceKind::Read {
                    EPOLLIN | EPOLLONESHOT
                } else {
                    EPOLLOUT | EPOLLONESHOT
                };
                let mut ev = EpollEvent {
                    events: ev_mask,
                    data: fd as u64,
                };
                unsafe {
                    let _ = epoll_ctl(reactor.epfd, EPOLL_CTL_ADD, fd, &raw mut ev);
                }
            }
        }
        SourceKind::Timer => {
            let tfd = unsafe { timerfd_create(CLOCK_MONOTONIC, TFD_NONBLOCK | TFD_CLOEXEC) };
            if tfd >= 0 {
                src.reactor_fd.store(tfd, Ordering::Release);
                let cfg = *src.timer_cfg.lock().unwrap();
                apply_timerfd_config(tfd, cfg);
                if reactor.epfd >= 0 {
                    {
                        reactor.sources.lock().unwrap().insert(tfd, src_ptr);
                    }
                    let mut ev = EpollEvent {
                        events: EPOLLIN,
                        data: tfd as u64,
                    };
                    unsafe {
                        let _ = epoll_ctl(reactor.epfd, EPOLL_CTL_ADD, tfd, &raw mut ev);
                    }
                }
            }
        }
        SourceKind::DataAdd => {
            let efd = unsafe { eventfd(0, EFD_NONBLOCK | EFD_CLOEXEC) };
            if efd >= 0 {
                src.reactor_fd.store(efd, Ordering::Release);
                if reactor.epfd >= 0 {
                    {
                        reactor.sources.lock().unwrap().insert(efd, src_ptr);
                    }
                    let mut ev = EpollEvent {
                        events: EPOLLIN,
                        data: efd as u64,
                    };
                    unsafe {
                        let _ = epoll_ctl(reactor.epfd, EPOLL_CTL_ADD, efd, &raw mut ev);
                    }
                }
                if src.data.load(Ordering::Acquire) != 0 {
                    wake_eventfd(efd);
                }
            }
        }
        SourceKind::Signal | SourceKind::Vnode | SourceKind::MemoryPressure => {}
    }
}

pub extern "C" fn dispatch_source_create(
    source_type: *const c_void,
    handle: usize,
    mask: usize,
    queue: *mut c_void,
) -> *mut c_void {
    if source_type.is_null() {
        return core::ptr::null_mut();
    }
    let st_addr = source_type as usize;
    let source_kind = if st_addr == (&raw const DISPATCH_SOURCE_TYPE_MACH_RECV) as usize {
        SourceKind::MachRecv
    } else if st_addr == (&raw const DISPATCH_SOURCE_TYPE_PROC) as usize {
        SourceKind::Proc
    } else if st_addr == (&raw const DISPATCH_SOURCE_TYPE_TIMER) as usize {
        SourceKind::Timer
    } else if st_addr == (&raw const DISPATCH_SOURCE_TYPE_READ) as usize {
        SourceKind::Read
    } else if st_addr == (&raw const DISPATCH_SOURCE_TYPE_WRITE) as usize {
        SourceKind::Write
    } else if st_addr == (&raw const DISPATCH_SOURCE_TYPE_DATA_ADD) as usize {
        SourceKind::DataAdd
    } else if st_addr == (&raw const DISPATCH_SOURCE_TYPE_SIGNAL) as usize {
        SourceKind::Signal
    } else if st_addr == (&raw const DISPATCH_SOURCE_TYPE_VNODE) as usize {
        SourceKind::Vnode
    } else if st_addr == (&raw const DISPATCH_SOURCE_TYPE_MEMORYPRESSURE) as usize {
        SourceKind::MemoryPressure
    } else {
        SourceKind::DataAdd
    };

    let tq = effective_queue_ptr(queue);
    retain_queue_if_custom(tq);

    Box::into_raw(Box::new(DispatchSource {
        header: DispatchHeader::new(DispatchKind::Source),
        source_kind,
        handle,
        mask,
        target_queue: AtomicUsize::new(tq),
        suspend_count: AtomicIsize::new(1),
        canceled: AtomicBool::new(false),
        data: AtomicUsize::new(0),
        delivered_data: AtomicUsize::new(0),
        in_flight: AtomicBool::new(false),
        registration_fired: AtomicBool::new(false),
        cancel_dispatched: AtomicBool::new(false),
        reactor_active: AtomicBool::new(false),
        reactor_fd: AtomicI32::new(-1),
        handlers: Mutex::new(SourceHandlers {
            event: Handler::None,
            cancel: Handler::None,
            registration: Handler::None,
        }),
        timer_cfg: Mutex::new(TimerConfig::default()),
    })) as *mut c_void
}

pub(super) fn replace_handler(slot: &mut Handler, new_handler: Handler) {
    let old = *slot;
    *slot = new_handler;
    if let Handler::Block(b) = old {
        block_release(b as *mut c_void);
    }
}

pub extern "C" fn dispatch_source_set_event_handler(source: *mut c_void, block: *mut c_void) {
    let Some(src) = (unsafe { as_dispatch_source(source) }) else {
        return;
    };
    let h = if block.is_null() {
        Handler::None
    } else {
        Handler::Block(block_copy(block) as usize)
    };
    {
        let mut hs = src.handlers.lock().unwrap();
        replace_handler(&mut hs.event, h);
    }
    if h != Handler::None
        && src.reactor_active.load(Ordering::Acquire)
        && !src.canceled.load(Ordering::Acquire)
        && src.suspend_count.load(Ordering::Acquire) <= 0
        && !src.in_flight.load(Ordering::Acquire)
    {
        if src.source_kind == SourceKind::MachRecv
            && crate::mach::port_has_pending_msg(src.handle as u32)
        {
            wake_eventfd(src.reactor_fd.load(Ordering::Acquire));
        } else if src.source_kind == SourceKind::DataAdd && src.data.load(Ordering::Acquire) != 0 {
            wake_eventfd(src.reactor_fd.load(Ordering::Acquire));
        }
    }
}

pub extern "C" fn dispatch_source_set_event_handler_f(
    source: *mut c_void,
    handler: Option<extern "C" fn(*mut c_void)>,
) {
    let Some(src) = (unsafe { as_dispatch_source(source) }) else {
        return;
    };
    let h = handler
        .map(|f| Handler::Func(f as usize))
        .unwrap_or(Handler::None);
    {
        let mut hs = src.handlers.lock().unwrap();
        replace_handler(&mut hs.event, h);
    }
    if h != Handler::None
        && src.reactor_active.load(Ordering::Acquire)
        && !src.canceled.load(Ordering::Acquire)
        && src.suspend_count.load(Ordering::Acquire) <= 0
        && !src.in_flight.load(Ordering::Acquire)
    {
        if src.source_kind == SourceKind::MachRecv
            && crate::mach::port_has_pending_msg(src.handle as u32)
        {
            wake_eventfd(src.reactor_fd.load(Ordering::Acquire));
        } else if src.source_kind == SourceKind::DataAdd && src.data.load(Ordering::Acquire) != 0 {
            wake_eventfd(src.reactor_fd.load(Ordering::Acquire));
        }
    }
}

pub extern "C" fn dispatch_source_set_cancel_handler(source: *mut c_void, block: *mut c_void) {
    let Some(src) = (unsafe { as_dispatch_source(source) }) else {
        return;
    };
    let h = if block.is_null() {
        Handler::None
    } else {
        Handler::Block(block_copy(block) as usize)
    };
    let mut hs = src.handlers.lock().unwrap();
    replace_handler(&mut hs.cancel, h);
}

pub extern "C" fn dispatch_source_set_cancel_handler_f(
    source: *mut c_void,
    handler: Option<extern "C" fn(*mut c_void)>,
) {
    let Some(src) = (unsafe { as_dispatch_source(source) }) else {
        return;
    };
    let h = handler
        .map(|f| Handler::Func(f as usize))
        .unwrap_or(Handler::None);
    let mut hs = src.handlers.lock().unwrap();
    replace_handler(&mut hs.cancel, h);
}

pub extern "C" fn dispatch_source_set_registration_handler(
    source: *mut c_void,
    block: *mut c_void,
) {
    let Some(src) = (unsafe { as_dispatch_source(source) }) else {
        return;
    };
    let h = if block.is_null() {
        Handler::None
    } else {
        Handler::Block(block_copy(block) as usize)
    };
    let mut hs = src.handlers.lock().unwrap();
    replace_handler(&mut hs.registration, h);
}

pub extern "C" fn dispatch_source_set_registration_handler_f(
    source: *mut c_void,
    handler: Option<extern "C" fn(*mut c_void)>,
) {
    let Some(src) = (unsafe { as_dispatch_source(source) }) else {
        return;
    };
    let h = handler
        .map(|f| Handler::Func(f as usize))
        .unwrap_or(Handler::None);
    let mut hs = src.handlers.lock().unwrap();
    replace_handler(&mut hs.registration, h);
}

pub extern "C" fn dispatch_source_set_timer(
    source: *mut c_void,
    start: u64,
    interval: u64,
    _leeway: u64,
) {
    let Some(src) = (unsafe { as_dispatch_source(source) }) else {
        return;
    };
    if src.source_kind != SourceKind::Timer {
        return;
    }
    let cfg = TimerConfig {
        start,
        interval,
        configured: true,
    };
    *src.timer_cfg.lock().unwrap() = cfg;
    let tfd = src.reactor_fd.load(Ordering::Acquire);
    if tfd >= 0 {
        apply_timerfd_config(tfd, cfg);
    }
}

pub extern "C" fn dispatch_source_merge_data(source: *mut c_void, value: usize) {
    if value == 0 {
        return;
    }
    let Some(src) = (unsafe { as_dispatch_source(source) }) else {
        return;
    };
    if src.canceled.load(Ordering::Acquire) {
        return;
    }
    src.data.fetch_add(value, Ordering::AcqRel);
    if src.reactor_active.load(Ordering::Acquire) && src.suspend_count.load(Ordering::Acquire) <= 0
    {
        wake_eventfd(src.reactor_fd.load(Ordering::Acquire));
    }
}

pub extern "C" fn dispatch_source_cancel(source: *mut c_void) {
    let Some(src) = (unsafe { as_dispatch_source(source) }) else {
        return;
    };
    if src.canceled.swap(true, Ordering::AcqRel) {
        return;
    }

    let reactor = get_reactor();
    match src.source_kind {
        SourceKind::MachRecv => {
            let efd = src.reactor_fd.swap(-1, Ordering::AcqRel);
            if efd >= 0 {
                crate::mach::unregister_port_wake_fd(src.handle as u32, efd);
                {
                    reactor.sources.lock().unwrap().remove(&efd);
                }
                if reactor.epfd >= 0 {
                    unsafe {
                        let _ = epoll_ctl(reactor.epfd, EPOLL_CTL_DEL, efd, core::ptr::null_mut());
                    }
                }
                unsafe {
                    let _ = close(efd);
                }
            }
        }
        SourceKind::Proc | SourceKind::Timer | SourceKind::DataAdd => {
            let fd = src.reactor_fd.swap(-1, Ordering::AcqRel);
            if fd >= 0 {
                {
                    reactor.sources.lock().unwrap().remove(&fd);
                }
                if reactor.epfd >= 0 {
                    unsafe {
                        let _ = epoll_ctl(reactor.epfd, EPOLL_CTL_DEL, fd, core::ptr::null_mut());
                    }
                }
                unsafe {
                    let _ = close(fd);
                }
            }
        }
        SourceKind::Read | SourceKind::Write => {
            let fd = src.handle as c_int;
            if fd >= 0 {
                {
                    reactor.sources.lock().unwrap().remove(&fd);
                }
                if reactor.epfd >= 0 {
                    unsafe {
                        let _ = epoll_ctl(reactor.epfd, EPOLL_CTL_DEL, fd, core::ptr::null_mut());
                    }
                }
            }
        }
        SourceKind::Signal | SourceKind::Vnode | SourceKind::MemoryPressure => {}
    }

    if !src.cancel_dispatched.swap(true, Ordering::AcqRel) {
        let has_cancel = src.handlers.lock().unwrap().cancel != Handler::None;
        if has_cancel {
            dispatch_retain(source);
            let tq = src.target_queue.load(Ordering::Acquire);
            enqueue_task(
                tq,
                QueuedTask::SourceCancel {
                    source: source as usize,
                },
            );
        }
    }

    if src.reactor_active.swap(false, Ordering::AcqRel) {
        dispatch_release(source);
    }
}

pub extern "C" fn dispatch_source_testcancel(source: *const c_void) -> isize {
    if let Some(src) = unsafe { as_dispatch_source(source) } {
        if src.canceled.load(Ordering::Acquire) {
            1
        } else {
            0
        }
    } else {
        0
    }
}

pub extern "C" fn dispatch_source_get_handle(source: *const c_void) -> usize {
    if let Some(src) = unsafe { as_dispatch_source(source) } {
        src.handle
    } else {
        0
    }
}

pub extern "C" fn dispatch_source_get_data(source: *const c_void) -> usize {
    let Some(src) = (unsafe { as_dispatch_source(source) }) else {
        return 0;
    };
    match src.source_kind {
        SourceKind::DataAdd | SourceKind::Timer => src.delivered_data.load(Ordering::Acquire),
        _ => src.data.load(Ordering::Acquire),
    }
}

pub extern "C" fn dispatch_source_get_mask(source: *const c_void) -> usize {
    if let Some(src) = unsafe { as_dispatch_source(source) } {
        src.mask
    } else {
        0
    }
}

pub extern "C" fn dispatch_resume(obj: *mut c_void) {
    let Some(src) = (unsafe { as_dispatch_source(obj) }) else {
        return;
    };
    let mut transitioned_to_zero = false;
    let _ = src
        .suspend_count
        .try_update(Ordering::AcqRel, Ordering::Acquire, |v| {
            if v > 0 {
                if v == 1 {
                    transitioned_to_zero = true;
                }
                Some(v - 1)
            } else {
                None
            }
        });
    if transitioned_to_zero && !src.canceled.load(Ordering::Acquire) {
        activate_source(obj as usize);
    }
}

pub extern "C" fn dispatch_suspend(obj: *mut c_void) {
    if let Some(src) = unsafe { as_dispatch_source(obj) } {
        src.suspend_count.fetch_add(1, Ordering::AcqRel);
    }
}

pub extern "C" fn atexit_b(_block: *const c_void) -> c_int {
    0
}

// CommonCrypto RNG (`CCRandomGenerateBytes`)
pub extern "C" fn cc_random_generate_bytes(buf: *mut c_void, count: usize) -> c_int {
    if buf.is_null() || count == 0 {
        return 0;
    }
    let mut off = 0usize;
    while off < count {
        let ret = unsafe {
            darwin_sys::linux::raw_syscall3(
                darwin_sys::linux::NR_GETRANDOM,
                (buf as usize + off) as u64,
                (count - off) as u64,
                0,
            )
        };
        if ret <= 0 {
            return -1;
        }
        off += ret as usize;
    }
    0
}
