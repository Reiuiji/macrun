use super::*;

pub(super) static MAIN_THREAD_ID: OnceLock<ThreadId> = OnceLock::new();

pub fn set_main_thread() {
    let _ = MAIN_THREAD_ID.set(std::thread::current().id());
}

#[inline]
pub fn is_main_thread() -> bool {
    MAIN_THREAD_ID
        .get()
        .map_or(true, |&id| id == std::thread::current().id())
}

thread_local! {
    pub(super) static THREAD_RUNLOOP: Cell<usize> = const { Cell::new(0) };
}

pub extern "C" fn cf_run_loop_get_main() -> *mut c_void {
    (&raw const CF_MAIN_RUNLOOP_OBJ) as *mut c_void
}

pub extern "C" fn cf_run_loop_get_current() -> *mut c_void {
    if is_main_thread() {
        return cf_run_loop_get_main();
    }
    THREAD_RUNLOOP.with(|slot| {
        let existing = slot.get();
        if existing != 0 {
            return existing as *mut c_void;
        }
        let obj = Box::new(CfObject {
            isa: &raw const crate::objc::OBJC_CLASS_NSOBJECT,
            magic: CF_HEAP_MAGIC,
            kind: CfKind::RunLoop,
            refcount: AtomicUsize::new(1 << 30),
            payload: CfPayload::RunLoop,
        });
        let ptr = Box::into_raw(obj) as usize;
        slot.set(ptr);
        ptr as *mut c_void
    })
}

pub extern "C" fn cf_run_loop_noop() {}

pub extern "C" fn cf_run_loop_create_obj() -> *mut c_void {
    alloc_cf(CfKind::RunLoop, CfPayload::RunLoop)
}

#[repr(C)]
pub struct CfRunLoopSourceContext {
    pub(super) version: isize,
    pub(super) info: *mut c_void,
    pub(super) retain: *const c_void,
    pub(super) release: *const c_void,
    pub(super) copy_description: *const c_void,
    pub(super) equal: *const c_void,
    pub(super) hash: *const c_void,
    pub(super) schedule: *const c_void,
    pub(super) cancel: *const c_void,
    pub(super) perform: Option<extern "C" fn(*mut c_void)>,
}

#[repr(C)]
pub struct CfRunLoopTimerContext {
    pub version: isize,
    pub info: *mut c_void,
    pub retain: *const c_void,
    pub release: *const c_void,
    pub copy_description: *const c_void,
}

#[repr(C)]
pub struct CfRunLoopObserverContext {
    pub version: isize,
    pub info: *mut c_void,
    pub retain: *const c_void,
    pub release: *const c_void,
    pub copy_description: *const c_void,
}

pub(super) const K_CF_RUN_LOOP_ENTRY: usize = 1 << 0;
pub(super) const K_CF_RUN_LOOP_BEFORE_TIMERS: usize = 1 << 1;
pub(super) const K_CF_RUN_LOOP_BEFORE_SOURCES: usize = 1 << 2;
pub(super) const K_CF_RUN_LOOP_BEFORE_WAITING: usize = 1 << 5;
pub(super) const K_CF_RUN_LOOP_AFTER_WAITING: usize = 1 << 6;
pub(super) const K_CF_RUN_LOOP_EXIT: usize = 1 << 7;

pub(super) static RUNLOOP_SOURCES: Mutex<Vec<usize>> = Mutex::new(Vec::new());
pub(super) static RUNLOOP_TIMERS: Mutex<Vec<usize>> = Mutex::new(Vec::new());
pub(super) static RUNLOOP_OBSERVERS: Mutex<Vec<usize>> = Mutex::new(Vec::new());
pub(super) static RUNLOOP_SOCKETS: Mutex<Vec<usize>> = Mutex::new(Vec::new());

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct LinuxPollFd {
    pub(super) fd: c_int,
    pub(super) events: i16,
    pub(super) revents: i16,
}

#[repr(C)]
pub struct CfSocketContext {
    pub version: isize,
    pub info: *mut c_void,
    pub retain: *const c_void,
    pub release: *const c_void,
    pub copy_description: *const c_void,
}

unsafe extern "C" {
    pub(super) fn poll(fds: *mut c_void, nfds: c_ulong, timeout: c_int) -> c_int;
}

static RUNLOOP_SOURCE_CBS: crate::StateMap<usize, (usize, usize)> = crate::StateMap::new();

pub extern "C" fn cf_run_loop_source_create(
    _alloc: *const c_void,
    order: isize,
    ctx: *const CfRunLoopSourceContext,
) -> *mut c_void {
    let (info, perform, schedule, cancel) = if !ctx.is_null() {
        let c = unsafe { &*ctx };
        if c.version == 0 {
            (
                c.info as usize,
                c.perform.map(|f| f as usize).unwrap_or(0),
                c.schedule as usize,
                c.cancel as usize,
            )
        } else {
            (0, 0, 0, 0)
        }
    } else {
        (0, 0, 0, 0)
    };
    let ptr = alloc_cf(
        CfKind::RunLoop,
        CfPayload::RunLoopSource {
            info,
            perform,
            order,
            owner_rl: AtomicUsize::new(0),
            signaled: AtomicBool::new(false),
            valid: AtomicBool::new(true),
        },
    );
    if schedule != 0 || cancel != 0 {
        RUNLOOP_SOURCE_CBS.lock().insert(ptr as usize, (schedule, cancel));
    }
    if perform != 0 {
        RUNLOOP_SOURCES.lock().unwrap().push(ptr as usize);
    }
    ptr
}

