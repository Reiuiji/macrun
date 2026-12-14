//! Linux `inotify`-backed `CoreServices` `FSEvents` implementation.

use std::collections::HashMap;
use std::ffi::{CString, c_char, c_int, c_void};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use super::*;

const IN_NONBLOCK: c_int = 0x800;
const IN_CLOEXEC: c_int = 0x80000;
const IN_MODIFY: u32 = 0x0000_0002;
const IN_ATTRIB: u32 = 0x0000_0004;
const IN_CLOSE_WRITE: u32 = 0x0000_0008;
const IN_MOVED_FROM: u32 = 0x0000_0040;
const IN_MOVED_TO: u32 = 0x0000_0080;
const IN_CREATE: u32 = 0x0000_0100;
const IN_DELETE: u32 = 0x0000_0200;
const POLLIN: i16 = 0x0001;

#[repr(C)]
#[derive(Clone, Copy)]
struct InotifyEvent {
    wd: c_int,
    mask: u32,
    cookie: u32,
    len: u32,
}

#[repr(C)]
struct PollFd {
    fd: c_int,
    events: i16,
    revents: i16,
}

unsafe extern "C" {
    fn inotify_init1(flags: c_int) -> c_int;
    fn inotify_add_watch(fd: c_int, pathname: *const c_char, mask: u32) -> c_int;
    fn poll(fds: *mut c_void, nfds: std::ffi::c_ulong, timeout: c_int) -> c_int;
    fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;
    fn close(fd: c_int) -> c_int;
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct FSEventStreamContext {
    pub version: isize,
    pub info: *mut c_void,
    pub retain: *const c_void,
    pub release: *const c_void,
    pub copy_description: *const c_void,
}

type FsEventCallback = extern "C" fn(
    stream_ref: *mut c_void,
    client_info: *mut c_void,
    num_events: usize,
    event_paths: *mut c_void,
    event_flags: *const u32,
    event_ids: *const u64,
);

const K_FSEVENT_FLAG_ITEM_CREATED: u32 = 0x0000_0100;
const K_FSEVENT_FLAG_ITEM_REMOVED: u32 = 0x0000_0200;
const K_FSEVENT_FLAG_ITEM_MODIFIED: u32 = 0x0000_1000;
const K_FSEVENT_FLAG_ITEM_RENAMED: u32 = 0x0000_0800;
const K_FSEVENT_USE_CFTYPES: u32 = 0x0000_0001;

struct FsEventStreamObj {
    inotify_fd: c_int,
    watches: HashMap<c_int, String>,
    callback: usize,
    client_info: usize,
    flags: u32,
    running: Arc<AtomicBool>,
    next_event_id: Arc<AtomicU64>,
}

static FS_STREAMS: crate::StateMap<usize, Arc<Mutex<FsEventStreamObj>>> = crate::StateMap::new();
static NEXT_FS_STREAM_ID: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0x4653_4556_0001);

pub extern "C" fn fs_event_stream_create(
    _allocator: *const c_void,
    callback: *const c_void,
    context: *const FSEventStreamContext,
    paths_to_watch: *const c_void,
    since_when: u64,
    _latency: f64,
    flags: u32,
) -> *mut c_void {
    if callback.is_null() || paths_to_watch.is_null() {
        return core::ptr::null_mut();
    }
    let inotify_fd = unsafe { inotify_init1(IN_NONBLOCK | IN_CLOEXEC) };
    if inotify_fd < 0 {
        return core::ptr::null_mut();
    }
    let mut watches = HashMap::new();
    let count = cf_array_get_count(paths_to_watch).max(0);
    let mask = IN_MODIFY
        | IN_CREATE
        | IN_DELETE
        | IN_MOVED_FROM
        | IN_MOVED_TO
        | IN_ATTRIB
        | IN_CLOSE_WRITE;
    for i in 0..count {
        let item = cf_array_get_value_at_index(paths_to_watch, i);
        if let Some(raw_path) = read_cf_string(item) {
            let host_path = darwin_sys::vfs::translate_path_str(&raw_path);
            let watch_path = if std::path::Path::new(&host_path).exists() {
                host_path
            } else {
                raw_path.clone()
            };
            if let Ok(cpath) = CString::new(watch_path.as_str()) {
                let wd = unsafe { inotify_add_watch(inotify_fd, cpath.as_ptr(), mask) };
                if wd >= 0 {
                    watches.insert(wd, watch_path);
                }
            }
        }
    }
    let client_info = if !context.is_null() {
        unsafe { (*context).info as usize }
    } else {
        0
    };
    let start_id = if since_when == u64::MAX { 1 } else { since_when.saturating_add(1) };
    let id = NEXT_FS_STREAM_ID.fetch_add(1, Ordering::Relaxed);
    let obj = Arc::new(Mutex::new(FsEventStreamObj {
        inotify_fd,
        watches,
        callback: callback as usize,
        client_info,
        flags,
        running: Arc::new(AtomicBool::new(false)),
        next_event_id: Arc::new(AtomicU64::new(start_id)),
    }));
    FS_STREAMS.lock().insert(id, obj);
    id as *mut c_void
}

pub extern "C" fn fs_event_stream_schedule(_stream: *mut c_void, _rl: *mut c_void, _mode: *const c_void) {}

pub extern "C" fn fs_event_stream_set_dispatch_queue(_stream: *mut c_void, _queue: *mut c_void) {}

