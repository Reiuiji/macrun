//! CoreVideo `CVDisplayLink` / monotonic host time, IOKit, IOPM/IOPS power management,
//! IOHID device/manager, DiskArbitration, and `libpmenergy` ABI shims.

use std::collections::HashMap;
use std::ffi::{CStr, c_char, c_int, c_void};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};
use std::sync::{Arc, LazyLock, Mutex, OnceLock};
use std::time::Duration;

// ============================================================================
// CoreVideo DisplayLink & Host Clock (Verified against Xcode 27.2 CVDisplayLink.h / CVBase.h)
// ============================================================================

static GUEST_THREAD_INIT: OnceLock<fn()> = OnceLock::new();

#[derive(Clone, Copy)]
pub struct IoKitCfBridge {
    pub create_matching_dict: fn(&str) -> *mut c_void,
    pub create_entry_id_dict: fn(u64) -> *mut c_void,
}

static IOKIT_CF_BRIDGE: OnceLock<IoKitCfBridge> = OnceLock::new();

pub fn set_iokit_cf_bridge(bridge: IoKitCfBridge) {
    let _ = IOKIT_CF_BRIDGE.set(bridge);
}

/// `IOServiceMatching(const char *name)`: returns a mutable CFDictionary with
/// `{"IOProviderClass": name}` so callers (e.g. `BMDUsb_InstallDeviceNotification`)
/// receive a valid matching dictionary.
pub extern "C" fn iokit_service_matching(name: *const c_char) -> *mut c_void {
    if name.is_null() {
        return core::ptr::null_mut();
    }
    let Ok(s) = unsafe { CStr::from_ptr(name) }.to_str() else {
        return core::ptr::null_mut();
    };
    IOKIT_CF_BRIDGE
        .get()
        .map(|b| (b.create_matching_dict)(s))
        .unwrap_or(core::ptr::null_mut())
}

/// `IORegistryEntryIDMatching(uint64_t entryID)`: returns a mutable CFDictionary with
/// `{"IORegistryEntryID": entryID}`.
pub extern "C" fn iokit_registry_entry_id_matching(entry_id: u64) -> *mut c_void {
    IOKIT_CF_BRIDGE
        .get()
        .map(|b| (b.create_entry_id_dict)(entry_id))
        .unwrap_or(core::ptr::null_mut())
}

/// Register a callback (such as `darwin_libs::init_thread_tsd`) executed once at the
/// start of any `CVDisplayLink` worker thread before invoking guest Mach-O code.
pub fn set_guest_thread_init_hook(hook: fn()) {
    let _ = GUEST_THREAD_INIT.set(hook);
}

