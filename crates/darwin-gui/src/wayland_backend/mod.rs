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
    fn pipe(fds: *mut c_int) -> c_int;
    fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;
    fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
}

#[repr(C)]
struct PollFd {
    fd: c_int,
    events: i16,
    revents: i16,
}

const POLLIN: i16 = 0x0001;
const POLLHUP: i16 = 0x0010;
const F_GETFL: c_int = 3;
const F_SETFL: c_int = 4;
const O_NONBLOCK: c_int = 0x0800;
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
const WL_COMPOSITOR_CREATE_REGION: u32 = 1;
const WL_REGION_DESTROY: u32 = 0;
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
const WL_SURFACE_SET_INPUT_REGION: u32 = 5;
const WL_SURFACE_COMMIT: u32 = 6;
const WL_SURFACE_DAMAGE_BUFFER: u32 = 9;
const WL_SEAT_GET_POINTER: u32 = 0;
const WL_SEAT_GET_KEYBOARD: u32 = 1;
const WL_DATA_DEVICE_MANAGER_GET_DATA_DEVICE: u32 = 1;
const WL_DATA_OFFER_ACCEPT: u32 = 0;
const WL_DATA_OFFER_RECEIVE: u32 = 1;
const WL_DATA_OFFER_DESTROY: u32 = 2;
const WL_DATA_OFFER_FINISH: u32 = 3;
const WL_DATA_OFFER_SET_ACTIONS: u32 = 4;
const WL_DATA_DEVICE_MANAGER_DND_ACTION_NONE: u32 = 0;
const WL_DATA_DEVICE_MANAGER_DND_ACTION_COPY: u32 = 1;
const WL_DATA_DEVICE_MANAGER_DND_ACTION_ASK: u32 = 4;

/// Choose whether to accept `text/uri-list` with `copy` action only (never `move`, so the drag
/// source never deletes the user's file).
pub(super) fn choose_dnd_copy_action(
    has_uri_list: bool,
    win_valid: bool,
    source_actions: u32,
) -> (bool, u32, u32) {
    let can_copy =
        source_actions == 0 || (source_actions & WL_DATA_DEVICE_MANAGER_DND_ACTION_COPY) != 0;
    if has_uri_list && win_valid && can_copy {
        (
            true,
            WL_DATA_DEVICE_MANAGER_DND_ACTION_COPY,
            WL_DATA_DEVICE_MANAGER_DND_ACTION_COPY,
        )
    } else {
        (
            false,
            WL_DATA_DEVICE_MANAGER_DND_ACTION_NONE,
            WL_DATA_DEVICE_MANAGER_DND_ACTION_NONE,
        )
    }
}

/// Per `wayland.xml`, `wl_data_offer.finish` MUST only be sent on v3+ offers when a mime type
/// was accepted AND a final non-none, non-ask action was received from `wl_data_offer.action`.
pub(super) fn should_send_dnd_finish(
    offer_version: u32,
    accepted: bool,
    selected_action: u32,
) -> bool {
    offer_version >= 3
        && accepted
        && selected_action != WL_DATA_DEVICE_MANAGER_DND_ACTION_NONE
        && selected_action != WL_DATA_DEVICE_MANAGER_DND_ACTION_ASK
}

fn percent_decode_utf8(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push((hi << 4) | lo);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[inline]
fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Parse a `text/uri-list` payload into local filesystem paths.
/// Skips comments and blank lines, strips CRLF, handles `file:///` and `file://localhost/`,
/// percent-decodes UTF-8 bytes, and ignores non-`file://` URIs.
pub(crate) fn parse_uri_list_paths(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in raw.lines() {
        let trimmed = line.trim_end_matches('\r').trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let rest = if let Some(r) = trimmed.strip_prefix("file://localhost/") {
            r
        } else if let Some(r) = trimmed.strip_prefix("file:///") {
            r
        } else {
            continue;
        };
        let path = format!("/{}", percent_decode_utf8(rest));
        out.push(path);
    }
    out
}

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

mod state;
mod dispatchers;
mod window;
mod present;

#[cfg(test)]
mod tests;

pub use state::*;
use dispatchers::*;
pub use window::*;
pub use present::*;
