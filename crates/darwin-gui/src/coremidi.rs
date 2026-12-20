//! CoreMIDI client, port, endpoint, ALSA sequencer I/O, `MIDIPacketList`, and `MIDIEventList` ABI shims.

use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_int, c_long, c_short, c_uint, c_void};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};
use std::thread::JoinHandle;

const K_MIDI_OBJECT_NOT_FOUND: i32 = -10830;
const K_MIDI_UNKNOWN_PROPERTY: i32 = -10835;

const K_MIDI_OBJ_TYPE_DEVICE: i32 = 0;
const K_MIDI_OBJ_TYPE_ENTITY: i32 = 1;
const K_MIDI_OBJ_TYPE_SOURCE: i32 = 2;
const K_MIDI_OBJ_TYPE_DESTINATION: i32 = 3;

const DEVICE_HANDLE_BASE: u32 = 0x4D44_0001;
const ENTITY_HANDLE_BASE: u32 = 0x4D45_0001;
const SOURCE_HANDLE_BASE: u32 = 0x4D53_0001;
const DEST_HANDLE_BASE: u32 = 0x4D4F_0001;

const DEVICE_UID_BASE: i32 = 0x10000;
const ENTITY_UID_BASE: i32 = 0x20000;
const SOURCE_UID_BASE: i32 = 0x30000;
const DEST_UID_BASE: i32 = 0x40000;

static NEXT_MIDI_HANDLE: AtomicU32 = AtomicU32::new(100);

#[derive(Clone, Copy)]
pub struct CoreMidiBridge {
    pub create_cf_str: fn(&str) -> *mut c_void,
    pub read_cf_str: fn(*const c_void) -> Option<String>,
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
// Dynamic Linux ALSA Sequencer (`libasound.so.2`) Bridge
// ============================================================================

const RTLD_LAZY: c_int = 1;
const RTLD_LOCAL: c_int = 0;

const SND_SEQ_OPEN_DUPLEX: c_int = 3;
const SND_SEQ_NONBLOCK: c_int = 1;
const SND_SEQ_QUEUE_DIRECT: u8 = 253;
const SND_SEQ_PORT_CAPS: c_uint = 99;
const SND_SEQ_PORT_TYPE: c_uint = 1_048_578;
const POLLIN: c_short = 0x0001;

unsafe extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn poll(fds: *mut PollFd, nfds: usize, timeout: c_int) -> c_int;
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct PollFd {
    fd: c_int,
    events: c_short,
    revents: c_short,
}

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

struct AlsaSeqApi {
    open: unsafe extern "C" fn(*mut *mut c_void, *const c_char, c_int, c_int) -> c_int,
    close: unsafe extern "C" fn(*mut c_void) -> c_int,
    set_client_name: unsafe extern "C" fn(*mut c_void, *const c_char) -> c_int,
    create_simple_port: unsafe extern "C" fn(*mut c_void, *const c_char, c_uint, c_uint) -> c_int,
    connect_from: unsafe extern "C" fn(*mut c_void, c_int, c_int, c_int) -> c_int,
    disconnect_from: unsafe extern "C" fn(*mut c_void, c_int, c_int, c_int) -> c_int,
    poll_descriptors_count: unsafe extern "C" fn(*mut c_void, c_short) -> c_int,
    poll_descriptors: unsafe extern "C" fn(*mut c_void, *mut PollFd, c_uint, c_short) -> c_int,
    event_input: unsafe extern "C" fn(*mut c_void, *mut *mut SndSeqEvent) -> c_int,
    event_output_direct: unsafe extern "C" fn(*mut c_void, *mut SndSeqEvent) -> c_int,
    midi_event_new: unsafe extern "C" fn(usize, *mut *mut c_void) -> c_int,
    midi_event_free: unsafe extern "C" fn(*mut c_void),
    midi_event_no_status: unsafe extern "C" fn(*mut c_void, c_int),
    midi_event_decode: unsafe extern "C" fn(*mut c_void, *mut u8, c_long, *const SndSeqEvent) -> c_long,
    midi_event_encode: unsafe extern "C" fn(*mut c_void, *const u8, c_long, *mut SndSeqEvent) -> c_long,
    midi_event_reset_decode: unsafe extern "C" fn(*mut c_void),
    midi_event_reset_encode: unsafe extern "C" fn(*mut c_void),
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
                set_client_name: load_sym(h, c"snd_seq_set_client_name")?,
                create_simple_port: load_sym(h, c"snd_seq_create_simple_port")?,
                connect_from: load_sym(h, c"snd_seq_connect_from")?,
                disconnect_from: load_sym(h, c"snd_seq_disconnect_from")?,
                poll_descriptors_count: load_sym(h, c"snd_seq_poll_descriptors_count")?,
                poll_descriptors: load_sym(h, c"snd_seq_poll_descriptors")?,
                event_input: load_sym(h, c"snd_seq_event_input")?,
                event_output_direct: load_sym(h, c"snd_seq_event_output_direct")?,
                midi_event_new: load_sym(h, c"snd_midi_event_new")?,
                midi_event_free: load_sym(h, c"snd_midi_event_free")?,
                midi_event_no_status: load_sym(h, c"snd_midi_event_no_status")?,
                midi_event_decode: load_sym(h, c"snd_midi_event_decode")?,
                midi_event_encode: load_sym(h, c"snd_midi_event_encode")?,
                midi_event_reset_decode: load_sym(h, c"snd_midi_event_reset_decode")?,
                midi_event_reset_encode: load_sym(h, c"snd_midi_event_reset_encode")?,
            })
        }
    })
    .as_ref()
}

