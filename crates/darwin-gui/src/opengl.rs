//! macOS `OpenGL.framework` (`CGL*` + legacy `gl*`) backed by host `libEGL.so.1` and
//! `libOpenGL.so.0` / `libGL.so.1` when a display is available, degrading gracefully
//! to in-memory objects in headless environments.

use std::cell::Cell;
use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_void};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, OnceLock};

use crate::{coregraphics, x11_backend};

#[link(name = "dl")]
unsafe extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

const K_CGL_PIXEL_FORMAT_MAGIC: u64 = 0x4347_4c50_4958_464d;
const K_CGL_CONTEXT_MAGIC: u64 = 0x4347_4c43_4f4e_5458;
const K_CGL_RENDERER_INFO_MAGIC: u64 = 0x4347_4c52_454e_4449;

const K_CGL_BAD_CONTEXT: c_int = 10002;
const K_CGL_BAD_ADDRESS: c_int = 10006;

const EGL_FALSE: u32 = 0;
const EGL_TRUE: u32 = 1;
const EGL_ALPHA_SIZE: c_int = 0x3021;
const EGL_BLUE_SIZE: c_int = 0x3022;
const EGL_GREEN_SIZE: c_int = 0x3023;
const EGL_RED_SIZE: c_int = 0x3024;
const EGL_DEPTH_SIZE: c_int = 0x3025;
const EGL_STENCIL_SIZE: c_int = 0x3026;
const EGL_NATIVE_VISUAL_ID: c_int = 0x302E;
const EGL_SAMPLES: c_int = 0x3031;
const EGL_SAMPLE_BUFFERS: c_int = 0x3032;
const EGL_SURFACE_TYPE: c_int = 0x3033;
const EGL_NONE: c_int = 0x3038;
const EGL_RENDERABLE_TYPE: c_int = 0x3040;
const EGL_HEIGHT: c_int = 0x3056;
const EGL_WIDTH: c_int = 0x3057;
const EGL_CONTEXT_MAJOR_VERSION: c_int = 0x3098;
const EGL_CONTEXT_MINOR_VERSION: c_int = 0x30FB;
const EGL_CONTEXT_OPENGL_PROFILE_MASK: c_int = 0x30FD;
const EGL_CONTEXT_OPENGL_CORE_PROFILE_BIT: c_int = 0x0000_0001;
const EGL_CONTEXT_OPENGL_COMPATIBILITY_PROFILE_BIT: c_int = 0x0000_0002;
const EGL_PBUFFER_BIT: c_int = 0x0001;
const EGL_WINDOW_BIT: c_int = 0x0004;
const EGL_OPENGL_BIT: c_int = 0x0008;
const EGL_OPENGL_API: u32 = 0x30A2;
const EGL_PLATFORM_X11_KHR: u32 = 0x31D5;
const EGL_PLATFORM_WAYLAND_KHR: u32 = 0x31D8;

type FnEglGetDisplay = unsafe extern "C" fn(*mut c_void) -> *mut c_void;
type FnEglGetPlatformDisplay =
    unsafe extern "C" fn(u32, *mut c_void, *const isize) -> *mut c_void;
type FnEglInitialize = unsafe extern "C" fn(*mut c_void, *mut c_int, *mut c_int) -> u32;
type FnEglBindApi = unsafe extern "C" fn(u32) -> u32;
type FnEglChooseConfig = unsafe extern "C" fn(
    *mut c_void,
    *const c_int,
    *mut *mut c_void,
    c_int,
    *mut c_int,
) -> u32;
type FnEglGetConfigAttrib =
    unsafe extern "C" fn(*mut c_void, *mut c_void, c_int, *mut c_int) -> u32;
type FnEglCreateContext =
    unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void, *const c_int) -> *mut c_void;
type FnEglDestroyContext = unsafe extern "C" fn(*mut c_void, *mut c_void) -> u32;
type FnEglCreateWindowSurface =
    unsafe extern "C" fn(*mut c_void, *mut c_void, usize, *const c_int) -> *mut c_void;
type FnEglCreatePbufferSurface =
    unsafe extern "C" fn(*mut c_void, *mut c_void, *const c_int) -> *mut c_void;
type FnEglDestroySurface = unsafe extern "C" fn(*mut c_void, *mut c_void) -> u32;
type FnEglMakeCurrent =
    unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void, *mut c_void) -> u32;
type FnEglSwapBuffers = unsafe extern "C" fn(*mut c_void, *mut c_void) -> u32;
type FnEglSwapInterval = unsafe extern "C" fn(*mut c_void, c_int) -> u32;
type FnEglGetCurrentContext = unsafe extern "C" fn() -> *mut c_void;
type FnEglGetProcAddress = unsafe extern "C" fn(*const c_char) -> *mut c_void;

struct EglApi {
    display: *mut c_void,
    is_wayland: bool,
    egl_bind_api: FnEglBindApi,
    egl_choose_config: FnEglChooseConfig,
    egl_get_config_attrib: FnEglGetConfigAttrib,
    egl_create_context: FnEglCreateContext,
    egl_destroy_context: FnEglDestroyContext,
    egl_create_window_surface: FnEglCreateWindowSurface,
    egl_create_pbuffer_surface: FnEglCreatePbufferSurface,
    egl_destroy_surface: FnEglDestroySurface,
    egl_make_current: FnEglMakeCurrent,
    egl_swap_buffers: FnEglSwapBuffers,
    egl_swap_interval: FnEglSwapInterval,
    egl_get_current_context: FnEglGetCurrentContext,
    egl_get_proc_address: FnEglGetProcAddress,
}

unsafe impl Send for EglApi {}
unsafe impl Sync for EglApi {}

struct GlLibs {
    primary: *mut c_void,
    fallback: *mut c_void,
}

unsafe impl Send for GlLibs {}
unsafe impl Sync for GlLibs {}

static EGL_API: OnceLock<Option<EglApi>> = OnceLock::new();
static GL_LIBS: OnceLock<GlLibs> = OnceLock::new();
static EGL_GET_PROC_ONLY: OnceLock<Option<FnEglGetProcAddress>> = OnceLock::new();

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

fn gl_libs() -> &'static GlLibs {
    GL_LIBS.get_or_init(|| unsafe {
        const RTLD_LAZY: c_int = 1;
        let primary = dlopen(c"libOpenGL.so.0".as_ptr(), RTLD_LAZY);
        let fallback = dlopen(c"libGL.so.1".as_ptr(), RTLD_LAZY);
        GlLibs { primary, fallback }
    })
}

fn init_egl() -> Option<EglApi> {
    let native = x11_backend::native_display()?;
    let is_wayland = matches!(native, x11_backend::NativeDisplay::Wayland(_));
    let (egl_platform, native_dpy) = match native {
        x11_backend::NativeDisplay::Wayland(p) => (EGL_PLATFORM_WAYLAND_KHR, p),
        x11_backend::NativeDisplay::X11(p) => (EGL_PLATFORM_X11_KHR, p),
    };
    if native_dpy.is_null() {
        return None;
    }
    const RTLD_LAZY: c_int = 1;
    let lib = unsafe { dlopen(c"libEGL.so.1".as_ptr(), RTLD_LAZY) };
    if lib.is_null() {
        return None;
    }
    unsafe {
        let egl_get_display: FnEglGetDisplay = load_sym(lib, c"eglGetDisplay")?;
        let egl_get_platform_display: Option<FnEglGetPlatformDisplay> =
            load_sym(lib, c"eglGetPlatformDisplay");
        let egl_initialize: FnEglInitialize = load_sym(lib, c"eglInitialize")?;
        let egl_bind_api: FnEglBindApi = load_sym(lib, c"eglBindAPI")?;
        let egl_choose_config: FnEglChooseConfig = load_sym(lib, c"eglChooseConfig")?;
        let egl_get_config_attrib: FnEglGetConfigAttrib =
            load_sym(lib, c"eglGetConfigAttrib")?;
        let egl_create_context: FnEglCreateContext = load_sym(lib, c"eglCreateContext")?;
        let egl_destroy_context: FnEglDestroyContext = load_sym(lib, c"eglDestroyContext")?;
        let egl_create_window_surface: FnEglCreateWindowSurface =
            load_sym(lib, c"eglCreateWindowSurface")?;
        let egl_create_pbuffer_surface: FnEglCreatePbufferSurface =
            load_sym(lib, c"eglCreatePbufferSurface")?;
        let egl_destroy_surface: FnEglDestroySurface = load_sym(lib, c"eglDestroySurface")?;
        let egl_make_current: FnEglMakeCurrent = load_sym(lib, c"eglMakeCurrent")?;
        let egl_swap_buffers: FnEglSwapBuffers = load_sym(lib, c"eglSwapBuffers")?;
        let egl_swap_interval: FnEglSwapInterval = load_sym(lib, c"eglSwapInterval")?;
        let egl_get_current_context: FnEglGetCurrentContext =
            load_sym(lib, c"eglGetCurrentContext")?;
        let egl_get_proc_address: FnEglGetProcAddress =
            load_sym(lib, c"eglGetProcAddress")?;

        let mut display = core::ptr::null_mut();
        if let Some(get_plat) = egl_get_platform_display {
            display = get_plat(egl_platform, native_dpy, core::ptr::null());
        }
        if display.is_null() {
            display = egl_get_display(native_dpy);
        }
        if display.is_null() {
            return None;
        }
        let mut major: c_int = 0;
        let mut minor: c_int = 0;
        if egl_initialize(display, &raw mut major, &raw mut minor) == EGL_FALSE {
            return None;
        }
        if egl_bind_api(EGL_OPENGL_API) == EGL_FALSE {
            return None;
        }
        Some(EglApi {
            display,
            is_wayland,
            egl_bind_api,
            egl_choose_config,
            egl_get_config_attrib,
            egl_create_context,
            egl_destroy_context,
            egl_create_window_surface,
            egl_create_pbuffer_surface,
            egl_destroy_surface,
            egl_make_current,
            egl_swap_buffers,
            egl_swap_interval,
            egl_get_current_context,
            egl_get_proc_address,
        })
    }
}

#[inline]
fn egl_api() -> Option<&'static EglApi> {
    EGL_API.get_or_init(init_egl).as_ref()
}

fn egl_get_proc_addr_fn() -> Option<FnEglGetProcAddress> {
    if let Some(api) = EGL_API.get().and_then(|o| o.as_ref()) {
        return Some(api.egl_get_proc_address);
    }
    *EGL_GET_PROC_ONLY.get_or_init(|| unsafe {
        const RTLD_LAZY: c_int = 1;
        let lib = dlopen(c"libEGL.so.1".as_ptr(), RTLD_LAZY);
        load_sym::<FnEglGetProcAddress>(lib, c"eglGetProcAddress")
    })
}

