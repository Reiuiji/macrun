//! CoreMIDI client, port, endpoint, live ALSA sequencer I/O (+ optional JACK backend),
//! `System:Announce` hotplug notifications, full SysEx / UMP Data64, real monotonic
//! `MIDITimeStamp`, virtual endpoints, `MIDIPacketList`, and `MIDIEventList` ABI shims.

#[path = "coremidi_jack.rs"]
mod jack;

use std::collections::{HashMap, HashSet};
use std::ffi::{CStr, CString, c_char, c_int, c_long, c_short, c_uint, c_void};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

const K_MIDI_OBJECT_NOT_FOUND: i32 = -10830;
const K_MIDI_UNKNOWN_PROPERTY: i32 = -10835;

const K_MIDI_OBJ_TYPE_DEVICE: i32 = 0;
const K_MIDI_OBJ_TYPE_ENTITY: i32 = 1;
const K_MIDI_OBJ_TYPE_SOURCE: i32 = 2;
const K_MIDI_OBJ_TYPE_DESTINATION: i32 = 3;

const K_MIDI_MSG_SETUP_CHANGED: i32 = 1;

const DEVICE_HANDLE_BASE: u32 = 0x4D44_0001;
const ENTITY_HANDLE_BASE: u32 = 0x4D45_0001;
const SOURCE_HANDLE_BASE: u32 = 0x4D53_0001;
const DEST_HANDLE_BASE: u32 = 0x4D4F_0001;

const DEVICE_UID_BASE: i32 = 0x10000;
const ENTITY_UID_BASE: i32 = 0x20000;
const SOURCE_UID_BASE: i32 = 0x30000;
const DEST_UID_BASE: i32 = 0x40000;
const VIRTUAL_UID_BASE: i32 = 0x50000;

const MIDI_SYSEX_BUF_SIZE: usize = 65536;
const PORT_CACHE_TTL: Duration = Duration::from_millis(250);

static NEXT_MIDI_HANDLE: AtomicU32 = AtomicU32::new(100);
static MIDI_PORTS_DIRTY: AtomicBool = AtomicBool::new(true);
static PENDING_SETUP_CHANGED: AtomicBool = AtomicBool::new(false);

pub enum MidiPropVal {
    Str(String),
    Int(i32),
}

#[derive(Clone, Copy)]
pub struct CoreMidiBridge {
    pub create_cf_str: fn(&str) -> *mut c_void,
    pub read_cf_str: fn(*const c_void) -> Option<String>,
    pub create_cf_dict: fn(&[(&str, MidiPropVal)]) -> *mut c_void,
    pub create_cf_data: fn(&[u8]) -> *mut c_void,
    pub read_cf_data: fn(*const c_void) -> Option<Vec<u8>>,
    pub wake_main_runloop: fn(),
    pub block_copy: fn(*mut c_void) -> *mut c_void,
    pub block_release: fn(*mut c_void),
    pub init_thread_tsd: fn(),
}

static COREMIDI_BRIDGE: OnceLock<CoreMidiBridge> = OnceLock::new();

pub fn set_coremidi_bridge(bridge: CoreMidiBridge) {
    let _ = COREMIDI_BRIDGE.set(bridge);
}

fn create_cf_str(s: &str) -> *mut c_void {
    COREMIDI_BRIDGE
        .get()
        .map(|b| (b.create_cf_str)(s))
        .unwrap_or(core::ptr::null_mut())
}

fn read_cf_str(ptr: *const c_void) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    COREMIDI_BRIDGE.get().and_then(|b| (b.read_cf_str)(ptr))
}

fn create_cf_dict(entries: &[(&str, MidiPropVal)]) -> *mut c_void {
    COREMIDI_BRIDGE
        .get()
        .map(|b| (b.create_cf_dict)(entries))
        .unwrap_or(core::ptr::null_mut())
}

fn create_cf_data(bytes: &[u8]) -> *mut c_void {
    COREMIDI_BRIDGE
        .get()
        .map(|b| (b.create_cf_data)(bytes))
        .unwrap_or(core::ptr::null_mut())
}

fn read_cf_data(ptr: *const c_void) -> Option<Vec<u8>> {
    if ptr.is_null() {
        return None;
    }
    COREMIDI_BRIDGE.get().and_then(|b| (b.read_cf_data)(ptr))
}

fn wake_main_runloop_opt() -> bool {
    if let Some(b) = COREMIDI_BRIDGE.get() {
        (b.wake_main_runloop)();
        true
    } else {
        false
    }
}

fn block_copy_opt(ptr: *const c_void) -> usize {
    if ptr.is_null() {
        return 0;
    }
    if let Some(b) = COREMIDI_BRIDGE.get() {
        (b.block_copy)(ptr as *mut c_void) as usize
    } else {
        ptr as usize
    }
}

fn block_release_opt(ptr: usize) {
    if ptr == 0 {
        return;
    }
    if let Some(b) = COREMIDI_BRIDGE.get() {
        (b.block_release)(ptr as *mut c_void);
    }
}

fn init_thread_tsd_opt() {
    if let Some(b) = COREMIDI_BRIDGE.get() {
        (b.init_thread_tsd)();
    }
}

// ============================================================================
// POSIX Clock & Self-Pipe Helpers (Real `MIDITimeStamp` & Instant Wakeup)
// ============================================================================

const CLOCK_MONOTONIC: c_int = 1;
const F_GETFL: c_int = 3;
const F_SETFL: c_int = 4;
const O_NONBLOCK: c_int = 0x0800;
const POLLIN: c_short = 0x0001;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Timespec {
    tv_sec: i64,
    tv_nsec: i64,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct PollFd {
    fd: c_int,
    events: c_short,
    revents: c_short,
}

unsafe extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn poll(fds: *mut PollFd, nfds: usize, timeout: c_int) -> c_int;
    fn clock_gettime(clk_id: c_int, tp: *mut Timespec) -> c_int;
    fn pipe(fds: *mut c_int) -> c_int;
    fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;
    fn write(fd: c_int, buf: *const c_void, count: usize) -> isize;
    fn close(fd: c_int) -> c_int;
    fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
}

/// Monotonic host timestamp in nanoseconds, matching `darwin_sys::mach::mach_absolute_time_ns()`.
pub(crate) fn current_midi_timestamp() -> u64 {
    let mut ts = Timespec::default();
    if unsafe { clock_gettime(CLOCK_MONOTONIC, &raw mut ts) } == 0 {
        (ts.tv_sec.max(0) as u64)
            .saturating_mul(1_000_000_000)
            .saturating_add(ts.tv_nsec.max(0) as u64)
    } else {
        0
    }
}

fn create_wake_pipe() -> Option<(c_int, c_int)> {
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

fn signal_wake_pipe(wfd: c_int) {
    if wfd >= 0 {
        let b: u8 = 1;
        unsafe {
            let _ = write(wfd, (&raw const b) as *const c_void, 1);
        }
    }
}

fn drain_wake_pipe(rfd: c_int) {
    if rfd < 0 {
        return;
    }
    let mut buf = [0u8; 32];
    while unsafe { read(rfd, buf.as_mut_ptr() as *mut c_void, buf.len()) } > 0 {}
}

// ============================================================================
// Dynamic Linux ALSA Sequencer (`libasound.so.2`) Bridge
// ============================================================================

const RTLD_LAZY: c_int = 1;
const RTLD_LOCAL: c_int = 0;

const SND_SEQ_OPEN_DUPLEX: c_int = 3;
const SND_SEQ_NONBLOCK: c_int = 1;
const SND_SEQ_QUEUE_DIRECT: u8 = 253;
const SND_SEQ_ADDRESS_UNKNOWN: u8 = 253;
const SND_SEQ_ADDRESS_SUBSCRIBERS: u8 = 254;
const SND_SEQ_CLIENT_SYSTEM: c_int = 0;
const SND_SEQ_PORT_SYSTEM_ANNOUNCE: c_int = 1;

const SND_SEQ_PORT_CAP_READ: c_uint = 1 << 0;
const SND_SEQ_PORT_CAP_WRITE: c_uint = 1 << 1;
const SND_SEQ_PORT_CAP_SUBS_READ: c_uint = 1 << 5;
const SND_SEQ_PORT_CAP_SUBS_WRITE: c_uint = 1 << 6;
const SND_SEQ_PORT_CAP_NO_EXPORT: c_uint = 1 << 7;
const SND_SEQ_PORT_CAPS_DUPLEX: c_uint = SND_SEQ_PORT_CAP_READ
    | SND_SEQ_PORT_CAP_WRITE
    | SND_SEQ_PORT_CAP_SUBS_READ
    | SND_SEQ_PORT_CAP_SUBS_WRITE;
const SND_SEQ_PORT_CAPS_VIRT_SRC: c_uint = SND_SEQ_PORT_CAP_READ | SND_SEQ_PORT_CAP_SUBS_READ;
const SND_SEQ_PORT_CAPS_VIRT_DST: c_uint = SND_SEQ_PORT_CAP_WRITE | SND_SEQ_PORT_CAP_SUBS_WRITE;

const SND_SEQ_PORT_TYPE_MIDI_GENERIC: c_uint = 1 << 1;
const SND_SEQ_PORT_TYPE_APPLICATION: c_uint = 1 << 20;
const SND_SEQ_PORT_TYPE_APP_MIDI: c_uint = SND_SEQ_PORT_TYPE_MIDI_GENERIC | SND_SEQ_PORT_TYPE_APPLICATION;

const SND_SEQ_EVENT_PORT_START: u8 = 63;
const SND_SEQ_EVENT_PORT_EXIT: u8 = 64;
const SND_SEQ_EVENT_PORT_CHANGE: u8 = 65;
const SND_SEQ_EVENT_NONE: u8 = 255;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SndSeqEvent {
    event_type: u8,
    flags: u8,
    tag: u8,
    queue: u8,
    time: [u32; 2],
    source: [u8; 2],
    dest: [u8; 2],
    data: [u8; 12],
}

#[repr(C)]
#[derive(Clone, Copy)]
struct MidiNotification {
    message_id: i32,
    message_size: u32,
}

#[repr(C)]
pub struct MidiSysexSendRequest {
    pub destination: u32,
    pub data: *const u8,
    pub bytes_to_send: u32,
    pub complete: u8,
    pub reserved: [u8; 3],
    pub completion_proc: usize,
    pub completion_ref_con: *mut c_void,
}

struct AlsaSeqApi {
    open: unsafe extern "C" fn(*mut *mut c_void, *const c_char, c_int, c_int) -> c_int,
    close: unsafe extern "C" fn(*mut c_void) -> c_int,
    client_id: unsafe extern "C" fn(*mut c_void) -> c_int,
    set_client_name: unsafe extern "C" fn(*mut c_void, *const c_char) -> c_int,
    create_simple_port: unsafe extern "C" fn(*mut c_void, *const c_char, c_uint, c_uint) -> c_int,
    delete_simple_port: unsafe extern "C" fn(*mut c_void, c_int) -> c_int,
    connect_from: unsafe extern "C" fn(*mut c_void, c_int, c_int, c_int) -> c_int,
    disconnect_from: unsafe extern "C" fn(*mut c_void, c_int, c_int, c_int) -> c_int,
    poll_descriptors_count: unsafe extern "C" fn(*mut c_void, c_short) -> c_int,
    poll_descriptors: unsafe extern "C" fn(*mut c_void, *mut PollFd, c_uint, c_short) -> c_int,
    event_input: unsafe extern "C" fn(*mut c_void, *mut *mut SndSeqEvent) -> c_int,
    event_output_direct: unsafe extern "C" fn(*mut c_void, *mut SndSeqEvent) -> c_int,
    drain_output: unsafe extern "C" fn(*mut c_void) -> c_int,
    midi_event_new: unsafe extern "C" fn(usize, *mut *mut c_void) -> c_int,
    midi_event_free: unsafe extern "C" fn(*mut c_void),
    midi_event_no_status: unsafe extern "C" fn(*mut c_void, c_int),
    midi_event_decode: unsafe extern "C" fn(*mut c_void, *mut u8, c_long, *const SndSeqEvent) -> c_long,
    midi_event_encode: unsafe extern "C" fn(*mut c_void, *const u8, c_long, *mut SndSeqEvent) -> c_long,
    midi_event_reset_decode: unsafe extern "C" fn(*mut c_void),
    midi_event_reset_encode: unsafe extern "C" fn(*mut c_void),
    client_info_sizeof: unsafe extern "C" fn() -> usize,
    client_info_set_client: unsafe extern "C" fn(*mut c_void, c_int),
    client_info_get_client: unsafe extern "C" fn(*const c_void) -> c_int,
    client_info_get_name: unsafe extern "C" fn(*const c_void) -> *const c_char,
    query_next_client: unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int,
    port_info_sizeof: unsafe extern "C" fn() -> usize,
    port_info_set_client: unsafe extern "C" fn(*mut c_void, c_int),
    port_info_set_port: unsafe extern "C" fn(*mut c_void, c_int),
    port_info_get_port: unsafe extern "C" fn(*const c_void) -> c_int,
    port_info_get_name: unsafe extern "C" fn(*const c_void) -> *const c_char,
    port_info_get_capability: unsafe extern "C" fn(*const c_void) -> c_uint,
    port_info_get_type: unsafe extern "C" fn(*const c_void) -> c_uint,
    query_next_port: unsafe extern "C" fn(*mut c_void, *mut c_void) -> c_int,
}

unsafe impl Send for AlsaSeqApi {}
unsafe impl Sync for AlsaSeqApi {}

unsafe fn load_sym<T>(handle: *mut c_void, sym: &CStr) -> Option<T> {
    let p = unsafe { dlsym(handle, sym.as_ptr()) };
    if p.is_null() {
        None
    } else {
        Some(unsafe { core::mem::transmute_copy::<*mut c_void, T>(&p) })
    }
}

fn alsa_seq_api() -> Option<&'static AlsaSeqApi> {
    static API: OnceLock<Option<AlsaSeqApi>> = OnceLock::new();
    API.get_or_init(|| {
        let h = unsafe { dlopen(c"libasound.so.2".as_ptr(), RTLD_LAZY | RTLD_LOCAL) };
        if h.is_null() {
            return None;
        }
        unsafe {
            Some(AlsaSeqApi {
                open: load_sym(h, c"snd_seq_open")?,
                close: load_sym(h, c"snd_seq_close")?,
                client_id: load_sym(h, c"snd_seq_client_id")?,
                set_client_name: load_sym(h, c"snd_seq_set_client_name")?,
                create_simple_port: load_sym(h, c"snd_seq_create_simple_port")?,
                delete_simple_port: load_sym(h, c"snd_seq_delete_simple_port")?,
                connect_from: load_sym(h, c"snd_seq_connect_from")?,
                disconnect_from: load_sym(h, c"snd_seq_disconnect_from")?,
                poll_descriptors_count: load_sym(h, c"snd_seq_poll_descriptors_count")?,
                poll_descriptors: load_sym(h, c"snd_seq_poll_descriptors")?,
                event_input: load_sym(h, c"snd_seq_event_input")?,
                event_output_direct: load_sym(h, c"snd_seq_event_output_direct")?,
                drain_output: load_sym(h, c"snd_seq_drain_output")?,
                midi_event_new: load_sym(h, c"snd_midi_event_new")?,
                midi_event_free: load_sym(h, c"snd_midi_event_free")?,
                midi_event_no_status: load_sym(h, c"snd_midi_event_no_status")?,
                midi_event_decode: load_sym(h, c"snd_midi_event_decode")?,
                midi_event_encode: load_sym(h, c"snd_midi_event_encode")?,
                midi_event_reset_decode: load_sym(h, c"snd_midi_event_reset_decode")?,
                midi_event_reset_encode: load_sym(h, c"snd_midi_event_reset_encode")?,
                client_info_sizeof: load_sym(h, c"snd_seq_client_info_sizeof")?,
                client_info_set_client: load_sym(h, c"snd_seq_client_info_set_client")?,
                client_info_get_client: load_sym(h, c"snd_seq_client_info_get_client")?,
                client_info_get_name: load_sym(h, c"snd_seq_client_info_get_name")?,
                query_next_client: load_sym(h, c"snd_seq_query_next_client")?,
                port_info_sizeof: load_sym(h, c"snd_seq_port_info_sizeof")?,
                port_info_set_client: load_sym(h, c"snd_seq_port_info_set_client")?,
                port_info_set_port: load_sym(h, c"snd_seq_port_info_set_port")?,
                port_info_get_port: load_sym(h, c"snd_seq_port_info_get_port")?,
                port_info_get_name: load_sym(h, c"snd_seq_port_info_get_name")?,
                port_info_get_capability: load_sym(h, c"snd_seq_port_info_get_capability")?,
                port_info_get_type: load_sym(h, c"snd_seq_port_info_get_type")?,
                query_next_port: load_sym(h, c"snd_seq_query_next_port")?,
            })
        }
    })
    .as_ref()
}

