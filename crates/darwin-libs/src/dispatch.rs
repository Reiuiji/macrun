//! `libdispatch` (GCD), `CommonCrypto` RNG, and Itanium C++ ABI runtime helpers.

use std::cell::Cell;
use std::collections::{HashMap, VecDeque};
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use darwin_abi::stat::Timespec;
use darwin_sys::linux::{
    NR_KILL, NR_WRITE, decode_linux_ret, raw_syscall2, raw_syscall3,
};

#[link(name = "c")]
unsafe extern "C" {
    fn malloc(size: usize) -> *mut c_void;
    fn calloc(nmemb: usize, size: usize) -> *mut c_void;
    fn free(ptr: *mut c_void);
    fn aligned_alloc(alignment: usize, size: usize) -> *mut c_void;

    fn epoll_create1(flags: c_int) -> c_int;
    fn epoll_ctl(epfd: c_int, op: c_int, fd: c_int, event: *mut EpollEvent) -> c_int;
    fn epoll_wait(epfd: c_int, events: *mut EpollEvent, maxevents: c_int, timeout: c_int) -> c_int;
    fn eventfd(initval: u32, flags: c_int) -> c_int;
    fn timerfd_create(clockid: c_int, flags: c_int) -> c_int;
    fn timerfd_settime(
        fd: c_int,
        flags: c_int,
        new_value: *const ITimerSpec,
        old_value: *mut ITimerSpec,
    ) -> c_int;
    fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;
    fn close(fd: c_int) -> c_int;
    fn ioctl(fd: c_int, request: usize, ...) -> c_int;
    fn clock_gettime(clk_id: c_int, tp: *mut Timespec) -> c_int;
}

const EPOLLIN: u32 = 0x001;
const EPOLLOUT: u32 = 0x004;
const EPOLLERR: u32 = 0x008;
const EPOLLHUP: u32 = 0x010;
const EPOLLONESHOT: u32 = 1 << 30;
const EPOLL_CTL_ADD: c_int = 1;
const EPOLL_CTL_DEL: c_int = 2;
const EPOLL_CTL_MOD: c_int = 3;
const EPOLL_CLOEXEC: c_int = 0o2000000;
const EFD_CLOEXEC: c_int = 0o2000000;
const EFD_NONBLOCK: c_int = 0o4000;
const TFD_NONBLOCK: c_int = 0o4000;
const TFD_CLOEXEC: c_int = 0o2000000;
const CLOCK_REALTIME: c_int = 0;
const CLOCK_MONOTONIC: c_int = 1;
const NR_PIDFD_OPEN: u64 = 434;
const LINUX_ESRCH: i32 = 3;
const FIONREAD: usize = 0x541b;
const DISPATCH_PROC_EXIT: usize = 0x8000_0000;
const WALLTIME_THRESHOLD_NS: u64 = 1_000_000_000_000_000_000;

