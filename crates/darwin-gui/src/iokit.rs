//! CoreVideo `CVDisplayLink` / monotonic host time, IOKit, IOPM/IOPS power management,
//! IOHID device/manager, DiskArbitration, and `libpmenergy` ABI shims.

use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_void};

// ============================================================================
// CoreVideo DisplayLink & Host Clock
// ============================================================================

pub extern "C" fn cv_display_link_create(
    _display_id: u32,
    out_link: *mut *mut c_void,
) -> c_int {
    if !out_link.is_null() {
        unsafe { *out_link = core::ptr::null_mut() };
    }
    -6660 // kCVReturnError (causes Qt/AppKit to use standard timer fallback)
}

pub extern "C" fn cv_display_link_create_with_active_displays(
    out_link: *mut *mut c_void,
) -> c_int {
    if !out_link.is_null() {
        unsafe { *out_link = core::ptr::null_mut() };
    }
    -6660
}

pub extern "C" fn cv_get_current_host_time() -> u64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    let t0 = START.get_or_init(std::time::Instant::now);
    1_000_000_000_000u64.saturating_add(t0.elapsed().as_nanos() as u64)
}

pub extern "C" fn cv_get_host_clock_frequency() -> f64 {
    1_000_000_000.0
}

pub extern "C" fn cv_get_host_clock_min_delta() -> u32 {
    1
}

pub extern "C" fn cv_buffer_retain(buf: *mut c_void) -> *mut c_void {
    buf
}

pub extern "C" fn cv_buffer_release(_buf: *mut c_void) {}

pub extern "C" fn audio_identity_u64(v: u64) -> u64 {
    v
}

pub extern "C" fn audio_get_current_host_time() -> u64 {
    cv_get_current_host_time()
}

pub extern "C" fn audio_convert_host_time_to_nanos(t: u64) -> u64 {
    t
}

pub extern "C" fn cv_display_link_noop() -> c_int {
    0
}

// ============================================================================
// IOKit / IOPM / IOPS / IOHID
// ============================================================================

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

pub extern "C" fn io_object_is_equal_to(a: u32, b: u32) -> u8 {
    u8::from(a == b)
}

pub extern "C" fn iopm_assertion_create_with_desc(
    _assertion_type: *const c_void,
    _name: *const c_void,
    _details: *const c_void,
    _human_readable: *const c_void,
    _loc_path: *const c_void,
    _timeout: f64,
    _timeout_action: *const c_void,
    assertion_id: *mut u32,
) -> c_int {
    if !assertion_id.is_null() {
        unsafe { *assertion_id = 1 };
    }
    0
}

