use super::*;

// ============================================================================
// Public Queue / Once / Sync / Async / Time / Semaphore / Group APIs
// ============================================================================

pub extern "C" fn dispatch_once_f(
    predicate: *mut AtomicIsize,
    context: *mut c_void,
    func: extern "C" fn(*mut c_void),
) {
    if predicate.is_null() {
        return;
    }
    let pred = unsafe { &*predicate };
    if pred.load(Ordering::Acquire) == -1 {
        return;
    }
    if pred
        .compare_exchange(0, 1, Ordering::AcqRel, Ordering::Acquire)
        .is_ok()
    {
        func(context);
        pred.store(-1, Ordering::Release);
    } else {
        while pred.load(Ordering::Acquire) != -1 {
            std::hint::spin_loop();
        }
    }
}

pub extern "C" fn dispatch_once(predicate: *mut AtomicIsize, block: *mut c_void) {
    extern "C" fn invoke_block(ctx: *mut c_void) {
        if !ctx.is_null() {
            let b = unsafe { &*(ctx as *const BlockLiteral) };
            (b.invoke)(ctx);
        }
    }
    dispatch_once_f(predicate, block, invoke_block);
}

pub extern "C" fn dispatch_get_global_queue(_ident: isize, _flags: usize) -> *const c_void {
    (&raw const DISPATCH_GLOBAL_CONCURRENT_Q) as *const c_void
}

pub extern "C" fn dispatch_get_current_queue() -> *const c_void {
    let cur = CURRENT_DISPATCH_QUEUE.with(|c| c.get());
    if cur != 0 {
        return cur as *const c_void;
    }
    if crate::cf::is_main_thread() {
        (&raw const DISPATCH_MAIN_Q) as *const c_void
    } else {
        (&raw const DISPATCH_GLOBAL_CONCURRENT_Q) as *const c_void
    }
}

pub extern "C" fn dispatch_queue_create(
    label: *const c_char,
    attr: *const c_void,
) -> *mut c_void {
    dispatch_queue_create_with_target(label, attr, core::ptr::null_mut())
}

pub extern "C" fn dispatch_queue_create_with_target(
    label: *const c_char,
    attr: *const c_void,
    target: *mut c_void,
) -> *mut c_void {
    let name = if label.is_null() {
        "com.macrun.queue".to_string()
    } else {
        unsafe { CStr::from_ptr(label) }
            .to_string_lossy()
            .into_owned()
    };
    let label_cstr = CString::new(name).unwrap_or_else(|_| CString::new("com.macrun.queue").unwrap());
    let concurrent = attr == (&raw const DISPATCH_QUEUE_ATTR_CONCURRENT) as *const c_void;
    let tq = if target.is_null() {
        0
    } else {
        let p = effective_queue_ptr(target);
        retain_queue_if_custom(p);
        p
    };
    Box::into_raw(Box::new(DispatchQueue {
        header: DispatchHeader::new(DispatchKind::Queue),
        label_cstr,
        concurrent,
        target_queue: AtomicUsize::new(tq),
        serial: Mutex::new(SerialState {
            tasks: VecDeque::new(),
            running: false,
        }),
    })) as *mut c_void
}

pub extern "C" fn dispatch_set_target_queue(obj: *mut c_void, queue: *mut c_void) {
    let new_tq = if queue.is_null() {
        (&raw const DISPATCH_GLOBAL_CONCURRENT_Q) as usize
    } else {
        effective_queue_ptr(queue)
    };
    if let Some(src) = unsafe { as_dispatch_source(obj) } {
        retain_queue_if_custom(new_tq);
        let old = src.target_queue.swap(new_tq, Ordering::AcqRel);
        if old != 0 {
            release_queue_if_custom(old);
        }
        return;
    }
    if let Some(q) = unsafe { as_dispatch_queue(obj) } {
        if new_tq == obj as usize {
            return;
        }
        retain_queue_if_custom(new_tq);
        let old = q.target_queue.swap(new_tq, Ordering::AcqRel);
        if old != 0 {
            release_queue_if_custom(old);
        }
    }
}

