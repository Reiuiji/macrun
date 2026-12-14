use super::*;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CATransform3D {
    pub m: [f64; 16],
}

#[unsafe(no_mangle)]
pub static CATRANSFORM3D_IDENTITY: CATransform3D = CATransform3D {
    m: [
        1.0, 0.0, 0.0, 0.0,
        0.0, 1.0, 0.0, 0.0,
        0.0, 0.0, 1.0, 0.0,
        0.0, 0.0, 0.0, 1.0,
    ],
};

pub extern "C" fn ca_transform_3d_make_translation(tx: f64, ty: f64, tz: f64) -> CATransform3D {
    let mut t = CATRANSFORM3D_IDENTITY;
    t.m[12] = tx;
    t.m[13] = ty;
    t.m[14] = tz;
    t
}

pub extern "C" fn ca_transform_3d_make_scale(sx: f64, sy: f64, sz: f64) -> CATransform3D {
    let mut t = CATRANSFORM3D_IDENTITY;
    t.m[0] = sx;
    t.m[5] = sy;
    t.m[10] = sz;
    t
}

pub extern "C" fn ca_transform_3d_is_identity(t: CATransform3D) -> u8 {
    u8::from(t.m == CATRANSFORM3D_IDENTITY.m)
}

/// Foundation `NSSearchPathForDirectoriesInDomains(directory, domainMask, expandTilde)`
pub extern "C" fn ns_search_path_for_directories_in_domains(
    directory: usize,
    domain_mask: usize,
    _expand_tilde: u8,
) -> *mut c_void {
    let virtual_path = if (domain_mask & 2) != 0 && (domain_mask & 1) == 0 {
        // NSLocalDomainMask
        match directory {
            1 => "/Applications",
            5 => "/Library",
            13 => "/Library/Caches",
            _ => "/Library/Application Support",
        }
    } else if (domain_mask & 8) != 0 && (domain_mask & 1) == 0 && (domain_mask & 2) == 0 {
        // NSSystemDomainMask
        match directory {
            5 => "/System/Library",
            13 => "/System/Library/Caches",
            _ => "/System/Library",
        }
    } else {
        // NSUserDomainMask (default)
        match directory {
            1 => "/Applications",
            5 => "/Users/user/Library",
            9 => "/Users/user/Documents",
            12 => "/Users/user/Desktop",
            13 => "/Users/user/Library/Caches",
            14 => "/Users/user/Library/Application Support",
            15 => "/Users/user/Downloads",
            17 => "/Users/user/Movies",
            18 => "/Users/user/Music",
            19 => "/Users/user/Pictures",
            _ => "/Users/user/Library/Application Support",
        }
    };

    let ret_path = if darwin_sys::vfs::get_prefix_macos_root().is_some() {
        let host_path = darwin_sys::vfs::translate_path_str(virtual_path);
        if !darwin_sys::vfs::is_path_read_only(virtual_path) {
            let _ = std::fs::create_dir_all(&host_path);
        }
        virtual_path.to_string()
    } else {
        let fallback = format!("/tmp/macrun_macos{virtual_path}");
        let _ = std::fs::create_dir_all(&fallback);
        fallback
    };

    let cf_str = cf::create_cf_string_from_str(&ret_path) as *const c_void;
    let arr = [cf_str];
    cf::cf_array_create(core::ptr::null(), arr.as_ptr(), 1, core::ptr::null())
}

pub extern "C" fn ns_string_from_selector(sel: *const c_char) -> *mut c_void {
    cf::create_cf_string_from_str(sel_str(sel))
}

