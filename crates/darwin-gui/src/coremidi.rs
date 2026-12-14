//! CoreMIDI client, port, endpoint, and `MIDIPacketList` ABI shims.

use std::collections::HashMap;
use std::ffi::{c_int, c_void};
use std::sync::atomic::{AtomicU32, Ordering};

const K_MIDI_OBJECT_NOT_FOUND: i32 = -10830;
const K_MIDI_UNKNOWN_PROPERTY: i32 = -10835;

static NEXT_MIDI_HANDLE: AtomicU32 = AtomicU32::new(100);

fn midi_return_zero() -> c_int {
    0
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

pub extern "C" fn midi_endpoint_get_entity(_endpoint: u32, out_entity: *mut u32) -> i32 {
    if !out_entity.is_null() {
        unsafe { *out_entity = 0 };
    }
    K_MIDI_OBJECT_NOT_FOUND
}

pub extern "C" fn midi_entity_get_device(_entity: u32, out_device: *mut u32) -> i32 {
    if !out_device.is_null() {
        unsafe { *out_device = 0 };
    }
    K_MIDI_OBJECT_NOT_FOUND
}

pub extern "C" fn midi_object_find_by_unique_id(
    _uid: i32,
    out_obj: *mut u32,
    out_type: *mut i32,
) -> i32 {
    if !out_obj.is_null() {
        unsafe { *out_obj = 0 };
    }
    if !out_type.is_null() {
        unsafe { *out_type = 0 };
    }
    K_MIDI_OBJECT_NOT_FOUND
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

pub fn register_symbols(s: &mut HashMap<&'static str, usize>) {
    macro_rules! reg {
        ($name:expr, $ptr:expr) => {
            s.insert($name, $ptr as *const () as usize);
        };
    }

    reg!("_MIDIClientCreate", midi_client_create);
    reg!("_MIDIClientDispose", midi_return_zero);
    reg!("_MIDIInputPortCreate", midi_input_port_create);
    reg!("_MIDIOutputPortCreate", midi_source_create);
    reg!("_MIDIDestinationCreate", midi_input_port_create);
    reg!("_MIDIEndpointDispose", midi_return_zero);
    reg!("_MIDIGetNumberOfSources", midi_return_zero);
    reg!("_MIDIGetNumberOfDestinations", midi_return_zero);
    reg!("_MIDIGetNumberOfDevices", midi_return_zero);
    reg!("_MIDIGetNumberOfExternalDevices", midi_return_zero);
    reg!("_MIDIDeviceGetNumberOfEntities", midi_return_zero);
    reg!("_MIDIDeviceGetEntity", midi_get_endpoint);
    reg!("_MIDIEntityGetNumberOfSources", midi_return_zero);
    reg!("_MIDIEntityGetNumberOfDestinations", midi_return_zero);
    reg!("_MIDIEntityGetSource", midi_get_endpoint);
    reg!("_MIDIEntityGetDestination", midi_get_endpoint);
    reg!("_MIDIGetDevice", midi_get_endpoint);
    reg!("_MIDIGetExternalDevice", midi_get_endpoint);
    reg!("_MIDIGetSource", midi_get_endpoint);
    reg!("_MIDIGetDestination", midi_get_endpoint);
    reg!("_MIDIEndpointGetEntity", midi_endpoint_get_entity);
    reg!("_MIDIEntityGetDevice", midi_entity_get_device);
    reg!("_MIDIObjectFindByUniqueID", midi_object_find_by_unique_id);
    reg!("_MIDIObjectGetProperties", midi_object_get_properties);
    reg!("_MIDIObjectGetStringProperty", midi_object_get_cf_property);
    reg!("_MIDIObjectGetDataProperty", midi_object_get_cf_property);
    reg!("_MIDIObjectSetIntegerProperty", midi_return_zero);
    reg!("_MIDIObjectSetStringProperty", midi_return_zero);
    reg!("_MIDIPortConnectSource", midi_return_zero);
    reg!("_MIDIPortDisconnectSource", midi_return_zero);
    reg!("_MIDIPortDispose", midi_return_zero);
    reg!("_MIDISourceCreate", midi_source_create);
    reg!("_MIDISend", midi_return_zero);
    reg!("_MIDISendSysex", midi_return_zero);
    reg!("_MIDIFlushOutput", midi_return_zero);
    reg!("_MIDIReceived", midi_return_zero);
    reg!("_MIDIPacketListInit", midi_packet_list_init);
    reg!("_MIDIPacketListAdd", midi_packet_list_add);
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
}
