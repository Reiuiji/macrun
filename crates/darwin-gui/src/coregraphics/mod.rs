//! CoreGraphics & IOSurface implementation backed by real host display metrics and pixel buffers.

use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_void};
use std::sync::{Mutex, OnceLock};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};

use crate::x11_backend;

/// Host CoreFoundation bridge callbacks supplied by `darwin-libs` so `darwin-gui`
/// can construct/inspect real CFString, CFData, CFArray, CFDictionary, CFNumber, and CFURL
/// without circular crate dependencies.
pub struct CfBridge {
    pub read_cf_string: fn(*const c_void) -> Option<String>,
    pub create_cf_string: fn(&str) -> *mut c_void,
    pub read_cf_data: fn(*const c_void) -> Option<Vec<u8>>,
    pub create_cf_data: fn(&[u8]) -> *mut c_void,
    pub create_cf_array: fn(&[*const c_void]) -> *mut c_void,
    pub create_cf_dict: fn(&[(*const c_void, *const c_void)]) -> *mut c_void,
    pub read_cf_dict_value: fn(*const c_void, *const c_void) -> *const c_void,
    pub create_cf_number_i64: fn(i64) -> *mut c_void,
    pub create_cf_number_f64: fn(f64) -> *mut c_void,
    pub read_cf_url_path: fn(*const c_void) -> Option<String>,
}

static CF_BRIDGE: OnceLock<CfBridge> = OnceLock::new();

pub fn set_cf_bridge(bridge: CfBridge) {
    let _ = CF_BRIDGE.set(bridge);
}

#[inline]
pub(crate) fn cf_bridge() -> Option<&'static CfBridge> {
    CF_BRIDGE.get()
}

/// Host CoreFoundation attributed-string bridge callback supplied by `darwin-libs`
/// so `coretext` can inspect `CFAttributedStringRef` text, font, and foreground color
/// without circular crate dependencies.
pub struct CfAttrBridge {
    pub read_attr_string:
        fn(*const c_void) -> Option<(Option<String>, Option<*const c_void>, Option<[f64; 4]>)>,
}

static CF_ATTR_BRIDGE: OnceLock<CfAttrBridge> = OnceLock::new();

pub fn set_cf_attr_bridge(bridge: CfAttrBridge) {
    let _ = CF_ATTR_BRIDGE.set(bridge);
}

#[inline]
pub(crate) fn cf_attr_bridge() -> Option<&'static CfAttrBridge> {
    CF_ATTR_BRIDGE.get()
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct CGPoint {
    pub x: f64,
    pub y: f64,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct CGSize {
    pub width: f64,
    pub height: f64,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, Default)]
pub struct CGRect {
    pub origin: CGPoint,
    pub size: CGSize,
}

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct CGAffineTransform {
    pub a: f64,
    pub b: f64,
    pub c: f64,
    pub d: f64,
    pub tx: f64,
    pub ty: f64,
}

#[unsafe(no_mangle)]
pub static CG_AFFINE_TRANSFORM_IDENTITY: CGAffineTransform = CGAffineTransform {
    a: 1.0,
    b: 0.0,
    c: 0.0,
    d: 1.0,
    tx: 0.0,
    ty: 0.0,
};

#[unsafe(no_mangle)]
pub static CG_RECT_ZERO: CGRect = CGRect {
    origin: CGPoint { x: 0.0, y: 0.0 },
    size: CGSize {
        width: 0.0,
        height: 0.0,
    },
};

#[unsafe(no_mangle)]
pub static CG_POINT_ZERO: CGPoint = CGPoint { x: 0.0, y: 0.0 };
#[unsafe(no_mangle)]
pub static CG_SIZE_ZERO: CGSize = CGSize {
    width: 0.0,
    height: 0.0,
};

mod geometry_display;
mod path;
mod context_state;
mod drawing_image;
mod iosurface;

#[cfg(test)]
mod tests;

pub use geometry_display::*;
pub use path::*;
pub use context_state::*;
pub use drawing_image::*;
pub use iosurface::*;

