//! Dynamic `libX11.so.6` display & windowing backend (works on both X11 and XWayland).
//!
//! Loads `libX11.so.6` lazily via `dlopen` so headless environments and unit tests
//! degrade gracefully without requiring an active display server.

use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_ulong, c_void};
use std::sync::{Mutex, OnceLock};

use crate::wayland_backend;

/// Active host graphics backend selected for windowing and presentation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayBackend {
    Wayland,
    X11,
    Headless,
}

/// User-configured display backend preference (`MACRUN_BACKEND` / `MACRUN_DISPLAY_BACKEND`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackendPreference {
    Auto,
    Wayland,
    X11,
    Headless,
}

/// Native display handle passed to EGL initialization.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeDisplay {
    Wayland(*mut c_void),
    X11(*mut c_void),
}

pub fn parse_backend_preference(val: Option<&str>) -> BackendPreference {
    match val.map(|s| s.trim().to_ascii_lowercase()).as_deref() {
        Some("wayland") | Some("wl") => BackendPreference::Wayland,
        Some("x11") | Some("xwayland") => BackendPreference::X11,
        Some("headless") | Some("none") => BackendPreference::Headless,
        _ => BackendPreference::Auto,
    }
}

static DEFAULT_BACKEND_PREF: Mutex<Option<BackendPreference>> = Mutex::new(None);
static ACTIVE_BACKEND: OnceLock<DisplayBackend> = OnceLock::new();

/// Configure a fallback display backend preference (for example, from a prefix's `macrun.toml`)
/// before the display backend is initialized. Explicit `MACRUN_BACKEND` / `MACRUN_DISPLAY_BACKEND`
/// environment variables still take precedence.
pub fn set_default_backend_preference(pref: BackendPreference) {
    if let Ok(mut g) = DEFAULT_BACKEND_PREF.lock() {
        *g = Some(pref);
    }
}

/// Determine and cache the active graphics backend.
///
/// Honors `MACRUN_BACKEND` (or `MACRUN_DISPLAY_BACKEND`), falling back to any preference
/// configured via [`set_default_backend_preference`]:
/// - `wayland`: force native Wayland (falls back to `Headless` if unavailable)
/// - `x11`: force X11/XWayland (falls back to `Headless` if unavailable)
/// - `headless` / `none`: disable display connection
/// - `auto` (default): prefer native Wayland when `WAYLAND_DISPLAY` is available,
///   otherwise fall back to X11/XWayland, then `Headless`.
pub fn active_backend() -> DisplayBackend {
    *ACTIVE_BACKEND.get_or_init(|| {
        let env_val = std::env::var("MACRUN_BACKEND")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| {
                std::env::var("MACRUN_DISPLAY_BACKEND")
                    .ok()
                    .filter(|s| !s.trim().is_empty())
            });
        let pref = if env_val.is_some() {
            parse_backend_preference(env_val.as_deref())
        } else {
            DEFAULT_BACKEND_PREF
                .lock()
                .ok()
                .and_then(|g| *g)
                .unwrap_or(BackendPreference::Auto)
        };
        let chosen = match pref {
            BackendPreference::Headless => DisplayBackend::Headless,
            BackendPreference::Wayland => {
                if wayland_backend::is_available() {
                    DisplayBackend::Wayland
                } else {
                    DisplayBackend::Headless
                }
            }
            BackendPreference::X11 => {
                if with_x11(|_| true).unwrap_or(false) {
                    DisplayBackend::X11
                } else {
                    DisplayBackend::Headless
                }
            }
            BackendPreference::Auto => {
                if wayland_backend::is_available() {
                    DisplayBackend::Wayland
                } else if with_x11(|_| true).unwrap_or(false) {
                    DisplayBackend::X11
                } else {
                    DisplayBackend::Headless
                }
            }
        };
        if {
            static TRACE_GUI: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            *TRACE_GUI.get_or_init(|| std::env::var_os("MACRUN_TRACE_GUI").is_some())
        } {
            eprintln!("[macrun-gui] selected display backend: {chosen:?} (pref={pref:?})");
        }
        chosen
    })
}

#[inline]
fn use_wayland() -> bool {
    active_backend() == DisplayBackend::Wayland
}

/// Return the native display handle for EGL initialization (`wl_display*` or X11 `Display*`).
pub fn native_display() -> Option<NativeDisplay> {
    match active_backend() {
        DisplayBackend::Wayland => wayland_backend::wayland_display_ptr().map(NativeDisplay::Wayland),
        DisplayBackend::X11 => with_x11(|api| api.display).map(NativeDisplay::X11),
        DisplayBackend::Headless => None,
    }
}

#[link(name = "dl")]
unsafe extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

type FnXInitThreads = unsafe extern "C" fn() -> c_int;
type FnXOpenDisplay = unsafe extern "C" fn(*const c_char) -> *mut c_void;
type FnXDefaultScreen = unsafe extern "C" fn(*mut c_void) -> c_int;
type FnXDisplayWidth = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
type FnXDisplayHeight = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
type FnXRootWindow = unsafe extern "C" fn(*mut c_void, c_int) -> c_ulong;
type FnXFree = unsafe extern "C" fn(*mut c_void) -> c_int;
type FnXCreateColormap =
    unsafe extern "C" fn(*mut c_void, c_ulong, *mut c_void, c_int) -> c_ulong;
type FnXFreeColormap = unsafe extern "C" fn(*mut c_void, c_ulong) -> c_int;
type FnXCreateSimpleWindow = unsafe extern "C" fn(
    *mut c_void,
    c_ulong,
    c_int,
    c_int,
    c_uint,
    c_uint,
    c_uint,
    c_ulong,
    c_ulong,
) -> c_ulong;
#[repr(C)]
struct XSetWindowAttributes {
    background_pixmap: c_ulong,
    background_pixel: c_ulong,
    border_pixmap: c_ulong,
    border_pixel: c_ulong,
    bit_gravity: c_int,
    win_gravity: c_int,
    backing_store: c_int,
    backing_planes: c_ulong,
    backing_pixel: c_ulong,
    save_under: c_int,
    event_mask: isize,
    do_not_propagate_mask: isize,
    override_redirect: c_int,
    colormap: c_ulong,
    cursor: c_ulong,
}

type FnXCreateWindow = unsafe extern "C" fn(
    *mut c_void,
    c_ulong,
    c_int,
    c_int,
    c_uint,
    c_uint,
    c_uint,
    c_int,
    c_uint,
    *mut c_void,
    c_ulong,
    *mut XSetWindowAttributes,
) -> c_ulong;
type FnXStoreName = unsafe extern "C" fn(*mut c_void, c_ulong, *const c_char) -> c_int;
type FnXMapWindow = unsafe extern "C" fn(*mut c_void, c_ulong) -> c_int;
type FnXUnmapWindow = unsafe extern "C" fn(*mut c_void, c_ulong) -> c_int;
type FnXDestroyWindow = unsafe extern "C" fn(*mut c_void, c_ulong) -> c_int;
type FnXResizeWindow = unsafe extern "C" fn(*mut c_void, c_ulong, c_uint, c_uint) -> c_int;
type FnXMoveResizeWindow =
    unsafe extern "C" fn(*mut c_void, c_ulong, c_int, c_int, c_uint, c_uint) -> c_int;
type FnXRaiseWindow = unsafe extern "C" fn(*mut c_void, c_ulong) -> c_int;
#[repr(C)]
#[derive(Default)]
struct XSizeHints {
    flags: isize,
    x: c_int,
    y: c_int,
    width: c_int,
    height: c_int,
    min_width: c_int,
    min_height: c_int,
    max_width: c_int,
    max_height: c_int,
    width_inc: c_int,
    height_inc: c_int,
    min_aspect_x: c_int,
    min_aspect_y: c_int,
    max_aspect_x: c_int,
    max_aspect_y: c_int,
    base_width: c_int,
    base_height: c_int,
    win_gravity: c_int,
}

