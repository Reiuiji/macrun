use super::*;

// ============================================================================
// IOSurface (real heap-backed pixel surface for Qt6 backing stores)
// ============================================================================

pub(super) const IOSURFACE_MAGIC: u64 = 0x494f_5355_5246_315f;
pub(super) static NEXT_SURFACE_ID: AtomicU32 = AtomicU32::new(1);
pub(super) static NEXT_SURFACE_PORT: AtomicU32 = AtomicU32::new(0x5000_0003);
pub(super) static IOSURFACE_PORTS: OnceLock<Mutex<HashMap<u32, usize>>> = OnceLock::new();

pub(super) fn iosurface_ports() -> &'static Mutex<HashMap<u32, usize>> {
    IOSURFACE_PORTS.get_or_init(|| Mutex::new(HashMap::new()))
}

#[repr(C)]
pub(super) struct IoSurfaceObjcClass {
    pub(super) isa: *const IoSurfaceObjcClass,
    pub(super) superclass: *const IoSurfaceObjcClass,
    pub(super) cache: *const c_void,
    pub(super) vtable: *const c_void,
    pub(super) name: *const c_char,
}
unsafe impl Sync for IoSurfaceObjcClass {}

pub(super) static IOSURFACE_OBJC_CLASS: IoSurfaceObjcClass = IoSurfaceObjcClass {
    isa: &raw const IOSURFACE_OBJC_CLASS,
    superclass: core::ptr::null(),
    cache: core::ptr::null(),
    vtable: 0x4d41_4352_4f43_4c53usize as *const c_void,
    name: c"IOSurface".as_ptr(),
};

#[repr(C)]
pub(super) struct IoSurfaceObj {
    pub(super) isa: *const IoSurfaceObjcClass,
    pub(super) magic: u64,
    pub(super) refcount: AtomicUsize,
    pub(super) id: u32,
    pub(super) width: usize,
    pub(super) height: usize,
    pub(super) bytes_per_row: usize,
    pub(super) pixel_format: u32,
    pub(super) bytes_per_element: usize,
    pub(super) pixels: Vec<u8>,
}

#[inline]
pub(super) unsafe fn as_iosurface<'a>(s: *const c_void) -> Option<&'a IoSurfaceObj> {
    if !is_valid_ptr_addr(s) {
        return None;
    }
    let obj = unsafe { &*(s as *const IoSurfaceObj) };
    if obj.magic == IOSURFACE_MAGIC {
        Some(obj)
    } else {
        None
    }
}

pub fn retain_iosurface_if_valid(s: *mut c_void) -> bool {
    if let Some(obj) = unsafe { as_iosurface(s) } {
        obj.refcount.fetch_add(1, Ordering::Relaxed);
        true
    } else {
        false
    }
}

pub fn release_iosurface_if_valid(s: *mut c_void) -> bool {
    let Some(obj) = (unsafe { as_iosurface(s) }) else {
        return false;
    };
    if dec_ref_and_should_free(&obj.refcount) {
        unsafe {
            let ptr = s as *mut IoSurfaceObj;
            core::ptr::write_volatile(&raw mut (*ptr).magic, 0);
            drop(Box::from_raw(ptr));
        }
    }
    true
}

pub extern "C" fn io_surface_create(props: *const c_void) -> *mut c_void {
    let mut w = 1280usize;
    let mut h = 800usize;
    let mut bpr = 0usize;
    let mut fmt = 0x4247_5241u32; // 'BGRA'
    let mut bpe = 4usize;
    if !props.is_null() {
        if let Ok(g) = CF_DICT_INT_LOOKUP.read() {
            if let Some(lookup) = *g {
                if let Some(vw) = lookup(props, K_IOSURFACE_KEY_PTRS[5].0) {
                    w = vw.clamp(1, 7680);
                }
                if let Some(vh) = lookup(props, K_IOSURFACE_KEY_PTRS[3].0) {
                    h = vh.clamp(1, 4320);
                }
                if let Some(vb) = lookup(props, K_IOSURFACE_KEY_PTRS[2].0) {
                    bpr = vb;
                }
                if let Some(vf) = lookup(props, K_IOSURFACE_KEY_PTRS[4].0) {
                    fmt = vf as u32;
                }
                if let Some(ve) = lookup(props, K_IOSURFACE_KEY_PTRS[1].0) {
                    bpe = ve.clamp(1, 16);
                }
            }
        }
    }
    if bpr < w * bpe {
        bpr = (w * bpe + 63) & !63;
    }
    Box::into_raw(Box::new(IoSurfaceObj {
        isa: &raw const IOSURFACE_OBJC_CLASS,
        magic: IOSURFACE_MAGIC,
        refcount: AtomicUsize::new(1),
        id: NEXT_SURFACE_ID.fetch_add(1, Ordering::Relaxed),
        width: w,
        height: h,
        bytes_per_row: bpr,
        pixel_format: fmt,
        bytes_per_element: bpe,
        pixels: vec![0u8; bpr.saturating_mul(h).max(4)],
    })) as *mut c_void
}

