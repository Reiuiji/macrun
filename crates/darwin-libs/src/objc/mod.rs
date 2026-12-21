//! Minimal `libobjc.A.dylib` runtime shim with real selector dispatch for core macOS bootstrap classes.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicUsize, Ordering};

use crate::{cf, menubar};

mod appkit_core_ext;
mod archiver;
mod bindings;
mod calayer;
mod classes;
mod dispatch;
mod doc_pasteboard;
mod drawing_ext;
mod events;
pub mod extra;
mod file_panel;
mod font;
pub mod foundation_ext;
mod geometry;
mod helpers;
mod metal;
mod quirks;
mod nib_loader;
mod renderer;
mod runtime;
pub mod runtime_ext;
mod state;
mod view_layout;
pub(crate) mod webkit;
mod xml_dom;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod phase_tests;

use appkit_core_ext::*;
use archiver::*;
use bindings::*;
use calayer::*;
pub use classes::*;
pub use dispatch::objc_msg_send_builtin;
pub(crate) use doc_pasteboard::{NS_ERRORS, NsErrorState};
use doc_pasteboard::*;
use drawing_ext::*;
use events::*;
pub use events::x11::pump_x11_events;
use file_panel::*;
use font::*;
use geometry::*;
pub use geometry::{NsPoint, NsRange, NsRect, NsSize};
use helpers::*;
pub use helpers::current_cg_context;
pub(crate) use helpers::read_ns_color_rgba as read_nscolor_rgba;
use metal::*;
use nib_loader::*;
use quirks::*;
use renderer::*;
pub use renderer::paint::flush_dirty_layers;
use runtime::*;
pub(crate) use runtime::{is_objc_class, objc_msg_send_stret_abi};
pub use runtime::{
    class_get_superclass, objc_alloc, objc_alloc_extra, objc_alloc_init, objc_allocate_class_pair,
    objc_autorelease, objc_autorelease_pool_pop, objc_autorelease_pool_push,
    objc_autorelease_return_value, objc_class_add_method, objc_class_get_instance_method,
    objc_enumeration_mutation, objc_get_associated_object, objc_get_property, objc_look_up_class,
    objc_method_get_imp, objc_method_get_type_encoding, objc_method_set_imp, objc_msg_send,
    objc_msg_send_fpret, objc_msg_send_stret, objc_msg_send_super2, objc_opt_class,
    objc_opt_is_kind_of_class, objc_opt_new, objc_opt_responds_to_selector,
    objc_register_class_pair, objc_release, objc_retain, objc_retain_autoreleased_return_value,
    objc_set_associated_object, objc_set_property, objc_set_property_copy,
    objc_set_property_simple, objc_store_strong,
    object_get_class, object_get_class_name, register_objc_categories, sel_register_name,
};
use state::*;
pub(crate) use state::DYNAMIC_METHODS;
pub use state::create_vulkan_mtl_device;
use view_layout::*;
use xml_dom::*;