/// Resolve a host OpenGL procedure address by name (stripping any leading `_`).
pub fn resolve_gl_proc(name: &str) -> Option<usize> {
    let sym = name.strip_prefix('_').unwrap_or(name);
    if sym.is_empty() {
        return None;
    }
    static GL_PROC_CACHE: OnceLock<std::sync::RwLock<HashMap<String, Option<usize>>>> =
        OnceLock::new();
    let cache = GL_PROC_CACHE.get_or_init(|| std::sync::RwLock::new(HashMap::new()));
    if let Ok(guard) = cache.read() {
        if let Some(&hit) = guard.get(sym) {
            return hit;
        }
    }
    let resolved = resolve_gl_proc_uncached(sym);
    if let Ok(mut guard) = cache.write() {
        guard.insert(sym.to_string(), resolved);
    }
    resolved
}

fn resolve_gl_proc_uncached(sym: &str) -> Option<usize> {
    let cname = CString::new(sym).ok()?;
    let libs = gl_libs();
    if !libs.primary.is_null() {
        let p = unsafe { dlsym(libs.primary, cname.as_ptr()) };
        if !p.is_null() {
            return Some(p as usize);
        }
    }
    if !libs.fallback.is_null() {
        let p = unsafe { dlsym(libs.fallback, cname.as_ptr()) };
        if !p.is_null() {
            return Some(p as usize);
        }
    }
    if sym.starts_with("gl") {
        if let Some(get_proc) = egl_get_proc_addr_fn() {
            let p = unsafe { get_proc(cname.as_ptr()) };
            if !p.is_null() {
                return Some(p as usize);
            }
        }
    }
    None
}

#[inline]
fn cached_dump_frames_dir() -> Option<&'static str> {
    static CACHED: OnceLock<Option<String>> = OnceLock::new();
    CACHED
        .get_or_init(|| std::env::var("MACRUN_DUMP_FRAMES_DIR").ok().filter(|s| !s.is_empty()))
        .as_deref()
}

#[inline]
fn cached_dump_gl_after() -> u32 {
    static CACHED: OnceLock<u32> = OnceLock::new();
    *CACHED.get_or_init(|| {
        std::env::var("MACRUN_DUMP_GL_AFTER")
            .ok()
            .and_then(|s| s.parse::<u32>().ok())
            .unwrap_or(0)
    })
}

#[inline]
fn cached_trace_gl_fps() -> bool {
    static CACHED: OnceLock<bool> = OnceLock::new();
    *CACHED.get_or_init(|| std::env::var_os("MACRUN_TRACE_GL_FPS").is_some())
}

#[inline]
fn fast_gl_read_pixels() -> Option<usize> {
    static P: OnceLock<Option<usize>> = OnceLock::new();
    *P.get_or_init(|| resolve_gl_proc("glReadPixels"))
}

#[inline]
fn fast_gl_pixel_storei() -> Option<usize> {
    static P: OnceLock<Option<usize>> = OnceLock::new();
    *P.get_or_init(|| resolve_gl_proc("glPixelStorei"))
}

#[inline]
fn fast_gl_tex_image_2d() -> Option<usize> {
    static P: OnceLock<Option<usize>> = OnceLock::new();
    *P.get_or_init(|| resolve_gl_proc("glTexImage2D"))
}

#[inline]
fn fast_gl_tex_sub_image_2d() -> Option<usize> {
    static P: OnceLock<Option<usize>> = OnceLock::new();
    *P.get_or_init(|| resolve_gl_proc("glTexSubImage2D"))
}

static IOSURFACE_TEX_STORAGE: std::sync::LazyLock<
    Mutex<HashMap<(usize, u32, u32), (c_int, c_int, u32)>>,
> = std::sync::LazyLock::new(|| Mutex::new(HashMap::new()));

fn clear_iosurface_tex_storage_for_ctx(egl_ctx: usize) {
    if egl_ctx == 0 {
        return;
    }
    IOSURFACE_TEX_STORAGE
        .lock()
        .unwrap()
        .retain(|&(ctx, _, _), _| ctx != egl_ctx);
}

#[inline]
fn fast_gl_get_integerv() -> Option<usize> {
    static P: OnceLock<Option<usize>> = OnceLock::new();
    *P.get_or_init(|| resolve_gl_proc("glGetIntegerv"))
}

#[inline]
fn fast_gl_get_string() -> Option<usize> {
    static P: OnceLock<Option<usize>> = OnceLock::new();
    *P.get_or_init(|| resolve_gl_proc("glGetString"))
}

#[repr(C)]
struct CglPixelFormatObj {
    magic: u64,
    refcount: AtomicUsize,
    color_size: c_int,
    alpha_size: c_int,
    depth_size: c_int,
    stencil_size: c_int,
    sample_buffers: c_int,
    samples: c_int,
    double_buffer: bool,
    accelerated: bool,
    screen_mask: c_int,
    opengl_profile: c_int,
    egl_config: usize,
    native_visual_id: u32,
}

#[inline]
fn effective_egl_swap_interval(is_wayland: bool, requested: c_int) -> c_int {
    if is_wayland { 0 } else { requested }
}

#[inline]
fn wayland_swap_pace_duration(swap_interval: c_int, refresh_hz: f64) -> Option<std::time::Duration> {
    if swap_interval <= 0 {
        return None;
    }
    let hz = if refresh_hz.is_finite() && refresh_hz > 0.0 {
        refresh_hz.clamp(30.0, 360.0)
    } else {
        60.0
    };
    let secs = (swap_interval as f64 / hz).clamp(0.001, 0.050);
    Some(std::time::Duration::from_secs_f64(secs))
}

fn cached_wayland_refresh_hz() -> f64 {
    static HZ: OnceLock<f64> = OnceLock::new();
    *HZ.get_or_init(|| {
        let displays = x11_backend::list_displays();
        let hz = displays
            .iter()
            .find(|d| d.is_main)
            .or_else(|| displays.first())
            .map(|d| d.refresh_hz)
            .unwrap_or(60.0);
        if hz.is_finite() && hz > 0.0 {
            hz.clamp(30.0, 360.0)
        } else {
            60.0
        }
    })
}

fn fast_gl_flush() -> Option<unsafe extern "C" fn()> {
    static GL_FLUSH: OnceLock<Option<usize>> = OnceLock::new();
    let addr = (*GL_FLUSH.get_or_init(|| resolve_gl_proc("glFlush")))?;
    Some(unsafe { core::mem::transmute::<usize, unsafe extern "C" fn()>(addr) })
}

struct CglContextState {
    egl_ctx: usize,
    offscreen_surface: usize,
    window_surface: usize,
    win_id: u64,
    child_xwin: u64,
    rect: (i32, i32, u32, u32),
    mapped: bool,
    has_flushed: bool,
    hidden: bool,
    swap_interval: c_int,
    surface_opacity: c_int,
    backing_size: (c_int, c_int),
    last_swap: Option<std::time::Instant>,
}

#[repr(C)]
struct CglContextObj {
    magic: u64,
    refcount: AtomicUsize,
    virtual_screen: AtomicU32,
    pixel_format: usize,
    egl_config: usize,
    native_visual_id: u32,
    /// Strict lock ordering: always lock `surface_op_lock` BEFORE `state`.
    /// Never sleep while holding either lock.
    surface_op_lock: Mutex<()>,
    state: Mutex<CglContextState>,
    lock_state: Mutex<(Option<std::thread::ThreadId>, usize)>,
    lock_cv: Condvar,
}

#[repr(C)]
struct CglRendererInfoObj {
    magic: u64,
    display_mask: u32,
}

thread_local! {
    static CURRENT_CGL_CONTEXT: Cell<usize> = const { Cell::new(0) };
    static CURRENT_EGL_BOUND: Cell<(usize, usize, c_int)> = const { Cell::new((0, 0, -1)) };
}

#[inline]
fn is_valid_ptr(ptr: *const c_void) -> bool {
    let addr = ptr as usize;
    addr >= 0x10000 && addr < 0x0000_7fff_ffff_ffff && (addr & 7) == 0
}

#[inline]
fn is_valid_int_ptr(ptr: *const c_int) -> bool {
    let addr = ptr as usize;
    addr >= 0x10000 && addr < 0x0000_7fff_ffff_ffff && (addr & 3) == 0
}

unsafe fn as_cgl_pixfmt<'a>(ptr: *mut c_void) -> Option<&'a CglPixelFormatObj> {
    if !is_valid_ptr(ptr) {
        return None;
    }
    let obj = unsafe { &*(ptr as *const CglPixelFormatObj) };
    if obj.magic == K_CGL_PIXEL_FORMAT_MAGIC {
        Some(obj)
    } else {
        None
    }
}

unsafe fn as_cgl_ctx<'a>(ptr: *mut c_void) -> Option<&'a CglContextObj> {
    if !is_valid_ptr(ptr) {
        return None;
    }
    let obj = unsafe { &*(ptr as *const CglContextObj) };
    if obj.magic == K_CGL_CONTEXT_MAGIC {
        Some(obj)
    } else {
        None
    }
}

#[inline]
fn has_current_real_egl_context() -> bool {
    CURRENT_CGL_CONTEXT.with(|c| c.get() != 0) && CURRENT_EGL_BOUND.with(|b| b.get().0 != 0)
}

fn cached_host_vram_mb() -> c_int {
    static VRAM_MB: OnceLock<c_int> = OnceLock::new();
    *VRAM_MB.get_or_init(|| {
        let mut best_bytes: u64 = 0;
        if let Ok(entries) = std::fs::read_dir("/sys/class/drm") {
            for ent in entries.flatten() {
                let p = ent.path().join("device/mem_info_vram_total");
                if let Ok(txt) = std::fs::read_to_string(p) {
                    if let Ok(val) = txt.trim().parse::<u64>() {
                        if val > best_bytes {
                            best_bytes = val;
                        }
                    }
                }
            }
        }
        if best_bytes == 0 {
            4096
        } else {
            ((best_bytes / (1024 * 1024)).clamp(512, 65_536)) as c_int
        }
    })
}

#[derive(Default)]
struct ParsedPfa {
    color_size: c_int,
    alpha_size: c_int,
    depth_size: c_int,
    stencil_size: c_int,
    sample_buffers: c_int,
    samples: c_int,
    double_buffer: bool,
    accelerated: bool,
    screen_mask: c_int,
    opengl_profile: c_int,
}