pub fn register_symbols(s: &mut HashMap<&'static str, usize>) {
    macro_rules! reg {
        ($name:expr, $ptr:expr) => {
            s.insert($name, $ptr as *const () as usize);
        };
    }

    reg!("_CGAffineTransformIdentity", &raw const CG_AFFINE_TRANSFORM_IDENTITY);
    reg!("_CGRectZero", &raw const CG_RECT_ZERO);
    reg!("_CGPointZero", &raw const CG_POINT_ZERO);
    reg!("_CGSizeZero", &raw const CG_SIZE_ZERO);

    reg!("_CGAffineTransformMakeScale", cg_affine_make_scale);
    reg!("_CGAffineTransformMakeTranslation", cg_affine_make_translation);
    reg!("_CGAffineTransformMakeRotation", cg_affine_make_rotation);
    reg!("_CGAffineTransformConcat", cg_affine_concat);
    reg!("_CGAffineTransformScale", cg_affine_scale);
    reg!("_CGAffineTransformTranslate", cg_affine_translate);
    reg!("_CGAffineTransformRotate", cg_affine_rotate);
    reg!("_CGAffineTransformInvert", cg_affine_invert);
    reg!("_CGAffineTransformIsIdentity", cg_affine_is_identity);

    reg!("_CGMainDisplayID", cg_main_display_id);
    reg!("_CGGetOnlineDisplayList", cg_get_online_display_list);
    reg!("_CGGetActiveDisplayList", cg_get_online_display_list);
    reg!("_CGDisplayBounds", cg_display_bounds);
    reg!("_CGDisplayScreenSize", cg_display_screen_size);
    reg!("_CGDisplayCopyDisplayMode", cg_display_copy_display_mode);
    reg!("_CGDisplayModeGetWidth", cg_display_mode_get_width);
    reg!("_CGDisplayModeGetHeight", cg_display_mode_get_height);
    reg!("_CGDisplayModeGetPixelWidth", cg_display_mode_get_width);
    reg!("_CGDisplayModeGetPixelHeight", cg_display_mode_get_height);
    reg!("_CGDisplayModeGetRefreshRate", cg_display_mode_get_refresh_rate);
    reg!("_CGDisplayModeRetain", cg_display_mode_retain);
    reg!("_CGDisplayModeRelease", cg_display_mode_release);
    reg!("_CGDisplayCopyColorSpace", cg_color_space_create_rgb);
    reg!("_CGDisplayRegisterReconfigurationCallback", cg_display_reconfig_noop);
    reg!("_CGDisplayRemoveReconfigurationCallback", cg_display_reconfig_noop);
    reg!("_CGDisplayMirrorsDisplay", cg_display_mirrors_display);
    reg!("_CGDisplayIsMain", cg_display_is_main);
    reg!("_CGDisplayIsOnline", cg_display_is_online);
    reg!("_CGDisplayIsAsleep", cg_display_is_asleep);
    reg!("_CGDisplayIDToOpenGLDisplayMask", cg_display_id_to_opengl_mask);
    reg!("_CGDisplayCreateUUIDFromDisplayID", cg_return_null);
    reg!("_CGDisplayCreateImage", cg_return_null);
    reg!("_CGDisplayCreateImageForRect", cg_return_null);
    reg!("_CGDisplayIsBuiltin", cg_return_one_i32);
    reg!("_CGDisplayIsActive", cg_display_is_online);
    reg!("_CGDisplayIsInMirrorSet", cg_return_zero_i32);
    reg!("_CGDisplayIsAlwaysInMirrorSet", cg_return_zero_i32);
    reg!("_CGDisplayIsInHWMirrorSet", cg_return_zero_i32);
    reg!("_CGDisplayIsStereo", cg_return_zero_i32);
    reg!("_CGDisplayIsCaptured", cg_return_zero_i32);
    reg!("_CGDisplayCapture", cg_return_zero_i32);
    reg!("_CGDisplayRelease", cg_return_zero_i32);
    reg!("_CGDisplayHideCursor", cg_return_zero_i32);
    reg!("_CGDisplayShowCursor", cg_return_zero_i32);
    reg!("_CGDisplayMoveCursorToPoint", cg_return_zero_i32);
    reg!("_CGAssociateMouseAndMouseCursorPosition", cg_return_zero_i32);
    reg!("_CGDisplaySerialNumber", cg_display_serial_number);
    reg!("_CGDisplayVendorNumber", cg_display_vendor_number);
    reg!("_CGDisplayModelNumber", cg_display_model_number);
    reg!("_CGDisplayUnitNumber", cg_display_unit_number);
    reg!("_CGDisplayPrimaryDisplay", cg_display_primary_display);
    reg!("_CGDisplayPixelsWide", cg_display_pixels_wide);
    reg!("_CGDisplayPixelsHigh", cg_display_pixels_high);
    reg!("_CGDisplayIOServicePort", cg_display_io_service_port);
    reg!("_CGDisplayUsesOpenGLAcceleration", cg_return_one_i32);
    reg!("_CGDisplayCopyAllDisplayModes", cg_return_null);
    reg!("_CGDisplaySetDisplayMode", cg_return_zero_i32);
    reg!("_CGDisplayRotation", cg_display_rotation);
    reg!("_CGDisplayUsesForceToGray", cg_return_zero_u8);
    reg!("_CGDisplayStreamCreate", cg_return_null);
    reg!("_CGDisplayStreamGetRunLoopSource", cg_return_null);
    reg!("_CGDisplayStreamStart", cg_return_neg_one_i32);
    reg!("_CGDisplayStreamStop", cg_return_zero_i32);
    reg!("_CGDisplayStreamUpdateGetRects", cg_return_null);
    reg!("_CGColorSpaceCopyPropertyList", cg_return_null);
    reg!("_CGColorSpaceCopyICCData", cg_color_space_copy_icc_data);
    reg!("_CGColorSpaceCopyICCProfile", cg_color_space_copy_icc_data);
    reg!("_CGEventCreate", cg_return_null);
    reg!("_CGEventCreateData", cg_return_null);
    reg!("_CGEventCreateFromData", cg_return_null);
    reg!("_CGEventCreateMouseEvent", cg_return_null);
    reg!("_CGEventGetIntegerValueField", cg_return_zero_i64);
    reg!("_CGEventGetLocation", cg_event_get_location);
    reg!("_CGEventSourceCounterForEventType", cg_return_zero_u32);
    reg!("_CGEventSourceSecondsSinceLastEventType", cg_event_source_seconds_since_last);
    reg!("_CGEventPost", cg_noop_void);
    reg!("_CGEventTapCreate", cg_return_null);
    reg!("_CGEventTapCreateForPid", cg_return_null);
    reg!("_CGEventTapEnable", cg_noop_void);
    reg!("_CGPreflightScreenCaptureAccess", cg_return_one_u8);
    reg!("_CGRequestScreenCaptureAccess", cg_return_one_u8);
    reg!("_CGSMainConnectionID", cg_return_one_i32);
    reg!("__CGSDefaultConnection", cg_return_one_i32);
    reg!("_CGSSetDenyWindowServerConnections", cg_return_zero_i32);
    reg!("_CGSSetWindowAlpha", cg_return_zero_i32);
    reg!("_CGSSetWindowTransform", cg_return_zero_i32);
    reg!("_CGSSetWindowWarp", cg_return_zero_i32);
    reg!("_CGWindowListCopyWindowInfo", cg_window_list_empty_array);
    reg!("_CGWindowListCreateDescriptionFromArray", cg_window_list_empty_array);
    reg!("_CGWindowListCreateImage", cg_return_null);
    reg!("_CGWindowListCreateImageFromArray", cg_return_null);

    reg!("_CGColorSpaceCreateDeviceRGB", cg_color_space_create_rgb);
    reg!("_CGColorSpaceCreateWithName", cg_color_space_create_rgb);
    reg!("_CGColorSpaceCreateDeviceGray", cg_color_space_create_gray);
    reg!("_CGColorSpaceRetain", cg_color_space_retain);
    reg!("_CGColorSpaceRelease", cg_color_space_release);

    reg!("_CGBitmapContextCreate", cg_bitmap_context_create);
    reg!("_CGBitmapContextGetData", cg_bitmap_context_get_data);
    reg!("_CGBitmapContextGetWidth", cg_bitmap_context_get_width);
    reg!("_CGBitmapContextGetHeight", cg_bitmap_context_get_height);
    reg!("_CGBitmapContextGetBytesPerRow", cg_bitmap_context_get_bpr);
    reg!("_CGBitmapContextGetColorSpace", cg_color_space_create_rgb);
    reg!("_CGContextRetain", cg_context_retain);
    reg!("_CGContextRelease", cg_context_release);
    reg!("_CGContextGetCTM", cg_context_get_ctm);
    reg!("_CGContextScaleCTM", cg_context_scale_ctm);
    reg!("_CGContextTranslateCTM", cg_context_translate_ctm);
    reg!("_CGContextRotateCTM", cg_context_rotate_ctm);
    reg!("_CGContextConcatCTM", cg_context_concat_ctm);
    reg!("_CGContextSaveGState", cg_context_save_gstate);
    reg!("_CGContextRestoreGState", cg_context_restore_gstate);
    reg!("_CGContextFlush", cg_noop_void);
    reg!("_CGContextSynchronize", cg_noop_void);
    reg!("_CGContextFillRect", cg_context_fill_rect);
    reg!("_CGContextFillRects", cg_context_fill_rects);
    reg!("_CGContextClearRect", cg_context_clear_rect);
    reg!("_CGContextDrawImage", cg_context_draw_image);
    reg!("_CGContextDrawTiledImage", cg_context_draw_tiled_image);
    reg!("_CGBitmapContextCreateImage", cg_bitmap_context_create_image);
    reg!("_CGContextAddRect", cg_context_add_rect);
    reg!("_CGContextAddPath", cg_context_add_path);
    reg!("_CGContextBeginPath", cg_context_begin_path);
    reg!("_CGContextFillPath", cg_context_fill_path);
    reg!("_CGContextClip", cg_context_clip);
    reg!("_CGContextEOClip", cg_context_eo_clip);
    reg!("_CGContextClipToMask", cg_context_clip_to_mask);
    reg!("_CGContextClipToRect", cg_context_clip_to_rect);
    reg!("_CGContextClipToRects", cg_context_clip_to_rects);
    reg!("_CGContextBeginTransparencyLayer", cg_context_begin_transparency_layer);
    reg!("_CGContextBeginTransparencyLayerWithRect", cg_context_begin_transparency_layer_with_rect);
    reg!("_CGContextEndTransparencyLayer", cg_noop_void);
    reg!("_CGContextConvertSizeToDeviceSpace", cg_context_convert_size_to_device_space);
    reg!("_CGContextGetUserSpaceToDeviceSpaceTransform", cg_context_get_user_space_to_device_space_transform);
    reg!("_CGContextSetAlpha", cg_context_set_alpha);
    reg!("_CGContextSetAllowsFontSubpixelPositioning", cg_context_set_bool_opt);
    reg!("_CGContextSetAllowsFontSubpixelQuantization", cg_context_set_bool_opt);
    reg!("_CGContextSetShouldSubpixelPositionFonts", cg_context_set_bool_opt);
    reg!("_CGContextSetShouldSubpixelQuantizeFonts", cg_context_set_bool_opt);
    reg!("_CGContextGetTextMatrix", cg_context_get_text_matrix);
    reg!("_CGContextSetTextMatrix", cg_context_set_text_matrix);
    reg!("_CGContextSetTextPosition", cg_context_set_text_position);
    reg!("_CGContextSetTextDrawingMode", cg_noop_void);
    reg!("_CGContextSetFont", cg_context_set_font);
    reg!("_CGContextSetFontSize", cg_context_set_font_size);
    reg!("_CGContextShowGlyphsAtPositions", cg_context_show_glyphs_at_positions);
    reg!("_CGContextSetAllowsFontSmoothing", cg_context_set_bool_opt);
    reg!("_CGFontRelease", cg_noop_void);
    reg!("_CGShieldingWindowLevel", cg_shielding_window_level);
    reg!("_CGGradientRetain", cg_gradient_retain);
    reg!("_CGContextSetFillColorWithColor", cg_context_set_fill_color_with_color);
    reg!("_CGContextSetGrayFillColor", cg_context_set_gray_fill_color);
    reg!("_CGContextSetRGBFillColor", cg_context_set_rgb_fill_color);
    reg!("_CGContextSetShouldAntialias", cg_noop_void);
    reg!("_CGContextSetShouldSmoothFonts", cg_noop_void);
    reg!("_CGContextSetBlendMode", cg_context_set_blend_mode);
    reg!("_CGContextSetInterpolationQuality", cg_noop_void);
    reg!("_CGColorCreate", cg_color_create);
    reg!("_CGColorCreateGenericRGB", cg_color_create_generic_rgb);
    reg!("_CGColorCreateSRGB", cg_color_create_generic_rgb);
    reg!("_CGColorRelease", cg_noop_void);
    reg!("_CGColorGetTypeID", cg_color_get_type_id);
    reg!("_CGColorGetAlpha", cg_color_get_alpha);
    reg!("_CGColorGetNumberOfComponents", cg_color_get_number_of_components);
    reg!("_CGColorCreateCopyByMatchingToColorSpace", cg_color_create_copy_by_matching);
    reg!("_CGColorGetColorSpace", cg_color_space_create_rgb);
    reg!("_CGColorGetComponents", cg_color_get_components);
    reg!("_CGColorGetConstantColor", cg_color_get_constant_color);
    reg!("_CGColorSpaceGetModel", cg_color_space_get_model);
    reg!("_CGColorSpaceGetNumberOfComponents", cg_color_space_get_number_of_components);
    reg!("_CGDataProviderCreateWithCFData", cg_data_provider_create_with_cfdata);
    reg!("_CGDataProviderCreateWithData", cg_data_provider_create_with_data);
    reg!("_CGDataProviderCopyData", cg_data_provider_copy_data);
    reg!("_CGDataProviderRetain", cg_data_provider_retain);
    reg!("_CGDataProviderRelease", cg_data_provider_release);
    reg!("_CGImageCreate", cg_image_create);
    reg!("_CGImageMaskCreate", cg_return_null);
    reg!("_CGImageCreateCopyWithColorSpace", cg_image_create_copy_with_color_space);
    reg!("_CGImageRetain", cg_image_retain);
    reg!("_CGImageRelease", cg_image_release);
    reg!("_CGRectGetMaxY", cg_rect_get_max_y);
    reg!("_CGRectGetMaxX", cg_rect_get_max_x);
    reg!("_CGRectGetMidX", cg_rect_get_mid_x);
    reg!("_CGRectGetMidY", cg_rect_get_mid_y);
    reg!("_CGRectGetWidth", cg_rect_get_width);
    reg!("_CGRectGetHeight", cg_rect_get_height);
    reg!("_CGRectEqualToRect", cg_rect_equal_to_rect);
    reg!("_CGRectInset", cg_rect_inset);
    reg!("_CGRectMakeWithDictionaryRepresentation", cg_rect_make_with_dictionary_rep);
    reg!("_CGRectNull", &raw const CG_RECT_NULL);
    reg!("_CGRectApplyAffineTransform", cg_rect_apply_affine_transform);
    reg!("_CGGetDisplaysWithRect", cg_get_displays_with_rect);
    reg!("_CGRectInfinite", &raw const CG_RECT_INFINITE);
    reg!("_kCGColorBlack", &raw const K_IOSURFACE_KEY_PTRS[8]);
    reg!("_kCGColorWhite", &raw const K_IOSURFACE_KEY_PTRS[9]);
    reg!("_CGImageGetColorSpace", cg_color_space_create_rgb);
    reg!("_CGImageGetDataProvider", cg_image_get_data_provider);
    reg!("_CGFontCopyTableForTag", cg_return_null);
    reg!("_CGFontGetUnitsPerEm", cg_font_get_units_per_em);
    reg!("_CGFontRenderingGetFontSmoothingDisabled", cg_return_zero_u8);
    reg!("_CGImageGetWidth", cg_image_get_width);
    reg!("_CGImageGetHeight", cg_image_get_height);
    reg!("_CGImageGetBitsPerComponent", cg_image_get_bits_per_component);
    reg!("_CGImageGetBitsPerPixel", cg_image_get_bits_per_pixel);
    reg!("_CGImageGetBytesPerRow", cg_image_get_bytes_per_row);
    reg!("_CGImageGetBitmapInfo", cg_image_get_bitmap_info);
    reg!("_CGImageGetAlphaInfo", cg_image_get_alpha_info);
    // `_CGImageDestination*` are provided by `darwin_libs::frameworks::net_sec_real` (real PNG encoder).
    // Keep real ImageIO decoders registered earlier by `host_bridges::register_symbols`.
    s.entry("_CGImageSourceCreateImageAtIndex").or_insert(cg_return_null as *const () as usize);
    s.entry("_CGImageSourceCreateWithData").or_insert(cg_return_null as *const () as usize);
    s.entry("_CGImageSourceCreateWithURL").or_insert(cg_return_null as *const () as usize);
    s.entry("_CGImageSourceCopyPropertiesAtIndex").or_insert(cg_return_null as *const () as usize);
    s.entry("_CGImageSourceGetCount").or_insert(cg_return_zero_usize as *const () as usize);
    // Additional CoreGraphics geometry, context drawing, paths & gradients
    reg!("_CGRectContainsPoint", cg_rect_contains_point);
    reg!("_CGRectIntegral", cg_rect_integral);
    reg!("_CGRectIntersection", cg_rect_intersection);
    reg!("_CGRectIntersectsRect", cg_rect_intersects_rect);
    reg!("_CGRectIsEmpty", cg_rect_is_empty);
    reg!("_CGRectUnion", cg_rect_union);
    reg!("_CGWarpMouseCursorPosition", cg_warp_mouse_cursor_position);
    reg!("_CGDirectDisplayCopyCurrentMetalDevice", cg_return_null);
    reg!("_CGGradientCreateWithColorComponents", cg_gradient_create_with_color_components);
    reg!("_CGColorSpaceCreatePattern", cg_color_space_create_pattern);
    reg!("_CGPatternCreate", cg_pattern_create);
    reg!("_CGPatternRetain", cg_pattern_retain);
    reg!("_CGPatternRelease", cg_pattern_release);
    reg!("_CGContextSetFillPattern", cg_context_set_fill_pattern);
    reg!("_CGGradientRelease", cg_gradient_release);
    reg!("_CGContextAddArc", cg_context_add_arc);
    reg!("_CGContextAddArcToPoint", cg_context_add_arc_to_point);
    reg!("_CGContextAddCurveToPoint", cg_context_add_curve_to_point);
    reg!("_CGContextAddQuadCurveToPoint", cg_context_add_quad_curve_to_point);
    reg!("_CGContextAddLineToPoint", cg_context_add_line_to_point);
    reg!("_CGContextAddLines", cg_context_add_lines);
    reg!("_CGContextClosePath", cg_context_close_path);
    reg!("_CGContextDrawLinearGradient", cg_context_draw_linear_gradient);
    reg!("_CGContextDrawRadialGradient", cg_context_draw_radial_gradient);
    reg!("_CGLayerCreateWithContext", cg_layer_create_with_context);
    reg!("_CGLayerGetSize", cg_layer_get_size);
    reg!("_CGLayerGetContext", cg_layer_get_context);
    reg!("_CGLayerRetain", cg_layer_retain);
    reg!("_CGLayerRelease", cg_layer_release);
    reg!("_CGContextDrawLayerInRect", cg_context_draw_layer_in_rect);
    reg!("_CGContextDrawLayerAtPoint", cg_context_draw_layer_at_point);
    reg!("_CGContextDrawPath", cg_context_draw_path);
    reg!("_CGContextEOFillPath", cg_context_eo_fill_path);
    reg!("_CGContextFillEllipseInRect", cg_context_fill_ellipse_in_rect);
    reg!("_CGContextGetClipBoundingBox", cg_context_get_clip_bounding_box);
    reg!("_CGContextMoveToPoint", cg_context_move_to_point);
    reg!("_CGContextSetGrayStrokeColor", cg_context_set_gray_stroke_color);
    reg!("_CGContextSetLineCap", cg_context_set_line_cap);
    reg!("_CGContextSetLineDash", cg_context_set_line_dash);
    reg!("_CGContextSetLineJoin", cg_context_set_line_join);
    reg!("_CGContextSetLineWidth", cg_context_set_line_width);
    reg!("_CGContextSetRGBStrokeColor", cg_context_set_rgb_stroke_color);
    reg!("_CGContextSetShadowWithColor", cg_context_set_shadow_with_color);
    reg!("_CGContextSetStrokeColorWithColor", cg_context_set_stroke_color_with_color);
    reg!("_CGContextStrokeEllipseInRect", cg_context_stroke_ellipse_in_rect);
    reg!("_CGContextStrokeLineSegments", cg_context_stroke_line_segments);
    reg!("_CGContextStrokePath", cg_context_stroke_path);
    reg!("_CGContextStrokeRect", cg_context_stroke_rect);
    reg!("_CGPathCreateMutable", cg_path_create_mutable);
    reg!("_CGPathCreateCopy", cg_path_create_copy);
    reg!("_CGPathCreateWithEllipseInRect", cg_path_create_with_ellipse_in_rect);
    reg!("_CGPathCreateWithRect", cg_path_create_with_rect);
    reg!("_CGPathCreateWithRoundedRect", cg_path_create_with_rounded_rect);
    reg!("_CGPathIsEmpty", cg_path_is_empty);
    reg!("_CGPathContainsPoint", cg_path_contains_point);
    reg!("_CGPathMoveToPoint", cg_path_move_to_point);
    reg!("_CGPathAddLineToPoint", cg_path_add_line_to_point);
    reg!("_CGPathAddCurveToPoint", cg_path_add_curve_to_point);
    reg!("_CGPathAddQuadCurveToPoint", cg_path_add_quad_curve_to_point);
    reg!("_CGPathGetBoundingBox", cg_path_get_bounding_box);
    reg!("_CGPathGetPathBoundingBox", cg_path_get_bounding_box);
    reg!("_CGPathAddEllipseInRect", cg_path_add_ellipse_in_rect);
    reg!("_CGContextAddEllipseInRect", cg_context_add_ellipse_in_rect);
    reg!("_CGPathAddRoundedRect", cg_path_add_rounded_rect);
    reg!("_CGPathAddRect", cg_path_add_rect);
    reg!("_CGPathCloseSubpath", cg_path_close_subpath);
    reg!("_CGPathApply", cg_path_apply);
    reg!("_CGPathRetain", cg_path_retain);
    reg!("_CGPathRelease", cg_path_release);
    // QuartzCore 3D transform math
    reg!("_CATransform3DConcat", ca_transform3d_concat);
    reg!("_CATransform3DRotate", ca_transform3d_rotate);
    reg!("_CATransform3DScale", ca_transform3d_scale);
    reg!("_CATransform3DTranslate", ca_transform3d_translate);
    // GLKit identity globals & quaternion slerp
    reg!("_GLKMatrix4Identity", &raw const GLK_MATRIX4_IDENTITY);
    reg!("_GLKQuaternionIdentity", &raw const GLK_QUATERNION_IDENTITY);
    reg!("_GLKQuaternionSlerp", glk_quaternion_slerp);

    // IOSurface
    reg!("_IOSurfaceCreate", io_surface_create);
    reg!("_IOSurfaceGetID", io_surface_get_id);
    reg!("_IOSurfaceGetSeed", cg_return_one_i32);
    reg!("_IOSurfaceLookup", cg_return_null);
    reg!("_IOSurfaceGetWidth", io_surface_get_width);
    reg!("_IOSurfaceGetHeight", io_surface_get_height);
    reg!("_IOSurfaceGetBytesPerRow", io_surface_get_bpr);
    reg!("_IOSurfaceGetBaseAddress", io_surface_get_base_addr);
    reg!("_IOSurfaceGetAllocSize", io_surface_get_alloc_size);
    reg!("_IOSurfaceGetPixelFormat", io_surface_get_pixel_format);
    reg!("_IOSurfaceGetBytesPerElement", io_surface_get_bytes_per_element);
    reg!("_IOSurfaceGetPlaneCount", io_surface_get_plane_count);
    reg!("_IOSurfaceGetWidthOfPlane", io_surface_get_width_of_plane);
    reg!("_IOSurfaceGetHeightOfPlane", io_surface_get_height_of_plane);
    reg!("_IOSurfaceGetBytesPerRowOfPlane", io_surface_get_bpr_of_plane);
    reg!("_IOSurfaceGetBytesPerElementOfPlane", io_surface_get_bpe_of_plane);
    reg!("_IOSurfaceGetBaseAddressOfPlane", io_surface_get_base_addr_of_plane);
    reg!("_IOSurfaceSetPurgeable", io_surface_set_purgeable);
    reg!("_IOSurfaceCreateMachPort", io_surface_create_mach_port);
    reg!("_IOSurfaceLookupFromMachPort", io_surface_lookup_from_mach_port);
    reg!("_IOSurfaceAlignProperty", io_surface_align_property);
    reg!("_IOSurfaceLock", io_surface_ok);
    reg!("_IOSurfaceUnlock", io_surface_ok);
    reg!("_IOSurfaceIncrementUseCount", cg_noop_void);
    reg!("_IOSurfaceDecrementUseCount", cg_noop_void);
    reg!("_IOSurfaceIsInUse", io_surface_is_in_use);
    reg!("_IOSurfaceSetValue", cg_noop_void);
    reg!("_IOSurfaceRemoveValue", cg_noop_void);
    reg!("_kIOSurfaceAllocSize", &raw const K_IOSURFACE_KEY_PTRS[0]);
    reg!("_kIOSurfaceBytesPerElement", &raw const K_IOSURFACE_KEY_PTRS[1]);
    reg!("_kIOSurfaceBytesPerRow", &raw const K_IOSURFACE_KEY_PTRS[2]);
    reg!("_kIOSurfaceHeight", &raw const K_IOSURFACE_KEY_PTRS[3]);
    reg!("_kIOSurfacePixelFormat", &raw const K_IOSURFACE_KEY_PTRS[4]);
    reg!("_kIOSurfaceWidth", &raw const K_IOSURFACE_KEY_PTRS[5]);
    reg!("_kIOSurfaceColorSpace", &raw const K_IOSURFACE_KEY_PTRS[6]);
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CATransform3D {
    pub m11: f64, pub m12: f64, pub m13: f64, pub m14: f64,
    pub m21: f64, pub m22: f64, pub m23: f64, pub m24: f64,
    pub m31: f64, pub m32: f64, pub m33: f64, pub m34: f64,
    pub m41: f64, pub m42: f64, pub m43: f64, pub m44: f64,
}

impl CATransform3D {
    const IDENTITY: Self = Self {
        m11: 1.0, m12: 0.0, m13: 0.0, m14: 0.0,
        m21: 0.0, m22: 1.0, m23: 0.0, m24: 0.0,
        m31: 0.0, m32: 0.0, m33: 1.0, m34: 0.0,
        m41: 0.0, m42: 0.0, m43: 0.0, m44: 1.0,
    };
    fn to_arr(self) -> [[f64; 4]; 4] {
        [
            [self.m11, self.m12, self.m13, self.m14],
            [self.m21, self.m22, self.m23, self.m24],
            [self.m31, self.m32, self.m33, self.m34],
            [self.m41, self.m42, self.m43, self.m44],
        ]
    }
    fn from_arr(a: [[f64; 4]; 4]) -> Self {
        Self {
            m11: a[0][0], m12: a[0][1], m13: a[0][2], m14: a[0][3],
            m21: a[1][0], m22: a[1][1], m23: a[1][2], m24: a[1][3],
            m31: a[2][0], m32: a[2][1], m33: a[2][2], m34: a[2][3],
            m41: a[3][0], m42: a[3][1], m43: a[3][2], m44: a[3][3],
        }
    }
}

pub extern "C" fn ca_transform3d_concat(a: CATransform3D, b: CATransform3D) -> CATransform3D {
    let ma = a.to_arr();
    let mb = b.to_arr();
    let mut out = [[0.0f64; 4]; 4];
    for i in 0..4 {
        for j in 0..4 {
            out[i][j] = ma[i][0] * mb[0][j]
                + ma[i][1] * mb[1][j]
                + ma[i][2] * mb[2][j]
                + ma[i][3] * mb[3][j];
        }
    }
    CATransform3D::from_arr(out)
}

pub extern "C" fn ca_transform3d_translate(
    t: CATransform3D,
    tx: f64,
    ty: f64,
    tz: f64,
) -> CATransform3D {
    let mut tr = CATransform3D::IDENTITY;
    tr.m41 = tx;
    tr.m42 = ty;
    tr.m43 = tz;
    ca_transform3d_concat(tr, t)
}

pub extern "C" fn ca_transform3d_scale(
    t: CATransform3D,
    sx: f64,
    sy: f64,
    sz: f64,
) -> CATransform3D {
    let mut sc = CATransform3D::IDENTITY;
    sc.m11 = sx;
    sc.m22 = sy;
    sc.m33 = sz;
    ca_transform3d_concat(sc, t)
}

pub extern "C" fn ca_transform3d_rotate(
    t: CATransform3D,
    angle: f64,
    x: f64,
    y: f64,
    z: f64,
) -> CATransform3D {
    let len = (x * x + y * y + z * z).sqrt();
    if len < 1e-12 {
        return t;
    }
    let (ux, uy, uz) = (x / len, y / len, z / len);
    let c = angle.cos();
    let s = angle.sin();
    let omc = 1.0 - c;
    let rot = CATransform3D {
        m11: c + ux * ux * omc,
        m12: ux * uy * omc + uz * s,
        m13: ux * uz * omc - uy * s,
        m14: 0.0,
        m21: uy * ux * omc - uz * s,
        m22: c + uy * uy * omc,
        m23: uy * uz * omc + ux * s,
        m24: 0.0,
        m31: uz * ux * omc + uy * s,
        m32: uz * uy * omc - ux * s,
        m33: c + uz * uz * omc,
        m34: 0.0,
        m41: 0.0,
        m42: 0.0,
        m43: 0.0,
        m44: 1.0,
    };
    ca_transform3d_concat(rot, t)
}

#[repr(C, align(16))]
struct AlignedMatrix4([f32; 16]);

#[repr(C, align(16))]
struct AlignedQuat([f32; 4]);

static GLK_MATRIX4_IDENTITY: AlignedMatrix4 = AlignedMatrix4([
    1.0, 0.0, 0.0, 0.0,
    0.0, 1.0, 0.0, 0.0,
    0.0, 0.0, 1.0, 0.0,
    0.0, 0.0, 0.0, 1.0,
]);
static GLK_QUATERNION_IDENTITY: AlignedQuat = AlignedQuat([0.0, 0.0, 0.0, 1.0]);

#[repr(C)]
#[derive(Clone, Copy)]
pub struct GLKQuaternion {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub w: f32,
}

pub extern "C" fn glk_quaternion_slerp(
    q0: GLKQuaternion,
    mut q1: GLKQuaternion,
    t: f32,
) -> GLKQuaternion {
    let mut dot = q0.x * q1.x + q0.y * q1.y + q0.z * q1.z + q0.w * q1.w;
    if dot < 0.0 {
        dot = -dot;
        q1.x = -q1.x;
        q1.y = -q1.y;
        q1.z = -q1.z;
        q1.w = -q1.w;
    }
    if dot > 0.9995 {
        let x = q0.x + t * (q1.x - q0.x);
        let y = q0.y + t * (q1.y - q0.y);
        let z = q0.z + t * (q1.z - q0.z);
        let w = q0.w + t * (q1.w - q0.w);
        let inv = 1.0 / (x * x + y * y + z * z + w * w).sqrt().max(1e-12);
        return GLKQuaternion { x: x * inv, y: y * inv, z: z * inv, w: w * inv };
    }
    let theta0 = dot.clamp(-1.0, 1.0).acos();
    let theta = theta0 * t;
    let sin_t0 = theta0.sin();
    let s0 = (theta0 - theta).sin() / sin_t0;
    let s1 = theta.sin() / sin_t0;
    GLKQuaternion {
        x: s0 * q0.x + s1 * q1.x,
        y: s0 * q0.y + s1 * q1.y,
        z: s0 * q0.z + s1 * q1.z,
        w: s0 * q0.w + s1 * q1.w,
    }
}

pub extern "C" fn cg_rect_is_empty(rect: CGRect) -> u8 {
    u8::from(rect.size.width <= 0.0 || rect.size.height <= 0.0)
}

pub extern "C" fn cg_rect_contains_point(rect: CGRect, pt: CGPoint) -> u8 {
    if cg_rect_is_empty(rect) != 0 {
        return 0;
    }
    u8::from(
        pt.x >= rect.origin.x
            && pt.x < rect.origin.x + rect.size.width
            && pt.y >= rect.origin.y
            && pt.y < rect.origin.y + rect.size.height,
    )
}

pub extern "C" fn cg_rect_integral(rect: CGRect) -> CGRect {
    if cg_rect_is_empty(rect) != 0 {
        return CG_RECT_NULL;
    }
    let min_x = rect.origin.x.floor();
    let min_y = rect.origin.y.floor();
    let max_x = (rect.origin.x + rect.size.width).ceil();
    let max_y = (rect.origin.y + rect.size.height).ceil();
    CGRect {
        origin: CGPoint { x: min_x, y: min_y },
        size: CGSize { width: max_x - min_x, height: max_y - min_y },
    }
}

pub extern "C" fn cg_rect_intersection(a: CGRect, b: CGRect) -> CGRect {
    if cg_rect_is_empty(a) != 0 || cg_rect_is_empty(b) != 0 {
        return CG_RECT_NULL;
    }
    let min_x = a.origin.x.max(b.origin.x);
    let min_y = a.origin.y.max(b.origin.y);
    let max_x = (a.origin.x + a.size.width).min(b.origin.x + b.size.width);
    let max_y = (a.origin.y + a.size.height).min(b.origin.y + b.size.height);
    if max_x <= min_x || max_y <= min_y {
        CG_RECT_NULL
    } else {
        CGRect {
            origin: CGPoint { x: min_x, y: min_y },
            size: CGSize { width: max_x - min_x, height: max_y - min_y },
        }
    }
}

pub extern "C" fn cg_rect_intersects_rect(a: CGRect, b: CGRect) -> u8 {
    u8::from(cg_rect_is_empty(cg_rect_intersection(a, b)) == 0)
}

pub extern "C" fn cg_rect_union(a: CGRect, b: CGRect) -> CGRect {
    if cg_rect_is_empty(a) != 0 {
        return b;
    }
    if cg_rect_is_empty(b) != 0 {
        return a;
    }
    let min_x = a.origin.x.min(b.origin.x);
    let min_y = a.origin.y.min(b.origin.y);
    let max_x = (a.origin.x + a.size.width).max(b.origin.x + b.size.width);
    let max_y = (a.origin.y + a.size.height).max(b.origin.y + b.size.height);
    CGRect {
        origin: CGPoint { x: min_x, y: min_y },
        size: CGSize { width: max_x - min_x, height: max_y - min_y },
    }
}

pub extern "C" fn cg_shielding_window_level() -> i32 {
    1000
}

pub extern "C" fn cg_context_get_clip_bounding_box(ctx: *const c_void) -> CGRect {
    let Some(c) = (unsafe { as_bitmap_ctx(ctx as *mut c_void) }) else {
        return CGRect {
            origin: CGPoint { x: 0.0, y: 0.0 },
            size: CGSize { width: 1024.0, height: 768.0 },
        };
    };
    let dev_rect = if let Some([x0, y0, x1, y1]) = c.clip_mem_rect {
        let w = x1.saturating_sub(x0) as f64;
        let h = y1.saturating_sub(y0) as f64;
        let y_cg = (c.height.saturating_sub(y1)) as f64;
        CGRect {
            origin: CGPoint { x: x0 as f64, y: y_cg },
            size: CGSize { width: w, height: h },
        }
    } else {
        CGRect {
            origin: CGPoint { x: 0.0, y: 0.0 },
            size: CGSize {
                width: if c.width > 0 { c.width as f64 } else { 1024.0 },
                height: if c.height > 0 { c.height as f64 } else { 768.0 },
            },
        }
    };
    let det = c.ctm.a * c.ctm.d - c.ctm.b * c.ctm.c;
    if det.abs() > 1e-12 {
        cg_rect_apply_affine_transform(dev_rect, cg_affine_invert(c.ctm))
    } else {
        dev_rect
    }
}

pub extern "C" fn cg_return_zero_usize() -> usize {
    0
}

pub extern "C" fn cg_warp_mouse_cursor_position(_pt: CGPoint) -> c_int {
    0
}

/// Draw UTF-8 text into a `CGBitmapContext` at user-space `(x, y)` using its active CTM.
pub fn cg_context_draw_text(
    ctx: *mut c_void,
    x: f64,
    y: f64,
    font_size: f64,
    rgba: [f64; 4],
    text: &str,
) {
    let Some(c) = (unsafe { as_bitmap_ctx(ctx) }) else {
        return;
    };
    if c.data_ptr.is_null() || text.is_empty() || c.width == 0 || c.height == 0 {
        return;
    }
    let pt = CGPoint {
        x: c.ctm.a * x + c.ctm.c * y + c.ctm.tx,
        y: c.ctm.b * x + c.ctm.d * y + c.ctm.ty,
    };
    let px = pt.x.round() as i32;
    let baseline_y = (c.height as f64 - pt.y).round() as i32;
    let bgra = [
        (rgba[2].clamp(0.0, 1.0) * 255.0).round() as u8,
        (rgba[1].clamp(0.0, 1.0) * 255.0).round() as u8,
        (rgba[0].clamp(0.0, 1.0) * 255.0).round() as u8,
        (rgba[3].clamp(0.0, 1.0) * 255.0).round() as u8,
    ];
    let buf = unsafe { core::slice::from_raw_parts_mut(c.data_ptr, c.bytes_per_row * c.height) };
    crate::coretext::draw_text_bgra(
        buf,
        c.width,
        c.height,
        px,
        baseline_y,
        font_size.clamp(8.0, 72.0),
        bgra,
        text,
    );
}

#[repr(C)]
struct PngImage {
    opaque: *mut c_void,
    version: u32,
    width: u32,
    height: u32,
    format: u32,
    flags: u32,
    colormap_entries: u32,
    warning_or_error: u32,
    message: [u8; 64],
}

type PngBeginReadMemFn = unsafe extern "C" fn(*mut PngImage, *const c_void, usize) -> c_int;
type PngFinishReadFn = unsafe extern "C" fn(*mut PngImage, *const c_void, *mut c_void, i32, *mut c_void) -> c_int;
type PngFreeFn = unsafe extern "C" fn(*mut PngImage);

struct LibPngFns {
    begin_read_mem: PngBeginReadMemFn,
    finish_read: PngFinishReadFn,
    free: PngFreeFn,
}

fn load_libpng() -> Option<&'static LibPngFns> {
    static LIBPNG: std::sync::OnceLock<Option<LibPngFns>> = std::sync::OnceLock::new();
    LIBPNG
        .get_or_init(|| unsafe {
            unsafe extern "C" {
                fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
                fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
            }
            let h = dlopen(c"libpng16.so.16".as_ptr(), 1);
            let h = if h.is_null() {
                dlopen(c"libpng16.so".as_ptr(), 1)
            } else {
                h
            };
            if h.is_null() {
                return None;
            }
            let s1 = dlsym(h, c"png_image_begin_read_from_memory".as_ptr());
            let s2 = dlsym(h, c"png_image_finish_read".as_ptr());
            let s3 = dlsym(h, c"png_image_free".as_ptr());
            if s1.is_null() || s2.is_null() || s3.is_null() {
                return None;
            }
            Some(LibPngFns {
                begin_read_mem: core::mem::transmute(s1),
                finish_read: core::mem::transmute(s2),
                free: core::mem::transmute(s3),
            })
        })
        .as_ref()
}

