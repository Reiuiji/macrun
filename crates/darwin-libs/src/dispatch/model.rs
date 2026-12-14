use super::*;

// ============================================================================
// libdispatch (Grand Central Dispatch) Object Model & Singletons
// ============================================================================

pub(super) const DISPATCH_MAGIC: u64 = 0x4449_5350_4844_5231;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
pub(super) enum DispatchKind {
    Queue = 1,
    Source = 2,
    Semaphore = 3,
    Group = 4,
    Data = 5,
}

#[repr(C)]
pub(super) struct DispatchHeader {
    pub(super) magic: u64,
    pub(super) kind: DispatchKind,
    pub(super) refcount: AtomicUsize,
    pub(super) ctx: AtomicUsize,
    pub(super) finalizer: AtomicUsize,
}

impl DispatchHeader {
    pub(super) fn new(kind: DispatchKind) -> Self {
        Self {
            magic: DISPATCH_MAGIC,
            kind,
            refcount: AtomicUsize::new(1),
            ctx: AtomicUsize::new(0),
            finalizer: AtomicUsize::new(0),
        }
    }
}

#[inline]
pub(super) fn is_valid_dispatch_ptr(ptr: *const c_void) -> bool {
    let addr = ptr as usize;
    addr >= 0x10000 && addr < 0x0000_7fff_ffff_ffff && (addr & 7) == 0
}

#[inline]
pub(super) fn is_static_singleton(ptr: *const c_void) -> bool {
    let addr = ptr as usize;
    addr == (&raw const DISPATCH_MAIN_Q) as usize
        || addr == (&raw const DISPATCH_GLOBAL_CONCURRENT_Q) as usize
        || addr == (&raw const DISPATCH_QUEUE_ATTR_CONCURRENT) as usize
        || addr == (&raw const OS_ACTIVITY_CURRENT) as usize
        || addr == (&raw const OS_LOG_DEFAULT) as usize
}

pub(super) unsafe fn as_dispatch_header<'a>(ptr: *const c_void) -> Option<&'a DispatchHeader> {
    if !is_valid_dispatch_ptr(ptr) || is_static_singleton(ptr) {
        return None;
    }
    let hdr = unsafe { &*(ptr as *const DispatchHeader) };
    if hdr.magic == DISPATCH_MAGIC {
        Some(hdr)
    } else {
        None
    }
}

pub(super) unsafe fn as_dispatch_queue<'a>(ptr: *const c_void) -> Option<&'a DispatchQueue> {
    let hdr = unsafe { as_dispatch_header(ptr)? };
    if hdr.kind == DispatchKind::Queue {
        Some(unsafe { &*(ptr as *const DispatchQueue) })
    } else {
        None
    }
}

pub(super) unsafe fn as_dispatch_source<'a>(ptr: *const c_void) -> Option<&'a DispatchSource> {
    let hdr = unsafe { as_dispatch_header(ptr)? };
    if hdr.kind == DispatchKind::Source {
        Some(unsafe { &*(ptr as *const DispatchSource) })
    } else {
        None
    }
}

pub(super) unsafe fn as_dispatch_semaphore<'a>(ptr: *const c_void) -> Option<&'a DispatchSemaphore> {
    let hdr = unsafe { as_dispatch_header(ptr)? };
    if hdr.kind == DispatchKind::Semaphore {
        Some(unsafe { &*(ptr as *const DispatchSemaphore) })
    } else {
        None
    }
}

pub(super) unsafe fn as_dispatch_group<'a>(ptr: *const c_void) -> Option<&'a DispatchGroup> {
    let hdr = unsafe { as_dispatch_header(ptr)? };
    if hdr.kind == DispatchKind::Group {
        Some(unsafe { &*(ptr as *const DispatchGroup) })
    } else {
        None
    }
}