fn parse_pfa_list(attribs: *const c_int) -> ParsedPfa {
    let mut spec = ParsedPfa {
        color_size: 32,
        alpha_size: 8,
        depth_size: 24,
        stencil_size: 8,
        double_buffer: true,
        accelerated: true,
        screen_mask: 1,
        ..ParsedPfa::default()
    };
    if !is_valid_int_ptr(attribs) {
        return spec;
    }
    let mut i = 0usize;
    while i < 256 {
        let attr = unsafe { *attribs.add(i) };
        if attr == 0 {
            break;
        }
        match attr {
            // 1-int value attributes
            7 /* AuxBuffers */
            | 8 /* ColorSize */
            | 11 /* AlphaSize */
            | 12 /* DepthSize */
            | 13 /* StencilSize */
            | 14 /* AccumSize */
            | 55 /* SampleBuffers */
            | 56 /* Samples */
            | 70 /* RendererID */
            | 84 /* ScreenMask */
            | 99 /* OpenGLProfile */
            | 102 /* SampleAlpha / backing */
            | 103 /* BackingSize */ => {
                let val = unsafe { *attribs.add(i + 1) };
                match attr {
                    8 => spec.color_size = val,
                    11 => spec.alpha_size = val,
                    12 => spec.depth_size = val,
                    13 => spec.stencil_size = val,
                    55 => spec.sample_buffers = val,
                    56 => spec.samples = val,
                    84 => spec.screen_mask = if val != 0 { val } else { 1 },
                    99 => spec.opengl_profile = val,
                    _ => {}
                }
                i += 2;
            }
            // Boolean attributes (no value argument)
            1 | 3 | 5 | 6 | 51 | 52 | 53 | 57 | 58 | 59 | 60 | 61 | 71 | 72 | 73 | 74
            | 75 | 76 | 77 | 78 | 80 | 81 | 83 | 90 | 91 | 93 | 94 | 96 | 97 | 98 | 101
            | 128 => {
                match attr {
                    5 => spec.double_buffer = true,
                    73 => spec.accelerated = true,
                    _ => {}
                }
                i += 1;
            }
            _ => {
                // Unknown boolean-style attribute: advance by 1 to avoid desyncing.
                i += 1;
            }
        }
    }
    spec
}

fn choose_egl_config(egl: &EglApi, spec: &ParsedPfa) -> (usize, u32) {
    unsafe {
        let _ = (egl.egl_bind_api)(EGL_OPENGL_API);
    }
    let mut attempts: Vec<Vec<c_int>> = Vec::with_capacity(4);

    let mut full = vec![
        EGL_SURFACE_TYPE,
        EGL_WINDOW_BIT | EGL_PBUFFER_BIT,
        EGL_RENDERABLE_TYPE,
        EGL_OPENGL_BIT,
        EGL_RED_SIZE,
        8,
        EGL_GREEN_SIZE,
        8,
        EGL_BLUE_SIZE,
        8,
        EGL_ALPHA_SIZE,
        8,
    ];
    if spec.depth_size > 0 {
        full.extend_from_slice(&[EGL_DEPTH_SIZE, spec.depth_size.min(24)]);
    }
    if spec.stencil_size > 0 {
        full.extend_from_slice(&[EGL_STENCIL_SIZE, spec.stencil_size.min(8)]);
    }
    if spec.sample_buffers > 0 && spec.samples > 0 {
        full.extend_from_slice(&[EGL_SAMPLE_BUFFERS, 1, EGL_SAMPLES, spec.samples]);
    }
    full.push(EGL_NONE);
    attempts.push(full);

    let mut no_msaa = vec![
        EGL_SURFACE_TYPE,
        EGL_WINDOW_BIT | EGL_PBUFFER_BIT,
        EGL_RENDERABLE_TYPE,
        EGL_OPENGL_BIT,
        EGL_RED_SIZE,
        8,
        EGL_GREEN_SIZE,
        8,
        EGL_BLUE_SIZE,
        8,
        EGL_ALPHA_SIZE,
        8,
    ];
    if spec.depth_size > 0 {
        no_msaa.extend_from_slice(&[EGL_DEPTH_SIZE, spec.depth_size.min(24)]);
    }
    if spec.stencil_size > 0 {
        no_msaa.extend_from_slice(&[EGL_STENCIL_SIZE, spec.stencil_size.min(8)]);
    }
    no_msaa.push(EGL_NONE);
    attempts.push(no_msaa);

    attempts.push(vec![
        EGL_SURFACE_TYPE,
        EGL_WINDOW_BIT | EGL_PBUFFER_BIT,
        EGL_RENDERABLE_TYPE,
        EGL_OPENGL_BIT,
        EGL_RED_SIZE,
        8,
        EGL_GREEN_SIZE,
        8,
        EGL_BLUE_SIZE,
        8,
        EGL_ALPHA_SIZE,
        8,
        EGL_NONE,
    ]);

    attempts.push(vec![
        EGL_SURFACE_TYPE,
        EGL_WINDOW_BIT | EGL_PBUFFER_BIT,
        EGL_RENDERABLE_TYPE,
        EGL_OPENGL_BIT,
        EGL_NONE,
    ]);

    for attrs in attempts {
        let mut cfg: *mut c_void = core::ptr::null_mut();
        let mut num_cfg: c_int = 0;
        let ok = unsafe {
            (egl.egl_choose_config)(egl.display, attrs.as_ptr(), &raw mut cfg, 1, &raw mut num_cfg)
        };
        if ok == EGL_TRUE && num_cfg > 0 && !cfg.is_null() {
            let mut vis_id: c_int = 0;
            let vis_ok = unsafe {
                (egl.egl_get_config_attrib)(egl.display, cfg, EGL_NATIVE_VISUAL_ID, &raw mut vis_id)
            };
            let nvid = if vis_ok == EGL_TRUE && vis_id > 0 {
                vis_id as u32
            } else {
                0
            };
            return (cfg as usize, nvid);
        }
    }
    (0, 0)
}

pub extern "C" fn cgl_choose_pixel_format(
    attribs: *const c_int,
    pix: *mut *mut c_void,
    npix: *mut c_int,
) -> c_int {
    if pix.is_null() {
        return K_CGL_BAD_ADDRESS;
    }
    let spec = parse_pfa_list(attribs);
    let (egl_config, native_visual_id) = match egl_api() {
        Some(egl) => choose_egl_config(egl, &spec),
        None => (0, 0),
    };
    let pf = Box::into_raw(Box::new(CglPixelFormatObj {
        magic: K_CGL_PIXEL_FORMAT_MAGIC,
        refcount: AtomicUsize::new(1),
        color_size: spec.color_size,
        alpha_size: spec.alpha_size,
        depth_size: spec.depth_size,
        stencil_size: spec.stencil_size,
        sample_buffers: spec.sample_buffers,
        samples: spec.samples,
        double_buffer: spec.double_buffer,
        accelerated: spec.accelerated,
        screen_mask: spec.screen_mask,
        opengl_profile: spec.opengl_profile,
        egl_config,
        native_visual_id,
    })) as *mut c_void;
    unsafe {
        *pix = pf;
        if !npix.is_null() {
            *npix = 1;
        }
    }
    0
}

pub extern "C" fn cgl_describe_pixel_format(
    pix: *mut c_void,
    _pix_num: c_int,
    attrib: c_int,
    value: *mut c_int,
) -> c_int {
    if !value.is_null() {
        let pf = unsafe { as_cgl_pixfmt(pix) };
        let v = match attrib {
            70 /* kCGLPFARendererID */ => 0x0002_0400, // kCGLRendererGenericFloatID
            128 /* kCGLPFAVirtualScreenCount */ => 1,
            8 /* kCGLPFAColorSize */ => 32,
            11 /* kCGLPFAAlphaSize */ => 8,
            12 /* kCGLPFADepthSize */ => 24,
            13 /* kCGLPFAStencilSize */ => 8,
            5 /* kCGLPFADoubleBuffer */ | 73 /* kCGLPFAAccelerated */ => 1,
            84 /* kCGLPFAScreenMask */ => pf
                .map(|p| if p.screen_mask != 0 { p.screen_mask } else { 1 })
                .unwrap_or(1),
            99 /* kCGLPFAOpenGLProfile */ => pf.map(|p| p.opengl_profile).unwrap_or(0),
            _ => 0,
        };
        unsafe { *value = v };
    }
    0
}

pub extern "C" fn cgl_retain_pixel_format(pix: *mut c_void) -> *mut c_void {
    if let Some(obj) = unsafe { as_cgl_pixfmt(pix) } {
        obj.refcount.fetch_add(1, Ordering::Relaxed);
    }
    pix
}

pub extern "C" fn cgl_release_pixel_format(pix: *mut c_void) {
    if let Some(obj) = unsafe { as_cgl_pixfmt(pix) } {
        if obj.refcount.fetch_sub(1, Ordering::AcqRel) == 1 {
            unsafe { drop(Box::from_raw(pix as *mut CglPixelFormatObj)) };
        }
    }
}

pub extern "C" fn cgl_get_pixel_format(ctx: *mut c_void) -> *mut c_void {
    unsafe { as_cgl_ctx(ctx) }
        .map(|o| o.pixel_format as *mut c_void)
        .unwrap_or(core::ptr::null_mut())
}

fn create_egl_context_for_profile(
    egl: &EglApi,
    config: *mut c_void,
    share_ctx: *mut c_void,
    profile: c_int,
) -> *mut c_void {
    unsafe {
        if (egl.egl_bind_api)(EGL_OPENGL_API) == EGL_FALSE {
            return core::ptr::null_mut();
        }
    }

    let candidates: [&[c_int]; 3] = match profile {
        0x4100 => [
            &[
                EGL_CONTEXT_MAJOR_VERSION,
                4,
                EGL_CONTEXT_MINOR_VERSION,
                1,
                EGL_CONTEXT_OPENGL_PROFILE_MASK,
                EGL_CONTEXT_OPENGL_CORE_PROFILE_BIT,
                EGL_NONE,
            ],
            &[
                EGL_CONTEXT_MAJOR_VERSION,
                3,
                EGL_CONTEXT_MINOR_VERSION,
                3,
                EGL_CONTEXT_OPENGL_PROFILE_MASK,
                EGL_CONTEXT_OPENGL_CORE_PROFILE_BIT,
                EGL_NONE,
            ],
            &[EGL_NONE],
        ],
        0x3200 => [
            &[
                EGL_CONTEXT_MAJOR_VERSION,
                3,
                EGL_CONTEXT_MINOR_VERSION,
                2,
                EGL_CONTEXT_OPENGL_PROFILE_MASK,
                EGL_CONTEXT_OPENGL_CORE_PROFILE_BIT,
                EGL_NONE,
            ],
            &[
                EGL_CONTEXT_MAJOR_VERSION,
                3,
                EGL_CONTEXT_MINOR_VERSION,
                3,
                EGL_CONTEXT_OPENGL_PROFILE_MASK,
                EGL_CONTEXT_OPENGL_CORE_PROFILE_BIT,
                EGL_NONE,
            ],
            &[EGL_NONE],
        ],
        0x1000 | 0 => [
            &[
                EGL_CONTEXT_OPENGL_PROFILE_MASK,
                EGL_CONTEXT_OPENGL_COMPATIBILITY_PROFILE_BIT,
                EGL_NONE,
            ],
            &[EGL_NONE],
            &[EGL_NONE],
        ],
        _ => [&[EGL_NONE], &[EGL_NONE], &[EGL_NONE]],
    };

    for attrs in candidates {
        let ctx = unsafe { (egl.egl_create_context)(egl.display, config, share_ctx, attrs.as_ptr()) };
        if !ctx.is_null() {
            return ctx;
        }
    }
    core::ptr::null_mut()
}

