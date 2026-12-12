//! ApplicationServices Pasteboard, Carbon TIS keyboard input, CoreVideo, CoreText, and IOKit shims.

use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_void};
use std::sync::{Mutex, OnceLock};

use crate::coregraphics::{
    CGRect, cg_context_fill_rect, cg_context_restore_gstate, cg_context_save_gstate,
    cg_context_set_rgb_fill_color, is_valid_bitmap_ctx,
};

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

pub extern "C" fn pasteboard_get_item_flavor_flags(
    pb: *mut c_void,
    _item_id: *const c_void,
    _flavor_type: *const c_void,
    out_flags: *mut u32,
) -> c_int {
    if !out_flags.is_null() {
        unsafe { *out_flags = 0 };
    }
    if pb.is_null() {
        return -50; // paramErr
    }
    -25130 // badPasteboardFlavorErr
}

// ============================================================================
// IconServices (`IconRef` slab + `PlotIconRefInContext`)
// ============================================================================

#[derive(Debug, Clone, Copy)]
struct IconRefObj {
    creator: u32,
    icon_type: u32,
    refs: usize,
}

static ICON_REFS: OnceLock<Mutex<HashMap<usize, IconRefObj>>> = OnceLock::new();

fn icon_refs() -> &'static Mutex<HashMap<usize, IconRefObj>> {
    ICON_REFS.get_or_init(|| Mutex::new(HashMap::new()))
}

pub fn lookup_icon_ref(icon_ref: *const c_void) -> Option<(u32, u32)> {
    if icon_ref.is_null() {
        return None;
    }
    icon_refs()
        .lock()
        .unwrap()
        .get(&(icon_ref as usize))
        .map(|obj| (obj.creator, obj.icon_type))
}

pub extern "C" fn get_icon_ref(
    _v_ref_num: i16,
    creator: u32,
    icon_type: u32,
    the_icon_ref: *mut *mut c_void,
) -> c_int {
    if the_icon_ref.is_null() {
        return -50; // paramErr
    }
    let handle = Box::into_raw(Box::new(0x4943_4f4e_5245_465fu64)) as *mut c_void;
    icon_refs().lock().unwrap().insert(
        handle as usize,
        IconRefObj {
            creator,
            icon_type,
            refs: 1,
        },
    );
    unsafe { *the_icon_ref = handle };
    0 // noErr
}

pub extern "C" fn acquire_icon_ref(icon_ref: *mut c_void) -> c_int {
    if icon_ref.is_null() {
        return -50;
    }
    let mut guard = icon_refs().lock().unwrap();
    if let Some(obj) = guard.get_mut(&(icon_ref as usize)) {
        obj.refs = obj.refs.saturating_add(1);
        0
    } else {
        -2580 // invalidIconRefErr
    }
}

pub extern "C" fn release_icon_ref(icon_ref: *mut c_void) -> c_int {
    if icon_ref.is_null() {
        return -50;
    }
    let mut guard = icon_refs().lock().unwrap();
    let key = icon_ref as usize;
    let should_free = if let Some(obj) = guard.get_mut(&key) {
        if obj.refs > 1 {
            obj.refs -= 1;
            false
        } else {
            guard.remove(&key);
            true
        }
    } else {
        return -2580; // invalidIconRefErr
    };
    drop(guard);
    if should_free {
        unsafe { drop(Box::from_raw(icon_ref as *mut u64)) };
    }
    0
}