pub extern "C" fn dispatch_queue_get_label(queue: *const c_void) -> *const c_char {
    let target = if queue.is_null() {
        dispatch_get_current_queue()
    } else {
        queue
    };
    if target == (&raw const DISPATCH_MAIN_Q) as *const c_void {
        return c"com.apple.main-thread".as_ptr();
    }
    if target == (&raw const DISPATCH_GLOBAL_CONCURRENT_Q) as *const c_void {
        return c"com.apple.root.default-qos".as_ptr();
    }
    if let Some(q) = unsafe { as_dispatch_queue(target) } {
        return q.label_cstr.as_ptr();
    }
    c"com.macrun.queue".as_ptr()
}

pub extern "C" fn dispatch_queue_attr_make(attr: *const c_void) -> *const c_void {
    attr
}

pub extern "C" fn dispatch_sync_f(
    queue: *mut c_void,
    context: *mut c_void,
    func: extern "C" fn(*mut c_void),
) {
    let q_ptr = effective_queue_ptr(queue);
    let main_q = (&raw const DISPATCH_MAIN_Q) as usize;
    let global_q = (&raw const DISPATCH_GLOBAL_CONCURRENT_Q) as usize;

    if q_ptr == main_q {
        if crate::cf::is_main_thread() {
            let _ = crate::init_thread_tsd();
            let _g = CurrentQueueGuard::enter(main_q);
            func(context);
            return;
        }
        let done = Arc::new((Mutex::new(false), Condvar::new()));
        enqueue_task(
            main_q,
            QueuedTask::Func {
                func,
                ctx: context as usize,
                sync_done: Some(Arc::clone(&done)),
                retain_queue: 0,
            },
        );
        let (m, cv) = &*done;
        let mut guard = m.lock().unwrap();
        while !*guard {
            guard = cv.wait(guard).unwrap();
        }
        return;
    }

    if q_ptr == global_q {
        let _ = crate::init_thread_tsd();
        let _g = CurrentQueueGuard::enter(global_q);
        func(context);
        return;
    }

    if let Some(q) = unsafe { as_dispatch_queue(q_ptr as *const c_void) } {
        if q.concurrent || CURRENT_DISPATCH_QUEUE.with(|c| c.get()) == q_ptr {
            let _ = crate::init_thread_tsd();
            let _g = CurrentQueueGuard::enter(q_ptr);
            func(context);
            return;
        }
        let done = Arc::new((Mutex::new(false), Condvar::new()));
        retain_queue_if_custom(q_ptr);
        enqueue_task(
            q_ptr,
            QueuedTask::Func {
                func,
                ctx: context as usize,
                sync_done: Some(Arc::clone(&done)),
                retain_queue: q_ptr,
            },
        );
        let (m, cv) = &*done;
        let mut guard = m.lock().unwrap();
        while !*guard {
            guard = cv.wait(guard).unwrap();
        }
        return;
    }

    let _ = crate::init_thread_tsd();
    func(context);
}

pub extern "C" fn dispatch_sync(queue: *mut c_void, block: *mut c_void) {
    if block.is_null() {
        return;
    }
    extern "C" fn invoke_block(ctx: *mut c_void) {
        let b = unsafe { &*(ctx as *const BlockLiteral) };
        (b.invoke)(ctx);
    }
    dispatch_sync_f(queue, block, invoke_block);
}

pub extern "C" fn dispatch_async_f(
    queue: *mut c_void,
    context: *mut c_void,
    func: extern "C" fn(*mut c_void),
) {
    let q_ptr = effective_queue_ptr(queue);
    let main_q = (&raw const DISPATCH_MAIN_Q) as usize;
    if q_ptr == main_q && crate::cf::is_main_thread() {
        let _ = crate::init_thread_tsd();
        let _g = CurrentQueueGuard::enter(main_q);
        func(context);
        return;
    }
    retain_queue_if_custom(q_ptr);
    enqueue_task(
        q_ptr,
        QueuedTask::Func {
            func,
            ctx: context as usize,
            sync_done: None,
            retain_queue: q_ptr,
        },
    );
}

pub extern "C" fn dispatch_async(queue: *mut c_void, block: *mut c_void) {
    if block.is_null() {
        return;
    }
    let q_ptr = effective_queue_ptr(queue);
    let main_q = (&raw const DISPATCH_MAIN_Q) as usize;
    if q_ptr == main_q && crate::cf::is_main_thread() {
        let _ = crate::init_thread_tsd();
        let _g = CurrentQueueGuard::enter(main_q);
        let b = unsafe { &*(block as *const BlockLiteral) };
        (b.invoke)(block);
        return;
    }
    let copied = block_copy(block);
    retain_queue_if_custom(q_ptr);
    enqueue_task(
        q_ptr,
        QueuedTask::Block {
            block: copied as usize,
            sync_done: None,
            retain_queue: q_ptr,
        },
    );
}