pub extern "C" fn cgl_create_context(
    pix: *mut c_void,
    share: *mut c_void,
    ctx_out: *mut *mut c_void,
) -> c_int {
    if ctx_out.is_null() {
        return K_CGL_BAD_ADDRESS;
    }

    let (egl_config, native_visual_id, opengl_profile, retained_pix) =
        if let Some(pf) = unsafe { as_cgl_pixfmt(pix) } {
            cgl_retain_pixel_format(pix);
            (pf.egl_config, pf.native_visual_id, pf.opengl_profile, pix as usize)
        } else {
            (0, 0, 0, 0)
        };

    let share_egl_ctx = if let Some(s) = unsafe { as_cgl_ctx(share) } {
        s.state.lock().unwrap().egl_ctx as *mut c_void
    } else {
        core::ptr::null_mut()
    };

    let mut egl_ctx: usize = 0;
    let mut offscreen_surface: usize = 0;
    if egl_config != 0 {
        if let Some(egl) = egl_api() {
            let ctx = create_egl_context_for_profile(
                egl,
                egl_config as *mut c_void,
                share_egl_ctx,
                opengl_profile,
            );
            if !ctx.is_null() {
                egl_ctx = ctx as usize;
                let pb_attrs = [EGL_WIDTH, 1, EGL_HEIGHT, 1, EGL_NONE];
                let pb = unsafe {
                    (egl.egl_create_pbuffer_surface)(
                        egl.display,
                        egl_config as *mut c_void,
                        pb_attrs.as_ptr(),
                    )
                };
                if !pb.is_null() {
                    offscreen_surface = pb as usize;
                }
            }
        }
    }

    let ctx = Box::into_raw(Box::new(CglContextObj {
        magic: K_CGL_CONTEXT_MAGIC,
        refcount: AtomicUsize::new(1),
        virtual_screen: AtomicU32::new(0),
        pixel_format: retained_pix,
        egl_config,
        native_visual_id,
        surface_op_lock: Mutex::new(()),
        lock_state: Mutex::new((None, 0)),
        lock_cv: Condvar::new(),
        state: Mutex::new(CglContextState {
            egl_ctx,
            offscreen_surface,
            window_surface: 0,
            win_id: 0,
            child_xwin: 0,
            rect: (0, 0, 1, 1),
            mapped: false,
            has_flushed: false,
            hidden: false,
            swap_interval: 1,
            surface_opacity: 1,
            backing_size: (1, 1),
            last_swap: None,
        }),
    })) as *mut c_void;
    unsafe { *ctx_out = ctx };
    0
}

pub extern "C" fn cgl_retain_context(ctx: *mut c_void) -> *mut c_void {
    if let Some(obj) = unsafe { as_cgl_ctx(ctx) } {
        obj.refcount.fetch_add(1, Ordering::Relaxed);
    }
    ctx
}

pub extern "C" fn cgl_release_context(ctx: *mut c_void) {
    if let Some(obj) = unsafe { as_cgl_ctx(ctx) } {
        if obj.refcount.fetch_sub(1, Ordering::AcqRel) == 1 {
            CURRENT_CGL_CONTEXT.with(|c| {
                if c.get() == ctx as usize {
                    c.set(0);
                    CURRENT_EGL_BOUND.with(|b| b.set((0, 0, -1)));
                }
            });
            {
                let _surf_guard = obj.surface_op_lock.lock().unwrap();
                let (egl_ctx, offscreen_surface, window_surface, child_xwin) = {
                    let mut st = obj.state.lock().unwrap();
                    let res = (
                        st.egl_ctx,
                        st.offscreen_surface,
                        st.window_surface,
                        st.child_xwin,
                    );
                    st.egl_ctx = 0;
                    st.offscreen_surface = 0;
                    st.window_surface = 0;
                    st.child_xwin = 0;
                    res
                };
                if let Some(egl) = egl_api() {
                    unsafe {
                        if egl_ctx != 0 && (egl.egl_get_current_context)() == egl_ctx as *mut c_void
                        {
                            let _ = (egl.egl_bind_api)(EGL_OPENGL_API);
                            let _ = (egl.egl_make_current)(
                                egl.display,
                                core::ptr::null_mut(),
                                core::ptr::null_mut(),
                                core::ptr::null_mut(),
                            );
                            CURRENT_EGL_BOUND.with(|b| b.set((0, 0, -1)));
                        }
                        if window_surface != 0 {
                            let _ =
                                (egl.egl_destroy_surface)(egl.display, window_surface as *mut c_void);
                        }
                        if offscreen_surface != 0 {
                            let _ = (egl.egl_destroy_surface)(
                                egl.display,
                                offscreen_surface as *mut c_void,
                            );
                        }
                        if egl_ctx != 0 {
                            clear_iosurface_tex_storage_for_ctx(egl_ctx);
                            let _ = (egl.egl_destroy_context)(egl.display, egl_ctx as *mut c_void);
                        }
                    }
                }
                if child_xwin != 0 {
                    x11_backend::destroy_gl_child_window(child_xwin);
                }
            }
            if obj.pixel_format != 0 {
                cgl_release_pixel_format(obj.pixel_format as *mut c_void);
            }
            unsafe { drop(Box::from_raw(ctx as *mut CglContextObj)) };
        }
    }
}

pub extern "C" fn cgl_destroy_context(ctx: *mut c_void) -> c_int {
    cgl_release_context(ctx);
    0
}

pub extern "C" fn cgl_get_context_retain_count(ctx: *mut c_void) -> c_uint {
    unsafe { as_cgl_ctx(ctx) }
        .map(|o| o.refcount.load(Ordering::Relaxed) as c_uint)
        .unwrap_or(0)
}

pub extern "C" fn cgl_set_current_context(ctx: *mut c_void) -> c_int {
    if ctx.is_null() {
        let was_cgl = CURRENT_CGL_CONTEXT.with(|c| c.replace(0));
        let was_egl = CURRENT_EGL_BOUND.with(|b| b.replace((0, 0, -1)));
        if was_cgl == 0 && was_egl.0 == 0 {
            return 0;
        }
        if let Some(egl) = egl_api() {
            unsafe {
                let _ = (egl.egl_bind_api)(EGL_OPENGL_API);
                let _ = (egl.egl_make_current)(
                    egl.display,
                    core::ptr::null_mut(),
                    core::ptr::null_mut(),
                    core::ptr::null_mut(),
                );
            }
        }
        return 0;
    }

    let Some(obj) = (unsafe { as_cgl_ctx(ctx) }) else {
        return K_CGL_BAD_CONTEXT;
    };

    let (egl_ctx, active_surface, offscreen_surface, swap_interval) = {
        let st = obj.state.lock().unwrap();
        let active = if st.window_surface != 0 {
            st.window_surface
        } else {
            st.offscreen_surface
        };
        (st.egl_ctx, active, st.offscreen_surface, st.swap_interval)
    };

    let egl_opt = egl_api();
    let eff_interval = egl_opt
        .map(|e| effective_egl_swap_interval(e.is_wayland, swap_interval))
        .unwrap_or(swap_interval);

    let cur_cgl = CURRENT_CGL_CONTEXT.with(|c| c.get());
    let cur_egl = CURRENT_EGL_BOUND.with(|b| b.get());
    if cur_cgl == ctx as usize && cur_egl == (egl_ctx, active_surface, eff_interval) {
        return 0;
    }

    if egl_ctx != 0 {
        if let Some(egl) = egl_opt {
            unsafe {
                if cur_egl.0 == egl_ctx && cur_egl.1 == active_surface {
                    if cur_egl.2 != eff_interval {
                        let _ = (egl.egl_swap_interval)(egl.display, eff_interval);
                        CURRENT_EGL_BOUND.with(|b| b.set((egl_ctx, active_surface, eff_interval)));
                    }
                } else {
                    let _ = (egl.egl_bind_api)(EGL_OPENGL_API);
                    let mut bound_surface = active_surface;
                    let mut ok = (egl.egl_make_current)(
                        egl.display,
                        active_surface as *mut c_void,
                        active_surface as *mut c_void,
                        egl_ctx as *mut c_void,
                    );
                    if ok == EGL_FALSE
                        && active_surface != offscreen_surface
                        && offscreen_surface != 0
                    {
                        bound_surface = offscreen_surface;
                        ok = (egl.egl_make_current)(
                            egl.display,
                            offscreen_surface as *mut c_void,
                            offscreen_surface as *mut c_void,
                            egl_ctx as *mut c_void,
                        );
                    }
                    if ok == EGL_TRUE {
                        let _ = (egl.egl_swap_interval)(egl.display, eff_interval);
                        CURRENT_EGL_BOUND.with(|b| b.set((egl_ctx, bound_surface, eff_interval)));
                    } else {
                        CURRENT_EGL_BOUND.with(|b| b.set((0, 0, -1)));
                    }
                }
            }
        }
    } else {
        CURRENT_EGL_BOUND.with(|b| b.set((0, 0, -1)));
    }
    CURRENT_CGL_CONTEXT.with(|c| c.set(ctx as usize));
    0
}

pub extern "C" fn cgl_get_current_context() -> *mut c_void {
    CURRENT_CGL_CONTEXT.with(|c| c.get() as *mut c_void)
}

pub fn has_current_egl_context() -> bool {
    CURRENT_EGL_BOUND.with(|b| b.get().0 != 0)
}

