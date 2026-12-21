use super::*;

// ---------------------------------------------------------------------------
// Shared memory buffer slot for wl_shm
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SlotDamage {
    Clean,
    Rect(i32, i32, i32, i32),
    Full,
}

impl SlotDamage {
    pub(super) fn union_rect(&mut self, r: (i32, i32, i32, i32)) {
        if r.2 <= 0 || r.3 <= 0 {
            return;
        }
        *self = match *self {
            SlotDamage::Clean => SlotDamage::Rect(r.0, r.1, r.2, r.3),
            SlotDamage::Rect(ox, oy, ow, oh) => {
                let ux0 = ox.min(r.0);
                let uy0 = oy.min(r.1);
                let ux1 = (ox + ow).max(r.0 + r.2);
                let uy1 = (oy + oh).max(r.1 + r.3);
                SlotDamage::Rect(ux0, uy0, ux1 - ux0, uy1 - uy0)
            }
            SlotDamage::Full => SlotDamage::Full,
        };
    }
}

pub(super) struct ShmBuffer {
    pub(super) wl_buffer: *mut c_void,
    pub(super) ptr: *mut u8,
    pub(super) size: usize,
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) busy: Box<AtomicBool>,
    pub(super) damage: SlotDamage,
}

pub(super) struct GlSubsurface {
    pub(super) wl_surface: *mut c_void,
    pub(super) wl_subsurface: *mut c_void,
    pub(super) wl_egl_window: *mut c_void,
    pub(super) parent_win_id: u64,
    pub(super) x: i32,
    pub(super) y: i32,
    pub(super) w: u32,
    pub(super) h: u32,
    pub(super) last_top_inset: u32,
}

pub(super) struct WlWindow {
    pub(super) wl_surface: *mut c_void,
    pub(super) xdg_surface: *mut c_void,
    pub(super) xdg_toplevel: *mut c_void,
    pub(super) xdg_popup: *mut c_void,
    pub(super) decoration: *mut c_void,
    pub(super) override_redirect: bool,
    pub(super) visible: bool,
    pub(super) configured: bool,
    pub(super) dirty: bool,
    /// Accumulated surface-coordinate damage rect `(x, y, w, h)` for `WL_SURFACE_DAMAGE_BUFFER`.
    /// `None` means the full surface is damaged.
    pub(super) dirty_rect: Option<(i32, i32, i32, i32)>,
    pub(super) pos: (i32, i32),
    pub(super) content_size: (u32, u32),
    pub(super) pending_config_size: Option<(u32, u32)>,
    pub(super) pending_config_forced: bool,
    pub(super) recent_committed_sizes: Vec<(u32, u32)>,
    pub(super) top_inset: u32,
    pub(super) title: String,
    pub(super) fullscreen_display_id: Option<u32>,
    /// Explicit `(parent_win_id, rel_x, rel_y)` anchor for Wayland `xdg_popup` menus.
    pub(super) popup_parent: Option<(u64, i32, i32)>,
    /// Persistent full-surface BGRA backing store (`width * (content_h + top_inset) * 4`).
    pub(super) canvas: Vec<u8>,
    pub(super) canvas_w: u32,
    pub(super) canvas_h: u32,
    /// Double-buffered wl_shm slots.
    pub(super) buffers: Vec<ShmBuffer>,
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

pub(super) struct WlOutputRecord {
    pub(super) proxy: *mut c_void,
    pub(super) info: HostDisplayInfo,
    pub(super) description: String,
}

#[derive(Default)]
pub(super) struct DataOfferState {
    pub(super) mimes: Vec<String>,
    pub(super) source_actions: u32,
    pub(super) selected_action: u32,
    pub(super) accepted: bool,
}

pub(super) struct WaylandState {
    pub(super) display: *mut c_void,
    pub(super) fd: c_int,
    pub(super) wl_display_flush: FnWlDisplayFlush,
    pub(super) wl_display_roundtrip: FnWlDisplayRoundtrip,
    pub(super) wl_display_dispatch_pending: FnWlDisplayDispatchPending,
    pub(super) wl_display_prepare_read: FnWlDisplayPrepareRead,
    pub(super) wl_display_cancel_read: FnWlDisplayCancelRead,
    pub(super) wl_display_read_events: FnWlDisplayReadEvents,
    pub(super) wl_proxy_marshal_array_flags: FnWlProxyMarshalArrayFlags,
    pub(super) wl_proxy_add_dispatcher: FnWlProxyAddDispatcher,
    pub(super) wl_proxy_get_version: FnWlProxyGetVersion,

