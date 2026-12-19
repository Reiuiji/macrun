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
const GL_UNSIGNED_BYTE: u32 = 0x1401;

static NEXT_SYNTHETIC_GL_TEX: AtomicUsize = AtomicUsize::new(10_000);

#[repr(C)]
pub(super) struct CvOpenGLTextureCacheObj {
    pub(super) magic: u64,
    pub(super) refcount: AtomicUsize,
    pub(super) cgl_context: usize,
    pub(super) cgl_pixel_format: usize,
    pub(super) created_count: AtomicUsize,
    pub(super) recycled_textures: Mutex<Vec<(u32, usize, usize, i32)>>,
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
    if let Some(addr) = darwin_gui::opengl::resolve_gl_proc("glDeleteTextures") {
        let gl_delete: extern "C" fn(i32, *const u32) = unsafe { core::mem::transmute(addr) };
        gl_delete(pending.len() as i32, pending.as_ptr());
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
    if let Some(addr) = darwin_gui::opengl::resolve_gl_proc("glDeleteTextures") {
        let gl_delete: extern "C" fn(i32, *const u32) = unsafe { core::mem::transmute(addr) };
        gl_delete(1, &raw const tex_name);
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
            let old = if pool.len() >= 4 {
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

fn upload_pixel_buffer_to_gl_texture(
    pb: &CvPixelBufferObj,
    cache_opt: Option<&CvOpenGLTextureCacheObj>,
) -> (u32, bool, i32) {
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
    let (
        Some(gen_addr),
        Some(bind_addr),
        Some(param_addr),
        Some(tex_img_addr),
        Some(store_addr),
        Some(get_int_addr),
    ) = (
        darwin_gui::opengl::resolve_gl_proc("glGenTextures"),
        darwin_gui::opengl::resolve_gl_proc("glBindTexture"),
        darwin_gui::opengl::resolve_gl_proc("glTexParameteri"),
        darwin_gui::opengl::resolve_gl_proc("glTexImage2D"),
        darwin_gui::opengl::resolve_gl_proc("glPixelStorei"),
        darwin_gui::opengl::resolve_gl_proc("glGetIntegerv"),
    )
    else {
        let syn = NEXT_SYNTHETIC_GL_TEX.fetch_add(1, Ordering::Relaxed) as u32;
        return (syn.max(1), false, internal_fmt);
    };
    let sub_img_addr = darwin_gui::opengl::resolve_gl_proc("glTexSubImage2D");

    let gl_gen_textures: extern "C" fn(i32, *mut u32) = unsafe { core::mem::transmute(gen_addr) };
    let gl_bind_texture: extern "C" fn(u32, u32) = unsafe { core::mem::transmute(bind_addr) };
    let gl_tex_parameteri: extern "C" fn(u32, u32, i32) =
        unsafe { core::mem::transmute(param_addr) };
    let gl_tex_image_2d: extern "C" fn(u32, i32, i32, i32, i32, i32, u32, u32, *const c_void) =
        unsafe { core::mem::transmute(tex_img_addr) };
    let gl_pixel_storei: extern "C" fn(u32, i32) = unsafe { core::mem::transmute(store_addr) };
    let gl_get_integerv: extern "C" fn(u32, *mut i32) =
        unsafe { core::mem::transmute(get_int_addr) };

    let recycled_tex = if sub_img_addr.is_some() {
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
        gl_gen_textures(1, &raw mut t);
        if t == 0 {
            let syn = NEXT_SYNTHETIC_GL_TEX.fetch_add(1, Ordering::Relaxed) as u32;
            return (syn.max(1), false, internal_fmt);
        }
        (t, false)
    };

    let mut prev_tex: i32 = 0;
    gl_get_integerv(GL_TEXTURE_BINDING_2D, &raw mut prev_tex);
    gl_bind_texture(GL_TEXTURE_2D, tex_name);
    if !reused {
        gl_tex_parameteri(GL_TEXTURE_2D, GL_TEXTURE_MIN_FILTER, GL_LINEAR);
        gl_tex_parameteri(GL_TEXTURE_2D, GL_TEXTURE_MAG_FILTER, GL_LINEAR);
        gl_tex_parameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_S, GL_CLAMP_TO_EDGE);
        gl_tex_parameteri(GL_TEXTURE_2D, GL_TEXTURE_WRAP_T, GL_CLAMP_TO_EDGE);
    }

    let data_ptr: *const u8 = if !pb.ext_base_addr.is_null() {
        pb.ext_base_addr as *const u8
    } else if !pb.pixels.is_empty() {
        pb.pixels.as_ptr()
    } else {
        core::ptr::null()
    };
    let avail_bytes = if !pb.ext_base_addr.is_null() {
        pb.bytes_per_row.saturating_mul(pb.height)
    } else {
        pb.pixels.len()
    };
    let needed = pb.bytes_per_row.saturating_mul(pb.height);
    if !data_ptr.is_null() && pb.width > 0 && pb.height > 0 && pb.bytes_per_row >= pb.width * bpp && avail_bytes >= needed {
        gl_pixel_storei(GL_UNPACK_ALIGNMENT, 1);
        let row_pixels = if pb.bytes_per_row % bpp == 0 && pb.bytes_per_row != pb.width * bpp {
            (pb.bytes_per_row / bpp) as i32
        } else {
            0
        };
        gl_pixel_storei(GL_UNPACK_ROW_LENGTH, row_pixels);
        if reused {
            let gl_tex_sub_image_2d: extern "C" fn(
                u32,
                i32,
                i32,
                i32,
                i32,
                i32,
                u32,
                u32,
                *const c_void,
            ) = unsafe { core::mem::transmute(sub_img_addr.unwrap()) };
            gl_tex_sub_image_2d(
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
        } else {
            gl_tex_image_2d(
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
        gl_pixel_storei(GL_UNPACK_ROW_LENGTH, 0);
        gl_pixel_storei(GL_UNPACK_ALIGNMENT, 4);
    }

    gl_bind_texture(GL_TEXTURE_2D, prev_tex as u32);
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
