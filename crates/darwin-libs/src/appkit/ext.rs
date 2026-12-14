//! Complete x86_64 `AppKit.framework` C APIs, constants, and ObjC classes
//! audited directly against Xcode 27.2 `MacOSX27.2.sdk/System/Library/Frameworks/AppKit.framework/Versions/C/AppKit.tbd`.

use core::ffi::{c_int, c_void};
use std::collections::HashMap;
use std::sync::OnceLock;

use crate::cf::{cf_array_create, create_cf_string_from_str};
use crate::objc::{NsPoint, NsRect, NsSize};
use crate::stubs::{ObjcClassCache, StringConstantCache, register_objc_classes, register_string_constants};

static F64_APPKIT_VERSION: f64 = 2600.0;
static F64_ZERO: f64 = 0.0;
static F64_ONE: f64 = 1.0;
static F64_DARK_GRAY: f64 = 0.3333333432674408;
static F64_LIGHT_GRAY: f64 = 0.6666666865348816;
static F64_NEG_ONE: f64 = -1.0;
static ZERO_RECT_STORAGE: [f64; 4] = [0.0, 0.0, 0.0, 0.0];
static AVAILABLE_WINDOW_DEPTHS: [c_int; 2] = [0x208, 0];

// ============================================================================
// 1. AppKit Drawing, Accessibility, Depth & Panel C APIs
// ============================================================================

pub extern "C" fn darwin_ak_noop() {}
pub extern "C" fn darwin_ak_ret_zero() -> usize { 0 }
pub extern "C" fn darwin_ak_ret_one() -> c_int { 1 }
pub extern "C" fn darwin_ak_ret_true() -> bool { true }
pub extern "C" fn darwin_ak_ret_false() -> bool { false }
pub extern "C" fn darwin_ak_identity_ptr(p: *mut c_void) -> *mut c_void { p }
pub extern "C" fn darwin_ak_empty_string() -> *mut c_void { create_cf_string_from_str("") }
pub extern "C" fn darwin_ak_calibrated_rgb_string() -> *mut c_void {
    create_cf_string_from_str("NSCalibratedRGBColorSpace")
}
pub extern "C" fn darwin_ak_empty_array() -> *mut c_void {
    cf_array_create(core::ptr::null(), core::ptr::null(), 0, core::ptr::null())
}
pub extern "C" fn darwin_ak_zero_rect() -> NsRect {
    NsRect { origin: NsPoint { x: 0.0, y: 0.0 }, size: NsSize { width: 0.0, height: 0.0 } }
}
pub extern "C" fn darwin_ak_zero_point() -> NsPoint { NsPoint { x: 0.0, y: 0.0 } }
pub extern "C" fn darwin_ak_draw_tiled_rects(bounds: NsRect) -> NsRect { bounds }
pub extern "C" fn darwin_ak_best_depth() -> c_int { 0x208 }
pub extern "C" fn darwin_ak_bits_per_pixel(_depth: c_int) -> c_int { 32 }
pub extern "C" fn darwin_ak_bits_per_sample(_depth: c_int) -> c_int { 8 }
pub extern "C" fn darwin_ak_num_color_components(_cs: *const c_void) -> c_int { 3 }
pub extern "C" fn darwin_ak_available_window_depths() -> *const c_int {
    AVAILABLE_WINDOW_DEPTHS.as_ptr()
}
pub extern "C" fn darwin_ak_count_windows(count: *mut c_int) {
    if !count.is_null() {
        unsafe { *count = 0 };
    }
}

// ============================================================================
// 2. Cached AppKit String Constants & ObjC Classes (Xcode 27.2 SDK)
// ============================================================================

const APPKIT_STRING_CONSTANTS: &str = include_str!("../../symbols/appkit/strings.tsv");
const APPKIT_CLASSES: &str = include_str!("../../symbols/appkit/classes.tsv");

static CACHED_APPKIT_STRINGS: StringConstantCache = OnceLock::new();
static CACHED_APPKIT_CLASSES: ObjcClassCache = OnceLock::new();