pub extern "C" fn cf_run_loop_add_source(rl: *mut c_void, src: *mut c_void, mode: *const c_void) {
    if rl.is_null() {
        return;
    }
    let mut should_wake = false;
    let mut sched_call: Option<(usize, usize)> = None;
    if let Some(obj) = unsafe { as_cf_obj(src) } {
        match obj.payload {
            CfPayload::RunLoopSource { info, ref owner_rl, .. } => {
                owner_rl.store(rl as usize, Ordering::Release);
                should_wake = true;
                if let Some((sched, _)) = RUNLOOP_SOURCE_CBS.lock().get(&(src as usize)).copied() {
                    if sched != 0 {
                        sched_call = Some((sched, info));
                    }
                }
            }
            CfPayload::SocketSource { socket } => {
                if let Some(sobj) = unsafe { as_cf_obj(socket as *const c_void) } {
                    if let CfPayload::Socket { ref owner_rl, .. } = sobj.payload {
                        owner_rl.store(rl as usize, Ordering::Release);
                        should_wake = true;
                    }
                }
            }
            _ => {}
        }
    }
    if let Some((sched, info)) = sched_call {
        let f: extern "C" fn(*mut c_void, *mut c_void, *const c_void) =
            unsafe { core::mem::transmute(sched) };
        f(info as *mut c_void, rl, mode);
    }
    if should_wake {
        cf_run_loop_wake_up(rl);
    }
}

pub extern "C" fn cf_run_loop_remove_source(rl: *mut c_void, src: *mut c_void, mode: *const c_void) {
    let mut cancel_call: Option<(usize, usize)> = None;
    if let Some(obj) = unsafe { as_cf_obj(src) } {
        match obj.payload {
            CfPayload::RunLoopSource { info, ref owner_rl, .. } => {
                let _ = owner_rl.compare_exchange(
                    rl as usize,
                    0,
                    Ordering::AcqRel,
                    Ordering::Relaxed,
                );
                if let Some((_, cancel)) = RUNLOOP_SOURCE_CBS.lock().get(&(src as usize)).copied() {
                    if cancel != 0 {
                        cancel_call = Some((cancel, info));
                    }
                }
            }
            CfPayload::SocketSource { socket } => {
                if let Some(sobj) = unsafe { as_cf_obj(socket as *const c_void) } {
                    if let CfPayload::Socket { ref owner_rl, .. } = sobj.payload {
                        let _ = owner_rl.compare_exchange(
                            rl as usize,
                            0,
                            Ordering::AcqRel,
                            Ordering::Relaxed,
                        );
                    }
                }
            }
            _ => {}
        }
    }
    if let Some((cancel, info)) = cancel_call {
        let f: extern "C" fn(*mut c_void, *mut c_void, *const c_void) =
            unsafe { core::mem::transmute(cancel) };
        f(info as *mut c_void, rl, mode);
    }
}

pub extern "C" fn cf_run_loop_source_signal(src: *mut c_void) {
    let mut owner = 0usize;
    if let Some(obj) = unsafe { as_cf_obj(src) } {
        if let CfPayload::RunLoopSource {
            ref signaled,
            ref owner_rl,
            ..
        } = obj.payload
        {
            signaled.store(true, Ordering::Release);
            owner = owner_rl.load(Ordering::Acquire);
        }
    }
    if owner != 0 {
        cf_run_loop_wake_up(owner as *mut c_void);
    }
}

pub extern "C" fn cf_run_loop_source_invalidate(src: *mut c_void) {
    if let Some(obj) = unsafe { as_cf_obj(src) } {
        if let CfPayload::RunLoopSource { ref valid, .. } = obj.payload {
            valid.store(false, Ordering::Release);
        }
    }
}

pub extern "C" fn cf_run_loop_timer_create(
    _alloc: *const c_void,
    fire_date: f64,
    interval: f64,
    _flags: usize,
    _order: isize,
    callout: Option<extern "C" fn(*mut c_void, *mut c_void)>,
    ctx: *const CfRunLoopTimerContext,
) -> *mut c_void {
    let info = if !ctx.is_null() {
        let c = unsafe { &*ctx };
        if c.version == 0 { c.info as usize } else { 0 }
    } else {
        0
    };
    let callout_addr = callout.map(|f| f as usize).unwrap_or(0);
    let ptr = alloc_cf(
        CfKind::RunLoop,
        CfPayload::RunLoopTimer {
            info,
            callout: callout_addr,
            next_fire: Mutex::new(fire_date),
            interval,
            owner_rl: AtomicUsize::new(0),
            valid: AtomicBool::new(true),
        },
    );
    if callout_addr != 0 {
        RUNLOOP_TIMERS.lock().unwrap().push(ptr as usize);
    }
    ptr
}

extern "C" fn cf_run_loop_timer_block_trampoline(timer: *mut c_void, info: *mut c_void) {
    if info.is_null() {
        return;
    }
    let invoke = unsafe { *((info as usize + 16) as *const usize) };
    if invoke != 0 {
        let f: extern "C" fn(*mut c_void, *mut c_void) = unsafe { core::mem::transmute(invoke) };
        f(info, timer);
    }
}

pub extern "C" fn cf_run_loop_timer_create_with_handler(
    alloc: *const c_void,
    fire_date: f64,
    interval: f64,
    flags: usize,
    order: isize,
    block: *mut c_void,
) -> *mut c_void {
    let copied = if !block.is_null() {
        crate::dispatch::block_copy(block)
    } else {
        core::ptr::null_mut()
    };
    let ctx = CfRunLoopTimerContext {
        version: 0,
        info: copied,
        retain: core::ptr::null(),
        release: core::ptr::null(),
        copy_description: core::ptr::null(),
    };
    cf_run_loop_timer_create(
        alloc,
        fire_date,
        interval,
        flags,
        order,
        Some(cf_run_loop_timer_block_trampoline),
        &raw const ctx,
    )
}

pub extern "C" fn cf_run_loop_add_timer(rl: *mut c_void, timer: *mut c_void, _mode: *const c_void) {
    if rl.is_null() {
        return;
    }
    if let Some(obj) = unsafe { as_cf_obj(timer) } {
        if let CfPayload::RunLoopTimer { ref owner_rl, .. } = obj.payload {
            owner_rl.store(rl as usize, Ordering::Release);
        }
    }
    cf_run_loop_wake_up(rl);
}

