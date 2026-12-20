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
    pub(super) nv12_backing: bool,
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

static CV_PIXEL_VEC_POOL: std::sync::LazyLock<Mutex<Vec<Vec<u8>>>> =
    std::sync::LazyLock::new(|| Mutex::new(Vec::new()));

const CV_PIXEL_VEC_POOL_MIN_BYTES: usize = 64 * 1024;
const CV_PIXEL_VEC_POOL_MAX_ITEMS: usize = 12;

pub(crate) fn try_pop_pooled_pixel_vec(len: usize) -> Option<Vec<u8>> {
    if len < CV_PIXEL_VEC_POOL_MIN_BYTES {
        return None;
    }
    let mut pool = CV_PIXEL_VEC_POOL.lock().unwrap();
    let pos = pool.iter().position(|v| v.len() == len)?;
    Some(pool.remove(pos))
}

pub(crate) fn take_pooled_pixel_vec(len: usize, zero_fill: bool) -> Vec<u8> {
    if let Some(mut v) = try_pop_pooled_pixel_vec(len) {
        if zero_fill {
            v.fill(0);
        }
        return v;
    }
    vec![0u8; len]
}

pub(crate) fn recycle_pixel_vec(buf: Vec<u8>) {
    if buf.len() < CV_PIXEL_VEC_POOL_MIN_BYTES {
        return;
    }
    let mut pool = CV_PIXEL_VEC_POOL.lock().unwrap();
    if pool.len() >= CV_PIXEL_VEC_POOL_MAX_ITEMS {
        pool.remove(0);
    }
    pool.push(buf);
}

pub(crate) fn cv_pixel_buffer_create_from_vec(
    width: usize,
    height: usize,
    pixel_format: u32,
    pixels: Vec<u8>,
) -> *mut c_void {
    if width == 0 || height == 0 || pixels.len() < width * height * 4 {
        return core::ptr::null_mut();
    }
    Box::into_raw(Box::new(CvPixelBufferObj {
        magic: K_CV_PIXEL_BUFFER_MAGIC,
        refcount: AtomicUsize::new(1),
        width,
        height,
        pixel_format,
        bytes_per_row: width * 4,
        pixels,
        nv12_backing: false,
        ext_base_addr: core::ptr::null_mut(),
        io_surface: core::ptr::null_mut(),
        planes: Vec::new(),
        attachments: Mutex::new(HashMap::new()),
    })) as *mut c_void
}

pub(crate) fn cv_pixel_buffer_create_from_nv12_vec(
    width: usize,
    height: usize,
    nv12: Vec<u8>,
) -> *mut c_void {
    if width < 2
        || height < 2
        || width % 2 != 0
        || height % 2 != 0
        || nv12.len() < width * height * 3 / 2
    {
        return core::ptr::null_mut();
    }
    Box::into_raw(Box::new(CvPixelBufferObj {
        magic: K_CV_PIXEL_BUFFER_MAGIC,
        refcount: AtomicUsize::new(1),
        width,
        height,
        pixel_format: u32::from_be_bytes(*b"BGRA"),
        bytes_per_row: width * 4,
        pixels: nv12,
        nv12_backing: true,
        ext_base_addr: core::ptr::null_mut(),
        io_surface: core::ptr::null_mut(),
        planes: Vec::new(),
        attachments: Mutex::new(HashMap::new()),
    })) as *mut c_void
}

/// BT.709 video-range NV12 -> packed BGRA fallback for CPU pixel reads or non-GL3.3 contexts.
fn nv12_to_bgra(nv12: &[u8], width: usize, height: usize) -> Vec<u8> {
    let y_size = width * height;
    let mut out = take_pooled_pixel_vec(y_size * 4, false);
    let y_plane = &nv12[..y_size];
    let uv_plane = &nv12[y_size..y_size + width * (height / 2)];
    for row in 0..height {
        let y_row = &y_plane[row * width..(row + 1) * width];
        let uv_row = &uv_plane[(row / 2) * width..((row / 2) + 1) * width];
        let dst_row = &mut out[row * width * 4..(row + 1) * width * 4];
        for col in 0..width {
            let c = (y_row[col] as i32 - 16).max(0);
            let uv_idx = (col / 2) * 2;
            let d = uv_row[uv_idx] as i32 - 128;
            let e = uv_row[uv_idx + 1] as i32 - 128;
            let r = ((298 * c + 459 * e + 128) >> 8).clamp(0, 255) as u8;
            let g = ((298 * c - 55 * d - 136 * e + 128) >> 8).clamp(0, 255) as u8;
            let b = ((298 * c + 541 * d + 128) >> 8).clamp(0, 255) as u8;
            let off = col * 4;
            dst_row[off] = b;
            dst_row[off + 1] = g;
            dst_row[off + 2] = r;
            dst_row[off + 3] = 255;
        }
    }
    out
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
        pixels: take_pooled_pixel_vec(total_bytes.max(4), true),
        nv12_backing: false,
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
        nv12_backing: false,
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
        nv12_backing: false,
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
        if p.nv12_backing && p.width >= 2 && p.height >= 2 {
            let bgra = nv12_to_bgra(&p.pixels, p.width, p.height);
            let old = core::mem::replace(&mut p.pixels, bgra);
            recycle_pixel_vec(old);
            p.nv12_backing = false;
        }
        p.pixels.as_mut_ptr() as *mut c_void
    }
}

