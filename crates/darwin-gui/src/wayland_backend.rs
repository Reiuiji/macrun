//! Dynamic `libwayland-client.so.0` + `libwayland-egl.so.1` + `libxkbcommon.so.0`
//! display & windowing backend.
//!
//! Loads Wayland and XKB libraries lazily via `dlopen` so headless or X11-only
//! environments degrade gracefully without requiring a Wayland compositor.

use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::x11_backend::X11Event;

#[link(name = "dl")]
unsafe extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

unsafe extern "C" {
    fn close(fd: c_int) -> c_int;
    fn ftruncate(fd: c_int, length: i64) -> c_int;
    fn mmap(
        addr: *mut c_void,
        length: usize,
        prot: c_int,
        flags: c_int,
        fd: c_int,
        offset: i64,
    ) -> *mut c_void;
    fn munmap(addr: *mut c_void, length: usize) -> c_int;
    fn poll(fds: *mut PollFd, nfds: usize, timeout: c_int) -> c_int;
    fn syscall(num: isize, ...) -> isize;
    fn unlink(path: *const c_char) -> c_int;
    fn open(path: *const c_char, oflag: c_int, ...) -> c_int;
    fn getpid() -> c_int;
}

#[repr(C)]
struct PollFd {
    fd: c_int,
    events: i16,
    revents: i16,
}

const POLLIN: i16 = 0x0001;
const PROT_READ: c_int = 1;
const PROT_WRITE: c_int = 2;
const MAP_SHARED: c_int = 0x01;
const MAP_PRIVATE: c_int = 0x02;
const MAP_FAILED: *mut c_void = !0usize as *mut c_void;

// ---------------------------------------------------------------------------
// Wayland C ABI types
// ---------------------------------------------------------------------------

#[repr(C)]
struct WlMessage {
    name: *const c_char,
    signature: *const c_char,
    types: *const *const WlInterface,
}

#[repr(C)]
struct WlInterface {
    name: *const c_char,
    version: c_int,
    method_count: c_int,
    methods: *const WlMessage,
    event_count: c_int,
    events: *const WlMessage,
}

#[repr(C)]
#[derive(Clone, Copy)]
union WlArgument {
    i: i32,
    u: u32,
    f: i32,
    s: *const c_char,
    o: *mut c_void,
    n: u32,
    a: *mut c_void,
    h: i32,
}

impl WlArgument {
    const fn int(v: i32) -> Self {
        Self { i: v }
    }
    const fn uint(v: u32) -> Self {
        Self { u: v }
    }
    const fn str(v: *const c_char) -> Self {
        Self { s: v }
    }
    const fn obj(v: *mut c_void) -> Self {
        Self { o: v }
    }
    const fn new_id() -> Self {
        Self { n: 0 }
    }
    const fn fd(v: i32) -> Self {
        Self { h: v }
    }
}

type WlDispatcherFn = unsafe extern "C" fn(
    implementation: *const c_void,
    target: *mut c_void,
    opcode: u32,
    message: *const WlMessage,
    args: *mut WlArgument,
) -> c_int;

const WL_MARSHAL_FLAG_DESTROY: u32 = 1 << 0;

// Core Wayland opcodes
const WL_DISPLAY_GET_REGISTRY: u32 = 1;
const WL_REGISTRY_BIND: u32 = 0;
const WL_COMPOSITOR_CREATE_SURFACE: u32 = 0;
const WL_SUBCOMPOSITOR_GET_SUBSURFACE: u32 = 1;
const WL_SUBSURFACE_DESTROY: u32 = 0;
const WL_SUBSURFACE_SET_POSITION: u32 = 1;
const WL_SUBSURFACE_SET_DESYNC: u32 = 5;
const WL_SHM_CREATE_POOL: u32 = 0;
const WL_SHM_POOL_CREATE_BUFFER: u32 = 0;
const WL_SHM_POOL_DESTROY: u32 = 1;
const WL_BUFFER_DESTROY: u32 = 0;
const WL_SURFACE_DESTROY: u32 = 0;
const WL_SURFACE_ATTACH: u32 = 1;
const WL_SURFACE_DAMAGE: u32 = 2;
const WL_SURFACE_COMMIT: u32 = 6;
const WL_SURFACE_DAMAGE_BUFFER: u32 = 9;
const WL_SEAT_GET_POINTER: u32 = 0;
const WL_SEAT_GET_KEYBOARD: u32 = 1;

const WL_SHM_FORMAT_ARGB8888: u32 = 0;
const WL_SHM_FORMAT_XRGB8888: u32 = 1;
const WL_SEAT_CAPABILITY_POINTER: u32 = 1;
const WL_SEAT_CAPABILITY_KEYBOARD: u32 = 2;
const WL_OUTPUT_MODE_CURRENT: u32 = 1;
const WL_KEYBOARD_KEYMAP_FORMAT_XKB_V1: u32 = 1;

// xdg-shell opcodes
const XDG_WM_BASE_CREATE_POSITIONER: u32 = 1;
const XDG_WM_BASE_GET_XDG_SURFACE: u32 = 2;
const XDG_WM_BASE_PONG: u32 = 3;

const XDG_POSITIONER_DESTROY: u32 = 0;
const XDG_POSITIONER_SET_SIZE: u32 = 1;
const XDG_POSITIONER_SET_ANCHOR_RECT: u32 = 2;
const XDG_POSITIONER_SET_ANCHOR: u32 = 3;
const XDG_POSITIONER_SET_GRAVITY: u32 = 4;
const XDG_POSITIONER_SET_CONSTRAINT_ADJUSTMENT: u32 = 5;
const XDG_POSITIONER_SET_OFFSET: u32 = 6;

const XDG_POSITIONER_ANCHOR_TOP_LEFT: u32 = 5;
const XDG_POSITIONER_GRAVITY_BOTTOM_RIGHT: u32 = 8;

const XDG_SURFACE_DESTROY: u32 = 0;
const XDG_SURFACE_GET_TOPLEVEL: u32 = 1;
const XDG_SURFACE_GET_POPUP: u32 = 2;
const XDG_SURFACE_SET_WINDOW_GEOMETRY: u32 = 3;
const XDG_SURFACE_ACK_CONFIGURE: u32 = 4;

const XDG_TOPLEVEL_DESTROY: u32 = 0;
const XDG_TOPLEVEL_SET_PARENT: u32 = 1;
const XDG_TOPLEVEL_SET_TITLE: u32 = 2;
const XDG_TOPLEVEL_SET_APP_ID: u32 = 3;
const XDG_TOPLEVEL_SET_FULLSCREEN: u32 = 11;
const XDG_TOPLEVEL_UNSET_FULLSCREEN: u32 = 12;

const XDG_POPUP_DESTROY: u32 = 0;

// zxdg_decoration_manager_v1 / zxdg_toplevel_decoration_v1 opcodes
const ZXDG_DECORATION_MANAGER_GET_TOPLEVEL_DECORATION: u32 = 1;
const ZXDG_TOPLEVEL_DECORATION_DESTROY: u32 = 0;
const ZXDG_TOPLEVEL_DECORATION_SET_MODE: u32 = 1;
const ZXDG_TOPLEVEL_DECORATION_MODE_SERVER_SIDE: u32 = 2;

// Linux evdev mouse button codes
const BTN_LEFT: u32 = 0x110;
const BTN_RIGHT: u32 = 0x111;
const BTN_MIDDLE: u32 = 0x112;

// ---------------------------------------------------------------------------
// Function pointer types for libwayland-client, libwayland-egl, libxkbcommon
// ---------------------------------------------------------------------------

type FnWlDisplayConnect = unsafe extern "C" fn(*const c_char) -> *mut c_void;
type FnWlDisplayGetFd = unsafe extern "C" fn(*mut c_void) -> c_int;
type FnWlDisplayFlush = unsafe extern "C" fn(*mut c_void) -> c_int;
type FnWlDisplayRoundtrip = unsafe extern "C" fn(*mut c_void) -> c_int;
type FnWlDisplayDispatchPending = unsafe extern "C" fn(*mut c_void) -> c_int;
type FnWlDisplayPrepareRead = unsafe extern "C" fn(*mut c_void) -> c_int;
type FnWlDisplayCancelRead = unsafe extern "C" fn(*mut c_void);
type FnWlDisplayReadEvents = unsafe extern "C" fn(*mut c_void) -> c_int;
type FnWlProxyMarshalArrayFlags = unsafe extern "C" fn(
    *mut c_void,
    u32,
    *const WlInterface,
    u32,
    u32,
    *mut WlArgument,
) -> *mut c_void;
type FnWlProxyAddDispatcher = unsafe extern "C" fn(
    *mut c_void,
    WlDispatcherFn,
    *const c_void,
    *mut c_void,
) -> c_int;
type FnWlProxyGetVersion = unsafe extern "C" fn(*mut c_void) -> u32;

type FnWlEglWindowCreate = unsafe extern "C" fn(*mut c_void, c_int, c_int) -> *mut c_void;
type FnWlEglWindowDestroy = unsafe extern "C" fn(*mut c_void);
type FnWlEglWindowResize = unsafe extern "C" fn(*mut c_void, c_int, c_int, c_int, c_int);

type FnXkbContextNew = unsafe extern "C" fn(c_int) -> *mut c_void;
type FnXkbContextUnref = unsafe extern "C" fn(*mut c_void);
type FnXkbKeymapNewFromString =
    unsafe extern "C" fn(*mut c_void, *const c_char, c_int, c_int) -> *mut c_void;
type FnXkbKeymapUnref = unsafe extern "C" fn(*mut c_void);
type FnXkbStateNew = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
type FnXkbStateUnref = unsafe extern "C" fn(*mut c_void);
type FnXkbStateUpdateMask =
    unsafe extern "C" fn(*mut c_void, u32, u32, u32, u32, u32, u32) -> c_int;
type FnXkbStateKeyGetOneSym = unsafe extern "C" fn(*mut c_void, u32) -> u32;
type FnXkbStateKeyGetUtf8 = unsafe extern "C" fn(*mut c_void, u32, *mut c_char, usize) -> c_int;
type FnXkbStateModNameIsActive = unsafe extern "C" fn(*mut c_void, *const c_char, c_int) -> c_int;

struct WlEglFns {
    window_create: FnWlEglWindowCreate,
    window_destroy: FnWlEglWindowDestroy,
    window_resize: FnWlEglWindowResize,
}

struct XkbFns {
    context_new: FnXkbContextNew,
    _context_unref: FnXkbContextUnref,
    keymap_new_from_string: FnXkbKeymapNewFromString,
    keymap_unref: FnXkbKeymapUnref,
    state_new: FnXkbStateNew,
    state_unref: FnXkbStateUnref,
    state_update_mask: FnXkbStateUpdateMask,
    state_key_get_one_sym: FnXkbStateKeyGetOneSym,
    state_key_get_utf8: FnXkbStateKeyGetUtf8,
    state_mod_name_is_active: FnXkbStateModNameIsActive,
}

// ---------------------------------------------------------------------------
// Dynamic xdg-shell & xdg-decoration interface descriptors
// ---------------------------------------------------------------------------

struct XdgInterfaces {
    xdg_wm_base: *const WlInterface,
    xdg_positioner: *const WlInterface,
    xdg_surface: *const WlInterface,
    xdg_toplevel: *const WlInterface,
    xdg_popup: *const WlInterface,
    zxdg_decoration_manager_v1: *const WlInterface,
    zxdg_toplevel_decoration_v1: *const WlInterface,
}