// ============================================================================
// SysEx Accumulator & UMP (CoreMIDI 2.0) Data64 (`MT = 0x3`) Conversion
// ============================================================================

/// Reassembles multi-chunk SysEx (`0xF0 ... 0xF7`) from ALSA sequencer events while
/// passing interleaved realtime messages (`0xF8..=0xFF`) straight through immediately.
#[derive(Default)]
pub(crate) struct SysexAccumulator {
    buf: Vec<u8>,
    in_sysex: bool,
}

impl SysexAccumulator {
    pub(crate) fn push_chunk(&mut self, chunk: &[u8]) -> Vec<Vec<u8>> {
        let mut out = Vec::new();
        let mut non_sysex = Vec::new();
        for &b in chunk {
            if b >= 0xF8 {
                // Realtime messages may interleave anywhere inside SysEx without aborting it.
                if !non_sysex.is_empty() {
                    out.push(core::mem::take(&mut non_sysex));
                }
                out.push(vec![b]);
                continue;
            }
            if b == 0xF0 {
                if !non_sysex.is_empty() {
                    out.push(core::mem::take(&mut non_sysex));
                }
                self.buf.clear();
                self.buf.push(0xF0);
                self.in_sysex = true;
                continue;
            }
            if self.in_sysex {
                if b == 0xF7 {
                    if self.buf.len() < MIDI_SYSEX_BUF_SIZE {
                        self.buf.push(0xF7);
                    }
                    out.push(core::mem::take(&mut self.buf));
                    self.in_sysex = false;
                } else if (b & 0x80) != 0 {
                    // Unexpected non-realtime status byte aborts incomplete SysEx cleanly.
                    self.buf.clear();
                    self.in_sysex = false;
                    non_sysex.push(b);
                } else if self.buf.len() < MIDI_SYSEX_BUF_SIZE {
                    self.buf.push(b);
                }
            } else {
                non_sysex.push(b);
            }
        }
        if !non_sysex.is_empty() {
            out.push(non_sysex);
        }
        out
    }
}

fn push_sysex7_packet(words: &mut Vec<u32>, status: u32, payload: &[u8]) {
    let n = payload.len().min(6);
    let mut b = [0u8; 6];
    b[..n].copy_from_slice(&payload[..n]);
    let w0 = 0x3000_0000
        | ((status & 0xF) << 20)
        | ((n as u32) << 16)
        | ((b[0] as u32) << 8)
        | (b[1] as u32);
    let w1 = ((b[2] as u32) << 24)
        | ((b[3] as u32) << 16)
        | ((b[4] as u32) << 8)
        | (b[5] as u32);
    words.push(w0);
    words.push(w1);
}

/// Convert raw MIDI 1.0 message bytes (including SysEx `0xF0..0xF7`) into Universal MIDI Packet
/// (UMP) 32-bit words (group 0, including `MT = 0x3` Data64 SysEx7 packets).
pub(crate) fn midi1_bytes_to_ump_words(bytes: &[u8]) -> Vec<u32> {
    let mut words = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let b0 = bytes[i];
        match b0 {
            0xF0 => {
                // Find terminating 0xF7; encode interior bytes in 6-byte SysEx7 UMP packets.
                let start = i + 1;
                let end_rel = bytes[start..].iter().position(|&b| b == 0xF7);
                let (interior, next_i) = match end_rel {
                    Some(rel) => (&bytes[start..start + rel], start + rel + 1),
                    None => (&bytes[start..], bytes.len()),
                };
                if interior.len() <= 6 {
                    push_sysex7_packet(&mut words, 0x0 /* Complete */, interior);
                } else {
                    let chunks: Vec<&[u8]> = interior.chunks(6).collect();
                    let last = chunks.len() - 1;
                    for (ci, chunk) in chunks.into_iter().enumerate() {
                        let status = if ci == 0 {
                            0x1 // Start
                        } else if ci == last {
                            0x3 // End
                        } else {
                            0x2 // Continue
                        };
                        push_sysex7_packet(&mut words, status, chunk);
                    }
                }
                i = next_i;
            }
            0x80..=0xBF | 0xE0..=0xEF => {
                if i + 2 >= bytes.len() {
                    break;
                }
                words.push(
                    0x2000_0000
                        | ((b0 as u32) << 16)
                        | ((bytes[i + 1] as u32) << 8)
                        | (bytes[i + 2] as u32),
                );
                i += 3;
            }
            0xC0..=0xDF => {
                if i + 1 >= bytes.len() {
                    break;
                }
                words.push(0x2000_0000 | ((b0 as u32) << 16) | ((bytes[i + 1] as u32) << 8));
                i += 2;
            }
            0xF1 | 0xF3 => {
                if i + 1 >= bytes.len() {
                    break;
                }
                words.push(0x1000_0000 | ((b0 as u32) << 16) | ((bytes[i + 1] as u32) << 8));
                i += 2;
            }
            0xF2 => {
                if i + 2 >= bytes.len() {
                    break;
                }
                words.push(
                    0x1000_0000
                        | ((b0 as u32) << 16)
                        | ((bytes[i + 1] as u32) << 8)
                        | (bytes[i + 2] as u32),
                );
                i += 3;
            }
            0xF6 | 0xF8 | 0xFA | 0xFB | 0xFC | 0xFE | 0xFF => {
                words.push(0x1000_0000 | ((b0 as u32) << 16));
                i += 1;
            }
            _ => {
                i += 1;
            }
        }
    }
    words
}

/// Convert Universal MIDI Packet (UMP) 32-bit words (including `MT = 0x3` SysEx7 and
/// `MT = 0x4` MIDI 2.0 channel voice) into MIDI 1.0 wire bytes.
pub(crate) fn ump_words_to_midi1_bytes(words: &[u32]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < words.len() {
        let w = words[i];
        match w >> 28 {
            0x1 => {
                let st = ((w >> 16) & 0xFF) as u8;
                let d1 = ((w >> 8) & 0xFF) as u8;
                let d2 = (w & 0xFF) as u8;
                match st {
                    0xF6 | 0xF8..=0xFF => out.push(st),
                    0xF1 | 0xF3 => out.extend_from_slice(&[st, d1]),
                    0xF2 => out.extend_from_slice(&[st, d1, d2]),
                    _ => {}
                }
                i += 1;
            }
            0x2 => {
                let st = ((w >> 16) & 0xFF) as u8;
                let d1 = ((w >> 8) & 0xFF) as u8;
                let d2 = (w & 0xFF) as u8;
                if (0xC0..=0xDF).contains(&st) {
                    out.extend_from_slice(&[st, d1]);
                } else if (0x80..=0xEF).contains(&st) {
                    out.extend_from_slice(&[st, d1, d2]);
                }
                i += 1;
            }
            0x3 if i + 1 < words.len() => {
                let w2 = words[i + 1];
                let status = (w >> 20) & 0xF;
                let count = ((w >> 16) & 0xF).min(6) as usize;
                let data = [
                    ((w >> 8) & 0xFF) as u8,
                    (w & 0xFF) as u8,
                    ((w2 >> 24) & 0xFF) as u8,
                    ((w2 >> 16) & 0xFF) as u8,
                    ((w2 >> 8) & 0xFF) as u8,
                    (w2 & 0xFF) as u8,
                ];
                if status == 0x0 || status == 0x1 {
                    out.push(0xF0);
                }
                out.extend_from_slice(&data[..count]);
                if status == 0x0 || status == 0x3 {
                    out.push(0xF7);
                }
                i += 2;
            }
            0x4 if i + 1 < words.len() => {
                let w2 = words[i + 1];
                let st = ((w >> 16) & 0xFF) as u8;
                let d1 = ((w >> 8) & 0xFF) as u8;
                match st & 0xF0 {
                    0x80 | 0x90 => {
                        let vel = ((w2 >> 25) & 0x7F) as u8;
                        out.extend_from_slice(&[st, d1, vel]);
                    }
                    0xB0 => {
                        let val = ((w2 >> 25) & 0x7F) as u8;
                        out.extend_from_slice(&[st, d1, val]);
                    }
                    0xC0 => {
                        let prog = ((w2 >> 24) & 0x7F) as u8;
                        out.extend_from_slice(&[st, prog]);
                    }
                    0xE0 => {
                        let lsb = ((w2 >> 18) & 0x7F) as u8;
                        let msb = ((w2 >> 25) & 0x7F) as u8;
                        out.extend_from_slice(&[st, lsb, msb]);
                    }
                    _ => {}
                }
                i += 2;
            }
            _ => {
                i += 1;
            }
        }
    }
    out
}

// ============================================================================
// Client / Hotplug (`System:Announce`), Ports, and Virtual Endpoint Registries
// ============================================================================

#[derive(Clone, Copy)]
struct MidiClientEntry {
    notify_proc: usize,
    notify_ref_con: usize,
}

static MIDI_CLIENTS: LazyLock<Mutex<HashMap<u32, MidiClientEntry>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static HOTPLUG_STARTED: AtomicBool = AtomicBool::new(false);
static OWN_ALSA_CLIENT_IDS: LazyLock<Mutex<HashSet<c_int>>> =
    LazyLock::new(|| Mutex::new(HashSet::new()));

fn register_own_alsa_client(cid: c_int) {
    if cid > 0 {
        OWN_ALSA_CLIENT_IDS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(cid);
    }
}

fn unregister_own_alsa_client(cid: c_int) {
    if cid > 0 {
        OWN_ALSA_CLIENT_IDS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&cid);
    }
}

fn is_own_alsa_client(cid: c_int) -> bool {
    cid > 0
        && OWN_ALSA_CLIENT_IDS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains(&cid)
}

fn port_signature(ports: &[RawMidiPort]) -> Vec<(u8, u32, u32, String, String, bool, bool)> {
    let mut sig: Vec<_> = ports
        .iter()
        .map(|p| {
            (
                p.backend_tag,
                p.client_id,
                p.port_id,
                p.client_name.clone(),
                p.port_name.clone(),
                p.can_source,
                p.can_dest,
            )
        })
        .collect();
    sig.sort();
    sig
}

fn fire_setup_changed_notifications() {
    MIDI_PORTS_DIRTY.store(true, Ordering::Release);
    let clients: Vec<MidiClientEntry> = MIDI_CLIENTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .values()
        .copied()
        .filter(|c| c.notify_proc != 0)
        .collect();
    if clients.is_empty() {
        return;
    }
    let notif = MidiNotification {
        message_id: K_MIDI_MSG_SETUP_CHANGED,
        message_size: core::mem::size_of::<MidiNotification>() as u32,
    };
    for c in clients {
        let f: extern "C" fn(*const MidiNotification, *mut c_void) =
            unsafe { core::mem::transmute(c.notify_proc) };
        f(&raw const notif, c.notify_ref_con as *mut c_void);
    }
}

/// Drain any queued `kMIDIMsgSetupChanged` notification on the main runloop thread.
pub fn drain_pending_notifications() -> usize {
    if PENDING_SETUP_CHANGED.swap(false, Ordering::AcqRel) {
        fire_setup_changed_notifications();
        1
    } else {
        0
    }
}

fn ensure_hotplug_thread() {
    if cfg!(test) || HOTPLUG_STARTED.swap(true, Ordering::AcqRel) {
        return;
    }
    let Some(api) = alsa_seq_api() else {
        return;
    };
    let _ = std::thread::Builder::new()
        .name("coremidi-hotplug".to_string())
        .spawn(move || {
            init_thread_tsd_opt();
            let mut seq: *mut c_void = core::ptr::null_mut();
            if unsafe {
                (api.open)(
                    &raw mut seq,
                    c"default".as_ptr(),
                    SND_SEQ_OPEN_DUPLEX,
                    SND_SEQ_NONBLOCK,
                )
            } < 0
                || seq.is_null()
            {
                return;
            }
            let own_cid = unsafe { (api.client_id)(seq) };
            register_own_alsa_client(own_cid);
            unsafe { (api.set_client_name)(seq, c"macrun-hotplug".as_ptr()) };
            let my_port = unsafe {
                (api.create_simple_port)(
                    seq,
                    c"Announce".as_ptr(),
                    SND_SEQ_PORT_CAPS_VIRT_DST | SND_SEQ_PORT_CAP_NO_EXPORT,
                    SND_SEQ_PORT_TYPE_APP_MIDI,
                )
            };
            if my_port < 0
                || unsafe {
                    (api.connect_from)(
                        seq,
                        my_port,
                        SND_SEQ_CLIENT_SYSTEM,
                        SND_SEQ_PORT_SYSTEM_ANNOUNCE,
                    )
                } < 0
            {
                unregister_own_alsa_client(own_cid);
                unsafe { (api.close)(seq) };
                return;
            }
            let mut prev_sig = port_signature(&query_live_ports());
            let nfds = unsafe { (api.poll_descriptors_count)(seq, POLLIN) }.max(1) as usize;
            let mut pfds = vec![PollFd::default(); nfds];
            loop {
                let got =
                    unsafe { (api.poll_descriptors)(seq, pfds.as_mut_ptr(), nfds as c_uint, POLLIN) };
                if got <= 0 {
                    std::thread::sleep(Duration::from_millis(200));
                    continue;
                }
                let rc = unsafe { poll(pfds.as_mut_ptr(), got as usize, 500) };
                if rc <= 0 {
                    continue;
                }
                let mut changed = false;
                loop {
                    let mut ev_ptr: *mut SndSeqEvent = core::ptr::null_mut();
                    let n = unsafe { (api.event_input)(seq, &raw mut ev_ptr) };
                    if n < 0 || ev_ptr.is_null() {
                        break;
                    }
                    let ev_type = unsafe { (*ev_ptr).event_type };
                    if matches!(
                        ev_type,
                        SND_SEQ_EVENT_PORT_START
                            | SND_SEQ_EVENT_PORT_EXIT
                            | SND_SEQ_EVENT_PORT_CHANGE
                    ) {
                        let addr_client = unsafe { (*ev_ptr).data[0] } as c_int;
                        if !is_own_alsa_client(addr_client) {
                            changed = true;
                        }
                    }
                }
                if changed {
                    std::thread::sleep(Duration::from_millis(20));
                    loop {
                        let mut ev_ptr: *mut SndSeqEvent = core::ptr::null_mut();
                        if unsafe { (api.event_input)(seq, &raw mut ev_ptr) } < 0
                            || ev_ptr.is_null()
                        {
                            break;
                        }
                    }
                    let new_sig = port_signature(&query_live_ports());
                    if new_sig != prev_sig {
                        prev_sig = new_sig;
                        MIDI_PORTS_DIRTY.store(true, Ordering::Release);
                        PENDING_SETUP_CHANGED.store(true, Ordering::Release);
                        if !wake_main_runloop_opt() {
                            PENDING_SETUP_CHANGED.store(false, Ordering::Release);
                            fire_setup_changed_notifications();
                        }
                    }
                }
            }
        });
}

struct MidiConnState {
    running: Arc<AtomicBool>,
    wake_wfd: c_int,
    is_jack: bool,
    thread: Option<JoinHandle<()>>,
}

struct MidiInputPortState {
    read_proc: usize,
    read_ref_con: usize,
    block_ptr: usize,
    protocol: i32,
    connections: HashMap<u32, MidiConnState>,
}