/// Create a `CGImageRef` directly from decoded BGRA8888 pixel bytes.
pub fn cg_image_create_from_bgra(width: u32, height: u32, bgra: &[u8]) -> *mut c_void {
    if width == 0 || height == 0 || bgra.len() < (width as usize) * (height as usize) * 4 {
        return core::ptr::null_mut();
    }
    let prov = cg_data_provider_create_with_data(
        core::ptr::null_mut(),
        bgra.as_ptr(),
        bgra.len(),
        core::ptr::null(),
    );
    let img = cg_image_create(
        width as usize,
        height as usize,
        8,
        32,
        (width as usize) * 4,
        core::ptr::null(),
        0x2002, // kCGBitmapByteOrder32Little | kCGImageAlphaPremultipliedFirst (BGRA)
        prov,
        core::ptr::null(),
        true,
        0,
    );
    cg_data_provider_release(prov);
    img
}

/// Decode a PNG image from memory into `(width, height, bgra_pixels)` using host `libpng16`.
pub fn decode_png_bgra(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    if bytes.len() < 8 || &bytes[0..8] != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    let fns = load_libpng()?;
    let mut img = PngImage {
        opaque: core::ptr::null_mut(),
        version: 1, // PNG_IMAGE_VERSION
        width: 0,
        height: 0,
        format: 0,
        flags: 0,
        colormap_entries: 0,
        warning_or_error: 0,
        message: [0u8; 64],
    };
    let ok = unsafe { (fns.begin_read_mem)(&raw mut img, bytes.as_ptr() as *const c_void, bytes.len()) };
    if ok == 0 || img.width == 0 || img.height == 0 || img.width > 4096 || img.height > 4096 {
        unsafe { (fns.free)(&raw mut img) };
        return None;
    }
    img.format = 19; // PNG_FORMAT_BGRA
    let mut out = vec![0u8; (img.width as usize) * (img.height as usize) * 4];
    let ok2 = unsafe {
        (fns.finish_read)(
            &raw mut img,
            core::ptr::null(),
            out.as_mut_ptr() as *mut c_void,
            0,
            core::ptr::null_mut(),
        )
    };
    if ok2 == 0 {
        unsafe { (fns.free)(&raw mut img) };
        return None;
    }
    Some((img.width, img.height, out))
}