unsafe fn build_xdg_interfaces(
    wl_surface_iface: *const WlInterface,
    wl_seat_iface: *const WlInterface,
    wl_output_iface: *const WlInterface,
) -> XdgInterfaces {
    // Leak the static protocol descriptor tables once (same lifetime as WaylandApi).
    let xdg_wm_base = Box::into_raw(Box::new(WlInterface {
        name: c"xdg_wm_base".as_ptr(),
        version: 2,
        method_count: 0,
        methods: core::ptr::null(),
        event_count: 0,
        events: core::ptr::null(),
    }));
    let xdg_positioner = Box::into_raw(Box::new(WlInterface {
        name: c"xdg_positioner".as_ptr(),
        version: 2,
        method_count: 0,
        methods: core::ptr::null(),
        event_count: 0,
        events: core::ptr::null(),
    }));
    let xdg_surface = Box::into_raw(Box::new(WlInterface {
        name: c"xdg_surface".as_ptr(),
        version: 2,
        method_count: 0,
        methods: core::ptr::null(),
        event_count: 0,
        events: core::ptr::null(),
    }));
    let xdg_toplevel = Box::into_raw(Box::new(WlInterface {
        name: c"xdg_toplevel".as_ptr(),
        version: 2,
        method_count: 0,
        methods: core::ptr::null(),
        event_count: 0,
        events: core::ptr::null(),
    }));
    let xdg_popup = Box::into_raw(Box::new(WlInterface {
        name: c"xdg_popup".as_ptr(),
        version: 2,
        method_count: 0,
        methods: core::ptr::null(),
        event_count: 0,
        events: core::ptr::null(),
    }));
    let zxdg_decoration_manager_v1 = Box::into_raw(Box::new(WlInterface {
        name: c"zxdg_decoration_manager_v1".as_ptr(),
        version: 1,
        method_count: 0,
        methods: core::ptr::null(),
        event_count: 0,
        events: core::ptr::null(),
    }));
    let zxdg_toplevel_decoration_v1 = Box::into_raw(Box::new(WlInterface {
        name: c"zxdg_toplevel_decoration_v1".as_ptr(),
        version: 1,
        method_count: 0,
        methods: core::ptr::null(),
        event_count: 0,
        events: core::ptr::null(),
    }));

    let leak_types = |v: Vec<*const WlInterface>| -> *const *const WlInterface {
        Box::leak(v.into_boxed_slice()).as_ptr()
    };
    let leak_msgs = |v: Vec<WlMessage>| -> (*const WlMessage, c_int) {
        let len = v.len() as c_int;
        (Box::leak(v.into_boxed_slice()).as_ptr(), len)
    };
    let null4 = leak_types(vec![
        core::ptr::null(),
        core::ptr::null(),
        core::ptr::null(),
        core::ptr::null(),
    ]);

    // xdg_wm_base
    let t_create_pos = leak_types(vec![xdg_positioner as *const WlInterface]);
    let t_get_xdg_surf = leak_types(vec![xdg_surface as *const WlInterface, wl_surface_iface]);
    let (m, mc) = leak_msgs(vec![
        WlMessage { name: c"destroy".as_ptr(), signature: c"".as_ptr(), types: null4 },
        WlMessage { name: c"create_positioner".as_ptr(), signature: c"n".as_ptr(), types: t_create_pos },
        WlMessage { name: c"get_xdg_surface".as_ptr(), signature: c"no".as_ptr(), types: t_get_xdg_surf },
        WlMessage { name: c"pong".as_ptr(), signature: c"u".as_ptr(), types: null4 },
    ]);
    let (e, ec) = leak_msgs(vec![
        WlMessage { name: c"ping".as_ptr(), signature: c"u".as_ptr(), types: null4 },
    ]);
    unsafe {
        (*xdg_wm_base).methods = m;
        (*xdg_wm_base).method_count = mc;
        (*xdg_wm_base).events = e;
        (*xdg_wm_base).event_count = ec;
    }

    // xdg_positioner
    let (m, mc) = leak_msgs(vec![
        WlMessage { name: c"destroy".as_ptr(), signature: c"".as_ptr(), types: null4 },
        WlMessage { name: c"set_size".as_ptr(), signature: c"ii".as_ptr(), types: null4 },
        WlMessage { name: c"set_anchor_rect".as_ptr(), signature: c"iiii".as_ptr(), types: null4 },
        WlMessage { name: c"set_anchor".as_ptr(), signature: c"u".as_ptr(), types: null4 },
        WlMessage { name: c"set_gravity".as_ptr(), signature: c"u".as_ptr(), types: null4 },
        WlMessage { name: c"set_constraint_adjustment".as_ptr(), signature: c"u".as_ptr(), types: null4 },
        WlMessage { name: c"set_offset".as_ptr(), signature: c"ii".as_ptr(), types: null4 },
    ]);
    unsafe {
        (*xdg_positioner).methods = m;
        (*xdg_positioner).method_count = mc;
    }

    // xdg_surface
    let t_get_toplevel = leak_types(vec![xdg_toplevel as *const WlInterface]);
    let t_get_popup = leak_types(vec![
        xdg_popup as *const WlInterface,
        xdg_surface as *const WlInterface,
        xdg_positioner as *const WlInterface,
    ]);
    let (m, mc) = leak_msgs(vec![
        WlMessage { name: c"destroy".as_ptr(), signature: c"".as_ptr(), types: null4 },
        WlMessage { name: c"get_toplevel".as_ptr(), signature: c"n".as_ptr(), types: t_get_toplevel },
        WlMessage { name: c"get_popup".as_ptr(), signature: c"n?oo".as_ptr(), types: t_get_popup },
        WlMessage { name: c"set_window_geometry".as_ptr(), signature: c"iiii".as_ptr(), types: null4 },
        WlMessage { name: c"ack_configure".as_ptr(), signature: c"u".as_ptr(), types: null4 },
    ]);
    let (e, ec) = leak_msgs(vec![
        WlMessage { name: c"configure".as_ptr(), signature: c"u".as_ptr(), types: null4 },
    ]);
    unsafe {
        (*xdg_surface).methods = m;
        (*xdg_surface).method_count = mc;
        (*xdg_surface).events = e;
        (*xdg_surface).event_count = ec;
    }

    // xdg_toplevel
    let t_set_parent = leak_types(vec![xdg_toplevel as *const WlInterface]);
    let t_seat_menu = leak_types(vec![wl_seat_iface, core::ptr::null(), core::ptr::null(), core::ptr::null()]);
    let t_seat_move = leak_types(vec![wl_seat_iface, core::ptr::null()]);
    let t_seat_resize = leak_types(vec![wl_seat_iface, core::ptr::null(), core::ptr::null()]);
    let t_output = leak_types(vec![wl_output_iface]);
    let (m, mc) = leak_msgs(vec![
        WlMessage { name: c"destroy".as_ptr(), signature: c"".as_ptr(), types: null4 },
        WlMessage { name: c"set_parent".as_ptr(), signature: c"?o".as_ptr(), types: t_set_parent },
        WlMessage { name: c"set_title".as_ptr(), signature: c"s".as_ptr(), types: null4 },
        WlMessage { name: c"set_app_id".as_ptr(), signature: c"s".as_ptr(), types: null4 },
        WlMessage { name: c"show_window_menu".as_ptr(), signature: c"ouii".as_ptr(), types: t_seat_menu },
        WlMessage { name: c"move".as_ptr(), signature: c"ou".as_ptr(), types: t_seat_move },
        WlMessage { name: c"resize".as_ptr(), signature: c"ouu".as_ptr(), types: t_seat_resize },
        WlMessage { name: c"set_max_size".as_ptr(), signature: c"ii".as_ptr(), types: null4 },
        WlMessage { name: c"set_min_size".as_ptr(), signature: c"ii".as_ptr(), types: null4 },
        WlMessage { name: c"set_maximized".as_ptr(), signature: c"".as_ptr(), types: null4 },
        WlMessage { name: c"unset_maximized".as_ptr(), signature: c"".as_ptr(), types: null4 },
        WlMessage { name: c"set_fullscreen".as_ptr(), signature: c"?o".as_ptr(), types: t_output },
        WlMessage { name: c"unset_fullscreen".as_ptr(), signature: c"".as_ptr(), types: null4 },
        WlMessage { name: c"set_minimized".as_ptr(), signature: c"".as_ptr(), types: null4 },
    ]);
    let (e, ec) = leak_msgs(vec![
        WlMessage { name: c"configure".as_ptr(), signature: c"iia".as_ptr(), types: null4 },
        WlMessage { name: c"close".as_ptr(), signature: c"".as_ptr(), types: null4 },
    ]);
    unsafe {
        (*xdg_toplevel).methods = m;
        (*xdg_toplevel).method_count = mc;
        (*xdg_toplevel).events = e;
        (*xdg_toplevel).event_count = ec;
    }

    // xdg_popup
    let (m, mc) = leak_msgs(vec![
        WlMessage { name: c"destroy".as_ptr(), signature: c"".as_ptr(), types: null4 },
        WlMessage { name: c"grab".as_ptr(), signature: c"ou".as_ptr(), types: t_seat_move },
    ]);
    let (e, ec) = leak_msgs(vec![
        WlMessage { name: c"configure".as_ptr(), signature: c"iiii".as_ptr(), types: null4 },
        WlMessage { name: c"popup_done".as_ptr(), signature: c"".as_ptr(), types: null4 },
    ]);
    unsafe {
        (*xdg_popup).methods = m;
        (*xdg_popup).method_count = mc;
        (*xdg_popup).events = e;
        (*xdg_popup).event_count = ec;
    }

    // zxdg_decoration_manager_v1
    let t_get_deco = leak_types(vec![
        zxdg_toplevel_decoration_v1 as *const WlInterface,
        xdg_toplevel as *const WlInterface,
    ]);
    let (m, mc) = leak_msgs(vec![
        WlMessage { name: c"destroy".as_ptr(), signature: c"".as_ptr(), types: null4 },
        WlMessage { name: c"get_toplevel_decoration".as_ptr(), signature: c"no".as_ptr(), types: t_get_deco },
    ]);
    unsafe {
        (*zxdg_decoration_manager_v1).methods = m;
        (*zxdg_decoration_manager_v1).method_count = mc;
    }

    // zxdg_toplevel_decoration_v1
    let (m, mc) = leak_msgs(vec![
        WlMessage { name: c"destroy".as_ptr(), signature: c"".as_ptr(), types: null4 },
        WlMessage { name: c"set_mode".as_ptr(), signature: c"u".as_ptr(), types: null4 },
        WlMessage { name: c"unset_mode".as_ptr(), signature: c"".as_ptr(), types: null4 },
    ]);
    let (e, ec) = leak_msgs(vec![
        WlMessage { name: c"configure".as_ptr(), signature: c"u".as_ptr(), types: null4 },
    ]);
    unsafe {
        (*zxdg_toplevel_decoration_v1).methods = m;
        (*zxdg_toplevel_decoration_v1).method_count = mc;
        (*zxdg_toplevel_decoration_v1).events = e;
        (*zxdg_toplevel_decoration_v1).event_count = ec;
    }

    XdgInterfaces {
        xdg_wm_base,
        xdg_positioner,
        xdg_surface,
        xdg_toplevel,
        xdg_popup,
        zxdg_decoration_manager_v1,
        zxdg_toplevel_decoration_v1,
    }
}

// ---------------------------------------------------------------------------
// Shared memory buffer slot for wl_shm
// ---------------------------------------------------------------------------

struct ShmBuffer {
    wl_buffer: *mut c_void,
    ptr: *mut u8,
    size: usize,
    width: u32,
    height: u32,
    busy: Box<AtomicBool>,
}

struct GlSubsurface {
    wl_surface: *mut c_void,
    wl_subsurface: *mut c_void,
    wl_egl_window: *mut c_void,
    parent_win_id: u64,
    x: i32,
    y: i32,
    w: u32,
    h: u32,
}

struct WlWindow {
    wl_surface: *mut c_void,
    xdg_surface: *mut c_void,
    xdg_toplevel: *mut c_void,
    xdg_popup: *mut c_void,
    decoration: *mut c_void,
    override_redirect: bool,
    visible: bool,
    configured: bool,
    dirty: bool,
    pos: (i32, i32),
    content_size: (u32, u32),
    pending_config_size: Option<(u32, u32)>,
    top_inset: u32,
    title: String,
    fullscreen_display_id: Option<u32>,
    /// Persistent full-surface BGRA backing store (`width * (content_h + top_inset) * 4`).
    canvas: Vec<u8>,
    canvas_w: u32,
    canvas_h: u32,
    /// Double-buffered wl_shm slots.
    buffers: Vec<ShmBuffer>,
}

// ---------------------------------------------------------------------------
// Main Wayland state
// ---------------------------------------------------------------------------

/// Core Wayland runtime state. Stored in a `Box` whose stable address is passed
/// as `user_data` to Wayland dispatchers while the outer `WAYLAND` mutex is held.
#[derive(Clone, Debug)]
pub struct HostDisplayInfo {
    pub display_id: u32,
    pub name: String,
    pub make: String,
    pub model: String,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub refresh_hz: f64,
    pub phys_w_mm: u32,
    pub phys_h_mm: u32,
    pub scale: f64,
    pub is_main: bool,
}

struct WlOutputRecord {
    proxy: *mut c_void,
    info: HostDisplayInfo,
    description: String,
}

struct WaylandState {
    display: *mut c_void,
    fd: c_int,
    wl_display_flush: FnWlDisplayFlush,
    wl_display_roundtrip: FnWlDisplayRoundtrip,
    wl_display_dispatch_pending: FnWlDisplayDispatchPending,
    wl_display_prepare_read: FnWlDisplayPrepareRead,
    wl_display_cancel_read: FnWlDisplayCancelRead,
    wl_display_read_events: FnWlDisplayReadEvents,
    wl_proxy_marshal_array_flags: FnWlProxyMarshalArrayFlags,
    wl_proxy_add_dispatcher: FnWlProxyAddDispatcher,
    wl_proxy_get_version: FnWlProxyGetVersion,

    // Core wl_interface pointers loaded from libwayland-client.so.0
    if_compositor: *const WlInterface,
    if_subcompositor: *const WlInterface,
    if_subsurface: *const WlInterface,
    if_surface: *const WlInterface,
    if_shm: *const WlInterface,
    if_shm_pool: *const WlInterface,
    if_buffer: *const WlInterface,
    if_seat: *const WlInterface,
    if_pointer: *const WlInterface,
    if_keyboard: *const WlInterface,
    if_output: *const WlInterface,
    xdg: XdgInterfaces,

    wl_egl: Option<WlEglFns>,
    xkb_fns: Option<XkbFns>,
    xkb_ctx: *mut c_void,
    xkb_keymap: *mut c_void,
    xkb_state: *mut c_void,

    // Bound globals
    registry: *mut c_void,
    compositor: *mut c_void,
    compositor_version: u32,
    subcompositor: *mut c_void,
    shm: *mut c_void,
    xdg_wm_base: *mut c_void,
    decoration_manager: *mut c_void,
    seat: *mut c_void,
    pointer: *mut c_void,
    keyboard: *mut c_void,
    outputs: Vec<*mut c_void>,
    output_infos: Vec<WlOutputRecord>,

    screen_width: i32,
    screen_height: i32,

    // Windows and input tracking
    next_win_id: u64,
    windows: HashMap<u64, WlWindow>,
    surface_to_id: HashMap<usize, u64>,
    xdg_surface_to_id: HashMap<usize, u64>,
    xdg_toplevel_to_id: HashMap<usize, u64>,
    xdg_popup_to_id: HashMap<usize, u64>,
    gl_subsurfaces: HashMap<u64, GlSubsurface>,

    pointer_focus_win: Option<u64>,
    pointer_x: i32,
    pointer_y: i32,
    keyboard_focus_win: Option<u64>,
    last_active_toplevel: Option<u64>,
    mod_state: u32,

    events: Vec<X11Event>,
}

unsafe impl Send for WaylandState {}

static WAYLAND: Mutex<Option<Option<Box<WaylandState>>>> = Mutex::new(None);

// ---------------------------------------------------------------------------
// Helpers: dynamic loading & shared-memory fd creation
// ---------------------------------------------------------------------------

unsafe fn load_sym<T>(handle: *mut c_void, name: &CStr) -> Option<T> {
    if handle.is_null() {
        return None;
    }
    let ptr = unsafe { dlsym(handle, name.as_ptr()) };
    if ptr.is_null() {
        None
    } else {
        Some(unsafe { core::mem::transmute_copy(&ptr) })
    }
}

fn create_shm_fd(size: usize) -> Option<c_int> {
    #[cfg(target_arch = "x86_64")]
    const SYS_MEMFD_CREATE: isize = 319;
    #[cfg(target_arch = "aarch64")]
    const SYS_MEMFD_CREATE: isize = 279;
    const MFD_CLOEXEC: usize = 0x0001;

    let mut fd = unsafe {
        syscall(
            SYS_MEMFD_CREATE,
            c"macrun-wl-shm".as_ptr(),
            MFD_CLOEXEC,
        ) as c_int
    };
    if fd < 0 {
        // Fallback: unlinked temp file in XDG_RUNTIME_DIR or /tmp
        let dir = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| "/tmp".to_string());
        static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = format!("{dir}/macrun-wl-shm-{}-{n}", unsafe { getpid() });
        if let Ok(cpath) = CString::new(path) {
            const O_RDWR: c_int = 0x0002;
            const O_CREAT: c_int = 0x0040;
            const O_EXCL: c_int = 0x0080;
            const O_CLOEXEC: c_int = 0x80000;
            fd = unsafe { open(cpath.as_ptr(), O_RDWR | O_CREAT | O_EXCL | O_CLOEXEC, 0o600) };
            if fd >= 0 {
                unsafe { unlink(cpath.as_ptr()) };
            }
        }
    }
    if fd < 0 {
        return None;
    }
    if unsafe { ftruncate(fd, size as i64) } != 0 {
        unsafe { close(fd) };
        return None;
    }
    Some(fd)
}