pub extern "C" fn cv_pixel_buffer_get_data_size(pb: *const c_void) -> usize {
    let Some(p) = (unsafe { as_pixel_buf(pb) }) else {
        return 0;
    };
    if !p.nv12_backing && !p.pixels.is_empty() {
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
            ("kCVPixelBufferWidthKey", &raw mut w),
            ("Height", &raw mut h),
            ("kCVPixelBufferHeightKey", &raw mut h),
            ("PixelFormatType", core::ptr::null_mut()),
            ("kCVPixelBufferPixelFormatTypeKey", core::ptr::null_mut()),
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

// ============================================================================
// CVOpenGLTextureCache & CVOpenGLTexture
// ============================================================================

const GL_TEXTURE_2D: u32 = 0x0DE1;
const GL_TEXTURE_MIN_FILTER: u32 = 0x2801;
const GL_TEXTURE_MAG_FILTER: u32 = 0x2800;
const GL_LINEAR: i32 = 0x2601;
const GL_TEXTURE_WRAP_S: u32 = 0x2802;
const GL_TEXTURE_WRAP_T: u32 = 0x2803;
const GL_CLAMP_TO_EDGE: i32 = 0x812F;
const GL_UNPACK_ROW_LENGTH: u32 = 0x0CF2;
const GL_UNPACK_ALIGNMENT: u32 = 0x0CF5;
const GL_TEXTURE_BINDING_2D: u32 = 0x8069;
const GL_RGBA: u32 = 0x1908;
const GL_RGBA8: i32 = 0x8058;
const GL_BGRA: u32 = 0x80E1;
const GL_RED: u32 = 0x1903;
const GL_R8: i32 = 0x8229;
const GL_RG: u32 = 0x8227;
const GL_RG8: i32 = 0x822B;
const GL_UNSIGNED_BYTE: u32 = 0x1401;

static NEXT_SYNTHETIC_GL_TEX: AtomicUsize = AtomicUsize::new(10_000);

const GL_PIXEL_UNPACK_BUFFER: u32 = 0x88EC;
const GL_PIXEL_UNPACK_BUFFER_BINDING: u32 = 0x88EF;
const GL_STREAM_DRAW: u32 = 0x88E0;
const GL_MAP_WRITE_BIT: u32 = 0x0002;
const GL_MAP_UNSYNCHRONIZED_BIT: u32 = 0x0020;
const GL_MAP_PERSISTENT_BIT: u32 = 0x0040;
const GL_MAP_COHERENT_BIT: u32 = 0x0080;
const GL_CLIENT_STORAGE_BIT: u32 = 0x0200;
const PBO_MIN_UPLOAD_BYTES: usize = 256 * 1024;
pub(super) const PBO_RING_LEN: usize = 8;
pub(super) const NV12_PLANE_CACHE_MAX: usize = 16;

const GL_TEXTURE0: u32 = 0x84C0;
const GL_TEXTURE1: u32 = 0x84C1;
const GL_ACTIVE_TEXTURE: u32 = 0x84E0;
const GL_VERTEX_ARRAY_BINDING: u32 = 0x85B5;
const GL_CURRENT_PROGRAM: u32 = 0x8B8D;
const GL_DRAW_FRAMEBUFFER: u32 = 0x8CA9;
const GL_DRAW_FRAMEBUFFER_BINDING: u32 = 0x8CA6;
const GL_COLOR_ATTACHMENT0: u32 = 0x8CE0;
const GL_VIEWPORT: u32 = 0x0BA2;
const GL_SCISSOR_TEST: u32 = 0x0C11;
const GL_BLEND: u32 = 0x0BE2;
const GL_DEPTH_TEST: u32 = 0x0B71;
const GL_CULL_FACE: u32 = 0x0B44;
const GL_FRAMEBUFFER_SRGB: u32 = 0x8DB9;
const GL_COLOR_WRITEMASK: u32 = 0x0C23;
const GL_TRIANGLES: u32 = 0x0004;
const GL_VERTEX_SHADER: u32 = 0x8B31;
const GL_FRAGMENT_SHADER: u32 = 0x8B30;
const GL_COMPILE_STATUS: u32 = 0x8B81;
const GL_LINK_STATUS: u32 = 0x8B82;

#[derive(Default)]
pub(super) struct PboUploadState {
    pub(super) pbos: [u32; PBO_RING_LEN],
    pub(super) sizes: [usize; PBO_RING_LEN],
    pub(super) mapped_addr: [usize; PBO_RING_LEN],
    pub(super) persistent: [bool; PBO_RING_LEN],
    pub(super) next_idx: usize,
}

#[derive(Default)]
pub(super) struct Nv12GpuState {
    pub(super) program: u32,
    pub(super) vao: u32,
    pub(super) fbo: u32,
    pub(super) plane_cache: Vec<((usize, usize), u32, u32)>,
    pub(super) init_failed: bool,
}

impl Nv12GpuState {
    /// Look up `(w, h)` in the LRU plane cache, promoting hits to the back (MRU).
    pub(super) fn lookup_plane_pair(&mut self, w: usize, h: usize) -> Option<(u32, u32)> {
        let pos = self.plane_cache.iter().position(|&((cw, ch), _, _)| cw == w && ch == h)?;
        let entry = self.plane_cache.remove(pos);
        self.plane_cache.push(entry);
        Some((entry.1, entry.2))
    }

    /// Insert a new `(y_tex, uv_tex)` pair for `(w, h)` and return any evicted LRU pair
    /// (or the newly passed pair if `(w, h)` was concurrently inserted).
    pub(super) fn insert_plane_pair(
        &mut self,
        w: usize,
        h: usize,
        y_tex: u32,
        uv_tex: u32,
    ) -> ((u32, u32), bool, Option<(u32, u32)>) {
        if let Some(existing) = self.lookup_plane_pair(w, h) {
            return (existing, false, Some((y_tex, uv_tex)));
        }
        let evicted = if self.plane_cache.len() >= NV12_PLANE_CACHE_MAX {
            let old = self.plane_cache.remove(0);
            Some((old.1, old.2))
        } else {
            None
        };
        self.plane_cache.push(((w, h), y_tex, uv_tex));
        ((y_tex, uv_tex), true, evicted)
    }
}

pub(super) fn trace_cv_upload_enabled() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var("MACRUN_TRACE_CV_UPLOAD").ok().as_deref() == Some("1"))
}

struct GlUploadProcs {
    gen_textures: extern "C" fn(i32, *mut u32),
    bind_texture: extern "C" fn(u32, u32),
    tex_parameteri: extern "C" fn(u32, u32, i32),
    tex_image_2d: extern "C" fn(u32, i32, i32, i32, i32, i32, u32, u32, *const c_void),
    tex_sub_image_2d: Option<extern "C" fn(u32, i32, i32, i32, i32, i32, u32, u32, *const c_void)>,
    pixel_storei: extern "C" fn(u32, i32),
    get_integerv: extern "C" fn(u32, *mut i32),
    delete_textures: Option<extern "C" fn(i32, *const u32)>,
    gen_buffers: Option<extern "C" fn(i32, *mut u32)>,
    bind_buffer: Option<extern "C" fn(u32, u32)>,
    buffer_data: Option<extern "C" fn(u32, isize, *const c_void, u32)>,
    buffer_storage: Option<extern "C" fn(u32, isize, *const c_void, u32)>,
    map_buffer_range: Option<extern "C" fn(u32, isize, isize, u32) -> *mut c_void>,
    unmap_buffer: Option<extern "C" fn(u32) -> u8>,
    delete_buffers: Option<extern "C" fn(i32, *const u32)>,
}

struct GlNv12Procs {
    create_shader: extern "C" fn(u32) -> u32,
    shader_source: extern "C" fn(u32, i32, *const *const c_char, *const i32),
    compile_shader: extern "C" fn(u32),
    get_shaderiv: extern "C" fn(u32, u32, *mut i32),
    delete_shader: extern "C" fn(u32),
    create_program: extern "C" fn() -> u32,
    attach_shader: extern "C" fn(u32, u32),
    link_program: extern "C" fn(u32),
    get_programiv: extern "C" fn(u32, u32, *mut i32),
    delete_program: extern "C" fn(u32),
    use_program: extern "C" fn(u32),
    get_uniform_location: extern "C" fn(u32, *const c_char) -> i32,
    uniform1i: extern "C" fn(i32, i32),
    gen_vertex_arrays: extern "C" fn(i32, *mut u32),
    bind_vertex_array: extern "C" fn(u32),
    delete_vertex_arrays: extern "C" fn(i32, *const u32),
    gen_framebuffers: extern "C" fn(i32, *mut u32),
    bind_framebuffer: extern "C" fn(u32, u32),
    framebuffer_texture_2d: extern "C" fn(u32, u32, u32, u32, i32),
    delete_framebuffers: extern "C" fn(i32, *const u32),
    active_texture: extern "C" fn(u32),
    viewport: extern "C" fn(i32, i32, i32, i32),
    is_enabled: extern "C" fn(u32) -> u8,
    enable: extern "C" fn(u32),
    disable: extern "C" fn(u32),
    color_mask: extern "C" fn(u8, u8, u8, u8),
    draw_arrays: extern "C" fn(u32, i32, i32),
}

