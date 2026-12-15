//! Real CoreFoundation `CFStreamCreateBoundPair` (`CFReadStream`/`CFWriteStream`),
//! `CFBitVector`, and `CFBinaryHeap` implementations.

use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use std::sync::{Arc, LazyLock, Mutex};

use super::CfRange as CFRange;

// ============================================================================
// 1. CFStreamCreateBoundPair + CFReadStream / CFWriteStream
// ============================================================================

struct BoundPipe {
    buf: VecDeque<u8>,
    open_r: bool,
    open_w: bool,
}

static READ_STREAMS: LazyLock<Mutex<HashMap<usize, Arc<Mutex<BoundPipe>>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static WRITE_STREAMS: LazyLock<Mutex<HashMap<usize, Arc<Mutex<BoundPipe>>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub extern "C" fn cf_stream_create_bound_pair(
    _alloc: *const c_void,
    read_stream: *mut *mut c_void,
    write_stream: *mut *mut c_void,
    _transfer_buffer_size: isize,
) {
    let pipe = Arc::new(Mutex::new(BoundPipe {
        buf: VecDeque::new(),
        open_r: false,
        open_w: false,
    }));
    let r_handle = Box::into_raw(Box::new(0x4346_5253u64)) as *mut c_void;
    let w_handle = Box::into_raw(Box::new(0x4346_5753u64)) as *mut c_void;
    READ_STREAMS.lock().unwrap().insert(r_handle as usize, pipe.clone());
    WRITE_STREAMS.lock().unwrap().insert(w_handle as usize, pipe);
    if !read_stream.is_null() {
        unsafe { *read_stream = r_handle };
    }
    if !write_stream.is_null() {
        unsafe { *write_stream = w_handle };
    }
}

pub extern "C" fn cf_read_stream_open(stream: *mut c_void) -> u8 {
    if let Some(p) = READ_STREAMS.lock().unwrap().get(&(stream as usize)).cloned() {
        p.lock().unwrap().open_r = true;
        1
    } else {
        0
    }
}

pub extern "C" fn cf_read_stream_close(stream: *mut c_void) {
    if let Some(p) = READ_STREAMS.lock().unwrap().get(&(stream as usize)).cloned() {
        p.lock().unwrap().open_r = false;
    }
}

pub extern "C" fn cf_read_stream_read(stream: *mut c_void, buf: *mut u8, max_len: isize) -> isize {
    if buf.is_null() || max_len <= 0 {
        return 0;
    }
    let Some(p) = READ_STREAMS.lock().unwrap().get(&(stream as usize)).cloned() else {
        return -1;
    };
    let mut g = p.lock().unwrap();
    let n = (max_len as usize).min(g.buf.len());
    for i in 0..n {
        if let Some(b) = g.buf.pop_front() {
            unsafe { *buf.add(i) = b };
        }
    }
    n as isize
}

pub extern "C" fn cf_write_stream_open(stream: *mut c_void) -> u8 {
    if let Some(p) = WRITE_STREAMS.lock().unwrap().get(&(stream as usize)).cloned() {
        p.lock().unwrap().open_w = true;
        1
    } else {
        0
    }
}

pub extern "C" fn cf_write_stream_close(stream: *mut c_void) {
    if let Some(p) = WRITE_STREAMS.lock().unwrap().get(&(stream as usize)).cloned() {
        p.lock().unwrap().open_w = false;
    }
}

pub extern "C" fn cf_write_stream_write(
    stream: *mut c_void,
    buf: *const u8,
    len: isize,
) -> isize {
    if buf.is_null() || len < 0 {
        return -1;
    }
    let Some(p) = WRITE_STREAMS.lock().unwrap().get(&(stream as usize)).cloned() else {
        return -1;
    };
    let slice = unsafe { core::slice::from_raw_parts(buf, len as usize) };
    p.lock().unwrap().buf.extend(slice.iter().copied());
    len
}

// ============================================================================
// 2. CFBitVector
// ============================================================================

static BIT_VECTORS: LazyLock<Mutex<HashMap<usize, Vec<u8>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub extern "C" fn cf_bit_vector_create_mutable(_alloc: *const c_void, capacity: isize) -> *mut c_void {
    let handle = Box::into_raw(Box::new(0x4346_4256u64)) as *mut c_void;
    BIT_VECTORS
        .lock()
        .unwrap()
        .insert(handle as usize, Vec::with_capacity(capacity.max(0) as usize));
    handle
}

pub extern "C" fn cf_bit_vector_set_count(bv: *mut c_void, count: isize) {
    if let Some(v) = BIT_VECTORS.lock().unwrap().get_mut(&(bv as usize)) {
        v.resize(count.max(0) as usize, 0);
    }
}

pub extern "C" fn cf_bit_vector_get_count(bv: *const c_void) -> isize {
    BIT_VECTORS
        .lock()
        .unwrap()
        .get(&(bv as usize))
        .map(|v| v.len() as isize)
        .unwrap_or(0)
}

pub extern "C" fn cf_bit_vector_set_bit_at_index(bv: *mut c_void, idx: isize, value: u32) {
    if idx < 0 {
        return;
    }
    if let Some(v) = BIT_VECTORS.lock().unwrap().get_mut(&(bv as usize)) {
        if let Some(slot) = v.get_mut(idx as usize) {
            *slot = if value != 0 { 1 } else { 0 };
        }
    }
}

pub extern "C" fn cf_bit_vector_get_bit_at_index(bv: *const c_void, idx: isize) -> u32 {
    if idx < 0 {
        return 0;
    }
    BIT_VECTORS
        .lock()
        .unwrap()
        .get(&(bv as usize))
        .and_then(|v| v.get(idx as usize).copied())
        .unwrap_or(0) as u32
}