// ---------------------------------------------------------------------------
// Wayland event dispatchers
// ---------------------------------------------------------------------------

/// Dispatcher for `wl_buffer::release` where `implementation` is `&AtomicBool`.
unsafe extern "C" fn wl_buffer_release_dispatcher(
    implementation: *const c_void,
    _target: *mut c_void,
    opcode: u32,
    _message: *const WlMessage,
    _args: *mut WlArgument,
) -> c_int {
    if opcode == 0 && !implementation.is_null() {
        let busy = unsafe { &*(implementation as *const AtomicBool) };
        busy.store(false, Ordering::Release);
    }
    0
}

/// Generate a typed C dispatcher trampoline forwarding to a `WaylandState` method.
macro_rules! def_dispatcher {
    ($fn_name:ident, $handler:ident) => {
        unsafe extern "C" fn $fn_name(
            dispatcher_data: *const c_void,
            target: *mut c_void,
            opcode: u32,
            _message: *const WlMessage,
            args: *mut WlArgument,
        ) -> c_int {
            if dispatcher_data.is_null() {
                return 0;
            }
            let st = unsafe { &mut *(dispatcher_data as *mut WaylandState) };
            unsafe { st.$handler(target, opcode, args) };
            0
        }
    };
}

def_dispatcher!(dispatch_registry, on_registry_event);
def_dispatcher!(dispatch_output, on_output_event);
def_dispatcher!(dispatch_seat, on_seat_event);
def_dispatcher!(dispatch_pointer, on_pointer_event);
def_dispatcher!(dispatch_keyboard, on_keyboard_event);
def_dispatcher!(dispatch_xdg_wm_base, on_xdg_wm_base_event);
def_dispatcher!(dispatch_xdg_surface, on_xdg_surface_event);
def_dispatcher!(dispatch_xdg_toplevel, on_xdg_toplevel_event);
def_dispatcher!(dispatch_xdg_popup, on_xdg_popup_event);
def_dispatcher!(dispatch_decoration, on_decoration_event);

impl WaylandState {
    fn self_ptr(&mut self) -> *const c_void {
        self as *mut WaylandState as *const c_void
    }

    unsafe fn marshal(
        &self,
        proxy: *mut c_void,
        opcode: u32,
        interface: *const WlInterface,
        flags: u32,
        args: &mut [WlArgument],
    ) -> *mut c_void {
        let ver = unsafe { (self.wl_proxy_get_version)(proxy) };
        let args_ptr = if args.is_empty() {
            core::ptr::null_mut()
        } else {
            args.as_mut_ptr()
        };
        unsafe { (self.wl_proxy_marshal_array_flags)(proxy, opcode, interface, ver, flags, args_ptr) }
    }

    unsafe fn bind_global(
        &self,
        name: u32,
        interface: *const WlInterface,
        version: u32,
    ) -> *mut c_void {
        let iface_name = unsafe { (*interface).name };
        let mut args = [
            WlArgument::uint(name),
            WlArgument::str(iface_name),
            WlArgument::uint(version),
            WlArgument::new_id(),
        ];
        unsafe {
            (self.wl_proxy_marshal_array_flags)(
                self.registry,
                WL_REGISTRY_BIND,
                interface,
                version,
                0,
                args.as_mut_ptr(),
            )
        }
    }

    unsafe fn add_dispatcher(&mut self, proxy: *mut c_void, func: WlDispatcherFn) {
        let ptr = self.self_ptr();
        unsafe {
            (self.wl_proxy_add_dispatcher)(proxy, func, ptr, core::ptr::null_mut());
        }
    }

    // -- Event handlers -----------------------------------------------------

    unsafe fn on_registry_event(&mut self, _target: *mut c_void, opcode: u32, args: *mut WlArgument) {
        if opcode != 0 {
            return;
        }
        let name = unsafe { (*args.add(0)).u };
        let iface_cstr = unsafe { (*args.add(1)).s };
        let version = unsafe { (*args.add(2)).u };
        if iface_cstr.is_null() {
            return;
        }
        let Ok(iface) = unsafe { CStr::from_ptr(iface_cstr) }.to_str() else {
            return;
        };
        match iface {
            "wl_compositor" if self.compositor.is_null() => {
                let v = version.min(4);
                self.compositor = unsafe { self.bind_global(name, self.if_compositor, v) };
                self.compositor_version = v;
            }
            "wl_subcompositor" if self.subcompositor.is_null() => {
                self.subcompositor = unsafe { self.bind_global(name, self.if_subcompositor, 1) };
            }
            "wl_shm" if self.shm.is_null() => {
                self.shm = unsafe { self.bind_global(name, self.if_shm, 1) };
            }
            "xdg_wm_base" if self.xdg_wm_base.is_null() => {
                let v = version.min(2);
                let p = unsafe { self.bind_global(name, self.xdg.xdg_wm_base, v) };
                if !p.is_null() {
                    self.xdg_wm_base = p;
                    unsafe { self.add_dispatcher(p, dispatch_xdg_wm_base) };
                }
            }
            "zxdg_decoration_manager_v1" if self.decoration_manager.is_null() => {
                self.decoration_manager =
                    unsafe { self.bind_global(name, self.xdg.zxdg_decoration_manager_v1, 1) };
            }
            "wl_seat" if self.seat.is_null() => {
                let v = version.min(5);
                let p = unsafe { self.bind_global(name, self.if_seat, v) };
                if !p.is_null() {
                    self.seat = p;
                    unsafe { self.add_dispatcher(p, dispatch_seat) };
                }
            }
            "wl_output" => {
                let v = version.min(4);
                let p = unsafe { self.bind_global(name, self.if_output, v) };
                if !p.is_null() {
                    let did = (self.output_infos.len() as u32) + 1;
                    self.outputs.push(p);
                    self.output_infos.push(WlOutputRecord {
                        proxy: p,
                        info: HostDisplayInfo {
                            display_id: did,
                            name: format!("Display {did}"),
                            make: String::new(),
                            model: String::new(),
                            x: 0,
                            y: 0,
                            width: 1920,
                            height: 1080,
                            refresh_hz: 60.0,
                            phys_w_mm: 508,
                            phys_h_mm: 286,
                            scale: 1.0,
                            is_main: did == 1,
                        },
                        description: String::new(),
                    });
                    unsafe { self.add_dispatcher(p, dispatch_output) };
                }
            }
            _ => {}
        }
    }

    unsafe fn on_output_event(&mut self, target: *mut c_void, opcode: u32, args: *mut WlArgument) {
        let Some(rec) = self.output_infos.iter_mut().find(|r| r.proxy == target) else {
            return;
        };
        match opcode {
            0 => {
                // wl_output::geometry(x, y, physical_width, physical_height, subpixel, make, model, transform)
                let x = unsafe { (*args.add(0)).i };
                let y = unsafe { (*args.add(1)).i };
                let pw = unsafe { (*args.add(2)).i };
                let ph = unsafe { (*args.add(3)).i };
                let make_p = unsafe { (*args.add(5)).s };
                let model_p = unsafe { (*args.add(6)).s };
                rec.info.x = x;
                rec.info.y = y;
                if pw > 0 {
                    rec.info.phys_w_mm = pw as u32;
                }
                if ph > 0 {
                    rec.info.phys_h_mm = ph as u32;
                }
                if !make_p.is_null() {
                    rec.info.make = unsafe { CStr::from_ptr(make_p) }.to_string_lossy().trim().to_string();
                }
                if !model_p.is_null() {
                    rec.info.model = unsafe { CStr::from_ptr(model_p) }.to_string_lossy().trim().to_string();
                }
            }
            1 => {
                // wl_output::mode(flags, width, height, refresh_mhz)
                let flags = unsafe { (*args.add(0)).u };
                let w = unsafe { (*args.add(1)).i };
                let h = unsafe { (*args.add(2)).i };
                let refresh_mhz = unsafe { (*args.add(3)).i };
                if (flags & WL_OUTPUT_MODE_CURRENT) != 0 && w >= 640 && h >= 480 {
                    rec.info.width = w as u32;
                    rec.info.height = h as u32;
                    if refresh_mhz > 0 {
                        rec.info.refresh_hz = (refresh_mhz as f64) / 1000.0;
                    }
                    if rec.info.is_main || self.screen_width == 1920 && self.screen_height == 1080 {
                        self.screen_width = w;
                        self.screen_height = h;
                    }
                }
            }
            3 => {
                // wl_output::scale(factor)
                let fac = unsafe { (*args.add(0)).i };
                if fac >= 1 && fac <= 4 {
                    rec.info.scale = fac as f64;
                }
            }
            4 => {
                // wl_output::name(name) (v4)
                let np = unsafe { (*args.add(0)).s };
                if !np.is_null() {
                    let s = unsafe { CStr::from_ptr(np) }.to_string_lossy().trim().to_string();
                    if !s.is_empty() {
                        rec.info.name = s;
                    }
                }
            }
            5 => {
                // wl_output::description(description) (v4)
                let dp = unsafe { (*args.add(0)).s };
                if !dp.is_null() {
                    rec.description = unsafe { CStr::from_ptr(dp) }.to_string_lossy().trim().to_string();
                }
            }
            _ => {}
        }
    }

    unsafe fn on_seat_event(&mut self, _target: *mut c_void, opcode: u32, args: *mut WlArgument) {
        if opcode != 0 {
            return;
        }
        let caps = unsafe { (*args.add(0)).u };
        if (caps & WL_SEAT_CAPABILITY_POINTER) != 0 && self.pointer.is_null() {
            let mut margs = [WlArgument::new_id()];
            let p = unsafe {
                self.marshal(self.seat, WL_SEAT_GET_POINTER, self.if_pointer, 0, &mut margs)
            };
            if !p.is_null() {
                self.pointer = p;
                unsafe { self.add_dispatcher(p, dispatch_pointer) };
            }
        }
        if (caps & WL_SEAT_CAPABILITY_KEYBOARD) != 0 && self.keyboard.is_null() {
            let mut margs = [WlArgument::new_id()];
            let k = unsafe {
                self.marshal(self.seat, WL_SEAT_GET_KEYBOARD, self.if_keyboard, 0, &mut margs)
            };
            if !k.is_null() {
                self.keyboard = k;
                unsafe { self.add_dispatcher(k, dispatch_keyboard) };
            }
        }
    }

    unsafe fn on_pointer_event(&mut self, _target: *mut c_void, opcode: u32, args: *mut WlArgument) {
        match opcode {
            0 => {
                // enter(serial, surface, surface_x, surface_y)
                let surf = unsafe { (*args.add(1)).o } as usize;
                let sx = unsafe { (*args.add(2)).f } / 256;
                let sy = unsafe { (*args.add(3)).f } / 256;
                self.pointer_focus_win = self.surface_to_id.get(&surf).copied();
                self.pointer_x = sx;
                self.pointer_y = sy;
                if let Some(win_id) = self.pointer_focus_win {
                    if self.windows.get(&win_id).is_some_and(|w| !w.override_redirect) {
                        self.last_active_toplevel = Some(win_id);
                    }
                    self.events.push(X11Event::MouseMove {
                        win_id,
                        x: sx,
                        y: sy,
                        state: self.mod_state,
                    });
                }
            }
            1 => {
                // leave(serial, surface)
                let surf = unsafe { (*args.add(1)).o } as usize;
                if self.pointer_focus_win == self.surface_to_id.get(&surf).copied() {
                    self.pointer_focus_win = None;
                }
            }
            2 => {
                // motion(time, surface_x, surface_y)
                let sx = unsafe { (*args.add(1)).f } / 256;
                let sy = unsafe { (*args.add(2)).f } / 256;
                self.pointer_x = sx;
                self.pointer_y = sy;
                if let Some(win_id) = self.pointer_focus_win {
                    self.events.push(X11Event::MouseMove {
                        win_id,
                        x: sx,
                        y: sy,
                        state: self.mod_state,
                    });
                }
            }
            3 => {
                // button(serial, time, button, state)
                let raw_btn = unsafe { (*args.add(2)).u };
                let btn_state = unsafe { (*args.add(3)).u };
                let Some(win_id) = self.pointer_focus_win else {
                    return;
                };
                let button = match raw_btn {
                    BTN_LEFT => 1,
                    BTN_MIDDLE => 2,
                    BTN_RIGHT => 3,
                    _ => return,
                };
                if btn_state == 1 {
                    if self.windows.get(&win_id).is_some_and(|w| !w.override_redirect) {
                        self.last_active_toplevel = Some(win_id);
                    }
                    self.events.push(X11Event::MouseDown {
                        win_id,
                        button,
                        x: self.pointer_x,
                        y: self.pointer_y,
                        state: self.mod_state,
                    });
                } else {
                    self.events.push(X11Event::MouseUp {
                        win_id,
                        button,
                        x: self.pointer_x,
                        y: self.pointer_y,
                        state: self.mod_state,
                    });
                }
            }
            4 => {
                // axis(time, axis, value)
                let axis = unsafe { (*args.add(1)).u };
                let val_fixed = unsafe { (*args.add(2)).f };
                if axis == 0 {
                    if let Some(win_id) = self.pointer_focus_win {
                        // Wayland positive vertical axis = scroll down; X11 Scroll delta_y > 0 = up.
                        let delta_y = -(val_fixed as f64 / 256.0) * 0.25;
                        self.events.push(X11Event::Scroll {
                            win_id,
                            x: self.pointer_x,
                            y: self.pointer_y,
                            delta_y,
                            state: self.mod_state,
                        });
                    }
                }
            }
            _ => {}
        }
    }