/// Extract and decode the largest embedded PNG, JP2, or J2K chunk from a macOS `.icns` file into BGRA pixels.
pub fn decode_icns_bgra(data: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    if data.len() < 16 || &data[0..4] != b"icns" {
        return None;
    }
    let mut off = 8usize;
    let mut candidates: Vec<(&[u8], bool)> = Vec::new();
    while off + 8 <= data.len() {
        let sz = u32::from_be_bytes([data[off + 4], data[off + 5], data[off + 6], data[off + 7]])
            as usize;
        if sz < 8 || off + sz > data.len() {
            break;
        }
        let payload = &data[off + 8..off + sz];
        if payload.len() >= 8 && &payload[0..8] == b"\x89PNG\r\n\x1a\n" {
            candidates.push((payload, true));
        } else if (payload.len() >= 12 && &payload[0..12] == b"\x00\x00\x00\x0cjP  \r\n\x87\n")
            || (payload.len() >= 4 && &payload[0..4] == b"\xFF\x4F\xFF\x51")
        {
            candidates.push((payload, false));
        }
        off += sz;
    }
    candidates.sort_by_key(|(payload, _)| core::cmp::Reverse(payload.len()));
    for (payload, is_png) in candidates {
        let decoded = if is_png {
            decode_png_bgra(payload)
        } else {
            decode_jp2_bgra(payload)
        };
        if decoded.is_some() {
            return decoded;
        }
    }
    None
}