/// If `surface` is a valid `IoSurfaceObj`, present its 32-bit BGRA pixels directly to `win_id`.
pub fn present_iosurface_to_window(surface: *mut c_void, win_id: u64) -> bool {
    let addr = surface as usize;
    if addr < 0x10000 || addr >= 0x0000_7fff_ffff_ffff || (addr & 7) != 0 || win_id == 0 {
        return false;
    }
    let obj = unsafe { &mut *(surface as *mut IoSurfaceObj) };
    if obj.magic != IOSURFACE_MAGIC {
        return false;
    }
    crate::x11_backend::present_bgra(
        win_id,
        obj.width as u32,
        obj.height as u32,
        obj.bytes_per_row as u32,
        obj.pixels.as_mut_ptr(),
    );
    true
}

pub extern "C" fn io_surface_get_id(s: *const c_void) -> u32 {
    if s.is_null() { 0 } else { unsafe { (*(s as *const IoSurfaceObj)).id } }
}

pub extern "C" fn io_surface_get_width(s: *const c_void) -> usize {
    if s.is_null() { 0 } else { unsafe { (*(s as *const IoSurfaceObj)).width } }
}

pub extern "C" fn io_surface_get_height(s: *const c_void) -> usize {
    if s.is_null() { 0 } else { unsafe { (*(s as *const IoSurfaceObj)).height } }
}

pub extern "C" fn io_surface_get_bpr(s: *const c_void) -> usize {
    if s.is_null() { 0 } else { unsafe { (*(s as *const IoSurfaceObj)).bytes_per_row } }
}

pub extern "C" fn io_surface_get_base_addr(s: *mut c_void) -> *mut c_void {
    if s.is_null() {
        core::ptr::null_mut()
    } else {
        unsafe { (*(s as *mut IoSurfaceObj)).pixels.as_mut_ptr() as *mut c_void }
    }
}

pub extern "C" fn io_surface_get_alloc_size(s: *const c_void) -> usize {
    if s.is_null() { 0 } else { unsafe { (*(s as *const IoSurfaceObj)).pixels.len() } }
}

pub extern "C" fn io_surface_align_property(_prop: *const c_void, value: usize) -> usize {
    (value + 63) & !63
}

pub extern "C" fn io_surface_ok() -> c_int {
    0
}

pub extern "C" fn io_surface_get_pixel_format(s: *const c_void) -> u32 {
    unsafe { as_iosurface(s) }
        .map(|o| o.pixel_format)
        .unwrap_or(0)
}

pub extern "C" fn io_surface_get_bytes_per_element(s: *const c_void) -> usize {
    unsafe { as_iosurface(s) }
        .map(|o| o.bytes_per_element)
        .unwrap_or(0)
}

pub extern "C" fn io_surface_get_plane_count(_s: *const c_void) -> usize {
    0
}

pub extern "C" fn io_surface_get_width_of_plane(s: *const c_void, plane: usize) -> usize {
    if plane == 0 {
        io_surface_get_width(s)
    } else {
        0
    }
}

pub extern "C" fn io_surface_get_height_of_plane(s: *const c_void, plane: usize) -> usize {
    if plane == 0 {
        io_surface_get_height(s)
    } else {
        0
    }
}

pub extern "C" fn io_surface_get_bpr_of_plane(s: *const c_void, plane: usize) -> usize {
    if plane == 0 {
        io_surface_get_bpr(s)
    } else {
        0
    }
}

pub extern "C" fn io_surface_get_bpe_of_plane(s: *const c_void, plane: usize) -> usize {
    if plane == 0 {
        io_surface_get_bytes_per_element(s)
    } else {
        0
    }
}

pub extern "C" fn io_surface_get_base_addr_of_plane(
    s: *mut c_void,
    plane: usize,
) -> *mut c_void {
    if plane == 0 {
        io_surface_get_base_addr(s)
    } else {
        core::ptr::null_mut()
    }
}

pub extern "C" fn io_surface_set_purgeable(
    _s: *mut c_void,
    _new_state: u32,
    old_state: *mut u32,
) -> c_int {
    if !old_state.is_null() {
        unsafe { *old_state = 0 };
    }
    0
}

pub extern "C" fn io_surface_create_mach_port(s: *mut c_void) -> u32 {
    if unsafe { as_iosurface(s) }.is_none() {
        return 0;
    }
    retain_iosurface_if_valid(s);
    let port = NEXT_SURFACE_PORT.fetch_add(0x100, Ordering::Relaxed);
    iosurface_ports().lock().unwrap().insert(port, s as usize);
    port
}

pub extern "C" fn io_surface_lookup_from_mach_port(port: u32) -> *mut c_void {
    let ptr = iosurface_ports()
        .lock()
        .unwrap()
        .get(&port)
        .copied()
        .unwrap_or(0) as *mut c_void;
    if !ptr.is_null() {
        retain_iosurface_if_valid(ptr);
    }
    ptr
}
