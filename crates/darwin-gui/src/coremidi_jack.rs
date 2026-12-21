//! Optional dynamic `libjack.so.0` (JACK / PipeWire-JACK) MIDI backend for CoreMIDI.
//!
//! Opt-in via `MACRUN_MIDI_BACKEND=jack`. Falls back seamlessly to the ALSA sequencer
//! backend when `libjack.so.0` or a running JACK server is unavailable (`JackNoStartServer`).

use std::collections::{HashSet, VecDeque};
use std::ffi::{CStr, CString, c_char, c_int, c_ulong, c_void};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};
use std::thread::JoinHandle;

const RTLD_LAZY: c_int = 1;
const RTLD_LOCAL: c_int = 0;

const JACK_NO_START_SERVER: c_int = 0x01;
const JACK_PORT_IS_INPUT: c_ulong = 0x01;
const JACK_PORT_IS_OUTPUT: c_ulong = 0x02;
const JACK_DEFAULT_MIDI_TYPE: &CStr = c"8 bit raw midi";

const F_GETFL: c_int = 3;
const F_SETFL: c_int = 4;
const O_NONBLOCK: c_int = 0x0800;
const POLLIN: i16 = 0x0001;

const MAX_RT_QUEUE: usize = 1024;

#[repr(C)]
#[derive(Clone, Copy)]
struct PollFd {
    fd: c_int,
    events: i16,
    revents: i16,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct JackMidiEvent {
    time: u32,
    size: usize,
    buffer: *mut u8,
}

unsafe extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn pipe(fds: *mut c_int) -> c_int;
    fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;
    fn write(fd: c_int, buf: *const c_void, count: usize) -> isize;
    fn close(fd: c_int) -> c_int;
    fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
    fn poll(fds: *mut PollFd, nfds: usize, timeout: c_int) -> c_int;
}

type FnJackProcessCb = unsafe extern "C" fn(nframes: u32, arg: *mut c_void) -> c_int;

struct JackApi {
    client_open: unsafe extern "C" fn(*const c_char, c_int, *mut c_int) -> *mut c_void,
    client_close: unsafe extern "C" fn(*mut c_void) -> c_int,
    activate: unsafe extern "C" fn(*mut c_void) -> c_int,
    deactivate: unsafe extern "C" fn(*mut c_void) -> c_int,
    get_ports: unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char, c_ulong) -> *mut *const c_char,
    free: unsafe extern "C" fn(*mut c_void),
    port_register: unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char, c_ulong, c_ulong) -> *mut c_void,
    port_unregister: unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int,
    port_name: unsafe extern "C" fn(*const c_void) -> *const c_char,
    connect: unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> c_int,
    disconnect: unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char) -> c_int,
    set_process_callback: unsafe extern "C" fn(*mut c_void, FnJackProcessCb, *mut c_void) -> c_int,
    port_get_buffer: unsafe extern "C" fn(*mut c_void, u32) -> *mut c_void,
    midi_get_event_count: unsafe extern "C" fn(*mut c_void) -> u32,
    midi_event_get: unsafe extern "C" fn(*mut JackMidiEvent, *mut c_void, u32) -> c_int,
    midi_clear_buffer: unsafe extern "C" fn(*mut c_void),
    midi_event_write: unsafe extern "C" fn(*mut c_void, u32, *const u8, usize) -> c_int,
}

unsafe impl Send for JackApi {}
unsafe impl Sync for JackApi {}

unsafe fn load_sym<T>(handle: *mut c_void, sym: &CStr) -> Option<T> {
    let p = unsafe { dlsym(handle, sym.as_ptr()) };
    if p.is_null() {
        None
    } else {
        Some(unsafe { core::mem::transmute_copy::<*mut c_void, T>(&p) })
    }
}