#[unsafe(no_mangle)]
pub static DISPATCH_MAIN_Q: [u64; 8] = [0; 8];
#[unsafe(no_mangle)]
pub static DISPATCH_GLOBAL_CONCURRENT_Q: [u64; 8] = [0; 8];
#[unsafe(no_mangle)]
pub static DISPATCH_QUEUE_ATTR_CONCURRENT: [u64; 4] = [0; 4];
#[unsafe(no_mangle)]
pub static DISPATCH_SOURCE_TYPE_TIMER: [u64; 4] = [0; 4];
#[unsafe(no_mangle)]
pub static DISPATCH_SOURCE_TYPE_READ: [u64; 4] = [0; 4];
#[unsafe(no_mangle)]
pub static DISPATCH_SOURCE_TYPE_WRITE: [u64; 4] = [0; 4];
#[unsafe(no_mangle)]
pub static DISPATCH_SOURCE_TYPE_VNODE: [u64; 4] = [0; 4];
#[unsafe(no_mangle)]
pub static DISPATCH_SOURCE_TYPE_SIGNAL: [u64; 4] = [0; 4];
#[unsafe(no_mangle)]
pub static DISPATCH_SOURCE_TYPE_DATA_ADD: [u64; 4] = [0; 4];
#[unsafe(no_mangle)]
pub static DISPATCH_SOURCE_TYPE_MACH_RECV: [u64; 4] = [0; 4];
#[unsafe(no_mangle)]
pub static DISPATCH_SOURCE_TYPE_MEMORYPRESSURE: [u64; 4] = [0; 4];
#[unsafe(no_mangle)]
pub static DISPATCH_SOURCE_TYPE_PROC: [u64; 4] = [0; 4];
#[unsafe(no_mangle)]
pub static OS_ACTIVITY_CURRENT: [u64; 4] = [0; 4];

thread_local! {
    pub(super) static CURRENT_DISPATCH_QUEUE: Cell<usize> = const { Cell::new(0) };
}

pub(super) struct CurrentQueueGuard {
    pub(super) prev: usize,
}

impl CurrentQueueGuard {
    pub(super) fn enter(q: usize) -> Self {
        let prev = CURRENT_DISPATCH_QUEUE.with(|c| c.replace(q));
        Self { prev }
    }
}

impl Drop for CurrentQueueGuard {
    fn drop(&mut self) {
        CURRENT_DISPATCH_QUEUE.with(|c| c.set(self.prev));
    }
}

#[inline]
pub(super) fn retain_queue_if_custom(queue: usize) {
    if unsafe { as_dispatch_queue(queue as *const c_void) }.is_some() {
        dispatch_retain(queue as *mut c_void);
    }
}

#[inline]
pub(super) fn release_queue_if_custom(queue: usize) {
    if unsafe { as_dispatch_queue(queue as *const c_void) }.is_some() {
        dispatch_release(queue as *mut c_void);
    }
}

// ============================================================================
// Object Types
// ============================================================================

pub(super) struct SerialState {
    pub(super) tasks: VecDeque<QueuedTask>,
    pub(super) running: bool,
}

#[repr(C)]
pub(super) struct DispatchQueue {
    pub(super) header: DispatchHeader,
    pub(super) label_cstr: CString,
    pub(super) concurrent: bool,
    pub(super) target_queue: AtomicUsize,
    pub(super) serial: Mutex<SerialState>,
}

impl Drop for DispatchQueue {
    fn drop(&mut self) {
        let tq = self.target_queue.load(Ordering::Acquire);
        if tq != 0 {
            release_queue_if_custom(tq);
        }
    }
}

#[repr(C)]
pub(super) struct DispatchSemaphore {
    pub(super) header: DispatchHeader,
    pub(super) count: Mutex<isize>,
    pub(super) cvar: Condvar,
}

pub(super) struct GroupState {
    pub(super) count: isize,
    pub(super) waiters: Vec<(usize, QueuedTask)>,
}

#[repr(C)]
pub(super) struct DispatchGroup {
    pub(super) header: DispatchHeader,
    pub(super) state: Mutex<GroupState>,
    pub(super) cvar: Condvar,
}