#[repr(C)]
struct OpjImageComp {
    dx: u32,
    dy: u32,
    w: u32,
    h: u32,
    x0: u32,
    y0: u32,
    prec: u32,
    bpp: u32,
    sgnd: u32,
    resno_decoded: u32,
    factor: u32,
    data: *mut i32,
    alpha: u16,
}

#[repr(C)]
struct OpjImage {
    x0: u32,
    y0: u32,
    x1: u32,
    y1: u32,
    numcomps: u32,
    color_space: i32,
    comps: *mut OpjImageComp,
    icc_profile_buf: *mut u8,
    icc_profile_len: u32,
}

struct LibOpenJp2Fns {
    stream_default_create: unsafe extern "C" fn(i32) -> *mut c_void,
    stream_destroy: unsafe extern "C" fn(*mut c_void),
    stream_set_read_function:
        unsafe extern "C" fn(*mut c_void, unsafe extern "C" fn(*mut c_void, usize, *mut c_void) -> usize),
    stream_set_skip_function:
        unsafe extern "C" fn(*mut c_void, unsafe extern "C" fn(i64, *mut c_void) -> i64),
    stream_set_seek_function:
        unsafe extern "C" fn(*mut c_void, unsafe extern "C" fn(i64, *mut c_void) -> i32),
    stream_set_user_data: unsafe extern "C" fn(*mut c_void, *mut c_void, *const c_void),
    stream_set_user_data_length: unsafe extern "C" fn(*mut c_void, u64),
    create_decompress: unsafe extern "C" fn(i32) -> *mut c_void,
    set_default_decoder_parameters: unsafe extern "C" fn(*mut c_void),
    setup_decoder: unsafe extern "C" fn(*mut c_void, *mut c_void) -> i32,
    read_header: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut *mut OpjImage) -> i32,
    decode: unsafe extern "C" fn(*mut c_void, *mut c_void, *mut OpjImage) -> i32,
    end_decompress: unsafe extern "C" fn(*mut c_void, *mut c_void) -> i32,
    destroy_codec: unsafe extern "C" fn(*mut c_void),
    image_destroy: unsafe extern "C" fn(*mut OpjImage),
}