fn jack_api() -> Option<&'static JackApi> {
    static API: OnceLock<Option<JackApi>> = OnceLock::new();
    API.get_or_init(|| {
        let h = unsafe { dlopen(c"libjack.so.0".as_ptr(), RTLD_LAZY | RTLD_LOCAL) };
        if h.is_null() {
            return None;
        }
        unsafe {
            Some(JackApi {
                client_open: load_sym(h, c"jack_client_open")?,
                client_close: load_sym(h, c"jack_client_close")?,
                activate: load_sym(h, c"jack_activate")?,
                deactivate: load_sym(h, c"jack_deactivate")?,
                get_ports: load_sym(h, c"jack_get_ports")?,
                free: load_sym(h, c"jack_free")?,
                port_register: load_sym(h, c"jack_port_register")?,
                port_unregister: load_sym(h, c"jack_port_unregister")?,
                port_name: load_sym(h, c"jack_port_name")?,
                connect: load_sym(h, c"jack_connect")?,
                disconnect: load_sym(h, c"jack_disconnect")?,
                set_process_callback: load_sym(h, c"jack_set_process_callback")?,
                port_get_buffer: load_sym(h, c"jack_port_get_buffer")?,
                midi_get_event_count: load_sym(h, c"jack_midi_get_event_count")?,
                midi_event_get: load_sym(h, c"jack_midi_event_get")?,
                midi_clear_buffer: load_sym(h, c"jack_midi_clear_buffer")?,
                midi_event_write: load_sym(h, c"jack_midi_event_write")?,
            })
        }
    })
    .as_ref()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MidiBackend {
    Alsa,
    Jack,
}

pub(crate) fn parse_midi_backend(val: Option<&str>) -> MidiBackend {
    match val.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("jack") => MidiBackend::Jack,
        _ => MidiBackend::Alsa,
    }
}

pub(crate) fn active_midi_backend() -> MidiBackend {
    static BACKEND: OnceLock<MidiBackend> = OnceLock::new();
    *BACKEND.get_or_init(|| {
        let env = std::env::var("MACRUN_MIDI_BACKEND").ok();
        parse_midi_backend(env.as_deref())
    })
}

pub(crate) fn jack_available() -> bool {
    jack_api().is_some()
}

struct JackShared {
    in_port: usize,
    out_port: usize,
    wake_wfd: c_int,
    in_queue: Mutex<VecDeque<(u64, Vec<u8>)>>,
    out_queue: Mutex<VecDeque<Vec<u8>>>,
}

unsafe impl Send for JackShared {}
unsafe impl Sync for JackShared {}

pub(crate) type JackDeliverFn = fn(port_id: u32, source: u32, timestamp: u64, msg: &[u8]);

#[derive(Clone)]
struct JackReceiver {
    port_id: u32,
    source_handle: u32,
    jack_port_name: String,
    deliver: JackDeliverFn,
}

struct JackMidiRuntime {
    client: *mut c_void,
    in_port: *mut c_void,
    out_port: *mut c_void,
    in_port_name: String,
    out_port_name: String,
    wake_wfd: c_int,
    running: Arc<AtomicBool>,
    shared: Arc<JackShared>,
    receivers: Arc<Mutex<Vec<JackReceiver>>>,
    connected_dests: HashSet<String>,
    dispatcher: Option<JoinHandle<()>>,
}

unsafe impl Send for JackMidiRuntime {}

unsafe extern "C" fn jack_process_cb(nframes: u32, arg: *mut c_void) -> c_int {
    let Some(api) = jack_api() else {
        return 0;
    };
    if arg.is_null() {
        return 0;
    }
    let shared = unsafe { &*(arg as *const JackShared) };

    // Read incoming JACK MIDI events (RT-safe via try_lock).
    if shared.in_port != 0 {
        let in_buf = unsafe { (api.port_get_buffer)(shared.in_port as *mut c_void, nframes) };
        if !in_buf.is_null() {
            let count = unsafe { (api.midi_get_event_count)(in_buf) };
            if count > 0 {
                if let Ok(mut q) = shared.in_queue.try_lock() {
                    let ts = super::current_midi_timestamp();
                    let mut pushed = false;
                    for i in 0..count {
                        let mut ev = JackMidiEvent {
                            time: 0,
                            size: 0,
                            buffer: core::ptr::null_mut(),
                        };
                        if unsafe { (api.midi_event_get)(&raw mut ev, in_buf, i) } == 0
                            && ev.size > 0
                            && !ev.buffer.is_null()
                        {
                            if q.len() >= MAX_RT_QUEUE {
                                q.pop_front();
                            }
                            let bytes =
                                unsafe { core::slice::from_raw_parts(ev.buffer, ev.size) }.to_vec();
                            q.push_back((ts, bytes));
                            pushed = true;
                        }
                    }
                    if pushed && shared.wake_wfd >= 0 {
                        let b: u8 = 1;
                        unsafe {
                            let _ = write(shared.wake_wfd, (&raw const b) as *const c_void, 1);
                        }
                    }
                }
            }
        }
    }

    // Write queued outgoing MIDI messages (RT-safe via try_lock).
    if shared.out_port != 0 {
        let out_buf = unsafe { (api.port_get_buffer)(shared.out_port as *mut c_void, nframes) };
        if !out_buf.is_null() {
            unsafe { (api.midi_clear_buffer)(out_buf) };
            if let Ok(mut q) = shared.out_queue.try_lock() {
                while let Some(msg) = q.pop_front() {
                    if !msg.is_empty() {
                        unsafe {
                            let _ = (api.midi_event_write)(
                                out_buf,
                                0,
                                msg.as_ptr(),
                                msg.len(),
                            );
                        }
                    }
                }
            }
        }
    }

    0
}