static MIDI_INPUT_PORTS: LazyLock<Mutex<HashMap<u32, MidiInputPortState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

struct VirtualSourceState {
    name: String,
    unique_id: i32,
    alsa_client_id: c_int,
    seq: *mut c_void,
    my_port: c_int,
    encoder: *mut c_void,
}

unsafe impl Send for VirtualSourceState {}

static VIRTUAL_SOURCES: LazyLock<Mutex<HashMap<u32, VirtualSourceState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

struct VirtualDestState {
    name: String,
    unique_id: i32,
    #[allow(dead_code)]
    alsa_client_id: c_int,
    running: Arc<AtomicBool>,
    wake_wfd: c_int,
    thread: Option<JoinHandle<()>>,
}

static VIRTUAL_DESTINATIONS: LazyLock<Mutex<HashMap<u32, VirtualDestState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

static MIDI_INT_PROPS: LazyLock<Mutex<HashMap<(u32, String), i32>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static MIDI_STR_PROPS: LazyLock<Mutex<HashMap<(u32, String), String>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static MIDI_DATA_PROPS: LazyLock<Mutex<HashMap<(u32, String), Vec<u8>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

struct AlsaSeqQuery {
    seq: *mut c_void,
    #[allow(dead_code)]
    client_id: c_int,
}

unsafe impl Send for AlsaSeqQuery {}

static ALSA_SEQ_QUERY: LazyLock<Mutex<Option<AlsaSeqQuery>>> = LazyLock::new(|| Mutex::new(None));

struct AlsaSeqOut {
    seq: *mut c_void,
    my_port: c_int,
    encoder: *mut c_void,
}

unsafe impl Send for AlsaSeqOut {}

static ALSA_SEQ_OUT: LazyLock<Mutex<Option<AlsaSeqOut>>> = LazyLock::new(|| Mutex::new(None));

fn encode_and_send_on_alsa(
    api: &AlsaSeqApi,
    seq: *mut c_void,
    encoder: *mut c_void,
    my_port: c_int,
    dest_addr: [u8; 2],
    bytes: &[u8],
) {
    unsafe { (api.midi_event_reset_encode)(encoder) };
    let mut offset = 0usize;
    let mut sent_any = false;
    while offset < bytes.len() {
        let mut ev = SndSeqEvent::default();
        let consumed = unsafe {
            (api.midi_event_encode)(
                encoder,
                bytes.as_ptr().add(offset),
                (bytes.len() - offset) as c_long,
                &raw mut ev,
            )
        };
        if consumed <= 0 {
            break;
        }
        offset += consumed as usize;
        if ev.event_type != SND_SEQ_EVENT_NONE {
            ev.queue = SND_SEQ_QUEUE_DIRECT;
            ev.source = [0, my_port as u8];
            ev.dest = dest_addr;
            unsafe { (api.event_output_direct)(seq, &raw mut ev) };
            sent_any = true;
        }
    }
    if sent_any {
        unsafe {
            let _ = (api.drain_output)(seq);
        }
    }
}

fn deliver_to_receiver(
    read_proc: usize,
    read_ref_con: usize,
    block_ptr: usize,
    protocol: i32,
    conn_ref_con: usize,
    timestamp: u64,
    msg: &[u8],
) {
    if msg.is_empty() {
        return;
    }
    if block_ptr != 0 {
        let words = midi1_bytes_to_ump_words(msg);
        if words.is_empty() {
            return;
        }
        let needed = 8 + 12 + words.len() * 4;
        let mut stack_buf = [0u8; 256];
        let mut heap_buf: Vec<u8>;
        let buf: &mut [u8] = if needed <= stack_buf.len() {
            &mut stack_buf[..needed]
        } else {
            heap_buf = vec![0u8; needed];
            &mut heap_buf
        };
        let pkt0 = midi_event_list_init(
            buf.as_mut_ptr(),
            if protocol == 0 { 1 } else { protocol },
        );
        let next = midi_event_list_add(
            buf.as_mut_ptr(),
            buf.len(),
            pkt0,
            timestamp,
            words.len(),
            words.as_ptr(),
        );
        if !next.is_null() {
            let invoke = unsafe { *((block_ptr + 16) as *const usize) };
            if invoke != 0 {
                let f: extern "C" fn(*const c_void, *const c_void, *mut c_void) =
                    unsafe { core::mem::transmute(invoke) };
                f(
                    block_ptr as *const c_void,
                    buf.as_ptr() as *const c_void,
                    conn_ref_con as *mut c_void,
                );
            }
        }
    } else if read_proc != 0 {
        let needed = 4 + 10 + msg.len();
        let mut stack_buf = [0u8; 256];
        let mut heap_buf: Vec<u8>;
        let buf: &mut [u8] = if needed <= stack_buf.len() {
            &mut stack_buf[..needed]
        } else {
            heap_buf = vec![0u8; needed];
            &mut heap_buf
        };
        let pkt0 = midi_packet_list_init(buf.as_mut_ptr());
        let next = midi_packet_list_add(
            buf.as_mut_ptr(),
            buf.len(),
            pkt0,
            timestamp,
            msg.len(),
            msg.as_ptr(),
        );
        if !next.is_null() {
            let f: extern "C" fn(*const c_void, *mut c_void, *mut c_void) =
                unsafe { core::mem::transmute(read_proc) };
            f(
                buf.as_ptr() as *const c_void,
                read_ref_con as *mut c_void,
                conn_ref_con as *mut c_void,
            );
        }
    }
}

fn deliver_from_jack(port_id: u32, _source: u32, timestamp: u64, msg: &[u8]) {
    let target = {
        let g = MIDI_INPUT_PORTS.lock().unwrap_or_else(|e| e.into_inner());
        g.get(&port_id)
            .map(|ps| (ps.read_proc, ps.read_ref_con, ps.block_ptr, ps.protocol))
    };
    if let Some((rp, rrc, bp, proto)) = target {
        deliver_to_receiver(rp, rrc, bp, proto, 0, timestamp, msg);
    }
}

fn decode_pktlist_bytes(pktlist: *const u8) -> Vec<u8> {
    if pktlist.is_null() {
        return Vec::new();
    }
    let num_packets = unsafe { core::ptr::read_unaligned(pktlist as *const u32) } as usize;
    if num_packets == 0 || num_packets > 4096 {
        return Vec::new();
    }
    let mut ptr = unsafe { pktlist.add(4) };
    let mut bytes = Vec::new();
    for _ in 0..num_packets {
        let len = unsafe { core::ptr::read_unaligned(ptr.add(8) as *const u16) } as usize;
        if len > MIDI_SYSEX_BUF_SIZE || bytes.len().saturating_add(len) > MIDI_SYSEX_BUF_SIZE {
            break;
        }
        let data = unsafe { core::slice::from_raw_parts(ptr.add(10), len) };
        bytes.extend_from_slice(data);
        ptr = unsafe { ptr.add(10 + len) };
    }
    bytes
}

fn decode_evtlist_bytes(evtlist: *const u8) -> Vec<u8> {
    if evtlist.is_null() {
        return Vec::new();
    }
    let num_packets = unsafe { core::ptr::read_unaligned(evtlist.add(4) as *const u32) } as usize;
    if num_packets == 0 || num_packets > 4096 {
        return Vec::new();
    }
    let mut ptr = unsafe { evtlist.add(8) };
    let mut all_words = Vec::new();
    for _ in 0..num_packets {
        let wc = unsafe { core::ptr::read_unaligned(ptr.add(8) as *const u32) } as usize;
        if wc > 16384 || all_words.len().saturating_add(wc) > 32768 {
            break;
        }
        let words_ptr = unsafe { ptr.add(12) as *const u32 };
        for j in 0..wc {
            all_words.push(unsafe { core::ptr::read_unaligned(words_ptr.add(j)) });
        }
        ptr = unsafe { ptr.add(12 + wc * 4) };
    }
    ump_words_to_midi1_bytes(&all_words)
}

fn send_midi1_bytes_to_dest(dest: u32, bytes: &[u8]) -> i32 {
    if bytes.is_empty() {
        return 0;
    }
    let Some(dst_info) = host_midi_ports()
        .into_iter()
        .find(|p| p.can_dest && p.dest_handle == dest)
    else {
        return 0;
    };
    if let Some(ref jack_name) = dst_info.jack_port_name {
        let _ = jack::send_to_dest(jack_name, bytes);
        return 0;
    }
    let Some(api) = alsa_seq_api() else {
        return 0;
    };
    let mut guard = ALSA_SEQ_OUT.lock().unwrap_or_else(|e| e.into_inner());
    if guard.is_none() {
        let mut seq: *mut c_void = core::ptr::null_mut();
        if unsafe {
            (api.open)(
                &raw mut seq,
                c"default".as_ptr(),
                SND_SEQ_OPEN_DUPLEX,
                SND_SEQ_NONBLOCK,
            )
        } < 0
            || seq.is_null()
        {
            return 0;
        }
        let own_cid = unsafe { (api.client_id)(seq) };
        register_own_alsa_client(own_cid);
        unsafe { (api.set_client_name)(seq, c"macrun".as_ptr()) };
        let my_port = unsafe {
            (api.create_simple_port)(
                seq,
                c"CoreMIDI Out".as_ptr(),
                SND_SEQ_PORT_CAPS_DUPLEX | SND_SEQ_PORT_CAP_NO_EXPORT,
                SND_SEQ_PORT_TYPE_APP_MIDI,
            )
        };
        if my_port < 0 {
            unregister_own_alsa_client(own_cid);
            unsafe { (api.close)(seq) };
            return 0;
        }
        let mut encoder: *mut c_void = core::ptr::null_mut();
        if unsafe { (api.midi_event_new)(MIDI_SYSEX_BUF_SIZE, &raw mut encoder) } < 0
            || encoder.is_null()
        {
            unregister_own_alsa_client(own_cid);
            unsafe { (api.close)(seq) };
            return 0;
        }
        unsafe { (api.midi_event_no_status)(encoder, 1) };
        *guard = Some(AlsaSeqOut {
            seq,
            my_port,
            encoder,
        });
    }
    let Some(out) = guard.as_mut() else {
        return 0;
    };
    encode_and_send_on_alsa(
        api,
        out.seq,
        out.encoder,
        out.my_port,
        [dst_info.client_id as u8, dst_info.port_id as u8],
        bytes,
    );
    0
}

// ============================================================================
// Live MIDI Port Discovery & Stable Handle/UID Registry
// ============================================================================

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MidiPortInfo {
    pub client_id: u32,
    pub client_name: String,
    pub port_id: u32,
    pub port_name: String,
    pub can_source: bool,
    pub can_dest: bool,
    pub jack_port_name: Option<String>,
    pub device_handle: u32,
    pub entity_handle: u32,
    pub source_handle: u32,
    pub dest_handle: u32,
    pub device_uid: i32,
    pub entity_uid: i32,
    pub source_uid: i32,
    pub dest_uid: i32,
}

#[derive(Clone, Debug)]
struct RawMidiPort {
    backend_tag: u8,
    client_id: u32,
    client_name: String,
    port_id: u32,
    port_name: String,
    can_source: bool,
    can_dest: bool,
    jack_port_name: Option<String>,
}

#[derive(Default)]
struct MidiPortRegistry {
    next_idx: u32,
    key_to_idx: HashMap<(u8, String, String), u32>,
    ports: Vec<MidiPortInfo>,
    last_refresh: Option<Instant>,
}

impl MidiPortRegistry {
    fn update_with_raw(&mut self, raw_ports: Vec<RawMidiPort>) {
        let mut out = Vec::with_capacity(raw_ports.len());
        for r in raw_ports {
            let key = (r.backend_tag, r.client_name.clone(), r.port_name.clone());
            let idx = *self.key_to_idx.entry(key).or_insert_with(|| {
                let i = self.next_idx;
                self.next_idx += 1;
                i
            });
            out.push(MidiPortInfo {
                client_id: r.client_id,
                client_name: r.client_name,
                port_id: r.port_id,
                port_name: r.port_name,
                can_source: r.can_source,
                can_dest: r.can_dest,
                jack_port_name: r.jack_port_name,
                device_handle: DEVICE_HANDLE_BASE + idx,
                entity_handle: ENTITY_HANDLE_BASE + idx,
                source_handle: SOURCE_HANDLE_BASE + idx,
                dest_handle: DEST_HANDLE_BASE + idx,
                device_uid: DEVICE_UID_BASE + idx as i32,
                entity_uid: ENTITY_UID_BASE + idx as i32,
                source_uid: SOURCE_UID_BASE + idx as i32,
                dest_uid: DEST_UID_BASE + idx as i32,
            });
        }
        self.ports = out;
        self.last_refresh = Some(Instant::now());
    }
}

#[cfg(test)]
static TEST_INCLUDE_MIDI_THROUGH: AtomicBool = AtomicBool::new(false);

pub(crate) fn is_midi_through_name(name: &str) -> bool {
    name.to_ascii_lowercase().contains("midi through")
}

pub(crate) fn include_midi_through() -> bool {
    let env = std::env::var_os("MACRUN_MIDI_INCLUDE_THROUGH")
        .is_some_and(|v| !v.is_empty() && v != "0");
    #[cfg(test)]
    {
        return env || TEST_INCLUDE_MIDI_THROUGH.load(Ordering::Acquire);
    }
    #[cfg(not(test))]
    {
        env
    }
}

fn should_skip_client_name_with_through(cid: u32, name: &str, include_through: bool) -> bool {
    cid == 0
        || name == "System"
        || name == "PipeWire-System"
        || name == "PipeWire-RT-Event"
        || name.starts_with("macrun-hotplug")
        || name.starts_with("macrun-query")
        || name.is_empty()
        || (!include_through && is_midi_through_name(name))
}

#[allow(dead_code)]
fn should_skip_client_name(cid: u32, name: &str) -> bool {
    should_skip_client_name_with_through(cid, name, include_midi_through())
}

fn parse_quoted_name(s: &str) -> Option<&str> {
    let q1 = s.find('"')?;
    let rest = &s[q1 + 1..];
    let q2 = rest.find('"')?;
    Some(&rest[..q2])
}

/// Pure-Rust parser for `/proc/asound/seq/clients`.
pub(crate) fn parse_alsa_seq_clients_with_through(
    text: &str,
    include_through: bool,
) -> Vec<MidiPortInfo> {
    let mut raw = Vec::new();
    let mut cur_client_id: Option<u32> = None;
    let mut cur_client_name = String::new();
    let mut skip_client = true;

    for line in text.lines() {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("Client ") {
            let cid = rest
                .split(|c: char| !c.is_ascii_digit())
                .find(|s| !s.is_empty())
                .and_then(|s| s.parse::<u32>().ok());
            let name = parse_quoted_name(rest).unwrap_or("").to_string();
            cur_client_id = cid;
            skip_client =
                should_skip_client_name_with_through(cid.unwrap_or(0), &name, include_through);
            cur_client_name = name;
            continue;
        }
        if skip_client {
            continue;
        }
        let Some(client_id) = cur_client_id else {
            continue;
        };
        if let Some(rest) = t.strip_prefix("Port ") {
            let port_id = rest
                .split(|c: char| !c.is_ascii_digit())
                .find(|s| !s.is_empty())
                .and_then(|s| s.parse::<u32>().ok())
                .unwrap_or(0);
            let Some(port_name) = parse_quoted_name(rest) else {
                continue;
            };
            if !include_through && is_midi_through_name(port_name) {
                continue;
            }
            let caps = rest
                .find('(')
                .and_then(|p1| rest[p1 + 1..].find(')').map(|p2| &rest[p1 + 1..p1 + 1 + p2]))
                .unwrap_or("");
            let can_source = caps.contains('R') || caps.contains('r') || rest.contains("[In]");
            let can_dest = caps.contains('W') || caps.contains('w') || rest.contains("[Out]");
            let both = rest.contains("[In/Out]");
            let can_source = can_source || both;
            let can_dest = can_dest || both;
            if !can_source && !can_dest {
                continue;
            }
            raw.push(RawMidiPort {
                backend_tag: 0,
                client_id,
                client_name: cur_client_name.clone(),
                port_id,
                port_name: port_name.to_string(),
                can_source,
                can_dest,
                jack_port_name: None,
            });
        }
    }
    let mut reg = MidiPortRegistry::default();
    reg.update_with_raw(raw);
    reg.ports
}

