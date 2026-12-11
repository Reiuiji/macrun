//! ApplicationServices Pasteboard, Carbon TIS keyboard input, CoreVideo, CoreText, and IOKit shims.

use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_void};

// ============================================================================
// ApplicationServices Pasteboard (`QCocoaIntegration` initializes this first!)
// ============================================================================

struct PasteboardObj {
    _id: u64,
}

pub extern "C" fn pasteboard_create(_name: *const c_void, out_pb: *mut *mut c_void) -> c_int {
    if !out_pb.is_null() {
        let obj = Box::into_raw(Box::new(PasteboardObj { _id: 1 })) as *mut c_void;
        unsafe { *out_pb = obj };
    }
    0 // noErr
}

pub extern "C" fn pasteboard_clear(_pb: *mut c_void) -> c_int {
    0
}

pub extern "C" fn pasteboard_synchronize(_pb: *mut c_void) -> u32 {
    0
}

pub extern "C" fn pasteboard_get_item_count(_pb: *mut c_void, out_cnt: *mut usize) -> c_int {
    if !out_cnt.is_null() {
        unsafe { *out_cnt = 0 };
    }
    0
}

pub extern "C" fn pasteboard_copy_item_flavors(
    _pb: *mut c_void,
    _item_id: *const c_void,
    out_arr: *mut *mut c_void,
) -> c_int {
    if !out_arr.is_null() {
        unsafe { *out_arr = core::ptr::null_mut() };
    }
    0
}

pub extern "C" fn pasteboard_copy_item_flavor_data(
    _pb: *mut c_void,
    _item_id: *const c_void,
    _flavor: *const c_void,
    out_data: *mut *mut c_void,
) -> c_int {
    if !out_data.is_null() {
        unsafe { *out_data = core::ptr::null_mut() };
    }
    -25130 // badPasteboardFlavorErr
}

pub extern "C" fn pasteboard_put_item_flavor() -> c_int {
    0
}

pub extern "C" fn pasteboard_copy_name(_pb: *mut c_void, out_name: *mut *mut c_void) -> c_int {
    if !out_name.is_null() {
        unsafe { *out_name = core::ptr::null_mut() };
    }
    0
}

// ============================================================================
// Carbon TIS (Text Input Sources) & Keyboard Layout
// ============================================================================

static DUMMY_TIS_SOURCE: usize = 0x5449_5301;

pub extern "C" fn lm_get_kbd_type() -> u8 {
    40 // ANSI US keyboard
}

pub extern "C" fn tis_copy_current_keyboard() -> *mut c_void {
    (&raw const DUMMY_TIS_SOURCE) as *mut c_void
}

pub extern "C" fn tis_get_input_source_property(
    _src: *const c_void,
    _key: *const c_void,
) -> *const c_void {
    core::ptr::null()
}

// ============================================================================
// CoreVideo DisplayLink & IOKit basic stubs
// ============================================================================

pub extern "C" fn cv_display_link_create(
    _display_id: u32,
    out_link: *mut *mut c_void,
) -> c_int {
    if !out_link.is_null() {
        unsafe { *out_link = core::ptr::null_mut() };
    }
    -6660 // kCVReturnError (causes Qt to use standard QTimer fallback!)
}

pub extern "C" fn cv_display_link_noop() -> c_int {
    0
}

pub extern "C" fn iokit_return_zero() -> c_int {
    0
}

pub extern "C" fn iokit_return_null() -> *mut c_void {
    core::ptr::null_mut()
}

pub extern "C" fn iokit_noop_void() {}

const K_IO_RETURN_UNSUPPORTED: c_int = 0xe000_02c7_u32 as c_int;
const K_IO_RETURN_NOT_FOUND: c_int = 0xe000_02f0_u32 as c_int;

pub extern "C" fn iokit_return_unsupported() -> c_int {
    K_IO_RETURN_UNSUPPORTED
}

pub extern "C" fn iokit_copy_cpu_power_status(out: *mut *mut c_void) -> c_int {
    if !out.is_null() {
        unsafe { *out = core::ptr::null_mut() };
    }
    K_IO_RETURN_UNSUPPORTED
}

pub extern "C" fn iokit_registry_entry_create_cf_properties(
    _entry: u32,
    props: *mut *mut c_void,
    _alloc: *const c_void,
    _opts: u32,
) -> c_int {
    if !props.is_null() {
        unsafe { *props = core::ptr::null_mut() };
    }
    K_IO_RETURN_UNSUPPORTED
}