pub extern "C" fn cf_bit_vector_get_count_of_bit(
    bv: *const c_void,
    range: CFRange,
    value: u32,
) -> isize {
    let target = if value != 0 { 1u8 } else { 0u8 };
    let map = BIT_VECTORS.lock().unwrap();
    let Some(v) = map.get(&(bv as usize)) else {
        return 0;
    };
    let start = range.location.max(0) as usize;
    let end = (start + range.length.max(0) as usize).min(v.len());
    if start >= end {
        return 0;
    }
    v[start..end].iter().filter(|&&b| b == target).count() as isize
}

// ============================================================================
// 3. CFBinaryHeap
// ============================================================================

#[repr(C)]
pub struct CFBinaryHeapCallBacks {
    pub version: isize,
    pub retain: *const c_void,
    pub release: *const c_void,
    pub copy_description: *const c_void,
    pub compare: Option<extern "C" fn(*const c_void, *const c_void, *mut c_void) -> isize>,
}

struct BinaryHeapState {
    items: Vec<usize>,
    compare: Option<extern "C" fn(*const c_void, *const c_void, *mut c_void) -> isize>,
}

static BINARY_HEAPS: LazyLock<Mutex<HashMap<usize, BinaryHeapState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub extern "C" fn cf_binary_heap_create(
    _alloc: *const c_void,
    _capacity: isize,
    callbacks: *const CFBinaryHeapCallBacks,
    _compare_context: *const c_void,
) -> *mut c_void {
    let cmp = if !callbacks.is_null() {
        unsafe { (*callbacks).compare }
    } else {
        None
    };
    let handle = Box::into_raw(Box::new(0x4346_4248u64)) as *mut c_void;
    BINARY_HEAPS.lock().unwrap().insert(
        handle as usize,
        BinaryHeapState {
            items: Vec::new(),
            compare: cmp,
        },
    );
    handle
}

fn heap_cmp(
    cmp: Option<extern "C" fn(*const c_void, *const c_void, *mut c_void) -> isize>,
    a: usize,
    b: usize,
) -> std::cmp::Ordering {
    if let Some(f) = cmp {
        let r = f(a as *const c_void, b as *const c_void, core::ptr::null_mut());
        if r < 0 {
            std::cmp::Ordering::Less
        } else if r > 0 {
            std::cmp::Ordering::Greater
        } else {
            std::cmp::Ordering::Equal
        }
    } else {
        a.cmp(&b)
    }
}

pub extern "C" fn cf_binary_heap_add_value(heap: *mut c_void, value: *const c_void) {
    let mut map = BINARY_HEAPS.lock().unwrap();
    let Some(h) = map.get_mut(&(heap as usize)) else {
        return;
    };
    let cmp = h.compare;
    h.items.push(value as usize);
    h.items.sort_by(|&a, &b| heap_cmp(cmp, a, b));
}

pub extern "C" fn cf_binary_heap_get_minimum(heap: *const c_void) -> *const c_void {
    BINARY_HEAPS
        .lock()
        .unwrap()
        .get(&(heap as usize))
        .and_then(|h| h.items.first().copied())
        .unwrap_or(0) as *const c_void
}

pub extern "C" fn cf_binary_heap_remove_minimum_value(heap: *mut c_void) {
    if let Some(h) = BINARY_HEAPS.lock().unwrap().get_mut(&(heap as usize)) {
        if !h.items.is_empty() {
            h.items.remove(0);
        }
    }
}

pub extern "C" fn cf_binary_heap_get_count(heap: *const c_void) -> isize {
    BINARY_HEAPS
        .lock()
        .unwrap()
        .get(&(heap as usize))
        .map(|h| h.items.len() as isize)
        .unwrap_or(0)
}

pub(super) fn register_symbols(s: &mut HashMap<&'static str, usize>) {
    macro_rules! reg {
        ($name:expr, $ptr:expr) => {
            s.insert($name, $ptr as *const () as usize);
        };
    }
    reg!("_CFStreamCreateBoundPair", cf_stream_create_bound_pair);
    reg!("_CFReadStreamOpen", cf_read_stream_open);
    reg!("_CFReadStreamClose", cf_read_stream_close);
    reg!("_CFReadStreamRead", cf_read_stream_read);
    reg!("_CFWriteStreamOpen", cf_write_stream_open);
    reg!("_CFWriteStreamClose", cf_write_stream_close);
    reg!("_CFWriteStreamWrite", cf_write_stream_write);
    reg!("_CFBitVectorCreateMutable", cf_bit_vector_create_mutable);
    reg!("_CFBitVectorSetCount", cf_bit_vector_set_count);
    reg!("_CFBitVectorGetCount", cf_bit_vector_get_count);
    reg!("_CFBitVectorSetBitAtIndex", cf_bit_vector_set_bit_at_index);
    reg!("_CFBitVectorGetBitAtIndex", cf_bit_vector_get_bit_at_index);
    reg!("_CFBitVectorGetCountOfBit", cf_bit_vector_get_count_of_bit);
    reg!("_CFBinaryHeapCreate", cf_binary_heap_create);
    reg!("_CFBinaryHeapAddValue", cf_binary_heap_add_value);
    reg!("_CFBinaryHeapGetMinimum", cf_binary_heap_get_minimum);
    reg!("_CFBinaryHeapRemoveMinimumValue", cf_binary_heap_remove_minimum_value);
    reg!("_CFBinaryHeapGetCount", cf_binary_heap_get_count);
}