#[allow(dead_code)]
pub(crate) fn parse_alsa_seq_clients(text: &str) -> Vec<MidiPortInfo> {
    parse_alsa_seq_clients_with_through(text, false)
}

fn query_alsa_seq_ports() -> Option<Vec<RawMidiPort>> {
    let api = alsa_seq_api()?;
    let include_through = include_midi_through();
    let mut guard = ALSA_SEQ_QUERY.lock().unwrap_or_else(|e| e.into_inner());
    if guard.is_none() {
        let mut seq: *mut c_void = core::ptr::null_mut();
        if unsafe {
            (api.open)(
                &raw mut seq,
                c"default".as_ptr(),
                SND_SEQ_OPEN_DUPLEX,
                SND_SEQ_NONBLOCK,
            )
        } < 0
            || seq.is_null()
        {
            return None;
        }
        let cid = unsafe { (api.client_id)(seq) };
        register_own_alsa_client(cid);
        unsafe { (api.set_client_name)(seq, c"macrun-query".as_ptr()) };
        *guard = Some(AlsaSeqQuery { seq, client_id: cid });
    }
    let q = guard.as_ref()?;
    let seq = q.seq;
    let self_cid = q.client_id;
    let cinfo_sz = unsafe { (api.client_info_sizeof)() }.max(64);
    let pinfo_sz = unsafe { (api.port_info_sizeof)() }.max(64);
    let mut cinfo = vec![0u8; cinfo_sz];
    let mut pinfo = vec![0u8; pinfo_sz];
    let mut out = Vec::new();

    unsafe { (api.client_info_set_client)(cinfo.as_mut_ptr() as *mut c_void, -1) };
    while unsafe { (api.query_next_client)(seq, cinfo.as_mut_ptr() as *mut c_void) } >= 0 {
        let cid = unsafe { (api.client_info_get_client)(cinfo.as_ptr() as *const c_void) };
        if cid == self_cid || cid <= 0 || is_own_alsa_client(cid) {
            continue;
        }
        let cname_ptr = unsafe { (api.client_info_get_name)(cinfo.as_ptr() as *const c_void) };
        let cname = if cname_ptr.is_null() {
            String::new()
        } else {
            unsafe { CStr::from_ptr(cname_ptr) }
                .to_string_lossy()
                .into_owned()
        };
        if should_skip_client_name_with_through(cid as u32, &cname, include_through) {
            continue;
        }

        unsafe {
            (api.port_info_set_client)(pinfo.as_mut_ptr() as *mut c_void, cid);
            (api.port_info_set_port)(pinfo.as_mut_ptr() as *mut c_void, -1);
        }
        while unsafe { (api.query_next_port)(seq, pinfo.as_mut_ptr() as *mut c_void) } >= 0 {
            let pid = unsafe { (api.port_info_get_port)(pinfo.as_ptr() as *const c_void) };
            let caps = unsafe { (api.port_info_get_capability)(pinfo.as_ptr() as *const c_void) };
            let _ptype = unsafe { (api.port_info_get_type)(pinfo.as_ptr() as *const c_void) };
            if (caps & SND_SEQ_PORT_CAP_NO_EXPORT) != 0 {
                continue;
            }
            let can_source = (caps & (SND_SEQ_PORT_CAP_READ | SND_SEQ_PORT_CAP_SUBS_READ))
                == (SND_SEQ_PORT_CAP_READ | SND_SEQ_PORT_CAP_SUBS_READ);
            let can_dest = (caps & (SND_SEQ_PORT_CAP_WRITE | SND_SEQ_PORT_CAP_SUBS_WRITE))
                == (SND_SEQ_PORT_CAP_WRITE | SND_SEQ_PORT_CAP_SUBS_WRITE);
            if !can_source && !can_dest {
                continue;
            }
            let pname_ptr = unsafe { (api.port_info_get_name)(pinfo.as_ptr() as *const c_void) };
            let pname = if pname_ptr.is_null() {
                format!("Port {pid}")
            } else {
                unsafe { CStr::from_ptr(pname_ptr) }
                    .to_string_lossy()
                    .into_owned()
            };
            if !include_through && is_midi_through_name(&pname) {
                continue;
            }
            out.push(RawMidiPort {
                backend_tag: 0,
                client_id: cid as u32,
                client_name: cname.clone(),
                port_id: pid as u32,
                port_name: pname,
                can_source,
                can_dest,
                jack_port_name: None,
            });
        }
    }

    Some(out)
}

fn query_live_ports() -> Vec<RawMidiPort> {
    if jack::active_midi_backend() == jack::MidiBackend::Jack && jack::jack_available() {
        let jports = jack::enumerate_jack_midi_ports();
        if !jports.is_empty() {
            return jports
                .into_iter()
                .enumerate()
                .map(|(idx, (full_name, can_source, can_dest))| {
                    let (client, port) = full_name
                        .split_once(':')
                        .map(|(c, p)| (c.to_string(), p.to_string()))
                        .unwrap_or_else(|| ("JACK".to_string(), full_name.clone()));
                    RawMidiPort {
                        backend_tag: 1,
                        client_id: 0,
                        client_name: client,
                        port_id: idx as u32,
                        port_name: port,
                        can_source,
                        can_dest,
                        jack_port_name: Some(full_name),
                    }
                })
                .collect();
        }
    }
    if let Some(alsa_ports) = query_alsa_seq_ports() {
        return alsa_ports;
    }
    let include_through = include_midi_through();
    std::fs::read_to_string("/proc/asound/seq/clients")
        .map(|txt| {
            parse_alsa_seq_clients_with_through(&txt, include_through)
                .into_iter()
                .map(|p| RawMidiPort {
                    backend_tag: 0,
                    client_id: p.client_id,
                    client_name: p.client_name,
                    port_id: p.port_id,
                    port_name: p.port_name,
                    can_source: p.can_source,
                    can_dest: p.can_dest,
                    jack_port_name: None,
                })
                .collect()
        })
        .unwrap_or_default()
}

static MIDI_PORT_REGISTRY: LazyLock<Mutex<MidiPortRegistry>> =
    LazyLock::new(|| Mutex::new(MidiPortRegistry::default()));

fn host_midi_ports() -> Vec<MidiPortInfo> {
    let mut reg = MIDI_PORT_REGISTRY.lock().unwrap_or_else(|e| e.into_inner());
    let dirty = MIDI_PORTS_DIRTY.swap(false, Ordering::AcqRel);
    let stale = reg
        .last_refresh
        .is_none_or(|t| t.elapsed() >= PORT_CACHE_TTL);
    if dirty || stale {
        let raw = query_live_ports();
        reg.update_with_raw(raw);
    }
    reg.ports.clone()
}

fn lookup_obj_in_ports(ports: &[MidiPortInfo], obj: u32) -> Option<(&MidiPortInfo, i32)> {
    for p in ports {
        if obj == p.device_handle {
            return Some((p, K_MIDI_OBJ_TYPE_DEVICE));
        }
        if obj == p.entity_handle {
            return Some((p, K_MIDI_OBJ_TYPE_ENTITY));
        }
        if p.can_source && obj == p.source_handle {
            return Some((p, K_MIDI_OBJ_TYPE_SOURCE));
        }
        if p.can_dest && obj == p.dest_handle {
            return Some((p, K_MIDI_OBJ_TYPE_DESTINATION));
        }
    }
    None
}

fn lookup_uid_in_ports(ports: &[MidiPortInfo], uid: i32) -> Option<(u32, i32)> {
    for p in ports {
        if uid == p.device_uid {
            return Some((p.device_handle, K_MIDI_OBJ_TYPE_DEVICE));
        }
        if uid == p.entity_uid {
            return Some((p.entity_handle, K_MIDI_OBJ_TYPE_ENTITY));
        }
        if p.can_source && uid == p.source_uid {
            return Some((p.source_handle, K_MIDI_OBJ_TYPE_SOURCE));
        }
        if p.can_dest && uid == p.dest_uid {
            return Some((p.dest_handle, K_MIDI_OBJ_TYPE_DESTINATION));
        }
    }
    None
}

fn lookup_string_prop_in_ports(ports: &[MidiPortInfo], obj: u32, key: &str) -> Option<String> {
    let (p, kind) = lookup_obj_in_ports(ports, obj)?;
    match key {
        "name" | "kMIDIPropertyName" | "displayName" | "kMIDIPropertyDisplayName" => {
            if kind == K_MIDI_OBJ_TYPE_SOURCE || kind == K_MIDI_OBJ_TYPE_DESTINATION {
                Some(p.port_name.clone())
            } else {
                Some(p.client_name.clone())
            }
        }
        "manufacturer" | "kMIDIPropertyManufacturer" | "model" | "kMIDIPropertyModel" => {
            Some(p.client_name.clone())
        }
        _ => None,
    }
}

fn lookup_int_prop_in_ports(ports: &[MidiPortInfo], obj: u32, key: &str) -> Option<i32> {
    let (p, kind) = lookup_obj_in_ports(ports, obj)?;
    match key {
        "uniqueID" | "kMIDIPropertyUniqueID" => Some(match kind {
            K_MIDI_OBJ_TYPE_DEVICE => p.device_uid,
            K_MIDI_OBJ_TYPE_ENTITY => p.entity_uid,
            K_MIDI_OBJ_TYPE_SOURCE => p.source_uid,
            _ => p.dest_uid,
        }),
        "deviceID" | "kMIDIPropertyDeviceID" => Some(p.device_uid),
        "offline" | "kMIDIPropertyOffline" | "private" | "kMIDIPropertyPrivate" => Some(0),
        _ => None,
    }
}

pub(crate) fn lookup_midi_int_property(obj: u32, prop: *const c_void) -> Option<i32> {
    let key = read_cf_str(prop)?;
    if let Some(&val) = MIDI_INT_PROPS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&(obj, key.clone()))
    {
        return Some(val);
    }
    let ports = host_midi_ports();
    if let Some(val) = lookup_int_prop_in_ports(&ports, obj, &key) {
        return Some(val);
    }
    let virt_uid = VIRTUAL_SOURCES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&obj)
        .map(|v| v.unique_id)
        .or_else(|| {
            VIRTUAL_DESTINATIONS
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get(&obj)
                .map(|v| v.unique_id)
        });
    if let Some(uid) = virt_uid {
        return match key.as_str() {
            "uniqueID" | "kMIDIPropertyUniqueID" => Some(uid),
            "offline"
            | "kMIDIPropertyOffline"
            | "private"
            | "kMIDIPropertyPrivate"
            | "deviceID"
            | "kMIDIPropertyDeviceID"
            | "singleRealtimeEntity"
            | "kMIDIPropertySingleRealtimeEntity" => Some(0),
            _ => None,
        };
    }
    None
}

fn midi_return_zero() -> c_int {
    0
}

pub extern "C" fn midi_get_number_of_devices() -> usize {
    host_midi_ports().len()
}

pub extern "C" fn midi_get_device(index: usize) -> u32 {
    host_midi_ports()
        .get(index)
        .map(|p| p.device_handle)
        .unwrap_or(0)
}

pub extern "C" fn midi_device_get_number_of_entities(device: u32) -> usize {
    usize::from(host_midi_ports().iter().any(|p| p.device_handle == device))
}

pub extern "C" fn midi_device_get_entity(device: u32, index: usize) -> u32 {
    if index != 0 {
        return 0;
    }
    host_midi_ports()
        .into_iter()
        .find(|p| p.device_handle == device)
        .map(|p| p.entity_handle)
        .unwrap_or(0)
}

pub extern "C" fn midi_entity_get_number_of_sources(entity: u32) -> usize {
    usize::from(
        host_midi_ports()
            .iter()
            .any(|p| p.entity_handle == entity && p.can_source),
    )
}

pub extern "C" fn midi_entity_get_source(entity: u32, index: usize) -> u32 {
    if index != 0 {
        return 0;
    }
    host_midi_ports()
        .into_iter()
        .find(|p| p.entity_handle == entity && p.can_source)
        .map(|p| p.source_handle)
        .unwrap_or(0)
}

pub extern "C" fn midi_entity_get_number_of_destinations(entity: u32) -> usize {
    usize::from(
        host_midi_ports()
            .iter()
            .any(|p| p.entity_handle == entity && p.can_dest),
    )
}

pub extern "C" fn midi_entity_get_destination(entity: u32, index: usize) -> u32 {
    if index != 0 {
        return 0;
    }
    host_midi_ports()
        .into_iter()
        .find(|p| p.entity_handle == entity && p.can_dest)
        .map(|p| p.dest_handle)
        .unwrap_or(0)
}

pub extern "C" fn midi_get_number_of_sources() -> usize {
    host_midi_ports().iter().filter(|p| p.can_source).count()
}

pub extern "C" fn midi_get_source(index: usize) -> u32 {
    host_midi_ports()
        .into_iter()
        .filter(|p| p.can_source)
        .nth(index)
        .map(|p| p.source_handle)
        .unwrap_or(0)
}

pub extern "C" fn midi_get_number_of_destinations() -> usize {
    host_midi_ports().iter().filter(|p| p.can_dest).count()
}

pub extern "C" fn midi_get_destination(index: usize) -> u32 {
    host_midi_ports()
        .into_iter()
        .filter(|p| p.can_dest)
        .nth(index)
        .map(|p| p.dest_handle)
        .unwrap_or(0)
}

pub extern "C" fn midi_object_get_properties(
    obj: u32,
    out_props: *mut *mut c_void,
    _deep: u8,
) -> i32 {
    let mut entries: Vec<(&str, MidiPropVal)> = Vec::new();
    let mut found = false;
    let ports = host_midi_ports();
    if let Some((p, kind)) = lookup_obj_in_ports(&ports, obj) {
        found = true;
        let name = if kind == K_MIDI_OBJ_TYPE_SOURCE || kind == K_MIDI_OBJ_TYPE_DESTINATION {
            p.port_name.clone()
        } else {
            p.client_name.clone()
        };
        let uid = match kind {
            K_MIDI_OBJ_TYPE_DEVICE => p.device_uid,
            K_MIDI_OBJ_TYPE_ENTITY => p.entity_uid,
            K_MIDI_OBJ_TYPE_SOURCE => p.source_uid,
            _ => p.dest_uid,
        };
        entries.push(("name", MidiPropVal::Str(name.clone())));
        entries.push(("displayName", MidiPropVal::Str(name)));
        entries.push(("manufacturer", MidiPropVal::Str(p.client_name.clone())));
        entries.push(("model", MidiPropVal::Str(p.client_name.clone())));
        entries.push(("uniqueID", MidiPropVal::Int(uid)));
        entries.push(("offline", MidiPropVal::Int(0)));
        entries.push(("private", MidiPropVal::Int(0)));
    } else {
        let virt = VIRTUAL_SOURCES
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&obj)
            .map(|v| (v.name.clone(), v.unique_id))
            .or_else(|| {
                VIRTUAL_DESTINATIONS
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .get(&obj)
                    .map(|v| (v.name.clone(), v.unique_id))
            });
        if let Some((name, uid)) = virt {
            found = true;
            entries.push(("name", MidiPropVal::Str(name.clone())));
            entries.push(("displayName", MidiPropVal::Str(name)));
            entries.push(("manufacturer", MidiPropVal::Str("macrun".to_string())));
            entries.push(("model", MidiPropVal::Str("macrun".to_string())));
            entries.push(("uniqueID", MidiPropVal::Int(uid)));
            entries.push(("offline", MidiPropVal::Int(0)));
            entries.push(("private", MidiPropVal::Int(0)));
        }
    }
    if !found {
        if !out_props.is_null() {
            unsafe { *out_props = core::ptr::null_mut() };
        }
        return K_MIDI_OBJECT_NOT_FOUND;
    }
    let custom_ints: Vec<(String, i32)> = MIDI_INT_PROPS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .filter(|((o, _), _)| *o == obj)
        .map(|((_, k), &v)| (k.clone(), v))
        .collect();
    let custom_strs: Vec<(String, String)> = MIDI_STR_PROPS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .filter(|((o, _), _)| *o == obj)
        .map(|((_, k), v)| (k.clone(), v.clone()))
        .collect();
    let mut merged: Vec<(String, MidiPropVal)> = entries
        .into_iter()
        .map(|(k, v)| (k.to_string(), v))
        .collect();
    for (k, v) in custom_ints {
        if let Some(slot) = merged.iter_mut().find(|(ek, _)| *ek == k) {
            slot.1 = MidiPropVal::Int(v);
        } else {
            merged.push((k, MidiPropVal::Int(v)));
        }
    }
    for (k, v) in custom_strs {
        if let Some(slot) = merged.iter_mut().find(|(ek, _)| *ek == k) {
            slot.1 = MidiPropVal::Str(v);
        } else {
            merged.push((k, MidiPropVal::Str(v)));
        }
    }
    let (keys, vals): (Vec<String>, Vec<MidiPropVal>) = merged.into_iter().unzip();
    let refs: Vec<(&str, MidiPropVal)> = keys
        .iter()
        .zip(vals)
        .map(|(k, v)| (k.as_str(), v))
        .collect();
    let dict = create_cf_dict(&refs);
    if !dict.is_null() {
        if !out_props.is_null() {
            unsafe { *out_props = dict };
        }
        0
    } else {
        if !out_props.is_null() {
            unsafe { *out_props = core::ptr::null_mut() };
        }
        K_MIDI_OBJECT_NOT_FOUND
    }
}