pub(crate) fn run_guest_thread_init_hook() {
    if let Some(hook) = GUEST_THREAD_INIT.get() {
        hook();
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct CVTime {
    pub time_value: i64,
    pub time_scale: i32,
    pub flags: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct CVSMPTETime {
    pub subframes: i16,
    pub subframe_divisor: i16,
    pub counter: u32,
    pub type_: u32,
    pub flags: u32,
    pub hours: i16,
    pub minutes: i16,
    pub seconds: i16,
    pub frames: i16,
}

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct CVTimeStamp {
    pub version: u32,
    pub video_time_scale: i32,
    pub video_time: i64,
    pub host_time: u64,
    pub rate_scalar: f64,
    pub video_refresh_period: i64,
    pub smpte_time: CVSMPTETime,
    pub flags: u64,
    pub reserved: u64,
}

pub type CVDisplayLinkOutputCallback = extern "C" fn(
    display_link: *mut c_void,
    in_now: *const CVTimeStamp,
    in_output_time: *const CVTimeStamp,
    flags_in: u64,
    flags_out: *mut u64,
    user_info: *mut c_void,
) -> c_int;

const K_CV_RETURN_SUCCESS: c_int = 0;
const K_CV_RETURN_INVALID_ARGUMENT: c_int = -6661;
const K_CV_RETURN_DISPLAY_LINK_CALLBACKS_NOT_SET: c_int = -6673;
const K_CV_TIMESTAMP_VIDEO_HOST_RATE_PERIOD_VALID: u64 = (1 << 0) | (1 << 1) | (1 << 3) | (1 << 4);

struct DisplayLinkState {
    display_id: AtomicU32,
    running: AtomicBool,
    refs: AtomicUsize,
    callback: Mutex<Option<(CVDisplayLinkOutputCallback, usize)>>,
    block_handler: AtomicUsize,
    worker: Mutex<Option<std::thread::JoinHandle<()>>>,
}

static DISPLAY_LINKS: LazyLock<Mutex<HashMap<usize, Arc<DisplayLinkState>>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_DISPLAY_LINK_ID: AtomicUsize = AtomicUsize::new(0x4356_444c_0001);

fn alloc_display_link(display_id: u32) -> *mut c_void {
    let handle = NEXT_DISPLAY_LINK_ID.fetch_add(8, Ordering::Relaxed);
    let st = Arc::new(DisplayLinkState {
        display_id: AtomicU32::new(display_id),
        running: AtomicBool::new(false),
        refs: AtomicUsize::new(1),
        callback: Mutex::new(None),
        block_handler: AtomicUsize::new(0),
        worker: Mutex::new(None),
    });
    DISPLAY_LINKS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(handle, st);
    handle as *mut c_void
}

fn get_display_link(link: *mut c_void) -> Option<Arc<DisplayLinkState>> {
    if link.is_null() {
        return None;
    }
    DISPLAY_LINKS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&(link as usize))
        .cloned()
}

pub extern "C" fn cv_display_link_get_type_id() -> usize {
    0x4356_444c
}

pub extern "C" fn cv_display_link_create(
    display_id: u32,
    out_link: *mut *mut c_void,
) -> c_int {
    if out_link.is_null() {
        return K_CV_RETURN_INVALID_ARGUMENT;
    }
    unsafe { *out_link = alloc_display_link(display_id) };
    K_CV_RETURN_SUCCESS
}

pub extern "C" fn cv_display_link_create_with_cg_displays(
    displays: *const u32,
    count: isize,
    out_link: *mut *mut c_void,
) -> c_int {
    if out_link.is_null() {
        return K_CV_RETURN_INVALID_ARGUMENT;
    }
    let id = if !displays.is_null() && count > 0 {
        unsafe { *displays }
    } else {
        1
    };
    unsafe { *out_link = alloc_display_link(id) };
    K_CV_RETURN_SUCCESS
}

pub extern "C" fn cv_display_link_create_with_opengl_mask(
    _mask: u32,
    out_link: *mut *mut c_void,
) -> c_int {
    cv_display_link_create(1, out_link)
}

pub extern "C" fn cv_display_link_create_with_active_displays(
    out_link: *mut *mut c_void,
) -> c_int {
    cv_display_link_create(1, out_link)
}

pub extern "C" fn cv_display_link_set_current_cg_display(
    link: *mut c_void,
    display_id: u32,
) -> c_int {
    let Some(st) = get_display_link(link) else {
        return K_CV_RETURN_INVALID_ARGUMENT;
    };
    st.display_id.store(display_id, Ordering::Relaxed);
    K_CV_RETURN_SUCCESS
}

pub extern "C" fn cv_display_link_set_current_cg_display_from_opengl(
    link: *mut c_void,
    _cgl_ctx: *mut c_void,
    _cgl_pf: *mut c_void,
) -> c_int {
    if get_display_link(link).is_none() {
        return K_CV_RETURN_INVALID_ARGUMENT;
    }
    K_CV_RETURN_SUCCESS
}

pub extern "C" fn cv_display_link_get_current_cg_display(link: *mut c_void) -> u32 {
    get_display_link(link)
        .map(|s| s.display_id.load(Ordering::Relaxed))
        .unwrap_or(1)
}

pub extern "C" fn cv_display_link_set_output_callback(
    link: *mut c_void,
    callback: Option<CVDisplayLinkOutputCallback>,
    user_info: *mut c_void,
) -> c_int {
    let Some(st) = get_display_link(link) else {
        return K_CV_RETURN_INVALID_ARGUMENT;
    };
    st.block_handler.store(0, Ordering::Release);
    *st.callback.lock().unwrap_or_else(|e| e.into_inner()) =
        callback.map(|cb| (cb, user_info as usize));
    K_CV_RETURN_SUCCESS
}

pub extern "C" fn cv_display_link_set_output_handler(
    link: *mut c_void,
    handler_block: *mut c_void,
) -> c_int {
    let Some(st) = get_display_link(link) else {
        return K_CV_RETURN_INVALID_ARGUMENT;
    };
    if handler_block.is_null() {
        return K_CV_RETURN_INVALID_ARGUMENT;
    }
    *st.callback.lock().unwrap_or_else(|e| e.into_inner()) = None;
    st.block_handler
        .store(handler_block as usize, Ordering::Release);
    K_CV_RETURN_SUCCESS
}

fn display_refresh_hz(display_id: u32) -> f64 {
    if cfg!(test) {
        return 60.0;
    }
    let list = crate::x11_backend::list_displays();
    list.iter()
        .find(|d| d.display_id == display_id)
        .or_else(|| list.first())
        .map(|d| d.refresh_hz)
        .filter(|hz| hz.is_finite() && *hz > 1.0)
        .unwrap_or(60.0)
        .clamp(24.0, 240.0)
}

pub extern "C" fn cv_display_link_start(link: *mut c_void) -> c_int {
    let Some(st) = get_display_link(link) else {
        return K_CV_RETURN_INVALID_ARGUMENT;
    };
    let has_cb = st
        .callback
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_some()
        || st.block_handler.load(Ordering::Acquire) != 0;
    if !has_cb {
        return K_CV_RETURN_DISPLAY_LINK_CALLBACKS_NOT_SET;
    }
    if st.running.swap(true, Ordering::AcqRel) {
        return K_CV_RETURN_SUCCESS;
    }
    let link_addr = link as usize;
    let st_thread = Arc::clone(&st);
    let handle = std::thread::Builder::new()
        .name("cv-display-link".into())
        .spawn(move || {
            if let Some(init) = GUEST_THREAD_INIT.get() {
                init();
            }
            const SCALE: i32 = 60_000;
            let hz = display_refresh_hz(st_thread.display_id.load(Ordering::Relaxed));
            let period_ticks = (SCALE as f64 / hz).round().max(1.0) as i64;
            let period_ns = (1_000_000_000.0 / hz).round().max(1_000_000.0) as u64;
            let mut next_tick = std::time::Instant::now();
            while st_thread.running.load(Ordering::Acquire) {
                let now_ns = cv_get_current_host_time();
                let video_ticks = ((now_ns as u128 * SCALE as u128) / 1_000_000_000u128) as i64;
                let in_now = CVTimeStamp {
                    version: 0,
                    video_time_scale: SCALE,
                    video_time: video_ticks,
                    host_time: now_ns,
                    rate_scalar: 1.0,
                    video_refresh_period: period_ticks,
                    smpte_time: CVSMPTETime::default(),
                    flags: K_CV_TIMESTAMP_VIDEO_HOST_RATE_PERIOD_VALID,
                    reserved: 0,
                };
                let in_out = CVTimeStamp {
                    video_time: video_ticks + period_ticks,
                    host_time: now_ns.saturating_add(period_ns),
                    ..in_now
                };
                let mut flags_out: u64 = 0;
                let cb_opt = *st_thread
                    .callback
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());
                if let Some((cb, uinfo)) = cb_opt {
                    let _ = cb(
                        link_addr as *mut c_void,
                        &raw const in_now,
                        &raw const in_out,
                        0,
                        &raw mut flags_out,
                        uinfo as *mut c_void,
                    );
                } else {
                    let blk = st_thread.block_handler.load(Ordering::Acquire);
                    if blk >= 0x10000 {
                        let invoke = unsafe { *((blk + 16) as *const usize) };
                        if invoke != 0 {
                            let f: extern "C" fn(
                                *mut c_void,
                                *mut c_void,
                                *const CVTimeStamp,
                                *const CVTimeStamp,
                                u64,
                                *mut u64,
                            ) -> c_int = unsafe { core::mem::transmute(invoke) };
                            let _ = f(
                                blk as *mut c_void,
                                link_addr as *mut c_void,
                                &raw const in_now,
                                &raw const in_out,
                                0,
                                &raw mut flags_out,
                            );
                        }
                    }
                }
                next_tick += Duration::from_nanos(period_ns);
                let now_inst = std::time::Instant::now();
                if next_tick > now_inst {
                    std::thread::sleep(next_tick - now_inst);
                } else {
                    next_tick = now_inst;
                }
            }
        })
        .ok();
    *st.worker.lock().unwrap_or_else(|e| e.into_inner()) = handle;
    K_CV_RETURN_SUCCESS
}

pub extern "C" fn cv_display_link_stop(link: *mut c_void) -> c_int {
    let Some(st) = get_display_link(link) else {
        return K_CV_RETURN_INVALID_ARGUMENT;
    };
    st.running.store(false, Ordering::Release);
    if let Some(jh) = st.worker.lock().unwrap_or_else(|e| e.into_inner()).take() {
        if jh.thread().id() != std::thread::current().id() {
            let _ = jh.join();
        }
    }
    K_CV_RETURN_SUCCESS
}

pub extern "C" fn cv_display_link_is_running(link: *mut c_void) -> u8 {
    get_display_link(link)
        .map(|s| u8::from(s.running.load(Ordering::Acquire)))
        .unwrap_or(0)
}

pub extern "C" fn cv_display_link_retain(link: *mut c_void) -> *mut c_void {
    if let Some(st) = get_display_link(link) {
        st.refs.fetch_add(1, Ordering::Relaxed);
    }
    link
}

pub extern "C" fn cv_display_link_release(link: *mut c_void) {
    let Some(st) = get_display_link(link) else {
        return;
    };
    if st.refs.fetch_sub(1, Ordering::AcqRel) == 1 {
        let _ = cv_display_link_stop(link);
        DISPLAY_LINKS
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(&(link as usize));
    }
}

pub extern "C" fn cv_display_link_get_nominal_refresh_period(link: *mut c_void) -> CVTime {
    let did = get_display_link(link)
        .map(|s| s.display_id.load(Ordering::Relaxed))
        .unwrap_or(1);
    let hz = display_refresh_hz(did);
    CVTime {
        time_value: (60_000.0 / hz).round().max(1.0) as i64,
        time_scale: 60_000,
        flags: 0,
    }
}

pub extern "C" fn cv_display_link_get_output_latency(link: *mut c_void) -> CVTime {
    cv_display_link_get_nominal_refresh_period(link)
}

pub extern "C" fn cv_display_link_get_actual_refresh_period(link: *mut c_void) -> f64 {
    if cv_display_link_is_running(link) != 0 {
        let did = get_display_link(link)
            .map(|s| s.display_id.load(Ordering::Relaxed))
            .unwrap_or(1);
        1.0 / display_refresh_hz(did)
    } else {
        0.0
    }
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
    reg!("_CVDisplayLinkGetTypeID", cv_display_link_get_type_id);
    reg!("_CVDisplayLinkCreateWithCGDisplay", cv_display_link_create);
    reg!("_CVDisplayLinkCreateWithCGDisplays", cv_display_link_create_with_cg_displays);
    reg!("_CVDisplayLinkCreateWithOpenGLDisplayMask", cv_display_link_create_with_opengl_mask);
    reg!("_CVDisplayLinkCreateWithActiveCGDisplays", cv_display_link_create_with_active_displays);
    reg!("_CVDisplayLinkSetCurrentCGDisplay", cv_display_link_set_current_cg_display);
    reg!(
        "_CVDisplayLinkSetCurrentCGDisplayFromOpenGLContext",
        cv_display_link_set_current_cg_display_from_opengl
    );
    reg!("_CVDisplayLinkGetCurrentCGDisplay", cv_display_link_get_current_cg_display);
    reg!("_CVDisplayLinkSetOutputCallback", cv_display_link_set_output_callback);
    reg!("_CVDisplayLinkSetOutputHandler", cv_display_link_set_output_handler);
    reg!("_CVDisplayLinkStart", cv_display_link_start);
    reg!("_CVDisplayLinkStop", cv_display_link_stop);
    reg!("_CVDisplayLinkIsRunning", cv_display_link_is_running);
    reg!("_CVDisplayLinkRetain", cv_display_link_retain);
    reg!("_CVDisplayLinkRelease", cv_display_link_release);
    reg!(
        "_CVDisplayLinkGetNominalOutputVideoRefreshPeriod",
        cv_display_link_get_nominal_refresh_period
    );
    reg!("_CVDisplayLinkGetOutputVideoLatency", cv_display_link_get_output_latency);
    reg!(
        "_CVDisplayLinkGetActualOutputVideoRefreshPeriod",
        cv_display_link_get_actual_refresh_period
    );
    reg!("_CVGetCurrentHostTime", cv_get_current_host_time);
    reg!("_CVGetHostClockFrequency", cv_get_host_clock_frequency);
    reg!("_CVGetHostClockMinimumTimeDelta", cv_get_host_clock_min_delta);
    reg!("_AudioGetCurrentHostTime", cv_get_current_host_time);
    reg!("_AudioGetHostClockFrequency", cv_get_host_clock_frequency);
    reg!("_AudioConvertNanosToHostTime", audio_identity_u64);
    reg!("_AudioConvertHostTimeToNanos", audio_identity_u64);

    // IOKit / IOPM / IOPS / IOHID / DiskArbitration / ImageIO keys
    reg!("_kIOMasterPortDefault", &raw const K_IO_MASTER_PORT_DEFAULT);
    reg!("_kIOMainPortDefault", &raw const K_IO_MASTER_PORT_DEFAULT);
    reg!("_IOServiceMatching", iokit_service_matching);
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
    reg!("_IORegistryEntryIDMatching", iokit_registry_entry_id_matching);
    s.entry("_IORegistryEntrySearchCFProperty")
        .or_insert(iokit_return_null as *const () as usize);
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
    // `_DASessionCreate` is provided by `darwin_libs::frameworks::net_sec_real`.
    reg!("_DADiskCreateFromBSDName", iokit_return_null);

    // libpmenergy / libpmsample
    reg!("_pm_energy_impact", pm_energy_impact);
    reg!("_pm_sample_task", iokit_return_zero);

    // CoreAudio property set stubs (`ExtAudioFile*` & `AudioObject*` live in `darwin_libs::audio`)
    reg!("_AudioDeviceDuck", iokit_return_zero);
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

    #[test]
    fn cv_display_link_lifecycle_and_60hz_callback_ticks() {
        assert_eq!(core::mem::size_of::<CVTime>(), 16);
        assert_eq!(core::mem::size_of::<CVSMPTETime>(), 24);
        assert_eq!(core::mem::size_of::<CVTimeStamp>(), 80);

        static TICKS: AtomicUsize = AtomicUsize::new(0);
        extern "C" fn on_tick(
            _link: *mut c_void,
            in_now: *const CVTimeStamp,
            in_out: *const CVTimeStamp,
            _flags_in: u64,
            _flags_out: *mut u64,
            user_info: *mut c_void,
        ) -> c_int {
            let now = unsafe { &*in_now };
            let out = unsafe { &*in_out };
            assert_eq!(now.video_time_scale, 60_000);
            assert!(out.host_time > now.host_time);
            assert_eq!(user_info as usize, 0xbeef);
            TICKS.fetch_add(1, Ordering::AcqRel);
            0
        }

        let mut link: *mut c_void = core::ptr::null_mut();
        assert_eq!(cv_display_link_create_with_active_displays(&raw mut link), 0);
        assert!(!link.is_null());
        // Cannot start before callback is set
        assert_eq!(cv_display_link_start(link), -6673);
        assert_eq!(
            cv_display_link_set_output_callback(link, Some(on_tick), 0xbeef as *mut c_void),
            0
        );
        TICKS.store(0, Ordering::Release);
        assert_eq!(cv_display_link_start(link), 0);
        assert_eq!(cv_display_link_is_running(link), 1);

        let deadline = std::time::Instant::now() + Duration::from_millis(250);
        while TICKS.load(Ordering::Acquire) < 2 && std::time::Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(TICKS.load(Ordering::Acquire) >= 2);
        assert_eq!(cv_display_link_stop(link), 0);
        assert_eq!(cv_display_link_is_running(link), 0);
        cv_display_link_release(link);
    }
}
