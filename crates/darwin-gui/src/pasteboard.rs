//! ApplicationServices Pasteboard, Carbon TIS keyboard input, CoreVideo, CoreText, and IOKit shims.

use std::collections::HashMap;
use std::ffi::{c_int, c_void};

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

pub extern "C" fn audio_get_current_host_time() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0)
}

pub extern "C" fn audio_convert_host_time_to_nanos(t: u64) -> u64 {
    t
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
    reg!("_AudioGetCurrentHostTime", audio_get_current_host_time);
    reg!("_AudioConvertHostTimeToNanos", audio_convert_host_time_to_nanos);
    reg!("_kTISPropertyLocalizedName", &raw const K_MISC_TOKENS[0]);
    reg!("_kTISPropertyUnicodeKeyLayoutData", &raw const K_MISC_TOKENS[1]);
    reg!("_kTISPropertyInputSourceLanguages", &raw const K_MISC_TOKENS[2]);
    reg!("_kCGImagePropertyPixelWidth", &raw const K_MISC_TOKENS[3]);
    reg!("_kCGImagePropertyPixelHeight", &raw const K_MISC_TOKENS[4]);

    // Metal (return NULL from MTLCreateSystemDefaultDevice so Qt uses software/raster path!)
    reg!("_MTLCreateSystemDefaultDevice", iokit_return_null);
}