pub extern "C" fn midi_get_endpoint(_index: usize) -> u32 {
    0
}

pub extern "C" fn midi_endpoint_get_entity(endpoint: u32, out_entity: *mut u32) -> i32 {
    if let Some(p) = host_midi_ports().into_iter().find(|p| {
        (p.can_source && p.source_handle == endpoint) || (p.can_dest && p.dest_handle == endpoint)
    }) {
        if !out_entity.is_null() {
            unsafe { *out_entity = p.entity_handle };
        }
        return 0;
    }
    if !out_entity.is_null() {
        unsafe { *out_entity = 0 };
    }
    K_MIDI_OBJECT_NOT_FOUND
}

pub extern "C" fn midi_entity_get_device(entity: u32, out_device: *mut u32) -> i32 {
    if let Some(p) = host_midi_ports().into_iter().find(|p| p.entity_handle == entity) {
        if !out_device.is_null() {
            unsafe { *out_device = p.device_handle };
        }
        return 0;
    }
    if !out_device.is_null() {
        unsafe { *out_device = 0 };
    }
    K_MIDI_OBJECT_NOT_FOUND
}

pub extern "C" fn midi_object_find_by_unique_id(
    uid: i32,
    out_obj: *mut u32,
    out_type: *mut i32,
) -> i32 {
    let ports = host_midi_ports();
    if let Some((obj, obj_type)) = lookup_uid_in_ports(&ports, uid) {
        if !out_obj.is_null() {
            unsafe { *out_obj = obj };
        }
        if !out_type.is_null() {
            unsafe { *out_type = obj_type };
        }
        return 0;
    }
    if let Some(&handle) = VIRTUAL_SOURCES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .find_map(|(h, v)| (v.unique_id == uid).then_some(h))
    {
        if !out_obj.is_null() {
            unsafe { *out_obj = handle };
        }
        if !out_type.is_null() {
            unsafe { *out_type = K_MIDI_OBJ_TYPE_SOURCE };
        }
        return 0;
    }
    if let Some(&handle) = VIRTUAL_DESTINATIONS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .find_map(|(h, v)| (v.unique_id == uid).then_some(h))
    {
        if !out_obj.is_null() {
            unsafe { *out_obj = handle };
        }
        if !out_type.is_null() {
            unsafe { *out_type = K_MIDI_OBJ_TYPE_DESTINATION };
        }
        return 0;
    }
    if let Some(obj) = MIDI_INT_PROPS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .iter()
        .find_map(|((o, k), &v)| {
            (v == uid && (k == "uniqueID" || k == "kMIDIPropertyUniqueID")).then_some(*o)
        })
    {
        let obj_type = if VIRTUAL_SOURCES
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .contains_key(&obj)
        {
            K_MIDI_OBJ_TYPE_SOURCE
        } else {
            K_MIDI_OBJ_TYPE_DESTINATION
        };
        if !out_obj.is_null() {
            unsafe { *out_obj = obj };
        }
        if !out_type.is_null() {
            unsafe { *out_type = obj_type };
        }
        return 0;
    }
    if !out_obj.is_null() {
        unsafe { *out_obj = 0 };
    }
    if !out_type.is_null() {
        unsafe { *out_type = 0 };
    }
    K_MIDI_OBJECT_NOT_FOUND
}

pub extern "C" fn midi_object_get_string_property(
    obj: u32,
    prop: *const c_void,
    out_val: *mut *mut c_void,
) -> i32 {
    if let Some(key) = read_cf_str(prop) {
        let custom = MIDI_STR_PROPS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&(obj, key.clone()))
            .cloned();
        let val = custom.or_else(|| {
            let ports = host_midi_ports();
            lookup_string_prop_in_ports(&ports, obj, &key).or_else(|| {
                let virt_name = VIRTUAL_SOURCES
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .get(&obj)
                    .map(|v| v.name.clone())
                    .or_else(|| {
                        VIRTUAL_DESTINATIONS
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .get(&obj)
                            .map(|v| v.name.clone())
                    });
                let name = virt_name?;
                match key.as_str() {
                    "name" | "kMIDIPropertyName" | "displayName" | "kMIDIPropertyDisplayName" => {
                        Some(name)
                    }
                    "manufacturer"
                    | "kMIDIPropertyManufacturer"
                    | "model"
                    | "kMIDIPropertyModel" => Some("macrun".to_string()),
                    _ => None,
                }
            })
        });
        if let Some(v) = val {
            let cf_s = create_cf_str(&v);
            if !cf_s.is_null() {
                if !out_val.is_null() {
                    unsafe { *out_val = cf_s };
                }
                return 0;
            }
        }
    }
    if !out_val.is_null() {
        unsafe { *out_val = core::ptr::null_mut() };
    }
    K_MIDI_UNKNOWN_PROPERTY
}

pub extern "C" fn midi_object_get_cf_property(
    obj: u32,
    prop: *const c_void,
    out_val: *mut *mut c_void,
) -> i32 {
    if let Some(key) = read_cf_str(prop) {
        if let Some(bytes) = MIDI_DATA_PROPS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&(obj, key))
            .cloned()
        {
            let cf_d = create_cf_data(&bytes);
            if !cf_d.is_null() {
                if !out_val.is_null() {
                    unsafe { *out_val = cf_d };
                }
                return 0;
            }
        }
    }
    if !out_val.is_null() {
        unsafe { *out_val = core::ptr::null_mut() };
    }
    K_MIDI_UNKNOWN_PROPERTY
}

pub extern "C" fn midi_object_set_integer_property(
    obj: u32,
    prop: *const c_void,
    val: i32,
) -> i32 {
    if obj != 0 {
        if let Some(key) = read_cf_str(prop) {
            MIDI_INT_PROPS
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert((obj, key), val);
        }
    }
    0
}

pub extern "C" fn midi_object_set_string_property(
    obj: u32,
    prop: *const c_void,
    val: *const c_void,
) -> i32 {
    if obj != 0 {
        if let (Some(key), Some(s)) = (read_cf_str(prop), read_cf_str(val)) {
            MIDI_STR_PROPS
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert((obj, key), s);
        }
    }
    0
}

pub extern "C" fn midi_object_set_data_property(
    obj: u32,
    prop: *const c_void,
    val: *const c_void,
) -> i32 {
    if obj != 0 {
        if let (Some(key), Some(bytes)) = (read_cf_str(prop), read_cf_data(val)) {
            MIDI_DATA_PROPS
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert((obj, key), bytes);
        }
    }
    0
}

pub extern "C" fn midi_object_remove_property(obj: u32, prop: *const c_void) -> i32 {
    if obj != 0 {
        if let Some(key) = read_cf_str(prop) {
            let k = (obj, key);
            MIDI_INT_PROPS
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&k);
            MIDI_STR_PROPS
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&k);
            MIDI_DATA_PROPS
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .remove(&k);
        }
    }
    0
}

pub extern "C" fn midi_client_create(
    _name: *const c_void,
    notify_proc: *const c_void,
    notify_ref_con: *mut c_void,
    out_client: *mut u32,
) -> i32 {
    let client = NEXT_MIDI_HANDLE.fetch_add(1, Ordering::Relaxed);
    if !notify_proc.is_null() {
        MIDI_CLIENTS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(
                client,
                MidiClientEntry {
                    notify_proc: notify_proc as usize,
                    notify_ref_con: notify_ref_con as usize,
                },
            );
        ensure_hotplug_thread();
    }
    if !out_client.is_null() {
        unsafe { *out_client = client };
    }
    0
}

pub extern "C" fn midi_client_dispose(client: u32) -> i32 {
    MIDI_CLIENTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&client);
    0
}

pub extern "C" fn midi_input_port_create(
    _client: u32,
    _port_name: *const c_void,
    read_proc: *const c_void,
    ref_con: *mut c_void,
    out_port: *mut u32,
) -> i32 {
    let port = NEXT_MIDI_HANDLE.fetch_add(1, Ordering::Relaxed);
    MIDI_INPUT_PORTS.lock().unwrap_or_else(|e| e.into_inner()).insert(
        port,
        MidiInputPortState {
            read_proc: read_proc as usize,
            read_ref_con: ref_con as usize,
            block_ptr: 0,
            protocol: 0,
            connections: HashMap::new(),
        },
    );
    if !out_port.is_null() {
        unsafe { *out_port = port };
    }
    0
}

pub extern "C" fn midi_input_port_create_with_protocol(
    _client: u32,
    _port_name: *const c_void,
    protocol: i32,
    out_port: *mut u32,
    receive_block: *const c_void,
) -> i32 {
    let port = NEXT_MIDI_HANDLE.fetch_add(1, Ordering::Relaxed);
    let block_ptr = block_copy_opt(receive_block);
    MIDI_INPUT_PORTS.lock().unwrap_or_else(|e| e.into_inner()).insert(
        port,
        MidiInputPortState {
            read_proc: 0,
            read_ref_con: 0,
            block_ptr,
            protocol,
            connections: HashMap::new(),
        },
    );
    if !out_port.is_null() {
        unsafe { *out_port = port };
    }
    0
}

pub extern "C" fn midi_output_port_create(
    _client: u32,
    _name: *const c_void,
    out_port: *mut u32,
) -> i32 {
    if !out_port.is_null() {
        unsafe { *out_port = NEXT_MIDI_HANDLE.fetch_add(1, Ordering::Relaxed) };
    }
    0
}

fn spawn_alsa_reader_thread(
    thread_name: &'static str,
    api: &'static AlsaSeqApi,
    seq: *mut c_void,
    alsa_client_id: c_int,
    my_port: c_int,
    src_to_disconnect: Option<(c_int, c_int)>,
    decoder: *mut c_void,
    wake_rfd: c_int,
    running: Arc<AtomicBool>,
    read_proc: usize,
    read_ref_con: usize,
    block_ptr: usize,
    protocol: i32,
    conn_ref_con: usize,
) -> Option<JoinHandle<()>> {
    let seq_addr = seq as usize;
    let dec_addr = decoder as usize;
    std::thread::Builder::new()
        .name(thread_name.to_string())
        .spawn(move || {
            init_thread_tsd_opt();
            let seq = seq_addr as *mut c_void;
            let decoder = dec_addr as *mut c_void;
            let alsa_nfds = unsafe { (api.poll_descriptors_count)(seq, POLLIN) }.max(1) as usize;
            let mut pfds = vec![PollFd::default(); alsa_nfds + 1];
            let mut raw_buf = vec![0u8; MIDI_SYSEX_BUF_SIZE];
            let mut sysex = SysexAccumulator::default();

            while running.load(Ordering::Acquire) {
                let got = unsafe {
                    (api.poll_descriptors)(seq, pfds.as_mut_ptr(), alsa_nfds as c_uint, POLLIN)
                };
                if got <= 0 {
                    std::thread::sleep(Duration::from_millis(10));
                    continue;
                }
                let mut total_nfds = got as usize;
                if wake_rfd >= 0 {
                    pfds[total_nfds] = PollFd {
                        fd: wake_rfd,
                        events: POLLIN,
                        revents: 0,
                    };
                    total_nfds += 1;
                }
                let rc = unsafe { poll(pfds.as_mut_ptr(), total_nfds, 1000) };
                if rc <= 0 {
                    continue;
                }
                if wake_rfd >= 0 && (pfds[got as usize].revents & POLLIN) != 0 {
                    drain_wake_pipe(wake_rfd);
                    if !running.load(Ordering::Acquire) {
                        break;
                    }
                }
                loop {
                    let mut ev_ptr: *mut SndSeqEvent = core::ptr::null_mut();
                    let n = unsafe { (api.event_input)(seq, &raw mut ev_ptr) };
                    if n < 0 || ev_ptr.is_null() {
                        break;
                    }
                    unsafe { (api.midi_event_reset_decode)(decoder) };
                    let decoded = unsafe {
                        (api.midi_event_decode)(
                            decoder,
                            raw_buf.as_mut_ptr(),
                            raw_buf.len() as c_long,
                            ev_ptr,
                        )
                    };
                    if decoded <= 0 {
                        continue;
                    }
                    let ts = current_midi_timestamp();
                    let messages = sysex.push_chunk(&raw_buf[..decoded as usize]);
                    for msg in messages {
                        deliver_to_receiver(
                            read_proc,
                            read_ref_con,
                            block_ptr,
                            protocol,
                            conn_ref_con,
                            ts,
                            &msg,
                        );
                    }
                }
            }
            unsafe {
                (api.midi_event_free)(decoder);
                if let Some((src_cid, src_pid)) = src_to_disconnect {
                    (api.disconnect_from)(seq, my_port, src_cid, src_pid);
                }
                let _ = (api.delete_simple_port)(seq, my_port);
                unregister_own_alsa_client(alsa_client_id);
                (api.close)(seq);
                if wake_rfd >= 0 {
                    close(wake_rfd);
                }
            }
        })
        .ok()
}