fn gl_upload_procs() -> Option<&'static GlUploadProcs> {
    static PROCS: std::sync::OnceLock<Option<GlUploadProcs>> = std::sync::OnceLock::new();
    PROCS
        .get_or_init(|| {
            let gen_addr = darwin_gui::opengl::resolve_gl_proc("glGenTextures")?;
            let bind_addr = darwin_gui::opengl::resolve_gl_proc("glBindTexture")?;
            let param_addr = darwin_gui::opengl::resolve_gl_proc("glTexParameteri")?;
            let tex_img_addr = darwin_gui::opengl::resolve_gl_proc("glTexImage2D")?;
            let store_addr = darwin_gui::opengl::resolve_gl_proc("glPixelStorei")?;
            let get_int_addr = darwin_gui::opengl::resolve_gl_proc("glGetIntegerv")?;
            unsafe {
                Some(GlUploadProcs {
                    gen_textures: core::mem::transmute(gen_addr),
                    bind_texture: core::mem::transmute(bind_addr),
                    tex_parameteri: core::mem::transmute(param_addr),
                    tex_image_2d: core::mem::transmute(tex_img_addr),
                    tex_sub_image_2d: darwin_gui::opengl::resolve_gl_proc("glTexSubImage2D")
                        .map(|a| core::mem::transmute(a)),
                    pixel_storei: core::mem::transmute(store_addr),
                    get_integerv: core::mem::transmute(get_int_addr),
                    delete_textures: darwin_gui::opengl::resolve_gl_proc("glDeleteTextures")
                        .map(|a| core::mem::transmute(a)),
                    gen_buffers: darwin_gui::opengl::resolve_gl_proc("glGenBuffers")
                        .map(|a| core::mem::transmute(a)),
                    bind_buffer: darwin_gui::opengl::resolve_gl_proc("glBindBuffer")
                        .map(|a| core::mem::transmute(a)),
                    buffer_data: darwin_gui::opengl::resolve_gl_proc("glBufferData")
                        .map(|a| core::mem::transmute(a)),
                    buffer_storage: darwin_gui::opengl::resolve_gl_proc("glBufferStorage")
                        .map(|a| core::mem::transmute(a)),
                    map_buffer_range: darwin_gui::opengl::resolve_gl_proc("glMapBufferRange")
                        .map(|a| core::mem::transmute(a)),
                    unmap_buffer: darwin_gui::opengl::resolve_gl_proc("glUnmapBuffer")
                        .map(|a| core::mem::transmute(a)),
                    delete_buffers: darwin_gui::opengl::resolve_gl_proc("glDeleteBuffers")
                        .map(|a| core::mem::transmute(a)),
                })
            }
        })
        .as_ref()
}

fn gl_nv12_procs() -> Option<&'static GlNv12Procs> {
    static PROCS: std::sync::OnceLock<Option<GlNv12Procs>> = std::sync::OnceLock::new();
    PROCS
        .get_or_init(|| unsafe {
            Some(GlNv12Procs {
                create_shader: core::mem::transmute(darwin_gui::opengl::resolve_gl_proc("glCreateShader")?),
                shader_source: core::mem::transmute(darwin_gui::opengl::resolve_gl_proc("glShaderSource")?),
                compile_shader: core::mem::transmute(darwin_gui::opengl::resolve_gl_proc("glCompileShader")?),
                get_shaderiv: core::mem::transmute(darwin_gui::opengl::resolve_gl_proc("glGetShaderiv")?),
                delete_shader: core::mem::transmute(darwin_gui::opengl::resolve_gl_proc("glDeleteShader")?),
                create_program: core::mem::transmute(darwin_gui::opengl::resolve_gl_proc("glCreateProgram")?),
                attach_shader: core::mem::transmute(darwin_gui::opengl::resolve_gl_proc("glAttachShader")?),
                link_program: core::mem::transmute(darwin_gui::opengl::resolve_gl_proc("glLinkProgram")?),
                get_programiv: core::mem::transmute(darwin_gui::opengl::resolve_gl_proc("glGetProgramiv")?),
                delete_program: core::mem::transmute(darwin_gui::opengl::resolve_gl_proc("glDeleteProgram")?),
                use_program: core::mem::transmute(darwin_gui::opengl::resolve_gl_proc("glUseProgram")?),
                get_uniform_location: core::mem::transmute(darwin_gui::opengl::resolve_gl_proc("glGetUniformLocation")?),
                uniform1i: core::mem::transmute(darwin_gui::opengl::resolve_gl_proc("glUniform1i")?),
                gen_vertex_arrays: core::mem::transmute(darwin_gui::opengl::resolve_gl_proc("glGenVertexArrays")?),
                bind_vertex_array: core::mem::transmute(darwin_gui::opengl::resolve_gl_proc("glBindVertexArray")?),
                delete_vertex_arrays: core::mem::transmute(darwin_gui::opengl::resolve_gl_proc("glDeleteVertexArrays")?),
                gen_framebuffers: core::mem::transmute(darwin_gui::opengl::resolve_gl_proc("glGenFramebuffers")?),
                bind_framebuffer: core::mem::transmute(darwin_gui::opengl::resolve_gl_proc("glBindFramebuffer")?),
                framebuffer_texture_2d: core::mem::transmute(darwin_gui::opengl::resolve_gl_proc("glFramebufferTexture2D")?),
                delete_framebuffers: core::mem::transmute(darwin_gui::opengl::resolve_gl_proc("glDeleteFramebuffers")?),
                active_texture: core::mem::transmute(darwin_gui::opengl::resolve_gl_proc("glActiveTexture")?),
                viewport: core::mem::transmute(darwin_gui::opengl::resolve_gl_proc("glViewport")?),
                is_enabled: core::mem::transmute(darwin_gui::opengl::resolve_gl_proc("glIsEnabled")?),
                enable: core::mem::transmute(darwin_gui::opengl::resolve_gl_proc("glEnable")?),
                disable: core::mem::transmute(darwin_gui::opengl::resolve_gl_proc("glDisable")?),
                color_mask: core::mem::transmute(darwin_gui::opengl::resolve_gl_proc("glColorMask")?),
                draw_arrays: core::mem::transmute(darwin_gui::opengl::resolve_gl_proc("glDrawArrays")?),
            })
        })
        .as_ref()
}

pub(super) fn destroy_nv12_gpu_if_current(st: &mut Nv12GpuState) {
    if darwin_gui::opengl::has_current_egl_context() {
        if let Some(np) = gl_nv12_procs() {
            if st.program != 0 {
                (np.delete_program)(st.program);
            }
            if st.vao != 0 {
                (np.delete_vertex_arrays)(1, &raw const st.vao);
            }
            if st.fbo != 0 {
                (np.delete_framebuffers)(1, &raw const st.fbo);
            }
        }
        let mut nz = Vec::with_capacity(st.plane_cache.len() * 2);
        for &(_, y_tex, uv_tex) in &st.plane_cache {
            if y_tex != 0 {
                nz.push(y_tex);
            }
            if uv_tex != 0 {
                nz.push(uv_tex);
            }
        }
        if !nz.is_empty() {
            if let Some(procs) = gl_upload_procs() {
                if let Some(del_tex) = procs.delete_textures {
                    del_tex(nz.len() as i32, nz.as_ptr());
                }
            }
        }
    }
    *st = Nv12GpuState::default();
}

