//! CoreMIDI client, port, endpoint, ALSA sequencer discovery, `MIDIPacketList`, and `MIDIEventList` ABI shims.

use std::collections::HashMap;
use std::ffi::{c_int, c_void};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering};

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

type CfStrCreateFn = fn(&str) -> *mut c_void;
type CfStrReadFn = fn(*const c_void) -> Option<String>;

static CF_STR_CREATE: OnceLock<CfStrCreateFn> = OnceLock::new();
static CF_STR_READ: OnceLock<CfStrReadFn> = OnceLock::new();

pub fn set_cf_string_bridge(create: CfStrCreateFn, read: CfStrReadFn) {
    let _ = CF_STR_CREATE.set(create);
    let _ = CF_STR_READ.set(read);
}

fn create_cf_str(s: &str) -> *mut c_void {
    CF_STR_CREATE
        .get()
        .map(|f| f(s))
        .unwrap_or(core::ptr::null_mut())
}

fn read_cf_str(ptr: *const c_void) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    CF_STR_READ.get().and_then(|f| f(ptr))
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
    _read_proc: *const c_void,
    _ref_con: *mut c_void,
    out_port: *mut u32,
) -> i32 {
    if !out_port.is_null() {
        unsafe { *out_port = NEXT_MIDI_HANDLE.fetch_add(1, Ordering::Relaxed) };
    }
    0
}

pub extern "C" fn midi_input_port_create_with_protocol(
    _client: u32,
    _port_name: *const c_void,
    _protocol: i32,
    out_port: *mut u32,
    _receive_block: *const c_void,
) -> i32 {
    if !out_port.is_null() {
        unsafe { *out_port = NEXT_MIDI_HANDLE.fetch_add(1, Ordering::Relaxed) };
    }
    0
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
    reg!("_MIDIPortConnectSource", midi_return_zero);
    reg!("_MIDIPortDisconnectSource", midi_return_zero);
    reg!("_MIDIPortDispose", midi_return_zero);
    reg!("_MIDISourceCreate", midi_source_create);
    reg!("_MIDISourceCreateWithProtocol", midi_source_create_with_protocol);
    reg!("_MIDISend", midi_return_zero);
    reg!("_MIDISendEventList", midi_return_zero);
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
    }
}