pub extern "C" fn midi_port_connect_source(
    port: u32,
    source: u32,
    conn_ref_con: *mut c_void,
) -> i32 {
    let Some(src_info) = host_midi_ports()
        .into_iter()
        .find(|p| p.can_source && p.source_handle == source)
    else {
        return 0;
    };
    let (read_proc, read_ref_con, block_ptr, protocol) = {
        let g = MIDI_INPUT_PORTS.lock().unwrap_or_else(|e| e.into_inner());
        let Some(ps) = g.get(&port) else {
            return 0;
        };
        if ps.connections.contains_key(&source) {
            return 0;
        }
        (ps.read_proc, ps.read_ref_con, ps.block_ptr, ps.protocol)
    };
    if block_ptr == 0 && read_proc == 0 {
        return 0;
    }

    if let Some(ref jack_name) = src_info.jack_port_name {
        if jack::connect_source(port, source, jack_name, deliver_from_jack) {
            if let Some(ps) = MIDI_INPUT_PORTS
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get_mut(&port)
            {
                ps.connections.insert(
                    source,
                    MidiConnState {
                        running: Arc::new(AtomicBool::new(true)),
                        wake_wfd: -1,
                        is_jack: true,
                        thread: None,
                    },
                );
            }
        }
        return 0;
    }

    let Some(api) = alsa_seq_api() else {
        return 0;
    };
    let mut seq: *mut c_void = core::ptr::null_mut();
    if unsafe {
        (api.open)(
            &raw mut seq,
            c"default".as_ptr(),
            SND_SEQ_OPEN_DUPLEX,
            SND_SEQ_NONBLOCK,
        )
    } < 0
        || seq.is_null()
    {
        return 0;
    }
    let own_cid = unsafe { (api.client_id)(seq) };
    register_own_alsa_client(own_cid);
    unsafe { (api.set_client_name)(seq, c"macrun".as_ptr()) };
    let my_port = unsafe {
        (api.create_simple_port)(
            seq,
            c"CoreMIDI In".as_ptr(),
            SND_SEQ_PORT_CAPS_DUPLEX | SND_SEQ_PORT_CAP_NO_EXPORT,
            SND_SEQ_PORT_TYPE_APP_MIDI,
        )
    };
    if my_port < 0 {
        unregister_own_alsa_client(own_cid);
        unsafe { (api.close)(seq) };
        return 0;
    }
    if unsafe {
        (api.connect_from)(
            seq,
            my_port,
            src_info.client_id as c_int,
            src_info.port_id as c_int,
        )
    } < 0
    {
        unregister_own_alsa_client(own_cid);
        unsafe { (api.close)(seq) };
        return 0;
    }
    let mut decoder: *mut c_void = core::ptr::null_mut();
    if unsafe { (api.midi_event_new)(MIDI_SYSEX_BUF_SIZE, &raw mut decoder) } < 0
        || decoder.is_null()
    {
        unsafe {
            (api.disconnect_from)(
                seq,
                my_port,
                src_info.client_id as c_int,
                src_info.port_id as c_int,
            );
            unregister_own_alsa_client(own_cid);
            (api.close)(seq);
        }
        return 0;
    }
    unsafe { (api.midi_event_no_status)(decoder, 1) };

    let (wake_rfd, wake_wfd) = create_wake_pipe().unwrap_or((-1, -1));
    let running = Arc::new(AtomicBool::new(true));
    let thread = spawn_alsa_reader_thread(
        "coremidi-alsa-in",
        api,
        seq,
        own_cid,
        my_port,
        Some((src_info.client_id as c_int, src_info.port_id as c_int)),
        decoder,
        wake_rfd,
        Arc::clone(&running),
        read_proc,
        read_ref_con,
        block_ptr,
        protocol,
        conn_ref_con as usize,
    );

    if let Some(handle) = thread {
        if let Some(ps) = MIDI_INPUT_PORTS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get_mut(&port)
        {
            ps.connections.insert(
                source,
                MidiConnState {
                    running,
                    wake_wfd,
                    is_jack: false,
                    thread: Some(handle),
                },
            );
        } else {
            running.store(false, Ordering::Release);
            signal_wake_pipe(wake_wfd);
            let _ = handle.join();
            if wake_wfd >= 0 {
                unsafe { close(wake_wfd) };
            }
        }
    } else {
        unsafe {
            (api.midi_event_free)(decoder);
            (api.disconnect_from)(
                seq,
                my_port,
                src_info.client_id as c_int,
                src_info.port_id as c_int,
            );
            unregister_own_alsa_client(own_cid);
            (api.close)(seq);
            if wake_rfd >= 0 {
                close(wake_rfd);
            }
            if wake_wfd >= 0 {
                close(wake_wfd);
            }
        }
    }
    0
}

fn teardown_conn(port: u32, source: u32, mut c: MidiConnState) {
    if c.is_jack {
        jack::disconnect_source(port, source);
    }
    c.running.store(false, Ordering::Release);
    signal_wake_pipe(c.wake_wfd);
    if let Some(h) = c.thread.take() {
        let _ = h.join();
    }
    if c.wake_wfd >= 0 {
        unsafe { close(c.wake_wfd) };
    }
}

pub extern "C" fn midi_port_disconnect_source(port: u32, source: u32) -> i32 {
    let conn = MIDI_INPUT_PORTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_mut(&port)
        .and_then(|ps| ps.connections.remove(&source));
    if let Some(c) = conn {
        teardown_conn(port, source, c);
    }
    0
}

pub extern "C" fn midi_port_dispose(port: u32) -> i32 {
    let removed = MIDI_INPUT_PORTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&port);
    if let Some(ps) = removed {
        for (source, c) in ps.connections {
            teardown_conn(port, source, c);
        }
        if ps.block_ptr != 0 {
            block_release_opt(ps.block_ptr);
        }
    }
    0
}

pub extern "C" fn midi_send(_port: u32, dest: u32, pktlist: *const u8) -> i32 {
    let bytes = decode_pktlist_bytes(pktlist);
    send_midi1_bytes_to_dest(dest, &bytes)
}

pub extern "C" fn midi_send_event_list(_port: u32, dest: u32, evtlist: *const u8) -> i32 {
    let bytes = decode_evtlist_bytes(evtlist);
    send_midi1_bytes_to_dest(dest, &bytes)
}

pub extern "C" fn midi_send_sysex(req: *mut MidiSysexSendRequest) -> i32 {
    if req.is_null() {
        return 0;
    }
    let (dest, data_ptr, len, cb) = unsafe {
        (
            (*req).destination,
            (*req).data,
            (*req).bytes_to_send as usize,
            (*req).completion_proc,
        )
    };
    if !data_ptr.is_null() && len > 0 {
        let slice = unsafe { core::slice::from_raw_parts(data_ptr, len.min(MIDI_SYSEX_BUF_SIZE)) };
        let _ = send_midi1_bytes_to_dest(dest, slice);
    }
    unsafe {
        (*req).bytes_to_send = 0;
        (*req).complete = 1;
    }
    if cb != 0 {
        let f: extern "C" fn(*mut MidiSysexSendRequest) = unsafe { core::mem::transmute(cb) };
        f(req);
    }
    0
}

fn create_virtual_source(name: *const c_void, out_src: *mut u32) -> i32 {
    let handle = NEXT_MIDI_HANDLE.fetch_add(1, Ordering::Relaxed);
    let label = read_cf_str(name)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("macrun Virtual Out {handle}"));

    let (mut seq, mut my_port, mut encoder, mut alsa_client_id) =
        (core::ptr::null_mut(), -1, core::ptr::null_mut(), -1);
    if let Some(api) = alsa_seq_api() {
        if unsafe {
            (api.open)(
                &raw mut seq,
                c"default".as_ptr(),
                SND_SEQ_OPEN_DUPLEX,
                SND_SEQ_NONBLOCK,
            )
        } >= 0
            && !seq.is_null()
        {
            alsa_client_id = unsafe { (api.client_id)(seq) };
            register_own_alsa_client(alsa_client_id);
            unsafe { (api.set_client_name)(seq, c"macrun".as_ptr()) };
            let cname = CString::new(label.as_str()).unwrap_or_else(|_| c"Virtual Out".to_owned());
            my_port = unsafe {
                (api.create_simple_port)(
                    seq,
                    cname.as_ptr(),
                    SND_SEQ_PORT_CAPS_VIRT_SRC,
                    SND_SEQ_PORT_TYPE_APP_MIDI,
                )
            };
            if my_port >= 0 {
                if unsafe { (api.midi_event_new)(MIDI_SYSEX_BUF_SIZE, &raw mut encoder) } < 0
                    || encoder.is_null()
                {
                    unsafe {
                        let _ = (api.delete_simple_port)(seq, my_port);
                        unregister_own_alsa_client(alsa_client_id);
                        (api.close)(seq);
                    }
                    seq = core::ptr::null_mut();
                    my_port = -1;
                    encoder = core::ptr::null_mut();
                    alsa_client_id = -1;
                } else {
                    unsafe { (api.midi_event_no_status)(encoder, 1) };
                }
            } else {
                unregister_own_alsa_client(alsa_client_id);
                unsafe { (api.close)(seq) };
                seq = core::ptr::null_mut();
                alsa_client_id = -1;
            }
        }
    }

    VIRTUAL_SOURCES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(
            handle,
            VirtualSourceState {
                name: label,
                unique_id: VIRTUAL_UID_BASE + handle as i32,
                alsa_client_id,
                seq,
                my_port,
                encoder,
            },
        );
    if !out_src.is_null() {
        unsafe { *out_src = handle };
    }
    0
}

fn create_virtual_destination(
    name: *const c_void,
    protocol: i32,
    read_proc: usize,
    read_ref_con: usize,
    block_ptr: usize,
    out_dest: *mut u32,
) -> i32 {
    let handle = NEXT_MIDI_HANDLE.fetch_add(1, Ordering::Relaxed);
    let label = read_cf_str(name)
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| format!("macrun Virtual In {handle}"));
    let running = Arc::new(AtomicBool::new(true));
    let mut wake_wfd: c_int = -1;
    let mut thread: Option<JoinHandle<()>> = None;
    let mut alsa_client_id: c_int = -1;

    if let Some(api) = alsa_seq_api() {
        let mut seq: *mut c_void = core::ptr::null_mut();
        if unsafe {
            (api.open)(
                &raw mut seq,
                c"default".as_ptr(),
                SND_SEQ_OPEN_DUPLEX,
                SND_SEQ_NONBLOCK,
            )
        } >= 0
            && !seq.is_null()
        {
            let own_cid = unsafe { (api.client_id)(seq) };
            register_own_alsa_client(own_cid);
            unsafe { (api.set_client_name)(seq, c"macrun".as_ptr()) };
            let cname = CString::new(label.as_str()).unwrap_or_else(|_| c"Virtual In".to_owned());
            let my_port = unsafe {
                (api.create_simple_port)(
                    seq,
                    cname.as_ptr(),
                    SND_SEQ_PORT_CAPS_VIRT_DST,
                    SND_SEQ_PORT_TYPE_APP_MIDI,
                )
            };
            let mut decoder: *mut c_void = core::ptr::null_mut();
            if my_port >= 0
                && unsafe { (api.midi_event_new)(MIDI_SYSEX_BUF_SIZE, &raw mut decoder) } >= 0
                && !decoder.is_null()
            {
                unsafe { (api.midi_event_no_status)(decoder, 1) };
                let (rfd, wfd) = create_wake_pipe().unwrap_or((-1, -1));
                let thr = spawn_alsa_reader_thread(
                    "coremidi-virt-in",
                    api,
                    seq,
                    own_cid,
                    my_port,
                    None,
                    decoder,
                    rfd,
                    Arc::clone(&running),
                    read_proc,
                    read_ref_con,
                    block_ptr,
                    protocol,
                    0,
                );
                if thr.is_some() {
                    wake_wfd = wfd;
                    thread = thr;
                    alsa_client_id = own_cid;
                } else {
                    unsafe {
                        (api.midi_event_free)(decoder);
                        let _ = (api.delete_simple_port)(seq, my_port);
                        unregister_own_alsa_client(own_cid);
                        (api.close)(seq);
                        if rfd >= 0 {
                            close(rfd);
                        }
                        if wfd >= 0 {
                            close(wfd);
                        }
                    }
                }
            } else {
                if my_port >= 0 {
                    unsafe {
                        let _ = (api.delete_simple_port)(seq, my_port);
                    }
                }
                unregister_own_alsa_client(own_cid);
                unsafe { (api.close)(seq) };
            }
        }
    }

    VIRTUAL_DESTINATIONS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(
            handle,
            VirtualDestState {
                name: label,
                unique_id: VIRTUAL_UID_BASE + handle as i32,
                alsa_client_id,
                running,
                wake_wfd,
                thread,
            },
        );
    if !out_dest.is_null() {
        unsafe { *out_dest = handle };
    }
    0
}

pub extern "C" fn midi_destination_create(
    _client: u32,
    name: *const c_void,
    read_proc: *const c_void,
    ref_con: *mut c_void,
    out_dest: *mut u32,
) -> i32 {
    create_virtual_destination(name, 0, read_proc as usize, ref_con as usize, 0, out_dest)
}

pub extern "C" fn midi_destination_create_with_protocol(
    _client: u32,
    name: *const c_void,
    protocol: i32,
    out_dest: *mut u32,
    read_block: *const c_void,
) -> i32 {
    let bp = block_copy_opt(read_block);
    create_virtual_destination(name, protocol, 0, 0, bp, out_dest)
}

pub extern "C" fn midi_source_create(
    _client: u32,
    name: *const c_void,
    out_src: *mut u32,
) -> i32 {
    create_virtual_source(name, out_src)
}

pub extern "C" fn midi_source_create_with_protocol(
    _client: u32,
    name: *const c_void,
    _protocol: i32,
    out_src: *mut u32,
) -> i32 {
    create_virtual_source(name, out_src)
}

fn send_virtual_source_bytes(src: u32, bytes: &[u8]) -> i32 {
    if bytes.is_empty() {
        return 0;
    }
    let Some(api) = alsa_seq_api() else {
        return 0;
    };
    let guard = VIRTUAL_SOURCES.lock().unwrap_or_else(|e| e.into_inner());
    let Some(vs) = guard.get(&src) else {
        return 0;
    };
    if !vs.seq.is_null() && !vs.encoder.is_null() && vs.my_port >= 0 {
        encode_and_send_on_alsa(
            api,
            vs.seq,
            vs.encoder,
            vs.my_port,
            [SND_SEQ_ADDRESS_SUBSCRIBERS, SND_SEQ_ADDRESS_UNKNOWN],
            bytes,
        );
    }
    0
}

pub extern "C" fn midi_received(src: u32, pktlist: *const u8) -> i32 {
    let bytes = decode_pktlist_bytes(pktlist);
    send_virtual_source_bytes(src, &bytes)
}

pub extern "C" fn midi_received_event_list(src: u32, evtlist: *const u8) -> i32 {
    let bytes = decode_evtlist_bytes(evtlist);
    send_virtual_source_bytes(src, &bytes)
}

pub extern "C" fn midi_endpoint_dispose(endpt: u32) -> i32 {
    if let Some(vs) = VIRTUAL_SOURCES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&endpt)
    {
        if let Some(api) = alsa_seq_api() {
            unsafe {
                if !vs.encoder.is_null() {
                    (api.midi_event_free)(vs.encoder);
                }
                if !vs.seq.is_null() {
                    if vs.my_port >= 0 {
                        let _ = (api.delete_simple_port)(vs.seq, vs.my_port);
                    }
                    unregister_own_alsa_client(vs.alsa_client_id);
                    (api.close)(vs.seq);
                }
            }
        }
    }
    if let Some(mut vd) = VIRTUAL_DESTINATIONS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&endpt)
    {
        vd.running.store(false, Ordering::Release);
        signal_wake_pipe(vd.wake_wfd);
        if let Some(h) = vd.thread.take() {
            let _ = h.join();
        }
        if vd.wake_wfd >= 0 {
            unsafe { close(vd.wake_wfd) };
        }
    }
    MIDI_INT_PROPS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .retain(|&(o, _), _| o != endpt);
    MIDI_STR_PROPS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .retain(|&(o, _), _| o != endpt);
    MIDI_DATA_PROPS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .retain(|&(o, _), _| o != endpt);
    0
}

pub extern "C" fn midi_packet_list_init(pktlist: *mut u8) -> *mut u8 {
    if pktlist.is_null() {
        return core::ptr::null_mut();
    }
    unsafe {
        core::ptr::write_unaligned(pktlist as *mut u32, 0);
        pktlist.add(4)
    }
}

pub extern "C" fn midi_packet_list_add(
    pktlist: *mut u8,
    list_size: usize,
    cur_packet: *mut u8,
    time: u64,
    n_data: usize,
    data: *const u8,
) -> *mut u8 {
    if pktlist.is_null() || cur_packet.is_null() || n_data > u16::MAX as usize {
        return core::ptr::null_mut();
    }
    let min_ptr = unsafe { pktlist.add(4) } as usize;
    let cur_addr = cur_packet as usize;
    if cur_addr < min_ptr {
        return core::ptr::null_mut();
    }
    let offset = cur_addr - (pktlist as usize);
    let Some(next_end) = offset.checked_add(10).and_then(|v| v.checked_add(n_data)) else {
        return core::ptr::null_mut();
    };
    if next_end > list_size {
        return core::ptr::null_mut();
    }
    unsafe {
        core::ptr::write_unaligned(cur_packet as *mut u64, time);
        core::ptr::write_unaligned(cur_packet.add(8) as *mut u16, n_data as u16);
        if n_data > 0 && !data.is_null() {
            core::ptr::copy_nonoverlapping(data, cur_packet.add(10), n_data);
        }
        let count = core::ptr::read_unaligned(pktlist as *const u32);
        core::ptr::write_unaligned(pktlist as *mut u32, count.wrapping_add(1));
        cur_packet.add(10 + n_data)
    }
}

