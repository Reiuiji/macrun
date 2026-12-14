use super::*;

pub(super) static NS_FONT_WEIGHT_ULTRA_LIGHT: f64 = -0.8;
pub(super) static NS_FONT_WEIGHT_THIN: f64 = -0.6;
pub(super) static NS_FONT_WEIGHT_LIGHT: f64 = -0.4;
pub(super) static NS_FONT_WEIGHT_REGULAR: f64 = 0.0;
pub(super) static NS_FONT_WEIGHT_MEDIUM: f64 = 0.23;
pub(super) static NS_FONT_WEIGHT_SEMIBOLD: f64 = 0.3;
pub(super) static NS_FONT_WEIGHT_BOLD: f64 = 0.4;
pub(super) static NS_FONT_WEIGHT_HEAVY: f64 = 0.56;
pub(super) static NS_FONT_WEIGHT_BLACK: f64 = 0.62;

#[inline]
pub(super) fn ensure_nsfont_class() {
    darwin_gui::coretext::set_nsfont_class((&raw const OBJC_CLASS_NSFONT) as *const c_void);
}

pub(super) extern "C" fn objc_nsfont_system(_self_obj: *mut c_void, _sel: *const c_char, size: f64) -> *mut c_void {
    ensure_nsfont_class();
    let sz = if size > 0.0 && size.is_finite() { size } else { 13.0 };
    darwin_gui::coretext::create_nsfont("Adwaita Sans", sz, false, false)
}

pub(super) extern "C" fn objc_nsfont_system_weight(
    _self_obj: *mut c_void,
    _sel: *const c_char,
    size: f64,
    weight: f64,
) -> *mut c_void {
    ensure_nsfont_class();
    let sz = if size > 0.0 && size.is_finite() { size } else { 13.0 };
    let bold = weight.is_finite() && weight >= 0.25;
    darwin_gui::coretext::create_nsfont("Adwaita Sans", sz, bold, false)
}

pub(super) extern "C" fn objc_nsfont_bold_system(
    _self_obj: *mut c_void,
    _sel: *const c_char,
    size: f64,
) -> *mut c_void {
    ensure_nsfont_class();
    let sz = if size > 0.0 && size.is_finite() { size } else { 13.0 };
    darwin_gui::coretext::create_nsfont("Adwaita Sans", sz, true, false)
}

pub(super) extern "C" fn objc_nsfont_mono(
    _self_obj: *mut c_void,
    _sel: *const c_char,
    size: f64,
    weight: f64,
) -> *mut c_void {
    ensure_nsfont_class();
    let sz = if size > 0.0 && size.is_finite() { size } else { 13.0 };
    let bold = weight.is_finite() && weight >= 0.25;
    darwin_gui::coretext::create_nsfont("Liberation Mono", sz, bold, false)
}

pub(super) extern "C" fn objc_nsfont_mono_simple(
    _self_obj: *mut c_void,
    _sel: *const c_char,
    size: f64,
) -> *mut c_void {
    ensure_nsfont_class();
    let sz = if size > 0.0 && size.is_finite() { size } else { 13.0 };
    darwin_gui::coretext::create_nsfont("Liberation Mono", sz, false, false)
}

pub(super) extern "C" fn objc_nsfont_with_name_size(
    _self_obj: *mut c_void,
    _sel: *const c_char,
    name: *const c_void,
    size: f64,
) -> *mut c_void {
    ensure_nsfont_class();
    darwin_gui::coretext::ct_font_create_with_name(name, size, core::ptr::null())
}

pub(super) extern "C" fn objc_nsfont_with_desc_size(
    _self_obj: *mut c_void,
    _sel: *const c_char,
    desc: *const c_void,
    size: f64,
) -> *mut c_void {
    ensure_nsfont_class();
    darwin_gui::coretext::ct_font_create_with_font_descriptor(desc, size, core::ptr::null())
}

pub(super) extern "C" fn objc_nsfont_copy_with_size(
    self_obj: *mut c_void,
    _sel: *const c_char,
    size: f64,
) -> *mut c_void {
    ensure_nsfont_class();
    darwin_gui::coretext::ct_font_create_copy_with_attributes(
        self_obj,
        size,
        core::ptr::null(),
        core::ptr::null(),
    )
}

pub(super) extern "C" fn objc_nsfont_system_size(_self_obj: *mut c_void, _sel: *const c_char) -> f64 {
    13.0
}

pub(super) extern "C" fn objc_nsfont_small_size(_self_obj: *mut c_void, _sel: *const c_char) -> f64 {
    11.0
}

pub(super) extern "C" fn objc_nsfont_label_size(_self_obj: *mut c_void, _sel: *const c_char) -> f64 {
    10.0
}

pub(super) extern "C" fn objc_nsfont_point_size(self_obj: *mut c_void, _sel: *const c_char) -> f64 {
    darwin_gui::coretext::ct_font_get_size(self_obj)
}

pub(super) extern "C" fn objc_nsfont_ascender(self_obj: *mut c_void, _sel: *const c_char) -> f64 {
    darwin_gui::coretext::ct_font_get_ascent(self_obj)
}

pub(super) extern "C" fn objc_nsfont_descender(self_obj: *mut c_void, _sel: *const c_char) -> f64 {
    -darwin_gui::coretext::ct_font_get_descent(self_obj)
}

pub(super) extern "C" fn objc_nsfont_leading(self_obj: *mut c_void, _sel: *const c_char) -> f64 {
    darwin_gui::coretext::ct_font_get_leading(self_obj)
}

pub(super) extern "C" fn objc_nsfont_cap_height(self_obj: *mut c_void, _sel: *const c_char) -> f64 {
    darwin_gui::coretext::ct_font_get_cap_height(self_obj)
}

pub(super) extern "C" fn objc_nsfont_x_height(self_obj: *mut c_void, _sel: *const c_char) -> f64 {
    darwin_gui::coretext::ct_font_get_x_height(self_obj)
}

pub(super) extern "C" fn objc_nsfont_underline_pos(self_obj: *mut c_void, _sel: *const c_char) -> f64 {
    darwin_gui::coretext::ct_font_get_underline_pos(self_obj)
}

pub(super) extern "C" fn objc_nsfont_underline_thick(self_obj: *mut c_void, _sel: *const c_char) -> f64 {
    darwin_gui::coretext::ct_font_get_underline_thick(self_obj)
}

pub(super) extern "C" fn objc_nsfont_italic_angle(self_obj: *mut c_void, _sel: *const c_char) -> f64 {
    darwin_gui::coretext::ct_font_get_slant_angle(self_obj)
}
