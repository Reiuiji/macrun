use super::*;

// ============================================================================
// CoreVideo (`CVDisplayLink`, `CVBuffer`, `CVPixelBuffer`, `CVPixelBufferPool`)
// ============================================================================

#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct CVTime {
    pub time_value: i64,
    pub time_scale: i32,
    pub flags: i32,
}

pub extern "C" fn cv_display_link_get_nominal_refresh_period(_dl: *const c_void) -> CVTime {
    CVTime {
        time_value: 1000,
        time_scale: 60000,
        flags: 0,
    }
}

pub extern "C" fn cv_display_link_retain(dl: *mut c_void) -> *mut c_void {
    dl
}

#[derive(Clone)]
pub(super) struct PlaneInfo {
    pub(super) width: usize,
    pub(super) height: usize,
    pub(super) bytes_per_row: usize,
    pub(super) offset: usize,
}

#[repr(C)]
pub(super) struct CvPixelBufferObj {
    pub(super) magic: u64,
    pub(super) refcount: AtomicUsize,
    pub(super) width: usize,
    pub(super) height: usize,
    pub(super) pixel_format: u32,
    pub(super) bytes_per_row: usize,
    pub(super) pixels: Vec<u8>,
    pub(super) ext_base_addr: *mut c_void,
    pub(super) io_surface: *mut c_void,
    pub(super) planes: Vec<PlaneInfo>,
    pub(super) attachments: Mutex<HashMap<usize, usize>>,
}

pub(super) unsafe fn as_pixel_buf<'a>(ptr: *const c_void) -> Option<&'a mut CvPixelBufferObj> {
    if !is_valid_heap_ptr(ptr) {
        return None;
    }
    let obj = unsafe { &mut *(ptr as *mut CvPixelBufferObj) };
    if obj.magic == K_CV_PIXEL_BUFFER_MAGIC {
        Some(obj)
    } else {
        None
    }
}

pub(super) fn default_planes_for_format(width: usize, height: usize, pixel_format: u32) -> (usize, Vec<PlaneInfo>, usize) {
    // '420v' (0x34323076) or '420f' (0x34323066): NV12 bi-planar
    if pixel_format == 0x3432_3076 || pixel_format == 0x3432_3066 {
        let y_bpr = (width + 63) & !63;
        let y_size = y_bpr * height;
        let uv_h = (height + 1) / 2;
        let uv_bpr = (width + 63) & !63;
        let uv_size = uv_bpr * uv_h;
        let planes = vec![
            PlaneInfo {
                width,
                height,
                bytes_per_row: y_bpr,
                offset: 0,
            },
            PlaneInfo {
                width: (width + 1) / 2,
                height: uv_h,
                bytes_per_row: uv_bpr,
                offset: y_size,
            },
        ];
        (y_bpr, planes, y_size + uv_size)
    } else {
        let bpr = (width * 4 + 63) & !63;
        (bpr, Vec::new(), bpr * height)
    }
}

pub extern "C" fn cv_pixel_buffer_get_type_id() -> u64 {
    CV_PIXEL_BUFFER_TYPE_ID
}

pub extern "C" fn cv_pixel_buffer_create(
    _alloc: *const c_void,
    width: usize,
    height: usize,
    pixel_format: u32,
    _attrs: *const c_void,
    pixel_buffer_out: *mut *mut c_void,
) -> c_int {
    if pixel_buffer_out.is_null() || width == 0 || height == 0 {
        return -6661; // kCVReturnInvalidArgument
    }
    let (bpr, planes, total_bytes) = default_planes_for_format(width, height, pixel_format);
    let ptr = Box::into_raw(Box::new(CvPixelBufferObj {
        magic: K_CV_PIXEL_BUFFER_MAGIC,
        refcount: AtomicUsize::new(1),
        width,
        height,
        pixel_format,
        bytes_per_row: bpr,
        pixels: vec![0u8; total_bytes.max(4)],
        ext_base_addr: core::ptr::null_mut(),
        io_surface: core::ptr::null_mut(),
        planes,
        attachments: Mutex::new(HashMap::new()),
    })) as *mut c_void;
    unsafe { *pixel_buffer_out = ptr };
    0
}