pub extern "C" fn iokit_registry_entry_create_iterator(
    _entry: u32,
    _plane: *const c_char,
    _opts: u32,
    iter: *mut u32,
) -> c_int {
    if !iter.is_null() {
        unsafe { *iter = 0 };
    }
    K_IO_RETURN_UNSUPPORTED
}

pub extern "C" fn iokit_registry_entry_get_name(_entry: u32, name: *mut c_char) -> c_int {
    if !name.is_null() {
        unsafe { *name = 0 };
    }
    0
}

pub extern "C" fn iokit_registry_entry_get_parent_entry(
    _entry: u32,
    _plane: *const c_char,
    parent: *mut u32,
) -> c_int {
    if !parent.is_null() {
        unsafe { *parent = 0 };
    }
    K_IO_RETURN_NOT_FOUND
}

pub extern "C" fn iokit_registry_entry_get_id(_entry: u32, id: *mut u64) -> c_int {
    if !id.is_null() {
        unsafe { *id = 0 };
    }
    0
}

pub extern "C" fn appservices_get_process_information(
    _psn: *const c_void,
    _info: *mut c_void,
) -> c_int {
    -50 // paramErr
}

pub extern "C" fn pm_energy_impact() -> f64 {
    0.0
}

pub extern "C" fn ma_caption_get_float_zero() -> f64 {
    0.0
}

pub extern "C" fn ma_caption_get_relative_size() -> f64 {
    1.0
}

pub extern "C" fn audio_get_current_host_time() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0)
}

pub extern "C" fn audio_convert_host_time_to_nanos(t: u64) -> u64 {
    t
}

const K_MIDI_OBJECT_NOT_FOUND: i32 = -10830;
const K_MIDI_UNKNOWN_PROPERTY: i32 = -10835;