pub fn cgl_set_view_window(
    ctx: *mut c_void,
    win_id: u64,
    x: i32,
    y: i32,
    w: u32,
    h: u32,
) -> c_int {
    let Some(obj) = (unsafe { as_cgl_ctx(ctx) }) else {
        return K_CGL_BAD_CONTEXT;
    };
    if win_id == 0 {
        return cgl_clear_drawable(ctx);
    }

    let _surf_guard = obj.surface_op_lock.lock().unwrap();
    let cw = w.max(1);
    let ch = h.max(1);
    let mut st = obj.state.lock().unwrap();
    if st.win_id == win_id && st.child_xwin != 0 {
        st.rect = (x, y, cw, ch);
        st.backing_size = (cw as c_int, ch as c_int);
        let child_xwin = st.child_xwin;
        drop(st);
        x11_backend::update_gl_child_window(child_xwin, win_id, x, y, cw, ch);
        return 0;
    }

    let old_window_surface = st.window_surface;
    let old_child_xwin = st.child_xwin;
    let egl_ctx = st.egl_ctx;
    let offscreen_surface = st.offscreen_surface;
    st.window_surface = 0;
    st.child_xwin = 0;
    st.win_id = win_id;
    st.rect = (x, y, cw, ch);
    st.backing_size = (cw as c_int, ch as c_int);
    st.mapped = false;
    st.has_flushed = false;

    if let Some(egl) = egl_api() {
        if old_window_surface != 0 {
            unsafe {
                if egl_ctx != 0 && (egl.egl_get_current_context)() == egl_ctx as *mut c_void {
                    let _ = (egl.egl_bind_api)(EGL_OPENGL_API);
                    if (egl.egl_make_current)(
                        egl.display,
                        offscreen_surface as *mut c_void,
                        offscreen_surface as *mut c_void,
                        egl_ctx as *mut c_void,
                    ) == EGL_TRUE
                    {
                        let eff = effective_egl_swap_interval(egl.is_wayland, st.swap_interval);
                        CURRENT_EGL_BOUND.with(|b| b.set((egl_ctx, offscreen_surface, eff)));
                    } else {
                        CURRENT_EGL_BOUND.with(|b| b.set((0, 0, -1)));
                    }
                }
                let _ = (egl.egl_destroy_surface)(egl.display, old_window_surface as *mut c_void);
            }
        }
    }
    if old_child_xwin != 0 {
        x11_backend::destroy_gl_child_window(old_child_xwin);
    }

    if obj.egl_config != 0 {
        if let Some(egl) = egl_api() {
            if let Some(child_xwin) =
                x11_backend::create_gl_child_window(win_id, obj.native_visual_id, x, y, cw, ch)
            {
                st.child_xwin = child_xwin;
                let surf = unsafe {
                    (egl.egl_create_window_surface)(
                        egl.display,
                        obj.egl_config as *mut c_void,
                        child_xwin as usize,
                        core::ptr::null(),
                    )
                };
                if !surf.is_null() {
                    st.window_surface = surf as usize;
                    let is_current_here =
                        CURRENT_CGL_CONTEXT.with(|c| c.get() == ctx as usize);
                    if is_current_here && egl_ctx != 0 {
                        unsafe {
                            let _ = (egl.egl_bind_api)(EGL_OPENGL_API);
                            if (egl.egl_make_current)(
                                egl.display,
                                surf,
                                surf,
                                egl_ctx as *mut c_void,
                            ) == EGL_TRUE
                            {
                                let eff =
                                    effective_egl_swap_interval(egl.is_wayland, st.swap_interval);
                                let _ = (egl.egl_swap_interval)(egl.display, eff);
                                CURRENT_EGL_BOUND
                                    .with(|b| b.set((egl_ctx, surf as usize, eff)));
                            }
                        }
                    }
                }
            }
        }
    }
    0
}

pub fn cgl_update_view_rect(ctx: *mut c_void, x: i32, y: i32, w: u32, h: u32) -> c_int {
    let Some(obj) = (unsafe { as_cgl_ctx(ctx) }) else {
        return K_CGL_BAD_CONTEXT;
    };
    let cw = w.max(1);
    let ch = h.max(1);
    let (child_xwin, win_id, unchanged) = {
        let mut st = obj.state.lock().unwrap();
        let next_rect = (x, y, cw, ch);
        let unchanged = st.rect == next_rect && st.backing_size == (cw as c_int, ch as c_int);
        st.rect = next_rect;
        st.backing_size = (cw as c_int, ch as c_int);
        (st.child_xwin, st.win_id, unchanged)
    };
    if !unchanged && child_xwin != 0 && win_id != 0 {
        x11_backend::update_gl_child_window(child_xwin, win_id, x, y, cw, ch);
    }
    0
}

pub fn cgl_clear_drawable(ctx: *mut c_void) -> c_int {
    let Some(obj) = (unsafe { as_cgl_ctx(ctx) }) else {
        return K_CGL_BAD_CONTEXT;
    };
    let _surf_guard = obj.surface_op_lock.lock().unwrap();
    let (window_surface, offscreen_surface, egl_ctx, child_xwin, swap_interval) = {
        let mut st = obj.state.lock().unwrap();
        let res = (
            st.window_surface,
            st.offscreen_surface,
            st.egl_ctx,
            st.child_xwin,
            st.swap_interval,
        );
        st.window_surface = 0;
        st.child_xwin = 0;
        st.win_id = 0;
        st.mapped = false;
        st.has_flushed = false;
        res
    };
    if let Some(egl) = egl_api() {
        if window_surface != 0 {
            unsafe {
                if egl_ctx != 0 && (egl.egl_get_current_context)() == egl_ctx as *mut c_void {
                    let _ = (egl.egl_bind_api)(EGL_OPENGL_API);
                    if (egl.egl_make_current)(
                        egl.display,
                        offscreen_surface as *mut c_void,
                        offscreen_surface as *mut c_void,
                        egl_ctx as *mut c_void,
                    ) == EGL_TRUE
                    {
                        let eff = effective_egl_swap_interval(egl.is_wayland, swap_interval);
                        CURRENT_EGL_BOUND.with(|b| b.set((egl_ctx, offscreen_surface, eff)));
                    } else {
                        CURRENT_EGL_BOUND.with(|b| b.set((0, 0, -1)));
                    }
                }
                let _ = (egl.egl_destroy_surface)(egl.display, window_surface as *mut c_void);
            }
        }
    }
    if child_xwin != 0 {
        x11_backend::destroy_gl_child_window(child_xwin);
    }
    0
}

pub fn cgl_set_view_hidden(ctx: *mut c_void, hidden: bool) -> c_int {
    let Some(obj) = (unsafe { as_cgl_ctx(ctx) }) else {
        return K_CGL_BAD_CONTEXT;
    };
    let mut map_action: Option<(u64, bool)> = None;
    {
        let mut st = obj.state.lock().unwrap();
        st.hidden = hidden;
        if st.child_xwin != 0 {
            if hidden && st.mapped {
                st.mapped = false;
                map_action = Some((st.child_xwin, false));
            } else if !hidden && !st.mapped && st.has_flushed {
                st.mapped = true;
                map_action = Some((st.child_xwin, true));
            }
        }
    }
    if let Some((child_xwin, should_map)) = map_action {
        if should_map {
            x11_backend::map_gl_child_window(child_xwin);
        } else {
            x11_backend::unmap_gl_child_window(child_xwin);
        }
    }
    0
}

fn maybe_trace_gl_fps(win_id: u64, w: u32, h: u32) {
    if !cached_trace_gl_fps() || win_id == 0 {
        return;
    }
    static FPS_STATE: Mutex<Option<HashMap<u64, (u32, std::time::Instant)>>> = Mutex::new(None);
    let now = std::time::Instant::now();
    let mut g = FPS_STATE.lock().unwrap();
    let m = g.get_or_insert_with(HashMap::new);
    let entry = m.entry(win_id).or_insert((0, now));
    entry.0 += 1;
    let elapsed = now.duration_since(entry.1).as_secs_f64();
    if elapsed >= 2.0 {
        eprintln!(
            "[macrun-gl-fps] win={win_id} {w}x{h}: {:.1} FPS ({} frames in {:.2}s)",
            entry.0 as f64 / elapsed,
            entry.0,
            elapsed
        );
        entry.0 = 0;
        entry.1 = now;
    }
}

fn maybe_dump_gl_frame(win_id: u64, w: u32, h: u32) {
    maybe_trace_gl_fps(win_id, w, h);
    let Some(dump_dir) = cached_dump_frames_dir() else {
        return;
    };
    if win_id == 0 || w == 0 || h == 0 {
        return;
    }
    let dump_after = cached_dump_gl_after();
    static GL_DUMP_COUNTS: Mutex<Option<HashMap<u64, (u32, u32)>>> = Mutex::new(None);
    let count = {
        let mut g = GL_DUMP_COUNTS.lock().unwrap();
        let m = g.get_or_insert_with(HashMap::new);
        let entry = m.entry(win_id).or_insert((0, 0));
        entry.0 = entry.0.saturating_add(1);
        if entry.0 <= dump_after || entry.1 >= 8 {
            return;
        }
        entry.1 += 1;
        entry.1
    };
    let Some(read_pixels_addr) = fast_gl_read_pixels() else {
        return;
    };
    type FnGlReadPixels = unsafe extern "C" fn(c_int, c_int, c_int, c_int, u32, u32, *mut c_void);
    let gl_read_pixels: FnGlReadPixels = unsafe { core::mem::transmute(read_pixels_addr) };
    const GL_RGBA: u32 = 0x1908;
    const GL_UNSIGNED_BYTE: u32 = 0x1401;
    let w_us = w as usize;
    let h_us = h as usize;
    let mut rgba = vec![0u8; w_us.saturating_mul(h_us).saturating_mul(4)];
    unsafe {
        gl_read_pixels(
            0,
            0,
            w as c_int,
            h as c_int,
            GL_RGBA,
            GL_UNSIGNED_BYTE,
            rgba.as_mut_ptr() as *mut c_void,
        );
    }
    let _ = std::fs::create_dir_all(&dump_dir);
    let mut ppm = Vec::with_capacity(w_us * h_us * 3 + 32);
    let header = format!("P6\n{w} {h}\n255\n");
    ppm.extend_from_slice(header.as_bytes());
    for y in (0..h_us).rev() {
        let row = y * w_us * 4;
        for x in 0..w_us {
            let p = row + x * 4;
            ppm.push(rgba[p]);
            ppm.push(rgba[p + 1]);
            ppm.push(rgba[p + 2]);
        }
    }
    let out_path = std::path::Path::new(&dump_dir).join(format!("gl_win_{win_id}_frame_{count}.ppm"));
    let _ = std::fs::write(out_path, ppm);
}