pub extern "C" fn cv_pixel_buffer_create_with_iosurface(
    _alloc: *const c_void,
    surface: *mut c_void,
    _attrs: *const c_void,
    pixel_buffer_out: *mut *mut c_void,
) -> c_int {
    if pixel_buffer_out.is_null() || surface.is_null() {
        return -6661;
    }
    let w = io_surface_get_width(surface).max(1);
    let h = io_surface_get_height(surface).max(1);
    let bpr = io_surface_get_bpr(surface).max(w * 4);
    let fmt = io_surface_get_pixel_format(surface);
    let base = io_surface_get_base_addr(surface);
    cf::cf_retain(surface);
    let ptr = Box::into_raw(Box::new(CvPixelBufferObj {
        magic: K_CV_PIXEL_BUFFER_MAGIC,
        refcount: AtomicUsize::new(1),
        width: w,
        height: h,
        pixel_format: fmt,
        bytes_per_row: bpr,
        pixels: Vec::new(),
        ext_base_addr: base,
        io_surface: surface,
        planes: Vec::new(),
        attachments: Mutex::new(HashMap::new()),
    })) as *mut c_void;
    unsafe { *pixel_buffer_out = ptr };
    0
}

pub extern "C" fn cv_pixel_buffer_create_with_planar_bytes(
    _alloc: *const c_void,
    width: usize,
    height: usize,
    pixel_format: u32,
    data_ptr: *mut c_void,
    data_size: usize,
    number_of_planes: usize,
    plane_base_address: *const *mut c_void,
    plane_width: *const usize,
    plane_height: *const usize,
    plane_bytes_per_row: *const usize,
    _release_cb: *const c_void,
    _release_refcon: *mut c_void,
    _attrs: *const c_void,
    pixel_buffer_out: *mut *mut c_void,
) -> c_int {
    if pixel_buffer_out.is_null() {
        return -6661;
    }
    let mut planes = Vec::new();
    let mut total = 0usize;
    if number_of_planes > 0
        && !plane_width.is_null()
        && !plane_height.is_null()
        && !plane_bytes_per_row.is_null()
    {
        for i in 0..number_of_planes {
            let pw = unsafe { *plane_width.add(i) };
            let ph = unsafe { *plane_height.add(i) };
            let pbpr = unsafe { *plane_bytes_per_row.add(i) };
            planes.push(PlaneInfo {
                width: pw,
                height: ph,
                bytes_per_row: pbpr,
                offset: total,
            });
            total += pbpr * ph;
        }
    }
    let mut buf = vec![0u8; total.max(data_size).max(4)];
    if !data_ptr.is_null() && data_size > 0 {
        let copy_len = data_size.min(buf.len());
        unsafe { core::ptr::copy_nonoverlapping(data_ptr as *const u8, buf.as_mut_ptr(), copy_len) };
    } else if number_of_planes > 0 && !plane_base_address.is_null() {
        for (i, pl) in planes.iter().enumerate() {
            let src = unsafe { *plane_base_address.add(i) };
            if !src.is_null() {
                let sz = pl.bytes_per_row * pl.height;
                if pl.offset + sz <= buf.len() {
                    unsafe {
                        core::ptr::copy_nonoverlapping(
                            src as *const u8,
                            buf.as_mut_ptr().add(pl.offset),
                            sz,
                        );
                    }
                }
            }
        }
    }
    let bpr = planes
        .first()
        .map(|p| p.bytes_per_row)
        .unwrap_or((width * 4 + 63) & !63);
    let ptr = Box::into_raw(Box::new(CvPixelBufferObj {
        magic: K_CV_PIXEL_BUFFER_MAGIC,
        refcount: AtomicUsize::new(1),
        width,
        height,
        pixel_format,
        bytes_per_row: bpr,
        pixels: buf,
        ext_base_addr: core::ptr::null_mut(),
        io_surface: core::ptr::null_mut(),
        planes,
        attachments: Mutex::new(HashMap::new()),
    })) as *mut c_void;
    unsafe { *pixel_buffer_out = ptr };
    0
}

pub extern "C" fn cv_pixel_buffer_get_width(pb: *const c_void) -> usize {
    unsafe { as_pixel_buf(pb) }.map(|p| p.width).unwrap_or(0)
}

pub extern "C" fn cv_pixel_buffer_get_height(pb: *const c_void) -> usize {
    unsafe { as_pixel_buf(pb) }.map(|p| p.height).unwrap_or(0)
}

pub extern "C" fn cv_pixel_buffer_get_pixel_format_type(pb: *const c_void) -> u32 {
    unsafe { as_pixel_buf(pb) }
        .map(|p| p.pixel_format)
        .unwrap_or(0)
}

pub extern "C" fn cv_pixel_buffer_get_bytes_per_row(pb: *const c_void) -> usize {
    unsafe { as_pixel_buf(pb) }
        .map(|p| p.bytes_per_row)
        .unwrap_or(0)
}