    unsafe fn on_keyboard_event(&mut self, _target: *mut c_void, opcode: u32, args: *mut WlArgument) {
        match opcode {
            0 => {
                // keymap(format, fd, size)
                let format = unsafe { (*args.add(0)).u };
                let fd = unsafe { (*args.add(1)).h };
                let size = unsafe { (*args.add(2)).u } as usize;
                if format == WL_KEYBOARD_KEYMAP_FORMAT_XKB_V1 && fd >= 0 && size > 0 {
                    if let Some(ref xkb) = self.xkb_fns {
                        if !self.xkb_ctx.is_null() {
                            let mapped = unsafe {
                                mmap(core::ptr::null_mut(), size, PROT_READ, MAP_PRIVATE, fd, 0)
                            };
                            if mapped != MAP_FAILED && !mapped.is_null() {
                                const XKB_KEYMAP_FORMAT_TEXT_V1: c_int = 1;
                                let km = unsafe {
                                    (xkb.keymap_new_from_string)(
                                        self.xkb_ctx,
                                        mapped as *const c_char,
                                        XKB_KEYMAP_FORMAT_TEXT_V1,
                                        0,
                                    )
                                };
                                unsafe { munmap(mapped, size) };
                                if !km.is_null() {
                                    let st = unsafe { (xkb.state_new)(km) };
                                    if !st.is_null() {
                                        if !self.xkb_state.is_null() {
                                            unsafe { (xkb.state_unref)(self.xkb_state) };
                                        }
                                        if !self.xkb_keymap.is_null() {
                                            unsafe { (xkb.keymap_unref)(self.xkb_keymap) };
                                        }
                                        self.xkb_keymap = km;
                                        self.xkb_state = st;
                                    } else {
                                        unsafe { (xkb.keymap_unref)(km) };
                                    }
                                }
                            }
                        }
                    }
                }
                if fd >= 0 {
                    unsafe { close(fd) };
                }
            }
            1 => {
                // enter(serial, surface, keys)
                let surf = unsafe { (*args.add(1)).o } as usize;
                self.keyboard_focus_win = self.surface_to_id.get(&surf).copied();
                if let Some(win_id) = self.keyboard_focus_win {
                    if self.windows.get(&win_id).is_some_and(|w| !w.override_redirect) {
                        self.last_active_toplevel = Some(win_id);
                    }
                }
            }
            2 => {
                // leave(serial, surface)
                let surf = unsafe { (*args.add(1)).o } as usize;
                if self.keyboard_focus_win == self.surface_to_id.get(&surf).copied() {
                    self.keyboard_focus_win = None;
                }
            }
            3 => {
                // key(serial, time, key, state)
                let evdev_key = unsafe { (*args.add(2)).u };
                let key_state = unsafe { (*args.add(3)).u };
                let Some(win_id) = self.keyboard_focus_win.or(self.pointer_focus_win) else {
                    return;
                };
                let xkb_keycode = evdev_key.saturating_add(8);
                let (keysym, chars) = self.translate_key(evdev_key, xkb_keycode);
                if key_state == 1 || key_state == 2 {
                    self.events.push(X11Event::KeyDown {
                        win_id,
                        keycode: xkb_keycode,
                        keysym,
                        chars,
                        state: self.mod_state,
                    });
                } else {
                    self.events.push(X11Event::KeyUp {
                        win_id,
                        keycode: xkb_keycode,
                        keysym,
                        chars,
                        state: self.mod_state,
                    });
                }
            }
            4 => {
                // modifiers(serial, mods_depressed, mods_latched, mods_locked, group)
                let depressed = unsafe { (*args.add(1)).u };
                let latched = unsafe { (*args.add(2)).u };
                let locked = unsafe { (*args.add(3)).u };
                let group = unsafe { (*args.add(4)).u };
                if let Some(ref xkb) = self.xkb_fns {
                    if !self.xkb_state.is_null() {
                        unsafe {
                            (xkb.state_update_mask)(
                                self.xkb_state,
                                depressed,
                                latched,
                                locked,
                                0,
                                0,
                                group,
                            );
                        }
                        const XKB_STATE_MODS_EFFECTIVE: c_int = 1 << 3;
                        let mut x11_mods = 0u32;
                        unsafe {
                            if (xkb.state_mod_name_is_active)(
                                self.xkb_state,
                                c"Shift".as_ptr(),
                                XKB_STATE_MODS_EFFECTIVE,
                            ) > 0
                            {
                                x11_mods |= 1 << 0;
                            }
                            if (xkb.state_mod_name_is_active)(
                                self.xkb_state,
                                c"Control".as_ptr(),
                                XKB_STATE_MODS_EFFECTIVE,
                            ) > 0
                            {
                                x11_mods |= 1 << 2;
                            }
                            if (xkb.state_mod_name_is_active)(
                                self.xkb_state,
                                c"Mod1".as_ptr(),
                                XKB_STATE_MODS_EFFECTIVE,
                            ) > 0
                            {
                                x11_mods |= 1 << 3;
                            }
                            if (xkb.state_mod_name_is_active)(
                                self.xkb_state,
                                c"Mod4".as_ptr(),
                                XKB_STATE_MODS_EFFECTIVE,
                            ) > 0
                            {
                                x11_mods |= 1 << 6;
                            }
                        }
                        self.mod_state = x11_mods;
                        return;
                    }
                }
                // Fallback modifier bitmask when libxkbcommon is unavailable.
                self.mod_state = depressed & 0x4d;
            }
            _ => {}
        }
    }

    fn translate_key(&self, evdev_key: u32, xkb_keycode: u32) -> (u64, String) {
        if let Some(ref xkb) = self.xkb_fns {
            if !self.xkb_state.is_null() {
                let sym = unsafe { (xkb.state_key_get_one_sym)(self.xkb_state, xkb_keycode) };
                let mut buf = [0u8; 32];
                let n = unsafe {
                    (xkb.state_key_get_utf8)(
                        self.xkb_state,
                        xkb_keycode,
                        buf.as_mut_ptr() as *mut c_char,
                        buf.len(),
                    )
                };
                let len = (n.max(0) as usize).min(buf.len().saturating_sub(1));
                let chars = String::from_utf8_lossy(&buf[..len]).into_owned();
                return (sym as u64, chars);
            }
        }
        evdev_fallback_keysym(evdev_key, (self.mod_state & (1 << 0)) != 0)
    }

    unsafe fn on_xdg_wm_base_event(
        &mut self,
        target: *mut c_void,
        opcode: u32,
        args: *mut WlArgument,
    ) {
        if opcode == 0 {
            // ping(serial) -> pong(serial)
            let serial = unsafe { (*args.add(0)).u };
            let mut margs = [WlArgument::uint(serial)];
            unsafe {
                self.marshal(target, XDG_WM_BASE_PONG, core::ptr::null(), 0, &mut margs);
                (self.wl_display_flush)(self.display);
            }
        }
    }

    unsafe fn on_xdg_surface_event(
        &mut self,
        target: *mut c_void,
        opcode: u32,
        args: *mut WlArgument,
    ) {
        if opcode != 0 {
            return;
        }
        let serial = unsafe { (*args.add(0)).u };
        let mut margs = [WlArgument::uint(serial)];
        unsafe {
            self.marshal(target, XDG_SURFACE_ACK_CONFIGURE, core::ptr::null(), 0, &mut margs);
        }
        let Some(&win_id) = self.xdg_surface_to_id.get(&(target as usize)) else {
            return;
        };
        let mut emit_resize: Option<(u32, u32)> = None;
        let mut should_commit = false;
        if let Some(win) = self.windows.get_mut(&win_id) {
            win.configured = true;
            if let Some((cfg_w, cfg_h)) = win.pending_config_size.take() {
                if cfg_w > 0 && cfg_h > 0 {
                    let content_h = cfg_h.saturating_sub(win.top_inset).max(1);
                    let new_sz = (cfg_w, content_h);
                    if win.content_size != new_sz {
                        win.content_size = new_sz;
                        emit_resize = Some(new_sz);
                    }
                }
            }
            if win.visible {
                should_commit = true;
            }
        }
        if let Some((w, h)) = emit_resize {
            self.events.push(X11Event::Resize { win_id, width: w, height: h });
        }
        self.events.push(X11Event::Expose { win_id });
        if should_commit {
            unsafe { self.commit_window_canvas(win_id) };
        }
    }

    unsafe fn on_xdg_toplevel_event(
        &mut self,
        target: *mut c_void,
        opcode: u32,
        args: *mut WlArgument,
    ) {
        let Some(&win_id) = self.xdg_toplevel_to_id.get(&(target as usize)) else {
            return;
        };
        match opcode {
            0 => {
                // configure(width, height, states)
                let w = unsafe { (*args.add(0)).i };
                let h = unsafe { (*args.add(1)).i };
                if w > 0 && h > 0 {
                    if let Some(win) = self.windows.get_mut(&win_id) {
                        win.pending_config_size = Some((w as u32, h as u32));
                    }
                }
            }
            1 => {
                // close
                self.events.push(X11Event::CloseRequested { win_id });
            }
            _ => {}
        }
    }

    unsafe fn on_xdg_popup_event(
        &mut self,
        target: *mut c_void,
        opcode: u32,
        args: *mut WlArgument,
    ) {
        let Some(&win_id) = self.xdg_popup_to_id.get(&(target as usize)) else {
            return;
        };
        match opcode {
            0 => {
                // configure(x, y, width, height)
                let w = unsafe { (*args.add(2)).i };
                let h = unsafe { (*args.add(3)).i };
                if w > 0 && h > 0 {
                    if let Some(win) = self.windows.get_mut(&win_id) {
                        win.pending_config_size = Some((w as u32, h as u32));
                    }
                }
            }
            1 => {
                // popup_done
                self.events.push(X11Event::CloseRequested { win_id });
            }
            _ => {}
        }
    }

    unsafe fn on_decoration_event(
        &mut self,
        _target: *mut c_void,
        _opcode: u32,
        _args: *mut WlArgument,
    ) {
    }

    // -- Buffer & Surface management ----------------------------------------

    unsafe fn destroy_shm_buffer(&self, buf: ShmBuffer) {
        if !buf.wl_buffer.is_null() {
            unsafe {
                self.marshal(buf.wl_buffer, WL_BUFFER_DESTROY, core::ptr::null(), WL_MARSHAL_FLAG_DESTROY, &mut []);
            }
        }
        if !buf.ptr.is_null() && buf.size > 0 {
            unsafe { munmap(buf.ptr as *mut c_void, buf.size) };
        }
    }

    unsafe fn create_shm_buffer(&self, width: u32, height: u32, opaque: bool) -> Option<ShmBuffer> {
        if self.shm.is_null() || width == 0 || height == 0 {
            return None;
        }
        let stride = width.checked_mul(4)?;
        let size = (stride as usize).checked_mul(height as usize)?;
        let fd = create_shm_fd(size)?;
        let ptr = unsafe { mmap(core::ptr::null_mut(), size, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0) };
        if ptr == MAP_FAILED || ptr.is_null() {
            unsafe { close(fd) };
            return None;
        }
        let mut pool_args = [
            WlArgument::new_id(),
            WlArgument::fd(fd),
            WlArgument::int(size as i32),
        ];
        let pool = unsafe {
            self.marshal(self.shm, WL_SHM_CREATE_POOL, self.if_shm_pool, 0, &mut pool_args)
        };
        unsafe { close(fd) };
        if pool.is_null() {
            unsafe { munmap(ptr, size) };
            return None;
        }

        let format = if opaque {
            WL_SHM_FORMAT_XRGB8888
        } else {
            WL_SHM_FORMAT_ARGB8888
        };
        let mut buf_args = [
            WlArgument::new_id(),
            WlArgument::int(0),
            WlArgument::int(width as i32),
            WlArgument::int(height as i32),
            WlArgument::int(stride as i32),
            WlArgument::uint(format),
        ];
        let wl_buffer = unsafe {
            self.marshal(pool, WL_SHM_POOL_CREATE_BUFFER, self.if_buffer, 0, &mut buf_args)
        };
        unsafe {
            self.marshal(pool, WL_SHM_POOL_DESTROY, core::ptr::null(), WL_MARSHAL_FLAG_DESTROY, &mut []);
        }
        if wl_buffer.is_null() {
            unsafe { munmap(ptr, size) };
            return None;
        }

        let busy = Box::new(AtomicBool::new(false));
        let busy_ptr = &*busy as *const AtomicBool as *const c_void;
        unsafe {
            (self.wl_proxy_add_dispatcher)(
                wl_buffer,
                wl_buffer_release_dispatcher,
                busy_ptr,
                core::ptr::null_mut(),
            );
        }

        Some(ShmBuffer {
            wl_buffer,
            ptr: ptr as *mut u8,
            size,
            width,
            height,
            busy,
        })
    }

    fn ensure_canvas(win: &mut WlWindow) {
        let w = win.content_size.0.max(1);
        let h = win.content_size.1.saturating_add(win.top_inset).max(1);
        if win.canvas_w == w && win.canvas_h == h && win.canvas.len() == (w as usize) * (h as usize) * 4 {
            return;
        }
        let mut next = vec![0x20u8; (w as usize) * (h as usize) * 4];
        for px in next.chunks_exact_mut(4) {
            px[0] = 0x20;
            px[1] = 0x20;
            px[2] = 0x20;
            px[3] = 0xff;
        }
        if win.canvas_w > 0 && win.canvas_h > 0 && !win.canvas.is_empty() {
            let copy_w = (w.min(win.canvas_w) as usize) * 4;
            let copy_h = h.min(win.canvas_h) as usize;
            let old_stride = (win.canvas_w as usize) * 4;
            let new_stride = (w as usize) * 4;
            for row in 0..copy_h {
                let s = row * old_stride;
                let d = row * new_stride;
                if s + copy_w <= win.canvas.len() && d + copy_w <= next.len() {
                    next[d..d + copy_w].copy_from_slice(&win.canvas[s..s + copy_w]);
                }
            }
        }
        win.canvas = next;
        win.canvas_w = w;
        win.canvas_h = h;
    }

