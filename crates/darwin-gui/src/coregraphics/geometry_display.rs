use super::*;

// ============================================================================
// CGAffineTransform (real 2D matrix math)
// ============================================================================

pub extern "C" fn cg_affine_make_scale(sx: f64, sy: f64) -> CGAffineTransform {
    CGAffineTransform {
        a: sx,
        b: 0.0,
        c: 0.0,
        d: sy,
        tx: 0.0,
        ty: 0.0,
    }
}

pub extern "C" fn cg_affine_make_translation(tx: f64, ty: f64) -> CGAffineTransform {
    CGAffineTransform {
        a: 1.0,
        b: 0.0,
        c: 0.0,
        d: 1.0,
        tx,
        ty,
    }
}

pub extern "C" fn cg_affine_make_rotation(angle: f64) -> CGAffineTransform {
    let (s, c) = angle.sin_cos();
    CGAffineTransform {
        a: c,
        b: s,
        c: -s,
        d: c,
        tx: 0.0,
        ty: 0.0,
    }
}

pub extern "C" fn cg_affine_concat(
    t1: CGAffineTransform,
    t2: CGAffineTransform,
) -> CGAffineTransform {
    CGAffineTransform {
        a: t1.a * t2.a + t1.b * t2.c,
        b: t1.a * t2.b + t1.b * t2.d,
        c: t1.c * t2.a + t1.d * t2.c,
        d: t1.c * t2.b + t1.d * t2.d,
        tx: t1.tx * t2.a + t1.ty * t2.c + t2.tx,
        ty: t1.tx * t2.b + t1.ty * t2.d + t2.ty,
    }
}

pub extern "C" fn cg_affine_scale(
    t: CGAffineTransform,
    sx: f64,
    sy: f64,
) -> CGAffineTransform {
    cg_affine_concat(cg_affine_make_scale(sx, sy), t)
}

pub extern "C" fn cg_affine_translate(
    t: CGAffineTransform,
    tx: f64,
    ty: f64,
) -> CGAffineTransform {
    cg_affine_concat(cg_affine_make_translation(tx, ty), t)
}

pub extern "C" fn cg_affine_rotate(t: CGAffineTransform, angle: f64) -> CGAffineTransform {
    cg_affine_concat(cg_affine_make_rotation(angle), t)
}

pub extern "C" fn cg_affine_invert(t: CGAffineTransform) -> CGAffineTransform {
    let det = t.a * t.d - t.b * t.c;
    if det.abs() < 1e-12 {
        return t;
    }
    let inv = 1.0 / det;
    CGAffineTransform {
        a: t.d * inv,
        b: -t.b * inv,
        c: -t.c * inv,
        d: t.a * inv,
        tx: (t.c * t.ty - t.d * t.tx) * inv,
        ty: (t.b * t.tx - t.a * t.ty) * inv,
    }
}

pub extern "C" fn cg_affine_is_identity(t: CGAffineTransform) -> u8 {
    if t.a == 1.0 && t.b == 0.0 && t.c == 0.0 && t.d == 1.0 && t.tx == 0.0 && t.ty == 0.0 {
        1
    } else {
        0
    }
}

// ============================================================================
// CGDisplay (backed by real Linux X11/XWayland screen size)
// ============================================================================

pub(super) const MAIN_DISPLAY_ID: u32 = 1;

pub(super) fn lookup_display(display: u32) -> x11_backend::HostDisplayInfo {
    let list = x11_backend::list_displays();
    let target = if display == 0 { MAIN_DISPLAY_ID } else { display };
    list.iter()
        .find(|d| d.display_id == target)
        .or_else(|| list.first())
        .cloned()
        .unwrap_or_else(|| x11_backend::HostDisplayInfo {
            display_id: 1,
            name: "Built-in Display".to_string(),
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
            is_main: true,
        })
}

pub extern "C" fn cg_main_display_id() -> u32 {
    x11_backend::list_displays()
        .first()
        .map(|d| d.display_id)
        .unwrap_or(MAIN_DISPLAY_ID)
}

pub extern "C" fn cg_get_online_display_list(
    max_displays: u32,
    online_displays: *mut u32,
    display_count: *mut u32,
) -> c_int {
    let list = x11_backend::list_displays();
    let total = list.len() as u32;
    if !online_displays.is_null() {
        let take = total.min(max_displays) as usize;
        for (i, d) in list.iter().take(take).enumerate() {
            unsafe { *online_displays.add(i) = d.display_id };
        }
        if !display_count.is_null() {
            unsafe { *display_count = take as u32 };
        }
    } else if !display_count.is_null() {
        unsafe { *display_count = total };
    }
    0 // kCGErrorSuccess
}

pub extern "C" fn cg_display_bounds(display: u32) -> CGRect {
    let d = lookup_display(display);
    CGRect {
        origin: CGPoint {
            x: d.x as f64,
            y: d.y as f64,
        },
        size: CGSize {
            width: d.width as f64,
            height: d.height as f64,
        },
    }
}

pub extern "C" fn cg_display_screen_size(display: u32) -> CGSize {
    let d = lookup_display(display);
    let pw = if d.phys_w_mm > 0 { d.phys_w_mm as f64 } else { (d.width as f64) * 25.4 / 96.0 };
    let ph = if d.phys_h_mm > 0 { d.phys_h_mm as f64 } else { (d.height as f64) * 25.4 / 96.0 };
    CGSize {
        width: pw,
        height: ph,
    }
}