type FnXTranslateCoordinates = unsafe extern "C" fn(
    *mut c_void,
    c_ulong,
    c_ulong,
    c_int,
    c_int,
    *mut c_int,
    *mut c_int,
    *mut c_ulong,
) -> c_int;
type FnXSetWMNormalHints = unsafe extern "C" fn(*mut c_void, c_ulong, *mut XSizeHints);
type FnXSetTransientForHint = unsafe extern "C" fn(*mut c_void, c_ulong, c_ulong) -> c_int;
type FnXFlush = unsafe extern "C" fn(*mut c_void) -> c_int;
type FnXDefaultGC = unsafe extern "C" fn(*mut c_void, c_int) -> *mut c_void;
type FnXDefaultVisual = unsafe extern "C" fn(*mut c_void, c_int) -> *mut c_void;
type FnXDefaultDepth = unsafe extern "C" fn(*mut c_void, c_int) -> c_int;
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct XVisualInfo {
    visual: *mut c_void,
    visualid: c_ulong,
    screen: c_int,
    depth: c_int,
    class: c_int,
    red_mask: c_ulong,
    green_mask: c_ulong,
    blue_mask: c_ulong,
    colormap_size: c_int,
    bits_per_rgb: c_int,
}

#[repr(C)]
struct XWindowAttributes {
    x: c_int,
    y: c_int,
    width: c_int,
    height: c_int,
    border_width: c_int,
    depth: c_int,
    visual: *mut c_void,
    root: c_ulong,
    class: c_int,
    bit_gravity: c_int,
    win_gravity: c_int,
    backing_store: c_int,
    backing_planes: c_ulong,
    backing_pixel: c_ulong,
    save_under: c_int,
    colormap: c_ulong,
    map_installed: c_int,
    map_state: c_int,
    all_event_masks: isize,
    your_event_mask: isize,
    do_not_propagate_mask: isize,
    override_redirect: c_int,
    screen: *mut c_void,
}

#[repr(C)]
struct XImageFuncs {
    create_image: *const c_void,
    destroy_image: Option<unsafe extern "C" fn(*mut XImage) -> c_int>,
    get_pixel: *const c_void,
    put_pixel: *const c_void,
    sub_image: *const c_void,
    add_pixel: *const c_void,
}

#[repr(C)]
struct XImage {
    width: c_int,
    height: c_int,
    xoffset: c_int,
    format: c_int,
    data: *mut c_char,
    byte_order: c_int,
    bitmap_unit: c_int,
    bitmap_bit_order: c_int,
    bitmap_pad: c_int,
    depth: c_int,
    bytes_per_line: c_int,
    bits_per_pixel: c_int,
    red_mask: c_ulong,
    green_mask: c_ulong,
    blue_mask: c_ulong,
    obdata: *mut c_void,
    f: XImageFuncs,
}

type FnXGetVisualInfo = unsafe extern "C" fn(
    *mut c_void,
    isize,
    *mut XVisualInfo,
    *mut c_int,
) -> *mut XVisualInfo;
type FnXGetWindowAttributes =
    unsafe extern "C" fn(*mut c_void, c_ulong, *mut XWindowAttributes) -> c_int;
type FnXGetImage = unsafe extern "C" fn(
    *mut c_void,
    c_ulong,
    c_int,
    c_int,
    c_uint,
    c_uint,
    c_ulong,
    c_int,
) -> *mut XImage;

type FnXCreateImage = unsafe extern "C" fn(
    *mut c_void,
    *mut c_void,
    c_uint,
    c_int,
    c_int,
    *mut c_char,
    c_uint,
    c_uint,
    c_int,
    c_int,
) -> *mut c_void;
type FnXPutImage = unsafe extern "C" fn(
    *mut c_void,
    c_ulong,
    *mut c_void,
    *mut c_void,
    c_int,
    c_int,
    c_int,
    c_int,
    c_uint,
    c_uint,
) -> c_int;
type FnXPending = unsafe extern "C" fn(*mut c_void) -> c_int;
type FnXNextEvent = unsafe extern "C" fn(*mut c_void, *mut u8) -> c_int;
type FnXSelectInput = unsafe extern "C" fn(*mut c_void, c_ulong, isize) -> c_int;
type FnXInternAtom = unsafe extern "C" fn(*mut c_void, *const c_char, c_int) -> c_ulong;
type FnXSetWMProtocols =
    unsafe extern "C" fn(*mut c_void, c_ulong, *mut c_ulong, c_int) -> c_int;
type FnXLookupString = unsafe extern "C" fn(
    *mut XKeyEvent,
    *mut c_char,
    c_int,
    *mut c_ulong,
    *mut c_void,
) -> c_int;