    unsafe fn commit_window_canvas(&mut self, win_id: u64) {
        let (wl_surface, xdg_surface, w, h, configured, visible, opaque) = {
            let Some(win) = self.windows.get_mut(&win_id) else {
                return;
            };
            Self::ensure_canvas(win);
            (
                win.wl_surface,
                win.xdg_surface,
                win.canvas_w,
                win.canvas_h,
                win.configured,
                win.visible,
                !win.override_redirect,
            )
        };
        if wl_surface.is_null() || !visible || !configured || w == 0 || h == 0 {
            return;
        }

        // Recycle an idle buffer of matching size, or allocate a fresh one.
        let mut chosen_idx: Option<usize> = None;
        let mut fallback_idx: Option<usize> = None;
        let mut to_destroy: Vec<ShmBuffer> = Vec::new();
        let mut matching_count = 0usize;
        if let Some(win) = self.windows.get_mut(&win_id) {
            let mut i = 0;
            while i < win.buffers.len() {
                let b = &win.buffers[i];
                if !b.busy.load(Ordering::Acquire) {
                    if b.width == w && b.height == h {
                        chosen_idx = Some(i);
                        break;
                    } else {
                        to_destroy.push(win.buffers.remove(i));
                        continue;
                    }
                } else if b.width == w && b.height == h {
                    matching_count += 1;
                    if fallback_idx.is_none() {
                        fallback_idx = Some(i);
                    }
                }
                i += 1;
            }
        }
        for old in to_destroy {
            unsafe { self.destroy_shm_buffer(old) };
        }

        const MAX_SHM_BUFFERS_PER_WINDOW: usize = 4;
        let buf_idx = if let Some(idx) = chosen_idx {
            idx
        } else if matching_count >= MAX_SHM_BUFFERS_PER_WINDOW {
            if let Some(idx) = fallback_idx {
                idx
            } else {
                return;
            }
        } else {
            let Some(new_buf) = (unsafe { self.create_shm_buffer(w, h, opaque) }) else {
                return;
            };
            let Some(win) = self.windows.get_mut(&win_id) else {
                unsafe { self.destroy_shm_buffer(new_buf) };
                return;
            };
            win.buffers.push(new_buf);
            win.buffers.len() - 1
        };

        let wl_buffer = {
            let Some(win) = self.windows.get_mut(&win_id) else {
                return;
            };
            let slot = &mut win.buffers[buf_idx];
            let copy_len = slot.size.min(win.canvas.len());
            unsafe {
                core::ptr::copy_nonoverlapping(win.canvas.as_ptr(), slot.ptr, copy_len);
            }
            slot.busy.store(true, Ordering::Release);
            win.dirty = false;
            slot.wl_buffer
        };

        unsafe {
            if !xdg_surface.is_null() {
                let mut gargs = [
                    WlArgument::int(0),
                    WlArgument::int(0),
                    WlArgument::int(w as i32),
                    WlArgument::int(h as i32),
                ];
                self.marshal(xdg_surface, XDG_SURFACE_SET_WINDOW_GEOMETRY, core::ptr::null(), 0, &mut gargs);
            }
            let mut aargs = [WlArgument::obj(wl_buffer), WlArgument::int(0), WlArgument::int(0)];
            self.marshal(wl_surface, WL_SURFACE_ATTACH, core::ptr::null(), 0, &mut aargs);
            let mut dargs = [
                WlArgument::int(0),
                WlArgument::int(0),
                WlArgument::int(w as i32),
                WlArgument::int(h as i32),
            ];
            let dmg_op = if self.compositor_version >= 4 {
                WL_SURFACE_DAMAGE_BUFFER
            } else {
                WL_SURFACE_DAMAGE
            };
            self.marshal(wl_surface, dmg_op, core::ptr::null(), 0, &mut dargs);
            self.marshal(wl_surface, WL_SURFACE_COMMIT, core::ptr::null(), 0, &mut []);
            (self.wl_display_flush)(self.display);
        }
    }

    unsafe fn attach_xdg_role(&mut self, win_id: u64) {
        if self.xdg_wm_base.is_null() {
            return;
        }
        let (wl_surface, override_redirect, pos, content_size, top_inset, title, fullscreen_did) = {
            let Some(win) = self.windows.get(&win_id) else {
                return;
            };
            if !win.xdg_surface.is_null() {
                return;
            }
            (
                win.wl_surface,
                win.override_redirect,
                win.pos,
                win.content_size,
                win.top_inset,
                win.title.clone(),
                win.fullscreen_display_id,
            )
        };
        if wl_surface.is_null() {
            return;
        }

        let mut sargs = [WlArgument::new_id(), WlArgument::obj(wl_surface)];
        let xdg_surface = unsafe {
            self.marshal(
                self.xdg_wm_base,
                XDG_WM_BASE_GET_XDG_SURFACE,
                self.xdg.xdg_surface,
                0,
                &mut sargs,
            )
        };
        if xdg_surface.is_null() {
            return;
        }
        unsafe { self.add_dispatcher(xdg_surface, dispatch_xdg_surface) };
        self.xdg_surface_to_id.insert(xdg_surface as usize, win_id);

        let total_w = content_size.0.max(1) as i32;
        let total_h = content_size.1.saturating_add(top_inset).max(1) as i32;

        let mut xdg_toplevel = core::ptr::null_mut();
        let mut xdg_popup = core::ptr::null_mut();
        let mut decoration = core::ptr::null_mut();

        let parent_xdg = if override_redirect {
            self.last_active_toplevel
                .and_then(|pid| self.windows.get(&pid))
                .filter(|pw| !pw.xdg_surface.is_null() && pw.visible)
                .map(|pw| (pw.xdg_surface, pw.pos))
        } else {
            None
        };

        if let Some((parent_xdg_surface, parent_pos)) = parent_xdg {
            let mut pargs = [WlArgument::new_id()];
            let positioner = unsafe {
                self.marshal(
                    self.xdg_wm_base,
                    XDG_WM_BASE_CREATE_POSITIONER,
                    self.xdg.xdg_positioner,
                    0,
                    &mut pargs,
                )
            };
            if !positioner.is_null() {
                let rel_x = pos.0.saturating_sub(parent_pos.0);
                let rel_y = pos.1.saturating_sub(parent_pos.1);
                unsafe {
                    let mut sz = [WlArgument::int(total_w), WlArgument::int(total_h)];
                    self.marshal(positioner, XDG_POSITIONER_SET_SIZE, core::ptr::null(), 0, &mut sz);
                    let mut ar = [
                        WlArgument::int(rel_x),
                        WlArgument::int(rel_y),
                        WlArgument::int(1),
                        WlArgument::int(1),
                    ];
                    self.marshal(positioner, XDG_POSITIONER_SET_ANCHOR_RECT, core::ptr::null(), 0, &mut ar);
                    let mut an = [WlArgument::uint(XDG_POSITIONER_ANCHOR_TOP_LEFT)];
                    self.marshal(positioner, XDG_POSITIONER_SET_ANCHOR, core::ptr::null(), 0, &mut an);
                    let mut gr = [WlArgument::uint(XDG_POSITIONER_GRAVITY_BOTTOM_RIGHT)];
                    self.marshal(positioner, XDG_POSITIONER_SET_GRAVITY, core::ptr::null(), 0, &mut gr);
                    let mut ca = [WlArgument::uint(0x3f)]; // slide + flip + resize adjustments
                    self.marshal(
                        positioner,
                        XDG_POSITIONER_SET_CONSTRAINT_ADJUSTMENT,
                        core::ptr::null(),
                        0,
                        &mut ca,
                    );
                    let mut off = [WlArgument::int(0), WlArgument::int(0)];
                    self.marshal(positioner, XDG_POSITIONER_SET_OFFSET, core::ptr::null(), 0, &mut off);

                    let mut pop_args = [
                        WlArgument::new_id(),
                        WlArgument::obj(parent_xdg_surface),
                        WlArgument::obj(positioner),
                    ];
                    xdg_popup = self.marshal(
                        xdg_surface,
                        XDG_SURFACE_GET_POPUP,
                        self.xdg.xdg_popup,
                        0,
                        &mut pop_args,
                    );
                    self.marshal(
                        positioner,
                        XDG_POSITIONER_DESTROY,
                        core::ptr::null(),
                        WL_MARSHAL_FLAG_DESTROY,
                        &mut [],
                    );
                }
                if !xdg_popup.is_null() {
                    unsafe { self.add_dispatcher(xdg_popup, dispatch_xdg_popup) };
                    self.xdg_popup_to_id.insert(xdg_popup as usize, win_id);
                }
            }
        }

        if xdg_popup.is_null() {
            let mut targs = [WlArgument::new_id()];
            xdg_toplevel = unsafe {
                self.marshal(
                    xdg_surface,
                    XDG_SURFACE_GET_TOPLEVEL,
                    self.xdg.xdg_toplevel,
                    0,
                    &mut targs,
                )
            };
            if !xdg_toplevel.is_null() {
                unsafe { self.add_dispatcher(xdg_toplevel, dispatch_xdg_toplevel) };
                self.xdg_toplevel_to_id.insert(xdg_toplevel as usize, win_id);
                if let Ok(ctitle) = CString::new(title.as_str()) {
                    let mut a = [WlArgument::str(ctitle.as_ptr())];
                    unsafe {
                        self.marshal(xdg_toplevel, XDG_TOPLEVEL_SET_TITLE, core::ptr::null(), 0, &mut a);
                    }
                }
                let mut app_a = [WlArgument::str(c"macrun".as_ptr())];
                unsafe {
                    self.marshal(xdg_toplevel, XDG_TOPLEVEL_SET_APP_ID, core::ptr::null(), 0, &mut app_a);
                }
                if !override_redirect && fullscreen_did.is_none() && !self.decoration_manager.is_null() {
                    let mut dargs = [WlArgument::new_id(), WlArgument::obj(xdg_toplevel)];
                    decoration = unsafe {
                        self.marshal(
                            self.decoration_manager,
                            ZXDG_DECORATION_MANAGER_GET_TOPLEVEL_DECORATION,
                            self.xdg.zxdg_toplevel_decoration_v1,
                            0,
                            &mut dargs,
                        )
                    };
                    if !decoration.is_null() {
                        unsafe {
                            self.add_dispatcher(decoration, dispatch_decoration);
                            let mut mode = [WlArgument::uint(ZXDG_TOPLEVEL_DECORATION_MODE_SERVER_SIDE)];
                            self.marshal(
                                decoration,
                                ZXDG_TOPLEVEL_DECORATION_SET_MODE,
                                core::ptr::null(),
                                0,
                                &mut mode,
                            );
                        }
                    }
                }
                if let Some(did) = fullscreen_did {
                    let out_ptr = self
                        .output_infos
                        .get(did.saturating_sub(1) as usize)
                        .map(|r| r.proxy)
                        .unwrap_or(core::ptr::null_mut());
                    let mut fs_args = [WlArgument::obj(out_ptr)];
                    unsafe {
                        let _ = self.marshal(
                            xdg_toplevel,
                            XDG_TOPLEVEL_SET_FULLSCREEN,
                            core::ptr::null(),
                            0,
                            &mut fs_args,
                        );
                    }
                }
            }
        }

        if let Some(win) = self.windows.get_mut(&win_id) {
            win.xdg_surface = xdg_surface;
            win.xdg_toplevel = xdg_toplevel;
            win.xdg_popup = xdg_popup;
            win.decoration = decoration;
            win.configured = false;
        }

        // Initial empty commit to trigger xdg_surface::configure.
        unsafe {
            self.marshal(wl_surface, WL_SURFACE_COMMIT, core::ptr::null(), 0, &mut []);
            (self.wl_display_roundtrip)(self.display);
        }
    }

    unsafe fn detach_xdg_role(&mut self, win_id: u64) {
        let Some(win) = self.windows.get_mut(&win_id) else {
            return;
        };
        let deco = core::mem::replace(&mut win.decoration, core::ptr::null_mut());
        let popup = core::mem::replace(&mut win.xdg_popup, core::ptr::null_mut());
        let toplevel = core::mem::replace(&mut win.xdg_toplevel, core::ptr::null_mut());
        let xdg_surf = core::mem::replace(&mut win.xdg_surface, core::ptr::null_mut());
        let wl_surf = win.wl_surface;
        win.configured = false;

        if !popup.is_null() {
            self.xdg_popup_to_id.remove(&(popup as usize));
        }
        if !toplevel.is_null() {
            self.xdg_toplevel_to_id.remove(&(toplevel as usize));
        }
        if !xdg_surf.is_null() {
            self.xdg_surface_to_id.remove(&(xdg_surf as usize));
        }

        unsafe {
            if !deco.is_null() {
                self.marshal(deco, ZXDG_TOPLEVEL_DECORATION_DESTROY, core::ptr::null(), WL_MARSHAL_FLAG_DESTROY, &mut []);
            }
            if !popup.is_null() {
                self.marshal(popup, XDG_POPUP_DESTROY, core::ptr::null(), WL_MARSHAL_FLAG_DESTROY, &mut []);
            }
            if !toplevel.is_null() {
                self.marshal(toplevel, XDG_TOPLEVEL_DESTROY, core::ptr::null(), WL_MARSHAL_FLAG_DESTROY, &mut []);
            }
            if !xdg_surf.is_null() {
                self.marshal(xdg_surf, XDG_SURFACE_DESTROY, core::ptr::null(), WL_MARSHAL_FLAG_DESTROY, &mut []);
            }
            if !wl_surf.is_null() {
                let mut aargs = [WlArgument::obj(core::ptr::null_mut()), WlArgument::int(0), WlArgument::int(0)];
                self.marshal(wl_surf, WL_SURFACE_ATTACH, core::ptr::null(), 0, &mut aargs);
                self.marshal(wl_surf, WL_SURFACE_COMMIT, core::ptr::null(), 0, &mut []);
            }
            (self.wl_display_flush)(self.display);
        }
    }

    unsafe fn pump_nonblocking(&mut self) {
        unsafe {
            (self.wl_display_flush)(self.display);
            let _ = (self.wl_display_dispatch_pending)(self.display);
            while (self.wl_display_prepare_read)(self.display) != 0 {
                if (self.wl_display_dispatch_pending)(self.display) < 0 {
                    return;
                }
            }
            let _ = (self.wl_display_flush)(self.display);
            let mut pfd = PollFd {
                fd: self.fd,
                events: POLLIN,
                revents: 0,
            };
            let pr = poll(&raw mut pfd, 1, 0);
            if pr > 0 && (pfd.revents & POLLIN) != 0 {
                let _ = (self.wl_display_read_events)(self.display);
            } else {
                (self.wl_display_cancel_read)(self.display);
            }
            let _ = (self.wl_display_dispatch_pending)(self.display);
        }
    }
}

/// Basic evdev-to-X11 keysym fallback when `libxkbcommon.so.0` is unavailable.
fn evdev_fallback_keysym(evdev_key: u32, shift: bool) -> (u64, String) {
    let special = match evdev_key {
        1 => (0xff1b, "\x1b"),
        14 => (0xff08, "\x7f"),
        15 => (0xff09, "\t"),
        28 => (0xff0d, "\r"),
        57 => (0x0020, " "),
        102 => (0xff50, ""),
        103 => (0xff52, ""),
        104 => (0xff55, ""),
        105 => (0xff51, ""),
        106 => (0xff53, ""),
        107 => (0xff57, ""),
        108 => (0xff54, ""),
        109 => (0xff56, ""),
        111 => (0xffff, ""),
        _ => (0, ""),
    };
    if special.0 != 0 {
        return (special.0, special.1.to_string());
    }
    let ch = match evdev_key {
        2..=11 => {
            let unshifted = b"1234567890"[(evdev_key - 2) as usize] as char;
            let shifted = b"!@#$%^&*()"[(evdev_key - 2) as usize] as char;
            Some(if shift { shifted } else { unshifted })
        }
        16..=25 => {
            let c = b"qwertyuiop"[(evdev_key - 16) as usize] as char;
            Some(if shift { c.to_ascii_uppercase() } else { c })
        }
        30..=38 => {
            let c = b"asdfghjkl"[(evdev_key - 30) as usize] as char;
            Some(if shift { c.to_ascii_uppercase() } else { c })
        }
        44..=50 => {
            let c = b"zxcvbnm"[(evdev_key - 44) as usize] as char;
            Some(if shift { c.to_ascii_uppercase() } else { c })
        }
        12 => Some(if shift { '_' } else { '-' }),
        13 => Some(if shift { '+' } else { '=' }),
        26 => Some(if shift { '{' } else { '[' }),
        27 => Some(if shift { '}' } else { ']' }),
        39 => Some(if shift { ':' } else { ';' }),
        40 => Some(if shift { '"' } else { '\'' }),
        41 => Some(if shift { '~' } else { '`' }),
        43 => Some(if shift { '|' } else { '\\' }),
        51 => Some(if shift { '<' } else { ',' }),
        52 => Some(if shift { '>' } else { '.' }),
        53 => Some(if shift { '?' } else { '/' }),
        _ => None,
    };
    if let Some(c) = ch {
        (c as u64, c.to_string())
    } else {
        (0, String::new())
    }
}