pub extern "C" fn cf_run_loop_remove_timer(
    rl: *mut c_void,
    timer: *mut c_void,
    _mode: *const c_void,
) {
    if let Some(obj) = unsafe { as_cf_obj(timer) } {
        if let CfPayload::RunLoopTimer { ref owner_rl, .. } = obj.payload {
            let _ = owner_rl.compare_exchange(
                rl as usize,
                0,
                Ordering::AcqRel,
                Ordering::Relaxed,
            );
        }
    }
}

pub extern "C" fn cf_run_loop_timer_set_next_fire_date(timer: *mut c_void, fire_date: f64) {
    let mut owner = 0usize;
    if let Some(obj) = unsafe { as_cf_obj(timer) } {
        if let CfPayload::RunLoopTimer {
            ref next_fire,
            ref owner_rl,
            ..
        } = obj.payload
        {
            *next_fire.lock().unwrap() = fire_date;
            owner = owner_rl.load(Ordering::Acquire);
        }
    }
    if owner != 0 {
        cf_run_loop_wake_up(owner as *mut c_void);
    }
}

pub extern "C" fn cf_run_loop_timer_invalidate(timer: *mut c_void) {
    if let Some(obj) = unsafe { as_cf_obj(timer) } {
        if let CfPayload::RunLoopTimer { ref valid, .. } = obj.payload {
            valid.store(false, Ordering::Release);
        }
    }
}

pub extern "C" fn cf_run_loop_timer_get_interval(timer: *const c_void) -> f64 {
    if let Some(obj) = unsafe { as_cf_obj(timer) } {
        if let CfPayload::RunLoopTimer { interval, .. } = obj.payload {
            return interval;
        }
    }
    0.016
}

extern "C" fn cf_run_loop_observer_block_trampoline(
    observer: *mut c_void,
    activity: usize,
    info: *mut c_void,
) {
    if info.is_null() {
        return;
    }
    let invoke = unsafe { *((info as usize + 16) as *const usize) };
    if invoke != 0 {
        let f: extern "C" fn(*mut c_void, *mut c_void, usize) =
            unsafe { core::mem::transmute(invoke) };
        f(info, observer, activity);
    }
}

pub extern "C" fn cf_run_loop_observer_create_with_handler(
    alloc: *const c_void,
    activities: usize,
    repeats: u8,
    order: isize,
    block: *mut c_void,
) -> *mut c_void {
    let copied = if !block.is_null() {
        crate::dispatch::block_copy(block)
    } else {
        core::ptr::null_mut()
    };
    let ctx = CfRunLoopObserverContext {
        version: 0,
        info: copied,
        retain: core::ptr::null(),
        release: core::ptr::null(),
        copy_description: core::ptr::null(),
    };
    cf_run_loop_observer_create(
        alloc,
        activities,
        repeats,
        order,
        cf_run_loop_observer_block_trampoline as *const () as usize,
        &raw const ctx,
    )
}

pub extern "C" fn cf_run_loop_observer_create(
    _alloc: *const c_void,
    activities: usize,
    repeats: u8,
    order: isize,
    callout: usize,
    context: *const CfRunLoopObserverContext,
) -> *mut c_void {
    let (info, release_fn) = if !context.is_null() {
        let c = unsafe { &*context };
        if c.version == 0 {
            let mut info_val = c.info as usize;
            if !c.retain.is_null() && info_val != 0 {
                let retain_fn: extern "C" fn(*const c_void) -> *const c_void =
                    unsafe { core::mem::transmute(c.retain) };
                info_val = retain_fn(c.info as *const c_void) as usize;
            }
            (info_val, c.release as usize)
        } else {
            (0, 0)
        }
    } else {
        (0, 0)
    };
    let ptr = alloc_cf(
        CfKind::RunLoop,
        CfPayload::RunLoopObserver {
            activities,
            repeats: repeats != 0,
            order,
            callout,
            info,
            release_fn,
            info_released: AtomicBool::new(false),
            owner_rl: AtomicUsize::new(0),
            valid: AtomicBool::new(true),
        },
    );
    RUNLOOP_OBSERVERS.lock().unwrap().push(ptr as usize);
    ptr
}

pub extern "C" fn cf_run_loop_add_observer(
    rl: *mut c_void,
    observer: *mut c_void,
    _mode: *const c_void,
) {
    if rl.is_null() {
        return;
    }
    if let Some(obj) = unsafe { as_cf_obj(observer) } {
        if let CfPayload::RunLoopObserver {
            ref owner_rl,
            ref valid,
            ..
        } = obj.payload
        {
            if valid.load(Ordering::Acquire) {
                owner_rl.store(rl as usize, Ordering::Release);
            }
        }
    }
}

pub extern "C" fn cf_run_loop_remove_observer(
    rl: *mut c_void,
    observer: *mut c_void,
    _mode: *const c_void,
) {
    if let Some(obj) = unsafe { as_cf_obj(observer) } {
        if let CfPayload::RunLoopObserver { ref owner_rl, .. } = obj.payload {
            let _ = owner_rl.compare_exchange(
                rl as usize,
                0,
                Ordering::AcqRel,
                Ordering::Relaxed,
            );
        }
    }
}

pub extern "C" fn cf_run_loop_contains_observer(
    rl: *const c_void,
    observer: *const c_void,
    _mode: *const c_void,
) -> u8 {
    if rl.is_null() {
        return 0;
    }
    if let Some(obj) = unsafe { as_cf_obj(observer) } {
        if let CfPayload::RunLoopObserver {
            ref owner_rl,
            ref valid,
            ..
        } = obj.payload
        {
            if valid.load(Ordering::Acquire) && owner_rl.load(Ordering::Acquire) == rl as usize {
                return 1;
            }
        }
    }
    0
}