pub extern "C" fn cgl_flush_drawable(ctx: *mut c_void) -> c_int {
    let Some(obj) = (unsafe { as_cgl_ctx(ctx) }) else {
        return 0;
    };
    let egl_opt = egl_api();
    let is_wayland = egl_opt.is_some_and(|e| e.is_wayland);
    let (window_surface, swap_interval, prev_swap) = {
        let _surf_guard = obj.surface_op_lock.lock().unwrap();
        let (
            skip_wayland_window_swap,
            map_child,
            window_surface,
            offscreen_surface,
            egl_ctx,
            win_id,
            w,
            h,
            swap_interval,
            prev_swap,
        ) = {
            let mut st = obj.state.lock().unwrap();
            let skip = is_wayland
                && st.window_surface != 0
                && (st.hidden
                    || (st.win_id != 0 && !x11_backend::is_window_visible_and_configured(st.win_id)));
            st.has_flushed = true;
            let mut map_child = 0;
            if !skip && st.child_xwin != 0 && !st.hidden && !st.mapped {
                st.mapped = true;
                map_child = st.child_xwin;
            }
            (
                skip,
                map_child,
                st.window_surface,
                st.offscreen_surface,
                st.egl_ctx,
                st.win_id,
                st.rect.2,
                st.rect.3,
                st.swap_interval,
                st.last_swap,
            )
        };
        if skip_wayland_window_swap {
            if egl_ctx != 0 && CURRENT_EGL_BOUND.with(|b| b.get().0 == egl_ctx) {
                if let Some(gl_flush) = fast_gl_flush() {
                    unsafe { gl_flush() };
                }
            }
        } else {
            if map_child != 0 {
                x11_backend::map_gl_child_window(map_child);
            }
            let active_surface = if window_surface != 0 {
                window_surface
            } else {
                offscreen_surface
            };
            if active_surface != 0 {
                if let Some(egl) = egl_opt {
                    let need_trace = (cached_trace_gl_fps() || cached_dump_frames_dir().is_some())
                        && window_surface != 0
                        && egl_ctx != 0;
                    let bound_here = CURRENT_EGL_BOUND.with(|b| b.get().0 == egl_ctx);
                    if need_trace
                        && bound_here
                        && unsafe { (egl.egl_get_current_context)() } == egl_ctx as *mut c_void
                    {
                        maybe_dump_gl_frame(win_id, w, h);
                    }
                    unsafe {
                        if !bound_here {
                            let _ = (egl.egl_bind_api)(EGL_OPENGL_API);
                        }
                        let _ = (egl.egl_swap_buffers)(egl.display, active_surface as *mut c_void);
                    }
                }
            }
        }
        (window_surface, swap_interval, prev_swap)
    };
    if is_wayland && window_surface != 0 {
        if let Some(period) = wayland_swap_pace_duration(swap_interval, cached_wayland_refresh_hz())
        {
            if let Some(prev) = prev_swap {
                let elapsed = std::time::Instant::now().saturating_duration_since(prev);
                if elapsed < period {
                    std::thread::sleep(period - elapsed);
                }
            }
            obj.state.lock().unwrap().last_swap = Some(std::time::Instant::now());
        }
    }
    0
}

pub extern "C" fn cgl_get_parameter(
    ctx: *mut c_void,
    pname: c_int,
    params: *mut c_int,
) -> c_int {
    if params.is_null() {
        return 0;
    }
    let Some(obj) = (unsafe { as_cgl_ctx(ctx) }) else {
        unsafe { *params = 0 };
        return 0;
    };
    let st = obj.state.lock().unwrap();
    match pname {
        222 /* kCGLCPSwapInterval */ => unsafe { *params = st.swap_interval },
        236 /* kCGLCPSurfaceOpacity */ => unsafe { *params = st.surface_opacity },
        304 /* kCGLCPSurfaceBackingSize */ => unsafe {
            *params = st.backing_size.0;
            *params.add(1) = st.backing_size.1;
        },
        _ => unsafe { *params = 0 },
    }
    0
}

pub extern "C" fn cgl_set_parameter(
    ctx: *mut c_void,
    pname: c_int,
    params: *const c_int,
) -> c_int {
    if params.is_null() {
        return 0;
    }
    let Some(obj) = (unsafe { as_cgl_ctx(ctx) }) else {
        return 0;
    };
    let mut swap_to_apply: Option<(usize, c_int)> = None;
    {
        let mut st = obj.state.lock().unwrap();
        match pname {
            222 /* kCGLCPSwapInterval */ => {
                let v = unsafe { *params };
                st.swap_interval = v;
                if st.egl_ctx != 0 {
                    swap_to_apply = Some((st.egl_ctx, v));
                }
            }
            236 /* kCGLCPSurfaceOpacity */ => {
                st.surface_opacity = unsafe { *params };
            }
            304 /* kCGLCPSurfaceBackingSize */ => {
                let w = unsafe { *params };
                let h = unsafe { *params.add(1) };
                st.backing_size = (w, h);
            }
            _ => {}
        }
    }
    if let Some((egl_ctx, interval)) = swap_to_apply {
        if let Some(egl) = egl_api() {
            let eff = effective_egl_swap_interval(egl.is_wayland, interval);
            unsafe {
                if (egl.egl_get_current_context)() == egl_ctx as *mut c_void {
                    let _ = (egl.egl_swap_interval)(egl.display, eff);
                    CURRENT_EGL_BOUND.with(|b| {
                        let cur = b.get();
                        if cur.0 == egl_ctx {
                            b.set((cur.0, cur.1, eff));
                        }
                    });
                }
            }
        }
    }
    0
}

pub extern "C" fn cgl_get_virtual_screen(ctx: *mut c_void, screen: *mut c_int) -> c_int {
    if !screen.is_null() {
        let s = unsafe { as_cgl_ctx(ctx) }
            .map(|o| o.virtual_screen.load(Ordering::Relaxed) as c_int)
            .unwrap_or(0);
        unsafe { *screen = s };
    }
    0
}

pub extern "C" fn cgl_set_virtual_screen(ctx: *mut c_void, screen: c_int) -> c_int {
    if let Some(o) = unsafe { as_cgl_ctx(ctx) } {
        o.virtual_screen.store(screen as u32, Ordering::Relaxed);
    }
    0
}

pub extern "C" fn cgl_tex_image_iosurface_2d(
    _ctx: *mut c_void,
    target: u32,
    internal_format: u32,
    width: c_int,
    height: c_int,
    format: u32,
    type_: u32,
    io_surface: *mut c_void,
    plane: u32,
) -> c_int {
    if io_surface.is_null() || width <= 0 || height <= 0 || !has_current_real_egl_context() {
        return 0;
    }
    let base_addr = coregraphics::io_surface_get_base_addr_of_plane(io_surface, plane as usize);
    if base_addr.is_null() {
        return 0;
    }
    let bpr = coregraphics::io_surface_get_bpr_of_plane(io_surface, plane as usize);
    let bpe = coregraphics::io_surface_get_bytes_per_element(io_surface).max(1);
    let row_len = if bpr > 0 { (bpr / bpe) as c_int } else { 0 };

    let Some(pixel_store_addr) = fast_gl_pixel_storei() else {
        return 0;
    };
    let Some(tex_image_addr) = fast_gl_tex_image_2d() else {
        return 0;
    };

    type FnGlPixelStorei = unsafe extern "C" fn(u32, c_int);
    type FnGlTexImage2D =
        unsafe extern "C" fn(u32, c_int, c_int, c_int, c_int, c_int, u32, u32, *const c_void);
    type FnGlTexSubImage2D =
        unsafe extern "C" fn(u32, c_int, c_int, c_int, c_int, c_int, u32, u32, *const c_void);
    let gl_pixel_storei: FnGlPixelStorei = unsafe { core::mem::transmute(pixel_store_addr) };
    let gl_tex_image_2d: FnGlTexImage2D = unsafe { core::mem::transmute(tex_image_addr) };

    const GL_UNPACK_ROW_LENGTH: u32 = 0x0CF2;
    const GL_TEXTURE_2D: u32 = 0x0DE1;
    const GL_TEXTURE_BINDING_2D: u32 = 0x8069;
    const GL_TEXTURE_RECTANGLE: u32 = 0x84F5;
    const GL_TEXTURE_BINDING_RECTANGLE: u32 = 0x84F6;

    let mut prev_row_len: c_int = 0;
    let mut bound_tex: u32 = 0;
    let binding_pname = match target {
        GL_TEXTURE_2D => Some(GL_TEXTURE_BINDING_2D),
        GL_TEXTURE_RECTANGLE => Some(GL_TEXTURE_BINDING_RECTANGLE),
        _ => None,
    };
    if let Some(get_int_addr) = fast_gl_get_integerv() {
        type FnGlGetIntegerv = unsafe extern "C" fn(u32, *mut c_int);
        let gl_get_integerv_host: FnGlGetIntegerv = unsafe { core::mem::transmute(get_int_addr) };
        unsafe { gl_get_integerv_host(GL_UNPACK_ROW_LENGTH, &raw mut prev_row_len) };
        if let Some(pname) = binding_pname {
            let mut tex_i: c_int = 0;
            unsafe { gl_get_integerv_host(pname, &raw mut tex_i) };
            bound_tex = tex_i.max(0) as u32;
        }
    }

    let egl_ctx_addr = CURRENT_EGL_BOUND.with(|b| b.get().0);
    let use_sub = bound_tex != 0
        && egl_ctx_addr != 0
        && fast_gl_tex_sub_image_2d().is_some()
        && IOSURFACE_TEX_STORAGE
            .lock()
            .unwrap()
            .get(&(egl_ctx_addr, target, bound_tex))
            == Some(&(width, height, internal_format));

    unsafe {
        if row_len > 0 {
            gl_pixel_storei(GL_UNPACK_ROW_LENGTH, row_len);
        }
        if use_sub {
            let gl_tex_sub_image_2d: FnGlTexSubImage2D =
                core::mem::transmute(fast_gl_tex_sub_image_2d().unwrap());
            gl_tex_sub_image_2d(
                target,
                0,
                0,
                0,
                width,
                height,
                format,
                type_,
                base_addr as *const c_void,
            );
        } else {
            gl_tex_image_2d(
                target,
                0,
                internal_format as c_int,
                width,
                height,
                0,
                format,
                type_,
                base_addr as *const c_void,
            );
            if bound_tex != 0 && egl_ctx_addr != 0 {
                let mut map = IOSURFACE_TEX_STORAGE.lock().unwrap();
                if map.len() >= 256 && !map.contains_key(&(egl_ctx_addr, target, bound_tex)) {
                    map.clear();
                }
                map.insert((egl_ctx_addr, target, bound_tex), (width, height, internal_format));
            }
        }
        if row_len > 0 {
            gl_pixel_storei(GL_UNPACK_ROW_LENGTH, prev_row_len);
        }
    }
    0
}

pub extern "C" fn cgl_ok_ctx(_ctx: *mut c_void) -> c_int {
    0
}

pub extern "C" fn gl_get_integerv(pname: u32, data: *mut c_int) {
    if data.is_null() {
        return;
    }
    if has_current_real_egl_context() {
        if let Some(addr) = fast_gl_get_integerv() {
            type FnGlGetIntegerv = unsafe extern "C" fn(u32, *mut c_int);
            let f: FnGlGetIntegerv = unsafe { core::mem::transmute(addr) };
            unsafe { f(pname, data) };
            return;
        }
    }
    let val = match pname {
        0x0D33 /* GL_MAX_TEXTURE_SIZE */ => 4096,
        0x0D3A /* GL_MAX_VIEWPORT_DIMS */ => {
            unsafe {
                *data = 4096;
                *data.add(1) = 4096;
            }
            return;
        }
        0x84E8 /* GL_MAX_RENDERBUFFER_SIZE */ => 4096,
        _ => 0,
    };
    unsafe { *data = val };
}