pub extern "C" fn cg_display_pixels_wide(display: u32) -> usize {
    lookup_display(display).width as usize
}

pub extern "C" fn cg_display_pixels_high(display: u32) -> usize {
    lookup_display(display).height as usize
}

pub extern "C" fn cg_display_serial_number(display: u32) -> u32 {
    lookup_display(display).display_id
}

pub extern "C" fn cg_display_vendor_number(display: u32) -> u32 {
    0x0610 + lookup_display(display).display_id
}

pub extern "C" fn cg_display_model_number(display: u32) -> u32 {
    0xA000 + lookup_display(display).display_id
}

pub extern "C" fn cg_display_unit_number(display: u32) -> u32 {
    lookup_display(display).display_id.saturating_sub(1)
}

pub const CG_DISPLAY_IO_SERVICE_BASE: u32 = 0x4449_0000;

pub extern "C" fn cg_display_io_service_port(display: u32) -> u32 {
    CG_DISPLAY_IO_SERVICE_BASE | (lookup_display(display).display_id & 0xFFFF)
}

pub extern "C" fn cg_display_primary_display(display: u32) -> u32 {
    if display == 0 { cg_main_display_id() } else { display }
}

pub(super) const CG_DISPLAY_MODE_MAGIC: u64 = 0x4347_444d_4f44_4531;

#[repr(C)]
pub(super) struct CGDisplayModeObj {
    pub(super) magic: u64,
    pub(super) refcount: AtomicUsize,
    pub(super) width: usize,
    pub(super) height: usize,
    pub(super) refresh_rate: f64,
}

#[inline]
pub(super) unsafe fn as_cg_display_mode<'a>(mode: *const c_void) -> Option<&'a CGDisplayModeObj> {
    if !is_valid_ptr_addr(mode) {
        return None;
    }
    let obj = unsafe { &*(mode as *const CGDisplayModeObj) };
    if obj.magic == CG_DISPLAY_MODE_MAGIC {
        Some(obj)
    } else {
        None
    }
}

pub(super) fn retain_cg_display_mode_if_valid(mode: *mut c_void) -> bool {
    if let Some(obj) = unsafe { as_cg_display_mode(mode) } {
        obj.refcount.fetch_add(1, Ordering::Relaxed);
        true
    } else {
        false
    }
}

pub(super) fn release_cg_display_mode_if_valid(mode: *mut c_void) -> bool {
    let Some(obj) = (unsafe { as_cg_display_mode(mode) }) else {
        return false;
    };
    if dec_ref_and_should_free(&obj.refcount) {
        unsafe {
            let ptr = mode as *mut CGDisplayModeObj;
            core::ptr::write_volatile(&raw mut (*ptr).magic, 0);
            drop(Box::from_raw(ptr));
        }
    }
    true
}

pub extern "C" fn cg_display_copy_display_mode(display: u32) -> *mut c_void {
    let d = lookup_display(display);
    Box::into_raw(Box::new(CGDisplayModeObj {
        magic: CG_DISPLAY_MODE_MAGIC,
        refcount: AtomicUsize::new(1),
        width: d.width as usize,
        height: d.height as usize,
        refresh_rate: if d.refresh_hz > 0.0 { d.refresh_hz } else { 60.0 },
    })) as *mut c_void
}

pub extern "C" fn cg_display_mode_get_width(mode: *const c_void) -> usize {
    unsafe { as_cg_display_mode(mode) }
        .map(|m| m.width)
        .unwrap_or(1920)
}

pub extern "C" fn cg_display_mode_get_height(mode: *const c_void) -> usize {
    unsafe { as_cg_display_mode(mode) }
        .map(|m| m.height)
        .unwrap_or(1080)
}

pub extern "C" fn cg_display_mode_get_refresh_rate(mode: *const c_void) -> f64 {
    unsafe { as_cg_display_mode(mode) }
        .map(|m| m.refresh_rate)
        .unwrap_or(60.0)
}

pub extern "C" fn cg_display_mode_retain(mode: *mut c_void) -> *mut c_void {
    let _ = retain_cg_display_mode_if_valid(mode);
    mode
}

pub extern "C" fn cg_display_mode_release(mode: *mut c_void) {
    let _ = release_cg_display_mode_if_valid(mode);
}

pub extern "C" fn cg_display_reconfig_noop() -> c_int {
    0
}

pub extern "C" fn cg_display_mirrors_display(_display: u32) -> u32 {
    0 // kCGNullDirectDisplay (not mirroring)
}

pub extern "C" fn cg_display_is_main(display: u32) -> u32 {
    if display == MAIN_DISPLAY_ID { 1 } else { 0 }
}

pub extern "C" fn cg_display_is_online(_display: u32) -> u32 {
    1
}

pub extern "C" fn cg_display_is_asleep(_display: u32) -> u32 {
    0
}

pub extern "C" fn cg_display_id_to_opengl_mask(_display: u32) -> u32 {
    1
}

pub extern "C" fn cg_return_null() -> *mut c_void {
    core::ptr::null_mut()
}