pub extern "C" fn cv_pixel_buffer_get_base_address(pb: *mut c_void) -> *mut c_void {
    let Some(p) = (unsafe { as_pixel_buf(pb) }) else {
        return core::ptr::null_mut();
    };
    if !p.ext_base_addr.is_null() {
        p.ext_base_addr
    } else {
        p.pixels.as_mut_ptr() as *mut c_void
    }
}

pub extern "C" fn cv_pixel_buffer_get_data_size(pb: *const c_void) -> usize {
    let Some(p) = (unsafe { as_pixel_buf(pb) }) else {
        return 0;
    };
    if !p.pixels.is_empty() {
        p.pixels.len()
    } else {
        p.bytes_per_row * p.height
    }
}

pub extern "C" fn cv_pixel_buffer_get_iosurface(pb: *const c_void) -> *mut c_void {
    unsafe { as_pixel_buf(pb) }
        .map(|p| p.io_surface)
        .unwrap_or(core::ptr::null_mut())
}

pub extern "C" fn cv_pixel_buffer_is_planar(pb: *const c_void) -> u8 {
    unsafe { as_pixel_buf(pb) }
        .map(|p| u8::from(!p.planes.is_empty()))
        .unwrap_or(0)
}

pub extern "C" fn cv_pixel_buffer_get_plane_count(pb: *const c_void) -> usize {
    unsafe { as_pixel_buf(pb) }
        .map(|p| p.planes.len())
        .unwrap_or(0)
}

pub extern "C" fn cv_pixel_buffer_get_width_of_plane(pb: *const c_void, idx: usize) -> usize {
    unsafe { as_pixel_buf(pb) }
        .and_then(|p| p.planes.get(idx).map(|pl| pl.width))
        .unwrap_or(0)
}

pub extern "C" fn cv_pixel_buffer_get_height_of_plane(pb: *const c_void, idx: usize) -> usize {
    unsafe { as_pixel_buf(pb) }
        .and_then(|p| p.planes.get(idx).map(|pl| pl.height))
        .unwrap_or(0)
}

pub extern "C" fn cv_pixel_buffer_get_bytes_per_row_of_plane(pb: *const c_void, idx: usize) -> usize {
    unsafe { as_pixel_buf(pb) }
        .and_then(|p| p.planes.get(idx).map(|pl| pl.bytes_per_row))
        .unwrap_or(0)
}

pub extern "C" fn cv_pixel_buffer_get_base_address_of_plane(
    pb: *mut c_void,
    idx: usize,
) -> *mut c_void {
    let Some(p) = (unsafe { as_pixel_buf(pb) }) else {
        return core::ptr::null_mut();
    };
    let Some(pl) = p.planes.get(idx) else {
        return core::ptr::null_mut();
    };
    if !p.ext_base_addr.is_null() {
        unsafe { (p.ext_base_addr as *mut u8).add(pl.offset) as *mut c_void }
    } else if pl.offset < p.pixels.len() {
        unsafe { p.pixels.as_mut_ptr().add(pl.offset) as *mut c_void }
    } else {
        core::ptr::null_mut()
    }
}

pub extern "C" fn cv_pixel_buffer_lock_base_address(_pb: *mut c_void, _flags: u64) -> c_int {
    0
}

pub extern "C" fn cv_pixel_buffer_unlock_base_address(_pb: *mut c_void, _flags: u64) -> c_int {
    0
}

pub extern "C" fn cv_pixel_buffer_retain(pb: *mut c_void) -> *mut c_void {
    cf::cf_retain(pb)
}

pub extern "C" fn cv_pixel_buffer_release(pb: *mut c_void) {
    cf::cf_release(pb)
}

pub extern "C" fn cv_image_buffer_get_encoded_size(pb: *const c_void) -> CGSize {
    CGSize {
        width: cv_pixel_buffer_get_width(pb) as f64,
        height: cv_pixel_buffer_get_height(pb) as f64,
    }
}

pub extern "C" fn cv_image_buffer_get_display_size(pb: *const c_void) -> CGSize {
    cv_image_buffer_get_encoded_size(pb)
}

pub extern "C" fn cv_image_buffer_get_clean_rect(pb: *const c_void) -> CGRect {
    CGRect {
        origin: CGPoint { x: 0.0, y: 0.0 },
        size: cv_image_buffer_get_encoded_size(pb),
    }
}