pub extern "C" fn gl_get_string(name: u32) -> *const c_char {
    if has_current_real_egl_context() {
        if let Some(addr) = fast_gl_get_string() {
            type FnGlGetString = unsafe extern "C" fn(u32) -> *const c_char;
            let f: FnGlGetString = unsafe { core::mem::transmute(addr) };
            let ptr = unsafe { f(name) };
            if !ptr.is_null() {
                return ptr;
            }
        }
    }
    match name {
        0x1F00 /* GL_VENDOR */ => c"macrun".as_ptr(),
        0x1F01 /* GL_RENDERER */ => c"macrun OpenGL Bridge".as_ptr(),
        0x1F02 /* GL_VERSION */ => c"2.1 macrun".as_ptr(),
        0x1F03 /* GL_EXTENSIONS */ => c"".as_ptr(),
        _ => c"".as_ptr(),
    }
}

pub extern "C" fn gl_load_identity() {
    static P: OnceLock<Option<usize>> = OnceLock::new();
    if has_current_real_egl_context() {
        if let Some(addr) = *P.get_or_init(|| resolve_gl_proc("glLoadIdentity")) {
            type Fn = unsafe extern "C" fn();
            let f: Fn = unsafe { core::mem::transmute(addr) };
            unsafe { f() };
        }
    }
}

pub extern "C" fn gl_load_matrixf(m: *const f32) {
    static P: OnceLock<Option<usize>> = OnceLock::new();
    if has_current_real_egl_context() {
        if let Some(addr) = *P.get_or_init(|| resolve_gl_proc("glLoadMatrixf")) {
            type Fn = unsafe extern "C" fn(*const f32);
            let f: Fn = unsafe { core::mem::transmute(addr) };
            unsafe { f(m) };
        }
    }
}

pub extern "C" fn gl_matrix_mode(mode: u32) {
    static P: OnceLock<Option<usize>> = OnceLock::new();
    if has_current_real_egl_context() {
        if let Some(addr) = *P.get_or_init(|| resolve_gl_proc("glMatrixMode")) {
            type Fn = unsafe extern "C" fn(u32);
            let f: Fn = unsafe { core::mem::transmute(addr) };
            unsafe { f(mode) };
        }
    }
}

pub extern "C" fn gl_ortho(l: f64, r: f64, b: f64, t: f64, n: f64, f_far: f64) {
    static P: OnceLock<Option<usize>> = OnceLock::new();
    if has_current_real_egl_context() {
        if let Some(addr) = *P.get_or_init(|| resolve_gl_proc("glOrtho")) {
            type Fn = unsafe extern "C" fn(f64, f64, f64, f64, f64, f64);
            let f: Fn = unsafe { core::mem::transmute(addr) };
            unsafe { f(l, r, b, t, n, f_far) };
        }
    }
}

pub extern "C" fn gl_noop_void() {}
pub extern "C" fn cgl_destroy_pixel_format(pix: *mut c_void) -> c_int {
    cgl_release_pixel_format(pix);
    0
}

pub extern "C" fn cgl_lock_context(ctx: *mut c_void) -> c_int {
    let Some(obj) = (unsafe { as_cgl_ctx(ctx) }) else {
        return K_CGL_BAD_CONTEXT;
    };
    let me = std::thread::current().id();
    let mut guard = obj.lock_state.lock().unwrap_or_else(|e| e.into_inner());
    loop {
        match *guard {
            (None, _) => {
                *guard = (Some(me), 1);
                return 0;
            }
            (Some(owner), count) if owner == me => {
                *guard = (Some(me), count + 1);
                return 0;
            }
            _ => {
                guard = obj.lock_cv.wait(guard).unwrap_or_else(|e| e.into_inner());
            }
        }
    }
}

pub extern "C" fn cgl_unlock_context(ctx: *mut c_void) -> c_int {
    let Some(obj) = (unsafe { as_cgl_ctx(ctx) }) else {
        return K_CGL_BAD_CONTEXT;
    };
    let me = std::thread::current().id();
    let mut guard = obj.lock_state.lock().unwrap_or_else(|e| e.into_inner());
    if guard.0 == Some(me) && guard.1 > 0 {
        guard.1 -= 1;
        if guard.1 == 0 {
            guard.0 = None;
            obj.lock_cv.notify_one();
        }
    }
    0
}

unsafe fn as_cgl_renderer_info<'a>(ptr: *mut c_void) -> Option<&'a CglRendererInfoObj> {
    if !is_valid_ptr(ptr) {
        return None;
    }
    let obj = unsafe { &*(ptr as *const CglRendererInfoObj) };
    if obj.magic == K_CGL_RENDERER_INFO_MAGIC {
        Some(obj)
    } else {
        None
    }
}

pub extern "C" fn cgl_query_renderer_info(
    display_mask: u32,
    rend: *mut *mut c_void,
    nrend: *mut c_int,
) -> c_int {
    if rend.is_null() || nrend.is_null() {
        return K_CGL_BAD_ADDRESS;
    }
    let info = Box::into_raw(Box::new(CglRendererInfoObj {
        magic: K_CGL_RENDERER_INFO_MAGIC,
        display_mask: if display_mask != 0 { display_mask } else { 1 },
    }));
    unsafe {
        *rend = info as *mut c_void;
        *nrend = 1;
    }
    0
}

pub extern "C" fn cgl_destroy_renderer_info(rend: *mut c_void) -> c_int {
    if (unsafe { as_cgl_renderer_info(rend) }).is_none() {
        return K_CGL_BAD_ADDRESS;
    }
    unsafe {
        drop(Box::from_raw(rend as *mut CglRendererInfoObj));
    }
    0
}

pub extern "C" fn cgl_describe_renderer(
    rend: *mut c_void,
    _rend_num: c_int,
    prop: c_int,
    value: *mut c_int,
) -> c_int {
    if value.is_null() {
        return K_CGL_BAD_ADDRESS;
    }
    let Some(obj) = (unsafe { as_cgl_renderer_info(rend) }) else {
        return K_CGL_BAD_ADDRESS;
    };
    let v: c_int = match prop {
        53 => 1,                        // kCGLRPOffScreen
        70 => 0x0002_4400,              // kCGLRPRendererID
        73 => 1,                        // kCGLRPAccelerated
        76 => 1,                        // kCGLRPBackingStore
        80 => 1,                        // kCGLRPWindow
        83 => 1,                        // kCGLRPCompliant
        84 => obj.display_mask as c_int,// kCGLRPDisplayMask
        100 => 0x7,                     // kCGLRPBufferModes
        103 => 0x0006_0000,             // kCGLRPColorModes
        105 => 0x0000_0080,             // kCGLRPDepthModes
        106 => 0x0000_0008,             // kCGLRPStencilModes
        108 => 1,                       // kCGLRPMaxSampleBuffers
        109 => 8,                       // kCGLRPMaxSamples
        110 => 1,                       // kCGLRPSampleModes
        111 => 1,                       // kCGLRPSampleAlpha
        120 | 121 => ((cached_host_vram_mb() as u64) * 1024 * 1024).min(i32::MAX as u64) as c_int, // kCGLRPVideoMemory / kCGLRPTextureMemory
        122 | 123 => 1,                 // kCGLRPGPUVertProcCapable / kCGLRPGPUFragProcCapable
        128 => 1,                       // kCGLRPRendererCount
        129 => 1,                       // kCGLRPOnline
        130 => 1,                       // kCGLRPAcceleratedCompute
        131 | 132 => cached_host_vram_mb(), // kCGLRPVideoMemoryMegabytes / kCGLRPTextureMemoryMegabytes
        133 => 4,                       // kCGLRPMajorGLVersion
        _ => 0,
    };
    unsafe { *value = v };
    0
}

pub extern "C" fn gl_noop_u32(_a: u32) {}
pub extern "C" fn gl_noop_ptr(_p: *const f32) {}