fn create_nonblocking_pipe() -> Option<(c_int, c_int)> {
    let mut fds = [-1 as c_int; 2];
    if unsafe { pipe(fds.as_mut_ptr()) } != 0 {
        return None;
    }
    for fd in fds {
        let fl = unsafe { fcntl(fd, F_GETFL) };
        if fl >= 0 {
            let _ = unsafe { fcntl(fd, F_SETFL, fl | O_NONBLOCK) };
        }
    }
    Some((fds[0], fds[1]))
}

static JACK_RUNTIME: LazyLock<Mutex<Option<JackMidiRuntime>>> = LazyLock::new(|| Mutex::new(None));

fn ensure_jack_runtime(rt: &mut Option<JackMidiRuntime>) -> Option<&mut JackMidiRuntime> {
    if rt.is_some() {
        return rt.as_mut();
    }
    let api = jack_api()?;
    let mut status: c_int = 0;
    let client = unsafe { (api.client_open)(c"macrun".as_ptr(), JACK_NO_START_SERVER, &raw mut status) };
    if client.is_null() {
        return None;
    }
    let in_port = unsafe {
        (api.port_register)(
            client,
            c"macrun_in".as_ptr(),
            JACK_DEFAULT_MIDI_TYPE.as_ptr(),
            JACK_PORT_IS_INPUT,
            0,
        )
    };
    let out_port = unsafe {
        (api.port_register)(
            client,
            c"macrun_out".as_ptr(),
            JACK_DEFAULT_MIDI_TYPE.as_ptr(),
            JACK_PORT_IS_OUTPUT,
            0,
        )
    };
    if in_port.is_null() || out_port.is_null() {
        unsafe {
            if !in_port.is_null() {
                let _ = (api.port_unregister)(client, in_port);
            }
            if !out_port.is_null() {
                let _ = (api.port_unregister)(client, out_port);
            }
            let _ = (api.client_close)(client);
        }
        return None;
    }
    let in_port_name = unsafe {
        let p = (api.port_name)(in_port);
        if p.is_null() {
            "macrun:macrun_in".to_string()
        } else {
            CStr::from_ptr(p).to_string_lossy().into_owned()
        }
    };
    let out_port_name = unsafe {
        let p = (api.port_name)(out_port);
        if p.is_null() {
            "macrun:macrun_out".to_string()
        } else {
            CStr::from_ptr(p).to_string_lossy().into_owned()
        }
    };
    let Some((wake_rfd, wake_wfd)) = create_nonblocking_pipe() else {
        unsafe {
            let _ = (api.port_unregister)(client, in_port);
            let _ = (api.port_unregister)(client, out_port);
            let _ = (api.client_close)(client);
        }
        return None;
    };

    let shared = Arc::new(JackShared {
        in_port: in_port as usize,
        out_port: out_port as usize,
        wake_wfd,
        in_queue: Mutex::new(VecDeque::with_capacity(64)),
        out_queue: Mutex::new(VecDeque::with_capacity(64)),
    });
    let receivers: Arc<Mutex<Vec<JackReceiver>>> = Arc::new(Mutex::new(Vec::new()));
    let running = Arc::new(AtomicBool::new(true));

    let shared_ptr = Arc::as_ptr(&shared) as *mut c_void;
    if unsafe { (api.set_process_callback)(client, jack_process_cb, shared_ptr) } != 0
        || unsafe { (api.activate)(client) } != 0
    {
        unsafe {
            close(wake_rfd);
            close(wake_wfd);
            let _ = (api.port_unregister)(client, in_port);
            let _ = (api.port_unregister)(client, out_port);
            let _ = (api.client_close)(client);
        }
        return None;
    }

    let running_thr = Arc::clone(&running);
    let shared_thr = Arc::clone(&shared);
    let recvs_thr = Arc::clone(&receivers);
    let dispatcher = std::thread::Builder::new()
        .name("coremidi-jack-in".to_string())
        .spawn(move || {
            super::init_thread_tsd_opt();
            let mut drain_buf = [0u8; 64];
            while running_thr.load(Ordering::Acquire) {
                let mut pfd = PollFd {
                    fd: wake_rfd,
                    events: POLLIN,
                    revents: 0,
                };
                let _ = unsafe { poll(&raw mut pfd, 1, 100) };
                while unsafe { read(wake_rfd, drain_buf.as_mut_ptr() as *mut c_void, drain_buf.len()) }
                    > 0
                {}
                let batch: Vec<(u64, Vec<u8>)> = {
                    let mut q = shared_thr.in_queue.lock().unwrap_or_else(|e| e.into_inner());
                    q.drain(..).collect()
                };
                if batch.is_empty() {
                    continue;
                }
                let recvs = recvs_thr.lock().unwrap_or_else(|e| e.into_inner()).clone();
                for (ts, msg) in batch {
                    for r in &recvs {
                        (r.deliver)(r.port_id, r.source_handle, ts, &msg);
                    }
                }
            }
            unsafe {
                close(wake_rfd);
            }
        })
        .ok();

    *rt = Some(JackMidiRuntime {
        client,
        in_port,
        out_port,
        in_port_name,
        out_port_name,
        wake_wfd,
        running,
        shared,
        receivers,
        connected_dests: HashSet::new(),
        dispatcher,
    });
    rt.as_mut()
}