pub extern "C" fn ns_string_from_class(cls: *const c_void) -> *mut c_void {
    if cls.is_null() {
        return core::ptr::null_mut();
    }
    if let Some(name) = macho_class_name(cls as usize) {
        return cf::create_cf_string_from_str(name);
    }
    cf::create_cf_string_from_str("NSObject")
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NsPoint {
    pub x: f64,
    pub y: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NsSize {
    pub width: f64,
    pub height: f64,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NsRect {
    pub origin: NsPoint,
    pub size: NsSize,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NsRange {
    pub location: usize,
    pub length: usize,
}

pub extern "C" fn ns_class_from_string(name: *const c_void) -> *const c_void {
    let Some(s) = cf::read_cf_string(name) else {
        return core::ptr::null();
    };
    let Ok(cstr) = CString::new(s) else {
        return core::ptr::null();
    };
    objc_look_up_class(cstr.as_ptr())
}

pub extern "C" fn ns_selector_from_string(name: *const c_void) -> *const c_char {
    let Some(s) = cf::read_cf_string(name) else {
        return core::ptr::null();
    };
    let Ok(cstr) = CString::new(s) else {
        return core::ptr::null();
    };
    sel_register_name(cstr.as_ptr())
}

pub extern "C" fn ns_home_directory() -> *mut c_void {
    cf::create_cf_string_from_str("/Users/user")
}

pub extern "C" fn ns_user_name() -> *mut c_void {
    cf::create_cf_string_from_str("user")
}

pub extern "C" fn ns_log(fmt: *const c_void) {
    if let Some(s) = cf::read_cf_string(fmt) {
        eprintln!("[NSLog] {s}");
    }
}

pub extern "C" fn ns_mouse_in_rect(pt: NsPoint, rect: NsRect, flipped: u8) -> u8 {
    let min_x = rect.origin.x;
    let max_x = rect.origin.x + rect.size.width;
    let min_y = rect.origin.y;
    let max_y = rect.origin.y + rect.size.height;
    let in_x = pt.x >= min_x && pt.x < max_x;
    let in_y = if flipped != 0 {
        pt.y >= min_y && pt.y < max_y
    } else {
        pt.y > min_y && pt.y <= max_y
    };
    u8::from(rect.size.width > 0.0 && rect.size.height > 0.0 && in_x && in_y)
}

pub extern "C" fn ns_point_in_rect(pt: NsPoint, rect: NsRect) -> u8 {
    ns_mouse_in_rect(pt, rect, 0)
}

pub extern "C" fn ns_inset_rect(rect: NsRect, dx: f64, dy: f64) -> NsRect {
    NsRect {
        origin: NsPoint {
            x: rect.origin.x + dx,
            y: rect.origin.y + dy,
        },
        size: NsSize {
            width: rect.size.width - 2.0 * dx,
            height: rect.size.height - 2.0 * dy,
        },
    }
}

pub extern "C" fn ns_offset_rect(rect: NsRect, dx: f64, dy: f64) -> NsRect {
    NsRect {
        origin: NsPoint {
            x: rect.origin.x + dx,
            y: rect.origin.y + dy,
        },
        size: rect.size,
    }
}

pub extern "C" fn ns_is_empty_rect(rect: NsRect) -> u8 {
    if rect.size.width <= 0.0 || rect.size.height <= 0.0 {
        1
    } else {
        0
    }
}

pub extern "C" fn ns_equal_rects(a: NsRect, b: NsRect) -> u8 {
    if a.origin.x == b.origin.x
        && a.origin.y == b.origin.y
        && a.size.width == b.size.width
        && a.size.height == b.size.height
    {
        1
    } else {
        0
    }
}

pub extern "C" fn ns_equal_points(a: NsPoint, b: NsPoint) -> u8 {
    if a.x == b.x && a.y == b.y { 1 } else { 0 }
}

pub extern "C" fn ns_equal_sizes(a: NsSize, b: NsSize) -> u8 {
    if a.width == b.width && a.height == b.height { 1 } else { 0 }
}

pub(super) const ZERO_NS_RECT: NsRect = NsRect {
    origin: NsPoint { x: 0.0, y: 0.0 },
    size: NsSize { width: 0.0, height: 0.0 },
};

pub extern "C" fn ns_intersection_rect(a: NsRect, b: NsRect) -> NsRect {
    if ns_is_empty_rect(a) != 0 || ns_is_empty_rect(b) != 0 {
        return ZERO_NS_RECT;
    }
    let min_x = a.origin.x.max(b.origin.x);
    let min_y = a.origin.y.max(b.origin.y);
    let max_x = (a.origin.x + a.size.width).min(b.origin.x + b.size.width);
    let max_y = (a.origin.y + a.size.height).min(b.origin.y + b.size.height);
    if max_x <= min_x || max_y <= min_y {
        ZERO_NS_RECT
    } else {
        NsRect {
            origin: NsPoint { x: min_x, y: min_y },
            size: NsSize {
                width: max_x - min_x,
                height: max_y - min_y,
            },
        }
    }
}

pub extern "C" fn ns_intersects_rect(a: NsRect, b: NsRect) -> u8 {
    if ns_is_empty_rect(ns_intersection_rect(a, b)) == 0 {
        1
    } else {
        0
    }
}

pub extern "C" fn ns_union_rect(a: NsRect, b: NsRect) -> NsRect {
    if ns_is_empty_rect(a) != 0 {
        return b;
    }
    if ns_is_empty_rect(b) != 0 {
        return a;
    }
    let min_x = a.origin.x.min(b.origin.x);
    let min_y = a.origin.y.min(b.origin.y);
    let max_x = (a.origin.x + a.size.width).max(b.origin.x + b.size.width);
    let max_y = (a.origin.y + a.size.height).max(b.origin.y + b.size.height);
    NsRect {
        origin: NsPoint { x: min_x, y: min_y },
        size: NsSize {
            width: max_x - min_x,
            height: max_y - min_y,
        },
    }
}

pub extern "C" fn ns_integral_rect(rect: NsRect) -> NsRect {
    if ns_is_empty_rect(rect) != 0 {
        return ZERO_NS_RECT;
    }
    let min_x = rect.origin.x.floor();
    let min_y = rect.origin.y.floor();
    let max_x = (rect.origin.x + rect.size.width).ceil();
    let max_y = (rect.origin.y + rect.size.height).ceil();
    NsRect {
        origin: NsPoint { x: min_x, y: min_y },
        size: NsSize {
            width: max_x - min_x,
            height: max_y - min_y,
        },
    }
}

pub extern "C" fn ns_integral_rect_with_options(rect: NsRect, _opts: usize) -> NsRect {
    ns_integral_rect(rect)
}

pub extern "C" fn ns_contains_rect(a: NsRect, b: NsRect) -> u8 {
    if ns_is_empty_rect(a) != 0 || ns_is_empty_rect(b) != 0 {
        return 0;
    }
    if b.origin.x >= a.origin.x
        && b.origin.y >= a.origin.y
        && (b.origin.x + b.size.width) <= (a.origin.x + a.size.width)
        && (b.origin.y + b.size.height) <= (a.origin.y + a.size.height)
    {
        1
    } else {
        0
    }
}

pub extern "C" fn ns_divide_rect(
    in_rect: NsRect,
    slice: *mut NsRect,
    rem: *mut NsRect,
    amount: f64,
    edge: u32,
) {
    let amt = amount.max(0.0);
    let (s, r) = match edge {
        0 => {
            // NSMinXEdge
            let w = amt.min(in_rect.size.width);
            (
                NsRect {
                    origin: in_rect.origin,
                    size: NsSize { width: w, height: in_rect.size.height },
                },
                NsRect {
                    origin: NsPoint { x: in_rect.origin.x + w, y: in_rect.origin.y },
                    size: NsSize { width: (in_rect.size.width - w).max(0.0), height: in_rect.size.height },
                },
            )
        }
        1 => {
            // NSMinYEdge
            let h = amt.min(in_rect.size.height);
            (
                NsRect {
                    origin: in_rect.origin,
                    size: NsSize { width: in_rect.size.width, height: h },
                },
                NsRect {
                    origin: NsPoint { x: in_rect.origin.x, y: in_rect.origin.y + h },
                    size: NsSize { width: in_rect.size.width, height: (in_rect.size.height - h).max(0.0) },
                },
            )
        }
        2 => {
            // NSMaxXEdge
            let w = amt.min(in_rect.size.width);
            let rw = (in_rect.size.width - w).max(0.0);
            (
                NsRect {
                    origin: NsPoint { x: in_rect.origin.x + rw, y: in_rect.origin.y },
                    size: NsSize { width: w, height: in_rect.size.height },
                },
                NsRect {
                    origin: in_rect.origin,
                    size: NsSize { width: rw, height: in_rect.size.height },
                },
            )
        }
        _ => {
            // NSMaxYEdge
            let h = amt.min(in_rect.size.height);
            let rh = (in_rect.size.height - h).max(0.0);
            (
                NsRect {
                    origin: NsPoint { x: in_rect.origin.x, y: in_rect.origin.y + rh },
                    size: NsSize { width: in_rect.size.width, height: h },
                },
                NsRect {
                    origin: in_rect.origin,
                    size: NsSize { width: in_rect.size.width, height: rh },
                },
            )
        }
    };
    if !slice.is_null() {
        unsafe { *slice = s };
    }
    if !rem.is_null() {
        unsafe { *rem = r };
    }
}

pub extern "C" fn ns_rect_draw_noop(rect: NsRect) {
    let ctx = current_cg_context();
    if !ctx.is_null() {
        darwin_gui::coregraphics::cg_context_fill_rect(
            ctx,
            darwin_gui::coregraphics::CGRect {
                origin: darwin_gui::coregraphics::CGPoint { x: rect.origin.x, y: rect.origin.y },
                size: darwin_gui::coregraphics::CGSize { width: rect.size.width, height: rect.size.height },
            },
        );
    }
}
pub extern "C" fn ns_rect_draw_op_noop(rect: NsRect, _op: usize) {
    ns_rect_draw_noop(rect);
}
pub extern "C" fn ns_frame_rect_with_width_noop(rect: NsRect, _w: f64) {
    let ctx = current_cg_context();
    if !ctx.is_null() {
        darwin_gui::coregraphics::cg_context_stroke_rect(
            ctx,
            darwin_gui::coregraphics::CGRect {
                origin: darwin_gui::coregraphics::CGPoint { x: rect.origin.x, y: rect.origin.y },
                size: darwin_gui::coregraphics::CGSize { width: rect.size.width, height: rect.size.height },
            },
        );
    }
}

pub extern "C" fn ns_string_from_rect(rect: NsRect) -> *mut c_void {
    cf::create_cf_string_from_str(&format!(
        "{{{{{}, {}}}, {{{}, {}}}}}",
        rect.origin.x, rect.origin.y, rect.size.width, rect.size.height
    ))
}

pub extern "C" fn ns_string_from_point(pt: NsPoint) -> *mut c_void {
    cf::create_cf_string_from_str(&format!("{{{}, {}}}", pt.x, pt.y))
}

pub extern "C" fn ns_string_from_size(sz: NsSize) -> *mut c_void {
    cf::create_cf_string_from_str(&format!("{{{}, {}}}", sz.width, sz.height))
}

pub extern "C" fn ns_string_from_range(r: NsRange) -> *mut c_void {
    cf::create_cf_string_from_str(&format!("{{{}, {}}}", r.location, r.length))
}

pub extern "C" fn ns_temporary_directory() -> *mut c_void {
    if darwin_sys::vfs::get_prefix_macos_root().is_some() {
        let host_tmp = darwin_sys::vfs::translate_path_str("/private/tmp");
        let _ = std::fs::create_dir_all(&host_tmp);
        cf::create_cf_string_from_str("/private/tmp/")
    } else {
        cf::create_cf_string_from_str("/tmp/")
    }
}

#[unsafe(no_mangle)]
pub static NS_ZERO_SIZE: [f64; 2] = [0.0, 0.0];
#[unsafe(no_mangle)]
pub static NS_ZERO_RECT: [f64; 4] = [0.0, 0.0, 0.0, 0.0];
#[unsafe(no_mangle)]
pub static NS_ZERO_POINT: [f64; 2] = [0.0, 0.0];

pub extern "C" fn ns_bits_per_sample_from_depth(depth: c_int) -> isize {
    let bps = (depth & 0xff) as isize;
    if bps > 0 { bps } else { 8 }
}

pub extern "C" fn ns_bits_per_pixel_from_depth(depth: c_int) -> isize {
    let bps = ns_bits_per_sample_from_depth(depth);
    if depth == 264 { bps } else { bps * 4 }
}

pub extern "C" fn ns_planar_from_depth(_depth: c_int) -> u8 {
    0
}