pub extern "C" fn dispatch_after_noop() {}

pub(super) fn timeout_to_duration(when: u64) -> Option<Duration> {
    if when == u64::MAX {
        return None;
    }
    if when == 0 {
        return Some(Duration::ZERO);
    }
    if when >= WALLTIME_THRESHOLD_NS {
        let mut ts = Timespec::default();
        unsafe { clock_gettime(CLOCK_REALTIME, &raw mut ts) };
        let now_ns = (ts.tv_sec.max(0) as u64)
            .saturating_mul(1_000_000_000)
            .saturating_add(ts.tv_nsec.max(0) as u64);
        Some(Duration::from_nanos(when.saturating_sub(now_ns)))
    } else {
        Some(Duration::from_nanos(when))
    }
}

pub extern "C" fn dispatch_after_f(
    when: u64,
    queue: *mut c_void,
    context: *mut c_void,
    func: extern "C" fn(*mut c_void),
) {
    if when == u64::MAX {
        return;
    }
    let Some(dur) = timeout_to_duration(when) else {
        return;
    };
    if dur.is_zero() {
        dispatch_async_f(queue, context, func);
        return;
    }
    let q_ptr = effective_queue_ptr(queue);
    retain_queue_if_custom(q_ptr);
    let ctx_usize = context as usize;
    let fn_usize = func as usize;
    let _ = std::thread::Builder::new()
        .name("macrun-gcd-after".to_string())
        .spawn(move || {
            let _alt_stack = crate::GuestAltStackGuard::install_if_needed();
            std::thread::sleep(dur);
            let f: extern "C" fn(*mut c_void) = unsafe { core::mem::transmute(fn_usize) };
            enqueue_task(
                q_ptr,
                QueuedTask::Func {
                    func: f,
                    ctx: ctx_usize,
                    sync_done: None,
                    retain_queue: q_ptr,
                },
            );
        });
}

pub extern "C" fn dispatch_after(when: u64, queue: *mut c_void, block: *mut c_void) {
    if block.is_null() || when == u64::MAX {
        return;
    }
    let Some(dur) = timeout_to_duration(when) else {
        return;
    };
    if dur.is_zero() {
        dispatch_async(queue, block);
        return;
    }
    let copied = block_copy(block) as usize;
    let q_ptr = effective_queue_ptr(queue);
    retain_queue_if_custom(q_ptr);
    let _ = std::thread::Builder::new()
        .name("macrun-gcd-after".to_string())
        .spawn(move || {
            let _alt_stack = crate::GuestAltStackGuard::install_if_needed();
            std::thread::sleep(dur);
            enqueue_task(
                q_ptr,
                QueuedTask::Block {
                    block: copied,
                    sync_done: None,
                    retain_queue: q_ptr,
                },
            );
        });
}

pub extern "C" fn dispatch_main() -> ! {
    crate::cf::set_main_thread();
    let _ = crate::init_thread_tsd();
    loop {
        let fired = crate::cf::pump_main_runloop();
        if fired == 0 {
            std::thread::sleep(Duration::from_millis(5));
        }
    }
}

pub extern "C" fn dispatch_time(when: u64, delta: i64) -> u64 {
    if when == u64::MAX {
        return u64::MAX;
    }
    if delta >= 0 {
        when.saturating_add(delta as u64)
    } else {
        when.saturating_sub(delta.unsigned_abs())
    }
}

pub extern "C" fn dispatch_walltime(when: *const Timespec, delta: i64) -> u64 {
    if when.is_null() {
        return if delta <= 0 { 0 } else { delta as u64 };
    }
    let ts = unsafe { &*when };
    let base = (ts.tv_sec.max(0) as u64)
        .saturating_mul(1_000_000_000)
        .saturating_add(ts.tv_nsec.max(0) as u64);
    if delta >= 0 {
        base.saturating_add(delta as u64)
    } else {
        base.saturating_sub(delta.unsigned_abs())
    }
}

pub extern "C" fn dispatch_semaphore_create(value: isize) -> *mut c_void {
    if value < 0 {
        return core::ptr::null_mut();
    }
    Box::into_raw(Box::new(DispatchSemaphore {
        header: DispatchHeader::new(DispatchKind::Semaphore),
        count: Mutex::new(value),
        cvar: Condvar::new(),
    })) as *mut c_void
}