// ---------------------------------------------------------------------------
// Initialization
// ---------------------------------------------------------------------------

fn init_wayland() -> Option<Box<WaylandState>> {
    // Require WAYLAND_DISPLAY or WAYLAND_SOCKET so we don't accidentally probe a
    // stale socket when the caller intentionally runs headless or X11-only.
    let has_wl_env = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
        || std::env::var_os("WAYLAND_SOCKET").is_some_and(|v| !v.is_empty());
    if !has_wl_env {
        return None;
    }

    const RTLD_LAZY: c_int = 1;
    let lib = unsafe { dlopen(c"libwayland-client.so.0".as_ptr(), RTLD_LAZY) };
    if lib.is_null() {
        return None;
    }

    unsafe {
        let wl_display_connect: FnWlDisplayConnect = load_sym(lib, c"wl_display_connect")?;
        let wl_display_get_fd: FnWlDisplayGetFd = load_sym(lib, c"wl_display_get_fd")?;
        let wl_display_flush: FnWlDisplayFlush = load_sym(lib, c"wl_display_flush")?;
        let wl_display_roundtrip: FnWlDisplayRoundtrip = load_sym(lib, c"wl_display_roundtrip")?;
        let wl_display_dispatch_pending: FnWlDisplayDispatchPending =
            load_sym(lib, c"wl_display_dispatch_pending")?;
        let wl_display_prepare_read: FnWlDisplayPrepareRead =
            load_sym(lib, c"wl_display_prepare_read")?;
        let wl_display_cancel_read: FnWlDisplayCancelRead =
            load_sym(lib, c"wl_display_cancel_read")?;
        let wl_display_read_events: FnWlDisplayReadEvents =
            load_sym(lib, c"wl_display_read_events")?;
        let wl_proxy_marshal_array_flags: FnWlProxyMarshalArrayFlags =
            load_sym(lib, c"wl_proxy_marshal_array_flags")?;
        let wl_proxy_add_dispatcher: FnWlProxyAddDispatcher =
            load_sym(lib, c"wl_proxy_add_dispatcher")?;
        let wl_proxy_get_version: FnWlProxyGetVersion = load_sym(lib, c"wl_proxy_get_version")?;

        let if_registry: *const WlInterface = dlsym(lib, c"wl_registry_interface".as_ptr()) as *const WlInterface;
        let if_compositor: *const WlInterface = dlsym(lib, c"wl_compositor_interface".as_ptr()) as *const WlInterface;
        let if_subcompositor: *const WlInterface = dlsym(lib, c"wl_subcompositor_interface".as_ptr()) as *const WlInterface;
        let if_subsurface: *const WlInterface = dlsym(lib, c"wl_subsurface_interface".as_ptr()) as *const WlInterface;
        let if_surface: *const WlInterface = dlsym(lib, c"wl_surface_interface".as_ptr()) as *const WlInterface;
        let if_shm: *const WlInterface = dlsym(lib, c"wl_shm_interface".as_ptr()) as *const WlInterface;
        let if_shm_pool: *const WlInterface = dlsym(lib, c"wl_shm_pool_interface".as_ptr()) as *const WlInterface;
        let if_buffer: *const WlInterface = dlsym(lib, c"wl_buffer_interface".as_ptr()) as *const WlInterface;
        let if_seat: *const WlInterface = dlsym(lib, c"wl_seat_interface".as_ptr()) as *const WlInterface;
        let if_pointer: *const WlInterface = dlsym(lib, c"wl_pointer_interface".as_ptr()) as *const WlInterface;
        let if_keyboard: *const WlInterface = dlsym(lib, c"wl_keyboard_interface".as_ptr()) as *const WlInterface;
        let if_output: *const WlInterface = dlsym(lib, c"wl_output_interface".as_ptr()) as *const WlInterface;
        if if_registry.is_null()
            || if_compositor.is_null()
            || if_surface.is_null()
            || if_shm.is_null()
            || if_shm_pool.is_null()
            || if_buffer.is_null()
            || if_seat.is_null()
            || if_pointer.is_null()
            || if_keyboard.is_null()
            || if_output.is_null()
        {
            return None;
        }

        let display = wl_display_connect(core::ptr::null());
        if display.is_null() {
            return None;
        }
        let fd = wl_display_get_fd(display);

        // Optional libwayland-egl.so.1 for OpenGL/CGL subsurfaces
        let egl_lib = dlopen(c"libwayland-egl.so.1".as_ptr(), RTLD_LAZY);
        let wl_egl = if !egl_lib.is_null() {
            (|| -> Option<WlEglFns> {
                Some(WlEglFns {
                    window_create: load_sym(egl_lib, c"wl_egl_window_create")?,
                    window_destroy: load_sym(egl_lib, c"wl_egl_window_destroy")?,
                    window_resize: load_sym(egl_lib, c"wl_egl_window_resize")?,
                })
            })()
        } else {
            None
        };

        // Optional libxkbcommon.so.0 for full XKB keymap translation
        let xkb_lib = dlopen(c"libxkbcommon.so.0".as_ptr(), RTLD_LAZY);
        let xkb_fns = if !xkb_lib.is_null() {
            (|| -> Option<XkbFns> {
                Some(XkbFns {
                    context_new: load_sym(xkb_lib, c"xkb_context_new")?,
                    _context_unref: load_sym(xkb_lib, c"xkb_context_unref")?,
                    keymap_new_from_string: load_sym(xkb_lib, c"xkb_keymap_new_from_string")?,
                    keymap_unref: load_sym(xkb_lib, c"xkb_keymap_unref")?,
                    state_new: load_sym(xkb_lib, c"xkb_state_new")?,
                    state_unref: load_sym(xkb_lib, c"xkb_state_unref")?,
                    state_update_mask: load_sym(xkb_lib, c"xkb_state_update_mask")?,
                    state_key_get_one_sym: load_sym(xkb_lib, c"xkb_state_key_get_one_sym")?,
                    state_key_get_utf8: load_sym(xkb_lib, c"xkb_state_key_get_utf8")?,
                    state_mod_name_is_active: load_sym(xkb_lib, c"xkb_state_mod_name_is_active")?,
                })
            })()
        } else {
            None
        };
        let xkb_ctx = xkb_fns
            .as_ref()
            .map(|f| (f.context_new)(0))
            .unwrap_or(core::ptr::null_mut());

        let xdg = build_xdg_interfaces(if_surface, if_seat, if_output);

        let mut state = Box::new(WaylandState {
            display,
            fd,
            wl_display_flush,
            wl_display_roundtrip,
            wl_display_dispatch_pending,
            wl_display_prepare_read,
            wl_display_cancel_read,
            wl_display_read_events,
            wl_proxy_marshal_array_flags,
            wl_proxy_add_dispatcher,
            wl_proxy_get_version,
            if_compositor,
            if_subcompositor,
            if_subsurface,
            if_surface,
            if_shm,
            if_shm_pool,
            if_buffer,
            if_seat,
            if_pointer,
            if_keyboard,
            if_output,
            xdg,
            wl_egl,
            xkb_fns,
            xkb_ctx,
            xkb_keymap: core::ptr::null_mut(),
            xkb_state: core::ptr::null_mut(),
            registry: core::ptr::null_mut(),
            compositor: core::ptr::null_mut(),
            compositor_version: 1,
            subcompositor: core::ptr::null_mut(),
            shm: core::ptr::null_mut(),
            xdg_wm_base: core::ptr::null_mut(),
            decoration_manager: core::ptr::null_mut(),
            seat: core::ptr::null_mut(),
            pointer: core::ptr::null_mut(),
            keyboard: core::ptr::null_mut(),
            outputs: Vec::new(),
            output_infos: Vec::new(),
            screen_width: 1920,
            screen_height: 1080,
            next_win_id: 1,
            windows: HashMap::new(),
            surface_to_id: HashMap::new(),
            xdg_surface_to_id: HashMap::new(),
            xdg_toplevel_to_id: HashMap::new(),
            xdg_popup_to_id: HashMap::new(),
            gl_subsurfaces: HashMap::new(),
            pointer_focus_win: None,
            pointer_x: 0,
            pointer_y: 0,
            keyboard_focus_win: None,
            last_active_toplevel: None,
            mod_state: 0,
            events: Vec::new(),
        });

        let mut reg_args = [WlArgument::new_id()];
        let reg = state.marshal(display, WL_DISPLAY_GET_REGISTRY, if_registry, 0, &mut reg_args);
        if reg.is_null() {
            return None;
        }
        state.registry = reg;
        state.add_dispatcher(reg, dispatch_registry);

        // Two roundtrips: 1st discovers globals (compositor, shm, xdg_wm_base, seat, outputs),
        // 2nd receives wl_output::mode and wl_seat::capabilities (+ keymap).
        (state.wl_display_roundtrip)(display);
        (state.wl_display_roundtrip)(display);

        if state.compositor.is_null() || state.shm.is_null() || state.xdg_wm_base.is_null() {
            return None;
        }

        if std::env::var("MACRUN_TRACE_GUI").is_ok() {
            eprintln!(
                "[macrun-gui] Wayland initialized ({}x{}, subcompositor={}, deco={}, wl_egl={}, xkb={})",
                state.screen_width,
                state.screen_height,
                !state.subcompositor.is_null(),
                !state.decoration_manager.is_null(),
                state.wl_egl.is_some(),
                !state.xkb_ctx.is_null(),
            );
        }

        Some(state)
    }
}

fn with_wayland<R>(f: impl FnOnce(&mut WaylandState) -> R) -> Option<R> {
    let mut guard = WAYLAND.lock().unwrap();
    let slot = guard.get_or_insert_with(init_wayland);
    slot.as_deref_mut().map(f)
}

/// Returns `true` if a live Wayland compositor connection can be established.
pub fn is_available() -> bool {
    with_wayland(|_| true).unwrap_or(false)
}

/// Return the raw `struct wl_display *` pointer when Wayland is initialized.
pub fn wayland_display_ptr() -> Option<*mut c_void> {
    with_wayland(|st| st.display)
}

/// Query host primary screen dimensions (falls back to 1920x1080 when headless).
pub fn screen_dimensions() -> (f64, f64) {
    with_wayland(|st| (st.screen_width as f64, st.screen_height as f64)).unwrap_or((1920.0, 1080.0))
}

/// Enumerate all connected Wayland `wl_output` displays with geometry, refresh rate, and names.
pub fn list_displays() -> Vec<HostDisplayInfo> {
    with_wayland(|st| {
        if st.output_infos.is_empty() {
            return vec![HostDisplayInfo {
                display_id: 1,
                name: "Built-in Display".to_string(),
                make: String::new(),
                model: String::new(),
                x: 0,
                y: 0,
                width: st.screen_width.max(640) as u32,
                height: st.screen_height.max(480) as u32,
                refresh_hz: 60.0,
                phys_w_mm: 508,
                phys_h_mm: 286,
                scale: 1.0,
                is_main: true,
            }];
        }
        st.output_infos
            .iter()
            .enumerate()
            .map(|(i, rec)| {
                let mut info = rec.info.clone();
                info.display_id = (i as u32) + 1;
                info.is_main = i == 0;
                if !info.model.is_empty() && !info.name.contains(&info.model) {
                    let clean_model = info
                        .model
                        .strip_prefix(&format!("{}-", info.name))
                        .unwrap_or(&info.model);
                    info.name = format!("{} ({})", info.name, clean_model);
                }
                info
            })
            .collect()
    })
    .unwrap_or_default()
}

/// Request `xdg_toplevel::set_fullscreen` onto a specific Wayland display (`display_id` 1-based).
pub fn set_window_fullscreen_on_display(win_id: u64, display_id: u32) {
    let _ = with_wayland(|st| unsafe {
        let out_ptr = st
            .output_infos
            .get(display_id.saturating_sub(1) as usize)
            .map(|r| r.proxy)
            .unwrap_or(core::ptr::null_mut());
        let (xdg_toplevel, wl_surface) = if let Some(win) = st.windows.get_mut(&win_id) {
            win.fullscreen_display_id = Some(display_id);
            (win.xdg_toplevel, win.wl_surface)
        } else {
            return;
        };
        if !xdg_toplevel.is_null() {
            let mut args = [WlArgument::obj(out_ptr)];
            let _ = st.marshal(
                xdg_toplevel,
                XDG_TOPLEVEL_SET_FULLSCREEN,
                core::ptr::null(),
                0,
                &mut args,
            );
            if !wl_surface.is_null() {
                let _ = st.marshal(wl_surface, WL_SURFACE_COMMIT, core::ptr::null(), 0, &mut []);
            }
            (st.wl_display_roundtrip)(st.display);
        }
    });
}

/// Show a window directly in fullscreen on a specific Wayland display (`display_id` 1-based).
/// Issues `xdg_toplevel::set_fullscreen` before the initial xdg-shell commit so compositors
/// (such as KWin/Mutter) map the surface fullscreen on the exact target output immediately.
pub fn show_window_fullscreen_on_display(win_id: u64, display_id: u32) {
    let _ = with_wayland(|st| unsafe {
        let need_reattach = if let Some(win) = st.windows.get_mut(&win_id) {
            let prev = win.fullscreen_display_id;
            win.fullscreen_display_id = Some(display_id);
            win.visible = true;
            !win.xdg_surface.is_null() && prev != Some(display_id)
        } else {
            return;
        };
        if need_reattach {
            st.detach_xdg_role(win_id);
        }
        let needs_role = st
            .windows
            .get(&win_id)
            .is_some_and(|w| w.xdg_surface.is_null());
        if std::env::var("MACRUN_TRACE_GUI").is_ok() {
            eprintln!(
                "[macrun-gui] Wayland show_window_fullscreen(id={win_id}, display_id={display_id}, needs_role={needs_role})"
            );
        }
        if needs_role {
            st.attach_xdg_role(win_id);
        }
        st.commit_window_canvas(win_id);
    });
}