pub(super) fn delete_gl_buffers_if_current(buffers: &[u32]) {
    let nonzero: Vec<u32> = buffers.iter().copied().filter(|&b| b != 0).collect();
    if nonzero.is_empty() || !darwin_gui::opengl::has_current_egl_context() {
        return;
    }
    if let Some(procs) = gl_upload_procs() {
        if let Some(del_bufs) = procs.delete_buffers {
            del_bufs(nonzero.len() as i32, nonzero.as_ptr());
        }
    }
}

#[repr(C)]
pub(super) struct CvOpenGLTextureCacheObj {
    pub(super) magic: u64,
    pub(super) refcount: AtomicUsize,
    pub(super) cgl_context: usize,
    pub(super) cgl_pixel_format: usize,
    pub(super) created_count: AtomicUsize,
    pub(super) recycled_textures: Mutex<Vec<(u32, usize, usize, i32)>>,
    pub(super) pbo_state: Mutex<PboUploadState>,
    pub(super) nv12_gpu: Mutex<Nv12GpuState>,
}

#[repr(C)]
pub(super) struct CvOpenGLTextureObj {
    pub(super) magic: u64,
    pub(super) refcount: AtomicUsize,
    pub(super) tex_name: u32,
    pub(super) target: u32,
    pub(super) width: usize,
    pub(super) height: usize,
    pub(super) is_flipped: bool,
    pub(super) gl_owned: bool,
    pub(super) internal_fmt: i32,
    pub(super) cache: *mut c_void,
    pub(super) source_image: *mut c_void,
}

unsafe fn as_gl_tex_cache<'a>(ptr: *const c_void) -> Option<&'a CvOpenGLTextureCacheObj> {
    if !is_valid_heap_ptr(ptr) {
        return None;
    }
    let obj = unsafe { &*(ptr as *const CvOpenGLTextureCacheObj) };
    if obj.magic == K_CV_GL_TEXTURE_CACHE_MAGIC {
        Some(obj)
    } else {
        None
    }
}

unsafe fn as_gl_tex<'a>(ptr: *const c_void) -> Option<&'a CvOpenGLTextureObj> {
    if !is_valid_heap_ptr(ptr) {
        return None;
    }
    let obj = unsafe { &*(ptr as *const CvOpenGLTextureObj) };
    if obj.magic == K_CV_GL_TEXTURE_MAGIC {
        Some(obj)
    } else {
        None
    }
}

static PENDING_GL_TEXTURE_DELETES: std::sync::LazyLock<Mutex<Vec<u32>>> =
    std::sync::LazyLock::new(|| Mutex::new(Vec::new()));

fn drain_pending_gl_texture_deletes() {
    if !darwin_gui::opengl::has_current_egl_context() {
        return;
    }
    let pending: Vec<u32> = {
        let mut q = PENDING_GL_TEXTURE_DELETES.lock().unwrap();
        if q.is_empty() {
            return;
        }
        core::mem::take(&mut *q)
    };
    if let Some(procs) = gl_upload_procs() {
        if let Some(gl_delete) = procs.delete_textures {
            gl_delete(pending.len() as i32, pending.as_ptr());
        }
    }
}

pub(super) fn delete_gl_texture_if_current(tex_name: u32) {
    if tex_name == 0 {
        return;
    }
    if !darwin_gui::opengl::has_current_egl_context() {
        PENDING_GL_TEXTURE_DELETES.lock().unwrap().push(tex_name);
        return;
    }
    if let Some(procs) = gl_upload_procs() {
        if let Some(gl_delete) = procs.delete_textures {
            gl_delete(1, &raw const tex_name);
        }
    }
    drain_pending_gl_texture_deletes();
}

pub(super) fn recycle_or_delete_gl_texture(
    cache_ptr: *mut c_void,
    tex_name: u32,
    width: usize,
    height: usize,
    internal_fmt: i32,
) {
    if tex_name == 0 {
        return;
    }
    if let Some(cache) = unsafe { as_gl_tex_cache(cache_ptr) } {
        let evicted = {
            let mut pool = cache.recycled_textures.lock().unwrap();
            let old = if pool.len() >= 32 {
                Some(pool.remove(0).0)
            } else {
                None
            };
            pool.push((tex_name, width, height, internal_fmt));
            old
        };
        if let Some(old_tex) = evicted {
            delete_gl_texture_if_current(old_tex);
        }
        return;
    }
    delete_gl_texture_if_current(tex_name);
}

/// Uploads `needed` bytes into the next rotating PBO (preferring persistent `GL_CLIENT_STORAGE_BIT`).
/// Returns `Some((pbo_id, prev_pbo_binding))` with `pbo_id` still bound to `GL_PIXEL_UNPACK_BUFFER`.
fn upload_bytes_into_next_pbo(
    cache: &CvOpenGLTextureCacheObj,
    procs: &GlUploadProcs,
    data_ptr: *const u8,
    needed: usize,
) -> Option<(u32, i32)> {
    let gen_buffers = procs.gen_buffers?;
    let bind_buffer = procs.bind_buffer?;
    let buffer_data = procs.buffer_data?;
    let map_buffer_range = procs.map_buffer_range?;
    let unmap_buffer = procs.unmap_buffer?;

    let mut prev_pbo: i32 = 0;
    (procs.get_integerv)(GL_PIXEL_UNPACK_BUFFER_BINDING, &raw mut prev_pbo);

    let (pbo, cur_size, is_persistent, mapped_addr, idx) = {
        let mut st = cache.pbo_state.lock().unwrap();
        if st.pbos[0] == 0 {
            gen_buffers(PBO_RING_LEN as i32, st.pbos.as_mut_ptr());
        }
        let i = st.next_idx;
        st.next_idx = (st.next_idx + 1) % PBO_RING_LEN;
        (st.pbos[i], st.sizes[i], st.persistent[i], st.mapped_addr[i], i)
    };
    if pbo == 0 {
        return None;
    }

    let mut active_pbo = pbo;
    let mut active_persistent = is_persistent;
    let mut active_mapped = mapped_addr;

    if cur_size < needed {
        if active_persistent && active_pbo != 0 {
            if let Some(del_bufs) = procs.delete_buffers {
                del_bufs(1, &raw const active_pbo);
            }
            active_pbo = 0;
            gen_buffers(1, &raw mut active_pbo);
            active_persistent = false;
            active_mapped = 0;
        }
        if active_pbo == 0 {
            return None;
        }
        bind_buffer(GL_PIXEL_UNPACK_BUFFER, active_pbo);
        if let Some(buffer_storage) = procs.buffer_storage {
            let storage_flags = GL_MAP_WRITE_BIT
                | GL_MAP_PERSISTENT_BIT
                | GL_MAP_COHERENT_BIT
                | GL_CLIENT_STORAGE_BIT;
            buffer_storage(
                GL_PIXEL_UNPACK_BUFFER,
                needed as isize,
                core::ptr::null(),
                storage_flags,
            );
            let mapped = map_buffer_range(
                GL_PIXEL_UNPACK_BUFFER,
                0,
                needed as isize,
                GL_MAP_WRITE_BIT | GL_MAP_PERSISTENT_BIT | GL_MAP_COHERENT_BIT,
            );
            if !mapped.is_null() {
                active_persistent = true;
                active_mapped = mapped as usize;
            } else {
                active_persistent = false;
                active_mapped = 0;
            }
        }
        if !active_persistent {
            buffer_data(
                GL_PIXEL_UNPACK_BUFFER,
                needed as isize,
                core::ptr::null(),
                GL_STREAM_DRAW,
            );
        }
        let mut st = cache.pbo_state.lock().unwrap();
        st.pbos[idx] = active_pbo;
        st.sizes[idx] = needed;
        st.persistent[idx] = active_persistent;
        st.mapped_addr[idx] = active_mapped;
    } else {
        bind_buffer(GL_PIXEL_UNPACK_BUFFER, active_pbo);
    }

    if active_persistent && active_mapped != 0 {
        unsafe {
            core::ptr::copy_nonoverlapping(data_ptr, active_mapped as *mut u8, needed);
        }
        Some((active_pbo, prev_pbo))
    } else {
        let mapped = map_buffer_range(
            GL_PIXEL_UNPACK_BUFFER,
            0,
            needed as isize,
            GL_MAP_WRITE_BIT | GL_MAP_UNSYNCHRONIZED_BIT,
        );
        if !mapped.is_null() {
            unsafe {
                core::ptr::copy_nonoverlapping(data_ptr, mapped as *mut u8, needed);
            }
            unmap_buffer(GL_PIXEL_UNPACK_BUFFER);
            Some((active_pbo, prev_pbo))
        } else {
            bind_buffer(GL_PIXEL_UNPACK_BUFFER, prev_pbo as u32);
            None
        }
    }
}