pub extern "C" fn dispatch_semaphore_wait(dsema: *mut c_void, timeout: u64) -> isize {
    let Some(sem) = (unsafe { as_dispatch_semaphore(dsema) }) else {
        return 0;
    };
    let mut guard = sem.count.lock().unwrap();
    if *guard > 0 {
        *guard -= 1;
        return 0;
    }
    let Some(wait_dur) = timeout_to_duration(timeout) else {
        while *guard <= 0 {
            guard = sem.cvar.wait(guard).unwrap();
        }
        *guard -= 1;
        return 0;
    };
    if wait_dur.is_zero() {
        return 1;
    }
    let deadline = Instant::now() + wait_dur;
    while *guard <= 0 {
        let now = Instant::now();
        if now >= deadline {
            return 1;
        }
        let (ng, res) = sem.cvar.wait_timeout(guard, deadline - now).unwrap();
        guard = ng;
        if *guard > 0 {
            *guard -= 1;
            return 0;
        }
        if res.timed_out() {
            return 1;
        }
    }
    *guard -= 1;
    0
}

pub extern "C" fn dispatch_semaphore_signal(dsema: *mut c_void) -> isize {
    let Some(sem) = (unsafe { as_dispatch_semaphore(dsema) }) else {
        return 0;
    };
    let mut guard = sem.count.lock().unwrap();
    *guard += 1;
    sem.cvar.notify_one();
    1
}

pub extern "C" fn dispatch_group_create() -> *mut c_void {
    Box::into_raw(Box::new(DispatchGroup {
        header: DispatchHeader::new(DispatchKind::Group),
        state: Mutex::new(GroupState {
            count: 0,
            waiters: Vec::new(),
        }),
        cvar: Condvar::new(),
    })) as *mut c_void
}

pub extern "C" fn dispatch_group_enter(group: *mut c_void) {
    if let Some(g) = unsafe { as_dispatch_group(group) } {
        let mut st = g.state.lock().unwrap();
        st.count += 1;
    }
}

pub extern "C" fn dispatch_group_leave(group: *mut c_void) {
    let Some(g) = (unsafe { as_dispatch_group(group) }) else {
        return;
    };
    let to_run: Vec<(usize, QueuedTask)> = {
        let mut st = g.state.lock().unwrap();
        st.count -= 1;
        if st.count <= 0 {
            st.count = 0;
            g.cvar.notify_all();
            core::mem::take(&mut st.waiters)
        } else {
            Vec::new()
        }
    };
    for (q_ptr, task) in to_run {
        enqueue_task(q_ptr, task);
    }
}

pub extern "C" fn dispatch_group_wait(group: *mut c_void, timeout: u64) -> isize {
    let Some(g) = (unsafe { as_dispatch_group(group) }) else {
        return 0;
    };
    let mut st = g.state.lock().unwrap();
    if st.count <= 0 {
        return 0;
    }
    let Some(wait_dur) = timeout_to_duration(timeout) else {
        while st.count > 0 {
            st = g.cvar.wait(st).unwrap();
        }
        return 0;
    };
    if wait_dur.is_zero() {
        return 1;
    }
    let deadline = Instant::now() + wait_dur;
    while st.count > 0 {
        let now = Instant::now();
        if now >= deadline {
            return 1;
        }
        let (ng, res) = g.cvar.wait_timeout(st, deadline - now).unwrap();
        st = ng;
        if st.count <= 0 {
            return 0;
        }
        if res.timed_out() {
            return 1;
        }
    }
    0
}

pub extern "C" fn dispatch_group_async_f(
    group: *mut c_void,
    queue: *mut c_void,
    context: *mut c_void,
    func: extern "C" fn(*mut c_void),
) {
    if group.is_null() {
        dispatch_async_f(queue, context, func);
        return;
    }
    dispatch_group_enter(group);
    dispatch_retain(group);
    struct GroupFuncCtx {
        group: usize,
        func: extern "C" fn(*mut c_void),
        ctx: usize,
    }
    extern "C" fn run_group_func(raw: *mut c_void) {
        let b = unsafe { Box::from_raw(raw as *mut GroupFuncCtx) };
        (b.func)(b.ctx as *mut c_void);
        dispatch_group_leave(b.group as *mut c_void);
        dispatch_release(b.group as *mut c_void);
    }
    let boxed = Box::into_raw(Box::new(GroupFuncCtx {
        group: group as usize,
        func,
        ctx: context as usize,
    })) as *mut c_void;
    dispatch_async_f(queue, boxed, run_group_func);
}