/// Convert raw MIDI 1.0 message bytes into Universal MIDI Packet (UMP) 32-bit words (group 0).
pub(crate) fn midi1_bytes_to_ump_words(bytes: &[u8]) -> Vec<u32> {
    let mut words = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let b0 = bytes[i];
        match b0 {
            0x80..=0xBF | 0xE0..=0xEF => {
                if i + 2 >= bytes.len() {
                    break;
                }
                words.push(0x2000_0000 | ((b0 as u32) << 16) | ((bytes[i + 1] as u32) << 8) | (bytes[i + 2] as u32));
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
                words.push(0x1000_0000 | ((b0 as u32) << 16) | ((bytes[i + 1] as u32) << 8) | (bytes[i + 2] as u32));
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

/// Convert Universal MIDI Packet (UMP) 32-bit words into MIDI 1.0 wire bytes.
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

struct MidiConnState {
    running: Arc<AtomicBool>,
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

struct AlsaSeqOut {
    seq: *mut c_void,
    my_port: c_int,
    encoder: *mut c_void,
}

unsafe impl Send for AlsaSeqOut {}

static ALSA_SEQ_OUT: LazyLock<Mutex<Option<AlsaSeqOut>>> = LazyLock::new(|| Mutex::new(None));

fn send_midi1_bytes_to_dest(dest: u32, bytes: &[u8]) -> i32 {
    if bytes.is_empty() {
        return 0;
    }
    let Some(dst_info) = host_midi_ports()
        .iter()
        .find(|p| p.can_dest && p.dest_handle == dest)
    else {
        return 0;
    };
    let Some(api) = alsa_seq_api() else {
        return 0;
    };
    let mut guard = ALSA_SEQ_OUT.lock().unwrap_or_else(|e| e.into_inner());
    if guard.is_none() {
        let mut seq: *mut c_void = core::ptr::null_mut();
        if unsafe { (api.open)(&raw mut seq, c"default".as_ptr(), SND_SEQ_OPEN_DUPLEX, SND_SEQ_NONBLOCK) } < 0
            || seq.is_null()
        {
            return 0;
        }
        unsafe { (api.set_client_name)(seq, c"macrun".as_ptr()) };
        let my_port = unsafe {
            (api.create_simple_port)(
                seq,
                c"CoreMIDI Out".as_ptr(),
                SND_SEQ_PORT_CAPS,
                SND_SEQ_PORT_TYPE,
            )
        };
        if my_port < 0 {
            unsafe { (api.close)(seq) };
            return 0;
        }
        let mut encoder: *mut c_void = core::ptr::null_mut();
        if unsafe { (api.midi_event_new)(256, &raw mut encoder) } < 0 || encoder.is_null() {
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
    unsafe { (api.midi_event_reset_encode)(out.encoder) };
    let mut offset = 0usize;
    while offset < bytes.len() {
        let mut ev = SndSeqEvent::default();
        let consumed = unsafe {
            (api.midi_event_encode)(
                out.encoder,
                bytes.as_ptr().add(offset),
                (bytes.len() - offset) as c_long,
                &raw mut ev,
            )
        };
        if consumed <= 0 {
            break;
        }
        offset += consumed as usize;
        if ev.event_type != 255 {
            ev.queue = SND_SEQ_QUEUE_DIRECT;
            ev.source = [0, out.my_port as u8];
            ev.dest = [dst_info.client_id as u8, dst_info.port_id as u8];
            unsafe { (api.event_output_direct)(out.seq, &raw mut ev) };
        }
    }
    0
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct MidiPortInfo {
    pub client_id: u32,
    pub client_name: String,
    pub port_id: u32,
    pub port_name: String,
    pub can_source: bool,
    pub can_dest: bool,
    pub device_handle: u32,
    pub entity_handle: u32,
    pub source_handle: u32,
    pub dest_handle: u32,
    pub device_uid: i32,
    pub entity_uid: i32,
    pub source_uid: i32,
    pub dest_uid: i32,
}

fn parse_quoted_name(s: &str) -> Option<&str> {
    let q1 = s.find('"')?;
    let rest = &s[q1 + 1..];
    let q2 = rest.find('"')?;
    Some(&rest[..q2])
}

/// Pure-Rust parser for `/proc/asound/seq/clients`.
pub(crate) fn parse_alsa_seq_clients(text: &str) -> Vec<MidiPortInfo> {
    let mut ports = Vec::new();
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
            skip_client = cid == Some(0)
                || name == "System"
                || name == "PipeWire-System"
                || name == "PipeWire-RT-Event"
                || name.is_empty();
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
            let caps = rest
                .find('(')
                .and_then(|p1| rest[p1 + 1..].find(')').map(|p2| &rest[p1 + 1..p1 + 1 + p2]))
                .unwrap_or("");
            let can_source =
                caps.contains('R') || caps.contains('r') || rest.contains("[In]");
            let can_dest =
                caps.contains('W') || caps.contains('w') || rest.contains("[Out]");
            let both = rest.contains("[In/Out]");
            let can_source = can_source || both;
            let can_dest = can_dest || both;
            if !can_source && !can_dest {
                continue;
            }
            let idx = ports.len() as u32;
            ports.push(MidiPortInfo {
                client_id,
                client_name: cur_client_name.clone(),
                port_id,
                port_name: port_name.to_string(),
                can_source,
                can_dest,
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
    }
    ports
}

fn host_midi_ports() -> &'static [MidiPortInfo] {
    static PORTS: OnceLock<Vec<MidiPortInfo>> = OnceLock::new();
    PORTS
        .get_or_init(|| {
            std::fs::read_to_string("/proc/asound/seq/clients")
                .map(|txt| parse_alsa_seq_clients(&txt))
                .unwrap_or_default()
        })
        .as_slice()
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
    lookup_int_prop_in_ports(host_midi_ports(), obj, &key)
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
        .iter()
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
        .iter()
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
        .iter()
        .find(|p| p.entity_handle == entity && p.can_dest)
        .map(|p| p.dest_handle)
        .unwrap_or(0)
}

pub extern "C" fn midi_get_number_of_sources() -> usize {
    host_midi_ports().iter().filter(|p| p.can_source).count()
}

pub extern "C" fn midi_get_source(index: usize) -> u32 {
    host_midi_ports()
        .iter()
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
        .iter()
        .filter(|p| p.can_dest)
        .nth(index)
        .map(|p| p.dest_handle)
        .unwrap_or(0)
}

pub extern "C" fn midi_object_get_properties(
    _obj: u32,
    out_props: *mut *mut c_void,
    _deep: u8,
) -> i32 {
    if !out_props.is_null() {
        unsafe { *out_props = core::ptr::null_mut() };
    }
    K_MIDI_OBJECT_NOT_FOUND
}

pub extern "C" fn midi_get_endpoint(_index: usize) -> u32 {
    0
}

pub extern "C" fn midi_endpoint_get_entity(endpoint: u32, out_entity: *mut u32) -> i32 {
    if let Some(p) = host_midi_ports().iter().find(|p| {
        (p.can_source && p.source_handle == endpoint)
            || (p.can_dest && p.dest_handle == endpoint)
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
    if let Some(p) = host_midi_ports().iter().find(|p| p.entity_handle == entity) {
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
    if let Some((obj, obj_type)) = lookup_uid_in_ports(host_midi_ports(), uid) {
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
        if let Some(val) = lookup_string_prop_in_ports(host_midi_ports(), obj, &key) {
            let cf_s = create_cf_str(&val);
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
    _obj: u32,
    _prop: *const c_void,
    out_val: *mut *mut c_void,
) -> i32 {
    if !out_val.is_null() {
        unsafe { *out_val = core::ptr::null_mut() };
    }
    K_MIDI_UNKNOWN_PROPERTY
}

pub extern "C" fn midi_client_create(
    _name: *const c_void,
    _notify_proc: *const c_void,
    _notify_ref_con: *mut c_void,
    out_client: *mut u32,
) -> i32 {
    if !out_client.is_null() {
        unsafe { *out_client = NEXT_MIDI_HANDLE.fetch_add(1, Ordering::Relaxed) };
    }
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

pub extern "C" fn midi_port_connect_source(
    port: u32,
    source: u32,
    conn_ref_con: *mut c_void,
) -> i32 {
    let Some(src_info) = host_midi_ports()
        .iter()
        .find(|p| p.can_source && p.source_handle == source)
    else {
        return 0;
    };
    let Some(api) = alsa_seq_api() else {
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

    let mut seq: *mut c_void = core::ptr::null_mut();
    if unsafe { (api.open)(&raw mut seq, c"default".as_ptr(), SND_SEQ_OPEN_DUPLEX, SND_SEQ_NONBLOCK) } < 0
        || seq.is_null()
    {
        return 0;
    }
    unsafe { (api.set_client_name)(seq, c"macrun".as_ptr()) };
    let my_port = unsafe {
        (api.create_simple_port)(
            seq,
            c"CoreMIDI In".as_ptr(),
            SND_SEQ_PORT_CAPS,
            SND_SEQ_PORT_TYPE,
        )
    };
    if my_port < 0 {
        unsafe { (api.close)(seq) };
        return 0;
    }
    if unsafe { (api.connect_from)(seq, my_port, src_info.client_id as c_int, src_info.port_id as c_int) } < 0 {
        unsafe { (api.close)(seq) };
        return 0;
    }
    let mut decoder: *mut c_void = core::ptr::null_mut();
    if unsafe { (api.midi_event_new)(256, &raw mut decoder) } < 0 || decoder.is_null() {
        unsafe {
            (api.disconnect_from)(seq, my_port, src_info.client_id as c_int, src_info.port_id as c_int);
            (api.close)(seq);
        }
        return 0;
    }
    unsafe { (api.midi_event_no_status)(decoder, 1) };

    let running = Arc::new(AtomicBool::new(true));
    let running_thr = Arc::clone(&running);
    let seq_addr = seq as usize;
    let dec_addr = decoder as usize;
    let conn_ref_addr = conn_ref_con as usize;
    let src_cid = src_info.client_id as c_int;
    let src_pid = src_info.port_id as c_int;

    let thread = std::thread::Builder::new()
        .name("coremidi-alsa-in".to_string())
        .spawn(move || {
            init_thread_tsd_opt();
            let seq = seq_addr as *mut c_void;
            let decoder = dec_addr as *mut c_void;
            let nfds = unsafe { (api.poll_descriptors_count)(seq, POLLIN) }.max(1) as usize;
            let mut pfds = vec![PollFd::default(); nfds];
            let mut raw_buf = [0u8; 256];

            while running_thr.load(Ordering::Acquire) {
                let got = unsafe { (api.poll_descriptors)(seq, pfds.as_mut_ptr(), nfds as c_uint, POLLIN) };
                if got <= 0 {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                    continue;
                }
                let rc = unsafe { poll(pfds.as_mut_ptr(), got as usize, 25) };
                if rc <= 0 {
                    continue;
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
                    let msg = &raw_buf[..decoded as usize];
                    if block_ptr != 0 {
                        let words = midi1_bytes_to_ump_words(msg);
                        if !words.is_empty() {
                            let mut evtlist = [0u8; 256];
                            let pkt0 = midi_event_list_init(
                                evtlist.as_mut_ptr(),
                                if protocol == 0 { 1 } else { protocol },
                            );
                            let next = midi_event_list_add(
                                evtlist.as_mut_ptr(),
                                evtlist.len(),
                                pkt0,
                                0,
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
                                        evtlist.as_ptr() as *const c_void,
                                        conn_ref_addr as *mut c_void,
                                    );
                                }
                            }
                        }
                    } else if read_proc != 0 {
                        let mut pktlist = [0u8; 256];
                        let pkt0 = midi_packet_list_init(pktlist.as_mut_ptr());
                        let next = midi_packet_list_add(
                            pktlist.as_mut_ptr(),
                            pktlist.len(),
                            pkt0,
                            0,
                            msg.len(),
                            msg.as_ptr(),
                        );
                        if !next.is_null() {
                            let f: extern "C" fn(*const c_void, *mut c_void, *mut c_void) =
                                unsafe { core::mem::transmute(read_proc) };
                            f(
                                pktlist.as_ptr() as *const c_void,
                                read_ref_con as *mut c_void,
                                conn_ref_addr as *mut c_void,
                            );
                        }
                    }
                }
            }
            unsafe {
                (api.midi_event_free)(decoder);
                (api.disconnect_from)(seq, my_port, src_cid, src_pid);
                (api.close)(seq);
            }
        })
        .ok();

    if let Some(handle) = thread {
        if let Some(ps) = MIDI_INPUT_PORTS.lock().unwrap_or_else(|e| e.into_inner()).get_mut(&port) {
            ps.connections.insert(
                source,
                MidiConnState {
                    running,
                    thread: Some(handle),
                },
            );
        } else {
            running.store(false, Ordering::Release);
            let _ = handle.join();
        }
    } else {
        unsafe {
            (api.midi_event_free)(decoder);
            (api.disconnect_from)(seq, my_port, src_cid, src_pid);
            (api.close)(seq);
        }
    }
    let _ = CString::new("");
    0
}

pub extern "C" fn midi_port_disconnect_source(port: u32, source: u32) -> i32 {
    let conn = MIDI_INPUT_PORTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get_mut(&port)
        .and_then(|ps| ps.connections.remove(&source));
    if let Some(mut c) = conn {
        c.running.store(false, Ordering::Release);
        if let Some(h) = c.thread.take() {
            let _ = h.join();
        }
    }
    0
}

pub extern "C" fn midi_port_dispose(port: u32) -> i32 {
    let removed = MIDI_INPUT_PORTS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&port);
    if let Some(ps) = removed {
        for (_, mut c) in ps.connections {
            c.running.store(false, Ordering::Release);
            if let Some(h) = c.thread.take() {
                let _ = h.join();
            }
        }
        if ps.block_ptr != 0 {
            block_release_opt(ps.block_ptr);
        }
    }
    0
}

pub extern "C" fn midi_send(_port: u32, dest: u32, pktlist: *const u8) -> i32 {
    if pktlist.is_null() {
        return 0;
    }
    let num_packets = unsafe { core::ptr::read_unaligned(pktlist as *const u32) } as usize;
    if num_packets == 0 || num_packets > 256 {
        return 0;
    }
    let mut ptr = unsafe { pktlist.add(4) };
    let mut bytes = Vec::new();
    for _ in 0..num_packets {
        let len = unsafe { core::ptr::read_unaligned(ptr.add(8) as *const u16) } as usize;
        if len > 256 {
            break;
        }
        let data = unsafe { core::slice::from_raw_parts(ptr.add(10), len) };
        bytes.extend_from_slice(data);
        ptr = unsafe { ptr.add(10 + len) };
    }
    send_midi1_bytes_to_dest(dest, &bytes)
}

pub extern "C" fn midi_send_event_list(_port: u32, dest: u32, evtlist: *const u8) -> i32 {
    if evtlist.is_null() {
        return 0;
    }
    let num_packets = unsafe { core::ptr::read_unaligned(evtlist.add(4) as *const u32) } as usize;
    if num_packets == 0 || num_packets > 256 {
        return 0;
    }
    let mut ptr = unsafe { evtlist.add(8) };
    let mut all_words = Vec::new();
    for _ in 0..num_packets {
        let wc = unsafe { core::ptr::read_unaligned(ptr.add(8) as *const u32) } as usize;
        if wc > 64 {
            break;
        }
        let words_ptr = unsafe { ptr.add(12) as *const u32 };
        for j in 0..wc {
            all_words.push(unsafe { core::ptr::read_unaligned(words_ptr.add(j)) });
        }
        ptr = unsafe { ptr.add(12 + wc * 4) };
    }
    let bytes = ump_words_to_midi1_bytes(&all_words);
    send_midi1_bytes_to_dest(dest, &bytes)
}

pub extern "C" fn midi_destination_create_with_protocol(
    _client: u32,
    _name: *const c_void,
    _protocol: i32,
    out_dest: *mut u32,
    _read_block: *const c_void,
) -> i32 {
    if !out_dest.is_null() {
        unsafe { *out_dest = NEXT_MIDI_HANDLE.fetch_add(1, Ordering::Relaxed) };
    }
    0
}

pub extern "C" fn midi_source_create(
    _client: u32,
    _name: *const c_void,
    out_src: *mut u32,
) -> i32 {
    if !out_src.is_null() {
        unsafe { *out_src = NEXT_MIDI_HANDLE.fetch_add(1, Ordering::Relaxed) };
    }
    0
}

pub extern "C" fn midi_source_create_with_protocol(
    _client: u32,
    _name: *const c_void,
    _protocol: i32,
    out_src: *mut u32,
) -> i32 {
    if !out_src.is_null() {
        unsafe { *out_src = NEXT_MIDI_HANDLE.fetch_add(1, Ordering::Relaxed) };
    }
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
    reg!("_MIDIClientDispose", midi_return_zero);
    reg!("_MIDIInputPortCreate", midi_input_port_create);
    reg!("_MIDIInputPortCreateWithProtocol", midi_input_port_create_with_protocol);
    reg!("_MIDIOutputPortCreate", midi_source_create);
    reg!("_MIDIDestinationCreate", midi_input_port_create);
    reg!("_MIDIDestinationCreateWithProtocol", midi_destination_create_with_protocol);
    reg!("_MIDIEndpointDispose", midi_return_zero);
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
    reg!("_MIDIObjectSetIntegerProperty", midi_return_zero);
    reg!("_MIDIObjectSetStringProperty", midi_return_zero);
    reg!("_MIDIPortConnectSource", midi_port_connect_source);
    reg!("_MIDIPortDisconnectSource", midi_port_disconnect_source);
    reg!("_MIDIPortDispose", midi_port_dispose);
    reg!("_MIDISourceCreate", midi_source_create);
    reg!("_MIDISourceCreateWithProtocol", midi_source_create_with_protocol);
    reg!("_MIDISend", midi_send);
    reg!("_MIDISendEventList", midi_send_event_list);
    reg!("_MIDISendSysex", midi_return_zero);
    reg!("_MIDIFlushOutput", midi_return_zero);
    reg!("_MIDIReceived", midi_return_zero);
    reg!("_MIDIReceivedEventList", midi_return_zero);
    reg!("_MIDIPacketListInit", midi_packet_list_init);
    reg!("_MIDIPacketListAdd", midi_packet_list_add);
    reg!("_MIDIEventListInit", midi_event_list_init);
    reg!("_MIDIEventListAdd", midi_event_list_add);
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let oob = midi_packet_list_add(
            buf.as_mut_ptr(),
            buf.len(),
            pkt1,
            0,
            100,
            msg.as_ptr(),
        );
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
        let oob = midi_event_list_add(
            buf.as_mut_ptr(),
            buf.len(),
            pkt1,
            0,
            20,
            words.as_ptr(),
        );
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
        assert_eq!(ports.len(), 2);
        assert_eq!(ports[0].client_name, "Midi Through");
        assert_eq!(ports[0].port_name, "Midi Through Port-0");
        assert!(ports[0].can_source && ports[0].can_dest);
        assert_eq!(ports[1].client_name, "SSL 2+");
        assert_eq!(ports[1].port_name, "SSL 2+ MIDI 1");
        assert!(ports[1].can_source && ports[1].can_dest);
        assert_ne!(ports[0].device_handle, ports[1].device_handle);
        assert_ne!(ports[0].source_handle, ports[1].source_handle);
        assert_ne!(ports[0].dest_handle, ports[1].dest_handle);

        // Unique ID lookup + string/int property lookup
        assert_eq!(
            lookup_uid_in_ports(&ports, ports[1].source_uid),
            Some((ports[1].source_handle, K_MIDI_OBJ_TYPE_SOURCE))
        );
        assert_eq!(
            lookup_uid_in_ports(&ports, ports[1].dest_uid),
            Some((ports[1].dest_handle, K_MIDI_OBJ_TYPE_DESTINATION))
        );
        assert_eq!(
            lookup_string_prop_in_ports(&ports, ports[1].source_handle, "name").as_deref(),
            Some("SSL 2+ MIDI 1")
        );
        assert_eq!(
            lookup_string_prop_in_ports(&ports, ports[1].device_handle, "name").as_deref(),
            Some("SSL 2+")
        );
        assert_eq!(
            lookup_string_prop_in_ports(&ports, ports[1].source_handle, "manufacturer").as_deref(),
            Some("SSL 2+")
        );
        assert_eq!(
            lookup_int_prop_in_ports(&ports, ports[1].source_handle, "uniqueID"),
            Some(ports[1].source_uid)
        );
        assert_eq!(
            lookup_int_prop_in_ports(&ports, ports[1].source_handle, "offline"),
            Some(0)
        );
    }

    #[test]
    fn coremidi2_protocol_out_params_are_4th_arg() {
        let mut port = 0u32;
        assert_eq!(
            midi_input_port_create_with_protocol(1, core::ptr::null(), 1, &raw mut port, core::ptr::null()),
            0
        );
        assert!(port >= 100);

        let mut dest = 0u32;
        assert_eq!(
            midi_destination_create_with_protocol(1, core::ptr::null(), 1, &raw mut dest, core::ptr::null()),
            0
        );
        assert!(dest > port);

        let mut src = 0u32;
        assert_eq!(
            midi_source_create_with_protocol(1, core::ptr::null(), 1, &raw mut src),
            0
        );
        assert!(src > dest);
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
    fn alsa_sequencer_midi_through_loopback_roundtrip() {
        let Some(mt) = host_midi_ports()
            .iter()
            .find(|p| p.port_name.contains("Midi Through"))
            .cloned()
        else {
            return;
        };

        static RECEIVED_WORD: AtomicU32 = AtomicU32::new(0);
        RECEIVED_WORD.store(0, Ordering::SeqCst);

        #[repr(C)]
        struct FakeBlock {
            isa: usize,
            flags: i32,
            reserved: i32,
            invoke: extern "C" fn(*const c_void, *const c_void, *mut c_void),
            descriptor: usize,
        }
        extern "C" fn on_midi_event(_blk: *const c_void, evtlist: *const c_void, _ref_con: *mut c_void) {
            unsafe {
                let p = evtlist as *const u8;
                let num = core::ptr::read_unaligned(p.add(4) as *const u32);
                if num > 0 {
                    let word = core::ptr::read_unaligned(p.add(20) as *const u32);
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
        assert_eq!(midi_port_connect_source(in_port, mt.source_handle, core::ptr::null_mut()), 0);

        let mut evtbuf = [0u8; 64];
        let p0 = midi_event_list_init(evtbuf.as_mut_ptr(), 1);
        let note_on = [0x2090_3C7Fu32];
        assert!(!midi_event_list_add(evtbuf.as_mut_ptr(), evtbuf.len(), p0, 0, 1, note_on.as_ptr()).is_null());
        assert_eq!(midi_send_event_list(0, mt.dest_handle, evtbuf.as_ptr()), 0);

        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(500);
        while RECEIVED_WORD.load(Ordering::SeqCst) == 0 && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let got = RECEIVED_WORD.load(Ordering::SeqCst);
        midi_port_disconnect_source(in_port, mt.source_handle);
        midi_port_dispose(in_port);
        assert_eq!(got, 0x2090_3C7F, "expected Midi Through loopback Note-On UMP word");
    }
}