pub extern "C" fn cf_run_loop_observer_invalidate(observer: *mut c_void) {
    let mut rel_pair: Option<(usize, usize)> = None;
    if let Some(obj) = unsafe { as_cf_obj(observer) } {
        if let CfPayload::RunLoopObserver {
            ref valid,
            ref owner_rl,
            info,
            release_fn,
            ref info_released,
            ..
        } = obj.payload
        {
            valid.store(false, Ordering::Release);
            owner_rl.store(0, Ordering::Release);
            if release_fn != 0 && info != 0 && !info_released.swap(true, Ordering::AcqRel) {
                rel_pair = Some((release_fn, info));
            }
        }
    }
    RUNLOOP_OBSERVERS
        .lock()
        .unwrap()
        .retain(|&p| p != observer as usize);
    if let Some((release_fn, info)) = rel_pair {
        let rel: extern "C" fn(*const c_void) = unsafe { core::mem::transmute(release_fn) };
        rel(info as *const c_void);
    }
}

pub extern "C" fn cf_run_loop_observer_is_valid(observer: *const c_void) -> u8 {
    if let Some(obj) = unsafe { as_cf_obj(observer) } {
        if let CfPayload::RunLoopObserver { ref valid, .. } = obj.payload {
            return if valid.load(Ordering::Acquire) { 1 } else { 0 };
        }
    }
    0
}

pub extern "C" fn cf_run_loop_observer_get_activities(observer: *const c_void) -> usize {
    if let Some(obj) = unsafe { as_cf_obj(observer) } {
        if let CfPayload::RunLoopObserver { activities, .. } = obj.payload {
            return activities;
        }
    }
    0
}

pub extern "C" fn cf_run_loop_observer_get_order(observer: *const c_void) -> isize {
    if let Some(obj) = unsafe { as_cf_obj(observer) } {
        if let CfPayload::RunLoopObserver { order, .. } = obj.payload {
            return order;
        }
    }
    0
}

pub extern "C" fn cf_run_loop_observer_does_repeat(observer: *const c_void) -> u8 {
    if let Some(obj) = unsafe { as_cf_obj(observer) } {
        if let CfPayload::RunLoopObserver { repeats, .. } = obj.payload {
            return if repeats { 1 } else { 0 };
        }
    }
    0
}

pub(super) fn fire_runloop_observers(rl: usize, activity: usize) {
    let mut snapshot: Vec<(usize, isize)> = {
        let guard = RUNLOOP_OBSERVERS.lock().unwrap();
        let mut out = Vec::new();
        for &ptr in guard.iter() {
            if let Some(obj) = unsafe { as_cf_obj(ptr as *const c_void) } {
                if let CfPayload::RunLoopObserver {
                    activities,
                    order,
                    callout,
                    ref owner_rl,
                    ref valid,
                    ..
                } = obj.payload
                {
                    if valid.load(Ordering::Acquire)
                        && callout != 0
                        && owner_rl.load(Ordering::Acquire) == rl
                        && (activities & activity) != 0
                    {
                        cf_retain(ptr as *mut c_void);
                        out.push((ptr, order));
                    }
                }
            }
        }
        out
    };
    if snapshot.is_empty() {
        return;
    }
    snapshot.sort_by_key(|&(_, order)| order);
    for (ptr, _) in snapshot {
        let invoke_pair = if let Some(obj) = unsafe { as_cf_obj(ptr as *const c_void) } {
            if let CfPayload::RunLoopObserver {
                activities,
                repeats,
                callout,
                info,
                ref owner_rl,
                ref valid,
                ..
            } = obj.payload
            {
                if valid.load(Ordering::Acquire)
                    && callout != 0
                    && owner_rl.load(Ordering::Acquire) == rl
                    && (activities & activity) != 0
                {
                    if !repeats {
                        valid.store(false, Ordering::Release);
                    }
                    Some((callout, info))
                } else {
                    None
                }
            } else {
                None
            }
        } else {
            None
        };
        if let Some((callout, info)) = invoke_pair {
            let f: extern "C" fn(*mut c_void, usize, *mut c_void) =
                unsafe { core::mem::transmute(callout) };
            f(ptr as *mut c_void, activity, info as *mut c_void);
        }
        cf_release(ptr as *mut c_void);
    }
}

/// Fire `BeforeTimers`/`BeforeSources` observers, signaled `CFRunLoopSource`s, due `CFRunLoopTimer`s, and ready `CFSocket`s owned by `rl`.
pub fn pump_runloop_for(rl: usize) -> usize {
    fire_runloop_observers(rl, K_CF_RUN_LOOP_BEFORE_TIMERS);
    fire_runloop_observers(rl, K_CF_RUN_LOOP_BEFORE_SOURCES);
    let state = get_runloop_state(rl);
    let blocks = drain_pending_blocks(&state);
    blocks + pump_runloop_inner(rl)
}

pub(super) static MAIN_THREAD_DRAIN_HOOK: OnceLock<fn() -> usize> = OnceLock::new();

pub fn register_main_thread_drain_hook(hook: fn() -> usize) {
    let _ = MAIN_THREAD_DRAIN_HOOK.set(hook);
}

pub fn wake_main_runloop() {
    cf_run_loop_wake_up(cf_run_loop_get_main());
}