fn load_libopenjp2() -> Option<&'static LibOpenJp2Fns> {
    static LIBOPJ: std::sync::OnceLock<Option<LibOpenJp2Fns>> = std::sync::OnceLock::new();
    LIBOPJ
        .get_or_init(|| unsafe {
            unsafe extern "C" {
                fn dlopen(filename: *const c_char, flag: c_int) -> *mut c_void;
                fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
            }
            let h = dlopen(c"libopenjp2.so.7".as_ptr(), 1);
            let h = if h.is_null() {
                dlopen(c"libopenjp2.so".as_ptr(), 1)
            } else {
                h
            };
            if h.is_null() {
                return None;
            }
            macro_rules! sym {
                ($name:literal) => {{
                    let p = dlsym(h, $name.as_ptr());
                    if p.is_null() {
                        return None;
                    }
                    core::mem::transmute(p)
                }};
            }
            Some(LibOpenJp2Fns {
                stream_default_create: sym!(c"opj_stream_default_create"),
                stream_destroy: sym!(c"opj_stream_destroy"),
                stream_set_read_function: sym!(c"opj_stream_set_read_function"),
                stream_set_skip_function: sym!(c"opj_stream_set_skip_function"),
                stream_set_seek_function: sym!(c"opj_stream_set_seek_function"),
                stream_set_user_data: sym!(c"opj_stream_set_user_data"),
                stream_set_user_data_length: sym!(c"opj_stream_set_user_data_length"),
                create_decompress: sym!(c"opj_create_decompress"),
                set_default_decoder_parameters: sym!(c"opj_set_default_decoder_parameters"),
                setup_decoder: sym!(c"opj_setup_decoder"),
                read_header: sym!(c"opj_read_header"),
                decode: sym!(c"opj_decode"),
                end_decompress: sym!(c"opj_end_decompress"),
                destroy_codec: sym!(c"opj_destroy_codec"),
                image_destroy: sym!(c"opj_image_destroy"),
            })
        })
        .as_ref()
}

struct OpjMemStream {
    data: *const u8,
    len: usize,
    pos: usize,
}

unsafe extern "C" fn opj_mem_read(
    buf: *mut c_void,
    nb_bytes: usize,
    user_data: *mut c_void,
) -> usize {
    if buf.is_null() || user_data.is_null() {
        return usize::MAX;
    }
    let st = unsafe { &mut *(user_data as *mut OpjMemStream) };
    if st.pos >= st.len {
        return usize::MAX;
    }
    let n = nb_bytes.min(st.len - st.pos);
    if n == 0 {
        return 0;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(st.data.add(st.pos), buf as *mut u8, n);
    }
    st.pos += n;
    n
}

unsafe extern "C" fn opj_mem_skip(nb_bytes: i64, user_data: *mut c_void) -> i64 {
    if user_data.is_null() {
        return -1;
    }
    let st = unsafe { &mut *(user_data as *mut OpjMemStream) };
    let new_pos = (st.pos as i128) + (nb_bytes as i128);
    if new_pos < 0 {
        st.pos = 0;
        return -1;
    }
    if new_pos > st.len as i128 {
        st.pos = st.len;
        return -1;
    }
    st.pos = new_pos as usize;
    nb_bytes
}