#[cfg_attr(target_arch = "x86_64", repr(C, packed))]
#[cfg_attr(not(target_arch = "x86_64"), repr(C))]
#[derive(Clone, Copy, Default)]
struct EpollEvent {
    events: u32,
    data: u64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct ITimerSpec {
    it_interval: Timespec,
    it_value: Timespec,
}

// ============================================================================
// Blocks runtime (`_Block_copy` / `_Block_release`)
// ============================================================================

const BLOCK_REFCOUNT_MASK: i32 = 0xffff;
const BLOCK_DEALLOCATING: i32 = 0x0001;
const BLOCK_IS_NOESCAPE: i32 = 1 << 23;
const BLOCK_NEEDS_FREE: i32 = 1 << 24;
const BLOCK_HAS_COPY_DISPOSE: i32 = 1 << 25;
const BLOCK_IS_GLOBAL: i32 = 1 << 28;

#[repr(C)]
struct BlockDescriptor {
    reserved: usize,
    size: usize,
}

#[repr(C)]
struct BlockLiteral {
    isa: *const c_void,
    flags: AtomicI32,
    reserved: i32,
    invoke: extern "C" fn(*mut c_void),
    descriptor: *const BlockDescriptor,
}

pub extern "C" fn block_copy(block: *mut c_void) -> *mut c_void {
    if block.is_null() {
        return core::ptr::null_mut();
    }
    let blk = unsafe { &*(block as *const BlockLiteral) };
    let flags = blk.flags.load(Ordering::Acquire);
    if (flags & BLOCK_IS_GLOBAL) != 0 {
        return block;
    }
    if (flags & BLOCK_NEEDS_FREE) != 0 {
        loop {
            let cur = blk.flags.load(Ordering::Acquire);
            if (cur & BLOCK_DEALLOCATING) != 0 {
                return block;
            }
            let rc = cur & BLOCK_REFCOUNT_MASK;
            let new_rc = rc.saturating_add(2).min(BLOCK_REFCOUNT_MASK - 1);
            let next = (cur & !BLOCK_REFCOUNT_MASK) | new_rc;
            if blk
                .flags
                .compare_exchange_weak(cur, next, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                return block;
            }
        }
    }
    if blk.descriptor.is_null() {
        return block;
    }
    let desc = unsafe { &*blk.descriptor };
    let size = desc.size;
    if !(32..=65536).contains(&size) {
        return block;
    }
    let heap = unsafe { calloc(1, size) };
    if heap.is_null() {
        return core::ptr::null_mut();
    }
    unsafe {
        core::ptr::copy_nonoverlapping(block as *const u8, heap as *mut u8, size);
        let hblk = &*(heap as *const BlockLiteral);
        let new_flags =
            (flags & !(BLOCK_IS_NOESCAPE | BLOCK_REFCOUNT_MASK)) | BLOCK_NEEDS_FREE | 2;
        hblk.flags.store(new_flags, Ordering::Release);
    }
    if (flags & BLOCK_HAS_COPY_DISPOSE) != 0 {
        let copy_helper = unsafe { *((blk.descriptor as *const usize).add(2)) };
        if copy_helper != 0 {
            let f: extern "C" fn(*mut c_void, *const c_void) =
                unsafe { core::mem::transmute(copy_helper) };
            f(heap, block);
        }
    }
    heap
}

pub extern "C" fn block_release(block: *mut c_void) {
    if block.is_null() {
        return;
    }
    let blk = unsafe { &*(block as *const BlockLiteral) };
    let mut cur = blk.flags.load(Ordering::Acquire);
    if (cur & BLOCK_IS_GLOBAL) != 0 || (cur & BLOCK_NEEDS_FREE) == 0 {
        return;
    }
    loop {
        if (cur & BLOCK_DEALLOCATING) != 0 {
            return;
        }
        let rc = cur & BLOCK_REFCOUNT_MASK;
        if rc <= 2 {
            let next = (cur & !BLOCK_REFCOUNT_MASK) | BLOCK_DEALLOCATING;
            if blk
                .flags
                .compare_exchange_weak(cur, next, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                if (cur & BLOCK_HAS_COPY_DISPOSE) != 0 && !blk.descriptor.is_null() {
                    let dispose_helper = unsafe { *((blk.descriptor as *const usize).add(3)) };
                    if dispose_helper != 0 {
                        let f: extern "C" fn(*mut c_void) =
                            unsafe { core::mem::transmute(dispose_helper) };
                        f(block);
                    }
                }
                unsafe { free(block) };
                return;
            }
        } else {
            let next = (cur & !BLOCK_REFCOUNT_MASK) | (rc - 2);
            if blk
                .flags
                .compare_exchange_weak(cur, next, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
            {
                return;
            }
        }
        cur = blk.flags.load(Ordering::Acquire);
    }
}

const BLOCK_FIELD_IS_OBJECT: i32 = 3;
const BLOCK_FIELD_IS_BLOCK: i32 = 7;
const BLOCK_FIELD_IS_BYREF: i32 = 8;
const BLOCK_FIELD_IS_WEAK: i32 = 16;
const BLOCK_BYREF_CALLER: i32 = 128;

#[repr(C)]
struct BlockByref {
    isa: *const c_void,
    forwarding: *mut BlockByref,
    flags: AtomicI32,
    size: u32,
    // If BLOCK_HAS_COPY_DISPOSE (1 << 25):
    // +24: byref_keep: extern "C" fn(*mut c_void, *const c_void)
    // +32: byref_dispose: extern "C" fn(*mut c_void)
}

pub extern "C" fn block_object_assign(
    dst_addr: *mut *mut c_void,
    object: *mut c_void,
    flags: c_int,
) {
    if dst_addr.is_null() {
        return;
    }
    let kind = flags & !(BLOCK_BYREF_CALLER | BLOCK_FIELD_IS_WEAK);
    if (flags & BLOCK_BYREF_CALLER) != 0 {
        return;
    }
    if object.is_null() {
        unsafe { *dst_addr = core::ptr::null_mut() };
        return;
    }
    if (flags & BLOCK_FIELD_IS_WEAK) != 0 {
        unsafe { *dst_addr = object };
        return;
    }
    match kind {
        BLOCK_FIELD_IS_OBJECT => {
            let retained = crate::objc::objc_retain(object);
            unsafe { *dst_addr = retained };
        }
        BLOCK_FIELD_IS_BLOCK => {
            let copied = block_copy(object);
            unsafe { *dst_addr = copied };
        }
        BLOCK_FIELD_IS_BYREF => unsafe {
            let byref = object as *mut BlockByref;
            let src = (*byref).forwarding;
            let src_ref = if src.is_null() { byref } else { src };
            let bflags = (*src_ref).flags.load(Ordering::Acquire);
            if (bflags & BLOCK_NEEDS_FREE) != 0 {
                loop {
                    let cur = (*src_ref).flags.load(Ordering::Acquire);
                    if (cur & BLOCK_DEALLOCATING) != 0 {
                        break;
                    }
                    let rc = cur & BLOCK_REFCOUNT_MASK;
                    let new_rc = rc.saturating_add(2).min(BLOCK_REFCOUNT_MASK - 1);
                    let next = (cur & !BLOCK_REFCOUNT_MASK) | new_rc;
                    if (*src_ref)
                        .flags
                        .compare_exchange_weak(cur, next, Ordering::AcqRel, Ordering::Acquire)
                        .is_ok()
                    {
                        break;
                    }
                }
                *dst_addr = src_ref as *mut c_void;
                return;
            }
            let size = (*src_ref).size as usize;
            if !(24..=65536).contains(&size) {
                *dst_addr = src_ref as *mut c_void;
                return;
            }
            let heap = calloc(1, size) as *mut BlockByref;
            if heap.is_null() {
                *dst_addr = core::ptr::null_mut();
                return;
            }
            core::ptr::copy_nonoverlapping(src_ref as *const u8, heap as *mut u8, size);
            (*heap).forwarding = heap;
            (*src_ref).forwarding = heap;
            // Start with refcount = 2 (encoded as 4): one ref for the original stack scope's
            // compiler-emitted `_Block_object_dispose` and one ref for this copied block.
            let new_flags = (bflags & !BLOCK_REFCOUNT_MASK) | BLOCK_NEEDS_FREE | 4;
            (*heap).flags.store(new_flags, Ordering::Release);
            if (bflags & BLOCK_HAS_COPY_DISPOSE) != 0 && size >= 40 {
                let keep = *((src_ref as *const usize).add(3));
                if keep != 0 {
                    let f: extern "C" fn(*mut c_void, *const c_void) = core::mem::transmute(keep);
                    f(heap as *mut c_void, src_ref as *const c_void);
                }
            }
            *dst_addr = heap as *mut c_void;
        },
        _ => unsafe {
            *dst_addr = object;
        },
    }
}

pub extern "C" fn block_object_dispose(object: *mut c_void, flags: c_int) {
    if object.is_null() || (flags & BLOCK_BYREF_CALLER) != 0 || (flags & BLOCK_FIELD_IS_WEAK) != 0 {
        return;
    }
    let kind = flags & !(BLOCK_BYREF_CALLER | BLOCK_FIELD_IS_WEAK);
    match kind {
        BLOCK_FIELD_IS_OBJECT => {
            crate::objc::objc_release(object);
        }
        BLOCK_FIELD_IS_BLOCK => {
            block_release(object);
        }
        BLOCK_FIELD_IS_BYREF => unsafe {
            let byref = object as *mut BlockByref;
            let src = (*byref).forwarding;
            let src_ref = if src.is_null() { byref } else { src };
            let mut cur = (*src_ref).flags.load(Ordering::Acquire);
            if (cur & BLOCK_NEEDS_FREE) == 0 {
                return;
            }
            loop {
                if (cur & BLOCK_DEALLOCATING) != 0 {
                    return;
                }
                let rc = cur & BLOCK_REFCOUNT_MASK;
                if rc <= 2 {
                    let next = (cur & !BLOCK_REFCOUNT_MASK) | BLOCK_DEALLOCATING;
                    if (*src_ref)
                        .flags
                        .compare_exchange_weak(cur, next, Ordering::AcqRel, Ordering::Acquire)
                        .is_ok()
                    {
                        let size = (*src_ref).size as usize;
                        if (cur & BLOCK_HAS_COPY_DISPOSE) != 0 && size >= 40 {
                            let disp = *((src_ref as *const usize).add(4));
                            if disp != 0 {
                                let f: extern "C" fn(*mut c_void) = core::mem::transmute(disp);
                                f(src_ref as *mut c_void);
                            }
                        }
                        free(src_ref as *mut c_void);
                        return;
                    }
                } else {
                    let next = (cur & !BLOCK_REFCOUNT_MASK) | (rc - 2);
                    if (*src_ref)
                        .flags
                        .compare_exchange_weak(cur, next, Ordering::AcqRel, Ordering::Acquire)
                        .is_ok()
                    {
                        return;
                    }
                }
                cur = (*src_ref).flags.load(Ordering::Acquire);
            }
        },
        _ => {}
    }
}

// ============================================================================
// libdispatch (Grand Central Dispatch) Object Model & Singletons
// ============================================================================

const DISPATCH_MAGIC: u64 = 0x4449_5350_4844_5231;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u32)]
enum DispatchKind {
    Queue = 1,
    Source = 2,
    Semaphore = 3,
    Group = 4,
    Data = 5,
}