/// Fire signaled `CFRunLoopSource`s, due `CFRunLoopTimer`s, and ready `CFSocket`s owned by `rl` without firing observers.
pub(super) fn pump_runloop_inner(rl: usize) -> usize {
    let mut fired = 0usize;

    if rl == cf_run_loop_get_main() as usize {
        if let Some(hook) = MAIN_THREAD_DRAIN_HOOK.get() {
            fired += hook();
        }
        fired += crate::dispatch::drain_main_queue();
        fired += darwin_gui::coremidi::drain_pending_notifications();
    }

    let mut src_snapshot: Vec<(usize, isize)> = {
        let guard = RUNLOOP_SOURCES.lock().unwrap();
        let mut out = Vec::new();
        for &ptr in guard.iter() {
            if let Some(obj) = unsafe { as_cf_obj(ptr as *const c_void) } {
                if let CfPayload::RunLoopSource {
                    perform,
                    order,
                    ref owner_rl,
                    ref valid,
                    ..
                } = obj.payload
                {
                    if valid.load(Ordering::Acquire)
                        && perform != 0
                        && owner_rl.load(Ordering::Acquire) == rl
                    {
                        cf_retain(ptr as *mut c_void);
                        out.push((ptr, order));
                    }
                }
            }
        }
        out
    };
    src_snapshot.sort_by_key(|&(_, order)| order);
    for (ptr, _) in src_snapshot {
        if let Some(obj) = unsafe { as_cf_obj(ptr as *const c_void) } {
            if let CfPayload::RunLoopSource {
                info,
                perform,
                ref owner_rl,
                ref signaled,
                ref valid,
                ..
            } = obj.payload
            {
                if valid.load(Ordering::Acquire)
                    && perform != 0
                    && owner_rl.load(Ordering::Acquire) == rl
                    && signaled.swap(false, Ordering::AcqRel)
                {
                    let f: extern "C" fn(*mut c_void) = unsafe { core::mem::transmute(perform) };
                    f(info as *mut c_void);
                    fired += 1;
                }
            }
        }
        cf_release(ptr as *mut c_void);
    }

    let timer_snapshot: Vec<usize> = RUNLOOP_TIMERS.lock().unwrap().clone();
    let now = cf_absolute_time_get_current();
    for ptr in timer_snapshot {
        if let Some(obj) = unsafe { as_cf_obj(ptr as *const c_void) } {
            if let CfPayload::RunLoopTimer {
                info,
                callout,
                ref next_fire,
                interval,
                ref owner_rl,
                ref valid,
            } = obj.payload
            {
                if valid.load(Ordering::Acquire)
                    && callout != 0
                    && owner_rl.load(Ordering::Acquire) == rl
                {
                    let due = {
                        let mut nf = next_fire.lock().unwrap();
                        if now >= *nf {
                            *nf = if interval > 0.0 {
                                now + interval
                            } else {
                                f64::INFINITY
                            };
                            true
                        } else {
                            false
                        }
                    };
                    if due {
                        let f: extern "C" fn(*mut c_void, *mut c_void) =
                            unsafe { core::mem::transmute(callout) };
                        f(ptr as *mut c_void, info as *mut c_void);
                        fired += 1;
                    }
                }
            }
        }
    }

    {
        const POLLIN: i16 = 0x0001;
        const POLLOUT: i16 = 0x0004;
        const POLLERR: i16 = 0x0008;
        const POLLHUP: i16 = 0x0010;
        let (active, mut pollfds): (Vec<usize>, Vec<LinuxPollFd>) = {
            let guard = RUNLOOP_SOCKETS.lock().unwrap();
            let mut active = Vec::new();
            let mut pollfds = Vec::new();
            for &ptr in guard.iter() {
                if let Some(obj) = unsafe { as_cf_obj(ptr as *const c_void) } {
                    if let CfPayload::Socket {
                        fd,
                        ref cb_types,
                        callout,
                        ref owner_rl,
                        ref valid,
                        ..
                    } = obj.payload
                    {
                        if fd >= 0
                            && valid.load(Ordering::Acquire)
                            && callout != 0
                            && owner_rl.load(Ordering::Acquire) == rl
                        {
                            let mask = cb_types.load(Ordering::Acquire);
                            let mut ev: i16 = 0;
                            if (mask & 1) != 0 {
                                ev |= POLLIN;
                            }
                            if (mask & 8) != 0 {
                                ev |= POLLOUT;
                            }
                            if ev != 0 {
                                cf_retain(ptr as *mut c_void);
                                active.push(ptr);
                                pollfds.push(LinuxPollFd {
                                    fd,
                                    events: ev,
                                    revents: 0,
                                });
                            }
                        }
                    }
                }
            }
            (active, pollfds)
        };
        if !pollfds.is_empty() {
            let ready =
                unsafe { poll(pollfds.as_mut_ptr() as *mut c_void, pollfds.len() as c_ulong, 0) };
            if ready > 0 {
                for (idx, pfd) in pollfds.iter().enumerate() {
                    if pfd.revents == 0 {
                        continue;
                    }
                    let sock_ptr = active[idx] as *mut c_void;
                    let (callout, info, valid_and_ready) =
                        if let Some(obj) = unsafe { as_cf_obj(sock_ptr) } {
                            if let CfPayload::Socket {
                                callout,
                                info,
                                ref owner_rl,
                                ref valid,
                                ..
                            } = obj.payload
                            {
                                (
                                    callout,
                                    info,
                                    valid.load(Ordering::Acquire)
                                        && owner_rl.load(Ordering::Acquire) == rl
                                        && callout != 0,
                                )
                            } else {
                                (0, 0, false)
                            }
                        } else {
                            (0, 0, false)
                        };
                    if !valid_and_ready {
                        continue;
                    }
                    let f: extern "C" fn(
                        *mut c_void,
                        usize,
                        *const c_void,
                        *const c_void,
                        *mut c_void,
                    ) = unsafe { core::mem::transmute(callout) };

                    let do_read = if let Some(obj) = unsafe { as_cf_obj(sock_ptr) } {
                        if let CfPayload::Socket {
                            ref cb_types,
                            ref flags,
                            ref owner_rl,
                            ref valid,
                            ..
                        } = obj.payload
                        {
                            if valid.load(Ordering::Acquire)
                                && owner_rl.load(Ordering::Acquire) == rl
                                && (pfd.revents & (POLLIN | POLLHUP | POLLERR)) != 0
                                && (cb_types.load(Ordering::Acquire) & 1) != 0
                            {
                                if (flags.load(Ordering::Acquire) & 1) == 0 {
                                    cb_types.fetch_and(!1, Ordering::AcqRel);
                                }
                                true
                            } else {
                                false
                            }
                        } else {
                            false
                        }
                    } else {
                        false
                    };
                    if do_read {
                        f(
                            sock_ptr,
                            1, // kCFSocketReadCallBack
                            core::ptr::null(),
                            core::ptr::null(),
                            info as *mut c_void,
                        );
                        fired += 1;
                    }

                    let do_write = if let Some(obj) = unsafe { as_cf_obj(sock_ptr) } {
                        if let CfPayload::Socket {
                            ref cb_types,
                            ref flags,
                            ref owner_rl,
                            ref valid,
                            ..
                        } = obj.payload
                        {
                            if valid.load(Ordering::Acquire)
                                && owner_rl.load(Ordering::Acquire) == rl
                                && (pfd.revents & (POLLOUT | POLLHUP | POLLERR)) != 0
                                && (cb_types.load(Ordering::Acquire) & 8) != 0
                            {
                                if (flags.load(Ordering::Acquire) & 8) == 0 {
                                    cb_types.fetch_and(!8, Ordering::AcqRel);
                                }
                                true
                            } else {
                                false
                            }
                        } else {
                            false
                        }
                    } else {
                        false
                    };
                    if do_write {
                        f(
                            sock_ptr,
                            8, // kCFSocketWriteCallBack
                            core::ptr::null(),
                            core::ptr::null(),
                            info as *mut c_void,
                        );
                        fired += 1;
                    }
                }
            }
        }
        for ptr in active {
            cf_release(ptr as *mut c_void);
        }
    }

    fired
}