pub(crate) fn register_explicit_shims(reg: &mut HashMap<&'static str, usize>) {
    macro_rules! reg {
        ($name:expr, $f:expr) => {
            reg.entry($name).or_insert($f as *const () as usize);
        };
    }

    reg!("_GDBDumpCursorStack", darwin_ak_noop);
    reg!("_NSAccessibilityActionDescription", darwin_ak_empty_string);
    reg!("_NSAccessibilityFrameInView", darwin_ak_zero_rect);
    reg!("_NSAccessibilityPointInView", darwin_ak_zero_point);
    reg!("_NSAccessibilityPostNotification", darwin_ak_noop);
    reg!("_NSAccessibilityPostNotificationWithUserInfo", darwin_ak_noop);
    reg!("_NSAccessibilityRaiseBadArgumentException", darwin_ak_noop);
    reg!("_NSAccessibilityRoleDescription", darwin_ak_empty_string);
    reg!("_NSAccessibilityRoleDescriptionForUIElement", darwin_ak_empty_string);
    reg!("_NSAccessibilitySetMayContainProtectedContent", darwin_ak_ret_true);
    reg!("_NSAccessibilitySetOverridesAlwaysTakePrecedence", darwin_ak_noop);
    reg!("_NSAccessibilityUnignoredAncestor", darwin_ak_identity_ptr);
    reg!("_NSAccessibilityUnignoredChildren", darwin_ak_identity_ptr);
    reg!("_NSAccessibilityUnignoredChildrenForOnlyChild", darwin_ak_empty_array);
    reg!("_NSAccessibilityUnignoredChildrenInNavigationOrder", darwin_ak_identity_ptr);
    reg!("_NSAccessibilityUnignoredDescendant", darwin_ak_identity_ptr);
    reg!("_NSApplicationLoad", darwin_ak_ret_true);
    reg!("_NSApplicationMain", darwin_ak_ret_zero);
    reg!("_NSAvailableWindowDepths", darwin_ak_available_window_depths);
    reg!("_NSBeep", darwin_ak_noop);
    reg!("_NSBeginAlertSheet", darwin_ak_noop);
    reg!("_NSBeginCriticalAlertSheet", darwin_ak_noop);
    reg!("_NSBeginInformationalAlertSheet", darwin_ak_noop);
    reg!("_NSBestDepth", darwin_ak_best_depth);
    reg!("_NSBitsPerPixelFromDepth", darwin_ak_bits_per_pixel);
    reg!("_NSBitsPerSampleFromDepth", darwin_ak_bits_per_sample);
    reg!("_NSColorSpaceFromDepth", darwin_ak_calibrated_rgb_string);
    reg!("_NSCopyBits", darwin_ak_noop);
    reg!("_NSCountWindows", darwin_ak_count_windows);
    reg!("_NSCountWindowsForContext", darwin_ak_count_windows);
    reg!("_NSCreateFileContentsPboardType", darwin_ak_identity_ptr);
    reg!("_NSCreateFilenamePboardType", darwin_ak_identity_ptr);
    reg!("_NSDisableScreenUpdates", darwin_ak_noop);
    reg!("_NSDottedFrameRect", darwin_ak_noop);
    reg!("_NSDrawBitmap", darwin_ak_noop);
    reg!("_NSDrawButton", darwin_ak_noop);
    reg!("_NSDrawColorTiledRects", darwin_ak_draw_tiled_rects);
    reg!("_NSDrawDarkBezel", darwin_ak_noop);
    reg!("_NSDrawGrayBezel", darwin_ak_noop);
    reg!("_NSDrawGroove", darwin_ak_noop);
    reg!("_NSDrawLightBezel", darwin_ak_noop);
    reg!("_NSDrawNinePartImage", darwin_ak_noop);
    reg!("_NSDrawThreePartImage", darwin_ak_noop);
    reg!("_NSDrawTiledRects", darwin_ak_draw_tiled_rects);
    reg!("_NSDrawWhiteBezel", darwin_ak_noop);
    reg!("_NSDrawWindowBackground", darwin_ak_noop);
    reg!("_NSEnableScreenUpdates", darwin_ak_noop);
    reg!("_NSEraseRect", darwin_ak_noop);
    reg!("_NSFrameRect", darwin_ak_noop);
    reg!("_NSFrameRectWithWidth", darwin_ak_noop);
    reg!("_NSFrameRectWithWidthUsingOperation", darwin_ak_noop);
    reg!("_NSGetAlertPanel", darwin_ak_ret_zero);
    reg!("_NSGetCriticalAlertPanel", darwin_ak_ret_zero);
    reg!("_NSGetFileType", darwin_ak_identity_ptr);
    reg!("_NSGetFileTypes", darwin_ak_empty_array);
    reg!("_NSGetInformationalAlertPanel", darwin_ak_ret_zero);
    reg!("_NSGetWindowServerMemory", darwin_ak_ret_zero);
    reg!("_NSHighlightRect", darwin_ak_noop);
    reg!("_NSInterfaceStyleForKey", darwin_ak_ret_zero);
    reg!("_NSIsControllerMarker", darwin_ak_ret_zero);
    reg!("_NSNumberOfColorComponents", darwin_ak_num_color_components);
    reg!("_NSOpenGLGetOption", darwin_ak_ret_zero);
    reg!("_NSOpenGLGetVersion", darwin_ak_ret_zero);
    reg!("_NSOpenGLSetOption", darwin_ak_ret_zero);
    reg!("_NSPerformService", darwin_ak_ret_false);
    reg!("_NSPlanarFromDepth", darwin_ak_ret_false);
    reg!("_NSReadPixel", darwin_ak_ret_zero);
    reg!("_NSRectClip", darwin_ak_noop);
    reg!("_NSRectClipList", darwin_ak_noop);
    reg!("_NSRectFill", darwin_ak_noop);
    reg!("_NSRectFillList", darwin_ak_noop);
    reg!("_NSRectFillListUsingOperation", darwin_ak_noop);
    reg!("_NSRectFillListWithColors", darwin_ak_noop);
    reg!("_NSRectFillListWithColorsUsingOperation", darwin_ak_noop);
    reg!("_NSRectFillListWithGrays", darwin_ak_noop);
    reg!("_NSRectFillUsingOperation", darwin_ak_noop);
    reg!("_NSRegisterServicesProvider", darwin_ak_noop);
    reg!("_NSReleaseAlertPanel", darwin_ak_ret_zero);
    reg!("_NSRunAlertPanel", darwin_ak_ret_one);
    reg!("_NSRunAlertPanelRelativeToWindow", darwin_ak_ret_one);
    reg!("_NSRunCriticalAlertPanel", darwin_ak_ret_one);
    reg!("_NSRunCriticalAlertPanelRelativeToWindow", darwin_ak_ret_one);
    reg!("_NSRunInformationalAlertPanel", darwin_ak_ret_one);
    reg!("_NSRunInformationalAlertPanelRelativeToWindow", darwin_ak_ret_one);
    reg!("_NSSetFocusRingStyle", darwin_ak_ret_zero);
    reg!("_NSSetShowsServicesMenuItem", darwin_ak_ret_zero);
    reg!("_NSShowAnimationEffect", darwin_ak_noop);
    reg!("_NSShowsServicesMenuItem", darwin_ak_ret_false);
    reg!("_NSUnregisterServicesProvider", darwin_ak_noop);
    reg!("_NSUpdateDynamicServices", darwin_ak_noop);
    reg!("_NSWindowList", darwin_ak_noop);
    reg!("_NSWindowListForContext", darwin_ak_noop);
    reg.entry("_NSAppKitVersionNumber").or_insert((&raw const F64_APPKIT_VERSION) as usize);
    reg.entry("_NSBlack").or_insert((&raw const F64_ZERO) as usize);
    reg.entry("_NSDarkGray").or_insert((&raw const F64_DARK_GRAY) as usize);
    reg.entry("_NSDirectionalEdgeInsetsZero").or_insert((&raw const ZERO_RECT_STORAGE) as usize);
    reg.entry("_NSGridViewSizeForContent").or_insert((&raw const F64_ZERO) as usize);
    reg.entry("_NSLightGray").or_insert((&raw const F64_LIGHT_GRAY) as usize);
    reg.entry("_NSSplitViewControllerAutomaticDimension").or_insert((&raw const F64_ZERO) as usize);
    reg.entry("_NSSplitViewItemUnspecifiedDimension").or_insert((&raw const F64_NEG_ONE) as usize);
    reg.entry("_NSViewNoInstrinsicMetric").or_insert((&raw const F64_NEG_ONE) as usize);
    reg.entry("_NSViewNoIntrinsicMetric").or_insert((&raw const F64_NEG_ONE) as usize);
    reg.entry("_NSWhite").or_insert((&raw const F64_ONE) as usize);
}

pub fn register_symbols(reg: &mut HashMap<&'static str, usize>) {
    register_explicit_shims(reg);
    register_string_constants(reg, &CACHED_APPKIT_STRINGS, APPKIT_STRING_CONSTANTS);
    // Register all 701 AppKit ObjC classes & metaclasses without clobbering specialized ones
    register_objc_classes(reg, &CACHED_APPKIT_CLASSES, APPKIT_CLASSES);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::objc::objc_look_up_class;

    #[test]
    fn xcode27_appkit_symbols_and_classes() {
        let mut reg = HashMap::new();
        register_symbols(&mut reg);
        assert!(reg.len() >= 3800, "expected >=3800 AppKit symbols+classes, got {}", reg.len());
        assert_eq!(darwin_ak_bits_per_pixel(0x208), 32);
        assert_eq!(darwin_ak_bits_per_sample(0x208), 8);
        assert!(!objc_look_up_class(c"NSArrayController".as_ptr()).is_null());
        assert!(!objc_look_up_class(c"NSAccessibilityCustomAction".as_ptr()).is_null());
    }
}