impl Drop for JackMidiRuntime {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Release);
        if self.wake_wfd >= 0 {
            let b: u8 = 1;
            unsafe {
                let _ = write(self.wake_wfd, (&raw const b) as *const c_void, 1);
            }
        }
        if let Some(h) = self.dispatcher.take() {
            let _ = h.join();
        }
        if let Some(api) = jack_api() {
            unsafe {
                let _ = (api.deactivate)(self.client);
                let _ = (api.port_unregister)(self.client, self.in_port);
                let _ = (api.port_unregister)(self.client, self.out_port);
                let _ = (api.client_close)(self.client);
            }
        }
        if self.wake_wfd >= 0 {
            unsafe {
                close(self.wake_wfd);
            }
        }
    }
}

/// Enumerate live JACK MIDI ports as `(full_port_name, can_source, can_dest)`.
/// CoreMIDI source == JACK output (`JackPortIsOutput`), CoreMIDI dest == JACK input (`JackPortIsInput`).
pub(crate) fn enumerate_jack_midi_ports() -> Vec<(String, bool, bool)> {
    let Some(api) = jack_api() else {
        return Vec::new();
    };
    let mut guard = JACK_RUNTIME.lock().unwrap_or_else(|e| e.into_inner());
    let Some(rt) = ensure_jack_runtime(&mut guard) else {
        return Vec::new();
    };

    let mut map: std::collections::BTreeMap<String, (bool, bool)> = std::collections::BTreeMap::new();
    for (flag, is_src) in [(JACK_PORT_IS_OUTPUT, true), (JACK_PORT_IS_INPUT, false)] {
        let list = unsafe {
            (api.get_ports)(
                rt.client,
                core::ptr::null(),
                JACK_DEFAULT_MIDI_TYPE.as_ptr(),
                flag,
            )
        };
        if list.is_null() {
            continue;
        }
        let mut idx = 0usize;
        loop {
            let p = unsafe { *list.add(idx) };
            if p.is_null() {
                break;
            }
            if let Ok(name) = unsafe { CStr::from_ptr(p) }.to_str() {
                if !name.starts_with("macrun:")
                    && (super::include_midi_through() || !super::is_midi_through_name(name))
                {
                    let entry = map.entry(name.to_string()).or_insert((false, false));
                    if is_src {
                        entry.0 = true;
                    } else {
                        entry.1 = true;
                    }
                }
            }
            idx += 1;
        }
        unsafe { (api.free)(list as *mut c_void) };
    }
    map.into_iter().map(|(n, (s, d))| (n, s, d)).collect()
}