/// Exit fullscreen for a Wayland toplevel window.
pub fn unset_window_fullscreen(win_id: u64) {
    let _ = with_wayland(|st| unsafe {
        let (xdg_toplevel, wl_surface) = if let Some(win) = st.windows.get_mut(&win_id) {
            win.fullscreen_display_id = None;
            (win.xdg_toplevel, win.wl_surface)
        } else {
            return;
        };
        if !xdg_toplevel.is_null() {
            let _ = st.marshal(
                xdg_toplevel,
                XDG_TOPLEVEL_UNSET_FULLSCREEN,
                core::ptr::null(),
                0,
                &mut [],
            );
            if !wl_surface.is_null() {
                let _ = st.marshal(wl_surface, WL_SURFACE_COMMIT, core::ptr::null(), 0, &mut []);
            }
            (st.wl_display_flush)(st.display);
        }
    });
}

pub fn create_window(x: i32, y: i32, w: u32, h: u32, title: &str) -> u64 {
    create_window_ex(x, y, w, h, title, false, 0)
}

pub fn create_window_ex(
    x: i32,
    y: i32,
    content_w: u32,
    content_h: u32,
    title: &str,
    override_redirect: bool,
    top_inset: u32,
) -> u64 {
    with_wayland(|st| unsafe {
        let mut sargs = [WlArgument::new_id()];
        let wl_surface = st.marshal(
            st.compositor,
            WL_COMPOSITOR_CREATE_SURFACE,
            st.if_surface,
            0,
            &mut sargs,
        );
        if wl_surface.is_null() {
            return 0;
        }
        let id = st.next_win_id;
        st.next_win_id += 1;
        let cw = content_w.max(1);
        let ch = content_h.max(1);
        let mut win = WlWindow {
            wl_surface,
            xdg_surface: core::ptr::null_mut(),
            xdg_toplevel: core::ptr::null_mut(),
            xdg_popup: core::ptr::null_mut(),
            decoration: core::ptr::null_mut(),
            override_redirect,
            visible: false,
            configured: false,
            dirty: true,
            pos: (x, y),
            content_size: (cw, ch),
            pending_config_size: None,
            top_inset,
            title: title.to_string(),
            fullscreen_display_id: None,
            canvas: Vec::new(),
            canvas_w: 0,
            canvas_h: 0,
            buffers: Vec::new(),
        };
        WaylandState::ensure_canvas(&mut win);
        st.surface_to_id.insert(wl_surface as usize, id);
        st.windows.insert(id, win);
        if std::env::var("MACRUN_TRACE_GUI").is_ok() {
            eprintln!(
                "[macrun-gui] Wayland create_window_ex(id={id}, pos=({x},{y}), {cw}x{ch}, top_inset={top_inset}, override_redirect={override_redirect}, title={title:?})"
            );
        }
        id
    })
    .unwrap_or(0)
}

pub fn show_window(win_id: u64) {
    let _ = with_wayland(|st| unsafe {
        let Some(win) = st.windows.get_mut(&win_id) else {
            return;
        };
        win.visible = true;
        let needs_role = win.xdg_surface.is_null();
        if std::env::var("MACRUN_TRACE_GUI").is_ok() {
            eprintln!("[macrun-gui] Wayland show_window(id={win_id}, needs_role={needs_role})");
        }
        if needs_role {
            st.attach_xdg_role(win_id);
        }
        st.commit_window_canvas(win_id);
    });
}

pub fn hide_window(win_id: u64) {
    let _ = with_wayland(|st| unsafe {
        if let Some(win) = st.windows.get_mut(&win_id) {
            win.visible = false;
        }
        st.detach_xdg_role(win_id);
    });
}

pub fn resize_window(win_id: u64, w: u32, h: u32) {
    let _ = with_wayland(|st| unsafe {
        let should_commit = if let Some(win) = st.windows.get_mut(&win_id) {
            let cw = w.max(1);
            let ch = h.max(1);
            win.content_size = (cw, ch);
            WaylandState::ensure_canvas(win);
            win.dirty = true;
            win.visible && win.configured
        } else {
            false
        };
        if should_commit {
            st.commit_window_canvas(win_id);
        }
    });
}

pub fn set_window_frame(win_id: u64, x: i32, y: i32, content_w: u32, content_h: u32) {
    let _ = with_wayland(|st| unsafe {
        let should_commit = if let Some(win) = st.windows.get_mut(&win_id) {
            let cw = content_w.max(1);
            let ch = content_h.max(1);
            win.pos = (x, y);
            win.content_size = (cw, ch);
            WaylandState::ensure_canvas(win);
            win.dirty = true;
            win.visible && win.configured
        } else {
            false
        };
        if should_commit {
            st.commit_window_canvas(win_id);
        }
    });
}

pub fn set_transient_for(win_id: u64, parent_win_id: u64) {
    let _ = with_wayland(|st| unsafe {
        let child_tl = st.windows.get(&win_id).map(|w| w.xdg_toplevel).unwrap_or(core::ptr::null_mut());
        let parent_tl = st
            .windows
            .get(&parent_win_id)
            .map(|w| w.xdg_toplevel)
            .unwrap_or(core::ptr::null_mut());
        if !child_tl.is_null() && !parent_tl.is_null() && child_tl != parent_tl {
            let mut args = [WlArgument::obj(parent_tl)];
            st.marshal(child_tl, XDG_TOPLEVEL_SET_PARENT, core::ptr::null(), 0, &mut args);
            (st.wl_display_flush)(st.display);
        }
    });
}

pub fn set_window_top_inset(win_id: u64, top_inset: u32) {
    let _ = with_wayland(|st| unsafe {
        let should_commit = if let Some(win) = st.windows.get_mut(&win_id) {
            let old = win.top_inset;
            win.top_inset = top_inset;
            if old != top_inset {
                WaylandState::ensure_canvas(win);
                win.dirty = true;
                win.visible && win.configured
            } else {
                false
            }
        } else {
            false
        };
        if should_commit {
            st.commit_window_canvas(win_id);
        }
    });
}

pub fn window_top_inset(win_id: u64) -> u32 {
    with_wayland(|st| st.windows.get(&win_id).map(|w| w.top_inset).unwrap_or(0)).unwrap_or(0)
}

pub fn window_content_size(win_id: u64) -> Option<(u32, u32)> {
    with_wayland(|st| st.windows.get(&win_id).map(|w| w.content_size)).flatten()
}

pub fn get_window_root_pos(win_id: u64) -> Option<(i32, i32)> {
    // Wayland does not expose global window coordinates; return the tracked logical origin.
    with_wayland(|st| st.windows.get(&win_id).map(|w| w.pos)).flatten()
}

pub fn set_window_title(win_id: u64, title: &str) {
    let _ = with_wayland(|st| unsafe {
        let toplevel = if let Some(win) = st.windows.get_mut(&win_id) {
            win.title = title.to_string();
            win.xdg_toplevel
        } else {
            core::ptr::null_mut()
        };
        if !toplevel.is_null() {
            if let Ok(ctitle) = CString::new(title) {
                let mut args = [WlArgument::str(ctitle.as_ptr())];
                st.marshal(toplevel, XDG_TOPLEVEL_SET_TITLE, core::ptr::null(), 0, &mut args);
                (st.wl_display_flush)(st.display);
            }
        }
    });
}

pub fn destroy_window(win_id: u64) {
    let _ = with_wayland(|st| unsafe {
        st.detach_xdg_role(win_id);
        if let Some(win) = st.windows.remove(&win_id) {
            st.surface_to_id.remove(&(win.wl_surface as usize));
            if st.pointer_focus_win == Some(win_id) {
                st.pointer_focus_win = None;
            }
            if st.keyboard_focus_win == Some(win_id) {
                st.keyboard_focus_win = None;
            }
            if st.last_active_toplevel == Some(win_id) {
                st.last_active_toplevel = None;
            }
            for buf in win.buffers {
                st.destroy_shm_buffer(buf);
            }
            if !win.wl_surface.is_null() {
                st.marshal(
                    win.wl_surface,
                    WL_SURFACE_DESTROY,
                    core::ptr::null(),
                    WL_MARSHAL_FLAG_DESTROY,
                    &mut [],
                );
            }
            (st.wl_display_flush)(st.display);
        }
    });
}

// ---------------------------------------------------------------------------
// OpenGL/EGL child subsurface support (wl_subsurface + wl_egl_window)
// ---------------------------------------------------------------------------

pub fn create_gl_child_window(
    parent_win_id: u64,
    _visual_id: u32,
    x: i32,
    y: i32,
    w: u32,
    h: u32,
) -> Option<u64> {
    with_wayland(|st| unsafe {
        if st.subcompositor.is_null() {
            return None;
        }
        let wl_egl = st.wl_egl.as_ref()?;
        let parent_win = st.windows.get(&parent_win_id)?;
        let parent_surface = parent_win.wl_surface;
        let top_inset = parent_win.top_inset;
        if parent_surface.is_null() {
            return None;
        }

        let mut sargs = [WlArgument::new_id()];
        let sub_wl_surface = st.marshal(
            st.compositor,
            WL_COMPOSITOR_CREATE_SURFACE,
            st.if_surface,
            0,
            &mut sargs,
        );
        if sub_wl_surface.is_null() {
            return None;
        }

        let mut sub_args = [
            WlArgument::new_id(),
            WlArgument::obj(sub_wl_surface),
            WlArgument::obj(parent_surface),
        ];
        let wl_subsurface = st.marshal(
            st.subcompositor,
            WL_SUBCOMPOSITOR_GET_SUBSURFACE,
            st.if_subsurface,
            0,
            &mut sub_args,
        );
        if wl_subsurface.is_null() {
            st.marshal(sub_wl_surface, WL_SURFACE_DESTROY, core::ptr::null(), WL_MARSHAL_FLAG_DESTROY, &mut []);
            return None;
        }

        // Desync so eglSwapBuffers presents immediately without waiting for parent commit.
        st.marshal(wl_subsurface, WL_SUBSURFACE_SET_DESYNC, core::ptr::null(), 0, &mut []);
        let mut pos_args = [
            WlArgument::int(x),
            WlArgument::int(y.saturating_add(top_inset as i32)),
        ];
        st.marshal(wl_subsurface, WL_SUBSURFACE_SET_POSITION, core::ptr::null(), 0, &mut pos_args);

        let cw = w.max(1);
        let ch = h.max(1);
        let wl_egl_window = (wl_egl.window_create)(sub_wl_surface, cw as c_int, ch as c_int);
        if wl_egl_window.is_null() {
            st.marshal(wl_subsurface, WL_SUBSURFACE_DESTROY, core::ptr::null(), WL_MARSHAL_FLAG_DESTROY, &mut []);
            st.marshal(sub_wl_surface, WL_SURFACE_DESTROY, core::ptr::null(), WL_MARSHAL_FLAG_DESTROY, &mut []);
            return None;
        }

        st.marshal(parent_surface, WL_SURFACE_COMMIT, core::ptr::null(), 0, &mut []);
        (st.wl_display_flush)(st.display);

        let handle = wl_egl_window as usize as u64;
        st.gl_subsurfaces.insert(
            handle,
            GlSubsurface {
                wl_surface: sub_wl_surface,
                wl_subsurface,
                wl_egl_window,
                parent_win_id,
                x,
                y,
                w: cw,
                h: ch,
            },
        );
        Some(handle)
    })
    .flatten()
}

pub fn map_gl_child_window(child_handle: u64) {
    if child_handle == 0 {
        return;
    }
    let _ = with_wayland(|st| unsafe {
        if let Some(sub) = st.gl_subsurfaces.get(&child_handle) {
            if let Some(parent) = st.windows.get(&sub.parent_win_id) {
                let mut pos_args = [
                    WlArgument::int(sub.x),
                    WlArgument::int(sub.y.saturating_add(parent.top_inset as i32)),
                ];
                st.marshal(sub.wl_subsurface, WL_SUBSURFACE_SET_POSITION, core::ptr::null(), 0, &mut pos_args);
                st.marshal(parent.wl_surface, WL_SURFACE_COMMIT, core::ptr::null(), 0, &mut []);
                (st.wl_display_flush)(st.display);
            }
        }
    });
}

pub fn unmap_gl_child_window(child_handle: u64) {
    if child_handle == 0 {
        return;
    }
    let _ = with_wayland(|st| unsafe {
        if let Some(sub) = st.gl_subsurfaces.get(&child_handle) {
            let mut aargs = [WlArgument::obj(core::ptr::null_mut()), WlArgument::int(0), WlArgument::int(0)];
            st.marshal(sub.wl_surface, WL_SURFACE_ATTACH, core::ptr::null(), 0, &mut aargs);
            st.marshal(sub.wl_surface, WL_SURFACE_COMMIT, core::ptr::null(), 0, &mut []);
            (st.wl_display_flush)(st.display);
        }
    });
}

pub fn update_gl_child_window(
    child_handle: u64,
    parent_win_id: u64,
    x: i32,
    y: i32,
    w: u32,
    h: u32,
) {
    if child_handle == 0 {
        return;
    }
    let _ = with_wayland(|st| unsafe {
        let top_inset = st.windows.get(&parent_win_id).map(|p| p.top_inset).unwrap_or(0);
        let parent_surface = st
            .windows
            .get(&parent_win_id)
            .map(|p| p.wl_surface)
            .unwrap_or(core::ptr::null_mut());
        let resize_fn = st.wl_egl.as_ref().map(|e| e.window_resize);
        if let Some(sub) = st.gl_subsurfaces.get_mut(&child_handle) {
            sub.x = x;
            sub.y = y;
            sub.w = w.max(1);
            sub.h = h.max(1);
            let mut pos_args = [
                WlArgument::int(x),
                WlArgument::int(y.saturating_add(top_inset as i32)),
            ];
            let sub_proxy = sub.wl_subsurface;
            let egl_win = sub.wl_egl_window;
            let cw = sub.w as c_int;
            let ch = sub.h as c_int;
            st.marshal(sub_proxy, WL_SUBSURFACE_SET_POSITION, core::ptr::null(), 0, &mut pos_args);
            if let Some(resize) = resize_fn {
                resize(egl_win, cw, ch, 0, 0);
            }
            if !parent_surface.is_null() {
                st.marshal(parent_surface, WL_SURFACE_COMMIT, core::ptr::null(), 0, &mut []);
            }
            (st.wl_display_flush)(st.display);
        }
    });
}