pub extern "C" fn fs_event_stream_start(stream: *mut c_void) -> u8 {
    let stream_id = stream as usize;
    let Some(arc) = FS_STREAMS.lock().get(&stream_id).cloned() else {
        return 0;
    };
    let (fd, running, cb_ptr, client_info, flags, next_id, watches) = {
        let g = arc.lock().unwrap_or_else(|e| e.into_inner());
        if g.running.swap(true, Ordering::AcqRel) {
            return 1;
        }
        (
            g.inotify_fd,
            g.running.clone(),
            g.callback,
            g.client_info,
            g.flags,
            g.next_event_id.clone(),
            g.watches.clone(),
        )
    };
    let _ = std::thread::Builder::new()
        .name("fsevents-inotify".into())
        .spawn(move || {
            crate::init_thread_tsd();
            let cb: FsEventCallback = unsafe { core::mem::transmute(cb_ptr) };
            let mut buf = [0u8; 4096];
            while running.load(Ordering::Acquire) {
                let mut pfd = PollFd {
                    fd,
                    events: POLLIN,
                    revents: 0,
                };
                let pr = unsafe { poll((&raw mut pfd) as *mut c_void, 1, 25) };
                if pr <= 0 || (pfd.revents & POLLIN) == 0 {
                    continue;
                }
                let n = unsafe { read(fd, buf.as_mut_ptr() as *mut c_void, buf.len()) };
                if n <= 0 {
                    continue;
                }
                let n = n as usize;
                let mut paths_out: Vec<String> = Vec::new();
                let mut flags_out: Vec<u32> = Vec::new();
                let mut ids_out: Vec<u64> = Vec::new();
                let mut off = 0usize;
                let hdr_sz = core::mem::size_of::<InotifyEvent>();
                while off + hdr_sz <= n {
                    let ev = unsafe { *(buf.as_ptr().add(off) as *const InotifyEvent) };
                    let name_len = ev.len as usize;
                    let name_start = off + hdr_sz;
                    let name_end = (name_start + name_len).min(n);
                    let rel_name = if name_len > 0 && name_end > name_start {
                        let raw = &buf[name_start..name_end];
                        let nul = raw.iter().position(|&b| b == 0).unwrap_or(raw.len());
                        String::from_utf8_lossy(&raw[..nul]).to_string()
                    } else {
                        String::new()
                    };
                    off = (off + hdr_sz + name_len).min(n);

                    if let Some(base) = watches.get(&ev.wd) {
                        let full = if rel_name.is_empty() {
                            base.clone()
                        } else {
                            format!("{}/{}", base.trim_end_matches('/'), rel_name)
                        };
                        let mut f = 0u32;
                        if (ev.mask & IN_CREATE) != 0 {
                            f |= K_FSEVENT_FLAG_ITEM_CREATED;
                        }
                        if (ev.mask & IN_DELETE) != 0 {
                            f |= K_FSEVENT_FLAG_ITEM_REMOVED;
                        }
                        if (ev.mask & (IN_MODIFY | IN_CLOSE_WRITE | IN_ATTRIB)) != 0 {
                            f |= K_FSEVENT_FLAG_ITEM_MODIFIED;
                        }
                        if (ev.mask & (IN_MOVED_FROM | IN_MOVED_TO)) != 0 {
                            f |= K_FSEVENT_FLAG_ITEM_RENAMED;
                        }
                        paths_out.push(full);
                        flags_out.push(f);
                        ids_out.push(next_id.fetch_add(1, Ordering::Relaxed));
                    }
                }
                if !paths_out.is_empty() {
                    if (flags & K_FSEVENT_USE_CFTYPES) != 0 {
                        let cf_strs: Vec<*const c_void> = paths_out
                            .iter()
                            .map(|p| create_cf_string_from_str(p) as *const c_void)
                            .collect();
                        let arr = cf_array_create(
                            core::ptr::null(),
                            cf_strs.as_ptr(),
                            cf_strs.len() as isize,
                            core::ptr::null(),
                        );
                        cb(
                            stream_id as *mut c_void,
                            client_info as *mut c_void,
                            paths_out.len(),
                            arr,
                            flags_out.as_ptr(),
                            ids_out.as_ptr(),
                        );
                    } else {
                        let cstrs: Vec<CString> = paths_out
                            .iter()
                            .filter_map(|p| CString::new(p.as_str()).ok())
                            .collect();
                        let mut ptrs: Vec<*const c_char> =
                            cstrs.iter().map(|s| s.as_ptr()).collect();
                        cb(
                            stream_id as *mut c_void,
                            client_info as *mut c_void,
                            ptrs.len(),
                            ptrs.as_mut_ptr() as *mut c_void,
                            flags_out.as_ptr(),
                            ids_out.as_ptr(),
                        );
                    }
                }
            }
        });
    1
}

pub extern "C" fn fs_event_stream_stop(stream: *mut c_void) {
    if let Some(arc) = FS_STREAMS.lock().get(&(stream as usize)).cloned() {
        let g = arc.lock().unwrap_or_else(|e| e.into_inner());
        g.running.store(false, Ordering::Release);
    }
}

pub extern "C" fn fs_event_stream_invalidate(stream: *mut c_void) {
    fs_event_stream_stop(stream);
}

pub extern "C" fn fs_event_stream_release(stream: *mut c_void) {
    if let Some(arc) = FS_STREAMS.lock().remove(&(stream as usize)) {
        let g = arc.lock().unwrap_or_else(|e| e.into_inner());
        g.running.store(false, Ordering::Release);
        if g.inotify_fd >= 0 {
            unsafe { close(g.inotify_fd) };
        }
    }
}

pub extern "C" fn fs_event_stream_flush_sync(_stream: *mut c_void) {}
