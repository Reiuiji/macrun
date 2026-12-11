//! macOS `OpenGL.framework` (`CGL*` + legacy `gl*`) compatibility layer.

use std::cell::Cell;
use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_uint, c_void};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

const K_CGL_PIXEL_FORMAT_MAGIC: u64 = 0x4347_4c50_4958_464d;
const K_CGL_CONTEXT_MAGIC: u64 = 0x4347_4c43_4f4e_5458;

#[repr(C)]
struct CglPixelFormatObj {
    magic: u64,
    refcount: AtomicUsize,
}

#[repr(C)]
struct CglContextObj {
    magic: u64,
    refcount: AtomicUsize,
    virtual_screen: AtomicU32,
}

thread_local! {
    static CURRENT_CGL_CONTEXT: Cell<usize> = const { Cell::new(0) };
}

#[inline]
fn is_valid_ptr(ptr: *const c_void) -> bool {
    let addr = ptr as usize;
    addr >= 0x10000 && addr < 0x0000_7fff_ffff_ffff && (addr & 7) == 0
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

pub extern "C" fn cgl_choose_pixel_format(
    _attribs: *const c_int,
    pix: *mut *mut c_void,
    npix: *mut c_int,
) -> c_int {
    if pix.is_null() {
        return 10006; // kCGLBadAddress
    }
    let pf = Box::into_raw(Box::new(CglPixelFormatObj {
        magic: K_CGL_PIXEL_FORMAT_MAGIC,
        refcount: AtomicUsize::new(1),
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
    _pix: *mut c_void,
    _pix_num: c_int,
    attrib: c_int,
    value: *mut c_int,
) -> c_int {
    if !value.is_null() {
        let v = match attrib {
            128 /* kCGLPFARendererID */ => 0x0002_0400, // kCGLRendererGenericFloatID
            55 /* kCGLPFAColorSize */ => 32,
            56 /* kCGLPFAAlphaSize */ => 8,
            12 /* kCGLPFADepthSize */ => 24,
            13 /* kCGLPFAStencilSize */ => 8,
            5 /* kCGLPFADoubleBuffer */ | 73 /* kCGLPFAAccelerated */ => 1,
            _ => 0,
        };
        unsafe { *value = v };
    }
    0
}

pub extern "C" fn cgl_release_pixel_format(pix: *mut c_void) {
    if let Some(obj) = unsafe { as_cgl_pixfmt(pix) } {
        if obj.refcount.fetch_sub(1, Ordering::AcqRel) == 1 {
            unsafe { drop(Box::from_raw(pix as *mut CglPixelFormatObj)) };
        }
    }
}

pub extern "C" fn cgl_create_context(
    _pix: *mut c_void,
    _share: *mut c_void,
    ctx_out: *mut *mut c_void,
) -> c_int {
    if ctx_out.is_null() {
        return 10006;
    }
    let ctx = Box::into_raw(Box::new(CglContextObj {
        magic: K_CGL_CONTEXT_MAGIC,
        refcount: AtomicUsize::new(1),
        virtual_screen: AtomicU32::new(0),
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
                }
            });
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
    CURRENT_CGL_CONTEXT.with(|c| c.set(ctx as usize));
    0
}

pub extern "C" fn cgl_get_current_context() -> *mut c_void {
    CURRENT_CGL_CONTEXT.with(|c| c.get() as *mut c_void)
}

pub extern "C" fn cgl_get_parameter(
    _ctx: *mut c_void,
    _pname: c_int,
    params: *mut c_int,
) -> c_int {
    if !params.is_null() {
        unsafe { *params = 0 };
    }
    0
}

pub extern "C" fn cgl_set_parameter(
    _ctx: *mut c_void,
    _pname: c_int,
    _params: *const c_int,
) -> c_int {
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
    _target: u32,
    _internal_format: u32,
    _width: c_int,
    _height: c_int,
    _format: u32,
    _type_: u32,
    _io_surface: *mut c_void,
    _plane: u32,
) -> c_int {
    0
}

pub extern "C" fn cgl_ok_ctx(_ctx: *mut c_void) -> c_int {
    0
}

pub extern "C" fn gl_get_integerv(pname: u32, data: *mut c_int) {
    if data.is_null() {
        return;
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
    match name {
        0x1F00 /* GL_VENDOR */ => c"macrun".as_ptr(),
        0x1F01 /* GL_RENDERER */ => c"macrun OpenGL Bridge".as_ptr(),
        0x1F02 /* GL_VERSION */ => c"2.1 macrun".as_ptr(),
        0x1F03 /* GL_EXTENSIONS */ => c"".as_ptr(),
        _ => c"".as_ptr(),
    }
}

pub extern "C" fn gl_noop_void() {}
pub extern "C" fn gl_noop_u32(_a: u32) {}
pub extern "C" fn gl_noop_ptr(_p: *const f32) {}
pub extern "C" fn gl_ortho(_l: f64, _r: f64, _b: f64, _t: f64, _n: f64, _f: f64) {}

pub fn register_symbols(s: &mut HashMap<&'static str, usize>) {
    macro_rules! reg {
        ($name:expr, $ptr:expr) => {
            s.insert($name, $ptr as *const () as usize);
        };
    }

    reg!("_CGLChoosePixelFormat", cgl_choose_pixel_format);
    reg!("_CGLDescribePixelFormat", cgl_describe_pixel_format);
    reg!("_CGLReleasePixelFormat", cgl_release_pixel_format);
    reg!("_CGLCreateContext", cgl_create_context);
    reg!("_CGLDestroyContext", cgl_destroy_context);
    reg!("_CGLRetainContext", cgl_retain_context);
    reg!("_CGLReleaseContext", cgl_release_context);
    reg!("_CGLGetContextRetainCount", cgl_get_context_retain_count);
    reg!("_CGLSetCurrentContext", cgl_set_current_context);
    reg!("_CGLGetCurrentContext", cgl_get_current_context);
    reg!("_CGLGetParameter", cgl_get_parameter);
    reg!("_CGLSetParameter", cgl_set_parameter);
    reg!("_CGLGetVirtualScreen", cgl_get_virtual_screen);
    reg!("_CGLSetVirtualScreen", cgl_set_virtual_screen);
    reg!("_CGLTexImageIOSurface2D", cgl_tex_image_iosurface_2d);
    reg!("_CGLFlushDrawable", cgl_ok_ctx);
    reg!("_CGLUpdateContext", cgl_ok_ctx);

    reg!("_glGetIntegerv", gl_get_integerv);
    reg!("_glGetString", gl_get_string);
    reg!("_glLoadIdentity", gl_noop_void);
    reg!("_glLoadMatrixf", gl_noop_ptr);
    reg!("_glMatrixMode", gl_noop_u32);
    reg!("_glOrtho", gl_ortho);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CStr;

    #[test]
    fn cgl_context_and_gl_strings_lifecycle() {
        let mut pix = core::ptr::null_mut();
        let mut npix = 0i32;
        assert_eq!(
            cgl_choose_pixel_format(core::ptr::null(), &raw mut pix, &raw mut npix),
            0
        );
        assert!(!pix.is_null());
        assert_eq!(npix, 1);

        let mut ctx = core::ptr::null_mut();
        assert_eq!(cgl_create_context(pix, core::ptr::null_mut(), &raw mut ctx), 0);
        assert!(!ctx.is_null());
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
        assert_eq!(ver, "2.1 macrun");

        assert_eq!(cgl_destroy_context(ctx), 0);
        assert!(cgl_get_current_context().is_null());
        cgl_release_pixel_format(pix);
    }
}