pub extern "C" fn dispatch_group_async(
    group: *mut c_void,
    queue: *mut c_void,
    block: *mut c_void,
) {
    if block.is_null() {
        return;
    }
    if group.is_null() {
        dispatch_async(queue, block);
        return;
    }
    dispatch_group_enter(group);
    dispatch_retain(group);
    let copied = block_copy(block) as usize;
    struct GroupBlockCtx {
        group: usize,
        block: usize,
    }
    extern "C" fn run_group_block(raw: *mut c_void) {
        let b = unsafe { Box::from_raw(raw as *mut GroupBlockCtx) };
        invoke_copied_block(b.block);
        dispatch_group_leave(b.group as *mut c_void);
        dispatch_release(b.group as *mut c_void);
    }
    let boxed = Box::into_raw(Box::new(GroupBlockCtx {
        group: group as usize,
        block: copied,
    })) as *mut c_void;
    dispatch_async_f(queue, boxed, run_group_block);
}

pub extern "C" fn dispatch_group_notify_f(
    group: *mut c_void,
    queue: *mut c_void,
    context: *mut c_void,
    func: extern "C" fn(*mut c_void),
) {
    let q_ptr = effective_queue_ptr(queue);
    let Some(g) = (unsafe { as_dispatch_group(group) }) else {
        dispatch_async_f(queue, context, func);
        return;
    };
    let mut st = g.state.lock().unwrap();
    if st.count <= 0 {
        drop(st);
        dispatch_async_f(queue, context, func);
        return;
    }
    retain_queue_if_custom(q_ptr);
    st.waiters.push((
        q_ptr,
        QueuedTask::Func {
            func,
            ctx: context as usize,
            sync_done: None,
            retain_queue: q_ptr,
        },
    ));
}

pub extern "C" fn dispatch_group_notify(
    group: *mut c_void,
    queue: *mut c_void,
    block: *mut c_void,
) {
    if block.is_null() {
        return;
    }
    let q_ptr = effective_queue_ptr(queue);
    let Some(g) = (unsafe { as_dispatch_group(group) }) else {
        dispatch_async(queue, block);
        return;
    };
    let mut st = g.state.lock().unwrap();
    if st.count <= 0 {
        drop(st);
        dispatch_async(queue, block);
        return;
    }
    let copied = block_copy(block) as usize;
    retain_queue_if_custom(q_ptr);
    st.waiters.push((
        q_ptr,
        QueuedTask::Block {
            block: copied,
            sync_done: None,
            retain_queue: q_ptr,
        },
    ));
}

pub(super) static DISPATCH_DATA_BYTES: crate::StateMap<usize, Vec<u8>> = crate::StateMap::new();
pub(super) static QUEUE_SPECIFICS: crate::StateMap<(usize, usize), usize> = crate::StateMap::new();
pub(super) static DISPATCH_IO_FDS: crate::StateMap<usize, c_int> = crate::StateMap::new();

pub extern "C" fn dispatch_queue_set_specific(
    queue: *mut c_void,
    key: *const c_void,
    context: *mut c_void,
    _destructor: *const c_void,
) {
    if queue.is_null() || key.is_null() {
        return;
    }
    let mut guard = QUEUE_SPECIFICS.lock();
    let map = &mut *guard;
    if context.is_null() {
        map.remove(&(queue as usize, key as usize));
    } else {
        map.insert((queue as usize, key as usize), context as usize);
    }
}

pub extern "C" fn dispatch_queue_get_specific(
    queue: *const c_void,
    key: *const c_void,
) -> *mut c_void {
    if queue.is_null() || key.is_null() {
        return core::ptr::null_mut();
    }
    QUEUE_SPECIFICS.lock().get(&(queue as usize, key as usize)).copied()
        .map(|p| p as *mut c_void)
        .unwrap_or(core::ptr::null_mut())
}

pub extern "C" fn dispatch_get_specific(key: *const c_void) -> *mut c_void {
    if key.is_null() {
        return core::ptr::null_mut();
    }
    let cur = dispatch_get_current_queue();
    dispatch_queue_get_specific(cur, key)
}