#[repr(C)]
pub(super) struct DispatchData {
    pub(super) header: DispatchHeader,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SourceKind {
    MachRecv,
    Proc,
    Timer,
    Read,
    Write,
    DataAdd,
    Signal,
    Vnode,
    MemoryPressure,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Handler {
    None,
    Block(usize),
    Func(usize),
}

pub(super) struct SourceHandlers {
    pub(super) event: Handler,
    pub(super) cancel: Handler,
    pub(super) registration: Handler,
}

#[derive(Clone, Copy, Default)]
pub(super) struct TimerConfig {
    pub(super) start: u64,
    pub(super) interval: u64,
    pub(super) configured: bool,
}

#[repr(C)]
pub(super) struct DispatchSource {
    pub(super) header: DispatchHeader,
    pub(super) source_kind: SourceKind,
    pub(super) handle: usize,
    pub(super) mask: usize,
    pub(super) target_queue: AtomicUsize,
    pub(super) suspend_count: AtomicIsize,
    pub(super) canceled: AtomicBool,
    pub(super) data: AtomicUsize,
    pub(super) delivered_data: AtomicUsize,
    pub(super) in_flight: AtomicBool,
    pub(super) registration_fired: AtomicBool,
    pub(super) cancel_dispatched: AtomicBool,
    pub(super) reactor_active: AtomicBool,
    pub(super) reactor_fd: AtomicI32,
    pub(super) handlers: Mutex<SourceHandlers>,
    pub(super) timer_cfg: Mutex<TimerConfig>,
}

impl Drop for DispatchSource {
    fn drop(&mut self) {
        let fd = self.reactor_fd.swap(-1, Ordering::AcqRel);
        if fd >= 0 {
            if self.source_kind == SourceKind::MachRecv {
                crate::mach::unregister_port_wake_fd(self.handle as u32, fd);
            }
            unsafe {
                let _ = close(fd);
            }
        }
        if let Ok(mut h) = self.handlers.lock() {
            if let Handler::Block(b) = h.event {
                block_release(b as *mut c_void);
            }
            if let Handler::Block(b) = h.cancel {
                block_release(b as *mut c_void);
            }
            if let Handler::Block(b) = h.registration {
                block_release(b as *mut c_void);
            }
            h.event = Handler::None;
            h.cancel = Handler::None;
            h.registration = Handler::None;
        }
        let tq = self.target_queue.load(Ordering::Acquire);
        if tq != 0 {
            release_queue_if_custom(tq);
        }
    }
}

pub(super) unsafe fn drop_dispatch_object(obj: *mut c_void, kind: DispatchKind) {
    unsafe {
        match kind {
            DispatchKind::Queue => drop(Box::from_raw(obj as *mut DispatchQueue)),
            DispatchKind::Source => drop(Box::from_raw(obj as *mut DispatchSource)),
            DispatchKind::Semaphore => drop(Box::from_raw(obj as *mut DispatchSemaphore)),
            DispatchKind::Group => drop(Box::from_raw(obj as *mut DispatchGroup)),
            DispatchKind::Data => drop(Box::from_raw(obj as *mut DispatchData)),
        }
    }
}

pub extern "C" fn dispatch_retain(obj: *mut c_void) {
    if let Some(hdr) = unsafe { as_dispatch_header(obj) } {
        hdr.refcount.fetch_add(1, Ordering::Relaxed);
    }
}

pub extern "C" fn dispatch_release(obj: *mut c_void) {
    let kind = {
        let Some(hdr) = (unsafe { as_dispatch_header(obj) }) else {
            return;
        };
        if hdr.refcount.fetch_sub(1, Ordering::AcqRel) != 1 {
            return;
        }
        let fin_addr = hdr.finalizer.load(Ordering::Acquire);
        if fin_addr != 0 {
            let ctx = hdr.ctx.load(Ordering::Acquire) as *mut c_void;
            let f: extern "C" fn(*mut c_void) = unsafe { core::mem::transmute(fin_addr) };
            f(ctx);
        }
        hdr.kind
    };
    unsafe {
        drop_dispatch_object(obj, kind);
    }
}

pub extern "C" fn dispatch_set_context(obj: *mut c_void, ctx: *mut c_void) {
    if let Some(hdr) = unsafe { as_dispatch_header(obj) } {
        hdr.ctx.store(ctx as usize, Ordering::Release);
    }
}

pub extern "C" fn dispatch_get_context(obj: *const c_void) -> *mut c_void {
    if let Some(hdr) = unsafe { as_dispatch_header(obj) } {
        hdr.ctx.load(Ordering::Acquire) as *mut c_void
    } else {
        core::ptr::null_mut()
    }
}

pub extern "C" fn dispatch_set_finalizer_f(
    obj: *mut c_void,
    finalizer: Option<extern "C" fn(*mut c_void)>,
) {
    if let Some(hdr) = unsafe { as_dispatch_header(obj) } {
        let addr = finalizer.map(|f| f as usize).unwrap_or(0);
        hdr.finalizer.store(addr, Ordering::Release);
    }
}

// ============================================================================
// Task Queuing, Worker Pool, Serial Queues & Main Queue
// ============================================================================

pub(super) enum QueuedTask {
    Func {
        func: extern "C" fn(*mut c_void),
        ctx: usize,
        sync_done: Option<Arc<(Mutex<bool>, Condvar)>>,
        retain_queue: usize,
    },
    Block {
        block: usize,
        sync_done: Option<Arc<(Mutex<bool>, Condvar)>>,
        retain_queue: usize,
    },
    SerialDrain {
        queue: usize,
    },
    SourceEvent {
        source: usize,
    },
    SourceCancel {
        source: usize,
    },
    SourceRegistration {
        source: usize,
    },
}

pub(super) static MAIN_QUEUE_TASKS: Mutex<VecDeque<QueuedTask>> = Mutex::new(VecDeque::new());

pub(super) struct PoolState {
    pub(super) tasks: VecDeque<(QueuedTask, usize)>,
    pub(super) idle_workers: usize,
    pub(super) total_workers: usize,
}

pub(super) struct WorkerPool {
    pub(super) state: Mutex<PoolState>,
    pub(super) cvar: Condvar,
}

pub(super) static WORKER_POOL: OnceLock<Arc<WorkerPool>> = OnceLock::new();

pub(super) fn global_pool() -> &'static Arc<WorkerPool> {
    WORKER_POOL.get_or_init(|| {
        Arc::new(WorkerPool {
            state: Mutex::new(PoolState {
                tasks: VecDeque::new(),
                idle_workers: 0,
                total_workers: 0,
            }),
            cvar: Condvar::new(),
        })
    })
}

pub(super) fn submit_to_pool(task: QueuedTask, queue_ptr: usize) {
    let pool = global_pool();
    let mut g = pool.state.lock().unwrap();
    g.tasks.push_back((task, queue_ptr));
    if g.idle_workers > 0 {
        pool.cvar.notify_one();
    } else if g.total_workers < 32 {
        g.total_workers += 1;
        let pool_ref = Arc::clone(pool);
        let _ = std::thread::Builder::new()
            .name("macrun-gcd-worker".to_string())
            .spawn(move || {
                let _alt_stack = crate::GuestAltStackGuard::install_if_needed();
                let _ = crate::init_thread_tsd();
                loop {
                    let item = {
                        let mut guard = pool_ref.state.lock().unwrap();
                        loop {
                            if let Some(pair) = guard.tasks.pop_front() {
                                break Some(pair);
                            }
                            guard.idle_workers += 1;
                            if guard.total_workers > 8 {
                                let (ng, res) = pool_ref
                                    .cvar
                                    .wait_timeout(guard, Duration::from_secs(30))
                                    .unwrap();
                                guard = ng;
                                guard.idle_workers -= 1;
                                if res.timed_out() && guard.tasks.is_empty() && guard.total_workers > 8 {
                                    guard.total_workers -= 1;
                                    break None;
                                }
                            } else {
                                guard = pool_ref.cvar.wait(guard).unwrap();
                                guard.idle_workers -= 1;
                            }
                        }
                    };
                    let Some((task, q_ptr)) = item else {
                        return;
                    };
                    run_task_with_queue(task, q_ptr);
                }
            });
    } else {
        pool.cvar.notify_one();
    }
}

pub(super) fn invoke_copied_block(block: usize) {
    if block == 0 {
        return;
    }
    let b = unsafe { &*(block as *const BlockLiteral) };
    (b.invoke)(block as *mut c_void);
    block_release(block as *mut c_void);
}

pub(super) fn run_source_handler(src: &DispatchSource, handler: Handler) -> bool {
    match handler {
        Handler::None => false,
        Handler::Func(fn_addr) => {
            if fn_addr == 0 {
                return false;
            }
            let ctx = dispatch_get_context((src as *const DispatchSource) as *const c_void);
            let f: extern "C" fn(*mut c_void) = unsafe { core::mem::transmute(fn_addr) };
            f(ctx);
            true
        }
        Handler::Block(blk_addr) => {
            if blk_addr == 0 {
                return false;
            }
            let retained = block_copy(blk_addr as *mut c_void);
            if !retained.is_null() {
                let b = unsafe { &*(retained as *const BlockLiteral) };
                (b.invoke)(retained);
                block_release(retained);
            }
            true
        }
    }
}

pub(super) fn run_task_with_queue(task: QueuedTask, queue_ptr: usize) {
    let _ = crate::init_thread_tsd();
    let _guard = CurrentQueueGuard::enter(queue_ptr);

    match task {
        QueuedTask::Func {
            func,
            ctx,
            sync_done,
            retain_queue,
        } => {
            func(ctx as *mut c_void);
            if let Some(done) = sync_done {
                let (m, cv) = &*done;
                *m.lock().unwrap() = true;
                cv.notify_all();
            }
            if retain_queue != 0 {
                release_queue_if_custom(retain_queue);
            }
        }
        QueuedTask::Block {
            block,
            sync_done,
            retain_queue,
        } => {
            invoke_copied_block(block);
            if let Some(done) = sync_done {
                let (m, cv) = &*done;
                *m.lock().unwrap() = true;
                cv.notify_all();
            }
            if retain_queue != 0 {
                release_queue_if_custom(retain_queue);
            }
        }
        QueuedTask::SerialDrain { queue } => {
            loop {
                let next_task = {
                    let Some(q) = (unsafe { as_dispatch_queue(queue as *const c_void) }) else {
                        break;
                    };
                    let mut st = q.serial.lock().unwrap();
                    if let Some(t) = st.tasks.pop_front() {
                        Some(t)
                    } else {
                        st.running = false;
                        None
                    }
                };
                let Some(t) = next_task else {
                    break;
                };
                run_task_with_queue(t, queue);
            }
            release_queue_if_custom(queue);
        }
        QueuedTask::SourceRegistration { source } => {
            if let Some(src) = unsafe { as_dispatch_source(source as *const c_void) } {
                if !src.canceled.load(Ordering::Acquire) {
                    let h = src.handlers.lock().unwrap().registration;
                    let _ = run_source_handler(src, h);
                }
            }
            dispatch_release(source as *mut c_void);
        }
        QueuedTask::SourceCancel { source } => {
            if let Some(src) = unsafe { as_dispatch_source(source as *const c_void) } {
                let h = src.handlers.lock().unwrap().cancel;
                let _ = run_source_handler(src, h);
            }
            dispatch_release(source as *mut c_void);
        }
        QueuedTask::SourceEvent { source } => {
            if let Some(src) = unsafe { as_dispatch_source(source as *const c_void) } {
                let mut ran_handler = false;
                let canceled = src.canceled.load(Ordering::Acquire);
                let suspended = src.suspend_count.load(Ordering::Acquire) > 0;
                if !canceled && !suspended {
                    match src.source_kind {
                        SourceKind::DataAdd | SourceKind::Timer => {
                            let val = src.data.swap(0, Ordering::AcqRel);
                            if val != 0 {
                                src.delivered_data.store(val, Ordering::Release);
                                let h = src.handlers.lock().unwrap().event;
                                ran_handler = run_source_handler(src, h);
                                src.delivered_data.store(0, Ordering::Release);
                            }
                        }
                        _ => {
                            let h = src.handlers.lock().unwrap().event;
                            ran_handler = run_source_handler(src, h);
                        }
                    }
                }

                src.in_flight.store(false, Ordering::SeqCst);

                if !src.canceled.load(Ordering::Acquire)
                    && src.suspend_count.load(Ordering::Acquire) <= 0
                {
                    match src.source_kind {
                        SourceKind::MachRecv => {
                            if ran_handler
                                && crate::mach::port_has_pending_msg(src.handle as u32)
                            {
                                let efd = src.reactor_fd.load(Ordering::Acquire);
                                wake_eventfd(efd);
                            }
                        }
                        SourceKind::DataAdd => {
                            if ran_handler && src.data.load(Ordering::Acquire) != 0 {
                                let efd = src.reactor_fd.load(Ordering::Acquire);
                                wake_eventfd(efd);
                            }
                        }
                        SourceKind::Timer => {
                            if ran_handler && src.data.load(Ordering::Acquire) != 0 {
                                rearm_timer_or_notify(src);
                            }
                        }
                        SourceKind::Read | SourceKind::Write => {
                            if ran_handler {
                                rearm_rw_source(src);
                            }
                        }
                        _ => {}
                    }
                }
            }
            dispatch_release(source as *mut c_void);
        }
    }
}

#[inline]
pub(super) fn wake_eventfd(efd: c_int) {
    if efd >= 0 {
        let val: u64 = 1;
        unsafe {
            let _ = raw_syscall3(NR_WRITE, efd as u64, (&raw const val) as u64, 8);
        }
    }
}

pub(super) fn effective_queue_ptr(queue: *const c_void) -> usize {
    if queue.is_null() {
        return (&raw const DISPATCH_GLOBAL_CONCURRENT_Q) as usize;
    }
    if unsafe { as_dispatch_queue(queue) }.is_some() {
        return queue as usize;
    }
    if queue as usize == (&raw const DISPATCH_MAIN_Q) as usize {
        (&raw const DISPATCH_MAIN_Q) as usize
    } else {
        (&raw const DISPATCH_GLOBAL_CONCURRENT_Q) as usize
    }
}

pub(super) fn enqueue_task(queue_ptr: usize, task: QueuedTask) {
    let main_q = (&raw const DISPATCH_MAIN_Q) as usize;
    let global_q = (&raw const DISPATCH_GLOBAL_CONCURRENT_Q) as usize;
    if queue_ptr == main_q {
        MAIN_QUEUE_TASKS.lock().unwrap().push_back(task);
        return;
    }
    if queue_ptr == global_q || queue_ptr == 0 {
        submit_to_pool(task, global_q);
        return;
    }
    if let Some(q) = unsafe { as_dispatch_queue(queue_ptr as *const c_void) } {
        let tq = q.target_queue.load(Ordering::Acquire);
        if q.concurrent {
            if tq == main_q {
                MAIN_QUEUE_TASKS.lock().unwrap().push_back(task);
            } else {
                submit_to_pool(task, queue_ptr);
            }
        } else {
            let mut st = q.serial.lock().unwrap();
            st.tasks.push_back(task);
            if !st.running {
                st.running = true;
                drop(st);
                retain_queue_if_custom(queue_ptr);
                if tq == main_q {
                    MAIN_QUEUE_TASKS
                        .lock()
                        .unwrap()
                        .push_back(QueuedTask::SerialDrain { queue: queue_ptr });
                } else {
                    submit_to_pool(QueuedTask::SerialDrain { queue: queue_ptr }, queue_ptr);
                }
            }
        }
        return;
    }
    submit_to_pool(task, global_q);
}

pub fn drain_main_queue() -> usize {
    let tasks: Vec<QueuedTask> = {
        let mut q = MAIN_QUEUE_TASKS.lock().unwrap();
        if q.is_empty() {
            return 0;
        }
        q.drain(..).collect()
    };
    let count = tasks.len();
    let _ = crate::init_thread_tsd();
    let main_q = (&raw const DISPATCH_MAIN_Q) as usize;
    for task in tasks {
        run_task_with_queue(task, main_q);
    }
    count
}