fn compile_nv12_program(np: &GlNv12Procs) -> u32 {
    const VERT_SRC: &str = "#version 330 core\n\
out vec2 vUv;\n\
void main() {\n\
    vec2 pos = vec2((gl_VertexID == 1) ? 3.0 : -1.0, (gl_VertexID == 2) ? 3.0 : -1.0);\n\
    vUv = pos * 0.5 + 0.5;\n\
    gl_Position = vec4(pos, 0.0, 1.0);\n\
}\n\0";
    const FRAG_SRC: &str = "#version 330 core\n\
in vec2 vUv;\n\
out vec4 fragColor;\n\
uniform sampler2D uY;\n\
uniform sampler2D uUV;\n\
void main() {\n\
    float y = (texture(uY, vUv).r - 0.0627451) * 1.16438356;\n\
    vec2 uv = texture(uUV, vUv).rg - vec2(0.5019608);\n\
    float r = y + 1.79274107 * uv.y;\n\
    float g = y - 0.21324861 * uv.x - 0.53290933 * uv.y;\n\
    float b = y + 2.11240179 * uv.x;\n\
    fragColor = vec4(clamp(vec3(r, g, b), 0.0, 1.0), 1.0);\n\
}\n\0";

    let compile_one = |kind: u32, src: &str| -> u32 {
        let sh = (np.create_shader)(kind);
        if sh == 0 {
            return 0;
        }
        let ptr = src.as_ptr() as *const c_char;
        (np.shader_source)(sh, 1, &raw const ptr, core::ptr::null());
        (np.compile_shader)(sh);
        let mut ok: i32 = 0;
        (np.get_shaderiv)(sh, GL_COMPILE_STATUS, &raw mut ok);
        if ok == 0 {
            (np.delete_shader)(sh);
            return 0;
        }
        sh
    };

    let vs = compile_one(GL_VERTEX_SHADER, VERT_SRC);
    if vs == 0 {
        return 0;
    }
    let fs = compile_one(GL_FRAGMENT_SHADER, FRAG_SRC);
    if fs == 0 {
        (np.delete_shader)(vs);
        return 0;
    }
    let prog = (np.create_program)();
    if prog == 0 {
        (np.delete_shader)(vs);
        (np.delete_shader)(fs);
        return 0;
    }
    (np.attach_shader)(prog, vs);
    (np.attach_shader)(prog, fs);
    (np.link_program)(prog);
    (np.delete_shader)(vs);
    (np.delete_shader)(fs);
    let mut ok: i32 = 0;
    (np.get_programiv)(prog, GL_LINK_STATUS, &raw mut ok);
    if ok == 0 {
        (np.delete_program)(prog);
        return 0;
    }
    prog
}

