//! Real `Network.framework` (`nw_endpoint_*`, `nw_path_monitor_*`, `nw_parameters_*`,
//! `nw_listener_*`, `nw_connection_*`) backed by `std::net::{TcpListener, TcpStream}`
//! and `dispatch` blocks/data.

use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::io::{Read, Write};
use std::net::{IpAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU16, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

use crate::dispatch::{block_copy, dispatch_data_create, dispatch_data_create_map};
use crate::sys::init_thread_tsd;

#[repr(C)]
struct BlockLiteral {
    isa: *const c_void,
    flags: c_int,
    reserved: c_int,
    invoke: usize,
    descriptor: *const c_void,
}

#[inline]
unsafe fn invoke_block_1(blk: usize, a1: usize) {
    if blk == 0 {
        return;
    }
    let b = blk as *const BlockLiteral;
    let inv = unsafe { (*b).invoke };
    if inv != 0 {
        let f: extern "C" fn(usize, usize) = unsafe { core::mem::transmute(inv) };
        f(blk, a1);
    }
}

#[inline]
unsafe fn invoke_block_2(blk: usize, a1: usize, a2: usize) {
    if blk == 0 {
        return;
    }
    let b = blk as *const BlockLiteral;
    let inv = unsafe { (*b).invoke };
    if inv != 0 {
        let f: extern "C" fn(usize, usize, usize) = unsafe { core::mem::transmute(inv) };
        f(blk, a1, a2);
    }
}

#[inline]
unsafe fn invoke_block_4(blk: usize, a1: usize, a2: usize, a3: usize, a4: usize) {
    if blk == 0 {
        return;
    }
    let b = blk as *const BlockLiteral;
    let inv = unsafe { (*b).invoke };
    if inv != 0 {
        let f: extern "C" fn(usize, usize, usize, usize, usize) =
            unsafe { core::mem::transmute(inv) };
        f(blk, a1, a2, a3, a4);
    }
}

fn copy_block_ptr(blk: *const c_void) -> usize {
    if blk.is_null() {
        0
    } else {
        block_copy(blk as *mut c_void) as usize
    }
}

// Sentinel globals referenced by macOS Network.framework headers
#[unsafe(no_mangle)]
pub static NW_PARAMETERS_DEFAULT_CFG: usize = 0x7201_0001;
#[unsafe(no_mangle)]
pub static NW_PARAMETERS_DISABLE_CFG: usize = 0x7201_0002;
#[unsafe(no_mangle)]
pub static NW_CONTENT_CONTEXT_DEFAULT_MSG: usize = 0x7201_0003;

struct NwEndpoint {
    host: CString,
    port: u16,
    is_address: bool,
}

struct NwPath {
    status: c_int,
}

struct NwPathMonitor {
    update_handler: Mutex<usize>,
    cancelled: AtomicBool,
}

struct NwListener {
    state_handler: Mutex<usize>,
    new_conn_handler: Mutex<usize>,
    port: AtomicU16,
    cancelled: Arc<AtomicBool>,
}

struct NwConnection {
    host: String,
    port: u16,
    stream: Mutex<Option<TcpStream>>,
    state_handler: Mutex<usize>,
    cancelled: AtomicBool,
}

enum NwObject {
    Endpoint(NwEndpoint),
    Path(NwPath),
    PathMonitor(Arc<NwPathMonitor>),
    Parameters,
    Listener(Arc<NwListener>),
    Connection(Arc<NwConnection>),
}

static NW_OBJECTS: LazyLock<Mutex<HashMap<usize, Arc<NwObject>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn nw_alloc(obj: NwObject) -> *mut c_void {
    let arc = Arc::new(obj);
    let ptr = Arc::as_ptr(&arc) as usize;
    NW_OBJECTS.lock().unwrap().insert(ptr, arc);
    ptr as *mut c_void
}

fn nw_get(ptr: *const c_void) -> Option<Arc<NwObject>> {
    if ptr.is_null() {
        return None;
    }
    NW_OBJECTS.lock().unwrap().get(&(ptr as usize)).cloned()
}

// --- Endpoints ---

pub extern "C" fn darwin_nw_endpoint_create_host(
    hostname: *const c_char,
    port: *const c_char,
) -> *mut c_void {
    let h = if hostname.is_null() {
        "127.0.0.1".to_string()
    } else {
        unsafe { CStr::from_ptr(hostname) }.to_string_lossy().into_owned()
    };
    let p: u16 = if port.is_null() {
        0
    } else {
        unsafe { CStr::from_ptr(port) }
            .to_string_lossy()
            .parse::<u16>()
            .unwrap_or(0)
    };
    let is_address = h.parse::<IpAddr>().is_ok();
    let cs = CString::new(h).unwrap_or_else(|_| CString::new("127.0.0.1").unwrap());
    nw_alloc(NwObject::Endpoint(NwEndpoint {
        host: cs,
        port: p,
        is_address,
    }))
}

pub extern "C" fn darwin_nw_endpoint_get_hostname(ep: *const c_void) -> *const c_char {
    if let Some(obj) = nw_get(ep) {
        if let NwObject::Endpoint(ref e) = *obj {
            return e.host.as_ptr();
        }
    }
    c"".as_ptr()
}

pub extern "C" fn darwin_nw_endpoint_get_port(ep: *const c_void) -> u16 {
    if let Some(obj) = nw_get(ep) {
        if let NwObject::Endpoint(ref e) = *obj {
            return e.port;
        }
    }
    0
}

/// `nw_endpoint_type_address = 1`, `nw_endpoint_type_host = 2`.
pub extern "C" fn darwin_nw_endpoint_get_type(ep: *const c_void) -> c_int {
    if let Some(obj) = nw_get(ep) {
        if let NwObject::Endpoint(ref e) = *obj {
            return if e.is_address { 1 } else { 2 };
        }
    }
    0
}

// --- Path Monitor ---

pub extern "C" fn darwin_nw_path_monitor_create() -> *mut c_void {
    nw_alloc(NwObject::PathMonitor(Arc::new(NwPathMonitor {
        update_handler: Mutex::new(0),
        cancelled: AtomicBool::new(false),
    })))
}

pub extern "C" fn darwin_nw_path_monitor_create_with_type(_iftype: c_int) -> *mut c_void {
    darwin_nw_path_monitor_create()
}

pub extern "C" fn darwin_nw_path_monitor_set_queue(_mon: *mut c_void, _queue: *mut c_void) {}

pub extern "C" fn darwin_nw_path_monitor_set_update_handler(
    mon: *mut c_void,
    handler: *const c_void,
) {
    if let Some(obj) = nw_get(mon) {
        if let NwObject::PathMonitor(ref m) = *obj {
            *m.update_handler.lock().unwrap() = copy_block_ptr(handler);
        }
    }
}

pub extern "C" fn darwin_nw_path_monitor_start(mon: *mut c_void) {
    let Some(obj) = nw_get(mon) else { return };
    let NwObject::PathMonitor(ref m) = *obj else { return };
    let m_arc = m.clone();
    std::thread::spawn(move || {
        init_thread_tsd();
        if m_arc.cancelled.load(Ordering::Acquire) {
            return;
        }
        let h = *m_arc.update_handler.lock().unwrap();
        if h != 0 {
            let path = nw_alloc(NwObject::Path(NwPath { status: 1 }));
            unsafe { invoke_block_1(h, path as usize) };
        }
    });
}

pub extern "C" fn darwin_nw_path_monitor_cancel(mon: *mut c_void) {
    if let Some(obj) = nw_get(mon) {
        if let NwObject::PathMonitor(ref m) = *obj {
            m.cancelled.store(true, Ordering::Release);
        }
    }
}

pub extern "C" fn darwin_nw_path_get_status(path: *const c_void) -> c_int {
    if let Some(obj) = nw_get(path) {
        if let NwObject::Path(ref p) = *obj {
            return p.status;
        }
    }
    1
}

pub extern "C" fn darwin_nw_path_uses_interface_type(_path: *const c_void, iftype: c_int) -> bool {
    iftype == 1 || iftype == 3
}

// --- Parameters ---

pub extern "C" fn darwin_nw_parameters_create_secure_tcp(
    _tls: *const c_void,
    _tcp: *const c_void,
) -> *mut c_void {
    nw_alloc(NwObject::Parameters)
}

pub extern "C" fn darwin_nw_parameters_create_secure_udp(
    _dtls: *const c_void,
    _udp: *const c_void,
) -> *mut c_void {
    nw_alloc(NwObject::Parameters)
}

// --- Listener ---

pub extern "C" fn darwin_nw_listener_create(_params: *const c_void) -> *mut c_void {
    nw_alloc(NwObject::Listener(Arc::new(NwListener {
        state_handler: Mutex::new(0),
        new_conn_handler: Mutex::new(0),
        port: AtomicU16::new(0),
        cancelled: Arc::new(AtomicBool::new(false)),
    })))
}

pub extern "C" fn darwin_nw_listener_set_queue(_listener: *mut c_void, _queue: *mut c_void) {}

pub extern "C" fn darwin_nw_listener_set_state_changed_handler(
    listener: *mut c_void,
    handler: *const c_void,
) {
    if let Some(obj) = nw_get(listener) {
        if let NwObject::Listener(ref l) = *obj {
            *l.state_handler.lock().unwrap() = copy_block_ptr(handler);
        }
    }
}

pub extern "C" fn darwin_nw_listener_set_new_connection_handler(
    listener: *mut c_void,
    handler: *const c_void,
) {
    if let Some(obj) = nw_get(listener) {
        if let NwObject::Listener(ref l) = *obj {
            *l.new_conn_handler.lock().unwrap() = copy_block_ptr(handler);
        }
    }
}

pub extern "C" fn darwin_nw_listener_get_port(listener: *const c_void) -> u16 {
    if let Some(obj) = nw_get(listener) {
        if let NwObject::Listener(ref l) = *obj {
            return l.port.load(Ordering::Acquire);
        }
    }
    0
}

pub extern "C" fn darwin_nw_listener_start(listener: *mut c_void) {
    let Some(obj) = nw_get(listener) else { return };
    let NwObject::Listener(ref l) = *obj else { return };
    let Ok(tcp) = TcpListener::bind("127.0.0.1:0") else { return };
    let port = tcp.local_addr().map(|a| a.port()).unwrap_or(0);
    l.port.store(port, Ordering::Release);
    let _ = tcp.set_nonblocking(true);
    let l_arc = l.clone();
    std::thread::spawn(move || {
        init_thread_tsd();
        let sh = *l_arc.state_handler.lock().unwrap();
        if sh != 0 {
            // nw_listener_state_ready = 2
            unsafe { invoke_block_2(sh, 2, 0) };
        }
        while !l_arc.cancelled.load(Ordering::Acquire) {
            match tcp.accept() {
                Ok((stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let conn = nw_alloc(NwObject::Connection(Arc::new(NwConnection {
                        host: "127.0.0.1".to_string(),
                        port,
                        stream: Mutex::new(Some(stream)),
                        state_handler: Mutex::new(0),
                        cancelled: AtomicBool::new(false),
                    })));
                    let nh = *l_arc.new_conn_handler.lock().unwrap();
                    if nh != 0 {
                        unsafe { invoke_block_1(nh, conn as usize) };
                    }
                }
                Err(ref e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
                Err(_) => break,
            }
        }
    });
}

pub extern "C" fn darwin_nw_listener_cancel(listener: *mut c_void) {
    if let Some(obj) = nw_get(listener) {
        if let NwObject::Listener(ref l) = *obj {
            l.cancelled.store(true, Ordering::Release);
        }
    }
}

// --- Connection ---

pub extern "C" fn darwin_nw_connection_create(
    endpoint: *const c_void,
    _params: *const c_void,
) -> *mut c_void {
    let (host, port) = if let Some(obj) = nw_get(endpoint) {
        if let NwObject::Endpoint(ref e) = *obj {
            (e.host.to_string_lossy().into_owned(), e.port)
        } else {
            ("127.0.0.1".to_string(), 0)
        }
    } else {
        ("127.0.0.1".to_string(), 0)
    };
    nw_alloc(NwObject::Connection(Arc::new(NwConnection {
        host,
        port,
        stream: Mutex::new(None),
        state_handler: Mutex::new(0),
        cancelled: AtomicBool::new(false),
    })))
}

pub extern "C" fn darwin_nw_connection_set_queue(_conn: *mut c_void, _queue: *mut c_void) {}

pub extern "C" fn darwin_nw_connection_set_state_changed_handler(
    conn: *mut c_void,
    handler: *const c_void,
) {
    if let Some(obj) = nw_get(conn) {
        if let NwObject::Connection(ref c) = *obj {
            *c.state_handler.lock().unwrap() = copy_block_ptr(handler);
        }
    }
}

pub extern "C" fn darwin_nw_connection_start(conn: *mut c_void) {
    let Some(obj) = nw_get(conn) else { return };
    let NwObject::Connection(ref c) = *obj else { return };
    let c_arc = c.clone();
    std::thread::spawn(move || {
        init_thread_tsd();
        let needs_connect = c_arc.stream.lock().unwrap().is_none();
        if needs_connect {
            let addr = format!("{}:{}", c_arc.host, c_arc.port);
            if let Ok(s) = TcpStream::connect(&addr) {
                *c_arc.stream.lock().unwrap() = Some(s);
            } else {
                let sh = *c_arc.state_handler.lock().unwrap();
                if sh != 0 {
                    // nw_connection_state_failed = 4
                    unsafe { invoke_block_2(sh, 4, 1) };
                }
                return;
            }
        }
        let sh = *c_arc.state_handler.lock().unwrap();
        if sh != 0 {
            // nw_connection_state_ready = 3
            unsafe { invoke_block_2(sh, 3, 0) };
        }
    });
}

pub extern "C" fn darwin_nw_connection_send(
    conn: *mut c_void,
    content: *const c_void,
    _context: *const c_void,
    _is_complete: bool,
    completion: *const c_void,
) {
    let Some(obj) = nw_get(conn) else { return };
    let NwObject::Connection(ref c) = *obj else { return };
    let mut payload = Vec::new();
    if !content.is_null() {
        let mut ptr: *const c_void = core::ptr::null();
        let mut sz: usize = 0;
        let _mapped = dispatch_data_create_map(content, &mut ptr, &mut sz);
        if !ptr.is_null() && sz > 0 {
            payload.extend_from_slice(unsafe { core::slice::from_raw_parts(ptr as *const u8, sz) });
        }
    }
    let comp_blk = copy_block_ptr(completion);
    let c_arc = c.clone();
    std::thread::spawn(move || {
        init_thread_tsd();
        let stream_opt = c_arc
            .stream
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|s| s.try_clone().ok());
        if let Some(mut s) = stream_opt {
            let _ = s.write_all(&payload);
            let _ = s.flush();
        }
        if comp_blk != 0 {
            unsafe { invoke_block_1(comp_blk, 0) };
        }
    });
}

pub extern "C" fn darwin_nw_connection_receive(
    conn: *mut c_void,
    _min_incomplete_length: u32,
    max_length: u32,
    completion: *const c_void,
) {
    let Some(obj) = nw_get(conn) else { return };
    let NwObject::Connection(ref c) = *obj else { return };
    let comp_blk = copy_block_ptr(completion);
    let max_len = (max_length as usize).clamp(1, 65536);
    let c_arc = c.clone();
    std::thread::spawn(move || {
        init_thread_tsd();
        let stream_opt = c_arc
            .stream
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|s| s.try_clone().ok());
        let mut buf = vec![0u8; max_len];
        let n = if let Some(mut s) = stream_opt {
            s.read(&mut buf).unwrap_or(0)
        } else {
            0
        };
        let dd = if n > 0 {
            dispatch_data_create(
                buf.as_ptr() as *const c_void,
                n,
                core::ptr::null_mut(),
                core::ptr::null(),
            ) as usize
        } else {
            0
        };
        if comp_blk != 0 {
            unsafe { invoke_block_4(comp_blk, dd, 0, 1, 0) };
        }
    });
}

pub extern "C" fn darwin_nw_connection_cancel(conn: *mut c_void) {
    if let Some(obj) = nw_get(conn) {
        if let NwObject::Connection(ref c) = *obj {
            c.cancelled.store(true, Ordering::Release);
            *c.stream.lock().unwrap() = None;
        }
    }
}

pub extern "C" fn darwin_nw_retain(obj: *mut c_void) -> *mut c_void {
    obj
}
pub extern "C" fn darwin_nw_release(_obj: *mut c_void) {}

pub fn register_symbols(reg: &mut HashMap<&'static str, usize>) {
    reg.insert(
        "__nw_parameters_configure_protocol_default_configuration",
        (&raw const NW_PARAMETERS_DEFAULT_CFG) as usize,
    );
    reg.insert(
        "__nw_parameters_configure_protocol_disable",
        (&raw const NW_PARAMETERS_DISABLE_CFG) as usize,
    );
    reg.insert(
        "__nw_content_context_default_message",
        (&raw const NW_CONTENT_CONTEXT_DEFAULT_MSG) as usize,
    );
    reg.insert("_nw_path_monitor_create", darwin_nw_path_monitor_create as *const () as usize);
    reg.insert("_nw_path_monitor_create_with_type", darwin_nw_path_monitor_create_with_type as *const () as usize);
    reg.insert("_nw_path_monitor_set_queue", darwin_nw_path_monitor_set_queue as *const () as usize);
    reg.insert("_nw_path_monitor_set_update_handler", darwin_nw_path_monitor_set_update_handler as *const () as usize);
    reg.insert("_nw_path_monitor_start", darwin_nw_path_monitor_start as *const () as usize);
    reg.insert("_nw_path_monitor_cancel", darwin_nw_path_monitor_cancel as *const () as usize);
    reg.insert("_nw_path_get_status", darwin_nw_path_get_status as *const () as usize);
    reg.insert("_nw_path_uses_interface_type", darwin_nw_path_uses_interface_type as *const () as usize);
    reg.insert("_nw_endpoint_create_host", darwin_nw_endpoint_create_host as *const () as usize);
    reg.insert("_nw_endpoint_get_hostname", darwin_nw_endpoint_get_hostname as *const () as usize);
    reg.insert("_nw_endpoint_get_port", darwin_nw_endpoint_get_port as *const () as usize);
    reg.insert("_nw_endpoint_get_type", darwin_nw_endpoint_get_type as *const () as usize);
    reg.insert("_nw_parameters_create_secure_tcp", darwin_nw_parameters_create_secure_tcp as *const () as usize);
    reg.insert("_nw_parameters_create_secure_udp", darwin_nw_parameters_create_secure_udp as *const () as usize);
    reg.insert("_nw_listener_create", darwin_nw_listener_create as *const () as usize);
    reg.insert("_nw_listener_set_queue", darwin_nw_listener_set_queue as *const () as usize);
    reg.insert("_nw_listener_set_state_changed_handler", darwin_nw_listener_set_state_changed_handler as *const () as usize);
    reg.insert("_nw_listener_set_new_connection_handler", darwin_nw_listener_set_new_connection_handler as *const () as usize);
    reg.insert("_nw_listener_get_port", darwin_nw_listener_get_port as *const () as usize);
    reg.insert("_nw_listener_start", darwin_nw_listener_start as *const () as usize);
    reg.insert("_nw_listener_cancel", darwin_nw_listener_cancel as *const () as usize);
    reg.insert("_nw_connection_create", darwin_nw_connection_create as *const () as usize);
    reg.insert("_nw_connection_set_queue", darwin_nw_connection_set_queue as *const () as usize);
    reg.insert("_nw_connection_set_state_changed_handler", darwin_nw_connection_set_state_changed_handler as *const () as usize);
    reg.insert("_nw_connection_start", darwin_nw_connection_start as *const () as usize);
    reg.insert("_nw_connection_send", darwin_nw_connection_send as *const () as usize);
    reg.insert("_nw_connection_receive", darwin_nw_connection_receive as *const () as usize);
    reg.insert("_nw_connection_cancel", darwin_nw_connection_cancel as *const () as usize);
    reg.insert("_nw_retain", darwin_nw_retain as *const () as usize);
    reg.insert("_nw_release", darwin_nw_release as *const () as usize);
}