#[repr(C)]
struct DispatchHeader {
    magic: u64,
    kind: DispatchKind,
    refcount: AtomicUsize,
    ctx: AtomicUsize,
    finalizer: AtomicUsize,
}

impl DispatchHeader {
    fn new(kind: DispatchKind) -> Self {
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
fn is_valid_dispatch_ptr(ptr: *const c_void) -> bool {
    let addr = ptr as usize;
    addr >= 0x10000 && addr < 0x0000_7fff_ffff_ffff && (addr & 7) == 0
}

#[inline]
fn is_static_singleton(ptr: *const c_void) -> bool {
    let addr = ptr as usize;
    addr == (&raw const DISPATCH_MAIN_Q) as usize
        || addr == (&raw const DISPATCH_GLOBAL_CONCURRENT_Q) as usize
        || addr == (&raw const DISPATCH_QUEUE_ATTR_CONCURRENT) as usize
        || addr == (&raw const OS_ACTIVITY_CURRENT) as usize
        || addr == (&raw const OS_LOG_DEFAULT) as usize
}

unsafe fn as_dispatch_header<'a>(ptr: *const c_void) -> Option<&'a DispatchHeader> {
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

unsafe fn as_dispatch_queue<'a>(ptr: *const c_void) -> Option<&'a DispatchQueue> {
    let hdr = unsafe { as_dispatch_header(ptr)? };
    if hdr.kind == DispatchKind::Queue {
        Some(unsafe { &*(ptr as *const DispatchQueue) })
    } else {
        None
    }
}

unsafe fn as_dispatch_source<'a>(ptr: *const c_void) -> Option<&'a DispatchSource> {
    let hdr = unsafe { as_dispatch_header(ptr)? };
    if hdr.kind == DispatchKind::Source {
        Some(unsafe { &*(ptr as *const DispatchSource) })
    } else {
        None
    }
}

unsafe fn as_dispatch_semaphore<'a>(ptr: *const c_void) -> Option<&'a DispatchSemaphore> {
    let hdr = unsafe { as_dispatch_header(ptr)? };
    if hdr.kind == DispatchKind::Semaphore {
        Some(unsafe { &*(ptr as *const DispatchSemaphore) })
    } else {
        None
    }
}

unsafe fn as_dispatch_group<'a>(ptr: *const c_void) -> Option<&'a DispatchGroup> {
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
    static CURRENT_DISPATCH_QUEUE: Cell<usize> = const { Cell::new(0) };
}

struct CurrentQueueGuard {
    prev: usize,
}

impl CurrentQueueGuard {
    fn enter(q: usize) -> Self {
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
fn retain_queue_if_custom(queue: usize) {
    if unsafe { as_dispatch_queue(queue as *const c_void) }.is_some() {
        dispatch_retain(queue as *mut c_void);
    }
}

#[inline]
fn release_queue_if_custom(queue: usize) {
    if unsafe { as_dispatch_queue(queue as *const c_void) }.is_some() {
        dispatch_release(queue as *mut c_void);
    }
}

// ============================================================================
// Object Types
// ============================================================================

struct SerialState {
    tasks: VecDeque<QueuedTask>,
    running: bool,
}

#[repr(C)]
struct DispatchQueue {
    header: DispatchHeader,
    label_cstr: CString,
    concurrent: bool,
    target_queue: AtomicUsize,
    serial: Mutex<SerialState>,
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
struct DispatchSemaphore {
    header: DispatchHeader,
    count: Mutex<isize>,
    cvar: Condvar,
}

struct GroupState {
    count: isize,
    waiters: Vec<(usize, QueuedTask)>,
}

#[repr(C)]
struct DispatchGroup {
    header: DispatchHeader,
    state: Mutex<GroupState>,
    cvar: Condvar,
}

#[repr(C)]
struct DispatchData {
    header: DispatchHeader,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SourceKind {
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
enum Handler {
    None,
    Block(usize),
    Func(usize),
}

struct SourceHandlers {
    event: Handler,
    cancel: Handler,
    registration: Handler,
}

#[derive(Clone, Copy, Default)]
struct TimerConfig {
    start: u64,
    interval: u64,
    configured: bool,
}

#[repr(C)]
struct DispatchSource {
    header: DispatchHeader,
    source_kind: SourceKind,
    handle: usize,
    mask: usize,
    target_queue: AtomicUsize,
    suspend_count: AtomicIsize,
    canceled: AtomicBool,
    data: AtomicUsize,
    delivered_data: AtomicUsize,
    in_flight: AtomicBool,
    registration_fired: AtomicBool,
    cancel_dispatched: AtomicBool,
    reactor_active: AtomicBool,
    reactor_fd: AtomicI32,
    handlers: Mutex<SourceHandlers>,
    timer_cfg: Mutex<TimerConfig>,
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

unsafe fn drop_dispatch_object(obj: *mut c_void, kind: DispatchKind) {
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

enum QueuedTask {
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

static MAIN_QUEUE_TASKS: Mutex<VecDeque<QueuedTask>> = Mutex::new(VecDeque::new());

struct PoolState {
    tasks: VecDeque<(QueuedTask, usize)>,
    idle_workers: usize,
    total_workers: usize,
}

struct WorkerPool {
    state: Mutex<PoolState>,
    cvar: Condvar,
}

static WORKER_POOL: OnceLock<Arc<WorkerPool>> = OnceLock::new();

fn global_pool() -> &'static Arc<WorkerPool> {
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

fn submit_to_pool(task: QueuedTask, queue_ptr: usize) {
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

fn invoke_copied_block(block: usize) {
    if block == 0 {
        return;
    }
    let b = unsafe { &*(block as *const BlockLiteral) };
    (b.invoke)(block as *mut c_void);
    block_release(block as *mut c_void);
}

fn run_source_handler(src: &DispatchSource, handler: Handler) -> bool {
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

fn run_task_with_queue(task: QueuedTask, queue_ptr: usize) {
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
fn wake_eventfd(efd: c_int) {
    if efd >= 0 {
        let val: u64 = 1;
        unsafe {
            let _ = raw_syscall3(NR_WRITE, efd as u64, (&raw const val) as u64, 8);
        }
    }
}

fn effective_queue_ptr(queue: *const c_void) -> usize {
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

fn enqueue_task(queue_ptr: usize, task: QueuedTask) {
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

fn timeout_to_duration(when: u64) -> Option<Duration> {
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

static DISPATCH_DATA_BYTES: Mutex<Option<HashMap<usize, Vec<u8>>>> = Mutex::new(None);
static QUEUE_SPECIFICS: Mutex<Option<HashMap<(usize, usize), usize>>> = Mutex::new(None);
static DISPATCH_IO_FDS: Mutex<Option<HashMap<usize, c_int>>> = Mutex::new(None);

pub extern "C" fn dispatch_queue_set_specific(
    queue: *mut c_void,
    key: *const c_void,
    context: *mut c_void,
    _destructor: *const c_void,
) {
    if queue.is_null() || key.is_null() {
        return;
    }
    let mut guard = QUEUE_SPECIFICS.lock().unwrap();
    let map = guard.get_or_insert_with(HashMap::new);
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
    QUEUE_SPECIFICS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&(queue as usize, key as usize)).copied())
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
    DISPATCH_DATA_BYTES
        .lock()
        .unwrap()
        .get_or_insert_with(HashMap::new)
        .insert(ptr as usize, bytes);
    ptr
}

pub extern "C" fn dispatch_data_get_size(data: *const c_void) -> usize {
    if data.is_null() {
        return 0;
    }
    DISPATCH_DATA_BYTES
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&(data as usize)).map(|v| v.len()))
        .unwrap_or(0)
}

pub extern "C" fn dispatch_data_create_concat(
    data1: *const c_void,
    data2: *const c_void,
) -> *mut c_void {
    let mut combined = Vec::new();
    {
        let guard = DISPATCH_DATA_BYTES.lock().unwrap();
        if let Some(m) = guard.as_ref() {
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
    DISPATCH_DATA_BYTES
        .lock()
        .unwrap()
        .get_or_insert_with(HashMap::new)
        .insert(ptr as usize, combined);
    ptr
}

pub extern "C" fn dispatch_data_create_map(
    data: *const c_void,
    buffer_ptr: *mut *const c_void,
    size_ptr: *mut usize,
) -> *mut c_void {
    let bytes = DISPATCH_DATA_BYTES
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&(data as usize)).cloned())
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
    DISPATCH_DATA_BYTES
        .lock()
        .unwrap()
        .get_or_insert_with(HashMap::new)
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
    DISPATCH_IO_FDS
        .lock()
        .unwrap()
        .get_or_insert_with(HashMap::new)
        .insert(ptr as usize, fd);
    ptr
}

pub extern "C" fn dispatch_io_get_descriptor(channel: *const c_void) -> c_int {
    if channel.is_null() {
        return -1;
    }
    DISPATCH_IO_FDS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&(channel as usize)).copied())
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

// ============================================================================
// `dispatch_source_*` & Epoll Reactor
// ============================================================================

struct Reactor {
    epfd: c_int,
    sources: Mutex<HashMap<c_int, usize>>,
}

static REACTOR: OnceLock<Reactor> = OnceLock::new();

fn get_reactor() -> &'static Reactor {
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

fn drain_fd_u64(fd: c_int) -> u64 {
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

fn reactor_loop() {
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

fn ns_to_timespec(ns: u64) -> Timespec {
    Timespec {
        tv_sec: (ns / 1_000_000_000) as i64,
        tv_nsec: (ns % 1_000_000_000) as i64,
    }
}

fn apply_timerfd_config(tfd: c_int, cfg: TimerConfig) {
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

fn rearm_timer_or_notify(src: &DispatchSource) {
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

fn rearm_rw_source(src: &DispatchSource) {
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

fn activate_source(src_ptr: usize) {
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

fn replace_handler(slot: &mut Handler, new_handler: Handler) {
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

// ============================================================================
// Itanium C++ ABI runtime helpers (`libc++.1.dylib` / `libc++abi.dylib`)
// ============================================================================

pub extern "C" fn cpp_new(size: usize) -> *mut c_void {
    unsafe { malloc(size.max(1)) }
}

pub extern "C" fn cpp_new_aligned(size: usize, align: usize) -> *mut c_void {
    let a = align.max(8);
    let rounded = (size.max(1) + a - 1) & !(a - 1);
    unsafe { aligned_alloc(a, rounded) }
}

pub extern "C" fn cpp_delete(ptr: *mut c_void) {
    if !ptr.is_null() {
        unsafe { free(ptr) };
    }
}

pub extern "C" fn cpp_delete_sized(ptr: *mut c_void, _size: usize) {
    cpp_delete(ptr);
}

pub extern "C" fn cpp_delete_aligned(ptr: *mut c_void, _align: usize) {
    cpp_delete(ptr);
}

pub extern "C" fn cpp_delete_sized_aligned(ptr: *mut c_void, _size: usize, _align: usize) {
    cpp_delete(ptr);
}

pub extern "C" fn cxa_guard_acquire(guard: *mut u64) -> c_int {
    if guard.is_null() {
        return 0;
    }
    let first_byte = unsafe { &*(guard as *const std::sync::atomic::AtomicU8) };
    if first_byte.load(Ordering::Acquire) != 0 {
        return 0;
    }
    1
}

pub extern "C" fn cxa_guard_release(guard: *mut u64) {
    if !guard.is_null() {
        let first_byte = unsafe { &*(guard as *const std::sync::atomic::AtomicU8) };
        first_byte.store(1, Ordering::Release);
    }
}

pub extern "C" fn cxa_guard_abort(_guard: *mut u64) {}

pub extern "C" fn cxa_pure_virtual() -> ! {
    darwin_dyld::crash::set_abort_reason("pure virtual method called (__cxa_pure_virtual)");
    eprintln!("[macrun] fatal: pure virtual method called (__cxa_pure_virtual)");
    std::process::abort();
}

#[unsafe(no_mangle)]
pub static OS_LOG_DEFAULT: [u64; 4] = [0; 4];

pub extern "C" fn os_log_create(_sub: *const c_void, _cat: *const c_void) -> *const c_void {
    (&raw const OS_LOG_DEFAULT) as *const c_void
}

pub extern "C" fn os_log_type_enabled(_oslog: *const c_void, _log_type: u8) -> u8 {
    0
}

pub extern "C" fn os_log_noop() {}

pub extern "C" fn os_activity_create(
    _description: *const c_char,
    _parent: *mut c_void,
    _flags: u32,
) -> *mut c_void {
    (&raw const OS_ACTIVITY_CURRENT) as *mut c_void
}

pub extern "C" fn os_activity_scope_enter(_activity: *mut c_void, _state: *mut c_void) {}

pub extern "C" fn os_activity_scope_leave(_state: *mut c_void) {}

pub extern "C" fn os_signpost_enabled(_log: *const c_void) -> u8 {
    0
}

pub extern "C" fn os_signpost_emit_with_name_impl() {}

pub fn register_symbols(s: &mut HashMap<&'static str, usize>) {
    macro_rules! reg {
        ($name:expr, $ptr:expr) => {
            s.insert($name, $ptr as *const () as usize);
        };
    }

    // GCD / CommonCrypto
    reg!("__dispatch_main_q", &raw const DISPATCH_MAIN_Q);
    reg!("__dispatch_queue_attr_concurrent", &raw const DISPATCH_QUEUE_ATTR_CONCURRENT);
    reg!("__dispatch_source_type_timer", &raw const DISPATCH_SOURCE_TYPE_TIMER);
    reg!("__dispatch_source_type_read", &raw const DISPATCH_SOURCE_TYPE_READ);
    reg!("__dispatch_source_type_write", &raw const DISPATCH_SOURCE_TYPE_WRITE);
    reg!("__dispatch_source_type_vnode", &raw const DISPATCH_SOURCE_TYPE_VNODE);
    reg!("__dispatch_source_type_signal", &raw const DISPATCH_SOURCE_TYPE_SIGNAL);
    reg!("__dispatch_source_type_data_add", &raw const DISPATCH_SOURCE_TYPE_DATA_ADD);
    reg!("__dispatch_source_type_mach_recv", &raw const DISPATCH_SOURCE_TYPE_MACH_RECV);
    reg!("__dispatch_source_type_memorypressure", &raw const DISPATCH_SOURCE_TYPE_MEMORYPRESSURE);
    reg!("__dispatch_source_type_proc", &raw const DISPATCH_SOURCE_TYPE_PROC);
    reg!("_dispatch_once", dispatch_once);
    reg!("_dispatch_once_f", dispatch_once_f);
    reg!("_dispatch_main", dispatch_main);
    reg!("_dispatch_get_global_queue", dispatch_get_global_queue);
    reg!("_dispatch_get_current_queue", dispatch_get_current_queue);
    reg!("_dispatch_queue_create", dispatch_queue_create);
    reg!("_dispatch_queue_create_with_target", dispatch_queue_create_with_target);
    reg!("_dispatch_queue_get_label", dispatch_queue_get_label);
    reg!("_dispatch_queue_attr_make_with_qos_class", dispatch_queue_attr_make);
    reg!("_dispatch_queue_attr_make_with_autorelease_frequency", dispatch_queue_attr_make);
    reg!("_dispatch_set_target_queue", dispatch_set_target_queue);
    reg!("_dispatch_sync", dispatch_sync);
    reg!("_dispatch_sync_f", dispatch_sync_f);
    reg!("_dispatch_async", dispatch_async);
    reg!("_dispatch_async_f", dispatch_async_f);
    reg!("_dispatch_barrier_async", dispatch_async);
    reg!("_dispatch_barrier_async_f", dispatch_async_f);
    reg!("_dispatch_barrier_sync", dispatch_sync);
    reg!("_dispatch_barrier_sync_f", dispatch_sync_f);
    reg!("_dispatch_after", dispatch_after);
    reg!("_dispatch_after_f", dispatch_after_f);
    reg!("_dispatch_time", dispatch_time);
    reg!("_dispatch_walltime", dispatch_walltime);
    reg!("_dispatch_semaphore_create", dispatch_semaphore_create);
    reg!("_dispatch_semaphore_wait", dispatch_semaphore_wait);
    reg!("_dispatch_semaphore_signal", dispatch_semaphore_signal);
    reg!("_dispatch_group_create", dispatch_group_create);
    reg!("_dispatch_group_enter", dispatch_group_enter);
    reg!("_dispatch_group_leave", dispatch_group_leave);
    reg!("_dispatch_group_wait", dispatch_group_wait);
    reg!("_dispatch_group_async", dispatch_group_async);
    reg!("_dispatch_group_async_f", dispatch_group_async_f);
    reg!("_dispatch_group_notify", dispatch_group_notify);
    reg!("_dispatch_group_notify_f", dispatch_group_notify_f);
    reg!("_dispatch_source_create", dispatch_source_create);
    reg!("_dispatch_source_merge_data", dispatch_source_merge_data);
    reg!("_dispatch_data_create", dispatch_data_create);
    reg!("_dispatch_data_get_size", dispatch_data_get_size);
    reg!("_dispatch_data_create_concat", dispatch_data_create_concat);
    reg!("_dispatch_data_create_map", dispatch_data_create_map);
    reg!("_dispatch_queue_set_specific", dispatch_queue_set_specific);
    reg!("_dispatch_queue_get_specific", dispatch_queue_get_specific);
    reg!("_dispatch_get_specific", dispatch_get_specific);
    reg!("_dispatch_apply", dispatch_apply);
    reg!("_dispatch_io_create", dispatch_io_create);
    reg!("_dispatch_io_get_descriptor", dispatch_io_get_descriptor);
    reg!("_dispatch_io_read", dispatch_io_read);
    reg!("_dispatch_io_write", dispatch_io_write);
    reg!("_dispatch_io_close", dispatch_io_close);
    reg!("_dispatch_source_set_event_handler", dispatch_source_set_event_handler);
    reg!("_dispatch_source_set_event_handler_f", dispatch_source_set_event_handler_f);
    reg!("_dispatch_source_set_cancel_handler", dispatch_source_set_cancel_handler);
    reg!("_dispatch_source_set_cancel_handler_f", dispatch_source_set_cancel_handler_f);
    reg!("_dispatch_source_set_registration_handler", dispatch_source_set_registration_handler);
    reg!("_dispatch_source_set_registration_handler_f", dispatch_source_set_registration_handler_f);
    reg!("_dispatch_source_set_timer", dispatch_source_set_timer);
    reg!("_dispatch_source_cancel", dispatch_source_cancel);
    reg!("_dispatch_source_testcancel", dispatch_source_testcancel);
    reg!("_dispatch_source_get_handle", dispatch_source_get_handle);
    reg!("_dispatch_source_get_data", dispatch_source_get_data);
    reg!("_dispatch_source_get_mask", dispatch_source_get_mask);
    reg!("_dispatch_resume", dispatch_resume);
    reg!("_dispatch_suspend", dispatch_suspend);
    reg!("_dispatch_set_context", dispatch_set_context);
    reg!("_dispatch_get_context", dispatch_get_context);
    reg!("_dispatch_set_finalizer_f", dispatch_set_finalizer_f);
    reg!("_dispatch_release", dispatch_release);
    reg!("_dispatch_retain", dispatch_retain);
    reg!("_atexit_b", atexit_b);
    reg!("__Block_copy", block_copy);
    reg!("__Block_release", block_release);
    reg!("_CCRandomGenerateBytes", cc_random_generate_bytes);
    reg!("__os_log_default", &raw const OS_LOG_DEFAULT);
    reg!("_os_log_create", os_log_create);
    reg!("__os_log_create", os_log_create);
    reg!("_os_log_type_enabled", os_log_type_enabled);
    reg!("__os_log_impl", os_log_noop);
    reg!("__os_log_internal", os_log_noop);
    reg!("__os_log_error_impl", os_log_noop);
    reg!("__os_log_fault_impl", os_log_noop);
    reg!("__os_log_debug_impl", os_log_noop);
    reg!("_os_release", dispatch_release);
    reg!("__os_activity_current", &raw const OS_ACTIVITY_CURRENT);
    reg!("__os_activity_create", os_activity_create);
    reg!("_os_activity_scope_enter", os_activity_scope_enter);
    reg!("_os_activity_scope_leave", os_activity_scope_leave);
    reg!("_os_signpost_enabled", os_signpost_enabled);
    reg!("__os_signpost_emit_with_name_impl", os_signpost_emit_with_name_impl);

    // C++ new / delete & guards
    reg!("__Znwm", cpp_new);
    reg!("__Znam", cpp_new);
    reg!("__ZnwmRKSt9nothrow_t", cpp_new);
    reg!("__ZnamRKSt9nothrow_t", cpp_new);
    reg!("__ZnwmSt11align_val_t", cpp_new_aligned);
    reg!("__ZnamSt11align_val_t", cpp_new_aligned);
    reg!("__ZdlPv", cpp_delete);
    reg!("__ZdlPvRKSt9nothrow_t", cpp_delete);
    reg!("__ZdaPv", cpp_delete);
    reg!("__ZdlPvm", cpp_delete_sized);
    reg!("__ZdaPvm", cpp_delete_sized);
    reg!("__ZdlPvSt11align_val_t", cpp_delete_aligned);
    reg!("__ZdaPvSt11align_val_t", cpp_delete_aligned);
    reg!("__ZdlPvmSt11align_val_t", cpp_delete_sized_aligned);
    reg!("__ZdaPvmSt11align_val_t", cpp_delete_sized_aligned);
    reg!("___cxa_guard_acquire", cxa_guard_acquire);
    reg!("___cxa_guard_release", cxa_guard_release);
    reg!("___cxa_guard_abort", cxa_guard_abort);
    reg!("___cxa_pure_virtual", cxa_pure_virtual);
    reg!("___cxa_deleted_virtual", cxa_pure_virtual);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_object_assign_promotes_byref_with_refcount_two_and_nested_blocks() {
        #[repr(C)]
        struct StackByref {
            isa: *const c_void,
            forwarding: *mut StackByref,
            flags: AtomicI32,
            size: u32,
            val: i64,
        }
        let mut byref = StackByref {
            isa: core::ptr::null(),
            forwarding: core::ptr::null_mut(),
            flags: AtomicI32::new(0x3000_0000),
            size: core::mem::size_of::<StackByref>() as u32,
            val: 42,
        };
        byref.forwarding = &raw mut byref;

        let mut dst_byref: *mut c_void = core::ptr::null_mut();
        block_object_assign(
            &raw mut dst_byref,
            (&raw mut byref) as *mut c_void,
            BLOCK_FIELD_IS_BYREF,
        );
        assert!(!dst_byref.is_null());
        assert_ne!(dst_byref, (&raw mut byref) as *mut c_void);
        assert_eq!(byref.forwarding as *mut c_void, dst_byref);
        unsafe {
            assert_eq!((*(dst_byref as *const StackByref)).val, 42);
            // Initial refcount must be 2 (encoded as 4) so both stack scope and heap block dispose safely.
            assert_eq!(
                (*(dst_byref as *const StackByref)).flags.load(Ordering::Acquire) & BLOCK_REFCOUNT_MASK,
                4
            );
        }
        // Stack scope exit dispose + heap block dispose
        block_object_dispose((&raw mut byref) as *mut c_void, BLOCK_FIELD_IS_BYREF);
        block_object_dispose(dst_byref, BLOCK_FIELD_IS_BYREF);
    }
}