/// CoreMIDI 2.0 `MIDIEventListInit`: `{ int32_t protocol; UInt32 numPackets; MIDIEventPacket packet[1]; }`.
pub extern "C" fn midi_event_list_init(evtlist: *mut u8, protocol: i32) -> *mut u8 {
    if evtlist.is_null() {
        return core::ptr::null_mut();
    }
    unsafe {
        core::ptr::write_unaligned(evtlist as *mut i32, protocol);
        core::ptr::write_unaligned(evtlist.add(4) as *mut u32, 0);
        evtlist.add(8)
    }
}

/// CoreMIDI 2.0 `MIDIEventListAdd`: writes `{ MIDITimeStamp timeStamp; UInt32 wordCount; UInt32 words[]; }`.
pub extern "C" fn midi_event_list_add(
    evtlist: *mut u8,
    list_size: usize,
    cur_packet: *mut u8,
    time: u64,
    word_count: usize,
    words: *const u32,
) -> *mut u8 {
    if evtlist.is_null() || cur_packet.is_null() || word_count > u32::MAX as usize {
        return core::ptr::null_mut();
    }
    let min_ptr = unsafe { evtlist.add(8) } as usize;
    let cur_addr = cur_packet as usize;
    if cur_addr < min_ptr {
        return core::ptr::null_mut();
    }
    let offset = cur_addr - (evtlist as usize);
    let Some(bytes_len) = word_count.checked_mul(4) else {
        return core::ptr::null_mut();
    };
    let Some(next_end) = offset.checked_add(12).and_then(|v| v.checked_add(bytes_len)) else {
        return core::ptr::null_mut();
    };
    if next_end > list_size {
        return core::ptr::null_mut();
    }
    unsafe {
        core::ptr::write_unaligned(cur_packet as *mut u64, time);
        core::ptr::write_unaligned(cur_packet.add(8) as *mut u32, word_count as u32);
        if bytes_len > 0 && !words.is_null() {
            core::ptr::copy_nonoverlapping(words as *const u8, cur_packet.add(12), bytes_len);
        }
        let count = core::ptr::read_unaligned(evtlist.add(4) as *const u32);
        core::ptr::write_unaligned(evtlist.add(4) as *mut u32, count.wrapping_add(1));
        cur_packet.add(12 + bytes_len)
    }
}