pub fn register_symbols(s: &mut HashMap<&'static str, usize>) {
    macro_rules! reg {
        ($name:expr, $ptr:expr) => {
            s.insert($name, $ptr as *const () as usize);
        };
    }

    reg!("_CGLChoosePixelFormat", cgl_choose_pixel_format);
    reg!("_CGLDescribePixelFormat", cgl_describe_pixel_format);
    reg!("_CGLRetainPixelFormat", cgl_retain_pixel_format);
    reg!("_CGLReleasePixelFormat", cgl_release_pixel_format);
    reg!("_CGLDestroyPixelFormat", cgl_destroy_pixel_format);
    reg!("_CGLCreateContext", cgl_create_context);
    reg!("_CGLDestroyContext", cgl_destroy_context);
    reg!("_CGLRetainContext", cgl_retain_context);
    reg!("_CGLReleaseContext", cgl_release_context);
    reg!("_CGLGetContextRetainCount", cgl_get_context_retain_count);
    reg!("_CGLSetCurrentContext", cgl_set_current_context);
    reg!("_CGLGetCurrentContext", cgl_get_current_context);
    reg!("_CGLGetPixelFormat", cgl_get_pixel_format);
    reg!("_CGLGetParameter", cgl_get_parameter);
    reg!("_CGLSetParameter", cgl_set_parameter);
    reg!("_CGLGetVirtualScreen", cgl_get_virtual_screen);
    reg!("_CGLSetVirtualScreen", cgl_set_virtual_screen);
    reg!("_CGLTexImageIOSurface2D", cgl_tex_image_iosurface_2d);
    reg!("_CGLFlushDrawable", cgl_flush_drawable);
    reg!("_CGLUpdateContext", cgl_ok_ctx);
    reg!("_CGLLockContext", cgl_lock_context);
    reg!("_CGLUnlockContext", cgl_unlock_context);
    reg!("_CGLQueryRendererInfo", cgl_query_renderer_info);
    reg!("_CGLDescribeRenderer", cgl_describe_renderer);
    reg!("_CGLDestroyRendererInfo", cgl_destroy_renderer_info);

    reg!("_glGetIntegerv", gl_get_integerv);
    reg!("_glGetString", gl_get_string);
    reg!("_glLoadIdentity", gl_load_identity);
    reg!("_glLoadMatrixf", gl_load_matrixf);
    reg!("_glMatrixMode", gl_matrix_mode);
    reg!("_glOrtho", gl_ortho);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CStr;

    #[test]
    fn cgl_context_and_gl_strings_lifecycle() {
        // Without a current context, gl_get_string falls back cleanly.
        assert_eq!(cgl_set_current_context(core::ptr::null_mut()), 0);
        let fallback_ver = unsafe { CStr::from_ptr(gl_get_string(0x1F02)) }
            .to_str()
            .unwrap();
        assert_eq!(fallback_ver, "2.1 macrun");

        let attribs = [
            73, // kCGLPFAAccelerated (boolean)
            5,  // kCGLPFADoubleBuffer (boolean)
            8, 24, // kCGLPFAColorSize
            11, 8, // kCGLPFAAlphaSize
            12, 24, // kCGLPFADepthSize
            13, 8, // kCGLPFAStencilSize
            99, 0x3200, // kCGLPFAOpenGLProfile = 3.2 Core
            0,
        ];
        let mut pix = core::ptr::null_mut();
        let mut npix = 0i32;
        assert_eq!(
            cgl_choose_pixel_format(attribs.as_ptr(), &raw mut pix, &raw mut npix),
            0
        );
        assert!(!pix.is_null());
        assert_eq!(npix, 1);

        let mut val = 0i32;
        assert_eq!(cgl_describe_pixel_format(pix, 0, 70, &raw mut val), 0);
        assert_eq!(val, 0x0002_0400);
        assert_eq!(cgl_describe_pixel_format(pix, 0, 128, &raw mut val), 0);
        assert_eq!(val, 1);
        assert_eq!(cgl_describe_pixel_format(pix, 0, 84, &raw mut val), 0);
        assert_eq!(val, 1);
        assert_eq!(cgl_describe_pixel_format(pix, 0, 99, &raw mut val), 0);
        assert_eq!(val, 0x3200);

        let mut ctx = core::ptr::null_mut();
        assert_eq!(cgl_create_context(pix, core::ptr::null_mut(), &raw mut ctx), 0);
        assert!(!ctx.is_null());
        assert_eq!(cgl_get_pixel_format(ctx), pix);
        assert_eq!(cgl_get_context_retain_count(ctx), 1);

        assert_eq!(cgl_retain_context(ctx), ctx);
        assert_eq!(cgl_get_context_retain_count(ctx), 2);
        cgl_release_context(ctx);
        assert_eq!(cgl_get_context_retain_count(ctx), 1);

        assert_eq!(cgl_set_current_context(ctx), 0);
        assert_eq!(cgl_get_current_context(), ctx);

        let ver = unsafe { CStr::from_ptr(gl_get_string(0x1F02)) }
            .to_str()
            .unwrap();
        assert!(!ver.is_empty());

        let swap_interval = 0i32;
        assert_eq!(cgl_set_parameter(ctx, 222, &swap_interval), 0);
        let mut read_swap = -1i32;
        assert_eq!(cgl_get_parameter(ctx, 222, &raw mut read_swap), 0);
        assert_eq!(read_swap, 0);

        let bsize = [640i32, 480i32];
        assert_eq!(cgl_set_parameter(ctx, 304, bsize.as_ptr()), 0);
        let mut read_bsize = [0i32; 2];
        assert_eq!(cgl_get_parameter(ctx, 304, read_bsize.as_mut_ptr()), 0);
        assert_eq!(read_bsize, [640, 480]);

        assert_eq!(cgl_destroy_context(ctx), 0);
        assert!(cgl_get_current_context().is_null());
        cgl_release_pixel_format(pix);
    }

    #[test]
    fn cgl_shared_context_view_lifecycle_and_resolve_gl_proc() {
        let attribs = [
            1,  // AllRenderers (bool)
            73, // Accelerated (bool)
            5,  // DoubleBuffer (bool)
            96, // AllowOfflineRenderers (bool)
            8, 32, // ColorSize
            11, 8, // AlphaSize
            12, 24, // DepthSize
            13, 8, // StencilSize
            99, 0x4100, // 4.1 Core
            0,
        ];
        let mut pix = core::ptr::null_mut();
        let mut npix = 0i32;
        assert_eq!(
            cgl_choose_pixel_format(attribs.as_ptr(), &raw mut pix, &raw mut npix),
            0
        );
        assert!(!pix.is_null());
        assert_eq!(cgl_retain_pixel_format(pix), pix);

        let mut ctx1 = core::ptr::null_mut();
        assert_eq!(
            cgl_create_context(pix, core::ptr::null_mut(), &raw mut ctx1),
            0
        );
        let mut ctx2 = core::ptr::null_mut();
        assert_eq!(cgl_create_context(pix, ctx1, &raw mut ctx2), 0);
        assert!(!ctx1.is_null());
        assert!(!ctx2.is_null());

        assert_eq!(cgl_set_current_context(ctx2), 0);
        assert_eq!(cgl_set_view_window(ctx2, 0, 0, 0, 320, 240), 0);
        assert_eq!(cgl_update_view_rect(ctx2, 10, 20, 320, 240), 0);
        assert_eq!(cgl_set_view_hidden(ctx2, true), 0);
        assert_eq!(cgl_set_view_hidden(ctx2, false), 0);
        assert_eq!(cgl_flush_drawable(ctx2), 0);
        assert_eq!(cgl_clear_drawable(ctx2), 0);

        let surf = coregraphics::io_surface_create(core::ptr::null());
        assert!(!surf.is_null());
        assert_eq!(
            cgl_tex_image_iosurface_2d(ctx2, 0x0DE1, 0x1908, 4, 4, 0x80E1, 0x1401, surf, 0),
            0
        );
        coregraphics::release_iosurface_if_valid(surf);

        // Repeat bind hits fast path cleanly; resolve_gl_proc returns stable cached address.
        assert_eq!(cgl_set_current_context(ctx2), 0);
        assert_eq!(cgl_set_current_context(ctx2), 0);
        assert_eq!(cgl_get_current_context(), ctx2);
        let p1 = resolve_gl_proc("_glGetString");
        let p2 = resolve_gl_proc("glGetString");
        assert_eq!(p1, p2);

        assert_eq!(cgl_set_current_context(core::ptr::null_mut()), 0);
        assert_eq!(cgl_set_current_context(core::ptr::null_mut()), 0);
        assert!(cgl_get_current_context().is_null());
        assert_eq!(cgl_destroy_context(ctx2), 0);
        assert_eq!(cgl_destroy_context(ctx1), 0);
        cgl_release_pixel_format(pix);
        cgl_release_pixel_format(pix);
    }

    #[test]
    fn cgl_renderer_info_and_recursive_context_lock() {
        let mut rend = core::ptr::null_mut();
        let mut nrend = 0i32;
        assert_eq!(cgl_query_renderer_info(0x3, &raw mut rend, &raw mut nrend), 0);
        assert!(!rend.is_null());
        assert_eq!(nrend, 1);

        let mut val = 0i32;
        assert_eq!(cgl_describe_renderer(rend, 0, 133, &raw mut val), 0);
        assert_eq!(val, 4); // kCGLRPMajorGLVersion
        assert_eq!(cgl_describe_renderer(rend, 0, 73, &raw mut val), 0);
        assert_eq!(val, 1); // kCGLRPAccelerated
        assert_eq!(cgl_describe_renderer(rend, 0, 84, &raw mut val), 0);
        assert_eq!(val, 0x3); // kCGLRPDisplayMask
        assert_eq!(cgl_describe_renderer(rend, 0, 128, &raw mut val), 0);
        assert_eq!(val, 1); // kCGLRPRendererCount
        assert_eq!(cgl_describe_renderer(rend, 0, 131, &raw mut val), 0);
        assert_eq!(val, cached_host_vram_mb());
        assert!(val >= 512);
        assert_eq!(cgl_destroy_renderer_info(rend), 0);

        let attribs = [99, 0x4100, 0];
        let mut pix = core::ptr::null_mut();
        let mut npix = 0i32;
        assert_eq!(cgl_choose_pixel_format(attribs.as_ptr(), &raw mut pix, &raw mut npix), 0);
        let mut ctx = core::ptr::null_mut();
        assert_eq!(cgl_create_context(pix, core::ptr::null_mut(), &raw mut ctx), 0);
        // Same-thread recursive locking must not deadlock.
        assert_eq!(cgl_lock_context(ctx), 0);
        assert_eq!(cgl_lock_context(ctx), 0);
        assert_eq!(cgl_unlock_context(ctx), 0);
        assert_eq!(cgl_unlock_context(ctx), 0);
        assert_eq!(cgl_destroy_context(ctx), 0);
        cgl_release_pixel_format(pix);
    }

    #[test]
    fn wayland_effective_swap_interval_and_pacing() {
        assert_eq!(effective_egl_swap_interval(true, 1), 0);
        assert_eq!(effective_egl_swap_interval(true, 2), 0);
        assert_eq!(effective_egl_swap_interval(true, 0), 0);
        assert_eq!(effective_egl_swap_interval(false, 1), 1);
        assert_eq!(effective_egl_swap_interval(false, 0), 0);

        assert!(wayland_swap_pace_duration(0, 165.0).is_none());
        assert!(wayland_swap_pace_duration(-1, 60.0).is_none());

        let d165 = wayland_swap_pace_duration(1, 165.0).unwrap();
        assert!(
            (std::time::Duration::from_millis(5)..=std::time::Duration::from_millis(7))
                .contains(&d165),
            "unexpected 165Hz period: {d165:?}"
        );

        let d60 = wayland_swap_pace_duration(1, 60.0).unwrap();
        assert!(
            (std::time::Duration::from_millis(15)..=std::time::Duration::from_millis(18))
                .contains(&d60),
            "unexpected 60Hz period: {d60:?}"
        );

        assert_eq!(
            wayland_swap_pace_duration(10, 60.0).unwrap(),
            std::time::Duration::from_millis(50)
        );

        let d_nan = wayland_swap_pace_duration(1, f64::NAN).unwrap();
        assert!(
            (std::time::Duration::from_millis(15)..=std::time::Duration::from_millis(18))
                .contains(&d_nan),
            "unexpected NaN fallback period: {d_nan:?}"
        );
    }

    #[test]
    fn cgl_clear_drawable_and_flush_do_not_deadlock_on_zero_window() {
        let attribs = [99, 0x4100, 0];
        let mut pix = core::ptr::null_mut();
        let mut npix = 0i32;
        assert_eq!(
            cgl_choose_pixel_format(attribs.as_ptr(), &raw mut pix, &raw mut npix),
            0
        );
        let mut ctx = core::ptr::null_mut();
        assert_eq!(
            cgl_create_context(pix, core::ptr::null_mut(), &raw mut ctx),
            0
        );

        let mut swap_val = -1i32;
        assert_eq!(cgl_get_parameter(ctx, 222, &raw mut swap_val), 0);
        assert_eq!(swap_val, 1);

        let zero = 0i32;
        assert_eq!(cgl_set_parameter(ctx, 222, &zero), 0);
        assert_eq!(cgl_get_parameter(ctx, 222, &raw mut swap_val), 0);
        assert_eq!(swap_val, 0);

        // Must not recursively lock surface_op_lock when delegating win_id == 0 to cgl_clear_drawable.
        assert_eq!(cgl_set_view_window(ctx, 0, 0, 0, 100, 100), 0);
        assert_eq!(cgl_flush_drawable(ctx), 0);
        assert_eq!(cgl_destroy_context(ctx), 0);
        cgl_release_pixel_format(pix);
    }
}