pub fn pump_main_runloop() -> usize {
    pump_runloop_for(cf_run_loop_get_main() as usize)
}

pub(crate) fn wait_main_runloop(timeout_secs: f64) {
    let main_rl = cf_run_loop_get_main() as usize;
    let state = get_runloop_state(main_rl);
    let clamped = if timeout_secs.is_nan() {
        0.0
    } else {
        timeout_secs.clamp(0.0, 0.020)
    };
    let wait_dur = Duration::from_secs_f64(clamped).min(next_timer_wait_for(main_rl));
    if wait_dur.is_zero() || state.stop_requested.load(Ordering::Acquire) {
        return;
    }

    let skip_wait = {
        let mut g = state.wake_flag.lock().unwrap();
        if *g {
            *g = false;
            true
        } else {
            !state.pending_blocks.lock().unwrap().is_empty()
        }
    };
    if skip_wait {
        return;
    }

    fire_runloop_observers(main_rl, K_CF_RUN_LOOP_BEFORE_WAITING);
    if state.stop_requested.load(Ordering::Acquire) {
        return;
    }
    {
        let mut g = state.wake_flag.lock().unwrap();
        if *g {
            *g = false;
        } else if state.stop_requested.load(Ordering::Acquire) {
            return;
        } else if !state.pending_blocks.lock().unwrap().is_empty() {
            // Drain pending blocks immediately without sleeping.
        } else {
            let (mut ng, _) = state.wake_cv.wait_timeout(g, wait_dur).unwrap();
            *ng = false;
        }
    }
    fire_runloop_observers(main_rl, K_CF_RUN_LOOP_AFTER_WAITING);
}

pub(super) struct RunLoopState {
    pub(super) stop_requested: AtomicBool,
    pub(super) wake_flag: Mutex<bool>,
    pub(super) wake_cv: Condvar,
    pub(super) pending_blocks: Mutex<Vec<usize>>,
}

pub(super) static RUNLOOP_STATES: crate::StateMap<usize, Arc<RunLoopState>> = crate::StateMap::new();

pub(super) fn get_runloop_state(rl: usize) -> Arc<RunLoopState> {
    let mut guard = RUNLOOP_STATES.lock();
    let map = &mut *guard;
    Arc::clone(map.entry(rl).or_insert_with(|| {
        Arc::new(RunLoopState {
            stop_requested: AtomicBool::new(false),
            wake_flag: Mutex::new(false),
            wake_cv: Condvar::new(),
            pending_blocks: Mutex::new(Vec::new()),
        })
    }))
}

pub(super) fn remove_runloop_state(rl: usize) {
    let removed = {
        let mut guard = RUNLOOP_STATES.lock();
        guard.remove(&rl)
    };
    if let Some(state) = removed {
        let blocks = core::mem::take(&mut *state.pending_blocks.lock().unwrap());
        for blk_ptr in blocks {
            if blk_ptr != 0 {
                crate::dispatch::block_release(blk_ptr as *mut c_void);
            }
        }
    }
}

pub(super) fn invoke_and_release_cf_block(blk_ptr: usize) {
    #[repr(C)]
    struct CfBlockLiteral {
        isa: *const c_void,
        flags: i32,
        reserved: i32,
        invoke: extern "C" fn(*mut c_void),
    }
    if blk_ptr == 0 {
        return;
    }
    let b = unsafe { &*(blk_ptr as *const CfBlockLiteral) };
    (b.invoke)(blk_ptr as *mut c_void);
    crate::dispatch::block_release(blk_ptr as *mut c_void);
}

pub(super) fn drain_pending_blocks(state: &RunLoopState) -> usize {
    let blocks: Vec<usize> = {
        let mut pb = state.pending_blocks.lock().unwrap();
        if pb.is_empty() {
            return 0;
        }
        core::mem::take(&mut *pb)
    };
    let count = blocks.len();
    for blk_ptr in blocks {
        invoke_and_release_cf_block(blk_ptr);
    }
    count
}