pub extern "C" fn plot_icon_ref_in_context(
    ctx: *mut c_void,
    rect: *const CGRect,
    _align: i16,
    _transform: i16,
    _label_color: *const c_void,
    _flags: u32,
    icon_ref: *const c_void,
) -> c_int {
    if rect.is_null() || icon_ref.is_null() {
        return -50; // paramErr
    }
    let Some((_creator, icon_type)) = lookup_icon_ref(icon_ref) else {
        return -2580; // invalidIconRefErr
    };
    if is_valid_bitmap_ctx(ctx) {
        let r = unsafe { *rect };
        if r.size.width.is_finite()
            && r.size.height.is_finite()
            && r.size.width > 0.0
            && r.size.height > 0.0
        {
            cg_context_save_gstate(ctx);
            let tint = ((icon_type & 0xff) as f64) / 255.0 * 0.25 + 0.45;
            cg_context_set_rgb_fill_color(ctx, tint * 0.7, tint * 0.8, tint, 0.85);
            let inset_x = (r.size.width * 0.125).min(4.0);
            let inset_y = (r.size.height * 0.125).min(4.0);
            let inner = CGRect {
                origin: crate::coregraphics::CGPoint {
                    x: r.origin.x + inset_x,
                    y: r.origin.y + inset_y,
                },
                size: crate::coregraphics::CGSize {
                    width: (r.size.width - 2.0 * inset_x).max(1.0),
                    height: (r.size.height - 2.0 * inset_y).max(1.0),
                },
            };
            cg_context_fill_rect(ctx, inner);
            cg_context_restore_gstate(ctx);
        }
    }
    0 // noErr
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

static NEXT_MIDI_HANDLE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(100);

pub extern "C" fn midi_client_create(
    _name: *const c_void,
    _notify_proc: *const c_void,
    _notify_ref_con: *mut c_void,
    out_client: *mut u32,
) -> i32 {
    if !out_client.is_null() {
        unsafe { *out_client = NEXT_MIDI_HANDLE.fetch_add(1, std::sync::atomic::Ordering::Relaxed) };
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
        unsafe { *out_port = NEXT_MIDI_HANDLE.fetch_add(1, std::sync::atomic::Ordering::Relaxed) };
    }
    0
}

pub extern "C" fn midi_source_create(
    _client: u32,
    _name: *const c_void,
    out_src: *mut u32,
) -> i32 {
    if !out_src.is_null() {
        unsafe { *out_src = NEXT_MIDI_HANDLE.fetch_add(1, std::sync::atomic::Ordering::Relaxed) };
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

static K_MISC_TOKENS: [usize; 8] = [201, 202, 203, 204, 205, 206, 207, 208];

extern "C" fn audio_object_get_property_data_size(
    _object_id: u32,
    _address: *const c_void,
    _qual_size: u32,
    _qual_data: *const c_void,
    out_data_size: *mut u32,
) -> i32 {
    if !out_data_size.is_null() {
        unsafe { *out_data_size = 0 };
    }
    0
}

extern "C" fn audio_object_get_property_data(
    _object_id: u32,
    _address: *const c_void,
    _qual_size: u32,
    _qual_data: *const c_void,
    io_data_size: *mut u32,
    out_data: *mut c_void,
) -> i32 {
    if !io_data_size.is_null() {
        let sz = unsafe { *io_data_size } as usize;
        if !out_data.is_null() && sz > 0 && sz <= 4096 {
            unsafe { core::ptr::write_bytes(out_data as *mut u8, 0, sz) };
        }
        unsafe { *io_data_size = 0 };
    }
    0
}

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
    reg!("_PasteboardCopyPasteLocation", pasteboard_put_item_flavor);
    reg!("_PasteboardResolvePromises", pasteboard_put_item_flavor);
    reg!("_PasteboardCopyItemFlavorFlags", pasteboard_put_item_flavor);
    reg!("_PasteboardGetItemFlavorFlags", pasteboard_get_item_flavor_flags);

    // IconServices
    reg!("_GetIconRef", get_icon_ref);
    reg!("_AcquireIconRef", acquire_icon_ref);
    reg!("_ReleaseIconRef", release_icon_ref);
    reg!("_PlotIconRefInContext", plot_icon_ref_in_context);

    // Carbon TIS
    reg!("_LMGetKbdType", lm_get_kbd_type);
    reg!("_TISCopyCurrentKeyboardInputSource", tis_copy_current_keyboard);
    reg!("_TISCopyCurrentKeyboardLayoutInputSource", tis_copy_current_keyboard);
    reg!("_TISCopyInputMethodKeyboardLayoutOverride", iokit_return_null);
    reg!("_TISGetInputSourceProperty", tis_get_input_source_property);

    // CoreVideo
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

    // IOKit / IOHID / CoreMIDI / CoreAudio / Carbon / ImageIO basics
    reg!("_kIOMasterPortDefault", &raw const K_IO_MASTER_PORT_DEFAULT);
    reg!("_IOServiceMatching", iokit_return_null);
    reg!("_IOServiceGetMatchingService", iokit_return_zero);
    reg!("_IOServiceGetMatchingServices", iokit_service_get_matching_services);
    reg!("_IOServiceAddMatchingNotification", iokit_service_add_matching_notification);
    reg!("_IOIteratorNext", iokit_return_zero);
    reg!("_IONotificationPortCreate", iokit_notification_port_create);
    reg!("_IONotificationPortDestroy", iokit_notification_port_destroy);
    reg!("_IONotificationPortGetRunLoopSource", iokit_return_null);
    reg!("_IOCreatePlugInInterfaceForService", iokit_return_zero);
    reg!("_IORegistryEntryFromPath", iokit_return_zero);
    reg!("_IORegistryEntryCreateCFProperty", iokit_return_null);
    reg!("_IOObjectRelease", iokit_return_zero);
    reg!("_IOMasterPort", iokit_master_port);
    reg!("_IOMainPort", iokit_master_port);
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
    reg!("_AudioObjectGetPropertyData", audio_object_get_property_data);
    reg!("_AudioObjectGetPropertyDataSize", audio_object_get_property_data_size);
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
    reg!("_MIDIClientCreate", midi_client_create);
    reg!("_MIDIClientDispose", iokit_return_zero);
    reg!("_MIDIInputPortCreate", midi_input_port_create);
    reg!("_MIDIOutputPortCreate", midi_source_create);
    reg!("_MIDIDestinationCreate", midi_input_port_create);
    reg!("_MIDIEndpointDispose", iokit_return_zero);
    reg!("_MIDIGetNumberOfSources", iokit_return_zero);
    reg!("_MIDIGetNumberOfDestinations", iokit_return_zero);
    reg!("_MIDIGetNumberOfDevices", iokit_return_zero);
    reg!("_MIDIGetNumberOfExternalDevices", iokit_return_zero);
    reg!("_MIDIDeviceGetNumberOfEntities", iokit_return_zero);
    reg!("_MIDIDeviceGetEntity", midi_get_endpoint);
    reg!("_MIDIEntityGetNumberOfSources", iokit_return_zero);
    reg!("_MIDIEntityGetNumberOfDestinations", iokit_return_zero);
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
    reg!("_MIDIObjectSetIntegerProperty", iokit_return_zero);
    reg!("_MIDIObjectSetStringProperty", iokit_return_zero);
    reg!("_MIDIPortConnectSource", iokit_return_zero);
    reg!("_MIDIPortDisconnectSource", iokit_return_zero);
    reg!("_MIDIPortDispose", iokit_return_zero);
    reg!("_MIDISourceCreate", midi_source_create);
    reg!("_MIDISend", iokit_return_zero);
    reg!("_MIDISendSysex", iokit_return_zero);
    reg!("_MIDIFlushOutput", iokit_return_zero);
    reg!("_MIDIReceived", iokit_return_zero);
    reg!("_MIDIPacketListInit", midi_packet_list_init);
    reg!("_MIDIPacketListAdd", midi_packet_list_add);
    reg!("_IOObjectIsEqualTo", io_object_is_equal_to);
    reg!("_IOPMAssertionCreateWithDescription", iopm_assertion_create_with_desc);
    reg!("_IOPMCopyAssertionsByProcess", iopm_copy_assertions_by_process);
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
    fn iokit_master_port_and_usb_notification_arming_succeed() {
        // IOMasterPort must hand back a non-null port (BMDUsb treats MACH_PORT_NULL as failure).
        let mut port = 0u32;
        assert_eq!(iokit_master_port(0, &raw mut port), 0);
        assert_ne!(port, 0);
        assert_ne!(iokit_master_port(0, core::ptr::null_mut()), 0);

        // IONotificationPortCreate returns a non-null handle that can be destroyed safely.
        let notify = iokit_notification_port_create(port);
        assert!(!notify.is_null());

        // Arming a matching notification succeeds with an empty iterator.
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
    }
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

    #[test]
    fn icon_ref_slab_plot_and_pasteboard_flags_work() {
        let mut icon: *mut c_void = core::ptr::null_mut();
        assert_eq!(get_icon_ref(0, 0x4150_504c, 0x6765_6e72, &raw mut icon), 0);
        assert!(!icon.is_null());
        assert_eq!(lookup_icon_ref(icon), Some((0x4150_504c, 0x6765_6e72)));

        assert_eq!(acquire_icon_ref(icon), 0);
        assert_eq!(release_icon_ref(icon), 0);
        // Still alive with refcount 1 after first release
        assert!(lookup_icon_ref(icon).is_some());

        let ctx = crate::coregraphics::cg_bitmap_context_create(
            core::ptr::null_mut(),
            32,
            32,
            8,
            0,
            core::ptr::null(),
            0,
        );
        let rect = CGRect {
            origin: crate::coregraphics::CGPoint { x: 0.0, y: 0.0 },
            size: crate::coregraphics::CGSize {
                width: 32.0,
                height: 32.0,
            },
        };
        assert_eq!(
            plot_icon_ref_in_context(ctx, &raw const rect, 0, 0, core::ptr::null(), 0, icon),
            0
        );
        let data = crate::coregraphics::cg_bitmap_context_get_data(ctx) as *const u8;
        let pixels = unsafe { core::slice::from_raw_parts(data, 32 * 32 * 4) };
        assert!(pixels.iter().any(|&b| b != 0));
        // Safely no-ops on null ctx
        assert_eq!(
            plot_icon_ref_in_context(
                core::ptr::null_mut(),
                &raw const rect,
                0,
                0,
                core::ptr::null(),
                0,
                icon,
            ),
            0
        );
        crate::coregraphics::cg_context_release(ctx);

        assert_eq!(release_icon_ref(icon), 0);
        assert!(lookup_icon_ref(icon).is_none());
        assert_ne!(release_icon_ref(icon), 0);

        let mut pb: *mut c_void = core::ptr::null_mut();
        assert_eq!(pasteboard_create(core::ptr::null(), &raw mut pb), 0);
        let mut flags = 0xdead_beefu32;
        assert_eq!(
            pasteboard_get_item_flavor_flags(pb, core::ptr::null(), core::ptr::null(), &raw mut flags),
            -25130
        );
        assert_eq!(flags, 0);
    }
}