pub extern "C" fn iopm_copy_assertions_by_process(out_dict: *mut *mut c_void) -> c_int {
    if !out_dict.is_null() {
        unsafe { *out_dict = core::ptr::null_mut() };
    }
    0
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

/// Non-null Mach port name handed out by `IOMasterPort` / `IOMainPort`.
/// Callers (e.g. Blackmagic `BMDUsb_InstallDeviceNotification`) treat a
/// `MACH_PORT_NULL` out-param as failure even when `KERN_SUCCESS` is returned.
pub const IOKIT_MAIN_PORT: u32 = 0x0000_0b03;

/// `kern_return_t IOMasterPort(mach_port_t bootstrap, mach_port_t *masterPort)`
/// (and its macOS 12+ alias `IOMainPort`).
pub extern "C" fn iokit_master_port(_bootstrap: u32, out_port: *mut u32) -> c_int {
    if out_port.is_null() {
        return 0x2c2; // kIOReturnBadArgument
    }
    unsafe { *out_port = IOKIT_MAIN_PORT };
    0 // KERN_SUCCESS
}

/// Opaque, non-null `IONotificationPortRef` so callers that null-check the
/// result continue arming notifications. No devices are ever reported.
#[repr(C)]
struct IoNotificationPort {
    magic: u64,
    _master_port: u32,
}

const IO_NOTIFICATION_PORT_MAGIC: u64 = 0x494f_4e4f_5446_5954; // "IONOTFYT"

pub extern "C" fn iokit_notification_port_create(master_port: u32) -> *mut c_void {
    Box::into_raw(Box::new(IoNotificationPort {
        magic: IO_NOTIFICATION_PORT_MAGIC,
        _master_port: master_port,
    })) as *mut c_void
}

pub extern "C" fn iokit_notification_port_destroy(port: *mut c_void) {
    if port.is_null() {
        return;
    }
    let p = port as *mut IoNotificationPort;
    unsafe {
        if (*p).magic == IO_NOTIFICATION_PORT_MAGIC {
            (*p).magic = 0;
            drop(Box::from_raw(p));
        }
    }
}

/// `IOServiceAddMatchingNotification(notifyPort, type, matching, callback, refCon, *iterator)`:
/// arm successfully with an empty iterator (`IO_OBJECT_NULL`), so `IOIteratorNext` ends at once.
pub extern "C" fn iokit_service_add_matching_notification(
    _notify_port: *mut c_void,
    _notification_type: *const c_char,
    _matching: *const c_void,
    _callback: *const c_void,
    _ref_con: *mut c_void,
    out_iterator: *mut u32,
) -> c_int {
    if !out_iterator.is_null() {
        unsafe { *out_iterator = 0 };
    }
    0
}

/// `IOServiceGetMatchingServices(mainPort, matching, *existing)`: no matching devices.
pub extern "C" fn iokit_service_get_matching_services(
    _main_port: u32,
    _matching: *const c_void,
    out_iterator: *mut u32,
) -> c_int {
    if !out_iterator.is_null() {
        unsafe { *out_iterator = 0 };
    }
    0
}

static K_IMAGEIO_TOKENS: [usize; 2] = [204, 205];

pub fn register_symbols(s: &mut HashMap<&'static str, usize>) {
    macro_rules! reg {
        ($name:expr, $ptr:expr) => {
            s.insert($name, $ptr as *const () as usize);
        };
    }

    // CoreVideo & Host Clock
    reg!("_CVDisplayLinkCreateWithCGDisplay", cv_display_link_create);
    reg!("_CVDisplayLinkCreateWithActiveCGDisplays", cv_display_link_create_with_active_displays);
    reg!("_CVDisplayLinkSetOutputCallback", cv_display_link_noop);
    reg!("_CVDisplayLinkStart", cv_display_link_noop);
    reg!("_CVDisplayLinkStop", cv_display_link_noop);
    reg!("_CVDisplayLinkIsRunning", cv_display_link_noop);
    reg!("_CVDisplayLinkRelease", cv_display_link_noop);
    reg!("_CVDisplayLinkGetCurrentCGDisplay", cv_display_link_noop);
    reg!("_CVGetCurrentHostTime", cv_get_current_host_time);
    reg!("_CVGetHostClockFrequency", cv_get_host_clock_frequency);
    reg!("_CVGetHostClockMinimumTimeDelta", cv_get_host_clock_min_delta);
    reg!("_CVBufferRetain", cv_buffer_retain);
    reg!("_CVBufferRelease", cv_buffer_release);
    reg!("_AudioGetCurrentHostTime", cv_get_current_host_time);
    reg!("_AudioGetHostClockFrequency", cv_get_host_clock_frequency);
    reg!("_AudioConvertNanosToHostTime", audio_identity_u64);
    reg!("_AudioConvertHostTimeToNanos", audio_identity_u64);

    // IOKit / IOPM / IOPS / IOHID / DiskArbitration / ImageIO keys
    reg!("_kIOMasterPortDefault", &raw const K_IO_MASTER_PORT_DEFAULT);
    reg!("_kIOMainPortDefault", &raw const K_IO_MASTER_PORT_DEFAULT);
    reg!("_IOServiceMatching", iokit_return_null);
    reg!("_IOServiceGetMatchingService", iokit_return_zero);
    reg!("_IOServiceGetMatchingServices", iokit_service_get_matching_services);
    reg!("_IOServiceAddMatchingNotification", iokit_service_add_matching_notification);
    reg!("_IOIteratorNext", iokit_return_zero);
    reg!("_IONotificationPortCreate", iokit_notification_port_create);
    reg!("_IONotificationPortDestroy", iokit_notification_port_destroy);
    reg!("_IONotificationPortGetRunLoopSource", iokit_return_null);
    reg!("_IONotificationPortSetDispatchQueue", iokit_noop_void);
    reg!("_IOCreatePlugInInterfaceForService", iokit_return_zero);
    reg!("_IORegistryEntryFromPath", iokit_return_zero);
    reg!("_IORegistryEntryCreateCFProperty", iokit_return_null);
    reg!("_IORegistryEntryCreateCFProperties", iokit_registry_entry_create_cf_properties);
    reg!("_IORegistryEntryCreateIterator", iokit_registry_entry_create_iterator);
    reg!("_IORegistryEntryGetName", iokit_registry_entry_get_name);
    reg!("_IORegistryEntryGetParentEntry", iokit_registry_entry_get_parent_entry);
    reg!("_IORegistryEntryGetRegistryEntryID", iokit_registry_entry_get_id);
    reg!("_IORegistryEntryIDMatching", iokit_return_null);
    reg!("_IORegistryEntrySearchCFProperty", iokit_return_null);
    reg!("_IOObjectRelease", iokit_return_zero);
    reg!("_IOObjectRetain", iokit_return_zero);
    reg!("_IOObjectIsEqualTo", io_object_is_equal_to);
    reg!("_IOMasterPort", iokit_master_port);
    reg!("_IOMainPort", iokit_master_port);
    reg!("_IOAllowPowerChange", iokit_return_zero);
    reg!("_IORegisterForSystemPower", iokit_register_for_system_power);
    reg!("_IODeregisterForSystemPower", iokit_return_zero);
    reg!("_IOServiceClose", iokit_return_zero);
    reg!("_IOServiceOpen", iokit_return_unsupported);
    reg!("_IOServiceAddInterestNotification", iokit_return_unsupported);
    reg!("_IOConnectCallMethod", iokit_return_unsupported);
    reg!("_IOConnectCallStructMethod", iokit_return_unsupported);

    reg!("_IOPMAssertionCreateWithName", iokit_return_zero);
    reg!("_IOPMAssertionRelease", iokit_return_zero);
    reg!("_IOPMAssertionDeclareUserActivity", iopm_assertion_declare_user_activity);
    reg!("_IOPMAssertionCreateWithDescription", iopm_assertion_create_with_desc);
    reg!("_IOPMCopyAssertionsByProcess", iopm_copy_assertions_by_process);
    reg!("_IOPMCopyCPUPowerStatus", iokit_copy_cpu_power_status);
    reg!("_IOPSCopyPowerSourcesInfo", iokit_return_null);
    reg!("_IOPSCopyPowerSourcesList", iokit_return_null);
    reg!("_IOPSGetPowerSourceDescription", iokit_return_null);
    reg!("_IOPSNotificationCreateRunLoopSource", iokit_return_null);

    reg!("_IOHIDDeviceCreate", iokit_return_null);
    reg!("_IOHIDDeviceCopyMatchingElements", iokit_return_null);
    reg!("_IOHIDDeviceGetProperty", iokit_return_null);
    reg!("_IOHIDDeviceGetService", iokit_return_zero);
    reg!("_IOHIDDeviceGetReport", iokit_return_zero);
    reg!("_IOHIDDeviceSetReport", iokit_return_zero);
    reg!("_IOHIDDeviceRegisterInputReportCallback", iokit_noop_void);
    reg!("_IOHIDDeviceOpen", iokit_return_zero);
    reg!("_IOHIDDeviceClose", iokit_return_zero);
    reg!("_IOHIDDeviceScheduleWithRunLoop", iokit_noop_void);
    reg!("_IOHIDDeviceUnscheduleFromRunLoop", iokit_noop_void);
    reg!("_IOHIDElementGetDevice", iokit_return_null);
    reg!("_IOHIDElementGetParent", iokit_return_null);
    reg!("_IOHIDElementGetUsagePage", iokit_return_zero);
    reg!("_IOHIDElementGetUsage", iokit_return_zero);
    reg!("_IOHIDElementGetType", iokit_return_zero);
    reg!("_IOHIDElementGetReportID", iokit_return_zero);
    reg!("_IOHIDElementGetReportSize", iokit_return_zero);
    reg!("_IOHIDElementGetReportCount", iokit_return_zero);
    reg!("_IOHIDElementGetLogicalMin", iokit_return_zero);
    reg!("_IOHIDElementGetLogicalMax", iokit_return_zero);
    reg!("_IOHIDValueGetBytePtr", iokit_return_null);
    reg!("_IOHIDValueGetElement", iokit_return_null);
    reg!("_IOHIDValueGetIntegerValue", iokit_return_zero);
    reg!("_IOHIDValueGetLength", iokit_return_zero);
    reg!("_IOHIDManagerCreate", iokit_return_null);
    reg!("_IOHIDManagerGetTypeID", iokit_return_zero);
    reg!("_IOHIDManagerOpen", iokit_return_zero);
    reg!("_IOHIDManagerClose", iokit_return_zero);
    reg!("_IOHIDManagerSetDeviceMatching", iokit_noop_void);
    reg!("_IOHIDManagerSetDeviceMatchingMultiple", iokit_noop_void);
    reg!("_IOHIDManagerScheduleWithRunLoop", iokit_noop_void);
    reg!("_IOHIDManagerUnscheduleFromRunLoop", iokit_noop_void);
    reg!("_IOHIDManagerRegisterDeviceMatchingCallback", iokit_noop_void);
    reg!("_IOHIDManagerRegisterDeviceRemovalCallback", iokit_noop_void);
    reg!("_IOHIDManagerRegisterInputValueCallback", iokit_noop_void);
    reg!("_IOHIDManagerCopyDevices", iokit_return_null);

    reg!("_kCGImagePropertyPixelWidth", &raw const K_IMAGEIO_TOKENS[0]);
    reg!("_kCGImagePropertyPixelHeight", &raw const K_IMAGEIO_TOKENS[1]);

    // `_MTLCreateSystemDefaultDevice` is registered by `darwin_libs::host_bridges::register_symbols`
    // (returns NULL by default, or a Vulkan-backed MTLDevice when `MACRUN_ENABLE_METAL_VULKAN=1`).

    reg!("_GetProcessInformation", appservices_get_process_information);
    reg!("_SetApplicationIsDaemon", iokit_return_zero);
    reg!("_UAZoomEnabled", iokit_return_zero);
    reg!("_DADiskCopyIOMedia", iokit_return_zero);
    reg!("_DASessionCreate", iokit_return_null);
    reg!("_DADiskCreateFromBSDName", iokit_return_null);

    // libpmenergy / libpmsample
    reg!("_pm_energy_impact", pm_energy_impact);
    reg!("_pm_sample_task", iokit_return_zero);

    // CoreAudio property set stubs (`ExtAudioFile*` & `AudioObjectGet*` live in `darwin_libs::audio`)
    reg!("_AudioDeviceDuck", iokit_return_zero);
    reg!("_AudioObjectIsPropertySettable", iokit_return_zero);
    reg!("_AudioObjectSetPropertyData", iokit_return_zero);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn iokit_master_port_and_usb_notification_arming_succeed() {
        let mut port = 0u32;
        assert_eq!(iokit_master_port(0, &raw mut port), 0);
        assert_ne!(port, 0);
        assert_ne!(iokit_master_port(0, core::ptr::null_mut()), 0);

        let notify = iokit_notification_port_create(port);
        assert!(!notify.is_null());

        let mut iter = 0xdead_beefu32;
        assert_eq!(
            iokit_service_add_matching_notification(
                notify,
                c"IOServiceFirstMatch".as_ptr(),
                core::ptr::null(),
                core::ptr::null(),
                core::ptr::null_mut(),
                &raw mut iter,
            ),
            0
        );
        assert_eq!(iter, 0);

        let mut existing = 0xdead_beefu32;
        assert_eq!(
            iokit_service_get_matching_services(port, core::ptr::null(), &raw mut existing),
            0
        );
        assert_eq!(existing, 0);

        iokit_notification_port_destroy(notify);
        iokit_notification_port_destroy(core::ptr::null_mut());

        let mut assertion_id = 0u32;
        assert_eq!(
            iopm_assertion_declare_user_activity(core::ptr::null(), 0, &raw mut assertion_id),
            0
        );
        assert_eq!(assertion_id, 1);
    }
}