unsafe extern "C" fn opj_mem_seek(nb_bytes: i64, user_data: *mut c_void) -> i32 {
    if user_data.is_null() || nb_bytes < 0 {
        return 0;
    }
    let st = unsafe { &mut *(user_data as *mut OpjMemStream) };
    if (nb_bytes as u128) > (st.len as u128) {
        return 0;
    }
    st.pos = nb_bytes as usize;
    1
}

fn opj_sample_to_u8(val: i32, prec: u32, sgnd: u32) -> u8 {
    let mut v = val as i64;
    if sgnd != 0 && prec > 0 && prec < 32 {
        v += 1i64 << (prec - 1);
    }
    if prec == 8 {
        v.clamp(0, 255) as u8
    } else if prec > 8 {
        let shift = (prec - 8).min(31);
        (v >> shift).clamp(0, 255) as u8
    } else if prec > 0 {
        let max = ((1i64 << prec) - 1).max(1);
        ((v.clamp(0, max) * 255 + max / 2) / max).clamp(0, 255) as u8
    } else {
        0
    }
}

/// Decode a JPEG 2000 (`.jp2` or `.j2k`) image from memory into `(width, height, bgra_pixels)`
/// using dynamically loaded host `libopenjp2`.
pub fn decode_jp2_bgra(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    let format = if bytes.len() >= 12 && &bytes[0..12] == b"\x00\x00\x00\x0cjP  \r\n\x87\n" {
        2 // OPJ_CODEC_JP2
    } else if bytes.len() >= 4 && &bytes[0..4] == b"\xFF\x4F\xFF\x51" {
        0 // OPJ_CODEC_J2K
    } else {
        return None;
    };
    let fns = load_libopenjp2()?;

    struct CodecGuard<'a> {
        fns: &'a LibOpenJp2Fns,
        ptr: *mut c_void,
    }
    impl Drop for CodecGuard<'_> {
        fn drop(&mut self) {
            if !self.ptr.is_null() {
                unsafe { (self.fns.destroy_codec)(self.ptr) };
            }
        }
    }

    struct StreamGuard<'a> {
        fns: &'a LibOpenJp2Fns,
        ptr: *mut c_void,
    }
    impl Drop for StreamGuard<'_> {
        fn drop(&mut self) {
            if !self.ptr.is_null() {
                unsafe { (self.fns.stream_destroy)(self.ptr) };
            }
        }
    }

    struct ImageGuard<'a> {
        fns: &'a LibOpenJp2Fns,
        ptr: *mut OpjImage,
    }
    impl Drop for ImageGuard<'_> {
        fn drop(&mut self) {
            if !self.ptr.is_null() {
                unsafe { (self.fns.image_destroy)(self.ptr) };
            }
        }
    }

    // 16 KiB, 8-byte aligned buffer safely accommodates opj_dparameters_t across OpenJPEG 2.x.
    let mut params = vec![0u64; 2048];
    let mut mem = OpjMemStream {
        data: bytes.as_ptr(),
        len: bytes.len(),
        pos: 0,
    };

    unsafe {
        (fns.set_default_decoder_parameters)(params.as_mut_ptr() as *mut c_void);
        let codec = CodecGuard {
            fns,
            ptr: (fns.create_decompress)(format),
        };
        if codec.ptr.is_null() {
            return None;
        }
        let stream = StreamGuard {
            fns,
            ptr: (fns.stream_default_create)(1), // OPJ_STREAM_READ
        };
        if stream.ptr.is_null() {
            return None;
        }
        (fns.stream_set_read_function)(stream.ptr, opj_mem_read);
        (fns.stream_set_skip_function)(stream.ptr, opj_mem_skip);
        (fns.stream_set_seek_function)(stream.ptr, opj_mem_seek);
        (fns.stream_set_user_data)(
            stream.ptr,
            &raw mut mem as *mut c_void,
            core::ptr::null(),
        );
        (fns.stream_set_user_data_length)(stream.ptr, bytes.len() as u64);

        if (fns.setup_decoder)(codec.ptr, params.as_mut_ptr() as *mut c_void) == 0 {
            return None;
        }
        let mut raw_image: *mut OpjImage = core::ptr::null_mut();
        if (fns.read_header)(stream.ptr, codec.ptr, &raw mut raw_image) == 0
            || raw_image.is_null()
        {
            if !raw_image.is_null() {
                (fns.image_destroy)(raw_image);
            }
            return None;
        }
        let image = ImageGuard {
            fns,
            ptr: raw_image,
        };
        if (fns.decode)(codec.ptr, stream.ptr, image.ptr) == 0 {
            return None;
        }
        let _ = (fns.end_decompress)(codec.ptr, stream.ptr);

        let img = &*image.ptr;
        if img.numcomps == 0 || img.comps.is_null() {
            return None;
        }
        let used_comps = (img.numcomps as usize).min(4);
        let comps = core::slice::from_raw_parts(img.comps, img.numcomps as usize);
        let w = comps[0].w;
        let h = comps[0].h;
        if w == 0 || h == 0 || w > 4096 || h > 4096 {
            return None;
        }
        for c in &comps[..used_comps] {
            if c.data.is_null() || c.w == 0 || c.h == 0 {
                return None;
            }
        }
        let is_sycc = img.color_space == 3; // OPJ_CLRSPC_SYCC
        let wu = w as usize;
        let hu = h as usize;
        let mut out = vec![0u8; wu * hu * 4];
        let sample = |ci: usize, x: usize, y: usize| -> u8 {
            let c = &comps[ci];
            let cx = (x * (c.w as usize)) / wu;
            let cy = (y * (c.h as usize)) / hu;
            let val = *c.data.add(cy * (c.w as usize) + cx);
            opj_sample_to_u8(val, c.prec, c.sgnd)
        };
        let sycc_to_rgb = |y: u8, cb: u8, cr: u8| -> (u8, u8, u8) {
            let yf = y as f64;
            let cbf = (cb as f64) - 128.0;
            let crf = (cr as f64) - 128.0;
            let r = (yf + 1.402 * crf).round().clamp(0.0, 255.0) as u8;
            let g = (yf - 0.344136 * cbf - 0.714136 * crf)
                .round()
                .clamp(0.0, 255.0) as u8;
            let b = (yf + 1.772 * cbf).round().clamp(0.0, 255.0) as u8;
            (r, g, b)
        };
        for y in 0..hu {
            for x in 0..wu {
                let (r, g, b, a) = match used_comps {
                    4 => {
                        let (c0, c1, c2, c3) =
                            (sample(0, x, y), sample(1, x, y), sample(2, x, y), sample(3, x, y));
                        let (r, g, b) = if is_sycc {
                            sycc_to_rgb(c0, c1, c2)
                        } else {
                            (c0, c1, c2)
                        };
                        (r, g, b, c3)
                    }
                    3 => {
                        let (c0, c1, c2) = (sample(0, x, y), sample(1, x, y), sample(2, x, y));
                        let (r, g, b) = if is_sycc {
                            sycc_to_rgb(c0, c1, c2)
                        } else {
                            (c0, c1, c2)
                        };
                        (r, g, b, 255)
                    }
                    2 => {
                        let gray = sample(0, x, y);
                        (gray, gray, gray, sample(1, x, y))
                    }
                    _ => {
                        let gray = sample(0, x, y);
                        (gray, gray, gray, 255)
                    }
                };
                let di = (y * wu + x) * 4;
                out[di] = b;
                out[di + 1] = g;
                out[di + 2] = r;
                out[di + 3] = a;
            }
        }
        Some((w, h, out))
    }
}