#[repr(C)]
#[derive(Clone, Copy)]
struct XAnyEvent {
    event_type: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: *mut c_void,
    window: c_ulong,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct XKeyEvent {
    event_type: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: *mut c_void,
    window: c_ulong,
    root: c_ulong,
    subwindow: c_ulong,
    time: c_ulong,
    x: c_int,
    y: c_int,
    x_root: c_int,
    y_root: c_int,
    state: c_uint,
    detail: c_uint,
    same_screen: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct XExposeEvent {
    event_type: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: *mut c_void,
    window: c_ulong,
    x: c_int,
    y: c_int,
    width: c_int,
    height: c_int,
    count: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct XConfigureEvent {
    event_type: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: *mut c_void,
    event: c_ulong,
    window: c_ulong,
    x: c_int,
    y: c_int,
    width: c_int,
    height: c_int,
}

#[repr(C)]
#[derive(Clone, Copy)]
struct XClientMessageEvent {
    event_type: c_int,
    serial: c_ulong,
    send_event: c_int,
    display: *mut c_void,
    window: c_ulong,
    message_type: c_ulong,
    format: c_int,
    data_l: [isize; 5],
}

/// Translated X11 input and lifecycle event for AppKit/Cocoa dispatch.
#[derive(Debug, Clone)]
pub enum X11Event {
    Expose {
        win_id: u64,
    },
    Resize {
        win_id: u64,
        width: u32,
        height: u32,
    },
    Moved {
        win_id: u64,
        x: i32,
        y: i32,
    },
    MouseDown {
        win_id: u64,
        button: u32,
        x: i32,
        y: i32,
        state: u32,
    },
    MouseUp {
        win_id: u64,
        button: u32,
        x: i32,
        y: i32,
        state: u32,
    },
    MouseMove {
        win_id: u64,
        x: i32,
        y: i32,
        state: u32,
    },
    Scroll {
        win_id: u64,
        x: i32,
        y: i32,
        delta_y: f64,
        state: u32,
    },
    KeyDown {
        win_id: u64,
        keycode: u32,
        keysym: u64,
        chars: String,
        state: u32,
    },
    KeyUp {
        win_id: u64,
        keycode: u32,
        keysym: u64,
        chars: String,
        state: u32,
    },
    CloseRequested {
        win_id: u64,
    },
    FileDrop {
        win_id: u64,
        x: i32,
        y: i32,
        paths: Vec<String>,
    },
}

struct X11Api {
    display: *mut c_void,
    _screen: c_int,
    root: c_ulong,
    gc: *mut c_void,
    visual: *mut c_void,
    depth: c_int,
    width: c_int,
    height: c_int,
    wm_protocols: c_ulong,
    wm_delete_window: c_ulong,
    x_create_simple_window: FnXCreateSimpleWindow,
    x_create_window: FnXCreateWindow,
    x_store_name: FnXStoreName,
    x_map_window: FnXMapWindow,
    x_unmap_window: FnXUnmapWindow,
    x_destroy_window: FnXDestroyWindow,
    x_resize_window: FnXResizeWindow,
    x_move_resize_window: FnXMoveResizeWindow,
    x_raise_window: FnXRaiseWindow,
    x_translate_coordinates: FnXTranslateCoordinates,
    x_set_wm_normal_hints: FnXSetWMNormalHints,
    x_set_transient_for_hint: FnXSetTransientForHint,
    x_flush: FnXFlush,
    x_create_image: FnXCreateImage,
    x_put_image: FnXPutImage,
    x_get_visual_info: FnXGetVisualInfo,
    x_free: FnXFree,
    x_create_colormap: FnXCreateColormap,
    x_free_colormap: FnXFreeColormap,
    x_get_window_attributes: FnXGetWindowAttributes,
    x_get_image: FnXGetImage,
    x_pending: FnXPending,
    x_next_event: FnXNextEvent,
    x_select_input: FnXSelectInput,
    x_set_wm_protocols: FnXSetWMProtocols,
    x_lookup_string: FnXLookupString,
    windows: HashMap<u64, c_ulong>,
    xwin_to_id: HashMap<c_ulong, u64>,
    win_sizes: HashMap<u64, (u32, u32)>,
    win_total_sizes: HashMap<u64, (u32, u32)>,
    win_stale_total_size: HashMap<u64, (u32, u32)>,
    win_top_inset: HashMap<u64, u32>,
    win_override_redirect: HashMap<u64, bool>,
    win_pos: HashMap<u64, (i32, i32)>,
    gl_child_colormaps: HashMap<u64, c_ulong>,
    gl_child_parents: HashMap<u64, u64>,
    gl_child_rects: HashMap<u64, (i32, i32, u32, u32)>,
    next_win_id: u64,
}

unsafe impl Send for X11Api {}

static X11: Mutex<Option<Option<X11Api>>> = Mutex::new(None);

unsafe fn load_sym<T>(handle: *mut c_void, name: &CStr) -> Option<T> {
    let ptr = unsafe { dlsym(handle, name.as_ptr()) };
    if ptr.is_null() {
        None
    } else {
        Some(unsafe { core::mem::transmute_copy(&ptr) })
    }
}

fn init_x11() -> Option<X11Api> {
    const RTLD_LAZY: c_int = 1;
    let lib = unsafe { dlopen(c"libX11.so.6".as_ptr(), RTLD_LAZY) };
    if lib.is_null() {
        return None;
    }

    unsafe {
        if let Some(x_init_threads) = load_sym::<FnXInitThreads>(lib, c"XInitThreads") {
            x_init_threads();
        }
        let x_open_display: FnXOpenDisplay = load_sym(lib, c"XOpenDisplay")?;
        let x_default_screen: FnXDefaultScreen = load_sym(lib, c"XDefaultScreen")?;
        let x_display_width: FnXDisplayWidth = load_sym(lib, c"XDisplayWidth")?;
        let x_display_height: FnXDisplayHeight = load_sym(lib, c"XDisplayHeight")?;
        let x_root_window: FnXRootWindow = load_sym(lib, c"XRootWindow")?;
        let x_default_gc: FnXDefaultGC = load_sym(lib, c"XDefaultGC")?;
        let x_default_visual: FnXDefaultVisual = load_sym(lib, c"XDefaultVisual")?;
        let x_default_depth: FnXDefaultDepth = load_sym(lib, c"XDefaultDepth")?;

        let display = x_open_display(core::ptr::null());
        if display.is_null() {
            return None;
        }
        let screen = x_default_screen(display);
        let width = x_display_width(display, screen).max(640);
        let height = x_display_height(display, screen).max(480);
        let root = x_root_window(display, screen);
        let gc = x_default_gc(display, screen);
        let visual = x_default_visual(display, screen);
        let depth = x_default_depth(display, screen);

        let x_intern_atom: FnXInternAtom = load_sym(lib, c"XInternAtom")?;
        let wm_protocols = x_intern_atom(display, c"WM_PROTOCOLS".as_ptr(), 0);
        let wm_delete_window = x_intern_atom(display, c"WM_DELETE_WINDOW".as_ptr(), 0);

        Some(X11Api {
            display,
            _screen: screen,
            root,
            gc,
            visual,
            depth,
            width,
            height,
            wm_protocols,
            wm_delete_window,
            x_create_simple_window: load_sym(lib, c"XCreateSimpleWindow")?,
            x_create_window: load_sym(lib, c"XCreateWindow")?,
            x_store_name: load_sym(lib, c"XStoreName")?,
            x_map_window: load_sym(lib, c"XMapWindow")?,
            x_unmap_window: load_sym(lib, c"XUnmapWindow")?,
            x_destroy_window: load_sym(lib, c"XDestroyWindow")?,
            x_resize_window: load_sym(lib, c"XResizeWindow")?,
            x_move_resize_window: load_sym(lib, c"XMoveResizeWindow")?,
            x_raise_window: load_sym(lib, c"XRaiseWindow")?,
            x_translate_coordinates: load_sym(lib, c"XTranslateCoordinates")?,
            x_set_wm_normal_hints: load_sym(lib, c"XSetWMNormalHints")?,
            x_set_transient_for_hint: load_sym(lib, c"XSetTransientForHint")?,
            x_flush: load_sym(lib, c"XFlush")?,
            x_create_image: load_sym(lib, c"XCreateImage")?,
            x_put_image: load_sym(lib, c"XPutImage")?,
            x_get_visual_info: load_sym(lib, c"XGetVisualInfo")?,
            x_free: load_sym(lib, c"XFree")?,
            x_create_colormap: load_sym(lib, c"XCreateColormap")?,
            x_free_colormap: load_sym(lib, c"XFreeColormap")?,
            x_get_window_attributes: load_sym(lib, c"XGetWindowAttributes")?,
            x_get_image: load_sym(lib, c"XGetImage")?,
            x_pending: load_sym(lib, c"XPending")?,
            x_next_event: load_sym(lib, c"XNextEvent")?,
            x_select_input: load_sym(lib, c"XSelectInput")?,
            x_set_wm_protocols: load_sym(lib, c"XSetWMProtocols")?,
            x_lookup_string: load_sym(lib, c"XLookupString")?,
            windows: HashMap::new(),
            xwin_to_id: HashMap::new(),
            win_sizes: HashMap::new(),
            win_total_sizes: HashMap::new(),
            win_stale_total_size: HashMap::new(),
            win_top_inset: HashMap::new(),
            win_override_redirect: HashMap::new(),
            win_pos: HashMap::new(),
            gl_child_colormaps: HashMap::new(),
            gl_child_parents: HashMap::new(),
            gl_child_rects: HashMap::new(),
            next_win_id: 1,
        })
    }
}

fn with_x11<R>(f: impl FnOnce(&mut X11Api) -> R) -> Option<R> {
    let mut guard = X11.lock().unwrap();
    let slot = guard.get_or_insert_with(init_x11);
    slot.as_mut().map(f)
}

/// Query host primary screen dimensions (falls back to 1920x1080 when headless).
pub fn screen_dimensions() -> (f64, f64) {
    if use_wayland() {
        return wayland_backend::screen_dimensions();
    }
    if active_backend() == DisplayBackend::Headless {
        return (1920.0, 1080.0);
    }
    with_x11(|x| (x.width as f64, x.height as f64)).unwrap_or((1920.0, 1080.0))
}

pub use crate::wayland_backend::HostDisplayInfo;

/// Enumerate all connected host displays (Wayland `wl_output` or single fallback display).
pub fn list_displays() -> Vec<HostDisplayInfo> {
    if use_wayland() {
        let d = wayland_backend::list_displays();
        if !d.is_empty() {
            return d;
        }
    }
    let (w, h) = screen_dimensions();
    vec![HostDisplayInfo {
        display_id: 1,
        name: "Built-in Display".to_string(),
        make: String::new(),
        model: String::new(),
        x: 0,
        y: 0,
        width: w.round().max(640.0) as u32,
        height: h.round().max(480.0) as u32,
        refresh_hz: 60.0,
        phys_w_mm: (w * 25.4 / 96.0).round() as u32,
        phys_h_mm: (h * 25.4 / 96.0).round() as u32,
        scale: 1.0,
        is_main: true,
    }]
}

/// Place a window fullscreen on the specified 1-based `display_id`.
pub fn set_window_fullscreen_on_display(win_id: u64, display_id: u32) {
    if use_wayland() {
        wayland_backend::set_window_fullscreen_on_display(win_id, display_id);
        return;
    }
    if let Some(d) = list_displays().into_iter().find(|d| d.display_id == display_id) {
        set_window_frame(win_id, d.x, d.y, d.width, d.height);
    }
}

/// Show a window directly in fullscreen on the specified 1-based `display_id`.
pub fn show_window_fullscreen_on_display(win_id: u64, display_id: u32) {
    if use_wayland() {
        wayland_backend::show_window_fullscreen_on_display(win_id, display_id);
        return;
    }
    set_window_fullscreen_on_display(win_id, display_id);
    show_window(win_id);
}

pub fn unset_window_fullscreen(win_id: u64) {
    if use_wayland() {
        wayland_backend::unset_window_fullscreen(win_id);
    }
}

pub fn is_window_visible_and_configured(win_id: u64) -> bool {
    if use_wayland() {
        return wayland_backend::is_window_visible_and_configured(win_id);
    }
    true
}

pub fn create_window(x: i32, y: i32, w: u32, h: u32, title: &str) -> u64 {
    create_window_ex(x, y, w, h, title, false, 0)
}

unsafe fn apply_position_hints(
    api: &X11Api,
    win: c_ulong,
    x: i32,
    y: i32,
    w: u32,
    h: u32,
) {
    const US_POSITION: isize = 1 << 0;
    const P_POSITION: isize = 1 << 2;
    const P_WIN_GRAVITY: isize = 1 << 9;
    const STATIC_GRAVITY: c_int = 10;
    let mut hints = XSizeHints {
        flags: US_POSITION | P_POSITION | P_WIN_GRAVITY,
        x,
        y,
        width: w as c_int,
        height: h as c_int,
        win_gravity: STATIC_GRAVITY,
        ..XSizeHints::default()
    };
    unsafe { (api.x_set_wm_normal_hints)(api.display, win, &raw mut hints) };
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
    if use_wayland() {
        return wayland_backend::create_window_ex(
            x,
            y,
            content_w,
            content_h,
            title,
            override_redirect,
            top_inset,
        );
    }
    if active_backend() == DisplayBackend::Headless {
        return 0;
    }
    with_x11(|api| unsafe {
        const KEY_PRESS_MASK: isize = 1 << 0;
        const KEY_RELEASE_MASK: isize = 1 << 1;
        const BUTTON_PRESS_MASK: isize = 1 << 2;
        const BUTTON_RELEASE_MASK: isize = 1 << 3;
        const POINTER_MOTION_MASK: isize = 1 << 6;
        const EXPOSURE_MASK: isize = 1 << 15;
        const STRUCTURE_NOTIFY_MASK: isize = 1 << 17;
        let mask = KEY_PRESS_MASK
            | KEY_RELEASE_MASK
            | BUTTON_PRESS_MASK
            | BUTTON_RELEASE_MASK
            | POINTER_MOTION_MASK
            | EXPOSURE_MASK
            | STRUCTURE_NOTIFY_MASK;

        let cw = content_w.max(1);
        let ch = content_h.max(1);
        let total_h = ch.saturating_add(top_inset);

        let win = if override_redirect {
            const CW_BACK_PIXEL: c_ulong = 1 << 1;
            const CW_OVERRIDE_REDIRECT: c_ulong = 1 << 9;
            const CW_EVENT_MASK: c_ulong = 1 << 11;
            const INPUT_OUTPUT: c_uint = 1;
            let mut attrs = XSetWindowAttributes {
                background_pixmap: 0,
                background_pixel: 0x202020,
                border_pixmap: 0,
                border_pixel: 0,
                bit_gravity: 0,
                win_gravity: 0,
                backing_store: 0,
                backing_planes: 0,
                backing_pixel: 0,
                save_under: 0,
                event_mask: mask,
                do_not_propagate_mask: 0,
                override_redirect: 1,
                colormap: 0,
                cursor: 0,
            };
            (api.x_create_window)(
                api.display,
                api.root,
                x,
                y,
                cw,
                total_h,
                0,
                0,
                INPUT_OUTPUT,
                core::ptr::null_mut(),
                CW_BACK_PIXEL | CW_OVERRIDE_REDIRECT | CW_EVENT_MASK,
                &raw mut attrs,
            )
        } else {
            let w = (api.x_create_simple_window)(
                api.display,
                api.root,
                x,
                y,
                cw,
                total_h,
                0,
                0,
                0x202020,
            );
            (api.x_select_input)(api.display, w, mask);
            if api.wm_delete_window != 0 {
                let mut proto = api.wm_delete_window;
                (api.x_set_wm_protocols)(api.display, w, &raw mut proto, 1);
            }
            w
        };
        if let Ok(ctitle) = CString::new(title) {
            (api.x_store_name)(api.display, win, ctitle.as_ptr());
        }
        if !override_redirect {
            apply_position_hints(api, win, x, y, cw, total_h);
        }
        (api.x_flush)(api.display);
        let id = api.next_win_id;
        api.next_win_id += 1;
        api.windows.insert(id, win);
        api.xwin_to_id.insert(win, id);
        api.win_sizes.insert(id, (cw, ch));
        api.win_total_sizes.insert(id, (cw, total_h));
        api.win_top_inset.insert(id, top_inset);
        api.win_override_redirect.insert(id, override_redirect);
        api.win_pos.insert(id, (x, y));
        if {
            static TRACE_GUI: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            *TRACE_GUI.get_or_init(|| std::env::var_os("MACRUN_TRACE_GUI").is_some())
        } {
            eprintln!(
                "[macrun-gui] X11 create_window_ex(id={id}, xwin=0x{win:x}, pos=({x},{y}), {cw}x{ch}, top_inset={top_inset}, override_redirect={override_redirect}, title={title:?})"
            );
        }
        id
    })
    .unwrap_or(0)
}

pub fn show_window(win_id: u64) {
    if use_wayland() {
        wayland_backend::show_window(win_id);
        return;
    }
    if active_backend() == DisplayBackend::Headless {
        return;
    }
    let _ = with_x11(|api| unsafe {
        if let Some(&win) = api.windows.get(&win_id) {
            let is_or = api.win_override_redirect.get(&win_id).copied() == Some(true);
            if !is_or {
                let (x, y) = api.win_pos.get(&win_id).copied().unwrap_or((0, 0));
                let (cw, ch) = api.win_sizes.get(&win_id).copied().unwrap_or((640, 480));
                let inset = api.win_top_inset.get(&win_id).copied().unwrap_or(0);
                let total_h = ch.saturating_add(inset);
                apply_position_hints(api, win, x, y, cw, total_h);
                (api.x_move_resize_window)(api.display, win, x, y, cw, total_h);
            }
            if {
            static TRACE_GUI: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            *TRACE_GUI.get_or_init(|| std::env::var_os("MACRUN_TRACE_GUI").is_some())
        } {
                eprintln!("[macrun-gui] X11 show_window(id={win_id}, xwin=0x{win:x})");
            }
            (api.x_map_window)(api.display, win);
            if is_or {
                (api.x_raise_window)(api.display, win);
            }
            (api.x_flush)(api.display);
        }
    });
}

pub fn hide_window(win_id: u64) {
    if use_wayland() {
        wayland_backend::hide_window(win_id);
        return;
    }
    if active_backend() == DisplayBackend::Headless {
        return;
    }
    let _ = with_x11(|api| unsafe {
        if let Some(&win) = api.windows.get(&win_id) {
            (api.x_unmap_window)(api.display, win);
            (api.x_flush)(api.display);
        }
    });
}

pub fn resize_window(win_id: u64, w: u32, h: u32) {
    if use_wayland() {
        wayland_backend::resize_window(win_id, w, h);
        return;
    }
    if active_backend() == DisplayBackend::Headless {
        return;
    }
    let _ = with_x11(|api| unsafe {
        if let Some(&win) = api.windows.get(&win_id) {
            let inset = api.win_top_inset.get(&win_id).copied().unwrap_or(0);
            if {
            static TRACE_GUI: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            *TRACE_GUI.get_or_init(|| std::env::var_os("MACRUN_TRACE_GUI").is_some())
        } {
                eprintln!("[macrun-gui] X11 resize_window(id={win_id}, {w}x{h}, inset={inset})");
            }
            let cw = w.max(1);
            let ch = h.max(1);
            let total_h = ch.saturating_add(inset);
            if api.win_sizes.get(&win_id) == Some(&(cw, ch))
                && api.win_total_sizes.get(&win_id) == Some(&(cw, total_h))
            {
                return;
            }
            api.win_sizes.insert(win_id, (cw, ch));
            api.win_total_sizes.insert(win_id, (cw, total_h));
            (api.x_resize_window)(api.display, win, cw, total_h);
            (api.x_flush)(api.display);
        }
    });
}

pub fn set_window_frame(win_id: u64, x: i32, y: i32, content_w: u32, content_h: u32) {
    if use_wayland() {
        wayland_backend::set_window_frame(win_id, x, y, content_w, content_h);
        return;
    }
    if active_backend() == DisplayBackend::Headless {
        return;
    }
    let _ = with_x11(|api| unsafe {
        if let Some(&win) = api.windows.get(&win_id) {
            let inset = api.win_top_inset.get(&win_id).copied().unwrap_or(0);
            let cw = content_w.max(1);
            let ch = content_h.max(1);
            let total_h = ch.saturating_add(inset);
            let is_or = api.win_override_redirect.get(&win_id).copied() == Some(true);
            if !is_or
                && api.win_pos.get(&win_id) == Some(&(x, y))
                && api.win_sizes.get(&win_id) == Some(&(cw, ch))
                && api.win_total_sizes.get(&win_id) == Some(&(cw, total_h))
            {
                return;
            }
            api.win_sizes.insert(win_id, (cw, ch));
            api.win_total_sizes.insert(win_id, (cw, total_h));
            api.win_pos.insert(win_id, (x, y));
            if !is_or {
                apply_position_hints(api, win, x, y, cw, total_h);
            }
            if {
            static TRACE_GUI: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            *TRACE_GUI.get_or_init(|| std::env::var_os("MACRUN_TRACE_GUI").is_some())
        } {
                eprintln!(
                    "[macrun-gui] X11 set_window_frame(id={win_id}, pos=({x},{y}), {cw}x{ch}, inset={inset})"
                );
            }
            (api.x_move_resize_window)(api.display, win, x, y, cw, total_h);
            if is_or {
                (api.x_raise_window)(api.display, win);
            }
            (api.x_flush)(api.display);
        }
    });
}

pub fn set_transient_for(win_id: u64, parent_win_id: u64) {
    if use_wayland() {
        wayland_backend::set_transient_for(win_id, parent_win_id);
        return;
    }
    if active_backend() == DisplayBackend::Headless {
        return;
    }
    let _ = with_x11(|api| unsafe {
        if let (Some(&win), Some(&parent)) =
            (api.windows.get(&win_id), api.windows.get(&parent_win_id))
        {
            if win != parent {
                (api.x_set_transient_for_hint)(api.display, win, parent);
                (api.x_flush)(api.display);
            }
        }
    });
}

/// Anchor an `override_redirect` popup window directly to `parent_win_id` at
/// parent-surface-relative coordinates `(rel_x, rel_y)` (used by Wayland `xdg_popup`).
pub fn set_popup_parent(win_id: u64, parent_win_id: u64, rel_x: i32, rel_y: i32) {
    if use_wayland() {
        wayland_backend::set_popup_parent(win_id, parent_win_id, rel_x, rel_y);
    }
}

pub fn set_window_top_inset(win_id: u64, top_inset: u32) {
    if use_wayland() {
        wayland_backend::set_window_top_inset(win_id, top_inset);
        return;
    }
    if active_backend() == DisplayBackend::Headless {
        return;
    }
    let _ = with_x11(|api| unsafe {
        if let Some(&win) = api.windows.get(&win_id) {
            let old = api.win_top_inset.insert(win_id, top_inset).unwrap_or(0);
            if old != top_inset {
                let (cw, ch) = api.win_sizes.get(&win_id).copied().unwrap_or((640, 480));
                let old_total = (cw, ch.saturating_add(old));
                let new_total = (cw, ch.saturating_add(top_inset));
                api.win_stale_total_size.insert(win_id, old_total);
                api.win_total_sizes.insert(win_id, new_total);
                (api.x_resize_window)(api.display, win, cw, new_total.1);
                for (&child_xwin, &parent_id) in &api.gl_child_parents {
                    if parent_id == win_id {
                        if let Some(&(cx, cy, gcw, gch)) = api.gl_child_rects.get(&child_xwin) {
                            (api.x_move_resize_window)(
                                api.display,
                                child_xwin as c_ulong,
                                cx,
                                cy.saturating_add(top_inset as i32),
                                gcw.max(1),
                                gch.max(1),
                            );
                        }
                    }
                }
                (api.x_flush)(api.display);
            }
        }
    });
}

pub fn window_top_inset(win_id: u64) -> u32 {
    if use_wayland() {
        return wayland_backend::window_top_inset(win_id);
    }
    if active_backend() == DisplayBackend::Headless {
        return 0;
    }
    with_x11(|api| api.win_top_inset.get(&win_id).copied().unwrap_or(0)).unwrap_or(0)
}

pub fn window_content_size(win_id: u64) -> Option<(u32, u32)> {
    if use_wayland() {
        return wayland_backend::window_content_size(win_id);
    }
    if active_backend() == DisplayBackend::Headless {
        return None;
    }
    with_x11(|api| api.win_sizes.get(&win_id).copied()).flatten()
}

pub fn get_window_root_pos(win_id: u64) -> Option<(i32, i32)> {
    if use_wayland() {
        return wayland_backend::get_window_root_pos(win_id);
    }
    if active_backend() == DisplayBackend::Headless {
        return None;
    }
    with_x11(|api| unsafe {
        let &win = api.windows.get(&win_id)?;
        let mut rx: c_int = 0;
        let mut ry: c_int = 0;
        let mut child: c_ulong = 0;
        let ok = (api.x_translate_coordinates)(
            api.display,
            win,
            api.root,
            0,
            0,
            &raw mut rx,
            &raw mut ry,
            &raw mut child,
        );
        if ok != 0 {
            api.win_pos.insert(win_id, (rx, ry));
            Some((rx, ry))
        } else {
            api.win_pos.get(&win_id).copied()
        }
    })
    .flatten()
}

pub fn set_window_title(win_id: u64, title: &str) {
    if use_wayland() {
        wayland_backend::set_window_title(win_id, title);
        return;
    }
    if active_backend() == DisplayBackend::Headless {
        return;
    }
    let _ = with_x11(|api| unsafe {
        if let Some(&win) = api.windows.get(&win_id) {
            if {
            static TRACE_GUI: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            *TRACE_GUI.get_or_init(|| std::env::var_os("MACRUN_TRACE_GUI").is_some())
        } {
                eprintln!("[macrun-gui] X11 set_window_title(id={win_id}, title={title:?})");
            }
            if let Ok(ctitle) = CString::new(title) {
                (api.x_store_name)(api.display, win, ctitle.as_ptr());
                (api.x_flush)(api.display);
            }
        }
    });
}

pub fn destroy_window(win_id: u64) {
    if use_wayland() {
        wayland_backend::destroy_window(win_id);
        return;
    }
    if active_backend() == DisplayBackend::Headless {
        return;
    }
    let _ = with_x11(|api| unsafe {
        if let Some(win) = api.windows.remove(&win_id) {
            api.xwin_to_id.remove(&win);
            api.win_sizes.remove(&win_id);
            api.win_total_sizes.remove(&win_id);
            api.win_stale_total_size.remove(&win_id);
            api.win_top_inset.remove(&win_id);
            api.win_override_redirect.remove(&win_id);
            api.win_pos.remove(&win_id);
            let rects = &mut api.gl_child_rects;
            api.gl_child_parents.retain(|child, &mut p| {
                if p == win_id {
                    rects.remove(child);
                    false
                } else {
                    true
                }
            });
            (api.x_destroy_window)(api.display, win);
            (api.x_flush)(api.display);
        }
    });
}

/// Return the raw X11 `Display*` pointer when X11 is initialized.
pub fn x11_display_ptr() -> Option<*mut c_void> {
    if active_backend() != DisplayBackend::X11 {
        return None;
    }
    with_x11(|api| api.display)
}

/// Create an unmapped child X11 `InputOutput` window (or Wayland GL subsurface) matching `visual_id` under `parent_win_id`.
pub fn create_gl_child_window(
    parent_win_id: u64,
    visual_id: u32,
    x: i32,
    y: i32,
    w: u32,
    h: u32,
) -> Option<u64> {
    if use_wayland() {
        return wayland_backend::create_gl_child_window(parent_win_id, visual_id, x, y, w, h);
    }
    if active_backend() == DisplayBackend::Headless {
        return None;
    }
    with_x11(|api| unsafe {
        let &parent_xwin = api.windows.get(&parent_win_id)?;
        let top_inset = api.win_top_inset.get(&parent_win_id).copied().unwrap_or(0);

        let mut visual = api.visual;
        let mut depth = api.depth;
        if visual_id != 0 {
            const VISUAL_ID_MASK: isize = 0x1;
            let mut tmpl = XVisualInfo {
                visualid: visual_id as c_ulong,
                ..XVisualInfo::default()
            };
            let mut nitems: c_int = 0;
            let vis_info = (api.x_get_visual_info)(
                api.display,
                VISUAL_ID_MASK,
                &raw mut tmpl,
                &raw mut nitems,
            );
            if !vis_info.is_null() {
                if nitems > 0 {
                    visual = (*vis_info).visual;
                    depth = (*vis_info).depth;
                }
                (api.x_free)(vis_info as *mut c_void);
            }
        }

        const ALLOC_NONE: c_int = 0;
        let colormap = (api.x_create_colormap)(api.display, api.root, visual, ALLOC_NONE);

        const CW_BACK_PIXEL: c_ulong = 1 << 1;
        const CW_BORDER_PIXEL: c_ulong = 1 << 3;
        const CW_EVENT_MASK: c_ulong = 1 << 11;
        const CW_COLORMAP: c_ulong = 1 << 13;
        const EXPOSURE_MASK: isize = 1 << 15;
        const INPUT_OUTPUT: c_uint = 1;

        let mut attrs = XSetWindowAttributes {
            background_pixmap: 0,
            background_pixel: 0,
            border_pixmap: 0,
            border_pixel: 0,
            bit_gravity: 0,
            win_gravity: 0,
            backing_store: 0,
            backing_planes: 0,
            backing_pixel: 0,
            save_under: 0,
            event_mask: EXPOSURE_MASK,
            do_not_propagate_mask: 0,
            override_redirect: 0,
            colormap,
            cursor: 0,
        };

        let child_xwin = (api.x_create_window)(
            api.display,
            parent_xwin,
            x,
            y.saturating_add(top_inset as i32),
            w.max(1),
            h.max(1),
            0,
            depth,
            INPUT_OUTPUT,
            visual,
            CW_BACK_PIXEL | CW_BORDER_PIXEL | CW_COLORMAP | CW_EVENT_MASK,
            &raw mut attrs,
        );
        if child_xwin == 0 {
            if colormap != 0 {
                (api.x_free_colormap)(api.display, colormap);
            }
            return None;
        }
        let child_u64 = child_xwin as u64;
        api.gl_child_colormaps.insert(child_u64, colormap);
        api.gl_child_parents.insert(child_u64, parent_win_id);
        api.gl_child_rects.insert(child_u64, (x, y, w.max(1), h.max(1)));
        (api.x_flush)(api.display);
        Some(child_u64)
    })
    .flatten()
}

pub fn map_gl_child_window(xwin_child: u64) {
    if xwin_child == 0 {
        return;
    }
    if use_wayland() {
        wayland_backend::map_gl_child_window(xwin_child);
        return;
    }
    if active_backend() == DisplayBackend::Headless {
        return;
    }
    let _ = with_x11(|api| unsafe {
        (api.x_map_window)(api.display, xwin_child as c_ulong);
        (api.x_flush)(api.display);
    });
}

pub fn unmap_gl_child_window(xwin_child: u64) {
    if xwin_child == 0 {
        return;
    }
    if use_wayland() {
        wayland_backend::unmap_gl_child_window(xwin_child);
        return;
    }
    if active_backend() == DisplayBackend::Headless {
        return;
    }
    let _ = with_x11(|api| unsafe {
        (api.x_unmap_window)(api.display, xwin_child as c_ulong);
        (api.x_flush)(api.display);
    });
}

pub fn update_gl_child_window(
    xwin_child: u64,
    parent_win_id: u64,
    x: i32,
    y: i32,
    w: u32,
    h: u32,
) {
    if xwin_child == 0 {
        return;
    }
    if use_wayland() {
        wayland_backend::update_gl_child_window(xwin_child, parent_win_id, x, y, w, h);
        return;
    }
    if active_backend() == DisplayBackend::Headless {
        return;
    }
    let _ = with_x11(|api| unsafe {
        let top_inset = api.win_top_inset.get(&parent_win_id).copied().unwrap_or(0);
        api.gl_child_rects.insert(xwin_child, (x, y, w.max(1), h.max(1)));
        (api.x_move_resize_window)(
            api.display,
            xwin_child as c_ulong,
            x,
            y.saturating_add(top_inset as i32),
            w.max(1),
            h.max(1),
        );
        (api.x_flush)(api.display);
    });
}

pub fn destroy_gl_child_window(xwin_child: u64) {
    if xwin_child == 0 {
        return;
    }
    if use_wayland() {
        wayland_backend::destroy_gl_child_window(xwin_child);
        return;
    }
    if active_backend() == DisplayBackend::Headless {
        return;
    }
    let _ = with_x11(|api| unsafe {
        let parent_alive = api.gl_child_parents.remove(&xwin_child).is_some();
        api.gl_child_rects.remove(&xwin_child);
        if parent_alive {
            (api.x_destroy_window)(api.display, xwin_child as c_ulong);
        }
        if let Some(cmap) = api.gl_child_colormaps.remove(&xwin_child) {
            if cmap != 0 {
                (api.x_free_colormap)(api.display, cmap);
            }
        }
        (api.x_flush)(api.display);
    });
}

/// Capture the visible content region of `win_id` as tightly packed 32-bit BGRA bytes.
pub fn capture_window_bgra(win_id: u64) -> Option<(u32, u32, Vec<u8>)> {
    if use_wayland() {
        return wayland_backend::capture_window_bgra(win_id);
    }
    if active_backend() == DisplayBackend::Headless {
        return None;
    }
    with_x11(|api| unsafe {
        let &xwin = api.windows.get(&win_id)?;
        let top_inset = api.win_top_inset.get(&win_id).copied().unwrap_or(0);
        let mut attrs: XWindowAttributes = core::mem::zeroed();
        if (api.x_get_window_attributes)(api.display, xwin, &raw mut attrs) == 0 {
            return None;
        }
        const IS_VIEWABLE: c_int = 2;
        if attrs.map_state != IS_VIEWABLE
            || attrs.width <= 0
            || attrs.height <= top_inset as i32
        {
            return None;
        }
        let cap_w = attrs.width as u32;
        let cap_h = (attrs.height as u32).saturating_sub(top_inset);
        if cap_w == 0 || cap_h == 0 {
            return None;
        }

        const ALL_PLANES: c_ulong = !0;
        const ZPIXMAP: c_int = 2;
        let img = (api.x_get_image)(
            api.display,
            xwin,
            0,
            top_inset as i32,
            cap_w,
            cap_h,
            ALL_PLANES,
            ZPIXMAP,
        );
        if img.is_null() {
            return None;
        }

        let out = if !(*img).data.is_null()
            && (*img).width > 0
            && (*img).height > 0
            && (*img).bytes_per_line > 0
        {
            let w = ((*img).width as u32).min(cap_w) as usize;
            let h = ((*img).height as u32).min(cap_h) as usize;
            let bpl = (*img).bytes_per_line as usize;
            let bpp = ((*img).bits_per_pixel.max(8) as usize) / 8;
            let mut buf = vec![0u8; w.saturating_mul(h).saturating_mul(4)];
            let src_ptr = (*img).data as *const u8;
            if bpp == 4 && bpl >= w * 4 {
                for row in 0..h {
                    let src_row = core::slice::from_raw_parts(src_ptr.add(row * bpl), w * 4);
                    let dst_off = row * w * 4;
                    buf[dst_off..dst_off + w * 4].copy_from_slice(src_row);
                }
                Some((w as u32, h as u32, buf))
            } else if bpp == 3 && bpl >= w * 3 {
                for row in 0..h {
                    let src_row = core::slice::from_raw_parts(src_ptr.add(row * bpl), w * 3);
                    let dst_off = row * w * 4;
                    for col in 0..w {
                        buf[dst_off + col * 4] = src_row[col * 3];
                        buf[dst_off + col * 4 + 1] = src_row[col * 3 + 1];
                        buf[dst_off + col * 4 + 2] = src_row[col * 3 + 2];
                        buf[dst_off + col * 4 + 3] = 0xff;
                    }
                }
                Some((w as u32, h as u32, buf))
            } else {
                None
            }
        } else {
            None
        };

        if let Some(destroy) = (*img).f.destroy_image {
            destroy(img);
        } else {
            (api.x_free)(img as *mut c_void);
        }
        out
    })
    .flatten()
}

unsafe fn put_bgra_ximage(
    api: &X11Api,
    win: c_ulong,
    dest_x: i32,
    dest_y: i32,
    width: u32,
    height: u32,
    bytes_per_row: u32,
    pixels: *mut u8,
) {
    const ZPIXMAP: c_int = 2;
    let img = unsafe {
        (api.x_create_image)(
            api.display,
            api.visual,
            api.depth as c_uint,
            ZPIXMAP,
            0,
            pixels as *mut c_char,
            width,
            height,
            32,
            bytes_per_row as c_int,
        )
    };
    if !img.is_null() {
        unsafe {
            (api.x_put_image)(
                api.display,
                win,
                api.gc,
                img,
                0,
                0,
                dest_x,
                dest_y,
                width,
                height,
            );
            (api.x_flush)(api.display);
            // Note: do NOT call XDestroyImage because it would free `pixels`!
            unsafe extern "C" {
                fn free(p: *mut c_void);
            }
            free(img);
        }
    }
}

/// Blit a 32-bit BGRA pixel buffer at an explicit `(dest_x, dest_y)` offset inside a window.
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
    if use_wayland() {
        wayland_backend::present_bgra_region(
            win_id,
            dest_x,
            dest_y,
            width,
            height,
            bytes_per_row,
            pixels,
        );
        return;
    }
    if active_backend() == DisplayBackend::Headless {
        return;
    }
    let _ = with_x11(|api| unsafe {
        if let Some(&win) = api.windows.get(&win_id) {
            put_bgra_ximage(
                api,
                win,
                dest_x,
                dest_y,
                width,
                height,
                bytes_per_row,
                pixels,
            );
        }
    });
}

/// Blit multiple disjoint 32-bit BGRA regions into a window and commit once on Wayland.
pub fn present_bgra_regions(
    win_id: u64,
    regions: &[(i32, i32, u32, u32, u32, *const u8)],
) {
    if regions.is_empty() {
        return;
    }
    if use_wayland() {
        wayland_backend::present_bgra_regions(win_id, regions);
        return;
    }
    if active_backend() == DisplayBackend::Headless {
        return;
    }
    let _ = with_x11(|api| unsafe {
        if let Some(&win) = api.windows.get(&win_id) {
            for &(dest_x, dest_y, width, height, bytes_per_row, pixels) in regions {
                if pixels.is_null() || width == 0 || height == 0 {
                    continue;
                }
                put_bgra_ximage(
                    api,
                    win,
                    dest_x,
                    dest_y,
                    width,
                    height,
                    bytes_per_row,
                    pixels as *mut u8,
                );
            }
        }
    });
}

/// Blit a 32-bit BGRA pixel buffer directly to a window below any top menu inset,
/// scaling with aspect-ratio-preserving black letterbox/pillarbox when the compositor's
/// surface size differs from `(width, height)` (e.g., fullscreen video on 3440x1440).
pub fn present_bgra_fit(win_id: u64, width: u32, height: u32, bytes_per_row: u32, pixels: *mut u8) {
    if pixels.is_null() || width == 0 || height == 0 {
        return;
    }
    if use_wayland() {
        wayland_backend::present_bgra_fit(win_id, width, height, bytes_per_row, pixels);
        return;
    }
    present_bgra(win_id, width, height, bytes_per_row, pixels);
}

/// Blit a 32-bit BGRA pixel buffer directly to a window below any top menu inset.
pub fn present_bgra(win_id: u64, width: u32, height: u32, bytes_per_row: u32, pixels: *mut u8) {
    if pixels.is_null() || width == 0 || height == 0 {
        return;
    }
    if use_wayland() {
        wayland_backend::present_bgra(win_id, width, height, bytes_per_row, pixels);
        return;
    }
    if active_backend() == DisplayBackend::Headless {
        return;
    }
    let _ = with_x11(|api| unsafe {
        if let Some(&win) = api.windows.get(&win_id) {
            let top_inset = api.win_top_inset.get(&win_id).copied().unwrap_or(0);
            if {
            static TRACE_GUI: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            *TRACE_GUI.get_or_init(|| std::env::var_os("MACRUN_TRACE_GUI").is_some())
        } {
                static PRESENT_COUNTS: Mutex<Option<HashMap<u64, u32>>> = Mutex::new(None);
                let count = {
                    let mut g = PRESENT_COUNTS.lock().unwrap();
                    let m = g.get_or_insert_with(HashMap::new);
                    let c = m.entry(win_id).or_insert(0);
                    *c += 1;
                    *c
                };
                if count <= 5 {
                    let total_px = (width as usize).saturating_mul(height as usize);
                    let slice = core::slice::from_raw_parts(
                        pixels,
                        (bytes_per_row as usize).saturating_mul(height as usize),
                    );
                    let mut non_zero = 0usize;
                    let step = ((width as usize) / 64).max(1) * 4;
                    let mut off = 0usize;
                    while off + 4 <= slice.len() {
                        if slice[off] != 0 || slice[off + 1] != 0 || slice[off + 2] != 0 {
                            non_zero += 1;
                        }
                        off += step;
                    }
                    eprintln!(
                        "[macrun-gui] X11 present_bgra(id={win_id}, {width}x{height}, bpr={bytes_per_row}, sample_nonzero={non_zero}/{}, frame={count})",
                        (total_px / ((width as usize / 64).max(1))).max(1)
                    );
                }
            }
            put_bgra_ximage(
                api,
                win,
                0,
                top_inset as i32,
                width,
                height,
                bytes_per_row,
                pixels,
            );
            if let Some(dump_dir) = {
                static DUMP_DIR: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
                DUMP_DIR
                    .get_or_init(|| {
                        std::env::var("MACRUN_DUMP_FRAMES_DIR")
                            .ok()
                            .filter(|s| !s.is_empty())
                    })
                    .as_deref()
            } {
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
                        let header = format!("P6\n{} {}\n255\n", width, height);
                        rgb.extend_from_slice(header.as_bytes());
                        for y in 0..height as usize {
                            let row_off = y * (bytes_per_row as usize);
                            for x in 0..width as usize {
                                let p = row_off + x * 4;
                                if p + 3 <= slice.len() {
                                    rgb.push(slice[p + 2]); // R
                                    rgb.push(slice[p + 1]); // G
                                    rgb.push(slice[p]);     // B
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
    });
}

/// Drain pending display events without blocking and translate them into `X11Event`s.
pub fn pump_events() -> Vec<X11Event> {
    if use_wayland() {
        return wayland_backend::pump_events();
    }
    if active_backend() == DisplayBackend::Headless {
        return Vec::new();
    }
    with_x11(|api| unsafe {
        let mut events = Vec::new();
        let mut latest_move: HashMap<u64, (i32, i32)> = HashMap::new();
        let mut latest_resize: HashMap<u64, (u32, u32)> = HashMap::new();
        let mut ev_buf = [0u64; 24]; // sizeof(XEvent) on x86_64 is 192 bytes, 8-byte aligned
        while (api.x_pending)(api.display) > 0 {
            (api.x_next_event)(api.display, ev_buf.as_mut_ptr() as *mut u8);
            let any = *(ev_buf.as_ptr() as *const XAnyEvent);
            match any.event_type {
                2 | 3 => {
                    // KeyPress (2) / KeyRelease (3)
                    let Some(&win_id) = api.xwin_to_id.get(&any.window) else {
                        continue;
                    };
                    let mut kev = *(ev_buf.as_ptr() as *const XKeyEvent);
                    let mut str_buf = [0u8; 32];
                    let mut keysym: c_ulong = 0;
                    let n = (api.x_lookup_string)(
                        &raw mut kev,
                        str_buf.as_mut_ptr() as *mut c_char,
                        str_buf.len() as c_int,
                        &raw mut keysym,
                        core::ptr::null_mut(),
                    );
                    let len = (n.max(0) as usize).min(str_buf.len());
                    let chars = String::from_utf8_lossy(&str_buf[..len]).into_owned();
                    if any.event_type == 2 {
                        events.push(X11Event::KeyDown {
                            win_id,
                            keycode: kev.detail,
                            keysym: keysym as u64,
                            chars,
                            state: kev.state,
                        });
                    } else {
                        events.push(X11Event::KeyUp {
                            win_id,
                            keycode: kev.detail,
                            keysym: keysym as u64,
                            chars,
                            state: kev.state,
                        });
                    }
                }
                4 => {
                    // ButtonPress
                    let Some(&win_id) = api.xwin_to_id.get(&any.window) else {
                        continue;
                    };
                    let bev = *(ev_buf.as_ptr() as *const XKeyEvent);
                    match bev.detail {
                        4 => events.push(X11Event::Scroll {
                            win_id,
                            x: bev.x,
                            y: bev.y,
                            delta_y: 3.0,
                            state: bev.state,
                        }),
                        5 => events.push(X11Event::Scroll {
                            win_id,
                            x: bev.x,
                            y: bev.y,
                            delta_y: -3.0,
                            state: bev.state,
                        }),
                        1..=3 => events.push(X11Event::MouseDown {
                            win_id,
                            button: bev.detail,
                            x: bev.x,
                            y: bev.y,
                            state: bev.state,
                        }),
                        _ => {}
                    }
                }
                5 => {
                    // ButtonRelease
                    let Some(&win_id) = api.xwin_to_id.get(&any.window) else {
                        continue;
                    };
                    let bev = *(ev_buf.as_ptr() as *const XKeyEvent);
                    if (1..=3).contains(&bev.detail) {
                        events.push(X11Event::MouseUp {
                            win_id,
                            button: bev.detail,
                            x: bev.x,
                            y: bev.y,
                            state: bev.state,
                        });
                    }
                }
                6 => {
                    // MotionNotify
                    let Some(&win_id) = api.xwin_to_id.get(&any.window) else {
                        continue;
                    };
                    let mev = *(ev_buf.as_ptr() as *const XKeyEvent);
                    events.push(X11Event::MouseMove {
                        win_id,
                        x: mev.x,
                        y: mev.y,
                        state: mev.state,
                    });
                }
                12 => {
                    // Expose
                    let Some(&win_id) = api.xwin_to_id.get(&any.window) else {
                        continue;
                    };
                    let eev = *(ev_buf.as_ptr() as *const XExposeEvent);
                    if eev.count == 0 {
                        events.push(X11Event::Expose { win_id });
                    }
                }
                22 => {
                    // ConfigureNotify
                    let cev = *(ev_buf.as_ptr() as *const XConfigureEvent);
                    let Some(&win_id) = api.xwin_to_id.get(&cev.window) else {
                        continue;
                    };
                    let mut rx: c_int = 0;
                    let mut ry: c_int = 0;
                    let mut child: c_ulong = 0;
                    if (api.x_translate_coordinates)(
                        api.display,
                        cev.window,
                        api.root,
                        0,
                        0,
                        &raw mut rx,
                        &raw mut ry,
                        &raw mut child,
                    ) != 0
                    {
                        latest_move.insert(win_id, (rx, ry));
                    }
                    if cev.width > 0 && cev.height > 0 {
                        let tot = (cev.width as u32, cev.height as u32);
                        if api.win_stale_total_size.get(&win_id) != Some(&tot) {
                            if api.win_total_sizes.get(&win_id) == Some(&tot) {
                                api.win_stale_total_size.remove(&win_id);
                            }
                            latest_resize.insert(win_id, tot);
                        }
                    }
                }
                33 => {
                    // ClientMessage (WM_DELETE_WINDOW)
                    let cm = *(ev_buf.as_ptr() as *const XClientMessageEvent);
                    let Some(&win_id) = api.xwin_to_id.get(&cm.window) else {
                        continue;
                    };
                    if cm.message_type == api.wm_protocols
                        && cm.format == 32
                        && (cm.data_l[0] as c_ulong) == api.wm_delete_window
                    {
                        events.push(X11Event::CloseRequested { win_id });
                    }
                }
                _ => {}
            }
        }
        for (win_id, (rx, ry)) in latest_move {
            if api.win_pos.get(&win_id).copied() != Some((rx, ry)) {
                api.win_pos.insert(win_id, (rx, ry));
                events.push(X11Event::Moved {
                    win_id,
                    x: rx,
                    y: ry,
                });
            }
        }
        for (win_id, (tw, th)) in latest_resize {
            let inset = api.win_top_inset.get(&win_id).copied().unwrap_or(0);
            let content_h = th.saturating_sub(inset).max(1);
            let new_sz = (tw, content_h);
            api.win_total_sizes.insert(win_id, (tw, th));
            if api.win_sizes.get(&win_id).copied() != Some(new_sz) {
                api.win_sizes.insert(win_id, new_sz);
                events.push(X11Event::Resize {
                    win_id,
                    width: new_sz.0,
                    height: new_sz.1,
                });
            }
        }
        events
    })
    .unwrap_or_default()
}