pub fn register_symbols(s: &mut HashMap<&'static str, usize>) {
    macro_rules! reg {
        ($name:expr, $ptr:expr) => {
            s.insert($name, $ptr as *const () as usize);
        };
    }

    reg!("_MIDIClientCreate", midi_client_create);
    reg!("_MIDIClientDispose", midi_client_dispose);
    reg!("_MIDIInputPortCreate", midi_input_port_create);
    reg!("_MIDIInputPortCreateWithProtocol", midi_input_port_create_with_protocol);
    reg!("_MIDIOutputPortCreate", midi_output_port_create);
    reg!("_MIDIDestinationCreate", midi_destination_create);
    reg!("_MIDIDestinationCreateWithProtocol", midi_destination_create_with_protocol);
    reg!("_MIDIEndpointDispose", midi_endpoint_dispose);
    reg!("_MIDIGetNumberOfSources", midi_get_number_of_sources);
    reg!("_MIDIGetNumberOfDestinations", midi_get_number_of_destinations);
    reg!("_MIDIGetNumberOfDevices", midi_get_number_of_devices);
    reg!("_MIDIGetNumberOfExternalDevices", midi_return_zero);
    reg!("_MIDIDeviceGetNumberOfEntities", midi_device_get_number_of_entities);
    reg!("_MIDIDeviceGetEntity", midi_device_get_entity);
    reg!("_MIDIEntityGetNumberOfSources", midi_entity_get_number_of_sources);
    reg!("_MIDIEntityGetNumberOfDestinations", midi_entity_get_number_of_destinations);
    reg!("_MIDIEntityGetSource", midi_entity_get_source);
    reg!("_MIDIEntityGetDestination", midi_entity_get_destination);
    reg!("_MIDIGetDevice", midi_get_device);
    reg!("_MIDIGetExternalDevice", midi_get_endpoint);
    reg!("_MIDIGetSource", midi_get_source);
    reg!("_MIDIGetDestination", midi_get_destination);
    reg!("_MIDIEndpointGetEntity", midi_endpoint_get_entity);
    reg!("_MIDIEntityGetDevice", midi_entity_get_device);
    reg!("_MIDIObjectFindByUniqueID", midi_object_find_by_unique_id);
    reg!("_MIDIObjectGetProperties", midi_object_get_properties);
    reg!("_MIDIObjectGetStringProperty", midi_object_get_string_property);
    reg!("_MIDIObjectGetDataProperty", midi_object_get_cf_property);
    reg!("_MIDIObjectSetIntegerProperty", midi_object_set_integer_property);
    reg!("_MIDIObjectSetStringProperty", midi_object_set_string_property);
    reg!("_MIDIObjectSetDataProperty", midi_object_set_data_property);
    reg!("_MIDIObjectRemoveProperty", midi_object_remove_property);
    reg!("_MIDIPortConnectSource", midi_port_connect_source);
    reg!("_MIDIPortDisconnectSource", midi_port_disconnect_source);
    reg!("_MIDIPortDispose", midi_port_dispose);
    reg!("_MIDISourceCreate", midi_source_create);
    reg!("_MIDISourceCreateWithProtocol", midi_source_create_with_protocol);
    reg!("_MIDISend", midi_send);
    reg!("_MIDISendEventList", midi_send_event_list);
    reg!("_MIDISendSysex", midi_send_sysex);
    reg!("_MIDIFlushOutput", midi_return_zero);
    reg!("_MIDIReceived", midi_received);
    reg!("_MIDIReceivedEventList", midi_received_event_list);
    reg!("_MIDIPacketListInit", midi_packet_list_init);
    reg!("_MIDIPacketListAdd", midi_packet_list_add);
    reg!("_MIDIEventListInit", midi_event_list_init);
    reg!("_MIDIEventListAdd", midi_event_list_add);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU64;

    #[test]
    fn midi_packet_list_roundtrip_and_bounds_check() {
        let mut buf = [0u8; 64];
        let pkt0 = midi_packet_list_init(buf.as_mut_ptr());
        assert_eq!(pkt0 as usize, buf.as_ptr() as usize + 4);
        assert_eq!(u32::from_le_bytes(buf[0..4].try_into().unwrap()), 0);

        let msg = [0x90u8, 0x3c, 0x7f];
        let pkt1 = midi_packet_list_add(
            buf.as_mut_ptr(),
            buf.len(),
            pkt0,
            12345,
            msg.len(),
            msg.as_ptr(),
        );
        assert!(!pkt1.is_null());
        assert_eq!(pkt1 as usize, pkt0 as usize + 10 + msg.len());
        assert_eq!(u32::from_le_bytes(buf[0..4].try_into().unwrap()), 1);
        assert_eq!(u64::from_le_bytes(buf[4..12].try_into().unwrap()), 12345);
        assert_eq!(u16::from_le_bytes(buf[12..14].try_into().unwrap()), 3);
        assert_eq!(&buf[14..17], &msg);

        // Reject out-of-bounds packet write without modifying count
        let oob = midi_packet_list_add(buf.as_mut_ptr(), buf.len(), pkt1, 0, 100, msg.as_ptr());
        assert!(oob.is_null());
        assert_eq!(u32::from_le_bytes(buf[0..4].try_into().unwrap()), 1);
    }

    #[test]
    fn midi_event_list_roundtrip_and_bounds_check() {
        let mut buf = [0u8; 64];
        let pkt0 = midi_event_list_init(buf.as_mut_ptr(), 1 /* kMIDIProtocol_1_0 */);
        assert_eq!(pkt0 as usize, buf.as_ptr() as usize + 8);
        assert_eq!(i32::from_le_bytes(buf[0..4].try_into().unwrap()), 1);
        assert_eq!(u32::from_le_bytes(buf[4..8].try_into().unwrap()), 0);

        let words = [0x2090_3C7Fu32];
        let pkt1 = midi_event_list_add(
            buf.as_mut_ptr(),
            buf.len(),
            pkt0,
            99999,
            words.len(),
            words.as_ptr(),
        );
        assert!(!pkt1.is_null());
        assert_eq!(pkt1 as usize, pkt0 as usize + 12 + 4);
        assert_eq!(u32::from_le_bytes(buf[4..8].try_into().unwrap()), 1);
        assert_eq!(u64::from_le_bytes(buf[8..16].try_into().unwrap()), 99999);
        assert_eq!(u32::from_le_bytes(buf[16..20].try_into().unwrap()), 1);
        assert_eq!(u32::from_le_bytes(buf[20..24].try_into().unwrap()), 0x2090_3C7F);

        // Reject out-of-bounds event write without modifying count
        let oob = midi_event_list_add(buf.as_mut_ptr(), buf.len(), pkt1, 0, 20, words.as_ptr());
        assert!(oob.is_null());
        assert_eq!(u32::from_le_bytes(buf[4..8].try_into().unwrap()), 1);
    }

    #[test]
    fn parse_alsa_seq_clients_filters_system_and_exposes_real_ports() {
        const SAMPLE: &str = r#"
Client info
  cur  clients : 5
Client   0 : "System" [Kernel Legacy]
  Port   0 : "Timer" (Rwe-) [In/Out]
  Port   1 : "Announce" (R-e-) [In]
Client  14 : "Midi Through" [Kernel Legacy]
  Port   0 : "Midi Through Port-0" (RWe-) [In/Out]
Client  16 : "SSL 2+" [Kernel Legacy]
  Port   0 : "SSL 2+ MIDI 1" (RWeX) [In/Out]
Client 142 : "PipeWire-System" [User Legacy]
  Port   0 : "input" (rwe-) [In/Out]
Client 143 : "PipeWire-RT-Event" [User Legacy]
  Port   0 : "input" (rwe-) [In/Out]
"#;
        let ports = parse_alsa_seq_clients(SAMPLE);
        assert_eq!(ports.len(), 1);
        assert_eq!(ports[0].client_name, "SSL 2+");
        assert_eq!(ports[0].port_name, "SSL 2+ MIDI 1");
        assert!(ports[0].can_source && ports[0].can_dest);

        // Unique ID lookup + string/int property lookup
        assert_eq!(
            lookup_uid_in_ports(&ports, ports[0].source_uid),
            Some((ports[0].source_handle, K_MIDI_OBJ_TYPE_SOURCE))
        );
        assert_eq!(
            lookup_uid_in_ports(&ports, ports[0].dest_uid),
            Some((ports[0].dest_handle, K_MIDI_OBJ_TYPE_DESTINATION))
        );
        assert_eq!(
            lookup_string_prop_in_ports(&ports, ports[0].source_handle, "name").as_deref(),
            Some("SSL 2+ MIDI 1")
        );
        assert_eq!(
            lookup_string_prop_in_ports(&ports, ports[0].device_handle, "name").as_deref(),
            Some("SSL 2+")
        );
        assert_eq!(
            lookup_string_prop_in_ports(&ports, ports[0].source_handle, "manufacturer").as_deref(),
            Some("SSL 2+")
        );
        assert_eq!(
            lookup_int_prop_in_ports(&ports, ports[0].source_handle, "uniqueID"),
            Some(ports[0].source_uid)
        );
        assert_eq!(
            lookup_int_prop_in_ports(&ports, ports[0].source_handle, "offline"),
            Some(0)
        );

        let with_through = parse_alsa_seq_clients_with_through(SAMPLE, true);
        assert_eq!(with_through.len(), 2);
        assert_eq!(with_through[0].client_name, "Midi Through");
        assert_eq!(with_through[0].port_name, "Midi Through Port-0");
        assert!(with_through[0].can_source && with_through[0].can_dest);
        assert_eq!(with_through[1].client_name, "SSL 2+");
        assert_eq!(with_through[1].port_name, "SSL 2+ MIDI 1");
        assert_ne!(with_through[0].device_handle, with_through[1].device_handle);
        assert_ne!(with_through[0].source_handle, with_through[1].source_handle);
        assert_ne!(with_through[0].dest_handle, with_through[1].dest_handle);
    }

    #[test]
    fn midi_through_name_detection() {
        assert!(is_midi_through_name("Midi Through"));
        assert!(is_midi_through_name("Midi Through Port-0"));
        assert!(is_midi_through_name("Midi-Bridge:Midi Through Port-0 (capture_0)"));
        assert!(!is_midi_through_name("SSL 2+"));
        assert!(!is_midi_through_name("SSL 2+ MIDI 1"));
    }

    #[test]
    fn coremidi2_protocol_out_params_are_4th_arg() {
        let mut port = 0u32;
        assert_eq!(
            midi_input_port_create_with_protocol(
                1,
                core::ptr::null(),
                1,
                &raw mut port,
                core::ptr::null(),
            ),
            0
        );
        assert!(port >= 100);

        let mut dest = 0u32;
        assert_eq!(
            midi_destination_create_with_protocol(
                1,
                core::ptr::null(),
                1,
                &raw mut dest,
                core::ptr::null(),
            ),
            0
        );
        assert!(dest > port);

        let mut src = 0u32;
        assert_eq!(
            midi_source_create_with_protocol(1, core::ptr::null(), 1, &raw mut src),
            0
        );
        assert!(src > dest);
        midi_endpoint_dispose(src);
        midi_endpoint_dispose(dest);
        midi_port_dispose(port);
    }

    #[test]
    fn snd_seq_event_layout_and_ump_midi1_roundtrip() {
        assert_eq!(core::mem::size_of::<SndSeqEvent>(), 28);
        let msg = [
            0x90, 60, 127, // Note On
            0x80, 60, 64,  // Note Off
            0xB0, 7, 100,  // CC
            0xC0, 5,       // Program Change
            0xE0, 0, 64,   // Pitch Bend
            0xF8,          // Clock
        ];
        let words = midi1_bytes_to_ump_words(&msg);
        assert_eq!(words.len(), 6);
        assert_eq!(words[0], 0x2090_3C7F);
        assert_eq!(words[5], 0x10F8_0000);
        let back = ump_words_to_midi1_bytes(&words);
        assert_eq!(back, msg);

        // MIDI 2.0 Note On downconvert
        let m2 = [0x4090_3C00, 0xFE00_0000];
        assert_eq!(ump_words_to_midi1_bytes(&m2), vec![0x90, 60, 127]);
    }

    #[test]
    fn ump_sysex7_roundtrip_single_and_multi_packet() {
        let empty = [0xF0, 0xF7];
        let w_empty = midi1_bytes_to_ump_words(&empty);
        assert_eq!(w_empty.len(), 2);
        assert_eq!((w_empty[0] >> 20) & 0xF, 0x0); // Complete
        assert_eq!((w_empty[0] >> 16) & 0xF, 0);
        assert_eq!(ump_words_to_midi1_bytes(&w_empty), empty);

        let short = [0xF0, 0x7E, 0x7F, 0x06, 0x01, 0xF7];
        let w_short = midi1_bytes_to_ump_words(&short);
        assert_eq!(w_short.len(), 2);
        assert_eq!((w_short[0] >> 20) & 0xF, 0x0); // Complete
        assert_eq!((w_short[0] >> 16) & 0xF, 4);
        assert_eq!(ump_words_to_midi1_bytes(&w_short), short);

        // 19-byte SysEx (17 interior bytes -> 3 packets: Start, Continue, End)
        let mut long = vec![0xF0];
        long.extend(1u8..=17u8);
        long.push(0xF7);
        let w_long = midi1_bytes_to_ump_words(&long);
        assert_eq!(w_long.len(), 6);
        assert_eq!((w_long[0] >> 20) & 0xF, 0x1); // Start
        assert_eq!((w_long[2] >> 20) & 0xF, 0x2); // Continue
        assert_eq!((w_long[4] >> 20) & 0xF, 0x3); // End
        assert_eq!(ump_words_to_midi1_bytes(&w_long), long);
    }

    #[test]
    fn sysex_accumulator_reassembles_chunks_and_passes_interleaved_realtime() {
        let mut acc = SysexAccumulator::default();
        assert!(acc.push_chunk(&[0xF0, 0x01, 0x02]).is_empty());
        let mid = acc.push_chunk(&[0x03, 0xF8, 0x04]);
        assert_eq!(mid, vec![vec![0xF8]]);
        let done = acc.push_chunk(&[0x05, 0xF7]);
        assert_eq!(done, vec![vec![0xF0, 0x01, 0x02, 0x03, 0x04, 0x05, 0xF7]]);
    }

    #[test]
    fn midi_send_sysex_updates_request_and_invokes_completion() {
        static CALLED: AtomicBool = AtomicBool::new(false);
        CALLED.store(false, Ordering::SeqCst);
        extern "C" fn on_done(req: *mut MidiSysexSendRequest) {
            unsafe {
                assert_eq!((*req).bytes_to_send, 0);
                assert_eq!((*req).complete, 1);
            }
            CALLED.store(true, Ordering::SeqCst);
        }
        let payload = [0xF0u8, 0x7E, 0x00, 0x06, 0x01, 0xF7];
        let mut req = MidiSysexSendRequest {
            destination: 0,
            data: payload.as_ptr(),
            bytes_to_send: payload.len() as u32,
            complete: 0,
            reserved: [0; 3],
            completion_proc: on_done as *const () as usize,
            completion_ref_con: core::ptr::null_mut(),
        };
        assert_eq!(midi_send_sysex(&raw mut req), 0);
        assert_eq!(req.bytes_to_send, 0);
        assert_eq!(req.complete, 1);
        assert!(CALLED.load(Ordering::SeqCst));
    }

    #[test]
    fn midi_timestamp_is_monotonic_nonzero() {
        let t1 = current_midi_timestamp();
        assert!(t1 > 0);
        std::thread::sleep(Duration::from_millis(2));
        let t2 = current_midi_timestamp();
        assert!(t2 >= t1);
    }

    #[test]
    fn midi_port_registry_preserves_stable_handles_across_refresh() {
        let mk = |cid: u32, cname: &str, pid: u32, pname: &str| RawMidiPort {
            backend_tag: 0,
            client_id: cid,
            client_name: cname.to_string(),
            port_id: pid,
            port_name: pname.to_string(),
            can_source: true,
            can_dest: true,
            jack_port_name: None,
        };
        let mut reg = MidiPortRegistry::default();
        reg.update_with_raw(vec![mk(16, "USB Synth", 0, "MIDI 1")]);
        let orig_src = reg.ports[0].source_handle;
        let orig_uid = reg.ports[0].source_uid;

        // Unplug
        reg.update_with_raw(vec![]);
        assert!(reg.ports.is_empty());

        // Re-plug at a different ALSA client ID -> handles and UIDs stay identical!
        reg.update_with_raw(vec![mk(24, "USB Synth", 0, "MIDI 1")]);
        assert_eq!(reg.ports[0].source_handle, orig_src);
        assert_eq!(reg.ports[0].source_uid, orig_uid);
        assert_eq!(reg.ports[0].client_id, 24);
    }

    #[test]
    fn virtual_source_and_destination_lifecycle_and_name_property() {
        let mut src = 0u32;
        let mut dst = 0u32;
        assert_eq!(midi_source_create(1, core::ptr::null(), &raw mut src), 0);
        assert_eq!(
            midi_destination_create(1, core::ptr::null(), core::ptr::null(), core::ptr::null_mut(), &raw mut dst),
            0
        );
        assert!(VIRTUAL_SOURCES.lock().unwrap().contains_key(&src));
        assert!(VIRTUAL_DESTINATIONS.lock().unwrap().contains_key(&dst));

        let mut buf = [0u8; 64];
        let p0 = midi_packet_list_init(buf.as_mut_ptr());
        let msg = [0x90u8, 60, 100];
        assert!(!midi_packet_list_add(buf.as_mut_ptr(), buf.len(), p0, 0, msg.len(), msg.as_ptr()).is_null());
        assert_eq!(midi_received(src, buf.as_ptr()), 0);

        assert_eq!(midi_endpoint_dispose(src), 0);
        assert_eq!(midi_endpoint_dispose(dst), 0);
        assert!(!VIRTUAL_SOURCES.lock().unwrap().contains_key(&src));
        assert!(!VIRTUAL_DESTINATIONS.lock().unwrap().contains_key(&dst));
    }

    #[test]
    fn midi_backend_preference_parsing() {
        assert_eq!(jack::parse_midi_backend(Some("jack")), jack::MidiBackend::Jack);
        assert_eq!(jack::parse_midi_backend(Some("JACK")), jack::MidiBackend::Jack);
        assert_eq!(jack::parse_midi_backend(Some("alsa")), jack::MidiBackend::Alsa);
        assert_eq!(jack::parse_midi_backend(Some("auto")), jack::MidiBackend::Alsa);
        assert_eq!(jack::parse_midi_backend(None), jack::MidiBackend::Alsa);
    }

    #[test]
    fn alsa_sequencer_midi_through_loopback_roundtrip() {
        struct IncludeThroughGuard;
        impl IncludeThroughGuard {
            fn new() -> Self {
                TEST_INCLUDE_MIDI_THROUGH.store(true, Ordering::Release);
                MIDI_PORTS_DIRTY.store(true, Ordering::Release);
                Self
            }
        }
        impl Drop for IncludeThroughGuard {
            fn drop(&mut self) {
                TEST_INCLUDE_MIDI_THROUGH.store(false, Ordering::Release);
                MIDI_PORTS_DIRTY.store(true, Ordering::Release);
            }
        }
        let _guard = IncludeThroughGuard::new();

        let Some(mt) = host_midi_ports()
            .into_iter()
            .find(|p| p.port_name.contains("Midi Through"))
        else {
            return;
        };

        static RECEIVED_WORD: AtomicU32 = AtomicU32::new(0);
        static RECEIVED_TS: AtomicU64 = AtomicU64::new(0);
        RECEIVED_WORD.store(0, Ordering::SeqCst);
        RECEIVED_TS.store(0, Ordering::SeqCst);

        #[repr(C)]
        struct FakeBlock {
            isa: usize,
            flags: i32,
            reserved: i32,
            invoke: extern "C" fn(*const c_void, *const c_void, *mut c_void),
            descriptor: usize,
        }
        extern "C" fn on_midi_event(
            _blk: *const c_void,
            evtlist: *const c_void,
            _ref_con: *mut c_void,
        ) {
            unsafe {
                let p = evtlist as *const u8;
                let num = core::ptr::read_unaligned(p.add(4) as *const u32);
                if num > 0 {
                    let ts = core::ptr::read_unaligned(p.add(8) as *const u64);
                    let word = core::ptr::read_unaligned(p.add(20) as *const u32);
                    RECEIVED_TS.store(ts, Ordering::SeqCst);
                    RECEIVED_WORD.store(word, Ordering::SeqCst);
                }
            }
        }
        let blk = FakeBlock {
            isa: 0,
            flags: 0,
            reserved: 0,
            invoke: on_midi_event,
            descriptor: 0,
        };

        let mut in_port = 0u32;
        assert_eq!(
            midi_input_port_create_with_protocol(
                1,
                core::ptr::null(),
                1,
                &raw mut in_port,
                (&raw const blk) as *const c_void,
            ),
            0
        );
        assert_eq!(
            midi_port_connect_source(in_port, mt.source_handle, core::ptr::null_mut()),
            0
        );

        let mut evtbuf = [0u8; 64];
        let p0 = midi_event_list_init(evtbuf.as_mut_ptr(), 1);
        let note_on = [0x2090_3C7Fu32];
        assert!(
            !midi_event_list_add(evtbuf.as_mut_ptr(), evtbuf.len(), p0, 0, 1, note_on.as_ptr())
                .is_null()
        );
        assert_eq!(midi_send_event_list(0, mt.dest_handle, evtbuf.as_ptr()), 0);

        let deadline = Instant::now() + Duration::from_millis(500);
        while RECEIVED_WORD.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        let got = RECEIVED_WORD.load(Ordering::SeqCst);
        let got_ts = RECEIVED_TS.load(Ordering::SeqCst);
        midi_port_disconnect_source(in_port, mt.source_handle);
        midi_port_dispose(in_port);
        assert_eq!(got, 0x2090_3C7F, "expected Midi Through loopback Note-On UMP word");
        assert!(got_ts > 0, "expected real monotonic MIDITimeStamp > 0");
    }

    fn ensure_test_bridge() {
        static STRINGS: LazyLock<Mutex<HashMap<usize, String>>> =
            LazyLock::new(|| Mutex::new(HashMap::new()));
        static DATA: LazyLock<Mutex<HashMap<usize, Vec<u8>>>> =
            LazyLock::new(|| Mutex::new(HashMap::new()));
        static DICTS: LazyLock<Mutex<HashMap<usize, Vec<(String, i32, String)>>>> =
            LazyLock::new(|| Mutex::new(HashMap::new()));
        static NEXT_ID: AtomicU32 = AtomicU32::new(0x7000_0001);

        fn t_create_str(s: &str) -> *mut c_void {
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed) as usize;
            STRINGS.lock().unwrap().insert(id, s.to_string());
            id as *mut c_void
        }
        fn t_read_str(p: *const c_void) -> Option<String> {
            STRINGS.lock().unwrap().get(&(p as usize)).cloned()
        }
        fn t_create_dict(entries: &[(&str, MidiPropVal)]) -> *mut c_void {
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed) as usize;
            let list = entries
                .iter()
                .map(|(k, v)| match v {
                    MidiPropVal::Str(s) => (k.to_string(), 0, s.clone()),
                    MidiPropVal::Int(n) => (k.to_string(), *n, String::new()),
                })
                .collect();
            DICTS.lock().unwrap().insert(id, list);
            id as *mut c_void
        }
        fn t_create_data(bytes: &[u8]) -> *mut c_void {
            let id = NEXT_ID.fetch_add(1, Ordering::Relaxed) as usize;
            DATA.lock().unwrap().insert(id, bytes.to_vec());
            id as *mut c_void
        }
        fn t_read_data(p: *const c_void) -> Option<Vec<u8>> {
            DATA.lock().unwrap().get(&(p as usize)).cloned()
        }
        fn t_noop_wake() {}
        fn t_copy(p: *mut c_void) -> *mut c_void { p }
        fn t_release(_p: *mut c_void) {}
        fn t_tsd() {}

        set_coremidi_bridge(CoreMidiBridge {
            create_cf_str: t_create_str,
            read_cf_str: t_read_str,
            create_cf_dict: t_create_dict,
            create_cf_data: t_create_data,
            read_cf_data: t_read_data,
            wake_main_runloop: t_noop_wake,
            block_copy: t_copy,
            block_release: t_release,
            init_thread_tsd: t_tsd,
        });
    }

    #[test]
    fn virtual_endpoint_properties_custom_props_and_dispose_cleanup() {
        ensure_test_bridge();
        let name_cf = create_cf_str("Test Virtual Port");
        let mut src = 0u32;
        let mut dst = 0u32;
        assert_eq!(midi_source_create(1, name_cf, &raw mut src), 0);
        assert_eq!(
            midi_destination_create(1, name_cf, core::ptr::null(), core::ptr::null_mut(), &raw mut dst),
            0
        );

        let k_uid = create_cf_str("uniqueID");
        let k_name = create_cf_str("name");
        let k_offline = create_cf_str("offline");
        let k_private = create_cf_str("private");
        let k_owner = create_cf_str("SMEndpointPropertyOwnerPID");
        let k_custom_str = create_cf_str("customLabel");
        let v_custom_str = create_cf_str("QLab Output");

        let src_uid = lookup_midi_int_property(src, k_uid).expect("virtual source uniqueID");
        assert_eq!(lookup_midi_int_property(src, k_offline), Some(0));
        assert_eq!(lookup_midi_int_property(src, k_private), Some(0));

        let mut found_obj = 0u32;
        let mut found_type = -1i32;
        assert_eq!(
            midi_object_find_by_unique_id(src_uid, &raw mut found_obj, &raw mut found_type),
            0
        );
        assert_eq!(found_obj, src);
        assert_eq!(found_type, K_MIDI_OBJ_TYPE_SOURCE);

        let mut out_name: *mut c_void = core::ptr::null_mut();
        assert_eq!(midi_object_get_string_property(src, k_name, &raw mut out_name), 0);
        assert_eq!(read_cf_str(out_name).as_deref(), Some("Test Virtual Port"));

        // SnoizeMIDI custom integer property round-trip
        assert_eq!(midi_object_set_integer_property(src, k_owner, 4242), 0);
        assert_eq!(lookup_midi_int_property(src, k_owner), Some(4242));

        // Custom string property round-trip
        assert_eq!(midi_object_set_string_property(dst, k_custom_str, v_custom_str), 0);
        let mut out_custom: *mut c_void = core::ptr::null_mut();
        assert_eq!(midi_object_get_string_property(dst, k_custom_str, &raw mut out_custom), 0);
        assert_eq!(read_cf_str(out_custom).as_deref(), Some("QLab Output"));

        // MIDIObjectGetProperties returns non-null dictionary for live virtual endpoint
        let mut props_dict: *mut c_void = core::ptr::null_mut();
        assert_eq!(midi_object_get_properties(src, &raw mut props_dict, 0), 0);
        assert!(!props_dict.is_null());

        // Remove property clears it
        assert_eq!(midi_object_remove_property(dst, k_custom_str), 0);
        assert_eq!(
            midi_object_get_string_property(dst, k_custom_str, &raw mut out_custom),
            K_MIDI_UNKNOWN_PROPERTY
        );

        // Dispose removes virtual endpoint and its custom properties
        assert_eq!(midi_endpoint_dispose(src), 0);
        assert_eq!(midi_endpoint_dispose(dst), 0);
        assert_eq!(lookup_midi_int_property(src, k_owner), None);
        assert_eq!(midi_object_get_properties(src, &raw mut props_dict, 0), K_MIDI_OBJECT_NOT_FOUND);
    }

    #[test]
    fn drain_pending_notifications_delivers_setup_changed_once() {
        static NOTIFY_COUNT: AtomicU32 = AtomicU32::new(0);
        static LAST_MSG_ID: AtomicU32 = AtomicU32::new(0);
        extern "C" fn on_notify(msg: *const MidiNotification, _ref_con: *mut c_void) {
            if !msg.is_null() {
                let id = unsafe { (*msg).message_id } as u32;
                LAST_MSG_ID.store(id, Ordering::SeqCst);
                NOTIFY_COUNT.fetch_add(1, Ordering::SeqCst);
            }
        }
        NOTIFY_COUNT.store(0, Ordering::SeqCst);
        LAST_MSG_ID.store(0, Ordering::SeqCst);

        let mut client = 0u32;
        assert_eq!(
            midi_client_create(
                core::ptr::null(),
                on_notify as *const () as *const c_void,
                core::ptr::null_mut(),
                &raw mut client,
            ),
            0
        );
        PENDING_SETUP_CHANGED.store(true, Ordering::Release);
        assert_eq!(drain_pending_notifications(), 1);
        assert_eq!(drain_pending_notifications(), 0);
        assert_eq!(NOTIFY_COUNT.load(Ordering::SeqCst), 1);
        assert_eq!(LAST_MSG_ID.load(Ordering::SeqCst), K_MIDI_MSG_SETUP_CHANGED as u32);
        assert_eq!(midi_client_dispose(client), 0);
    }
}