pub fn destroy_gl_child_window(child_handle: u64) {
    if child_handle == 0 {
        return;
    }
    let _ = with_wayland(|st| unsafe {
        if let Some(sub) = st.gl_subsurfaces.remove(&child_handle) {
            if let Some(ref egl) = st.wl_egl {
                (egl.window_destroy)(sub.wl_egl_window);
            }
            st.marshal(sub.wl_subsurface, WL_SUBSURFACE_DESTROY, core::ptr::null(), WL_MARSHAL_FLAG_DESTROY, &mut []);
            st.marshal(sub.wl_surface, WL_SURFACE_DESTROY, core::ptr::null(), WL_MARSHAL_FLAG_DESTROY, &mut []);
            (st.wl_display_flush)(st.display);
        }
    });
}

// ---------------------------------------------------------------------------
// Pixel presentation & capture
// ---------------------------------------------------------------------------

fn blit_into_canvas(
    win: &mut WlWindow,
    dest_x: i32,
    dest_y: i32,
    width: u32,
    height: u32,
    bytes_per_row: u32,
    pixels: *const u8,
) {
    WaylandState::ensure_canvas(win);
    let cw = win.canvas_w as i32;
    let ch = win.canvas_h as i32;
    let src_bpr = bytes_per_row as usize;
    let dst_bpr = (win.canvas_w as usize) * 4;
    for row in 0..height as i32 {
        let dy = dest_y + row;
        if dy < 0 || dy >= ch {
            continue;
        }
        let start_x = dest_x.max(0);
        let end_x = (dest_x + width as i32).min(cw);
        if start_x >= end_x {
            continue;
        }
        let src_col = (start_x - dest_x) as usize;
        let copy_bytes = ((end_x - start_x) as usize) * 4;
        let src_off = (row as usize) * src_bpr + src_col * 4;
        let dst_off = (dy as usize) * dst_bpr + (start_x as usize) * 4;
        if dst_off + copy_bytes <= win.canvas.len() {
            let src_slice = unsafe { core::slice::from_raw_parts(pixels.add(src_off), copy_bytes) };
            win.canvas[dst_off..dst_off + copy_bytes].copy_from_slice(src_slice);
        }
    }
    win.dirty = true;
}

/// Blit a 32-bit BGRA pixel buffer at `(dest_x, dest_y)` inside a Wayland window.
pub fn present_bgra_region(
    win_id: u64,
    dest_x: i32,
    dest_y: i32,
    width: u32,
    height: u32,
    bytes_per_row: u32,
    pixels: *mut u8,
) {
    if pixels.is_null() || width == 0 || height == 0 {
        return;
    }
    let _ = with_wayland(|st| unsafe {
        if let Some(win) = st.windows.get_mut(&win_id) {
            blit_into_canvas(win, dest_x, dest_y, width, height, bytes_per_row, pixels);
        }
        st.commit_window_canvas(win_id);
    });
}

/// Scale-blit a BGRA frame into `win.canvas` preserving aspect ratio, centered on opaque black
/// when `(width, height)` differs from the compositor's configured canvas size (e.g., 1920x1080
/// video on a 3440x1440 fullscreen display).
fn blit_fit_into_canvas(
    win: &mut WlWindow,
    width: u32,
    height: u32,
    bytes_per_row: u32,
    pixels: *const u8,
) {
    WaylandState::ensure_canvas(win);
    let top_inset = win.top_inset as i32;
    let cw = win.canvas_w;
    let ch = win.canvas_h.saturating_sub(win.top_inset);
    if cw == 0 || ch == 0 || width == 0 || height == 0 {
        return;
    }
    if cw == width && ch == height {
        blit_into_canvas(win, 0, top_inset, width, height, bytes_per_row, pixels);
        return;
    }

    // Fill active region with opaque black for clean letterbox/pillarbox
    let dst_bpr = (win.canvas_w as usize) * 4;
    let start_row = win.top_inset as usize;
    let end_row = (start_row + ch as usize).min(win.canvas_h as usize);
    for row in start_row..end_row {
        let base = row * dst_bpr;
        for px in win.canvas[base..base + dst_bpr].chunks_exact_mut(4) {
            px[0] = 0;
            px[1] = 0;
            px[2] = 0;
            px[3] = 0xFF;
        }
    }

    // Compute aspect-preserving target rectangle centered inside (cw, ch)
    let scale = (cw as f64 / width as f64).min(ch as f64 / height as f64);
    let dst_w = ((width as f64 * scale).round() as u32).clamp(1, cw);
    let dst_h = ((height as f64 * scale).round() as u32).clamp(1, ch);
    let off_x = ((cw - dst_w) / 2) as usize;
    let off_y = start_row + ((ch - dst_h) / 2) as usize;

    let src_bpr = bytes_per_row as usize;
    let src_total = src_bpr.saturating_mul(height as usize);
    let src_slice = unsafe { core::slice::from_raw_parts(pixels, src_total) };

    // Precompute X source offsets in bytes for fast inner loop
    let mut x_map: Vec<usize> = Vec::with_capacity(dst_w as usize);
    for dx in 0..dst_w as usize {
        let sx = ((dx as u64 * width as u64) / dst_w as u64).min((width - 1) as u64) as usize;
        x_map.push(sx * 4);
    }

    for dy in 0..dst_h as usize {
        let sy = ((dy as u64 * height as u64) / dst_h as u64).min((height - 1) as u64) as usize;
        let src_row = sy * src_bpr;
        let dst_row = (off_y + dy) * dst_bpr + off_x * 4;
        if dst_row + (dst_w as usize) * 4 > win.canvas.len() {
            continue;
        }
        for (dx, &sx_off) in x_map.iter().enumerate() {
            let s = src_row + sx_off;
            let d = dst_row + dx * 4;
            if s + 4 <= src_slice.len() {
                win.canvas[d] = src_slice[s];
                win.canvas[d + 1] = src_slice[s + 1];
                win.canvas[d + 2] = src_slice[s + 2];
                win.canvas[d + 3] = 0xFF;
            }
        }
    }
    win.dirty = true;
}

/// Blit a 32-bit BGRA video frame to a Wayland stage window, scaling and centering on black
/// whenever the compositor's fullscreen surface size differs from `(width, height)`.
pub fn present_bgra_fit(win_id: u64, width: u32, height: u32, bytes_per_row: u32, pixels: *mut u8) {
    if pixels.is_null() || width == 0 || height == 0 {
        return;
    }
    let _ = with_wayland(|st| unsafe {
        let _ = (st.wl_display_dispatch_pending)(st.display);
        if let Some(win) = st.windows.get_mut(&win_id) {
            blit_fit_into_canvas(win, width, height, bytes_per_row, pixels);
        }
        st.commit_window_canvas(win_id);
    });
}

/// Blit a 32-bit BGRA pixel buffer to a Wayland window below any top menu inset.
pub fn present_bgra(win_id: u64, width: u32, height: u32, bytes_per_row: u32, pixels: *mut u8) {
    if pixels.is_null() || width == 0 || height == 0 {
        return;
    }
    let _ = with_wayland(|st| unsafe {
        let _ = (st.wl_display_dispatch_pending)(st.display);
        if let Some(win) = st.windows.get_mut(&win_id) {
            let top_inset = win.top_inset as i32;
            blit_into_canvas(win, 0, top_inset, width, height, bytes_per_row, pixels);
            if let Ok(dump_dir) = std::env::var("MACRUN_DUMP_FRAMES_DIR") {
                if !dump_dir.is_empty() {
                    static DUMP_COUNTS: Mutex<Option<HashMap<u64, u32>>> = Mutex::new(None);
                    let count = {
                        let mut g = DUMP_COUNTS.lock().unwrap();
                        let m = g.get_or_insert_with(HashMap::new);
                        let c = m.entry(win_id).or_insert(0);
                        *c += 1;
                        *c
                    };
                    if count <= 8 {
                        let _ = std::fs::create_dir_all(&dump_dir);
                        let slice = core::slice::from_raw_parts(
                            pixels,
                            (bytes_per_row as usize).saturating_mul(height as usize),
                        );
                        let mut rgb = Vec::with_capacity((width as usize) * (height as usize) * 3 + 32);
                        let header = format!("P6\n{width} {height}\n255\n");
                        rgb.extend_from_slice(header.as_bytes());
                        for y in 0..height as usize {
                            let row_off = y * (bytes_per_row as usize);
                            for x in 0..width as usize {
                                let p = row_off + x * 4;
                                if p + 3 <= slice.len() {
                                    rgb.push(slice[p + 2]);
                                    rgb.push(slice[p + 1]);
                                    rgb.push(slice[p]);
                                }
                            }
                        }
                        let out_path = std::path::Path::new(&dump_dir)
                            .join(format!("win_{win_id}_frame_{count}.ppm"));
                        let _ = std::fs::write(out_path, rgb);
                    }
                }
            }
        }
        st.commit_window_canvas(win_id);
    });
}

/// Capture the visible content region of `win_id` as tightly packed 32-bit BGRA bytes.
pub fn capture_window_bgra(win_id: u64) -> Option<(u32, u32, Vec<u8>)> {
    with_wayland(|st| {
        let win = st.windows.get(&win_id)?;
        if !win.visible || win.canvas_w == 0 || win.canvas_h <= win.top_inset {
            return None;
        }
        let cap_w = win.canvas_w;
        let cap_h = win.canvas_h.saturating_sub(win.top_inset);
        let stride = (cap_w as usize) * 4;
        let start = (win.top_inset as usize) * stride;
        let end = start + (cap_h as usize) * stride;
        if end > win.canvas.len() {
            return None;
        }
        Some((cap_w, cap_h, win.canvas[start..end].to_vec()))
    })
    .flatten()
}

/// Drain pending Wayland events without blocking and translate them into `X11Event`s.
pub fn pump_events() -> Vec<X11Event> {
    with_wayland(|st| unsafe {
        st.pump_nonblocking();
        core::mem::take(&mut st.events)
    })
    .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::x11_backend::{BackendPreference, parse_backend_preference};

    #[test]
    fn backend_preference_parsing() {
        assert_eq!(parse_backend_preference(None), BackendPreference::Auto);
        assert_eq!(parse_backend_preference(Some("")), BackendPreference::Auto);
        assert_eq!(parse_backend_preference(Some("auto")), BackendPreference::Auto);
        assert_eq!(parse_backend_preference(Some("wayland")), BackendPreference::Wayland);
        assert_eq!(parse_backend_preference(Some("  WL  ")), BackendPreference::Wayland);
        assert_eq!(parse_backend_preference(Some("x11")), BackendPreference::X11);
        assert_eq!(parse_backend_preference(Some("XWayland")), BackendPreference::X11);
        assert_eq!(parse_backend_preference(Some("headless")), BackendPreference::Headless);
        assert_eq!(parse_backend_preference(Some("none")), BackendPreference::Headless);
    }

    #[test]
    fn blit_fit_into_canvas_pillarboxes_16_9_on_21_9_display() {
        let mut win = WlWindow {
            wl_surface: core::ptr::null_mut(),
            xdg_surface: core::ptr::null_mut(),
            xdg_toplevel: core::ptr::null_mut(),
            xdg_popup: core::ptr::null_mut(),
            decoration: core::ptr::null_mut(),
            override_redirect: false,
            visible: true,
            configured: true,
            dirty: false,
            pos: (0, 0),
            content_size: (21, 9),
            pending_config_size: None,
            top_inset: 0,
            title: String::new(),
            fullscreen_display_id: Some(2),
            canvas: Vec::new(),
            canvas_w: 0,
            canvas_h: 0,
            buffers: Vec::new(),
        };
        // 16x9 bright red frame (BGRA: B=0, G=0, R=255, A=255)
        let mut src = vec![0u8; 16 * 9 * 4];
        for px in src.chunks_exact_mut(4) {
            px[2] = 0xFF;
            px[3] = 0xFF;
        }
        blit_fit_into_canvas(&mut win, 16, 9, 16 * 4, src.as_ptr());
        assert_eq!((win.canvas_w, win.canvas_h), (21, 9));
        // Leftmost pillarbox column (x=0, y=4) must be opaque black, not grey 0x20
        let left = (4 * 21 + 0) * 4;
        assert_eq!(&win.canvas[left..left + 4], &[0, 0, 0, 0xFF]);
        // Center pixel (x=10, y=4) must be red from the source frame
        let center = (4 * 21 + 10) * 4;
        assert_eq!(&win.canvas[center..center + 4], &[0, 0, 0xFF, 0xFF]);
        // Rightmost pillarbox column (x=20, y=4) must be opaque black
        let right = (4 * 21 + 20) * 4;
        assert_eq!(&win.canvas[right..right + 4], &[0, 0, 0, 0xFF]);
    }

    #[test]
    fn evdev_fallback_keysym_maps_common_keys() {
        assert_eq!(evdev_fallback_keysym(1, false), (0xff1b, "\x1b".to_string()));
        assert_eq!(evdev_fallback_keysym(28, false), (0xff0d, "\r".to_string()));
        assert_eq!(evdev_fallback_keysym(14, false), (0xff08, "\x7f".to_string()));
        assert_eq!(evdev_fallback_keysym(30, false), ('a' as u64, "a".to_string()));
        assert_eq!(evdev_fallback_keysym(30, true), ('A' as u64, "A".to_string()));
        assert_eq!(evdev_fallback_keysym(2, false), ('1' as u64, "1".to_string()));
        assert_eq!(evdev_fallback_keysym(2, true), ('!' as u64, "!".to_string()));
    }

    #[test]
    fn canvas_blit_handles_inset_and_clipping() {
        let mut win = WlWindow {
            wl_surface: core::ptr::null_mut(),
            xdg_surface: core::ptr::null_mut(),
            xdg_toplevel: core::ptr::null_mut(),
            xdg_popup: core::ptr::null_mut(),
            decoration: core::ptr::null_mut(),
            override_redirect: false,
            visible: true,
            configured: true,
            dirty: false,
            pos: (0, 0),
            content_size: (4, 4),
            pending_config_size: None,
            top_inset: 2,
            title: String::new(),
            fullscreen_display_id: None,
            canvas: Vec::new(),
            canvas_w: 0,
            canvas_h: 0,
            buffers: Vec::new(),
        };
        WaylandState::ensure_canvas(&mut win);
        assert_eq!((win.canvas_w, win.canvas_h), (4, 6));

        // Blit a 2x2 red block (BGRA: 0, 0, 255, 255) at (1, 2)
        let red_2x2: [u8; 16] = [
            0, 0, 255, 255, 0, 0, 255, 255,
            0, 0, 255, 255, 0, 0, 255, 255,
        ];
        blit_into_canvas(&mut win, 1, 2, 2, 2, 8, red_2x2.as_ptr());
        let stride = 4 * 4;
        // Row 2, col 1 should be red
        assert_eq!(&win.canvas[2 * stride + 4..2 * stride + 8], &[0, 0, 255, 255]);
        // Row 0, col 0 (menu bar inset) should still be default background
        assert_eq!(&win.canvas[0..4], &[0x20, 0x20, 0x20, 0xff]);
    }
}