/// Area-averaged (>2x downscale) or bilinear-scaled alpha-blended BGRA blit into a destination BGRA framebuffer.
#[allow(clippy::too_many_arguments)]
pub fn blit_bgra_scaled_alpha(
    dst: &mut [u8],
    dst_w: usize,
    dst_h: usize,
    dx: i32,
    dy: i32,
    dw: i32,
    dh: i32,
    src: &[u8],
    src_w: u32,
    src_h: u32,
) {
    if dw <= 0 || dh <= 0 || src_w == 0 || src_h == 0 || src.len() < (src_w as usize) * (src_h as usize) * 4 {
        return;
    }
    let x0 = dx.max(0);
    let y0 = dy.max(0);
    let x1 = (dx + dw).min(dst_w as i32);
    let y1 = (dy + dh).min(dst_h as i32);
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let sw = src_w as f64;
    let sh = src_h as f64;
    if (src_w as i32) > dw * 2 || (src_h as i32) > dh * 2 {
        let src_wu = src_w as usize;
        let src_hu = src_h as usize;
        for y in y0..y1 {
            let sy_f0 = (y - dy) as f64 * sh / (dh as f64);
            let sy_f1 = (y - dy + 1) as f64 * sh / (dh as f64);
            let iy0 = (sy_f0.floor() as usize).min(src_hu - 1);
            let iy1 = (sy_f1.ceil() as usize).max(iy0 + 1).min(src_hu);
            for x in x0..x1 {
                let sx_f0 = (x - dx) as f64 * sw / (dw as f64);
                let sx_f1 = (x - dx + 1) as f64 * sw / (dw as f64);
                let ix0 = (sx_f0.floor() as usize).min(src_wu - 1);
                let ix1 = (sx_f1.ceil() as usize).max(ix0 + 1).min(src_wu);
                let mut sum_b = 0u64;
                let mut sum_g = 0u64;
                let mut sum_r = 0u64;
                let mut sum_a = 0u64;
                let mut count = 0u64;
                for sy in iy0..iy1 {
                    let row = sy * src_wu;
                    for sx in ix0..ix1 {
                        let i = (row + sx) * 4;
                        let a = src[i + 3] as u64;
                        sum_b += (src[i] as u64) * a;
                        sum_g += (src[i + 1] as u64) * a;
                        sum_r += (src[i + 2] as u64) * a;
                        sum_a += a;
                        count += 1;
                    }
                }
                if sum_a == 0 || count == 0 {
                    continue;
                }
                let sa = (sum_a as f64) / ((count as f64) * 255.0);
                let sb = (sum_b as f64) / (sum_a as f64);
                let sg = (sum_g as f64) / (sum_a as f64);
                let sr = (sum_r as f64) / (sum_a as f64);
                let di = ((y as usize) * dst_w + (x as usize)) * 4;
                let inv = 1.0 - sa;
                dst[di] = (sb * sa + (dst[di] as f64) * inv).clamp(0.0, 255.0) as u8;
                dst[di + 1] = (sg * sa + (dst[di + 1] as f64) * inv).clamp(0.0, 255.0) as u8;
                dst[di + 2] = (sr * sa + (dst[di + 2] as f64) * inv).clamp(0.0, 255.0) as u8;
                dst[di + 3] = 255;
            }
        }
        return;
    }
    for y in y0..y1 {
        let sy = (((y - dy) as f64 + 0.5) * sh / (dh as f64) - 0.5).clamp(0.0, sh - 1.0);
        let sy0 = sy.floor() as usize;
        let sy1 = (sy0 + 1).min(src_h as usize - 1);
        let fy = sy - (sy0 as f64);
        for x in x0..x1 {
            let sx = (((x - dx) as f64 + 0.5) * sw / (dw as f64) - 0.5).clamp(0.0, sw - 1.0);
            let sx0 = sx.floor() as usize;
            let sx1 = (sx0 + 1).min(src_w as usize - 1);
            let fx = sx - (sx0 as f64);
            let sample = |ix: usize, iy: usize| -> [f64; 4] {
                let i = (iy * (src_w as usize) + ix) * 4;
                [src[i] as f64, src[i + 1] as f64, src[i + 2] as f64, src[i + 3] as f64]
            };
            let c00 = sample(sx0, sy0);
            let c10 = sample(sx1, sy0);
            let c01 = sample(sx0, sy1);
            let c11 = sample(sx1, sy1);
            let w00 = (1.0 - fx) * (1.0 - fy);
            let w10 = fx * (1.0 - fy);
            let w01 = (1.0 - fx) * fy;
            let w11 = fx * fy;
            let sb = c00[0] * w00 + c10[0] * w10 + c01[0] * w01 + c11[0] * w11;
            let sg = c00[1] * w00 + c10[1] * w10 + c01[1] * w01 + c11[1] * w11;
            let sr = c00[2] * w00 + c10[2] * w10 + c01[2] * w01 + c11[2] * w11;
            let sa = (c00[3] * w00 + c10[3] * w10 + c01[3] * w01 + c11[3] * w11) / 255.0;
            if sa <= 0.002 {
                continue;
            }
            let di = ((y as usize) * dst_w + (x as usize)) * 4;
            let inv = 1.0 - sa;
            dst[di] = (sb * sa + (dst[di] as f64) * inv).clamp(0.0, 255.0) as u8;
            dst[di + 1] = (sg * sa + (dst[di + 1] as f64) * inv).clamp(0.0, 255.0) as u8;
            dst[di + 2] = (sr * sa + (dst[di + 2] as f64) * inv).clamp(0.0, 255.0) as u8;
            dst[di + 3] = 255;
        }
    }
}

#[cfg(test)]
mod icc_tests {
    use super::*;

    #[test]
    fn srgb_icc_profile_is_well_formed() {
        let icc = srgb_icc_profile();
        assert!(icc.len() >= 128);
        let hdr_size = u32::from_be_bytes(icc[0..4].try_into().unwrap()) as usize;
        assert_eq!(hdr_size, icc.len());
        assert_eq!(&icc[12..16], b"mntr");
        assert_eq!(&icc[16..20], b"RGB ");
        assert_eq!(&icc[20..24], b"XYZ ");
        assert_eq!(&icc[36..40], b"acsp");
        assert_eq!(&icc[40..44], b"APPL");

        let tag_count = u32::from_be_bytes(icc[128..132].try_into().unwrap()) as usize;
        assert_eq!(tag_count, 9);
        assert!(132 + tag_count * 12 <= icc.len());
        for i in 0..tag_count {
            let entry = 132 + i * 12;
            let off = u32::from_be_bytes(icc[entry + 4..entry + 8].try_into().unwrap()) as usize;
            let len = u32::from_be_bytes(icc[entry + 8..entry + 12].try_into().unwrap()) as usize;
            assert_eq!(off % 4, 0, "tag {i} offset not 4-byte aligned");
            assert!(off + len <= icc.len(), "tag {i} exceeds profile bounds");
        }
    }

    #[test]
    fn blit_bgra_scaled_alpha_box_downscale_averages_without_dark_halo() {
        let mut src = vec![0u8; 16 * 16 * 4];
        // Checkerboard alternating opaque white and transparent black.
        for y in 0..16 {
            for x in 0..16 {
                let i = (y * 16 + x) * 4;
                if (x + y) % 2 == 0 {
                    src[i] = 255;
                    src[i + 1] = 255;
                    src[i + 2] = 255;
                    src[i + 3] = 255;
                }
            }
        }
        let mut dst = vec![0u8; 4 * 4 * 4];
        for px in dst.chunks_exact_mut(4) {
            px.copy_from_slice(&[20, 30, 40, 255]);
        }
        blit_bgra_scaled_alpha(&mut dst, 4, 4, 0, 0, 4, 4, &src, 16, 16);
        for px in dst.chunks_exact(4) {
            assert_eq!(px[3], 255);
            // ~50% opaque white over [20, 30, 40] -> [137, 142, 147]
            assert!((130..=145).contains(&px[0]), "b={}", px[0]);
            assert!((135..=150).contains(&px[1]), "g={}", px[1]);
            assert!((140..=155).contains(&px[2]), "r={}", px[2]);
        }
    }

    #[test]
    fn decode_jp2_and_icns_reject_corrupt_or_unknown_inputs() {
        assert!(decode_jp2_bgra(b"").is_none());
        assert!(decode_jp2_bgra(b"not a jp2").is_none());
        assert!(decode_jp2_bgra(b"\x00\x00\x00\x0cjP  \r\n\x87\n").is_none());
        assert!(decode_jp2_bgra(b"\xFF\x4F\xFF\x51\x00\x01").is_none());
        assert!(decode_icns_bgra(b"").is_none());
        assert!(decode_icns_bgra(b"icns\x00\x00\x00\x10ic10\x00\x00\x00\x08").is_none());
    }

    #[test]
    fn decode_icns_bgra_decodes_arena_jp2_icon_if_present() {
        let path = "/home/okuu/distroshelf/archeon/.local/share/macrun/prefixes/streaming/Applications/Resolume Arena/Arena.app/Contents/Resources/Arena.icns";
        let Ok(bytes) = std::fs::read(path) else {
            return;
        };
        let decoded = decode_icns_bgra(&bytes).expect("Arena.icns should decode via libopenjp2");
        assert_eq!(decoded.0, 1024);
        assert_eq!(decoded.1, 1024);
        assert_eq!(decoded.2.len(), 1024 * 1024 * 4);
        // Corner (0, 0) should be transparent.
        assert_eq!(decoded.2[3], 0);
        // Interior should contain non-transparent colored pixels.
        let mut opaque_count = 0usize;
        let mut colored_count = 0usize;
        for px in decoded.2.chunks_exact(4) {
            if px[3] > 200 {
                opaque_count += 1;
                if px[0] != px[1] || px[1] != px[2] {
                    colored_count += 1;
                }
            }
        }
        assert!(opaque_count > 100_000, "opaque_count={opaque_count}");
        assert!(colored_count > 1_000, "colored_count={colored_count}");
    }
}