fn try_upload_nv12_to_rgba_texture(
    pb: &CvPixelBufferObj,
    cache: &CvOpenGLTextureCacheObj,
    procs: &GlUploadProcs,
    tex_name: u32,
    reused: bool,
) -> Option<bool> {
    let sub_fn = procs.tex_sub_image_2d?;
    let np = gl_nv12_procs()?;
    let w = pb.width;
    let h = pb.height;
    let y_size = w.checked_mul(h)?;
    let uv_size = w.checked_mul(h / 2)?;
    let total_nv12 = y_size.checked_add(uv_size)?;
    if w < 2 || h < 2 || w % 2 != 0 || h % 2 != 0 || pb.pixels.len() < total_nv12 {
        return None;
    }

    let (program, vao, fbo, hit_pair) = {
        let mut st = cache.nv12_gpu.lock().unwrap();
        if st.init_failed {
            return None;
        }
        if st.program == 0 {
            let mut prev_prog: i32 = 0;
            (procs.get_integerv)(GL_CURRENT_PROGRAM, &raw mut prev_prog);
            let prog = compile_nv12_program(np);
            if prog == 0 {
                st.init_failed = true;
                return None;
            }
            (np.use_program)(prog);
            let loc_y = (np.get_uniform_location)(prog, c"uY".as_ptr());
            let loc_uv = (np.get_uniform_location)(prog, c"uUV".as_ptr());
            if loc_y >= 0 {
                (np.uniform1i)(loc_y, 0);
            }
            if loc_uv >= 0 {
                (np.uniform1i)(loc_uv, 1);
            }
            (np.use_program)(prev_prog as u32);
            let mut vao = 0u32;
            (np.gen_vertex_arrays)(1, &raw mut vao);
            let mut fbo = 0u32;
            (np.gen_framebuffers)(1, &raw mut fbo);
            st.program = prog;
            st.vao = vao;
            st.fbo = fbo;
        }
        let hit = st.lookup_plane_pair(w, h);
        (st.program, st.vao, st.fbo, hit)
    };

    let (y_tex, uv_tex, need_alloc) = if let Some((yt, uvt)) = hit_pair {
        (yt, uvt, false)
    } else {
        let mut texs = [0u32; 2];
        (procs.gen_textures)(2, texs.as_mut_ptr());
        let ((yt, uvt), allocated, evicted) = {
            let mut st = cache.nv12_gpu.lock().unwrap();
            st.insert_plane_pair(w, h, texs[0], texs[1])
        };
        if let Some((old_y, old_uv)) = evicted {
            if let Some(del_tex) = procs.delete_textures {
                let pair = [old_y, old_uv];
                del_tex(2, pair.as_ptr());
            }
        }
        (yt, uvt, allocated)
    };

    if !reused {
        (procs.tex_image_2d)(
            GL_TEXTURE_2D,
            0,
            GL_RGBA8,
            w as i32,
            h as i32,
            0,
            GL_RGBA,
            GL_UNSIGNED_BYTE,
            core::ptr::null(),
        );
    }

    // Save all GL state touched by the NV12 upload + fullscreen conversion pass.
    let mut prev_fbo: i32 = 0;
    let mut prev_prog: i32 = 0;
    let mut prev_vao: i32 = 0;
    let mut prev_viewport = [0i32; 4];
    let mut prev_active: i32 = 0;
    let mut prev_row_len: i32 = 0;
    let mut prev_align: i32 = 0;
    let mut prev_cmask = [1i32; 4];
    (procs.get_integerv)(GL_DRAW_FRAMEBUFFER_BINDING, &raw mut prev_fbo);
    (procs.get_integerv)(GL_CURRENT_PROGRAM, &raw mut prev_prog);
    (procs.get_integerv)(GL_VERTEX_ARRAY_BINDING, &raw mut prev_vao);
    (procs.get_integerv)(GL_VIEWPORT, prev_viewport.as_mut_ptr());
    (procs.get_integerv)(GL_ACTIVE_TEXTURE, &raw mut prev_active);
    (procs.get_integerv)(GL_UNPACK_ROW_LENGTH, &raw mut prev_row_len);
    (procs.get_integerv)(GL_UNPACK_ALIGNMENT, &raw mut prev_align);
    (procs.get_integerv)(GL_COLOR_WRITEMASK, prev_cmask.as_mut_ptr());
    let prev_scissor = (np.is_enabled)(GL_SCISSOR_TEST) != 0;
    let prev_blend = (np.is_enabled)(GL_BLEND) != 0;
    let prev_depth = (np.is_enabled)(GL_DEPTH_TEST) != 0;
    let prev_cull = (np.is_enabled)(GL_CULL_FACE) != 0;
    let prev_srgb = (np.is_enabled)(GL_FRAMEBUFFER_SRGB) != 0;

    let mut prev_tex0: i32 = 0;
    let mut prev_tex1: i32 = 0;
    (np.active_texture)(GL_TEXTURE0);
    (procs.get_integerv)(GL_TEXTURE_BINDING_2D, &raw mut prev_tex0);
    (np.active_texture)(GL_TEXTURE1);
    (procs.get_integerv)(GL_TEXTURE_BINDING_2D, &raw mut prev_tex1);

    if prev_row_len != 0 {
        (procs.pixel_storei)(GL_UNPACK_ROW_LENGTH, 0);
    }
    if prev_align != 1 {
        (procs.pixel_storei)(GL_UNPACK_ALIGNMENT, 1);
    }

    (np.active_texture)(GL_TEXTURE0);
    (procs.bind_texture)(GL_TEXTURE_2D, y_tex);
    if need_alloc {
        (procs.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR);
        (procs.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR);
        (procs.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
        (procs.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
        (procs.tex_image_2d)(
            GL_TEXTURE_2D,
            0,
            GL_R8,
            w as i32,
            h as i32,
            0,
            GL_RED,
            GL_UNSIGNED_BYTE,
            core::ptr::null(),
        );
    }
    (np.active_texture)(GL_TEXTURE1);
    (procs.bind_texture)(GL_TEXTURE_2D, uv_tex);
    if need_alloc {
        (procs.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR);
        (procs.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR);
        (procs.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
        (procs.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
        (procs.tex_image_2d)(
            GL_TEXTURE_2D,
            0,
            GL_RG8,
            (w / 2) as i32,
            (h / 2) as i32,
            0,
            GL_RG,
            GL_UNSIGNED_BYTE,
            core::ptr::null(),
        );
    }

    let pbo_info = if total_nv12 >= PBO_MIN_UPLOAD_BYTES {
        upload_bytes_into_next_pbo(cache, procs, pb.pixels.as_ptr(), total_nv12)
    } else {
        None
    };
    let via_pbo = pbo_info.is_some();
    let (y_ptr, uv_ptr) = if via_pbo {
        (core::ptr::null(), y_size as *const c_void)
    } else {
        (
            pb.pixels.as_ptr() as *const c_void,
            unsafe { pb.pixels.as_ptr().add(y_size) } as *const c_void,
        )
    };

    (np.active_texture)(GL_TEXTURE0);
    sub_fn(
        GL_TEXTURE_2D,
        0,
        0,
        0,
        w as i32,
        h as i32,
        GL_RED,
        GL_UNSIGNED_BYTE,
        y_ptr,
    );
    (np.active_texture)(GL_TEXTURE1);
    sub_fn(
        GL_TEXTURE_2D,
        0,
        0,
        0,
        (w / 2) as i32,
        (h / 2) as i32,
        GL_RG,
        GL_UNSIGNED_BYTE,
        uv_ptr,
    );

    if let Some((_, prev_pbo)) = pbo_info {
        if let Some(bind_buffer) = procs.bind_buffer {
            bind_buffer(GL_PIXEL_UNPACK_BUFFER, prev_pbo as u32);
        }
    }

    // Run fullscreen NV12 -> RGBA pass into `tex_name`.
    (np.bind_framebuffer)(GL_DRAW_FRAMEBUFFER, fbo);
    (np.framebuffer_texture_2d)(
        GL_DRAW_FRAMEBUFFER,
        GL_COLOR_ATTACHMENT0,
        GL_TEXTURE_2D,
        tex_name,
        0,
    );
    (np.viewport)(0, 0, w as i32, h as i32);
    if prev_scissor {
        (np.disable)(GL_SCISSOR_TEST);
    }
    if prev_blend {
        (np.disable)(GL_BLEND);
    }
    if prev_depth {
        (np.disable)(GL_DEPTH_TEST);
    }
    if prev_cull {
        (np.disable)(GL_CULL_FACE);
    }
    if prev_srgb {
        (np.disable)(GL_FRAMEBUFFER_SRGB);
    }
    (np.color_mask)(1, 1, 1, 1);
    (np.use_program)(program);
    (np.bind_vertex_array)(vao);
    (np.draw_arrays)(GL_TRIANGLES, 0, 3);
    (np.framebuffer_texture_2d)(GL_DRAW_FRAMEBUFFER, GL_COLOR_ATTACHMENT0, GL_TEXTURE_2D, 0, 0);

    // Restore all saved GL state.
    (np.bind_framebuffer)(GL_DRAW_FRAMEBUFFER, prev_fbo as u32);
    (np.use_program)(prev_prog as u32);
    (np.bind_vertex_array)(prev_vao as u32);
    (np.viewport)(
        prev_viewport[0],
        prev_viewport[1],
        prev_viewport[2],
        prev_viewport[3],
    );
    (np.color_mask)(
        u8::from(prev_cmask[0] != 0),
        u8::from(prev_cmask[1] != 0),
        u8::from(prev_cmask[2] != 0),
        u8::from(prev_cmask[3] != 0),
    );
    if prev_scissor {
        (np.enable)(GL_SCISSOR_TEST);
    }
    if prev_blend {
        (np.enable)(GL_BLEND);
    }
    if prev_depth {
        (np.enable)(GL_DEPTH_TEST);
    }
    if prev_cull {
        (np.enable)(GL_CULL_FACE);
    }
    if prev_srgb {
        (np.enable)(GL_FRAMEBUFFER_SRGB);
    }
    if prev_row_len != 0 {
        (procs.pixel_storei)(GL_UNPACK_ROW_LENGTH, prev_row_len);
    }
    if prev_align != 1 {
        (procs.pixel_storei)(GL_UNPACK_ALIGNMENT, prev_align);
    }
    (np.active_texture)(GL_TEXTURE1);
    (procs.bind_texture)(GL_TEXTURE_2D, prev_tex1 as u32);
    (np.active_texture)(GL_TEXTURE0);
    (procs.bind_texture)(GL_TEXTURE_2D, prev_tex0 as u32);
    (np.active_texture)(prev_active as u32);

    Some(via_pbo)
}

fn upload_pixel_buffer_to_gl_texture(
    pb: &CvPixelBufferObj,
    cache_opt: Option<&CvOpenGLTextureCacheObj>,
) -> (u32, bool, i32) {
    let trace_t0 = trace_cv_upload_enabled().then(std::time::Instant::now);
    let (internal_fmt, fmt, bpp) = match pb.pixel_format {
        0x5247_4241 => (GL_RGBA8, GL_RGBA, 4usize), // 'RGBA'
        0x3432_3076 | 0x3432_3066 => (GL_R8, GL_RED, 1usize), // '420v' / '420f' luma plane
        _ => (GL_RGBA8, GL_BGRA, 4usize), // 'BGRA' and default 32-bit packed formats
    };
    if !darwin_gui::opengl::has_current_egl_context() {
        let syn = NEXT_SYNTHETIC_GL_TEX.fetch_add(1, Ordering::Relaxed) as u32;
        return (syn.max(1), false, internal_fmt);
    }
    drain_pending_gl_texture_deletes();
    let Some(procs) = gl_upload_procs() else {
        let syn = NEXT_SYNTHETIC_GL_TEX.fetch_add(1, Ordering::Relaxed) as u32;
        return (syn.max(1), false, internal_fmt);
    };

    let recycled_tex = if procs.tex_sub_image_2d.is_some() {
        cache_opt.and_then(|cache| {
            let mut pool = cache.recycled_textures.lock().unwrap();
            let pos = pool.iter().position(|&(_, w, h, f)| {
                w == pb.width && h == pb.height && f == internal_fmt
            })?;
            Some(pool.remove(pos).0)
        })
    } else {
        None
    };

    let (tex_name, reused) = if let Some(t) = recycled_tex {
        (t, true)
    } else {
        let mut t: u32 = 0;
        (procs.gen_textures)(1, &raw mut t);
        if t == 0 {
            let syn = NEXT_SYNTHETIC_GL_TEX.fetch_add(1, Ordering::Relaxed) as u32;
            return (syn.max(1), false, internal_fmt);
        }
        (t, false)
    };

    let mut prev_tex: i32 = 0;
    (procs.get_integerv)(GL_TEXTURE_BINDING_2D, &raw mut prev_tex);
    (procs.bind_texture)(GL_TEXTURE_2D, tex_name);
    if !reused {
        (procs.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR);
        (procs.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR);
        (procs.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
        (procs.tex_parameteri)(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
    }

    let mut uploaded_via_pbo = false;
    let mut handled_nv12_gpu = false;
    if pb.nv12_backing {
        if let Some(cache) = cache_opt {
            if let Some(via_pbo) = try_upload_nv12_to_rgba_texture(pb, cache, procs, tex_name, reused) {
                uploaded_via_pbo = via_pbo;
                handled_nv12_gpu = true;
            }
        }
    }

    let fallback_bgra: Option<Vec<u8>> = if pb.nv12_backing && !handled_nv12_gpu {
        Some(nv12_to_bgra(&pb.pixels, pb.width, pb.height))
    } else {
        None
    };

    if !handled_nv12_gpu {
        let (data_ptr, avail_bytes): (*const u8, usize) = if let Some(ref bgra) = fallback_bgra {
            (bgra.as_ptr(), bgra.len())
        } else if !pb.ext_base_addr.is_null() {
            (pb.ext_base_addr as *const u8, pb.bytes_per_row.saturating_mul(pb.height))
        } else if !pb.pixels.is_empty() {
            (pb.pixels.as_ptr(), pb.pixels.len())
        } else {
            (core::ptr::null(), 0)
        };
        let needed = pb.bytes_per_row.saturating_mul(pb.height);
        if !data_ptr.is_null() && pb.width > 0 && pb.height > 0 && pb.bytes_per_row >= pb.width * bpp && avail_bytes >= needed {
            let tight = pb.bytes_per_row == pb.width * bpp;
            let row_pixels = if !tight && pb.bytes_per_row % bpp == 0 {
                (pb.bytes_per_row / bpp) as i32
            } else {
                0
            };
            if !tight {
                (procs.pixel_storei)(GL_UNPACK_ALIGNMENT, 1);
                (procs.pixel_storei)(GL_UNPACK_ROW_LENGTH, row_pixels);
            }

            if needed >= PBO_MIN_UPLOAD_BYTES {
                if let Some(cache) = cache_opt {
                    if let Some((_, prev_pbo)) =
                        upload_bytes_into_next_pbo(cache, procs, data_ptr, needed)
                    {
                        if reused {
                            if let Some(sub_fn) = procs.tex_sub_image_2d {
                                sub_fn(
                                    GL_TEXTURE_2D,
                                    0,
                                    0,
                                    0,
                                    pb.width as i32,
                                    pb.height as i32,
                                    fmt,
                                    GL_UNSIGNED_BYTE,
                                    core::ptr::null(),
                                );
                            }
                        } else {
                            (procs.tex_image_2d)(
                                GL_TEXTURE_2D,
                                0,
                                internal_fmt,
                                pb.width as i32,
                                pb.height as i32,
                                0,
                                fmt,
                                GL_UNSIGNED_BYTE,
                                core::ptr::null(),
                            );
                        }
                        if let Some(bind_buffer) = procs.bind_buffer {
                            bind_buffer(GL_PIXEL_UNPACK_BUFFER, prev_pbo as u32);
                        }
                        uploaded_via_pbo = true;
                    }
                }
            }

            if !uploaded_via_pbo {
                if reused {
                    if let Some(sub_fn) = procs.tex_sub_image_2d {
                        sub_fn(
                            GL_TEXTURE_2D,
                            0,
                            0,
                            0,
                            pb.width as i32,
                            pb.height as i32,
                            fmt,
                            GL_UNSIGNED_BYTE,
                            data_ptr as *const c_void,
                        );
                    }
                } else {
                    (procs.tex_image_2d)(
                        GL_TEXTURE_2D,
                        0,
                        internal_fmt,
                        pb.width as i32,
                        pb.height as i32,
                        0,
                        fmt,
                        GL_UNSIGNED_BYTE,
                        data_ptr as *const c_void,
                    );
                }
            }
            if !tight {
                (procs.pixel_storei)(GL_UNPACK_ROW_LENGTH, 0);
                (procs.pixel_storei)(GL_UNPACK_ALIGNMENT, 4);
            }
        }
    }
    if let Some(bgra) = fallback_bgra {
        recycle_pixel_vec(bgra);
    }

    (procs.bind_texture)(GL_TEXTURE_2D, prev_tex as u32);
    if let Some(t0) = trace_t0 {
        struct UploadStats {
            calls: u64,
            reused: u64,
            pbo: u64,
            nv12_gpu: u64,
            sum_us: u64,
            max_us: u64,
            last_report: Option<std::time::Instant>,
        }
        static STATS: Mutex<UploadStats> = Mutex::new(UploadStats {
            calls: 0,
            reused: 0,
            pbo: 0,
            nv12_gpu: 0,
            sum_us: 0,
            max_us: 0,
            last_report: None,
        });
        let us = t0.elapsed().as_micros() as u64;
        if let Ok(mut st) = STATS.lock() {
            st.calls += 1;
            if reused {
                st.reused += 1;
            }
            if uploaded_via_pbo {
                st.pbo += 1;
            }
            if handled_nv12_gpu {
                st.nv12_gpu += 1;
            }
            st.sum_us += us;
            if us > st.max_us {
                st.max_us = us;
            }
            let now = std::time::Instant::now();
            let last = *st.last_report.get_or_insert(now);
            if now.duration_since(last) >= std::time::Duration::from_secs(2) {
                let avg_ms = (st.sum_us as f64) / (st.calls.max(1) as f64) / 1000.0;
                let max_ms = (st.max_us as f64) / 1000.0;
                eprintln!(
                    "[macrun-cv-upload] gl_tex_upload calls={} reused={} pbo={} nv12_gpu={} last_size={}x{} avg_ms={:.2} max_ms={:.2}",
                    st.calls, st.reused, st.pbo, st.nv12_gpu, pb.width, pb.height, avg_ms, max_ms
                );
                st.calls = 0;
                st.reused = 0;
                st.pbo = 0;
                st.nv12_gpu = 0;
                st.sum_us = 0;
                st.max_us = 0;
                st.last_report = Some(now);
            }
        }
    }
    (tex_name, true, internal_fmt)
}

pub extern "C" fn cv_opengl_texture_cache_create(
    _alloc: *const c_void,
    _cache_attrs: *const c_void,
    cgl_context: *mut c_void,
    cgl_pixel_format: *mut c_void,
    _tex_attrs: *const c_void,
    cache_out: *mut *mut c_void,
) -> c_int {
    if cache_out.is_null() {
        return -6661; // kCVReturnInvalidArgument
    }
    let ptr = Box::into_raw(Box::new(CvOpenGLTextureCacheObj {
        magic: K_CV_GL_TEXTURE_CACHE_MAGIC,
        refcount: AtomicUsize::new(1),
        cgl_context: cgl_context as usize,
        cgl_pixel_format: cgl_pixel_format as usize,
        created_count: AtomicUsize::new(0),
        recycled_textures: Mutex::new(Vec::new()),
        pbo_state: Mutex::new(PboUploadState::default()),
        nv12_gpu: Mutex::new(Nv12GpuState::default()),
    })) as *mut c_void;
    unsafe { *cache_out = ptr };
    0
}

pub extern "C" fn cv_opengl_texture_cache_create_texture_from_image(
    _alloc: *const c_void,
    texture_cache: *mut c_void,
    source_image: *mut c_void,
    _attributes: *const c_void,
    texture_out: *mut *mut c_void,
) -> c_int {
    if texture_out.is_null() || source_image.is_null() {
        return -6661;
    }
    let Some(pb) = (unsafe { as_pixel_buf(source_image) }) else {
        return -6661;
    };
    let cache_opt = unsafe { as_gl_tex_cache(texture_cache) };
    let (tex_name, gl_owned, internal_fmt) = upload_pixel_buffer_to_gl_texture(pb, cache_opt);
    let cache_ptr = if let Some(cache) = cache_opt {
        cache.created_count.fetch_add(1, Ordering::Relaxed);
        cf::cf_retain(texture_cache);
        texture_cache
    } else {
        core::ptr::null_mut()
    };
    cf::cf_retain(source_image);
    let ptr = Box::into_raw(Box::new(CvOpenGLTextureObj {
        magic: K_CV_GL_TEXTURE_MAGIC,
        refcount: AtomicUsize::new(1),
        tex_name,
        target: GL_TEXTURE_2D,
        width: pb.width,
        height: pb.height,
        is_flipped: true,
        gl_owned,
        internal_fmt,
        cache: cache_ptr,
        source_image,
    })) as *mut c_void;
    unsafe { *texture_out = ptr };
    0
}

pub extern "C" fn cv_opengl_texture_cache_flush(texture_cache: *mut c_void, _options: u64) {
    if let Some(cache) = unsafe { as_gl_tex_cache(texture_cache) } {
        cache.created_count.store(0, Ordering::Relaxed);
    }
    drain_pending_gl_texture_deletes();
}

pub extern "C" fn cv_opengl_texture_cache_release(texture_cache: *mut c_void) {
    cf::cf_release(texture_cache);
}

pub extern "C" fn cv_opengl_texture_get_name(image: *const c_void) -> u32 {
    unsafe { as_gl_tex(image) }.map(|t| t.tex_name).unwrap_or(0)
}

pub extern "C" fn cv_opengl_texture_get_target(image: *const c_void) -> u32 {
    unsafe { as_gl_tex(image) }
        .map(|t| t.target)
        .unwrap_or(GL_TEXTURE_2D)
}

pub extern "C" fn cv_opengl_texture_get_clean_tex_coords(
    image: *const c_void,
    lower_left: *mut f32,
    lower_right: *mut f32,
    upper_right: *mut f32,
    upper_left: *mut f32,
) {
    let flipped = unsafe { as_gl_tex(image) }
        .map(|t| t.is_flipped)
        .unwrap_or(true);
    let (v_bottom, v_top) = if flipped { (1.0f32, 0.0f32) } else { (0.0f32, 1.0f32) };
    unsafe {
        if !lower_left.is_null() {
            *lower_left.add(0) = 0.0;
            *lower_left.add(1) = v_bottom;
        }
        if !lower_right.is_null() {
            *lower_right.add(0) = 1.0;
            *lower_right.add(1) = v_bottom;
        }
        if !upper_right.is_null() {
            *upper_right.add(0) = 1.0;
            *upper_right.add(1) = v_top;
        }
        if !upper_left.is_null() {
            *upper_left.add(0) = 0.0;
            *upper_left.add(1) = v_top;
        }
    }
}

pub extern "C" fn cv_opengl_texture_is_flipped(image: *const c_void) -> u8 {
    unsafe { as_gl_tex(image) }
        .map(|t| u8::from(t.is_flipped))
        .unwrap_or(0)
}

pub extern "C" fn cv_opengl_texture_release(texture: *mut c_void) {
    cf::cf_release(texture);
}