pub extern "C" fn cv_buffer_set_attachment(
    buf: *mut c_void,
    key: *const c_void,
    value: *const c_void,
    _mode: u32,
) {
    if let Some(p) = unsafe { as_pixel_buf(buf) } {
        p.attachments
            .lock()
            .unwrap()
            .insert(key as usize, value as usize);
    }
}

pub extern "C" fn cv_buffer_get_attachment(
    buf: *const c_void,
    key: *const c_void,
    attachment_mode: *mut u32,
) -> *const c_void {
    if !attachment_mode.is_null() {
        unsafe { *attachment_mode = 1 };
    }
    let Some(p) = (unsafe { as_pixel_buf(buf) }) else {
        return core::ptr::null();
    };
    p.attachments
        .lock()
        .unwrap()
        .get(&(key as usize))
        .copied()
        .unwrap_or(0) as *const c_void
}

// ============================================================================
// CVPixelBufferPool
// ============================================================================

#[repr(C)]
pub(super) struct CvPixelBufferPoolObj {
    pub(super) magic: u64,
    pub(super) refcount: AtomicUsize,
    pub(super) width: usize,
    pub(super) height: usize,
    pub(super) pixel_format: u32,
}

pub(super) unsafe fn as_pixel_pool<'a>(ptr: *const c_void) -> Option<&'a CvPixelBufferPoolObj> {
    if !is_valid_heap_ptr(ptr) {
        return None;
    }
    let obj = unsafe { &*(ptr as *const CvPixelBufferPoolObj) };
    if obj.magic == K_CV_PIXEL_POOL_MAGIC {
        Some(obj)
    } else {
        None
    }
}

pub(super) fn read_cf_dict_usize(dict: *const c_void, key_cell_sym: &str) -> Option<usize> {
    let _ = (dict, key_cell_sym);
    None
}

pub extern "C" fn cv_pixel_buffer_pool_create(
    _alloc: *const c_void,
    _pool_attrs: *const c_void,
    pixel_buffer_attrs: *const c_void,
    pool_out: *mut *mut c_void,
) -> c_int {
    if pool_out.is_null() {
        return -6661;
    }
    let mut w = 1280usize;
    let mut h = 720usize;
    let mut fmt = 0x4247_5241u32; // 'BGRA'
    if !pixel_buffer_attrs.is_null() {
        for (sym, target) in [
            ("Width", &raw mut w),
            ("Height", &raw mut h),
            ("PixelFormatType", core::ptr::null_mut()),
        ] {
            let key = cf::create_cf_string_from_str(sym);
            let val = cf::cf_dictionary_get_value(pixel_buffer_attrs, key);
            cf::cf_release(key);
            if !val.is_null() {
                let mut num: i64 = 0;
                if cf::cf_number_get_value(val, 4, (&raw mut num) as *mut c_void) != 0 && num > 0 {
                    if target.is_null() {
                        fmt = num as u32;
                    } else {
                        unsafe { *target = num as usize };
                    }
                }
            }
        }
    }
    let _ = read_cf_dict_usize(pixel_buffer_attrs, "");
    let ptr = Box::into_raw(Box::new(CvPixelBufferPoolObj {
        magic: K_CV_PIXEL_POOL_MAGIC,
        refcount: AtomicUsize::new(1),
        width: w,
        height: h,
        pixel_format: fmt,
    })) as *mut c_void;
    unsafe { *pool_out = ptr };
    0
}

pub extern "C" fn cv_pixel_buffer_pool_create_pixel_buffer(
    alloc: *const c_void,
    pool: *const c_void,
    pixel_buffer_out: *mut *mut c_void,
) -> c_int {
    let Some(p) = (unsafe { as_pixel_pool(pool) }) else {
        return -6661;
    };
    cv_pixel_buffer_create(
        alloc,
        p.width,
        p.height,
        p.pixel_format,
        core::ptr::null(),
        pixel_buffer_out,
    )
}

pub extern "C" fn cv_pixel_buffer_pool_create_pixel_buffer_with_aux(
    alloc: *const c_void,
    pool: *const c_void,
    _aux_attrs: *const c_void,
    pixel_buffer_out: *mut *mut c_void,
) -> c_int {
    cv_pixel_buffer_pool_create_pixel_buffer(alloc, pool, pixel_buffer_out)
}

pub extern "C" fn cv_pixel_buffer_pool_flush(_pool: *mut c_void, _options: u64) {}

pub extern "C" fn cv_pixel_buffer_pool_release(pool: *mut c_void) {
    cf::cf_release(pool);
}