pub extern "C" fn iopm_assertion_declare_user_activity(
    _name: *const c_void,
    _user_type: u32,
    assertion_id: *mut u32,
) -> i32 {
    if !assertion_id.is_null() {
        unsafe { *assertion_id = 1 };
    }
    0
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

pub extern "C" fn midi_source_create(
    _client: u32,
    _name: *const c_void,
    out_src: *mut u32,
) -> i32 {
    if !out_src.is_null() {
        unsafe { *out_src = 1 };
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

pub extern "C" fn iokit_register_for_system_power(
    _refcon: *mut c_void,
    out_notify_port: *mut *mut c_void,
    _callback: *const c_void,
    out_notifier: *mut u32,
) -> u32 {
    if !out_notify_port.is_null() {
        unsafe { *out_notify_port = core::ptr::null_mut() };
    }
    if !out_notifier.is_null() {
        unsafe { *out_notifier = 0 };
    }
    0 // IO_OBJECT_NULL (app skips sleep notification cleanly)
}

#[unsafe(no_mangle)]
pub static K_IO_MASTER_PORT_DEFAULT: u32 = 0;

static K_MISC_TOKENS: [usize; 8] = [201, 202, 203, 204, 205, 206, 207, 208];

pub fn register_symbols(s: &mut HashMap<&'static str, usize>) {
    macro_rules! reg {
        ($name:expr, $ptr:expr) => {
            s.insert($name, $ptr as *const () as usize);
        };
    }

    // Pasteboard
    reg!("_PasteboardCreate", pasteboard_create);
    reg!("_PasteboardClear", pasteboard_clear);
    reg!("_PasteboardSynchronize", pasteboard_synchronize);
    reg!("_PasteboardGetItemCount", pasteboard_get_item_count);
    reg!("_PasteboardCopyItemFlavors", pasteboard_copy_item_flavors);
    reg!("_PasteboardCopyItemFlavorData", pasteboard_copy_item_flavor_data);
    reg!("_PasteboardPutItemFlavor", pasteboard_put_item_flavor);
    reg!("_PasteboardCopyName", pasteboard_copy_name);
    reg!("_PasteboardSetPromiseKeeper", pasteboard_put_item_flavor);
    reg!("_PasteboardGetItemIdentifier", pasteboard_put_item_flavor);
    reg!("_PasteboardGetPasteLocation", pasteboard_put_item_flavor);
    reg!("_PasteboardResolvePromises", pasteboard_put_item_flavor);
    reg!("_PasteboardCopyItemFlavorFlags", pasteboard_put_item_flavor);

    // Carbon TIS
    reg!("_LMGetKbdType", lm_get_kbd_type);
    reg!("_TISCopyCurrentKeyboardInputSource", tis_copy_current_keyboard);
    reg!("_TISCopyCurrentKeyboardLayoutInputSource", tis_copy_current_keyboard);
    reg!("_TISCopyInputMethodKeyboardLayoutOverride", iokit_return_null);
    reg!("_TISGetInputSourceProperty", tis_get_input_source_property);

    // CoreVideo
    reg!("_CVDisplayLinkCreateWithCGDisplay", cv_display_link_create);
    reg!("_CVDisplayLinkCreateWithActiveCGDisplays", cv_display_link_create);
    reg!("_CVDisplayLinkSetOutputCallback", cv_display_link_noop);
    reg!("_CVDisplayLinkStart", cv_display_link_noop);
    reg!("_CVDisplayLinkStop", cv_display_link_noop);
    reg!("_CVDisplayLinkIsRunning", cv_display_link_noop);
    reg!("_CVDisplayLinkRelease", cv_display_link_noop);
    reg!("_CVDisplayLinkGetCurrentCGDisplay", cv_display_link_noop);

    // IOKit / IOHID / CoreMIDI / CoreAudio / Carbon / ImageIO basics
    reg!("_kIOMasterPortDefault", &raw const K_IO_MASTER_PORT_DEFAULT);
    reg!("_IOServiceMatching", iokit_return_null);
    reg!("_IOServiceGetMatchingService", iokit_return_zero);
    reg!("_IOServiceGetMatchingServices", iokit_return_zero);
    reg!("_IOServiceAddMatchingNotification", iokit_return_zero);
    reg!("_IOIteratorNext", iokit_return_zero);
    reg!("_IONotificationPortCreate", iokit_return_null);
    reg!("_IONotificationPortDestroy", iokit_noop_void);
    reg!("_IONotificationPortGetRunLoopSource", iokit_return_null);
    reg!("_IOCreatePlugInInterfaceForService", iokit_return_zero);
    reg!("_IORegistryEntryFromPath", iokit_return_zero);
    reg!("_IORegistryEntryCreateCFProperty", iokit_return_null);
    reg!("_IOObjectRelease", iokit_return_zero);
    reg!("_IOMasterPort", iokit_return_zero);
    reg!("_IOAllowPowerChange", iokit_return_zero);
    reg!("_IORegisterForSystemPower", iokit_register_for_system_power);
    reg!("_IODeregisterForSystemPower", iokit_return_zero);
    reg!("_IOServiceClose", iokit_return_zero);
    reg!("_IONotificationPortSetDispatchQueue", iokit_noop_void);
    reg!("_IOPMAssertionCreateWithName", iokit_return_zero);
    reg!("_IOPMAssertionRelease", iokit_return_zero);
    reg!("_IOPMAssertionDeclareUserActivity", iopm_assertion_declare_user_activity);
    reg!("_IOHIDDeviceCopyMatchingElements", iokit_return_null);
    reg!("_IOHIDDeviceGetProperty", iokit_return_null);
    reg!("_IOHIDDeviceGetReport", iokit_return_zero);
    reg!("_IOHIDDeviceSetReport", iokit_return_zero);
    reg!("_IOHIDDeviceRegisterInputReportCallback", iokit_noop_void);
    reg!("_IOHIDDeviceOpen", iokit_return_zero);
    reg!("_IOHIDDeviceClose", iokit_return_zero);
    reg!("_IOHIDDeviceScheduleWithRunLoop", iokit_noop_void);
    reg!("_IOHIDDeviceUnscheduleFromRunLoop", iokit_noop_void);
    reg!("_IOHIDElementGetUsagePage", iokit_return_zero);
    reg!("_IOHIDElementGetUsage", iokit_return_zero);
    reg!("_IOHIDElementGetType", iokit_return_zero);
    reg!("_IOHIDElementGetReportID", iokit_return_zero);
    reg!("_IOHIDElementGetReportSize", iokit_return_zero);
    reg!("_IOHIDElementGetReportCount", iokit_return_zero);
    reg!("_ExtAudioFileOpenURL", iokit_return_zero);
    reg!("_ExtAudioFileGetProperty", iokit_return_zero);
    reg!("_ExtAudioFileSetProperty", iokit_return_zero);
    reg!("_ExtAudioFileRead", iokit_return_zero);
    reg!("_ExtAudioFileDispose", iokit_return_zero);
    reg!("_AudioObjectGetPropertyData", iokit_return_zero);
    reg!("_AudioObjectGetPropertyDataSize", iokit_return_zero);
    reg!("_AudioObjectHasProperty", iokit_return_zero);
    reg!("_AudioObjectAddPropertyListener", iokit_return_zero);
    reg!("_AudioObjectRemovePropertyListener", iokit_return_zero);
    reg!("_IOHIDManagerCreate", iokit_return_null);
    reg!("_IOHIDManagerOpen", iokit_return_zero);
    reg!("_IOHIDManagerClose", iokit_return_zero);
    reg!("_IOHIDManagerSetDeviceMatching", iokit_noop_void);
    reg!("_IOHIDManagerSetDeviceMatchingMultiple", iokit_noop_void);
    reg!("_IOHIDManagerScheduleWithRunLoop", iokit_noop_void);
    reg!("_IOHIDManagerUnscheduleFromRunLoop", iokit_noop_void);
    reg!("_IOHIDManagerRegisterDeviceMatchingCallback", iokit_noop_void);
    reg!("_IOHIDManagerRegisterDeviceRemovalCallback", iokit_noop_void);
    reg!("_IOHIDManagerCopyDevices", iokit_return_null);
    reg!("_MIDIClientCreate", iokit_return_zero);
    reg!("_MIDIClientDispose", iokit_return_zero);
    reg!("_MIDIInputPortCreate", iokit_return_zero);
    reg!("_MIDIOutputPortCreate", iokit_return_zero);
    reg!("_MIDIDestinationCreate", iokit_return_zero);
    reg!("_MIDIEndpointDispose", iokit_return_zero);
    reg!("_MIDIGetNumberOfSources", iokit_return_zero);
    reg!("_MIDIGetNumberOfDestinations", iokit_return_zero);
    reg!("_MIDIGetNumberOfDevices", iokit_return_zero);
    reg!("_MIDIDeviceGetNumberOfEntities", iokit_return_zero);
    reg!("_MIDIGetSource", midi_get_endpoint);
    reg!("_MIDIGetDestination", midi_get_endpoint);
    reg!("_MIDIEndpointGetEntity", midi_endpoint_get_entity);
    reg!("_MIDIEntityGetDevice", midi_entity_get_device);
    reg!("_MIDIObjectFindByUniqueID", midi_object_find_by_unique_id);
    reg!("_MIDIObjectGetStringProperty", midi_object_get_cf_property);
    reg!("_MIDIObjectGetDataProperty", midi_object_get_cf_property);
    reg!("_MIDIPortConnectSource", iokit_return_zero);
    reg!("_MIDIPortDispose", iokit_return_zero);
    reg!("_MIDISourceCreate", midi_source_create);
    reg!("_MIDISend", iokit_return_zero);
    reg!("_MIDIReceived", iokit_return_zero);
    reg!("_MIDIPacketListInit", midi_packet_list_init);
    reg!("_MIDIPacketListAdd", midi_packet_list_add);
    reg!("_AudioGetCurrentHostTime", audio_get_current_host_time);
    reg!("_AudioConvertHostTimeToNanos", audio_convert_host_time_to_nanos);
    reg!("_kTISPropertyLocalizedName", &raw const K_MISC_TOKENS[0]);
    reg!("_kTISPropertyUnicodeKeyLayoutData", &raw const K_MISC_TOKENS[1]);
    reg!("_kTISPropertyInputSourceLanguages", &raw const K_MISC_TOKENS[2]);
    reg!("_kCGImagePropertyPixelWidth", &raw const K_MISC_TOKENS[3]);
    reg!("_kCGImagePropertyPixelHeight", &raw const K_MISC_TOKENS[4]);

    // Metal (return NULL from MTLCreateSystemDefaultDevice so Qt uses software/raster path!)
    reg!("_MTLCreateSystemDefaultDevice", iokit_return_null);

    // Additional IOKit / IOPM / IOPS / IOHID / ApplicationServices / DiskArbitration
    reg!("_kIOMainPortDefault", &raw const K_IO_MASTER_PORT_DEFAULT);
    reg!("_IOObjectRetain", iokit_return_zero);
    reg!("_IOPMCopyCPUPowerStatus", iokit_copy_cpu_power_status);
    reg!("_IOPSCopyPowerSourcesInfo", iokit_return_null);
    reg!("_IOPSCopyPowerSourcesList", iokit_return_null);
    reg!("_IOPSGetPowerSourceDescription", iokit_return_null);
    reg!("_IOPSNotificationCreateRunLoopSource", iokit_return_null);
    reg!("_IOServiceOpen", iokit_return_unsupported);
    reg!("_IOServiceAddInterestNotification", iokit_return_unsupported);
    reg!("_IOConnectCallMethod", iokit_return_unsupported);
    reg!("_IOConnectCallStructMethod", iokit_return_unsupported);
    reg!("_IORegistryEntryCreateCFProperties", iokit_registry_entry_create_cf_properties);
    reg!("_IORegistryEntryCreateIterator", iokit_registry_entry_create_iterator);
    reg!("_IORegistryEntryGetName", iokit_registry_entry_get_name);
    reg!("_IORegistryEntryGetParentEntry", iokit_registry_entry_get_parent_entry);
    reg!("_IORegistryEntryGetRegistryEntryID", iokit_registry_entry_get_id);
    reg!("_IORegistryEntryIDMatching", iokit_return_null);
    reg!("_IORegistryEntrySearchCFProperty", iokit_return_null);
    reg!("_IOHIDDeviceCreate", iokit_return_null);
    reg!("_IOHIDElementGetDevice", iokit_return_null);
    reg!("_IOHIDElementGetParent", iokit_return_null);
    reg!("_IOHIDValueGetBytePtr", iokit_return_null);
    reg!("_IOHIDValueGetElement", iokit_return_null);
    reg!("_IOHIDDeviceGetService", iokit_return_zero);
    reg!("_IOHIDElementGetLogicalMin", iokit_return_zero);
    reg!("_IOHIDElementGetLogicalMax", iokit_return_zero);
    reg!("_IOHIDManagerGetTypeID", iokit_return_zero);
    reg!("_IOHIDValueGetIntegerValue", iokit_return_zero);
    reg!("_IOHIDValueGetLength", iokit_return_zero);
    reg!("_IOHIDManagerRegisterInputValueCallback", iokit_noop_void);
    reg!("_GetProcessInformation", appservices_get_process_information);
    reg!("_SetApplicationIsDaemon", iokit_return_zero);
    reg!("_UAZoomEnabled", iokit_return_zero);
    reg!("_DADiskCopyIOMedia", iokit_return_zero);
    reg!("_DASessionCreate", iokit_return_null);
    reg!("_DADiskCreateFromBSDName", iokit_return_null);

    // libpmenergy / libpmsample
    reg!("_pm_energy_impact", pm_energy_impact);
    reg!("_pm_sample_task", iokit_return_zero);

    // CoreAudio
    reg!("_AudioDeviceDuck", iokit_return_zero);
    reg!("_AudioObjectIsPropertySettable", iokit_return_zero);
    reg!("_AudioObjectSetPropertyData", iokit_return_zero);

    // Carbon
    reg!("_DisableSecureEventInput", iokit_return_zero);
    reg!("_EnableSecureEventInput", iokit_return_zero);
    reg!("_GetCurrentKeyModifiers", iokit_return_zero);
    reg!("_KBGetLayoutType", iokit_return_zero);
    reg!("_LMGetKbdLast", iokit_return_zero);
    reg!("_TSMRemoveDocumentProperty", iokit_return_zero);
    reg!("_TSMSetDocumentProperty", iokit_return_zero);
    reg!("_TISCopyCurrentASCIICapableKeyboardLayoutInputSource", tis_copy_current_keyboard);
    reg!("_TISCreateASCIICapableInputSourceList", iokit_return_null);

    // MediaAccessibility
    reg!("_MACaptionAppearanceCopyBackgroundColor", iokit_return_null);
    reg!("_MACaptionAppearanceCopyFontDescriptorForStyle", iokit_return_null);
    reg!("_MACaptionAppearanceCopyForegroundColor", iokit_return_null);
    reg!("_MACaptionAppearanceCopyWindowColor", iokit_return_null);
    reg!("_MACaptionAppearanceGetBackgroundOpacity", iokit_return_zero);
    reg!("_MACaptionAppearanceGetForegroundOpacity", iokit_return_zero);
    reg!("_MACaptionAppearanceGetTextEdgeStyle", iokit_return_zero);
    reg!("_MACaptionAppearanceGetWindowOpacity", iokit_return_zero);
    reg!("_MACaptionAppearanceGetRelativeCharacterSize", ma_caption_get_relative_size);
    reg!("_MACaptionAppearanceGetWindowRoundedCornerRadius", ma_caption_get_float_zero);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn midi_packet_list_and_iopm_activity_work() {
        let mut assertion_id = 0u32;
        assert_eq!(
            iopm_assertion_declare_user_activity(core::ptr::null(), 0, &raw mut assertion_id),
            0
        );
        assert_eq!(assertion_id, 1);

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