pub extern "C" fn dispatch_apply(
    iterations: usize,
    _queue: *mut c_void,
    block: *mut c_void,
) {
    if block.is_null() || iterations == 0 {
        return;
    }
    let invoke = unsafe { *((block as usize + 16) as *const usize) };
    if invoke == 0 {
        return;
    }
    let f: extern "C" fn(*mut c_void, usize) = unsafe { core::mem::transmute(invoke) };
    for i in 0..iterations {
        f(block, i);
    }
}

pub extern "C" fn dispatch_data_create(
    buffer: *const c_void,
    size: usize,
    _queue: *mut c_void,
    _destructor: *const c_void,
) -> *mut c_void {
    let ptr = Box::into_raw(Box::new(DispatchData {
        header: DispatchHeader::new(DispatchKind::Data),
    })) as *mut c_void;
    let bytes = if !buffer.is_null() && size > 0 {
        unsafe { core::slice::from_raw_parts(buffer as *const u8, size) }.to_vec()
    } else {
        Vec::new()
    };
    DISPATCH_DATA_BYTES.lock()
        .insert(ptr as usize, bytes);
    ptr
}

pub extern "C" fn dispatch_data_get_size(data: *const c_void) -> usize {
    if data.is_null() {
        return 0;
    }
    DISPATCH_DATA_BYTES.lock().get(&(data as usize)).map(|v| v.len())
        .unwrap_or(0)
}

pub extern "C" fn dispatch_data_create_concat(
    data1: *const c_void,
    data2: *const c_void,
) -> *mut c_void {
    let mut combined = Vec::new();
    {
        let guard = DISPATCH_DATA_BYTES.lock();
        { let m = &*guard;
            if let Some(v1) = m.get(&(data1 as usize)) {
                combined.extend_from_slice(v1);
            }
            if let Some(v2) = m.get(&(data2 as usize)) {
                combined.extend_from_slice(v2);
            }
        }
    }
    let ptr = Box::into_raw(Box::new(DispatchData {
        header: DispatchHeader::new(DispatchKind::Data),
    })) as *mut c_void;
    DISPATCH_DATA_BYTES.lock()
        .insert(ptr as usize, combined);
    ptr
}

pub extern "C" fn dispatch_data_create_map(
    data: *const c_void,
    buffer_ptr: *mut *const c_void,
    size_ptr: *mut usize,
) -> *mut c_void {
    let bytes = DISPATCH_DATA_BYTES.lock().get(&(data as usize)).cloned()
        .unwrap_or_default();
    let len = bytes.len();
    let leaked = if len > 0 {
        Box::into_raw(bytes.clone().into_boxed_slice()) as *const c_void
    } else {
        core::ptr::null()
    };
    if !buffer_ptr.is_null() {
        unsafe { *buffer_ptr = leaked };
    }
    if !size_ptr.is_null() {
        unsafe { *size_ptr = len };
    }
    let ptr = Box::into_raw(Box::new(DispatchData {
        header: DispatchHeader::new(DispatchKind::Data),
    })) as *mut c_void;
    DISPATCH_DATA_BYTES.lock()
        .insert(ptr as usize, bytes);
    ptr
}

pub extern "C" fn dispatch_io_create(
    _io_type: usize,
    fd: c_int,
    _queue: *mut c_void,
    _cleanup_handler: *mut c_void,
) -> *mut c_void {
    let ptr = Box::into_raw(Box::new(DispatchData {
        header: DispatchHeader::new(DispatchKind::Data),
    })) as *mut c_void;
    DISPATCH_IO_FDS.lock()
        .insert(ptr as usize, fd);
    ptr
}

pub extern "C" fn dispatch_io_get_descriptor(channel: *const c_void) -> c_int {
    if channel.is_null() {
        return -1;
    }
    DISPATCH_IO_FDS.lock().get(&(channel as usize)).copied()
        .unwrap_or(-1)
}

pub extern "C" fn dispatch_io_read(
    _channel: *mut c_void,
    _offset: i64,
    _length: usize,
    _queue: *mut c_void,
    _io_handler: *mut c_void,
) {
}

pub extern "C" fn dispatch_io_write(
    _channel: *mut c_void,
    _offset: i64,
    _data: *mut c_void,
    _queue: *mut c_void,
    _io_handler: *mut c_void,
) {
}

pub extern "C" fn dispatch_io_close(_channel: *mut c_void, _flags: usize) {}