pub(super) fn next_timer_wait_for(rl: usize) -> Duration {
    let timer_snapshot: Vec<usize> = RUNLOOP_TIMERS.lock().unwrap().clone();
    if timer_snapshot.is_empty() {
        return Duration::from_millis(16);
    }
    let now = cf_absolute_time_get_current();
    let mut min_delta = 0.016_f64;
    for ptr in timer_snapshot {
        if let Some(obj) = unsafe { as_cf_obj(ptr as *const c_void) } {
            if let CfPayload::RunLoopTimer {
                ref next_fire,
                ref owner_rl,
                ref valid,
                ..
            } = obj.payload
            {
                if valid.load(Ordering::Acquire) && owner_rl.load(Ordering::Acquire) == rl {
                    let nf = *next_fire.lock().unwrap();
                    if nf.is_finite() {
                        let delta = (nf - now).max(0.0);
                        if delta < min_delta {
                            min_delta = delta;
                        }
                    }
                }
            }
        }
    }
    Duration::from_secs_f64(min_delta.clamp(0.0, 0.016))
}

pub extern "C" fn cf_run_loop_stop(rl: *mut c_void) {
    if rl.is_null() {
        return;
    }
    let state = get_runloop_state(rl as usize);
    state.stop_requested.store(true, Ordering::Release);
    let mut g = state.wake_flag.lock().unwrap();
    *g = true;
    state.wake_cv.notify_all();
}

pub extern "C" fn cf_run_loop_wake_up(rl: *mut c_void) {
    if rl.is_null() {
        return;
    }
    let state = get_runloop_state(rl as usize);
    let mut g = state.wake_flag.lock().unwrap();
    *g = true;
    state.wake_cv.notify_all();
}

pub extern "C" fn cf_run_loop_perform_block(
    rl: *mut c_void,
    _mode: *const c_void,
    block: *mut c_void,
) {
    if rl.is_null() || block.is_null() {
        return;
    }
    let copied = crate::dispatch::block_copy(block);
    if copied.is_null() {
        return;
    }
    let state = get_runloop_state(rl as usize);
    state.pending_blocks.lock().unwrap().push(copied as usize);
    cf_run_loop_wake_up(rl);
}

pub extern "C" fn cf_run_loop_run_in_mode_abi(
    _mode: *const c_void,
    seconds: f64,
    return_after_source_handled: u8,
) -> c_int {
    const K_CF_RUN_LOOP_RUN_STOPPED: c_int = 2;
    const K_CF_RUN_LOOP_RUN_TIMED_OUT: c_int = 3;
    const K_CF_RUN_LOOP_RUN_HANDLED_SOURCE: c_int = 4;

    let cur_rl = cf_run_loop_get_current() as usize;
    let is_main = cur_rl == cf_run_loop_get_main() as usize;
    let state = get_runloop_state(cur_rl);
    state.stop_requested.store(false, Ordering::Release);

    let dur = if seconds.is_nan() || seconds <= 0.0 {
        Duration::ZERO
    } else {
        Duration::from_secs_f64(seconds.min(86_400.0 * 365.0))
    };
    let deadline = Instant::now()
        .checked_add(dur)
        .unwrap_or_else(Instant::now);

    struct RunLoopExitGuard {
        rl: usize,
    }
    impl Drop for RunLoopExitGuard {
        fn drop(&mut self) {
            fire_runloop_observers(self.rl, K_CF_RUN_LOOP_EXIT);
        }
    }

    fire_runloop_observers(cur_rl, K_CF_RUN_LOOP_ENTRY);
    let _exit_guard = RunLoopExitGuard { rl: cur_rl };
    if state.stop_requested.load(Ordering::Acquire) {
        return K_CF_RUN_LOOP_RUN_STOPPED;
    }

    loop {
        fire_runloop_observers(cur_rl, K_CF_RUN_LOOP_BEFORE_TIMERS);
        fire_runloop_observers(cur_rl, K_CF_RUN_LOOP_BEFORE_SOURCES);

        let blocks_ran = drain_pending_blocks(&state);
        let xcnt = if is_main {
            crate::objc::pump_x11_events()
        } else {
            0
        };
        let fired = pump_runloop_inner(cur_rl);
        if is_main {
            crate::objc::flush_dirty_layers();
        }

        if state.stop_requested.load(Ordering::Acquire) {
            return K_CF_RUN_LOOP_RUN_STOPPED;
        }
        if return_after_source_handled != 0 && (fired > 0 || xcnt > 0 || blocks_ran > 0) {
            return K_CF_RUN_LOOP_RUN_HANDLED_SOURCE;
        }
        let now = Instant::now();
        if now >= deadline {
            return K_CF_RUN_LOOP_RUN_TIMED_OUT;
        }

        let remaining = deadline.saturating_duration_since(now);
        let next_timer_delta = next_timer_wait_for(cur_rl);
        let wait_dur = remaining
            .min(next_timer_delta)
            .min(Duration::from_millis(16));

        let skip_wait = {
            let mut g = state.wake_flag.lock().unwrap();
            if *g {
                *g = false;
                true
            } else {
                !state.pending_blocks.lock().unwrap().is_empty()
            }
        };

        if !skip_wait && !wait_dur.is_zero() {
            fire_runloop_observers(cur_rl, K_CF_RUN_LOOP_BEFORE_WAITING);
            if state.stop_requested.load(Ordering::Acquire) {
                return K_CF_RUN_LOOP_RUN_STOPPED;
            }
            {
                let mut g = state.wake_flag.lock().unwrap();
                if *g {
                    *g = false;
                } else if state.stop_requested.load(Ordering::Acquire) {
                    return K_CF_RUN_LOOP_RUN_STOPPED;
                } else if !state.pending_blocks.lock().unwrap().is_empty() {
                    // Drain pending blocks immediately without sleeping.
                } else {
                    let (mut ng, _) = state.wake_cv.wait_timeout(g, wait_dur).unwrap();
                    *ng = false;
                }
            }
            fire_runloop_observers(cur_rl, K_CF_RUN_LOOP_AFTER_WAITING);
        }

        if state.stop_requested.load(Ordering::Acquire) {
            return K_CF_RUN_LOOP_RUN_STOPPED;
        }
    }
}