    // Core wl_interface pointers loaded from libwayland-client.so.0
    pub(super) if_compositor: *const WlInterface,
    pub(super) if_subcompositor: *const WlInterface,
    pub(super) if_subsurface: *const WlInterface,
    pub(super) if_surface: *const WlInterface,
    pub(super) if_region: *const WlInterface,
    pub(super) if_shm: *const WlInterface,
    pub(super) if_shm_pool: *const WlInterface,
    pub(super) if_buffer: *const WlInterface,
    pub(super) if_seat: *const WlInterface,
    pub(super) if_pointer: *const WlInterface,
    pub(super) if_keyboard: *const WlInterface,
    pub(super) if_output: *const WlInterface,
    pub(super) if_data_device_manager: *const WlInterface,
    pub(super) if_data_device: *const WlInterface,
    pub(super) xdg: XdgInterfaces,

    pub(super) wl_egl: Option<WlEglFns>,
    pub(super) xkb_fns: Option<XkbFns>,
    pub(super) xkb_ctx: *mut c_void,
    pub(super) xkb_keymap: *mut c_void,
    pub(super) xkb_state: *mut c_void,

    // Bound globals
    pub(super) registry: *mut c_void,
    pub(super) compositor: *mut c_void,
    pub(super) compositor_version: u32,
    pub(super) subcompositor: *mut c_void,
    pub(super) shm: *mut c_void,
    pub(super) xdg_wm_base: *mut c_void,
    pub(super) decoration_manager: *mut c_void,
    pub(super) seat: *mut c_void,
    pub(super) pointer: *mut c_void,
    pub(super) keyboard: *mut c_void,
    pub(super) data_device_manager: *mut c_void,
    pub(super) data_device: *mut c_void,
    pub(super) data_offers: HashMap<usize, DataOfferState>,
    pub(super) dnd_active_offer: *mut c_void,
    pub(super) dnd_active_serial: u32,
    pub(super) dnd_focus_win: Option<u64>,
    pub(super) dnd_focus_offset: (i32, i32),
    pub(super) dnd_pos: (i32, i32),
    pub(super) outputs: Vec<*mut c_void>,
    pub(super) output_infos: Vec<WlOutputRecord>,

    pub(super) screen_width: i32,
    pub(super) screen_height: i32,

    // Windows and input tracking
    pub(super) next_win_id: u64,
    pub(super) windows: HashMap<u64, WlWindow>,
    pub(super) surface_to_id: HashMap<usize, u64>,
    pub(super) xdg_surface_to_id: HashMap<usize, u64>,
    pub(super) xdg_toplevel_to_id: HashMap<usize, u64>,
    pub(super) xdg_popup_to_id: HashMap<usize, u64>,
    pub(super) gl_subsurfaces: HashMap<u64, GlSubsurface>,

    pub(super) pointer_focus_win: Option<u64>,
    pub(super) pointer_focus_offset: (i32, i32),
    pub(super) pointer_x: i32,
    pub(super) pointer_y: i32,
    pub(super) keyboard_focus_win: Option<u64>,
    pub(super) last_active_toplevel: Option<u64>,
    pub(super) mod_state: u32,

    pub(super) events: Vec<X11Event>,
}

unsafe impl Send for WaylandState {}

pub(super) static WAYLAND: Mutex<Option<Option<Box<WaylandState>>>> = Mutex::new(None);

// ---------------------------------------------------------------------------
// Helpers: dynamic loading & shared-memory fd creation
// ---------------------------------------------------------------------------

pub(super) unsafe fn load_sym<T>(handle: *mut c_void, name: &CStr) -> Option<T> {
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

pub(super) fn create_shm_fd(size: usize) -> Option<c_int> {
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