pub(crate) fn connect_source(
    port_id: u32,
    source_handle: u32,
    jack_port_name: &str,
    deliver: JackDeliverFn,
) -> bool {
    let Some(api) = jack_api() else {
        return false;
    };
    let mut guard = JACK_RUNTIME.lock().unwrap_or_else(|e| e.into_inner());
    let Some(rt) = ensure_jack_runtime(&mut guard) else {
        return false;
    };
    let Ok(src_c) = CString::new(jack_port_name) else {
        return false;
    };
    let Ok(dst_c) = CString::new(rt.in_port_name.as_str()) else {
        return false;
    };
    let already = rt
        .receivers
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .any(|r| r.jack_port_name == jack_port_name);
    if !already {
        let rc = unsafe { (api.connect)(rt.client, src_c.as_ptr(), dst_c.as_ptr()) };
        if rc != 0 && rc != 17 /* EEXIST */ {
            return false;
        }
    }
    let mut recvs = rt.receivers.lock().unwrap_or_else(|e| e.into_inner());
    if !recvs
        .iter()
        .any(|r| r.port_id == port_id && r.source_handle == source_handle)
    {
        recvs.push(JackReceiver {
            port_id,
            source_handle,
            jack_port_name: jack_port_name.to_string(),
            deliver,
        });
    }
    true
}

pub(crate) fn disconnect_source(port_id: u32, source_handle: u32) {
    let Some(api) = jack_api() else {
        return;
    };
    let mut guard = JACK_RUNTIME.lock().unwrap_or_else(|e| e.into_inner());
    let Some(rt) = guard.as_mut() else {
        return;
    };
    let removed_names: Vec<String> = {
        let mut recvs = rt.receivers.lock().unwrap_or_else(|e| e.into_inner());
        let mut names = Vec::new();
        recvs.retain(|r| {
            if r.port_id == port_id && r.source_handle == source_handle {
                names.push(r.jack_port_name.clone());
                false
            } else {
                true
            }
        });
        names
    };
    for name in removed_names {
        let still_used = rt
            .receivers
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .any(|r| r.jack_port_name == name);
        if !still_used {
            if let (Ok(src_c), Ok(dst_c)) =
                (CString::new(name.as_str()), CString::new(rt.in_port_name.as_str()))
            {
                unsafe {
                    let _ = (api.disconnect)(rt.client, src_c.as_ptr(), dst_c.as_ptr());
                }
            }
        }
    }
}

pub(crate) fn send_to_dest(jack_port_name: &str, bytes: &[u8]) -> bool {
    if bytes.is_empty() {
        return true;
    }
    let Some(api) = jack_api() else {
        return false;
    };
    let mut guard = JACK_RUNTIME.lock().unwrap_or_else(|e| e.into_inner());
    let Some(rt) = ensure_jack_runtime(&mut guard) else {
        return false;
    };
    if !rt.connected_dests.contains(jack_port_name) {
        let Ok(src_c) = CString::new(rt.out_port_name.as_str()) else {
            return false;
        };
        let Ok(dst_c) = CString::new(jack_port_name) else {
            return false;
        };
        let rc = unsafe { (api.connect)(rt.client, src_c.as_ptr(), dst_c.as_ptr()) };
        if rc != 0 && rc != 17 /* EEXIST */ {
            return false;
        }
        rt.connected_dests.insert(jack_port_name.to_string());
    }
    let mut q = rt.shared.out_queue.lock().unwrap_or_else(|e| e.into_inner());
    if q.len() >= MAX_RT_QUEUE {
        q.pop_front();
    }
    q.push_back(bytes.to_vec());
    true
}