pub fn register_symbols(s: &mut HashMap<&'static str, usize>) {
    macro_rules! reg {
        ($name:expr, $ptr:expr) => {
            s.insert($name, $ptr as *const () as usize);
        };
    }
    reg!("__objc_empty_cache", &raw const OBJC_EMPTY_CACHE);
    reg!("_OBJC_CLASS_$_NSObject", &raw const OBJC_CLASS_NSOBJECT);
    reg!("_OBJC_METACLASS_$_NSObject", &raw const OBJC_METACLASS_NSOBJECT);
    reg!("_OBJC_CLASS_$_NSProcessInfo", &raw const OBJC_CLASS_NSPROCESSINFO);
    reg!("_OBJC_CLASS_$_NSBundle", &raw const OBJC_CLASS_NSBUNDLE);
    reg!("_OBJC_CLASS_$_NSString", &raw const OBJC_CLASS_NSSTRING);
    reg!("_OBJC_CLASS_$_NSAutoreleasePool", &raw const OBJC_CLASS_NSAUTORELEASEPOOL);
    reg!("_OBJC_CLASS_$_NSNotification", &raw const OBJC_CLASS_NSNOTIFICATION);
    reg!("_OBJC_CLASS_$_NSNotificationCenter", &raw const OBJC_CLASS_NSNOTIFICATIONCENTER);
    reg!("_OBJC_CLASS_$_NSLocale", &raw const OBJC_CLASS_NSLOCALE);
    reg!("_OBJC_CLASS_$_NSUserDefaults", &raw const OBJC_CLASS_NSUSERDEFAULTS);
    reg!("_OBJC_CLASS_$_NSFileManager", &raw const OBJC_CLASS_NSFILEMANAGER);
    reg!("_OBJC_CLASS_$_NSThread", &raw const OBJC_CLASS_NSTHREAD);
    reg!("_OBJC_CLASS_$_NSRunLoop", &raw const OBJC_CLASS_NSRUNLOOP);
    reg!("_OBJC_CLASS_$_NSApplication", &raw const OBJC_CLASS_NSAPPLICATION);
    reg!("_OBJC_METACLASS_$_NSApplication", &raw const OBJC_META_NSAPPLICATION);
    reg!("_OBJC_CLASS_$_NSScreen", &raw const OBJC_CLASS_NSSCREEN);
    reg!("_OBJC_CLASS_$_NSWindow", &raw const OBJC_CLASS_NSWINDOW);
    reg!("_OBJC_METACLASS_$_NSWindow", &raw const OBJC_META_NSWINDOW);
    reg!("_OBJC_CLASS_$_NSPanel", &raw const OBJC_CLASS_NSPANEL);
    reg!("_OBJC_METACLASS_$_NSPanel", &raw const OBJC_META_NSPANEL);
    reg!("_OBJC_CLASS_$_NSView", &raw const OBJC_CLASS_NSVIEW);
    reg!("_OBJC_METACLASS_$_NSView", &raw const OBJC_META_NSVIEW);
    reg!("_OBJC_CLASS_$_NSMenu", &raw const OBJC_CLASS_NSMENU);
    reg!("_OBJC_METACLASS_$_NSMenu", &raw const OBJC_META_NSMENU);
    reg!("_OBJC_CLASS_$_NSMenuItem", &raw const OBJC_CLASS_NSMENUITEM);
    reg!("_OBJC_METACLASS_$_NSMenuItem", &raw const OBJC_META_NSMENUITEM);
    reg!("_OBJC_CLASS_$_NSColor", &raw const OBJC_CLASS_NSCOLOR);
    reg!("_OBJC_CLASS_$_NSFont", &raw const OBJC_CLASS_NSFONT);
    reg!("_OBJC_METACLASS_$_NSFont", &raw const OBJC_META_NSFONT);
    ensure_nsfont_class();
    reg!("_OBJC_CLASS_$_NSImage", &raw const OBJC_CLASS_NSIMAGE);
    reg!("_OBJC_METACLASS_$_NSImage", &raw const OBJC_META_NSIMAGE);
    reg!("_OBJC_CLASS_$_NSAppearance", &raw const OBJC_CLASS_NSAPPEARANCE);
    reg!("_OBJC_CLASS_$_NSCursor", &raw const OBJC_CLASS_NSCURSOR);
    reg!("_OBJC_CLASS_$_NSWorkspace", &raw const OBJC_CLASS_NSWORKSPACE);
    reg!("_OBJC_CLASS_$_NSPasteboard", &raw const OBJC_CLASS_NSPASTEBOARD);
    reg!("_OBJC_CLASS_$_NSEvent", &raw const OBJC_CLASS_NSEVENT);
    reg!("_OBJC_CLASS_$_CALayer", &raw const OBJC_CLASS_CALAYER);
    reg!("_OBJC_CLASS_$_CAContext", &raw const OBJC_CLASS_CACONTEXT);
    reg!("_OBJC_CLASS_$_CAEDRMetadata", &raw const OBJC_CLASS_CAEDRMETADATA);
    reg!("_OBJC_CLASS_$_CALayerHost", &raw const OBJC_CLASS_CALAYERHOST);
    reg!("_OBJC_CLASS_$_CAOpenGLLayer", &raw const OBJC_CLASS_CAOPENGLLAYER);
    reg!("_OBJC_METACLASS_$_CAOpenGLLayer", &raw const OBJC_META_CAOPENGLLAYER);
    reg!("_OBJC_CLASS_$_CATransaction", &raw const OBJC_CLASS_CATRANSACTION);
    reg!("_OBJC_CLASS_$_CATransformLayer", &raw const OBJC_CLASS_CATRANSFORMLAYER);
    reg!("_OBJC_CLASS_$_CAMetalLayer", &raw const OBJC_CLASS_CAMETALLAYER);
    reg!("_OBJC_METACLASS_$_CAMetalLayer", &raw const OBJC_META_CAMETALLAYER);
    reg!("_OBJC_CLASS_$_CAShapeLayer", &raw const OBJC_CLASS_CASHAPELAYER);
    reg!("_CATransform3DIdentity", &raw const CATRANSFORM3D_IDENTITY);
    reg!("_CATransform3DMakeTranslation", ca_transform_3d_make_translation);
    reg!("_CATransform3DMakeScale", ca_transform_3d_make_scale);
    reg!("_CATransform3DIsIdentity", ca_transform_3d_is_identity);
    reg!("_OBJC_CLASS_$_NSColorSpace", &raw const OBJC_CLASS_NSCOLORSPACE);
    reg!("_OBJC_CLASS_$_NSDate", &raw const OBJC_CLASS_NSDATE);
    reg!("_OBJC_CLASS_$_NSRunningApplication", &raw const OBJC_CLASS_NSRUNNINGAPPLICATION);
    reg!("_OBJC_CLASS_$_NSTrackingArea", &raw const OBJC_CLASS_NSTRACKINGAREA);
    reg!("_OBJC_CLASS_$_NSNull", &raw const OBJC_CLASS_NSNULL);
    reg!("_OBJC_CLASS_$_NSArray", &raw const OBJC_CLASS_NSARRAY);
    reg!("_OBJC_CLASS_$_NSMutableArray", &raw const OBJC_CLASS_NSMUTABLEARRAY);
    reg!("_OBJC_CLASS_$_NSDictionary", &raw const OBJC_CLASS_NSDICTIONARY);
    reg!("_OBJC_CLASS_$_NSNumber", &raw const OBJC_CLASS_NSNUMBER);
    reg!("_OBJC_CLASS_$_NSConstantIntegerNumber", &raw const OBJC_CLASS_NSCONSTANTINTNUM);
    reg!("_OBJC_CLASS_$_NSValue", &raw const OBJC_CLASS_NSVALUE);
    reg!("_OBJC_CLASS_$_NSURL", &raw const OBJC_CLASS_NSURL);
    reg!("_OBJC_CLASS_$_NSMutableString", &raw const OBJC_CLASS_NSMUTABLESTRING);
    reg!("_OBJC_CLASS_$_NSAttributedString", &raw const OBJC_CLASS_NSATTRIBUTEDSTRING);
    reg!("_OBJC_CLASS_$_NSAlert", &raw const OBJC_CLASS_NSALERT);
    reg!("_OBJC_METACLASS_$_NSAlert", &raw const OBJC_META_NSALERT);
    reg!("_OBJC_CLASS_$_NSAppleEventManager", &raw const OBJC_CLASS_NSAPPLEEVENTMANAGER);
    reg!("_OBJC_CLASS_$_NSButton", &raw const OBJC_CLASS_NSBUTTON);
    reg!("_OBJC_METACLASS_$_NSButton", &raw const OBJC_META_NSBUTTON);
    reg!("_OBJC_CLASS_$_NSColorPanel", &raw const OBJC_CLASS_NSCOLORPANEL);
    reg!("_OBJC_CLASS_$_NSColorSampler", &raw const OBJC_CLASS_NSCOLORSAMPLER);
    reg!("_OBJC_CLASS_$_NSDraggingItem", &raw const OBJC_CLASS_NSDRAGGINGITEM);
    reg!("_OBJC_CLASS_$_NSDraggingSession", &raw const OBJC_CLASS_NSDRAGGINGSESSION);
    reg!("_OBJC_CLASS_$_NSFontManager", &raw const OBJC_CLASS_NSFONTMANAGER);
    reg!("_OBJC_CLASS_$_NSFontPanel", &raw const OBJC_CLASS_NSFONTPANEL);
    reg!("_OBJC_CLASS_$_NSMutableSet", &raw const OBJC_CLASS_NSMUTABLESET);
    reg!("_OBJC_CLASS_$_NSOpenGLContext", &raw const OBJC_CLASS_NSOPENGLCONTEXT);
    reg!("_OBJC_CLASS_$_NSOpenGLPixelFormat", &raw const OBJC_CLASS_NSOPENGLPIXELFORMAT);
    reg!("_OBJC_CLASS_$_NSOpenGLView", &raw const OBJC_CLASS_NSOPENGLVIEW);
    reg!("_OBJC_METACLASS_$_NSOpenGLView", &raw const OBJC_META_NSOPENGLVIEW);
    reg!("_OBJC_CLASS_$_NSOpenPanel", &raw const OBJC_CLASS_NSOPENPANEL);
    reg!("_OBJC_METACLASS_$_NSOpenPanel", &raw const OBJC_META_NSOPENPANEL);
    reg!("_OBJC_CLASS_$_NSPopUpButton", &raw const OBJC_CLASS_NSPOPUPBUTTON);
    reg!("_OBJC_METACLASS_$_NSPopUpButton", &raw const OBJC_META_NSPOPUPBUTTON);
    reg!("_OBJC_CLASS_$_NSPopUpButtonCell", &raw const OBJC_CLASS_NSPOPUPBUTTONCELL);
    reg!("_OBJC_METACLASS_$_NSPopUpButtonCell", &raw const OBJC_META_NSPOPUPBUTTONCELL);
    reg!("_OBJC_CLASS_$_NSSavePanel", &raw const OBJC_CLASS_NSSAVEPANEL);
    reg!("_OBJC_METACLASS_$_NSSavePanel", &raw const OBJC_META_NSSAVEPANEL);
    reg!("_OBJC_CLASS_$_NSStatusBar", &raw const OBJC_CLASS_NSSTATUSBAR);
    reg!("_OBJC_CLASS_$_NSStatusItem", &raw const OBJC_CLASS_NSSTATUSITEM);
    reg!("_OBJC_CLASS_$_NSStatusBarButton", &raw const OBJC_CLASS_NSSTATUSBARBUTTON);
    reg!("_OBJC_CLASS_$_NSTextField", &raw const OBJC_CLASS_NSTEXTFIELD);
    reg!("_OBJC_METACLASS_$_NSTextField", &raw const OBJC_META_NSTEXTFIELD);
    reg!("_OBJC_CLASS_$_NSTextInputContext", &raw const OBJC_CLASS_NSTEXTINPUTCONTEXT);
    reg!("_OBJC_CLASS_$_NSTextView", &raw const OBJC_CLASS_NSTEXTVIEW);
    reg!("_OBJC_CLASS_$_NSUserNotification", &raw const OBJC_CLASS_NSUSERNOTIFICATION);
    reg!("_OBJC_CLASS_$_NSUserNotificationCenter", &raw const OBJC_CLASS_NSUSERNOTIFICATIONCENTER);
    reg!("_OBJC_CLASS_$_NSBitmapImageRep", &raw const OBJC_CLASS_NSBITMAPIMAGEREP);
    reg!("_OBJC_CLASS_$_NSGraphicsContext", &raw const OBJC_CLASS_NSGRAPHICSCONTEXT);
    reg!("_OBJC_CLASS_$_NSConstantArray", &raw const OBJC_CLASS_NSCONSTANTARRAY);
    // AppKit Cocoa Bindings & ValueTransformer string constants
    for (sym, val) in [
        ("_NSValueBinding", "value"),
        ("_NSEnabledBinding", "enabled"),
        ("_NSHiddenBinding", "hidden"),
        ("_NSTitleBinding", "title"),
        ("_NSContentBinding", "content"),
        ("_NSSelectedIndexBinding", "selectedIndex"),
        ("_NSValueTransformerNameBindingOption", "NSValueTransformerName"),
        ("_NSNegateBooleanTransformerName", "NSNegateBoolean"),
    ] {
        s.insert(sym, cf::leak_cf_string_cell(val));
    }
    reg!("_OBJC_CLASS_$_NSData", &raw const OBJC_CLASS_NSDATA);
    reg!("_OBJC_CLASS_$_NSTimeZone", &raw const OBJC_CLASS_NSTIMEZONE);
    reg!("_OBJC_CLASS_$_NSHost", &raw const OBJC_CLASS_NSHOST);
    reg!("_OBJC_CLASS_$_NSUUID", &raw const OBJC_CLASS_NSUUID);
    reg!("_OBJC_CLASS_$_MTLCaptureManager", &raw const OBJC_CLASS_MTLCAPTUREMANAGER);
    reg!("_OBJC_CLASS_$_MTLCompileOptions", &raw const OBJC_CLASS_MTLCOMPILEOPTIONS);
    reg!("_OBJC_CLASS_$_MTLComputePipelineDescriptor", &raw const OBJC_CLASS_MTLCOMPUTEPIPELINEDESCRIPTOR);
    reg!("_OBJC_CLASS_$_MTLDepthStencilDescriptor", &raw const OBJC_CLASS_MTLDEPTHSTENCILDESCRIPTOR);
    reg!("_OBJC_CLASS_$_MTLRenderPassDescriptor", &raw const OBJC_CLASS_MTLRENDERPASSDESCRIPTOR);
    reg!("_OBJC_CLASS_$_MTLRenderPipelineDescriptor", &raw const OBJC_CLASS_MTLRENDERPIPELINEDESCRIPTOR);
    reg!("_OBJC_CLASS_$_MTLSamplerDescriptor", &raw const OBJC_CLASS_MTLSAMPLERDESCRIPTOR);
    reg!("_OBJC_CLASS_$_MTLStageInputOutputDescriptor", &raw const OBJC_CLASS_MTLSTAGEINPUTOUTPUTDESCRIPTOR);
    reg!("_OBJC_CLASS_$_MTLStencilDescriptor", &raw const OBJC_CLASS_MTLSTENCILDESCRIPTOR);
    reg!("_OBJC_CLASS_$_MTLTextureDescriptor", &raw const OBJC_CLASS_MTLTEXTUREDESCRIPTOR);
    reg!("_OBJC_CLASS_$_MTLVertexDescriptor", &raw const OBJC_CLASS_MTLVERTEXDESCRIPTOR);
    reg!("_NSFontWeightUltraLight", &raw const NS_FONT_WEIGHT_ULTRA_LIGHT);
    reg!("_NSFontWeightThin", &raw const NS_FONT_WEIGHT_THIN);
    reg!("_NSFontWeightLight", &raw const NS_FONT_WEIGHT_LIGHT);
    reg!("_NSFontWeightRegular", &raw const NS_FONT_WEIGHT_REGULAR);
    reg!("_NSFontWeightMedium", &raw const NS_FONT_WEIGHT_MEDIUM);
    reg!("_NSFontWeightSemibold", &raw const NS_FONT_WEIGHT_SEMIBOLD);
    reg!("_NSFontWeightBold", &raw const NS_FONT_WEIGHT_BOLD);
    reg!("_NSFontWeightHeavy", &raw const NS_FONT_WEIGHT_HEAVY);
    reg!("_NSFontWeightBlack", &raw const NS_FONT_WEIGHT_BLACK);
    reg!("_NSApp", &raw mut DARWIN_NSAPP);
    reg!("__NSConcreteGlobalBlock", &raw const NS_CONCRETE_GLOBAL_BLOCK);
    reg!("__NSConcreteStackBlock", &raw const NS_CONCRETE_STACK_BLOCK);
    reg!("__NSConcreteMallocBlock", &raw const NS_CONCRETE_MALLOC_BLOCK);
    reg!("__Block_object_assign", crate::dispatch::block_object_assign);
    reg!("__Block_object_dispose", crate::dispatch::block_object_dispose);
    reg!("_class_addMethod", objc_class_add_method);
    reg!("_class_getInstanceMethod", objc_class_get_instance_method);
    reg!("_class_getClassMethod", objc_class_get_instance_method);
    reg!("_method_getImplementation", objc_method_get_imp);
    reg!("_method_setImplementation", objc_method_set_imp);
    reg!("_method_getTypeEncoding", objc_method_get_type_encoding);
    reg!("_objc_allocateClassPair", objc_allocate_class_pair);
    reg!("_objc_registerClassPair", objc_register_class_pair);
    reg!("_objc_getMetaClass", objc_look_up_class);

    reg!("_objc_autoreleasePoolPush", objc_autorelease_pool_push);
    reg!("_objc_autoreleasePoolPop", objc_autorelease_pool_pop);
    reg!("_objc_retain", objc_retain);
    reg!("_objc_release", objc_release);
    reg!("_objc_autorelease", objc_autorelease);
    reg!("_objc_autoreleaseReturnValue", objc_autorelease_return_value);
    reg!("_objc_retainAutoreleasedReturnValue", objc_retain_autoreleased_return_value);
    reg!("_objc_storeStrong", objc_store_strong);
    reg!("_objc_alloc", objc_alloc);
    reg!("_objc_alloc_init", objc_alloc_init);
    reg!("_objc_msgSend", objc_msg_send);
    reg!("_objc_msgSend_stret", objc_msg_send_stret_abi);
    reg!("_objc_msgSend_fpret", objc_msg_send_fpret);
    reg!("_objc_msgSendSuper2", objc_msg_send_super2);
    reg!("_sel_registerName", sel_register_name);
    reg!("_objc_getClass", objc_look_up_class);
    reg!("_objc_lookUpClass", objc_look_up_class);
    reg!("_class_getSuperclass", class_get_superclass);
    reg!("_object_getClass", object_get_class);
    reg!("_object_getClassName", object_get_class_name);
    reg!("_objc_opt_class", objc_opt_class);
    reg!("_objc_opt_respondsToSelector", objc_opt_responds_to_selector);
    reg!("_objc_opt_isKindOfClass", objc_opt_is_kind_of_class);
    reg!("_objc_opt_new", objc_opt_new);
    reg!("_objc_enumerationMutation", objc_enumeration_mutation);
    reg!("_objc_getAssociatedObject", objc_get_associated_object);
    reg!("_objc_setAssociatedObject", objc_set_associated_object);
    reg!("_objc_getProperty", objc_get_property);
    reg!("_objc_setProperty", objc_set_property);
    reg!("_objc_setProperty_atomic", objc_set_property_simple);
    reg!("_objc_setProperty_nonatomic", objc_set_property_simple);
    reg!("_objc_setProperty_atomic_copy", objc_set_property_copy);
    reg!("_objc_setProperty_nonatomic_copy", objc_set_property_copy);
    reg!("_NSSearchPathForDirectoriesInDomains", ns_search_path_for_directories_in_domains);
    reg!("_NSStringFromSelector", ns_string_from_selector);
    reg!("_NSStringFromClass", ns_string_from_class);
    reg!("_NSClassFromString", ns_class_from_string);
    reg!("_NSSelectorFromString", ns_selector_from_string);
    reg!("_NSHomeDirectory", ns_home_directory);
    reg!("_NSHomeDirectoryForUser", ns_home_directory);
    reg!("_NSUserName", ns_user_name);
    reg!("_NSFullUserName", ns_user_name);
    reg!("_NSLog", ns_log);
    reg!("_NSApplicationMain", ns_application_main);
    reg!("_NSPointInRect", ns_point_in_rect);
    reg!("_NSMouseInRect", ns_mouse_in_rect);
    reg!("_NSInsetRect", ns_inset_rect);
    reg!("_NSOffsetRect", ns_offset_rect);
    reg!("_NSIsEmptyRect", ns_is_empty_rect);
    reg!("_NSEqualRects", ns_equal_rects);
    reg!("_NSEqualPoints", ns_equal_points);
    reg!("_NSEqualSizes", ns_equal_sizes);
    reg!("_NSIntersectionRect", ns_intersection_rect);
    reg!("_NSIntersectsRect", ns_intersects_rect);
    reg!("_NSUnionRect", ns_union_rect);
    reg!("_NSIntegralRect", ns_integral_rect);
    reg!("_NSIntegralRectWithOptions", ns_integral_rect_with_options);
    reg!("_NSContainsRect", ns_contains_rect);
    reg!("_NSDivideRect", ns_divide_rect);
    // `_NSRectFill` is owned by `objc_extra::ns_rect_fill` (fills into current CGContext).
    reg!("_NSRectFillUsingOperation", ns_rect_draw_op_noop);
    reg!("_NSFrameRect", ns_rect_draw_noop);
    reg!("_NSFrameRectWithWidth", ns_frame_rect_with_width_noop);
    reg!("_NSStringFromRect", ns_string_from_rect);
    reg!("_NSStringFromPoint", ns_string_from_point);
    reg!("_NSStringFromSize", ns_string_from_size);
    reg!("_NSStringFromRange", ns_string_from_range);
    reg!("_NSTemporaryDirectory", ns_temporary_directory);
    reg!("_NSBitsPerPixelFromDepth", ns_bits_per_pixel_from_depth);
    reg!("_NSBitsPerSampleFromDepth", ns_bits_per_sample_from_depth);
    reg!("_NSPlanarFromDepth", ns_planar_from_depth);
    reg!("_NSZeroSize", &raw const NS_ZERO_SIZE);
    reg!("_NSZeroRect", &raw const NS_ZERO_RECT);
    reg!("_NSZeroPoint", &raw const NS_ZERO_POINT);
}