pub extern "C" fn cf_run_loop_run() {
    loop {
        let res = cf_run_loop_run_in_mode_abi(core::ptr::null(), 1e10, 0);
        if res == 1 || res == 2 {
            break;
        }
    }
}

pub extern "C" fn cf_run_loop_run_in_mode() -> c_int {
    let cur_rl = cf_run_loop_get_current() as usize;
    let is_main = cur_rl == cf_run_loop_get_main() as usize;
    let state = get_runloop_state(cur_rl);
    let blocks_ran = drain_pending_blocks(&state);
    let xcnt = if is_main {
        crate::objc::pump_x11_events()
    } else {
        0
    };
    let fired = pump_runloop_for(cur_rl);
    if is_main {
        crate::objc::flush_dirty_layers();
    }
    if xcnt == 0 && fired == 0 && blocks_ran == 0 {
        std::thread::sleep(std::time::Duration::from_millis(8));
    }
    2 // kCFRunLoopRunStopped
}

pub extern "C" fn cf_socket_create_with_native(
    _alloc: *const c_void,
    sock: c_int,
    cb_types: usize,
    cb: *const c_void,
    ctx: *const CfSocketContext,
) -> *mut c_void {
    if sock < 0 {
        return core::ptr::null_mut();
    }
    let info = if !ctx.is_null() {
        let c = unsafe { &*ctx };
        if c.version == 0 { c.info as usize } else { 0 }
    } else {
        0
    };
    let ptr = alloc_cf(
        CfKind::RunLoop,
        CfPayload::Socket {
            fd: sock,
            cb_types: AtomicUsize::new(cb_types),
            flags: AtomicUsize::new(0x87), // Auto-reenable Read|Accept|Data + CloseOnInvalidate
            callout: cb as usize,
            info,
            owner_rl: AtomicUsize::new(0),
            valid: AtomicBool::new(true),
        },
    );
    RUNLOOP_SOCKETS.lock().unwrap().push(ptr as usize);
    ptr
}

pub extern "C" fn cf_socket_create_run_loop_source(
    _alloc: *const c_void,
    s: *const c_void,
    _order: isize,
) -> *mut c_void {
    if s.is_null() {
        return core::ptr::null_mut();
    }
    alloc_cf(
        CfKind::RunLoop,
        CfPayload::SocketSource { socket: s as usize },
    )
}

pub extern "C" fn cf_socket_get_native(s: *const c_void) -> c_int {
    if let Some(obj) = unsafe { as_cf_obj(s) } {
        if let CfPayload::Socket { fd, .. } = obj.payload {
            return fd;
        }
        if let CfPayload::NumberI64(fd) = obj.payload {
            return fd as c_int;
        }
    }
    -1
}

pub extern "C" fn cf_socket_enable_callbacks(s: *mut c_void, cb_types: usize) {
    let mut wake_rl = 0usize;
    if let Some(obj) = unsafe { as_cf_obj(s) } {
        if let CfPayload::Socket {
            cb_types: ref cur,
            ref owner_rl,
            ..
        } = obj.payload
        {
            cur.fetch_or(cb_types, Ordering::AcqRel);
            wake_rl = owner_rl.load(Ordering::Acquire);
        }
    }
    if wake_rl != 0 {
        cf_run_loop_wake_up(wake_rl as *mut c_void);
    }
}

pub extern "C" fn cf_socket_disable_callbacks(s: *mut c_void, cb_types: usize) {
    if let Some(obj) = unsafe { as_cf_obj(s) } {
        if let CfPayload::Socket {
            cb_types: ref cur, ..
        } = obj.payload
        {
            cur.fetch_and(!cb_types, Ordering::AcqRel);
        }
    }
}

pub extern "C" fn cf_socket_get_socket_flags(s: *const c_void) -> usize {
    if let Some(obj) = unsafe { as_cf_obj(s) } {
        if let CfPayload::Socket { ref flags, .. } = obj.payload {
            return flags.load(Ordering::Acquire);
        }
    }
    0
}

pub extern "C" fn cf_socket_set_socket_flags(s: *mut c_void, new_flags: usize) {
    if let Some(obj) = unsafe { as_cf_obj(s) } {
        if let CfPayload::Socket { ref flags, .. } = obj.payload {
            flags.store(new_flags, Ordering::Release);
        }
    }
}

pub extern "C" fn cf_socket_invalidate(s: *mut c_void) {
    if let Some(obj) = unsafe { as_cf_obj(s) } {
        if let CfPayload::Socket { ref valid, .. } = obj.payload {
            valid.store(false, Ordering::Release);
        }
    }
    RUNLOOP_SOCKETS
        .lock()
        .unwrap()
        .retain(|&ptr| ptr != s as usize);
}

pub extern "C" fn cf_socket_is_valid(s: *const c_void) -> u8 {
    if let Some(obj) = unsafe { as_cf_obj(s) } {
        if let CfPayload::Socket { ref valid, .. } = obj.payload {
            return if valid.load(Ordering::Acquire) { 1 } else { 0 };
        }
    }
    0
}

pub extern "C" fn cf_timer_get_interval() -> f64 {
    0.016
}

pub extern "C" fn cf_url_create_with_file_system_path(
    _alloc: *const c_void,
    file_path: *const c_void,
    _path_style: isize,
    _is_dir: u8,
) -> *mut c_void {
    let p = read_cf_string(file_path).unwrap_or_default();
    alloc_cf(CfKind::Url, CfPayload::Url(p))
}
